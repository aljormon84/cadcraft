//! Integration tests for Milestone 1 (3D Visualization & Navigation):
//! - Projected 3D `zoom_extents` framing for non-Top preset views
//! - Quiet live orbiting without undo-stack pollution
//! - Headless 3D display-list and raster rendering across visual styles (`2dWireframe`,
//!   `Hidden`, `Shaded`, `Shaded with Edges`, `Conceptual`, `X-Ray`).

use cadcraft_color::Rgb;
use cadcraft_doc::Space;
use cadcraft_engine::Session;
use cadcraft_render::raster::{self, RasterOptions, View};
use cadcraft_render::{Options, build};
use serde_json::json;

#[test]
fn preset_3d_views_frame_projected_height_in_zoom_extents() {
    let mut s = Session::new();
    // Create a tall vertical box (10 x 10 footprint, 60 height along Z).
    s.execute("box", &json!({ "corner": [0, 0, 0], "length": 10, "width": 10, "height": 60 })).unwrap();

    // Top view sees only the 10x10 XY footprint.
    s.execute("view.top", &json!({})).unwrap();
    let top_h = s.state().unwrap().view().height;

    // Front view sees the 60-unit Z elevation — projected height must be significantly larger!
    s.execute("view.front", &json!({})).unwrap();
    let front_v = s.state().unwrap().view();
    assert!(front_v.height > top_h * 3.0, "Front view height ({}) should exceed Top ({top_h}) for a tall box", front_v.height);
    assert!(front_v.center.y > 20.0 && front_v.center.y < 40.0, "Front view center Y should sit near Z=30: {:?}", front_v.center);

    // SW Isometric also frames the full 3D bounding box.
    s.execute("view.swiso", &json!({})).unwrap();
    let iso_h = s.state().unwrap().view().height;
    assert!(iso_h > top_h * 2.0, "SW Isometric height ({iso_h}) should cover Z elevation");
}

#[test]
fn orbit_quiet_updates_viewdir_and_revision_without_undo_spam() {
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let rev_before = s.state().unwrap().revision;

    s.orbit_quiet(0.4, -0.5);
    let rev_after = s.state().unwrap().revision;
    assert!(rev_after > rev_before, "orbit_quiet must bump revision so display list rebuilds");
    assert!(!s.camera3d().is_plan_top(), "orbit_quiet must move camera away from Top");

    // Undoing once must undo the LINE, not the quiet orbit.
    s.execute("undo", &json!({})).unwrap();
    assert!(s.doc().unwrap().model.is_empty(), "LINE should be undone in a single step");
}

#[test]
fn headless_3d_pipeline_renders_shaded_and_hidden_primitives() {
    let mut s = Session::new();
    s.execute("box", &json!({ "corner": [0, 0, 0], "length": 12, "width": 8, "height": 10 })).unwrap();
    s.execute("cylinder", &json!({ "center": [20, 4, 0], "radius": 4, "height": 12 })).unwrap();
    s.execute("view.swiso", &json!({})).unwrap();

    let bg = Rgb(18, 22, 28);
    let mut non_bg_pixels = |style_cmd: &str| -> usize {
        s.execute(style_cmd, &json!({})).unwrap();
        let doc = s.doc().unwrap();
        let list = build(doc, &Space::Model, &Options::default());
        assert_eq!(
            list.depth_ordered,
            style_cmd != "vscurrent.wireframe",
            "{style_cmd} depth_ordered should match VisualStyle::needs_faces()"
        );
        let b = list.bounds;
        assert!(!b.is_empty(), "{style_cmd} display list bounds must be non-empty");
        let view = View::fit(&b, 160, 120, 0.1);
        let pm = raster::render(&list, &view, &RasterOptions { background: bg, ..Default::default() }).expect("pixmap");
        pm.pixels().iter().filter(|px| px.red() != bg.0 || px.green() != bg.1 || px.blue() != bg.2).count()
    };

    let wire = non_bg_pixels("vscurrent.wireframe");
    let hidden = non_bg_pixels("vscurrent.hidden");
    let shaded = non_bg_pixels("vscurrent.shaded");
    let shaded_edges = non_bg_pixels("vscurrent.shadededges");
    let conceptual = non_bg_pixels("vscurrent.conceptual");
    let xray = non_bg_pixels("vscurrent.xray");

    assert!(wire > 50, "wireframe should draw visible edges ({wire})");
    assert!(hidden > 50, "hidden style should draw visible front edges ({hidden})");
    // Shaded styles fill interior face pixels, producing substantially more painted pixels than wireframe.
    assert!(shaded > wire * 2, "shaded ({shaded}) should cover much more area than wireframe ({wire})");
    assert!(shaded_edges > wire * 2, "shaded with edges ({shaded_edges}) should cover interior faces");
    assert!(conceptual > wire * 2, "conceptual ({conceptual}) should fill faces with Gooch shading");
    assert!(xray > wire * 2, "x-ray ({xray}) should paint translucent faces");
}
