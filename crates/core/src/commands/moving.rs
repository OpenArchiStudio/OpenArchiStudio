//! Move, copy, paste, rotate, mirror, align, and what a dimension moves.

use super::*;
use crate::model::{DimensionHost, WitnessAttachment};

/// Keep the initial world point for measuring displacement. Only the
/// name of the selected end or face changes when the host turns over.
pub(super) fn turned_witnesses(d: &Dimension3D, turn: impl Fn(Reference) -> Reference) -> Option<[Option<DimensionHost>; 2]> {
    let original = &d.chain.as_ref()?.anchors;
    let mut anchors = *original;
    for a in anchors.iter_mut().flatten() {
        let line = |face, point| Reference { point, ..Reference::line(a.element, face) };
        match &mut a.attachment {
            Some(WitnessAttachment::WallEnd { end, .. }) => {
                if let Some(other) = turn(line(Face::Centre, Some(*end))).point {
                    *end = other;
                }
            }
            Some(WitnessAttachment::Reference { face, end, .. }) => {
                let r = turn(line(*face, *end));
                (*face, *end) = (r.face, r.point);
            }
            _ => {}
        }
    }
    (anchors != *original).then_some(anchors)
}

/// An error naming the pinned elements among `ids`, which command `c` would `verb`; a command that changes where an
/// element is calls this before it touches the model.
pub(super) fn refuse_pinned(c: &str, m: &Model, ids: &[Id], verb: &str) -> Result<(), String> {
    let mut pinned: Vec<Id> = ids.iter().copied().filter(|id| m.is_pinned(*id)).collect();
    pinned.sort_unstable();
    pinned.dedup();
    let name = |id: Id| format!("{} {id}", m.elements.get(id).map_or("element", Element::category));
    match pinned.as_slice() {
        [] => Ok(()),
        [one] => Err(bad(c, format!("{} is pinned: `unpin` it first to {verb} it", name(*one)))),
        many => Err(bad(
            c,
            format!("{} are pinned: `unpin` them first to {verb} them", many.iter().map(|id| name(*id)).collect::<Vec<_>>().join(", ")),
        )),
    }
}

/// Take elements by `mo`, keeping walls joined: walls joined to a taken wall stretch to stay
/// joined, and doors and windows in walls that changed keep their place or go with their wall.
/// With `end` (`Some(true)` the start, `Some(false)` the end), only that end of one wall or one run goes.
pub(super) fn relocate(c: &str, s: &mut Session, ids: &[Id], mo: &Motion, end: Option<bool>) -> Result<(), String> {
    let m = &s.model;
    // The walls, and what points at each: found among those, not every element.
    let lookup = m.lookup();
    // What is on a face of a floor, a ceiling or a roof taken whole goes with it, as Revit's hosted elements do; what is
    // on a wall's side keeps its place along it, so the wall takes it (mirrored, from its other end).
    let (carried_faces, on_sides) = face_hosted(m, ids);
    let mut ids: Vec<Id> = if end.is_none() {
        ids.iter().copied().filter(|id| !on_sides.contains(id)).chain(carried_faces.into_iter().filter(|id| !ids.contains(id))).collect()
    } else {
        ids.to_vec()
    };
    // A manual framing system carries its members: they are its own, not their host's.
    if end.is_none() {
        let systems: BTreeSet<Guid> = ids
            .iter()
            .filter_map(|id| match m.elements.get(*id) {
                Some(Element::FramingSystem(sys)) if sys.host.is_none() => Some(m.guid(*id)),
                _ => None,
            })
            .collect();
        if !systems.is_empty() {
            for (member, e) in m.elements.iter() {
                if let Element::FramingMember(mb) = e
                    && mb.system.is_some_and(|system| systems.contains(&system))
                    && !ids.contains(member)
                {
                    ids.push(*member);
                }
            }
        }
    }
    let ids = ids.as_slice();
    let sides: Vec<(Id, Element)> = if end.is_none() && mo.mirror {
        on_sides.iter().filter_map(|id| Some((*id, side_mirrored(m, m.elements.get(*id)?)?))).collect()
    } else {
        Vec::new()
    };
    let f = mo.map;
    let moving: BTreeSet<Id> = ids.iter().copied().collect();
    let moving_guids: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // A wall carries its doors and windows, or shifts them when its start moves: a pinned one stops the wall too.
    let mut with_openings = ids.to_vec();
    if end != Some(false) {
        with_openings.extend(hosted_openings(m, &moving_guids));
    }
    refuse_pinned(c, m, &with_openings, "move")?;
    let heads = tag_heads(m, ids, mo);
    // Doors and windows of walls taken whole ride along.
    let carried = |host: Guid| moving_guids.contains(&host) && end.is_none();
    let mut walls: BTreeMap<Id, Wall> = BTreeMap::new();
    let mut others: Vec<(Id, Element)> = Vec::new();
    // The runs taken, as they were and as they now stand: what stretches to keep its joins with them.
    let mut taken: BTreeMap<Id, (crate::model::Run, crate::model::Run)> = BTreeMap::new();
    for &id in ids {
        match transformed(c, m, id, mo, &moving)? {
            Element::Wall(mut w) => {
                match (end, m.wall(id)) {
                    (Some(true), Some(old)) => w.end = old.end,
                    (Some(false), Some(old)) => w.start = old.start,
                    _ => {}
                }
                walls.insert(id, w);
            }
            Element::Door(o) | Element::Window(o) if moving_guids.contains(&o.host) => {}
            // Moving one end of a run or a grid: the other end stays where it was, as a wall's does.
            mut e => {
                if let (Some(at_start), Some(me), Some(old)) = (end, e.run_mut(), m.run_of(id)) {
                    if at_start { me.end = old.end } else { me.start = old.start }
                }
                if let (Some(at_start), Element::Grid(me), Some(Element::Grid(old))) = (end, &mut e, m.elements.get(id)) {
                    if at_start { me.end = old.end } else { me.start = old.start }
                }
                if let (Some(before), Some(after)) = (m.run_of(id).cloned(), e.run().cloned()) {
                    taken.insert(id, (before, after));
                }
                others.push((id, e));
            }
        }
    }
    let old = |id: &Id| m.wall(*id);
    // Glued footings move with their walls; make that planned move a taken run before finding what stretches to
    // keep its joins. Otherwise an angled footing sees only the old position and stays behind after the glue runs.
    let mut glued: Vec<(Id, crate::model::Run, crate::model::Run)> = if end.is_none() {
        let walls: Vec<Id> = walls.keys().copied().collect();
        crate::glue::footings_of(m, &walls)
            .into_iter()
            .filter_map(|(fid, _)| {
                let r = m.run_of(fid)?.clone();
                let after = crate::glue::mapped(&r, f);
                Some((fid, r, after))
            })
            .collect()
    } else {
        Vec::new()
    };
    let glued_moving: BTreeSet<Id> = glued.iter().map(|(id, ..)| *id).collect();
    for (id, before, after) in &glued {
        if !moving.contains(id) {
            taken.entry(*id).or_insert_with(|| (before.clone(), after.clone()));
        }
    }
    // The runs a taken wall's or run's end was on, from the lookup (`walls::RunsNear`, the same runs as the tile index of
    // every element gives, which a move made for each command), and only when one asks.
    let made = std::cell::OnceCell::new();
    let index = || made.get_or_init(|| crate::walls::RunsNear::new(m));
    let thickest = m.types.wall.values().map(|t| t.thickness).filter(|t| t.is_finite()).fold(0.0, f64::max);
    // What a taken end may slide along: neither taken nor riding a taken wall.
    let staying = |other: Id| !moving.contains(&other) && !glued_moving.contains(&other);
    // A taken line's end that was on a staying line slides along that line to the new crossing, as two
    // walls' ends do: the staying element keeps its own axis and only runs on or is cut back. An end taken
    // on its own (with `end`) goes where it is told. Runs of one category meet each other; a strip footing
    // meets a wall by its top touching the wall's base, as the run's own outline has it.
    if end.is_none() {
        for (id, w) in walls.iter_mut() {
            let Some(before) = old(id).filter(|b| b.arc == 0.0) else { continue };
            let line = (w.start, w.end);
            for (end, was) in [(&mut w.start, before.start), (&mut w.end, before.end)] {
                let (lo, hi) = (m.base_z(before), m.top_z(before));
                let at = ([was.0, was.1, was.0, was.1], lo, hi);
                let host = host_line(was, lookup.walls_near_at(&[at], 2.0 * TOL), |other| {
                    let o = m.wall(other).filter(|o| staying(other) && o.join && before.join && o.arc == 0.0 && stacked(m, o, before))?;
                    Some((o.start, o.end))
                })
                .or_else(|| {
                    host_line(was, index().runs_near(was, lo - TOL, hi + TOL), |other| {
                        let e = m.elements.get(other).filter(|e| staying(other) && e.category() == "stripfooting")?;
                        let r = e.run().filter(|r| r.join && before.join && crate::runs::flat(r))?;
                        let (rlo, rhi) = m.run_geom(e)?.z_span();
                        (rlo - TOL <= hi && lo - TOL <= rhi).then_some((r.start, r.end))
                    })
                });
                if let Some((a, b)) = host {
                    *end = geom::line_intersection(line.0, line.1, a, b).map_or(*end, micron);
                }
            }
        }
        for (id, (before, after)) in taken.iter_mut() {
            if !before.join || !after.join || !crate::runs::flat(before) {
                continue;
            }
            let Some(e) = m.elements.get(*id) else { continue };
            let category = e.category();
            let Some((lo, hi)) = m.run_geom(e).map(|g| g.z_span()) else { continue };
            let line = (after.start, after.end);
            for (end, was) in [(&mut after.start, before.start), (&mut after.end, before.end)] {
                let host = host_line(was, index().runs_near(was, lo - TOL, hi + TOL), |other| {
                    let oe = m.elements.get(other).filter(|oe| other != *id && staying(other) && oe.category() == category)?;
                    let r = oe.run().filter(|r| r.join && crate::runs::flat(r))?;
                    let (olo, ohi) = m.run_geom(oe)?.z_span();
                    (lo < ohi && olo < hi).then_some((r.start, r.end))
                })
                .or_else(|| {
                    if category != "stripfooting" {
                        return None;
                    }
                    let at = ([was.0, was.1, was.0, was.1], lo - TOL, hi + TOL);
                    host_line(was, lookup.walls_near_at(&[at], thickest + 1.0), |other| {
                        let w = m.wall(other).filter(|w| !moving.contains(&other) && w.join && w.arc == 0.0)?;
                        (lo - TOL <= m.top_z(w) && m.base_z(w) - TOL <= hi).then_some((w.start, w.end))
                    })
                });
                if let Some((a, b)) = host {
                    *end = geom::line_intersection(line.0, line.1, a, b).map_or(*end, micron);
                }
            }
        }
        // A glued footing rides the corrected line of its wall: take the wall's crossing, not the bare move.
        for (id, _, after) in glued.iter_mut() {
            if let Some((_, corrected)) = taken.get(id) {
                *after = corrected.clone();
            }
        }
        // The taken runs themselves stand where they were cut or run on to the crossing, as the walls do.
        for (id, (_, after)) in &taken {
            if !moving.contains(id) {
                continue;
            }
            let Some(e) = m.elements.get(*id) else { continue };
            if let Some(corrected) = Element::of_run(e.category(), after.clone())
                && let Some(slot) = others.iter_mut().find(|(other, _)| other == id)
            {
                slot.1 = corrected;
            }
        }
    }
    // Walls staying put stretch to keep their joins with the taken ones: an end on a taken wall's
    // end goes with it; an end on a taken wall's span slides along its own wall onto it. At a corner
    // where a strip footing ends too, the wall's end and the footing's go together, as walls' do.
    let moved: Vec<(Wall, Wall)> = walls.iter().filter_map(|(id, w)| Some((old(id)?.clone(), w.clone()))).collect();
    // The walls whose ends may lie on a taken wall's line as it was, and those near a taken footing: its end
    // or span may meet a wall's end there, as the footing's own outline meets it.
    let boxes: Vec<_> = moved.iter().map(|(before, _)| (crate::derived::axis_box(before), m.base_z(before), m.top_z(before))).collect();
    // As far off as the thickest wall: a wall on another location line ends across a taken one's end, its line's end apart.
    let mut near = if boxes.is_empty() { BTreeSet::new() } else { lookup.walls_near_at(&boxes, thickest + 2.0 * TOL) };
    for (rid, (before, _)) in &taken {
        let Some(e) = m.elements.get(*rid) else { continue };
        let Some(g) = m.run_geom(e) else { continue };
        if e.category() != "stripfooting" || !before.join {
            continue;
        }
        let box_of = [
            before.start.0.min(before.end.0),
            before.start.1.min(before.end.1),
            before.start.0.max(before.end.0),
            before.start.1.max(before.end.1),
        ];
        let (lo, hi) = g.z_span();
        near.extend(lookup.walls_near_at(&[(box_of, lo - TOL, hi + TOL)], thickest + g.width / 2.0 + 1.0));
    }
    for id in near {
        let Some(w) = m.wall(id) else { continue };
        // An unjoined wall stretches for no one, as it joins nothing itself.
        if moving.contains(&id) || !w.join {
            continue;
        }
        let mut n = w.clone();
        for (end, at, at_end) in [(&mut n.start, w.start, false), (&mut n.end, w.end, true)] {
            for (before, after) in moved.iter().filter(|(before, _)| before.join && stacked(m, w, before)) {
                if at.dist(before.start) <= TOL || at.dist(before.end) <= TOL {
                    *end = if at.dist(before.start) <= TOL { after.start } else { after.end };
                    break;
                }
                // Ends meeting across each other, of walls on different location lines: it goes as far as that end went.
                if let Some((from, to)) = [(before.start, after.start, false), (before.end, after.end, true)]
                    .into_iter()
                    .find(|(_, _, its_end)| crate::walls::ends_meet(m, w, at_end, before, *its_end))
                    .map(|(from, to, _)| (from, to))
                {
                    *end = micron(at + (to - from));
                    break;
                }
                if before.axis().distance(at, 0.0) <= TOL {
                    let straight = w.arc == 0.0 && after.arc == 0.0;
                    *end =
                        geom::line_intersection(w.start, w.end, after.start, after.end).filter(|_| straight).map_or_else(|| f(at), micron);
                    break;
                }
            }
            // A strip footing meets a wall by its top touching the wall's base, as it does in the run's own
            // outline: the wall's end goes with a footing's the same way it goes with another wall's.
            for (rid, (before, after)) in taken.iter() {
                if !before.join || !after.join || !crate::runs::flat(before) {
                    continue;
                }
                let Some(e) = m.elements.get(*rid) else { continue };
                if e.category() != "stripfooting" {
                    continue;
                }
                let Some(g) = m.run_geom(e) else { continue };
                let (lo, hi) = g.z_span();
                if !(lo - TOL <= m.top_z(w) && m.base_z(w) - TOL <= hi) {
                    continue;
                }
                // A footing simply running on under the wall keeps its length: only a real corner, where
                // another element also ends, takes the footing's end with the wall's.
                let same = w.arc == 0.0 && same_way((w.start, w.end), (before.start, before.end));
                if same && arms_at(m, at, (m.base_z(w), m.top_z(w))) <= 2 {
                    continue;
                }
                if at.dist(before.start) <= TOL || at.dist(before.end) <= TOL {
                    *end = if at.dist(before.start) <= TOL { after.start } else { after.end };
                    break;
                }
                if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                    let straight = w.arc == 0.0;
                    *end =
                        geom::line_intersection(w.start, w.end, after.start, after.end).filter(|_| straight).map_or_else(|| f(at), micron);
                    break;
                }
            }
        }
        if n != *w {
            if m.is_pinned(id) {
                return refuse_pinned(c, m, &[id], "move");
            }
            walls.insert(id, n);
        }
    }
    // A footing glued to a wall the move dragged (not taken itself) rides it too. Under a taken wall it takes the
    // command's motion, as the footing under either of two collinear wall segments does; under a dragged wall it
    // follows that wall's own new line, so a corner does not push it past the wall it carries.
    let mut glued_ids: BTreeSet<Id> = glued.iter().map(|(id, ..)| *id).collect();
    let glued_walls: Vec<Id> = walls.keys().copied().collect();
    for (fid, _) in if end.is_none() { crate::glue::footings_of(m, &glued_walls) } else { Vec::new() } {
        if glued_ids.contains(&fid) {
            continue;
        }
        let Some(before) = m.run_of(fid).cloned() else { continue };
        let category = m.elements.get(fid).map(|e| e.category()).unwrap_or_default();
        let under_taken = moved.iter().any(|(wall, _)| crate::glue::holds(m, wall, &before, category));
        let along_wall =
            (!under_taken).then(|| crate::glue::wall_of(m, fid)).flatten().and_then(|w| Some((m.wall(w)?.clone(), walls.get(&w)?.clone())));
        let after = match along_wall {
            Some((was, now)) => {
                let u = was.end - was.start;
                let along = |p: P2| {
                    if u.length() <= TOL { f(p) } else { now.start + (now.end - now.start) * ((p - was.start).dot(u) / u.dot(u)) }
                };
                crate::glue::mapped(&before, along)
            }
            None => crate::glue::mapped(&before, f),
        };
        if m.is_pinned(fid) && before != after {
            return refuse_pinned(c, m, &[fid], "move");
        }
        taken.insert(fid, (before.clone(), after.clone()));
        glued.push((fid, before, after));
        glued_ids.insert(fid);
    }
    // Runs staying put stretch to keep their joins with the taken ones, as the walls above do: an end on
    // a taken run's end goes with it; an end on its span slides along the staying run's own line onto the
    // intersection. A strip footing takes a taken wall's end at a corner the same way, and what refuses to
    // join, doesn't lie flat, or shares no category or heights with the taken run is left where it is — the
    // flags act on the whole element, both ends alike.
    if !taken.is_empty() || !moved.is_empty() {
        // The heights a run reaches: its section's, worked out as every view draws it — of a taken run
        // from the model, whose plan a command changes nothing of (its heights are what stay put).
        let span_of = |id: &Id| m.elements.get(*id).and_then(|e| m.run_geom(e)).map(|g| g.z_span());
        let box_of =
            |r: &crate::model::Run| [r.start.0.min(r.end.0), r.start.1.min(r.end.1), r.start.0.max(r.end.0), r.start.1.max(r.end.1)];
        let mut met: BTreeSet<Id> = taken
            .iter()
            .filter(|(id, (before, after))| {
                before.join && after.join && crate::runs::flat(before) && crate::runs::flat(after) && span_of(id).is_some()
            })
            .flat_map(|(id, (before, _))| {
                let (lo, hi) = span_of(id).unwrap_or((0.0, 0.0));
                index().runs_near_box(box_of(before), 2.0 * TOL, lo, hi)
            })
            .collect();
        // A strip footing ending on a taken wall follows it too: the touch of its top with the wall's base
        // is its joint, as the run's own outline has it.
        for (before, after) in &moved {
            if !before.join || !after.join {
                continue;
            }
            let (lo, hi) = (m.base_z(before), m.top_z(before));
            met.extend(index().runs_near_box(crate::derived::axis_box(before), 2.0 * TOL, lo - TOL, hi + TOL));
        }
        for id in met {
            if moving.contains(&id) {
                continue;
            }
            let Some(e) = m.elements.get(id) else { continue };
            let (Some(r), category) = (e.run(), e.category()) else { continue };
            let Some((lo, hi)) = span_of(&id) else { continue };
            if !r.join || !crate::runs::flat(r) {
                continue;
            }
            let mut n = r.clone();
            for (end, at) in [(&mut n.start, r.start), (&mut n.end, r.end)] {
                for (tid, (before, after)) in taken.iter() {
                    if !before.join || !after.join || !crate::runs::flat(before) || !crate::runs::flat(after) {
                        continue;
                    }
                    if m.elements.get(*tid).is_none_or(|o| o.category() != category) {
                        continue;
                    }
                    let Some((blo, bhi)) = span_of(tid) else { continue };
                    if !(lo < bhi && blo < hi) {
                        continue;
                    }
                    if at.dist(before.start) <= TOL {
                        *end = after.start;
                        break;
                    }
                    if at.dist(before.end) <= TOL {
                        *end = after.end;
                        break;
                    }
                    if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                        *end = geom::line_intersection(r.start, r.end, after.start, after.end).map_or_else(|| f(at), micron);
                        break;
                    }
                }
                if category != "stripfooting" {
                    continue;
                }
                for (before, after) in moved.iter().filter(|(before, after)| before.join && after.join) {
                    let (wlo, whi) = (m.base_z(before), m.top_z(before));
                    if !(lo - TOL <= whi && wlo - TOL <= hi) {
                        continue;
                    }
                    // As above: a wall running on over the footing leaves its length be; a corner takes it.
                    let same = before.arc == 0.0 && same_way((r.start, r.end), (before.start, before.end));
                    if same && arms_at(m, at, (lo, hi)) <= 2 {
                        continue;
                    }
                    if at.dist(before.start) <= TOL {
                        *end = after.start;
                        break;
                    }
                    if at.dist(before.end) <= TOL {
                        *end = after.end;
                        break;
                    }
                    if geom::dist_to_segment(at, before.start, before.end) <= TOL {
                        let straight = before.arc == 0.0 && after.arc == 0.0;
                        *end = geom::line_intersection(r.start, r.end, after.start, after.end)
                            .filter(|_| straight)
                            .map_or_else(|| f(at), micron);
                        break;
                    }
                }
            }
            if n != *r {
                if m.is_pinned(id) {
                    return refuse_pinned(c, m, &[id], "move");
                }
                if let Some(moved_run) = Element::of_run(category, n) {
                    others.push((id, moved_run));
                }
            }
        }
    }
    // The strip footings glued to the walls taken whole ride them in plan, by the very transformation: their
    // lines are the walls', so the lines still are after. A wall's end dragged (with `end`) doesn't move its
    // footing as a whole: the condition is left to be read again after the command.
    for (id, _, after) in glued {
        if moving.contains(&id) {
            continue;
        }
        if let Some(e) = crate::model::Element::of_run("stripfooting", after) {
            others.retain(|(other, _)| *other != id);
            others.push((id, e));
        }
    }
    // Doors and windows in walls that changed keep their place, or go with their wall: those pointing at them, by id.
    let hosted: BTreeSet<Id> =
        walls.keys().filter_map(|w| m.elements.guid(*w)).flat_map(|g| lookup.referrers(&g).collect::<Vec<_>>()).collect();
    for (id, e) in hosted.into_iter().filter_map(|id| Some((id, m.elements.get(id)?))) {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        let Some(host) = m.elements.id(o.host) else { continue };
        let (Some(before), Some(after)) = (old(&host), walls.get(&host)) else { continue };
        let along = carried(o.host) || moving.contains(&id);
        let spot = before.axis().at(o.offset, 0.0);
        let at = if along { f(spot) } else { spot };
        let mut o = o.clone();
        let (axis, straight) = (after.axis(), after.arc == 0.0);
        o.offset = if straight { (at - after.start).dot(axis.tangent(0.0)) } else { axis.station(at).0 };
        // Its mirror image runs back the other way: the door hangs on the other jamb, toward the same side.
        if mo.mirror && carried(o.host) {
            o.flip_hand = !o.flip_hand;
        }
        others.retain(|(other, _)| *other != id);
        others.push((id, if matches!(e, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
    }
    let m = s.model_mut();
    let mut flipped = Vec::new();
    for (id, w) in walls {
        m.elements.insert(id, Element::Wall(w));
    }
    for (id, e) in sides {
        m.elements.insert(id, e);
    }
    for (id, e) in others {
        if mo.mirror && matches!(e, Element::Mass(_)) {
            flipped.push(id);
        }
        m.elements.insert(id, e);
    }
    for id in flipped {
        massing::mirrored_with_lookup(m, id, &lookup);
    }
    // The moved elements and the openings they carry keep their GUIDs. Only dimensions that point at
    // them can need a different witness after the reflection.
    if mo.mirror && end.is_none() {
        let turned: BTreeSet<Guid> = with_openings.iter().filter_map(|id| m.elements.guid(*id)).collect();
        let referrers: BTreeSet<Id> = turned.iter().flat_map(|target| lookup.referrers(target)).collect();
        for id in referrers {
            let reflect = |r: Reference| {
                if !turned.contains(&r.id) {
                    return r;
                }
                match m.elements.get(r.id) {
                    Some(Element::Column(_) | Element::StructuralColumn(_)) => r.mirrored_column(),
                    Some(Element::Door(_) | Element::Window(_)) => r.mirrored(true),
                    _ => r.mirrored(false),
                }
            };
            if let Some(Element::Dimension3D(d)) = m.elements.get(id) {
                if let Some(anchors) = turned_witnesses(d, reflect)
                    && let Some(Element::Dimension3D(d)) = m.elements.get_mut(id)
                    && let Some(chain) = &mut d.chain
                {
                    chain.anchors = anchors;
                }
                continue;
            }
            let Some(Element::Dimension(d)) = m.elements.get(id) else { continue };
            let changes: Vec<_> = d
                .refs
                .iter()
                .enumerate()
                .filter_map(|(index, r)| {
                    let mirrored = reflect(*r);
                    (mirrored != *r).then_some((index, mirrored))
                })
                .collect();
            if !changes.is_empty()
                && let Some(Element::Dimension(d)) = m.elements.get_mut(id)
            {
                for (index, mirrored) in changes {
                    d.refs[index] = mirrored;
                }
            }
        }
    }
    for (id, head) in heads {
        place_tag(m, id, head);
    }
    Ok(())
}

/// Copies of elements taken by `mo`, with the doors and windows of copied walls; the copies' ids.
/// Copied dimensions and tags go onto the copies of what they measure and name, where there are.
pub(super) fn duplicate(c: &str, s: &mut Session, ids: &[Id], mo: &Motion) -> R {
    let m = &s.model;
    if ids.iter().any(|id| matches!(m.elements.get(*id), Some(Element::Viewport(_)))) {
        return Err(bad(c, "a viewport isn't copied: place the view again or rotate it"));
    }
    // A circuit is of its devices and its board, which a copy of them is not on: copy those, and make a circuit of the copies.
    let kept: Vec<Id> =
        ids.iter().copied().filter(|id| !matches!(m.elements.get(id), Some(Element::Circuit(_) | Element::PanelSchedule(_)))).collect();
    if kept.is_empty() && !ids.is_empty() {
        return Err(bad(c, "a circuit is not copied: copy its devices, and make a circuit of the copies with `circuit`"));
    }
    let ids = kept.as_slice();
    let copying: BTreeSet<Id> = ids.iter().copied().collect();
    let mut copying_guids: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    // A copied curtain wall brings the walls in its cells, and those their doors.
    let hosts_copied = copying_guids.clone();
    let panel = |e: &Element| matches!(e, Element::Wall(Wall { panel_of: Some(q), .. }) if hosts_copied.contains(&q.host));
    copying_guids.extend(m.elements.iter().filter(|(_, e)| panel(e)).map(|(id, _)| m.guid(*id)));
    let heads: BTreeMap<Id, P2> = tag_heads(m, ids, mo).into_iter().collect();
    let mut copies = Vec::new();
    // Dimensions and tags, copied last: they may refer to copies.
    let mut notes = Vec::new();
    for &id in ids {
        match transformed(c, m, id, mo, &copying)? {
            // A copied wall brings its doors and windows, a stair or a ramp its railings; see below.
            Element::Door(o) | Element::Window(o) if copying_guids.contains(&o.host) => {}
            Element::Railing(Railing { host: Some(h), .. }) if copying_guids.contains(&h) => {}
            Element::Component(cp)
                if cp.host.is_some_and(|h| matches!(h.host, HostRef::Face { .. }) && copying_guids.contains(&h.host.guid())) => {}
            ref e if panel(e) => {}
            e @ (Element::Dimension(_) | Element::Tag(_) | Element::Spot(_)) => notes.push((id, e)),
            e => copies.push((id, e)),
        }
    }
    let hosted: Vec<(Id, Element)> = m
        .elements
        .iter()
        .filter(|(_, e)| match e {
            Element::Door(o) | Element::Window(o) => copying_guids.contains(&o.host),
            Element::Railing(r) => r.host.is_some_and(|h| copying_guids.contains(&h)),
            e => panel(e),
        })
        .map(|(&id, e)| {
            let mut e = e.clone();
            match &mut e {
                // On a mirrored copy, which runs back the other way: from its other end, on the other jamb.
                Element::Door(o) | Element::Window(o) if mo.mirror => {
                    o.offset = m.wall(o.host).map_or(o.offset, |w| w.axis().length() - o.offset);
                    o.flip_hand = !o.flip_hand;
                }
                Element::Railing(r) if mo.mirror => r.side = r.side.map(other_side),
                _ => {}
            }
            (id, e)
        })
        .collect();
    // What is on the faces of copied hosts: a copy on the copy, taken as its host is (on a floor's, a ceiling's or a roof's),
    // or at its place along the copied wall's side.
    let (slabs, sides) = face_hosted(m, ids);
    let mut on_faces: Vec<(Id, Element)> = Vec::new();
    for id in slabs {
        on_faces.push((id, transformed(c, m, id, mo, &copying)?));
    }
    for id in sides {
        let Some(e) = m.elements.get(id) else { continue };
        on_faces.push((id, if mo.mirror { side_mirrored(m, e).unwrap_or_else(|| e.clone()) } else { e.clone() }));
    }
    let m = s.model_mut();
    let mut made = Vec::new();
    // Each copied element's copy.
    let mut hosts = BTreeMap::new();
    for (from, mut e) in copies.into_iter().chain(hosted).chain(on_faces) {
        let door = matches!(e, Element::Door(_));
        match &mut e {
            Element::Grid(g) => g.name = next_grid_name(m),
            Element::ScopeBox(b) => b.name = crate::scope_box::free_name(m, &b.name),
            Element::Section(v) => v.name = m.free_view_name(m.language.word("Section"), true),
            Element::Elevation(v) => v.name = m.free_view_name(m.language.word("Elevation"), true),
            Element::Room(r) => {
                r.number = next_number(m.elements.values().filter_map(|e| match e {
                    Element::Room(r) => Some(r.number.as_str()),
                    _ => None,
                }))
            }
            Element::Railing(r) => {
                r.host = r.host.map(|h| hosts.get(&h).copied().unwrap_or(h));
                for h in &mut r.hosts {
                    *h = hosts.get(h).copied().unwrap_or(*h);
                }
            }
            // On the copy of its host's face, where its place there puts it.
            Element::Component(cp)
                if cp.host.is_some_and(|h| matches!(h.host, HostRef::Face { .. }) && hosts.contains_key(&h.host.guid())) =>
            {
                if let Some(h) = &mut cp.host {
                    let g = h.host.guid_mut();
                    *g = hosts.get(g).copied().unwrap_or(*g);
                }
                // On a wall's side its place along the copy puts it; on a floor's, a ceiling's or a roof's it went with it.
                if let Some(h) = cp.host
                    && m.wall(h.host.guid()).is_some()
                    && let Some((at, offset)) = m.hosted_at(&h, cp.level)
                {
                    (cp.at, cp.offset) = (at, offset);
                }
            }
            Element::Wall(Wall { panel_of: Some(q), .. }) => q.host = hosts.get(&q.host).copied().unwrap_or(q.host),
            Element::Door(o) | Element::Window(o) => {
                o.host = hosts.get(&o.host).copied().unwrap_or(o.host);
                o.mark = next_number(m.elements.values().filter_map(|e| match e {
                    Element::Door(o) if door => Some(o.mark.as_str()),
                    Element::Window(o) if !door => Some(o.mark.as_str()),
                    _ => None,
                }));
            }
            _ => {}
        }
        // A copy is no mass's floor or face.
        if let Some(params) = e.params_mut() {
            massing::detach(params);
        }
        // A group's copy places its members anew (`groups::keep`).
        crate::groups::commands::as_copy(&mut e);
        let id = m.insert(e);
        hosts.insert(m.guid(from), m.guid(id));
        made.push(id);
    }
    // Copied walls attached to roofs or floors copied with them attach to the copies.
    for id in &made {
        let ties = match m.elements.get_mut(id) {
            Some(Element::Wall(w)) => vec![&mut w.attach_top, &mut w.attach_base],
            Some(Element::Column(col) | Element::StructuralColumn(col)) => vec![&mut col.attach_top, &mut col.attach_base],
            _ => Vec::new(),
        };
        for at in ties {
            *at = at.map(|a| hosts.get(&a).copied().unwrap_or(a));
        }
    }
    for (from, mut e) in notes {
        match &mut e {
            Element::Dimension(d) => {
                for r in &mut d.refs {
                    if let Some(&to) = hosts.get(&r.id) {
                        let opening = matches!(m.elements.get(r.id), Some(Element::Door(_) | Element::Window(_)));
                        let column = matches!(m.elements.get(r.id), Some(Element::Column(_) | Element::StructuralColumn(_)));
                        r.id = to;
                        if mo.mirror {
                            *r = if column { r.mirrored_column() } else { r.mirrored(opening) };
                        }
                    }
                }
            }
            Element::Tag(t) => t.host = hosts.get(&t.host).copied().unwrap_or(t.host),
            Element::Spot(sp) => sp.host = sp.host.map(|h| hosts.get(&h).copied().unwrap_or(h)),
            _ => {}
        }
        let id = m.insert(e);
        if let Some(&head) = heads.get(&from) {
            place_tag(m, id, head);
        }
        made.push(id);
    }
    // A group's copy takes its original's values of the parameters that vary by group instance.
    let groups: Vec<(Guid, Guid)> = hosts
        .iter()
        .filter(|(_, to)| m.elements.id(**to).and_then(|i| m.elements.get(i)).and_then(crate::groups::instance).is_some())
        .map(|(a, b)| (*a, *b))
        .collect();
    for (from, to) in groups {
        crate::groups::commands::copy_own(m, from, to).map_err(|e| bad(c, e))?;
    }
    for (from, to) in &hosts {
        if let Some(&v) = m.project_layers.display_order.get(from) {
            m.project_layers.display_order.insert(*to, v);
        }
    }
    crate::solid_operations::duplicate(m, &hosts);
    m.copy_selection_groups(&hosts);
    Ok(json!({"ids": made}))
}

pub(super) fn align_element(s: &mut Session, p: &Value) -> R {
    let c = "align";
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id` is required"))?;
    let line = |name| -> Result<Line, String> {
        match points(c, p, name)?.as_slice() {
            [a, b] => Ok((*a, *b)),
            _ => Err(bad(c, format!("`{name}` must contain two points"))),
        }
    };
    let placement = crate::align::Placement::new(line("reference")?, line("line")?)?;
    let id = s.model.elements.id(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
    if crate::align::lines(&s.model, id).is_empty() {
        return Err(bad(c, format!("element {id} has no straight alignment line in plan")));
    }
    if s.model.elements.get(id).and_then(|e| s.model.run_geom(e)).is_some_and(|g| g.vertical()) && placement.angle.abs() > 1e-9 {
        return Err(bad(c, "an upright run has no plan rotation; choose a parallel reference"));
    }
    if let Some(Element::Door(o) | Element::Window(o)) = s.model.elements.get(id)
        && let Some(w) = s.model.wall(o.host)
        && (placement.angle.abs() > 1e-9 || placement.by.cross((w.end - w.start).unit()).abs() > TOL)
    {
        return Err(bad(c, "a door or window can only slide along its host wall; align its jambs, or align the wall"));
    }
    // A scope box's edge aligned along a line it is parallel to moves that edge alone, its neighbours keeping their lines: Align
    // sets its outline as `scope_box_edge` does. Turned to meet a line at an angle, the whole box goes.
    if let Some(Element::ScopeBox(b)) = s.model.elements.get(id)
        && placement.angle.abs() <= 1e-9
        && let Some((k, out)) = {
            let picked = line("line")?;
            let n = b.outline.len();
            (0..n).find_map(|k| {
                let (a, q) = (b.outline[k], b.outline[(k + 1) % n]);
                let u = (q - a).unit();
                let on = |x: P2| (x - a).cross(u).abs() <= TOL;
                (on(picked.0) && on(picked.1)).then(|| (k, u.perp() * -1.0))
            })
        }
    {
        let outline = b.edge_moved(k, placement.by.dot(out)).ok_or_else(|| bad(c, format!("edge {k} of scope box {id} can't be moved")))?;
        let mut new = b.clone();
        new.outline = outline;
        s.model_mut().elements.insert(id, Element::ScopeBox(new));
    } else {
        let mo = Motion { map: &|q| placement.map(q), slide: (placement.angle.abs() <= 1e-9).then_some(placement.by), mirror: false };
        relocate(c, s, &[id], &mo, None)?;
    }
    let (reference, line) = (line("reference")?, line("line")?);
    let moved = (placement.map(line.0), placement.map(line.1));
    let lock = if flag(c, p, "lock")? { Some(alignment_lock(c, s, id, id_opt(c, p, "to")?, reference, moved)?) } else { None };
    Ok(json!({"aligned": id, "angle": placement.angle, "by": placement.by, "line": [moved.0, moved.1], "lock": lock}))
}

/// Align's padlock: element `id`'s reference along `moved`, and the reference of element `to` (else of whatever has one) along
/// `reference`, kept on one line: a dimension between them, its one segment locked at 0 (`Dimension::alignment`), which
/// `constraints::keep` holds as it holds the others.
pub(super) fn alignment_lock(c: &str, s: &mut Session, id: Id, to: Option<Guid>, reference: Line, moved: Line) -> Result<Id, String> {
    let m = &s.model;
    // Whether line `l` lies along the line through `on`.
    let along = |l: Line, on: Line| {
        let (u, len) = ((on.1 - on.0).unit(), on.0.dist(on.1));
        len > TOL && l.0.dist(l.1) > TOL && [l.0, l.1].iter().all(|q| (*q - on.0).cross(u).abs() <= TOL)
    };
    let of = |e: Id, on: Line| m.reference_lines(e).into_iter().find(|(r, l)| r.point.is_none() && along(*l, on)).map(|(r, _)| r);
    let mine = of(id, moved).ok_or_else(|| bad(c, format!("element {id} has no line along the one aligned to lock")))?;
    let theirs = match to {
        Some(g) => {
            let t = m.elements.id(g).ok_or_else(|| bad(c, format!("`to`: no element {g:?}")))?;
            of(t, reference).ok_or_else(|| bad(c, format!("element {t} has no line along the reference to lock to")))?
        }
        None => m
            .elements
            .keys()
            .filter(|e| **e != id)
            .find_map(|e| of(*e, reference))
            .ok_or_else(|| bad(c, "nothing has a line along the reference to lock to: a wall's face or centre, a grid…"))?,
    };
    let level = m
        .elements
        .get(id)
        .and_then(|e| m.level_of(e))
        .or_else(|| m.levels().first().map(|(l, _)| m.guid(*l)))
        .ok_or_else(|| bad(c, "the project has no level for the lock"))?;
    let d = Dimension {
        level,
        refs: vec![theirs, mine],
        at: micron((moved.0 + moved.1) * 0.5),
        type_name: crate::dims::default_type(&m.dimension_types, DimKind::Aligned).cloned().unwrap_or_default(),
        locked: vec![crate::model::Lock { segment: 0, length: 0.0 }],
        alignment: true,
        ..Dimension::default()
    };
    Ok(s.model_mut().insert(Element::Dimension(d)))
}

/// Which end of a segment stays put when its value is typed: as `dimension_value`'s `hold` says.
pub(super) enum Hold {
    /// The segment's first station, or an equal dimension's first end.
    Start,
    /// The segment's second station, or an equal dimension's last end.
    End,
    /// Both ends of an equal dimension: only a value that keeps them both can be typed.
    Both,
    /// A station the segment ends at, named by its reference.
    At(Reference),
}

/// `hold`, as [`dimension_value`] takes it.
pub(super) fn hold_param(m: &Model, c: &str, p: &Value) -> Result<Hold, String> {
    match p.get("hold") {
        None | Some(Value::Null) => Ok(Hold::Start),
        Some(Value::String(s)) => match s.as_str() {
            "start" => Ok(Hold::Start),
            "end" => Ok(Hold::End),
            "both" => Ok(Hold::Both),
            other => Err(bad(c, format!("`hold` is `start`, `end`, `both` or a reference, not `{other}`"))),
        },
        Some(v @ Value::Object(_)) => serde_json::from_value::<Reference>(v.clone())
            .map(|r| Hold::At(resolved_reference(m, r)))
            .map_err(|e| bad(c, format!("{v} is not a reference {{id, face?, point?}}: {e}"))),
        Some(v) => Err(bad(c, format!("`hold` is `start`, `end`, `both` or a reference, not {v}"))),
    }
}

/// `r` with an id an element's GUID already, as the model's references are.
pub(super) fn resolved_reference(m: &Model, mut r: Reference) -> Reference {
    if let Some(id) = r.id.pending()
        && let Some(g) = m.elements.guid(id)
    {
        r.id = g;
    }
    r
}

/// Whether two references name the same line or point.
pub(super) fn same_reference(a: &Reference, b: &Reference) -> bool {
    a.id == b.id && a.face == b.face && a.point == b.point && a.link == b.link
}

/// How `hold` names a reference the segment doesn't end at, for an error.
pub(super) fn reference_way(r: &Reference) -> String {
    let face = match r.face {
        Face::Centre => "centre line",
        Face::Across => "across line",
        Face::Left => "left face",
        Face::Right => "right face",
        Face::Start => "start",
        Face::End => "end",
        Face::Edge(_) => "stair edge",
        Face::Plane(_) => "reference plane",
        Face::Top => "top",
        Face::Bottom => "bottom",
    };
    match r.point {
        Some(End::Start) => format!("{face}'s start"),
        Some(End::End) => format!("{face}'s end"),
        None => face.to_string(),
    }
}

/// A reference of a too-long chain's end, held by what a value would move, for an error.
pub(super) fn held_reference(s: &Model, r: &Reference) -> String {
    format!("{} {}", s.elements.get(r.id).map_or("element", |e| e.category()), s.shown(r.id))
}

/// The dimension `id` as the model holds it now.
pub(super) fn current_dimension(s: &Session, c: &str, id: Id) -> Result<Dimension, String> {
    match s.model.elements.get(id) {
        Some(Element::Dimension(d)) => Ok(d.clone()),
        _ => Err(bad(c, format!("dimension {id} is gone"))),
    }
}

/// A typed value for a dimension's segment, as Revit's: the reference `hold` leaves in place keeps still, and the other
/// end of the segment moves along the dimension so the segment is that long; a locked segment is locked at it. An equal
/// dimension takes its value at one of its ends, every segment becoming `value`. A dimension across or along one wall
/// resizes the wall, or is refused where its thickness is its type's. The result is checked, and an error leaves the model
/// as it was (the engine rolls a refused command back).
pub(super) fn dimension_value(s: &mut Session, p: &Value) -> R {
    let c = "dimension_value";
    only(c, p, &["id", "value", "segment", "hold"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) || d.alignment {
        return Err(bad(c, format!("dimension {id} isn't an aligned or a linear one: only their lengths are typed")));
    }
    let mut d = d.clone();
    if d.view.is_some_and(|v| s.model.section_geometry(v).is_some()) {
        return Err(bad(c, "section/elevation dimensions measure only; use Move or Properties to edit their references"));
    }
    let value = num(c, p, "value")?.ok_or_else(|| bad(c, "`value`, the length in mm, is required"))?;
    if !(value > TOL && value <= MAX_COORD) {
        return Err(bad(c, format!("`value` is a length above 0 and at most {MAX_COORD} mm, not {value}")));
    }
    let (n, st) = s.model.stations(&d);
    let segment = count_opt(c, p, "segment", 0)?;
    if st.len() < 2 || segment + 1 >= st.len() {
        return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {segment}", st.len().saturating_sub(2))));
    }
    let hold = hold_param(&s.model, c, p)?;
    let before = Arc::clone(&s.model);
    if d.equal {
        let change = EqualChange { n, st: &st, before: &before };
        return dimension_value_equal(s, c, id, &mut d, value, &hold, &change);
    }
    let (anchor, mover) = match &hold {
        Hold::Start => (segment, segment + 1),
        Hold::End => (segment + 1, segment),
        Hold::Both => return Err(bad(c, "hold both is for an equal dimension")),
        Hold::At(r) => {
            if same_reference(r, &st[segment].2) {
                (segment, segment + 1)
            } else if same_reference(r, &st[segment + 1].2) {
                (segment + 1, segment)
            } else {
                return Err(bad(c, format!("`hold` is a reference this segment ends at, not {}", reference_way(r))));
            }
        }
    };
    let (from, to) = (st[anchor].0, st[mover].0);
    let distance = (to - from).abs();
    let signed = if to >= from { value - distance } else { distance - value };
    let (r_anchor, r_mover) = (&st[anchor].2, &st[mover].2);
    // A locked segment is locked at the value before what keeps it is kept, so the lock holds the new length.
    if let Some(l) = d.locked.iter_mut().find(|l| l.segment == segment) {
        l.length = value;
        s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    }
    // One element gives both ends of the segment: its length (or its thickness, which isn't the dimension's to set).
    let moved_id = s.model.elements.id(r_mover.id).ok_or_else(|| bad(c, "what it measures to is gone"))?;
    let moved = if r_anchor.id == r_mover.id {
        let Some(w) = s.model.wall(moved_id).cloned() else {
            return Err(bad(
                c,
                format!(
                    "segment {segment} lies within one {}: its size is its type's, not the dimension's to set",
                    s.model.elements.get(moved_id).map_or("element", |e| e.category())
                ),
            ));
        };
        let u = (w.end - w.start).unit();
        if u.cross(n).abs() <= 1e-6 {
            // Along the wall: its two ends are the segment's. Face corners and ends move a little differently where
            // walls join, so nudge the wall until what the dimension measures is the value (the first try is exact for
            // the location line's own points).
            for _ in 0..6 {
                let now = current_dimension(s, c, id)?;
                let (_, st_now) = s.model.stations(&now);
                let (Some(a), Some(b)) = (st_now.get(anchor), st_now.get(mover)) else { break };
                let distance = (b.0 - a.0).abs();
                let need = if b.0 >= a.0 { value - distance } else { distance - value };
                if need.abs() <= 0.01 {
                    break;
                }
                let Some(w) = s.model.wall(moved_id).cloned() else { break };
                resize_wall(s, c, id, &WallGrowth { wall_id: moved_id, wall: &w, signed: need, n, segment })?;
            }
            moved_id
        } else if u.dot(n).abs() <= 1e-6 {
            return Err(bad(
                c,
                format!("segment {segment} lies across one wall: its thickness is its Wall Type's, not the dimension's to set"),
            ));
        } else {
            return Err(bad(c, format!("segment {segment} spans one wall at an angle; type its length along the wall")));
        }
    } else {
        if signed.abs() > 1e-9 {
            move_by(s, moved_id, n * signed)?;
        }
        moved_id
    };
    // The segment is that long once what keeps it is kept, and every lock holds: else the engine takes it all back.
    crate::constraints::keep(s, &before).map_err(|e| bad(c, format!("segment {segment} can't be {value}: {e}")))?;
    let now = current_dimension(s, c, id)?;
    let values = s.model.dimension_values(&now);
    if values.get(segment).is_none_or(|v| (v - value).abs() > 0.01) {
        return Err(bad(
            c,
            format!(
                "segment {segment} can't be {value}: what it measures to is joined to something that stays ({})",
                held_reference(&s.model, r_mover)
            ),
        ));
    }
    let values = values.into_iter().map(hundredth).collect::<Vec<_>>();
    Ok(json!({"id": id, "moved": moved, "by": hundredth(signed), "values": values}))
}

/// A typed value into an equal dimension: every segment becomes `value`, an end `hold` names staying put.
pub(super) struct EqualChange<'a> {
    /// The way the dimension measures.
    pub(super) n: P2,
    /// Its stations before the value.
    pub(super) st: &'a [(f64, Line, Reference)],
    /// The model before the command.
    pub(super) before: &'a Model,
}

pub(super) fn dimension_value_equal(
    s: &mut Session,
    c: &str,
    id: Id,
    d: &mut Dimension,
    value: f64,
    hold: &Hold,
    change: &EqualChange,
) -> Result<Value, String> {
    let (n, st, before) = (change.n, change.st, change.before);
    let k = st.len() - 1;
    let (anchor, mover) = match hold {
        Hold::Both => {
            let total = st[k].0 - st[0].0;
            let even = total / k as f64;
            if (value - even).abs() > 0.01 {
                return Err(bad(c, format!("an equal dimension's value would move both ends: {value} isn't {total} / {k}")));
            }
            (0, k)
        }
        Hold::Start => (0, k),
        Hold::End => (k, 0),
        Hold::At(r) => match st.iter().position(|(_, _, x)| same_reference(x, r)) {
            Some(0) => (0, k),
            Some(i) if i == k => (k, 0),
            Some(_) => return Err(bad(c, "an equal dimension is anchored at one of its ends")),
            None => return Err(bad(c, format!("`hold` is a reference this segment ends at, not {}", reference_way(r)))),
        },
    };
    // Its locks must agree with one another, then all take the value.
    let lengths: Vec<f64> = d.locked.iter().map(|l| l.length).collect();
    if let Some(&first) = lengths.first()
        && lengths.iter().any(|l| (l - first).abs() > 0.01)
    {
        return Err(bad(c, "its locked segments differ in length, so they can't be equal"));
    }
    for l in d.locked.iter_mut() {
        l.length = value;
    }
    s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    let (from, to) = (st[anchor].0, st[mover].0);
    let distance = (to - from).abs();
    // Both ends stay: nothing moves, the even spread does it. Else the far end goes so that all `k` segments are `value`.
    let target = k as f64 * value;
    let signed = match hold {
        Hold::Both => 0.0,
        _ if to >= from => target - distance,
        _ => distance - target,
    };
    let r_mover = &st[mover].2;
    let moved_id = s.model.elements.id(r_mover.id).ok_or_else(|| bad(c, "what it measures to is gone"))?;
    if signed.abs() > 1e-9 {
        move_by(s, moved_id, n * signed)?;
    }
    crate::constraints::keep_more(s, before, &[st[0].2.id, st[k].2.id])
        .map_err(|e| bad(c, format!("its segments can't all be {value}: {e}")))?;
    let now = current_dimension(s, c, id)?;
    let (_, after) = s.model.stations(&now);
    let values = s.model.dimension_values(&now);
    if before_station_moved(after.as_slice(), st, anchor) {
        return Err(bad(c, format!("an equal dimension is anchored at one of its ends: its {} end moved", anchor + 1)));
    }
    if values.iter().any(|v| (v - value).abs() > 0.01) {
        return Err(bad(c, format!("its segments can't all be {value}: what it measures to is joined to something that stays")));
    }
    let values = values.into_iter().map(hundredth).collect::<Vec<_>>();
    Ok(json!({"id": id, "moved": moved_id, "by": hundredth(signed), "values": values}))
}

/// Whether the station `anchor` of the chain has moved from where it was.
pub(super) fn before_station_moved(after: &[(f64, Line, Reference)], before: &[(f64, Line, Reference)], index: usize) -> bool {
    match (after.get(index), before.get(index)) {
        (Some((a, _, ra)), Some((b, _, rb))) => same_reference(ra, rb) && (a - b).abs() > 0.01,
        _ => true,
    }
}

/// Resizes wall `wall_id` so that the dimension's segment `id` reads `value`: both ends free or both joined move apart
/// evenly, one joined moves its free end alone. `signed` is how much longer it must get along its own way, `n`.
pub(super) struct WallGrowth<'a> {
    pub(super) wall_id: Id,
    pub(super) wall: &'a Wall,
    pub(super) signed: f64,
    pub(super) n: P2,
    pub(super) segment: usize,
}

pub(super) fn resize_wall(s: &mut Session, c: &str, id: Id, growth: &WallGrowth) -> Result<(), String> {
    let (wall_id, w, signed, n, segment) = (growth.wall_id, growth.wall, growth.signed, growth.n, growth.segment);
    if w.arc != 0.0 {
        return Err(bad(c, format!("dimension {id}'s segment {segment} spans a curved wall; only straight walls are resized")));
    }
    let u = (w.end - w.start).unit();
    if u.cross(n).abs() > 1e-6 {
        return Err(bad(c, format!("segment {segment} spans one wall at an angle; type its length along the wall")));
    }
    // How much longer the wall gets: the dimension may run the other way along it.
    let signed = signed * if u.dot(n) >= 0.0 { 1.0 } else { -1.0 };
    let index = crate::walls::Index::new(&s.model);
    let start_joined = crate::walls::joined_at(&s.model, wall_id, false, Some(&index));
    let end_joined = crate::walls::joined_at(&s.model, wall_id, true, Some(&index));
    // Both ends alike, one joined or neither: each moves half; one joined alone leaves that one and moves the other.
    let (start, end) = match (start_joined, end_joined) {
        (true, false) => (0.0, signed),
        (false, true) => (-signed, 0.0),
        _ => (-signed / 2.0, signed / 2.0),
    };
    for (end_name, by) in [("start", start), ("end", end)] {
        if by.abs() > 1e-9 {
            move_elements(s, &json!({"ids": [wall_id], "by": [u.0 * by, u.1 * by], "end": end_name}))?;
        }
    }
    Ok(())
}

/// A wall given its length, as a temporary dimension beside it types one: both ends free or both joined move apart
/// evenly, one joined moves its free end alone; a curved wall keeps its turn, its end moving along its chord.
pub(super) fn wall_length(s: &mut Session, p: &Value) -> R {
    let c = "wall_length";
    only(c, p, &["id", "value"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(w) = s.model.wall(id).cloned() else {
        return Err(bad(c, format!("{} {id} isn't a wall", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let value = num(c, p, "value")?.ok_or_else(|| bad(c, "`value`, the length in mm, is required"))?;
    if !(value > TOL && value <= MAX_COORD) {
        return Err(bad(c, format!("`value` is a length above 0 and at most {MAX_COORD} mm, not {value}")));
    }
    let before = Arc::clone(&s.model);
    let by;
    if w.arc != 0.0 {
        let length = w.axis().length();
        if length <= TOL {
            return Err(bad(c, "the wall has no length"));
        }
        let chord = (w.end - w.start) * (value / length - 1.0);
        by = chord.length();
        if chord.length() > 1e-9 {
            move_elements(s, &json!({"ids": [id], "by": [chord.0, chord.1], "end": "end"}))?;
        }
    } else {
        let u = (w.end - w.start).unit();
        let signed = value - (w.end - w.start).length();
        by = signed;
        if signed.abs() > 1e-9 {
            resize_wall(s, c, id, &WallGrowth { wall_id: id, wall: &w, signed, n: u, segment: 0 })?;
        }
    }
    crate::constraints::keep(s, &before)?;
    let Some(now) = s.model.wall(id) else { return Err(bad(c, "the wall is gone")) };
    let length = now.axis().length();
    if (length - value).abs() > 0.01 {
        return Err(bad(c, format!("the wall can't be {value}: what keeps it is joined to something that stays")));
    }
    Ok(json!({"moved": id, "by": hundredth(by), "length": hundredth(length)}))
}

/// Takes one segment out of an aligned or a linear dimension's chain, leaving what lay on either side of it as chains of their
/// own, each measured to the references it had: the left chain keeps the original dimension, the right one is a new dimension
/// at the same line. Its locks and segment texts follow the pairs of references that remain; a chain left with one segment
/// loses its equality, and a segment alone takes the whole dimension away.
pub(super) fn dimension_segment(s: &mut Session, p: &Value) -> R {
    let c = "dimension_segment";
    only(c, p, &["id", "segment"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) || d.alignment {
        return Err(bad(c, format!("dimension {id} isn't an aligned or a linear one: only their segments are taken out")));
    }
    let d = d.clone();
    let (_, st) = s.model.stations(&d);
    let count = st.len().saturating_sub(1);
    let segment = count_opt(c, p, "segment", 0)?;
    if count == 0 || segment >= count {
        return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {segment}", count.saturating_sub(1))));
    }
    // One segment alone: the dimension goes with it.
    if count == 1 {
        s.model_mut().elements.remove(id);
        return Ok(json!({"deleted": id}));
    }
    // The stations either side of the segment are the two chains' ends; the deleted segment's own two stay apart.
    let refs_of = |part: &[(f64, Line, Reference)]| part.iter().map(|(_, _, r)| *r).collect::<Vec<_>>();
    let part = |refs: Vec<Reference>| {
        let mut part = d.clone();
        part.refs = refs;
        let (_, new_st) = s.model.stations(&part);
        part.locked = d
            .locked
            .iter()
            .filter_map(|l| {
                let (a, b) = (st.get(l.segment)?.2, st.get(l.segment + 1)?.2);
                Some(crate::model::Lock { segment: segment_of(&new_st, &a, &b)?, length: l.length })
            })
            .collect();
        part.texts = d
            .texts
            .iter()
            .filter_map(|t| {
                let (a, b) = (st.get(t.segment)?.2, st.get(t.segment + 1)?.2);
                Some(crate::model::SegmentText { segment: segment_of(&new_st, &a, &b)?, ..t.clone() })
            })
            .collect();
        part.texts.sort_by_key(|t| t.segment);
        if new_st.len() < 3 {
            part.equal = false;
            part.equality = false;
        }
        part
    };
    let left = (segment > 0).then(|| part(refs_of(&st[..=segment])));
    let right = (segment + 1 < count).then(|| part(refs_of(&st[segment + 1..])));
    let mut right_id: Option<Id> = None;
    match (left, right) {
        (Some(left), Some(right)) => {
            s.model_mut().elements.insert(id, Element::Dimension(left));
            right_id = Some(s.model_mut().insert(Element::Dimension(right)));
        }
        (Some(left), None) => {
            s.model_mut().elements.insert(id, Element::Dimension(left));
        }
        (None, Some(right)) => {
            s.model_mut().elements.insert(id, Element::Dimension(right));
        }
        (None, None) => return Err(bad(c, "the segment is the whole dimension: nothing is left to keep")),
    }
    let now = current_dimension(s, c, id)?;
    let values = s.model.dimension_values(&now).into_iter().map(hundredth).collect::<Vec<_>>();
    let mut reply = json!({"id": id, "deleted": segment, "values": values});
    if let Some(right) = right_id {
        let values = current_dimension(s, c, right).map(|d| s.model.dimension_values(&d))?;
        reply["right"] = json!(right);
        reply["right_values"] = json!(values.into_iter().map(hundredth).collect::<Vec<_>>());
    }
    Ok(reply)
}

/// Element `id` moved `by` in plan, as `move` moves it: what keeps a dimension's constraints.
pub(crate) fn move_by(s: &mut Session, id: Id, by: P2) -> Result<(), String> {
    move_elements(s, &json!({"ids": [id], "by": [by.0, by.1]})).map(|_| ())
}

/// All members are checked before mutation; Session owns rollback and one history entry.
/// An annotation moves in drawing coordinates; an opening in its host; a free component in world space.
pub(super) fn move_in_view(s: &mut Session, view: Id, ids: &[Id], by: P2) -> R {
    let c = "move";
    let m = &s.model;
    refuse_pinned(c, m, ids, "move")?;
    let plane = crate::drawing_plane::DrawingPlane::of(m, view).ok_or_else(|| bad(c, "no drawing plane"))?;
    let delta = plane.vector(by);
    let xy = P2(delta[0], delta[1]);
    let datums: BTreeSet<Guid> = ids.iter().filter(|&&id| m.level(id).is_some()).map(|&id| m.guid(id)).collect();
    let mut edits = Vec::new();
    let mut annotations = Vec::new();
    let mut groups = Vec::new();
    for &id in ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if let Some(own) = m.annotation_plan(e) {
            if !m.same(own, view) {
                return Err(bad(c, format!("annotation {id} belongs to another view")));
            }
            annotations.push(id);
            continue;
        }
        match e {
            Element::Door(o) | Element::Window(o) => {
                let w = m
                    .wall(o.host)
                    .filter(|w| w.arc == 0.0)
                    .ok_or_else(|| bad(c, "Move in a vertical view needs a straight opening host"))?;
                let u = (w.end - w.start).unit();
                if xy.cross(u).abs() > TOL {
                    return Err(bad(c, "the opening cannot move off its host plane; use a view parallel to the wall"));
                }
                let mut edit = json!({"id":id,"offset":o.offset+xy.dot(u)});
                if o.sill_anchor.is_none_or(|a| !datums.contains(&a.level)) {
                    edit["sill"] = json!(o.sill + delta[2]);
                }
                edits.push(edit);
            }
            Element::Component(cmp) if cmp.host.is_none() && !m.placed_by_points(cmp) => {
                edits.push(json!({"id":id,"at":[cmp.at.0+xy.0,cmp.at.1+xy.1],"offset":cmp.offset+delta[2]}));
            }
            // A level goes up or down, and what stands on it with it.
            Element::Level(l) => edits.push(json!({"id": id, "elevation": l.elevation + delta[2]})),
            // A model group moves along the view, its members with it, as in plan: it stands on its level, with no height of
            // its own to take a rise.
            Element::ModelGroup(_) if delta[2].abs() > TOL => {
                return Err(bad(
                    c,
                    format!(
                        "model group {id} moves only along the view: it stands on its level; set its Reference Level to put it on another"
                    ),
                ));
            }
            Element::ModelGroup(_) => groups.push(id),
            _ => {
                return Err(bad(
                    c,
                    format!(
                        "{} {id}: Move in sections/elevations currently supports own-view annotations, levels, straight-wall openings, unhosted components and model groups",
                        e.category()
                    ),
                ));
            }
        }
    }
    if !annotations.is_empty() {
        relocate(c, s, &annotations, &Motion { map: &|q| micron(q + by), slide: Some(by), mirror: false }, None)?;
    }
    for p in edits {
        modify(s, &p)?;
    }
    if !groups.is_empty() {
        move_elements(s, &json!({"ids": groups, "by": [xy.0, xy.1]}))?;
    }
    Ok(json!({"moved":ids}))
}

/// `by`, [dx, dy] or [dx, dy, dz] mm: how far in plan, and how far up.
pub(super) fn shift_param(c: &str, p: &Value) -> Result<(P2, f64), String> {
    match p.get("by") {
        Some(v @ Value::Array(a)) if a.len() == 3 => {
            let q = point3(v).ok_or_else(|| bad(c, format!("`by` must be [dx, dy] or [dx, dy, dz] in mm, got {v}")))?;
            Ok((P2(q[0], q[1]), q[2]))
        }
        _ => Ok((point_req(c, p, "by")?, 0.0)),
    }
}

/// The name a copy of level `name` takes: the next number after its own that no level has (`Level 2` gives `Level 3`), or
/// `name 2` onward where it ends in none.
pub(super) fn next_level_name(m: &Model, name: &str) -> String {
    let taken: BTreeSet<String> = m.levels().into_iter().map(|(_, l)| l.name.clone()).collect();
    let digits = name.len() - name.trim_end_matches(|c: char| c.is_ascii_digit()).len();
    let (stem, n) = match name.get(name.len() - digits..).and_then(|d| d.parse::<u64>().ok()) {
        Some(n) => (name[..name.len() - digits].to_string(), n),
        None => (format!("{name} "), 1),
    };
    (n.saturating_add(1)..n.saturating_add(10_000))
        .map(|k| format!("{stem}{k}"))
        .find(|k| !taken.contains(k))
        .unwrap_or_else(|| format!("{name} copy"))
}

/// The levels among `ids`, and the rest.
pub(super) fn levels_apart(m: &Model, ids: &[Id]) -> (Vec<Id>, Vec<Id>) {
    ids.iter().partition(|id| matches!(m.elements.get(**id), Some(Element::Level(_))))
}

/// Each of `ids` raised by `dz` (`relevel::lifted`); a door or a window whose datum goes up with it stays on it as it is, and what
/// has no height of its own stays. A group is refused: its members are its type's.
fn lift(c: &str, s: &mut Session, ids: &[Id], levels: &[Id], dz: f64) -> Result<(), String> {
    if dz == 0.0 {
        return Ok(());
    }
    let m = &s.model;
    let raised: BTreeSet<Guid> = ids.iter().chain(levels).map(|id| m.guid(*id)).collect();
    let mut changed = Vec::new();
    for &id in ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        if crate::groups::instance(e).is_some() {
            return Err(bad(c, format!("{} {id} is a group: it moves in plan; raise its members in Edit Group", e.category())));
        }
        if let Element::Door(o) | Element::Window(o) = e
            && raised.contains(&o.sill_anchor.map_or(o.host, |a| a.level))
        {
            continue;
        }
        if let Some(mut up) = crate::relevel::lifted(m, e, dz) {
            // A vertical copy keeps its full height, including when its top
            // follows a story. Do not edit the source or its constraints.
            if c == "copy"
                && let Element::Wall(w) = &mut up
            {
                if w.base_unlinked {
                    w.base_offset += dz;
                }
                if w.top_level.is_some() {
                    w.top_offset += dz;
                }
            }
            changed.push((id, up));
        }
    }
    let model = s.model_mut();
    for (id, e) in changed {
        if let Some(slot) = model.elements.get_mut(id) {
            *slot = e;
        }
    }
    Ok(())
}

pub(super) fn move_elements(s: &mut Session, p: &Value) -> R {
    let c = "move";
    let ids = ids_param(c, &s.model, p)?;
    let (by, dz) = shift_param(c, p)?;
    if dz != 0.0 && (!absent(p.get("view")) || !absent(p.get("end"))) {
        return Err(bad(c, "`by` [dx, dy, dz] moves whole elements in the model: give no `view` or `end` with a dz"));
    }
    if dz != 0.0 {
        refuse_pinned(c, &s.model, &ids, "move")?;
    }
    if !absent(p.get("view")) {
        let view = view_param(c, &s.model, p, false)?;
        if !absent(p.get("end")) || s.model.section(view).is_none() {
            return Err(bad(c, "`view` moves whole elements in a section or elevation; do not give `end`"));
        }
        return move_in_view(s, view, &ids, by);
    }
    // Moving one end: `Some(true)` the start, `Some(false)` the end.
    let end = match string(c, p, "end")? {
        None => None,
        Some(name) => {
            // A part of a section or an elevation, as its grips in plan move it.
            if let [one] = ids.as_slice()
                && let Some(e @ (Element::Section(v) | Element::Elevation(v))) = s.model.elements.get(*one)
            {
                let part = crate::elevation::Part::named(&name)
                    .ok_or_else(|| bad(c, format!("`end` of a section or an elevation is mark, line, start, end or far, not `{name}`")))?;
                let moved = crate::elevation::dragged(v, matches!(e, Element::Elevation(_)), part, by).map_err(|e| bad(c, e))?;
                let shift = (moved.start - v.start).dot((v.end - v.start).unit());
                view_line(s.model_mut(), *one, moved, shift);
                return Ok(json!({"moved": ids, "end": name}));
            }
            match name.as_str() {
                "start" => Some(true),
                "end" => Some(false),
                other => return Err(bad(c, format!("`end` is `start` or `end`, not `{other}`"))),
            }
        }
    };
    let is_grid = |one: &Id| matches!(s.model.elements.get(*one), Some(Element::Grid(_)));
    if end.is_some() && !matches!(ids.as_slice(), [one] if s.model.wall(*one).is_some() || s.model.run_of(*one).is_some() || is_grid(one)) {
        return Err(bad(
            c,
            "`end` moves an end of one wall or one run, or of one grid, or a part of one section or elevation; give `ids` one of those",
        ));
    }
    // Levels go up or down only, and what stands on them with them.
    let (levels, ids_rest) = levels_apart(&s.model, &ids);
    if !levels.is_empty() && by.length() > TOL {
        return Err(bad(c, "a level moves only up or down, its elevation: give `by` [0, 0, dz]"));
    }
    if !ids_rest.is_empty() && (by.length() > 0.0 || dz == 0.0) {
        // A group goes with its members.
        let taken = if end.is_none() { crate::groups::with_members(&s.model, &ids_rest) } else { ids_rest.clone() };
        relocate(c, s, &taken, &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, end)?;
    }
    lift(c, s, &ids_rest, &levels, dz)?;
    for l in levels {
        if let Some(Element::Level(level)) = s.model_mut().elements.get_mut(l) {
            level.elevation += dz;
        }
    }
    Ok(json!({"moved": ids}))
}

pub(super) fn copy(s: &mut Session, p: &Value) -> R {
    let c = "copy";
    let ids = ids_param(c, &s.model, p)?;
    let (by, dz) = shift_param(c, p)?;
    // A level copied is a new level as far above or below it.
    let (levels, ids) = levels_apart(&s.model, &ids);
    if !levels.is_empty() && (by.length() > TOL || dz == 0.0) {
        return Err(bad(c, "a level is copied only up or down: give `by` [0, 0, dz]"));
    }
    let mut made = Vec::new();
    for l in levels {
        let Some(Element::Level(from)) = s.model.elements.get(l) else { continue };
        let (name, elevation) = (from.name.clone(), from.elevation + dz);
        let base = next_level_name(&s.model, &name);
        let new = Level { extent: from.extent, elevation_base: from.elevation_base, ..Level::new(base, elevation) };
        made.push(s.model_mut().insert(Element::Level(new)));
    }
    if ids.is_empty() {
        return Ok(json!({"ids": made}));
    }
    let mut out = duplicate(c, s, &ids, &Motion { map: &|q| q + by, slide: Some(by), mirror: false })?;
    let copies: Vec<Id> = out["ids"].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default();
    lift(c, s, &copies, &[], dz)?;
    if !made.is_empty()
        && let Some(a) = out["ids"].as_array_mut()
    {
        a.extend(made.into_iter().map(|id| json!(id)));
    }
    Ok(out)
}

pub(super) fn copy_to_clipboard(s: &mut Session, p: &Value) -> R {
    let c = "copy_to_clipboard";
    only(c, p, &["ids", "id", "view"])?;
    let (made, _) = clipboard_of(c, s, p)?;
    Ok(json!({"clipboard": &*made.text, "count": made.count, "left_out": made.left_out}))
}

/// What `copy_to_clipboard` and `cut_to_clipboard` keep: the clipboard of `ids` in `view`, kept by the session; and the ids
/// it holds.
pub(super) fn clipboard_of(c: &str, s: &mut Session, p: &Value) -> Result<(crate::clipboard::Copied, Vec<Id>), String> {
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let view = match p.get("view") {
        v if absent(v) => None,
        Some(_) => Some(view_param(c, m, p, true)?),
        None => None,
    };
    let made = crate::clipboard::copy(m, &ids, view).map_err(|e| bad(c, e))?;
    let held = crate::clipboard::read(&made.text).map(|clip| clip.source.ids).map_err(|e| bad(c, e))?;
    s.clipboard = Some(Arc::from(made.text.as_str()));
    Ok((made, held))
}

pub(super) fn cut_to_clipboard(s: &mut Session, p: &Value) -> R {
    let c = "cut_to_clipboard";
    only(c, p, &["ids", "id", "view"])?;
    let (made, held) = clipboard_of(c, s, p)?;
    refuse_pinned(c, &s.model, &held, "cut")?;
    delete(s, &json!({"ids": held})).map_err(|e| bad(c, e.trim_start_matches("delete: ")))?;
    Ok(json!({"clipboard": &*made.text, "count": made.count, "left_out": made.left_out, "deleted": held}))
}

pub(super) fn paste(s: &mut Session, p: &Value) -> R {
    use crate::clipboard::Mode;
    let c = "paste";
    only(c, p, &["clipboard", "mode", "view", "at", "by", "levels", "level", "views"])?;
    let text: Arc<str> = match p.get("clipboard") {
        v if absent(v) => {
            s.clipboard.clone().ok_or_else(|| bad(c, "the clipboard is empty: `copy_to_clipboard` first, or give `clipboard`"))?
        }
        Some(Value::String(t)) => Arc::from(t.as_str()),
        Some(_) => return Err(bad(c, "`clipboard` is the text `copy_to_clipboard` gave")),
        None => return Err(bad(c, "the clipboard is empty")),
    };
    let clip = crate::clipboard::read(&text).map_err(|e| bad(c, e))?;
    // The default 3D view by its name: made when nothing has made it yet, as a camera or a section box makes it.
    let default_3d = matches!(p.get("view"), Some(Value::String(n)) if n.eq_ignore_ascii_case("{3D}") || n.eq_ignore_ascii_case("3D"));
    let view = match p.get("view") {
        _ if default_3d => Some(match s.model.default_3d() {
            Some(v) => v,
            None => s.model_mut().insert(Element::View3D(View3D::default_view())),
        }),
        v if absent(v) => None,
        Some(_) => Some(view_param(c, &s.model, p, true)?),
        None => None,
    };
    let m = &s.model;
    let (at, by) = (point_opt(c, p, "at")?, point_opt(c, p, "by")?);
    let level_of = |v: &Value| -> Result<Guid, String> {
        let id = match v {
            Value::String(n) if Guid::parse(n).is_none() => m
                .levels()
                .into_iter()
                .find(|(_, l)| l.name == *n)
                .map(|(id, _)| id)
                .ok_or_else(|| bad(c, format!("no level named `{n}`")))?,
            v => element_id(c, m, v)?,
        };
        m.level(id).map(|_| m.guid(id)).ok_or_else(|| bad(c, format!("{id} is not a level")))
    };
    let list = |key: &str| -> Result<&Vec<Value>, String> {
        match p.get(key) {
            Some(Value::Array(a)) if a.len() <= MAX_POINTS => Ok(a),
            _ => Err(bad(c, format!("`{key}` is a list"))),
        }
    };
    let mode = match string(c, p, "mode")?.as_deref() {
        None if at.is_none() && by.is_none() => {
            return Err(bad(
                c,
                "give `mode` (manual, current_view, same_place, levels, views or picked_level), or `at` or `by` to paste by hand",
            ));
        }
        None | Some("manual") => {
            let by = match (at, by) {
                (_, Some(by)) => by,
                (Some(at), None) => {
                    let v = view.ok_or_else(|| bad(c, "a paste by hand needs `view`"))?;
                    let frame = crate::clipboard::Frame::of(m, v).ok_or_else(|| bad(c, format!("{v} is not a view a paste goes into")))?;
                    let middle = clip.middle_in(&frame).ok_or_else(|| bad(c, "nothing on the clipboard has a place in that view"))?;
                    at - middle
                }
                (None, None) => return Err(bad(c, "a paste by hand needs `at` or `by`")),
            };
            if !(by.0.is_finite() && by.1.is_finite() && by.0.abs() <= MAX_COORD && by.1.abs() <= MAX_COORD) {
                return Err(bad(c, "`at` or `by` is out of range"));
            }
            let level = match p.get("level") {
                v if absent(v) => None,
                Some(v) => Some(level_of(v)?),
                None => None,
            };
            Mode::Manual { by: micron(by), level }
        }
        Some("current_view") => Mode::CurrentView,
        Some("same_place") => Mode::SamePlace,
        Some("levels") => Mode::Levels(list("levels")?.iter().map(level_of).collect::<Result<_, _>>()?),
        Some("picked_level") => Mode::PickedLevel(level_of(p.get("level").ok_or_else(|| bad(c, "`picked_level` needs `level`"))?)?),
        Some("views") => Mode::Views(
            list("views")?.iter().map(|v| view_param(c, m, &json!({"view": v}), true).map(|id| m.guid(id))).collect::<Result<_, _>>()?,
        ),
        Some(other) => {
            return Err(bad(c, format!("`mode` is manual, current_view, same_place, levels, views or picked_level, not `{other}`")));
        }
    };
    let made = crate::clipboard::paste(s.model_mut(), &clip, &mode, view).map_err(|e| bad(c, e))?;
    Ok(json!({"ids": made.ids, "left_out": made.left_out}))
}

pub(super) fn rotate(s: &mut Session, p: &Value) -> R {
    let c = "rotate";
    let ids = ids_param(c, &s.model, p)?;
    let m = &s.model;
    // A viewport is in paper mm, apart from the model: it may turn with the sheet's own notes, never with model elements,
    // and all its viewports sit on one sheet.
    let sheet = ids.iter().find_map(|id| match m.elements.get(*id) {
        Some(Element::Viewport(v)) => Some(v.sheet),
        _ => None,
    });
    if let Some(sheet) = sheet {
        for id in &ids {
            match m.elements.get(*id) {
                Some(Element::Viewport(v)) if v.sheet == sheet => {}
                Some(e) if m.annotation_plan(e) == Some(sheet) => {}
                _ => {
                    return Err(bad(c, "a viewport turns on its sheet, apart from model elements; rotate them separately"));
                }
            }
        }
    }
    let about = match point_opt(c, p, "about")? {
        Some(about) => about,
        // One viewport turns about its own middle unless told otherwise.
        None => match ids.as_slice() {
            [one] => match m.elements.get(*one) {
                Some(Element::Viewport(v)) => v.at,
                _ => return Err(bad(c, "`about` [x, y] is required")),
            },
            _ => return Err(bad(c, "`about` [x, y] is required")),
        },
    };
    let angle = angle_param(c, p, "angle")?.ok_or_else(|| bad(c, "`angle` in degrees, counter-clockwise, is required"))?;
    let (sin, cos) = angle.to_radians().sin_cos();
    let turn = |q: P2| {
        let d = q - about;
        micron(about + P2(d.0 * cos - d.1 * sin, d.0 * sin + d.1 * cos))
    };
    let mo = Motion { map: &turn, slide: None, mirror: false };
    if flag(c, p, "copy")? {
        if ids.iter().any(|id| matches!(m.elements.get(*id), Some(Element::Viewport(_)))) {
            return Err(bad(c, "a viewport isn't copied: place the view again or rotate it"));
        }
        return duplicate(c, s, &ids, &mo);
    }
    relocate(c, s, &crate::groups::with_members(&s.model, &ids), &mo, None)?;
    let warning = ids.iter().find_map(|id| match s.model.elements.get(*id) {
        Some(Element::Viewport(v)) => sheet::placement_warning(&s.model, v),
        _ => None,
    });
    let mut out = json!({"rotated": ids});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}

pub(super) fn mirror(s: &mut Session, p: &Value) -> R {
    let c = "mirror";
    let ids = ids_param(c, &s.model, p)?;
    if ids.iter().any(|id| matches!(s.model.elements.get(*id), Some(Element::Viewport(_)))) {
        return Err(bad(c, "a viewport is turned, not mirrored: use rotate"));
    }
    let axis = points(c, p, "axis")?;
    let (a, b) = match axis.as_slice() {
        [a, b] if a.dist(*b) > TOL => (*a, *b),
        _ => return Err(bad(c, "`axis` is two different points [[x, y], [x, y]]")),
    };
    let u = (b - a).unit();
    let reflect = |q: P2| {
        let d = q - a;
        micron(a + u * (2.0 * d.dot(u)) - d)
    };
    let mo = Motion { map: &reflect, slide: None, mirror: true };
    if flag(c, p, "copy")? {
        return duplicate(c, s, &ids, &mo);
    }
    relocate(c, s, &crate::groups::with_members(&s.model, &ids), &mo, None)?;
    Ok(json!({"mirrored": ids}))
}
