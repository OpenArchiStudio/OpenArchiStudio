//! Doors and windows in their wall. A script lays one on the wall's face: x along it, y up, z into it, its plan turned out of
//! it. The object stands upright in the middle of the wall, y out of it, so one quarter turn fits the body and none the plan.
use super::*;
use crate::{Opening, OpeningKind, Part};

/// The wall's thickness, by a name the scripts' formulas can hold.
pub(super) const WALL: &str = "Wall_Thickness";
/// How deep in the wall it sits.
pub(crate) const REVEAL: &str = "Reveal";
/// Where the plane it is drawn on lies, out of the middle of the wall.
pub(super) const FACE: &str = "Face";
/// What parts call the thickness of their frame.
pub(super) const FRAME: &str = "gs_frame_thk";
/// The wall of a part that stands in none.
const THICKNESS: f64 = 200.;

/// How thick the frame is where the project says other than the part's own parameter for it does.
pub(crate) fn frame_depth(opening: &Opening, scripts: &source::Scripts) -> Option<f64> {
    let own = scripts.fields.get(FRAME).map(|(_, mm)| *mm);
    opening.frame_depth_mm.filter(|mm| own.is_none_or(|own| (own - mm).abs() > 0.01))
}

/// What a part says of its place, unless a project does.
pub(super) fn told(part: &Part) -> [(&'static str, f64); 2] {
    let own = |value: fn(&Opening) -> Option<f64>, other: f64| part.opening.as_ref().and_then(value).unwrap_or(other);
    [(WALL, own(|o| o.wall_thickness_mm, THICKNESS)), (REVEAL, own(|o| o.reveal_mm, 0.))]
}

/// What a script reads of the wall by `name`, in metres.
pub(super) fn known(part: &Part, name: &str) -> Option<f64> {
    let known = told(part).into_iter().zip([gdl::WALL_THICKNESS, gdl::WALL_REVEAL]).find(|(_, reads)| reads.contains(&name))?;
    Some(known.0.1 / 1000.)
}

/// Give the scripts their wall as inputs, save those `held` at the values the project has.
pub(super) fn inputs(b: &mut Builder, part: &Part, held: &BTreeSet<String>) -> Result<()> {
    for ((name, mm), reads) in told(part).into_iter().zip([gdl::WALL_THICKNESS, gdl::WALL_REVEAL]) {
        let value = if held.contains(name) {
            (mm / 1000.).to_string()
        } else {
            b.input(name, "length", json!(mm))?;
            format!("({name} / 1000)")
        };
        for read in reads {
            b.vars.insert((*read).into(), value.clone());
        }
    }
    Ok(())
}

/// An opening whose master delegates both drawing and settings to a macro.
pub(super) fn delegates_sizes(scripts: &source::Scripts) -> bool {
    ["VLSC", "2DSC", "3DSC"].iter().all(|role| scripts.by_role.get(*role).is_none_or(|script| script.trim().is_empty()))
        && scripts.fields.iter().any(|(name, (kind, _))| name.starts_with("ac_") && *kind == "length")
        && scripts.by_role.get("1DSC").is_some_and(|master| words(master).any(|word| word.eq_ignore_ascii_case("call")))
}

/// Every input of an opening of its own, for one that keeps them all.
pub(super) fn whole() -> BTreeSet<String> {
    ["Width", "Height", REVEAL, WALL].map(String::from).into()
}

pub(super) fn face(part: &Part, depth: &str) -> String {
    let turned = part.opening.as_ref().is_some_and(|o| o.reveal_side == Some(true));
    if turned { format!("{REVEAL} + ({depth}) - Wall Thickness / 2") } else { format!("Wall Thickness / 2 - {REVEAL}") }
}

/// Both directions of a size edit gave the same result. Keep the placement's
/// other inputs and require the very same visibility and edit rules for the two
/// dimensions. Their common lower bound is the larger of the two minima.
pub(super) fn paired(original: &Value, mut next: Value, limits: [String; 2]) -> Option<Value> {
    if original["view_bindings"] != next["view_bindings"] {
        return None;
    }
    let fields = original["parameters"].as_array()?;
    for field in next["parameters"].as_array()? {
        let kept = fields.iter().find(|p| p["name"] == field["name"])?;
        if ["kind", "value", "formula"].iter().any(|&key| kept[key] != field[key]) {
            return None;
        }
    }
    let at = |name: &str| fields.iter().position(|p| p["name"] == name && p["kind"] == "length" && p["formula"].is_null());
    let (a, b) = (at("Width")?, at("Height")?);
    if fields[a]["value"].as_f64()? != fields[b]["value"].as_f64()? {
        return None;
    }
    let read = |field: &Value, limit: &str| {
        let mut input = if field["input"].is_null() { serde_json::Map::new() } else { field["input"].as_object()?.clone() };
        input.remove("id");
        let minimum = match input.remove("min_expr") {
            Some(v) => v.as_str()?.to_owned(),
            None => String::new(),
        };
        if !limit.is_empty() && minimum != format!("({limit})*1000") {
            return None;
        }
        Some((input, minimum))
    };
    let (left, x) = read(&fields[a], &limits[0])?;
    let (right, y) = read(&fields[b], &limits[1])?;
    if left != right || left.contains_key("locked") || left.contains_key("choices") {
        return None;
    }
    let mut fields = fields.clone();
    if x != y && !y.is_empty() {
        let bound = if x.is_empty() { y } else { format!("max({x},{y})") };
        if bound.chars().count() > openarchistudio_oas::formula::MAX_FORMULA {
            return None;
        }
        if fields[a]["input"].is_null() {
            fields[a]["input"] = json!({"id":"a"});
        }
        fields[a]["input"]["min_expr"] = json!(bound);
    }
    fields[b] = json!({"name":"Height", "kind":"length", "formula":"Width"});
    next["parameters"] = Value::Array(fields);
    Some(next)
}

#[test]
fn opening_master_paired_axes_keep_both_minima_and_respect_access() {
    let mut def = json!({"parameters":[
        {"name":"Width","kind":"length","value":750,"input":{"id":"a","min_expr":"(x)*1000"}},
        {"name":"Height","kind":"length","value":750,"input":{"id":"b","min_expr":"(y)*1000"}}
    ]});
    let limits = || ["x".to_owned(), "y".to_owned()];
    let joined = paired(&def, def.clone(), limits()).unwrap();
    assert_eq!(joined["parameters"][0]["input"]["min_expr"], "max((x)*1000,(y)*1000)");
    assert_eq!(joined["parameters"][1]["formula"], "Width");
    assert!(paired(&def, def.clone(), ["x".into(), "other".into()]).is_none());
    let fixed = def.clone();
    def["view_bindings"] = json!({"Show":{"library":"screen","field":"grille","kind":"yesno","plan":false}});
    def["parameters"].as_array_mut().unwrap().push(json!({"name":"Show","kind":"number","formula":"1"}));
    def["forms"] = json!([{"visible":"Show"}]);
    assert!(paired(&def, fixed, limits()).is_none());
    let live = paired(&def, def.clone(), limits()).unwrap();
    assert_eq!(live["view_bindings"], def["view_bindings"]);
    assert_eq!(live["forms"][0]["visible"], "Show");
    def["parameters"][1]["input"]["locked"] = json!("1");
    assert!(paired(&def, def.clone(), limits()).is_none());
}

pub(super) fn is_window(part: &Part) -> bool {
    match part.opening.as_ref().and_then(|o| o.kind.as_ref()) {
        Some(kind) => matches!(kind, OpeningKind::Window),
        None => part.signature == "WSYM",
    }
}

/// Turn what the scripts drew into a door or a window: its hole, its sizes and where it sits in the wall. `depth` is how
/// thick its frame is, in millimetres. An input `held` when the scripts ran can't be another one now.
pub(super) fn stand(def: &mut Value, part: &Part, depth: &str, held: &BTreeSet<String>, sources: [Option<String>; 2]) -> Result<()> {
    let window = is_window(part);
    def["category"] = json!(if window { "window" } else { "door" });
    let list = def["parameters"].as_array_mut().ok_or("missing parameters")?;
    // The wall says how thick it is, not whoever places a door in it.
    list.retain(|p| p["name"] != WALL);
    let [_, (_, reveal)] = told(part);
    let [width, height] = sources;
    let sizes = [("Width", part.sizes_mm.get("A"), width), ("Height", part.sizes_mm.get("B"), height), (REVEAL, Some(&reveal), None)];
    for (name, mm, source) in sizes {
        let mm = mm.filter(|mm| name == REVEAL || **mm > 0.).ok_or("an opening without a size")?;
        if held.contains(name) {
            list.push(json!({"name":name,"kind":"length","formula":mm.to_string()}));
        } else if let Some(input) = source
            .filter(|input| list.iter().any(|p| p["name"] == input.as_str() && p["kind"] == "length" && p["value"].as_f64() == Some(*mm)))
        {
            // The profile controls the opening itself. Use the same input for
            // the part, its nominal dimensions and the wall's clearance.
            list.retain(|p| p["name"] != name);
            list.push(json!({"name":name,"kind":"length","formula":input}));
        } else if !list.iter().any(|p| p["name"] == name) {
            list.push(json!({"name":name,"kind":"length","value":mm}));
        }
    }
    if list.len() > MAX_INPUTS {
        return Err("too many inputs for an opening".into());
    }
    let mut locals = vec![json!({"name":FACE,"formula":face(part, depth)})];
    if !held.contains(WALL) {
        locals.insert(0, json!({"name":WALL,"formula":"Wall Thickness"}));
    }
    if let Some(known) = def["locals"].as_array_mut() {
        locals.append(known);
    }
    if locals.len() > MAX_LOCALS {
        return Err("too many formulas for an opening".into());
    }
    def["locals"] = json!(locals);
    let forms = def["forms"].as_array_mut().ok_or("missing forms")?;
    // Holes of its own stand for the one every door and window has, where the inputs give it any.
    let own: Vec<_> = forms.iter().filter(|form| form["cuts"] == "host").map(|form| form["visible"].as_str()).collect();
    let tests: Option<Vec<_>> = own.iter().copied().collect();
    if forms.is_empty() || !own.is_empty() && tests.is_some() {
        if forms.len() >= MAX_FORMS {
            return Err("too many forms for an opening".into());
        }
        let hole = json!([["-Width / 2", "0"], ["Width / 2", "0"], ["Width / 2", "Height"], ["-Width / 2", "Height"]]);
        let [from, to] = through();
        let mut hole = json!({"plane":"xz","void":true,"cuts":"host","profile":hole,"from":from,"to":to});
        if let Some(tests) = tests.filter(|tests| !tests.is_empty()) {
            let tests: BTreeSet<_> = tests.into_iter().collect();
            hole["visible"] = json!(format!("not(or({}))", tests.into_iter().chain(["0"]).collect::<Vec<_>>().join(",")));
        }
        forms.insert(0, hole);
    }
    Ok(())
}

/// From one side of the wall to the other, and a little past both.
pub(super) fn through() -> [&'static str; 2] {
    ["-Wall Thickness / 2 - 2", "Wall Thickness / 2 + 2"]
}
