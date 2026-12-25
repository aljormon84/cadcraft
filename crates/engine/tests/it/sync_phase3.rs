//! Integration tests for Phase 3 synced features:
//! TOLERANCE editing & deconstruct, LEADER tolerance/block JSON annotations, TEXTEDIT on Tolerance,
//! MATCHPROP settings command & center xdata copy, and MLeaderStyle leader/content types + DXF roundtrip.

use cadcraft_engine::Session;
use cadcraft_engine::doc::{EntityKind, Handle, RawTag};
use serde_json::json;

#[test]
fn tolerance_edit_textedit_and_leader_annotation() {
    let mut s = Session::new();
    let r = s.execute("tolerance", &json!({ "at": [0, 0], "symbol": "position", "tol1": "%%c0.1(M)", "datums": ["A"] })).unwrap();
    let h = r["handle"].as_str().unwrap().to_string();

    // Edit via tolerance.edit preserving unspecified fields and updating tol1 + datumId.
    let r2 = s.execute("tolerance.edit", &json!({ "handle": h, "tol1": "%%c0.2(L)", "datumId": "D" })).unwrap();
    let text = r2["text"].as_str().unwrap();
    let f = cadcraft_doc::deconstruct_frame(text);
    assert_eq!(f.lines[0].tol1.as_ref().map(|t| t.value.as_str()), Some("0.2"));
    assert_eq!(f.lines[0].tol1.as_ref().and_then(|t| t.material.as_deref()), Some("L"));
    assert_eq!(f.datum_id, "D");

    // TEXTEDIT updates Tolerance frame text directly.
    s.execute("textedit", &json!({ "handle": h, "text": "{\\Fgdt;c}%%v0.05" })).unwrap();
    let ent_h = Handle::parse_hex(&h).unwrap();
    let EntityKind::Tolerance(t) = &s.doc().unwrap().entity(ent_h).unwrap().kind else { panic!("expected tolerance") };
    assert_eq!(t.text, "{\\Fgdt;c}%%v0.05");

    // LEADER with tolerance parameter creates Leader + Tolerance.
    let rl = s
        .execute("leader", &json!({ "points": [[0, 0], [10, 10], [20, 10]], "tolerance": { "symbol": "flatness", "tol1": "0.02" } }))
        .unwrap();
    let hs = rl["handles"].as_array().unwrap();
    assert_eq!(hs.len(), 2);
    let h_tol = Handle::parse_hex(hs[1].as_str().unwrap()).unwrap();
    assert!(matches!(s.doc().unwrap().entity(h_tol).unwrap().kind, EntityKind::Tolerance(_)));
}

#[test]
fn matchprop_settings_and_center_xdata() {
    let mut s = Session::new();
    let h1 = s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap()["handles"][0].as_str().unwrap().to_string();
    let h2 = s.execute("line", &json!({ "points": [[0, 5], [10, 5]] })).unwrap()["handles"][0].as_str().unwrap().to_string();

    // Add color and ACAD_CENTERLINE xdata to source line.
    let e1 = Handle::parse_hex(&h1).unwrap();
    s.doc_mut()
        .unwrap()
        .modify_entity(e1, |e| {
            e.common.color = cadcraft_doc::color::Color::Index(1);
            e.common.xdata.push(RawTag { code: 1001, value: "ACAD_CENTERLINE".into() });
            e.common.xdata.push(RawTag { code: 1000, value: "CL_DATA".into() });
        })
        .unwrap();

    // Disable color in persistent settings; leave center enabled.
    let st = s.execute("matchprop.settings", &json!({ "properties": { "color": false } })).unwrap();
    assert_eq!(st["color"], false);
    assert_eq!(st["center"], true);

    s.execute("matchprop", &json!({ "source": h1, "targets": [h2] })).unwrap();
    let e2 = Handle::parse_hex(&h2).unwrap();
    let dst = s.doc().unwrap().entity(e2).unwrap();
    assert_ne!(dst.common.color, cadcraft_doc::color::Color::Index(1), "color was disabled in settings");
    assert!(dst.common.xdata.iter().any(|t| t.code == 1001 && t.value == "ACAD_CENTERLINE"));
    assert!(dst.common.xdata.iter().any(|t| t.code == 1000 && t.value == "CL_DATA"));
}

#[test]
fn mleader_style_leader_and_content_types_roundtrip() {
    let mut s = Session::new();
    s.execute("mleaderstyle", &json!({ "name": "SplineNote", "leaderType": "spline", "contentType": "mtext", "current": true })).unwrap();
    let r = s.execute("mleader", &json!({ "points": [[0, 0], [5, 5], [10, 5]], "text": "Curved" })).unwrap();
    let h = Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    let EntityKind::MLeader(m) = &s.doc().unwrap().entity(h).unwrap().kind else { panic!("expected mleader") };
    assert!(m.spline, "MLeader should inherit spline leaderType from active MLeaderStyle");

    // DXF roundtrip preserves leader_type and content_type.
    let dxf = cadcraft_io::write_dxf(s.doc().unwrap());
    let reopened = cadcraft_io::read_dxf(dxf.as_bytes()).unwrap();
    let st = reopened.mleader_styles.iter().find(|x| x.name == "SplineNote").expect("SplineNote style");
    assert_eq!(st.leader_type, 2);
    assert_eq!(st.content_type, 1);
}
