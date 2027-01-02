//! What `commands` has for the crates below `openarchistudio-core`, which holds the rest of it.

use crate::geom;
use crate::geom::P2;
use crate::graphics;
use crate::library::Kind as LibKind;
use crate::model::Column;
use crate::model::Component;
use crate::model::Element;
use crate::model::Floor;
use crate::model::Guid;
use crate::model::Id;
use crate::model::Level;
use crate::model::MAX_TEXT;
use crate::model::Mass;
use crate::model::Model;
use crate::model::PlanView;
use crate::model::Ramp;
use crate::model::Section;
use crate::model::Shaft;
use crate::model::Side;
use crate::model::Unbound;
use crate::model::Wall;
use crate::model::heading;
use crate::rebar;
use crate::sketch;
use crate::stairs;
use crate::walls;
pub use openarchistudio_parametric::commands::*;
use serde_json::Map;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashSet;

// ---------- parameters ----------

/// The longest an error message is, in characters: a message that repeats what it was given (a list of a hundred thousand ids)
/// is cut, and says by how much.
const MAX_MESSAGE: usize = 2000;

pub fn bad(cmd: &str, msg: impl std::fmt::Display) -> String {
    let text = format!("{cmd}: {msg}");
    match text.char_indices().nth(MAX_MESSAGE) {
        Some((cut, _)) => format!("{}… ({} more characters)", &text[..cut], text[cut..].chars().count()),
        None => text,
    }
}

pub fn absent(v: Option<&Value>) -> bool {
    matches!(v, None | Some(Value::Null))
}

pub fn string(c: &str, p: &Value, key: &str) -> Result<Option<String>, String> {
    match p.get(key) {
        v if absent(v) => Ok(None),
        Some(Value::String(s)) if s.chars().count() <= MAX_TEXT => Ok(Some(s.clone())),
        Some(v) => Err(bad(c, format!("`{key}` must be text of at most {MAX_TEXT} characters, got {v}"))),
        None => Ok(None),
    }
}

/// `walls` → `wall`: categories in any case, singular or plural.
pub fn category(s: &str) -> String {
    // `structural column` and `structural_column` are `structuralcolumn`.
    let s: String = s.to_ascii_lowercase().chars().filter(char::is_ascii_alphanumeric).collect();
    // `mass` and `switch` end in the plural's letter, and an accessory's plural isn't made by it.
    match s.as_str() {
        "mass" | "masses" => "mass".into(),
        "switch" | "switches" => "switch".into(),
        "pipeaccessory" | "pipeaccessories" => "pipeaccessory".into(),
        "scopebox" | "scopeboxes" => "scopebox".into(),
        _ => s.trim_end_matches('s').to_string(),
    }
}

// ---------- derived values ----------

/// mm² as m², to the hundredth.
pub fn m2(mm2: f64) -> f64 {
    (mm2 / 1e4).round() / 100.0
}

/// A stair's or a ramp's runs, each from its foot to its top, and where its last one ends.
pub fn runs(extra: &mut Map<String, Value>, l: &stairs::Layout) {
    let runs: Vec<[P2; 2]> = l.runs.iter().map(|r| [micron(r.start), micron(r.end())]).collect();
    extra.insert("end".into(), json!(runs.last().map(|r| r[1])));
    extra.insert("runs".into(), json!(runs));
}

/// A planar element's areas and volume as agents read them: `area_m2` (net), `openings_area_m2`,
/// `plan_area_m2` where it has a plan, and `volume_m3` (net).
fn planar_quantities(m: &Model, id: Id, extra: &mut Map<String, Value>) {
    let Some(q) = m.quantities(id) else { return };
    if m.wall(id).is_some() {
        let footprint = walls::outline(m, id);
        extra.insert("plan_perimeter".into(), json!(geom::perimeter(&footprint)));
        extra.insert("net_volume_m3".into(), json!(q.volume / 1e9));
    }
    put_quantities(&q, extra);
}

fn put_quantities(q: &crate::model::Quantities, extra: &mut Map<String, Value>) {
    extra.insert("area_m2".into(), json!(m2(q.areas.net)));
    extra.insert("openings_area_m2".into(), json!(m2(q.areas.openings)));
    if let Some(plan) = q.plan {
        extra.insert("plan_area_m2".into(), json!(m2(plan)));
    }
    extra.insert("volume_m3".into(), json!((q.volume / 1e6).round() / 1e3));
}

pub fn hundredth(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

/// A ring by its corners, to the micron, from its south-west corner.
pub fn tidy(ring: &[P2]) -> Vec<P2> {
    let mut ring: Vec<P2> = geom::corners(ring).into_iter().map(micron).collect();
    let south_west =
        ring.iter().enumerate().min_by(|(_, a), (_, b)| (a.1, a.0).partial_cmp(&(b.1, b.0)).unwrap_or(std::cmp::Ordering::Equal));
    let first = south_west.map_or(0, |(i, _)| i);
    ring.rotate_left(first);
    ring
}

/// The next in the series `taken` is numbered in: one past its largest number, "1" when there is none.
/// A series is plain numbers ("1", "2") or numbers after a prefix ("P1", "P2", "J-01"); a prefix
/// counts as a series once two marks share it and they outnumber the plain numbers, so a lone "D2"
/// among numbered doors stays an exception. Zero padding is kept ("P09" → "P10"), and the result
/// is never one already taken. A mark longer than a name may be (`MAX_TEXT`) is no part of a series.
/// The next free mark of doors (`door`) or windows.
pub(crate) fn next_mark(m: &Model, door: bool) -> String {
    next_number(m.elements.values().filter_map(|e| match e {
        Element::Door(o) if door => Some(o.mark.as_str()),
        Element::Window(o) if !door => Some(o.mark.as_str()),
        _ => None,
    }))
}

/// The next free room number.
pub(crate) fn next_room_number(m: &Model) -> String {
    next_number(m.elements.values().filter_map(|e| match e {
        Element::Room(r) => Some(r.number.as_str()),
        _ => None,
    }))
}

pub fn next_number<'a>(taken: impl Iterator<Item = &'a str>) -> String {
    Numbering::new(taken).peek()
}

/// The marks taken, for [`next_number`] asked again and again as they grow by what it gives (an import's doors and rooms):
/// each mark read once as it is taken, not every mark at each.
pub struct Numbering {
    taken: HashSet<String>,
    /// Each series by its prefix: how many marks it has, its largest number and the width its zero-padded ones keep.
    series: BTreeMap<String, (usize, u64, usize)>,
}

impl Numbering {
    pub fn new<'a>(taken: impl Iterator<Item = &'a str>) -> Numbering {
        let mut numbering = Numbering { taken: HashSet::new(), series: BTreeMap::new() };
        for t in taken {
            numbering.take(t);
        }
        numbering
    }

    /// `t` taken too.
    pub fn take(&mut self, t: &str) {
        let t = t.trim();
        self.taken.insert(t.to_string());
        if t.len() > MAX_TEXT {
            return;
        }
        let digits = t.len() - t.trim_end_matches(|c: char| c.is_ascii_digit()).len();
        let (prefix, number) = t.split_at(t.len() - digits);
        let Ok(n) = number.parse::<u64>() else { return };
        let s = self.series.entry(prefix.to_string()).or_insert((0, 0, 0));
        s.0 += 1;
        s.1 = s.1.max(n);
        if number.len() > 1 && number.starts_with('0') {
            s.2 = s.2.max(digits);
        }
    }

    /// The next number, taken.
    pub fn take_next(&mut self) -> String {
        let next = self.peek();
        self.take(&next);
        next
    }

    /// The next number: on in the series most marks are of (numbers alone, unless one with a prefix has more), past every
    /// mark taken.
    fn peek(&self) -> String {
        let plain = self.series.get("").map_or(0, |s| s.0);
        let (prefix, (_, last, width)) = self
            .series
            .iter()
            .filter(|(p, s)| p.is_empty() || (s.0 >= 2 && s.0 > plain))
            .max_by_key(|(p, s)| (s.0, s.1, std::cmp::Reverse(p.as_str())))
            .map_or(("", (0, 0, 0)), |(p, s)| (p.as_str(), *s));
        // A mark longer than a name may be starts no series, so no width passes MAX_TEXT; this keeps it so.
        let width = if prefix.is_empty() { 0 } else { width.min(MAX_TEXT) };
        let mut n = last;
        loop {
            n = n.saturating_add(1);
            let next = format!("{prefix}{n:0width$}");
            if !self.taken.contains(&next) || n == u64::MAX {
                return next;
            }
        }
    }
}

/// [`element_json_with`] without what only a drawing measures: a viewport's size on its sheet.
pub fn element_fields(m: &Model, id: Id, rooms: &crate::rooms::Rooms) -> Value {
    element_fields_of(m, id, rooms, Parts { told: true, quantities: true })
}

/// What [`element_fields_of`] works out that costs more than reading the element: a schedule asks only for what it lists.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Parts {
    /// What only a reader of the one element is told: its code check, what its board carries, how high it stands and its
    /// connectors.
    pub(crate) told: bool,
    /// Its areas and volume, measured from its solid, and what it takes of concrete, formwork and bars.
    pub(crate) quantities: bool,
}

/// [`element_fields`], of `parts` alone; the rest of its costly values are left out.
pub(crate) fn element_fields_of(m: &Model, id: Id, rooms: &crate::rooms::Rooms, parts: Parts) -> Value {
    let Some(e) = m.elements.get(id) else { return Value::Null };
    let mut extra = Map::new();
    extra.insert("id".into(), json!(id));
    extra.insert("guid".into(), json!(m.guid(id)));
    if let Some(origin) = m.source_inputs.placements.get(&m.guid(id))
        && !origin.name.is_empty()
    {
        extra.insert("library_part_name".into(), json!(origin.name));
    }
    if e.params().is_some() && m.classification.bindings.iter().any(|b| e.params().is_some_and(|v| v.contains_key(&b.parameter))) {
        let properties: Map<_, _> = m
            .parameters
            .iter()
            .filter(|(_, p)| !p.available_for.is_empty() && p.applies_to(m, e))
            .map(|(name, p)| (name.clone(), crate::parameters::value_of(m, e, name, p).cloned().unwrap_or(Value::Null)))
            .collect();
        if !properties.is_empty() {
            extra.insert("classified_properties".into(), Value::Object(properties));
        }
    }
    // Crop Region Visible, which a file leaves out while it is on.
    if let Element::Level(Level { crop_visible, .. })
    | Element::PlanView(PlanView { crop_visible, .. })
    | Element::Section(Section { crop_visible, .. })
    | Element::Elevation(Section { crop_visible, .. }) = e
    {
        extra.insert("crop_visible".into(), json!(crop_visible));
    }
    // Room Bounding, which a file leaves out while it is on.
    if let Element::Wall(Wall { room_bounding, .. })
    | Element::Column(Column { room_bounding, .. })
    | Element::StructuralColumn(Column { room_bounding, .. }) = e
    {
        extra.insert("room_bounding".into(), json!(room_bounding));
    }
    // A wall's own room measurement, which a file leaves out while the project's setting is what it follows.
    if let Element::Wall(w) = e {
        extra.insert("room_area".into(), w.room_area.map_or(Value::Null, |a| json!(a.name())));
    }
    // Its object's OmniClass number and title, where it has one.
    if let Some(o) = e.object_ref().and_then(|(f, _)| m.objects.get(f)).and_then(|f| f.omniclass.as_ref()) {
        extra.insert("omniclass".into(), json!(o));
    }
    if m.is_pinned(id) {
        extra.insert("pinned".into(), json!(true));
    }
    // A ramp, a door or a room held to the project's building code: in short, and each finding (a stair's are below).
    if parts.told && matches!(e, Element::Ramp(_) | Element::Door(_) | Element::Room(_)) {
        let outside = crate::codes::findings(m, id, e);
        let said = match outside.len() {
            0 => "Inside the rules".to_string(),
            1 => "Outside 1 rule".to_string(),
            n => format!("Outside {n} rules"),
        };
        extra.insert("code_check".into(), json!(said));
        if !outside.is_empty() {
            extra.insert("code_findings".into(), json!(outside));
        }
    }
    // Its type's and its object's GUIDs, beside their names; a framed wall's framing type's too.
    e.clone().lib_refs_mut(&mut |kind, name| {
        let key = match kind {
            LibKind::Type(c) if c == "framing" => "framing_guid",
            LibKind::Type(_) => "type_guid",
            LibKind::Object => "object_guid",
            _ => return,
        };
        if let Some(g) = m.library.guid(kind, name) {
            extra.insert(key.into(), json!(g));
        }
    });
    // The room a component is in, as Revit's Room parameter (`Rooms::component`: its object's room calculation point, else its
    // insertion point, in a room's volume): by GUID, with its number and name for schedules and tags; left out outside every room.
    if let Element::Component(c) = e
        && let Some(id) = rooms.component(c)
        && let Some(Element::Room(r)) = m.elements.get(id)
    {
        extra.insert("room".into(), json!(m.guid(id)));
        extra.insert("room_number".into(), json!(r.number));
        extra.insert("room_name".into(), json!(r.name));
    }
    // What a board's circuits load: worked out from them, never saved.
    if parts.told
        && let Some(t) = crate::electrical::board_totals(m, id)
    {
        extra.insert("installed_va".into(), json!(t.installed_va));
        extra.insert("demand_va".into(), json!(t.demand_va));
        if let Some(a) = t.current_a {
            extra.insert("current_a".into(), json!(a));
        }
    }
    // A distribution board's data, by the names of Revit's parameters, which schedules and agents read it by.
    if let Element::Component(Component { panel: Some(p), .. }) = e {
        if let Some(d) = &p.distribution {
            extra.insert("distribution_system".into(), json!(d));
        }
        if let Some(a) = p.mains {
            extra.insert("mains".into(), json!(a));
        }
        if let Some(n) = p.slots {
            extra.insert("slots".into(), json!(n));
        }
        if let Some(g) = p.supply_from {
            extra.insert("supply_from".into(), json!(g));
        }
    }
    match e {
        Element::Image(im) => {
            if let Some(p) = im.source_picture(m) {
                let (w, h) = p.size();
                extra.insert("source".into(), json!(p.name()));
                extra.insert("size".into(), json!([w, h]));
            }
            extra.insert("height".into(), json!(im.height(m)));
            if let Some([w, h]) = im.paper(m) {
                extra.insert("paper".into(), json!(format!("{} × {} mm", w.round(), h.round())));
                extra.insert("scale".into(), json!((im.width / w * 100.0).round() / 100.0));
            }
            if let Some(missing) = im.source_page(m).map(|d| d.missing_fonts()).filter(|f| !f.is_empty()) {
                extra.insert("missing_fonts".into(), json!(missing.join(", ")));
            }
            if im.external_only {
                extra.insert("missing".into(), json!(im.missing(m)));
            }
            if let Some(path) = &im.path {
                extra.insert("linked".into(), json!(path));
            }
        }
        // An annotation's view, by the sheet's number or the view's name: how `elements` says where it is.
        Element::Annotation(a) => {
            if let Some(sh) = m.sheet(a.view) {
                extra.insert("sheet".into(), json!(sh.number));
            } else if let Some(name) = m.view_name(a.view) {
                extra.insert("view_name".into(), json!(name));
            }
            if let Some(f) = m.objects.get(&a.object) {
                extra.insert("scale_with_view".into(), json!(f.scale_with_view));
                extra.insert("text_upright".into(), json!(f.text_upright));
                extra.insert("text_rotates".into(), json!(f.text_rotates));
                if let Ok(values) = m.annotation_values(a, f) {
                    if let Ok(Some([lo, hi])) = crate::object::annotation::bounds(f, &values) {
                        let size = P2(hi.0 - lo.0, hi.1 - lo.1);
                        extra.insert("size".into(), json!([size.0, size.1]));
                        let sheet = m.sheet(a.view).is_some();
                        let k = if sheet || !f.scale_with_view { 1.0 } else { graphics::scale_of(m, a.view) };
                        extra.insert("size_model".into(), json!([size.0 * k, size.1 * k]));
                    }
                    extra.insert("values".into(), values_json(values));
                }
            }
        }
        Element::CadImport(ci) => {
            if let Some(cad) = m.cads.get(&ci.cad) {
                extra.insert("source".into(), json!(cad.source()));
                extra.insert("entities".into(), json!(cad.dxf().entities.len()));
                extra.insert("layers".into(), json!(cad.dxf().layers.len()));
                extra.insert("unit".into(), json!(cad.dxf().unit));
                if let Some(path) = cad.path() {
                    extra.insert("linked".into(), json!(path));
                }
            }
            if let Some(b) = m.cad_box(id) {
                extra.insert("extents".into(), json!(b));
            }
        }
        Element::PropertyLine(pl) => {
            extra.insert("area_m2".into(), json!(m2(geom::area(&pl.points).abs())));
            extra.insert("perimeter_m".into(), json!((geom::perimeter(&pl.points) / 10.0).round() / 100.0));
            // From north on the map, where the project lies on one turned.
            let rotation = m.georeference.as_ref().map_or(0.0, |g| g.rotation);
            let segments: Vec<Value> = geom::ring_edges(&pl.points)
                .map(|(a, b)| {
                    let (bearing, azimuth) = crate::site::bearing(a, b, rotation);
                    json!({"from": a, "to": b, "length": hundredth(a.dist(b)), "bearing": bearing, "azimuth": azimuth})
                })
                .collect();
            extra.insert("segments".into(), json!(segments));
        }
        Element::Shell(sh) => extra.extend(shell_measured(m, sh)),
        Element::Morph(s) => extra.extend(morph_measured(m, s)),
        Element::Toposolid(t) => {
            let (lo, hi) = m.toposolid_range(t);
            let thickness = m.toposolid_thickness(t);
            extra.insert("area_m2".into(), json!(m2(geom::area(&t.boundary).abs())));
            extra.insert("volume_m3".into(), json!((m.toposolid_volume(t) / 1e6).round() / 1e3));
            extra.insert("top".into(), json!([hundredth(lo), hundredth(hi)]));
            extra.insert("bottom".into(), json!([hundredth(lo - thickness), hundredth(hi - thickness)]));
            extra.insert("thickness".into(), json!(thickness));
            extra.insert("interval".into(), json!(t.interval));
            // Where its top's model pattern starts and how far it's turned: shown at their defaults too, to be set by modify.
            extra.insert("pattern_origin".into(), json!(t.pattern_origin));
            extra.insert("pattern_angle".into(), json!(t.pattern_angle));
        }
        Element::RoomSeparator(rs) => {
            extra.insert("length".into(), json!(hundredth(rs.start.dist(rs.end))));
        }
        Element::Rebar(rb) => {
            let length = rebar::length(&rb.path);
            extra.insert("length".into(), json!(hundredth(length)));
            extra.insert("weight_kg".into(), json!((rebar::weight_kg(rb.diameter, length) * 1000.0).round() / 1000.0));
            // Its mark among its host's bars, its host's mark, and its shape (`steel.rs`).
            for (key, value) in crate::steel::describe(m, rooms.takeoff(), id, rb) {
                extra.insert(key.into(), value);
            }
        }
        Element::PointCloud(pc) => {
            // Shown at their defaults too, to be set by modify.
            extra.insert("transparency".into(), json!(pc.transparency));
            extra.insert("visible".into(), json!(pc.visible));
            if let Some(cloud) = m.clouds.get(&pc.cloud) {
                extra.insert("points".into(), json!(cloud.len()));
                extra.insert("source".into(), json!(cloud.source()));
                if !cloud.stations().is_empty() {
                    extra.insert("stations".into(), json!(cloud.stations()));
                }
            }
        }
        Element::Wall(w) => {
            let axis = w.axis();
            extra.insert("length".into(), json!(hundredth(axis.length() * 1e4) / 1e4));
            extra.insert("height".into(), json!(hundredth(m.top_z(w) - m.base_z(w))));
            extra.insert("thickness".into(), json!(m.types.wall.get(&w.type_name).map_or(0., |t| t.thickness)));
            // Whether its type is a curtain wall's, worked out for agents and plugins: read, never saved, never modified.
            extra.insert("curtain_wall".into(), json!(m.types.wall.get(&w.type_name).is_some_and(|t| t.curtain.is_some())));
            if let Some(r) = axis.radius() {
                extra.insert("radius".into(), json!(hundredth(r)));
            }
            if parts.quantities {
                planar_quantities(m, id, &mut extra);
            }
        }
        Element::Door(o) | Element::Window(o) => {
            if let (Some(t), Some(w)) = (m.opening_type(e), m.wall(o.host)) {
                let depth = m.opening_depth_at(w, o.offset);
                extra.insert("width".into(), json!(t.width));
                extra.insert("height".into(), json!(t.height));
                extra.insert("head_height".into(), json!(hundredth(o.sill + t.height)));
                extra.insert("nominal_size".into(), json!(format!("{} × {}", hundredth(t.width), hundredth(t.height))));
                if let Some(plane) = m.opening_placement(o) {
                    let dir = crate::geom::P2(plane.axes[1][0], plane.axes[1][1]);
                    let center = crate::geom::P2(plane.insertion[0], plane.insertion[1]);
                    for (field, sign) in [("from_room_number", -1.), ("to_room_number", 1.)] {
                        let sign = if o.flip_facing { -sign } else { sign };
                        let point = center + dir * (sign * (0.5 * depth + 1.));
                        if let Some(room) = rooms.room_at(w.level, point)
                            && let Some(Element::Room(r)) = m.elements.get(room)
                        {
                            extra.insert(field.into(), json!(r.number));
                            extra.entry("room_number").or_insert_with(|| json!(r.number));
                        }
                    }
                }
                if let Some(op) = t.operation {
                    extra.insert("operation".into(), json!(op.name()));
                }
                extra.insert("level".into(), json!(w.level));
                extra.insert("at".into(), json!(m.anchor(id)));
                // Of an object: every parameter's value, worked out. A door or a window of a project type has none: its
                // Opening Area is the rectangle of its Width and Height.
                let mut values =
                    o.object.as_ref().and_then(|n| m.objects.get(n)).and_then(|f| f.values_in(&o.type_name, &o.params, depth).ok());
                let area = values
                    .as_ref()
                    .and_then(|v| v.get(crate::object::OPENING_AREA))
                    .and_then(|v| match v {
                        crate::object::Val::Number(x) => Some(*x),
                        _ => None,
                    })
                    .unwrap_or(t.width * t.height);
                values.get_or_insert_with(BTreeMap::new).insert(crate::object::OPENING_AREA.to_string(), crate::object::Val::Number(area));
                extra.insert("values".into(), values_json(values.unwrap_or_default()));
            }
        }
        Element::Dimension(d) => {
            extra.insert("values".into(), json!(m.dimension_values(d).into_iter().map(hundredth).collect::<Vec<_>>()));
            extra.insert("labels".into(), json!(m.dimension_labels(d)));
        }
        // Every parameter's value, worked out, and how high it reaches over its base.
        Element::Component(cp) => {
            if let Some(v) = m.objects.get(&cp.object).and_then(|f| f.values(&cp.type_name, &cp.params).ok()) {
                extra.insert("values".into(), values_json(v));
            }
            // What it draws and where it joins a system, as its object's connectors say for its type, placed where it
            // stands: none for an object with none.
            let base = m.elevation(cp.level) + cp.offset;
            if parts.told {
                let cs = m.component_connectors(cp);
                if !cs.is_empty() {
                    extra.insert("connectors".into(), Value::Array(cs.iter().map(connector_json).collect()));
                }
                let top = m.component_pieces(cp).iter().map(|p| p.top).fold(base, f64::max);
                extra.insert("height".into(), json!(hundredth(top - base)));
            }
            // Its work plane, as Properties shows it, and its Offset from Host: on a level, its height over it.
            extra.insert("work_plane".into(), json!(m.work_plane_name(cp)));
            extra.insert("offset_from_host".into(), json!(cp.host.map_or(cp.offset, |h| h.offset)));
            // What it is hosted on, a face's element or a reference plane (Revit's Host); none on a level.
            if let Some(h) = cp.host {
                extra.insert("host_element".into(), json!(h.host.guid()));
            }
            shared_at(m, &mut extra, cp.at, base);
        }
        Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => {
            let (bottom, top) = m.column_span(e);
            extra.insert("height".into(), json!(top - bottom));
            shared_at(m, &mut extra, col.at, bottom);
            if let Some(t) = m.column_type(e) {
                extra.insert("width".into(), json!(t.width));
                extra.insert("depth".into(), json!(t.depth));
                extra.insert("round".into(), json!(t.round));
                if !t.steps.is_empty() {
                    extra.insert("steps".into(), json!(t.steps));
                }
                if let Some(pr) = &t.profile {
                    steel_take_off(&mut extra, pr, (t.width, t.depth), top - bottom, true);
                }
            }
        }
        // Its section, how long it runs along its axis, and the heights of its centre line's ends.
        crate::model::run_arm!(_) => {
            if let (Some(t), Some(g)) = (m.run_type(e), m.run_geom(e)) {
                extra.insert("width".into(), json!(t.width));
                extra.insert("depth".into(), json!(t.depth));
                extra.insert("round".into(), json!(t.round));
                extra.insert("length".into(), json!(hundredth(g.length())));
                extra.insert("axis".into(), json!([g.a, g.b].map(|p| p.map(hundredth))));
                if let Some(pr) = &t.profile {
                    let steel = crate::quantities::is_steel(m, t);
                    steel_take_off(&mut extra, pr, (t.width, t.depth), g.length(), steel);
                }
            }
        }
        Element::Stair(st) => {
            let (n, each, length) = m.flight(st);
            let (bottom, top) = m.stair_span(st);
            extra.insert("height".into(), json!(top - bottom));
            extra.insert("risers".into(), json!(n));
            extra.insert("riser_height".into(), json!(hundredth(each)));
            extra.insert("length".into(), json!(length));
            // Where it is outside the project's building code, in words: a sign for whoever reads its properties.
            // Whether it stands on each level on its way (always said, so a front end can switch it); and its storeys.
            extra.insert("multistorey".into(), json!(st.multistorey));
            // Its location line and how far it stands from it, said when they are the usual ones too.
            extra.insert("line".into(), json!(st.line));
            extra.insert("offset".into(), json!(st.offset));
            extra.insert("base_offset".into(), json!(st.base_offset));
            extra.insert("top_offset".into(), json!(st.top_offset));
            extra.insert("lock_going".into(), json!(st.lock_going));
            if st.multistorey {
                let storeys: Vec<Value> = (m.storeys(st).into_iter())
                    .map(|(level, base, rise)| {
                        let (n, each, _) = m.flight_of(st, rise);
                        json!({"level": level, "elevation": base, "risers": n, "riser_height": hundredth(each)})
                    })
                    .collect();
                extra.insert("storeys".into(), json!(storeys));
            }
            // In short, and each finding of its own: a front end lists them.
            let outside = if parts.told { crate::codes::stair_findings(m, st) } else { Vec::new() };
            let said = match outside.len() {
                0 => "Inside the rules".to_string(),
                1 => "Outside 1 rule".to_string(),
                n => format!("Outside {n} rules"),
            };
            extra.insert("code_check".into(), json!(said));
            if !outside.is_empty() {
                extra.insert("code_findings".into(), json!(outside));
            }
            runs(&mut extra, &stairs::stair(m, st));
        }
        Element::Ramp(r) => {
            let (bottom, top) = m.span(r.level, 0.0, r.top_level, r.height);
            let l = stairs::ramp(m, r);
            let height = if r.path.is_empty() { top - bottom } else { crate::ramps::path_rise(r) };
            extra.insert("height".into(), json!(hundredth(height)));
            let flights: Vec<Value> = crate::ramps::pieces(m, r)
                .iter()
                .map(|p| {
                    json!({"landing": p.landing, "length": hundredth(p.length()), "rise": hundredth((p.z.1 - p.z.0).abs()),
                           "slope": hundredth(p.slope()), "segment": p.seg})
                })
                .collect();
            extra.insert("pieces".into(), json!(flights));
            extra.insert("length".into(), json!(hundredth(l.runs.iter().map(|r| r.length).sum())));
            runs(&mut extra, &l);
        }
        Element::Railing(rl) => {
            // Its line as drawn (a stair's side, a path), a straight run one line: not the points its heights are found at.
            let path: Vec<P2> = stairs::railing_plan(m, rl).into_iter().map(micron).collect();
            extra.insert("path".into(), json!(path));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("height".into(), json!(m.types.railing.get(&rl.type_name).map(crate::railings::height)));
            extra.insert(
                "followed".into(),
                json!(crate::railings::hosts(rl).into_iter().filter_map(|g| m.elements.id(g)).collect::<Vec<_>>()),
            );
        }
        Element::Roof(r) => {
            let faces = m.roof_faces(r).unwrap_or_default();
            let ridge = faces
                .iter()
                .flat_map(|(loops, p)| loops.iter().flatten().map(|q| p.at(*q)))
                .fold(m.elevation(r.level) + r.offset, f64::max);
            let outline = m.roof_outline(r);
            extra.insert("ridge".into(), json!(hundredth(ridge)));
            // Its framing type's name, its own or its type's.
            extra.insert("framing".into(), json!(m.roof_framing(r)));
            extra.insert("thickness".into(), json!(m.types.roof.get(&r.type_name).map_or(0.0, |t| t.thickness)));
            if parts.quantities {
                planar_quantities(m, id, &mut extra);
            }
            extra.insert("outline".into(), json!(outline.into_iter().map(micron).collect::<Vec<_>>()));
        }
        Element::Sheet(sh) => {
            // The title block object placed on it, `Object: Type`, and its id; none, null. Its paper is the type's.
            match m.title_block_on(id) {
                Some((tb, a)) => {
                    extra.insert("title_block".into(), json!(format!("{}: {}", a.object, a.type_name)));
                    extra.insert("title_block_id".into(), json!(tb));
                    if let Ok(said) = crate::object::title_block::lettered(m, id) {
                        extra.insert("lettered".into(), json!(said));
                    }
                }
                None => {
                    extra.insert("title_block".into(), Value::Null);
                }
            }
            extra.insert("orientation".into(), json!(sh.orientation));
            extra.insert("paper".into(), json!(m.sheet_paper(id)));
            let on: Vec<Id> =
                m.elements.iter().filter(|(_, e)| matches!(e, Element::Viewport(v) if m.same(v.sheet, id))).map(|(id, _)| *id).collect();
            extra.insert("viewports".into(), json!(on));
        }
        Element::Viewport(v) => {
            extra.insert("title".into(), json!(m.view_name(v.view)));
            extra.insert("follow_scale".into(), json!(v.follow_scale));
        }
        Element::Section(v) => {
            let l = v.looking();
            extra.insert("length".into(), json!(v.start.dist(v.end)));
            // `+ 0.0`: no `-0`.
            extra.insert("looking".into(), json!([l.0 + 0.0, l.1 + 0.0]));
            // Its near clip, which a file leaves out at 0: said as 0. Its far clip is its own field, null when none.
            extra.insert("near".into(), json!(v.near.unwrap_or(0.0)));
            extra.insert(
                "type".into(),
                json!(v.type_name.clone().or_else(|| crate::headings::default_section_type(&m.section_types).cloned())),
            );
            extra.insert("number".into(), json!(v.number));
            extra.insert("heading_text".into(), json!(m.section_heading_text(v)));
        }
        Element::Elevation(v) => {
            let l = v.looking();
            extra.insert("length".into(), json!(v.start.dist(v.end)));
            extra.insert("looking".into(), json!([l.0 + 0.0, l.1 + 0.0]));
            // Its near clip, which a file leaves out at 0: said as 0. Its far clip is its own field, null when none.
            extra.insert("near".into(), json!(v.near.unwrap_or(0.0)));
            extra.insert(
                "type".into(),
                json!(v.type_name.clone().or_else(|| crate::headings::default_elevation_type(&m.elevation_types).cloned())),
            );
            extra.insert("number".into(), json!(v.number));
            extra.insert("heading_text".into(), json!(m.elevation_heading_text(v)));
        }
        Element::DetailView(v) => {
            extra.insert("kind".into(), json!("detail"));
            extra.insert("parent".into(), json!(v.parent));
            extra.insert("parent_id".into(), json!(m.elements.id(v.parent)));
            extra.insert("parent_name".into(), json!(m.elements.id(v.parent).and_then(|p| m.view_name(p))));
            extra.insert("number".into(), json!(v.number));
            extra.insert("region".into(), json!(v.region));
            extra.insert("scale".into(), json!(v.scale));
            extra.insert("mark".into(), json!(v.mark));
        }
        Element::Tag(t) => {
            extra.insert("text".into(), json!(m.tag_text_with(t, rooms)));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("at".into(), json!(m.anchor(t.host).map(|a| a + t.offset)));
        }
        // Areas less the openings and shafts through them.
        Element::Floor(f) => {
            if parts.quantities {
                planar_quantities(m, id, &mut extra);
            }
            extra.insert("thickness".into(), json!(m.types.floor.get(&f.type_name).map_or(0.0, |t| t.thickness)));
            // Its framing type's name, its own or its type's.
            extra.insert("framing".into(), json!(m.floor_framing(f)));
            // How high its top is, at its lowest and its highest, its shape's points too.
            extra.insert("top".into(), top_range(m, f));
            // Where its top's model pattern starts and how far it's turned: shown at their defaults too, to be set by modify.
            extra.insert("pattern_origin".into(), json!(f.pattern_origin));
            extra.insert("pattern_angle".into(), json!(f.pattern_angle));
            // The room it follows, when it is a room's own.
            if let Some((room, _)) = m.finish_of(id) {
                extra.insert("room".into(), json!(room));
            }
        }
        Element::Ceiling(cl) => {
            if parts.quantities {
                planar_quantities(m, id, &mut extra);
            }
            if let Some(t) = m.types.ceiling.get(&cl.type_name) {
                extra.insert("thickness".into(), json!(t.thickness));
                extra.insert("grid".into(), json!(t.grid));
            }
            if let Some((room, _)) = m.finish_of(id) {
                extra.insert("room".into(), json!(room));
            }
        }
        Element::Shaft(sh) => {
            let (bottom, top) = m.span(sh.level, sh.base_offset, sh.top_level, sh.height);
            extra.insert("height".into(), json!(top - bottom));
            extra.insert("area_m2".into(), json!(m2(geom::area(&sh.boundary).abs())));
        }
        Element::Mass(ms) => {
            let (area, height, volume) = mass_size(m, ms);
            extra.insert("area_m2".into(), json!(area));
            extra.insert("height".into(), json!(height));
            extra.insert("volume_m3".into(), json!(volume));
            let gross: f64 = m.mass_slices(ms).iter().map(|(_, z, _)| geom::area(&m.mass_outline(ms, *z)).abs()).sum();
            extra.insert("gross_floor_area_m2".into(), json!(m2(gross)));
            extra.insert("levels".into(), json!(m.mass_slices(ms).iter().map(|(l, _, _)| *l).collect::<Vec<Id>>()));
        }
        Element::Room(r) => {
            let bound = rooms.bound(r, m.room_area);
            if let Err(Unbound::Shared(other)) = bound {
                extra.insert("shares_space_with".into(), json!(other));
            }
            let region = bound.ok();
            extra.insert("enclosed".into(), json!(region.is_some()));
            extra.insert("area_m2".into(), json!(region.as_ref().map_or(0.0, |g| m2(g.area()))));
            extra.insert("perimeter_m".into(), json!(region.as_ref().map_or(0.0, |g| (g.perimeter() / 10.0).round() / 100.0)));
            let height = m.room_height(r);
            extra.insert("unbounded_height".into(), json!(height));
            extra.insert("volume_m3".into(), json!(region.as_ref().map_or(0.0, |g| (g.area() * height / 1e7).round() / 100.0)));
        }
        Element::Text(n) => {
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("size".into(), json!(m.note_lettering(n).size));
        }
        Element::Table(t) => {
            let sh = crate::table::shown(m, t);
            let (w, h) = crate::table::size(m, t);
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("kind".into(), json!(t.kind.category()));
            extra.insert("size".into(), json!([w, h]));
            extra.insert("columns".into(), json!(sh.headings));
            extra.insert("rows".into(), json!(sh.rows));
        }
        Element::NorthArrow(_) => {
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        // Its size and its edges (numbered as `scope_box_edge` takes them), and what follows it.
        Element::ScopeBox(b) => {
            let [lo, hi] = b.bounds();
            extra.insert("bounds".into(), json!([lo, hi]));
            extra.insert("area_m2".into(), json!(m2(geom::area(&b.outline).abs())));
            extra.insert("turn".into(), json!(hundredth(b.turn())));
            let edges: Vec<Value> = geom::ring_edges(&b.outline)
                .enumerate()
                .map(|(k, (a, b))| json!({"edge": k, "from": a, "to": b, "length": hundredth(a.dist(b))}))
                .collect();
            extra.insert("edges".into(), json!(edges));
            let guid = m.guid(id);
            let on: Vec<Id> = m
                .lookup()
                .referrers(&guid)
                .filter(|r| m.elements.get(*r).is_some_and(|e| crate::scope_box::followed(e).any(|g| g == guid)))
                .collect();
            extra.insert("followed_by".into(), json!(on));
        }
        Element::DetailGroup(_) | Element::ModelGroup(_) => {
            extra.insert("member_ids".into(), json!(crate::groups::members(m, id)));
            extra.insert(
                "excluded".into(),
                json!(crate::groups::instance(e).map_or(0, |i| i.members.iter().filter(|s| s.excluded).count())),
            );
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::RepeatingDetail(r) => {
            extra.insert("count".into(), json!(r.places().map_or(0, |v| v.len())));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::FilledRegion(r) => {
            if let Ok(profile) = sketch::solve_region(&r.sketch) {
                let perimeter = profile.regions.iter().map(geom::Region::perimeter).sum::<f64>();
                extra.insert("area_m2".into(), json!(m2(profile.area())));
                extra.insert("perimeter".into(), json!(perimeter));
            }
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("pattern_origin".into(), json!(r.pattern_origin));
            extra.insert("pattern_angle".into(), json!(r.pattern_angle));
        }
        Element::DetailLine(l) => {
            let length = l.curve.length();
            extra.insert("shape".into(), json!(l.curve.kind()));
            extra.insert("length".into(), json!(hundredth(length)));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) if sp.slope => {
            let read = m.spot_slope(sp);
            extra.insert("slope".into(), json!(read.map(|(f, _)| hundredth(f))));
            extra.insert("toward".into(), json!(read.and_then(|(_, d)| d).map(|d| [hundredth(d.0), hundredth(d.1)])));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) if sp.coordinate => {
            let read = m.spot_coordinate_reads(sp);
            extra.insert("east".into(), json!(read.map(|r| hundredth(r.east))));
            extra.insert("north".into(), json!(read.map(|r| hundredth(r.north))));
            extra.insert("elevation".into(), json!(read.and_then(|r| r.elevation).map(hundredth)));
            extra.insert("text".into(), json!(m.spot_coordinate_text(sp)));
            extra.insert(
                "type".into(),
                json!(sp.type_name.clone().or_else(|| crate::spots::default_type(&m.spot_coordinate_types, sp.origin).cloned())),
            );
            extra.insert("leader".into(), json!(sp.leader));
            extra.insert("shoulder".into(), json!(sp.shoulder));
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Spot(sp) => {
            extra.insert("elevation".into(), json!(m.spot_reads(sp).map(hundredth)));
            extra.insert("text".into(), json!(m.elevation_text(sp)));
            extra.insert("heading_text".into(), json!(m.spot_heading_text(sp)));
            extra.insert(
                "type".into(),
                json!(sp.type_name.clone().or_else(|| crate::elevation_types::default_spot_type(&m.spot_elevation_types).cloned())),
            );
            extra.insert("level".into(), json!(m.level_of(e)));
        }
        Element::Link(l) => {
            extra.insert("loaded".into(), json!(m.loaded.contains_key(&l.path)));
            extra.insert("elements".into(), json!(m.loaded.get(&l.path).map(|o| o.elements.len())));
        }
        // Its Computation Height, which its JSON leaves out at the usual 1200 mm.
        Element::Level(l) => {
            extra.insert("computation_height".into(), json!(l.computation_height));
            extra.insert("elevation_shown".into(), json!(hundredth(m.level_shown(l))));
            extra.insert("elevation_text".into(), json!(m.level_elevation_text(l)));
            extra.insert("heading_text".into(), json!(m.level_heading_text(l)));
            extra.insert(
                "type".into(),
                json!(l.type_name.clone().or_else(|| crate::elevation_types::default_level_type(&m.level_types).cloned())),
            );
        }
        Element::Dimension3D(d) => {
            let measured = crate::dims3d::live_length(m, d);
            extra.insert("length".into(), json!(hundredth(measured)));
            if let Some(chain) = &d.chain
                && let Some(original) = chain.retained_measure
            {
                extra.insert("original_label_mm".into(), json!(hundredth(original)));
                extra.insert(
                    "original_label_active".into(),
                    json!(chain.saved_span().is_some() && (measured - crate::dims3d::length(d)).abs() <= 0.001),
                );
            }
        }
        Element::Circuit(c) => {
            extra.insert("panel_id".into(), json!(m.elements.id(c.panel)));
            extra.insert("device_ids".into(), json!(c.devices.iter().filter_map(|g| m.elements.id(*g)).collect::<Vec<Id>>()));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("demand_factor".into(), json!(c.demand_factor));
            if let Ok((name, v)) = crate::electrical::circuit_voltage(m, c) {
                extra.insert("voltage_name".into(), json!(name));
                extra.insert("voltage_v".into(), json!(v.nominal));
            }
            if let Some(t) = crate::electrical::circuit_totals(m, c) {
                extra.insert("installed_va".into(), json!(t.installed_va));
                extra.insert("demand_va".into(), json!(t.demand_va));
                extra.insert("current_a".into(), json!(t.current_a));
                extra.insert("pole_va".into(), json!(t.pole_va));
            }
        }
        Element::PanelSchedule(ps) => {
            if let Some(b) = m.elements.id(ps.panel) {
                extra.insert("panel_id".into(), json!(b));
                extra.insert("slots".into(), json!(crate::electrical::slot_count(m, b)));
            }
        }
        Element::RebarDetail(rd) => {
            if let Some(h) = m.elements.id(rd.host) {
                extra.insert("host_id".into(), json!(h));
            }
        }
        Element::FramingMember(mb) => {
            extra.insert("kind".into(), json!("framing"));
            extra.insert("key".into(), json!(mb.key));
            extra.insert("role".into(), json!(mb.role.name()));
            extra.insert("host".into(), json!(mb.host));
            extra.insert("system".into(), json!(mb.system));
            extra.insert("section".into(), json!(mb.section()));
            extra.insert("plies".into(), json!(mb.plies));
            extra.insert("width".into(), json!(mb.width));
            extra.insert("depth".into(), json!(mb.depth));
            extra.insert("length".into(), json!((mb.length() * 1000.0).round() / 1000.0));
            extra.insert("volume_m3".into(), json!((mb.volume() / 1e9 * 1e6).round() / 1e6));
            extra.insert("mass_kg".into(), json!(mb.mass().map(|x| (x * 1000.0).round() / 1000.0)));
            extra.insert("material".into(), json!(mb.material));
            extra.insert("level".into(), json!(m.level_of(e)));
            extra.insert("start".into(), json!(mb.start));
            extra.insert("end".into(), json!(mb.end));
            // What it frames, by its type: a wall's, a floor's or a roof's.
            let host = mb.host.and_then(|h| m.elements.get(h));
            let host_type = host.map(|h| match h {
                Element::Wall(w) => w.type_name.clone(),
                Element::Floor(f) => f.type_name.clone(),
                Element::Roof(r) => r.type_name.clone(),
                _ => String::new(),
            });
            extra.insert("host_type".into(), json!(host_type));
        }
        Element::FramingSystem(sys) => {
            extra.insert("kind".into(), json!(sys.kind.name()));
            extra.insert("type".into(), json!(sys.type_name));
            extra.insert("name".into(), json!(sys.name));
            extra.insert("host".into(), json!(sys.host));
            extra.insert("path".into(), json!(sys.path));
            extra.insert("at".into(), json!(sys.at));
            extra.insert("rule".into(), json!(sys.rule));
            extra.insert("members".into(), json!(sys.members));
            extra.insert("count".into(), json!(sys.members.len()));
            extra.insert("mass_kg".into(), json!(m.framing_system_mass(m.guid(id)).map(|x| (x * 1000.0).round() / 1000.0)));
        }
        Element::Grid(_)
        | Element::RefPlane(_)
        | Element::Schedule(_)
        | Element::View3D(_)
        | Element::PlanView(_)
        | Element::ProjectInfo(_) => {}
    }
    // What a member comes to in concrete and in formwork, where it has them (`quantities`).
    if parts.quantities {
        extra.extend(crate::quantities::fields(m, rooms, id, e).into_iter().map(|(k, v)| (k.to_string(), v)));
    }
    if m.solid_target(id)
        && let Some(q) = m.quantities(id)
    {
        put_quantities(&q, &mut extra);
        extra.insert("net_volume_m3".into(), json!(q.volume / 1e9));
    }
    // A morph's body is what `morph_body` says, not a field to list.
    let mut v = match e {
        Element::Morph(s) => serde_json::to_value(Element::Morph(crate::morphs::Morph { body: Default::default(), ..s.clone() })),
        e => serde_json::to_value(e),
    }
    .unwrap_or_default();
    if matches!(e, Element::Morph(_))
        && let Some(o) = v.as_object_mut()
    {
        o.remove("body");
    }
    if let Some(o) = v.as_object_mut() {
        // Local overrides and evaluated values are different data. System
        // openings have a category type and no object or variant.
        if e.object_ref().is_some() {
            if let Some(local) = o.remove("values") {
                o.insert("local".into(), local);
            }
        } else if matches!(e, Element::Door(_) | Element::Window(_)) {
            for (field, key) in [("variant", "type"), ("values", "params")] {
                if let Some(value) = o.remove(field) {
                    o.insert(key.into(), value);
                }
            }
        }
        o.extend(extra);
    }
    v
}

/// What a shell measures, as its command and `elements` say it.
pub fn shell_measured(m: &Model, sh: &crate::shells::Shell) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(q) = sh.quantities(m) {
        put_quantities(&q, &mut out);
    }
    out.insert("thickness".into(), json!(m.shell_thickness(sh)));
    if let crate::shells::Sweep::Extruded { along } = &sh.sweep {
        out.insert("length".into(), json!(hundredth(crate::view3d::dot(*along, *along).sqrt())));
    }
    if let Some((bottom, top)) = sh.span(m) {
        out.insert("bottom".into(), json!(hundredth(bottom)));
        out.insert("top".into(), json!(hundredth(top)));
    }
    out
}

/// What a morph's command and its description say of it: how many faces, edges and corners it has, whether it is a solid, what it
/// measures.
pub fn morph_measured(m: &Model, s: &crate::morphs::Morph) -> Map<String, Value> {
    let mut out = Map::new();
    if let Some(q) = s.quantities(m) {
        put_quantities(&q, &mut out);
    }
    out.insert("faces".into(), json!(s.body.faces.len()));
    out.insert("edges".into(), json!(s.body.joins().len()));
    out.insert("points".into(), json!(s.body.points.len()));
    out.insert("solid".into(), json!(s.body.closed()));
    out.insert("shadow".into(), json!(s.shadow));
    if let Some((bottom, top)) = s.span(m) {
        out.insert("bottom".into(), json!(hundredth(bottom)));
        out.insert("top".into(), json!(hundredth(top)));
    }
    out
}

/// A mass's footprint area (m²), height (mm) and volume (m³).
pub fn mass_size(m: &Model, ms: &Mass) -> (f64, f64, f64) {
    let (bottom, top) = m.span(ms.level, ms.base_offset, ms.top_level, ms.height);
    (m2(geom::area(&ms.boundary).abs()), top - bottom, (m.mass_volume(ms, bottom, top) / 1e7).round() / 100.0)
}

/// Where point `at`, at height `z`, stands in the active location's shared coordinates, as `shared_east`, `shared_north` and
/// `shared_elevation`.
fn shared_at(m: &Model, extra: &mut Map<String, Value>, at: P2, z: f64) {
    let q = m.frames().to_shared([at.0, at.1, z]);
    for (k, v) in ["shared_east", "shared_north", "shared_elevation"].into_iter().zip(q) {
        extra.insert(k.into(), json!(hundredth(v)));
    }
}

/// Degrees to a billionth, so a quarter turn reads 90.
pub fn degrees(a: f64) -> f64 {
    (a * 1e9).round() / 1e9
}

/// A vector's length, and the same vector as a unit one; none for a zero vector.
pub fn unit3(v: [f64; 3]) -> Option<([f64; 3], f64)> {
    let len = (v[0] * v[0] + v[1] * v[1] + v[2] * v[2]).sqrt();
    (len > 1e-9).then(|| ([v[0] / len, v[1] / len, v[2] / len], len))
}

/// A profiled member's take-off for its JSON (and so its schedule): its section's name, its area (cm²) and, when it is
/// `steel`, its weight per metre (kg/m) and its weight (kg) over `length` mm.
fn steel_take_off(extra: &mut Map<String, Value>, p: &crate::model::Profile, (width, depth): (f64, f64), length: f64, steel: bool) {
    let name = if p.name.is_empty() {
        let size = |x: f64| format!("{}", hundredth(x));
        format!("{} {} x {}", p.shape.word(), size(depth), size(width))
    } else {
        p.name.clone()
    };
    let area = p.area(width, depth);
    let per_metre = area * 1e-6 * crate::profiles::STEEL_DENSITY;
    extra.insert("profile".into(), json!(name));
    extra.insert("section_area_cm2".into(), json!(hundredth(area / 100.0)));
    if steel {
        extra.insert("weight_kg_m".into(), json!(hundredth(per_metre)));
        extra.insert("weight_kg".into(), json!(hundredth(per_metre * length / 1000.0)));
    }
}

/// A floor's top at its lowest and its highest, mm above the project's zero, to the hundredth.
pub fn top_range(m: &Model, f: &Floor) -> Value {
    let (lo, hi) = m
        .floor_faces(f)
        .iter()
        .flat_map(|(ring, plane)| ring.iter().map(move |q| plane.at(*q)))
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), z| (lo.min(z), hi.max(z)));
    json!([hundredth(lo), hundredth(hi)])
}

/// Move a roof's wall-line ring outward by `d` (inward when negative), preserving winding and edge numbers.
/// A collapsing or reversed edge cannot carry the requested overhang; model validation checks the resulting outline too.
pub fn roof_eaves(ring: &[P2], d: f64) -> Option<Vec<P2>> {
    if d == 0.0 || ring.len() < 3 {
        return Some(ring.to_vec());
    }
    let grown: Vec<P2> = geom::grow(ring, if geom::area(ring) < 0.0 { -d } else { d }).into_iter().map(micron).collect();
    let kept = geom::ring_edges(ring).zip(geom::ring_edges(&grown)).all(|((p, q), (r, s))| (q - p).dot(s - r) > 0.0);
    (kept && grown.iter().all(|p| p.is_finite())).then_some(grown)
}

/// Explicit reloads retain part identities and project-only types. Instance overrides stay on their elements.
pub fn object_reload(
    mut incoming: crate::object::ObjectDefinition,
    old: &crate::object::ObjectDefinition,
    keep_values: bool,
) -> crate::object::ObjectDefinition {
    // What stands of the object was placed against its origin as it was: kept, so it stays put where the origin moves (O1).
    incoming.placed_origin = old.placed_origin;
    // Keep incoming defaults on new types before replacing the object's defaults.
    if keep_values {
        for (name, values) in &mut incoming.types {
            if !old.types.contains_key(name) {
                for p in incoming.parameters.iter().filter(|p| !p.instance && !p.reporting && p.formula.is_none()) {
                    values.entry(p.name.clone()).or_insert_with(|| p.value.clone());
                }
            }
        }
    }
    for (name, values) in &old.types {
        let only_in_project = !incoming.types.contains_key(name);
        let target = incoming.types.entry(name.clone()).or_default();
        if keep_values || only_in_project {
            for p in incoming.parameters.iter().filter(|p| !p.instance) {
                if let Some(q) = old.reload_source(p) {
                    target.insert(p.name.clone(), values.get(&q.name).unwrap_or(&q.value).clone());
                }
            }
        }
    }
    if keep_values {
        for p in &mut incoming.parameters {
            if let Some(q) = old.reload_source(p) {
                p.value.clone_from(&q.value);
            }
        }
    }
    let mut old = old.clone();
    crate::library::keep_parts(&mut old.forms, &mut incoming.forms);
    old.forms.iter().zip(incoming.forms.iter_mut()).for_each(|(o, n)| n.keep_lines(o));
    crate::library::keep_parts(&mut old.symbols, &mut incoming.symbols);
    crate::library::keep_parts(&mut old.connectors, &mut incoming.connectors);
    crate::library::keep_parts(&mut old.planes, &mut incoming.planes);
    crate::library::keep_parts(&mut old.lines, &mut incoming.lines);
    crate::library::keep_parts(&mut old.dimensions, &mut incoming.dimensions);
    crate::library::keep_parts(&mut old.nested, &mut incoming.nested);
    crate::library::keep_parts(&mut old.nested_instances, &mut incoming.nested_instances);
    incoming
}

/// The objects, each its category, its types and its parameters' names.
/// A connector, worked out, as JSON: an electrical one's load in VA in all and in each phase; a pipe one's domain, flow and
/// size; and, placed, where it is and the way it faces in the model.
fn connector_json((c, at, direction): &crate::object::PlacedConnector) -> Value {
    let mut o = json!({"id": c.id, "guid": c.guid, "kind": c.kind});
    if !c.name.is_empty() {
        o["name"] = json!(c.name);
    }
    if c.kind.electrical() {
        for (k, v) in [
            ("system", json!(c.system)),
            ("poles", json!(c.poles)),
            ("voltage", json!(c.voltage)),
            ("load_va", json!(c.load_va)),
            ("load_va_by_phase", json!(c.load_va_by_phase)),
            ("power_factor", json!(c.power_factor)),
            ("classification", json!(c.classification)),
        ] {
            o[k] = v;
        }
    }
    if let Some(d) = c.domain {
        o["domain"] = json!(d);
    }
    if c.kind == crate::object::ConnectorKind::Pipe || c.flow != crate::object::Flow::Both {
        o["flow"] = json!(c.flow);
    }
    if let Some(x) = c.size {
        o["size"] = json!(x);
    }
    if let Some(p) = at {
        o["at"] = json!(p);
    }
    if let Some(d) = direction {
        o["direction"] = json!(d);
    }
    o
}

/// An object's parameters' values, worked out, as JSON.
pub(crate) fn values_json(v: BTreeMap<String, crate::object::Val>) -> Value {
    Value::Object(
        v.into_iter()
            .map(|(k, v)| match v {
                crate::object::Val::Number(x) => (k, json!(x)),
                crate::object::Val::Text(t) => (k, json!(t)),
            })
            .collect::<Map<String, Value>>(),
    )
}

/// `"#rrggbb"`, or `[r, g, b]`, each 0 to 255.
pub fn colour(v: &Value) -> Option<[u8; 3]> {
    match v {
        Value::String(hex) => {
            let hex = hex.strip_prefix('#').filter(|h| h.len() == 6 && h.is_ascii())?;
            let byte = |i: usize| hex.get(i..i + 2).and_then(|b| u8::from_str_radix(b, 16).ok());
            Some([byte(0)?, byte(2)?, byte(4)?])
        }
        Value::Array(a) => match a.as_slice() {
            [r, g, b] => {
                let byte = |x: &Value| x.as_u64().and_then(|x| u8::try_from(x).ok());
                Some([byte(r)?, byte(g)?, byte(b)?])
            }
            _ => None,
        },
        _ => None,
    }
}

/// How a command takes elements: through `map`, a translation, a turn or a mirror. A translation
/// slides a door or window on its own along its wall by `slide`; a mirror flips the way doors and
/// windows face, as a mirror image does.
pub struct Motion<'a> {
    pub map: &'a dyn Fn(P2) -> P2,
    pub slide: Option<P2>,
    pub mirror: bool,
}

/// Element `e`, element `id` of `m` or a detail group's member, taken by `mo`, as [`transformed`].
pub fn transform(c: &str, m: &Model, mut e: Element, id: Id, mo: &Motion, with: &BTreeSet<Id>) -> Result<Element, String> {
    let f = mo.map;
    let within = |g: Guid| m.elements.id(g).is_some_and(|i| with.contains(&i));
    let category = e.category();
    // Its sketch goes with it, line for line.
    if let Some(lines) = e.sketch_mut() {
        lines.iter_mut().for_each(|l| *l = l.map(f));
    }
    match &mut e {
        Element::Level(_) => return Err(bad(c, format!("level {id} has no place in plan; change its elevation, or add a level"))),
        Element::Sheet(_) => return Err(bad(c, format!("sheet {id} has no place in plan; move the views on it"))),
        Element::Schedule(_) | Element::PanelSchedule(_) | Element::RebarDetail(_) | Element::PlanView(_) => {
            return Err(bad(c, format!("{category} {id} has no place in plan; move its viewport on its sheet")));
        }
        // A callout moves with its fragment: its boundary, its mark and the region its view shows, together.
        Element::DetailView(v) => {
            let o = f(P2(0.0, 0.0));
            let moved = (f(P2(1.0, 0.0)) - o).dist(P2(1.0, 0.0)) < 1e-9 && (f(P2(0.0, 1.0)) - o).dist(P2(0.0, 1.0)) < 1e-9;
            if mo.mirror || !moved {
                return Err(bad(c, format!("callout {id} moves with its fragment; it can't be turned or mirrored")));
            }
            v.region = [v.region[0] + o, v.region[1] + o];
            v.mark = v.mark.map(|m| m + o);
        }
        Element::ProjectInfo(_) => {
            return Err(bad(c, format!("{id} is the project's information, which has no place in plan; a project has one")));
        }
        // A camera view has a place in plan: its mark. The camera goes as a whole (the plan point of its eye and its
        // target, each keeping its height), so moving, copying, turning or mirroring it keeps it looking the same way.
        Element::View3D(v) => match v.camera {
            Some(cam) => {
                let lift = |p: [f64; 3]| {
                    let q = f(P2(p[0], p[1]));
                    [q.0, q.1, p[2]]
                };
                v.camera = Some(crate::model::ViewCamera { eye: lift(cam.eye), target: lift(cam.target) });
            }
            None => return Err(bad(c, format!("view3d {id} has no place in plan; move its viewport on its sheet"))),
        },
        Element::CadImport(ci) => {
            if mo.mirror {
                return Err(bad(
                    c,
                    format!("CAD import {id} can't be mirrored; mirror it in the program that made the drawing, or turn it"),
                ));
            }
            (ci.at, ci.angle) = turned(f, ci.at, ci.angle);
        }
        Element::Image(im) => {
            // It stands square to the plan: turned, its middle goes round and it stays upright. Mirrored about an upright
            // line it flips left to right, about a level one top to bottom.
            if mo.mirror {
                let (o, x, y) = (f(im.at), f(im.at + P2(1.0, 0.0)), f(im.at + P2(0.0, 1.0)));
                let (ex, ey) = (x - o, y - o);
                if (ex.0 + 1.0).abs() < 1e-6 && (ey.1 - 1.0).abs() < 1e-6 {
                    im.flip_x = !im.flip_x;
                } else if (ex.0 - 1.0).abs() < 1e-6 && (ey.1 + 1.0).abs() < 1e-6 {
                    im.flip_y = !im.flip_y;
                } else {
                    return Err(bad(
                        c,
                        format!("image {id} is mirrored about an upright or a level line only: it stands square to the plan"),
                    ));
                }
            }
            im.at = f(im.at);
        }
        Element::PointCloud(pc) => {
            if mo.mirror {
                return Err(bad(c, format!("point cloud {id} can't be mirrored: a scan is what was measured; move it or turn it")));
            }
            (pc.at, pc.angle) = turned(f, pc.at, pc.angle);
        }
        Element::Text(n) => {
            let (at, angle) = turned(f, n.at, n.angle);
            // A mirrored note still reads the right way round.
            (n.at, n.angle) = (at, if mo.mirror { n.angle } else { angle });
            n.leader = n.leader.map(f);
        }
        Element::Annotation(a) => {
            let (at, angle) = turned(f, a.at, a.angle);
            // A mirrored annotation keeps its lettering readable, as a note does.
            (a.at, a.angle) = (at, if mo.mirror { a.angle } else { angle });
            a.mirrored ^= mo.mirror;
        }
        Element::Table(t) => t.at = f(t.at),
        Element::Spot(sp) => {
            sp.at = f(sp.at);
            sp.end = sp.end.map(f);
        }
        Element::NorthArrow(n) => n.at = f(n.at),
        Element::DetailLine(l) => l.curve = l.curve.map(|p| micron(f(p))),
        // Its sketch went with it, above; its pattern goes too.
        Element::FilledRegion(r) => (r.pattern_origin, r.pattern_angle) = turned(f, r.pattern_origin, r.pattern_angle),
        // Its members go with it; a mirror image is its type's, flipped.
        Element::DetailGroup(g) => {
            (g.at, g.angle) = turned(f, g.at, g.angle);
            g.mirrored ^= mo.mirror;
        }
        Element::ModelGroup(g) => {
            (g.at, g.angle) = turned(f, g.at, g.angle);
            g.mirrored ^= mo.mirror;
        }
        Element::RepeatingDetail(r) => {
            (r.start, r.end) = (f(r.start), f(r.end));
            r.mirrored ^= mo.mirror;
        }
        // A link is moved and turned as a whole; its file stays as it is.
        // Placed by base points or shared coordinates, where it stands is worked out, never moved by hand.
        Element::Link(l) if !l.by.is_default() => {
            return Err(bad(
                c,
                format!(
                    "link `{}` stands by {}, worked out each time: `modify` it with `by: manual` (and `at`, `angle`) to place it by hand",
                    l.name,
                    if l.by == crate::link::By::Shared { "shared coordinates" } else { "base points" }
                ),
            ));
        }
        Element::Link(l) => (l.at, l.angle) = turned(f, l.at, l.angle),
        Element::Viewport(v) if mo.mirror => {
            return Err(bad(c, "a viewport is turned, not mirrored: use rotate"));
        }
        Element::Viewport(v) => {
            let (at, angle) = turned(f, v.at, v.angle);
            (v.at, v.angle) = (at, crate::model::normalize_angle(angle));
        }
        Element::Column(col) | Element::StructuralColumn(col) | Element::Footing(col) => (col.at, col.angle) = turned(f, col.at, col.angle),
        // A run keeps its heights at its ends; its section is the same either way round.
        crate::model::run_arm!(r) => {
            (r.start, r.end) = (f(r.start), f(r.end));
            if mo.mirror && r.plan_arc != 0. {
                r.plan_arc = -r.plan_arc;
            }
        }
        Element::Shell(sh) => {
            let (at, angle) = turned(f, sh.at, sh.angle);
            sh.stand(at, angle, mo.mirror);
        }
        Element::Morph(s) => {
            let (at, angle) = turned(f, s.at, s.angle);
            s.stand(at, angle, mo.mirror);
        }
        // A mirror image is the object's, flipped. A tilt is taken before `angle`, which the mirror reflects across its own
        // line, so what is left of it is a reflection across the object's x and z: its directions' y the other way.
        Element::Component(cp) => {
            // Translating an instance must preserve its orientation exactly.
            // Reconstructing it from two points normalizes full turns and
            // rounds angles, so even a small drag can invalidate its symbol.
            if mo.slide.is_some() && !mo.mirror {
                cp.at = f(cp.at);
            } else {
                (cp.at, cp.angle) = turned(f, cp.at, cp.angle);
            }
            cp.mirrored ^= mo.mirror;
            if let (true, Some(t)) = (mo.mirror, &mut cp.tilt) {
                t.iter_mut().for_each(|v| v[1] = -v[1]);
            }
        }
        // A mirror image turns the other way at its landings.
        Element::Stair(st) => {
            (st.start, st.angle) = turned(f, st.start, st.angle);
            // One drawn along a path goes with it, point by point; a mirror image's arcs and corners turn the other way.
            for seg in &mut st.path {
                seg.to = f(seg.to);
                if mo.mirror {
                    seg.arc = -seg.arc + 0.0;
                }
            }
            // One drawn by hand goes with it, riser by riser.
            for step in &mut st.sketch {
                step.riser = [f(step.riser[0]), f(step.riser[1])];
                step.outline = step.outline.iter().map(|q| f(*q)).collect();
                if mo.mirror {
                    step.riser.swap(0, 1);
                }
            }
            // And stands to the other side of its line.
            if mo.mirror {
                st.landings.iter_mut().for_each(|l| l.turn = -l.turn + 0.0);
                st.offset = -st.offset + 0.0;
                st.line = match st.line {
                    crate::model::StairLine::Left => crate::model::StairLine::Right,
                    crate::model::StairLine::Right => crate::model::StairLine::Left,
                    line => line,
                };
            }
        }
        Element::Ramp(Ramp { start, angle, landings, path, .. }) => {
            (*start, *angle) = turned(f, *start, *angle);
            path.iter_mut().for_each(|s| s.to = f(s.to));
            if mo.mirror {
                landings.iter_mut().for_each(|l| l.turn = -l.turn + 0.0);
                path.iter_mut().for_each(|s| s.arc = -s.arc + 0.0);
            }
        }
        Element::Railing(rl) => match rl.host {
            // Its stair's or ramp's, mirrored, its sides swap.
            Some(h) if within(h) => {
                if mo.mirror {
                    rl.side = rl.side.map(other_side);
                }
            }
            Some(_) => return Err(bad(c, format!("railing {id} goes only with its stair or ramp; select that too"))),
            None => rl.path.iter_mut().for_each(|q| *q = f(*q)),
        },
        // Its edges keep their numbers, its gables with them; a mirror image sweeps the other way.
        Element::Roof(r) => {
            r.boundary.iter_mut().chain(r.courtyards.iter_mut().flatten()).chain(r.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            // A flat one's shape goes with it, each point at its height.
            r.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            r.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
            if let Some(x) = &mut r.extrusion {
                x.line = x.line.map(&f);
                if mo.mirror {
                    (x.from, x.to) = (-x.to, -x.from);
                }
            }
        }
        // A mirror image runs back the other way, so its exterior side is the mirror image of the old one.
        Element::Wall(w) => {
            if mo.mirror {
                for p in &mut w.plan_profile {
                    p.0 = 1. - p.0;
                }
                w.plan_profile.reverse();
                w.plan_vertex_keys.reverse();
                for cut in &mut w.top_cuts {
                    cut.rebase(w.start.dist(w.end), true, false);
                }
                if let Some(edges) = &mut w.exterior_edges {
                    let n = w.plan_profile.len();
                    *edges = edges.iter().map(|&i| if i == n { n } else { n - i }).collect();
                }
                (w.start, w.end) = (f(w.end), f(w.start));
            } else {
                (w.start, w.end) = (f(w.start), f(w.end));
            }
        }
        Element::Grid(g) => (g.start, g.end) = (f(g.start), f(g.end)),
        // Its line goes as a grid's, each end keeping its height; its `up` turns with it (a mirror image's too).
        Element::RefPlane(rp) => {
            let lift = |p: [f64; 3]| {
                let q = f(P2(p[0], p[1]));
                [q.0, q.1, p[2]]
            };
            // A direction, taken a long way out so the micron a point is kept to costs it nothing.
            const FAR: f64 = 1e6;
            let o = f(P2(0.0, 0.0));
            let up = f(P2(rp.up[0] * FAR, rp.up[1] * FAR));
            rp.up = [(up.0 - o.0) / FAR, (up.1 - o.1) / FAR, rp.up[2]];
            (rp.start, rp.end) = (lift(rp.start), lift(rp.end));
        }
        Element::RoomSeparator(rs) => (rs.start, rs.end) = (f(rs.start), f(rs.end)),
        Element::PropertyLine(pl) => pl.points.iter_mut().for_each(|q| *q = f(*q)),
        // Its outline goes; what is on it keeps its own place and follows its new boundary (`scope_box::keep`).
        Element::ScopeBox(b) => {
            b.outline.iter_mut().for_each(|q| *q = micron(f(*q)));
            if mo.mirror {
                b.outline.reverse();
            }
        }
        Element::Rebar(rb) => {
            for q in &mut rb.path {
                let moved = f(P2(q[0], q[1]));
                (q[0], q[1]) = (moved.0, moved.1);
            }
        }
        Element::Floor(fl) => {
            fl.boundary.iter_mut().chain(fl.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            // A mirror turns the outline clockwise; floors keep theirs counter-clockwise.
            if mo.mirror {
                fl.boundary.reverse();
            }
            fl.arrow = fl.arrow.map(|a| a.map(f));
            (fl.pattern_origin, fl.pattern_angle) = turned(f, fl.pattern_origin, fl.pattern_angle);
            // Its shape's points and lines go with it, each at its height.
            fl.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            fl.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
        }
        Element::Ceiling(cl) => {
            cl.boundary.iter_mut().chain(cl.openings.iter_mut().flatten()).for_each(|q| *q = f(*q));
            if mo.mirror {
                cl.boundary.reverse();
            }
        }
        Element::Toposolid(t) => {
            t.boundary.iter_mut().for_each(|q| *q = f(*q));
            // A mirror turns the outline clockwise; a toposolid keeps it counter-clockwise.
            if mo.mirror {
                t.boundary.reverse();
            }
            t.shape.points.iter_mut().for_each(|x| x.at = f(x.at));
            t.shape.lines.iter_mut().for_each(|l| (l.a, l.b) = (f(l.a), f(l.b)));
            // Its top's pattern goes with it: turned as the element turns, moved as its origin moves.
            (t.pattern_origin, t.pattern_angle) = turned(f, t.pattern_origin, t.pattern_angle);
        }
        Element::Shaft(Shaft { boundary, openings, .. }) => {
            for ring in std::iter::once(boundary).chain(openings.iter_mut()) {
                ring.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    ring.reverse();
                }
            }
        }
        // Its top outline goes the same way, twin for twin.
        Element::Mass(Mass { boundary, top, .. }) => {
            for ring in std::iter::once(boundary).chain(top.as_mut()) {
                ring.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    ring.reverse();
                }
            }
        }
        // A frozen room's boundary goes with it.
        Element::Room(r) => {
            r.point = f(r.point);
            if let Some(k) = &mut r.kept {
                k.map(f);
            }
        }
        Element::Door(o) | Element::Window(o) if !within(o.host) => match (mo.slide, m.wall(o.host)) {
            (Some(by), Some(w)) => o.offset += by.dot((w.end - w.start).unit()),
            _ => return Err(bad(c, format!("{category} {id} turns and mirrors only with its wall; select the wall too"))),
        },
        Element::Door(_) | Element::Window(_) => {}
        Element::Dimension(d) => d.at = f(d.at),
        // In plan, its points and edges; their heights stay.
        Element::Dimension3D(d) => {
            let flat = |q: &mut [f64; 3]| {
                let P2(x, y) = f(P2(q[0], q[1]));
                (q[0], q[1]) = (x, y);
            };
            flat(&mut d.at);
            for r in &mut d.refs {
                flat(&mut r.at);
                if let Some(e) = &mut r.edge {
                    e.iter_mut().for_each(flat);
                }
            }
        }
        // A tag's place hangs on its door or window's: see `relocate` and `duplicate`.
        Element::Tag(_) => {}
        // A circuit has no place: it follows its board and its devices.
        Element::Circuit(_) => {}
        Element::Section(v) | Element::Elevation(v) => {
            (v.start, v.end, v.mark) = (f(v.start), f(v.end), v.mark.map(|q| micron(f(q))));
            // A mirror image of it looks the mirrored way round: to the left of its line again.
            if mo.mirror {
                std::mem::swap(&mut v.start, &mut v.end);
            }
            // The line an elevation looks at goes with it when it is carried along with other things; taken on its own
            // (or with other marks), the line stays and it looks at it from where it comes to stand.
            let marks = |id: &Id| matches!(m.elements.get(*id), Some(Element::Section(_) | Element::Elevation(_)));
            if !with.iter().all(marks) {
                v.reference = v.reference.map(|[a, b]| [micron(f(a)), micron(f(b))]);
            }
            crate::elevation::settle(v);
        }
        // A member's axis and section directions go with it; its heights stay.
        Element::FramingMember(mb) => {
            let lift = |p: [f64; 3]| {
                let q = f(P2(p[0], p[1]));
                [q.0, q.1, p[2]]
            };
            const FAR: f64 = 1e6;
            let o = f(P2(0.0, 0.0));
            let dir = |v: [f64; 3]| {
                let q = f(P2(v[0] * FAR, v[1] * FAR));
                [(q.0 - o.0) / FAR, (q.1 - o.1) / FAR, v[2]]
            };
            (mb.start, mb.end) = (lift(mb.start), lift(mb.end));
            mb.width_axis = dir(mb.width_axis);
            mb.depth_axis = dir(mb.depth_axis);
        }
        // A system's path, contour, holes and box go with it; its host stays where it is.
        Element::FramingSystem(sys) => {
            if let Some(path) = &mut sys.path {
                *path = path.map(f);
            }
            if let Some(outline) = &mut sys.outline {
                outline.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    outline.reverse();
                }
            }
            for hole in &mut sys.holes {
                hole.iter_mut().for_each(|q| *q = f(*q));
                if mo.mirror {
                    hole.reverse();
                }
            }
            if let Some(at) = &mut sys.at {
                let q = f(P2(at[0], at[1]));
                *at = [q.0, q.1];
            }
            if let Some([lo, hi]) = &mut sys.envelope {
                let a = f(P2(lo[0], lo[1]));
                let b = f(P2(hi[0], hi[1]));
                *lo = [a.0.min(b.0), a.1.min(b.1), lo[2]];
                *hi = [a.0.max(b.0), a.1.max(b.1), hi[2]];
            }
        }
    }
    Ok(e)
}

pub fn other_side(s: Side) -> Side {
    match s {
        Side::Left => Side::Right,
        Side::Right => Side::Left,
    }
}

/// Where `f` takes a point and the way `angle` degrees points from it.
pub fn turned(f: &dyn Fn(P2) -> P2, at: P2, angle: f64) -> (P2, f64) {
    let (a, b) = (f(at), f(at + heading(angle) * 1000.0));
    (a, degrees((b.1 - a.1).atan2(b.0 - a.0).to_degrees()))
}
