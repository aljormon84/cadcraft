# AI Agent Reference — 3D Visualization, Interaction & Solid Modeling (Milestones 1–3)

## Critical Invariants (*DO NOT VIOLATE*)

1. **Zero-overhead 2D fast path:** `cadcraft_render::pipeline::build_space_within` MUST dispatch to `view3d::build_3d` **only** when `space == Space::Model && (!cam.is_plan_top() || style != VisualStyle::Wireframe2d)`. Top plan views in `2dWireframe` and all Paper-space layouts MUST stay on the legacy 2D pipeline untouched.
2. **Layer boundaries (`cargo xtask layers`):**
   - `Camera3d` lives strictly in **L0** (`cadcraft-geom`).
   - 3D projection, painter's sorting, and visual-style shading live strictly in **L2** (`cadcraft-render`).
   - Nothing below **L5** (`cadcraft-ui-egui`, `cadcraft-mcp`) may depend on `egui`, `eframe`, `winit`, `wgpu`, or `rfd`.
3. **GPU draw-order interleaving without hardware depth attachment:** `crates/ui-egui/src/gpu.rs` uses `egui_wgpu` color + optional stencil passes (no Z-buffer). Whenever `DisplayList::depth_ordered == true`, `gpu::build_mesh_until` MUST emit a `MeshData::breaks` split before `Kind::Tris` (if lines or quads were emitted since the last break) and on `Kind::Mask`, so closer face triangles occlude farther wireframe edges across Vulkan/Metal/DX12/OpenGL/WebGL2.
4. **Live orbit must NOT pollute Undo, but MUST invalidate display-list cache:** `DocState::set_view_dir_quiet` mutates `header.VIEWDIR` directly without pushing an undo snapshot and increments `self.revision` so `canvas::list::ListKey` (`(uid, revision, ...)`) rebuilds automatically on the next frame.
5. **Command routing (`AGENTS.md` Rule 14):** ViewCube preset clicks (`TOP`, `FRONT`, `BACK`, `LEFT`, `RIGHT`, `BOTTOM`, `Home`, context menu presets) MUST invoke registered engine commands (`app.run("view.*", ...)` / `app.run("zoom.extents", ...)`) so GUI, CLI, control channel, and MCP share identical behavior.
6. **Workspace lint & safety policy:** `#![forbid(unsafe_code)]`, zero `#[allow]` / `#[expect]` attributes, zero `unwrap`/`expect`/`panic` in non-test code, cognitive complexity `<= 30`.
7. **Legacy ViewCube/UCS contracts preserved:** In Top plan view (`cam.is_plan_top()`), `IconPlace::of` produces `z: None` with normalized 2D unit arms, clicking the `TOP` face executes `zoom.extents`, and `viewport_label` returns exact `tl!("+  |  Top  |  2D Wireframe")`.

---

## Architecture & Data Flow

```mermaid
flowchart TD
    Header["Drawing Header ($VIEWDIR, $TARGET, $VSCURRENT)"] --> Cam["L0: Camera3d::from_view_dir (geom/src/camera.rs)"]
    Header --> Style["L2: VisualStyle::parse (render/src/view3d.rs)"]
    Cam --> Branch{"Space::Model & (!is_plan_top || style != Wireframe2d)?"}
    Style --> Branch
    Branch -->|No| Fast2D["L2: Existing 2D Pipeline (depth_ordered = false)"]
    Branch -->|Yes| Pipe3D["L2: view3d::build_3d (painter's depth sort, shading, Kind::Mask, depth_ordered = style.needs_faces())"]
    Pipe3D --> DL["DisplayList"]
    DL --> GPU["L5: gpu.rs (MeshData::breaks interleaving)"]
    DL --> CPU["L5/L2: draw_list (egui CPU) & raster::render (tiny-skia PNG) & io (SVG/PDF)"]
    Input["L5: Shift+Middle / 3DORBIT / ViewCube"] -->|quiet drag| OrbitQuiet["L4: Session::orbit_quiet -> DocState::set_view_dir_quiet (+revision)"]
    Input -->|preset click| Cmds["L4: app.run('view.*', {}) -> set_view_dir + zoom_extents(projected_extents)"]
    OrbitQuiet --> Header
    Cmds --> Header
```

---

## File Map

| Layer | File | Responsibility |
|---|---|---|
| L0 | `crates/geom/src/camera.rs` | `Camera3d` (`TOP`, `from_view_dir`, `is_plan_top`, `project`, `project_with_depth`, `project_vec`, `depth`, `unproject_to_plane`, `orbit`, `view_label`) + 4 unit tests |
| L0 | `crates/geom/src/csg3d.rs` | Clean-room BSP-tree 3D CSG (`Mesh3d`, `BoolOp3d`, `CsgError`, `csg_boolean`, `slice_mesh` with closed caps, `mesh_mass_properties` signed-tetrahedra volume/area/centroid/inertia, `MAX_CSG_POLYS` guard) + 4 unit tests |
| L0 | `crates/geom/src/lib.rs` | Re-exports `Camera3d` and `pub mod csg3d` |
| L2 | `crates/render/src/display.rs` | Adds `pub depth_ordered: bool` to `DisplayList` |
| L2 | `crates/render/src/view3d.rs` | `VisualStyle`, `projected_extents`, `build_3d` (3D entity projection, OCS, `THICKNESS` side walls, recursive `Insert` expansion, two-light/Gooch/Grayscale/X-Ray/Hidden shading, back-to-front painter's sort) + 3 unit tests |
| L2 | `crates/render/src/pipeline.rs` | Dispatches `Space::Model` non-Top or non-`2dWireframe` builds to `view3d::build_3d` |
| L2 | `crates/render/src/lib.rs` | Re-exports `VisualStyle` and `projected_extents` |
| L4 | `crates/engine/src/select3d.rs` | Depth-ordered 3D picking (`pick_in_3d`, `pick_all_in_3d` with shaded face hits) and 3D window/crossing/polygon selection (`select_window_in_3d`, `select_polygon_in_3d`), dispatched from `select.rs` only for non-Top Model views |
| L4 | `crates/engine/src/snap3d.rs` | 3D OSNAP (`SnapHit3d`, `snap_in_3d`, `snap_all_in_3d` for `END`/`MID`/`CEN`/`NOD`/`NEA` preserving exact 3D Z) |
| L4 | `crates/engine/src/cmd/solid3d.rs` | `Mesh3d <-> PolyfaceMesh` / `Face3d` / extruded closed-loop conversion helpers |
| L4 | `crates/engine/src/cmd/inquiry/regions.rs` | Extends `UNION`, `SUBTRACT`, `INTERSECT`, and `MASSPROP` to 3D `PolyfaceMesh` solids while preserving 2D `Region` paths untouched |
| L4 | `crates/engine/src/cmd/ops3d.rs` | Implements `CONVTOSOLID` (`PolyfaceMesh` creation) and upgrades `SLICE` with exact capped `csg3d::slice_mesh` |
| L4 | `crates/engine/src/doc_state.rs` | `DocState::set_view_dir_quiet(&mut self, dir: Vec3)` |
| L4 | `crates/engine/src/session/zoom.rs` | `Session::camera3d`, `visual_style`, `orbit_active`, `orbit_quiet`, `set_view_dir_quiet`, `snap_3d`, `unproject_to_ucs_plane`; updates `zoom_extents` to use `cadcraft_render::projected_extents` in non-Top Model views |
| L4 | `crates/engine/src/cmd/views3d.rs` | `run_preset_view` auto-calls `s.zoom_extents()` when `!s.doc()?.model.is_empty()` |
| L4 Tests | `crates/engine/tests/it/view3d_milestone1.rs` | Integration tests for projected `zoom_extents`, quiet orbit undo isolation, and headless multi-style 3D rasterization |
| L4 Tests | `crates/engine/tests/it/view3d_milestone2_3.rs` | Integration tests for 3D depth-ordered picking, 3D window selection, 3D OSNAP, UCS unprojection, `CONVTOSOLID`, CSG `UNION`/`SUBTRACT`/`SLICE`, 3D `MASSPROP`, and DXF round-trip |
| L5 | `crates/ui-egui/src/gpu.rs` | `build_mesh_until` draw-order `breaks` when `list.depth_ordered` is true + unit test |
| L5 | `crates/ui-egui/src/canvas.rs` | `Shift`+Middle-drag 3D orbit (Model space), primary-drag orbit while `orbit_active()`, `CanvasState::snap3d` 3D point submission in `pick_command_point`, passes `app` to `viewport_label` |
| L5 | `crates/ui-egui/src/canvas/cursor.rs` | `effective_point` 3D branch: resolves `Session::snap_3d` (with screen-projected OSNAP marker) or `Session::unproject_to_ucs_plane` in non-Top Model views |
| L5 | `crates/ui-egui/src/canvas/grid.rs` | `draw_grid_3d` (projected UCS XY ground grid + infinite clipped 3D X/Y/Z axes) |
| L5 | `crates/ui-egui/src/canvas/widgets.rs` | Dynamic `viewport_label(app, p, rect)` and 3D colored `draw_ucs_icon` with blue Z arm (`#4c8bf5`) |
| L5 | `crates/ui-egui/src/viewcube.rs` | 3D projected ViewCube with 26 interactive hotspots (6 faces, 12 edges, 8 corners via `BEVEL=0.56` sub-patches + unified hover highlight, `apply_hotspot`, drag-orbit, rotating compass, context menu), `IconPlace::z` 3D projection + 10 unit tests |

---

## Exact Contracts

### Header System Variables (`cadcraft-doc`)
- `VIEWDIR`: `[f64; 3]` unit vector pointing from `TARGET` toward the camera (default `[0.0, 0.0, 1.0]`).
- `TARGET`: `[f64; 3]` camera target world point (default `[0.0, 0.0, 0.0]`).
- `VSCURRENT`: canonical string among `"2dWireframe"`, `"Wireframe"`, `"Hidden"`, `"Realistic"`, `"Conceptual"`, `"Shaded"`, `"Shaded with Edges"`, `"Shades of Gray"`, `"Sketchy"`, `"X-Ray"`.

### Key Public Types & Methods
- `cadcraft_geom::Camera3d`:
  - `Camera3d::from_view_dir(view_dir: Vec3, target: Vec3) -> Self` (right-handed: `right.cross(up) == view_dir`, Top = exact 2D identity).
  - `Camera3d::orbit(view_dir: Vec3, delta_az: f64, delta_el: f64) -> Vec3` (elevation clamped to `±89.5°`; starting at `±Z` pole enters `-Y` Front azimuth).
  - `Camera3d::view_label(view_dir: Vec3) -> &'static str` (`"Top"`, `"Bottom"`, `"Front"`, `"Back"`, `"Left"`, `"Right"`, `"SW Isometric"`, `"SE Isometric"`, `"NE Isometric"`, `"NW Isometric"`, or `"Custom View"`).
- `cadcraft_render::VisualStyle`: `parse(&str) -> Self`, `display_name(self) -> &'static str`, `needs_faces(self) -> bool`, `shows_edges(self) -> bool`.
- `cadcraft_render::DisplayList::depth_ordered: bool`: set to `style.needs_faces()` by `view3d::build_3d` (`true` for Hidden/Shaded/Realistic/Conceptual/ShadesOfGray/Sketchy/XRay, `false` for pure Wireframe and the 2D pipeline).
- `cadcraft_engine::Session`:
  - `camera3d(&self) -> Camera3d`
  - `visual_style(&self) -> String`
  - `orbit_active(&self) -> bool` (true when `self.running` is `"3DORBIT"` or `"3DFORBIT"`)
  - `orbit_quiet(&mut self, delta_az: f64, delta_el: f64)`
  - `set_view_dir_quiet(&mut self, dir: Vec3)`
- `cadcraft_ui_egui::viewcube::IconPlace`: fields `{ origin: Pos2, x: egui::Vec2, y: egui::Vec2, z: Option<egui::Vec2>, world: bool }`.

### Registered Engine Commands Used by UI
- Views: `view.top`, `view.bottom`, `view.front`, `view.back`, `view.left`, `view.right`, `view.swiso`, `view.seiso`, `view.neiso`, `view.nwiso`, `vpoint`, `view` (`option: "orthographic"`).
- Visual Styles: `vscurrent`, `vscurrent.2dwireframe`, `vscurrent.wireframe`, `vscurrent.hidden`, `vscurrent.realistic`, `vscurrent.conceptual`, `vscurrent.shaded`, `vscurrent.shadededges`, `vscurrent.shadesofgray`, `vscurrent.sketchy`, `vscurrent.xray`, `hide`.
- Orbit & UI: `3dorbit`, `3dforbit`, `zoom.extents`, `ui.toggle.viewcube`, `ui.toggle.ucsicon`.

---

## Common Gotchas

- **Do NOT omit `depth_ordered` breaks in GPU rendering:** `gpu.rs` batches all `tris` before `lines` within a break segment. Without breaks on `list.depth_ordered`, background wireframe edges bleed through foreground shaded triangles.
- **Keep `viewport_label` exact in Top + 2D Wireframe:** localization and UI tests check `tl!("+  |  Top  |  2D Wireframe")`; dynamic formatting must only run when `space == Space::Model && (!cam.is_plan_top() || style != Wireframe2d)`.
- **Edge-on ground grid in `draw_grid_3d`:** always guard XY grid projection with `cam.view_dir.dot(uz).abs() > 0.04` to avoid collapsing infinite grid lines into a horizontal streak in exact Front/Back/Left/Right views.
- **ViewCube `Layout::part_at` backward compatibility:** tests assert `l.part_at(l.center) == Some(Part::Face)` and `l.part_at(l.center + (0, -ring)) == Some(Part::Ring)`. Keep `CUBE_HALF = 22.0` so the Top face equals `l.face` (44×44).

---

## Verification Commands

```sh
cargo clippy --workspace --all-targets -- -D warnings
cargo xtask layers
cargo xtask assets
cargo xtask wasm
cargo test -p cadcraft-geom -p cadcraft-render -p cadcraft-engine -p cadcraft-ui-egui -p cadcraft-io -p cadcraft-cli
```

## Safe Extension Checklist (Milestone 2 / 3)
- When adding 3D picking/OSNAP (Milestone 2), project candidate points/segments through `Session::camera3d()` and unproject cursor picks onto the active UCS plane via `Camera3d::unproject_to_plane`, keeping the 2D `RTree` untouched when `cam.is_plan_top()`.
- When adding real B-Rep solids (`EntityKind::Solid3d`, Milestone 3), add a tessellation branch in `view3d::collect_entity` (L2) so every solid automatically inherits all 10 visual styles, GPU interleaving, and headless PNG/SVG/PDF export.
