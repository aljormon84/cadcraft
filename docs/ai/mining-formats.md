# AI Reference — Mining & 3D Interchange Formats (`cadcraft-io::mining`)

## 1. Critical Invariants (*DO NOT VIOLATE*)

- **Layer boundary (L3 only):** All parsers live strictly in `crates/io/src/mining/*`. Never import `egui`, `eframe`, `wgpu`, `winit`, or `rfd` into `cadcraft-io` (`cargo xtask layers` enforces this).
- **Zero unsafe / zero panics / zero `#[allow]`:** `crates/io` enforces `#![forbid(unsafe_code)]` and `#![deny(clippy::unwrap_used, clippy::expect_used, clippy::panic, clippy::unimplemented, clippy::todo, clippy::unreachable)]`.
- **Hostile-input caps:** Every parser enforces `MAX_MINING_VERTICES` (`10_000_000`), `MAX_MINING_FACES` (`20_000_000`), `MAX_MINING_RECORDS` (`10_000_000`), and `MAX_OMF_ARRAY_BYTES` (`64 MiB` zlib limit via `miniz_oxide::inflate::decompress_to_vec_zlib_with_limit`).
- **Coordinate axis swaps:**
  - Surpac `.str`: `String#, Y (Northing), X (Easting), Z` → `Vec3::new(x, y, z)`.
  - LandXML 1.2: `<P>`, `<CgPoint>`, `<PntList3D>` are `N E Z` → `Vec3::new(e, n, z)`.
  - GEMS, Datamine (`XP/YP/ZP`), OBJ, STL, OMF: standard `X Y Z`.
- **Content-sniffed disambiguation:** `.xml` routes to LandXML **only** when `is_landxml(bytes)` matches `<LandXML`; `.asc`/`.csv` routes to Datamine **only** when `is_datamine_ascii(bytes)` recognizes Datamine column headers.
- **Maptek Vulcan excluded:** `.00t` and `.dgd` are intentionally out of scope.
- **No third-party trademarks in UI strings:** Dialog filter labels in `apps/cadcraft/src/main.rs` must stay generic (`"Mining & 3D files (...)"`).

## 2. Architecture & Data Flow

```mermaid
flowchart LR
    File["Input bytes + Path"] --> ReadSource["cadcraft_io::read_source_with"]
    ReadSource --> Router["read_mining_or_mesh()"]
    Router -->|".omf / magic 84 83 82 81"| OMF["mining::omf"]
    Router -->|".str / .dtm"| Surpac["mining::surpac"]
    Router -->|".tri / .tin"| GEMS["mining::gems"]
    Router -->|".asc / .csv + header"| Datamine["mining::datamine"]
    Router -->|".landxml / .xml + <LandXML"| LandXML["mining::landxml"]
    Router -->|".obj / .stl"| MeshStd["mining::mesh_std"]
    OMF & Surpac & GEMS & Datamine & LandXML & MeshStd --> Doc["Serializable Domain Struct"]
    Doc --> Drawing["cadcraft_doc::Drawing (PolyfaceMesh / Polyline3d / Point + XDATA)"]
```

## 3. File Map

| Path | Role |
|---|---|
| `crates/io/src/mining.rs` | Module root, defensive limits, `sanitize_layer`, `ensure_layer`, `xdata_from_json`, `add_polyface` |
| `crates/io/src/mining/surpac.rs` | Surpac ASCII `.str` & `.dtm` (`parse_surpac_str`, `parse_surpac_dtm`, `surpac_str_to_drawing`, `surpac_dtm_to_drawing`, `read_surpac_str`, `read_surpac_dtm`) |
| `crates/io/src/mining/gems.rs` | GEMS ASCII `.tri` & `.tin` (`parse_gems_ascii`, `gems_to_drawing`, `read_gems`) |
| `crates/io/src/mining/datamine.rs` | Datamine ASCII/CSV (`is_datamine_ascii`, `parse_datamine_table`, `datamine_strings_to_drawing`, `datamine_points_to_drawing`, `datamine_wireframe_to_drawing`, `read_datamine`) |
| `crates/io/src/mining/landxml.rs` | LandXML 1.2 (`is_landxml`, `parse_landxml`, `landxml_to_drawing`, `read_landxml`) |
| `crates/io/src/mining/mesh_std.rs` | Wavefront OBJ & ASCII/binary STL (`parse_obj`, `obj_to_drawing`, `read_obj`, `parse_stl`, `stl_to_drawing`, `read_stl`) |
| `crates/io/src/mining/omf.rs` | GMG OMF v1 binary (zlib) + JSON (`is_omf`, `parse_omf`, `omf_to_drawing`, `read_omf`) |
| `crates/io/src/lib.rs` | Exports `pub mod mining;`, routes in `read_mining_or_mesh`, guards `read_recovering` |
| `crates/io/Cargo.toml` | Promotes `miniz_oxide = "0.9"` (already in `Cargo.lock`) to `[dependencies]` |
| `apps/cadcraft/src/main.rs` | Updates `Pick::Open` filter list and `the_pdf_dialog_lists_pdf_files_first_and_open_keeps_its_types` test |

## 4. Extensibility Contracts (Domain Metadata & XDATA)

Every submodule exposes a two-stage API so downstream tools can inspect raw domain attributes before or after CAD conversion:
1. `parse_*` → returns a `Serialize` domain struct (`SurpacStrDocument`, `SurpacDtmDocument`, `GemsDocument`, `DatamineTable`, `LandXmlDocument`, `ObjDocument`, `StlDocument`, `OmfDocument`).
2. `*_to_drawing` → emits native `Drawing` entities tagged with JSON XDATA chunks (<= 240 bytes, DXF codes `1001` + `1000`):
   - `CADCRAFT_SURPAC`
   - `CADCRAFT_GEMS`
   - `CADCRAFT_DATAMINE`
   - `CADCRAFT_LANDXML`
   - `CADCRAFT_MESH`
   - `CADCRAFT_OMF`

## 5. Verification Commands

```bash
cargo test -p cadcraft-io --lib -- mining
cargo test -p cadcraft --bin cadcraft
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask layers && cargo xtask assets && cargo xtask wasm
```
