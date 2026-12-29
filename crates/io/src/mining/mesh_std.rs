//! Standard 3D mesh interchange readers: Wavefront **OBJ** (`.obj`) and **STL** (`.stl`, ASCII & binary).

use std::collections::{BTreeMap, HashMap};

use cadcraft_doc::{Common, Drawing, EntityKind, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;

use super::{MAX_MINING_FACES, MAX_MINING_VERTICES, add_polyface, ensure_layer, sanitize_layer, xdata_from_json};

/// Parsed Wavefront OBJ mesh grouped by object/group name.
#[derive(Debug, Clone, Serialize)]
pub struct ObjDocument {
    pub vertices: Vec<Vec3>,
    pub groups: BTreeMap<String, Vec<[u32; 3]>>,
    pub polylines: Vec<(String, Vec<Vec3>)>,
}

/// Parsed STL triangle mesh (ASCII or binary).
#[derive(Debug, Clone, Serialize)]
pub struct StlDocument {
    pub name: String,
    pub binary: bool,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
}

#[derive(Debug, Serialize)]
struct MeshXdata<'a> {
    format: &'static str,
    group: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    binary: Option<bool>,
}

fn resolve_obj_index(raw: &str, vertex_count: usize) -> Option<u32> {
    let head = raw.split('/').next()?;
    let idx = head.parse::<i64>().ok()?;
    let resolved = if idx > 0 {
        usize::try_from(idx - 1).ok()?
    } else if idx < 0 {
        vertex_count.checked_sub(usize::try_from(-idx).ok()?)?
    } else {
        return None;
    };
    (resolved < vertex_count).then(|| u32::try_from(resolved).ok()).flatten()
}

/// Parse a Wavefront OBJ file (`v`, `o`/`g`, `f` with fan triangulation, `l` polylines).
pub fn parse_obj(bytes: &[u8]) -> Result<ObjDocument, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut vertices = Vec::new();
    let mut groups: BTreeMap<String, Vec<[u32; 3]>> = BTreeMap::new();
    let mut polylines = Vec::new();
    let mut current_group = "OBJ_MESH".to_string();
    let mut total_faces = 0usize;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let mut parts = line.split_whitespace();
        let Some(cmd) = parts.next() else {
            continue;
        };
        match cmd {
            "v" => {
                if vertices.len() >= MAX_MINING_VERTICES {
                    return Err(format!("OBJ exceeds maximum vertex count ({MAX_MINING_VERTICES})"));
                }
                let (Some(xs), Some(ys), Some(zs)) = (parts.next(), parts.next(), parts.next()) else {
                    continue;
                };
                if let (Ok(x), Ok(y), Ok(z)) = (xs.parse::<f64>(), ys.parse::<f64>(), zs.parse::<f64>())
                    && x.is_finite()
                    && y.is_finite()
                    && z.is_finite()
                {
                    vertices.push(Vec3::new(x, y, z));
                }
            }
            "o" | "g" => {
                let name: Vec<&str> = parts.collect();
                if !name.is_empty() {
                    current_group = name.join("_");
                }
            }
            "f" => {
                let idxs: Vec<u32> = parts.filter_map(|tok| resolve_obj_index(tok, vertices.len())).collect();
                if idxs.len() < 3 {
                    continue;
                }
                let entry = groups.entry(current_group.clone()).or_default();
                for i in 1..idxs.len() - 1 {
                    total_faces += 1;
                    if total_faces > MAX_MINING_FACES {
                        return Err(format!("OBJ exceeds maximum face count ({MAX_MINING_FACES})"));
                    }
                    let (a, b, c) = (idxs[0], idxs[i], idxs[i + 1]);
                    if a != b && b != c && a != c {
                        entry.push([a, b, c]);
                    }
                }
            }
            "l" => {
                let pts: Vec<Vec3> = parts
                    .filter_map(|tok| resolve_obj_index(tok, vertices.len()))
                    .filter_map(|i| vertices.get(i as usize).copied())
                    .collect();
                if pts.len() >= 2 {
                    polylines.push((current_group.clone(), pts));
                }
            }
            _ => {}
        }
    }

    Ok(ObjDocument { vertices, groups, polylines })
}

/// Convert a parsed [`ObjDocument`] into a native CADCraft [`Drawing`].
pub fn obj_to_drawing(doc: &ObjDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    for (group, faces) in &doc.groups {
        let layer = sanitize_layer(group, "OBJ_MESH");
        let xdata = xdata_from_json("CADCRAFT_MESH", &MeshXdata { format: "obj", group, binary: None });
        add_polyface(&mut d, &layer, doc.vertices.clone(), faces, xdata);
    }
    for (group, pts) in &doc.polylines {
        let layer = sanitize_layer(group, "OBJ_LINES");
        ensure_layer(&mut d, &layer);
        let xdata = xdata_from_json("CADCRAFT_MESH", &MeshXdata { format: "obj_line", group, binary: None });
        let _ = d.add(
            &Space::Model,
            Common { layer, xdata, ..Common::default() },
            EntityKind::Polyline3d(Polyline3d { points: pts.clone(), closed: false }),
        );
    }
    d
}

/// High-level entry point: parse and convert a Wavefront OBJ file into a [`Drawing`].
pub fn read_obj(bytes: &[u8]) -> Result<Drawing, String> {
    let doc = parse_obj(bytes)?;
    Ok(obj_to_drawing(&doc))
}

fn quantize(v: Vec3) -> (i64, i64, i64) {
    ((v.x * 1e6).round() as i64, (v.y * 1e6).round() as i64, (v.z * 1e6).round() as i64)
}

fn insert_dedup_vertex(map: &mut HashMap<(i64, i64, i64), u32>, vertices: &mut Vec<Vec3>, v: Vec3) -> Result<u32, String> {
    let key = quantize(v);
    if let Some(&idx) = map.get(&key) {
        return Ok(idx);
    }
    if vertices.len() >= MAX_MINING_VERTICES {
        return Err(format!("STL exceeds maximum vertex count ({MAX_MINING_VERTICES})"));
    }
    let idx = u32::try_from(vertices.len()).map_err(|_| "STL vertex index overflow".to_string())?;
    vertices.push(v);
    map.insert(key, idx);
    Ok(idx)
}

fn is_binary_stl(bytes: &[u8]) -> bool {
    if bytes.len() < 84 {
        return false;
    }
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    let Some(expected) = count.checked_mul(50).and_then(|n| n.checked_add(84)) else {
        return false;
    };
    expected == bytes.len()
}

fn read_f32_le(bytes: &[u8], off: usize) -> Option<f64> {
    let slice = bytes.get(off..off + 4)?;
    let v = f32::from_le_bytes([slice[0], slice[1], slice[2], slice[3]]) as f64;
    v.is_finite().then_some(v)
}

fn parse_binary_stl(bytes: &[u8]) -> Result<StlDocument, String> {
    if bytes.len() < 84 {
        return Err("truncated binary STL header".to_string());
    }
    let header_str = String::from_utf8_lossy(&bytes[..80]).trim_matches('\0').trim().to_string();
    let name = if header_str.is_empty() { "STL_MESH".to_string() } else { header_str };
    let count = u32::from_le_bytes([bytes[80], bytes[81], bytes[82], bytes[83]]) as usize;
    if count > MAX_MINING_FACES {
        return Err(format!("STL triangle count ({count}) exceeds limit ({MAX_MINING_FACES})"));
    }
    let expected = count.checked_mul(50).and_then(|n| n.checked_add(84)).ok_or_else(|| "STL size overflow".to_string())?;
    if bytes.len() < expected {
        return Err("truncated binary STL triangle payload".to_string());
    }

    let mut vertices = Vec::new();
    let mut dedup = HashMap::new();
    let mut faces = Vec::with_capacity(count);
    for i in 0..count {
        let base = 84 + i * 50 + 12; // skip 12-byte normal
        let mut tri = [0u32; 3];
        let mut ok = true;
        for (k, slot) in tri.iter_mut().enumerate() {
            let off = base + k * 12;
            let (Some(x), Some(y), Some(z)) = (read_f32_le(bytes, off), read_f32_le(bytes, off + 4), read_f32_le(bytes, off + 8)) else {
                ok = false;
                break;
            };
            *slot = insert_dedup_vertex(&mut dedup, &mut vertices, Vec3::new(x, y, z))?;
        }
        if ok && tri[0] != tri[1] && tri[1] != tri[2] && tri[0] != tri[2] {
            faces.push(tri);
        }
    }

    Ok(StlDocument { name, binary: true, vertices, faces })
}

fn parse_ascii_stl(bytes: &[u8]) -> Result<StlDocument, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut name = "STL_MESH".to_string();
    let mut vertices = Vec::new();
    let mut dedup = HashMap::new();
    let mut faces = Vec::new();
    let mut pending: Vec<u32> = Vec::with_capacity(3);

    for raw in text.lines() {
        let line = raw.trim();
        if let Some(rest) = line.strip_prefix("solid") {
            let trimmed = rest.trim();
            if !trimmed.is_empty() && name == "STL_MESH" {
                name = trimmed.to_string();
            }
        } else if let Some(rest) = line.strip_prefix("vertex") {
            let mut it = rest.split_whitespace();
            let (Some(xs), Some(ys), Some(zs)) = (it.next(), it.next(), it.next()) else {
                continue;
            };
            if let (Ok(x), Ok(y), Ok(z)) = (xs.parse::<f64>(), ys.parse::<f64>(), zs.parse::<f64>())
                && x.is_finite()
                && y.is_finite()
                && z.is_finite()
            {
                let idx = insert_dedup_vertex(&mut dedup, &mut vertices, Vec3::new(x, y, z))?;
                pending.push(idx);
                if pending.len() == 3 {
                    if faces.len() >= MAX_MINING_FACES {
                        return Err(format!("STL exceeds maximum face count ({MAX_MINING_FACES})"));
                    }
                    let (a, b, c) = (pending[0], pending[1], pending[2]);
                    if a != b && b != c && a != c {
                        faces.push([a, b, c]);
                    }
                    pending.clear();
                }
            }
        } else if line.starts_with("endloop") || line.starts_with("endfacet") {
            pending.clear();
        }
    }

    if faces.is_empty() {
        return Err("STL file contains no valid triangles".to_string());
    }
    Ok(StlDocument { name, binary: false, vertices, faces })
}

/// Parse an ASCII or binary STL file.
pub fn parse_stl(bytes: &[u8]) -> Result<StlDocument, String> {
    if is_binary_stl(bytes) {
        parse_binary_stl(bytes)
    } else {
        parse_ascii_stl(bytes)
    }
}

/// Convert a parsed [`StlDocument`] into a native CADCraft [`Drawing`].
pub fn stl_to_drawing(doc: &StlDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    let layer = sanitize_layer(&doc.name, "STL_MESH");
    let xdata = xdata_from_json("CADCRAFT_MESH", &MeshXdata { format: "stl", group: &doc.name, binary: Some(doc.binary) });
    add_polyface(&mut d, &layer, doc.vertices.clone(), &doc.faces, xdata);
    d
}

/// High-level entry point: parse and convert an STL file into a [`Drawing`].
pub fn read_stl(bytes: &[u8]) -> Result<Drawing, String> {
    let doc = parse_stl(bytes)?;
    Ok(stl_to_drawing(&doc))
}

/// Export model-space meshes and 3D polylines to Wavefront OBJ (`.obj`).
pub fn write_obj(d: &Drawing) -> Vec<u8> {
    use std::fmt::Write;

    let (meshes, polylines, _) = super::extract_geometry(d);
    let mut out = String::from("# Exported from CADCraft\n");
    let mut vert_base = 1usize;

    for mesh in &meshes {
        let _ = writeln!(out, "o {}", sanitize_layer(&mesh.layer, "OBJ_MESH"));
        for v in &mesh.vertices {
            let _ = writeln!(out, "v {:.6} {:.6} {:.6}", v.x, v.y, v.z);
        }
        for &[a, b, c] in &mesh.faces {
            let _ = writeln!(out, "f {} {} {}", vert_base + a as usize, vert_base + b as usize, vert_base + c as usize);
        }
        vert_base += mesh.vertices.len();
    }

    for pl in &polylines {
        let _ = writeln!(out, "o {}", sanitize_layer(&pl.layer, "OBJ_LINES"));
        let start = vert_base;
        for p in &pl.points {
            let _ = writeln!(out, "v {:.6} {:.6} {:.6}", p.x, p.y, p.z);
        }
        let _ = write!(out, "l");
        for i in 0..pl.points.len() {
            let _ = write!(out, " {}", start + i);
        }
        if pl.closed {
            let _ = write!(out, " {start}");
        }
        out.push('\n');
        vert_base += pl.points.len();
    }

    out.into_bytes()
}

/// Export model-space triangulated meshes to binary STL (`.stl`).
pub fn write_stl_binary(d: &Drawing) -> Vec<u8> {
    let (meshes, _, _) = super::extract_geometry(d);
    let total_tris: usize = meshes.iter().map(|m| m.faces.len()).sum();
    let count = u32::try_from(total_tris).unwrap_or(u32::MAX);

    let mut out = Vec::with_capacity(84 + (count as usize).saturating_mul(50));
    let mut header = [0u8; 80];
    let tag = b"CADCraft Binary STL Export";
    header[..tag.len()].copy_from_slice(tag);
    out.extend_from_slice(&header);
    out.extend_from_slice(&count.to_le_bytes());

    let mut written = 0u32;
    for mesh in &meshes {
        for &[a, b, c] in &mesh.faces {
            if written >= count {
                break;
            }
            let (Some(&va), Some(&vb), Some(&vc)) = (
                mesh.vertices.get(a as usize),
                mesh.vertices.get(b as usize),
                mesh.vertices.get(c as usize),
            ) else {
                continue;
            };
            let n = (vb - va).cross(vc - va);
            let nl = n.len();
            let normal = if nl > 1e-12 { n / nl } else { Vec3::Z };
            for vec in [normal, va, vb, vc] {
                out.extend_from_slice(&(vec.x as f32).to_le_bytes());
                out.extend_from_slice(&(vec.y as f32).to_le_bytes());
                out.extend_from_slice(&(vec.z as f32).to_le_bytes());
            }
            out.extend_from_slice(&0u16.to_le_bytes());
            written += 1;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_obj_and_binary_stl_export() {
        let mut d = Drawing::new_metric();
        super::super::add_polyface(
            &mut d,
            "TOPO_MESH",
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 4.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let obj = write_obj(&d);
        let re_obj = read_obj(&obj).expect("re-read obj");
        assert_eq!(re_obj.model.len(), 1);

        let stl = write_stl_binary(&d);
        let re_stl = read_stl(&stl).expect("re-read stl");
        assert_eq!(re_stl.model.len(), 1);
    }

    #[test]
    fn parses_obj_with_quads_and_negative_indices() {
        let obj = b"o ORE_BODY\nv 0 0 0\nv 10 0 0\nv 10 10 0\nv 0 10 0\nf -4 -3 -2 -1\n";
        let doc = parse_obj(obj).expect("parse obj");
        assert_eq!(doc.vertices.len(), 4);
        assert_eq!(doc.groups.get("ORE_BODY").map(Vec::len), Some(2));
        let d = obj_to_drawing(&doc);
        assert_eq!(d.model.len(), 1);
    }

    #[test]
    fn parses_ascii_and_binary_stl() {
        let ascii = b"solid PIT\nfacet normal 0 0 1\n outer loop\n  vertex 0 0 0\n  vertex 10 0 0\n  vertex 0 10 0\n endloop\nendfacet\nendsolid PIT\n";
        let a_doc = parse_stl(ascii).expect("parse ascii stl");
        assert!(!a_doc.binary);
        assert_eq!(a_doc.faces.len(), 1);
        assert_eq!(a_doc.vertices.len(), 3);

        let mut bin = vec![0u8; 84 + 50];
        bin[..4].copy_from_slice(b"MINE");
        bin[80..84].copy_from_slice(&1u32.to_le_bytes());
        let coords: [f32; 9] = [0.0, 0.0, 0.0, 5.0, 0.0, 0.0, 0.0, 5.0, 2.0];
        for (i, c) in coords.iter().enumerate() {
            let off = 84 + 12 + i * 4;
            bin[off..off + 4].copy_from_slice(&c.to_le_bytes());
        }
        let b_doc = parse_stl(&bin).expect("parse binary stl");
        assert!(b_doc.binary);
        assert_eq!(b_doc.faces.len(), 1);
        assert_eq!(b_doc.vertices.len(), 3);
        let d = stl_to_drawing(&b_doc);
        assert_eq!(d.model.len(), 1);
    }
}
