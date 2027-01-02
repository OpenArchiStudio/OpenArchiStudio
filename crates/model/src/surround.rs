//! What goes round a door's or a window's opening in a wall of layers: the layers that turn into its jambs, from outside and from
//! inside, and the lintel over it. Asked for in OpenArchiStudio#9; Archicad's Wall Closure turns a composite's skins at the jambs.
//!
//! The sills are solids of their own, standing in a recess of the wall ([`sills`]).
//!
//! The opening keeps its size, and so does the wall's body: what changes is which layer each part of it belongs to. The core steps
//! back by what turns in front of it, so the hole in the masonry is the larger by the returns. [`around`] works it out once, as
//! upright boxes along the wall; [`crate::walls::run_on`] gives a wall's layers with them at every height, which the plan, the
//! sections and the 3D view all draw. Straight, upright walls and rectangular openings only; any other is left as it is.

use std::borrow::Cow;

use serde::{Deserialize, Serialize};

use crate::geom::{self, P2};
use crate::model::{Element, Function, Id, Layer, MAX_COORD, Model, Opening, Wall};
use crate::object::Piece;
use crate::view3d::{P3, level_outlines};
use crate::walls;

/// The most layers of a wall a surround turns, from one side.
pub const MOST_TURNED: usize = 64;

/// How near a jamb the frame is looked for, mm.
const JAMB: f64 = 40.0;
/// Half the thickness of the leaf an opening with no object is drawn with, mm.
const LEAF: f64 = 25.0;
/// How far past a wall's faces what cuts through it goes, mm.
const PAST: f64 = 10.0;
/// What is too thin to draw, mm.
const LEAST: f64 = 0.01;

mod quantities;
pub use quantities::{Body, Part, body};

/// A project's opening surround, by name in `types.opening_surround`. Nothing set turns nothing.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Surround {
    /// The layers turned from the wall's exterior side.
    #[serde(default, skip_serializing_if = "Turned::is_none")]
    pub outside: Turned,
    /// The layers turned from its interior side.
    #[serde(default, skip_serializing_if = "Turned::is_none")]
    pub inside: Turned,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lintel: Option<Lintel>,
    /// Whether the layers turn under the head as they do into the jambs.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub head: bool,
    /// Omit the two sides independently of horizontal returns.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub omit_jambs: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub sill_return: bool,
    /// Whether the size of the door or the window is the masonry's hole, and what turns into it leaves the door or the window the
    /// smaller; else the opening keeps its size and the hole is the larger.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub fixed_hole: bool,
    /// How the opening widens inside, from the frame to the room.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_reveal: Option<Reveal>,
    /// The sill outside, from the frame out.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outer_sill: Option<Sill>,
    /// The sill board inside, from the frame in.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub inner_sill: Option<Sill>,
    /// The subframe the frame is fixed in, between it and the masonry. None: the thinner return goes on behind the frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub subframe: Option<Subframe>,
}

/// A subframe: as thick as the thicker of the returns, so that it stands on the masonry, and as deep as the frame.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Subframe {
    #[serde(default)]
    pub material: String,
}

/// How an opening widens from its frame to the wall's interior face, at both jambs alike.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Reveal {
    /// How far past the opening's side it goes at the face, mm.
    pub widen: f64,
    #[serde(default)]
    pub shape: RevealShape,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RevealShape {
    /// Little by little, from the frame to the face.
    #[default]
    Splayed,
    /// At once, behind the frame, and square to the wall from there.
    Straight,
}

/// The layers turned into the jambs from one of a wall's faces.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turned {
    /// How many, from the face in; the core never turns, however many are asked for.
    #[serde(default)]
    pub layers: usize,
    /// How thick each is in the return, from the face in, mm; none given, as thick as it is in the wall.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub thicknesses: Vec<Option<f64>>,
    /// How far in from the face they go, mm; none, as far as the door's or the window's frame.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

impl Turned {
    pub fn is_none(&self) -> bool {
        *self == Turned::default()
    }
}

/// The lintel over an opening, in the wall's core.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lintel {
    #[serde(default)]
    pub material: String,
    pub height: f64,
    /// How far past the masonry's hole it goes each side, mm.
    pub bearing: f64,
    /// How deep it is, mm, from the core's inner face out; none, as deep as the core.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub depth: Option<f64>,
}

/// A sill under an opening, its top at the opening's bottom by the frame.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sill {
    #[serde(default)]
    pub material: String,
    pub thickness: f64,
    /// How far past the wall's face it goes, mm.
    #[serde(default)]
    pub overhang: f64,
    /// How far past each jamb it goes, into the wall, mm.
    #[serde(default)]
    pub sides: f64,
    /// How far it drops away from the frame, mm in each 100.
    #[serde(default)]
    pub slope: f64,
}

/// The number a sill is told from its window's leaves by ([`crate::view3d::Solid::pane`]): the outer one, or the first there is.
pub const SILL: u32 = 0xff00;

/// What the sill numbered `pane` of door or window `e` is of, as a layer: its pattern is drawn as a wall's core is.
pub fn sill_layer(m: &Model, e: &Element, pane: u32) -> Option<Layer> {
    let i = pane.checked_sub(SILL)? as usize;
    let (_, _, all) = placed(m, e)?;
    let sill = all.get(i)?.sill;
    Some(Layer { function: Function::Structure, material: sill.material.clone(), thickness: sill.thickness, ..Layer::default() })
}

/// The surround every door or window of a type has, unless its own says otherwise ([`Opening::surround`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SurroundOf {
    /// `door` or `window`.
    pub category: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub object: Option<String>,
    pub variant: String,
    pub surround: String,
}

/// What of a wall belongs to one layer round an opening: upright, `off` to the left of the wall's axis and `z` up.
#[derive(Clone, Debug, PartialEq)]
pub struct Patch {
    /// The layer's place in the wall's type, or past them a lintel's ([`layers`]).
    pub layer: usize,
    /// From where to where along the wall at each end of `off`: a box's the same, a splayed jamb's not.
    pub s: [[f64; 2]; 2],
    pub off: [f64; 2],
    pub z: [f64; 2],
    /// How thick the layer is where it is turned across the wall; none for a lintel, which runs along it.
    pub turned: Option<f64>,
}

impl Patch {
    /// Its corners in plan, along the wall and across it.
    pub(crate) fn ring(&self) -> [(f64, f64); 4] {
        let ([[a, b], [c, d]], [lo, hi]) = (self.s, self.off);
        [(a, lo), (b, lo), (d, hi), (c, hi)]
    }
}

/// Whether surround `t` can be: its numbers usable, its lintel's material one of the library's.
pub fn check_type(m: &Model, name: &str, t: &Surround) -> Result<(), String> {
    let who = format!("opening surround `{name}`");
    let size = |what: &str, v: f64, least: f64| {
        if v.is_finite() && (least..=MAX_COORD).contains(&v) { Ok(()) } else { Err(format!("{who}: {what} {v} mm isn't a usable size")) }
    };
    for (side, turned) in [("outside", &t.outside), ("inside", &t.inside)] {
        if turned.layers.max(turned.thicknesses.len()) > MOST_TURNED {
            return Err(format!("{who}: {side} turns {MOST_TURNED} layers at most"));
        }
        for x in turned.thicknesses.iter().flatten() {
            size(&format!("{side} thickness"), *x, 0.0)?;
        }
        if let Some(d) = turned.depth {
            size(&format!("{side} depth"), d, 0.0)?;
        }
    }
    let known = |material: &str| {
        if material.is_empty() || m.materials.contains_key(material) {
            return Ok(());
        }
        Err(format!("{who}: material `{material}` isn't in the library; add it with `material`"))
    };
    if let Some(r) = &t.inner_reveal {
        size("inner reveal widening", r.widen, 0.0)?;
    }
    for (side, s) in [("outer", &t.outer_sill), ("inner", &t.inner_sill)] {
        let Some(s) = s else { continue };
        size(&format!("{side} sill thickness"), s.thickness, 1.0)?;
        size(&format!("{side} sill overhang"), s.overhang, 0.0)?;
        size(&format!("{side} sill sides"), s.sides, 0.0)?;
        if !(0.0..=100.0).contains(&s.slope) {
            return Err(format!("{who}: {side} sill slope {} is from 0 to 100 mm in each 100", s.slope));
        }
        known(&s.material)?;
    }
    if let Some(f) = &t.subframe {
        known(&f.material)?;
    }
    let Some(l) = &t.lintel else { return Ok(()) };
    size("lintel height", l.height, 1.0)?;
    size("lintel bearing", l.bearing, 0.0)?;
    if let Some(d) = l.depth {
        size("lintel depth", d, 1.0)?;
    }
    known(&l.material)
}

/// Whether the project's surrounds can be, and what each is given to.
pub fn check(m: &Model) -> Result<(), String> {
    for (n, t) in &m.types.opening_surround {
        check_type(m, n, t)?;
    }
    let mut seen = std::collections::BTreeSet::new();
    for of in &m.types.surround_of {
        let who = format!("{} type `{}`", of.category, of.variant);
        if !matches!(of.category.as_str(), "door" | "window") || !stands(m, of) {
            return Err(format!("{who} has an opening surround but doesn't exist"));
        }
        if !m.types.opening_surround.contains_key(&of.surround) {
            return Err(format!("{who}: there's no opening surround `{}`", of.surround));
        }
        if !seen.insert((&of.category, &of.object, &of.variant)) {
            return Err(format!("{who} has two opening surrounds"));
        }
    }
    Ok(())
}

/// The name of the surround door or window `e` has: its own, else its type's. An empty name of its own is none.
pub fn name_of<'a>(m: &'a Model, e: &'a Element) -> Option<&'a str> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    name_as(m, e.category(), o)
}

fn name_as<'a>(m: &'a Model, category: &str, o: &'a Opening) -> Option<&'a str> {
    match &o.surround {
        Some(own) => Some(own.as_str()).filter(|n| !n.is_empty()),
        None => of_type(m, category, o.object.as_deref(), &o.type_name),
    }
}

/// How much smaller than its size what turns into its hole leaves `o`, a door or a window by `category`: across, and up. None
/// unless its surround fixes the hole. `square` is whether its object cuts a rectangle.
pub(crate) fn shrink(m: &Model, category: &str, o: &Opening, square: impl FnOnce() -> bool) -> Option<[f64; 2]> {
    if m.types.opening_surround.values().all(|s| !s.fixed_hole) {
        return None;
    }
    let s = name_as(m, category, o).and_then(|n| m.types.opening_surround.get(n)).filter(|s| s.fixed_hole)?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    let [outer, inner] = sides(m.type_layers("wall", &w.type_name), s);
    let wide = total(&outer).max(total(&inner));
    let across = if s.omit_jambs { 0.0 } else { 2.0 * wide };
    let up = (u8::from(s.head) + u8::from(s.sill_return)) as f64 * wide;
    (wide > LEAST && square()).then_some([across, up])
}

/// Lift the frame from the rough sill when the given height includes a bottom return.
/// Resolve the host occurrence for types whose names exist in both catalogs.
pub(crate) fn lift(m: &Model, o: &Opening) -> f64 {
    if !m.types.opening_surround.values().any(|s| s.fixed_hole && s.sill_return) {
        return 0.0;
    }
    let category = if let Some(f) = o.object.as_ref().and_then(|n| m.objects.get(n)) {
        if f.category == crate::object::Category::Door { "door" } else { "window" }
    } else if !m.types.door.contains_key(&o.type_name) {
        "window"
    } else if !m.types.window.contains_key(&o.type_name) {
        "door"
    } else {
        m.lookup()
            .referrers(&o.host)
            .filter_map(|id| m.elements.get(id))
            .find_map(|e| match e {
                Element::Door(x) | Element::Window(x) if std::ptr::eq(x, o) || x == o => Some(e.category()),
                _ => None,
            })
            .unwrap_or("window")
    };
    let Some(s) = name_as(m, category, o).and_then(|n| m.types.opening_surround.get(n)).filter(|s| s.fixed_hole && s.sill_return) else {
        return 0.0;
    };
    let Some([across, up]) = shrink(m, category, o, || true) else { return 0.0 };
    let fits = if o.object.is_some() {
        m.fitted(o).is_some()
    } else {
        let types = if category == "door" { &m.types.door } else { &m.types.window };
        types.get(&o.type_name).is_some_and(|t| t.width - across >= 1.0 && t.height - up >= 1.0)
    };
    if fits { up / if s.head { 2.0 } else { 1.0 } } else { 0.0 }
}

/// The name of the surround a type of doors or windows is given.
pub fn of_type<'a>(m: &'a Model, category: &str, object: Option<&str>, variant: &str) -> Option<&'a str> {
    let is = |x: &&SurroundOf| x.category == category && x.object.as_deref() == object && x.variant == variant;
    m.types.surround_of.iter().find(is).map(|x| x.surround.as_str())
}

/// Whether what a surround is given to is still there.
pub(crate) fn stands(m: &Model, of: &SurroundOf) -> bool {
    match &of.object {
        Some(o) => m.objects.get(o).is_some_and(|o| o.types.contains_key(&of.variant)),
        None if of.category == "door" => m.types.door.contains_key(&of.variant),
        None => m.types.window.contains_key(&of.variant),
    }
}

/// Whether wall `w` can have surrounds: straight and upright, of layers, nothing else shaping it.
fn takes(m: &Model, w: &Wall) -> bool {
    !m.types.opening_surround.is_empty() && layered_host(m, w)
}

/// An object's own sill can cut the same layers even in a project with no surrounds.
fn layered_host(m: &Model, w: &Wall) -> bool {
    w.arc == 0.0
        && w.slant == 0.0
        && w.profile.is_empty()
        && w.plan_profile.is_empty()
        && w.panel_of.is_none()
        && w.solid_cuts.is_empty()
        && m.wall_framing(w).is_none()
        && crate::curtain::pattern(m, w).is_none()
        && m.types.wall.get(&w.type_name).is_some_and(|t| t.wall_section.is_none() && !t.layers.is_empty())
}

/// The wall's own hole for `e`, from where to where along it and up: none where it isn't a rectangle.
fn rectangle(m: &Model, w: &Wall, e: &Element, o: &Opening) -> Option<walls::Hole> {
    let hole = walls::hole(m, w, e, o)?;
    let voids = m.opening_voids(e);
    if voids.is_empty() {
        return Some(hole);
    }
    let axis = w.axis();
    let [lo, hi] = square(voids.iter().flatten().flatten().map(|p| [axis.project(P2(p[0], p[1])).0, p[2]]))?;
    Some(walls::Hole { s0: lo[0], s1: hi[0], bottom: lo[1], top: hi[1] })
}

/// The rectangle whose corners and sides `points` are all on, from its lowest to its highest; none where they make another shape.
pub(crate) fn square(points: impl Iterator<Item = [f64; 2]>) -> Option<[[f64; 2]; 2]> {
    let points: Vec<[f64; 2]> = points.collect();
    let mut lo = [f64::INFINITY; 2];
    let mut hi = [f64::NEG_INFINITY; 2];
    for p in &points {
        for k in 0..2 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let on = |p: &[f64; 2]| (0..2).all(|k| (p[k] - lo[k]).min(hi[k] - p[k]) < 0.5);
    (!points.is_empty() && points.iter().all(on)).then_some([lo, hi])
}

/// Where the frame of door or window `e` stands across its wall, from its inner to its outer side, mm to the left of the wall's
/// axis: what its object has at a jamb, half way up, within the wall. None without a wall; with nothing there, the wall's middle.
pub fn frame(m: &Model, e: &Element) -> Option<[f64; 2]> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let w = m.wall(o.host)?;
    let hole = walls::hole(m, w, e, o)?;
    let (ext, int) = walls::faces(m, w);
    let (axis, z) = (w.axis(), (hole.bottom + hole.top) / 2.0);
    let (mut lo, mut hi) = (f64::INFINITY, f64::NEG_INFINITY);
    for piece in m.opening_pieces(e).iter().filter(|p| p.bottom < z && z < p.top) {
        for ring in level_outlines(&piece.tris, z) {
            let ring: Vec<P2> = ring.into_iter().map(|q| axis.project(q)).map(|(s, off)| P2(s, off)).collect();
            for [a, b] in [[hole.s0 - 1.0, hole.s0 + JAMB], [hole.s1 - JAMB, hole.s1 + 1.0]] {
                let near = geom::clip(&geom::clip(&ring, |q| q.0 - a), |q| b - q.0);
                let within = geom::clip(&geom::clip(&near, |q| q.1 - int), |q| ext - q.1);
                for q in within {
                    (lo, hi) = (lo.min(q.1), hi.max(q.1));
                }
            }
        }
    }
    let middle = ((ext + int) / 2.0 + o.frame_offset).clamp(int, ext);
    Some(if hi - lo > LEAST { [lo, hi] } else { [middle, middle] })
}

/// What stands at `frame`: with no object, a panel in the middle.
fn leaf([lo, hi]: [f64; 2], (ext, int): (f64, f64)) -> [f64; 2] {
    if hi - lo <= LEAST { [(lo - LEAF).max(int), (hi + LEAF).min(ext)] } else { [lo, hi] }
}

/// The layers of one side that turn: each its place, and how thick it is in the return.
fn returns(layers: &[Layer], order: impl Iterator<Item = usize>, turned: &Turned) -> Vec<(usize, f64)> {
    order
        .take_while(|k| layers.get(*k).is_some_and(|l| l.function != Function::Structure))
        .take(turned.layers.min(layers.len().saturating_sub(1)))
        .enumerate()
        .filter_map(|(i, k)| Some((k, turned.thicknesses.get(i).copied().flatten().unwrap_or(layers.get(k)?.thickness))))
        .collect()
}

/// The layers that turn from outside and from inside. Without a core no layer turns from both.
fn sides(layers: &[Layer], s: &Surround) -> [Vec<(usize, f64)>; 2] {
    let n = layers.len();
    let outer = returns(layers, 0..n, &s.outside);
    let inner = returns(layers, (0..n).rev(), &s.inside).into_iter().filter(|(k, _)| !outer.iter().any(|(o, _)| o == k)).collect();
    [outer, inner]
}

fn total(returns: &[(usize, f64)]) -> f64 {
    returns.iter().map(|(_, t)| t).sum()
}

/// The core of a wall of `layers`, as places in `bounds`: its structure, else all that is no finish, else all of it.
fn core(layers: &[Layer], bounds: &[f64]) -> Option<[f64; 2]> {
    let span = |is: &dyn Fn(&Layer) -> bool| {
        let (a, b) = (layers.iter().position(is)?, layers.iter().rposition(is)?);
        Some([*bounds.get(b + 1)?, *bounds.get(a)?])
    };
    span(&|l| l.function == Function::Structure).or_else(|| span(&|l| l.function != Function::Finish)).or_else(|| span(&|_| true))
}

/// What the surrounds of wall `id`'s doors and windows make of it, opening by opening, and the materials of their lintels and
/// subframes, each once.
fn found(m: &Model, id: Id) -> (Vec<Patch>, Vec<&str>) {
    /// The place of `material` past the wall's own layers.
    fn place<'a>(added: &mut Vec<&'a str>, material: &'a str) -> usize {
        added.iter().position(|x| *x == material).unwrap_or_else(|| {
            added.push(material);
            added.len() - 1
        })
    }
    let (mut out, mut lintels) = (Vec::new(), Vec::new());
    let Some(w) = m.wall(id).filter(|w| takes(m, w)) else { return (out, lintels) };
    let (layers, guid, bounds) = (m.type_layers("wall", &w.type_name), m.guid(id), walls::boundaries(m, w));
    for e in m.lookup().referrers(&guid).filter_map(|k| m.elements.get(k)) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let Some(s) = name_of(m, e).filter(|_| o.host == guid).and_then(|n| m.types.opening_surround.get(n)) else { continue };
        let Some(hole) = rectangle(m, w, e, o) else { continue };
        let Turning { patches: mut turned, subframe, wide, widened, .. } =
            turning(m, (w, e), (layers, &bounds), s, &hole).unwrap_or_default();
        if let Some(f) = s.subframe.as_ref().filter(|_| !subframe.is_empty()) {
            let layer = layers.len() + place(&mut lintels, &f.material);
            turned.extend(subframe.into_iter().map(|p| Patch { layer, ..p }));
        }
        let between = between_sills(m, (w, e), layers, s);
        let Some((l, [lo, hi])) = s.lintel.as_ref().zip(core(layers, &bounds)) else {
            out.extend(turned.into_iter().chain(between));
            continue;
        };
        let of = place(&mut lintels, &l.material);
        // Whole, and level on the thicker of the returns under it; on the other side the opening goes up to it.
        let (past, foot) = (if s.omit_jambs { 0.0 } else { wide } + widened + l.bearing, hole.top + if s.head { wide } else { 0.0 });
        out.push(Patch {
            layer: layers.len() + of,
            s: [[hole.s0 - past, hole.s1 + past]; 2],
            off: [lo, l.depth.map_or(hi, |d| (lo + d).min(bounds.first().copied().unwrap_or(hi)))],
            z: [foot, foot + l.height],
            turned: None,
        });
        out.extend(turned.into_iter().chain(between));
    }
    (out, lintels)
}

/// What parts the outer sill from the inner one, under the frame: the innermost of the layers that turn from outside, the
/// insulation as a rule, so that no cold bridge is left. Where none turns, the wall's core.
fn between_sills(m: &Model, (w, e): (&Wall, &Element), layers: &[Layer], s: &Surround) -> Option<Patch> {
    let (outer, inner) = s.outer_sill.as_ref().zip(s.inner_sill.as_ref())?;
    let (k, _) = *sides(layers, s)[0].last()?;
    let hole = placed(m, e)?.1;
    let [lo, hi] = leaf(frame(m, e)?, walls::faces(m, w));
    let middle = (lo + hi) / 2.0;
    Some(Patch {
        layer: k,
        s: [[hole.s0, hole.s1]; 2],
        off: [lo, middle],
        z: [hole.bottom - outer.thickness.max(inner.thickness), hole.bottom],
        turned: Some(middle - lo),
    })
}

/// The parts of wall `id` its openings' surrounds give to one layer or another; none where no opening has one.
pub fn around(m: &Model, id: Id) -> Vec<Patch> {
    found(m, id).0
}

/// Wall `id`'s layers as [`Patch::layer`] counts them: its type's, and after them one for each material its lintels and subframes are of.
pub fn layers(m: &Model, id: Id) -> Cow<'_, [Layer]> {
    let Some(w) = m.wall(id) else { return Cow::Borrowed(&[]) };
    let own = m.type_layers("wall", &w.type_name);
    let (_, lintels) = found(m, id);
    if lintels.is_empty() {
        return Cow::Borrowed(own);
    }
    let thickness = core(own, &walls::boundaries(m, w)).map_or(0.0, |[a, b]| b - a);
    let lintel = |material: &str| Layer { function: Function::Structure, material: material.into(), thickness, ..Layer::default() };
    Cow::Owned(own.iter().cloned().chain(lintels.into_iter().map(lintel)).collect())
}

/// What turns into an opening, and the shape of it where that isn't its hole's.
#[derive(Default)]
struct Turning {
    patches: Vec<Patch>,
    /// The subframe's parts, their layer not yet given: the jambs, the head and the bottom, where the layers turn.
    subframe: Vec<Patch>,
    /// How far the core steps back from it, at the thicker of its returns.
    wide: f64,
    /// How much wider it is at the interior face, each side.
    widened: f64,
    /// What is open of the wall, where the opening widens or is the higher on one side: outlines in plan, along the wall and
    /// across it, each from where to where up. None where it is the hole alone.
    open: Vec<(Vec<P2>, [f64; 2])>,
    /// Part of the opening over a sloped inner sill, from the back of the frame to the room.
    inner_gap: Vec<P2>,
}

/// The layers turned into both jambs of `hole`, under its head and under its sill.
fn turning(
    m: &Model,
    (w, e): (&Wall, &Element),
    (layers, bounds): (&[Layer], &[f64]),
    s: &Surround,
    hole: &walls::Hole,
) -> Option<Turning> {
    let [outer, inner] = sides(layers, s);
    let reveal = s.inner_reveal.as_ref().filter(|r| r.widen > LEAST);
    if outer.is_empty() && inner.is_empty() && reveal.is_none() {
        return None;
    }
    let (ext, int) = walls::faces(m, w);
    let [lo, hi] = frame(m, e)?;
    let (wide_out, wide_in) = (total(&outer), total(&inner));
    let wide = wide_out.max(wide_in);
    // How far in each goes, as where it stops. Behind the frame the thinner of the two goes on to the other, so that neither a
    // rib of the core nor a gap is left there.
    let mut stop_out = s.outside.depth.map_or(hi, |d| (ext - d).max(int));
    let mut stop_in = s.inside.depth.map_or(lo, |d| (int + d).min(ext));
    if !outer.is_empty() && !inner.is_empty() {
        if wide_in <= wide_out && s.inside.depth.is_none() {
            stop_in = stop_out;
        } else if wide_in > wide_out && s.outside.depth.is_none() {
            stop_out = stop_in;
        }
        stop_in = stop_in.min(stop_out);
    }
    let [near, far] = leaf([lo, hi], (ext, int));
    // A subframe fixed to the masonry fills the place behind the frame: what turns ends against it, each side's at its own face.
    if s.subframe.is_some() {
        stop_out = s.outside.depth.map_or(far, |d| (ext - d).max(far));
        stop_in = s.inside.depth.map_or(near, |d| (int + d).min(near));
    }
    // Under a lintel, which lies level, the thicker goes over the whole frame, and the other side goes up to it from there on. Its
    // returns come down behind the frame too, as thick as they are.
    let inside_up = wide_in <= wide_out;
    let (rise, thin) = ((wide_out - wide_in).abs(), wide_out.min(wide_in));
    let (back, edge, room) = if inside_up { (near, near - thin, near - thin - int) } else { (far, far + thin, ext - far - thin) };
    let up = s.head && s.lintel.is_some() && rise > LEAST && room > LEAST;
    // How the room's side widens, from behind the frame: none past the wall's ends.
    let step = near - wide_in;
    let fits = |by: f64| step - int > LEAST && hole.s0 - by > 0.0 && hole.s1 + by < w.axis().length();
    let (widened, straight) = reveal.filter(|r| fits(r.widen)).map_or((0.0, false), |r| (r.widen, r.shape == RevealShape::Straight));
    let wider = |off: f64| match () {
        () if widened <= 0.0 || off >= near => 0.0,
        () if straight => widened,
        () => widened * (near - off) / (near - int),
    };
    // Along the wall a splayed layer is as much the thicker as its side is the longer.
    let skew = if straight || widened <= 0.0 { 1.0 } else { 1.0_f64.hypot(widened / (near - int)) };
    let out = std::cell::RefCell::new(Vec::new());
    for (side, stop, outside) in [(&outer, stop_out, true), (&inner, stop_in, false)] {
        let higher = up && outside != inside_up;
        let over_stop = match () {
            () if !up => stop,
            () if higher || s.subframe.is_none() => back,
            () if outside => far,
            () => near,
        };
        let (head, mut past) = (hole.top + if higher { rise } else { 0.0 }, 0.0);
        for &(k, thick) in side {
            // From the layer's outer side, its own band, to where it stops: an L with the band.
            let (Some(&a), Some(&b)) = (bounds.get(k), bounds.get(k + 1)) else { continue };
            let along = [past, past + thick];
            past += thick;
            if thick <= LEAST {
                continue;
            }
            let patch = |s: [[f64; 2]; 2], off: [f64; 2], z: [f64; 2]| {
                if off[1] - off[0] > LEAST && z[1] - z[0] > LEAST {
                    out.borrow_mut().push(Patch { layer: k, s, off, z, turned: Some(thick) });
                }
            };
            // Each stretch across the wall: from where to where, how much wider the opening is at each end, and how thick the
            // layer is along the wall.
            let runs = |stop: f64| -> Vec<([f64; 2], [f64; 2], f64)> {
                if outside {
                    return vec![([stop, a], [0.0; 2], 1.0)];
                }
                if widened <= 0.0 {
                    return vec![([b, stop], [0.0; 2], 1.0)];
                }
                let to = stop.min(if straight { step + along[1] } else { near });
                let wide = if straight { [widened; 2] } else { [wider(b), wider(to)] };
                vec![([b, to], wide, skew), ([near, stop], [0.0; 2], 1.0)]
            };
            let jambs = |stop: f64, z: [f64; 2]| {
                if s.omit_jambs {
                    return;
                }
                for (off, wide, skew) in runs(stop) {
                    let [n, f] = along.map(|x| x * skew);
                    patch(wide.map(|x| [hole.s0 - x - f, hole.s0 - x - n]), off, z);
                    patch(wide.map(|x| [hole.s1 + x + n, hole.s1 + x + f]), off, z);
                }
                // Square behind the frame, where it widens at once.
                if straight && !outside {
                    let off = [step + along[0], step + along[1]];
                    patch([[hole.s0 - widened - along[0], hole.s0]; 2], off, z);
                    patch([[hole.s1, hole.s1 + widened + along[0]]; 2], off, z);
                }
            };
            let bottom = hole.bottom - if s.sill_return { along[0] } else { 0.0 };
            jambs(stop, [bottom, hole.top]);
            // Over the head, or under the sill, across both jambs.
            let extra = if s.omit_jambs { 0.0 } else { along[1] };
            let across = |stop: f64, z: [f64; 2]| {
                for (off, wide, skew) in runs(stop) {
                    let f = extra * skew;
                    patch(wide.map(|x| [hole.s0 - x - f, hole.s1 + x + f]), off, z);
                }
                if straight && !outside {
                    let f = widened + extra;
                    patch([[hole.s0 - f, hole.s1 + f]; 2], [step, near], z);
                }
            };
            if s.sill_return {
                across(stop, [bottom - thick, bottom]);
            }
            if !s.head {
                continue;
            }
            // Round the head each goes up as far as the one within it.
            let top = head + along[0];
            across(over_stop, [top, top + thick]);
            jambs(over_stop, [hole.top, top]);
            if higher {
                let off = if inside_up { [edge + along[0], edge + along[1]] } else { [edge - along[1], edge - along[0]] };
                patch(off.map(|o| if straight { 0.0 } else { wider(o) }).map(|x| [hole.s0 - x, hole.s1 + x]), off, [hole.top, top]);
            }
        }
    }
    let mut open = Vec::new();
    let mut inner_gap = Vec::new();
    if up || widened > 0.0 {
        // Round from the jamb at its start outside to the one at its end.
        let mut start = vec![P2(hole.s0, ext + PAST)];
        if widened > 0.0 {
            start.push(P2(hole.s0, if straight { step } else { near }));
            start.push(P2(hole.s0 - widened, if straight { step } else { int }));
        }
        start.push(P2(hole.s0 - widened, int - PAST));
        if widened > 0.0 && s.inner_sill.as_ref().is_some_and(|sill| sill.slope > 0.0) {
            let mut inside = start.clone();
            if let Some(first) = inside.first_mut() {
                first.1 = near;
            }
            inner_gap = mirrored(inside, hole);
        }
        open.push((mirrored(start, hole), [hole.bottom, hole.top]));
    }
    if up {
        let start = if inside_up {
            let x = if straight { widened } else { wider(edge) };
            vec![P2(hole.s0 - x, edge), P2(hole.s0 - widened, int), P2(hole.s0 - widened, int - PAST)]
        } else {
            vec![P2(hole.s0, ext + PAST), P2(hole.s0, edge)]
        };
        // From a little under the head, so that no skin is left between the two.
        open.push((mirrored(start, hole), [hole.top - 1.0, hole.top + rise]));
    }
    let mut subframe = Vec::new();
    if s.subframe.is_some() && wide > LEAST && far - near > LEAST {
        let side = if s.omit_jambs { 0.0 } else { wide };
        let mut part = |s: [f64; 2], z: [f64; 2]| {
            subframe.push(Patch { layer: 0, s: [s; 2], off: [near, far], z, turned: Some(wide) });
        };
        if !s.omit_jambs {
            part([hole.s0 - side, hole.s0], [hole.bottom, hole.top]);
            part([hole.s1, hole.s1 + side], [hole.bottom, hole.top]);
        }
        if s.head {
            part([hole.s0 - side, hole.s1 + side], [hole.top, hole.top + wide]);
        }
        if s.sill_return {
            part([hole.s0 - side, hole.s1 + side], [hole.bottom - wide, hole.bottom]);
        }
    }
    Some(Turning { patches: out.into_inner(), subframe, wide, widened, open, inner_gap })
}

/// The outline whose one side is `start`, along the wall and across it, and whose other is the same at the hole's other jamb.
fn mirrored(mut start: Vec<P2>, hole: &walls::Hole) -> Vec<P2> {
    start.dedup_by(|a, b| a.dist(*b) < LEAST);
    let end: Vec<P2> = start.iter().rev().map(|q| P2(hole.s0 + hole.s1 - q.0, q.1)).collect();
    start.into_iter().chain(end).collect()
}

/// A sill where it stands: along the wall, and across it from the frame to its edge, mm to the left of the wall's axis.
struct Placed<'a> {
    sill: &'a Sill,
    /// Non-rectangular clearance above the board, in wall coordinates. The ears embedded in the wall stay covered.
    gap: Vec<P2>,
    s: [f64; 2],
    frame: f64,
    edge: f64,
    /// How far from `frame` it lies level under the frame, before it slopes, mm.
    level: f64,
    /// The opening's bottom, its top by the frame.
    z: f64,
}

impl Placed<'_> {
    /// How far its top has dropped `t` mm from where it starts.
    fn drop(&self, t: f64) -> f64 {
        (t - self.level).max(0.0) * self.sill.slope / 100.0
    }

    /// Its solid, or with `edge` and `s` of their own a part of it, `flat` up to the opening's bottom.
    fn solid(&self, w: &Wall, s: [f64; 2], edge: f64, flat: bool) -> Vec<[P3; 3]> {
        let (axis, out, far) = (w.axis(), (edge - self.frame).signum(), (edge - self.frame).abs());
        // Across the wall and up: along its top and back along its underside.
        let mut at = vec![0.0, far];
        if self.sill.slope > 0.0 && self.level > LEAST && self.level < far - LEAST {
            at.insert(1, self.level);
        }
        let top = at.iter().map(|t| P2(*t, if flat { 0.0 } else { -self.drop(*t) }));
        let ring: Vec<P2> = top.chain(at.iter().rev().map(|t| P2(*t, -self.drop(*t) - self.sill.thickness))).collect();
        let place = |s: f64, q: P2| {
            let p = axis.at(s, self.frame + out * q.0);
            [p.0, p.1, self.z + q.1]
        };
        let mut tris = Vec::new();
        for t in geom::triangulate(&ring) {
            let [a, b, c] = t.map(|i| ring.get(i).copied().unwrap_or_default());
            tris.push([a, b, c].map(|q| place(s[0], q)));
            tris.push([a, c, b].map(|q| place(s[1], q)));
        }
        // The ring runs clockwise, its triangles the other way or not as they are cut: each side faces as its ends do.
        let ends = geom::triangulate(&ring).first().map_or(0.0, |t| {
            let [a, b, c] = t.map(|i| ring.get(i).copied().unwrap_or_default());
            geom::area(&[a, b, c])
        });
        let same = ends * geom::area(&ring) > 0.0;
        for (p, q) in geom::ring_edges(&ring) {
            let (p, q) = if same { (p, q) } else { (q, p) };
            let (a, b, c, d) = (place(s[0], q), place(s[0], p), place(s[1], p), place(s[1], q));
            tris.extend([[a, b, c], [a, c, d]]);
        }
        let volume: f64 = tris.iter().map(|t| signed(t, tris.first().map_or([0.0; 3], |f| f[0]))).sum();
        if volume < 0.0 {
            tris.iter_mut().for_each(|t| t.swap(1, 2));
        }
        tris
    }
}

/// Six times the volume of the tetrahedron from `o` to triangle `t`, above 0 where it faces away.
fn signed(t: &[P3; 3], o: P3) -> f64 {
    let [a, b, c] = t.map(|p| [p[0] - o[0], p[1] - o[1], p[2] - o[2]]);
    a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
}

/// The box `piece` is, its least and its greatest corner; none of any other shape.
fn boxed(piece: &Piece) -> Option<[P3; 2]> {
    // Two triangles a side; more, where a side is cut up, is no board of a window's.
    if !(12..=64).contains(&piece.tris.len()) || !piece.holes.is_empty() || piece.surface {
        return None;
    }
    let (mut lo, mut hi) = ([f64::INFINITY; 3], [f64::NEG_INFINITY; 3]);
    for p in piece.tris.iter().flatten() {
        for k in 0..3 {
            (lo[k], hi[k]) = (lo[k].min(p[k]), hi[k].max(p[k]));
        }
    }
    let corner = |p: &P3| (0..3).all(|k| (p[k] - lo[k]).min(hi[k] - p[k]) < LEAST);
    (piece.tris.iter().flatten().all(corner) && (0..3).all(|k| hi[k] - lo[k] > LEAST)).then_some([lo, hi])
}

/// Which of the faces at `ext` and `int` a board from `lo` to `hi` across the wall goes past from within it: the exterior one, or
/// the interior one. None past neither, or through the wall.
fn past([lo, hi]: [f64; 2], (ext, int): (f64, f64)) -> Option<bool> {
    let (out, into) = (hi > ext + LEAST && lo < ext - LEAST, lo < int - LEAST && hi > int + LEAST);
    (out != into).then_some(out)
}

/// Where the edge of `piece`, an object's own sill board, is across a wall `half` its thickness either side, in the object's axes:
/// past the wall's face, wherever the frame is. None for any other piece, or where a frame moved by `offset` passes that edge.
pub(crate) fn board_edge(piece: &Piece, half: f64, offset: f64) -> Option<f64> {
    if half <= 0.0 || piece.top > LEAST {
        return None;
    }
    let [lo, hi] = boxed(piece)?;
    let (lo, hi) = (lo[1], hi[1]);
    let (edge, frame) = if past([lo, hi], (half, -half))? { (hi, lo) } else { (lo, hi) };
    ((edge - frame) * (edge - frame - offset) > 0.0).then_some(edge)
}

/// A sill board of a door's or a window's own object, under its opening and past one face of the wall: along the wall, across it
/// and up.
struct Board {
    s: [f64; 2],
    off: [f64; 2],
    z: [f64; 2],
    outer: bool,
}

/// The sill boards `e`'s own object has under its opening, `bottom` up, in a straight, upright wall.
fn own_boards(m: &Model, w: &Wall, e: &Element, bottom: f64) -> Vec<Board> {
    let (Element::Door(o) | Element::Window(o)) = e else { return Vec::new() };
    if w.arc != 0.0 || w.slant != 0.0 || w.panel_of.is_some() || crate::curtain::pattern(m, w).is_some() || !m.opening_board(o) {
        return Vec::new();
    }
    let (axis, faces) = (w.axis(), walls::faces(m, w));
    let board = |mut piece: Piece| {
        if piece.top > bottom + LEAST {
            return None;
        }
        // In the wall's own axes, which needn't be the model's.
        for p in piece.tris.iter_mut().flatten() {
            let (s, off) = axis.project(P2(p[0], p[1]));
            (p[0], p[1]) = (s, off);
        }
        let [lo, hi] = boxed(&piece)?;
        let off = [lo[1], hi[1]];
        Some(Board { s: [lo[0], hi[0]], off, z: [lo[2], hi[2]], outer: past(off, faces)? })
    };
    m.opening_pieces(e).into_iter().filter_map(board).collect()
}

/// The surround that gives door or window `e` its sill on one side of the wall, the exterior one where `outer`: its object's own
/// board there isn't built ([`Model::opening_pieces`]), so that there is one sill a side.
pub fn sill_from<'a>(m: &'a Model, e: &'a Element, outer: bool) -> Option<&'a str> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let name = name_of(m, e)?;
    let s = m.types.opening_surround.get(name)?;
    if outer { s.outer_sill.as_ref() } else { s.inner_sill.as_ref() }?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    rectangle(m, w, e, o).map(|_| name)
}

/// The sills of door or window `e`, and its hole, in a wall that takes its surround.
fn placed<'a>(m: &'a Model, e: &'a Element) -> Option<(&'a Wall, walls::Hole, Vec<Placed<'a>>)> {
    if m.types.opening_surround.values().all(|s| s.outer_sill.is_none() && s.inner_sill.is_none()) {
        return None;
    }
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let s = name_of(m, e).and_then(|n| m.types.opening_surround.get(n))?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    let hole = rectangle(m, w, e, o)?;
    let (ext, int) = walls::faces(m, w);
    let [lo, hi] = leaf(frame(m, e)?, (ext, int));
    // The outer one goes in under the frame as far as its middle, and no further: the two never meet through the wall.
    let middle = (lo + hi) / 2.0;
    let (wider, gap) = shaped(m, e).map(|t| (t.widened, t.inner_gap)).unwrap_or_default();
    let one = |sill: &'a Option<Sill>, face: f64, out: f64, gap: Vec<P2>| {
        let sill = sill.as_ref()?;
        let (edge, frame) = (face + out * sill.overhang, if out > 0.0 { middle } else { lo });
        // The inner one as wide as the opening is at the face.
        let sides = sill.sides + if out < 0.0 { wider } else { 0.0 };
        let s = [hole.s0 - sides, hole.s1 + sides];
        ((edge - frame).abs() > LEAST).then_some(Placed {
            sill,
            gap,
            s,
            frame,
            edge,
            level: if out > 0.0 { hi - middle } else { 0.0 },
            z: hole.bottom,
        })
    };
    let all: Vec<_> = [one(&s.outer_sill, ext, 1.0, Vec::new()), one(&s.inner_sill, int, -1.0, gap)].into_iter().flatten().collect();
    (!all.is_empty()).then_some((w, hole, all))
}

/// The sills of door or window `e` where they stand: the outer one from the middle of the frame out, the inner one from
/// its inner side in.
pub fn sills(m: &Model, e: &Element) -> Vec<Piece> {
    let Some((w, _, all)) = placed(m, e) else { return Vec::new() };
    let axis = w.axis();
    let made = all.iter().map(|p| {
        let outline = [(p.s[0], p.frame), (p.s[1], p.frame), (p.s[1], p.edge), (p.s[0], p.edge)].map(|(s, off)| axis.at(s, off));
        let drop = p.drop((p.edge - p.frame).abs());
        let mut outline = outline.to_vec();
        if geom::area(&outline) < 0.0 {
            outline.reverse();
        }
        Piece {
            tris: p.solid(w, p.s, p.edge, false),
            caps: 0,
            surface: false,
            no_volume: false,
            outline,
            holes: Vec::new(),
            bottom: p.z - drop - p.sill.thickness,
            top: p.z,
            material: p.sill.material.clone(),
            round: false,
            vis: None,
            shadow: Default::default(),
            tint: None,
            texture_map: None,
            layer: None,
        }
    });
    made.collect()
}

/// What a plan shows of `e`'s outer and inner sill: the edge of each that goes past the wall's face, which it covers.
pub fn sill_edges(m: &Model, e: &Element) -> [Option<Vec<P2>>; 2] {
    let Some((w, _, all)) = placed(m, e) else { return [None, None] };
    let (axis, (ext, int)) = (w.axis(), walls::faces(m, w));
    [true, false].map(|outer| {
        let p = all.iter().find(|p| (p.edge > p.frame) == outer && p.sill.overhang > LEAST)?;
        let face = if outer { ext } else { int };
        Some([(p.s[0], face), (p.s[0], p.edge), (p.s[1], p.edge), (p.s[1], face)].map(|(s, off)| axis.at(s, off)).to_vec())
    })
}

/// What is open of its wall at door or window `e`, where it widens or is the higher on one side of its frame.
fn shaped(m: &Model, e: &Element) -> Option<Turning> {
    let shapes = |s: &Surround| s.inner_reveal.is_some() || s.head && s.lintel.is_some();
    if !m.types.opening_surround.values().any(shapes) {
        return None;
    }
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    let s = name_of(m, e).and_then(|n| m.types.opening_surround.get(n)).filter(|s| shapes(s))?;
    let w = m.wall(o.host).filter(|w| takes(m, w))?;
    let hole = rectangle(m, w, e, o)?;
    let found = turning(m, (w, e), (m.type_layers("wall", &w.type_name), &walls::boundaries(m, w)), s, &hole)?;
    Some(found).filter(|t| !t.open.is_empty())
}

/// How much wider than its hole door or window `e` is at the wall's interior face, each side, mm.
pub fn widened(m: &Model, e: &Element) -> f64 {
    shaped(m, e).map_or(0.0, |t| t.widened)
}

/// The voids door or window `e` cuts its wall with, in the model's axes, less its sills': its object's, or the shape its surround
/// gives it. None, the rectangle of its size.
pub fn voids(m: &Model, e: &Element) -> Vec<Vec<[P3; 3]>> {
    let Some((t, axis)) = shaped(m, e).zip(host(m, e).map(Wall::axis)) else { return m.opening_voids(e) };
    let solid = |(ring, z): &(Vec<P2>, [f64; 2])| {
        let at = |z: f64| ring.iter().map(|q| axis.at(q.0, q.1)).map(|q| [q.0, q.1, z]).collect();
        walls::slant::closed(at(z[0]), at(z[1]))
    };
    t.open.iter().map(solid).collect()
}

fn host<'a>(m: &'a Model, e: &Element) -> Option<&'a Wall> {
    let (Element::Door(o) | Element::Window(o)) = e else { return None };
    m.wall(o.host)
}

/// What door or window `e` cuts its wall with in place of the rectangle of its size, in the model's axes: its voids
/// ([`voids`]), and the recesses its sills and its object's own sill boards stand in.
pub(crate) fn cuts(m: &Model, e: &Element) -> Vec<Vec<[P3; 3]>> {
    let mut out = voids(m, e);
    let (Element::Door(o) | Element::Window(o)) = e else { return out };
    let sills = placed(m, e);
    if sills.is_none() && !m.opening_board(o) {
        return out;
    }
    let Some((w, hole)) = m.wall(o.host).and_then(|w| Some((w, rectangle(m, w, e, o)?))) else { return out };
    let (own, all) = (own_boards(m, w, e, hole.bottom), sills.map(|(_, _, all)| all).unwrap_or_default());
    if own.is_empty() && all.is_empty() {
        return out;
    }
    let ((ext, int), axis) = (walls::faces(m, w), w.axis());
    let (ext, int) = (ext + PAST, int - PAST);
    if out.is_empty() {
        let ring = |z: f64| {
            let at = |s: f64, off: f64| axis.at(s, off);
            [at(hole.s0, int), at(hole.s1, int), at(hole.s1, ext), at(hole.s0, ext)].map(|q| [q.0, q.1, z]).to_vec()
        };
        out.push(walls::slant::closed(ring(hole.bottom), ring(hole.top)));
    }
    for b in &own {
        let [lo, hi] = if b.outer { [b.off[0], ext.max(b.off[1])] } else { [int.min(b.off[0]), b.off[1]] };
        let ring = |z: f64| {
            let at = [(b.s[0], lo), (b.s[1], lo), (b.s[1], hi), (b.s[0], hi)].map(|(s, off)| axis.at(s, off));
            at.map(|q| [q.0, q.1, z]).to_vec()
        };
        out.push(walls::slant::closed(ring(b.z[0]), ring(b.z[1])));
    }
    for p in &all {
        let edge = if p.edge > p.frame { ext.max(p.edge) } else { int.min(p.edge) };
        out.push(p.solid(w, p.s, edge, false));
        // Between the jambs, what a sloping one leaves over it too.
        if !p.gap.is_empty() {
            let ring = |top: bool| {
                p.gap
                    .iter()
                    .map(|q| {
                        let at = axis.at(q.0, q.1);
                        let depth = if top { 0.0 } else { p.sill.thickness + p.drop((q.1 - p.frame).abs()) };
                        [at.0, at.1, p.z - depth]
                    })
                    .collect()
            };
            out.push(walls::slant::closed(ring(false), ring(true)));
        } else if p.sill.slope > 0.0 {
            out.push(p.solid(w, [hole.s0, hole.s1], edge, true));
        }
    }
    out
}
