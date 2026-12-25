use cadcraft_geom::{Camera3d, Vec3};

use super::{Bounds2, Result, Session, Space, Vec2, View};
use crate::view::{Refused, with_margin};

impl Session {
    // ---------------- views ----------------

    /// Active 3D orthographic camera (`VIEWDIR` and `TARGET`).
    pub fn camera3d(&self) -> Camera3d {
        match self.doc() {
            Ok(d) => Camera3d::from_view_dir(d.header.view_dir(), d.header.target()),
            Err(_) => Camera3d::TOP,
        }
    }

    /// Active visual style (`VSCURRENT`).
    pub fn visual_style(&self) -> String {
        self.doc().map(|d| d.header.visual_style()).unwrap_or_else(|_| "2dWireframe".into())
    }

    /// True while an interactive 3D Orbit command (`3dorbit` or `3dforbit`) is running.
    pub fn orbit_active(&self) -> bool {
        self.running.as_ref().is_some_and(|r| matches!(r.id.as_str(), "3dorbit" | "3dforbit"))
    }

    /// Quietly orbit the 3D view direction by `(delta_az, delta_el)` radians (mouse drag).
    pub fn orbit_quiet(&mut self, delta_az: f64, delta_el: f64) {
        let cur = self.camera3d().view_dir;
        let next = Camera3d::orbit(cur, delta_az, delta_el);
        self.set_view_dir_quiet(next);
    }

    /// Quietly set the 3D view direction (`VIEWDIR`) without adding an undo step.
    pub fn set_view_dir_quiet(&mut self, dir: Vec3) {
        if let Ok(st) = self.state_mut() {
            st.set_view_dir_quiet(dir);
        }
    }

    /// Best 3D object snap at projected camera coordinate `cam_uv` in non-Top Model views.
    pub fn snap_3d(&self, cam_uv: Vec2, aperture: f64) -> Option<crate::snap3d::SnapHit3d> {
        if self.space() != Space::Model {
            return None;
        }
        let cam = self.camera3d();
        if cam.is_plan_top() {
            return None;
        }
        let d = self.doc().ok()?;
        let osmode = self.drafting_settings().osmode;
        crate::snap3d::snap_in_3d(d, self.viewport_frozen(), &cam, cam_uv, aperture, osmode)
    }

    /// Unproject a projected camera coordinate `cam_uv` onto the active UCS XY plane (at `ELEVATION`).
    pub fn unproject_to_ucs_plane(&self, cam_uv: Vec2) -> Option<Vec3> {
        let cam = self.camera3d();
        let u = self.input_ucs();
        let elev = self.doc().map(|d| d.header.elevation()).unwrap_or(0.0);
        let z = u.z().normalized();
        cam.unproject_to_plane(cam_uv, u.origin + z * elev, z)
    }

    /// The limits of the space being edited: the sheet in paper space, else LIMMIN/LIMMAX.
    pub fn zoom_limits(&self) -> Result<Bounds2> {
        let d = self.doc()?;
        if let Space::Paper(name) = self.space()
            && let Some(sheet) = cadcraft_render::sheet(d, &name)
        {
            return Ok(sheet.bounds());
        }
        let lo = d.header.point("LIMMIN").map(|p| p.xy()).unwrap_or(Vec2::ZERO);
        let hi = d.header.point("LIMMAX").map(|p| p.xy()).unwrap_or(Vec2::new(12.0, 9.0));
        Ok(Bounds2::new(lo, hi))
    }

    /// Fit the view to the extents of the space being edited (its limits when it is empty), 5%
    /// to spare (none when that alone would overflow the height). A refused fit keeps the view, says why on the command line and returns that
    /// message.
    pub fn zoom_extents(&mut self) -> Result<Option<&'static str>> {
        let space = self.space();
        let ext = {
            let d = self.doc()?;
            let cam = Camera3d::from_view_dir(d.header.view_dir(), d.header.target());
            if space == Space::Model && !cam.is_plan_top() {
                cadcraft_render::projected_extents(d, &cam)
            } else {
                d.extents(&space)
            }
        };
        let (w, h) = self.viewport_px;
        let ext = if ext.is_empty() { self.zoom_limits()? } else { ext };
        let st = self.state_mut()?;
        let aspect = st.zoom_aspect(w / h.max(1.0));
        let twist = st.zoom_frame().twist;
        // As ZOOM's other fits: extents a view can't hold keep the view, and say so (#3812).
        let refused = match View::twisted_box_whole(ext, twist) {
            None => Some(Refused::TooLarge),
            Some((center, bw, bh)) => {
                let height = with_margin(bh.max(bw / aspect.max(1e-6)).max(1e-6), 1.05);
                st.try_zoom_frame(View { center, height, twist }).err()
            }
        };
        let said = refused.map(Refused::zoom_message);
        if let Some(m) = said {
            self.echo(m);
        }
        Ok(said)
    }

    /// The tallest view `zoom_about` keeps: it clamps to this, so a fit taller than this is cut
    /// down by it.
    pub(crate) const MAX_ZOOM_HEIGHT: f64 = 1e12;

    /// Zoom by `factor` (> 1 zooms in) keeping `about` fixed on screen.
    pub fn zoom_about(&mut self, factor: f64, about: Vec2) -> Result<()> {
        if !(factor.is_finite() && factor > 0.0) {
            return Ok(());
        }
        let st = self.state_mut()?;
        let v = st.view();
        let h = (v.height / factor).clamp(1e-9, Self::MAX_ZOOM_HEIGHT);
        let k = h / v.height;
        let c = about + (v.center - about) * k;
        st.set_view_quiet(View { center: c, height: h, twist: v.twist });
        Ok(())
    }
}
