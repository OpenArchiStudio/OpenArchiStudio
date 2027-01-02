//! Dimensions in 3D views (`Element::Dimension3D`), as Revit's aligned dimension in a 3D view: how far apart two points of
//! the model are, or a point and an edge, or two parallel edges (square to them). It draws as its dimension type says: a
//! witness line from each end of what it measures to its line, which runs through a point picked off it, a tick at each end
//! and its number lettered along it, over the picture (nothing hides it). The core works out what it measures and draws it,
//! in pixels through a camera, as [`Mark`]s: painted into the processor's picture ([`paint`]), lines on a sheet, and what a
//! front end draws over the graphics card's picture; a front end only picks ([`pick`], [`line_through`]).

use crate::font;
use crate::graphics::Look;
use crate::ids::Key;
use crate::model::Dimension3D;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::render::Drawing;
use crate::render::Part;
use crate::render::Prim;
use crate::render::Rgb;
use crate::view3d::Camera;
use crate::view3d::Image;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;
pub use openarchistudio_model::dims3d::*;

/// Pixels a millimetre of paper takes on a screen of 96 dots an inch: how big a dimension's ticks and number are on screen.
pub const SCREEN: f64 = 96.0 / 25.4;

/// A line a dimension draws, in pixels of the picture (y down): its points, how wide and in what colour, and whose it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Mark {
    pub owner: Id,
    pub pts: Vec<(f32, f32)>,
    pub width: f32,
    pub color: Rgb,
    pub number: u8,
    pub filled: bool,
}

impl Mark {
    pub(crate) fn draw(self, drawing: &mut Drawing) {
        drawing.own(Some(self.owner));
        let part = if self.number == 0 { Part::Projection } else { Part::IndexedPen(self.number) };
        let prev = std::mem::replace(&mut drawing.part, part);
        if self.filled {
            drawing.push(Prim::Fill { rings: vec![self.pts], color: self.color, alpha: 255 });
        } else {
            drawing.push(Prim::Line { pts: self.pts, width: self.width, color: self.color, dash: None, closed: false });
        }
        drawing.part = prev;
    }
}

/// Where its line runs: from over its first point to over its second, moved square off them to pass through `d.at`.
pub fn line(d: &Dimension3D) -> (P3, P3) {
    let (p, q) = measured(d);
    let u = unit(sub(q, p));
    let off = sub(d.at, p);
    let off = sub(off, mul(u, dot(off, u)));
    (add(p, off), add(q, off))
}

/// How far apart `a` and `b` are, and how far from `a` to `b` along x, y and z: what the Measure tool reads in a 3D view. Each
/// axis's is unsigned: it says how long, as a ruler does, and the picture says which way.
pub fn reading(a: P3, b: P3) -> (f64, P3) {
    let d = sub(b, a);
    (dot(d, d).sqrt(), d.map(f64::abs))
}

/// What a chain of points measures, as the Measure tool reads it in a 3D view: how long it is end to end (and back to its start,
/// `closed`), and, closed round three points or more that lie in one plane (within a millimetre), the area they enclose, mm².
pub fn chain_reading(points: &[P3], closed: bool) -> (f64, Option<f64>) {
    let n = points.len();
    let edge = |i: usize| (points[i], points[(i + 1) % n]);
    let edges = if closed { n } else { n.saturating_sub(1) };
    let total = (0..edges)
        .map(|i| {
            let (a, b) = edge(i);
            reading(a, b).0
        })
        .sum();
    if !closed || n < 3 {
        return (total, None);
    }
    // Newell's normal: its length is twice the area of a plane polygon, whichever way it faces.
    let mut normal = [0.0; 3];
    for i in 0..n {
        let (a, b) = edge(i);
        normal[0] += (a[1] - b[1]) * (a[2] + b[2]);
        normal[1] += (a[2] - b[2]) * (a[0] + b[0]);
        normal[2] += (a[0] - b[0]) * (a[1] + b[1]);
    }
    let twice = dot(normal, normal).sqrt();
    if !(twice.is_finite() && twice > 1e-9) {
        return (total, None);
    }
    let unit = mul(normal, 1.0 / twice);
    let off = dot(points[0], unit);
    let planar = points.iter().all(|p| (dot(*p, unit) - off).abs() <= 1.0);
    (total, planar.then_some(twice / 2.0))
}

/// Where a pick at pixel `at` through `cam` puts the line of a dimension from `p` to `q`: on the plane through them that
/// faces the camera most. None where the view runs along it.
pub fn line_through(cam: &Camera, p: P3, q: P3, at: (f64, f64)) -> Option<P3> {
    let u = unit(sub(q, p));
    let to = cam.toward(p);
    let n = unit(sub(to, mul(u, dot(to, u))));
    let on = cam.unproject(at);
    let (from, along) = match cam.eye() {
        Some(eye) => (eye, sub(on, eye)),
        None => (on, cam.toward(on)),
    };
    let k = dot(along, n);
    let t = dot(sub(p, from), n) / k;
    (k.abs() > 1e-9 && t.is_finite()).then(|| add(from, mul(along, t))).filter(|x| x.iter().all(|v| v.is_finite()))
}

/// What the 3D dimensions of `view` that `look` shows draw through `cam`, `mm` pixels to a millimetre of paper.
pub fn marks(m: &Model, view: impl Key, cam: &Camera, look: &Look, mm: f64) -> Vec<Mark> {
    projected_marks(m, view, &cam.projector(), look, mm, None, &mut Default::default())
}

pub(crate) type Witnesses = std::collections::BTreeMap<Id, HostGeometry>;

pub(crate) fn draw_projected(m: &Model, view: impl Key, cam: &crate::view3d::Projector, look: &Look, mm: f64, paper: &mut Drawing) {
    draw_projected_kept(m, view, cam, look, mm, paper, &mut Default::default());
}

pub(crate) fn draw_projected_kept(
    m: &Model,
    view: impl Key,
    cam: &crate::view3d::Projector,
    look: &Look,
    mm: f64,
    paper: &mut Drawing,
    witnesses: &mut Witnesses,
) {
    projected_marks(m, view, cam, look, mm, Some(paper), witnesses);
}

fn projected_marks(
    m: &Model,
    view: impl Key,
    cam: &crate::view3d::Projector,
    look: &Look,
    mm: f64,
    mut paper: Option<&mut crate::render::Drawing>,
    boxes: &mut Witnesses,
) -> Vec<Mark> {
    let Some(g) = m.elements.guid(view) else { return Vec::new() };
    let lookup = m.lookup();
    let mut views = std::collections::BTreeSet::from([g]);
    if let Some(Element::View3D(v)) = m.elements.get(g)
        && let Some(doc) = &v.document
    {
        views.extend(lookup.rare("view3d").filter_map(|id| match m.elements.get(id) {
            Some(Element::View3D(v)) if v.document.as_ref().is_some_and(|d| d.source == doc.source) => Some(m.guid(id)),
            _ => None,
        }));
    } else if m.section(g).is_some()
        && let Some(source) = m.browser.sources.iter().find(|s| s.id == g)
    {
        // Different scales and the parallel steps of a single cut use
        // one set of model references. Each frame has its own camera.
        views.extend(m.browser.sources.iter().filter(|s| s.source == source.source && m.section(s.id).is_some()).map(|s| s.id));
    }
    let mine = |id: Id, e: &'_ Element| match e {
        Element::Dimension3D(d) if views.contains(&d.view) && look.shows(id) => Some(id),
        Element::Spot(s) if paper.is_some() && s.projection.is_some() && views.contains(&s.view) && look.shows(id) => Some(id),
        _ => None,
    };
    // A dimension points at its view: the view's referrers, in the order of their ids, are its dimensions and more.
    let mut found: Vec<Id> = views.iter().flat_map(|key| lookup.referrers(key)).filter_map(|id| mine(id, m.elements.get(id)?)).collect();
    if views.len() > 1 {
        found.sort_unstable();
        found.dedup();
    }
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        assert_eq!(
            found,
            m.elements.iter().filter_map(|(id, e)| mine(*id, e)).collect::<Vec<_>>(),
            "a 3D view's dimensions, from the lookup, aren't every one in it"
        );
    }
    let mut spots = Vec::new();
    let dims: Vec<_> = found
        .into_iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Dimension3D(d)) if !d.chain.as_ref().is_some_and(|c| c.detached) => Some((id, d)),
            Some(Element::Spot(s)) => {
                spots.push((id, s));
                None
            }
            _ => None,
        })
        .collect();
    // The caller only keeps hosts known to be unchanged. Project every
    // span again: an adjacent label can move with either endpoint.
    let missing = dims
        .iter()
        .filter_map(|(_, d)| d.chain.as_deref())
        .flat_map(|c| c.anchors.iter().flatten())
        .map(|a| a.element)
        .chain(spots.iter().filter_map(|(_, s)| s.host))
        .filter_map(|host| m.elements.id(host))
        .filter(|id| !boxes.contains_key(id))
        .collect();
    boxes.extend(crate::view3d::witness_geometry(m, &missing));
    if let Some(paper) = paper.as_deref_mut() {
        for (id, spot) in spots {
            let mut live = spot.clone();
            live.at.1 = spot_elevation(m, spot, boxes);
            if let Some(p) = &mut live.projection {
                // The batch above already resolved the host for the text.
                p.host_span = None;
            }
            if spot.view != g
                && let (Some(from), Some(to)) = (m.section(spot.view), m.section(g))
            {
                let point = from.start + (from.end - from.start).unit() * spot.at.0;
                live.at.0 = (point - to.start).dot((to.end - to.start).unit());
            }
            live.view = g;
            paper.own(Some(id));
            let at = paper.view.px(live.at);
            crate::render::spot_mark(paper, m, &live, at, live.at);
        }
    }
    // A witness shared with the next visible span has just one slash and
    // no line extension. Derive this at view time so filtering and moving a
    // coincident pair can change which end is free.
    let mut starts = std::collections::BTreeMap::new();
    let mut ends = std::collections::BTreeMap::new();
    use rayon::prelude::*;
    let boxes = &*boxes;
    let found: Vec<_> = dims
        .into_par_iter()
        .filter_map(|(id, d)| {
            let mut live = resolved(m, d, boxes);
            // The same witnesses may appear on several saved views of
            // this document. Use this frame's format for spacing and ink.
            live.view = g;
            if live.chain.as_ref().is_some_and(|c| c.detached || length(&live) <= 1e-5) {
                return None;
            }
            let t = number_type(m, &live);
            let (a, b) = line(&live);
            let ((x, y, _), (u, v, _)) = (cam.at(a), cam.at(b));
            let span = (x - u).hypot(y - v).max(1e-10);
            let direction = ((u - x) / span, (v - y) / span);
            let scale = cam.scale_at(mul(add(a, b), 0.5)) / mm;
            let manual = live.chain.as_ref().and_then(|c| c.label).map(|p| p.map(|n| n * scale));
            let space = crate::dims::NumberSpace::new(&t, &number(m, &live, &t), span / mm, direction, manual);
            Some(((id, live), space))
        })
        .collect();
    let (spans, mut space): (Vec<_>, Vec<_>) = found.into_iter().unzip();
    for (k, (_, live)) in spans.iter().enumerate() {
        if let Some(chain) = &live.chain {
            starts.insert((chain.source, chain.witnesses[0]), k);
            ends.insert((chain.source, chain.witnesses[1]), k);
        }
    }
    for ((_, live), slot) in spans.iter().zip(&mut space) {
        if let Some(c) = &live.chain {
            slot.adjacent = [ends.get(&(c.source, c.witnesses[0])).copied(), starts.get(&(c.source, c.witnesses[1])).copied()];
        }
    }
    crate::dims::NumberSpace::arrange(&mut space);
    let placed: Vec<_> = spans.iter().zip(&space).collect();
    let marks: Vec<Vec<Mark>> = match paper {
        Some(paper) => crate::render::apart::each(
            paper,
            &placed,
            || (),
            |d, (), ((id, live), slot)| projected(m, *id, live, cam, mm, Some(slot), Some(d)),
        ),
        None => placed.par_iter().map(|((id, live), slot)| projected(m, *id, live, cam, mm, Some(slot), None)).collect(),
    };
    marks.into_iter().flatten().collect()
}

/// What dimension `d` (element `owner`, or one being placed) draws through `cam`, `mm` pixels to a millimetre of paper: its
/// witness lines, its line, its ticks and its number, as its type says. Nothing where an end of it is behind the eye.
pub fn marks_of(m: &Model, owner: Id, d: &Dimension3D, cam: &Camera, mm: f64) -> Vec<Mark> {
    projected(m, owner, d, &cam.projector(), mm, None, None)
}

fn number_type(m: &Model, d: &Dimension3D) -> crate::dims::DimensionType {
    let mut t = m.dimension_types.get(&d.type_name).cloned().unwrap_or_default();
    if let Some(style) = d.chain.as_ref().and_then(|c| c.lettering.as_ref()) {
        style.apply(&mut t);
    }
    t
}

fn number(m: &Model, d: &Dimension3D, t: &crate::dims::DimensionType) -> String {
    let readout = d.chain.as_ref().and_then(|c| c.retained_measure).unwrap_or_else(|| length(d));
    let format = m.dimension_format(d.view);
    let mut text = format.length(t, readout);
    if let Some(c) = &d.chain {
        if text.len() > 3 && text.bytes().all(|v| v.is_ascii_digit()) {
            for i in (1..=(text.len() - 1) / 3).rev() {
                text.insert(text.len() - i * 3, '\u{00a0}');
            }
        }
        if let Some(value) = &c.value {
            text = crate::dims::custom_label(value, &text);
        }
    }
    text
}

fn projected(
    m: &Model,
    owner: Id,
    d: &Dimension3D,
    cam: &crate::view3d::Projector,
    mm: f64,
    slot: Option<&crate::dims::NumberSpace>,
    paper: Option<&mut crate::render::Drawing>,
) -> Vec<Mark> {
    let neighbours = slot.map_or([false; 2], |s| s.adjacent.map(|a| a.is_some()));
    let t = number_type(m, d);
    let set = m.pen_sets.sets.get(&m.pen_set(d.view));
    let inherited = d.chain.as_ref().and_then(|_| m.element_pen(owner));
    let weights = m.line_weights().at(m.units.default_scale());
    let pen = |p, number: u8| {
        let ink = set.and_then(|s| s.entry(if number == 0 { inherited? } else { number }));
        let [r, g, b] = ink.map_or(t.color, |s| s.rgb);
        let width = ink.map_or_else(|| weights.mm(p, true), |s| s.mm) * mm;
        (width.max(if paper.is_some() { 0.05 } else { 1. }) as f32, Rgb(r, g, b), number)
    };
    let line_pen = pen(t.line_pen, t.line_number);
    let marker_pen = pen(t.tick_pen, t.marker_number);
    let text_pen = pen(t.tick_pen, t.text_number);
    let (p, q) = measured(d);
    let (a, b) = line(d);
    let at = |x: P3| -> Option<(f64, f64)> {
        cam.line_in_front(x, x)?;
        let (x, y, _) = cam.at(x);
        (x.is_finite() && y.is_finite()).then_some((x, y))
    };
    let [wp, wq] = d.chain.as_ref().map_or([p, q], |c| c.origins);
    let (Some(sp), Some(sq), Some(sa), Some(sb)) = (at(wp), at(wq), at(a), at(b)) else { return Vec::new() };
    let v2 = |a: (f64, f64), b: (f64, f64)| (b.0 - a.0, b.1 - a.1);
    let len = |v: (f64, f64)| v.0.hypot(v.1);
    let norm = |v: (f64, f64), or: (f64, f64)| {
        let l = len(v);
        if l > 1e-6 { (v.0 / l, v.1 / l) } else { or }
    };
    // Along the line on screen, and square to it.
    let along = norm(v2(sa, sb), (1.0, 0.0));
    let across = (-along.1, along.0);
    // Project the plane's transverse axis independently. A screen-space
    // right angle would make an isometric slash point along the wrong axis.
    let transverse = d
        .chain
        .as_ref()
        .and_then(|chain| {
            let axis = chain.axis.unwrap_or_else(|| unit(sub(b, a)));
            let v = crate::view3d::cross(axis, chain.plane_normal?);
            let dir = norm(v2(sa, at(add(a, v))?), across);
            ((dir.0 * along.1 - dir.1 * along.0).abs() > 1e-6).then_some(dir)
        })
        .unwrap_or(across);
    let mut out = Vec::new();
    let mut put = |pts: Vec<(f64, f64)>, (width, color, number), filled| {
        let pts: Vec<(f32, f32)> = pts.into_iter().map(|(x, y)| (x as f32, y as f32)).collect();
        if pts.iter().all(|(x, y)| x.is_finite() && y.is_finite()) {
            out.push(Mark { owner, pts, width, color, number, filled });
        }
    };
    let plus = |a: (f64, f64), v: (f64, f64), k: f64| (a.0 + v.0 * k, a.1 + v.1 * k);
    // On a recovered chain the readout stays centred between the
    // surviving references. Archival ticks start at the first witness.
    // Once a host changes the span, resolved() clears the retained value.
    let retained = d.chain.as_ref().and_then(|c| c.retained_measure);
    let stop = retained.filter(|n| *n < dist(p, q)).and_then(|n| at(add(a, mul(unit(sub(b, a)), n)))).unwrap_or(sb);
    let witness = plus(sq, v2(sb, stop), 1.);
    // Witness lines, from a gap off what it measures to past its line; across it where the line runs over what it measures.
    for (i, (from, to)) in [(sp, sa), (witness, stop)].into_iter().enumerate() {
        if t.text_only {
            break;
        }
        if i == 0 && neighbours[0] {
            continue;
        }
        let off = v2(to, from);
        let dir = if t.witness == crate::dims::Witness::Short { transverse } else { norm(off, transverse) };
        if let Some((lo, hi)) = t.witness_span(len(off) / mm) {
            put(vec![plus(to, dir, lo * mm), plus(to, dir, hi * mm)], line_pen, false);
        }
    }
    let line_ext = t.line_extension * mm;
    let left = if neighbours[0] { sa } else { plus(sa, along, -line_ext) };
    let right = if neighbours[1] && retained.is_none() { stop } else { plus(stop, along, line_ext) };
    if !t.text_only {
        put(vec![left, right], line_pen, false);
    }
    // A tick at each end, as the type's.
    let size = t.tick_size * mm;
    for (i, (end, inward)) in [(sa, along), (stop, (-along.0, -along.1))].into_iter().enumerate() {
        if t.text_only {
            break;
        }
        if i == 0 && neighbours[0] && !t.tick.directional() {
            continue;
        }
        let axis = if t.tick.directional() { inward } else { along };
        let normal = if matches!(t.tick, crate::dims::Tick::Diagonal | crate::dims::Tick::HalfDiagonal) { transverse } else { across };
        t.tick.paths(size, |path, filled| {
            let pts = path.into_iter().map(|[x, y]| plus(plus(end, axis, x), normal, -y)).collect();
            put(pts, marker_pen, filled);
        });
    }
    // Its number, along the line, on the side of it away from what it measures, reading from the left.
    let text = number(m, d, &t);
    let h = t.text_size * mm;
    let read = if along.0 < -1e-9 || (along.0.abs() <= 1e-9 && along.1 > 0.0) { (-along.0, -along.1) } else { along };
    let up = (read.1, -read.0);
    // Keep the frame of the stored offset tied to the measured span.
    // A change of reading direction only rotates the lettering about its centre.
    let text_dir = if t.horizontal_text {
        (1., 0.)
    } else if t.read == crate::dims::Read::UpThenRight && read.1.abs() > read.0.abs() {
        (-read.0, -read.1)
    } else {
        read
    };
    let text_up = (text_dir.1, -text_dir.0);
    let away = norm(v2(sp, sa), (0.0, -1.0));
    let middle = ((sa.0 + sb.0) / 2.0, (sa.1 + sb.1) / 2.0);
    let centre_height = t.label_height() * mm;
    let off = centre_height - h * 0.5;
    let base = if away.0 * up.0 + away.1 * up.1 >= 0.0 { plus(middle, up, off) } else { plus(middle, up, -(off + h)) };
    let centre = if let Some(space) = slot.filter(|_| d.chain.is_some()) {
        let [x, y] = space.offset;
        plus(plus(middle, along, x * mm), up, y * mm)
    } else {
        plus(base, up, 0.5 * h)
    };
    let scale = cam.scale_at(mul(add(a, b), 0.5));
    if let Some(drawing) = paper {
        let ty = t.lettering();
        let layout = crate::text::layout(&ty, &text, &crate::text::styles(&ty, &text, false, &[]));
        // The stored centre is halfway up the printed capitals. Leading
        // and descenders belong to the layout box, not the dimension.
        let baseline = layout.lines.first().map_or(t.text_size, |line| line.baseline);
        if d.chain.is_some() {
            let point = |(x, y): (f64, f64)| (x as f32, y as f32);
            drawing.dimension_labels.push(crate::render::DimensionLabel {
                size: crate::render::DimensionLabel::size(layout.width, t.text_size, mm as f32, text_dir.1.atan2(text_dir.0) as f32),
                owner,
                segment: 0,
                text: text.clone(),
                centre: point(centre),
                station: point(middle),
                along: (along.0 * scale, along.1 * scale),
                above: (up.0 * scale, up.1 * scale),
            });
        }
        let at = plus(centre, text_up, baseline * mm - 0.5 * h);
        let (x, y) = plus(at, text_dir, -layout.width * mm * 0.5);
        let frame = crate::render::NoteFrame { at: (x as f32, y as f32), k: mm as f32, angle: text_dir.1.atan2(text_dir.0) as f32 };
        drawing.own(Some(owner));
        for mark in out.drain(..) {
            mark.draw(drawing);
        }
        crate::render::dimension_lettering(drawing, &t, &layout, frame, text_pen.1);
        return out;
    }
    let w = f64::from(font::width(&text, h as f32));
    let base = plus(centre, text_up, -0.5 * h);
    for stroke in font::strokes(&text, (-w / 2.0) as f32, 0.0, h as f32) {
        let pts = stroke.into_iter().map(|(x, y)| {
            let (x, y) = (f64::from(x), f64::from(y));
            (base.0 + text_dir.0 * x - text_up.0 * y, base.1 + text_dir.1 * x - text_up.1 * y)
        });
        put(pts.collect(), (text_pen.0.min(line_pen.0 + 1.0), text_pen.1, text_pen.2), false);
    }
    out
}

/// `marks` painted into `image`, each as wide as it says.
pub fn paint(image: &mut Image, marks: &[Mark]) {
    let (w, h) = (image.width as i64, image.height as i64);
    for mk in marks {
        // Dots and filled arrowheads are convex. Intersect the closed
        // outline with each pixel row, including the final return edge.
        if mk.filled && mk.pts.len() >= 3 {
            let y0 = mk.pts.iter().map(|p| p.1).fold(f32::INFINITY, f32::min).floor() as i64;
            let y1 = mk.pts.iter().map(|p| p.1).fold(f32::NEG_INFINITY, f32::max).ceil() as i64;
            for row in y0.max(0)..y1.min(h) {
                let y = row as f32 + 0.5;
                let (mut lo, mut hi) = (f32::INFINITY, f32::NEG_INFINITY);
                for (&(a, b), &(c, d)) in mk.pts.iter().zip(mk.pts.iter().cycle().skip(1)) {
                    if (b <= y) != (d <= y) {
                        let x = a + (c - a) * ((y - b) / (d - b));
                        lo = lo.min(x);
                        hi = hi.max(x);
                    }
                }
                let start = ((lo - 0.5).ceil() as i64).clamp(0, w);
                let stop = ((hi - 0.5).ceil() as i64).clamp(0, w);
                if start < stop
                    && let Some(pixels) = image.rgba.get_mut((4 * (row * w + start)) as usize..(4 * (row * w + stop)) as usize)
                {
                    for pixel in pixels.as_chunks_mut::<4>().0 {
                        pixel[..3].copy_from_slice(&[mk.color.0, mk.color.1, mk.color.2]);
                    }
                }
            }
            continue;
        }
        let r = (f64::from(mk.width) / 2.0).max(0.5);
        let reach = r.ceil() as i64;
        for seg in mk.pts.windows(2) {
            let [(x0, y0), (x1, y1)] = [seg[0], seg[1]].map(|(x, y)| (f64::from(x), f64::from(y)));
            // A quarter of a pixel apart, so a slanting line misses none of the pixels it crosses.
            let steps = (((x1 - x0).hypot(y1 - y0) * 4.0).ceil() as usize).clamp(1, 1 << 18);
            for k in 0..=steps {
                let t = k as f64 / steps as f64;
                let (x, y) = (x0 + (x1 - x0) * t, y0 + (y1 - y0) * t);
                for dy in -reach..=reach {
                    for dx in -reach..=reach {
                        let (px, py) = (x.floor() as i64 + dx, y.floor() as i64 + dy);
                        // The pixel the point is in, and those whose middles are within the line's half width.
                        let near = (dx, dy) == (0, 0) || ((px as f64 + 0.5 - x).powi(2) + (py as f64 + 0.5 - y).powi(2)).sqrt() <= r;
                        if near && (0..w).contains(&px) && (0..h).contains(&py) {
                            let at = 4 * (py as usize * w as usize + px as usize);
                            if let Some(c) = image.rgba.get_mut(at..at + 3) {
                                c.copy_from_slice(&[mk.color.0, mk.color.1, mk.color.2]);
                            }
                        }
                    }
                }
            }
        }
    }
}

fn hits(marks: &[Mark], at: (f64, f64), reach: f64) -> impl Iterator<Item = (Id, f64)> + '_ {
    use crate::geom::{P2, dist_to_segment};
    let point = |(x, y): (f32, f32)| P2(x.into(), y.into());
    marks.iter().flat_map(move |mk| {
        mk.pts.windows(2).filter_map(move |s| {
            let distance = dist_to_segment(P2(at.0, at.1), point(s[0]), point(s[1]));
            (distance <= reach).then_some((mk.owner, distance))
        })
    })
}

/// The dimension whose marks pass nearest pixel `at`, within `reach` pixels.
pub fn pick(marks: &[Mark], at: (f64, f64), reach: f64) -> Option<Id> {
    hits(marks, at, reach).min_by(|a, b| a.1.total_cmp(&b.1)).map(|(id, _)| id)
}

/// Each dimension under the pointer, nearest mark first, in the same order as ordinary picking.
pub fn pick_all(marks: &[Mark], at: (f64, f64), reach: f64) -> Vec<Id> {
    let mut hits: Vec<_> = hits(marks, at, reach).collect();
    hits.sort_by(|a, b| a.1.total_cmp(&b.1));
    let mut seen = std::collections::BTreeSet::new();
    hits.into_iter().map(|(id, _)| id).filter(|id| seen.insert(*id)).collect()
}

#[cfg(test)]
mod chain {
    use super::chain_reading;

    #[test]
    fn view_dimension_format_in_3d_keeps_explicit_type_units() {
        use super::{Dimension3D, Element, Model, number};
        use crate::model::View3D;
        use crate::units::Units;
        use serde_json::json;
        let mut m = Model::new("Studio");
        let view = m.insert(Element::View3D(View3D::default_view()));
        let mut drawing: Dimension3D = serde_json::from_value(json!({
            "view":m.guid(view),"refs":[{"at":[0,0,0]},{"at":[850,0,0]}],"at":[0,200,0]
        }))
        .unwrap();
        let other = m.insert(Element::View3D(View3D::default_view()));
        let Some(Element::View3D(v)) = m.elements.get_mut(view) else { panic!("missing camera") };
        v.graphics.dimension_format = Some(crate::dims::DimensionFormat { units: Units::Metres, decimals: Some(3), trim_zeros: true });
        let mut t = crate::dims::DimensionType::default();
        assert_eq!(number(&m, &drawing, &t), "0.85");
        let feet = crate::dims::DimensionFormat { units: Units::Feet, decimals: Some(3), trim_zeros: true };
        assert_eq!(feet.length(&t, 3048.), "10'");
        assert_eq!(feet.length(&t, 0.), "0'");
        assert_eq!(feet.length(&t, -152.4), "-0.5'");
        t.units = Some(Units::Centimetres);
        t.decimals = Some(1);
        assert_eq!(number(&m, &drawing, &t), "85.0");
        drawing.view = m.guid(other);
        assert_eq!(number(&m, &drawing, &Default::default()), m.units.length_to(850., m.decimals));
    }

    #[test]
    fn projected_spot_and_section_chain_follow_the_slab_after_reopen_and_moving_the_cut() {
        use super::{Element, Model, current_bounds, length, resolved};
        use crate::geom::P2;
        use crate::ids::Guid;
        use crate::model::{DimKind, Spot, SpotProjection};
        use crate::render::{View, section};
        use serde_json::json;

        let mut m = Model::new("Studio");
        let slab = serde_json::from_value(json!({
            "type":m.default_type("floor").unwrap(), "level":m.guid(m.levels()[0].0), "offset":1200,
            "boundary":[[0,0],[3000,0],[3000,1500],[0,1500]]
        }))
        .unwrap();
        let slab = m.insert(Element::Floor(slab));
        let cut = serde_json::from_value(json!({"name":"Cross cut","start":[-500,100],"end":[3500,100]})).unwrap();
        let cut = m.insert(Element::Section(cut));
        let view = m.guid(cut);
        let boxes = crate::view3d::witness_geometry(&m, &[slab].into_iter().collect());
        let host = &boxes[&slab];
        let z = host.bounds[1][2];
        let mut spot = Spot::new(view, P2(1200., z));
        spot.host = Some(m.guid(slab));
        spot.projection =
            Some(Box::new(SpotProjection { source: Guid::new(), reference: None, host_span: Some(host.bounds.map(|p| p[2])) }));
        let spot = m.insert(Element::Spot(spot));
        let anchor = host.anchor(&m, m.guid(slab), [3000., 100., z]);
        let chain = serde_json::from_value(json!({
            "view":view, "type":m.dimension_type_for_new(DimKind::Aligned),
            "refs":[{"at":[3200,100,0]}, {"at":[3200,100,z]}], "at":[3200,100,0],
            "chain":{"source":Guid::new(),"witnesses":[Guid::new(),Guid::new()],"anchors":[null,anchor],
                "origins":[[3000,100,0],[3000,100,z]]}
        }))
        .unwrap();
        let chain = m.insert(Element::Dimension3D(chain));
        m.sync_library();
        let (mut saved, warnings) = Model::read(&m.to_json().unwrap()).unwrap();
        assert!(warnings.is_empty());
        let check = |m: &Model, expected| {
            let Some(Element::Spot(mark)) = m.elements.get(spot) else { panic!("missing spot") };
            let Some(Element::Dimension3D(d)) = m.elements.get(chain) else { panic!("missing chain") };
            assert_eq!(m.spot_value(mark), Some(expected));
            assert_eq!(length(&resolved(m, d, &current_bounds(m, std::iter::once(d)))), expected);
            let drawing = section(m, cut, View { width: 900, height: 600, scale: 0.15, cx: 2000., cy: 1000., angle: 0. });
            assert!(drawing.owners.contains(&Some(spot)));
            assert!(drawing.owners.contains(&Some(chain)));
        };
        check(&saved, z);
        let Some(Element::Section(s)) = saved.elements.get_mut(cut) else { panic!("missing section") };
        s.start.1 += 250.;
        s.end.1 += 250.;
        let Some(Element::Floor(f)) = saved.elements.get_mut(slab) else { panic!("missing floor") };
        f.offset += 400.;
        saved.sync_library();
        check(&saved, z + 400.);
    }

    #[test]
    fn a_slab_corner_follows_either_original_edge_and_hides_only_its_span_when_both_are_gone() {
        use super::{Camera, Element, Look, Model, current_bounds, length, marks, resolved};
        use crate::geom::P2;
        use crate::ids::Guid;
        use crate::model::{DimKind, Floor};
        use crate::sketch::{SketchLine, lines_of};
        use serde_json::json;

        let mut m = Model::new("Slab corner");
        let level = m.guid(100000);
        let mut floor: Floor = serde_json::from_value(json!({
            "type":m.default_type("floor").unwrap(), "level":level,
            "boundary":[[0,0],[400,0],[1000,500],[1000,1000],[0,1000]]
        }))
        .unwrap();
        floor.sketch = lines_of(&floor.boundary, &[]);
        let slab = m.insert(Element::Floor(floor));
        m.sync_library();
        let boxes = openarchistudio_model::view3d::witness_geometry(&m, &[slab].into_iter().collect());
        let anchor = boxes[&slab].anchor(&m, m.guid(slab), [400., 0., 0.]);
        let source = Guid::new();
        let shared = Guid::new();
        let mut span = |from, to, witnesses: [Guid; 2], anchor: Option<crate::model::DimensionHost>| {
            let d = serde_json::from_value(json!({
                "view":level, "type":m.dimension_type_for_new(DimKind::Aligned),
                "refs":[{"at":[from,-200,0]}, {"at":[to,-200,0]}], "at":[from,-200,0],
                "chain":{
                    "source":source, "witnesses":witnesses, "anchors":[null,anchor],
                    "origins":[[from,0,0],[to,0,0]]
                }
            }))
            .unwrap();
            m.insert(Element::Dimension3D(d))
        };
        let neighbour = span(-500, 0, [Guid::new(), shared], None);
        let measured = span(0, 400, [shared, Guid::new()], Some(anchor));
        // A second view projects this very corner onto a plane in front
        // of the slab. Depth changes must not displace its witness line.
        let Some(Element::Dimension3D(mut projected)) = m.elements.get(measured).cloned() else { panic!() };
        let chain = projected.chain.as_mut().unwrap();
        chain.source = Guid::new();
        chain.witnesses = [Guid::new(), Guid::new()];
        chain.origins = [[0., -100., 0.], [400., -100., 0.]];
        let Some(crate::model::WitnessAttachment::Boundary { projection, .. }) = &mut chain.anchors[1].as_mut().unwrap().attachment else {
            panic!("missing corner");
        };
        *projection = Some(P2(1., 0.));
        let Some(Element::Floor(f)) = m.elements.get(slab) else { panic!() };
        let mut middle = projected.clone();
        let host = &boxes[&slab];
        let z = host.bounds[0][2];
        let p = [500., -100., z];
        let chain = middle.chain.as_mut().unwrap();
        chain.source = Guid::new();
        chain.witnesses = [Guid::new(), Guid::new()];
        chain.origins[1] = p;
        chain.anchors[1].as_mut().unwrap().attachment = Some(host.slab_midpoint(f, P2(1., 0.), p).unwrap());
        assert!(host.slab_midpoint(f, P2(1., 0.), [400., -100., z]).is_none());
        middle.refs[1].at[0] = 500.;
        let middle = m.insert(Element::Dimension3D(middle));
        let projected = m.insert(Element::Dimension3D(projected));
        let (mut saved, warnings) = Model::read(&m.to_json().unwrap()).unwrap();
        assert!(warnings.is_empty());
        let cam = Camera { width: 1200, height: 900, azimuth: -90., elevation: 90., target: [0.; 3], scale: 0.5, lens: None };
        let visible = |m: &Model, id| marks(m, level, &cam, &Look::default(), super::SCREEN).iter().any(|mark| mark.owner == id);
        let read = |m: &Model| {
            let Some(Element::Dimension3D(d)) = m.elements.get(measured) else { panic!("missing span") };
            length(&resolved(m, d, &current_bounds(m, std::iter::once(d))))
        };
        assert_eq!(read(&saved), 400.);
        // The extents are unchanged. Only the outgoing edge still identifies the moved corner.
        let Some(Element::Floor(f)) = saved.elements.get_mut(slab) else { panic!("missing floor") };
        f.boundary[1] = P2(700., 100.);
        f.sketch[0] = SketchLine::new(f.boundary[0], f.boundary[1]);
        f.sketch[1].curve = crate::curves::Curve::line(f.boundary[1], f.boundary[2]);
        saved.sync_library();
        assert_eq!(read(&saved), 700.);
        assert!(visible(&saved, measured));
        let Some(Element::Dimension3D(d)) = saved.elements.get(projected) else { panic!() };
        let live = resolved(&saved, d, &current_bounds(&saved, std::iter::once(d)));
        assert_eq!(length(&live), 700.);
        assert_eq!(live.chain.unwrap().origins[1], [700., -100., 0.]);
        // A coincident replacement with a new identity cannot own this witness.
        let Some(Element::Floor(f)) = saved.elements.get_mut(slab) else { panic!("missing floor") };
        f.sketch[1] = SketchLine::new(f.boundary[1], f.boundary[2]);
        saved.sync_library();
        assert!(!visible(&saved, measured));
        assert!(!visible(&saved, projected));
        assert!(visible(&saved, neighbour));
        assert_eq!(saved.elements.get(measured), m.elements.get(measured));
        assert!(visible(&m, measured));
        let Some(Element::Floor(f)) = saved.elements.get_mut(slab) else { panic!() };
        for q in &mut f.boundary {
            q.0 *= 1.5;
            q.1 += 250.;
        }
        f.sketch = lines_of(&f.boundary, &[]);
        saved.sync_library();
        let Some(Element::Dimension3D(d)) = saved.elements.get(middle) else { panic!() };
        let live = resolved(&saved, d, &current_bounds(&saved, std::iter::once(d)));
        assert_eq!(live.chain.unwrap().origins[1], [750., -100., z]);
    }

    #[test]
    fn a_closed_chain_in_one_plane_has_an_area_and_one_out_of_it_none() {
        // A 4 m by 3 m rectangle up a wall: 14 m round, 12 m².
        let wall = [[0.0, 0.0, 0.0], [4000.0, 0.0, 0.0], [4000.0, 0.0, 3000.0], [0.0, 0.0, 3000.0]];
        assert_eq!(chain_reading(&wall, false), (11000.0, None), "open: no area, and no way back");
        let (total, area) = chain_reading(&wall, true);
        assert_eq!(total, 14000.0);
        assert!((area.unwrap_or_default() - 12e6).abs() < 1e-3);
        let bent = [[0.0, 0.0, 0.0], [4000.0, 0.0, 0.0], [4000.0, 500.0, 3000.0], [0.0, 0.0, 3000.0]];
        assert_eq!(chain_reading(&bent, true).1, None, "not in one plane");
    }
}
