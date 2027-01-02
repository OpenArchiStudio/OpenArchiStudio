//! Wall geometry. A wall's location line runs from its start to its end, straight or an arc; its
//! faces and its layers' boundaries lie across it where its type and its location line put them,
//! the exterior side to its left. Where walls meet, end to end at any angle or one ending on
//! another, their faces meet in corners: each end's cap. Caps and faces make the outline plans
//! fill, 3D and sections cut, and IFC sweeps. A wall's top may follow a roof or a floor above it,
//! its base one below: the lowest of their planes, which is a pitched roof's surface.

use crate::curves::Curve;
use crate::geom;
use crate::geom::P2;
use crate::model::Element;
use crate::model::Function;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Layer;
use crate::model::Location;
use crate::model::Model;
use crate::model::Opening;
use crate::model::TOL;
use crate::model::Wall;
pub use columns::ColumnContacts;
pub use index::Index;
pub use index::RunsNear;
pub use index::reach;
pub use openarchistudio_parametric::walls::*;

pub mod columns;

pub mod compound;

pub mod index;

mod lap;

mod overlap;

pub mod profile;

mod profile_head;
pub use profile_head::covers_profile_head;

mod returns;

pub mod run_on;

pub mod slab_layers;

pub mod slant;

mod splay;

mod spring;

mod top_cuts;
pub use top_cuts::check as check_top_cuts;

impl Wall {
    /// A detached profile can retain a short location line without a
    /// sweep. Extending the same axis restores the section automatically.
    pub fn axis_only(&self) -> bool {
        !self.join && !self.room_bounding && self.start.dist(self.end) <= TOL
    }

    pub fn axis(&self) -> Axis {
        Axis::new(self.start, self.end, self.arc)
    }

    /// The identified corner in project coordinates, before any winding
    /// change made when constructing the solid.
    pub fn plan_vertex(&self, key: u32) -> Option<P2> {
        let i = self.plan_vertex_keys.iter().position(|&k| key != 0 && k == key)?;
        let p = self.plan_profile.get(i)?;
        let d = self.end - self.start;
        Some(self.start + d * p.0 + d.unit().perp() * p.1)
    }

    pub(crate) fn opening_step(&self, offset: f64) -> Option<(f64, f64)> {
        let depth = self.opening_depth?;
        if self.location != Location::Centre || self.arc != 0. || self.slant != 0. {
            return None;
        }
        stepped_opening(&self.plan_profile, self.start.dist(self.end), offset, depth)
    }
}

/// A polygonal host has a reference section centred on its axis. When one
/// face steps and the other continues, return the depth and centre at this
/// insert. The importer and live placement must use the same section.
pub fn stepped_opening(profile: &[P2], length: f64, offset: f64, reference: f64) -> Option<(f64, f64)> {
    const EPS: f64 = 0.001; // mm, including roundoff of the station and face coordinates
    if !(3..=crate::model::MAX_POINTS).contains(&profile.len()) || !(length > EPS && reference > 0. && reference <= 1e6) {
        return None;
    }
    let mut hits = [0.; 2];
    let mut next = hits.iter_mut();
    for (a, b) in geom::ring_edges(profile) {
        let x = a.0 * length - offset;
        let y = b.0 * length - offset;
        if x.abs() <= EPS {
            return None; // on a vertex, possibly along a return
        }
        if (x > 0.) != (y > 0.) {
            if (a.1 - b.1).abs() > EPS {
                return None; // tapered
            }
            *next.next()? = a.1 + (b.1 - a.1) * (x / (x - y));
        }
    }
    if next.next().is_some() {
        return None;
    }
    let (lo, hi) = (hits[0].min(hits[1]), hits[0].max(hits[1]));
    let depth = hi - lo;
    if !(0.1 < depth && depth <= 1e6) || (reference - depth).abs() <= EPS {
        return None;
    }
    // Either side can be the common one after reversing the axis. Insist
    // on a return joining the two depths, so a uniformly inset reference
    // alone never changes a deliberately chosen opening depth.
    let half = reference / 2.;
    let (old, new) = if (hi - half).abs() <= EPS {
        (-half, lo)
    } else if (lo + half).abs() <= EPS {
        (half, hi)
    } else {
        return None;
    };
    let step = geom::ring_edges(profile).any(|(a, b)| {
        (a.0 - b.0).abs() * length <= EPS
            && ((a.1 - old).abs() <= EPS && (b.1 - new).abs() <= EPS || (b.1 - old).abs() <= EPS && (a.1 - new).abs() <= EPS)
    });
    step.then_some((depth, (lo + hi) / 2.))
}

impl Model {
    /// Host thickness for an insert, in mm at its current station.
    pub fn opening_depth_at(&self, w: &Wall, offset: f64) -> f64 {
        w.opening_step(offset).map_or_else(|| self.thickness(w), |(depth, _)| depth)
    }
}

/// How far from the exterior face of a wall of `thickness` with `layers` its location line `loc`
/// lies. The core runs from the first structure layer to the last; without one, it's all of it.
pub fn depth(thickness: f64, layers: &[Layer], loc: Location) -> f64 {
    let mut core: Option<(f64, f64)> = None;
    let mut at = 0.0;
    for l in layers {
        if l.function == Function::Structure {
            core = Some((core.map_or(at, |c| c.0), at + l.thickness));
        }
        at += l.thickness;
    }
    let (c0, c1) = core.unwrap_or((0.0, thickness));
    match loc {
        Location::Centre => thickness / 2.0,
        Location::CoreCentre => (c0 + c1) / 2.0,
        Location::ExteriorFinish => 0.0,
        Location::InteriorFinish => thickness,
        Location::ExteriorCore => c0,
        Location::InteriorCore => c1,
    }
}

/// Where a wall's faces and its layers' boundaries lie: mm to the left of its location line, from
/// its exterior face to its interior one.
pub fn boundaries(m: &Model, w: &Wall) -> Vec<f64> {
    let Some(t) = m.types.wall.get(&w.type_name) else { return vec![0.0, 0.0] };
    let ext = depth(t.thickness, &t.layers, w.location) + w.reference_offset;
    let mut out = vec![ext];
    let mut at = ext;
    for l in &t.layers {
        at -= l.thickness;
        out.push(at);
    }
    if t.layers.is_empty() {
        out.push(ext - t.thickness);
    }
    out
}

/// A wall's exterior and interior faces: how far to the left of its location line they lie.
pub fn faces(m: &Model, w: &Wall) -> (f64, f64) {
    let t = m.thickness(w);
    let ext = m.types.wall.get(&w.type_name).map_or(t / 2.0, |ty| depth(t, &ty.layers, w.location)) + w.reference_offset;
    (ext, ext - t)
}

/// Farther up or down than anything stands, mm: the open end of a band of height.
const FAR: f64 = 1.0e12;

/// The most a wall's faces may lean from upright, either way, degrees.
pub const MAX_SLANT: f64 = 60.0;

/// How far wall `w`'s faces have moved to its left at height `z`, leaning `slant` degrees about its location line at its base.
pub fn lean(m: &Model, w: &Wall, z: f64) -> f64 {
    if w.slant == 0.0 || !w.slant.is_finite() {
        return 0.0;
    }
    (z - m.own_base(w)) * w.slant.clamp(-MAX_SLANT, MAX_SLANT).to_radians().tan()
}

/// [`faces`] at height `z`: a slanted wall's moved over as it leans, and as much wider across in plan as a slope across it
/// is longer than the thickness. Without a height, or upright, its faces.
pub fn faces_at(m: &Model, w: &Wall, z: Option<f64>) -> (f64, f64) {
    let (ext, int) = faces(m, w);
    match z {
        Some(z) if w.slant != 0.0 && w.slant.is_finite() => {
            let wide = 1.0 / w.slant.clamp(-MAX_SLANT, MAX_SLANT).to_radians().cos();
            // Only the thickness widens. The line's offset is a plan distance.
            let d = lean(m, w, z) + w.reference_offset * (1. - wide);
            (ext * wide + d, int * wide + d)
        }
        _ => (ext, int),
    }
}

/// How far to the left of its location line a wall's centre line lies.
pub fn centre(m: &Model, w: &Wall) -> f64 {
    let (ext, int) = faces(m, w);
    (ext + int) / 2.0
}

/// A wall's face across its thickness: its location line, a finish face or a core face. The exterior side is the
/// one to its left, as [`faces`] says; `Centre` is the line half way through the wall.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Face {
    /// The line half way through the wall ([`centre`]).
    #[default]
    Centre,
    /// The finish on the left side.
    ExteriorFinish,
    /// The finish on the right side.
    InteriorFinish,
    /// The structural core's face on the left side.
    ExteriorCore,
    /// The structural core's face on the right side.
    InteriorCore,
}

impl Face {
    /// Every face, as a command or a window names one.
    pub const ALL: [Face; 5] = [Face::Centre, Face::ExteriorFinish, Face::InteriorFinish, Face::ExteriorCore, Face::InteriorCore];

    /// Its name in a command: `centre`, `exterior-finish`, `interior-finish`, `exterior-core`, `interior-core`.
    pub fn named(self) -> &'static str {
        match self {
            Face::Centre => "centre",
            Face::ExteriorFinish => "exterior-finish",
            Face::InteriorFinish => "interior-finish",
            Face::ExteriorCore => "exterior-core",
            Face::InteriorCore => "interior-core",
        }
    }

    /// The face `s` names (also `center`), if it names one.
    pub fn parse(s: &str) -> Option<Face> {
        Some(match s {
            "centre" | "center" => Face::Centre,
            "exterior-finish" => Face::ExteriorFinish,
            "interior-finish" => Face::InteriorFinish,
            "exterior-core" => Face::ExteriorCore,
            "interior-core" => Face::InteriorCore,
            _ => return None,
        })
    }

    /// Whether it is a core face rather than a finish one.
    pub fn is_core(self) -> bool {
        matches!(self, Face::ExteriorCore | Face::InteriorCore)
    }

    /// The same face on the other side of the wall: a finish on its finish, a core on its core. The centre line has
    /// no other side.
    pub fn flipped(self) -> Face {
        match self {
            Face::ExteriorFinish => Face::InteriorFinish,
            Face::InteriorFinish => Face::ExteriorFinish,
            Face::ExteriorCore => Face::InteriorCore,
            Face::InteriorCore => Face::ExteriorCore,
            Face::Centre => Face::Centre,
        }
    }

    /// The face on the same side that is the core's, or the finish's.
    pub fn with_core(self, core: bool) -> Face {
        match (self, core) {
            (Face::ExteriorFinish | Face::ExteriorCore, true) => Face::ExteriorCore,
            (Face::ExteriorFinish | Face::ExteriorCore, false) => Face::ExteriorFinish,
            (Face::InteriorFinish | Face::InteriorCore, true) => Face::InteriorCore,
            (Face::InteriorFinish | Face::InteriorCore, false) => Face::InteriorFinish,
            (Face::Centre, _) => Face::Centre,
        }
    }

    /// Which way, left of the location line, the line `off` mm away from this face lies: outward from the wall for a
    /// finish or a core face, and to the left for the centre line.
    fn away(self, off: f64) -> f64 {
        match self {
            Face::InteriorFinish | Face::InteriorCore => -off,
            Face::Centre | Face::ExteriorFinish | Face::ExteriorCore => off,
        }
    }
}

/// The faces of a wall's structural core: how far to the left of its location line the core's exterior and interior
/// faces lie; none for a wall type with no structural layer.
pub fn core_faces(m: &Model, w: &Wall) -> Option<(f64, f64)> {
    let t = m.types.wall.get(&w.type_name)?;
    let mut core: Option<(f64, f64)> = None;
    let mut at = 0.0;
    for l in &t.layers {
        if l.function == Function::Structure {
            core = Some((core.map_or(at, |c| c.0), at + l.thickness));
        }
        at += l.thickness;
    }
    let (c0, c1) = core?;
    let ext = depth(t.thickness, &t.layers, w.location) + w.reference_offset;
    Some((ext - c0, ext - c1))
}

/// How far to the left of a wall's location line a face lies; none for a core face of a wall that has no core.
pub fn face_offset(m: &Model, w: &Wall, face: Face) -> Option<f64> {
    match face {
        Face::Centre => Some(centre(m, w)),
        Face::ExteriorFinish => Some(faces(m, w).0),
        Face::InteriorFinish => Some(faces(m, w).1),
        Face::ExteriorCore => core_faces(m, w).map(|c| c.0),
        Face::InteriorCore => core_faces(m, w).map(|c| c.1),
    }
}

/// The line of a wall's face, out `offset` mm from it, cut at both ends where the wall's cap meets it: the line a
/// boundary picked on a wall lies on. A core face of a wall with no core falls back to its finish face. None for a
/// wall that isn't there or a line with no length.
pub fn face_line(m: &Model, id: Id, face: Face, offset: f64) -> Option<Curve> {
    face_line_in(m, id, face, offset, None)
}

/// [`face_line`], its joins found through `index` when there is one.
pub(crate) fn face_line_in(m: &Model, id: Id, face: Face, offset: f64, index: Option<&Index>) -> Option<Curve> {
    let w = m.wall(id)?;
    let base = face_offset(m, w, face).or_else(|| match face {
        Face::ExteriorCore => face_offset(m, w, Face::ExteriorFinish),
        Face::InteriorCore => face_offset(m, w, Face::InteriorFinish),
        _ => None,
    })?;
    let at = base + face.away(offset);
    let axis = w.axis();
    // A face that is one of the layers' boundaries keeps the corner a compound type shares; any other line is cut
    // where the wall's cap crosses it.
    if let Some(k) = boundaries(m, w).iter().position(|o| (*o - at).abs() <= 1e-9) {
        let line = layer_geometry(m, id, index).lines.get(k).cloned()?;
        return curve_of(&axis, line, at);
    }
    let len = axis.length();
    let ends = [end_geometry(m, id, false, index, &|_| true, None), end_geometry(m, id, true, index, &|_| true, None)];
    let mut line = axis.points(0.0, len, at);
    if line.len() < 2 {
        return None;
    }
    for (i, end) in ends.iter().enumerate() {
        let last = line.len() - 1;
        line[if i == 0 { 0 } else { last }] = on_cap(&axis, &end.outline, i == 1, at);
    }
    curve_of(&axis, line, at)
}

/// `line` through the points of a face: an arc of a curved wall, else a straight line.
fn curve_of(axis: &Axis, line: Vec<P2>, off: f64) -> Option<Curve> {
    let (start, end) = (line.first().copied()?, line.last().copied()?);
    if axis.arc().is_some() && line.len() >= 2 {
        Some(Curve::arc_through(start, end, axis.at(axis.length() / 2.0, off)))
    } else {
        Some(Curve::line(start, end))
    }
}

/// Whether two walls overlap in height, so they join.
pub fn stacked(m: &Model, a: &Wall, b: &Wall) -> bool {
    m.base_z(a) < m.top_z(b) && m.base_z(b) < m.top_z(a)
}

/// Whether wall `id`'s start, or with `at_end` its end, is joined to another wall there: one whose body reaches the node
/// and overlaps it in height (see [`stacked`]). A wall refusing to join, a column's or a grid's meeting it, and nothing at
/// all, are no join.
pub fn joined_at(m: &Model, id: Id, at_end: bool, index: Option<&Index>) -> bool {
    let Some(w) = m.wall(id) else { return false };
    if !w.join {
        return false;
    }
    let (arms, _) = arms(m, id, at_end, index, &|_| true, true, None);
    arms.iter().any(|a| a.id != id)
}

/// The wall joined to wall `id` at its start, or with `at_end` its end, that runs square to it, if one does: what a
/// dimension made permanent there measures to, so that changing it moves that whole wall, not just its joined end.
pub fn joined_perpendicular(m: &Model, id: Id, at_end: bool) -> Option<Id> {
    joined_perpendicular_in(m, id, at_end, None)
}

/// [`joined_perpendicular`], its joins found through `index` when there is one.
pub(crate) fn joined_perpendicular_in(m: &Model, id: Id, at_end: bool, index: Option<&Index>) -> Option<Id> {
    let w = m.wall(id)?;
    if !w.join {
        return None;
    }
    let node = if at_end { w.end } else { w.start };
    let u = (w.end - w.start).unit();
    let near: Vec<Id> = match index {
        Some(index) => index.neighbours_at(id, node),
        None => {
            let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
            let at = ([node.0, node.1, node.0, node.1], m.base_z(w), m.top_z(w));
            m.lookup().walls_near_at(&[at], thickest + 1.0).into_iter().collect()
        }
    };
    near.into_iter()
        .filter_map(|other| Some((other, m.wall(other)?)))
        .filter(|(other, o)| *other != id && o.join && m.layers_join(index.map_or(0, |i| i.combination), id, *other) && stacked(m, w, o))
        .filter(|(_, o)| u.dot((o.end - o.start).unit()).abs() <= 0.05)
        // Its own end must meet this wall's end: a wall merely running near the free end is no join.
        .filter(|(_, o)| o.start.dist(node) <= TOL || o.end.dist(node) <= TOL)
        .map(|(other, _)| other)
        .min()
}

/// The other walls joined to wall `id` at its start (or `at_end`, its end), each once, and whether it ends there on the
/// side of one of them (a tee).
pub fn joined(m: &Model, id: Id, at_end: bool) -> (Vec<Id>, bool) {
    let (arms, through) = arms(m, id, at_end, None, &|_| true, true, None);
    let mut others: Vec<Id> = arms.iter().map(|a| a.id).filter(|o| *o != id).collect();
    others.sort_unstable();
    others.dedup();
    (others, through)
}

/// A wall where it leaves a node: the way it goes, and where its faces' lines and its centre line
/// are there (each running that way): the face on the counter-clockwise side of that way, the one
/// on the clockwise side, and which wall's end it is (`id`, `at_end`). A run's arm at its end is one too ([`crate::runs`]),
/// naming no wall: its `id` is 0, below every element's.
#[derive(Default)]
pub(crate) struct Arm {
    pub(crate) id: Id,
    pub(crate) at_end: bool,
    pub(crate) mine: bool,
    /// A side of a wall continuing past the junction, as opposed to a terminating arm.
    pub(crate) through: bool,
    pub(crate) way: P2,
    pub(crate) ccw: P2,
    pub(crate) cw: P2,
    pub(crate) centre: P2,
    pub(crate) thick: f64,
    /// Whether it is a slanted wall's: a join it takes part in is worked out the same way at every height.
    pub(crate) leans: bool,
    /// A curtain wall ending where a plain wall does: it doesn't mitre, the plain wall ends square against it.
    pub(crate) butts: bool,
}

fn along_arm(a: &Arm, b: &Arm) -> (f64, f64) {
    let d = |p: P2| (p - a.centre).dot(a.way);
    let (x, y) = (d(b.cw), d(b.ccw));
    (x.min(y), x.max(y))
}

/// Wall `w` leaving the node at its start, or with `at_end`, at its end.
/// At height `z`, a slanted wall's faces are where it has leant to there ([`faces_at`]); without one, at its base.
pub(crate) fn arm_at(m: &Model, id: Id, w: &Wall, at_end: bool, mine: bool, z: Option<f64>) -> Arm {
    let axis = w.axis();
    let (ext, int) = faces_at(m, w, z);
    let s = if at_end { axis.length() } else { 0.0 };
    let t = axis.tangent(s);
    // Leaving from its end, it goes back: its interior face is on the counter-clockwise side.
    let (way, ccw, cw) = if at_end { (t * -1.0, int, ext) } else { (t, ext, int) };
    Arm {
        id,
        at_end,
        mine,
        through: false,
        way,
        ccw: axis.at(s, ccw),
        cw: axis.at(s, cw),
        centre: axis.at(s, (ext + int) / 2.0),
        thick: ext - int,
        leans: w.slant != 0.0,
        butts: false,
    }
}

/// The line across wall `w` at its start (or `at_end`, its end), from its interior face to its exterior at its foot.
fn end_across(m: &Model, w: &Wall, at_end: bool) -> (P2, P2) {
    let ax = w.axis();
    let s = if at_end { ax.length() } else { 0.0 };
    let (ext, int) = faces(m, w);
    (ax.at(s, int), ax.at(s, ext))
}

/// Whether wall `w`'s start (or `at_end`, its end) and wall `o`'s (`o_end`) meet: their lines' ends together, or the lines
/// across their ends crossing. A wall put on another of its location lines moves its line across it, never its body: its
/// line's end leaves the other's, and the lines across their ends still cross where the two lines met. Of walls running on
/// from each other, the line across one's end lies on the other's.
pub fn ends_meet(m: &Model, w: &Wall, at_end: bool, o: &Wall, o_end: bool) -> bool {
    let (p, q) = (if at_end { w.end } else { w.start }, if o_end { o.end } else { o.start });
    if p.dist(q) <= TOL {
        return true;
    }
    let ((a0, a1), (b0, b1)) = (end_across(m, w, at_end), end_across(m, o, o_end));
    let on = |c: P2, (x, y): (P2, P2)| geom::dist_to_segment(c, x, y) <= TOL;
    match geom::line_intersection(a0, a1, b0, b1) {
        Some(c) => {
            if !on(c, (a0, a1)) || !on(c, (b0, b1)) {
                return false;
            }
            // At a T where the complete end fits on the other wall's
            // reference line, the two transverse faces can still touch.
            // Treat it as a through wall, not as a second corner.
            let tee = |point: P2, wall: &Wall, incoming: &Wall| {
                let ax = wall.axis();
                let (s, offset) = ax.station(point);
                offset.abs() < 0.01 && s.min(ax.length() - s) >= m.thickness(incoming) - 0.01
            };
            !(w.start.dist(w.end) > m.thickness(w)
                && o.start.dist(o.end) > m.thickness(o)
                && square_pair(m, w, o)
                && (tee(p, o, w) || tee(q, w, o)))
        }
        // Square to the same line: one running on from the other, the thinner's across within the thicker's.
        None => {
            let (tw, to) = (w.axis().tangent(if at_end { w.axis().length() } else { 0.0 }), {
                let ax = o.axis();
                ax.tangent(if o_end { ax.length() } else { 0.0 })
            });
            // Leaving the node opposite ways: one's end is the other's start, or both ends, or both starts.
            let (lw, lo) = (if at_end { tw * -1.0 } else { tw }, if o_end { to * -1.0 } else { to });
            lw.dot(lo) < 0.0 && (on((a0 + a1) * 0.5, (b0, b1)) || on((b0 + b1) * 0.5, (a0, a1)))
        }
    }
}

/// A short facing outside an existing mitre can put its boundary exactly
/// on the corner. Neither side of the main joint changes at the facing's
/// top or bottom. A real crossing, including one shifted into the wall,
/// must still take part at its own heights.
fn outside_the_corner(m: &Model, node: P2, arms: &[Arm]) -> bool {
    const EPS: f64 = 0.001;
    let mut ends = arms.iter().filter(|a| !a.through);
    let (Some(a), Some(b), None) = (ends.next(), ends.next(), ends.next()) else { return false };
    let (Some(w), Some(other)) = (m.wall(a.id), m.wall(b.id)) else { return false };
    if a.way.dot(b.way).abs() > 1e-8
        || w.type_name != other.type_name
        || w.location != other.location
        || !matches!(w.location, Location::InteriorFinish | Location::ExteriorFinish)
        || w.level != other.level
        || (m.own_base(w) - m.own_base(other)).abs() > EPS
        || (m.own_top(w) - m.own_top(other)).abs() > EPS
        || m.types.wall.get(&w.type_name).is_none_or(|t| t.wall_section.is_some() || t.curtain.is_some())
        || [(a, w), (b, other)].iter().any(|(arm, v)| {
            arm.butts
                || !v.join
                || v.takeoff_order.is_none()
                || v.reference_offset != 0.
                || v.arc != 0.
                || v.slant != 0.
                || !v.plan_profile.is_empty()
                || !v.profile.is_empty()
                || v.attach_top.is_some()
                || v.attach_base.is_some()
                || node.dist(if arm.at_end { v.end } else { v.start }) > EPS
        })
    {
        return false;
    }
    arms.iter().filter(|x| x.through).all(|x| {
        let Some(strip) = m.wall(x.id) else { return false };
        if strip.arc != 0.
            || strip.slant != 0.
            || strip.takeoff_order.is_none()
            || strip.reference_offset == 0.
            || !m.types.wall.get(&strip.type_name).is_some_and(|t| t.wall_section.is_some())
            || m.thickness(strip) >= m.thickness(w)
            || m.own_base(strip) <= m.own_base(w)
            || m.own_top(strip) >= m.own_top(w)
        {
            return false;
        }
        let n = (strip.end - strip.start).unit().perp();
        let d = n.dot(node - strip.start);
        let (outer, inner) = faces(m, strip);
        [(a, b), (b, a)].iter().any(|(arm, adjacent)| {
            if arm.way.dot(n).abs() > 1e-8 {
                return false;
            }
            let away = n.dot(arm.centre - node);
            away * adjacent.way.dot(n) > EPS && (((outer - d).abs() <= EPS && away > EPS) || ((inner - d).abs() <= EPS && away < -EPS))
        })
    })
}

/// The walls at wall `id`'s start (or `at_end`, its end), round the node counter-clockwise, its own
/// among them: those ending there, and a wall it ends on, both ways from where it does. Whether it
/// ends on one, too. With `physical`, respect Allow Join; plain-wall centre-line boundaries meet regardless.
/// At height `z`, slanted walls' faces are where they lean to there; without one, at their bases.
fn arms(
    m: &Model,
    id: Id,
    at_end: bool,
    index: Option<&Index>,
    keep: &impl Fn(&Wall) -> bool,
    physical: bool,
    z: Option<f64>,
) -> (Vec<Arm>, bool) {
    let Some(w) = m.wall(id) else { return (Vec::new(), false) };
    let node = if at_end { w.end } else { w.start };
    let mut arms = vec![arm_at(m, id, w, at_end, true, z)];
    // A wall standing in a curtain wall's cell joins nothing, and nothing it.
    if w.panel_of.is_some() {
        return (arms, false);
    }
    let mut through = false;
    // A wall that refuses to join meets nothing at this end: its own square end is its whole cap.
    if physical && !w.join {
        return (arms, false);
    }
    // A wall that refuses to join is no candidate for anyone either: neither side is mitred.
    let plain = crate::curtain::pattern(m, w).is_none();
    let joins = |o: &Wall| ((w.join && o.join) || (!physical && plain && crate::curtain::pattern(m, o).is_none())) && stacked(m, w, o);
    let butts = |o: &Wall| plain && crate::curtain::pattern(m, o).is_some();
    let candidates: Box<dyn Iterator<Item = (Id, &Wall)> + '_> = match index {
        Some(index) => Box::new(index.neighbours_at(id, node).into_iter().filter_map(|id| Some((id, m.wall(id)?)))),
        // The walls whose location lines come within the thickest wall's thickness of the node (those that end at it,
        // and those it ends on: the node within their thickness), of heights it overlaps (only those join it).
        None => {
            let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
            let at = ([node.0, node.1, node.0, node.1], m.base_z(w), m.top_z(w));
            let near = m.lookup().walls_near_at(&[at], w.reference_offset.abs() + thickest + 1.0);
            Box::new(near.into_iter().filter_map(|id| Some((id, m.wall(id)?))))
        }
    };
    // Where they meet is asked first: whether they overlap in height takes both walls' heights, under any roof or floor
    // they're attached to.
    for (other, o) in candidates {
        if other == id || !keep(o) || o.panel_of.is_some() || !m.layers_join(index.map_or(0, |i| i.combination), id, other) {
            continue;
        }
        if gable_over(m, w, o) {
            continue;
        }
        if ends_meet(m, w, at_end, o, false) {
            if joins(o) {
                arms.push(Arm { butts: butts(o), ..arm_at(m, other, o, false, false, z) });
            }
        } else if ends_meet(m, w, at_end, o, true) {
            if joins(o) {
                arms.push(Arm { butts: butts(o), ..arm_at(m, other, o, true, false, z) });
            }
        } else {
            // A wall it ends on: the node within its thickness, between its ends.
            // Whether it ends on the other is asked at their feet, so a slanted one leaning away from the node keeps the join all the
            // way up; its faces are where they have leant to.
            let ax = o.axis();
            let (s, across) = ax.project(node);
            let (foot_ext, foot_int) = faces(m, o);
            let (ext, int) = faces_at(m, o, z);
            if s > TOL
                && s < ax.length() - TOL
                && (foot_int - TOL..=foot_ext + TOL).contains(&across)
                && ax.distance(node, across) <= TOL
                && joins(o)
            {
                let (t, (e, i), c) = (ax.tangent(s), (ax.at(s, ext), ax.at(s, int)), ax.at(s, (ext + int) / 2.0));
                let leans = o.slant != 0.0;
                arms.push(Arm {
                    id: other,
                    at_end: false,
                    mine: false,
                    through: true,
                    way: t,
                    ccw: e,
                    cw: i,
                    centre: c,
                    thick: ext - int,
                    leans,
                    butts: false,
                });
                arms.push(Arm {
                    id: other,
                    at_end: false,
                    mine: false,
                    through: true,
                    way: t * -1.0,
                    ccw: i,
                    cw: e,
                    centre: c,
                    thick: ext - int,
                    leans,
                    butts: false,
                });
                through = true;
            }
        }
    }
    if through && physical && outside_the_corner(m, node, &arms) {
        arms.retain(|a| !a.through);
        through = false;
    }
    // Collinear arms have no angular separation. Start with the wall
    // being closed, then the nearest reference lines. At a shared node
    // the terminating arm precedes the continuation. Never use record
    // order here: it can change when saving the very same geometry.
    let angle = |a: &Arm| (a.way.1 + 0.).atan2(a.way.0);
    let distance = |a: &Arm| {
        let Some(o) = m.wall(a.id) else { return f64::INFINITY };
        if a.through { o.axis().station(node).1.abs() } else { node.dist(if a.at_end { o.end } else { o.start }) }
    };
    let offset = |a: &Arm| a.way.cross(a.centre - node) + 0.;
    arms.sort_by(|a, b| {
        angle(a)
            .total_cmp(&angle(b))
            .then_with(|| b.mine.cmp(&a.mine))
            .then_with(|| distance(a).total_cmp(&distance(b)))
            .then_with(|| a.through.cmp(&b.through))
            .then_with(|| offset(a).total_cmp(&offset(b)))
            .then_with(|| a.thick.total_cmp(&b.thick))
            .then_with(|| m.guid(a.id).cmp(&m.guid(b.id)))
    });
    (arms, through)
}

/// The corner points that close wall `id`'s start, or with `at_end`, its end: from its face on the
/// clockwise side of the way it leaves the node round to the other. Walls ending where it ends meet
/// it at any angle, their faces running on until they cross (no farther from the node than the
/// thickest is thick, either way: past that, the end is square); a wall it ends on stops it at its
/// face. At a square compound Butt the shared cap follows the structure around the corner.
/// Where three or more walls meet, the node itself fills between them. A curtain wall takes no part in a mitre: its parts are
/// laid out on their own, and a plain wall ending at the end of one ends square at its far face.
pub fn cap(m: &Model, id: Id, at_end: bool) -> Vec<P2> {
    cap_in(m, id, at_end, None)
}

pub fn cap_in(m: &Model, id: Id, at_end: bool, index: Option<&Index>) -> Vec<P2> {
    end_geometry(m, id, at_end, index, &|_| true, None).outline
}

#[derive(Default)]
struct WallEnd {
    outline: Vec<P2>,
    butt: Option<compound::Butt>,
}

impl WallEnd {
    fn plain(outline: Vec<P2>) -> Self {
        Self { outline, butt: None }
    }
}

/// A return no longer than its thickness can fit wholly inside the end of
/// a perpendicular wall. A mitre across both ends then crosses itself.
/// Work in the two local axes so rotating or reversing a pair changes nothing.
fn short_corner(m: &Model, arms: &[Arm], me: &Arm, other: &Arm) -> Option<f64> {
    if me.way.dot(other.way).abs() > 1e-6 || me.leans || other.leans {
        return None;
    }
    let (a, b) = (m.wall(me.id)?, m.wall(other.id)?);
    let len = |w: &Wall| w.start.dist(w.end);
    let (short, long, s, l) = if len(a) <= me.thick + 0.01 { (me, other, a, b) } else { (other, me, b, a) };
    if len(s) > short.thick + 0.01 || len(l) <= long.thick.max(short.thick) + 0.01 || !square_pair(m, s, l) {
        return None;
    }
    let (lo, hi) = along_arm(short, long);
    let (near, far) = along_arm(long, short);
    if near > 0.01 || far < -0.01 || far >= len(l) - 0.01 {
        return None;
    }
    let shift = if lo >= -0.01 && hi <= len(s) + 0.01 {
        0.
    } else if hi.abs() <= 0.01 && far >= short.thick - 0.01 && short.thick > long.thick + 0.01 {
        // Only a common reference endpoint can turn the corner. An end
        // merely touching the opposite side does not extend the return.
        let node = |arm: &Arm, w: &Wall| if arm.at_end { w.end } else { w.start };
        if node(short, s).dist(node(long, l)) > 0.01 {
            // When the whole return end already lies on the long wall,
            // closing it flush leaves room for the opposite mitre.
            return (me.id == short.id && near.abs() <= 0.01 && (far - short.thick).abs() <= 0.01).then_some(0.);
        }
        // A continuation already fills the outer corner.
        if arms.iter().any(|a| a.way.dot(short.way) < -0.999999) {
            return Some(0.);
        }
        lo
    } else {
        return None;
    };
    if me.id == short.id || s.contacts.contains(&m.guid(long.id)) { Some(shift) } else { Some(far.max(0.)) }
}

fn square_pair(m: &Model, a: &Wall, b: &Wall) -> bool {
    let plain = |w: &Wall| {
        w.arc == 0.
            && w.slant == 0.
            && w.join
            && w.panel_of.is_none()
            && w.location == Location::ExteriorFinish
            && w.reference_offset == 0.
            && w.plan_profile.is_empty()
            && w.profile.is_empty()
            && m.types.wall.get(&w.type_name).is_some_and(|t| t.wall_section.is_none())
    };
    if !plain(a) || !plain(b) {
        return false;
    }
    let ([x], [y]) = (m.type_layers("wall", &a.type_name), m.type_layers("wall", &b.type_name)) else { return false };
    x.material == y.material && m.materials.get(&x.material).is_some_and(|v| v.building.is_some())
}

/// The leading wall at a multi-way junction owns a fully contained square return.
pub fn covers_return(m: &Model, leader: Guid, target: Guid) -> bool {
    let (Some(a), Some(b)) = (m.wall(leader), m.wall(target)) else { return false };
    if !square_pair(m, a, b) || !m.can_cut_wall(leader) {
        return false;
    }
    let width = m.thickness(a);
    let axis = a.axis();
    if axis.length() <= width + 0.01
        || (b.start.dist(b.end) - width).abs() > 0.01
        || (m.thickness(b) - width).abs() > 0.01
        || axis.tangent(0.).dot((b.end - b.start).unit()).abs() > 1e-6
        || ![a.start, a.end].into_iter().any(|p| p.dist(b.start) < 0.01 || p.dist(b.end) < 0.01)
    {
        return false;
    }
    let (ext, int) = faces(m, a);
    [false, true].into_iter().all(|end| {
        let (x, y) = end_across(m, b, end);
        [x, y].into_iter().all(|p| {
            let (s, offset) = axis.station(p);
            s >= -0.01 && s <= axis.length() + 0.01 && offset >= int - 0.01 && offset <= ext + 0.01
        })
    })
}

/// [`cap`] and how a compound corner shares it, joined only to walls `keep` keeps.
fn end_geometry(m: &Model, id: Id, at_end: bool, index: Option<&Index>, keep: &impl Fn(&Wall) -> bool, z: Option<f64>) -> WallEnd {
    let Some(w) = m.wall(id) else { return WallEnd::default() };
    let (arms, through) = arms(m, id, at_end, index, keep, true, z);
    let (against, arms): (Vec<Arm>, Vec<Arm>) = arms.into_iter().partition(|a| a.butts);
    let n = arms.len();
    let Some(i) = arms.iter().position(|a| a.id == id) else { return WallEnd::default() };
    let (prev, me, next) = (&arms[(i + n - 1) % n], &arms[i], &arms[(i + 1) % n]);
    if n < 2 {
        // Square, and against a curtain wall run on or back to its far face: its parts stand clear of any mitre.
        let reach = |a: &Arm| {
            [a.cw, a.ccw]
                .into_iter()
                .filter_map(|face| geom::line_intersection(me.centre, me.centre + me.way, face, face + a.way))
                .map(|c| (c - me.centre).dot(me.way))
                .filter(|d| d.abs() <= 2.0 * me.thick.max(a.thick))
                .fold(f64::MAX, f64::min)
        };
        let d = against.iter().map(reach).fold(f64::MAX, f64::min);
        return WallEnd::plain(if d < f64::MAX { vec![me.cw + me.way * d, me.ccw + me.way * d] } else { vec![me.cw, me.ccw] });
    }
    if !through {
        let shifts = arms.iter().filter(|a| a.id != id).filter_map(|a| short_corner(m, &arms, me, a));
        if let Some(distance) = shifts.max_by(|a, b| a.abs().total_cmp(&b.abs())) {
            let d = me.way * distance;
            return WallEnd::plain(vec![me.cw + d, me.ccw + d]);
        }
    }
    // A square compound corner is of upright walls: a slanted one mitres.
    let upright = |id: Id| m.wall(id).is_none_or(|x| x.slant == 0.0);
    if n == 2
        && !through
        && upright(me.id)
        && upright(next.id)
        && let Some(end) = compound::corner(m, me, next)
    {
        return end;
    }
    let node = if at_end { w.end } else { w.start };
    let limit = arms.iter().map(|a| a.thick).fold(0.0, f64::max);
    // Where a wall leans, the walls' centre lines cross elsewhere at this height than at their foot: the corner is there, and
    // how near it a crossing of faces must be is measured from there, so a corner is the same shape at every height. It is the
    // same point for every wall at the node: where each two neighbours' centre lines cross, taken together. Walls leaning apart
    // may cross far off, which is no corner: then each ends at its own end, square, at that height.
    // Half the shortest wall there: as far as a wall it ends on stops it.
    let half = arms.iter().filter_map(|a| m.wall(a.id)).map(|o| o.axis().length() / 2.0).fold(f64::INFINITY, f64::min);
    // A join of slanted walls is worked out one way at every height, its foot too, so it keeps its shape as it rises: from where
    // the centre lines cross, a face's crossing allowed twice as far, as the corner moves among walls leaning unlike.
    let leaning = arms.iter().any(|a| a.leans);
    // How far the corner may move off the node: three times as far as the walls lean at their tops, and their thickness. It moves
    // as far again as they lean square to each other, more as they near parallel: past this it races off, a spike. Judged by
    // their tops, it is the same answer at every height.
    let top_lean = arms
        .iter()
        .filter(|a| a.leans)
        .filter_map(|a| m.wall(a.id))
        .map(|o| lean(m, o, m.top_z(o)).abs().max(lean(m, o, m.base_z(o)).abs()))
        .fold(0.0, f64::max);
    // Of walls on different location lines, the node is where one's line ends, off the others', or where their lines meet off
    // the mitre between their faces: the corner is where their centre lines cross, as it is of leaning walls.
    let apart = !through
        && arms.iter().any(|a| {
            a.id != id
                && m.wall(a.id).is_some_and(|o| {
                    o.location != w.location
                        || o.reference_offset != 0.
                        || w.reference_offset != 0.
                        || (if a.at_end { o.end } else { o.start }).dist(node) > TOL
                })
        });
    let hub = if leaning || apart {
        let reach = 3.0 * (top_lean + limit);
        let pairs = if n > 2 { n } else { 1 };
        let crossings: Vec<P2> = (0..pairs)
            .filter_map(|k| {
                let (a, b) = (&arms[k], &arms[(k + 1) % n]);
                (a.id != b.id || a.at_end != b.at_end)
                    .then(|| geom::line_intersection(a.centre, a.centre + a.way, b.centre, b.centre + b.way))
                    .flatten()
            })
            .filter(|c| c.dist(node) <= reach)
            .collect();
        if crossings.is_empty() { me.centre } else { crossings.iter().fold(P2(0.0, 0.0), |a, c| a + *c) * (1.0 / crossings.len() as f64) }
    } else {
        node
    };
    // Against a wall it ends on, its face is the stop however sharp the angle, as far as the wall reaches; between ends, a
    // crossing must be near the corner.
    let limit = if through {
        (5.0 * limit).max(half)
    } else if leaning {
        2.0 * limit
    } else {
        limit
    };
    // Where a face of this wall crosses a neighbour's facing face, near enough to the corner either way; else its own
    // end. A crossing far along the wall is no corner at all: two walls meeting at a shallow angle cross metres in.
    let meet = |face: P2, other: P2, other_way: P2| {
        geom::line_intersection(face, face + me.way, other, other + other_way)
            // A face crossing exactly at the thickness can round just past it.
            .filter(|c| (*c - hub).dot(me.way).abs() <= limit + 1e-6)
            .unwrap_or(face)
    };
    let (cw, ccw) = (meet(me.cw, prev.ccw, prev.way), meet(me.ccw, next.cw, next.way));
    // Two offset reference lines may meet on a face outside the mitre
    // even when both walls use the same location setting. Turning the cap
    // through that point creates a spur or a V-shaped cut in its neighbour.
    let hub =
        if n == 2 && !through && !leaning && !apart && arms.iter().any(|a| a.centre.dist(node) > TOL) { (cw + ccw) * 0.5 } else { hub };
    WallEnd::plain(if through { vec![cw, ccw] } else { vec![cw, hub, ccw] })
}

/// [`cap`] at height `z`: joined only to the walls standing there. Where a wall it mitres with stops below (or starts
/// above) `z` and nothing else joins it there, its end is square, as far out as the whole corner reaches, so the taller wall
/// closes the corner over the lower one instead of showing its mitre.
pub fn cap_at(m: &Model, id: Id, at_end: bool, z: f64) -> Vec<P2> {
    cap_at_in(m, id, at_end, None, z)
}

pub(crate) fn cap_at_in(m: &Model, id: Id, at_end: bool, index: Option<&Index>, z: f64) -> Vec<P2> {
    cap_with(m, id, at_end, index, z, z)
}

/// The cap at height `z`, joined to the walls standing at height `standing`: in a band of height whose joins are the same, its
/// cap at each of its two ends, the same points moved as the walls lean.
pub(crate) fn cap_with(m: &Model, id: Id, at_end: bool, index: Option<&Index>, z: f64, standing: f64) -> Vec<P2> {
    let stands = |o: &Wall| m.base_z(o) <= standing && standing < m.top_z(o);
    // Most ends join only walls standing at every height they do: their cap is the whole one.
    let (all_arms, _) = arms(m, id, at_end, index, &|_| true, true, Some(z));
    let missing = all_arms.iter().filter(|a| a.id != id && !m.wall(a.id).is_some_and(stands)).count();
    let full = end_geometry(m, id, at_end, index, &|_| true, Some(z));
    let Some(w) = m.wall(id).filter(|_| missing > 0) else { return full.outline };
    // The arms left where some stop: an arm is a wall's end, or a wall it ends on twice (once each way).
    let here = all_arms.iter().filter(|a| a.id == id || m.wall(a.id).is_some_and(stands)).filter(|a| !a.butts).count();
    if here >= 2 {
        return end_geometry(m, id, at_end, index, &stands, Some(z)).outline;
    }
    // Free here: square, out to the farthest the corner below reaches (back from the way it leaves the node).
    let me = arm_at(m, id, w, at_end, true, Some(z));
    let reach = full.outline.iter().map(|p| (*p - me.centre).dot(me.way)).fold(f64::INFINITY, f64::min);
    let reach = if reach.is_finite() { reach } else { 0.0 };
    vec![me.cw + me.way * reach, me.ccw + me.way * reach]
}

/// The heights between wall `id`'s base and top where what its ends join changes: the bases and tops of the walls joined
/// to it that stop inside its height. Its cap is the same from one to the next ([`cap_at`]).
pub fn cap_heights(m: &Model, id: Id, index: Option<&Index>) -> Vec<f64> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if !w.join || w.panel_of.is_some() {
        return Vec::new();
    }
    let (lo, hi) = (m.base_z(w), m.top_z(w));
    let mut zs = Vec::new();
    for at_end in [false, true] {
        let (arms, _) = arms(m, id, at_end, index, &|_| true, true, None);
        for a in arms.iter().filter(|a| a.id != id && a.id != 0) {
            let Some(o) = m.wall(a.id) else { continue };
            for z in [m.base_z(o), m.top_z(o)] {
                if z.is_finite() && z > lo + TOL && z < hi - TOL {
                    zs.push(z);
                }
            }
        }
    }
    zs.sort_by(f64::total_cmp);
    zs.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    zs
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum SectionEnd {
    Free,
    Lap,
    Stop,
}

/// Outside return of a sectional wall in an opening of a third wall.
/// The member running along the opening must actually be cut by its host:
/// a nearby wall or a crossing on its own does not establish a return.
pub(crate) fn section_returns(m: &Model, id: Id, index: Option<&Index>) -> [SectionEnd; 2] {
    const EPS: f64 = 0.001;
    let straight = |w: &Wall| {
        w.location == Location::ExteriorFinish
            && w.reference_offset.abs() <= EPS
            && w.arc == 0.
            && w.slant == 0.
            && w.plan_profile.is_empty()
            && w.profile.is_empty()
            && !w.trim_top
            && w.top_cuts.is_empty()
            && w.attach_base.is_none()
            && w.attach_top.is_none()
            && w.contacts.is_empty()
            && w.curtain.is_none()
            && w.panel_of.is_none()
    };
    let Some(w) = m.wall(id).filter(|w| w.takeoff_order.is_some() && w.join && straight(w)) else { return [SectionEnd::Free; 2] };
    let width = m.thickness(w);
    let at = |end: bool| -> Option<SectionEnd> {
        let (arms, true) = arms(m, id, end, index, &|_| true, true, None) else { return None };
        if arms.len() != 4 {
            return None;
        }
        let incoming = arms.iter().find(|a| !a.through && a.at_end)?;
        let outgoing = arms.iter().find(|a| !a.through && !a.at_end)?;
        let back = arms.iter().find(|a| a.through)?;
        let (a, b, host) = (m.wall(incoming.id)?, m.wall(outgoing.id)?, m.wall(back.id)?);
        if a.type_name != b.type_name
            || a.level != b.level
            || a.end.dist(b.start) > EPS
            || a.takeoff_order?[0] != b.takeoff_order?[0]
            || b.takeoff_order? >= a.takeoff_order?
            || incoming.way.dot(outgoing.way).abs() > 1e-6
            || incoming.way.cross(outgoing.way) >= 0.
            || (m.base_z(a) - m.base_z(b)).abs() > EPS
            || (m.top_z(a) - m.top_z(b)).abs() > EPS
            || [a, b].iter().any(|u| !straight(u) || u.start.dist(u.end) <= 2. * width + TOL)
            || [incoming, outgoing].iter().any(|arm| has_inserts(m, m.guid(arm.id)))
            || !straight(host)
            || !host.solid_cuts.is_empty()
            || m.types.wall.get(&host.type_name)?.wall_section.is_some()
            || m.base_z(host) > m.base_z(a) + EPS
            || m.top_z(host) < m.top_z(a) - EPS
        {
            return None;
        }
        let axis = host.axis();
        let (station, offset) = axis.station(a.end);
        if station.min(axis.length() - station) <= width + TOL || offset > EPS || offset - width < -back.thick - EPS {
            return None;
        }
        let (along, across) = if a.solid_cuts == [m.guid(back.id)] {
            (a, b)
        } else if b.solid_cuts == [m.guid(back.id)] {
            (b, a)
        } else {
            return None;
        };
        if !across.solid_cuts.is_empty()
            || axis.tangent(station).dot((along.end - along.start).unit()) < 1. - 1e-10
            || !openings_of(m, back.id, index).any(|e| {
                let (Element::Door(o) | Element::Window(o)) = e else { return false };
                hole(m, host, e, o).is_some_and(|h| {
                    h.s0 <= station - width && h.s1 >= station + width && h.bottom <= m.base_z(a) + EPS && h.top >= m.top_z(a) - EPS
                })
            })
        {
            return None;
        }
        // The departing member keeps the far edge. The arriving one can
        // reach the near edge only along the opening. Across the opening
        // its existing stop against the host remains in force.
        Some(if !end || !a.solid_cuts.is_empty() { SectionEnd::Lap } else { SectionEnd::Stop })
    };
    [false, true].map(|end| at(end).unwrap_or(SectionEnd::Free))
}

/// What a plan cutting at height `z` cuts of wall `id`: its outline there ([`outline_at`]), in parts where an edited profile
/// leaves it only some stretches at that height.
pub fn plan_cut(m: &Model, id: Id, index: Option<&Index>, z: f64) -> Vec<Vec<P2>> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if w.axis_only() {
        return Vec::new();
    }
    let parts = profile::clip(w, z - m.own_base(w), &outline_at_in(m, id, index, z));
    match m.types.wall.get(&w.type_name).and_then(|ty| ty.wall_section.as_ref()) {
        Some(section) => section.at_height(m, w, z, parts, section_returns(m, id, index)),
        None => parts,
    }
}

/// Wall `id`'s outline at height `z`: [`outline`], its caps as [`cap_at`] has them there.
pub fn outline_at(m: &Model, id: Id, z: f64) -> Vec<P2> {
    outline_at_in(m, id, None, z)
}

pub fn outline_at_in(m: &Model, id: Id, index: Option<&Index>, z: f64) -> Vec<P2> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if w.axis_only() {
        return Vec::new();
    }
    if !w.plan_profile.is_empty() {
        return footprint(w);
    }
    let axis = w.axis();
    let (ext, int) = faces_at(m, w, Some(z));
    let len = axis.length();
    let between = |pts: Vec<P2>| {
        let n = pts.len();
        pts.into_iter().skip(1).take(n.saturating_sub(2))
    };
    let mut ring = cap_at_in(m, id, false, index, z);
    ring.extend(between(axis.points(0.0, len, ext)));
    ring.extend(cap_at_in(m, id, true, index, z));
    ring.extend(between(axis.points(len, 0.0, int)));
    ring.dedup_by(|a, b| a.dist(*b) < 1e-6);
    ring
}

/// Wall `id`'s centre line, an arc as chords: each end it joins others at run on (or back) to the
/// nearest of their centre lines, so rooms close at the centre lines whatever line walls stand on. Plain walls' centre
/// lines meet whether or not they allow joins: Allow Join decides only their physical caps.
pub fn centre_line(m: &Model, id: Id) -> Vec<P2> {
    centre_line_in(m, id, None)
}

/// [`centre_line`], its joins found through `index` when there is one.
pub fn centre_line_in(m: &Model, id: Id, index: Option<&Index>) -> Vec<P2> {
    centre_line_filtered(m, id, index, &|_| true)
}

/// A centre line joined only to walls kept by the caller, such as those bounding a level at its computation height.
pub(crate) fn centre_line_filtered(m: &Model, id: Id, index: Option<&Index>, keep: &impl Fn(&Wall) -> bool) -> Vec<P2> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    let axis = w.axis();
    let mut line = axis.points(0.0, axis.length(), centre(m, w));
    for at_end in [false, true] {
        let (arms, _) = arms(m, id, at_end, index, keep, false, None);
        let Some(me) = arms.iter().find(|a| a.id == id) else { continue };
        let reach = 2.0 * arms.iter().map(|a| a.thick).fold(1.0, f64::max);
        let crossing = arms
            .iter()
            .filter(|a| a.id != id)
            .filter_map(|a| geom::line_intersection(me.centre, me.centre + me.way, a.centre, a.centre + a.way))
            .min_by(|a, b| a.dist(me.centre).total_cmp(&b.dist(me.centre)));
        let end = if at_end { line.last_mut() } else { line.first_mut() };
        if let (Some(end), Some(c)) = (end, crossing.filter(|c| c.dist(me.centre) <= reach)) {
            *end = c;
        }
    }
    line
}

/// Wall `id`'s outline in plan: its start cap, its exterior face, its end cap and its interior face.
pub fn outline(m: &Model, id: Id) -> Vec<P2> {
    outline_in(m, id, None)
}

pub fn outline_in(m: &Model, id: Id, index: Option<&Index>) -> Vec<P2> {
    outline_filtered(m, id, index, &|_| true)
}

/// A finish is a strip swept along a plan or section edge. Its generators
/// are vertical on ordinary walls and parallel to the axis on profiled walls.
pub(crate) struct Finish {
    origin: crate::view3d::P3,
    along: crate::view3d::P3,
    across: crate::view3d::P3,
    length: Option<f64>,
    // Signed separation from a second skin at the two ends of the edge.
    fold: Option<P2>,
}

/// Whether a hole has an edge within the thickness, as a recess and a stepped reveal do. The volume
/// divided by the thickness cannot give the finished face area then.
pub(crate) fn stepped_cut(m: &Model, w: &Wall, voids: &[Vec<[crate::view3d::P3; 3]>]) -> bool {
    let left = (w.end - w.start).unit().perp();
    let (outer, inner) = faces(m, w);
    w.arc == 0.
        && w.slant == 0.
        && w.plan_profile.is_empty()
        && voids.iter().flatten().flatten().any(|p| {
            let at = (P2(p[0], p[1]) - w.start).dot(left);
            inner + 0.001 < at && at < outer - 0.001
        })
}

/// A slab can sit partway into the top or side of a wall, or a column
/// inside it. Inspect the gross prisms after priority cuts, before
/// removing openings.
pub(crate) fn rebated_face(m: &Model, w: &Wall, parts: &[Prism]) -> bool {
    if w.takeoff_order.is_none()
        || w.arc != 0.
        || w.slant != 0.
        || w.panel_of.is_some()
        || w.attach_top.is_some()
        || w.attach_base.is_some()
        || !w.profile.is_empty()
        || !w.plan_profile.is_empty()
        || !w.solid_cuts.is_empty()
        || parts.len() < 2
    {
        return false;
    }
    let columns = !w.contacts.is_empty();
    if columns && !w.contacts.iter().all(|&g| m.elements.get(g).and_then(Element::column).is_some()) {
        return false;
    }
    const EPS: f64 = 0.001;
    let (outer, inner) = faces(m, w);
    let top = m.own_top(w);
    let base = m.own_base(w);
    let axis = w.axis();
    let length = axis.length();
    let mut upper = [0.; 2];
    let mut lower = [false; 2];
    let mut ends = [0.; 2];
    let mut lifted = true;
    for p in parts {
        if p.section_skin.is_some() || p.top.g != P2(0., 0.) {
            return false;
        }
        let high = (p.top.at(w.start) - top).abs() <= EPS;
        if columns && (!high || p.bottom.g != P2(0., 0.) || (p.bottom.at(w.start) - base).abs() > EPS) {
            return false;
        }
        if high && p.ring.iter().any(|&v| p.bottom.at(v) <= base + EPS) {
            lifted = false;
        }
        for (a, b) in geom::ring_edges(&p.ring) {
            let (s, u) = axis.station(a);
            let (t, v) = axis.station(b);
            if s.min(t) < -EPS || s.max(t) > length + EPS {
                return false;
            }
            if columns {
                if u.min(v) < inner - EPS || u.max(v) > outer + EPS {
                    return false;
                }
                for (i, end) in [0., length].into_iter().enumerate() {
                    if (s - end).abs() <= EPS && (t - end).abs() <= EPS {
                        ends[i] += (v - u).abs();
                    }
                }
            }
            for (i, face) in [outer, inner].into_iter().enumerate() {
                if (u - face).abs() <= EPS && (v - face).abs() <= EPS {
                    if high {
                        upper[i] += (t - s).abs();
                    } else {
                        lower[i] = true;
                    }
                }
            }
        }
    }
    let intact = |i: usize| (upper[i] - length).abs() <= EPS;
    if columns {
        // The disjoint full-height pieces still cover both faces and
        // both ends. Interior holes remove volume but no finish. Keep
        // the existing end allocation at mitres and open notches.
        return intact(0) && intact(1) && ends.iter().all(|&d| (d - (outer - inner)).abs() <= EPS);
    }
    [0, 1].into_iter().any(|i| {
        // A seat at the head drops the opposite edge along its entire
        // length. A groove below leaves both top edges intact, but
        // only the indented face has a second edge below its head.
        // With a separate head both faces can have lower edges at
        // different heights, so measure the finish there too.
        let other = 1 - i;
        intact(i) && lower[other] && (upper[other] <= EPS || (intact(other) && (!lower[i] || lifted)))
    })
}

pub(crate) fn exterior_segments(m: &Model, w: &Wall, purpose: Purpose, stepped: bool) -> Option<Vec<Finish>> {
    let d = w.end - w.start;
    let axis = d.unit();
    let left = axis.perp();
    if let Some(section) = m.types.wall.get(&w.type_name)?.wall_section.as_ref() {
        return Some(
            section
                .exterior(m, w)
                .into_iter()
                .map(|(p, q, fold)| {
                    let origin = w.start + left * p.0;
                    let unit = (q - p).unit();
                    Finish {
                        origin: [origin.0, origin.1, p.1],
                        along: [left.0 * unit.0, left.1 * unit.0, unit.1],
                        across: [axis.0, axis.1, 0.],
                        length: Some(p.dist(q)),
                        fold,
                    }
                })
                .collect(),
        );
    }
    let vertical =
        |p: P2, u: P2, length| Finish { origin: [p.0, p.1, 0.], along: [u.0, u.1, 0.], across: [0., 0., 1.], length, fold: None };
    if stepped || matches!(purpose, Purpose::Takeoff { .. } | Purpose::Splay(_)) {
        let origin = w.start + left * faces(m, w).0;
        return Some(vec![vertical(origin, axis, None)]);
    }
    let selected = w.exterior_edges.as_ref()?;
    let at = |q: P2| w.start + d * q.0 + left * q.1;
    // Keep the original vertex order even if the working ring is reversed.
    Some(
        geom::ring_edges(&w.plan_profile)
            .enumerate()
            .filter(|(i, _)| selected.contains(&(i + 1)))
            .filter_map(|(_, (a, b))| {
                let v = at(b) - at(a);
                (v.length() >= 1e-6).then(|| vertical(at(a), v.unit(), Some(v.length())))
            })
            .collect(),
    )
}

// A slab can leave just the closed end of a fold in two profile skins.
// Compare the two actual rectangular strips after the cut. The material
// on either side could have been removed independently by priority.
struct Strip {
    edge: usize,
    lo: P2,
    hi: P2,
    area: f64,
    close: bool,
}

#[derive(Default)]
pub(crate) struct Folds(Vec<Strip>);

impl Folds {
    pub(crate) fn covered(mut self) -> f64 {
        // The two skins need not share stations or diagonals. In section
        // coordinates (run from the fold, station along the wall), start
        // with the entire connected run from the shared corner. Splitting
        // one face of a long taper must not turn its tip into a contact.
        self.0.sort_unstable_by(|a, b| a.edge.cmp(&b.edge).then_with(|| a.lo.0.total_cmp(&b.lo.0)));
        let mut covered = 0.;
        for edge in self.0.chunk_by_mut(|a, b| a.edge == b.edge) {
            let mut run: f64 = 0.;
            let n = edge
                .iter()
                .take_while(|t| {
                    if t.lo.0 > run + 0.001 {
                        return false;
                    }
                    run = run.max(t.hi.0);
                    true
                })
                .count();
            let strips = &mut edge[..n];
            strips.sort_unstable_by(|a, b| a.lo.1.total_cmp(&b.lo.1));
            let mut bands = strips.iter().peekable();
            while let Some(first) = bands.peek() {
                let start = first.lo.1;
                let mut end = start;
                let mut span = [0.0_f64; 2];
                let mut area = [0.0_f64; 2];
                let mut closed = true;
                while let Some(t) = bands.next_if(|t| t.lo.1 <= end + 0.001) {
                    let i = usize::from(t.area < 0.);
                    span[i] = span[i].max(t.hi.0);
                    area[i] += t.area.abs();
                    end = end.max(t.hi.1);
                    closed &= t.close;
                }
                // A full rectangle must survive on BOTH skins, even if a
                // slab cut them into different trapezoids. A rebate affecting
                // only one skin leaves unmatched area and cannot cancel.
                let width = end - start;
                if closed
                    && width > 0.002
                    && (span[0] - span[1]).abs() <= crate::wall_section::MIN_SPAN
                    && (0..2).all(|i| span[i] > 0.002 && (area[i] / width - span[i]).abs() <= 0.001)
                {
                    covered += area[0];
                }
            }
        }
        covered
    }

    fn triangle(&mut self, edge: usize, side: [P2; 3], distance: [f64; 3], gap: P2, length: f64) {
        let area = geom::area(&side);
        let on_face = distance.iter().all(|d| d.abs() <= 0.001);
        let delta = side.map(|p| gap.0 + (gap.1 - gap.0) * (p.0 / length));
        if area == 0. || (area > 0. && !on_face) || (area < 0. && (0..3).any(|i| (distance[i] - delta[i]).abs() > 0.001)) {
            return;
        }
        let mut lo = P2(f64::INFINITY, f64::INFINITY);
        let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in side {
            let x = if gap.0 < gap.1 { p.0 } else { length - p.0 };
            lo = P2(lo.0.min(x), lo.1.min(p.1));
            hi = P2(hi.0.max(x), hi.1.max(p.1));
        }
        if lo.0 >= -0.001 && hi.0 <= length + 0.001 {
            // An exactly coplanar opposite triangle has already been
            // subtracted by the ordinary signed area calculation.
            let close = (area > 0. || !on_face) && delta.iter().all(|d| d.abs() <= crate::wall_section::MIN_SPAN);
            self.0.push(Strip { edge, lo, hi, area, close });
        }
    }
}

/// Match the finished triangles to the selected faces. A cut may split
/// one edge and triangulation may span several collinear ones. Clip to
/// each finite segment so adjacent finishes never overlap.
pub(crate) fn exterior_area(edges: &[Finish], tris: &[[crate::view3d::P3; 3]], folds: &mut Folds, sides: &[BeamSide]) -> f64 {
    use crate::view3d::{cross, dot, sub};
    let mut total = 0.;
    for (edge, &Finish { origin, along, across, length, fold }) in edges.iter().enumerate() {
        let normal = cross(along, across);
        for tri in tris {
            let from = tri.map(|p| sub(p, origin));
            if let (Some(gap), Some(len)) = (fold, length) {
                let distance = from.map(|p| dot(normal, p));
                if distance.iter().all(|&d| d >= -0.001 && d <= gap.0.max(gap.1) + 0.001) {
                    folds.triangle(edge, from.map(|p| P2(dot(along, p), dot(across, p))), distance, gap, len);
                }
            }
            // Signed projections cancel the two sides of the thin
            // wedge that a nearly flush beam leaves at its crossing.
            if from.iter().any(|&q| dot(normal, q).abs() > 0.001) && !sides.iter().any(|s| s.covers(tri)) {
                continue;
            }
            let side = from.map(|p| P2(dot(along, p), dot(across, p)));
            let Some(length) = length else {
                total += geom::area(&side);
                continue;
            };
            let piece = geom::clip(&side, |p| p.0);
            let piece = geom::clip(&piece, |p| length - p.0);
            // A clipping plane can split a face into matching sides of
            // opposite orientation. Only the exposed area survives.
            total += geom::area(&piece);
        }
    }
    total
}

pub fn footprint(w: &Wall) -> Vec<P2> {
    let d = w.end - w.start;
    let left = d.unit().perp();
    let mut ring: Vec<_> = w.plan_profile.iter().map(|p| w.start + d * p.0 + left * p.1).collect();
    if geom::area(&ring) < 0. {
        ring.reverse();
    }
    ring
}

/// An outline whose caps join only walls kept by the caller; physical wall geometry still uses every overlapping wall.
pub fn outline_filtered(m: &Model, id: Id, index: Option<&Index>, keep: &impl Fn(&Wall) -> bool) -> Vec<P2> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if w.axis_only() {
        return Vec::new();
    }
    if !w.plan_profile.is_empty() {
        return footprint(w);
    }
    let axis = w.axis();
    let (ext, int) = faces(m, w);
    let len = axis.length();
    let between = |pts: Vec<P2>| {
        let n = pts.len();
        pts.into_iter().skip(1).take(n.saturating_sub(2))
    };
    let mut ring = end_geometry(m, id, false, index, keep, None).outline;
    ring.extend(between(axis.points(0.0, len, ext)));
    ring.extend(end_geometry(m, id, true, index, keep, None).outline);
    ring.extend(between(axis.points(len, 0.0, int)));
    ring.dedup_by(|a, b| a.dist(*b) < 1e-6);
    ring
}

/// Where the line `off` mm to the left of wall `w`'s location line meets its cap at its start (or
/// its end): along the line's tangent there, onto the cap's corners.
fn on_cap(axis: &Axis, cap: &[P2], at_end: bool, off: f64) -> P2 {
    let s = if at_end { axis.length() } else { 0.0 };
    let (p, t) = (axis.at(s, off), axis.tangent(s));
    cap.windows(2)
        .filter_map(|seg| match seg {
            [a, b] => geom::line_intersection(p, p + t, *a, *b).filter(|q| geom::dist_to_segment(*q, *a, *b) <= 1e-6),
            _ => None,
        })
        .min_by(|a, b| a.dist(p).total_cmp(&b.dist(p)))
        .unwrap_or(p)
}

/// The lines of wall `id`'s faces and of the boundaries between its layers, exterior first, each
/// from its start cap to its end cap.
pub fn layer_lines(m: &Model, id: Id) -> Vec<Vec<P2>> {
    layer_lines_in(m, id, None)
}

/// [`layer_lines`], kept with the model.
pub fn layer_lines_kept(m: &Model, id: Id) -> std::sync::Arc<Vec<Vec<P2>>> {
    m.derived.layer_lines(m, id, || layer_lines(m, id))
}

pub fn layer_lines_in(m: &Model, id: Id, index: Option<&Index>) -> Vec<Vec<P2>> {
    layer_geometry(m, id, index).lines
}

#[derive(Default)]
pub struct LayerGeometry {
    pub lines: Vec<Vec<P2>>,
    // A core can reach beyond the finish beside it at either end.
    butt: [Option<compound::Butt>; 2],
}

impl LayerGeometry {
    pub fn joined(&self) -> bool {
        self.butt.iter().any(Option::is_some)
    }

    pub fn band(&self, k: usize) -> Vec<P2> {
        let a = &self.lines[k];
        let b = &self.lines[k + 1];
        let mut ring: Vec<_> = a.iter().chain(b.iter().rev()).copied().collect();
        if k == 1 {
            let n = ring.len();
            if let Some(start) = &self.butt[0] {
                [ring[0], ring[n - 1]] = start.core;
            }
            if let Some(end) = &self.butt[1] {
                [ring[a.len() - 1], ring[a.len()]] = end.core;
            }
        }
        ring
    }

    pub fn interfaces(&self) -> impl Iterator<Item = &[P2]> {
        self.lines
            .iter()
            .skip(1)
            .take(self.lines.len().saturating_sub(2))
            .map(Vec::as_slice)
            .chain(self.butt.iter().flatten().filter(|b| b.draw_seam).map(|b| b.core.as_slice()))
    }
}

pub fn layer_geometry(m: &Model, id: Id, index: Option<&Index>) -> LayerGeometry {
    layer_geometry_at(m, id, index, None)
}

/// [`layer_geometry`] at height `z`, its ends as [`cap_at`] has them there; at every height, without one.
pub fn layer_geometry_at(m: &Model, id: Id, index: Option<&Index>, z: Option<f64>) -> LayerGeometry {
    let Some(w) = m.wall(id) else { return LayerGeometry::default() };
    let axis = w.axis();
    let len = axis.length();
    let end = |at_end: bool| {
        let whole = end_geometry(m, id, at_end, index, &|_| true, z);
        match z {
            Some(z) => {
                let here = cap_at_in(m, id, at_end, index, z);
                if here == whole.outline { whole } else { WallEnd::plain(here) }
            }
            None => whole,
        }
    };
    let ends = [end(false), end(true)];
    // A slanted wall's layers lean with its faces.
    let (ext, _) = faces(m, w);
    let (ext_z, int_z) = faces_at(m, w, z);
    let thick = m.thickness(w);
    let wide = if thick > 0.0 { (ext_z - int_z) / thick } else { 1.0 };
    let lines = boundaries(m, w)
        .into_iter()
        .map(|off| ext_z - (ext - off) * wide)
        .enumerate()
        .map(|(k, off)| {
            let mut line = axis.points(0.0, len, off);
            for (i, end) in ends.iter().enumerate() {
                let last = line.len() - 1;
                line[if i == 0 { 0 } else { last }] = match &end.butt {
                    Some(b) => b.turns[k],
                    None => on_cap(&axis, &end.outline, i == 1, off),
                };
            }
            line
        })
        .collect();
    LayerGeometry { lines, butt: ends.map(|e| e.butt) }
}

/// What a wall's base stands on, or its top keeps under: a level plane at `own`, or, over the roof
/// or floor it's attached to, that one's plane there (each of a roof's slopes over its own part of
/// the plan, in convex pieces), and outside it still `own`.
#[derive(Clone)]
struct Bound {
    regions: Vec<(Vec<P2>, Plane)>,
    own: f64,
}

impl Bound {
    /// The roof or floor `id` from below (with `top`, from above), or `own` without one.
    fn of(m: &Model, id: Option<Guid>, top: bool, own: f64) -> Bound {
        let regions = match id.and_then(|id| m.elements.get(id)) {
            // From below its underside (a shaped one's level under a variable layer), from above its top.
            Some(Element::Roof(r)) => m
                .roof_prisms(r)
                .into_iter()
                .flat_map(|(ring, bottom, up)| {
                    let plane = if top { up } else { bottom };
                    convex_pieces(&ring).into_iter().map(move |c| (c, plane))
                })
                .collect(),
            // A shaped one's underside under a variable layer: level.
            Some(Element::Floor(f)) if !top && m.floor_under(f).is_some() => {
                let under = m.floor_under(f).map_or(Plane::flat(0.0), |(p, _)| p);
                convex_pieces(&f.boundary).into_iter().map(|c| (c, under)).collect()
            }
            // A shaped one's triangles, each its own plane.
            Some(Element::Floor(f)) if !f.shape.is_empty() => {
                let depth = if top { 0.0 } else { m.floor_depth(f) };
                m.shape_triangles(f).into_iter().map(|(t, p)| (t, Plane { z: p.z - depth, ..p })).collect()
            }
            Some(Element::Floor(f)) => {
                let face = m.floor_top(f);
                let plane = Plane { z: face.z - if top { 0.0 } else { m.floor_depth(f) }, ..face };
                convex_pieces(&f.boundary).into_iter().map(|c| (c, plane)).collect()
            }
            _ => Vec::new(),
        };
        Bound { regions, own }
    }

    /// The plane over `q`: of the part over it, or within a millimetre of it; of two, the lower.
    fn over(&self, q: P2) -> Option<Plane> {
        let near = |p: &Vec<P2>| geom::contains(p, q) || geom::ring_edges(p).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
        self.regions.iter().filter(|(r, _)| near(r)).map(|(_, p)| *p).min_by(|a, b| a.at(q).total_cmp(&b.at(q)))
    }

    /// Its height over `q`.
    fn at(&self, q: P2) -> f64 {
        self.over(q).map_or(self.own, |p| p.at(q))
    }

    /// `ring` cut where a different plane holds, each part with its plane.
    fn parts(&self, ring: Vec<P2>) -> Vec<(Vec<P2>, Plane)> {
        let mut out = Vec::new();
        let mut rest = vec![ring];
        for (piece, plane) in &self.regions {
            let mut outside = Vec::new();
            for r in rest {
                let (inn, out_) = split(r, piece);
                out.extend(inn.map(|i| (i, *plane)));
                outside.extend(out_);
            }
            rest = outside;
        }
        out.extend(rest.into_iter().map(|r| (r, Plane::flat(self.own))));
        out
    }
}

/// A polygon as convex pieces, each counter-clockwise: itself when it's convex, else its triangles.
pub fn convex_pieces(ring: &[P2]) -> Vec<Vec<P2>> {
    if ring.len() < 3 {
        return Vec::new();
    }
    let ccw: Vec<P2> = if geom::area(ring) < 0.0 { ring.iter().rev().copied().collect() } else { ring.to_vec() };
    let n = ccw.len();
    let convex = (0..n).all(|i| (ccw[(i + 1) % n] - ccw[i]).cross(ccw[(i + 2) % n] - ccw[(i + 1) % n]) >= -1e-6);
    if convex {
        return vec![ccw];
    }
    geom::triangulate(&ccw).into_iter().map(|t| t.iter().filter_map(|i| ccw.get(*i).copied()).collect()).collect()
}

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// The polygons cut by [`split`] on this thread: the tests of what is drawn assert on it, not on time, which varies with the
    /// load of the machine.
    pub static SPLITS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// `ring` cut by the convex counter-clockwise `piece`: the part inside it (if any), and the parts
/// outside, apart. A repeated point of the piece's is no edge to cut by.
pub fn split(ring: Vec<P2>, piece: &[P2]) -> (Option<Vec<P2>>, Vec<Vec<P2>>) {
    #[cfg(any(test, feature = "oracles"))]
    SPLITS.with(|n| n.set(n.get() + 1));
    let big = |r: &Vec<P2>| r.len() >= 3 && geom::area(r).abs() > 1.0;
    let mut inside = ring;
    let mut outside = Vec::new();
    for (a, b) in geom::ring_edges(piece).filter(|(a, b)| a.dist(*b) > 1e-6) {
        let left = |q: P2| (b - a).cross(q - a);
        let out = geom::clip(&inside, |q| -left(q));
        if big(&out) {
            outside.push(out);
        }
        inside = geom::clip(&inside, left);
    }
    (Some(inside).filter(big), outside)
}

/// What's left of `rings` outside `hole`: convex pieces, counter-clockwise.
pub fn minus(rings: &[Vec<P2>], hole: &[P2]) -> Vec<Vec<P2>> {
    subtract_hole(rings, hole, false)
}

/// What [`minus`] of `holes` one after another leaves of `rings`: each piece is made convex once, and only the pieces a hole's box
/// meets are looked at again for it. A mask of an imported site's grid has a third of a thousand holes, and going over every piece
/// anew for each took most of the time its plan was drawn in.
pub fn minus_each<'a>(rings: Vec<Vec<P2>>, holes: impl IntoIterator<Item = &'a Vec<P2>>) -> Vec<Vec<P2>> {
    let mut holes = holes.into_iter().peekable();
    if holes.peek().is_none() {
        return rings;
    }
    type Boxed = ([P2; 2], Vec<P2>);
    let boxed = |ring: Vec<P2>| -> Boxed { (extent(&ring), ring) };
    let mut left: Vec<Boxed> = rings.iter().flat_map(|r| convex_pieces(r)).map(boxed).collect();
    for hole in holes {
        let cuts: Vec<Boxed> = convex_pieces(hole).into_iter().map(boxed).collect();
        if !left.iter().any(|(b, _)| cuts.iter().any(|(c, _)| meet(b, c))) {
            continue;
        }
        left = left
            .into_iter()
            .flat_map(|(b, piece)| {
                if !cuts.iter().any(|(c, _)| meet(&b, c)) {
                    return vec![(b, piece)];
                }
                let parts = cuts.iter().fold(vec![(b, piece)], |parts, (c, cut)| {
                    let outside = |(b, p): Boxed| if meet(&b, c) { split(p, cut).1.into_iter().map(boxed).collect() } else { vec![(b, p)] };
                    parts.into_iter().flat_map(outside).collect()
                });
                parts.into_iter().flat_map(|(_, p)| convex_pieces(&p)).map(boxed).collect()
            })
            .collect();
    }
    left.into_iter().map(|(_, p)| p).filter(|p| p.len() >= 3 && geom::area(p).abs() > 1.0).collect()
}

/// The box round a ring: its least and its greatest corner.
fn extent(ring: &[P2]) -> [P2; 2] {
    ring.iter().fold([P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY)], |[lo, hi], q| {
        [P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1))]
    })
}

fn meet([a, b]: &[P2; 2], [lo, hi]: &[P2; 2]) -> bool {
    !(b.0 < lo.0 || a.0 > hi.0 || b.1 < lo.1 || a.1 > hi.1)
}

/// Detail fills can be only a few millimetres wide. Discarding a square
/// millimetre of every clipped triangle can remove entire corners.
pub fn subtract_hole(rings: &[Vec<P2>], hole: &[P2], paper: bool) -> Vec<Vec<P2>> {
    // A piece clear of the hole's piece's box is left whole, without cutting it (a big concave ring and a big concave hole make
    // hundreds of pieces each, and cutting each by each is cubic).
    let holes: Vec<_> = convex_pieces(hole).into_iter().map(|p| (extent(&p), p)).collect();
    rings
        .iter()
        .flat_map(|r| {
            holes.iter().fold(convex_pieces(r), |parts, (reach, piece)| {
                parts
                    .into_iter()
                    .flat_map(|p| {
                        if !meet(&extent(&p), reach) {
                            Some(p).filter(|p| p.len() >= 3 && (paper || geom::area(p).abs() > 1.0)).into_iter().collect::<Vec<_>>()
                        } else if paper {
                            geom::subtract_convex(&p, piece)
                        } else {
                            split(p, piece).1
                        }
                    })
                    .collect()
            })
        })
        .collect()
}

/// The underside of roof or floor `id` over `q`, if it's over `q`.
pub fn underside(m: &Model, id: Id, q: P2) -> Option<f64> {
    Bound::of(m, Some(m.guid(id)), false, f64::NAN).over(q).map(|p| p.at(q))
}

/// Project the upward faces of a freestanding canopy. Its own operands
/// could depend on the very wall being trimmed. Exclude such placements
/// before evaluating any geometry, including while checking a new file.
fn canopy(m: &Model, e: &Element) -> Option<Vec<(Vec<P2>, Plane)>> {
    // The top follows the entire generating skin. Contact with the
    // supported wall can then consume part of that skin in the final solid.
    let (parts, placement) = match e {
        Element::Component(c) if c.host.is_none() && c.adaptive.is_none() && c.solid_cuts.is_empty() => {
            (m.derived.shape(m, &m.uncut_shape_key(c), || Ok(std::sync::Arc::new(m.uncut_pieces(c)))).ok()?, m.component_placement(c))
        }
        Element::Shell(s) if s.solid_cuts.is_empty() => (s.whole(m).ok()?, crate::component_geometry::Built::placement(s, m)),
        _ => return None,
    };
    let [part] = parts.as_slice() else { return None };
    let mut faces: Vec<(Vec<P2>, Plane)> = Vec::new();
    for tri in &part.tris {
        let t = tri.map(|q| placement.place(q));
        let footprint = t.map(|[x, y, _]| P2(x, y));
        let area = geom::area(&footprint);
        if area <= 1e-6 {
            continue;
        }
        let Some(p) = Plane::of(&t) else { continue };
        // Most extruded skins have two triangles per strip. Use the
        // complete convex face, without extending it across a corner.
        if let Some((prev, plane)) = faces.last_mut()
            && prev.len() == 3
            && t.iter().all(|q| (plane.at(P2(q[0], q[1])) - q[2]).abs() < 1e-5)
        {
            let hull = geom::hull(prev.iter().copied().chain(footprint).collect());
            if hull.len() == 4 && (geom::area(&hull).abs() - geom::area(prev) - area).abs() < 1e-4 {
                *prev = if geom::area(&hull) < 0. { hull.into_iter().rev().collect() } else { hull };
                continue;
            }
        }
        // A wall intersection subdivides the footprint on each face.
        // Keep this operation bounded for complex imported meshes.
        if faces.len() >= 512 {
            return None;
        }
        faces.push((footprint.to_vec(), p));
    }
    if let Element::Shell(shell) = e {
        spring::exposed_panels(shell, &mut faces);
    }
    (!faces.is_empty()).then_some(faces)
}

impl Model {
    /// A top trim can lower the wall but never raise it above its nominal height.
    pub fn can_trim_wall(&self, id: Id) -> bool {
        match self.elements.get(id) {
            Some(Element::Roof(_) | Element::Floor(_)) => true,
            Some(e @ (Element::Component(_) | Element::Shell(_))) => canopy(self, e).is_some(),
            _ => false,
        }
    }
}

/// A structural roof skin wins only against strictly lower, known wall priorities.
/// Re-evaluate the joint after edits, keeping the height limit on both faces of a pitched roof.
pub(crate) fn roof_outranks(m: &Model, w: &Wall, roof: &crate::model::Roof) -> bool {
    let priority = |l: &Layer| m.materials.get(&l.material)?.building.as_ref().map(|b| b.priority);
    let (Some(roof), Some(wall)) = (m.types.roof.get(&roof.type_name), m.types.wall.get(&w.type_name)) else { return false };
    let Some(core) = roof.layers.iter().filter(|l| l.function == Function::Structure).filter_map(priority).max() else { return false };
    !wall.layers.is_empty() && wall.layers.iter().all(|l| priority(l).is_some_and(|p| p < core))
}

fn trim_limit(m: &Model, w: &Wall) -> Bound {
    if !w.top_cuts.is_empty() {
        return top_cuts::limit(m, w);
    }
    let own = m.own_top(w);
    let Some(target) = w.attach_top.filter(|_| w.trim_top) else {
        return Bound::of(m, w.attach_top, false, own);
    };
    let faces = match m.elements.get(target) {
        Some(e @ (Element::Component(_) | Element::Shell(_))) => canopy(m, e).unwrap_or_default(),
        Some(Element::Roof(r)) if roof_outranks(m, w, r) => Bound::of(m, Some(target), false, own).regions,
        _ => Bound::of(m, Some(target), true, own).regions,
    };
    let regions = faces
        .into_iter()
        .filter_map(|(r, p)| {
            let part = geom::clip(&r, |q| own - p.at(q));
            (part.len() >= 3 && geom::area(&part) > 1e-6).then_some((part, p))
        })
        .collect();
    Bound { regions, own }
}

/// A wall's base and top: what it's attached to, or a level plane.
fn bounds(m: &Model, w: &Wall) -> (Bound, Bound) {
    (Bound::of(m, w.attach_base, true, m.own_base(w)), trim_limit(m, w))
}

/// A wall's base under the point `s` mm along its centre line.
pub fn base_at(m: &Model, w: &Wall, s: f64) -> f64 {
    bounds(m, w).0.at(w.axis().at(s, centre(m, w)))
}

/// A wall's top over plan point `q`: what it's attached to there, else its own top.
pub(crate) fn top_over(m: &Model, w: &Wall, q: P2) -> f64 {
    bounds(m, w).1.at(q)
}

/// A wall's top over the point `s` mm along its centre line: of an edited profile, the highest it reaches there.
pub fn top_at(m: &Model, w: &Wall, s: f64) -> f64 {
    if let Some(up) = profile::top_at(w, s) {
        return m.own_base(w) + up;
    }
    bounds(m, w).1.at(w.axis().at(s, centre(m, w)))
}

/// Along the line `off` mm to the left of straight wall `w`'s location line, from `s0` to `s1`: its base (with `top`, its
/// top) as straight pieces `[from, to, height at from, height at to]`, in order, a new one wherever it changes plane.
pub fn profile(m: &Model, w: &Wall, top: bool, off: f64, s0: f64, s1: f64) -> Vec<[f64; 4]> {
    let (base, up) = bounds(m, w);
    let bound = if top { up } else { base };
    let axis = w.axis();
    let (p, q) = (axis.at(s0, off), axis.at(s1, off));
    let mut cuts = vec![s0, s1];
    for (ring, _) in &bound.regions {
        cuts.extend(geom::ring_edges(ring).filter_map(|(a, b)| geom::crossing(p, q, a, b)).map(|t| s0 + t * (s1 - s0)));
    }
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let mut out: Vec<[f64; 4]> = Vec::new();
    for pair in cuts.windows(2) {
        let &[a, b] = pair else { continue };
        let plane = bound.over(axis.at((a + b) / 2.0, off)).unwrap_or(Plane::flat(bound.own));
        let (za, zb) = (plane.at(axis.at(a, off)), plane.at(axis.at(b, off)));
        // One piece on with the last where it goes on in the same line.
        match out.last_mut() {
            Some(last) if (last[3] - za).abs() < 1e-6 && ((last[3] - last[2]) / (last[1] - last[0]) - (zb - za) / (b - a)).abs() < 1e-9 => {
                [last[1], last[3]] = [b, zb];
            }
            _ => out.push([a, b, za, zb]),
        }
    }
    out
}

/// A wall's lowest base and highest top along its faces and its centre line, where what it's
/// attached to bends (sampled: a ridge along it may fall between samples).
pub fn heights(m: &Model, w: &Wall) -> (f64, f64) {
    if !w.top_cuts.is_empty() {
        return (m.own_base(w), top_cuts::highest(m, w));
    }
    if let Some((lo, hi)) = profile::extent(w) {
        let base = m.own_base(w);
        return (base + lo, base + hi);
    }
    if w.attach_base.is_none() && w.attach_top.is_none() {
        return (m.own_base(w), m.own_top(w));
    }
    let (base, top) = bounds(m, w);
    let (axis, (ext, int)) = (w.axis(), faces(m, w));
    let len = axis.length();
    let pts: Vec<P2> =
        [ext, (ext + int) / 2.0, int].iter().flat_map(|off| (0..=32).map(move |i| axis.at(len * f64::from(i) / 32.0, *off))).collect();
    let lo = pts.iter().map(|q| base.at(*q)).fold(f64::INFINITY, f64::min);
    let hi = pts.iter().map(|q| top.at(*q)).fold(f64::NEG_INFINITY, f64::max);
    (lo, hi)
}

/// A door's or a window's hole in its host wall, in the wall's own frame: `s0..s1` along its axis,
/// its centre line at 0, and `bottom..top` above z 0, its base plus the opening's sill.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Hole {
    pub s0: f64,
    pub s1: f64,
    pub bottom: f64,
    pub top: f64,
}

/// The hole `o` cuts in wall `w`: its type's width either side of its middle and its height above its bottom
/// (`Model::opening_middle`). Which jamb a leaf is hinged on, and which way it opens, is the opening's, not the hole's.
pub fn hole(m: &Model, w: &Wall, e: &Element, o: &Opening) -> Option<Hole> {
    let t = m.opening_type(e)?;
    let (middle, sill) = m.opening_middle(o);
    let bottom = m.own_base(w) + sill;
    Some(Hole { s0: middle - t.width / 2.0, s1: middle + t.width / 2.0, bottom, top: bottom + t.height })
}

/// A column's base and top: what it's attached to, or a level plane.
fn column_bounds(m: &Model, col: &crate::model::Column) -> (Bound, Bound) {
    (Bound::of(m, col.attach_base, true, m.column_own_base(col)), Bound::of(m, col.attach_top, false, m.column_own_top(col)))
}

/// A column's lowest base and highest top over its outline, where what it's attached to bends.
pub(crate) fn column_heights(m: &Model, e: &Element, col: &crate::model::Column) -> (f64, f64) {
    if col.attach_base.is_none() && col.attach_top.is_none() {
        return (m.column_own_base(col), m.column_own_top(col));
    }
    let (base, top) = column_bounds(m, col);
    let mut pts = m.column_outline(e);
    pts.push(col.at);
    let lo = pts.iter().map(|q| base.at(*q)).fold(f64::INFINITY, f64::min);
    let hi = pts.iter().map(|q| top.at(*q)).fold(f64::NEG_INFINITY, f64::max);
    (lo, hi)
}

/// Stepped columns use one prism per section. For an attached column the
/// outline is cut where its support or upper bound changes plane.
pub fn column_prisms(m: &Model, e: &Element) -> Vec<Prism> {
    if let Some(tiers) = m.column_tiers(e) {
        return tiers
            .into_iter()
            .map(|(ring, lo, hi)| Prism { ring, bottom: Plane::flat(lo), top: Plane::flat(hi), curve: None, section_skin: None })
            .collect();
    }
    let Some(col) = e.column().filter(|c| c.attach_base.is_some() || c.attach_top.is_some()) else { return Vec::new() };
    let (base, top) = column_bounds(m, col);
    // A tube's pieces round its hole, as an unattached one's are.
    let pieces = if matches!(e, Element::Column(_)) { vec![m.column_outline(e)] } else { m.column_pieces(e) };
    let mut out = Vec::new();
    for outline in pieces {
        for (part, bottom) in base.parts(outline) {
            for (ring, up) in top.parts(part) {
                out.push(Prism { ring, bottom, top: up, curve: None, section_skin: None });
            }
        }
    }
    out
}

/// The sides of the notches wall `id`'s doors and windows cut where they rise past its top, as Revit lets them: a line across
/// the wall from face to face at each jamb whose head reaches the top there, which a plan seeing the wall from above draws.
pub fn notches(m: &Model, id: Id) -> Vec<[P2; 2]> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    let guid = m.guid(id);
    let (axis, (ext, int)) = (w.axis(), faces(m, w));
    let mut out = Vec::new();
    for e in m.lookup().referrers(&guid).filter_map(|k| m.elements.get(k)) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let Some(h) = hole(m, w, e, o).filter(|_| o.host == guid) else { continue };
        for s in [h.s0, h.s1] {
            if (0.0..=axis.length()).contains(&s) && h.bottom < top_at(m, w, s) && h.top >= top_at(m, w, s) - 1e-6 {
                out.push([axis.at(s, int), axis.at(s, ext)]);
            }
        }
    }
    out
}

/// A part of a wall's solid: a ring in plan, from a bottom plane up to a top one; of a curved wall,
/// with its centre and its centre line's radius.
#[derive(Debug, PartialEq)]
pub struct Prism {
    /// Contour in the swept type section, for its building material.
    pub section_skin: Option<usize>,
    pub ring: Vec<P2>,
    pub bottom: Plane,
    pub top: Plane,
    pub curve: Option<(P2, f64)>,
}

/// A prism's volume, mm³: signed triangles of its plan ring times their mean height between the planes.
pub fn prism_volume(p: &Prism) -> f64 {
    let Some(&o) = p.ring.first() else { return 0.0 };
    let rise = |q| p.top.at(q) - p.bottom.at(q);
    p.ring.windows(2).skip(1).map(|w| (w[0] - o).cross(w[1] - o) / 2.0 * (rise(o) + rise(w[0]) + rise(w[1])) / 3.0).sum::<f64>().abs()
}

/// Wall `id` as prisms: its outline cut across where its doors and windows start and end (with
/// `openings`) and along an arc into short straight pieces, each piece from its base up to its
/// top less the openings over it, cut where what it's attached to changes plane. An opening whose object cuts its wall
/// with voids of its own ([`host_voids_in`]) leaves no rectangle: the voids cut what is left, as the 3D view's solids do.
pub fn prisms(m: &Model, id: Id, openings: bool) -> Vec<Prism> {
    prisms_in(m, id, openings, None)
}

pub fn prisms_in(m: &Model, id: Id, openings: bool, index: Option<&Index>) -> Vec<Prism> {
    body_prisms(m, id, index, openings, true, Purpose::Model)
}

#[derive(Clone, Copy)]
pub(crate) enum Purpose {
    Model,
    Framed,
    Takeoff { ends: [Option<MeasuredEnd>; 2], envelopes: bool },
    Splay([P2; 4]),
}

/// Use the same partition for both gross and net measurements. For
/// unallocated mitres keep the equivalent length of the model body.
pub(crate) fn takeoff(m: &Model, id: Id) -> Purpose {
    if let Some(purpose) = splay::takeoff(m, id) {
        return purpose;
    }
    if let Some(purpose) = overlap::takeoff(m, id) {
        return purpose;
    }
    let ends = [false, true].map(|end| measured_end(m, id, end));
    // At a crossing a low strip can reach one face but not the other.
    // The volume divided by thickness then measures neither face.
    let crossing =
        m.wall(id).is_some_and(|w| active_cuts(m, id, &[], &w.contacts, None).any(|g| m.wall(g).is_some_and(|o| centred_pair(w, o))));
    if ends.iter().any(Option::is_some) || crossing {
        Purpose::Takeoff { ends, envelopes: crossing && measured_envelopes(m, id) }
    } else {
        Purpose::Model
    }
}

pub(crate) fn body_prisms(m: &Model, id: Id, index: Option<&Index>, openings: bool, voided: bool, purpose: Purpose) -> Vec<Prism> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    let mut parts = prisms_holed(m, id, openings, voided, index, purpose);
    if w.trim_top {
        spring::trim(m, id, w, &mut parts, index);
    }
    slab_seats(m, id, w, wall_seats(m, id, w, parts, index), index)
}

/// The host at the stage when its openings are made. Contacts with
/// storey slabs happen later and do not shorten an opening's reveal.
pub(crate) fn opening_host(m: &Model, id: Id) -> Vec<Prism> {
    prisms_holed(m, id, false, true, None, Purpose::Model)
}

/// The doors and windows in wall `id`, in order of id: the openings `index` lists in it, or the wall's referrers in the
/// model's lookup that are hosted by it (a wall schedule asked every element for each wall's, which was walls × elements).
pub fn openings_of<'a>(m: &'a Model, id: Id, index: Option<&'a Index>) -> Box<dyn Iterator<Item = &'a Element> + 'a> {
    let guid = m.guid(id);
    match index {
        Some(index) => Box::new(index.openings(guid).iter().filter_map(|id| m.elements.get(*id))),
        None => {
            let hosted: Vec<&Element> = m
                .lookup()
                .referrers(&guid)
                .filter_map(|k| m.elements.get(k))
                .filter(|e| matches!(e, Element::Door(o) | Element::Window(o) if o.host == guid))
                .collect();
            Box::new(hosted.into_iter())
        }
    }
}

/// The saved relationship identifies a potential contact. Re-evaluate the winner after
/// edits to the materials, the layers or the view. A directed subtraction is independent.
fn construction_priority(m: &Model, e: &Element) -> Option<u16> {
    let single = |category, name: &str| {
        let [skin] = m.type_layers(category, name) else { return None };
        Some(skin.material.as_str())
    };
    let material = match e {
        Element::Wall(w) => single("wall", &w.type_name)?,
        Element::Floor(f) => single("floor", &f.type_name)?,
        Element::Beam(_) => m.run_type(e)?.material.as_str(),
        _ => m.column_type(e)?.material.as_str(),
    };
    Some(m.materials.get(material)?.building.as_ref()?.priority)
}

/// A supporting wall wins a tie with the finish over it. Resolve the
/// reverse side of the attachment at evaluation time, so moving either
/// participant or changing its building material updates the joint.
pub(crate) fn shell_supports(m: &Model, shell: &crate::shells::Shell) -> Vec<Id> {
    let core = shell.core(m).and_then(|l| m.materials.get(&l.material)).and_then(|x| x.building.as_ref());
    let Some(priority) = core.map(|b| b.priority) else { return Vec::new() };
    let mut supports = Vec::new();
    for &id in m.lookup().trimmed_walls.iter() {
        let Some(e @ Element::Wall(w)) = m.elements.get(id) else { continue };
        let Some(target) = w.attach_top.and_then(|g| m.elements.id(g)) else { continue };
        if matches!(m.elements.get(target), Some(Element::Shell(s)) if std::ptr::eq(s, shell))
            && joins_automatically(e)
            && m.layers_join(0, id, target)
            && w.arc == 0.
            && w.slant == 0.
            && w.profile.is_empty()
            && w.plan_profile.is_empty()
            && w.attach_base.is_none()
            && w.solid_cuts.is_empty()
            && m.types.wall.get(&w.type_name).is_some_and(|t| t.wall_section.is_none() && t.curtain.is_none())
            && construction_priority(m, e).is_some_and(|p| p >= priority)
        {
            supports.push(id);
        }
    }
    supports
}

/// The nominal prism stops at the wall's own height. Evaluating its
/// trimmed top here would feed the result back to its defining shell.
pub(crate) fn support_prism(m: &Model, id: Id) -> Option<Vec<[[f64; 3]; 3]>> {
    let wall = m.wall(id)?;
    let axis = wall.axis();
    let (outer, inner) = faces(m, wall);
    let (base, top) = (m.own_base(wall), m.own_top(wall));
    if top <= base || outer <= inner {
        return None;
    }
    let points = std::array::from_fn(|i| {
        let along = if matches!(i % 4, 1 | 2) { axis.length() } else { 0. };
        let q = axis.at(along, if i % 4 < 2 { inner } else { outer });
        [q.0, q.1, if i < 4 { base } else { top }]
    });
    Some(crate::view3d::box_triangles(&points))
}

// A polygon has drawn ends, so it opts out of automatic end mitres.
// Its body still participates in layer and material priority contacts.
fn joins_as_solid(w: &Wall) -> bool {
    w.panel_of.is_none() && (w.join || !w.plan_profile.is_empty())
}

fn joins_automatically(e: &Element) -> bool {
    match e {
        Element::Wall(w) => joins_as_solid(w),
        Element::Floor(_) => true,
        Element::Beam(r) => r.join && r.imported.is_none(),
        Element::Column(c) | Element::StructuralColumn(c) => c.attach_base.is_none() && c.attach_top.is_none(),
        _ => false,
    }
}

fn centred_pair(w: &Wall, other: &Wall) -> bool {
    matches!((w.takeoff_order, other.takeoff_order), (Some([a, _]), Some([b, _])) if a == b)
        && [w, other].iter().all(|a| a.location == Location::Centre && a.reference_offset == 0. && a.arc == 0. && a.plan_profile.is_empty())
        && (w.type_name != other.type_name || (w.end - w.start).unit().dot((other.end - other.start).unit()).abs() < 1e-8)
}

/// Equal priority preserves the saved wall ordering, with columns before slabs, walls and beams.
fn contact(m: &Model, host: Id, operator: Guid, index: Option<&Index>) -> Option<bool> {
    let other = m.elements.id(operator)?;
    let (a, b) = (m.elements.get(host)?, m.elements.get(other)?);
    // Beam-to-beam joints are resolved on the axes before sweeping.
    if matches!(b, Element::Beam(_)) {
        return None;
    }
    if !joins_automatically(a) || !joins_automatically(b) || !m.layers_join(index.map_or(0, |i| i.combination), host, other) {
        return None;
    }
    if let (Element::Wall(a), Element::Wall(b)) = (a, b)
        && centred_pair(a, b)
        && !reference_segments_meet(a, b)
    {
        return None;
    }
    Some(match (construction_priority(m, a), construction_priority(m, b)) {
        (Some(left), Some(right)) => right >= left,
        _ => true,
    })
}

pub(crate) fn active_cuts<'a>(
    m: &'a Model,
    id: Id,
    explicit: &'a [Guid],
    contacts: &'a [Guid],
    index: Option<&'a Index>,
) -> impl Iterator<Item = Guid> + 'a {
    explicit
        .iter()
        .copied()
        .chain(contacts.iter().copied().filter(move |g| !explicit.contains(g) && contact(m, id, *g, index) == Some(true)))
}

/// Inferred pairs contain only new columns. They cannot introduce
/// dependencies in the ordered evaluation of wall and slab operators.
pub(crate) fn cuts_with_columns<'a>(
    m: &'a Model,
    id: Id,
    explicit: &'a [Guid],
    contacts: &'a [Guid],
    index: Option<&'a Index>,
) -> impl Iterator<Item = Guid> + 'a {
    let saved = active_cuts(m, id, explicit, contacts, index);
    let pairs = m.derived.column_contacts(m);
    let new = (0..pairs.columns(id).len()).map(move |i| pairs.columns(id)[i]).filter(move |&g| {
        m.elements.get(id).and_then(|e| construction_priority(m, e)).is_some()
            && m.elements.get(g).and_then(|e| construction_priority(m, e)).is_some()
            && contact(m, id, g, index) == Some(true)
    });
    saved.chain(new)
}

/// When a stronger wall or slab takes material from a column, the shared volume
/// belongs to the host. An empty result means the entire column was consumed.
pub fn column_after_contacts(m: &Model, id: Id, e: &Element, index: Option<&Index>) -> Option<Vec<Prism>> {
    let col = e.column()?;
    if m.column_type(e)?.profile.is_some() || !joins_automatically(e) || construction_priority(m, e).is_none() {
        return None;
    }
    let guid = m.guid(id);
    let mut body = None;
    let pairs = m.derived.column_contacts(m);
    let db = m.lookup();
    let inferred = pairs.hosts(id);
    let recorded = db.referrers(&guid).filter(|host| !inferred.contains(host));
    for host in recorded.chain(inferred.iter().copied()) {
        let Some(target) = m.elements.get(host) else { continue };
        let (contacts, cuts) = match target {
            Element::Wall(w) => (&w.contacts, &w.solid_cuts),
            Element::Floor(f) if f.shape.is_empty() && f.upward_cuts.is_empty() => (&f.contacts, &f.solid_cuts),
            _ => continue,
        };
        if (!contacts.contains(&guid) && !inferred.contains(&host)) || cuts.contains(&guid) || contact(m, host, guid, index) != Some(false)
        {
            continue;
        }
        let mut parts = body.take().unwrap_or_else(|| {
            if m.column_type(e).is_some_and(|t| !t.steps.is_empty()) {
                return column_prisms(m, e);
            }
            vec![Prism {
                ring: m.column_outline(e),
                bottom: Plane::flat(m.column_own_base(col)),
                top: Plane::flat(m.column_own_top(col)),
                curve: None,
                section_skin: None,
            }]
        });
        match target {
            Element::Wall(_) => {
                for p in prisms_in(m, host, true, index) {
                    parts = subtract_prism(parts, &p.ring, p.bottom, p.top);
                    if parts.is_empty() {
                        break;
                    }
                }
            }
            Element::Floor(f) => {
                for (ring, bottom, top) in m.floor_prisms_in(Some(host), f, index) {
                    parts = subtract_prism(parts, &ring, bottom, top);
                    if parts.is_empty() {
                        break;
                    }
                }
            }
            _ => {}
        }
        if parts.is_empty() {
            return Some(parts);
        }
        body = Some(parts);
    }
    body
}

/// A beam which has already displaced a wall at a priority junction
/// cannot then be removed by that wall as a solid operator. Keep the
/// explicit link so it works again in a separate intersection group.
pub(crate) fn beam_precedes(m: &Model, wall: Id, beam: Id, index: Option<&Index>) -> bool {
    let Some(w) = m.wall(wall) else { return false };
    let Some(e @ Element::Beam(r)) = m.elements.get(beam) else { return false };
    if !r.join || !joins_as_solid(w) || !m.layers_join(index.map_or(0, |i| i.combination), wall, beam) {
        return false;
    }
    // At a drawn polygon keep to native straight sweeps (including slopes).
    // An imported mesh or a segmented arc has no single sweep to intersect.
    if !w.join && (r.rise != 0. || r.plan_arc != 0. || r.imported.is_some()) {
        return false;
    }
    let [skin] = m.type_layers("wall", &w.type_name) else { return false };
    let Some(t) = m.run_type(e) else { return false };
    let priority = |name: &str| m.materials.get(name)?.building.as_ref().map(|b| b.priority);
    matches!((priority(&t.material), priority(&skin.material)), (Some(a), Some(b)) if a >= b)
}

// Reject distant slabs before building openings and height-dependent
// corners. A mitre may extend past either endpoint, so only reject on
// the transverse axis of a straight wall. A drawn footprint already
// includes both ends. Leave curved and leaning walls to the solid test.
fn crosses_wall_strip(m: &Model, w: &Wall, [x, y, u, v]: [f64; 4]) -> bool {
    if w.slant != 0. || w.arc != 0. {
        return true;
    }
    if !w.plan_profile.is_empty() {
        return plan_box(footprint(w).into_iter()).is_some_and(|[l, b, r, t]| l < u && b < v && r > x && t > y);
    }
    let n = (w.end - w.start).unit().perp();
    let (ext, int) = faces(m, w);
    let mid = (P2((x + u) * 0.5, (y + v) * 0.5) - w.start).dot(n);
    let half = ((u - x) * n.0.abs() + (v - y) * n.1.abs()) * 0.5;
    mid + half >= int - TOL && mid - half <= ext + TOL
}

/// Seats for intersecting beams in a single-layer slab, and for the stronger layers of the walls in any.
pub(crate) fn floor_seats(
    m: &Model,
    id: Id,
    f: &crate::model::Floor,
    index: Option<&Index>,
    include_walls: bool,
) -> Vec<(Vec<P2>, Plane, Plane)> {
    let layers = slab_layers::SlabLayers::new(m, f);
    let Some(weakest) = layers.values().min() else { return Vec::new() };
    let Some(&first) = f.boundary.first() else { return Vec::new() };
    let (top, depth) = (m.floor_top(f), m.floor_depth(f));
    let mut b = [first.0, first.1, first.0, first.1];
    let (mut lo, mut hi) = (top.at(first) - depth, top.at(first));
    for &p in &f.boundary {
        b = [b[0].min(p.0), b[1].min(p.1), b[2].max(p.0), b[3].max(p.1)];
        lo = lo.min(top.at(p) - depth);
        hi = hi.max(top.at(p));
    }
    // A beam meets a slab of one layer.
    let one = slab_priority(m, f);
    let nearby = match (one, index) {
        (None, _) => Vec::new(),
        (_, Some(i)) => i.runs_near_box(b, 0., lo, hi),
        _ => RunsNear::new(m).runs_near_box(b, 0., lo, hi),
    };
    let mut out = Vec::new();
    for beam in nearby {
        let Some(e @ Element::Beam(r)) = m.elements.get(beam) else { continue };
        if !r.join || r.rise != 0. || r.plan_arc != 0. || !m.layers_join(index.map_or(0, |i| i.combination), id, beam) {
            continue;
        }
        let Some(t) = m.run_type(e) else { continue };
        if t.round
            || t.profile.is_some()
            || m.materials.get(&t.material).and_then(|v| v.building.as_ref()).is_none_or(|v| one.is_none_or(|slab| v.priority < slab))
        {
            continue;
        }
        let Some(g) = m.run_geom(e) else { continue };
        let mut seat = |(ring, under, over): (Vec<P2>, Plane, Plane)| {
            if ring.iter().all(|p| p.0 <= b[0])
                || ring.iter().all(|p| p.0 >= b[2])
                || ring.iter().all(|p| p.1 <= b[1])
                || ring.iter().all(|p| p.1 >= b[3])
                || ring.iter().all(|&p| over.at(p) <= top.at(p) - depth + 1e-5)
                || ring.iter().all(|&p| under.at(p) >= top.at(p) - 1e-5)
            {
                return;
            }
            out.push((ring, under, over));
        };
        if let Some(joint) = crate::runs::beam::mitre(m, beam, &g, index) {
            joint.seats(&g).into_iter().for_each(seat);
        } else {
            seat(g.prism());
        }
    }
    if include_walls && f.upward_cuts.is_empty() {
        let reach = m.types.wall.values().map(|t| t.thickness).fold(0., f64::max);
        for wall in m.lookup().walls_near_at(&[(b, lo, hi)], reach) {
            let Some(Element::Wall(w)) = m.elements.get(wall).filter(|e| joins_automatically(e)) else { continue };
            if (w.attach_top.is_none() && m.own_top(w) <= lo + 1e-5)
                || (w.attach_base.is_none() && m.own_base(w) >= hi - 1e-5)
                || !crosses_wall_strip(m, w, b)
                || !m.layers_join(index.map_or(0, |i| i.combination), id, wall)
                || f.solid_cuts.contains(&m.guid(wall))
            {
                continue;
            }
            let skins = slab_layers::WallLayers::new(m, w);
            if !skins.values().any(|p| p > weakest) {
                continue;
            }
            // Use the wall before its slab seats. Only stronger skins can
            // remove volume here. A tie belongs to the slab.
            let parts = prisms_holed(m, wall, true, false, index, Purpose::Model);
            for p in wall_seats(m, wall, w, parts, index) {
                if p.ring.iter().all(|q| q.0 <= b[0])
                    || p.ring.iter().all(|q| q.0 >= b[2])
                    || p.ring.iter().all(|q| q.1 <= b[1])
                    || p.ring.iter().all(|q| q.1 >= b[3])
                    || p.ring.iter().all(|&q| p.top.at(q) <= top.at(q) - depth + 1e-5)
                    || p.ring.iter().all(|&q| p.bottom.at(q) >= top.at(q) - 1e-5)
                {
                    continue;
                }
                out.extend(slab_layers::taken(&skins, &layers, top, p));
            }
        }
    }
    out
}

/// A beam side is eligible only when its plane crosses the finish
/// within joining tolerance at both ends. Retain the actual side
/// triangles so a parallel recess cannot be counted along with it.
pub(crate) struct BeamSide {
    origin: P2,
    normal: P2,
    triangles: Vec<[P2; 3]>,
}

impl BeamSide {
    fn new(m: &Model, w: &Wall, g: &crate::runs::Geom, cuts: &[Vec<[crate::view3d::P3; 3]>]) -> Option<Self> {
        if cuts.is_empty()
            || w.takeoff_order.is_none()
            || w.arc != 0.
            || w.slant != 0.
            || !w.plan_profile.is_empty()
            || m.types.wall.get(&w.type_name)?.wall_section.is_some()
            || g.round
            || g.in_plan
            || g.width <= TOL
            || g.width >= m.thickness(w) - TOL
        {
            return None;
        }
        let [a, b] = [g.a, g.b].map(|p| P2(p[0], p[1]));
        let axis = (w.end - w.start).unit();
        let left = axis.perp();
        let outward = (b - a).unit().perp();
        let normal = if outward.dot(left) < 0. { outward * -1. } else { outward };
        let offset = normal * (g.width * 0.5);
        let distance = |p: P2| (p + offset - w.start).dot(left) - faces(m, w).0;
        let (x, y) = (distance(a), distance(b));
        if x.abs().max(y.abs()) > TOL || x * y > 0. || a.dist(b) <= TOL {
            return None;
        }
        // An intersection beyond the actual length of this wall is not a contact.
        if x != y {
            let crossing = (a + offset + (b - a) * (x / (x - y)) - w.start).dot(axis);
            if !(0. ..=w.start.dist(w.end)).contains(&crossing) {
                return None;
            }
        }
        let mut face = Self { origin: a + offset, normal, triangles: Vec::new() };
        for tri in cuts.iter().flatten() {
            if let Some(side) = face.project(tri)
                && geom::area(&side).abs() > 1e-6
            {
                face.triangles.push(side);
            }
        }
        (!face.triangles.is_empty()).then_some(face)
    }

    fn project(&self, tri: &[crate::view3d::P3; 3]) -> Option<[P2; 3]> {
        let at = tri.map(|[x, y, _]| P2(x, y) - self.origin);
        if at.iter().any(|&p| p.dot(self.normal).abs() > 0.001) {
            return None;
        }
        Some(std::array::from_fn(|i| P2(at[i].dot(self.normal.perp()), tri[i][2])))
    }

    fn covers(&self, tri: &[crate::view3d::P3; 3]) -> bool {
        let Some(side) = self.project(tri) else { return false };
        let inside = |&p: &P2| {
            self.triangles.iter().any(|t| geom::contains(t, p) || geom::ring_edges(t).any(|(a, b)| geom::dist_to_segment(p, a, b) <= 0.001))
        };
        side.iter().all(inside) && inside(&((side[0] + side[1] + side[2]) * (1. / 3.)))
    }
}

/// Use the uncut sweep here. Its own operators can depend on this wall.
/// A later solid operation must not feed back into the automatic join.
pub(crate) fn beam_seats(m: &Model, id: Id, index: Option<&Index>) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    collect_seats(m, id, index, None)
}

pub(crate) fn collect_seats(
    m: &Model,
    id: Id,
    index: Option<&Index>,
    mut sides: Option<&mut Vec<BeamSide>>,
) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if !joins_as_solid(w) || m.type_layers("wall", &w.type_name).len() != 1 {
        return Vec::new();
    }
    let bounds = if w.plan_profile.is_empty() { reach(m, w) } else { plan_box(footprint(w).into_iter()) };
    let Some(b) = bounds else { return Vec::new() };
    let (lo, hi) = (m.base_z(w), m.top_z(w));
    let nearby = match index {
        Some(i) => i.runs_near_box(b, 0., lo, hi),
        None => RunsNear::new(m).runs_near_box(b, 0., lo, hi),
    };
    let mut out = Vec::new();
    for beam in nearby {
        if !beam_precedes(m, id, beam, index) {
            continue;
        }
        let Some(e) = m.elements.get(beam) else { continue };
        let Some(g) = m.run_geom(e) else { continue };
        let first = out.len();
        if g.half_angle == 0. {
            let Some(Element::Beam(r)) = m.elements.get(beam) else { continue };
            let mut plain = r.clone();
            plain.solid_cuts.clear();
            let solids = crate::view3d::solids_in(m, &[(beam, &Element::Beam(plain))], index);
            for solid in solids {
                let tris = solid.triangles();
                if !tris.is_empty()
                    && (0..2).all(|k| tris.iter().flatten().any(|p| p[k] > b[k]) && tris.iter().flatten().any(|p| p[k] < b[k + 2]))
                {
                    out.push(tris);
                }
            }
        } else {
            let [a, z] = g.arc_bounds();
            if z[0] <= b[0] || z[1] <= b[1] || a[0] >= b[2] || a[1] >= b[3] || z[2] <= lo || a[2] >= hi {
                continue;
            }
            if w.trim_top {
                out.extend(g.arc_parts(3).into_iter().map(|(tris, _)| tris));
            } else {
                out.push(g.arc_mesh().0);
            }
        }
        if let Some(finish) = sides.as_deref_mut()
            && let Some(side) = BeamSide::new(m, w, &g, &out[first..])
        {
            finish.push(side);
        }
    }
    out
}

/// The voids wall `id`'s doors and windows cut it with, in the model's axes ([`Model::opening_voids`]): those of the
/// openings whose objects have their own, which cut the wall in their shape in place of a rectangle; and those of the
/// components on its faces ([`Model::hosted_voids`]).
pub(crate) fn host_voids_in(m: &Model, id: Id, index: Option<&Index>) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    let mut out = opening_cuts(m, id, index);
    out.extend(wall_operations(m, id, index));
    out
}

fn has_inserts(m: &Model, g: Guid) -> bool {
    m.lookup().referrers(&g).any(|id| match m.elements.get(id) {
        Some(Element::Door(o) | Element::Window(o)) => o.host == g,
        Some(Element::Component(c)) => c.host.is_some(),
        _ => false,
    })
}

/// Ordered automatic crossings partition the construction envelopes. A
/// strip's own crossing does not put its share back into the next wall.
/// Only measure this way for a fully checked chain of plain contacts.
fn measured_envelopes(m: &Model, id: Id) -> bool {
    let Ok(order) = wall_cut_order(m, id) else { return false };
    let Some(host) = m.wall(id) else { return false };
    let [layer] = m.type_layers("wall", &host.type_name) else { return false };
    let mut nested = false;
    for key in order {
        let Some(w) = m.wall(key) else { return false };
        let guid = m.guid(key);
        if !w.solid_cuts.is_empty()
            || w.trim_top
            || w.panel_of.is_some()
            || !m.can_cut_wall(guid)
            || w.level != host.level
            || (m.own_base(w) - m.own_base(host)).abs() >= 0.001
            || !matches!(m.type_layers("wall", &w.type_name), [other] if other.material == layer.material)
            || has_inserts(m, guid)
            || w.contacts.iter().any(|&g| !m.wall(g).is_some_and(|o| centred_pair(w, o)))
        {
            return false;
        }
        if key != id && !w.contacts.is_empty() {
            if !m.derived.column_contacts(m).columns(key).is_empty() || !beam_seats(m, key, None).is_empty() {
                return false;
            }
            nested = true;
        }
    }
    nested
}

pub(crate) fn takeoff_voids(m: &Model, id: Id, purpose: Purpose) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    if matches!(purpose, Purpose::Takeoff { envelopes: true, .. }) {
        // cut_joins supplies the masks for these same contacts.
        opening_cuts(m, id, None)
    } else {
        host_voids_in(m, id, None)
    }
}

/// Operating walls may themselves have hosted openings and other
/// subtractions. Use their finished bodies, starting at the leaves.
fn shaped_cutter(m: &Model, g: Guid) -> bool {
    let Some(w) = m.wall(g) else { return false };
    w.solid_cuts.iter().chain(&w.contacts).any(|&v| m.wall(v).is_some()) || has_inserts(m, g)
}

pub fn wall_cut_order(m: &Model, id: Id) -> Result<Vec<Id>, String> {
    use std::collections::BTreeSet;
    fn visit(m: &Model, id: Id, path: &mut BTreeSet<Id>, done: &mut BTreeSet<Id>, order: &mut Vec<Id>) -> Result<(), String> {
        if path.len() >= 32 || !path.insert(id) {
            return Err(format!("circular or too deeply nested wall subtraction at {id}"));
        }
        let w = m.wall(id).ok_or("missing wall")?;
        let mut unique = BTreeSet::new();
        for &g in w.solid_cuts.iter().chain(w.contacts.iter().filter(|g| !w.solid_cuts.contains(g))) {
            let key = m.elements.id(g).ok_or("missing wall cutter")?;
            if !unique.insert(key) {
                return Err(format!("duplicate wall cutter {key}"));
            }
            match m.elements.get(key) {
                Some(Element::Wall(_)) => {
                    if !done.contains(&key) {
                        visit(m, key, path, done, order)?;
                    }
                }
                Some(Element::Column(_) | Element::StructuralColumn(_)) => (),
                _ => return Err(format!("invalid wall cutter {key}")),
            }
        }
        path.remove(&id);
        done.insert(id);
        order.push(id);
        Ok(())
    }
    let mut order = Vec::new();
    visit(m, id, &mut BTreeSet::new(), &mut BTreeSet::new(), &mut order)?;
    Ok(order)
}

fn opening_cuts(m: &Model, id: Id, index: Option<&Index>) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    let mut out: Vec<_> = openings_of(m, id, index).flat_map(|e| crate::surround::cuts(m, e)).collect();
    out.extend(m.hosted_voids(id).into_iter().flat_map(|(_, v)| v));
    out
}

pub fn wall_operations(m: &Model, id: Id, index: Option<&Index>) -> Vec<Vec<[crate::view3d::P3; 3]>> {
    if !m.wall(id).is_some_and(|w| active_cuts(m, id, &w.solid_cuts, &w.contacts, index).any(|g| shaped_cutter(m, g))) {
        return Vec::new();
    }
    let Ok(order) = wall_cut_order(m, id) else { return Vec::new() };
    let joins = index.map_or(0, |i| i.combination);
    let mut bodies = std::collections::BTreeMap::<Guid, std::sync::Arc<Vec<Vec<[crate::view3d::P3; 3]>>>>::new();
    for key in order {
        let Some(w) = m.wall(key) else { continue };
        let cuts = || -> Vec<_> {
            active_cuts(m, key, &w.solid_cuts, &w.contacts, index).filter_map(|g| bodies.get(&g)).flat_map(|b| b.iter()).cloned().collect()
        };
        if key == id {
            return cuts();
        }
        if shaped_cutter(m, m.guid(key)) {
            let body = crate::solid_cuts::wall_body(m, key, joins, || {
                let mut cuts = cuts();
                cuts.extend(opening_cuts(m, key, index));
                let parts = crate::view3d::cut_wall_body(m, key, index, &cuts, &beam_seats(m, key, index), Purpose::Model);
                parts.iter().map(|s| s.triangles()).filter(|t| !t.is_empty()).collect()
            });
            bodies.insert(m.guid(key), body);
        }
    }
    Vec::new()
}

/// At a right-angle mitre the two bodies share a diagonal. For ordered
/// quantities partition the same envelope on the leading wall's face.
/// Outside the common height the measured wall stops at its own end.
#[derive(Clone, Copy)]
pub(crate) struct EndBand {
    shared: f64,
    bottom: f64,
    top: f64,
}

impl EndBand {
    fn new(m: &Model, wall: &Wall, shared: f64) -> Self {
        Self { shared, bottom: m.base_z(wall), top: m.top_z(wall) }
    }
}

#[derive(Clone, Copy)]
pub(crate) enum MeasuredEnd {
    Inset { primary: EndBand, alternate: Option<EndBand> },
    Lining { strip: EndBand, depth: f64, add: bool },
    Step { inner: P2, above: Option<f64> },
    Lap { inset: f64, joint: lap::Joint },
}

impl MeasuredEnd {
    fn new(m: &Model, wall: &Wall, shared: f64) -> Self {
        Self::Inset { primary: EndBand::new(m, wall, shared), alternate: None }
    }

    fn inset(&self, z: Option<f64>) -> f64 {
        if let Self::Lap { inset, .. } = self {
            return *inset;
        }
        let Self::Inset { primary, alternate } = self else { return 0. };
        let Some(z) = z else { return primary.shared };
        let within = |b: &EndBand| b.bottom <= z && z < b.top;
        if within(primary) { primary.shared } else { alternate.filter(within).map_or(0., |b| b.shared) }
    }
}

/// At an outside bend against a taller wall the two finish strips
/// share a square. The arriving strip stops at the inner face of
/// the departing one. Neither strip takes any of the backing wall.
fn backed_bend(m: &Model, arms: &[Arm], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    const EPS: f64 = 0.001;
    let mut through = arms.iter().filter(|a| a.through);
    let back = through.next()?;
    if through.next()?.id != back.id || through.next().is_some() {
        return None;
    }
    let incoming = arms.iter().find(|a| !a.through && a.at_end)?;
    let outgoing = arms.iter().find(|a| !a.through && !a.at_end)?;
    let (a, b, wall) = (m.wall(incoming.id)?, m.wall(outgoing.id)?, m.wall(back.id)?);
    let width = incoming.thick;
    if !(incoming.mine || outgoing.mine)
        || [a, b, wall].iter().any(|w| !plain(w) || w.location != Location::ExteriorFinish || w.level != wall.level)
        || a.type_name != b.type_name
        || m.type_layers("wall", &a.type_name).len() != 1
        || a.takeoff_order?[0] != b.takeoff_order?[0]
        || a.takeoff_order == b.takeoff_order
        || a.end.dist(b.start) > EPS
        || incoming.way.dot(outgoing.way).abs() > 1e-6
        || incoming.way.cross(outgoing.way) <= 0.
        || back.thick <= width + TOL
        || (m.base_z(a) - m.base_z(wall)).abs() > EPS
        || (m.base_z(b) - m.base_z(wall)).abs() > EPS
        || (m.top_z(a) - m.top_z(b)).abs() > EPS
        || m.top_z(wall) <= m.top_z(a) + TOL
        || [a, b].iter().any(|w| w.start.dist(w.end) <= width + TOL || !w.contacts.is_empty() || !w.solid_cuts.is_empty())
        || [incoming, outgoing].iter().any(|arm| openings_of(m, arm.id, None).next().is_some())
    {
        return None;
    }
    // One arm must run along the outside face, the other away from it.
    // A thick body merely reaching this line from elsewhere is insufficient.
    let axis = wall.axis();
    let (station, offset) = axis.station(a.end);
    let (x, y) = (axis.station(a.start).1, axis.station(b.end).1);
    if offset.abs() > EPS
        || station.min(axis.length() - station) <= width + TOL
        || !(x.abs() <= EPS && y > width + TOL || y.abs() <= EPS && x > width + TOL)
    {
        return None;
    }
    Some(MeasuredEnd::new(m, b, if incoming.mine { width } else { 0. }))
}

/// A finish that continues over a buried return owns the outer strip
/// up to the far face plus its own thickness. Transfer the same strip
/// on both sides of the seam, only over their common height.
fn measured_lining(m: &Model, arms: &[Arm], node: P2) -> Option<MeasuredEnd> {
    // Both ends of the buried square can touch the wide wall's end
    // face. Its first contact need not be the common reference node.
    let mut at =
        arms.iter().filter(|a| !a.through && !a.butts && m.wall(a.id).is_some_and(|w| w.start.dist(node).min(w.end.dist(node)) <= TOL));
    let mut trio = [at.next()?, at.next()?, at.next()?];
    if at.next().is_some() {
        return None;
    }
    trio.sort_by_key(|a| m.wall(a.id).and_then(|w| w.takeoff_order));
    let [cover, lining, stem] = trio;
    let (a, b, c) = (m.wall(cover.id)?, m.wall(lining.id)?, m.wall(stem.id)?);
    let reach = stem.thick + lining.thick;
    if !(lining.mine || cover.mine)
        || !(a.takeoff_order? < b.takeoff_order? && b.takeoff_order? < c.takeoff_order?)
        || cover.at_end == lining.at_end
        || cover.way.dot(lining.way) >= 0.
        || cover.way.cross(lining.way).abs() >= 1e-6
        || cover.thick <= lining.thick + TOL
        || a.start.dist(a.end) <= reach + TOL
        || b.attach_base.is_some()
        || b.attach_top.is_some()
        || c.attach_base.is_some()
        || c.attach_top.is_some()
        || !c.contacts.contains(&m.guid(cover.id))
        || !square_pair(m, a, b)
        || !covers_return(m, m.guid(cover.id), m.guid(stem.id))
    {
        return None;
    }
    let bottom = m.own_base(a).max(m.own_base(b)).max(m.own_base(c));
    let top = m.own_top(a).min(m.own_top(b)).min(m.own_top(c));
    (bottom < top).then_some(MeasuredEnd::Lining { strip: EndBand { shared: reach, bottom, top }, depth: lining.thick, add: lining.mine })
}

/// A narrower stem stops at the run on its side of a T. At heights
/// without that run the other wall and the stem form an ordinary corner.
fn measured_tee(m: &Model, [a, b, c]: [&Arm; 3]) -> Option<MeasuredEnd> {
    let aligned = |x: &Arm, y: &Arm| x.way.dot(y.way) < 0. && x.way.cross(y.way).abs() < 1e-6;
    let (left, right, stem) = if aligned(a, b) {
        (a, b, c)
    } else if aligned(c, a) {
        (c, a, b)
    } else if aligned(c, b) {
        (c, b, a)
    } else {
        return None;
    };
    if stem.way.dot(left.way).abs() >= 1e-6 {
        return None;
    }
    // Both runs start at the outer face, and the entire stem lies
    // on one side of their seam. A centred stem needs a different cap.
    for run in [left, right] {
        if along_arm(stem, run).0.abs() > TOL {
            return None;
        }
    }
    let (near, far) = along_arm(left, stem);
    let (cover, other) = if near.abs() <= TOL {
        (left, right)
    } else if far.abs() <= TOL {
        (right, left)
    } else {
        return None;
    };
    if cover.thick <= stem.thick + TOL {
        return None;
    }
    // A lining on the far side of the seam cannot determine the
    // setback against the thicker wall. Only compare widths there
    // when the covering wall ends and the lining continues.
    let other_leads = if (other.thick - stem.thick).abs() > TOL {
        other.thick > stem.thick
    } else {
        m.wall(other.id)?.takeoff_order? < m.wall(stem.id)?.takeoff_order?
    };
    let (primary, inset, alternate, offset) = if stem.mine {
        let (near, far) = along_arm(stem, other);
        (cover, along_arm(stem, cover).1, other, if other_leads { far } else { near })
    } else {
        // The arms are sorted by angle, so the measured run may be on either side.
        let (run, continuation) = if left.mine { (left, right) } else { (right, left) };
        let (near, far) = along_arm(run, stem);
        (continuation, 0., stem, if cover.mine || other_leads { near } else { far })
    };
    Some(MeasuredEnd::Inset {
        primary: EndBand::new(m, m.wall(primary.id)?, inset),
        alternate: Some(EndBand::new(m, m.wall(alternate.id)?, offset)),
    })
}

/// Two straight reference segments can meet at an end, cross inside
/// both walls, or coincide over part of their length. Testing only the
/// intersection of the infinite lines loses both tees and overlaps.
fn reference_segments_meet(w: &Wall, other: &Wall) -> bool {
    let touches =
        |a: &Wall, b: &Wall| geom::dist_to_segment(a.start, b.start, b.end) <= TOL || geom::dist_to_segment(a.end, b.start, b.end) <= TOL;
    touches(w, other) || touches(other, w) || geom::crossing(w.start, w.end, other.start, other.end).is_some()
}

// Two coincident runs with an active one-way contact supply one arm
// of a square corner. The contact assigns the body to one GUID, but
// the run's first place in the corner order is still the earlier of
// the two. Keep the current arm when measuring it. Editing either
// wall out of coincidence restores both arms.
fn merge_linked_arm(m: &Model, arms: &mut Vec<Arm>, rank: &mut [u32; 2], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    if arms.len() != 3 || arms.iter().any(|a| a.through || a.butts) {
        return None;
    }
    let (i, j) = [(0, 1), (1, 2), (2, 0)].into_iter().find(|&(i, j)| {
        let (a, b) = (&arms[i], &arms[j]);
        a.way == b.way && a.cw == b.cw && a.ccw == b.ccw
    })?;
    let (a, b) = (&arms[i], &arms[j]);
    let (x, y) = (m.wall(a.id)?, m.wall(b.id)?);
    let c = &arms[3 - i - j];
    let z = m.wall(c.id)?;
    let node = |w: &Wall, arm: &Arm| if arm.at_end { w.end } else { w.start };
    if a.way.dot(c.way).abs() >= 1e-6 || !plain(z) || z.takeoff_order.is_none() {
        return None;
    }
    let (first, second) = (x.takeoff_order?, y.takeoff_order?);
    let linked = |host: &Wall, id: Id, peer: Id| {
        let other = m.guid(peer);
        host.contacts.contains(&other) && contact(m, id, other, None) == Some(true)
    };
    if x.type_name != y.type_name
        || x.level != y.level
        || x.location != y.location
        || x.start != y.start
        || x.end != y.end
        || m.base_z(x) != m.base_z(y)
        || m.top_z(x) != m.top_z(y)
        || !plain(x)
        || !plain(y)
        || linked(x, a.id, b.id) == linked(y, b.id, a.id)
    {
        return None;
    }
    let mine = a.mine || b.mine;
    if node(x, a).dist(node(z, c)) > TOL {
        // The return ends on the shared reference line. If that line
        // continues exactly to the far face of the return, the two runs
        // form a tee. Assign the common rectangle to the through run and
        // stop the return at its side. A bevel would charge half to each.
        const EPS: f64 = 0.001;
        let shift = node(z, c) - node(x, a);
        let (near, far) = along_arm(a, c);
        let (lo, hi) = along_arm(c, a);
        if (shift - a.way * c.thick).length() > EPS
            || near.abs() > EPS
            || (far - c.thick).abs() > EPS
            || lo.abs() > EPS
            || (hi - a.thick).abs() > EPS
            || x.start.dist(x.end) <= c.thick + TOL
            || z.start.dist(z.end) <= a.thick + TOL
            || x.type_name != z.type_name
            || z.level != x.level
            || x.contacts.len() + y.contacts.len() != 1
            || !z.contacts.is_empty()
            || [(x, a), (y, b), (z, c)].iter().any(|(w, arm)| {
                let guid = m.guid(arm.id);
                !w.solid_cuts.is_empty() || !w.top_cuts.is_empty() || m.solid_operations.contains_key(&guid) || has_inserts(m, guid)
            })
        {
            return None;
        }
        return Some(if mine { MeasuredEnd::new(m, z, 0.) } else { MeasuredEnd::new(m, x, hi) });
    }
    let remove = if a.mine || (!b.mine && first <= second) { j } else { i };
    arms.remove(remove);
    if mine {
        *rank = first.min(second);
    }
    None
}

/// A low strip can keep the broad run square where the return would
/// otherwise be measured. Only transfer the upper triangle when the
/// run's own two caps prove both boundaries of the shared region.
fn step_above_strip(m: &Model, step: Id, broad: Id, at_end: bool, strip: &Wall, apex: P2) -> Option<f64> {
    const EPS: f64 = 0.001;
    let (w, s) = (m.wall(broad)?, m.wall(step)?);
    let (lo, hi, top) = (m.base_z(w), m.top_z(w), m.top_z(strip));
    if strip.level != w.level
        || strip.location != Location::ExteriorFinish
        || (m.base_z(strip) - lo).abs() > EPS
        || top <= lo + TOL
        || top >= hi - TOL
        || m.thickness(strip) + TOL >= s.start.dist(s.end)
        || (strip.end - strip.start).dot(w.end - w.start) >= 0.
        || openings_of(m, broad, None).next().is_some()
    {
        return None;
    }
    let (inside, outside) = end_across(m, w, at_end);
    let axis = strip.axis();
    for p in [outside, outside + (apex - inside)] {
        let (along, offset) = axis.station(p);
        if offset.abs() > EPS || along <= TOL || along >= axis.length() - TOL {
            return None;
        }
    }
    for wall in [broad, step] {
        if !matches!(cap_heights(m, wall, None).as_slice(), [height] if (height-top).abs() <= EPS) {
            return None;
        }
    }
    let follows = |z, corner: P2| {
        let cap = cap_at(m, broad, at_end, z);
        cap.iter().any(|p| p.dist(outside) <= EPS)
            && cap.iter().any(|p| p.dist(corner) <= EPS)
            && cap.iter().all(|&p| geom::dist_to_segment(p, outside, corner) <= EPS)
    };
    (follows((lo + top) / 2., inside) && follows((top + hi) / 2., apex)).then_some(top)
}

/// Three ordered exterior faces make a step when the two runs share an
/// interior plane. The return then has a triangular footprint. All three
/// walls must use the same apex, including after an edit or a rotation.
fn measured_step(m: &Model, id: Id, end: bool, at: &[Arm], plain: impl Fn(&Wall) -> bool) -> Option<MeasuredEnd> {
    // Location lines merely within the join tolerance are not evidence of
    // a common face. Allow only the precision of source coordinates.
    const EPS: f64 = 0.001;
    let w = m.wall(id)?;
    let node = if end { w.end } else { w.start };
    let width = m.thickness(w);
    let mut candidates = at.iter().filter(|a| {
        !a.mine
            && !a.through
            && m.wall(a.id).is_some_and(|s| {
                let len = s.start.dist(s.end);
                s.location == Location::ExteriorFinish
                    && len > TOL
                    && len + TOL < a.thick
                    && a.thick + TOL < width
                    && node.dist(if end { s.start } else { s.end }) <= EPS
            })
    });
    let step = candidates.next().map_or(id, |a| a.id);
    if candidates.next().is_some() {
        return None;
    }
    let s = m.wall(step)?;
    let depth = m.thickness(s);
    if s.start.dist(s.end) <= TOL || s.start.dist(s.end) + TOL >= depth {
        return None;
    }
    let rank = s.takeoff_order?;
    let [skin] = m.type_layers("wall", &s.type_name) else { return None };
    let (lo, hi) = (m.base_z(s), m.top_z(s));
    let valid = |wall: &Wall| {
        wall.join
            && plain(wall)
            && wall.location == Location::ExteriorFinish
            && wall.level == s.level
            && wall.contacts.is_empty()
            && wall.solid_cuts.is_empty()
            && wall.takeoff_order.is_some_and(|r| r[0] == rank[0])
            && (m.base_z(wall) - lo).abs() <= EPS
            && (m.top_z(wall) - hi).abs() <= EPS
            && matches!(m.type_layers("wall", &wall.type_name), [layer] if layer.material == skin.material)
    };
    if !valid(s) || openings_of(m, step, None).next().is_some() {
        return None;
    }
    let along = (s.end - s.start).unit();
    let mut runs = [None, None];
    let mut cover = None;
    let mut low = None;
    // Inspect both reference nodes, not just the physical arms at this end.
    // A thick body can touch both ends of a short return.
    for other in m.lookup().walls_near_at(&[(crate::derived::axis_box(s), lo, hi)], TOL) {
        let o = m.wall(other)?;
        if other == step || !o.join || !m.layers_join(0, step, other) || !reference_segments_meet(s, o) || !stacked(m, s, o) {
            continue;
        }
        let d = o.end - o.start;
        if d.unit().dot(along).abs() > 1e-6 {
            return None;
        }
        if !valid(o) {
            // The broad and narrow runs must retain their own banded
            // geometry. Only the return can be missing at the bottom.
            if id != step
                || !plain(o)
                || o.takeoff_order.is_none()
                || !o.contacts.is_empty()
                || !o.solid_cuts.is_empty()
                || openings_of(m, other, None).next().is_some()
                || low.replace(o).is_some()
            {
                return None;
            }
            continue;
        }
        let side = if o.end.dist(s.start) <= EPS {
            0
        } else if o.start.dist(s.end) <= EPS {
            1
        } else {
            // A finish can continue flush with the thicker run over the
            // thinner one. Its own rectangular takeoff must stay unchanged.
            if cover.replace(o).is_some() {
                return None;
            }
            continue;
        };
        if m.thickness(o) <= depth + TOL || o.start.dist(o.end) <= depth + TOL || runs[side].replace((other, o)).is_some() {
            return None;
        }
    }
    let [Some((a, first)), Some((b, last))] = runs else { return None };
    if (id != step && id != if end { a } else { b })
        || first.takeoff_order == last.takeoff_order
        || first.takeoff_order == Some(rank)
        || last.takeoff_order == Some(rank)
        || (first.end - first.start).unit().dot((last.end - last.start).unit()) <= 0.
    {
        return None;
    }
    let inner = end_across(m, first, true).0;
    if inner.dist(end_across(m, last, false).0) > EPS {
        return None;
    }
    if let Some(strip) = cover {
        let narrow = if m.thickness(first) < m.thickness(last) { first } else { last };
        if (m.thickness(strip) - s.start.dist(s.end)).abs() > EPS
            || end_across(m, strip, false).0.dist(narrow.start) > EPS
            || end_across(m, strip, true).0.dist(narrow.end) > EPS
        {
            return None;
        }
    }
    let inner = inner - along.perp() * depth;
    let above = if let Some(strip) = low {
        cover?;
        let before = m.thickness(first) > m.thickness(last);
        Some(step_above_strip(m, step, if before { a } else { b }, before, strip, inner)?)
    } else {
        None
    };
    Some(MeasuredEnd::Step { inner, above })
}

/// Two narrower arms turn a corner immediately beyond a broad end.
/// The continuation covers the interior part of the end face and the
/// transverse wall covers the rest. The hub of the three centre lines
/// lies behind the shared plane and must not extend the takeoff there.
fn flush_turn(m: &Model, me: &Arm, run: &Arm, turn: &Arm) -> bool {
    const EPS: f64 = 0.001;
    if run.thick + TOL >= me.thick || me.at_end == run.at_end || turn.way.dot(me.way).abs() > 1e-6 {
        return false;
    }
    let (Some(w), Some(r), Some(t)) = (m.wall(me.id), m.wall(run.id), m.wall(turn.id)) else { return false };
    if [w, r, t].iter().any(|o| {
        o.location != Location::ExteriorFinish
            || o.level != w.level
            || (m.base_z(o) - m.base_z(w)).abs() > EPS
            || (m.top_z(o) - m.top_z(w)).abs() > EPS
    }) {
        return false;
    }
    let (inner, outer) = end_across(m, w, me.at_end);
    let (inside, seam) = end_across(m, r, run.at_end);
    inner.dist(inside) <= EPS
        && seam.dist(if turn.at_end { t.end } else { t.start }) <= EPS
        && geom::dist_to_segment(outer, t.start, t.end) <= EPS
}

/// Two runs start at the seam in the face of a short, broad return.
/// The return sits entirely behind their joint. It has no share of
/// their corner, which follows the ordinary thickness and order rules.
fn flush_starts(m: &Model, arms: &[Arm], plain: impl Fn(&Wall) -> bool) -> bool {
    let Some(broad) = arms.iter().find(|a| a.at_end && !a.mine) else { return false };
    let mut starts = arms.iter().filter(|a| !a.at_end);
    let (Some(a), Some(b)) = (starts.next(), starts.next()) else { return false };
    let (run, turn) = if broad.way.dot(a.way) < broad.way.dot(b.way) { (a, b) } else { (b, a) };
    if run.way.dot(broad.way) >= 0. || run.way.cross(broad.way).abs() > 1e-6 || run.way.cross(turn.way) <= 0. {
        return false;
    }
    let Some(w) = m.wall(broad.id) else { return false };
    let [skin] = m.type_layers("wall", &w.type_name) else { return false };
    let reach = run.thick.max(turn.thick);
    arms.iter().all(|a| {
        m.wall(a.id).is_some_and(|o| {
            let len = o.start.dist(o.end);
            plain(o)
                && !a.through
                && !a.butts
                && o.takeoff_order.is_some()
                && o.contacts.iter().all(|&g| m.elements.get(g).is_some_and(|e| e.column().is_some()))
                && o.solid_cuts.is_empty()
                && matches!(m.type_layers("wall", &o.type_name), [layer] if layer.material == skin.material)
                && if a.at_end { len <= a.thick + TOL } else { len > reach + TOL }
        })
    }) && flush_turn(m, broad, run, turn)
}

fn measured_end(m: &Model, id: Id, end: bool) -> Option<MeasuredEnd> {
    let w = m.wall(id)?;
    let mut rank = w.takeoff_order?;
    let (mut arms, _) = arms(m, id, end, None, &|_| true, true, None);
    // The ordered square and lap rules measure distances from an unshifted
    // finish or centre line. Use the actual mitre on both sides of any other joint.
    if arms.iter().any(|a| m.wall(a.id).is_some_and(|o| o.reference_offset != 0.)) {
        return None;
    }
    let plain = |wall: &Wall| {
        wall.arc == 0.
            && wall.slant == 0.
            && wall.profile.is_empty()
            && wall.plan_profile.is_empty()
            && wall.attach_base.is_none()
            && wall.attach_top.is_none()
            && wall.panel_of.is_none()
            && m.types.wall.get(&wall.type_name).is_some_and(|t| t.wall_section.is_none() && t.curtain.is_none())
    };
    let node = |w: &Wall, end| if end { w.end } else { w.start };
    if !plain(w) {
        return None;
    }
    if w.location == Location::ExteriorFinish
        && arms.len() > 1
        && let Some(step) = measured_step(m, id, end, &arms, plain)
    {
        return Some(step);
    }
    if w.location == Location::ExteriorFinish
        && (3..=5).contains(&arms.len())
        && let Some(cap) = returns::ordered(m, w, &arms, plain)
    {
        return Some(cap);
    }
    let layers = |w: &Wall| m.type_layers("wall", &w.type_name);
    if w.location == Location::Centre
        && arms.len() >= 3
        && let Some(cap) = lap::measured(m, id, end, &arms, plain)
    {
        return Some(cap);
    }
    // At a centred ordered end the bodies can touch well beyond
    // their reference segments. Such a wall has no share in this
    // corner, even if its thickness puts the node inside its body.
    // Offset finishes, short returns and profiled walls keep their
    // own rules. The drawn joint still uses all physical neighbours.
    if arms.len() > 1 && w.location == Location::Centre && w.start.dist(w.end) > m.thickness(w) + TOL && layers(w).len() <= 1 {
        arms.retain(|a| {
            a.mine
                || m.wall(a.id).is_none_or(|o| {
                    o.takeoff_order.is_none()
                        || !plain(o)
                        || o.start.dist(o.end) <= a.thick + TOL
                        || layers(o).len() > 1
                        || reference_segments_meet(w, o)
                })
        });
        if arms.len() == 1 {
            return Some(MeasuredEnd::new(m, w, 0.));
        }
        // The directed contact takes the actual overlap out at the shared
        // elevations. A second cap at the same tee would cut the winner too.
        let owns = |host: Id, op: Id| {
            m.wall(host).is_some_and(|a| a.contacts.contains(&m.guid(op))) && contact(m, host, m.guid(op), None) == Some(true)
        };
        let way = (w.end - w.start).unit();
        if arms.iter().any(|a| {
            a.through
                && a.way.dot(way).abs() < 1e-8
                && m.wall(a.id).is_some_and(|o| centred_pair(w, o))
                && (owns(id, a.id) || owns(a.id, id))
        }) && arms.iter().all(|a| a.through || a.way.cross(way).abs() < 1e-8)
        {
            return Some(MeasuredEnd::new(m, w, 0.));
        }
    }
    if let Some(cap) = merge_linked_arm(m, &mut arms, &mut rank, plain) {
        return Some(cap);
    }
    if !end && arms.len() == 3 && flush_starts(m, &arms, plain) {
        arms.retain(|a| !a.at_end);
    }
    let me = arms.iter().find(|a| a.mine)?;
    let mut thickness = me.thick;
    if arms.len() == 4
        && let Some(cap) = backed_bend(m, &arms, plain)
    {
        return Some(cap);
    }
    if arms.len() >= 3
        && let Some(cap) = measured_lining(m, &arms, node(w, end))
    {
        return Some(cap);
    }
    let mut coincident = true;
    let mut short = false;
    for arm in arms.iter().filter(|a| !a.mine) {
        let wall = m.wall(arm.id)?;
        if arm.through {
            return None;
        }
        let width = me.thick.max(arm.thick);
        short |= w.start.dist(w.end).min(wall.start.dist(wall.end)) <= width + TOL;
        if arm.butts || !plain(wall) {
            return None;
        }
        match (layers(w), layers(wall)) {
            ([], []) => {}
            ([x], [y]) if x.material == y.material => {}
            _ => return None,
        }
        wall.takeoff_order?;
        coincident &= node(w, end).dist(node(wall, arm.at_end)) <= TOL;
    }
    if short {
        // A short return can meet both a continuation of its own
        // face and a cross wall. Where every neighbour lies wholly
        // beyond the end plane there is no corner volume to share.
        if arms.len() < 3 || w.start.dist(w.end) > me.thick + TOL {
            return None;
        }
        let mut continuation = false;
        let mut cross = false;
        for a in arms.iter().filter(|a| !a.mine) {
            if along_arm(me, a).1.abs() > 0.001 {
                return None;
            }
            if me.way.dot(a.way).abs() < 1e-6 {
                cross = true;
            } else if me.way.dot(a.way) < 0. && me.way.cross(a.way).abs() < 1e-6 {
                let other = m.wall(a.id)?;
                if other.start.dist(other.end) > a.thick + TOL {
                    let turn = arms.iter().find(|b| !b.mine && b.id != a.id)?;
                    if arms.len() != 3 || (turn.thick - a.thick).abs() > 0.001 || !flush_turn(m, me, a, turn) {
                        return None;
                    }
                }
                continuation = true;
            } else {
                return None;
            }
        }
        return (continuation && cross).then(|| MeasuredEnd::new(m, w, 0.));
    }
    if arms.len() >= 3 {
        let start = node(w, end);
        let at_node = |a: &Arm| m.wall(a.id).is_some_and(|o| node(o, a.at_end).dist(start) <= TOL);
        let mut main = arms.iter().filter(|arm| at_node(arm));
        if let (Some(a), Some(b), Some(c), None) = (main.next(), main.next(), main.next(), main.next()) {
            // A finish along the continuation can reach the same end face
            // when the next wall includes that finish in its thickness. The
            // seam is still set by the two aligned reference lines.
            let lining = |layer: &Arm| {
                [a, b, c].iter().any(|run| {
                    run.way.dot(me.way) < 0.
                        && run.way.cross(me.way).abs() < 1e-6
                        && layer.way.dot(run.way) > 0.
                        && layer.way.cross(run.way).abs() < 1e-6
                        && layer.thick < run.thick
                        && (layer.cw.dist(run.ccw) <= TOL || layer.ccw.dist(run.cw) <= TOL)
                })
            };
            if arms.iter().all(|arm| at_node(arm) || lining(arm))
                && let Some(cap) = measured_tee(m, [a, b, c])
            {
                return Some(cap);
            }
        }
    }
    let mut transverse = None;
    for arm in arms.iter().filter(|a| !a.mine) {
        let wall = m.wall(arm.id)?;
        let order = wall.takeoff_order?;
        if !coincident {
            // A return starting inside this wall's end and running along
            // it already fills the space behind the joint. Where the two
            // bodies only touch, a drawn mitre must not extend the takeoff
            // through the return. Check both local axes at either end.
            if arms.len() != 2 || me.way.dot(arm.way).abs() >= 1e-6 {
                return None;
            }
            let (near, far) = along_arm(me, arm);
            let (lo, hi) = along_arm(arm, me);
            // A shared face is the end of one wall and the side of
            // the other. Count neither a spur nor a bevel on either side.
            let flush = (near.abs() < 1e-6 && hi.abs() < 1e-6) || (far.abs() < 1e-6 && lo.abs() < 1e-6);
            // A corner touching at just one point has no overlap either.
            return (flush || (far.abs() <= TOL && lo < -TOL && hi >= -TOL)).then(|| MeasuredEnd::new(m, wall, 0.));
        }
        // A flush continuation and a perpendicular return can share
        // this node without ever standing at the same height. Only
        // the return changes the takeoff, within its own height band.
        if arms.len() == 3
            && me.way.dot(arm.way) < 0.
            && me.way.cross(arm.way).abs() < 1e-6
            && me.cw.dist(arm.ccw) < 1e-6
            && me.ccw.dist(arm.cw) < 1e-6
            && arms
                .iter()
                .any(|a| !a.mine && a.id != arm.id && me.way.dot(a.way).abs() < 1e-6 && m.wall(a.id).is_some_and(|o| !stacked(m, wall, o)))
        {
            continue;
        }
        if me.way.dot(arm.way).abs() < 1e-6 {
            if transverse.replace((arm, wall, order)).is_some() {
                return None;
            }
        } else if me.way.dot(arm.way) > 0.
            && me.way.cross(arm.way).abs() < 1e-6
            && (me.thick - arm.thick).abs() > TOL
            && (me.cw.dist(arm.cw) < TOL || me.ccw.dist(arm.ccw) < TOL)
        {
            // A narrower strip along the same face shares this end.
            // parallel_seats partitions the thickness after the join.
            rank = rank.min(order);
            thickness = thickness.max(arm.thick);
        } else {
            return None;
        }
    }
    let (other, o, position) = transverse?;
    if rank == position {
        return None;
    }
    let d = |p: P2| (p - me.centre).dot(me.way);
    let (a, b) = (d(other.cw), d(other.ccw));
    let first = if (thickness - other.thick).abs() > TOL { thickness > other.thick } else { rank < position };
    Some(MeasuredEnd::new(m, o, if first { a.min(b) } else { a.max(b) }))
}

fn prisms_holed(m: &Model, id: Id, openings: bool, voided: bool, index: Option<&Index>, purpose: Purpose) -> Vec<Prism> {
    let Some(w) = m.wall(id) else { return Vec::new() };
    if w.axis_only() {
        return Vec::new();
    }
    let guid = m.guid(id);
    let axis = w.axis();
    let (ext, int) = faces(m, w);
    let len = axis.length();
    // The openings: along the wall, and up it; one whose voids cut the wall leaves its rectangle to them.
    let candidates: Box<dyn Iterator<Item = &Element> + '_> =
        if !openings { Box::new(std::iter::empty()) } else { openings_of(m, id, index) };
    let holes: Vec<Hole> = candidates
        .filter_map(|e| match e {
            Element::Door(o) | Element::Window(o) if o.host == guid => {
                if voided && !crate::surround::cuts(m, e).is_empty() {
                    return None;
                }
                hole(m, w, e, o)
            }
            _ => None,
        })
        .collect();
    let mut cuts = axis.stations(0.0, len);
    cuts.extend(holes.iter().flat_map(|h| [h.s0, h.s1]).filter(|s| *s > 0.0 && *s < len));
    // An edited profile turns at its corners: each stretch between two has its own bottom and top.
    cuts.extend(profile::stations(w).into_iter().filter(|s| *s > 0.0 && *s < len));
    cuts.sort_by(f64::total_cmp);
    cuts.dedup_by(|a, b| (*a - *b).abs() < 1e-6);
    let (start, end) = (cap_in(m, id, false, index), cap_in(m, id, true, index));
    let [first, last] = match purpose {
        Purpose::Takeoff { ends, .. } => ends,
        _ => [None, None],
    };
    // Where a wall it joins stops within its height, its ends change there: each band of height its own caps.
    let bands = cap_heights(m, id, index);
    let (base, top) = bounds(m, w);
    let curve = axis.centre().map(|c| (c, axis.at(0.0, (ext + int) / 2.0).dist(c)));
    let mut out = Vec::new();
    for pair in cuts.windows(2) {
        let &[a, b] = pair else { continue };
        let footprint_at = |z: Option<f64>| {
            if !w.plan_profile.is_empty() || matches!(purpose, Purpose::Splay(_)) {
                let mut ring = if let Purpose::Splay(points) = purpose {
                    let mut ring = points.to_vec();
                    ring.dedup();
                    ring
                } else {
                    footprint(w)
                };
                let axis = (w.end - w.start).unit();
                // Only trim at interior stations. An angled end may overhang
                // the start or end of the location line.
                if a > 0. {
                    ring = geom::clip(&ring, |p| (p - w.start).dot(axis) - a);
                }
                if b < len {
                    ring = geom::clip(&ring, |p| b - (p - w.start).dot(axis));
                }
                return ring;
            }
            let cap = |at_end: bool, whole: &Vec<P2>| match z {
                Some(z) if !bands.is_empty() => cap_at_in(m, id, at_end, index, z),
                _ => whole.clone(),
            };
            // A jamb can fall inside a diagonal cap. Clip the complete
            // footprint to the interval instead of extending each slice
            // back to the apex (also used for a rectangular fallback).
            let step = matches!(first, Some(MeasuredEnd::Step { .. })) || matches!(last, Some(MeasuredEnd::Step { .. }));
            let (left, right) = if step { (0., len) } else { (a, b) };
            // A station inside a return (e.g. a door jamb) cannot
            // reintroduce a piece already allocated to the neighbour.
            let from = first.as_ref().map_or(left, |e| if left <= 0. { e.inset(z) } else { left.max(e.inset(z)) });
            let to = last.as_ref().map_or(right, |e| if right >= len { len - e.inset(z) } else { right.min(len - e.inset(z)) });
            if from >= to {
                return Vec::new();
            }
            let mut ring = if left <= 0. && first.is_none() { cap(false, &start) } else { vec![axis.at(from, int), axis.at(from, ext)] };
            ring.extend(if right >= len && last.is_none() { cap(true, &end) } else { vec![axis.at(to, ext), axis.at(to, int)] });
            if let Some(MeasuredEnd::Step { inner, above }) = first {
                if above.zip(z).is_some_and(|(bottom, z)| z < bottom) {
                    return Vec::new();
                }
                ring[0] = inner;
            }
            if let Some(MeasuredEnd::Step { inner, .. }) = last {
                if matches!(first, Some(MeasuredEnd::Step { .. })) && ring[0] == inner {
                    ring.pop();
                } else if let Some(p) = ring.last_mut() {
                    *p = inner;
                }
            }
            if step && (a > 0. || b < len) {
                let direction = (w.end - w.start).unit();
                if a > 0. {
                    ring = geom::clip(&ring, |p| (p - w.start).dot(direction) - a);
                }
                if b < len {
                    ring = geom::clip(&ring, |p| b - (p - w.start).dot(direction));
                }
            }
            ring
        };
        // Projected roof trims stop at the bearing lines. A wall from
        // an attic storey may have been drawn out to the drip edge.
        let ring_at = |z| {
            let ring = footprint_at(z);
            if w.trim_top
                && let Some(Element::Roof(r)) = w.attach_top.and_then(|g| m.elements.get(g))
                && !r.pivot_offsets.is_empty()
                && r.slope > 0.
            {
                return r.bearing_clip(ring);
            }
            ring
        };
        let ends = a <= 0.0 || b >= len || first.is_some() || last.is_some();
        let ring = ring_at(None);
        if ring.len() < 3 && bands.is_empty() {
            continue;
        }
        // Up from its base to its top, past the openings over its middle.
        let mid = (a + b) / 2.0;
        let mut gaps: Vec<(f64, f64)> = holes.iter().filter(|h| h.s0 <= mid && mid <= h.s1).map(|h| (h.bottom, h.top)).collect();
        if ends {
            // A band's edge is a gap of no height, but for one within an opening, which is no wall at all.
            let open = |z: f64| gaps.iter().any(|(g0, g1)| *g0 <= z && z <= *g1);
            let edges: Vec<f64> = bands.iter().copied().filter(|z| !open(*z)).collect();
            gaps.extend(edges.into_iter().map(|z| (z, z)));
        }
        gaps.sort_by(|x, y| x.0.total_cmp(&y.0));
        // Coincident or nested voids remove their union only. Leaving
        // either internal boundary would restore material inside the cut.
        gaps.dedup_by(|next, prev| {
            if next.0 <= prev.1 {
                prev.1 = prev.1.max(next.1);
                true
            } else {
                false
            }
        });
        if !w.profile.is_empty() {
            // Each stretch the profile covers here, from its edge below to its edge above, less the openings. At its ends, each
            // band of height between where the walls it joins stop has its own caps: the band's limits are gaps too.
            let real: Vec<(f64, f64)> = gaps.iter().copied().filter(|(g0, g1)| g1 > g0).collect();
            let mut limits = vec![f64::NEG_INFINITY];
            if ends {
                limits.extend(bands.iter().copied());
            }
            limits.push(f64::INFINITY);
            for (bottom, top) in profile::planes_at(m, w, mid) {
                for pair in limits.windows(2) {
                    let &[lo, hi] = pair else { continue };
                    let ring = match (lo.is_finite(), hi.is_finite()) {
                        (false, false) => ring.clone(),
                        (true, true) => ring_at(Some((lo + hi) / 2.0)),
                        (true, false) => ring_at(Some(lo + 1.0)),
                        (false, true) => ring_at(Some(hi - 1.0)),
                    };
                    let mut g = real.clone();
                    if lo.is_finite() {
                        g.push((-FAR, lo));
                    }
                    if hi.is_finite() {
                        g.push((hi, FAR));
                    }
                    g.sort_by(|x, y| x.0.total_cmp(&y.0));
                    out.extend(profile::stack(ring, bottom, top, &g).into_iter().map(|(ring, bottom, top)| Prism {
                        ring,
                        bottom,
                        top,
                        curve,
                        section_skin: None,
                    }));
                }
            }
            continue;
        }
        let flat = |z: f64| Bound { regions: Vec::new(), own: z };
        let mut floors: Vec<Bound> = vec![base.clone()];
        let mut ceilings: Vec<Bound> = Vec::new();
        for (g0, g1) in gaps {
            ceilings.push(flat(g0));
            floors.push(flat(g1));
        }
        ceilings.push(top.clone());
        let middle = axis.at(mid, (ext + int) / 2.0);
        let last = ceilings.len().saturating_sub(1);
        for (k, (under, over)) in floors.iter().zip(&ceilings).enumerate() {
            let ring = if ends && !bands.is_empty() { ring_at(Some((under.at(middle) + over.at(middle)) / 2.0)) } else { ring.clone() };
            if ring.len() < 3 {
                continue;
            }
            for (part, bottom) in under.parts(ring) {
                for (part, up) in over.parts(part) {
                    let mut pieces = vec![(part, bottom, up)];
                    // A level edge (an opening's, or where a wall it joins stops) holds only under the wall's own top and over its
                    // base: where a roof it follows dips under it, the roof is the top there.
                    if k < last {
                        pieces =
                            pieces.into_iter().flat_map(|(r, b, t)| below(&top, r, t.z).into_iter().map(move |(r, t)| (r, b, t))).collect();
                    }
                    if k > 0 {
                        pieces = pieces
                            .into_iter()
                            .flat_map(|(r, b, t)| above(&base, r, b.z).into_iter().map(move |(r, b)| (r, b, t)))
                            .collect();
                    }
                    for (part, bottom, top) in pieces {
                        // Clipping includes the boundary. A door or a full-height window
                        // can leave an entire ring on it, with no solid below or above.
                        // A sloping wedge, on the other hand, needs just one raised vertex.
                        let height = |q| top.at(q) - bottom.at(q);
                        if !part.iter().any(|&q| height(q) > 1e-9) {
                            continue;
                        }
                        let part = geom::clip(&part, height);
                        if part.len() >= 3 && geom::area(&part).abs() > 1.0 {
                            out.push(Prism { ring: part, bottom, top, curve, section_skin: None });
                        }
                    }
                }
            }
        }
    }
    if w.plan_profile.is_empty()
        && w.arc == 0.
        && let Some(section) = m.types.wall.get(&w.type_name).and_then(|t| t.wall_section.as_ref())
    {
        let ends = if matches!(purpose, Purpose::Model | Purpose::Framed) { section_returns(m, id, index) } else { [SectionEnd::Free; 2] };
        out = section.sweep(m, w, out, ends);
    }
    for (end, cap) in [(false, first), (true, last)] {
        if let Some(MeasuredEnd::Lap { joint, .. }) = cap {
            out = joint.apply(m, id, out);
            continue;
        }
        let Some(MeasuredEnd::Lining { strip, depth, add }) = cap else { continue };
        let s = if end { len } else { 0. };
        let t = if end == add { s + strip.shared } else { s - strip.shared };
        let (l, r) = (s.min(t), s.max(t));
        let ring = vec![axis.at(l, ext), axis.at(l, ext - depth), axis.at(r, ext - depth), axis.at(r, ext)];
        let (bottom, top) = (Plane::flat(strip.bottom), Plane::flat(strip.top));
        if add {
            out.push(Prism { ring, bottom, top, curve: None, section_skin: None });
        } else {
            out = subtract_prism(out, &ring, bottom, top);
        }
    }
    cut_joins(m, id, w, out, index, purpose)
}

pub(crate) fn plan_box(mut points: impl Iterator<Item = P2>) -> Option<[f64; 4]> {
    let P2(x, y) = points.next()?;
    Some(points.fold([x, y, x, y], |[l, b, r, t], P2(u, v)| [l.min(u), b.min(v), r.max(u), t.max(v)]))
}

/// A gable trimmed by an explicit bearing polygon ends on that polygon.
/// Joining its *whole* end to the room below would bevel the gable up
/// to the ridge, even where the lower wall has already stopped.
fn gable_over(m: &Model, gable: &Wall, lower: &Wall) -> bool {
    if !gable.trim_top
        || !gable.join
        || !lower.join
        || lower.attach_top.is_some()
        || gable.arc != 0.
        || gable.slant != 0.
        || lower.arc != 0.
        || lower.slant != 0.
    {
        return false;
    }
    let Some(Element::Roof(roof)) = gable.attach_top.and_then(|id| m.elements.get(id)) else { return false };
    if roof.pivot_offsets.is_empty() || roof.slope <= 0. {
        return false;
    }
    let base = m.own_base(gable);
    let top = m.own_top(lower);
    let bearing = m.elevation(roof.level) + roof.offset;
    if base <= m.own_base(lower) || base >= top - 1e-5 || top > bearing + 1e-5 || m.own_top(gable) <= bearing {
        return false;
    }
    let gable_material = wall_priority(m, gable);
    let lower_material = wall_priority(m, lower);
    matches!((gable_material, lower_material), (Some(a), Some(b)) if a >= b)
}

/// A profiled casing and the core occupying it share the same seat for
/// the casing above. The seat belongs to the lower casing: a taller core
/// is continuous above their common band. Use construction envelopes
/// rather than resolved solids, since the core itself trims the casing.
fn enclosed_band(m: &Model, id: Id, outer: Id, index: Option<&Index>) -> Option<(Vec<P2>, f64, f64)> {
    const EPS: f64 = 0.001;
    let core = m.wall(id)?;
    let casing = m.wall(outer)?;
    let &[cap] = casing.contacts.as_slice() else { return None };
    let head = m.wall(cap)?;
    let group = core.takeoff_order?[0];
    let [skin] = m.type_layers("wall", &core.type_name) else { return None };
    if casing.takeoff_order?[0] != group
        || head.takeoff_order?[0] != group
        || casing.level != core.level
        || head.type_name != casing.type_name
        || !matches!(m.type_layers("wall", &casing.type_name), [layer] if layer.material == skin.material)
        || head.plan_profile.is_empty()
        || m.thickness(core) >= m.thickness(casing) - EPS
        || [core, casing, head].iter().any(|w| w.trim_top || !w.solid_cuts.is_empty())
        || !core.contacts.is_empty()
        || !head.contacts.is_empty()
        || !contact(m, outer, m.guid(id), index)?
        || !contact(m, outer, cap, index)?
        || !contact(m, id, cap, index)?
        || has_inserts(m, cap)
    {
        return None;
    }
    // Both stations of the enclosing axis must coincide with the core's,
    // and that axis must pass strictly inside the core.
    let axis = core.axis();
    let [(s, u), (t, v)] = [casing.start, casing.end].map(|p| axis.station(p));
    let (ext, int) = faces(m, core);
    if s.min(t).abs() > EPS || (s.max(t) - axis.length()).abs() > EPS || (u - v).abs() > EPS || u <= int + EPS || u >= ext - EPS {
        return None;
    }
    let (ring, foot, high) = cutter(m, m.guid(id))?;
    let (shell, bottom, top) = cutter(m, m.guid(outer))?;
    let (mask, lo, hi) = cutter(m, cap)?;
    if (foot - bottom).abs() > EPS
        || high <= top + EPS
        || lo <= bottom + EPS
        || lo >= top - EPS
        || hi < top
        || !minus(std::slice::from_ref(&ring), &shell).is_empty()
        || !minus(&[shell], &mask).is_empty()
    {
        return None;
    }
    Some((ring, lo, top))
}

/// Gables cut the runs crossed by their axes below the bearing line.
/// A straight wall that spans the whole run of a lower, thicker wall
/// can occupy part of its thickness. The reference lines must either
/// coincide or end at the same two stations. Use the construction
/// envelope before openings so that a reveal is not filled back in.
fn wall_seats(m: &Model, id: Id, w: &Wall, mut parts: Vec<Prism>, index: Option<&Index>) -> Vec<Prism> {
    if w.arc != 0. || w.slant != 0. || !joins_as_solid(w) || w.attach_base.is_some() || w.attach_top.is_some() || !w.profile.is_empty() {
        return parts;
    }
    let [skin] = m.type_layers("wall", &w.type_name) else { return parts };
    let Some(material) = m.materials.get(&skin.material).and_then(|v| v.building.as_ref()) else { return parts };
    let d = (w.end - w.start).unit();
    let len = w.start.dist(w.end);
    let width = m.thickness(w);
    let base = m.own_base(w);
    let top = m.own_top(w);
    let nearby = m.lookup().walls_near_at(&[(crate::derived::axis_box(w), base, top)], width);
    if let Some((ring, lo, hi)) = profile_head::seat(m, id, w, &nearby, index) {
        parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
    }
    for other in nearby {
        let Some(op) = m.wall(other) else { continue };
        // Only a crossing of the reference lines makes a T junction
        // below a gable. The end drawn inside the width of a parallel
        // finish or short of the through wall's axis is not a cut.
        if gable_over(m, op, w) && m.layers_join(index.map_or(0, |i| i.combination), id, other) {
            let axis = w.axis();
            let (s, u) = axis.station(op.start);
            let (t, v) = axis.station(op.end);
            if u * v <= 0. && (u - v).abs() > TOL {
                let crossing = s + (t - s) * u / (u - v);
                if crossing > TOL && crossing < len - TOL {
                    for p in prisms_holed(m, other, true, true, index, Purpose::Model) {
                        parts = subtract_prism(parts, &p.ring, p.bottom, p.top);
                    }
                }
            }
            continue;
        }
        if !op.plan_profile.is_empty() {
            if w.plan_profile.is_empty()
                && !op.contacts.is_empty()
                && let Some((ring, lo, hi)) = enclosed_band(m, id, other, index)
            {
                parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
            }
            continue;
        }
        if !op.join
            || op.panel_of.is_some()
            || m.own_top(op) <= top + 0.001
            || (m.own_base(op) - base).abs() > 0.001
            || !m.layers_join(index.map_or(0, |i| i.combination), id, other)
            || active_cuts(m, id, &w.solid_cuts, &w.contacts, index).any(|g| g == m.guid(other))
        {
            continue;
        }
        // A taller cross wall based on a different storey may start
        // at the foot of the finish. Its unjoined section must cross
        // the entire skin, clear of the two ends of the run.
        if op.level != w.level {
            if m.thickness(op) > width + TOL
                && square_pair(m, w, op)
                && d.dot((op.end - op.start).unit()).abs() < 1e-6
                && let Some((ring, lo, hi)) = cutter(m, m.guid(other))
            {
                let (u, v) = (d.cross(op.start - w.start), d.cross(op.end - w.start));
                if u.min(v) <= -width + TOL
                    && u.max(v) >= -TOL
                    && ring.iter().all(|&p| {
                        let s = d.dot(p - w.start);
                        s > TOL && s < len - TOL
                    })
                {
                    parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
                }
            }
            continue;
        }
        let [layer] = m.type_layers("wall", &op.type_name) else { continue };
        let Some(other_material) = m.materials.get(&layer.material).and_then(|v| v.building.as_ref()) else { continue };
        if other_material.priority < material.priority || m.thickness(op) >= width - 0.001 {
            continue;
        }
        let [a, b] = [op.start - w.start, op.end - w.start];
        let offset = d.cross(a);
        if offset.abs() > width || (offset - d.cross(b)).abs() > 0.001 {
            continue;
        }
        let (s, t) = (d.dot(a).min(d.dot(b)), d.dot(a).max(d.dot(b)));
        if s > 0.001 || t < len - 0.001 || (offset.abs() > 0.001 && (s < -0.001 || t > len + 0.001)) {
            continue;
        }
        if let Some((ring, lo, hi)) = cutter(m, m.guid(other)) {
            parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
        }
    }
    parts
}

/// The priority of a wall of one layer.
fn wall_priority(m: &Model, w: &Wall) -> Option<u16> {
    let [skin] = m.types.wall.get(&w.type_name)?.layers.as_slice() else { return None };
    Some(m.materials.get(&skin.material)?.building.as_ref()?.priority)
}

fn slab_priority(m: &Model, f: &crate::model::Floor) -> Option<u16> {
    let [skin] = m.types.floor.get(&f.type_name)?.layers.as_slice() else { return None };
    Some(m.materials.get(&skin.material)?.building.as_ref()?.priority)
}

/// Slab priority displaces only the material actually present. Work on
/// the wall's remaining prisms, preserving doorheads and the portions
/// above and below intermediate slabs.
fn slab_seats(m: &Model, id: Id, w: &Wall, mut parts: Vec<Prism>, index: Option<&Index>) -> Vec<Prism> {
    if !joins_as_solid(w) {
        return parts;
    }
    let skins = slab_layers::WallLayers::new(m, w);
    let Some(weakest) = skins.values().min() else { return parts };
    let Some(bb) = plan_box(parts.iter().flat_map(|p| p.ring.iter().copied())) else { return parts };
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for p in &parts {
        for &q in &p.ring {
            lo = lo.min(p.bottom.at(q));
            hi = hi.max(p.top.at(q));
        }
    }
    for floor in m.lookup().floors_overlapping(bb) {
        let Some(Element::Floor(f)) = m.elements.get(floor) else { continue };
        if !f.shape.is_empty() || !f.upward_cuts.is_empty() {
            continue;
        }
        let top = m.floor_top(f);
        let depth = m.floor_depth(f);
        let layers = slab_layers::SlabLayers::new(m, f);
        if layers.values().max().is_none_or(|strongest| strongest < weakest)
            || f.boundary.iter().all(|&q| top.at(q) <= lo + 1e-5)
            || f.boundary.iter().all(|&q| top.at(q) - depth >= hi - 1e-5)
            || !m.layers_join(index.map_or(0, |i| i.combination), id, floor)
        {
            continue;
        }
        // A slab with an explicit wall operator can refer back to this
        // very wall. Leave those contacts to the directed operation.
        if f.solid_cuts.iter().any(|&g| m.elements.get(g).is_none_or(|e| e.column().is_none())) {
            continue;
        }
        for (ring, bottom, over) in m.floor_body(Some(floor), f, index, false) {
            if ring.iter().all(|p| p.0 <= bb[0])
                || ring.iter().all(|p| p.0 >= bb[2])
                || ring.iter().all(|p| p.1 <= bb[1])
                || ring.iter().all(|p| p.1 >= bb[3])
            {
                continue;
            }
            parts = slab_layers::cut(&skins, &layers, top, parts, (&ring, bottom, over));
            if parts.is_empty() {
                break;
            }
        }
        if parts.is_empty() {
            break;
        }
    }
    parts
}

/// A straight wall's construction envelope or a vertical column. Use only
/// the source axes, type and constraints here. Following resolved bodies
/// would recurse through reciprocal connections at shared wall ends.
fn cutter(m: &Model, id: Guid) -> Option<(Vec<P2>, f64, f64)> {
    let e = m.elements.get(id)?;
    if let Some(c) = e.column() {
        if c.attach_top.is_some() || c.attach_base.is_some() || m.column_type(e)?.profile.is_some() {
            return None;
        }
        return Some((m.column_outline(e), m.column_own_base(c), m.column_own_top(c)));
    }
    let Element::Wall(w) = e else { return None };
    if w.arc != 0.
        || w.slant != 0.
        || !w.profile.is_empty()
        || w.attach_base.is_some()
        || w.attach_top.is_some()
        || m.types.wall.get(&w.type_name)?.wall_section.is_some()
    {
        return None;
    }
    let ring = if w.plan_profile.is_empty() {
        let axis = w.axis();
        let (ext, int) = faces(m, w);
        vec![axis.at(0., ext), axis.at(0., int), axis.at(axis.length(), int), axis.at(axis.length(), ext)]
    } else {
        footprint(w)
    };
    Some((ring, m.own_base(w), m.own_top(w)))
}

impl Model {
    pub fn can_cut_wall(&self, id: Guid) -> bool {
        cutter(self, id).is_some()
    }
}

/// Remove only the part between the cutter's two horizontal planes.
/// Preserve the portions underneath and above, including under sloping
/// roofs. The same prisms feed the model, sections and quantity takeoff.
fn cut_joins(m: &Model, host: Id, w: &Wall, mut parts: Vec<Prism>, index: Option<&Index>, purpose: Purpose) -> Vec<Prism> {
    for id in cuts_with_columns(m, host, &w.solid_cuts, &w.contacts, index) {
        if !matches!(purpose, Purpose::Takeoff { envelopes: true, .. }) && shaped_cutter(m, id) {
            continue;
        }
        if let Some(tiers) = m.elements.get(id).and_then(|e| m.column_tiers(e)) {
            for (ring, lo, hi) in tiers {
                parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
            }
            continue;
        }
        let Some((ring, lo, hi)) = cutter(m, id) else { continue };
        if hi <= lo {
            continue;
        }
        parts = subtract_prism(parts, &ring, Plane::flat(lo), Plane::flat(hi));
    }
    parts
}

/// Subtract the actual span of a cutter. A column or a beam can stop
/// inside a slab, just as a wall opening can end between two storeys.
pub(crate) fn subtract_prism(parts: Vec<Prism>, ring: &[P2], low: Plane, high: Plane) -> Vec<Prism> {
    subtract_where(parts, ring, low, high, |_| true)
}

fn subtract_where(mut parts: Vec<Prism>, ring: &[P2], low: Plane, high: Plane, cut: impl Fn(&Prism) -> bool) -> Vec<Prism> {
    for mask in convex_pieces(ring) {
        let mut next = Vec::new();
        for p in parts {
            if !cut(&p)
                || p.ring.iter().all(|&q| p.bottom.at(q) >= high.at(q) - 1e-7)
                || p.ring.iter().all(|&q| p.top.at(q) <= low.at(q) + 1e-7)
            {
                next.push(p);
                continue;
            }
            let make = |ring, bottom, top| Prism { ring, bottom, top, curve: p.curve, section_skin: p.section_skin };
            let faces = convex_pieces(&p.ring);
            // Opposite mitres can cross on a very short wall. Its signed
            // footprint is then smaller than its overlapping triangles.
            // Never replace a solid with more material during subtraction.
            let area = geom::area(&p.ring).abs();
            let pieces = faces.iter().map(|r| geom::area(r).abs()).sum::<f64>();
            if (area - pieces).abs() > 0.001 + area * 1e-9 {
                next.push(p);
                continue;
            }
            for face in faces {
                let (inside, outside) = split(face.clone(), &mask);
                let Some(hit) = inside else {
                    next.push(make(face, p.bottom, p.top));
                    continue;
                };
                next.extend(outside.into_iter().map(|r| make(r, p.bottom, p.top)));
                // A mask touching an entire horizontal face contributes
                // no cut, and a coplanar split would repeat that face.
                if hit.iter().all(|&q| p.top.at(q) <= low.at(q) + 1e-7) || hit.iter().all(|&q| p.bottom.at(q) >= high.at(q) - 1e-7) {
                    next.push(make(hit, p.bottom, p.top));
                    continue;
                }
                if hit.iter().any(|&q| p.bottom.at(q) < low.at(q) - 1e-7) {
                    let r = geom::clip(&hit, |q| low.at(q) - p.bottom.at(q));
                    for (r, t) in profile::limit(r, p.top, low, true) {
                        if r.iter().any(|&q| t.at(q) > p.bottom.at(q) + 1e-7) {
                            next.push(make(r, p.bottom, t));
                        }
                    }
                }
                if hit.iter().any(|&q| p.top.at(q) > high.at(q) + 1e-7) {
                    let r = geom::clip(&hit, |q| p.top.at(q) - high.at(q));
                    for (r, b) in profile::limit(r, p.bottom, high, false) {
                        if r.iter().any(|&q| p.top.at(q) > b.at(q) + 1e-7) {
                            next.push(make(r, b, p.top));
                        }
                    }
                }
            }
        }
        parts = next;
    }
    parts
}

/// `ring` under the level `z`, but where `top` is lower: the parts, each with the plane over it, `top`'s or the level's.
fn below(top: &Bound, ring: Vec<P2>, z: f64) -> Vec<(Vec<P2>, Plane)> {
    if ring.iter().all(|q| top.at(*q) >= z - 1e-9) {
        return vec![(ring, Plane::flat(z))];
    }
    top.parts(ring).into_iter().flat_map(|(r, real)| profile::split(r, real, z, true)).collect()
}

/// `ring` over the level `z`, but where `base` is higher: the parts, each with the plane under it, `base`'s or the level's.
fn above(base: &Bound, ring: Vec<P2>, z: f64) -> Vec<(Vec<P2>, Plane)> {
    if ring.iter().all(|q| base.at(*q) <= z + 1e-9) {
        return vec![(ring, Plane::flat(z))];
    }
    base.parts(ring).into_iter().flat_map(|(r, real)| profile::split(r, real, z, false)).collect()
}
