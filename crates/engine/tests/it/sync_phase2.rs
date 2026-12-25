//! Integration tests for Phase 2 synced features:
//! CLass selection, OBJECTISOLATIONMODE persistence, freehand lasso, MLeader multifunctional
//! grips & Next cycling, layout reorder/copy-before, associative ARRAYPATH, array grips, and
//! ARRAYEDIT item deletion.

use cadcraft_engine::doc::{ArrayKind, EntityKind, Handle};
use cadcraft_engine::geom::Vec2;
use cadcraft_engine::{Input, Session};
use serde_json::json;

#[test]
fn select_class_filters_by_entity_type() {
    let mut s = Session::new();
    let l = Handle::parse_hex(s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap()["handles"][0].as_str().unwrap()).unwrap();
    let c = Handle::parse_hex(s.execute("circle", &json!({ "center": [5, 5], "radius": 2 })).unwrap()["handle"].as_str().unwrap()).unwrap();
    s.cmdline("select").unwrap();
    s.cmdline("cl").unwrap();
    let cur = s.current_prompt().unwrap().display();
    assert!(cur.contains("Enter class name"), "{cur}");
    s.cmdline("CIRCLE").unwrap();
    s.cmdline("").unwrap();
    assert_eq!(s.selection(), vec![c]);
    assert!(!s.selection().contains(&l));
}

#[test]
fn objectisolationmode_dxf_roundtrip_and_toggle() {
    let mut s = Session::new();
    let h1 = s.execute("line", &json!({ "points": [[0, 0], [10, 0]] })).unwrap()["handles"][0].as_str().unwrap().to_string();
    let h2 = s.execute("line", &json!({ "points": [[0, 5], [10, 5]] })).unwrap()["handles"][0].as_str().unwrap().to_string();
    s.execute("isolateobjects", &json!({ "handles": [h1] })).unwrap();
    assert_eq!(s.doc().unwrap().hidden_objects.len(), 1);

    // DXF roundtrip preserves hidden_objects via CADCRAFT_ISOLATION XRECORD.
    let dxf = cadcraft_io::write_dxf(s.doc().unwrap());
    let reopened = cadcraft_io::read_dxf(dxf.as_bytes()).unwrap();
    assert_eq!(reopened.hidden_objects.len(), 1);
    assert!(reopened.is_hidden_object(Handle::parse_hex(&h2).unwrap()));

    // Toggle unisolates when hidden objects exist.
    s.execute("isolateobjects.toggle", &json!({})).unwrap();
    assert!(s.doc().unwrap().hidden_objects.is_empty());
}

#[test]
fn lasso_selection_selects_enclosed_and_crossed_entities() {
    let mut s = Session::new();
    let inside = Handle::parse_hex(s.execute("line", &json!({ "points": [[2, 2], [4, 2]] })).unwrap()["handles"][0].as_str().unwrap()).unwrap();
    let outside = Handle::parse_hex(s.execute("line", &json!({ "points": [[20, 20], [25, 20]] })).unwrap()["handles"][0].as_str().unwrap()).unwrap();

    assert!(s.begin_lasso(Vec2::new(0.0, 0.0)));
    s.push_lasso(Vec2::new(6.0, 0.0));
    s.push_lasso(Vec2::new(6.0, 6.0));
    s.push_lasso(Vec2::new(0.0, 6.0));
    s.idle_lasso(false).unwrap();
    assert!(s.selection().contains(&inside));
    assert!(!s.selection().contains(&outside));
}

#[test]
fn mleader_grip_actions_and_next_option_cycling() {
    let mut s = Session::new();
    let r = s.execute("mleader", &json!({ "points": [[0, 0], [10, 5]], "text": "Note" })).unwrap();
    let h = Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    let grips = s.grips_of(h).unwrap();
    assert!(!grips.is_empty());
    // Add a second leader via multifunctional grip option on the landing grip.
    let landing_idx = grips.len() - 1;
    s.execute("grip.option", &json!({ "handle": h.hex(), "index": landing_idx, "option": "addLeader", "to": [0, 10] })).unwrap();
    let leaders_after_add = match &s.doc().unwrap().entity(h).unwrap().kind {
        EntityKind::MLeader(m) => m.leaders.len(),
        _ => 0,
    };
    assert_eq!(leaders_after_add, 2);

    // Next cycles through multifunctional options during interactive grip editing.
    s.set_selection(vec![h]);
    s.start_grip_edit(&[(h, 0)]).unwrap();
    let before_prompt = s.prompt_text();
    s.input(Input::Keyword("Next".into())).unwrap();
    let after_prompt = s.prompt_text();
    assert_ne!(before_prompt, after_prompt);
    s.cancel();
}

#[test]
fn layout_reorder_and_copy_before() {
    let mut s = Session::new();
    s.execute("layout.new", &json!({ "name": "A" })).unwrap();
    s.execute("layout.new", &json!({ "name": "B" })).unwrap();
    s.execute("layout.reorder", &json!({ "name": "B", "before": "A" })).unwrap();
    let order = |s: &Session| {
        let mut ls: Vec<_> = s.doc().unwrap().layouts.iter().collect();
        ls.sort_by_key(|l| l.tab_order);
        ls.into_iter().map(|l| l.name.clone()).collect::<Vec<_>>()
    };
    let names = order(&s);
    let pos_b = names.iter().position(|n| n == "B").unwrap();
    let pos_a = names.iter().position(|n| n == "A").unwrap();
    assert!(pos_b < pos_a, "{names:?}");

    s.execute("layout.copy", &json!({ "from": "A", "to": "A_copy", "before": "B" })).unwrap();
    let names2 = order(&s);
    let pos_copy = names2.iter().position(|n| n == "A_copy").unwrap();
    let pos_b2 = names2.iter().position(|n| n == "B").unwrap();
    assert!(pos_copy < pos_b2, "{names2:?}");
}

#[test]
fn associative_arraypath_grips_and_item_deletion() {
    let mut s = Session::new();
    let path = s.execute("line", &json!({ "points": [[0, 0], [20, 0]] })).unwrap()["handles"][0].as_str().unwrap().to_string();
    let c = s.execute("circle", &json!({ "center": [0, 0], "radius": 1 })).unwrap()["handle"].as_str().unwrap().to_string();
    let r = s
        .execute("arraypath", &json!({ "handles": [c], "path": path, "count": 5, "associative": true }))
        .unwrap();
    assert_eq!(r["associative"], true);
    let arr = Handle::parse_hex(r["handle"].as_str().unwrap()).unwrap();
    let grips = s.grips_of(arr).unwrap();
    assert_eq!(grips.len(), 3);

    // Stretch grip 1 (item spacing) from 5.0 to 4.0.
    s.execute("grip.stretch", &json!({ "handle": arr.hex(), "index": 1, "to": [4, 0] })).unwrap();
    let p = s.doc().unwrap().array_params(s.doc().unwrap().entity(arr).unwrap()).unwrap();
    let ArrayKind::Path(pa) = &p.kind else { panic!("expected path array") };
    assert!((pa.spacing - 4.0).abs() < 1e-6, "spacing={}", pa.spacing);

    // Delete item [1, 0, 0], verify it is erased, then restore with reset.
    s.execute("arrayedit", &json!({ "handle": arr.hex(), "erase": [1, 0, 0] })).unwrap();
    let p2 = s.doc().unwrap().array_params(s.doc().unwrap().entity(arr).unwrap()).unwrap();
    assert_eq!(p2.erased, vec![(1, 0, 0)]);
    let blk_name = match &s.doc().unwrap().entity(arr).unwrap().kind {
        EntityKind::Insert(ins) => ins.block.clone(),
        _ => panic!("not insert"),
    };
    assert_eq!(s.doc().unwrap().block(&blk_name).unwrap().entities.len(), 4);

    s.execute("arrayedit", &json!({ "handle": arr.hex(), "reset": true })).unwrap();
    let p3 = s.doc().unwrap().array_params(s.doc().unwrap().entity(arr).unwrap()).unwrap();
    assert!(p3.erased.is_empty());

    // Rect array grip stretch (col count via grip 3).
    let c2 = s.execute("circle", &json!({ "center": [0, 50], "radius": 1 })).unwrap()["handle"].as_str().unwrap().to_string();
    let ar = Handle::parse_hex(
        s.execute("arrayrect", &json!({ "handles": [c2], "rows": 2, "cols": 3, "rowSpacing": 5, "colSpacing": 5 })).unwrap()["handle"]
            .as_str()
            .unwrap(),
    )
    .unwrap();
    let rg = s.grips_of(ar).unwrap();
    assert_eq!(rg.len(), 6);
    s.execute("grip.stretch", &json!({ "handle": ar.hex(), "index": 3, "to": [20, 50] })).unwrap();
    let rp = s.doc().unwrap().array_params(s.doc().unwrap().entity(ar).unwrap()).unwrap();
    let ArrayKind::Rect(rk) = &rp.kind else { panic!("expected rect array") };
    assert_eq!(rk.cols, 5);
}
