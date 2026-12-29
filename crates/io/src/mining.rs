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

use cadcraft_doc::{Common, Drawing, EntityKind, Layer, PolyfaceMesh, RawTag, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;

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
