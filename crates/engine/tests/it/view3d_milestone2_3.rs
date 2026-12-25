//! Integration tests for Milestone 2 (3D Picking, Window Selection, 3D OSNAP, UCS Unprojection)
//! and Milestone 3 (3D Solid Modeling: CONVTOSOLID, CSG UNION/SUBTRACT/INTERSECT, SLICE with caps,
//! 3D MASSPROP, and DXF round-trip persistence).

use cadcraft_doc::{EntityKind, Face3d, Line, Space};
use cadcraft_engine::{Session, select};
use cadcraft_geom::{Bounds2, Vec2, Vec3};
use serde_json::json;

#[test]
fn picking_3d_prefers_front_face_over_back_face_in_shaded_view() {
    let mut s = Session::new();
    let back = s
        .add_entity(EntityKind::Face3d(Face3d {
            corners: [Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(10.0, 10.0, 0.0), Vec3::new(0.0, 10.0, 0.0)],
            hidden_edges: 0,
        }))
        .unwrap();
    let front = s
        .add_entity(EntityKind::Face3d(Face3d {
            corners: [Vec3::new(0.0, 0.0, 10.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(10.0, 10.0, 10.0), Vec3::new(0.0, 10.0, 10.0)],
            hidden_edges: 0,
        }))
        .unwrap();

    s.execute("view.swiso", &json!({})).unwrap();
    s.execute("vscurrent.shaded", &json!({})).unwrap();
    let cam = s.camera3d();

    // Picking at the projected center of the upper (front) face must pick `front`, not `back`.
    let p_front = cam.project(Vec3::new(5.0, 5.0, 10.0));
    let hit = select::pick_in(s.doc().unwrap(), &Space::Model, &[], p_front, 0.5);
    assert_eq!(hit, Some(front), "frontmost shaded face should win depth-ordered 3D pick");

    // Window selection in Front view frames Z height properly.
    s.execute("view.front", &json!({})).unwrap();
    let box_top_only = Bounds2::new(Vec2::new(-1.0, 8.0), Vec2::new(11.0, 12.0));
    let sel = select::select_window_in(s.doc().unwrap(), &Space::Model, &[], box_top_only, false);
    assert_eq!(sel, vec![front], "window around Z=10 in Front view must select only `front` (not `back` {back:?})");
}

#[test]
fn osnap_3d_and_ucs_unprojection_return_exact_3d_coordinates() {
    let mut s = Session::new();
    // Enable END (1) | MID (2) | CEN (4) in OSMODE for this test.
    s.execute("setvar", &json!({ "name": "OSMODE", "value": 7 })).unwrap();
    let a = Vec3::new(0.0, 0.0, 0.0);
    let b = Vec3::new(10.0, 0.0, 15.0);
    let line_h = s.add_entity(EntityKind::Line(Line { a, b })).unwrap();
    s.execute("view.swiso", &json!({})).unwrap();
    let cam = s.camera3d();

    let hit_end = s.snap_3d(cam.project(b) + Vec2::new(0.05, -0.05), 0.5).expect("END 3D snap");
    assert_eq!(hit_end.handle, line_h);
    assert_eq!(hit_end.name, "Endpoint");
    assert!(hit_end.point3.near(b, 1e-6), "3D END snap must preserve Z=15: {:?}", hit_end.point3);

    let mid = (a + b) * 0.5;
    let hit_mid = s.snap_3d(cam.project(mid) + Vec2::new(0.04, 0.04), 0.5).expect("MID 3D snap");
    assert_eq!(hit_mid.name, "Midpoint");
    assert!(hit_mid.point3.near(mid, 1e-6), "3D MID snap must preserve Z=7.5: {:?}", hit_mid.point3);

    let on_xy = Vec3::new(7.25, 4.5, 0.0);
    let unproj = s.unproject_to_ucs_plane(cam.project(on_xy)).expect("UCS plane unprojection");
    assert!(unproj.near(on_xy, 1e-9), "unprojection must recover exact UCS XY point: {unproj:?}");
}

#[test]
fn convtosolid_booleans_slice_massprop_and_dxf_roundtrip() {
    let mut s = Session::new();

    // Create two overlapping 10x10x10 boxes and convert each into a closed PolyfaceMesh solid.
    let box_a = s.execute("box", &json!({ "corner1": [0, 0, 0], "corner2": [10, 10, 10] })).unwrap();
    let solid_a = s.execute("convtosolid", &json!({ "handles": box_a["handles"] })).unwrap();
    let ha = solid_a["handle"].as_str().unwrap().to_string();
    assert!((solid_a["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-3);

    let box_b = s.execute("box", &json!({ "corner1": [5, 0, 0], "corner2": [15, 10, 10] })).unwrap();
    let solid_b = s.execute("convtosolid", &json!({ "handles": box_b["handles"] })).unwrap();
    let hb = solid_b["handle"].as_str().unwrap().to_string();
    assert!((solid_b["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-3);

    // MASSPROP on 3D solid A: volume 1000, surface area 600, centroid [5, 5, 5].
    let mp = s.execute("massprop", &json!({ "handles": [&ha] })).unwrap();
    let solid_mp = &mp["solids"][0];
    assert!((solid_mp["volume"].as_f64().unwrap() - 1000.0).abs() < 1e-3);
    assert!((solid_mp["surfaceArea"].as_f64().unwrap() - 600.0).abs() < 1e-3);
    assert!((solid_mp["centroid"][0].as_f64().unwrap() - 5.0).abs() < 1e-3);

    // SUBTRACT B from A -> remaining [0..5, 0..10, 0..10] has volume 500, centroid X = 2.5.
    let sub = s.execute("subtract", &json!({ "from": [&ha], "remove": [&hb] })).unwrap();
    let hs = sub["handle"].as_str().unwrap().to_string();
    let mp_sub = s.execute("massprop", &json!({ "handles": [&hs] })).unwrap();
    assert!((mp_sub["solids"][0]["volume"].as_f64().unwrap() - 500.0).abs() < 1e-2);
    assert!((mp_sub["solids"][0]["centroid"][0].as_f64().unwrap() - 2.5).abs() < 1e-2);

    // SLICE the remaining 500-volume solid at Z = 4 keeping both capped halves (300 + 200).
    let sliced = s
        .execute("slice", &json!({ "handles": [&hs], "p1": [0, 0, 4], "p2": [10, 0, 4], "p3": [0, 10, 4], "keepBoth": true }))
        .unwrap();
    let halves: Vec<String> = sliced["handles"].as_array().unwrap().iter().map(|v| v.as_str().unwrap().to_string()).collect();
    assert_eq!(halves.len(), 2, "keepBoth slice should produce 2 closed solids");
    let mp_halves = s.execute("massprop", &json!({ "handles": &halves })).unwrap();
    let v0 = mp_halves["solids"][0]["volume"].as_f64().unwrap();
    let v1 = mp_halves["solids"][1]["volume"].as_f64().unwrap();
    assert!((v0 + v1 - 500.0).abs() < 1e-2, "sliced volumes {v0} + {v1} must sum to 500");

    // UNION the two halves back into one solid of volume 500.
    let reunited = s.execute("union", &json!({ "handles": &halves })).unwrap();
    let hu = reunited["handle"].as_str().unwrap().to_string();
    let mp_u = s.execute("massprop", &json!({ "handles": [&hu] })).unwrap();
    assert!((mp_u["solids"][0]["volume"].as_f64().unwrap() - 500.0).abs() < 1e-2);

    // DXF round-trip preserves the PolyfaceMesh solid cleanly.
    let bytes = cadcraft_io::write_dxf(s.doc().unwrap());
    let reloaded = cadcraft_io::read_dxf(bytes.as_bytes()).expect("DXF reload");
    let has_polyface = reloaded.model.iter().any(|e| matches!(e.kind, EntityKind::PolyfaceMesh(_)));
    assert!(has_polyface, "CSG solid PolyfaceMesh must survive DXF round-trip");
}
