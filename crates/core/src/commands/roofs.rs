//! Roofs, dormers, sketched boundaries and shape editing.

use super::*;

pub(super) fn roof(s: &mut Session, p: &Value) -> R {
    let c = "roof";
    let m = &s.model;
    let levels = m.levels();
    let level = if absent(p.get("level")) {
        levels.get(1).or(levels.first()).map(|(id, _)| m.guid(*id)).ok_or_else(|| bad(c, "the model has no levels"))?
    } else {
        level_param(c, m, p, "level")?
    };
    let type_name = type_param(c, p, m, "roof")?;
    let extrusion: Option<Extrusion> = shaped(c, p, "extrusion", "{line: [[x,y],[x,y]], profile: [[along, up],…], from?, to}")?;
    let drawn = sketched(c, p, "courtyards", &[])?;
    let lines = drawn.as_ref().map(|(_, lines)| lines.clone()).unwrap_or_default();
    let sketch = unslope(&lines);
    let given = !absent(p.get("boundary")) || drawn.is_some();
    let overhang = num(c, p, "overhang")?.unwrap_or(if given || extrusion.is_some() { 0.0 } else { 500.0 });
    let (boundary, found) = match (drawn, given, &extrusion) {
        (Some((r, _)), ..) => (r.outer, r.holes),
        (None, true, _) => (ring(points(c, p, "boundary")?), Vec::new()),
        (None, false, Some(_)) => (Vec::new(), Vec::new()),
        (None, false, None) => roof_footprint(m, level, overhang).map_err(|e| bad(c, e))?,
    };
    let mut r = Roof {
        imported: None,
        params: Default::default(),
        type_name,
        level,
        boundary,
        courtyards: rings(c, p, "courtyards")?.unwrap_or(found),
        slope: if extrusion.is_some() { 0.0 } else { num(c, p, "slope")?.unwrap_or(30.0) },
        overhang,
        gable: flag(c, p, "gable")?,
        gables: shaped(c, p, "gables", "a list of edge numbers")?.unwrap_or_default(),
        slopes: shaped(c, p, "slopes", "a list of degrees, one for each edge")?.unwrap_or_default(),
        pivot_offsets: shaped(c, p, "pivot_offsets", "a list of distances from the eaves to the bearing lines")?.unwrap_or_default(),
        offset: num(c, p, "offset")?.unwrap_or(0.0),
        openings: rings(c, p, "openings")?.unwrap_or_default(),
        join: id_opt(c, p, "join")?,
        extrusion,
        sketch,
        shape: Default::default(),
        framing: None,
    };
    // Its sketch lines' slopes are its edges', unless it is given `slopes`.
    if absent(p.get("slopes")) {
        r.slopes = slopes_of_edges(&r, &lines, &[]);
    }
    define_roof_slopes(m, &mut r, &lines).map_err(|e| bad(c, e))?;
    // Match sketch slopes before moving the edges: offsets keep their numbers, not their locations.
    // An edited boundary is already the eave outline, so this applies only at creation.
    if given && r.extrusion.is_none() {
        r.boundary = roof_eaves(&r.boundary, overhang)
            .ok_or_else(|| bad(c, format!("`boundary` is too small for an overhang of {overhang} mm; make it less")))?;
        r.courtyards = r
            .courtyards
            .iter()
            .map(|ring| {
                roof_eaves(ring, -overhang)
                    .ok_or_else(|| bad(c, format!("a courtyard is too small for an overhang of {overhang} mm; make it less")))
            })
            .collect::<Result<_, _>>()?;
        if overhang != 0.0 {
            // The input curves describe the wall line, not the eaves. Picking and Edit Boundary must use the actual outline.
            r.sketch.clear();
        }
    }
    let id = s.model_mut().insert(Element::Roof(r));
    Ok(json!({"id": id}))
}

/// `lines` as a roof keeps them: none holds a `slope`, which the roof keeps as its `slopes`.
pub(super) fn unslope(lines: &[SketchLine]) -> Vec<SketchLine> {
    lines.iter().map(|l| SketchLine { slope: None, defines_slope: None, ..l.clone() }).collect()
}

/// Per-line slope definition overrides the existing gable choice, without discarding its pitch.
/// Resolve automatic gables before applying explicit choices so they cannot override the sketch.
pub(super) fn define_roof_slopes(m: &Model, r: &mut Roof, lines: &[SketchLine]) -> Result<(), String> {
    let said: Vec<_> = lines.iter().filter_map(|l| Some((l.points(), l.defines_slope?))).collect();
    if said.is_empty() {
        return Ok(());
    }
    let up = m.roof_uprights(r)?;
    let gables: Vec<usize> = r
        .edges()
        .enumerate()
        .filter_map(|(i, (a, b))| {
            let upright = said.iter().find(|(drawn, _)| sketch::along(drawn, a, b)).map_or(up[i], |(_, defines)| !defines);
            upright.then_some(i)
        })
        .collect();
    if gables.iter().copied().eq(up.iter().enumerate().filter(|(_, u)| **u).map(|(i, _)| i)) {
        return Ok(());
    }
    r.gables = gables;
    r.gable = false;
    Ok(())
}

/// The `slopes` of roof `r`'s footprint edges, as the sketch `lines` that say a `slope` give them: an edge along such a line has
/// its slope, 0 meaning the roof's; any other edge the one it had along an edge of `was` (an edited roof's edges, each with its
/// slope), else 0. Empty when none has a slope, and for a footprint too big to pitch, whose slopes nothing reads.
pub(super) fn slopes_of_edges(r: &Roof, lines: &[SketchLine], was: &[((P2, P2), f64)]) -> Vec<f64> {
    let said: Vec<(Vec<P2>, f64)> = lines.iter().filter_map(|l| Some((l.points(), l.slope?))).collect();
    if r.edges().count() > crate::model::MAX_ROOF_POINTS || (said.is_empty() && was.iter().all(|(_, s)| *s == 0.0)) {
        return Vec::new();
    }
    let within = |(a, b): (P2, P2), (c, d): (P2, P2)| geom::dist_to_segment(c, a, b) <= TOL && geom::dist_to_segment(d, a, b) <= TOL;
    let slopes: Vec<f64> = r
        .edges()
        .map(|e| {
            let own = said.iter().find(|(drawn, _)| sketch::along(drawn, e.0, e.1)).map(|(_, s)| *s);
            own.or_else(|| was.iter().find(|(old, _)| within(*old, e)).map(|(_, s)| *s)).unwrap_or(0.0)
        })
        .collect();
    if slopes.iter().all(|s| *s == 0.0) { Vec::new() } else { slopes }
}

/// A dormer on a roof's slope: its front wall across the slope through `at`, its cheek walls back
/// up the slope until the roof rises to their tops, all standing on the roof; a gable roof over
/// them, running back into the host's and ending where it meets it; the host open inside its walls.
pub(super) fn dormer(s: &mut Session, p: &Value) -> R {
    let c = "dormer";
    let m = &s.model;
    let host = id_opt(c, p, "host")?.ok_or_else(|| bad(c, "`host`, the roof it stands on, is required"))?;
    let hr = match m.elements.get(host) {
        Some(Element::Roof(r)) if r.join.is_none() => r.clone(),
        _ => return Err(bad(c, format!("{host} isn't a roof that joins none"))),
    };
    let at = point_req(c, p, "at")?;
    let (w, height, slope) =
        (num(c, p, "width")?.unwrap_or(1600.0), num(c, p, "height")?.unwrap_or(1200.0), num(c, p, "slope")?.unwrap_or(30.0));
    let type_name = type_param(c, p, m, "wall")?;
    let t = m.types.wall.get(&type_name).map_or(0.0, |wt| wt.thickness);
    if !(w > t + TOL && height > TOL && slope > 0.0 && slope <= MAX_SLOPE) {
        return Err(bad(
            c,
            format!("it needs `width` wider than its walls ({t} mm), some `height`, and `slope` from 0 to {MAX_SLOPE} degrees"),
        ));
    }
    let faces = m.roof_faces(&hr).map_err(|e| bad(c, e))?;
    // Over a slope: inside its outline, and not in a hole in it.
    let over = |loops: &[Vec<P2>], q: P2| loops.iter().filter(|l| geom::contains(l, q)).count() % 2 == 1;
    let (loops, under) = faces
        .into_iter()
        .find(|(loops, _)| over(loops, at))
        .ok_or_else(|| bad(c, format!("[{}, {}] isn't over roof {host}", at.0, at.1)))?;
    let tan_h = under.g.length();
    if tan_h < 1e-6 {
        return Err(bad(c, format!("roof {host} is level at [{}, {}]: a dormer stands on a slope", at.0, at.1)));
    }
    // Up the slope, and across it to the left; the host's top at the front, where the walls stand.
    let (u, n) = (under.g.unit(), under.g.unit().perp());
    let front = under.at(at) + m.roof_rise(&hr, &under);
    let (tan, rise) = (slope.to_radians().tan(), m.types.roof.get(&hr.type_name).map_or(0.0, |rt| rt.thickness) / slope.to_radians().cos());
    let (eave, ridge) = (front + height, front + height + w / 2.0 * tan);
    // How far up the slope the host rises to its walls' tops, and to its roof's ridge, top and underside.
    let (cheek, back) = (height / tan_h, (ridge + rise - front) / tan_h);
    if !over(&loops, at + u * back) {
        return Err(bad(c, format!("it runs back over roof {host}'s ridge; set it lower down the slope, or make it lower or narrower")));
    }
    let level = hr.level;
    let base_offset = front - m.elevation(level);
    let (h, f) = (w / 2.0 + t / 2.0, t / 2.0);
    let boundary = [at - u * f + n * h, at - u * f - n * h, at + u * back - n * h, at + u * back + n * h].map(micron).to_vec();
    let model = s.model_mut();
    let roof = model.insert(Element::Roof(Roof {
        imported: None,
        params: Default::default(),
        type_name: hr.type_name.clone(),
        level,
        boundary,
        courtyards: Vec::new(),
        slope,
        overhang: f,
        gable: false,
        gables: vec![0, 2],
        slopes: Vec::new(),
        pivot_offsets: Vec::new(),
        offset: eave - model.elevation(level),
        openings: Vec::new(),
        join: Some(host),
        extrusion: None,
        sketch: Vec::new(),
        shape: Default::default(),
        framing: None,
    }));
    let roof_guid = model.guid(roof);
    let wall = |start: P2, end: P2| {
        Element::Wall(Wall {
            params: Default::default(),
            type_name: type_name.clone(),
            level,
            start,
            end,
            top_level: None,
            height: ridge - front,
            base_unlinked: false,
            base_offset,
            top_offset: 0.0,
            arc: 0.0,
            location: Location::Centre,
            trim_top: false,
            reference_offset: 0.,
            top_cuts: Vec::new(),
            contacts: Vec::new(),
            solid_cuts: Vec::new(),
            attach_top: Some(roof_guid),
            attach_base: Some(host),
            room_bounding: true,
            room_area: None,
            join: true,
            curtain: None,
            panel_of: None,
            plan_profile: Vec::new(),
            plan_vertex_keys: Vec::new(),
            exterior_edges: None,
            takeoff_order: None,
            opening_depth: None,
            slant: 0.0,
            profile: Vec::new(),
            framing_edits: Vec::new(),
            imported: None,
        })
    };
    let (l, r) = (micron(at + n * (w / 2.0)), micron(at - n * (w / 2.0)));
    let walls = [wall(r, l), wall(l, micron(l + u * cheek)), wall(micron(r + u * cheek), r)].map(|e| model.insert(e));
    // The host open inside its walls, up to where its top meets the dormer's underside.
    let (a, inner) = (w / 2.0 - f, |x: f64| (height + (w / 2.0 - x.abs()) * tan) / tan_h);
    let hole = [(a, f), (a, inner(a)), (0.0, inner(0.0)), (-a, inner(a)), (-a, f)].map(|(x, y)| micron(at + n * x + u * y)).to_vec();
    if let Some(Element::Roof(r)) = model.elements.get_mut(host) {
        r.openings.push(hole);
    }
    let window = match string(c, p, "window")? {
        Some(ty) => Some(opening(s, &json!({"wall": walls[0], "type": ty, "sill": 100}), false)?["id"].clone()),
        None => None,
    };
    Ok(json!({"roof": roof, "walls": walls, "window": window}))
}

/// A sketch line as a command takes it: `[[x,y],[x,y]]` straight, `[[x,y],[x,y],[x,y]]` an arc from the first to the
/// second through the third, or `{start, end, through?, id?}`, `id` one of the sketch's lines it keeps.
#[derive(serde::Deserialize)]
#[serde(untagged)]
pub(super) enum Given {
    Line([P2; 2]),
    Arc([P2; 3]),
    Full(Box<sketch::RawSketchLine>),
}

pub(super) const SKETCH_SHAPE: &str = "a list of lines, each [[x,y],[x,y]], an arc [[x,y],[x,y],[x,y]] (its ends, then a point it passes \
     through) or an object: `id?` and a curve's fields, `start` and `end` (with `arc` degrees or a `through` point), \
     `points` (with `arcs` and `closed`), `centre` and `radius`, `centre` and `radii` (with `angle` and `span`), `control` \
     (with `knots`), or `fit` (with `start_tangent` and `end_tangent`)";

/// The lines given under `key`, a line given an `id` keeping that of the line of `old` (the sketch being edited) it names.
pub(super) fn sketch_param(c: &str, p: &Value, key: &str, old: &[SketchLine]) -> Result<Option<Vec<SketchLine>>, String> {
    let Some(given) = shaped::<Vec<Given>>(c, p, key, SKETCH_SHAPE)? else { return Ok(None) };
    given
        .into_iter()
        .enumerate()
        .map(|(i, g)| match g {
            Given::Line([a, b]) => Ok(SketchLine::new(a, b)),
            Given::Arc([a, b, t]) => Ok(SketchLine::arc(a, b, t)),
            Given::Full(k) => {
                let curve = k.fields().curve().map_err(|e| bad(c, format!("`{key}` line {i}: {e}")))?;
                let mut l = SketchLine {
                    style: k.style.clone(),
                    invisible: k.invisible,
                    slope: k.slope,
                    defines_slope: k.defines_slope,
                    ..SketchLine::from(curve)
                };
                if k.id != 0 {
                    let id = k.id;
                    let was = old.iter().find(|o| o.id == id).ok_or_else(|| {
                        bad(c, format!("`{key}` line {i}: {id} isn't a line of this sketch; leave `id` out for a new one"))
                    })?;
                    (l.id, l.guid) = (was.id, was.guid);
                    // Sent back by its id, it keeps the style and the invisibility it had, unless it is given them again.
                    l.style = l.style.or_else(|| was.style.clone());
                    if p.get(key).and_then(|v| v.get(i)).is_none_or(|o| o.get("invisible").is_none()) {
                        l.invisible = was.invisible;
                    }
                }
                Ok(l)
            }
        })
        .collect::<Result<Vec<_>, _>>()
        .map(Some)
}

/// `sketch`: lines drawn in any order, solved into one outline (counter-clockwise) and its holes (clockwise), as
/// `sketch.rs` solves them, and the lines, to keep; None when it isn't given. Given with `boundary` or `holes` (the key the
/// element's holes go by), it's refused. A line given an `id` keeps that of the line of `old` it names.
pub(crate) fn sketched(c: &str, p: &Value, holes: &str, old: &[SketchLine]) -> Result<Option<(geom::Region, Vec<SketchLine>)>, String> {
    let Some(lines) = sketch_param(c, p, "sketch", old)? else { return Ok(None) };
    if ["boundary", holes].iter().any(|k| !k.is_empty() && !absent(p.get(*k))) {
        return Err(bad(c, format!("give the outline as `sketch` or `boundary` (with `{holes}`), not both")));
    }
    match sketch::solve_one(&lines) {
        Ok(r) => Ok(Some((r, lines))),
        Err(e) => Err(bad(c, format!("the sketch isn't one outline: {}", sketch::say(&e, &sketch::namer(&lines))))),
    }
}

/// A ring given as points (a boundary, an opening), any point repeating the one before it (or at its end, the first) left
/// out, and the points a millimetre from the one before, so a click twice on a corner is one. Whether it is simple, no edge
/// across another or along it, [`Model::check_edits`] says after the command (`modify` is held to it too); fewer than
/// three points, or no area, [`Model::check`] refuses.
pub(crate) fn ring(given: Vec<P2>) -> Vec<P2> {
    let mut r: Vec<P2> = Vec::with_capacity(given.len());
    for q in given {
        if r.last().is_none_or(|l| l.dist(q) > TOL) {
            r.push(q);
        }
    }
    while r.len() > 1 && r.first().zip(r.last()).is_some_and(|(a, b)| a.dist(*b) <= TOL) {
        r.pop();
    }
    r
}

/// Rings given under `key` (a floor's openings, a roof's courtyards), each cleaned as [`ring`] cleans one.
pub(super) fn rings(c: &str, p: &Value, key: &str) -> Result<Option<Vec<Vec<P2>>>, String> {
    let Some(given) = shaped::<Vec<Vec<P2>>>(c, p, key, "a list of outlines [[[x,y],…],…]")? else { return Ok(None) };
    Ok(Some(given.into_iter().map(ring).collect()))
}

pub(super) fn sketch_lines(s: &mut Session, p: &Value) -> R {
    let c = "sketch";
    if let Some(wall) = p.get("wall").filter(|v| !v.is_null()) {
        let m = &s.model;
        let id = element_id(c, m, wall)?;
        let w = m.wall(id).ok_or_else(|| bad(c, format!("element {id} is not a wall")))?;
        let name = string(c, p, "face")?.ok_or_else(|| bad(c, "`face` is required with `wall`"))?;
        let mut face = WallFace::parse(&name).ok_or_else(|| {
            let names: Vec<&str> = WallFace::ALL.iter().map(|f| f.named()).collect();
            bad(c, format!("`face` is one of {}, not `{name}`", names.join(", ")))
        })?;
        let offset = num(c, p, "offset")?.unwrap_or(0.0);
        if !offset.is_finite() {
            return Err(bad(c, "`offset` must be a finite length"));
        }
        if face.is_core() && walls::core_faces(m, w).is_none() {
            face = face.with_core(false);
        }
        let line = walls::face_line(m, id, face, offset).ok_or_else(|| bad(c, format!("wall {id} has no line on {}", face.named())))?;
        let line = serde_json::to_value(crate::curves::Fields::of(&line)).unwrap_or_default();
        return Ok(json!({"wall": id, "face": face.named(), "offset": offset, "line": line}));
    }
    let lines = sketch_param(c, p, "lines", &[])?.ok_or_else(|| bad(c, "`lines` [[[x,y],[x,y]],…] is required"))?;
    let profile = sketch::solve(&lines)
        .map_err(|e| bad(c, format!("the lines don't make closed loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
    let regions: Vec<Value> =
        profile.regions.iter().map(|r| json!({"outline": r.outer, "holes": r.holes, "area_m2": m2(r.area())})).collect();
    Ok(json!({"regions": regions, "area_m2": m2(profile.area())}))
}

/// An element's sketch: the one it keeps, while that still draws its outline and holes; else their edges, as new lines.
pub(super) fn boundary_now(m: &Model, e: &Element) -> Option<Vec<SketchLine>> {
    let (outline, holes) = match e {
        Element::Floor(f) => (f.boundary.clone(), f.openings.clone()),
        Element::Ceiling(x) => (x.boundary.clone(), x.openings.clone()),
        Element::Roof(r) if r.extrusion.is_none() => (r.boundary.clone(), r.courtyards.clone()),
        Element::Shaft(sh) => (sh.boundary.clone(), sh.openings.clone()),
        _ => return None,
    };
    let kept = e.sketch().filter(|ls| sketch::draws(ls, &outline, &holes)).cloned();
    let mut lines = kept.unwrap_or_else(|| sketch::lines_of(&outline, &holes));
    // A roof's lines say the slope their edges share, when they have one of their own.
    if let Element::Roof(r) = e
        && r.edges().count() <= crate::model::MAX_ROOF_POINTS
    {
        let up = m.roof_uprights(r).ok()?;
        for l in &mut lines {
            let drawn = l.points();
            let defines: Vec<bool> =
                r.edges().enumerate().filter(|(_, (a, b))| sketch::along(&drawn, *a, *b)).map(|(i, _)| !up[i]).collect();
            l.defines_slope = defines.first().copied().filter(|first| defines.iter().all(|d| d == first));
            let mine: Vec<f64> = r
                .edges()
                .enumerate()
                .filter(|(_, (a, b))| sketch::along(&drawn, *a, *b))
                .map(|(i, _)| r.slopes.get(i).copied().unwrap_or(0.0))
                .collect();
            if !r.slopes.is_empty() {
                l.slope = mine.first().copied().filter(|first| mine.iter().all(|s| s == first));
            }
        }
    }
    Some(lines)
}

/// Revit's Edit Boundary: an element's outline and its holes redrawn as one sketch.
pub(super) fn edit_boundary(s: &mut Session, p: &Value) -> R {
    let c = "edit_boundary";
    if !absent(p.get("outline")) || !absent(p.get("outline_offset")) {
        return Err(bad(c, "`outline` and `outline_offset` are for `floor`, not `edit_boundary`: give the lines in `sketch`"));
    }
    let m = &s.model;
    let id = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the floor, ceiling, roof or shaft to edit, is required"))?;
    let e = m.elements.get(id).cloned().ok_or_else(|| bad(c, format!("no element {id}")))?;
    if let Some(lid) = m.elements.id(id) {
        refuse_pinned(c, m, &[lid], "change")?;
    }
    if let Element::Roof(Roof { extrusion: Some(_), .. }) = e {
        return Err(bad(c, format!("{id} is an extrusion roof: change its profile, `modify` its `extrusion`")));
    }
    if let Element::Shell(sh) = &e {
        let now = sh.plan_lines(m);
        let Some(lines) = sketch_param(c, p, "sketch", &now)? else { return Ok(json!({"id": id, "sketch": now})) };
        let new = sh.with_plan(m, &lines).map_err(|e| bad(c, e))?;
        let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
        new.check(&m.shown(id).to_string(), m.shell_thickness(&new))?;
        s.model_mut().elements.insert(id, Element::Shell(new.clone()));
        let mut said = shell_measured(&s.model, &new);
        said.insert("id".into(), json!(id));
        return Ok(Value::Object(said));
    }
    // A filled region is its sketch, any number of outlines.
    if let Element::FilledRegion(r) = e {
        let Some(lines) = sketch_param(c, p, "sketch", &r.sketch)? else { return Ok(json!({"id": id, "sketch": r.sketch})) };
        let profile = sketch::solve(&lines)
            .map_err(|e| bad(c, format!("the sketch doesn't close into loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
        let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
        s.model_mut().elements.insert(id, Element::FilledRegion(FilledRegion { sketch: lines, ..r }));
        return Ok(json!({"id": id, "area_m2": m2(profile.area())}));
    }
    // A scope box is a rectangle, so that the sections on it stand square to its faces: it has no sketch.
    if let Element::ScopeBox(_) = &e {
        return Err(bad(
            c,
            format!("{id} is a scope box, a rectangle with no sketch: move its edges (`scope_box_edge`, or Align), or move or turn it"),
        ));
    }
    // A framing system's contour, drawn with the same sketch as a floor's; its simple polygon is its own outline, with holes.
    if let Element::FramingSystem(sys) = &e {
        // The same contour a plan draws: the box its grips last gave it wins over the outline those grips replaced, so
        // Edit Boundary opens where the person moved it, not where it was before.
        let now = sys
            .envelope
            .map(|[lo, hi]| {
                let ring = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])];
                sketch::lines_of(&ring, &[])
            })
            .or_else(|| sys.outline.as_ref().map(|o| sketch::lines_of(o, &sys.holes)))
            .or_else(|| {
                m.framing_system_box(sys).map(|(lo, hi)| {
                    let ring = [P2(lo[0], lo[1]), P2(hi[0], lo[1]), P2(hi[0], hi[1]), P2(lo[0], hi[1])];
                    sketch::lines_of(&ring, &[])
                })
            })
            .unwrap_or_default();
        let Some((r, _lines)) = sketched(c, p, "", &now)? else { return Ok(json!({"id": id, "sketch": now})) };
        let mut new = sys.clone();
        new.outline = Some(r.outer.clone());
        new.holes = r.holes.clone();
        new.envelope = None;
        let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
        s.model_mut().elements.insert(id, Element::FramingSystem(new));
        // Its own members follow the contour just drawn, as they do when its grips move it.
        let generated = regenerate_auto(s, id, false);
        let mut out = json!({"id": id, "area_m2": m2(r.area())});
        if let Some(generated) = generated {
            out["generated"] = generated;
        }
        return Ok(out);
    }
    let now = boundary_now(m, &e)
        .ok_or_else(|| bad(c, format!("{id} isn't a floor, a ceiling, a roof's footprint, a shaft, a shell or a filled region")))?;
    if !absent(p.get("sketch"))
        && let Some((room, part)) = m.finish_of(id)
    {
        let at = m.elements.id(id).unwrap_or_default();
        return Err(bad(c, connected(m, at, part, room, "its outline is the room's boundary at the walls' faces")));
    }
    let Some((r, lines)) = sketched(c, p, "", &now)? else {
        return Ok(json!({"id": id, "sketch": now}));
    };
    let area = m2(r.area());
    let mut said = serde_json::Map::new();
    let e = match e {
        Element::Floor(f) => {
            let shape;
            (shape, said) = shape_within(m, &f, &r.outer, &r.holes);
            Element::Floor(Floor { boundary: r.outer, openings: r.holes, sketch: lines, shape, ..f })
        }
        Element::Ceiling(x) => Element::Ceiling(Ceiling { boundary: r.outer, openings: r.holes, sketch: lines, ..x }),
        Element::Shaft(sh) => Element::Shaft(Shaft { boundary: r.outer, openings: r.holes, sketch: lines, ..sh }),
        Element::Roof(old) => {
            let mut new = Roof { boundary: r.outer, courtyards: r.holes, gables: Vec::new(), sketch: unslope(&lines), ..old.clone() };
            // A slope stays with its edge too, where the edge stays or is cut in two; the lines may say it instead.
            let was: Vec<((P2, P2), f64)> = old.edges().enumerate().map(|(i, e)| (e, old.slopes.get(i).copied().unwrap_or(0.0))).collect();
            new.slopes = slopes_of_edges(&new, &lines, &was);
            if !old.pivot_offsets.is_empty() {
                let offsets: Vec<_> = old.edges().zip(old.pivot_offsets.iter().copied()).collect();
                new.pivot_offsets = slopes_of_edges(&new, &[], &offsets);
            }
            // A flat one's shape keeps what stays on its top, as a floor's does.
            let holes: Vec<Vec<P2>> = new.courtyards.iter().chain(&new.openings).cloned().collect();
            (new.shape, said) = shape_within(m, &m.roof_as_floor(&old), &new.boundary, &holes);
            // A gable stays where its edge does, either way round.
            let same =
                |(a, b): (P2, P2), (c, d): (P2, P2)| (a.dist(c) <= TOL && b.dist(d) <= TOL) || (a.dist(d) <= TOL && b.dist(c) <= TOL);
            let kept: Vec<(P2, P2)> = old.edges().enumerate().filter(|(i, _)| old.gables.contains(i)).map(|(_, e)| e).collect();
            new.gables = new.edges().enumerate().filter(|(_, e)| kept.iter().any(|k| same(*k, *e))).map(|(i, _)| i).collect();
            define_roof_slopes(m, &mut new, &lines).map_err(|e| bad(c, e))?;
            Element::Roof(new)
        }
        _ => return Err(bad(c, format!("{id} isn't a floor, a ceiling, a roof's footprint or a shaft"))),
    };
    let id = m.elements.id(id).ok_or_else(|| bad(c, "no such element"))?;
    s.model_mut().elements.insert(id, e);
    let mut reply = json!({"id": id, "area_m2": area});
    if let Some(o) = reply.as_object_mut() {
        o.extend(said);
    }
    Ok(reply)
}

/// What of a floor's (or a flat roof's, seen as one) shape a new outline and openings keep, so its top round them stays
/// as it was: the points inside the outline (or on it) and in no opening; each split line cut where it leaves the outline
/// or enters an opening, the pieces inside kept; and at each end of a piece, and each new corner of the outline or an
/// opening, a point at the height the top had there, unless one is there or it was 0. And what changed, as `dropped`
/// (`{points: [[x, y], …], lines: [[[x, y], [x, y]], …]}`, what went), `cut` (the lines cut) and `added` (the points made).
pub(crate) fn shape_within(
    m: &Model,
    old: &Floor,
    outline: &[P2],
    holes: &[Vec<P2>],
) -> (crate::model::Shape, serde_json::Map<String, Value>) {
    let sh = &old.shape;
    let mut said = serde_json::Map::new();
    if sh.is_empty() {
        return (sh.clone(), said);
    }
    let was = |q: P2| (m.shape_height(old, q) * 1000.0).round() / 1000.0;
    let near = |r: &[P2], q: P2| geom::ring_edges(r).any(|(a, b)| geom::dist_to_segment(q, a, b) <= TOL);
    let inside = |q: P2| (geom::contains(outline, q) || near(outline, q)) && !holes.iter().any(|h| geom::contains(h, q) && !near(h, q));
    let (mut points, gone_points): (Vec<_>, Vec<_>) = sh.points.iter().cloned().partition(|x| inside(x.at));
    let corners: Vec<P2> = outline.iter().chain(holes.iter().flatten()).copied().collect();
    let old_corners: Vec<P2> = old.boundary.iter().chain(old.openings.iter().flatten()).copied().collect();
    let edges: Vec<(P2, P2)> = std::iter::once(outline).chain(holes.iter().map(Vec::as_slice)).flat_map(geom::ring_edges).collect();
    let mut added: Vec<P2> = Vec::new();
    // A point at `q` at the height the top had there, unless one is there, it's a corner the top already meets, or it was 0.
    let mut keep_height = |points: &mut Vec<crate::model::ShapePoint>, q: P2, corner_ok: bool| {
        let known = points.iter().any(|x| x.at.dist(q) <= TOL) || (corner_ok && corners.iter().any(|c| c.dist(q) <= TOL));
        let z = was(q);
        if !known && z.abs() > 0.01 {
            points.push(crate::model::ShapePoint { at: q, z, ..Default::default() });
            added.push(q);
        }
    };
    // Each new corner where the top wasn't at 0.
    for &c in &corners {
        if !old_corners.iter().any(|o| o.dist(c) <= TOL) {
            keep_height(&mut points, c, false);
        }
    }
    let (mut lines, mut gone_lines, mut cut) = (Vec::new(), Vec::new(), Vec::new());
    for l in &sh.lines {
        // Where it crosses an edge, or passes a corner: the pieces between, those inside kept.
        let mut ts = vec![0.0, 1.0];
        ts.extend(edges.iter().filter_map(|&(a, b)| geom::crossing(l.a, l.b, a, b)));
        ts.extend(corners.iter().filter(|c| geom::dist_to_segment(**c, l.a, l.b) <= TOL).map(|c| geom::param_on_segment(*c, l.a, l.b)));
        ts.sort_by(f64::total_cmp);
        ts.dedup_by(|a, b| (*a - *b).abs() < 1e-9);
        let at = |t: f64| l.a + (l.b - l.a) * t;
        let mut pieces: Vec<(f64, f64)> = Vec::new();
        for w in ts.windows(2) {
            if let [t0, t1] = *w
                && inside(at((t0 + t1) / 2.0))
            {
                match pieces.last_mut() {
                    Some(last) if (last.1 - t0).abs() < 1e-9 => last.1 = t1,
                    _ => pieces.push((t0, t1)),
                }
            }
        }
        let pieces: Vec<(P2, P2)> = pieces.into_iter().map(|(t0, t1)| (at(t0), at(t1))).filter(|(a, b)| a.dist(*b) > TOL).collect();
        match pieces.as_slice() {
            [] => gone_lines.push(l.clone()),
            [(a, b)] if a.dist(l.a) <= TOL && b.dist(l.b) <= TOL => lines.push(l.clone()),
            _ => {
                cut.push([l.a, l.b]);
                lines.extend(pieces.iter().map(|&(a, b)| crate::model::SplitLine { a, b, ..Default::default() }));
            }
        }
    }
    // Each end of a line kept a point or a corner, at the height the top had there.
    for end in lines.iter().flat_map(|l| [l.a, l.b]).collect::<Vec<_>>() {
        keep_height(&mut points, end, true);
    }
    if !gone_points.is_empty() || !gone_lines.is_empty() {
        said.insert(
            "dropped".into(),
            json!({
                "points": gone_points.iter().map(|x| x.at).collect::<Vec<_>>(),
                "lines": gone_lines.iter().map(|l| [l.a, l.b]).collect::<Vec<_>>(),
            }),
        );
    }
    if !cut.is_empty() {
        said.insert("cut".into(), json!(cut));
    }
    if !added.is_empty() {
        said.insert("added".into(), json!(added));
    }
    (crate::model::Shape { points, lines }, said)
}

/// A shape's point as a command takes it; `id` keeps the point it names, and a `guid` sent back with it is let be.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct PointIn {
    #[serde(default)]
    pub(super) id: Option<Id>,
    #[serde(default, rename = "guid")]
    pub(super) _guid: Option<Guid>,
    pub(super) at: P2,
    #[serde(default)]
    pub(super) z: Option<f64>,
}

/// A split line as a command takes it.
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct LineIn {
    #[serde(default)]
    pub(super) id: Option<Id>,
    #[serde(default, rename = "guid")]
    pub(super) _guid: Option<Guid>,
    pub(super) a: P2,
    pub(super) b: P2,
}

/// The floor or flat roof `id` names, by its id, with params that are only `keys`: as shape editing sees it
/// (`Model::shapeable`), a roof's top as a floor's.
pub(super) fn shaped_floor(c: &str, s: &Session, p: &Value, keys: &[&str]) -> Result<(Id, Floor), String> {
    if let Some(key) = p.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        return Err(bad(c, format!("unknown parameter `{key}`")));
    }
    let m = &s.model;
    let key = id_opt(c, p, "id")?.ok_or_else(|| bad(c, "`id`, the floor, flat roof or toposolid to shape, is required"))?;
    let id = m.elements.id(key).ok_or_else(|| bad(c, format!("no element {key}")))?;
    m.shapeable(id).map(|f| (id, f)).map_err(|e| bad(c, format!("{id}: {e}")))
}

/// Element `id`'s shape given anew: a floor's or a roof's.
pub(super) fn put_shape(s: &mut Session, id: Id, shape: crate::model::Shape) {
    if let Some(sh) = s.model_mut().elements.get_mut(id).and_then(Element::shape_mut) {
        *sh = shape;
    }
}

/// A height as a command takes it, mm: `z`, finite and in range.
pub(super) fn height(c: &str, z: f64) -> Result<f64, String> {
    (z.is_finite() && z.abs() <= MAX_COORD).then_some(z).ok_or_else(|| bad(c, format!("`z` must be a number in mm, got {z}")))
}

/// Each end of `lines` that is none of `points` and no corner of `f`'s outline or openings, made a point at the height
/// `f`'s top has there with `points` and no lines.
pub(super) fn loose_ends(m: &Model, f: &Floor, points: &mut Vec<crate::model::ShapePoint>, lines: &[crate::model::SplitLine]) {
    let corners: Vec<P2> = f.boundary.iter().chain(f.openings.iter().flatten()).copied().collect();
    let base = Floor { shape: crate::model::Shape { points: points.clone(), lines: Vec::new() }, ..f.clone() };
    for end in lines.iter().flat_map(|l| [l.a, l.b]) {
        let known = |q: &P2| q.dist(end) <= TOL;
        if !points.iter().any(|x| known(&x.at)) && !corners.iter().any(known) {
            points.push(crate::model::ShapePoint { at: end, z: m.shape_height(&base, end), ..Default::default() });
        }
    }
}

/// What `edit_shape` says of a floor's shape: its points and split lines, its corners at their heights, how many planes
/// its top is, and its lowest and highest.
pub(super) fn shape_reply(m: &Model, id: Id, f: &Floor) -> Value {
    let points: Vec<Value> = f.shape.points.iter().map(|x| json!({"id": x.id, "at": x.at, "z": x.z})).collect();
    let lines: Vec<Value> = f.shape.lines.iter().map(|l| json!({"id": l.id, "a": l.a, "b": l.b})).collect();
    let corners: Vec<Value> =
        f.boundary.iter().chain(f.openings.iter().flatten()).map(|q| json!({"at": q, "z": hundredth(m.shape_height(f, *q))})).collect();
    json!({"id": id, "points": points, "lines": lines, "corners": corners, "faces": shape_faces(m, f), "top": top_range(m, f)})
}

/// How many planes a floor's top is.
pub(super) fn shape_faces(m: &Model, f: &Floor) -> usize {
    if f.shape.is_empty() { 1 } else { m.shape_planes(f).map_or(1, |planes| planes.len()) }
}

/// The established tools' shape editing, all at once: a floor's points and split lines given anew, as `edit_boundary`
/// gives an outline. Asked with neither, says what the shape is.
pub(super) fn edit_shape(s: &mut Session, p: &Value) -> R {
    let c = "edit_shape";
    let (id, f) = shaped_floor(c, s, p, &["id", "points", "lines", "absolute"])?;
    let m = &s.model;
    if absent(p.get("points")) && absent(p.get("lines")) {
        return Ok(shape_reply(m, id, &f));
    }
    let absolute = flag(c, p, "absolute")?;
    let given: Vec<PointIn> = shaped(c, p, "points", "a list of {at: [x, y], z, id?}")?.unwrap_or_default();
    let lines_in: Vec<LineIn> = shaped(c, p, "lines", "a list of {a: [x, y], b: [x, y], id?}")?.unwrap_or_default();
    let top = m.floor_top(&f);
    let old = &f.shape;
    let mut points = Vec::with_capacity(given.len());
    for x in given {
        let z = height(c, x.z.ok_or_else(|| bad(c, format!("the point at {:?} needs its height `z`", x.at)))?)?;
        let was = x.id.and_then(|i| old.points.iter().find(|o| o.id == i));
        let (pid, guid) = was.map_or((0, Guid::default()), |o| (o.id, o.guid));
        points.push(crate::model::ShapePoint { id: pid, guid, at: x.at, z: if absolute { z - top.at(x.at) } else { z } });
    }
    let lines: Vec<crate::model::SplitLine> = lines_in
        .into_iter()
        .map(|l| {
            let was = l.id.and_then(|i| old.lines.iter().find(|o| o.id == i));
            let (lid, guid) = was.map_or((0, Guid::default()), |o| (o.id, o.guid));
            crate::model::SplitLine { id: lid, guid, a: l.a, b: l.b }
        })
        .collect();
    loose_ends(m, &f, &mut points, &lines);
    let f = Floor { shape: crate::model::Shape { points, lines }, ..f };
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Add Point: a point on a floor's top at `at`, `z` mm above where the top would be without its shape (with `absolute`,
/// at that elevation); with no `z`, at the height the top has there now. Within a millimetre of a point it has, that one.
pub(super) fn add_point(s: &mut Session, p: &Value) -> R {
    let c = "add_point";
    let (id, mut f) = shaped_floor(c, s, p, &["id", "at", "z", "absolute", "offset"])?;
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let z = match (num(c, p, "z")?, num(c, p, "offset")?) {
        (Some(_), Some(_)) => return Err(bad(c, "give `z` or `offset`, not both")),
        (None, Some(by)) => m.shape_height(&f, at) + by,
        (Some(z), None) if flag(c, p, "absolute")? => z - m.floor_top(&f).at(at),
        (Some(z), None) => z,
        (None, None) => m.shape_height(&f, at),
    };
    match f.shape.points.iter_mut().find(|x| x.at.dist(at) <= TOL) {
        Some(x) => x.z = z,
        None => f.shape.points.push(crate::model::ShapePoint { at, z, ..Default::default() }),
    }
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Add Split Line: a line from `a` to `b` a floor's top folds along; an end that is no point of its and no corner becomes
/// a point, at the height the top has there now.
pub(super) fn add_split_line(s: &mut Session, p: &Value) -> R {
    let c = "add_split_line";
    let (id, mut f) = shaped_floor(c, s, p, &["id", "a", "b"])?;
    let m = &s.model;
    let line = crate::model::SplitLine { a: point_req(c, p, "a")?, b: point_req(c, p, "b")?, ..Default::default() };
    let mut points = f.shape.points.clone();
    loose_ends(m, &f, &mut points, std::slice::from_ref(&line));
    f.shape.points = points;
    f.shape.lines.push(line);
    let reply = json!({"id": id, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Falls: a floor's or flat roof's shape worked out from its drains and the least fall (`falls::falls`), given anew.
pub(super) fn falls(s: &mut Session, p: &Value) -> R {
    let c = "falls";
    let (id, f) = shaped_floor(c, s, p, &["id", "drains", "fall", "ridges"])?;
    let drains = points(c, p, "drains")?;
    let fall = num(c, p, "fall")?.ok_or_else(|| bad(c, "`fall`, the least fall in %, is required"))?;
    let ridges: Vec<[P2; 2]> = shaped(c, p, "ridges", "a list of lines [[x, y], [x, y]]")?.unwrap_or_default();
    if let Some(q) = ridges.iter().flatten().find(|q| !(q.0.is_finite() && q.1.is_finite() && q.0.abs().max(q.1.abs()) <= MAX_COORD)) {
        return Err(bad(c, format!("a ridge's end {q:?} is not a point in mm")));
    }
    let ridges: Vec<(P2, P2)> = ridges.into_iter().map(|[a, b]| (a, b)).collect();
    let out = crate::falls::falls(&f.boundary, &f.openings, &drains, fall, &ridges).map_err(|e| bad(c, e))?;
    let points: Vec<crate::model::ShapePoint> =
        out.drains.iter().chain(&out.points).map(|&(at, z)| crate::model::ShapePoint { at, z, ..Default::default() }).collect();
    let lines = out.lines.iter().map(|&(a, b)| crate::model::SplitLine { a, b, ..Default::default() }).collect();
    let f = Floor { shape: crate::model::Shape { points, lines }, ..f };
    let m = &s.model;
    // Every plane at least as steep as asked, its lowest corner a drain or an opening's corner a valley runs on from.
    let planes = m.shape_planes(&f).map_err(|e| bad(c, format!("the falls don't fold into planes: {e}")))?;
    let low = |q: P2| out.drains.iter().chain(&out.points).any(|(r, z)| r.dist(q) <= TOL && *z < 0.0);
    for (loops, plane) in &planes {
        let ring = loops.first().map(Vec::as_slice).unwrap_or_default();
        let steep = plane.g.length() * 100.0 >= fall - 1e-6;
        let lowest = ring.iter().copied().min_by(|a, b| plane.at(*a).total_cmp(&plane.at(*b)));
        if !steep || !lowest.is_some_and(low) {
            let q = geom::centroid(ring);
            return Err(bad(
                c,
                format!(
                    "round ({:.0}, {:.0}) the top can't fall {fall} % to a drain: add a drain there, or a ridge to part it off",
                    q.0, q.1
                ),
            ));
        }
    }
    let drains: Vec<Value> = out.drains.iter().map(|(at, z)| json!({"at": at, "z": z})).collect();
    let reply = json!({"id": id, "drains": drains, "faces": shape_faces(m, &f), "top": top_range(m, &f)});
    put_shape(s, id, f.shape);
    Ok(reply)
}

/// Reset Shape: a floor's points and split lines all taken off; it's flat at its offset again.
pub(super) fn reset_shape(s: &mut Session, p: &Value) -> R {
    let c = "reset_shape";
    let (id, mut f) = shaped_floor(c, s, p, &["id"])?;
    f.shape = Default::default();
    put_shape(s, id, f.shape);
    Ok(json!({"id": id}))
}

/// `key` as JSON shaped like `T` (a list of at most `MAX_POINTS`), or none.
pub(super) fn shaped<T: serde::de::DeserializeOwned>(c: &str, p: &Value, key: &str, shape: &str) -> Result<Option<T>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(v) if v.as_array().is_none_or(|a| a.len() <= MAX_POINTS) => {
            serde_json::from_value(v.clone()).map(Some).map_err(|e| bad(c, format!("`{key}` is {shape}: {e}")))
        }
        Some(_) => Err(bad(c, format!("`{key}` lists more than {MAX_POINTS}"))),
        None => Ok(None),
    }
}

/// The footprint `roof` gives a roof on `level` by default, over the walls of the level below: their
/// outline, `overhang` mm past their outer faces, counter-clockwise; and its courtyards, the ones
/// `floor_outline` finds in those walls, `overhang` mm past their faces into each, clockwise; each
/// ring from its south-west corner. Over a courtyard too small to stay open past the overhang, the
/// roof runs on, as it does over rooms.
pub fn roof_footprint(m: &Model, level: impl Key, overhang: f64) -> Result<(Vec<P2>, Vec<Vec<P2>>), String> {
    let below = m.levels().into_iter().rev().find(|(_, l)| l.elevation < m.elevation(level) - TOL).map(|(id, _)| id);
    let below = below.ok_or_else(|| format!("{} has no level below to roof over; give `boundary`", level_name(m, level)))?;
    let (outline, loops) =
        floor_outline(m, below).ok_or_else(|| format!("no walls enclose an area on {}; give `boundary`", level_name(m, below)))?;
    // ponytail: the thickest wall on the level sets where the faces are; per edge if outlines mix wall types.
    let face = m
        .elements
        .values()
        .filter_map(|e| match e {
            Element::Wall(w) if m.cut_by(w, below) => Some(m.thickness(w) / 2.0),
            _ => None,
        })
        .fold(0.0, f64::max);
    // How far the eaves are from the walls' centre lines: out from a ring running counter-clockwise,
    // in from one running clockwise.
    let d = face + overhang;
    // The courtyards that stay open past the overhang: moved in, one too small for it turns inside
    // out, its edges running back.
    // ponytail: one pinched shut only in the middle keeps its edges' ways and crosses itself; check
    // for crossings too if courtyards like that turn up.
    let courtyards = loops
        .iter()
        .filter_map(|l| {
            let c = geom::grow(l, d);
            let open = geom::ring_edges(l).zip(geom::ring_edges(&c)).all(|((p, q), (r, s))| (q - p).dot(s - r) > 0.0);
            open.then(|| tidy(&c))
        })
        .collect();
    Ok((tidy(&geom::grow(&outline, d)), courtyards))
}
