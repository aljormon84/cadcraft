//! GEOVIA GEMS ASCII wireframe (`.tri`) and surface TIN (`.tin`) reader.
//!
//! Supports standard ASCII `.tri` / `.tin` files with vertex records (`ID, X, Y, Z` or `V X Y Z`)
//! and triangle connectivity (`ID, V1, V2, V3 [, material/domain]`), producing a native 3D
//! `PolyfaceMesh` with preserved metadata in `CADCRAFT_GEMS` XDATA.

use std::collections::HashMap;

use cadcraft_doc::Drawing;
use cadcraft_geom::Vec3;
use serde::{Deserialize, Serialize};

use super::{MAX_MINING_FACES, MAX_MINING_VERTICES, add_polyface, sanitize_layer, xdata_from_json};

pub const GEMS_XDATA_APP: &str = "CADCRAFT_GEMS";

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GemsDocument {
    pub name: String,
    pub header_lines: Vec<String>,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    pub face_attributes: Vec<String>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct GemsSummary {
    format: &'static str,
    name: String,
    vertex_count: usize,
    face_count: usize,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Section {
    Header,
    Vertices,
    Triangles,
}

fn split_tokens(line: &str) -> Vec<&str> {
    if line.contains(',') {
        line.split(',').map(str::trim).filter(|s| !s.is_empty()).collect()
    } else {
        line.split_whitespace().collect()
    }
}

/// Parse an ASCII GEMS `.tri` or `.tin` wireframe/surface file.
pub fn parse_gems_ascii(bytes: &[u8]) -> Result<GemsDocument, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "GEMS .tri/.tin: binary variant is not supported without ASCII text".to_string())?;
    let mut doc = GemsDocument::default();
    let mut id_to_idx: HashMap<i64, u32> = HashMap::new();
    let mut section = Section::Header;

    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') || line.starts_with("//") {
            continue;
        }
        let upper = line.to_ascii_uppercase();
        if upper.starts_with("VERTICES") || upper.starts_with("POINTS") || upper.starts_with("NODES") {
            section = Section::Vertices;
            continue;
        }
        if upper.starts_with("TRIANGLES") || upper.starts_with("FACES") || upper.starts_with("TRIS") {
            section = Section::Triangles;
            continue;
        }
        if upper.starts_with("END") {
            continue;
        }

        let cols = split_tokens(line);
        // Explicit prefixed records: "V x y z" or "T a b c"
        if cols.len() >= 4 && cols[0].eq_ignore_ascii_case("V") {
            if let (Ok(x), Ok(y), Ok(z)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>(), cols[3].parse::<f64>())
                && x.is_finite()
                && y.is_finite()
                && z.is_finite()
            {
                let idx = doc.vertices.len() as u32;
                doc.vertices.push(Vec3::new(x, y, z));
                id_to_idx.insert(i64::from(idx) + 1, idx);
                if doc.vertices.len() > MAX_MINING_VERTICES {
                    return Err("GEMS: vertex limit exceeded".into());
                }
            }
            continue;
        }
        if cols.len() >= 4 && (cols[0].eq_ignore_ascii_case("T") || cols[0].eq_ignore_ascii_case("F")) {
            if let (Ok(a), Ok(b), Ok(c)) = (cols[1].parse::<i64>(), cols[2].parse::<i64>(), cols[3].parse::<i64>())
                && let (Some(&ia), Some(&ib), Some(&ic)) = (id_to_idx.get(&a), id_to_idx.get(&b), id_to_idx.get(&c))
                && ia != ib
                && ib != ic
                && ic != ia
            {
                doc.faces.push([ia, ib, ic]);
                doc.face_attributes.push(cols.get(4).copied().unwrap_or_default().to_string());
                if doc.faces.len() > MAX_MINING_FACES {
                    return Err("GEMS: face limit exceeded".into());
                }
            }
            continue;
        }

        match section {
            Section::Header => {
                if doc.name.is_empty() {
                    doc.name = line.to_string();
                }
                doc.header_lines.push(line.to_string());
            }
            Section::Vertices => {
                if cols.len() >= 4
                    && let (Ok(id), Ok(x), Ok(y), Ok(z)) =
                        (cols[0].parse::<i64>(), cols[1].parse::<f64>(), cols[2].parse::<f64>(), cols[3].parse::<f64>())
                {
                    if !(x.is_finite() && y.is_finite() && z.is_finite()) {
                        return Err("GEMS: non-finite vertex coordinate".into());
                    }
                    let idx = doc.vertices.len() as u32;
                    doc.vertices.push(Vec3::new(x, y, z));
                    id_to_idx.insert(id, idx);
                    if doc.vertices.len() > MAX_MINING_VERTICES {
                        return Err("GEMS: vertex limit exceeded".into());
                    }
                }
            }
            Section::Triangles => {
                if cols.len() >= 4
                    && let (Ok(_tid), Ok(a), Ok(b), Ok(c)) =
                        (cols[0].parse::<i64>(), cols[1].parse::<i64>(), cols[2].parse::<i64>(), cols[3].parse::<i64>())
                {
                    let resolve = |id: i64| -> Option<u32> {
                        id_to_idx.get(&id).copied().or_else(|| usize::try_from(id - 1).ok().filter(|&i| i < doc.vertices.len()).map(|i| i as u32))
                    };
                    if let (Some(ia), Some(ib), Some(ic)) = (resolve(a), resolve(b), resolve(c))
                        && ia != ib
                        && ib != ic
                        && ic != ia
                    {
                        doc.faces.push([ia, ib, ic]);
                        doc.face_attributes.push(cols.get(4).copied().unwrap_or_default().to_string());
                        if doc.faces.len() > MAX_MINING_FACES {
                            return Err("GEMS: face limit exceeded".into());
                        }
                    }
                }
            }
        }
    }

    if doc.vertices.is_empty() || doc.faces.is_empty() {
        return Err("GEMS .tri/.tin: expected ASCII VERTICES and TRIANGLES sections".into());
    }
    Ok(doc)
}

/// Convert a parsed [`GemsDocument`] into a native 3D [`Drawing`].
pub fn gems_to_drawing(doc: &GemsDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    let layer = sanitize_layer(&doc.name, "GEMS_SURFACE");
    let summary = GemsSummary {
        format: "gems_ascii",
        name: doc.name.clone(),
        vertex_count: doc.vertices.len(),
        face_count: doc.faces.len(),
    };
    let xdata = xdata_from_json(GEMS_XDATA_APP, &summary);
    add_polyface(&mut d, &layer, doc.vertices.clone(), &doc.faces, xdata);
    d.read_notes.push(format!("Imported GEMS ASCII: {} vertices, {} triangles", doc.vertices.len(), doc.faces.len()));
    d
}

/// Read an ASCII GEMS `.tri` or `.tin` file directly into a [`Drawing`].
pub fn read_gems(bytes: &[u8]) -> Result<Drawing, String> {
    Ok(gems_to_drawing(&parse_gems_ascii(bytes)?))
}

/// Export model-space triangulated meshes to GEMS ASCII `.tri`/`.tin` format.
pub fn write_gems(d: &Drawing) -> Vec<u8> {
    use std::fmt::Write;

    let (meshes, _, _) = super::extract_geometry(d);
    let mut out = String::new();
    let name = meshes.first().map(|m| m.layer.as_str()).unwrap_or("GEMS_SURFACE");
    let _ = writeln!(out, "{name}");

    let mut all_verts = Vec::new();
    let mut all_faces = Vec::new();
    for mesh in &meshes {
        let base = all_verts.len() as u32;
        all_verts.extend_from_slice(&mesh.vertices);
        for &[a, b, c] in &mesh.faces {
            all_faces.push([base + a + 1, base + b + 1, base + c + 1]);
        }
    }

    let _ = writeln!(out, "VERTICES");
    for (idx, v) in all_verts.iter().enumerate() {
        let _ = writeln!(out, "{}, {:.6}, {:.6}, {:.6}", idx + 1, v.x, v.y, v.z);
    }
    let _ = writeln!(out, "TRIANGLES");
    for (idx, &[a, b, c]) in all_faces.iter().enumerate() {
        let _ = writeln!(out, "{}, {a}, {b}, {c}", idx + 1);
    }
    let _ = writeln!(out, "END");
    out.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use cadcraft_doc::EntityKind;

    #[test]
    fn roundtrips_gems_export() {
        let mut d = Drawing::new_metric();
        super::super::add_polyface(
            &mut d,
            "PIT_TIN",
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 1.0), Vec3::new(5.0, 10.0, 2.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let bytes = write_gems(&d);
        let re = read_gems(&bytes).expect("re-read gems");
        assert_eq!(re.model.len(), 1);
    }

    #[test]
    fn parses_gems_tri_ascii_into_polyface_mesh() {
        let tri = b"\
OREBODY_ZONE_1
VERTICES
1, 0.0, 0.0, 0.0
2, 10.0, 0.0, 0.0
3, 10.0, 10.0, 5.0
4, 0.0, 10.0, 5.0
TRIANGLES
1, 1, 2, 3, ORE
2, 1, 3, 4, ORE
END
";
        let doc = parse_gems_ascii(tri).unwrap();
        assert_eq!(doc.name, "OREBODY_ZONE_1");
        assert_eq!(doc.vertices.len(), 4);
        assert_eq!(doc.faces.len(), 2);
        assert_eq!(doc.face_attributes[0], "ORE");

        let d = gems_to_drawing(&doc);
        assert_eq!(d.model.len(), 1);
        match &d.model.iter().next().unwrap().kind {
            EntityKind::PolyfaceMesh(pm) => {
                assert_eq!(pm.vertices.len(), 4);
                assert_eq!(pm.faces.len(), 2);
            }
            other => panic!("expected PolyfaceMesh, got {other:?}"),
        }
    }
}
