//! 3D projected hit testing and window/crossing/polygon selection for non-Top model views.
//!
//! Invoked by `select::pick_in`, `select::pick_all_in`, `select::select_window_in`, and
//! `select::polygon_hits` when `space == Space::Model` and `!Camera3d::is_plan_top()`.
//! Top plan views remain on the 2D R-tree fast path with zero overhead.

use std::f64::consts::TAU;

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, MAX_BLOCK_DEPTH, Prim};
use cadcraft_geom::{Bounds2, Camera3d, Line, Mat4, Polyline, Vec2, Vec3, line_line, point_in_polygon};
use cadcraft_render::VisualStyle;

/// Maximum block entities expanded during a single 3D pick/select scan.
const MAX_EXPAND: usize = 8192;

/// Projected 3D geometry extracted from one entity for hit/window testing.
#[derive(Default)]
pub(crate) struct Geom3d {
    pub segs: Vec<(Vec3, Vec3)>,
    pub faces: Vec<Vec<Vec3>>,
    pub pts: Vec<Vec3>,
}

fn normalized_extrusion(v: Vec3) -> Vec3 {
    if v.is_finite() && v.len() > 1e-9 { v.normalized() } else { Vec3::Z }
}

/// Arbitrary-axis OCS basis matrix (DXF standard).
pub(crate) fn ocs_mat(ext: Vec3) -> Mat4 {
    let az = normalized_extrusion(ext);
    if (az - Vec3::Z).len() <= 1e-9 {
        return Mat4::IDENTITY;
    }
    Mat4::ocs(az)
}

fn push_loop(g: &mut Geom3d, pts: &[Vec3], closed: bool) {
    for w in pts.windows(2) {
        g.segs.push((w[0], w[1]));
    }
    if closed
        && pts.len() >= 2
        && let (Some(&last), Some(&first)) = (pts.last(), pts.first())
    {
        g.segs.push((last, first));
    }
}

fn push_extruded_loop(g: &mut Geom3d, pts: &[Vec3], closed: bool, off: Vec3) {
    push_loop(g, pts, closed);
    if off.len() <= 1e-9 {
        return;
    }
    let top: Vec<Vec3> = pts.iter().map(|&p| p + off).collect();
    push_loop(g, &top, closed);
    for w in pts.windows(2) {
        g.faces.push(vec![w[0], w[1], w[1] + off, w[0] + off]);
        g.segs.push((w[0], w[0] + off));
    }
    if let Some(&last) = pts.last() {
        g.segs.push((last, last + off));
        if closed && let Some(&first) = pts.first() {
            g.faces.push(vec![last, first, first + off, last + off]);
        }
    }
}

fn sample_arc(center: Vec3, radius: f64, start: f64, end: f64, steps: usize) -> Vec<Vec3> {
    let mut sweep = (end - start).rem_euclid(TAU);
    if sweep <= 1e-9 {
        sweep = TAU;
    }
    let n = steps.max(4);
    (0..=n)
        .map(|i| {
            let a = start + sweep * (i as f64) / (n as f64);
            Vec3::new(center.x + radius * a.cos(), center.y + radius * a.sin(), center.z)
        })
        .collect()
}

fn collect_curve_entity(e: &Entity, local_xf: &Mat4, thick_vec: Vec3, g: &mut Geom3d) -> bool {
    match &e.kind {
        EntityKind::Circle(c) => {
            let pts: Vec<Vec3> = sample_arc(c.center, c.radius, 0.0, TAU, 32).into_iter().map(|p| local_xf.apply(p)).collect();
            push_extruded_loop(g, &pts, false, thick_vec);
            true
        }
        EntityKind::Arc(a) => {
            let pts: Vec<Vec3> = sample_arc(a.center, a.radius, a.start, a.end, 24).into_iter().map(|p| local_xf.apply(p)).collect();
            push_extruded_loop(g, &pts, false, thick_vec);
            true
        }
        EntityKind::LwPolyline(pl) => {
            let poly = Polyline { vertices: pl.vertices.clone(), closed: pl.closed };
            let mut pts = Vec::new();
            for seg in poly.segments() {
                let mut seg_pts = Vec::new();
                seg.tessellate(0.25, &mut seg_pts);
                for q in seg_pts {
                    pts.push(local_xf.apply(Vec3::new(q.x, q.y, pl.elevation)));
                }
            }
            push_extruded_loop(g, &pts, pl.closed, thick_vec);
            true
        }
        EntityKind::Ellipse(el) => {
            let ext = normalized_extrusion(e.common.extrusion);
            let minor = ext.cross(el.major) * el.ratio;
            let mut sweep = (el.end - el.start).rem_euclid(TAU);
            if sweep <= 1e-9 {
                sweep = TAU;
            }
            let pts: Vec<Vec3> = (0..=32)
                .map(|i| {
                    let t = el.start + sweep * (i as f64) / 32.0;
                    local_xf.apply(el.center + el.major * t.cos() + minor * t.sin())
                })
                .collect();
            push_extruded_loop(g, &pts, false, thick_vec);
            true
        }
        _ => false,
    }
}

/// Extract 3D segments, faces, and points for an entity in world coordinates.
pub(crate) fn collect_entity_3d(d: &Drawing, e: &Entity, xf: &Mat4, depth: usize, expanded: &mut usize, g: &mut Geom3d) {
    if depth > MAX_BLOCK_DEPTH || *expanded >= MAX_EXPAND {
        return;
    }
    let ext = normalized_extrusion(e.common.extrusion);
    let thick = e.common.thickness;
    let ocs = ocs_mat(e.common.extrusion);
    let local_xf = xf.mul(&ocs);
    let thick_vec = if thick.abs() > 1e-9 { xf.apply(ext * thick) - xf.apply(Vec3::ZERO) } else { Vec3::ZERO };

    if collect_curve_entity(e, &local_xf, thick_vec, g) {
        return;
    }
    match &e.kind {
        EntityKind::Line(l) => {
            let a = xf.apply(l.a);
            let b = xf.apply(l.b);
            push_extruded_loop(g, &[a, b], false, thick_vec);
        }
        EntityKind::Point(p) => g.pts.push(xf.apply(p.p)),
        EntityKind::Polyline3d(pl) => {
            let pts: Vec<Vec3> = pl.points.iter().map(|&p| xf.apply(p)).collect();
            push_loop(g, &pts, pl.closed);
        }
        EntityKind::Face3d(f) => {
            let c = f.corners.map(|p| xf.apply(p));
            let is_tri = c[2] == c[3];
            let poly = if is_tri { vec![c[0], c[1], c[2]] } else { vec![c[0], c[1], c[2], c[3]] };
            let n = poly.len();
            for i in 0..n {
                if (f.hidden_edges & (1 << i)) == 0 {
                    g.segs.push((poly[i], poly[(i + 1) % n]));
                }
            }
            g.faces.push(poly);
        }
        EntityKind::PolyfaceMesh(pm) => {
            for f in pm.faces3d() {
                let c = f.corners.map(|p| xf.apply(p));
                let is_tri = c[2] == c[3];
                let poly = if is_tri { vec![c[0], c[1], c[2]] } else { vec![c[0], c[1], c[2], c[3]] };
                let n = poly.len();
                for i in 0..n {
                    if (f.hidden_edges & (1 << i)) == 0 {
                        g.segs.push((poly[i], poly[(i + 1) % n]));
                    }
                }
                g.faces.push(poly);
            }
        }
        EntityKind::Solid(s) | EntityKind::Trace(s) => {
            let c = s.corners.map(|p| local_xf.apply(p));
            let poly = vec![c[0], c[1], c[3], c[2]];
            push_loop(g, &poly, true);
            g.faces.push(poly);
        }
        EntityKind::Helix(h) => {
            let pts: Vec<Vec3> = h.spline().tessellate(0.25).into_iter().map(|p| xf.apply(p.to3(h.center.z))).collect();
            push_loop(g, &pts, false);
        }
        EntityKind::Insert(ins) => {
            if let Some(blk) = d.block(&ins.block) {
                let m = xf
                    .mul(&Mat4::translate(ins.insert))
                    .mul(&Mat4::rotate_axis(Vec3::ZERO, Vec3::Z, ins.rotation))
                    .mul(&Mat4::scale(ins.scale))
                    .mul(&Mat4::translate(-blk.base));
                for child in blk.entities.iter() {
                    if *expanded >= MAX_EXPAND {
                        break;
                    }
                    *expanded += 1;
                    collect_entity_3d(d, child, &m, depth + 1, expanded, g);
                }
            }
        }
        other => {
            for prim in other.prims() {
                match prim {
                    Prim::Seg(seg) => {
                        let mut pts = Vec::new();
                        seg.tessellate(0.25, &mut pts);
                        let p3: Vec<Vec3> = pts.into_iter().map(|q| xf.apply(Vec3::new(q.x, q.y, 0.0))).collect();
                        push_loop(g, &p3, false);
                    }
                    Prim::Spline(sp) => {
                        let p3: Vec<Vec3> = sp.tessellate(0.25).into_iter().map(|q| xf.apply(Vec3::new(q.x, q.y, 0.0))).collect();
                        push_loop(g, &p3, false);
                    }
                    Prim::Point(q) => g.pts.push(xf.apply(Vec3::new(q.x, q.y, 0.0))),
                    Prim::Fill(poly) => {
                        let p3: Vec<Vec3> = poly.into_iter().map(|q| xf.apply(Vec3::new(q.x, q.y, 0.0))).collect();
                        push_loop(g, &p3, true);
                        g.faces.push(p3);
                    }
                    Prim::Circle(c) => {
                        let mut pts = Vec::new();
                        c.tessellate(0.25, &mut pts);
                        let p3: Vec<Vec3> = pts.into_iter().map(|q| xf.apply(Vec3::new(q.x, q.y, 0.0))).collect();
                        push_loop(g, &p3, true);
                    }
                    Prim::Ellipse(el) => {
                        let mut pts = Vec::new();
                        el.tessellate(0.25, &mut pts);
                        let p3: Vec<Vec3> = pts.into_iter().map(|q| xf.apply(Vec3::new(q.x, q.y, 0.0))).collect();
                        push_loop(g, &p3, false);
                    }
                    Prim::Infinite { base, dir, ray } => {
                        let far = 1e6;
                        let a = if ray { base } else { base - dir * far };
                        let b = base + dir * far;
                        g.segs.push((xf.apply(Vec3::new(a.x, a.y, 0.0)), xf.apply(Vec3::new(b.x, b.y, 0.0))));
                    }
                }
            }
        }
    }
}

/// Closest point distance and interpolated depth along a projected 3D segment.
fn seg_hit_depth(a3: Vec3, b3: Vec3, cam: &Camera3d, p: Vec2, aperture: f64) -> Option<f64> {
    let (a, da) = cam.project_with_depth(a3);
    let (b, db) = cam.project_with_depth(b3);
    let ab = b - a;
    let l2 = ab.dot(ab);
    let t = if l2 > 1e-18 { ((p - a).dot(ab) / l2).clamp(0.0, 1.0) } else { 0.0 };
    let q = a + ab * t;
    if q.dist(p) <= aperture { Some(da + (db - da) * t) } else { None }
}

/// Depth of `p` inside a projected face polygon (interpolated on the face's 3D plane).
fn face_hit_depth(poly: &[Vec3], cam: &Camera3d, p: Vec2) -> Option<f64> {
    if poly.len() < 3 {
        return None;
    }
    let proj: Vec<Vec2> = poly.iter().map(|&v| cam.project(v)).collect();
    if !point_in_polygon(&proj, p) {
        return None;
    }
    let n = (poly[1] - poly[0]).cross(poly[2] - poly[0]);
    if n.len() > 1e-9
        && let Some(hit3) = cam.unproject_to_plane(p, poly[0], n.normalized())
    {
        return Some(cam.depth(hit3));
    }
    let avg = poly.iter().map(|&v| cam.depth(v)).sum::<f64>() / (poly.len() as f64);
    Some(avg)
}

fn entity_selectable_model(d: &Drawing, e: &Entity, frozen: &[String]) -> bool {
    if d.is_hidden_object(e.handle) || !e.common.visible {
        return false;
    }
    if frozen.iter().any(|f| f.eq_ignore_ascii_case(&e.common.layer)) {
        return false;
    }
    d.layer(&e.common.layer).is_none_or(|l| l.visible())
}

fn hit_entity_3d(d: &Drawing, e: &Entity, cam: &Camera3d, p: Vec2, aperture: f64, face_hits: bool) -> Option<f64> {
    let mut g = Geom3d::default();
    let mut expanded = 0;
    collect_entity_3d(d, e, &Mat4::IDENTITY, 0, &mut expanded, &mut g);
    let mut best: Option<f64> = None;
    let mut consider = |depth: f64| {
        if depth.is_finite() {
            best = Some(best.map_or(depth, |cur| cur.max(depth)));
        }
    };
    for &(a, b) in &g.segs {
        if let Some(depth) = seg_hit_depth(a, b, cam, p, aperture) {
            consider(depth);
        }
    }
    for &pt in &g.pts {
        let (q, depth) = cam.project_with_depth(pt);
        if q.dist(p) <= aperture {
            consider(depth);
        }
    }
    if face_hits {
        for face in &g.faces {
            if let Some(depth) = face_hit_depth(face, cam, p) {
                consider(depth);
            }
        }
    }
    best
}

/// Every model-space entity hit at projected camera coordinate `p`, closest to the viewer first.
pub(crate) fn pick_all_in_3d(d: &Drawing, frozen: &[String], cam: &Camera3d, p: Vec2, aperture: f64) -> Vec<Handle> {
    let face_hits = VisualStyle::parse(&d.header.visual_style()).needs_faces();
    let mut hits: Vec<(Handle, f64, usize)> = Vec::new();
    for (order, e) in d.model.iter().enumerate() {
        if !entity_selectable_model(d, e, frozen) {
            continue;
        }
        if let Some(depth) = hit_entity_3d(d, e, cam, p, aperture, face_hits) {
            hits.push((e.handle, depth, order));
        }
    }
    hits.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| b.2.cmp(&a.2)));
    hits.into_iter().map(|(h, _, _)| h).collect()
}

/// Frontmost model-space entity hit at projected camera coordinate `p`.
pub(crate) fn pick_in_3d(d: &Drawing, frozen: &[String], cam: &Camera3d, p: Vec2, aperture: f64) -> Option<Handle> {
    pick_all_in_3d(d, frozen, cam, p, aperture).into_iter().next()
}

fn seg_hits_box(a: Vec2, b: Vec2, bx: &Bounds2) -> bool {
    if bx.contains(a) || bx.contains(b) {
        return true;
    }
    let c = bx.corners();
    (0..4).any(|i| line_line(&Line::new(a, b), &Line::new(c[i], c[(i + 1) % 4])).is_some())
}

fn entity_in_window_3d(g: &Geom3d, cam: &Camera3d, bx: &Bounds2, crossing: bool) -> bool {
    let mut any = false;
    let mut all_in = true;
    for &(a3, b3) in &g.segs {
        let (a, b) = (cam.project(a3), cam.project(b3));
        any = true;
        if crossing {
            if seg_hits_box(a, b, bx) {
                return true;
            }
        } else if !(bx.contains(a) && bx.contains(b)) {
            all_in = false;
        }
    }
    for &p3 in &g.pts {
        let p = cam.project(p3);
        any = true;
        if crossing {
            if bx.contains(p) {
                return true;
            }
        } else if !bx.contains(p) {
            all_in = false;
        }
    }
    if crossing {
        let corners = bx.corners();
        for face in &g.faces {
            let proj: Vec<Vec2> = face.iter().map(|&v| cam.project(v)).collect();
            if corners.iter().any(|&c| point_in_polygon(&proj, c)) {
                return true;
            }
        }
        return false;
    }
    any && all_in
}

/// Window or crossing selection in projected 3D camera coordinates.
pub(crate) fn select_window_in_3d(d: &Drawing, frozen: &[String], cam: &Camera3d, bx: Bounds2, crossing: bool) -> Vec<Handle> {
    let mut out = Vec::new();
    for e in d.model.iter() {
        if !entity_selectable_model(d, e, frozen) {
            continue;
        }
        let mut g = Geom3d::default();
        let mut expanded = 0;
        collect_entity_3d(d, e, &Mat4::IDENTITY, 0, &mut expanded, &mut g);
        if entity_in_window_3d(&g, cam, &bx, crossing) {
            out.push(e.handle);
        }
    }
    out
}

fn seg_hits_poly(a: Vec2, b: Vec2, poly: &[Vec2], edges: &[Line]) -> bool {
    point_in_polygon(poly, a) || point_in_polygon(poly, b) || edges.iter().any(|e| line_line(&Line::new(a, b), e).is_some())
}

/// Polygon window/crossing (and turned window) selection in projected 3D camera coordinates.
pub(crate) fn select_polygon_in_3d(d: &Drawing, frozen: &[String], cam: &Camera3d, poly: &[Vec2], crossing: bool) -> Vec<Handle> {
    let (Some(&first), true) = (poly.first(), poly.len() >= 3) else { return Vec::new() };
    let edges: Vec<Line> =
        poly.windows(2).filter_map(|w| Some(Line::new(*w.first()?, *w.get(1)?))).chain(poly.last().map(|&l| Line::new(l, first))).collect();
    let mut out = Vec::new();
    for e in d.model.iter() {
        if !entity_selectable_model(d, e, frozen) {
            continue;
        }
        let mut g = Geom3d::default();
        let mut expanded = 0;
        collect_entity_3d(d, e, &Mat4::IDENTITY, 0, &mut expanded, &mut g);
        let mut any = false;
        let mut hit = false;
        let mut all_in = true;
        for &(a3, b3) in &g.segs {
            let (a, b) = (cam.project(a3), cam.project(b3));
            any = true;
            if crossing {
                if seg_hits_poly(a, b, poly, &edges) {
                    hit = true;
                    break;
                }
            } else if !(point_in_polygon(poly, a) && point_in_polygon(poly, b)) {
                all_in = false;
            }
        }
        if !hit {
            for &p3 in &g.pts {
                let p = cam.project(p3);
                any = true;
                if crossing {
                    if point_in_polygon(poly, p) {
                        hit = true;
                        break;
                    }
                } else if !point_in_polygon(poly, p) {
                    all_in = false;
                }
            }
        }
        if (crossing && hit) || (!crossing && any && all_in) {
            out.push(e.handle);
        }
    }
    out
}
