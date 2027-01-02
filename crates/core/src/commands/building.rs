//! Levels, walls, doors and windows, floors, ceilings, shafts and rooms.

use super::*;

pub(super) fn level(s: &mut Session, p: &Value) -> R {
    let c = "level";
    let elevation = num(c, p, "elevation")?.ok_or_else(|| bad(c, "`elevation` in mm is required"))?;
    let m = &s.model;
    let taken: BTreeSet<&str> = m.levels().into_iter().map(|(_, l)| l.name.as_str()).collect();
    let name = match string(c, p, "name")? {
        Some(n) => n,
        None => (taken.len() + 1..).map(|n| m.language.story_name(n)).find(|n| !taken.contains(n.as_str())).unwrap_or_default(),
    };
    let extent = match p.get("extent") {
        v if absent(v) => None,
        _ => match points(c, p, "extent")?.as_slice() {
            [a, b] => Some([*a, *b]),
            _ => return Err(bad(c, "`extent` is two corners, [[x, y], [x, y]]: south-west, then north-east")),
        },
    };
    let elevation_base = origin_param(c, p)?;
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.level_types.contains_key(&t) => Some(t),
        Some(t) => return Err(bad(c, format!("there's no level type `{t}`; `level_type` lists them"))),
        None if m.adopt_dimension_types => m.adopted_level_type_name(),
        None => None,
    };
    let level = Level { extent, elevation_base, type_name, ..Level::new(name.clone(), elevation) };
    let text = m.level_elevation_text(&level);
    let heading_text = m.level_heading_text(&level);
    let type_name = level.type_name.clone().or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned());
    let id = s.model_mut().insert(Element::Level(level));
    Ok(json!({"id": id, "name": name, "type": type_name, "elevation_text": text, "heading_text": heading_text}))
}

pub(super) fn wall(s: &mut Session, p: &Value) -> R {
    let c = "wall";
    let mut pts = points(c, p, "points")?;
    let opening_depth = num(c, p, "opening_depth")?;
    let takeoff_order = p.get("takeoff_order").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|e| bad(c, e))?;
    let exterior_edges: Option<std::collections::BTreeSet<usize>> =
        p.get("exterior_edges").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|e| bad(c, e))?;
    let plan_profile = if p.get("plan_profile").is_some() { points(c, p, "plan_profile")? } else { Vec::new() };
    if !plan_profile.is_empty() && (pts.len() != 2 || flag(c, p, "closed")?) {
        return Err(bad(c, "a wall with a plan profile needs one location line"));
    }
    if pts.len() < 2 {
        return Err(bad(c, "`points` needs at least 2 points"));
    }
    if flag(c, p, "closed")?
        && let Some(&first) = pts.first()
    {
        pts.push(first);
    }
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "wall")?;
    let height = num(c, p, "height")?;
    let top_level = match p.get("top_level") {
        v if absent(v) => height.is_none().then(|| m.level_above(level)).flatten(),
        _ => Some(level_param(c, m, p, "top_level")?),
    };
    let base_unlinked = flag(c, p, "base_unlinked")?;
    let base_offset = num(c, p, "base_offset")?.unwrap_or_else(|| if base_unlinked { m.elevation(level) } else { 0. });
    let top_offset = num(c, p, "top_offset")?.unwrap_or(0.0);
    let height = height.unwrap_or(DEFAULT_HEIGHT);
    let arc = num(c, p, "arc")?.unwrap_or(0.0);
    let slant = num(c, p, "slant")?.unwrap_or(0.0);
    let reference_offset = num(c, p, "reference_offset")?.unwrap_or(0.);
    let location = match string(c, p, "location")? {
        Some(n) => Location::from_name(&n).ok_or_else(|| bad(c, location_names(&n)))?,
        // A curtain wall stands on a face, as it has no centre of its own to speak of.
        None if m.types.wall.get(&type_name).is_some_and(|t| t.curtain.is_some()) => Location::ExteriorFinish,
        None => Location::Centre,
    };
    let (attach_top, attach_base) = (id_opt(c, p, "attach_top")?, id_opt(c, p, "attach_base")?);
    let trim_top = flag(c, p, "trim_top")?;
    let top_cuts: Vec<crate::model::WallTopCut> =
        p.get("top_cuts").map(|v| serde_json::from_value(v.clone())).transpose().map_err(|e| bad(c, e))?.unwrap_or_default();
    if top_cuts.len() > 16 {
        return Err(bad(c, "at most 16 wall top cuts"));
    }
    let room_bounding = match p.get("room_bounding") {
        None | Some(Value::Null) => true,
        Some(Value::Bool(b)) => *b,
        Some(_) => return Err(bad(c, "`room_bounding` is true or false")),
    };
    let room_area = match string(c, p, "room_area")? {
        Some(n) => Some(WallArea::parse(&n).ok_or_else(|| bad(c, format!("`room_area` is centre or finish, not `{n}`")))?),
        None => None,
    };
    // A Fixed Grid draws a wall in its pattern's lengths: each end moves to the nearest, the next wall going on from there. A
    // closed chain's last wall still closes it. A height a top level sets can't move, and its top row takes up the difference.
    let pattern = m.types.wall.get(&type_name).and_then(|t| t.curtain.as_ref());
    let height = match pattern.filter(|l| l.rows.fit == crate::curtain::Fit::Fixed && top_level.is_none()) {
        Some(l) => crate::curtain::snap_length(&l.rows, height),
        None => height,
    };
    let mut adjusted = Vec::new();
    if let Some(l) = pattern.filter(|l| l.columns.fit == crate::curtain::Fit::Fixed && arc == 0.0) {
        let closes = flag(c, p, "closed")?;
        let last = pts.len() - 1;
        for i in 1..=last {
            let (a, b) = (pts[i - 1], pts[i]);
            let given = a.dist(b);
            if given <= crate::model::TOL || (closes && i == last) {
                continue;
            }
            let length = crate::curtain::snap_length(&l.columns, given);
            if (length - given).abs() > crate::model::TOL {
                pts[i] = micron(a + (b - a).unit() * length);
                adjusted.push(json!({"wall": i - 1, "given": given, "length": length}));
            }
        }
    }
    let m = s.model_mut();
    let ids: Vec<Id> = pts
        .windows(2)
        .filter_map(|seg| match seg {
            [a, b] => Some(m.insert(Element::Wall(Wall {
                params: Default::default(),
                type_name: type_name.clone(),
                level,
                start: *a,
                end: *b,
                top_level,
                height,
                base_unlinked,
                base_offset,
                top_offset,
                arc,
                location,
                reference_offset,
                trim_top,
                top_cuts: top_cuts.clone(),
                contacts: Vec::new(),
                solid_cuts: Vec::new(),
                attach_top,
                attach_base,
                room_bounding,
                room_area,
                // A short reference axis must not pull a neighbouring
                // corner towards it. Validation restricts it to profiles.
                join: plan_profile.is_empty() && (room_bounding || a.dist(*b) > crate::model::TOL),
                curtain: None,
                panel_of: None,
                plan_profile: plan_profile.clone(),
                plan_vertex_keys: Vec::new(),
                exterior_edges: exterior_edges.clone(),
                takeoff_order,
                opening_depth,
                slant,
                profile: Vec::new(),
                framing_edits: Vec::new(),
                imported: None,
            }))),
            _ => None,
        })
        .collect();
    let mut out = json!({"ids": ids});
    if !adjusted.is_empty() {
        out["adjusted"] = json!(adjusted);
    }
    let malformed: Vec<Id> = crate::curtain::malformed_among(&s.model, ids.iter().copied());
    if !malformed.is_empty() {
        out["warning"] = json!(format!(
            "{} (wall {malformed:?}); `modify {{id, curtain: {{absorb_columns: true}}}}` removes the last interior grid",
            crate::curtain::MALFORMED
        ));
    }
    Ok(out)
}

pub(super) fn location_names(n: &str) -> String {
    let names: Vec<&str> = Location::ALL.iter().map(|l| l.name()).collect();
    format!("`location` is one of {}, not `{n}`", names.join(", "))
}

/// Which way `flip` turns an opening: the hand cycle, the face, or each opening's own rule.
#[derive(Clone, Copy)]
pub(super) enum Cycle {
    Hand,
    Facing,
    Auto,
}

/// `cycle`, one of `hand`, `facing` or `auto`: relative on, or each opening by what it can flip.
pub(super) fn cycle_param(c: &str, p: &Value) -> Result<Option<Cycle>, String> {
    let Some(name) = string(c, p, "cycle")? else { return Ok(None) };
    match name.trim() {
        "hand" => Ok(Some(Cycle::Hand)),
        "facing" => Ok(Some(Cycle::Facing)),
        "auto" => Ok(Some(Cycle::Auto)),
        other => Err(bad(c, format!("`cycle` is one of `hand`, `facing` or `auto`, not `{other}`"))),
    }
}

/// Why an opening can't flip `flag`, and what it can flip instead.
pub(super) fn unsupported(name: &str, id: Id, flag: &str, flips: Flips) -> String {
    let can = match flips {
        Flips { hand: true, facing: true } => "`hand` and `facing`",
        Flips { hand: false, facing: true } => "`facing`",
        Flips { hand: true, facing: false } => "`hand`",
        _ => "nothing",
    };
    format!("{name} {id} can't flip `{flag}`: it can flip {can}")
}

/// The flags of an explicitly selected opening after its requested turn.
pub(super) fn turned_opening(o: &Opening, flips: Flips, cycle: Option<Cycle>, hand: Option<bool>, facing: Option<bool>) -> (bool, bool) {
    let (h, f) = (o.flip_hand, o.flip_facing);
    match cycle {
        Some(Cycle::Auto) if flips.hand => (!h, f ^ (h && flips.facing)),
        Some(Cycle::Auto) => (h, f ^ flips.facing),
        Some(Cycle::Hand) => (!h, f ^ h),
        Some(Cycle::Facing) => (h, !f),
        None => (hand.unwrap_or(h), facing.unwrap_or(f)),
    }
}

/// Walls turned round about their location lines: they run the other way, so their exterior sides
/// go to the other side; their doors and windows stay where they are, swinging and hinged as they were.
/// Doors and windows in `ids` are turned over as `hand`, `facing` or `cycle` say.
pub(super) fn flip(s: &mut Session, p: &Value) -> R {
    let c = "flip";
    only(c, p, &["ids", "hand", "facing", "cycle"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let hand = optional_flag(c, p, "hand")?;
    let facing = optional_flag(c, p, "facing")?;
    let cycle = cycle_param(c, p)?;
    if cycle.is_some() && (hand.is_some() || facing.is_some()) {
        return Err(bad(c, "`cycle` turns an opening by its own rule, so it takes neither `hand` nor `facing`"));
    }
    let stair = |id: &Id| matches!(m.elements.get(id), Some(Element::Stair(_) | Element::Ramp(_)));
    let walls: Vec<Id> = ids.iter().copied().filter(|id| m.wall(*id).is_some()).collect();
    let openings: Vec<Id> = ids.iter().copied().filter(|id| m.wall(*id).is_none() && !stair(id)).collect();
    if let Some(id) = openings.iter().find(|id| m.elements.get(**id).is_none_or(|e| m.opening_flips(e).is_none())) {
        let what = m.elements.get(*id).map_or("nothing", Element::category);
        return Err(bad(c, format!("{what} {id} isn't a wall, a stair, a ramp, a door or a window")));
    }
    // What each opening can turn: a flag it doesn't have is refused, and one given without `cycle` needs its own.
    let mut capable: BTreeMap<Id, Flips> = BTreeMap::new();
    for &id in &openings {
        let Some(e) = m.elements.get(id) else { continue };
        let flips = m.opening_flips(e).unwrap_or_default();
        let name = e.category();
        if cycle.is_none() && hand.is_none() && facing.is_none() {
            return Err(bad(c, format!("{name} {id}: give `hand`, `facing` or `cycle` to flip it")));
        }
        if hand.is_some() && !flips.hand {
            return Err(bad(c, unsupported(name, id, "hand", flips)));
        }
        if facing.is_some() && !flips.facing {
            return Err(bad(c, unsupported(name, id, "facing", flips)));
        }
        match cycle {
            Some(Cycle::Hand) if !flips.hand => return Err(bad(c, unsupported(name, id, "hand", flips))),
            Some(Cycle::Facing) if !flips.facing => return Err(bad(c, unsupported(name, id, "facing", flips))),
            _ => {}
        }
        capable.insert(id, flips);
    }
    if ids.is_empty() {
        return Ok(json!({"flipped": [], "states": {}}));
    }
    // A flipped wall's doors and windows turn round with it: a pinned one stops it.
    let guids: BTreeSet<Guid> = walls.iter().map(|id| m.guid(*id)).collect();
    let carried = hosted_openings(m, &guids);
    let mut blocked = ids.clone();
    blocked.extend(&carried);
    refuse_pinned(c, m, &blocked, "flip")?;
    // A stair climbs the other way: from where its top was, down the same runs, to where its foot was.
    let flipped: BTreeMap<Id, Stair> = ids
        .iter()
        .filter_map(|id| match m.elements.get(id) {
            Some(Element::Stair(st)) => Some((*id, stairs::flipped(m, st)?)),
            _ => None,
        })
        .collect();
    let lengths: BTreeMap<Guid, f64> = walls.iter().filter_map(|id| Some((m.guid(*id), (m.wall(*id)?).axis().length()))).collect();
    let opening_guids: BTreeSet<_> = carried.iter().map(|&id| m.guid(id)).collect();
    let mut dimensions = Vec::new();
    let mut chains = Vec::new();
    let mut sides = Vec::new();
    if !walls.is_empty() {
        sides = face_hosted(m, &walls).1;
        let lookup = m.lookup();
        let candidates: BTreeSet<_> = guids.iter().chain(&opening_guids).flat_map(|g| lookup.referrers(g)).collect();
        // The wall's faces and its openings' jambs swap. Centre lines without a particular end stay put.
        let turn_ref = |r: Reference| {
            let face = if guids.contains(&r.id) {
                r.face.flipped()
            } else if opening_guids.contains(&r.id) {
                r.face.mirrored()
            } else {
                return r;
            };
            Reference { face, point: r.point.map(End::other), ..r }
        };
        for id in candidates {
            if let Some(Element::Dimension(d)) = m.elements.get(id)
                && d.refs.iter().any(|&r| turn_ref(r) != r)
            {
                dimensions.push((id, d.refs.iter().copied().map(turn_ref).collect::<Vec<_>>()));
            } else if let Some(Element::Dimension3D(d)) = m.elements.get(id)
                && let Some(anchors) = turned_witnesses(d, turn_ref)
            {
                chains.push((id, anchors));
            }
        }
    }
    let mut states = Map::new();
    let mut turned = Vec::new();
    for &id in openings.iter().chain(carried.iter().filter(|id| !capable.contains_key(id))) {
        let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) else { continue };
        let offset = lengths.get(&o.host).map_or(o.offset, |length| length - o.offset);
        // Explicitly selected openings take their own turn even when their host also flips.
        let (h, f) = if let Some(&flips) = capable.get(&id) {
            let (h, f) = turned_opening(o, flips, cycle, hand, facing);
            states.insert(id.to_string(), json!({"hand": h, "facing": f}));
            (h, f)
        } else {
            (!o.flip_hand, !o.flip_facing)
        };
        if (offset.to_bits(), h, f) != (o.offset.to_bits(), o.flip_hand, o.flip_facing)
            || (o.frame_offset != 0. && lengths.contains_key(&o.host))
        {
            turned.push((id, offset, h, f));
        }
    }
    let m = s.model_mut();
    for (id, st) in flipped {
        if let Some(Element::Stair(old)) = m.elements.get_mut(id) {
            *old = st;
        }
    }
    // A ramp climbs the other way along what was drawn.
    for id in &ids {
        if let Some(Element::Ramp(r)) = m.elements.get_mut(*id) {
            r.flipped = !r.flipped;
        }
    }
    for id in walls {
        if let Some(Element::Wall(w)) = m.elements.get_mut(id) {
            std::mem::swap(&mut w.start, &mut w.end);
            w.arc = -w.arc + 0.0;
            for cut in &mut w.top_cuts {
                cut.rebase(w.start.dist(w.end), true, true);
            }
            for p in &mut w.plan_profile {
                *p = P2(1. - p.0, -p.1);
            }
        }
    }
    for (id, offset, h, f) in turned {
        if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get_mut(id) {
            if lengths.contains_key(&o.host) {
                o.frame_offset = -o.frame_offset;
            }
            (o.offset, o.flip_hand, o.flip_facing) = (offset, h, f);
        }
    }
    for id in sides {
        if let Some(Element::Component(cp)) = m.elements.get_mut(id)
            && let Some(Hosted { host: HostRef::Face { element, face }, uv, .. }) = &mut cp.host
        {
            uv[0] = lengths[element] - uv[0];
            *face = face.other_side();
        }
    }
    for (id, refs) in dimensions {
        if let Some(Element::Dimension(d)) = m.elements.get_mut(id) {
            d.refs = refs;
        }
    }
    for (id, anchors) in chains {
        if let Some(Element::Dimension3D(d)) = m.elements.get_mut(id)
            && let Some(chain) = &mut d.chain
        {
            chain.anchors = anchors;
        }
    }
    Ok(json!({"flipped": ids, "states": states}))
}

pub(super) fn door(s: &mut Session, p: &Value) -> R {
    opening(s, p, true)
}

pub(super) fn window(s: &mut Session, p: &Value) -> R {
    opening(s, p, false)
}

pub(super) fn object_appearance(s: &mut Session, p: &Value, id: Id, level: Option<Id>) -> Result<(), String> {
    // Apply optional appearance through the same validated overrides as the view editor.
    // The placement and its pen / surface are one transaction, including for Co-Work.
    for (field, view_key, fallback) in [("plan_pen", "plan_view", json!(level)), ("model_fill", "model_view", json!("{3D}"))] {
        if let Some(color) = p.get(field).filter(|v| !v.is_null()) {
            let view = p.get(view_key).unwrap_or(&fallback);
            let style = if field == "plan_pen" {
                json!({"projection":{"color":color},"cut":{"color":color}})
            } else {
                json!({"projection":{"fill":color}})
            };
            view_graphics(s, &json!({"view":view,"elements":{id.to_string():style}}))?;
        }
    }
    Ok(())
}

pub(super) fn opening(s: &mut Session, p: &Value, is_door: bool) -> R {
    let o = build_opening(&s.model, p, is_door)?;
    let (host, offset, mark) = (s.model.elements.id(o.host), o.offset, o.mark.clone());
    let id = s.model_mut().insert(if is_door { Element::Door(o) } else { Element::Window(o) });
    let level = host.and_then(|h| s.model.wall(h)).and_then(|w| s.model.elements.id(w.level));
    object_appearance(s, p, id, level)?;
    Ok(json!({"id": id, "host": host, "offset": offset, "mark": mark}))
}

pub(super) fn placement_key(c: &str, m: &Model, p: &Value) -> Result<Option<String>, String> {
    let Some(key) = string(c, p, "object")? else { return Ok(None) };
    Ok(Some(m.library_key(&key)?.map(str::to_owned).unwrap_or(key)))
}

/// The door or window `p` asks for, before it is in the model: what the `door` and `window` commands insert, and what
/// the desktop sketches under the cursor.
pub fn opening_of(m: &Model, p: &Value, is_door: bool) -> Result<Element, String> {
    build_opening(m, p, is_door).map(|o| if is_door { Element::Door(o) } else { Element::Window(o) })
}

pub(super) fn build_opening(m: &Model, p: &Value, is_door: bool) -> Result<Opening, String> {
    let c = if is_door { "door" } else { "window" };
    if p.get("family").is_some() {
        return Err(bad(c, "use `object` for a library opening"));
    }
    let object = placement_key(c, m, p)?;
    if object.is_some() && (p.get("type").is_some() || p.get("params").is_some()) {
        return Err(bad(c, "use `variant` and `values` for a library opening"));
    }
    if object.is_none() && p.get("variant").is_some() {
        return Err(bad(c, "`variant` requires `object`"));
    }
    let params = match p.get(if object.is_some() { "values" } else { "params" }) {
        Some(Value::Object(o)) => o.iter().filter(|(_, v)| !v.is_null()).map(|(k, v)| (k.clone(), v.clone())).collect(),
        v if absent(v) => BTreeMap::new(),
        _ => return Err(bad(c, "expected an object of input values")),
    };
    let requested_level = if absent(p.get("level")) { None } else { Some(level_param(c, m, p, "level")?) };
    let types = if is_door { &m.types.door } else { &m.types.window };
    // A library variant or a system type.
    let (type_name, object_sill) = match &object {
        Some(name) => {
            let kind = if is_door { crate::object::Category::Door } else { crate::object::Category::Window };
            let f = m.objects.get(name).filter(|f| f.category == kind).ok_or_else(|| {
                let names: Vec<&str> = m.objects.iter().filter(|(_, f)| f.category == kind).map(|(n, _)| n.as_str()).collect();
                bad(c, format!("there's no {c} object `{name}` (there are: {})", names.join(", ")))
            })?;
            let type_name = match string(c, p, "variant")? {
                Some(t) => t,
                None => f.types.keys().next().cloned().ok_or_else(|| bad(c, format!("object `{name}` has no variant")))?,
            };
            f.check_input_edits(&type_name, &BTreeMap::new(), &params).map_err(|why| bad(c, why))?;
            let values = f.values(&type_name, &params).map_err(|e| bad(c, e))?;
            let sill = match values.get(crate::object::SILL) {
                Some(crate::object::Val::Number(x)) => Some(*x),
                _ => None,
            };
            (type_name, sill)
        }
        None => (type_param(c, p, m, c)?, None),
    };
    let at = point_opt(c, p, "at")?;
    let (host, along_at) = match id_opt(c, p, "wall")? {
        Some(h) => {
            let w = m.wall(h).ok_or_else(|| bad(c, format!("{h} is not a wall")))?;
            (m.guid(h), at.map_or(w.start.dist(w.end) / 2.0, |a| along(w, a)))
        }
        None if absent(p.get("level")) => {
            let at = at.ok_or_else(|| bad(c, "give `at` [x, y] on a wall, or `wall` with `offset`"))?;
            wall_on_any_level(m, at).ok_or_else(|| opening_host_error(c, m, at, None))?
        }
        None => {
            let at = at.ok_or_else(|| bad(c, "give `at` [x, y] on a wall, or `wall` with `offset`"))?;
            let level = level_param(c, m, p, "level")?;
            wall_at(m, level, at).ok_or_else(|| opening_host_error(c, m, at, Some(level)))?
        }
    };
    let offset = num(c, p, "offset")?.unwrap_or(along_at);
    let default_sill = object_sill.unwrap_or_else(|| match &object {
        Some(_) if is_door => 0.0,
        Some(_) => 900.0,
        None => types.get(&type_name).map_or(0.0, |t| t.sill),
    });
    let sill_anchor = match p.get("sill_anchor") {
        v if absent(v) => None,
        Some(v) if v.is_object() && !absent(v.get("level")) => {
            only(c, v, &["level", "offset"])?;
            let level = level_param(c, m, v, "level")?;
            let offset = num(c, v, "offset")?.ok_or_else(|| bad(c, "sill_anchor requires an offset in mm"))?;
            Some(crate::model::SillAnchor { level, offset })
        }
        _ => return Err(bad(c, "sill_anchor requires a level and an offset in mm")),
    };
    let explicit = num(c, p, "sill")?;
    let sill = explicit.unwrap_or(if is_door { 0.0 } else { default_sill });
    // Files and all geometry keep the sill relative to the host's own base. Only an explicitly requested different
    // level changes the placement datum; same-level raised walls keep their host-relative placement.
    let sill = if let (Some(a), Some(w)) = (sill_anchor, m.wall(host)) {
        let relative = a.relative(m, w);
        if explicit.is_some_and(|s| (relative - s).abs() > 1e-7) {
            return Err(bad(c, "sill must agree with the level and offset of sill_anchor"));
        }
        explicit.unwrap_or(relative)
    } else if let Some(level) = requested_level
        && let Some(w) = m.wall(host)
        && level != w.level
    {
        m.elevation(level) + sill - m.own_base(w)
    } else {
        sill
    };
    let mark = match string(c, p, "mark")? {
        Some(mk) => mk,
        None => next_number(m.elements.values().filter_map(|e| match e {
            Element::Door(o) if is_door => Some(o.mark.as_str()),
            Element::Window(o) if !is_door => Some(o.mark.as_str()),
            _ => None,
        })),
    };
    let o = Opening {
        params,
        object,
        type_name,
        host,
        offset,
        sill,
        sill_anchor,
        mark,
        frame_offset: num(c, p, "frame_offset")?.unwrap_or_default(),
        flip_facing: flag(c, p, "flip_facing")?,
        flip_hand: flag(c, p, "flip_hand")?,
        merge_cut: flag(c, p, "merge_cut")?,
        slanted: flag(c, p, "slanted")?,
        surround: p
            .get("surround")
            .filter(|v| !v.is_null())
            .map(|v| v.as_str().map(str::to_owned))
            .map_or(Ok(None), |v| v.map(Some).ok_or_else(|| bad(c, "`surround` is an opening surround's name, or \"\" for none")))?,
    };
    Ok(o)
}

pub(super) fn floor(s: &mut Session, p: &Value) -> R {
    floor_with_vertices(s, p, false)
}

/// Imported polygon tables already have explicit starts and ends. Snapping
/// consecutive vertices like interactive input would collapse thin finishes.
pub fn floor_with_vertices(s: &mut Session, p: &Value, exact: bool) -> R {
    let c = "floor";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "floor")?;
    let outline = match string(c, p, "outline")? {
        Some(name) => Some(WallFace::parse(&name).ok_or_else(|| {
            let names: Vec<&str> = WallFace::ALL.iter().map(|f| f.named()).collect();
            bad(c, format!("`outline` is one of {}, not `{name}`", names.join(", ")))
        })?),
        None => None,
    };
    let outline_offset = num(c, p, "outline_offset")?.unwrap_or(0.0);
    if outline.is_none() && p.get("outline_offset").is_some_and(|v| !v.is_null()) {
        return Err(bad(c, "`outline_offset` needs `outline`: say which face to offset from"));
    }
    if outline.is_some() && !absent(p.get("boundary")) {
        return Err(bad(c, "give either `boundary` or `outline`, not both"));
    }
    if outline.is_some() && !absent(p.get("sketch")) {
        return Err(bad(c, "give either `sketch` or `outline`, not both"));
    }
    let (mut boundary, openings, sketch) = match sketched(c, p, "openings", &[])? {
        Some((r, lines)) => (r.outer, r.holes, lines),
        None => {
            let (boundary, found) = match absent(p.get("boundary")) {
                true => match outline {
                    Some(face) => floor_outline_faces(m, level, face, outline_offset).map_err(|e| bad(c, e))?,
                    None => floor_outline(m, level)
                        .ok_or_else(|| bad(c, format!("no walls enclose an area on {}; give `boundary`", level_name(m, level))))?,
                },
                false if exact => (points(c, p, "boundary")?, Vec::new()),
                false => (ring(points(c, p, "boundary")?), Vec::new()),
            };
            let openings = if exact { shaped::<Vec<Vec<P2>>>(c, p, "openings", "a list of outlines")? } else { rings(c, p, "openings")? };
            (boundary, openings.unwrap_or(found), Vec::new())
        }
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let arrow = match absent(p.get("arrow")) {
        true => None,
        false => match points(c, p, "arrow")?.as_slice() {
            &[tail, head] => Some([tail, head]),
            _ => return Err(bad(c, "`arrow` is [[x, y], [x, y]]: its tail, then its head")),
        },
    };
    let (offset, slope) = (num(c, p, "offset")?.unwrap_or(0.0), num(c, p, "slope")?.unwrap_or(0.0));
    let structural = flag(c, p, "structural")?;
    // Its openings lie inside it and apart, or the model refuses it.
    let area = m2(geom::area(&boundary) - openings.iter().map(|o| geom::area(o).abs()).sum::<f64>());
    let id = s.model_mut().insert(Element::Floor(Floor {
        home_plan_only: flag(c, p, "home_plan_only")?,
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        openings,
        offset,
        slope,
        arrow,
        structural,
        sketch,
        shape: Default::default(),
        framing: None,
        framing_angle: None,
        contacts: Vec::new(),
        solid_cuts: Vec::new(),
        upward_cuts: Vec::new(),
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
    }));
    let mut reply = json!({"id": id, "area_m2": area});
    if let Some(face) = outline {
        reply["outline"] = json!(face.named());
        reply["outline_offset"] = json!(outline_offset);
    }
    Ok(reply)
}

pub(super) fn ceiling(s: &mut Session, p: &Value) -> R {
    let c = "ceiling";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let type_name = type_param(c, p, m, "ceiling")?;
    let drawn = sketched(c, p, "openings", &[])?;
    let sketch = drawn.as_ref().map(|(_, lines)| lines.clone()).unwrap_or_default();
    let (mut boundary, found) = match (drawn, absent(p.get("boundary")), point_opt(c, p, "point")?) {
        (Some((r, _)), ..) => (r.outer, r.holes),
        (None, false, _) => (ring(points(c, p, "boundary")?), Vec::new()),
        // The room's free floor: what the walls' faces close around the point, and the walls standing
        // inside it, clockwise as a floor's openings are.
        (None, true, Some(at)) => geom::region_at(&m.face_lines(level), at, TOL)
            .map(|r| {
                let holes = r.holes.iter().map(|h| tidy(&h.iter().rev().copied().collect::<Vec<P2>>())).collect();
                (geom::corners(&r.outer).into_iter().map(micron).collect(), holes)
            })
            .ok_or_else(|| bad(c, format!("no walls on {} close around [{}, {}]; give `boundary`", level_name(m, level), at.0, at.1)))?,
        (None, true, None) => return Err(bad(c, "`point` [x, y] in a room, `boundary` [[x, y], …] or `sketch` is required")),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let openings: Vec<Vec<P2>> = rings(c, p, "openings")?.unwrap_or(found);
    let offset = num(c, p, "offset")?.unwrap_or(CEILING_HEIGHT);
    // Its openings lie inside it and apart, or the model refuses it.
    let area = m2(geom::area(&boundary) - openings.iter().map(|o| geom::area(o).abs()).sum::<f64>());
    let id = s.model_mut().insert(Element::Ceiling(Ceiling {
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        openings,
        offset,
        sketch,
    }));
    Ok(json!({"id": id, "area_m2": area}))
}

pub(super) fn shaft(s: &mut Session, p: &Value) -> R {
    let c = "shaft";
    let m = &s.model;
    let level = level_param(c, m, p, "level")?;
    let (mut boundary, openings, sketch) = match sketched(c, p, "openings", &[])? {
        Some((r, lines)) => (r.outer, r.holes, lines),
        None => (ring(points(c, p, "boundary")?), rings(c, p, "openings")?.unwrap_or_default(), Vec::new()),
    };
    if geom::area(&boundary) < 0.0 {
        boundary.reverse();
    }
    let (top_level, height) = top_param(c, m, p, level)?;
    let base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
    let id = s.model_mut().insert(Element::Shaft(Shaft { level, boundary, openings, top_level, height, base_offset, sketch }));
    Ok(json!({"id": id}))
}

pub(super) fn room(s: &mut Session, p: &Value) -> R {
    let c = "room";
    let m = &s.model;
    let point = point_req(c, p, "point")?;
    let level = level_param(c, m, p, "level")?;
    let name = string(c, p, "name")?.unwrap_or_else(|| m.language.word("Room").into());
    let number = match string(c, p, "number")? {
        Some(n) => n,
        None => next_number(m.elements.values().filter_map(|e| match e {
            Element::Room(r) => Some(r.number.as_str()),
            _ => None,
        })),
    };
    let mut r = Room::new(level, point, name, number.clone());
    r.type_name = type_param(c, p, m, "room")?;
    if !m.types.room.contains_key(&r.type_name) {
        let names: Vec<&str> = m.types.room.keys().map(String::as_str).collect();
        return Err(bad(c, format!("there is no room type `{}` (there are: {}); `type` makes one", r.type_name, names.join(", "))));
    }
    r.frozen = flag(c, p, "frozen")?;
    r.base_offset = num(c, p, "base_offset")?.unwrap_or(0.0);
    let limit_offset = num(c, p, "limit_offset")?;
    // Unless told, up to 300 mm under the level above; with none above, not bounded, 2500 mm tall.
    (r.top_level, r.limit_offset) = match (p.get("top_level"), limit_offset) {
        (v, None) if absent(v) => match m.level_above(level) {
            Some(above) => (Some(above), crate::model::ROOM_BELOW_ABOVE),
            None => (None, crate::model::ROOM_LIMIT_OFFSET),
        },
        (v, offset) if absent(v) => (None, offset.unwrap_or(crate::model::ROOM_LIMIT_OFFSET)),
        (_, offset) => (Some(level_param(c, m, p, "top_level")?), offset.unwrap_or(0.0)),
    };
    if let Some(wall) = m.wall_holding(&r, m.room_area) {
        return Err(bad(
            c,
            format!(
                "[{}, {}] lies inside wall {}; place a room in the space between walls, not in a wall",
                point.0,
                point.1,
                m.shown(wall)
            ),
        ));
    }
    // Unbounded, it is placed all the same, as Revit's, with a warning that says why.
    let (area, warning) = match m.room_bound(&r, m.room_area) {
        Ok(region) => (m2(region.area()), None),
        Err(Unbound::NotEnclosed) => (
            0.0,
            Some(format!(
                "[{}, {}] isn't enclosed by walls or room separation lines on {}: the room is placed unbounded, a {} mm square, \
                 until they close round it",
                point.0,
                point.1,
                level_name(m, level),
                crate::model::UNBOUNDED_ROOM
            )),
        ),
        Err(Unbound::Shared(other)) => (
            0.0,
            Some(format!(
                "room {} is already in this space; two rooms can't share one, so this one is placed unbounded: move it, delete \
                 one of them, or part them with a room separation line",
                m.shown(other)
            )),
        ),
    };
    let id = s.model_mut().insert(Element::Room(r));
    let mut out = json!({"id": id, "number": number, "area_m2": area});
    if let Some(w) = warning {
        out["warning"] = json!(w);
    }
    Ok(out)
}
