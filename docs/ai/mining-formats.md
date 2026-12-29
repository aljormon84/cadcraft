# AI Reference — Mining & 3D Interchange Formats + Topographic Contours

## 1. Critical Invariants (*DO NOT VIOLATE*)

- **Layer boundary (L3 / L4):**
  - All format readers and writers live strictly in L3 (`crates/io/src/mining/*`). Never import `egui`, `eframe`, `wgpu`, `winit`, or `rfd` into `cadcraft-io` (`cargo xtask layers`).
  - Topographic contour generation (`CONTOURS`) lives strictly in L4 (`crates/engine/src/cmd/contours.rs`) and works identically via CLI, JSON, MCP, and GUI (`AGENTS.md` Rule 14).
- **Zero unsafe / zero panics / zero `#[allow]`:** `crates/io` and `crates/engine` forbid `unsafe` and deny `unwrap`/`expect`/`panic!` in non-test code.
- **Hostile-input caps:**
  - `MAX_MINING_VERTICES = 10_000_000`, `MAX_MINING_FACES = 20_000_000`, `MAX_MINING_RECORDS = 10_000_000`.
  - `MAX_OMF_ARRAY_BYTES = 64 MiB` (`miniz_oxide::inflate::decompress_to_vec_zlib_with_limit`).
  - `MAX_CONTOUR_LEVELS = 10_000` in `crates/engine/src/cmd/contours.rs`.
- **Coordinate axis swaps (bidirectional):**
  - Surpac `.str`: `String#, Y (Northing), X (Easting), Z` ↔ `Vec3::new(x, y, z)`.
  - LandXML 1.2: `<P>`, `<CgPoint>`, `<PntList3D>`, `<PntList2D>` use `N E [Z]` ↔ `Vec3::new(e, n, z)`.
  - GEMS, Datamine (`XP/YP/ZP`), OBJ, STL, OMF: standard `X Y Z`.
- **Content-sniffed disambiguation on read:** `.xml` routes to LandXML only when `is_landxml(bytes)` finds `<LandXML`; `.asc`/`.csv` routes to Datamine only when `is_datamine_ascii(bytes)` recognizes Datamine headers.
- **Maptek Vulcan excluded:** `.00t` and `.dgd` are intentionally out of scope.

## 2. Architecture & Data Flow

```mermaid
flowchart LR
    File["Input / Output File"] <--> IO["cadcraft_io::read_source_with / write_framed_noted_with_svg"]
    IO <--> Mining["cadcraft_io::mining::{omf, surpac, gems, datamine, landxml, mesh_std}"]
    Mining <--> Drawing["cadcraft_doc::Drawing (PolyfaceMesh / Face3d / Polyline3d / Point + XDATA)"]
    Drawing --> Contours["cadcraft_engine::cmd::contours (CONTOURS)"]
    Contours --> Drawing
```

## 3. File Map

| Path | Role |
|---|---|
| `crates/io/src/mining.rs` | Module root, defensive limits, `extract_geometry`, `add_polyface`, `xdata_from_json` |
| `crates/io/src/mining/surpac.rs` | Surpac `.str`/`.dtm` read + `write_surpac_str`, `write_surpac_dtm_pair` |
| `crates/io/src/mining/gems.rs` | GEMS `.tri`/`.tin` read + `write_gems` |
| `crates/io/src/mining/datamine.rs` | Datamine ASCII/CSV read + `write_datamine_strings_csv`, `write_datamine_wireframe_csv` |
| `crates/io/src/mining/landxml.rs` | LandXML 1.2 read (TIN, CgPoints, Breaklines, Contours) + `write_landxml` |
| `crates/io/src/mining/mesh_std.rs` | Wavefront OBJ & STL read + `write_obj`, `write_stl_binary` |
| `crates/io/src/mining/omf.rs` | GMG OMF v1 binary (zlib) + JSON read + `write_omf` |
| `crates/io/src/lib.rs` | Read routing (`read_mining_or_mesh`) & write routing (`write_framed_noted_with_svg`) |
| `crates/engine/src/cmd/contours.rs` | `CONTOURS` command (triangle-plane slicing + segment chaining into `Polyline3d`) |
| `crates/engine/src/cmd.rs` | Registers `contours::specs()` |
| `apps/cadcraft/src/main.rs` | `Pick::Open` & `filters_for_save` dialog filters |

## 4. Command & XDATA Contracts

- **`CONTOURS` (`crates/engine/src/cmd/contours.rs`):**
  - Aliases: `contour`, `isolines`.
  - JSON params: `{ "interval"?: f64, "major"?: u32, "minZ"?: f64, "maxZ"?: f64, "handles"?: [hex], "layer"?: str }`.
  - Output: `{ "status": "ok", "interval": f64, "levels": usize, "contours": usize, "handles": [hex] }`.
  - Layers: `<layer>_MAJOR` (default `CONTOURS_MAJOR`), `<layer>_MINOR` (default `CONTOURS_MINOR`).
- **XDATA applications:** `CADCRAFT_SURPAC`, `CADCRAFT_GEMS`, `CADCRAFT_DATAMINE`, `CADCRAFT_LANDXML`, `CADCRAFT_MESH`, `CADCRAFT_OMF`.

## 5. Verification Commands

```bash
cargo test -p cadcraft-io --lib
cargo test -p cadcraft-engine --lib -- contours
cargo test -p cadcraft --bin cadcraft
cargo clippy -p cadcraft-io -p cadcraft-engine -p cadcraft --all-targets -- -D warnings
cargo xtask layers && cargo xtask assets && cargo xtask wasm
```
