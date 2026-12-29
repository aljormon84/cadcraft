//! Datamine ASCII / CSV interchange reader (strings and paired `pt` + `tr` wireframes).
//!
//! Datamine exports tabular ASCII/CSV files with header columns such as:
//! - Strings: `PVALUE` (or `STRING`), `PTN` (or `SEQN`), `XP`, `YP`, `ZP`, plus optional domain fields.
//! - Wireframe points (`*pt.*`): `PID`, `XP`, `YP`, `ZP`, optional `GROUP`/`SURFACE`.
//! - Wireframe triangles (`*tr.*`): `PT1`, `PT2`, `PT3`, optional `TRIANGLE`, `GROUP`, `SURFACE`, `LINK`, `COLOUR`.

use std::collections::{BTreeMap, HashMap};
use std::path::Path;

use cadcraft_doc::{Common, Drawing, EntityKind, Point, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;

use super::{MAX_MINING_FACES, MAX_MINING_RECORDS, MAX_MINING_VERTICES, add_polyface, ensure_layer, sanitize_layer, xdata_from_json};

/// Detected Datamine ASCII table role.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum DatamineKind {
    Strings,
    WireframePoints,
    WireframeTriangles,
    Unknown,
}

/// Parsed Datamine tabular ASCII/CSV file.
#[derive(Debug, Clone, Serialize)]
pub struct DatamineTable {
    pub kind: DatamineKind,
    pub headers: Vec<String>,
    pub rows: Vec<Vec<String>>,
}

#[derive(Debug, Serialize)]
struct DatamineXdata<'a> {
    format: &'static str,
    kind: DatamineKind,
    columns: &'a [String],
    #[serde(skip_serializing_if = "Option::is_none")]
    group: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    attributes: Option<&'a BTreeMap<String, String>>,
}

fn split_row(line: &str, comma: bool) -> Vec<String> {
    if comma {
        line.split(',').map(|s| s.trim().trim_matches('"').to_string()).collect()
    } else {
        line.split_whitespace().map(|s| s.trim_matches('"').to_string()).collect()
    }
}

fn header_index(headers: &[String], candidates: &[&str]) -> Option<usize> {
    headers.iter().position(|h| candidates.iter().any(|c| h.eq_ignore_ascii_case(c)))
}

fn classify_headers(headers: &[String]) -> DatamineKind {
    let has_xyz = header_index(headers, &["XP", "X"]).is_some()
        && header_index(headers, &["YP", "Y"]).is_some()
        && header_index(headers, &["ZP", "Z"]).is_some();
    let has_pid = header_index(headers, &["PID", "PTID"]).is_some();
    let has_tri = header_index(headers, &["PT1", "PID1"]).is_some()
        && header_index(headers, &["PT2", "PID2"]).is_some()
        && header_index(headers, &["PT3", "PID3"]).is_some();
    let has_str = header_index(headers, &["PVALUE", "STRING", "STRNO"]).is_some();

    if has_tri {
        DatamineKind::WireframeTriangles
    } else if has_xyz && has_pid && !has_str {
        DatamineKind::WireframePoints
    } else if has_xyz && has_str {
        DatamineKind::Strings
    } else {
        DatamineKind::Unknown
    }
}

/// Returns `true` when `bytes` starts with a recognized Datamine ASCII/CSV header row.
pub fn is_datamine_ascii(bytes: &[u8]) -> bool {
    let Ok(text) = std::str::from_utf8(&bytes[..bytes.len().min(4096)]) else {
        return false;
    };
    let Some(first) = text.lines().map(str::trim).find(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('#')) else {
        return false;
    };
    let comma = first.contains(',');
    let headers = split_row(first, comma);
    classify_headers(&headers) != DatamineKind::Unknown
}

/// Parse a Datamine ASCII/CSV table preserving all headers and row values.
pub fn parse_datamine_table(bytes: &[u8]) -> Result<DatamineTable, String> {
    let text = String::from_utf8_lossy(bytes);
    let mut lines = text.lines().map(str::trim).filter(|l| !l.is_empty() && !l.starts_with('!') && !l.starts_with('#'));
    let first = lines.next().ok_or_else(|| "empty Datamine ASCII file".to_string())?;
    let comma = first.contains(',');
    let headers = split_row(first, comma);
    let kind = classify_headers(&headers);
    if kind == DatamineKind::Unknown {
        return Err("unrecognized Datamine column headers".to_string());
    }

    let mut rows = Vec::new();
    for line in lines {
        if rows.len() >= MAX_MINING_RECORDS {
            return Err(format!("Datamine table exceeds maximum record count ({MAX_MINING_RECORDS})"));
        }
        let cols = split_row(line, comma);
        if cols.len() >= 3 {
            rows.push(cols);
        }
    }

    Ok(DatamineTable { kind, headers, rows })
}

fn parse_f64_col(row: &[String], idx: usize) -> Option<f64> {
    let v = row.get(idx)?.parse::<f64>().ok()?;
    v.is_finite().then_some(v)
}

/// Convert a Datamine strings table (`PVALUE`/`STRING`, `XP`, `YP`, `ZP`) to a CADCraft [`Drawing`].
pub fn datamine_strings_to_drawing(table: &DatamineTable) -> Drawing {
    let mut d = Drawing::new_metric();
    let (Some(ix), Some(iy), Some(iz)) = (
        header_index(&table.headers, &["XP", "X"]),
        header_index(&table.headers, &["YP", "Y"]),
        header_index(&table.headers, &["ZP", "Z"]),
    ) else {
        return d;
    };
    let istr = header_index(&table.headers, &["PVALUE", "STRING", "STRNO"]);

    let mut groups: BTreeMap<String, (Vec<Vec3>, BTreeMap<String, String>)> = BTreeMap::new();
    for row in &table.rows {
        let (Some(x), Some(y), Some(z)) = (parse_f64_col(row, ix), parse_f64_col(row, iy), parse_f64_col(row, iz)) else {
            continue;
        };
        let key = istr.and_then(|i| row.get(i)).map(String::as_str).unwrap_or("0").to_string();
        let entry = groups.entry(key).or_insert_with(|| (Vec::new(), BTreeMap::new()));
        if entry.0.is_empty() {
            for (ci, col_name) in table.headers.iter().enumerate() {
                if ci != ix && ci != iy && ci != iz && Some(ci) != istr
                    && let Some(val) = row.get(ci)
                    && !val.is_empty()
                {
                    entry.1.insert(col_name.clone(), val.clone());
                }
            }
        }
        entry.0.push(Vec3::new(x, y, z));
    }

    for (str_id, (mut pts, attrs)) in groups {
        let layer = sanitize_layer(&format!("DATAMINE_STR_{str_id}"), "DATAMINE_STR");
        ensure_layer(&mut d, &layer);
        let xdata = xdata_from_json(
            "CADCRAFT_DATAMINE",
            &DatamineXdata {
                format: "datamine_strings",
                kind: table.kind,
                columns: &table.headers,
                group: Some(&str_id),
                attributes: (!attrs.is_empty()).then_some(&attrs),
            },
        );
        if pts.len() == 1 {
            let _ = d.add(&Space::Model, Common { layer, xdata, ..Common::default() }, EntityKind::Point(Point { p: pts[0], angle: 0.0 }));
        } else if pts.len() >= 2 {
            let mut closed = false;
            if pts.len() >= 3
                && let (Some(first), Some(last)) = (pts.first(), pts.last())
                && (*first - *last).len() <= 1e-6
            {
                closed = true;
                pts.pop();
            }
            let _ = d.add(
                &Space::Model,
                Common { layer, xdata, ..Common::default() },
                EntityKind::Polyline3d(Polyline3d { points: pts, closed }),
            );
        }
    }
    d
}

/// Convert a Datamine wireframe points table (`PID`, `XP`, `YP`, `ZP`) into point entities.
pub fn datamine_points_to_drawing(table: &DatamineTable) -> Drawing {
    let mut d = Drawing::new_metric();
    let (Some(ix), Some(iy), Some(iz)) = (
        header_index(&table.headers, &["XP", "X"]),
        header_index(&table.headers, &["YP", "Y"]),
        header_index(&table.headers, &["ZP", "Z"]),
    ) else {
        return d;
    };
    let layer = "DATAMINE_POINTS";
    ensure_layer(&mut d, layer);
    let xdata = xdata_from_json(
        "CADCRAFT_DATAMINE",
        &DatamineXdata { format: "datamine_points", kind: table.kind, columns: &table.headers, group: None, attributes: None },
    );
    for (idx, row) in table.rows.iter().enumerate() {
        let (Some(x), Some(y), Some(z)) = (parse_f64_col(row, ix), parse_f64_col(row, iy), parse_f64_col(row, iz)) else {
            continue;
        };
        let xd = if idx == 0 { xdata.clone() } else { Vec::new() };
        let _ = d.add(
            &Space::Model,
            Common { layer: layer.to_string(), xdata: xd, ..Common::default() },
            EntityKind::Point(Point { p: Vec3::new(x, y, z), angle: 0.0 }),
        );
    }
    d
}

/// Combine paired Datamine wireframe `pt` and `tr` tables into `PolyfaceMesh` entities grouped by surface.
pub fn datamine_wireframe_to_drawing(pts_table: &DatamineTable, tris_table: &DatamineTable) -> Result<Drawing, String> {
    let (Some(ipid), Some(ix), Some(iy), Some(iz)) = (
        header_index(&pts_table.headers, &["PID", "PTID"]),
        header_index(&pts_table.headers, &["XP", "X"]),
        header_index(&pts_table.headers, &["YP", "Y"]),
        header_index(&pts_table.headers, &["ZP", "Z"]),
    ) else {
        return Err("Datamine points table missing PID/XP/YP/ZP columns".to_string());
    };
    let (Some(ip1), Some(ip2), Some(ip3)) = (
        header_index(&tris_table.headers, &["PT1", "PID1"]),
        header_index(&tris_table.headers, &["PT2", "PID2"]),
        header_index(&tris_table.headers, &["PT3", "PID3"]),
    ) else {
        return Err("Datamine triangles table missing PT1/PT2/PT3 columns".to_string());
    };
    let igroup = header_index(&tris_table.headers, &["GROUP", "SURFACE", "LINK"]);

    let mut pid_to_idx: HashMap<String, u32> = HashMap::new();
    let mut vertices: Vec<Vec3> = Vec::new();
    for row in &pts_table.rows {
        if vertices.len() >= MAX_MINING_VERTICES {
            return Err(format!("Datamine wireframe exceeds maximum vertex count ({MAX_MINING_VERTICES})"));
        }
        let Some(pid) = row.get(ipid) else {
            continue;
        };
        let (Some(x), Some(y), Some(z)) = (parse_f64_col(row, ix), parse_f64_col(row, iy), parse_f64_col(row, iz)) else {
            continue;
        };
        if let Ok(idx) = u32::try_from(vertices.len()) {
            pid_to_idx.insert(pid.clone(), idx);
            vertices.push(Vec3::new(x, y, z));
        }
    }

    let mut grouped_faces: BTreeMap<String, Vec<[u32; 3]>> = BTreeMap::new();
    let mut total_faces = 0usize;
    for row in &tris_table.rows {
        let (Some(p1), Some(p2), Some(p3)) = (row.get(ip1), row.get(ip2), row.get(ip3)) else {
            continue;
        };
        let (Some(&a), Some(&b), Some(&c)) = (pid_to_idx.get(p1), pid_to_idx.get(p2), pid_to_idx.get(p3)) else {
            continue;
        };
        if a == b || b == c || a == c {
            continue;
        }
        total_faces += 1;
        if total_faces > MAX_MINING_FACES {
            return Err(format!("Datamine wireframe exceeds maximum face count ({MAX_MINING_FACES})"));
        }
        let group = igroup.and_then(|i| row.get(i)).map(String::as_str).unwrap_or("WIREFRAME").to_string();
        grouped_faces.entry(group).or_default().push([a, b, c]);
    }

    let mut d = Drawing::new_metric();
    for (group, faces) in grouped_faces {
        let layer = sanitize_layer(&format!("DATAMINE_WF_{group}"), "DATAMINE_WF");
        let xdata = xdata_from_json(
            "CADCRAFT_DATAMINE",
            &DatamineXdata {
                format: "datamine_wireframe",
                kind: DatamineKind::WireframeTriangles,
                columns: &tris_table.headers,
                group: Some(&group),
                attributes: None,
            },
        );
        add_polyface(&mut d, &layer, vertices.clone(), &faces, xdata);
    }
    Ok(d)
}

/// Companion points path heuristic for Datamine `*tr.*` files (e.g. `ore_tr.csv` -> `ore_pt.csv`).
#[cfg(not(target_arch = "wasm32"))]
fn find_companion_pt(path: &Path) -> Option<Vec<u8>> {
    let stem = path.file_stem()?.to_string_lossy();
    let ext = path.extension()?.to_string_lossy();
    let parent = path.parent()?;
    let lower = stem.to_ascii_lowercase();
    let candidate_stem = if lower.ends_with("tr") {
        format!("{}pt", &stem[..stem.len() - 2])
    } else if lower.ends_with("_tri") {
        format!("{}_pt", &stem[..stem.len() - 4])
    } else {
        return None;
    };
    let candidate = parent.join(format!("{candidate_stem}.{ext}"));
    std::fs::read(&candidate).ok()
}

/// High-level entry point: reads a Datamine ASCII/CSV file (auto-loading companion `pt` on native).
pub fn read_datamine(bytes: &[u8], path: &Path) -> Result<Drawing, String> {
    let table = parse_datamine_table(bytes)?;
    match table.kind {
        DatamineKind::Strings => Ok(datamine_strings_to_drawing(&table)),
        DatamineKind::WireframePoints => Ok(datamine_points_to_drawing(&table)),
        DatamineKind::WireframeTriangles => {
            #[cfg(not(target_arch = "wasm32"))]
            if let Some(pt_bytes) = find_companion_pt(path)
                && let Ok(pt_table) = parse_datamine_table(&pt_bytes)
            {
                return datamine_wireframe_to_drawing(&pt_table, &table);
            }
            let _ = path;
            Err("Datamine triangle table requires its companion points (*pt) file in the same directory".to_string())
        }
        DatamineKind::Unknown => Err("unrecognized Datamine ASCII/CSV schema".to_string()),
    }
}

/// Export model-space polylines and points as a Datamine ASCII/CSV strings table (`PVALUE,PTN,XP,YP,ZP,LAYER`).
pub fn write_datamine_strings_csv(d: &Drawing) -> Vec<u8> {
    use std::fmt::Write;

    let (_, polylines, points) = super::extract_geometry(d);
    let mut out = String::from("PVALUE,PTN,XP,YP,ZP,LAYER\n");
    let mut pvalue = 1u32;

    for pl in &polylines {
        let mut ptn = 1u32;
        for p in &pl.points {
            let _ = writeln!(out, "{pvalue},{ptn},{:.6},{:.6},{:.6},{}", p.x, p.y, p.z, pl.layer);
            ptn = ptn.saturating_add(1);
        }
        if pl.closed
            && let Some(first) = pl.points.first()
        {
            let _ = writeln!(out, "{pvalue},{ptn},{:.6},{:.6},{:.6},{}", first.x, first.y, first.z, pl.layer);
        }
        pvalue = pvalue.saturating_add(1);
    }

    for pt in &points {
        let _ = writeln!(out, "{pvalue},1,{:.6},{:.6},{:.6},{}", pt.position.x, pt.position.y, pt.position.z, pt.layer);
        pvalue = pvalue.saturating_add(1);
    }

    out.into_bytes()
}

/// Export model-space triangulated meshes as a Datamine wireframe `(pt_csv, tr_csv)` pair.
pub fn write_datamine_wireframe_csv(d: &Drawing) -> (Vec<u8>, Vec<u8>) {
    use std::fmt::Write;

    let (meshes, _, _) = super::extract_geometry(d);
    let mut pt_out = String::from("PID,XP,YP,ZP,SURFACE\n");
    let mut tr_out = String::from("TRIANGLE,PT1,PT2,PT3,SURFACE\n");
    let mut pid = 1u32;
    let mut tri_id = 1u32;

    for mesh in &meshes {
        let base = pid;
        for v in &mesh.vertices {
            let _ = writeln!(pt_out, "{pid},{:.6},{:.6},{:.6},{}", v.x, v.y, v.z, mesh.layer);
            pid = pid.saturating_add(1);
        }
        for &[a, b, c] in &mesh.faces {
            let _ = writeln!(tr_out, "{tri_id},{},{},{},{}", base + a, base + b, base + c, mesh.layer);
            tri_id = tri_id.saturating_add(1);
        }
    }

    (pt_out.into_bytes(), tr_out.into_bytes())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrips_datamine_strings_and_wireframe_csv() {
        let mut d = Drawing::new_metric();
        let _ = d.add(
            &Space::Model,
            Common { layer: "CONTOUR_100".into(), ..Common::default() },
            EntityKind::Polyline3d(Polyline3d {
                points: vec![Vec3::new(0.0, 0.0, 100.0), Vec3::new(5.0, 0.0, 100.0), Vec3::new(5.0, 5.0, 100.0)],
                closed: false,
            }),
        );
        super::super::add_polyface(
            &mut d,
            "TOPO",
            vec![Vec3::new(0.0, 0.0, 0.0), Vec3::new(10.0, 0.0, 0.0), Vec3::new(0.0, 10.0, 5.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let csv = write_datamine_strings_csv(&d);
        assert!(is_datamine_ascii(&csv));
        let re_str = datamine_strings_to_drawing(&parse_datamine_table(&csv).expect("parse csv"));
        assert_eq!(re_str.model.len(), 1);

        let (pt_csv, tr_csv) = write_datamine_wireframe_csv(&d);
        let pts = parse_datamine_table(&pt_csv).expect("parse pt");
        let tris = parse_datamine_table(&tr_csv).expect("parse tr");
        let re_wf = datamine_wireframe_to_drawing(&pts, &tris).expect("recombine wf");
        assert_eq!(re_wf.model.len(), 1);
    }

    #[test]
    fn parses_datamine_strings_and_paired_wireframe() {
        let str_csv = b"PVALUE,PTN,XP,YP,ZP,ROCK\n1,1,100,200,50,ORE\n1,2,110,200,50,ORE\n1,3,110,210,50,ORE\n1,4,100,200,50,ORE\n";
        assert!(is_datamine_ascii(str_csv));
        let tbl = parse_datamine_table(str_csv).expect("parse strings");
        assert_eq!(tbl.kind, DatamineKind::Strings);
        let d = datamine_strings_to_drawing(&tbl);
        assert_eq!(d.model.len(), 1);
        match &d.model.iter().next().expect("entity").kind {
            EntityKind::Polyline3d(pl) => {
                assert!(pl.closed);
                assert_eq!(pl.points.len(), 3);
            }
            other => panic!("expected Polyline3d, got {other:?}"),
        }

        let pt_csv = b"PID,XP,YP,ZP\n10,0,0,0\n20,10,0,0\n30,0,10,5\n";
        let tr_csv = b"TRIANGLE,PT1,PT2,PT3,SURFACE\n1,10,20,30,PIT_WALL\n";
        let pts = parse_datamine_table(pt_csv).expect("parse pt");
        let tris = parse_datamine_table(tr_csv).expect("parse tr");
        assert_eq!(pts.kind, DatamineKind::WireframePoints);
        assert_eq!(tris.kind, DatamineKind::WireframeTriangles);
        let wf = datamine_wireframe_to_drawing(&pts, &tris).expect("combine wireframe");
        assert_eq!(wf.model.len(), 1);
        match &wf.model.iter().next().expect("entity").kind {
            EntityKind::PolyfaceMesh(pm) => {
                assert_eq!(pm.vertices.len(), 3);
                assert_eq!(pm.faces.len(), 1);
                assert_eq!(pm.faces[0], [1, 2, 3, 0]);
            }
            other => panic!("expected PolyfaceMesh, got {other:?}"),
        }
    }
}
