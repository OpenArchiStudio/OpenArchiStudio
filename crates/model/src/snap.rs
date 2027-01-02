//! Snapping: where a point picked near the cursor lands. It snaps to what the plan has there (the
//! ends, middles and centres of what's drawn, where two lines cross, the foot of the perpendicular
//! from the last point picked), to a guide through the last point picked at an angle (from east,
//! and from the line before it), to a wall's centre line, or to the nearest 10 mm. The ruler's
//! numbers and graduations are here too, so every front end reads them alike.

use crate::curves::Curve;
use crate::geom;
use crate::geom::P2;
use crate::geom::micron;
use crate::graphics::Look;
use crate::model::Ceiling;
use crate::model::Element;
use crate::model::Face;
use crate::model::Floor;
use crate::model::Id;
use crate::model::Model;
use crate::model::TOL;
use crate::walls;
use crate::walls::Axis;
use openarchistudio_i18n::ui_msg;
pub use openarchistudio_parametric::snap::*;
use std::collections::BTreeSet;

mod cursor;
pub use cursor::Cursor;
use cursor::Nearby;

/// How far off a guide, degrees, a direction may be and still snap to it (less where guides lie
/// closer together than that).
const TOLERANCE: f64 = 4.0;

/// Points with nothing to snap to round to this, mm.
const STEP: f64 = 10.0;

/// The most lines near the cursor that are tried against each other.
const MAX_NEAR: usize = 64;

/// The most walls' outlines, floors' and ceilings' edges a sketch is snapped to: the nearest. A wall's outline joins it to
/// the walls it meets, which costs the walls there are.
pub const MAX_OUTLINES: usize = 24;

/// The most components whose plan outlines are built for one pick: the nearest. An object's outline may be as detailed as
/// the object, so a plan full of them must not build every one on every move of the pointer.
const MAX_COMPONENTS: usize = 64;

/// How far past its centre line a wall's face may lie and still be taken for the cursor's, mm: a
/// thicker wall isn't snapped to from farther than the reach plus this.
const MAX_HALF_THICKNESS: f64 = 2500.0;

/// How far over or under a plan's cut plane a scan's point may lie and still be snapped to, mm: where the plan cuts what
/// was scanned.
pub const CUT_BAND: f64 = 100.0;

/// What a point snapped to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Endpoint,
    Midpoint,
    Intersection,
    /// A centre: an arc's, a column's or a component's, and the middle of a door or a window.
    Centre,
    Perpendicular,
    /// A circle's or an ellipse's (or an arc's) point due east, north, west or south of its centre, along its axes.
    Quadrant,
    /// Where a line from the last point picked touches a circle or an arc.
    Tangent,
    /// The nearest point of a wall's centre line, or of a line.
    Nearest,
    /// A point of a scan where the plan's cut plane cuts it.
    Point,
    /// Where an annotation is placed: a note, a dimension, a tag, a spot elevation, a section or elevation mark, a detail
    /// group or a repeating detail.
    Anchor,
    /// A point on an angle guide.
    Angle,
    /// Nothing to snap to: the nearest 10 mm.
    Free,
}

impl Kind {
    /// What it's called, in English.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Endpoint => ui_msg!("Endpoint"),
            Kind::Midpoint => ui_msg!("Midpoint"),
            Kind::Intersection => ui_msg!("Intersection"),
            Kind::Centre => "Centre",
            Kind::Perpendicular => ui_msg!("Perpendicular"),
            Kind::Quadrant => ui_msg!("Quadrant"),
            Kind::Tangent => ui_msg!("Tangent"),
            Kind::Nearest => ui_msg!("Nearest"),
            Kind::Point => "Point Cloud",
            Kind::Anchor => ui_msg!("Annotation Anchor"),
            Kind::Angle => ui_msg!("Angle"),
            Kind::Free => "",
        }
    }
}

/// The snaps in force.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Snaps {
    pub endpoint: bool,
    pub midpoint: bool,
    pub intersection: bool,
    pub centre: bool,
    pub perpendicular: bool,
    pub quadrant: bool,
    pub tangent: bool,
    pub nearest: bool,
    /// The points of a scan where the plan's cut plane cuts it.
    pub cloud: bool,
    /// Where annotations are placed: notes, dimensions, tags, spot elevations, section and elevation marks, detail groups
    /// and repeating details.
    pub annotation: bool,
    /// Degrees between the angles a direction snaps to, from east and from the line before it,
    /// from 1 to 180; anything else for none.
    pub angle: f64,
    /// Whether temporary alignment guides (smart snapping) are active.
    pub alignment_guides: bool,
    /// Alignment snap tolerance in screen pixels (default 8.0 px).
    pub alignment_tolerance: f32,
    /// A stair snaps only at its location line's corners (its start, each corner of its path, its end), not at its risers,
    /// sides and landings' edges: what the Stair tool asks while a stair is drafted, so it stays quick in a big project.
    pub stair_corners: bool,
    /// Whether structural grids near the cursor lend guides: on, and the grid is a reference only within reach.
    pub guides_from_grids: bool,
    /// Whether resting the pointer on a point or an edge marks it as a temporary snap reference.
    pub mark_on_hover: bool,
    /// Whether the guides are found across the whole model rather than in the drawing's own context: off, the
    /// context is the chain, the wall it started on, the grids near the cursor and the marked references.
    pub guides_from_whole_model: bool,
    /// The wall face `Tab` chose under the pointer: while the pointer stays on that wall, a pick snaps to that face, whatever
    /// line is nearest. None takes the nearest of the wall's three lines.
    pub preferred_face: Option<(Id, Face)>,
}

impl Snaps {
    /// No snap at all, and no angle steps.
    pub fn none() -> Snaps {
        Snaps {
            endpoint: false,
            midpoint: false,
            intersection: false,
            centre: false,
            perpendicular: false,
            quadrant: false,
            tangent: false,
            nearest: false,
            cloud: false,
            annotation: false,
            angle: 0.0,
            alignment_guides: false,
            alignment_tolerance: 8.0,
            stair_corners: false,
            guides_from_grids: false,
            mark_on_hover: false,
            guides_from_whole_model: false,
            preferred_face: None,
        }
    }

    /// Just `kind` snapped to (a kind with no switch of its own is none), and no angle steps: what
    /// Revit's snap shortcuts give the next point.
    pub fn only(kind: Kind) -> Snaps {
        let none = Snaps::none();
        match kind {
            Kind::Endpoint => Snaps { endpoint: true, ..none },
            Kind::Midpoint => Snaps { midpoint: true, ..none },
            Kind::Intersection => Snaps { intersection: true, ..none },
            Kind::Centre => Snaps { centre: true, ..none },
            Kind::Perpendicular => Snaps { perpendicular: true, ..none },
            Kind::Quadrant => Snaps { quadrant: true, ..none },
            Kind::Tangent => Snaps { tangent: true, ..none },
            Kind::Nearest => Snaps { nearest: true, ..none },
            Kind::Point => Snaps { cloud: true, ..none },
            Kind::Anchor => Snaps { annotation: true, ..none },
            Kind::Angle | Kind::Free => none,
        }
    }
}

impl Default for Snaps {
    fn default() -> Snaps {
        Snaps {
            endpoint: true,
            midpoint: true,
            intersection: true,
            centre: true,
            perpendicular: true,
            quadrant: true,
            tangent: true,
            nearest: true,
            cloud: true,
            annotation: true,
            angle: 15.0,
            alignment_guides: true,
            alignment_tolerance: 8.0,
            stair_corners: false,
            guides_from_grids: true,
            mark_on_hover: true,
            guides_from_whole_model: false,
            preferred_face: None,
        }
    }
}

/// How far from the cursor a snap reaches, mm: to a point, and to a line.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reach {
    pub point: f64,
    pub line: f64,
}

/// A line through a point, at an angle, that a pick snapped to.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Guide {
    pub from: P2,
    /// Degrees from east, counter-clockwise, in [0, 360).
    pub angle: f64,
    /// With a line before the last point, the angle between that line and this one, degrees.
    pub corner: Option<f64>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Found {
    pub at: P2,
    pub kind: Kind,
    pub guide: Option<Guide>,
    /// The element it came from, by the id Select by ID finds it by: none for a sketch's own lines, the points picked so far,
    /// a scan, a guide's angle or nothing.
    pub source: Option<Id>,
    /// Which line of a wall it landed on — its exterior face, its centre line or its interior face — when the snap is to a
    /// wall's own line. None for every other snap, and for an arc, whose faces are arcs and not references.
    pub face: Option<Face>,
}

/// `a` degrees turned into [0, 360).
fn norm(a: f64) -> f64 {
    let a = a.rem_euclid(360.0);
    if a >= 360.0 { 0.0 } else { a }
}

/// The direction of `d`, degrees from east, counter-clockwise, in [0, 360).
fn bearing(d: P2) -> f64 {
    if d.0 == 0.0 && d.1 == 0.0 { 0.0 } else { norm(d.1.atan2(d.0).to_degrees()) }
}

fn round(p: P2) -> P2 {
    P2((p.0 / STEP).round() * STEP, (p.1 / STEP).round() * STEP)
}

/// What the plan of a level has to snap to.
/// Each point, line and curve holds the element it comes from, none for a sketch's own lines.
struct Scene<'a> {
    points: Vec<(P2, Kind, Option<Id>)>,
    /// Straight lines: walls' centre lines, and grids.
    lines: Vec<(P2, P2, Option<Id>)>,
    /// The walls, with the exterior face's distance from the location line, their thickness and their ids.
    walls: Vec<(Axis, f64, f64, Id)>,
    /// The detail lines near, of any shape.
    curves: Vec<(Curve, Option<Id>)>,
    /// Their chords near, each with its line's place in `curves`: crossed with other lines, never with their own.
    chords: Vec<(P2, P2, usize)>,
    /// Where a scan's points can be had: the model, the plan asked for and what its view shows.
    cloud: Option<(&'a Model, Id, &'a Look)>,
}

/// Where a view cuts what a snap finds in it: the view, whether it is a plan, the level it is of and the one above (a
/// roof's), and its cut plane. Found once for a snap, and once for all the elements of a [`Far`].
#[derive(Clone, Copy)]
struct Cut {
    view: Id,
    plan: bool,
    level: crate::ids::Guid,
    above: Option<crate::ids::Guid>,
    cut: f64,
}

impl Cut {
    fn of(m: &Model, view: Id) -> Cut {
        // A plan is cut where its view range says, which a plan view of its own may say otherwise than its level does.
        let plan = m.plan_level(view);
        let level = m.guid(plan.unwrap_or(view));
        Cut { view, plan: plan.is_some(), level, above: m.level_above(level), cut: m.shown_range(view).cut }
    }
}

impl<'a> Scene<'a> {
    fn segment(&mut self, a: P2, b: P2, of: Option<Id>) {
        self.points.extend([(a, Kind::Endpoint, of), (b, Kind::Endpoint, of), ((a + b) * 0.5, Kind::Midpoint, of)]);
        self.lines.push((a, b, of));
    }

    fn polyline(&mut self, points: &[P2], closed: bool, of: Option<Id>) {
        for w in points.windows(2) {
            self.segment(w[0], w[1], of);
        }
        if closed && let (Some(a), Some(b)) = (points.last(), points.first()) {
            self.segment(*a, *b, of);
        }
    }

    /// A closed ring as the plan draws it: its corners, edge midpoints and edges, and each edge as a curve too, so
    /// `Nearest` finds it in a plan as it finds a sketch's or a detail line's own line.
    fn ring(&mut self, points: &[P2], of: Option<Id>, keep: impl Fn(P2, P2) -> bool) {
        for (&a, &b) in points.iter().zip(points.iter().cycle().skip(1)) {
            if keep(a, b) {
                self.segment(a, b, of);
                self.curves.push((Curve::line(a, b), of));
            }
        }
    }

    /// One real curve supplies its own points and chords, retaining the curve identity for crossings and tangents.
    fn curve(&mut self, curve: &Curve, p: P2, window: f64, of: Option<Id>) {
        let pts = curve.points();
        let (lo, hi) = pts.iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), q| {
            (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
        });
        if p.0 < lo.0 - window || p.0 > hi.0 + window || p.1 < lo.1 - window || p.1 > hi.1 + window {
            return;
        }
        if !curve.is_closed() {
            self.points.extend([(curve.start(), Kind::Endpoint, of), (curve.end(), Kind::Endpoint, of)]);
        }
        self.points.extend(curve.vertices().into_iter().filter(|_| curve.is_poly()).map(|q| (q, Kind::Endpoint, of)));
        // A polyline's middles are its segments' own; another curve's is half way along it.
        if curve.is_poly() {
            self.points.extend(curve.segments().iter().map(|seg| (seg.at(seg.length() / 2.0, 0.0), Kind::Midpoint, of)));
        } else {
            self.points.push((curve.middle(), Kind::Midpoint, of));
        }
        self.points.extend(rounds(curve).into_iter().map(|(q, k)| (q, k, of)));
        let n = self.curves.len();
        self.chords.extend(pts.windows(2).filter(|w| geom::dist_to_segment(p, w[0], w[1]) <= window).map(|w| (w[0], w[1], n)));
        self.curves.push((curve.clone(), of));
    }

    /// What `level`'s plan has within `window` mm of `p`, but for what `look` hides: a cheap look at
    /// each element's extent first, so a plan of thousands of walls costs a few microseconds a wall.
    #[allow(clippy::too_many_arguments)]
    fn of(
        m: &'a Model,
        level: Id,
        p: P2,
        window: f64,
        look: &'a Look,
        skip: Option<Id>,
        avoid: &BTreeSet<Id>,
        stair_corners: bool,
        slabs: bool,
        cached: &mut Nearby,
    ) -> Scene<'a> {
        let at = Cut::of(m, level);
        let (near, walls) = candidates(m, &at, p, window, stair_corners);
        let mut s = Scene::of_among(
            m,
            &at,
            p,
            window,
            look,
            skip,
            avoid,
            stair_corners,
            cached,
            near.iter().filter_map(|id| Some((id, m.elements.get(*id)?))),
        );
        // Its twin, which tests hold it to: every element of the model, each asked the same. What lies farther than `window`
        // from `p` is never snapped to (every pick below is within its reach, and the reach within the window), and the lookup
        // leaves out an element all of whose points and lines do: within the window, the two are the same.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            let every = Scene::of_among(m, &at, p, window, look, skip, avoid, stair_corners, &mut cached.empty(), m.elements.iter());
            assert!(
                s.within(p, window) == every.within(p, window),
                "what a snap at {p:?} finds among the lookup's candidates isn't what it finds among every element"
            );
        }
        // The joins use the very same wall tiles and cut heights as the axes.
        outlines(m, &at, p, window, look, skip, avoid, slabs, walls, cached, &mut s);
        s
    }

    /// What it holds within `window` of `p`, for its twin: the points and lines there, and every wall and curve (which the
    /// scene takes only near), the chords by their curve's element.
    #[cfg(any(test, feature = "oracles"))]
    #[allow(clippy::type_complexity)]
    fn within(
        &self,
        p: P2,
        window: f64,
    ) -> (
        Vec<(P2, Kind, Option<Id>)>,
        Vec<(P2, P2, Option<Id>)>,
        Vec<(Axis, f64, f64, Id)>,
        Vec<(Curve, Option<Id>)>,
        Vec<(P2, P2, Option<Id>)>,
    ) {
        let of = |k: usize| self.curves.get(k).and_then(|(_, of)| *of);
        (
            self.points.iter().copied().filter(|(q, _, _)| q.dist(p) <= window).collect(),
            self.lines.iter().copied().filter(|(a, b, _)| geom::dist_to_segment(p, *a, *b) <= window).collect(),
            self.walls.clone(),
            self.curves.clone(),
            self.chords.iter().map(|(a, b, k)| (*a, *b, of(*k))).collect(),
        )
    }

    /// The box round everything it holds, `[x0, y0, x1, y1]`; none when it holds nothing.
    fn extent(&self) -> Option<[f64; 4]> {
        let mut b = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
        let mut add = |q: P2| b = [b[0].min(q.0), b[1].min(q.1), b[2].max(q.0), b[3].max(q.1)];
        self.points.iter().for_each(|(q, _, _)| add(*q));
        self.lines.iter().for_each(|(a, c, _)| [*a, *c].into_iter().for_each(&mut add));
        self.walls.iter().for_each(|(a, _, _, _)| a.extent().into_iter().chain([a.start, a.end]).for_each(&mut add));
        self.curves.iter().for_each(|(c, _)| c.points().into_iter().for_each(&mut add));
        self.chords.iter().for_each(|(a, c, _)| [*a, *c].into_iter().for_each(&mut add));
        (b[0] <= b[2] && b[1] <= b[3]).then_some(b)
    }

    /// [`Scene::of`] among `elements`, in order of id.
    #[allow(clippy::too_many_arguments)]
    fn of_among<'e>(
        m: &'a Model,
        at: &Cut,
        p: P2,
        window: f64,
        look: &'a Look,
        skip: Option<Id>,
        avoid: &BTreeSet<Id>,
        stair_corners: bool,
        cached: &mut Nearby,
        elements: impl Iterator<Item = (&'e Id, &'e Element)>,
    ) -> Scene<'a> {
        let mut s = Scene {
            points: Vec::new(),
            lines: Vec::new(),
            walls: Vec::new(),
            curves: Vec::new(),
            chords: Vec::new(),
            cloud: Some((m, at.view, look)),
        };
        let Cut { view, plan, level, above, cut } = *at;
        // Read twice: by the nearest components first, then each in order of id.
        let elements: Vec<(&'e Id, &'e Element)> = elements.collect();
        // Whether the box round `pts` lies within `window` of `p`.
        let near = |pts: &[P2]| {
            let (lo, hi) = pts.iter().fold((P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)), |(lo, hi), q| {
                (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)))
            });
            p.0 >= lo.0 - window && p.0 <= hi.0 + window && p.1 >= lo.1 - window && p.1 <= hi.1 + window
        };
        // A snap doesn't know which of a plan's two drawings it is asked in, its floor plan or its ceiling plan: the
        // annotation of both.
        let in_either = |m: &Model, e: &Element, view: Id| m.annotation_in(e, view, false) || m.annotation_in(e, view, true);
        // The nearest components' plan rings and symbols, found first so the cap takes the nearest and not the lowest ids.
        // An object is as detailed as its author made it, so its envelope decides whether its outline is worth building.
        if plan {
            let mut components = crate::component_geometry::Components::new(m);
            let plain = crate::component_geometry::PlainEnvelopes::default();
            let mut near_components: Vec<(f64, Id)> = elements
                .iter()
                .copied()
                .filter(|(id, _)| look.shows(**id) && skip != Some(**id) && !avoid.contains(*id))
                .filter_map(|(id, e)| {
                    let Element::Component(c) = e else { return None };
                    if c.level != level {
                        return None;
                    }
                    let (envelope, origin) =
                        *cached.boxes.entry(*id).or_insert_with(|| (components.envelope(c, &plain), m.symbol_origin(c)));
                    let (distance, hit) = match envelope {
                        Some(b) => {
                            let dx = if p.0 < b[0][0] {
                                b[0][0] - p.0
                            } else if p.0 > b[1][0] {
                                p.0 - b[1][0]
                            } else {
                                0.0
                            };
                            let dy = if p.1 < b[0][1] {
                                b[0][1] - p.1
                            } else if p.1 > b[1][1] {
                                p.1 - b[1][1]
                            } else {
                                0.0
                            };
                            (dx.hypot(dy), dx.hypot(dy) <= window)
                        }
                        None => (p.dist(c.at), near(&[c.at])),
                    };
                    // Symbols moved off its point by a Symbol Offset are found near where they are drawn too.
                    let (distance, hit) = match origin {
                        Some(o) if near(&[o]) => (distance.min(p.dist(o)), true),
                        _ => (distance, hit),
                    };
                    hit.then_some((distance, *id))
                })
                .collect();
            near_components.sort_by(|a, b| a.0.total_cmp(&b.0));
            near_components.truncate(MAX_COMPONENTS);
            let focus = cached.focus;
            for (_, id) in near_components {
                let Some(Element::Component(c)) = m.elements.get(id) else { continue };
                if let Some(symbol) = cached.symbol(m, id, c, &mut components) {
                    symbol.lend(&mut s, id, near, focus);
                }
            }
        }
        for (&id, e) in elements.iter().copied().filter(|(id, _)| look.shows(**id) && skip != Some(**id) && !avoid.contains(*id)) {
            let of = Some(id);
            let ring = |pts: &[P2]| if near(pts) { pts.iter().map(|q| (*q, Kind::Endpoint, of)).collect::<Vec<_>>() } else { Vec::new() };
            match e {
                // What a view draws of its own, in a section as in a plan.
                Element::FilledRegion(r) if in_either(m, e, view) => {
                    for line in &r.sketch {
                        s.curve(&line.curve, p, window, of);
                    }
                }
                Element::DetailLine(l) if in_either(m, e, view) => s.curve(&l.curve, p, window, of),
                // A section or an elevation snaps to the corners of a stair's steps, landings and stringers where it sees them.
                Element::Stair(st) if !plan => {
                    if let Some(v) = m.section(view) {
                        section_stair(&mut s, m, v, st, p, window, of);
                    }
                }
                // Annotation's anchors: where it is placed, and the points its leader or dimension line reaches; in a section
                // as in a plan.
                Element::Text(n) if in_either(m, e, view) => {
                    s.points.push((n.at, Kind::Anchor, of));
                    if let Some(to) = n.leader {
                        s.points.push((to, Kind::Anchor, of));
                    }
                }
                Element::Spot(sp) if in_either(m, e, view) => s.points.push((sp.at, Kind::Anchor, of)),
                Element::Dimension(d) if in_either(m, e, view) => {
                    s.points.push((d.at, Kind::Anchor, of));
                    // Kept with the model: finding them asks each reference's line, a wall's outline, at every move.
                    let find = || {
                        let (along, stations) = m.stations(d);
                        (along, stations.into_iter().map(|(at, _, _)| at).collect::<Vec<f64>>())
                    };
                    let anchors = m.derived.anchors(m, id, find);
                    #[cfg(any(test, feature = "oracles"))]
                    if crate::oracles::held() {
                        assert_eq!(*anchors, find(), "dimension {id}'s kept anchors aren't those found again");
                    }
                    let (along, places) = &*anchors;
                    for at in places {
                        s.points.push((d.at + *along * *at, Kind::Anchor, of));
                    }
                }
                // The rest is a plan's: a section has none of it.
                _ if !plan => {}
                Element::Tag(t) if in_either(m, e, view) && m.elements.id(t.host).is_some_and(|id| look.shows(id)) => {
                    if let Some(host) = m.anchor(t.host) {
                        s.points.push((host + t.offset, Kind::Anchor, of));
                        if t.leader {
                            s.points.push((host, Kind::Anchor, of));
                        }
                    }
                }
                Element::DetailGroup(g) if in_either(m, e, view) => s.points.push((g.at, Kind::Anchor, of)),
                Element::RepeatingDetail(r) if in_either(m, e, view) => {
                    s.points.extend([(r.start, Kind::Anchor, of), (r.end, Kind::Anchor, of)]);
                    if let Some(places) = r.places() {
                        s.points.extend(places.into_iter().map(|(at, _)| (at, Kind::Anchor, of)).filter(|(at, _, _)| near(&[*at])));
                    }
                }
                // Their marks stand on every plan.
                Element::Section(v) | Element::Elevation(v) => {
                    s.points.extend([(v.start, Kind::Anchor, of), (v.end, Kind::Anchor, of), ((v.start + v.end) * 0.5, Kind::Anchor, of)]);
                }
                // A camera gives its eye and target, never the mark's body, lens, name or sight line.
                Element::View3D(v) => {
                    if let Some(c) = v.camera
                        && let Some(level_id) = m.elements.id(level)
                        && m.camera_level(c.eye[2]) == Some(level_id)
                    {
                        let eye = P2(c.eye[0], c.eye[1]);
                        let target = P2(c.target[0], c.target[1]);
                        s.points.push((eye, Kind::Endpoint, of));
                        if eye.dist(target) > TOL {
                            s.points.push((target, Kind::Endpoint, of));
                        }
                    }
                }
                Element::Wall(w) => {
                    let a = w.axis();
                    if !near(&a.extent()) || !m.cut_by(w, view) {
                        continue;
                    }
                    s.points.extend([
                        (a.start, Kind::Endpoint, of),
                        (a.end, Kind::Endpoint, of),
                        (a.at(a.length() / 2.0, 0.0), Kind::Midpoint, of),
                    ]);
                    match a.centre() {
                        Some(c) => s.points.push((c, Kind::Centre, of)),
                        None => s.lines.push((a.start, a.end, of)),
                    }
                    s.walls.push((a, walls::faces(m, w).0, m.thickness(w), id));
                }
                Element::Grid(g) if near(&[g.start, g.end]) => {
                    s.points.extend([(g.start, Kind::Endpoint, of), (g.end, Kind::Endpoint, of)]);
                    s.lines.push((g.start, g.end, of));
                }
                // A door or a window lends the plan the two jamb lines a dimension measures to it by, each across the
                // wall, so their ends are points on the wall's two faces, and the middle of the opening is a point of its
                // own. Only where the plan draws the opening: its wall spans the cut plane, and so does its hole.
                Element::Door(o) | Element::Window(o) => {
                    let Some(w) = m.wall(o.host) else { continue };
                    let axis = w.axis();
                    // Its wall's own extent first: the hole's type and the wall's heights are dearer than a far door is.
                    if !near(&axis.extent()) {
                        continue;
                    }
                    // The one answer for "the cut plane passes through this opening", which a plan's ink asks too.
                    let Some(h) = *cached.holes.entry(id).or_insert_with(|| m.opening_hole(e, cut)) else { continue };
                    // The hole's own place, which costs nothing, before the wall's heights against the view's range.
                    if !near(&[axis.at(h.s0, 0.0), axis.at(h.s1, 0.0)]) || !m.cut_by(w, view) {
                        continue;
                    }
                    // Jambs are exactly the cut's extents. Keep the centre at its
                    // original station even if adding half the width lost a bit.
                    let (ext, int) = walls::faces(m, w);
                    let middle = m.opening_middle(o).0;
                    s.points.push(((axis.at(middle, int) + axis.at(middle, ext)) * 0.5, Kind::Centre, of));
                    for station in [h.s0, h.s1] {
                        let (a, b) = (axis.at(station, int), axis.at(station, ext));
                        s.points.extend([(a, Kind::Endpoint, of), (b, Kind::Endpoint, of)]);
                        s.lines.push((a, b, of));
                    }
                }
                Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) if c.level == level => {
                    // Only the columns near the cursor are worked out: the box its type can fill, turned any way. One whose type is
                    // gone has no outline and keeps its centre, as it always had.
                    let half = m.column_type(e).map_or(0.0, |t| {
                        let [w, d] = t.envelope();
                        w.hypot(d) / 2.0
                    });
                    if !near(&[c.at - P2(half, half), c.at + P2(half, half)]) {
                        continue;
                    }
                    let outline = m.column_outline_at(e, m.plan_range(level).cut);
                    s.points.push((c.at, Kind::Centre, of));
                    if m.column_type(e).is_some_and(|t| t.round) {
                        // A round one has no corners: the 24-gon's vertices due east, north, west and south of its centre.
                        s.points.extend(outline.iter().step_by(6).map(|q| (*q, Kind::Quadrant, of)));
                    } else {
                        // The corners of its outline, and the middles of its edges, which a wall can start from or run along.
                        s.points.extend(outline.iter().map(|q| (*q, Kind::Endpoint, of)));
                        s.points
                            .extend(outline.iter().zip(outline.iter().cycle().skip(1)).map(|(a, b)| ((*a + *b) * 0.5, Kind::Midpoint, of)));
                    }
                }
                crate::model::run_arm!(r) if r.level == level && r.plan_arc != 0. => {
                    let axis = r.plan_axis();
                    let [lo, hi] = axis.extent();
                    let h = m.run_geom(e).map_or(0., |g| g.width / 2.);
                    if near(&[lo - P2(h, h), hi + P2(h, h)]) {
                        for offset in [0., h, -h] {
                            let a = axis.at(0., offset);
                            let b = axis.at(axis.length(), offset);
                            s.curve(&Curve::arc(a, b, r.plan_arc), p, window, of);
                        }
                    }
                }
                crate::model::run_arm!(r)
                    if r.level == level && {
                        // Its body may reach `width` past its line: a mitred corner lies there.
                        let h = m.run_geom(e).map_or(0.0, |g| g.width / 2.0);
                        let h = P2(h, h);
                        near(&[r.start - h, r.start + h, r.end - h, r.end + h])
                    } =>
                {
                    s.points.extend([
                        (r.start, Kind::Endpoint, of),
                        (r.end, Kind::Endpoint, of),
                        (r.start + (r.end - r.start) * 0.5, Kind::Midpoint, of),
                    ]);
                    // The corners of its outline as the plan fills it: mitred where it joins, so a click near a
                    // mitre lands on the corner that is there, not in the air where the rectangle was. The axis
                    // keeps its line, which is what a run is picked and turned by.
                    s.points.extend(crate::runs::outline(m, id).into_iter().map(|q| (q, Kind::Endpoint, of)));
                    s.lines.push((r.start, r.end, of));
                }
                // Its outline and symbols were added above, among the nearest; its insertion point always.
                Element::Component(c) if c.level == level => s.points.push((c.at, Kind::Centre, of)),
                Element::Floor(f) if f.level == level => {
                    s.points.extend(ring(&f.boundary));
                    f.openings.iter().for_each(|o| s.points.extend(ring(o)));
                    // Its shape's points, and its split lines to run along.
                    s.points.extend(f.shape.points.iter().map(|x| (x.at, Kind::Endpoint, of)));
                    s.lines.extend(f.shape.lines.iter().map(|l| (l.a, l.b, of)));
                }
                Element::Ceiling(c) if c.level == level => {
                    s.points.extend(ring(&c.boundary));
                    c.openings.iter().for_each(|o| s.points.extend(ring(o)));
                }
                Element::Roof(r) if r.level == level || Some(r.level) == above => {
                    s.points.extend(ring(&r.boundary));
                    r.courtyards.iter().chain(&r.openings).for_each(|o| s.points.extend(ring(o)));
                    // A flat one's shape points, and its split lines to run along, as a floor's.
                    s.points.extend(r.shape.points.iter().map(|x| (x.at, Kind::Endpoint, of)));
                    s.lines.extend(r.shape.lines.iter().map(|l| (l.a, l.b, of)));
                }
                Element::Shaft(sh) if sh.level == level => s.points.extend(ring(&sh.boundary)),
                Element::Mass(ms) if m.mass_cut_by(ms, cut) => s.points.extend(ring(&m.mass_outline(ms, cut))),
                // Its sides, ends, risers and landings' edges, as a dimension finds them: their ends and middles, and the lines.
                // Drafting a stair: only the corners of each one's location line.
                Element::Stair(st) if st.level == level && stair_corners => s.points.extend(ring(&crate::stairs::line_corners(m, st))),
                Element::Stair(st) if st.level == level => {
                    let edges = crate::stairs::reference_edges(m, st);
                    if !near(&edges.iter().flat_map(|(a, b)| [*a, *b]).chain([st.start]).collect::<Vec<_>>()) {
                        continue;
                    }
                    s.points.push((st.start, Kind::Endpoint, of));
                    for (a, b) in edges {
                        s.segment(a, b, of);
                    }
                }
                Element::Ramp(r) if r.level == level && near(&[r.start]) => s.points.push((r.start, Kind::Endpoint, of)),
                Element::Railing(r) if r.level == level => s.points.extend(ring(&r.path)),
                Element::PropertyLine(pl) if pl.level == level => s.polyline(&pl.points, true, of),
                // A scope box's corners, its edges' middles and its edges, in every plan it may be drawn in.
                Element::ScopeBox(b) if near(&b.outline) => s.ring(&b.outline, of, |_, _| true),
                Element::CadImport(ci) if ci.level == level => cad_scene(&mut s, m, ci, p, window, look, id),
                Element::Image(im) if im.snaps && im.level == level && im.view.is_none_or(|v| v == m.guid(view)) => {
                    pdf_scene(&mut s, m, im, p, window, id)
                }
                _ => {}
            }
        }
        s
    }
}

/// The elements [`Scene::of`] may find within `window` of `p` in `view`, from the model's lookup rather than every element,
/// by id: every one it finds, and others. What a view draws of its own points at the view (or, a plan of a level, at the
/// level), as do a level's own kinds; walls come from the tiles near, with their doors and windows; components from the
/// level's tiles near; columns, ceilings and the kinds a plan finds among all of them (grids, floors, roofs, stairs, views,
/// imports…) whole.
fn candidates(m: &Model, at: &Cut, p: P2, window: f64, stair_corners: bool) -> (BTreeSet<Id>, BTreeSet<Id>) {
    let lookup = m.lookup();
    let Cut { view, level, .. } = *at;
    let b = [p.0 - window, p.1 - window, p.0 + window, p.1 + window];
    // The rest of the view's candidates by their boxes, kept with the model: a storey of a tower is ten thousand of them,
    // gathered and asked at every move of the pointer.
    let far = m.derived.snap_far(
        &m.elements,
        &m.types,
        &m.objects,
        (view, stair_corners),
        || Far::of(m, view, stair_corners),
        |was, ids| was.updated(m, view, stair_corners, ids),
    );
    let mut out: BTreeSet<Id> = far.near(b);
    // A wall shows where it spans the plan's cut ([`Model::cut_by`]): those at its height, a millimetre either side.
    let cut = m.plan_range(view).cut;
    let walls = lookup.walls_near_at(&[(b, cut - 1.0, cut + 1.0)], 1.0);
    for &wall in &walls {
        out.insert(wall);
        let g = m.guid(wall);
        out.extend(lookup.referrers(&g).filter(|id| matches!(m.elements.get(*id), Some(Element::Door(_) | Element::Window(_)))));
    }
    // A component's point within `window` of `p` each way is within `window` times the root of two.
    out.extend(lookup.components_near(level, p, window * std::f64::consts::SQRT_2 + 1.0));
    (out, walls)
}

/// What a view's snap looks for that isn't in the lookup's tiles of walls and components: what the view or its level
/// draws of its own, the level's tags, the kinds a plan finds among all of them, by id.
fn untiled(m: &Model, view: Id) -> BTreeSet<Id> {
    let lookup = m.lookup();
    let key = m.guid(view);
    let level = m.guid(m.plan_level(view).unwrap_or(view));
    let mut out: BTreeSet<Id> = lookup.other().collect();
    out.extend(lookup.referrers(&key));
    if let Some(Element::PlanView(crate::model::PlanView { parent: Some(parent), .. })) = m.elements.get(view) {
        out.extend(lookup.referrers(parent));
    }
    out.extend(lookup.referrers(&level));
    out.extend(crate::render::tags_of_level(m, &lookup, level));
    for kind in ["column", "structuralcolumn", "ceiling", "stair", "shaft", "mass", "cadimport", "image", "refplane"] {
        out.extend(lookup.rare(kind));
    }
    out
}

/// Plan cells of [`Far`], mm on a side.
const FAR_CELL: f64 = 4000.0;

/// The most cells an element's box goes in: one bigger is asked at every snap.
const FAR_CELLS: i64 = 256;

/// A view's [`untiled`] candidates by the box round all they can lend a snap ([`Scene::extent`], each asked with a window
/// that reaches everywhere): an element whose box is farther than the window from the pointer lends nothing near it. An
/// element that lends the view nothing at all is left out; an import (whose lines are found near the pointer, of many) and
/// one whose box is too big or not finite is near everywhere.
#[derive(Clone, Default)]
pub struct Far {
    /// What each of the view's untiled candidates lends.
    lent: std::collections::HashMap<Id, Lent>,
    cells: std::collections::HashMap<(i64, i64), BTreeSet<Id>>,
    wide: BTreeSet<Id>,
    /// The levels and plan views when it was made: one changed changes what every plan cuts.
    settings: BTreeSet<Id>,
}

/// What an element lends a view's snap, for [`Far`].
#[derive(Clone, Copy, Debug, PartialEq)]
enum Lent {
    Nothing,
    Everywhere,
    Within([f64; 4]),
}

/// The most elements an edit may ask [`Far`] to find again before it is made anew.
const FAR_AGAIN: usize = 20_000;

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// How many times a [`Far`] was brought up to date rather than made anew, on this thread.
    pub static FAR_UPDATED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

impl Far {
    fn of(m: &Model, view: Id, stair_corners: bool) -> Far {
        use rayon::prelude::*;
        let mut far = Far { settings: settings(m), ..Far::default() };
        let at = Cut::of(m, view);
        // Each element's box on its own, on every core.
        let ids: Vec<Id> = untiled(m, view).into_iter().collect();
        let lent: Vec<(Id, Option<Lent>)> = ids.par_iter().map(|id| (*id, lent(m, &at, stair_corners, *id))).collect();
        for (id, lent) in lent {
            if let Some(lent) = lent {
                far.place(id, lent);
            }
        }
        far
    }

    /// What element `id` lends, found and put in.
    fn put(&mut self, m: &Model, at: &Cut, stair_corners: bool, id: Id) {
        if let Some(lent) = lent(m, at, stair_corners, id) {
            self.place(id, lent);
        }
    }

    /// Element `id`, which lends `lent`, put in.
    fn place(&mut self, id: Id, lent: Lent) {
        match lent {
            Lent::Within(b) => {
                if let Some([x0, y0, x1, y1]) = cells_of(b) {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            self.cells.entry((x, y)).or_default().insert(id);
                        }
                    }
                }
            }
            Lent::Everywhere => {
                self.wide.insert(id);
            }
            Lent::Nothing => {}
        }
        self.lent.insert(id, lent);
    }

    /// Element `id` taken out.
    fn remove(&mut self, id: Id) {
        match self.lent.remove(&id) {
            Some(Lent::Within(b)) => {
                if let Some([x0, y0, x1, y1]) = cells_of(b) {
                    for x in x0..=x1 {
                        for y in y0..=y1 {
                            if let Some(c) = self.cells.get_mut(&(x, y)) {
                                c.remove(&id);
                            }
                        }
                    }
                }
            }
            Some(Lent::Everywhere) => {
                self.wide.remove(&id);
            }
            _ => {}
        }
    }

    /// This, of the model before an edit, brought up to date for `m` by `ids`, the elements the edit touched: they, what refers
    /// to them (a door to its wall, a dimension to what it measures, a tag to its host, and so on), and what lies near where
    /// they were and are (a run mitred to one moved) are found again, and what came into or left the view's candidates. None
    /// where the edit changed a level or a plan view (what every plan cuts), or touched too much: it is made anew.
    fn updated(&self, m: &Model, view: Id, stair_corners: bool, ids: &BTreeSet<Id>) -> Option<Far> {
        let now = settings(m);
        if ids.iter().any(|id| self.settings.contains(id) || now.contains(id)) || ids.contains(&view) || ids.len() > FAR_AGAIN {
            return None;
        }
        let lookup = m.lookup();
        // What refers to what was touched, and what refers to that, in turn.
        let mut again: BTreeSet<Id> = ids.clone();
        let mut edge: Vec<Id> = ids.iter().copied().collect();
        while let Some(id) = edge.pop() {
            for r in lookup.referrers(&m.elements.guid(id).unwrap_or_default()) {
                if again.insert(r) {
                    edge.push(r);
                }
            }
            if again.len() > FAR_AGAIN {
                return None;
            }
        }
        let mut out = self.clone();
        let at = Cut::of(m, view);
        // Where they were and where they are.
        let mut fresh = Far::default();
        for id in ids {
            fresh.put(m, &at, stair_corners, *id);
        }
        let boxes = ids.iter().flat_map(|id| [self.lent.get(id), fresh.lent.get(id)]).flatten();
        for lent in boxes.copied().collect::<Vec<_>>() {
            match lent {
                Lent::Within(b) => again.extend(self.near(b)),
                Lent::Everywhere => again.extend(self.lent.keys().copied()),
                Lent::Nothing => {}
            }
        }
        // What came into the view's candidates, and what left them.
        let untiled = untiled(m, view);
        again.extend(untiled.iter().copied().filter(|id| !self.lent.contains_key(id)));
        again.extend(self.lent.keys().copied().filter(|id| !untiled.contains(id)));
        if again.len() > FAR_AGAIN {
            return None;
        }
        for id in again {
            out.remove(id);
            if untiled.contains(&id) {
                out.put(m, &at, stair_corners, id);
            }
        }
        out.settings = now;
        // Its twin, which tests hold it to: made anew.
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            let whole = Far::of(m, view, stair_corners);
            assert_eq!(out.lent, whole.lent, "the snap's kept candidates brought up to date differ from those made anew");
            assert_eq!(out.wide, whole.wide);
            let cells = |f: &Far| {
                f.cells.iter().filter(|(_, c)| !c.is_empty()).map(|(k, c)| (*k, c.clone())).collect::<std::collections::BTreeMap<_, _>>()
            };
            assert_eq!(cells(&out), cells(&whole));
            FAR_UPDATED.with(|n| n.set(n.get() + 1));
        }
        Some(out)
    }

    /// Those whose boxes may meet `b`, `[x0, y0, x1, y1]`: every one that does, and others in the same cells.
    pub fn near(&self, b: [f64; 4]) -> BTreeSet<Id> {
        let mut out: BTreeSet<Id> = self.wide.clone();
        match cells_of(b) {
            Some([x0, y0, x1, y1]) => {
                for x in x0..=x1 {
                    for y in y0..=y1 {
                        out.extend(self.cells.get(&(x, y)).into_iter().flatten().copied());
                    }
                }
            }
            None => out.extend(self.cells.values().flatten().copied()),
        }
        out
    }
}

/// The levels and plan views of `m`, by id.
fn settings(m: &Model) -> BTreeSet<Id> {
    let lookup = m.lookup();
    lookup.levels().chain(lookup.rare("planview")).collect()
}

/// What element `id` lends a snap in the view `at` cuts, wherever the pointer is; none for an element that isn't there.
fn lent(m: &Model, at: &Cut, stair_corners: bool, id: Id) -> Option<Lent> {
    let e = m.elements.get(id)?;
    if matches!(e, Element::CadImport(_) | Element::Image(_)) {
        return Some(Lent::Everywhere);
    }
    let every = Look::default();
    let lends = Scene::of_among(
        m,
        at,
        P2(0.0, 0.0),
        f64::INFINITY,
        &every,
        None,
        &BTreeSet::new(),
        stair_corners,
        &mut Nearby::default(),
        std::iter::once((&id, e)),
    );
    Some(match lends.extent() {
        None => Lent::Nothing,
        Some(b) if cells_of(b).is_none() => Lent::Everywhere,
        Some(b) => Lent::Within(b),
    })
}

/// The cells of [`Far`] box `b` meets; none where it isn't finite or meets too many.
fn cells_of(b: [f64; 4]) -> Option<[i64; 4]> {
    if !b.iter().all(|v| v.is_finite() && v.abs() < 1e12) {
        return None;
    }
    let c = [b[0] / FAR_CELL, b[1] / FAR_CELL, b[2] / FAR_CELL, b[3] / FAR_CELL].map(|v| v.floor() as i64);
    ((c[2] - c[0] + 1).saturating_mul(c[3] - c[1] + 1) <= FAR_CELLS).then_some(c)
}

/// The corners of stair `st`'s parts as section or elevation `v` sees them, along its line from its start and up, within
/// `window` of `p`, and their edges: what a spot elevation or a detail line drawn over a stair snaps to.
fn section_stair(s: &mut Scene, m: &Model, v: &crate::model::Section, st: &crate::model::Stair, p: P2, window: f64, of: Option<Id>) {
    let Some(parts) = crate::stairs::parts(m, st) else { return };
    let u = (v.end - v.start).unit();
    let look = v.looking();
    let seen = |q: P2| {
        let depth = (q - v.start).dot(look);
        depth >= -TOL && depth <= v.depth.map_or(f64::INFINITY, |d| d + TOL)
    };
    let to_view = |q: P2, z: f64| P2((q - v.start).dot(u), z);
    let near = |a: P2, b: P2| geom::dist_to_segment(p, a, b) <= window;
    // Its corners and its lines; not their middles, which the short edges of a notch would crowd round each corner.
    let edge = |s: &mut Scene, a: P2, b: P2| {
        s.points.extend([(a, Kind::Endpoint, of), (b, Kind::Endpoint, of)]);
        s.lines.push((a, b, of));
    };
    for (ring, bottom, top) in parts {
        for (a, b) in geom::ring_edges(&ring) {
            if !seen(a) && !seen(b) {
                continue;
            }
            for plane in [&bottom, &top] {
                let (a2, b2) = (to_view(a, plane.at(a)), to_view(b, plane.at(b)));
                if near(a2, b2) && a2.dist(b2) > TOL {
                    edge(s, a2, b2);
                }
            }
            // The upright edge at its corner.
            let (low, high) = (to_view(a, bottom.at(a)), to_view(a, top.at(a)));
            if near(low, high) && low.dist(high) > TOL {
                edge(s, low, high);
            }
        }
    }
}

/// What of a CAD import lies within `window` mm of `p`, of the layers it and the view show: its lines' ends and middles, its
/// arcs' and circles' centres, and its straight segments, so a wall can be traced over it. They are the import's, `id`.
fn cad_scene(s: &mut Scene, m: &Model, ci: &crate::model::CadImport, p: P2, window: f64, look: &Look, id: Id) {
    use crate::dxf::Shape;
    let of = Some(id);
    let Some(cad) = m.cads.get(&ci.cad) else { return };
    let place = crate::model::cad_place(ci);
    // The window in the drawing's own units: the box round its corners, turned back.
    let corners = [P2(-1.0, -1.0), P2(1.0, -1.0), P2(1.0, 1.0), P2(-1.0, 1.0)].map(|k| {
        let q = crate::model::cad_unplace(ci, p + k * window);
        [q, q]
    });
    let Some([lo, hi]) = crate::dxf::union(corners) else { return };
    let in_view = look.hidden_layers(&ci.cad);
    let near = |b: [P2; 2]| b[0].0 <= hi.0 && b[1].0 >= lo.0 && b[0].1 <= hi.1 && b[1].1 >= lo.1;
    for e in &cad.dxf().entities {
        if !cad.shows(e, &ci.hidden) || in_view.is_some_and(|h| h.contains(&e.layer)) || !near(e.shape.bounds()) {
            continue;
        }
        match &e.shape {
            Shape::Circle { c, .. } => s.points.push((place(*c), Kind::Centre, of)),
            Shape::Arc { c, .. } => s.points.push((place(*c), Kind::Centre, of)),
            Shape::Point(q) => s.points.push((place(*q), Kind::Endpoint, of)),
            Shape::Text { .. } => continue,
            _ => {}
        }
        let straight = matches!(e.shape, Shape::Line(..) | Shape::Polyline { .. } | Shape::Fill { .. });
        for (pts, closed) in crate::cad::paths(&e.shape) {
            let close = closed.then(|| pts.last().copied().zip(pts.first().copied())).flatten();
            let segs = pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).chain(close);
            if !straight {
                // A curve: its ends, and its middle point.
                if let (Some(a), Some(b), false) = (pts.first(), pts.last(), closed) {
                    s.points.extend([(place(*a), Kind::Endpoint, of), (place(*b), Kind::Endpoint, of)]);
                    if let Some(mid) = pts.get(pts.len() / 2) {
                        s.points.push((place(*mid), Kind::Midpoint, of));
                    }
                }
                continue;
            }
            for (a, b) in segs {
                if !near(crate::dxf::union([[a, a], [b, b]]).unwrap_or_default()) {
                    continue;
                }
                s.segment(place(a), place(b), of);
            }
        }
    }
}

/// A PDF's edge shorter than this, points, is taken for a step of a curve followed: its line is snapped to, not its ends.
const CURVE_STEP: f32 = 2.0;

/// The most edges one placed PDF gives one snap.
const MAX_PDF_EDGES: usize = 4_000;

/// What of a placed PDF that snaps (`PlacedImage::snaps`) lies within `window` mm of `p`: its lines' and its shapes' straight
/// edges, their ends and middles, as a CAD import's, so a wall can be traced over a drawing; a step of a curve its line alone,
/// and a letter nothing. They are the image's, `id`.
fn pdf_scene(s: &mut Scene, m: &Model, im: &crate::model::PlacedImage, p: P2, window: f64, id: Id) {
    use crate::pdf_in::Item;
    let of = Some(id);
    let (Some(doc), Some(h)) = (im.source_page(m), im.height(m)) else { return };
    let page = doc.drawing();
    let [pw, ph] = page.size;
    if !(pw > 0.0 && ph > 0.0 && im.width > 0.0 && h > 0.0) {
        return;
    }
    let (left, top, w) = (im.at.0 - im.width / 2.0, im.at.1 + h / 2.0, im.width);
    let place = |q: [f32; 2]| {
        let (mut u, mut v) = (f64::from(q[0]) / pw, f64::from(q[1]) / ph);
        if im.flip_x {
            u = 1.0 - u;
        }
        if im.flip_y {
            v = 1.0 - v;
        }
        P2(left + u * w, top - v * h)
    };
    // The window on the page, points: its corners taken back through the image, flipped or not.
    let unplace = |q: P2| {
        let (mut u, mut v) = ((q.0 - left) / w, (top - q.1) / h);
        if im.flip_x {
            u = 1.0 - u;
        }
        if im.flip_y {
            v = 1.0 - v;
        }
        [(u * pw) as f32, (v * ph) as f32]
    };
    let (a, b) = (unplace(P2(p.0 - window, p.1 - window)), unplace(P2(p.0 + window, p.1 + window)));
    let (lo, hi) = ([a[0].min(b[0]), a[1].min(b[1])], [a[0].max(b[0]), a[1].max(b[1])]);
    let near = |b: [f32; 4]| b[0] <= hi[0] && b[2] >= lo[0] && b[1] <= hi[1] && b[3] >= lo[1];
    let mut edges = 0;
    let mut take = |s: &mut Scene, pts: &[[f32; 2]], closed: bool| {
        let close = closed.then(|| pts.last().copied().zip(pts.first().copied())).flatten();
        for (a, b) in pts.windows(2).filter_map(|w| Some((*w.first()?, *w.get(1)?))).chain(close) {
            if edges >= MAX_PDF_EDGES {
                return;
            }
            if !near([a[0].min(b[0]), a[1].min(b[1]), a[0].max(b[0]), a[1].max(b[1])]) {
                continue;
            }
            edges += 1;
            if (a[0] - b[0]).hypot(a[1] - b[1]) >= CURVE_STEP {
                s.segment(place(a), place(b), of);
            } else {
                s.lines.push((place(a), place(b), of));
            }
        }
    };
    for item in page.items.iter().filter(|i| near(i.bounds())) {
        match item {
            Item::Stroke { lines, .. } => {
                for (pts, closed) in lines {
                    take(s, pts, *closed);
                }
            }
            Item::Fill { rings, letter: false, .. } => {
                for r in rings {
                    take(s, r, true);
                }
            }
            _ => {}
        }
    }
}

/// Of the points of the scans `look` shows that lie within [`CUT_BAND`] of `level`'s cut plane, the nearest to `p` seen from
/// above, within `reach`.
fn cloud_point(m: &Model, level: Id, p: P2, reach: f64, look: &Look) -> Option<P2> {
    if m.clouds.is_empty() {
        return None;
    }
    let cut = m.shown_range(level).cut;
    m.elements
        .iter()
        .filter_map(|(&id, e)| match e {
            Element::PointCloud(pc) if pc.visible && look.shows(id) => Some(pc),
            _ => None,
        })
        .filter_map(|pc| {
            let cloud = m.clouds.get(&pc.cloud)?;
            // The cursor in the scan's own terms: from its middle, turned back.
            let base = m.elevation(pc.level) + pc.offset;
            let (sin, cos) = pc.angle.to_radians().sin_cos();
            let d = p - pc.at;
            let local = [d.0 * cos + d.1 * sin, -d.0 * sin + d.1 * cos];
            let q = cloud.nearest_of_all(local, reach, (cut - CUT_BAND - base, cut + CUT_BAND - base))?;
            let [x, y, _] = m.cloud_place(pc)(q);
            Some(P2(x, y))
        })
        .min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)))
}

/// A round curve's centre and its quadrants: a circle's or an ellipse's four points along its axes (those a partial one
/// passes), an arc's centre and the quadrants it passes.
pub(crate) fn rounds(c: &Curve) -> Vec<(P2, Kind)> {
    let on = |q: P2| c.nearest(q).1 < 1e-6;
    match c {
        Curve::Circle { centre, radius } => {
            let mut v = vec![(*centre, Kind::Centre)];
            v.extend([P2(1.0, 0.0), P2(0.0, 1.0), P2(-1.0, 0.0), P2(0.0, -1.0)].map(|u| (*centre + u * *radius, Kind::Quadrant)));
            v
        }
        Curve::Ellipse { centre, radii, angle, .. } => {
            let a = angle.to_radians();
            let (u, w) = (P2(a.cos(), a.sin()), P2(-a.sin(), a.cos()));
            let mut v = vec![(*centre, Kind::Centre)];
            let quads = [u * radii[0], w * radii[1], u * -radii[0], w * -radii[1]].map(|d| *centre + d);
            v.extend(quads.into_iter().filter(|q| on(*q)).map(|q| (q, Kind::Quadrant)));
            v
        }
        Curve::Poly { .. } => {
            let mut v = Vec::new();
            for seg in c.segments() {
                if let (Some(o), Some(r)) = (seg.centre(), seg.radius()) {
                    v.push((o, Kind::Centre));
                    for u in [P2(1.0, 0.0), P2(0.0, 1.0), P2(-1.0, 0.0), P2(0.0, -1.0)] {
                        let q = o + u * r;
                        if seg.distance(q, 0.0) < 1e-6 {
                            v.push((q, Kind::Quadrant));
                        }
                    }
                }
            }
            v
        }
        Curve::Spline { .. } | Curve::Fit { .. } => Vec::new(),
    }
}

/// Where lines from `from` touch the circles and arcs of `curves`: the tangent points, each with its curve's element.
fn tangents(curves: &[(Curve, Option<Id>)], from: P2) -> Vec<(P2, Option<Id>)> {
    let mut out = Vec::new();
    for (c, of) in curves {
        let rounds: Vec<(P2, f64)> = match c {
            Curve::Circle { centre, radius } => vec![(*centre, *radius)],
            Curve::Poly { .. } => c.segments().iter().filter_map(|s| Some((s.centre()?, s.radius()?))).collect(),
            _ => Vec::new(),
        };
        for (o, r) in rounds {
            let d = from.dist(o);
            if d <= r {
                continue;
            }
            // The angle at the centre between the line to `from` and the radius to the tangent point.
            let a = (r / d).acos();
            let base = (from.1 - o.1).atan2(from.0 - o.0);
            for t in [base + a, base - a] {
                let q = o + P2(t.cos(), t.sin()) * r;
                if c.nearest(q).1 < 1e-3 {
                    out.push((q, *of));
                }
            }
        }
    }
    out
}

/// Where the segments `lines` cross each other, each with the element of the first of the two: the nearer, as `solve`
/// sorts them.
fn crossings(lines: &[(P2, P2, Option<Id>)]) -> Vec<(P2, Option<Id>)> {
    let on = |q: P2, (a, b): (P2, P2)| geom::dist_to_segment(q, a, b) <= TOL;
    let mut out = Vec::new();
    for (i, &(a, b, of)) in lines.iter().enumerate() {
        for &(c, d, _) in lines.iter().skip(i + 1) {
            if let Some(q) = geom::line_intersection(a, b, c, d)
                && on(q, (a, b))
                && on(q, (c, d))
            {
                out.push((q, of));
            }
        }
    }
    out
}

/// Where the ray from `l` along the unit vector `u` meets the segment `a`→`b`.
fn ray_hit(l: P2, u: P2, a: P2, b: P2) -> Option<P2> {
    let e = b - a;
    let (len, den) = (e.length(), u.cross(e));
    if den.abs() <= 1e-12 * len {
        return None;
    }
    let (s, t) = ((a - l).cross(e) / den, (a - l).cross(u) / den);
    (s > 0.0 && t * len >= -TOL && t * len <= len + TOL).then(|| l + u * s)
}

/// The angles, degrees, a direction from the last of `from` snaps to, every `inc`: from east, and
/// from the line before the last point.
fn rays(from: &[P2], inc: f64) -> Vec<f64> {
    // As many as it takes to come round: the last short of 360° where the step doesn't divide it.
    let n = (360.0 / inc - 1e-9).ceil().min(360.0) as usize;
    let mut out: Vec<f64> = (0..n).map(|k| k as f64 * inc).collect();
    if let [.., prev, last] = from
        && prev.dist(*last) > TOL
    {
        let base = bearing(*last - *prev);
        out.extend((0..n).map(|k| norm(base + k as f64 * inc)));
    }
    out
}

/// The angle at `last` between the line back to `prev` and the line on to `next`, degrees: a
/// straight run on is 180°, a right-angled turn 90°; none while either line has no length.
pub fn corner(prev: P2, last: P2, next: P2) -> Option<f64> {
    if prev.dist(last) <= TOL || last.dist(next) <= TOL {
        return None;
    }
    let turn = norm(bearing(next - last) - bearing(last - prev));
    Some(180.0 - if turn > 180.0 { 360.0 - turn } else { turn })
}

/// Nine handles in local plan axes, left to right from the top. Use the actual
/// transformed outlines, including mirrored instances and offset object origins.
pub fn object_nodes(c: &crate::model::Component, points: impl Iterator<Item = P2>) -> Option<[P2; 9]> {
    let (sin, cos) = c.angle.to_radians().sin_cos();
    let x = P2(cos, sin);
    let y = P2(-sin, cos);
    let mut lo = P2(f64::INFINITY, f64::INFINITY);
    let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
    for p in points {
        let d = p - c.at;
        let (u, v) = (d.dot(x), d.dot(y));
        lo = P2(lo.0.min(u), lo.1.min(v));
        hi = P2(hi.0.max(u), hi.1.max(v));
    }
    if ![lo.0, lo.1, hi.0, hi.1].iter().all(|v| v.is_finite()) {
        return None;
    }
    Some(std::array::from_fn(|i| {
        let u = lo.0 + (hi.0 - lo.0) * (i % 3) as f64 / 2.0;
        let v = hi.1 - (hi.1 - lo.1) * (i / 3) as f64 / 2.0;
        c.at + x * u + y * v
    }))
}

/// With a line before the last of `from`, the corner it makes with one going on in direction `d`.
fn corner_on(from: &[P2], d: P2) -> Option<f64> {
    let [.., prev, last] = from else { return None };
    // A step long enough to count as a line, whatever length `d` is.
    corner(*prev, *last, *last + d.unit() * (2.0 * TOL))
}

/// How points rank where two lie as near: an end before a crossing before a middle before an annotation's anchor before
/// a centre or any other point.
fn rank(k: Kind) -> u8 {
    match k {
        Kind::Endpoint => 0,
        Kind::Intersection => 1,
        Kind::Midpoint => 2,
        Kind::Anchor => 3,
        // A centre — a column's, an arc's, the middle of a door or a window — lets an annotation's own anchor keep the
        // place they share: a tag on a door snaps to the tag's anchor, not to the opening's middle.
        Kind::Centre => 4,
        _ => 4,
    }
}

/// Where a point picked at `p` lands on `level`'s plan: what the plan has there, the foot of the
/// perpendicular from the last of `from` (the points this pick follows), a guide through that
/// point at an angle, a wall's centre line, else the nearest 10 mm. `square` keeps the step from
/// the last of `from` horizontal or vertical.
pub fn snap(m: &Model, level: Id, p: P2, reach: Reach, from: &[P2], square: bool, o: &Snaps) -> Found {
    snap_without(m, level, p, reach, from, square, o, &[], &BTreeSet::new())
}

/// [`snap`], with `under` too: the lines of the view's underlay ([`crate::underlay`]), whose ends, middles and crossings (with
/// each other and with what the plan has) a point snaps to as to the plan's own, owned by nothing.
#[allow(clippy::too_many_arguments)]
pub fn snap_with(m: &Model, level: Id, p: P2, reach: Reach, from: &[P2], square: bool, o: &Snaps, under: &[(P2, P2)]) -> Found {
    snap_without(m, level, p, reach, from, square, o, under, &BTreeSet::new())
}

/// [`snap_with`], but what `avoid` names lends nothing: no point, line, curve or outline. A drag of a selection snaps its end
/// to the rest of the model, never to the element it is moving, which is still where it began.
#[allow(clippy::too_many_arguments)]
pub fn snap_without(
    m: &Model,
    level: Id,
    p: P2,
    reach: Reach,
    from: &[P2],
    square: bool,
    o: &Snaps,
    under: &[(P2, P2)],
    avoid: &BTreeSet<Id>,
) -> Found {
    pick(m, level, p, reach, from, square, o, under, avoid, &Look::visibility(m, level), &mut Nearby::default())
}

#[allow(clippy::too_many_arguments)]
fn pick(
    m: &Model,
    level: Id,
    p: P2,
    reach: Reach,
    from: &[P2],
    square: bool,
    o: &Snaps,
    under: &[(P2, P2)],
    avoid: &BTreeSet<Id>,
    look: &Look,
    cached: &mut Nearby,
) -> Found {
    let window = reach.point.max(reach.line) + MAX_HALF_THICKNESS;
    let mut scene = Scene::of(m, level, p, window, look, None, avoid, o.stair_corners, false, cached);
    let near = reach.point.max(reach.line);
    for (a, b) in under.iter().filter(|(a, b)| geom::dist_to_segment(p, *a, *b) <= near).take(MAX_UNDER) {
        scene.segment(*a, *b, None);
    }
    // A section's or an elevation's lines (its levels, a floor's top) take the nearest point on them, as a sketch's do: it has
    // no walls in plan to take it instead.
    solve(scene, p, reach, from, square, o, m.plan_level(level).is_none())
}

/// The most of an underlay's lines near the cursor that are snapped to: the first, which a dense hatch would otherwise
/// make thousands of.
const MAX_UNDER: usize = 256;

/// Where a point picked at `p` lands among what is given, not a model's plan: `traces`, lines with no ends of their own (a
/// reference plane's trace across a sketch's plane), crossed with each other and with the rest and taken nearest; `segments`,
/// straight edges with their ends and middles (a form's edges seen on the plane); and `curves`, a sketch's own lines. The
/// same switches, guides and order as [`snap`] and [`in_sketch`]: an object's sketch (F5) is drawn in its plane's own axes.
#[allow(clippy::too_many_arguments)]
pub fn among(
    traces: &[(P2, P2)],
    segments: &[(P2, P2)],
    curves: &[Curve],
    p: P2,
    reach: Reach,
    from: &[P2],
    square: bool,
    o: &Snaps,
) -> Found {
    let window = reach.point.max(reach.line);
    let mut scene = Scene { points: Vec::new(), lines: Vec::new(), walls: Vec::new(), curves: Vec::new(), chords: Vec::new(), cloud: None };
    scene.lines.extend(traces.iter().filter(|(a, b)| geom::dist_to_segment(p, *a, *b) <= window).map(|(a, b)| (*a, *b, None)));
    for (a, b) in segments.iter().filter(|(a, b)| geom::dist_to_segment(p, *a, *b) <= window) {
        scene.segment(*a, *b, None);
    }
    for c in curves {
        scene.curve(c, p, window, None);
    }
    solve(scene, p, reach, from, square, o, true)
}

/// A sketch's view and draft geometry. The element being edited is omitted so its old boundary cannot attract a grip.
pub struct Sketch<'a> {
    pub view: Id,
    pub lines: &'a [crate::sketch::SketchLine],
    pub editing: Option<Id>,
}

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// The outlines [`in_sketch`] has built on this thread: the tests assert on it, not on time, which varies with the load of
    /// the machine.
    pub static BUILT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Snap a boundary to visible model edges, view-specific detail, and the sketch's own lines, with the same snap switches
/// and guides as placement. All front ends use the same candidates for preview and the point they commit.
pub fn in_sketch(m: &Model, sk: Sketch<'_>, p: P2, reach: Reach, from: &[P2], square: bool, o: &Snaps) -> Found {
    let look = Look::visibility(m, sk.view);
    let window = reach.point.max(reach.line) + MAX_HALF_THICKNESS;
    let mut scene = Scene::of(m, sk.view, p, window, &look, sk.editing, &BTreeSet::new(), o.stair_corners, true, &mut Nearby::default());
    for l in sk.lines {
        scene.curve(&l.curve, p, window, None);
    }
    solve(scene, p, reach, from, square, o, true)
}

/// Measure each segment once. Its position in the scene breaks ties
/// exactly as a stable distance sort, including across the last place.
fn near_segments<T: Copy>(segments: &[(P2, P2, T)], p: P2, reach: f64) -> Vec<(P2, P2, T)> {
    let mut order: Vec<_> = segments
        .iter()
        .enumerate()
        .filter_map(|(i, &(a, b, _))| {
            let d = geom::dist_to_segment(p, a, b);
            (d <= reach).then_some((d, i))
        })
        .collect();
    let by_distance = |a: &(f64, usize), b: &(f64, usize)| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1));
    if order.len() > MAX_NEAR {
        order.select_nth_unstable_by(MAX_NEAR, by_distance);
        order.truncate(MAX_NEAR);
    }
    order.sort_unstable_by(by_distance);
    order.into_iter().map(|(_, i)| segments[i]).collect()
}

/// The outlines of what the plan of `view` builds near `p`, as the plan draws them, added to `scene`: the faces of the walls
/// nearest it, and with `slabs` the edges of floors and ceilings too. A section has none of them.
#[allow(clippy::too_many_arguments)]
fn outlines(
    m: &Model,
    at: &Cut,
    p: P2,
    window: f64,
    look: &Look,
    editing: Option<Id>,
    avoid: &BTreeSet<Id>,
    slabs: bool,
    mut ids: BTreeSet<Id>,
    cached: &mut Nearby,
    scene: &mut Scene,
) {
    // A sketch takes every wall whose line is within `window`; a plan only those whose faces the cursor reaches.
    let reach = window - MAX_HALF_THICKNESS;
    if !at.plan {
        return;
    }
    let Cut { view, level, .. } = *at;
    let edge = |ring: &[P2]| geom::ring_edges(ring).map(|(a, b)| geom::dist_to_segment(p, a, b)).fold(f64::INFINITY, f64::min);
    let edges = |outline: &[P2], holes: &[Vec<P2>]| holes.iter().map(|h| edge(h)).fold(edge(outline), f64::min);
    if slabs {
        let lookup = m.lookup();
        ids.extend(lookup.other().filter(|id| matches!(m.elements.get(*id), Some(Element::Floor(_)))));
        ids.extend(lookup.rare("ceiling"));
    }
    let among = |elements: &mut dyn Iterator<Item = (&Id, &Element)>| -> Vec<(f64, Id)> {
        elements
            .filter(|(id, _)| look.shows(**id) && editing != Some(**id) && !avoid.contains(*id))
            .filter_map(|(id, e)| match e {
                Element::Wall(w) => {
                    let d = w.axis().distance(p, 0.0);
                    let within = if slabs { d <= window } else { d - m.thickness(w) / 2.0 <= reach };
                    (within && m.cut_by(w, view)).then_some((d, *id))
                }
                // Near an edge of its outline or of any opening: a big slab's hole in its middle is far from its outer edge.
                Element::Floor(f) if slabs && f.level == level => Some((edges(&f.boundary, &f.openings), *id)),
                Element::Ceiling(c) if slabs && c.level == level => Some((edges(&c.boundary, &c.openings), *id)),
                _ => None,
            })
            .filter(|(d, _)| *d <= window)
            .collect()
    };
    let mut near = among(&mut ids.iter().filter_map(|id| Some((id, m.elements.get(*id)?))));
    // Its twin, which tests hold it to: every element.
    #[cfg(any(test, feature = "oracles"))]
    if crate::oracles::held() {
        assert_eq!(near, among(&mut m.elements.iter()), "the outlines near {p:?} from the lookup aren't every element's");
    }
    near.sort_by(|a, b| a.0.total_cmp(&b.0));
    near.truncate(MAX_OUTLINES);
    for (_, id) in near {
        #[cfg(any(test, feature = "oracles"))]
        BUILT.with(|n| n.set(n.get() + 1));
        match m.elements.get(id) {
            Some(Element::Wall(_)) => {
                // Its joins from the lookup's tiles and heights, as the plan finds them: not an index made of every element.
                let ring = cached.wall(m, id);
                if slabs {
                    scene.polyline(ring, true, Some(id));
                } else {
                    // In a plan its corners and faces, not their middles: a mitred end's middle is the wall's own end.
                    scene.points.extend(ring.iter().map(|q| (*q, Kind::Endpoint, Some(id))));
                    scene.lines.extend(geom::ring_edges(ring).map(|(a, b)| (a, b, Some(id))));
                }
            }
            Some(Element::Floor(Floor { boundary, openings, .. }) | Element::Ceiling(Ceiling { boundary, openings, .. })) => {
                scene.polyline(boundary, true, Some(id));
                for hole in openings {
                    scene.polyline(hole, true, Some(id));
                }
            }
            _ => {}
        }
    }
}

fn solve(mut scene: Scene, p: P2, reach: Reach, from: &[P2], square: bool, o: &Snaps, nearest_lines: bool) -> Found {
    let last = from.last().copied();
    let mut p = p;
    // The coordinate a square step pinned to the last point's: y if it runs along x.
    let mut pinned = None;
    if square && let Some(f) = last {
        let (at, along_x) = orthogonal_step(f, p);
        p = at;
        pinned = Some((along_x, if along_x { f.1 } else { f.0 }));
    }
    // A wall face `Tab` chose holds the pick while the pointer stays on that wall, even at its ends where an end would
    // otherwise win: a Tab that moved nothing you can see would be a Tab you cannot follow.
    if o.nearest
        && o.preferred_face.is_some()
        && let Some(found) = wall_face_snap(&scene, o.preferred_face, p, reach.line)
    {
        return found;
    }
    let by_distance = |a: &P2, b: &P2| a.dist(p).total_cmp(&b.dist(p));
    let mut near = near_segments(&scene.lines, p, reach.point);
    let chords = near_segments(&scene.chords, p, reach.point);

    // What the plan has here: its ends, middles and centres, the points picked so far, crossings.
    let wanted = |k: Kind| match k {
        Kind::Endpoint => o.endpoint,
        Kind::Midpoint => o.midpoint,
        Kind::Centre => o.centre,
        Kind::Quadrant => o.quadrant,
        Kind::Anchor => o.annotation,
        _ => true,
    };
    // A chord is its curve's element's.
    let chord_of = |k: usize| scene.curves.get(k).and_then(|(_, of)| *of);
    let mut points = std::mem::take(&mut scene.points);
    points.retain(|(_, k, _)| wanted(*k));
    if o.endpoint {
        points.extend(from.iter().map(|q| (*q, Kind::Endpoint, None)));
    }
    if o.intersection {
        points.extend(crossings(&near).into_iter().map(|(q, of)| (q, Kind::Intersection, of)));
        let on = |q: P2, a: P2, b: P2| geom::dist_to_segment(q, a, b) <= TOL;
        for (i, &(a, b, k)) in chords.iter().enumerate() {
            let others =
                near.iter().map(|&(c, d, _)| (c, d)).chain(chords.iter().skip(i + 1).filter(|x| x.2 != k).map(|&(c, d, _)| (c, d)));
            for (c, d) in others {
                if let Some(q) = geom::line_intersection(a, b, c, d)
                    && on(q, a, b)
                    && on(q, c, d)
                {
                    points.push((q, Kind::Intersection, chord_of(k)));
                }
            }
        }
    }
    near.extend(chords.iter().map(|&(a, b, k)| (a, b, chord_of(k))));
    if o.tangent
        && let Some(l) = last
    {
        points.extend(tangents(&scene.curves, l).into_iter().map(|(q, of)| (micron(q), Kind::Tangent, of)));
    }
    let hit = points
        .into_iter()
        .filter(|(q, _, _)| q.dist(p) <= reach.point)
        .min_by(|a, b| by_distance(&a.0, &b.0).then(rank(a.1).cmp(&rank(b.1))));
    if let Some((at, kind, source)) = hit {
        return Found { at, kind, guide: None, source, face: None };
    }
    // Else a scan's point where the cut plane cuts it.
    if o.cloud
        && let Some((m, level, look)) = scene.cloud
        && let Some(at) = cloud_point(m, level, p, reach.point, look)
    {
        return Found { at: micron(at), kind: Kind::Point, guide: None, source: None, face: None };
    }

    // The foot of the perpendicular from the last point.
    if o.perpendicular
        && let Some(l) = last
    {
        let foot = near
            .iter()
            .filter_map(|&(a, b, of)| {
                let (len, u) = ((b - a).length(), (b - a).unit());
                let t = (l - a).dot(u);
                (len > 0.0 && (0.0..=len).contains(&t)).then(|| (a + u * t, of))
            })
            .filter(|(f, _)| f.dist(p) <= reach.point && f.dist(l) > STEP)
            .min_by(|x, y| by_distance(&x.0, &y.0));
        if let Some((f, source)) = foot {
            let guide = Guide { from: l, angle: bearing(f - l), corner: corner_on(from, f - l) };
            return Found { at: micron(f), kind: Kind::Perpendicular, guide: Some(guide), source, face: None };
        }
    }

    let angle = angle_step(&near, p, reach, from, o);
    // Shift's step is asked for, so it may take the pick from the geometry under the pointer; a passive 15° step may not.
    if square && let Some(found) = angle {
        return found;
    }
    // A passive step that crosses a wall or a line is an exact intersection, which outranks the face under it; its bare
    // angle does not, and waits below the geometry.
    if let Some(found) = angle.filter(|f| f.kind == Kind::Intersection) {
        return found;
    }

    if nearest_lines && o.nearest {
        let nearest = scene
            .lines
            .iter()
            .filter_map(|&(a, b, of)| {
                let d = b - a;
                let length = d.dot(d);
                (length > 0.0).then(|| (a + d * ((p - a).dot(d) / length).clamp(0.0, 1.0), of))
            })
            .chain(scene.curves.iter().map(|(c, of)| {
                let (t, _) = c.nearest(p);
                (c.at(t), *of)
            }))
            .filter(|(q, _)| q.dist(p) <= reach.line)
            .min_by(|x, y| by_distance(&x.0, &y.0));
        if let Some((at, source)) = nearest {
            return Found { at: micron(at), kind: Kind::Nearest, guide: None, source, face: None };
        }
    }

    // A wall is three references — its exterior face, its centre line and its interior face — and the pointer takes the
    // nearest of them.
    if o.nearest
        && let Some(found) = wall_face_snap(&scene, None, p, reach.line)
    {
        return found;
    }
    // A line: the point of it nearest the cursor.
    if o.nearest {
        let on = scene
            .curves
            .iter()
            .map(|(c, of)| (c, c.nearest(p), *of))
            .filter(|(_, (_, d), _)| *d <= reach.line)
            .min_by(|x, y| x.1.1.total_cmp(&y.1.1));
        if let Some((c, (t, _), source)) = on {
            return Found { at: micron(c.at(t)), kind: Kind::Nearest, guide: None, source, face: None };
        }
    }
    // A passive angle step comes after the geometry under the pointer: a wall's face or a line wins while the pointer is
    // on it, and the step only takes a free point.
    if let Some(found) = angle {
        return found;
    }
    // Rounded, but not off the line a square step keeps to.
    let mut at = round(p);
    match pinned {
        Some((true, y)) => at.1 = y,
        Some((false, x)) => at.0 = x,
        None => {}
    }
    Found { at, kind: Kind::Free, guide: None, source: None, face: None }
}

/// A guide through the last point at the angle the cursor is nearest, if `Snaps::angle` names steps and the cursor is
/// within `TOLERANCE` of one: the point where that ray crosses a line near the cursor, else the nearest 10 mm along it.
fn angle_step(near: &[(P2, P2, Option<Id>)], p: P2, reach: Reach, from: &[P2], o: &Snaps) -> Option<Found> {
    let l = from.last().copied()?;
    if !(1.0..=180.0).contains(&o.angle) || p.dist(l) <= 2.0 * STEP {
        return None;
    }
    let d = p - l;
    let tolerance = TOLERANCE.min(0.4 * o.angle);
    let best = rays(from, o.angle)
        .into_iter()
        .map(|a| {
            let u = P2(a.to_radians().cos(), a.to_radians().sin());
            (a, u, u.dot(d), u.cross(d).abs())
        })
        .filter(|(_, _, along, perp)| *along > 0.0 && *perp <= reach.line && (perp / along).atan().to_degrees() <= tolerance)
        .min_by(|x, y| x.3.total_cmp(&y.3));
    let (angle, u, along, _) = best?;
    let guide = Some(Guide { from: l, angle, corner: corner_on(from, u) });
    // Where it crosses a wall or a grid near the cursor.
    let cross = near
        .iter()
        .filter_map(|&(a, b, of)| Some((ray_hit(l, u, a, b)?, of)))
        .filter(|(q, _)| q.dist(p) <= reach.point)
        .min_by(|x, y| x.0.dist(p).total_cmp(&y.0.dist(p)));
    // Else the grid point that lies on it, if one does, else as long as the nearest 10 mm.
    let grid = round(p);
    let on_grid = u.cross(grid - l).abs() <= 1e-3 && u.dot(grid - l) > 0.0;
    Some(match cross {
        Some((q, source)) if o.intersection => Found { at: micron(q), kind: Kind::Intersection, guide, source, face: None },
        _ if on_grid => Found { at: grid, kind: Kind::Angle, guide, source: None, face: None },
        _ => Found { at: micron(l + u * ((along / STEP).round().max(1.0) * STEP)), kind: Kind::Angle, guide, source: None, face: None },
    })
}

/// Where a pick lands on a wall: its exterior face, its centre line or its interior face — `chosen` when `Tab` named one,
/// else the one nearest the pointer — with the point rounded along it as a pick is. `None` when the pointer is off every
/// wall: `reach` is how far outside a wall's body it still takes the pick. An arc has no reference faces, so it lends only
/// its centre line.
fn wall_face_snap(scene: &Scene, chosen: Option<(Id, Face)>, p: P2, reach: f64) -> Option<Found> {
    let band = |w: &(Axis, f64, f64, Id)| w.0.distance(p, 0.0) - w.2 / 2.0;
    let (a, ext, t, id) = scene.walls.iter().filter(|w| band(w) <= reach).min_by(|x, y| band(x).total_cmp(&band(y)))?;
    // `Tab`'s choice holds while its wall is the one under the pointer: on the wall beside it, the nearest line wins again.
    let chosen = chosen.filter(|(want, _)| want == id);
    let (face, off) = match (chosen, a.centre()) {
        // An arc's faces are arcs: its centre line is the only reference it lends.
        (_, Some(_)) => (Face::Centre, 0.0),
        (Some((_, face)), None) => (face, wall_face_offset(*ext, *t, face)),
        (None, None) => nearest_face(*a, *ext, *t, p),
    };
    let s = (a.project(p).0 / STEP).round() * STEP;
    Some(Found { at: micron(a.at(s, off)), kind: Kind::Nearest, guide: None, source: Some(*id), face: Some(face) })
}

/// How far a wall's `face` stands from its location line: its exterior face on the left, its interior face a thickness to
/// the right, its centre line between them.
fn wall_face_offset(ext: f64, t: f64, face: Face) -> f64 {
    match face {
        Face::Left => ext,
        Face::Right => ext - t,
        _ => ext - t / 2.0,
    }
}

/// Which of `wall`'s three lines passes nearest `p`, with the offset of that line: the centre line first on a tie, so a
/// wall whose faces cannot be told apart still takes the middle.
fn nearest_face(wall: Axis, ext: f64, t: f64, p: P2) -> (Face, f64) {
    let middle = wall_face_offset(ext, t, Face::Centre);
    let mut best = (Face::Centre, middle, wall.distance(p, middle));
    for face in [Face::Left, Face::Right] {
        let off = wall_face_offset(ext, t, face);
        let d = wall.distance(p, off);
        if d < best.2 {
            best = (face, off, d);
        }
    }
    (best.0, best.1)
}

/// A length, its parts and its angle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Ruler {
    pub length: f64,
    pub dx: f64,
    pub dy: f64,
    /// Degrees from east, counter-clockwise, in [0, 360).
    pub angle: f64,
}

/// What a ruler laid from `a` to `b` reads.
pub fn ruler(a: P2, b: P2) -> Ruler {
    let d = b - a;
    Ruler { length: d.length(), dx: d.0, dy: d.1, angle: bearing(d) }
}

/// How far apart a ruler's graduations lie, mm, at `px_per_mm`: 1, 2 or 5 times a power of ten,
/// at least 10 px apart.
pub fn graduation(px_per_mm: f64) -> f64 {
    if !(px_per_mm.is_finite() && px_per_mm > 0.0) {
        return 100.0;
    }
    let least = 10.0 / px_per_mm;
    let decade = 10f64.powi(least.log10().floor() as i32);
    [1.0, 2.0, 5.0, 10.0].into_iter().map(|k| k * decade).find(|g| *g >= least * (1.0 - 1e-9)).unwrap_or(10.0 * decade)
}

#[cfg(test)]
mod tests {
    use super::*;

    const REACH: Reach = Reach { point: 100.0, line: 60.0 };

    #[test]
    fn snap_visibility_keeps_hidden_elements_out_of_both_picks_without_applying_divider_ink() {
        use crate::graphic_overrides::{Combination, Criterion, Rule, Test};
        use crate::graphics::{Override, graphics_mut};
        use crate::model::Grid;
        let mut m = Model::new("Site");
        let view = 100000;
        let level = m.guid(view);
        let mut grid =
            |name: &str, x| m.insert(Element::Grid(Grid { name: name.into(), start: P2(x, 0.), end: P2(x, 3500.), ..Default::default() }));
        let a = grid("A", 0.);
        let b = grid("B", 50.);
        let hidden = m.guid(a);
        let g = graphics_mut(m.elements.get_mut(view).unwrap()).unwrap();
        g.elements.insert(hidden, Override { hidden: true, ..Default::default() });
        let book = &mut m.project_layers.overrides;
        book.assigned.insert(level, 1);
        book.catalogue.combinations.insert(1, Combination { name: "Elevation".into(), rules: vec![1], source: None });
        book.catalogue.rules.insert(
            1,
            Rule {
                name: "Grid lines".into(),
                criteria: vec![Criterion { test: Test::Category("grid".into()), exclude: false }],
                hide_dividers: true,
                ..Default::default()
            },
        );
        let visible = Look::visibility(&m, view);
        let full = Look::of(&m, view);
        assert!(full.no_dividers.contains(&b));
        assert!(visible.no_dividers.is_empty());
        assert!(!visible.shows(a) && visible.shows(b));
        assert!(m.elements.keys().all(|&id| visible.shows(id) == full.shows(id)));
        let o = Snaps::only(Kind::Endpoint);
        let p = P2(1., 0.);
        assert_eq!(snap(&m, view, p, REACH, &[], false, &o).source, Some(b));
        assert_eq!(in_sketch(&m, Sketch { view, lines: &[], editing: None }, p, REACH, &[], false, &o).source, Some(b));
        assert!(snap_without(&m, view, p, REACH, &[], false, &o, &[], &BTreeSet::from([b])).source.is_none());
    }

    #[test]
    fn snap_visibility_preserves_scene_order_for_equidistant_lines_and_chords() {
        let segments: Vec<_> = (0..MAX_NEAR + 20)
            .map(|i| {
                let x = if i == MAX_NEAR + 1 { 0. } else { 40. };
                (P2(x, -100.), P2(x, 100.), i)
            })
            .collect();
        let hits = near_segments(&segments, P2(0., 0.), REACH.point);
        assert_eq!(hits[0], segments[MAX_NEAR + 1]);
        assert_eq!(hits[1..], segments[..MAX_NEAR - 1]);
    }

    #[test]
    fn sketch_snaps_find_crossings_perpendiculars_and_nearest_points_and_obey_switches() {
        use crate::sketch::SketchLine;
        let m = Model::new("Snapping");
        let lines = [SketchLine::new(P2(1000.0, 1000.0), P2(5000.0, 1000.0)), SketchLine::new(P2(2000.0, 0.0), P2(2000.0, 4000.0))];
        let at = |p, from: &[P2], o: Snaps| in_sketch(&m, Sketch { view: 100000, lines: &lines, editing: None }, p, REACH, from, false, &o);
        let f = at(P2(2030.0, 1020.0), &[], Snaps::default());
        assert_eq!((f.kind, f.at), (Kind::Intersection, P2(2000.0, 1000.0)));
        let f = at(P2(3530.0, 1020.0), &[P2(3500.0, 3000.0)], Snaps::default());
        assert_eq!((f.kind, f.at), (Kind::Perpendicular, P2(3500.0, 1000.0)));
        let f = at(P2(3523.0, 1020.0), &[], Snaps::only(Kind::Nearest));
        assert_eq!((f.kind, f.at), (Kind::Nearest, P2(3523.0, 1000.0)));
        let f = at(P2(3523.0, 1023.0), &[], Snaps::none());
        assert_eq!((f.kind, f.at), (Kind::Free, P2(3520.0, 1020.0)));
    }

    #[test]
    fn region_sketch_curves_retain_centres_quadrants_tangents_and_exact_nearest_snaps() {
        use crate::sketch::SketchLine;
        let m = Model::new("Curved region");
        let lines = [SketchLine::from(Curve::Circle { centre: P2(0.0, 0.0), radius: 1000.0 })];
        let at = |p, from: &[P2], o: Snaps| in_sketch(&m, Sketch { view: 100000, lines: &lines, editing: None }, p, REACH, from, false, &o);
        let f = at(P2(20.0, 30.0), &[], Snaps::default());
        assert_eq!((f.kind, f.at), (Kind::Centre, P2(0.0, 0.0)));
        let f = at(P2(20.0, 1040.0), &[], Snaps::only(Kind::Quadrant));
        assert_eq!((f.kind, f.at), (Kind::Quadrant, P2(0.0, 1000.0)));
        let f = at(P2(500.0, 880.0), &[P2(2000.0, 0.0)], Snaps::only(Kind::Tangent));
        assert_eq!(f.kind, Kind::Tangent);
        assert!(f.at.dist(P2(500.0, 866.025)) < 0.01);
        let f = at(P2(707.0, -700.0), &[], Snaps::only(Kind::Nearest));
        assert_eq!(f.kind, Kind::Nearest);
        assert!((f.at.length() - 1000.0).abs() < 0.01);
        assert_eq!(at(P2(20.0, 30.0), &[], Snaps::none()).kind, Kind::Free);
    }

    #[test]
    fn every_step_of_an_angle_gets_its_guides_round_to_the_last() {
        let from = [P2(0.0, 0.0)];
        // 7° doesn't go into 360°: the last guide is at 357°, and 170° has one at 340°.
        assert_eq!(rays(&from, 7.0).last(), Some(&357.0));
        assert_eq!(rays(&from, 170.0), [0.0, 170.0, 340.0]);
        assert_eq!(rays(&from, 15.0).len(), 24);
        assert_eq!(rays(&from, 90.0), [0.0, 90.0, 180.0, 270.0]);
    }

    #[test]
    fn the_ruler_reads_length_parts_and_angle_and_its_graduations_are_round() {
        let r = ruler(P2(0.0, 0.0), P2(3000.0, 4000.0));
        assert_eq!((r.length, r.dx, r.dy), (5000.0, 3000.0, 4000.0));
        assert!((r.angle - 53.130102354).abs() < 1e-6);
        assert_eq!(ruler(P2(0.0, 0.0), P2(-1000.0, 0.0)).angle, 180.0);
        assert_eq!(ruler(P2(0.0, 0.0), P2(0.0, -1000.0)).angle, 270.0);
        assert_eq!(ruler(P2(5.0, 5.0), P2(5.0, 5.0)).angle, 0.0);
        // 1, 2 or 5 times a power of ten, at least 10 px apart.
        assert_eq!(
            [graduation(1.0), graduation(0.5), graduation(0.1), graduation(0.02), graduation(0.004)],
            [10.0, 20.0, 100.0, 500.0, 5000.0]
        );
        assert_eq!(graduation(0.0), 100.0);
        assert_eq!(graduation(f64::NAN), 100.0);
    }

    #[test]
    fn a_polylines_middles_are_each_segments() {
        use crate::sketch::SketchLine;
        let m = Model::new("Box");
        let lines = [SketchLine::from(Curve::Poly {
            points: vec![P2(0.0, 0.0), P2(4000.0, 0.0), P2(4000.0, 3000.0), P2(0.0, 3000.0)],
            arcs: Vec::new(),
            closed: true,
        })];
        let at = |p: P2| {
            in_sketch(&m, Sketch { view: 100000, lines: &lines, editing: None }, p, REACH, &[], false, &Snaps::only(Kind::Midpoint))
        };
        for (near, middle) in
            [(P2(2030.0, 20.0), P2(2000.0, 0.0)), (P2(4020.0, 1530.0), P2(4000.0, 1500.0)), (P2(2020.0, 3030.0), P2(2000.0, 3000.0))]
        {
            let f = at(near);
            assert_eq!((f.kind, f.at), (Kind::Midpoint, middle), "{f:?}");
        }
    }

    #[test]
    fn the_nearest_chords_are_the_ones_tried_when_there_are_too_many_near() {
        use crate::sketch::SketchLine;
        let m = Model::new("Many");
        // A line of a hundred 10 mm chords, and one across it at 950: more chords near the cursor than are tried.
        let line = Curve::Poly { points: (0..=100).map(|i| P2(f64::from(i) * 10.0, 0.0)).collect(), arcs: Vec::new(), closed: false };
        let lines = [SketchLine::from(line), SketchLine::new(P2(955.0, -500.0), P2(955.0, 500.0))];
        let reach = Reach { point: 800.0, line: 60.0 };
        let f = in_sketch(
            &m,
            Sketch { view: 100000, lines: &lines, editing: None },
            P2(958.0, 4.0),
            reach,
            &[],
            false,
            &Snaps::only(Kind::Intersection),
        );
        assert_eq!((f.kind, f.at), (Kind::Intersection, P2(955.0, 0.0)), "{f:?}");
    }
}
