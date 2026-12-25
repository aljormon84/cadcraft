//! Orthographic 3D camera basis, projection, and constrained orbit math.
//!
//! Conventions match DXF/AutoCAD (`$VIEWDIR` points from `$TARGET` toward the viewer):
//! - Top (`0, 0, 1`): `right = +X`, `up = +Y` — exact identity with 2D `(x, y)` coordinates.
//! - Bottom (`0, 0, -1`): `right = +X`, `up = -Y`.
//! - Front (`0, -1, 0`): `right = +X`, `up = +Z`.
//! - Back (`0, 1, 0`): `right = -X`, `up = +Z`.
//! - Right (`1, 0, 0`): `right = +Y`, `up = +Z`.
//! - Left (`-1, 0, 0`): `right = -Y`, `up = +Z`.
//! - Isometric and custom views keep `up` aligned toward `+Z`, with `right × up == view_dir`.

use crate::{Vec2, Vec3};

/// Standard 3D preset view directions and their display labels.
const PRESETS: &[(&str, Vec3)] = &[
    ("Top", Vec3::new(0.0, 0.0, 1.0)),
    ("Bottom", Vec3::new(0.0, 0.0, -1.0)),
    ("Front", Vec3::new(0.0, -1.0, 0.0)),
    ("Back", Vec3::new(0.0, 1.0, 0.0)),
    ("Left", Vec3::new(-1.0, 0.0, 0.0)),
    ("Right", Vec3::new(1.0, 0.0, 0.0)),
    ("SW Isometric", Vec3::new(-1.0, -1.0, 1.0)),
    ("SE Isometric", Vec3::new(1.0, -1.0, 1.0)),
    ("NE Isometric", Vec3::new(1.0, 1.0, 1.0)),
    ("NW Isometric", Vec3::new(-1.0, 1.0, 1.0)),
];

/// An orthographic 3D camera defined by a unit view direction (`$VIEWDIR`) and target (`$TARGET`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Camera3d {
    /// Unit vector from `target` toward the camera.
    pub view_dir: Vec3,
    /// World point projected to `(0, 0)` in camera coordinates.
    pub target: Vec3,
    /// Unit horizontal axis (points right on screen).
    pub right: Vec3,
    /// Unit vertical axis (points up on screen).
    pub up: Vec3,
}

impl Default for Camera3d {
    fn default() -> Self {
        Self::TOP
    }
}

impl Camera3d {
    /// Standard Top plan view (`+Z` view direction, origin target).
    pub const TOP: Self = Self { view_dir: Vec3::Z, target: Vec3::ZERO, right: Vec3::X, up: Vec3::Y };

    /// Construct an orthonormal camera basis from `view_dir` and `target`.
    /// Non-finite or near-zero directions fall back to [`Camera3d::TOP`].
    pub fn from_view_dir(view_dir: Vec3, target: Vec3) -> Self {
        let target = if target.is_finite() { target } else { Vec3::ZERO };
        if !view_dir.is_finite() || view_dir.len() <= 1e-9 {
            return Self { target, ..Self::TOP };
        }
        let d = view_dir.normalized();
        let horiz = d.x.hypot(d.y);
        if horiz <= 1e-6 {
            return if d.z >= 0.0 {
                Self { view_dir: Vec3::Z, target, right: Vec3::X, up: Vec3::Y }
            } else {
                Self { view_dir: -Vec3::Z, target, right: Vec3::X, up: -Vec3::Y }
            };
        }
        let right = Vec3::Z.cross(d).normalized();
        let up = d.cross(right).normalized();
        Self { view_dir: d, target, right, up }
    }

    /// True when this camera is the standard Top plan view (`VIEWDIR == +Z`, `TARGET == 0`).
    pub fn is_plan_top(&self) -> bool {
        (self.view_dir - Vec3::Z).len() <= 1e-6 && self.target.len() <= 1e-9
    }

    /// Project a 3D world point into 2D camera-plane coordinates.
    pub fn project(&self, p: Vec3) -> Vec2 {
        let d = p - self.target;
        Vec2::new(d.dot(self.right), d.dot(self.up))
    }

    /// Project a 3D world point into `(camera_xy, depth)` where larger `depth` is closer to the viewer.
    pub fn project_with_depth(&self, p: Vec3) -> (Vec2, f64) {
        let d = p - self.target;
        (Vec2::new(d.dot(self.right), d.dot(self.up)), d.dot(self.view_dir))
    }

    /// Project a 3D direction vector (ignoring `target`).
    pub fn project_vec(&self, v: Vec3) -> Vec2 {
        Vec2::new(v.dot(self.right), v.dot(self.up))
    }

    /// Signed depth of `p` along `view_dir` (larger is closer to the viewer).
    pub fn depth(&self, p: Vec3) -> f64 {
        (p - self.target).dot(self.view_dir)
    }

    /// Intersect the orthographic view ray through camera-plane point `uv` with the plane
    /// `(plane_origin, plane_normal)`. Returns `None` when the view is nearly edge-on to the plane.
    pub fn unproject_to_plane(&self, uv: Vec2, plane_origin: Vec3, plane_normal: Vec3) -> Option<Vec3> {
        let denom = self.view_dir.dot(plane_normal);
        if !denom.is_finite() || denom.abs() <= 1e-9 {
            return None;
        }
        let ray_origin = self.target + self.right * uv.x + self.up * uv.y;
        let t = (plane_origin - ray_origin).dot(plane_normal) / denom;
        let hit = ray_origin + self.view_dir * t;
        hit.is_finite().then_some(hit)
    }

    /// Constrained spherical orbit: rotate `view_dir` by `delta_az` radians around world Z and
    /// `delta_el` radians in elevation (clamped away from exact poles to preserve orientation).
    pub fn orbit(view_dir: Vec3, delta_az: f64, delta_el: f64) -> Vec3 {
        if !(delta_az.is_finite() && delta_el.is_finite()) {
            return if view_dir.is_finite() && view_dir.len() > 1e-9 { view_dir.normalized() } else { Vec3::Z };
        }
        let d = if view_dir.is_finite() && view_dir.len() > 1e-9 { view_dir.normalized() } else { Vec3::Z };
        let horiz = d.x.hypot(d.y);
        // When starting from the exact Top/Bottom pole, face from -Y (Front) so tilting down
        // enters the intuitive front-3D hemisphere.
        let az = if horiz > 1e-6 { d.y.atan2(d.x) } else { -std::f64::consts::FRAC_PI_2 };
        let el = d.z.clamp(-1.0, 1.0).asin();
        let max_el = 89.5_f64.to_radians();
        let next_az = az + delta_az;
        let next_el = (el + delta_el).clamp(-max_el, max_el);
        let (se, ce) = next_el.sin_cos();
        let (sa, ca) = next_az.sin_cos();
        Vec3::new(ce * ca, ce * sa, se).normalized()
    }

    /// Standard AutoCAD preset name for `view_dir`, or `"Custom View"`.
    pub fn view_label(view_dir: Vec3) -> &'static str {
        if !view_dir.is_finite() || view_dir.len() <= 1e-9 {
            return "Top";
        }
        let n = view_dir.normalized();
        for &(name, dir) in PRESETS {
            if n.dot(dir.normalized()) >= 1.0 - 1e-4 {
                return name;
            }
        }
        "Custom View"
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_cameras_are_orthonormal_and_right_handed() {
        for &(name, dir) in PRESETS {
            let cam = Camera3d::from_view_dir(dir, Vec3::ZERO);
            assert!((cam.right.len() - 1.0).abs() < 1e-12, "{name}");
            assert!((cam.up.len() - 1.0).abs() < 1e-12, "{name}");
            assert!((cam.view_dir.len() - 1.0).abs() < 1e-12, "{name}");
            assert!(cam.right.dot(cam.up).abs() < 1e-12, "{name}");
            assert!(cam.right.dot(cam.view_dir).abs() < 1e-12, "{name}");
            assert!(cam.up.dot(cam.view_dir).abs() < 1e-12, "{name}");
            assert!(cam.right.cross(cam.up).near(cam.view_dir, 1e-12), "{name}");
            assert_eq!(Camera3d::view_label(dir), name);
        }
    }

    #[test]
    fn top_view_is_exact_2d_identity_and_front_shows_xz() {
        let top = Camera3d::from_view_dir(Vec3::Z, Vec3::ZERO);
        assert!(top.is_plan_top());
        assert_eq!(top.project(Vec3::new(3.0, 4.0, 99.0)), Vec2::new(3.0, 4.0));

        let front = Camera3d::from_view_dir(Vec3::new(0.0, -1.0, 0.0), Vec3::ZERO);
        assert!(!front.is_plan_top());
        let (p, depth) = front.project_with_depth(Vec3::new(5.0, -10.0, 7.0));
        assert!(p.near(Vec2::new(5.0, 7.0), 1e-12));
        assert!((depth - 10.0).abs() < 1e-12, "closer point in front (-Y) has larger depth");
    }

    #[test]
    fn orbit_rotates_smoothly_from_top_and_clamps_poles() {
        let tilted = Camera3d::orbit(Vec3::Z, 0.0, -0.5);
        assert!(tilted.y < 0.0 && tilted.z > 0.0, "tilting down from Top moves toward Front: {tilted:?}");
        let clamped = Camera3d::orbit(Vec3::new(1.0, 0.0, 0.0), 0.25, 10.0);
        assert!(clamped.is_finite() && (clamped.len() - 1.0).abs() < 1e-12 && clamped.z < 1.0);
    }

    #[test]
    fn unproject_to_plane_inverts_project_on_xy_plane() {
        let cam = Camera3d::from_view_dir(Vec3::new(1.0, -1.0, 1.0), Vec3::ZERO);
        let p = Vec3::new(12.5, -7.25, 0.0);
        let uv = cam.project(p);
        let hit = cam.unproject_to_plane(uv, Vec3::ZERO, Vec3::Z).unwrap();
        assert!(hit.near(p, 1e-9), "{hit:?} vs {p:?}");
    }
}
