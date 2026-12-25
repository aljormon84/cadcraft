//! Exact 2D region booleans (UNION, SUBTRACT, INTERSECT) and analytical MASSPROP over
//! line+arc boundaries.

use cadcraft_doc::{EntityKind, Handle, HatchLoop, MAX_REGION_LOOPS, PolyfaceMesh, Region};
use cadcraft_geom::bool2d::{BoolError, BoolOp, boolean_regions};
use cadcraft_geom::csg3d::{BoolOp3d, CsgError, csg_boolean, mesh_mass_properties};
use serde_json::{Value, json};

use super::super::machines::{SelOutcome, SelectPhase, SelectRun};
use super::super::solid3d::{mesh_to_polyface, polyface_to_mesh};
use super::super::{CommandSpec, bad, targets};

use super::SelfCheck;
use crate::{EngineError, Input, Interactive, Prompt, Result, Session, Step};

/// The region commands: UNION, SUBTRACT and INTERSECT combine regions, MASSPROP measures them.
pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("union", "Union", run_union)
            .menu(&["Modify", "Solid Editing", "Union"])
            .alias(&["uni"])
            .params("{handles?} (regions)")
            .interactive(|_| Ok(Box::new(SelectRun::new("union", "UNION")))),
        CommandSpec::new("subtract", "Subtract", run_subtract)
            .menu(&["Modify", "Solid Editing", "Subtract"])
            .alias(&["su"])
            .params("{from: [handles], remove: [handles]} (regions)")
            .interactive(|_| Ok(Box::new(SubtractM::default()))),
        CommandSpec::new("intersect", "Intersect", run_intersect)
            .menu(&["Modify", "Solid Editing", "Intersect"])
            .alias(&["in"])
            .params("{handles?} (regions)")
            .interactive(|_| Ok(Box::new(SelectRun::new("intersect", "INTERSECT")))),
        CommandSpec::new("massprop", "Region/Mass Properties", run_massprop)
            .menu(&["Tools", "Inquiry", "Region/Mass Properties"])
            .params("{handles?} (regions) → properties of each, plus `selfCheck` (found/analyzed/skipped with reasons, caps, implausible values)")
            .noundo()
            .report_only()
            .interactive(|_| Ok(Box::new(SelectRun::new("massprop", "MASSPROP")))),
    ]
}

fn other(m: impl Into<String>) -> EngineError {
    EngineError::Other(m.into())
}

/// The regions among `hs` (others are left alone).
fn regions(s: &Session, hs: &[Handle]) -> Result<Vec<(Handle, Region)>> {
    let d = s.doc()?;
    Ok(hs
        .iter()
        .filter_map(|h| match &d.entity(*h)?.kind {
            EntityKind::Region(r) => Some((*h, r.clone())),
            _ => None,
        })
        .collect())
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Op {
    Union,
    Subtract,
    Intersect,
}

/// Exact 2D boolean combination of two line+arc regions.
fn combine(a: &Region, b: &Region, op: Op) -> Result<Region> {
    let bool_op = match op {
        Op::Union => BoolOp::Union,
        Op::Subtract => BoolOp::Subtract,
        Op::Intersect => BoolOp::Intersect,
    };
    let polys = boolean_regions(&a.polylines(), &b.polylines(), bool_op).map_err(|e| match e {
        BoolError::TooComplex => other("These regions are too complex to combine."),
        BoolError::NonFinite => other("Regions with non-finite coordinates can't be combined."),
    })?;
    if polys.len() > MAX_REGION_LOOPS {
        return Err(other("Too many loops."));
    }
    let loops: Vec<HatchLoop> = polys
        .into_iter()
        .filter(|p| p.vertices.len() >= 2)
        .map(|p| HatchLoop { vertices: p.vertices, outer: true, boundary_flags: None, sources: Vec::new() })
        .collect();
    let mut r = Region { loops };
    if !r.renest() {
        return Err(other("These regions are too complex to combine."));
    }
    Ok(r)
}

/// Replace the first region with `r` (or erase it when empty) and erase the others.
fn apply(s: &mut Session, keep: Handle, r: Region, erase: &[Handle]) -> Result<()> {
    let d = s.doc_mut()?;
    for h in erase.iter().filter(|h| **h != keep) {
        d.remove_entity(*h);
    }
    if r.loops.is_empty() {
        d.remove_entity(keep);
    } else {
        d.modify_entity(keep, |e| e.kind = EntityKind::Region(r))?;
    }
    Ok(())
}

/// The 3D polyface solids among `hs` (others are left alone).
fn solids3d(s: &Session, hs: &[Handle]) -> Result<Vec<(Handle, PolyfaceMesh)>> {
    let d = s.doc()?;
    Ok(hs
        .iter()
        .filter_map(|h| match &d.entity(*h)?.kind {
            EntityKind::PolyfaceMesh(pm) => Some((*h, pm.clone())),
            _ => None,
        })
        .collect())
}

fn csg_err(e: CsgError) -> EngineError {
    match e {
        CsgError::TooComplex => other("These 3D solids are too complex to combine."),
        CsgError::NonFinite => other("3D solids with non-finite coordinates can't be combined."),
    }
}

fn apply_solid3d(s: &mut Session, keep: Handle, pm: PolyfaceMesh, erase: &[Handle]) -> Result<()> {
    let d = s.doc_mut()?;
    for h in erase.iter().filter(|h| **h != keep) {
        d.remove_entity(*h);
    }
    if pm.faces.is_empty() {
        d.remove_entity(keep);
    } else {
        d.modify_entity(keep, |e| e.kind = EntityKind::PolyfaceMesh(pm))?;
    }
    Ok(())
}

fn fold_solids3d(s: &mut Session, ss: &[(Handle, PolyfaceMesh)], op: Op) -> Result<Value> {
    let Some(((h0, first), rest)) = ss.split_first() else { return Err(other("Select at least one region or 3D solid.")) };
    let bop = match op {
        Op::Union => BoolOp3d::Union,
        Op::Subtract => BoolOp3d::Subtract,
        Op::Intersect => BoolOp3d::Intersect,
    };
    let mut acc = polyface_to_mesh(first);
    for (_, pm) in rest {
        acc = csg_boolean(&acc, &polyface_to_mesh(pm), bop).map_err(csg_err)?;
    }
    let pm = mesh_to_polyface(&acc);
    let empty = pm.faces.is_empty();
    let all: Vec<Handle> = ss.iter().map(|(h, _)| *h).collect();
    apply_solid3d(s, *h0, pm, &all)?;
    Ok(json!({
        "handle": if empty { Value::Null } else { json!(h0.hex()) },
        "message": if empty { "The result is empty: the solids were erased." } else { "" }
    }))
}

fn fold(s: &mut Session, hs: &[Handle], op: Op) -> Result<Value> {
    let rs = regions(s, hs)?;
    if rs.is_empty() {
        let ss = solids3d(s, hs)?;
        if !ss.is_empty() {
            return fold_solids3d(s, &ss, op);
        }
        return Err(other("Select at least one region."));
    }
    let Some(((h0, first), rest)) = rs.split_first() else { return Err(other("Select at least one region.")) };
    let mut acc = first.clone();
    for (_, r) in rest {
        acc = combine(&acc, r, op)?;
    }
    let all: Vec<Handle> = rs.iter().map(|(h, _)| *h).collect();
    let empty = acc.loops.is_empty();
    apply(s, *h0, acc, &all)?;
    Ok(
        json!({ "handle": if empty { Value::Null } else { json!(h0.hex()) }, "message": if empty { "The result is empty: the regions were erased." } else { "" } }),
    )
}

fn run_union(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    fold(s, &hs, Op::Union)
}

fn run_intersect(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    fold(s, &hs, Op::Intersect)
}

fn handles(p: &Value, key: &str) -> Result<Vec<Handle>> {
    let a = p.get(key).and_then(Value::as_array).ok_or_else(|| bad("subtract", format!("`{key}` (array of handles) is required")))?;
    a.iter()
        .map(|v| super::super::curves::handle_value(v).ok_or_else(|| bad("subtract", format!("`{key}`: {v} is not a handle"))))
        .collect::<Result<Vec<_>>>()
        .map(super::super::distinct)
}

fn subtract_solids3d(s: &mut Session, a: &[(Handle, PolyfaceMesh)], b: &[(Handle, PolyfaceMesh)]) -> Result<Value> {
    let Some(((h0, first), rest)) = a.split_first() else { return Err(other("Select regions or 3D solids to subtract from.")) };
    let mut acc = polyface_to_mesh(first);
    for (_, pm) in rest {
        acc = csg_boolean(&acc, &polyface_to_mesh(pm), BoolOp3d::Union).map_err(csg_err)?;
    }
    for (h, pm) in b {
        if a.iter().any(|(x, _)| x == h) {
            return Err(other("A 3D solid can't be subtracted from itself."));
        }
        acc = csg_boolean(&acc, &polyface_to_mesh(pm), BoolOp3d::Subtract).map_err(csg_err)?;
    }
    let pm = mesh_to_polyface(&acc);
    let empty = pm.faces.is_empty();
    let all: Vec<Handle> = a.iter().chain(b).map(|(h, _)| *h).collect();
    apply_solid3d(s, *h0, pm, &all)?;
    Ok(json!({
        "handle": if empty { Value::Null } else { json!(h0.hex()) },
        "message": if empty { "The result is empty: the solids were erased." } else { "" }
    }))
}

fn subtract(s: &mut Session, from: &[Handle], remove: &[Handle]) -> Result<Value> {
    let (a, b) = (regions(s, from)?, regions(s, remove)?);
    if a.is_empty() {
        let (sa, sb) = (solids3d(s, from)?, solids3d(s, remove)?);
        if !sa.is_empty() {
            return subtract_solids3d(s, &sa, &sb);
        }
        return Err(other("Select regions to subtract from."));
    }
    let Some(((h0, first), rest)) = a.split_first() else { return Err(other("Select regions to subtract from.")) };
    let mut acc = first.clone();
    for (_, r) in rest {
        acc = combine(&acc, r, Op::Union)?;
    }
    for (h, r) in &b {
        if a.iter().any(|(x, _)| x == h) {
            return Err(other("A region can't be subtracted from itself."));
        }
        acc = combine(&acc, r, Op::Subtract)?;
    }
    let all: Vec<Handle> = a.iter().chain(&b).map(|(h, _)| *h).collect();
    let empty = acc.loops.is_empty();
    apply(s, *h0, acc, &all)?;
    Ok(
        json!({ "handle": if empty { Value::Null } else { json!(h0.hex()) }, "message": if empty { "The result is empty: the regions were erased." } else { "" } }),
    )
}

fn run_subtract(s: &mut Session, p: &Value) -> Result<Value> {
    let (from, remove) = (handles(p, "from")?, handles(p, "remove")?);
    subtract(s, &from, &remove)
}

#[derive(Default)]
struct SubtractM {
    sel: SelectPhase,
    from: Option<Vec<Handle>>,
}

impl Interactive for SubtractM {
    fn name(&self) -> &'static str {
        "SUBTRACT"
    }
    /// Tell the user what to select first: the regions to subtract from.
    fn begin(&mut self, s: &mut Session) -> Result<Step> {
        s.echo("Select regions to subtract from ..");
        Ok(Step::Continue)
    }
    /// Prompt for the current selection phase (regions to subtract from, then regions to remove).
    fn prompt(&self, _s: &Session) -> Prompt {
        self.sel.prompt()
    }
    /// The first selection is the regions to subtract from; the second is subtracted from them.
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        match self.sel.feed(s, &i)? {
            SelOutcome::More => Ok(Step::Continue),
            SelOutcome::Empty => Ok(Step::Done),
            SelOutcome::Done(hs) => match self.from.take() {
                None => {
                    self.from = Some(hs);
                    self.sel = SelectPhase::default();
                    s.set_selection(Vec::new());
                    s.echo("Select regions to subtract ..");
                    Ok(Step::Continue)
                }
                Some(from) => {
                    let r = subtract(s, &from, &hs)?;
                    if let Some(m) = r.get("message").and_then(Value::as_str).filter(|m| !m.is_empty()) {
                        s.echo(m.to_string());
                    }
                    s.set_selection(Vec::new());
                    Ok(Step::Done)
                }
            },
        }
    }
}

/// MASSPROP: area, perimeter, bounding box, centroid, moments of inertia and principal directions
/// for each selected region, plus a self-check of what was measured, skipped and found
/// implausible.
fn run_massprop(s: &mut Session, p: &Value) -> Result<Value> {
    let hs = targets(s, p)?;
    let rs = regions(s, &hs)?;
    let ss = solids3d(s, &hs)?;
    if rs.is_empty() && ss.is_empty() {
        return Err(other("Select one or more regions."));
    }
    let mut check = SelfCheck::new();
    let d = s.doc()?;
    let extents = d.extents(&s.space());
    // No visible extents means no bound to compare an area against (`implausible` skips an
    // infinite bound).
    let extents_area = if extents.is_empty() { f64::INFINITY } else { extents.width() * extents.height() };
    for h in &hs {
        check.found(1);
        match d.entity(*h).map(|e| &e.kind) {
            Some(EntityKind::Region(_) | EntityKind::PolyfaceMesh(_)) => check.analyzed(1),
            Some(kind) => check.skip(kind.type_name(), "not a region", 1),
            None => check.skip("Missing", "no such object", 1),
        }
    }
    let f = |v: f64| super::fmt_d(s, v);
    // Moments of inertia are not lengths: a plain number in feet-and-inches units, as a volume is.
    let moment = |v: f64| super::fmt_volume(s, v);
    let mut out = Vec::new();
    let mut out_solids = Vec::new();
    let mut lines = Vec::new();
    for (h, r) in &rs {
        let m = r.props();
        let c = m.centroid;
        let diagonal = if m.bounds.is_empty() { 0.0 } else { m.bounds.min.dist(m.bounds.max) };
        check.implausible(*h, "Region", "perimeter", m.perimeter, diagonal * 10.0, "perimeter is more than 10 x the bounding-box diagonal");
        check.implausible(*h, "Region", "area", m.area, extents_area, "area is larger than the drawing extents");
        // Moments about the centroid, and the principal moments and directions.
        let [ixc, iyc, ixyc] = m.centroid_moments;
        let mid = (ixc + iyc) / 2.0;
        let rad = (((ixc - iyc) / 2.0).powi(2) + ixyc * ixyc).sqrt();
        let (i1, i2) = (mid - rad, mid + rad);
        let ang = 0.5 * (-2.0 * ixyc).atan2(ixc - iyc);
        let gyr = |i: f64| if m.area > 0.0 { (i / m.area).abs().sqrt() } else { 0.0 };
        out.push(json!({
            "handle": h.hex(), "area": m.area, "perimeter": m.perimeter,
            "boundingBox": [[m.bounds.min.x, m.bounds.min.y], [m.bounds.max.x, m.bounds.max.y]],
            "centroid": [c.x, c.y], "momentsOfInertia": [m.ixx, m.iyy], "productOfInertia": m.ixy,
            "radiiOfGyration": [gyr(m.ixx), gyr(m.iyy)], "principalMoments": [i1, i2],
            "principalDirections": [[ang.cos(), ang.sin()], [-ang.sin(), ang.cos()]],
        }));
        lines.push(format!(
            "----------------   REGIONS   ----------------\nArea:                    {}\nPerimeter:               {}\nBounding box:         X: {}  --  {}\n                      Y: {}  --  {}\nCentroid:             X: {}\n                      Y: {}\nMoments of inertia:   X: {}\n                      Y: {}\nProduct of inertia:  XY: {}\nRadii of gyration:    X: {}\n                      Y: {}\nPrincipal moments and X-Y directions about centroid:\n                      I: {} along [{:.4} {:.4}]\n                      J: {} along [{:.4} {:.4}]",
            super::fmt_area(s, m.area),
            f(m.perimeter),
            f(m.bounds.min.x),
            f(m.bounds.max.x),
            f(m.bounds.min.y),
            f(m.bounds.max.y),
            f(c.x),
            f(c.y),
            moment(m.ixx),
            moment(m.iyy),
            moment(m.ixy),
            f(gyr(m.ixx)),
            f(gyr(m.iyy)),
            moment(i1),
            ang.cos(),
            ang.sin(),
            moment(i2),
            -ang.sin(),
            ang.cos(),
        ));
    }
    for (h, pm) in &ss {
        let mp = mesh_mass_properties(&polyface_to_mesh(pm));
        out_solids.push(json!({
            "handle": h.hex(),
            "volume": mp.volume,
            "surfaceArea": mp.surface_area,
            "boundingBox": [[mp.min.x, mp.min.y, mp.min.z], [mp.max.x, mp.max.y, mp.max.z]],
            "centroid": [mp.centroid.x, mp.centroid.y, mp.centroid.z],
            "momentsOfInertia": mp.inertia,
        }));
        lines.push(format!(
            "----------------   SOLIDS   ----------------\nVolume:                  {}\nSurface area:            {}\nBounding box:         X: {}  --  {}\n                      Y: {}  --  {}\n                      Z: {}  --  {}\nCentroid:             X: {}\n                      Y: {}\n                      Z: {}\nMoments of inertia:   X: {}\n                      Y: {}\n                      Z: {}",
            moment(mp.volume),
            super::fmt_area(s, mp.surface_area),
            f(mp.min.x),
            f(mp.max.x),
            f(mp.min.y),
            f(mp.max.y),
            f(mp.min.z),
            f(mp.max.z),
            f(mp.centroid.x),
            f(mp.centroid.y),
            f(mp.centroid.z),
            moment(mp.inertia[0]),
            moment(mp.inertia[1]),
            moment(mp.inertia[2]),
        ));
    }
    Ok(json!({ "regions": out, "solids": out_solids, "selfCheck": check.to_json(), "message": lines.join("\n") }))
}
