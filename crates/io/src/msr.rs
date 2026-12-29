//! Extensible reader and CAD converter for `.msr` binary resource files.
//!
//! Supports both:
//! 1. **Standard tagged records (`0x11 <tag>`)**: polygons (`0x49`), point meshes (`0x0D`),
//!    markers, contours, and drill/point patterns with ASCII metadata.
//! 2. **Paged triangulated surfaces (`0x13` at offset `1024`)**: 1024-byte aligned,
//!    length-prefixed 24-bit big-endian payload blocks containing 12-byte `f32` vertices
//!    (crossing block boundaries) and 16-byte indexed triangle records (`u32 3, a, b, c`).
//!
//! ## Extensibility
//! Beyond general CAD geometry (`Polyline3d`, `Point`, `PolyfaceMesh`), [`MsrDocument`]
//! preserves all discovered raw tags (`raw_tags`), printable ASCII strings (`ascii_strings`),
//! parsed `key: value` metadata (`properties`), and paged block descriptors (`blocks`), so
//! downstream tools or future CADCraft modules can extract domain-specific fields without
//! modifying the binary decoder.

use std::collections::BTreeMap;

use cadcraft_doc::read_control::ReadControl;
use cadcraft_doc::{Common, Drawing, EntityKind, Layer, PolyfaceMesh, Polyline3d, Point, RawTag, Space};
use cadcraft_geom::Vec3;
use serde::{Deserialize, Serialize};

/// 8-byte signature at the start of `.msr` files.
pub const MSR_MAGIC: [u8; 8] = [0x11, 0x15, 0xD0, 0x0B, 0xED, 0x00, 0x00, 0x04];

/// Tag prefix and known record types in standard `.msr` files.
pub const TAG_DELIMITER: u8 = 0x11;
pub const TAG_ORIGIN: u8 = 0x19;
pub const TAG_VERTICES: u8 = 0x49;
pub const TAG_STRING: u8 = 0x0D;
pub const TAG_PAGED_BLOCK: u8 = 0x13;

/// Alignment and maximum payload size of paged surface blocks.
const PAGE_SIZE: usize = 1024;
const MAX_PAYLOAD: usize = 1_048_576;

/// Defensive limits against hostile or malformed inputs.
pub const MAX_MSR_VERTICES: usize = 20_000_000;
pub const MAX_MSR_FACES: usize = 40_000_000;
pub const MAX_MSR_TAGS: usize = 500_000;
pub const MAX_ASCII_STRINGS: usize = 65_536;

/// XDATA application name under which MSR metadata is attached to imported entities.
pub const MSR_XDATA_APP: &str = "CADCRAFT_MSR";

/// Axis interpretation for relative `f32` vertex triplets in `.msr` files.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MsrAxisOrder {
    /// Stored as `(dx, dz, dy)` relative to `(origin.x, origin.y, origin.z)` (default for verified samples).
    #[default]
    Xzy,
    /// Stored directly as `(dx, dy, dz)` relative to `origin`.
    Xyz,
}

/// Binary container layout detected in an `.msr` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MsrVariant {
    Standard,
    PagedMesh,
}

/// General CAD geometry classification of an `.msr` file.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MsrGeometryKind {
    #[default]
    Unknown,
    Polygon,
    Marker,
    GeoSeg,
    Contour,
    BlastPattern,
    PagedSurface,
}

/// Optional pattern design parameters extracted from ASCII metadata (when present).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrPatternInfo {
    pub pattern_name: String,
    pub x_dim: f64,
    pub y_dim: f64,
    pub angle: f64,
    pub spacing: f64,
    pub burden: f64,
    pub stagger_offset: f64,
    pub y_offset: f64,
    pub prefix: String,
    pub suffix: String,
}

/// Structured general metadata extracted from an `.msr` file.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrMetadata {
    pub object_name: String,
    pub plane_name: String,
    pub plane_equation: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pattern: Option<MsrPatternInfo>,
}

/// Index entry for a raw `0x11 <tag>` record so callers can inspect or extend decoding.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrRawTag {
    pub tag: u8,
    pub offset: usize,
    pub length: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ascii_preview: Option<String>,
}

/// Printable ASCII string found inside the file with its byte offset.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrAsciiField {
    pub offset: usize,
    pub value: String,
}

/// Kind of payload carried by a 1024-byte aligned paged block (`0x13`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MsrBlockKind {
    Vertices,
    Faces,
}

/// Descriptor of one paged block in a `PagedMesh` `.msr` file.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrPageBlock {
    pub offset: usize,
    pub payload_len: usize,
    pub kind: MsrBlockKind,
}

/// Options controlling `.msr` binary parsing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MsrReadOptions {
    pub axis_order: MsrAxisOrder,
    /// Collect raw tag index and ASCII string table for downstream extraction (default: `true`).
    pub collect_extras: bool,
}

impl Default for MsrReadOptions {
    fn default() -> Self {
        Self { axis_order: MsrAxisOrder::Xzy, collect_extras: true }
    }
}

/// Options controlling how an [`MsrDocument`] is converted into a CADCraft [`Drawing`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MsrImportOptions {
    /// Override layer name for imported geometry (`None` derives a clean layer name from metadata/kind).
    pub layer_name: Option<String>,
    /// Attach compact JSON metadata as XDATA under [`MSR_XDATA_APP`] on imported entities.
    pub attach_xdata: bool,
}

impl Default for MsrImportOptions {
    fn default() -> Self {
        Self { layer_name: None, attach_xdata: true }
    }
}

/// Complete parsed representation of an `.msr` file, combining CAD geometry and extensible metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrDocument {
    pub variant: MsrVariant,
    pub geometry_kind: MsrGeometryKind,
    pub axis_order: MsrAxisOrder,
    pub origin: Vec3,
    pub vertices: Vec<Vec3>,
    pub faces: Vec<[u32; 3]>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<(Vec3, Vec3)>,
    pub metadata: MsrMetadata,
    pub properties: BTreeMap<String, String>,
    pub raw_tags: Vec<MsrRawTag>,
    pub ascii_strings: Vec<MsrAsciiField>,
    pub blocks: Vec<MsrPageBlock>,
}

/// Lightweight inspection summary (omits bulk vertex/face arrays) for fast querying and automation.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MsrSummary {
    pub variant: MsrVariant,
    pub geometry_kind: MsrGeometryKind,
    pub axis_order: MsrAxisOrder,
    pub origin: [f64; 3],
    pub vertex_count: usize,
    pub face_count: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub bounds: Option<([f64; 3], [f64; 3])>,
    pub metadata: MsrMetadata,
    pub properties: BTreeMap<String, String>,
    pub tag_count: usize,
    pub ascii_count: usize,
    pub block_count: usize,
}

impl MsrDocument {
    /// Build a compact, JSON-ready summary of this `.msr` document without duplicating geometry buffers.
    pub fn summary(&self) -> MsrSummary {
        MsrSummary {
            variant: self.variant,
            geometry_kind: self.geometry_kind,
            axis_order: self.axis_order,
            origin: [self.origin.x, self.origin.y, self.origin.z],
            vertex_count: self.vertices.len(),
            face_count: self.faces.len(),
            bounds: self.bounds.map(|(lo, hi)| ([lo.x, lo.y, lo.z], [hi.x, hi.y, hi.z])),
            metadata: self.metadata.clone(),
            properties: self.properties.clone(),
            tag_count: self.raw_tags.len(),
            ascii_count: self.ascii_strings.len(),
            block_count: self.blocks.len(),
        }
    }

    /// Look up an extracted `key: value` property case-insensitively.
    pub fn property(&self, key: &str) -> Option<&str> {
        self.properties.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v.as_str())
    }
}

/// True when `bytes` begins with the 8-byte `.msr` magic header.
pub fn is_msr(bytes: &[u8]) -> bool {
    bytes.len() >= MSR_MAGIC.len() && bytes[..MSR_MAGIC.len()] == MSR_MAGIC
}

/// True when `bytes` is a valid `.msr` file using the 1024-byte aligned paged surface layout (`0x13`).
pub fn is_paged_mesh(bytes: &[u8]) -> bool {
    is_msr(bytes) && bytes.len() >= PAGE_SIZE + 4 && bytes[PAGE_SIZE] == TAG_PAGED_BLOCK
}

fn read_f32_le(bytes: &[u8], offset: usize) -> Option<f32> {
    let slice: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(f32::from_le_bytes(slice))
}

fn read_f64_le(bytes: &[u8], offset: usize) -> Option<f64> {
    let slice: [u8; 8] = bytes.get(offset..offset + 8)?.try_into().ok()?;
    Some(f64::from_le_bytes(slice))
}

fn read_u32_le(bytes: &[u8], offset: usize) -> Option<u32> {
    let slice: [u8; 4] = bytes.get(offset..offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(slice))
}

fn decode_rel_vertex(bytes: &[u8], offset: usize, origin: Vec3, axes: MsrAxisOrder) -> Option<Vec3> {
    let a = f64::from(read_f32_le(bytes, offset)?);
    let b = f64::from(read_f32_le(bytes, offset + 4)?);
    let c = f64::from(read_f32_le(bytes, offset + 8)?);
    let v = match axes {
        MsrAxisOrder::Xzy => Vec3::new(origin.x + a, origin.y + c, origin.z + b),
        MsrAxisOrder::Xyz => Vec3::new(origin.x + a, origin.y + b, origin.z + c),
    };
    v.is_finite().then_some(v)
}

fn compute_bounds(vertices: &[Vec3]) -> Option<(Vec3, Vec3)> {
    let &first = vertices.first()?;
    let (mut lo, mut hi) = (first, first);
    for &v in &vertices[1..] {
        lo = Vec3::new(lo.x.min(v.x), lo.y.min(v.y), lo.z.min(v.z));
        hi = Vec3::new(hi.x.max(v.x), hi.y.max(v.y), hi.z.max(v.z));
    }
    Some((lo, hi))
}

fn scan_raw_tags(bytes: &[u8], limit: usize) -> Vec<(usize, u8)> {
    let mut tags = Vec::new();
    let mut i = 0usize;
    while i + 1 < bytes.len() && tags.len() < limit {
        if bytes[i] == TAG_DELIMITER {
            tags.push((i, bytes[i + 1]));
            i += 2;
        } else {
            i += 1;
        }
    }
    tags
}

fn ascii_preview(slice: &[u8]) -> Option<String> {
    let take = slice.len().min(96);
    let mut s = String::new();
    for &b in &slice[..take] {
        if (32..127).contains(&b) {
            s.push(char::from(b));
        }
    }
    let trimmed = s.trim();
    (trimmed.len() >= 3).then(|| trimmed.to_string())
}

fn build_raw_tag_index(bytes: &[u8], tags: &[(usize, u8)]) -> Vec<MsrRawTag> {
    let mut out = Vec::with_capacity(tags.len());
    for (idx, &(pos, tag)) in tags.iter().enumerate() {
        let start = pos + 2;
        let end = tags.get(idx + 1).map_or(bytes.len(), |&(next_pos, _)| next_pos);
        let len = end.saturating_sub(start);
        let preview = bytes.get(start..end).and_then(ascii_preview);
        out.push(MsrRawTag { tag, offset: pos, length: len, ascii_preview: preview });
    }
    out
}

fn extract_ascii_fields(bytes: &[u8]) -> Vec<MsrAsciiField> {
    let mut fields = Vec::new();
    let mut buf = String::new();
    let mut start = 0usize;
    for (i, &b) in bytes.iter().enumerate() {
        if (32..127).contains(&b) {
            if buf.is_empty() {
                start = i;
            }
            buf.push(char::from(b));
        } else {
            if buf.len() >= 4 {
                fields.push(MsrAsciiField { offset: start, value: std::mem::take(&mut buf) });
                if fields.len() >= MAX_ASCII_STRINGS {
                    break;
                }
            } else {
                buf.clear();
            }
        }
    }
    if buf.len() >= 4 && fields.len() < MAX_ASCII_STRINGS {
        fields.push(MsrAsciiField { offset: start, value: buf });
    }
    fields
}

fn parse_key_value_properties(fields: &[MsrAsciiField]) -> BTreeMap<String, String> {
    let mut props = BTreeMap::new();
    for f in fields {
        for token in f.value.split([';', '\n']) {
            if let Some((raw_k, raw_v)) = token.split_once(':') {
                let k = raw_k.split_whitespace().last().unwrap_or("").trim();
                let v = raw_v.trim().trim_matches('\'').trim();
                if !k.is_empty()
                    && k.len() <= 32
                    && !v.is_empty()
                    && k.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                {
                    props.entry(k.to_string()).or_insert_with(|| v.to_string());
                }
            }
        }
    }
    props
}

fn extract_metadata(fields: &[MsrAsciiField], props: &BTreeMap<String, String>) -> MsrMetadata {
    let mut meta = MsrMetadata::default();
    for f in fields {
        let s = f.value.trim();
        if meta.plane_name.is_empty() && s.len() >= 5 && s[..5].eq_ignore_ascii_case("Plan ") {
            meta.plane_name = s.to_string();
        } else if meta.plane_equation.is_empty() && s.contains("pln_eqn:") {
            meta.plane_equation = s.to_string();
        } else if meta.object_name.is_empty() && (3..=50).contains(&s.len()) {
            let b = s.as_bytes();
            if b[0].is_ascii_digit() && b[1].is_ascii_digit() && b[2] == b' ' {
                meta.object_name = s.to_string();
            }
        }
    }
    let is_pattern = fields.iter().any(|f| f.value.to_ascii_lowercase().contains("blastpattern"));
    if is_pattern {
        let num = |k: &str| props.get(k).and_then(|v| v.split_whitespace().next()).and_then(|v| v.parse::<f64>().ok()).unwrap_or(0.0);
        let pattern_name = fields
            .iter()
            .find_map(|f| {
                f.value
                    .split_whitespace()
                    .find(|w| w.len() >= 5 && w[..5].eq_ignore_ascii_case("malla"))
                    .map(|w| w.trim_matches(|c: char| !c.is_ascii_alphanumeric() && c != '_' && c != '-').to_string())
            })
            .unwrap_or_else(|| meta.object_name.clone());
        meta.pattern = Some(MsrPatternInfo {
            pattern_name,
            x_dim: num("xdim"),
            y_dim: num("ydim"),
            angle: num("angle"),
            spacing: num("xspac"),
            burden: num("yspac"),
            stagger_offset: num("xoff"),
            y_offset: num("yoff"),
            prefix: props.get("prefix").cloned().unwrap_or_default(),
            suffix: props.get("suffix").cloned().unwrap_or_default(),
        });
    }
    meta
}

fn extract_origin(bytes: &[u8], tags: &[(usize, u8)]) -> Option<Vec3> {
    for &(pos, tag) in tags {
        if tag == TAG_ORIGIN && pos + 2 + 24 <= bytes.len() {
            let x = read_f64_le(bytes, pos + 2)?;
            let y = read_f64_le(bytes, pos + 10)?;
            let z = read_f64_le(bytes, pos + 18)?;
            if x.is_finite() && y.is_finite() && z.is_finite() && x.abs() < 1e9 && y.abs() < 1e9 && z.abs() < 1e6 {
                return Some(Vec3::new(x, y, z));
            }
        }
    }
    None
}

fn try_read_float_triplets(bytes: &[u8], start: usize, end: usize, origin: Vec3, axes: MsrAxisOrder) -> Vec<Vec3> {
    let mut best: Vec<Vec3> = Vec::new();
    for offset in 0..=1usize {
        let mut pos = start.saturating_add(offset);
        let mut temp = Vec::new();
        let mut all_valid = true;
        while pos + 12 <= end && temp.len() < MAX_MSR_VERTICES {
            let Some(a) = read_f32_le(bytes, pos) else {
                all_valid = false;
                break;
            };
            let Some(b) = read_f32_le(bytes, pos + 4) else {
                all_valid = false;
                break;
            };
            let Some(c) = read_f32_le(bytes, pos + 8) else {
                all_valid = false;
                break;
            };
            if !(a.is_finite() && b.is_finite() && c.is_finite()) || a.abs() > 1e6 || b.abs() > 1e6 || c.abs() > 1e6 {
                all_valid = false;
                break;
            }
            if let Some(v) = decode_rel_vertex(bytes, pos, origin, axes) {
                temp.push(v);
            }
            pos += 12;
        }
        if all_valid && temp.len() >= best.len() && !temp.is_empty() {
            best = temp;
        }
    }
    best
}

fn extract_standard_vertices(bytes: &[u8], tags: &[(usize, u8)], origin: Vec3, axes: MsrAxisOrder) -> Vec<Vec3> {
    for (idx, &(pos, tag)) in tags.iter().enumerate() {
        if tag == TAG_VERTICES {
            let start = pos + 2;
            let end = tags.get(idx + 1).map_or(bytes.len(), |&(p, _)| p);
            let verts = try_read_float_triplets(bytes, start, end, origin, axes);
            if !verts.is_empty() {
                return verts;
            }
        }
    }
    let mut mesh_verts = Vec::new();
    for (idx, &(pos, tag)) in tags.iter().enumerate() {
        if tag != TAG_STRING {
            continue;
        }
        let start = pos + 2;
        let end = tags.get(idx + 1).map_or(bytes.len(), |&(p, _)| p);
        if end.saturating_sub(start) == 12
            && let (Some(a), Some(b), Some(c)) = (read_f32_le(bytes, start), read_f32_le(bytes, start + 4), read_f32_le(bytes, start + 8))
            && a.is_finite()
            && b.is_finite()
            && c.is_finite()
            && a.abs() < 1e5
            && b.abs() < 1e5
            && c.abs() < 1e5
            && let Some(v) = decode_rel_vertex(bytes, start, origin, axes)
        {
            mesh_verts.push(v);
            if mesh_verts.len() >= MAX_MSR_VERTICES {
                break;
            }
        }
    }
    mesh_verts
}

fn detect_standard_kind(fields: &[MsrAsciiField], meta: &MsrMetadata, vertex_count: usize) -> MsrGeometryKind {
    let has_ci = |needle: &str| fields.iter().any(|f| f.value.to_ascii_lowercase().contains(needle));
    if !meta.plane_name.is_empty() || has_ci("plan ") || has_ci("worldplane") {
        MsrGeometryKind::Polygon
    } else if meta.pattern.is_some() || has_ci("blastpattern") {
        MsrGeometryKind::BlastPattern
    } else if vertex_count > 10 {
        MsrGeometryKind::GeoSeg
    } else if has_ci("markers") {
        MsrGeometryKind::Marker
    } else if vertex_count >= 3 {
        MsrGeometryKind::Polygon
    } else {
        MsrGeometryKind::GeoSeg
    }
}

fn parse_standard_msr(bytes: &[u8], opts: &MsrReadOptions, control: &ReadControl) -> Result<MsrDocument, String> {
    if control.cancelled() {
        return Err("the read was cancelled".into());
    }
    let tags = scan_raw_tags(bytes, MAX_MSR_TAGS);
    let origin = extract_origin(bytes, &tags).unwrap_or(Vec3::ZERO);
    let ascii_strings = extract_ascii_fields(bytes);
    let properties = parse_key_value_properties(&ascii_strings);
    let metadata = extract_metadata(&ascii_strings, &properties);
    let mut vertices = extract_standard_vertices(bytes, &tags, origin, opts.axis_order);
    let geometry_kind = detect_standard_kind(&ascii_strings, &metadata, vertices.len());
    if geometry_kind == MsrGeometryKind::Marker {
        vertices = vec![origin];
    }
    let bounds = compute_bounds(&vertices);
    let raw_tags = if opts.collect_extras { build_raw_tag_index(bytes, &tags) } else { Vec::new() };
    let kept_ascii = if opts.collect_extras { ascii_strings } else { Vec::new() };

    Ok(MsrDocument {
        variant: MsrVariant::Standard,
        geometry_kind,
        axis_order: opts.axis_order,
        origin,
        vertices,
        faces: Vec::new(),
        bounds,
        metadata,
        properties,
        raw_tags,
        ascii_strings: kept_ascii,
        blocks: Vec::new(),
    })
}

fn looks_like_face_prefix(prefix: &[u8], vertex_count: usize) -> bool {
    if vertex_count == 0 || prefix.len() < 16 {
        return false;
    }
    let mut off = 0usize;
    while off + 16 <= prefix.len() {
        let Some(n) = read_u32_le(prefix, off) else { return false };
        let Some(a) = read_u32_le(prefix, off + 4) else { return false };
        let Some(b) = read_u32_le(prefix, off + 8) else { return false };
        let Some(c) = read_u32_le(prefix, off + 12) else { return false };
        if n != 3 || (a as usize) >= vertex_count || (b as usize) >= vertex_count || (c as usize) >= vertex_count {
            return false;
        }
        off += 16;
    }
    true
}

fn parse_paged_blocks(bytes: &[u8], control: &ReadControl) -> Result<(Vec<MsrPageBlock>, usize, usize), String> {
    let mut blocks = Vec::new();
    let mut pos = PAGE_SIZE;
    let mut vertex_bytes = 0usize;
    let mut face_bytes = 0usize;
    let mut reading_faces = false;
    let mut ended_array = false;

    while pos + 4 <= bytes.len() {
        if control.cancelled() {
            return Err("the read was cancelled".into());
        }
        if bytes[pos] != TAG_PAGED_BLOCK {
            break;
        }
        let raw_len = ((bytes[pos + 1] as usize) << 16) | ((bytes[pos + 2] as usize) << 8) | (bytes[pos + 3] as usize);
        let len = raw_len.checked_sub(3).ok_or_else(|| format!("MSR: invalid block length at 0x{pos:X}"))?;
        if len == 0 || len > MAX_PAYLOAD || pos + 4 + len > bytes.len() {
            return Err(format!("MSR: invalid paged block length ({len}) at 0x{pos:X}"));
        }
        let sample_len = len.min(48);
        let sample = &bytes[pos + 4..pos + 4 + sample_len];
        let starts_faces = vertex_bytes > 0 && vertex_bytes.is_multiple_of(12) && looks_like_face_prefix(sample, vertex_bytes / 12);
        if !reading_faces && starts_faces && (ended_array || sample_len == 48) {
            reading_faces = true;
        } else if ended_array {
            return Err("MSR: unsupported additional paged arrays".into());
        }
        let kind = if reading_faces {
            face_bytes = face_bytes.saturating_add(len);
            MsrBlockKind::Faces
        } else {
            vertex_bytes = vertex_bytes.saturating_add(len);
            MsrBlockKind::Vertices
        };
        blocks.push(MsrPageBlock { offset: pos + 4, payload_len: len, kind });
        ended_array = len < MAX_PAYLOAD;
        pos = (pos + 4 + len).div_ceil(PAGE_SIZE) * PAGE_SIZE;
    }

    if vertex_bytes == 0 || !vertex_bytes.is_multiple_of(12) || face_bytes == 0 || !face_bytes.is_multiple_of(16) {
        return Err("MSR: incomplete or incompatible paged surface (expected 12-byte vertices and 16-byte triangle faces)".into());
    }
    let vcount = vertex_bytes / 12;
    let fcount = face_bytes / 16;
    if vcount > MAX_MSR_VERTICES || fcount > MAX_MSR_FACES {
        return Err(format!("MSR: paged surface exceeds limits ({vcount} vertices, {fcount} faces)"));
    }
    Ok((blocks, vcount, fcount))
}

fn decode_paged_records<T>(
    bytes: &[u8],
    blocks: &[MsrPageBlock],
    kind: MsrBlockKind,
    record_size: usize,
    control: &ReadControl,
    mut decode: impl FnMut(&[u8]) -> Result<T, String>,
    out: &mut Vec<T>,
) -> Result<(), String> {
    let mut carry = Vec::with_capacity(record_size);
    for b in blocks.iter().filter(|b| b.kind == kind) {
        if control.cancelled() {
            return Err("the read was cancelled".into());
        }
        let payload = &bytes[b.offset..b.offset + b.payload_len];
        let mut cursor = 0usize;
        if !carry.is_empty() {
            let need = record_size - carry.len();
            let take = need.min(payload.len());
            carry.extend_from_slice(&payload[..take]);
            cursor += take;
            if carry.len() == record_size {
                out.push(decode(&carry)?);
                carry.clear();
            }
        }
        while cursor + record_size <= payload.len() {
            out.push(decode(&payload[cursor..cursor + record_size])?);
            cursor += record_size;
        }
        if cursor < payload.len() {
            carry.extend_from_slice(&payload[cursor..]);
        }
    }
    if !carry.is_empty() {
        return Err("MSR: truncated paged record".into());
    }
    Ok(())
}

fn parse_paged_msr(bytes: &[u8], opts: &MsrReadOptions, control: &ReadControl) -> Result<MsrDocument, String> {
    let header = &bytes[..PAGE_SIZE];
    let header_tags = scan_raw_tags(header, 1024);
    let origin = extract_origin(header, &header_tags).ok_or_else(|| "MSR: missing coordinate origin in paged header".to_string())?;
    let ascii_strings = extract_ascii_fields(header);
    let properties = parse_key_value_properties(&ascii_strings);
    let metadata = extract_metadata(&ascii_strings, &properties);

    let (blocks, vcount, fcount) = parse_paged_blocks(bytes, control)?;
    let mut vertices = Vec::with_capacity(vcount);
    decode_paged_records(
        bytes,
        &blocks,
        MsrBlockKind::Vertices,
        12,
        control,
        |rec| decode_rel_vertex(rec, 0, origin, opts.axis_order).ok_or_else(|| "MSR: non-finite vertex coordinate".to_string()),
        &mut vertices,
    )?;

    let mut faces = Vec::with_capacity(fcount);
    decode_paged_records(
        bytes,
        &blocks,
        MsrBlockKind::Faces,
        16,
        control,
        |rec| {
            let n = read_u32_le(rec, 0).ok_or_else(|| "MSR: truncated face".to_string())?;
            let a = read_u32_le(rec, 4).ok_or_else(|| "MSR: truncated face".to_string())?;
            let b = read_u32_le(rec, 8).ok_or_else(|| "MSR: truncated face".to_string())?;
            let c = read_u32_le(rec, 12).ok_or_else(|| "MSR: truncated face".to_string())?;
            if n != 3 || (a as usize) >= vcount || (b as usize) >= vcount || (c as usize) >= vcount || a == b || a == c || b == c {
                return Err("MSR: invalid triangle face indices".into());
            }
            Ok([a, b, c])
        },
        &mut faces,
    )?;

    let bounds = compute_bounds(&vertices);
    let raw_tags = if opts.collect_extras { build_raw_tag_index(header, &header_tags) } else { Vec::new() };
    let kept_ascii = if opts.collect_extras { ascii_strings } else { Vec::new() };

    Ok(MsrDocument {
        variant: MsrVariant::PagedMesh,
        geometry_kind: MsrGeometryKind::PagedSurface,
        axis_order: opts.axis_order,
        origin,
        vertices,
        faces,
        bounds,
        metadata,
        properties,
        raw_tags,
        ascii_strings: kept_ascii,
        blocks,
    })
}

/// Parse raw `.msr` bytes into an extensible [`MsrDocument`].
pub fn parse_msr(bytes: &[u8], opts: &MsrReadOptions) -> Result<MsrDocument, String> {
    parse_msr_controlled(bytes, opts, &ReadControl::default())
}

/// Parse raw `.msr` bytes with cancellation support.
pub fn parse_msr_controlled(bytes: &[u8], opts: &MsrReadOptions, control: &ReadControl) -> Result<MsrDocument, String> {
    if !is_msr(bytes) {
        return Err("MSR: invalid magic header".into());
    }
    if is_paged_mesh(bytes) {
        parse_paged_msr(bytes, opts, control)
    } else {
        parse_standard_msr(bytes, opts, control)
    }
}

/// Inspect an `.msr` file and return its lightweight [`MsrSummary`] (metadata, bounds, counts, properties).
pub fn inspect_msr(bytes: &[u8], opts: &MsrReadOptions) -> Result<MsrSummary, String> {
    Ok(parse_msr(bytes, opts)?.summary())
}

fn sanitize_layer_name(raw: &str, fallback: &str) -> String {
    let cleaned: String = raw
        .trim()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | ' ' | '.') { c } else { '_' })
        .collect();
    let trimmed = cleaned.trim();
    if trimmed.is_empty() { fallback.to_string() } else { trimmed.chars().take(48).collect() }
}

fn msr_xdata_tags(doc: &MsrDocument) -> Vec<RawTag> {
    let Ok(json_str) = serde_json::to_string(&doc.summary()) else {
        return Vec::new();
    };
    let mut tags = vec![RawTag { code: 1001, value: MSR_XDATA_APP.to_string() }];
    for chunk in json_str.as_bytes().chunks(240) {
        if let Ok(text) = std::str::from_utf8(chunk) {
            tags.push(RawTag { code: 1000, value: text.to_string() });
        }
    }
    tags
}

/// Convert an [`MsrDocument`] into a native CADCraft [`Drawing`] containing general CAD geometry
/// (`PolyfaceMesh`, `Polyline3d`, `Point`) and optional [`MSR_XDATA_APP`] metadata for future extraction.
pub fn msr_to_drawing(doc: &MsrDocument, opts: &MsrImportOptions) -> Drawing {
    let mut d = Drawing::new_metric();
    let default_layer = match doc.geometry_kind {
        MsrGeometryKind::PagedSurface => "MSR_SURFACE",
        MsrGeometryKind::Polygon => "MSR_POLYGON",
        MsrGeometryKind::Contour => "MSR_CONTOUR",
        MsrGeometryKind::Marker => "MSR_MARKER",
        MsrGeometryKind::BlastPattern => "MSR_PATTERN",
        MsrGeometryKind::GeoSeg | MsrGeometryKind::Unknown => "MSR_POINTS",
    };
    let layer_name = match &opts.layer_name {
        Some(name) => sanitize_layer_name(name, default_layer),
        None if !doc.metadata.object_name.is_empty() => sanitize_layer_name(&doc.metadata.object_name, default_layer),
        None => default_layer.to_string(),
    };
    if !d.layers.iter().any(|l| l.name.eq_ignore_ascii_case(&layer_name)) {
        d.layers.push(Layer::new(&layer_name));
    }

    let xdata = if opts.attach_xdata { msr_xdata_tags(doc) } else { Vec::new() };
    let make_common = |with_xdata: bool| Common {
        layer: layer_name.clone(),
        xdata: if with_xdata { xdata.clone() } else { Vec::new() },
        ..Common::default()
    };

    if !doc.faces.is_empty() {
        let faces: Vec<[i32; 4]> = doc
            .faces
            .iter()
            .filter_map(|&[a, b, c]| {
                let ia = i32::try_from(a.checked_add(1)?).ok()?;
                let ib = i32::try_from(b.checked_add(1)?).ok()?;
                let ic = i32::try_from(c.checked_add(1)?).ok()?;
                Some([ia, ib, ic, 0])
            })
            .collect();
        let pm = PolyfaceMesh { vertices: doc.vertices.clone(), faces };
        let _ = d.add(&Space::Model, make_common(true), EntityKind::PolyfaceMesh(pm));
    } else {
        match doc.geometry_kind {
            MsrGeometryKind::Polygon if doc.vertices.len() >= 3 => {
                let pl = Polyline3d { points: doc.vertices.clone(), closed: true };
                let _ = d.add(&Space::Model, make_common(true), EntityKind::Polyline3d(pl));
            }
            MsrGeometryKind::Contour if doc.vertices.len() >= 2 => {
                let pl = Polyline3d { points: doc.vertices.clone(), closed: false };
                let _ = d.add(&Space::Model, make_common(true), EntityKind::Polyline3d(pl));
            }
            _ => {
                for (i, &pt) in doc.vertices.iter().enumerate() {
                    let _ = d.add(&Space::Model, make_common(i == 0), EntityKind::Point(Point { p: pt, angle: 0.0 }));
                }
            }
        }
    }

    d.read_notes.push(format!(
        "Imported MSR ({:?}, {:?}): {} vertices, {} faces",
        doc.variant,
        doc.geometry_kind,
        doc.vertices.len(),
        doc.faces.len()
    ));
    d
}

/// Read an `.msr` binary file directly into a CADCraft [`Drawing`] using default options.
pub fn read_msr(bytes: &[u8]) -> Result<Drawing, String> {
    read_msr_controlled(bytes, &ReadControl::default())
}

/// Read an `.msr` binary file into a CADCraft [`Drawing`] with cancellation support.
pub fn read_msr_controlled(bytes: &[u8], control: &ReadControl) -> Result<Drawing, String> {
    let doc = parse_msr_controlled(bytes, &MsrReadOptions::default(), control)?;
    Ok(msr_to_drawing(&doc, &MsrImportOptions::default()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn push_origin(buf: &mut Vec<u8>, o: Vec3) {
        buf.push(TAG_DELIMITER);
        buf.push(TAG_ORIGIN);
        buf.extend_from_slice(&o.x.to_le_bytes());
        buf.extend_from_slice(&o.y.to_le_bytes());
        buf.extend_from_slice(&o.z.to_le_bytes());
    }

    #[test]
    fn parses_standard_polygon_and_converts_to_closed_polyline3d() {
        let mut bytes = MSR_MAGIC.to_vec();
        let origin = Vec3::new(1000.0, 2000.0, 500.0);
        push_origin(&mut bytes, origin);
        bytes.push(TAG_DELIMITER);
        bytes.push(TAG_STRING);
        bytes.extend_from_slice(b"03 poligono\0Plan 500.00\0pln_eqn: z=500\0");
        bytes.push(TAG_DELIMITER);
        bytes.push(TAG_VERTICES);
        // Stored as (dx, dz, dy) in Xzy order.
        for &(dx, dz, dy) in &[(0.0f32, 0.0f32, 0.0f32), (10.0, 1.5, 0.0), (10.0, 1.5, 20.0), (0.0, 0.0, 20.0)] {
            bytes.extend_from_slice(&dx.to_le_bytes());
            bytes.extend_from_slice(&dz.to_le_bytes());
            bytes.extend_from_slice(&dy.to_le_bytes());
        }

        let doc = parse_msr(&bytes, &MsrReadOptions::default()).unwrap();
        assert_eq!(doc.variant, MsrVariant::Standard);
        assert_eq!(doc.geometry_kind, MsrGeometryKind::Polygon);
        assert_eq!(doc.metadata.object_name, "03 poligono");
        assert_eq!(doc.metadata.plane_name, "Plan 500.00");
        assert_eq!(doc.vertices.len(), 4);
        assert!(doc.vertices[2].near(Vec3::new(1010.0, 2020.0, 501.5), 1e-4));
        assert!(!doc.raw_tags.is_empty());
        assert!(!doc.ascii_strings.is_empty());

        let drawing = msr_to_drawing(&doc, &MsrImportOptions::default());
        assert_eq!(drawing.model.len(), 1);
        let ent = drawing.model.iter().next().unwrap();
        assert_eq!(ent.common.layer, "03 poligono");
        assert!(ent.common.xdata.iter().any(|t| t.code == 1001 && t.value == MSR_XDATA_APP));
        match &ent.kind {
            EntityKind::Polyline3d(pl) => {
                assert!(pl.closed);
                assert_eq!(pl.points.len(), 4);
            }
            other => panic!("expected Polyline3d, got {other:?}"),
        }
    }

    #[test]
    fn parses_pattern_and_preserves_extensible_properties() {
        let mut bytes = MSR_MAGIC.to_vec();
        let origin = Vec3::new(500.0, 600.0, 100.0);
        push_origin(&mut bytes, origin);
        bytes.push(TAG_DELIMITER);
        bytes.push(TAG_STRING);
        bytes.extend_from_slice(b"blastpattern xspac: 4.5; yspac: 3.5; angle: 30; prefix: 'BH-'; malla01\0");
        for &(dx, dz, dy) in &[(0.0f32, 0.0f32, 0.0f32), (4.5, 0.0, 0.0), (0.0, 0.0, 3.5)] {
            bytes.push(TAG_DELIMITER);
            bytes.push(TAG_STRING);
            bytes.extend_from_slice(&dx.to_le_bytes());
            bytes.extend_from_slice(&dz.to_le_bytes());
            bytes.extend_from_slice(&dy.to_le_bytes());
        }

        let doc = parse_msr(&bytes, &MsrReadOptions::default()).unwrap();
        assert_eq!(doc.geometry_kind, MsrGeometryKind::BlastPattern);
        assert_eq!(doc.vertices.len(), 3);
        let pat = doc.metadata.pattern.as_ref().expect("pattern info");
        assert!((pat.spacing - 4.5).abs() < 1e-9);
        assert!((pat.burden - 3.5).abs() < 1e-9);
        assert_eq!(pat.prefix, "BH-");
        assert_eq!(doc.property("angle"), Some("30"));
    }

    #[test]
    fn parses_paged_surface_including_cross_block_vertex_and_builds_polyface() {
        let mut bytes = vec![0u8; PAGE_SIZE];
        bytes[..8].copy_from_slice(&MSR_MAGIC);
        let origin = Vec3::new(100.0, 200.0, 300.0);
        let mut orig_block = Vec::new();
        push_origin(&mut orig_block, origin);
        bytes[16..16 + orig_block.len()].copy_from_slice(&orig_block);

        // 4 vertices = 48 bytes in a single paged block, then 2 faces = 32 bytes in a second block.
        let mut vpayload = Vec::new();
        for &(dx, dz, dy) in &[(0.0f32, 0.0f32, 0.0f32), (10.0, 0.0, 0.0), (10.0, 5.0, 10.0), (0.0, 5.0, 10.0)] {
            vpayload.extend_from_slice(&dx.to_le_bytes());
            vpayload.extend_from_slice(&dz.to_le_bytes());
            vpayload.extend_from_slice(&dy.to_le_bytes());
        }
        let vlen = vpayload.len() + 3;
        bytes.push(TAG_PAGED_BLOCK);
        bytes.push(((vlen >> 16) & 0xFF) as u8);
        bytes.push(((vlen >> 8) & 0xFF) as u8);
        bytes.push((vlen & 0xFF) as u8);
        bytes.extend_from_slice(&vpayload);
        bytes.resize(bytes.len().div_ceil(PAGE_SIZE) * PAGE_SIZE, 0);

        let mut fpayload = Vec::new();
        for &[a, b, c] in &[[0u32, 1, 2], [0, 2, 3]] {
            fpayload.extend_from_slice(&3u32.to_le_bytes());
            fpayload.extend_from_slice(&a.to_le_bytes());
            fpayload.extend_from_slice(&b.to_le_bytes());
            fpayload.extend_from_slice(&c.to_le_bytes());
        }
        let flen = fpayload.len() + 3;
        bytes.push(TAG_PAGED_BLOCK);
        bytes.push(((flen >> 16) & 0xFF) as u8);
        bytes.push(((flen >> 8) & 0xFF) as u8);
        bytes.push((flen & 0xFF) as u8);
        bytes.extend_from_slice(&fpayload);

        let doc = parse_msr(&bytes, &MsrReadOptions::default()).unwrap();
        assert_eq!(doc.variant, MsrVariant::PagedMesh);
        assert_eq!(doc.geometry_kind, MsrGeometryKind::PagedSurface);
        assert_eq!(doc.vertices.len(), 4);
        assert_eq!(doc.faces.len(), 2);
        assert_eq!(doc.blocks.len(), 2);
        assert!(doc.vertices[2].near(Vec3::new(110.0, 210.0, 305.0), 1e-4));

        let drawing = read_msr(&bytes).unwrap();
        assert_eq!(drawing.model.len(), 1);
        match &drawing.model.iter().next().unwrap().kind {
            EntityKind::PolyfaceMesh(pm) => {
                assert_eq!(pm.vertices.len(), 4);
                assert_eq!(pm.faces, vec![[1, 2, 3, 0], [1, 3, 4, 0]]);
            }
            other => panic!("expected PolyfaceMesh, got {other:?}"),
        }
    }

    #[test]
    fn hostile_and_invalid_msr_inputs_fail_cleanly() {
        assert!(!is_msr(b"not an msr"));
        assert!(parse_msr(b"short", &MsrReadOptions::default()).is_err());

        // Paged header without origin fails cleanly.
        let mut bad_paged = vec![0u8; PAGE_SIZE + 8];
        bad_paged[..8].copy_from_slice(&MSR_MAGIC);
        bad_paged[PAGE_SIZE] = TAG_PAGED_BLOCK;
        assert!(parse_msr(&bad_paged, &MsrReadOptions::default()).is_err());
    }
}
