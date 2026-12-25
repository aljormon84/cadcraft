use super::draw::draw_list;
use super::grid::draw_grid;
use super::list::weights;
use super::{CadApp, Color32, Pos2, Rect, Rgb, Shape, Stroke, Tokens, Xf, pos2, vec2};

pub(super) fn tile_rects(app: &CadApp, full: Rect) -> Vec<(Rect, cadcraft_engine::ModelTile)> {
    let x = |f: f64| full.left() + full.width() * f.clamp(0.0, 1.0) as f32;
    let y = |f: f64| full.bottom() - full.height() * f.clamp(0.0, 1.0) as f32;
    app.session
        .model_tiles()
        .into_iter()
        .map(|t| (Rect::from_min_max(pos2(x(t.min.x), y(t.max.y)), pos2(x(t.max.x), y(t.min.y))).shrink(1.0), t))
        .collect()
}

/// The world ↔ screen transform of a model tile drawn in `r`.
pub(super) fn tile_xf(r: Rect, tile: &cadcraft_engine::ModelTile) -> Xf {
    Xf { rect: r, center: tile.view.center, scale: f64::from(r.height()) / tile.view.height.max(1e-12), twist: tile.view.twist }
}

/// The tiles other than the current one (each with its own view, clipped to it), then the
/// tile borders: thin, and heavy around the current tile.
pub(super) fn draw_tiles(app: &CadApp, ui: &egui::Ui, tiles: &[(Rect, cadcraft_engine::ModelTile)]) {
    let t = Tokens::get();
    let bg = Rgb(t.canvas.r(), t.canvas.g(), t.canvas.b());
    for (r, tile) in tiles.iter().filter(|(r, tile)| !tile.active && r.width() >= 1.0 && r.height() >= 1.0) {
        let p = ui.painter_at(*r);
        let xf = tile_xf(*r, tile);
        p.rect_filled(*r, 0.0, t.canvas);
        draw_grid(app, &p, &xf);
        if let Some(list) = &app.canvas.list {
            draw_list(&p, &xf, list, bg, weights(&app.session, xf.scale));
        }
        viewport_label(app, &p, *r);
    }
    let p = ui.painter();
    for (r, tile) in tiles {
        let (w, c) = if tile.active { (2.0, t.accent) } else { (1.0, t.border) };
        p.rect_stroke(*r, 0.0, Stroke::new(w, c), egui::StrokeKind::Outside);
    }
}

/// A small padlock, drawn in code: body plus shackle.
pub(super) fn draw_lock(p: &egui::Painter, c: Pos2, color: Color32) {
    p.rect_filled(Rect::from_center_size(c + vec2(0.0, 1.5), vec2(7.0, 5.0)), 1.0, color);
    p.add(Shape::line(
        vec![pos2(c.x - 2.0, c.y - 1.0), pos2(c.x - 2.0, c.y - 4.0), pos2(c.x + 2.0, c.y - 4.0), pos2(c.x + 2.0, c.y - 1.0)],
        Stroke::new(1.2, color),
    ));
}

/// The UCS icon: its X and Y arms along the current UCS's axes (plus blue Z in 3D views),
/// with a square at the corner for the World UCS.
pub(super) fn draw_ucs_icon(p: &egui::Painter, at: &crate::viewcube::IconPlace) {
    let t = Tokens::get();
    let (o, x, y) = (at.origin, at.x, at.y);
    let arm = crate::viewcube::ARM;
    let is_3d = at.z.is_some();
    let (cx, cy) = if is_3d { (t.axis_x, t.axis_y) } else { (t.canvas_ink, t.canvas_ink) };
    let w = if is_3d { 1.3 } else { 1.0 };
    let f = egui::FontId::proportional(13.0);
    if !is_3d || x.length() > 0.15 {
        p.line_segment([o, o + x * arm], Stroke::new(w, cx));
        p.text(o + x * (arm + 10.0), egui::Align2::CENTER_CENTER, crate::tl!("X"), f.clone(), cx);
    }
    if !is_3d || y.length() > 0.15 {
        p.line_segment([o, o + y * arm], Stroke::new(w, cy));
        p.text(o + y * (arm + 10.0), egui::Align2::CENTER_CENTER, crate::tl!("Y"), f.clone(), cy);
    }
    if at.world && (!is_3d || (x.x * y.y - x.y * y.x).abs() > 0.15) {
        let h = 4.5;
        let square = vec![o + (x + y) * h, o + (x - y) * h, o - (x + y) * h, o - (x - y) * h];
        p.add(Shape::closed_line(square, Stroke::new(1.0, t.canvas_ink)));
    }
    if let Some(z) = at.z
        && z.length() > 0.15
    {
        let z_col = Color32::from_rgb(0x4c, 0x8b, 0xf5);
        p.line_segment([o, o + z * arm], Stroke::new(1.3, z_col));
        p.text(o + z * (arm + 10.0), egui::Align2::CENTER_CENTER, "Z", f, z_col);
    }
}

pub(super) fn viewport_label(app: &CadApp, p: &egui::Painter, rect: Rect) {
    let t = Tokens::get();
    let at = pos2(rect.left() + 10.0, rect.top() + 8.0);
    let cam = app.session.camera3d();
    let style = cadcraft_render::VisualStyle::parse(&app.session.visual_style());
    let text = if app.session.space() != cadcraft_doc::Space::Model || (cam.is_plan_top() && style == cadcraft_render::VisualStyle::Wireframe2d) {
        crate::tl!("+  |  Top  |  2D Wireframe").to_string()
    } else {
        format!("+  |  {}  |  {}", cadcraft_geom::Camera3d::view_label(cam.view_dir), style.display_name())
    };
    p.text(at, egui::Align2::LEFT_TOP, text, crate::theme::small(), t.canvas_ink);
}

pub(super) fn draw_viewcube(app: &mut CadApp, ui: &mut egui::Ui, rect: Rect) {
    let l = crate::viewcube::Layout::new(rect);
    let p = ui.painter_at(rect);
    crate::viewcube::show(app, ui, &l);
    // UCS pill: the current UCS's name and a down chevron, drawn as lines rather than a "⌄"
    // glyph that a UI font may lack (it showed as a box, #1541).
    let pill = l.pill;
    p.rect_filled(pill, 8.0, Color32::from_rgb(0x48, 0x50, 0x5c));
    let ink = Tokens::DARK.canvas_ink;
    let label = p.layout_no_wrap(ucs_pill_text(app), crate::theme::small(), ink);
    let (gap, chevron) = (4.0, 6.0);
    let left = pill.center().x - (label.size().x + gap + chevron) / 2.0;
    let mid = pill.center().y;
    p.galley(pos2(left, mid - label.size().y / 2.0), label.clone(), ink);
    let x = left + label.size().x + gap;
    p.line(vec![pos2(x, mid - 1.5), pos2(x + chevron / 2.0, mid + 1.5), pos2(x + chevron, mid - 1.5)], Stroke::new(1.2, ink));
}

/// The ViewCube pill's label: WCS, or the current UCS's name (cut short); the menu arrow is drawn
/// beside it as lines (#1541).
fn ucs_pill_text(app: &CadApp) -> String {
    let (u, name) = app.session.ucs_named();
    if u.is_world() && name.is_empty() {
        return crate::tl!("WCS").to_string();
    }
    let n = if name.is_empty() { crate::tl!("Unnamed").to_string() } else { name };
    if n.chars().count() > 8 { n.chars().take(7).chain(std::iter::once('…')).collect() } else { n }
}
