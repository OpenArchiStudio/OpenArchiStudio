//! Masses and what is made of them, curtain walls and their parts.

use super::*;

pub(super) fn mass(s: &mut Session, p: &Value) -> R {
    let c = "mass";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let mut boundary = points(c, p, "boundary")?;
    let mut top = match (absent(p.get("top")), absent(p.get("lean"))) {
        (false, false) => return Err(bad(c, "give `top`, an outline, or `lean`, how far the top moves sideways, not both")),
        (false, true) => Some(points(c, p, "top")?),
        (true, false) => {
            let by = point_req(c, p, "lean")?;
            Some(boundary.iter().map(|q| *q + by).collect::<Vec<P2>>())
        }
        (true, true) => None,
    };
    // Counter-clockwise, and its top outline the same way round, twin for twin.
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
        if let Some(t) = top.as_mut() {
            t.reverse();
        }
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word("Mass").into());
    let ms = Mass {
        name,
        level,
        top: top.filter(|t| *t != boundary),
        boundary,
        top_level,
        height,
        base_offset: num(c, p, "base_offset")?.unwrap_or(0.0),
        params: Default::default(),
    };
    let (area, height, volume) = mass_size(m, &ms);
    let id = s.model_mut().insert(Element::Mass(ms));
    Ok(json!({"id": id, "area_m2": area, "height": height, "volume_m3": volume}))
}

/// The mass `mass` names.
pub(super) fn mass_of(c: &str, m: &Model, p: &Value) -> Result<(Id, Mass), String> {
    let mass = id_opt(c, p, "mass")?.ok_or_else(|| bad(c, "`mass`, the id of a mass, is required"))?;
    match (m.elements.id(mass), m.elements.get(mass)) {
        (Some(id), Some(Element::Mass(ms))) => Ok((id, ms.clone())),
        _ => Err(bad(c, format!("{mass} isn't a mass"))),
    }
}

/// The elements `made` (an id, or a list of them) holding `value` under `key`: their ids.
pub(super) fn mark(s: &mut Session, made: &Value, key: &str, value: Value) -> Vec<Id> {
    let ids: Vec<Id> =
        made.as_array().map_or_else(|| made.as_u64().into_iter().collect(), |a| a.iter().filter_map(Value::as_u64).collect());
    for id in &ids {
        if let Some(params) = s.model_mut().elements.get_mut(id).and_then(Element::params_mut) {
            params.insert(key.into(), value.clone());
        }
    }
    ids
}

/// `p` with the parameters of `from` that `keys` name, for the command that makes the element.
pub(super) fn passing(p: &Value, keys: &[&str], mut to: Value) -> Value {
    for k in keys.iter().filter(|k| !absent(p.get(**k))) {
        to[*k] = p[*k].clone();
    }
    to
}

pub(super) fn mass_floors(s: &mut Session, p: &Value) -> R {
    let c = "mass_floors";
    let m = &s.model;
    let masses: Vec<(Id, Mass)> = match id_opt(c, p, "mass")? {
        Some(_) => vec![mass_of(c, m, p)?],
        None => m.elements.iter().filter_map(|(id, e)| if let Element::Mass(ms) = e { Some((*id, ms.clone())) } else { None }).collect(),
    };
    if masses.is_empty() {
        return Err(bad(c, "no mass; make one with `mass`"));
    }
    let prune = flag(c, p, "prune")?;
    let kind = string(c, p, "type")?;
    let (mut ids, mut made, mut updated, mut stale, mut removed) = (Vec::new(), Vec::new(), Vec::new(), Vec::new(), Vec::new());
    for (mass, ms) in &masses {
        let held = massing::floors_of(&s.model, s.model.guid(*mass));
        let slices = s.model.mass_slices(ms);
        let levels: Vec<Id> = slices.iter().map(|(level, _, _)| *level).collect();
        for &(level, z, _) in &slices {
            // The outline of the mass at the level: its footprint, or between that and its top outline if it's lofted.
            let ring = s.model.mass_outline(ms, z);
            let Some(&(f, _)) = held.iter().find(|(_, l)| s.model.same(*l, level)) else {
                let made_one = floor(s, &passing(p, &["type"], json!({"boundary": ring, "level": level})))?;
                for id in mark(s, &made_one["id"], massing::FLOOR, json!({"mass": mass, "level": level})) {
                    made.push(id);
                    ids.push(id);
                }
                continue;
            };
            ids.push(f);
            // A floor that already has the outline (and the type) is left alone, so a second run is no undo step.
            if let Some(Element::Floor(fl)) = s.model.elements.get(f)
                && (fl.boundary != ring || kind.as_ref().is_some_and(|k| *k != fl.type_name))
                && let Some(Element::Floor(fl)) = s.model_mut().elements.get_mut(f)
            {
                fl.boundary = ring;
                fl.type_name = kind.clone().unwrap_or_else(|| fl.type_name.clone());
                updated.push(f);
            }
        }
        let levels: Vec<Guid> = levels.into_iter().map(|l| s.model.guid(l)).collect();
        for (f, _) in held.into_iter().filter(|(_, l)| !levels.contains(l)) {
            if prune { removed.push(f) } else { stale.push(f) }
        }
    }
    if !removed.is_empty() {
        delete_elements(s, &removed)?;
    }
    Ok(json!({"ids": ids, "made": made, "updated": updated, "stale": stale, "removed": removed}))
}

pub(super) fn show_mass(s: &mut Session, p: &Value) -> R {
    let c = "show_mass";
    let want = match p.get("show") {
        v if absent(v) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(v) => return Err(bad(c, format!("`show` must be true or false, got {v}"))),
        None => None,
    };
    let view = passing(p, &["view"], json!({}));
    let hidden = |r: &Value| r["hidden"].as_array().is_some_and(|h| h.iter().any(|n| n == "mass"));
    let show = want.unwrap_or_else(|| view_graphics(s, &view).is_ok_and(|r| hidden(&r)));
    let mut q = view;
    q[if show { "show" } else { "hide" }] = json!(["mass"]);
    let r = view_graphics(s, &q).map_err(|e| e.replacen("graphics", c, 1))?;
    Ok(json!({"shown": !hidden(&r), "hidden": r["hidden"], "view": r["view"], "name": r["name"]}))
}

pub(super) fn wall_by_face(s: &mut Session, p: &Value) -> R {
    let c = "wall_by_face";
    let (mass, ms) = mass_of(c, &s.model, p)?;
    let (ring, crown) = (ms.footprint(), ms.top_ring());
    let n = ring.len();
    // A wall stands plumb, so only on a face whose top edge is right over its bottom edge.
    let faces: BTreeSet<usize> = match p.get("faces") {
        v if absent(v) => {
            let faces: BTreeSet<usize> = (0..n).filter(|f| massing::plumb(&ring, &crown, *f)).collect();
            if faces.is_empty() {
                return Err(bad(c, "every face of the mass leans, and a wall stands plumb; none can stand on one"));
            }
            faces
        }
        Some(Value::Array(a)) if a.len() <= MAX_POINTS => a
            .iter()
            .map(|v| {
                let face = v.as_u64().and_then(|f| usize::try_from(f).ok()).filter(|f| *f < n).ok_or_else(|| {
                    bad(c, format!("face {v} isn't an edge of the footprint: 0 to {}, from its first point", n.saturating_sub(1)))
                })?;
                if massing::plumb(&ring, &crown, face) {
                    Ok(face)
                } else {
                    Err(bad(c, format!("face {face} leans, and a wall stands plumb")))
                }
            })
            .collect::<Result<_, _>>()?,
        Some(v) => return Err(bad(c, format!("`faces` must be a list of edge numbers, got {v}"))),
        None => (0..n).collect(),
    };
    let top = ms.top_level.map_or_else(|| json!({"height": ms.height}), |t| json!({"top_level": t}));
    let mut ids = Vec::new();
    for f in faces {
        // Counter-clockwise, the mass is to the left of its edge; a wall faces out to its left, so it runs the other way.
        let (a, b) = (ring[f], ring[(f + 1) % n]);
        let mut q = json!({"points": [b, a], "level": ms.level, "base_offset": ms.base_offset, "location": "exterior-finish"});
        q.as_object_mut().into_iter().for_each(|o| o.extend(top.as_object().cloned().unwrap_or_default()));
        let made = wall(s, &passing(p, &["type", "location"], q))?;
        ids.extend(mark(s, &made["ids"], massing::FACE, json!({"mass": mass, "face": f})).into_iter().map(Value::from));
    }
    Ok(json!({"ids": ids}))
}

/// The curtain wall a command names under `wall`.
pub(super) fn curtain_host(c: &str, m: &Model, p: &Value) -> Result<Id, String> {
    let v = p.get("wall").ok_or_else(|| bad(c, "`wall` is required: a curtain wall's id"))?;
    let id = element_id(c, m, v)?;
    if m.wall(id).and_then(|w| crate::curtain::pattern(m, w)).is_none() {
        return Err(bad(c, format!("{id} isn't a curtain wall")));
    }
    Ok(id)
}

/// A whole number the command needs.
pub(super) fn whole(c: &str, p: &Value, key: &str) -> Result<i64, String> {
    p.get(key).and_then(Value::as_i64).ok_or_else(|| bad(c, format!("`{key}` is a whole number, as `curtain_parts` lists")))
}

/// The places a `curtain_part` names: its `parts`, or the one its `part`, `column` and `row` say.
pub(super) fn part_places(c: &str, p: &Value) -> Result<Vec<crate::curtain::Address>, String> {
    const MAX_PLACES: usize = 100_000;
    let one = |x: &Value| {
        let part = string(c, x, "part")?.ok_or_else(|| bad(c, "`part` is required: panel, vertical, horizontal or corner"))?;
        crate::curtain::address(&part, whole(c, x, "column")?, whole(c, x, "row")?)
            .ok_or_else(|| bad(c, format!("`part` is panel, vertical, horizontal or corner, not `{part}`")))
    };
    match p.get("parts") {
        None => Ok(vec![one(p)?]),
        Some(Value::Array(list)) if !list.is_empty() && list.len() <= MAX_PLACES => list.iter().map(one).collect(),
        Some(v) => Err(bad(c, format!("`parts` is a list of up to {MAX_PLACES} {{part, column, row}}, got {v}"))),
    }
}

pub(super) fn curtain_part(s: &mut Session, p: &Value) -> R {
    use crate::curtain::Address;
    let c = "curtain_part";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let places = part_places(c, p)?;
    let reset = flag(c, p, "reset")?;
    let given = match p.get("type") {
        _ if reset => None,
        None => return Err(bad(c, "`type` (a name, or null for none) or `reset: true` is required")),
        Some(Value::Null) => None,
        Some(Value::String(n)) => Some(n.clone()),
        Some(v) => return Err(bad(c, format!("`type` is a name or null, got {v}"))),
    };
    let host = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, host);
    let has = laid.finder();
    for at in &places {
        if let Some(n) = &given {
            let (known, object) = match at {
                Address::Cell { .. } => (m.types.curtain_panel.contains_key(n), "curtain panel"),
                Address::Corner { .. } => (m.types.corner_mullion.contains_key(n), "corner mullion"),
                _ => (m.types.mullion.contains_key(n), "mullion"),
            };
            if !known {
                return Err(bad(c, format!("`{n}` isn't a {object} type")));
            }
        }
        if !reset && !has(*at) {
            return Err(bad(c, format!("no such part on wall {id} at {at:?}; `curtain_parts` lists them")));
        }
    }
    let model = s.model_mut();
    let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut edits = w.curtain.take().unwrap_or_default();
    // The places by address, so each costs a lookup, not a pass over the wall's edits.
    let wanted: std::collections::HashSet<Address> = places.iter().copied().collect();
    if reset {
        edits.parts.retain(|e| !wanted.contains(&e.at));
    } else {
        let mut edited = std::collections::HashSet::new();
        for e in edits.parts.iter_mut().filter(|e| wanted.contains(&e.at)) {
            e.type_name = given.clone();
            edited.insert(e.at);
        }
        for at in places.iter().filter(|at| edited.insert(**at)) {
            edits.parts.push(crate::curtain::PartEdit { at: *at, type_name: given.clone(), ..Default::default() });
        }
    }
    w.curtain = (edits != Default::default()).then_some(edits);
    // It has its id and GUID at once, to answer with.
    model.sync_library();
    let Some(Element::Wall(w)) = model.elements.get(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let edit = w.curtain.iter().flat_map(|e| &e.parts).find(|e| places.first() == Some(&e.at));
    Ok(json!({"wall": id, "id": edit.map(|e| e.id), "guid": edit.map(|e| e.guid)}))
}

pub(super) fn curtain_grid(s: &mut Session, p: &Value) -> R {
    use crate::curtain::{Grid, GridWay, MANUAL_LINE};
    let c = "curtain_grid";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let way = match string(c, p, "way")?.as_deref() {
        Some("vertical") => GridWay::Vertical,
        Some("horizontal") => GridWay::Horizontal,
        other => return Err(bad(c, format!("`way` is vertical or horizontal, not {other:?}"))),
    };
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let spans = if way == GridWay::Vertical { &laid.columns } else { &laid.rows };
    let line = match p.get("line") {
        None | Some(Value::Null) => None,
        Some(_) => Some(whole(c, p, "line")?),
    };
    if let Some(l) = line
        && !spans.iter().skip(1).any(|x| x.index == l)
    {
        return Err(bad(c, format!("no grid line {l} that way on wall {id}; `curtain_parts` lists its `grids`")));
    }
    let is_mine = |g: &&Grid, l: i64| g.way == way && MANUAL_LINE.saturating_add(g.number) == l;
    let grids = w.curtain.as_ref().map_or(&[][..], |e| &e.grids[..]);
    let reset = flag(c, p, "reset")?;
    if reset {
        let l = line.ok_or_else(|| bad(c, "`reset` needs the `line` to take off"))?;
        let Some(g) = grids.iter().find(|g| is_mine(g, l)).cloned() else {
            return Err(bad(c, format!("grid line {l} is the pattern's own: change the pattern, or move it to make it manual")));
        };
        let number = g.number;
        let model = s.model_mut();
        let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
        let mut e = w.curtain.take().unwrap_or_default();
        e.grids.retain(|x| !(x.way == way && x.number == number));
        if g.moved.is_none() {
            e.removed.retain(|a| match (*a, way) {
                (crate::curtain::Address::Vertical { column, .. }, GridWay::Vertical) => column != l,
                (crate::curtain::Address::Horizontal { row, .. }, GridWay::Horizontal) => row != l,
                _ => true,
            });
        }
        if let Some(back) = g.moved {
            e.renamed(way, l, back);
            rename_panel_walls(model, id, way, l, back);
        }
        let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
        w.curtain = (e != Default::default()).then_some(e);
        return Ok(json!({"wall": id, "line": back_line(g.moved), "manual": false}));
    }
    let at = num(c, p, "at")?.ok_or_else(|| bad(c, "`at` is required: mm along the wall from its start, or up from its base"))?;
    let (from, to) = (spans.first().map_or(0.0, |x| x.from), spans.last().map_or(0.0, |x| x.to));
    if !(at.is_finite() && at > from && at < to) {
        return Err(bad(c, format!("`at` {at} mm isn't along the wall: it is between {from} and {to} mm")));
    }
    let keep_clear = crate::curtain::pattern(m, w).map_or(crate::curtain::MIN_PANEL, |l| l.min_panel);
    let ends = at - from <= keep_clear || to - at <= keep_clear;
    if ends || laid.line_near(way, at, keep_clear, line) {
        return Err(bad(c, format!("`at` {at} mm is too close to another grid line: leave more than {keep_clear} mm for a panel")));
    }
    let mine = line.and_then(|l| grids.iter().find(|g| is_mine(g, l)).cloned());
    let number = match &mine {
        Some(g) => g.number,
        None => grids.iter().filter(|g| g.way == way).map(|g| g.number + 1).max().unwrap_or(0),
    };
    let new_line = MANUAL_LINE.saturating_add(number);
    let seg = line.filter(|_| mine.is_none()).and_then(|l| spans.iter().find(|x| x.index == l)).map(|x| x.seg);
    let moved = line.filter(|_| mine.is_none());
    let model = s.model_mut();
    let Some(Element::Wall(w)) = model.elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut e = w.curtain.take().unwrap_or_default();
    if let Some(g) = e.grids.iter_mut().find(|g| g.way == way && g.number == number && mine.is_some()) {
        g.at = at;
    } else {
        e.grids.push(Grid { way, at, number, moved, seg, ..Default::default() });
        if let Some(old) = moved {
            e.renamed(way, old, new_line);
        }
    }
    w.curtain = Some(e);
    if let Some(old) = moved {
        rename_panel_walls(model, id, way, old, new_line);
    }
    model.sync_library();
    let Some(Element::Wall(w)) = model.elements.get(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let g = w.curtain.iter().flat_map(|e| &e.grids).find(|g| g.way == way && g.number == number);
    Ok(json!({"wall": id, "line": new_line, "at": at, "manual": true, "id": g.map(|g| g.id), "guid": g.map(|g| g.guid)}))
}

/// Revit's Add/Remove Segments: the segments of a wall's grid lines taken off, or put back.
pub(super) fn curtain_segment(s: &mut Session, p: &Value) -> R {
    let c = "curtain_segment";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let given = part_places(c, p)?;
    let restore = flag(c, p, "restore")?;
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let (held, walled) = w.curtain.as_ref().map_or((&[][..], &[][..]), |e| (&e.removed[..], &e.walled[..]));
    let removed = crate::curtain::segments_after(&laid, held, &given, restore, walled).map_err(|e| bad(c, e))?;
    let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(id) else { return Err(bad(c, format!("no wall {id}"))) };
    let mut e = w.curtain.take().unwrap_or_default();
    e.removed = removed;
    let answer = json!({"wall": id, "removed": e.removed});
    w.curtain = (e != Default::default()).then_some(e);
    Ok(answer)
}

/// What a grid taken off answers with: the pattern's line it went back to, if any.
pub(super) fn back_line(moved: Option<i64>) -> Value {
    moved.map_or(Value::Null, |l| json!(l))
}

/// The walls standing in curtain wall `id`'s cells, those on column or row `from` of `way` now on `to`.
pub(super) fn rename_panel_walls(m: &mut Model, id: Id, way: crate::curtain::GridWay, from: i64, to: i64) {
    let host = m.guid(id);
    let held: Vec<Id> = m
        .elements
        .iter()
        .filter_map(|(x, e)| match e {
            Element::Wall(o) if o.panel_of.is_some_and(|q| q.host == host) => Some(*x),
            _ => None,
        })
        .collect();
    for x in held {
        if let Some(Element::Wall(o)) = m.elements.get_mut(x)
            && let Some(q) = &mut o.panel_of
        {
            let index = if way == crate::curtain::GridWay::Vertical { &mut q.column } else { &mut q.row };
            if *index == from {
                *index = to;
            }
        }
    }
}

pub(super) fn curtain_parts(s: &mut Session, p: &Value) -> R {
    let c = "curtain_parts";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let w = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?;
    let laid = crate::curtain::layout(m, w);
    let parts: Vec<Value> = laid
        .parts
        .iter()
        .filter_map(|x| {
            let shape = laid.shapes.get(x.shape as usize)?;
            let mut v = serde_json::to_value(x.address).ok()?;
            v["type"] = json!(shape.type_name);
            v["size"] = json!(shape.size);
            v["centre"] = json!(x.centre);
            if x.turn != 0.0 {
                v["turn"] = json!(x.turn.to_degrees());
            }
            Some(v)
        })
        .collect();
    let has = laid.finder();
    let edits: Vec<Value> = w
        .curtain
        .iter()
        .flat_map(|e| &e.parts)
        .filter_map(|e| {
            let mut v = serde_json::to_value(e.at).ok()?;
            v["id"] = json!(e.id);
            v["guid"] = json!(e.guid);
            v["type"] = json!(e.type_name);
            v["on_wall"] = json!(has(e.at));
            Some(v)
        })
        .collect();
    let guid = m.guid(id);
    let walls: Vec<Value> = m
        .elements
        .iter()
        .filter_map(|(x, e)| match e {
            Element::Wall(o) => o.panel_of.filter(|q| q.host == guid).map(|q| json!({"id": x, "column": q.column, "row": q.row})),
            _ => None,
        })
        .collect();
    let grid = |way: &str, spans: &[crate::curtain::Span]| -> Vec<Value> {
        let kind = |x: &crate::curtain::Span| if x.manual { "manual" } else { "auto" };
        spans.iter().skip(1).map(|x| json!({"way": way, "line": x.index, "at": x.from, "kind": kind(x)})).collect()
    };
    let mut grids = grid("vertical", &laid.columns);
    grids.extend(grid("horizontal", &laid.rows));
    let removed = w.curtain.as_ref().map_or(&[][..], |e| &e.removed[..]);
    Ok(json!({"wall": id, "parts": parts, "grids": grids, "edits": edits, "walls": walls, "removed": removed}))
}

pub(super) fn curtain_panel_wall(s: &mut Session, p: &Value) -> R {
    let c = "curtain_panel_wall";
    let m = &s.model;
    let id = curtain_host(c, m, p)?;
    let (column, row) = (whole(c, p, "column")?, whole(c, p, "row")?);
    let host = m.wall(id).ok_or_else(|| bad(c, format!("no wall {id}")))?.clone();
    let laid = crate::curtain::layout(m, &host);
    // A merged panel goes by its first cell, which a wall in its place stands in, over all of it.
    let (column, row) = laid.merged.get(&(column, row)).copied().unwrap_or((column, row));
    if !laid.has(crate::curtain::Address::Cell { column, row }) {
        return Err(bad(c, format!("no such cell on wall {id} at column {column}, row {row}; `curtain_parts` lists them")));
    }
    let type_name = match string(c, p, "type")? {
        Some(n) => n,
        None => m.default_type("wall").map(String::from).ok_or_else(|| bad(c, "the project has no wall type"))?,
    };
    match m.types.wall.get(&type_name) {
        None => return Err(bad(c, format!("no wall type `{type_name}`"))),
        Some(t) if t.curtain.is_some() => return Err(bad(c, format!("`{type_name}` is a curtain wall: a cell takes a plain wall"))),
        Some(_) => {}
    }
    let guid = m.guid(id);
    let panel_of = Some(crate::curtain::PanelOf { host: guid, column, row });
    let new = Wall {
        type_name,
        panel_of,
        plan_profile: Vec::new(),
        plan_vertex_keys: Vec::new(),
        exterior_edges: None,
        takeoff_order: None,
        opening_depth: None,
        curtain: None,
        room_bounding: false,
        location: Location::Centre,
        profile: Vec::new(),
        trim_top: false,
        reference_offset: 0.,
        top_cuts: Vec::new(),
        contacts: Vec::new(),
        solid_cuts: Vec::new(),
        attach_top: None,
        attach_base: None,
        slant: 0.0,
        ..host
    };
    let made = s.model_mut().insert(Element::Wall(new));
    Ok(json!({"id": made}))
}

pub(super) fn floor_by_face(s: &mut Session, p: &Value) -> R {
    let (mass, ms) = mass_of("floor_by_face", &s.model, p)?;
    let (level, offset) = ms.top_face();
    let made = floor(s, &passing(p, &["type"], json!({"boundary": ms.top_ring(), "level": level, "offset": offset})))?;
    mark(s, &made["id"], massing::FACE, json!({"mass": mass, "face": "top"}));
    Ok(made)
}

pub(super) fn roof_by_face(s: &mut Session, p: &Value) -> R {
    let (mass, ms) = mass_of("roof_by_face", &s.model, p)?;
    let (level, offset) = ms.top_face();
    let q = json!({"boundary": ms.top_ring(), "level": level, "offset": offset, "slope": 0, "overhang": 0});
    let made = roof(s, &passing(p, &["type", "slope", "overhang"], q))?;
    mark(s, &made["id"], massing::FACE, json!({"mass": mass, "face": "top"}));
    Ok(made)
}
