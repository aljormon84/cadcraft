//! Extensible importers for mining and 3D engineering interchange formats:
//! - **Surpac ASCII** (`.str` strings, `.dtm` triangulated surfaces)
//! - **GEMS ASCII** (`.tri` wireframes, `.tin` surfaces)
//! - **Datamine ASCII / CSV** (strings and paired `pt` + `tr` wireframes)
//! - **LandXML 1.2** (`.xml` / `.landxml` TIN surfaces, CgPoints, breaklines)
//! - **Wavefront OBJ** (`.obj`) and **STL** (`.stl`, ASCII and binary)
//! - **Open Mining Format** (`.omf`, GMG OMF v1 binary with zlib arrays and JSON)
//!
//! Each parser returns both a structured, serializable document preserving domain attributes
//! for downstream extraction and a converter to native CADCraft entities (`PolyfaceMesh`,
//! `Polyline3d`, `Point`) with metadata attached via XDATA.

pub mod datamine;
pub mod gems;
pub mod landxml;
pub mod mesh_std;
pub mod omf;
pub mod surpac;

use std::collections::BTreeMap;

use cadcraft_doc::{Common, Drawing, EntityKind, Layer, PolyfaceMesh, RawTag, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;

/// Extracted triangulated mesh grouped by layer for export.
#[derive(Debug, Clone)]
pub(crate) struct ExtractedMesh {
    pub layer: String,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
}

/// Extracted 3D polyline grouped by layer for export.
#[derive(Debug, Clone)]
pub(crate) struct ExtractedPolyline {
    pub layer: String,
    pub points: Vec<Vec3>,
    pub closed: bool,
}

/// Extracted 3D point for export.
#[derive(Debug, Clone)]
pub(crate) struct ExtractedPoint {
    pub layer: String,
    pub position: Vec3,
}

/// Collect model-space meshes, 3D polylines, and points from a [`Drawing`] for export.
pub(crate) fn extract_geometry(d: &Drawing) -> (Vec<ExtractedMesh>, Vec<ExtractedPolyline>, Vec<ExtractedPoint>) {
    let mut meshes = Vec::new();
    let mut face3d_by_layer: BTreeMap<String, (Vec<Vec3>, Vec<[u32; 3]>)> = BTreeMap::new();
    let mut polylines = Vec::new();
    let mut points = Vec::new();

    for ent in d.model.iter() {
        let layer = ent.common.layer.clone();
        match &ent.kind {
            EntityKind::PolyfaceMesh(pm) => {
                let mut faces = Vec::with_capacity(pm.faces.len());
                for f in &pm.faces {
                    let v0 = f[0].unsigned_abs().checked_sub(1);
                    let v1 = f[1].unsigned_abs().checked_sub(1);
                    let v2 = f[2].unsigned_abs().checked_sub(1);
                    let v3 = if f[3] != 0 { f[3].unsigned_abs().checked_sub(1) } else { None };
                    if let (Some(a), Some(b), Some(c)) = (v0, v1, v2)
                        && (a as usize) < pm.vertices.len()
                        && (b as usize) < pm.vertices.len()
                        && (c as usize) < pm.vertices.len()
                    {
                        faces.push([a, b, c]);
                        if let Some(d_idx) = v3
                            && d_idx != c
                            && d_idx != a
                            && (d_idx as usize) < pm.vertices.len()
                        {
                            faces.push([a, c, d_idx]);
                        }
                    }
                }
                if !pm.vertices.is_empty() && !faces.is_empty() {
                    meshes.push(ExtractedMesh { layer, vertices: pm.vertices.clone(), faces });
                }
            }
            EntityKind::Face3d(f3) => {
                let entry = face3d_by_layer.entry(layer).or_default();
                let [a, b, c, d_pt] = f3.corners;
                if let Ok(base) = u32::try_from(entry.0.len()) {
                    entry.0.push(a);
                    entry.0.push(b);
                    entry.0.push(c);
                    entry.1.push([base, base + 1, base + 2]);
                    if (d_pt - c).len() > 1e-9 && (d_pt - a).len() > 1e-9 {
                        entry.0.push(d_pt);
                        entry.1.push([base, base + 2, base + 3]);
                    }
                }
            }
            EntityKind::Polyline3d(pl) if pl.points.len() >= 2 => {
                polylines.push(ExtractedPolyline { layer, points: pl.points.clone(), closed: pl.closed });
            }
            EntityKind::LwPolyline(lw) if lw.vertices.len() >= 2 => {
                let pts = lw.vertices.iter().map(|v| Vec3::new(v.p.x, v.p.y, lw.elevation)).collect();
                polylines.push(ExtractedPolyline { layer, points: pts, closed: lw.closed });
            }
            EntityKind::Line(l) => {
                polylines.push(ExtractedPolyline { layer, points: vec![l.a, l.b], closed: false });
            }
            EntityKind::Point(p) => {
                points.push(ExtractedPoint { layer, position: p.p });
            }
            _ => {}
        }
    }

    for (layer, (vertices, faces)) in face3d_by_layer {
        if !vertices.is_empty() && !faces.is_empty() {
            meshes.push(ExtractedMesh { layer, vertices, faces });
        }
    }

    (meshes, polylines, points)
}

/// Defensive limits shared across mining/mesh parsers to reject hostile inputs.
pub const MAX_MINING_VERTICES: usize = 10_000_000;
pub const MAX_MINING_FACES: usize = 20_000_000;
pub const MAX_MINING_RECORDS: usize = 10_000_000;

/// Sanitize an arbitrary string into a valid CAD layer name.
pub(crate) fn sanitize_layer(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.') { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { fallback.to_string() } else { trimmed.chars().take(48).collect() }
}

/// Ensure `layer_name` exists in `d.layers`.
pub(crate) fn ensure_layer(d: &mut Drawing, layer_name: &str) {
    if !d.layers.iter().any(|l| l.name.eq_ignore_ascii_case(layer_name)) {
        d.layers.push(Layer::new(layer_name));
    }
}

/// Encode a serializable summary as DXF XDATA chunks (<= 240 bytes each) under `app`.
pub(crate) fn xdata_from_json<T: Serialize>(app: &str, value: &T) -> Vec<RawTag> {
    let Ok(json_str) = serde_json::to_string(value) else {
        return Vec::new();
    };
    let mut tags = vec![RawTag { code: 1001, value: app.to_string() }];
    for chunk in json_str.as_bytes().chunks(240) {
        if let Ok(text) = std::str::from_utf8(chunk) {
            tags.push(RawTag { code: 1000, value: text.to_string() });
        }
    }
    tags
}

/// Add an indexed triangle mesh (`0`-based vertex indices) as a `PolyfaceMesh` entity.
pub(crate) fn add_polyface(d: &mut Drawing, layer: &str, vertices: Vec<Vec3>, faces_0: &[[u32; 3]], xdata: Vec<RawTag>) {
    if vertices.is_empty() || faces_0.is_empty() {
        return;
    }
    ensure_layer(d, layer);
    let faces: Vec<[i32; 4]> = faces_0
        .iter()
        .filter_map(|&[a, b, c]| {
            let ia = i32::try_from(a.checked_add(1)?).ok()?;
            let ib = i32::try_from(b.checked_add(1)?).ok()?;
            let ic = i32::try_from(c.checked_add(1)?).ok()?;
            Some([ia, ib, ic, 0])
        })
        .collect();
    if faces.is_empty() {
        return;
    }
    let pm = PolyfaceMesh { vertices, faces };
    let _ = d.add(&Space::Model, Common { layer: layer.to_string(), xdata, ..Common::default() }, EntityKind::PolyfaceMesh(pm));
}
