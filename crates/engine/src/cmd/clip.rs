//! IMAGECLIP and unified CLIP: clipping boundaries for raster images, and a single CLIP
//! entry point that dispatches to XCLIP (block/xref references), IMAGECLIP (images) or VPCLIP
//! (layout viewports).

use cadcraft_doc::{Common, Drawing, EntityKind, Handle, Image, Space};
use cadcraft_geom::{PolyVertex, Vec2};
use serde_json::{Value, json};

use super::curves::{self, handle_value};
use super::helpers::lwpoly;
use super::{CommandSpec, bad, bool_or, find_command, has_doc, points_param, str_param, targets};
use crate::{Accept, EngineError, Input, Interactive, Prompt, Result, Session, Step};

pub fn specs() -> Vec<CommandSpec> {
    vec![
        CommandSpec::new("imageclip", "Clip Image", run_imageclip)
            .menu(&["Modify", "Clip", "Image"])
            .alias(&["icl"])
            .params(
                "{handle? (image; default: the selected one), points?: [[x, y], …], rect?: [[x1, y1], [x2, y2]], object?: handle, on?: bool, off?: bool, delete?: bool, generate_polyline?: bool} → {handle, clip?, enabled?, polyline?}",
            )
            .enabled(has_doc)
            .interactive(|_| Ok(Box::new(ImageclipM::default()))),
        CommandSpec::new("clip", "Clip", run_clip)
            .alias(&["cl"])
            .params("{handle?, ... (dispatches to xclip, imageclip or vpclip based on the target entity)}")
            .enabled(has_doc)
            .interactive(|_| Ok(Box::new(ClipM::default()))),
    ]
}

fn object_boundary_points(d: &Drawing, h: Handle) -> Result<Vec<Vec2>> {
    let e = d.entity(h).ok_or_else(|| bad("clip", format!("object {} not found", h.hex())))?;
    cadcraft_render::clip::boundary_polygon(&e.kind)
        .ok_or_else(|| bad("clip", "selected object is not a closed curve (must be a closed polyline, circle, ellipse or spline with area)"))
}

fn image_pixel_to_world(img: &Image, px: Vec2) -> Vec2 {
    img.insert.xy() + img.u.xy() * (px.x * img.pixel_size.x) + img.v.xy() * (px.y * img.pixel_size.y)
}

fn image_world_to_pixel(img: &Image, w: Vec2) -> Option<Vec2> {
    let rel = w - img.insert.xy();
    let ux = img.u.xy() * img.pixel_size.x;
    let vy = img.v.xy() * img.pixel_size.y;
    let det = ux.cross(vy);
    if det.abs() < 1e-12 {
        return None;
    }
    Some(Vec2::new(rel.cross(vy) / det, ux.cross(rel) / det))
}

fn rect_points(p0: Vec2, p1: Vec2) -> Vec<Vec2> {
    vec![p0, Vec2::new(p1.x, p0.y), p1, Vec2::new(p0.x, p1.y)]
}

fn parse_boundary_points(cmd: &str, s: &Session, p: &Value) -> Result<Vec<Vec2>> {
    if let Some(o) = p.get("object") {
        let oh = handle_value(o).ok_or_else(|| bad(cmd, "`object` must be a handle"))?;
        object_boundary_points(s.doc()?, oh)
    } else if let Some(rect) = points_param(p, "rect").or_else(|| points_param(p, "rectangle")) {
        if rect.len() != 2 {
            return Err(bad(cmd, "`rect` requires exactly 2 corner points [[x1, y1], [x2, y2]]"));
        }
        Ok(rect_points(rect[0], rect[1]))
    } else if let Some(pts) = points_param(p, "points") {
        if pts.len() < 3 {
            return Err(bad(cmd, "`points` requires at least 3 vertices"));
        }
        Ok(pts)
    } else {
        Err(bad(cmd, "provide `points`, `rect`, `object`, `on`, `off`, `delete`, or `generate_polyline`"))
    }
}

pub fn run_imageclip(s: &mut Session, p: &Value) -> Result<Value> {
    let cmd = "imageclip";
    let d = s.doc()?;
    let ih = match str_param(p, "handle") {
        Some(h) => Handle::parse_hex(h).ok_or_else(|| bad(cmd, format!("invalid handle `{h}`")))?,
        None => targets(s, p)?
            .into_iter()
            .find(|h| d.entity(*h).is_some_and(|e| matches!(e.kind, EntityKind::Image(_))))
            .ok_or_else(|| bad(cmd, "no image given (pass `handle` or select an image)"))?,
    };
    let Some(EntityKind::Image(mut img)) = d.entity(ih).map(|e| e.kind.clone()) else {
        return Err(bad(cmd, "selected object is not an image"));
    };
    if bool_or(p, "delete", false) {
        if img.clip.is_empty() && !img.clipping {
            return Err(bad(cmd, "the image has no clipping boundary to delete"));
        }
        img.clip.clear();
        img.clipping = false;
        s.doc_mut()?.modify_entity(ih, |e| e.kind = EntityKind::Image(img))?;
        return Ok(json!({ "handle": ih.hex(), "clip": Value::Null }));
    }
    if bool_or(p, "on", false) || bool_or(p, "off", false) {
        if img.clip.is_empty() {
            return Err(bad(cmd, "the image has no clipping boundary"));
        }
        let enabled = bool_or(p, "on", false);
        img.clipping = enabled;
        s.doc_mut()?.modify_entity(ih, |e| e.kind = EntityKind::Image(img))?;
        return Ok(json!({ "handle": ih.hex(), "enabled": enabled }));
    }
    if bool_or(p, "generate_polyline", false) {
        if img.clip.is_empty() {
            return Err(bad(cmd, "the image has no clipping boundary"));
        }
        let w_pts: Vec<Vec2> = img.clip.iter().map(|px| image_pixel_to_world(&img, *px)).collect();
        let poly = lwpoly(w_pts.iter().map(|pt| PolyVertex::new(*pt)).collect(), true);
        let space = s.doc()?.space_of(ih).unwrap_or(Space::Model);
        let ph = s.doc_mut()?.add(&space, Common::default(), poly)?;
        return Ok(json!({ "handle": ih.hex(), "polyline": ph.hex() }));
    }
    let world_pts = parse_boundary_points(cmd, s, p)?;
    let mut pixel_pts = Vec::with_capacity(world_pts.len());
    for w in &world_pts {
        pixel_pts.push(image_world_to_pixel(&img, *w).ok_or_else(|| bad(cmd, "image coordinate transform is degenerate"))?);
    }
    img.clip.clone_from(&pixel_pts);
    img.clipping = true;
    s.doc_mut()?.modify_entity(ih, |e| e.kind = EntityKind::Image(img))?;
    Ok(json!({
        "handle": ih.hex(),
        "points": pixel_pts.iter().map(|pt| [pt.x, pt.y]).collect::<Vec<_>>(),
    }))
}

/// Forward a CLIP call onto `xclip`, translating legacy `rect`/`on`/`off`/`delete`/`generate_polyline`
/// keys into upstream `xclip`'s `option`/`rectangle`/`polyline` form when needed.
fn forward_to_xclip(s: &mut Session, p: &Value) -> Result<Value> {
    let spec = find_command("xclip").ok_or_else(|| bad("clip", "xclip command is not available"))?;
    if p.get("option").is_some() || p.get("rectangle").is_some() || p.get("polyline").is_some() {
        return (spec.run)(s, p);
    }
    let mut mapped = p.as_object().cloned().unwrap_or_default();
    if bool_or(p, "delete", false) {
        mapped.insert("option".into(), json!("delete"));
    } else if bool_or(p, "on", false) {
        mapped.insert("option".into(), json!("on"));
    } else if bool_or(p, "off", false) {
        mapped.insert("option".into(), json!("off"));
    } else if bool_or(p, "generate_polyline", false) {
        mapped.insert("option".into(), json!("polyline"));
    } else {
        if let Some(rect) = mapped.remove("rect") {
            mapped.insert("rectangle".into(), rect);
        }
        if let Some(obj) = mapped.remove("object") {
            mapped.insert("polyline".into(), obj);
        }
    }
    (spec.run)(s, &Value::Object(mapped))
}

pub fn run_clip(s: &mut Session, p: &Value) -> Result<Value> {
    let d = s.doc()?;
    let h = match str_param(p, "handle") {
        Some(h) => Handle::parse_hex(h).ok_or_else(|| bad("clip", format!("invalid handle `{h}`")))?,
        None => *targets(s, p)?.first().ok_or_else(|| bad("clip", "no object given (pass `handle` or select an object)"))?,
    };
    let Some(e) = d.entity(h) else {
        return Err(bad("clip", format!("object {} not found", h.hex())));
    };
    match &e.kind {
        EntityKind::Insert(_) => forward_to_xclip(s, p),
        EntityKind::Image(_) => run_imageclip(s, p),
        EntityKind::Viewport(_) => {
            let spec = find_command("vpclip").ok_or_else(|| bad("clip", "vpclip command is not available"))?;
            (spec.run)(s, p)
        }
        _ => Err(bad("clip", "CLIP operates on external references, blocks, images, or viewports")),
    }
}

#[derive(Default)]
struct ImageclipM {
    stage: ImageclipStage,
}

#[derive(Default)]
enum ImageclipStage {
    #[default]
    Select,
    Option(Handle),
    BoundaryType(Handle),
    FirstCorner(Handle),
    SecondCorner(Handle, Vec2),
    PolygonFirst(Handle),
    PolygonNext(Handle, Vec<Vec2>),
    SelectPolyline(Handle),
}

impl ImageclipM {
    fn handle_option(&mut self, s: &mut Session, h: Handle, i: &Input) -> Result<Step> {
        match i {
            Input::Keyword(k) | Input::Text(k) => match k.trim().to_ascii_lowercase().as_str() {
                "on" => {
                    run_imageclip(s, &json!({ "handle": h.hex(), "on": true }))?;
                    s.echo("Image clipping turned ON.");
                    Ok(Step::Done)
                }
                "off" | "of" => {
                    run_imageclip(s, &json!({ "handle": h.hex(), "off": true }))?;
                    s.echo("Image clipping turned OFF.");
                    Ok(Step::Done)
                }
                "delete" | "d" => {
                    run_imageclip(s, &json!({ "handle": h.hex(), "delete": true }))?;
                    s.echo("Image clipping boundary deleted.");
                    Ok(Step::Done)
                }
                "new boundary" | "new" | "n" => {
                    self.stage = ImageclipStage::BoundaryType(h);
                    Ok(Step::Continue)
                }
                _ => {
                    self.stage = ImageclipStage::Option(h);
                    Err(EngineError::Other("Invalid option keyword.".into()))
                }
            },
            Input::Enter => {
                self.stage = ImageclipStage::BoundaryType(h);
                Ok(Step::Continue)
            }
            _ => {
                self.stage = ImageclipStage::Option(h);
                Ok(Step::Continue)
            }
        }
    }

    fn handle_boundary_type(&mut self, h: Handle, i: &Input) -> Result<Step> {
        match i {
            Input::Point(p) => {
                self.stage = ImageclipStage::SecondCorner(h, *p);
                Ok(Step::Continue)
            }
            Input::Keyword(k) | Input::Text(k) => match k.trim().to_ascii_lowercase().as_str() {
                "select polyline" | "select" | "s" => {
                    self.stage = ImageclipStage::SelectPolyline(h);
                    Ok(Step::Continue)
                }
                "polygonal" | "p" => {
                    self.stage = ImageclipStage::PolygonFirst(h);
                    Ok(Step::Continue)
                }
                "rectangular" | "r" => {
                    self.stage = ImageclipStage::FirstCorner(h);
                    Ok(Step::Continue)
                }
                _ => {
                    self.stage = ImageclipStage::BoundaryType(h);
                    Err(EngineError::Other("Invalid boundary option.".into()))
                }
            },
            Input::Enter => {
                self.stage = ImageclipStage::FirstCorner(h);
                Ok(Step::Continue)
            }
            _ => {
                self.stage = ImageclipStage::BoundaryType(h);
                Ok(Step::Continue)
            }
        }
    }
}

impl Interactive for ImageclipM {
    fn name(&self) -> &'static str {
        "IMAGECLIP"
    }
    fn prompt(&self, _s: &Session) -> Prompt {
        match &self.stage {
            ImageclipStage::Select => Prompt::new("Select image to clip", Accept::SELECT),
            ImageclipStage::Option(_) => {
                Prompt::new("Enter image clipping option", Accept::TEXT).kw(&["ON", "OFf", "Delete", "New boundary"]).default("New boundary")
            }
            ImageclipStage::BoundaryType(_) => {
                Prompt::new("Specify clipping boundary", Accept::POINT).kw(&["Select polyline", "Polygonal", "Rectangular"]).default("Rectangular")
            }
            ImageclipStage::FirstCorner(_) => Prompt::new("Specify first corner", Accept::POINT),
            ImageclipStage::SecondCorner(_, p0) => Prompt::new("Specify opposite corner", Accept::POINT).corner(*p0),
            ImageclipStage::PolygonFirst(_) => Prompt::new("Specify first point", Accept::POINT),
            ImageclipStage::PolygonNext(_, pts) => {
                Prompt::new("Specify next point or press Enter to close", Accept::POINT).kw(&["Undo"]).base_opt(pts.last().copied())
            }
            ImageclipStage::SelectPolyline(_) => Prompt::new("Select closed polyline or curve", Accept::SELECT),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        let stage = std::mem::take(&mut self.stage);
        match stage {
            ImageclipStage::Select => {
                let is_img = |h: Handle| s.doc().is_ok_and(|d| d.entity(h).is_some_and(|e| matches!(e.kind, EntityKind::Image(_))));
                let h = match &i {
                    Input::Point(p) => curves::pick_at(s, *p).filter(|h| is_img(*h)),
                    Input::Pick(hs) => hs.iter().copied().find(|h| is_img(*h)),
                    _ => None,
                };
                let Some(h) = h else {
                    if matches!(i, Input::Enter) {
                        return Ok(Step::Done);
                    }
                    self.stage = ImageclipStage::Select;
                    s.echo("Select a raster image.");
                    return Ok(Step::Continue);
                };
                let clipped = s.doc()?.entity(h).is_some_and(|e| matches!(&e.kind, EntityKind::Image(img) if !img.clip.is_empty()));
                self.stage = if clipped { ImageclipStage::Option(h) } else { ImageclipStage::BoundaryType(h) };
                Ok(Step::Continue)
            }
            ImageclipStage::Option(h) => self.handle_option(s, h, &i),
            ImageclipStage::BoundaryType(h) => self.handle_boundary_type(h, &i),
            ImageclipStage::FirstCorner(h) => {
                if let Input::Point(p) = i {
                    self.stage = ImageclipStage::SecondCorner(h, p);
                } else {
                    self.stage = ImageclipStage::FirstCorner(h);
                }
                Ok(Step::Continue)
            }
            ImageclipStage::SecondCorner(h, p0) => {
                if let Input::Point(p1) = i {
                    run_imageclip(s, &json!({ "handle": h.hex(), "rect": [[p0.x, p0.y], [p1.x, p1.y]] }))?;
                    return Ok(Step::Done);
                }
                self.stage = ImageclipStage::SecondCorner(h, p0);
                Ok(Step::Continue)
            }
            ImageclipStage::PolygonFirst(h) => {
                if let Input::Point(p) = i {
                    self.stage = ImageclipStage::PolygonNext(h, vec![p]);
                } else {
                    self.stage = ImageclipStage::PolygonFirst(h);
                }
                Ok(Step::Continue)
            }
            ImageclipStage::PolygonNext(h, mut pts) => match i {
                Input::Point(p) => {
                    pts.push(p);
                    self.stage = ImageclipStage::PolygonNext(h, pts);
                    Ok(Step::Continue)
                }
                Input::Keyword(k) if k.eq_ignore_ascii_case("undo") => {
                    pts.pop();
                    self.stage = if pts.is_empty() { ImageclipStage::PolygonFirst(h) } else { ImageclipStage::PolygonNext(h, pts) };
                    Ok(Step::Continue)
                }
                Input::Enter => {
                    if pts.len() < 3 {
                        self.stage = ImageclipStage::PolygonNext(h, pts);
                        return Err(EngineError::Other("At least 3 points are required for a polygonal boundary.".into()));
                    }
                    let json_pts: Vec<[f64; 2]> = pts.iter().map(|pt| [pt.x, pt.y]).collect();
                    run_imageclip(s, &json!({ "handle": h.hex(), "points": json_pts }))?;
                    Ok(Step::Done)
                }
                _ => {
                    self.stage = ImageclipStage::PolygonNext(h, pts);
                    Ok(Step::Continue)
                }
            },
            ImageclipStage::SelectPolyline(h) => {
                let oh = match &i {
                    Input::Point(p) => curves::pick_at(s, *p),
                    Input::Pick(hs) => hs.first().copied(),
                    _ => None,
                };
                if let Some(oh) = oh {
                    run_imageclip(s, &json!({ "handle": h.hex(), "object": oh.hex() }))?;
                    return Ok(Step::Done);
                }
                self.stage = ImageclipStage::SelectPolyline(h);
                Ok(Step::Continue)
            }
        }
    }
}

#[derive(Default)]
struct ClipM {
    inner: Option<Box<dyn Interactive>>,
}

impl Interactive for ClipM {
    fn name(&self) -> &'static str {
        "CLIP"
    }
    fn prompt(&self, s: &Session) -> Prompt {
        match &self.inner {
            Some(m) => m.prompt(s),
            None => Prompt::new("Select object to clip (xref, block, image, or viewport)", Accept::SELECT),
        }
    }
    fn input(&mut self, s: &mut Session, i: Input) -> Result<Step> {
        if let Some(m) = &mut self.inner {
            return m.input(s, i);
        }
        let h = match &i {
            Input::Point(p) => curves::pick_at(s, *p),
            Input::Pick(hs) => hs.first().copied(),
            Input::Enter => return Ok(Step::Done),
            _ => None,
        };
        let Some(h) = h else {
            s.echo("Select an xref, block reference, raster image, or layout viewport.");
            return Ok(Step::Continue);
        };
        let Some(kind) = s.doc()?.entity(h).map(|e| e.kind.clone()) else {
            return Ok(Step::Continue);
        };
        match kind {
            EntityKind::Image(_) => {
                let mut m = ImageclipM::default();
                let step = m.input(s, Input::Pick(vec![h]))?;
                self.inner = Some(Box::new(m));
                Ok(step)
            }
            EntityKind::Insert(_) => {
                let Some(factory) = find_command("xclip").and_then(|spec| spec.interactive) else {
                    return Err(bad("clip", "xclip is not available"));
                };
                let mut m = factory(s)?;
                let step = m.input(s, Input::Pick(vec![h]))?;
                self.inner = Some(m);
                Ok(step)
            }
            EntityKind::Viewport(_) => {
                let Some(factory) = find_command("vpclip").and_then(|spec| spec.interactive) else {
                    return Err(bad("clip", "vpclip is not available"));
                };
                let mut m = factory(s)?;
                let step = m.input(s, Input::Pick(vec![h]))?;
                self.inner = Some(m);
                Ok(step)
            }
            _ => {
                s.echo("Selected object cannot be clipped (select an xref, block, image, or viewport).");
                Ok(Step::Continue)
            }
        }
    }
}
