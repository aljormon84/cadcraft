//! 3D orthographic projection, painter's-algorithm depth sorting, hidden-line occlusion,
//! and visual styles (`VSCURRENT`) for model space.
//!
//! Activated only when model space is viewed from a non-Top camera (`VIEWDIR != +Z` or
//! `TARGET != 0`) or with a non-`2dWireframe` visual style, keeping 2D plan views on the
//! existing zero-overhead 2D pipeline.

use std::f64::consts::TAU;

use cadcraft_color::{Color, Rgb};
use cadcraft_doc::{Drawing, Entity, EntityKind, Handle, MAX_BLOCK_DEPTH};
use cadcraft_geom::{Bounds2, Camera3d, Mat3, Mat4, Polyline, Vec2, Vec3};

use crate::display::{DPrim, Kind};
use crate::pipeline::top_ctx;
use crate::props::{resolve, transparency};
use crate::{Builder, Ctx, Ink, MAX_BLOCK_EXPANSION};

/// Supported 3D visual styles matching `VSCURRENT`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum VisualStyle {
    #[default]
    Wireframe2d,
    Wireframe,
    Hidden,
    Realistic,
    Conceptual,
    Shaded,
    ShadedWithEdges,
    ShadesOfGray,
    Sketchy,
    XRay,
}

impl VisualStyle {
    pub fn parse(name: &str) -> Self {
        let norm = name.trim().to_ascii_lowercase().replace([' ', '-', '_'], "");
        match norm.as_str() {
            "wireframe" | "w" => Self::Wireframe,
            "hidden" | "h" => Self::Hidden,
            "realistic" | "r" => Self::Realistic,
            "conceptual" | "c" => Self::Conceptual,
            "shaded" | "s" => Self::Shaded,
            "shadedwithedges" | "shadededges" | "edges" | "e" => Self::ShadedWithEdges,
            "shadesofgray" | "shades" | "gray" | "g" => Self::ShadesOfGray,
            "sketchy" | "k" => Self::Sketchy,
            "xray" | "x" => Self::XRay,
            _ => Self::Wireframe2d,
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Wireframe2d => "2D Wireframe",
            Self::Wireframe => "Wireframe",
            Self::Hidden => "Hidden",
            Self::Realistic => "Realistic",
            Self::Conceptual => "Conceptual",
            Self::Shaded => "Shaded",
            Self::ShadedWithEdges => "Shaded with Edges",
            Self::ShadesOfGray => "Shades of Gray",
            Self::Sketchy => "Sketchy",
            Self::XRay => "X-Ray",
        }
    }

    /// True when faces must be filled or masked back-to-front.
    pub fn needs_faces(self) -> bool {
        !matches!(self, Self::Wireframe2d | Self::Wireframe)
    }

    /// True when face outline edges are drawn on top of filled/masked faces.
    pub fn shows_edges(self) -> bool {
        !matches!(self, Self::Shaded | Self::Realistic)
    }
}

/// Projected 2D extents of all visible model-space entities seen through `cam`.
pub fn projected_extents(d: &Drawing, cam: &Camera3d) -> Bounds2 {
    let mut bounds = Bounds2::EMPTY;
    let mut expanded = 0usize;
    for e in d.model.iter() {
        if d.is_hidden_object(e.handle) || !e.common.visible {
            continue;
        }
        if let Some(layer) = d.layer(&e.common.layer)
            && !layer.visible()
        {
            continue;
        }
        collect_entity_extents(d, e, &Mat4::IDENTITY, cam, 0, &mut expanded, &mut bounds);
    }
    bounds
}

fn collect_entity_extents(
    d: &Drawing,
    e: &Entity,
    xf: &Mat4,
    cam: &Camera3d,
    depth: usize,
    expanded: &mut usize,
    bounds: &mut Bounds2,
) {
    let mut add = |p: Vec3| {
        let q = cam.project(xf.apply(p));
        if q.is_finite() {
            bounds.add(q);
        }
    };
    let ext = normalized_extrusion(e.common.extrusion);
    let thick = e.common.thickness;
    let ocs = ocs_mat(e.common.extrusion);
    let local_xf = xf.mul(&ocs);

    match &e.kind {
        EntityKind::Line(l) => {
            add(l.a);
            add(l.b);
            if thick.abs() > 1e-9 {
                let off = ext * thick;
                add(l.a + off);
                add(l.b + off);
            }
        }
        EntityKind::Point(p) => add(p.p),
        EntityKind::Face3d(f) => f.corners.iter().copied().for_each(add),
        EntityKind::PolyfaceMesh(pm) => pm.vertices.iter().copied().for_each(add),
        EntityKind::Solid(s) | EntityKind::Trace(s) => s.corners.iter().copied().for_each(add),
        EntityKind::Polyline3d(p) => p.points.iter().copied().for_each(add),
        EntityKind::Circle(c) => {
            let mut add_ocs = |p: Vec3| bounds.add(cam.project(local_xf.apply(p)));
            for &(dx, dy) in &[(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
                let p = c.center + Vec3::new(dx * c.radius, dy * c.radius, 0.0);
                add_ocs(p);
                if thick.abs() > 1e-9 {
                    add_ocs(p + Vec3::new(0.0, 0.0, thick));
                }
            }
        }
        EntityKind::Arc(a) => {
            for pt in sample_arc_3d(a.center, a.radius, a.start, a.end, 16) {
                bounds.add(cam.project(local_xf.apply(pt)));
                if thick.abs() > 1e-9 {
                    bounds.add(cam.project(local_xf.apply(pt + Vec3::new(0.0, 0.0, thick))));
                }
            }
        }
        EntityKind::Ellipse(el) => {
            for pt in sample_ellipse_3d(el, ext, 24) {
                add(pt);
            }
        }
        EntityKind::LwPolyline(p) => {
            for v in &p.vertices {
                let pt = Vec3::new(v.p.x, v.p.y, p.elevation);
                bounds.add(cam.project(local_xf.apply(pt)));
                if thick.abs() > 1e-9 {
                    bounds.add(cam.project(local_xf.apply(pt + Vec3::new(0.0, 0.0, thick))));
                }
            }
        }
        EntityKind::Helix(h) => {
            for pt in sample_helix_3d(h, 24) {
                add(pt);
            }
        }
        EntityKind::Spline(sp) => {
            for cp in &sp.control {
                add(cp.to3(0.0));
            }
        }
        EntityKind::Leader(l) => l.vertices.iter().copied().for_each(add),
        EntityKind::MLeader(ml) => {
            for l in &ml.leaders {
                l.iter().copied().for_each(&mut add);
            }
            add(ml.landing);
        }
        EntityKind::Hatch(h) => {
            for v in h.loops.iter().flat_map(|l| l.vertices.iter()) {
                bounds.add(cam.project(local_xf.apply(Vec3::new(v.p.x, v.p.y, h.elevation))));
            }
        }
        EntityKind::Region(r) => {
            for v in r.loops.iter().flat_map(|l| l.vertices.iter()) {
                bounds.add(cam.project(local_xf.apply(v.p.to3(0.0))));
            }
        }
        EntityKind::Insert(ins) => {
            if depth >= MAX_BLOCK_DEPTH {
                return;
            }
            let Some(block) = d.block(&ins.block) else { return };
            let sub_xf = xf.mul(&insert_mat4(ins, block.base));
            for be in block.entities.iter() {
                if matches!(be.kind, EntityKind::AttDef(_)) {
                    continue;
                }
                *expanded = expanded.saturating_add(1);
                if *expanded > MAX_BLOCK_EXPANSION {
                    return;
                }
                collect_entity_extents(d, be, &sub_xf, cam, depth + 1, expanded, bounds);
            }
        }
        _ => {
            let b2 = cadcraft_doc::entity_bounds(d, e, 0);
            if !b2.is_empty() {
                for c in b2.corners() {
                    add(c.to3(0.0));
                }
            }
        }
    }
}

// ---------------- 3D Scene Builder & Painter's Algorithm ----------------

struct FaceItem {
    handle: Handle,
    corners: [Vec3; 4],
    is_tri: bool,
    hidden_edges: u8,
    ink: Ink,
    lw: f32,
    transparency: u8,
    depth: f64,
}

struct PolyItem {
    handle: Handle,
    pts: Vec<Vec2>,
    ink: Ink,
    lw: f32,
    transparency: u8,
    depth: f64,
}

struct PointItem {
    handle: Handle,
    pt: Vec2,
    ink: Ink,
    transparency: u8,
    depth: f64,
}

struct InfiniteItem {
    handle: Handle,
    base: Vec2,
    dir: Vec2,
    ray: bool,
    ink: Ink,
    transparency: u8,
}

enum Item3d {
    Face(FaceItem),
    Poly(PolyItem),
    Point(PointItem),
}

impl Item3d {
    fn depth(&self) -> f64 {
        match self {
            Self::Face(f) => f.depth,
            Self::Poly(p) => p.depth,
            Self::Point(p) => p.depth,
        }
    }
}

struct Collector<'a> {
    d: &'a Drawing,
    cam: &'a Camera3d,
    plotting: bool,
    tol: f64,
    lineweights: bool,
    transparency_on: bool,
    on_screen: bool,
    items: Vec<Item3d>,
    infinites: Vec<InfiniteItem>,
    expanded: usize,
    truncated: bool,
}

#[derive(Clone, Copy)]
struct DrawStyle {
    ink: Ink,
    lw: f32,
    transparency: u8,
}

pub(crate) fn build_3d(b: &mut Builder, d: &Drawing, cam: &Camera3d, style: VisualStyle) {
    let mut col = Collector {
        d,
        cam,
        plotting: b.plotting,
        tol: b.opts.tolerance.max(1e-6),
        lineweights: b.opts.lineweights,
        transparency_on: b.opts.transparency,
        on_screen: b.opts.on_screen,
        items: Vec::new(),
        infinites: Vec::new(),
        expanded: 0,
        truncated: false,
    };

    for e in d.model.iter() {
        if d.is_hidden_object(e.handle) || b.opts.cancelled() {
            continue;
        }
        let ctx = top_ctx(d, Mat3::IDENTITY, e.handle, &[], &[]);
        col.collect_entity(&ctx, e, &Mat4::IDENTITY);
        if col.truncated {
            break;
        }
    }

    col.items.sort_by(|a, b| a.depth().total_cmp(&b.depth()));

    let mut ctx = top_ctx(d, Mat3::IDENTITY, Handle(0), &[], &[]);
    for inf in col.infinites {
        ctx.top = inf.handle;
        b.transparency = inf.transparency;
        b.infinite(&ctx, inf.ink, inf.base, inf.dir, inf.ray);
    }

    for item in col.items {
        if b.opts.cancelled() || b.spent() {
            b.list.truncated = true;
            break;
        }
        emit_item(b, cam, style, item);
    }

    b.list.expanded = col.expanded;
    b.list.truncated |= col.truncated;
    b.list.depth_ordered = style.needs_faces();
}

impl Collector<'_> {
    fn collect_entity(&mut self, ctx: &Ctx, e: &Entity, xf: &Mat4) {
        let (ink, lw_raw, _lt, _ltscale, visible, layer_tr, fade) = resolve(ctx, e, self.plotting);
        if !visible {
            return;
        }
        let lw = if self.lineweights { lw_raw } else { 0.0 };
        let own_tr = if self.transparency_on { transparency(e.common.transparency, layer_tr, ctx.block_transparency) } else { 0 };
        let tr = own_tr.max(if self.on_screen { fade } else { 0 });
        let ds = DrawStyle { ink, lw, transparency: tr };

        let ext = normalized_extrusion(e.common.extrusion);
        let thick = e.common.thickness;
        let local_xf = xf.mul(&ocs_mat(e.common.extrusion));

        match &e.kind {
            EntityKind::Face3d(f) => {
                let c = f.corners.map(|p| xf.apply(p));
                self.push_face(ctx.top, c, c[2] == c[3], f.hidden_edges, ds);
            }
            EntityKind::PolyfaceMesh(pm) => {
                for f in pm.faces3d() {
                    let c = f.corners.map(|p| xf.apply(p));
                    self.push_face(ctx.top, c, c[2] == c[3], f.hidden_edges, ds);
                }
            }
            EntityKind::Solid(s) | EntityKind::Trace(s) => {
                let raw = s.corners.map(|p| local_xf.apply(p));
                let c = [raw[0], raw[1], raw[3], raw[2]];
                self.push_face(ctx.top, c, c[2] == c[3], 0, ds);
            }
            EntityKind::Line(l) => {
                let (a, b_pt) = (xf.apply(l.a), xf.apply(l.b));
                if thick.abs() > 1e-9 {
                    let off = transform_vec(xf, ext * thick);
                    self.push_face(ctx.top, [a, b_pt, b_pt + off, a + off], false, 0, ds);
                } else {
                    self.push_poly_3d(ctx.top, &[a, b_pt], ds);
                }
            }
            EntityKind::Polyline3d(p) => {
                let mut pts: Vec<Vec3> = p.points.iter().map(|v| xf.apply(*v)).collect();
                if p.closed
                    && let Some(&first) = pts.first()
                {
                    pts.push(first);
                }
                self.push_poly_3d(ctx.top, &pts, ds);
            }
            EntityKind::LwPolyline(p) => {
                let pl = Polyline { vertices: p.vertices.clone(), closed: p.closed };
                let pts2 = pl.tessellate(self.tol);
                let pts3: Vec<Vec3> = pts2.iter().map(|q| local_xf.apply(Vec3::new(q.x, q.y, p.elevation))).collect();
                self.push_extrudable_poly(ctx.top, &pts3, &local_xf, thick, ds);
            }
            EntityKind::Circle(c) => {
                let segs = cadcraft_geom::arc_segments(c.radius, TAU, self.tol).clamp(12, 256);
                let pts3: Vec<Vec3> = (0..=segs)
                    .map(|i| {
                        let a = TAU * (i as f64) / (segs as f64);
                        local_xf.apply(c.center + Vec3::new(c.radius * a.cos(), c.radius * a.sin(), 0.0))
                    })
                    .collect();
                self.push_extrudable_poly(ctx.top, &pts3, &local_xf, thick, ds);
            }
            EntityKind::Arc(a) => {
                let sweep = cadcraft_geom::ccw_sweep(a.start, a.end);
                let segs = cadcraft_geom::arc_segments(a.radius, sweep, self.tol).clamp(8, 256);
                let pts3: Vec<Vec3> = sample_arc_3d(a.center, a.radius, a.start, a.end, segs).into_iter().map(|p| local_xf.apply(p)).collect();
                self.push_extrudable_poly(ctx.top, &pts3, &local_xf, thick, ds);
            }
            EntityKind::Ellipse(el) => {
                let pts3: Vec<Vec3> = sample_ellipse_3d(el, ext, 48).into_iter().map(|p| xf.apply(p)).collect();
                self.push_poly_3d(ctx.top, &pts3, ds);
            }
            EntityKind::Helix(h) => {
                let segs = ((h.turns.abs().max(1.0) * 24.0).ceil() as usize).clamp(16, 1024);
                let pts3: Vec<Vec3> = sample_helix_3d(h, segs).into_iter().map(|p| xf.apply(p)).collect();
                self.push_poly_3d(ctx.top, &pts3, ds);
            }
            EntityKind::Spline(sp) => {
                let pts3: Vec<Vec3> = sp.tessellate(self.tol).into_iter().map(|q| local_xf.apply(q.to3(0.0))).collect();
                self.push_poly_3d(ctx.top, &pts3, ds);
            }
            EntityKind::Point(p) => {
                let w = xf.apply(p.p);
                let (pt, depth) = self.cam.project_with_depth(w);
                if pt.is_finite() {
                    self.items.push(Item3d::Point(PointItem { handle: ctx.top, pt, ink, transparency: tr, depth: depth + 1e-5 }));
                }
            }
            EntityKind::Ray(r) | EntityKind::XLine(r) => {
                let base = self.cam.project(xf.apply(r.base));
                let dir = self.cam.project_vec(transform_vec(xf, r.dir));
                if base.is_finite() && dir.len() > 1e-9 {
                    self.infinites.push(InfiniteItem {
                        handle: ctx.top,
                        base,
                        dir: dir.normalized(),
                        ray: matches!(e.kind, EntityKind::Ray(_)),
                        ink,
                        transparency: tr,
                    });
                }
            }
            EntityKind::Leader(l) => {
                let pts3: Vec<Vec3> = l.vertices.iter().map(|p| xf.apply(*p)).collect();
                self.push_poly_3d(ctx.top, &pts3, ds);
            }
            EntityKind::MLeader(ml) => {
                for l in &ml.leaders {
                    let pts3: Vec<Vec3> = l.iter().map(|p| xf.apply(*p)).collect();
                    self.push_poly_3d(ctx.top, &pts3, ds);
                }
            }
            EntityKind::Hatch(h) => {
                for lp in &h.loops {
                    let pl = Polyline { vertices: lp.vertices.clone(), closed: true };
                    let pts3: Vec<Vec3> = pl.tessellate(self.tol).into_iter().map(|q| local_xf.apply(Vec3::new(q.x, q.y, h.elevation))).collect();
                    self.push_poly_3d(ctx.top, &pts3, ds);
                }
            }
            EntityKind::Region(r) => {
                for lp in &r.loops {
                    let pl = Polyline { vertices: lp.vertices.clone(), closed: true };
                    let pts3: Vec<Vec3> = pl.tessellate(self.tol).into_iter().map(|q| local_xf.apply(q.to3(0.0))).collect();
                    self.push_poly_3d(ctx.top, &pts3, ds);
                }
            }
            EntityKind::Insert(ins) => self.collect_insert(ctx, e, ins, xf, ink, tr),
            _ => self.collect_fallback_prims(ctx.top, &e.kind, &local_xf, ds),
        }
    }

    fn collect_insert(&mut self, ctx: &Ctx, e: &Entity, ins: &cadcraft_doc::Insert, xf: &Mat4, ink: Ink, own_tr: u8) {
        if ctx.depth >= MAX_BLOCK_DEPTH {
            return;
        }
        let Some(block) = self.d.block(&ins.block) else { return };
        let sub_xf = xf.mul(&insert_mat4(ins, block.base));
        let sub_ctx = Ctx {
            d: ctx.d,
            xf: Mat3::IDENTITY,
            block_color: Color::True(ink.rgb),
            block_layer: Some(e.common.layer.clone()),
            block_lw: e.common.lineweight,
            block_ltype: e.common.linetype.clone(),
            depth: ctx.depth + 1,
            top: ctx.top,
            frozen: ctx.frozen,
            selecting: ctx.selecting,
            vp_colors: ctx.vp_colors,
            lt_factor: ctx.lt_factor,
            cull: None,
            block_pstyle: ctx.block_pstyle,
            block_transparency: own_tr,
            block: Some(block),
            dim_block: false,
        };
        for be in block.entities.iter() {
            if matches!(be.kind, EntityKind::AttDef(_)) {
                continue;
            }
            self.expanded = self.expanded.saturating_add(1);
            if self.expanded > MAX_BLOCK_EXPANSION {
                self.truncated = true;
                return;
            }
            self.collect_entity(&sub_ctx, be, &sub_xf);
            if self.truncated {
                return;
            }
        }
    }

    fn collect_fallback_prims(&mut self, handle: Handle, kind: &EntityKind, xf: &Mat4, ds: DrawStyle) {
        let z = match kind {
            EntityKind::Text(t) => t.insert.z,
            EntityKind::MText(t) => t.insert.z,
            EntityKind::Dimension(dm) => dm.defpt.z,
            EntityKind::Table(t) => t.insert.z,
            EntityKind::Tolerance(t) => t.insert.z,
            _ => 0.0,
        };
        for prim in kind.prims() {
            if let cadcraft_doc::Prim::Seg(seg) = prim {
                let mut pts2 = Vec::new();
                seg.tessellate(self.tol, &mut pts2);
                let pts3: Vec<Vec3> = pts2.into_iter().map(|q| xf.apply(q.to3(z))).collect();
                self.push_poly_3d(handle, &pts3, ds);
            }
        }
    }

    fn push_face(&mut self, handle: Handle, corners: [Vec3; 4], is_tri: bool, hidden_edges: u8, ds: DrawStyle) {
        if !corners.iter().all(|p| p.is_finite()) {
            return;
        }
        let n_verts = if is_tri { 3.0 } else { 4.0 };
        let depth = corners.iter().take(if is_tri { 3 } else { 4 }).map(|p| self.cam.depth(*p)).sum::<f64>() / n_verts;
        self.items.push(Item3d::Face(FaceItem {
            handle,
            corners,
            is_tri,
            hidden_edges,
            ink: ds.ink,
            lw: ds.lw,
            transparency: ds.transparency,
            depth,
        }));
    }

    fn push_poly_3d(&mut self, handle: Handle, pts3: &[Vec3], ds: DrawStyle) {
        if pts3.len() < 2 {
            return;
        }
        for w in pts3.windows(2) {
            let [a, b] = w else { continue };
            if !(a.is_finite() && b.is_finite()) {
                continue;
            }
            let (pa, da) = self.cam.project_with_depth(*a);
            let (pb, db) = self.cam.project_with_depth(*b);
            if pa.is_finite() && pb.is_finite() {
                let depth = 0.5 * (da + db) + 1e-5;
                self.items.push(Item3d::Poly(PolyItem {
                    handle,
                    pts: vec![pa, pb],
                    ink: ds.ink,
                    lw: ds.lw,
                    transparency: ds.transparency,
                    depth,
                }));
            }
        }
    }

    fn push_extrudable_poly(&mut self, handle: Handle, pts3: &[Vec3], local_xf: &Mat4, thick: f64, ds: DrawStyle) {
        if thick.abs() > 1e-9 && pts3.len() >= 2 {
            let off = transform_vec(local_xf, Vec3::new(0.0, 0.0, thick));
            for w in pts3.windows(2) {
                let [a, b] = w else { continue };
                self.push_face(handle, [*a, *b, *b + off, *a + off], false, 0, ds);
            }
        } else {
            self.push_poly_3d(handle, pts3, ds);
        }
    }
}

// ---------------- Face Shading & Primitive Emission ----------------

fn emit_item(b: &mut Builder, cam: &Camera3d, style: VisualStyle, item: Item3d) {
    match item {
        Item3d::Face(f) => emit_face(b, cam, style, &f),
        Item3d::Poly(p) => push_poly_2d(b, p.handle, p.ink, p.lw, p.transparency, &p.pts),
        Item3d::Point(pt) => push_point_2d(b, pt.handle, pt.ink, pt.transparency, pt.pt),
    }
}

fn emit_face(b: &mut Builder, cam: &Camera3d, style: VisualStyle, f: &FaceItem) {
    let proj = f.corners.map(|p| cam.project(p));
    let tris: Vec<Vec2> = if f.is_tri {
        vec![proj[0], proj[1], proj[2]]
    } else {
        vec![proj[0], proj[1], proj[2], proj[0], proj[2], proj[3]]
    };

    if style.needs_faces() {
        match style {
            VisualStyle::Hidden | VisualStyle::Sketchy => {
                push_tris_2d(b, f.handle, Rgb(0, 0, 0), false, 0, Kind::Mask, &tris);
            }
            _ => {
                let normal = face_normal(&f.corners, f.is_tri, cam.view_dir);
                let shaded = shade_color(f.ink, normal, cam, style);
                let tr = if style == VisualStyle::XRay { f.transparency.max(65) } else { f.transparency };
                push_tris_2d(b, f.handle, shaded, false, tr, Kind::Tris, &tris);
            }
        }
    }

    if style.shows_edges() {
        let edge_ink = edge_ink_for(f.ink, style);
        let n_edges = if f.is_tri { 3 } else { 4 };
        for i in 0..n_edges {
            if f.hidden_edges & (1 << i) != 0 {
                continue;
            }
            let a = proj[i];
            let b_pt = proj[(i + 1) % n_edges];
            if a.near(b_pt, 1e-12) {
                continue;
            }
            if style == VisualStyle::Sketchy {
                let ext = (b_pt - a) * 0.04;
                push_poly_2d(b, f.handle, edge_ink, f.lw, f.transparency, &[a - ext, b_pt + ext]);
            } else {
                push_poly_2d(b, f.handle, edge_ink, f.lw, f.transparency, &[a, b_pt]);
            }
        }
    }
}

fn face_normal(c: &[Vec3; 4], is_tri: bool, view_dir: Vec3) -> Vec3 {
    let raw = if is_tri { (c[1] - c[0]).cross(c[2] - c[0]) } else { (c[2] - c[0]).cross(c[3] - c[1]) };
    let n = if raw.len() > 1e-12 {
        raw.normalized()
    } else {
        let fallback = (c[1] - c[0]).cross(c[2] - c[0]);
        if fallback.len() > 1e-12 { fallback.normalized() } else { view_dir }
    };
    // Two-sided illumination: orient normal toward the viewer so both front/back winding read clearly.
    if n.dot(view_dir) < 0.0 { -n } else { n }
}

fn shade_color(ink: Ink, normal: Vec3, cam: &Camera3d, style: VisualStyle) -> Rgb {
    // Default layer-0 white/black (ACI 7) uses a neutral light steel base so shaded 3D faces stay
    // clearly legible on both dark canvas and white paper/PNG backgrounds.
    let base = if ink.aci7 { Rgb(186, 198, 214) } else { ink.rgb };
    let key_light = (cam.right * 0.45 + cam.up * 0.65 + cam.view_dir * 0.62).normalized();
    let fill_light = (-cam.right * 0.50 - cam.up * 0.25 + cam.view_dir * 0.42).normalized();
    let d1 = normal.dot(key_light).max(0.0);
    let d2 = normal.dot(fill_light).max(0.0);
    let intensity = (0.30 + 0.56 * d1 + 0.14 * d2).clamp(0.18, 1.0);

    let (r, g, bl) = (f64::from(base.0), f64::from(base.1), f64::from(base.2));
    match style {
        VisualStyle::Conceptual => {
            // Gooch cool-to-warm technical illustration shading.
            let t = 0.5 * (1.0 + normal.dot(key_light));
            let cool = (r * 0.35 + 24.0, g * 0.40 + 36.0, bl * 0.50 + 68.0);
            let warm = (r * 0.90 + 30.0, g * 0.88 + 26.0, bl * 0.78 + 10.0);
            rgb_clamp(cool.0 + (warm.0 - cool.0) * t, cool.1 + (warm.1 - cool.1) * t, cool.2 + (warm.2 - cool.2) * t)
        }
        VisualStyle::ShadesOfGray => {
            let lum = (0.299 * r + 0.587 * g + 0.114 * bl) * intensity;
            rgb_clamp(lum, lum, lum)
        }
        VisualStyle::Realistic => {
            let half = (key_light + cam.view_dir).normalized();
            let spec = normal.dot(half).max(0.0).powi(16) * 42.0;
            rgb_clamp(r * intensity + spec, g * intensity + spec, bl * intensity + spec)
        }
        _ => rgb_clamp(r * intensity, g * intensity, bl * intensity),
    }
}

fn edge_ink_for(ink: Ink, style: VisualStyle) -> Ink {
    match style {
        VisualStyle::ShadedWithEdges | VisualStyle::Conceptual | VisualStyle::ShadesOfGray => {
            Ink { rgb: Rgb(36, 42, 50), aci7: false, aci: 0 }
        }
        _ => ink,
    }
}

fn rgb_clamp(r: f64, g: f64, b: f64) -> Rgb {
    Rgb(r.round().clamp(0.0, 255.0) as u8, g.round().clamp(0.0, 255.0) as u8, b.round().clamp(0.0, 255.0) as u8)
}

fn push_poly_2d(b: &mut Builder, handle: Handle, color: Ink, lw: f32, transparency: u8, pts: &[Vec2]) {
    if pts.len() < 2 || !b.charge(pts.len()) {
        return;
    }
    let (Ok(start), Ok(len)) = (u32::try_from(b.list.verts.len()), u32::try_from(pts.len())) else { return };
    for &q in pts {
        b.list.bounds.add(q);
        b.list.verts.push(q);
    }
    b.list.prims.push(DPrim { handle, color: color.rgb, aci7: color.aci7, lw, transparency, kind: Kind::Polyline, start, len });
}

fn push_tris_2d(b: &mut Builder, handle: Handle, color: Rgb, aci7: bool, transparency: u8, kind: Kind, tris: &[Vec2]) {
    if tris.len() < 3 || !b.charge(tris.len()) {
        return;
    }
    let (Ok(start), Ok(len)) = (u32::try_from(b.list.tris.len()), u32::try_from(tris.len())) else { return };
    for &q in tris {
        b.list.bounds.add(q);
        b.list.tris.push(q);
    }
    b.list.prims.push(DPrim { handle, color, aci7, lw: 0.0, transparency, kind, start, len });
}

fn push_point_2d(b: &mut Builder, handle: Handle, color: Ink, transparency: u8, pt: Vec2) {
    if !b.charge(1) {
        return;
    }
    let Ok(start) = u32::try_from(b.list.verts.len()) else { return };
    b.list.bounds.add(pt);
    b.list.verts.push(pt);
    b.list.prims.push(DPrim { handle, color: color.rgb, aci7: color.aci7, lw: 0.0, transparency, kind: Kind::Point, start, len: 1 });
}

// ---------------- 3D Geometry Sampling Helpers ----------------

fn normalized_extrusion(ext: Vec3) -> Vec3 {
    if ext.is_finite() && ext.len() > 1e-9 { ext.normalized() } else { Vec3::Z }
}

fn ocs_mat(ext: Vec3) -> Mat4 {
    let n = normalized_extrusion(ext);
    if (n - Vec3::Z).len() <= 1e-9 { Mat4::IDENTITY } else { Mat4::ocs(n) }
}

fn transform_vec(xf: &Mat4, v: Vec3) -> Vec3 {
    xf.apply(v) - xf.apply(Vec3::ZERO)
}

fn insert_mat4(ins: &cadcraft_doc::Insert, base: Vec3) -> Mat4 {
    let t_ins = Mat4::translate(ins.insert);
    let r = Mat4::rotate_axis(Vec3::ZERO, Vec3::Z, ins.rotation);
    let s = Mat4::scale(ins.scale);
    let t_base = Mat4::translate(-base);
    t_ins.mul(&r).mul(&s).mul(&t_base)
}

fn sample_arc_3d(center: Vec3, radius: f64, start: f64, end: f64, segs: usize) -> Vec<Vec3> {
    let sweep = cadcraft_geom::ccw_sweep(start, end);
    (0..=segs)
        .map(|i| {
            let a = start + sweep * (i as f64) / (segs as f64);
            center + Vec3::new(radius * a.cos(), radius * a.sin(), 0.0)
        })
        .collect()
}

fn sample_ellipse_3d(el: &cadcraft_doc::Ellipse, ext: Vec3, segs: usize) -> Vec<Vec3> {
    let minor_dir = ext.cross(el.major).normalized();
    let minor = minor_dir * (el.major.len() * el.ratio);
    let sweep = if (el.end - el.start).abs() < 1e-12 { TAU } else { cadcraft_geom::ccw_sweep(el.start, el.end) };
    (0..=segs)
        .map(|i| {
            let t = el.start + sweep * (i as f64) / (segs as f64);
            el.center + el.major * t.cos() + minor * t.sin()
        })
        .collect()
}

fn sample_helix_3d(h: &cadcraft_doc::Helix, segs: usize) -> Vec<Vec3> {
    let dir = if h.ccw { 1.0 } else { -1.0 };
    (0..=segs)
        .map(|i| {
            let t = (i as f64) / (segs as f64);
            let angle = h.start_angle + dir * TAU * h.turns * t;
            let r = h.base_radius + (h.top_radius - h.base_radius) * t;
            h.center + Vec3::new(r * angle.cos(), r * angle.sin(), h.height * t)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_doc::{Entity, Face3d, Space};

    fn unit_box_drawing() -> Drawing {
        let mut d = Drawing::new_metric();
        let corners = [
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 0.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(10.0, 0.0, 0.0)],
            [Vec3::new(0.0, 0.0, 10.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(10.0, 10.0, 10.0), Vec3::new(0.0, 10.0, 10.0)],
            [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(0.0, 0.0, 10.0)],
            [Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(10.0, 10.0, 10.0), Vec3::new(10.0, 0.0, 10.0)],
            [Vec3::new(10.0, 10.0, 0.0), Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 10.0, 10.0), Vec3::new(10.0, 10.0, 10.0)],
            [Vec3::new(0.0, 10.0, 0.0), Vec3::new(0.0, 0.0, 0.0), Vec3::new(0.0, 0.0, 10.0), Vec3::new(0.0, 10.0, 10.0)],
        ];
        for c in corners {
            let h = d.new_handle();
            d.model.push(Entity::new(h, EntityKind::Face3d(Face3d { corners: c, hidden_edges: 0 })));
        }
        d
    }

    #[test]
    fn isometric_view_projects_3d_box_wider_than_top_plan_and_shades_faces() {
        let mut d = unit_box_drawing();
        let top = crate::build(&d, &Space::Model, &crate::Options::default());
        assert!(!top.depth_ordered);

        d.header.set_view_dir(Vec3::new(1.0, -1.0, 1.0));
        d.header.set_visual_style("Shaded with Edges");
        let iso = crate::build(&d, &Space::Model, &crate::Options::default());
        assert!(iso.depth_ordered);
        assert!(iso.bounds.width() > top.bounds.width(), "isometric projection of cube spans wider than 2D plan face");
        assert!(iso.prims.iter().any(|p| p.kind == Kind::Tris), "shaded style emits face triangles");
        assert!(iso.prims.iter().any(|p| p.kind == Kind::Polyline), "shaded-with-edges emits edges");

        // Headless rasterization produces non-blank shaded pixels.
        let view = crate::raster::View::fit(&iso.bounds, 200, 200, 0.1);
        let pm = crate::raster::render(&iso, &view, &crate::raster::RasterOptions::default()).unwrap();
        let bg = crate::raster::RasterOptions::DARK_BACKGROUND;
        let non_bg = pm.pixels().iter().filter(|px| (px.red(), px.green(), px.blue()) != (bg.0, bg.1, bg.2)).count();
        assert!(non_bg > 500, "expected shaded 3D box pixels, got {non_bg}");
    }

    #[test]
    fn hidden_and_xray_and_conceptual_visual_styles_produce_distinct_primitives() {
        let mut d = unit_box_drawing();
        d.header.set_view_dir(Vec3::new(1.0, -1.0, 1.0));

        d.header.set_visual_style("Hidden");
        let hidden = crate::build(&d, &Space::Model, &crate::Options::default());
        assert!(hidden.prims.iter().any(|p| p.kind == Kind::Mask));
        assert!(hidden.prims.iter().any(|p| p.kind == Kind::Polyline));

        d.header.set_visual_style("X-Ray");
        let xray = crate::build(&d, &Space::Model, &crate::Options::default());
        assert!(xray.prims.iter().any(|p| p.kind == Kind::Tris && p.transparency >= 65));

        d.header.set_visual_style("Shaded");
        let shaded = crate::build(&d, &Space::Model, &crate::Options::default());
        assert!(shaded.prims.iter().any(|p| p.kind == Kind::Tris));
        assert!(!shaded.prims.iter().any(|p| p.kind == Kind::Polyline), "Shaded style omits wireframe edges");

        d.header.set_visual_style("Conceptual");
        let conceptual = crate::build(&d, &Space::Model, &crate::Options::default());
        let tri_colors: std::collections::HashSet<Rgb> =
            conceptual.prims.iter().filter(|p| p.kind == Kind::Tris).map(|p| p.color).collect();
        assert!(tri_colors.len() >= 2, "different face orientations receive distinct Gooch shading");
    }

    #[test]
    fn projected_extents_matches_front_view_height() {
        let d = unit_box_drawing();
        let cam = Camera3d::from_view_dir(Vec3::new(0.0, -1.0, 0.0), Vec3::ZERO);
        let b = projected_extents(&d, &cam);
        assert!((b.width() - 10.0).abs() < 1e-6 && (b.height() - 10.0).abs() < 1e-6, "{b:?}");
    }
}
