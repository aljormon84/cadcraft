//! Topographic contour line generator (`CONTOURS`).
//!
//! Slices selected `PolyfaceMesh` / `Face3d` surfaces (or all model-space meshes when nothing is
//! selected) at regular elevation intervals, chains triangle intersections into continuous 3D
//! polylines (`Polyline3d`), and places them on `<base>_MAJOR` and `<base>_MINOR` layers.

use std::collections::HashMap;

use cadcraft_doc::{Common, EntityKind, Handle, Layer, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde_json::{Value, json};

use super::{bad, targets};
use crate::{Accept, CommandSpec, Input, Interactive, Prompt, Result, Session, Step};

const DEFAULT_INTERVAL: f64 = 5.0;
const DEFAULT_MAJOR_EVERY: u32 = 5;
const MAX_CONTOUR_LEVELS: usize = 10_000;

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("contours", "Generate Contours", run_contours)
            .alias(&["contour", "isolines"])
            .params("{interval?: f64, major?: u32, minZ?: f64, maxZ?: f64, handles?: [handle], layer?: str}")
            .interactive(|_| Ok(Box::new(ContoursM))),
    ]
}

fn collect_triangles(s: &Session, filter: &[Handle]) -> Result<Vec<[Vec3; 3]>> {
    let st = s.state()?;
    let mut tris = Vec::new();
    let include_all = filter.is_empty();

    for ent in st.doc.model.iter() {
        if !include_all && !filter.contains(&ent.handle) {
            continue;
        }
        match &ent.kind {
            EntityKind::PolyfaceMesh(pm) => {
                for f in &pm.faces {
                    let v0 = f[0].unsigned_abs().checked_sub(1);
                    let v1 = f[1].unsigned_abs().checked_sub(1);
                    let v2 = f[2].unsigned_abs().checked_sub(1);
                    let v3 = if f[3] != 0 { f[3].unsigned_abs().checked_sub(1) } else { None };
                    if let (Some(a), Some(b), Some(c)) = (v0, v1, v2)
                        && let (Some(&pa), Some(&pb), Some(&pc)) =
                            (pm.vertices.get(a as usize), pm.vertices.get(b as usize), pm.vertices.get(c as usize))
                    {
                        tris.push([pa, pb, pc]);
                        if let Some(d_idx) = v3
                            && d_idx != c
                            && d_idx != a
                            && let Some(&pd) = pm.vertices.get(d_idx as usize)
                        {
                            tris.push([pa, pc, pd]);
                        }
                    }
                }
            }
            EntityKind::Face3d(f3) => {
                let [a, b, c, d] = f3.corners;
                tris.push([a, b, c]);
                if (d - c).len() > 1e-9 && (d - a).len() > 1e-9 {
                    tris.push([a, c, d]);
                }
            }
            _ => {}
        }
    }
    Ok(tris)
}

/// Intersect a triangle with horizontal plane `z = level`, returning a segment when crossed.
fn intersect_triangle_z(tri: [Vec3; 3], level: f64) -> Option<(Vec3, Vec3)> {
    // Symbolic perturbation avoids degenerate exact-vertex hits and double-counted shared edges.
    let eps = 1e-9;
    let dz = |p: Vec3| {
        let d = p.z - level;
        if d.abs() < eps { eps } else { d }
    };
    let d0 = dz(tri[0]);
    let d1 = dz(tri[1]);
    let d2 = dz(tri[2]);

    let mut crossings = [Vec3::ZERO; 2];
    let mut n = 0usize;
    let edges = [(tri[0], d0, tri[1], d1), (tri[1], d1, tri[2], d2), (tri[2], d2, tri[0], d0)];
    for (pa, da, pb, db) in edges {
        if (da > 0.0 && db < 0.0) || (da < 0.0 && db > 0.0) {
            let t = da / (da - db);
            let x = pa.x + t * (pb.x - pa.x);
            let y = pa.y + t * (pb.y - pa.y);
            if n < 2 {
                crossings[n] = Vec3::new(x, y, level);
                n += 1;
            }
        }
    }
    if n == 2 && (crossings[0] - crossings[1]).len() > 1e-9 {
        Some((crossings[0], crossings[1]))
    } else {
        None
    }
}

fn key_xy(p: Vec3) -> (i64, i64) {
    ((p.x * 1e5).round() as i64, (p.y * 1e5).round() as i64)
}

/// Chain unordered intersection segments at a single elevation into continuous polylines.
fn chain_segments(segments: &[(Vec3, Vec3)]) -> Vec<(Vec<Vec3>, bool)> {
    if segments.is_empty() {
        return Vec::new();
    }
    let mut adj: HashMap<(i64, i64), Vec<usize>> = HashMap::new();
    for (idx, &(a, b)) in segments.iter().enumerate() {
        adj.entry(key_xy(a)).or_default().push(idx);
        adj.entry(key_xy(b)).or_default().push(idx);
    }

    let mut used = vec![false; segments.len()];
    let mut out = Vec::new();

    let take_next = |end_pt: Vec3, used: &mut [bool], adj: &HashMap<(i64, i64), Vec<usize>>| -> Option<Vec3> {
        let k = key_xy(end_pt);
        let list = adj.get(&k)?;
        for &si in list {
            if !used[si] {
                used[si] = true;
                let (a, b) = segments[si];
                return Some(if key_xy(a) == k { b } else { a });
            }
        }
        None
    };

    for start_idx in 0..segments.len() {
        if used[start_idx] {
            continue;
        }
        used[start_idx] = true;
        let (a, b) = segments[start_idx];
        let mut chain = vec![a, b];

        // Extend forward from the tail
        while let Some(&tail) = chain.last() {
            if let Some(next_pt) = take_next(tail, &mut used, &adj) {
                chain.push(next_pt);
            } else {
                break;
            }
        }
        // Extend backward from the head
        chain.reverse();
        while let Some(&tail) = chain.last() {
            if let Some(next_pt) = take_next(tail, &mut used, &adj) {
                chain.push(next_pt);
            } else {
                break;
            }
        }

        let mut closed = false;
        if chain.len() >= 4
            && let (Some(&first), Some(&last)) = (chain.first(), chain.last())
            && key_xy(first) == key_xy(last)
        {
            closed = true;
            chain.pop();
        }
        if chain.len() >= 2 {
            out.push((chain, closed));
        }
    }
    out
}

fn ensure_layer(s: &mut Session, name: &str) -> Result<()> {
    let doc = s.doc_mut()?;
    if !doc.layers.iter().any(|l| l.name.eq_ignore_ascii_case(name)) {
        doc.layers.push(Layer::new(name));
    }
    Ok(())
}

fn run_contours(s: &mut Session, p: &Value) -> Result<Value> {
    let interval = p.get("interval").and_then(Value::as_f64).unwrap_or(DEFAULT_INTERVAL);
    if !interval.is_finite() || interval <= 0.0 {
        return Err(bad("contours", "`interval` must be a positive finite number"));
    }
    let major_every = p.get("major").and_then(Value::as_u64).and_then(|v| u32::try_from(v).ok()).unwrap_or(DEFAULT_MAJOR_EVERY).max(1);
    let base_layer = p.get("layer").and_then(Value::as_str).map(str::trim).filter(|l| !l.is_empty()).unwrap_or("CONTOURS");
    let major_layer = format!("{base_layer}_MAJOR");
    let minor_layer = format!("{base_layer}_MINOR");

    let filter = targets(s, p)?;
    let tris = collect_triangles(s, &filter)?;
    if tris.is_empty() {
        return Err(bad("contours", "no PolyfaceMesh or Face3d surfaces found in model space"));
    }

    let mut z_min = f64::INFINITY;
    let mut z_max = f64::NEG_INFINITY;
    for tri in &tris {
        for v in tri {
            if v.z < z_min {
                z_min = v.z;
            }
            if v.z > z_max {
                z_max = v.z;
            }
        }
    }
    if let Some(lo) = p.get("minZ").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        z_min = z_min.max(lo);
    }
    if let Some(hi) = p.get("maxZ").and_then(Value::as_f64).filter(|v| v.is_finite()) {
        z_max = z_max.min(hi);
    }
    if z_max <= z_min {
        return Err(bad("contours", "surface has no elevation range within [minZ, maxZ]"));
    }

    let first_k = (z_min / interval).ceil() as i64;
    let last_k = (z_max / interval).floor() as i64;
    if last_k < first_k {
        return Ok(json!({ "status": "ok", "interval": interval, "levels": 0, "contours": 0, "handles": [] }));
    }
    let level_count = (last_k - first_k + 1) as usize;
    if level_count > MAX_CONTOUR_LEVELS {
        return Err(bad("contours", format!("too many contour levels ({level_count} > {MAX_CONTOUR_LEVELS}); increase `interval`")));
    }

    ensure_layer(s, &major_layer)?;
    ensure_layer(s, &minor_layer)?;

    let mut created_handles = Vec::new();
    let mut levels_with_geometry = 0usize;

    for k in first_k..=last_k {
        let level = (k as f64) * interval;
        if level <= z_min + 1e-9 || level >= z_max - 1e-9 {
            continue;
        }
        let mut segs = Vec::new();
        for &tri in &tris {
            if let Some(seg) = intersect_triangle_z(tri, level) {
                segs.push(seg);
            }
        }
        if segs.is_empty() {
            continue;
        }
        levels_with_geometry += 1;
        let is_major = k.rem_euclid(i64::from(major_every)) == 0;
        let layer = if is_major { &major_layer } else { &minor_layer };
        let chains = chain_segments(&segs);
        for (points, closed) in chains {
            let doc = s.doc_mut()?;
            let h = doc.add(
                &Space::Model,
                Common { layer: layer.clone(), ..Common::default() },
                EntityKind::Polyline3d(Polyline3d { points, closed }),
            )?;
            created_handles.push(h.hex());
        }
    }

    Ok(json!({
        "status": "ok",
        "interval": interval,
        "levels": levels_with_geometry,
        "contours": created_handles.len(),
        "handles": created_handles,
    }))
}

struct ContoursM;

impl Interactive for ContoursM {
    fn name(&self) -> &'static str {
        "CONTOURS"
    }

    fn prompt(&self, _s: &Session) -> Prompt {
        Prompt::new("Specify contour interval <5.0>:", Accept::TEXT)
    }

    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let interval = match i {
            Input::Enter => DEFAULT_INTERVAL,
            Input::Text(t) => {
                let trimmed = t.trim();
                if trimmed.is_empty() {
                    DEFAULT_INTERVAL
                } else {
                    trimmed.parse::<f64>().map_err(|_| bad("contours", "enter a positive number for contour interval"))?
                }
            }
            _ => return Ok(Step::Continue),
        };
        let res = run_contours(s, &json!({ "interval": interval }))?;
        let count = res.get("contours").and_then(Value::as_u64).unwrap_or(0);
        let levels = res.get("levels").and_then(Value::as_u64).unwrap_or(0);
        s.log.push(format!("Generated {count} contour polylines across {levels} elevation levels (interval {interval})."));
        Ok(Step::Done)
    }
}

#[cfg(test)]
mod tests {
    use cadcraft_doc::PolyfaceMesh;

    use super::*;

    #[test]
    fn generates_closed_contours_on_pyramid_mesh_with_major_and_minor_layers() {
        let mut s = Session::new();
        s.new_drawing(true);

        // Pyramid from z=0 (20x20 base) to apex at (10,10,20)
        let pm = PolyfaceMesh {
            vertices: vec![
                Vec3::new(0.0, 0.0, 0.0),
                Vec3::new(20.0, 0.0, 0.0),
                Vec3::new(20.0, 20.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(10.0, 10.0, 20.0),
            ],
            faces: vec![[1, 2, 5, 0], [2, 3, 5, 0], [3, 4, 5, 0], [4, 1, 5, 0]],
        };
        s.add_entity(EntityKind::PolyfaceMesh(pm)).expect("add pyramid");

        let res = s.execute("contours", &json!({ "interval": 5.0, "major": 2 })).expect("run contours");
        assert_eq!(res["levels"], 3); // z = 5, 10, 15
        assert_eq!(res["contours"], 3);

        let st = s.state().expect("state");
        let polylines: Vec<_> = st
            .doc
            .model
            .iter()
            .filter_map(|e| match &e.kind {
                EntityKind::Polyline3d(pl) => Some((e.common.layer.as_str(), pl)),
                _ => None,
            })
            .collect();
        assert_eq!(polylines.len(), 3);

        let mut major_count = 0;
        let mut minor_count = 0;
        for (layer, pl) in polylines {
            assert!(pl.closed, "pyramid contours must be closed loops");
            assert!(pl.points.len() >= 4);
            let z = pl.points[0].z;
            assert!(pl.points.iter().all(|pt| (pt.z - z).abs() < 1e-6));
            if layer == "CONTOURS_MAJOR" {
                assert!((z - 10.0).abs() < 1e-6);
                major_count += 1;
            } else {
                assert_eq!(layer, "CONTOURS_MINOR");
                minor_count += 1;
            }
        }
        assert_eq!(major_count, 1);
        assert_eq!(minor_count, 2);
    }
}
