//! Integration tests for Phase 5 synchronized features:
//! 3D views (VPOINT, presets, VIEW Orthographic), visual styles (VSCURRENT, HIDE),
//! 3D UCS commands (face, zaxis, x, y, ucsman), PLAN, ELEVATION, TRANSPARENCY,
//! 3DFACE, 3D operations (3DMOVE, 3DROTATE, 3DALIGN, MIRROR3D, 3DARRAY, SLICE,
//! THICKEN, INTERFERE, XEDGES), and 3D modeling primitives.

use cadcraft_doc::EntityKind;
use cadcraft_engine::Session;
use cadcraft_geom::Vec3;
use serde_json::json;

fn typed(s: &mut Session, inputs: &[&str]) {
    for i in inputs {
        s.cmdline(i).unwrap();
    }
}

#[test]
fn vpoint_preset_views_and_view_orthographic() {
    let mut s = Session::new();
    assert_eq!(s.execute("getvar", &json!({ "name": "VIEWDIR" })).unwrap()["value"], json!([0.0, 0.0, 1.0]));
    assert_eq!(s.execute("getvar", &json!({ "name": "TARGET" })).unwrap()["value"], json!([0.0, 0.0, 0.0]));

    let res = s.execute("vpoint", &json!({ "direction": [1, 1, 1] })).unwrap();
    let expected = 1.0 / 3.0_f64.sqrt();
    let d = res["direction"].as_array().unwrap();
    assert!((d[0].as_f64().unwrap() - expected).abs() < 1e-4);
    assert!((d[1].as_f64().unwrap() - expected).abs() < 1e-4);
    assert!((d[2].as_f64().unwrap() - expected).abs() < 1e-4);

    s.execute("setvar", &json!({ "name": "TARGET", "value": [10.0, 20.0, 30.0] })).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "TARGET" })).unwrap()["value"], json!([10.0, 20.0, 30.0]));

    typed(&mut s, &["VPOINT", "0,0,1"]);
    assert_eq!(s.execute("getvar", &json!({ "name": "VIEWDIR" })).unwrap()["value"], json!([0.0, 0.0, 1.0]));

    typed(&mut s, &["VPOINT", "Rotate", "0", "0"]);
    let vd = s.execute("getvar", &json!({ "name": "VIEWDIR" })).unwrap()["value"].as_array().unwrap().clone();
    assert!((vd[0].as_f64().unwrap() - 1.0).abs() < 1e-4);

    s.execute("view.front", &json!({})).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "VIEWDIR" })).unwrap()["value"], json!([0.0, -1.0, 0.0]));
    s.execute("view.neiso", &json!({})).unwrap();
    let d = s.execute("getvar", &json!({ "name": "VIEWDIR" })).unwrap()["value"].as_array().unwrap().clone();
    assert!((d[0].as_f64().unwrap() - expected).abs() < 1e-4);

    // VIEW Orthographic via JSON & interactive command line
    let res = s.execute("view", &json!({ "option": "orthographic", "view": "Front" })).unwrap();
    assert_eq!(res["orthographic"], "Front");
    assert!((s.doc().unwrap().header.view_dir().y + 1.0).abs() < 1e-6);

    typed(&mut s, &["-view", "o", "right"]);
    assert!(s.running.is_none());
    assert!((s.doc().unwrap().header.view_dir().x - 1.0).abs() < 1e-6);

    assert!(s.execute("view", &json!({ "option": "orthographic" })).is_err());
    assert!(s.execute("view", &json!({ "option": "orthographic", "view": "invalid" })).is_err());
}

#[test]
fn visual_styles_vscurrent_hide_and_navigation() {
    let mut s = Session::new();
    assert_eq!(s.execute("getvar", &json!({ "name": "VSCURRENT" })).unwrap()["value"], json!("2dWireframe"));

    s.execute("vscurrent.realistic", &json!({})).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "VSCURRENT" })).unwrap()["value"], json!("Realistic"));

    s.execute("vscurrent.shadededges", &json!({})).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "VSCURRENT" })).unwrap()["value"], json!("Shaded with Edges"));

    s.execute("hide", &json!({})).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "VSCURRENT" })).unwrap()["value"], json!("Hidden"));

    s.cmdline("shademode wireframe").unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "VSCURRENT" })).unwrap()["value"], json!("Wireframe"));

    let r_orbit = s.execute("3dorbit", &json!({ "angle_xy": 45, "angle_z": 30 })).unwrap();
    assert!(r_orbit.get("direction").is_some());

    let r_pan = s.execute("pan.point", &json!({ "base": [0, 0, 0], "displacement": [10, 20, 0] })).unwrap();
    assert_eq!(r_pan["displacement"], json!([10.0, 20.0, 0.0]));
    assert_eq!(s.execute("3ddistance", &json!({ "factor": 1.5 })).unwrap()["factor"], 1.5);
    assert_eq!(s.execute("3dswivel", &json!({ "pan_x": 5, "pan_y": -5 })).unwrap()["pan_x"], 5.0);
    assert_eq!(s.execute("ucsicon.properties", &json!({ "size": 15 })).unwrap()["size"], 15);
    assert_eq!(s.execute("navvcube.settings", &json!({ "opacity": 75 })).unwrap()["opacity"], 75.0);
    assert_eq!(s.execute("lightlist", &json!({})).unwrap()["lights"], json!([]));
}

#[test]
fn ucs_3d_commands_plan_elevation_and_transparency() {
    let mut s = Session::new();

    // ELEVATION sets elevation & thickness
    s.execute("elevation", &json!({ "elevation": 15.0, "thickness": 2.5 })).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "ELEVATION" })).unwrap()["value"], json!(15.0));
    assert_eq!(s.execute("getvar", &json!({ "name": "THICKNESS" })).unwrap()["value"], json!(2.5));

    // TRANSPARENCY sets CETRANSPARENCY
    s.execute("transparency", &json!({ "value": 50 })).unwrap();
    assert_eq!(s.execute("transparency", &json!({})).unwrap()["value"], "50");
    s.execute("transparency", &json!({ "value": "ByLayer" })).unwrap();
    assert_eq!(s.execute("transparency", &json!({})).unwrap()["value"], "ByLayer");
    assert!(s.execute("transparency", &json!({ "value": 95 })).is_err());

    // UCS Face aligns to 3D face
    let r_face = s.execute("3dface", &json!({ "points": [[0, 0, 0], [10, 0, 0], [10, 10, 0], [0, 10, 0]] })).unwrap();
    let face_h = r_face["handle"].as_str().unwrap();
    let r_ucs = s.execute("ucs.face", &json!({ "handle": face_h })).unwrap();
    assert_eq!(r_ucs["origin"], json!([0.0, 0.0, 0.0]));
    assert_eq!(r_ucs["xAxis"], json!([1.0, 0.0, 0.0]));
    assert_eq!(r_ucs["yAxis"], json!([0.0, 1.0, 0.0]));

    // UCS ZAxis & rotate X/Y & PLAN & UCSMAN
    s.execute("ucs.zaxis", &json!({ "origin": [0, 0, 0], "zAxis": [0, 0, 5] })).unwrap();
    assert_eq!(s.execute("getvar", &json!({ "name": "UCSXDIR" })).unwrap()["value"], json!([1.0, 0.0, 0.0]));
    s.execute("ucs.x", &json!({ "angle": 90.0 })).unwrap();
    assert!(s.ucs().z().near(Vec3::new(0.0, -1.0, 0.0), 1e-6));

    assert_eq!(s.execute("plan", &json!({ "mode": "current" })).unwrap()["plan"], "current");
    assert!(s.doc().unwrap().header.view_dir().near(Vec3::new(0.0, -1.0, 0.0), 1e-6));
    assert_eq!(s.execute("plan", &json!({ "mode": "world" })).unwrap()["plan"], "world");
    assert!(s.doc().unwrap().header.view_dir().near(Vec3::Z, 1e-6));

    s.execute("ucs.world", &json!({})).unwrap();
    s.execute("ucs", &json!({ "option": "named", "action": "save", "name": "Deck" })).unwrap();
    assert_eq!(s.execute("ucsman", &json!({})).unwrap()["ucss"], json!(["Deck"]));
    assert_eq!(s.execute("plan.named", &json!({ "name": "Deck" })).unwrap()["plan"], "Deck");
}

#[test]
fn ops3d_transform_face3d_and_operations() {
    let mut s = Session::new();

    let res = s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap();
    let h = res["handles"][0].as_str().unwrap().to_string();

    s.execute("3dmove", &json!({ "handles": [h], "delta": [5, 5, 20] })).unwrap();
    let l = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Line(l) = &e.kind { Some(l.clone()) } else { None }).unwrap();
    assert_eq!(l.a, Vec3::new(5.0, 5.0, 20.0));
    assert_eq!(l.b, Vec3::new(15.0, 5.0, 20.0));

    s.execute("3drotate", &json!({ "handles": [h], "base": [5, 5, 20], "axis": "Z", "angle": 90.0 })).unwrap();
    let l = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Line(l) = &e.kind { Some(l.clone()) } else { None }).unwrap();
    assert!(l.a.near(Vec3::new(5.0, 5.0, 20.0), 1e-5));
    assert!(l.b.near(Vec3::new(5.0, 15.0, 20.0), 1e-5));

    s.execute(
        "3dalign",
        &json!({
            "handles": [h],
            "source": [[5, 5, 20], [5, 15, 20]],
            "dest": [[10, 20, 5], [20, 20, 5]]
        }),
    )
    .unwrap();
    let l = s.doc().unwrap().model.iter().find_map(|e| if let EntityKind::Line(l) = &e.kind { Some(l.clone()) } else { None }).unwrap();
    assert!(l.a.near(Vec3::new(10.0, 20.0, 5.0), 1e-5));
    assert!(l.b.near(Vec3::new(20.0, 20.0, 5.0), 1e-5));

    // 3DFACE + MIRROR3D + 3DARRAY
    let f = s.execute("3dface", &json!({ "points": [[1, 2, 3], [5, 2, 3], [5, 6, 3], [1, 6, 3]], "invisible": [1] })).unwrap();
    let fh = f["handle"].as_str().unwrap().to_string();
    let m = s.execute("mirror3d", &json!({ "handles": [fh], "plane": "XY", "erase": false })).unwrap();
    let mh = m["mirrored"][0].as_str().unwrap();
    let mirrored = s.doc().unwrap().model.iter().find(|e| e.handle.hex() == mh).unwrap();
    let EntityKind::Face3d(mf) = &mirrored.kind else { panic!("expected face3d") };
    assert_eq!(mf.corners[0], Vec3::new(1.0, 2.0, -3.0));
    assert_eq!(mf.hidden_edges, 2);

    let arr = s
        .execute("3darray", &json!({ "handles": [fh], "type": "rectangular", "rows": 2, "cols": 2, "levels": 2, "rowDist": 10, "colDist": 10, "levelDist": 10 }))
        .unwrap();
    assert_eq!(arr["created"].as_array().unwrap().len(), 7);
}

#[test]
fn modeling3d_primitives_extrude_revolve_and_surface_ops() {
    let mut s = Session::new();

    let box_r = s.execute("box", &json!({ "corner1": [0, 0, 0], "corner2": [10, 20, 30] })).unwrap();
    assert_eq!(box_r["handles"].as_array().unwrap().len(), 6);
    let h0 = box_r["handles"][0].as_str().unwrap().to_string();

    assert_eq!(s.execute("wedge", &json!({ "corner1": [0, 0, 0], "corner2": [10, 10, 0], "height": 5 })).unwrap()["handles"].as_array().unwrap().len(), 5);
    assert_eq!(s.execute("cylinder", &json!({ "center": [0, 0, 0], "radius": 5, "height": 10, "segments": 8 })).unwrap()["handles"].as_array().unwrap().len(), 24);
    assert_eq!(s.execute("cone", &json!({ "center": [0, 0, 0], "radius": 5, "height": 10, "segments": 8 })).unwrap()["handles"].as_array().unwrap().len(), 16);
    assert!(!s.execute("sphere", &json!({ "center": [0, 0, 0], "radius": 5, "segments": 6 })).unwrap()["handles"].as_array().unwrap().is_empty());
    assert!(!s.execute("torus", &json!({ "center": [0, 0, 0], "radius": 10, "tubeRadius": 2, "segments": 8 })).unwrap()["handles"].as_array().unwrap().is_empty());
    assert_eq!(s.execute("pyramid", &json!({ "center": [0, 0, 0], "radius": 5, "height": 10, "sides": 4 })).unwrap()["handles"].as_array().unwrap().len(), 8);
    assert_eq!(
        s.execute("polysolid", &json!({ "points": [[0, 0, 0], [10, 0, 0], [10, 10, 0]], "width": 1, "height": 3 })).unwrap()["handles"]
            .as_array()
            .unwrap()
            .len(),
        8
    );

    // Extrude & Revolve
    let line_h = s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap()["handles"][0].as_str().unwrap().to_string();
    assert_eq!(s.execute("extrude", &json!({ "handles": [line_h], "height": 5 })).unwrap()["handles"].as_array().unwrap().len(), 1);
    assert_eq!(s.execute("revolve", &json!({ "handles": [line_h], "axisP1": [0, 0, 0], "axisP2": [0, 1, 0], "angle": 360 })).unwrap()["handles"].as_array().unwrap().len(), 16);

    // Thicken, XEdges, Slice, Interfere
    assert_eq!(s.execute("thicken", &json!({ "handles": [h0], "thickness": 2.0 })).unwrap()["handles"].as_array().unwrap().len(), 5);
    assert_eq!(s.execute("xedges", &json!({ "handles": [h0] })).unwrap()["handles"].as_array().unwrap().len(), 4);
    assert!(!s.execute("slice", &json!({ "handles": [h0], "p1": [5, 0, 0], "p2": [5, 10, 0], "p3": [5, 0, 10], "keepBoth": true })).unwrap()["handles"].as_array().unwrap().is_empty());
    assert!(s.execute("interfere", &json!({})).unwrap().get("interferences").is_some());

    // Unsupported surface/solid commands explicitly report not available yet
    // (`convtosolid` is now implemented in Milestone 3 and covered in view3d_milestone2_3).
    for cmd in ["convtosurface", "extractisolines", "sweep", "loft", "mesh", "revsurf", "tabsurf", "rulesurf", "edgesurf"] {
        let err = s.execute(cmd, &json!({})).unwrap_err().to_string();
        assert!(err.contains("not available yet"), "{cmd}: {err}");
    }
}

#[test]
fn extra_hatch_patterns_are_available() {
    for name in ["CROSS30", "CROSS60", "TRIANG", "CHECKER", "HERRINGBONE", "PARQUET"] {
        assert!(cadcraft_doc::library::pattern(name).is_some(), "missing pattern {name}");
    }
}
