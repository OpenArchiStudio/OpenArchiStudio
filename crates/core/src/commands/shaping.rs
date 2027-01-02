//! Scale, trim, split, join, offset, fillet and explode.

use super::*;

pub(super) fn scale_elements(s: &mut Session, p: &Value) -> R {
    use crate::scale::Plan;
    let c = "scale_elements";
    only(c, p, &["ids", "about", "factor"])?;
    let ids = ids_param(c, &s.model, p)?;
    let about = point_req(c, p, "about")?;
    let k = num(c, p, "factor")?.ok_or_else(|| bad(c, "`factor`, how many times bigger (0.5 halves), is required"))?;
    if !crate::scale::FACTORS.contains(&k) {
        return Err(bad(c, format!("`factor` is from 0.001 to 1000 times the size, not {k}")));
    }
    let m = &s.model;
    let chosen: BTreeSet<Guid> = ids.iter().map(|id| m.guid(*id)).collect();
    let (mut drawn, mut plan, mut moved, mut left_out) = (Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for &id in &ids {
        let e = m.elements.get(id).ok_or_else(|| bad(c, format!("no element {id}")))?;
        match (crate::scale::in_plan(e), e) {
            // A door or a window goes along its wall, as far along as the wall grows.
            (_, Element::Door(o) | Element::Window(o)) if !chosen.contains(&o.host) => {
                left_out.push(json!({"id": id, "why": "a door or a window goes along its wall: select the wall too"}));
            }
            // A stair's or a ramp's railing goes with it.
            (_, Element::Railing(Railing { host: Some(h), .. })) if chosen.contains(h) => {}
            (_, Element::Railing(Railing { host: Some(_), .. })) => {
                left_out.push(json!({"id": id, "why": "a stair's or a ramp's railing goes with it: select the stair or the ramp"}));
            }
            (Some(Plan::Scaled), _) => plan.push(id),
            (Some(Plan::Moved), _) => moved.push(id),
            (None, e) => match crate::scale::scaled(e, about, k) {
                Ok(e) => drawn.push((id, e)),
                Err(why) => left_out.push(json!({"id": id, "why": why})),
            },
        }
    }
    let taken: Vec<Id> = drawn.iter().map(|(id, _)| *id).chain(plan.iter().copied()).chain(moved.iter().copied()).collect();
    if taken.is_empty() {
        let why = left_out.first().and_then(|l| l["why"].as_str()).unwrap_or("nothing to scale");
        return Err(bad(c, format!("nothing selected is scaled: {why}")));
    }
    refuse_pinned(c, m, &taken, "scale")?;
    // What a scaled move by points keeps as long as it was, as it was: sketches' circles and ellipses, a wall's profile and an
    // extrusion roof's along its line; and the objects on a scaled wall's side, as far along it.
    let was: Vec<(Id, Element)> = plan.iter().filter_map(|id| Some((*id, m.elements.get(*id)?.clone()))).collect();
    let (_, on_sides) = face_hosted(m, &plan);
    let sides: Vec<(Id, f64)> = on_sides
        .iter()
        .filter_map(|id| match m.elements.get(*id) {
            Some(Element::Component(Component { host: Some(h), .. })) => Some((*id, h.uv[0])),
            _ => None,
        })
        .collect();
    let mo = s.model_mut();
    for (id, e) in drawn {
        mo.elements.insert(id, e);
    }
    if !plan.is_empty() {
        let f = |q: P2| micron(about + (q - about) * k);
        relocate(c, s, &plan, &Motion { map: &f, slide: None, mirror: false }, None)?;
    }
    for id in moved {
        let start = match s.model.elements.get(id) {
            Some(Element::Stair(st)) => st.start,
            Some(Element::Ramp(r)) => r.start,
            _ => continue,
        };
        let by = micron(about + (start - about) * k) - start;
        relocate(c, s, &[id], &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, None)?;
    }
    let along = |q: P2| micron(P2(q.0 * k, q.1));
    let mo = s.model_mut();
    for (id, mut before) in was {
        let Some(now) = mo.elements.get_mut(id) else { continue };
        if let (Some(old), Some(new)) = (before.sketch_mut(), now.sketch_mut()) {
            *new = old.iter().map(|l| SketchLine { curve: l.curve.scaled(about, k).map(micron), ..l.clone() }).collect();
        }
        match (&before, now) {
            (Element::Wall(old), Element::Wall(w)) => {
                w.profile = old.profile.iter().map(|l| l.iter().map(|q| along(*q)).collect()).collect()
            }
            (Element::Roof(Roof { extrusion: Some(old), .. }), Element::Roof(Roof { extrusion: Some(x), .. })) => {
                x.profile = old.profile.iter().map(|q| along(*q)).collect();
                (x.from, x.to) = (old.from * k, old.to * k);
            }
            (Element::Morph(_), Element::Morph(s)) => s.widen(k),
            _ => {}
        }
    }
    for (id, u) in sides {
        if let Some(Element::Component(Component { host: Some(h), .. })) = mo.elements.get_mut(id) {
            h.uv[0] = u * k;
        }
    }
    Ok(json!({"scaled": taken, "left_out": left_out}))
}

pub(super) fn corner(s: &mut Session, p: &Value) -> R {
    let c = "corner";
    let ids = ids_param(c, &s.model, p)?;
    let m = &s.model;
    refuse_pinned(c, m, &ids, "trim")?;
    let [a, b] = ids.as_slice() else { return Err(bad(c, "`ids` takes two walls")) };
    if let (Some(Element::DetailLine(la)), Some(Element::DetailLine(lb))) = (m.elements.get(*a), m.elements.get(*b)) {
        if la.view != lb.view {
            return Err(bad(c, format!("detail lines {a} and {b} are in different views; trim lines of one view")));
        }
        let keep = if absent(p.get("keep")) { vec![la.curve.middle(), lb.curve.middle()] } else { points(c, p, "keep")? };
        if keep.len() != 2 {
            return Err(bad(c, "`keep` is a point on each line, [[x, y], [x, y]]"));
        }
        let (ca, cb) = crate::draw::corner(&la.curve, keep[0], &lb.curve, keep[1]).ok_or_else(|| {
            bad(c, "the lines don't meet, run on as far as need be: they're parallel, or an arc's circle misses the other")
        })?;
        let (ia, ib) = (*a, *b);
        let (la, lb) = (la.clone(), lb.clone());
        let m = s.model_mut();
        m.elements.insert(ia, Element::DetailLine(DetailLine { curve: ca.map(micron), ..la }));
        m.elements.insert(ib, Element::DetailLine(DetailLine { curve: cb.map(micron), ..lb }));
        return Ok(json!({"ids": [ia, ib]}));
    }
    let (Some(wa), Some(wb)) = (m.wall(*a), m.wall(*b)) else { return Err(bad(c, "`ids` takes two walls")) };
    if wa.arc != 0.0 || wb.arc != 0.0 {
        return Err(bad(c, "it trims and extends straight walls; a curved one changes by its ends or its `arc`"));
    }
    let keep = if absent(p.get("keep")) { Vec::new() } else { points(c, p, "keep")? };
    if !keep.is_empty() && keep.len() != 2 {
        return Err(bad(c, "`keep` is a point on each wall, [[x, y], [x, y]]"));
    }
    let hit = micron(
        geom::line_intersection(wa.start, wa.end, wb.start, wb.end).ok_or_else(|| bad(c, "the walls are parallel: they never meet"))?,
    );
    for (i, &id) in [*a, *b].iter().enumerate() {
        let Some(w) = s.model.wall(id).cloned() else { continue };
        let u = (w.end - w.start).unit();
        let at = |q: P2| (q - w.start).dot(u);
        // The end that goes to the corner: away from the part kept, else the one nearer to it.
        let start = match keep.get(i) {
            Some(k) => at(*k) > at(hit),
            None => hit.dist(w.start) < hit.dist(w.end),
        };
        let by = hit - if start { w.start } else { w.end };
        if by.length() > 1e-6 {
            relocate(c, s, &[id], &Motion { map: &|q| q + by, slide: Some(by), mirror: false }, Some(start))?;
        }
    }
    Ok(json!({"corner": [hit.0, hit.1]}))
}

pub(super) fn split(s: &mut Session, p: &Value) -> R {
    let c = "split";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a wall or a detail line, is required"))?;
    if let Some(lid) = m.elements.id(id) {
        refuse_pinned(c, m, &[lid], "split")?;
    }
    if let Some(lid) = m.elements.id(id)
        && let Some(Element::DetailLine(l)) = m.elements.get(lid)
    {
        let (l, at) = (l.clone(), point_req(c, p, "at")?);
        return split_line(s, lid, l, at);
    }
    let w = m.wall(id).cloned().ok_or_else(|| bad(c, format!("{id} is not a wall")))?;
    let id = m.elements.id(id).unwrap_or_default();
    let at = point_req(c, p, "at")?;
    if off_centre(m, &w, at) > m.thickness(&w) / 2.0 + 100.0 {
        return Err(bad(c, format!("[{}, {}] isn't on wall {id}", at.0, at.1)));
    }
    let axis = w.axis();
    let len = axis.length();
    // Along a straight wall, to the micron; an arc keeps its exact share.
    let along = if w.arc == 0.0 { (axis.project(at).0 * 1e3).round() / 1e3 } else { axis.project(at).0 };
    if along <= TOL || along >= len - TOL {
        return Err(bad(c, "split between the wall's ends"));
    }
    let cut = micron(axis.at(along, 0.0));
    // Doors and windows go with the part they're in; one across the cut is in the way.
    let mut later = Vec::new();
    let mut witnesses = Vec::new();
    let from = m.guid(id);
    for (&oid, e) in &m.elements {
        if let Element::Dimension3D(d) = e
            && let Some(chain) = &d.chain
            && chain.anchors.iter().flatten().any(|a| a.element == from)
        {
            witnesses.push(oid);
        }
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        if !m.same(o.host, id) {
            continue;
        }
        let half = m.opening_type(e).map_or(0.0, |t| t.width / 2.0);
        let (middle, _) = m.opening_middle(o);
        if middle + half <= along + TOL {
            continue;
        }
        if middle - half < along - TOL {
            return Err(bad(c, format!("{} {oid} is in the way; split elsewhere", e.category())));
        }
        later.push(oid);
    }
    let (mut first, mut second) = (w.clone(), w);
    let mut transferred = BTreeSet::new();
    (first.end, second.start) = (cut, cut);
    for plane in &mut second.top_cuts {
        plane.rebase(along, false, false);
    }
    if !first.plan_profile.is_empty() {
        let fraction = along / len;
        let selected = first.exterior_edges.as_ref().map(|edges| {
            geom::ring_edges(&first.plan_profile)
                .enumerate()
                .filter(|(i, _)| edges.contains(&(i + 1)))
                .map(|(_, edge)| edge)
                .collect::<Vec<_>>()
        });
        // Clip retains the input coordinates of surviving vertices. A
        // freshly intersected edge has no inherited vertex identity.
        let bits = |p: &P2| (p.0.to_bits(), p.1.to_bits());
        let keys: BTreeMap<_, _> = first.plan_profile.iter().map(bits).zip(first.plan_vertex_keys.iter().copied()).collect();
        first.plan_profile = geom::clip(&first.plan_profile, |p| fraction - p.0);
        second.plan_profile = geom::clip(&second.plan_profile, |p| p.0 - fraction);
        if first.plan_profile.len() < 3 || second.plan_profile.len() < 3 {
            return Err(bad(c, "the cut misses the wall footprint"));
        }
        if !keys.is_empty() {
            for part in [&mut first, &mut second] {
                part.plan_vertex_keys = part.plan_profile.iter().map(|p| keys.get(&bits(p)).copied().unwrap_or(0)).collect();
            }
            transferred.extend(second.plan_vertex_keys.iter().copied().filter(|&key| key != 0));
            for key in &first.plan_vertex_keys {
                transferred.remove(key);
            }
        }
        // Trace the surviving parts of each marked edge before changing
        // coordinates. The new end made by the split is not a finish.
        if let Some(edges) = selected {
            for part in [&mut first, &mut second] {
                part.exterior_edges = Some(
                    geom::ring_edges(&part.plan_profile)
                        .enumerate()
                        .filter_map(|(i, (a, b))| {
                            edges
                                .iter()
                                .any(|&(p, q)| {
                                    let d = q - p;
                                    [a, b].iter().all(|&x| (x - p).cross(d).abs() <= 1e-8 && (x - p).dot(x - q) <= 1e-8)
                                })
                                .then_some(i + 1)
                        })
                        .collect(),
                );
            }
        }
        for p in &mut first.plan_profile {
            p.0 /= fraction;
        }
        for p in &mut second.plan_profile {
            p.0 = (p.0 - fraction) / (1. - fraction);
        }
    }
    // Neither piece is the mass's face now.
    massing::detach(&mut first.params);
    massing::detach(&mut second.params);
    // An arc's turn shared out as its length is.
    first.arc = degrees(first.arc * along / len);
    second.arc = degrees(second.arc - first.arc);
    let m = s.model_mut();
    m.elements.insert(id, Element::Wall(first));
    let new = m.insert(Element::Wall(second));
    let host = m.guid(new);
    // The first wall keeps its start. The far end and any corners
    // belonging exclusively to the second wall follow the new host.
    for k in witnesses {
        use crate::model::WitnessAttachment;
        if let Some(Element::Dimension3D(d)) = m.elements.get_mut(k)
            && let Some(c) = &mut d.chain
        {
            for a in c.anchors.iter_mut().flatten().filter(|a| a.element == from) {
                let moves = match a.attachment {
                    Some(WitnessAttachment::WallVertex { key, .. }) => transferred.contains(&key),
                    Some(WitnessAttachment::WallEnd { end: End::End, .. } | WitnessAttachment::Reference { end: Some(End::End), .. }) => {
                        true
                    }
                    _ => false,
                };
                if moves {
                    a.element = host;
                }
            }
        }
    }
    for oid in later {
        if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get_mut(oid) {
            o.host = host;
            o.offset -= along;
        }
    }
    Ok(json!({"ids": [id, new]}))
}

/// Detail line `id` split where it passes nearest `at`, or a closed one opened there.
pub(super) fn split_line(s: &mut Session, id: Id, l: DetailLine, at: P2) -> R {
    let c = "split";
    let (t, off) = l.curve.nearest(at);
    if off > 100.0 {
        return Err(bad(c, format!("[{}, {}] isn't on detail line {id}: it passes {} mm from it", at.0, at.1, hundredth(off))));
    }
    let (first, second) = l.curve.split(t).ok_or_else(|| bad(c, "split between the line's ends"))?;
    let m = s.model_mut();
    m.elements.insert(id, Element::DetailLine(DetailLine { curve: first, end_marker: None, ..l.clone() }));
    match second {
        Some(curve) => {
            let new = m.insert(Element::DetailLine(DetailLine { curve, start_marker: None, ..l }));
            Ok(json!({"ids": [id, new]}))
        }
        None => Ok(json!({"ids": [id], "opened": true})),
    }
}

pub(super) fn join_polyline(s: &mut Session, p: &Value) -> R {
    let c = "join_polyline";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "join")?;
    if ids.len() < 2 {
        return Err(bad(c, "give two detail lines or more to join"));
    }
    let mut lines: Vec<DetailLine> = Vec::new();
    for &id in &ids {
        match m.elements.get(id) {
            Some(Element::DetailLine(l)) => lines.push(l.clone()),
            _ => return Err(bad(c, format!("{id} is not a detail line"))),
        }
    }
    let Some(first) = lines.first().cloned() else { return Err(bad(c, "give two detail lines or more to join")) };
    if let Some((i, _)) = lines.iter().enumerate().find(|(_, l)| l.view != first.view) {
        return Err(bad(c, format!("detail line {} is in another view than {}; join lines of one view", ids[i], ids[0])));
    }
    if let Some((i, l)) = lines.iter().enumerate().find(|(_, l)| !l.curve.is_poly() || l.curve.is_closed()) {
        return Err(bad(c, format!("detail line {} is a {}; only open lines, arcs and polylines join", ids[i], l.curve.kind())));
    }
    let curves: Vec<crate::curves::Curve> = lines.iter().map(|l| l.curve.clone()).collect();
    let curve =
        crate::curves::join(&curves).ok_or_else(|| bad(c, "the lines don't make one chain, each end meeting the next within 1 mm"))?;
    // The lines joined in go as Delete takes them: a dimension that measured one loses it (and goes, left with fewer than two).
    let joined_in: Vec<Guid> = ids[1..].iter().map(|id| m.guid(*id)).collect();
    let measuring: Vec<Id> = m
        .elements
        .iter()
        .filter(|(_, e)| matches!(e, Element::Dimension(d) if d.refs.iter().any(|r| joined_in.contains(&r.id))))
        .map(|(id, _)| *id)
        .collect();
    delete(s, &json!({"ids": &ids[1..]}))?;
    let marker = |tip: P2| {
        lines
            .iter()
            .flat_map(|l| [(l.curve.start(), l.start_marker), (l.curve.end(), l.end_marker)])
            .min_by(|a, b| a.0.dist(tip).total_cmp(&b.0.dist(tip)))
            .and_then(|x| x.1)
    };
    let joined = DetailLine { start_marker: marker(curve.start()), end_marker: marker(curve.end()), curve, ..first };
    s.model_mut().elements.insert(ids[0], Element::DetailLine(joined));
    let notes: Vec<String> = measuring
        .into_iter()
        .map(|d| match s.model.elements.get(d) {
            Some(_) => format!("dimension {d} measured a line that is joined in: it lost that reference"),
            None => format!("dimension {d} measured a line that is joined in, was left with fewer than two references, and is deleted"),
        })
        .collect();
    Ok(if notes.is_empty() { json!({"id": ids[0]}) } else { json!({"id": ids[0], "notes": notes}) })
}

pub(super) fn offset(s: &mut Session, p: &Value) -> R {
    let c = "offset";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    let Some(Element::DetailLine(l)) = m.elements.get(id).cloned() else { return Err(bad(c, format!("{id} is not a detail line"))) };
    let d = num(c, p, "distance")?.ok_or_else(|| bad(c, "`distance`, mm, is required"))?;
    if !(d.is_finite() && d > 0.0 && d <= MAX_COORD) {
        return Err(bad(c, format!("`distance` is more than 0 mm, not {d}")));
    }
    let toward = point_req(c, p, "toward")?;
    let curve = crate::draw::pick(&l.curve, toward, d)
        .ok_or_else(|| bad(c, format!("a {} can't be offset by {d} mm (it would turn inside out, or fold over itself)", l.curve.kind())))?
        .map(micron);
    let copy = absent(p.get("copy")) || flag(c, p, "copy")?;
    if !copy {
        refuse_pinned(c, m, &[id], "offset")?;
    }
    let m = s.model_mut();
    let out = DetailLine { curve, ..l };
    if copy {
        let new = m.insert(Element::DetailLine(out));
        Ok(json!({"id": new}))
    } else {
        m.elements.insert(id, Element::DetailLine(out));
        Ok(json!({"id": id}))
    }
}

/// Whether `boundary` is drawn where detail line `l` is: another detail line of its view, or a plan element on the level
/// of the plan it is in (a grid, which has no level, in any plan). Its coordinates are the view's: a section's along and
/// up, a sheet's paper mm, not the plan's.
pub(super) fn drawn_in_view(m: &Model, l: &DetailLine, boundary: Id) -> bool {
    match m.elements.get(boundary) {
        Some(Element::DetailLine(b)) => b.view == l.view,
        Some(e) => m.plan_level(l.view).is_some_and(|plan| m.level_of(e).is_none_or(|level| m.guid(plan) == level)),
        None => false,
    }
}

pub(super) fn trim_extend(s: &mut Session, p: &Value) -> R {
    let c = "trim_extend";
    let m = &s.model;
    let boundary = id_opt(c, p, "boundary")?
        .and_then(|g| m.elements.id(g))
        .ok_or_else(|| bad(c, "`boundary`, a line to trim or extend to, is required"))?;
    let edge = crate::draw::element_curve(m, boundary).ok_or_else(|| bad(c, format!("{boundary} has no line to trim or extend to")))?;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "trim")?;
    let keep = points(c, p, "keep")?;
    if keep.len() != ids.len() {
        return Err(bad(c, format!("`keep` gives a point on each line to keep: {} for {} lines", keep.len(), ids.len())));
    }
    let mut done = Vec::new();
    for (&id, &k) in ids.iter().zip(&keep) {
        let Some(Element::DetailLine(l)) = m.elements.get(id) else { return Err(bad(c, format!("{id} is not a detail line"))) };
        if !drawn_in_view(m, l, boundary) {
            return Err(bad(
                c,
                format!("detail line {id} is in another view than {boundary} is drawn in; trim it to a line of its own view"),
            ));
        }
        let x = crate::draw::meet(&l.curve, &edge, k).ok_or_else(|| bad(c, format!("detail line {id} never meets {boundary}")))?;
        let curve = crate::draw::trim_to(&l.curve, k, x)
            .ok_or_else(|| bad(c, format!("detail line {id} can't be cut there: nothing would be left")))?;
        done.push((id, DetailLine { curve: curve.map(micron), ..l.clone() }));
    }
    let m = s.model_mut();
    for (id, l) in done {
        m.elements.insert(id, Element::DetailLine(l));
    }
    Ok(json!({"ids": ids}))
}

/// The doors and windows of straight wall `id` as they are once it is `before` becomes `after` (cut back at an end): each
/// where it was in the plan, so its offset along the wall moves by what the start moved.
pub(super) fn keep_openings(m: &Model, id: Id, before: &Wall, after: &Wall) -> Vec<(Id, Element)> {
    let (was, now) = (before.axis(), after.axis());
    let mut out = Vec::new();
    for (&oid, e) in &m.elements {
        let (Element::Door(o) | Element::Window(o)) = e else { continue };
        if !m.same(o.host, id) {
            continue;
        }
        let along = ((was.at(o.offset, 0.0) - after.start).dot(now.tangent(0.0)) * 1e3).round() / 1e3;
        let o = Opening { offset: along, ..o.clone() };
        out.push((oid, if matches!(e, Element::Door(_)) { Element::Door(o) } else { Element::Window(o) }));
    }
    out
}

pub(super) fn fillet(s: &mut Session, p: &Value) -> R {
    let c = "fillet";
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    refuse_pinned(c, m, &ids, "round")?;
    let &[a, b] = ids.as_slice() else { return Err(bad(c, "`ids` is two detail lines")) };
    // Two straight walls: cut back, and an arc wall like the first between them.
    if let (Some(wa), Some(wb)) = (m.wall(a).cloned(), m.wall(b).cloned()) {
        let radius = num(c, p, "radius")?.ok_or_else(|| bad(c, "`radius`, mm, is required"))?;
        if !(radius.is_finite() && radius > TOL && radius <= MAX_COORD) {
            return Err(bad(c, format!("`radius` is more than {TOL} mm, not {radius}")));
        }
        if wa.arc != 0.0 || wb.arc != 0.0 {
            return Err(bad(c, "it rounds two straight walls; a curved one changes by its ends or its `arc`"));
        }
        let (ca, arc, cb) =
            crate::draw::fillet_lines(&crate::curves::Curve::line(wa.start, wa.end), &crate::curves::Curve::line(wb.start, wb.end), radius)
                .ok_or_else(|| {
                    bad(c, "the walls are straight, meet at an angle and are long enough for the arc; these aren't, or it doesn't fit")
                })?;
        let sweep = match &arc {
            crate::curves::Curve::Poly { arcs, .. } => arcs.first().copied().unwrap_or(0.0),
            _ => 0.0,
        };
        let (pa, pb) = (ca.vertices(), cb.vertices());
        let (&[a0, a1], &[b0, b1]) = (pa.as_slice(), pb.as_slice()) else { return Err(bad(c, "the walls can't be rounded")) };
        let mut round = Wall { start: micron(arc.start()), end: micron(arc.end()), arc: degrees(sweep), ..wa.clone() };
        massing::detach(&mut round.params);
        let (cut_a, cut_b) =
            (Wall { start: micron(a0), end: micron(a1), ..wa.clone() }, Wall { start: micron(b0), end: micron(b1), ..wb.clone() });
        // Each opening keeps its world position, even beyond the new end.
        let mut hosted = keep_openings(m, a, &wa, &cut_a);
        hosted.extend(keep_openings(m, b, &wb, &cut_b));
        let m = s.model_mut();
        m.elements.insert(a, Element::Wall(cut_a));
        m.elements.insert(b, Element::Wall(cut_b));
        for (id, e) in hosted {
            m.elements.insert(id, e);
        }
        let id = m.insert(Element::Wall(round));
        return Ok(json!({"id": id, "ids": [a, b]}));
    }
    let line = |id: Id| match m.elements.get(id) {
        Some(Element::DetailLine(l)) => Ok(l.clone()),
        _ => Err(bad(c, format!("{id} is not a detail line"))),
    };
    let (la, lb) = (line(a)?, line(b)?);
    if la.view != lb.view {
        return Err(bad(c, format!("detail lines {a} and {b} are in different views")));
    }
    let radius = num(c, p, "radius")?.ok_or_else(|| bad(c, "`radius`, mm, is required"))?;
    if !(radius.is_finite() && radius > TOL && radius <= MAX_COORD) {
        return Err(bad(c, format!("`radius` is more than {TOL} mm, not {radius}")));
    }
    // Two straight lines, not a circle, a polyline or a spline (Revit rounds the corner of two lines).
    for (id, l) in [(a, &la), (b, &lb)] {
        if l.curve.kind() != "line" {
            return Err(bad(c, format!("detail line {id} is a {}: Fillet Arc rounds two straight lines", l.curve.kind())));
        }
    }
    let (ca, arc, cb) = crate::draw::fillet_lines(&la.curve, &lb.curve, radius).ok_or_else(|| {
        bad(c, "the lines meet at an angle and are long enough for the arc; these are parallel, or too short for it, or it doesn't fit")
    })?;
    let (ca, arc, cb) = (ca.map(micron), arc.map(micron), cb.map(micron));
    let m = s.model_mut();
    m.elements.insert(a, Element::DetailLine(DetailLine { curve: ca, ..la.clone() }));
    m.elements.insert(b, Element::DetailLine(DetailLine { curve: cb, ..lb }));
    let id = m.insert(Element::DetailLine(DetailLine { curve: arc, start_marker: None, end_marker: None, ..la }));
    Ok(json!({"id": id, "ids": [a, b]}))
}

/// Detail line `id`, as `p` names it, for a command `c` that changes its curve.
pub(super) fn line_of(c: &str, m: &Model, p: &Value) -> Result<(Id, DetailLine), String> {
    let id = id_opt(c, p, "id")?.and_then(|g| m.elements.id(g)).ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    match m.elements.get(id) {
        Some(Element::DetailLine(l)) => Ok((id, l.clone())),
        _ => Err(bad(c, format!("{id} is not a detail line"))),
    }
}

pub(super) fn vertex(s: &mut Session, p: &Value) -> R {
    let c = "vertex";
    let (id, l) = line_of(c, &s.model, p)?;
    refuse_pinned(c, &s.model, &[id], "change")?;
    let at = point_req(c, p, "at")?;
    let delete = flag(c, p, "delete")?;
    // Near the line, as Split asks, or the vertex nearest: not a point across the drawing.
    let off = if delete { l.curve.vertices().iter().map(|v| v.dist(at)).fold(f64::INFINITY, f64::min) } else { l.curve.nearest(at).1 };
    if off > 100.0 && off.is_finite() {
        let on = if delete { "a vertex of detail line" } else { "detail line" };
        return Err(bad(c, format!("[{}, {}] isn't on {on} {id}: it is {} mm from it", at.0, at.1, hundredth(off))));
    }
    let curve = if delete { l.curve.without_vertex(at) } else { l.curve.with_vertex(at) }.ok_or_else(|| {
        bad(
            c,
            match delete {
                true => format!("detail line {id} is a {}: it has no vertex to spare", l.curve.kind()),
                false => format!("detail line {id} is a {}: only polylines and splines take a vertex, between their ends", l.curve.kind()),
            },
        )
    })?;
    s.model_mut().elements.insert(id, Element::DetailLine(DetailLine { curve: rounded(curve), ..l }));
    Ok(json!({"id": id}))
}

pub(super) fn convert_spline(s: &mut Session, p: &Value) -> R {
    let c = "convert_spline";
    let (id, l) = line_of(c, &s.model, p)?;
    refuse_pinned(c, &s.model, &[id], "convert")?;
    let curve = l.curve.converted().ok_or_else(|| bad(c, format!("detail line {id} is a {}, not a spline", l.curve.kind())))?;
    let kind = curve.kind();
    let curve = rounded(curve);
    s.model_mut().elements.insert(id, Element::DetailLine(DetailLine { curve, ..l }));
    Ok(json!({"id": id, "shape": kind}))
}

pub(super) fn explode(s: &mut Session, p: &Value) -> R {
    let c = "explode";
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, a detail line, is required"))?;
    let lid = m.elements.id(id).ok_or_else(|| bad(c, "there's no such element"))?;
    refuse_pinned(c, m, &[lid], "explode")?;
    let Some(Element::DetailLine(l)) = m.elements.get(lid).cloned() else { return Err(bad(c, format!("{lid} is not a detail line"))) };
    let parts = crate::curves::explode(&l.curve);
    if parts.len() < 2 {
        return Err(bad(c, format!("detail line {lid} is a {}, already one piece", l.curve.kind())));
    }
    let m = s.model_mut();
    let mut ids = vec![lid];
    let count = parts.len();
    for (i, curve) in parts.into_iter().enumerate() {
        let part = Element::DetailLine(DetailLine {
            curve,
            start_marker: if i == 0 { l.start_marker } else { None },
            end_marker: if i + 1 == count { l.end_marker } else { None },
            ..l.clone()
        });
        if i == 0 {
            m.elements.insert(lid, part);
        } else {
            ids.push(m.insert(part));
        }
    }
    Ok(json!({"ids": ids}))
}

/// A contour edited where it stands: what `action` makes of it at a node or an edge ([`crate::contour`]), kept as its kind is.
pub(super) fn edit_contour(s: &mut Session, p: &Value) -> R {
    use crate::contour::{Action, Contour, Edit, Kind, Part};
    let c = "edit_contour";
    only(c, p, &["id", "node", "edge", "action", "to", "value", "all", "polygon"])?;
    let m = &s.model;
    let key = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the element whose contour is edited, is required"))?;
    let e = m.elements.get(key).ok_or_else(|| bad(c, format!("no element {key}")))?;
    let id = m.elements.id(key).unwrap_or_default();
    let contour = Contour::of(m, id).ok_or_else(|| {
        bad(
            c,
            format!(
                "{id} is a {}: it takes a floor, a ceiling, a roof's footprint, a shaft, a shell, a morph, a filled region, a detail line, a wall, \
                 a beam or another run, a railing's own path, a room separator, a toposolid, a mass or a property line",
                e.category()
            ),
        )
    })?;
    if let Some(raw) = p.get("polygon") {
        only(c, p, &["id", "action", "polygon"])?;
        refuse_pinned(c, m, &[id], "edit")?;
        let subtract = match p["action"].as_str() {
            Some("add_polygon") => false,
            Some("subtract_polygon") => true,
            _ => return Err(bad(c, "a polygon takes add_polygon or subtract_polygon")),
        };
        let points: Vec<P2> = serde_json::from_value(raw.clone()).map_err(|_| bad(c, "polygon needs [x,y] points"))?;
        let lines = contour.combine(&points, subtract).map_err(|why| bad(c, why))?;
        return edit_boundary(s, &json!({"id":id,"sketch":lines}));
    }
    let names = |part: Part| contour.actions(part).into_iter().map(Action::name).collect::<Vec<_>>();
    let nodes = contour.nodes();
    let part = match (point_opt(c, p, "node")?, point_opt(c, p, "edge")?) {
        (None, None) => {
            let nodes: Vec<Value> = nodes.iter().map(|n| json!({"at": n, "actions": names(Part::Node(*n))})).collect();
            let edges = contour.lines.iter().map(|l| l.middle());
            let edges: Vec<Value> = edges.map(|q| json!({"at": q, "actions": names(Part::Edge(q))})).collect();
            return Ok(json!({"id": id, "nodes": nodes, "edges": edges}));
        }
        (Some(q), None) => nodes
            .iter()
            .copied()
            .filter(|n| n.dist(q) <= 100.0)
            .min_by(|a, b| a.dist(q).total_cmp(&b.dist(q)))
            .map(Part::Node)
            .ok_or_else(|| bad(c, format!("no node of {id} is within 100 mm of [{}, {}]: without `node` it lists them", q.0, q.1)))?,
        (None, Some(q)) => contour
            .edge_near(q, 100.0)
            .map(|(_, at)| Part::Edge(at))
            .ok_or_else(|| bad(c, format!("no edge of {id} is within 100 mm of [{}, {}]", q.0, q.1)))?,
        _ => return Err(bad(c, "give `node` or `edge`, not both")),
    };
    let Some(name) = p.get("action").filter(|v| !absent(Some(v))) else {
        return Ok(json!({"id": id, "at": part.at(), "actions": names(part)}));
    };
    let action = Action::ALL.iter().find(|(n, _)| name.as_str() == Some(n)).map(|(_, a)| *a).filter(|a| contour.actions(part).contains(a));
    let action = action.ok_or_else(|| bad(c, format!("`action` is {name}; there it is one of {}", names(part).join(", "))))?;
    refuse_pinned(c, m, &[id], "edit")?;
    let to = match point_opt(c, p, "to")? {
        Some(to) => to,
        None if action.at_once() => part.at(),
        None => return Err(bad(c, "`to` [x, y], where the pointer is, is required: `value` says how far on that side")),
    };
    let edit = Edit { part, action, to, value: num(c, p, "value")?, all: flag(c, p, "all")? };
    if let (Some(flat), Element::Morph(old)) = (&contour.body, e) {
        let (body, _, value) = flat.edited(&edit).map_err(|e| bad(c, e))?;
        let new = crate::model::Morph { body: body.into(), ..old.clone() };
        new.check(&m.shown(id).to_string())?;
        s.model_mut().elements.insert(id, Element::Morph(new));
        return Ok(json!({"id": id, "value": hundredth(value)}));
    }
    let made = contour.edited(&edit).map_err(|e| bad(c, e))?;
    let lines: Vec<SketchLine> = made.lines.iter().map(|l| l.map(micron)).collect();
    let mut reply = match (contour.kind, action, e) {
        (Kind::Sketch, ..) => edit_boundary(s, &json!({"id": id, "sketch": lines}))?,
        (Kind::Line, _, Element::DetailLine(l)) => {
            let curve = Contour::joined(&lines).ok_or_else(|| bad(c, "its segments no longer join into one line"))?;
            let l = DetailLine { curve, ..l.clone() };
            s.model_mut().elements.insert(id, Element::DetailLine(l));
            json!({"id": id})
        }
        (Kind::Ring | Kind::Path, ..) => {
            let new = redrawn(e.clone(), Contour::run(&lines)).ok_or_else(|| bad(c, format!("{id} is a {}", e.category())))?;
            s.model_mut().elements.insert(id, new);
            json!({"id": id})
        }
        (_, Action::MoveNode, Element::RoomSeparator(_)) | (_, Action::OffsetEdge, Element::RoomSeparator(_)) => {
            let line = lines.first().ok_or_else(|| bad(c, "the separator has no line"))?;
            if let Some(Element::RoomSeparator(l)) = s.model_mut().elements.get_mut(id) {
                (l.start, l.end) = (line.start(), line.end());
            }
            json!({"id": id})
        }
        (Kind::Axis, Action::MoveNode, _) => {
            let at_start = contour.lines.first().is_some_and(|l| l.start().dist(part.at()) <= l.end().dist(part.at()));
            move_elements(s, &json!({"ids": [id], "by": to - part.at(), "end": if at_start { "start" } else { "end" }}))?
        }
        (Kind::Axis, Action::OffsetEdge, _) => {
            let by = lines.first().zip(contour.lines.first()).map(|(now, was)| now.start() - was.start()).unwrap_or_default();
            move_elements(s, &json!({"ids": [id], "by": by}))?
        }
        (_, Action::MoveNode, Element::Wall(w)) => {
            let end = if part.at().dist(w.start) <= part.at().dist(w.end) { "start" } else { "end" };
            if ![w.start, w.end].iter().any(|q| q.dist(part.at()) <= TOL) {
                // The middle of a curved one, which bends it.
                let arc = lines.first().map_or(w.arc, |l| turn(&l.curve));
                return modify(s, &json!({"id": id, "arc": arc}));
            }
            move_elements(s, &json!({"ids": [id], "by": to - part.at(), "end": end}))?
        }
        (_, Action::Fillet, Element::Wall(_)) => {
            let other = contour.corner_with(part.at()).ok_or_else(|| bad(c, "one straight wall has to meet it there"))?;
            fillet(s, &json!({"ids": [id, other], "radius": made.value}))?
        }
        (_, Action::AddNode, Element::Wall(_)) => {
            let made = split(s, &json!({"id": id, "at": part.at()}))?;
            let node = s.model.wall(id).map_or(part.at(), |w| w.end);
            if node.dist(to) > TOL {
                move_elements(s, &json!({"ids": [id], "by": to - node, "end": "end"}))?;
            }
            made
        }
        (_, Action::CurveEdge | Action::TangentEdge | Action::StraightenEdge, Element::Wall(_)) => {
            let arc = lines.first().map_or(0.0, |l| turn(&l.curve));
            modify(s, &json!({"id": id, "arc": arc}))?
        }
        (_, Action::OffsetEdge, Element::Wall(w)) => match lines.first().map(|l| (l.start(), l.end())) {
            Some((a, _)) if w.arc == 0.0 => move_elements(s, &json!({"ids": [id], "by": a - w.start}))?,
            Some((a, b)) => modify(s, &json!({"id": id, "start": a, "end": b}))?,
            None => return Err(bad(c, "the wall has no line")),
        },
        _ => return Err(bad(c, format!("`{}` isn't done to a {}", action.name(), e.category()))),
    };
    if let Some(o) = reply.as_object_mut() {
        o.insert("value".into(), json!(hundredth(made.value)));
    }
    Ok(reply)
}

/// `e`, an outline or a path of straight edges, with these points. A railing's nodes stand as high as its path did there.
fn redrawn(mut e: Element, points: Vec<P2>) -> Option<Element> {
    match &mut e {
        Element::Toposolid(t) => t.boundary = points,
        Element::Mass(x) => x.boundary = points,
        Element::PropertyLine(l) => l.points = points,
        Element::Railing(r) => {
            if points.len() != r.path.len() && !r.node_offsets.is_empty() {
                let high = |i: usize| r.node_offsets.get(i).copied().unwrap_or(0.0);
                let at = |q: P2| {
                    let spans = r.path.windows(2).enumerate().filter_map(|(i, w)| {
                        let (a, b) = (*w.first()?, *w.last()?);
                        let k = geom::param_on_segment(q, a, b).clamp(0.0, 1.0);
                        Some((q.dist(a + (b - a) * k), high(i) + (high(i + 1) - high(i)) * k))
                    });
                    spans.min_by(|a, b| a.0.total_cmp(&b.0)).map_or(0.0, |(_, z)| z)
                };
                r.node_offsets = points.iter().map(|q| at(*q)).collect();
            }
            r.path = points;
        }
        _ => return None,
    }
    Some(e)
}

/// How far a wall's line turns, degrees.
fn turn(c: &crate::curves::Curve) -> f64 {
    match c {
        crate::curves::Curve::Poly { arcs, .. } => arcs.first().copied().map_or(0.0, degrees),
        _ => 0.0,
    }
}
