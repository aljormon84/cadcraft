//! 3D projected object snaps (OSNAP) for non-Top model views.
//!
//! Finds exact 3D points (`END`, `MID`, `CEN`, `NOD`, `NEA`) whose camera projection lies within
//! `aperture` of the cursor (`cam_uv`), preferring the closest projected match and breaking ties
//! by depth closest to the viewer.

use cadcraft_doc::{Drawing, Entity, EntityKind, Handle};
use cadcraft_geom::{Camera3d, Mat4, Vec2, Vec3};

use crate::select3d::{Geom3d, collect_entity_3d, ocs_mat};
use crate::snap::mode;

/// A 3D object snap hit with both its exact 3D world coordinate and its projected camera coordinate.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SnapHit3d {
    pub point3: Vec3,
    pub projected: Vec2,
    pub depth: f64,
    pub mode: u32,
    pub name: &'static str,
    pub handle: Handle,
}

fn entity_visible_3d(d: &Drawing, e: &Entity, frozen: &[String]) -> bool {
    if d.is_hidden_object(e.handle) || !e.common.visible {
        return false;
    }
    if frozen.iter().any(|f| f.eq_ignore_ascii_case(&e.common.layer)) {
        return false;
    }
    d.layer(&e.common.layer).is_none_or(|l| l.visible())
}

struct SnapCollector<'a> {
    cam: &'a Camera3d,
    cursor: Vec2,
    aperture: f64,
    osmode: u32,
    hits: Vec<(f64, SnapHit3d)>,
}

impl SnapCollector<'_> {
    fn consider(&mut self, handle: Handle, snap_mode: u32, name: &'static str, p3: Vec3) {
        if (self.osmode & snap_mode) == 0 || !p3.is_finite() {
            return;
        }
        let (proj, depth) = self.cam.project_with_depth(p3);
        let dist = proj.dist(self.cursor);
        if dist <= self.aperture {
            self.hits.push((dist, SnapHit3d { point3: p3, projected: proj, depth, mode: snap_mode, name, handle }));
        }
    }

    fn scan_entity(&mut self, d: &Drawing, e: &Entity) {
        let h = e.handle;
        let ocs = ocs_mat(e.common.extrusion);
        match &e.kind {
            EntityKind::Circle(c) => self.consider(h, mode::CEN, "Center", ocs.apply(c.center)),
            EntityKind::Arc(a) => self.consider(h, mode::CEN, "Center", ocs.apply(a.center)),
            EntityKind::Ellipse(el) => self.consider(h, mode::CEN, "Center", ocs.apply(el.center)),
            EntityKind::Point(p) => self.consider(h, mode::NOD, "Node", p.p),
            _ => {}
        }

        let mut g = Geom3d::default();
        let mut expanded = 0;
        collect_entity_3d(d, e, &Mat4::IDENTITY, 0, &mut expanded, &mut g);

        for &pt in &g.pts {
            self.consider(h, mode::NOD, "Node", pt);
        }
        for &(a, b) in &g.segs {
            self.consider(h, mode::END, "Endpoint", a);
            self.consider(h, mode::END, "Endpoint", b);
            self.consider(h, mode::MID, "Midpoint", (a + b) * 0.5);
            if (self.osmode & mode::NEA) != 0 {
                let (pa, _) = self.cam.project_with_depth(a);
                let (pb, _) = self.cam.project_with_depth(b);
                let ab = pb - pa;
                let l2 = ab.dot(ab);
                if l2 > 1e-18 {
                    let t = ((self.cursor - pa).dot(ab) / l2).clamp(0.0, 1.0);
                    let near3 = a + (b - a) * t;
                    self.consider(h, mode::NEA, "Nearest", near3);
                }
            }
        }
    }
}

/// Find all 3D OSNAP candidates within `aperture` of projected cursor `cam_uv`, best first.
pub fn snap_all_in_3d(
    d: &Drawing,
    frozen: &[String],
    cam: &Camera3d,
    cam_uv: Vec2,
    aperture: f64,
    osmode: u32,
) -> Vec<SnapHit3d> {
    if (osmode & mode::OFF) != 0 || (osmode & (mode::END | mode::MID | mode::CEN | mode::NOD | mode::NEA)) == 0 {
        return Vec::new();
    }
    let mut col = SnapCollector { cam, cursor: cam_uv, aperture: aperture.max(1e-9), osmode, hits: Vec::new() };
    for e in d.model.iter() {
        if !entity_visible_3d(d, e, frozen) {
            continue;
        }
        col.scan_entity(d, e);
    }
    // Specific geometric snaps (END/MID/CEN/NOD) take priority over NEA when both are within aperture.
    let priority = |m: u32| if m == mode::NEA { 1u8 } else { 0u8 };
    col.hits.sort_by(|a, b| {
        priority(a.1.mode)
            .cmp(&priority(b.1.mode))
            .then_with(|| a.0.total_cmp(&b.0))
            .then_with(|| b.1.depth.total_cmp(&a.1.depth))
    });
    col.hits.into_iter().map(|(_, hit)| hit).collect()
}

/// Best 3D OSNAP hit within `aperture` of projected cursor `cam_uv`.
pub fn snap_in_3d(
    d: &Drawing,
    frozen: &[String],
    cam: &Camera3d,
    cam_uv: Vec2,
    aperture: f64,
    osmode: u32,
) -> Option<SnapHit3d> {
    snap_all_in_3d(d, frozen, cam, cam_uv, aperture, osmode).into_iter().next()
}
