# AI Agent Reference — Extensible `.msr` Format Support

## Critical Invariants (*DO NOT VIOLATE*)

1. **Layer boundary (`cargo xtask layers`):** The `.msr` binary decoder and `Drawing` converter live strictly in **L3 (`crates/io/src/msr.rs`)**. Lower layers (`L0–L2`) MUST NOT depend on `.msr`; `cadcraft-engine` (`L4`) reaches `.msr` automatically through the injected `cadcraft_io::read` / `read_controlled` file callbacks without adding a Cargo dependency on `cadcraft-io`.
2. **Safety & hostile-input limits:** `#![forbid(unsafe_code)]`, zero `unwrap`/`expect`/`panic`, zero `#[allow]`. Enforce `MAX_MSR_VERTICES` (20M), `MAX_MSR_FACES` (40M), `MAX_MSR_TAGS` (500k), `MAX_ASCII_STRINGS` (65,536), `MAX_PAYLOAD` (1 MiB), finite-coordinate validation, and strict 0-based triangle index bounds (`a, b, c < vcount`, distinct).
3. **Never guess axis order heuristically:** Default to `MsrAxisOrder::Xzy` (matching verified samples); allow callers to pass `MsrAxisOrder::Xyz` explicitly via `MsrReadOptions`.
4. **Preserve extensibility without re-parsing:** `MsrDocument` MUST continue populating `raw_tags`, `ascii_strings`, `properties` (`BTreeMap<String, String>`), and `blocks` whenever `MsrReadOptions::collect_extras == true`, and `msr_to_drawing` MUST attach the serialized `MsrSummary` under XDATA application `CADCRAFT_MSR` (`MSR_XDATA_APP`) when `attach_xdata == true`.
5. **Naming compliance:** Keep UI labels and comments free of third-party trademarked product names (`AGENTS.md` Rule 22) and forbidden strings.

---

## Architecture & Data Flow

```mermaid
flowchart TD
    Bytes["Raw .msr bytes"] --> Detect{"msr::is_msr(bytes)?"}
    Detect -->|No| Other["DXF / DWG / SVG path"]
    Detect -->|Yes| Variant{"bytes[1024] == 0x13?"}
    Variant -->|Yes| Paged["parse_paged_msr (1024B pages, 24-bit BE length, cross-block carry)"]
    Variant -->|No| Std["parse_standard_msr (0x11 tags: 0x19 origin, 0x49/0x0D verts, ASCII)"]
    Paged --> Doc["MsrDocument (vertices, faces, metadata, properties, raw_tags, ascii_strings, blocks)"]
    Std --> Doc
    Doc --> Inspect["inspect_msr() -> MsrSummary (JSON / future extractors)"]
    Doc --> Convert["msr_to_drawing() -> Drawing (PolyfaceMesh / Polyline3d / Point + CADCRAFT_MSR XDATA)"]
    Convert --> Consumers["cadcraft (File > Open) / cadcraft-cli (info, convert, run) / cadcraft-web"]
```

---

## File Map

| Layer | File | Responsibility |
|---|---|---|
| L3 | `crates/io/src/msr.rs` | Binary `.msr` parser (both `Standard` and `PagedMesh` variants), `MsrDocument`, `MsrSummary`, `parse_msr`, `parse_msr_controlled`, `inspect_msr`, `msr_to_drawing`, `read_msr`, `read_msr_controlled` + unit tests |
| L3 | `crates/io/src/lib.rs` | Exports `pub mod msr;` and routes `is_msr(bytes)` / `.msr` extension inside `read_source_with` and `read_recovering` |
| App | `apps/cadcraft/src/main.rs` | Adds `("MSR files (MSR)", vec!["msr"])` to `Pick::Open` file dialog filters + unit test |
| Docs | `docs/features/msr-format.md` | User guide in Spanish |
| Docs | `docs/ai/msr-format.md` | AI architecture & extension reference |

---

## Exact Contracts

### Binary Signature & Tags
- `MSR_MAGIC: [u8; 8] = [0x11, 0x15, 0xD0, 0x0B, 0xED, 0x00, 0x00, 0x04]`
- Standard tags (`TAG_DELIMITER = 0x11`): `TAG_ORIGIN = 0x19` (3× `f64` LE), `TAG_VERTICES = 0x49` (sequential `f32` triplets LE), `TAG_STRING = 0x0D` (12-byte `f32` vertex triplets or ASCII strings).
- Paged blocks (`TAG_PAGED_BLOCK = 0x13` at 1024-byte aligned offsets starting at `1024`): `[0x13, b2, b1, b0]` where `payload_len = ((b2<<16)|(b1<<8)|b0) - 3` (`1..=1_048_576`), vertex records = 12 bytes (`3 × f32` LE), face records = 16 bytes (`u32 3, a, b, c` LE, 0-based).

### Public Rust API (`cadcraft_io::msr`)
- `is_msr(bytes: &[u8]) -> bool`
- `is_paged_mesh(bytes: &[u8]) -> bool`
- `parse_msr(bytes: &[u8], opts: &MsrReadOptions) -> Result<MsrDocument, String>`
- `parse_msr_controlled(bytes: &[u8], opts: &MsrReadOptions, control: &ReadControl) -> Result<MsrDocument, String>`
- `inspect_msr(bytes: &[u8], opts: &MsrReadOptions) -> Result<MsrSummary, String>`
- `msr_to_drawing(doc: &MsrDocument, opts: &MsrImportOptions) -> Drawing`
- `read_msr(bytes: &[u8]) -> Result<Drawing, String>`
- `read_msr_controlled(bytes: &[u8], control: &ReadControl) -> Result<Drawing, String>`

### CAD Mapping Rules (`msr_to_drawing`)
- `!doc.faces.is_empty()` → `EntityKind::PolyfaceMesh` (1-based DXF indices `[a+1, b+1, c+1, 0]`)
- `MsrGeometryKind::Polygon` (`len >= 3`) → `EntityKind::Polyline3d { closed: true }`
- `MsrGeometryKind::Contour` (`len >= 2`) → `EntityKind::Polyline3d { closed: false }`
- `Marker` / `BlastPattern` / `GeoSeg` (without faces) → `EntityKind::Point` per vertex
- XDATA app `CADCRAFT_MSR`: `1001 "CADCRAFT_MSR"` + `1000 <JSON chunk <= 240 bytes>` containing `MsrSummary`.

---

## How to Extend for Domain-Specific Extraction

1. **Extract new key-value metadata:** call `doc.property("your_key")` or scan `doc.ascii_strings` — no binary parser edits needed.
2. **Decode a newly discovered binary tag `0x11 <TT>`:** iterate `doc.raw_tags.iter().filter(|t| t.tag == 0xTT)` using `(t.offset + 2..t.offset + 2 + t.length)` against the original file buffer.
3. **Add custom post-import entities or domain tables:** wrap `parse_msr` → inspect `MsrDocument` → call `msr_to_drawing` and append domain entities or read back `CADCRAFT_MSR` XDATA from the imported `Drawing`.

## Verification Commands

```sh
cargo test -p cadcraft-io --lib -- msr
cargo test -p cadcraft --bin cadcraft -- filters
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask layers && cargo xtask assets && cargo xtask wasm
```
