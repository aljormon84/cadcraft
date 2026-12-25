//! Bridge between document 3D entities (`PolyfaceMesh`, `Face3d`, extruded curves) and
//! `cadcraft_geom::csg3d::Mesh3d` for 3D booleans (`UNION`, `SUBTRACT`, `INTERSECT`),
//! `MASSPROP`, `SLICE`, and `CONVTOSOLID`.

use std::collections::HashMap;

use cadcraft_doc::{Entity, EntityKind, Face3d, PolyfaceMesh};
use cadcraft_geom::csg3d::Mesh3d;
use cadcraft_geom::{Mat4, Polyline, Vec3};

/// Convert a `Mesh3d` into a compact, vertex-deduplicated `PolyfaceMesh` (1-based DXF indices).
pub(crate) fn mesh_to_polyface(mesh: &Mesh3d) -> PolyfaceMesh {
    let mut vertices: Vec<Vec3> = Vec::new();
    let mut map: HashMap<(i64, i64, i64), i32> = HashMap::new();
    let mut faces: Vec<[i32; 4]> = Vec::with_capacity(mesh.tris.len());

    let mut intern = |p: Vec3| -> i32 {
        let key = ((p.x * 1e6).round() as i64, (p.y * 1e6).round() as i64, (p.z * 1e6).round() as i64);
        if let Some(&idx) = map.get(&key) {
            return idx;
        }
        vertices.push(p);
        let idx = vertices.len() as i32;
        map.insert(key, idx);
        idx
    };

    for &[a, b, c] in &mesh.tris {
        let i0 = intern(a);
        let i1 = intern(b);
        let i2 = intern(c);
        if i0 != i1 && i1 != i2 && i2 != i0 {
            faces.push([i0, i1, i2, 0]);
        }
    }
    PolyfaceMesh { vertices, faces }
}

/// Convert a `PolyfaceMesh` into a triangle `Mesh3d`.
pub(crate) fn polyface_to_mesh(pm: &PolyfaceMesh) -> Mesh3d {
    faces3d_to_mesh(&pm.faces3d())
}

/// Convert a list of `Face3d` records into a triangle `Mesh3d`.
pub(crate) fn faces3d_to_mesh(faces: &[Face3d]) -> Mesh3d {
    let mut tris = Vec::with_capacity(faces.len() * 2);
    for f in faces {
        let [a, b, c, d] = f.corners;
        if (b - a).cross(c - a).len() > 1e-12 {
            tris.push([a, b, c]);
        }
        if c != d && (c - a).cross(d - a).len() > 1e-12 {
            tris.push([a, c, d]);
        }
    }
    Mesh3d { tris }
}

/// Extrude a closed planar loop `(pts, z0, height)` into a closed solid `Mesh3d` (outward CCW).
pub(crate) fn extrude_closed_loop(pts: &[Vec3], off: Vec3) -> Option<Mesh3d> {
    if pts.len() < 3 || off.len() <= 1e-9 {
        return None;
    }
    let dir = off.normalized();
    // Compute signed area along `dir` to ensure bottom cap faces `-dir` and top cap faces `+dir`.
    let mut area_vec = Vec3::ZERO;
    let p0 = pts[0];
    for i in 1..pts.len() - 1 {
        area_vec = area_vec + (pts[i] - p0).cross(pts[i + 1] - p0);
    }
    let mut loop_pts: Vec<Vec3> = pts.to_vec();
    if area_vec.dot(dir) < 0.0 {
        loop_pts.reverse();
    }
    let n = loop_pts.len();
    let mut tris = Vec::with_capacity(n * 4);
    let b0 = loop_pts[0];
    let t0 = b0 + off;
    for i in 1..n - 1 {
        tris.push([b0, loop_pts[i + 1], loop_pts[i]]);
        tris.push([t0, loop_pts[i] + off, loop_pts[i + 1] + off]);
    }
    for i in 0..n {
        let j = (i + 1) % n;
        let (a, b) = (loop_pts[i], loop_pts[j]);
        let (ta, tb) = (a + off, b + off);
        tris.push([a, b, tb]);
        tris.push([a, tb, ta]);
    }
    Some(Mesh3d { tris })
}

/// Convert a single entity (`PolyfaceMesh`, `Face3d`, or closed `Circle`/`LwPolyline` with `THICKNESS`)
/// into a `Mesh3d` fragment.
pub(crate) fn entity_to_mesh(e: &Entity) -> Option<Mesh3d> {
    let ext = if e.common.extrusion.is_finite() && e.common.extrusion.len() > 1e-9 {
        e.common.extrusion.normalized()
    } else {
        Vec3::Z
    };
    let ocs = if (ext - Vec3::Z).len() <= 1e-9 { Mat4::IDENTITY } else { Mat4::ocs(ext) };
    let thick = e.common.thickness;

    match &e.kind {
        EntityKind::PolyfaceMesh(pm) => Some(polyface_to_mesh(pm)),
        EntityKind::Face3d(f) => Some(faces3d_to_mesh(std::slice::from_ref(f))),
        EntityKind::Circle(c) if thick.abs() > 1e-9 && c.radius > 1e-9 => {
            let n = 24usize;
            let pts: Vec<Vec3> = (0..n)
                .map(|i| {
                    let a = std::f64::consts::TAU * (i as f64) / (n as f64);
                    ocs.apply(c.center + Vec3::new(c.radius * a.cos(), c.radius * a.sin(), 0.0))
                })
                .collect();
            extrude_closed_loop(&pts, ext * thick)
        }
        EntityKind::LwPolyline(pl) if pl.closed && thick.abs() > 1e-9 && pl.vertices.len() >= 3 => {
            let poly = Polyline { vertices: pl.vertices.clone(), closed: true };
            let mut pts = Vec::new();
            for seg in poly.segments() {
                let mut sp = Vec::new();
                seg.tessellate(0.25, &mut sp);
                for q in sp.into_iter().take(1) {
                    pts.push(ocs.apply(Vec3::new(q.x, q.y, pl.elevation)));
                }
            }
            extrude_closed_loop(&pts, ext * thick)
        }
        _ => None,
    }
}
