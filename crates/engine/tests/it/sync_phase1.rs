//! Tests for Phase 1 synced integration features: -ATTEDIT color books, OVERKILL polyline-vs-object
//! comparison, polyline AddVertex arc curvature preservation, multi-space COMPARE, interactive
//! SAVEAS format prompt, and expanded SETVAR defaults.

use cadcraft_color::{Color, Rgb};
use cadcraft_doc::{EntityKind, Handle, LwPolyline};
use cadcraft_engine::grips::{GripAction, grip_action};
use cadcraft_engine::{Input, Session};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::json;

#[test]
fn dash_attedit_colorbook_sets_true_color() {
    let mut s = Session::new();
    s.execute("attdef", &json!({"tag": "T", "prompt": "T?", "default": "v", "at": [0, 0], "height": 1.0})).unwrap();
    let hs: Vec<String> = s.doc().unwrap().model.iter().map(|e| e.handle.hex()).collect();
    s.execute("block", &json!({"name": "B", "base": [0, 0], "handles": hs, "keep": "delete"})).unwrap();
    let ins = Handle::parse_hex(s.execute("insert", &json!({"name": "B", "at": [0, 0]})).unwrap()["handle"].as_str().unwrap()).unwrap();

    s.cmdline("-attedit").unwrap();
    for a in ["y", "*", "*", "*"] {
        s.cmdline(a).unwrap();
    }
    s.input(Input::Pick(vec![ins])).unwrap();
    s.input(Input::Enter).unwrap();
    for a in ["Color", "COlorbook", "RAL Classic", "RAL 1000", "Next"] {
        s.cmdline(a).unwrap();
    }
    let EntityKind::Insert(i) = &s.doc().unwrap().entity(ins).unwrap().kind else { panic!("insert") };
    assert_eq!(i.attribs[0].props.color, Some(Color::True(Rgb(206, 198, 140))));
}

#[test]
fn overkill_removes_line_covered_by_polyline_segment() {
    let mut s = Session::new();
    s.execute("pline", &json!({"points": [[0, 0], [10, 0], [10, 10]]})).unwrap();
    s.execute("line", &json!({"points": [[2, 0], [8, 0]]})).unwrap();
    assert_eq!(s.doc().unwrap().model.len(), 2);
    let r = s.execute("overkill", &json!({})).unwrap();
    assert_eq!(r["deleted"], 1);
    assert_eq!(s.doc().unwrap().model.len(), 1);
}

#[test]
fn add_vertex_on_arc_segment_preserves_curvature() {
    let pl = EntityKind::LwPolyline(LwPolyline {
        vertices: vec![PolyVertex { p: Vec2::new(0.0, 0.0), bulge: 1.0, start_width: 0.0, end_width: 0.0 }, PolyVertex::new(Vec2::new(10.0, 0.0))],
        closed: false,
        const_width: 0.0,
        elevation: 0.0,
        plinegen: false,
    });
    // Semicircle from (0,0) to (10,0) curving downward through (5,-5) (CCW bulge = 1).
    let edited = grip_action(&pl, 1, GripAction::AddVertex, Some(Vec2::new(5.0, -5.0)), None).unwrap();
    let EntityKind::LwPolyline(res) = edited else { panic!("pline") };
    assert_eq!(res.vertices.len(), 3);
    assert!(res.vertices[0].bulge > 0.3 && res.vertices[0].bulge < 0.5, "b1={}", res.vertices[0].bulge);
    assert!(res.vertices[1].bulge > 0.3 && res.vertices[1].bulge < 0.5, "b2={}", res.vertices[1].bulge);
}

#[test]
fn compare_all_spaces_counts_paper_space_differences() {
    let mut s = Session::new();
    s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap();
    s.execute("layout.set", &json!({"name": "Layout1"})).unwrap();
    s.execute("line", &json!({"points": [[0, 0], [5, 5]]})).unwrap();
    s.execute("layout.set", &json!({"name": "Model"})).unwrap();

    s.execute("new", &json!({})).unwrap();
    s.execute("line", &json!({"points": [[0, 0], [10, 0]]})).unwrap();

    let r = s.execute("compare", &json!({"document": 0, "space": "all"})).unwrap();
    assert_eq!(r["space"], "all spaces");
    assert_eq!(r["counts"]["removed"], 1);
    assert_eq!(r["counts"]["common"], 1);
}

#[test]
fn saveas_interactive_prompts_for_format_and_version() {
    let mut s = Session::new();
    s.start("saveas").unwrap();
    assert!(s.prompt_text().contains("Enter file format or save path"), "{}", s.prompt_text());
    s.cmdline("Formats").unwrap();
    assert!(s.log.iter().any(|l| l.contains("Available formats:")), "{:?}", s.log);
    s.cmdline("DXF").unwrap();
    assert!(s.prompt_text().contains("Save as binary DXF?"), "{}", s.prompt_text());
    s.cmdline("Yes").unwrap();
    assert!(s.prompt_text().contains("Save drawing as"), "{}", s.prompt_text());
    s.input(Input::Cancel).unwrap();
    assert!(s.running.is_none());
}

#[test]
fn setvar_reports_expanded_drawing_defaults() {
    let mut s = Session::new();
    assert_eq!(s.execute("getvar", &json!({"name": "CELWEIGHT"})).unwrap()["value"], -1);
    assert_eq!(s.execute("getvar", &json!({"name": "FILLETRAD"})).unwrap()["value"], 0.0);
    assert_eq!(s.execute("getvar", &json!({"name": "LTSCALE"})).unwrap()["value"], 1.0);
    assert_eq!(s.execute("getvar", &json!({"name": "PSLTSCALE"})).unwrap()["value"], 1);
    assert_eq!(s.execute("getvar", &json!({"name": "PDMODE"})).unwrap()["value"], 0);
    s.execute("setvar", &json!({"name": "FILLETRAD", "value": 2.5})).unwrap();
    assert_eq!(s.execute("getvar", &json!({"name": "FILLETRAD"})).unwrap()["value"], 2.5);
    assert!(s.execute("setvar", &json!({"name": "CELWEIGHT", "value": 999})).is_err());
}
