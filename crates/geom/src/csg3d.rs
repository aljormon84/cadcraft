//! Clean-room 3D Constructive Solid Geometry (BSP-tree booleans), exact closed-mesh slicing,
//! and analytical 3D mass properties (volume, surface area, centroid, bounding box, inertia).

use crate::{PI, TAU, Vec3};

/// Upper bound on intermediate/output polygons during a CSG operation to guard against hostile input.
pub const MAX_CSG_POLYS: usize = 32_768;
const MAX_BSP_DEPTH: usize = 64;
const PLANE_EPS: f64 = 1e-6;

/// Boolean operation on two closed 3D solids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BoolOp3d {
    Union,
    Subtract,
    Intersect,
}

/// Failure modes for 3D CSG operations.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CsgError {
    TooComplex,
    NonFinite,
}

/// A closed (or open) triangle mesh in 3D world coordinates, triangles wound CCW from outside.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Mesh3d {
    pub tris: Vec<[Vec3; 3]>,
}

/// Analytical mass properties of a closed 3D mesh (unit density).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MassProps3d {
    pub volume: f64,
    pub surface_area: f64,
    pub centroid: Vec3,
    pub min: Vec3,
    pub max: Vec3,
    /// Principal-axes-aligned diagonal moments of inertia `[Ixx, Iyy, Izz]` about the centroid.
    pub inertia: [f64; 3],
}

#[derive(Clone, Copy, Debug)]
struct Plane3 {
    normal: Vec3,
    w: f64,
}

impl Plane3 {
    fn from_points(a: Vec3, b: Vec3, c: Vec3) -> Option<Self> {
        let n = (b - a).cross(c - a);
        let len = n.len();
        if !len.is_finite() || len <= 1e-12 {
            return None;
        }
        let normal = n * (1.0 / len);
        let w = normal.dot(a);
        (normal.is_finite() && w.is_finite()).then_some(Self { normal, w })
    }

    fn flip(&mut self) {
        self.normal = -self.normal;
        self.w = -self.w;
    }
}

#[derive(Clone, Debug)]
struct Poly3 {
    verts: Vec<Vec3>,
    plane: Plane3,
}

impl Poly3 {
    fn from_verts(verts: Vec<Vec3>) -> Option<Self> {
        if verts.len() < 3 || !verts.iter().all(|v| v.is_finite()) {
            return None;
        }
        // Pick the first non-collinear triple to define the supporting plane.
        for i in 1..verts.len().saturating_sub(1) {
            if let Some(plane) = Plane3::from_points(verts[0], verts[i], verts[i + 1]) {
                return Some(Self { verts, plane });
            }
        }
        None
    }

    fn flip(&mut self) {
        self.verts.reverse();
        self.plane.flip();
    }
}

const COPLANAR: u8 = 0;
const FRONT: u8 = 1;
const BACK: u8 = 2;
const SPANNING: u8 = 3;

fn classify_poly(plane: &Plane3, poly: &Poly3) -> (u8, Vec<u8>) {
    let mut poly_type = 0u8;
    let mut types = Vec::with_capacity(poly.verts.len());
    for &v in &poly.verts {
        let t = plane.normal.dot(v) - plane.w;
        let vt = if t < -PLANE_EPS {
            BACK
        } else if t > PLANE_EPS {
            FRONT
        } else {
            COPLANAR
        };
        poly_type |= vt;
        types.push(vt);
    }
    (poly_type, types)
}

fn split_polygon(
    plane: &Plane3,
    poly: Poly3,
    coplanar: Option<&mut Vec<Poly3>>,
    front: &mut Vec<Poly3>,
    back: &mut Vec<Poly3>,
) {
    let (poly_type, types) = classify_poly(plane, &poly);
    match poly_type {
        COPLANAR => {
            if let Some(cop) = coplanar {
                cop.push(poly);
            } else if plane.normal.dot(poly.plane.normal) > 0.0 {
                front.push(poly);
            } else {
                back.push(poly);
            }
        }
        FRONT => front.push(poly),
        BACK => back.push(poly),
        _ => {
            let mut f = Vec::new();
            let mut b = Vec::new();
            let n = poly.verts.len();
            for i in 0..n {
                let j = (i + 1) % n;
                let (ti, tj) = (types[i], types[j]);
                let (vi, vj) = (poly.verts[i], poly.verts[j]);
                if ti != BACK {
                    f.push(vi);
                }
                if ti != FRONT {
                    b.push(vi);
                }
                if (ti | tj) == SPANNING {
                    let denom = plane.normal.dot(vj - vi);
                    if denom.abs() > 1e-15 {
                        let t = ((plane.w - plane.normal.dot(vi)) / denom).clamp(0.0, 1.0);
                        let mid = vi + (vj - vi) * t;
                        f.push(mid);
                        b.push(mid);
                    }
                }
            }
            if f.len() >= 3
                && let Some(p) = Poly3::from_verts(f)
            {
                front.push(p);
            }
            if b.len() >= 3
                && let Some(p) = Poly3::from_verts(b)
            {
                back.push(p);
            }
        }
    }
}

#[derive(Default)]
struct BspNode {
    plane: Option<Plane3>,
    front: Option<Box<BspNode>>,
    back: Option<Box<BspNode>>,
    polygons: Vec<Poly3>,
}

impl BspNode {
    fn build(&mut self, polys: Vec<Poly3>, depth: usize, budget: &mut usize) -> Result<(), CsgError> {
        if polys.is_empty() {
            return Ok(());
        }
        if depth >= MAX_BSP_DEPTH {
            if self.polygons.len().saturating_add(polys.len()) > MAX_CSG_POLYS {
                return Err(CsgError::TooComplex);
            }
            self.polygons.extend(polys);
            return Ok(());
        }
        let plane = match self.plane {
            Some(p) => p,
            None => {
                let p = polys[0].plane;
                self.plane = Some(p);
                p
            }
        };
        let mut front = Vec::new();
        let mut back = Vec::new();
        for poly in polys {
            if *budget == 0 {
                return Err(CsgError::TooComplex);
            }
            *budget -= 1;
            split_polygon(&plane, poly, Some(&mut self.polygons), &mut front, &mut back);
        }
        if !front.is_empty() {
            let child = self.front.get_or_insert_with(|| Box::new(BspNode::default()));
            child.build(front, depth + 1, budget)?;
        }
        if !back.is_empty() {
            let child = self.back.get_or_insert_with(|| Box::new(BspNode::default()));
            child.build(back, depth + 1, budget)?;
        }
        Ok(())
    }

    fn invert(&mut self) {
        for p in &mut self.polygons {
            p.flip();
        }
        if let Some(plane) = &mut self.plane {
            plane.flip();
        }
        if let Some(f) = &mut self.front {
            f.invert();
        }
        if let Some(b) = &mut self.back {
            b.invert();
        }
        std::mem::swap(&mut self.front, &mut self.back);
    }

    fn clip_polygons(&self, polys: Vec<Poly3>, budget: &mut usize) -> Result<Vec<Poly3>, CsgError> {
        let Some(plane) = self.plane else {
            return Ok(polys);
        };
        let mut front = Vec::new();
        let mut back = Vec::new();
        for poly in polys {
            if *budget == 0 {
                return Err(CsgError::TooComplex);
            }
            *budget -= 1;
            split_polygon(&plane, poly, None, &mut front, &mut back);
        }
        if let Some(f) = &self.front {
            front = f.clip_polygons(front, budget)?;
        }
        if let Some(b) = &self.back {
            back = b.clip_polygons(back, budget)?;
        } else {
            back.clear();
        }
        front.extend(back);
        if front.len() > MAX_CSG_POLYS {
            return Err(CsgError::TooComplex);
        }
        Ok(front)
    }

    fn clip_to(&mut self, other: &BspNode, budget: &mut usize) -> Result<(), CsgError> {
        let mine = std::mem::take(&mut self.polygons);
        self.polygons = other.clip_polygons(mine, budget)?;
        if let Some(f) = &mut self.front {
            f.clip_to(other, budget)?;
        }
        if let Some(b) = &mut self.back {
            b.clip_to(other, budget)?;
        }
        Ok(())
    }

    fn collect(&self, out: &mut Vec<Poly3>) {
        out.extend(self.polygons.iter().cloned());
        if let Some(f) = &self.front {
            f.collect(out);
        }
        if let Some(b) = &self.back {
            b.collect(out);
        }
    }
}

fn mesh_to_polys(mesh: &Mesh3d) -> Result<Vec<Poly3>, CsgError> {
    if mesh.tris.len() > MAX_CSG_POLYS {
        return Err(CsgError::TooComplex);
    }
    let mut out = Vec::with_capacity(mesh.tris.len());
    for &[a, b, c] in &mesh.tris {
        if !(a.is_finite() && b.is_finite() && c.is_finite()) {
            return Err(CsgError::NonFinite);
        }
        if let Some(p) = Poly3::from_verts(vec![a, b, c]) {
            out.push(p);
        }
    }
    Ok(out)
}

fn polys_to_mesh(polys: Vec<Poly3>) -> Mesh3d {
    let mut tris = Vec::with_capacity(polys.len());
    for p in polys {
        if p.verts.len() < 3 {
            continue;
        }
        let v0 = p.verts[0];
        for i in 1..p.verts.len() - 1 {
            let (v1, v2) = (p.verts[i], p.verts[i + 1]);
            if (v1 - v0).cross(v2 - v0).len() > 1e-12 {
                tris.push([v0, v1, v2]);
            }
        }
    }
    Mesh3d { tris }
}

/// Perform an exact 3D CSG boolean operation (`Union`, `Subtract`, `Intersect`) on two closed meshes.
pub fn csg_boolean(a_mesh: &Mesh3d, b_mesh: &Mesh3d, op: BoolOp3d) -> Result<Mesh3d, CsgError> {
    let pa = mesh_to_polys(a_mesh)?;
    let pb = mesh_to_polys(b_mesh)?;
    if pa.is_empty() {
        return Ok(match op {
            BoolOp3d::Union => b_mesh.clone(),
            BoolOp3d::Subtract | BoolOp3d::Intersect => Mesh3d::default(),
        });
    }
    if pb.is_empty() {
        return Ok(match op {
            BoolOp3d::Union | BoolOp3d::Subtract => a_mesh.clone(),
            BoolOp3d::Intersect => Mesh3d::default(),
        });
    }
    let mut budget = MAX_CSG_POLYS * 16;
    let mut a = BspNode::default();
    let mut b = BspNode::default();
    a.build(pa, 0, &mut budget)?;
    b.build(pb, 0, &mut budget)?;

    match op {
        BoolOp3d::Union => {
            a.clip_to(&b, &mut budget)?;
            b.clip_to(&a, &mut budget)?;
            b.invert();
            b.clip_to(&a, &mut budget)?;
            b.invert();
            let mut b_polys = Vec::new();
            b.collect(&mut b_polys);
            a.build(b_polys, 0, &mut budget)?;
        }
        BoolOp3d::Subtract => {
            a.invert();
            a.clip_to(&b, &mut budget)?;
            b.clip_to(&a, &mut budget)?;
            b.invert();
            b.clip_to(&a, &mut budget)?;
            b.invert();
            let mut b_polys = Vec::new();
            b.collect(&mut b_polys);
            a.build(b_polys, 0, &mut budget)?;
            a.invert();
        }
        BoolOp3d::Intersect => {
            a.invert();
            b.clip_to(&a, &mut budget)?;
            b.invert();
            a.clip_to(&b, &mut budget)?;
            b.clip_to(&a, &mut budget)?;
            let mut b_polys = Vec::new();
            b.collect(&mut b_polys);
            a.build(b_polys, 0, &mut budget)?;
            a.invert();
        }
    }

    let mut out = Vec::new();
    a.collect(&mut out);
    Ok(polys_to_mesh(out))
}

/// Slice a closed 3D mesh along the plane `(plane_pt, plane_normal)`, capping the cut face.
/// Returns `(positive_half, optional_negative_half)` where `positive_half` lies on the `+plane_normal` side.
pub fn slice_mesh(mesh: &Mesh3d, plane_pt: Vec3, plane_normal: Vec3, keep_both: bool) -> Result<(Mesh3d, Option<Mesh3d>), CsgError> {
    if !(plane_pt.is_finite() && plane_normal.is_finite() && plane_normal.len() > 1e-12) {
        return Err(CsgError::NonFinite);
    }
    if mesh.tris.is_empty() {
        return Ok((Mesh3d::default(), keep_both.then(Mesh3d::default)));
    }
    let n = plane_normal.normalized();
    let props = mesh_mass_properties(mesh);
    let diag = (props.max - props.min).len().max(1.0) * 4.0;
    let u = if n.x.abs() < 0.9 { Vec3::X.cross(n).normalized() } else { Vec3::Y.cross(n).normalized() };
    let v = n.cross(u).normalized();
    // Build an oriented half-space box on the negative side of the cutting plane.
    let neg_box = Mesh3d::oriented_box(plane_pt - n * (diag * 0.5), u, v, n, diag, diag, diag);
    let pos = csg_boolean(mesh, &neg_box, BoolOp3d::Subtract)?;
    let neg = if keep_both { Some(csg_boolean(mesh, &neg_box, BoolOp3d::Intersect)?) } else { None };
    Ok((pos, neg))
}

/// Compute exact analytical 3D mass properties of a closed triangle mesh using signed tetrahedra.
pub fn mesh_mass_properties(mesh: &Mesh3d) -> MassProps3d {
    if mesh.tris.is_empty() {
        return MassProps3d { volume: 0.0, surface_area: 0.0, centroid: Vec3::ZERO, min: Vec3::ZERO, max: Vec3::ZERO, inertia: [0.0; 3] };
    }
    let mut min = Vec3::new(f64::INFINITY, f64::INFINITY, f64::INFINITY);
    let mut max = Vec3::new(f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut vol6 = 0.0_f64;
    let mut area = 0.0_f64;
    let mut cm_acc = Vec3::ZERO;

    for &[a, b, c] in &mesh.tris {
        for p in [a, b, c] {
            min = Vec3::new(min.x.min(p.x), min.y.min(p.y), min.z.min(p.z));
            max = Vec3::new(max.x.max(p.x), max.y.max(p.y), max.z.max(p.z));
        }
        let cross = (b - a).cross(c - a);
        area += 0.5 * cross.len();
        let v6 = a.dot(b.cross(c));
        vol6 += v6;
        cm_acc = cm_acc + (a + b + c) * (v6 * 0.25);
    }

    let volume = (vol6 / 6.0).abs();
    let centroid = if vol6.abs() > 1e-12 { cm_acc * (1.0 / vol6) } else { (min + max) * 0.5 };
    let sign = if vol6 < 0.0 { -1.0 } else { 1.0 };

    // Second-moment integrals about centroid for unit-density tetrahedra.
    let mut xx = 0.0_f64;
    let mut yy = 0.0_f64;
    let mut zz = 0.0_f64;
    for &[a0, b0, c0] in &mesh.tris {
        let a = a0 - centroid;
        let b = b0 - centroid;
        let c = c0 - centroid;
        let v = sign * a.dot(b.cross(c)) / 6.0;
        let cov = |x0: f64, x1: f64, x2: f64| x0 * x0 + x1 * x1 + x2 * x2 + x0 * x1 + x1 * x2 + x2 * x0;
        xx += v * cov(a.x, b.x, c.x) / 10.0;
        yy += v * cov(a.y, b.y, c.y) / 10.0;
        zz += v * cov(a.z, b.z, c.z) / 10.0;
    }
    let inertia = [(yy + zz).max(0.0), (xx + zz).max(0.0), (xx + yy).max(0.0)];

    MassProps3d { volume, surface_area: area, centroid, min, max, inertia }
}

impl Mesh3d {
    /// Axis-aligned closed box between opposite corners `c1` and `c2`.
    pub fn box_from_corners(c1: Vec3, c2: Vec3) -> Self {
        let (x0, x1) = (c1.x.min(c2.x), c1.x.max(c2.x));
        let (y0, y1) = (c1.y.min(c2.y), c1.y.max(c2.y));
        let (z0, z1) = (c1.z.min(c2.z), c1.z.max(c2.z));
        let v = [
            Vec3::new(x0, y0, z0),
            Vec3::new(x1, y0, z0),
            Vec3::new(x1, y1, z0),
            Vec3::new(x0, y1, z0),
            Vec3::new(x0, y0, z1),
            Vec3::new(x1, y0, z1),
            Vec3::new(x1, y1, z1),
            Vec3::new(x0, y1, z1),
        ];
        let quads = [
            [0, 3, 2, 1], // -Z
            [4, 5, 6, 7], // +Z
            [0, 1, 5, 4], // -Y
            [1, 2, 6, 5], // +X
            [2, 3, 7, 6], // +Y
            [3, 0, 4, 7], // -X
        ];
        let mut tris = Vec::with_capacity(12);
        for [a, b, c, d] in quads {
            tris.push([v[a], v[b], v[c]]);
            tris.push([v[a], v[c], v[d]]);
        }
        Self { tris }
    }

    /// Oriented closed box centered at `center` along orthonormal axes `(u, v, w)` with full extents `(lu, lv, lw)`.
    pub fn oriented_box(center: Vec3, u: Vec3, v: Vec3, w: Vec3, lu: f64, lv: f64, lw: f64) -> Self {
        let (hu, hv, hw) = (u * (lu * 0.5), v * (lv * 0.5), w * (lw * 0.5));
        let p = [
            center - hu - hv - hw,
            center + hu - hv - hw,
            center + hu + hv - hw,
            center - hu + hv - hw,
            center - hu - hv + hw,
            center + hu - hv + hw,
            center + hu + hv + hw,
            center - hu + hv + hw,
        ];
        let quads = [[0, 3, 2, 1], [4, 5, 6, 7], [0, 1, 5, 4], [1, 2, 6, 5], [2, 3, 7, 6], [3, 0, 4, 7]];
        let mut tris = Vec::with_capacity(12);
        for [a, b, c, d] in quads {
            tris.push([p[a], p[b], p[c]]);
            tris.push([p[a], p[c], p[d]]);
        }
        Self { tris }
    }

    /// Closed cylinder along +Z from `base` with `radius`, `height`, and `segments`.
    pub fn cylinder(base: Vec3, radius: f64, height: f64, segments: usize) -> Self {
        let n = segments.clamp(6, 128);
        let top = base + Vec3::new(0.0, 0.0, height);
        let mut tris = Vec::with_capacity(n * 4);
        let ring = |z: f64, i: usize| {
            let a = TAU * (i as f64) / (n as f64);
            Vec3::new(base.x + radius * a.cos(), base.y + radius * a.sin(), z)
        };
        let (z0, z1) = if height >= 0.0 { (base.z, top.z) } else { (top.z, base.z) };
        let c_bot = Vec3::new(base.x, base.y, z0);
        let c_top = Vec3::new(base.x, base.y, z1);
        for i in 0..n {
            let j = (i + 1) % n;
            let (b0, b1) = (ring(z0, i), ring(z0, j));
            let (t0, t1) = (ring(z1, i), ring(z1, j));
            tris.push([c_bot, b1, b0]);
            tris.push([c_top, t0, t1]);
            tris.push([b0, b1, t1]);
            tris.push([b0, t1, t0]);
        }
        Self { tris }
    }

    /// Closed UV sphere centered at `center` with `radius` and `segments`.
    pub fn sphere(center: Vec3, radius: f64, segments: usize) -> Self {
        let stacks = (segments / 2).clamp(4, 32);
        let slices = segments.clamp(8, 64);
        let mut tris = Vec::with_capacity(stacks * slices * 2);
        let pt = |st: usize, sl: usize| {
            let phi = PI * (st as f64) / (stacks as f64);
            let theta = TAU * (sl as f64) / (slices as f64);
            Vec3::new(center.x + radius * phi.sin() * theta.cos(), center.y + radius * phi.sin() * theta.sin(), center.z + radius * phi.cos())
        };
        for st in 0..stacks {
            for sl in 0..slices {
                let p00 = pt(st, sl);
                let p10 = pt(st + 1, sl);
                let p11 = pt(st + 1, (sl + 1) % slices);
                let p01 = pt(st, (sl + 1) % slices);
                if st > 0 {
                    tris.push([p00, p10, p01]);
                }
                if st + 1 < stacks {
                    tris.push([p10, p11, p01]);
                }
            }
        }
        Self { tris }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn box_mass_properties_are_exact() {
        let m = Mesh3d::box_from_corners(Vec3::new(0.0, 0.0, 0.0), Vec3::new(4.0, 6.0, 10.0));
        let p = mesh_mass_properties(&m);
        assert!((p.volume - 240.0).abs() < 1e-9, "vol={}", p.volume);
        assert!((p.surface_area - 248.0).abs() < 1e-9, "area={}", p.surface_area);
        assert!(p.centroid.near(Vec3::new(2.0, 3.0, 5.0), 1e-9), "centroid={:?}", p.centroid);
        // Solid cuboid inertia: Ixx = V*(b^2+c^2)/12 = 240*(36+100)/12 = 2720
        assert!((p.inertia[0] - 2720.0).abs() < 1e-6, "Ixx={}", p.inertia[0]);
    }

    #[test]
    fn csg_union_subtract_intersect_volumes_match_analytics() {
        // Box A: [0..10, 0..10, 0..10] -> V = 1000
        // Box B: [5..15, 0..10, 0..10] -> V = 1000
        // Overlap: [5..10, 0..10, 0..10] -> V = 500
        let a = Mesh3d::box_from_corners(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let b = Mesh3d::box_from_corners(Vec3::new(5.0, 0.0, 0.0), Vec3::new(15.0, 10.0, 10.0));

        let u = csg_boolean(&a, &b, BoolOp3d::Union).unwrap();
        let vu = mesh_mass_properties(&u).volume;
        assert!((vu - 1500.0).abs() < 1e-4, "union volume={vu}");

        let s = csg_boolean(&a, &b, BoolOp3d::Subtract).unwrap();
        let vs = mesh_mass_properties(&s).volume;
        assert!((vs - 500.0).abs() < 1e-4, "subtract volume={vs}");

        let i = csg_boolean(&a, &b, BoolOp3d::Intersect).unwrap();
        let vi = mesh_mass_properties(&i).volume;
        assert!((vi - 500.0).abs() < 1e-4, "intersect volume={vi}");
    }

    #[test]
    fn slice_mesh_caps_and_preserves_total_volume() {
        let cube = Mesh3d::box_from_corners(Vec3::ZERO, Vec3::new(10.0, 10.0, 10.0));
        let (top, bot) = slice_mesh(&cube, Vec3::new(0.0, 0.0, 4.0), Vec3::Z, true).unwrap();
        let vt = mesh_mass_properties(&top).volume;
        let vb = mesh_mass_properties(&bot.unwrap()).volume;
        assert!((vt - 600.0).abs() < 1e-3, "top half volume={vt}");
        assert!((vb - 400.0).abs() < 1e-3, "bottom half volume={vb}");
    }

    #[test]
    fn non_finite_input_returns_error_without_panicking() {
        let bad = Mesh3d { tris: vec![[Vec3::new(f64::NAN, 0.0, 0.0), Vec3::X, Vec3::Y]] };
        let ok = Mesh3d::box_from_corners(Vec3::ZERO, Vec3::new(2.0, 2.0, 2.0));
        assert_eq!(csg_boolean(&bad, &ok, BoolOp3d::Union), Err(CsgError::NonFinite));
    }
}
