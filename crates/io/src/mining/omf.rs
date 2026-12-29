//! Open Mining Format (`.omf`, GMG OMF v1) reader.
//!
//! Supports both:
//! - Standard OMF v1 binary containers:
//!   - 4-byte magic: `[0x84, 0x83, 0x82, 0x81]`
//!   - 32-byte ASCII version string (e.g. `OMF-v0.9.0`)
//!   - 16-byte project UUID
//!   - 8-byte little-endian `u64` `json_start` offset
//!   - Zlib-compressed typed binary arrays (`<f8`, `<f4`, `<i4`, `<i8`, `<u4`) before `json_start`
//!   - UTF-8 JSON object table at `json_start..`
//! - Plain uncompressed JSON OMF documents (`{ ... }`).

use cadcraft_doc::{Common, Drawing, EntityKind, Point, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;
use serde_json::Value;

use super::{MAX_MINING_FACES, MAX_MINING_VERTICES, add_polyface, ensure_layer, sanitize_layer, xdata_from_json};

/// GMG OMF v1 binary file signature.
pub const OMF_MAGIC: [u8; 4] = [0x84, 0x83, 0x82, 0x81];
/// Maximum decompressed byte length allowed for a single OMF binary array (64 MiB).
pub const MAX_OMF_ARRAY_BYTES: usize = 64 * 1024 * 1024;
const OMF_HEADER_LEN: usize = 4 + 32 + 16 + 8;

/// Extracted OMF geometric element ready for CAD conversion or domain inspection.
#[derive(Debug, Clone, Serialize)]
pub enum OmfElement {
    PointSet { name: String, description: String, points: Vec<Vec3>, data_names: Vec<String> },
    LineSet { name: String, description: String, segments: Vec<(Vec3, Vec3)>, data_names: Vec<String> },
    Surface { name: String, description: String, vertices: Vec<Vec3>, faces: Vec<[u32; 3]>, data_names: Vec<String> },
}

/// Parsed OMF document preserving project metadata and all extracted elements.
#[derive(Debug, Clone, Serialize)]
pub struct OmfDocument {
    pub version: String,
    pub project_name: String,
    pub description: String,
    pub origin: Vec3,
    pub elements: Vec<OmfElement>,
}

#[derive(Debug, Serialize)]
struct OmfXdata<'a> {
    format: &'static str,
    version: &'a str,
    project: &'a str,
    element: &'a str,
    #[serde(skip_serializing_if = "str::is_empty")]
    description: &'a str,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    data_names: &'a Vec<String>,
}

/// Returns `true` if `bytes` starts with the GMG OMF v1 binary magic header.
pub fn is_omf(bytes: &[u8]) -> bool {
    bytes.len() >= OMF_HEADER_LEN && bytes[..4] == OMF_MAGIC
}

fn read_vec3_json(v: Option<&Value>) -> Vec3 {
    let Some(arr) = v.and_then(Value::as_array) else {
        return Vec3::ZERO;
    };
    let x = arr.first().and_then(Value::as_f64).unwrap_or(0.0);
    let y = arr.get(1).and_then(Value::as_f64).unwrap_or(0.0);
    let z = arr.get(2).and_then(Value::as_f64).unwrap_or(0.0);
    if x.is_finite() && y.is_finite() && z.is_finite() { Vec3::new(x, y, z) } else { Vec3::ZERO }
}

fn resolve_obj<'a>(table: &'a serde_json::Map<String, Value>, val: &'a Value) -> Option<&'a serde_json::Map<String, Value>> {
    if let Some(obj) = val.as_object() {
        return Some(obj);
    }
    let uid = val.as_str()?;
    table.get(uid)?.as_object()
}

fn decompress_array(bytes: &[u8], desc: &serde_json::Map<String, Value>) -> Result<(Vec<u8>, String), String> {
    let start = desc.get("start").and_then(Value::as_u64).ok_or_else(|| "OMF array missing start offset".to_string())?;
    let length = desc.get("length").and_then(Value::as_u64).ok_or_else(|| "OMF array missing length".to_string())?;
    let start = usize::try_from(start).map_err(|_| "OMF array start overflow".to_string())?;
    let length = usize::try_from(length).map_err(|_| "OMF array length overflow".to_string())?;
    let end = start.checked_add(length).ok_or_else(|| "OMF array bounds overflow".to_string())?;
    let slice = bytes.get(start..end).ok_or_else(|| "OMF array slice out of bounds".to_string())?;
    let dtype = desc.get("dtype").and_then(Value::as_str).unwrap_or("<f8").to_string();
    let raw = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(slice, MAX_OMF_ARRAY_BYTES)
        .map_err(|e| format!("OMF zlib decompression failed: {e:?}"))?;
    Ok((raw, dtype))
}

fn decode_vec3_array(bytes: &[u8], table: &serde_json::Map<String, Value>, ref_val: &Value, origin: Vec3) -> Result<Vec<Vec3>, String> {
    let obj = resolve_obj(table, ref_val).ok_or_else(|| "OMF Vector3Array reference not found".to_string())?;
    let array_val = obj.get("array").unwrap_or(ref_val);
    if let Some(json_arr) = array_val.as_array() {
        let mut out = Vec::with_capacity(json_arr.len());
        for item in json_arr {
            if out.len() >= MAX_MINING_VERTICES {
                return Err(format!("OMF vertex array exceeds limit ({MAX_MINING_VERTICES})"));
            }
            out.push(read_vec3_json(Some(item)) + origin);
        }
        return Ok(out);
    }
    let desc = array_val.as_object().ok_or_else(|| "OMF Vector3Array missing descriptor".to_string())?;
    let (raw, dtype) = decompress_array(bytes, desc)?;
    let mut out = Vec::new();
    match dtype.as_str() {
        "<f8" | "f8" | "float64" => {
            for chunk in raw.as_chunks::<24>().0 {
                if out.len() >= MAX_MINING_VERTICES {
                    return Err(format!("OMF vertex array exceeds limit ({MAX_MINING_VERTICES})"));
                }
                let x = f64::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3], chunk[4], chunk[5], chunk[6], chunk[7]]);
                let y = f64::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11], chunk[12], chunk[13], chunk[14], chunk[15]]);
                let z = f64::from_le_bytes([chunk[16], chunk[17], chunk[18], chunk[19], chunk[20], chunk[21], chunk[22], chunk[23]]);
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    out.push(Vec3::new(x, y, z) + origin);
                }
            }
        }
        "<f4" | "f4" | "float32" => {
            for chunk in raw.as_chunks::<12>().0 {
                if out.len() >= MAX_MINING_VERTICES {
                    return Err(format!("OMF vertex array exceeds limit ({MAX_MINING_VERTICES})"));
                }
                let x = f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]) as f64;
                let y = f32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]) as f64;
                let z = f32::from_le_bytes([chunk[8], chunk[9], chunk[10], chunk[11]]) as f64;
                if x.is_finite() && y.is_finite() && z.is_finite() {
                    out.push(Vec3::new(x, y, z) + origin);
                }
            }
        }
        other => return Err(format!("unsupported OMF vertex dtype `{other}`")),
    }
    Ok(out)
}

fn decode_u32_tuples(bytes: &[u8], table: &serde_json::Map<String, Value>, ref_val: &Value, arity: usize) -> Result<Vec<Vec<u32>>, String> {
    let obj = resolve_obj(table, ref_val).ok_or_else(|| "OMF index array reference not found".to_string())?;
    let array_val = obj.get("array").unwrap_or(ref_val);
    if let Some(json_arr) = array_val.as_array() {
        let mut out = Vec::with_capacity(json_arr.len());
        for item in json_arr {
            if let Some(row) = item.as_array()
                && row.len() >= arity
            {
                let vals: Option<Vec<u32>> = row.iter().take(arity).map(|v| v.as_u64().and_then(|n| u32::try_from(n).ok())).collect();
                if let Some(v) = vals {
                    out.push(v);
                }
            }
        }
        return Ok(out);
    }
    let desc = array_val.as_object().ok_or_else(|| "OMF index array missing descriptor".to_string())?;
    let (raw, dtype) = decompress_array(bytes, desc)?;
    let elem_size = match dtype.as_str() {
        "<i4" | "<u4" | "i4" | "u4" | "int32" | "uint32" => 4usize,
        "<i8" | "<u8" | "i8" | "u8" | "int64" | "uint64" => 8usize,
        other => return Err(format!("unsupported OMF index dtype `{other}`")),
    };
    let stride = elem_size * arity;
    let mut out = Vec::new();
    for chunk in raw.chunks_exact(stride) {
        if out.len() >= MAX_MINING_FACES {
            return Err(format!("OMF index array exceeds limit ({MAX_MINING_FACES})"));
        }
        let mut row = Vec::with_capacity(arity);
        let mut valid = true;
        for k in 0..arity {
            let off = k * elem_size;
            let idx = if elem_size == 4 {
                i32::from_le_bytes([chunk[off], chunk[off + 1], chunk[off + 2], chunk[off + 3]]) as i64
            } else {
                i64::from_le_bytes([
                    chunk[off],
                    chunk[off + 1],
                    chunk[off + 2],
                    chunk[off + 3],
                    chunk[off + 4],
                    chunk[off + 5],
                    chunk[off + 6],
                    chunk[off + 7],
                ])
            };
            if let Ok(u) = u32::try_from(idx) {
                row.push(u);
            } else {
                valid = false;
                break;
            }
        }
        if valid {
            out.push(row);
        }
    }
    Ok(out)
}

fn collect_data_names(table: &serde_json::Map<String, Value>, elem: &serde_json::Map<String, Value>) -> Vec<String> {
    let Some(data_arr) = elem.get("data").and_then(Value::as_array) else {
        return Vec::new();
    };
    data_arr
        .iter()
        .filter_map(|v| resolve_obj(table, v))
        .filter_map(|obj| obj.get("name").and_then(Value::as_str).map(str::to_string))
        .collect()
}

fn parse_omf_element(
    bytes: &[u8],
    table: &serde_json::Map<String, Value>,
    elem: &serde_json::Map<String, Value>,
    project_origin: Vec3,
) -> Result<Option<OmfElement>, String> {
    let class = elem.get("__class__").and_then(Value::as_str).unwrap_or("");
    let name = elem.get("name").and_then(Value::as_str).unwrap_or("OMF_ELEMENT").to_string();
    let description = elem.get("description").and_then(Value::as_str).unwrap_or("").to_string();
    let data_names = collect_data_names(table, elem);
    let Some(geom_val) = elem.get("geometry") else {
        return Ok(None);
    };
    let Some(geom) = resolve_obj(table, geom_val) else {
        return Ok(None);
    };
    let origin = project_origin + read_vec3_json(geom.get("origin"));

    match class {
        "PointSetElement" => {
            let Some(vref) = geom.get("vertices") else {
                return Ok(None);
            };
            let points = decode_vec3_array(bytes, table, vref, origin)?;
            Ok(Some(OmfElement::PointSet { name, description, points, data_names }))
        }
        "LineSetElement" => {
            let (Some(vref), Some(sref)) = (geom.get("vertices"), geom.get("segments")) else {
                return Ok(None);
            };
            let verts = decode_vec3_array(bytes, table, vref, origin)?;
            let seg_idxs = decode_u32_tuples(bytes, table, sref, 2)?;
            let segments: Vec<(Vec3, Vec3)> = seg_idxs
                .into_iter()
                .filter_map(|s| Some((*verts.get(s[0] as usize)?, *verts.get(s[1] as usize)?)))
                .collect();
            Ok(Some(OmfElement::LineSet { name, description, segments, data_names }))
        }
        "SurfaceElement" => {
            let (Some(vref), Some(tref)) = (geom.get("vertices"), geom.get("triangles")) else {
                return Ok(None);
            };
            let vertices = decode_vec3_array(bytes, table, vref, origin)?;
            let tri_idxs = decode_u32_tuples(bytes, table, tref, 3)?;
            let faces: Vec<[u32; 3]> = tri_idxs
                .into_iter()
                .filter(|t| (t[0] as usize) < vertices.len() && (t[1] as usize) < vertices.len() && (t[2] as usize) < vertices.len())
                .filter(|t| t[0] != t[1] && t[1] != t[2] && t[0] != t[2])
                .map(|t| [t[0], t[1], t[2]])
                .collect();
            Ok(Some(OmfElement::Surface { name, description, vertices, faces, data_names }))
        }
        _ => Ok(None),
    }
}

/// Parse an OMF v1 binary or JSON document.
pub fn parse_omf(bytes: &[u8]) -> Result<OmfDocument, String> {
    let (version, json_slice) = if is_omf(bytes) {
        let ver = String::from_utf8_lossy(&bytes[4..36]).trim_matches('\0').trim().to_string();
        let json_start = u64::from_le_bytes([
            bytes[52], bytes[53], bytes[54], bytes[55], bytes[56], bytes[57], bytes[58], bytes[59],
        ]);
        let start = usize::try_from(json_start).map_err(|_| "OMF json_start overflow".to_string())?;
        let slice = bytes.get(start..).ok_or_else(|| "OMF json_start out of bounds".to_string())?;
        (ver, slice)
    } else {
        ("OMF-JSON".to_string(), bytes)
    };

    let root: Value = serde_json::from_slice(json_slice).map_err(|e| format!("invalid OMF JSON payload: {e}"))?;
    let table = root.as_object().ok_or_else(|| "OMF JSON root must be an object".to_string())?;

    let project = table
        .values()
        .find_map(|v| v.as_object().filter(|o| o.get("__class__").and_then(Value::as_str) == Some("Project")))
        .or_else(|| (table.get("__class__").and_then(Value::as_str) == Some("Project")).then_some(table));

    let project_name = project.and_then(|p| p.get("name")).and_then(Value::as_str).unwrap_or("OMF_PROJECT").to_string();
    let description = project.and_then(|p| p.get("description")).and_then(Value::as_str).unwrap_or("").to_string();
    let origin = read_vec3_json(project.and_then(|p| p.get("origin")));

    let mut elements = Vec::new();
    if let Some(proj_elems) = project.and_then(|p| p.get("elements")).and_then(Value::as_array) {
        for elem_ref in proj_elems {
            if let Some(elem_obj) = resolve_obj(table, elem_ref)
                && let Some(parsed) = parse_omf_element(bytes, table, elem_obj, origin)?
            {
                elements.push(parsed);
            }
        }
    } else {
        for val in table.values() {
            if let Some(elem_obj) = val.as_object()
                && let Some(parsed) = parse_omf_element(bytes, table, elem_obj, origin)?
            {
                elements.push(parsed);
            }
        }
    }

    Ok(OmfDocument { version, project_name, description, origin, elements })
}

/// Convert a parsed [`OmfDocument`] into a native CADCraft [`Drawing`].
pub fn omf_to_drawing(doc: &OmfDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    for elem in &doc.elements {
        match elem {
            OmfElement::PointSet { name, description, points, data_names } => {
                let layer = sanitize_layer(name, "OMF_POINTS");
                ensure_layer(&mut d, &layer);
                let xdata = xdata_from_json(
                    "CADCRAFT_OMF",
                    &OmfXdata {
                        format: "omf_pointset",
                        version: &doc.version,
                        project: &doc.project_name,
                        element: name,
                        description,
                        data_names,
                    },
                );
                for (i, &p) in points.iter().enumerate() {
                    let xd = if i == 0 { xdata.clone() } else { Vec::new() };
                    let _ = d.add(&Space::Model, Common { layer: layer.clone(), xdata: xd, ..Common::default() }, EntityKind::Point(Point { p, angle: 0.0 }));
                }
            }
            OmfElement::LineSet { name, description, segments, data_names } => {
                let layer = sanitize_layer(name, "OMF_LINES");
                ensure_layer(&mut d, &layer);
                let xdata = xdata_from_json(
                    "CADCRAFT_OMF",
                    &OmfXdata {
                        format: "omf_lineset",
                        version: &doc.version,
                        project: &doc.project_name,
                        element: name,
                        description,
                        data_names,
                    },
                );
                for (i, &(a, b)) in segments.iter().enumerate() {
                    let xd = if i == 0 { xdata.clone() } else { Vec::new() };
                    let _ = d.add(
                        &Space::Model,
                        Common { layer: layer.clone(), xdata: xd, ..Common::default() },
                        EntityKind::Polyline3d(Polyline3d { points: vec![a, b], closed: false }),
                    );
                }
            }
            OmfElement::Surface { name, description, vertices, faces, data_names } => {
                let layer = sanitize_layer(name, "OMF_SURFACE");
                let xdata = xdata_from_json(
                    "CADCRAFT_OMF",
                    &OmfXdata {
                        format: "omf_surface",
                        version: &doc.version,
                        project: &doc.project_name,
                        element: name,
                        description,
                        data_names,
                    },
                );
                add_polyface(&mut d, &layer, vertices.clone(), faces, xdata);
            }
        }
    }
    d
}

/// High-level entry point: parse and convert an OMF file into a [`Drawing`].
pub fn read_omf(bytes: &[u8]) -> Result<Drawing, String> {
    let doc = parse_omf(bytes)?;
    Ok(omf_to_drawing(&doc))
}

fn push_zlib_vec3(buf: &mut Vec<u8>, pts: &[Vec3]) -> Value {
    let mut raw = Vec::with_capacity(pts.len() * 24);
    for p in pts {
        raw.extend_from_slice(&p.x.to_le_bytes());
        raw.extend_from_slice(&p.y.to_le_bytes());
        raw.extend_from_slice(&p.z.to_le_bytes());
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let start = buf.len();
    buf.extend_from_slice(&compressed);
    serde_json::json!({ "start": start, "length": compressed.len(), "dtype": "<f8" })
}

fn push_zlib_i32(buf: &mut Vec<u8>, vals: &[u32]) -> Value {
    let mut raw = Vec::with_capacity(vals.len() * 4);
    for &v in vals {
        raw.extend_from_slice(&(v as i32).to_le_bytes());
    }
    let compressed = miniz_oxide::deflate::compress_to_vec_zlib(&raw, 6);
    let start = buf.len();
    buf.extend_from_slice(&compressed);
    serde_json::json!({ "start": start, "length": compressed.len(), "dtype": "<i4" })
}

/// Export model-space surfaces, 3D polylines, and points to a binary GMG OMF v1 (`.omf`) file.
pub fn write_omf(d: &Drawing) -> Result<Vec<u8>, String> {
    let (meshes, polylines, points) = super::extract_geometry(d);

    let mut buf = Vec::with_capacity(OMF_HEADER_LEN + 1024);
    buf.extend_from_slice(&OMF_MAGIC);
    let mut ver = [0u8; 32];
    let ver_bytes = b"OMF-v0.9.0";
    ver[..ver_bytes.len()].copy_from_slice(ver_bytes);
    buf.extend_from_slice(&ver);
    buf.extend_from_slice(&[0x43, 0x41, 0x44, 0x43, 0x52, 0x41, 0x46, 0x54, 0, 0, 0, 0, 0, 0, 0, 1]);
    buf.extend_from_slice(&0u64.to_le_bytes());

    let mut table = serde_json::Map::new();
    let mut elem_ids: Vec<Value> = Vec::new();
    let mut seq = 1usize;

    for mesh in &meshes {
        let vid = format!("v_{seq}");
        let tid = format!("t_{seq}");
        let gid = format!("sg_{seq}");
        let eid = format!("se_{seq}");
        seq += 1;

        let v_desc = push_zlib_vec3(&mut buf, &mesh.vertices);
        let flat_tris: Vec<u32> = mesh.faces.iter().flat_map(|f| f.iter().copied()).collect();
        let t_desc = push_zlib_i32(&mut buf, &flat_tris);

        table.insert(vid.clone(), serde_json::json!({ "__class__": "Vector3Array", "array": v_desc }));
        table.insert(tid.clone(), serde_json::json!({ "__class__": "Int3Array", "array": t_desc }));
        table.insert(gid.clone(), serde_json::json!({ "__class__": "SurfaceGeometry", "vertices": vid, "triangles": tid }));
        table.insert(eid.clone(), serde_json::json!({ "__class__": "SurfaceElement", "name": mesh.layer, "geometry": gid }));
        elem_ids.push(Value::String(eid));
    }

    if !polylines.is_empty() {
        let mut verts = Vec::new();
        let mut segs = Vec::new();
        for pl in &polylines {
            let base = verts.len() as u32;
            verts.extend_from_slice(&pl.points);
            for i in 0..pl.points.len().saturating_sub(1) {
                segs.push(base + i as u32);
                segs.push(base + (i + 1) as u32);
            }
            if pl.closed && pl.points.len() >= 3 {
                segs.push(base + (pl.points.len() - 1) as u32);
                segs.push(base);
            }
        }
        let vid = format!("v_{seq}");
        let sid = format!("s_{seq}");
        let gid = format!("lg_{seq}");
        let eid = format!("le_{seq}");
        seq += 1;

        let v_desc = push_zlib_vec3(&mut buf, &verts);
        let s_desc = push_zlib_i32(&mut buf, &segs);
        table.insert(vid.clone(), serde_json::json!({ "__class__": "Vector3Array", "array": v_desc }));
        table.insert(sid.clone(), serde_json::json!({ "__class__": "Int2Array", "array": s_desc }));
        table.insert(gid.clone(), serde_json::json!({ "__class__": "LineSetGeometry", "vertices": vid, "segments": sid }));
        table.insert(eid.clone(), serde_json::json!({ "__class__": "LineSetElement", "name": "CADCRAFT_LINES", "geometry": gid }));
        elem_ids.push(Value::String(eid));
    }

    if !points.is_empty() {
        let pts: Vec<Vec3> = points.iter().map(|p| p.position).collect();
        let vid = format!("v_{seq}");
        let gid = format!("pg_{seq}");
        let eid = format!("pe_{seq}");

        let v_desc = push_zlib_vec3(&mut buf, &pts);
        table.insert(vid.clone(), serde_json::json!({ "__class__": "Vector3Array", "array": v_desc }));
        table.insert(gid.clone(), serde_json::json!({ "__class__": "PointSetGeometry", "vertices": vid }));
        table.insert(eid.clone(), serde_json::json!({ "__class__": "PointSetElement", "name": "CADCRAFT_POINTS", "geometry": gid }));
        elem_ids.push(Value::String(eid));
    }

    table.insert(
        "project".to_string(),
        serde_json::json!({
            "__class__": "Project",
            "name": "CADCraft Export",
            "origin": [0.0, 0.0, 0.0],
            "elements": elem_ids
        }),
    );

    let json_start = buf.len() as u64;
    buf[52..60].copy_from_slice(&json_start.to_le_bytes());
    let json_bytes = serde_json::to_vec(&Value::Object(table)).map_err(|e| format!("OMF JSON serialize error: {e}"))?;
    buf.extend_from_slice(&json_bytes);
    Ok(buf)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_binary_omf_v1_export() {
        let mut d = Drawing::new_metric();
        super::super::add_polyface(
            &mut d,
            "TOPO_SURF",
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 5.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let _ = d.add(
            &Space::Model,
            Common { layer: "CONTOURS".into(), ..Common::default() },
            EntityKind::Polyline3d(Polyline3d { points: vec![Vec3::new(0.0, 0.0, 2.0), Vec3::new(5.0, 5.0, 2.0)], closed: false }),
        );
        let _ = d.add(
            &Space::Model,
            Common { layer: "COLLARS".into(), ..Common::default() },
            EntityKind::Point(Point { p: Vec3::new(1.0, 2.0, 3.0), angle: 0.0 }),
        );
        let bytes = write_omf(&d).expect("write omf");
        assert!(is_omf(&bytes));
        let re = read_omf(&bytes).expect("re-read omf");
        assert_eq!(re.model.len(), 3);
    }

    #[test]
    fn parses_binary_compressed_omf_v1_surface_line_and_points() {
        // Build zlib-compressed vertex (<f8), triangle (<i4), and segment (<i4) buffers.
        let mut raw_verts = Vec::new();
        for v in [[0.0_f64, 0.0, 0.0], [10.0, 0.0, 0.0], [0.0, 10.0, 5.0]] {
            for c in v {
                raw_verts.extend_from_slice(&c.to_le_bytes());
            }
        }
        let z_verts = miniz_oxide::deflate::compress_to_vec_zlib(&raw_verts, 6);

        let mut raw_tris = Vec::new();
        for i in [0_i32, 1, 2] {
            raw_tris.extend_from_slice(&i.to_le_bytes());
        }
        let z_tris = miniz_oxide::deflate::compress_to_vec_zlib(&raw_tris, 6);

        let mut raw_segs = Vec::new();
        for i in [0_i32, 2] {
            raw_segs.extend_from_slice(&i.to_le_bytes());
        }
        let z_segs = miniz_oxide::deflate::compress_to_vec_zlib(&raw_segs, 6);

        let mut buf = Vec::new();
        buf.extend_from_slice(&OMF_MAGIC);
        let mut ver = [0u8; 32];
        ver[..10].copy_from_slice(b"OMF-v0.9.0");
        buf.extend_from_slice(&ver);
        buf.extend_from_slice(&[1u8; 16]); // UUID
        buf.extend_from_slice(&0u64.to_le_bytes()); // json_start placeholder

        let v_start = buf.len();
        buf.extend_from_slice(&z_verts);
        let t_start = buf.len();
        buf.extend_from_slice(&z_tris);
        let s_start = buf.len();
        buf.extend_from_slice(&z_segs);

        let json_start = buf.len() as u64;
        buf[52..60].copy_from_slice(&json_start.to_le_bytes());

        let json = serde_json::json!({
            "proj": {
                "__class__": "Project",
                "name": "OPEN_PIT_DEMO",
                "origin": [100.0, 200.0, 10.0],
                "elements": ["surf1", "line1", "pts1"]
            },
            "v_arr": { "__class__": "Vector3Array", "array": { "start": v_start, "length": z_verts.len(), "dtype": "<f8" } },
            "t_arr": { "__class__": "Int3Array", "array": { "start": t_start, "length": z_tris.len(), "dtype": "<i4" } },
            "s_arr": { "__class__": "Int2Array", "array": { "start": s_start, "length": z_segs.len(), "dtype": "<i4" } },
            "surf_geom": { "__class__": "SurfaceGeometry", "vertices": "v_arr", "triangles": "t_arr" },
            "line_geom": { "__class__": "LineSetGeometry", "vertices": "v_arr", "segments": "s_arr" },
            "pts_geom": { "__class__": "PointSetGeometry", "vertices": "v_arr" },
            "d_grade": { "__class__": "ScalarData", "name": "Au_ppm" },
            "surf1": { "__class__": "SurfaceElement", "name": "ORE_SHELL", "geometry": "surf_geom", "data": ["d_grade"] },
            "line1": { "__class__": "LineSetElement", "name": "DRILL_TRACE", "geometry": "line_geom" },
            "pts1": { "__class__": "PointSetElement", "name": "COLLARS", "geometry": "pts_geom" }
        });
        buf.extend_from_slice(json.to_string().as_bytes());

        assert!(is_omf(&buf));
        let doc = parse_omf(&buf).expect("parse omf");
        assert_eq!(doc.version, "OMF-v0.9.0");
        assert_eq!(doc.project_name, "OPEN_PIT_DEMO");
        assert_eq!(doc.elements.len(), 3);

        let d = omf_to_drawing(&doc);
        // 1 PolyfaceMesh + 1 Polyline3d + 3 Points = 5 entities
        assert_eq!(d.model.len(), 5);
    }
}
