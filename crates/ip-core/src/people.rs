//! People merge suggestions (anti-split companion to [`crate::analysis::cluster`]).

use std::collections::HashSet;

use rusqlite::Connection;

pub use crate::analysis::cluster::{
    suggest_merges, MergeSuggestion, MERGE_SUGGEST_LIMIT, MERGE_SUGGEST_MAX_COS,
    MERGE_SUGGEST_MIN_COS,
};
use crate::analysis::vecs::decode_f16;
use crate::error::Result;
use crate::Core;

/// Reads unhidden people's identity centres and photo co-occurrence constraints for `session_id`,
/// returning pairs whose cosine similarity sits in `[MERGE_SUGGEST_MIN_COS, MERGE_SUGGEST_MAX_COS]`.
pub(crate) fn session_merge_suggestions(
    conn: &Connection,
    session_id: i64,
) -> Result<Vec<MergeSuggestion>> {
    let people: Vec<(i64, Vec<f32>, usize)> = {
        let mut st = conn.prepare(
            "SELECT pe.id, pe.center, COUNT(DISTINCT f.photo_id)
             FROM person pe
             JOIN face f ON f.person_id = pe.id
             JOIN session_photo sp ON sp.photo_id = f.photo_id AND sp.session_id = ?1
             WHERE pe.hidden = 0 AND pe.center IS NOT NULL
             GROUP BY pe.id
             ORDER BY pe.id",
        )?;
        let rows = st.query_map([session_id], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Vec<u8>>(1)?,
                r.get::<_, i64>(2)?,
            ))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, blob, count) = row?;
            let center = decode_f16(&blob);
            if !center.is_empty() {
                out.push((id, center, count.max(0) as usize));
            }
        }
        out
    };
    if people.len() < 2 {
        return Ok(Vec::new());
    }

    let cannot_link: HashSet<(i64, i64)> = {
        let mut st = conn.prepare(
            "SELECT DISTINCT f1.person_id, f2.person_id
             FROM face f1
             JOIN face f2 ON f1.photo_id = f2.photo_id AND f1.person_id < f2.person_id
             JOIN person pe1 ON pe1.id = f1.person_id AND pe1.hidden = 0
             JOIN person pe2 ON pe2.id = f2.person_id AND pe2.hidden = 0
             WHERE f1.person_id IS NOT NULL AND f2.person_id IS NOT NULL
               AND EXISTS (
                 SELECT 1 FROM face fp
                 JOIN session_photo sp ON sp.photo_id = fp.photo_id
                 WHERE sp.session_id = ?1 AND fp.person_id = f1.person_id
               )
               AND EXISTS (
                 SELECT 1 FROM face fp
                 JOIN session_photo sp ON sp.photo_id = fp.photo_id
                 WHERE sp.session_id = ?1 AND fp.person_id = f2.person_id
               )",
        )?;
        let rows = st.query_map([session_id], |r| {
            Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?))
        })?;
        rows.collect::<rusqlite::Result<HashSet<_>>>()?
    };

    Ok(suggest_merges(
        &people,
        &cannot_link,
        MERGE_SUGGEST_MIN_COS,
        MERGE_SUGGEST_MAX_COS,
    ))
}

impl Core {
    /// Suggests pairs of unhidden people in `session_id` that may be the same person split across
    /// clusters (`0.30 <= cos <= 0.46`, never appearing together in the same photo).
    pub async fn merge_suggestions(&self, session_id: i64) -> Result<Vec<MergeSuggestion>> {
        self.session(session_id).await?;
        if !self.settings().faces.enabled {
            return Ok(Vec::new());
        }
        self.db
            .call(move |c| session_merge_suggestions(c, session_id))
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

    fn open_core() -> (Arc<Core>, tempfile::TempDir) {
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
        (core, dir)
    }

    fn emb(mut v: [f32; 4]) -> Vec<u8> {
        normalize(&mut v);
        encode_f16(&v)
    }

    fn seed_session_photo(conn: &Connection, sid: i64, name: &str) -> i64 {
        conn.execute(
            "INSERT INTO photo(root_id, rel_path, file_name, fast_key, meta_done)
             VALUES(1, ?1, ?1, ?1, 1)",
            [name],
        )
        .unwrap();
        let pid = conn.last_insert_rowid();
        conn.execute(
            "INSERT INTO session_photo(session_id, photo_id) VALUES(?1, ?2)",
            [sid, pid],
        )
        .unwrap();
        pid
    }

    fn add_person(conn: &Connection, hidden: bool, center: Vec<u8>) -> i64 {
        conn.execute(
            "INSERT INTO person(hidden, center, created_at) VALUES(?1, ?2, 0)",
            params![hidden as i64, center],
        )
        .unwrap();
        conn.last_insert_rowid()
    }

    fn add_face(conn: &Connection, photo_id: i64, person_id: i64) {
        conn.execute(
            "INSERT INTO face(photo_id, person_id, bbox_x, bbox_y, bbox_w, bbox_h)
             VALUES(?1, ?2, 0.1, 0.1, 0.2, 0.2)",
            [photo_id, person_id],
        )
        .unwrap();
    }

    #[tokio::test]
    async fn merge_suggestions_respects_hidden_cannot_link_and_session_scope() {
        let (core, _dir) = open_core();
        assert!(matches!(
            core.merge_suggestions(999).await,
            Err(CoreError::NotFound(_))
        ));

        let (s1, p_a, p_b, p_c, p_hidden) = core
            .db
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
                    "INSERT INTO session(id, title, root_id, created_at) VALUES(2, 's2', 1, 0)",
                    [],
                )?;
                let ph1 = seed_session_photo(c, 1, "p1.jpg");
                let ph2 = seed_session_photo(c, 1, "p2.jpg");
                let ph3 = seed_session_photo(c, 1, "p3.jpg");
                let ph4 = seed_session_photo(c, 2, "p4.jpg");

                // a vs b: cos = 0.36 (candidate)
                // a vs c: cos = 0.42 (co-occur in ph3 -> cannot_link)
                // a vs hidden: cos = 0.40 (hidden -> excluded)
                // a vs other_session: cos = 0.38 (only in s2 -> excluded)
                let a = add_person(c, false, emb([1.0, 0.0, 0.0, 0.0]));
                let b = add_person(c, false, emb([0.36, 0.9330, 0.0, 0.0]));
                let cp = add_person(c, false, emb([0.42, 0.0, 0.9075, 0.0]));
                let hid = add_person(c, true, emb([0.40, 0.0, 0.0, 0.9165]));
                let other = add_person(c, false, emb([0.38, -0.9250, 0.0, 0.0]));

                add_face(c, ph1, a);
                add_face(c, ph2, b);
                add_face(c, ph3, a);
                add_face(c, ph3, cp); // cannot-link between a and cp
                add_face(c, ph1, hid);
                add_face(c, ph4, other);
                Ok((1, a, b, cp, hid))
            })
            .await
            .unwrap();

        let _ = (p_c, p_hidden);
        let res = core.merge_suggestions(s1).await.unwrap();
        assert_eq!(res.len(), 1, "{res:?}");
        assert_eq!((res[0].person_a, res[0].person_b), (p_a, p_b));
        assert!((res[0].similarity - 0.36).abs() < 0.01);
    }
}
