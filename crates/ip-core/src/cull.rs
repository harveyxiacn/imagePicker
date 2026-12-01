//! AI Story Culling (MMR diversity selection, `Core::story_cull`).

use std::collections::{HashMap, HashSet};

use rusqlite::Connection;
use serde::{Deserialize, Serialize};

use crate::analysis::scoring::Issue;
use crate::analysis::vecs::{cosine, decode_f16};
use crate::error::Result;
use crate::Core;

pub const MIN_STORY_COUNT: usize = 1;
pub const MAX_STORY_COUNT: usize = 60;
/// Penalty weight for maximum SigLIP2 cosine similarity to already-selected frames.
pub const MMR_SIM_WEIGHT: f64 = 0.60;
/// Coverage reward for introducing a new scene.
pub const MMR_SCENE_BONUS: f64 = 0.25;
/// Coverage reward per newly introduced person, capped at [`MMR_PERSON_BONUS_CAP`].
pub const MMR_PERSON_BONUS: f64 = 0.18;
pub const MMR_PERSON_BONUS_CAP: f64 = 0.36;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct StoryCullOut {
    pub photo_ids: Vec<i64>,
    pub covered_scenes: usize,
    pub covered_people: usize,
}

#[derive(Debug, Clone)]
pub struct CullCandidate {
    pub photo_id: i64,
    pub taken_at: Option<i64>,
    pub score: f64,
    pub flag: i64,
    pub has_hard_issue: bool,
    pub scene_id: Option<i64>,
    pub person_ids: Vec<i64>,
    pub embedding: Option<Vec<f32>>,
}

fn clean_score(x: f64) -> f64 {
    if x.is_finite() {
        x
    } else {
        0.0
    }
}

struct MmrState {
    target: usize,
    selected: Vec<usize>,
    covered_scenes: HashSet<i64>,
    covered_people: HashSet<i64>,
    max_sim: Vec<f64>,
}

impl MmrState {
    fn new(n_candidates: usize, target: usize) -> Self {
        Self {
            target,
            selected: Vec::with_capacity(target.min(n_candidates)),
            covered_scenes: HashSet::new(),
            covered_people: HashSet::new(),
            max_sim: vec![0.0; n_candidates],
        }
    }

    fn pick_from(
        &mut self,
        candidates: &[CullCandidate],
        pool: &mut Vec<usize>,
        other_pool: &[usize],
    ) {
        while self.selected.len() < self.target && !pool.is_empty() {
            let mut best_pos = 0usize;
            let mut best_mmr = f64::NEG_INFINITY;
            let mut best_q = f64::NEG_INFINITY;
            let mut best_t = i64::MAX;
            let mut best_id = i64::MAX;

            for (pos, &idx) in pool.iter().enumerate() {
                let c = &candidates[idx];
                let q = clean_score(c.score);
                let scene_bonus = match c.scene_id {
                    Some(sid) if !self.covered_scenes.contains(&sid) => MMR_SCENE_BONUS,
                    _ => 0.0,
                };
                let mut new_people = 0usize;
                for (k, &pid) in c.person_ids.iter().enumerate() {
                    if !self.covered_people.contains(&pid) && !c.person_ids[..k].contains(&pid) {
                        new_people += 1;
                    }
                }
                let person_bonus = (new_people as f64 * MMR_PERSON_BONUS).min(MMR_PERSON_BONUS_CAP);
                let mmr = q - MMR_SIM_WEIGHT * self.max_sim[idx] + scene_bonus + person_bonus;
                let t = c.taken_at.unwrap_or(i64::MAX);

                let better = mmr > best_mmr
                    || (mmr == best_mmr
                        && (q > best_q
                            || (q == best_q
                                && (t < best_t || (t == best_t && c.photo_id < best_id)))));
                if better {
                    best_pos = pos;
                    best_mmr = mmr;
                    best_q = q;
                    best_t = t;
                    best_id = c.photo_id;
                }
            }

            let picked_idx = pool.swap_remove(best_pos);
            self.selected.push(picked_idx);
            let picked = &candidates[picked_idx];
            if let Some(sid) = picked.scene_id {
                self.covered_scenes.insert(sid);
            }
            for &pid in &picked.person_ids {
                self.covered_people.insert(pid);
            }
            if let Some(ref picked_emb) = picked.embedding {
                if !picked_emb.is_empty() {
                    for &idx in pool.iter().chain(other_pool.iter()) {
                        if let Some(ref emb) = candidates[idx].embedding {
                            let sim = (cosine(emb, picked_emb) as f64).max(0.0);
                            if sim > self.max_sim[idx] {
                                self.max_sim[idx] = sim;
                            }
                        }
                    }
                }
            }
        }
    }
}

/// Selects up to `count.clamp(1, 60)` diverse, high-quality photos via Maximal Marginal Relevance
/// (quality + SigLIP2 dissimilarity + new scene/person coverage bonus), returning `photo_ids` in
/// ascending capture-time order.
///
/// Rejected photos (`flag == -1`) are always excluded. Photos with hard defects (`closed_eyes` /
/// `blurry`) are filtered out first and only used as a fallback if fewer than the requested count
/// of clean candidates exist.
pub fn mmr_select(candidates: &[CullCandidate], count: usize) -> StoryCullOut {
    let target = count.clamp(MIN_STORY_COUNT, MAX_STORY_COUNT);
    let mut strict: Vec<usize> = Vec::new();
    let mut relaxed: Vec<usize> = Vec::new();
    for (i, c) in candidates.iter().enumerate() {
        if c.flag == -1 {
            continue;
        }
        if c.has_hard_issue {
            relaxed.push(i);
        } else {
            strict.push(i);
        }
    }

    let mut state = MmrState::new(candidates.len(), target);
    state.pick_from(candidates, &mut strict, &relaxed);
    if state.selected.len() < target && !relaxed.is_empty() {
        state.pick_from(candidates, &mut relaxed, &[]);
    }

    state.selected.sort_by_key(|&i| {
        (
            candidates[i].taken_at.unwrap_or(i64::MAX),
            candidates[i].photo_id,
        )
    });

    StoryCullOut {
        photo_ids: state
            .selected
            .into_iter()
            .map(|i| candidates[i].photo_id)
            .collect(),
        covered_scenes: state.covered_scenes.len(),
        covered_people: state.covered_people.len(),
    }
}

pub(crate) fn story_cull_in(
    conn: &Connection,
    session_id: i64,
    count: usize,
    include_people: bool,
) -> Result<StoryCullOut> {
    let mut people_of_photo: HashMap<i64, Vec<i64>> = HashMap::new();
    if include_people {
        let mut st = conn.prepare(
            "SELECT DISTINCT f.photo_id, f.person_id
             FROM face f
             JOIN person pe ON pe.id = f.person_id
             JOIN session_photo sp ON sp.photo_id = f.photo_id
             WHERE sp.session_id = ?1
               AND f.person_id IS NOT NULL
               AND pe.hidden = 0
               AND f.nonhuman = 0",
        )?;
        let rows = st.query_map([session_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        for row in rows {
            let (photo_id, person_id) = row?;
            people_of_photo.entry(photo_id).or_default().push(person_id);
        }
    }

    let hard_mask = Issue::ClosedEyes.bit() | Issue::Blurry.bit();
    let mut st = conn.prepare(
        "SELECT p.id,
                CASE WHEN p.taken_at IS NOT NULL THEN
                  p.taken_at + COALESCE((SELECT o.offset_ms FROM session_device_offset o
                                         WHERE o.session_id = sp.session_id AND o.device_id = p.device_id), 0)
                END,
                p.ai_score,
                p.user_rating,
                COALESCE(p.flag, 0),
                COALESCE(p.issues, 0),
                b.scene_id,
                a.embedding
         FROM session_photo sp
         JOIN photo p ON p.id = sp.photo_id
         LEFT JOIN burst b ON b.id = p.burst_id
         LEFT JOIN analysis a ON a.photo_id = p.id
         WHERE sp.session_id = ?1 AND COALESCE(p.missing, 0) = 0",
    )?;
    let rows = st.query_map([session_id], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            r.get::<_, Option<i64>>(1)?,
            r.get::<_, Option<f64>>(2)?,
            r.get::<_, Option<i64>>(3)?,
            r.get::<_, i64>(4)?,
            r.get::<_, i64>(5)?,
            r.get::<_, Option<i64>>(6)?,
            r.get::<_, Option<Vec<u8>>>(7)?,
        ))
    })?;

    let mut candidates = Vec::new();
    for row in rows {
        let (photo_id, taken_at, ai_score, user_rating, flag, issues, scene_id, emb_blob) = row?;
        let base = ai_score
            .filter(|s| s.is_finite())
            .or_else(|| user_rating.map(|r| (r as f64 / 5.0).clamp(0.0, 1.0)))
            .unwrap_or(0.5)
            .clamp(0.0, 1.0);
        let pick_bonus = if flag == 1 { 0.10 } else { 0.0 };
        let rating_bonus = match user_rating {
            Some(r) if r >= 4 => (r - 3) as f64 * 0.04,
            _ => 0.0,
        };
        let score = (base + pick_bonus + rating_bonus).clamp(0.0, 1.18);
        let embedding = emb_blob
            .as_deref()
            .map(decode_f16)
            .filter(|v| !v.is_empty());

        candidates.push(CullCandidate {
            photo_id,
            taken_at,
            score,
            flag,
            has_hard_issue: (issues & hard_mask) != 0,
            scene_id,
            person_ids: people_of_photo.remove(&photo_id).unwrap_or_default(),
            embedding,
        });
    }

    Ok(mmr_select(&candidates, count))
}

impl Core {
    /// Selects a diverse, high-quality story highlight set of `count.clamp(1, 60)` photos from
    /// `session_id` using MMR, returned in chronological order.
    pub async fn story_cull(&self, session_id: i64, count: usize) -> Result<StoryCullOut> {
        self.session(session_id).await?;
        let include_people = self.settings().faces.enabled;
        self.db
            .call(move |c| story_cull_in(c, session_id, count, include_people))
            .await
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use rusqlite::params;

    use super::*;
    use crate::analysis::vecs::{encode_f16, normalize};
    use crate::error::CoreError;
    use crate::fake_renderer::FakeRenderer;
    use crate::fake_worker::FakeWorker;
    use crate::testutil::FakeImaging;
    use crate::CoreConfig;

    fn cand(
        id: i64,
        t: i64,
        score: f64,
        scene: Option<i64>,
        people: &[i64],
        emb: Option<[f32; 4]>,
    ) -> CullCandidate {
        let embedding = emb.map(|mut v| {
            normalize(&mut v);
            v.to_vec()
        });
        CullCandidate {
            photo_id: id,
            taken_at: Some(t),
            score,
            flag: 0,
            has_hard_issue: false,
            scene_id: scene,
            person_ids: people.to_vec(),
            embedding,
        }
    }

    #[test]
    fn mmr_prefers_diversity_scenes_people_and_sorts_chronologically() {
        let cands = vec![
            // Scene 1, Person 10, near-identical burst pair at t=300 and t=310
            cand(1, 300, 0.92, Some(1), &[10], Some([1.0, 0.0, 0.0, 0.0])),
            cand(2, 310, 0.90, Some(1), &[10], Some([0.99, 0.14, 0.0, 0.0])),
            // Scene 2, Person 20, earlier time t=100, slightly lower score -> wins #2 via MMR + coverage
            cand(3, 100, 0.78, Some(2), &[20], Some([0.0, 1.0, 0.0, 0.0])),
            // Scene 3, no person, t=200
            cand(4, 200, 0.75, Some(3), &[], Some([0.0, 0.0, 1.0, 0.0])),
        ];

        let out = mmr_select(&cands, 3);
        assert_eq!(out.photo_ids, vec![3, 4, 1]); // chronological t=100, 200, 300
        assert_eq!(out.covered_scenes, 3);
        assert_eq!(out.covered_people, 2);
    }

    #[test]
    fn mmr_filters_rejected_and_relaxes_hard_issues_when_short() {
        let mut rejected = cand(1, 100, 0.99, Some(1), &[1], None);
        rejected.flag = -1;

        let clean = cand(2, 200, 0.80, Some(1), &[1], None);

        let mut blurry = cand(3, 300, 0.85, Some(2), &[2], None);
        blurry.has_hard_issue = true;

        let mut closed = cand(4, 150, 0.70, Some(3), &[], None);
        closed.has_hard_issue = true;

        let cands = vec![rejected, clean, blurry, closed];

        // Ask for 1: only clean photo #2 is selected
        let one = mmr_select(&cands, 1);
        assert_eq!(one.photo_ids, vec![2]);

        // Ask for 3: #2 (clean) + #3 & #4 (relaxed hard issues), never #1 (flag == -1)
        let three = mmr_select(&cands, 3);
        assert_eq!(three.photo_ids, vec![4, 2, 3]);
        assert_eq!(three.covered_scenes, 3);
        assert_eq!(three.covered_people, 2);

        // Ask for 10: still never picks flag == -1
        let all = mmr_select(&cands, 10);
        assert_eq!(all.photo_ids, vec![4, 2, 3]);
    }

    #[test]
    fn mmr_clamps_count_between_1_and_60() {
        let cands: Vec<CullCandidate> = (1..=80)
            .map(|i| cand(i, i * 10, 0.5 + (i as f64) * 0.001, Some(i % 5), &[], None))
            .collect();
        assert_eq!(mmr_select(&cands, 0).photo_ids.len(), 1);
        assert_eq!(mmr_select(&cands, 200).photo_ids.len(), 60);
    }

    #[tokio::test]
    async fn core_story_cull_queries_scenes_people_and_embeddings() {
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
            core.story_cull(999, 5).await,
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
                c.execute(
                    "INSERT INTO scene(id, session_id, start_at, end_at) VALUES(10, 1, 100, 200)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO scene(id, session_id, start_at, end_at) VALUES(20, 1, 300, 400)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO burst(id, session_id, scene_id, size) VALUES(100, 1, 10, 2)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO burst(id, session_id, scene_id, size) VALUES(200, 1, 20, 1)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO person(id, hidden, created_at) VALUES(1, 0, 0)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO person(id, hidden, created_at) VALUES(2, 0, 0)",
                    [],
                )?;
                c.execute(
                    "INSERT INTO person(id, hidden, created_at) VALUES(3, 1, 0)",
                    [],
                )?;

                let add_photo = |name: &str,
                                 t: i64,
                                 score: f64,
                                 flag: i64,
                                 issues: i64,
                                 burst: i64,
                                 emb: [f32; 4]|
                 -> rusqlite::Result<i64> {
                    c.execute(
                        "INSERT INTO photo(root_id, rel_path, file_name, fast_key, taken_at, ai_score, flag, issues, burst_id, meta_done)
                         VALUES(1, ?1, ?1, ?1, ?2, ?3, ?4, ?5, ?6, 1)",
                        params![name, t, score, flag, issues, burst],
                    )?;
                    let pid = c.last_insert_rowid();
                    c.execute(
                        "INSERT INTO session_photo(session_id, photo_id) VALUES(1, ?1)",
                        [pid],
                    )?;
                    let mut v = emb;
                    normalize(&mut v);
                    c.execute(
                        "INSERT INTO analysis(photo_id, embedding) VALUES(?1, ?2)",
                        params![pid, encode_f16(&v)],
                    )?;
                    Ok(pid)
                };

                let p1 = add_photo("p1.jpg", 200, 0.90, 0, 0, 100, [1.0, 0.0, 0.0, 0.0])?;
                let p2 = add_photo("p2.jpg", 210, 0.89, 0, 0, 100, [0.99, 0.1, 0.0, 0.0])?;
                let p3 = add_photo("p3.jpg", 100, 0.78, 0, 0, 200, [0.0, 1.0, 0.0, 0.0])?;
                let _p_rej = add_photo("p4.jpg", 50, 0.99, -1, 0, 200, [0.0, 0.0, 1.0, 0.0])?;

                c.execute(
                    "INSERT INTO face(photo_id, person_id) VALUES(?1, 1)",
                    [p1],
                )?;
                c.execute(
                    "INSERT INTO face(photo_id, person_id) VALUES(?1, 1)",
                    [p2],
                )?;
                c.execute(
                    "INSERT INTO face(photo_id, person_id) VALUES(?1, 2)",
                    [p3],
                )?;
                // hidden person should not be counted
                c.execute(
                    "INSERT INTO face(photo_id, person_id) VALUES(?1, 3)",
                    [p3],
                )?;
                Ok(())
            })
            .await
            .unwrap();

        let res = core.story_cull(1, 2).await.unwrap();
        // p3 (t=100, scene 20, person 2) and p1 (t=200, scene 10, person 1)
        assert_eq!(res.photo_ids, vec![3, 1]);
        assert_eq!(res.covered_scenes, 2);
        assert_eq!(res.covered_people, 2);
    }
}
