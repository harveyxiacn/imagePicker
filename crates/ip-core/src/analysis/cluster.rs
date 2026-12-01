//! Person clustering (docs/03 §4.3): per-burst face tracks (IoU + identity similarity), then
//! cross-burst centroid linkage. User constraints: locked faces keep their person (must-link),
//! faces of the same photo never share a person (cannot-link). Only sharp faces found people;
//! blurred, shaken or dark ones join a person afterwards ([`TrackInput::reliable`]).

use std::collections::HashSet;

use serde::Serialize;

use super::scoring::BLURRY_BELOW;
use super::vecs::{cosine, norm, normalize};

/// Default cosine similarity window for suggesting merges of split people.
pub const MERGE_SUGGEST_MIN_COS: f32 = 0.30;
pub const MERGE_SUGGEST_MAX_COS: f32 = 0.46;
/// Maximum number of merge suggestions returned at once.
pub const MERGE_SUGGEST_LIMIT: usize = 20;

#[derive(Debug, Clone, Serialize, PartialEq)]
pub struct MergeSuggestion {
    pub person_a: i64,
    pub person_b: i64,
    pub similarity: f32,
}

/// Finds unlinked pairs of people whose centroid cosine similarity falls within
/// `[min_cos, max_cos]`, sorted by descending similarity (at most [`MERGE_SUGGEST_LIMIT`] pairs).
pub fn suggest_merges(
    people: &[(i64, Vec<f32>, usize)],
    cannot_link: &HashSet<(i64, i64)>,
    min_cos: f32,
    max_cos: f32,
) -> Vec<MergeSuggestion> {
    if people.len() < 2 || min_cos > max_cos {
        return Vec::new();
    }
    let valid: Vec<usize> = people
        .iter()
        .enumerate()
        .filter(|(_, (_, emb, _))| !emb.is_empty() && norm(emb) >= 1e-12)
        .map(|(i, _)| i)
        .collect();

    let mut suggestions = Vec::new();
    let mut seen: HashSet<(i64, i64)> = HashSet::new();
    for (pos, &i) in valid.iter().enumerate() {
        let (id_a, ref emb_a, _) = people[i];
        for &j in &valid[pos + 1..] {
            let (id_b, ref emb_b, _) = people[j];
            if id_a == id_b || emb_a.len() != emb_b.len() {
                continue;
            }
            let (pa, pb) = if id_a < id_b {
                (id_a, id_b)
            } else {
                (id_b, id_a)
            };
            if cannot_link.contains(&(pa, pb))
                || cannot_link.contains(&(pb, pa))
                || !seen.insert((pa, pb))
            {
                continue;
            }
            let sim = cosine(emb_a, emb_b);
            if sim.is_finite() && sim >= min_cos && sim <= max_cos {
                suggestions.push(MergeSuggestion {
                    person_a: pa,
                    person_b: pb,
                    similarity: sim,
                });
            }
        }
    }
    suggestions.sort_by(|a, b| {
        b.similarity
            .total_cmp(&a.similarity)
            .then(a.person_a.cmp(&b.person_a))
            .then(a.person_b.cmp(&b.person_b))
    });
    suggestions.truncate(MERGE_SUGGEST_LIMIT);
    suggestions
}

/// Same person if the cosine of identity embeddings is at least this (AuraFace: same person
/// 0.43-0.66, different people < 0.2 on real photos).
pub const PERSON_COS: f32 = 0.38;
/// Within a burst a track continues with at least this similarity (or sufficient box overlap).
pub const TRACK_COS: f32 = 0.30;
pub const TRACK_STRONG_COS: f32 = 0.45;
/// A new (unnamed) person needs at least this many distinct photos; rarer faces stay unassigned.
pub const MIN_PHOTOS_NEW_PERSON: usize = 2;
/// People are human: YuNet also fires on dogs, cats, the back of a head or a face lost in the
/// dark, and AuraFace happily clusters those. The MediaPipe landmarker is the second opinion: a
/// cluster in which fewer than this share of the faces with a landmarker verdict were
/// recognised as a human face does not become (or join) a person ([`mostly_nonhuman`]). On the
/// 1000-photo library every multi-photo human person has share 1.0, the golden-retriever
/// cluster 0.2 (2 of 10 dog faces got a mesh) and a cluster of unreadable shadows 0.0.
pub const NONHUMAN_MAX_LANDMARK_SHARE: f64 = 0.5;
/// A face at least this sharp (`face.sharpness`, the blurry-tag threshold) is identity evidence
/// that may found or extend a person. A blurred, shaken or underexposed face has an identity
/// embedding of chance similarity to anyone's: on the 1000-photo library a shaken child, an
/// underexposed man and a shaken passer-by from three defect frames (sharpness 0.29 / 0.01 /
/// 0.10) became one person through a 0.380 pair and the centroid of that pair (0.399 to a face
/// 0.33 / 0.34 from both members). Such faces only join a person that sharp faces established
/// ([`cluster_tracks`]).
pub const MIN_IDENTITY_SHARPNESS: f64 = BLURRY_BELOW;

/// Is a face of this sharpness (None = not measured) identity evidence?
pub fn identity_evidence(sharpness: Option<f64>) -> bool {
    sharpness.is_none_or(|s| s >= MIN_IDENTITY_SHARPNESS)
}

/// `known` faces of a cluster with a landmarker verdict, `found` of them recognised as human:
/// is the cluster mostly not human? `false` without any verdict (no landmarker, lite profile).
pub fn mostly_nonhuman(known: usize, found: usize) -> bool {
    known > 0 && (found as f64) < NONHUMAN_MAX_LANDMARK_SHARE * known as f64
}

pub fn iou(a: &[f64; 4], b: &[f64; 4]) -> f64 {
    let (ax2, ay2, bx2, by2) = (a[0] + a[2], a[1] + a[3], b[0] + b[2], b[1] + b[3]);
    let iw = (ax2.min(bx2) - a[0].max(b[0])).max(0.0);
    let ih = (ay2.min(by2) - a[1].max(b[1])).max(0.0);
    let inter = iw * ih;
    let union = a[2] * a[3] + b[2] * b[3] - inter;
    if union <= 0.0 {
        0.0
    } else {
        inter / union
    }
}

#[derive(Debug, Clone)]
pub struct TrackFace {
    /// Position of the photo in the burst's time order.
    pub frame: usize,
    pub bbox: [f64; 4],
    pub emb: Option<Vec<f32>>,
}

struct Track {
    last_bbox: [f64; 4],
    sum: Option<Vec<f32>>,
    last_frame: usize,
}

impl Track {
    fn emb(&self) -> Option<Vec<f32>> {
        self.sum.clone().map(|mut v| {
            normalize(&mut v);
            v
        })
    }
}

/// Associates the faces of one burst into tracks (one person across frames); returns a track
/// index (0-based, in order of first appearance) for every face, in input order.
pub fn assign_tracks(faces: &[TrackFace]) -> Vec<usize> {
    let mut out = vec![usize::MAX; faces.len()];
    let mut tracks: Vec<Track> = Vec::new();
    let max_frame = faces.iter().map(|f| f.frame).max().unwrap_or(0);
    for frame in 0..=max_frame {
        let idx: Vec<usize> = (0..faces.len())
            .filter(|&i| faces[i].frame == frame)
            .collect();
        if idx.is_empty() {
            continue;
        }
        let mut cands: Vec<(f64, usize, usize)> = Vec::new(); // (score, face, track)
        for &fi in &idx {
            for (ti, t) in tracks.iter().enumerate() {
                let ov = iou(&faces[fi].bbox, &t.last_bbox);
                let cos = match (&faces[fi].emb, t.emb()) {
                    (Some(a), Some(b)) => Some(cosine(a, &b) as f64),
                    _ => None,
                };
                let ok = match cos {
                    Some(c) => {
                        c >= TRACK_STRONG_COS as f64 || (ov >= 0.15 && c >= TRACK_COS as f64)
                    }
                    None => ov >= 0.4,
                };
                if ok {
                    cands.push((cos.unwrap_or(0.0) + ov, fi, ti));
                }
            }
        }
        cands.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
        let mut used_tracks: HashSet<usize> = HashSet::new();
        for (_, fi, ti) in cands {
            if out[fi] != usize::MAX || used_tracks.contains(&ti) {
                continue;
            }
            out[fi] = ti;
            used_tracks.insert(ti);
        }
        for &fi in &idx {
            if out[fi] == usize::MAX {
                out[fi] = tracks.len();
                tracks.push(Track {
                    last_bbox: faces[fi].bbox,
                    sum: None,
                    last_frame: frame,
                });
            }
            let t = &mut tracks[out[fi]];
            t.last_bbox = faces[fi].bbox;
            t.last_frame = frame;
            if let Some(e) = &faces[fi].emb {
                match &mut t.sum {
                    Some(s) if s.len() == e.len() => s.iter_mut().zip(e).for_each(|(a, b)| *a += b),
                    _ => t.sum = Some(e.clone()),
                }
            }
        }
    }
    let _ = tracks.iter().map(|t| t.last_frame).max();
    out
}

#[derive(Debug, Clone)]
pub struct TrackInput {
    /// Mean identity embedding (L2-normalised); `None` = no identity available.
    pub emb: Option<Vec<f32>>,
    pub photos: HashSet<i64>,
    pub n_faces: usize,
    /// A user-assigned person: the track follows it.
    pub locked_person: Option<i64>,
    /// At least one face of the track is [`identity_evidence`]. Other tracks never found or merge
    /// people: they join an established person (a known one, or a new one spanning
    /// [`MIN_PHOTOS_NEW_PERSON`] photos of sharp faces) when its centre is close enough.
    pub reliable: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Assignment {
    /// An existing person.
    Person(i64),
    /// A new person; tracks with the same cluster id belong together.
    New(usize),
    /// Low-quality tracks that resemble each other across photos but matched no person: never a
    /// person, the group only feeds the non-human vote (docs/03 §4.3).
    Weak(usize),
    /// Not assigned (no identity embedding, or too rare to become a person).
    None,
}

struct Cluster {
    person: Option<i64>,
    sum: Vec<f32>,
    weight: f32,
    photos: HashSet<i64>,
    members: Vec<usize>,
}

impl Cluster {
    fn centroid(&self) -> Vec<f32> {
        let mut c = self.sum.clone();
        normalize(&mut c);
        c
    }
    fn add(&mut self, emb: &[f32], w: f32, photos: &HashSet<i64>, member: usize) {
        if self.sum.len() != emb.len() {
            self.sum = vec![0.0; emb.len()];
        }
        self.sum.iter_mut().zip(emb).for_each(|(a, b)| *a += b * w);
        self.weight += w;
        self.photos.extend(photos.iter().copied());
        self.members.push(member);
    }
}

/// Online centroid assignment: each track joins the most similar cluster at or above `threshold`
/// that shares no photo with it, else starts a new one (bigger tracks first).
fn assign_online(
    tracks: &[TrackInput],
    order: &[usize],
    clusters: &mut Vec<Cluster>,
    assigned: &mut [Option<usize>],
    threshold: f32,
) {
    for &ti in order {
        let t = &tracks[ti];
        let emb = t.emb.as_ref().unwrap();
        let mut best: Option<(f32, usize)> = None;
        for (ci, c) in clusters.iter().enumerate() {
            if c.sum.len() != emb.len() || c.weight <= 0.0 || !c.photos.is_disjoint(&t.photos) {
                continue;
            }
            let s = cosine(emb, &c.centroid());
            if s >= threshold && best.map(|(b, _)| s > b).unwrap_or(true) {
                best = Some((s, ci));
            }
        }
        let ci = match best {
            Some((_, ci)) => ci,
            None => {
                clusters.push(Cluster {
                    person: None,
                    sum: vec![0.0; emb.len()],
                    weight: 0.0,
                    photos: HashSet::new(),
                    members: Vec::new(),
                });
                clusters.len() - 1
            }
        };
        clusters[ci].add(emb, t.n_faces as f32, &t.photos, ti);
        assigned[ti] = Some(ci);
    }
}

/// `seeds` = (person id, centre) of known people. Returns one [`Assignment`] per track.
///
/// Reliable tracks (and locked ones) form the people: online centroid assignment, then merging
/// close centres. Unreliable tracks come last and only join an established person (seeded,
/// locked, or spanning [`MIN_PHOTOS_NEW_PERSON`] photos) without moving its centre; the rest are
/// grouped among themselves as [`Assignment::Weak`].
pub fn cluster_tracks(
    tracks: &[TrackInput],
    seeds: &[(i64, Vec<f32>)],
    threshold: f32,
) -> Vec<Assignment> {
    let mut clusters: Vec<Cluster> = seeds
        .iter()
        .map(|(pid, c)| {
            let mut sum = c.clone();
            normalize(&mut sum);
            Cluster {
                person: Some(*pid),
                sum,
                weight: 2.0,
                photos: HashSet::new(),
                members: Vec::new(),
            }
        })
        .collect();
    let mut assigned: Vec<Option<usize>> = vec![None; tracks.len()];

    // 1. locked tracks follow their person
    for (ti, t) in tracks.iter().enumerate() {
        let Some(pid) = t.locked_person else { continue };
        let ci = match clusters.iter().position(|c| c.person == Some(pid)) {
            Some(i) => i,
            None => {
                clusters.push(Cluster {
                    person: Some(pid),
                    sum: Vec::new(),
                    weight: 0.0,
                    photos: HashSet::new(),
                    members: Vec::new(),
                });
                clusters.len() - 1
            }
        };
        match &t.emb {
            // locked evidence refines the centre only mildly
            Some(e) => clusters[ci].add(e, t.n_faces as f32 * 0.5, &t.photos, ti),
            None => {
                clusters[ci].photos.extend(t.photos.iter().copied());
                clusters[ci].members.push(ti);
            }
        }
        assigned[ti] = Some(ci);
    }

    // 2. the reliable rest: online centroid assignment, bigger tracks first
    let mut order: Vec<usize> = (0..tracks.len())
        .filter(|&i| assigned[i].is_none() && tracks[i].emb.is_some())
        .collect();
    order.sort_by(|&a, &b| tracks[b].n_faces.cmp(&tracks[a].n_faces).then(a.cmp(&b)));
    let (reliable, weak): (Vec<usize>, Vec<usize>) =
        order.into_iter().partition(|&i| tracks[i].reliable);
    assign_online(tracks, &reliable, &mut clusters, &mut assigned, threshold);

    // 3. merge clusters whose centres are close (a person split by early order effects)
    let mut pairs: Vec<(f32, usize, usize)> = Vec::new();
    for i in 0..clusters.len() {
        for j in i + 1..clusters.len() {
            if clusters[i].weight <= 0.0
                || clusters[j].weight <= 0.0
                || clusters[i].sum.len() != clusters[j].sum.len()
            {
                continue;
            }
            if matches!((clusters[i].person, clusters[j].person), (Some(a), Some(b)) if a != b) {
                continue;
            }
            let s = cosine(&clusters[i].centroid(), &clusters[j].centroid());
            if s >= threshold {
                pairs.push((s, i, j));
            }
        }
    }
    pairs.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap());
    let mut parent: Vec<usize> = (0..clusters.len()).collect();
    fn find(p: &mut [usize], x: usize) -> usize {
        let mut r = x;
        while p[r] != r {
            r = p[r];
        }
        let mut c = x;
        while p[c] != r {
            let n = p[c];
            p[c] = r;
            c = n;
        }
        r
    }
    for (_, i, j) in pairs {
        let (a, b) = (find(&mut parent, i), find(&mut parent, j));
        if a == b {
            continue;
        }
        let (ca, cb) = (&clusters[a], &clusters[b]);
        if matches!((ca.person, cb.person), (Some(x), Some(y)) if x != y) {
            continue;
        }
        if !ca.photos.is_disjoint(&cb.photos) {
            continue; // cannot-link: the same photo contains both
        }
        if cosine(&ca.centroid(), &cb.centroid()) < threshold {
            continue;
        }
        // merge b into a (keep a known person if either has one)
        let moved = std::mem::replace(
            &mut clusters[b],
            Cluster {
                person: None,
                sum: Vec::new(),
                weight: 0.0,
                photos: HashSet::new(),
                members: Vec::new(),
            },
        );
        let a_ref = &mut clusters[a];
        if a_ref.person.is_none() {
            a_ref.person = moved.person;
        }
        if a_ref.sum.len() != moved.sum.len() {
            a_ref.sum = vec![0.0; moved.sum.len()];
        }
        a_ref
            .sum
            .iter_mut()
            .zip(&moved.sum)
            .for_each(|(x, y)| *x += y);
        a_ref.weight += moved.weight;
        a_ref.photos.extend(moved.photos);
        a_ref.members.extend(moved.members);
        parent[b] = a;
    }

    // 4. unreliable tracks join an established person; its centre stays as the sharp faces made it
    let centres: Vec<Option<Vec<f32>>> = clusters
        .iter()
        .enumerate()
        .map(|(ci, c)| {
            let established = c.person.is_some() || c.photos.len() >= MIN_PHOTOS_NEW_PERSON;
            (parent[ci] == ci && c.weight > 0.0 && established).then(|| c.centroid())
        })
        .collect();
    let mut leftover = Vec::new();
    for ti in weak {
        let t = &tracks[ti];
        let emb = t.emb.as_ref().unwrap();
        let mut best: Option<(f32, usize)> = None;
        for (ci, c) in centres.iter().enumerate() {
            let Some(c) = c else { continue };
            if c.len() != emb.len() || !clusters[ci].photos.is_disjoint(&t.photos) {
                continue;
            }
            let s = cosine(emb, c);
            if s >= threshold && best.map(|(b, _)| s > b).unwrap_or(true) {
                best = Some((s, ci));
            }
        }
        match best {
            Some((_, ci)) => {
                clusters[ci].photos.extend(t.photos.iter().copied());
                clusters[ci].members.push(ti);
                assigned[ti] = Some(ci);
            }
            None => leftover.push(ti),
        }
    }
    // 5. the rest group among themselves, for the non-human vote only
    let mut weak_clusters: Vec<Cluster> = Vec::new();
    let mut weak_of: Vec<Option<usize>> = vec![None; tracks.len()];
    assign_online(
        tracks,
        &leftover,
        &mut weak_clusters,
        &mut weak_of,
        threshold,
    );

    // 6. results
    let mut new_ids: Vec<Option<usize>> = vec![None; clusters.len()];
    let mut next_new = 0usize;
    let mut out = Vec::with_capacity(tracks.len());
    for (ti, t) in tracks.iter().enumerate() {
        let Some(c0) = assigned[ti] else {
            out.push(match weak_of[ti] {
                Some(w) if weak_clusters[w].photos.len() >= MIN_PHOTOS_NEW_PERSON => {
                    Assignment::Weak(w)
                }
                _ => Assignment::None,
            });
            continue;
        };
        let c = find(&mut parent, c0);
        let cl = &clusters[c];
        match cl.person {
            Some(pid) => out.push(Assignment::Person(pid)),
            None => {
                if cl.photos.len() < MIN_PHOTOS_NEW_PERSON && t.locked_person.is_none() {
                    out.push(Assignment::None);
                } else {
                    let id = *new_ids[c].get_or_insert_with(|| {
                        next_new += 1;
                        next_new - 1
                    });
                    out.push(Assignment::New(id));
                }
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mostly_nonhuman_needs_a_minority_of_human_meshes() {
        assert!(!mostly_nonhuman(0, 0), "no landmarker verdict: no opinion");
        assert!(mostly_nonhuman(10, 2), "the dog cluster");
        assert!(mostly_nonhuman(3, 0) && mostly_nonhuman(1, 0));
        assert!(!mostly_nonhuman(2, 1), "half recognised stays a person");
        assert!(!mostly_nonhuman(51, 46) && !mostly_nonhuman(1, 1));
    }

    fn v(angle: f32) -> Vec<f32> {
        let a = angle.to_radians();
        vec![a.cos(), a.sin(), 0.0]
    }

    fn tf(frame: usize, x: f64, emb: Option<Vec<f32>>) -> TrackFace {
        TrackFace {
            frame,
            bbox: [x, 0.3, 0.2, 0.3],
            emb,
        }
    }

    #[test]
    fn iou_basics() {
        let a = [0.0, 0.0, 0.5, 0.5];
        assert!((iou(&a, &a) - 1.0).abs() < 1e-9);
        assert_eq!(iou(&a, &[0.6, 0.6, 0.2, 0.2]), 0.0);
        assert!((iou(&a, &[0.25, 0.0, 0.5, 0.5]) - 1.0 / 3.0).abs() < 1e-9);
    }

    #[test]
    fn tracks_follow_people_across_frames() {
        // two people swapping sides between frames: embeddings keep them apart
        let faces = vec![
            tf(0, 0.1, Some(v(0.0))),
            tf(0, 0.6, Some(v(90.0))),
            tf(1, 0.6, Some(v(2.0))),  // person A moved right
            tf(1, 0.1, Some(v(88.0))), // person B moved left
            tf(2, 0.55, Some(v(1.0))),
        ];
        let t = assign_tracks(&faces);
        assert_eq!(t[0], t[2]);
        assert_eq!(t[0], t[4]);
        assert_eq!(t[1], t[3]);
        assert_ne!(t[0], t[1]);
    }

    #[test]
    fn tracks_without_identity_use_box_overlap() {
        let faces = vec![
            tf(0, 0.1, None),
            tf(0, 0.6, None),
            tf(1, 0.12, None),
            tf(1, 0.58, None),
        ];
        let t = assign_tracks(&faces);
        assert_eq!(t[0], t[2]);
        assert_eq!(t[1], t[3]);
        assert_ne!(t[0], t[1]);
    }

    #[test]
    fn two_faces_of_one_photo_never_share_a_track() {
        let faces = vec![
            tf(0, 0.1, Some(v(0.0))),
            tf(1, 0.1, Some(v(0.0))),
            tf(1, 0.12, Some(v(1.0))), // identical person twice in a frame (mirror?) -> separate tracks
        ];
        let t = assign_tracks(&faces);
        assert_ne!(t[1], t[2]);
    }

    fn tr(emb: Option<Vec<f32>>, photos: &[i64], locked: Option<i64>) -> TrackInput {
        TrackInput {
            emb,
            photos: photos.iter().copied().collect(),
            n_faces: photos.len(),
            locked_person: locked,
            reliable: true,
        }
    }

    fn blurred(emb: Vec<f32>, photos: &[i64]) -> TrackInput {
        TrackInput {
            reliable: false,
            ..tr(Some(emb), photos, None)
        }
    }

    #[test]
    fn identity_evidence_is_the_blurry_threshold() {
        assert!(identity_evidence(None), "not measured: as before");
        assert!(identity_evidence(Some(0.35)) && identity_evidence(Some(0.9)));
        // the three defect faces that made one person of a child and two men
        for s in [0.2926, 0.0113, 0.0953] {
            assert!(!identity_evidence(Some(s)));
        }
    }

    #[test]
    fn blurred_faces_never_found_a_person() {
        // a chance pair at the threshold and a third face that only matches their centroid
        // (0.33 / 0.34 to each member, 0.40 to the centre): one person before, none now
        let a = v(0.0);
        let b = v(67.5); // cos 0.383
        let c = vec![0.33, 0.2313, 0.9152]; // cos 0.33 / 0.34 to a / b, 0.40 to their centre
        let tracks = vec![blurred(a, &[1]), blurred(b, &[2]), blurred(c, &[3])];
        let out = cluster_tracks(&tracks, &[], PERSON_COS);
        assert!(
            out.iter()
                .all(|x| !matches!(x, Assignment::New(_) | Assignment::Person(_))),
            "{out:?}"
        );
        let reliable: Vec<TrackInput> = tracks
            .iter()
            .map(|t| TrackInput {
                reliable: true,
                ..t.clone()
            })
            .collect();
        let out = cluster_tracks(&reliable, &[], PERSON_COS);
        assert!(matches!(out[0], Assignment::New(_)), "the old behaviour");
        assert!(out[0] == out[1] && out[1] == out[2]);
    }

    #[test]
    fn blurred_faces_join_an_established_person_only() {
        let tracks = vec![
            tr(Some(v(0.0)), &[1, 2], None), // sharp faces of A in two photos
            blurred(v(20.0), &[3]),          // a blurred A
            tr(Some(v(90.0)), &[4], None),   // B, sharp, seen once
            blurred(v(92.0), &[5]),          // a blurred B: B is not established
            blurred(v(91.0), &[6]),          // another one
            blurred(v(10.0), &[2]),          // shares photo 2 with A: cannot-link
        ];
        let a = cluster_tracks(&tracks, &[], PERSON_COS);
        assert!(matches!(a[0], Assignment::New(_)));
        assert_eq!(a[1], a[0]);
        assert_eq!(a[2], Assignment::None, "one photo of B: not a person");
        assert!(matches!(a[3], Assignment::Weak(_)), "{:?}", a[3]);
        assert_eq!(a[3], a[4], "blurred look-alikes stay grouped for the vote");
        assert_ne!(a[5], a[0]);
        // a known person is established
        let a = cluster_tracks(&[blurred(v(5.0), &[9])], &[(10, v(0.0))], PERSON_COS);
        assert_eq!(a, vec![Assignment::Person(10)]);
    }

    #[test]
    fn same_people_across_bursts_cluster_together() {
        let tracks = vec![
            tr(Some(v(0.0)), &[1, 2], None),   // A in burst 1
            tr(Some(v(90.0)), &[1, 2], None),  // B in burst 1
            tr(Some(v(10.0)), &[3, 4], None),  // A in burst 2
            tr(Some(v(100.0)), &[3, 4], None), // B in burst 2
            tr(Some(v(200.0)), &[5], None),    // a stranger seen once
            tr(None, &[6, 7], None),           // no identity
        ];
        let a = cluster_tracks(&tracks, &[], PERSON_COS);
        assert_eq!(a[0], a[2]);
        assert_eq!(a[1], a[3]);
        assert_ne!(a[0], a[1]);
        assert!(matches!(a[0], Assignment::New(_)));
        assert_eq!(a[4], Assignment::None); // only one photo -> not a person
        assert_eq!(a[5], Assignment::None);
    }

    #[test]
    fn cannot_link_when_both_are_in_the_same_photo() {
        // two near-identical embeddings in one photo must not become one person
        let tracks = vec![
            tr(Some(v(0.0)), &[1, 2], None),
            tr(Some(v(5.0)), &[1, 2], None),
        ];
        let a = cluster_tracks(&tracks, &[], PERSON_COS);
        assert_ne!(a[0], a[1]);
    }

    #[test]
    fn existing_people_are_reused_and_locks_win() {
        let tracks = vec![
            tr(Some(v(5.0)), &[1], None),        // close to person 10
            tr(Some(v(95.0)), &[2], None),       // close to person 20
            tr(Some(v(5.0)), &[3, 4], Some(20)), // user says this is person 20 despite looking like 10
            tr(Some(v(250.0)), &[8], None),      // unknown, one photo
        ];
        let seeds = vec![(10, v(0.0)), (20, v(90.0))];
        let a = cluster_tracks(&tracks, &seeds, PERSON_COS);
        assert_eq!(a[0], Assignment::Person(10));
        assert_eq!(a[1], Assignment::Person(20));
        assert_eq!(a[2], Assignment::Person(20));
        assert_eq!(a[3], Assignment::None);
    }

    #[test]
    fn user_merge_constraint_keeps_dissimilar_tracks_together() {
        // after a manual merge both tracks are locked to person 7 although they look different
        let tracks = vec![
            tr(Some(v(0.0)), &[1, 2], Some(7)),
            tr(Some(v(120.0)), &[3, 4], Some(7)),
        ];
        let seeds = vec![(7, v(60.0))];
        let a = cluster_tracks(&tracks, &seeds, PERSON_COS);
        assert_eq!(a, vec![Assignment::Person(7), Assignment::Person(7)]);
    }

    #[test]
    fn two_known_people_never_merge() {
        let tracks: Vec<TrackInput> = vec![];
        let seeds = vec![(1, v(0.0)), (2, v(10.0))]; // very similar centres, different people
        assert!(cluster_tracks(&tracks, &seeds, PERSON_COS).is_empty());
        let tracks = vec![tr(Some(v(5.0)), &[1], None)];
        let a = cluster_tracks(&tracks, &seeds, PERSON_COS);
        assert!(matches!(
            a[0],
            Assignment::Person(1) | Assignment::Person(2)
        ));
    }

    #[test]
    fn suggest_merges_filters_range_cannot_link_and_sorts() {
        // cos(0, 69) ≈ 0.358, cos(0, 65) ≈ 0.423, cos(0, 60) = 0.50 (above 0.46), cos(0, 80) ≈ 0.174 (below 0.30)
        // Use orthogonal extra dims so pairs don't accidentally match each other unexpectedly.
        let emb_base = |x: f32, y: f32, z: f32| vec![x, y, z];
        let mut p1 = emb_base(1.0, 0.0, 0.0);
        let mut p2 = emb_base(0.35, 0.9367, 0.0); // cos with p1 = 0.35
        let mut p3 = emb_base(0.42, 0.0, 0.9075); // cos with p1 = 0.42, cos with p2 ≈ 0.147
        let mut p4 = emb_base(0.50, 0.8660, 0.0); // cos with p1 = 0.50 (>0.46), cos with p2 ≈ 0.986 (>0.46)
        let mut p5 = emb_base(0.20, 0.0, -0.9798); // cos with p1 = 0.20 (<0.30), cos with p3 ≈ -0.805
        for v in [&mut p1, &mut p2, &mut p3, &mut p4, &mut p5] {
            normalize(v);
        }
        let people = vec![
            (10, p1.clone(), 5),
            (20, p2.clone(), 3),
            (30, p3.clone(), 4),
            (40, p4, 2),
            (50, p5, 6),
        ];
        // No cannot_link: (10, 30) ~ 0.42, (10, 20) ~ 0.35 (and check p2 vs p4/p5 etc. — none else in [0.30, 0.46])
        let out = suggest_merges(&people, &HashSet::new(), 0.30, 0.46);
        assert_eq!(out.len(), 2, "{out:?}");
        assert_eq!((out[0].person_a, out[0].person_b), (10, 30));
        assert!((out[0].similarity - 0.42).abs() < 0.01);
        assert_eq!((out[1].person_a, out[1].person_b), (10, 20));
        assert!((out[1].similarity - 0.35).abs() < 0.01);

        // cannot_link given in reverse order (30, 10) still blocks (10, 30)
        let mut cl = HashSet::new();
        cl.insert((30, 10));
        let out = suggest_merges(&people, &cl, 0.30, 0.46);
        assert_eq!(out.len(), 1);
        assert_eq!((out[0].person_a, out[0].person_b), (10, 20));
    }

    #[test]
    fn suggest_merges_caps_at_20_and_handles_edge_cases() {
        // 1 central person (id 0) and 25 candidates in orthogonal directions with cosine 0.31..0.45
        let dim = 26;
        let mut anchor = vec![0.0f32; dim];
        anchor[0] = 1.0;
        let mut people = vec![(1, anchor, 10)];
        for k in 1..=25usize {
            let cos = 0.30 + k as f32 * 0.006; // 0.306 ..= 0.450
            let mut v = vec![0.0f32; dim];
            v[0] = cos;
            v[k] = (1.0 - cos * cos).sqrt();
            people.push((k as i64 + 1, v, k));
        }
        // Candidates 2..=26 are pairwise positive ~0.09..0.20 (<0.30), so only pairs with id 1 match.
        let out = suggest_merges(
            &people,
            &HashSet::new(),
            MERGE_SUGGEST_MIN_COS,
            MERGE_SUGGEST_MAX_COS,
        );
        assert_eq!(out.len(), MERGE_SUGGEST_LIMIT);
        assert_eq!(out[0].person_b, 26); // highest similarity (0.450)
        assert_eq!(out[19].person_b, 7); // 20th highest (0.336)
        assert!(out.windows(2).all(|w| w[0].similarity >= w[1].similarity));

        // Edge cases: empty, zero vectors, mismatched dimensions, inverted range
        assert!(suggest_merges(&[], &HashSet::new(), 0.30, 0.46).is_empty());
        assert!(suggest_merges(&people, &HashSet::new(), 0.50, 0.30).is_empty());
        let bad = vec![(1, vec![0.0, 0.0], 1), (2, vec![1.0, 0.0, 0.0], 1)];
        assert!(suggest_merges(&bad, &HashSet::new(), 0.0, 1.0).is_empty());
    }
}
