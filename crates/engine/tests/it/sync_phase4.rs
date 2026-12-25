//! Integration tests for Phase 4 synced features:
//! IMAGECLIP & unified CLIP, MPOLYGON & HATCH inherit, tolerant DXF RECOVER, and AUTOSNAP bits.

use cadcraft_doc::{Common, EntityKind, Handle, Image, Space};
use cadcraft_engine::Session;
use cadcraft_geom::{Vec2, Vec3};
use serde_json::json;

#[test]
fn imageclip_and_unified_clip_work_on_images_and_blocks() {
    let mut s = Session::new();
    let img = Image {
        name: "photo".into(),
        path: "photo.png".into(),
        insert: Vec3::ZERO,
        u: Vec3::new(1.0, 0.0, 0.0),
        v: Vec3::new(0.0, 1.0, 0.0),
        size: Vec2::new(100.0, 100.0),
        pixel_size: Vec2::new(1.0, 1.0),
        clip: Vec::new(),
        clipping: false,
        fade: 0,
        brightness: 50,
        contrast: 50,
        display: 7,
        resolution_units: 0,
    };
    let ih = s.doc_mut().unwrap().add(&Space::Model, Common::default(), EntityKind::Image(img)).unwrap();

    // IMAGECLIP rectangular clip.
    s.execute("imageclip", &json!({ "handle": ih.hex(), "rect": [[10, 10], [50, 40]] })).unwrap();
    let EntityKind::Image(after) = &s.doc().unwrap().entity(ih).unwrap().kind else { panic!("expected image") };
    assert!(after.clipping);
    assert_eq!(after.clip.len(), 4);

    // Unified CLIP dispatches off/on/generate_polyline/delete to IMAGECLIP.
    s.execute("clip", &json!({ "handle": ih.hex(), "off": true })).unwrap();
    let EntityKind::Image(off) = &s.doc().unwrap().entity(ih).unwrap().kind else { panic!("expected image") };
    assert!(!off.clipping);

    let pl = s.execute("clip", &json!({ "handle": ih.hex(), "generate_polyline": true })).unwrap();
    assert!(pl.get("polyline").and_then(|v| v.as_str()).is_some());

    s.execute("clip", &json!({ "handle": ih.hex(), "delete": true })).unwrap();
    let EntityKind::Image(del) = &s.doc().unwrap().entity(ih).unwrap().kind else { panic!("expected image") };
    assert!(del.clip.is_empty() && !del.clipping);

    // Unified CLIP dispatches block inserts to upstream XCLIP.
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    s.execute("block", &json!({ "name": "B1", "base": [0, 0], "handles": [s.doc().unwrap().model.iter().last().unwrap().handle.hex()] })).unwrap();
    let ins_h = s.execute("insert", &json!({ "name": "B1", "at": [0, 0] })).unwrap()["handle"].as_str().unwrap().to_string();
    s.execute("clip", &json!({ "handle": ins_h, "rect": [[1, -1], [8, 1]] })).unwrap();
    let h_ins = Handle::parse_hex(&ins_h).unwrap();
    let EntityKind::Insert(ins) = &s.doc().unwrap().entity(h_ins).unwrap().kind else { panic!("expected insert") };
    assert!(ins.clip.as_ref().is_some_and(|c| c.enabled));
}

#[test]
fn mpolygon_and_hatch_inherit() {
    let mut s = Session::new();
    let r = s.execute("mpolygon", &json!({ "points": [[0, 0], [10, 0], [10, 10], [0, 10]], "pattern": "ANSI31" })).unwrap();
    let boundary = r["boundary"].as_str().unwrap();
    assert!(Handle::parse_hex(boundary).is_some());
    let hatches: Vec<_> = s.doc().unwrap().model.iter().filter(|e| matches!(e.kind, EntityKind::Hatch(_))).collect();
    assert_eq!(hatches.len(), 1);
    let src_h = hatches[0].handle.hex();

    // Inherit pattern/scale/angle from existing hatch into a new rectangle.
    let rect2 = s.execute("rectang", &json!({ "p1": [20, 0], "p2": [30, 10] })).unwrap()["handle"].as_str().unwrap().to_string();
    let r2 = s.execute("hatch", &json!({ "handles": [rect2], "inherit": src_h })).unwrap();
    let h2 = Handle::parse_hex(r2["handle"].as_str().unwrap()).unwrap();
    let EntityKind::Hatch(hh) = &s.doc().unwrap().entity(h2).unwrap().kind else { panic!("expected hatch") };
    assert_eq!(hh.pattern, "ANSI31");
}

#[test]
fn autosnap_bits_control_marker_magnet_and_tooltips() {
    let mut s = Session::new();
    assert_eq!(s.execute("getvar", &json!({ "name": "AUTOSNAP" })).unwrap()["value"], json!(63));
    assert!(s.settings.autosnap_marker && s.settings.autosnap_magnet && s.settings.autosnap_tooltip && s.settings.autosnap_track_tooltip);

    // Disable magnet (bit 2) and tooltip (bit 4) while keeping marker (1) + polar (8) + otrack (16) + track tooltip (32) = 57.
    s.execute("setvar", &json!({ "name": "AUTOSNAP", "value": 57 })).unwrap();
    assert!(s.settings.autosnap_marker);
    assert!(!s.settings.autosnap_magnet);
    assert!(!s.settings.autosnap_tooltip);
    assert!(s.settings.polarmode && s.settings.otrack && s.settings.autosnap_track_tooltip);

    // With magnet off, snap_cursor still detects the snap hit but leaves `point` at raw cursor.
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let q = cadcraft_engine::snap::tracking::CursorQuery {
        base: None,
        deferred: false,
        corner: false,
        aperture: 2.0,
        tol: 0.5,
        now: 1.0,
        shift: false,
    };
    let res = s.snap_cursor(Vec2::new(0.3, 0.2), &q);
    assert!(res.snap.is_some());
    assert!(res.point.near(Vec2::new(0.3, 0.2), 1e-9), "magnet off should keep raw cursor point");
}

#[test]
fn read_recovering_salvages_truncated_dxf() {
    let mut s = Session::new();
    s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let valid_dxf = cadcraft_io::write_dxf(s.doc().unwrap());
    // Truncate EOF and append malformed garbage line.
    let truncated = valid_dxf.trim_end_matches("EOF\n").trim_end_matches("0\n").to_string() + "NOT_A_CODE\n";
    let recovered = cadcraft_io::read_recovering(truncated.as_bytes(), "broken.dxf").expect("should salvage truncated dxf");
    assert_eq!(recovered.model.len(), 1);
}
