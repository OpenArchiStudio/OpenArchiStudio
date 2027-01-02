//! Plan views: what a level's plan shows, as a display list of filled rings and polylines in
//! pixels, drawn to SVG or PNG. Drafting conventions: walls and columns the cut plane passes
//! through get a heavy outline and grey poché, and below it a thin one (faint past the view
//! range's bottom); doors a leaf and swing, windows glass lines, stairs their risers up to the cut
//! line and a walk line, roofs their ridge and hips (dashed overhead, below the view range's top),
//! rooms a tag, grids their type's line and a bubble at each end, dimensions witness lines and ticks
//! (an arc for an angle, an arrow for a radius), door and window tags their mark in a box, text
//! notes their lines, spot elevations a triangle and their height, sections their line and head,
//! elevations a marker, sloped floors their slope arrow, shafts their outline and a cross; all of
//! it inside the plan's crop region. A level's reflected ceiling plan cuts its walls higher, over
//! the doors, and looks up at its ceilings: their outlines and tiles. Sections and elevations draw the
//! same way along their line and up: the cut in poché, levels and grids, notes and spot
//! elevations, over the 3D view's hidden-line picture of what lies beyond.

use crate::font;
use crate::geom;
use crate::geom::P2;
use crate::graphics::Detail;
use crate::graphics::Look;
use crate::graphics::scale_of;
use crate::massing;
use crate::model::Annotation;
use crate::model::CEILING_CUT;
use crate::model::Ceiling;
use crate::model::DetailLine;
use crate::model::Dimension;
use crate::model::Element;
use crate::model::FilledRegion;
use crate::model::Floor;
use crate::model::Function;
use crate::model::Grid;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Key;
use crate::model::Layer;
use crate::model::LeaderKind;
use crate::model::Material;
use crate::model::Model;
use crate::model::Note;
use crate::model::Opening;
use crate::model::Pattern;
use crate::model::PlanPart as Shown;
use crate::model::PlanRange;
use crate::model::Railing;
use crate::model::Ramp;
use crate::model::Roof;
use crate::model::Section;
use crate::model::Shaft;
use crate::model::Stair;
use crate::model::TOL;
use crate::model::Tag;
use crate::model::View3D;
use crate::model::Wall;
use crate::pen::Pen;
use crate::pen::Weights;
use crate::sheet;
use crate::stairs;
use crate::styles::BY_CATEGORY;
use crate::styles::ObjectStyle;
use crate::table;
use crate::texture::Sampler;
use crate::view_range::Zone;
use crate::view3d;
use crate::view3d::Camera;
use crate::view3d::Clip;
pub use crate::view3d::FragmentStats;
use crate::view3d::Image;
use crate::view3d::Scene;
pub use crate::view3d::SectionCache;
use crate::walls;
use crate::walls::Axis;
pub use again::PlanKept;
use dimensions::dimension;
pub use dimensions::dimension_preview;
use openarchistudio_i18n::msg;
pub use openarchistudio_model::render::*;
pub use spots::leader_end;
use std::collections::BTreeMap;
use std::f64::consts::PI;
use std::fmt::Write;
use tiny_skia::Color;
use tiny_skia::FillRule;
use tiny_skia::IntSize;
use tiny_skia::LineCap;
use tiny_skia::LineJoin;
use tiny_skia::Paint;
use tiny_skia::PathBuilder;
use tiny_skia::Pixmap;
use tiny_skia::PixmapPaint;
use tiny_skia::Stroke;
use tiny_skia::StrokeDash;
use tiny_skia::Transform;

pub mod again;
pub(crate) mod apart;
mod construction;

pub mod crop;

pub mod dimensions;

pub mod junctions;

pub mod morphs;

pub mod pick;

pub mod regions;

pub mod section_again;
mod section_options;

pub mod shells;

pub mod spots;

/// Wall poché, the grey of cut walls.
pub const POCHE: Rgb = Rgb(168, 168, 168);

/// A cut compound wall's layers that aren't its structure: lighter.
pub const LIGHT_POCHE: Rgb = Rgb(212, 212, 212);

pub const INK: Rgb = Rgb(25, 25, 25);

pub const FAINT: Rgb = Rgb(120, 120, 120);

/// How far apart a pattern's lines are in a [`Swatch`], px.
const SWATCH_GAP: f64 = 6.0;

/// A reference plane's line in plan.
pub const REFERENCE_PLANE: Rgb = Rgb(70, 140, 90);

/// A mass's outline, dashed.
const MASS: Rgb = Rgb(88, 112, 168);

/// A scope box's outline and name: a muted violet, apart from the model's ink and the reference planes' green.
pub(crate) const SCOPE_BOX: Rgb = Rgb(112, 80, 160);

/// A scope box's dash-dot, its on and off lengths on paper as an annotation line's.
const SCOPE_BOX_DASH: [f32; 4] = [12.0, 3.0, 2.0, 3.0];

/// Room for grid bubbles and the view title around the drawing, px.
pub const MARGIN: f64 = 70.0;

impl Drawing {
    /// Whether primitive `i`'s corners are mitred ([`Part::mitred`]).
    pub(crate) fn mitred(&self, i: usize) -> bool {
        self.parts.get(i).is_none_or(|p| p.mitred())
    }
}

/// The printed centre and the two local axes of an editable dimension
/// number. Axes are pixels per model millimetre in this particular view.
#[derive(Clone, Debug)]
pub struct DimensionLabel {
    pub owner: Id,
    pub segment: usize,
    pub text: String,
    /// Axis-aligned extent of the rotated lettering in drawing pixels.
    pub size: (f32, f32),
    pub centre: (f32, f32),
    pub station: (f32, f32),
    pub along: (f64, f64),
    pub above: (f64, f64),
}

impl DimensionLabel {
    pub(crate) fn size(width: f64, height: f64, scale: f32, angle: f32) -> (f32, f32) {
        let (s, c) = angle.sin_cos();
        let (w, h) = (width as f32 * scale, height as f32 * scale);
        (w * c.abs() + h * s.abs(), w * s.abs() + h * c.abs())
    }

    /// Convert a new centre back to model distances without changing a reference.
    pub fn offset(&self, centre: (f32, f32)) -> Option<[f64; 2]> {
        let dx = f64::from(centre.0 - self.station.0);
        let dy = f64::from(centre.1 - self.station.1);
        let project = |(x, y): (f64, f64)| (dx * x + dy * y) / (x * x + y * y);
        let result = [project(self.along), project(self.above)];
        result.iter().all(|n| n.is_finite()).then_some(result)
    }
}

pub struct Drawing {
    pub dimension_labels: Vec<DimensionLabel>,
    pub view: View,
    pub rounded_print_origin: bool,
    pub prims: Vec<Prim>,
    /// The element each primitive draws, for picking and highlighting.
    pub owners: Vec<Option<Id>>,
    /// What each primitive draws of its element, for overrides.
    pub parts: Vec<Part>,
    /// The pen each stroke or pattern dot is drawn in, for [`Drawing::weigh`] to size; none for other fills, pictures, lettering and
    /// what is sized already (a view's lines on a sheet).
    pub pens: Vec<Option<Pen>>,
    /// The subcategory each primitive is drawn in (`dooropening`), for its object style and the view's overrides of it; none,
    /// its owner's category. It may be shorter than `prims`, which a primitive pushed past it isn't in.
    pub(crate) subs: Vec<Option<&'static str>>,
    regions: regions::Layers,
    /// What it could not draw as asked, in English (a fill pattern too dense, or unsupported lettering): for a front end to say.
    pub notes: Vec<String>,
    /// What the pens draw in this view, mm on paper: the project's line weights at its scale.
    pub(crate) weights: Weights,
    /// The element being drawn now, and the part of it.
    owner: Option<Id>,
    pub(crate) part: Part,
    sub: Option<&'static str>,
    /// How big annotation is drawn, times the pixels it is drawn in: see [`annotation`].
    pub k: f32,
    /// How many times [`sheet::DENSITY`] pixels a mm of the paper the view stands for is, so the pens' size: `k`, not
    /// clamped ([`paper_of`]).
    paper: f32,
    /// How much of what the view cuts it draws.
    detail: Detail,
    pattern_styles: std::sync::Arc<BTreeMap<Id, [crate::graphics::Style; 2]>>,
    /// What a pick takes before anything under it: Site's points, which stand on walls' corners and the like.
    pub(crate) on_top: Vec<Id>,
    /// A clear opening still picks the insert and, for filled walls,
    /// its host. A wall drawn only in outline has no face to pick here.
    apertures: Vec<(Id, Option<Id>, Vec<P2>)>,
    /// World-space references of the openings drawn in this pass. A partial redraw deliberately
    /// leaves reused openings absent: their current references can be read from the model.
    opening_nodes: BTreeMap<Id, [P2; 5]>,
    /// The plan omitted or placed something using the exact screen rectangle.
    window_bound: bool,
    /// The pixels its image fills cover so far, held to [`MAX_IMAGE_FILL`].
    pictured: usize,
    /// Where its primitives are, for picking: made when it is first picked from, once it is finished.
    grid: std::sync::OnceLock<pick::Grid>,
    /// The pass of a plan's draw each primitive was drawn in, and the element that pass was drawing then, for a plan drawn again
    /// after an edit to put what it draws again in their places (`again.rs`). As long as `prims` once [`Drawing::mark`]ed; a pass
    /// over no one element has none.
    pub(crate) stages: Vec<u16>,
    pub(crate) drawers: Vec<Option<Id>>,
    stage: u16,
    drawer: Option<Id>,
}

/// The elements of a ranked pick, in its order.
fn ids_of(found: Vec<(Id, f64)>) -> Vec<Id> {
    found.into_iter().map(|(id, _)| id).collect()
}

impl Drawing {
    /// A canvas plan with no screen-dependent content can keep its geometry
    /// through a dock resize. The canvas also checks the camera and margins.
    pub fn plan_depends_on_window(&self) -> bool {
        self.window_bound
    }

    /// The centre and both endpoints of each jamb, in the order of the plan's dimension references.
    pub fn opening_nodes(&self, id: Id) -> Option<&[P2; 5]> {
        self.opening_nodes.get(&id)
    }

    /// Paint primitives in drawing order, paired with their top-level index for ownership and style.
    pub fn paint_prims(&self) -> impl DoubleEndedIterator<Item = (usize, &Prim)> {
        self.prims.iter().enumerate().flat_map(|(i, p)| p.paint().iter().map(move |p| (i, p)))
    }

    /// A copy through the same view, each primitive as `f` makes it, its owners, parts and pens kept: how it prints in other
    /// colours or other lines. For lettering, `f` sees its fallback paint; placement and layout are kept.
    pub fn restyled(&self, f: impl Fn(&Prim) -> Prim) -> Drawing {
        let mut d = Drawing::new(self.view);
        d.rounded_print_origin = self.rounded_print_origin;
        d.prims = self.prims.iter().map(|p| p.restyled(&f)).collect();
        d.owners = self.owners.clone();
        d.parts = self.parts.clone();
        d.pens = self.pens.clone();
        d.apertures = self.apertures.clone();
        d.opening_nodes = self.opening_nodes.clone();
        d.window_bound = self.window_bound;
        d.notes = self.notes.clone();
        d.dimension_labels = self.dimension_labels.clone();
        d
    }

    /// Turns every primitive from `start` on about `about` (drawing px) by `paper_angle` degrees counter-clockwise on
    /// the paper. The drawing's y is down, so the screen angle is its negative. Owners, parts, pens and subcategories
    /// stay aligned with the primitives; 0° touches nothing.
    pub(crate) fn rotate_from(&mut self, start: usize, about: (f32, f32), paper_angle: f64) {
        if !paper_angle.is_finite() || paper_angle == 0.0 || start >= self.prims.len() {
            return;
        }
        let (sin, cos) = sin_cos_degrees(-paper_angle);
        let angle = sin.atan2(cos);
        // Replaced one by one, never cloned: a picture's pixels are large.
        let dummy = Prim::Line { pts: Vec::new(), width: 0.0, color: Rgb(0, 0, 0), dash: None, closed: false };
        for p in &mut self.prims[start..] {
            let taken = std::mem::replace(p, dummy.clone());
            *p = taken.rotated(about, angle);
        }
    }

    /// Nothing yet, through `view`.
    pub fn new(view: View) -> Drawing {
        Drawing {
            view,
            rounded_print_origin: false,
            dimension_labels: Vec::new(),
            prims: Vec::new(),
            owners: Vec::new(),
            parts: Vec::new(),
            pens: Vec::new(),
            subs: Vec::new(),
            regions: regions::Layers::default(),
            notes: Vec::new(),
            weights: Weights::default(),
            owner: None,
            part: Part::Projection,
            sub: None,
            k: 1.0,
            paper: 1.0,
            detail: Detail::Fine,
            pattern_styles: Default::default(),
            on_top: Vec::new(),
            apertures: Vec::new(),
            opening_nodes: BTreeMap::new(),
            window_bound: false,
            pictured: 0,
            grid: std::sync::OnceLock::new(),
            stages: Vec::new(),
            drawers: Vec::new(),
            stage: 0,
            drawer: None,
        }
    }

    /// A copy of a plan's draw before it is finished, to finish: its primitives and what each is of, its pens, and the model layer
    /// its regions are over.
    pub(crate) fn copy(&self) -> Drawing {
        use rayon::prelude::*;
        let mut d = Drawing::new(self.view);
        d.rounded_print_origin = self.rounded_print_origin;
        // Each primitive cloned on its own, on every core: a storey's plan holds seventy thousand.
        d.prims = self.prims.par_iter().with_min_len(4096).cloned().collect();
        d.owners = self.owners.clone();
        d.parts = self.parts.clone();
        d.pens = self.pens.clone();
        d.subs = self.subs.clone();
        d.notes = self.notes.clone();
        d.dimension_labels = self.dimension_labels.clone();
        (d.weights, d.part, d.k, d.paper, d.detail) = (self.weights, self.part, self.k, self.paper, self.detail);
        d.pattern_styles = self.pattern_styles.clone();
        d.on_top = self.on_top.clone();
        d.apertures = self.apertures.clone();
        d.opening_nodes = self.opening_nodes.clone();
        d.window_bound = self.window_bound;
        d.pictured = self.pictured;
        if self.regions.on() {
            d.regions = regions::Layers::new(self.regions.end(), None);
        }
        d
    }

    /// The primitives pushed since the last mark given the pass and element being drawn now.
    pub(crate) fn mark(&mut self) {
        let n = self.prims.len();
        self.stages.resize(n, self.stage);
        self.drawers.resize(n, self.drawer);
    }

    /// What is pushed next is of plan pass `stage`, of no one element until [`Drawing::drawing`] says.
    pub(crate) fn stage(&mut self, stage: u16) {
        self.mark();
        self.stage = stage;
        self.drawer = None;
    }

    /// What is pushed next is drawn for element `id`, whatever owns it.
    pub(crate) fn drawing(&mut self, id: Option<Id>) {
        if self.drawer != id {
            self.mark();
            self.drawer = id;
        }
    }
    /// Finish the model layer before view-specific regions and annotation are drawn.
    pub(crate) fn model_under_regions(&mut self, section: Option<Id>) {
        self.linked_under();
        self.regions = regions::Layers::new(self.prims.len(), section);
    }
    /// The picture the section drawn under the regions is over, which they keep the ink of: given by whoever has it, else drawn
    /// when a region first wants it.
    pub(crate) fn picture(&mut self, m: &Model, section: Id, image: &Image) {
        if regions::wanted(m, section) {
            self.regions.picture(image, self.view);
        }
    }

    /// What the primitives pushed next draw.
    pub fn own(&mut self, owner: Option<Id>) {
        self.owner = owner;
    }
    /// The part of their element the primitives pushed next draw.
    pub(crate) fn part(&mut self, part: Part) {
        self.part = part;
    }
    pub fn push(&mut self, p: Prim) {
        self.push_pen(p, None);
    }
    /// The subcategory the primitives pushed next are drawn in.
    pub(crate) fn sub(&mut self, sub: Option<&'static str>) {
        self.sub = sub;
    }
    /// The subcategory of each primitive, as long as `prims`.
    fn take_subs(&mut self) -> Vec<Option<&'static str>> {
        let mut subs = std::mem::take(&mut self.subs);
        subs.resize(self.prims.len(), None);
        subs
    }
    fn push_pen(&mut self, p: Prim, pen: Option<Pen>) {
        self.subs.resize(self.prims.len(), None);
        self.subs.push(self.sub);
        self.prims.push(p);
        self.owners.push(self.owner);
        self.parts.push(self.part);
        self.pens.push(pen);
    }
    /// A line through pixels `pts` in `pen`, `dash`ed if it says.
    pub fn stroke(&mut self, pts: Vec<(f32, f32)>, pen: Pen, color: Rgb, dash: Option<Vec<f32>>, closed: bool) {
        let width = self.width(pen);
        self.push_pen(Prim::Line { pts, width, color, dash, closed }, Some(pen));
    }
    /// Keep a full gap at each end of a regular dash pattern. Share the
    /// remaining ink equally between the terminal strokes. The inner run
    /// stays a single dashed path even on very long lines. Do this before
    /// clipping or masking the line so a crop never resets its phase.
    pub(crate) fn balanced_dashes(&mut self, pts: &[(f32, f32)], dash: Option<&[f32]>, width: f32, color: Rgb, pen: Option<Pen>) -> bool {
        let (&[a, b], Some(pattern @ &[on, off, ..])) = (pts, dash) else { return false };
        let period = pattern.iter().sum::<f32>();
        if !period.is_finite() || pattern.len() % 2 != 0 || !pattern.iter().all(|v| *v > 0.) {
            return false;
        }
        let (x, y) = (b.0 - a.0, b.1 - a.1);
        let length = x.hypot(y);
        if !length.is_finite() || length <= 0. {
            return false;
        }
        let at = |s: f32| (a.0 + x * (s / length), a.1 + y * (s / length));
        if pattern.len() > 2 {
            // A centre line starts and ends with a long dash. Leave
            // the dots, shorter dashes and spaces at their paper lengths.
            if pattern.iter().step_by(2).any(|&v| v > on) {
                return false;
            }
            let cycles = (length / period).round().min(((length + on * 0.5) / period).floor());
            if cycles < 1. {
                self.push_pen(Prim::Line { pts: vec![a, b], width, color, dash: None, closed: false }, pen);
                return true;
            }
            let end = (length - cycles * period + on) * 0.5;
            let (left, right) = (at(end), at(length - end));
            self.push_pen(Prim::Line { pts: vec![a, left], width, color, dash: None, closed: false }, pen);
            let last = at(length - end - pattern[pattern.len() - 1]);
            for part in crop::phased(vec![left, last], f64::from(on), (width, color), Some(pattern)) {
                self.push_pen(part, pen);
            }
            self.push_pen(Prim::Line { pts: vec![right, b], width, color, dash: None, closed: false }, pen);
            return true;
        }
        let count = (length / period + 1e-5).floor();
        let mut line = |p, q, dash| {
            self.push_pen(Prim::Line { pts: vec![p, q], width, color, dash, closed: false }, pen);
        };
        if count < 1. {
            line(a, b, None);
        } else {
            let mut end = (length - count * period + on) * 0.5;
            // Share up to half of a gap between the two outside dashes.
            // Beyond that, fit one extra cycle, keeping the interior phase
            // symmetric and at least half a dash visible at either tip.
            if end > on + 0.25 * off + 1e-5 * period {
                end -= period * 0.5;
            }
            let tip = end.max(on * 0.5);
            line(a, at(tip), None);
            if length > 2. * (end + off) {
                line(at(end + off), at(length - end - off), Some(vec![on, off]));
            }
            line(at(length - tip), b, None);
        }
        true
    }

    /// One shared path for detail lines and region boundaries, in paper units.
    fn styled(&mut self, m: &Model, st: &crate::lines::LineStyle, mut pts: Vec<(f32, f32)>, closed: bool) {
        let k = sheet::DENSITY as f32 * self.paper;
        let pattern = st.pattern.as_ref().and_then(|n| m.line_patterns.get(n));
        let k = pattern.map_or(k, |p| p.density(k, self.view.scale));
        let color = Rgb(st.color[0], st.color[1], st.color[2]);
        if let Some(p) = pattern.filter(|p| !p.is_dash()) {
            if closed && let Some(first) = pts.first().copied() {
                pts.push(first);
            }
            let part = std::mem::replace(&mut self.part, Part::LinePattern);
            for graphic in p.geometry(&pts, k, (self.weights.mm(st.pen, true) * sheet::DENSITY) as f32 * self.paper, color) {
                self.push_pen(graphic.prim, graphic.weighted.then_some(st.pen));
            }
            self.part = part;
        } else {
            let dash = pattern.and_then(|p| p.dash(k));
            let dotted = pattern.is_some_and(|p| matches!(p.segments.first(), Some(crate::lines::Segment::Dot)));
            if closed || dotted || !self.balanced_dashes(&pts, dash.as_deref(), self.width(st.pen), color, Some(st.pen)) {
                self.stroke(pts, st.pen, color, dash, closed);
            }
        }
    }

    /// A model line in line pattern `p`, in the pen its owner's category gives it.
    fn patterned(&mut self, pts: &[P2], p: &crate::lines::LinePattern, color: Rgb) {
        let pts: Vec<(f32, f32)> = pts.iter().map(|q| self.view.px(*q)).collect();
        let k = p.density(sheet::DENSITY as f32 * self.paper, self.view.scale);
        if p.is_dash() {
            let dash = p.dash(k);
            let width = self.width(BY_CATEGORY);
            if !self.balanced_dashes(&pts, dash.as_deref(), width, color, Some(BY_CATEGORY)) {
                self.stroke(pts, BY_CATEGORY, color, dash, false);
            }
            return;
        }
        let part = std::mem::replace(&mut self.part, Part::LinePattern);
        for graphic in p.geometry(&pts, k, self.width(BY_CATEGORY), color) {
            self.push_pen(graphic.prim, graphic.weighted.then_some(BY_CATEGORY));
        }
        self.part = part;
    }

    /// Each line's width as its pen draws it in this view, as annotation where `annotation` says its owner is, else as
    /// the model: the last step of drawing a view, once its overrides have set their pens.
    pub(crate) fn paper_density(&self) -> f32 {
        self.paper * sheet::DENSITY as f32
    }

    pub(crate) fn weigh(&mut self, annotation: impl Fn(Option<Id>) -> bool) {
        let (weights, k) = (self.weights, self.paper);
        for ((prim, owner), pen) in self.prims.iter_mut().zip(&self.owners).zip(&self.pens) {
            let Some(pen) = pen else { continue };
            let width = (weights.mm(*pen, annotation(*owner)) * sheet::DENSITY) as f32 * k;
            match prim {
                Prim::Line { width: w, .. } => *w = width,
                // Only dot fills carry a pen. Other fills and font outlines keep their geometry.
                Prim::Fill { rings, .. } => {
                    let bounds = rings.iter().flatten().fold(((f32::MAX, f32::MAX), (f32::MIN, f32::MIN)), |(lo, hi), &(x, y)| {
                        ((lo.0.min(x), lo.1.min(y)), (hi.0.max(x), hi.1.max(y)))
                    });
                    let ((l, t), (r, b)) = bounds;
                    let diameter = r - l;
                    if diameter > 0.0 && diameter.is_finite() {
                        let k = if width > 0.0 { width } else { 1.0 } / diameter;
                        let (cx, cy) = ((l + r) * 0.5, (t + b) * 0.5);
                        for (x, y) in rings.iter_mut().flatten() {
                            *x = cx + (*x - cx) * k;
                            *y = cy + (*y - cy) * k;
                        }
                    }
                }
                _ => {}
            }
        }
    }
    /// What a link builds, first, so what the project draws lies over it: each kept in the order it was drawn in.
    pub(crate) fn linked_under(&mut self) {
        let under = |o: &Option<Id>| o.is_some_and(crate::link::is_linked);
        if !self.owners.iter().any(under) {
            return;
        }
        self.reorder(|o, _| u8::from(!under(&o)));
    }

    fn reorder(&mut self, rank: impl FnMut(Option<Id>, u16) -> u8) {
        self.stack(0, &mut [], rank)
    }

    /// The cached model drawing is in construction order. Permute only the
    /// final display list. A placed viewport, its clip and title travel as
    /// a unit. Export still needs the source owner for each nested primitive.
    fn stack(&mut self, start: usize, traces: &mut [(usize, Id)], mut rank: impl FnMut(Option<Id>, u16) -> u8) {
        let n = self.prims.len();
        if start >= n {
            return;
        }
        self.mark();
        let mut counts = [0usize; 256];
        let mut sorted = true;
        let mut last = 0;
        let keys: Vec<u8> = (start..n)
            .map(|i| {
                let k = rank(self.owners[i], self.stages[i]);
                counts[k as usize] += 1;
                sorted &= last <= k;
                last = k;
                k
            })
            .collect();
        if sorted {
            return;
        }
        let mut pos = start;
        for count in &mut counts {
            let next = pos + *count;
            *count = pos;
            pos = next;
        }
        let mut target: Vec<_> = keys
            .into_iter()
            .map(|k| {
                let slot = &mut counts[k as usize];
                *slot += 1;
                *slot - 1
            })
            .collect();
        for (i, _) in traces {
            if *i >= start && *i < n {
                *i = target[*i - start];
            }
        }
        self.subs.resize(n, None);
        for i in start..n {
            while target[i - start] != i {
                let j = target[i - start];
                self.swap_ink(i, j);
                target.swap(i - start, j - start);
            }
        }
    }

    fn swap_ink(&mut self, i: usize, j: usize) {
        self.prims.swap(i, j);
        self.owners.swap(i, j);
        self.parts.swap(i, j);
        self.pens.swap(i, j);
        self.subs.swap(i, j);
        self.stages.swap(i, j);
        self.drawers.swap(i, j);
    }

    /// Opaque horizontal slabs at the same display level obscure lower
    /// ones. Keep each slab's fill and outline together, including after
    /// an incremental redraw. Sloping faces need a local depth test.
    fn stack_floor_covers(&mut self, heights: &std::collections::HashMap<Id, (u8, f64)>) {
        if heights.len() < 2 {
            return;
        }
        let slots: Vec<_> = self.owners.iter().enumerate().filter_map(|(i, owner)| Some((i, *heights.get(&(*owner)?)?))).collect();
        let mut order: Vec<_> = (0..slots.len()).collect();
        order.sort_by(|&a, &b| {
            let (_, (level_a, top_a)) = slots[a];
            let (_, (level_b, top_b)) = slots[b];
            level_a.cmp(&level_b).then_with(|| top_a.total_cmp(&top_b))
        });
        self.subs.resize(self.prims.len(), None);
        for i in 0..slots.len() {
            let mut j = i;
            while order[j] != i {
                let next = order[j];
                self.swap_ink(slots[j].0, slots[next].0);
                order[j] = j;
                j = next;
            }
            order[j] = j;
        }
    }

    pub(crate) fn stack_paper(&mut self, m: &Model, start: usize, traces: &mut [(usize, Id)]) {
        if m.project_layers.display_order.is_empty() {
            return;
        }
        let mut ranks = std::collections::HashMap::new();
        self.stack(start, traces, |owner, _| owner.map_or(0, |id| *ranks.entry(id).or_insert_with(|| m.draw_key(id).unwrap_or(0))));
    }

    /// Model visibility was resolved by the depth calculation. Preserve it as
    /// one layer. Only marks and geometry belonging to the document are 2D.
    pub(crate) fn stack_projection(&mut self, m: &Model, model_end: usize) {
        if m.project_layers.display_order.is_empty() || model_end == self.prims.len() {
            return;
        }
        let mut ranks = std::collections::HashMap::new();
        let model_key = crate::display_order::sort_key(7, 3);
        let mut at = 0;
        self.reorder(|owner, _| {
            at += 1;
            if at <= model_end {
                return model_key;
            }
            owner.map_or(u8::MAX, |id| *ranks.entry(id).or_insert_with(|| m.draw_key(id).unwrap_or(u8::MAX)))
        });
    }

    /// Every line and fill of the elements in `ids` lightened toward the paper as `fade` says: a plan's underlay.
    fn fade_owned(&mut self, ids: &std::collections::BTreeSet<Id>, fade: crate::graphics::Fade) {
        if ids.is_empty() {
            return;
        }
        for (prim, owner) in self.prims.iter_mut().zip(&self.owners) {
            if !owner.is_some_and(|o| ids.contains(&o)) {
                continue;
            }
            for p in prim.paint_mut() {
                match p {
                    Prim::Line { color, .. } | Prim::Fill { color, .. } => *color = fade.apply(*color),
                    Prim::Image { .. } | Prim::Text { .. } => {}
                }
            }
        }
    }

    /// The solid fills of a surface pushed since `from` (a floor's pattern or its background, filled), first, in the order they
    /// were drawn in: under all else pushed since, so a room's colour lies over them and under their lines.
    fn solid_fills_under(&mut self, from: usize, stage: u16) {
        fn put<T>(v: &mut Vec<T>, from: usize, order: &[usize]) {
            let mut tail: Vec<Option<T>> = v.drain(from.min(v.len())..).map(Some).collect();
            v.extend(order.iter().filter_map(|&i| tail.get_mut(i.checked_sub(from)?).and_then(Option::take)));
        }
        let solid = |i: &usize| {
            self.parts.get(*i).is_some_and(|p| p.is_pattern())
                && matches!(self.pens.get(*i), Some(None))
                && matches!(self.prims.get(*i), Some(Prim::Fill { .. }))
        };
        let mut order: Vec<usize> = (from..self.prims.len()).collect();
        if !order.iter().any(solid) {
            return;
        }
        order.sort_by_key(|i| !solid(i));
        let solids: Vec<usize> = order.iter().copied().filter(solid).collect();
        // Those put first are of a pass of their own, before the rest: so a plan drawn again puts them there.
        self.mark();
        for i in solids {
            if let Some(s) = self.stages.get_mut(i) {
                *s = stage;
            }
        }
        put(&mut self.prims, from, &order);
        put(&mut self.owners, from, &order);
        put(&mut self.parts, from, &order);
        put(&mut self.pens, from, &order);
        put(&mut self.stages, from, &order);
        put(&mut self.drawers, from, &order);
        // Their subcategories with them, or a floor's framing lines would take another primitive's.
        let mut subs = self.take_subs();
        put(&mut subs, from, &order);
        self.subs = subs;
    }
    /// Each line marked [`BY_CATEGORY`] in the pen its owner's object style gives, cut or in projection as its part is: before
    /// a view's overrides set theirs.
    pub(crate) fn by_category(&mut self, style: impl Fn(Option<Id>, Option<&'static str>) -> ObjectStyle) {
        let subs = &self.subs;
        // An element's primitives come one after another: its style is asked once for them.
        let mut last: Option<(StyleKey, ObjectStyle)> = None;
        for (i, ((pen, owner), part)) in self.pens.iter_mut().zip(&self.owners).zip(&self.parts).enumerate() {
            if *pen == Some(BY_CATEGORY) {
                let key = (*owner, subs.get(i).copied().flatten());
                let st = match last {
                    Some((k, st)) if k == key => st,
                    _ => {
                        let st = style(key.0, key.1);
                        last = Some((key, st));
                        st
                    }
                };
                *pen = Some(if *part == Part::Cut { st.cut } else { st.projection });
            }
        }
    }
    /// `rings` filled, each turned the same way round, so where they overlap or meet they fill as one.
    pub(crate) fn fill(&mut self, rings: &[Vec<P2>], color: Rgb) {
        self.fill_alpha(rings, color, 255);
    }

    fn fill_alpha(&mut self, rings: &[Vec<P2>], color: Rgb, alpha: u8) {
        if alpha == 0 {
            return;
        }
        if rings.is_empty() {
            return;
        }
        let rings = rings
            .iter()
            .map(|r| {
                let mut r: Vec<P2> = if geom::area(r) < 0.0 { r.iter().rev().copied().collect() } else { r.clone() };
                r.dedup();
                r.iter().map(|p| self.view.px(*p)).collect()
            })
            .collect();
        self.push(Prim::Fill { rings, color, alpha });
    }
    /// `pts` joined in `pen`, as wide as it is on the paper the view stands for.
    pub(crate) fn line(&mut self, pts: &[P2], pen: Pen, color: Rgb, closed: bool) {
        let pts = pts.iter().map(|p| self.view.px(*p)).collect();
        self.stroke(pts, pen, color, None, closed);
    }
    /// [`Drawing::line`], dashed.
    pub(crate) fn dashed(&mut self, pts: &[P2], pen: Pen, color: Rgb, closed: bool) {
        let pts = pts.iter().map(|p| self.view.px(*p)).collect();
        let dash = self.dash(&DASHED);
        self.stroke(pts, pen, color, dash, closed);
    }
    /// A model line's dashes, `pattern` its on and off lengths in pixels of a sheet's drawing, on the paper this view stands
    /// for: they zoom with it, as its pens do ([`on_paper`]).
    pub(crate) fn dash(&self, pattern: &[f32]) -> Option<Vec<f32>> {
        on_paper(pattern, self.paper)
    }
    /// An annotation line's dashes (a grid's, a level's, a section's mark), as big as its lettering ([`Drawing::k`]).
    fn note_dash(&self, pattern: &[f32]) -> Option<Vec<f32>> {
        on_paper(pattern, self.k)
    }
    /// How many times [`sheet::DENSITY`] pixels a mm of the paper this view stands for is: what its pens, dashes and
    /// drafting patterns are sized by.
    pub fn paper(&self) -> f32 {
        self.paper
    }
    /// How many pixels wide `pen` draws here as the model: 0 for a hairline, which every painter draws as thin as it
    /// can. [`Drawing::weigh`] sizes annotation's at the end.
    pub fn width(&self, pen: Pen) -> f32 {
        (self.weights.mm(pen, false) * sheet::DENSITY) as f32 * self.paper
    }
    /// `px` pixels of annotation, as big as the view's scale makes them.
    pub(crate) fn px(&self, px: f32) -> f32 {
        px * self.k
    }

    /// The primitives pushed since `from`, grown `k` times about pixel `about`: annotation is laid out one pixel to the
    /// pixel and made as big as its view's scale says.
    pub fn grow(&mut self, from: usize, about: (f32, f32)) {
        let k = self.k;
        let at = |p: &mut (f32, f32)| *p = (about.0 + (p.0 - about.0) * k, about.1 + (p.1 - about.1) * k);
        for prim in self.prims.iter_mut().skip(from).filter(|_| k != 1.0) {
            if let Prim::Text { frame, .. } = prim {
                at(&mut frame.at);
                frame.k *= k;
            }
            for p in prim.paint_mut() {
                match p {
                    Prim::Fill { rings, .. } => rings.iter_mut().flatten().for_each(at),
                    Prim::Line { pts, .. } => pts.iter_mut().for_each(at),
                    _ => {}
                }
            }
        }
    }

    /// `text` centred on `at` px, capitals `height` px tall.
    pub(crate) fn text(&mut self, text: &str, at: (f32, f32), height: f32, color: Rgb) {
        self.text_turned(text, at, height, 0.0, color);
    }

    /// What's drawn cropped to the box from pixel `lo` to `hi`, but for the primitives of the
    /// elements `keep` takes.
    pub(crate) fn crop(&mut self, lo: (f32, f32), hi: (f32, f32), keep: impl Fn(Option<Id>) -> bool) {
        let subs = self.take_subs();
        let (prims, owners, parts) = (std::mem::take(&mut self.prims), std::mem::take(&mut self.owners), std::mem::take(&mut self.parts));
        let pens = std::mem::take(&mut self.pens);
        for ((((prim, owner), part), pen), sub) in prims.into_iter().zip(owners).zip(parts).zip(pens).zip(subs) {
            for piece in if keep(owner) { vec![prim] } else { prim.cropped(lo, hi) } {
                self.prims.push(piece);
                self.owners.push(owner);
                self.parts.push(part);
                self.pens.push(pen);
                self.subs.push(sub);
            }
        }
    }

    /// `text` centred on `(x, y)` px, capitals `height` px tall, turned `angle` radians clockwise
    /// on screen (y runs down).
    pub(crate) fn text_turned(&mut self, text: &str, (x, y): (f32, f32), height: f32, angle: f32, color: Rgb) {
        // Only this lettering path substitutes '?' directly. Notes have their own font fallback.
        let mut shown: String = text.chars().take(40).collect();
        if shown.chars().count() < text.chars().count() {
            shown.push('…');
        }
        for ch in text.chars() {
            if self.notes.len() >= 32 {
                break;
            }
            if !font::has(ch) {
                let note =
                    format!("Drawing lettering has no glyph for «{ch}» (U+{:04X}) in «{shown}»; drawn as a question mark (?)", ch as u32);
                if !self.notes.contains(&note) {
                    self.notes.push(note);
                }
            }
        }
        let (s, c) = angle.sin_cos();
        let w = font::width(text, height);
        let part = std::mem::replace(&mut self.part, Part::Text);
        for pts in font::strokes(text, -w / 2.0, height / 2.0, height) {
            let pts = pts.into_iter().map(|(a, b)| (x + a * c - b * s, y + a * s + b * c)).collect();
            self.push(Prim::Line { pts, width: (height / 10.0).max(1.0), color, dash: None, closed: false });
        }
        self.part = part;
    }

    /// The element drawn nearest the pixel `at`, within `tol` px. Inside a fill beats lying on a
    /// line, so a grid line along a wall doesn't hide the wall; of equally near ones the last
    /// drawn, which shows on top, wins. Well inside a fill, away from its outline, what is drawn over
    /// it beats it from as near: a line across a floor, a wall's side. Lettering is picked by the box
    /// it takes, as a fill is.
    pub fn pick(&self, at: (f32, f32), tol: f32) -> Option<Id> {
        self.pick_all(at, tol).first().copied()
    }

    /// Every element drawn within `tol` px of `at`, in the order [`Drawing::pick`] prefers them:
    /// what Tab cycles through.
    pub fn pick_all(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_all_of(at, tol, false)
    }

    /// [`Drawing::pick_all`] with what links build too, by the ids the views give them: what a dimension may measure to, as
    /// Revit's measure into a link (`Reference::link`). Nothing else picks them.
    pub fn pick_all_measured(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        self.pick_all_of(at, tol, true)
    }

    fn pick_all_of(&self, at: (f32, f32), tol: f32, linked: bool) -> Vec<Id> {
        ids_of(self.pick_among(0..self.prims.len(), at, tol, linked, true))
    }

    /// [`Drawing::pick_all`] of a drawing that no longer changes (a window's, behind an `Arc`): through a grid of where its
    /// primitives are, made at the first pick, so a pick looks at those near `at` alone. A storey of the 100-storey tower draws
    /// 70,000 primitives, and the window picks under the pointer at every frame.
    pub fn pick_all_kept(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        ids_of(self.pick_kept(at, tol, false, true))
    }

    /// [`Drawing::pick_all_kept`] by edges and nodes alone, as Archicad picks with Quick Selection off: a fill by its outline, not
    /// inside it nor by its pattern, and lettering by its [`text_points`].
    pub fn pick_all_edges_kept(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        ids_of(self.pick_kept(at, tol, false, false))
    }

    /// [`Drawing::pick_all_measured`] as [`Drawing::pick_all_kept`] picks.
    pub fn pick_all_measured_kept(&self, at: (f32, f32), tol: f32) -> Vec<Id> {
        ids_of(self.pick_kept(at, tol, true, true))
    }

    /// [`Drawing::pick_all_kept`] with how near the cursor each element was drawn, in drawing pixels: what a caller orders
    /// candidates by when it must not depend on the order primitives happen to be drawn in.
    pub fn pick_all_ranked_kept(&self, at: (f32, f32), tol: f32) -> Vec<(Id, f64)> {
        self.pick_kept(at, tol, false, true)
    }

    fn pick_kept(&self, at: (f32, f32), tol: f32, linked: bool, surfaces: bool) -> Vec<(Id, f64)> {
        let grid = self.grid.get_or_init(|| pick::Grid::of(self));
        let picked = if grid.of_len(self.prims.len()) {
            self.pick_among(grid.near(at, tol), at, tol, linked, surfaces)
        } else {
            self.pick_among(0..self.prims.len(), at, tol, linked, surfaces)
        };
        // Its twin, which tests hold it to: every primitive looked at.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(
                picked,
                self.pick_among(0..self.prims.len(), at, tol, linked, surfaces),
                "a pick among the primitives near isn't a pick among all"
            );
        }
        picked
    }

    /// [`Drawing::pick_all_of`] among primitives `among`, in the order they are drawn, each element with its distance: by its
    /// surfaces too, or by its edges alone.
    fn pick_among(&self, among: impl IntoIterator<Item = usize>, at: (f32, f32), tol: f32, linked: bool, surfaces: bool) -> Vec<(Id, f64)> {
        let p = P2(f64::from(at.0), f64::from(at.1));
        let ring = |pts: &[(f32, f32)]| -> Vec<P2> { pts.iter().map(|&(x, y)| P2(f64::from(x), f64::from(y))).collect() };
        // A pick near the pointer; one of a pixel alone has no way to be off a fill's outline.
        let inner = f64::from(tol) + CLEAR;
        let edges = |pts: &[P2], closed: bool| {
            let open = pts.windows(2).filter_map(|w| match w {
                [a, b] => Some(geom::dist_to_segment(p, *a, *b)),
                _ => None,
            });
            let close = match (closed, pts.first(), pts.last()) {
                (true, Some(a), Some(b)) => Some(geom::dist_to_segment(p, *b, *a)),
                _ => None,
            };
            open.chain(close).fold(f64::INFINITY, f64::min)
        };
        // Each element's nearest primitive: its distance, and how late it's drawn.
        let mut near: std::collections::BTreeMap<Id, (f64, usize)> = std::collections::BTreeMap::new();
        // Those the pointer is well inside of, by the last drawn of their fills there.
        let mut inside: std::collections::BTreeMap<Id, usize> = std::collections::BTreeMap::new();
        // Lettering's box is looked at before its letters, which are drawn over it.
        let prims = among
            .into_iter()
            .filter_map(|i| Some((i, self.prims.get(i)?)))
            .flat_map(|(i, p)| matches!(p, Prim::Text { .. }).then_some((i, p)).into_iter().chain(p.paint().iter().map(move |p| (i, p))));
        for (order, prim) in prims {
            if !surfaces
                && self.parts.get(order).is_some_and(|part| part.is_pattern() || *part == Part::Text)
                && !matches!(prim, Prim::Text { .. })
            {
                continue;
            }
            let owner = self.owners.get(order).copied().flatten();
            // What a link builds is drawn and snapped to, never picked, but by a dimension; the fills that union it are no
            // element's.
            let Some(id) = owner.filter(|id| *id != crate::link::UNION && (linked || !crate::link::is_linked(*id))) else { continue };
            let d = match prim {
                Prim::Fill { rings, .. } => {
                    let rings: Vec<Vec<P2>> = rings.iter().map(|r| ring(r)).collect();
                    let off = rings.iter().map(|r| edges(r, true)).fold(f64::INFINITY, f64::min);
                    if surfaces && rings.iter().filter(|r| geom::contains(r, p)).count() % 2 == 1 {
                        if off > inner {
                            inside.insert(id, order);
                        }
                        -1.0
                    } else {
                        off
                    }
                }
                Prim::Line { pts, width, closed, .. } => (edges(&ring(pts), *closed) - f64::from(*width) / 2.0).max(0.0),
                Prim::Image { at, width, height, angle, .. } if !surfaces => {
                    edges(&ring(&Prim::image_corners(*at, *width, *height, *angle)), true)
                }
                Prim::Image { at, width, height, rgba, angle, source, .. } => {
                    let q = if angle.is_finite() && *angle != 0.0 {
                        let (sin, cos) = snap_sin_cos(angle.sin_cos());
                        let (mx, my) = (f64::from(at.0) + f64::from(*width) / 2.0, f64::from(at.1) + f64::from(*height) / 2.0);
                        let (dx, dy) = (p.0 - mx, p.1 - my);
                        P2(mx + dx * f64::from(cos) + dy * f64::from(sin), my - dx * f64::from(sin) + dy * f64::from(cos))
                    } else {
                        p
                    };
                    let canvas = source.as_ref().filter(|s| s.canvas.is_some()).map(|s| s.rect);
                    drawn_near(q, (*at, *width, *height), rgba, canvas, tol)
                }
                Prim::Text { .. } if !surfaces => {
                    text_points(prim).map_or(f64::INFINITY, |pts| ring(&pts).into_iter().map(|q| q.dist(p)).fold(f64::INFINITY, f64::min))
                }
                Prim::Text { frame, layout, .. } => {
                    let ([l, t, r, b], (x, y)) = (layout.frame(0.0), frame.mm(at));
                    let (dx, dy) = ((l - x).max(x - r), (t - y).max(y - b));
                    if dx <= 0.0 && dy <= 0.0 { -1.0 } else { dx.max(0.0).hypot(dy.max(0.0)) * f64::from(frame.k) }
                }
            };
            if d <= f64::from(tol) && near.get(&id).is_none_or(|&(b, _)| d <= b) {
                near.insert(id, (d, order));
            }
        }
        // Use the final stack, so hidden symbols have no hit target and
        // drafting fills brought to the front still take precedence.
        let at_mm = self.view.mm(at);
        for (insert, host, polygon) in self.apertures.iter().filter(|_| surfaces) {
            if !geom::contains(polygon, at_mm) {
                continue;
            }
            for &id in host.iter().chain(std::iter::once(insert)) {
                if (linked || !crate::link::is_linked(id))
                    && let Some(order) = self.owners.iter().rposition(|&o| o == Some(id))
                {
                    near.insert(id, (-1., order));
                }
            }
        }
        // Over a fill the pointer is well inside of, what is drawn after it and is near enough goes first, as if on it.
        let under = near.iter().filter(|(_, (d, _))| *d < 0.0).max_by_key(|(_, (_, order))| *order).map(|(id, (_, order))| (*id, *order));
        if let Some((_, floor)) = under.filter(|(id, order)| inside.get(id) == Some(order)) {
            for (d, order) in near.values_mut() {
                if *d >= 0.0 && *order > floor {
                    *d = -2.0 + (*d / f64::from(tol).max(1.0)).min(1.0) * 0.5;
                }
            }
        }
        let mut found: Vec<(Id, (f64, usize))> = near.into_iter().collect();
        let top = |id: &Id| !self.on_top.contains(id);
        found.sort_by(|a, b| top(&a.0).cmp(&top(&b.0)).then(a.1.0.total_cmp(&b.1.0)).then(b.1.1.cmp(&a.1.1)));
        found.into_iter().map(|(id, (d, _))| (id, d)).collect()
    }

    /// The lettering of `id`, by the points a front end takes it by ([`text_points`]), px.
    pub fn text_points_of(&self, id: Id) -> Vec<[(f32, f32); 9]> {
        self.prims.iter().zip(&self.owners).filter(|(_, owner)| **owner == Some(id)).filter_map(|(p, _)| text_points(p)).collect()
    }

    /// The elements drawn wholly inside the box between pixels `a` and `b`: Revit's window
    /// selection. With `crossing`, the ones it touches too.
    pub fn in_box(&self, a: (f32, f32), b: (f32, f32), crossing: bool) -> Vec<Id> {
        let (lo, hi) = ((a.0.min(b.0), a.1.min(b.1)), (a.0.max(b.0), a.1.max(b.1)));
        let inside = |q: &(f32, f32)| (lo.0..=hi.0).contains(&q.0) && (lo.1..=hi.1).contains(&q.1);
        // Each element: whether all of it is inside, and whether any of it is.
        let mut seen: std::collections::BTreeMap<Id, (bool, bool)> = std::collections::BTreeMap::new();
        for (i, prim) in self.paint_prims() {
            let owner = self.owners.get(i).copied().flatten();
            let Some(id) = owner.filter(|id| !crate::link::is_linked(*id)) else { continue };
            let corners;
            let (rings, closed): (Vec<&[(f32, f32)]>, bool) = match prim {
                Prim::Fill { rings, .. } => (rings.iter().map(Vec::as_slice).collect(), true),
                Prim::Image { at, width, height, angle, .. } => {
                    corners = Prim::image_corners(*at, *width, *height, *angle);
                    (vec![corners.as_slice()], true)
                }
                Prim::Line { pts, closed, .. } => (vec![pts.as_slice()], *closed),
                Prim::Text { .. } => continue,
            };
            let all = rings.iter().all(|r| r.iter().all(inside));
            let any = rings.iter().any(|r| {
                let last = closed.then(|| (r.last(), r.first()));
                r.windows(2)
                    .filter_map(|w| Some((w.first()?, w.get(1)?)))
                    .chain(last.into_iter().filter_map(|(p, q)| Some((p?, q?))))
                    .any(|(p, q)| clips(*p, *q, lo, hi))
                    || r.iter().any(inside)
            });
            let e = seen.entry(id).or_insert((true, false));
            *e = (e.0 && all, e.1 || any);
        }
        seen.into_iter().filter(|(_, (all, any))| if crossing { *any } else { *all }).map(|(id, _)| id).collect()
    }
}

/// How much farther than a pick's reach the pointer is from a fill's outline to be well inside it, px.
const CLEAR: f64 = 4.0;

/// The points a front end takes lettering by, px: the corners of the box it takes, the middles of its sides, and its centre.
pub fn text_points(prim: &Prim) -> Option<[(f32, f32); 9]> {
    let Prim::Text { frame, layout, .. } = prim else { return None };
    let [l, t, r, b] = layout.frame(0.0);
    let (x, y) = ((l + r) / 2.0, (t + b) / 2.0);
    Some([(l, t), (x, t), (r, t), (r, y), (r, b), (x, b), (l, b), (l, y), (x, y)].map(|p| frame.px(p)))
}

/// How far pixel point `p` is from the nearest pixel a picture (its corner, width and height) draws, of those within `tol`: -1
/// on one, and none where all within it are clear. A picture picks where it isn't clear: a scan's where its points are.
fn drawn_near(p: P2, (at, width, height): ((f32, f32), u32, u32), rgba: &[u8], canvas: Option<[f32; 4]>, tol: f32) -> f64 {
    let (x, y) = (p.0 - f64::from(at.0), p.1 - f64::from(at.1));
    let r = f64::from(tol).ceil() + 1.0;
    let span = |v: f64, n: u32| ((v - r).floor().max(0.0) as u32, (v + r).ceil().clamp(0.0, f64::from(n)) as u32);
    let ((x0, x1), (y0, y1)) = (span(x, width), span(y, height));
    let mut best = f64::INFINITY;
    for py in y0..y1 {
        for px in x0..x1 {
            let alpha = (py as usize * width as usize + px as usize) * 4 + 3;
            // A shared RGB level covers the signed source rectangle. Match the
            // exported raster's transparent margin at fractional pixel edges.
            if let Some([left, top, w, h]) = canvas {
                if !(0.0..1.0).contains(&((px as f32 + 0.5 - left) / w)) || !(0.0..1.0).contains(&((py as f32 + 0.5 - top) / h)) {
                    continue;
                }
            } else if rgba.get(alpha).is_none_or(|a| *a == 0) {
                continue;
            }
            let (dx, dy) = ((x - f64::from(px) - 0.5).abs() - 0.5, (y - f64::from(py) - 0.5).abs() - 0.5);
            if dx <= 0.0 && dy <= 0.0 {
                return -1.0;
            }
            best = best.min(dx.max(0.0).hypot(dy.max(0.0)));
        }
    }
    best
}

/// The outlines of the walls and columns a plan cutting at height `z` cuts, but for those `look` hides.
fn cut_outlines(m: &Model, elements: &[(Id, &Element)], z: f64, look: &Look, index: Option<&walls::Index>) -> Vec<(Id, Vec<P2>)> {
    use rayon::prelude::*;
    // Each joined on its own, on every core, in the order of the elements: a tower's storey joins thousands of walls.
    elements
        .par_iter()
        .filter(|(id, _)| look.shows(*id))
        .flat_map_iter(|&(id, e)| match e {
            // A curtain wall is drawn part by part: nothing fills it as a whole.
            Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => Vec::new(),
            // Its outline at the cut plane: its ends as what it joins there has them, a slanted one where it has leant to, an
            // edited profile's only where that reaches the plane.
            Element::Wall(w) if m.spans(w, z) => walls::plan_cut(m, id, index, z).into_iter().map(|o| (id, o)).collect(),
            _ if m.column_type(e).is_some_and(|t| !t.steps.is_empty()) => {
                let (lo, hi) = m.column_span(e);
                if lo <= z && z < hi && !walls::column_after_contacts(m, id, e, index).is_some_and(|p| p.is_empty()) {
                    vec![(id, m.column_outline_at(e, z))]
                } else {
                    Vec::new()
                }
            }
            _ => stands(m, id, e, index)
                .filter(|(_, bottom, top)| *bottom <= z && z < *top)
                .map(|(outline, ..)| (id, outline))
                .into_iter()
                .collect(),
        })
        .collect()
}

/// Where a framing system starts: the corner its grips gave it, else its outline's first point, else its plan point. Drawn as
/// the small faint cross that marks its own origin, as the project's origins are marked.
fn system_origin(sys: &crate::model::FramingSystem) -> Option<P2> {
    sys.envelope
        .map(|[lo, _]| P2(lo[0], lo[1]))
        .or_else(|| sys.outline.as_ref().and_then(|o| o.first().copied()))
        .or_else(|| sys.at.map(|[x, y]| P2(x, y)))
}

/// A framing system's plan contour and whether it closes: its `envelope`, its `outline`, its host's outline, its path or the
/// box round its members. A system with none of these has no contour yet and is not drawn.
fn system_outline(m: &Model, sys: &crate::model::FramingSystem, index: Option<&walls::Index>) -> (Vec<P2>, bool) {
    if let Some([lo, hi]) = sys.envelope {
        let (x0, y0) = (lo[0], lo[1]);
        let (x1, y1) = (hi[0], hi[1]);
        return (vec![P2(x0, y0), P2(x1, y0), P2(x1, y1), P2(x0, y1)], true);
    }
    if let Some(outline) = &sys.outline
        && outline.len() >= 3
    {
        return (outline.clone(), true);
    }
    if let Some(host) = sys.host.and_then(|g| m.elements.id(g)) {
        match m.elements.get(host) {
            Some(Element::Wall(_)) => return (walls::outline_in(m, host, index), true),
            Some(Element::Floor(f)) => return (f.boundary.clone(), true),
            Some(Element::Roof(r)) => return (m.roof_outline(r), true),
            Some(Element::Ceiling(c)) => return (c.boundary.clone(), true),
            _ => {}
        }
    }
    if let Some([a, b]) = sys.path {
        return (vec![a, b], false);
    }
    let mut pts = Vec::new();
    for g in &sys.members {
        if let Some(Element::FramingMember(mb)) = m.elements.get(*g) {
            pts.extend(mb.corners().iter().map(|p| P2(p[0], p[1])));
        }
    }
    if pts.len() >= 3 {
        let hull = geom::hull(pts);
        if hull.len() >= 3 {
            return (hull, true);
        }
    }
    // A system with no contour yet — none drawn, no host, no members — has no dashed box to show: its contour is still to be
    // drawn, as when it is made. Its Properties and the Project Browser still select it.
    (Vec::new(), false)
}

/// What a column (a structural one, a footing) or a run (a beam, a strip footing) `id` of `e` takes in plan, and the
/// heights it reaches: its outline, its bottom and its top. A run's outline is its joined one, through `index`, as a
/// wall's is in a plan.
pub fn stands(m: &Model, id: Id, e: &Element, index: Option<&walls::Index>) -> Option<(Vec<P2>, f64, f64)> {
    if e.column().is_some() {
        if walls::column_after_contacts(m, id, e, index).is_some_and(|p| p.is_empty()) {
            return None;
        }
        let (bottom, top) = m.column_span(e);
        return Some((m.column_outline(e), bottom, top));
    }
    let g = m.run_geom(e)?;
    let (bottom, top) = g.z_span();
    Some((crate::runs::outline_in(m, id, index), bottom, top))
}

/// The walls and columns a plan sees below its cut plane, down to its view depth: their outlines,
/// and their tops; but for those `look` hides.
fn seen_below(m: &Model, elements: &[(Id, &Element)], r: &PlanRange, look: &Look, index: Option<&walls::Index>) -> Vec<(Id, Vec<P2>, f64)> {
    use rayon::prelude::*;
    // Each joined on its own, on every core, in the order of the elements.
    elements
        .par_iter()
        .filter(|(id, _)| look.shows(*id))
        .filter_map(|&(id, e)| {
            let r = r.for_projection(m, id);
            // A footing or a run hangs under the level it is drawn on, its top flush with the view's bottom: that is seen.
            let flush = if matches!(e, Element::Footing(_) | crate::model::run_arm!(_)) { TOL } else { 0.0 };
            let (outline, top) = match e {
                Element::Wall(w) if crate::curtain::pattern(m, w).is_some() => return None,
                Element::Wall(w) => {
                    let top = m.top_z(w);
                    // Joining a wall scans its neighbours. Reject other storeys before
                    // building their outlines; a plan only needs walls in its depth range.
                    if !(r.depth < top && top <= r.cut) {
                        return None;
                    }
                    (walls::outline_in(m, id, index), top)
                }
                _ if e.run().is_some() => {
                    let top = m.run_geom(e)?.z_span().1;
                    // Joining a run scans its neighbours too: reject what the plan doesn't see first.
                    if !(r.depth - flush < top && top <= r.cut) {
                        return None;
                    }
                    let (outline, _, top) = stands(m, id, e, index)?;
                    (outline, top)
                }
                _ => {
                    let (outline, _, top) = stands(m, id, e, index)?;
                    (outline, top)
                }
            };
            (r.depth - flush < top && top <= r.cut).then_some((id, outline, top))
        })
        .flat_map_iter(|(id, outline, top)| {
            let parts = match m.wall(id).and_then(|w| m.types.wall.get(&w.type_name)?.wall_section.as_ref()) {
                Some(section) => section.projected(m, id, index, vec![outline]),
                None => vec![outline],
            };
            parts.into_iter().map(move |part| (id, part, top))
        })
        .collect()
}

/// Joined wall tops hide their mitres just as walls cut in plan do. Keep the
/// edge at a step, a layer separation, or a change of finish or drawing pen.
fn wall_top_edges(
    m: &Model,
    layers: Option<&crate::project_layers::Combination>,
    look: &Look,
    seen: &[(Id, Vec<P2>, f64)],
    reach: f64,
    drawn: &dyn Fn(Id) -> bool,
) -> std::collections::HashMap<Id, Vec<Vec<P2>>> {
    let mut groups = std::collections::BTreeMap::new();
    for (id, outline, top) in seen {
        let Some(Element::Wall(w)) = m.elements.get(*id) else { continue };
        let Some(pen) = m.projection_pen(*id) else { continue };
        let group = layers.map_or(1, |c| c.intersection_group(m.project_layer(*id)));
        if !w.join || group == 0 || look.no_fill(*id, false) {
            continue;
        }
        let key = (
            group,
            m.display_level(*id),
            &w.type_name,
            (top * 1000.).round() as i64,
            pen,
            w.params.get(crate::paint::KEY).map(|v| v.to_string()),
        );
        groups.entry(key).or_insert_with(Vec::new).push((*id, outline.clone()));
    }
    groups.values().filter(|g| g.len() > 1).flat_map(|g| cut_edges(g, reach, drawn)).collect()
}

/// What a floor plan's passes look at, in order of id: every element but those of the kinds below that can't show in it,
/// by what each pass asks of them (a superset of what the passes draw, which is all their filters need): walls, columns
/// and runs that don't reach from its view depth up to its cut plane (runs: its top), doors and windows in walls it doesn't
/// cut, components it doesn't see, rooms, room separators and bars of other levels, ceilings, and other views' annotation.
/// A ceiling plan (`up`) looks at every element.
fn plan_elements<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    up: bool,
    components: &mut crate::component_geometry::Components<'a>,
    near: Option<[f64; 4]>,
) -> Vec<(Id, &'a Element)> {
    if up {
        return near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near);
    }
    let found = plan_candidates(m, key, level, r, components, near);
    let candidates = near_only(m, found.iter().filter_map(|id| Some((*id, m.elements.get(*id)?))).collect(), near);
    let shown: Vec<(Id, &Element)> = plan_filter(m, key, level, r, components, candidates.into_iter());
    // Its twin, which tests hold it to: every element of the model, each asked the same.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        let all = near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near);
        let every = plan_filter(m, key, level, r, components, all.into_iter());
        assert!(
            every.iter().map(|(id, _)| id).eq(shown.iter().map(|(id, _)| id)),
            "a plan's elements found from the lookup aren't every element that shows in it"
        );
    }
    shown
}

/// The elements that may show in plan `key` of `level`, range `r`, by id: every one that does, and others. From the
/// lookup: the walls whose heights reach the range, the doors and windows in them, the components and runs whose own
/// heights reach it once their group's geometry is added, the annotation in the plan (and in its parent's), the level's
/// rooms, the columns whose heights reach it, and the rest of the kinds a plan finds among all of them.
fn plan_candidates<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    components: &mut crate::component_geometry::Components<'a>,
    near: Option<[f64; 4]>,
) -> std::collections::BTreeSet<Id> {
    let lookup = m.lookup();
    // Every height a plan asks of an element, a hair over and under.
    let lo = r.depth.min(r.cut).min(r.top) - TOL - 1.0;
    let hi = r.cut.max(r.top).max(r.depth) + 1.0;
    let mut out: std::collections::BTreeSet<Id> = lookup.other().collect();
    // Near a view, the walls of the tiles there: a wall's tiles are its location line's, which its box ([`plan_box`]) grows
    // by its thickness.
    let walls = match near {
        Some(b) => {
            let thickest = m.types.wall.values().map(|t| t.thickness.abs()).filter(|t| t.is_finite()).fold(0.0, f64::max);
            // A band either way, as `walls_between` takes.
            let band = crate::derived::BAND;
            lookup.walls_near_at(&[(b, lo - band, hi + band)], thickest + 1.0)
        }
        None => lookup.walls_between(lo, hi),
    };
    for wall in walls {
        out.insert(wall);
        let g = m.guid(wall);
        out.extend(lookup.referrers(&g).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(_) | Element::Window(_)))));
    }
    for (group, one) in lookup.groups() {
        let found = match (group, m.elements.get(one)) {
            (crate::derived::Group::Component { .. }, Some(Element::Component(c))) => {
                let (under, over) = components.local_heights(c);
                if under > over {
                    // No geometry: none of them shows.
                    continue;
                }
                lookup.group_between(group, lo - over - 1.0, hi - under + 1.0)
            }
            // Those of the storey: below, with the rest of what the lookup finds.
            (crate::derived::Group::Column { .. }, _) => continue,
            (crate::derived::Group::Run { .. }, Some(e)) => match m.run_type(e) {
                Some(t) => {
                    let grow = 2.0 * t.width.abs().max(t.depth.abs()) + 1.0;
                    lookup.group_between(group, lo - grow, hi + grow)
                }
                None => lookup.group_between(group, f64::NAN, f64::NAN),
            },
            _ => lookup.group_between(group, f64::NAN, f64::NAN),
        };
        out.extend(found);
    }
    // A symbol explicitly shown on a different story need not intersect
    // this plan's height interval, so it may be absent from the spatial lookup.
    for (guid, s) in &m.project_layers.symbols {
        // An absolute projection can reach beyond the ordinary spatial
        // query. Include just these elements, not the intervening storeys.
        if s.absolute_limit
            && r.absolute_limit.is_some_and(|z| z < r.depth)
            && let Some(id) = m.elements.id(*guid)
        {
            out.insert(id);
            if matches!(m.elements.get(id), Some(Element::Wall(_))) {
                out.extend(lookup.referrers(guid).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(_) | Element::Window(_)))));
            }
        }
        if s.stories != crate::project_layers::Stories::Relevant
            && let Some(id) = m.elements.id(*guid)
            && let Some(Element::Component(c)) = m.elements.get(id)
            && s.stories.visible(m, c.level, level, false)
        {
            out.insert(id);
        }
    }
    out.extend(lookup.referrers(&key));
    if let Some(Element::PlanView(crate::model::PlanView { parent: Some(p), .. })) = m.elements.get(key) {
        out.extend(lookup.referrers(p));
    }
    out.extend(lookup.referrers(&level));
    out.extend(tags_of_level(m, &lookup, level));
    out.extend(lookup.columns_between(lo, hi));
    out.extend(lookup.rare("framingsystem"));
    out
}

/// Of `candidates`, those that may show in plan `key` of `level`, range `r`.
fn plan_filter<'a>(
    m: &'a Model,
    key: Guid,
    level: Guid,
    r: &PlanRange,
    components: &mut crate::component_geometry::Components<'a>,
    candidates: impl Iterator<Item = (Id, &'a Element)>,
) -> Vec<(Id, &'a Element)> {
    // What reaches from the view depth (and a hair under it: a footing's or a run's top flush with it) to the range's top.
    let reaches = |id, bottom: f64, top: f64| {
        let local = r.for_projection(m, id);
        bottom <= local.top && top > local.depth - TOL && (local.depth <= local.cut || bottom > local.cut)
    };
    candidates
        .filter(|(id, e)| match e {
            Element::Wall(w) => m.base_z(w) <= r.cut && reaches(*id, m.base_z(w), m.top_z(w)),
            Element::Door(o) | Element::Window(o) => m.wall(o.host).is_some_and(|w| {
                let local = m.elements.id(o.host).map_or(*r, |host| r.for_projection(m, host));
                local.depth <= local.cut && opening_shows(m, e, w, &local)
            }),
            Element::Component(c) => {
                let (bottom, top) = components.heights_of(c);
                // Its plan symbols are annotation of its level, whatever height its forms reach.
                let relevant = bottom < r.cut && top > r.depth
                    || over_cut(m, e, r, bottom)
                    || c.level == level && m.objects.get(&c.object).is_some_and(|f| !f.symbols.is_empty());
                m.plan_symbol(*id).map_or(relevant, |s| s.stories.visible(m, c.level, level, relevant))
            }
            Element::Room(x) => x.level == level,
            Element::RoomSeparator(x) => x.level == level,
            Element::PropertyLine(pl) => pl.level == level,
            Element::Rebar(_) => m.level_of(e) == Some(level),
            Element::Ceiling(_) => false,
            // A 3D view's own dimension shows in no plan.
            Element::Dimension3D(_) => false,
            Element::Text(_)
            | Element::Annotation(_)
            | Element::Table(_)
            | Element::DetailLine(_)
            | Element::FilledRegion(_)
            | Element::Dimension(_)
            | Element::Tag(_)
            | Element::Spot(_)
            | Element::NorthArrow(_)
            | Element::DetailGroup(_)
            | Element::RepeatingDetail(_) => m.annotation_in(e, key, false),
            // A model group draws nothing of its own: its members are drawn as themselves.
            Element::ModelGroup(_) => false,
            Element::FramingMember(mb) => reaches(*id, mb.start[2].min(mb.end[2]), mb.start[2].max(mb.end[2])),
            _ if e.column().is_some() => stands(m, *id, e, None).is_none_or(|(_, bottom, top)| reaches(*id, bottom, top)),
            _ if e.run().is_some() => m.run_geom(e).is_none_or(|g| {
                let (bottom, top) = g.z_span();
                reaches(*id, bottom, top)
            }),
            _ => true,
        })
        .collect()
}

/// Whether plan range `r` shows an opening of wall `w`: its plane cuts the wall, or, of a wall under the plane that the plan
/// shows, the opening itself, which may stand past the wall's top. A wall over the plane isn't in the plan, nor are its
/// openings, however far down they reach.
fn opening_shows(m: &Model, e: &Element, w: &Wall, r: &PlanRange) -> bool {
    m.spans(w, r.cut) || (m.base_z(w) <= r.cut && m.top_z(w) > r.depth - TOL && m.opening_hole(e, r.cut).is_some())
}

/// The cut outlines `look` fills in the same colour, together, so no seam shows where two fills
/// meet: each colour, and the outlines it fills.
fn cut_unions(look: &Look, outlines: impl Iterator<Item = (Id, Vec<P2>)>) -> Vec<(Rgb, Vec<Vec<P2>>)> {
    let mut unions: Vec<(Rgb, Vec<Vec<P2>>)> = Vec::new();
    for (id, o) in outlines {
        let color = look.cut_fill(id, POCHE);
        match unions.iter_mut().find(|(c, _)| *c == color) {
            Some((_, rings)) => rings.push(o),
            None => unions.push((color, vec![o])),
        }
    }
    unions
}

/// A curtain wall a plan draws, with its layout.
type CurtainInPlan<'a> = (Id, &'a crate::model::Wall, crate::curtain::Layout);

/// The curtain walls among `elements` (those that may show in the plan) and `shown` the view's range reaches.
fn curtains_in_plan<'a>(
    m: &'a Model,
    elements: &[(Id, &'a Element)],
    range: &PlanRange,
    shown: impl Fn(Id) -> bool,
) -> Vec<CurtainInPlan<'a>> {
    let reached = |id, w: &crate::model::Wall| range.for_projection(m, id).depth < m.own_top(w) && m.own_base(w) <= range.cut;
    elements
        .iter()
        .filter_map(|&(id, e)| match e {
            Element::Wall(w) if shown(id) && crate::curtain::pattern(m, w).is_some() && reached(id, w) => {
                Some((id, w, crate::curtain::layout(m, w)))
            }
            _ => None,
        })
        .collect()
}

/// A curtain wall in a plan, in two passes, as the rest of a plan is. With `seen`, what stands under the cut plane as seen from
/// above, each place once however many parts stand there: every wall's goes before any wall's cut, so what the plan cuts hides it,
/// whichever wall holds either (a corner mullion stands on one of its two walls, over the mitre of both). Without, the mullions the
/// cut plane passes through filled and inked, and the panels it passes through thin (at coarse detail, a line down their middle).
fn curtain_plan(d: &mut Drawing, m: &Model, look: &Look, wall: &CurtainInPlan, range: &PlanRange, seen: bool) {
    use crate::curtain::{self, PartKind};
    use crate::model_options::PartDetail;
    let (id, l) = (wall.0, &wall.2);
    let members = m.model_options.plan_parts(look.model_options_id).curtain;
    let visible = |kind| members.detail(kind) != PartDetail::Hidden && look.shows_curtain_part(kind);
    // Its parts stand on its grid's surface: a curved wall's chords, a slanted wall's slope.
    let f = &l.surface;
    // A part's corners in the model, `[along, across, up]` from its centre in its own axes.
    let corners = |p: &curtain::Part, size: [f64; 3]| -> [[f64; 3]; 8] {
        let [along, up, across] = p.centre;
        let [da, dz, dc] = size.map(|x| x / 2.0);
        let (ax, o) = (f.axes(along, p.turn), f.at(along, up, across));
        let at = |x: f64, y: f64, z: f64| std::array::from_fn(|k| o[k] + ax[0][k] * x + ax[1][k] * y + ax[2][k] * z);
        [
            at(-da, -dc, -dz),
            at(da, -dc, -dz),
            at(da, dc, -dz),
            at(-da, dc, -dz),
            at(-da, -dc, dz),
            at(da, -dc, dz),
            at(da, dc, dz),
            at(-da, dc, dz),
        ]
    };
    // How high a part reaches in the model, from its lowest corner to its highest.
    let span = |p: &curtain::Part, size: [f64; 3]| {
        corners(p, size).iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), c| (lo.min(c[2]), hi.max(c[2])))
    };
    let ring = |p: &curtain::Part, s: &curtain::Shape| -> Vec<P2> {
        if members.detail(s.kind) == PartDetail::Full && s.plan.is_some() {
            return p.corners(s).iter().map(|q| f.at(q[0], 0.0, q[1])).map(|c| P2(c[0], c[1])).collect();
        }
        if members.detail(s.kind) == PartDetail::Full && s.face.is_some() {
            // A shaped wall's cut part: where the cut plane passes through its own faces, or seen below it, its middle.
            let [along, up, across] = p.centre;
            let (ax, o) = (f.axes(along, p.turn), f.at(along, up, across));
            let world = |c: [f64; 3]| std::array::from_fn(|k| o[k] + ax[0][k] * c[0] + ax[1][k] * c[1] + ax[2][k] * c[2]);
            let tris: Vec<[[f64; 3]; 3]> = s.tris().into_iter().map(|t| t.map(world)).collect();
            let (lo, hi) = tris.iter().flatten().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q[2]), hi.max(q[2])));
            let z = if lo <= range.cut && range.cut < hi { range.cut } else { (lo + hi) / 2.0 };
            return view3d::level_slice(&tris, z).into_iter().max_by_key(Vec::len).unwrap_or_default();
        }
        let c = corners(p, s.size);
        if f.leans() {
            // Tilted: where the cut plane passes through it, or seen below the plane, its middle.
            let (lo, hi) = span(p, s.size);
            let z = if lo <= range.cut && range.cut < hi { range.cut } else { (lo + hi) / 2.0 };
            let faces: [[usize; 4]; 6] = [[0, 1, 2, 3], [4, 7, 6, 5], [0, 4, 5, 1], [1, 5, 6, 2], [2, 6, 7, 3], [3, 7, 4, 0]];
            let tris: Vec<[[f64; 3]; 3]> = faces.iter().flat_map(|q| [[c[q[0]], c[q[1]], c[q[2]]], [c[q[0]], c[q[2]], c[q[3]]]]).collect();
            return view3d::level_slice(&tris, z).into_iter().max_by_key(Vec::len).unwrap_or_default();
        }
        c[..4].iter().map(|q| P2(q[0], q[1])).collect()
    };
    let coarse = d.detail == Detail::Coarse;
    let style = |kind: PartKind| m.object_style(crate::graphics::part_row(kind));
    // A line in the part's row's pen, colour and dash, where the view's row gives them.
    let ink = |d: &mut Drawing, pts: &[P2], kind: PartKind, cut: bool, closed: bool| {
        // A cut part the plane misses, though its box reaches it, has nothing to draw.
        if pts.len() < 2 {
            return;
        }
        let row = look.part(kind);
        let (own, pen) = if cut { (&row.cut, style(kind).cut) } else { (&row.projection, style(kind).projection) };
        let color = own.color.map_or(INK, |[r, g, b]| Rgb(r, g, b));
        d.line(pts, own.weight.unwrap_or(pen), if row.halftone { look.fade().apply(color) } else { color }, closed);
        let paper = d.paper();
        if let (Some(k), Some(Prim::Line { dash, .. })) = (own.dash, d.prims.last_mut()) {
            *dash = k.pattern(paper);
        }
    };
    let frame_axes = |piece: curtain::Piece, p: &curtain::Part| {
        let [along, _, _] = piece.centre;
        let normal = f.axes(along, p.turn)[1];
        let across = P2(normal[0], normal[1]).unit() * (piece.size[2] * 0.5);
        l.frame_axes(piece).into_iter().filter_map(move |[a, b]| {
            let (start, end) = (P2(a[0], a[1]), P2(b[0], b[1]));
            if (seen && start.dist(end) > 1e-6) || (b[2] - a[2]).abs() < 1e-6 {
                return Some([start, end]);
            }
            // A post seen end-on reads as a single stroke across its
            // depth. On a leaning wall centre it at the actual cut.
            let t = if seen { 0. } else { (range.cut - a[2]) / (b[2] - a[2]) };
            if !(0.0..=1.0).contains(&t) {
                return None;
            }
            let at = start + (end - start) * t;
            Some([at - across, at + across])
        })
    };
    d.owner = Some(id);
    if seen {
        let mut places = std::collections::HashSet::new();
        let mut first =
            |kind, r: &[P2]| places.insert((kind, r.iter().map(|q| ((q.0 * 10.) as i64, (q.1 * 10.) as i64)).collect::<Vec<_>>()));
        d.part(Part::Projection);
        for piece in l.pieces() {
            let Some(p) = l.parts.get(piece.first) else { continue };
            let Some(s) = l.shapes.get(p.shape as usize).filter(|s| visible(s.kind)) else { continue };
            let whole_part = curtain::Part { centre: piece.centre, ..*p };
            if span(&whole_part, piece.size).1 <= range.cut {
                if members.detail(s.kind) == PartDetail::Axis {
                    for line in frame_axes(piece, p) {
                        if first(s.kind, &line) {
                            ink(d, &line, s.kind, false, false);
                        }
                    }
                    continue;
                }
                // One piece, however many parts: no joint where a mullion runs on.
                let whole = curtain::Part { centre: piece.centre, ..*p };
                let r = if s.plan.is_some() { ring(p, s) } else { ring(&whole, &curtain::Shape { size: piece.size, ..s.clone() }) };
                if first(s.kind, &r) {
                    ink(d, &r, s.kind, false, true);
                }
            }
        }
        return;
    }
    d.part(Part::Cut);
    let crossing = |p: &curtain::Part, s: &curtain::Shape| {
        let (lo, hi) = span(p, s.size);
        lo <= range.cut && range.cut < hi
    };
    // The panels first, for the mullions to stand over where they touch.
    for p in &l.parts {
        let Some(s) = l.shapes.get(p.shape as usize).filter(|s| s.kind == PartKind::Panel && visible(s.kind) && crossing(p, s)) else {
            continue;
        };
        if (coarse || members.panels == PartDetail::Schematic) && !f.leans() {
            // Its middle line, along it.
            let c = corners(p, [s.size[0], s.size[1], 0.0]);
            ink(d, &[P2(c[0][0], c[0][1]), P2(c[1][0], c[1][1])], PartKind::Panel, true, false);
        } else {
            ink(d, &ring(p, s), PartKind::Panel, true, true);
        }
    }
    if members.frames == PartDetail::Axis && visible(PartKind::Mullion) {
        for piece in l.pieces() {
            let Some(p) = l.parts.get(piece.first) else { continue };
            if l.shapes.get(p.shape as usize).is_none_or(|s| s.kind != PartKind::Mullion) {
                continue;
            }
            let (lo, hi) = span(&curtain::Part { centre: piece.centre, ..*p }, piece.size);
            if lo <= range.cut && range.cut < hi {
                for line in frame_axes(piece, p) {
                    ink(d, &line, PartKind::Mullion, true, false);
                }
            }
        }
        return;
    }
    for p in &l.parts {
        let Some(s) = l.shapes.get(p.shape as usize).filter(|s| s.kind == PartKind::Mullion && visible(s.kind) && crossing(p, s)) else {
            continue;
        };
        if members.frames == PartDetail::Schematic && !f.leans() {
            let c = corners(p, [0., s.size[1], s.size[2]]);
            ink(d, &[P2(c[0][0], c[0][1]), P2(c[3][0], c[3][1])], PartKind::Mullion, true, false);
            continue;
        }
        let r = ring(p, s);
        if r.len() < 3 {
            continue;
        }
        let own = look.part(PartKind::Mullion);
        if !own.cut.no_fill.unwrap_or_else(|| look.no_fill(id, true)) {
            let filled = own.cut.fill.map_or_else(|| look.cut_fill(id, POCHE), |[r, g, b]| Rgb(r, g, b));
            d.fill(std::slice::from_ref(&r), if own.halftone { look.fade().apply(filled) } else { filled });
        }
        ink(d, &r, PartKind::Mullion, true, true);
    }
}

/// What an object style is asked by: a primitive's owner and its subcategory.
type StyleKey = (Option<Id>, Option<&'static str>);

/// The object style of `owner`'s category; with no owner, what a project's categories start with.
fn style_of(m: &Model, owner: Option<Id>, sub: Option<&'static str>) -> ObjectStyle {
    if let Some(sub) = sub {
        return m.object_style(sub);
    }
    owner.and_then(|id| m.elements.get(id)).map_or_else(|| m.object_style(""), |e| m.object_style_of(e))
}

/// Whether what `owner` is draws in the annotation's pens: a dimension, a tag, text, a spot elevation, a grid, a level, a
/// room's tag, the mark of a section or an elevation. The rest is the model's.
fn annotates(m: &Model, owner: Option<Id>) -> bool {
    // An annotation object that doesn't grow with the view is drawn in the model's line weights, as its size is the
    // model's too; on a sheet every symbol is annotation, which the sheet's own draw says.
    if let Some(Element::Annotation(a)) = owner.and_then(|id| m.elements.get(id)) {
        return m.objects.get(&a.object).is_none_or(|f| f.scale_with_view);
    }
    matches!(
        owner.and_then(|id| m.elements.get(id)),
        Some(
            Element::Dimension(_)
                | Element::Tag(_)
                | Element::Text(_)
                | Element::Table(_)
                | Element::Spot(_)
                | Element::NorthArrow(_)
                | Element::Grid(_)
                | Element::ScopeBox(_)
                | Element::Level(_)
                | Element::Room(_)
                | Element::Section(_)
                | Element::Elevation(_)
        )
    )
}

/// Boxes `(lo, hi)` by cells of a grid, to find those within `past` of one another without asking each of every other.
struct BoxGrid<'a> {
    boxes: &'a [(P2, P2)],
    past: f64,
    side: f64,
    cells: std::collections::HashMap<(i64, i64), Vec<usize>>,
    /// The boxes too big (or not finite) for cells: near anything.
    big: Vec<usize>,
}

impl<'a> BoxGrid<'a> {
    /// The most cells one box goes in.
    const MAX_CELLS: i64 = 256;

    fn new(boxes: &'a [(P2, P2)], past: f64) -> BoxGrid<'a> {
        // Cells about as big as a box is, by the median of their larger sides.
        let mut sides: Vec<f64> =
            boxes.iter().map(|(lo, hi)| (hi.0 - lo.0).max(hi.1 - lo.1)).filter(|s| s.is_finite() && *s >= 0.0).collect();
        sides.sort_by(f64::total_cmp);
        let side = sides.get(sides.len() / 2).copied().unwrap_or(1.0).max(1.0) + 2.0 * past;
        let mut grid = BoxGrid { boxes, past, side, cells: std::collections::HashMap::new(), big: Vec::new() };
        for (i, b) in boxes.iter().enumerate() {
            match grid.cells_of(b) {
                Some([x0, y0, x1, y1]) => {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            grid.cells.entry((x, y)).or_default().push(i);
                        }
                    }
                }
                None => grid.big.push(i),
            }
        }
        grid
    }

    /// The cells box `b`, grown by `past`, reaches; none when it is too big for them.
    fn cells_of(&self, (lo, hi): &(P2, P2)) -> Option<[i64; 4]> {
        let cell = |v: f64| (v / self.side).floor();
        let c = [cell(lo.0 - self.past), cell(lo.1 - self.past), cell(hi.0 + self.past), cell(hi.1 + self.past)];
        if !c.iter().all(|v| v.is_finite() && v.abs() < 1e15) {
            return None;
        }
        let [x0, y0, x1, y1] = c.map(|v| v as i64);
        ((x1 - x0 + 1).saturating_mul(y1 - y0 + 1) <= Self::MAX_CELLS).then_some([x0, y0, x1, y1])
    }

    /// The boxes but `i` within `past` of box `i`, and perhaps others near, in order: those in a cell it reaches, and the
    /// big ones (with box `i` big, every one).
    fn near(&self, i: usize) -> Vec<usize> {
        let Some(b) = self.boxes.get(i) else { return Vec::new() };
        let mut found: Vec<usize> = match self.cells_of(b) {
            Some([x0, y0, x1, y1]) => {
                let mut v: Vec<usize> = self.big.clone();
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        v.extend(self.cells.get(&(x, y)).into_iter().flatten().copied());
                    }
                }
                v
            }
            None => (0..self.boxes.len()).collect(),
        };
        found.sort_unstable();
        found.dedup();
        let ((a, b), past) = (*b, self.past);
        found
            .into_iter()
            .filter(|&j| {
                j != i
                    && self
                        .boxes
                        .get(j)
                        .is_some_and(|(c, d)| a.0 <= d.0 + past && c.0 <= b.0 + past && a.1 <= d.1 + past && c.1 <= b.1 + past)
            })
            .collect()
    }
}

/// What of each cut outline is the edge of what the view cuts, as runs of points: its edges, but for the stretches
/// another outline lies against on their outer side, where two walls meet at a join or one runs into another; where two
/// runs meet, each carried on `reach` mm round the corner ([`turn_corners`]). Of the outlines `of` takes and those next to them:
/// a run carried on round a corner reads the runs of what meets it there, and so what lies next to that.
fn cut_edges(outlines: &[(Id, Vec<P2>)], reach: f64, of: &dyn Fn(Id) -> bool) -> Vec<(Id, Vec<Vec<P2>>)> {
    cut_edges_by(outlines, reach, of, 1.0, &|_, _| true)
}

fn cut_edges_by(
    outlines: &[(Id, Vec<P2>)],
    reach: f64,
    of: &dyn Fn(Id) -> bool,
    past: f64,
    covers: &dyn Fn(usize, usize) -> bool,
) -> Vec<(Id, Vec<Vec<P2>>)> {
    let boxes: Vec<(P2, P2)> = outlines
        .iter()
        .map(|(_, o)| {
            o.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), p| {
                (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))
            })
        })
        .collect();
    let near = |i: usize, j: usize| {
        let ((a, b), (c, d)) = (boxes[i], boxes[j]);
        i != j && a.0 <= d.0 + past && c.0 <= b.0 + past && a.1 <= d.1 + past && c.1 <= b.1 + past
    };
    let grid = BoxGrid::new(&boxes, past);
    // Those asked for, those next to them, whose runs are given too, and those next to those, whose runs' ends theirs may carry
    // on along: all, where all are asked for.
    let asked: Vec<bool> = outlines.iter().map(|(id, _)| of(*id)).collect();
    let (given, made) = if asked.iter().all(|a| *a) {
        (asked.clone(), asked)
    } else {
        let grow = |set: &[bool]| {
            let mut out = set.to_vec();
            for (i, _) in set.iter().enumerate().filter(|(_, s)| **s) {
                for j in grid.near(i).into_iter().filter(|&j| near(i, j)) {
                    out[j] = true;
                }
            }
            out
        };
        let given = grow(&asked);
        let made = grow(&given);
        (given, made)
    };
    let mut out = Vec::with_capacity(outlines.len());
    let mut kept = Vec::with_capacity(outlines.len());
    for (i, (id, o)) in outlines.iter().enumerate() {
        if !made[i] {
            continue;
        }
        kept.push(given[i]);
        let found = grid.near(i);
        // Its twin, which tests hold it to: every outline asked.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(found, (0..outlines.len()).filter(|&j| near(i, j)).collect::<Vec<_>>(), "the outlines near outline {i}");
        }
        let others: Vec<&[P2]> = found.into_iter().filter(|&j| near(i, j) && covers(i, j)).map(|j| outlines[j].1.as_slice()).collect();
        if others.is_empty() {
            let mut ring = o.clone();
            ring.extend(o.first().copied());
            out.push((*id, vec![ring]));
            continue;
        }
        // Outward is to the right of a counter-clockwise ring.
        let ccw = geom::area(o) > 0.0;
        let mut runs: Vec<Vec<P2>> = Vec::new();
        for (a, b) in geom::ring_edges(o) {
            let len = a.dist(b);
            if len <= 0.0 {
                continue;
            }
            // Cut where another outline's edge crosses it, or starts or ends on it.
            let mut ts = vec![0.0, 1.0];
            for (c, e) in others.iter().flat_map(|r| geom::ring_edges(r)) {
                ts.extend(geom::crossing(a, b, c, e));
                for p in [c, e] {
                    if geom::dist_to_segment(p, a, b) < 1e-6 * len.max(1.0) {
                        ts.push(geom::param_on_segment(p, a, b));
                    }
                }
            }
            ts.sort_by(f64::total_cmp);
            ts.dedup_by(|x, y| (*x - *y) * len < 1e-6);
            let out_of = ((b - a).perp() * if ccw { -1.0 } else { 1.0 }).unit() * past;
            for w in ts.windows(2) {
                let (p, q) = (a + (b - a) * w[0], a + (b - a) * w[1]);
                let probe = (p + q) * 0.5 + out_of;
                if others.iter().any(|r| geom::contains(r, probe)) {
                    continue;
                }
                match runs.last_mut() {
                    Some(run) if run.last().is_some_and(|l| l.dist(p) < 1e-9) => run.push(q),
                    _ => runs.push(vec![p, q]),
                }
            }
        }
        // A run that ends where the first starts goes on round.
        if runs.len() > 1
            && let (Some(first), Some(last)) = (runs.first().and_then(|r| r.first().copied()), runs.last().and_then(|r| r.last().copied()))
            && first.dist(last) < 1e-9
        {
            let mut last = runs.pop().unwrap_or_default();
            last.extend(runs[0].iter().skip(1));
            runs[0] = last;
        }
        out.push((*id, runs));
    }
    if reach > 0. {
        turn_corners(&mut out, reach);
    }
    out.into_iter().zip(kept).filter_map(|(run, kept)| kept.then_some(run)).collect()
}

/// A run of [`cut_edges`] in its category's pen: one that comes back to where it starts (an outline nothing lies against)
/// closed, so none of its corners is a line's round end.
fn ink_cut(d: &mut Drawing, run: &[P2]) {
    match run.split_last() {
        Some((last, ring)) if ring.len() > 2 && ring[0].dist(*last) < 1e-9 => d.line(ring, BY_CATEGORY, INK, true),
        _ => d.line(run, BY_CATEGORY, INK, false),
    }
}

/// Each run that ends where another ends (two walls' outlines meeting at a corner) carried on `reach` mm (or the other's
/// first edge, if shorter) along the other: so the corner is a join inside a line, mitred square, not two ends meeting with
/// a notch between them. What's carried on draws over the other's line, in its place.
fn turn_corners(runs: &mut [(Id, Vec<Vec<P2>>)], reach: f64) {
    // Every end: its point, and the way its run goes from it.
    let ends: Vec<(P2, P2)> = runs
        .iter()
        .flat_map(|(_, rs)| rs)
        .filter(|r| r.len() >= 2 && r.first().zip(r.last()).is_some_and(|(a, b)| a.dist(*b) > 1e-9))
        .flat_map(|r| {
            let n = r.len();
            [(r[0], r[1]), (r[n - 1], r[n - 2])]
        })
        .collect();
    // The ends by cell of a micron (a match is within a millionth of a millimetre, in its cell or the next); the ends
    // that aren't finite numbers are asked every time.
    const CELL: f64 = 1e-3;
    let key = |p: P2| ((p.0 / CELL).floor(), (p.1 / CELL).floor());
    let fits = |(x, y): (f64, f64)| x.is_finite() && y.is_finite() && x.abs() < 1e15 && y.abs() < 1e15;
    let mut cells: std::collections::HashMap<(i64, i64), Vec<usize>> = std::collections::HashMap::new();
    let mut loose = Vec::new();
    for (i, (p, _)) in ends.iter().enumerate() {
        match key(*p) {
            k if fits(k) => cells.entry((k.0 as i64, k.1 as i64)).or_default().push(i),
            _ => loose.push(i),
        }
    }
    let on = |at: P2, from: P2| {
        let matches = |i: &usize| ends.get(*i).is_some_and(|(p, q)| p.dist(at) < 1e-6 && q.dist(from) > 1e-9);
        // The first that matches, as a search of every end in order would find.
        let first = match key(at) {
            k if fits(k) => {
                let (x, y) = (k.0 as i64, k.1 as i64);
                let near = (x - 1..=x + 1).flat_map(|x| (y - 1..=y + 1).map(move |y| (x, y)));
                near.filter_map(|c| cells.get(&c)).flatten().chain(&loose).copied().filter(matches).min()
            }
            _ => (0..ends.len()).find(matches),
        };
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(first, (0..ends.len()).find(|i| matches(i)), "the end a run carries on along");
        }
        first.and_then(|i| ends.get(i)).map(|(p, q)| {
            let len = p.dist(*q);
            *p + (*q - *p) * (reach.min(len) / len)
        })
    };
    for r in runs.iter_mut().flat_map(|(_, rs)| rs.iter_mut()) {
        let n = r.len();
        if n < 2 || r[0].dist(r[n - 1]) <= 1e-9 {
            continue;
        }
        let (head, tail) = (on(r[0], r[1]), on(r[n - 1], r[n - 2]));
        if let Some(q) = tail {
            r.push(q);
        }
        if let Some(q) = head {
            r.insert(0, q);
        }
    }
}

/// How far plan `key` is turned on screen, degrees counter-clockwise: oriented to true north, the active site's rotation (the
/// angle to true north, clockwise from project north), so true north is up; else 0.
/// A plan on a turned scope box turns by the box's turn the other way, so the box stands upright ([`Crop`]).
pub fn view_angle(m: &Model, key: impl Key) -> f64 {
    let key = m.guid(key);
    if let Some(a) = crate::scope_box::crop_turn(m, key) {
        return a;
    }
    let Some(g) = crate::graphics::graphics_of(m, key) else { return 0. };
    let mut angle = g.rotation;
    if g.orientation == crate::graphics::Orientation::TrueNorth {
        let a = m.site().rotation;
        if a.is_finite() {
            angle += a;
        }
    }
    angle
}

/// The view's published window. Ignoring the window is an interactive opening
/// option only. A drawing placed with its own frame keeps that frame.
pub(crate) fn saved_bounds(m: &Model, key: impl Key) -> Option<[P2; 2]> {
    let g = crate::graphics::graphics_of(m, key)?;
    g.zoom.filter(|_| !g.zoom_fit)
}

/// Fit the saved window, preserving its centre and aspect ratio. An explicit
/// fit request bypasses this function and always measures visible contents.
pub fn saved_window(m: &Model, key: impl Key, width: u32, height: u32) -> Option<View> {
    let [a, b] = saved_bounds(m, key)?;
    let c = (a + b) * 0.5;
    let scale = (f64::from(width) / (b.0 - a.0)).min(f64::from(height) / (b.1 - a.1));
    let angle = if m.plan_level(key).is_some() { view_angle(m, key) } else { 0. };
    Some(View { cx: c.0, cy: c.1, scale, angle, width, height })
}

/// A plan's crop region as it shows: the box from `lo` to `hi` in the plan's own terms, which are the model's turned `turn`
/// degrees counter-clockwise about the origin. Only a plan on a turned scope box is turned so ([`crate::scope_box::crop_turn`]),
/// and it is turned on screen by as much ([`view_angle`]), so its crop stands upright on screen as the box does.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Crop {
    pub lo: P2,
    pub hi: P2,
    pub turn: f64,
}

impl Crop {
    /// Plan `key`'s crop region as it shows; none for a plan not cropped.
    pub fn of(m: &Model, key: impl Key) -> Option<Crop> {
        let key = m.guid(key);
        let turn = crate::scope_box::crop_turn(m, key).unwrap_or(0.0);
        m.shown_crop(key).map(|[lo, hi]| Crop { lo, hi, turn })
    }

    fn framed(&self, p: P2) -> P2 {
        if self.turn == 0.0 { p } else { turn(p, self.turn) }
    }

    fn out_of_frame(&self, p: P2) -> P2 {
        if self.turn == 0.0 { p } else { turn(p, -self.turn) }
    }

    /// Whether model point `p` is inside it.
    pub fn inside(&self, p: P2) -> bool {
        let q = self.framed(p);
        (self.lo.0..=self.hi.0).contains(&q.0) && (self.lo.1..=self.hi.1).contains(&q.1)
    }

    /// As much of the line from `a` to `b` as lies inside it, in the model's terms.
    pub fn clip(&self, a: P2, b: P2) -> Option<(P2, P2)> {
        let (x, y) = clip(self.framed(a), self.framed(b), self.lo, self.hi)?;
        Some((self.out_of_frame(x), self.out_of_frame(y)))
    }

    /// Its four corners, in the model's terms.
    pub fn corners(&self) -> [P2; 4] {
        let (lo, hi) = (self.lo, self.hi);
        [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].map(|p| self.out_of_frame(p))
    }
}

/// `p` turned `angle` degrees counter-clockwise about the origin.
fn turn(p: P2, angle: f64) -> P2 {
    let (sin, cos) = angle.to_radians().sin_cos();
    P2(p.0 * cos - p.1 * sin, p.0 * sin + p.1 * cos)
}

/// `degrees`' sine and cosine, exact at the quarter turns: a 90° turn leaves no 6.1e-17 in a coordinate.
pub(crate) fn sin_cos_degrees(degrees: f64) -> (f32, f32) {
    let (sin, cos) = degrees.to_radians().sin_cos();
    let snap = |v: f64| {
        if v.abs() < 1e-12 {
            0.0
        } else if (v.abs() - 1.0).abs() < 1e-12 {
            v.signum()
        } else {
            v
        }
    };
    (snap(sin) as f32, snap(cos) as f32)
}

/// [`fit`] for a view turned `angle`: the points fitted as they lie on screen, the middle taken back to the model's.
#[cfg(test)]
fn fit_turned(pts: &[P2], width: u32, height: u32, n: f64, angle: f64) -> View {
    if angle == 0.0 {
        return fit(pts, width, height, n);
    }
    let on_screen: Vec<P2> = pts.iter().map(|p| turn(*p, angle)).collect();
    back_to_model(fit(&on_screen, width, height, n), angle)
}

fn back_to_model(v: View, angle: f64) -> View {
    if angle == 0.0 {
        return v;
    }
    let c = turn(P2(v.cx, v.cy), -angle);
    View { cx: c.0, cy: c.1, angle, ..v }
}

/// Exact model extents in the plan's orientation. Only annotation heads,
/// which can fit in the margins, still need testing against individual pixels.
pub struct PlanFraming {
    bounds: [P2; 2],
    expanded: [P2; 2],
    heads: Vec<P2>,
    denominator: f64,
    angle: f64,
}

impl PlanFraming {
    pub fn measure(m: &Model, level: impl Key, ceiling: bool) -> Self {
        let level = m.guid(level);
        let n = scale_of(m, level);
        let (points, heads) = plan_bounds(m, level, n, ceiling);
        Self::from_points(points, heads, n, view_angle(m, level))
    }

    fn from_points(mut points: Vec<P2>, heads: Vec<P2>, denominator: f64, angle: f64) -> Self {
        if angle != 0.0 {
            for p in &mut points {
                *p = turn(*p, angle);
            }
        }
        let bounds = fit_limits(&points);
        let expanded = if heads.is_empty() {
            bounds
        } else {
            // An empty plan's default square is a fallback, not part of the drawing.
            if !points.is_empty() {
                points.clear();
                points.extend(bounds);
            }
            points.extend(heads.iter().map(|&p| if angle == 0.0 { p } else { turn(p, angle) }));
            fit_limits(&points)
        };
        Self { bounds, expanded, heads, denominator, angle }
    }

    pub fn fit(&self, width: u32, height: u32) -> View {
        let frame = |bounds| back_to_model(fit_by(|_| bounds, width, height, self.denominator), self.angle);
        let view = frame(self.bounds);
        // A short label sitting entirely in the margin leaves the model in place.
        if self.heads.iter().any(|p| {
            let (x, y) = view.px(*p);
            x < 1.0 || y < 1.0 || x > width as f32 - 1.0 || y > height as f32 - 1.0
        }) {
            return frame(self.expanded);
        }
        view
    }
}

/// Where [`plan`] and [`ceiling_plan`] stand the view of `level` to fit it into `width` x `height` px, without drawing it: what
/// a window asks of a plan it fits, a tower's storey being a drawing of a hundred thousand primitives.
pub fn plan_fit(m: &Model, level: impl Key, width: u32, height: u32, ceiling: bool) -> View {
    PlanFraming::measure(m, level, ceiling).fit(width, height)
}

#[test]
fn plan_frame_fits_the_same_screen_limits_as_the_full_rotated_points_and_heads() {
    let outline = vec![P2(-8000., -1000.), P2(12000., 300.), P2(11600., 5100.), P2(1900., -2100.)];
    for angle in [0., 33.25, 90., -181.5] {
        for points in [&[][..], outline.as_slice()] {
            for heads in [vec![], vec![P2(600., 1000.)], vec![P2(31500., -1000.), P2(-100., 38000.)]] {
                let frame = PlanFraming::from_points(points.to_vec(), heads.clone(), 100., angle);
                for (width, height) in [(1, 1), (901, 443), (902, 444), (801, 1024)] {
                    let mut expected = fit_turned(points, width, height, 100., angle);
                    if heads.iter().any(|&p| {
                        let (x, y) = expected.px(p);
                        x < 1. || y < 1. || x > width as f32 - 1. || y > height as f32 - 1.
                    }) {
                        let all: Vec<_> = points.iter().chain(&heads).copied().collect();
                        expected = fit_turned(&all, width, height, 100., angle);
                    }
                    assert_eq!(frame.fit(width, height), expected);
                }
            }
        }
    }
}

/// The plan of `level` fitted into `width` x `height` px, as an image of it is made: with its name lettered at its bottom left.
pub fn plan(m: &Model, level: impl Key, width: u32, height: u32) -> Drawing {
    let level = m.guid(level);
    let view = saved_window(m, level, width, height).unwrap_or_else(|| plan_fit(m, level, width, height, false));
    draw_plan(m, level, view, false, annotation(m, level, view), scale_of(m, level), true)
}

/// What a plan of `level` takes on paper: all it shows, or cropped, its crop region and the grids'
/// ends at its edges.
pub fn plan_extent(m: &Model, level: impl Key) -> Vec<P2> {
    let (mut points, heads) = plan_bounds(m, m.guid(level), scale_of(m, level), false);
    points.extend(heads);
    points
}

/// Model extent and annotation heads at the requested scale. Keep them separate so that
/// heads can occupy the margins already reserved on the sheet or in the image.
pub(crate) fn plan_bounds(m: &Model, key: Guid, n: f64, uncropped: bool) -> (Vec<P2>, Vec<P2>) {
    if !uncropped && let Some(c) = Crop::of(m, key) {
        let lookup = m.lookup();
        let grids = lookup.grids().filter_map(|id| match m.elements.get(id) {
            Some(Element::Grid(g)) => c.clip(g.start, g.end),
            _ => None,
        });
        return (c.corners().into_iter().chain(grids.flat_map(|(a, b)| [a, b])).collect(), Vec::new());
    }
    let shows = plan_shows_among(m, key, n, true);
    // Its twin, which tests hold it to, as [`draw_plan`]'s.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        assert!(
            shows == regions::uncounted(|| plan_shows_among(m, key, n, false)),
            "a plan shows other things among the elements that may show in it"
        );
    }
    shows
}

/// The uncropped plan including the full size of section and elevation heads.
pub fn plan_shows(m: &Model, plan: impl Key) -> Vec<P2> {
    let (mut points, heads) = plan_bounds(m, m.guid(plan), scale_of(m, plan), true);
    points.extend(heads);
    points
}

fn plan_shows_among(m: &Model, key: Guid, n: f64, among: bool) -> (Vec<P2>, Vec<P2>) {
    let mut heads = Vec::new();
    // The plan's own guid says what it is: its graphics, range and annotation; its level is what it shows of the model.
    let level = m.plan_level(key).map_or(key, |l| m.guid(l));
    let r = m.shown_range(key);
    let look = Look::of(m, key);
    let combination = crate::graphics::graphics_of(m, key).map_or(0, |g| g.resolved(m).layer_combination);
    let index = match m.derived.made(&m.elements) {
        Some(_) if among && combination == 0 => None,
        _ => Some(walls::Index::new(m).for_layers(combination)),
    };
    let index = index.as_ref();
    let mut components = crate::component_geometry::Components::new(m);
    let elements: Vec<(Id, &Element)> = if among {
        plan_elements(m, key, level, &r, false, &mut components, None)
    } else {
        m.elements.iter().map(|(id, e)| (*id, e)).collect()
    };
    let mut extent: Vec<P2> = cut_outlines(m, &elements, r.cut, &look, index).into_iter().flat_map(|(_, o)| o).collect();
    extent.extend(seen_below(m, &elements, &r, &look, index).into_iter().flat_map(|(_, o, _)| o));
    let display = m.model_options.construction(crate::graphics::graphics_of(m, key).and_then(|g| g.model_options_id));
    // Industrial doors include equipment above and off the opening: Zoom to Fit must retain those dashed outlines too.
    for (_, e) in elements.iter().filter(|(id, _)| look.shows(*id)) {
        if let Element::Door(o) = e
            && display.doors.showing == crate::model_options::Showing::Full
            && let (Some(t), Some(w)) = (m.opening_type(e), m.wall(o.host))
            && t.operation.is_some_and(crate::model::Operation::industrial)
            && o.object.is_none()
            && m.spans(w, r.cut)
            && m.own_base(w) + o.sill <= r.cut
            && r.cut < m.own_base(w) + o.sill + t.height
        {
            extent.extend(m.opening_pieces(e).into_iter().flat_map(|p| p.outline));
        }
    }
    // A curtain wall is drawn part by part, so neither pass above has it.
    for &(id, e) in elements.iter().filter(|(id, _)| look.shows(*id)) {
        if let Element::Wall(w) = e
            && crate::curtain::pattern(m, w).is_some()
            && r.for_projection(m, id).depth < m.top_z(w)
            && m.base_z(w) <= r.cut
        {
            extent.extend(walls::outline_in(m, id, index));
        }
    }
    // What it shows besides what is cut and seen: of its level, in it, or of the kinds a plan looks for among all.
    let rest: Vec<(Id, &Element)> = if among {
        let lookup = m.lookup();
        let mut ids: std::collections::BTreeSet<Id> = lookup.other().collect();
        ids.extend(lookup.referrers(&level));
        ids.extend(tags_of_level(m, &lookup, level));
        ids.extend(lookup.referrers(&key));
        if let Some(Element::PlanView(crate::model::PlanView { parent: Some(p), .. })) = m.elements.get(key) {
            ids.extend(lookup.referrers(p));
        }
        ids.into_iter().filter_map(|id| Some((id, m.elements.get(id)?))).collect()
    } else {
        m.elements.iter().map(|(id, e)| (*id, e)).collect()
    };
    for (id, e) in rest.iter().filter(|(id, _)| look.shows(*id)) {
        match e {
            Element::CadImport(ci) if ci.level == level && ci.view.is_none_or(|v| v == key) => {
                extent.extend(m.cad_box(*id).into_iter().flatten())
            }
            Element::Floor(Floor { level: l, boundary, .. })
            | Element::Ceiling(Ceiling { level: l, boundary, .. })
            | Element::Shaft(Shaft { level: l, boundary, .. })
            | Element::Toposolid(crate::model::Toposolid { level: l, boundary, .. })
                if *l == level =>
            {
                extent.extend(boundary)
            }
            Element::Room(r) if r.level == level => extent.push(r.point),
            Element::Mass(ms) if m.mass_cut_by(ms, r.cut) => extent.extend(m.mass_outline(ms, r.cut)),
            Element::Shell(s) if s.level == level => extent.extend(s.outlines(m).into_iter().flatten()),
            Element::Morph(s) if s.level == level => extent.extend(s.outlines(m).into_iter().flatten()),
            Element::Component(c) if c.level == level => {
                extent.extend(components.outlines(c));
                for (mark, _) in components.marks(c, None) {
                    extent.extend(mark.points());
                }
            }
            Element::Grid(g) => extent.extend([g.start, g.end]),
            Element::ScopeBox(b) if b.drawn_in(Some(key), b.crossed_at(r.cut)) => extent.extend(&b.outline),
            Element::RoomSeparator(rs) if rs.level == level => extent.extend([rs.start, rs.end]),
            Element::PropertyLine(pl) if pl.level == level => extent.extend(&pl.points),
            Element::Dimension(dm) if m.annotation_in(e, key, false) => extent.push(dm.at),
            Element::Section(v) | Element::Elevation(v) => {
                extent.extend([v.start, v.end].into_iter().chain(v.mark));
                // Measure the actual heads at paper scale, including labels, sheet references and
                // user-defined annotation objects. Keep just two screen-space corners for fitting.
                let view = View { cx: v.start.0, cy: v.start.1, width: 0, height: 0, scale: sheet::DENSITY / n, angle: view_angle(m, key) };
                let mut marks = Drawing::new(view);
                if matches!(e, Element::Section(_)) {
                    section_mark(&mut marks, m, *id, v, Some(key));
                } else {
                    elevation_mark(&mut marks, m, v, Some(key));
                }
                let mut lo = (0.0_f32, 0.0_f32);
                let mut hi = lo;
                for (x, y) in marks.prims.iter().flat_map(Prim::points) {
                    lo = (lo.0.min(x), lo.1.min(y));
                    hi = (hi.0.max(x), hi.1.max(y));
                }
                heads.extend([view.mm(lo), view.mm(hi)]);
            }
            Element::Tag(t) if m.annotation_in(e, key, false) && display.marker_for(m, t.host) => {
                extent.extend(m.anchor(t.host).map(|a| a + t.offset))
            }
            // A multistorey stair is on the plan of every level it passes.
            Element::Stair(st) if st.multistorey && m.storeys(st).iter().any(|s| s.0 == level) => {
                if let Some(l) = stairs::layout(m, e) {
                    extent.extend(l.runs.iter().flat_map(|r| r.ring()).chain(l.pads.into_iter().flat_map(|p| p.ring)));
                }
            }
            Element::Stair(Stair { level: l, top_level: t, .. }) | Element::Ramp(Ramp { level: l, top_level: t, .. })
                if *l == level || *t == Some(level) =>
            {
                if let Some(l) = stairs::layout(m, e) {
                    extent.extend(l.runs.iter().flat_map(|r| r.ring()).chain(l.pads.into_iter().flat_map(|p| p.ring)));
                }
            }
            Element::Railing(rl) if m.level_of(e) == Some(level) => extent.extend(stairs::railing(m, rl).into_iter().map(|(p, _)| p)),
            crate::model::run_arm!(_) if m.level_of(e) == Some(level) => extent.extend(crate::runs::outline_in(m, *id, index)),
            Element::Roof(r) if r.level == level || m.level_above(level) == Some(r.level) => extent.extend(m.roof_outline(r)),
            Element::Text(n) if m.annotation_in(e, key, false) => extent.extend([Some(n.at), n.leader].into_iter().flatten()),
            Element::Annotation(a) if m.annotation_in(e, key, false) => {
                extent.push(a.at);
                extent.extend(annotation_corners(m, a, n));
            }
            Element::Table(t) if m.annotation_in(e, key, false) => extent.push(t.at),
            Element::DetailLine(l) if m.annotation_in(e, key, false) => extent.extend(l.curve.points()),
            Element::FilledRegion(r) if m.annotation_in(e, key, false) => extent.extend(r.sketch.iter().flat_map(|l| l.points())),
            Element::DetailGroup(g) if m.annotation_in(e, key, false) => extent.push(g.at),
            Element::RepeatingDetail(r) if m.annotation_in(e, key, false) => extent.extend([r.start, r.end]),
            Element::Spot(sp) if m.annotation_in(e, key, false) => extent.push(sp.at),
            Element::NorthArrow(n) if m.annotation_in(e, key, false) => extent.push(n.at),
            _ => {}
        }
    }
    (extent, heads)
}

/// An element that isn't in the model yet, drawn as a plan would draw it, its primitives owned
/// by `id`: what a tool previews. Annotation, doors, windows, columns, components, stairs, ramps, railings, roofs and masses only.
pub fn sketch(m: &Model, view: View, id: Id, e: &Element) -> Drawing {
    let mut d = Drawing::new(view);
    d.owner = Some(id);
    // Annotation as big as the view it will be in draws it.
    let on = m.annotation_plan(e);
    d.k = on.map_or(1.0, |v| annotation(m, v, view));
    // Its pens as the view it will be in draws them: annotation's, or the plan of its level's.
    let n = on.or_else(|| m.level_of(e)).map_or_else(|| m.units.default_scale(), |v| scale_of(m, v));
    (d.weights, d.paper) = (m.line_weights().at(n), paper_of(n, view.scale));
    match e {
        Element::Dimension(dm) => dimension(&mut d, m, dm, m.dimension_format(dm.view.unwrap_or(dm.level))),
        Element::Tag(t) => tag(&mut d, m, t, &crate::rooms::Rooms::new(m)),
        Element::Text(n) => note(&mut d, m, n),
        Element::Annotation(a) => annotation_symbol(&mut d, m, a, false),
        Element::Table(t) => table::draw(&mut d, m, t),
        Element::DetailLine(l) => detail_line(&mut d, m, l),
        Element::FilledRegion(r) => filled_region(&mut d, m, r),
        Element::RepeatingDetail(r) => detail_members(&mut d, m, &crate::groups::repeats(m, r)),
        Element::Spot(sp) if sp.slope => slope_mark(&mut d, sp.at, m.spot_slope(sp)),
        Element::Spot(sp) if sp.coordinate => spots::spot_coordinate(&mut d, m, sp),
        Element::Spot(sp) => spot_mark(&mut d, m, sp, view.px(sp.at), sp.at),
        Element::NorthArrow(n) => north_arrow(&mut d, m, n.at),
        Element::Section(v) => section_mark(&mut d, m, id, v, on),
        Element::Elevation(v) => elevation_mark(&mut d, m, v, on),
        Element::Column(_) | Element::StructuralColumn(_) | Element::Footing(_) => {
            for ring in std::iter::once(m.column_outline(e)).chain(m.column_holes(e)) {
                d.line(&ring, Pen::HEAVY, INK, true);
            }
        }
        crate::model::run_arm!(_) => {
            if let Some(g) = m.run_geom(e) {
                // What is already in the model joins as the plan draws it; an element a tool previews before
                // creating it has no neighbours yet and takes its plain rectangle.
                let ring = if m.elements.get(id) == Some(e) { crate::runs::outline(m, id) } else { g.footprint() };
                d.line(&ring, Pen::HEAVY, INK, true)
            }
        }
        Element::Shell(s) => {
            for ring in s.outlines(m) {
                d.line(&ring, BY_CATEGORY, INK, true);
            }
        }
        Element::Morph(s) => {
            for (a, b) in s.seen(m, f64::NEG_INFINITY, f64::INFINITY) {
                d.line(&[a, b], BY_CATEGORY, INK, false);
            }
        }
        Element::Component(c) => {
            component(&mut d, m, &m.component_pieces(c), false);
            if d.detail != Detail::Coarse {
                marks(&mut d, m, &m.component_marks(c));
            }
        }
        // Drawn at its sill, where the cut plane would pass through it whatever the plan's cut is.
        Element::Door(o) | Element::Window(o) => {
            if let Some(w) = m.wall(o.host)
                && let Some(h) = walls::hole(m, w, e, o)
            {
                opening(&mut d, m, e, o, w, h, m.own_base(w) + o.sill, true, &|_| false, true);
            }
        }
        Element::Stair(st) => stair(&mut d, m, st, st.level, &StairSubs::default(), false),
        Element::Ramp(r) => {
            ramp(&mut d, m, r, r.level, false);
        }
        Element::Railing(rl) => d.line(&stairs::railing(m, rl).into_iter().map(|(p, _)| p).collect::<Vec<_>>(), Pen::MEDIUM, INK, false),
        Element::RoomSeparator(rs) => d.line(&[rs.start, rs.end], Pen::PROJECTION, INK, false),
        Element::PropertyLine(pl) => {
            property_outline(&mut d, pl);
            property_label(&mut d, m, pl, &[]);
        }
        Element::ScopeBox(b) => scope_box(&mut d, b, None),
        Element::Roof(r) => roof(&mut d, m, id, r, false, true),
        Element::Mass(ms) => d.dashed(&ms.boundary, Pen::MEDIUM, MASS, true),
        _ => {}
    }
    let annotation = on.is_some() || matches!(e, Element::Section(_) | Element::Elevation(_));
    let style = m.object_style_of(e);
    d.by_category(|_, _| style);
    d.weigh(|_| annotation);
    d
}

/// A bounded dash-dot outline.
/// A scope box in a plan: its outline dash-dot, each edge as far as the crop lets it (as a grid stops at it), and its name
/// over its northernmost corner.
fn scope_box(d: &mut Drawing, b: &crate::scope_box::ScopeBox, crop: Option<Crop>) {
    let dash = d.note_dash(&SCOPE_BOX_DASH);
    for (a, q) in geom::ring_edges(&b.outline) {
        if let Some((a, q)) = crop.map_or(Some((a, q)), |c| c.clip(a, q)) {
            d.stroke(vec![d.view.px(a), d.view.px(q)], Pen::FINE, SCOPE_BOX, dash.clone(), false);
        }
    }
    // Its name over its corner highest on screen (a turned plan's top isn't the north), the left one of two as high.
    let top = b.outline.iter().map(|p| (*p, d.view.px(*p))).fold(None::<(P2, (f32, f32))>, |best, (p, at)| match best {
        Some((q, was)) if was.1 < at.1 - 0.5 || ((was.1 - at.1).abs() <= 0.5 && was.0 <= at.0) => Some((q, was)),
        _ => Some((p, at)),
    });
    if let Some((_, (x, y))) = top.filter(|(p, _)| crop.is_none_or(|c| c.inside(*p))) {
        let (h, gap) = (d.px(10.0), d.px(6.0));
        d.text(&b.name, (x, y - gap - h / 2.0), h, SCOPE_BOX);
    }
}

fn property_outline(d: &mut Drawing, pl: &crate::model::PropertyLine) {
    let px: Vec<(f32, f32)> = pl.points.iter().chain(pl.points.first()).map(|p| d.view.px(*p)).collect();
    let length: f32 = px.windows(2).map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1)).sum();
    let pattern = [(24.0_f32, true), (5.0, false), (2.0, true), (5.0, false)];
    if !length.is_finite() || length > 360_000.0 {
        d.line(&pl.points, BY_CATEGORY, INK, true);
    } else {
        let (mut part, mut left) = (0, pattern[0].0);
        for w in px.windows(2) {
            let (a, b) = (w[0], w[1]);
            let len = (b.0 - a.0).hypot(b.1 - a.1);
            if len <= 0.0 {
                continue;
            }
            let mut at = 0.0;
            while at < len {
                let next = (at + left).min(len);
                if pattern[part].1 {
                    let p = |t: f32| (a.0 + (b.0 - a.0) * t / len, a.1 + (b.1 - a.1) * t / len);
                    d.stroke(vec![p(at), p(next)], BY_CATEGORY, INK, None, false);
                }
                left -= next - at;
                at = next;
                if left <= 0.05 {
                    part = (part + 1) % pattern.len();
                    left = pattern[part].0;
                }
            }
        }
    }
}

/// Actual lettering bounds, including round stroke caps and accents.
fn text_bounds(prims: &[Prim]) -> Option<[f32; 4]> {
    let mut bounds: Option<[f32; 4]> = None;
    for p in prims {
        if let Prim::Line { pts, width, .. } = p {
            for &(x, y) in pts {
                let r = width / 2.0;
                bounds = Some(match bounds {
                    None => [x - r, y - r, x + r, y + r],
                    Some(b) => [b[0].min(x - r), b[1].min(y - r), b[2].max(x + r), b[3].max(y + r)],
                });
            }
        }
    }
    bounds
}

/// Keep the centroid label unless it conflicts with a visible room tag. Move only the property
/// lettering above conflicting tags, with a paper-sized gap; no model or room anchor is edited.
/// Room bounds run from bottom to top, so one pass also clears rooms met on the way up.
fn property_label(d: &mut Drawing, m: &Model, pl: &crate::model::PropertyLine, rooms: &[[f32; 4]]) {
    let from = d.prims.len();
    let (x, y) = d.view.px(geom::centroid(&pl.points));
    let height = d.px(10.0);
    d.text(&pl.name, (x, y - height), height, INK);
    let (area, unit) = m.area(geom::area(&pl.points).abs());
    d.text(&format!("{area:.2} {unit}"), (x, y + height), height, INK);
    let Some(mut b) = text_bounds(&d.prims[from..]) else { return };
    let gap = d.px(4.0).max(2.0);
    let mut dy = 0.0;
    for r in rooms {
        if b[0] < r[2] + gap && r[0] < b[2] + gap && b[1] < r[3] + gap && r[1] < b[3] + gap {
            let shift = r[1] - gap - b[3];
            b[1] += shift;
            b[3] += shift;
            dy += shift;
        }
    }
    if dy != 0.0 {
        for p in &mut d.prims[from..] {
            *p = p.clone().moved(0.0, dy);
        }
    }
}

/// A reinforcing bar seen from above: its line, with each point once after another, thin; a bar that stands, a dot as thick as it
/// is. `seen` keeps what was drawn, so what lies on it is not drawn again.
fn bar_in_plan(d: &mut Drawing, rb: &crate::model::Rebar, dashed: bool, seen: &mut std::collections::HashSet<Vec<(i64, i64)>>) {
    let mut pts: Vec<P2> = Vec::new();
    for p in &rb.path {
        let q = P2(p[0], p[1]);
        if pts.last().is_none_or(|last| last.dist(q) > TOL) {
            pts.push(q);
        }
    }
    let px: Vec<(f32, f32)> = pts.iter().map(|p| d.view.px(*p)).collect();
    if !seen.insert(px.iter().map(|(x, y)| ((x * 10.0).round() as i64, (y * 10.0).round() as i64)).collect()) {
        return;
    }
    match pts.as_slice() {
        [] => {}
        [at] => {
            // At least a pixel across, so a thin bar seen end on is there.
            let r = (rb.diameter / 2.0).max(1.0 / d.view.scale);
            let ring: Vec<P2> = (0..12).map(|i| *at + crate::model::heading(f64::from(i) * 30.0) * r).collect();
            d.fill(&[ring], INK);
        }
        _ => {
            let dash = if dashed { d.dash(&DASHED) } else { None };
            d.stroke(px, BY_CATEGORY, INK, dash, false)
        }
    }
}

/// How far past the lowest and highest heights a section's grids run, mm.
const GRID_PAST: f64 = 600.0;

/// From the lowest level or solid `look` shows to the highest.
/// The walls whose layers section or elevation `v` may cut between `first` and `last` along its line, by id: those near
/// the line in the lookup's tiles, by as much as a wall is thick, twice (its joins carry its layers past its ends).
fn section_walls<'a>(
    m: &'a Model,
    lookup: &crate::derived::Lookup,
    v: &Section,
    first: f64,
    last: f64,
) -> Vec<(Id, &'a crate::model::Wall)> {
    let u = (v.end - v.start).unit();
    let (a, b) = (v.start + u * first, v.start + u * last);
    let grow = 2.0 * m.types.wall.values().map(|t| t.thickness.abs()).fold(0.0, f64::max) + 10.0;
    let near = lookup.walls_near([a.0.min(b.0), a.1.min(b.1), a.0.max(b.0), a.1.max(b.1)], grow);
    let walls: Vec<(Id, &crate::model::Wall)> = near.into_iter().filter_map(|id| Some((id, m.wall(id)?))).collect();
    // Its twin, which tests hold it to: no other wall's layer lines cross the line there.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        for (&id, e) in &m.elements {
            if let Element::Wall(_) = e
                && !walls.iter().any(|(w, _)| *w == id)
            {
                for line in walls::layer_lines(m, id) {
                    for seg in line.windows(2) {
                        let &[p, q] = seg else { continue };
                        let crosses = geom::line_intersection(v.start, v.end, p, q)
                            .filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)
                            .is_some_and(|x| (first - 1e-6..=last + 1e-6).contains(&(x - v.start).dot(u)));
                        assert!(!crosses, "wall {id}'s layers cross the section's line, and it isn't among the walls near it");
                    }
                }
            }
        }
    }
    walls
}

/// The layers of the walls that meet others at section `v`'s line, where it cuts them: along it from its start and up, those of
/// each wall by their place in its type. A wall no join changes isn't among them.
fn joined_walls(
    m: &Model,
    work: &SectionWork,
    (v, u): (&Section, P2),
    (first, last): (f64, f64),
    look: &Look,
) -> std::collections::BTreeMap<Id, Vec<(usize, Vec<P2>)>> {
    let index = view3d::joined_index(m, look.joins);
    let skinned = |id: Id| look.shows(id) && !look.no_fill(id, true) && !hides_layers_of(m, look, id);
    let mut out = std::collections::BTreeMap::new();
    for (id, _) in section_walls(m, &m.lookup(), v, first, last) {
        let Some(strata) = Some(id).filter(|id| skinned(*id)).and_then(|id| walls::run_on::strata(m, id, Some(&index), &skinned)) else {
            continue;
        };
        let own = work.solids.in_range(work.ranges.get(&id).cloned().unwrap_or(0..0));
        let mut rings: std::collections::BTreeMap<usize, Vec<Vec<P2>>> = std::collections::BTreeMap::new();
        let mut whole = true;
        for s in own.filter(|s| s.owner() == id && s.seen_in(look) && look.forms_show(s.vis(), true)) {
            for (piece, layer) in view3d::layered_at(m, s.clone(), &strata) {
                for ring in piece.cuts(v.start + u * first, u, last - first) {
                    let Some(k) = layer else {
                        whole = false;
                        continue;
                    };
                    rings.entry(k).or_default().push(ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect());
                }
            }
        }
        // One that couldn't be cut in its layers is drawn as it was.
        if whole {
            let of = |(k, rings)| walls::run_on::stitched(rings).into_iter().map(move |r| (k, r));
            out.insert(id, rings.into_iter().flat_map(of).collect());
        }
    }
    out
}

/// The lines round the layers of `wall`, one of `met` ([`joined_walls`]): between two of its own, and where one ends on a stronger
/// one of another material in another wall.
fn joined_lines(m: &Model, wall: Id, met: &std::collections::BTreeMap<Id, Vec<(usize, Vec<P2>)>>) -> Vec<Vec<P2>> {
    let own = met.get(&wall).map(Vec::as_slice).unwrap_or_default();
    let mut out = Vec::new();
    for (k, ring) in own {
        let near = |(_, r): &&(usize, Vec<P2>)| {
            let (a, b) = (geom::ring_box(ring, 1.0), geom::ring_box(r, 0.0));
            a[0] <= b[2] && b[0] <= a[2] && a[1] <= b[3] && b[1] <= a[3]
        };
        let next: Vec<&[P2]> = own.iter().filter(near).filter(|(o, _)| o > k).map(|(_, r)| r.as_slice()).collect();
        out.extend(walls::run_on::against(ring, &next));
        let stronger = |other: Id, o: usize| matches!(walls::run_on::over(m, (other, o), (wall, *k)), (true, false));
        let others = met.iter().filter(|(id, _)| **id != wall).flat_map(|(id, rings)| rings.iter().map(move |r| (*id, r)));
        let others: Vec<&[P2]> = others.filter(|(id, r)| near(r) && stronger(*id, r.0)).map(|(_, (_, r))| r.as_slice()).collect();
        out.extend(walls::run_on::against(ring, &others));
    }
    out
}

/// Bounds of external data used by cached level/model extents. Names and floating
/// point bits suffice: no scan points, drawing entities or old models are retained.
struct ExtentSources {
    clouds: Vec<(String, [[u64; 3]; 2])>,
    cads: Vec<(String, Option<[[u64; 2]; 2]>)>,
}

impl ExtentSources {
    fn cloud(cloud: &crate::cloud::Cloud) -> [[u64; 3]; 2] {
        let (lo, hi) = cloud.bounds();
        [lo.map(f64::to_bits), hi.map(f64::to_bits)]
    }

    fn cad(cad: &crate::cad::Cad) -> Option<[[u64; 2]; 2]> {
        cad.bulk().map(|bounds| bounds.map(|p| [p.0.to_bits(), p.1.to_bits()]))
    }

    fn of(m: &Model) -> Self {
        Self {
            clouds: m.clouds.iter().map(|(name, cloud)| (name.clone(), Self::cloud(cloud))).collect(),
            cads: m.cads.iter().map(|(name, cad)| (name.clone(), Self::cad(cad))).collect(),
        }
    }

    fn is_of(&self, m: &Model) -> bool {
        self.clouds.len() == m.clouds.len()
            && self.cads.len() == m.cads.len()
            && self.clouds.iter().zip(&m.clouds).all(|((name, bounds), (current, cloud))| name == current && *bounds == Self::cloud(cloud))
            && self.cads.iter().zip(&m.cads).all(|((name, bounds), (current, cad))| name == current && *bounds == Self::cad(cad))
    }
}

/// Geometry inputs, without holding a model snapshot or old library data.
/// Weak allocation identities also detach on in-place library edits.
struct GeometryKey {
    options: crate::model_options::Revision,
    groups: std::collections::BTreeMap<u32, u32>,
    assignments: Option<std::collections::BTreeMap<Guid, u32>>,
    elements: (u64, u64),
    types: crate::shared::Identity<crate::model::Types>,
    materials: crate::shared::Identity<std::collections::BTreeMap<String, crate::model::Material>>,
    objects: crate::shared::Identity<std::collections::BTreeMap<String, crate::object::ObjectDefinition>>,
    language: crate::language::Language,
    extents: ExtentSources,
}

impl GeometryKey {
    fn of(m: &Model) -> Self {
        let groups = m.project_layers.catalogue.combinations.get(&0).map(|c| c.intersection_groups.clone()).unwrap_or_default();
        Self {
            options: crate::model_options::Revision::of(m),
            assignments: (!groups.is_empty()).then(|| m.project_layers.members.clone()),
            groups,
            elements: m.elements.state(),
            types: m.types.identity(),
            materials: m.materials.identity(),
            objects: m.objects.identity(),
            language: m.language,
            extents: ExtentSources::of(m),
        }
    }
    fn is_of(&self, m: &Model) -> bool {
        self.elements == m.elements.state()
            && self.options.is_of(m)
            && m.project_layers.catalogue.combinations.get(&0).map_or(self.groups.is_empty(), |c| c.intersection_groups == self.groups)
            && self.assignments.as_ref().is_none_or(|a| a == &m.project_layers.members)
            && self.types.is_of(&m.types)
            && self.materials.is_of(&m.materials)
            && self.objects.is_of(&m.objects)
            && self.language == m.language
            && self.extents.is_of(m)
    }
}

/// Structural counts for opt-in component-extrema preparation.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreparationStats {
    pub deferred_components: usize,
    /// Round runs whose tubes are made only for a view that needs them.
    pub deferred_runs: usize,
    pub resolved_components: usize,
}

/// Which group each owner's solids join.
type Grouping = std::sync::Arc<std::collections::BTreeMap<Id, u32>>;

/// A snapshot's section/elevation geometry, component extrema or deferred envelopes,
/// and exact model extent. `new` prepares the full oracle; `new_deferred` can resolve
/// supported component extrema lazily when fitting or datum queries need them.
pub struct SectionWork {
    /// Keep at most one alternate set of solids, keyed by effective
    /// intersection groups and the library settings used to build it.
    alternate: std::sync::Mutex<Option<(Grouping, std::sync::Arc<SectionWork>)>>,
    /// Elements and geometry-definition identities; stale work is rebuilt even after a library-only edit.
    of: GeometryKey,
    solids: view3d::PreparedSolids,
    ranges: std::collections::HashMap<Id, std::ops::Range<usize>>,
    pub placed: Vec<(Id, Vec<[f64; 3]>)>,
    /// Each element's box (as `placed` lists them, by id).
    pub boxes: Vec<Option<[[f64; 3]; 2]>>,
    extent: std::sync::OnceLock<[P2; 2]>,
    /// Beside `placed`, by place, not by id: a framing query asks of every element, and a hash each would cost more than
    /// the components' points it saves. Empty when nothing is deferred.
    deferred: Vec<Option<std::sync::OnceLock<Vec<[f64; 3]>>>>,
    deferred_components: usize,
    deferred_runs: usize,
    resolved: std::sync::atomic::AtomicUsize,
    /// Where its elements are, to find what an edit reaches: made for the first edit it is brought up to date by, and kept.
    near: Option<section_again::Near>,
    /// Which state of the work this is: one of its own, given anew by each edit it is brought up to date by.
    generation: u64,
    /// The last edit it was brought up to date by: from which state, and what it made again.
    edit: Option<section_again::Edit>,
}

/// A work's next state's number ([`SectionWork::generation`]).
fn next_generation() -> u64 {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}

impl SectionWork {
    pub fn new(m: &Model) -> Self {
        let (solids, placed, boxes) = view3d::solids_and_extremes(m);
        let solids = view3d::PreparedSolids::Owned(solids);
        // Each element's solids lie together, in the order of the elements.
        let mut ranges: std::collections::HashMap<Id, std::ops::Range<usize>> = std::collections::HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            ranges.entry(s.owner()).and_modify(|r| r.end = i + 1).or_insert(i..i + 1);
        }
        SectionWork {
            alternate: Default::default(),
            of: GeometryKey::of(m),
            solids,
            ranges,
            placed,
            boxes,
            extent: std::sync::OnceLock::new(),
            deferred: Default::default(),
            deferred_components: 0,
            deferred_runs: 0,
            resolved: Default::default(),
            near: None,
            generation: next_generation(),
            edit: None,
        }
    }

    /// Cooperative geometry preparation. No partial work is returned.
    pub fn new_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        Self::with_joins(m, 0, cancelled)
    }

    fn for_look<'a>(
        &'a self,
        m: &Model,
        look: &Look,
        alternate: &'a mut Option<std::sync::Arc<Self>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<&'a Self> {
        if look.joins == 0 && self.of.options.is_of(m) {
            return Some(self);
        }
        let cached = self.alternate.lock().ok().and_then(|slot| {
            slot.as_ref()
                .filter(|(groups, work)| *groups == look.intersection_groups && work.of.options.is_of(m))
                .map(|(_, work)| work.clone())
        });
        let result = if let Some(work) = cached {
            work
        } else {
            let work = std::sync::Arc::new(Self::with_joins(m, look.joins, cancelled)?);
            if let Ok(mut slot) = self.alternate.lock() {
                *slot = Some((look.intersection_groups.clone(), work.clone()));
            }
            work
        };
        *alternate = Some(result);
        alternate.as_deref()
    }

    fn with_joins(m: &Model, joins: u32, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let (solids, placed, boxes) = view3d::solids_and_extremes_cancellable(m, joins, cancelled)?;
        Self::assembled_cancellable(m, view3d::PreparedSolids::Owned(solids), placed, boxes, cancelled)
    }

    /// Opt-in envelope preparation. Exact extrema are resolved only when a fitting
    /// or datum query needs them; `new` remains the full-computation oracle.
    pub fn new_deferred(m: &Model) -> Self {
        Self::new_deferred_cancellable(m, &|| false).unwrap_or_else(|| Self::new(m))
    }

    /// Cooperative [`Self::new_deferred`]. The lazy queries are cancellable too
    /// ([`section_fit_cancellable`], [`SectionOverlay::new_cancellable`]): a cancelled one
    /// leaves each component's extrema whole or unresolved, and the model's extent unset.
    pub fn new_deferred_cancellable(m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        let ((solids, placed, boxes), deferred) = view3d::solids_and_extremes_deferred(m, cancelled)?;
        let mut work = Self::assembled_cancellable(m, view3d::PreparedSolids::Owned(solids), placed, boxes, cancelled)?;
        for ((id, _), d) in work.placed.iter().zip(&deferred) {
            match m.elements.get(*id) {
                Some(Element::Component(_)) if *d => work.deferred_components += 1,
                _ if *d => work.deferred_runs += 1,
                _ => {}
            }
        }
        if work.deferred_components + work.deferred_runs > 0 {
            work.deferred = deferred.into_iter().map(|d| d.then(std::sync::OnceLock::new)).collect();
        }
        (!cancelled()).then_some(work)
    }

    pub fn preparation_stats(&self) -> PreparationStats {
        PreparationStats {
            deferred_components: self.deferred_components,
            deferred_runs: self.deferred_runs,
            resolved_components: self.resolved.load(std::sync::atomic::Ordering::Relaxed),
        }
    }

    pub(crate) fn from_prepared_cancellable(
        m: &Model,
        (solids, placed, boxes): view3d::PreparedMade,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        Self::assembled_cancellable(m, view3d::PreparedSolids::Cached(solids), placed, boxes, cancelled)
    }

    fn assembled_cancellable(
        m: &Model,
        solids: view3d::PreparedSolids,
        placed: Vec<(Id, Vec<[f64; 3]>)>,
        boxes: Vec<Option<[[f64; 3]; 2]>>,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<Self> {
        if cancelled() {
            return None;
        }
        let mut ranges: std::collections::HashMap<Id, std::ops::Range<usize>> = std::collections::HashMap::new();
        for (i, s) in solids.iter().enumerate() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            ranges.entry(s.owner()).and_modify(|r| r.end = i + 1).or_insert(i..i + 1);
        }
        Some(SectionWork {
            alternate: Default::default(),
            of: GeometryKey::of(m),
            solids,
            ranges,
            placed,
            boxes,
            extent: std::sync::OnceLock::new(),
            deferred: Default::default(),
            deferred_components: 0,
            deferred_runs: 0,
            resolved: Default::default(),
            near: None,
            generation: next_generation(),
            edit: None,
        })
    }

    /// The box of element `id`: `placed` lists elements as the model does, by id. None tells a caller nothing of where it is.
    pub fn box_of(&self, id: Id) -> Option<&[[f64; 3]; 2]> {
        let at = self.placed.binary_search_by_key(&id, |(id, _)| *id).ok()?;
        self.boxes.get(at)?.as_ref()
    }

    /// The cell of what `placed` holds at `at`, if its points are deferred.
    fn cell(&self, at: usize) -> Option<&std::sync::OnceLock<Vec<[f64; 3]>>> {
        self.deferred.get(at)?.as_ref()
    }

    fn known_points<'s>(&'s self, at: usize, points: &'s Vec<[f64; 3]>) -> Option<&'s Vec<[f64; 3]>> {
        match self.cell(at) {
            Some(cell) => cell.get(),
            None => Some(points),
        }
    }

    fn points<'s, 'm>(
        &'s self,
        m: &'m Model,
        (at, id): (usize, Id),
        points: &'s Vec<[f64; 3]>,
        components: &mut crate::component_geometry::Components<'m>,
    ) -> &'s Vec<[f64; 3]> {
        let Some(cell) = self.cell(at) else { return points };
        cell.get_or_init(|| {
            let points = m.elements.get(id).map_or_else(Vec::new, |e| view3d::lazy_points(m, id, e, components));
            self.resolved.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            points
        })
    }

    fn deferred_heights(&self, m: &Model, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
        let mut out = m.levels().iter().map(|(_, level)| level.elevation).fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        for (i, ((id, _), bounds)) in self.placed.iter().zip(&self.boxes).enumerate() {
            if i % 256 == 0 && cancelled() {
                return None;
            }
            if self.cell(i).is_none()
                && look.shows(*id)
                && let Some([lo, hi]) = bounds
            {
                out = (out.0.min(lo[2]), out.1.max(hi[2]));
            }
        }
        let mut components = crate::component_geometry::Components::new(m);
        for (at, ((id, points), bounds)) in self.placed.iter().zip(&self.boxes).enumerate() {
            if self.cell(at).is_some() && bounds.is_none_or(|[lo, hi]| lo[2] < out.0 || hi[2] > out.1) && look.shows(*id) {
                if cancelled() {
                    return None;
                }
                for p in self.points(m, (at, *id), points, &mut components) {
                    out = (out.0.min(p[2]), out.1.max(p[2]));
                }
            }
        }
        Some(if out.0 <= out.1 { out } else { (0.0, 3000.0) })
    }

    /// Whether every geometry source still belongs to the same immutable definitions.
    fn is_of(&self, m: &Model) -> bool {
        self.of.is_of(m)
    }

    /// The solids `look` shows, but the components'.
    #[cfg(any(test, feature = "oracles"))]
    fn shown<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = &'a view3d::Solid> + 'a {
        self.solids.iter().filter(|s| s.seen_in(look))
    }

    /// The lowest and highest of each element `look` shows: its box's, which are its points'.
    fn heights<'a>(&'a self, look: &'a Look) -> impl Iterator<Item = (f64, f64)> + 'a {
        self.placed.iter().zip(&self.boxes).filter(|((id, _), _)| look.shows(*id)).filter_map(|(_, b)| b.map(|[lo, hi]| (lo[2], hi[2])))
    }

    /// The least and the most of `along` (a measure linear in plan, as far along a line) over the points of every element
    /// `look` shows: of the elements whose boxes reach past what another surely reaches, their points. Of a box, `along` is
    /// the most at one of its corners, which no point inside it passes, its sums rounded as they are.
    fn along_range(
        &self,
        m: &Model,
        look: &Look,
        along: impl Fn(P2) -> f64 + Sync,
        cancelled: &(dyn Fn() -> bool + Sync),
    ) -> Option<(f64, f64)> {
        use rayon::prelude::*;
        // Each element the look shows, with how far along its box reaches; on every core, the same list.
        #[allow(clippy::type_complexity)]
        let shown: Vec<(usize, Id, &Vec<[f64; 3]>, (f64, f64))> = self
            .placed
            .par_iter()
            .zip(self.boxes.par_iter())
            .enumerate()
            .with_min_len(4096)
            .filter(|(_, ((id, _), _))| look.shows(*id))
            .map(|(i, ((id, p), b))| {
                let reach = b.map_or((f64::NEG_INFINITY, f64::INFINITY), |[lo, hi]| {
                    let xs = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(&along);
                    let (a, z) = xs.iter().fold((f64::MAX, f64::MIN), |(a, z), x| (a.min(*x), z.max(*x)));
                    // Not finite numbers: asked of its points.
                    if a.is_finite() && z.is_finite() { (a, z) } else { (f64::NEG_INFINITY, f64::INFINITY) }
                });
                (i, *id, p, reach)
            })
            .collect();
        if cancelled() {
            return None;
        }
        // What some point surely reaches: each element's first point.
        let first = |at, p| self.known_points(at, p).and_then(|p| p.first()).map(|q| along(P2(q[0], q[1]))).filter(|x| !x.is_nan());
        let (least, most) = shown
            .par_iter()
            .with_min_len(4096)
            .filter_map(|(at, _, p, _)| first(*at, p))
            .fold(|| (f64::MAX, f64::MIN), |(a, z), x| (a.min(x), z.max(x)))
            .reduce(|| (f64::MAX, f64::MIN), |(a, z), (b, y)| (a.min(b), z.max(y)));
        let mut out = (f64::MAX, f64::MIN);
        let mut components = crate::component_geometry::Components::new(m);
        for (at, id, p, (a, z)) in &shown {
            if *a <= least || *z >= most {
                if cancelled() {
                    return None;
                }
                for q in self.points(m, (*at, *id), p, &mut components) {
                    let x = along(P2(q[0], q[1]));
                    out = (out.0.min(x), out.1.max(x));
                }
            }
        }
        Some(out)
    }

    /// [`Model::model_extent`] of `m`, the model it was made of.
    /// Kept only when it is whole: a query cancelled part of the way sets nothing.
    fn extent(&self, m: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<[P2; 2]> {
        if let Some(extent) = self.extent.get() {
            return Some(*extent);
        }
        // Each box's lowest and highest corners in plan: the least and most of its points either way.
        let extent = if self.deferred.is_empty() {
            m.model_extent_of(self.boxes.iter().flatten().flat_map(|[lo, hi]| [P2(lo[0], lo[1]), P2(hi[0], hi[1])]))
        } else {
            let look = Look::default();
            let (x0, x1) = self.along_range(m, &look, |p| p.0, cancelled)?;
            let (y0, y1) = self.along_range(m, &look, |p| p.1, cancelled)?;
            m.model_extent_of([P2(x0, y0), P2(x1, y1)].into_iter().filter(|_| x0 <= x1 && y0 <= y1))
        };
        // Its twin, which tests hold it to: of every solid's corners.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            assert_eq!(extent, m.model_extent(), "the model's extent from the components' farthest points");
        }
        Some(*self.extent.get_or_init(|| extent))
    }
}

fn heights(m: &Model, w: &SectionWork, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
    let of = |solids: &mut dyn Iterator<Item = (f64, f64)>| {
        let zs = m.levels().into_iter().map(|(_, l)| l.elevation).chain(solids.flat_map(|(a, b)| [a, b]));
        let (lo, hi) = zs.fold((f64::MAX, f64::MIN), |(lo, hi), z| (lo.min(z), hi.max(z)));
        if lo <= hi { (lo, hi) } else { (0.0, 3000.0) }
    };
    let found = if w.deferred.is_empty() { of(&mut w.heights(look)) } else { w.deferred_heights(m, look, cancelled)? };
    // Its twin, which tests hold it to: of every solid the look shows.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        assert_eq!(
            found,
            of(&mut view3d::parts::for_view(m, None, look.joins, cancelled)?.iter().filter(|s| look.shows(s.owner())).map(|s| s.heights())),
            "a view's heights"
        );
    }
    Some(found)
}

/// The crop region of view `id` as it shows: a cropped plan's corners; a cropped section's or
/// elevation's line, along it, and its crop's heights. None for a view that isn't cropped, or
/// another element.
pub fn crop_region(m: &Model, id: impl Key) -> Option<[P2; 2]> {
    match m.elements.get(id)? {
        Element::Level(l) => l.crop,
        Element::PlanView(v) => v.crop,
        Element::Section(v) | Element::Elevation(v) => v.crop.map(|[bottom, top]| [P2(0.0, bottom), P2(v.start.dist(v.end), top)]),
        Element::DetailView(v) => Some(v.region),
        _ => None,
    }
}

/// The heights section or elevation `id` would crop to: all of the model's, as far as its grids
/// reach past them.
pub fn section_heights(m: &Model, id: impl Key) -> [f64; 2] {
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let (lo, hi) =
        SectionWork::with_joins(m, look.joins, &|| false).and_then(|w| heights(m, &w, &look, &|| false)).unwrap_or((0.0, 3000.0));
    [lo - GRID_PAST, hi + GRID_PAST]
}

fn grid_in_section(m: &Model, g: &Grid, extent: Option<[f64; 2]>) -> bool {
    extent.is_some() || m.grid_types.get(&g.type_name).is_none_or(|t| t.automatic_sections)
}

/// How far along its line, from its start, section or elevation `v` shows: cropped, from its start
/// to its end; else as far as anything it shows reaches (what lies beyond its line, its levels and
/// its grids), and its line.
fn span(m: &Model, w: &SectionWork, v: &Section, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
    let len = v.start.dist(v.end);
    if v.crop.is_some() {
        return Some((0.0, len));
    }
    let u = (v.end - v.start).unit();
    let along = |q: P2| (q - v.start).dot(u);
    let (least, most) = w.along_range(m, look, along, cancelled)?;
    // Nothing shown, nothing found: no reach of its own.
    let solids = [least, most].into_iter().filter(|_| least <= most);
    // Its twin, which tests hold it to: every corner of every solid the look shows, as far along the line.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        let fold = |xs: &mut dyn Iterator<Item = f64>| xs.fold((f64::MAX, f64::MIN), |(lo, hi), x| (lo.min(x), hi.max(x)));
        let every = view3d::parts::for_view(m, None, look.joins, cancelled)?;
        let all = fold(&mut every.iter().filter(|s| look.shows(s.owner())).flat_map(|s| s.corners()).map(|p| along(P2(p[0], p[1]))));
        assert_eq!((least, most), all, "how far along its line a view's solids reach");
    }
    let levels = level_spans(m, w, v, look, cancelled)?.into_iter().flat_map(|(_, a, b)| [a, b]);
    let lookup = m.lookup();
    let grids = lookup.grids().filter(|id| look.shows(*id)).filter_map(|id| match m.elements.get(id) {
        Some(Element::Grid(g)) if grid_in_section(m, g, look.over(id).and_then(|o| o.grid_extent)) => {
            geom::line_intersection(v.start, v.end, g.start, g.end).map(along)
        }
        _ => None,
    });
    Some(solids.chain(levels).chain(grids).fold((0.0, len), |(lo, hi), x| (lo.min(x), hi.max(x))))
}

/// Where level `level` ends in section or elevation `view`, along its line from its start: its near
/// end and its far one, as far as the view shows. None where it doesn't show it.
pub fn level_ends(m: &Model, level: impl Key, view: impl Key) -> Option<(f64, f64)> {
    let v = m.section_geometry(view)?;
    let (snapshot, look) = section_options::drawing(m, view);
    let m = snapshot.as_ref();
    let w = SectionWork::with_joins(m, look.joins, &|| false)?;
    let (first, last) = span(m, &w, &v, &look, &|| false)?;
    let level = m.elements.id(level)?;
    let (_, a, b) = level_spans(m, &w, &v, &look, &|| false)?.into_iter().find(|(id, ..)| *id == level)?;
    let (a, b) = (a.max(first), b.min(last));
    (a < b).then_some((a, b))
}

fn section_level_ends(
    m: &Model,
    work: &SectionWork,
    id: Id,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<std::collections::BTreeMap<Id, (f64, f64)>> {
    let Some(v) = m.section_geometry(id) else { return Some(Default::default()) };
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    let (first, last) = span(m, work, &v, &look, cancelled)?;
    let spans = level_spans(m, work, &v, &look, cancelled)?;
    Some(
        spans
            .into_iter()
            .filter_map(|(level, a, b)| {
                let (a, b) = (a.max(first), b.min(last));
                (a < b).then_some((level, (a, b)))
            })
            .collect(),
    )
}

/// The levels section or elevation `v` sees, each from how far along its line to how far: where
/// its extent lies, past its line (within its depth).
fn level_spans(m: &Model, w: &SectionWork, v: &Section, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<(Id, f64, f64)>> {
    let u = (v.end - v.start).unit();
    let past = |q: P2| (q - v.start).dot(v.looking());
    let mut spans = Vec::new();
    for (id, l) in m.levels().into_iter().filter(|(id, _)| look.shows(*id)) {
        let [lo, hi] = match l.extent {
            Some(extent) => extent,
            None => w.extent(m, cancelled)?,
        };
        let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
        let (first_past, last_past) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min(past(*q)), b.max(past(*q))));
        // It shows where the level reaches into the band: past the near clip and before the far one.
        if last_past < v.near.unwrap_or(0.0) - TOL || v.depth.is_some_and(|d| first_past > d) {
            continue;
        }
        let (a, b) = corners.iter().fold((f64::MAX, f64::MIN), |(a, b), q| (a.min((*q - v.start).dot(u)), b.max((*q - v.start).dot(u))));
        spans.push((id, a, b));
    }
    Some(spans)
}

/// The heights a section or elevation shows: its crop's, else all of the model's.
fn shown_heights(m: &Model, w: &SectionWork, v: &Section, look: &Look, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<(f64, f64)> {
    match v.crop {
        Some([bottom, top]) => Some((bottom, top)),
        None => heights(m, w, look, cancelled),
    }
}

/// The view section or elevation `id` fits into `width` x `height` px: along its line from its
/// start, and up, with room for its levels' names and its grids' bubbles, which are as big as its
/// scale makes them.
pub fn section_fit(m: &Model, id: impl Key, width: u32, height: u32) -> View {
    section_fit_with(m, &SectionWork::new(m), id, width, height)
}

/// Fit a section using work retained with the same immutable model snapshot.
pub fn section_fit_with(m: &Model, work: &SectionWork, id: impl Key, width: u32, height: u32) -> View {
    section_fit_cancellable(m, work, id, width, height, &|| false).unwrap_or_else(|| fit(&[], width, height, m.units.default_scale()))
}

/// [`section_fit_with`] on a worker: None only when cancelled, between components' extrema. What isn't a section still has
/// its empty frame.
pub fn section_fit_cancellable(
    m: &Model,
    work: &SectionWork,
    id: impl Key,
    width: u32,
    height: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<View> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_fit_cancellable(m, &fresh, id, width, height, cancelled);
    }
    if m.section_geometry(id).is_none() {
        return Some(fit(&[], width, height, m.units.default_scale()));
    }
    let [lo, hi] = section_bare(m, work, id, cancelled)?;
    let (n, names) = (scale_of(m, id), level_names(m, id));
    Some(fit_by(|scale| [lo, P2(hi.0 + f64::from(annotation_of(n, scale) * names) / scale, hi.1)], width, height, n))
}

/// What section or elevation `id` shows, along its line and up, at `scale` px per mm, its annotation `k` times the size it is
/// laid out at: from its start to its end, past its lowest and highest heights, with room past the end for the widest
/// level name.
pub fn section_extent(m: &Model, w: &SectionWork, id: impl Key, scale: f64, k: f32) -> Option<[P2; 2]> {
    let [lo, hi] = section_bare(m, w, id, &|| false)?;
    Some([lo, P2(hi.0 + f64::from(k * level_names(m, id)) / scale, hi.1)])
}

/// Section or elevation `id` along its line, past its lowest and highest heights: all it shows but the names of its levels.
/// Cropped, from its start to its end; else as far as anything it shows reaches.
fn section_bare(m: &Model, w: &SectionWork, id: impl Key, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<[P2; 2]> {
    let v = m.section_geometry(id)?;
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let w = w.for_look(m, &look, &mut alternate, cancelled)?;
    let ((lo, hi), (first, last)) = (shown_heights(m, w, &v, &look, cancelled)?, span(m, w, &v, &look, cancelled)?);
    Some([P2(first, lo - GRID_PAST), P2(last, hi + GRID_PAST)])
}

/// The room, px, the widest level name or height takes past the end of a section's line, drawn at the size it is laid out at.
fn level_names(m: &Model, id: impl Key) -> f32 {
    let scale = scale_of(m, id);
    m.levels()
        .iter()
        .map(|(_, l)| {
            let t = m.level_type(l);
            if t.symbol == crate::elevation_types::LevelSymbol::AnnotationObject
                && t.heading.object.is_some()
                && let Some(object) = m.heading_object(&t.heading)
                && let Ok(values) = m.heading_values(&t.heading, &level_values(m, l, scale), &m.level_heading_text(l))
                && let Ok(Some([lo, hi])) = crate::object::annotation::bounds(object, &values)
            {
                let width = (hi.0 - lo.0) as f32;
                let width = if object.scale_with_view { width } else { width / scale as f32 };
                let offset = t.heading.object.as_ref().map_or(0.0, |f| f.offset[0].abs()) as f32;
                return width * sheet::DENSITY as f32 + offset;
            }
            let tt = crate::elevation_types::ElevationLettering::lettering(&t);
            let width = |text: &str| {
                let layout = crate::text::layout(&tt, text, &crate::text::styles(&tt, text, false, &[]));
                label_width(&layout, text, sheet::DENSITY as f32)
            };
            let marker =
                if matches!(t.symbol, crate::elevation_types::LevelSymbol::None | crate::elevation_types::LevelSymbol::AnnotationObject) {
                    0.0
                } else {
                    t.symbol_size as f32
                };
            let text = if t.heading.label.is_some() {
                width(&m.level_heading_text(l))
            } else {
                let name = if t.show_name { width(&l.name) } else { 0.0 };
                name.max(width(&m.level_elevation_text(l)))
            };
            text + marker + t.heading.text_offset[0].abs() as f32
        })
        .fold(0.0, f32::max)
        + 12.0
}

/// The camera, and what it keeps, that show what section or elevation `id` sees through `view`.
pub fn section_camera(m: &Model, id: impl Key, view: View) -> Option<(Camera, Clip)> {
    let v = m.section_geometry(id)?;
    let (u, back) = ((v.end - v.start).unit(), v.looking() * -1.0);
    let at = v.start + u * view.cx;
    let cam = Camera {
        azimuth: back.1.atan2(back.0).to_degrees(),
        elevation: 0.0,
        scale: view.scale,
        target: [at.0, at.1, view.cy],
        width: view.width,
        height: view.height,
        lens: None,
    };
    let column = |s: f64| f64::from(view.width) / 2.0 + (s - view.cx) * view.scale;
    let row = |z: f64| f64::from(view.height) / 2.0 - (z - view.cy) * view.scale;
    let rows = v.crop.map_or((f64::NEG_INFINITY, f64::INFINITY), |[bottom, top]| (row(top), row(bottom)));
    let columns = match v.crop {
        Some(_) => (column(0.0), column(v.start.dist(v.end))),
        None => (f64::NEG_INFINITY, f64::INFINITY),
    };
    // Its band starts `near` mm past its line, the way it looks, while a clip's depth is toward the camera: `far` is measured
    // from `near`, not from the line.
    let near = v.near.unwrap_or(0.0);
    let far = v.depth.map(|d| d - near);
    Some((cam, Clip { near: -near, far, x: columns, y: rows }))
}

/// Owners under `at` in the section's rendered pixel coordinates, including those its picture occludes.
pub fn section_pick_all(m: &Model, work: &SectionWork, id: Id, pixels: View, at: (f64, f64)) -> Vec<view3d::PickCandidate> {
    let Some((cam, clip)) = section_camera(m, id, pixels) else { return Vec::new() };
    if !work.is_of(m) {
        return Vec::new();
    }
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let Some(work) = work.for_look(m, &look, &mut alternate, &|| false) else { return Vec::new() };
    let solids = (&work.solids, &work.ranges, &work.placed[..], &work.boxes[..]);
    Scene::section_pick_all(m, solids, (&cam, &clip), &look, at)
}

/// What section or elevation `id` sees past its line through `view`, in hidden line: the
/// picture its cut, levels and grids ([`section`]) go over.
pub fn section_image(m: &Model, scene: &Scene, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    let (cam, clip) = section_camera(m, id, view)?;
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let detail = scan_detail_for(m, &cam, &look);
    let fresh;
    let scene = if scene.fits(m, &look) {
        scene
    } else {
        fresh = Scene::for_look(m, &look);
        &fresh
    };
    Some(scene.cut_detailed(&cam, &clip, tints, &look, &detail))
}

/// What section or elevation `id` sees past its line through `view`, in hidden line, as [`section_image`] draws it from
/// the whole scene: drawn from a scene of only what can show in it ([`Scene::section`]), the same to the pixel.
pub fn section_picture(m: &Model, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    section_picture_in(m, &SectionWork::new(m), id, view, tints)
}

/// [`section_picture`] and the drawing over it, [`section_over`], through `view`, the picture `pixels` (its view at the
/// screen's pixels): the whole model's work done once for both.
pub fn section_picture_and_over(m: &Model, id: Id, view: View, pixels: View, tints: &[(Id, Rgb)]) -> (Option<Image>, Drawing) {
    section_picture_and_over_with(m, &SectionWork::new(m), id, view, pixels, tints)
}

/// [`section_picture_and_over`] of `work`, which a front end keeps with model `m` (made again here if it is of another).
pub fn section_picture_and_over_with(
    m: &Model,
    work: &SectionWork,
    id: Id,
    view: View,
    pixels: View,
    tints: &[(Id, Rgb)],
) -> (Option<Image>, Drawing) {
    let fresh;
    let w = if work.is_of(m) {
        work
    } else {
        fresh = SectionWork::new(m);
        &fresh
    };
    let picture = section_picture_in(m, w, id, pixels, tints);
    let drawing = section_in(m, w, id, view, annotation(m, id, view), scale_of(m, id), picture.as_ref());
    (picture, drawing)
}

/// A section picture using work retained with the supplied model snapshot.
pub fn section_picture_with(m: &Model, work: &SectionWork, id: Id, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    if work.is_of(m) { section_picture_in(m, work, id, view, tints) } else { section_picture(m, id, view, tints) }
}

/// What a section's picture was made of, kept to make the same picture again after an edit from it: the triangles of its scene,
/// and of which view, framing and state of the work.
pub struct SectionKept {
    tris: Vec<view3d::Tri>,
    id: Id,
    view: View,
    generation: u64,
    again: bool,
}

impl SectionKept {
    /// Whether its picture was made from the one before.
    pub fn again(&self) -> bool {
        self.again
    }

    /// How many triangles it holds.
    pub fn len(&self) -> usize {
        self.tris.len()
    }

    pub fn is_empty(&self) -> bool {
        self.tris.is_empty()
    }
}

/// [`section_picture_cancellable`], from `kept`, what the picture before was made of, where it is of the same view and framing
/// and `work` was brought up to date from that picture's state by one edit: of what may show where on the screen the edit is,
/// the scene made again, and the rest kept ([`view3d::SectionAgain`]). With what this picture is made of, to keep.
pub fn section_picture_kept_cancellable(
    m: &Model,
    work: &SectionWork,
    (id, view): (Id, View),
    tints: &[(Id, Rgb)],
    kept: Option<SectionKept>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<(Image, SectionKept)> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        return Some((
            section_picture_cancellable(m, work, id, view, tints, cancelled)?,
            SectionKept { tris: Vec::new(), id, view, generation: 0, again: false },
        ));
    }
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    let SceneKept { scene, cam, clip, look, again } = prepared_scene_kept(m, work, (id, view), look, kept, cancelled)?;
    let detail = scan_detail_for(m, &cam, &look);
    let image = scene.cut_detailed_cancellable((&cam, &clip), tints, &look, cancelled, &detail);
    if cancelled() {
        return None;
    }
    // Its twin, which tests hold it to: the picture of the scene made whole.
    #[cfg(any(test, feature = "oracles"))]
    #[allow(clippy::panic)]
    if crate::oracles::held() {
        let solids = (&work.solids, &work.ranges, &work.placed[..], &work.boxes[..]);
        if let Err(e) = image.same_as(&Scene::section(m, solids, &cam, &clip, &look).cut_detailed(&cam, &clip, tints, &look, &detail)) {
            panic!("a section's picture from the one before an edit isn't the picture made whole: {e}");
        }
    }
    Some((image, SectionKept { tris: scene.into_tris(), id, view, generation: work.generation, again }))
}

/// What a section's or an elevation's picture is drawn from: its scene, the camera and clip it is seen through, its look, and
/// whether the scene was made from the one before.
pub struct SceneKept {
    pub scene: Scene,
    pub cam: Camera,
    pub clip: view3d::Clip,
    pub look: Look,
    again: bool,
}

/// The scene of section `id` through `view`, from `kept` where that is of the same view and `work` was brought up to date from
/// its state by one edit ([`section_picture_kept_cancellable`]). `work` is of `m`.
pub fn section_scene_kept(
    m: &Model,
    work: &SectionWork,
    (id, view): (Id, View),
    look: Look,
    kept: Option<SectionKept>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<SceneKept> {
    let look = section_options::look(m, look);
    let snapshot = section_options::model(m, &look);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    prepared_scene_kept(m, work, (id, view), look, kept, cancelled)
}

fn prepared_scene_kept(
    m: &Model,
    work: &SectionWork,
    (id, view): (Id, View),
    look: Look,
    kept: Option<SectionKept>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<SceneKept> {
    let (cam, clip) = section_camera(m, id, view)?;
    let solids = (&work.solids, &work.ranges, &work.placed[..], &work.boxes[..]);
    let kept = kept.filter(|k| k.id == id && k.view == view);
    let (tris, again) = match (kept, &work.edit) {
        // The same state: the same scene.
        (Some(k), _) if k.generation == work.generation => (k.tris, true),
        (Some(k), Some(edit)) if edit.from == k.generation && !edit.made.contains(&id) && cam.eye().is_none() => {
            // What may show where the edit is: what lies before or behind it, looking along the camera, a pixel's room to spare.
            let (back, ..) = cam.axes();
            let room = 2.0 / view.scale.max(1e-9) + 1.0;
            match work.along(&edit.regions, back, room) {
                Some(candidates) => {
                    let again = view3d::SectionAgain { old: k.tris, regions: &edit.regions, made: &edit.made, candidates: &candidates };
                    (Scene::section_tris(m, solids, (&cam, &clip, &look), Some(again), cancelled)?, true)
                }
                None => (Scene::section_tris(m, solids, (&cam, &clip, &look), None, cancelled)?, false),
            }
        }
        _ => (Scene::section_tris(m, solids, (&cam, &clip, &look), None, cancelled)?, false),
    };
    let scene = Scene::section_of(m, tris, cancelled)?;
    Some(SceneKept { scene, cam, clip, look, again })
}

/// A section or an elevation as a card draws it, at every framing: its scene through the section's fitted view, turned about
/// that view's target to look along the model's x axis ([`view3d::card_view`]), as the card's mesh; the scene, and each
/// element's faces, which a picture read back from the card picks and selects by. Made once for a state of the model; a pan
/// or a zoom draws it again through [`SectionCard::through`].
pub struct SectionCard {
    pub mesh: std::sync::Arc<view3d::gpu::Mesh>,
    pub scene: std::sync::Arc<Scene>,
    pub faces: std::sync::Arc<view3d::CardFaces>,
    pub look: Look,
    pivot: view3d::P3,
}

impl SectionCard {
    /// The camera and the box the card draws section `id` through at `view`: the same picture as the processor's there.
    pub fn through(&self, m: &Model, id: Id, view: View) -> Option<(Camera, (view3d::P3, view3d::P3))> {
        let (cam, clip) = section_camera(m, id, view)?;
        Some(view3d::card_view(&cam, &clip, self.pivot))
    }
}

/// The side, px, of the view a section's card is made through: its fitted view, which shows all it does.
const CARD_FIT: u32 = 1024;

/// What a card draws section `id`'s pictures from, at every framing ([`SectionCard`]); none when cancelled.
pub fn section_card_cancellable(m: &Model, work: &SectionWork, id: Id, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<SectionCard> {
    // shortcut: no card where a scan's index is open, its points being read for each framing, which the processor's picture does;
    // stream the nodes into the section's card if its pans on the processor are too slow.
    if cancelled() || m.clouds.values().any(|c| c.indexed().is_some()) {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_card_cancellable(m, &fresh, id, cancelled);
    }
    let fit = section_fit_cancellable(m, work, id, CARD_FIT, CARD_FIT, cancelled)?;
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    let SceneKept { scene, cam, look, .. } = prepared_scene_kept(m, work, (id, fit), look, None, cancelled)?;
    let pivot = cam.target;
    let scene = scene.turned(pivot, -cam.azimuth);
    if cancelled() {
        return None;
    }
    let look = look.in_hidden_line();
    let mut mesh = view3d::gpu::Mesh::new_cancellable(&scene, &look, cancelled).ok()??;
    // A section's picture draws its edges and nothing else of what a 3D view's display adds.
    mesh.display = view3d::DisplayOptions::default();
    let faces = view3d::CardFaces::of(&scene);
    Some(SectionCard { mesh: std::sync::Arc::new(mesh), scene: std::sync::Arc::new(scene), faces: std::sync::Arc::new(faces), look, pivot })
}

/// Render on a worker, checking cancellation between geometry/raster chunks.
/// `work` must belong to this exact immutable model snapshot.
pub fn section_picture_cancellable(
    m: &Model,
    work: &SectionWork,
    id: Id,
    view: View,
    tints: &[(Id, Rgb)],
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Image> {
    if cancelled() {
        return None;
    }
    if !work.is_of(m) {
        let fresh = SectionWork::new_cancellable(m, cancelled)?;
        return section_picture_cancellable(m, &fresh, id, view, tints, cancelled);
    }
    let (cam, clip) = section_camera(m, id, view)?;
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    let scene = Scene::section_cancellable(m, (&work.solids, &work.ranges, &work.placed, &work.boxes), &cam, &clip, &look, cancelled)?;
    let detail = scan_detail_for(m, &cam, &look);
    let image = scene.cut_detailed_cancellable((&cam, &clip), tints, &look, cancelled, &detail);
    (!cancelled()).then_some(image)
}

/// [`section_picture`], of `w`'s solids and points.
pub(crate) fn section_picture_in(m: &Model, w: &SectionWork, id: impl Key, view: View, tints: &[(Id, Rgb)]) -> Option<Image> {
    let (cam, clip) = section_camera(m, id, view)?;
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let detail = scan_detail_for(m, &cam, &look);
    let mut alternate = None;
    let w = w.for_look(m, &look, &mut alternate, &|| false)?;
    let picture =
        Scene::section(m, (&w.solids, &w.ranges, &w.placed, &w.boxes), &cam, &clip, &look).cut_detailed(&cam, &clip, tints, &look, &detail);
    // Its twin, which tests hold it to: the picture of the whole scene.
    #[cfg(any(test, feature = "oracles"))]
    #[allow(clippy::panic)]
    if crate::oracles::held()
        && let Err(e) = picture.same_as(&Scene::for_look(m, &look).cut_detailed(&cam, &clip, tints, &look, &detail))
    {
        panic!("a section's picture from what can show in it isn't the whole scene's: {e}");
    }
    Some(picture)
}

/// What section or elevation `id` draws over its picture through `view`: where its line cuts
/// the solids, in poché; its levels, named past its end; the grids it crosses; its notes and spot
/// elevations; and its name. Cropped, only what lies between its crop's heights.
pub fn section(m: &Model, id: impl Key, view: View) -> Drawing {
    section_with(m, &SectionWork::new(m), id, view)
}

/// [`section`] from work retained with the same immutable model snapshot.
pub fn section_with(m: &Model, work: &SectionWork, id: impl Key, view: View) -> Drawing {
    section_in(m, work, id, view, annotation(m, id, view), scale_of(m, id), None)
}

/// [`section`], over `picture`, which [`section_image`] drew (at `view`'s size or a multiple of it): what its regions keep of
/// the picture's ink comes from there, instead of from a picture drawn again, which costs as much as the picture does.
pub fn section_over(m: &Model, id: impl Key, view: View, picture: &Image) -> Drawing {
    section_in(m, &SectionWork::new(m), id, view, annotation(m, id, view), scale_of(m, id), Some(picture))
}

/// Section or elevation `id` as `section` draws it, its annotation `k` times the size it is laid out at: a sheet's, at
/// paper size. Its pens are the line weights' at the scale `k` and `view` make, a viewport's.
pub fn section_at(m: &Model, id: impl Key, view: View, k: f32) -> Drawing {
    section_in(m, &SectionWork::new(m), id, view, k, f64::from(k) * sheet::DENSITY / view.scale, None)
}

/// [`section_at`], over `picture` as [`section_over`] is.
pub fn section_at_over(m: &Model, id: impl Key, view: View, k: f32, picture: &Image) -> Drawing {
    section_at_over_in(m, &SectionWork::new(m), id, view, k, picture)
}

/// [`section_at_over`], of `w`'s solids and points.
pub(crate) fn section_at_over_in(m: &Model, w: &SectionWork, id: impl Key, view: View, k: f32, picture: &Image) -> Drawing {
    section_in(m, w, id, view, k, f64::from(k) * sheet::DENSITY / view.scale, Some(picture))
}

/// The model cut and datums for one immutable snapshot and framing. Repainting
/// view annotations/region ink reads this base without constructing or cutting solids.
/// Keep it with the exact model snapshot supplied to `new`.
pub struct SectionOverlay {
    id: Id,
    base: Drawing,
    levels: std::collections::BTreeMap<Id, (f64, f64)>,
}

/// A non-masking region must be able to reproduce the picture's ink on the CPU.
pub fn needs_section_ink(m: &Model, id: Id) -> bool {
    regions::wanted(m, id)
}

impl SectionOverlay {
    pub fn new(m: &Model, work: &SectionWork, id: Id, view: View) -> Self {
        if !work.is_of(m) {
            return Self::new(m, &SectionWork::new(m), id, view);
        }
        Self {
            id,
            base: section_base(m, work, id, view, annotation(m, id, view), scale_of(m, id)),
            levels: section_level_ends(m, work, id, &|| false).unwrap_or_default(),
        }
    }

    /// Cached datum endpoints for lightweight grips; never rebuild geometry on hover/selection.
    pub fn levels(&self) -> &std::collections::BTreeMap<Id, (f64, f64)> {
        &self.levels
    }

    pub fn new_cancellable(m: &Model, work: &SectionWork, id: Id, view: View, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Self> {
        if !work.is_of(m) {
            let fresh = SectionWork::new_cancellable(m, cancelled)?;
            return Self::new_cancellable(m, &fresh, id, view, cancelled);
        }
        let base = section_base_cancellable(m, work, id, view, annotation(m, id, view), scale_of(m, id), cancelled)?;
        if cancelled() {
            return None;
        }
        let levels = section_level_ends(m, work, id, cancelled)?;
        (!cancelled()).then_some(Self { id, base, levels })
    }

    pub fn draw(&self, m: &Model, picture: Option<&Image>) -> Drawing {
        self.draw_cancellable(m, picture, &|| false).unwrap_or_else(|| Drawing::new(self.base.view))
    }

    pub fn draw_cancellable(&self, m: &Model, picture: Option<&Image>, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Drawing> {
        if cancelled() {
            return None;
        }
        let b = &self.base;
        let mut d = Drawing {
            rounded_print_origin: b.rounded_print_origin,
            dimension_labels: b.dimension_labels.clone(),
            view: b.view,
            prims: b.prims.clone(),
            owners: b.owners.clone(),
            parts: b.parts.clone(),
            pens: b.pens.clone(),
            subs: b.subs.clone(),
            regions: regions::Layers::new(b.regions.end(), Some(self.id)),
            notes: b.notes.clone(),
            weights: b.weights,
            owner: None,
            part: b.part,
            sub: None,
            k: b.k,
            paper: b.paper,
            detail: b.detail,
            pattern_styles: b.pattern_styles.clone(),
            on_top: b.on_top.clone(),
            apertures: b.apertures.clone(),
            opening_nodes: b.opening_nodes.clone(),
            window_bound: b.window_bound,
            pictured: b.pictured,
            grid: std::sync::OnceLock::new(),
            stages: Vec::new(),
            drawers: Vec::new(),
            stage: 0,
            drawer: None,
        };
        if let Some(image) = picture {
            d.picture(m, self.id, image);
        }
        section_finish_cancellable(m, self.id, d, cancelled)
    }
}

/// [`section_at`], its pens the line weights' at 1 : `n`.
/// Whether `look` hides some of the layers of element `id`, a wall: then it is drawn as the others.
fn hides_layers_of(m: &Model, look: &Look, id: Id) -> bool {
    look.hides_layers() && m.wall(id).is_some_and(|w| m.type_layers("wall", &w.type_name).iter().any(|l| look.hides_layer(l.function)))
}

/// The lines between a wall's layers `look` draws: those between two layers it shows, and a butt's seam where it shows them all.
fn shown_interfaces<'a>(geometry: &'a walls::LayerGeometry, layers: &'a [Layer], look: &'a Look) -> impl Iterator<Item = &'a [P2]> + 'a {
    let shown = move |k: usize| layers.get(k).is_none_or(|l| !look.hides_layer(l.function));
    let all = (0..layers.len()).all(shown);
    geometry
        .interfaces()
        .enumerate()
        .filter(move |(i, _)| if *i + 1 < layers.len() { shown(*i) && shown(i + 1) } else { all })
        .map(|(_, l)| l)
}

fn section_in(m: &Model, work: &SectionWork, id: impl Key, view: View, k: f32, n: f64, picture: Option<&Image>) -> Drawing {
    let mut d = section_base(m, work, id, view, k, n);
    let Some(id) = m.elements.id(id) else { return d };
    if let Some(image) = picture {
        d.picture(m, id, image);
    }
    section_finish(m, id, d)
}

fn section_base(m: &Model, work: &SectionWork, id: impl Key, view: View, k: f32, n: f64) -> Drawing {
    section_base_cancellable(m, work, id, view, k, n, &|| false).unwrap_or_else(|| Drawing::new(view))
}

fn section_base_cancellable(
    m: &Model,
    work: &SectionWork,
    id: impl Key,
    view: View,
    k: f32,
    n: f64,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Option<Drawing> {
    if cancelled() {
        return None;
    }
    let mut d = Drawing::new(view);
    (d.k, d.paper, d.detail, d.weights) = (k, paper_of(n, view.scale), detail_of(m, id), m.line_weights().at(n));
    let Some(v) = m.section_geometry(id) else { return Some(d) };
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let mut alternate = None;
    let work = work.for_look(m, &look, &mut alternate, cancelled)?;
    d.pattern_styles = look.pattern_styles().into();
    // With a near clip the plane on the line is cut away too: nothing is cut at it, in poché or otherwise (the price of
    // seeing a band past it, ТЗ-029.1).
    let cut_at_line = v.near.unwrap_or(0.0) <= TOL;
    let u = (v.end - v.start).unit();
    let (first, last) = span(m, work, &v, &look, cancelled)?;
    // Each element's cut pieces, filled as one so where they meet (a roof's slopes at its ridge)
    // leaves no seam.
    let mut cuts: std::collections::BTreeMap<Id, Vec<junctions::Cut>> = std::collections::BTreeMap::new();
    // A framed floor's or roof's members where the line cuts them: filled with the rest, patterned in their own material.
    let mut joists: std::collections::BTreeMap<Id, Vec<Vec<P2>>> = std::collections::BTreeMap::new();
    #[cfg(any(test, feature = "oracles"))]
    let solids: Vec<&view3d::Solid> = work.shown(&look).filter(|_| crate::oracles::held()).collect();
    d.part(Part::Cut);
    // A bar lies inside the concrete it reinforces, so its cuts are dots over that poché, not pieces of it.
    let mut dots: Vec<(Id, Vec<P2>)> = Vec::new();
    // Each framing member cut, outlined on its own: members of one material never run together into one piece.
    let mut members: Vec<(Id, Vec<P2>)> = Vec::new();
    // A mass is outlined where the line cuts it, below, not filled.
    // What lies all on one side of the line's upright plane is cut by none of it, whatever it is made of.
    let side = |q: P2| (q - v.start).dot(u.perp());
    #[cfg(any(test, feature = "oracles"))]
    let one_side = |id: Id| {
        work.box_of(id).is_some_and(|[lo, hi]| {
            let s = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(side);
            s.iter().all(|x| *x > 1e-3) || s.iter().all(|x| *x < -1e-3)
        })
    };
    // Its twin, which tests hold it to: what is left out cuts nothing.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        for s in solids.iter().filter(|s| one_side(s.owner())) {
            if cancelled() {
                return None;
            }
            assert!(s.cuts(v.start + u * first, u, last - first).is_empty(), "{} is cut by a line it lies all on one side of", s.owner());
        }
    }
    // The solids of what the line's plane may cross, element by element, as they are in the work: the box asked first, then
    // what it is.
    let all_one_side = |lo: &[f64; 3], hi: &[f64; 3]| {
        let s = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])].map(side);
        s.iter().all(|x| *x > 1e-3) || s.iter().all(|x| *x < -1e-3)
    };
    let crossed = |at: usize| work.boxes.get(at).copied().flatten().is_none_or(|[lo, hi]| !all_one_side(&lo, &hi));
    let mut near: Vec<&view3d::Solid> = Vec::new();
    for (at, (id, _)) in work.placed.iter().enumerate() {
        if !crossed(at) {
            continue;
        }
        near.extend(work.ranges.get(id).into_iter().flat_map(|r| work.solids.in_range(r.clone())).filter(|s| s.seen_in(&look)));
    }
    // What a morph shows may be its skin in parts: its bodies are cut in its place.
    let bodies: Vec<view3d::Solid> = work
        .placed
        .iter()
        .enumerate()
        .filter(|(at, (id, _))| m.morph(*id).is_some() && crossed(*at) && look.shows(*id))
        .flat_map(|(_, (id, _))| view3d::morph_bodies(m, *id))
        .collect();
    near.extend(&bodies);
    // A wall with layers of a function the view hides (Walls > Finish) is cut as its other layers: its solids split into theirs.
    let split: Vec<view3d::Solid> = near
        .iter()
        .filter(|s| hides_layers_of(m, &look, s.owner()))
        .flat_map(|s| view3d::layered_with(m, (*s).clone()))
        .map(|(s, _)| s)
        .collect();
    let near: Vec<&view3d::Solid> = near.into_iter().filter(|s| !hides_layers_of(m, &look, s.owner())).chain(split.iter()).collect();
    // Walls that meet others there are cut in their layers, each as the priorities of the materials leave it, in both walls.
    let met =
        if cut_at_line && d.detail != Detail::Coarse { joined_walls(m, work, (&v, u), (first, last), &look) } else { Default::default() };
    for (id, rings) in &met {
        let flush = |(_, ring): &(usize, Vec<P2>)| junctions::Cut { owner: *id, source: None, pane: 0, flush: true, ring: ring.clone() };
        cuts.entry(*id).or_default().extend(rings.iter().map(flush));
    }
    // An object's form whose Visibility Settings keep it out of this view's cut isn't cut (F8).
    for s in near
        .iter()
        .filter(|s| cut_at_line && !matches!(m.elements.get(s.owner()), Some(Element::Mass(_))) && look.forms_show(s.vis(), true))
        .filter(|s| !met.contains_key(&s.owner()))
    {
        if cancelled() {
            return None;
        }
        let bar = matches!(m.elements.get(s.owner()), Some(Element::Rebar(_)));
        let member = crate::object::visibility::framing(s.vis()) == Some(true);
        let joist = member && matches!(m.elements.get(s.owner()), Some(Element::Floor(_) | Element::Roof(_)));
        // Cut from where the view begins, then back along the line from its start.
        for ring in s.cuts(v.start + u * first, u, last - first) {
            let ring: Vec<P2> = ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
            if joist {
                joists.entry(s.owner()).or_default().push(ring.clone());
            }
            if member {
                members.push((s.owner(), ring.clone()));
            }
            if bar {
                dots.push((s.owner(), ring));
            } else {
                // A shell's layers are cut one by one, and drawn as one: which is which is told by its source.
                let source = s.layer().map(|k| (k, None));
                cuts.entry(s.owner()).or_default().push(junctions::Cut { owner: s.owner(), source, pane: s.pane(), flush: false, ring });
            }
        }
    }
    // The round runs not made yet, and the components a section cuts (the work holds none of theirs): only those whose
    // boxes the line's plane crosses.
    let mut lazy = crate::component_geometry::Components::new(m);
    let cut_component = |e: &Element| match e {
        Element::Component(c) => m.objects.get(&c.object).is_some_and(crate::object::ObjectDefinition::cuts_in_views),
        _ => false,
    };
    for (at, (id, _)) in work.placed.iter().enumerate() {
        if !crate::oracles::held() && !crossed(at) {
            continue;
        }
        if !look.shows(*id) {
            continue;
        }
        let Some(e) = m.elements.get(*id).filter(|e| (e.run().is_some() && work.cell(at).is_some()) || cut_component(e)) else {
            continue;
        };
        if !cut_at_line {
            continue;
        }
        if cancelled() {
            return None;
        }
        for s in view3d::lazy_solids(m, *id, e, &mut lazy).into_iter().filter(|s| look.forms_show(s.vis(), true)) {
            let rings = s.cuts(v.start + u * first, u, last - first);
            // Its twin, which tests hold it to: what is left out cuts nothing.
            #[cfg(any(test, feature = "oracles"))]
            if crate::oracles::held() {
                assert!(!one_side(*id) || rings.is_empty(), "{id} is cut by a line it lies all on one side of");
            }
            for ring in rings {
                let ring = ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
                cuts.entry(*id).or_default().push(junctions::Cut { owner: *id, source: None, pane: 0, flush: false, ring });
            }
        }
    }
    let section = junctions::resolve(m, &look, m.pen_set(id), cuts.into_values().flatten(), 1.0 / d.view.scale);
    let mut cuts = std::collections::BTreeMap::<Id, Vec<Vec<P2>>>::new();
    let mut skins = std::collections::BTreeMap::<Id, Vec<(usize, Vec<P2>)>>::new();
    for (owner, layer, ring) in section.pieces {
        if let Some(k) = layer {
            skins.entry(owner).or_default().push((k, ring.clone()));
        }
        cuts.entry(owner).or_default().push(ring);
    }
    // Poché, then the edge of what is cut over it: joined walls show their union, as in plan, filled
    // as one first so no seam shows where pieces meet.
    d.owner = None;
    let mut unions: Vec<(Rgb, Vec<Vec<P2>>)> = Vec::new();
    for (owner, rings) in &cuts {
        if cancelled() {
            return None;
        }
        let color = look.cut_fill(*owner, POCHE);
        match unions.iter_mut().find(|(c, _)| *c == color) {
            Some((_, all)) => all.extend(rings.iter().cloned()),
            None => unions.push((color, rings.clone())),
        }
    }
    for (color, rings) in unions {
        if cancelled() {
            return None;
        }
        d.fill(&rings, color);
    }
    for (owner, rings) in &cuts {
        if cancelled() {
            return None;
        }
        d.owner = Some(*owner);
        if pattern_style(&d, true).is_some() {
            d.fill(rings, PAPER);
            override_patterns(&mut d, m, rings, true, (P2(0.0, 0.0), 0.0));
        } else {
            d.fill(rings, POCHE);
        }
    }
    for (owner, runs) in section.edges {
        if cancelled() {
            return None;
        }
        d.owner = Some(owner);
        for run in runs {
            ink_cut(&mut d, &run);
        }
    }
    for (owner, ring) in dots {
        if cancelled() {
            return None;
        }
        d.owner = Some(owner);
        d.fill(std::slice::from_ref(&ring), INK);
        ink_cut(&mut d, &ring);
    }
    // A compound wall's layers where the line cuts it: each its material's cut pattern, between where
    // the line crosses its boundaries; a thin line up each boundary between two, as high as the wall
    // stands there, around its openings.
    let lookup = m.lookup();
    for (wall, w) in section_walls(m, &lookup, &v, first, last) {
        if cancelled() {
            return None;
        }
        if !cut_at_line {
            continue;
        }
        let layers = m.type_layers("wall", &w.type_name);
        if layers.is_empty() || !look.shows(wall) || d.detail == Detail::Coarse {
            continue;
        }
        d.owner = Some(wall);
        if let Some(rings) = met.get(&wall) {
            let layers = crate::surround::layers(m, wall);
            for (k, ring) in rings {
                let (Some(layer), [x0, _, x1, _]) = (layers.get(*k), geom::ring_box(ring, 0.0)) else { continue };
                let room = (x1 - x0).max(layer.thickness) * d.view.scale;
                cut_layer(&mut d, m, layer, ring, P2(1.0, 0.0), room);
            }
            if !look.no_dividers.contains(&wall) {
                d.part(Part::Pattern);
                for line in joined_lines(m, wall, &met) {
                    d.line(&line, Pen::PROJECTION, INK, false);
                }
                d.part(Part::Cut);
            }
            continue;
        }
        // A slanted wall's layers lean across the section with it.
        if w.slant != 0.0 && w.slant.is_finite() {
            let cut = cuts.get(&wall).map_or(&[][..], Vec::as_slice);
            leaning_layers(&mut d, m, (wall, w), layers, (v.start, u), cut, &look);
            continue;
        }
        let geometry = walls::layer_geometry(m, wall, None);
        let intervals = if geometry.joined() {
            // At a butt the core and its neighbouring finish can end at different stations.
            // A section can also run lengthwise into the return and cross only its cap.
            (0..layers.len()).map(|k| view3d::crossings(&geometry.band(k), v.start, u)).collect::<Vec<_>>()
        } else {
            let crossings: Vec<Vec<f64>> = geometry
                .lines
                .iter()
                .map(|line| {
                    let mut xs: Vec<f64> = line
                        .windows(2)
                        .filter_map(|seg| {
                            let &[p, q] = seg else { return None };
                            let x = geom::line_intersection(v.start, v.end, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)?;
                            Some((x - v.start).dot(u))
                        })
                        .collect();
                    xs.sort_by(f64::total_cmp);
                    xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                    xs
                })
                .collect();
            crossings
                .windows(2)
                .map(|pair| {
                    let (a, b) = (&pair[0], &pair[1]);
                    if a.len() == b.len() { a.iter().copied().zip(b.iter().copied()).collect() } else { Vec::new() }
                })
                .collect()
        };
        // A framed wall's members are cut in the framing type's material, where it names one.
        let framed = m.wall_framing(w).filter(|_| !look.unframed()).and_then(|_| crate::framing::structure(m, w)).map(|(k, _)| k);
        let timber = framed.and(crate::framing::material(m, w));
        for (k, (layer, spans)) in layers.iter().zip(intervals).enumerate() {
            if look.hides_layer(layer.function) {
                continue;
            }
            let own;
            let layer = match timber.filter(|_| framed == Some(k)) {
                Some(material) => {
                    own = Layer { material: material.to_string(), ..layer.clone() };
                    &own
                }
                None => layer,
            };
            for (s0, s1) in spans {
                let (s0, s1) = (s0.min(s1).max(first), s0.max(s1).min(last));
                for r in cuts.get(&wall).into_iter().flatten() {
                    let part = geom::clip(&geom::clip(r, |q| q.0 - s0), |q| s1 - q.0);
                    if part.len() >= 3 {
                        let room = (s1 - s0) * d.view.scale;
                        cut_layer(&mut d, m, layer, &part, P2(1.0, 0.0), room);
                    }
                }
            }
        }
        for line in shown_interfaces(&geometry, layers, &look).filter(|_| !look.no_dividers.contains(&wall)) {
            for seg in line.windows(2) {
                let &[p, q] = seg else { continue };
                let Some(x) = geom::line_intersection(v.start, v.end, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6) else {
                    continue;
                };
                let along = (x - v.start).dot(u);
                if !(first..=last).contains(&along) {
                    continue;
                }
                // A butt interface can lie on the body edge; test either side of that edge.
                let n = (q - p).unit().perp() * 1e-6;
                let own: Vec<&view3d::Solid> = work
                    .solids
                    .in_range(work.ranges.get(&wall).cloned().unwrap_or(0..0))
                    .filter(|s| s.owner() == wall && (s.over(x) || geometry.joined() && (s.over(x + n) || s.over(x - n))))
                    .collect();
                // Where a door's or a window's voids cut the wall there, up the wall's cut alone, round their shape.
                let spans: Vec<(f64, f64)> = if own.iter().any(|s| matches!(s, view3d::Solid::Mesh { .. })) {
                    let rings = cuts.get(&wall).into_iter().flatten();
                    rings.flat_map(|r| view3d::crossings(r, P2(along, 0.0), P2(0.0, 1.0))).collect()
                } else {
                    own.iter().map(|s| s.z_at(x)).collect()
                };
                for (z0, z1) in spans {
                    d.part(Part::Pattern);
                    d.line(&[P2(along, z0), P2(along, z1)], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
            }
        }
    }
    let coarse = d.detail == Detail::Coarse;
    for (owner, rings) in skins.iter().filter(|_| !coarse) {
        if let Some(Element::Shell(s)) = m.elements.get(*owner) {
            d.owner = Some(*owner);
            shells::layers(&mut d, m, s, rings);
        }
    }
    // A sill in its material, as a wall's core is.
    for s in near.iter().filter(|s| cut_at_line && !coarse && s.pane() >= crate::surround::SILL && look.shows(s.owner())) {
        let Some(layer) = m.elements.get(s.owner()).and_then(|e| crate::surround::sill_layer(m, e, s.pane())) else { continue };
        d.owner = Some(s.owner());
        for ring in s.cuts(v.start + u * first, u, last - first) {
            let ring: Vec<P2> = ring.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
            let room = layer.thickness * d.view.scale;
            cut_layer(&mut d, m, &layer, &ring, P2(1.0, 0.0), room);
            // Its pattern's paper covers half its outline.
            ink_cut(&mut d, &ring.iter().chain(ring.first()).copied().collect::<Vec<_>>());
        }
    }
    for (owner, rings) in cuts.iter().filter(|_| !coarse) {
        if let Some(s) = m.morph(*owner) {
            d.owner = Some(*owner);
            morphs::material(&mut d, m, s, rings);
        }
    }
    // Each layer of a compound floor, roof or ceiling it cuts: its material's cut pattern, a thin
    // line between each two, parallel to its faces.
    for (&owner, rings) in cuts.iter().filter(|_| !coarse) {
        if cancelled() {
            return None;
        }
        // A framed floor's: its members in their material, and its other pieces' layers where they lie.
        if let Some(Element::Floor(f)) = m.elements.get(owner)
            && m.floor_framing(f).is_some()
            && let Some((k, _)) = crate::framing::floor::framed(m, f)
        {
            let layers = m.type_layers("floor", &f.type_name);
            let z = crate::framing::floor::heights(m, f);
            let members = joists.get(&owner).map_or(&[][..], Vec::as_slice);
            d.owner = Some(owner);
            for r in rings {
                let Some([a0, b0, _, _]) = quad(r) else { continue };
                let joist = members.contains(r);
                let (lo, hi) = r.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.1), hi.max(q.1)));
                // A thin line along a member's top where layers lie over it, as between two layers.
                if joist && z.first().is_some_and(|top| hi < top - 1e-6) {
                    d.part(Part::Pattern);
                    d.line(&[P2(a0.0, hi), P2(b0.0, hi)], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
                for (j, layer) in layers.iter().enumerate() {
                    let (Some(&top), Some(&bottom)) = (z.get(j), z.get(j + 1)) else { continue };
                    let (z0, z1) = (bottom.max(lo), top.min(hi));
                    if (joist && j != k) || z1 - z0 <= 1e-6 {
                        continue;
                    }
                    let own;
                    let layer = match crate::framing::floor::material(m, f).filter(|_| joist) {
                        Some(material) => {
                            own = Layer { material: material.to_string(), ..layer.clone() };
                            &own
                        }
                        None => layer,
                    };
                    let (x0, x1) = (a0.0, b0.0);
                    let room = (z1 - z0).min(x1 - x0) * d.view.scale;
                    cut_layer(&mut d, m, layer, &[P2(x0, z0), P2(x1, z0), P2(x1, z1), P2(x0, z1)], P2(1.0, 0.0), room);
                    // A thin line over each layer under the piece's top.
                    if !joist && z1 < hi - 1e-6 {
                        d.part(Part::Pattern);
                        d.line(&[P2(x0, z1), P2(x1, z1)], Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
            continue;
        }
        // A framed roof's: its members in their material, and its other pieces' layers between the planes they lie between
        // over the slope each piece is of.
        if let Some(Element::Roof(r)) = m.elements.get(owner)
            && m.roof_framing(r).is_some()
            && let Some((k, _)) = crate::framing::roof::framed(m, r)
        {
            let layers = m.type_layers("roof", &r.type_name);
            let shares = crate::framing::roof::shares(m, r);
            let members = joists.get(&owner).map_or(&[][..], Vec::as_slice);
            let pieces = m.roof_prisms(r);
            let plan = |along: f64| v.start + u * along;
            d.owner = Some(owner);
            for ring in rings {
                let member = members.contains(ring);
                let (lo, hi) = ring.iter().fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), q| (lo.min(q.0), hi.max(q.0)));
                if hi - lo <= 1e-6 {
                    continue;
                }
                let c = geom::centroid(ring);
                // The slab piece it is cut from: over its middle, its height between that one's underside and top.
                let Some((_, under, top)) = pieces.iter().find(|(p, under, top)| {
                    let q = plan(c.0);
                    geom::contains(p, q) && c.1 >= under.at(q) - 1e-3 && c.1 <= top.at(q) + 1e-3
                }) else {
                    continue;
                };
                let rise = top.at(plan(c.0)) - under.at(plan(c.0));
                let dir = P2(1.0, under.g.dot(u)).unit();
                for (j, layer) in layers.iter().enumerate() {
                    if member && j != k {
                        continue;
                    }
                    let (Some(&t), Some(&b)) = (shares.get(j), shares.get(j + 1)) else { continue };
                    let part = if member {
                        ring.clone()
                    } else {
                        let low = geom::clip(ring, |q| q.1 - (under.at(plan(q.0)) + rise * b));
                        geom::clip(&low, |q| under.at(plan(q.0)) + rise * t - q.1)
                    };
                    if part.len() < 3 || geom::area(&part).abs() < 1e-6 {
                        continue;
                    }
                    let own;
                    let layer = match crate::framing::roof::material(m, r).filter(|_| member) {
                        Some(material) => {
                            own = Layer { material: material.to_string(), ..layer.clone() };
                            &own
                        }
                        None => layer,
                    };
                    let room = (rise * (t - b) * dir.0).min(hi - lo) * d.view.scale;
                    cut_layer(&mut d, m, layer, &part, dir, room);
                    // A thin line along the top of each piece under the roof's top, as between two layers.
                    let line_top = if member {
                        let (a0, a1) = (lo, hi);
                        let z = |a: f64| part.iter().filter(|q| (q.0 - a).abs() < 1e-6).map(|q| q.1).fold(f64::NEG_INFINITY, f64::max);
                        (j > 0).then(|| [P2(a0, z(a0)), P2(a1, z(a1))])
                    } else {
                        let edge = part.iter().filter(|q| (q.1 - (under.at(plan(q.0)) + rise * t)).abs() < 1e-6).map(|q| q.0);
                        let (a0, a1) = edge.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), a| (lo.min(a), hi.max(a)));
                        let at = |a: f64| P2(a, under.at(plan(a)) + rise * t);
                        (j > 0 && a1 - a0 > 1e-6).then(|| [at(a0), at(a1)])
                    };
                    if let Some(line) = line_top.filter(|l| l.iter().all(|q| q.1.is_finite())) {
                        d.part(Part::Pattern);
                        d.line(&line, Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
            continue;
        }
        let layers = match m.elements.get(owner) {
            Some(Element::Floor(f)) => m.type_layers("floor", &f.type_name),
            Some(Element::Roof(r)) => m.type_layers("roof", &r.type_name),
            Some(Element::Ceiling(c)) => m.type_layers("ceiling", &c.type_name),
            _ => continue,
        };
        let total: f64 = layers.iter().map(|l| l.thickness).sum();
        if total <= 0.0 {
            continue;
        }
        // A shaped floor's or roof's over a level underside: the layers above its variable one from the top, those below it
        // from the bottom, the variable one between; any other's in proportion to their thicknesses.
        let variable = m.variable_under(owner);
        d.owner = Some(owner);
        // A floor's piece a wall's layers, a column or a beam left less than the whole depth of: each layer what it still has there.
        let parted = match m.elements.get(owner) {
            Some(Element::Floor(f)) if f.shape.is_empty() && f.upward_cuts.is_empty() => {
                Some((m.floor_top(f), m.floor_depth(f), walls::slab_layers::depths(m, f)))
            }
            _ => None,
        };
        if let Some((top, depth, bands)) = &parted {
            let surface = |along: f64| top.at(v.start + u * along);
            let whole = |[a0, b0, b1, a1]: [P2; 4]| {
                let on = |q: P2, z: f64| (q.1 - z).abs() < 1e-3;
                on(a1, surface(a1.0)) && on(b1, surface(b1.0)) && on(a0, surface(a0.0) - depth) && on(b0, surface(b0.0) - depth)
            };
            if !rings.iter().all(|r| quad(r).is_some_and(whole)) {
                let dir = P2(1.0, top.g.dot(u)).unit();
                for &(k, from, to) in bands {
                    let Some(layer) = layers.get(k) else { continue };
                    let under = |depth: f64| move |along: f64| surface(along) - depth;
                    let room = layer.thickness * d.view.scale;
                    for part in band_parts(rings, from.map(under), to.map(under)) {
                        cut_layer(&mut d, m, layer, &part, dir, room);
                    }
                    // A line between two layers, only where a piece goes on over it.
                    let Some(from) = from else { continue };
                    for r in rings {
                        let over = geom::clip(r, |q| q.1 - (surface(q.0) - from));
                        if over.len() < 3 || geom::area(&over).abs() <= 1e-3 || !r.iter().any(|q| q.1 < surface(q.0) - from - 1e-3) {
                            continue;
                        }
                        let on = over.iter().filter(|q| (q.1 - (surface(q.0) - from)).abs() < 1e-6).map(|q| q.0);
                        let (a, b) = on.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), s| (a.min(s), b.max(s)));
                        if b - a > 1e-6 {
                            d.part(Part::Pattern);
                            d.line(&[P2(a, surface(a) - from), P2(b, surface(b) - from)], Pen::PROJECTION, INK, false);
                            d.part(Part::Cut);
                        }
                    }
                }
                continue;
            }
        }
        for r in rings {
            let Some([a0, b0, b1, a1]) = quad(r) else { continue };
            // Where each layer starts down from the top at each end.
            let down = |top: P2, bottom: P2| {
                let depth = top.1 - bottom.1;
                crate::model::Variable::bounds(variable, layers, depth)
                    .into_iter()
                    .map(|x| if depth.abs() > 1e-9 { top + (bottom - top) * (x / depth) } else { top })
                    .collect::<Vec<P2>>()
            };
            let (at_a, at_b) = (down(a1, a0), down(b1, b0));
            for (k, layer) in layers.iter().enumerate() {
                let (Some(&p), Some(&q), Some(&p2), Some(&q2)) = (at_a.get(k), at_b.get(k), at_a.get(k + 1), at_b.get(k + 1)) else {
                    continue;
                };
                let room = (p.1 - p2.1).abs().min((q.1 - q2.1).abs()) * d.view.scale;
                cut_layer(&mut d, m, layer, &[p2, q2, q, p], (q - p).unit(), room);
                if k > 0 {
                    d.part(Part::Pattern);
                    d.line(&[p, q], Pen::PROJECTION, INK, false);
                    d.part(Part::Cut);
                }
            }
        }
    }
    for (mid, e) in lookup.rare("mass").filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))) {
        if cancelled() {
            return None;
        }
        if !cut_at_line {
            continue;
        }
        let Element::Mass(ms) = e else { continue };
        let (z0, z1) = m.span(ms.level, ms.base_offset, ms.top_level, ms.height);
        d.owner = Some(mid);
        // Lofted, where the line cuts its skin.
        if ms.lofted() {
            for line in
                massing::section_lines(&massing::tris(&ms.footprint(), &ms.top_ring(), (z0, z1)), v.start + u * first, u, last - first)
            {
                let line: Vec<P2> = line.into_iter().map(|q| P2(q.0 + first, q.1)).collect();
                d.dashed(&line, BY_CATEGORY, MASS, false);
            }
            continue;
        }
        for (s0, s1) in view3d::crossings(&ms.boundary, v.start, u) {
            let (a, b) = (s0.max(first), s1.min(last));
            if b - a > 1e-6 {
                d.dashed(&[P2(a, z0), P2(b, z0), P2(b, z1), P2(a, z1)], BY_CATEGORY, MASS, true);
            }
        }
    }
    // Each framing member cut, outlined over the layers' patterns: members of one material never run together.
    for (owner, ring) in &members {
        if cancelled() {
            return None;
        }
        d.owner = Some(*owner);
        d.sub(Some("framing"));
        d.line(ring, Pen::PROJECTION, INK, true);
        d.sub(None);
    }
    d.owner = None;
    d.part(Part::Projection);
    let (lo, hi) = shown_heights(m, work, &v, &look, cancelled)?;
    if v.crop.is_some() {
        let (a, b) = (d.view.px(P2(first, hi)), d.view.px(P2(last, lo)));
        d.crop(a, b, |_| false);
    }
    d.model_under_regions(m.elements.id(id));
    // Each level over as much of its extent as the view sees, named past its end.
    for (level, from, to) in level_spans(m, work, &v, &look, cancelled)? {
        if cancelled() {
            return None;
        }
        let (from, to) = (from.max(first), to.min(last));
        let Some(l) = m.level(level).filter(|l| from < to && ((lo..=hi).contains(&l.elevation) || v.crop.is_none())) else { continue };
        d.owner = Some(level);
        let (a, b) = (d.view.px(P2(from, l.elevation)), d.view.px(P2(to, l.elevation)));
        let dash = d.note_dash(&[12.0, 4.0]);
        d.stroke(vec![a, b], Pen::PROJECTION, INK, dash, false);
        let t = m.level_type(l);
        if t.symbol == crate::elevation_types::LevelSymbol::AnnotationObject && t.heading.object.is_some() {
            let view = Some(m.guid(id));
            let owner = level_values(m, l, scale_of(m, id));
            if heading_object(&mut d, m, &t.heading, &owner, &m.level_heading_text(l), P2(to, l.elevation), 0.0, view, false) {
                continue;
            }
        }
        level_marker(&mut d, b, &t);
        let past = 8.0 + if t.symbol == crate::elevation_types::LevelSymbol::None { 0.0 } else { t.symbol_size as f32 };
        let k = d.px(sheet::DENSITY as f32);
        let gap = d.px(0.6 * sheet::DENSITY as f32);
        let tt = crate::elevation_types::ElevationLettering::lettering(&t);
        let (ox, oy) = (d.px(t.heading.text_offset[0] as f32), d.px(t.heading.text_offset[1] as f32));
        let mut label = |text: &str, above: bool| {
            let layout = crate::text::layout(&tt, text, &crate::text::styles(&tt, text, false, &[]));
            let w = label_width(&layout, text, k);
            let h = layout.size as f32 * k;
            // The lines stand clear of the level line by their own height, so a bigger type never reaches the other line.
            let y = if above { b.1 - gap - h / 2.0 } else { b.1 + gap + h / 2.0 };
            let at = (b.0 + d.px(past) + w / 2.0 + ox, y + oy);
            draw_label(&mut d, &layout, text, at, tt.color, k);
        };
        if t.heading.label.is_some() {
            label(&m.level_heading_text(l), false);
        } else {
            if t.show_name {
                label(&l.name, true);
            }
            let elevation = m.level_elevation_text(l);
            label(&elevation, false);
        }
        drop(label);
    }
    // Grids running into what it sees: across its line, reaching into its band (past its near clip, within its depth).
    let past = |q: P2| (q - v.start).dot(v.looking());
    for (grid_id, e) in lookup.grids().filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))) {
        if cancelled() {
            return None;
        }
        let extent = look.over(grid_id).and_then(|o| o.grid_extent);
        if let Element::Grid(g) = e
            && grid_in_section(m, g, extent)
            && let Some(x) = geom::line_intersection(v.start, v.end, g.start, g.end)
            && past(g.start).max(past(g.end)) >= v.near.unwrap_or(0.0) - TOL
            && v.depth.is_none_or(|far| past(g.start).min(past(g.end)) <= far)
            && (first..=last).contains(&(x - v.start).dot(u))
        {
            let along = (x - v.start).dot(u);
            d.owner = Some(grid_id);
            // On a scope box, it stands from the box's bottom to its top; else past every level.
            let [start, end] = extent.unwrap_or_else(|| match g.scope_box.and_then(|b| m.elements.get(b)) {
                Some(Element::ScopeBox(b)) => [b.bottom, b.top],
                _ => [lo - GRID_PAST, hi + GRID_PAST],
            });
            grid(&mut d, m, g, P2(along, start), P2(along, end), Some(m.guid(id)));
        }
    }
    // Scope boxes its line crosses, where it is in their band: each as far along as its line runs inside, between its heights.
    for box_id in m.rare(crate::scope_box::CATEGORY) {
        let Some(Element::ScopeBox(b)) = m.elements.get(box_id).filter(|_| look.shows(box_id)) else { continue };
        let Some((t0, t1)) = b.chord(v.start, v.end) else { continue };
        if !b.drawn_in(Some(m.guid(id)), true) {
            continue;
        }
        d.owner = Some(box_id);
        let dash = d.note_dash(&SCOPE_BOX_DASH);
        let ring = [P2(t0, b.bottom), P2(t1, b.bottom), P2(t1, b.top), P2(t0, b.top)];
        let px: Vec<(f32, f32)> = ring.iter().map(|p| d.view.px(*p)).collect();
        d.stroke(px, Pen::FINE, SCOPE_BOX, dash, true);
    }
    // Reference planes square to it (Revit's rule: their normal across the way it looks), their trace dashed green over
    // the whole frame and named at its end; one it looks straight at, or askew, has none.
    let look3 = v.looking();
    let mut lettered = Lettered::default();
    let (corner_a, corner_b) = (d.view.mm((0.0, 0.0)), d.view.mm((d.view.width as f32, d.view.height as f32)));
    let (lo_v, hi_v) =
        (P2(corner_a.0.min(corner_b.0), corner_a.1.min(corner_b.1)), P2(corner_a.0.max(corner_b.0), corner_a.1.max(corner_b.1)));
    for plane_id in m.rare("refplane") {
        if cancelled() {
            return None;
        }
        let Some(Element::RefPlane(rp)) = m.elements.get(plane_id).filter(|_| look.shows(plane_id)) else { continue };
        let n = rp.frame().z;
        if (n[0] * look3.0 + n[1] * look3.1).abs() > 1e-6 {
            continue;
        }
        // n·p = n·start over the view's (along, up): a·s + b·z = c.
        let (a, b) = (n[0] * u.0 + n[1] * u.1, n[2]);
        let c = n[0] * (rp.start[0] - v.start.0) + n[1] * (rp.start[1] - v.start.1) + n[2] * rp.start[2];
        let k = a * a + b * b;
        if k < 1e-12 {
            continue;
        }
        let foot = P2(a * c / k, b * c / k);
        let along = P2(-b, a) * (1.0 / k.sqrt());
        let far = 1e7;
        if let Some((p, q)) = clip(foot - along * far, foot + along * far, lo_v, hi_v) {
            // Drawn from its lower or left end, so the name sits at the top or the right.
            let (p, q) = if (q.1 - p.1).abs() > (q.0 - p.0).abs() {
                if q.1 < p.1 { (q, p) } else { (p, q) }
            } else if q.0 < p.0 {
                (q, p)
            } else {
                (p, q)
            };
            d.owner = Some(plane_id);
            let (pa, pb) = (d.view.px(p), d.view.px(q));
            d.stroke(vec![pa, pb], Pen::FINE, REFERENCE_PLANE, Some(vec![10.0, 5.0]), false);
            lettered.traces.push((plane_id, pa, pb));
        }
    }
    // Their names once every trace is known, in the order they were drawn: each inside the frame, by the end it reaches
    // (the trace runs to the frame's edge); crowded there, by the other end, inside the frame too, or beside the trace.
    for (plane_id, pa, pb) in lettered.traces.clone() {
        let Some(Element::RefPlane(rp)) = m.elements.get(plane_id) else { continue };
        d.owner = Some(plane_id);
        let len = (pb.0 - pa.0).hypot(pb.1 - pa.1).max(1e-3);
        let dir = ((pb.0 - pa.0) / len, (pb.1 - pa.1) / len);
        let h = d.px(10.0);
        let room = ((font::width(&rp.name, h) + d.px(16.0)) * dir.0.abs() + (h + d.px(16.0)) * dir.1.abs()).min(len / 2.0);
        let short = (pb.0 - dir.0 * room, pb.1 - dir.1 * room);
        let short_a = (pa.0 + dir.0 * room, pa.1 + dir.1 * room);
        plane_name_px(&mut d, [(pa, short), (pb, short_a)], &rp.name, &mut lettered);
    }
    d.owner = None;
    cut_traces(&mut d, &lettered.boxes);
    if cancelled() {
        return None;
    }
    Some(d)
}

/// A reference plane's name, lettered beyond its end `b` (from `a`), in model points; by its other end, or beside its line,
/// where a name lettered before is in the way ([`plane_name_px`]).
fn plane_name(d: &mut Drawing, a: P2, b: P2, name: &str, lettered: &mut Lettered) {
    let (pa, pb) = (d.view.px(a), d.view.px(b));
    plane_name_px(d, [(pa, pb), (pb, pa)], name, lettered);
}

/// An object's reference lines over a drawing of one of its views (F4), each from one end to the other in the view's
/// millimetres: solid, in the reference planes' green and the thinnest pen, thinner than a plane's dashed trace, as Revit
/// draws them. One seen end on (shorter than a pixel) has nothing to draw. They are owned by nothing: not picked.
pub(crate) fn reference_lines(d: &mut Drawing, lines: &[(P2, P2)]) {
    d.own(None);
    d.part(Part::Projection);
    for &(a, b) in lines {
        let (pa, pb) = (d.view.px(a), d.view.px(b));
        if (pb.0 - pa.0).hypot(pb.1 - pa.1) >= 1.0 {
            d.stroke(vec![pa, pb], Pen::HAIRLINE, REFERENCE_PLANE, None, false);
        }
    }
}

/// What a drawing's reference-plane names are placed among: the boxes the names lettered so far take up, in pixels
/// (`[left, top, right, bottom]`), and every plane's trace it draws, each with its plane, in pixels.
#[derive(Default)]
struct Lettered {
    boxes: Vec<[f32; 4]>,
    traces: Vec<Trace>,
    /// What else a name keeps off, which cuts no trace: the elevation marks.
    marks: Vec<[f32; 4]>,
    /// Of `boxes`, the names lettered on their own trace (beyond an end, or slid in along it), which a plan cuts it under.
    on_trace: Vec<[f32; 4]>,
    /// The lines a name keeps off as it keeps off a mark: a plan's forms' outlines, in pixels.
    lines: Vec<((f32, f32), (f32, f32))>,
}

/// A reference plane's trace in a drawing: the plane, and its ends in pixels.
type Trace = (Id, (f32, f32), (f32, f32));

/// How many steps along its trace a crowded reference plane's name is tried at, beside it, by each end and on each side.
const NAME_STEPS: usize = 3;

/// How many steps in along its trace a reference plane's name is slid from beyond an end an elevation mark stands at.
const SLIDE_STEPS: usize = 8;

/// A reference plane's name, in the planes' green, lettered just beyond the end of its trace (pixels): `ends[0]` the end it
/// goes by alone, `ends[1]` the other, each as (from, to), lettered beyond `to`. Where it would overlap a name `lettered`
/// before, as two planes close together would have them, it goes beyond the other end; crowded there too, it goes beside
/// its trace, its box a hair off the line just inside an end: by the first end, on one side then the other, then by the
/// other end, then a name's extent and a gap further in, [`NAME_STEPS`] times. The first place clear of the other names and
/// of the other planes' traces inside the picture is taken (else the first clear of the names inside it, else the first
/// clear of them; else where it goes alone). Where a trace runs on under a name (its own beyond its end, in an elevation
/// whose traces reach the frame), [`cut_traces`] stops it short of the name. So a name always touches its own plane's line, never stands
/// where it could be read as another's, and a plane alone is named as it always was.
fn plane_name_px(d: &mut Drawing, ends: [((f32, f32), (f32, f32)); 2], name: &str, lettered: &mut Lettered) {
    if name.is_empty() {
        return;
    }
    let h = d.px(10.0);
    let w = font::width(name, h);
    let (gap, hair) = (d.px(6.0), d.px(2.0));
    let axes = |e: usize| {
        let (a, b) = ends[e];
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
        (b, ((b.0 - a.0) / len, (b.1 - a.1) / len))
    };
    let boxed = |at: (f32, f32)| (at, [at.0 - w / 2.0, at.1 - h / 2.0, at.0 + w / 2.0, at.1 + h / 2.0]);
    // Beyond each end, along the trace: for an upright trace, its half height is enough.
    let beyond = |e: usize| {
        let (b, dir) = axes(e);
        let reach = (w / 2.0 + gap) * dir.0.abs() + (h / 2.0 + gap) * dir.1.abs();
        boxed((b.0 + dir.0 * reach, b.1 + dir.1 * reach))
    };
    // Beside the trace by end `e`, on `side` (1 or -1), `n` steps in from it.
    let beside = |e: usize, side: f32, n: usize| {
        let (b, dir) = axes(e);
        let across = (-dir.1 * side, dir.0 * side);
        let along = (w / 2.0) * dir.0.abs() + (h / 2.0) * dir.1.abs();
        let off = (w / 2.0) * across.0.abs() + (h / 2.0) * across.1.abs() + hair;
        let back = along + (2.0 * along + gap) * n as f32;
        boxed((b.0 - dir.0 * back + across.0 * off, b.1 - dir.1 * back + across.1 * off))
    };
    // On the trace by end `e`, slid `n` steps back along it from beyond the end (in from an elevation mark beyond it);
    // the trace is cut under it, as beyond its end.
    let slid = |e: usize, n: usize| {
        let ((at, _), dir) = (beyond(e), axes(e).1);
        let step = (w / 4.0 + gap) * dir.0.abs() + (h / 2.0 + gap) * dir.1.abs();
        boxed((at.0 - dir.0 * step * n as f32, at.1 - dir.1 * step * n as f32))
    };
    let marked = |r: &[f32; 4]| lettered.marks.iter().any(|o| !(r[2] <= o[0] || o[2] <= r[0] || r[3] <= o[1] || o[3] <= r[1]));
    // Slid no further in than its trace is long.
    let slides = |e: usize| {
        let (a, b) = ends[e];
        let (len, dir) = ((b.0 - a.0).hypot(b.1 - a.1), axes(e).1);
        let step = (w / 4.0 + gap) * dir.0.abs() + (h / 2.0 + gap) * dir.1.abs();
        (1..=SLIDE_STEPS).take_while(move |n| step * *n as f32 <= len)
    };
    let mut places = vec![beyond(0)];
    // Only a mark in the way beyond the end: in from it along the trace, before the other end.
    if marked(&beyond(0).1) {
        places.extend(slides(0).map(|n| slid(0, n)));
    }
    places.push(beyond(1));
    if marked(&beyond(1).1) {
        places.extend(slides(1).map(|n| slid(1, n)));
    }
    // Those so far are on the trace, or beyond its end; the rest, beside it.
    let on = places.len();
    for n in 0..NAME_STEPS {
        for e in 0..2 {
            places.extend([beside(e, 1.0, n), beside(e, -1.0, n)]);
        }
    }
    let clear = |r: &[f32; 4]| {
        lettered.boxes.iter().chain(&lettered.marks).all(|o| r[2] <= o[0] || o[2] <= r[0] || r[3] <= o[1] || o[3] <= r[1])
            && !lettered.lines.iter().any(|(a, b)| clips(*a, *b, (r[0], r[1]), (r[2], r[3])))
    };
    // Moved, a name also keeps off every other plane's trace, so it can't be read as that one's.
    let own = d.owner;
    let apart =
        |r: &[f32; 4]| clear(r) && !lettered.traces.iter().any(|(id, a, b)| Some(*id) != own && clips(*a, *b, (r[0], r[1]), (r[2], r[3])));
    let (width, height) = (d.view.width as f32, d.view.height as f32);
    let inside = |r: &[f32; 4]| r[0] >= 0.0 && r[1] >= 0.0 && r[2] <= width && r[3] <= height;
    let (k, (at, r)) = if clear(&places[0].1) {
        (0, places[0])
    } else {
        let find = |ok: &dyn Fn(&[f32; 4]) -> bool| places.iter().position(|(_, r)| ok(r));
        let k = find(&|r| apart(r) && inside(r)).or_else(|| find(&|r| clear(r) && inside(r))).or_else(|| find(&|r| clear(r))).unwrap_or(0);
        (k, places[k])
    };
    lettered.boxes.push(r);
    if k < on {
        lettered.on_trace.push(r);
    }
    d.text(name, at, h, REFERENCE_PLANE);
}

/// Every reference plane's trace of `d` cut where a name `lettered` lies on it, a gap round the name: a trace stops short of
/// its own name, as Revit's runs up to it, and passes under no other plane's.
fn cut_traces(d: &mut Drawing, names: &[[f32; 4]]) {
    if names.is_empty() {
        return;
    }
    // A gap round the name, however small the view letters it.
    let gap = d.px(3.0).max(4.0);
    let boxes: Vec<[f32; 4]> = names.iter().map(|r| [r[0] - gap, r[1] - gap, r[2] + gap, r[3] + gap]).collect();
    d.mark();
    d.subs.resize(d.prims.len(), None);
    let mut next = 0;
    while next < d.prims.len() {
        let i = next;
        next += 1;
        let Prim::Line { pts, dash: Some(_), color, .. } = &d.prims[i] else { continue };
        if *color != REFERENCE_PLANE || pts.len() != 2 || d.parts.get(i) == Some(&Part::Text) {
            continue;
        }
        let (a, b) = (pts[0], pts[1]);
        // The parts of the line, 0 to 1 along it, inside each box.
        let mut out: Vec<(f32, f32)> = Vec::new();
        for r in &boxes {
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let (mut t0, mut t1) = (0.0f32, 1.0f32);
            let mut hit = true;
            for (p, q) in [(-dx, a.0 - r[0]), (dx, r[2] - a.0), (-dy, a.1 - r[1]), (dy, r[3] - a.1)] {
                if p == 0.0 {
                    if q < 0.0 {
                        hit = false;
                    }
                } else if p < 0.0 {
                    t0 = t0.max(q / p);
                } else {
                    t1 = t1.min(q / p);
                }
            }
            if hit && t0 < t1 {
                out.push((t0, t1));
            }
        }
        if out.is_empty() {
            continue;
        }
        out.sort_by(|x, y| x.0.total_cmp(&y.0));
        let mut keep: Vec<(f32, f32)> = Vec::new();
        let mut from = 0.0f32;
        for (t0, t1) in out {
            if t0 > from {
                keep.push((from, t0));
            }
            from = from.max(t1);
        }
        if from < 1.0 {
            keep.push((from, 1.0));
        }
        let at = |t: f32| (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
        // A stub left between a name and the frame's edge goes too: the trace ends at its name.
        let least = d.px(16.0).max(12.0);
        let mut pieces =
            keep.into_iter().filter(|(t0, t1)| (t1 - t0) * (b.0 - a.0).hypot(b.1 - a.1) > least).map(|(t0, t1)| vec![at(t0), at(t1)]);
        let Some(first) = pieces.next() else { continue };
        let rest: Vec<Vec<(f32, f32)>> = pieces.collect();
        let template = d.prims[i].clone();
        if let Prim::Line { pts, .. } = &mut d.prims[i] {
            *pts = first;
        }
        let (owner, part, pen, sub, stage, drawer) = (d.owners[i], d.parts[i], d.pens[i], d.subs[i], d.stages[i], d.drawers[i]);
        for piece in rest {
            let Prim::Line { width, color, dash, closed, .. } = template.clone() else { continue };
            d.prims.insert(next, Prim::Line { pts: piece, width, color, dash, closed });
            d.owners.insert(next, owner);
            d.parts.insert(next, part);
            d.pens.insert(next, pen);
            d.subs.insert(next, sub);
            d.stages.insert(next, stage);
            d.drawers.insert(next, drawer);
            next += 1;
        }
    }
}

fn section_finish(m: &Model, id: Id, d: Drawing) -> Drawing {
    let view = d.view;
    section_finish_cancellable(m, id, d, &|| false).unwrap_or_else(|| Drawing::new(view))
}

fn section_finish_cancellable(m: &Model, id: Id, mut d: Drawing, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Drawing> {
    if cancelled() {
        return None;
    }
    let Some(v) = m.section_geometry(id) else { return Some(d) };
    let (snapshot, look) = section_options::drawing(m, id);
    let m = snapshot.as_ref();
    let (lookup, view) = (m.lookup(), d.view);
    // A detail of a section keeps its annotation in its parent's coordinates: its own view starts where its region does,
    // so what is drawn in it moves back by that much.
    let shift = match m.elements.get(id) {
        Some(Element::DetailView(dv)) => dv.region[0].0,
        _ => 0.0,
    };
    d.view.cx += shift;
    // What is drawn in it, from what points at it: its regions, notes, details and spot elevations.
    let own: Vec<(Id, &Element)> =
        lookup.referrers(&m.guid(id)).filter(|id| look.shows(*id)).filter_map(|id| Some((id, m.elements.get(id)?))).collect();
    let model_end = d.prims.len();
    // Filled regions over the model, under the annotation.
    for &(nid, e) in &own {
        if cancelled() {
            return None;
        }
        if let Element::FilledRegion(r) = e
            && m.same(r.view, id)
        {
            d.owner = Some(nid);
            filled_region(&mut d, m, r);
        }
    }
    for &(nid, e) in &own {
        if cancelled() {
            return None;
        }
        d.owner = Some(nid);
        match e {
            Element::Text(n) if m.same(n.view, id) => note(&mut d, m, n),
            Element::Annotation(a) if m.same(a.view, id) => annotation_symbol(&mut d, m, a, false),
            Element::Table(t) if m.same(t.view, id) => table::draw(&mut d, m, t),
            Element::Dimension(dm) if dm.view.is_some_and(|v| m.same(v, id)) => dimension(&mut d, m, dm, m.dimension_format(id)),
            Element::DetailLine(l) if m.same(l.view, id) => detail_line(&mut d, m, l),
            Element::RepeatingDetail(r) if m.same(r.view, id) => detail_members(&mut d, m, &crate::groups::repeats(m, r)),
            // Its callouts' boundaries and marks, in the section or elevation they are fragments of.
            Element::DetailView(dv) if m.same(dv.parent, id) => {
                detail_boundary(&mut d, dv);
                detail_mark(&mut d, dv);
            }
            // A spot slope reads a plan's floor or roof; a section has none to show.
            Element::Spot(sp) if m.same(sp.view, id) && !sp.slope && sp.projection.is_none() => {
                let z = m.spot_value(sp).unwrap_or(sp.at.1);
                let anchor = P2(sp.at.0, z);
                let at = d.view.px(anchor);
                spot_mark(&mut d, m, sp, at, anchor);
            }
            _ => {}
        }
    }
    // The model's own marks are in the detail's coordinates, not its parent's.
    d.view.cx -= shift;
    if m.section(id).is_some()
        && let Some((cam, _)) = section_camera(m, id, d.view)
    {
        let mm = f64::from(d.paper_density());
        crate::dims3d::draw_projected(m, id, &cam.projector(), &look, mm, &mut d);
        d.own(None);
    }
    // Site's three points, where the view's graphics show them: along the line from its start, and up.
    let graphics = crate::graphics::graphics_of(m, id).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    let u = (v.end - v.start).unit();
    origin_marks(&mut d, m, |c| !graphics.hides(c), |q: [f64; 3]| Some(P2((P2(q[0], q[1]) - v.start).dot(u), q[2])));
    d.owner = None;
    d.by_category(|o, sub| style_of(m, o, sub));
    crate::graphics::dress(&look, &mut d);
    d.weigh(|o| annotates(m, o));
    d.apply_set(m, m.pen_set(id), false);
    d.apply_graphics(m, m.guid(id));
    d.stack_projection(m, model_end);
    let at = (24.0 + font::width(&v.name, 16.0) / 2.0, view.height as f32 - 26.0);
    d.text_turned(&v.name, at, 16.0, 0.0, INK);
    (!cancelled()).then_some(d)
}

/// Section or elevation `id` through `view`, as a PNG: its picture, and its drawing over it.
pub fn section_png(m: &Model, id: impl Key, view: View) -> Result<Vec<u8>, String> {
    section_png_noted(m, id, view).map(|(png, _)| png)
}

/// [`section_png`], and what its drawing could not draw as asked ([`Drawing::notes`]).
pub fn section_png_noted(m: &Model, id: impl Key, view: View) -> Result<(Vec<u8>, Vec<String>), String> {
    let w = SectionWork::new(m);
    let image = section_picture_in(m, &w, id, view, &[]).ok_or_else(|| format!("{id} is not a section or an elevation"))?;
    let size = tiny_skia::IntSize::from_wh(image.width, image.height).ok_or("the image size is out of range")?;
    let drawing = section_in(m, &w, id, view, annotation(m, id, view), scale_of(m, id), Some(&image));
    let mut pm = Pixmap::from_vec(image.rgba, size).ok_or("the image size is out of range")?;
    paint(&mut pm, &drawing, Transform::identity(), None);
    Ok((pm.encode_png().map_err(|e| e.to_string())?, drawing.notes))
}

/// The plan of `level` as `view` shows it: what a canvas that pans and zooms draws.
pub fn draw(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan(m, level, view, false, annotation(m, level, view), scale_of(m, level), false)
}

/// [`draw`] of what may show near `view`: the elements whose boxes in plan meet what it shows grown by its own size each way
/// (and [`NEAR_SLACK`]), and every one of no box (rooms, annotation, the kinds a project has few of). Within that the drawing
/// is the whole plan's, so a view moved by less than its size still shows the plan; farther, nothing. The window draws this:
/// a tower's storey zoomed in on a room drew every one of its ten thousand elements at each edit.
pub fn draw_near(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan_near(m, level, view, false, annotation(m, level, view), scale_of(m, level), false, near_box(&view))
}

/// [`draw_near`], or [`draw_ceiling_near`] where `ceiling`, drawn again from `kept`, the draw of the same view before, where it can:
/// what an edit changed drawn again, and what is near it or points at it, the rest kept. The same drawing either makes, primitive
/// for primitive; and what to draw the next from. A tower's storey edited where all of it shows drew its seventy thousand
/// primitives again at each edit.
pub fn draw_near_kept(
    m: &std::sync::Arc<Model>,
    level: impl Key,
    view: View,
    ceiling: bool,
    kept: Option<PlanKept>,
) -> (Drawing, PlanKept) {
    draw_kept_region(m, level, view, ceiling, kept, near_box(&view), false)
}

/// The canvas at Zoom to Fit needs the whole floor anyway. Do not discard
/// distant candidates or run the proximity test on each object: the same
/// completed drawing will supply the set of selectable IDs for the floor.
pub fn draw_fitted_kept(
    m: &std::sync::Arc<Model>,
    level: impl Key,
    view: View,
    ceiling: bool,
    kept: Option<PlanKept>,
) -> (Drawing, PlanKept) {
    draw_kept_region(m, level, view, ceiling, kept, None, false)
}

/// Interactive display only. Image primitives may refer to a shared texture
/// level. Their geometry and full sources are independent of that level.
pub fn draw_canvas_kept(
    m: &std::sync::Arc<Model>,
    level: impl Key,
    view: View,
    ceiling: bool,
    kept: Option<PlanKept>,
    entire: bool,
) -> (Drawing, PlanKept) {
    draw_kept_region(m, level, view, ceiling, kept, if entire { None } else { near_box(&view) }, true)
}

fn draw_kept_region(
    m: &std::sync::Arc<Model>,
    level: impl Key,
    view: View,
    ceiling: bool,
    kept: Option<PlanKept>,
    near: Option<[f64; 4]>,
    canvas: bool,
) -> (Drawing, PlanKept) {
    let how = again::How {
        key: m.guid(level),
        view,
        up: ceiling,
        k: annotation(m, level, view),
        n: scale_of(m, level),
        titled: false,
        near,
        canvas,
    };
    again::draw_kept(m, how, kept)
}

/// [`draw_ceiling`] of what may show near `view`, as [`draw_near`].
pub fn draw_ceiling_near(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan_near(m, level, view, true, annotation(m, level, view), scale_of(m, level), false, near_box(&view))
}

/// How far past its box an element may draw in a plan, mm: a door's swing, a mitre, a symbol past its form.
const NEAR_SLACK: f64 = 3000.0;

/// What `view` shows in plan, grown by its own size each way and [`NEAR_SLACK`]; none where it isn't finite.
fn near_box(view: &View) -> Option<[f64; 4]> {
    let (w, h) = (view.width as f32, view.height as f32);
    let corners = [view.mm((0.0, 0.0)), view.mm((w, 0.0)), view.mm((0.0, h)), view.mm((w, h))];
    let lo = corners.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
    let hi = corners.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
    let (gx, gy) = (hi.0 - lo.0 + NEAR_SLACK, hi.1 - lo.1 + NEAR_SLACK);
    let b = [lo.0 - gx, lo.1 - gy, hi.0 + gx, hi.1 + gy];
    b.iter().all(|v| v.is_finite()).then_some(b)
}

/// Those of `elements` whose boxes in plan meet `near` ([`plan_box`]), and those of no box, in order; all of them, none.
/// Each asked on its own, on every core.
fn near_only<'a>(m: &Model, elements: Vec<(Id, &'a Element)>, near: Option<[f64; 4]>) -> Vec<(Id, &'a Element)> {
    use rayon::prelude::*;
    let Some(b) = near else { return elements };
    let meets = |x: [f64; 4]| x[0] <= b[2] && b[0] <= x[2] && x[1] <= b[3] && b[1] <= x[3];
    // A component of no parameters of its own has its type's box, placed: found once for each type, not for each one.
    let mut types: Vec<(&str, &str)> = elements
        .iter()
        .filter_map(|(_, e)| match e {
            Element::Component(c) if c.params.is_empty() && c.adaptive.is_none() => Some((c.object.as_str(), c.type_name.as_str())),
            _ => None,
        })
        .collect();
    types.sort_unstable();
    types.dedup();
    let local: std::collections::HashMap<(&str, &str), Option<[crate::view3d::P3; 2]>> = types
        .into_par_iter()
        .map(|(object, type_name)| {
            let still = m.objects.get(object).is_some_and(|f| f.adaptive.is_none());
            let found = still.then(|| m.component_box(object, type_name, &Default::default())).flatten();
            ((object, type_name), found)
        })
        .collect();
    let of = |id: Id, e: &Element| match e {
        Element::Component(c) if c.params.is_empty() && c.adaptive.is_none() => {
            match local.get(&(c.object.as_str(), c.type_name.as_str())).copied().flatten().map(|b| crate::bounds::place_component(m, c, b))
            {
                Some(crate::bounds::Bounds::Box([lo, hi])) => {
                    Some([lo[0], lo[1], hi[0], hi[1]]).filter(|b| b.iter().all(|v| v.is_finite()))
                }
                _ => None,
            }
        }
        _ => plan_box(m, id, e),
    };
    elements.into_par_iter().filter(|(id, e)| of(*id, e).is_none_or(meets)).collect()
}

/// The box an element takes in plan, `[x0, y0, x1, y1]`, before what [`NEAR_SLACK`] allows: a wall's location line and
/// thickness, a door's or window's wall's, a floor's, ceiling's or roof's outline, a column's, run's or component's box;
/// none for the rest, which a plan near a view draws whatever it is.
fn plan_box(m: &Model, id: Id, e: &Element) -> Option<[f64; 4]> {
    let of_wall = |w: &crate::model::Wall| {
        let [lo, hi] = w.axis().extent();
        let t = m.thickness(w).abs();
        [lo.0.min(hi.0) - t, lo.1.min(hi.1) - t, lo.0.max(hi.0) + t, lo.1.max(hi.1) + t]
    };
    let of_ring = |ring: &[P2]| {
        let first = ring.first()?;
        Some(ring.iter().fold([first.0, first.1, first.0, first.1], |b, p| [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)]))
    };
    let b = match e {
        Element::Wall(w) => Some(of_wall(w)),
        Element::Door(o) | Element::Window(o) => m.wall(o.host).map(of_wall),
        Element::Floor(f) => of_ring(&f.boundary),
        Element::Ceiling(c) => of_ring(&c.boundary),
        Element::Roof(r) => of_ring(&r.boundary),
        // A tag stands at its host's anchor and its own offset from it; its lettering past that is the slack's.
        Element::Tag(t) => m.anchor(t.host).map(|at| {
            let to = at + t.offset;
            [at.0.min(to.0), at.1.min(to.1), at.0.max(to.0), at.1.max(to.1)]
        }),
        _ if e.column().is_some() || e.run().is_some() || matches!(e, Element::Component(_)) => match crate::bounds::primitive(m, id) {
            crate::bounds::Bounds::Box([lo, hi]) => Some([lo[0], lo[1], hi[0], hi[1]]),
            _ => None,
        },
        _ => None,
    };
    b.filter(|b| b.iter().all(|v| v.is_finite()))
}

/// The reflected ceiling plan of `level` fitted into `width` x `height` px.
pub fn ceiling_plan(m: &Model, level: impl Key, width: u32, height: u32) -> Drawing {
    let level = m.guid(level);
    let view = saved_window(m, level, width, height).unwrap_or_else(|| plan_fit(m, level, width, height, true));
    draw_plan(m, level, view, true, annotation(m, level, view), scale_of(m, level), true)
}

/// The reflected ceiling plan of `level` as `view` shows it: cut [`CEILING_CUT`] above the level
/// (over the doors) and looking up, at the ceilings up to the level above, as a floor plan lies
/// (not mirrored). Its grids and its sections' marks; no annotation of the floor plan's.
pub fn draw_ceiling(m: &Model, level: impl Key, view: View) -> Drawing {
    draw_plan(m, level, view, true, annotation(m, level, view), scale_of(m, level), false)
}

/// How big the annotation of view `id` is drawn through `view`, times the size it is laid out at. A view with a scale
/// holds it as paper at that scale would: its lettering and marks a fixed size on paper, which `scale` mm of the model per
/// mm of paper and `view` showing `view.scale` pixels to the mm make of it ([`sheet::DENSITY`] pixels to a mm of paper); on
/// a sheet, where the viewport sets the scale, it is 1. A view with no scale of its own is at the units' default
/// ([`crate::units::Units::default_scale`]). A shortcut: clamped to a tenth and ten times, so a hostile scale or zoom
/// can't draw lettering a screen tall; widen it if a plan at 1 : 10000 on screen wants more. The pens aren't clamped
/// ([`paper_of`], [`Drawing::width`]): a line is as wide as on the paper the view stands for, however far in or out.
pub fn annotation(m: &Model, id: impl Key, view: View) -> f32 {
    annotation_of(scale_of(m, id), view.scale)
}

/// [`annotation`] for a view at scale 1 : `n` shown at `scale` pixels to the mm.
fn annotation_of(n: f64, scale: f64) -> f32 {
    (n * scale / sheet::DENSITY).clamp(0.1, 10.0) as f32
}

/// [`annotation_of`] unclamped, what sizes the pens: but for a hostile scale or zoom, 0 (a hairline) when it isn't a
/// number and no more than a million.
fn paper_of(n: f64, scale: f64) -> f32 {
    let k = n * scale / sheet::DENSITY;
    if k.is_finite() && k > 0.0 { k.min(1e6) as f32 } else { 0.0 }
}

/// The level of detail view `id` draws at: its own, or its template's where that controls it.
fn detail_of(m: &Model, id: impl Key) -> Detail {
    crate::graphics::graphics_of(m, id).map_or_else(Detail::default, |g| g.resolved(m).detail)
}

/// Plan `level` as `draw` draws it, its annotation `k` times the size it is laid out at: a sheet's, at paper size.
pub fn draw_at(m: &Model, level: impl Key, view: View, k: f32) -> Drawing {
    draw_plan(m, level, view, false, k, f64::from(k) * sheet::DENSITY / view.scale, false)
}

/// What detail view `id` shows of its parent: its region.
pub(crate) fn detail_extent(m: &Model, id: impl Key) -> Option<[P2; 2]> {
    match m.elements.get(id)? {
        Element::DetailView(v) => Some(v.region),
        _ => None,
    }
}

/// Detail view `id` fitted into `width` x `height` px: a fragment of a plan, cropped to its region, or of a section or an
/// elevation, from its region along the parent line and its heights.
pub fn detail_fit(m: &Model, id: impl Key, width: u32, height: u32) -> View {
    if m.plan_level(id).is_some() {
        let pts: Vec<P2> = detail_extent(m, id).map(|[lo, hi]| vec![lo, hi]).unwrap_or_else(|| plan_extent(m, id));
        fit(&pts, width, height, scale_of(m, id))
    } else {
        section_fit(m, id, width, height)
    }
}

/// Detail view `id` through `view`: a fragment of a plan at the view's crop, annotated in the parent's coordinates, or the
/// section or elevation it is a fragment of.
pub fn detail(m: &Model, id: impl Key, view: View) -> Drawing {
    if m.plan_level(id).is_some() {
        draw_plan(m, id, view, false, annotation(m, id, view), scale_of(m, id), true)
    } else {
        section(m, id, view)
    }
}

/// Detail view `id` as a sheet draws it, its annotation `k` times the size it is laid out at.
pub fn detail_at(m: &Model, id: impl Key, view: View, k: f32) -> Drawing {
    if m.plan_level(id).is_some() {
        draw_plan(m, id, view, false, k, f64::from(k) * sheet::DENSITY / view.scale, false)
    } else {
        section_at(m, id, view, k)
    }
}

/// How much finer a plan reads a scan's index where its cut plane cuts it, within [`crate::snap::CUT_BAND`], than elsewhere.
const BAND: f64 = 3.0;

/// The most points of scans' indexes a picture `w` by `h` px draws: half a point a pixel, between [`crate::cloud::lod::DRAWN`]
/// and four times it, so a sheet exported at a high resolution reads what it shows, and a small picture doesn't read less than
/// a screen's.
fn output_points(w: usize, h: usize) -> usize {
    let most = crate::cloud::lod::DRAWN;
    (w.saturating_mul(h) / 2).clamp(most, 4 * most)
}

/// The points of the scans' indexes a section's or an elevation's picture from `cam` reads, as a plan's are read: from the cache
/// only where [`from_cache`] says, counting what it didn't have.
pub(crate) fn scan_detail_for(m: &Model, cam: &view3d::Camera, look: &Look) -> view3d::Detail {
    if m.clouds.values().all(|c| c.indexed().is_none()) {
        return view3d::Detail::default();
    }
    let load = FROM_CACHE.with(|c| !c.get());
    let most = output_points(cam.width as usize, cam.height as usize);
    let detail = view3d::scan_detail(m, cam, look, most, load);
    MISSING.with(|n| n.set(n.get() + detail.missing));
    detail
}

thread_local! {
    /// Whether plans drawn on this thread take only the nodes of scans' indexes read already ([`from_cache`]).
    static FROM_CACHE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// The nodes they would have drawn that weren't read.
    static MISSING: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// What `f` draws, its plans taking of the scans' indexes only the nodes read already, and how many they'd have read: what a
/// window draws at once, reading the rest on a thread of its own and drawing again. Elsewhere a plan reads what it shows.
pub fn from_cache<T>(f: impl FnOnce() -> T) -> (T, usize) {
    let before = FROM_CACHE.with(|c| c.replace(true));
    let missing = MISSING.with(|m| m.replace(0));
    let out = f();
    FROM_CACHE.with(|c| c.set(before));
    (out, MISSING.with(|m| m.replace(missing)))
}

/// The points of the scans a plan sees, from its cut plane down to its view depth, as Revit draws a point cloud in plan: from
/// above, each a dot [`view3d::DOT`] pixels wide in its colour (or the view's), the highest at each pixel on top, no more than
/// [`view3d::DRAWN`] of them among the scans. Each scan is one picture, no bigger than its dots and clear where it has none, so
/// it picks where its points are.
fn scans(d: &mut Drawing, m: &Model, range: &PlanRange, look: &Look) {
    let placed: Vec<(Id, &crate::model::PointCloud, &crate::cloud::Cloud)> = m
        .rare("pointcloud")
        .into_iter()
        .filter_map(|id| Some((id, m.elements.get(id)?)))
        .filter_map(|(id, e)| match e {
            Element::PointCloud(pc) if pc.visible && look.shows(id) => Some((id, pc, m.clouds.get(&pc.cloud)?)),
            _ => None,
        })
        .collect();
    d.window_bound |= !placed.is_empty();
    let step = view3d::every(placed.iter().map(|(_, _, c)| c.len()).sum());
    let (w, h) = (i64::from(d.view.width), i64::from(d.view.height));
    let (dot, half) = (view3d::DOT as i64, view3d::DOT as f64 / 2.0);
    let grey = Rgb(crate::cloud::GREY, crate::cloud::GREY, crate::cloud::GREY);
    // The nodes of the scans' indexes the plan reads below the top the project holds: each in the slab and the picture, down
    // to where its points are closer than a dot or two, one budget for all the scans, the most needed first.
    let mut chosen: Vec<Vec<std::sync::Arc<crate::cloud::lod::Points>>> = vec![Vec::new(); placed.len()];
    {
        let view = d.view;
        let indexed: Vec<(usize, &std::sync::Arc<crate::cloud::lod::Indexed>)> =
            placed.iter().enumerate().filter_map(|(k, (_, _, c))| c.indexed().map(|ix| (k, ix))).collect();
        let seens: Vec<Box<crate::cloud::lod::Seen<'static>>> = indexed
            .iter()
            .map(|&(k, _)| {
                let place = m.cloud_place(placed[k].1);
                let (depth, cut) = (range.depth, range.cut);
                Box::new(move |lo: [f64; 3], hi: [f64; 3]| -> Option<f64> {
                    let (mut x0, mut y0, mut z0, mut x1, mut y1, mut z1) =
                        (f64::INFINITY, f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY);
                    for c in 0..8 {
                        let [x, y, z] = place(std::array::from_fn(|a| (if c >> a & 1 == 0 { lo[a] } else { hi[a] }) as f32));
                        let (px, py) = view.px(P2(x, y));
                        (x0, y0, x1, y1) = (x0.min(f64::from(px)), y0.min(f64::from(py)), x1.max(f64::from(px)), y1.max(f64::from(py)));
                        (z0, z1) = (z0.min(z), z1.max(z));
                    }
                    let shows = z1 >= depth - TOL && z0 <= cut && x1 >= 0.0 && y1 >= 0.0 && x0 <= w as f64 && y0 <= h as f64;
                    // Where the cut cuts what was measured, what's traced, read finer: a third of the spacing elsewhere.
                    let band = z1 >= cut - crate::snap::CUT_BAND && z0 <= cut;
                    shows.then_some(if band { view.scale * BAND } else { view.scale })
                }) as Box<crate::cloud::lod::Seen<'static>>
            })
            .collect();
        let asked: Vec<(&crate::cloud::lod::Indexed, &crate::cloud::lod::Seen<'_>)> =
            indexed.iter().zip(&seens).map(|((_, ix), seen)| (ix.as_ref(), seen.as_ref())).collect();
        let load = FROM_CACHE.with(|c| !c.get());
        for (s, i) in crate::cloud::lod::select(&asked, output_points(w as usize, h as usize)) {
            let Some(&(k, ix)) = indexed.get(s) else { continue };
            match if load { ix.fetch(i) } else { ix.cached(i) } {
                Some(p) => chosen[k].push(p),
                None if !ix.settled(i) => MISSING.with(|m| m.set(m.get() + 1)),
                None => {}
            }
        }
    }
    for (k, (id, pc, cloud)) in placed.into_iter().enumerate() {
        let place = m.cloud_place(pc);
        let colours = cloud.colours();
        let stretch = cloud.intensity_levels();
        let paint = look.scan_colour(id);
        // The heights a ramp runs between: those the view gives, or the scan's own foot and head in the model.
        let (low, high) = match (paint.low, paint.high, m.cloud_box(id)) {
            (Some(lo), Some(hi), _) => (lo, hi),
            (lo, hi, Some((foot, head))) => (lo.unwrap_or(foot[2]), hi.unwrap_or(head[2])),
            (lo, hi, None) => (lo.unwrap_or(0.0), hi.unwrap_or(0.0)),
        };
        let nodes = &chosen[k];
        let pieces = std::iter::once((cloud.points(), colours, cloud.intensity(), step)).chain(
            nodes
                .iter()
                .map(|n| (n.points.as_slice(), n.colours.as_deref().map(Vec::as_slice), n.intensity.as_deref().map(Vec::as_slice), 1)),
        );
        // Each point it sees: its dot's corner, px, its height and its colour.
        let mut seen: Vec<(i64, i64, f64, Rgb)> = Vec::new();
        for (points, colours, intensity, step) in pieces {
            for (i, p) in points.iter().enumerate().step_by(step) {
                let [x, y, z] = place(*p);
                if !(range.depth - TOL..=range.cut).contains(&z) {
                    continue;
                }
                let (px, py) = d.view.px(P2(x, y));
                let (x0, y0) = ((f64::from(px) - half).round(), (f64::from(py) - half).round());
                if !(x0 > -(dot as f64) && y0 > -(dot as f64) && x0 < w as f64 && y0 < h as f64) {
                    continue;
                }
                let own = || colours.and_then(|c| c.get(i)).map_or(grey, |c| Rgb(c[0], c[1], c[2]));
                let base = match paint.by {
                    crate::graphics::ScanBy::Elevation if high > low => crate::graphics::ramp((z - low) / (high - low)),
                    crate::graphics::ScanBy::Elevation => crate::graphics::ramp(0.5),
                    crate::graphics::ScanBy::Intensity => {
                        intensity.and_then(|l| l.get(i)).map_or_else(own, |&v| crate::graphics::intensity_colour(v, &stretch))
                    }
                    crate::graphics::ScanBy::Normal => own(),
                };
                seen.push((x0 as i64, y0 as i64, z, look.surface(id, base)));
            }
        }
        let Some((lo, hi)) = seen.iter().fold(None, |b: Option<((i64, i64), (i64, i64))>, &(x, y, ..)| {
            let ((x0, y0), (x1, y1)) = b.unwrap_or(((x, y), (x, y)));
            Some(((x0.min(x), y0.min(y)), (x1.max(x), y1.max(y))))
        }) else {
            continue;
        };
        let (lo, hi) = ((lo.0.max(0), lo.1.max(0)), ((hi.0 + dot).min(w), (hi.1 + dot).min(h)));
        let (pw, ph) = ((hi.0 - lo.0).max(0) as usize, (hi.1 - lo.1).max(0) as usize);
        let mut top = vec![f64::NEG_INFINITY; pw * ph];
        let mut rgba = vec![0; pw * ph * 4];
        for (x0, y0, z, c) in seen {
            for py in y0.max(lo.1)..(y0 + dot).min(hi.1) {
                for px in x0.max(lo.0)..(x0 + dot).min(hi.0) {
                    let k = (py - lo.1) as usize * pw + (px - lo.0) as usize;
                    if let (Some(t), Some(out)) = (top.get_mut(k), rgba.get_mut(4 * k..4 * k + 4))
                        && z > *t
                    {
                        *t = z;
                        out.copy_from_slice(&[c.0, c.1, c.2, 255]);
                    }
                }
            }
        }
        d.own(Some(id));
        d.push(Prim::Image {
            at: (lo.0 as f32, lo.1 as f32),
            width: pw as u32,
            height: ph as u32,
            rgba,
            ink: look.filled(id),
            angle: 0.0,
            source: None,
        });
    }
    d.own(None);
}

/// The images a plan shows, under its CAD drawings and the model, or with `front` those drawn over the model: those placed on
/// its level, in each of its plans or in this one only. A PDF's page the project holds as a drawing is drawn as its lines,
/// fills and pictures; any other image is its picture's pixels, the nearest to each of the view's. Each stands upright
/// whatever way the view is turned, mirrored as it says.
fn images(d: &mut Drawing, m: &Model, key: crate::ids::Guid, level: crate::ids::Guid, look: &Look, front: bool, canvas: bool) {
    for (id, e) in m.rare("image").into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let Element::Image(im) = e else { continue };
        if im.front != front || im.level != level || im.view.is_some_and(|v| v != key) || !look.shows(id) {
            continue;
        }
        // Even a picture just outside the old clip may come into view.
        d.window_bound = true;
        d.own(Some(id));
        placed_picture_for(d, m, im, canvas);
    }
    d.own(None);
}

pub(crate) fn placed_picture(d: &mut Drawing, m: &Model, im: &crate::model::PlacedImage) {
    placed_picture_for(d, m, im, false);
}

fn placed_picture_for(d: &mut Drawing, m: &Model, im: &crate::model::PlacedImage, canvas: bool) {
    let Some(h) = im.height(m) else { return };
    let start = d.prims.len();
    let part = std::mem::replace(&mut d.part, Part::Picture);
    let paint = |dest: &mut Drawing| match im.source_page(m) {
        Some(doc) if !doc.drawing().items.is_empty() => pdf_page(dest, im, h, doc.drawing()),
        _ => picture_image(dest, m, im, h, canvas),
    };
    if im.missing(m) {
        if let Some([a, b]) = im.bounds(m) {
            let (c, e) = (P2(a.0, b.1), P2(b.0, a.1));
            let color = Rgb(176, 54, 35);
            d.line(&[a, c, b, e], Pen::MEDIUM, color, true);
            d.line(&[a, b], Pen::MEDIUM, color, false);
            d.line(&[c, e], Pen::MEDIUM, color, false);
        }
    } else if let Some([a, b]) = im.content_bounds(m) {
        let lo = d.view.px(P2(a.0, b.1));
        let hi = d.view.px(P2(b.0, a.1));
        let mut full = Drawing::new(d.view);
        paint(&mut full);
        for prim in full.cropped(lo, hi).0.prims {
            d.push(prim.moved(lo.0, lo.1));
        }
    } else {
        paint(d);
    }
    if im.angle != 0. {
        d.rotate_from(start, d.view.px(im.at), im.angle);
    }
    d.part = part;
}

/// Where a point of a placed image is in the view, px, from where it is across and down its picture, 0 to 1.
fn image_px(view: View, im: &crate::model::PlacedImage, h: f64) -> impl Fn(f64, f64) -> (f32, f32) + use<> {
    let (left, top, w) = (im.at.0 - im.width / 2.0, im.at.1 + h / 2.0, im.width);
    let (fx, fy) = (im.flip_x, im.flip_y);
    move |u: f64, v: f64| {
        let (u, v) = (if fx { 1.0 - u } else { u }, if fy { 1.0 - v } else { v });
        view.px(P2(left + u * w, top - v * h))
    }
}

/// A placed image's picture, its pixels nearest to each of the view's.
fn picture_image(d: &mut Drawing, m: &Model, im: &crate::model::PlacedImage, h: f64, canvas: bool) {
    let Some(picture) = im.source_picture(m) else { return };
    let (vw, vh) = (f64::from(d.view.width), f64::from(d.view.height));
    let (cx, cy) = d.view.px(im.at);
    let (w_px, h_px) = (im.width * d.view.scale, h * d.view.scale);
    let (x0, y0) = (f64::from(cx) - w_px / 2.0, f64::from(cy) - h_px / 2.0);
    // The part of it in the view, whole pixels.
    let (a, b) = (x0.max(0.0).floor(), y0.max(0.0).floor());
    let (c, dd) = ((x0 + w_px).min(vw).ceil(), (y0 + h_px).min(vh).ceil());
    if !(c > a && dd > b && w_px > 0. && h_px > 0.) {
        return;
    }
    let (cols, rows) = ((c - a) as usize, (dd - b) as usize);
    let axis = |origin: f64, length: f64, flip: bool| {
        if flip { ((origin + length) as f32, -length as f32) } else { (origin as f32, length as f32) }
    };
    let (left, w) = axis(x0 - a, w_px, im.flip_x);
    let (top, h) = axis(y0 - b, h_px, im.flip_y);
    let mut source = Box::new(PictureSource { data: picture.shared_file(), rect: [left, top, w, h], canvas: None });
    if canvas
        && w.abs().max(h.abs()) < 1e7
        && w.abs().min(h.abs()) >= 1.0
        && let Some((size, rgb)) = picture.canvas_pixels(w_px, h_px)
    {
        source.canvas = Some(CanvasPixels { size, rgb });
        d.push(Prim::Image {
            at: (a as f32, b as f32),
            width: cols as u32,
            height: rows as u32,
            rgba: Vec::new(),
            ink: false,
            angle: 0.,
            source: Some(source),
        });
        return;
    }
    let (pw, ph, rgb) = picture.pixels();
    let mut rgba = Vec::with_capacity(cols * rows * 4);
    for y in 0..rows {
        let mut v = (b + y as f64 + 0.5 - y0) / h_px;
        if im.flip_y {
            v = 1.0 - v;
        }
        let v = (v * ph as f64).floor();
        for x in 0..cols {
            let mut u = (a + x as f64 + 0.5 - x0) / w_px;
            if im.flip_x {
                u = 1.0 - u;
            }
            let u = (u * pw as f64).floor();
            // PDF interpolates colour and soft mask separately. Extend
            // the nearest texel under the transparent half-pixel margin
            // so filtering cannot mix black into the edge of a picture.
            let inside = u >= 0.0 && v >= 0.0 && u < pw as f64 && v < ph as f64;
            let col = (u as usize).min(pw - 1);
            let row = (v as usize).min(ph - 1);
            let i = (row * pw + col) * 3;
            rgba.extend([rgb[i], rgb[i + 1], rgb[i + 2], if inside { 255 } else { 0 }]);
        }
    }
    d.push(Prim::Image {
        at: (a as f32, b as f32),
        width: cols as u32,
        height: rows as u32,
        rgba,
        ink: false,
        angle: 0.0,
        source: Some(source),
    });
}

/// A PDF's page placed: its fills, its lines (as wide as they print, scaled with the page, a pixel at least) and the pictures
/// in it, each left out where it lies outside the view.
fn pdf_page(d: &mut Drawing, im: &crate::model::PlacedImage, h: f64, page: &crate::pdf_in::Drawing) {
    use crate::pdf_in::Item;
    let [pw, ph] = page.size;
    if pw <= 0.0 || ph <= 0.0 {
        return;
    }
    let px = image_px(d.view, im, h);
    let at = |p: &[f32; 2]| px(f64::from(p[0]) / pw, f64::from(p[1]) / ph);
    // Pixels for each of the page's points.
    let k = (im.width * d.view.scale / pw) as f32;
    let (vw, vh) = (d.view.width as f32, d.view.height as f32);
    let seen = |b: [f32; 4]| {
        let (p, q) = (at(&[b[0], b[1]]), at(&[b[2], b[3]]));
        let (x0, x1, y0, y1) = (p.0.min(q.0), p.0.max(q.0), p.1.min(q.1), p.1.max(q.1));
        x1 >= 0.0 && x0 <= vw && y1 >= 0.0 && y0 <= vh && (x1 - x0 >= 0.25 || y1 - y0 >= 0.25)
    };
    // Over white where it lets the paper through.
    let rgb = |c: [u8; 4]| {
        let a = u16::from(c[3]);
        let over = |v: u8| ((u16::from(v) * a + 255 * (255 - a)) / 255) as u8;
        Rgb(over(c[0]), over(c[1]), over(c[2]))
    };
    for item in &page.items {
        if !seen(item.bounds()) {
            continue;
        }
        match item {
            Item::Fill { rings, rgba, .. } => {
                let rings: Vec<Vec<(f32, f32)>> = rings.iter().map(|r| r.iter().map(at).collect()).collect();
                d.push(Prim::Fill { alpha: 255, rings, color: rgb(*rgba) });
            }
            Item::Stroke { lines, rgba, width, dash, .. } => {
                let width = (width * k).max(1.0);
                let dash = dash.as_ref().map(|ds| ds.iter().map(|x| (x * k).max(0.5)).collect::<Vec<f32>>());
                for (pts, closed) in lines {
                    let pts: Vec<(f32, f32)> = pts.iter().map(at).collect();
                    d.push(Prim::Line { pts, width, color: rgb(*rgba), dash: dash.clone(), closed: *closed });
                }
            }
            Item::Image { w, h: ih, rgba, m: mm, local, .. } => pdf_picture(d, &at, *w, *ih, rgba, mm, *local),
        }
    }
}

/// A picture inside a PDF's page, at `mm` (its pixels' space to the page's points), drawn into the view by `at`, the view's
/// pixel nearest each of its own.
fn pdf_picture(d: &mut Drawing, at: &dyn Fn(&[f32; 2]) -> (f32, f32), w: u32, h: u32, rgba: &[u8], mm: &[f64; 6], local: [f64; 2]) {
    // Its corners in the view, and the way back from the view to its pixels.
    let page = |x: f64, y: f64| [(mm[0] * x + mm[2] * y + mm[4]) as f32, (mm[1] * x + mm[3] * y + mm[5]) as f32];
    let o = at(&page(0.0, 0.0));
    let ex = at(&page(local[0], 0.0));
    let ey = at(&page(0.0, local[1]));
    let (ax, ay, bx, by) = (f64::from(ex.0 - o.0), f64::from(ex.1 - o.1), f64::from(ey.0 - o.0), f64::from(ey.1 - o.1));
    let det = ax * by - ay * bx;
    if det.abs() < 1e-9 || w == 0 || h == 0 {
        return;
    }
    let far = (f64::from(ex.0 + ey.0 - o.0), f64::from(ex.1 + ey.1 - o.1));
    let xs = [f64::from(o.0), f64::from(ex.0), f64::from(ey.0), far.0];
    let ys = [f64::from(o.1), f64::from(ex.1), f64::from(ey.1), far.1];
    let (vw, vh) = (f64::from(d.view.width), f64::from(d.view.height));
    let x0 = xs.iter().copied().fold(f64::MAX, f64::min).max(0.0).floor();
    let x1 = xs.iter().copied().fold(f64::MIN, f64::max).min(vw).ceil();
    let y0 = ys.iter().copied().fold(f64::MAX, f64::min).max(0.0).floor();
    let y1 = ys.iter().copied().fold(f64::MIN, f64::max).min(vh).ceil();
    if !(x1 > x0 && y1 > y0) {
        return;
    }
    let (cols, rows) = ((x1 - x0) as usize, (y1 - y0) as usize);
    let mut out = vec![0u8; cols * rows * 4];
    for r in 0..rows {
        for c in 0..cols {
            let (px, py) = (x0 + c as f64 + 0.5 - f64::from(o.0), y0 + r as f64 + 0.5 - f64::from(o.1));
            let s = (px * by - py * bx) / det;
            let t = (ax * py - ay * px) / det;
            if !(0.0..1.0).contains(&s) || !(0.0..1.0).contains(&t) {
                continue;
            }
            let (u, v) = ((s * f64::from(w)) as usize, (t * f64::from(h)) as usize);
            let i = (v * w as usize + u) * 4;
            let Some(p) = rgba.get(i..i + 4) else { continue };
            out[(r * cols + c) * 4..(r * cols + c) * 4 + 4].copy_from_slice(p);
        }
    }
    d.push(Prim::Image {
        at: (x0 as f32, y0 as f32),
        width: cols as u32,
        height: rows as u32,
        rgba: out,
        ink: false,
        angle: 0.0,
        source: None,
    });
}

/// The CAD drawings a plan shows, under all the rest but its scans, as Revit draws an import in the background: those placed on
/// its level, in each of its plans or in this one only, of the layers the import and the view show. Each entity is drawn in its
/// colour (the view's ink where it has none, or the import draws in black), its pen and its linetype; a solid hatch filled, a
/// patterned one as a pale fill of its colour; text lettered at its height, turned and aligned as the drawing has it.
fn cad_imports(d: &mut Drawing, m: &Model, key: crate::ids::Guid, level: crate::ids::Guid, look: &Look) {
    use crate::dxf::{Horizontal, Shape, Vertical};
    // The view in model mm, to leave out what lies outside it.
    let (w, h) = (d.view.width as f32, d.view.height as f32);
    let view = [d.view.mm((0.0, 0.0)), d.view.mm((w, 0.0)), d.view.mm((w, h)), d.view.mm((0.0, h))];
    for (id, e) in m.rare("cadimport").into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let Element::CadImport(ci) = e else { continue };
        if ci.level != level || ci.view.is_some_and(|v| v != key) || !look.shows(id) {
            continue;
        }
        let Some(cad) = m.cads.get(&ci.cad) else { continue };
        d.window_bound = true;
        let place = crate::model::cad_place(ci);
        let Some([lo, hi]) = crate::dxf::union(view.map(|q| {
            let p = crate::model::cad_unplace(ci, q);
            [p, p]
        })) else {
            continue;
        };
        let seen = |b: [P2; 2]| b[0].0 <= hi.0 && b[1].0 >= lo.0 && b[0].1 <= hi.1 && b[1].1 >= lo.1;
        // Pixels to each of the drawing's units.
        let k = ci.scale * d.view.scale;
        let in_view = look.hidden_layers(&ci.cad);
        d.own(Some(id));
        for ent in &cad.dxf().entities {
            if !cad.shows(ent, &ci.hidden) || in_view.is_some_and(|l| l.contains(&ent.layer)) || !seen(ent.shape.bounds()) {
                continue;
            }
            let color = cad.color(ent, ci.colors).unwrap_or(INK);
            match &ent.shape {
                Shape::Text { at, height, angle, text, align, .. } => {
                    let px = (height * k) as f32;
                    if px < 1.0 {
                        continue;
                    }
                    let wide = f64::from(font::width(text, px)) / k;
                    let (u, v) =
                        (P2(angle.to_radians().cos(), angle.to_radians().sin()), P2(-angle.to_radians().sin(), angle.to_radians().cos()));
                    let left = match align.h {
                        Horizontal::Left => *at,
                        Horizontal::Center => *at - u * (wide / 2.0),
                        Horizontal::Right => *at - u * wide,
                    };
                    let base = match align.v {
                        Vertical::Baseline | Vertical::Bottom => left,
                        Vertical::Middle => left - v * (height / 2.0),
                        Vertical::Top => left - v * *height,
                    };
                    let middle = d.view.px(place(base + u * (wide / 2.0) + v * (height / 2.0)));
                    d.text_turned(text, middle, px, -((angle + ci.angle + d.view.angle).to_radians()) as f32, color);
                }
                Shape::Point(_) => {}
                Shape::Fill { rings, solid } => {
                    let rings: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| place(*p)).collect()).collect();
                    let fill = if *solid { color } else { Rgb(pale(color.0), pale(color.1), pale(color.2)) };
                    d.fill(&rings, fill);
                }
                shape => {
                    let dash = cad.dash(ent).map(|[a, b]| [(a * k) as f32, (b * k) as f32]).filter(|[a, b]| *a >= 1.0 && *b >= 1.0);
                    for (pts, closed) in crate::cad::paths(shape) {
                        let px = pts.iter().map(|p| d.view.px(place(*p))).collect();
                        d.stroke(px, cad.pen(ent), color, dash.map(|d| d.to_vec()), closed);
                    }
                }
            }
        }
    }
    d.own(None);
}

/// A channel of a colour most of the way to the paper: a patterned hatch's fill.
fn pale(v: u8) -> u8 {
    v + (255 - v) / 4 * 3
}

/// A floor plan of `plan`, or `up`, its reflected ceiling plan; `titled`, with its name lettered at its bottom left (an image of
/// it has it; a window letters it itself over the canvas, and shows it in the view's tab, and a sheet has it under its viewport). Its annotation `k` times the size it
/// is laid out at, its pens the line weights' at 1 : `n`.
fn draw_plan(m: &Model, plan: impl Key, view: View, up: bool, k: f32, n: f64, titled: bool) -> Drawing {
    draw_plan_near(m, plan, view, up, k, n, titled, None)
}

/// [`draw_plan`] of the elements whose boxes in plan meet `near` (mm, `[x0, y0, x1, y1]`) and those of no box; all, none.
#[allow(clippy::too_many_arguments)]
fn draw_plan_near(m: &Model, plan: impl Key, view: View, up: bool, k: f32, n: f64, titled: bool, near: Option<[f64; 4]>) -> Drawing {
    let key = m.guid(plan);
    let d = draw_plan_among(m, key, view, up, k, n, titled, true, near);
    // Its twin, which tests hold it to: every element looked at, the walls joined through an index of every wall.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        let every = regions::uncounted(|| draw_plan_among(m, key, view, up, k, n, titled, false, near));
        let same = d.prims.len() == every.prims.len()
            && d.owners == every.owners
            && d.parts == every.parts
            && d.prims.iter().zip(&every.prims).all(|(a, b)| a.points() == b.points());
        assert!(same, "a plan drawn among the elements that may show in it isn't the plan drawn among every element");
    }
    d
}

/// [`draw_plan`] of plan `key`: with `among`, its passes look only at the elements that may show in it
/// ([`plan_elements`]), its walls joined through the model's lookup when it is made; else at every element, through an
/// index of every wall.
#[allow(clippy::too_many_arguments)]
fn draw_plan_among(
    m: &Model,
    key: Guid,
    view: View,
    up: bool,
    k: f32,
    n: f64,
    titled: bool,
    among: bool,
    near: Option<[f64; 4]>,
) -> Drawing {
    let raw = plan_raw(m, key, view, up, k, n, among, near, None, false);
    plan_finish(m, key, up, titled, raw.d, &raw.underlay, &mut Default::default())
}

/// The passes of a plan's draw, in the order they draw: a primitive's pass is where a plan drawn again puts it ([`Drawing::stage`]).
pub mod stage {

    /// Its scans, pictures and CAD drawings, under all the rest: none of them an element a pass draws for.
    pub(crate) const BEHIND: u16 = 1;

    /// A floor's solid fills, under the rooms' colours ([`super::Drawing::solid_fills_under`]).
    pub(crate) const FLOOR_SOLID: u16 = 2;

    pub(crate) const ROOM_FILL: u16 = 3;

    pub(crate) const FLOOR: u16 = 4;

    pub(crate) const COMPONENT: u16 = 5;

    /// The shells, over every component: a pass of their own, since they are drawn after them all.
    pub(crate) const SHELL: u16 = 6;

    /// The morphs, over the shells.
    pub(crate) const MORPH: u16 = 7;

    pub(crate) const SEEN: u16 = 8;

    pub(crate) const SLANT: u16 = 9;

    pub(crate) const RUN_LINE: u16 = 10;

    pub(crate) const OVERHEAD: u16 = 11;

    pub(crate) const CURTAIN_SEEN: u16 = 12;

    /// The walls' and columns' poché as one: of them all.
    pub(crate) const UNION: u16 = 13;

    pub(crate) const CUT_FILL: u16 = 14;

    // Every material background reaches the centre of the cut contour.
    // Paint the layers first so the entire weight of the outline survives.
    pub(crate) const LAYER: u16 = 15;

    pub(crate) const CUT_EDGE: u16 = 16;

    pub(crate) const HOLE: u16 = 17;

    pub(crate) const CURTAIN_CUT: u16 = 18;

    /// The framed walls' members, over every wall's layers.
    pub(crate) const MEMBERS: u16 = 19;

    pub(crate) const OPENING: u16 = 20;

    pub(crate) const PROJECTION: u16 = 21;

    pub(crate) const PROPERTY: u16 = 22;

    /// Pictures in front of the model.
    pub(crate) const FRONT: u16 = 23;

    /// The first pass over the model's layer ([`super::Drawing::model_under_regions`]).
    pub(crate) const REGION: u16 = 24;

    /// Site's origins: of no element a pass draws for.
    pub(crate) const ORIGIN: u16 = 25;

    pub(crate) const ANNOTATION: u16 = 26;
}

/// What a plan's draw makes before it is finished ([`plan_finish`]): its primitives, each of its pass and the element that pass
/// drew, and what drawing it again after an edit needs of it (`again.rs`).
pub(crate) struct Raw {
    pub(crate) d: Drawing,
    /// What it draws in its underlay, to be lightened.
    pub(crate) underlay: std::collections::BTreeSet<Id>,
    /// The elements its passes looked at, in order.
    pub(crate) elements: Vec<Id>,
    /// Its walls' and columns' cut outlines, in the order of `elements`.
    pub(crate) outlines: Vec<(Id, Vec<P2>)>,
    /// Their inked edges ([`cut_edges`]): of all, or of those drawn again and those next to them.
    pub(crate) edges: Vec<(Id, Vec<Vec<P2>>)>,
    /// Each room it drew, and the box of its region (none, unbounded or redundant).
    pub(crate) rooms: std::collections::BTreeMap<Id, Option<[f64; 4]>>,
    /// The rooms it filled with their colour.
    pub(crate) coloured: std::collections::BTreeSet<Id>,
    /// Whether it drew what only a whole draw draws as it should: a property line (clear of every room's label), or a note of
    /// lettering it couldn't draw; or a region drawn again whose model layer it couldn't put together.
    pub(crate) whole: bool,
}

/// What a plan drawn again draws again: its elements, those of them it draws again, and what it keeps of the draw before.
pub(crate) struct Redraw<'a, 'b> {
    /// Only the component pass can change, including the marks it draws.
    pub(crate) free_only: bool,
    pub(crate) elements: Vec<(Id, &'a Element)>,
    pub(crate) only: std::collections::HashSet<Id>,
    /// The cut outlines of the draw before but for those of `only`.
    pub(crate) outlines: Vec<(Id, Vec<P2>)>,
    /// Whether rooms it doesn't draw again have their colour.
    pub(crate) coloured: bool,
    /// Whether its scans, pictures and CAD drawings are drawn again.
    pub(crate) under: bool,
    /// The draw before, whose model layer is put together with what is drawn again before a filled region drawn again keeps its ink.
    pub(crate) base: Option<&'b mut again::Old>,
}

// A floor can have a section pen even when its plan symbol has no
// cover. Floors without a separate plan symbol share the element pen.
fn floor_cover_pen(m: &Model, id: Id) -> Option<u8> {
    m.plan_symbol(id).map_or_else(|| m.element_pen(id), |s| s.fill_pen)
}

/// [`draw_plan_among`] before it is finished; with `redraw`, of only the elements it says, and the passes of no one element whose
/// elements may have changed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn plan_raw(
    m: &Model,
    key: Guid,
    view: View,
    up: bool,
    k: f32,
    n: f64,
    among: bool,
    near: Option<[f64; 4]>,
    redraw: Option<Redraw<'_, '_>>,
    canvas: bool,
) -> Raw {
    // The plan's own guid says what it is: its graphics, range, crop and annotation; its level is what it shows of the model.
    let level = m.plan_level(key).map_or(key, |l| m.guid(l));
    let graphics = crate::graphics::graphics_of(m, key).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    let snapshot = m.with_plan_options(graphics.model_options_id);
    let m = snapshot.as_ref();
    let phase = m.renovation_for(key).filter(|f| f.renovation.is_some());
    let isolated = !m.project_layers.overrides.element_filters.is_empty()
        || phase.is_some_and(|f| {
            crate::renovation::ORDER
                .iter()
                .any(|&s| f.flags(s) & crate::renovation::NO_JOIN != 0 || f.of(s) == crate::phasing::Presentation::NotDisplayed)
        });
    let mut index = match m.derived.made(&m.elements) {
        Some(_) if among && !isolated && graphics.layer_combination == 0 => None,
        _ => Some(walls::Index::new(m).for_layers(graphics.layer_combination)),
    };
    let at = graphics.phase.as_deref().and_then(|n| crate::phasing::index(m, n)).unwrap_or(m.phases.len().saturating_sub(1));
    let display = m.model_options.construction(graphics.model_options_id);
    let absent = |id: Id, e: &Element| {
        display.hides(e) || m.restricted_in(id, &graphics) || {
            phase.is_some_and(|f| crate::phasing::status(m, e, at).is_none_or(|s| f.of(s) == crate::phasing::Presentation::NotDisplayed))
        }
    };
    if isolated && let Some(index) = &mut index {
        for (&id, e) in m.elements.iter() {
            if matches!(e, Element::Wall(_)) && (absent(id, e) || m.renovation_flags(&graphics, e) & crate::renovation::NO_JOIN != 0) {
                index.isolate_wall(id)
            }
        }
    }
    let index = index.as_ref();
    let mut d = Drawing::new(view);
    (d.k, d.paper, d.detail, d.weights) = (k, paper_of(n, view.scale), detail_of(m, key), m.line_weights().at(n));
    let look = Look::of(m, key);
    let shown = |id: Id| {
        look.shows(id)
            && (display.skylights.showing == crate::model_options::Showing::Full || !m.plan_symbol(id).is_some_and(|s| s.skylight))
    };
    d.pattern_styles = look.pattern_styles().into();
    let range = plan_range_of(m, key, level, up);
    let mut components = crate::component_geometry::Components::new(m);
    let free_only = redraw.as_ref().is_some_and(|r| r.free_only);
    let (elements, only, kept, coloured_others, under_again, base) = match redraw {
        Some(r) => (r.elements, Some(r.only), Some(r.outlines), r.coloured, r.under, r.base),
        // Near the view only, where it asks: what lies farther draws nothing it shows.
        None if among => (plan_elements(m, key, level, &range, up, &mut components, near), None, None, false, true, None),
        None => (near_only(m, m.elements.iter().map(|(id, e)| (*id, e)).collect(), near), None, None, false, true, None),
    };
    let drawn = |id: Id| only.as_ref().is_none_or(|o| o.contains(&id));
    // What its passes draw for: all its elements, or those drawn again.
    let mine: Vec<(Id, &Element)> = match &only {
        Some(o) => elements.iter().filter(|(id, _)| o.contains(id)).copied().collect(),
        None => Vec::new(),
    };
    let mine: &[(Id, &Element)] = if only.is_some() { &mine } else { &elements };
    let all = || mine.iter().map(|(id, e)| (id, *e));
    // What it sees between its bottom and its view depth: drawn as the rest is, then lightened (its underlay).
    let mut underlay: std::collections::BTreeSet<Id> = std::collections::BTreeSet::new();
    let mut whole = look.sun.enabled();
    d.window_bound |= whole;
    // The scans it sees, under all the rest; then its CAD drawings.
    d.stage(stage::BEHIND);
    if !up && under_again {
        scans(&mut d, m, &range, &look);
        images(&mut d, m, key, level, &look, false, canvas);
        cad_imports(&mut d, m, key, level, &look);
    }
    // A ceiling plan isn't cropped: the crop region is the floor plan's.
    let crop = Crop::of(m, key).filter(|_| !up);
    // Cropped, annotation shows whole while its anchor is inside the crop, and not at all outside it.
    let inside = |p: P2| crop.is_none_or(|c| c.inside(p));
    // Every room of the level is found among the same lines, which take each wall's joins and heights to find: once.
    let rooms = crate::rooms::Rooms::new(m);
    // Each room it shows: its region, or that it is redundant. Its colour is a fill of that region behind the model, as
    // Revit's colour fill is: under whatever stands in the room and under a floor's lines, and over a floor's solid fill.
    let mut bounded: std::collections::BTreeMap<Id, (Option<geom::Region>, bool)> = std::collections::BTreeMap::new();
    let mut coloured_rooms = std::collections::BTreeSet::new();
    d.stage(stage::ROOM_FILL);
    let under = d.prims.len();
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Room(r) = e else { continue };
        d.drawing(Some(id));
        if r.level != level || !inside(r.point) {
            continue;
        }
        // A frozen room has its boundary: the level's lines are found only for those that don't.
        let (region, redundant) = match &r.kept {
            Some(k) => (k.at(m.room_area).cloned(), false),
            // Two rooms can't share a space: the one placed later is left unbounded, Revit's redundant room.
            None => match rooms.loop_at(r.level, m.room_area, r.point) {
                Some(g) if rooms.before(r, &g).is_some() => (None, true),
                g => (g, false),
            },
        };
        if let (Some([red, green, blue]), Some(g)) = (m.room_colour(r), &region)
            && !look.no_fill(id, false)
        {
            let rings: Vec<Vec<P2>> = std::iter::once(g.outer.clone()).chain(g.holes.iter().cloned()).collect();
            d.owner = Some(id);
            d.fill(&rings, Rgb(red, green, blue));
            coloured_rooms.insert(id);
        }
        bounded.insert(id, (region, redundant));
    }
    let coloured = coloured_others || !coloured_rooms.is_empty();
    let room_boxes: std::collections::BTreeMap<Id, Option<[f64; 4]>> =
        bounded.iter().map(|(id, (g, _))| (*id, g.as_ref().map(|g| geom::ring_box(&g.outer, 0.0)))).collect();
    // Floors whose tops it sees, from the cut plane down to the view depth: their outlines and their
    // openings', the holes shafts cut in them, and a sloped one's slope arrow; a framed one's members under its top, in hidden
    // line, where the plan shows Floors > Framing Lines (a framed roof's, below, where it shows Roofs > Framing Lines).
    let resolved = crate::graphics::graphics_of(m, key).map_or_else(Default::default, |g| g.resolved(m).into_owned());
    let (joist_lines, rafter_lines) = (!resolved.hides("floorframingline"), !resolved.hides("roofframingline"));
    d.stage(stage::FLOOR);
    use crate::model_options::{BeamLines, SlabEdges};
    let hidden_lines = display.column_hidden_under_slabs || display.beam_hidden_under_slabs;
    // A neighbouring floor may change the line style on an unchanged
    // element, including an element below it on a different story.
    whole |= !up && (display.slab_edges != SlabEdges::Show || hidden_lines);
    let floors: Vec<_> = all()
        .filter(|(id, e)| !up && matches!(e, Element::Floor(_)) && shown(**id))
        .filter_map(|(&id, e)| {
            let Element::Floor(f) = e else {
                return None;
            };
            let top = m.floor_top(f);
            let (lo, hi) =
                f.boundary.iter().map(|q| top.at(*q)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
            let stories = m.plan_stories(id);
            if !stories.visible(m, f.level, level, hi >= range.depth - TOL && lo <= range.cut) {
                return None;
            }
            let under = (stories == crate::project_layers::Stories::Relevant && range.under(hi)).then_some(id);
            Some((id, f, under))
        })
        .collect();
    let seams = construction::Seams::find(m, &floors, display.slab_edges);
    let under_it = apart::each(
        &mut d,
        &floors,
        || (),
        |d, (), &(id, f, under)| {
            d.drawing(Some(id));
            d.owner = Some(id);
            // Surface overrides also work on an unpatterned material and at coarse detail.
            let material = m.type_layers("floor", &f.type_name).first().and_then(|l| m.materials.get(&l.material));
            // The holes the voids of what is on its faces cut it with, where they are just under its top (T16b).
            let cut_by = slab_holes(m, id, crate::hosting::FaceRole::Top);
            let mut cover = Vec::new();
            let cover_pen = floor_cover_pen(m, id);
            let mut undersides = Vec::new();
            let no_fill = look.no_fill(id, false);
            // Only pieces with the floor's actual top plane carry its plan fill.
            // A wedge under a wall can touch that plane along just one edge.
            let surface = m.floor_top(f);
            let slabs = m.floor_prisms(f).into_iter().map(|(ring, bottom, top)| {
                let rise = ring.iter().map(|&q| top.at(q) - bottom.at(q)).fold(0.0, f64::max);
                (bottom.lift(&ring), rise, !f.shape.is_empty() || top == surface)
            });
            let shafts = slab_pieces(m, slabs, &cut_by, no_fill && !hidden_lines, |piece, face, on_top| {
                if hidden_lines && let Some(s) = construction::Soffit::new(&piece, face) {
                    undersides.push(s);
                }
                if no_fill || !on_top {
                    return;
                }
                let replaced = override_patterns(&mut *d, m, std::slice::from_ref(&piece), false, (f.pattern_origin, f.pattern_angle));
                if !replaced && cover_pen.is_some() {
                    cover.push(piece);
                } else if !replaced
                    && d.detail == Detail::Fine
                    && m.plan_symbol(id).is_none()
                    && let Some(x) = material
                {
                    material_surface(&mut *d, m, x, &piece, FAINT, (f.pattern_origin, f.pattern_angle));
                }
            });
            // Paint all fragments with one nonzero winding fill. Separate
            // antialiased fills leave pale seams between adjacent triangles.
            if !cover.is_empty()
                && let Some(pen) = cover_pen
            {
                let prev = std::mem::replace(&mut d.part, Part::IndexedPen(pen));
                d.fill(&cover, PAPER);
                d.part = prev;
            }
            drop(cover);
            seams.boundary(d, id, &f.boundary, display.slab_edges);
            for ring in f.openings.iter().chain(&cut_by) {
                d.line(ring, BY_CATEGORY, FAINT, true);
            }
            // A shaped one's creases: the edges of each of its planes, as thin as its outline.
            if !f.shape.is_empty() {
                for (loops, _) in m.shape_planes(f).unwrap_or_default() {
                    for ring in &loops {
                        d.line(ring, BY_CATEGORY, FAINT, true);
                    }
                }
            }
            shaft_outlines(d, m, shafts);
            if joist_lines
                && m.floor_framing(f).is_some()
                && let Ok(Some(framing)) = crate::framing::floor::floor(m, id)
            {
                d.sub(Some("floorframingline"));
                for member in &framing.members {
                    d.line(&framing.ring(member), BY_CATEGORY, INK, true);
                }
                d.sub(None);
            }
            if let Some([tail, head]) = f.arrow.filter(|_| f.slope != 0.0) {
                slope_arrow(d, tail, head, f.slope);
            }
            (under, undersides)
        },
    );
    let mut soffits = Vec::new();
    for (under, mut pieces) in under_it {
        underlay.extend(under);
        soffits.append(&mut pieces);
    }
    if coloured {
        d.solid_fills_under(under, stage::FLOOR_SOLID);
    }
    if look.sun.enabled() {
        let ids = all().filter(|(id, _)| shown(**id)).map(|(id, _)| *id).collect();
        crate::view3d::document::plan_shadows(m, &ids, &mut d, &look, m.elevation(level).max(range.depth), range.cut);
    }
    // Components it sees, in projection, as Revit draws furniture: whole while any of one is under
    // the cut plane and over the view depth, or over the cut and under the top where a plan shows its category there
    // (casework, generic models); and the symbols of those on its level.
    d.stage(stage::COMPONENT);
    let placed: Vec<(Id, &Element, &crate::model::Component)> = all()
        .filter(|(id, _)| shown(**id))
        .filter_map(|(id, e)| if let Element::Component(c) = e { Some((*id, e, c)) } else { None })
        .collect();
    let shapes = || crate::component_geometry::Components::new(m);
    let under_it = apart::each(&mut d, &placed, shapes, |d, components, &(id, e, c)| {
        let mut under = None;
        d.drawing(Some(id));
        let symbol = m.plan_symbol(id);
        let explicit = symbol.is_some_and(|s| s.stories != crate::project_layers::Stories::Relevant);
        let begin = d.prims.len();
        d.owner = Some(id);
        let definition = m.objects.get(&c.object).filter(|o| !o.symbols.is_empty());
        let has_marks = definition.is_some();
        // The object may say itself what its plan is; one placed as a projection is always its forms.
        let shown = symbol.map(|s| s.display);
        let says = definition.filter(|o| o.plan_forms.is_some() && shown != Some(crate::project_layers::Representation::Projected));
        let symbol_only = match says.and_then(|o| m.component_values(c).ok().and_then(|v| o.draws_forms_in_plan(&v))) {
            Some(draws) => !draws,
            None => {
                has_marks
                    && matches!(
                        shown,
                        Some(crate::project_layers::Representation::Symbolic | crate::project_layers::Representation::Overhead)
                    )
            }
        };
        // A purely symbolic plan needs no placed triangles. For a projected
        // instance the marks are its fallback when its projection is empty.
        let projected = shown == Some(crate::project_layers::Representation::Projected);
        let need_pieces = !up && !symbol_only || has_marks && projected;
        let mut pieces = if need_pieces { components.pieces(c) } else { Vec::new() };
        if !up && !symbol_only && !pieces.is_empty() {
            let (bottom, top) = components.heights(c);
            if explicit || bottom < range.cut && top > range.depth || over_cut(m, e, &range, bottom) {
                if !explicit && range.under(top) {
                    under = Some(id);
                }
                // Its forms the plan's Visibility Settings leave out (F8) aren't drawn, nor hide what is under them.
                pieces.retain(|p| plan_draws(p, d.detail, range.cut));
                if let Some(pen) = symbol.and_then(|s| s.fill_pen)
                    && !look.no_fill(id, false)
                    && pattern_style(d, false).is_none()
                {
                    let saved = d.part;
                    d.part = Part::IndexedPen(pen);
                    for piece in &pieces {
                        let rings = walls::minus_each(vec![piece.outline.clone()], &piece.holes);
                        d.fill(&rings, PAPER);
                    }
                    d.part = saved;
                }
                component(d, m, &pieces, look.no_fill(id, false));
            }
        }
        // Its symbols are annotation of its level: in that level's plan and ceiling plan, whatever height its forms reach, at
        // the detail levels their Visibility Settings say (Medium and Fine, unless they say).
        if has_marks && (explicit || c.level == level) && (!projected || pieces.is_empty()) {
            let mut shown = components.marks(c, Some(d.detail));
            if look.no_fill(id, false) {
                shown.retain(|(mark, _)| !matches!(mark, crate::object::Mark::Fill { .. } | crate::object::Mark::Mask(_)));
            }
            let start = d.prims.len();
            marks(d, m, &shown);
            if let Some(pen) = symbol.and_then(|s| s.fill_pen) {
                for (prim, part) in d.prims[start..].iter().zip(&mut d.parts[start..]) {
                    if matches!(prim, Prim::Fill { .. }) {
                        *part = Part::IndexedPen(pen);
                    }
                }
            }
        }
        if let Some(s) = symbol {
            symbol_lines(d, m, begin, s);
        }
        under
    });
    underlay.extend(under_it.into_iter().flatten());
    if free_only {
        d.stage(0);
        d.owner = None;
        whole |= !d.notes.is_empty() || d.pictured != 0;
        return Raw {
            d,
            underlay,
            elements: elements.iter().map(|(id, _)| *id).collect(),
            outlines: kept.unwrap_or_default(),
            edges: Vec::new(),
            rooms: room_boxes,
            coloured: coloured_rooms,
            whole,
        };
    }
    // Shells as components are, and over that what the plane cuts of them, layer by layer.
    d.stage(stage::SHELL);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Shell(s) = e else { continue };
        let Some((bottom, top)) = s.span(m) else { continue };
        let range = range.for_projection(m, id);
        if bottom >= range.cut || top <= range.depth || range.depth > range.cut {
            continue;
        }
        d.drawing(Some(id));
        d.owner = Some(id);
        if range.under(top) {
            underlay.insert(id);
        }
        shells::plan(&mut d, m, s, range.cut, &look);
    }
    // Morphs, by their own displays.
    d.stage(stage::MORPH);
    let shaped: Vec<(Id, &crate::morphs::Morph)> = all()
        .filter(|(id, _)| !up && shown(**id))
        .filter_map(|(id, e)| if let Element::Morph(s) = e { Some((*id, s)) } else { None })
        .collect();
    let under_it = apart::each(
        &mut d,
        &shaped,
        || (),
        |d, (), &(id, s)| {
            d.drawing(Some(id));
            d.owner = Some(id);
            morphs::plan(d, m, s, &range, &look).filter(|under| *under).map(|_| id)
        },
    );
    underlay.extend(under_it.into_iter().flatten());
    // Walls and columns below the cut plane, as seen from it; past the bottom, faint.
    d.stage(stage::SEEN);
    let join_tops = !up
        && !m.pen_sets.projected.is_empty()
        && mine.iter().any(|(id, e)| matches!(e, Element::Wall(w) if m.top_z(w) <= range.cut) && m.projection_pen(*id).is_some());
    let seen = if up { Vec::new() } else { seen_below(m, if join_tops { &elements } else { mine }, &range, &look, index) };
    let tops = if join_tops {
        let layers = m.project_layers.catalogue.combinations.get(&graphics.layer_combination);
        wall_top_edges(m, layers, &look, &seen, 1.0 / d.view.scale, &drawn)
    } else {
        Default::default()
    };
    for (id, o, top) in seen.into_iter().filter(|(id, _, _)| drawn(*id)) {
        if construction::axis_only(m, id, display.beam_lines) {
            continue;
        }
        let range = range.for_projection(m, id);
        d.drawing(Some(id));
        d.owner = Some(id);
        let pen = m.projection_pen(id);
        let wall = matches!(m.elements.get(id), Some(Element::Wall(_)));
        let saved = d.part;
        if !look.no_fill(id, false) {
            if wall && pen.is_some() && !range.under(top) {
                d.part = Part::Paper;
                d.fill(std::slice::from_ref(&o), PAPER);
                d.part = saved;
            }
            override_patterns(&mut d, m, std::slice::from_ref(&o), false, (P2(0.0, 0.0), 0.0));
        }
        // Past the bottom, in the underlay: lightened with the rest of it.
        if range.under(top) {
            underlay.insert(id);
        }
        if let Some(pen) = pen {
            d.part = Part::IndexedPen(pen);
        }
        if let Some(runs) = tops.get(&id) {
            for run in runs {
                ink_cut(&mut d, run);
            }
        } else {
            let element = m.elements.get(id);
            if hidden_lines && construction::hide_below(display, element) {
                construction::projected(&mut d, &o, top, &soffits);
            } else {
                d.line(&o, BY_CATEGORY, INK, true);
            }
            if display.column_axes {
                construction::axes(&mut d, element, &o);
            }
        }
        // A door or window rising past a wall's top notches it: the notch's sides, seen from above.
        if wall {
            for side in walls::notches(m, id) {
                d.line(&side, BY_CATEGORY, INK, false);
            }
        }
        d.part = saved;
    }
    // A slanted wall leans across the plan: below the cut plane the plan sees its foot, and the top of one that stops under the
    // plane, in projection, but where what is cut covers them.
    d.stage(stage::SLANT);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let Element::Wall(w) = e else { continue };
        d.drawing(Some(id));
        if w.slant == 0.0 || crate::curtain::pattern(m, w).is_some() {
            continue;
        }
        let (lo, hi) = (m.base_z(w), m.top_z(w));
        let range = range.for_projection(m, id);
        if !(range.depth - TOL < hi && lo <= range.cut) {
            continue;
        }
        let cut = if m.spans(w, range.cut) { walls::plan_cut(m, id, index, range.cut) } else { Vec::new() };
        let covers: Vec<Vec<P2>> = cut.iter().flat_map(|r| walls::convex_pieces(r)).collect();
        let covers: Vec<&[P2]> = covers.iter().map(Vec::as_slice).collect();
        // Its foot, unless seen below whole already (`seen_below` outlines it); its top when it stops under the plane.
        let mut seen = Vec::new();
        if m.spans(w, range.cut) {
            seen.push(walls::outline_at_in(m, id, index, lo + 1e-3));
        }
        if hi <= range.cut {
            seen.push(walls::outline_at_in(m, id, index, hi - 1e-3));
        }
        d.owner = Some(id);
        for ring in seen {
            let mut closed = ring.clone();
            closed.extend(ring.first().copied());
            for part in lines_outside_columns(&closed, &covers) {
                d.line(&part, BY_CATEGORY, INK, false);
            }
        }
    }
    // A run's centre line, faint and dashed, where it is seen but not cut: Revit's mark of a beam, and where to pick it.
    d.stage(stage::RUN_LINE);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        let beam = matches!(e, Element::Beam(_));
        if beam && display.beam_lines == BeamLines::Outlines {
            continue;
        }
        let Some(g) = m.run_geom(e).filter(|g| !g.vertical()) else { continue };
        d.drawing(Some(id));
        let (lo, hi) = g.z_span();
        let range = range.for_projection(m, id);
        let seen = range.depth - TOL < hi && hi <= range.cut;
        let over = range.cut < lo && lo <= range.top;
        let cut_axis = beam && display.beam_lines == BeamLines::Axes && lo <= range.cut && hi > range.cut;
        if seen || over || cut_axis {
            if seen && range.under(hi) {
                underlay.insert(id);
            }
            d.owner = Some(id);
            construction::beam_axis(&mut d, e, &g);
        }
    }
    // Looking up from its cut, a reflected ceiling plan sees the beams and columns over it, up to the ceilings: their outlines,
    // in projection. One over a ceiling it lies above is hidden by that ceiling.
    d.stage(stage::OVERHEAD);
    if up {
        // Of every element: one not drawn again may hide one that is.
        let ceilings: Vec<(f64, &Ceiling)> = elements
            .iter()
            .map(|(id, e)| (id, *e))
            .filter(|(id, _)| shown(**id))
            .filter_map(|(_, e)| match e {
                Element::Ceiling(c) => Some((m.elevation(c.level) + c.offset, c)),
                _ => None,
            })
            .filter(|(z, _)| range.cut < *z && *z <= range.top)
            .collect();
        for (&id, e) in all().filter(|(id, _)| shown(**id)) {
            if !matches!(e, Element::Beam(_)) && e.column().is_none() {
                continue;
            }
            d.drawing(Some(id));
            let Some((outline, bottom, _)) = stands(m, id, e, index) else { continue };
            if !(range.cut < bottom && bottom <= range.top) || outline.is_empty() {
                continue;
            }
            let mid = outline.iter().fold(P2(0.0, 0.0), |s, p| s + *p) * (1.0 / outline.len() as f64);
            let hidden = ceilings
                .iter()
                .any(|(z, c)| *z <= bottom + TOL && geom::contains(&c.boundary, mid) && !c.openings.iter().any(|o| geom::contains(o, mid)));
            if !hidden {
                d.owner = Some(id);
                d.line(&outline, BY_CATEGORY, INK, true);
            }
        }
    }
    let curtains = curtains_in_plan(m, mine, &range, shown);
    d.stage(stage::CURTAIN_SEEN);
    for wall in curtains.iter().filter(|_| !up) {
        d.drawing(Some(wall.0));
        let range = range.for_projection(m, wall.0);
        if range.under(m.own_top(wall.1)) {
            underlay.insert(wall.0);
        }
        curtain_plan(&mut d, m, &look, wall, &range, true);
    }
    d.part(Part::Cut);
    // A wall with layers of a function the view hides (Walls > Finish) is cut as its other layers: their bands, where the
    // whole wall's outline was.
    let layered = |outlines: Vec<(Id, Vec<P2>)>| -> Vec<(Id, Vec<P2>)> {
        outlines
            .into_iter()
            .filter(|(id, _)| up || !construction::axis_only(m, *id, display.beam_lines))
            .flat_map(|(id, o)| match m.wall(id).filter(|_| hides_layers_of(m, &look, id)) {
                Some(w) => {
                    let geometry = walls::layer_geometry_at(m, id, index, Some(range.cut));
                    let layers = m.type_layers("wall", &w.type_name);
                    layers
                        .iter()
                        .enumerate()
                        .filter(|(_, l)| !look.hides_layer(l.function))
                        .flat_map(|(k, _)| walls::profile::clip(w, range.cut - m.own_base(w), &geometry.band(k)))
                        .filter(|r| r.len() >= 3 && geom::area(r).abs() > 1e-6)
                        .map(|r| (id, r))
                        .collect::<Vec<_>>()
                }
                None => vec![(id, o)],
            })
            .collect()
    };
    let outlines = match kept {
        // Those not drawn again are as they were (their layers already apart): what an outline joins is near it, and drawn
        // again with it.
        Some(mut kept) => {
            kept.extend(layered(cut_outlines(m, mine, range.cut, &look, index)));
            kept.sort_by_key(|(id, _)| *id);
            kept
        }
        None => layered(cut_outlines(m, &elements, range.cut, &look, index)),
    };
    // Remove only the host's ink. Paper over an opening would also
    // erase the floor, any drafting below the wall and their colours.
    let floor = m.elevation(level);
    let gaps = outline_gaps(m, &elements, &look, range.cut, floor, 0.01, &absent, &mut d.apertures);
    let clipped = |id: Id, o: &Vec<P2>| walls::minus_each(vec![o.clone()], gaps.get(&id).into_iter().flatten());
    d.stage(stage::UNION);
    // Poché first, then the outlines over it, but for where walls meet at their joins: only the edge
    // of their union is inked (`cut_edges`). The union is filled first, as one for each colour the
    // view fills them in, so no seam shows where two fills meet.
    // What a link builds is filled apart, for [`Drawing::linked_under`] to put under the project's.
    let (under, own): (Vec<_>, Vec<_>) = outlines.iter().partition(|(id, _)| crate::link::is_linked(*id));
    for (group, owner) in [(under, Some(crate::link::UNION)), (own, None)] {
        d.owner = owner;
        for (color, rings) in cut_unions(
            &look,
            group
                .into_iter()
                .filter(|(id, _)| !look.no_fill(*id, true) && m.elements.get(*id).is_none_or(|e| m.column_holes(e).is_empty()))
                .flat_map(|(id, o)| clipped(*id, o).into_iter().map(|ring| (*id, ring))),
        ) {
            d.fill(&rings, color);
        }
    }
    // One fill per wall or column: in one even-odd fill, overlapping walls would cancel out.
    d.stage(stage::CUT_FILL);
    for (id, o) in outlines.iter().filter(|(id, _)| drawn(*id) && !look.no_fill(*id, true)) {
        d.drawing(Some(*id));
        d.owner = Some(*id);
        let rings: Vec<_> = std::iter::once(o.clone()).chain(m.elements.get(*id).map(|e| m.column_holes(e)).unwrap_or_default()).collect();
        // `fill` unions same-winding pieces. Subtract holes before filling so the
        // visible material and the pickable material remain the same.
        let pieces = walls::minus_each(clipped(*id, o), rings.iter().skip(1));
        if pattern_style(&d, true).is_some() {
            d.fill(&pieces, PAPER);
            let pattern_rings = if gaps.contains_key(id) { &pieces } else { &rings };
            override_patterns(&mut d, m, pattern_rings, true, (P2(0.0, 0.0), 0.0));
        } else {
            d.fill(&pieces, POCHE);
        }
    }
    // A compound wall's layers: each its material's cut pattern where it's wide enough to hold it,
    // else lighter where it isn't the wall's structure; a thin line between each two. A column the plan cuts stands in the wall's
    // way: its poche is solid, so the layers stop at its outline.
    let columns: Vec<&[P2]> =
        outlines.iter().filter(|(id, _)| m.elements.get(*id).is_some_and(|e| e.column().is_some())).map(|(_, o)| o.as_slice()).collect();
    d.stage(stage::LAYER);
    // Framed walls' members, drawn once every wall's layers are: a wall that mitres with a framed one would otherwise clear
    // its own structure band over the end of the other's members.
    let standing: Vec<(Id, &crate::model::Wall)> =
        all().filter_map(|(id, e)| if let Element::Wall(w) = e { Some((*id, w)) } else { None }).collect();
    // Whose layers are drawn, each of them: only these end by their materials' priorities where they meet.
    let skinned = |id: Id| shown(id) && !look.no_fill(id, true) && !hides_layers_of(m, &look, id);
    let framed_walls = apart::each(
        &mut d,
        &standing,
        || (),
        |d, (), &(id, w)| {
            let mut framed_walls: Vec<(Id, std::sync::Arc<crate::framing::Framing>, Layer)> = Vec::new();
            d.drawing(Some(id));
            let layers = m.type_layers("wall", &w.type_name);
            if layers.is_empty() || !m.spans(w, range.cut) || !shown(id) || d.detail == Detail::Coarse || look.no_fill(id, true) {
                return framed_walls;
            }
            d.owner = Some(id);
            let geometry = walls::layer_geometry_at(m, id, index, Some(range.cut));
            let skins = skinned(id).then(|| walls::run_on::skins(m, id, index, range.cut, &skinned)).flatten();
            // Cut the same gap through every skin and divider.
            let mut masks = columns.clone();
            if let Some(holes) = gaps.get(&id) {
                masks.extend(holes.iter().map(Vec::as_slice));
            }
            let axis = w.axis();
            let direction = axis.tangent(0.0);
            // A framed wall's structure layer is its members: those the cut plane passes through, and nothing between them.
            let framing = m.wall_framing(w).filter(|_| !look.unframed()).and_then(|_| crate::framing::wall(m, id).ok().flatten());
            let framed = framing.as_ref().and_then(|_| crate::framing::structure(m, w)).map(|(k, _)| k);
            for (k, layer) in layers.iter().enumerate() {
                let rings = walls::profile::clip(w, range.cut - m.own_base(w), &geometry.band(k));
                let room = layer.thickness * d.view.scale;
                let hidden = look.hides_layer(layer.function);
                if let (Some(f), true) = (&framing, framed == Some(k)) {
                    // Its members are Walls > Framing's, whether or not the view shows the layer they stand in.
                    if !hidden {
                        d.fill(&outside_columns(rings, &masks), PAPER);
                    }
                    framed_walls.push((id, std::sync::Arc::clone(f), layer.clone()));
                    continue;
                }
                if hidden {
                    continue;
                }
                let along = if m.materials.get(&layer.material).is_some_and(|v| v.building.is_some()) { direction } else { P2(1., 0.) };
                let origin = axis.at(0., 0.);
                let offset = rings.iter().flatten().map(|q| (*q - origin).dot(along.perp())).reduce(f64::min).unwrap_or_default();
                let rings = match &skins {
                    Some(s) => {
                        s.rings.iter().enumerate().filter(|(i, (o, _))| *o == k && !s.is_turned(*i)).map(|(_, (_, r))| r.clone()).collect()
                    }
                    None => rings,
                };
                for piece in outside_columns(rings, &masks) {
                    cut_layer_at(d, m, layer, &piece, along, room, origin + along.perp() * offset);
                }
            }
            if let Some(s) = &skins {
                round_openings(d, m, (id, layers.len()), s, (direction, axis.at(0., 0.)), &masks);
            }
            // The lines between the layers are detail, as the hatching is: a cut's weight is its outline's.
            d.part(Part::Pattern);
            let lines: Vec<&[P2]> = match &skins {
                Some(s) => s.lines.iter().map(Vec::as_slice).collect(),
                None => shown_interfaces(&geometry, layers, &look).collect(),
            };
            for line in lines.into_iter().filter(|_| !look.no_dividers.contains(&id)) {
                for part in lines_outside_columns(line, &masks) {
                    d.line(&part, Pen::PROJECTION, INK, false);
                }
            }
            d.part(Part::Cut);
            framed_walls
        },
    );
    let mut edges = cut_edges(&outlines, 1.0 / d.view.scale, &drawn);
    d.stage(stage::CUT_EDGE);
    for (id, runs) in edges.iter_mut().filter(|(id, _)| drawn(*id)) {
        d.drawing(Some(*id));
        if let Some(gaps) = gaps.get(id) {
            let holes: Vec<_> = gaps.iter().map(Vec::as_slice).collect();
            *runs = runs.iter().flat_map(|run| lines_outside_columns(run, &holes)).collect();
        }
        d.owner = Some(*id);
        for run in runs {
            ink_cut(&mut d, run);
        }
    }
    d.stage(stage::HOLE);
    // The automatic plan has always omitted the axis inside a cut.
    // An explicit combination may request both lines there as well.
    let both = !up && display.beam_lines == BeamLines::Both && graphics.model_options_id.or(m.model_options.plan).is_some();
    for (id, contour) in outlines.iter().filter(|(id, _)| drawn(*id)) {
        let element = m.elements.get(*id);
        if !up && display.column_axes && matches!(element, Some(Element::Column(_) | Element::StructuralColumn(_))) {
            d.drawing(Some(*id));
            d.owner = Some(*id);
            construction::axes(&mut d, element, contour);
        }
        if both
            && let Some(e @ Element::Beam(_)) = element
            && let Some(g) = m.run_geom(e).filter(|g| !g.vertical())
        {
            d.drawing(Some(*id));
            d.owner = Some(*id);
            construction::beam_axis(&mut d, e, &g);
        }
        let holes = m.elements.get(*id).map(|e| m.column_holes(e)).unwrap_or_default();
        d.drawing(Some(*id));
        if !holes.is_empty() {
            d.owner = Some(*id);
            for hole in &holes {
                d.line(hole, Pen::HEAVY, INK, true);
            }
        }
    }
    d.stage(stage::CURTAIN_CUT);
    for wall in &curtains {
        d.drawing(Some(wall.0));
        curtain_plan(&mut d, m, &look, wall, &range, false);
    }
    d.stage(stage::MEMBERS);
    for (id, f, layer) in framed_walls.iter().flatten() {
        d.drawing(Some(*id));
        d.owner = Some(*id);
        members_cut(&mut d, m, f, layer, range.cut, &columns);
        if let Some((_, runs)) = edges.iter().find(|(e, _)| e == id) {
            for run in runs {
                ink_cut(&mut d, run);
            }
        }
    }
    d.stage(stage::OPENING);
    apart::each(
        &mut d,
        mine,
        || (),
        |d, (), &(id, e)| {
            d.drawing(Some(id));
            // The opening is the wall's: with neither the wall nor the opening shown, there is nothing to leave a gap in.
            if let Element::Door(o) | Element::Window(o) = e
                && let Some(w) = m.wall(o.host).filter(|w| opening_shows(m, e, w, &range))
                && !absent(id, e)
                && (shown(id) || m.elements.id(o.host).is_some_and(shown))
            {
                d.owner = Some(id);
                use crate::project_layers::Representation;
                let symbol = m.plan_symbol(id);
                let mode = symbol.map_or(Representation::ProjectedOverhead, |s| s.display);
                let begin = d.prims.len();
                let Some(h) = walls::hole(m, w, e, o) else { return };
                let paint_gap = m.elements.id(o.host).is_none_or(|id| !look.no_fill(id, true)) && !reaches_floor(m, w, &h, floor);
                let flags = m.renovation_flags(&graphics, e);
                let presentation = display.aperture(e).unwrap_or_default();
                let full = presentation.showing == crate::model_options::Showing::Full;
                let visible = full && shown(id) && flags & crate::renovation::HIDE_SYMBOL == 0;
                if visible {
                    // Use the nominal stations and faces of Model::reference_line, never the gap
                    // clipped by the cut plane. The centre is the object's datum, even on an arc.
                    let (axis, (ext, int)) = (w.axis(), walls::faces(m, w));
                    let [centre, start, end] = [m.opening_middle(o).0, h.s0, h.s1].map(|s| (axis.at(s, int), axis.at(s, ext)));
                    d.opening_nodes.insert(id, [(centre.0 + centre.1) * 0.5, start.0, start.1, end.0, end.1]);
                }
                if mode != Representation::Overhead {
                    opening(d, m, e, o, w, h, range.cut, visible, &|sub| graphics.hides(sub), paint_gap);
                    if !full
                        && presentation.outline
                        && shown(id)
                        && (mode == Representation::Symbolic || h.bottom <= range.cut && range.cut < h.top)
                    {
                        let axis = w.axis();
                        let (ext, int) = walls::faces_at(m, w, Some(range.cut));
                        let (start, end) = (h.s0.max(0.), h.s1.min(axis.length()));
                        if start < end {
                            for face in [ext, int] {
                                d.line(&axis.points(start, end, face), Pen::PROJECTION, INK, false);
                            }
                        }
                    }
                    if shown(id) && flags & (crate::renovation::CROSS | crate::renovation::DEMOLISH_INFILL) != 0 {
                        let a = w.axis();
                        let (u, v) = walls::faces_at(m, w, Some(range.cut));
                        let (s, t) = (h.s0.max(0.), h.s1.min(a.length()));
                        if s < t {
                            if flags & crate::renovation::CROSS != 0 {
                                d.line(&[a.at(s, u), a.at(t, v)], BY_CATEGORY, INK, false);
                                d.line(&[a.at(s, v), a.at(t, u)], BY_CATEGORY, INK, false);
                            }
                            if flags & crate::renovation::DEMOLISH_INFILL != 0 {
                                d.line(&[a.at(s, u), a.at(t, u), a.at(t, v), a.at(s, v)], BY_CATEGORY, INK, true);
                            }
                        }
                    }
                }
                if visible && !up && matches!(mode, Representation::ProjectedOverhead | Representation::Overhead) {
                    opening_over(d, m, w, h, &range, mode == Representation::Overhead);
                }
                if let Some(s) = symbol {
                    symbol_lines(d, m, begin, s);
                }
            }
            // A component on one of a wall's faces whose voids cut it (T16b): the wall cleared where the cut plane passes through
            // them, as a door's voids clear it. The hole is the wall's: the component hidden, it is still there.
            if let Element::Wall(w) = e
                && shown(id)
                && m.spans(w, range.cut)
            {
                let cuts = walls::wall_operations(m, id, None);
                if !cuts.is_empty() {
                    d.owner = Some(id);
                    wall_voids(d, &w.axis(), walls::faces_at(m, w, Some(range.cut)), &cuts, range.cut, !look.no_fill(id, true));
                }
                for (by, voids) in m.hosted_voids(id) {
                    d.owner = Some(by).filter(|c| shown(*c));
                    wall_voids(d, &w.axis(), walls::faces_at(m, w, Some(range.cut)), &voids, range.cut, !look.no_fill(id, true));
                }
            }
        },
    );
    d.part(Part::Projection);
    // How the view shows a stair's parts: its subcategories, each hidden or overridden, and the plan display it may set.
    let stair_subs = StairSubs::of(m, key);
    // Rooms > Reference and Site's three origins: off unless the view shows them.
    let reference = !graphics.hides("roomreference");
    let room_name = !graphics.hides("roomname");
    let room_area = !graphics.hides("roomarea");
    // Bars seen from above that lie where another was drawn (a column's stirrups, up its height) are drawn once.
    let mut bars_seen: std::collections::HashSet<Vec<(i64, i64)>> = std::collections::HashSet::new();
    // The reference planes' names lettered so far, among every upright plane's trace: one crowded goes elsewhere.
    let mut lettered = Lettered::default();
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        if let Element::RefPlane(rp) = e
            && rp.upright()
        {
            let (a, b) = (P2(rp.start[0], rp.start[1]), P2(rp.end[0], rp.end[1]));
            if let Some((a, b)) = crop.map_or(Some((a, b)), |c| c.clip(a, b)) {
                lettered.traces.push((id, d.view.px(a), d.view.px(b)));
            }
        }
    }
    // And what else a name keeps off: the elevation marks, and the outlines the plan draws of its components' forms (a name
    // never lies over a form's lines). Found only where a plane is named, and among every element the plan looks at, drawn
    // again or kept, so a plan drawn again letters its planes as the whole plan does.
    let named = lettered.traces.iter().any(|(id, ..)| matches!(m.elements.get(*id), Some(Element::RefPlane(rp)) if !rp.name.is_empty()));
    if named {
        d.window_bound = true;
        let (pw, ph) = (d.view.width as f32, d.view.height as f32);
        let seen = |a: (f32, f32), b: (f32, f32)| a.0.max(b.0) >= 0.0 && a.0.min(b.0) <= pw && a.1.max(b.1) >= 0.0 && a.1.min(b.1) <= ph;
        for &(_, e) in elements.iter().filter(|(id, _)| shown(*id)) {
            match e {
                Element::Elevation(v) if inside(crate::elevation::mark(v)) => {
                    lettered.marks.push(elevation_mark_box(&d.view, m, v, d.k));
                }
                Element::Component(c) => {
                    let (bottom, top) = components.heights(c);
                    if up || bottom >= range.cut || top <= range.depth {
                        continue;
                    }
                    for p in components.pieces(c).iter().filter(|p| plan_draws(p, d.detail, range.cut)) {
                        let px: Vec<(f32, f32)> = p.outline.iter().map(|q| d.view.px(*q)).collect();
                        lettered.lines.extend((0..px.len()).map(|i| (px[i], px[(i + 1) % px.len()])).filter(|(a, b)| seen(*a, *b)));
                    }
                }
                _ => {}
            }
        }
    }
    let mut room_labels = Vec::new();
    d.stage(stage::PROJECTION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        d.drawing(Some(id));
        d.owner = Some(id);
        match e {
            // An upright reference plane, in every plan, a dashed line along it (cropped as a grid is); one that isn't upright
            // has no line in plan.
            Element::RefPlane(rp) if rp.upright() => {
                let (a, b) = (P2(rp.start[0], rp.start[1]), P2(rp.end[0], rp.end[1]));
                if let Some((a, b)) = crop.map_or(Some((a, b)), |c| c.clip(a, b)) {
                    d.dashed(&[a, b], Pen::FINE, REFERENCE_PLANE, false);
                    plane_name(&mut d, a, b, &rp.name, &mut lettered);
                }
            }
            // Cropped, a grid stops at the crop's edge, with its bubbles there.
            Element::Grid(g) => {
                if let Some((a, b)) = crop.map_or(Some((g.start, g.end)), |c| c.clip(g.start, g.end)) {
                    grid(&mut d, m, g, a, b, Some(key));
                }
            }
            // A scope box where the plan cuts between its heights, unless the view hides it (or shows it whatever it cuts).
            Element::ScopeBox(b) if b.drawn_in(Some(key), b.crossed_at(range.cut)) => scope_box(&mut d, b, crop),
            Element::Room(r) if r.level == level && inside(r.point) && !up => {
                // Its region was found for its colour, which is drawn behind the model.
                let (region, redundant) = bounded.remove(&id).unwrap_or_default();
                // The reference is a cross from the point it was placed at, out along the diagonals to its boundary
                // (the square an unbounded room covers), the room's own lines, so a click on it picks the room.
                if reference {
                    let square;
                    let (outer, holes): (&[P2], &[Vec<P2>]) = match &region {
                        Some(g) => (&g.outer, &g.holes),
                        None => {
                            square = crate::model::unbounded_square(r.point);
                            (&square, &[])
                        }
                    };
                    let edges = || geom::ring_edges(outer).chain(holes.iter().flat_map(|h| geom::ring_edges(h)));
                    for dir in [P2(1.0, 1.0), P2(-1.0, 1.0), P2(-1.0, -1.0), P2(1.0, -1.0)] {
                        if let Some(end) = geom::ray_hit(r.point, dir, edges()) {
                            d.stroke(vec![d.view.px(r.point), d.view.px(end)], BY_CATEGORY, INK, None, false);
                        }
                    }
                }
                // The built-in stamp is separate from associative tags
                // and the zone's model boundary and fill.
                if !display.zone_stamps {
                    continue;
                }
                let (x, y) = d.view.px(r.point);
                let from = d.prims.len();
                if room_name {
                    d.text(&r.name, (x, y - 16.0), 13.0, INK);
                }
                d.text(&r.number, (x, y), 10.0, INK);
                // Keep placement warnings even on a compact overview.
                if let Some(region) = &region {
                    if room_area {
                        let (area, unit) = m.area(region.area());
                        d.text(&format!("{area:.2} {unit}"), (x, y + 14.0), 10.0, INK);
                    }
                } else {
                    let warning = m.language.word(if redundant { msg!("REDUNDANT") } else { msg!("NOT ENCLOSED") });
                    d.text(warning, (x, y + 14.0), 10.0, INK);
                }
                d.grow(from, (x, y));
                if let Some(bounds) = text_bounds(&d.prims[from..]) {
                    room_labels.push(bounds);
                }
            }
            // A shaft the plane cuts: its outline, and a cross.
            Element::Shaft(sh) => {
                let (bottom, top) = m.span(sh.level, sh.base_offset, sh.top_level, sh.height);
                if bottom <= range.cut && range.cut < top && display.openings != crate::model_options::Showing::Hidden {
                    shaft(
                        &mut d,
                        &sh.boundary,
                        &sh.openings,
                        display.openings == crate::model_options::Showing::Full,
                        display.opening_axes,
                    );
                }
            }
            // Over the cut plane, under the view range's top: its outline, and its tiles.
            Element::Ceiling(c) if up => {
                let z = m.elevation(c.level) + c.offset;
                if range.cut < z && z <= range.top {
                    ceiling(&mut d, m, id, c, look.no_fill(id, false));
                }
            }
            _ if up => {}
            // A mass the plane passes through: its outline, dashed.
            Element::Mass(ms) if m.mass_cut_by(ms, range.cut) => d.dashed(&m.mass_outline(ms, range.cut), BY_CATEGORY, MASS, true),
            Element::Stair(st) => stair(&mut d, m, st, level, &stair_subs, look.no_fill(id, false)),
            Element::Ramp(r) => {
                if !ramp(&mut d, m, r, level, look.no_fill(id, false)) && ramp_below(&mut d, m, r, &range) {
                    let l = stairs::ramp(m, r);
                    let top =
                        l.runs.iter().map(|run| run.z.0.max(run.z.1)).chain(l.pads.iter().map(|p| p.z)).fold(f64::NEG_INFINITY, f64::max);
                    if range.under(top) {
                        underlay.insert(id);
                    }
                }
            }
            // A railing of this level, the one below or the one above, as its type's plan says; another level's the plan
            // sees from above, in projection or in its underlay, as its plan below says.
            Element::Railing(rl) => {
                if !railing(&mut d, m, rl, m.level_of(e), level, range.cut, &stair_subs, false) {
                    let z = stairs::railing(m, rl)
                        .into_iter()
                        .map(|(_, z)| z)
                        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                    if matches!(range.zone(z.0, z.1), Some(Zone::Projection | Zone::Underlay)) {
                        if range.under(z.1) {
                            underlay.insert(id);
                        }
                        railing(&mut d, m, rl, m.level_of(e), level, range.cut, &stair_subs, true);
                    }
                }
            }
            Element::PropertyLine(pl) if pl.level == level => property_outline(&mut d, pl),
            // A framing member: its section where the cut plane passes through it, else what it covers in plan. A materialized
            // member is a real beam, so its outline is solid: the dashed line in a plan is a framing system's contour, not its
            // members.
            Element::FramingMember(mb) => {
                let cut = mb.cut_at(range.cut);
                if cut.len() >= 3 {
                    // A light fill makes its section pickable inside a wall's poché, which a line alone would not.
                    d.fill(std::slice::from_ref(&cut), PAPER);
                    d.line(&cut, BY_CATEGORY, INK, true);
                } else {
                    let hull = geom::hull(mb.corners().iter().map(|p| P2(p[0], p[1])).collect());
                    if hull.len() >= 3 {
                        // Whatever a plan shows of a member is a solid line: the dashed line is a framing system's contour, not
                        // its members.
                        d.line(&hull, BY_CATEGORY, INK, true);
                    }
                }
            }
            // A framing system has no body of its own: its dashed contour says where it is, even when it is empty.
            Element::FramingSystem(sys) => {
                let (ring, closed) = system_outline(m, sys, index);
                if ring.len() >= 2 {
                    d.dashed(&ring, Pen::MEDIUM, INK, closed);
                }
                for hole in &sys.holes {
                    if hole.len() >= 2 {
                        d.dashed(hole, Pen::MEDIUM, INK, true);
                    }
                }
                // Its own origin, a small faint cross: annotation-sized, not a line of its contour, and picked with it.
                if let Some(origin) = system_origin(sys) {
                    let (x, y) = d.view.px(origin);
                    let from = d.prims.len();
                    let arm = 4.0;
                    d.stroke(vec![(x - arm, y), (x + arm, y)], Pen::HAIRLINE, FAINT, None, false);
                    d.stroke(vec![(x, y - arm), (x, y + arm)], Pen::HAIRLINE, FAINT, None, false);
                    d.grow(from, (x, y));
                }
            }
            // A toposolid: its boundary, the lines where its top crosses each contour height, and its type's surface.
            Element::Toposolid(t) if t.level == level || toposolid_seen(m, t, &range).is_some() => {
                d.owner = Some(id);
                if t.level != level && toposolid_seen(m, t, &range) == Some(true) {
                    underlay.insert(id);
                }
                let material = m.type_layers("toposolid", &t.type_name).first().and_then(|l| m.materials.get(&l.material));
                if d.detail == Detail::Fine
                    && !look.no_fill(id, false)
                    && let Some(x) = material
                {
                    for (face, rise) in m.toposolid_slabs(t) {
                        for piece in m.less_shafts(&face, rise).0 {
                            material_surface(&mut d, m, x, &piece, FAINT, (t.pattern_origin, t.pattern_angle));
                        }
                    }
                }
                d.line(&t.boundary, BY_CATEGORY, FAINT, true);
                for (_, lines) in m.toposolid_contours(t) {
                    for (a, b) in lines {
                        d.line(&[a, b], Pen::PROJECTION, FAINT, false);
                    }
                }
            }
            // A room separation line: a thin line, on its own level's plan only.
            Element::RoomSeparator(rs) if rs.level == level => {
                let pts = vec![d.view.px(rs.start), d.view.px(rs.end)];
                d.stroke(pts, BY_CATEGORY, INK, None, false);
            }
            Element::Roof(r) if r.level == level => {
                roof(&mut d, m, id, r, look.no_fill(id, false), display.skylights.showing != crate::model_options::Showing::Hidden);
                // Framed, its members' outlines, dashed, where the plan shows Roofs > Framing Lines.
                if rafter_lines
                    && m.roof_framing(r).is_some()
                    && let Ok(Some(framing)) = crate::framing::roof::roof(m, id)
                {
                    d.sub(Some("roofframingline"));
                    for member in &framing.members {
                        d.line(&framing.ring(member), BY_CATEGORY, INK, true);
                    }
                    d.sub(None);
                }
            }
            // Overhead, from below: its edges, round its courtyards too, dashed, while its eaves are under
            // the view range's top. Under the cut plane, another level's roof is seen from above, as a roof is on its own
            // level's plan: in projection down to the bottom, past it in the underlay.
            Element::Roof(r) => {
                let range = range.for_projection(m, id);
                let (eave, ridge) = m
                    .roof_faces(r)
                    .into_iter()
                    .flatten()
                    .flat_map(|(loops, p)| loops.into_iter().flatten().map(move |q| p.at(q)))
                    .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
                if matches!(range.zone(eave, ridge), Some(Zone::Projection | Zone::Underlay)) {
                    if range.under(ridge) {
                        underlay.insert(id);
                    }
                    roof(&mut d, m, id, r, look.no_fill(id, false), display.skylights.showing != crate::model_options::Showing::Hidden);
                } else if range.cut < eave && eave <= range.top && ridge >= range.depth {
                    for ring in std::iter::once(&m.roof_outline(r)).chain(&r.courtyards) {
                        let pts = ring.iter().map(|p| d.view.px(*p)).collect();
                        let dash = d.dash(&DASHED);
                        d.stroke(pts, BY_CATEGORY, INK, dash, true);
                    }
                }
            }
            // A reinforcing bar of this level: solid where the cut plane is over its lowest point, dashed over the plane and under
            // the view range's top.
            Element::Rebar(rb) if m.level_of(e) == Some(level) => {
                let base = m.elevation(level);
                let lo = rb.path.iter().map(|p| base + p[2]).fold(f64::INFINITY, f64::min);
                if lo <= range.cut {
                    bar_in_plan(&mut d, rb, false, &mut bars_seen);
                } else if lo <= range.top {
                    bar_in_plan(&mut d, rb, true, &mut bars_seen);
                }
            }
            // Overhead too: a run over the cut plane and under the view range's top, dashed.
            crate::model::run_arm!(_) => {
                if !construction::axis_only(m, id, display.beam_lines)
                    && m.run_geom(e).is_some_and(|g| range.cut < g.z_span().0 && g.z_span().0 <= range.top)
                {
                    let pts = crate::runs::outline_in(m, id, index).iter().map(|p| d.view.px(*p)).collect();
                    let dash = d.dash(&DASHED);
                    d.stroke(pts, BY_CATEGORY, INK, dash, true);
                }
            }
            _ => {}
        }
    }
    // A name slid in along its own trace cuts it, as an elevation's names do; one beside it leaves it whole.
    cut_traces(&mut d, &lettered.on_trace);
    // Property text waits for room bounds, independent of element creation order. Hidden,
    // other-level and cropped-out room tags never take space here.
    room_labels.sort_by(|a, b| b[3].total_cmp(&a[3]));
    d.stage(stage::PROPERTY);
    for (&id, e) in all().filter(|_| !up).filter(|(id, _)| shown(**id)) {
        if let Element::PropertyLine(pl) = e
            && pl.level == level
        {
            whole = true;
            d.drawing(Some(id));
            d.owner = Some(id);
            property_label(&mut d, m, pl, &room_labels);
        }
    }
    // The images drawn in front of the model.
    d.stage(stage::FRONT);
    if !up && under_again {
        images(&mut d, m, key, level, &look, true, canvas);
    }
    // Drawn again, a filled region keeps the ink of the model's whole layer under it: the layer put together first.
    let region_again =
        only.is_some() && !up && all().any(|(id, e)| matches!(e, Element::FilledRegion(_)) && shown(*id) && m.annotation_in(e, key, up));
    if region_again {
        match base {
            Some(base) => whole |= again::splice(base, &mut d, stage::REGION, true).is_none(),
            None => whole = true,
        }
    }
    d.model_under_regions(None);
    // Regions replace model backgrounds; non-masking ones retain the visible model foreground.
    d.stage(stage::REGION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        if let Element::FilledRegion(r) = e
            && m.annotation_in(e, key, up)
        {
            d.drawing(Some(id));
            d.owner = Some(id);
            filled_region(&mut d, m, r);
        }
    }
    // Site's three origins, where the view shows them.
    d.stage(stage::ORIGIN);
    origin_marks(&mut d, m, |c| !graphics.hides(c), |q: [f64; 3]| Some(P2(q[0], q[1])).filter(|p| inside(*p)));
    // Annotation last, over the model; sections and elevations show on every plan. A floor plan's annotation is its own,
    // and its ceiling plan's is the ceiling plan's.
    d.stage(stage::ANNOTATION);
    for (&id, e) in all().filter(|(id, _)| shown(**id)) {
        d.drawing(Some(id));
        d.owner = Some(id);
        match e {
            Element::Dimension(dm) if m.annotation_in(e, key, up) && inside(dm.at) => dimension(&mut d, m, dm, m.dimension_format(key)),
            Element::Tag(t)
                if m.annotation_in(e, key, up)
                    && m.elements.id(t.host).is_some_and(shown)
                    && display.marker_for(m, t.host)
                    && m.anchor(t.host).is_some_and(|a| inside(a + t.offset)) =>
            {
                tag(&mut d, m, t, &rooms)
            }
            // A circuit, on the plan of its board's level, which is none of an annotation's own views.
            Element::Circuit(c) if !up && m.level_of(e) == Some(level) => circuit_mark(&mut d, m, c),
            Element::Text(n) if m.annotation_in(e, key, up) && inside(n.at) => note(&mut d, m, n),
            Element::Annotation(a) if m.annotation_in(e, key, up) && inside(a.at) => annotation_symbol(&mut d, m, a, false),
            Element::Table(t) if m.annotation_in(e, key, up) && inside(t.at) => table::draw(&mut d, m, t),
            Element::DetailLine(l) if m.annotation_in(e, key, up) => detail_line(&mut d, m, l),
            Element::RepeatingDetail(r) if m.annotation_in(e, key, up) => detail_members(&mut d, m, &crate::groups::repeats(m, r)),
            Element::Spot(sp) if sp.slope && m.annotation_in(e, key, up) && inside(sp.at) => slope_mark(&mut d, sp.at, m.spot_slope(sp)),
            Element::Spot(sp) if sp.coordinate && m.annotation_in(e, key, up) && inside(sp.at) => spots::spot_coordinate(&mut d, m, sp),
            Element::Spot(sp) if m.annotation_in(e, key, up) && inside(sp.at) => spot_mark(&mut d, m, sp, view.px(sp.at), sp.at),
            Element::NorthArrow(n) if m.annotation_in(e, key, up) && inside(n.at) => north_arrow(&mut d, m, n.at),
            // A section's line is cropped as a line is.
            Element::Section(v) => section_mark(&mut d, m, id, v, Some(key)),
            Element::Elevation(v) if inside(crate::elevation::mark(v)) => elevation_mark(&mut d, m, v, Some(key)),
            // A callout's boundary and mark, in the plan they are fragments of.
            Element::DetailView(v) if m.same(v.parent, key) => {
                detail_boundary(&mut d, v);
                if inside(v.middle()) {
                    detail_mark(&mut d, v);
                }
            }
            // A camera stands on its level's plan: a symbol at its eye, and a line to what it looks at.
            Element::View3D(v) if !up && v.camera.is_some_and(|c| m.camera_level(c.eye[2]) == m.elements.id(level)) => {
                camera_mark(&mut d, v)
            }
            _ => {}
        }
    }
    d.stage(0);
    d.owner = None;
    whole |= !d.notes.is_empty();
    Raw {
        d,
        underlay,
        elements: elements.iter().map(|(id, _)| *id).collect(),
        outlines,
        edges,
        rooms: room_boxes,
        coloured: coloured_rooms,
        whole,
    }
}

/// The range plan `key` of `level` shows, or `up`, its ceiling plan: which looks up from its own cut, whatever box its floor plan
/// follows.
fn plan_range_of(m: &Model, key: Guid, level: Guid, up: bool) -> PlanRange {
    let mut range = if up { m.plan_range(key) } else { m.shown_range(key) };
    if up {
        range.absolute_limit = None;
        range.cut = m.elevation(level) + CEILING_CUT;
        range.top = range.top.max(range.cut);
    }
    range
}

/// A plan's draw finished: cropped, its pens and overrides set, its underlay lightened, and titled where it says.
pub(crate) fn plan_finish(
    m: &Model,
    key: Guid,
    up: bool,
    titled: bool,
    mut d: Drawing,
    underlay: &std::collections::BTreeSet<Id>,
    witnesses: &mut crate::dims3d::Witnesses,
) -> Drawing {
    let view = d.view;
    let look = Look::of(m, key);
    // Paper chains on the storey's XY plane share their witness points
    // across its plans. Project after incremental model redraws so moving
    // a referenced wall or opening updates both ticks and text.
    let level = m.plan_level(key).map_or(key, |l| m.guid(l));
    if !up && m.lookup().referrers(&level).any(|id| matches!(m.elements.get(id),Some(Element::Dimension3D(d)) if d.view==level)) {
        let k = Camera {
            width: view.width,
            height: view.height,
            azimuth: -90. - view.angle,
            elevation: 90.,
            target: [view.cx, view.cy, 0.],
            scale: view.scale,
            lens: None,
        }
        .projector();
        let mm = f64::from(d.paper_density());
        crate::dims3d::draw_projected_kept(m, level, &k, &look, mm, &mut d, witnesses);
        d.own(None);
    }
    let crop = Crop::of(m, key).filter(|_| !up);
    // Grids stop at the crop's edge on their own, and annotation is whole or not there: the rest is cut. Turned with its scope
    // box, the plan is turned on screen as much, so its corners stand square there too.
    if let Some(c) = crop {
        let px = c.corners().map(|p| d.view.px(p));
        let lo = px.iter().fold((f32::INFINITY, f32::INFINITY), |a, p| (a.0.min(p.0), a.1.min(p.1)));
        let hi = px.iter().fold((f32::NEG_INFINITY, f32::NEG_INFINITY), |a, p| (a.0.max(p.0), a.1.max(p.1)));
        d.crop(lo, hi, |o| {
            o.and_then(|id| m.elements.get(id)).is_some_and(|e| {
                matches!(
                    e,
                    Element::Grid(_)
                        | Element::Room(_)
                        | Element::Dimension(_)
                        | Element::Dimension3D(_)
                        | Element::Tag(_)
                        | Element::Circuit(_)
                        | Element::Text(_)
                        | Element::Annotation(_)
                        | Element::Table(_)
                        | Element::Spot(_)
                        | Element::NorthArrow(_)
                        | Element::Elevation(_)
                )
            })
        });
    }
    d.owner = None;
    d.by_category(|o, sub| style_of(m, o, sub));
    crate::graphics::dress(&look, &mut d);
    if let Some(g) = crate::graphics::graphics_of(m, key) {
        linework(&mut d, m, &g.linework);
    }
    d.fade_owned(underlay, look.fade());
    d.weigh(|o| annotates(m, o));
    d.apply_set(m, m.pen_set(key), false);
    d.apply_graphics(m, m.guid(key));
    if !m.project_layers.display_order.is_empty() {
        let cut = plan_range_of(m, key, level, up).cut;
        let mut ranks = std::collections::HashMap::new();
        let mut heights = std::collections::HashMap::new();
        d.reorder(|id, pass| {
            if let Some(id) = id {
                if crate::link::is_linked(id) || underlay.contains(&id) {
                    return 0;
                }
                if let Some(k) = *ranks.entry(id).or_insert_with(|| {
                    let k = m.draw_key(id)?;
                    match m.elements.get(id)? {
                        Element::Floor(f) if !up && f.slope == 0. && f.shape.is_empty() && floor_cover_pen(m, id).is_some() => {
                            let top = m.elevation(f.level) + f.offset;
                            // Only a range-based slab has a section contour.
                            // A footprint shown on explicit stories keeps its
                            // position under higher covers as the cut moves.
                            let rank = if top > cut + TOL
                                && top - m.floor_depth(f) < cut - TOL
                                && m.plan_stories(id) == crate::project_layers::Stories::Relevant
                            {
                                crate::display_order::sort_key(m.display_level(id)?, 7)
                            } else {
                                k
                            };
                            heights.insert(id, (rank, top));
                            return Some(rank);
                        }
                        // Column sections remain visible through a coincident cover
                        // at the same level. An explicitly higher mask still wins.
                        Element::Column(_) | Element::StructuralColumn(_) if !up => {
                            return Some(crate::display_order::sort_key(m.display_level(id)?, 7));
                        }
                        _ => {}
                    }
                    Some(k)
                }) {
                    return k;
                }
            }
            if pass >= stage::REGION {
                u8::MAX
            } else if pass <= stage::ROOM_FILL {
                0
            } else {
                crate::display_order::sort_key(7, 3)
            }
        });
        d.stack_floor_covers(&heights);
    }
    if titled {
        let mut title = m.view_name(key).map_or_else(String::new, str::to_string);
        if up {
            title = format!("{title} ({})", m.language.word("Ceiling Plan"));
        }
        let at = (24.0 + font::width(&title, 16.0) / 2.0, view.height as f32 - 26.0);
        d.text_turned(&title, at, 16.0, 0.0, INK);
    }
    // What a plan drawn again needs is kept with the draw before it is finished.
    d.stages = Vec::new();
    d.drawers = Vec::new();
    d
}

/// Whether element `e`, its lowest point at `bottom`, is one a plan of range `r` shows over its cut plane: of a category it
/// shows there (casework, generic models), all of it over the cut and some under the top.
fn over_cut(m: &Model, e: &Element, r: &PlanRange, bottom: f64) -> bool {
    r.cut < bottom && bottom <= r.top && crate::view_range::shown_over_cut(crate::graphics::category_of(m, e))
}

/// A door or a window all of it over a plan's cut plane and under its top, in a wall the plane cuts: seen from below, its
/// jambs across the wall and a line along it between them, in projection; the wall isn't opened.
fn opening_over(d: &mut Drawing, m: &Model, w: &Wall, h: walls::Hole, r: &PlanRange, entire: bool) {
    if !entire && !(r.cut < h.bottom && h.bottom <= r.top) {
        return;
    }
    let (axis, (ext, int)) = (w.axis(), walls::faces(m, w));
    let part = d.part;
    d.part(Part::Projection);
    for s in [h.s0, h.s1] {
        d.line(&[axis.at(s, int), axis.at(s, ext)], BY_CATEGORY, INK, false);
    }
    d.line(&axis.points(h.s0, h.s1, (ext + int) / 2.0), BY_CATEGORY, INK, false);
    d.part(part);
}

/// Whether a plan of range `r` sees toposolid `t` of another level from above: none, where it doesn't; else whether it is in
/// the underlay.
fn toposolid_seen(m: &Model, t: &crate::model::Toposolid, r: &PlanRange) -> Option<bool> {
    let (lo, hi) = m
        .toposolid_faces(t)
        .into_iter()
        .flat_map(|(ring, p)| ring.into_iter().map(move |q| p.at(q)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    match r.zone(lo, hi)? {
        Zone::Projection => Some(false),
        Zone::Underlay => Some(true),
        Zone::Above | Zone::Cut => None,
    }
}

/// A component's actual lettering, in its own axes. As for an annotation's editing frame,
/// coordinates are millimetres with y down. Paper text follows the plan's scale.
pub fn symbol_label_layout(d: &Drawing, m: &Model, mark: &crate::object::Mark) -> Option<(crate::text::Layout, NoteFrame)> {
    let crate::object::Mark::Label { at, .. } = mark else { return None };
    let px = d.view.scale.max(1e-9) as f32;
    let paper = sheet::DENSITY as f32 * d.paper;
    let (_, shaped, frame) = placed_label(m, mark, (at.0 as f32, -at.1 as f32), d.view.scale as f32 / px, paper / px, 0.)?;
    Some((shaped, frame))
}

/// The object editors pick in reverse paint order, keeping the index of the source symbol.
/// For an ordinary component without display priorities only its typed labels take a click here.
pub fn component_symbol_at(
    d: &Drawing,
    m: &Model,
    object: &crate::object::ObjectDefinition,
    values: &std::collections::BTreeMap<String, crate::object::Val>,
    detail: crate::graphics::Detail,
    q: P2,
) -> Option<usize> {
    use crate::object::Mark;
    if object.is_paper() {
        return None;
    }
    let label = |mark: &Mark| {
        let (shaped, frame) = symbol_label_layout(d, m, mark)?;
        let (x, y) = frame.mm((q.0 as f32, -q.1 as f32));
        Some((0.0..=shaped.width).contains(&x) && (0.0..=shaped.height).contains(&y))
    };
    if object.symbols.iter().all(|symbol| symbol.order.is_none()) {
        return object.symbols.iter().enumerate().rev().find_map(|(i, symbol)| {
            symbol.text.as_ref()?.text_type.as_ref()?;
            let mark = object.symbol_mark(i, values, Some(detail)).ok()??;
            label(&mark)?.then_some(i)
        });
    }
    let shown = object.symbols_indexed(values, detail).ok()?;
    let ordered = shown.iter().any(|(_, (_, _, ink))| ink.order.is_some());
    let reach = 4. / d.view.scale.max(1e-9);
    let near = |path: &[P2]| path.windows(2).any(|w| geom::dist_to_segment(q, w[0], w[1]) <= reach);
    layered(&shown, |(_, (mark, _, ink))| (mark, ink.order)).into_iter().rev().find_map(|(i, (mark, ..))| {
        let hit = match mark {
            Mark::Label { .. } => label(mark).unwrap_or_else(|| ordered && symbol_lettering(mark).iter().any(|line| near(line))),
            _ if !ordered => false,
            Mark::Dot { centre, radius } => centre.dist(q) <= *radius,
            Mark::Line(path) => near(path),
            Mark::Fill { rings, .. } | Mark::Mask(rings) => rings.iter().filter(|ring| geom::contains(ring, q)).count() % 2 == 1,
        };
        hit.then_some(*i)
    })
}

/// The same oriented text box that the plan draws, for picking and crossing selections in either Object Editor.
pub fn symbol_label_paths(d: &Drawing, m: &Model, mark: &crate::object::Mark) -> Vec<Vec<P2>> {
    let Some((shaped, frame)) = symbol_label_layout(d, m, mark) else { return symbol_lettering(mark) };
    let corner = |q| {
        let (x, y) = frame.px(q);
        P2(f64::from(x), -f64::from(y))
    };
    let (w, h) = (shaped.width, shaped.height);
    vec![[(0., 0.), (w, 0.), (w, h), (0., h), (0., 0.)].map(corner).to_vec()]
}

/// Choose the ink after the whole label has been shaped, wrapped and aligned.
/// Both the text primitive and its fallback keep the same glyph positions.
fn mixed_lettering(
    d: &mut Drawing,
    layout: &crate::text::Layout,
    frame: NoteFrame,
    color: Rgb,
    base: Option<u8>,
    pens: &[crate::object::LabelPen],
) {
    let pen = |index: usize| {
        let i = pens.partition_point(|p| p.to <= index);
        pens.get(i).filter(|p| p.from <= index).map_or(base, |p| p.pen)
    };
    for line in &layout.lines {
        for chars in line.chars.chunk_by(|a, b| pen(a.index) == pen(b.index)) {
            let (Some(first), Some(last)) = (chars.first(), chars.last()) else { continue };
            let span = crate::text::Line {
                left: first.x,
                start: first.index,
                end: last.index + 1,
                top: line.top,
                baseline: line.baseline,
                width: last.x + last.advance - first.x,
                chars: chars.to_vec(),
            };
            let one = crate::text::Layout {
                font: layout.font.clone(),
                size: layout.size,
                width_factor: layout.width_factor,
                lines: vec![span],
                width: layout.width,
                height: layout.height,
            };
            let start = d.prims.len();
            lettering(d, &one, frame, color);
            if let Some(index) = pen(first.index) {
                d.parts[start..].fill(Part::IndexedPen(index));
            }
        }
    }
}

/// An object's plan marks, in the model's axes, each in its symbol's colour (none, ink) and pen (none, the element's): its
/// fills first, under the rest, as a drafting filled region's patterns are drawn (`fill_pattern`); then its lines and lettering
/// in the category's pen, its dots solid. A mask is paper, or what the pen of its own makes of it. A view's override of the
/// element or its subcategory that sets a colour recolours them all ([`crate::graphics::Look::dress`]), a symbol's colour
/// included, and halftone fades them.
fn marks(d: &mut Drawing, m: &Model, marks: &[(crate::object::Mark, crate::object::Ink)]) {
    use crate::object::{Ground, Mark};
    for (mark, own) in layered(marks, |(mark, ink)| (mark, ink.order)) {
        let ink = own.color.map_or(INK, |[r, g, b]| Rgb(r, g, b));
        let mut begin = d.prims.len();
        match mark {
            Mark::Fill { rings, pattern, origin, x, ground: None, .. } => {
                let regions = crate::object::fill_profile(rings).map(|profile| profile.regions).unwrap_or_default();
                fill_mark(d, m, &regions, pattern.as_deref(), (*origin, *x), ink);
            }
            Mark::Fill { rings, pattern, origin, x, ground: Some(ground), .. } => {
                let regions = crate::object::mask_regions(rings);
                let under = match ground {
                    Ground::Paper => Part::Paper,
                    Ground::Pen(pen) => Part::PaperPen(*pen),
                };
                hide(d, &regions, under);
                begin = d.prims.len();
                fill_mark(d, m, &regions, pattern.as_deref(), (*origin, *x), ink);
            }
            Mark::Mask(rings) => hide(d, &crate::object::mask_regions(rings), Part::Paper),
            Mark::Line(pts) => {
                let style = own.style.as_deref().and_then(|name| m.line_styles.get(name));
                match style.and_then(|style| m.line_patterns.get(style.pattern.as_ref()?)) {
                    Some(pattern) => d.patterned(pts, pattern, ink),
                    None => d.line(pts, BY_CATEGORY, ink, false),
                }
            }
            Mark::Label { at, layout, .. } => {
                let paper = sheet::DENSITY as f32 * d.paper;
                if let Some((t, shaped, frame)) = placed_label(m, mark, d.view.px(*at), d.view.scale as f32, paper, d.view.angle) {
                    let [r, g, b] = own.color.unwrap_or(t.color);
                    let color = Rgb(r, g, b);
                    if layout.pens.is_empty() {
                        lettering(d, &shaped, frame, color);
                    } else {
                        mixed_lettering(d, &shaped, frame, color, own.pen, &layout.pens);
                        begin = d.prims.len();
                    }
                    if t.border {
                        let [l, top, r, b] = shaped.border_frame(&t);
                        let ring = [(l, top), (r, top), (r, b), (l, b)].into_iter().map(|p| frame.px(p)).collect();
                        d.stroke(ring, t.border_pen, color, None, true);
                    }
                } else {
                    if let Some(name) = &layout.name {
                        note_once(d, format!("symbol text type `{name}` is missing, using stroke lettering"));
                    }
                    for line in symbol_lettering(mark) {
                        d.line(&line, BY_CATEGORY, ink, false);
                    }
                }
            }
            Mark::Dot { centre, radius } => d.fill(&[crate::object::disc(*centre, *radius)], ink),
        }
        if let Some(pen) = own.pen {
            let hides = matches!(mark, Mark::Mask(_));
            d.parts[begin..].fill(if hides { Part::PaperPen(pen) } else { Part::IndexedPen(pen) });
        }
    }
}

/// What `regions` enclose, hidden as `under` says: by the paper or by a pen's colour.
fn hide(d: &mut Drawing, regions: &[geom::Region], under: Part) {
    let saved = std::mem::replace(&mut d.part, under);
    for region in regions {
        let pieces = walls::minus_each(vec![region.outer.clone()], &region.holes);
        d.fill(&pieces, PAPER);
    }
    d.part = saved;
}

/// Within an explicit display level, fills precede line work and lettering. Each class keeps
/// source order. Unspecified marks retain their relative order, including mask boundaries.
fn layered<T>(marks: &[T], key: impl Fn(&T) -> (&crate::object::Mark, Option<u8>)) -> Vec<&T> {
    use crate::object::Mark;
    let hides = |mark: &Mark| matches!(mark, Mark::Mask(_) | Mark::Fill { ground: Some(_), .. });
    let mut order: Vec<_> = marks.iter().collect();
    if order.len() < 2 {
        return order;
    }
    let mut plain = 0;
    if order.iter().any(|item| key(item).1.is_some()) {
        // Keep unspecified marks together on top. A mask at an explicit level must not
        // split the ordinary sequence or reorder two marks with equal priority.
        order.sort_by_key(|item| {
            let (mark, level) = key(item);
            let Some(level) = level else { return (50, 3) };
            let class = match mark {
                Mark::Mask(_) | Mark::Fill { .. } | Mark::Dot { .. } => 0,
                Mark::Line(_) => 1,
                Mark::Label { .. } => 2,
            };
            (level, class)
        });
        plain = order.partition_point(|item| key(item).1.is_some());
    }
    for layer in order[plain..].chunk_by_mut(|_, next| !hides(key(next).0)) {
        layer.sort_by_key(|item| match key(item).0 {
            mark if hides(mark) => 0,
            Mark::Fill { .. } => 1,
            _ => 2,
        });
    }
    order
}

/// A door or window keeps the subcategory of each visible symbol through ordering.
fn opening_marks(d: &mut Drawing, m: &Model, shown: &[crate::object::Tagged]) {
    for (mark, sub, ink) in layered(shown, |(mark, _, ink)| (mark, ink.order)) {
        d.sub(*sub);
        marks(d, m, &[(mark.clone(), ink.clone())]);
    }
    d.sub(None);
}

/// A component object's fill symbol: its rings nested as a drafting filled region's sketch is (`regions`), each outline less
/// its holes filled with fill pattern `pattern` of the project (none, or one it doesn't have, solid) in `color`,
/// the pattern from `placed`'s origin along its x. A fill takes the view's fill colour override, a pattern's lines its line
/// colour, as a symbol's lines do; rings that don't solve draw nothing.
fn fill_mark(d: &mut Drawing, m: &Model, regions: &[geom::Region], pattern: Option<&str>, placed: (P2, P2), color: Rgb) {
    let solid = crate::fills::FillPattern::default();
    let p = match pattern {
        None => &solid,
        Some(name) => m.fill_patterns.get(name).unwrap_or_else(|| {
            let note = format!("an object's fill names fill pattern `{name}`, which the project doesn't have, so it is filled solid");
            if d.notes.len() < 32 && !d.notes.contains(&note) {
                d.notes.push(note);
            }
            &solid
        }),
    };
    let (origin, x) = placed;
    let angle = (x.1 - origin.1).atan2(x.0 - origin.0).to_degrees();
    let part = std::mem::replace(&mut d.part, Part::Projection);
    for region in regions {
        let rings: Vec<Vec<P2>> = std::iter::once(region.outer.clone()).chain(region.holes.iter().cloned()).collect();
        let pieces = walls::minus_each(vec![region.outer.clone()], &region.holes);
        if p.is_solid() && p.ink_coverage().is_none() {
            d.fill(&pieces, color);
        } else {
            fill_pattern(d, m, p, &rings, &pieces, color, (origin, angle));
        }
    }
    d.part = part;
}

/// Whether a plan at `detail` cutting at height `cut` draws `p`, as its form's Visibility Settings say (F8): where it has
/// none, always.
fn symbol_lines(d: &mut Drawing, m: &Model, begin: usize, s: &crate::project_layers::PlanSymbol) {
    use crate::project_layers::Representation;
    let style = s.line_style.as_ref().and_then(|k| m.line_styles.get(k));
    if style.is_none() && s.pen.is_none() && s.display != Representation::Overhead {
        return;
    }
    let paper = sheet::DENSITY as f32 * d.paper;
    for i in begin..d.prims.len() {
        if let Prim::Line { dash, .. } = &mut d.prims[i] {
            if let Some(st) = style {
                *dash = st.pattern.as_ref().and_then(|n| m.line_patterns.get(n)).and_then(|p| p.dash(p.density(paper, d.view.scale)));
            } else if s.display == Representation::Overhead {
                *dash = Some(vec![2.8 * paper, 1.4 * paper]);
            }
            if let Some(pen) = s.pen {
                d.parts[i] = Part::IndexedPen(pen);
            }
        }
    }
}

fn plan_draws(p: &crate::object::Piece, detail: Detail, cut: f64) -> bool {
    p.vis.is_none_or(|v| v.in_plan(detail, p.bottom < cut && cut < p.top))
}

/// A component seen from above: each of its forms' outlines, but where a higher form covers it (a
/// table's top over its legs).
fn component(d: &mut Drawing, m: &Model, pieces: &[crate::object::Piece], no_fill: bool) {
    if !no_fill && pattern_style(d, false).is_some() {
        for p in pieces {
            let own = walls::minus_each(vec![p.outline.clone()], &p.holes);
            let visible = walls::minus_each(own, pieces.iter().filter(|q| q.top > p.top + 1e-6).map(|q| &q.outline));
            override_patterns(d, m, &visible, false, (P2(0.0, 0.0), 0.0));
        }
    }
    for (i, p) in pieces.iter().enumerate() {
        // Its outline and the holes in it (a sweep round a closed path).
        for (a, b) in std::iter::once(&p.outline).chain(&p.holes).flat_map(|r| geom::ring_edges(r)) {
            let len = a.dist(b);
            if len < 1e-9 {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            let mut hidden: Vec<(f64, f64)> = pieces
                .iter()
                .enumerate()
                .filter(|(j, q)| *j != i && q.top > p.top + 1e-6)
                .flat_map(|(_, q)| view3d::crossings(&q.outline, a, u))
                .map(|(s0, s1)| (s0.max(0.0), s1.min(len)))
                .filter(|(s0, s1)| s1 > s0)
                .collect();
            hidden.sort_by(|x, y| x.0.total_cmp(&y.0));
            let mut at = 0.0;
            for (s0, s1) in hidden {
                if s0 > at {
                    d.line(&[a + u * at, a + u * s0], BY_CATEGORY, INK, false);
                }
                at = f64::max(at, s1);
            }
            if at < len {
                d.line(&[a + u * at, b], BY_CATEGORY, INK, false);
            }
        }
    }
}

/// The outlines of the holes shafts cut in a floor's or a ceiling's slabs.
/// The holes in plan that the voids of the components on face `seen` of floor, ceiling or roof `id` cut it with
/// ([`Model::hosted_voids`]): each void's slice a millimetre inside that face, under its middle, which is what a plan looking
/// at that face sees of it. None where nothing on its faces has voids that reach that far.
fn slab_holes(m: &Model, id: Id, seen: crate::hosting::FaceRole) -> Vec<Vec<P2>> {
    let Some(g) = m.elements.guid(id) else { return Vec::new() };
    let inward = if seen == crate::hosting::FaceRole::Top { -1.0 } else { 1.0 };
    view3d::host_holes(m, id, |q| m.face_at(g, seen, [q.0, q.1]).filter(|a| a.on).map(|a| a.point[2] + inward))
}

/// `pieces` less each of `holes`: convex pieces where there are any, else as they are.
fn less_holes(pieces: Vec<Vec<P2>>, holes: &[Vec<P2>]) -> Vec<Vec<P2>> {
    walls::minus_each(pieces, holes)
}

/// Draw the remaining surface as each slab is cut. Even without a fill, keep the shafts that
/// actually cut it, once each, for their outlines after the host's own edges.
fn slab_pieces(
    m: &Model,
    slabs: impl Iterator<Item = (Vec<[f64; 3]>, f64, bool)>,
    cut_by: &[Vec<P2>],
    no_fill: bool,
    mut draw: impl FnMut(Vec<P2>, &[[f64; 3]], bool),
) -> std::collections::BTreeSet<Id> {
    let mut cut = std::collections::BTreeSet::new();
    for (face, rise, on_surface) in slabs {
        let (pieces, shafts) = m.less_shafts(&face, rise);
        cut.extend(shafts);
        if !no_fill {
            for piece in less_holes(pieces, cut_by) {
                draw(piece, &face, on_surface);
            }
        }
    }
    cut
}

fn shaft_outlines(d: &mut Drawing, m: &Model, cut: std::collections::BTreeSet<Id>) {
    for id in cut {
        if let Some(Element::Shaft(sh)) = m.elements.get(id) {
            d.line(&sh.boundary, Pen::PROJECTION, FAINT, true);
            for hole in &sh.openings {
                d.line(hole, Pen::PROJECTION, FAINT, true);
            }
        }
    }
}

/// A slope arrow from `tail` up to `head`, and its slope beside its middle.
fn slope_arrow(d: &mut Drawing, tail: P2, head: P2, slope: f64) {
    d.line(&[tail, head], Pen::PROJECTION, INK, false);
    let (a, b) = (d.view.px(tail), d.view.px(head));
    let (x, y) = arrow(d, a, b);
    let text = format!("{}°", figure(slope));
    // Beside it, to its left on screen.
    let clear = font::width(&text, d.px(10.0)) / 2.0 * y.abs() + d.px(6.0) * x.abs() + d.px(4.0);
    d.text(&text, ((a.0 + b.0) / 2.0 + y * clear, (a.1 + b.1) / 2.0 - x * clear), d.px(10.0), INK);
}

/// What of `rings`, cut by a section, lies under the line `from` and over the line `to`. Pieces side by side that fill the band are
/// one, so its pattern runs on and no seam shows between them.
fn band_parts(rings: &[Vec<P2>], from: Option<impl Fn(f64) -> f64>, to: Option<impl Fn(f64) -> f64>) -> Vec<Vec<P2>> {
    let mut parts = Vec::new();
    for r in rings {
        let mut part = r.clone();
        if let Some(from) = &from {
            part = geom::clip(&part, |q| from(q.0) - q.1);
        }
        if let Some(to) = &to {
            part = geom::clip(&part, |q| q.1 - to(q.0));
        }
        if part.len() >= 3 && geom::area(&part).abs() > 1e-6 {
            parts.push(part);
        }
    }
    parts.sort_by(|a, b| {
        let left = |r: &[P2]| r.iter().fold(f64::INFINITY, |x, q| x.min(q.0));
        left(a).total_cmp(&left(b))
    });
    let mut out: Vec<Vec<P2>> = Vec::new();
    for part in parts {
        let joined = out.last().and_then(|last| {
            let ([a0, b0, b1, a1], [c0, d0, d1, c1]) = (quad(last)?, quad(&part)?);
            let near = |p: P2, q: P2| p.dist(q) < 1e-3;
            let level = |p: P2, q: P2, r: P2| ((q.1 - p.1) * (r.0 - p.0) - (r.1 - p.1) * (q.0 - p.0)).abs() < 1e-3 * (r.0 - p.0).max(1.0);
            (near(b0, c0) && near(b1, c1) && level(a0, b0, d0) && level(a1, b1, d1)).then(|| vec![a0, d0, d1, a1])
        });
        match (joined, out.last_mut()) {
            (Some(joined), Some(last)) => *last = joined,
            _ => out.push(part),
        }
    }
    out
}

/// A shaft cut in plan: its outline, and the diagonals of its box across it.
fn shaft(d: &mut Drawing, ring: &[P2], openings: &[Vec<P2>], symbol: bool, axes: bool) {
    d.line(ring, BY_CATEGORY, INK, true);
    for hole in openings {
        d.line(hole, BY_CATEGORY, INK, true);
    }
    let Some((lo, hi)) = bounds(ring) else { return };
    if axes {
        let c = (lo + hi) * 0.5;
        d.dashed(&[P2(lo.0, c.1), P2(hi.0, c.1)], Pen::PROJECTION, INK, false);
        d.dashed(&[P2(c.0, lo.1), P2(c.0, hi.1)], Pen::PROJECTION, INK, false);
    }
    if !symbol {
        return;
    }
    for (from, to) in [(lo, hi), (P2(lo.0, hi.1), P2(hi.0, lo.1))] {
        let u = (to - from).unit();
        // Off the box's corners by a hair: a diagonal through them touches two edges at a point the crossings' pairing
        // loses, leaving one of the two diagonals out.
        let nudge = u.perp() * 0.01;
        let from = from + nudge;
        for (s0, s1) in view3d::crossings(ring, from - u, u) {
            d.line(&[from - u + u * s0, from - u + u * s1], Pen::PROJECTION, INK, false);
        }
    }
}

/// How far apart a cut pattern's lines are, px of a sheet's drawing: a drafting pattern, 1.2 mm on the paper whatever the
/// scale, and zoomed as the paper is.
const GAP: f64 = 6.0;

/// How far apart a surface pattern's lines are, mm: a model pattern, its tiles and courses their
/// size in the building (a tile 200 mm square, a brick 250 by 100).
const MODULE: f64 = 100.0;

/// How wide a layer is to be, px of a sheet's drawing, to show its pattern: 0.8 mm on the paper (an 80 mm layer at 1 : 100),
/// whatever the zoom; narrower, it's filled instead.
const PATTERN_ROOM: f64 = 4.0;

/// Whether the boxes round two sets of points overlap: the quick test before the exact one.
fn boxes_meet(a: &[P2], b: &[P2]) -> bool {
    let bounds = |pts: &[P2]| {
        pts.iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), q| {
            (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
        })
    };
    let ((alo, ahi), (blo, bhi)) = (bounds(a), bounds(b));
    alo.0 <= bhi.0 && blo.0 <= ahi.0 && alo.1 <= bhi.1 && blo.1 <= ahi.1
}

/// Framing `f`'s members in plan, in its structure layer `layer` (whose band the caller has cleared): each the cut plane at
/// `cut` passes through filled, in its material's cut pattern where it holds one, and outlined.
fn members_cut(d: &mut Drawing, m: &Model, f: &crate::framing::Framing, layer: &Layer, cut: f64, columns: &[&[P2]]) {
    let layer = Layer { material: f.material.clone(), ..layer.clone() };
    d.sub(Some("framing"));
    // Each ply cut on its own, outlined: a doubled stud shows as two.
    for member in f.members.iter().flat_map(crate::framing::edit::plies) {
        let Some([s0, s1]) = member.cut_at(cut) else { continue };
        let [a0, a1] = member.across;
        let ring = vec![f.at(s0, a0), f.at(s1, a0), f.at(s1, a1), f.at(s0, a1)];
        let room = (s1 - s0).min(a1 - a0) * d.view.scale;
        for piece in outside_columns(vec![ring], columns) {
            if pattern_style(d, true).is_some() {
                d.fill(std::slice::from_ref(&piece), PAPER);
                override_patterns(d, m, std::slice::from_ref(&piece), true, (P2(0.0, 0.0), 0.0));
            } else {
                d.fill(std::slice::from_ref(&piece), POCHE);
            }
            cut_layer(d, m, &layer, &piece, f.x_axis, room);
            d.line(&piece, Pen::PROJECTION, INK, true);
        }
    }
    d.sub(None);
}

/// `rings` less the outlines of the columns the plan cuts (convex, a rectangle or a round one's polygon): what of a wall's layer
/// is not inside one.
fn outside_columns(rings: Vec<Vec<P2>>, columns: &[&[P2]]) -> Vec<Vec<P2>> {
    columns.iter().fold(rings, |rings, hole| {
        rings.into_iter().flat_map(|r| if boxes_meet(&r, hole) { geom::subtract_convex(&r, hole) } else { vec![r] }).collect()
    })
}

/// The parts of `line` outside the columns' outlines.
fn lines_outside_columns(line: &[P2], columns: &[&[P2]]) -> Vec<Vec<P2>> {
    columns.iter().fold(vec![line.to_vec()], |lines, hole| {
        lines.into_iter().flat_map(|l| if boxes_meet(&l, hole) { geom::line_outside_convex(&l, hole) } else { vec![l] }).collect()
    })
}

/// A slanted compound wall's layers where a section's line (from `start`, running `u`) cuts it, `cut` its pieces there in the
/// section's `[along, up]`: each layer the part of them between where the line crosses the layer's two boundaries, which lean
/// across the section with it; a thin line up each boundary between two, within the cut. A straight wall's boundaries are
/// planes, crossed as whole lines from its foot to its top, so a cut of its leaning top alone is layered too; a curved one's are
/// cones, crossed along its length in bands of height, each joined straight. Where the line runs along a straight one's, or
/// crosses a curved one's a different number of times at a band's bottom and top, that part stays in poché.
fn leaning_layers(
    d: &mut Drawing,
    m: &Model,
    (wall, w): (Id, &crate::model::Wall),
    layers: &[Layer],
    (start, u): (P2, P2),
    cut: &[Vec<P2>],
    look: &Look,
) {
    let (foot, head) = (m.base_z(w), m.top_z(w));
    if !(head - foot).is_finite() || head - foot <= 1e-6 {
        return;
    }
    let axis = w.axis();
    let wide = 1.0 / w.slant.clamp(-walls::MAX_SLANT, walls::MAX_SLANT).to_radians().cos();
    // How far along the line it crosses each boundary at height `z`.
    let crossings = |z: f64| -> Vec<Vec<f64>> {
        if axis.arc().is_none() {
            let (a, b) = (axis.start, axis.end);
            return walls::boundaries(m, w)
                .into_iter()
                .map(|off| {
                    let off = off * wide + walls::lean(m, w, z);
                    let (p, q) = (axis.at(0.0, off), axis.at(0.0, off) + (b - a).unit());
                    geom::line_intersection(start, start + u, p, q).map(|x| (x - start).dot(u)).into_iter().collect()
                })
                .collect();
        }
        walls::layer_geometry_at(m, wall, None, Some(z))
            .lines
            .iter()
            .map(|line| {
                let mut xs: Vec<f64> = line
                    .windows(2)
                    .filter_map(|seg| {
                        let &[p, q] = seg else { return None };
                        let x = geom::line_intersection(start, start + u, p, q).filter(|x| geom::dist_to_segment(*x, p, q) < 1e-6)?;
                        Some((x - start).dot(u))
                    })
                    .collect();
                xs.sort_by(f64::total_cmp);
                xs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
                xs
            })
            .collect()
    };
    // A straight wall's in one band, its top and foot run on to take in all it is cut; a curved one's in twelve, each halved
    // (up to four times) where the line crosses its boundaries unlike at its bottom and top, as it does by the wall's end.
    let (bands, splits) = if axis.arc().is_none() { (1, 0) } else { (12, 4) };
    let height = |i: usize| if i >= bands { head } else { foot + (head - foot) * i as f64 / bands as f64 };
    let mut todo: Vec<(f64, f64, u32)> = (0..bands).rev().map(|i| (height(i), height(i + 1), 0)).collect();
    // What lies on the side of the line from `p0` to `p1` that `toward` does.
    let side = |(p0, p1): (P2, P2), toward: P2| {
        let s = (p1 - p0).cross(toward - p0).signum();
        move |q: P2| s * (p1 - p0).cross(q - p0)
    };
    let mid = |(p0, p1): (P2, P2)| (p0 + p1) * 0.5;
    while let Some((z0, z1, split)) = todo.pop() {
        let (low, high) = (crossings(z0), crossings(z1));
        let n = low.first().map_or(0, Vec::len);
        if n == 0 || low.iter().chain(&high).any(|xs| xs.len() != n) {
            if split < splits {
                let half = (z0 + z1) / 2.0;
                todo.extend([(half, z1, split + 1), (z0, half, split + 1)]);
            }
            continue;
        }
        // Each boundary, once for each time the line crosses it: from the band's bottom to its top.
        let bounds: Vec<Vec<(P2, P2)>> =
            low.iter().zip(&high).map(|(a, b)| a.iter().zip(b).map(|(x0, x1)| (P2(*x0, z0), P2(*x1, z1))).collect()).collect();
        // The band of the cut: all of it in one band, else from its bottom to its top (the lowest and highest running on).
        let within = |r: &Vec<P2>| -> Vec<P2> {
            let r = if z0 > foot { geom::clip(r, |q| q.1 - z0) } else { r.clone() };
            if z1 < head { geom::clip(&r, |q| z1 - q.1) } else { r }
        };
        let pieces: Vec<Vec<P2>> = cut.iter().map(within).filter(|r| r.len() >= 3).collect();
        for (k, layer) in layers.iter().enumerate() {
            if look.hides_layer(layer.function) {
                continue;
            }
            let (Some(a), Some(b)) = (bounds.get(k), bounds.get(k + 1)) else { continue };
            for (&outer, &inner) in a.iter().zip(b) {
                let (within_outer, within_inner) = (side(outer, mid(inner)), side(inner, mid(outer)));
                // As thick as it is, in every band alike.
                let room = layer.thickness * d.view.scale;
                for r in &pieces {
                    let part = geom::clip(&geom::clip(r, within_outer), within_inner);
                    if part.len() >= 3 && geom::area(&part).abs() > 1e-6 {
                        cut_layer(d, m, layer, &part, P2(1.0, 0.0), room);
                    }
                }
            }
        }
        for (k, line) in bounds.iter().enumerate().skip(1).take(bounds.len().saturating_sub(2)) {
            if look.no_dividers.contains(&wall)
                || layers.get(k - 1).is_some_and(|l| look.hides_layer(l.function))
                || layers.get(k).is_some_and(|l| look.hides_layer(l.function))
            {
                continue;
            }
            for &(p0, p1) in line {
                let way = (p1 - p0).unit();
                for r in &pieces {
                    for (t0, t1) in view3d::crossings(r, p0, way) {
                        d.part(Part::Pattern);
                        d.line(&[p0 + way * t0, p0 + way * t1], Pen::PROJECTION, INK, false);
                        d.part(Part::Cut);
                    }
                }
            }
        }
    }
}

/// A layer where it's cut, along `ring`: where it's `room` px wide or more, its material's cut
/// pattern over the paper, its courses along unit `u`; else, unless it's its element's structure
/// (which stays poché), lighter.
fn cut_layer(d: &mut Drawing, m: &Model, layer: &Layer, ring: &[P2], u: P2, room: f64) {
    cut_layer_at(d, m, layer, ring, u, room, ring.first().copied().unwrap_or_default());
}

/// Wall hatches can have an instance pen, independently of the pens
/// assigned to the building material, wall contour and other walls.
pub(crate) fn wall_cut_pen(m: &Model, owner: Option<Id>) -> Option<u8> {
    let id = owner?;
    let Element::Wall(_) = m.elements.get(id)? else { return None };
    m.plan_symbol(id)?.fill_pen
}

fn cut_layer_at(d: &mut Drawing, m: &Model, layer: &Layer, ring: &[P2], u: P2, room: f64, origin: P2) {
    let over = pattern_style(d, true);
    // The paper's pixels: the layer as wide on it, and the pattern's lines as far apart, however near the view is.
    let paper = f64::from(d.paper);
    let room = if paper > 0.0 { room / paper } else { 0.0 };
    let gap = GAP * paper;
    if over.as_ref().is_some_and(|s| s.foreground.is_some()) {
        return;
    }
    let material = m.materials.get(&layer.material);
    let pattern = material.map_or(Pattern::None, |x| x.cut);
    let fill = material.and_then(|x| x.cut_pattern.as_ref()).and_then(|n| m.fill_patterns.get(n));
    let back = material
        .and_then(|x| x.cut_background.as_ref())
        .filter(|b| b.shows() && (gap >= 2.0 || b.fill.is_some() || b.pattern == Pattern::Solid));
    let ink = material.and_then(|x| x.cut_color).map_or(INK, |[r, g, b]| Rgb(r, g, b));
    let mut along = (P2(0.0, 0.0), u.1.atan2(u.0).to_degrees());
    if let Some(b) = material.and_then(|m| m.building.as_ref())
        && let Some(p) = fill
    {
        let fitted;
        let mut p = p;
        match b.orientation {
            crate::model::FillOrientation::Project => along.1 = 0.,
            crate::model::FillOrientation::Element => along.0 = origin,
            crate::model::FillOrientation::Layer => {
                along.0 = origin;
                // One repeat fits the skin. Use its full width, even on a fragment
                // clipped by a window. Convert paper lengths to model lengths once.
                let pitch = p.tile.as_ref().map(|t| t.axes[1].1.abs()).or_else(|| p.lines.first().map(|l| l.spacing)).unwrap_or_default();
                if pitch > 1e-8 && layer.thickness > 0. {
                    fitted = crate::fills::FillPattern { target: crate::fills::Target::Model, ..p.scaled(layer.thickness / pitch) };
                    p = &fitted;
                }
            }
        }
        let saved = d.part;
        if b.background != 0 && over.as_ref().is_none_or(|s| s.background.is_none()) {
            d.part = Part::Hatch { cut: true, background: true, pen: b.background.max(0) as u8 };
            d.fill(&[ring.to_vec()], PAPER);
        }
        let at = d.parts.len();
        fill_pattern(d, m, p, &[ring.to_vec()], &[ring.to_vec()], ink, along);
        let pen = wall_cut_pen(m, d.owner).unwrap_or(b.foreground);
        d.parts[at..].fill(Part::Hatch { cut: true, background: false, pen });
        d.part = saved;
        return;
    }
    let lines = pattern != Pattern::None && gap >= 2.0;
    // A picture in place of its patterns.
    let picture = material.and_then(|x| x.cut_image.as_ref()).and_then(|t| Sampler::new(t, [128; 3], &m.images));
    if let Some(s) = picture.filter(|_| room >= PATTERN_ROOM && d.detail == Detail::Fine) {
        image_fill(d, &s, ring, along);
        return;
    }
    if room >= PATTERN_ROOM && d.detail == Detail::Fine && (fill.is_some() || lines || back.is_some()) {
        if over.is_none() {
            d.fill(&[ring.to_vec()], PAPER);
        }
        if let Some(b) = back {
            let tint = b.color.map_or(INK, |[r, g, b]| Rgb(r, g, b));
            match b.fill.as_ref().and_then(|n| m.fill_patterns.get(n)) {
                Some(p) => fill_pattern(d, m, p, &[ring.to_vec()], &[ring.to_vec()], tint, along),
                None => hatch(d, ring, b.pattern, u, tint, gap / d.view.scale, P2(0.0, 0.0)),
            }
        }
        // A fill pattern of the project's, its courses along the layer; else one drawn in code.
        if let Some(p) = fill {
            fill_pattern(d, m, p, &[ring.to_vec()], &[ring.to_vec()], ink, along);
        } else if lines {
            hatch(d, ring, pattern, u, ink, gap / d.view.scale, P2(0.0, 0.0));
        }
    } else if layer.function != Function::Structure && over.is_none() {
        d.fill(&[ring.to_vec()], LIGHT_POCHE);
    }
}

/// What a 3D view's section box shows where it cuts element `owner` (one of its layers, where `layer` is one), over `ring` (mm,
/// in the box face's plane), as a section at 1 : `n` and `detail` shows it: the view's cut pattern override where it gives one,
/// else the layer's material's cut pattern, its courses along unit `u`. The colour a solid pattern fills it with, if one does,
/// and the strokes of the rest in their colours, mm in the same plane.
pub(crate) fn cap_fill(
    m: &Model,
    look: &Look,
    (owner, layer): (Id, Option<&Layer>),
    ring: &[P2],
    u: P2,
    (n, detail): (f64, Detail),
) -> (Option<Rgb>, Vec<([P2; 2], Rgb)>) {
    let (lo, hi) = ring.iter().fold((P2(f64::MAX, f64::MAX), P2(f64::MIN, f64::MIN)), |(lo, hi), q| {
        (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
    });
    let over = look.pattern_style(owner, true).cloned();
    if ring.len() < 3 || lo.0 > hi.0 || !(n.is_finite() && n > 0.0) || (over.is_none() && layer.is_none()) {
        return (None, Vec::new());
    }
    // A drawing as dense as a sheet's, of the paper the view stands for: its patterns spaced as they print.
    let scale = sheet::DENSITY / n;
    let side = |a: f64| ((a * scale).ceil() + 4.0).clamp(1.0, f64::from(u16::MAX)) as u32;
    let view =
        View { angle: 0.0, scale, cx: (lo.0 + hi.0) / 2.0, cy: (lo.1 + hi.1) / 2.0, width: side(hi.0 - lo.0), height: side(hi.1 - lo.1) };
    let mut d = Drawing::new(view);
    (d.paper, d.detail, d.owner) = (paper_of(n, scale), detail, Some(owner));
    if let Some(s) = over {
        std::sync::Arc::make_mut(&mut d.pattern_styles).insert(owner, [Default::default(), s]);
        override_patterns(&mut d, m, &[ring.to_vec()], true, (P2(0.0, 0.0), 0.0));
    } else if let Some(layer) = layer {
        // How wide the layer is: a strip's area over half its length round.
        let round: f64 = geom::ring_edges(ring).map(|(a, b)| a.dist(b)).sum();
        let room = if round > 0.0 { 2.0 * geom::area(ring).abs() / round * scale } else { 0.0 };
        let room = room.max(layer.thickness * scale);
        cut_layer(&mut d, m, layer, ring, u, room);
    }
    let (mut base, mut strokes) = (None, Vec::new());
    for (prim, part) in d.prims.iter().zip(&d.parts) {
        match prim {
            Prim::Fill { color, .. } if part.is_pattern() => base = Some(*color),
            // An image fill: its colour on average, a section box's cap being of one colour.
            Prim::Image { rgba, .. } if part.is_pattern() => base = average(rgba).or(base),
            Prim::Line { pts, color, .. } => {
                strokes.extend(pts.windows(2).filter_map(|w| Some(([view.mm(*w.first()?), view.mm(*w.get(1)?)], *color))))
            }
            _ => {}
        }
    }
    (base, strokes)
}

/// The average colour of the pixels of `rgba` that show.
fn average(rgba: &[u8]) -> Option<Rgb> {
    let (sum, n) = rgba
        .as_chunks::<4>()
        .0
        .iter()
        .filter(|p| p[3] > 0)
        .fold(([0_u64; 3], 0_u64), |(s, n), p| ([s[0] + u64::from(p[0]), s[1] + u64::from(p[1]), s[2] + u64::from(p[2])], n + 1));
    (n > 0).then(|| Rgb((sum[0] / n) as u8, (sum[1] / n) as u8, (sum[2] / n) as u8))
}

/// What material `x` shows on a surface over `piece`: its background, then its foreground over it, each in its colour, else in
/// `ink`, placed as `placed` says.
fn material_surface(d: &mut Drawing, m: &Model, x: &Material, piece: &[P2], ink: Rgb, placed: (P2, f64)) {
    if let Some(s) = x.surface_image.as_ref().and_then(|t| Sampler::new(t, x.color, &m.images)) {
        image_fill(d, &s, piece, placed);
        return;
    }
    let tint = |c: Option<[u8; 3]>| c.map_or(ink, |[r, g, b]| Rgb(r, g, b));
    let one = std::slice::from_ref;
    let piece = piece.to_vec();
    if let Some(b) = x.surface_background.as_ref().filter(|b| b.shows()) {
        match b.fill.as_ref().and_then(|n| m.fill_patterns.get(n)) {
            Some(p) => fill_pattern(d, m, p, one(&piece), one(&piece), tint(b.color), placed),
            None => surface(d, &piece, b.pattern, tint(b.color), placed),
        }
    }
    match x.surface_pattern.as_ref().and_then(|n| m.fill_patterns.get(n)) {
        Some(p) => fill_pattern(d, m, p, one(&piece), one(&piece), tint(x.surface_color), placed),
        None => surface(d, &piece, x.surface, tint(x.surface_color), placed),
    }
}

/// The most pixels a drawing's image fills cover between them; past it, the rest are filled in their pictures' average colour.
pub const MAX_IMAGE_FILL: usize = 8_000_000;

/// A picture laid over `ring` (mm), as image fill `s` says, placed as `placed` says (an origin, and degrees turned): the pixels
/// of the drawing inside the ring, each the colour of the picture there, as one picture over the ring's box on the view.
fn image_fill(d: &mut Drawing, s: &Sampler, ring: &[P2], placed: (P2, f64)) {
    if ring.len() < 3 {
        return;
    }
    // A fill outside this clip may become visible on the next resize.
    d.window_bound = true;
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    let pts: Vec<(f64, f64)> = ring.iter().map(|q| d.view.px(*q)).map(|(x, y)| (f64::from(x), f64::from(y))).collect();
    let (lo, hi) = pts
        .iter()
        .fold(((f64::MAX, f64::MAX), (f64::MIN, f64::MIN)), |(lo, hi), q| ((lo.0.min(q.0), lo.1.min(q.1)), (hi.0.max(q.0), hi.1.max(q.1))));
    // What of its box the view shows, whole pixels.
    let (x0, y0) = (lo.0.floor().max(0.0), lo.1.floor().max(0.0));
    let (x1, y1) = (hi.0.ceil().min(f64::from(d.view.width)), hi.1.ceil().min(f64::from(d.view.height)));
    if !(x0 < x1 && y0 < y1) {
        d.part = part;
        return;
    }
    let (w, h) = ((x1 - x0) as usize, (y1 - y0) as usize);
    if d.pictured.saturating_add(w * h) > MAX_IMAGE_FILL {
        d.fill(&[ring.to_vec()], s.average());
        let note = "a view holds more image fills than it draws at once, so some show their picture's average colour: zoom in".to_string();
        if d.notes.len() < 32 && !d.notes.contains(&note) {
            d.notes.push(note);
        }
        d.part = part;
        return;
    }
    d.pictured += w * h;
    let foot = 1.0 / d.view.scale.max(f64::MIN_POSITIVE);
    let (sin, cos) = placed.1.to_radians().sin_cos();
    let mut rgba = vec![0_u8; w * h * 4];
    let mut crossings = Vec::new();
    for (row, line) in rgba.chunks_exact_mut(w * 4).enumerate() {
        // Where the ring crosses the middle of this row of pixels, left to right: inside between each pair.
        let y = y0 + row as f64 + 0.5;
        crossings.clear();
        for (a, b) in pts.iter().zip(pts.iter().cycle().skip(1)) {
            if (a.1 <= y) != (b.1 <= y) {
                crossings.push(a.0 + (y - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        crossings.sort_by(f64::total_cmp);
        for [a, b] in crossings.as_chunks::<2>().0 {
            let (from, to) = ((a - x0 - 0.5).ceil().max(0.0) as usize, ((b - x0 - 0.5).floor() + 1.0).max(0.0) as usize);
            for col in from..to.min(w) {
                let q = d.view.mm(((x0 + col as f64 + 0.5) as f32, y as f32));
                let (dx, dy) = (q.0 - placed.0.0, q.1 - placed.0.1);
                let Rgb(r, g, b) = s.at(dx * cos + dy * sin, dy * cos - dx * sin, foot);
                if let Some(px) = line.get_mut(col * 4..col * 4 + 4) {
                    px.copy_from_slice(&[r, g, b, 255]);
                }
            }
        }
    }
    d.push(Prim::Image { at: (x0 as f32, y0 as f32), width: w as u32, height: h as u32, rgba, ink: false, angle: 0.0, source: None });
    d.part = part;
}

/// A pattern drawn small, to show in a list: whether it fills, and its lines, in a box `w` by `h`, y down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Swatch {
    pub solid: bool,
    pub lines: Vec<[P2; 2]>,
}

/// `pattern` as a [`Swatch`] `w` by `h` across.
pub fn pattern_swatch(pattern: Pattern, w: f64, h: f64) -> Swatch {
    if pattern == Pattern::Solid {
        return Swatch { solid: true, lines: Vec::new() };
    }
    if !(w.is_finite() && h.is_finite() && w >= 1.0 && h >= 1.0 && w <= 4096.0 && h <= 4096.0) {
        return Swatch::default();
    }
    let view = View { angle: 0.0, scale: 1.0, cx: w / 2.0, cy: h / 2.0, width: w.ceil() as u32, height: h.ceil() as u32 };
    let mut d = Drawing::new(view);
    let ring = [P2(0.0, 0.0), P2(w, 0.0), P2(w, h), P2(0.0, h)];
    hatch(&mut d, &ring, pattern, P2(1.0, 0.0), INK, SWATCH_GAP, P2(0.0, 0.0));
    let mut lines = Vec::new();
    for prim in &d.prims {
        if let Prim::Line { pts, .. } = prim {
            let at = |q: &(f32, f32)| P2(f64::from(q.0), f64::from(q.1));
            lines.extend(pts.windows(2).filter_map(|s| in_box([at(s.first()?), at(s.get(1)?)], w, h)));
        }
    }
    Swatch { solid: false, lines }
}

/// What of a line lies in the box `w` by `h`: a pattern's dashes start inside and may run past its edge.
fn in_box([a, b]: [P2; 2], w: f64, h: f64) -> Option<[P2; 2]> {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (mut from, mut to) = (0.0_f64, 1.0_f64);
    for (d, room) in [(-dx, a.0), (dx, w - a.0), (-dy, a.1), (dy, h - a.1)] {
        if d == 0.0 {
            if room < 0.0 {
                return None;
            }
        } else if d < 0.0 {
            from = from.max(room / d);
        } else {
            to = to.min(room / d);
        }
    }
    (from < to).then_some([P2(a.0 + dx * from, a.1 + dy * from), P2(a.0 + dx * to, a.1 + dy * to)])
}

/// A surface pattern over `ring`, where its lines are far enough apart to read: its courses turned by `placed`'s angle
/// and its lines started at its origin, as a named fill pattern's are — one paving over every piece of a shaped slab.
fn surface(d: &mut Drawing, ring: &[P2], pattern: Pattern, color: Rgb, (origin, angle): (P2, f64)) {
    // A solid one has no lines to run together.
    if pattern == Pattern::Solid || MODULE * d.view.scale >= GAP / 2.0 {
        let (sin, cos) = angle.to_radians().sin_cos();
        hatch(d, ring, pattern, P2(cos, sin), color, MODULE, origin);
    }
}

/// `pattern` over `ring` (model mm), as far as the view shows it: its lines `gap` mm apart, thin,
/// its courses along unit `u`; an insulation's zigzag along the ring's length, side to side.
fn hatch(d: &mut Drawing, ring: &[P2], pattern: Pattern, u: P2, color: Rgb, gap: f64, origin: P2) {
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    hatching(d, ring, pattern, u, color, gap, origin);
    d.part = part;
}

fn crosses_clip(ring: &[P2], lo: P2, hi: P2) -> bool {
    ring.iter().any(|q| q.0 < lo.0 || q.0 > hi.0 || q.1 < lo.1 || q.1 > hi.1)
}

fn hatching(d: &mut Drawing, ring: &[P2], pattern: Pattern, u: P2, color: Rgb, gap: f64, origin: P2) {
    // A clipped hatch may need more strokes when a dock uncovers its edge.
    let [lo, hi] = d.view.shown();
    if pattern != Pattern::None {
        d.window_bound |= crosses_clip(ring, lo, hi);
    }
    let ring = [(P2(1.0, 0.0), lo.0), (P2(-1.0, 0.0), -hi.0), (P2(0.0, 1.0), lo.1), (P2(0.0, -1.0), -hi.1)]
        .into_iter()
        .fold(ring.to_vec(), |r, (n, k)| geom::clip(&r, |q| q.dot(n) - k));
    if ring.len() < 3 || pattern == Pattern::None {
        return;
    }
    if pattern == Pattern::Solid {
        d.fill(&[ring], color);
        return;
    }
    let span = |dir: P2| ring.iter().map(|q| q.dot(dir)).fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
    let n = u.perp();
    let mut segment = |d: &mut Drawing, from: P2, dir: P2, s0: f64, s1: f64| {
        for (a, b) in view3d::crossings(&ring, from, dir) {
            let (a, b) = (a.max(s0), b.min(s1));
            if b > a {
                d.line(&[from + dir * a, from + dir * b], Pen::FINE, color, false);
            }
        }
    };
    // Lines along `dir`, `step` apart across it, `shift` along it from line to line.
    let lines = |d: &mut Drawing, dir: P2, step: f64, seg: &mut dyn FnMut(&mut Drawing, P2, P2, f64, f64)| {
        let ((a0, _), (c0, c1)) = (span(dir), span(dir.perp()));
        if (c1 - c0) / step > 2000.0 {
            return;
        }
        // Its lines lie where the pattern puts them all over the model, not at this ring's own extent: one paving over
        // every piece of a shaped slab, and turned as the view's origin and angle say.
        let on = origin.dot(dir.perp());
        let mut k = ((c0 - on) / step).ceil();
        while on + k * step <= c1 {
            seg(d, dir.perp() * (on + k * step) + dir * (a0 - 1.0), dir, f64::NEG_INFINITY, f64::INFINITY);
            k += 1.0;
        }
    };
    let turned = |deg: f64| {
        let (sin, cos) = deg.to_radians().sin_cos();
        P2(u.0 * cos - u.1 * sin, u.0 * sin + u.1 * cos)
    };
    match pattern {
        Pattern::None | Pattern::Solid => {}
        Pattern::Diagonal => lines(d, turned(45.0), gap, &mut segment),
        Pattern::Crosshatch => {
            lines(d, turned(45.0), gap * 1.4, &mut segment);
            lines(d, turned(-45.0), gap * 1.4, &mut segment);
        }
        Pattern::Horizontal => lines(d, u, gap, &mut segment),
        Pattern::Vertical => lines(d, n, gap, &mut segment),
        Pattern::Grid => {
            lines(d, u, gap * 2.0, &mut segment);
            lines(d, n, gap * 2.0, &mut segment);
        }
        // Courses along `u`, their joints staggered half a brick from course to course.
        Pattern::Brick => {
            lines(d, u, gap, &mut segment);
            let ((a0, a1), (c0, c1)) = (span(u), span(n));
            if (a1 - a0) / gap * (c1 - c0) / gap > 40_000.0 {
                return;
            }
            let mut k = (c0 / gap).floor();
            while k * gap <= c1 {
                let stagger = if (k as i64).rem_euclid(2) == 0 { 0.0 } else { gap * 1.25 };
                let mut j = ((a0 - stagger) / (gap * 2.5)).floor();
                while j * gap * 2.5 + stagger <= a1 {
                    let from = u * (j * gap * 2.5 + stagger) + n * (k * gap);
                    segment(d, from, n, 0.0, gap);
                    j += 1.0;
                }
                k += 1.0;
            }
        }
        // Stipple: a dot every so often, each nudged its own way.
        Pattern::Concrete => {
            let ((a0, a1), (c0, c1)) = (span(u), span(n));
            let step = gap * 1.3;
            if (a1 - a0) / step * (c1 - c0) / step > 40_000.0 {
                return;
            }
            let dot = 0.8 / d.view.scale;
            let mut k = (c0 / step).floor();
            while k * step <= c1 {
                let mut j = (a0 / step).floor();
                while j * step <= a1 {
                    let h = crate::model::mix((j as i64 as u64).wrapping_mul(0x9E37) ^ (k as i64 as u64));
                    let (x, y) = ((h & 0xffff) as f64 / 65535.0, ((h >> 16) & 0xffff) as f64 / 65535.0);
                    let at = u * ((j + x) * step) + n * ((k + y) * step);
                    if geom::contains(&ring, at) {
                        d.line(&[at, at + u * dot], Pen::STIPPLE, color, false);
                    }
                    j += 1.0;
                }
                k += 1.0;
            }
        }
        // A batt's zigzag along the ring's longer way, touching its sides.
        Pattern::Insulation => {
            let (along, across) = if span(u).1 - span(u).0 >= span(n).1 - span(n).0 { (u, n) } else { (n, u) };
            let ((a0, a1), (c0, c1)) = (span(along), span(across));
            let wave = (c1 - c0).max(gap);
            if (a1 - a0) / wave > 5000.0 {
                return;
            }
            let mut i = 0.0;
            while a0 + i * wave / 2.0 <= a1 {
                let side = |i: f64| if (i as i64).rem_euclid(2) == 0 { c0 } else { c1 };
                let (p, q) =
                    (along * (a0 + i * wave / 2.0) + across * side(i), along * (a0 + (i + 1.0) * wave / 2.0) + across * side(i + 1.0));
                let len = p.dist(q);
                if len > 0.0 {
                    segment(d, p, (q - p).unit(), 0.0, len);
                }
                i += 1.0;
            }
        }
    }
}

/// A ceiling in its reflected ceiling plan: its outline and its openings', the holes shafts cut in
/// it, and with a grid, its tiles: lines through its middle, a tile apart, stopping at the holes.
fn ceiling(d: &mut Drawing, m: &Model, id: Id, c: &Ceiling, no_fill: bool) {
    let slabs = m.ceiling_slabs(c).into_iter().map(|(face, rise)| (face, rise, true));
    // Its bottom layer's surface pattern, or the view's foreground and background.
    let material = m.type_layers("ceiling", &c.type_name).last().and_then(|l| m.materials.get(&l.material));
    // The holes the voids of what is on its faces cut it with, where they are just over its underside (T16b).
    let cut_by = slab_holes(m, id, crate::hosting::FaceRole::Bottom);
    // Keep the clipped polygons only for a tile grid that will actually be drawn.
    let grid = m
        .types
        .ceiling
        .get(&c.type_name)
        .zip(bounds(&c.boundary))
        .filter(|(t, (lo, hi))| t.grid > 0.0 && (hi.0 - lo.0).max(hi.1 - lo.1) / t.grid <= 2000.0);
    let mut pieces = Vec::new();
    let shafts = slab_pieces(m, slabs, &cut_by, no_fill, |piece, _, _| {
        let replaced = override_patterns(d, m, std::slice::from_ref(&piece), false, (P2(0.0, 0.0), 0.0));
        if !replaced && let Some(x) = material {
            material_surface(d, m, x, &piece, INK, (P2(0.0, 0.0), 0.0));
        }
        if !replaced && grid.is_some() {
            pieces.push(piece);
        }
    });
    for ring in std::iter::once(&c.boundary).chain(&c.openings).chain(&cut_by) {
        d.line(ring, BY_CATEGORY, INK, true);
    }
    shaft_outlines(d, m, shafts);
    let Some((t, (lo, hi))) = grid.filter(|_| !pieces.is_empty()) else { return };
    // ponytail: tiles square to the axes; a ceiling's own grid angle when rooms turn.
    let mid = (lo + hi) * 0.5;
    for (u, across, (a, b)) in
        [(P2(0.0, 1.0), P2(1.0, 0.0), (lo.0 - mid.0, hi.0 - mid.0)), (P2(1.0, 0.0), P2(0.0, 1.0), (lo.1 - mid.1, hi.1 - mid.1))]
    {
        let n = ((a / t.grid).ceil() as i64, (b / t.grid).floor() as i64);
        for k in n.0..=n.1 {
            // A micron off the grid: a line along an edge between two pieces (where a hole cuts the
            // ceiling up) pairs with neither and would vanish.
            let from = mid + across * (k as f64 * t.grid + 1e-3) - u * (hi - lo).length();
            for piece in &pieces {
                for (s0, s1) in view3d::crossings(piece, from, u) {
                    d.line(&[from + u * s0, from + u * s1], Pen::PROJECTION, INK, false);
                }
            }
        }
    }
}

/// The corners of the box around `ring`.
fn bounds(ring: &[P2]) -> Option<(P2, P2)> {
    let first = *ring.first()?;
    Some(ring.iter().fold((first, first), |(lo, hi), p| (P2(lo.0.min(p.0), lo.1.min(p.1)), P2(hi.0.max(p.0), hi.1.max(p.1)))))
}

/// Whether the segment from `p` to `q` passes through the box from `lo` to `hi`.
fn clips(p: (f32, f32), q: (f32, f32), lo: (f32, f32), hi: (f32, f32)) -> bool {
    let mm = |p: (f32, f32)| P2(f64::from(p.0), f64::from(p.1));
    clip(mm(p), mm(q), mm(lo), mm(hi)).is_some()
}

/// A view fitting `pts` into the image, leaving the margin free: see [`fit_by`].
fn fit_limits(pts: &[P2]) -> [P2; 2] {
    let lo = pts.iter().fold(P2(f64::MAX, f64::MAX), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
    let hi = pts.iter().fold(P2(f64::MIN, f64::MIN), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
    let (lo, hi) = if pts.is_empty() { (P2(-5000.0, -5000.0), P2(5000.0, 5000.0)) } else { (lo, hi) };
    [lo, hi]
}

fn fit(pts: &[P2], width: u32, height: u32, n: f64) -> View {
    let bounds = fit_limits(pts);
    fit_by(|_| bounds, width, height, n)
}

/// A view fitting what `extent` says is shown at a scale (px per mm) into the image, leaving the margin free: `MARGIN` px
/// round it, and as many times that as the annotation of a view at 1 : `n` is bigger than on screen ([`annotation_of`]), which
/// would otherwise outgrow it. The annotation's size and so the margin follow the scale the view comes out at, so that is
/// found by halving: the largest scale at which the view and its margin fit.
fn fit_by(extent: impl Fn(f64) -> [P2; 2], width: u32, height: u32, n: f64) -> View {
    let fits = |scale: f64| {
        let [lo, hi] = extent(scale);
        let room = |px: u32| (f64::from(px) - 2.0 * MARGIN * f64::from(annotation_of(n, scale)).max(1.0)).max(1.0);
        (hi.0 - lo.0).max(1000.0) * scale <= room(width) && (hi.1 - lo.1).max(1000.0) * scale <= room(height)
    };
    // A view is at least a metre across, so no scale is past a pixel to the mm of the image's smaller side.
    let (mut fits_at, mut too_big) = (0.0, f64::from(width.min(height).max(1)) / 1000.0);
    for _ in 0..48 {
        let mid = (fits_at + too_big) / 2.0;
        *(if fits(mid) { &mut fits_at } else { &mut too_big }) = mid;
    }
    let [lo, hi] = extent(fits_at);
    View { angle: 0.0, scale: fits_at, cx: (lo.0 + hi.0) / 2.0, cy: (lo.1 + hi.1) / 2.0, width, height }
}

/// A slab's cut piece in a section as its four corners, `[a0, b0, b1, a1]`: its bottom from left to right, then its top from
/// right to left, as an uncut slab's comes. One a void cut (a mesh's slice, its points in any order, with points along its
/// edges) is taken to its corners when it has two upright sides; a recess's or any other shape has none, and its layers are
/// not drawn.
fn quad(r: &[P2]) -> Option<[P2; 4]> {
    if let &[a0, b0, b1, a1] = r
        && a0.0 < b0.0
        && (a0.0 - a1.0).abs() < 1e-6
        && (b0.0 - b1.0).abs() < 1e-6
    {
        return Some([a0, b0, b1, a1]);
    }
    let n = r.len();
    let corners: Vec<P2> = (0..n)
        .filter(|&i| {
            let (a, b, c) = (r[(i + n - 1) % n], r[i], r[(i + 1) % n]);
            (b - a).cross(c - b).abs() > 1e-6 * (b - a).length().max(1.0) * (c - b).length().max(1.0)
        })
        .map(|i| r[i])
        .collect();
    // As it was before any void: four points in the order an uncut slab's come.
    let as_given = || if let &[a0, b0, b1, a1] = r { Some([a0, b0, b1, a1]) } else { None };
    let &[_, _, _, _] = corners.as_slice() else { return as_given() };
    let mut by_x = corners;
    by_x.sort_by(|p, q| p.0.total_cmp(&q.0));
    let (l, h) = (by_x[0..2].to_vec(), by_x[2..4].to_vec());
    if (l[0].0 - l[1].0).abs() > 1e-3 || (h[0].0 - h[1].0).abs() > 1e-3 || h[0].0 - l[0].0 < 1e-6 {
        return as_given();
    }
    let low = |v: &[P2]| if v[0].1 < v[1].1 { (v[0], v[1]) } else { (v[1], v[0]) };
    let ((a0, a1), (b0, b1)) = (low(&l), low(&h));
    Some([a0, b0, b1, a1])
}

/// Where the cut plane at height `cut` passes through `voids` in a wall along `axis` with faces `ext` and `int` off it: the
/// wall cleared there, inside its faces, so a void deeper than the wall clears no more than the wall and leaves the floor
/// beside it (the wall's outline has its own gap); its edges across the wall, the jambs.
fn wall_voids(d: &mut Drawing, axis: &Axis, (ext, int): (f64, f64), voids: &[Vec<[view3d::P3; 3]>], cut: f64, paint_gap: bool) {
    let off = |q: P2| axis.project(q).1;
    for ring in voids.iter().flat_map(|v| view3d::level_slice(v, cut)) {
        let inside = void_gap(axis, (ext, int), 0.0, &ring);
        if paint_gap && inside.len() >= 3 {
            d.fill(std::slice::from_ref(&inside), PAPER);
        }
        // An edge along a face is the face's; one across the wall, from face to face, is a jamb (F10: a ring whose jambs
        // ran straight from one face to the other lost them).
        let on = |q: P2, face: f64| (off(q) - face).abs() < 1e-6;
        for (a, b) in geom::ring_edges(&inside) {
            let along = (on(a, ext) && on(b, ext)) || (on(a, int) && on(b, int));
            if inside.len() >= 3 && !along {
                d.line(&[a, b], Pen::HEAVY, INK, false);
            }
        }
    }
}

/// What covers a point besides the cut, for [`below_cut`], and the edges where that cover starts and stops.
type Cover<'a> = (&'a dyn Fn(P2) -> bool, &'a [(P2, P2)]);

/// The most triangles [`below_cut`] looks at in all: past them, each form's outline stands for what is below the cut.
const MAX_BELOW: usize = 600;

/// What `pieces` (each with a part below height `cut`) show below it, seen from above (F10b): for each, the edges of what it
/// covers in plan below the cut (its triangles clipped there and laid flat), but where the cut (`cut_rings`, and what `over`
/// says covers a point: the wall cut round the opening) or the part below the cut of a piece reaching higher covers both
/// sides of it. An edge is the shadow's where one side of it is in the
/// shadow and the other not, so the triangles a cut leaves split along a face draw nothing between them.
fn below_cut(pieces: &[&crate::object::Piece], cut_rings: &[Vec<P2>], (over, over_edges): Cover, cut: f64) -> Vec<(P2, P2)> {
    let shadows: Vec<(Vec<[P2; 3]>, f64)> = pieces
        .iter()
        .map(|p| {
            let tris = below_tris(&p.tris, cut);
            let top = tris.iter().flatten().map(|q| q[2]).fold(f64::NEG_INFINITY, f64::max);
            let flat = tris.iter().map(|t| t.map(|q| P2(q[0], q[1]))).filter(|t| (t[1] - t[0]).cross(t[2] - t[0]).abs() > 1e-6).collect();
            (flat, top)
        })
        .collect();
    let mut out = Vec::new();
    if shadows.iter().map(|(t, _)| t.len()).sum::<usize>() > MAX_BELOW {
        // Too many to sort out: each one's outline, as a component's is drawn.
        for p in pieces {
            out.extend(geom::ring_edges(&p.outline));
        }
        return out;
    }
    let inside = |tris: &[[P2; 3]], q: P2| {
        tris.iter().any(|t| {
            let (d0, d1, d2) = ((t[1] - t[0]).cross(q - t[0]), (t[2] - t[1]).cross(q - t[1]), (t[0] - t[2]).cross(q - t[2]));
            (d0 > 0.0 && d1 > 0.0 && d2 > 0.0) || (d0 < 0.0 && d1 < 0.0 && d2 < 0.0)
        })
    };
    let mut seen: std::collections::HashSet<[i64; 4]> = std::collections::HashSet::new();
    // What an edge is split at, where it meets or crosses one: every piece's edges, the cut's and what `over` covers from.
    let splits: Vec<(P2, P2)> = shadows
        .iter()
        .flat_map(|(t, _)| t.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]))
        .chain(cut_rings.iter().flat_map(|r| geom::ring_edges(r)))
        .chain(over_edges.iter().copied())
        .collect();
    for (i, (tris, top)) in shadows.iter().enumerate() {
        let covered = |q: P2| {
            over(q)
                || cut_rings.iter().any(|r| r.len() >= 3 && geom::contains(r, q))
                || shadows.iter().enumerate().any(|(j, (other, t))| j != i && *t > top + 1e-6 && inside(other, q))
        };
        let edges: Vec<(P2, P2)> = tris.iter().flat_map(|t| [(t[0], t[1]), (t[1], t[2]), (t[2], t[0])]).collect();
        for &(a, b) in &edges {
            let len = a.dist(b);
            if len < 1e-6 {
                continue;
            }
            let u = (b - a) * (1.0 / len);
            // Split where another edge meets it or crosses it, so each piece of it is the shadow's edge or not along it.
            let mut at = vec![0.0, len];
            for &(c, e) in &splits {
                for q in [c, e] {
                    let s = (q - a).dot(u);
                    if s > 1e-6 && s < len - 1e-6 && (q - a).cross(u).abs() < 1e-6 {
                        at.push(s);
                    }
                }
                let v = e - c;
                let den = u.cross(v);
                if den.abs() > 1e-12 {
                    let s = (c - a).cross(v) / den;
                    let r = (c - a).cross(u) / den;
                    if s > 1e-6 && s < len - 1e-6 && (-1e-9..=1.0 + 1e-9).contains(&r) {
                        at.push(s);
                    }
                }
            }
            at.sort_by(f64::total_cmp);
            at.dedup_by(|x, y| (*x - *y).abs() < 1e-6);
            let n = u.perp() * 0.05;
            for w in at.windows(2) {
                let (p, q) = (a + u * w[0], a + u * w[1]);
                let mid = (p + q) * 0.5;
                let (left, right) = (mid + n, mid - n);
                // Not the shadow's edge, covered on both sides, or where the cut's line is drawn already.
                let on_cut = cut_rings.iter().any(|r| geom::ring_edges(r).any(|(c, e)| geom::dist_to_segment(mid, c, e) < 0.1));
                if inside(tris, left) == inside(tris, right) || (covered(left) && covered(right)) || on_cut {
                    continue;
                }
                let key = |x: P2| [(x.0 * 1e3).round() as i64, (x.1 * 1e3).round() as i64];
                let (kp, kq) = (key(p), key(q));
                let k = if kp < kq { [kp[0], kp[1], kq[0], kq[1]] } else { [kq[0], kq[1], kp[0], kp[1]] };
                if seen.insert(k) {
                    out.push((p, q));
                }
            }
        }
    }
    out
}

/// The part of the triangles `tris` below height `cut`: each clipped there, cut into triangles again.
fn below_tris(tris: &[[view3d::P3; 3]], cut: f64) -> Vec<[view3d::P3; 3]> {
    let mut out = Vec::new();
    for t in tris {
        let mut poly: Vec<view3d::P3> = Vec::with_capacity(4);
        for k in 0..3 {
            let (a, b) = (t[k], t[(k + 1) % 3]);
            if a[2] <= cut {
                poly.push(a);
            }
            if (a[2] < cut) != (b[2] < cut) && (a[2] - b[2]).abs() > 1e-12 {
                let s = (cut - a[2]) / (b[2] - a[2]);
                poly.push(std::array::from_fn(|i| a[i] + (b[i] - a[i]) * s));
            }
        }
        for k in 1..poly.len().saturating_sub(1) {
            out.push([poly[0], poly[k], poly[k + 1]]);
        }
    }
    out
}

fn void_gap(axis: &Axis, (ext, int): (f64, f64), past: f64, ring: &[P2]) -> Vec<P2> {
    let off = |q: P2| axis.project(q).1;
    let r = geom::clip(&geom::clip(ring, |q| ext + past - off(q)), |q| off(q) - (int - past));
    let end = axis.length();
    let r = geom::clip(&r, |q| axis.station(q).0);
    geom::clip(&r, |q| end - axis.station(q).0)
}

/// Clear a little past the faces, where the outlines' outer halves are; along an arc, an arc.
fn opening_gap(axis: &Axis, (s0, s1): (f64, f64), (ext, int): (f64, f64), past: f64) -> Vec<P2> {
    let (s0, s1) = (s0.max(0.), s1.min(axis.length()));
    if s1 <= s0 {
        return Vec::new();
    }
    axis.points(s0, s1, int - past).into_iter().chain(axis.points(s1, s0, ext + past)).collect()
}

/// Heights are absolute, including the host base and the signed sill.
/// In a raised opening the wall still covers the floor below the sill.
fn reaches_floor(m: &Model, wall: &Wall, hole: &walls::Hole, floor: f64) -> bool {
    hole.bottom <= floor + 1e-5 && hole.top > floor && hole.top > m.base_z(wall) && hole.bottom < m.top_z(wall)
}

/// A symbol uses the nominal width. A projection follows the actual void
/// at this cut height (including an arch or a recess). An overhead-only
/// symbol leaves the wall untouched.
#[allow(clippy::too_many_arguments)]
fn outline_gaps(
    m: &Model,
    elements: &[(Id, &Element)],
    look: &Look,
    cut: f64,
    floor: f64,
    past: f64,
    absent: &impl Fn(Id, &Element) -> bool,
    apertures: &mut Vec<(Id, Option<Id>, Vec<P2>)>,
) -> std::collections::BTreeMap<Id, Vec<Vec<P2>>> {
    let mut gaps = std::collections::BTreeMap::<Id, Vec<Vec<P2>>>::new();
    for &(id, e) in elements {
        let (host, wall, voids) = match e {
            Element::Door(o) | Element::Window(o) => {
                if absent(id, e) {
                    continue;
                }
                use crate::project_layers::Representation;
                let mode = m.plan_symbol(id).map(|s| s.display).unwrap_or_default();
                if mode == Representation::Overhead {
                    continue;
                }
                let symbolic = mode == Representation::Symbolic;
                let Some(host) = m.elements.id(o.host) else { continue };
                let Some(w) = m.wall(o.host).filter(|w| m.spans(w, cut)) else { continue };
                let Some(h) = (if symbolic { walls::hole(m, w, e, o) } else { m.opening_hole(e, cut) }) else { continue };
                if h.bottom >= m.top_z(w) || h.top <= m.base_z(w) || (!look.no_fill(host, true) && !reaches_floor(m, w, &h, floor)) {
                    continue;
                }
                let voids = if symbolic { Vec::new() } else { crate::surround::voids(m, e) };
                if voids.is_empty() {
                    let gap = opening_gap(&w.axis(), (h.s0, h.s1), walls::faces_at(m, w, Some(cut)), past);
                    if gap.len() >= 3 {
                        gaps.entry(host).or_default().extend(walls::convex_pieces(&gap));
                        apertures.push((id, (!look.no_fill(host, true)).then_some(host), gap));
                    }
                }
                (host, w, voids)
            }
            Element::Wall(w) if look.no_fill(id, true) && look.shows(id) && m.spans(w, cut) => {
                let mut cuts = walls::wall_operations(m, id, None);
                cuts.extend(m.hosted_voids(id).into_iter().flat_map(|(_, voids)| voids));
                (id, w, cuts)
            }
            _ => continue,
        };
        let axis = wall.axis();
        let faces = walls::faces_at(m, wall, Some(cut));
        for ring in voids.iter().flat_map(|v| view3d::level_slice(v, cut)) {
            let gap = void_gap(&axis, faces, past, &ring);
            gaps.entry(host).or_default().extend(walls::convex_pieces(&gap));
            if host != id && gap.len() >= 3 {
                apertures.push((id, (!look.no_fill(host, true)).then_some(host), gap));
            }
        }
    }
    gaps
}

/// What the surrounds of wall `id`'s openings draw where a plan cuts it, besides its own `count` layers as they run along it
/// (`direction`, from `origin`): the layers turned into the jambs, their patterns across the wall and as wide as they are there,
/// and the lintels.
fn round_openings(
    d: &mut Drawing,
    m: &Model,
    (id, count): (Id, usize),
    skins: &walls::run_on::Skins,
    (direction, origin): (P2, P2),
    masks: &[&[P2]],
) {
    if skins.turned.is_empty() && skins.rings.iter().all(|(k, _)| *k < count) {
        return;
    }
    let layers = crate::surround::layers(m, id);
    for (i, (k, ring)) in skins.rings.iter().enumerate() {
        let turned = skins.turned.iter().find(|(at, _)| *at == i).map(|(_, thick)| *thick);
        let Some(layer) = layers.get(*k).filter(|_| turned.is_some() || *k >= count) else { continue };
        let of_building = m.materials.get(&layer.material).is_some_and(|v| v.building.is_some());
        let along = match turned {
            Some(_) => direction.perp(),
            None if of_building => direction,
            None => P2(1., 0.),
        };
        // The layer is the one of the wall, and shows its pattern wherever that does, however thin it is here.
        let room = layer.thickness * d.view.scale;
        let layer = Layer { thickness: turned.unwrap_or(layer.thickness), ..layer.clone() };
        let offset = ring.iter().map(|q| (*q - origin).dot(along.perp())).reduce(f64::min).unwrap_or_default();
        for piece in outside_columns(vec![ring.clone()], masks) {
            cut_layer_at(d, m, &layer, &piece, along, room, origin + along.perp() * offset);
        }
    }
}

/// A door or window the cut plane at height `cut` passes through: a gap in the wall, jambs, and
/// a leaf with its swing, or glass.
#[allow(clippy::too_many_arguments)]
fn opening(
    d: &mut Drawing,
    m: &Model,
    e: &Element,
    o: &Opening,
    w: &Wall,
    h: walls::Hole,
    cut: f64,
    shown: bool,
    hides: &dyn Fn(&str) -> bool,
    paint_gap: bool,
) {
    let symbolic = d.owner.and_then(|id| m.plan_symbol(id)).is_some_and(|s| s.display == crate::project_layers::Representation::Symbolic);
    if !(symbolic || h.bottom <= cut && cut < h.top) {
        return;
    }
    // A slanted wall's faces where the plane cuts it.
    let (axis, (ext, int)) = (w.axis(), walls::faces_at(m, w, Some(cut)));
    let (s0, s1) = (h.s0, h.s1);
    // The opening is the wall's: a hidden door or window leaves it, outlined, owned by no one.
    let owner = d.owner;
    if !shown {
        d.own(None);
    }
    // Of an object whose voids cut the wall: where the cut plane passes through them, inside the wall's faces (a void deeper
    // than the wall clears no more than the wall), its edges across the wall the jambs.
    let voids = if symbolic { Vec::new() } else { crate::surround::voids(m, e) };
    let cuts = m.spans(w, cut) && h.bottom < m.top_z(w) && h.top > m.base_z(w);
    if cuts && voids.is_empty() {
        if paint_gap && s0 < axis.length() && s1 > 0. {
            d.fill(&[opening_gap(&axis, (s0, s1), (ext, int), 0.)], PAPER);
        }
        for s in [s0, s1].into_iter().filter(|s| (0.0..=axis.length()).contains(s)) {
            d.line(&[axis.at(s, int), axis.at(s, ext)], Pen::HEAVY, INK, false);
        }
    } else if cuts {
        wall_voids(d, &axis, (ext, int), &voids, cut, paint_gap);
    }
    d.own(owner);
    if !shown {
        return;
    }
    let sills = if d.detail != Detail::Coarse && !symbolic { crate::surround::sill_edges(m, e) } else { [None, None] };
    if sills.iter().any(Option::is_some) {
        d.part(Part::Projection);
        let wider = crate::surround::widened(m, e);
        for (line, (face, by)) in sills.iter().zip([(ext, 0.0), (int, wider)]).filter_map(|(l, f)| Some((l.as_ref()?, f))) {
            // Between the jambs it covers the wall's face, and what is under it past that.
            if let Some(edge) = line.get(1).map(|q| axis.project(*q).1).filter(|_| paint_gap) {
                // A pixel in from the face, or its line shows through as a hair.
                let face = face - (edge - face).signum() / d.view.scale;
                let [a, b] = [s0 - by, s1 + by];
                d.fill(&[vec![axis.at(a, face), axis.at(b, face), axis.at(b, edge), axis.at(a, edge)]], PAPER);
            }
            d.line(line, BY_CATEGORY, INK, false);
        }
        d.part(Part::Cut);
    }
    // Of an object: the forms the cut plane passes through, outlined, and the lines of its symbols (a door's swing). A form
    // with Visibility Settings is drawn where they say (F8); one without, as before, at Medium and Fine.
    if o.object.is_some() {
        let detail = d.detail;
        let drawn = |p: &crate::object::Piece| match p.vis {
            Some(v) => v.in_plan(detail, true),
            None => detail != Detail::Coarse,
        };
        // Where it is cut, as the plane cuts it (F10: a frame extruded across the wall is cut as its two jambs, not
        // outlined whole); its outline where the cut finds no ring.
        // One shown by its symbol is drawn by that alone, where it has one.
        let (pieces, symbols) = m.opening_plan(e, detail, symbolic);
        let mut cut_rings: Vec<Vec<P2>> = Vec::new();
        for piece in pieces.iter().filter(|p| p.bottom <= cut && cut < p.top && drawn(p)) {
            let outlines = view3d::level_outlines(&piece.tris, cut);
            let rings = view3d::regions(&outlines);
            if rings.is_empty() {
                d.line(&piece.outline, BY_CATEGORY, INK, true);
                cut_rings.push(piece.outline.clone());
                continue;
            }
            // Drawn by its outlines (a frame's cut round its opening is two rings, not the pieces it is covered by); what
            // it covers by its regions.
            for ring in &outlines {
                d.line(ring, BY_CATEGORY, INK, true);
            }
            cut_rings.extend(rings);
        }
        d.part(Part::Projection);
        // What lies below the cut plane (F10b: a sill member, the frame's lower rail between its jambs), seen from it in
        // projection, as walls below the cut are: each form's outline there, but where the cut or a higher form covers it.
        // Nothing above the cut is drawn.
        let seen = |p: &crate::object::Piece| match p.vis {
            Some(v) => v.in_plan(detail, p.bottom <= cut && cut < p.top),
            None => detail != Detail::Coarse,
        };
        let below: Vec<&crate::object::Piece> = pieces.iter().filter(|p| p.bottom < cut - 1e-6 && seen(p)).collect();
        // The wall cut round the opening covers what lies under it: within its faces, but where the opening clears it.
        let void_rings: Vec<Vec<P2>> = voids.iter().flat_map(|v| view3d::level_slice(v, cut)).collect();
        let (lo, hi) = (ext.min(int), ext.max(int));
        let wall_covers = |q: P2| {
            let (s, off) = axis.project(q);
            let cleared = if voids.is_empty() { s0 < s && s < s1 } else { void_rings.iter().any(|r| r.len() >= 3 && geom::contains(r, q)) };
            cuts && s > 0. && s < axis.length() && lo < off && off < hi && !cleared
        };
        // Where the wall's cover starts and stops: its faces, and the opening's sides or its voids' slices.
        let mut edges: Vec<(P2, P2)> = Vec::new();
        for off in [ext, int] {
            let face = axis.points(0.0, axis.length(), off);
            edges.extend(face.windows(2).map(|w| (w[0], w[1])));
        }
        if voids.is_empty() {
            edges.extend([s0, s1].map(|s| (axis.at(s, int), axis.at(s, ext))));
        } else {
            edges.extend(void_rings.iter().flat_map(|r| geom::ring_edges(r)));
        }
        for (a, b) in below_cut(&below, &cut_rings, (&wall_covers, &edges), cut) {
            d.line(&[a, b], BY_CATEGORY, INK, false);
        }
        // Each in its subcategory, which the view may hide (Doors > Opening: the swing) or draw its own way.
        let shown: Vec<_> = symbols.into_iter().filter(|(_, sub, _)| !sub.is_some_and(hides)).collect();
        opening_marks(d, m, &shown);
        d.part(Part::Cut);
        return;
    }
    if d.detail == Detail::Coarse {
        return;
    }
    if matches!(e, Element::Door(_)) {
        if m.opening_type(e).and_then(|t| t.operation).is_some_and(crate::model::Operation::industrial) {
            // Identical panel footprints are drawn once, cut in preference to seen or overhead equipment.
            let mut outlines: Vec<(Vec<P2>, u8)> = Vec::new();
            for piece in m.opening_pieces(e) {
                let how = if piece.bottom <= cut && cut < piece.top {
                    0
                } else if piece.top <= cut {
                    1
                } else {
                    2
                };
                if let Some((_, previous)) = outlines.iter_mut().find(|(ring, _)| *ring == piece.outline) {
                    *previous = (*previous).min(how);
                } else {
                    outlines.push((piece.outline, how));
                }
            }
            for (ring, how) in outlines {
                if how > 0 {
                    d.part(Part::Projection);
                }
                if how == 2 {
                    d.dashed(&ring, BY_CATEGORY, INK, true);
                } else {
                    d.line(&ring, BY_CATEGORY, INK, true);
                }
                d.part(Part::Cut);
            }
            return;
        }
        // Swinging to the wall's left (its exterior side), or flipped, its right; hung on the jamb
        // toward its start, or flipped, its end.
        let side = (if o.flip_facing { int } else { ext }) + o.frame_offset;
        let (hinge, free) = if o.flip_hand { (s1, s0) } else { (s0, s1) };
        let pivot = axis.at(hinge, side);
        let out = axis.tangent(hinge).perp() * if o.flip_facing { -1.0 } else { 1.0 };
        let shut = axis.at(free, side);
        let open = pivot + out * pivot.dist(shut);
        // The leaf open and what it sweeps: Doors > Opening, as an object door's swing.
        if !hides("dooropening") {
            d.sub(Some("dooropening"));
            d.line(&[pivot, open], BY_CATEGORY, INK, false);
            // What the leaf sweeps is seen, not cut.
            d.part(Part::Projection);
            d.line(&arc(pivot, open, shut, 24), BY_CATEGORY, INK, false);
            d.part(Part::Cut);
            d.sub(None);
        }
    } else {
        // A sill past the wall's face covers it.
        let [outer, inner] = sills.map(|s| s.is_some());
        for across in [(int, inner), ((ext + int) / 2.0, false), (ext, outer)].into_iter().filter(|x| !x.1).map(|x| x.0) {
            // The opening is as wide there as its reveal makes it.
            let wider = if across == int && int != ext { crate::surround::widened(m, e) } else { 0.0 };
            d.line(&axis.points(s0 - wider, s1 + wider, across + o.frame_offset), Pen::PROJECTION, INK, false);
        }
    }
}

/// How a storey of a stair is drawn in a plan: what is under the break mark and what is over it, whether the mark is
/// drawn, the dashes of a full line (none: unbroken) and of a hidden one, and the fill of what is in full lines.
struct StairLook<'a> {
    below: Shown,
    above: Shown,
    mark: bool,
    full: Option<&'a crate::lines::LineStyle>,
    hidden: Option<&'a crate::lines::LineStyle>,
    fill: Option<&'a crate::fills::FillPattern>,
    /// Whether its treads are numbered.
    numbers: bool,
    /// What the view does with each of its parts.
    subs: &'a StairSubs,
}

/// What a view does with a stair's subcategories ([`crate::graphics::STAIR_SUBS`]): each hidden, or drawn as its override
/// says; and how stairs show in its plan, where it sets that over their types.
#[derive(Default)]
pub(crate) struct StairSubs {
    hidden: [bool; 9],
    paint: [Option<crate::graphics::Override>; 9],
    ways: Option<crate::model::PlanShows>,
    ceiling: bool,
    direction_text: bool,
    supports: crate::model_options::SupportSymbols,
    /// Which of a railing's parts' subcategories ([`crate::graphics::RAILING_SUBS`]) it hides.
    railing: [bool; 4],
    symbols: crate::model_options::RailingParts,
    fade: crate::graphics::Fade,
}

impl StairSubs {
    /// As view `key` has them.
    pub(crate) fn of(m: &Model, key: impl Key) -> StairSubs {
        let fade = crate::graphics::Fade::of(m);
        let own = crate::graphics::graphics_of(m, key);
        let resolved = own.map(|g| g.resolved(m));
        let members = m.model_options.plan_parts(own.and_then(|g| g.model_options_id));
        let ways = resolved.as_ref().and_then(|g| g.stairs);
        let mut stair = members.stair;
        stair.ceiling &= ways.is_none();
        let mut out = StairSubs {
            hidden: stair.symbols().map(|show| !show),
            symbols: members.railing,
            ways,
            ceiling: stair.ceiling,
            direction_text: stair.direction_text && !stair.ceiling,
            supports: if stair.ceiling { stair.reflected_support_symbols } else { stair.support_symbols },
            fade,
            ..StairSubs::default()
        };
        let Some(g) = resolved else { return out };
        out.direction_text &= !g.hides(crate::graphics::StairPart::Path.key());
        for (i, sub) in crate::graphics::STAIR_SUBS.iter().enumerate() {
            out.hidden[i] |= g.hides(sub);
            out.paint[i] = g.categories.get(*sub).filter(|o| !o.projection.is_empty() || o.halftone).cloned();
        }
        for (off, sub) in out.railing.iter_mut().zip(crate::graphics::RAILING_SUBS) {
            *off |= g.hides(sub);
        }
        out
    }

    /// Whether part `p` is hidden.
    fn hides(&self, p: crate::graphics::StairPart) -> bool {
        self.hidden.get(p as usize).copied().unwrap_or(false)
    }

    /// What was drawn from primitive `from` on, as part `p`'s override says: its colour, weight and dashes, halftone.
    fn dress(&self, d: &mut Drawing, p: crate::graphics::StairPart, from: usize) {
        let Some(Some(o)) = self.paint.get(p as usize) else { return };
        let style = &o.projection;
        let paper = d.paper();
        for i in from..d.prims.len() {
            if let Some(prim) = d.prims.get_mut(i) {
                match prim {
                    Prim::Line { color, dash, .. } => {
                        if let Some([r, g, b]) = style.color {
                            *color = Rgb(r, g, b);
                        }
                        if let Some(k) = style.dash {
                            *dash = k.pattern(paper);
                        }
                        if o.halftone {
                            *color = self.fade.apply(*color);
                        }
                    }
                    Prim::Fill { color, .. } => {
                        if let Some([r, g, b]) = style.color {
                            *color = Rgb(r, g, b);
                        }
                        if o.halftone {
                            *color = self.fade.apply(*color);
                        }
                    }
                    _ => {}
                }
            }
            if let (Some(w), Some(pen)) = (style.weight, d.pens.get_mut(i)) {
                *pen = Some(w);
            }
        }
    }
}

/// A stair in the plan of `level`, as its type says it shows there (a stair of no type as stairs always did). On its
/// own level: its risers up to the cut plane in full lines, a break mark across the run there, the rest hidden, and
/// its walk line marked UP. On the level it climbs to: all of it, the walk line marked DN. On the level below it:
/// nothing, unless its type shows it there. On a level a multistorey stair passes, both the storey that climbs from it
/// and the one that comes up to it from below.
fn stair(d: &mut Drawing, m: &Model, st: &Stair, level: impl Key, subs: &StairSubs, no_fill: bool) {
    use crate::graphics::StairPart as P;
    let level = m.guid(level);
    let storeys = stairs::storeys(m, st);
    let kind = m.types.stair.get(&st.type_name);
    let mut ways = subs.ways.unwrap_or_else(|| kind.map(|t| t.plan).unwrap_or_default());
    if subs.ceiling {
        std::mem::swap(&mut ways.above, &mut ways.below);
    }
    let here = storeys.iter().position(|(on, _)| *on == level);
    // The storey that ends on this level, seen from above; the one that stands on it; and the one over it, standing
    // on the level above.
    let under = match here {
        Some(i) => i.checked_sub(1).and_then(|j| storeys.get(j)),
        None if st.top_level == Some(level) => storeys.last(),
        None => None,
    };
    let over = here.and_then(|i| storeys.get(i));
    let overhead = m.level_above(level).and_then(|up| storeys.iter().find(|(on, _)| *on == up));
    if under.is_none() && over.is_none() && overhead.is_none() {
        return;
    }
    // The plane's height over the floor of its own level: where every storey's break mark is.
    let high = m.shown_range(level).cut - m.elevation(level);
    // A type's line style, else the project's style of that name in its language or in English.
    let style = |name: Option<&String>, usual: &str| {
        name.and_then(|n| m.line_styles.get(n)).or_else(|| m.line_styles.get(m.language.word(usual))).or_else(|| m.line_styles.get(usual))
    };
    let look = |way: crate::model::PlanShow| {
        let (below, above, mark) = way.look()?;
        let (below, above) = if subs.ceiling { (above, below) } else { (below, above) };
        Some(StairLook {
            below,
            above,
            mark,
            full: kind.and_then(|t| style(Some(&t.line_visible), crate::lines::MEDIUM)),
            hidden: style(kind.map(|t| &t.line_hidden), crate::lines::HIDDEN),
            fill: kind.filter(|_| !no_fill && !subs.hides(P::Finishes)).and_then(|t| m.fill_patterns.get(&t.fill)),
            numbers: kind.is_some_and(|t| t.numbers),
            subs,
        })
    };
    let floor = |l: &stairs::Layout| l.walk.first().map_or(0.0, |w| w.1);
    if let Some(look) = overhead.and_then(|_| look(ways.below))
        && let Some((_, l)) = overhead
    {
        flights(d, m, st, l, floor(l) + high, &look);
    }
    let seen = under.and_then(|_| look(ways.above));
    if let (Some(look), Some((_, l))) = (&seen, under) {
        flights(d, m, st, l, floor(l) + high, look);
    }
    let mut up = over.and_then(|_| look(ways.same));
    // Where the storey below is drawn, what is hidden over the mark is under it: left out.
    if let (Some(look), true) = (&mut up, seen.is_some())
        && look.above == Shown::Hidden
    {
        look.above = Shown::Out;
    }
    if let (Some(look), Some((_, l))) = (&up, over) {
        flights(d, m, st, l, floor(l) + high, look);
    }
    if subs.hides(P::Path) && !subs.direction_text {
        return;
    }
    let from = d.prims.len();
    let marks = (!subs.hides(P::Path)).then(|| kind.map_or_else(Default::default, |t| (t.arrow, t.walk_start)));
    let rounded = kind.is_some_and(|t| t.walk_rounded);
    let walk_marked = |d: &mut Drawing, m: &Model, line: &[(P2, f64)], up: bool, marks| {
        if rounded {
            walk_marked(d, m, &round_corners(line, kind.map_or(0.0, |_| st.width / 2.0)), up, marks, subs.direction_text)
        } else {
            walk_marked(d, m, line, up, marks, subs.direction_text)
        }
    };
    match (over.filter(|_| up.is_some()), under.filter(|_| seen.is_some())) {
        (Some((_, l)), None) => walk_marked(d, m, &l.walk, true, marks),
        (None, Some((_, l))) => walk_marked(d, m, &l.walk, false, marks),
        // Up to the break mark; and down from the far end to it, along the storey below.
        (Some((_, l)), Some((_, below))) => {
            let (foot, top) = (floor(l), l.walk.last().map_or(0.0, |w| w.1));
            let share = if top > foot { (high / (top - foot)).clamp(0.0, 1.0) } else { 1.0 };
            walk_marked(d, m, &part(&l.walk, 0.0, share), true, marks);
            walk_marked(d, m, &part(&below.walk, share, 1.0), false, marks);
        }
        (None, None) => {}
    }
    subs.dress(d, P::Path, from);
}

/// `line` with each corner it turns rounded off, `r` from it at most along each side (half a side at most).
fn round_corners(line: &[(P2, f64)], r: f64) -> Vec<(P2, f64)> {
    let mut out: Vec<(P2, f64)> = line.first().copied().into_iter().collect();
    for w in line.windows(3) {
        let &[(a, _), (b, zb), (c, _)] = w else { continue };
        let (u, v) = ((b - a), (c - b));
        if u.length() < 1e-6 || v.length() < 1e-6 || u.unit().dot(v.unit()) > 0.999 {
            out.push((b, zb));
            continue;
        }
        let k = r.min(u.length() / 2.0).min(v.length() / 2.0);
        let (p, q) = (b - u.unit() * k, b + v.unit() * k);
        for i in 0..=8 {
            let t = f64::from(i) / 8.0;
            let pt = p * ((1.0 - t) * (1.0 - t)) + b * (2.0 * t * (1.0 - t)) + q * (t * t);
            out.push((pt, zb));
        }
    }
    if line.len() > 1 {
        out.extend(line.last().copied());
    }
    out
}

/// A stair's walk line with the marks its type gives it: the head at its top, the mark at its foot, and UP or DN.
fn walk_marked(
    d: &mut Drawing,
    m: &Model,
    line: &[(P2, f64)],
    up: bool,
    marks: Option<(crate::model::ArrowHead, crate::model::WalkStart)>,
    direction_text: bool,
) {
    use crate::model::{ArrowHead, WalkStart};
    let mut pts: Vec<P2> = line.iter().map(|(p, _)| *p).collect();
    pts.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if !up {
        pts.reverse();
    }
    let (Some(&first), Some(&second), [.., before, last]) = (pts.first(), pts.get(1), pts.as_slice()) else { return };
    if let Some((head, foot)) = marks {
        d.line(&pts, Pen::PROJECTION, INK, false);
        let (a, b) = (d.view.px(*before), d.view.px(*last));
        let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
        let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
        let (long, wide) = (d.px(10.0), d.px(4.0));
        let (l, r) = ((b.0 - x * long - y * wide, b.1 - y * long + x * wide), (b.0 - x * long + y * wide, b.1 - y * long - x * wide));
        match head {
            ArrowHead::Filled => d.push(Prim::Fill { alpha: 255, rings: vec![vec![b, l, r]], color: INK }),
            ArrowHead::Open => d.stroke(vec![l, b, r], Pen::PROJECTION, INK, None, false),
            ArrowHead::Hollow => d.stroke(vec![b, l, r], Pen::PROJECTION, INK, None, true),
            ArrowHead::Tick => {
                let (p, q) = ((b.0 - y * wide * 1.5, b.1 + x * wide * 1.5), (b.0 + y * wide * 1.5, b.1 - x * wide * 1.5));
                d.stroke(vec![p, q], Pen::PROJECTION, INK, None, false);
            }
            ArrowHead::None => {}
        }
        let s = d.view.px(first);
        let ring = |k: f32| -> Vec<(f32, f32)> {
            (0..16)
                .map(|i| {
                    let t = i as f32 / 16.0 * std::f32::consts::TAU;
                    (s.0 + k * t.cos(), s.1 + k * t.sin())
                })
                .collect()
        };
        match foot {
            WalkStart::Dot => d.push(Prim::Fill { alpha: 255, rings: vec![ring(d.px(2.5))], color: INK }),
            WalkStart::Circle => d.stroke(ring(d.px(3.5)), Pen::PROJECTION, INK, None, true),
            WalkStart::None => {}
        }
    }
    if !direction_text {
        return;
    }
    let label = m.language.word(if up { msg!("UP") } else { msg!("DN") });
    let (a, b) = (d.view.px(first), d.view.px(second));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    // Before the walk line's start, clear of it however long the word is.
    let back = font::width(label, d.px(9.0)) / 2.0 * x.abs() + d.px(5.0) * y.abs() + d.px(8.0);
    d.text(label, (a.0 - x * back, a.1 - y * back), d.px(9.0), INK);
}

/// The stretch of `line` between two shares of its length, `from` and `to`.
fn part(line: &[(P2, f64)], from: f64, to: f64) -> Vec<(P2, f64)> {
    let total: f64 = line.windows(2).map(|w| w.first().zip(w.get(1)).map_or(0.0, |(a, b)| a.0.dist(b.0))).sum();
    let (from, to) = (from * total, to * total);
    let mut out = Vec::new();
    let mut d = 0.0;
    for w in line.windows(2) {
        let &[(a, za), (b, zb)] = w else { continue };
        let len = a.dist(b);
        let at = |x: f64| {
            let f = if len > 0.0 { (x - d) / len } else { 0.0 };
            (a + (b - a) * f, za + (zb - za) * f)
        };
        if d + len >= from && d <= to {
            if out.is_empty() {
                out.push(at(from.max(d)));
            }
            out.push(at(to.min(d + len)));
        }
        d += len;
    }
    out
}

/// The runs and landings of one storey of stair `st`, as `look` draws what is under the plane at height `cut` and what
/// is over it, with a break mark across the run the plane passes through where the look has one.
fn flights(d: &mut Drawing, m: &Model, st: &Stair, l: &stairs::Layout, cut: f64, look: &StairLook) {
    use crate::graphics::StairPart as P;
    let subs = look.subs;
    let line = |d: &mut Drawing, a: P2, b: P2, over: bool, part: P| {
        if subs.hides(part) {
            return;
        }
        let (style, dash) = match if over { look.above } else { look.below } {
            Shown::Full => (look.full, None),
            Shown::Hidden => (look.hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let from = d.prims.len();
        let pts = vec![d.view.px(a), d.view.px(b)];
        match style {
            Some(s) => d.styled(m, s, pts, false),
            None => d.stroke(pts, BY_CATEGORY, INK, dash, false),
        }
        subs.dress(d, part, from);
    };
    // The fill of what is drawn in full lines, under the lines.
    let filled = |d: &mut Drawing, ring: Vec<P2>, over: bool, part: P| {
        if subs.hides(part) {
            return;
        }
        if let (Some(p), Shown::Full) = (look.fill, if over { look.above } else { look.below }) {
            fill_pattern(d, m, p, std::slice::from_ref(&ring), std::slice::from_ref(&ring), INK, (P2(0.0, 0.0), 0.0));
        }
    };
    let kind = m.types.stair.get(&st.type_name);
    let mark = kind.map_or(crate::model::CutMark::default(), |t| t.cut_mark);
    // Seen from above, a tread's front edge stands out past its riser by its nosing; and a stringer's inner edge runs
    // inside each side.
    let nosing = kind.filter(|t| !t.free_flight(st)).map_or(0.0, stairs::reach);
    let stringer = kind.and_then(|t| t.side_stringers()).map_or(0.0, |(w, _)| w);
    let carriage = kind.and_then(|t| t.centre_stringer()).filter(|_| subs.supports.carriage);
    for run in &l.runs {
        let half = run.width / 2.0;
        let at = |along: f64, across: f64| run.start + run.u * along + run.u.perp() * across;
        let each = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
        // How deep its treads are: a flight drawn along a path has its own.
        let tread = if run.risers > 1 { run.going() } else { st.tread };
        // Where the plane passes: half a tread past the last riser under it.
        let split = if each > 0.0 && cut.is_finite() {
            ((((cut - run.z.0) / each).floor() + 0.5) * tread).clamp(0.0, run.length)
        } else {
            run.length
        };
        if split > 0.0 {
            filled(d, vec![at(0.0, -half), at(split, -half), at(split, half), at(0.0, half)], false, P::Runs);
        }
        if split < run.length {
            filled(d, vec![at(split, -half), at(run.length, -half), at(run.length, half), at(split, half)], true, P::Runs);
        }
        for k in 0..run.risers {
            let k = f64::from(k);
            let edge = if k > 0.0 { (k * tread - nosing).max(0.0) } else { 0.0 };
            if !subs.hides(P::Risers) {
                line(d, at(edge, -half + stringer), at(edge, half - stringer), run.z.0 + k * each > cut + 1e-6, P::Runs);
            }
        }
        let edge = |d: &mut Drawing, side, part| {
            if split > 0.0 {
                line(d, at(0.0, side), at(split, side), false, part);
            }
            if split < run.length {
                line(d, at(split, side), at(run.length, side), true, part);
            }
        };
        if stringer > 0.0 && stringer < half && subs.supports.stringers {
            for side in [-half + stringer, half - stringer] {
                edge(d, side, P::Supports);
            }
        }
        if stringer == 0.0 || subs.supports.stringers {
            let part = if stringer > 0.0 { P::Supports } else { P::Runs };
            for side in [-half, half] {
                edge(d, side, part);
            }
        }
        // A central beam can coexist with both side stringers. Its two
        // edges follow the same cut and line overrides as the flight.
        if let Some((width, _)) = carriage
            && run.risers > 1
        {
            let c = (width / 2.0).min(half);
            if c < half && !(subs.supports.stringers && stringer > 0.0 && (half - stringer - c).abs() < 1e-6) {
                edge(d, -c, P::Supports);
                edge(d, c, P::Supports);
            }
        }
        // The break mark: across the run on the slant, as the type draws it.
        if look.mark && cut >= run.z.0 && split < run.length && !subs.hides(P::CutMark) {
            let (a, b) = (at(split - 0.4 * tread, -half), at(split + 0.4 * tread, half));
            let from = d.prims.len();
            cut_mark(d, a, b, run.u * (0.22 * tread), mark);
            subs.dress(d, P::CutMark, from);
        }
    }
    // Where a run climbs onto a landing, its last riser is drawn at the nosing: the landing's edge on the riser is left out.
    let near = |q: P2, a: P2, b: P2| {
        let d = b - a;
        let f = if d.dot(d) > 0.0 { ((q - a).dot(d) / d.dot(d)).clamp(0.0, 1.0) } else { 0.0 };
        q.dist(a + d * f) < 1.0
    };
    let on_riser = |a: P2, b: P2| {
        nosing > 0.0
            && l.runs.iter().filter(|r| r.risers > 1).any(|r| {
                let n = r.u.perp() * (r.width / 2.0);
                near(a, r.end() - n, r.end() + n) && near(b, r.end() - n, r.end() + n)
            })
    };
    // A stringed stair's stringers round its landings, where its type has them: their inner edges.
    let round = kind.filter(|t| t.landing_stringers && !t.monolithic()).and_then(|t| match t.side_stringers() {
        Some(pair) => subs.supports.stringers.then_some(pair),
        None => carriage,
    });
    for pad in &l.pads {
        let over = pad.z > cut + 1e-6;
        let part = if pad.tread { P::Runs } else { P::Landings };
        filled(d, pad.ring.clone(), over, part);
        for (a, b) in geom::ring_edges(&pad.ring) {
            if !on_riser(a, b) {
                line(d, a, b, over, part);
            }
        }
        if let (Some((w, _)), false) = (round, pad.tread) {
            for ((_, a), (_, b)) in stairs::landing_stringers(l, pad, w) {
                line(d, a, b, over, P::Supports);
            }
        }
    }
    if look.numbers && !subs.hides(P::Numbers) {
        let from = d.prims.len();
        numbers(d, m, st, l, cut, look);
        subs.dress(d, P::Numbers, from);
    }
    if !look.mark {
        return;
    }
    // The plane passing through a winder, a spiral's tread or one drawn by hand: the break mark across the lowest of them
    // over it, square to the walk line there, when no run is cut.
    let in_run = l.runs.iter().any(|run| cut >= run.z.0 && cut < run.z.1);
    let lowest = l.pads.iter().filter(|p| p.tread && p.z > cut + 1e-6).min_by(|a, b| a.z.total_cmp(&b.z));
    let under = l.walk.first().is_some_and(|w| w.1 <= cut);
    if let (false, true, true, Some(pad)) = (in_run, under, cut.is_finite(), lowest) {
        let c = geom::centroid(&pad.ring);
        // The way the stair goes there: along the stretch of the walk line nearest the tread's middle.
        let way = l.walk.windows(2).filter_map(|w| Some((w.first()?.0, w.get(1)?.0))).filter(|(a, b)| a.dist(*b) > 1e-6).min_by(|x, y| {
            let far = |(a, b): &(P2, P2)| ((*a + *b) * 0.5).dist(c);
            far(x).total_cmp(&far(y))
        });
        if let Some((a, b)) = way {
            let u = (b - a).unit();
            let n = u.perp();
            // Where the line across the tread through its middle leaves it, on each side.
            let reach: Vec<f64> = geom::ring_edges(&pad.ring)
                .filter_map(|(p, q)| {
                    let (e, den) = (q - p, n.0 * (q - p).1 - n.1 * (q - p).0);
                    if den.abs() < 1e-9 {
                        return None;
                    }
                    let t = ((p - c).0 * e.1 - (p - c).1 * e.0) / den;
                    let k = ((p - c).0 * n.1 - (p - c).1 * n.0) / den;
                    (-1e-9..=1.0 + 1e-9).contains(&k).then_some(t)
                })
                .collect();
            let (lo, hi) = reach.iter().fold((0.0f64, 0.0f64), |(lo, hi), t| (lo.min(*t), hi.max(*t)));
            if hi - lo > 1.0 && !subs.hides(P::CutMark) {
                let start = d.prims.len();
                cut_mark(d, c + n * lo, c + n * hi, u * (0.2 * st.tread), mark);
                subs.dress(d, P::CutMark, start);
            }
        }
    }
}

/// A stair's break mark from `a` to `b` across it, `jog` the way the stair goes, in the type's style.
fn cut_mark(d: &mut Drawing, a: P2, b: P2, jog: P2, style: crate::model::CutMark) {
    use crate::model::CutMark;
    let mid = |f: f64| a + (b - a) * f;
    match style {
        CutMark::Zigzag => d.line(&[a, mid(0.44) + jog, mid(0.56) - jog, b], Pen::PROJECTION, INK, false),
        CutMark::Straight => d.line(&[a, b], Pen::PROJECTION, INK, false),
        CutMark::Double => {
            let k = jog * 0.35;
            d.line(&[a - k, b - k], Pen::PROJECTION, INK, false);
            d.line(&[a + k, b + k], Pen::PROJECTION, INK, false);
        }
        CutMark::Wave => {
            let mut pts = vec![a];
            for i in 0..=16 {
                let f = 0.35 + 0.3 * f64::from(i) / 16.0;
                let w = (std::f64::consts::TAU * (f - 0.35) / 0.3).sin();
                pts.push(mid(f) + jog * (0.6 * w));
            }
            pts.push(b);
            d.line(&pts, Pen::PROJECTION, INK, false);
        }
    }
}

/// Each tread of one storey of a stair numbered from its foot up, the number on the tread's middle a little to the
/// right of the walk line; where the tread is left out, so is its number.
fn numbers(d: &mut Drawing, m: &Model, st: &Stair, l: &stairs::Layout, cut: f64, look: &StairLook) {
    let foot = l.walk.first().map_or(0.0, |w| w.1);
    let each = l.runs.iter().find(|r| r.risers > 0).map_or_else(|| m.flight(st).1, |r| (r.z.1 - r.z.0) / f64::from(r.risers));
    if each <= 0.0 {
        return;
    }
    let mut treads: Vec<(P2, f64)> = Vec::new();
    for run in &l.runs {
        let step = if run.risers > 0 { (run.z.1 - run.z.0) / f64::from(run.risers) } else { 0.0 };
        let tread = if run.risers > 1 { run.going() } else { st.tread };
        for k in 1..run.risers {
            let k = f64::from(k);
            treads.push((run.start + run.u * ((k - 0.5) * tread) - run.u.perp() * (run.width / 4.0), run.z.0 + k * step));
        }
    }
    // A winder or a spiral's tread: to the right of the stretch of walk line nearest its middle.
    let aside = |c: P2| {
        let way = l.walk.windows(2).filter_map(|w| Some((w.first()?.0, w.get(1)?.0))).filter(|(a, b)| a.dist(*b) > 1e-6).min_by(|x, y| {
            let far = |(a, b): &(P2, P2)| geom::dist_to_segment(c, *a, *b);
            far(x).total_cmp(&far(y))
        });
        way.map_or(c, |(a, b)| c - (b - a).unit().perp() * (l.width / 4.0))
    };
    treads.extend(l.pads.iter().filter(|p| p.tread).map(|p| (aside(geom::centroid(&p.ring)), p.z)));
    treads.retain(|(_, z)| *z > foot + each / 2.0);
    treads.sort_by(|a, b| a.1.total_cmp(&b.1));
    let size = d.px(7.0);
    for (i, (at, z)) in treads.into_iter().enumerate() {
        let shown = if z > cut + 1e-6 { look.above } else { look.below };
        if shown == Shown::Out {
            continue;
        }
        let label = (i + 1).to_string();
        let p = d.view.px(at);
        d.text(&label, p, size, INK);
    }
}

/// A ramp in the plan of `level`, as its type says it shows there, as a stair's does (a ramp of no type as ramps always
/// were: on its own level, in full under the cut plane and dashed over it, its walk line marked UP; on the level it climbs
/// to, all of it, marked DN). Each flight the plane passes is split there, with the type's break mark across it.
fn ramp(d: &mut Drawing, m: &Model, r: &Ramp, level: impl Key, no_fill: bool) -> bool {
    let level = m.guid(level);
    let kind = m.types.ramp.get(&r.type_name);
    let own = r.level == level;
    let topped = r.top_level == Some(level) && !own;
    let under = !own && !topped && m.level_above(level) == Some(r.level);
    let ways = kind.map(|t| t.plan).unwrap_or_default();
    let way = match (own, topped, under) {
        (true, ..) => ways.same,
        (_, true, _) => ways.above,
        (.., true) => ways.below,
        _ => return false,
    };
    // A ramp of no type: under the plane in full and over it hidden, with no break mark; from above, all of it.
    let (below, above, mark) = match (kind, own) {
        (None, true) => (Shown::Full, Shown::Hidden, false),
        (None, false) if topped => (Shown::Full, Shown::Full, false),
        (None, false) => return false,
        // The type says it isn't shown there: that is drawn, as far as the View Range's own say (below) goes.
        (Some(_), _) => match way.look() {
            Some(l) => l,
            None => return true,
        },
    };
    let style = |name: Option<&String>, usual: &str| {
        name.filter(|n| !n.is_empty())
            .and_then(|n| m.line_styles.get(n))
            .or_else(|| m.line_styles.get(m.language.word(usual)))
            .or_else(|| m.line_styles.get(usual))
    };
    let full = kind.and_then(|t| style(Some(&t.line_visible), crate::lines::MEDIUM));
    let hidden = kind.and_then(|t| style(Some(&t.line_hidden), crate::lines::HIDDEN));
    let fill = kind.filter(|_| !no_fill).and_then(|t| m.fill_patterns.get(&t.fill));
    let cut_style = kind.map_or(crate::model::CutMark::default(), |t| t.cut_mark);
    let cut = m.plan_range(level).cut;
    let line = |d: &mut Drawing, pts: &[P2], over: bool| {
        if pts.len() < 2 {
            return;
        }
        let (st, dash) = match if over { above } else { below } {
            Shown::Full => (full, None),
            Shown::Hidden => (hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let px: Vec<(f32, f32)> = pts.iter().map(|q| d.view.px(*q)).collect();
        match st {
            Some(s) => d.styled(m, s, px, false),
            None => d.stroke(px, BY_CATEGORY, INK, dash, false),
        }
    };
    for p in crate::ramps::pieces(m, r) {
        // The plane passing through a flight: the part under it and the part over it, the mark between.
        let (parts, split) = match p.split(cut) {
            Some((a, b)) => {
                let at = (a.end_cut.first().copied(), a.end_cut.last().copied());
                (vec![a, b], Some(at))
            }
            None => (vec![p], None),
        };
        let n = parts.len();
        for (k, part) in parts.iter().enumerate() {
            let over = (part.z.0 + part.z.1) / 2.0 > cut + 1e-6;
            if let (Some(f), Shown::Full) = (fill, if over { above } else { below }) {
                fill_pattern(d, m, f, std::slice::from_ref(&part.ring), std::slice::from_ref(&part.ring), INK, (P2(0.0, 0.0), 0.0));
            }
            if part.landing || part.left.len() < 2 {
                for (a, b) in geom::ring_edges(&part.ring) {
                    line(d, &[a, b], over);
                }
                continue;
            }
            line(d, &part.left, over);
            line(d, &part.right, over);
            // Its ends, but not where the plane cuts it: the break mark is there.
            if k == 0 {
                line(d, &part.start_cut, over);
            }
            if k + 1 == n {
                line(d, &part.end_cut, over);
            }
        }
        if let (true, Some((Some(a), Some(b)))) = (mark, split) {
            let way = parts.first().and_then(|x| x.walk.windows(2).last().map(|w| (w[1] - w[0]).unit())).unwrap_or(P2(1.0, 0.0));
            cut_mark(d, a, b, way * 150.0, cut_style);
        }
    }
    if under {
        return true;
    }
    let l = stairs::ramp(m, r);
    match kind {
        Some(t) => {
            let walk = if t.walk_rounded { round_corners(&l.walk, r.width / 2.0) } else { l.walk.clone() };
            walk_marked(d, m, &walk, own, Some((t.arrow, t.walk_start)), true);
        }
        None => walk(d, m, &l.walk, own),
    }
    true
}

/// A line from `a` to `b`, one pixel wide; dashed, `over`.
fn segment(d: &mut Drawing, a: P2, b: P2, over: bool) {
    let pts = vec![d.view.px(a), d.view.px(b)];
    d.stroke(pts, BY_CATEGORY, INK, over.then(|| vec![6.0, 4.0]), false);
}

/// A ramp of neither the plan's level nor ending on it, seen from above where all of it is under the cut plane and its top
/// over the view depth: its runs' and landings' edges, solid. Whether it was drawn.
fn ramp_below(d: &mut Drawing, m: &Model, r: &Ramp, range: &PlanRange) -> bool {
    let l = stairs::ramp(m, r);
    let heights = l.runs.iter().flat_map(|run| [run.z.0, run.z.1]).chain(l.pads.iter().map(|p| p.z));
    let (lo, hi) = heights.fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    if !matches!(range.zone(lo, hi), Some(Zone::Projection | Zone::Underlay)) {
        return false;
    }
    let rings = l.runs.iter().map(|run| run.ring()).chain(l.pads.iter().map(|p| p.ring.clone()));
    for ring in rings {
        for (a, b) in geom::ring_edges(&ring) {
            segment(d, a, b, false);
        }
    }
    true
}

/// A railing in the plan of `level`, as its type shows it there (its plan display for the level it stands on, the level
/// above and the level below; a railing of no type as on its own level): what each of its parts covers in plan, its
/// rails by their two sides, those under the cut plane at height `cut` in the type's visible line style and those over it
/// in its hidden one, as the way it is shown says; `far`, a level further down the plan sees, as on the level below.
/// Whether it is one the plan shows by its type (on its level or the next).
#[allow(clippy::too_many_arguments)]
fn railing(d: &mut Drawing, m: &Model, rl: &Railing, on: Option<Guid>, level: Guid, cut: f64, subs: &StairSubs, far: bool) -> bool {
    let Some(on) = on else { return false };
    let t = m.types.railing.get(&rl.type_name);
    let ways = t.map(|t| t.plan).unwrap_or_default();
    let way = if on == level {
        ways.same
    } else if m.level_above(on) == Some(level) {
        ways.above
    } else if m.level_above(level) == Some(on) || far {
        ways.below
    } else {
        return false;
    };
    let Some((below, above, _)) = way.look() else { return true };
    let style = |name: Option<&String>, usual: &str| {
        name.and_then(|n| m.line_styles.get(n)).or_else(|| m.line_styles.get(m.language.word(usual))).or_else(|| m.line_styles.get(usual))
    };
    let (full, hidden) = (style(t.map(|t| &t.line_visible), crate::lines::MEDIUM), style(t.map(|t| &t.line_hidden), crate::lines::HIDDEN));
    let draw = |d: &mut Drawing, pts: Vec<P2>, closed: bool, over: bool| {
        let (style, dash) = match if over { above } else { below } {
            Shown::Full => (full, None),
            Shown::Hidden => (hidden, Some(vec![6.0, 4.0])),
            Shown::Out => return,
        };
        let px: Vec<(f32, f32)> = pts.into_iter().map(|q| d.view.px(q)).collect();
        match style {
            Some(s) => d.styled(m, s, px, closed),
            None => d.stroke(px, BY_CATEGORY, INK, dash, closed),
        }
    };
    let mut parts = crate::railings::parts(m, rl);
    // Keep every support when dividing bays and resolving rail heights.
    // Only the finished plan symbols are subject to the view filters.
    parts.retain(|p| subs.symbols.shows(p.symbol) && !subs.railing.get(p.at.kind as usize).copied().unwrap_or(false));
    // Posts, balusters and panels first; over the cut plane none of them shows (a railing seen from above is its rails).
    for part in &parts {
        match &part.piece {
            crate::railings::Piece::Prism(ring, bottom, _) => {
                let low = ring.iter().map(|q| bottom.at(*q)).fold(f64::MAX, f64::min);
                if low < cut {
                    draw(d, ring.clone(), true, false);
                }
            }
            crate::railings::Piece::Tube(g) if g.a[2].min(g.b[2]) < cut => draw(d, g.footprint(), true, false),
            _ => {}
        }
    }
    // The rails over them, each stretch filled with the paper's white, hiding what is under it, and its two sides.
    for part in &parts {
        match &part.piece {
            crate::railings::Piece::Prism(..) | crate::railings::Piece::Tube(_) => {}
            crate::railings::Piece::Sweep { path, width, .. } => {
                // Each stretch's two sides, and its ends across.
                let half = width / 2.0;
                let flat: Vec<(P2, f64)> = path.iter().map(|q| (P2(q[0], q[1]), q[2])).collect();
                for w in flat.windows(2) {
                    let (&(a, za), &(b, zb)) = (&w[0], &w[1]);
                    if a.dist(b) < 1e-6 {
                        continue;
                    }
                    let n = (b - a).unit().perp() * half;
                    let over = za.min(zb) >= cut;
                    if !(over && above == Shown::Out) && !(!over && below == Shown::Out) {
                        d.fill(&[vec![a - n, b - n, b + n, a + n]], PAPER);
                    }
                    draw(d, vec![a + n, b + n], false, over);
                    draw(d, vec![a - n, b - n], false, over);
                }
                let ends = [(flat.first(), flat.get(1)), (flat.last(), flat.len().checked_sub(2).and_then(|i| flat.get(i)))];
                for (end, next) in ends {
                    if let (Some(&(a, za)), Some(&(b, _))) = (end, next)
                        && a.dist(b) > 1e-6
                    {
                        let n = (b - a).unit().perp() * half;
                        draw(d, vec![a + n, a - n], false, za >= cut);
                    }
                }
            }
        }
    }
    true
}

/// A stair's or a ramp's walk line, its arrow at the top, marked UP at its foot; from above, the
/// other way, marked DN.
fn walk(d: &mut Drawing, m: &Model, line: &[(P2, f64)], up: bool) {
    let mut pts: Vec<P2> = line.iter().map(|(p, _)| *p).collect();
    pts.dedup_by(|a, b| a.dist(*b) < 1e-6);
    if !up {
        pts.reverse();
    }
    let (Some(&first), Some(&second), [.., before, last]) = (pts.first(), pts.get(1), pts.as_slice()) else { return };
    let label = m.language.word(if up { msg!("UP") } else { msg!("DN") });
    d.line(&pts, Pen::PROJECTION, INK, false);
    arrow(d, d.view.px(*before), d.view.px(*last));
    let (a, b) = (d.view.px(first), d.view.px(second));
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    // Before the walk line's start, clear of it however long the word is.
    let back = font::width(label, d.px(9.0)) / 2.0 * x.abs() + d.px(5.0) * y.abs() + d.px(8.0);
    d.text(label, (a.0 - x * back, a.1 - y * back), d.px(9.0), INK);
}

/// An arrowhead at pixel `b`, pointing from `a`; the way it points, on screen.
fn arrow(d: &mut Drawing, a: (f32, f32), b: (f32, f32)) -> (f32, f32) {
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (x, y) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (long, wide) = (d.px(10.0), d.px(4.0));
    let head = vec![b, (b.0 - x * long - y * wide, b.1 - y * long + x * wide), (b.0 - x * long + y * wide, b.1 - y * long - x * wide)];
    d.push(Prim::Fill { alpha: 255, rings: vec![head], color: INK });
    (x, y)
}

/// A roof in the plan of its level: its outline, and where its slopes meet, its ridges, hips and
/// valleys.
// ponytail: openings aren't drawn; a dormer's roof covers its own. Draw them for skylights.
fn roof(d: &mut Drawing, m: &Model, id: Id, r: &Roof, no_fill: bool, show_skylight_holes: bool) {
    let faces = m.roof_faces(r).map_or_else(|_| vec![m.roof_outline(r)], |f| f.into_iter().flat_map(|(loops, _)| loops).collect());
    // A shaped one's creases thin, as a shaped floor's are, its outline and courtyards as any roof's.
    let shaped = !r.shape.is_empty();
    for f in faces {
        if !no_fill {
            override_patterns(d, m, std::slice::from_ref(&f), false, (P2(0.0, 0.0), 0.0));
        }
        d.line(&f, BY_CATEGORY, if shaped { FAINT } else { INK }, true);
    }
    if shaped {
        for ring in std::iter::once(&r.boundary).chain(&r.courtyards) {
            d.line(ring, BY_CATEGORY, INK, true);
        }
    }
    // The holes the voids of what is on its faces cut it with, where they are just under its top (T16b).
    let holes = if show_skylight_holes {
        slab_holes(m, id, crate::hosting::FaceRole::Top)
    } else {
        view3d::visible_host_holes(
            m,
            id,
            |q| m.face_at(m.guid(id), crate::hosting::FaceRole::Top, [q.0, q.1]).filter(|a| a.on).map(|a| a.point[2] - 1.),
            |key| !m.plan_symbol(key).is_some_and(|s| s.skylight),
        )
    };
    for ring in holes {
        d.line(&ring, BY_CATEGORY, INK, true);
    }
}

/// The short arc around `center` from `from` to `to`, as `n` segments.
fn arc(center: P2, from: P2, to: P2, n: u32) -> Vec<P2> {
    let (a, b) = (from - center, to - center);
    let start = a.1.atan2(a.0);
    let mut sweep = b.1.atan2(b.0) - start;
    if sweep > PI {
        sweep -= 2.0 * PI;
    } else if sweep < -PI {
        sweep += 2.0 * PI;
    }
    (0..=n)
        .map(|i| {
            let t = start + sweep * f64::from(i) / f64::from(n);
            center + P2(t.cos(), t.sin()) * a.length()
        })
        .collect()
}

/// A number as a dimension shows it: to the hundredth, without trailing zeros.
fn figure(x: f64) -> String {
    format!("{}", (x * 100.0).round() / 100.0 + 0.0)
}

// Layer nested, clipped vector contours. The increasing source opacity adds
// an equal amount of the foreground pen at each step, independently of its
// final palette and of the background visible through the hatch.
fn gradient_fill(d: &mut Drawing, pieces: &[Vec<P2>], color: Rgb, angle: f64, radial: bool) {
    let (s, c) = angle.to_radians().sin_cos();
    let axis = P2(c, s);
    let mut lo = P2(f64::INFINITY, f64::INFINITY);
    let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
    let mut min = f64::INFINITY;
    let mut max = f64::NEG_INFINITY;
    let mut count = 0usize;
    for &p in pieces.iter().flatten() {
        lo = P2(lo.0.min(p.0), lo.1.min(p.1));
        hi = P2(hi.0.max(p.0), hi.1.max(p.1));
        min = min.min(p.dot(axis));
        max = max.max(p.dot(axis));
        count += 1;
    }
    if count < 3 || max <= min {
        return;
    }
    let centre = (lo + hi) * 0.5;
    let radius = pieces.iter().flatten().map(|p| p.dist(centre)).fold(0., f64::max);
    let sides = if radial { 40 } else { 1 };
    let steps = (2_000_000 / (sides * count)).min(96);
    if steps < 2 {
        d.fill_alpha(pieces, color, 128);
        return;
    }
    let normals: Vec<_> = (0..sides)
        .map(|i| {
            let (s, c) = (std::f64::consts::TAU * i as f64 / sides as f64).sin_cos();
            P2(c, s)
        })
        .collect();
    for n in (1..=steps).rev() {
        let t = (n as f64 - 0.5) / steps as f64;
        let mut layer = Vec::new();
        for piece in pieces {
            let ring = if radial {
                let mut ring = piece.clone();
                for &normal in &normals {
                    if ring.len() < 3 {
                        break;
                    }
                    ring = geom::clip(&ring, |p| radius * t - (p - centre).dot(normal));
                }
                ring
            } else {
                geom::clip(piece, |p| min + (max - min) * t - p.dot(axis))
            };
            if ring.len() >= 3 {
                layer.push(ring);
            }
        }
        d.fill_alpha(&layer, color, (255. / n as f64).round() as u8);
    }
}

/// Fill pattern `p` over `rings` (model mm; `pieces`, the same with their holes cut out, for a solid one) in `color`, its
/// lines thin, started at `placed`'s origin and turned its angle. Lines closer than a pixel are too dense to read: left out,
/// and so are all of them when there would be more than a drawing can hold, which `d.notes` says.
fn fill_pattern(
    d: &mut Drawing,
    m: &Model,
    p: &crate::fills::FillPattern,
    rings: &[Vec<P2>],
    pieces: &[Vec<P2>],
    color: Rgb,
    placed: (P2, f64),
) {
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    if let Some(paint) = &p.paint {
        use crate::fills::Paint;
        match paint {
            Paint::Image { picture: Some(picture), size, angle, .. } => {
                let mut tx = crate::texture::Texture::new(crate::texture::Kind::Image);
                tx.image = picture.clone();
                let k = match p.target {
                    crate::fills::Target::Model => 1.,
                    _ => f64::from(sheet::DENSITY as f32 * d.paper) / d.view.scale,
                };
                tx.size = size.map(|v| v * k);
                tx.angle = *angle;
                if let Some(s) = Sampler::new(&tx, [255; 3], &m.images) {
                    for piece in pieces {
                        image_fill(d, &s, piece, placed);
                    }
                }
            }
            Paint::Image { picture: None, .. } => {}
            Paint::Linear | Paint::Radial => gradient_fill(d, pieces, color, placed.1, matches!(paint, Paint::Radial)),
        }
        d.part = part;
        return;
    }
    if p.is_solid() {
        d.fill_alpha(pieces, color, p.opacity());
        d.part = part;
        return;
    }
    let [lo, hi] = d.view.shown();
    let window = (lo, hi);
    // A drafting pattern's mm are the view's paper's.
    let k = match p.target {
        crate::fills::Target::Drafting => (sheet::DENSITY as f32 * d.paper) as f64 / d.view.scale,
        crate::fills::Target::Model => 1.0,
    };
    let closest = p.lines.iter().map(|l| l.spacing).fold(f64::INFINITY, f64::min) * k * d.view.scale;
    if closest >= 1.0 {
        d.window_bound |= rings.iter().any(|ring| crosses_clip(ring, lo, hi));
        match crate::fills::strokes_placed(p, rings, k, window, 50_000, placed) {
            Some(strokes) => {
                for [a, b] in strokes {
                    d.line(&[a, b], Pen::FINE, color, false);
                }
            }
            None => {
                let who = d.owner.map_or_else(|| "a fill pattern".to_string(), |id| format!("the fill pattern of element {id}"));
                let note =
                    format!("{who} has more lines than a view can hold at this scale, so none is drawn: zoom in, or space its lines wider");
                if d.notes.len() < 32 && !d.notes.contains(&note) {
                    d.notes.push(note);
                }
            }
        }
    }
    d.part = part;
}

fn pattern_style(d: &Drawing, cut: bool) -> Option<crate::graphics::Style> {
    let s = d.pattern_styles.get(&d.owner?)?.get(usize::from(cut))?;
    (s.foreground.is_some() || s.background.is_some()).then(|| s.clone())
}

/// The overridden layers, clipped to the same pieces as the original surface. Whether its foreground replaces the material's.
fn override_patterns(d: &mut Drawing, m: &Model, pieces: &[Vec<P2>], cut: bool, placed: (P2, f64)) -> bool {
    let Some(s) = pattern_style(d, cut) else { return false };
    for (background, layer) in [(true, &s.background), (false, &s.foreground)] {
        let Some(layer) = layer else { continue };
        let Some(p) = layer.pattern.as_ref().and_then(|n| m.fill_patterns.get(n)) else { continue };
        let [r, g, b] = layer.color;
        let at = d.parts.len();
        fill_pattern(d, m, p, pieces, pieces, Rgb(r, g, b), placed);
        d.parts[at..].fill(Part::Hatch { cut, background, pen: 0 });
    }
    s.foreground.is_some()
}

/// A filled region: over the paper where its type masks, its background pattern, then its foreground, each in its colour
/// (a solid one filled, a drafting one's lengths mm on the view's paper, a model one's mm), then its boundary's lines in
/// their style, unless it has none. A sketch that doesn't close draws nothing.
pub(crate) fn filled_region(d: &mut Drawing, m: &Model, r: &FilledRegion) {
    let Some(t) = m.region_types.get(&r.type_name) else { return };
    let Ok(profile) = crate::sketch::solve_region(&r.sketch) else { return };
    let part = std::mem::replace(&mut d.part, Part::Pattern);
    // A view's override of the type's foreground or background replaces that layer's pattern and colour.
    let over = pattern_style(d, false);
    let layers: Vec<(&crate::fills::FillPattern, Rgb, Option<u8>)> = [
        (&t.background, t.background_color, over.as_ref().and_then(|s| s.background.as_ref()), r.background_pen),
        (&t.foreground, t.foreground_color, over.as_ref().and_then(|s| s.foreground.as_ref()), r.foreground_pen),
    ]
    .into_iter()
    .filter_map(|(name, color, layer, pen)| {
        let (name, [cr, cg, cb]) = layer.map_or((name, color), |p| (&p.pattern, p.color));
        Some((name.as_ref().and_then(|n| m.fill_patterns.get(n))?, Rgb(cr, cg, cb), if layer.is_some() { None } else { pen }))
    })
    .collect();
    for region in &profile.regions {
        let rings: Vec<Vec<P2>> = std::iter::once(region.outer.clone()).chain(region.holes.iter().cloned()).collect();
        // Its outline less its holes, as convex pieces: a solid fill and a mask need them, and they cost more than a
        // pattern's lines do, which run through the rings as they are.
        let pieces = if t.masking || r.background_pen.is_some() || layers.iter().any(|(p, _, _)| p.is_solid() || p.paint.is_some()) {
            let paper = matches!(m.elements.get(r.view), Some(Element::Sheet(_)));
            region.holes.iter().fold(vec![region.outer.clone()], |ps, hole| walls::subtract_hole(&ps, hole, paper))
        } else {
            Vec::new()
        };
        if t.masking && over.as_ref().is_none_or(|s| s.background.is_none()) {
            d.fill(&pieces, PAPER);
            regions::mask(d, &pieces);
        }
        if let Some(pen) = r.background_pen
            && over.as_ref().is_none_or(|s| s.background.is_none())
        {
            d.part = Part::IndexedPen(pen);
            d.fill(&pieces, PAPER);
            d.part = Part::Pattern;
        }
        let before_patterns = d.prims.len();
        for (p, color, index) in &layers {
            let at = d.parts.len();
            fill_pattern(d, m, p, &rings, &pieces, *color, (r.pattern_origin, r.pattern_angle));
            if let Some(pen) = index {
                d.parts[at..].fill(Part::IndexedPen(*pen));
            }
        }
        if !r.overlay && !t.masking && d.prims.len() > before_patterns {
            regions::foreground(d, m, &rings);
        }
    }
    d.part = part;
    // Each boundary line in its own style, else the region's; an invisible one, or one of a region with invisible lines
    // and no style of its own, not at all.
    for l in r.sketch.iter().filter(|l| !l.invisible) {
        let Some(st) = l.style.as_ref().or(r.line_style.as_ref()).and_then(|n| m.line_styles.get(n)) else { continue };
        let pts = l.points().into_iter().map(|p| d.view.px(p)).collect();
        let at = d.parts.len();
        d.styled(m, st, pts, false);
        if let Some(pen) = r.border_pen {
            d.parts[at..].fill(Part::IndexedPen(pen));
        }
    }
}

/// A detail line, in its style's pen, colour and pattern: its dashes as long on the paper the view stands for as the
/// pattern says, solid where they'd be too small to see.
pub(crate) fn detail_line(d: &mut Drawing, m: &Model, l: &DetailLine) {
    let Some(st) = m.line_styles.get(&l.style) else { return };
    // A closed one is stroked as a ring, so its dashes and its corner run on round its first point.
    let closed = l.curve.is_closed() && l.insulation.is_none();
    let mut pts: Vec<(f32, f32)> = l.drawn().into_iter().map(|p| d.view.px(p)).collect();
    if closed && pts.len() > 2 {
        pts.pop();
    }
    let [r, g, b] = st.color;
    if !closed {
        if let Some(marker) = l.start_marker {
            marker.trim(&mut pts, d.paper_density(), true);
        }
        if let Some(marker) = l.end_marker {
            marker.trim(&mut pts, d.paper_density(), false);
        }
    }
    if pts.len() >= 2 {
        d.styled(m, st, pts, closed);
    }
    if !closed && (l.start_marker.is_some() || l.end_marker.is_some()) {
        let (first, last) = l.curve.domain();
        for (marker, t) in [(l.start_marker, first), (l.end_marker, last)] {
            let Some(marker) = marker else {
                continue;
            };
            let p = l.curve.at(t);
            let dir = l.curve.tangent(t);
            let inside = p + dir * (if t == first { 1. } else { -1. });
            let prev = std::mem::replace(&mut d.part, Part::IndexedPen(marker.pen));
            for prim in marker.shape.geometry(
                d.view.px(p),
                d.view.px(inside),
                marker.size as f32 * d.paper_density(),
                d.width(st.pen),
                Rgb(r, g, b),
            ) {
                d.push(prim);
            }
            d.part = prev;
        }
    }
    // Its centre marks: a cross 3 mm across on paper, solid.
    if l.centre_mark {
        let arm = d.px((1.5 * sheet::DENSITY) as f32);
        for c in l.curve.centres() {
            let (x, y) = d.view.px(c);
            d.stroke(vec![(x - arm, y), (x + arm, y)], st.pen, Rgb(r, g, b), None, false);
            d.stroke(vec![(x, y - arm), (x, y + arm)], st.pen, Rgb(r, g, b), None, false);
        }
    }
}

/// The edge element `id` draws in plan `key` nearest `at`, within `reach` mm: a straight piece of one of its lines, its
/// ends in plan mm. What Linework picks.
pub fn edge_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Option<(P2, P2)> {
    line_at(m, key, id, at, reach, false)
}

/// Every edge element `id` draws in plan `key` within `reach` mm of `at` (as [`edge_at`] finds one) and a little past it,
/// nearest first: an edge at the rim of the reach is still seen. What says which Linework is on an edge that is drawn.
pub fn edges_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Vec<(P2, P2)> {
    lines_at(m, key, id, at, reach, false).into_iter().map(|(_, a, b)| (a, b)).collect()
}

/// The line of element `id`'s fill pattern in plan `key` nearest `at`, within `reach` mm, its ends in plan mm: what Align
/// moves a region's or a floor's model pattern by.
pub fn pattern_line_at(m: &Model, key: Id, id: Id, at: P2, reach: f64) -> Option<(P2, P2)> {
    line_at(m, key, id, at, reach, true)
}

fn line_at(m: &Model, key: Id, id: Id, at: P2, reach: f64, pattern: bool) -> Option<(P2, P2)> {
    lines_at(m, key, id, at, reach, pattern).into_iter().find(|(dist, ..)| *dist <= 10.0).map(|(_, a, b)| (a, b))
}

/// The straight pieces of element `id`'s lines in plan `key` (its fill pattern's, when `pattern`) within `reach` mm of `at`
/// and half a pixel more, nearest first, each with its distance in pixels, 10 of which are `reach`.
fn lines_at(m: &Model, key: Id, id: Id, at: P2, reach: f64, pattern: bool) -> Vec<(f64, P2, P2)> {
    // A window round the point, 10 px to `reach`, drawn without the view's own linework (an edge drawn unseen is still one).
    let scale = 10.0 / reach.max(1.0);
    let view = View { angle: 0.0, scale, cx: at.0, cy: at.1, width: 1000, height: 1000 };
    if !pattern {
        let centerlines: Option<Vec<Vec<P2>>> =
            match m.elements.get(id).filter(|e| m.annotation_in(e, key, false) || m.annotation_in(e, key, true)) {
                Some(Element::DetailLine(l)) => Some(vec![l.curve.points()]),
                Some(Element::FilledRegion(r)) => Some(r.sketch.iter().map(|l| l.points()).collect()),
                _ => None,
            };
        if let Some(lines) = centerlines {
            let mut out: Vec<_> = lines
                .iter()
                .flat_map(|pts| pts.windows(2))
                .map(|w| (geom::dist_to_segment(at, w[0], w[1]) * scale, w[0], w[1]))
                .filter(|(d, ..)| *d <= 10.5)
                .collect();
            out.sort_by(|a, b| a.0.total_cmp(&b.0));
            return out;
        }
    }
    let bare;
    let m = match crate::graphics::graphics_of(m, key).filter(|g| !g.linework.is_empty()) {
        Some(_) => {
            let mut c = m.clone();
            if let Some(g) = c.elements.get_mut(c.plan_source(key)).and_then(crate::graphics::graphics_mut) {
                g.linework.clear();
            }
            bare = c;
            &bare
        }
        None => m,
    };
    let d = draw(m, key, view);
    let q = view.px(at);
    let near = |a: (f32, f32), b: (f32, f32)| geom::dist_to_segment(P2(f64::from(q.0), f64::from(q.1)), pt(a), pt(b));
    let mut out: Vec<_> = (d.prims.iter().zip(&d.owners).zip(&d.parts))
        .filter(|((_, o), part)| **o == Some(id) && if pattern { part.is_pattern() } else { **part != Part::Text && !part.is_pattern() })
        .flat_map(|((p, _), _)| match p {
            Prim::Line { pts, closed, .. } => segments(pts, *closed),
            _ => Vec::new(),
        })
        .map(|(a, b)| (near(a, b), view.mm(a), view.mm(b)))
        .filter(|(dist, ..)| *dist <= 10.5)
        .collect();
    out.sort_by(|x, y| x.0.total_cmp(&y.0));
    out
}

fn pt((x, y): (f32, f32)) -> P2 {
    P2(f64::from(x), f64::from(y))
}

/// A line's straight pieces, round to its first point again where it's closed.
fn segments(pts: &[(f32, f32)], closed: bool) -> Vec<((f32, f32), (f32, f32))> {
    let mut out: Vec<_> = pts.windows(2).map(|w| (w[0], w[1])).collect();
    if closed && pts.len() > 2 {
        out.extend(pts.last().copied().zip(pts.first().copied()));
    }
    out
}

/// The view's Linework: each edge it lists drawn in its line style, or not at all, where its element draws a line along it
/// (within a pixel of it, as far as the two overlap); the rest of the element's lines as they were. One pass over the
/// drawing: an element's lines are split along its edges one after another, in the order the view lists them.
fn linework(d: &mut Drawing, m: &Model, items: &[crate::graphics::Linework]) {
    let px_per_mm = sheet::DENSITY as f32 * d.paper;
    let mut edges: std::collections::HashMap<Id, Vec<Edge>> = std::collections::HashMap::new();
    for l in items {
        let Some(id) = m.elements.id(l.element) else { continue };
        let style = l.style.as_ref().and_then(|n| m.line_styles.get(n)).map(|st| {
            let dash = st.pattern.as_ref().and_then(|p| m.line_patterns.get(p)).and_then(|p| p.dash(p.density(px_per_mm, d.view.scale)));
            EdgeStyle {
                pen: st.pen,
                color: Rgb(st.color[0], st.color[1], st.color[2]),
                dash,
                pattern: st.pattern.as_ref().and_then(|n| m.line_patterns.get(n)).filter(|p| !p.is_dash()).cloned(),
            }
        });
        if l.style.is_some() && style.is_none() {
            continue;
        }
        let (a, b) = (pt(d.view.px(l.from)), pt(d.view.px(l.to)));
        let len = a.dist(b);
        if len < 1e-3 {
            continue;
        }
        edges.entry(id).or_default().push(Edge { a, u: (b - a) * (1.0 / len), len, style, k: px_per_mm });
    }
    if edges.is_empty() {
        return;
    }
    let subs = d.take_subs();
    let prims = std::mem::take(&mut d.prims);
    let (owners, parts, pens) = (std::mem::take(&mut d.owners), std::mem::take(&mut d.parts), std::mem::take(&mut d.pens));
    for ((((prim, owner), part), pen), sub) in prims.into_iter().zip(owners).zip(parts).zip(pens).zip(subs) {
        d.sub = sub;
        let mine = owner.and_then(|id| edges.get(&id)).filter(|_| part != Part::Text && !part.is_pattern());
        let (Some(mine), Prim::Line { .. }) = (mine, &prim) else {
            keep(d, prim, owner, part, pen);
            continue;
        };
        let mut pieces = vec![(prim, pen)];
        for edge in mine {
            pieces = pieces.into_iter().flat_map(|(prim, pen)| along(prim, pen, edge)).collect();
        }
        for (prim, pen) in pieces {
            let pattern = mine
                .iter()
                .rev()
                .find(|edge| {
                    let Prim::Line { pts, .. } = &prim else { return false };
                    pts.iter().all(|&p| {
                        let p = pt(p) - edge.a;
                        p.cross(edge.u).abs() <= 1.0 && p.dot(edge.u) >= -0.01 && p.dot(edge.u) <= edge.len + 0.01
                    })
                })
                .and_then(|edge| {
                    let style = edge.style.as_ref()?;
                    Some((style.pattern.as_ref()?, style.color, edge.k))
                });
            if let (Some((pattern, color, k)), Prim::Line { pts, .. }, Some(pen)) = (pattern, &prim, pen) {
                for graphic in pattern.geometry(pts, pattern.density(k, d.view.scale), d.width(pen), color) {
                    keep(d, graphic.prim, owner, Part::LinePattern, graphic.weighted.then_some(pen));
                }
            } else {
                keep(d, prim, owner, part, pen);
            }
        }
    }
    d.sub = None;
}

/// An edge of Linework in pixels: its start `a`, the way it runs `u` for `len`, and the style it takes (none, unseen).
struct Edge {
    a: P2,
    u: P2,
    len: f64,
    style: Option<EdgeStyle>,
    k: f32,
}

struct EdgeStyle {
    pen: Pen,
    color: Rgb,
    dash: Option<Vec<f32>>,
    pattern: Option<crate::lines::LinePattern>,
}

/// The line `prim`, split where `edge` begins and ends along it: the pieces on the edge in its style (gone, when it is
/// unseen), the rest as they were. A line off the edge comes back whole.
fn along(prim: Prim, pen: Option<Pen>, edge: &Edge) -> Vec<(Prim, Option<Pen>)> {
    let Prim::Line { pts, width, color, dash, closed } = &prim else { return vec![(prim, pen)] };
    let Edge { a, u, len, style, .. } = edge;
    // Each piece of the line, marked when it lies on the edge.
    let mut runs: Vec<(bool, Vec<(f32, f32)>)> = Vec::new();
    let mut put = |on: bool, p: P2, q: P2| {
        let (p, q) = ((p.0 as f32, p.1 as f32), (q.0 as f32, q.1 as f32));
        match runs.last_mut() {
            Some((was, run)) if *was == on && run.last() == Some(&p) => run.push(q),
            _ => runs.push((on, vec![p, q])),
        }
    };
    for (p, q) in segments(pts, *closed) {
        let (p, q) = (pt(p), pt(q));
        let across = |r: P2| (r - *a).cross(*u).abs();
        let (sp, sq) = ((p - *a).dot(*u), (q - *a).dot(*u));
        let (lo, hi) = (sp.min(sq).max(0.0), sp.max(sq).min(*len));
        if across(p) > 1.0 || across(q) > 1.0 || hi - lo < 0.5 {
            put(false, p, q);
            continue;
        }
        // Along from p: before the edge, on it, after it.
        let at = |s: f64| p + (q - p) * ((s - sp) / (sq - sp));
        let (s0, s1) = if sp <= sq { (lo, hi) } else { (hi, lo) };
        let (x0, x1) = (at(s0), at(s1));
        if p.dist(x0) > 0.01 {
            put(false, p, x0);
        }
        put(true, x0, x1);
        if x1.dist(q) > 0.01 {
            put(false, x1, q);
        }
    }
    if !runs.iter().any(|(on, _)| *on) {
        return vec![(prim, pen)];
    }
    runs.into_iter()
        .filter_map(|(on, run)| match (on, style) {
            (false, _) => Some((Prim::Line { pts: run, width: *width, color: *color, dash: dash.clone(), closed: false }, pen)),
            (true, Some(EdgeStyle { pen: p, color: c, dash: k, .. })) => {
                Some((Prim::Line { pts: run, width: *width, color: *c, dash: k.clone(), closed: false }, Some(*p)))
            }
            (true, None) => None,
        })
        .collect()
}

/// `prim` back in the drawing, with its owner, part and pen.
fn keep(d: &mut Drawing, prim: Prim, owner: Option<Id>, part: Part, pen: Option<Pen>) {
    d.subs.resize(d.prims.len(), None);
    d.subs.push(d.sub);
    d.prims.push(prim);
    d.owners.push(owner);
    d.parts.push(part);
    d.pens.push(pen);
}

/// A repeating detail's members where it puts them: its regions under its lines and notes.
pub(crate) fn detail_members(d: &mut Drawing, m: &Model, members: &[Element]) {
    for e in members {
        if let Element::FilledRegion(r) = e {
            filled_region(d, m, r);
        }
    }
    for e in members {
        match e {
            Element::DetailLine(l) => detail_line(d, m, l),
            Element::Text(n) => note(d, m, n),
            Element::Table(t) => table::draw(d, m, t),
            _ => {}
        }
    }
}

/// A text note laid out in its lettering, its paragraphs set and its lines broken at its width when it wraps: what its
/// drawing and a front end's editor read.
pub fn note_layout(m: &Model, n: &Note) -> crate::text::Layout {
    let t = m.note_lettering(n);
    let runs = if n.override_format { n.runs.as_slice() } else { &[] };
    let least = n.alignment_width.unwrap_or_default();
    let wrap = n.alignment_width.filter(|_| n.wrap);
    if crate::text::needs_setting(runs, n.align, wrap) {
        return crate::text::set(&t, &n.text, runs, wrap, least, &crate::text::rows(&t, &n.text, runs, n.align));
    }
    let mut layout = crate::text::note_layout(&t, &n.text, n.override_format, &n.runs);
    layout.width = layout.width.max(least);
    align_paragraphs(&mut layout, n.align, runs);
    layout
}

/// How many mm of its view a mm of note `n`'s lettering is: one on a sheet, and as many as its scale says in a view.
fn note_scale(m: &Model, n: &Note) -> f64 {
    if m.sheet(n.view).is_some() { 1.0 } else { crate::graphics::scale_of(m, n.view) }
}

/// The corners of note `n`'s block in its view's own terms: top left, top right, bottom right, bottom left, as its lines run.
pub fn note_box(m: &Model, n: &Note) -> [P2; 4] {
    let (layout, scale) = (note_layout(m, n), note_scale(m, n));
    let (sin, cos) = n.angle.to_radians().sin_cos();
    let (along, down) = n.anchor.shares();
    let corner = |x: f64, y: f64| {
        let (x, y) = ((x - along) * layout.width * scale, (down - y) * layout.height * scale);
        n.at + P2(x * cos - y * sin, x * sin + y * cos)
    };
    [corner(0.0, 0.0), corner(1.0, 0.0), corner(1.0, 1.0), corner(0.0, 1.0)]
}

/// Note `n` with its right side, or its left, brought to point `to` of its view: it wraps at that width, by half millimetres of
/// paper, and its other side stays where it is.
pub fn note_widened(m: &Model, n: &Note, right: bool, to: P2) -> Note {
    let scale = note_scale(m, n);
    let (sin, cos) = n.angle.to_radians().sin_cos();
    let [a, b, ..] = note_box(m, n);
    let from = to - if right { a } else { b };
    let width = (from.0 * cos + from.1 * sin) * if right { 1.0 } else { -1.0 } / scale;
    let width = if width.is_finite() { ((width * 2.0).round() / 2.0).clamp(2.0, 20_000.0) } else { return n.clone() };
    let was = b.dist(a) / scale;
    // Its anchor goes along with the side that moves, by its share of the way from the one that stays.
    let share = n.anchor.shares().0;
    let by = if right { share * (width - was) } else { (1.0 - share) * (was - width) } * scale;
    Note { wrap: true, alignment_width: Some(width), at: n.at + P2(by * cos, by * sin), ..n.clone() }
}

/// Where note `n` is to stand for its block to stay where it is with its `anchor` there.
pub fn note_anchored(m: &Model, n: &Note, anchor: crate::model::TextAnchor) -> P2 {
    if n.anchor == anchor {
        return n.at;
    }
    let (layout, scale) = (note_layout(m, n), note_scale(m, n));
    let ((ax, ay), (bx, by)) = (n.anchor.shares(), anchor.shares());
    let (x, y) = ((bx - ax) * layout.width * scale, (ay - by) * layout.height * scale);
    let (sin, cos) = n.angle.to_radians().sin_cos();
    n.at + P2(x * cos - y * sin, x * sin + y * cos)
}

impl Drawing {
    /// Where note `n`, laid out as `layout`, lands in this drawing: its block's anchor at its point, and the block turned
    /// half round where it stands when it would read upside down and is to stay readable.
    pub fn note_frame(&self, n: &Note, layout: &crate::text::Layout) -> NoteFrame {
        // Counter-clockwise in the view, clockwise on screen.
        let mut frame = NoteFrame { at: self.view.px(n.at), k: self.px(sheet::DENSITY as f32), angle: -(n.angle.to_radians() as f32) };
        let (along, down) = n.anchor.shares();
        if (along, down) != (0.0, 0.0) {
            frame.at = frame.px((-along * layout.width, -down * layout.height));
        }
        let turn = n.angle.rem_euclid(360.0);
        if n.readable && turn > 90.0 + 1e-6 && turn < 270.0 + 1e-6 {
            let caps = layout.lines.last().map_or(layout.size, |l| l.baseline);
            frame.at = frame.px((layout.width, caps));
            frame.angle += std::f32::consts::PI;
        }
        frame
    }
}

/// A text note: its lines in its lettering, each part in its own pen, turned as it is, over its ground when it has one, its
/// border when it has one, and its leader with an arrow at its end.
pub(crate) fn note(d: &mut Drawing, m: &Model, n: &Note) {
    let t = m.note_lettering(n);
    let layout = note_layout(m, n);
    let frame = d.note_frame(n, &layout);
    let color = Rgb(t.color[0], t.color[1], t.color[2]);
    let ring = |[l, top, r, b]: [f64; 4]| -> Vec<_> { [(l, top), (r, top), (r, b), (l, b)].into_iter().map(|p| frame.px(p)).collect() };
    if let Some(pen) = t.background {
        let around = if t.border { layout.border_frame(&t) } else { layout.frame(0.2 * t.size) };
        let part = std::mem::replace(&mut d.part, if pen == 0 { Part::Paper } else { Part::PaperPen(pen) });
        d.push(Prim::Fill { rings: vec![ring(around)], color: PAPER, alpha: 255 });
        d.part = part;
    }
    let part = d.part;
    d.part = t.pen.map_or(part, Part::IndexedPen);
    let pens: Vec<crate::object::LabelPen> = n
        .runs
        .iter()
        .filter(|r| n.override_format && r.pen.is_some())
        .map(|r| crate::object::LabelPen { from: r.from, to: r.to, pen: r.pen })
        .collect();
    if pens.is_empty() && t.pen.is_none() {
        lettering(d, &layout, frame, color);
    } else {
        mixed_lettering(d, &layout, frame, color, t.pen, &pens);
    }
    let off = if t.border { t.border_offset } else { 0.4 * t.size };
    if t.border {
        let ring = ring(layout.border_frame(&t));
        d.stroke(ring, t.border_pen, color, None, true);
    }
    if let Some(to) = n.leader {
        // From the side nearer where it points.
        let to = d.view.px(to);
        let right = frame.mm(to).0 > layout.width / 2.0;
        let (fx, fy) = (if right { layout.width + off } else { -off }, t.size / 2.0);
        let from = frame.px((fx, fy));
        // A shoulder level with the note, its lettering's height long, always away from the note and never past the point:
        // where two segments meet, and where an arc is pulled toward.
        let side = if right { 1.0 } else { -1.0 };
        let along = (frame.mm(to).0 - fx) * side;
        let reach = side * if along > 0.0 { t.size.min(along) } else { t.size };
        let elbow = frame.px((fx + reach, fy));
        match n.leader_kind {
            LeaderKind::Straight => {
                d.stroke(vec![from, to], Pen::PROJECTION, INK, None, false);
                arrow(d, from, to);
            }
            LeaderKind::TwoSegment => {
                d.stroke(vec![from, elbow, to], Pen::PROJECTION, INK, None, false);
                arrow(d, elbow, to);
            }
            LeaderKind::Curved => {
                // A quadratic curve from the note's side, level out of it and turned toward the point by the shoulder's
                // corner: the same corner a two-segment leader bends at.
                let mut arc = Vec::with_capacity(17);
                for step in 0..=16 {
                    let u = step as f32 / 16.0;
                    let (a, b, c) = ((1.0 - u) * (1.0 - u), 2.0 * u * (1.0 - u), u * u);
                    arc.push((a * from.0 + b * elbow.0 + c * to.0, a * from.1 + b * elbow.1 + c * to.1));
                }
                d.stroke(arc, Pen::PROJECTION, INK, None, false);
                arrow(d, elbow, to);
            }
        }
    }
    d.part = part;
}

/// Where an annotation instance's own millimetres land: its `at`, turned and, mirrored, reflected, and how many model (or
/// paper) millimetres one of its own is. Its labels stay readable: `text` places them without the mirror.
#[derive(Clone, Copy)]
struct AnnotationPlace {
    at: P2,
    angle: f64,
    mirrored: bool,
    k: f64,
}

impl AnnotationPlace {
    fn point(self, q: P2) -> P2 {
        let (sin, cos) = self.angle.to_radians().sin_cos();
        let q = P2(q.0, if self.mirrored { -q.1 } else { q.1 });
        P2(self.at.0 + (q.0 * cos - q.1 * sin) * self.k, self.at.1 + (q.0 * sin + q.1 * cos) * self.k)
    }

    /// A label's anchor, mirrored with the rest of the symbol; its lettering is drawn upright at it.
    fn text(self, q: P2) -> P2 {
        self.point(q)
    }
}

/// An annotation object's instance: its fills, lines, arcs, dots and labels, laid out in the object's millimetres. On a
/// sheet one of them is a paper millimetre; in a view it is `scale_with_view`: a paper millimetre, grown by the view's
/// scale, or a model millimetre as it is.
pub(crate) fn annotation_symbol(d: &mut Drawing, m: &Model, a: &Annotation, sheet: bool) {
    let Some(f) = m.objects.get(&a.object) else { return };
    // A title block is drawn so too where something stands one in (the Object Editor's canvas); a project's check lets
    // only an annotation object be placed as a symbol.
    if !f.is_paper() {
        return;
    }
    let values = match m.annotation_values(a, f) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, format!("annotation {}: {e}", a.object));
            return;
        }
    };
    let k = if sheet || !f.scale_with_view { 1.0 } else { scale_of(m, a.view) };
    annotation_marks(d, m, &a.object, f, &values, a.at, a.angle, a.mirrored, k);
}

/// The paper marks of `object` at `at`, turned by `angle` degrees, in `k` model millimetres an object
/// millimetre: what a placed annotation and a heading's object both draw. `name` is the object's
/// name in the project, for messages.
#[allow(clippy::too_many_arguments)]
pub fn annotation_marks(
    d: &mut Drawing,
    m: &Model,
    name: &str,
    object: &crate::object::ObjectDefinition,
    values: &BTreeMap<String, crate::object::Val>,
    at: P2,
    angle: f64,
    mirrored: bool,
    k: f64,
) {
    let text_angle = if object.text_upright {
        0.0
    } else if object.text_rotates {
        upright(angle)
    } else {
        angle
    };
    let marks = match crate::object::annotation::marks_indexed(object, values) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, format!("annotation {name}: {e}"));
            return;
        }
    };
    // The colour symbol `i` gives itself, which it draws in instead of its line style's, filled region type's or text type's.
    let own = |i: usize| {
        object.symbols.get(i).and_then(|y| {
            let book = &m.pen_sets;
            book.numbers.get(&y.guid).and_then(|&n| book.sets.get(&book.layout)?.entry(n)).map(|v| v.rgb).or(y.color)
        })
    };
    let place = AnnotationPlace { at, angle, mirrored, k };
    let px_per_unit = k * d.view.scale;
    // Fills first, so a mask hides the model under the rest of the symbol.
    for (i, mark) in &marks {
        let crate::object::annotation::PaperMark::Fill { rings, type_name } = mark else { continue };
        let rings: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|p| place.point(*p)).collect()).collect();
        // A whole letter on a title block may occupy less than a square millimetre.
        // Keep paper precision for its strokes, holes and any islands inside them.
        let pieces = if rings.len() == 1 {
            rings.clone()
        } else {
            let Ok(profile) = crate::sketch::nested_regions(&rings) else {
                note_once(d, format!("annotation {name}: fill contours nested too deeply"));
                continue;
            };
            let mut pieces = Vec::new();
            for region in profile.regions {
                let mut filled = vec![region.outer];
                for hole in region.holes {
                    filled = walls::subtract_hole(&filled, &hole, true);
                }
                pieces.extend(filled);
            }
            pieces
        };
        let part = std::mem::replace(&mut d.part, Part::Pattern);
        let t = m.region_types.get(type_name.as_deref().unwrap_or(crate::fills::SOLID_BLACK));
        let masking =
            t.is_some_and(|t| t.masking) || type_name.as_deref().is_some_and(|n| n.trim().eq_ignore_ascii_case(crate::fills::MASKING));
        if masking {
            d.fill(&pieces, PAPER);
            regions::mask(d, &pieces);
        }
        let mut layers: Vec<(&crate::fills::FillPattern, Rgb)> = Vec::new();
        if let Some(t) = t {
            for (name, color) in [(&t.background, t.background_color), (&t.foreground, t.foreground_color)] {
                if let Some(p) = name.as_ref().and_then(|n| m.fill_patterns.get(n)) {
                    let color = own(*i).unwrap_or(color);
                    layers.push((p, Rgb(color[0], color[1], color[2])));
                }
            }
        }
        if layers.is_empty() && !masking {
            let [r, g, b] = own(*i).unwrap_or_default();
            d.fill(&pieces, Rgb(r, g, b));
        }
        for (p, color) in layers {
            fill_pattern(d, m, p, &rings, &pieces, color, (P2(0.0, 0.0), 0.0));
        }
        d.part = part;
    }
    for (i, mark) in &marks {
        let ink = own(*i).map_or(INK, |[r, g, b]| Rgb(r, g, b));
        match mark {
            crate::object::annotation::PaperMark::Fill { .. } | crate::object::annotation::PaperMark::Dot { .. } => {
                if let crate::object::annotation::PaperMark::Dot { centre, radius } = mark {
                    let (x, y) = (place.point(*centre), *radius * k);
                    // A disc, not a square: a plan's dot is round at any zoom.
                    let ring: Vec<P2> = (0..24)
                        .map(|j| {
                            let (s, c) = (std::f64::consts::TAU * f64::from(j) / 24.0).sin_cos();
                            P2(x.0 + y * c, x.1 + y * s)
                        })
                        .collect();
                    d.fill(&[ring], ink);
                }
            }
            crate::object::annotation::PaperMark::Line { pts, style } => {
                let pts: Vec<P2> = pts.iter().map(|p| place.point(*p)).collect();
                let begin = d.parts.len();
                match style.as_deref().and_then(|n| m.line_styles.get(n)) {
                    Some(st) => {
                        let mut st = st.clone();
                        st.color = own(*i).unwrap_or(st.color);
                        d.styled(m, &st, pts.iter().map(|p| d.view.px(*p)).collect(), false);
                    }
                    None => d.line(&pts, Pen::FINE, ink, false),
                }
                // A title block can use several paper weights under one
                // annotation owner. Preserve each line's number through
                // weighing, including every stroke of a patterned line.
                if object.is_title_block()
                    && let Some(number) = object.symbols.get(*i).and_then(|s| m.pen_sets.numbers.get(&s.guid))
                {
                    d.parts[begin..].fill(Part::IndexedPen(*number));
                }
                if let Some(n) = style
                    && !m.line_styles.contains_key(n)
                {
                    note_once(d, format!("annotation `{name}`: there's no line style `{n}`; Thin Lines is used"));
                }
            }
            crate::object::annotation::PaperMark::Label {
                at: label_at,
                height,
                text,
                align,
                text_type,
                letter_spacing,
                valign,
                wrap,
                angle: own_angle,
            } => {
                let anchor = place.text(*label_at);
                let turned = text_angle + own_angle;
                let typed = text_type.as_deref().and_then(|n| m.text_type_in(object, n));
                let color = own(*i).or(typed.map(|t| t.color)).map_or(INK, |[r, g, b]| Rgb(r, g, b));
                match typed {
                    Some(t) => {
                        let (layout, along, down) = typed_label(t, text, *wrap, *align, *valign, letter_spacing);
                        let at = NoteFrame { at: d.view.px(anchor), k: px_per_unit as f32, angle: -(turned.to_radians() as f32) };
                        let frame = NoteFrame { at: at.px((-along, -down)), ..at };
                        lettering(d, &layout, frame, color);
                        if t.border {
                            let [l, top, r, b] = layout.border_frame(t);
                            let ring = [(l, top), (r, top), (r, b), (l, b)].into_iter().map(|p| frame.px(p)).collect();
                            d.stroke(ring, t.border_pen, color, None, true);
                        }
                    }
                    None => {
                        if let Some(n) = text_type {
                            note_once(d, format!("annotation `{name}`: there's no text type `{n}`; its lettering is used"));
                        }
                        let (sin, cos) = turned.to_radians().sin_cos();
                        for line in crate::object::lettering(text, *label_at, *height, *align) {
                            let pts: Vec<P2> = line
                                .iter()
                                .map(|p| {
                                    let d = *p - *label_at;
                                    P2(anchor.0 + (d.0 * cos - d.1 * sin) * k, anchor.1 + (d.0 * sin + d.1 * cos) * k)
                                })
                                .collect();
                            d.line(&pts, Pen::FINE, color, false);
                        }
                    }
                }
            }
        }
    }
}

/// The four corners of what label `mark` of annotation object `object` takes, standing at the object's origin unturned, in
/// its millimetres (y up): the frame of its lettering in its text type, turned with it, or the box of its strokes in the
/// object's own lettering. What the Object Editor picks a text by and boxes it in. None for a mark that isn't a label.
pub fn annotation_label_corners(
    m: &Model,
    object: &crate::object::ObjectDefinition,
    mark: &crate::object::annotation::PaperMark,
) -> Option<[P2; 4]> {
    let crate::object::annotation::PaperMark::Label { at, height, text, align, text_type, angle, .. } = mark else {
        return None;
    };
    let turn = *angle;
    match annotation_label_layout(m, object, mark) {
        Some((layout, frame)) => {
            let [l, top, r, b] = layout.frame(0.0);
            Some([(l, top), (r, top), (r, b), (l, b)].map(|q| {
                let (x, y) = frame.px(q);
                P2(f64::from(x), -f64::from(y))
            }))
        }
        None if text_type.as_deref().and_then(|n| m.text_type_in(object, n)).is_some() => None,
        None => {
            let pts: Vec<P2> = crate::object::lettering(text, *at, *height, *align).into_iter().flatten().collect();
            let lo = pts.iter().fold(P2(f64::INFINITY, f64::INFINITY), |a, p| P2(a.0.min(p.0), a.1.min(p.1)));
            let hi = pts.iter().fold(P2(f64::NEG_INFINITY, f64::NEG_INFINITY), |a, p| P2(a.0.max(p.0), a.1.max(p.1)));
            if !(lo.0.is_finite() && hi.0.is_finite()) {
                return None;
            }
            let (sin, cos) = turn.to_radians().sin_cos();
            let turned = |p: P2| {
                let d = p - *at;
                P2(at.0 + d.0 * cos - d.1 * sin, at.1 + d.0 * sin + d.1 * cos)
            };
            Some([lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].map(turned))
        }
    }
}

/// Label `mark` of annotation object `object` as its text type lays it out, standing at the object's origin unturned: its
/// layout, and the frame that puts the layout's millimetres (x right, y down from its top left) in the object's with their y
/// turned over (the frame's `(x, y)` is the object's `P2(x, -y)`). None for a mark that isn't a label in a text type. What the
/// Object Editor writes a text by on the canvas: its caret and its selection on its letters.
pub fn annotation_label_layout(
    m: &Model,
    object: &crate::object::ObjectDefinition,
    mark: &crate::object::annotation::PaperMark,
) -> Option<(crate::text::Layout, NoteFrame)> {
    let crate::object::annotation::PaperMark::Label { at, text, align, text_type, letter_spacing, valign, wrap, angle, .. } = mark else {
        return None;
    };
    let t = text_type.as_deref().and_then(|n| m.text_type_in(object, n))?;
    let (layout, along, down) = typed_label(t, text, *wrap, *align, *valign, letter_spacing);
    let point = NoteFrame { at: (at.0 as f32, -at.1 as f32), k: 1.0, angle: -(angle.to_radians() as f32) };
    Some((layout, NoteFrame { at: point.px((-along, -down)), ..point }))
}

/// Symbols `only` of annotation object `object` (by their places in it) drawn with `values` as `template` draws the object
/// standing at its origin at 1 : 1, each piece owned by `owner`: what the Object Editor draws over its view for what is
/// selected, so the canvas lights it as a project's canvas lights a selected element.
pub fn annotation_symbols(
    template: &Drawing,
    m: &Model,
    object: &crate::object::ObjectDefinition,
    values: &BTreeMap<String, crate::object::Val>,
    only: &[usize],
    owner: Id,
) -> Drawing {
    let mut d = Drawing::new(template.view);
    (d.k, d.paper, d.detail, d.weights) = (template.k, template.paper, template.detail, template.weights);
    let mut f = object.clone();
    f.symbols = only.iter().filter_map(|i| object.symbols.get(*i).cloned()).collect();
    d.owner = Some(owner);
    annotation_marks(&mut d, m, "", &f, values, P2(0.0, 0.0), 0.0, false, 1.0);
    d.owner = None;
    d
}

/// An annotation object's angle kept readable: its top points up, or left at exactly 90°, never
/// down or right, whatever side an elevation looks from.
fn upright(mut angle: f64) -> f64 {
    angle %= 360.0;
    if angle > 180.0 {
        angle -= 360.0;
    }
    if angle > 90.0 {
        angle -= 180.0;
    }
    if angle <= -90.0 {
        angle += 180.0;
    }
    angle
}

/// Draw a heading's annotation object at `at`, turned by `angle`: its instance parameters, the
/// owner values its bindings read, and its built-in text as `heading_text`. False when the heading
/// has no object, or it can't be drawn, so the caller draws its built-in mark instead.
#[allow(clippy::too_many_arguments)]
fn heading_object(
    d: &mut Drawing,
    m: &Model,
    h: &crate::headings::Heading,
    owner: &BTreeMap<&str, String>,
    default: &str,
    at: P2,
    angle: f64,
    view: Option<Guid>,
    paper: bool,
) -> bool {
    let Some(object) = m.heading_object(h) else { return false };
    let values = match m.heading_values(h, owner, default) {
        Ok(v) => v,
        Err(e) => {
            note_once(d, e);
            return false;
        }
    };
    let k = if paper || !object.scale_with_view { 1.0 } else { view.map_or(1.0, |v| scale_of(m, v)) };
    let offset = h.object.as_ref().map_or([0.0, 0.0], |h| h.offset);
    let at = P2(at.0 + offset[0] * k, at.1 + offset[1] * k);
    let name = h.object.as_ref().map_or("annotation", |f| f.name.as_str());
    annotation_marks(d, m, name, object, &values, at, angle, false, k);
    true
}

/// The owner values a section or elevation heading binds: `{number}`, `{name}`, `{type}`, `{scale}`.
fn section_values(m: &Model, v: &Section, view: Option<Guid>) -> BTreeMap<&'static str, String> {
    let t = m.section_type(v);
    let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
    BTreeMap::from([
        ("number", v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default()),
        ("name", v.name.clone()),
        ("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_SECTION.to_string())),
        ("scale", scale),
    ])
}

/// The owner values an elevation heading binds: `{number}`, `{name}`, `{type}`, `{scale}`.
fn elevation_values(m: &Model, v: &Section, view: Option<Guid>) -> BTreeMap<&'static str, String> {
    let t = m.elevation_type(v);
    let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
    BTreeMap::from([
        ("number", v.number.as_deref().map(|n| t.numbering.format(n)).unwrap_or_default()),
        ("name", v.name.clone()),
        ("type", v.type_name.clone().unwrap_or_else(|| crate::headings::DEFAULT_ELEVATION.to_string())),
        ("scale", scale),
    ])
}

/// The owner values a level heading binds: `{name}`, `{level}`, `{value}`, `{elevation}`, `{type}`, `{scale}`.
pub(crate) fn level_values(m: &Model, l: &crate::model::Level, scale: f64) -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("name", l.name.clone()),
        ("level", l.name.clone()),
        ("value", m.level_elevation_text(l)),
        ("elevation", format!("{}", m.level_shown(l))),
        ("type", l.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_LEVEL.to_string())),
        ("scale", format!("1:{scale}")),
    ])
}

/// The owner values a spot elevation binds: `{value}`, `{elevation}`, `{type}`, `{scale}`.
fn spot_values(m: &Model, sp: &crate::model::Spot, scale: f64) -> BTreeMap<&'static str, String> {
    BTreeMap::from([
        ("value", m.elevation_text(sp)),
        ("elevation", m.spot_reads(sp).map(|z| format!("{z}")).unwrap_or_default()),
        ("type", sp.type_name.clone().unwrap_or_else(|| crate::elevation_types::DEFAULT_SPOT.to_string())),
        ("scale", format!("1:{scale}")),
    ])
}

/// The corners of an annotation instance's box, in the view's own terms: what its plan's extent and its picking need.
fn annotation_corners(m: &Model, a: &Annotation, n: f64) -> Vec<P2> {
    let Some(f) = m.objects.get(&a.object).filter(|f| f.is_paper()) else { return Vec::new() };
    let Ok(values) = m.annotation_values(a, f) else { return Vec::new() };
    let Ok(Some([lo, hi])) = crate::object::annotation::bounds(f, &values) else { return Vec::new() };
    let k = if f.scale_with_view { n } else { 1.0 };
    let place = AnnotationPlace { at: a.at, angle: a.angle, mirrored: a.mirrored, k };
    [P2(lo.0, lo.1), P2(hi.0, lo.1), P2(hi.0, hi.1), P2(lo.0, hi.1)].into_iter().map(|p| place.point(p)).collect()
}

fn note_once(d: &mut Drawing, note: String) {
    if d.notes.len() < 32 && !d.notes.contains(&note) {
        d.notes.push(note);
    }
}

pub(crate) fn dimension_lettering(
    d: &mut Drawing,
    style: &crate::dims::DimensionType,
    layout: &crate::text::Layout,
    frame: NoteFrame,
    color: Rgb,
) {
    let opaque = style.background == crate::dims::Background::Opaque;
    if opaque || style.framed {
        let [l, t, r, b] = layout.frame(0.3);
        let ring: Vec<_> = [(l, t), (r, t), (r, b), (l, b)].into_iter().map(|p| frame.px(p)).collect();
        let prev = d.part;
        if opaque {
            d.part = if style.background_number == 0 { Part::Paper } else { Part::IndexedPen(style.background_number) };
            d.push(Prim::Fill { rings: vec![ring.clone()], color: PAPER, alpha: 255 });
        }
        if style.framed {
            d.part = if style.frame_number == 0 { prev } else { Part::IndexedPen(style.frame_number) };
            d.stroke(ring, style.line_pen, color, None, true);
        }
        d.part = prev;
    }
    let begin = d.parts.len();
    lettering(d, layout, frame, color);
    if style.text_number != 0 {
        d.parts[begin..].fill(Part::IndexedPen(style.text_number));
    }
}

/// `layout` lettered where `frame` puts it, in `color`: a note's text, or a title block's.
pub fn lettering(d: &mut Drawing, layout: &crate::text::Layout, frame: NoteFrame, color: Rgb) {
    let from = d.prims.len();
    lettering_fallback(d, layout, frame, color);
    let fallback = d.prims.split_off(from);
    d.owners.truncate(from);
    d.parts.truncate(from);
    d.pens.truncate(from);
    d.subs.truncate(from);
    if !fallback.is_empty() {
        let part = std::mem::replace(&mut d.part, Part::Text);
        d.push(Prim::Text { frame, layout: std::sync::Arc::new(layout.clone()), fallback });
        d.part = part;
    }
}

pub fn lettering_fallback(d: &mut Drawing, layout: &crate::text::Layout, frame: NoteFrame, color: Rgb) {
    let f = |(x, y): (f32, f32)| frame.px((f64::from(x), f64::from(y)));
    let k = frame.k;
    let part = std::mem::replace(&mut d.part, Part::Text);
    let drawn = layout.drawn();
    for letter in &drawn.fill {
        d.push(Prim::Fill { alpha: 255, rings: letter.iter().map(|r| r.iter().copied().map(f).collect()).collect(), color });
    }
    for (pts, width) in drawn.strokes {
        d.push(Prim::Line { pts: pts.into_iter().map(f).collect(), width: (width * k).max(1.0), color, dash: None, closed: false });
    }
    for (a, b) in drawn.underlines {
        d.push(Prim::Line {
            pts: vec![frame.px(a), frame.px(b)],
            width: (drawn.underline_width * k).max(1.0),
            color,
            dash: None,
            closed: false,
        });
    }
    d.part = part;
}

/// Where lettering with its top left at paper point `top_left`, turned `angle` degrees counter-clockwise, lands in `d`.
pub(crate) fn frame_at(d: &Drawing, top_left: P2, angle: f64) -> NoteFrame {
    NoteFrame { at: d.view.px(top_left), k: d.px(sheet::DENSITY as f32), angle: -(angle.to_radians() as f32) }
}

/// A spot elevation's mark at pixel `at`: the marker its type draws standing on the point, and the height it reads over a
/// line beside it.
pub(crate) fn spot_mark(d: &mut Drawing, m: &Model, sp: &crate::model::Spot, (x, y): (f32, f32), anchor: P2) {
    let t = m.spot_elevation_type(sp);
    let text = m.spot_heading_text(sp);
    if t.symbol == crate::elevation_types::SpotElevationSymbol::AnnotationObject && t.heading.object.is_some() {
        let paper = m.sheet(sp.view).is_some();
        let scale = if paper { 1.0 } else { scale_of(m, sp.view) };
        let owner = spot_values(m, sp, scale);
        if heading_object(d, m, &t.heading, &owner, &text, anchor, 0.0, Some(sp.view), paper) {
            return;
        }
    }
    let from = d.prims.len();
    let triangle = t.symbol == crate::elevation_types::SpotElevationSymbol::Triangle;
    // Laid out at k = 1 and grown once with the view below (`d.grow`): `d.px` here would scale it twice.
    let half = if triangle { t.symbol_size as f32 } else { 0.0 };
    let rise = t.symbol_size as f32 * 1.6;
    if triangle {
        d.push(Prim::Fill { alpha: 255, rings: vec![vec![(x, y), (x + half, y - rise), (x - half, y - rise)]], color: INK });
    }
    let tt = crate::elevation_types::ElevationLettering::lettering(&t);
    let layout = crate::text::layout(&tt, &text, &crate::text::styles(&tt, &text, false, &[]));
    let (w, h) = (label_width(&layout, &text, sheet::DENSITY as f32), layout.size as f32 * sheet::DENSITY as f32);
    let (tx, ty) = (t.heading.text_offset[0] as f32, t.heading.text_offset[1] as f32);
    let (cx, cy) = (x + 7.0 + w / 2.0 + tx, y - rise - h / 2.0 + ty);
    if triangle {
        // The shelf belongs to the triangle; a rectangle frame or no marker has none.
        d.stroke(vec![(x - half, y - rise), (x + 9.0 + w, y - rise)], Pen::PROJECTION, INK, None, false);
    }
    if t.symbol == crate::elevation_types::SpotElevationSymbol::Rectangle {
        // A rectangle round the label, as Ukrainian drawings mark a level.
        let pad = 2.0;
        let rect = vec![
            (cx - w / 2.0 - pad, cy - h / 2.0 - pad),
            (cx + w / 2.0 + pad, cy - h / 2.0 - pad),
            (cx + w / 2.0 + pad, cy + h / 2.0 + pad),
            (cx - w / 2.0 - pad, cy + h / 2.0 + pad),
        ];
        let paper: Vec<P2> = rect.iter().map(|&p| d.view.mm(p)).collect();
        d.fill(&[paper], PAPER);
        d.stroke(rect, Pen::PROJECTION, INK, None, true);
    }
    draw_label(d, &layout, &text, (cx, cy), tt.color, sheet::DENSITY as f32);
    d.grow(from, (x, y));
}

/// The width, px, `text` takes in `layout` at `k` pixels a paper millimetre: our lettering's own strokes, else its advance.
fn label_width(layout: &crate::text::Layout, text: &str, k: f32) -> f32 {
    if crate::text::is_lettering(&layout.font) { font::width(text, layout.size as f32 * k) } else { layout.width as f32 * k }
}

/// `layout` centred on pixel `center`, in its own lettering and colour, laid out at k = 1: the mark that calls it grows it
/// once with the view.
fn draw_label(d: &mut Drawing, layout: &crate::text::Layout, text: &str, center: (f32, f32), color: [u8; 3], k: f32) {
    let ink = Rgb(color[0], color[1], color[2]);
    if crate::text::is_lettering(&layout.font) {
        // Our single-stroke lettering is `Drawing::text`'s own: exact, and what every drawing drew before types.
        d.text(text, center, layout.size as f32 * k, ink);
        return;
    }
    // Its capitals' height, as `Drawing::text` centres a label: not the line's descender and leading.
    let (w, h) = (layout.width as f32, layout.size as f32);
    let origin = (center.0 - w * k / 2.0, center.1 - h * k / 2.0);
    let at = |(x, y): (f32, f32)| (origin.0 + x * k, origin.1 + y * k);
    // `Part::Text` is what tells the canvas to fill these rings by the non-zero rule, holes and all; an ordinary fill
    // triangulates each ring on its own and would blacken a `0`.
    let part = std::mem::replace(&mut d.part, Part::Text);
    let drawn = layout.drawn();
    for glyph in &drawn.fill {
        let rings = glyph.iter().map(|ring| ring.iter().copied().map(at).collect()).collect();
        d.push(Prim::Fill { alpha: 255, rings, color: ink });
    }
    for (pts, width) in &drawn.strokes {
        let pts: Vec<(f32, f32)> = pts.iter().copied().map(at).collect();
        d.push(Prim::Line { pts, width: (width * k).max(1.0), color: ink, dash: None, closed: false });
    }
    for (a, b) in &drawn.underlines {
        d.push(Prim::Line {
            pts: vec![at((a.0 as f32, a.1 as f32)), at((b.0 as f32, b.1 as f32))],
            width: (drawn.underline_width * k).max(1.0),
            color: ink,
            dash: None,
            closed: false,
        });
    }
    d.part = part;
}

/// The location's angle is clockwise from project north. The plan's counter-clockwise turn puts true north back up.
fn north_arrow(d: &mut Drawing, m: &Model, at: P2) {
    let (east, north) = (m.site().rotation - d.view.angle).to_radians().sin_cos();
    let (dx, dy) = (east as f32, -north as f32);
    let base = d.view.px(at);
    let zoom = d.k;
    let point = |forward, side| (base.0 + zoom * (forward * dx - side * dy), base.1 + zoom * (forward * dy + side * dx));
    let tip = point(32.0, 0.0);
    d.stroke(vec![base, tip], BY_CATEGORY, INK, None, false);
    d.stroke(vec![point(22.0, -5.0), tip, point(22.0, 5.0)], BY_CATEGORY, INK, None, false);
    d.text("N", point(44.0, 0.0), d.px(10.0), INK);
}

/// A spot slope: from its point an arrow 24 px long pointing downhill, and the fall over it, as `1.5%`; on the level, `0%`
/// alone; `?` while its host has no top there.
fn slope_mark(d: &mut Drawing, at: P2, read: Option<(f64, Option<P2>)>) {
    let from = d.prims.len();
    let (x, y) = d.view.px(at);
    let text = read.map_or_else(|| "?".into(), |(f, _)| format!("{}%", figure(f)));
    let w = font::width(&text, 10.0);
    match read.and_then(|(_, way)| way) {
        Some(way) => {
            // Downhill on paper: the way in plan, as the view turns it, 24 px long.
            let (fx, fy) = d.view.px(at + way * 1000.0);
            let (dx, dy) = (fx - x, fy - y);
            let n = dx.hypot(dy).max(1e-6);
            let (ux, uy) = (dx / n, dy / n);
            let tip = (x + ux * 24.0, y + uy * 24.0);
            d.stroke(vec![(x, y), tip], Pen::PROJECTION, INK, None, false);
            let back = (tip.0 - ux * 6.0, tip.1 - uy * 6.0);
            let side = (-uy * 3.0, ux * 3.0);
            d.push(Prim::Fill {
                alpha: 255,
                rings: vec![vec![tip, (back.0 + side.0, back.1 + side.1), (back.0 - side.0, back.1 - side.1)]],
                color: INK,
            });
            // Its fall beside the arrow's middle, upright.
            d.text(&text, (x + ux * 12.0 + w / 2.0 + 4.0 * uy.abs(), y + uy * 12.0 - 8.0), 10.0, INK);
        }
        None => d.text(&text, (x + w / 2.0 + 4.0, y - 8.0), 10.0, INK),
    }
    d.grow(from, (x, y));
}

/// A level's label marker at the end `at` of its line: an open triangle pointing down, or a circle, as its type says.
fn level_marker(d: &mut Drawing, (x, y): (f32, f32), t: &crate::elevation_types::LevelType) {
    let size = d.px(t.symbol_size as f32);
    match t.symbol {
        crate::elevation_types::LevelSymbol::None => {}
        crate::elevation_types::LevelSymbol::Triangle => {
            d.stroke(vec![(x, y), (x - size / 2.0, y - size), (x + size / 2.0, y - size)], Pen::PROJECTION, INK, None, true);
        }
        crate::elevation_types::LevelSymbol::AnnotationObject => {}
        crate::elevation_types::LevelSymbol::Circle => {
            let r = size / 2.0;
            let ring: Vec<(f32, f32)> = (0..32)
                .map(|i| {
                    (
                        x + r * (f64::from(i) * std::f64::consts::PI / 16.0).cos() as f32,
                        y + r * (f64::from(i) * std::f64::consts::PI / 16.0).sin() as f32,
                    )
                })
                .collect();
            d.stroke(ring, Pen::PROJECTION, INK, None, true);
        }
    }
}

/// A tag: a door's mark in a box, a window's in a hexagon, over a paper fill; any other element's label as plain
/// text over a paper fill; with a leader, a line to the point it names.
fn tag(d: &mut Drawing, m: &Model, t: &Tag, rooms: &crate::rooms::Rooms) {
    let Some(anchor) = m.anchor(t.host) else { return };
    let head = anchor + t.offset;
    if t.leader {
        d.line(&[anchor, head], Pen::PROJECTION, INK, false);
    }
    let text = m.tag_text_with(t, rooms);
    let (x, y) = d.view.px(head);
    let from = d.prims.len();
    let (w, h) = ((font::width(&text, 10.0) / 2.0 + 5.0).max(8.0), 8.0);
    let ring = if matches!(m.elements.get(t.host), Some(Element::Window(_))) {
        vec![(x - w - 4.0, y), (x - w, y - h), (x + w, y - h), (x + w + 4.0, y), (x + w, y + h), (x - w, y + h)]
    } else {
        vec![(x - w, y - h), (x + w, y - h), (x + w, y + h), (x - w, y + h)]
    };
    d.push(Prim::Fill { alpha: 255, rings: vec![ring.clone()], color: PAPER });
    // Openings' marks sit in a box or a hexagon; anything else's label is plain text.
    if matches!(m.elements.get(t.host), Some(Element::Door(_) | Element::Window(_))) {
        d.stroke(ring, Pen::PROJECTION, INK, None, true);
    }
    d.text(&text, (x, y), 10.0, INK);
    d.grow(from, (x, y));
}

/// A circuit in the plan of its board's level: its home run, a dashed line from its first device toward the board (up to 800 mm,
/// never past the middle) with an arrowhead, and its number in a tag past the head. A circuit with no device, or whose board has no
/// place, is not drawn.
fn circuit_mark(d: &mut Drawing, m: &Model, c: &crate::electrical::Circuit) {
    let Some(from) = c.devices.iter().find_map(|g| m.anchor(*g)) else { return };
    let Some(to) = m.anchor(c.panel) else { return };
    let length = from.dist(to);
    if length < 1.0 {
        return;
    }
    let head = from + (to - from).unit() * (length / 2.0).min(800.0);
    d.dashed(&[from, head], Pen::PROJECTION, INK, false);
    let (a, b) = (d.view.px(from), d.view.px(head));
    let from_prim = d.prims.len();
    let (ux, uy) = arrow(d, a, b);
    // The number, in a tag past the arrowhead.
    let text = c.number.to_string();
    let (x, y) = (b.0 + ux * 16.0, b.1 + uy * 16.0);
    let (w, h) = ((font::width(&text, 10.0) / 2.0 + 5.0).max(8.0), 8.0);
    d.push(Prim::Fill { alpha: 255, rings: vec![vec![(x - w, y - h), (x + w, y - h), (x + w, y + h), (x - w, y + h)]], color: PAPER });
    d.text(&text, (x, y), 10.0, INK);
    d.grow(from_prim, (x, y));
}

/// The way a section or elevation looks, on screen (y down).
fn looking_px(view: &View, v: &Section) -> (f32, f32) {
    let (x, y) = view.along(v.looking());
    let n = x.hypot(y).max(1e-12);
    ((x / n) as f32, (y / n) as f32)
}

/// The section's reference from its one viewport, using the sheet's current number.
fn section_reference(m: &Model, id: Id) -> Option<String> {
    let view = m.elements.guid(id)?;
    m.lookup().referrers(&view).find_map(|id| match m.elements.get(id) {
        Some(Element::Viewport(v)) if v.view == view => Some(format!("{}/{}", v.detail_number?, m.sheet(v.sheet)?.number)),
        _ => None,
    })
}

/// A section's line in plan, dashed, with its head at its start (a flag pointing the way it
/// looks, its label and sheet reference behind it) and a tick at its end. Its type says which marks and what text.
fn section_mark(d: &mut Drawing, m: &Model, id: Id, v: &Section, view: Option<Guid>) {
    let (a, b) = (d.view.px(v.start), d.view.px(v.end));
    let t = m.section_type(v);
    let dash = d.note_dash(&[18.0, 5.0]);
    d.stroke(vec![a, b], Pen::MEDIUM, INK, dash, false);
    let (lx, ly) = looking_px(&d.view, v);
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let text = m.section_heading_text(v);
    let start_heading = if t.start_marker == crate::headings::SectionMarker::AnnotationObject {
        t.start_object.clone().map(|object| crate::headings::Heading { object: Some(object), ..Default::default() })
    } else {
        None
    };
    let end_heading = if t.end_marker == crate::headings::SectionMarker::AnnotationObject {
        t.end_object.clone().map(|object| crate::headings::Heading { object: Some(object), ..Default::default() })
    } else {
        None
    };
    let owner = section_values(m, v, view);
    let angle = (v.end - v.start).1.atan2((v.end - v.start).0).to_degrees();
    let start_drawn = start_heading.is_some_and(|h| heading_object(d, m, &h, &owner, &text, v.start, angle, view, false));
    let end_drawn = end_heading.is_some_and(|h| heading_object(d, m, &h, &owner, &text, v.end, angle, view, false));
    if !start_drawn {
        let from = d.prims.len();
        match t.start_marker {
            crate::headings::SectionMarker::Flag | crate::headings::SectionMarker::AnnotationObject => {
                d.push(Prim::Fill {
                    alpha: 255,
                    rings: vec![vec![a, (a.0 + ux * 12.0, a.1 + uy * 12.0), (a.0 + lx * 12.0, a.1 + ly * 12.0)]],
                    color: INK,
                });
            }
            crate::headings::SectionMarker::Tick => {
                d.stroke(vec![a, (a.0 + lx * 9.0, a.1 + ly * 9.0)], Pen::MEDIUM, INK, None, false);
            }
            crate::headings::SectionMarker::None => {}
        }
        let ink = Rgb(t.text_color[0], t.text_color[1], t.text_color[2]);
        let size = t.text_size as f32;
        // The text stays horizontal. Project its half-size onto the section line so a
        // vertical cut clears the flag by the text height, regardless of the name length.
        let setback = |label: &str| (ux.abs() * font::width(label, size) + uy.abs() * size) / 2.0 + 8.0;
        let back = setback(&text);
        let at = (a.0 - ux * back + t.heading.text_offset[0] as f32, a.1 - uy * back + t.heading.text_offset[1] as f32);
        d.text(&text, at, size, ink);
        // Keep the reference close to the head even when a long section name reaches the view edge.
        if let Some(reference) = section_reference(m, id) {
            let back = setback(&reference);
            let line = if uy > 0.0 { -1.4 * size } else { 1.4 * size };
            d.text(&reference, (a.0 - ux * back + t.heading.text_offset[0] as f32, at.1 + line), size, ink);
        }
        d.grow(from, a);
    }
    if !end_drawn {
        let from = d.prims.len();
        match t.end_marker {
            crate::headings::SectionMarker::Tick | crate::headings::SectionMarker::AnnotationObject => {
                d.stroke(vec![b, (b.0 + lx * 9.0, b.1 + ly * 9.0)], Pen::MEDIUM, INK, None, false);
            }
            crate::headings::SectionMarker::Flag => {
                d.push(Prim::Fill {
                    alpha: 255,
                    rings: vec![vec![b, (b.0 + ux * 12.0, b.1 + uy * 12.0), (b.0 + lx * 12.0, b.1 + ly * 12.0)]],
                    color: INK,
                });
            }
            crate::headings::SectionMarker::None => {}
        }
        d.grow(from, b);
    }
}

/// The rectangle of the fragment a callout shows, on the view it is a fragment of: what it takes, and what moves with its
/// mark. Drawn in the parent's own line, at its annotation's size.
fn detail_boundary(d: &mut Drawing, v: &crate::model::DetailView) {
    let [a, b] = v.region;
    let corners = [a, P2(b.0, a.1), b, P2(a.0, b.1)];
    let pts: Vec<(f32, f32)> = corners.iter().map(|p| d.view.px(*p)).collect();
    d.stroke(pts, Pen::MEDIUM, INK, None, true);
}

/// A detail view's callout in its parent: a circle 8 mm across on the paper, holding its number, and a line to the middle
/// of the fragment it shows. It grows with the view's annotation, as a section's mark does.
fn detail_mark(d: &mut Drawing, v: &crate::model::DetailView) {
    // Its circle stands where its mark is, or just outside the fragment's north-east corner before it is moved: 4 mm on
    // the paper, as big as the view's annotation.
    let k = d.k;
    let r = (4.0 * sheet::DENSITY) as f32 * k;
    let (at, target) = match v.mark {
        Some(mark) => {
            let target = detail_boundary_point(v.region, mark);
            (d.view.px(mark), d.view.px(target))
        }
        None => {
            let corner = d.view.px(v.region[1]);
            ((corner.0 + 0.9 * r, corner.1 - 0.9 * r), corner)
        }
    };
    // The leader, from the circle's rim to the fragment's boundary: it stops there, never running on to its middle.
    let (dx, dy) = (target.0 - at.0, target.1 - at.1);
    let len = dx.hypot(dy).max(1e-6);
    d.stroke(vec![(at.0 + dx / len * r, at.1 + dy / len * r), target], Pen::MEDIUM, INK, None, false);
    let ring: Vec<(f32, f32)> = (0..40)
        .map(|i| {
            let t = f64::from(i) * PI / 20.0;
            (at.0 + r * t.cos() as f32, at.1 + r * t.sin() as f32)
        })
        .collect();
    d.push(Prim::Fill { alpha: 255, rings: vec![ring.clone()], color: PAPER });
    d.stroke(ring, Pen::BUBBLE, INK, None, true);
    // Its name, shrunk to fit the circle when it is long.
    let text = v.label();
    let per_pixel = font::width(text, 1.0).max(1e-6);
    let height = (10.0 * k).min(1.6 * r / per_pixel).max(4.0 * k);
    d.text(text, at, height, INK);
}

/// Where the ray from the middle of `region` through `from` meets its boundary, mm. A mark outside the fragment draws
/// its leader to the near side; one inside, to the side beyond it.
pub fn detail_boundary_point([lo, hi]: [P2; 2], from: P2) -> P2 {
    let c = (lo + hi) * 0.5;
    let mut d = from - c;
    if d.length() <= TOL {
        d = P2(1.0, 0.0);
    }
    let mut near: Option<f64> = None;
    for x in [lo.0, hi.0] {
        let t = (x - c.0) / d.0;
        let y = c.1 + d.1 * t;
        if d.0.abs() > 1e-12 && t > 0.0 && (lo.1 - TOL..=hi.1 + TOL).contains(&y) {
            near = near.map_or(Some(t), |n| Some(n.min(t)));
        }
    }
    for y in [lo.1, hi.1] {
        let t = (y - c.1) / d.1;
        let x = c.0 + d.0 * t;
        if d.1.abs() > 1e-12 && t > 0.0 && (lo.0 - TOL..=hi.0 + TOL).contains(&x) {
            near = near.map_or(Some(t), |n| Some(n.min(t)));
        }
    }
    near.map_or(c, |t| c + d * t)
}

/// An elevation mark's ring, in pixels across from its centre.
const MARK_R: f32 = 9.0;

/// How far an elevation mark's arrow reaches past its ring, in pixels.
const MARK_ARROW: f32 = 7.0;

/// How far an elevation mark's name stands behind its ring, in pixels.
const MARK_NAME_GAP: f32 = 6.0;

/// The room kept clear round an elevation mark's box ([`elevation_mark_box`]), in pixels.
const MARK_CLEAR: f32 = 4.0;

/// Where the text of an elevation mark of type `t` stands, its centre at pixel `c` and looking (`lx`, `ly`): behind it.
fn mark_text_at(t: &crate::headings::ElevationType, text: &str, c: (f32, f32), (lx, ly): (f32, f32)) -> (f32, f32) {
    let back = MARK_R + MARK_NAME_GAP + font::width(text, t.text_size as f32) / 2.0 * lx.abs() + MARK_NAME_GAP * ly.abs();
    (c.0 - lx * back + t.heading.text_offset[0] as f32, c.1 - ly * back + t.heading.text_offset[1] as f32)
}

/// The box an elevation mark takes in pixels (`[left, top, right, bottom]`), its ring, its arrow and its text, `k` times as
/// big as annotation is, a gap round it: what [`elevation_mark`] draws.
// shortcut: a mark drawn by an annotation object is taken to be the built-in mark's size; measure the object's own if names
// start running into one.
pub(crate) fn elevation_mark_box(view: &View, m: &Model, v: &Section, k: f32) -> [f32; 4] {
    let c = view.px(crate::elevation::mark(v));
    let (t, text) = (m.elevation_type(v), m.elevation_heading_text(v));
    let at = mark_text_at(&t, &text, c, looking_px(view, v));
    let (w, h) = (font::width(&text, t.text_size as f32), t.text_size as f32);
    let reach = MARK_R + MARK_ARROW;
    let grown = |from: f32, to: f32| from + (to - from) * k;
    [
        grown(c.0, (c.0 - reach).min(at.0 - w / 2.0)) - MARK_CLEAR,
        grown(c.1, (c.1 - reach).min(at.1 - h / 2.0)) - MARK_CLEAR,
        grown(c.0, (c.0 + reach).max(at.0 + w / 2.0)) + MARK_CLEAR,
        grown(c.1, (c.1 + reach).max(at.1 + h / 2.0)) + MARK_CLEAR,
    ]
}

/// An elevation's marker in plan, where its mark stands (its line's middle unless it was moved apart): a circle with a flag pointing the way it
/// looks, and its label behind it. Its type says which mark and what text.
fn elevation_mark(d: &mut Drawing, m: &Model, v: &Section, view: Option<Guid>) {
    const R: f32 = MARK_R;
    let t = m.elevation_type(v);
    let c = d.view.px(crate::elevation::mark(v));
    let text = m.elevation_heading_text(v);
    if t.marker == crate::headings::ElevationMarker::AnnotationObject && t.heading.object.is_some() {
        let owner = elevation_values(m, v, view);
        let line = v.end - v.start;
        let angle = line.1.atan2(line.0).to_degrees();
        if heading_object(d, m, &t.heading, &owner, &text, crate::elevation::mark(v), angle, view, false) {
            return;
        }
    }
    let from = d.prims.len();
    let (lx, ly) = looking_px(&d.view, v);
    match t.marker {
        crate::headings::ElevationMarker::CircleFlag | crate::headings::ElevationMarker::AnnotationObject => {
            let ring: Vec<(f32, f32)> = (0..32)
                .map(|i| {
                    let t = f64::from(i) * PI / 16.0;
                    (c.0 + R * t.cos() as f32, c.1 + R * t.sin() as f32)
                })
                .collect();
            d.push(Prim::Fill { alpha: 255, rings: vec![ring.clone()], color: PAPER });
            d.stroke(ring, Pen::BUBBLE, INK, None, true);
            let side = (-ly * R * 0.8, lx * R * 0.8);
            let tip = R + MARK_ARROW;
            let flag = vec![(c.0 + side.0, c.1 + side.1), (c.0 + lx * tip, c.1 + ly * tip), (c.0 - side.0, c.1 - side.1)];
            d.push(Prim::Fill { alpha: 255, rings: vec![flag], color: INK });
        }
        crate::headings::ElevationMarker::Arrow => {
            let side = (-ly * R * 0.6, lx * R * 0.6);
            let tip = R + MARK_ARROW;
            let arrow = vec![(c.0 + lx * tip, c.1 + ly * tip), (c.0 + side.0, c.1 + side.1), (c.0 - side.0, c.1 - side.1)];
            d.push(Prim::Fill { alpha: 255, rings: vec![arrow], color: INK });
        }
        crate::headings::ElevationMarker::None => {}
    }
    let ink = Rgb(t.text_color[0], t.text_color[1], t.text_color[2]);
    d.text(&text, mark_text_at(&t, &text, c, (lx, ly)), t.text_size as f32, ink);
    d.grow(from, c);
}

/// A grid line drawn in its type's pattern, pen and colour, with a bubble holding its name beyond each end.
pub(crate) fn grid(d: &mut Drawing, m: &Model, g: &Grid, start: P2, end: P2, view: Option<Guid>) {
    // A file that names a type it no longer has (a broken file, which `check` wouldn't pass) draws in the project's default.
    let t = m
        .grid_types
        .get(&g.type_name)
        .or_else(|| crate::grids::default_type(&m.grid_types, m.language).and_then(|n| m.grid_types.get(n)))
        .cloned()
        .unwrap_or_default();
    let color = Rgb(t.color[0], t.color[1], t.color[2]);
    // Pixels to a mm of paper: the pattern's and the bubble's lengths are paper mm, as a detail line's are.
    let px_per_mm = sheet::DENSITY as f32 * d.paper;
    let (a, b) = (d.view.px(start), d.view.px(end));
    let dash = t.line_pattern.as_ref().and_then(|n| m.line_patterns.get(n)).and_then(|p| grid_dash(p, p.density(px_per_mm, d.view.scale)));
    if !d.balanced_dashes(&[a, b], dash.as_deref(), d.width(t.line_pen), color, Some(t.line_pen)) {
        d.stroke(vec![a, b], t.line_pen, color, dash, false);
    }
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let dir = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let layout = crate::text::layout(&t.text_type(), &g.name, &[]);
    // Big enough for the name, and never smaller than a quarter of a millimetre of paper across: a ring round nothing reads
    // as a dot on the end of the line.
    let radius = t.bubble_diameter.map_or_else(|| (0.6 * t.text_size + layout.width.max(layout.height) / 2.0).max(2.2), |d| d / 2.);
    let r = radius as f32 * px_per_mm;
    let mut object = [false, false];
    if t.symbol == crate::grids::GridSymbol::AnnotationObject {
        let scale = view.map_or_else(|| "1:100".to_string(), |id| format!("1:{}", scale_of(m, id)));
        let owner = BTreeMap::from([("name", g.name.clone()), ("type", g.type_name.clone()), ("scale", scale)]);
        let angle = (end - start).1.atan2((end - start).0).to_degrees();
        object[0] = t.start_marker && heading_object(d, m, &t.heading, &owner, &g.name, start, angle, view, false);
        object[1] = t.end_marker && heading_object(d, m, &t.heading, &owner, &g.name, end, angle, view, false);
    }
    if t.symbol == crate::grids::GridSymbol::None {
        return;
    }
    for (i, ((x, y), k)) in [(a, -1.0f32), (b, 1.0f32)].into_iter().enumerate() {
        if object[i] || ![t.start_marker, t.end_marker][i] {
            continue;
        }
        let c = (x + dir.0 * r * k, y + dir.1 * r * k);
        let ring = (0..32).map(|i| {
            let th = i as f32 * (PI as f32) / 16.0;
            (c.0 + r * th.cos(), c.1 + r * th.sin())
        });
        d.stroke(ring.collect(), t.line_pen, color, None, true);
        // Its name, centred in the bubble: mm of paper, as a note's lettering is.
        let frame = NoteFrame {
            at: (c.0 - layout.width as f32 / 2.0 * px_per_mm, c.1 - layout.height as f32 / 2.0 * px_per_mm),
            k: px_per_mm,
            angle: 0.0,
        };
        lettering_fallback(d, &layout, frame, color);
    }
}

/// Site's three origins where `shows` says a view shows them, and `inside` its crop: the Internal Origin as two arrows along
/// the project's x and y, the Project Base Point as a circle with a cross in it, the Survey Point as a circle with a
/// triangle in it, as Revit draws them. Annotation-sized, and no element's, so never picked.
pub(crate) fn origin_marks(d: &mut Drawing, m: &Model, shows: impl Fn(&str) -> bool, to: impl Fn([f64; 3]) -> Option<P2>) {
    const R: f32 = 9.0;
    const BLUE: Rgb = Rgb(40, 80, 170);
    let ring = |c: (f32, f32)| -> Vec<(f32, f32)> {
        (0..40)
            .map(|i| {
                let t = f64::from(i) * PI / 20.0;
                (c.0 + R * t.cos() as f32, c.1 + R * t.sin() as f32)
            })
            .collect()
    };
    let co = &m.coordinates;
    use crate::coordinates::Point;
    d.owner = Point::Internal.id(m);
    if shows("internalorigin")
        && let Some(at) = to([0.0; 3])
    {
        let (x, y) = d.view.px(at);
        let from = d.prims.len();
        for (ink, (dx, dy)) in [(Rgb(200, 40, 40), (1.0, 0.0)), (Rgb(30, 150, 60), (0.0, -1.0))] {
            let tip = (x + dx * 24.0, y + dy * 24.0);
            d.stroke(vec![(x, y), tip], Pen::PROJECTION, ink, None, false);
            let (px, py) = (-dy, dx);
            let head = vec![
                (tip.0 - dx * 6.0 + px * 3.5, tip.1 - dy * 6.0 + py * 3.5),
                tip,
                (tip.0 - dx * 6.0 - px * 3.5, tip.1 - dy * 6.0 - py * 3.5),
            ];
            d.stroke(head, Pen::PROJECTION, ink, None, false);
        }
        d.grow(from, (x, y));
        d.on_top.extend(d.owner);
    }
    d.owner = Point::Base.id(m);
    if shows("projectbasepoint")
        && let Some(at) = to(co.base)
    {
        let c = d.view.px(at);
        let from = d.prims.len();
        d.stroke(ring(c), Pen::PROJECTION, BLUE, None, true);
        let k = R * std::f32::consts::FRAC_1_SQRT_2;
        d.stroke(vec![(c.0 - k, c.1 - k), (c.0 + k, c.1 + k)], Pen::PROJECTION, BLUE, None, false);
        d.stroke(vec![(c.0 - k, c.1 + k), (c.0 + k, c.1 - k)], Pen::PROJECTION, BLUE, None, false);
        d.grow(from, c);
        d.on_top.extend(d.owner);
    }
    d.owner = Point::Survey.id(m);
    if shows("surveypoint")
        && let Some(at) = to(co.survey)
    {
        let c = d.view.px(at);
        let from = d.prims.len();
        d.stroke(ring(c), Pen::PROJECTION, BLUE, None, true);
        let h = R * 0.8;
        d.stroke(vec![(c.0, c.1 - h), (c.0 + h * 0.87, c.1 + h * 0.5), (c.0 - h * 0.87, c.1 + h * 0.5)], Pen::PROJECTION, BLUE, None, true);
        d.grow(from, c);
        d.on_top.extend(d.owner);
    }
    d.owner = None;
}

/// The on and off lengths of a grid's line pattern in pixels, no segment shorter than 2 px: a dot is 0.01 mm on paper, a
/// fraction of a pixel that a canvas kept between frames loses while a view moves, so the dot of a chain would go.
fn grid_dash(pattern: &crate::lines::LinePattern, px_per_mm: f32) -> Option<Vec<f32>> {
    pattern.dash(px_per_mm).map(|dash| dash.into_iter().map(|x| x.max(2.0)).collect())
}

/// A camera's symbol in plan, at its eye: a little body pointing the way it looks, a line to what it looks at, and its name
/// behind it. Drawn as a section's or an elevation's mark is (the symbol grows with the view's annotation).
fn camera_mark(d: &mut Drawing, v: &View3D) {
    let Some(cam) = v.camera else { return };
    let a = d.view.px(P2(cam.eye[0], cam.eye[1]));
    let b = d.view.px(P2(cam.target[0], cam.target[1]));
    // The line to what it looks at, dashed, at the model's size.
    let dash = d.dash(&[12.0, 6.0]);
    d.stroke(vec![a, b], Pen::PROJECTION, INK, dash, false);
    // The symbol, drawn at its own size then grown as the view's annotation is.
    let len = (b.0 - a.0).hypot(b.1 - a.1).max(1e-3);
    let (ux, uy) = ((b.0 - a.0) / len, (b.1 - a.1) / len);
    let (px, py) = (-uy, ux);
    let from = d.prims.len();
    // The body: a small box square to the line, centred a little behind the eye.
    let (back, half, depth) = (-7.0f32, 9.0f32, 8.0f32);
    let c = (a.0 + ux * back, a.1 + uy * back);
    let body = vec![
        (c.0 - ux * depth + px * half, c.1 - uy * depth + py * half),
        (c.0 + ux * depth + px * half, c.1 + uy * depth + py * half),
        (c.0 + ux * depth - px * half, c.1 + uy * depth - py * half),
        (c.0 - ux * depth - px * half, c.1 - uy * depth - py * half),
    ];
    d.push(Prim::Fill { alpha: 255, rings: vec![body.clone()], color: PAPER });
    d.stroke(body, Pen::BUBBLE, INK, None, true);
    // The lens: a small dark circle at the front, toward the target.
    let lc = (c.0 + ux * (depth + 3.0), c.1 + uy * (depth + 3.0));
    let ring: Vec<(f32, f32)> = (0..16)
        .map(|i| (lc.0 + 3.5 * (f64::from(i) * PI / 8.0).cos() as f32, lc.1 + 3.5 * (f64::from(i) * PI / 8.0).sin() as f32))
        .collect();
    d.push(Prim::Fill { alpha: 255, rings: vec![ring], color: INK });
    // Its name behind the eye, against the way it looks.
    let name_at = (a.0 - ux * (14.0 + font::width(&v.name, 10.0) / 2.0), a.1 - uy * (14.0 + font::width(&v.name, 10.0) / 2.0));
    d.text(&v.name, name_at, 10.0, INK);
    d.grow(from, a);
}

/// The eye of the nearest camera whose mark (body, lens or name) the cursor at pixel `at` is over, so that a click on
/// the mark lands on the camera's eye, never on a corner of its symbol. None off a camera's mark, and for a camera the
/// plan `level` hides (Cameras, or the camera itself), which it doesn't draw. The body, lens and name sizes are those
/// `render::camera_mark` draws with.
pub fn camera_at(m: &Model, level: Id, v: &View, at: (f32, f32)) -> Option<(Id, P2)> {
    let (x, y) = at;
    let plan = m.plan_level(level).unwrap_or(level);
    // What the plan hides, asked only once the cursor is over a mark: the snap asks this at every frame.
    let look = std::cell::OnceCell::new();
    let shown = |id: Id| look.get_or_init(|| Look::of(m, level)).shows(id);
    // The 3D views from the lookup, rather than every element: the snap asks this at every frame of a tool drawing.
    m.lookup()
        .rare("view3d")
        .filter_map(|id| Some((id, m.elements.get(id)?)))
        .filter_map(|(id, e)| {
            let Element::View3D(view) = e else { return None };
            let c = view.camera?;
            if m.camera_level(c.eye[2]) != Some(plan) {
                return None;
            }
            let eye = P2(c.eye[0], c.eye[1]);
            let target = P2(c.target[0], c.target[1]);
            let a = v.px(eye);
            let b = v.px(target);
            let (dx, dy) = (b.0 - a.0, b.1 - a.1);
            let len = (dx * dx + dy * dy).sqrt();
            let (ux, uy) = if len > 1e-6 { (dx / len, dy / len) } else { (1.0, 0.0) };
            let (px, py) = (-uy, ux);
            let (back, half, depth) = (-7.0, 9.0, 8.0);
            let c = (a.0 + ux * back, a.1 + uy * back);
            let body = [
                (c.0 - ux * depth + px * half, c.1 - uy * depth + py * half),
                (c.0 + ux * depth + px * half, c.1 + uy * depth + py * half),
                (c.0 + ux * depth - px * half, c.1 + uy * depth - py * half),
                (c.0 - ux * depth - px * half, c.1 - uy * depth - py * half),
            ];
            let lens = (c.0 + ux * (depth + 3.0), c.1 + uy * (depth + 3.0));
            let w = font::width(&view.name, 10.0);
            let name = (a.0 - ux * (14.0 + w / 2.0), a.1 - uy * (14.0 + w / 2.0));
            let on_body = inside_polygon((x, y), &body);
            let on_lens = (x - lens.0).powi(2) + (y - lens.1).powi(2) <= 5.5f32.powi(2);
            let on_name = (x - name.0).abs() <= w / 2.0 + 2.0 && (y - name.1).abs() <= 7.0;
            (on_body || on_lens || on_name).then_some(((x - a.0).powi(2) + (y - a.1).powi(2), id, eye))
        })
        .filter(|(_, id, _)| shown(*id))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map(|(_, id, eye)| (id, eye))
}

/// Whether `p` lies inside `polygon`, by the even-odd rule. A camera's mark is a turned box, so its corners are not
/// axis-aligned.
fn inside_polygon(p: (f32, f32), polygon: &[(f32, f32)]) -> bool {
    let mut inside = false;
    let mut j = polygon.len().saturating_sub(1);
    for i in 0..polygon.len() {
        let (xi, yi) = polygon[i];
        let (xj, yj) = polygon[j];
        if (yi > p.1) != (yj > p.1) && p.0 < (xj - xi) * (p.1 - yi) / (yj - yi) + xi {
            inside = !inside;
        }
        j = i;
    }
    inside
}

fn hex(c: Rgb) -> String {
    format!("#{:02x}{:02x}{:02x}", c.0, c.1, c.2)
}

/// A dash's lengths, a space between each: as SVG's `stroke-dasharray` and PDF's `d` take them.
pub(crate) fn spaced(dash: &[f32]) -> String {
    dash.iter().map(f32::to_string).collect::<Vec<_>>().join(" ")
}

/// SVG path data for a polyline or ring.
fn path_data(pts: &[(f32, f32)], closed: bool) -> String {
    let mut s = String::new();
    for (i, (x, y)) in pts.iter().enumerate() {
        let _ = write!(s, "{}{x:.1} {y:.1}", if i == 0 { "M" } else { " L" });
    }
    if closed {
        s.push_str(" Z");
    }
    s
}

pub fn svg(d: &Drawing) -> String {
    let (w, h) = (d.view.width, d.view.height);
    let mut s = format!(
        r#"<svg xmlns="http://www.w3.org/2000/svg" width="{w}" height="{h}" viewBox="0 0 {w} {h}"><rect width="{w}" height="{h}" fill="{}"/>"#,
        hex(PAPER)
    );
    for (i, p) in d.paint_prims() {
        let _ = match p {
            Prim::Text { .. } => continue,
            Prim::Fill { alpha, rings, color } => {
                let data: Vec<String> = rings.iter().map(|r| path_data(r, true)).collect();
                let opacity = if *alpha == 255 { String::new() } else { format!(r#" fill-opacity="{}""#, f32::from(*alpha) / 255.) };
                write!(s, r#"<path d="{}" fill="{}"{opacity}/>"#, data.join(" "), hex(*color))
            }
            Prim::Line { pts, width, color, dash, closed } => {
                let dash = dash.as_ref().map_or_else(String::new, |d| format!(r#" stroke-dasharray="{}""#, spaced(d)));
                // A hairline (pen 0) is one pixel of whatever shows the SVG, at any zoom.
                let width = if *width > 0.0 { format!(r#"{width}""#) } else { r#"1" vector-effect="non-scaling-stroke""#.to_string() };
                write!(
                    s,
                    r#"<path d="{}" fill="none" stroke="{}" stroke-width="{width} stroke-linecap="round" stroke-linejoin="{}"{dash}/>"#,
                    path_data(pts, *closed),
                    hex(*color),
                    if d.mitred(i) { "miter" } else { "round" }
                )
            }
            Prim::Image { at, width, height, rgba, angle, .. } => {
                match picture(*width, *height, rgba).and_then(|pm| pm.encode_png().ok()) {
                    Some(png) => {
                        let turn = if angle.is_finite() && *angle != 0.0 {
                            format!(
                                r#" transform="rotate({} {} {})""#,
                                angle.to_degrees(),
                                at.0 + *width as f32 / 2.0,
                                at.1 + *height as f32 / 2.0
                            )
                        } else {
                            String::new()
                        };
                        write!(
                            s,
                            r#"<image x="{}" y="{}" width="{width}" height="{height}"{turn} href="data:image/png;base64,{}"/>"#,
                            at.0,
                            at.1,
                            crate::commands::base64(&png)
                        )
                    }
                    None => Ok(()),
                }
            }
        };
    }
    s.push_str("</svg>\n");
    s
}

fn path(rings: &[&[(f32, f32)]], closed: bool) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    for ring in rings {
        for (i, &(x, y)) in ring.iter().enumerate() {
            if i == 0 { pb.move_to(x, y) } else { pb.line_to(x, y) }
        }
        if closed {
            pb.close();
        }
    }
    pb.finish()
}

/// `d`'s pixels, row by row as red, green, blue and alpha, drawn on paper or over `under` (a section's picture at its size):
/// what a front end shows as a texture.
pub fn rgba(d: &Drawing, under: Option<&view3d::Image>) -> Result<Vec<u8>, String> {
    let mut pm = match under.filter(|i| i.width == d.view.width && i.height == d.view.height) {
        Some(i) => picture(i.width, i.height, &i.rgba).ok_or("the image size is out of range")?,
        None => {
            let mut pm = Pixmap::new(d.view.width, d.view.height).ok_or("the image size is out of range")?;
            pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
            pm
        }
    };
    paint(&mut pm, d, Transform::identity(), None);
    Ok(pm.take())
}

/// An object's floor plan (F4), as Revit's object editor draws it: the project's plan of `level` (`draw`), and over it each
/// component's forms seen from above whatever their height (an object's plan sees all of it), and where a form crosses the
/// cut plane, its cut outline in the cut pen ([`crate::object::views::plan_cut_outlines`]). Project plans never cut a component.
/// Once its View Range is set, `seen` the heights it sees, lowest and highest: a form wholly below or above them is left out.
pub(crate) fn object_plan(m: &Model, level: Id, view: View, seen: Option<(f64, f64)>) -> Drawing {
    let mut d = draw(m, level, view);
    let cut = m.level(level).map_or(crate::model::CUT_HEIGHT, |l| l.view_range.cut);
    let look = Look::of(m, level);
    let mut extra = Drawing::new(view);
    (extra.k, extra.paper, extra.detail, extra.weights) = (d.k, d.paper, d.detail, d.weights);
    for (&id, e) in m.elements.iter() {
        let Element::Component(c) = e else { continue };
        if !look.shows(id) {
            continue;
        }
        let mut pieces = m.component_pieces(c);
        pieces.retain(|p| plan_draws(p, d.detail, cut) && seen.is_none_or(|(lo, hi)| p.top > lo && p.bottom < hi));
        extra.owner = Some(id);
        extra.part(Part::Projection);
        component(&mut extra, m, &pieces, false);
        extra.part(Part::Cut);
        for p in pieces.iter().filter(|p| p.bottom < cut && p.top > cut) {
            // Its outlines, never the pieces of a region with a hole (a ring's cut is two circles).
            for ring in crate::object::views::plan_cut_outlines(&p.tris, cut) {
                extra.line(&ring, Pen::CUT, INK, true);
            }
        }
    }
    extra.owner = None;
    extra.part(Part::Projection);
    extra.by_category(|o, sub| style_of(m, o, sub));
    crate::graphics::dress(&look, &mut extra);
    extra.weigh(|o| annotates(m, o));
    let subs = extra.take_subs();
    for ((((prim, owner), part), pen), sub) in extra.prims.into_iter().zip(extra.owners).zip(extra.parts).zip(extra.pens).zip(subs) {
        d.subs.resize(d.prims.len(), None);
        d.subs.push(sub);
        d.prims.push(prim);
        d.owners.push(owner);
        d.parts.push(part);
        d.pens.push(pen);
    }
    d
}

/// A picture of `width` x `height` premultiplied RGBA pixels as a PNG: what a front end's screenshot is written as.
pub fn rgba_png(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    if rgba.len() as u64 != u64::from(width) * u64::from(height) * 4 {
        return Err(format!("{} bytes aren't a picture of {width} x {height}", rgba.len()));
    }
    picture(width, height, rgba).ok_or("the image size is out of range")?.encode_png().map_err(|e| e.to_string())
}

pub fn png(d: &Drawing) -> Result<Vec<u8>, String> {
    fitted_png(d, d.view.width, d.view.height)
}

/// Fit a complete drawing into a preview without changing the source
/// scale used to place text, dashes, pens and markers on paper.
pub fn fitted_png(d: &Drawing, width: u32, height: u32) -> Result<Vec<u8>, String> {
    let (a, b) = (d.view.width as f32, d.view.height as f32);
    let (w, h) = (width as f32, height as f32);
    let k = (w / a).min(h / b);
    let mut pm = Pixmap::new(width, height).ok_or("the image size is out of range")?;
    pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
    paint(&mut pm, d, Transform::from_row(k, 0., 0., k, (w - a * k) * 0.5, (h - b * k) * 0.5), None);
    pm.encode_png().map_err(|e| e.to_string())
}

/// The most pixels [`raster`] makes: a page at 1200 dpi on A0 is about 700 million, too many for memory; this is A1 at 600.
pub const MAX_RASTER_PIXELS: u64 = 300_000_000;

/// `d` painted on white paper `width` × `height` px, each of its pixels `k` of the paper's and the drawing's origin at `(x, y)`
/// of it, painted only inside `clip` (left, top, width, height, px) when there is one: its pixels as RGBA, row by row, every
/// one opaque. What a page printed from a drawing at a scale is made of.
pub fn raster(d: &Drawing, width: u32, height: u32, k: f32, (x, y): (f32, f32), clip: Option<[f32; 4]>) -> Result<Vec<u8>, String> {
    if u64::from(width) * u64::from(height) > MAX_RASTER_PIXELS {
        return Err(format!("a picture {width} × {height} px is too large to make; lower its resolution"));
    }
    if !(k.is_finite() && k > 0.0 && x.is_finite() && y.is_finite()) {
        return Err("the drawing's place on the picture is not a number".to_string());
    }
    let mut pm = Pixmap::new(width, height).ok_or("the image size is out of range")?;
    pm.fill(Color::from_rgba8(PAPER.0, PAPER.1, PAPER.2, 255));
    let mask = match clip {
        Some([l, t, w, h]) => {
            let mut mask = tiny_skia::Mask::new(width, height).ok_or("the image size is out of range")?;
            let rect = tiny_skia::Rect::from_xywh(l, t, w, h).ok_or("the printable area is empty")?;
            mask.fill_path(&PathBuilder::from_rect(rect), FillRule::Winding, false, Transform::identity());
            Some(mask)
        }
        None => None,
    };
    paint(&mut pm, d, Transform::from_row(k, 0.0, 0.0, k, x, y), mask.as_ref());
    Ok(pm.take())
}

/// A picture's pixels as a pixmap.
fn picture(width: u32, height: u32, rgba: &[u8]) -> Option<Pixmap> {
    Pixmap::from_vec(rgba.to_vec(), IntSize::from_wh(width, height)?)
}

/// The display list drawn over what `pm` holds.
fn paint(pm: &mut Pixmap, d: &Drawing, t: Transform, clip: Option<&tiny_skia::Mask>) {
    for (i, p) in d.paint_prims() {
        let mut paint = Paint { anti_alias: true, ..Paint::default() };
        match p {
            Prim::Text { .. } => continue,
            Prim::Fill { alpha, rings, color } => {
                paint.set_color_rgba8(color.0, color.1, color.2, *alpha);
                let rings: Vec<&[(f32, f32)]> = rings.iter().map(Vec::as_slice).collect();
                if let Some(path) = path(&rings, true) {
                    pm.fill_path(&path, &paint, FillRule::Winding, t, clip);
                }
            }
            Prim::Line { pts, width, color, dash, closed } => {
                paint.set_color_rgba8(color.0, color.1, color.2, 255);
                let stroke = Stroke {
                    width: *width,
                    line_cap: LineCap::Round,
                    line_join: if d.mitred(i) { LineJoin::Miter } else { LineJoin::Round },
                    dash: dash.clone().and_then(|d| StrokeDash::new(d, 0.0)),
                    ..Stroke::default()
                };
                if let Some(path) = path(&[pts], *closed) {
                    pm.stroke_path(&path, &paint, &stroke, t, clip);
                }
            }
            Prim::Image { at, width, height, rgba, angle, .. } => {
                if let Some(img) = picture(*width, *height, rgba) {
                    let turned = angle.is_finite() && *angle != 0.0;
                    // At its own size it lands on whole pixels, as it always has; scaled or turned, it is smoothed.
                    let (x, y, quality) = if t.is_identity() && !turned {
                        (at.0.round() as i32, at.1.round() as i32, tiny_skia::FilterQuality::Nearest)
                    } else {
                        (0, 0, tiny_skia::FilterQuality::Bilinear)
                    };
                    let mut t = if t.is_identity() && !turned { t } else { t.pre_translate(at.0, at.1) };
                    if turned {
                        t = t.pre_rotate_at(angle.to_degrees(), *width as f32 / 2.0, *height as f32 / 2.0);
                    }
                    pm.draw_pixmap(x, y, img.as_ref(), &PixmapPaint { quality, ..PixmapPaint::default() }, t, clip);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn title_block_lines_take_individual_weights_from_the_layout_set() {
        let mut m = Model::new("Studio");
        let line = crate::ids::Guid::new();
        let frame = serde_json::from_value(serde_json::json!({
            "category":"title_block","types":{"Plan":{}},
            "symbols":[{"guid":line,"line":[[0,0],[40,0]]},{"line":[[0,8],[40,8]]}]
        }))
        .unwrap();
        m.pen_sets.numbers.insert(line, 3);
        let mut d = Drawing::new(View { angle: 0., scale: 1., cx: 20., cy: 4., width: 100, height: 90 });
        annotation_marks(&mut d, &m, "Frame", &frame, &BTreeMap::new(), P2(0., 0.), 0., false, 1.);
        d.weigh(|_| true);
        assert_eq!(d.prims.len(), 2);
        let Prim::Line { width: plain, .. } = d.prims[1] else { panic!("expected an unnumbered line") };
        for (index, width) in [(1, 0.35), (2, 0.7)] {
            let mut set = crate::pen_sets::Set::new(format!("Paper {index}"));
            set.pens[2].mm = width;
            set.pens[2].rgb = [26, 42, 87];
            m.pen_sets.sets.insert(index, set.into());
            m.pen_sets.layout = index;
            d.apply_set(&m, m.pen_sets.layout, true);
            assert!(
                matches!(d.prims[0], Prim::Line { color: Rgb(26,42,87), width: w, .. } if (w - width as f32 * d.paper_density()).abs() < 1e-5)
            );
            assert!(matches!(d.prims[1], Prim::Line { width: w, .. } if (w - plain).abs() < 1e-5));
        }
    }

    #[test]
    fn wall_cut_pen_and_hatch_layers_follow_the_view_palette_separately() {
        use crate::fills::{FillPattern, HatchLine, Target};
        use crate::graphic_overrides::{Combination, Ink, Rule, Scope};
        use crate::pen_sets::Set;
        let mut m = Model::new("Studio");
        let level = m.levels()[0].0;
        let key = m.guid(level);
        let wall = serde_json::from_value(serde_json::json!({
            "type":m.types.wall.keys().next().unwrap(),"level":key,
            "start":[0,0],"end":[1200,0],"height":2400
        }))
        .unwrap();
        let id = m.insert(Element::Wall(wall));
        let owner = m.guid(id);
        let view = View { angle: 0., scale: 1., cx: 40., cy: 30., width: 100, height: 90 };
        let ring = vec![P2(0., 0.), P2(80., 0.), P2(80., 60.), P2(0., 60.)];
        m.fill_patterns.insert("! Clear".into(), FillPattern { coverage: Some(0.), ..Default::default() });
        m.fill_patterns
            .insert("Parallel".into(), FillPattern { target: Target::Model, lines: vec![HatchLine::simple(0., 8.)], ..Default::default() });
        let mut material = m.materials.values().next().unwrap().clone();
        material.building = Some(crate::model::BuildingMaterial { foreground: 8, background: 7, ..Default::default() });
        material.cut_pattern = Some("Parallel".into());
        m.materials.insert("Stone".into(), material);
        let layer = Layer { material: "Stone".into(), thickness: 60., ..Default::default() };
        let draw = |m: &Model| {
            let mut d = Drawing::new(view);
            d.own(Some(id));
            cut_layer(&mut d, m, &layer, &ring, P2(1., 0.), 60.);
            d.parts
        };
        let original = draw(&m);
        assert!(original.contains(&Part::Hatch { cut: true, background: false, pen: 8 }));
        m.project_layers.symbols.entry(owner).or_default().fill_pen = Some(11);
        let changed = draw(&m);
        assert!(changed.contains(&Part::Hatch { cut: true, background: false, pen: 11 }));
        assert!(changed.contains(&Part::Hatch { cut: true, background: true, pen: 7 }));
        let only_cut = Scope { cut: true, cover: false, drafting: false };
        let rule = Rule {
            name: "New work".into(),
            pen: Some(Ink::Pen(1)),
            color_only: true,
            pattern: Some("Parallel".into()),
            pattern_scope: only_cut.clone(),
            foreground: Some(Ink::Pen(2)),
            foreground_scope: only_cut.clone(),
            background: Some(Ink::Pen(3)),
            background_scope: only_cut,
            ..Default::default()
        };
        let book = &mut m.project_layers.overrides;
        book.catalogue.rules.insert(1, rule);
        book.catalogue.combinations.insert(1, Combination { name: "Review".into(), rules: vec![1], ..Default::default() });
        book.assigned.insert(key, 1);
        let mut d = Drawing::new(view);
        d.own(Some(id));
        for n in [1, 2] {
            let mut set = Set::new(format!("Set {n}"));
            set.pens[1].rgb = [n, 25, 30];
            set.pens[2].rgb = [40, n, 90];
            let mm = 0.18 * f64::from(n);
            set.pens[10].mm = mm;
            m.pen_sets.sets.insert(u32::from(n), set.into());
            m.pen_sets.assigned.insert(key, u32::from(n));
            if n == 1 {
                d.pattern_styles = crate::graphics::Look::of(&m, level).pattern_styles().into();
                assert!(override_patterns(&mut d, &m, std::slice::from_ref(&ring), true, (P2(0., 0.), 0.)));
            }
            d.apply_set(&m, m.pen_set(key), false);
            d.apply_graphics(&m, key);
            assert!(d.prims.iter().any(|p| matches!(p,Prim::Fill{color:Rgb(40,v,90),alpha:255,..} if *v==n)));
            assert!(
                d.prims.iter().any(
                    |p| matches!(p,Prim::Line{color:Rgb(v,25,30),width,..} if *v==n && (*width-mm as f32*d.paper_density()).abs()<1e-5)
                )
            );
        }
    }

    #[test]
    fn wall_cut_pen_outlines_the_opaque_layers_at_its_full_weight() {
        let mut m = Model::new("Studio");
        let level = m.levels()[0].0;
        let mut material = m.materials.values().next().unwrap().clone();
        material.building = Some(crate::model::BuildingMaterial { foreground: 8, background: 11, ..Default::default() });
        m.fill_patterns.insert(
            "Stripes".into(),
            crate::fills::FillPattern { lines: vec![crate::fills::HatchLine::simple(0., 2.)], ..Default::default() },
        );
        material.cut_pattern = Some("Stripes".into());
        m.materials.insert("Stone".into(), material);
        m.types.wall.insert(
            "Single".into(),
            crate::model::WallType {
                thickness: 240.,
                layers: vec![Layer { material: "Stone".into(), thickness: 240., ..Default::default() }],
                wall_section: None,
                curtain: None,
                framing: None,
            },
        );
        let wall = serde_json::from_value(serde_json::json!({
            "type":"Single","level":m.guid(level),"start":[0,0],"end":[2500,0],"height":2900
        }))
        .unwrap();
        let id = m.insert(Element::Wall(wall));
        let d = plan(&m, level, 640, 240);
        let edge = d
            .parts
            .iter()
            .enumerate()
            .position(|(i, part)| d.owners[i] == Some(id) && *part == Part::Cut && matches!(d.prims[i], Prim::Line { .. }))
            .unwrap();
        let background = d
            .parts
            .iter()
            .enumerate()
            .rposition(|(i, part)| d.owners[i] == Some(id) && matches!(part, Part::Hatch { background: true, pen: 11, .. }))
            .unwrap();
        assert!(background < edge);
    }

    #[test]
    fn floor_plan_cover_keeps_the_upper_footprint_above_a_lower_one_at_the_cut() {
        let mut m = Model::new("Studio");
        let level = m.levels()[0].0;
        let cut = m.level(level).unwrap().view_range.cut;
        let mut slab: Floor = serde_json::from_value(serde_json::json!({
            "type":m.types.floor.keys().next().unwrap(), "level":m.guid(level), "home_plan_only":true,
            "boundary":[[0,0],[1500,0],[1500,800],[0,800]]
        }))
        .unwrap();
        let depth = m.floor_depth(&slab);
        slab.offset = cut + 1.5 * depth;
        let upper = m.insert(Element::Floor(slab.clone()));
        slab.offset -= depth;
        slab.boundary[1].0 -= 300.;
        let lower = m.insert(Element::Floor(slab));
        for id in [upper, lower] {
            let key = m.guid(id);
            m.pen_sets.numbers.insert(key, 17);
            m.project_layers.display_order.insert(key, 6);
        }
        let owners = |m: &Model| {
            let d = plan(m, level, 320, 240);
            let mut ids: Vec<_> = d.owners.into_iter().flatten().filter(|id| *id == upper || *id == lower).collect();
            ids.dedup();
            ids
        };
        assert_eq!(owners(&m), [lower, upper]);
        let Element::Level(story) = m.elements.get_mut(level).unwrap() else { panic!("expected the plan's storey") };
        story.view_range.cut += depth * 2.;
        assert_eq!(owners(&m), [lower, upper]);
        let key = m.guid(lower);
        m.project_layers.display_order.insert(key, 8);
        assert_eq!(owners(&m), [upper, lower]);
    }

    #[test]
    fn floor_plan_cover_is_independent_of_the_section_pen() {
        let mut m = Model::new("Studio");
        let level = m.levels()[0].0;
        let floor: Floor = serde_json::from_value(serde_json::json!({
            "type":m.types.floor.keys().next().unwrap(), "level":m.guid(level),
            "boundary":[[0,0],[3200,0],[3200,2400],[0,2400]]
        }))
        .unwrap();
        let id = m.insert(Element::Floor(floor));
        let key = m.guid(id);
        m.pen_sets.numbers.insert(key, 17);
        let covers = |m: &Model| {
            let d = plan(m, level, 320, 240);
            d.owners
                .iter()
                .zip(&d.parts)
                .filter_map(|(&owner, part)| match part {
                    Part::IndexedPen(n) if owner == Some(id) => Some(*n),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(covers(&m), [17]);
        m.project_layers.symbols.entry(key).or_default().fill_pen = None;
        assert!(covers(&m).is_empty());
        m.project_layers.symbols.entry(key).or_default().fill_pen = Some(6);
        assert_eq!(covers(&m), [6]);
        assert_eq!(m.element_pen(id), Some(17));
    }

    #[test]
    fn plan_text_mixed_pens_preserve_positions_across_ink_changes() {
        let model = Model::new("Plan");
        let object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "types":{"T":{}},
            "symbols":[{"text":{"at":[40,60],"height":2.5,"text_type":"Title","angle":30,"value":"xЖy",
                "runs":[{"from":1,"to":2,"binding":0}],
                "overrides":{"run_styles":[{"size":4,"pen":17,"underline":1}]}}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        let mark = object.symbol_mark(0, &Default::default(), None).unwrap().unwrap();
        let (_, full, ..) = component_label(&model, &mark).unwrap();
        let view = View { angle: 45.0, scale: 0.5, cx: 40.0, cy: 60.0, width: 400, height: 200 };
        let mut d = Drawing::new(view);
        let ink = crate::object::Ink { pen: Some(5), ..Default::default() };
        marks(&mut d, &model, &[(mark, ink)]);
        assert_eq!(d.parts, [Part::IndexedPen(5), Part::IndexedPen(17), Part::IndexedPen(5)]);
        for (i, prim) in d.prims.iter().enumerate() {
            let Prim::Text { layout, fallback, .. } = prim else { panic!() };
            assert!(!fallback.is_empty());
            assert_eq!(layout.lines[0].chars, full.lines[0].chars[i..=i]);
            assert_eq!(layout.lines[0].baseline, full.lines[0].baseline);
        }
    }

    #[test]
    fn plan_order_an_instance_changes_the_top_symbol_on_screen_in_print_and_for_a_click() {
        let m = Model::new("Order");
        let object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "category":"furniture","types":{"T":{}},
            "parameters":[{"name":"Front","kind":"yesno","instance":true,"value":false}],
            "symbols":[
                {"dot":{"centre":[0,0],"radius":10},"order":"if(Front,50,10)","color":[255,0,0]},
                {"dot":{"centre":[0,0],"radius":10},"order":30,"color":[0,0,255]}
            ]
        }))
        .unwrap();
        let detail = crate::graphics::Detail::Fine;
        let view = View { angle: 0., scale: 2., cx: 0., cy: 0., width: 64, height: 64 };
        for front in [false, true] {
            let values = object.values("T", &std::collections::BTreeMap::from([("Front".to_string(), serde_json::json!(front))])).unwrap();
            let symbols: Vec<_> = object.marks_in(&values, detail).unwrap().into_iter().map(|(mark, _, ink)| (mark, ink)).collect();
            let mut d = Drawing::new(view);
            marks(&mut d, &m, &symbols);
            let pixels = rgba(&d, None).unwrap();
            let centre = (32 * 64 + 32) * 4;
            let expected = if front { [255, 0, 0, 255] } else { [0, 0, 255, 255] };
            assert_eq!(&pixels[centre..centre + 4], &expected);
            assert_eq!(component_symbol_at(&d, &m, &object, &values, detail, P2(0., 0.)), Some(usize::from(!front)));
            let (pdf, _) = crate::pdf::contents(&d, P2(64., 64.));
            let words: Vec<_> = pdf.split_whitespace().collect();
            let fill = |r: f32, b: f32| {
                words.windows(4).position(|w| w[3] == "rg" && w[0].parse() == Ok(r) && w[1].parse() == Ok(0_f32) && w[2].parse() == Ok(b))
            };
            assert_eq!(fill(1., 0.).expect("red fill") > fill(0., 1.).expect("blue fill"), front);
        }
    }

    #[test]
    fn plan_order_opening_keeps_subcategories_and_breaks_ties_inside_each_level() {
        let m = Model::new("Order");
        let object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "category":"door","types":{"T":{}},
            "text_types":{"Title":{"font":"Arial","size":2.5}},
            "symbols":[
                {"order":10,"text":{"at":[0,0],"height":2.5,"text_type":"Title","value":"First"}},
                {"order":30,"text":{"at":[0,0],"height":2.5,"text_type":"Title","value":"Last"}},
                {"order":30,"line":[[0,0],[10,10]],"color":[255,0,0],"subcategory":"Opening"},
                {"order":30,"line":[[0,0],[10,0]],"color":[0,0,255]},
                {"order":30,"fill":{"rings":[[[-20,-20],[20,-20],[20,20],[-20,20]]]}}
            ]
        }))
        .unwrap();
        let symbols = object.marks_tagged(&Default::default()).unwrap();
        let mut d = Drawing::new(View { angle: 0., scale: 1., cx: 0., cy: 0., width: 128, height: 128 });
        opening_marks(&mut d, &m, &symbols);
        assert!(matches!(
            d.prims.as_slice(),
            [
                Prim::Text { .. },
                Prim::Fill { .. },
                Prim::Line { color: Rgb(255, 0, 0), .. },
                Prim::Line { color: Rgb(0, 0, 255), .. },
                Prim::Text { .. }
            ]
        ));
        assert_eq!(d.subs, [None, None, Some("dooropening"), None, None]);
    }

    #[test]
    fn plan_order_a_higher_mask_covers_a_caption_but_its_hole_leaves_the_caption_selectable() {
        let m = Model::new("Order");
        let object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "types":{"T":{}},
            "text_types":{"Title":{"font":"Arial","size":3}},
            "symbols":[
                {"order":50,"mask":true,"fill":{"rings":[
                    [[-80,-80],[80,-80],[80,80],[-80,80]],[[-5,-5],[-5,5],[5,5],[5,-5]]
                ]}},
                {"order":30,"text":{"at":[0,0],"height":3,"text_type":"Title","align":"center","valign":"middle","value":"Front"}},
                {"order":10,"text":{"at":[0,0],"height":3,"text_type":"Title","align":"center","valign":"middle","value":"Back"}}
            ]
        }))
        .unwrap();
        let d = Drawing::new(View { angle: 0., scale: 1., cx: 0., cy: 0., width: 256, height: 256 });
        let hit = |x| component_symbol_at(&d, &m, &object, &Default::default(), crate::graphics::Detail::Fine, P2(x, 0.));
        assert_eq!(hit(0.), Some(1));
        assert_eq!(hit(12.), Some(0));
    }

    #[test]
    fn plan_order_unspecified_symbols_keep_their_mask_boundaries() {
        use crate::object::Mark;
        let marks = [
            (Mark::Line(vec![P2(0., 0.), P2(1., 0.)]), None),
            (Mark::Mask(vec![]), Some(20)),
            (Mark::Mask(vec![]), None),
            (Mark::Line(vec![P2(0., 1.), P2(1., 1.)]), None),
        ];
        let order = layered(&marks, |(mark, level)| (mark, *level));
        assert_eq!(order, [&marks[1], &marks[0], &marks[2], &marks[3]]);
    }

    #[test]
    fn plan_text_editor_wrap_keeps_spaces_and_caret_indices() {
        let m = Model::new("Plan");
        let object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "types":{"T":{}},
            "symbols":[{"text":{"at":[0,0],"height":2.5,"text_type":"Title","wrap":80,
                "value":"А  Б\u{a0}В\nГ\tД"}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        let mark = object.symbol_mark(0, &Default::default(), None).unwrap().unwrap();
        let (_, layout, ..) = component_label(&m, &mark).unwrap();
        assert_eq!(layout.width, 80.);
        assert_eq!(layout.lines[0].chars.iter().map(|g| g.ch).collect::<String>(), "А  Б\u{a0}В");
        assert_eq!(layout.lines[1].start, 7);
        assert_eq!(layout.lines[1].chars[1].ch, '\t');
    }

    #[test]
    fn plan_text_editor_picks_the_rotated_printed_box_at_both_scales() {
        let m = Model::new("Plan");
        let mut object: crate::object::ObjectDefinition = serde_json::from_value(serde_json::json!({
            "types":{"T":{}},
            "symbols":[{"text":{"at":[40,60],"height":2.5,"text_type":"Title","size_mode":"paper",
                "align":"center","valign":"middle","angle":30,"value":"Вход","runs":[{"from":1,"to":4,"italic":true}]}}],
            "text_types":{"Title":{"font":"Arial","size":2.5}}
        }))
        .unwrap();
        let detail = crate::graphics::Detail::Fine;
        let view = View { angle: 45.0, scale: 0.5, cx: 40.0, cy: 60.0, width: 400, height: 200 };
        for size in [crate::object::LabelSize::Paper, crate::object::LabelSize::Model] {
            object.symbols[0].text.as_mut().unwrap().size = size;
            let values = object.values("T", &Default::default()).unwrap();
            let mark = object.symbol_mark(0, &values, Some(detail)).unwrap().unwrap();
            for scale in [50., 100.] {
                let mut d = Drawing::new(view);
                d.paper = paper_of(scale, view.scale);
                marks(&mut d, &m, &[(mark.clone(), crate::object::Ink::default())]);
                let Prim::Text { frame, layout, .. } = &d.prims[0] else { panic!("no lettering") };
                let factor = if size == crate::object::LabelSize::Paper { scale } else { 1. };
                assert!((f64::from(frame.k) - view.scale * factor).abs() < 1e-4);
                assert!((frame.angle.to_degrees() + 75.).abs() < 1e-4);
                let paths = symbol_label_paths(&d, &m, &mark);
                for (corner, p) in
                    [(0., 0.), (layout.width, 0.), (layout.width, layout.height), (0., layout.height)].into_iter().zip(&paths[0])
                {
                    let (x, y) = frame.px(corner);
                    let (a, b) = view.px(*p);
                    assert!((x - a).abs().max((y - b).abs()) < 1e-3);
                }
                assert_eq!(component_symbol_at(&d, &m, &object, &values, detail, P2(40., 60.)), Some(0));
                assert_eq!(component_symbol_at(&d, &m, &object, &values, detail, P2(-10000., 60.)), None);
            }
        }
    }

    #[test]
    fn lettering_turns_its_corners_round_while_a_pens_lines_turn_them_square() {
        let view = View { angle: 0.0, scale: 1.0, cx: 0.0, cy: 0.0, width: 400, height: 200 };
        let mut d = Drawing::new(view);
        d.text("VW", (200.0, 100.0), 80.0, INK);
        d.line(&[P2(-150.0, 0.0), P2(-100.0, 50.0), P2(-50.0, 0.0)], Pen::MEDIUM, INK, false);
        let svg = svg(&d);
        let joins: Vec<&str> = svg.split("stroke-linejoin=\"").skip(1).filter_map(|s| s.split('"').next()).collect();
        assert_eq!(joins.last(), Some(&"miter"), "the pen's line");
        assert!(joins.len() > 2 && joins[..joins.len() - 1].iter().all(|j| *j == "round"), "{joins:?}");
        let (pdf, _) = crate::pdf::contents(&d, P2(100.0, 50.0));
        // Round is ` 1 j`; mitred is the PDF's own join, so it is said by saying none.
        let strokes: Vec<&str> = pdf.lines().filter(|l| l.contains(" RG ")).collect();
        assert!(strokes.len() > 2 && strokes[..strokes.len() - 1].iter().all(|l| l.contains(" 1 j ")), "{pdf}");
        assert!(strokes.last().is_some_and(|l| !l.contains(" j ")), "{pdf}");
    }

    /// A grid's chain (F4): lengths scale with the paper, and its dot never falls below 2 px.
    #[test]
    fn a_grid_dash_scales_with_the_paper_and_keeps_its_dot_visible() {
        let chain = crate::lines::LinePattern::paper(vec![
            crate::lines::Segment::Dash(12.7),
            crate::lines::Segment::Space(3.2),
            crate::lines::Segment::Dot,
            crate::lines::Segment::Space(3.2),
        ]);
        let big = grid_dash(&chain, 5.0).expect("dashed");
        assert!((big[0] - 63.5).abs() < 1e-3 && (big[1] - 16.0).abs() < 1e-3, "{big:?}");
        assert!(big[2] >= 2.0, "the dot survives: {big:?}");
        let small = grid_dash(&chain, 2.5).expect("dashed");
        assert!((small[0] - 31.75).abs() < 1e-3 && small[2] >= 2.0, "{small:?}");
        // A pattern too fine to see draws solid, as any line's does.
        assert_eq!(
            grid_dash(&crate::lines::LinePattern::paper(vec![crate::lines::Segment::Dash(0.1), crate::lines::Segment::Space(0.05)]), 1.0),
            None
        );
    }
}
