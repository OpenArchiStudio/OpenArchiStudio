//! AC27 project layers, layer combinations and the view-specific visibility they drive.
use super::*;
use openarchistudio_core::model::{Element, View3D};
use openarchistudio_core::project_layers::{Combination, Layer};

/// The attribute header holds the working switches separately from
/// named layer combinations and the snapshots on individual views.
/// Keep unrecognised bits out of the model, in particular ownership.
fn working_layer(v: Data<'_>, index: usize, target: u32, current: &mut Combination) -> Result<()> {
    let flags = v.short(index + 4)?;
    if flags & 1 != 0 {
        current.hidden.insert(target);
    }
    if flags & 16 != 0 {
        current.wireframe.insert(target);
    }
    require(flags & !17 == 0, "unsupported working layer flags")
}

/// Each workspace window has its own display settings. Check the
/// database, the frame and the reciprocal links before using them.
fn window_source(db: &Records, kind: usize, frame_kind: usize) -> Option<Data<'_>> {
    let mut windows = db.ids("window-state").iter().copied().filter(|&id| db.get(id).short(47) == Ok(kind));
    let id = windows.next()?;
    let state = db.get(id);
    let database = state.id(51).ok()?;
    if windows.next().is_some()
        || !matches!(state.short(39).ok()?, 2 | 3)
        || !(kind == 0xffff && database == 0 || kind == 0 && db.is(database, "plan-database"))
    {
        return None;
    }
    let frame = db.one(state, "window-frame").ok()?;
    if frame.short(39).ok()? != 1 || frame.short(44).ok()? != frame_kind || db.link(frame, "window-state").ok()? != id {
        return None;
    }
    let source = db.one(state, "view-source").ok()?;
    if db.link(source, "window-state").ok()? != id
        || !db.many(source, "saved-view").is_empty()
        || !db.many(source, "navigator-clone").is_empty()
    {
        return None;
    }
    Some(source)
}

pub(super) fn plan_window(db: &Records) -> Option<(Id, Data<'_>)> {
    let source = window_source(db, 0, 1)?;
    let origin = db.one(source, "view-source").ok()?;
    Some((db.link(origin, "story").ok()?, db.one(source, "view-options").ok()?))
}

pub(super) fn plan_window_options(db: &Records) -> Option<Data<'_>> {
    plan_window(db).map(|(_, options)| options)
}

/// A plan can carry the same camera. A custom 3D window need not
/// link back to a Navigator projection.
pub(super) fn model_window_options(db: &Records) -> Option<Data<'_>> {
    let source = window_source(db, 0xffff, 9)?;
    match db.many(source, "view-source").as_slice() {
        [] => {}
        [origin] => {
            db.one(db.get(*origin), "projection-3d").ok()?;
        }
        _ => return None,
    }
    let options = db.one(source, "view-options").ok()?;
    let projection = db.one(options, "view-projection").ok()?;
    if !matches!(projection.short(39).ok()?, 8 | 9) || projection.byte(90).ok()? > 1 {
        return None;
    }
    Some(options)
}

pub(super) fn model_window_edges(db: &Records) -> Option<bool> {
    let settings = db.one(model_window_options(db)?, "view-projection").ok()?;
    super::views::projection_edges(db, settings)
}

fn model_window_layers(db: &Records) -> Option<Id> {
    let layers = db.one(model_window_options(db)?, "view-layers").ok()?;
    let key = db.link(layers, "layer-combination").ok()?;
    (layers.text(53).ok()? == db.get(key).text(59).ok()?).then_some(key)
}

/// The unfiltered combination stays available for inspection. Give the
/// working view its own switches even if a named combination happens to
/// match. Append this view last to preserve the ids of imported items.
pub(super) fn working_view(
    m: &mut Model,
    mut current: Combination,
    settings: &[Id],
    edges: Option<bool>,
    structure: Option<openarchistudio_core::graphics::StructureDisplay>,
) -> Result<()> {
    let unchanged = current.hidden.is_empty()
        && current.wireframe.is_empty()
        && current.locked.is_empty()
        && current.intersection_groups == m.project_layers.catalogue.combinations[&0].intersection_groups;
    if unchanged && edges != Some(false) && structure.unwrap_or_default() == openarchistudio_core::graphics::StructureDisplay::EntireModel {
        return Ok(());
    }
    let existing = m.default_3d();
    if existing.is_some_and(|id| m.layer_combination(id) != 0) {
        return Ok(());
    }
    let key = if unchanged {
        0
    } else {
        let table = &mut m.project_layers.catalogue.combinations;
        let key = table.keys().next_back().copied().unwrap_or_default().checked_add(1).ok_or("combination overflow")?;
        current.name = "{3D}".to_owned();
        current.custom = true;
        table.insert(key, current);
        key
    };
    if let Some(id) = existing {
        if let Some(Element::View3D(view)) = m.elements.get_mut(id) {
            view.graphics.layer_combination = key;
            if let Some(mode) = structure {
                view.graphics.structure = mode;
            }
            if let Some(edges) = edges {
                view.display.edges = edges;
            }
        }
    } else {
        let mut view = View3D::default_view();
        view.graphics = openarchistudio_core::graphics::Graphics::for_camera(None);
        view.graphics.structure = structure.unwrap_or_default();
        view.graphics.layer_combination = key;
        if let Some(edges) = edges {
            view.display.edges = edges;
        }
        let element = Element::View3D(view);
        if let &[source] = settings
            && m.elements.get(native_guid(source)).is_none()
        {
            let id = m.fresh_id();
            m.elements.insert_as(id, native_guid(source), element)?;
        } else {
            m.insert(element);
        }
    }
    Ok(())
}

fn attribute(v: Data<'_>, at: usize) -> Result<(String, u32, usize)> {
    let name = v.text(at)?;
    let index = at + 6 + 2 * v.int(at)?;
    let key = u32::try_from(v.int(index)?).map_err(|_| "layer index")?;
    require(key > 0, "invalid attribute index")?;
    Ok((name, key, index))
}

#[test]
fn working_layer_switches_seed_only_the_model_view_and_keep_the_all_layers_choice() {
    use openarchistudio_core::project_layers::Layer;
    let mut m = Model::new("Site");
    let mut combo = Combination::default();
    let c = &mut m.project_layers.catalogue;
    for (key, flags) in [(12, 1), (13, 16), (14, 17), (15, 0)] {
        c.layers.insert(key, Layer { name: format!("Group {key}"), folder: String::new() });
        let mut bytes = [0; 19];
        bytes[17] = flags;
        working_layer(Data(&bytes), 13, key, &mut combo).unwrap();
    }
    let all = c.combinations[&0].clone();
    assert!(working_layer(Data(&[0; 8]), 3, 12, &mut combo).is_err());
    let source = 0x40321a5ba7334c2b83d713889cb275f1;
    working_view(&mut m, combo, &[source], None, None).unwrap();
    let view = m.default_3d().unwrap();
    assert_eq!(m.guid(view), native_guid(source));
    let state = m.layer_state(view).unwrap();
    assert!(state.custom);
    assert_eq!(state.hidden, [12, 14].into());
    assert_eq!(state.wireframe, [13, 14].into());
    assert_eq!(m.project_layers.catalogue.combinations[&0], all);
    assert!(m.project_layers.catalogue.combinations[&0].hidden.is_empty());
    let (saved, warnings) = Model::read(&m.to_json().unwrap()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(saved.layer_state(saved.default_3d().unwrap()), Some(state));
}

fn unique(mut name: String, used: &mut HashSet<String>) -> String {
    let original = name.clone();
    let mut i = 1;
    while !used.insert(name.trim().to_lowercase()) {
        i += 1;
        name = format!("{original} ({i})");
    }
    name
}

impl Project<'_> {
    pub(super) fn project_layers(&mut self) -> Result<(HashMap<Id, u32>, Combination)> {
        let mut current = Combination::default();
        let db = self.db;
        let m = self.session.model_mut();
        let c = &mut m.project_layers.catalogue;
        let mut keys = HashMap::new();
        // The file's layers are the project's, in place of those a new one starts with: `settle_layers` says which stand in for them.
        if !db.ids("layer").is_empty() {
            c.layers.retain(|k, _| *k == 0);
            c.combinations.retain(|k, _| *k == 0);
            c.stand_ins = (1..=11).map(|k| (k, 0)).collect();
        }
        let mut used: HashSet<_> = c.layers.values().map(|l| l.name.trim().to_lowercase()).collect();
        for &id in db.ids("layer") {
            self.progress.check()?;
            let Ok((name, key, index)) = attribute(db.get(id), 55) else {
                self.report.skip("layer", id, "attribute");
                continue;
            };
            let Some(target) = key.checked_add(12) else {
                self.report.skip("layer", id, "index overflow");
                continue;
            };
            if keys.insert(key, target).is_some() {
                self.report.skip("layer", id, "duplicate index");
                continue;
            }
            // The product's always available layer has a control character as its stored name.
            let name = if name.trim().is_empty() || name.chars().any(char::is_control) { format!("Layer {key}") } else { name };
            if let Err(why) = working_layer(db.get(id), index, target, &mut current) {
                self.report.partial(id, &why);
            }
            if let Ok(group) = db.get(id).int(index + 33)
                && let Some(base) = c.combinations.get_mut(&0)
            {
                base.set_intersection_group(target, group as u32);
            }
            c.layers.insert(target, Layer { name: unique(name, &mut used), folder: String::new() });
        }
        let mut used: HashSet<_> = c.combinations.values().map(|l| l.name.trim().to_lowercase()).collect();
        let mut names = HashMap::new();
        let mut custom = HashMap::new();
        let mut tables = HashMap::new();
        current.intersection_groups.clone_from(&c.combinations[&0].intersection_groups);
        let window = model_window_layers(db);
        let mut combinations = db.ids("layer-combination").to_vec();
        // Resolve named attributes first. Local snapshots have neither a
        // public name nor an attribute index and refer to a single view.
        combinations.sort_unstable_by_key(|&id| (db.get(id).int(59) == Ok(0), id));
        for id in combinations {
            self.progress.check()?;
            let v = db.get(id);
            let parse = || -> Result<_> {
                let local = v.int(59)? == 0 && v.int(65)? == 0;
                let mut table = None;
                let (name, key, index, owner) = if local {
                    let settings = db.one(v, "view-layers")?;
                    let options = db.one(settings, "view-options")?;
                    let view = db.one(options, "view-source")?;
                    let owner = navigator::view_link(db, view)
                        .ok()
                        .filter(|&node| {
                            !db.is(node, "navigator-clone")
                                || navigator::options(db, node).is_ok_and(|active| std::ptr::eq(active.0, options.0))
                        })
                        .map(native_guid);
                    if owner.is_none() {
                        // A report window points to a scheme through its database.
                        // Match the scheme's internal ID, independent of title or row order.
                        table = db
                            .one(view, "window-state")
                            .ok()
                            .and_then(|state| db.one(state, "schedule-db").ok())
                            .and_then(|table| {
                                ["schedule-scheme", "component-scheme", "surface-scheme"]
                                    .into_iter()
                                    .find_map(|role| db.one(table, role).ok())
                            })
                            .and_then(|scheme| Some((scheme.id(49).ok()?, scheme.text(81).ok()?)));
                    }
                    let label = m
                        .browser
                        .sources
                        .iter()
                        .find(|s| Some(s.id) == owner)
                        .map(|s| s.name.clone())
                        .or_else(|| table.as_ref().map(|(_, label)| label.clone()))
                        .unwrap_or_else(|| format!("{:08x}", id >> 96));
                    let next =
                        c.combinations.keys().next_back().copied().unwrap_or_default().checked_add(1).ok_or("combination overflow")?;
                    (label, next, 65, owner)
                } else {
                    let (name, key, index) = attribute(v, 59)?;
                    (name, key.checked_add(5).ok_or("combination overflow")?, index, None)
                };
                require(!name.trim().is_empty(), "empty layer combination")?;
                let count = v.int(index + 35)?;
                let start = index + 41;
                v.bytes(start, count.checked_mul(13).ok_or("layer list overflow")?)?;
                let mut combo = Combination::default();
                let mut partial = false;
                let mut covered = HashSet::new();
                for i in 0..count {
                    let p = start + 13 * i;
                    let Some(&k) = keys.get(&(v.int(p)? as u32)) else {
                        partial = true;
                        continue;
                    };
                    let hidden = v.byte(p + 4)?;
                    let locked = v.byte(p + 5)?;
                    if window == Some(id) && hidden <= 1 && locked <= 1 {
                        covered.insert(k);
                    }
                    if hidden == 1 {
                        combo.hidden.insert(k);
                    }
                    if locked == 1 {
                        combo.locked.insert(k);
                    }
                    match v.byte(p + 6)? {
                        1 => {
                            combo.wireframe.insert(k);
                        }
                        0 => {}
                        _ => partial = true,
                    }
                    combo.set_intersection_group(k, v.int(p + 7)? as u32);
                }
                // Never combine a stale or partial snapshot with the active
                // plan's switches. Each project layer must appear once.
                let working = !partial && count != 0 && covered.len() == count && count == db.ids("layer").len();
                Ok((name, key, combo, partial, local, owner, table, working))
            };
            match parse() {
                Ok((name, key, mut combo, partial, local, owner, table, working)) if !c.combinations.contains_key(&key) => {
                    if working {
                        current = combo.clone();
                    }
                    if let Some(view) = owner {
                        custom.insert(view, key);
                    } else if let Some((scheme, _)) = table {
                        tables.insert(scheme, key);
                    } else if !local {
                        names.insert(name.clone(), key);
                    } else if !working {
                        self.report.partial(id, "layer snapshot without a public view");
                    }
                    // A snapshot is one view's switches, with nothing to choose it by.
                    combo.custom = local;
                    combo.name = if local { name } else { unique(name, &mut used) };
                    c.combinations.insert(key, combo);
                    if partial {
                        self.report.partial(id, "invalid layer display mode or missing layer");
                    }
                }
                Ok(_) => self.report.skip("layer combination", id, "duplicate index"),
                Err(e) => self.report.skip("layer combination", id, &e),
            }
        }
        let there: HashSet<u32> = c.combinations.keys().copied().collect();
        let gone: Vec<_> = m
            .elements
            .iter()
            .filter(|(_, e)| openarchistudio_core::graphics::graphics_of_element(e).is_some_and(|g| !there.contains(&g.layer_combination)))
            .map(|(id, _)| *id)
            .collect();
        for id in gone {
            if let Some(g) = m.elements.get_mut(id).and_then(openarchistudio_core::graphics::graphics_mut) {
                g.layer_combination = 0;
            }
        }
        let c = &m.project_layers.catalogue;
        for source in &mut m.browser.sources {
            if let Some(&key) = custom.get(&source.id).or_else(|| names.get(&source.layers)) {
                if source.layers.is_empty() {
                    source.layers = c.combinations[&key].name.clone();
                }
                let steps = self.section_steps.get(&source.id).into_iter().flatten().copied();
                for id in std::iter::once(source.id).chain(steps) {
                    if let Some(graphics) = m.elements.get_mut(id).and_then(openarchistudio_core::graphics::graphics_mut) {
                        graphics.layer_combination = key;
                    }
                }
            }
        }
        // A chain is one source record but every native segment is
        // independently visible, pickable and editable in a plan.
        for (id, element) in m.elements.iter() {
            if let openarchistudio_core::model::Element::Dimension3D(d) = element
                && let Some(chain) = &d.chain
            {
                let source = native_guid(chain.source.as_u128()).as_u128();
                if db.is(source, "dimension") {
                    let record = db.get(source);
                    let guid = m.guid(id);
                    if let Ok(layer) = record.int(98)
                        && let Some(&key) = keys.get(&(layer as u32))
                    {
                        m.project_layers.members.insert(guid, key);
                    }
                    if let Ok(rank @ 1..=14) = record.byte(95) {
                        m.project_layers.display_order.insert(guid, rank as u8);
                    }
                }
            }
        }
        // Door and window visibility follows the host's layer, but their
        // symbols have their own stacking order. The priority byte precedes
        // the layer attribute by three bytes in each typed element header.
        for role in ["door", "window"] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if let Ok(rank @ 1..=14) = db.get(id).byte(95)
                    && m.elements.get(guid).is_some()
                {
                    m.project_layers.display_order.insert(guid, rank as u8);
                }
            }
        }
        for (role, at) in [
            ("wall", 90),
            ("shell", 98),
            ("stair", 90),
            ("roof", 102),
            ("multi-roof", 102),
            ("railing", 86),
            ("opening", 90),
            ("zone", 86),
            ("label", 86),
            ("floor", 90),
            ("beam", 630),
            ("morph", 86),
            ("curtain-wall", 86),
            ("column", 626),
            ("object", 94),
            ("line", 94),
            ("arc", 90),
            ("note", 86),
            ("picture", 86),
            ("drawing", 86),
            ("hatch", 86),
        ] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if m.elements.get(guid).is_none() {
                    continue;
                }
                if let Ok(rank @ 1..=14) = db.get(id).byte(at - 3) {
                    m.project_layers.display_order.insert(guid, rank as u8);
                }
                // The linked visibility block is shared across structural classes.
                // Automatically computed spans also carry neighbouring counts.
                // Only interpret them as a manual range with the home flag set.
                if matches!(
                    role,
                    "wall" | "column" | "beam" | "roof" | "multi-roof" | "morph" | "floor" | "shell" | "stair" | "railing" | "curtain-wall"
                ) && let Ok(v) = db.one(db.get(id), "story-visibility")
                    && v.byte(47) == Ok(1)
                {
                    use openarchistudio_core::project_layers::Stories;
                    let stories = match (v.byte(48), v.byte(49), v.short(50), v.short(52)) {
                        (Ok(0), Ok(0), Ok(0), Ok(0)) => Some(Stories::Home),
                        (Ok(0), Ok(0), Ok(0), Ok(1)) => Some(Stories::HomeAbove),
                        (Ok(0), Ok(0), Ok(1), Ok(0)) => Some(Stories::HomeBelow),
                        (Ok(0), Ok(0), Ok(1), Ok(1)) => Some(Stories::HomeAdjacent),
                        (Ok(1), Ok(1), _, _) => Some(Stories::All),
                        _ => None,
                    };
                    if let Some(stories) = stories {
                        m.project_layers.symbols.entry(guid).or_default().stories = stories;
                    }
                }
                if role == "opening" {
                    // A standalone wall cut inherits the host layer, even
                    // though its own element header contains layer 1.
                    continue;
                }
                if let Some(&key) = db.get(id).int(at).ok().and_then(|k| keys.get(&(k as u32))) {
                    m.project_layers.members.insert(guid, key);
                    if role == "object" {
                        let own = self.objects.pens.get(&id).and_then(|n| u8::try_from(*n).ok());
                        if let Some(n) = own.or_else(|| objects::instance_pen(db.get(id))) {
                            m.pen_sets.numbers.insert(guid, n);
                        }
                    }
                } else if !keys.is_empty() {
                    self.report.partial(id, "unresolved layer");
                }
            }
        }
        Ok((tables, current))
    }

    /// Where a new element goes: on the layer that most of its kind are on in the file, in place of the standard one the file hasn't.
    /// What was read and has no layer stays on the one always shown.
    pub(super) fn settle_layers(&mut self) {
        use openarchistudio_core::project_layers::{assignable, automatic};
        let m = self.session.model_mut();
        if m.project_layers.catalogue.stand_ins.is_empty() {
            return;
        }
        let mut counts: BTreeMap<u32, BTreeMap<u32, usize>> = BTreeMap::new();
        let mut loose = Vec::new();
        for (&id, e) in m.elements.iter() {
            let kind = automatic(e);
            if kind == 0 || !assignable(e) || m.layer_owner(id) != id {
                continue;
            }
            let guid = m.guid(id);
            match m.project_layers.members.get(&guid) {
                Some(&layer) => *counts.entry(kind).or_default().entry(layer).or_default() += 1,
                None => loose.push((guid, 0)),
            }
        }
        m.project_layers.members.extend(loose);
        for (kind, layers) in counts {
            if let Some((&layer, _)) = layers.iter().max_by_key(|(k, n)| (**n, std::cmp::Reverse(**k))) {
                m.project_layers.catalogue.stand_ins.insert(kind, layer);
            }
        }
    }
}
