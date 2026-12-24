//! Scenes (Cull's grid, Group by Scenes; decided 2026-11-22): the event's bursts grouped by how
//! alike they look, so a session on one kingfisher, then one on a black kite, show as two scenes.
//!
//! Each burst is the mean of its photos' scene vectors (the whole frame and the subject's square,
//! `pickadee_engine::scene`; only a few frames per burst have them). Two bursts are alike by the cosine
//! of their frames, averaged with that of their subjects when both have one. Bursts are joined by
//! average linkage across the whole day (a scene the user came back to after a break is one scene)
//! while they are at least `JOIN` alike; the nearest-neighbour chain finds the same groups as joining
//! the closest pair again and again, in quadratic time. A burst with no vector goes with the nearest
//! burst in time that has one.
//!
//! Then a small scene with no animal in it (the kingfisher's tree, empty for a moment) joins the
//! scene it looks like, but only when its bursts are as alike to that scene's closest bursts as two
//! bursts of one scene: no stray burst in an unrelated scene. A scene is named by the species most
//! photographed in it (the engine's first guess per photo), else "No animal" and its time.
//!
//! The user's moves (`Library::move_to_scene`) come last: a burst goes to the scene of the photo it
//! was moved to, or into a scene of its own.

use std::collections::HashMap;

use anyhow::Result;
use pickadee_engine::scene as model;
use pickadee_library::scene::SceneMove;
use pickadee_library::{EventId, Library, PhotoId};
use serde::Serialize;

/// How alike two bursts of one scene are, at least (cosine of their scene vectors).
pub const JOIN: f32 = 0.85;
/// A scene with no animal this small may join another one.
const SMALL: usize = 3;
/// A burst is compared with this many closest bursts of a scene it may join.
const TOP: usize = 3;
/// The name of a scene with no animal in it.
const NO_ANIMAL: &str = "No animal";

/// One burst, as the grouping takes it.
#[derive(Clone, Debug, Default)]
pub struct BurstIn {
    pub id: i64,
    pub photos: Vec<PhotoId>,
    /// The mean of its photos' frame vectors, unit length; None without one.
    pub frame: Option<Vec<f32>>,
    pub subject: Option<Vec<f32>>,
    /// Its photos' first species guesses (name, probability).
    pub species: Vec<(String, f64)>,
    /// When its first photo was taken, "HH:MM" (the camera's time).
    pub time: String,
}

impl BurstIn {
    fn has_vector(&self) -> bool {
        self.frame.is_some()
    }
}

/// A scene as the grid shows it.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Scene {
    /// Stable while the scenes don't change: its first burst's first photo.
    pub key: String,
    pub label: String,
    /// Its bursts, by id, in capture order.
    pub bursts: Vec<i64>,
    /// "HH:MM" of its first and last bursts.
    pub from: String,
    pub to: String,
    /// Bursts the user moved into it.
    pub moved_in: usize,
    /// A photo of it, to move bursts to (`move_to_scene`'s target).
    pub anchor: i64,
}

fn dot(a: &[f32], b: &[f32]) -> f32 {
    a.iter().zip(b).map(|(x, y)| x * y).sum()
}

/// How alike two bursts are: their frames' cosine, averaged with their subjects' when both have one.
fn alike(a: &BurstIn, b: &BurstIn) -> f32 {
    let (Some(fa), Some(fb)) = (&a.frame, &b.frame) else { return -1.0 };
    let f = dot(fa, fb);
    match (&a.subject, &b.subject) {
        (Some(sa), Some(sb)) => (f + dot(sa, sb)) / 2.0,
        _ => f,
    }
}

/// The mean of unit vectors, unit length again; None for none.
pub fn mean(vs: &[Vec<f32>]) -> Option<Vec<f32>> {
    let first = vs.first()?;
    let mut m = vec![0.0f32; first.len()];
    for v in vs {
        for (s, x) in m.iter_mut().zip(v) {
            *s += x;
        }
    }
    let n = m.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 {
        m.iter_mut().for_each(|x| *x /= n);
    }
    Some(m)
}

/// A float16 vector as unit-length float32.
pub fn unit(bytes: &[u8]) -> Vec<f32> {
    let v: Vec<f32> =
        bytes.chunks_exact(2).map(|c| pickadee_engine::species::f16_to_f32(u16::from_le_bytes([c[0], c[1]]))).collect();
    let n = v.iter().map(|x| x * x).sum::<f32>().sqrt();
    if n > 0.0 { v.iter().map(|x| x / n).collect() } else { v }
}

/// Average-linkage groups of `items` (indices into `bursts`) joined while at least `join` alike,
/// by the nearest-neighbour chain: each item's group, numbered from 0.
fn average_linkage(bursts: &[BurstIn], items: &[usize], join: f32) -> Vec<usize> {
    let n = items.len();
    // The similarity between live clusters, updated by Lance-Williams as they join.
    let mut s = vec![0.0f32; n * n];
    for i in 0..n {
        for j in i + 1..n {
            let v = alike(&bursts[items[i]], &bursts[items[j]]);
            s[i * n + j] = v;
            s[j * n + i] = v;
        }
    }
    let mut size = vec![1usize; n];
    let mut alive = vec![true; n];
    let mut parent: Vec<usize> = (0..n).collect();
    let mut chain: Vec<usize> = Vec::new();
    let mut left = n;
    // The whole tree is built, then cut at `join`: a pair found less alike than that may sit beside
    // closer pairs still to be found, and average linkage only ever joins less alike going up.
    let mut joins: Vec<(usize, usize, f32)> = Vec::new();
    while left > 1 {
        if chain.is_empty() {
            chain.push((0..n).find(|&i| alive[i]).unwrap());
        }
        let a = *chain.last().unwrap();
        let prev = if chain.len() > 1 { Some(chain[chain.len() - 2]) } else { None };
        // a's nearest live cluster; the one before it in the chain wins a tie.
        let mut best = prev;
        let mut bv = prev.map_or(f32::MIN, |p| s[a * n + p]);
        for c in 0..n {
            if alive[c] && c != a && s[a * n + c] > bv {
                bv = s[a * n + c];
                best = Some(c);
            }
        }
        let b = best.unwrap();
        if Some(b) != prev {
            chain.push(b);
            continue;
        }
        // a and b are each other's nearest: join them (into a).
        chain.pop();
        chain.pop();
        joins.push((a, b, bv));
        for c in 0..n {
            if alive[c] && c != a && c != b {
                let v = (size[a] as f32 * s[a * n + c] + size[b] as f32 * s[b * n + c]) / (size[a] + size[b]) as f32;
                s[a * n + c] = v;
                s[c * n + a] = v;
            }
        }
        size[a] += size[b];
        alive[b] = false;
        left -= 1;
    }
    // The cut: only the joins at least `join` alike.
    for (a, b, v) in joins {
        if v >= join {
            parent[b] = a;
        }
    }
    let root = |mut i: usize| {
        while parent[i] != i {
            i = parent[i];
        }
        i
    };
    let mut number = HashMap::new();
    (0..n)
        .map(|i| {
            let r = root(i);
            let k = number.len();
            *number.entry(r).or_insert(k)
        })
        .collect()
}

/// The species most photographed in these bursts (by photos, each burst at its most likely name),
/// casefolded together; None when none has an animal.
fn named(bursts: &[&BurstIn]) -> Option<String> {
    let mut count: HashMap<String, (String, usize)> = HashMap::new();
    for b in bursts {
        let mut by: HashMap<String, (String, f64)> = HashMap::new();
        for (name, p) in &b.species {
            let e = by.entry(name.to_lowercase()).or_insert((name.clone(), 0.0));
            e.1 += p;
        }
        if let Some((k, (name, _))) = by.into_iter().max_by(|x, y| x.1.1.total_cmp(&y.1.1)) {
            let e = count.entry(k).or_insert((name, 0));
            e.1 += b.photos.len();
        }
    }
    count.into_values().max_by_key(|(name, n)| (*n, std::cmp::Reverse(name.clone()))).map(|(name, _)| name)
}

/// The engine's scenes: each burst's scene number, from 0, in no particular order.
pub fn group(bursts: &[BurstIn]) -> Vec<usize> {
    let with: Vec<usize> = (0..bursts.len()).filter(|&i| bursts[i].has_vector()).collect();
    let mut scene = vec![usize::MAX; bursts.len()];
    if with.is_empty() {
        return scene;
    }
    for (k, g) in with.iter().zip(average_linkage(bursts, &with, JOIN)) {
        scene[*k] = g;
    }
    // No vector: the scene of the nearest burst in time (capture order) that has one.
    for i in 0..bursts.len() {
        if scene[i] == usize::MAX {
            let near = *with.iter().min_by_key(|&&j| (j as i64 - i as i64).abs()).unwrap();
            scene[i] = scene[near];
        }
    }
    // Small scenes with no animal join the one they look like, if they really do.
    let members = |scene: &[usize], s: usize| (0..bursts.len()).filter(|&i| scene[i] == s).collect::<Vec<_>>();
    let count = scene.iter().max().map_or(0, |m| m + 1);
    for s in 0..count {
        let mine = members(&scene, s);
        if mine.is_empty()
            || mine.len() > SMALL
            || named(&mine.iter().map(|&i| &bursts[i]).collect::<Vec<_>>()).is_some()
        {
            continue;
        }
        let mine_v: Vec<usize> = mine.iter().copied().filter(|&i| bursts[i].has_vector()).collect();
        let mut best: Option<(f32, usize)> = None;
        for t in 0..count {
            let theirs: Vec<usize> = members(&scene, t);
            if t == s || theirs.is_empty() || named(&theirs.iter().map(|&i| &bursts[i]).collect::<Vec<_>>()).is_none() {
                continue;
            }
            let theirs_v: Vec<usize> = theirs.into_iter().filter(|&i| bursts[i].has_vector()).collect();
            if mine_v.is_empty() || theirs_v.is_empty() {
                continue;
            }
            // Each of its bursts against that scene's closest few.
            let v = mine_v
                .iter()
                .map(|&x| {
                    let mut near: Vec<f32> = theirs_v.iter().map(|&y| alike(&bursts[x], &bursts[y])).collect();
                    near.sort_by(|a, b| b.total_cmp(a));
                    near.truncate(TOP);
                    near.iter().sum::<f32>() / near.len() as f32
                })
                .sum::<f32>()
                / mine_v.len() as f32;
            if best.is_none_or(|(bv, _)| v > bv) {
                best = Some((v, t));
            }
        }
        if let Some((v, t)) = best
            && v >= JOIN
        {
            for i in mine {
                scene[i] = t;
            }
        }
    }
    scene
}

/// The scenes with the user's moves: each burst's scene, the engine's or the user's.
pub fn scenes(bursts: &[BurstIn], moves: &HashMap<PhotoId, SceneMove>) -> Vec<Scene> {
    let engine = group(bursts);
    if engine.iter().all(|&s| s == usize::MAX) {
        return Vec::new();
    }
    // Scene keys: "s<n>" the engine's, "m<n>" the user's own.
    let mut key: Vec<String> = engine.iter().map(|s| format!("s{s}")).collect();
    let moved = |b: &BurstIn| b.photos.iter().find_map(|p| moves.get(p).copied());
    let burst_of: HashMap<PhotoId, usize> =
        bursts.iter().enumerate().flat_map(|(i, b)| b.photos.iter().map(move |p| (*p, i))).collect();
    for (i, b) in bursts.iter().enumerate() {
        if let Some(SceneMove::Made(m)) = moved(b) {
            key[i] = format!("m{m}");
        }
    }
    // Moves to another photo's scene, followed through bursts that were moved too (at most 8 hops,
    // and never round to itself).
    let target = |i: usize| match moved(&bursts[i]) {
        Some(SceneMove::To(p)) => burst_of.get(&p).copied().filter(|&t| t != i),
        _ => None,
    };
    let own = key.clone();
    let mut into = vec![false; bursts.len()];
    for i in 0..bursts.len() {
        let Some(mut t) = target(i) else { continue };
        for _ in 0..8 {
            match target(t) {
                Some(next) if next != i => t = next,
                _ => break,
            }
        }
        key[i] = own[t].clone();
        into[i] = key[i] != own[i];
    }
    let mut order: Vec<String> = Vec::new();
    let mut members: HashMap<String, Vec<usize>> = HashMap::new();
    for (i, k) in key.iter().enumerate() {
        if !members.contains_key(k) {
            order.push(k.clone());
        }
        members.entry(k.clone()).or_default().push(i);
    }
    order
        .into_iter()
        .map(|k| {
            let m = &members[&k];
            let list: Vec<&BurstIn> = m.iter().map(|&i| &bursts[i]).collect();
            let first = list[0];
            Scene {
                key: format!("{}:{}", k, first.photos.first().map_or(0, |p| p.0)),
                label: named(&list).unwrap_or_else(|| format!("{NO_ANIMAL} · {}", first.time)),
                bursts: list.iter().map(|b| b.id).collect(),
                from: first.time.clone(),
                to: list.last().unwrap().time.clone(),
                moved_in: m.iter().filter(|&&i| into[i]).count(),
                anchor: first.photos.first().map_or(0, |p| p.0),
            }
        })
        .collect()
}

/// The event's scenes as the grid shows them: its bursts in capture order, their vectors and the
/// engine's species, and the user's moves. Empty until the engine has embedded some of its photos.
pub fn event_scenes(lib: &Library, event: EventId) -> Result<Vec<Scene>> {
    let mut frames: HashMap<i64, Vec<Vec<f32>>> = HashMap::new();
    let mut subjects: HashMap<i64, Vec<Vec<f32>>> = HashMap::new();
    for r in lib.scene_vectors(model::MODEL, Some(event))? {
        let Some(b) = r.burst else { continue };
        frames.entry(b).or_default().push(unit(&r.frame));
        if let Some(s) = &r.subject {
            subjects.entry(b).or_default().push(unit(s));
        }
    }
    // The results and the capture times in one statement each, not one per photo.
    let results = lib.engine_results(event, pickadee_engine::ENGINE)?;
    let captured: HashMap<PhotoId, Option<chrono::NaiveDateTime>> =
        lib.photos(event)?.into_iter().map(|p| (p.id, p.captured)).collect();
    let mut bursts = Vec::new();
    for b in lib.bursts(event)? {
        let mut species = Vec::new();
        for p in &b.photos {
            if let Some(pickadee_library::EngineResult::Done(facts)) = results.get(p) {
                let v: serde_json::Value = serde_json::from_str(facts).unwrap_or_default();
                if let Some(g) = v["species"].get(0)
                    && let (Some(name), Some(prob)) = (g["name"].as_str(), g["p"].as_f64())
                {
                    species.push((name.to_string(), prob));
                }
            }
        }
        let time = b
            .photos
            .first()
            .and_then(|p| captured.get(p).copied().flatten())
            .map(|c| c.format("%H:%M").to_string())
            .unwrap_or_default();
        bursts.push(BurstIn {
            id: b.id,
            frame: frames.get(&b.id).and_then(|v| mean(v)),
            subject: subjects.get(&b.id).and_then(|v| mean(v)),
            photos: b.photos,
            species,
            time,
        });
    }
    Ok(scenes(&bursts, &lib.scene_moves(event)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A burst whose vector points `angle` radians round from the first axis, with `species`.
    fn b(id: i64, angle: f32, species: &str) -> BurstIn {
        BurstIn {
            id,
            photos: vec![PhotoId(id * 10), PhotoId(id * 10 + 1)],
            frame: Some(vec![angle.cos(), angle.sin(), 0.0]),
            subject: None,
            species: if species.is_empty() { vec![] } else { vec![(species.into(), 0.9), (species.into(), 0.8)] },
            time: format!("10:{id:02}"),
        }
    }

    #[test]
    fn alike_bursts_make_a_scene_even_across_a_break() {
        // Kingfisher, kite, kingfisher again: two scenes, the kingfisher's whole.
        let bursts = [
            b(1, 0.0, "Kingfisher"),
            b(2, 0.05, "Kingfisher"),
            b(3, 1.4, "Black kite"),
            b(4, 1.45, "Black kite"),
            b(5, 0.02, "Kingfisher"),
        ];
        let s = scenes(&bursts, &HashMap::new());
        let named: Vec<(&str, Vec<i64>)> = s.iter().map(|x| (x.label.as_str(), x.bursts.clone())).collect();
        assert_eq!(named, [("Kingfisher", vec![1, 2, 5]), ("Black kite", vec![3, 4])]);
        assert_eq!((s[0].from.as_str(), s[0].to.as_str()), ("10:01", "10:05"));
    }

    #[test]
    fn a_burst_without_a_vector_goes_with_the_nearest_in_time() {
        let mut lone = b(3, 0.0, "");
        lone.frame = None;
        let bursts = [b(1, 0.0, "Kingfisher"), b(2, 0.02, "Kingfisher"), lone, b(4, 1.4, "Black kite")];
        let s = scenes(&bursts, &HashMap::new());
        assert_eq!(s[0].bursts, vec![1, 2, 3]);
    }

    #[test]
    fn a_small_scene_with_no_animal_joins_only_the_scene_it_looks_like() {
        // The kingfisher's bursts spread over 0.45 rad; an empty branch at 0.8 is too unlike them on
        // average (0.825) to be in the scene, but as alike as its closest three (0.868): it joins.
        // An empty sky, far from everything, stays a scene of its own.
        let bursts = [
            b(1, 0.0, "Kingfisher"),
            b(2, 0.1, "Kingfisher"),
            b(3, 0.8, ""),
            b(4, 0.35, "Kingfisher"),
            b(5, 0.45, "Kingfisher"),
            b(6, 1.6, "Black kite"),
            b(7, 1.62, "Black kite"),
            b(8, 2.6, ""),
        ];
        let alone = average_linkage(&bursts, &[0, 1, 2, 3, 4], JOIN);
        assert_ne!(alone[2], alone[0], "not by the average alone");
        let s = scenes(&bursts, &HashMap::new());
        let named: Vec<(&str, Vec<i64>)> = s.iter().map(|x| (x.label.as_str(), x.bursts.clone())).collect();
        assert!(named.contains(&("Kingfisher", vec![1, 2, 3, 4, 5])), "{named:?}");
        assert!(named.contains(&("No animal · 10:08", vec![8])), "the sky stays on its own: {named:?}");
    }

    #[test]
    fn the_chain_finds_close_pairs_beyond_an_unlike_one() {
        // Two far groups: the chain may meet the unlike pair first, and must still join the close ones.
        let bursts = [b(1, 0.0, "A"), b(2, 3.0, "B"), b(3, 0.05, "A"), b(4, 3.02, "B")];
        let g = group(&bursts);
        assert_eq!((g[0] == g[2], g[1] == g[3], g[0] == g[1]), (true, true, false));
    }

    #[test]
    fn the_users_moves_come_last() {
        let bursts =
            [b(1, 0.0, "Kingfisher"), b(2, 0.02, "Kingfisher"), b(3, 1.4, "Black kite"), b(4, 1.42, "Black kite")];
        // Burst 2 to the kite's scene (any of its photos), burst 4 out on its own.
        let moves = HashMap::from([
            (PhotoId(20), SceneMove::To(PhotoId(31))),
            (PhotoId(21), SceneMove::To(PhotoId(31))),
            (PhotoId(40), SceneMove::Made(1)),
        ]);
        let s = scenes(&bursts, &moves);
        let named: Vec<(&str, Vec<i64>, usize)> =
            s.iter().map(|x| (x.label.as_str(), x.bursts.clone(), x.moved_in)).collect();
        assert_eq!(named, [("Kingfisher", vec![1], 0), ("Black kite", vec![2, 3], 1), ("Black kite", vec![4], 0)]);
        // A burst moved to a photo whose burst moved too goes where that one went.
        let chained =
            HashMap::from([(PhotoId(10), SceneMove::To(PhotoId(20))), (PhotoId(20), SceneMove::To(PhotoId(30)))]);
        let s = scenes(&bursts, &chained);
        assert_eq!(s.iter().find(|x| x.bursts.contains(&3)).unwrap().bursts, vec![1, 2, 3, 4]);
    }

    #[test]
    fn no_vector_no_scenes() {
        let mut a = b(1, 0.0, "Kingfisher");
        a.frame = None;
        assert!(scenes(&[a], &HashMap::new()).is_empty());
    }
}
