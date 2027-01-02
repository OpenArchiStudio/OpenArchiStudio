//! Line patterns, line styles, fills, regions, line weights and object styles.

use super::*;

/// `kind` `from` is called `to` now: its library entry, and everything that names it.
pub(crate) fn rename_entry(m: &mut Model, kind: &LibKind, from: &str, to: &str) {
    m.library.renamed(kind, from, to);
    m.lib_refs_mut(&mut |k, n| {
        if k == kind && n == from {
            *n = to.to_string();
        }
    });
    m.rename_in_object_values(kind, from, to);
}

/// An error naming the first key of `p` that isn't one of `keys`, the ones command `c` takes.
pub(crate) fn only(c: &str, p: &Value, keys: &[&str]) -> Result<(), String> {
    match p.as_object().and_then(|o| o.keys().find(|k| !keys.contains(&k.as_str()))) {
        Some(k) => Err(bad(c, format!("`{k}` isn't one of its parameters: {}", keys.join(", ")))),
        None => Ok(()),
    }
}

/// The name `p` gives under `key`, trimmed, unless it gives none or only spaces.
pub(crate) fn name_param(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    Ok(string(c, p, key)?.map(|n| n.trim().to_string()).filter(|n| !n.is_empty()))
}

pub(super) fn line_pattern(s: &mut Session, p: &Value) -> R {
    let c = "line_pattern";
    only(c, p, &["name", "segments", "model_size", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"patterns": s.model.line_patterns}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.line_patterns.remove(&name).is_none() {
            return Err(bad(c, format!("there's no line pattern `{name}`")));
        }
        if let Some((user, _)) = m.line_styles.iter().find(|(_, st)| st.pattern.as_deref() == Some(&*name)) {
            return Err(bad(c, format!("`{name}` is line style `{user}`'s pattern; give it another first")));
        }
        if let Some((user, _)) = m.grid_types.iter().find(|(_, t)| t.line_pattern.as_deref() == Some(&*name)) {
            return Err(bad(c, format!("`{name}` is grid type `{user}`'s pattern; give it another first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let model_size =
        if p.get("model_size").is_some() { flag(c, p, "model_size")? } else { m.line_patterns.get(&name).is_some_and(|p| p.model_size) };
    let segments = match (p.get("segments"), m.line_patterns.get(&name)) {
        (v, Some(was)) if absent(v) => was.segments.clone(),
        (v, None) if absent(v) => {
            let there: Vec<&str> = m.line_patterns.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no line pattern `{name}`; make one with `segments`{}", known_names(&there))));
        }
        (v, _) => serde_json::from_value(v.cloned().unwrap_or_default())
            .map_err(|e| bad(c, format!("`segments` is [{{\"dash\": mm}} | {{\"space\": mm}} | \"dot\", …]: {e}")))?,
    };
    let pattern = crate::lines::LinePattern { segments, model_size };
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.line_patterns.contains_key(&to) {
                return Err(bad(c, format!("there's already a line pattern `{to}`")));
            }
            m.line_patterns.remove(&name);
            rename_entry(m, &LibKind::LinePattern, &name, &to);
            to
        }
        _ => name,
    };
    if name.eq_ignore_ascii_case(crate::lines::SOLID) {
        return Err(bad(c, format!("{} is a line with no pattern; name it another way", crate::lines::SOLID)));
    }
    pattern.check(&name).map_err(|e| bad(c, e))?;
    if m.line_patterns.get(&name) != Some(&pattern) {
        m.line_patterns.insert(name.clone(), pattern.clone());
    }
    Ok(json!({"name": name, "segments": pattern}))
}

pub(super) fn line_style(s: &mut Session, p: &Value) -> R {
    let c = "line_style";
    only(c, p, &["name", "pen", "color", "pattern", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"styles": s.model.line_styles}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.line_styles.remove(&name).is_none() {
            return Err(bad(c, format!("there's no line style `{name}`")));
        }
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::DetailLine(l) if l.style == name)) {
            return Err(bad(c, format!("detail line {id} is drawn in `{name}`; give it another style first")));
        }
        let lineworked = |e: &Element| {
            graphics::graphics_of_element(e).is_some_and(|g| g.linework.iter().any(|l| l.style.as_deref() == Some(name.as_str())))
        };
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| lineworked(e)) {
            return Err(bad(c, format!("view {id} draws an edge in `{name}` with Linework; take it off first")));
        }
        // What a filled region or a detail group's member is drawn in: the style is kept, and the error says where.
        let uses = |e: &Element| match e {
            Element::DetailLine(l) => l.style == name,
            Element::FilledRegion(r) => {
                r.line_style.as_deref() == Some(name.as_str()) || r.sketch.iter().any(|l| l.style.as_deref() == Some(name.as_str()))
            }
            _ => false,
        };
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::FilledRegion(_)) && uses(e)) {
            return Err(bad(c, format!("filled region {id} is bounded in `{name}`; give it another line style first")));
        }
        if let Some((group, _)) = m.detail_groups.iter().find(|(_, g)| g.members.iter().any(|x| uses(&x.element))) {
            return Err(bad(c, format!("detail group `{group}` has a member drawn in `{name}`; ungroup it and change that member first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut style = match (m.line_styles.get(&name), p.get("pen")) {
        (Some(was), _) => was.clone(),
        (None, Some(_)) => LineStyle { pen: crate::pen::Pen::FINE, color: [0, 0, 0], pattern: None },
        (None, None) => return Err(bad(c, format!("there's no line style `{name}`; make one with `pen`"))),
    };
    if let Some(v) = p.get("pen").filter(|v| !v.is_null()) {
        style.pen = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`pen`: {e}")))?;
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        style.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("pattern") {
        style.pattern = match v {
            Value::Null => None,
            Value::String(n) if n.trim().eq_ignore_ascii_case(crate::lines::SOLID) => None,
            Value::String(n) => Some(n.trim().to_string()),
            v => return Err(bad(c, format!("`pattern` is a line pattern's name, or \"{}\", not {v}", crate::lines::SOLID))),
        };
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.line_styles.contains_key(&to) {
                return Err(bad(c, format!("there's already a line style `{to}`")));
            }
            m.line_styles.remove(&name);
            rename_entry(m, &LibKind::LineStyle, &name, &to);
            for symbol in m.project_layers.symbols.values_mut() {
                if symbol.line_style.as_ref() == Some(&name) {
                    symbol.line_style = Some(to.clone());
                }
            }
            to
        }
        _ => name,
    };
    style.check(&name, &m.line_patterns).map_err(|e| bad(c, e))?;
    if m.line_styles.get(&name) != Some(&style) {
        m.line_styles.insert(name.clone(), style.clone());
    }
    Ok(json!({"name": name, "style": style}))
}

/// The keys of a curve's fields, as a command takes them.
pub(super) const CURVE_KEYS: &[&str] = &[
    "start",
    "end",
    "through",
    "arc",
    "points",
    "arcs",
    "closed",
    "centre",
    "radius",
    "radii",
    "angle",
    "span",
    "control",
    "knots",
    "fit",
    "start_tangent",
    "end_tangent",
];

/// The curve `p`'s curve fields give, checked: an error says which shape's fields to give.
pub(super) fn curve_param(c: &str, p: &Value) -> Result<crate::curves::Curve, String> {
    let fields: serde_json::Map<String, Value> = p
        .as_object()
        .map(|o| o.iter().filter(|(k, _)| CURVE_KEYS.contains(&k.as_str())).map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default();
    let f: crate::curves::Fields =
        serde_json::from_value(Value::Object(fields)).map_err(|e| bad(c, format!("{e}: a line is {}", crate::curves::FORMS)))?;
    // Checked as given first, so that a rule names the number that was given: 359.9999999999° is rounded to 360 below, and
    // would be refused for turning a whole circle, where the rule that refuses it is how far its huge circle reaches.
    let given = f.curve().map_err(|e| bad(c, e))?;
    given.check("the line").map_err(|e| bad(c, e))?;
    let curve = rounded(given);
    curve.check("the line").map_err(|e| bad(c, e))?;
    Ok(curve)
}

/// A curve with its points to the micron and an arc's turn to a billionth of a degree, what was meant to be exact without
/// float noise (a quarter turn drawn from three clicks is 90, not 90.00000000000001); nothing else of it changes.
pub(super) fn rounded(c: crate::curves::Curve) -> crate::curves::Curve {
    use crate::curves::Curve;
    match c {
        Curve::Poly { points, arcs, closed } => {
            let arcs: Vec<f64> = arcs.into_iter().map(degrees).collect();
            let arcs = if arcs.iter().all(|a| *a == 0.0) { Vec::new() } else { arcs };
            Curve::Poly { points: points.into_iter().map(micron).collect(), arcs, closed }
        }
        Curve::Circle { centre, radius } => Curve::Circle { centre: micron(centre), radius },
        Curve::Ellipse { centre, radii, angle, span } => Curve::Ellipse { centre: micron(centre), radii, angle, span },
        Curve::Spline { control, knots } => Curve::Spline { control: control.into_iter().map(micron).collect(), knots },
        Curve::Fit { points, tangents } => Curve::Fit { points: points.into_iter().map(micron).collect(), tangents },
    }
}

pub(super) fn detail_line(s: &mut Session, p: &Value) -> R {
    let c = "detail_line";
    only(
        c,
        p,
        &[
            &["view", "level", "ceiling", "style", "start_marker", "end_marker", "insulation", "centre_mark", "cloud", "revision"],
            CURVE_KEYS,
        ]
        .concat(),
    )?;
    let m = &s.model;
    let curve = curve_param(c, p)?;
    let insulation = num(c, p, "insulation")?;
    let centre_mark = flag(c, p, "centre_mark")?;
    let cloud = num(c, p, "cloud")?;
    let revision = string(c, p, "revision")?;
    let view = view_param(c, m, p, true)?;
    let style = match name_param(c, p, "style")? {
        Some(n) => n,
        // Thin Lines, in the project's language or the English of a file from before them.
        None => crate::lines::default_style(&m.line_styles, m.language)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no line style; make one first"))?,
    };
    let ceiling = ceiling_param(c, m, p, view)?;
    let marker =
        |key: &str| serde_json::from_value::<Option<crate::lines::Marker>>(p[key].clone()).map_err(|e| bad(c, format!("{key}: {e}")));
    let l = DetailLine {
        view: m.guid(view),
        ceiling,
        curve,
        style,
        start_marker: marker("start_marker")?,
        end_marker: marker("end_marker")?,
        insulation,
        centre_mark,
        cloud,
        revision,
    };
    let id = s.model_mut().insert(Element::DetailLine(l));
    Ok(json!({"id": id}))
}

pub(super) fn linework(s: &mut Session, p: &Value) -> R {
    let c = "linework";
    only(c, p, &["view", "level", "id", "at", "style", "invisible", "remove"])?;
    let m = &s.model;
    let key = view_param(c, m, p, false)?;
    if m.plan_level(key).is_none() {
        return Err(bad(c, "Linework works in plans: give a level's plan or a plan view as `view`"));
    }
    let id = element_id(c, m, p.get("id").unwrap_or(&Value::Null))?;
    let at = point_req(c, p, "at")?;
    let (remove, invisible) = (flag(c, p, "remove")?, flag(c, p, "invisible")?);
    let style = name_param(c, p, "style")?;
    if let Some(st) = &style
        && !m.line_styles.contains_key(st)
    {
        let there: Vec<&str> = m.line_styles.keys().map(String::as_str).collect();
        return Err(bad(c, format!("there's no line style `{st}`{}", known_names(&there))));
    }
    if !remove && style.is_none() && !invisible {
        return Err(bad(c, "give `style`, a line style, or `invisible: true`; `remove: true` takes Linework off"));
    }
    let guid = m.guid(id);
    let source = m.plan_source(key);
    if remove {
        // The edge the element draws nearest `at`, and the Linework on that edge, no other: both faces of a thin wall lie
        // within reach of one pick, and the nearer may have none. Linework on no edge the element draws there (the edge
        // changed shape: a wall across a styled face cut it in two) is stale, and still styles what it overlaps. When the
        // nearest edge has none, the nearest stale entry within reach goes, so it can still be picked off; never one on
        // another edge that is drawn.
        let edges = render::edges_at(m, key, id, at, LINEWORK_REACH);
        let g =
            s.model_mut().elements.get_mut(source).and_then(graphics::graphics_mut).ok_or_else(|| bad(c, "that view has no graphics"))?;
        let before = g.linework.len();
        match edges.first() {
            Some(&(from, to)) if g.linework.iter().any(|l| l.element == guid && on_edge(l, from, to)) => {
                g.linework.retain(|l| !(l.element == guid && on_edge(l, from, to)));
            }
            _ => {
                let stale = |l: &&graphics::Linework| l.element == guid && !edges.iter().any(|&(from, to)| on_edge(l, from, to));
                let nearest = (g.linework.iter().enumerate().filter(|(_, l)| stale(l)))
                    .map(|(i, l)| (geom::dist_to_segment(at, l.from, l.to), i))
                    .min_by(|a, b| a.0.total_cmp(&b.0));
                if let Some((_, i)) = nearest.filter(|(dist, _)| *dist <= LINEWORK_REACH) {
                    g.linework.remove(i);
                }
            }
        }
        return Ok(json!({"removed": before - g.linework.len()}));
    }
    let (from, to) = render::edge_at(m, key, id, at, LINEWORK_REACH).ok_or_else(|| {
        bad(c, format!("element {} draws no edge within {LINEWORK_REACH} mm of [{}, {}] in that view", m.shown(id), at.0, at.1))
    })?;
    let g = s.model_mut().elements.get_mut(source).and_then(graphics::graphics_mut).ok_or_else(|| bad(c, "that view has no graphics"))?;
    // The same edge again takes the newer style.
    g.linework.retain(|l| !(l.element == guid && on_edge(l, from, to)));
    g.linework.push(graphics::Linework { element: guid, from: micron(from), to: micron(to), style: if invisible { None } else { style } });
    Ok(json!({"from": [from.0, from.1], "to": [to.0, to.1]}))
}

/// How near an edge a Linework pick is taken, mm.
pub(super) const LINEWORK_REACH: f64 = 200.0;

/// Whether `l` lies on the edge from `from` to `to` that [`render::edge_at`] found. Its ends come out of a pixel view round the
/// pick, in f32, so another pick finds them a little off the micron-rounded ends `l` holds: a thousandth of a mm, and a part
/// in a million of how long the edge is (8 times what two f32 roundings leave). So an edge is the same within 0.05 mm and that.
pub(super) fn on_edge(l: &graphics::Linework, from: P2, to: P2) -> bool {
    let tol = 0.05 + 1e-6 * from.dist(to);
    l.from.dist(from) < tol && l.to.dist(to) < tol
}

pub(super) fn import_fill_patterns(s: &mut Session, p: &Value) -> R {
    let c = "import_fill_patterns";
    only(c, p, &["path", "text", "replace"])?;
    let replace = flag(c, p, "replace")?;
    // A PAT file's text is far longer than a name: `text` takes as much as a file does (`pat::read` refuses more).
    let text = match p.get("text") {
        Some(Value::String(t)) => Some(t.as_str()),
        Some(v) if !v.is_null() => return Err(bad(c, "`text` must be the text of a PAT file")),
        _ => None,
    };
    let mut sources = crate::central::folder::files::ImportSources::default();
    let read = match (string(c, p, "path")?, text) {
        (Some(path), None) => crate::pat::read_file(&sources.source(s, &path)?),
        (None, Some(text)) => crate::pat::read(text),
        _ => return Err(bad(c, "give `path`, a PAT file, or its `text`")),
    }
    .map_err(|e| bad(c, e))?;
    let m = s.model_mut();
    // A hostile file may leave out thousands: the reply names the first few and counts them all.
    let (mut imported, mut left_out, mut count) = (Vec::new(), Vec::new(), read.left_out_count);
    for (name, pattern) in read.patterns {
        if m.fill_patterns.contains_key(&name) && !replace {
            count += 1;
            if left_out.len() < crate::pat::MAX_LEFT_OUT {
                left_out.push(json!({"name": name, "why": "the project has a pattern of that name"}));
            }
            continue;
        }
        m.fill_patterns.insert(name.clone(), pattern);
        imported.push(name);
    }
    let room = crate::pat::MAX_LEFT_OUT.saturating_sub(left_out.len());
    left_out.extend(read.left_out.into_iter().take(room).map(|(name, why)| json!({"name": name, "why": why})));
    Ok(json!({"imported": imported, "left_out": left_out, "left_out_count": count}))
}

pub(super) fn export_crosscheck(s: &mut Session, p: &Value) -> R {
    let c = "export_crosscheck";
    only(c, p, &["path"])?;
    let description = crate::crosscheck::describe(&s.model);
    match string(c, p, "path")? {
        Some(path) => {
            let text = serde_json::to_string_pretty(&description).map_err(|e| bad(c, e))?;
            crate::autosave::atomic_write(&PathBuf::from(&path), &text).map_err(|e| bad(c, e))?;
            Ok(json!({"path": path}))
        }
        None => Ok(json!({"description": description})),
    }
}

pub(super) fn compare_crosscheck(s: &mut Session, p: &Value) -> R {
    let c = "compare_crosscheck";
    only(c, p, &["path", "text"])?;
    // A table's text is far longer than a name: `text` takes as much as a file does (`crosscheck::read` refuses more).
    let text = match p.get("text") {
        Some(Value::String(t)) => Some(t.clone()),
        Some(v) if !v.is_null() => return Err(bad(c, "`text` must be the text of a table")),
        _ => None,
    };
    let text = match (string(c, p, "path")?, text) {
        (Some(path), None) => {
            let size = std::fs::metadata(&path).map_err(|e| bad(c, format!("{path}: {e}")))?.len();
            if size > crate::crosscheck::MAX_TEXT as u64 {
                return Err(bad(c, format!("{path} is over {} MB", crate::crosscheck::MAX_TEXT >> 20)));
            }
            std::fs::read_to_string(&path).map_err(|e| bad(c, format!("{path}: {e}")))?
        }
        (None, Some(text)) => text,
        _ => return Err(bad(c, "give `path`, a table's file, or its `text`")),
    };
    let theirs = crate::crosscheck::read(&text).map_err(|e| bad(c, e))?;
    Ok(crate::crosscheck::compare(&crate::crosscheck::ours(&s.model), &theirs).to_json(100))
}

pub(super) fn export_fill_patterns(s: &mut Session, p: &Value) -> R {
    let c = "export_fill_patterns";
    only(c, p, &["path", "names"])?;
    let m = &s.model;
    let names: Option<Vec<String>> = shaped(c, p, "names", "[name, …]")?;
    if let Some(missing) = names.iter().flatten().find(|n| !m.fill_patterns.contains_key(*n)) {
        return Err(bad(c, format!("there's no fill pattern `{missing}`")));
    }
    let chosen = m.fill_patterns.iter().filter(|(n, _)| names.as_ref().is_none_or(|w| w.contains(n)));
    let text = crate::pat::write(chosen);
    match string(c, p, "path")? {
        Some(path) => {
            crate::autosave::atomic_write(&PathBuf::from(&path), &text).map_err(|e| bad(c, e))?;
            Ok(json!({"path": path}))
        }
        None => Ok(json!({"text": text})),
    }
}

pub(super) fn fill_pattern(s: &mut Session, p: &Value) -> R {
    let c = "fill_pattern";
    only(c, p, &["name", "target", "lines", "drawn", "usage", "coverage", "bitmap", "tile", "paint", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"patterns": s.model.fill_patterns}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.fill_patterns.remove(&name).is_none() {
            return Err(bad(c, format!("there's no fill pattern `{name}`")));
        }
        let uses = |t: &FilledRegionType| [&t.foreground, &t.background].into_iter().flatten().any(|n| *n == name);
        if let Some((user, _)) = m.region_types.iter().find(|(_, t)| uses(t)) {
            return Err(bad(c, format!("filled region type `{user}` fills with `{name}`; give it another first")));
        }
        let shows = |x: &crate::model::Material| x.fills().any(|n| *n == name);
        if let Some((user, _)) = m.materials.iter().find(|(_, x)| shows(x)) {
            return Err(bad(c, format!("material `{user}` shows `{name}`; give it another first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut pattern = match (m.fill_patterns.get(&name), absent(p.get("lines")) && absent(p.get("target")) && absent(p.get("bitmap"))) {
        (Some(was), _) => was.clone(),
        (None, false) => FillPattern::default(),
        (None, true) => {
            let there: Vec<&str> = m.fill_patterns.keys().map(String::as_str).collect();
            return Err(bad(c, format!("there's no fill pattern `{name}`; make one with `lines`{}", known_names(&there))));
        }
    };
    match p.get("drawn") {
        None => {}
        Some(Value::Null) => pattern.drawn = None,
        Some(v) => pattern.drawn = Some(v.as_f64().ok_or_else(|| bad(c, format!("`drawn` is a view's scale, a number, not {v}")))?),
    }
    let lines = shaped(c, p, "lines", "[{angle, spacing, origin?: [x, y], shift?, dashes?: [mm, -mm, …]}, …]")?;
    if p.get("paint").is_some() {
        pattern.paint = shaped(c, p, "paint", "{kind: linear|radial|image, source?, size?, picture?, angle?} or null")?;
        if pattern.paint.as_ref().and_then(crate::fills::Paint::picture).is_some_and(|id| !m.images.contains_key(id)) {
            return Err(bad(c, "unknown image of fill pattern"));
        }
    }
    if p.get("tile").is_some() {
        pattern.tile = shaped(c, p, "tile", "{axes,segments} or null")?;
    }
    if let Some(usage) = shaped(c, p, "usage", "{drafting, cover, cut}")? {
        pattern.usage = usage;
    }
    if p.get("coverage").is_some() {
        pattern.coverage = shaped(c, p, "coverage", "fraction from zero to one or null")?;
    }
    if p.get("bitmap").is_some() {
        pattern.bitmap = shaped(c, p, "bitmap", "eight row bytes or null")?;
    }
    if let Some(t) = shaped::<Target>(c, p, "target", "drafting or model")? {
        pattern = if lines.is_none() { pattern.retargeted(t) } else { FillPattern { target: t, ..pattern } };
    }
    if let Some(lines) = lines {
        pattern.lines = lines;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.fill_patterns.contains_key(&to) {
                return Err(bad(c, format!("there's already a fill pattern `{to}`")));
            }
            m.fill_patterns.remove(&name);
            rename_entry(m, &LibKind::FillPattern, &name, &to);
            to
        }
        _ => name,
    };
    pattern.check(&name).map_err(|e| bad(c, e))?;
    if m.fill_patterns.get(&name) != Some(&pattern) {
        m.fill_patterns.insert(name.clone(), pattern.clone());
    }
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn make_fill_pattern(s: &mut Session, p: &Value) -> R {
    let c = "make_fill_pattern";
    only(c, p, &["ids", "from", "to", "name", "target"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let (from, to) = (point_req(c, p, "from")?, point_req(c, p, "to")?);
    let Some(name) = name_param(c, p, "name")? else { return Err(bad(c, "`name` the new pattern's is required")) };
    if m.fill_patterns.contains_key(&name) {
        return Err(bad(c, format!("there's already a fill pattern `{name}`")));
    }
    let target = shaped::<Target>(c, p, "target", "drafting or model")?.unwrap_or(Target::Model);
    let made = crate::fills::make::from_lines(m, &ids, from, to).map_err(|e| bad(c, e))?;
    let pattern = made.as_target(target);
    pattern.check(&name).map_err(|e| bad(c, e))?;
    s.model_mut().fill_patterns.insert(name.clone(), pattern.clone());
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn make_line_pattern(s: &mut Session, p: &Value) -> R {
    let c = "make_line_pattern";
    only(c, p, &["ids", "from", "to", "name"])?;
    let m = &s.model;
    let ids = ids_param(c, m, p)?;
    let (from, to) = (point_req(c, p, "from")?, point_req(c, p, "to")?);
    let Some(name) = name_param(c, p, "name")? else { return Err(bad(c, "`name` the new pattern's is required")) };
    if name.eq_ignore_ascii_case(crate::lines::SOLID) {
        return Err(bad(c, format!("{} is a line with no pattern; name it another way", crate::lines::SOLID)));
    }
    if m.line_patterns.contains_key(&name) {
        return Err(bad(c, format!("there's already a line pattern `{name}`")));
    }
    let pattern = crate::lines::make::from_lines(m, &ids, from, to).map_err(|e| bad(c, e))?;
    s.model_mut().line_patterns.insert(name.clone(), pattern.clone());
    Ok(json!({"name": name, "pattern": pattern}))
}

pub(super) fn repeating_detail(s: &mut Session, p: &Value) -> R {
    let c = "repeating_detail";
    only(c, p, &["type", "start", "end", "spacing", "mirrored", "view", "level", "ceiling"])?;
    if flag(c, p, "ceiling")? {
        return Err(bad(c, crate::groups::NOT_IN_CEILING));
    }
    let m = &s.model;
    let type_name = name_param(c, p, "type")?.ok_or_else(|| bad(c, "`type`, the detail group to repeat, is required"))?;
    let (start, end) = (point_req(c, p, "start")?, point_req(c, p, "end")?);
    let spacing = num(c, p, "spacing")?.ok_or_else(|| bad(c, "`spacing`, mm from one group to the next, is required"))?;
    let view = m.guid(view_param(c, m, p, true)?);
    let r = crate::groups::RepeatingDetail { view, type_name, start, end, spacing, mirrored: flag(c, p, "mirrored")? };
    let count = r.places().map_or(0, |v| v.len());
    let id = s.model_mut().insert(Element::RepeatingDetail(r));
    Ok(json!({"id": id, "count": count}))
}

pub(super) fn filled_region_type(s: &mut Session, p: &Value) -> R {
    let c = "filled_region_type";
    only(c, p, &["name", "foreground", "foreground_color", "background", "background_color", "masking", "rename", "delete"])?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.region_types}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.region_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no filled region type `{name}`")));
        }
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::FilledRegion(r) if r.type_name == name)) {
            return Err(bad(c, format!("filled region {id} is of `{name}`; give it another type first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut t = m.region_types.get(&name).cloned().unwrap_or_default();
    let pattern = |key: &str| -> Result<Option<Option<String>>, String> {
        match p.get(key) {
            None => Ok(None),
            Some(Value::Null) => Ok(Some(None)),
            Some(Value::String(n)) => Ok(Some(Some(n.trim().to_string()).filter(|n| !n.is_empty()))),
            Some(v) => Err(bad(c, format!("`{key}` is a fill pattern's name, or null for none, not {v}"))),
        }
    };
    if let Some(f) = pattern("foreground")? {
        t.foreground = f;
    }
    if let Some(b) = pattern("background")? {
        t.background = b;
    }
    for (key, slot) in [("foreground_color", &mut t.foreground_color), ("background_color", &mut t.background_color)] {
        if let Some(v) = p.get(key).filter(|v| !v.is_null()) {
            *slot = colour(v).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
        }
    }
    if !absent(p.get("masking")) {
        t.masking = flag(c, p, "masking")?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.region_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a filled region type `{to}`")));
            }
            m.region_types.remove(&name);
            rename_entry(m, &LibKind::FilledRegionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name, &m.fill_patterns).map_err(|e| bad(c, e))?;
    if m.region_types.get(&name) != Some(&t) {
        m.region_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

pub(super) fn filled_region(s: &mut Session, p: &Value) -> R {
    let c = "filled_region";
    only(c, p, &["sketch", "view", "level", "ceiling", "type", "line_style", "background_pen", "foreground_pen", "border_pen", "overlay"])?;
    let m = &s.model;
    let lines = sketch_param(c, p, "sketch", &[])?.ok_or_else(|| bad(c, "`sketch`, its outlines' lines, is required"))?;
    let profile = sketch::solve_region(&lines)
        .map_err(|e| bad(c, format!("the sketch doesn't close into loops: {}", sketch::say(&e, &sketch::namer(&lines)))))?;
    let view = view_param(c, m, p, true)?;
    // Solid Black, in the project's language or in English, or its first type.
    let type_name = match name_param(c, p, "type")? {
        Some(n) => n,
        None => crate::fills::default_region_type(&m.region_types, m.language)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no filled region type; make one first"))?,
    };
    // Thin Lines unless told; null (or "Invisible") draws none.
    let line_style = match p.get("line_style") {
        None => crate::lines::default_style(&m.line_styles, m.language).cloned(),
        Some(Value::Null) => None,
        Some(Value::String(n)) if n.trim().eq_ignore_ascii_case("invisible") => None,
        Some(Value::String(n)) => Some(n.trim().to_string()),
        Some(v) => return Err(bad(c, format!("`line_style` is a line style's name, or null for invisible lines, not {v}"))),
    };
    let ceiling = ceiling_param(c, m, p, view)?;
    let r = FilledRegion {
        params: Default::default(),
        overlay: flag(c, p, "overlay")?,
        foreground_pen: shaped(c, p, "foreground_pen", "pen 1–255")?,
        background_pen: shaped(c, p, "background_pen", "pen 1–255")?,
        border_pen: shaped(c, p, "border_pen", "pen 1–255")?,
        view: m.guid(view),
        ceiling,
        type_name,
        line_style,
        sketch: lines,
        pattern_origin: P2(0.0, 0.0),
        pattern_angle: 0.0,
    };
    let id = s.model_mut().insert(Element::FilledRegion(r));
    Ok(json!({"id": id, "area_m2": m2(profile.area())}))
}

pub(super) fn line_weights(s: &mut Session, p: &Value) -> R {
    let c = "line_weights";
    let reset = match p.get("reset") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`reset` is true or false, not {v}"))),
    };
    let mutating = reset || !absent(p.get("model")) || !absent(p.get("annotation"));
    if mutating && s.model.standard_locked() {
        return Err(bad(c, standard_lock(&s.model, "line weights")));
    }
    if reset {
        if s.model.line_weights.is_some() {
            s.model_mut().line_weights = None;
        }
        s.model_mut().standard_line_weights_changed();
    } else if !absent(p.get("model")) || !absent(p.get("annotation")) {
        let mut lw = s.model.line_weights().into_owned();
        if let Some(v) = p.get("model").filter(|v| !v.is_null()) {
            lw.model = serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`model` is [{{scale, widths: [the 16 pens' widths, mm]}}, …]: {e}")))?;
        }
        if let Some(v) = p.get("annotation").filter(|v| !v.is_null()) {
            lw.annotation =
                serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`annotation` is the 16 pens' widths, mm: {e}")))?;
        }
        let lw = lw.sorted();
        lw.check().map_err(|e| bad(c, e))?;
        if s.model.line_weights.as_ref() != Some(&lw) {
            s.model_mut().line_weights = Some(lw);
            s.model_mut().standard_line_weights_changed();
        }
    }
    let m = &s.model;
    let lw = m.line_weights();
    let model: Vec<Value> =
        lw.model.iter().map(|col| json!({"scale": col.scale, "name": m.units.scale(col.scale), "widths": col.widths})).collect();
    Ok(json!({"model": model, "annotation": lw.annotation, "own": m.line_weights.is_some()}))
}

pub(super) fn object_styles(s: &mut Session, p: &Value) -> R {
    /// What a category is given: a pen or both.
    #[derive(serde::Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Given {
        projection: Option<crate::pen::Pen>,
        cut: Option<crate::pen::Pen>,
    }
    let c = "object_styles";
    let reset = match p.get("reset") {
        None | Some(Value::Null) => false,
        Some(Value::Bool(b)) => *b,
        Some(v) => return Err(bad(c, format!("`reset` is true or false, not {v}"))),
    };
    let given: Option<BTreeMap<String, Given>> = match p.get("categories").filter(|v| !v.is_null()) {
        Some(v) => Some(
            serde_json::from_value(v.clone())
                .map_err(|e| bad(c, format!("`categories` is {{category: {{projection?: pen, cut?: pen}}, …}}: {e}")))?,
        ),
        None => None,
    };
    if s.model.standard_locked() {
        if reset {
            return Err(bad(c, standard_lock(&s.model, "object styles")));
        }
        if let Some(given) = &given {
            let definition = s.model.standard_definition();
            if let Some(category) = given.keys().find(|category| definition.object_styles.contains_key(*category)) {
                return Err(bad(
                    c,
                    format!(
                        "the built-in standard `{}` owns the object style of `{category}`: change it in your own copy of the standard",
                        s.model.standard().short_name()
                    ),
                ));
            }
        }
    }
    if reset {
        if !s.model.object_styles.is_empty() {
            s.model_mut().object_styles.clear();
        }
        s.model_mut().standard_object_styles_reset();
    } else if let Some(given) = given {
        let touched: Vec<String> = given.keys().cloned().collect();
        let mut styles = s.model.object_styles.clone();
        // `component` first: the object categories given with it are given on top of it, in whatever order they came.
        let mut given: Vec<(String, Given)> = given.into_iter().collect();
        given.sort_by_key(|(cat, _)| cat != graphics::COMPONENT);
        for (cat, g) in given {
            crate::styles::known(&cat).map_err(|e| bad(c, e))?;
            let was = styles.get(&cat).copied().unwrap_or_else(|| crate::styles::inherited(&styles, &cat));
            let style = crate::styles::ObjectStyle { projection: g.projection.unwrap_or(was.projection), cut: g.cut.unwrap_or(was.cut) };
            style.check(&cat).map_err(|e| bad(c, e))?;
            // A category given what it starts with has nothing of its own to keep, unless `component` says another.
            if style == crate::styles::inherited(&styles, &cat) {
                styles.remove(&cat);
            } else {
                styles.insert(cat, style);
            }
        }
        if styles != s.model.object_styles {
            s.model_mut().object_styles = styles;
            let model = s.model_mut();
            for category in touched {
                let style = model.object_styles.get(&category).copied();
                model.standard_object_style_changed(&category, style);
            }
        }
    }
    let m = &s.model;
    let all: Vec<Value> = crate::graphics::MODEL
        .iter()
        .copied()
        .chain(crate::styles::model_subs())
        .chain(crate::graphics::CURTAIN_PARTS)
        .map(|cat| {
            let st = m.object_style(cat);
            json!({"category": cat, "projection": st.projection, "cut": st.cut, "own": m.object_styles.contains_key(cat)})
        })
        .collect();
    Ok(json!({"categories": all}))
}
