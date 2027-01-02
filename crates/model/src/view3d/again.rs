//! What an edit reaches in what is kept of each element: its triangles in a scene, its solids in a section, what a schedule
//! measures of it. What an element's solid depends on, besides itself:
//! - what it points at and what points at it (`Element::refs`, `Lookup::referrers`): a door's wall, a wall's doors, a level's
//!   elements, a roof a wall is attached to;
//! - what touches it: a wall's joins, a slab cut by a shaft. Each element made again is compared with what was kept, and
//!   only one that came out otherwise, or one the edit touched, makes those its box touches (grown a little) be made again, until
//!   none does;
//! - the library (types, materials, objects) and the project's settings: after an edit of those all is made again.

use super::P3;
use crate::ids::Changed;
use crate::model::Element;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Model;
use std::collections::BTreeSet;
use std::collections::HashMap;

/// How far past an element's box another's must lie not to be touched by it, mm: more than a wall's join reaches past its faces.
pub const REACH: f64 = 10.0;

/// Past this share of the elements made again, the whole scene is made instead.
const MOST: usize = 4;

/// The rounds of making again before the whole scene is made instead: a chain of joins this long is a whole model's.
const ROUNDS: usize = 64;

/// What a view keeps of each element, made of the model and brought up to date by [`made_again`]: a scene's triangles, a
/// section's solids.
pub trait Kept {
    fn joins(&self) -> u32 {
        0
    }
    /// What it holds of one element.
    type Of: Default;
    /// Where what it holds of `id` is, if anything.
    fn bounds(&self, id: Id) -> Option<[P3; 2]>;
    /// The elements it holds something of that touch one of `boxes`.
    fn touching(&self, boxes: &[[P3; 2]]) -> BTreeSet<Id>;
    /// The elements of `after` that it holds nothing of though they could have something: what touches one may give it some. A
    /// component, a door or a window has none by its own object, which its host alone changes, unless solids are taken from it.
    fn empty(&self, after: &Model) -> Vec<Id> {
        let placed = |e: &Element| matches!(e, Element::Component(_) | Element::Door(_) | Element::Window(_));
        let could = |id: Id, e: &Element| draws(e) && (!placed(e) || after.solid_target(id)) && self.bounds(id).is_none();
        after.elements.iter().filter(|(id, e)| could(**id, e)).map(|(id, _)| *id).collect()
    }
    /// What it would hold of `elements`, of `m`, each as the whole computation makes it.
    fn make(&self, m: &Model, elements: &[(Id, &Element)], index: &crate::walls::Index) -> HashMap<Id, Self::Of>;
    /// Whether `made` (none: nothing) isn't what it holds of `id`.
    fn differs(&self, id: Id, made: Option<&Self::Of>) -> bool;
    /// Where `made` is.
    fn bounds_of(made: &Self::Of) -> Option<[P3; 2]>;
}

/// An elevation arc can cut a wall seat, but cannot take part in an
/// end mitre, a crossing of rectangular runs or an automatic slab cut.
/// A framed floor or roof can still rest on the beam and a stair can
/// meet it overhead. Explicit dependencies are followed separately.
fn near_arc(m: &Model, beam: Id, id: Id, index: &crate::walls::Index) -> bool {
    if m.solid_target(id) {
        return true;
    }
    match m.elements.get(id) {
        Some(Element::Wall(_)) => crate::walls::beam_precedes(m, id, beam, Some(index)),
        Some(Element::Floor(f)) => m.floor_framing(f).is_some(),
        Some(Element::Roof(r)) => m.roof_framing(r).is_some(),
        Some(Element::Stair(_) | Element::FramingSystem(_) | Element::FramingMember(_)) => true,
        _ => false,
    }
}

/// The elements of `after` an edit from `before` reaches in what `kept` holds, each made again: what the edit touched, with what
/// points at it and what it points at, and what touches (grown by [`REACH`]) one that came out otherwise, until none does.
pub fn made_again<K: Kept>(kept: &K, before: &Model, after: &Model, cancelled: &(dyn Fn() -> bool + Sync)) -> Made<K::Of> {
    let Changed::Ids(changed) = after.changed_since(before) else { return Made::Whole };
    made_again_of(kept, before, after, &changed, cancelled)
}

/// What a door or window inherits from its host in `opening_placement`, `opening_depth_at` and `walls::hole`.
/// Joins, trims and the top of a wall change the hole in the wall, not the insert's own solid.
/// Compare actual base elevations too: a level can move without changing the wall record.
fn same_opening_host(before: &Model, after: &Model, host: Guid) -> bool {
    let (Some(a), Some(b)) = (before.wall(host), after.wall(host)) else { return false };
    a.start == b.start
        && a.end == b.end
        && a.arc == b.arc
        && a.slant == b.slant
        && a.type_name == b.type_name
        && a.location == b.location
        && a.reference_offset == b.reference_offset
        && a.opening_depth == b.opening_depth
        && a.plan_profile == b.plan_profile
        && before.own_base(a) == after.own_base(b)
}

/// [`made_again`], of an edit that changed elements `changed` and nothing else what is kept is made of.
pub fn made_again_of<K: Kept>(
    kept: &K,
    before: &Model,
    after: &Model,
    changed: &BTreeSet<Id>,
    cancelled: &(dyn Fn() -> bool + Sync),
) -> Made<K::Of> {
    let (old, new) = (before.lookup(), after.lookup());
    // The walls' and runs' index kept with the model, brought up to date from the one before by what changed.
    let mut index = after.wall_index();
    if kept.joins() != 0 {
        index = std::sync::Arc::new((*index).clone().for_layers(kept.joins()));
    }
    let thickest =
        [before, after].iter().flat_map(|m| m.types.wall.values().map(|t| t.thickness)).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // What it holds nothing of yet that could have something: what touches it may give it some.
    let mut empty = None;
    let mut same_hosts = HashMap::new();
    let mut made: HashMap<Id, K::Of> = HashMap::new();
    // What is to be made next: what the edit touched, then what touches what came out otherwise.
    let mut pending: BTreeSet<Id> = changed.clone();
    // What came out otherwise in the round before, whose pointers either way are made in this one.
    let mut moved: Vec<Id> = Vec::new();
    let nothing = BTreeSet::new();
    for _ in 0..ROUNDS {
        if pending.is_empty() && moved.is_empty() {
            return Made::Some(made);
        }
        if cancelled() {
            return Made::Cancelled;
        }
        // With what points either way at what the edit touched or what came out otherwise; one touched that came out as it was
        // changes nothing for its own.
        let edited = if made.is_empty() { &pending } else { &nothing };
        let mut wanted: BTreeSet<Id> = BTreeSet::new();
        wanted.extend(pending.iter().copied());
        for &id in edited.iter().chain(&moved) {
            for (m, lookup) in [(before, &old), (after, &new)] {
                let Some(e) = m.elements.get(id) else { continue };
                if let Some(g) = m.elements.guid(id) {
                    wanted.extend(lookup.referrers(&g));
                    // A hidden operator can move outside the old extent and still
                    // change its targets. Follow links even when boxes do not meet.
                    for (target, links) in m.solid_operations.iter() {
                        if links.iter().any(|op| op.operator == g)
                            && let Some(t) = m.elements.id(*target)
                        {
                            wanted.insert(t);
                        }
                    }
                }
                // A temporary 3D view can be recreated on each edit and refer to every
                // hidden element. It controls how solids are shown, never how they are
                // made. Scene::patched compares the two looks separately.
                if !matches!(e, Element::View3D(_)) {
                    wanted.extend(e.refs().iter().filter_map(|g| after.elements.id(*g)));
                }
            }
        }
        // Levels, dimensions and tags may refer to a wall or be referred to, but have no solids.
        // A wall's referrers and the bounds of a neighbouring slab can both include every window.
        // Keep changed inserts and targets of solid operations even when the host stayed put.
        wanted.retain(|&id| {
            if changed.contains(&id) {
                return true;
            }
            match after.elements.get(id) {
                Some(Element::Door(o) | Element::Window(o)) => {
                    before.solid_target(id)
                        || after.solid_target(id)
                        || !*same_hosts.entry(o.host).or_insert_with(|| same_opening_host(before, after, o.host))
                }
                Some(e) => draws(e),
                None => true,
            }
        });
        let fresh: Vec<(Id, &Element)> =
            wanted.iter().filter(|id| !made.contains_key(id)).filter_map(|id| Some((*id, after.elements.get(*id)?))).collect();
        if (made.len() + fresh.len()) * MOST > after.elements.len().max(1) {
            return Made::Whole;
        }
        let mut own = kept.make(after, &fresh, &index);
        // Where what came out otherwise was and is: what the edit touched (gone, too) and what was made unlike before.
        let mut regions: Vec<[P3; 2]> = Vec::new();
        let mut single = None;
        moved = Vec::new();
        for id in wanted.iter().filter(|id| !made.contains_key(id)) {
            let now = own.get(id);
            if changed.contains(id) || kept.differs(*id, now) {
                let prior = regions.len();
                regions.extend(kept.bounds(*id));
                regions.extend(now.and_then(K::bounds_of));
                regions.extend(shaft_reach(before, *id));
                regions.extend(shaft_reach(after, *id));
                if regions.len() > prior {
                    single = (prior == 0).then_some(*id);
                }
                // Both directions of the edited elements' links were already followed above.
                if !changed.contains(id) {
                    moved.push(*id);
                }
            }
        }
        // Gone, it was made as nothing.
        for id in &wanted {
            if !made.contains_key(id) {
                made.insert(*id, own.remove(id).unwrap_or_default());
            }
        }
        if regions.is_empty() {
            pending.clear();
            continue;
        }
        let grown: Vec<[P3; 2]> = regions.iter().map(|[lo, hi]| [lo.map(|v| v - REACH), hi.map(|v| v + REACH)]).collect();
        pending = kept.touching(&grown);
        // A wall joins another whose location line comes within the thickest wall's thickness of its end, which its own
        // box, cut back at a join, may be farther from.
        let near: Vec<([f64; 4], f64, f64)> = regions.iter().map(|[lo, hi]| ([lo[0], lo[1], hi[0], hi[1]], lo[2], hi[2])).collect();
        pending.extend(old.walls_near_at(&near, thickest + REACH));
        pending.extend(new.walls_near_at(&near, thickest + REACH));
        pending.extend(empty.get_or_insert_with(|| kept.empty(after)).iter().copied());
        // Restrict only this round's spatial candidates. Keep the usual
        // propagation when an arc straightens, another solid changed too,
        // or a newly cut wall goes on to affect its own neighbours.
        if let Some(beam) = single
            && [before, after].iter().all(|m| {
                matches!(m.elements.get(beam), Some(e @ Element::Beam(r)) if r.rise != 0.
                && m.run_geom(e).is_some_and(|g| g.half_angle != 0.))
            })
        {
            pending.retain(|&id| near_arc(before, beam, id, &index) || near_arc(after, beam, id, &index));
        }
        // A placed object gets its geometry through its own definition,
        // host and explicit references. Nearby edits alone cannot alter
        // a free copy. References are followed separately in both directions
        // above, including the operator of a subtraction that moved away.
        pending.retain(|id| {
            !made.contains_key(id)
                && !matches!(after.elements.get(*id),
                Some(Element::Component(c)) if c.host.is_none() && c.panel.is_none()
                    && c.adaptive.is_none() && c.solid_cuts.is_empty()
                    && !after.solid_target(*id) && !before.solid_target(*id))
        });
    }
    Made::Whole
}

/// Boxes, in a coarse grid of cells, so whether a box touches one of them asks only those in the cells it is in.
pub struct Reach<'a> {
    boxes: &'a [[P3; 2]],
    cells: HashMap<[i64; 3], Vec<usize>>,
    /// Those over too many cells to list in each: asked of every box.
    everywhere: Vec<usize>,
}

impl<'a> Reach<'a> {
    /// A cell's side, mm: a storey.
    const CELL: f64 = 4000.0;
    /// The most cells a box is listed in.
    const MOST: i64 = 4096;

    /// The cells a box is in, or none where they are too many (or it isn't finite).
    pub fn cells([lo, hi]: &[P3; 2]) -> Option<[std::ops::RangeInclusive<i64>; 3]> {
        let at = |v: f64| (v / Self::CELL).floor();
        let (a, b) = (lo.map(at), hi.map(at));
        if !a.iter().chain(&b).all(|v| v.is_finite() && v.abs() < 1e12) {
            return None;
        }
        let (a, b) = (a.map(|v| v as i64), b.map(|v| v as i64));
        let count = (0..3).try_fold(1i64, |n, k| n.checked_mul(b[k] - a[k] + 1))?;
        (count <= Self::MOST).then(|| std::array::from_fn(|k| a[k]..=b[k]))
    }

    pub fn of(boxes: &'a [[P3; 2]]) -> Reach<'a> {
        let mut out = Reach { boxes, cells: HashMap::new(), everywhere: Vec::new() };
        for (n, b) in boxes.iter().enumerate() {
            match Self::cells(b) {
                Some([xs, ys, zs]) => {
                    for x in xs {
                        for y in ys.clone() {
                            for z in zs.clone() {
                                out.cells.entry([x, y, z]).or_default().push(n);
                            }
                        }
                    }
                }
                None => out.everywhere.push(n),
            }
        }
        out
    }

    /// Whether `b` touches one of the boxes.
    pub fn touches(&self, b: &[P3; 2]) -> bool {
        let meets = |n: &usize| self.boxes.get(*n).is_some_and(|g| (0..3).all(|k| b[0][k] <= g[1][k] && g[0][k] <= b[1][k]));
        if self.everywhere.iter().any(meets) {
            return true;
        }
        match Self::cells(b) {
            Some([xs, ys, zs]) => xs
                .into_iter()
                .any(|x| ys.clone().any(|y| zs.clone().any(|z| self.cells.get(&[x, y, z]).is_some_and(|ns| ns.iter().any(meets))))),
            None => self.boxes.iter().enumerate().any(|(n, _)| meets(&n)),
        }
    }
}

/// What making again found.
pub enum Made<T> {
    Some(HashMap<Id, T>),
    Whole,
    Cancelled,
}

/// Whether the scene makes triangles of an element of this kind.
pub fn draws(e: &Element) -> bool {
    e.run().is_some()
        || matches!(
            e,
            Element::Wall(_)
                | Element::Floor(_)
                | Element::Ceiling(_)
                | Element::Roof(_)
                | Element::Column(_)
                | Element::StructuralColumn(_)
                | Element::Footing(_)
                | Element::FramingMember(_)
                | Element::FramingSystem(_)
                | Element::Rebar(_)
                | Element::Mass(_)
                | Element::Toposolid(_)
                | Element::Shell(_)
                | Element::Morph(_)
                | Element::Component(_)
                | Element::Stair(_)
                | Element::Ramp(_)
                | Element::Railing(_)
                | Element::Door(_)
                | Element::Window(_)
        )
}

/// Where shaft `id` cuts, in `m`: its plan box over its span.
fn shaft_reach(m: &Model, id: Id) -> Option<[P3; 2]> {
    if !matches!(m.elements.get(id), Some(e) if e.category() == "shaft") {
        return None;
    }
    let shafts = m.derived.shafts(&m.elements, || m.shaft_table());
    let s = shafts.iter().find(|s| s.id == id)?;
    Some([[s.plan[0], s.plan[1], s.bottom], [s.plan[2], s.plan[3], s.top]])
}
