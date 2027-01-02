//! An Archicad project used as a selection filter for a separate, local object library.
//! A record link is only a candidate, never approval to replace model geometry.
use super::*;
use openarchistudio_core::engine::ObjectReader;
use std::path::PathBuf;

use openarchistudio_core::model_options;

/// A model view options combination stores parameter tables for individual
/// library globals. Read only the bounded table directory, never search the
/// payload for a parameter name or take settings from a different view.
struct GlobalTable<'a> {
    name: String,
    guid: String,
    other: Option<String>,
    bytes: &'a [u8],
}

/// The newer header adds a discriminator before the name and relocates
/// flags following it. The library table itself keeps the same layout.
fn global_directory(v: Data<'_>) -> Result<Option<(usize, usize)>> {
    let (name, fixed, hidden) = match (v.short(39)?, v.short(45)?, v.short(47)?) {
        (0x0410, 130, 3) => (53, 161, 14),
        (0x0111, 131, 3) => (54, 160, 11),
        _ => return Err("unsupported model options version".into()),
    };
    require(v.short(name - 2)? == 1, "model options header")?;
    let units = v.int(name)?;
    require(units <= 512, "model options name")?;
    let at = fixed + units * 2;
    v.bytes(0, at)?;
    // The internal layout combination is not a user-selectable set.
    if v.byte(name + 4 + 2 * units + hidden)? == 1 && v.int(at)? == 0 {
        return Ok(None);
    }
    Ok(Some((name, at)))
}

fn global_tables(v: Data<'_>, count_at: usize) -> Result<Vec<GlobalTable<'_>>> {
    let count = v.int(count_at)?;
    require(count <= 512, "model options table count")?;
    let mut pos = count_at + 4;
    let mut tables = Vec::new();
    let mut seen = HashSet::new();
    for _ in 0..count {
        require(v.int(pos)? == 0x0001_0003, "model options entry version")?;
        let units = v.int(pos + 4)?;
        require(units <= 512, "model options part name")?;
        let name = v.text(pos + 4)?;
        require(!name.trim().is_empty(), "model options part name")?;
        let key = pos + 8 + 2 * units;
        let main = guid(v, key).ok_or("model options part identity")?;
        require(seen.insert(main.clone()), "duplicate model options part")?;
        let other = guid(v, key + 16);
        require(v.int(key + 32)? == 0x0001_0001, "model options table version")?;
        let len = v.int(key + 36)?;
        let bytes = v.bytes(key + 40, len)?;
        pos = key + 40 + len;
        require(v.int(pos)? == 0x0001_0001 && v.int(pos + 4)? == 0, "model options entry trailer")?;
        pos += 8;
        tables.push(GlobalTable { name, guid: main, other, bytes });
    }
    // A non-null second id can point to another member of this very
    // combination. It is not proof of the revision of the first one.
    require(tables.iter().all(|t| t.other.as_ref().is_none_or(|id| seen.contains(id))), "unknown model options part link")?;
    Ok(tables)
}

/// The three component records immediately precede the library table
/// count in both supported directories. Their offsets from the name
/// differ between versions. Keep each group's fallback independent.
fn component_options(v: Data<'_>, count_at: usize, mut partial: impl FnMut(&str)) -> model_options::Parts {
    use model_options::{PartDetail, Parts};
    let mut parts = Parts::default();
    let Some(bytes) = count_at.checked_sub(89).and_then(|at| v.bytes(at, 89).ok()) else {
        partial("truncated model component settings");
        return parts;
    };
    let data = Data(bytes);
    if data.short(0) == Ok(1) {
        let mut detail = |at, frame| match data.int(at) {
            Ok(0) => PartDetail::Hidden,
            Ok(1) if frame => PartDetail::Axis,
            Ok(2) => PartDetail::Schematic,
            Ok(3) => PartDetail::Simplified,
            Ok(4) => PartDetail::Full,
            _ => {
                partial("unknown curtain component detail");
                PartDetail::Full
            }
        };
        parts.curtain.frames = detail(2, true);
        parts.curtain.panels = detail(6, false);
    } else {
        partial("unsupported curtain component settings");
    }

    if data.short(18) == Ok(3) && matches!(bytes[20], 1 | 2) && matches!(bytes[21], 1 | 2) {
        let stair = &mut parts.stair;
        stair.schematic = bytes[20] == 2;
        stair.ceiling = bytes[21] == 2;
        // The two symbol masks survive switching between the floor plan
        // and reflected ceiling. Neither changes the physical treads.
        let (plan, reflected) = (bytes[22], bytes[26]);
        stair.path = plan & 1 != 0;
        stair.numbers = plan & 2 != 0;
        stair.direction_text = plan & 4 != 0;
        // The global switch can hide both members without losing a
        // selection. Wall-fixed treads have no separate support in plan.
        let supports = |mask: u8| {
            let on = mask & 0xe0 != 0;
            (on, model_options::SupportSymbols { carriage: !on || mask & 0x20 != 0, stringers: !on || mask & 0x40 != 0 })
        };
        (stair.supports, stair.support_symbols) = supports(plan);
        stair.reflected_path = reflected & 1 != 0;
        (stair.reflected_supports, stair.reflected_support_symbols) = supports(reflected);
    } else {
        partial("unsupported stair component settings");
    }

    if data.short(55) == Ok(1) && matches!(bytes[57], 1..=3) && matches!(data.int(61), Ok(0..=127)) {
        let railing = &mut parts.railing;
        railing.detail = match bytes[57] {
            1 => PartDetail::Full,
            2 => PartDetail::Simplified,
            _ => PartDetail::Schematic,
        };
        // The plan switches are independent of both 3D detail and
        // the broader drawing categories for rails and posts.
        let mask = bytes[61];
        railing.posts = mask & 1 != 0;
        railing.top_rail = mask & 2 != 0;
        railing.handrails = mask & 4 != 0;
        railing.rails = mask & 8 != 0;
        railing.inner_posts = mask & 0x10 != 0;
        railing.balusters = mask & 0x20 != 0;
        railing.panels = mask & 0x40 != 0;
    } else {
        partial("unsupported railing component settings");
    }
    parts
}

pub(super) fn combination_id(db: &Records, options: Data<'_>) -> Option<Id> {
    let owner = db.one(options, "view-model").ok()?;
    let id = db.link(owner, "model-globals").ok()?;
    global_directory(db.get(id)).ok()??;
    Some(id)
}

/// Retain the small, versioned prefix between the combination name and
/// the component records in the import report. Its aperture codes are
/// not the public display enumeration. Never interpret them as flags.
pub(super) fn unmapped_view_settings(db: &Records, book: &model_options::Book) -> BTreeMap<String, Value> {
    let mut settings = BTreeMap::new();
    for &id in db.ids("model-globals") {
        if settings.len() == book.sets.len() {
            break;
        }
        let key = native_guid(id);
        if !book.sets.contains_key(&key) {
            continue;
        }
        let v = db.get(id);
        let Ok(Some((name, count))) = global_directory(v) else { continue };
        let (Ok(version), Ok(units)) = (v.short(45), v.int(name)) else { continue };
        let start = name + 4 + 2 * units;
        if let Some(prefix) = v.0.get(start..count - 89)
            && let Ok(components) = v.bytes(count - 89, 89)
        {
            // Keep the entire versioned block, including symbols without
            // a native counterpart and unknown detail levels.
            settings.insert(key.to_string(), json!({"revision":version, "prefix":prefix, "components":components}));
        }
    }
    settings
}

pub(super) fn model_globals<'a>(
    db: &'a Records,
    progress: &Progress,
    mut partial: impl FnMut(Id, &str),
) -> Result<(model_options::Book, Vec<model_options::ProjectLibrary<'a>>)> {
    use model_options::{Book, Combination, Library};
    let mut globals = Vec::new();
    let mut book = Book::default();
    let mut targets = HashMap::<Id, Vec<&'static str>>::new();
    for (role, options) in [("3DSC", layers::model_window_options(db)), ("2DSC", layers::plan_window_options(db))] {
        let Some(options) = options else { continue };
        let Ok(owner) = db.link(options, "view-model") else { continue };
        match db.many(db.get(owner), "model-globals").as_slice() {
            [] => {}
            [id] => targets.entry(*id).or_default().push(role),
            _ => partial(owner, "ambiguous model options combination"),
        }
    }
    for &view in db.ids("saved-view") {
        progress.check()?;
        if let Ok(source) = db.one(db.get(view), "view-source")
            && let Ok(options) = db.one(source, "view-options")
            && let Some(id) = combination_id(db, options)
        {
            targets.entry(id).or_default();
        }
    }
    for &id in db.ids("model-globals") {
        progress.check()?;
        let v = db.get(id);
        let name_and_offset = match global_directory(v) {
            Ok(Some(pair)) => pair,
            Ok(None) => continue,
            Err(why) => {
                partial(id, &why);
                continue;
            }
        };
        let Ok(name) = v.text(name_and_offset.0) else {
            partial(id, "invalid model options name");
            continue;
        };
        // Keep unnamed snapshots only when a view still uses them.
        if name.trim().is_empty() && !targets.contains_key(&id) {
            continue;
        }
        if book.sets.len() >= 4096 {
            partial(id, "model options combination limit");
            break;
        }
        let roles = targets.get(&id).map_or(&[][..], Vec::as_slice);
        // The fixed records have already passed their own bounds check.
        // A bad table directory invalidates all its cross-references, but
        // must not unlink the view or change which combination it uses.
        let key = native_guid(id);
        let parts = component_options(v, name_and_offset.1, |why| partial(id, why));
        book.sets.insert(key, Combination { name, parts, ..Combination::default() });
        if roles.contains(&"3DSC") {
            book.model = Some(key);
        }
        if roles.contains(&"2DSC") {
            book.plan = Some(key);
        }
        let tables = match global_tables(v, name_and_offset.1) {
            Ok(tables) => tables,
            Err(why) => {
                partial(id, &why);
                continue;
            }
        };
        for GlobalTable { name, guid, bytes, .. } in tables {
            progress.check()?;
            #[cfg(feature = "archicad")]
            let fields = match openarchistudio_objects::view_parameters(bytes, |key, kind, hidden, [rows, columns], values| {
                model_options::Field { name: key.into(), kind: kind.into(), hidden, rows, columns, values, ..Default::default() }
            }) {
                Ok(fields) => fields,
                Err(why) => {
                    partial(id, &why);
                    continue;
                }
            };
            #[cfg(not(feature = "archicad"))]
            let fields = {
                partial(id, "library option values require the object reader");
                Vec::new()
            };
            globals.push(model_options::ProjectLibrary {
                id,
                table: bytes,
                plan: roles.contains(&"2DSC"),
                model: roles.contains(&"3DSC"),
                library: Library { name, guid, fields, ..Library::default() },
            });
        }
    }
    Ok((book, globals))
}

// AC27 part records contain the main ID at byte 51. The GUID fields
// have the same mixed-endian layout as the external GSM header.
fn guid(data: Data<'_>, at: usize) -> Option<String> {
    let mut b: [u8; 16] = data.bytes(at, 16).ok()?.try_into().ok()?;
    if b == [0; 16] {
        return None;
    }
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    let raw = format!("{:032x}", u128::from_be_bytes(b));
    Some(format!("{}-{}-{}-{}-{}", &raw[..8], &raw[8..12], &raw[12..16], &raw[16..20], &raw[20..]))
}

pub(super) fn main_guid(data: Data<'_>) -> Option<String> {
    if data.id(0) == Ok(rof::EARLIER_PART) {
        return None;
    }
    guid(data, 51)
}

// A migrated part keeps its original revision in the part record. The
// placement's unique marker identifies the loaded definition for its
// current parameter table. Never follow a marker for a different object.
pub(super) fn loaded_marker<'a>(db: &'a Records, owner: Data<'_>, part: Data<'_>) -> Option<Data<'a>> {
    let marker = db.one(owner, "marker").ok()?;
    let object = part.id(51).ok()?;
    (object != 0 && marker.id(46).ok()? == object && marker.id(62).ok()? != 0).then_some(marker)
}

fn loaded_revision(db: &Records, owner: Data<'_>, part: Data<'_>) -> Option<String> {
    loaded_marker(db, owner, part).and_then(|marker| guid(marker, 62)).or_else(|| guid(part, 67))
}

pub(super) fn revision(db: &Records, owner: Data<'_>, part: Data<'_>) -> Option<openarchistudio_core::engine::PartRevision> {
    Some((main_guid(part)?, loaded_revision(db, owner, part)?))
}

// One library definition can have many physical hosts. Only values shared
// by every placement of this exact revision can be defaults for the object.
// Keep the distinct sets for review without duplicating whole wall records.
#[derive(Default)]
struct OpeningGroup {
    common: Option<Value>,
    profiles: BTreeMap<String, usize>,
}

impl OpeningGroup {
    fn record(&mut self, data: Value) {
        *self.profiles.entry(data.to_string()).or_default() += 1;
        if let Some(previous) = &mut self.common {
            if let Some(map) = previous.as_object_mut() {
                map.retain(|name, value| data.get(name) == Some(value));
            }
        } else {
            self.common = Some(data);
        }
    }

    fn details(&self) -> Result<Value> {
        let mut profiles = Vec::new();
        for (profile, count) in &self.profiles {
            let mut item: Value = serde_json::from_str(profile).map_err(|e| e.to_string())?;
            item["placements"] = json!(count);
            profiles.push(item);
        }
        Ok(json!({"shared":self.common,"profiles":profiles}))
    }
}

pub(super) struct HostIndex {
    storeys: Option<Storeys>,
    composites: wall_data::Composites,
    materials: HashMap<usize, Option<usize>>,
    dimensions: HashMap<Id, Option<HostDimensions>>,
}

struct HostDimensions {
    depth: f64,
    height: f64,
    material: usize,
    axis: Option<Box<HostingAxis>>,
}

impl HostDimensions {
    fn depth_at(&self, insert: Id) -> f64 {
        let Some(axis) = &self.axis else { return self.depth };
        let Some(&offset) = axis.offsets.get(&insert) else { return self.depth };
        let length = axis.ends[0].dist(axis.ends[1]);
        openarchistudio_core::walls::stepped_opening(&axis.profile, length, offset, self.depth).map_or(self.depth, |(depth, _)| depth)
    }
}

// A polygonal wall's nominal thickness need not span the opening. Use the
// same axis as the native wall, including its fallback for an unresolved axis.
fn opening_dimensions(
    db: &Records,
    wall: Data<'_>,
    storeys: Option<&Storeys>,
    composites: &wall_data::Composites,
) -> Result<HostDimensions> {
    let story = storeys.and_then(|s| Some((&s.levels, *s.databases.get(&db.link(wall, "database").ok()?)?)));
    let wall = host_fields(db, wall)?;
    let section = wall_data::Section::read(wall, story, composites)?;
    let (height, material) = (section.height, section.material);
    if section.polygon
        && let Ok(axis) = hosting_axis(db, wall, section.at)
    {
        let depth = axis.thickness;
        return Ok(HostDimensions { depth, height, material, axis: Some(Box::new(axis)) });
    }
    Ok(HostDimensions { depth: section.thickness, height, material, axis: None })
}

fn host_fields<'a>(db: &Records, wall: Data<'a>) -> Result<Data<'a>> {
    if earlier::Layout::read(db) == Some(earlier::Layout::Wide) { earlier::Layout::wide_wall(wall) } else { Ok(wall) }
}

impl HostIndex {
    pub(super) fn read(db: &Records, cancelled: &dyn Fn() -> bool) -> Result<Self> {
        let mut materials = HashMap::new();
        for &id in db.ids("building") {
            if cancelled() {
                return Err("cancelled".into());
            }
            let v = db.get(id);
            if let Ok(start) = v.int(55).map(|n| 59 + 2 * n)
                && let Ok(index) = v.int(start + 2)
            {
                let surface = building_surface(v, start).ok().filter(|s| *s > 0);
                materials.entry(index).and_modify(|slot| *slot = None).or_insert(surface);
            }
        }
        Ok(Self { storeys: Storeys::read(db).ok(), composites: wall_data::Composites::read(db), materials, dimensions: HashMap::new() })
    }

    fn opening(&mut self, db: &Records, insert: Id, part: Id, kind: &str) -> Value {
        let mut data = json!({"kind":kind});
        let Ok(owner) = openings::fields(db, db.get(insert)) else { return data };
        // The built-in reveal is distinct from the frame inset
        // and from the library part's own scripted cut. Preserve dormant
        // dimensions too: only the explicit switch selects this feature.
        if let Ok(at) = openings::station_at(owner)
            && let (Ok([head, sill, left, right]), Ok(on @ 0..=1)) = (owner.point(at + 56), owner.byte(at + 88))
        {
            data["built_in_reveal"] = json!({
                "enabled": on != 0, "head_mm": head, "sill_mm": sill, "left_mm": left, "right_mm": right,
            });
        }
        // Use the same precision as the part's length inputs. A range such
        // as a rise up to A/2 must still include its endpoint when translated.
        if let (Ok(width), Ok(height)) = (owner.number(123), owner.number(131))
            && width > 0.
            && height > 0.
        {
            data["width_mm"] = json!(width * 1000.);
            data["height_mm"] = json!(height * 1000.);
        }
        if kind == "door"
            && let Ok(hand @ 0..=1) = owner.byte(118)
        {
            data["flip_hand"] = json!(hand != 0);
        }
        if let Ok(params) = Params::load(db, part, kind) {
            let frame = params.first(&["ifc_liningdepth", "gs_frame_thk"], 0.);
            if frame > 0. {
                data["frame_depth_mm"] = json!(frame);
            }
        }
        let Ok(id) = db.link(owner, "wall") else { return data };
        let wall = db.get(id);
        // Computing the axis visits all hosted inserts. Share it across this wall.
        let dimensions =
            self.dimensions.entry(id).or_insert_with(|| opening_dimensions(db, wall, self.storeys.as_ref(), &self.composites).ok());
        if let Some(section) = dimensions
            && section.depth > 0.
        {
            data["wall_thickness_mm"] = json!(section.depth_at(insert));
            data["wall_height_mm"] = json!(section.height);
            if let Some(surface) = self.materials.get(&section.material) {
                data["building_material"] = json!(section.material);
                if let Some(surface) = surface {
                    data["base_surface"] = json!(surface);
                }
            }
        }
        if kind == "window"
            && let Some(storeys) = &self.storeys
            && let (Ok(floor), Ok(base)) = (storeys.elevation(db, owner), storeys.elevation(db, wall))
            && let Ok(fields) = host_fields(db, wall)
            && let Ok(offset) = wall_start(fields).and_then(|at| fields.mm(at + 161))
            && let Ok((sill, _)) = openings::sill(owner, floor, base + offset)
        {
            data["sill_mm"] = json!(sill);
        }
        data
    }

    /// What the scripts of `part` read of its wall where `owner` stands, and how deep it sits there.
    pub(super) fn placed(&mut self, db: &Records, insert: Id, part: Id, kind: &str) -> Value {
        let mut data = self.opening(db, insert, part, kind);
        let Ok(owner) = openings::fields(db, db.get(insert)) else { return data };
        if let Ok(reveal) = openings::station_at(owner).and_then(|at| owner.mm(at + 48)) {
            data["reveal_mm"] = json!(reveal);
        }
        if let (Ok(side), Ok(from), Ok(framed)) = (owner.byte(119), owner.byte(120), openings::framed(owner)) {
            data["reveal_side"] = json!(side != from && framed);
        }
        if let Ok(hand @ 0..=1) = owner.byte(118) {
            data["flip_hand"] = json!(hand != 0);
        }
        data
    }
}

/// Inspect selected files. With a project, only referenced object definitions
/// are returned. The full macro set remains available during conversion.
pub fn source_report(reader: ObjectReader, paths: &[PathBuf], settings: &Value, cancelled: &dyn Fn() -> bool) -> Result<Value> {
    if settings.get("pln_openings").is_some() {
        return Err("opening context comes from the selected project".into());
    }
    let mut projects = paths.iter().filter(|p| is_archicad_project(p));
    let Some(project) = projects.next() else { return reader(paths, settings, cancelled) };
    if projects.next().is_some() {
        return Err("select one Archicad project or archive at a time".into());
    }
    let format = if project.extension().is_some_and(|s| s.eq_ignore_ascii_case("pla")) { "PLA" } else { "PLN" };
    let sources = paths.iter().filter(|p| !is_archicad_project(p)).cloned().collect::<Vec<_>>();
    if cancelled() {
        return Err("cancelled".into());
    }
    let db = records_with_cancel(project, &Progress::new(), cancelled)?;
    // Release project records before indexing the much larger libraries.
    let mut hosts = HostIndex::read(&db, cancelled)?;
    let mut openings = BTreeMap::<String, OpeningGroup>::new();
    let mut opening_count = 0usize;
    let mut with_wall = 0usize;
    let mut references = BTreeMap::new();
    let mut missing = BTreeMap::new();
    let mut total = 0usize;
    for kind in ["object", "door", "window", "skylight"] {
        for &id in db.ids(kind) {
            if cancelled() {
                return Err("cancelled".into());
            }
            let owner = db.get(id);
            if kind == "object" && db.many(owner, "database").is_empty() {
                continue;
            }
            let parts = db.many(owner, "part");
            total += 1;
            let [part] = parts.as_slice() else {
                *missing.entry(format!("{kind}.no_unique_part")).or_insert(0usize) += 1;
                continue;
            };
            let source = db.get(*part);
            let Some(main) = main_guid(source) else {
                *missing.entry(format!("{kind}.no_guid")).or_insert(0usize) += 1;
                continue;
            };
            let original = guid(source, 67).unwrap_or_default();
            let revision = loaded_revision(&db, owner, source).unwrap_or_default();
            if matches!(kind, "door" | "window") {
                opening_count += 1;
                let data = hosts.opening(&db, id, *part, kind);
                with_wall += usize::from(data.get("wall_thickness_mm").is_some());
                openings.entry(format!("{main}/{revision}")).or_default().record(data);
            }
            *references.entry((main, revision, original, kind)).or_insert(0usize) += 1;
        }
    }
    drop(hosts);
    drop(db);
    let mut filter = settings.clone();
    if !(filter.is_null() || filter.is_object()) || filter.get("guids").is_some() {
        return Err("use settings.guids only without an Archicad project or archive selection".into());
    }
    filter["guids"] = json!(references.keys().map(|(id, ..)| id).collect::<std::collections::BTreeSet<_>>());
    if !openings.is_empty() {
        let contexts = openings.iter().filter(|(k, _)| !k.ends_with('/')).map(|(k, v)| (k, &v.common)).collect::<BTreeMap<_, _>>();
        filter["pln_openings"] = json!(contexts);
    }
    let mut report = if sources.is_empty() { json!({"entries":[]}) } else { reader(&sources, &filter, cancelled)? };
    let rows = report["entries"].as_array_mut().ok_or("missing entries")?;
    let mut known = HashMap::<String, Vec<usize>>::new();
    for (i, row) in rows.iter().enumerate() {
        if row["status"] != "dependency"
            && let Some(s) = row["guid"].as_str().filter(|s| s.len() == 36)
        {
            known.entry(s.to_ascii_lowercase()).or_default().push(i);
        }
    }
    let mut used = BTreeMap::<usize, (usize, usize)>::new();
    let mut matched = 0usize;
    let mut exact = 0usize;
    let mut original_matches = 0usize;
    for ((main, revision, original, kind), count) in references {
        if cancelled() {
            return Err("cancelled".into());
        }
        let candidates = known.get(&main).map_or(&[][..], Vec::as_slice);
        let revisions = candidates
            .iter()
            .copied()
            .filter(|&i| !revision.is_empty() && rows[i]["revision"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(&revision)))
            .take(2)
            .collect::<Vec<_>>();
        let selected = if let [i] = revisions.as_slice() {
            used.entry(*i).or_default().0 += count;
            exact += count;
            *i
        } else if let [i] = candidates {
            used.entry(*i).or_default().1 += count;
            *i
        } else {
            let reason = if candidates.is_empty() { "missing" } else { "ambiguous" };
            *missing.entry(format!("{kind}.{reason}.{main}")).or_insert(0usize) += count;
            continue;
        };
        matched += count;
        if !original.is_empty() && rows[selected]["revision"].as_str().is_some_and(|r| r.eq_ignore_ascii_case(&original)) {
            original_matches += count;
        }
    }
    let mut selected = Vec::new();
    let mut converted = 0usize;
    for (i, (verified, other)) in used {
        let mut row = rows[i].take();
        let count = verified + other;
        if other > 0 {
            row["unverified_revisions"] = json!(other);
            row["issues"]
                .as_array_mut()
                .ok_or("missing issues")?
                .push(json!(format!("{format} revision not confirmed for {other} of {count} placements. Compare the library versions.")));
            if row["status"] == "converted" {
                row["status"] = json!("partial");
            }
        }
        if verified > 0
            && let (Some(id), Some(rev)) = (row["guid"].as_str(), row["revision"].as_str())
            && let Some(group) = openings.get(&format!("{id}/{rev}").to_ascii_lowercase())
        {
            row["opening"] = group.details()?;
            if group.profiles.len() > 1 {
                row["issues"]
                    .as_array_mut()
                    .ok_or("missing issues")?
                    .push(json!(format!("Different {format} opening placements. Only shared values are used for preview.")));
                if row["status"] == "converted" {
                    row["status"] = json!("partial");
                }
            }
        }
        row["placements"] = json!(count);
        row["source_placements"] = json!(count);
        if row["status"] == "converted" {
            converted += count
        }
        selected.push(row);
    }
    for (reason, count) in &missing {
        selected.push(json!({"path":format!("{format}/{reason}"),"status":"unsupported","placements":count,"issues":["No unique external definition. Keep the existing project geometry."]}));
    }
    *rows = selected;
    report["project"] = json!({"placements":total,"linked":matched,"exact_revisions":exact,
        "original_revisions":original_matches,"converted":converted,"unresolved":missing});
    if opening_count > 0 {
        report["project"]["openings"] = json!({"identified":opening_count,"with_wall":with_wall});
    }
    Ok(report)
}
