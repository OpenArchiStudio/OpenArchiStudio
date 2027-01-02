//! Sheets: paper with an optional title block, and views placed on it at a scale. A sheet is drawn once,
//! at [`DENSITY`] px per paper mm, as a display list in paper pixels: what the PNG, the PDF and the
//! desktop's sheet view show. Each view on it is drawn as its own view draws it, moved onto the
//! paper and made the viewport's to pick, and titled under it; a section's picture of what lies
//! beyond, and the 3D view's, go in as images. A schedule is a ruled table under its title, the
//! size its lettering makes it. Text notes go on the paper itself.

use crate::font;
use crate::geom::P2;
use crate::graphics;
use crate::graphics::Look;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Key;
use crate::model::Model;
use crate::model::Schedule;
use crate::model::Viewport;
use crate::pen::Pen;
use crate::render;
use crate::render::Drawing;
use crate::render::PAPER;
use crate::render::Part;
use crate::render::Prim;
use crate::render::Rgb;
use crate::render::View;
use crate::schedule;
use crate::table;
use crate::view3d;
pub use openarchistudio_model::sheet::*;
use std::borrow::Cow;

pub mod detail;

mod ink;
pub mod panel;
mod title;
mod update;
pub use update::{drawing_status, prepare_drawings, with_displayed_drawings};
mod reuse;
pub use reuse::{PlacedPlans, preview};

/// Room around what a view shows, on paper, for grid bubbles and the like: mm.
const ROOM: f64 = 12.0;

const INK: Rgb = Rgb(25, 25, 25);

/// A schedule's lettering and its title's, px: 2.5 mm and 3.5 mm on paper.
const CELL_TEXT: f32 = 12.5;

const TITLE_TEXT: f32 = 17.5;

/// A schedule's rows and its title's, and the room either side of a cell's text, px.
pub const ROW: f32 = 30.0;

pub const TITLE_ROW: f32 = 45.0;

const PAD: f32 = 10.0;

/// Paper mm (from the bottom left corner, y up) to the sheet drawing's pixels.
fn page(paper: P2) -> View {
    View {
        angle: 0.0,
        scale: DENSITY,
        cx: paper.0 / 2.0,
        cy: paper.1 / 2.0,
        width: (paper.0 * DENSITY).round() as u32,
        height: (paper.1 * DENSITY).round() as u32,
    }
}

/// View `view` at 1 : `scale` on paper: the frame its drawing gets, `ROOM` mm around what it shows
/// (a 3D view's picture, as large as the model comes out); a schedule's, its table's.
pub fn framing(m: &Model, view: impl Key, scale: f64) -> Option<View> {
    framing_in(m, &Work::new(), view, scale)
}

/// What a sheet's sections and elevations ask of the whole model, made once a sheet when the first asks.
type Work = std::cell::OnceCell<render::SectionWork>;

/// [`framing`], a section's of `work`.
fn framing_in(m: &Model, work: &Work, view: impl Key, scale: f64) -> Option<View> {
    let k = DENSITY / scale;
    let view = m.guid(view);
    let angle = render::view_angle(m, view);
    if let Some([a, b]) = render::saved_bounds(m, view) {
        let P2(cx, cy) = (a + b) * 0.5;
        let P2(w, h) = (b - a) * k;
        return Some(View { angle, scale: k, cx, cy, width: w.round().max(1.) as u32, height: h.round().max(1.) as u32 });
    }
    let mut heads = Vec::new();
    let pts: Vec<P2> = match m.elements.get(view)? {
        // A plan turned to true north takes the paper it turned takes: its points as they lie on the sheet.
        Element::Level(_) | Element::PlanView(_) => {
            let (points, marks) = render::plan_bounds(m, view, scale, false);
            heads = marks;
            points.into_iter().map(|p| turn(p, angle)).collect()
        }
        Element::Section(_) | Element::Elevation(_) => {
            render::section_extent(m, work.get_or_init(|| render::SectionWork::new(m)), view, k, 1.0)?.to_vec()
        }
        Element::DetailView(_) => render::detail_extent(m, view)?.into_iter().map(|p| turn(p, angle)).collect(),
        Element::Schedule(sc) => {
            let (width, height) = table_size(&sc.name, &table_of(m, m.elements.id(view), sc));
            return Some(View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width, height });
        }
        Element::PanelSchedule(ps) => {
            let (width, height) = panel::size(m, ps)?;
            return Some(View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width, height });
        }
        // A rebar detail draws its own picture, at the scale it is placed at.
        Element::RebarDetail(rd) => {
            let (width, height) = detail::size(m, rd, k)?;
            return Some(View { angle: 0.0, scale: k, cx: 0.0, cy: 0.0, width, height });
        }
        Element::View3D(v) => {
            if let Some(doc) = &v.document {
                return Some(doc.frame(k));
            }
            let cam = view3d::camera_in(m, v.azimuth, v.elevation, k, ROOM * DENSITY, &Look::of(m, view));
            return Some(View { angle: 0.0, scale: k, cx: 0.0, cy: 0.0, width: cam.width, height: cam.height });
        }
        _ => return None,
    };
    let (mut lo, mut hi) = match pts.first() {
        Some(&first) => pts.iter().fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))),
        None => (P2(-5000.0, -5000.0), P2(5000.0, 5000.0)),
    };
    // ROOM is already reserved for symbols on every edge. Extend only the edges
    // a head crosses, allowing one extra drawing pixel for the stroke.
    let inset = (ROOM * DENSITY - 1.0) / k;
    for head in heads {
        let p = turn(head, angle);
        lo = P2(lo.0.min(p.0 + inset), lo.1.min(p.1 + inset));
        hi = P2(hi.0.max(p.0 - inset), hi.1.max(p.1 - inset));
    }
    let side = |d: f64| ((d * k + 2.0 * ROOM * DENSITY).ceil().clamp(1.0, f64::from(u32::MAX))) as u32;
    let c = turn(P2((lo.0 + hi.0) / 2.0, (lo.1 + hi.1) / 2.0), -angle);
    Some(View { angle, scale: k, cx: c.0, cy: c.1, width: side(hi.0 - lo.0), height: side(hi.1 - lo.1) })
}

/// `p` turned `angle` degrees counter-clockwise about the origin.
fn turn(p: P2, angle: f64) -> P2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    P2(p.0 * cos - p.1 * sin, p.0 * sin + p.1 * cos)
}

/// How much paper view `view` takes at 1 : `scale`, mm.
pub fn size(m: &Model, view: impl Key, scale: f64) -> Option<P2> {
    framing(m, view, scale).map(|v| P2(f64::from(v.width) / DENSITY, f64::from(v.height) / DENSITY))
}

/// How much paper schedule `sc` takes, mm: its own table's size, for one not yet in the model (a
/// built-in schedule dragged onto a sheet before it becomes the project's).
pub fn schedule_size(m: &Model, sc: &Schedule) -> P2 {
    let (width, height) = table_size(&sc.name, &table_of(m, None, sc));
    P2(f64::from(width) / DENSITY, f64::from(height) / DENSITY)
}

/// The title block on sheet `sheet`, mm on its paper: its least and greatest corners, round what it draws; none where the
/// sheet has none.
pub fn title_frame(m: &Model, sheet: impl Key) -> Option<[P2; 2]> {
    let (_, a) = m.title_block_on(sheet)?;
    let f = m.objects.get(&a.object)?;
    let values = crate::object::title_block::values_on(m, a, f).ok()?;
    crate::object::annotation::bounds(f, &values).ok().flatten()
}

/// The ends and corners of the lines of the title block on sheet `sheet`, on paper in mm: what a dragged schedule's corner
/// snaps to, as Revit's snaps to a title block's lines. None for a sheet without one.
pub fn title_corners(m: &Model, sheet: impl Key) -> Vec<P2> {
    let Some((_, a)) = m.title_block_on(sheet) else { return Vec::new() };
    let Some(f) = m.objects.get(&a.object) else { return Vec::new() };
    let Ok(values) = crate::object::title_block::values_on(m, a, f) else { return Vec::new() };
    let Ok(marks) = crate::object::annotation::marks(f, &values) else { return Vec::new() };
    let mut out: Vec<P2> = Vec::new();
    for mark in marks {
        if let crate::object::annotation::PaperMark::Line { pts, .. } = mark {
            for p in pts {
                if !out.iter().any(|q| (q.0 - p.0).abs() < 1e-6 && (q.1 - p.1).abs() < 1e-6) {
                    out.push(p);
                }
            }
        }
    }
    out
}

/// Whether any viewport of `view` takes its view's scale and hasn't `scale` yet: what `scale` asks before it
/// changes the model, so a scale a view already has leaves it as it was, with no undo step of its own.
pub fn follows_scale(m: &Model, view: impl Key, scale: f64) -> bool {
    let view = m.guid(view);
    m.elements
        .values()
        .any(|e| matches!(e, Element::Viewport(vp) if vp.view == view && !vp.manual_update && vp.follow_scale && vp.scale != scale))
}

/// Every viewport of `view` that takes its view's scale takes `scale`: a viewport placed at its view's own scale
/// follows it as it changes, as it does in Revit, and one placed at a scale of its own keeps that one.
pub fn follow_scale(m: &mut Model, view: impl Key, scale: f64) {
    let view = m.guid(view);
    // Only those that differ, so a command that changes nothing leaves the model as it was.
    let placed: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Viewport(vp) if vp.view == view && !vp.manual_update && vp.follow_scale && vp.scale != scale))
        .map(|(id, _)| *id)
        .collect();
    for id in placed {
        let Some(Element::Viewport(old)) = m.elements.get(id) else { continue };
        let shift = if old.anchor == 4 {
            P2(0., 0.)
        } else {
            match (placed_size(m, old, old.scale), placed_size(m, old, scale)) {
                (Some(a), Some(b)) => anchor_offset(old.anchor, old.angle, a - b),
                _ => P2(0., 0.),
            }
        };
        if let Some(Element::Viewport(vp)) = m.elements.get_mut(id) {
            vp.at = vp.at + shift;
            vp.scale = scale;
        }
    }
}

/// Offset of a drawing's anchor from the centre, after rotation, in paper mm.
pub fn anchor_offset(index: u8, angle: f64, size: P2) -> P2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    let x = (f64::from(index % 3) - 1.) * size.0 * 0.5;
    let y = (1. - f64::from(index / 3)) * size.1 * 0.5;
    P2(x * cos - y * sin, x * sin + y * cos)
}

/// A placed view's scale when none is given: its own, or, for an unscaled 3D view, the finest
/// offered project scale from the default up at which [`spot`] finds it and its title a place in the
/// sheet's room, clear of the views there and the title block (or in the title block's drawing
/// area). If none fits, use the coarsest offered scale. Assigned view and template scales are kept.
pub fn default_scale(m: &Model, sheet: impl Key, view: impl Key, angle: f64) -> f64 {
    let own = graphics::scale_of(m, view);
    let assigned = graphics::graphics_of(m, view).is_some_and(|g| g.resolved(m).scale.is_some());
    if assigned || !matches!(m.elements.get(view), Some(Element::View3D(_))) {
        return own;
    }
    let sheet = m.guid(sheet);
    let mut scales: Vec<f64> = m.units.scales().iter().copied().filter(|n| *n >= own).collect();
    scales.sort_by(f64::total_cmp);
    scales.iter().copied().find(|n| free_spot(m, sheet, view, *n, angle, None).is_some()).or_else(|| scales.last().copied()).unwrap_or(own)
}

/// Viewport `id`'s view frame, and where that frame's top left corner sits in its sheet's drawing,
/// px: a point `p` of the view is at `frame.px(p)` plus that corner.
pub fn frame(m: &Model, id: impl Key) -> Option<(View, (f32, f32))> {
    let Some(Element::Viewport(v)) = m.elements.get(id) else { return None };
    if v.manual_update {
        return frame_at(m, v, update::frozen(v)?);
    }
    if let Some(content) = m.derived.drawings.get(m, m.elements.id(id)?) {
        return frame_at(m, v, content.view);
    }
    frame_in(m, &Work::new(), id)
}

/// Viewport `id`'s four corners on its paper, mm, turned about its `at` as it is: top left, top right,
/// bottom right, bottom left of the plain frame. None when it isn't a viewport or its view can't be framed.
pub fn corners(m: &Model, id: impl Key) -> Option<[P2; 4]> {
    let Some(Element::Viewport(vp)) = m.elements.get(id) else { return None };
    let P2(w, h) = placed_size(m, vp, vp.scale)?;
    let (sin, cos) = crate::render::sin_cos_degrees(vp.angle);
    let (sin, cos) = (f64::from(sin), f64::from(cos));
    let at = |(x, y): (f64, f64)| P2(vp.at.0 + x * cos - y * sin, vp.at.1 + x * sin + y * cos);
    let (w, h) = (w / 2.0, h / 2.0);
    Some([at((-w, h)), at((w, h)), at((w, -h)), at((-w, -h))])
}

/// Paper size in mm of this placement at a given scale, including its own clipping frame.
pub fn placed_size(m: &Model, vp: &Viewport, scale: f64) -> Option<P2> {
    if vp.manual_update {
        let view = update::frozen(vp)?;
        return Some(P2(f64::from(view.width) / DENSITY, f64::from(view.height) / DENSITY));
    }
    match vp.crop {
        Some([a, b]) => Some((b - a) * (1. / scale)),
        None => size(m, vp.view, scale),
    }
}

/// Fractions of a drawing frame. The vertices at the four extrema are exact.
pub fn ellipse_frame() -> Vec<P2> {
    (0..128)
        .map(|i| {
            let a = std::f64::consts::TAU * i as f64 / 128.;
            P2(0.5 + 0.5 * a.cos(), 0.5 + 0.5 * a.sin())
        })
        .collect()
}

pub fn source_frame(m: &Model, vp: &Viewport) -> Option<[P2; 2]> {
    let v = if vp.manual_update {
        update::frozen(vp)?
    } else if let Some(bounds) = vp.crop {
        return Some(bounds);
    } else {
        framing(m, vp.view, vp.scale)?
    };
    let c = P2(v.cx, v.cy);
    let half = P2(v.width as f64, v.height as f64) * (0.5 / v.scale);
    Some([c - half, c + half])
}

fn frame_in(m: &Model, work: &Work, id: impl Key) -> Option<(View, (f32, f32))> {
    let Some(Element::Viewport(vp)) = m.elements.get(id) else { return None };
    let view = if let Some([a, b]) = vp.crop {
        let P2(cx, cy) = (a + b) * 0.5;
        let scale = DENSITY / vp.scale;
        let P2(w, h) = (b - a) * scale;
        View { angle: 0., scale, cx, cy, width: w.round() as u32, height: h.round() as u32 }
    } else {
        framing_in(m, work, vp.view, vp.scale)?
    };
    frame_at(m, vp, view)
}

fn frame_at(m: &Model, vp: &Viewport, view: View) -> Option<(View, (f32, f32))> {
    let (x, y) = page(m.sheet_paper(vp.sheet)?).px(vp.at);
    Some((view, (x - view.width as f32 / 2.0, y - view.height as f32 / 2.0)))
}

/// Clearance between automatically placed views and the title block, mm.
const GAP: f64 = 10.0;

/// Room under a view for its name, rule and scale, mm. Schedules have their title inside the table.
const UNDER: f64 = 15.0;

fn viewport_title(m: &Model, view: impl Key, detail_number: Option<u64>) -> Cow<'_, str> {
    let name = m.view_name(view).unwrap_or_default();
    detail_number.map_or(Cow::Borrowed(name), |n| Cow::Owned(format!("{n} {name}")))
}

/// The complete view and title on paper: left, bottom, right and top relative to the view's centre. `angle` is the
/// viewport's turn, counter-clockwise about its centre.
fn footprint(m: &Model, view: impl Key, scale: f64, angle: f64, detail_number: Option<u64>) -> Option<[f64; 4]> {
    footprint_of(m, view, scale, angle, detail_number, size(m, view, scale)?, false)
}

fn placed_footprint(m: &Model, v: &Viewport) -> Option<[f64; 4]> {
    let size = placed_size(m, v, v.scale)?;
    let mut bounds = footprint_of(m, v.view, v.scale, v.angle, v.detail_number, size, v.hide_title || v.title_layout.is_some())?;
    if !v.hide_title
        && let Some(title) = &v.title_layout
    {
        title::Title::new(m, v, title, bounds[2], bounds[3]).include(&mut bounds);
    }
    Some(bounds)
}

fn footprint_of(
    m: &Model,
    view: impl Key,
    scale: f64,
    angle: f64,
    detail_number: Option<u64>,
    P2(w, h): P2,
    hide_title: bool,
) -> Option<[f64; 4]> {
    let (s, c) = crate::render::sin_cos_degrees(angle);
    let (s, c) = (f64::from(s).abs(), f64::from(c).abs());
    let (w2, h2) = (w / 2.0, h / 2.0);
    let (across, up) = (w2 * c + h2 * s, w2 * s + h2 * c);
    if hide_title || matches!(m.elements.get(view), Some(Element::Schedule(_))) {
        return Some([-across, -up, across, up]);
    }
    let name = viewport_title(m, view, detail_number);
    // Lettering uppercases the name while drawing it (a character may expand to more than one).
    let name_width = f64::from(font::width(&name.to_uppercase(), (3.0 * DENSITY) as f32)) / DENSITY;
    let rule = f64::from(font::width(&name, (3.0 * DENSITY) as f32)) / DENSITY + 10.0;
    let scale_width = f64::from(font::width(&m.units.scale(scale), (2.0 * DENSITY) as f32)) / DENSITY;
    Some([-across, -up - UNDER, across.max(-across + ROOM + name_width.max(rule).max(scale_width)), up])
}

/// Where views go by default on a sheet: the box they keep inside (its title block's drawing area, else the border 5 mm
/// in), the title block they keep clear of (none in a drawing area, or on a sheet with no title block), the middle the
/// first goes in, and the paper, mm.
struct Room {
    inside: [f64; 4],
    title: Option<[f64; 4]>,
    middle: P2,
    paper: P2,
}

/// The [`Room`] of sheet `sheet`: its title block type's drawing area, else its paper inside the standard's margins, over
/// the standard's title box when it has a title block; an A3's for anything else.
fn room(m: &Model, sheet: impl Key) -> Room {
    let guid = m.guid(sheet);
    let sh = m.sheet(guid);
    let paper = m.sheet_paper(guid).unwrap_or(P2(420.0, 297.0));
    let settings = crate::browser::layouts::settings(m, guid);
    let placed = m.title_block_on(guid).and_then(|(_, a)| Some((m.objects.get(&a.object)?, a)));
    if let Some([lo, hi]) = placed.and_then(|(f, a)| f.drawing_area_of(&a.type_name).ok().flatten()) {
        let mut inside = [lo.0, lo.1, hi.0, hi.1];
        if let Some(set) = settings {
            let [l, b, r, t] = set.area(paper);
            inside = [lo.0.max(l), lo.1.max(b), hi.0.min(r), hi.1.min(t)];
        }
        let [l, b, r, t] = inside;
        return Room { inside, title: None, middle: P2((l + r) * 0.5, (b + t) * 0.5), paper };
    }
    let mut margins = m.standard_margins(&paper_size_name(paper));
    if let Some(set) = settings {
        [margins.top, margins.bottom, margins.left, margins.right] = set.margins;
    }
    let right = paper.0 - margins.right;
    // A title block with no drawing area: keep clear of what it draws in the bottom right corner.
    let title = if sh.is_none() || placed.is_some() {
        title_frame(m, guid).filter(|_| placed.is_some()).map(|[lo, hi]| [lo.0, lo.1, hi.0, hi.1]).or(Some([
            right - margins.title_width.min(paper.0 - margins.left - margins.right),
            margins.bottom,
            right,
            margins.bottom + margins.title_height,
        ]))
    } else {
        None
    };
    // A title block drawn over the whole paper says nothing of where views go: the standard's box stands for it.
    let title = title.map(|t| {
        if t[2] - t[0] > paper.0 * 0.9 && t[3] - t[1] > paper.1 * 0.9 {
            [
                right - margins.title_width.min(paper.0 - margins.left - margins.right),
                margins.bottom,
                right,
                margins.bottom + margins.title_height,
            ]
        } else {
            t
        }
    });
    let above = title.map_or(margins.bottom, |t| t[3]);
    Room {
        inside: settings.map(|s| s.area(paper)).unwrap_or([
            margins.left + 5.0,
            margins.bottom + 5.0,
            right - 5.0,
            paper.1 - margins.top - 5.0,
        ]),
        title,
        middle: P2((margins.left + right) / 2.0, (above + paper.1 - margins.top) / 2.0),
        paper,
    }
}

/// The size a paper of `paper` mm is named, landscape or portrait (`A3`), else its width by height: what the standard's
/// margins and folding marks are looked up by.
pub(crate) fn paper_size_name(paper: P2) -> String {
    crate::model::PAPER_SIZES
        .iter()
        .find(|s| {
            crate::model::paper(s).is_some_and(|p| {
                (p.0 - paper.0).abs() < 0.1 && (p.1 - paper.1).abs() < 0.1 || (p.0 - paper.1).abs() < 0.1 && (p.1 - paper.0).abs() < 0.1
            })
        })
        .map_or_else(|| format!("{} x {}", paper.0, paper.1), |s| (*s).to_string())
}

/// Footprint `b` of a view, relative to its centre, moved to stand at `p`.
fn moved(b: [f64; 4], p: P2) -> [f64; 4] {
    [b[0] + p.0, b[1] + p.1, b[2] + p.0, b[3] + p.1]
}

/// Where view `view` at 1 : `scale` goes on sheet `sheet` by default: in its usual middle when
/// free, otherwise beside or below another view or in a corner, clear of their titles and the
/// title block, or inside the title block's drawing area when it gives one. When no candidate
/// fits, continue right of all the views, off the paper without stacking.
pub fn spot(m: &Model, sheet: impl Key, view: impl Key, scale: f64, angle: f64) -> P2 {
    spot_with_title(m, m.guid(sheet), view, scale, angle, None)
}

fn spot_with_title(m: &Model, sheet: Guid, view: impl Key, scale: f64, angle: f64, detail_number: Option<u64>) -> P2 {
    spot_for(m, sheet, footprint(m, view, scale, angle, detail_number).unwrap_or([0.; 4]))
}

fn spot_for(m: &Model, sheet: Guid, taken: [f64; 4]) -> P2 {
    free_position(m, sheet, taken).unwrap_or_else(|| {
        // Keep overflow backgrounds wholly beyond the paper so they cannot erase its border or title block.
        let Room { middle, paper, inside, .. } = room(m, sheet);
        let right = placed(m, sheet).iter().map(|b| b[2]).reduce(f64::max).unwrap_or(inside[2]);
        P2(right.max(paper.0) + GAP - taken[0], middle.1)
    })
}

/// The footprints of the views on sheet `sheet`, where they stand.
fn placed(m: &Model, sheet: Guid) -> Vec<[f64; 4]> {
    m.on_sheet(sheet)
        .into_iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Viewport(v)) if v.sheet == sheet => Some(moved(placed_footprint(m, v)?, v.at)),
            _ => None,
        })
        .collect()
}

/// [`spot`] when it finds view `view` at 1 : `scale` a place in the sheet's room; none when the view must go off the paper.
fn free_spot(m: &Model, sheet: Guid, view: impl Key, scale: f64, angle: f64, detail_number: Option<u64>) -> Option<P2> {
    free_position(m, sheet, footprint(m, view, scale, angle, detail_number)?)
}

fn free_position(m: &Model, sheet: Guid, taken: [f64; 4]) -> Option<P2> {
    let Room { inside: [west, south, east, north], title, middle, .. } = room(m, sheet);
    let placed = placed(m, sheet);
    let reserved: Vec<[f64; 4]> = placed.iter().copied().chain(title).collect();
    // Candidate coordinates subtract and add half sizes; tolerate only their floating-point roundoff.
    let eps = 1e-9;
    let apart = |a: [f64; 4], b: &[f64; 4]| {
        a[2] + GAP <= b[0] + eps || b[2] + GAP <= a[0] + eps || a[3] + GAP <= b[1] + eps || b[3] + GAP <= a[1] + eps
    };
    let free = |p: &P2| {
        let b = moved(taken, *p);
        b[0] + eps >= west && b[1] + eps >= south && b[2] <= east + eps && b[3] <= north + eps && reserved.iter().all(|o| apart(b, o))
    };
    if let Some(grid) = crate::browser::layouts::settings(m, sheet).filter(|s| s.grid) {
        let paper = m.sheet_paper(sheet)?;
        let [l, b, r, t] = grid.area(paper);
        for row in 0..grid.rows {
            for col in 0..grid.columns {
                let center = P2(
                    l + (f64::from(col) + 0.5) * (r - l) / f64::from(grid.columns),
                    t - (f64::from(row) + 0.5) * (t - b) / f64::from(grid.rows),
                );
                if free(&center) {
                    return Some(center);
                }
            }
        }
        return None;
    }
    if placed.is_empty() && free(&middle) {
        return Some(middle);
    }
    let right = placed.iter().map(|b| b[2]).reduce(f64::max).unwrap_or(east);
    let beside = P2(right + GAP - taken[0], middle.1);
    if free(&beside) {
        return Some(beside);
    }
    let mut spots: Vec<P2> = reserved
        .iter()
        .flat_map(|o| [P2(o[2] + GAP - taken[0], o[3] - taken[3]), P2(o[0] - taken[0], o[1] - GAP - taken[3])])
        .chain([
            P2(west - taken[0], north - taken[3]),
            P2(west - taken[0], south - taken[1]),
            P2(east - taken[2], north - taken[3]),
            P2(east - taken[2], south - taken[1]),
        ])
        .collect();
    // Prefer the topmost free candidate, then the leftmost.
    spots.sort_by(|a, b| b.1.total_cmp(&a.1).then(a.0.total_cmp(&b.0)));
    spots.into_iter().find(free)
}

/// [`spot`], refused when the view and its title are larger than the drawing area its sheet's title block gives.
pub fn automatic_center(
    m: &Model,
    sheet: impl Key,
    view: impl Key,
    scale: f64,
    angle: f64,
    detail_number: Option<u64>,
) -> Result<P2, String> {
    let sheet = m.guid(sheet);
    centre_for(m, sheet, scale, footprint(m, view, scale, angle, detail_number))
}

pub fn placement_centre(m: &Model, v: &Viewport) -> Result<P2, String> {
    centre_for(m, v.sheet, v.scale, placed_footprint(m, v))
}

fn centre_for(m: &Model, sheet: Guid, scale: f64, bounds: Option<[f64; 4]>) -> Result<P2, String> {
    let area = m.title_block_on(sheet).and_then(|(_, a)| m.objects.get(&a.object)?.drawing_area_of(&a.type_name).ok().flatten());
    if let Some([lo, hi]) = area {
        let b = bounds.ok_or_else(|| "the viewport frame cannot be measured at this scale".to_string())?;
        let (taken, available) = (P2(b[2] - b[0], b[3] - b[1]), hi - lo);
        if taken.0 > available.0 || taken.1 > available.1 {
            return Err(format!(
                "the viewport frame and its title are {:.1} × {:.1} mm at 1 : {scale}, and the title block's drawing area {:.1} × \
                 {:.1} mm: choose a smaller view scale or give `at`",
                taken.0, taken.1, available.0, available.1
            ));
        }
    }
    Ok(spot_for(m, sheet, bounds.unwrap_or([0.; 4])))
}

/// What to say of view `view` at 1 : `scale` standing at `at` on sheet `sheet` when it, or its title, reaches past
/// the paper's edge: nothing when the paper holds it.
#[allow(clippy::too_many_arguments)]
pub fn off_paper(m: &Model, sheet: impl Key, view: impl Key, scale: f64, at: P2, angle: f64, detail_number: Option<u64>) -> Option<String> {
    overflow(m, m.guid(sheet), scale, moved(footprint(m, view, scale, angle, detail_number)?, at))
}

pub fn placement_warning(m: &Model, v: &Viewport) -> Option<String> {
    overflow(m, v.sheet, v.scale, moved(placed_footprint(m, v)?, v.at))
}

fn overflow(m: &Model, sheet: Guid, scale: f64, b: [f64; 4]) -> Option<String> {
    let Room { paper, .. } = room(m, sheet);
    let eps = 1e-6;
    (b[0] < -eps || b[1] < -eps || b[2] > paper.0 + eps || b[3] > paper.1 + eps).then(|| {
        format!(
            "the view and its title, {:.1} × {:.1} mm at 1 : {scale}, reach past the {:.1} × {:.1} mm paper: give `at`, a \
             smaller `scale` or a larger sheet",
            b[2] - b[0],
            b[3] - b[1],
            paper.0,
            paper.1
        )
    })
}

/// `text` with its left end at paper point `at` (mm), capitals `height` mm tall.
fn left(d: &mut Drawing, text: &str, at: P2, height: f64) {
    let h = (height * DENSITY) as f32;
    let (x, y) = d.view.px(at);
    d.text(text, (x + font::width(text, h) / 2.0, y), h, INK);
}

/// Draw standard folding marks (marcas de dobramento) as specified in NBR 17067.
fn draw_folding_marks(d: &mut Drawing, paper: P2, size: &str, margins: crate::standards::SheetMargins) {
    let s = crate::model::paper_name(size);
    let x_folds: &[f64] = match s.as_str() {
        "A3" => &[210.0],
        "A2" => &[210.0, 402.0],
        "A1" => &[210.0, 395.0, 580.0, 765.0],
        "A0" => &[210.0, 395.0, 580.0, 765.0, 950.0, 1135.0],
        _ => &[],
    };
    for &dist_from_right in x_folds {
        let x = paper.0 - dist_from_right;
        if x > margins.left && x < paper.0 - margins.right {
            d.line(&[P2(x, 0.0), P2(x, margins.bottom)], Pen::FINE, INK, false);
            d.line(&[P2(x, paper.1 - margins.top), P2(x, paper.1)], Pen::FINE, INK, false);
        }
    }
    let y_folds: &[f64] = match s.as_str() {
        "A2" | "A1" => &[297.0],
        "A0" => &[297.0, 594.0],
        _ => &[],
    };
    for &y in y_folds {
        if y < paper.1 - margins.top {
            d.line(&[P2(0.0, y), P2(margins.left, y)], Pen::FINE, INK, false);
            d.line(&[P2(paper.0 - margins.right, y), P2(paper.0, y)], Pen::FINE, INK, false);
        }
    }
}

/// The standard's folding marks on sheet `id`'s paper, where its title block's object prints them (`folding_marks`) and the
/// standard has them; none on a sheet with no title block.
fn folding_marks(d: &mut Drawing, m: &Model, id: impl Key, paper: P2) {
    let Some((_, a)) = m.title_block_on(id) else { return };
    if !m.objects.get(&a.object).is_some_and(|f| f.folding_marks) {
        return;
    }
    let size = paper_size_name(paper);
    let margins = m.standard_margins(&size);
    if margins.folding_marks {
        draw_folding_marks(d, paper, &size, margins);
    }
}

/// A schedule's table: its headings; its rows' cells as shown, its totals' last; each column's
/// width, px; and whether it has totals.
pub struct Table {
    pub headings: Vec<String>,
    pub rows: Vec<Vec<String>>,
    /// Full-width level headings in a room list on paper.
    level_rows: std::collections::BTreeSet<usize>,
    widths: Vec<f32>,
    previews: Vec<Option<Id>>,
    pub totals: bool,
}

pub fn table_of(m: &Model, view: Option<Id>, sc: &Schedule) -> Table {
    let empty = schedule::Table { columns: Vec::new(), rows: Vec::new(), ids: Vec::new(), totals: None };
    let kept = schedule::table_kept(m, view, sc).ok();
    let t = kept.as_deref().unwrap_or(&empty);
    let grouped = sc.sheet_index.as_ref().is_some_and(|index| index.groups_levels(sc) || index.groups_materials(sc));
    let quantity = sc.sheet_index.as_ref().is_some_and(|index| index.single_quantity(sc));
    let said = |i: usize, c: &schedule::Column, v: &serde_json::Value, total: bool| {
        let s = schedule::shown_field(
            schedule::Show {
                units: m.units,
                display: &m.display,
                decimals: m.decimals,
                show_units: sc.sheet_index.is_none() || grouped && total,
                signs: m.signs.clone(),
                rounding: m.rounding,
            },
            c.kind,
            v,
            sc.fields.get(i),
        );
        if v.is_boolean() {
            m.language.word(&s).to_string()
        } else if (quantity
            || sc.sheet_index.is_some() && matches!(c.kind, schedule::Kind::Area | schedule::Kind::Volume | schedule::Kind::Number))
            && m.display.decimal_style.decimal() == ','
        {
            s.replace('.', ",")
        } else {
            s
        }
    };
    let mut rows = Vec::with_capacity(t.rows.len());
    let mut level_rows = std::collections::BTreeSet::new();
    let mut previous = None;
    for r in &t.rows {
        let mut cells: Vec<_> = r.iter().zip(&t.columns).enumerate().map(|(i, (v, c))| said(i, c, v, false)).collect();
        if grouped && !cells.is_empty() {
            let heading = std::mem::take(&mut cells[0]);
            if previous.as_ref() != Some(&heading) {
                level_rows.insert(rows.len());
                let mut header = vec![String::new(); cells.len()];
                header[0] = heading.clone();
                rows.push(header);
                previous = Some(heading);
            }
        }
        rows.push(cells);
    }
    if let Some(totals) = &t.totals {
        let mut row: Vec<String> = totals.iter().zip(&t.columns).enumerate().map(|(i, (v, c))| said(i, c, v, true)).collect();
        if !grouped && let Some(first) = row.first_mut().filter(|f| f.is_empty()) {
            *first = m.language.word("Total").to_string();
        }
        rows.push(row);
    }
    let headings: Vec<String> = t
        .columns
        .iter()
        .map(|c| if sc.sheet_index.is_some() { c.heading.clone() } else { m.language.word(&c.heading).to_string() })
        .collect();
    let widths = (0..headings.len())
        .map(|i| {
            let widest = headings.get(i).map_or(0.0, |c| font::width(c, CELL_TEXT));
            rows.iter().filter_map(|r| r.get(i)).map(|c| font::width(c, CELL_TEXT)).fold(widest, f32::max) + 2.0 * PAD
        })
        .collect();
    let previews = if sc.fields.iter().any(|f| f.formula.is_none() && schedule::is_preview(&f.name)) {
        let mut ids = t.ids.iter();
        (0..rows.len()).map(|i| if level_rows.contains(&i) { None } else { ids.next()?.first().copied() }).collect()
    } else {
        Vec::new()
    };
    Table { headings, rows, level_rows, widths, previews, totals: t.totals.is_some() }
}

impl Table {
    fn row_height(&self) -> f32 {
        if self.previews.is_empty() { ROW } else { 3. * ROW }
    }
}

fn table_size(name: &str, t: &Table) -> (u32, u32) {
    let width = t.widths.iter().sum::<f32>().max(2.0 * PAD + font::width(name, TITLE_TEXT));
    (width.ceil() as u32, (TITLE_ROW + ROW + t.row_height() * t.rows.len() as f32).ceil() as u32)
}

/// Continue a sheet index across the width of its paper frame and repeat
/// the title and headings at each column break.
fn sheet_index(
    d: &mut Drawing,
    m: &Model,
    id: Option<Id>,
    sc: &Schedule,
    index: &schedule::SheetIndex,
    (x, y): (f32, f32),
    [lo, hi]: [P2; 2],
) {
    let t = table_of(m, id, sc);
    let k = DENSITY as f32;
    let row = index.row as f32 * k;
    let title_row = index.title_row.unwrap_or(index.row);
    let columns = index.widths.iter().map(|w| *w as f32 * k).collect::<Vec<_>>();
    let table_width = columns.iter().sum::<f32>();
    // Use the paper crop before outward pixel rounding. Even a fraction of
    // a millimetre changes which row should start the next column.
    let width = ((hi.0 - lo.0) * DENSITY) as f32;
    let across = ((width + 0.5) / table_width).floor().max(1.) as usize;
    let title_height = if index.omit_title { 0. } else { title_row };
    let heading_height = if index.omit_headings {
        0.
    } else if index.omit_title {
        title_row
    } else {
        index.row
    };
    let per_column = (((hi.1 - lo.1 - title_height - heading_height) / index.row + 1e-8).floor() as usize).max(1);
    let title_height = title_height as f32 * k;
    let heading_height = heading_height as f32 * k;
    // A wider crop reveals unused paper. It must not move any existing
    // column. The template's gutter is 2 mm, limited by available space.
    let gap = ((width - table_width * across as f32) / across.saturating_sub(1).max(1) as f32).clamp(0., 2. * k);
    let ink = crate::render::Rgb(0, 0, 0);
    let (cap, baseline) = index.metrics.as_ref().map_or((1., 0.5), |m| (m.cap, m.baseline));
    let style = |size| crate::text::TextType { font: index.font.clone(), size: size * cap, ..Default::default() };
    let body = style(index.size);
    let title = style(index.title_size.unwrap_or(index.size));
    let write = |d: &mut Drawing, style: &crate::text::TextType, text: &str, x: f32, cy: f32, room: f32, align: table::Align| {
        let layout = crate::text::layout(style, text, &[]);
        let inset = k.min(room * 0.1);
        let k = k.min((room - 2. * inset).max(1.) / (layout.width as f32).max(0.01));
        // A cell can use the font's ascent and descent for centring. Keep
        // the interval between baselines when the heading spans lines.
        let offset = style.size / cap * baseline - layout.size - 0.5 * (layout.height - 1.3 * layout.size);
        let spare = room - k * layout.width as f32;
        let dx = match align {
            table::Align::Left => inset,
            table::Align::Center => spare * 0.5,
            table::Align::Right => spare - inset,
        };
        let at = (x + dx, cy + k * offset as f32);
        render::lettering(d, &layout, render::NoteFrame { at, k, angle: 0. }, ink);
    };
    if index.single_quantity(sc) {
        if let Some(value) = t.rows.first().and_then(|row| row.first()) {
            let align = index.alignment.first().map_or(table::Align::Left, |pair| pair[1]);
            write(d, &body, value, x, y + row / 2., table_width, align);
        }
        return;
    }
    if t.rows.len() > across.saturating_mul(per_column) {
        d.notes.push(format!("{}: sheet index exceeds its drawing frame", sc.name));
    }
    for (i, chunk) in t.rows.chunks(per_column).take(across).enumerate() {
        let left = x + i as f32 * (table_width + gap);
        let rule = |d: &mut Drawing, top: f32| {
            d.stroke(vec![(left, top), (left + table_width, top)], Pen::FINE, ink, None, false);
        };
        rule(d, y);
        let head = y + title_height;
        if !index.omit_title {
            write(d, &title, &index.title, left, y + 0.5 * title_height, table_width, table::Align::Center);
            rule(d, head);
        }
        let top = head + heading_height;
        let bottom = top + chunk.len() as f32 * row;
        if index.column_rules {
            for edge in [left, left + table_width] {
                d.stroke(vec![(edge, y), (edge, bottom)], Pen::FINE, ink, None, false);
            }
        }
        for (r, cells) in std::iter::once(&t.headings).chain(chunk.iter()).enumerate().skip(usize::from(index.omit_headings)) {
            let n = i * per_column + r;
            let (y0, y1) = if r == 0 { (head, top) } else { (top + (r - 1) as f32 * row, top + r as f32 * row) };
            let cy = (y0 + y1) * 0.5;
            if r > 0 && t.level_rows.contains(&(n - 1)) {
                write(d, &body, &cells[0], left, cy, table_width, table::Align::Left);
                rule(d, y1);
                continue;
            }
            let style = if r == 0 && (index.omit_title || sc.of != "sheet") { &title } else { &body };
            let mut start = left;
            for (j, (text, &width)) in cells.iter().zip(&columns).enumerate() {
                if j != 0 && index.column_rules {
                    d.stroke(vec![(start, y0), (start, y1)], Pen::FINE, ink, None, false);
                }
                let align = index.alignment.get(j).map_or(table::Align::Center, |a| a[usize::from(r != 0)]);
                write(d, style, text, start, cy, width, align);
                start += width;
            }
            // Inside a subtable the first column spans all detail rows.
            if r > 0 && !t.level_rows.is_empty() && r < chunk.len() && !t.level_rows.contains(&n) && !(t.totals && n + 1 == t.rows.len()) {
                d.stroke(vec![(left + columns[0], y1), (left + table_width, y1)], Pen::FINE, ink, None, false);
            } else {
                rule(d, y1);
            }
        }
    }
}

/// Schedule `sc` as a ruled table from its top left corner at `(x, y)` px: its title, then its
/// headings and its rows, a column each, its totals under a heavier rule.
fn table(d: &mut Drawing, m: &Model, view: Option<Id>, sc: &Schedule, (x, y): (f32, f32)) {
    let t = table_of(m, view, sc);
    let (w, h) = table_size(&sc.name, &t);
    // On whole pixels, so its rules come out crisp.
    let (x, y, w, h) = (x.round(), y.round(), w as f32, h as f32);
    let rule = |d: &mut Drawing, a: (f32, f32), b: (f32, f32), pen: Pen| {
        d.stroke(vec![a, b], pen, INK, None, false);
    };
    d.stroke(vec![(x, y), (x + w, y), (x + w, y + h), (x, y + h)], Pen::HEAVY, INK, None, true);
    d.text(&sc.name, (x + w / 2.0, y + TITLE_ROW / 2.0), TITLE_TEXT, INK);
    let top = y + TITLE_ROW;
    rule(d, (x, top), (x + w, top), Pen::PROJECTION);
    let last = t.rows.len();
    for (i, cells) in std::iter::once(&t.headings).chain(&t.rows).enumerate() {
        let row = if i == 0 { top } else { top + ROW + t.row_height() * (i - 1) as f32 };
        let row_height = if i == 0 { ROW } else { t.row_height() };
        if i > 0 {
            rule(d, (x, row), (x + w, row), if i == 1 || (t.totals && i == last) { Pen::MEDIUM } else { Pen::FINE });
        }
        let mut left = x;
        for (col, (text, width)) in cells.iter().zip(&t.widths).enumerate() {
            if i > 0
                && sc.of == "finish"
                && sc.fields.get(col).is_some_and(|f| f.name == "Color" && f.formula.is_none())
                && let Some(rgb) = schedule::swatch(text)
            {
                let (l, r, a, b) = (left + PAD, left + width - PAD, row + PAD, row + row_height - PAD);
                d.push(Prim::Fill { alpha: 255, rings: vec![vec![(l, a), (r, a), (r, b), (l, b)]], color: rgb });
            } else if let Some(Some(id)) = i.checked_sub(1).and_then(|i| t.previews.get(i))
                && let Some(field) = sc.fields.get(col)
                && field.formula.is_none()
                && schedule::is_preview(&field.name)
            {
                for edge in schedule::preview(m, *id, &field.name, width - 2. * PAD, row_height - 2. * PAD) {
                    let [p, q] = edge.map(|(u, v)| (left + PAD + u, row + PAD + v));
                    rule(d, p, q, Pen::FINE);
                }
            } else {
                d.text(text, (left + PAD + font::width(text, CELL_TEXT) / 2.0, row + row_height / 2.0), CELL_TEXT, INK);
            }
            left += width;
        }
    }
    let mut left = x;
    for width in t.widths.iter().take(t.widths.len().saturating_sub(1)) {
        left += width;
        rule(d, (left, top), (left, y + h), Pen::FINE);
    }
}

/// View `id` drawn into `d` in its frame `view`, whose top left corner is at `(ox, oy)` of `d`: a plan's or a section's lines,
/// a section's and a 3D view's pictures, or a schedule's table; its own title left out (a sheet titles it under the frame).
/// Whether it takes a title under its frame (a schedule's is its first row); none when it is no view a sheet holds. `drawn`
/// gets the place in `d` of each primitive an element of the view draws, and the element, which `d` doesn't own (a sheet's
/// viewport does).
#[allow(clippy::too_many_arguments)]
fn view_into(
    d: &mut Drawing,
    m: &Model,
    work: &Work,
    scene: &mut Option<view3d::Scene>,
    id: crate::ids::Guid,
    view: View,
    (ox, oy): (f32, f32),
    drawn: &mut Vec<(usize, Id)>,
    placement: Option<(Id, &Viewport)>,
) -> Option<bool> {
    // Only the placed copy uses a drawing-specific combination. Rebuild
    // patterns and visibility before clipping, including an explicit opt-out.
    let mut local;
    let m = if let Some((key, _)) = placement
        && (m.graphic_combination(m.guid(key)) != m.graphic_combination(id) || m.renovation_name(m.guid(key)) != m.renovation_name(id))
    {
        local = m.clone();
        local.project_layers.overrides.assigned.insert(id, m.graphic_combination(m.guid(key)));
        if let Some(g) = crate::graphics::graphics_of(m, id)
            && m.renovation_name(m.guid(key)) != m.renovation_name(id)
        {
            let mut effective = g.resolved(m).into_owned();
            effective.template = None;
            effective.phase_filter = m.renovation_name(m.guid(key)).map(str::to_owned);
            if let Some(view) = local.elements.get_mut(id).and_then(crate::graphics::graphics_mut) {
                *view = effective;
            }
        }
        &local
    } else {
        m
    };
    let inner = match m.elements.get(id) {
        Some(Element::Level(_) | Element::PlanView(_)) => render::draw_at(m, id, view, 1.0),
        Some(Element::Section(_) | Element::Elevation(_)) => {
            // Its regions keep the ink of this very picture.
            let w = work.get_or_init(|| render::SectionWork::new(m));
            let img = render::section_picture_in(m, w, id, view, &[]);
            let drawing = match &img {
                Some(img) => render::section_at_over_in(m, w, id, view, 1.0, img),
                None => render::section_at(m, id, view, 1.0),
            };
            if let Some(img) = img {
                d.push(Prim::Image {
                    at: (ox, oy),
                    width: img.width,
                    height: img.height,
                    rgba: img.rgba,
                    ink: false,
                    angle: 0.0,
                    source: None,
                });
            }
            drawing
        }
        // A detail of a plan is drawn as the plan is, cropped to its region.
        Some(Element::DetailView(_)) if m.plan_level(id).is_some() => render::detail_at(m, id, view, 1.0),
        // A detail of a section or an elevation goes over the picture of what lies beyond its fragment.
        Some(Element::DetailView(_)) => {
            let w = work.get_or_init(|| render::SectionWork::new(m));
            let img = render::section_picture_in(m, w, id, view, &[]);
            let drawing = match &img {
                Some(img) => render::section_at_over_in(m, w, id, view, 1.0, img),
                None => render::section_at(m, id, view, 1.0),
            };
            if let Some(img) = img {
                d.push(Prim::Image {
                    at: (ox, oy),
                    width: img.width,
                    height: img.height,
                    rgba: img.rgba,
                    ink: false,
                    angle: 0.0,
                    source: None,
                });
            }
            drawing
        }
        // Its title is its first row; it has no view title under it.
        Some(Element::Schedule(sc)) => {
            if let Some(index) = &sc.sheet_index
                && sc.fields.len() == index.widths.len()
                && let Some(crop) = placement.and_then(|(_, v)| v.crop)
            {
                // The raster extent is rounded to pixels. A vector schedule
                // has an exact corner given by the saved clipping rectangle.
                let P2(w, h) = (crop[1] - crop[0]) * view.scale;
                let origin = (ox + (view.width as f32 - w as f32) * 0.5, oy + (view.height as f32 - h as f32) * 0.5);
                sheet_index(d, m, m.elements.id(id), sc, index, origin, crop);
                return Some(false);
            }
            table(d, m, m.elements.id(id), sc, (ox, oy));
            return Some(false);
        }
        Some(Element::PanelSchedule(ps)) => {
            panel::draw(d, m, ps, (ox, oy));
            return Some(false);
        }
        // Its name and its scale go under it, as any scaled view's do.
        Some(Element::RebarDetail(rd)) => {
            detail::draw(d, m, rd, view.scale, (ox, oy));
            return Some(true);
        }
        Some(Element::View3D(v)) if v.document.is_some() => {
            view3d::document::draw(m, m.elements.id(id)?, v, v.document.as_deref()?, view, &Look::of(m, id))?
        }
        Some(Element::View3D(v)) => {
            let look = Look::of(m, id);
            if scene.as_ref().is_some_and(|s| !s.fits(m, &look)) {
                *scene = None;
            }
            let scene = scene.get_or_insert_with(|| view3d::Scene::for_look(m, &look));
            let look = scene.look_in_stories(&look);
            let cam = view3d::camera_of(m, v, view.scale, ROOM * DENSITY, &look);
            let mut img = scene.render_in(&cam, &[], &look);
            // What its section box cuts, filled.
            if look.section_box().is_some() {
                let source = view3d::CapSource::for_look_cancellable(m, &look, &|| false)?;
                img.capped(&cam, &source.caps_in(m, m.elements.id(id), &look), &[], &look);
            }
            d.push(Prim::Image {
                at: (ox, oy),
                width: img.width,
                height: img.height,
                rgba: img.rgba,
                ink: false,
                angle: 0.0,
                source: None,
            });
            // Its dimensions, over the picture: lines of the sheet's, at paper size.
            let mut inner = Drawing::new(view);
            for mk in crate::dims3d::marks(m, id, &cam, &look, DENSITY) {
                mk.draw(&mut inner);
            }
            inner
        }
        _ => return None,
    };
    let mut inner = inner;
    if let Some((key, _)) = placement
        && let Some(&pen) = m.pen_sets.assigned.get(&m.guid(key))
    {
        inner.apply_set(m, pen, false);
        inner.apply_graphics(m, m.guid(key));
    }
    let inner = if placement.is_some_and(|(_, v)| v.crop.is_some()) || render::saved_bounds(m, id).is_some() {
        inner.cropped((0., 0.), (view.width as f32, view.height as f32)).0
    } else {
        inner
    };
    // The standalone document owns the editable numbers. On a sheet it is
    // the viewport that is selected, even if it shows the same drawing twice.
    if placement.is_none() {
        d.dimension_labels.extend(inner.dimension_labels.into_iter().map(|mut label| {
            label.centre = (label.centre.0 + ox, label.centre.1 + oy);
            label.station = (label.station.0 + ox, label.station.1 + oy);
            label
        }));
    }
    for note in inner.notes {
        if d.notes.len() < 32 && !d.notes.contains(&note) {
            d.notes.push(note);
        }
    }
    // Its own title, owned by no element, gives way to the viewport's.
    let mask = placement.filter(|(_, vp)| !vp.polygon.is_empty()).map(|(_, vp)| render::FrameMask::new(view, &vp.polygon));
    for ((prim, owner), part) in inner.prims.into_iter().zip(inner.owners).zip(inner.parts) {
        if let Some(owner) = owner {
            if let Some(mask) = &mask {
                for p in mask.clip(prim) {
                    drawn.push((d.prims.len(), owner));
                    d.part(part);
                    d.push(p.moved(ox, oy));
                }
                continue;
            }
            drawn.push((d.prims.len(), owner));
            d.part(part);
            d.push(prim.moved(ox, oy));
        }
    }
    Some(true)
}

/// View `id` on paper of its own at 1 : `scale`, as a sheet would hold it: its frame, [`DENSITY`] px to the paper's mm, with
/// what it shows and its pictures; no title. None when it is no view a sheet holds, or one with nothing to frame.
pub fn draw_view(m: &Model, id: impl Key, scale: f64) -> Option<Drawing> {
    let work = Work::new();
    let view = framing_in(m, &work, id, scale)?;
    let guid = m.guid(id);
    let (w, h) = (f64::from(view.width), f64::from(view.height));
    let mut d = Drawing::new(View {
        angle: 0.0,
        scale: DENSITY,
        cx: w / DENSITY / 2.0,
        cy: h / DENSITY / 2.0,
        width: view.width,
        height: view.height,
    });
    d.weights = m.line_weights().at(m.units.default_scale());
    let mut scene = None;
    let mut drawn = Vec::new();
    view_into(&mut d, m, &work, &mut scene, guid, view, (0.0, 0.0), &mut drawn, None)?;
    // Alone, its elements own what they draw.
    for (i, owner) in drawn {
        if let Some(o) = d.owners.get_mut(i) {
            *o = Some(owner);
        }
    }
    d.own(None);
    d.weigh(|_| true);
    Some(d)
}

/// Sheet `id` on its paper: its title block, then each view on it, at its scale and titled.
pub fn draw(m: &Model, id: impl Key) -> Option<Drawing> {
    draw_traced(m, id).map(|(d, _)| d)
}

/// [`draw`], with the place of each primitive an element on a view draws and the element (which its viewport owns, for a
/// pick): how an export puts it on the element's layer.
pub fn draw_traced(m: &Model, id: impl Key) -> Option<(Drawing, Vec<(usize, Id)>)> {
    compose(m, id, None)
}

fn compose(m: &Model, id: impl Key, mut reuse: Option<&mut reuse::Update>) -> Option<(Drawing, Vec<(usize, Id)>)> {
    let sheet = m.sheet(id)?;
    let guid = m.guid(id);
    sheet.paper()?;
    let paper = m.sheet_paper(id)?;
    // What is on it, in the order of its ids: its viewports, and the 2D drawn on it.
    let on: Vec<(Id, &Element)> = m
        .on_sheet(id)
        .into_iter()
        .filter(|item| m.elements.id(id).is_none_or(|v| m.layer_visible(v, *item)))
        .filter_map(|id| Some((id, m.elements.get(id)?)))
        .collect();
    let views: Vec<(Id, &Viewport)> = on
        .iter()
        .filter_map(|&(vid, e)| match e {
            Element::Viewport(v) if v.sheet == guid => Some((vid, v)),
            _ => None,
        })
        .collect();
    let mut d = Drawing::new(page(paper));
    // The paper's own lines (the title block, the views' titles, schedules' rules) are annotation; its views come sized.
    d.weights = m.line_weights().at(m.units.default_scale());
    let master = crate::browser::layouts::settings(m, id);
    d.rounded_print_origin = master.is_some_and(|s| s.rounded_print_origin);
    let stamp = m.title_block_on(id).map(|(i, _)| i);
    let under = master.is_some_and(|s| !s.above);
    if under
        && let Some(nid) = stamp
        && let Some((_, Element::Annotation(a))) = on.iter().find(|(i, _)| *i == nid)
    {
        d.own(Some(nid));
        render::annotation_symbol(&mut d, m, a, true);
    }
    d.own(m.elements.id(id));
    folding_marks(&mut d, m, id, paper);
    if let Some(settings) = master.filter(|s| !s.above) {
        for im in &settings.pictures {
            render::placed_picture(&mut d, m, im);
        }
    }
    let content_start = d.prims.len();
    for &(nid, e) in &on {
        if let Element::Image(im) = e
            && im.level == guid
            && !im.front
        {
            d.own(Some(nid));
            render::placed_picture(&mut d, m, im);
        }
    }

    let mut scene = None;
    let mut drawn = Vec::new();
    let work = Work::new();
    let offset = if sheet.info.is_some() { crate::browser::layouts::drawing_offset(m, m.elements.id(id)?) } else { 0 };
    for (index, (vid, vp)) in views.into_iter().enumerate() {
        let cached = reuse.as_ref().and_then(|r| r.get(vid, vp, &d));
        let placed = reuse.as_ref().and_then(|r| r.placed(vid));
        let reused = cached.is_some() || placed.is_some();
        let ink = if let Some(content) = placed {
            m.derived.drawings.remember(m, vid, &content);
            Some(content)
        } else if cached.is_some() {
            None
        } else {
            match update::cached(m, vid, vp) {
                Ok(found) => found,
                Err(_) if vp.manual_update => return None,
                Err(_) => None,
            }
        };
        let Some((view, (ox, oy))) = cached
            .as_ref()
            .map(|(slot, _)| slot.frame)
            .or_else(|| ink.as_ref().and_then(|i| frame_at(m, vp, i.view)))
            .or_else(|| frame_in(m, &work, vid))
        else {
            continue;
        };
        d.own(Some(vid));
        // Paper under it, its own: a click anywhere over a view picks it.
        let (w, h) = (view.width as f32, view.height as f32);
        let middle = (ox + w / 2.0, oy + h / 2.0);
        let start = d.prims.len();
        let slot = reuse.as_ref().and_then(|_| {
            matches!(m.elements.get(vp.view), Some(Element::Level(_) | Element::PlanView(_)))
                .then(|| reuse::Slot::start(&d, (view, (ox, oy))))
        });
        let titled = if let Some((slot, old)) = cached {
            slot.append(old, &mut d);
            Some(true)
        } else {
            let frame = || {
                if vp.polygon.is_empty() {
                    vec![(ox, oy), (ox + w, oy), (ox + w, oy + h), (ox, oy + h)]
                } else {
                    render::FrameMask::new(view, &vp.polygon).border(ox, oy)
                }
            };
            if !vp.transparent {
                d.push(Prim::Fill { alpha: 255, rings: vec![frame()], color: PAPER });
            }
            // A schedule's title is its first row; it has no view title under it.
            // Keep the plan in view coordinates. The normal placement path
            // applies the paper offset and rotation once, even after many edits.
            let ink = ink.or_else(|| {
                slot.as_ref()?;
                let local = update::make_at(m, (vid, vp), &work, &mut scene, view, (0., 0.)).ok()?;
                m.derived.drawings.remember(m, vid, &local);
                Some(local)
            });
            let titled = if let Some(content) = ink {
                update::append(&mut d, &mut drawn, &content, vid, (ox, oy));
                Some(content.titled)
            } else {
                let first = d.prims.len();
                let traced = drawn.len();
                let note = d.notes.len();
                let made = view_into(&mut d, m, &work, &mut scene, vp.view, view, (ox, oy), &mut drawn, Some((vid, vp)));
                if (reuse.is_some() || !vp.external_only)
                    && let Some(titled) = made
                {
                    let content = std::sync::Arc::new(Ink {
                        view,
                        origin: (ox, oy),
                        titled,
                        prims: d.prims[first..].to_vec(),
                        parts: d.parts[first..].to_vec(),
                        pens: d.pens[first..].to_vec(),
                        trace: drawn[traced..].iter().map(|&(i, k)| (i - first, k)).collect(),
                        notes: d.notes[note..].to_vec(),
                    });
                    m.derived.drawings.remember(m, vid, &content);
                }
                made
            };
            if vp.border {
                d.part(Part::Projection);
                d.push(Prim::Line { pts: frame(), width: 0.18 * DENSITY as f32, color: INK, dash: None, closed: true });
            }
            // The view and its paper turn about its middle; its title, drawn after, stays horizontal.
            d.rotate_from(start, middle, vp.angle);
            titled
        };
        if let (Some(update), Some(slot), Some(true)) = (reuse.as_mut(), slot, titled) {
            update.remember(vid, slot, &d, reused);
        }
        if vp.hide_title || titled != Some(true) {
            continue;
        }
        d.part(Part::Projection);
        if let Some(title) = &vp.title_layout {
            // Use the physical crop before rounding the image out to whole pixels.
            let size = vp.crop.filter(|_| !vp.manual_update).map_or_else(
                || P2(f64::from(view.width) / DENSITY, f64::from(view.height) / DENSITY),
                |[lo, hi]| (hi - lo) * (1. / vp.scale),
            );
            if let Some(bounds) = footprint_of(m, vp.view, vp.scale, vp.angle, vp.detail_number, size, true) {
                d.own(Some(vid));
                title::Title::new(m, vp, title, bounds[2], bounds[3]).draw(&mut d, m, vp.at);
            }
            continue;
        }
        // The title, under the turned frame's bounds: the view's name over a line, its scale under that.
        let name = viewport_title(m, vp.view, vp.detail_number);
        let name = if let Some(info) = &sheet.info { Cow::Owned(format!("{}  {name}", info.drawings.label(offset + index))) } else { name };
        let (x, y) = if vp.angle == 0.0 {
            let corner = d.view.mm((ox, oy + view.height as f32));
            (corner.0 + ROOM, corner.1)
        } else {
            let (w_mm, h_mm) = (f64::from(view.width) / DENSITY, f64::from(view.height) / DENSITY);
            let (sin, cos) = crate::render::sin_cos_degrees(vp.angle);
            let (sin, cos) = (f64::from(sin).abs(), f64::from(cos).abs());
            let (across, up) = (w_mm / 2.0 * cos + h_mm / 2.0 * sin, w_mm / 2.0 * sin + h_mm / 2.0 * cos);
            (vp.at.0 - across + ROOM, vp.at.1 - up)
        };
        left(&mut d, &name, P2(x, y - 5.0), 3.0);
        let line = f64::from(font::width(&name, (3.0 * DENSITY) as f32)) / DENSITY + 10.0;
        d.line(&[P2(x, y - 8.0), P2(x + line, y - 8.0)], Pen::MEDIUM, INK, false);
        left(&mut d, &m.units.scale(vp.scale), P2(x, y - 11.0), 2.0);
    }
    for &(nid, e) in &on {
        if let Element::FilledRegion(r) = e
            && r.view == guid
        {
            d.own(Some(nid));
            render::filled_region(&mut d, m, r);
        }
    }
    for &(nid, e) in &on {
        if let Element::RepeatingDetail(r) = e
            && r.view == guid
        {
            d.own(Some(nid));
            render::detail_members(&mut d, m, &crate::groups::repeats(m, r));
        }
        if let Element::Image(im) = e
            && im.level == guid
            && im.front
        {
            d.own(Some(nid));
            render::placed_picture(&mut d, m, im);
        }
        if let Element::Text(n) = e
            && n.view == guid
        {
            d.own(Some(nid));
            render::note(&mut d, m, n);
        }
        if let Element::Annotation(a) = e
            && a.view == guid
            && !(under && stamp == Some(nid))
        {
            d.own(Some(nid));
            render::annotation_symbol(&mut d, m, a, true);
        }
        if let Element::Table(t) = e
            && t.view == guid
        {
            d.own(Some(nid));
            table::draw(&mut d, m, t);
        }
        if let Element::DetailLine(l) = e
            && l.view == guid
        {
            d.own(Some(nid));
            render::detail_line(&mut d, m, l);
        }
    }
    d.own(None);
    d.weigh(|_| true);
    d.apply_set(m, m.pen_sets.layout, true);
    if let Some(update) = reuse {
        update.stack(&mut d, m, content_start);
    } else {
        d.stack_paper(m, content_start, &mut drawn);
    }
    if let Some(settings) = master.filter(|s| s.above) {
        d.own(m.elements.id(id));
        for im in &settings.pictures {
            render::placed_picture(&mut d, m, im);
        }
    }
    Some((d, drawn))
}
