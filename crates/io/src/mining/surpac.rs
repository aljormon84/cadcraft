//! GEOVIA Surpac ASCII string (`.str`) and Digital Terrain Model (`.dtm`) reader.
//!
//! - `.str` stores ordered 3D coordinates grouped by integer string number:
//!   `String#, Y (Northing), X (Easting), Z (Elevation), D1..D5, Description`
//!   with `0, 0, 0, 0` segment breaks and `0, 0, 0, 0, END` termination.
//! - `.dtm` stores triangle connectivity indexing points from its companion `.str` file.

use std::collections::HashMap;
use std::path::Path;

use cadcraft_doc::{Common, Drawing, EntityKind, Point, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde::{Deserialize, Serialize};

use super::{MAX_MINING_FACES, MAX_MINING_RECORDS, MAX_MINING_VERTICES, add_polyface, ensure_layer, sanitize_layer, xdata_from_json};

pub const SURPAC_XDATA_APP: &str = "CADCRAFT_SURPAC";

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacHeader {
    pub location: String,
    pub date: String,
    pub purpose: String,
    pub memo: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacPoint {
    pub string_id: i64,
    pub pos: Vec3,
    pub descriptors: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacSegment {
    pub string_id: i64,
    pub points: Vec<SurpacPoint>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacStrDocument {
    pub header: SurpacHeader,
    pub segments: Vec<SurpacSegment>,
}

/// One triangle in a Surpac `.dtm` file referencing either `(string_id, point_index)` pairs
/// or flat 1-based point indices in the companion `.str` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacDtmTriangle {
    pub id: i64,
    pub verts: [(i64, usize); 3],
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SurpacDtmDocument {
    pub header: SurpacHeader,
    pub object_id: Option<i64>,
    pub triangles: Vec<SurpacDtmTriangle>,
}

#[derive(Clone, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
struct SurpacSummary {
    format: &'static str,
    header: SurpacHeader,
    segment_count: usize,
    point_count: usize,
    triangle_count: usize,
}

fn parse_header_line(line: &str) -> SurpacHeader {
    let parts: Vec<&str> = line.split(',').map(str::trim).collect();
    SurpacHeader {
        location: parts.first().copied().unwrap_or_default().to_string(),
        date: parts.get(1).copied().unwrap_or_default().to_string(),
        purpose: parts.get(2).copied().unwrap_or_default().to_string(),
        memo: parts.get(3).copied().unwrap_or_default().to_string(),
    }
}

/// Parse a Surpac ASCII `.str` file into a structured [`SurpacStrDocument`].
pub fn parse_surpac_str(bytes: &[u8]) -> Result<SurpacStrDocument, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Surpac .str: file is not valid UTF-8/ASCII text".to_string())?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else {
        return Err("Surpac .str: empty file".into());
    };
    let header = parse_header_line(first);

    // Optional axis line (typically "0" or "0, 0.0, 0.0, 0.0, ...").
    let mut segments: Vec<SurpacSegment> = Vec::new();
    let mut current: Option<SurpacSegment> = None;
    let mut total_pts = 0usize;

    for (idx, line) in lines.enumerate() {
        if idx == 0 && line.split(',').count() <= 2 && line.split(',').next().is_some_and(|s| s.trim() == "0") {
            continue;
        }
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() < 4 {
            continue;
        }
        let Ok(str_id) = cols[0].parse::<i64>() else {
            continue;
        };
        if str_id == 0 {
            if let Some(seg) = current.take()
                && !seg.points.is_empty()
            {
                segments.push(seg);
            }
            if cols.iter().any(|c| c.eq_ignore_ascii_case("END")) {
                break;
            }
            continue;
        }
        // Surpac .str coordinate order is Y (Northing), X (Easting), Z (Elevation).
        let (Ok(y), Ok(x), Ok(z)) = (cols[1].parse::<f64>(), cols[2].parse::<f64>(), cols[3].parse::<f64>()) else {
            return Err(format!("Surpac .str: invalid numeric coordinates on record: {line}"));
        };
        if !(x.is_finite() && y.is_finite() && z.is_finite()) {
            return Err("Surpac .str: non-finite coordinate".into());
        }
        total_pts += 1;
        if total_pts > MAX_MINING_VERTICES {
            return Err("Surpac .str: vertex limit exceeded".into());
        }
        let descriptors: Vec<String> = cols[4..].iter().map(|s| (*s).to_string()).filter(|s| !s.is_empty()).collect();
        let pt = SurpacPoint { string_id: str_id, pos: Vec3::new(x, y, z), descriptors };
        match &mut current {
            Some(seg) if seg.string_id == str_id => seg.points.push(pt),
            Some(_) => {
                if let Some(prev) = current.take()
                    && !prev.points.is_empty()
                {
                    segments.push(prev);
                }
                current = Some(SurpacSegment { string_id: str_id, points: vec![pt] });
            }
            None => current = Some(SurpacSegment { string_id: str_id, points: vec![pt] }),
        }
    }
    if let Some(seg) = current
        && !seg.points.is_empty()
    {
        segments.push(seg);
    }
    if segments.is_empty() {
        return Err("Surpac .str: no string records found".into());
    }
    Ok(SurpacStrDocument { header, segments })
}

/// Convert a [`SurpacStrDocument`] into a native CADCraft [`Drawing`].
pub fn surpac_str_to_drawing(doc: &SurpacStrDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    let total_pts: usize = doc.segments.iter().map(|s| s.points.len()).sum();
    let summary = SurpacSummary {
        format: "surpac_str",
        header: doc.header.clone(),
        segment_count: doc.segments.len(),
        point_count: total_pts,
        triangle_count: 0,
    };
    let xdata = xdata_from_json(SURPAC_XDATA_APP, &summary);

    for (idx, seg) in doc.segments.iter().enumerate() {
        let layer = sanitize_layer(&format!("SURPAC_STR_{}", seg.string_id), "SURPAC_STR");
        ensure_layer(&mut d, &layer);
        let common = Common { layer, xdata: if idx == 0 { xdata.clone() } else { Vec::new() }, ..Common::default() };
        if seg.points.len() == 1 {
            let _ = d.add(&Space::Model, common, EntityKind::Point(Point { p: seg.points[0].pos, angle: 0.0 }));
        } else {
            let mut pts: Vec<Vec3> = seg.points.iter().map(|p| p.pos).collect();
            let closed = pts.len() >= 3 && pts[0].near(pts[pts.len() - 1], 1e-6);
            if closed {
                pts.pop();
            }
            let _ = d.add(&Space::Model, common, EntityKind::Polyline3d(Polyline3d { points: pts, closed }));
        }
    }
    d.read_notes.push(format!("Imported Surpac .str: {} segments, {} points", doc.segments.len(), total_pts));
    d
}

/// Parse a Surpac ASCII `.dtm` file containing triangle references into a [`SurpacDtmDocument`].
pub fn parse_surpac_dtm(bytes: &[u8]) -> Result<SurpacDtmDocument, String> {
    let text = std::str::from_utf8(bytes).map_err(|_| "Surpac .dtm: file is not valid UTF-8/ASCII text".to_string())?;
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty());
    let Some(first) = lines.next() else {
        return Err("Surpac .dtm: empty file".into());
    };
    let header = parse_header_line(first);
    let mut object_id = None;
    let mut triangles = Vec::new();

    for (line_idx, line) in lines.enumerate() {
        if line_idx >= MAX_MINING_RECORDS {
            return Err("Surpac .dtm: record limit exceeded".into());
        }
        if line.eq_ignore_ascii_case("END") || line.starts_with("0,") && line.to_ascii_uppercase().contains("END") {
            break;
        }
        let cols: Vec<&str> = line.split(',').map(str::trim).collect();
        if cols.len() == 2 && object_id.is_none() && cols[0].eq_ignore_ascii_case("OBJECT") {
            object_id = cols[1].parse::<i64>().ok();
            continue;
        }
        // Standard 7-column triangle record: TriID, Str1, Pt1, Str2, Pt2, Str3, Pt3
        if cols.len() >= 7
            && let (Ok(tid), Ok(s1), Ok(p1), Ok(s2), Ok(p2), Ok(s3), Ok(p3)) = (
                cols[0].parse::<i64>(),
                cols[1].parse::<i64>(),
                cols[2].parse::<usize>(),
                cols[3].parse::<i64>(),
                cols[4].parse::<usize>(),
                cols[5].parse::<i64>(),
                cols[6].parse::<usize>(),
            )
        {
            if tid == 0 && s1 == 0 && p1 == 0 {
                break;
            }
            if p1 > 0 && p2 > 0 && p3 > 0 {
                triangles.push(SurpacDtmTriangle { id: tid, verts: [(s1, p1), (s2, p2), (s3, p3)] });
                if triangles.len() > MAX_MINING_FACES {
                    return Err("Surpac .dtm: triangle limit exceeded".into());
                }
            }
            continue;
        }
        // Compact 4-column triangle record: TriID, Pt1, Pt2, Pt3 (1-based flat point indices)
        if cols.len() == 4
            && let (Ok(tid), Ok(p1), Ok(p2), Ok(p3)) = (
                cols[0].parse::<i64>(),
                cols[1].parse::<usize>(),
                cols[2].parse::<usize>(),
                cols[3].parse::<usize>(),
            )
            && tid > 0
            && p1 > 0
            && p2 > 0
            && p3 > 0
        {
            triangles.push(SurpacDtmTriangle { id: tid, verts: [(0, p1), (0, p2), (0, p3)] });
            if triangles.len() > MAX_MINING_FACES {
                return Err("Surpac .dtm: triangle limit exceeded".into());
            }
        }
    }
    if triangles.is_empty() {
        return Err("Surpac .dtm: no triangle records found".into());
    }
    Ok(SurpacDtmDocument { header, object_id, triangles })
}

/// Combine a parsed Surpac `.str` and `.dtm` pair into a 3D `PolyfaceMesh` [`Drawing`].
pub fn surpac_dtm_to_drawing(str_doc: &SurpacStrDocument, dtm_doc: &SurpacDtmDocument) -> Result<Drawing, String> {
    let mut vertices = Vec::new();
    let mut by_string_pt: HashMap<(i64, usize), u32> = HashMap::new();
    let mut per_string_count: HashMap<i64, usize> = HashMap::new();

    for seg in &str_doc.segments {
        for pt in &seg.points {
            let idx = vertices.len() as u32;
            vertices.push(pt.pos);
            let local = per_string_count.entry(seg.string_id).or_insert(0);
            *local += 1;
            by_string_pt.insert((seg.string_id, *local), idx);
        }
    }

    let mut faces = Vec::with_capacity(dtm_doc.triangles.len());
    for tri in &dtm_doc.triangles {
        let mut idx3 = [0u32; 3];
        let mut ok = true;
        for (k, &(sid, pid)) in tri.verts.iter().enumerate() {
            let resolved = if sid == 0 {
                pid.checked_sub(1).filter(|&i| i < vertices.len()).map(|i| i as u32)
            } else {
                by_string_pt.get(&(sid, pid)).copied()
            };
            match resolved {
                Some(v) => idx3[k] = v,
                None => {
                    ok = false;
                    break;
                }
            }
        }
        if ok && idx3[0] != idx3[1] && idx3[1] != idx3[2] && idx3[2] != idx3[0] {
            faces.push(idx3);
        }
    }
    if faces.is_empty() {
        return Err("Surpac .dtm: no valid triangles resolved against companion .str".into());
    }

    let mut d = Drawing::new_metric();
    let layer = sanitize_layer(&dtm_doc.header.location, "SURPAC_DTM");
    let summary = SurpacSummary {
        format: "surpac_dtm",
        header: dtm_doc.header.clone(),
        segment_count: str_doc.segments.len(),
        point_count: vertices.len(),
        triangle_count: faces.len(),
    };
    let xdata = xdata_from_json(SURPAC_XDATA_APP, &summary);
    add_polyface(&mut d, &layer, vertices, &faces, xdata);
    d.read_notes.push(format!("Imported Surpac .dtm: {} triangles", faces.len()));
    Ok(d)
}

/// Read a Surpac `.str` file directly into a [`Drawing`].
pub fn read_surpac_str(bytes: &[u8]) -> Result<Drawing, String> {
    Ok(surpac_str_to_drawing(&parse_surpac_str(bytes)?))
}

/// Read a Surpac `.dtm` file, automatically loading its companion `.str` file from `path` on native targets.
pub fn read_surpac_dtm(bytes: &[u8], path: &Path) -> Result<Drawing, String> {
    let dtm = parse_surpac_dtm(bytes)?;
    #[cfg(not(target_arch = "wasm32"))]
    {
        let companion = path.with_extension("str");
        if companion.exists() {
            let str_bytes = std::fs::read(&companion).map_err(|e| format!("Surpac .dtm: failed to read companion .str: {e}"))?;
            let str_doc = parse_surpac_str(&str_bytes)?;
            return surpac_dtm_to_drawing(&str_doc, &dtm);
        }
    }
    let _ = (&dtm, path);
    Err("Surpac .dtm requires its companion .str file in the same folder (or use surpac_dtm_to_drawing)".into())
}

/// Export model-space polylines, points, and mesh vertices as a Surpac ASCII `.str` file.
///
/// Coordinates are written in Surpac's `String#, Y (Northing), X (Easting), Z (Elevation), Desc` order.
pub fn write_surpac_str(d: &Drawing) -> Vec<u8> {
    use std::fmt::Write;

    let (meshes, polylines, points) = super::extract_geometry(d);
    let mut out = String::new();
    let _ = writeln!(out, "CADCRAFT,2026-01-01,Exported from CADCraft,");
    let _ = writeln!(out, "0,0.000,0.000,0.000,0.000,0.000,0.000");

    let mut next_str_id = 1u32;
    for pl in &polylines {
        let sid = next_str_id;
        next_str_id = next_str_id.saturating_add(1);
        for p in &pl.points {
            let _ = writeln!(out, "{sid},{:.6},{:.6},{:.6},{}", p.y, p.x, p.z, pl.layer);
        }
        if pl.closed
            && let Some(first) = pl.points.first()
        {
            let _ = writeln!(out, "{sid},{:.6},{:.6},{:.6},{}", first.y, first.x, first.z, pl.layer);
        }
        let _ = writeln!(out, "0,0.000,0.000,0.000,");
    }

    for pt in &points {
        let sid = next_str_id;
        next_str_id = next_str_id.saturating_add(1);
        let _ = writeln!(out, "{sid},{:.6},{:.6},{:.6},{}", pt.position.y, pt.position.x, pt.position.z, pt.layer);
        let _ = writeln!(out, "0,0.000,0.000,0.000,");
    }

    for mesh in &meshes {
        let sid = next_str_id;
        next_str_id = next_str_id.saturating_add(1);
        for v in &mesh.vertices {
            let _ = writeln!(out, "{sid},{:.6},{:.6},{:.6},{}", v.y, v.x, v.z, mesh.layer);
        }
        let _ = writeln!(out, "0,0.000,0.000,0.000,");
    }

    let _ = writeln!(out, "0,0.000,0.000,0.000,END");
    out.into_bytes()
}

/// Export model-space triangulated meshes as a paired Surpac ASCII `(.dtm, .str)` tuple.
pub fn write_surpac_dtm_pair(d: &Drawing) -> (Vec<u8>, Vec<u8>) {
    use std::fmt::Write;

    let (meshes, _, _) = super::extract_geometry(d);
    let mut str_out = String::new();
    let _ = writeln!(str_out, "CADCRAFT,2026-01-01,Exported DTM vertices,");
    let _ = writeln!(str_out, "0,0.000,0.000,0.000,0.000,0.000,0.000");

    let mut dtm_out = String::new();
    let _ = writeln!(dtm_out, "CADCRAFT,2026-01-01,Exported DTM triangles,");

    let mut tri_id = 1usize;
    for (obj_idx, mesh) in meshes.iter().enumerate() {
        let sid = obj_idx + 1;
        for v in &mesh.vertices {
            let _ = writeln!(str_out, "{sid},{:.6},{:.6},{:.6},{}", v.y, v.x, v.z, mesh.layer);
        }
        let _ = writeln!(str_out, "0,0.000,0.000,0.000,");

        let _ = writeln!(dtm_out, "OBJECT,{sid}");
        let _ = writeln!(dtm_out, "TRISOLATION,{}", mesh.layer);
        for &[a, b, c] in &mesh.faces {
            let pa = (a as usize) + 1;
            let pb = (b as usize) + 1;
            let pc = (c as usize) + 1;
            let _ = writeln!(dtm_out, "{tri_id},{sid},{pa},{sid},{pb},{sid},{pc}");
            tri_id += 1;
        }
    }
    let _ = writeln!(str_out, "0,0.000,0.000,0.000,END");
    let _ = writeln!(dtm_out, "0,0,0,0,0,0,0");
    let _ = writeln!(dtm_out, "END");

    (dtm_out.into_bytes(), str_out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_surpac_str_and_dtm_export() {
        let mut d = Drawing::new_metric();
        super::super::add_polyface(
            &mut d,
            "TOPO_PIT",
            vec![Vec3::new(100.0, 200.0, 10.0), Vec3::new(110.0, 200.0, 12.0), Vec3::new(105.0, 210.0, 15.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let _ = d.add(
            &Space::Model,
            Common { layer: "CONTOUR_10".into(), ..Common::default() },
            EntityKind::Polyline3d(Polyline3d {
                points: vec![Vec3::new(0.0, 0.0, 10.0), Vec3::new(10.0, 0.0, 10.0), Vec3::new(10.0, 10.0, 10.0)],
                closed: true,
            }),
        );

        let str_bytes = write_surpac_str(&d);
        let re_str = read_surpac_str(&str_bytes).expect("re-read str");
        assert!(!re_str.model.is_empty());

        let (dtm_bytes, companion_str) = write_surpac_dtm_pair(&d);
        let parsed_str = parse_surpac_str(&companion_str).expect("parse companion str");
        let parsed_dtm = parse_surpac_dtm(&dtm_bytes).expect("parse dtm");
        let re_dtm = surpac_dtm_to_drawing(&parsed_str, &parsed_dtm).expect("combine dtm");
        assert_eq!(re_dtm.model.len(), 1);
    }

    #[test]
    fn parses_surpac_str_and_paired_dtm_into_3d_drawing() {
        let str_data = b"\
pit_bench,29-Dec-2026,TOPOGRAPHY,Bench 500
0
1, 100.0, 200.0, 500.0, crest, north
1, 100.0, 220.0, 500.0, crest, north
1, 120.0, 220.0, 505.0, crest, south
1, 120.0, 200.0, 505.0, crest, south
1, 100.0, 200.0, 500.0, crest, north
0, 0.0, 0.0, 0.0, END
";
        let str_doc = parse_surpac_str(str_data).unwrap();
        assert_eq!(str_doc.header.location, "pit_bench");
        assert_eq!(str_doc.segments.len(), 1);
        assert_eq!(str_doc.segments[0].points.len(), 5);
        // Note: Surpac Y=100, X=200 -> Vec3(200, 100, 500)
        assert!(str_doc.segments[0].points[0].pos.near(Vec3::new(200.0, 100.0, 500.0), 1e-9));

        let d = surpac_str_to_drawing(&str_doc);
        assert_eq!(d.model.len(), 1);
        match &d.model.iter().next().unwrap().kind {
            EntityKind::Polyline3d(pl) => {
                assert!(pl.closed);
                assert_eq!(pl.points.len(), 4);
            }
            other => panic!("expected closed Polyline3d, got {other:?}"),
        }

        let dtm_data = b"\
pit_bench,29-Dec-2026,SURFACE,Main
1, 1, 1, 1, 2, 1, 3
2, 1, 1, 1, 3, 1, 4
0, 0, 0, 0, 0, 0, 0, END
";
        let dtm_doc = parse_surpac_dtm(dtm_data).unwrap();
        assert_eq!(dtm_doc.triangles.len(), 2);
        let d_mesh = surpac_dtm_to_drawing(&str_doc, &dtm_doc).unwrap();
        assert_eq!(d_mesh.model.len(), 1);
        assert!(matches!(d_mesh.model.iter().next().unwrap().kind, EntityKind::PolyfaceMesh(_)));
    }
}
