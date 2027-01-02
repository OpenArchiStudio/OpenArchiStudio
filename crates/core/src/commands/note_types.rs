//! The types of text, dimensions, grids, sections, elevations, spots and levels.

use super::*;

/// What of a text's lettering `text_type` says, and a note's own `lettering`.
pub(super) const LETTERING: [&str; 16] = [
    "font",
    "size",
    "bold",
    "italic",
    "underline",
    "strike",
    "width_factor",
    "tracking",
    "line_spacing",
    "color",
    "border",
    "border_offset",
    "border_pen",
    "border_size",
    "background",
    "pen",
];

/// What `p` says of lettering `t` ([`LETTERING`]'s keys), put into it.
fn lettering_fields(c: &str, p: &Value, t: &mut crate::text::TextType) -> Result<(), String> {
    if let Some(f) = name_param(c, p, "font")? {
        // A font the type has already stays, though this system hasn't it (a project from another).
        if !f.trim().eq_ignore_ascii_case(t.font.trim()) {
            t.font = crate::text::known(&f).ok_or_else(|| {
                let all = crate::text::families();
                let word = f.split_whitespace().next().unwrap_or_default().to_lowercase();
                let like: Vec<&str> = all.iter().map(String::as_str).filter(|n| n.to_lowercase().contains(&word)).take(12).collect();
                let some: Vec<&str> = if like.is_empty() { all.iter().map(String::as_str).take(12).collect() } else { like };
                let n = all.len();
                bad(
                    c,
                    format!(
                        "this system has no font `{f}` (it has {n}, such as: {}); `text_type` without `name` lists them",
                        some.join(", ")
                    ),
                )
            })?;
        }
    }
    for (key, slot) in [
        ("size", &mut t.size),
        ("width_factor", &mut t.width_factor),
        ("tracking", &mut t.tracking),
        ("line_spacing", &mut t.line_spacing),
        ("border_offset", &mut t.border_offset),
    ] {
        if let Some(x) = num(c, p, key)? {
            *slot = x;
        }
    }
    for (key, slot) in [
        ("bold", &mut t.bold),
        ("italic", &mut t.italic),
        ("underline", &mut t.underline),
        ("strike", &mut t.strike),
        ("border", &mut t.border),
    ] {
        if !absent(p.get(key)) {
            *slot = flag(c, p, key)?;
        }
    }
    if let Some(v) = p.get("color").filter(|v| !v.is_null()) {
        t.color = colour(v).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {v}")))?;
    }
    if let Some(v) = p.get("border_size") {
        t.border_size = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("border_size: {e}")))?;
    }
    if let Some(v) = p.get("border_pen").filter(|v| !v.is_null()) {
        t.border_pen = serde_json::from_value(v.clone()).map_err(|e| bad(c, format!("`border_pen`: {e}")))?;
    }
    if let Some(v) = p.get("background") {
        t.background = serde_json::from_value(v.clone())
            .map_err(|_| bad(c, format!("`background` is 0 (the paper), a pen from 1 to 255, or null (none), not {v}")))?;
    }
    if let Some(v) = p.get("pen") {
        t.pen = serde_json::from_value(v.clone())
            .ok()
            .filter(|pen| *pen != Some(0))
            .ok_or_else(|| bad(c, format!("`pen` is a pen from 1 to 255 of the view's set, or null (its colour), not {v}")))?;
    }
    Ok(())
}

/// `base` with a note's `lettering` parameter `v` over it: an object of what differs.
pub(super) fn own_lettering(c: &str, v: &Value, base: &crate::text::TextType) -> Result<crate::text::TextType, String> {
    if !v.is_object() {
        return Err(bad(c, format!("`lettering` is an object ({}), not {v}", LETTERING.join(", "))));
    }
    only(c, v, &LETTERING)?;
    let mut t = base.clone();
    lettering_fields(c, v, &mut t)?;
    t.check_who("`lettering`").map_err(|e| bad(c, e))?;
    Ok(t)
}

pub(super) fn text_type(s: &mut Session, p: &Value) -> R {
    let c = "text_type";
    only(c, p, &[&["name", "like", "rename", "delete"][..], &LETTERING[..]].concat())?;
    let Some(name) = name_param(c, p, "name")? else {
        // What letters each type here: its font, or what stands in for it.
        let drawn: serde_json::Map<String, Value> =
            s.model.text_types.iter().map(|(n, t)| (n.clone(), json!(crate::text::resolve(&t.font, false, false).family()))).collect();
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.text_types.keys().filter(|n| s.model.text_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.text_types, "fonts": crate::text::families(), "drawn_with": drawn, "owned": owned
        }));
    };
    let exists = s.model.text_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if m.text_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no text type `{name}`")));
        }
        m.standard_text_type_changed(&name, None);
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::Text(n) if n.type_name == name)) {
            return Err(bad(c, format!("note {id} is of `{name}`; give it another type first")));
        }
        return Ok(json!({"deleted": name}));
    }
    let mut t = match (m.text_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.text_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no text type `{like}` to start from")))?
        }
        (None, None) => crate::text::TextType::default(),
    };
    lettering_fields(c, p, &mut t)?;
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.text_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a text type `{to}`")));
            }
            m.text_types.remove(&name);
            rename_entry(m, &LibKind::TextType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.text_types.get(&name) != Some(&t) {
        m.text_types.insert(name.clone(), t.clone());
    }
    m.standard_text_type_changed(&name, Some(&t));
    let owned = m.standard_definition().text_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn dimension_constraint(s: &mut Session, p: &Value) -> R {
    use crate::model::Lock;
    let c = "dimension_constraint";
    only(c, p, &["id", "equal", "locked"])?;
    let before = Arc::clone(&s.model);
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let mut d = d.clone();
    if d.view.is_some_and(|v| s.model.section_geometry(v).is_some()) {
        return Err(bad(c, "section/elevation dimension constraints are not supported yet"));
    }
    let before_equal = d.equal;
    let values = s.model.dimension_values(&d);
    if !absent(p.get("equal")) {
        d.equal = flag(c, p, "equal")?;
        // As Revit's EQ shows its segments as EQ.
        d.equality = d.equal;
    }
    if let Some(v) = p.get("locked").filter(|v| !v.is_null()) {
        let list = v.as_array().ok_or_else(|| bad(c, format!("`locked` is a list of segments, not {v}")))?;
        let mut locked = Vec::new();
        for x in list {
            let i = x
                .as_u64()
                .map(|i| i as usize)
                .filter(|&i| i < values.len())
                .ok_or_else(|| bad(c, format!("dimension {id} has segments 0 to {}, not {x}", values.len().saturating_sub(1))))?;
            // A segment locked already keeps its length; a new one, the length it has now.
            let length = d.locked.iter().find(|l| l.segment == i).map_or(values.get(i).copied().unwrap_or_default(), |l| l.length);
            if !locked.iter().any(|l: &Lock| l.segment == i) {
                locked.push(Lock { segment: i, length });
            }
        }
        locked.sort_by_key(|l| l.segment);
        d.locked = locked;
    }
    let spread = d.equal && !before_equal && matches!(d.kind, DimKind::Aligned | DimKind::Linear) && !d.alignment;
    s.model_mut().elements.insert(id, Element::Dimension(d.clone()));
    if spread {
        // Its ends stay where they are and what lies between spreads evenly; a lock of another length can't hold.
        let (_, st) = s.model.stations(&d);
        let k = st.len().saturating_sub(1);
        if k >= 2 {
            let even = (st[k].0 - st[0].0) / k as f64;
            if d.locked.iter().any(|l| (l.length - even).abs() > 0.01) {
                return Err(bad(c, format!("dimension {id}'s locked segment keeps a length its equal segments can't all have")));
            }
            crate::constraints::keep_more(s, &before, &[st[0].2.id, st[k].2.id])
                .map_err(|e| bad(c, format!("dimension {id} can't be equal: {e}")))?;
            let now = current_dimension(s, c, id)?;
            let (_, after) = s.model.stations(&now);
            if before_station_moved(&after, &st, 0) || before_station_moved(&after, &st, k) {
                return Err(bad(c, format!("dimension {id}'s ends can't stay while its segments are equal")));
            }
            if s.model.dimension_values(&now).iter().any(|v| (v - even).abs() > 0.01) {
                return Err(bad(c, format!("dimension {id}'s segments can't all be {even}")));
            }
        }
    }
    Ok(json!({"id": id, "equal": d.equal, "locked": d.locked.iter().map(|l| l.segment).collect::<Vec<_>>()}))
}

pub(super) fn dimension_text(s: &mut Session, p: &Value) -> R {
    use crate::model::SegmentText;
    let c = "dimension_text";
    only(c, p, &["id", "segment", "prefix", "suffix", "above", "below", "replace", "offset", "lettering", "full_span"])?;
    let id = element_id(c, &s.model, p.get("id").unwrap_or(&Value::Null))?;
    let offset = match p.get("offset") {
        None => None,
        Some(Value::Null) => Some(None),
        Some(v) => {
            let P2(x, y) = point(v).ok_or_else(|| bad(c, "offset needs [along, above] in mm, or null for automatic placement"))?;
            Some(Some([x, y]))
        }
    };
    let lettering = |name: &str, style: &mut Option<Box<crate::dims::NumberStyle>>| -> Result<(), String> {
        let Some(patch) = p.get("lettering") else { return Ok(()) };
        if patch.is_null() {
            *style = None;
            return Ok(());
        }
        let fields = patch.as_object().ok_or_else(|| bad(c, "lettering needs an object or null"))?;
        let base = s.model.dimension_types.get(name).cloned().unwrap_or_default();
        let mut values = json!(style.as_deref().cloned().unwrap_or_else(|| crate::dims::NumberStyle::from(&base)));
        for (k, v) in fields {
            values[k] = v.clone();
        }
        let next: crate::dims::NumberStyle = serde_json::from_value(values).map_err(|e| bad(c, e.to_string()))?;
        next.check(name)?;
        *style = Some(Box::new(next));
        Ok(())
    };
    let segment = num(c, p, "segment")?;
    if let Some(Element::Dimension3D(d)) = s.model.elements.get(id) {
        only(c, p, &["id", "segment", "replace", "offset", "lettering", "full_span"])?;
        if segment.is_some_and(|i| i != 0.) {
            return Err(bad(c, "a projected dimension has one segment"));
        }
        let mut d = d.clone();
        let chain = d.chain.as_mut().ok_or_else(|| bad(c, "expected a projected dimension chain"))?;
        if p.get("full_span").is_some() {
            if chain.retained_measure.is_none() || chain.detached {
                return Err(bad(c, "full_span requires a visible chain with a saved subspan"));
            }
            chain.full_span = optional_flag(c, p, "full_span")?.ok_or_else(|| bad(c, "full_span needs a boolean"))?;
        }
        if let Some(value) = string(c, p, "replace")? {
            chain.value = (!value.is_empty()).then_some(value);
        }
        if let Some(at) = offset {
            chain.label = at;
        }
        lettering(&d.type_name, &mut chain.lettering)?;
        let mut result = json!({"id":id, "offset":chain.label, "replace":chain.value, "lettering":chain.lettering});
        if chain.retained_measure.is_some() {
            result["full_span"] = json!(chain.full_span);
        }
        s.model_mut().elements.insert(id, Element::Dimension3D(d));
        return Ok(result);
    }
    if p.get("full_span").is_some() {
        return Err(bad(c, "full_span requires a projected dimension chain"));
    }
    let Some(Element::Dimension(d)) = s.model.elements.get(id) else {
        return Err(bad(c, format!("{} {id} isn't a dimension", s.model.elements.get(id).map_or("nothing", |e| e.category()))));
    };
    let mut d = d.clone();
    let count = s.model.dimension_labels(&d).len();
    if offset.is_some() || p.get("lettering").is_some() {
        if !matches!(d.kind, DimKind::Aligned | DimKind::Linear) {
            return Err(bad(c, "individual position and lettering require a linear or aligned dimension"));
        }
        let i = match segment {
            None if count == 1 => 0,
            Some(i) if i.fract() == 0. && i >= 0. && (i as usize) < count => i as usize,
            _ => return Err(bad(c, "choose a segment to edit its number")),
        };
        let mut st = d.texts.iter().find(|t| t.segment == i).cloned().unwrap_or(SegmentText { segment: i, ..Default::default() });
        if let Some(at) = offset {
            st.offset = at;
        }
        lettering(&d.type_name, &mut st.lettering)?;
        d.texts.retain(|t| t.segment != i);
        if !st.is_empty() {
            d.texts.push(st);
            d.texts.sort_by_key(|t| t.segment);
        }
    }
    let given = |key: &str| string(c, p, key);
    match segment {
        None => {
            for (key, slot) in [
                ("prefix", &mut d.prefix),
                ("suffix", &mut d.suffix),
                ("above", &mut d.above),
                ("below", &mut d.below),
                ("replace", &mut d.replace),
            ] {
                if let Some(t) = given(key)? {
                    *slot = t;
                }
            }
        }
        Some(i) if i.fract() == 0.0 && i >= 0.0 && (i as usize) < count => {
            let i = i as usize;
            let mut st = d.texts.iter().find(|t| t.segment == i).cloned().unwrap_or(SegmentText { segment: i, ..SegmentText::default() });
            for (key, slot) in [
                ("prefix", &mut st.prefix),
                ("suffix", &mut st.suffix),
                ("above", &mut st.above),
                ("below", &mut st.below),
                ("replace", &mut st.replace),
            ] {
                if let Some(t) = given(key)? {
                    *slot = t;
                }
            }
            d.texts.retain(|t| t.segment != i);
            if !st.is_empty() {
                d.texts.push(st);
                d.texts.sort_by_key(|t| t.segment);
            }
        }
        Some(i) => return Err(bad(c, format!("dimension {id} has segments 0 to {}, not {i}", count.saturating_sub(1)))),
    }
    let labels = s.model.dimension_labels(&d);
    s.model_mut().elements.insert(id, Element::Dimension(d));
    Ok(json!({"id": id, "labels": labels}))
}

pub(super) fn dimension_type(s: &mut Session, p: &Value) -> R {
    use crate::dims::DimensionType;
    let c = "dimension_type";
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.dimension_types, "fonts": crate::text::families()}));
    };
    let exists = s.model.dimension_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.standard_locked() && !s.model.adopt_dimension_types {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    if writes && s.model.adopt_dimension_types {
        let standard = s.model.standard_dimension_type_name();
        return Err(bad(
            c,
            format!(
                "the project adopts the dimension type of the technical standard `{}` (`{standard}`): a dimension type can't be \
                 changed while Adopt Dimensions & Annotations is on. Change the standard (`custom_standard` for one of the \
                 project's), or turn it off: `standard {{\"adopt_dimension_types\": false}}`",
                s.model.standard().short_name()
            ),
        ));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| match e {
            Element::Dimension(d) => d.type_name == name,
            Element::Dimension3D(d) => d.type_name == name,
            _ => false,
        }) {
            return Err(bad(c, format!("dimension {id} is of `{name}`; give it another type first")));
        }
        if m.dimension_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no dimension type `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.dimension_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.dimension_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no dimension type `{like}` to start from")))?
        }
        (None, None) => DimensionType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: DimensionType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `dimension_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.dimension_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a dimension type `{to}`")));
            }
            m.dimension_types.remove(&name);
            rename_entry(m, &LibKind::DimensionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.dimension_types.get(&name) != Some(&t) {
        m.dimension_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

// Project readers accept the old marker spellings. Commands only consume the current
// fields. Inspect the records themselves, never the user's bindings or input names.
pub(super) fn check_heading_fields(c: &str, p: &Value) -> Result<(), String> {
    if p.get("start_family").is_some() || p.get("end_family").is_some() {
        return Err(bad(c, "use start_object and end_object for section markers"));
    }
    if ["symbol", "marker", "start_marker", "end_marker"].iter().any(|key| p[*key] == "annotation_family") {
        return Err(bad(c, "use annotation_object for the marker"));
    }
    let heading = &p["heading"];
    if heading.get("family").is_some() {
        return Err(bad(c, "use object for the heading"));
    }
    for object in [&heading["object"], &p["start_object"], &p["end_object"]] {
        if ["family", "type", "params"].iter().any(|key| object.get(*key).is_some()) {
            return Err(bad(c, "use name, variant and values for a heading object"));
        }
    }
    Ok(())
}

pub(super) fn grid_type(s: &mut Session, p: &Value) -> R {
    use crate::grids::GridType;
    let c = "grid_type";
    check_heading_fields(c, p)?;
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({
            "types": s.model.grid_types,
            "patterns": s.model.line_patterns,
            "fonts": crate::text::families(),
        }));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m.elements.iter().find(|(_, e)| matches!(e, Element::Grid(g) if g.type_name == name)) {
            return Err(bad(c, format!("grid {id} is of `{name}`; give it another type first")));
        }
        if !m.grid_types.contains_key(&name) {
            return Err(bad(c, format!("there's no grid type `{name}`")));
        }
        if m.grid_types.len() <= 1 {
            return Err(bad(c, "it's the last grid type: a grid needs one; make another first"));
        }
        m.grid_types.remove(&name);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.grid_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.grid_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no grid type `{like}` to start from")))?
        }
        (None, None) => GridType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`color` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: GridType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `grid_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.grid_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a grid type `{to}`")));
            }
            m.grid_types.remove(&name);
            rename_entry(m, &LibKind::GridType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name, &m.line_patterns).map_err(|e| bad(c, e))?;
    if m.grid_types.get(&name) != Some(&t) {
        m.grid_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

/// The annotation objects a heading may name, with their types and parameters.
pub(super) fn heading_objects(m: &Model) -> Value {
    json!(
        m.objects
            .iter()
            .filter(|(_, f)| f.is_annotation())
            .map(|(name, f)| json!({
                "name": name,
                "types": f.types.keys().collect::<Vec<_>>(),
                "parameters": f.parameters.iter().map(|p| json!({
                    "name": p.name,
                    "text": p.kind.text(),
                    "instance": p.instance,
                })).collect::<Vec<_>>(),
            }))
            .collect::<Vec<_>>()
    )
}

pub(super) fn section_type(s: &mut Session, p: &Value) -> R {
    use crate::headings::SectionType;
    let c = "section_type";
    check_heading_fields(c, p)?;
    let Some(name) = name_param(c, p, "name")? else {
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.section_types.keys().filter(|n| s.model.section_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.section_types, "fonts": crate::text::families(),
            "objects": heading_objects(&s.model), "owned": owned
        }));
    };
    let exists = s.model.section_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_section_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "section type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Section(v) if v.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("section {id} is of `{name}`; give it another type first")));
        }
        if !m.section_types.contains_key(&name) {
            return Err(bad(c, format!("there's no section type `{name}`")));
        }
        if m.section_types.len() <= 1 {
            return Err(bad(c, "it's the last section type: a section needs one; make another first"));
        }
        m.section_types.remove(&name);
        m.standard_section_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.section_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.section_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no section type `{like}` to start from")))?
        }
        (None, None) => SectionType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SectionType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `section_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.section_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a section type `{to}`")));
            }
            m.section_types.remove(&name);
            rename_entry(m, &LibKind::SectionType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.section_types.get(&name) != Some(&t) {
        m.section_types.insert(name.clone(), t.clone());
    }
    m.standard_section_type_changed(&name, Some(&t));
    let owned = m.standard_definition().section_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn elevation_type(s: &mut Session, p: &Value) -> R {
    use crate::headings::ElevationType;
    let c = "elevation_type";
    check_heading_fields(c, p)?;
    let Some(name) = name_param(c, p, "name")? else {
        let definition = s.model.standard_definition();
        let owned: Vec<&String> = definition.elevation_types.keys().filter(|n| s.model.elevation_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": s.model.elevation_types, "fonts": crate::text::families(),
            "objects": heading_objects(&s.model), "owned": owned
        }));
    };
    let exists = s.model.elevation_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_elevation_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "elevation type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Elevation(v) if v.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("elevation {id} is of `{name}`; give it another type first")));
        }
        if !m.elevation_types.contains_key(&name) {
            return Err(bad(c, format!("there's no elevation type `{name}`")));
        }
        if m.elevation_types.len() <= 1 {
            return Err(bad(c, "it's the last elevation type: an elevation needs one; make another first"));
        }
        m.elevation_types.remove(&name);
        m.standard_elevation_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.elevation_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.elevation_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no elevation type `{like}` to start from")))?
        }
        (None, None) => ElevationType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: ElevationType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `elevation_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.elevation_types.contains_key(&to) {
                return Err(bad(c, format!("there's already an elevation type `{to}`")));
            }
            m.elevation_types.remove(&name);
            rename_entry(m, &LibKind::ElevationType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.elevation_types.get(&name) != Some(&t) {
        m.elevation_types.insert(name.clone(), t.clone());
    }
    m.standard_elevation_type_changed(&name, Some(&t));
    let owned = m.standard_definition().elevation_types.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn spot(s: &mut Session, p: &Value) -> R {
    let c = "spot";
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let host = match (id_opt(c, p, "host")?, m.plan_level(view)) {
        (Some(h), _) => Some(h),
        (None, Some(level)) => Some(m.guid(m.spot_host(level, at).ok_or_else(|| {
            let place = format!("[{}, {}] on {}", at.0, at.1, level_name(m, level));
            bad(c, format!("nothing to read at {place}; place it on a floor, a roof, a stair, a wall or a column"))
        })?)),
        (None, None) => None,
    };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.spot_elevation_types.contains_key(&t) => Some(t),
        Some(t) => {
            return Err(bad(c, format!("there's no spot elevation type `{t}`; `spot_elevation_type` lists them")));
        }
        None if m.adopt_dimension_types => m.adopted_spot_type_name(),
        None => None,
    };
    let sp = Spot { host, origin: origin_param(c, p)?, type_name, ceiling: ceiling_param(c, m, p, view)?, ..Spot::new(m.guid(view), at) };
    let elevation = m.spot_reads(&sp).map(hundredth);
    let text = m.elevation_text(&sp);
    let heading_text = m.spot_heading_text(&sp);
    let type_name = sp.type_name.clone().or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned());
    let host = host.and_then(|h| m.elements.id(h));
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(json!({"id": id, "elevation": elevation, "text": text, "heading_text": heading_text, "type": type_name, "host": host}))
}

/// Whether a drawing whose file says it is drawn at `scale` mm to its unit, its middle at `middle` in that unit, looks like map
/// coordinates in a unit its file gets wrong: its file says inches or feet, and its middle is more than 50 000 units off its
/// origin (a civil drawing in metres whose header was left at AutoCAD's imperial default). Some(true) for inches, which
/// map coordinates never are; Some(false) for feet, which US State Plane coordinates are.
pub(super) fn looks_like_map(scale: Option<f64>, middle: P2) -> Option<bool> {
    let far = middle.0.abs().max(middle.1.abs()) > 50_000.0;
    match scale {
        Some(k) if far && (k - 25.4).abs() < 1e-6 => Some(true),
        Some(k) if far && (k - 304.8).abs() < 0.01 => Some(false),
        _ => None,
    }
}

/// The scale an import whose units are auto reads a drawing at, and a note when it isn't its file's: a file that says inches
/// for map coordinates (`looks_like_map`) is read in the unit of the active site's map system, else in metres; one that says
/// feet, in the map system's unit when that is metric. Else its file's.
pub(super) fn auto_scale(m: &Model, scale: Option<f64>, unit: &str, middle: P2) -> (f64, Option<String>) {
    let file = scale.unwrap_or(1.0);
    let unit = spelled(unit);
    let info = m.site().map();
    let (k, why) = match (looks_like_map(scale, middle), &info) {
        // Inches, or feet where the map system is metric: the map system's unit.
        (Some(inches), Some(i)) if inches || i.mm() >= 1000.0 => {
            (i.mm(), format!("{}s, the unit of the project's map system ({})", i.unit, i.name))
        }
        (Some(true), _) => (1000.0, "metres, as map coordinates are".to_string()),
        _ => return (file, None),
    };
    if (k - file).abs() < 1e-9 {
        return (file, None);
    }
    let note = format!(
        "its file says its units are {unit}, but its coordinates are map coordinates: read in {why}; give `units` to read it otherwise"
    );
    (k, Some(note))
}

/// A unit's short name (`in`, `ft`) as a sentence says it.
pub(super) fn spelled(unit: &str) -> &str {
    match unit {
        "in" => "inches",
        "ft" => "feet",
        "mm" => "millimetres",
        "cm" => "centimetres",
        "m" => "metres",
        u => u,
    }
}

/// Why something far off can't come in where its coordinates put it, and what to do.
pub(super) fn far_message(here: [f64; 3]) -> String {
    format!(
        "where its coordinates put it, by the active location, is {:.0}, {:.0} mm from the internal origin, past the {MAX_COORD} mm \
         a model reaches: set the location (`location`, `specify_coordinates`) or give `acquire: true`, which sets it from the \
         file so it lands at the origin",
        here[0], here[1]
    )
}

/// What `origin` names: the Project Base Point unless it says the Survey Point.
pub(super) fn origin_param(c: &str, p: &Value) -> Result<crate::coordinates::Origin, String> {
    use crate::coordinates::Origin;
    let key = if p.get("elevation_base").is_some() { "elevation_base" } else { "origin" };
    match string(c, p, key)? {
        None => Ok(Origin::Base),
        Some(t) => Origin::parse(&t).ok_or_else(|| bad(c, format!("`{key}` is {}, not `{t}`", Origin::NAMES))),
    }
}

/// A spot coordinate: in a plan, the north and east of a point, and its elevation, as its type says.
pub(super) fn spot_coordinate(s: &mut Session, p: &Value) -> R {
    let c = "spot_coordinate";
    only(c, p, &["at", "view", "ceiling", "origin", "type", "host", "end", "leader", "shoulder"])?;
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let Some(level) = m.plan_level(view) else {
        return Err(bad(c, "a spot coordinate reads north and east: place it in a plan"));
    };
    // Without `origin`, the shared coordinates: what a spot coordinate is for once the project stands somewhere.
    let origin = if absent(p.get("origin")) { crate::coordinates::Origin::Survey } else { origin_param(c, p)? };
    let type_name = match name_param(c, p, "type")? {
        Some(t) if m.spot_coordinate_types.contains_key(&t) => t,
        Some(t) => return Err(bad(c, format!("there's no spot coordinate type `{t}`; `spot_coordinate_type` lists them"))),
        None => crate::spots::default_type(&m.spot_coordinate_types, origin)
            .cloned()
            .ok_or_else(|| bad(c, "the project has no spot coordinate type; make one with `spot_coordinate_type`"))?,
    };
    // What it stands on, for its elevation: the element given, else what is at its point, else nothing (the level's).
    let host = match id_opt(c, p, "host")? {
        Some(h) => Some(m.guid(h)),
        None => m.spot_host(level, at).map(|h| m.guid(h)),
    };
    let sp = Spot {
        host,
        coordinate: true,
        type_name: Some(type_name.clone()),
        leader: flag_or(c, p, "leader", true)?,
        shoulder: flag_or(c, p, "shoulder", true)?,
        end: point_opt(c, p, "end")?,
        ceiling: ceiling_param(c, m, p, view)?,
        ..Spot::new(m.guid(view), at)
    };
    let read = m.spot_coordinate(&sp);
    let text = m.spot_coordinate_text(&sp);
    let host = host.and_then(|h| m.elements.id(h));
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(json!({"id": id, "type": type_name, "east": read.map(|(e, _)| hundredth(e)), "north": read.map(|(_, n)| hundredth(n)),
        "text": text, "host": host}))
}

pub(super) fn north_arrow(s: &mut Session, p: &Value) -> R {
    let c = "north_arrow";
    only(c, p, &["at", "view"])?;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, &s.model, p, false)?;
    let arrow = crate::model::NorthArrow { view: s.model.guid(view), at };
    let id = s.model_mut().insert(Element::NorthArrow(arrow));
    Ok(json!({"id": id}))
}

pub(super) fn spot_coordinate_type(s: &mut Session, p: &Value) -> R {
    use crate::spots::SpotCoordinateType;
    let c = "spot_coordinate_type";
    let Some(name) = name_param(c, p, "name")? else {
        return Ok(json!({"types": s.model.spot_coordinate_types, "fonts": crate::text::families()}));
    };
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Spot(sp) if sp.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("spot coordinate {id} is of `{name}`; give it another type first")));
        }
        if m.spot_coordinate_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no spot coordinate type `{name}`")));
        }
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.spot_coordinate_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m
            .spot_coordinate_types
            .get(&like)
            .cloned()
            .ok_or_else(|| bad(c, format!("there's no spot coordinate type `{like}` to start from")))?,
        (None, None) => SpotCoordinateType::default(),
    };
    // What it is, with the values given over it, read as a file reads one: a key it hasn't is an error.
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "leader_color" | "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                "origin" if value.is_string() => {
                    let t = value.as_str().unwrap_or_default();
                    let origin = crate::coordinates::Origin::parse(t)
                        .ok_or_else(|| bad(c, format!("`origin` is {}, not `{t}`", crate::coordinates::Origin::NAMES)))?;
                    o.insert(key.clone(), json!(origin));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SpotCoordinateType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `spot_coordinate_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.spot_coordinate_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a spot coordinate type `{to}`")));
            }
            m.spot_coordinate_types.remove(&name);
            rename_entry(m, &LibKind::SpotCoordinateType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.spot_coordinate_types.get(&name) != Some(&t) {
        m.spot_coordinate_types.insert(name.clone(), t.clone());
    }
    Ok(json!({"name": name, "type": t}))
}

pub(super) fn spot_elevation_type(s: &mut Session, p: &Value) -> R {
    use crate::elevation_types::SpotElevationType;
    let c = "spot_elevation_type";
    check_heading_fields(c, p)?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let definition = m.standard_definition();
        let owned: Vec<&String> = definition.spot_elevations.keys().filter(|n| m.spot_elevation_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": m.spot_elevation_types, "fonts": crate::text::families(),
            "objects": heading_objects(m), "owned": owned
        }));
    };
    let exists = s.model.spot_elevation_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_spot_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "spot elevation type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) = m
            .elements
            .iter()
            .find(|(_, e)| matches!(e, Element::Spot(sp) if !sp.coordinate && sp.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("spot elevation {id} is of `{name}`; give it another type first")));
        }
        if m.spot_elevation_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no spot elevation type `{name}`")));
        }
        m.standard_spot_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.spot_elevation_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => m
            .spot_elevation_types
            .get(&like)
            .cloned()
            .ok_or_else(|| bad(c, format!("there's no spot elevation type `{like}` to start from")))?,
        (None, None) => SpotElevationType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: SpotElevationType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `spot_elevation_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.spot_elevation_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a spot elevation type `{to}`")));
            }
            m.spot_elevation_types.remove(&name);
            rename_entry(m, &LibKind::SpotElevationType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.spot_elevation_types.get(&name) != Some(&t) {
        m.spot_elevation_types.insert(name.clone(), t.clone());
    }
    m.standard_spot_type_changed(&name, Some(&t));
    let owned = m.standard_definition().spot_elevations.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

pub(super) fn level_type(s: &mut Session, p: &Value) -> R {
    use crate::elevation_types::LevelType;
    let c = "level_type";
    check_heading_fields(c, p)?;
    let Some(name) = name_param(c, p, "name")? else {
        let m = &s.model;
        let definition = m.standard_definition();
        let owned: Vec<&String> = definition.level_heads.keys().filter(|n| m.level_types.contains_key(*n)).collect();
        return Ok(json!({
            "types": m.level_types, "fonts": crate::text::families(),
            "objects": heading_objects(m), "owned": owned
        }));
    };
    let exists = s.model.level_types.contains_key(&name);
    let writes = p.as_object().is_some_and(|o| o.keys().any(|k| k != "name")) || !exists;
    if writes && s.model.adopt_dimension_types {
        let wanted = s.model.adopted_level_type_name().unwrap_or_default();
        return Err(bad(c, adopted_type_lock(&s.model, "level type", &wanted)));
    }
    if writes && s.model.standard_locked() {
        return Err(bad(c, standard_types_lock(&s.model)));
    }
    let m = s.model_mut();
    if flag(c, p, "delete")? {
        if let Some((id, _)) =
            m.elements.iter().find(|(_, e)| matches!(e, Element::Level(l) if l.type_name.as_deref() == Some(name.as_str())))
        {
            return Err(bad(c, format!("level {id} is of `{name}`; give it another type first")));
        }
        if m.level_types.remove(&name).is_none() {
            return Err(bad(c, format!("there's no level type `{name}`")));
        }
        m.standard_level_type_changed(&name, None);
        return Ok(json!({"deleted": name}));
    }
    let t = match (m.level_types.get(&name), name_param(c, p, "like")?) {
        (Some(t), _) => t.clone(),
        (None, Some(like)) => {
            m.level_types.get(&like).cloned().ok_or_else(|| bad(c, format!("there's no level type `{like}` to start from")))?
        }
        (None, None) => LevelType::default(),
    };
    let mut v = serde_json::to_value(&t).map_err(|e| bad(c, e.to_string()))?;
    let mut font = None;
    if let Some(o) = v.as_object_mut() {
        for (key, value) in p.as_object().into_iter().flatten() {
            match key.as_str() {
                "name" | "like" | "rename" | "delete" => {}
                "font" => font = name_param(c, p, "font")?,
                "text_color" if !value.is_null() => {
                    let rgb =
                        colour(value).ok_or_else(|| bad(c, format!("`{key}` is \"#rrggbb\" or [r, g, b], each 0 to 255, not {value}")))?;
                    o.insert(key.clone(), json!(rgb));
                }
                _ => {
                    o.insert(key.clone(), value.clone());
                }
            }
        }
    }
    let mut t: LevelType = serde_json::from_value(v).map_err(|e| bad(c, e.to_string()))?;
    if let Some(f) = font.filter(|f| !f.trim().eq_ignore_ascii_case(t.font.trim())) {
        t.font = crate::text::known(&f)
            .ok_or_else(|| bad(c, format!("this system has no font `{f}`; `level_type` without `name` lists them")))?;
    }
    let name = match name_param(c, p, "rename")? {
        Some(to) if to != name => {
            if m.level_types.contains_key(&to) {
                return Err(bad(c, format!("there's already a level type `{to}`")));
            }
            m.level_types.remove(&name);
            rename_entry(m, &LibKind::LevelType, &name, &to);
            to
        }
        _ => name,
    };
    t.check(&name).map_err(|e| bad(c, e))?;
    if m.level_types.get(&name) != Some(&t) {
        m.level_types.insert(name.clone(), t.clone());
    }
    m.standard_level_type_changed(&name, Some(&t));
    let owned = m.standard_definition().level_heads.contains_key(&name);
    Ok(json!({"name": name, "type": t, "owned": owned}))
}

/// A spot slope: in a plan, how steeply the top of the floor or roof at `at` (or `host`) falls there, and which way.
pub(super) fn spot_slope(s: &mut Session, p: &Value) -> R {
    let c = "spot_slope";
    let m = &s.model;
    let at = point_req(c, p, "at")?;
    let view = view_param(c, m, p, false)?;
    let level = m.plan_level(view).ok_or_else(|| bad(c, "a spot slope reads a floor's or a roof's top: place it in a plan"))?;
    let tops = |id: &Id| matches!(m.elements.get(*id), Some(Element::Floor(_) | Element::Roof(_)));
    let host = match id_opt(c, p, "host")? {
        Some(h) => m.elements.id(h),
        None => m.spot_host(level, at),
    };
    let host = host.filter(tops).ok_or_else(|| {
        let place = format!("[{}, {}] on {}", at.0, at.1, level_name(m, level));
        bad(c, format!("no slope to read at {place}; place it on a floor or a roof"))
    })?;
    let sp = Spot { host: Some(m.guid(host)), slope: true, ceiling: ceiling_param(c, m, p, view)?, ..Spot::new(m.guid(view), at) };
    let read = m.spot_slope(&sp);
    let id = s.model_mut().insert(Element::Spot(sp));
    Ok(
        json!({"id": id, "host": host, "slope": read.map(|(f, _)| hundredth(f)), "toward": read.and_then(|(_, d)| d).map(|d| [hundredth(d.0), hundredth(d.1)])}),
    )
}
