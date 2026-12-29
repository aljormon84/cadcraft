//! LandXML 1.2 reader (`.xml` / `.landxml`) for TIN surfaces, `<CgPoints>`, and `<Breaklines>`.
//!
//! Per the LandXML 1.2 specification, point coordinates in `<P>`, `<CgPoint>`, and `<PntList3D>`
//! are ordered as **Northing Easting Elevation** (`Y X Z`), which this converter maps into
//! CADCraft Cartesian `(Easting, Northing, Elevation) = (X, Y, Z)`.

use std::collections::HashMap;

use cadcraft_doc::{Common, Drawing, EntityKind, Point, Polyline3d, Space};
use cadcraft_geom::Vec3;
use serde::Serialize;

use super::{MAX_MINING_FACES, MAX_MINING_RECORDS, MAX_MINING_VERTICES, add_polyface, ensure_layer, sanitize_layer, xdata_from_json};

/// A LandXML `<Surface>` containing TIN vertices and faces.
#[derive(Debug, Clone, Serialize)]
pub struct LandXmlSurface {
    pub name: String,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
}

/// A LandXML `<CgPoint>`.
#[derive(Debug, Clone, Serialize)]
pub struct LandXmlCgPoint {
    pub name: String,
    pub position: Vec3,
}

/// A LandXML `<Breakline>` / `<PntList3D>`.
#[derive(Debug, Clone, Serialize)]
pub struct LandXmlBreakline {
    pub name: String,
    pub vertices: Vec<Vec3>,
}

/// A LandXML `<Contour elev="...">` curve (`<PntList2D>` or `<PntList3D>`).
#[derive(Debug, Clone, Serialize)]
pub struct LandXmlContour {
    pub elev: f64,
    pub vertices: Vec<Vec3>,
}

/// Parsed LandXML document preserving surfaces, COGO points, breaklines, contours, and unit metadata.
#[derive(Debug, Clone, Serialize)]
pub struct LandXmlDocument {
    pub units: Option<String>,
    pub surfaces: Vec<LandXmlSurface>,
    pub cg_points: Vec<LandXmlCgPoint>,
    pub breaklines: Vec<LandXmlBreakline>,
    pub contours: Vec<LandXmlContour>,
}

#[derive(Debug, Serialize)]
struct LandXmlXdata<'a> {
    format: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    units: Option<&'a str>,
    name: &'a str,
}

/// Returns `true` if `bytes` appears to be a LandXML document.
pub fn is_landxml(bytes: &[u8]) -> bool {
    let head = String::from_utf8_lossy(&bytes[..bytes.len().min(2048)]);
    head.contains("<LandXML")
}

/// Extract an XML attribute value (`name="..."` or `name='...'`) from an opening tag header.
fn xml_attr<'a>(tag_header: &'a str, attr: &str) -> Option<&'a str> {
    for quote in ['"', '\''] {
        let needle = format!("{attr}={quote}");
        if let Some(pos) = tag_header.find(&needle) {
            let rest = &tag_header[pos + needle.len()..];
            if let Some(end) = rest.find(quote) {
                return Some(&rest[..end]);
            }
        }
    }
    None
}

/// Collect all non-nested `<tag ...>body</tag>` blocks in `xml`.
fn collect_blocks<'a>(xml: &'a str, tag: &str) -> Vec<(&'a str, &'a str)> {
    let open = format!("<{tag}");
    let close = format!("</{tag}>");
    let mut out = Vec::new();
    let mut cursor = 0usize;
    while let Some(rel_start) = xml[cursor..].find(&open) {
        let start = cursor + rel_start;
        let after_tag = start + open.len();
        // Ensure tag name boundary (whitespace, '>' or '/')
        let next_ch = xml.as_bytes().get(after_tag).copied();
        if !matches!(next_ch, Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            cursor = after_tag;
            continue;
        }
        let Some(rel_gt) = xml[after_tag..].find('>') else {
            break;
        };
        let gt = after_tag + rel_gt;
        let header = &xml[after_tag..gt];
        if header.trim_end().ends_with('/') {
            cursor = gt + 1;
            continue;
        }
        let body_start = gt + 1;
        let Some(rel_close) = xml[body_start..].find(&close) else {
            break;
        };
        let body_end = body_start + rel_close;
        out.push((header, &xml[body_start..body_end]));
        cursor = body_end + close.len();
    }
    out
}

fn parse_nez_triplet(text: &str) -> Option<Vec3> {
    let mut it = text.split_whitespace();
    let n = it.next()?.parse::<f64>().ok()?;
    let e = it.next()?.parse::<f64>().ok()?;
    let z = it.next().and_then(|s| s.parse::<f64>().ok()).unwrap_or(0.0);
    if n.is_finite() && e.is_finite() && z.is_finite() {
        Some(Vec3::new(e, n, z))
    } else {
        None
    }
}

fn parse_surface(header: &str, body: &str, index: usize) -> Result<LandXmlSurface, String> {
    let name = xml_attr(header, "name").map(str::to_string).unwrap_or_else(|| format!("SURFACE_{}", index + 1));
    let mut vertices = Vec::new();
    let mut id_map: HashMap<String, u32> = HashMap::new();

    for (p_hdr, p_body) in collect_blocks(body, "P") {
        if vertices.len() >= MAX_MINING_VERTICES {
            return Err(format!("LandXML surface exceeds maximum vertex count ({MAX_MINING_VERTICES})"));
        }
        let Some(pt) = parse_nez_triplet(p_body) else {
            continue;
        };
        let Ok(vidx) = u32::try_from(vertices.len()) else {
            continue;
        };
        if let Some(id) = xml_attr(p_hdr, "id") {
            id_map.insert(id.to_string(), vidx);
        }
        vertices.push(pt);
    }

    let mut faces = Vec::new();
    for (f_hdr, f_body) in collect_blocks(body, "F") {
        if xml_attr(f_hdr, "i") == Some("1") {
            // LandXML `i="1"` marks an invisible/excluded face.
            continue;
        }
        if faces.len() >= MAX_MINING_FACES {
            return Err(format!("LandXML surface exceeds maximum face count ({MAX_MINING_FACES})"));
        }
        let tokens: Vec<&str> = f_body.split_whitespace().collect();
        if tokens.len() < 3 {
            continue;
        }
        let resolve = |tok: &str| -> Option<u32> {
            if let Some(&idx) = id_map.get(tok) {
                return Some(idx);
            }
            let one_based = tok.parse::<u32>().ok()?;
            let zero_based = one_based.checked_sub(1)?;
            ((zero_based as usize) < vertices.len()).then_some(zero_based)
        };
        let (Some(a), Some(b), Some(c)) = (resolve(tokens[0]), resolve(tokens[1]), resolve(tokens[2])) else {
            continue;
        };
        if a != b && b != c && a != c {
            faces.push([a, b, c]);
        }
    }

    Ok(LandXmlSurface { name, vertices, faces })
}

/// Return the attribute header of the first `<tag ...>` (including self-closing `<tag .../>`).
fn first_tag_header<'a>(xml: &'a str, tag: &str) -> Option<&'a str> {
    let open = format!("<{tag}");
    let mut cursor = 0usize;
    while let Some(rel_start) = xml[cursor..].find(&open) {
        let after_tag = cursor + rel_start + open.len();
        if !matches!(xml.as_bytes().get(after_tag).copied(), Some(b' ' | b'\t' | b'\r' | b'\n' | b'>' | b'/')) {
            cursor = after_tag;
            continue;
        }
        let rel_gt = xml[after_tag..].find('>')?;
        return Some(&xml[after_tag..after_tag + rel_gt]);
    }
    None
}

/// Parse a LandXML 1.2 document.
pub fn parse_landxml(bytes: &[u8]) -> Result<LandXmlDocument, String> {
    let text = String::from_utf8_lossy(bytes);
    if !text.contains("<LandXML") {
        return Err("file is not a LandXML document".to_string());
    }

    let units = first_tag_header(&text, "Metric")
        .and_then(|h| xml_attr(h, "linearUnit").map(str::to_string))
        .or_else(|| first_tag_header(&text, "Imperial").and_then(|h| xml_attr(h, "linearUnit").map(str::to_string)));

    let mut surfaces = Vec::new();
    for (idx, (hdr, body)) in collect_blocks(&text, "Surface").into_iter().enumerate() {
        let surf = parse_surface(hdr, body, idx)?;
        if !surf.vertices.is_empty() && !surf.faces.is_empty() {
            surfaces.push(surf);
        }
    }

    let mut cg_points = Vec::new();
    for (hdr, body) in collect_blocks(&text, "CgPoint") {
        if cg_points.len() >= MAX_MINING_RECORDS {
            return Err(format!("LandXML exceeds maximum CgPoint count ({MAX_MINING_RECORDS})"));
        }
        if let Some(pos) = parse_nez_triplet(body) {
            let name = xml_attr(hdr, "name").unwrap_or("").to_string();
            cg_points.push(LandXmlCgPoint { name, position: pos });
        }
    }

    let mut breaklines = Vec::new();
    for (idx, (hdr, body)) in collect_blocks(&text, "Breakline").into_iter().enumerate() {
        let name = xml_attr(hdr, "name").map(str::to_string).unwrap_or_else(|| format!("BREAKLINE_{}", idx + 1));
        for (_, plist) in collect_blocks(body, "PntList3D") {
            let nums: Vec<f64> = plist.split_whitespace().filter_map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite())).collect();
            let mut verts = Vec::with_capacity(nums.len() / 3);
            for chunk in nums.as_chunks::<3>().0 {
                verts.push(Vec3::new(chunk[1], chunk[0], chunk[2]));
            }
            if verts.len() >= 2 {
                breaklines.push(LandXmlBreakline { name: name.clone(), vertices: verts });
            }
        }
    }

    let mut contours = Vec::new();
    for (hdr, body) in collect_blocks(&text, "Contour") {
        if contours.len() >= MAX_MINING_RECORDS {
            return Err(format!("LandXML exceeds maximum Contour count ({MAX_MINING_RECORDS})"));
        }
        let elev = xml_attr(hdr, "elev").and_then(|s| s.parse::<f64>().ok()).filter(|v| v.is_finite()).unwrap_or(0.0);
        for (_, plist) in collect_blocks(body, "PntList2D") {
            let nums: Vec<f64> = plist.split_whitespace().filter_map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite())).collect();
            let mut verts = Vec::with_capacity(nums.len() / 2);
            for chunk in nums.as_chunks::<2>().0 {
                verts.push(Vec3::new(chunk[1], chunk[0], elev));
            }
            if verts.len() >= 2 {
                contours.push(LandXmlContour { elev, vertices: verts });
            }
        }
        for (_, plist) in collect_blocks(body, "PntList3D") {
            let nums: Vec<f64> = plist.split_whitespace().filter_map(|t| t.parse::<f64>().ok().filter(|v| v.is_finite())).collect();
            let mut verts = Vec::with_capacity(nums.len() / 3);
            for chunk in nums.as_chunks::<3>().0 {
                verts.push(Vec3::new(chunk[1], chunk[0], chunk[2]));
            }
            if verts.len() >= 2 {
                contours.push(LandXmlContour { elev, vertices: verts });
            }
        }
    }

    Ok(LandXmlDocument { units, surfaces, cg_points, breaklines, contours })
}

/// Convert a parsed [`LandXmlDocument`] into a native CADCraft [`Drawing`].
pub fn landxml_to_drawing(doc: &LandXmlDocument) -> Drawing {
    let mut d = Drawing::new_metric();
    for surf in &doc.surfaces {
        let layer = sanitize_layer(&surf.name, "LANDXML_SURFACE");
        let xdata = xdata_from_json(
            "CADCRAFT_LANDXML",
            &LandXmlXdata { format: "landxml_surface", units: doc.units.as_deref(), name: &surf.name },
        );
        add_polyface(&mut d, &layer, surf.vertices.clone(), &surf.faces, xdata);
    }

    if !doc.cg_points.is_empty() {
        let layer = "LANDXML_POINTS";
        ensure_layer(&mut d, layer);
        for pt in &doc.cg_points {
            let xdata = if pt.name.is_empty() {
                Vec::new()
            } else {
                xdata_from_json(
                    "CADCRAFT_LANDXML",
                    &LandXmlXdata { format: "landxml_cgpoint", units: doc.units.as_deref(), name: &pt.name },
                )
            };
            let _ = d.add(
                &Space::Model,
                Common { layer: layer.to_string(), xdata, ..Common::default() },
                EntityKind::Point(Point { p: pt.position, angle: 0.0 }),
            );
        }
    }

    if !doc.breaklines.is_empty() {
        let layer = "LANDXML_BREAKLINES";
        ensure_layer(&mut d, layer);
        for bl in &doc.breaklines {
            let xdata = xdata_from_json(
                "CADCRAFT_LANDXML",
                &LandXmlXdata { format: "landxml_breakline", units: doc.units.as_deref(), name: &bl.name },
            );
            let _ = d.add(
                &Space::Model,
                Common { layer: layer.to_string(), xdata, ..Common::default() },
                EntityKind::Polyline3d(Polyline3d { points: bl.vertices.clone(), closed: false }),
            );
        }
    }

    if !doc.contours.is_empty() {
        let layer = "LANDXML_CONTOURS";
        ensure_layer(&mut d, layer);
        for ctr in &doc.contours {
            let label = format!("ELEV_{:.3}", ctr.elev);
            let xdata = xdata_from_json(
                "CADCRAFT_LANDXML",
                &LandXmlXdata { format: "landxml_contour", units: doc.units.as_deref(), name: &label },
            );
            let mut pts = ctr.vertices.clone();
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
                Common { layer: layer.to_string(), xdata, ..Common::default() },
                EntityKind::Polyline3d(Polyline3d { points: pts, closed }),
            );
        }
    }

    d
}

/// High-level entry point: parse and convert a LandXML 1.2 file into a [`Drawing`].
pub fn read_landxml(bytes: &[u8]) -> Result<Drawing, String> {
    let doc = parse_landxml(bytes)?;
    Ok(landxml_to_drawing(&doc))
}

fn xml_escape(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

/// Export model-space surfaces (`PolyfaceMesh`/`Face3d`), `Point`s, contours, and breaklines to LandXML 1.2.
///
/// Coordinates are written in LandXML's **Northing Easting Elevation** (`N E Z`) convention.
pub fn write_landxml(d: &Drawing) -> Vec<u8> {
    use std::fmt::Write;

    let (meshes, polylines, points) = super::extract_geometry(d);
    let mut out = String::new();
    let _ = writeln!(out, "<?xml version=\"1.0\" encoding=\"UTF-8\"?>");
    let _ = writeln!(
        out,
        "<LandXML xmlns=\"http://www.landxml.org/schema/LandXML-1.2\" version=\"1.2\" date=\"2026-01-01\" time=\"00:00:00\">"
    );
    let _ = writeln!(out, "  <Units><Metric linearUnit=\"meter\" areaUnit=\"squareMeter\" volumeUnit=\"cubicMeter\"/></Units>");

    if !points.is_empty() {
        let _ = writeln!(out, "  <CgPoints>");
        for (idx, pt) in points.iter().enumerate() {
            let _ = writeln!(
                out,
                "    <CgPoint name=\"P{}\">{:.6} {:.6} {:.6}</CgPoint>",
                idx + 1,
                pt.position.y,
                pt.position.x,
                pt.position.z
            );
        }
        let _ = writeln!(out, "  </CgPoints>");
    }

    let mut contour_lines = Vec::new();
    let mut breakline_lines = Vec::new();
    for pl in &polylines {
        let is_contour_layer = pl.layer.to_ascii_uppercase().contains("CONTOUR");
        let const_z = pl.points.first().map(|p0| pl.points.iter().all(|p| (p.z - p0.z).abs() <= 1e-6)).unwrap_or(false);
        if is_contour_layer && const_z {
            contour_lines.push(pl);
        } else {
            breakline_lines.push(pl);
        }
    }

    if !meshes.is_empty() || !contour_lines.is_empty() || !breakline_lines.is_empty() {
        let _ = writeln!(out, "  <Surfaces>");
        if meshes.is_empty() {
            let _ = writeln!(out, "    <Surface name=\"CADCRAFT_SURFACE\">");
            let _ = writeln!(out, "      <Definition surfType=\"TIN\">");
            write_landxml_contours_and_breaklines(&mut out, &contour_lines, &breakline_lines);
            let _ = writeln!(out, "      </Definition>");
            let _ = writeln!(out, "    </Surface>");
        } else {
            for (idx, mesh) in meshes.iter().enumerate() {
                let sname = xml_escape(&mesh.layer);
                let _ = writeln!(out, "    <Surface name=\"{sname}\">");
                let _ = writeln!(out, "      <Definition surfType=\"TIN\">");
                let _ = writeln!(out, "        <Pnts>");
                for (vi, v) in mesh.vertices.iter().enumerate() {
                    let _ = writeln!(out, "          <P id=\"{}\">{:.6} {:.6} {:.6}</P>", vi + 1, v.y, v.x, v.z);
                }
                let _ = writeln!(out, "        </Pnts>");
                let _ = writeln!(out, "        <Faces>");
                for &[a, b, c] in &mesh.faces {
                    let _ = writeln!(out, "          <F>{} {} {}</F>", a + 1, b + 1, c + 1);
                }
                let _ = writeln!(out, "        </Faces>");
                if idx == 0 {
                    write_landxml_contours_and_breaklines(&mut out, &contour_lines, &breakline_lines);
                }
                let _ = writeln!(out, "      </Definition>");
                let _ = writeln!(out, "    </Surface>");
            }
        }
        let _ = writeln!(out, "  </Surfaces>");
    }

    let _ = writeln!(out, "</LandXML>");
    out.into_bytes()
}

fn write_landxml_contours_and_breaklines(
    out: &mut String,
    contour_lines: &[&super::ExtractedPolyline],
    breakline_lines: &[&super::ExtractedPolyline],
) {
    use std::fmt::Write;
    if !contour_lines.is_empty() {
        let _ = writeln!(out, "        <Contours>");
        for pl in contour_lines {
            let elev = pl.points.first().map(|p| p.z).unwrap_or(0.0);
            let _ = write!(out, "          <Contour elev=\"{elev:.6}\"><PntList2D>");
            for (i, p) in pl.points.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{:.6} {:.6}", p.y, p.x);
            }
            if pl.closed
                && let Some(first) = pl.points.first()
            {
                let _ = write!(out, " {:.6} {:.6}", first.y, first.x);
            }
            let _ = writeln!(out, "</PntList2D></Contour>");
        }
        let _ = writeln!(out, "        </Contours>");
    }
    if !breakline_lines.is_empty() {
        let _ = writeln!(out, "        <Breaklines>");
        for (bi, pl) in breakline_lines.iter().enumerate() {
            let bname = xml_escape(&format!("{}_{}", pl.layer, bi + 1));
            let _ = write!(out, "          <Breakline name=\"{bname}\"><PntList3D>");
            for (i, p) in pl.points.iter().enumerate() {
                if i > 0 {
                    out.push(' ');
                }
                let _ = write!(out, "{:.6} {:.6} {:.6}", p.y, p.x, p.z);
            }
            let _ = writeln!(out, "</PntList3D></Breakline>");
        }
        let _ = writeln!(out, "        </Breaklines>");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_landxml_surface_cgpoints_and_breaklines() {
        let sample = br#"<?xml version="1.0"?>
<LandXML xmlns="http://www.landxml.org/schema/LandXML-1.2" version="1.2">
  <Units><Metric linearUnit="meter"/></Units>
  <CgPoints><CgPoint name="BM1">2000.0 1000.0 150.5</CgPoint></CgPoints>
  <Surfaces>
    <Surface name="TOPO_PIT">
      <Definition surfType="TIN">
        <Pnts>
          <P id="10">200.0 100.0 50.0</P>
          <P id="20">200.0 110.0 52.0</P>
          <P id="30">210.0 105.0 55.0</P>
        </Pnts>
        <Faces>
          <F>10 20 30</F>
          <F i="1">10 30 20</F>
        </Faces>
        <Breaklines>
          <Breakline name="CREST_1">
            <PntList3D>200.0 100.0 50.0 210.0 105.0 55.0</PntList3D>
          </Breakline>
        </Breaklines>
      </Definition>
    </Surface>
  </Surfaces>
</LandXML>"#;
        assert!(is_landxml(sample));
        let doc = parse_landxml(sample).expect("parse landxml");
        assert_eq!(doc.units.as_deref(), Some("meter"));
        assert_eq!(doc.surfaces.len(), 1);
        assert_eq!(doc.surfaces[0].vertices[0], Vec3::new(100.0, 200.0, 50.0));
        assert_eq!(doc.surfaces[0].faces.len(), 1);
        assert_eq!(doc.cg_points.len(), 1);
        assert_eq!(doc.cg_points[0].position, Vec3::new(1000.0, 2000.0, 150.5));
        assert_eq!(doc.breaklines.len(), 1);
        let d = landxml_to_drawing(&doc);
        assert_eq!(d.model.len(), 3);
    }

    #[test]
    fn roundtrips_landxml_surface_and_contours() {
        let mut d = Drawing::new_metric();
        super::super::add_polyface(
            &mut d,
            "TOPO_TIN",
            vec![Vec3::new(100.0, 200.0, 10.0), Vec3::new(110.0, 200.0, 10.0), Vec3::new(105.0, 210.0, 20.0)],
            &[[0, 1, 2]],
            Vec::new(),
        );
        let _ = d.add(
            &Space::Model,
            Common { layer: "CONTOURS_MAJOR".into(), ..Common::default() },
            EntityKind::Polyline3d(Polyline3d {
                points: vec![Vec3::new(100.0, 205.0, 15.0), Vec3::new(110.0, 205.0, 15.0)],
                closed: false,
            }),
        );
        let bytes = write_landxml(&d);
        assert!(is_landxml(&bytes));
        let parsed = parse_landxml(&bytes).expect("parse exported landxml");
        assert_eq!(parsed.surfaces.len(), 1);
        assert_eq!(parsed.contours.len(), 1);
        assert!((parsed.contours[0].elev - 15.0).abs() < 1e-6);
        let re = landxml_to_drawing(&parsed);
        assert_eq!(re.model.len(), 2);
    }
}
