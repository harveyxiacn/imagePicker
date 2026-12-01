//! Shooting Coach analytics (`Core::session_insights`): focal/shutter breakdowns, issue counts
//! and actionable coaching tips for a session.

use std::collections::BTreeMap;

use rusqlite::types::ValueRef;
use rusqlite::Connection;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::analysis::scoring::Issue;
use crate::error::Result;
use crate::jsonfix::tidy_f64;
use crate::Core;

const FOCAL_LABELS: [&str; 5] = ["<24mm", "24-35mm", "36-70mm", "71-135mm", ">135mm"];
const SHUTTER_LABELS: [&str; 4] = ["<1/60s", "1/60-1/250s", "1/250-1/1000s", ">1/1000s"];

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct FocalBucket {
    pub label: String,
    pub count: usize,
    pub blurry: usize,
    pub avg_score: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct ShutterBucket {
    pub label: String,
    pub count: usize,
    pub blurry: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct CoachTip {
    pub kind: String,
    pub key: String,
    pub params: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct SessionInsights {
    pub total: usize,
    pub analyzed: usize,
    pub avg_score: Option<f64>,
    pub issue_counts: BTreeMap<String, usize>,
    pub focal_buckets: Vec<FocalBucket>,
    pub shutter_buckets: Vec<ShutterBucket>,
    pub tips: Vec<CoachTip>,
}

/// One photo's metadata and analysis summary fed into [`compute_insights`].
#[derive(Debug, Clone, Default)]
pub struct PhotoInsightInput {
    pub analyzed: bool,
    pub ai_score: Option<f64>,
    pub issues_mask: i64,
    pub focal_mm: Option<f64>,
    pub shutter_s: Option<f64>,
}

/// Parses a shutter speed string such as `"1/125"`, `"0.5"`, or `"1/125s"` into seconds.
pub fn parse_shutter(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let s = s.strip_suffix(['s', 'S']).unwrap_or(s).trim();
    if s.is_empty() {
        return None;
    }
    let secs = if let Some((num, den)) = s.split_once('/') {
        let n: f64 = num.trim().parse().ok()?;
        let d: f64 = den.trim().parse().ok()?;
        if !n.is_finite() || !d.is_finite() || n <= 0.0 || d <= 0.0 {
            return None;
        }
        n / d
    } else {
        let v: f64 = s.parse().ok()?;
        if !v.is_finite() || v <= 0.0 {
            return None;
        }
        v
    };
    Some(secs)
}

fn parse_focal_text(raw: &str) -> Option<f64> {
    let s = raw.trim();
    let s = s
        .strip_suffix("mm")
        .or_else(|| s.strip_suffix("MM"))
        .unwrap_or(s)
        .trim();
    let v: f64 = s.parse().ok()?;
    (v.is_finite() && v > 0.0).then_some(v)
}

fn read_shutter_col(val: ValueRef<'_>) -> Option<f64> {
    match val {
        ValueRef::Real(v) => (v.is_finite() && v > 0.0).then_some(v),
        ValueRef::Integer(v) => (v > 0).then_some(v as f64),
        ValueRef::Text(b) => std::str::from_utf8(b).ok().and_then(parse_shutter),
        _ => None,
    }
}

fn read_focal_col(val: ValueRef<'_>) -> Option<f64> {
    match val {
        ValueRef::Real(v) => (v.is_finite() && v > 0.0).then_some(v),
        ValueRef::Integer(v) => (v > 0).then_some(v as f64),
        ValueRef::Text(b) => std::str::from_utf8(b).ok().and_then(parse_focal_text),
        _ => None,
    }
}

fn focal_bucket_idx(focal_mm: f64) -> Option<usize> {
    if !focal_mm.is_finite() || focal_mm <= 0.0 {
        return None;
    }
    Some(if focal_mm < 24.0 {
        0
    } else if focal_mm <= 35.0 {
        1
    } else if focal_mm <= 70.0 {
        2
    } else if focal_mm <= 135.0 {
        3
    } else {
        4
    })
}

fn shutter_bucket_idx(shutter_s: f64) -> Option<usize> {
    if !shutter_s.is_finite() || shutter_s <= 0.0 {
        return None;
    }
    // Small epsilon absorbs f32 -> f64 rounding of 1/60s (~0.016666668) when stored in SQLite.
    const SLOW_THAN_60: f64 = 1.0 / 60.0 + 1e-6;
    const FASTER_THAN_250: f64 = 1.0 / 250.0 - 1e-7;
    const FASTER_THAN_1000: f64 = 1.0 / 1000.0 - 1e-7;
    Some(if shutter_s > SLOW_THAN_60 {
        0
    } else if shutter_s >= FASTER_THAN_250 {
        1
    } else if shutter_s >= FASTER_THAN_1000 {
        2
    } else {
        3
    })
}

fn pct_round(num: usize, den: usize) -> usize {
    if den == 0 {
        0
    } else {
        ((num as f64 / den as f64) * 100.0).round() as usize
    }
}

/// Computes shooting coach insights from pure photo rows.
pub fn compute_insights(rows: &[PhotoInsightInput]) -> SessionInsights {
    let total = rows.len();
    let mut analyzed = 0usize;
    let mut score_sum = 0.0f64;
    let mut score_cnt = 0usize;
    let mut issue_counts: BTreeMap<String, usize> = BTreeMap::new();

    #[derive(Default)]
    struct FocalAcc {
        count: usize,
        blurry: usize,
        score_sum: f64,
        score_cnt: usize,
    }
    let mut focal_acc: [FocalAcc; 5] = Default::default();
    let mut shutter_acc: [(usize, usize); 4] = [(0, 0); 4];

    for r in rows {
        let is_analyzed = r.analyzed || r.ai_score.is_some();
        if is_analyzed {
            analyzed += 1;
        }
        let valid_score = r.ai_score.filter(|s| s.is_finite());
        if let Some(s) = valid_score {
            score_sum += s;
            score_cnt += 1;
        }
        let is_blurry = r.issues_mask & Issue::Blurry.bit() != 0;
        for issue in Issue::from_mask(r.issues_mask) {
            *issue_counts.entry(issue.key().to_string()).or_insert(0) += 1;
        }
        if let Some(idx) = r.focal_mm.and_then(focal_bucket_idx) {
            let acc = &mut focal_acc[idx];
            acc.count += 1;
            if is_blurry {
                acc.blurry += 1;
            }
            if let Some(s) = valid_score {
                acc.score_sum += s;
                acc.score_cnt += 1;
            }
        }
        if let Some(idx) = r.shutter_s.and_then(shutter_bucket_idx) {
            shutter_acc[idx].0 += 1;
            if is_blurry {
                shutter_acc[idx].1 += 1;
            }
        }
    }

    let avg_score = (score_cnt > 0).then(|| tidy_f64(score_sum / score_cnt as f64));
    let focal_buckets: Vec<FocalBucket> = FOCAL_LABELS
        .iter()
        .zip(focal_acc.iter())
        .map(|(label, acc)| FocalBucket {
            label: (*label).to_string(),
            count: acc.count,
            blurry: acc.blurry,
            avg_score: (acc.score_cnt > 0).then(|| tidy_f64(acc.score_sum / acc.score_cnt as f64)),
        })
        .collect();
    let shutter_buckets: Vec<ShutterBucket> = SHUTTER_LABELS
        .iter()
        .zip(shutter_acc.iter())
        .map(|(label, &(count, blurry))| ShutterBucket {
            label: (*label).to_string(),
            count,
            blurry,
        })
        .collect();

    let tips = build_tips(analyzed, &issue_counts, &focal_buckets, &shutter_buckets);

    SessionInsights {
        total,
        analyzed,
        avg_score,
        issue_counts,
        focal_buckets,
        shutter_buckets,
        tips,
    }
}

fn build_tips(
    analyzed: usize,
    issue_counts: &BTreeMap<String, usize>,
    focal_buckets: &[FocalBucket],
    shutter_buckets: &[ShutterBucket],
) -> Vec<CoachTip> {
    let mut tips = Vec::new();

    // 1. Focal range with high blur rate
    if let Some(b) = focal_buckets
        .iter()
        .filter(|b| b.count >= 2 && b.blurry >= 2 && (b.blurry as f64 / b.count as f64) >= 0.25)
        .max_by(|a, b| {
            let ra = a.blurry as f64 / a.count as f64;
            let rb = b.blurry as f64 / b.count as f64;
            ra.total_cmp(&rb).then(a.blurry.cmp(&b.blurry))
        })
    {
        tips.push(CoachTip {
            kind: "warning".into(),
            key: "blurry_focal".into(),
            params: json!({
                "focal": b.label,
                "blurry": b.blurry,
                "count": b.count,
                "pct": pct_round(b.blurry, b.count),
            }),
        });
    }

    // 2. Slow shutter (<1/60s) motion blur warning
    if let Some(slow) = shutter_buckets.first() {
        if slow.count >= 2 && slow.blurry >= 2 && (slow.blurry as f64 / slow.count as f64) >= 0.25 {
            tips.push(CoachTip {
                kind: "warning".into(),
                key: "slow_shutter".into(),
                params: json!({
                    "shutter": slow.label,
                    "blurry": slow.blurry,
                    "count": slow.count,
                    "pct": pct_round(slow.blurry, slow.count),
                }),
            });
        }
    }

    // 3. High closed-eyes ratio
    if analyzed > 0 {
        let closed = issue_counts.get("closed_eyes").copied().unwrap_or(0);
        if closed >= 2 && (closed as f64 / analyzed as f64) >= 0.15 {
            tips.push(CoachTip {
                kind: "warning".into(),
                key: "high_closed_eyes".into(),
                params: json!({
                    "count": closed,
                    "analyzed": analyzed,
                    "pct": pct_round(closed, analyzed),
                }),
            });
        }

        // 4. High overexposure ratio
        let over = issue_counts.get("overexposed").copied().unwrap_or(0);
        if over >= 2 && (over as f64 / analyzed as f64) >= 0.15 {
            tips.push(CoachTip {
                kind: "warning".into(),
                key: "high_overexposed".into(),
                params: json!({
                    "count": over,
                    "analyzed": analyzed,
                    "pct": pct_round(over, analyzed),
                }),
            });
        }
    }

    // 5. Best performing focal length bucket
    let scored_buckets: Vec<(&FocalBucket, f64)> = focal_buckets
        .iter()
        .filter(|b| b.count >= 2)
        .filter_map(|b| b.avg_score.map(|s| (b, s)))
        .collect();
    if let Some(&(best, score)) = scored_buckets
        .iter()
        .max_by(|(a, sa), (b, sb)| sa.total_cmp(sb).then(a.count.cmp(&b.count)))
    {
        if scored_buckets.len() >= 2 || score >= 0.55 {
            tips.push(CoachTip {
                kind: "positive".into(),
                key: "best_focal".into(),
                params: json!({
                    "focal": best.label,
                    "count": best.count,
                    "avg_score": score,
                }),
            });
        }
    }

    tips
}

pub(crate) fn session_insights_in(conn: &Connection, session_id: i64) -> Result<SessionInsights> {
    let mut st = conn.prepare(
        "SELECT COALESCE(p.analysis_version, 0), p.ai_score, COALESCE(p.issues, 0), p.focal, p.shutter
         FROM session_photo sp
         JOIN photo p ON p.id = sp.photo_id
         WHERE sp.session_id = ?1",
    )?;
    let rows = st
        .query_map([session_id], |r| {
            Ok(PhotoInsightInput {
                analyzed: r.get::<_, i64>(0)? > 0,
                ai_score: r.get(1)?,
                issues_mask: r.get(2)?,
                focal_mm: read_focal_col(r.get_ref(3)?),
                shutter_s: read_shutter_col(r.get_ref(4)?),
            })
        })?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    Ok(compute_insights(&rows))
}

impl Core {
    /// Computes shooting coach analytics for `session_id`: focal/shutter buckets, issue
    /// frequencies and actionable coaching tips.
    pub async fn session_insights(&self, session_id: i64) -> Result<SessionInsights> {
        self.session(session_id).await?;
        self.db
            .call(move |c| session_insights_in(c, session_id))
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rusqlite::params;

    use super::*;
    use crate::error::CoreError;
    use crate::fake_renderer::FakeRenderer;
    use crate::fake_worker::FakeWorker;
    use crate::testutil::FakeImaging;
    use crate::CoreConfig;

    #[test]
    fn parses_shutter_strings_and_buckets() {
        assert!((parse_shutter("1/125").unwrap() - 0.008).abs() < 1e-9);
        assert!((parse_shutter("0.5").unwrap() - 0.5).abs() < 1e-9);
        assert!((parse_shutter(" 1/60s ").unwrap() - 1.0 / 60.0).abs() < 1e-9);
        assert_eq!(parse_shutter("0"), None);
        assert_eq!(parse_shutter("1/0"), None);
        assert_eq!(parse_shutter("abc"), None);

        assert_eq!(shutter_bucket_idx(0.5), Some(0)); // <1/60s
        assert_eq!(shutter_bucket_idx(1.0 / 50.0), Some(0)); // <1/60s
        assert_eq!(shutter_bucket_idx(1.0f32 as f64 / 60.0f32 as f64), Some(1)); // 1/60s f32 rounding
        assert_eq!(shutter_bucket_idx(1.0 / 125.0), Some(1)); // 1/60-1/250s
        assert_eq!(shutter_bucket_idx(1.0 / 250.0), Some(1)); // 1/60-1/250s
        assert_eq!(shutter_bucket_idx(1.0 / 500.0), Some(2)); // 1/250-1/1000s
        assert_eq!(shutter_bucket_idx(1.0 / 1000.0), Some(2)); // 1/250-1/1000s
        assert_eq!(shutter_bucket_idx(1.0 / 2000.0), Some(3)); // >1/1000s
    }

    #[test]
    fn computes_buckets_issues_and_all_coach_tips() {
        let blur = Issue::Blurry.bit();
        let closed = Issue::ClosedEyes.bit();
        let over = Issue::Overexposed.bit();
        let rows = vec![
            // Slow shutter + telephoto (>135mm), blurry
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.25),
                issues_mask: blur,
                focal_mm: Some(200.0),
                shutter_s: Some(0.5),
            },
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.30),
                issues_mask: blur | over,
                focal_mm: Some(150.0),
                shutter_s: parse_shutter("1/30"),
            },
            // Sharp portrait range 71-135mm, fast shutter, some closed eyes + overexposed
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.85),
                issues_mask: 0,
                focal_mm: Some(85.0),
                shutter_s: parse_shutter("1/500"),
            },
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.90),
                issues_mask: 0,
                focal_mm: Some(85.0),
                shutter_s: parse_shutter("1/2000"),
            },
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.45),
                issues_mask: closed | over,
                focal_mm: Some(35.0),
                shutter_s: parse_shutter("1/125"),
            },
            PhotoInsightInput {
                analyzed: true,
                ai_score: Some(0.40),
                issues_mask: closed,
                focal_mm: Some(16.0),
                shutter_s: parse_shutter("1/125"),
            },
            // Unanalyzed photo
            PhotoInsightInput {
                analyzed: false,
                ai_score: None,
                issues_mask: 0,
                focal_mm: Some(50.0),
                shutter_s: None,
            },
        ];

        let out = compute_insights(&rows);
        assert_eq!(out.total, 7);
        assert_eq!(out.analyzed, 6);
        assert!((out.avg_score.unwrap() - (3.15 / 6.0)).abs() < 1e-6);
        assert_eq!(out.issue_counts.get("blurry"), Some(&2));
        assert_eq!(out.issue_counts.get("closed_eyes"), Some(&2));
        assert_eq!(out.issue_counts.get("overexposed"), Some(&2));

        assert_eq!(
            out.focal_buckets
                .iter()
                .map(|b| (b.label.as_str(), b.count, b.blurry))
                .collect::<Vec<_>>(),
            vec![
                ("<24mm", 1, 0),
                ("24-35mm", 1, 0),
                ("36-70mm", 1, 0),
                ("71-135mm", 2, 0),
                (">135mm", 2, 2),
            ]
        );
        assert_eq!(out.focal_buckets[3].avg_score, Some(0.875));
        assert_eq!(out.focal_buckets[2].avg_score, None);

        assert_eq!(
            out.shutter_buckets
                .iter()
                .map(|b| (b.label.as_str(), b.count, b.blurry))
                .collect::<Vec<_>>(),
            vec![
                ("<1/60s", 2, 2),
                ("1/60-1/250s", 2, 0),
                ("1/250-1/1000s", 1, 0),
                (">1/1000s", 1, 0),
            ]
        );

        let keys: Vec<&str> = out.tips.iter().map(|t| t.key.as_str()).collect();
        for expected in [
            "blurry_focal",
            "slow_shutter",
            "high_closed_eyes",
            "high_overexposed",
            "best_focal",
        ] {
            assert!(
                keys.contains(&expected),
                "missing tip {expected} in {keys:?}"
            );
        }
        let best = out.tips.iter().find(|t| t.key == "best_focal").unwrap();
        assert_eq!(best.params["focal"], "71-135mm");
    }

    #[tokio::test]
    async fn core_session_insights_reads_db_including_text_and_real_shutters() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::open(CoreConfig {
            data_dir: Some(dir.path().to_path_buf()),
            imaging: Arc::new(FakeImaging::new()),
            thumb_workers: Some(1),
            worker: Some(Arc::new(FakeWorker::default())),
            renderer: Some(Arc::new(FakeRenderer::default())),
            force_cpu: true,
        })
        .unwrap();

        assert!(matches!(
            core.session_insights(999).await,
            Err(CoreError::NotFound(_))
        ));

        core.db
            .call(|c| {
                c.execute(
                    "INSERT INTO root_folder(id, path, added_at) VALUES(1, '/r', 0)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO session(id, title, root_id, created_at) VALUES(1, 's1', 1, 0)",
                    [],
                )?;
                for (idx, (focal, shutter, score, issues, av)) in [
                    (Some(50.0), Some("1/125"), Some(0.8), 0i64, 2i64),
                    (Some(50.0), Some("0.5"), Some(0.4), Issue::Blurry.bit(), 2i64),
                    (Some(24.0), Some("1/2000"), Some(0.9), 0i64, 2i64),
                ]
                .into_iter()
                .enumerate()
                {
                    let name = format!("p{idx}.jpg");
                    c.execute(
                        "INSERT INTO photo(root_id, rel_path, file_name, fast_key, focal, shutter, ai_score, issues, analysis_version, meta_done)
                         VALUES(1, ?1, ?1, ?1, ?2, ?3, ?4, ?5, ?6, 1)",
                        params![name, focal, shutter, score, issues, av],
                    )?;
                    let pid = c.last_insert_rowid();
                    c.execute(
                        "INSERT INTO session_photo(session_id, photo_id) VALUES(1, ?1)",
                        [pid],
                    )?;
                }
                Ok(())
            })
            .await
            .unwrap();

        let insights = core.session_insights(1).await.unwrap();
        assert_eq!(insights.total, 3);
        assert_eq!(insights.analyzed, 3);
        assert_eq!(insights.shutter_buckets[0].count, 1); // "0.5"
        assert_eq!(insights.shutter_buckets[0].blurry, 1);
        assert_eq!(insights.shutter_buckets[1].count, 1); // "1/125"
        assert_eq!(insights.shutter_buckets[3].count, 1); // "1/2000"
                                                          // JSON contract serialises cleanly
        let json = serde_json::to_value(&insights).unwrap();
        assert_eq!(json["total"], 3);
        assert!(json["focal_buckets"].is_array());
        assert!(json["shutter_buckets"].is_array());
        assert!(json["tips"].is_array());
    }
}
