//! The project's library, as elements are, has ids and GUIDs: each type, material, picture, object, project parameter, view
//! filter, view template, phase, phase filter, design option set and design option. Its id comes from the same count as the
//! elements' (an id names one thing in the whole project); its GUID is made once and never changes, and survives renames.
//!
//! What uses one names it in memory, as the code always has (`type_name`, a layer's `material`, a view's `template`…), and
//! [`Library`] knows which name is which GUID. In a file, every such name is the GUID instead ([`Model::to_json`]), and an
//! element's values of project parameters are keyed by theirs: renaming changes nothing a file holds but the name. A name
//! that is a GUID is refused, so the two never mix.

use crate::ids::Guid;
use crate::ids::Id;
use crate::model::Element;
use crate::model::Model;
use crate::model::Wall;
pub use openarchistudio_parametric::library::*;
use serde::Deserialize;
use serde::Serialize;
use serde::Serializer;
use serde::de;
use serde::de::Deserializer;
use serde_json::Value;
use std::collections::BTreeMap;
use std::collections::HashMap;
use std::sync::Arc;

/// Where the library's ids start, counting down.
pub const LAST_ID: Id = 999_999;

/// Only pristine, unused definitions can be represented by an installed revision.
/// The project owns the IDs of all sub-parts even before the first placement.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CatalogReference {
    id: String,
    revision: String,
    parts: Vec<(Id, Guid)>,
    /// Unavailable definitions keep their identities in the file, outside the live library.
    #[serde(skip)]
    entries: Vec<(Id, Entry)>,
}

pub(crate) struct StarterCatalog {
    pub objects: crate::shared::Shared<BTreeMap<String, crate::object::ObjectDefinition>>,
    revisions: std::sync::OnceLock<BTreeMap<String, String>>,
}

pub(crate) fn starter_catalog(language: crate::language::Language) -> &'static StarterCatalog {
    use crate::language::Language;
    use std::sync::OnceLock;
    static CATALOGS: [OnceLock<StarterCatalog>; Language::ALL.len()] = [const { OnceLock::new() }; Language::ALL.len()];
    CATALOGS[language as usize]
        .get_or_init(|| StarterCatalog { objects: crate::object::library(language).into(), revisions: OnceLock::new() })
}

impl StarterCatalog {
    fn revision(&self, name: &str) -> Option<&String> {
        self.revisions
            .get_or_init(|| {
                self.objects
                    .iter()
                    .filter_map(|(name, object)| {
                        let source = serde_json::to_value(object).ok()?;
                        Some((name.clone(), openarchistudio_oas::revision(&source)))
                    })
                    .collect()
            })
            .get(name)
    }

    fn instantiate(&self, name: &str, link: &CatalogReference) -> Option<crate::object::ObjectDefinition> {
        let template = self.objects.get(name)?;
        if template.library_id != link.id || self.revision(name)? != &link.revision {
            return None;
        }
        let mut object = template.clone();
        let mut count = 0;
        assign_object_parts(&mut object, &mut |id, guid| {
            if let Some(pair) = link.parts.get(count) {
                (*id, *guid) = *pair
            }
            count += 1;
        });
        (count == link.parts.len()).then_some(object)
    }
}

/// Stream one definition at a time, keeping project GUID references intact.
pub(crate) fn write_objects<S: Serializer>(
    entries: &BTreeMap<String, crate::object::ObjectDefinition>,
    serializer: S,
) -> Result<S::Ok, S::Error> {
    use serde::ser::{Error, SerializeMap};
    let mut map = serializer.serialize_map(Some(entries.len()))?;
    for (name, object) in entries {
        let mut data = serde_json::to_value(object).map_err(S::Error::custom)?;
        openarchistudio_oas::encode_fields(&mut data).map_err(S::Error::custom)?;
        map.serialize_entry(name, &data)?;
    }
    map.end()
}

/// A library entry: what it is, its name, its GUID.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Entry {
    pub kind: Kind,
    pub name: String,
    pub guid: Guid,
}

/// A part of a library entry, with an id and a GUID of its own that it holds itself, kept while it stays where it is
/// in its list: a type's layer, an object's form, plan symbol or connector. `what` it is, what it's `of` and its place there.
#[derive(Clone, Debug, PartialEq)]
pub struct Part {
    pub what: &'static str,
    pub of: String,
    /// The name of the type or object it's of.
    pub owner: String,
    pub index: usize,
    pub guid: Guid,
}

impl Part {
    /// As messages and listings name it: `layer 2 of wall type Exterior - 300mm`.
    pub fn name(&self) -> String {
        format!("{} {} of {}", self.what, self.index + 1, self.of)
    }
}

impl HasPart for crate::model::ShapePoint {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

impl HasPart for crate::model::SplitLine {
    fn ident(&mut self) -> (&mut Id, &mut Guid) {
        (&mut self.id, &mut self.guid)
    }
}

/// The library's parts by id, in chunks of ids that copies of the model share (a project's sketch lines are parts, a
/// hundred thousand of them in a big one), and their ids by GUID.
#[derive(Clone, Debug, Default)]
pub struct Parts {
    chunks: BTreeMap<Id, Arc<BTreeMap<Id, Part>>>,
    guids: BTreeMap<u16, Arc<HashMap<Guid, Id>>>,
    /// The GUIDs more than one part holds (out of step, for the sync to put right), with all their parts.
    shared: Arc<BTreeMap<Guid, std::collections::BTreeSet<Id>>>,
    len: usize,
}

const PART_CHUNK: u32 = 10;

fn guid_bucket(g: Guid) -> u16 {
    (g.as_u128() >> 116) as u16
}

impl Parts {
    pub fn get(&self, id: Id) -> Option<&Part> {
        self.chunks.get(&(id >> PART_CHUNK))?.get(&id)
    }

    pub fn contains_key(&self, id: Id) -> bool {
        self.get(id).is_some()
    }

    /// In order of id.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = (Id, &Part)> {
        self.chunks.values().flat_map(|c| c.iter().map(|(id, p)| (*id, p)))
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    pub fn first_id(&self) -> Option<Id> {
        self.iter().next().map(|(id, _)| id)
    }

    pub fn last_id(&self) -> Option<Id> {
        self.iter().next_back().map(|(id, _)| id)
    }

    /// The id of a part of GUID `g`.
    pub fn by_guid(&self, g: Guid) -> Option<Id> {
        self.guids.get(&guid_bucket(g))?.get(&g).copied()
    }

    pub fn insert(&mut self, id: Id, p: Part) {
        let g = p.guid;
        if let Some(old) = Arc::make_mut(self.chunks.entry(id >> PART_CHUNK).or_default()).insert(id, p) {
            self.forget_guid(old.guid, id);
        } else {
            self.len += 1;
        }
        let index = Arc::make_mut(self.guids.entry(guid_bucket(g)).or_default());
        match index.get(&g) {
            Some(&other) if other != id => {
                Arc::make_mut(&mut self.shared).entry(g).or_default().extend([other, id]);
            }
            _ => {
                index.insert(g, id);
            }
        }
    }

    pub fn remove(&mut self, id: Id) -> Option<Part> {
        let chunk = self.chunks.get_mut(&(id >> PART_CHUNK))?;
        if !chunk.contains_key(&id) {
            return None;
        }
        let p = Arc::make_mut(chunk).remove(&id)?;
        if chunk.is_empty() {
            self.chunks.remove(&(id >> PART_CHUNK));
        }
        self.len -= 1;
        self.forget_guid(p.guid, id);
        Some(p)
    }

    /// Whether more than one part holds GUID `g`.
    pub fn is_shared(&self, g: Guid) -> bool {
        self.shared.contains_key(&g)
    }

    /// The ids whose parts aren't the same in `other`: there in one and not the other, or not equal. Only the chunks the
    /// two don't share are looked at.
    pub fn differing(&self, other: &Parts) -> std::collections::BTreeSet<Id> {
        let mut out = std::collections::BTreeSet::new();
        let keys: std::collections::BTreeSet<&Id> = self.chunks.keys().chain(other.chunks.keys()).collect();
        for k in keys {
            match (self.chunks.get(k), other.chunks.get(k)) {
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => {}
                (a, b) => {
                    let (a, b) = (a.map(|c| c.as_ref()), b.map(|c| c.as_ref()));
                    for id in a.into_iter().flat_map(|c| c.keys()).chain(b.into_iter().flat_map(|c| c.keys())) {
                        if a.and_then(|c| c.get(id)) != b.and_then(|c| c.get(id)) {
                            out.insert(*id);
                        }
                    }
                }
            }
        }
        out
    }

    /// GUID `g` no longer part `id`'s; another part that holds it keeps it.
    fn forget_guid(&mut self, g: Guid, id: Id) {
        let mut next = None;
        if self.shared.contains_key(&g) {
            let shared = Arc::make_mut(&mut self.shared);
            if let Some(set) = shared.get_mut(&g) {
                set.remove(&id);
                next = set.iter().next().copied();
                if set.len() < 2 {
                    shared.remove(&g);
                }
            }
        }
        let b = guid_bucket(g);
        let Some(index) = self.guids.get_mut(&b) else { return };
        if index.get(&g) != Some(&id) && next.is_none() {
            return;
        }
        let index = Arc::make_mut(index);
        match next {
            Some(other) => {
                index.insert(g, other);
            }
            None => {
                index.remove(&g);
            }
        }
        if index.is_empty() {
            self.guids.remove(&b);
        }
    }
}

impl PartialEq for Parts {
    fn eq(&self, other: &Parts) -> bool {
        self.len == other.len
            && self.chunks.len() == other.chunks.len()
            && self.chunks.iter().zip(&other.chunks).all(|((k, a), (l, b))| k == l && (Arc::ptr_eq(a, b) || a == b))
    }
}

impl FromIterator<(Id, Part)> for Parts {
    fn from_iter<I: IntoIterator<Item = (Id, Part)>>(iter: I) -> Parts {
        let mut parts = Parts::default();
        for (id, p) in iter {
            parts.insert(id, p);
        }
        parts
    }
}

/// The library's ids and GUIDs, by id; in a file, an object of ids. Its parts' too, which they hold themselves.
#[derive(Clone, Debug, Default)]
pub struct Library {
    by_id: BTreeMap<Id, Entry>,
    by_name: BTreeMap<(Kind, String), Id>,
    by_guid: HashMap<Guid, Id>,
    parts: Parts,
    /// The lowest id this library has held, entry or part, even if it has none now (0 before any): new ids count down from
    /// below it, so an id of something deleted isn't given again while the project is open. A file holds the ids in use,
    /// not this.
    lowest: Id,
}

impl PartialEq for Library {
    fn eq(&self, other: &Library) -> bool {
        self.by_id == other.by_id
    }
}

impl Library {
    pub fn entries(&self) -> impl DoubleEndedIterator<Item = (Id, &Entry)> {
        self.by_id.iter().map(|(id, e)| (*id, e))
    }

    pub fn get(&self, id: Id) -> Option<&Entry> {
        self.by_id.get(&id)
    }

    /// Whether an entry or a part has id `id`.
    pub fn taken(&self, id: Id) -> bool {
        self.by_id.contains_key(&id) || self.parts.contains_key(id)
    }

    pub fn part(&self, id: Id) -> Option<&Part> {
        self.parts.get(id)
    }

    pub fn parts(&self) -> impl Iterator<Item = (Id, &Part)> {
        self.parts.iter()
    }

    /// The part of GUID `g`, and its id.
    pub fn part_by_guid(&self, g: Guid) -> Option<(Id, &Part)> {
        let id = self.parts.by_guid(g)?;
        Some((id, self.parts.get(id)?))
    }

    /// The id of `kind` `name`.
    pub fn id(&self, kind: &Kind, name: &str) -> Option<Id> {
        self.by_name.get(&(kind.clone(), name.to_string())).copied()
    }

    /// The GUID of `kind` `name`.
    pub fn guid(&self, kind: &Kind, name: &str) -> Option<Guid> {
        self.id(kind, name).and_then(|id| self.by_id.get(&id)).map(|e| e.guid)
    }

    /// The entry of GUID `g`, and its id.
    pub fn by_guid(&self, g: Guid) -> Option<(Id, &Entry)> {
        let id = *self.by_guid.get(&g)?;
        Some((id, self.by_id.get(&id)?))
    }

    pub fn first_id(&self) -> Option<Id> {
        self.by_id.keys().next().copied()
    }

    pub fn len(&self) -> usize {
        self.by_id.len()
    }

    pub fn is_empty(&self) -> bool {
        self.by_id.is_empty()
    }

    /// Puts an entry at `id`; an error if its id, its name or its GUID is another's.
    pub fn insert(&mut self, id: Id, e: Entry) -> Result<(), String> {
        if self.by_id.contains_key(&id) {
            return Err(format!("two library entries have the id {id}"));
        }
        if let Some(other) = self.by_guid.get(&e.guid) {
            return Err(format!("library entries {other} and {id} have the same GUID {}", e.guid));
        }
        if self.by_name.contains_key(&(e.kind.clone(), e.name.clone())) {
            return Err(format!("two {}s are named `{}` in the library", e.kind.label(), e.name));
        }
        self.by_name.insert((e.kind.clone(), e.name.clone()), id);
        self.by_guid.insert(e.guid, id);
        self.by_id.insert(id, e);
        self.lowest = self.lowest_id().unwrap_or(id);
        Ok(())
    }

    /// The lowest id an entry or a part has, or has had.
    fn lowest_id(&self) -> Option<Id> {
        let held = self.by_id.keys().next().copied().into_iter().chain(self.parts.first_id());
        held.chain((self.lowest != 0).then_some(self.lowest)).min()
    }

    /// Ids down to `id` are held by something, so new ones count down from below it.
    fn hold(&mut self, id: Id) {
        self.lowest = if self.lowest == 0 { id } else { self.lowest.min(id) };
    }

    fn remove(&mut self, id: Id) {
        if let Some(e) = self.by_id.remove(&id) {
            self.by_name.remove(&(e.kind, e.name));
            self.by_guid.remove(&e.guid);
        }
    }

    /// `kind` `old` is called `new` now: the same entry, its id and GUID kept.
    pub fn renamed(&mut self, kind: &Kind, old: &str, new: &str) {
        if old == new {
            return;
        }
        let Some(id) = self.id(kind, old) else { return };
        if let Some(e) = self.by_id.get_mut(&id) {
            self.by_name.remove(&(kind.clone(), old.to_string()));
            e.name = new.to_string();
            self.by_name.insert((kind.clone(), new.to_string()), id);
        }
    }

    /// Move the entries together so two shared parameters may exchange names on reload.
    pub fn rename_object_inputs(&mut self, object: &str, names: &crate::object::reload::ReloadNames) {
        let kind = Kind::ObjectInput;
        let mut moved = Vec::new();
        for old in &names.replaced {
            if let Some(id) = self.id(&kind, &format!("{object}: {old}")) {
                self.remove(id);
            }
        }
        for (from, to) in &names.renamed {
            if let Some(id) = self.by_name.remove(&(kind.clone(), format!("{object}: {from}"))) {
                moved.push((id, format!("{object}: {to}")));
            }
        }
        for (id, name) in moved {
            // A parameter removed in this reload may have held the destination name.
            if let Some(displaced) = self.id(&kind, &name) {
                self.remove(displaced);
            }
            if let Some(e) = self.by_id.get_mut(&id) {
                e.name.clone_from(&name);
                self.by_name.insert((kind.clone(), name), id);
            }
        }
    }

    /// The design options of set `old` are of set `new` now.
    pub fn set_renamed(&mut self, old: &str, new: &str) {
        self.owner_renamed(&Kind::DesignOption, old, new);
        self.renamed(&Kind::OptionSet, old, new);
    }

    /// The types and parameters of object `old` are of object `new` now.
    pub fn object_renamed(&mut self, old: &str, new: &str) {
        self.owner_renamed(&Kind::ObjectVariant, old, new);
        self.owner_renamed(&Kind::ObjectInput, old, new);
        self.renamed(&Kind::Object, old, new);
    }

    /// The entries of `kind` named `old: …` are named `new: …` now.
    fn owner_renamed(&mut self, kind: &Kind, old: &str, new: &str) {
        let prefix = format!("{old}: ");
        let names: Vec<String> = self.by_name.keys().filter(|(k, n)| k == kind && n.starts_with(&prefix)).map(|(_, n)| n.clone()).collect();
        for n in names {
            let rest = n.get(prefix.len()..).unwrap_or_default().to_string();
            self.renamed(kind, &n, &format!("{new}: {rest}"));
        }
    }
}

impl Serialize for Library {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.collect_map(self.by_id.iter().map(|(id, e)| (id.to_string(), e)))
    }
}

impl<'de> Deserialize<'de> for Library {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Library, D::Error> {
        let raw = BTreeMap::<String, Entry>::deserialize(d)?;
        let mut out = Library::default();
        for (k, e) in raw {
            let id: Id = k.parse().map_err(|_| de::Error::custom(format!("`{k}` isn't a library id")))?;
            if e.guid.pending().is_some() {
                return Err(de::Error::custom(format!("library entry {id}: its GUID is a number")));
            }
            out.insert(id, e).map_err(de::Error::custom)?;
        }
        Ok(out)
    }
}

/// What Purge Unused may take out, as a command names it: `type` (every kind of type, and an object's variants), `object`, `material`,
/// `picture`, `filter` and `template`. A title block is an object, purged as one.
pub const PURGE_KINDS: [&str; 6] = ["type", "object", "material", "picture", "filter", "template"];

impl Model {
    /// Just the picture references visited by lib_refs_mut, without
    /// cloning the model, walking object parameters or taking write access.
    pub fn used_pictures(&self) -> std::collections::BTreeSet<String> {
        let mut used = std::collections::BTreeSet::new();
        let groups = self.detail_groups.values().chain(self.model_groups.values()).flat_map(|g| g.members.iter().map(|m| &m.element));
        for e in self.elements.values().chain(groups) {
            match e {
                Element::Image(im) if !im.external_only => {
                    used.insert(im.picture.clone());
                }
                Element::View3D(v) => {
                    if let crate::view3d::background::Fill::Image { picture, .. } = &v.background.fill {
                        used.insert(picture.clone());
                    }
                }
                _ => {}
            }
        }
        for layout in self.browser.masters.values() {
            used.extend(layout.settings.pictures.iter().map(|im| im.picture.clone()));
        }
        for p in self.fill_patterns.values() {
            if let Some(crate::fills::Paint::Image { picture: Some(id), .. }) = &p.paint {
                used.insert(id.clone());
            }
        }
        for m in self.materials.values() {
            used.extend(m.pictures().filter(|t| !t.image.is_empty()).map(|t| t.image.clone()));
        }
        for t in self.title_blocks.values() {
            used.extend(t.logos.iter().map(|l| l.image.clone()));
        }
        for t in self.standards.values().filter_map(|s| s.title_block.as_ref()) {
            used.extend(t.logos.iter().map(|l| l.image.clone()));
        }
        used
    }

    /// Replacing the last use of a texture can release its picture.
    /// Require exactly the old library, less the orphaned pictures.
    pub(crate) fn released_pictures_only(&self, before: &Model) -> bool {
        if self.images.len() >= before.images.len() || self.images.iter().any(|(id, p)| before.images.get(id) != Some(p)) {
            return false;
        }
        let used = self.used_pictures();
        let mut library = (*before.library).clone();
        for name in before.images.keys().filter(|n| !self.images.contains_key(*n)) {
            if used.contains(name) {
                return false;
            }
            if let Some(id) = library.id(&Kind::Picture, name) {
                library.remove(id);
            }
        }
        library == *self.library
    }

    /// How many times something names each library entry: an element its type or object, a type's layer its material, a material
    /// its picture, a view its template and filters. An entry nothing names is unused.
    /// ponytail: counted on a copy of the model (the visitor takes `&mut`); a read-only visitor if purging a huge project is slow.
    pub fn library_uses(&self) -> BTreeMap<(Kind, String), usize> {
        let mut uses = BTreeMap::new();
        self.clone().lib_refs_mut(&mut |kind, name| *uses.entry((kind.clone(), name.clone())).or_insert(0) += 1);
        // A surround given to a type is no use of that type: it goes with it.
        for of in &self.types.surround_of {
            let keys = match &of.object {
                Some(o) => vec![(Kind::Object, o.clone()), (Kind::ObjectVariant, format!("{o}: {}", of.variant))],
                None => vec![(Kind::Type(of.category.clone()), of.variant.clone())],
            };
            for key in keys {
                if let Some(n) = uses.get_mut(&key) {
                    *n -= 1;
                }
            }
        }
        uses.retain(|_, n| *n > 0);
        uses
    }

    /// Takes entry `name` of `kind` out of the project: false where there is none, or where it isn't one a project can lose
    /// (a phase, a parameter, an option: they have commands of their own).
    pub fn remove_entry(&mut self, kind: &Kind, name: &str) -> bool {
        use crate::model::RUN_CATEGORIES;
        match kind {
            Kind::Type(category) => match category.as_str() {
                "wall" => self.types.wall.remove(name).is_some(),
                "floor" => self.types.floor.remove(name).is_some(),
                "door" => self.types.door.remove(name).is_some(),
                "window" => self.types.window.remove(name).is_some(),
                "column" => self.types.column.remove(name).is_some(),
                "roof" => self.types.roof.remove(name).is_some(),
                "ceiling" => self.types.ceiling.remove(name).is_some(),
                "railing" => self.types.railing.remove(name).is_some(),
                "room" => self.types.room.remove(name).is_some(),
                "stair" => self.types.stair.remove(name).is_some(),
                "ramp" => self.types.ramp.remove(name).is_some(),
                "curtainpanel" => self.types.curtain_panel.remove(name).is_some(),
                "mullion" => self.types.mullion.remove(name).is_some(),
                "cornermullion" => self.types.corner_mullion.remove(name).is_some(),
                "framing" => self.types.framing.remove(name).is_some(),
                "framingsystem" => self.types.framing_system.remove(name).is_some(),
                "openingsurround" => self.types.opening_surround.remove(name).is_some(),
                "structuralcolumn" => self.types.structural_column.remove(name).is_some(),
                "footing" => self.types.footing.remove(name).is_some(),
                "toposolid" => self.types.toposolid.remove(name).is_some(),
                "shell" => self.types.shell.remove(name).is_some(),
                run if RUN_CATEGORIES.contains(&run) => self.types.runs.get_mut(run).is_some_and(|t| t.remove(name).is_some()),
                _ => false,
            },
            Kind::Object => self.objects.remove(name).is_some(),
            Kind::ObjectVariant => {
                name.split_once(": ").is_some_and(|(f, t)| self.objects.get_mut(f).is_some_and(|fam| fam.types.remove(t).is_some()))
            }
            Kind::Material => self.materials.remove(name).is_some(),
            Kind::Picture => {
                self.pdfs.remove(name);
                self.images.remove(name).is_some()
            }
            Kind::ViewFilter => self.view_filters.remove(name).is_some(),
            Kind::ViewTemplate => self.view_templates.remove(name).is_some(),
            Kind::TitleBlock => self.title_blocks.remove(name).is_some(),
            Kind::GridType => self.grid_types.remove(name).is_some(),
            _ => false,
        }
    }

    /// Entry `from` of `kind` held as `to` now, for a rename: a type of a category or an object's (`object: type`). Whether there
    /// was one to move; what names it is left to the caller.
    pub fn move_entry(&mut self, kind: &Kind, from: &str, to: &str) -> bool {
        use crate::model::RUN_CATEGORIES;
        fn mv<T>(map: &mut BTreeMap<String, T>, from: &str, to: &str) -> bool {
            match map.remove(from) {
                Some(t) => {
                    map.insert(to.to_string(), t);
                    true
                }
                None => false,
            }
        }
        match kind {
            Kind::Type(category) => match category.as_str() {
                "wall" => mv(&mut self.types.wall, from, to),
                "floor" => mv(&mut self.types.floor, from, to),
                "door" => mv(&mut self.types.door, from, to),
                "window" => mv(&mut self.types.window, from, to),
                "column" => mv(&mut self.types.column, from, to),
                "roof" => mv(&mut self.types.roof, from, to),
                "ceiling" => mv(&mut self.types.ceiling, from, to),
                "railing" => mv(&mut self.types.railing, from, to),
                "room" => mv(&mut self.types.room, from, to),
                "stair" => mv(&mut self.types.stair, from, to),
                "ramp" => mv(&mut self.types.ramp, from, to),
                "curtainpanel" => mv(&mut self.types.curtain_panel, from, to),
                "mullion" => mv(&mut self.types.mullion, from, to),
                "cornermullion" => mv(&mut self.types.corner_mullion, from, to),
                "framing" => mv(&mut self.types.framing, from, to),
                "framingsystem" => mv(&mut self.types.framing_system, from, to),
                "openingsurround" => mv(&mut self.types.opening_surround, from, to),
                "structuralcolumn" => mv(&mut self.types.structural_column, from, to),
                "footing" => mv(&mut self.types.footing, from, to),
                "toposolid" => mv(&mut self.types.toposolid, from, to),
                "shell" => mv(&mut self.types.shell, from, to),
                run if RUN_CATEGORIES.contains(&run) => self.types.runs.get_mut(run).is_some_and(|t| mv(t, from, to)),
                _ => false,
            },
            Kind::ObjectVariant => match (from.split_once(": "), to.split_once(": ")) {
                (Some((f, old)), Some((g, new))) if f == g => self.objects.get_mut(f).is_some_and(|fam| mv(&mut fam.types, old, new)),
                _ => false,
            },
            Kind::GridType => mv(&mut self.grid_types, from, to),
            _ => false,
        }
    }

    /// The entries of `kinds` (see [`PURGE_KINDS`]) nothing names, as one pass of Purge Unused would take them out. Each
    /// category keeps a type (its default's, else its first) and each object a type, so that a tool still has one to place; a
    /// object that goes takes its types with it. What a pass takes out may leave more unused, which the next pass finds.
    pub fn unused_entries(&self, kinds: &[&str]) -> Vec<(Kind, String)> {
        let uses = self.library_uses();
        let has = |kind: &str| kinds.contains(&kind);
        let unused = |k: &Kind, n: &str| !uses.contains_key(&(k.clone(), n.to_string()));
        let mut out: Vec<(Kind, String)> = Vec::new();
        let all = self.library_names();
        // Types by category: all of a category's unused ones but one, when none of its types is used.
        let mut categories: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
        for (kind, name) in &all {
            if let Kind::Type(c) = kind {
                categories.entry(c.as_str()).or_default().push(name);
            }
        }
        if has("type") {
            for (category, names) in categories {
                let kind = Kind::Type(category.to_string());
                let mut gone: Vec<&str> = names.iter().copied().filter(|n| unused(&kind, n)).collect();
                if gone.len() == names.len() && category != "openingsurround" {
                    let keep = self.default_type(category).filter(|d| gone.contains(d)).or(gone.first().copied());
                    gone.retain(|n| Some(*n) != keep);
                }
                out.extend(gone.into_iter().map(|n| (kind.clone(), n.to_string())));
            }
        }
        let removed_objects: Vec<&str> =
            if has("object") { self.objects.keys().map(String::as_str).filter(|f| unused(&Kind::Object, f)).collect() } else { Vec::new() };
        out.extend(removed_objects.iter().map(|f| (Kind::Object, f.to_string())));
        if has("type") {
            for (object, fam) in self.objects.iter().filter(|(f, _)| !removed_objects.contains(&f.as_str())) {
                let full = |t: &str| format!("{object}: {t}");
                let mut gone: Vec<&str> = fam.types.keys().map(String::as_str).filter(|t| unused(&Kind::ObjectVariant, &full(t))).collect();
                if gone.len() == fam.types.len() {
                    gone.pop();
                }
                out.extend(gone.into_iter().map(|t| (Kind::ObjectVariant, full(t))));
            }
        }
        for (kind, name, wanted) in all.iter().filter_map(|(k, n)| {
            Some((
                k,
                n,
                match k {
                    Kind::Material => "material",
                    Kind::Picture => "picture",
                    Kind::ViewFilter => "filter",
                    Kind::ViewTemplate => "template",
                    Kind::TitleBlock => "titleblock",
                    _ => return None,
                },
            ))
        }) {
            if has(wanted) && unused(kind, name) {
                out.push((kind.clone(), name.clone()));
            }
        }
        out
    }
}

impl Model {
    /// Every entry the library has now, by what it is and its name.
    pub fn library_names(&self) -> Vec<(Kind, String)> {
        let mut out = Vec::new();
        let mut add = |kind: Kind, names: &mut dyn Iterator<Item = &String>| out.extend(names.map(|n| (kind.clone(), n.clone())));
        let t = &self.types;
        add(Kind::Type("wall".into()), &mut t.wall.keys());
        add(Kind::Type("floor".into()), &mut t.floor.keys());
        add(Kind::Type("door".into()), &mut t.door.keys());
        add(Kind::Type("window".into()), &mut t.window.keys());
        add(Kind::Type("column".into()), &mut t.column.keys());
        add(Kind::Type("roof".into()), &mut t.roof.keys());
        add(Kind::Type("ceiling".into()), &mut t.ceiling.keys());
        add(Kind::Type("railing".into()), &mut t.railing.keys());
        add(Kind::Type("room".into()), &mut t.room.keys());
        add(Kind::Type("stair".into()), &mut t.stair.keys());
        add(Kind::Type("ramp".into()), &mut t.ramp.keys());
        add(Kind::Type("curtainpanel".into()), &mut t.curtain_panel.keys());
        add(Kind::Type("mullion".into()), &mut t.mullion.keys());
        add(Kind::Type("cornermullion".into()), &mut t.corner_mullion.keys());
        add(Kind::Type("framing".into()), &mut t.framing.keys());
        add(Kind::Type("framingsystem".into()), &mut t.framing_system.keys());
        add(Kind::Type("openingsurround".into()), &mut t.opening_surround.keys());
        add(Kind::Type("structuralcolumn".into()), &mut t.structural_column.keys());
        add(Kind::Type("footing".into()), &mut t.footing.keys());
        for (cat, types) in &t.runs {
            add(Kind::Type(cat.clone()), &mut types.keys());
        }
        add(Kind::Material, &mut self.materials.keys());
        add(Kind::Picture, &mut self.images.keys());
        add(Kind::Cloud, &mut self.clouds.keys());
        add(Kind::Cad, &mut self.cads.keys());
        add(Kind::Object, &mut self.objects.keys());
        add(Kind::Parameter, &mut self.parameters.keys());
        add(Kind::Dictionary, &mut self.dictionaries.keys());
        add(Kind::Classification, &mut self.classification.tables.keys());
        add(Kind::ViewFilter, &mut self.view_filters.keys());
        add(Kind::ViewTemplate, &mut self.view_templates.keys());
        add(Kind::Phase, &mut self.phases.iter());
        add(Kind::PhaseFilter, &mut self.phase_filters.keys());
        add(Kind::OptionSet, &mut self.option_sets.keys());
        let options: Vec<String> =
            self.option_sets.iter().flat_map(|(s, set)| set.options.iter().map(move |o| format!("{s}: {o}"))).collect();
        add(Kind::DesignOption, &mut options.iter());
        let types: Vec<String> = self.objects.iter().flat_map(|(f, fam)| fam.types.keys().map(move |t| format!("{f}: {t}"))).collect();
        add(Kind::ObjectVariant, &mut types.iter());
        let params: Vec<String> =
            self.objects.iter().flat_map(|(f, fam)| fam.parameters.iter().map(move |p| format!("{f}: {}", p.name))).collect();
        add(Kind::ObjectInput, &mut params.iter());
        add(Kind::LinePattern, &mut self.line_patterns.keys());
        add(Kind::LineStyle, &mut self.line_styles.keys());
        add(Kind::FillPattern, &mut self.fill_patterns.keys());
        add(Kind::FilledRegionType, &mut self.region_types.keys());
        add(Kind::DetailGroup, &mut self.detail_groups.keys());
        add(Kind::ModelGroup, &mut self.model_groups.keys());
        add(Kind::TextType, &mut self.text_types.keys());
        add(Kind::ReinforcementPreset, &mut self.reinforcement.keys());
        add(Kind::DimensionType, &mut self.dimension_types.keys());
        add(Kind::SpotCoordinateType, &mut self.spot_coordinate_types.keys());
        add(Kind::SpotElevationType, &mut self.spot_elevation_types.keys());
        add(Kind::LevelType, &mut self.level_types.keys());
        add(Kind::SectionType, &mut self.section_types.keys());
        add(Kind::ElevationType, &mut self.elevation_types.keys());
        add(Kind::GridType, &mut self.grid_types.keys());
        add(Kind::Voltage, &mut self.voltages.keys());
        add(Kind::DistributionSystem, &mut self.distribution_systems.keys());
        add(Kind::WireType, &mut self.wire_types.keys());
        add(Kind::TitleBlock, &mut self.title_blocks.keys());
        add(Kind::Standard, &mut self.standards.keys());
        add(Kind::Location, &mut std::iter::once(&self.coordinates.active).chain(self.coordinates.sites.keys()));
        let points = crate::coordinates::Point::ALL.map(|p| p.name().to_string());
        add(Kind::CoordinatePoint, &mut points.iter());
        add(Kind::PrintSet, &mut self.print_sets.keys());
        add(Kind::PublishSet, &mut self.publish_sets.keys());
        add(Kind::BrowserScheme, &mut self.browser_schemes.keys());
        out
    }

    /// Whether the library's ids and GUIDs are those of what the library has: none missing, none left over; and each part
    /// has an id and a GUID of its own, which no other thing has.
    /// [`Model::library_in_step`] of a model a command made of `before`, which was in step: when the settings didn't change,
    /// only what the command changed can put it out of step: an element whose sketch lines aren't the parts of their places
    /// (where the parts changed, each part that did is a changed element's line, its own or one it no longer has), or a new
    /// element on an id or a GUID a part has. Else the whole of it is asked.
    pub fn library_in_step_since(&self, before: &Model) -> bool {
        let crate::ids::Changed::Ids(changed) = self.changed_since(before) else { return self.library_in_step() };
        // Where the parts changed (a sync of what the command changed), each that differs must be a changed element's
        // part (a sketch line, a shape's point or split line), now its part or no longer one.
        let parts_same = self.library.parts == before.library.parts;
        let mut differing = if parts_same { Default::default() } else { self.library.parts.differing(&before.library.parts) };
        let (mut held, mut had) = (std::collections::BTreeSet::new(), Vec::new());
        let sketch =
            |m: &Model, id: Id| -> Vec<(&'static str, usize, Id, Guid)> { m.elements.get(id).map_or_else(Vec::new, element_parts) };
        let mut new = Vec::new();
        for &id in &changed {
            // An element that took another GUID; one made or taken away is asked of below, by its sketch and its GUID.
            let (now, was) = (self.elements.guid(id), before.elements.guid(id));
            if now.is_some() && was.is_some() && now != was {
                return self.library_in_step();
            }
            let (lines, before_lines) = (sketch(self, id), sketch(before, id));
            if lines != before_lines {
                // The library's parts as they were: the parts of its place aren't its lines.
                if parts_same {
                    return false;
                }
                let (Some(e), Some(g)) = (self.elements.get(id), now) else {
                    had.extend(before_lines.iter().map(|(.., l, _)| *l));
                    continue;
                };
                let owner = g.to_string();
                let of = format!("{} {owner}", e.category());
                for &(what, index, ref l, ref lg) in &lines {
                    let part = Part { what, of: of.clone(), owner: owner.clone(), index, guid: *lg };
                    let own = !crate::ids::unset(l)
                        && !lg.is_nil()
                        && lg.pending().is_none()
                        && self.library.part(*l) == Some(&part)
                        && self.library.get(*l).is_none()
                        && !self.elements.contains_key(*l)
                        && self.library.by_guid(*lg).is_none()
                        && !self.elements.contains_key(*lg)
                        && self.library.parts.by_guid(*lg) == Some(*l)
                        && !self.library.parts.is_shared(*lg);
                    if !own {
                        return false;
                    }
                    held.insert(*l);
                    differing.remove(l);
                }
                had.extend(before_lines.iter().map(|(.., l, _)| *l));
            }
            if let Some(g) = now {
                // A part's id taken by an element (an entry's is check_ids' to refuse, not out of step).
                if self.library.part(id).is_some() {
                    return false;
                }
                if was.is_none() {
                    new.push(g);
                }
            }
        }
        // What the changed elements held before and hold no more is no part now.
        for l in had {
            if !held.contains(&l) {
                if self.library.part(l).is_some() {
                    return false;
                }
                differing.remove(&l);
            }
        }
        differing.is_empty() && (new.is_empty() || !new.iter().any(|g| self.library.parts.by_guid(*g).is_some()))
    }

    pub fn library_in_step(&self) -> bool {
        let now = self.library_names();
        now.len() == self.library.len() && now.iter().all(|(k, n)| self.library.id(k, n).is_some()) && self.parts_in_step()
    }

    /// Each part of the library, with the id and GUID it holds, in order.
    pub fn parts_now(&self) -> Vec<(Id, Part)> {
        self.collect_parts(|_, _| {})
    }

    /// The end of each owner's contiguous run lets the sync compare its assigned identities before taking mutable access.
    fn collect_parts(&self, mut owner_end: impl FnMut(PartOwner, usize)) -> Vec<(Id, Part)> {
        fn add(out: &mut Vec<(Id, Part)>, what: &'static str, of: &str, owner: &str, parts: impl Iterator<Item = (Id, Guid)>) {
            out.extend(
                parts
                    .enumerate()
                    .map(|(index, (id, guid))| (id, Part { what, of: format!("{of} {owner}"), owner: owner.to_string(), index, guid })),
            );
        }
        let mut out = Vec::new();
        let t = &self.types;
        for (n, x) in &t.wall {
            add(&mut out, "layer", "wall type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Wall, out.len());
        }
        for (n, x) in &t.floor {
            add(&mut out, "layer", "floor type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Floor, out.len());
        }
        for (n, x) in &t.toposolid {
            add(&mut out, "layer", "toposolid type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Toposolid, out.len());
        }
        for (n, x) in &t.shell {
            add(&mut out, "layer", "shell type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Shell, out.len());
        }
        for (n, x) in &t.roof {
            add(&mut out, "layer", "roof type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Roof, out.len());
        }
        for (n, x) in &t.ceiling {
            add(&mut out, "layer", "ceiling type", n, x.layers.iter().map(|l| (l.id, l.guid)));
            owner_end(PartOwner::Ceiling, out.len());
        }
        for (n, f) in &self.objects {
            object_parts(f, |what, index, id, guid| {
                out.push((id, Part { what, of: format!("object {n}"), owner: n.clone(), index, guid }));
            });
            owner_end(PartOwner::Object, out.len());
        }
        for (n, g) in &self.detail_groups {
            add(&mut out, "member", "detail group", n, g.members.iter().map(|x| (x.id, x.guid)));
            owner_end(PartOwner::DetailGroup, out.len());
        }
        for (n, g) in &self.model_groups {
            add(&mut out, "member", "model group", n, g.members.iter().map(|x| (x.id, x.guid)));
            owner_end(PartOwner::ModelGroup, out.len());
        }
        for tree in crate::browser::Tree::ALL {
            add(&mut out, "folder", "project browser", tree.key(), self.browser.folders(tree).into_iter().map(|x| (x.id, x.guid)));
        }
        owner_end(PartOwner::Browser, out.len());
        // An element's sketch lines, then a floor's or a roof's shape's points and split lines, the element named by its GUID,
        // which never changes.
        for (id, e) in self.elements.iter() {
            let parts = element_parts(e);
            if parts.is_empty() {
                continue;
            }
            let owner = self.guid(*id).to_string();
            let of = format!("{} {owner}", e.category());
            out.extend(
                parts.into_iter().map(|(what, index, id, guid)| (id, Part { what, of: of.clone(), owner: owner.clone(), index, guid })),
            );
            owner_end(PartOwner::Element(*id), out.len());
        }
        out
    }

    fn parts_in_step(&self) -> bool {
        let now = self.parts_now();
        let mut ids = std::collections::BTreeSet::new();
        let mut guids = std::collections::HashSet::new();
        now.len() == self.library.parts.len()
            && now.iter().all(|(id, p)| {
                !crate::ids::unset(id)
                    && !p.guid.is_nil()
                    && p.guid.pending().is_none()
                    && ids.insert(*id)
                    && guids.insert(p.guid)
                    && self.library.part(*id) == Some(p)
                    && self.library.get(*id).is_none()
                    && self.library.by_guid(p.guid).is_none()
                    && !self.elements.contains_key(*id)
                    && !self.elements.contains_key(p.guid)
            })
    }

    /// Each part given an id and a GUID where it has none, or has another's (a copy, a part brought in); then listed. Of
    /// two holding one, the one that held it before (at the same place in the same list) keeps it, else the first.
    fn sync_parts(&mut self, make: &mut dyn FnMut(&Model, Option<&Kind>, &str) -> Guid) {
        let mut owners = Vec::new();
        let mut start = 0;
        let now = self.collect_parts(|owner, end| {
            if end > start {
                owners.push((owner, start..end));
                start = end;
            }
        });
        let mut ids: std::collections::BTreeSet<Id> =
            self.elements.keys().copied().chain(self.library.entries().map(|(id, _)| id)).collect();
        let mut guids: std::collections::HashSet<Guid> =
            self.elements.with_guids().map(|(_, g, _)| g).chain(self.library.entries().map(|(_, e)| e.guid)).collect();
        for (id, guid) in self.unresolved_identities() {
            ids.insert(id);
            guids.insert(guid);
        }
        let place = |p: &Part| (p.what, p.of.clone(), p.index);
        // Who keeps what: first, each that held its id and GUID before at the same place; then the first of the rest.
        let mut keep = vec![(false, false); now.len()];
        for (k, (id, p)) in now.iter().enumerate() {
            let before = self.library.part(*id).filter(|q| place(q) == place(p));
            if before.is_some() && !ids.contains(id) {
                ids.insert(*id);
                keep[k].0 = true;
            }
            if before.is_some_and(|q| q.guid == p.guid) && !guids.contains(&p.guid) {
                guids.insert(p.guid);
                keep[k].1 = true;
            }
        }
        for (k, (id, p)) in now.iter().enumerate() {
            if !keep[k].0 && !crate::ids::unset(id) && !ids.contains(id) {
                ids.insert(*id);
                keep[k].0 = true;
            }
            if !keep[k].1 && !p.guid.is_nil() && p.guid.pending().is_none() && !guids.contains(&p.guid) {
                guids.insert(p.guid);
                keep[k].1 = true;
            }
        }
        // New ones: ids down from the library's lowest, GUIDs made in order (a file read the same makes the same).
        let floor = self.elements.keys().next_back().map_or(crate::ids::FIRST_ID, |k| k + 1).max(self.next_id);
        // Below every entry's and every part's there has been, so a part taken away leaves its id unused.
        let mut below = self.library.lowest_id().unwrap_or(LAST_ID + 1);
        let given: Vec<(Id, Guid)> = now
            .iter()
            .zip(&keep)
            .map(|((id, p), (keep_id, keep_guid))| {
                let id = if *keep_id {
                    *id
                } else {
                    let mut next = below.saturating_sub(1);
                    while next >= floor && ids.contains(&next) {
                        next -= 1;
                    }
                    if next < floor {
                        next = ids.iter().next_back().map_or(crate::ids::FIRST_ID, |k| k + 1).max(floor);
                    } else {
                        below = next;
                    }
                    ids.insert(next);
                    next
                };
                let guid = if *keep_guid {
                    p.guid
                } else {
                    let mut g = make(self, None, &p.name());
                    while g.is_nil() || g.pending().is_some() || guids.contains(&g) {
                        g = Guid::new();
                    }
                    guids.insert(g);
                    g
                };
                (id, guid)
            })
            .collect();
        for (owner, range) in owners {
            let previous = &now[range.clone()];
            let assigned = &given[range];
            if previous.iter().map(|(id, p)| (*id, p.guid)).ne(assigned.iter().copied()) {
                let found = owner.assign(self, &previous[0].1.owner, assigned).is_some();
                debug_assert!(found, "the owner just enumerated must still exist");
            }
        }
        drop(now);
        drop(given);
        // Use the physical parts after assignment. A plane restored to a datum GUID leaves the registry,
        // and a part can change position or owner without receiving new numbers.
        let mut removed: std::collections::HashSet<Id> = self.library.parts.iter().map(|(id, _)| id).collect();
        for (id, part) in self.parts_now() {
            removed.remove(&id);
            if self.library.part(id) != Some(&part) {
                self.library.parts.insert(id, part);
            }
        }
        for id in removed {
            self.library.parts.remove(id);
        }
        self.library.lowest = self.library.lowest_id().unwrap_or(0);
    }

    /// [`Model::sync_library`] of a model a command made of `before`, which was in step, when the command changed elements
    /// and nothing else: the sketch lines of the elements it changed given ids and GUIDs as the whole sync gives them (new
    /// GUIDs as [`Model::sync_library_with`]'s `guid` makes them), and the parts of what it took away or redrew forgotten,
    /// without a walk through every element. False, having changed nothing, where more than elements changed: then the
    /// whole sync is the caller's to do.
    pub fn sync_since_with(&mut self, before: &Model, guid: &mut dyn FnMut(&Model, Option<&Kind>, &str) -> Guid) -> bool {
        let crate::ids::Changed::Ids(changed) = self.changed_since(before) else { return false };
        if self.library.parts != before.library.parts {
            return false;
        }
        if changed.iter().any(|&id| before.elements.contains_key(id) && self.elements.guid(id) != before.elements.guid(id)) {
            return false;
        }
        // The parts the changed elements held, and the parts they hold now (sketch lines, a shape's points and split lines), in
        // the order `parts_now` walks them.
        let old: Vec<Id> = changed
            .iter()
            .filter_map(|&id| before.elements.get(id))
            .flat_map(element_parts)
            .map(|(.., id, _)| id)
            .filter(|id| before.library.part(*id).is_some_and(|p| ELEMENT_PARTS.contains(&p.what)))
            .collect();
        struct Line {
            element: Id,
            id: Id,
            guid: Guid,
            part: Part,
        }
        let mut lines: Vec<Line> = Vec::new();
        for &element in &changed {
            let (Some(e), Some(g)) = (self.elements.get(element), self.elements.guid(element)) else { continue };
            let owner = g.to_string();
            let of = format!("{} {owner}", e.category());
            lines.extend(element_parts(e).into_iter().map(|(what, index, id, guid)| Line {
                element,
                id,
                guid,
                part: Part { what, of: of.clone(), owner: owner.clone(), index, guid },
            }));
        }
        if let Some(lowest) = lines.iter().map(|l| l.id).filter(|id| !crate::ids::unset(id)).min() {
            self.library.hold(lowest);
        }
        let prior = self.library.parts.clone();
        // Below every entry's and every part's there has been (those taken away now among them).
        let mut below = self.library.lowest_id().unwrap_or(LAST_ID + 1);
        for id in &old {
            self.library.parts.remove(*id);
        }
        let (mut claimed_ids, mut claimed_guids): (std::collections::BTreeSet<Id>, std::collections::HashSet<Guid>) =
            self.unresolved_identities().unzip();
        let id_taken = |m: &Model, claimed: &std::collections::BTreeSet<Id>, id: Id| {
            m.elements.contains_key(id) || m.library.get(id).is_some() || m.library.parts.contains_key(id) || claimed.contains(&id)
        };
        let guid_taken = |m: &Model, claimed: &std::collections::HashSet<Guid>, g: Guid| {
            m.elements.contains_key(g) || m.library.by_guid(g).is_some() || m.library.parts.by_guid(g).is_some() || claimed.contains(&g)
        };
        let place = |p: &Part| (p.what, p.of.clone(), p.index);
        // Who keeps what: first, each that held its id and GUID before at the same place; then the first of the rest.
        let mut keep = vec![(false, false); lines.len()];
        for (k, l) in lines.iter().enumerate() {
            let held = prior.get(l.id).filter(|q| place(q) == place(&l.part));
            if held.is_some() && !id_taken(self, &claimed_ids, l.id) {
                claimed_ids.insert(l.id);
                keep[k].0 = true;
            }
            if held.is_some_and(|q| q.guid == l.guid) && !guid_taken(self, &claimed_guids, l.guid) {
                claimed_guids.insert(l.guid);
                keep[k].1 = true;
            }
        }
        for (k, l) in lines.iter().enumerate() {
            if !keep[k].0 && !crate::ids::unset(&l.id) && !id_taken(self, &claimed_ids, l.id) {
                claimed_ids.insert(l.id);
                keep[k].0 = true;
            }
            if !keep[k].1 && !l.guid.is_nil() && l.guid.pending().is_none() && !guid_taken(self, &claimed_guids, l.guid) {
                claimed_guids.insert(l.guid);
                keep[k].1 = true;
            }
        }
        // New ones: ids down from the library's lowest, GUIDs made in order.
        let floor = self.elements.keys().next_back().map_or(crate::ids::FIRST_ID, |k| k + 1).max(self.next_id);
        for (k, l) in lines.iter_mut().enumerate() {
            if !keep[k].0 {
                let mut next = below.saturating_sub(1);
                while next >= floor && id_taken(self, &claimed_ids, next) {
                    next -= 1;
                }
                if next < floor {
                    let top = [
                        self.elements.keys().next_back().copied(),
                        self.library.entries().next_back().map(|(id, _)| id),
                        self.library.parts.last_id(),
                        claimed_ids.iter().next_back().copied(),
                    ];
                    next = top.into_iter().flatten().max().map_or(crate::ids::FIRST_ID, |k| k + 1).max(floor);
                } else {
                    below = next;
                }
                claimed_ids.insert(next);
                l.id = next;
            }
            if !keep[k].1 {
                let mut g = guid(self, None, &l.part.name());
                while g.is_nil() || g.pending().is_some() || guid_taken(self, &claimed_guids, g) {
                    g = Guid::new();
                }
                claimed_guids.insert(g);
                l.guid = g;
                l.part.guid = g;
            }
        }
        // Each element's lines given theirs, and the library its parts.
        let mut given = lines.iter().peekable();
        for &element in &changed {
            if given.peek().is_none_or(|l| l.element != element) {
                continue;
            }
            if let Some(e) = self.elements.get_mut(element) {
                element_parts_mut(e, &mut |id, guid| {
                    if let Some(l) = given.next_if(|l| l.element == element) {
                        (*id, *guid) = (l.id, l.guid);
                    }
                });
            }
        }
        for l in lines {
            self.library.parts.insert(l.id, l.part);
        }
        self.library.lowest = self.library.lowest_id().unwrap_or(0);
        true
    }

    /// [`Model::sync_since_with`], new GUIDs fresh.
    pub fn sync_since(&mut self, before: &Model) -> bool {
        self.sync_since_with(before, &mut |m: &Model, _: Option<&Kind>, _: &str| m.elements.fresh())
    }

    /// What the library has that has no id and GUID gets them; what it has no more loses them. A rename that kept its
    /// entry ([`Library::renamed`]) keeps them. Each part with none, or another's, gets its own.
    pub fn sync_library(&mut self) {
        self.sync_library_with(&mut |m: &Model, _: Option<&Kind>, _: &str| m.elements.fresh());
    }

    /// As [`Model::sync_library`], each new entry's GUID what `guid` makes of what it is and its name, and each new part's
    /// what it makes of none and the part's name (a GUID nothing has, or another is made).
    pub fn sync_library_with(&mut self, guid: &mut dyn FnMut(&Model, Option<&Kind>, &str) -> Guid) {
        // Explicitly installing a replacement supersedes the unresolved catalog link.
        if !self.catalog_refs.is_empty() {
            let installed: std::collections::HashSet<_> = self.objects.values().map(|o| o.library_id.as_str()).collect();
            self.catalog_refs.retain(|name, link| !self.objects.contains_key(name) && !installed.contains(link.id.as_str()));
        }
        if self.library_in_step() {
            return;
        }
        // What a type that is gone was given goes with it.
        if self.types.surround_of.iter().any(|of| !crate::surround::stands(self, of)) {
            let left = self.types.surround_of.iter().filter(|of| crate::surround::stands(self, of)).cloned().collect();
            self.types.surround_of = left;
        }
        let now = self.library_names();
        let keep: std::collections::BTreeSet<&(Kind, String)> = now.iter().collect();
        let gone: Vec<Id> =
            self.library.entries().filter(|(_, e)| !keep.contains(&(e.kind.clone(), e.name.clone()))).map(|(id, _)| id).collect();
        // A type's values of project parameters go with it.
        let gone_guids: Vec<Guid> =
            gone.iter().filter_map(|id| self.library.entries().find(|(i, _)| i == id).map(|(_, e)| e.guid)).collect();
        for q in self.parameters.values_mut().filter(|q| !q.type_values.is_empty()) {
            q.type_values.retain(|g, _| !gone_guids.contains(g));
        }
        for id in gone {
            self.library.remove(id);
        }
        // Parts hold their ids themselves, and a file from before a new kind of entry has them right below its entries: the
        // new entries count down from below them too, so that none of the parts is given another id.
        if let Some(lowest) = self.parts_now().into_iter().map(|(id, _)| id).filter(|id| !crate::ids::unset(id)).min() {
            self.library.hold(lowest);
        }
        for (kind, name) in now {
            if self.library.id(&kind, &name).is_none() {
                let id = self.fresh_library_id();
                let mut g = guid(self, Some(&kind), &name);
                while self.library.by_guid(g).is_some()
                    || self.elements.contains_key(g)
                    || g.pending().is_some()
                    || self.unresolved_identities().any(|(_, held)| held == g)
                {
                    g = self.elements.fresh();
                }
                let guid = g;
                let _ = self.library.insert(id, Entry { kind, name, guid });
            }
        }
        if !self.parts_in_step() {
            self.sync_parts(guid);
        }
    }

    /// Every part's id and GUID taken away, for [`Model::sync_library_with`] to give them anew.
    pub fn forget_parts(&mut self) {
        let t = &mut *self.types;
        let layers = t
            .wall
            .values_mut()
            .flat_map(|x| x.layers.iter_mut())
            .chain(t.floor.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.roof.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.ceiling.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.toposolid.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.shell.values_mut().flat_map(|x| x.layers.iter_mut()));
        for l in layers {
            (l.id, l.guid) = (0, Guid::default());
        }
        for f in self.objects.values_mut() {
            f.forms.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            f.forms.iter_mut().flat_map(|x| x.all_lines_mut()).for_each(|l| (l.id, l.guid) = (0, Guid::default()));
            f.symbols.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            f.connectors.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            // A plane's and a line's GUIDs stay: the forms and lines drawn on them name them by it.
            f.planes.iter_mut().filter(|x| !x.datum()).for_each(|x| x.id = 0);
            f.lines.iter_mut().for_each(|x| x.id = 0);
            f.dimensions.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            f.nested.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            f.nested_instances.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
        }
        for g in self.detail_groups.values_mut().chain(self.model_groups.values_mut()) {
            g.members.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
        }
        self.browser.folders_mut(&mut |x| (x.id, x.guid) = (0, Guid::default()));
        for e in self.elements.values_mut() {
            if let crate::model::Element::Wall(w) = e {
                if let Some(c) = &mut w.curtain {
                    c.parts.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
                    c.grids.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
                }
                w.framing_edits.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            }
            if let crate::model::Element::Railing(rl) = e {
                rl.parts.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            }
            if let Some(lines) = e.sketch_mut() {
                lines.iter_mut().for_each(|l| (l.id, l.guid) = (0, Guid::default()));
            }
            if let Some(sh) = e.shape_mut() {
                sh.points.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
                sh.lines.iter_mut().for_each(|x| (x.id, x.guid) = (0, Guid::default()));
            }
        }
        self.library.parts = Parts::default();
    }

    /// The next id for the library, which counts down from [`LAST_ID`] while elements count up from
    /// [`FIRST_ID`](crate::ids::FIRST_ID): one id space, a new project's library not in its elements' way. Should the two
    /// meet, the library goes on past the elements.
    pub fn fresh_library_id(&mut self) -> Id {
        let below = self.library.lowest_id().map_or(LAST_ID, |f| f.saturating_sub(1));
        let floor = self.elements.keys().next_back().map_or(crate::ids::FIRST_ID, |k| k + 1).max(self.next_id);
        let mut id = below;
        while id >= floor && (self.elements.contains_key(id) || self.library.taken(id)) {
            id -= 1;
        }
        if id < floor {
            return self.fresh_id();
        }
        id
    }

    /// What `text` names among `kind`: its name, or its GUID.
    pub fn library_name(&self, kind: &Kind, text: &str) -> Option<String> {
        if self.library.id(kind, text).is_some() {
            return Some(text.to_string());
        }
        let (_, e) = self.library.by_guid(Guid::parse(text)?)?;
        (e.kind == *kind).then(|| e.name.clone())
    }
}

/// Each name `g` holds of a library entry, given to `f` with what it names, which may put another in its place: a view's
/// template, filters, phase, phase filter, design options, its linework's line styles and the CAD drawings whose layers it hides.
pub(crate) fn graphics_refs(g: &mut crate::graphics::Graphics, f: &mut dyn FnMut(&Kind, &mut String)) {
    for o in g.categories.values_mut().chain(g.elements.values_mut()).chain(g.filters.iter_mut().map(|a| &mut a.over)) {
        for name in o.patterns_mut() {
            f(&Kind::FillPattern, name);
        }
    }
    if let Some(t) = &mut g.template {
        f(&Kind::ViewTemplate, t);
    }
    for a in &mut g.filters {
        f(&Kind::ViewFilter, &mut a.filter);
    }
    if let Some(p) = &mut g.phase {
        f(&Kind::Phase, p);
    }
    if let Some(p) = &mut g.phase_filter {
        f(&Kind::PhaseFilter, p);
    }
    if let Some(s) = &mut g.projection.hidden_style {
        f(&Kind::LineStyle, s);
    }
    for l in &mut g.linework {
        if let Some(s) = &mut l.style {
            f(&Kind::LineStyle, s);
        }
    }
    g.options = std::mem::take(&mut g.options)
        .into_iter()
        .map(|(mut set, option)| {
            let option = option_ref(&set, &option, f);
            f(&Kind::OptionSet, &mut set);
            (set, option)
        })
        .collect();
    g.layers = std::mem::take(&mut g.layers)
        .into_iter()
        .map(|(mut cad, layers)| {
            f(&Kind::Cad, &mut cad);
            (cad, layers)
        })
        .collect();
}

/// A component's (or an object door's) object and its type of it, each given to `f`: the type as `object: type`, or as the
/// GUID it is in a file. The object is given first when it is a GUID (a file read: its name, then the type's), else last
/// (its name, while the type is looked up by it).
fn object_and_type(object: &mut String, type_name: &mut String, f: &mut dyn FnMut(&Kind, &mut String)) {
    let is_guid = |t: &str| Guid::parse(t).is_some_and(|g| g.pending().is_none());
    if is_guid(object) {
        f(&Kind::Object, object);
    }
    let mut full = if is_guid(type_name) { type_name.clone() } else { format!("{object}: {type_name}") };
    f(&Kind::ObjectVariant, &mut full);
    if !is_guid(object) {
        f(&Kind::Object, object);
    }
    // `object: type` back to the type, under the object's name as it is now; a GUID stays one.
    *type_name = match full.strip_prefix(&format!("{object}: ")) {
        Some(t) => t.to_string(),
        None if is_guid(&full) => full,
        // Renamed with its object (Insert from File): the type's part, after the object's old name.
        None => full.split_once(": ").map_or(full.clone(), |(_, t)| t.to_string()),
    };
}

/// Option `option` of set `set`, given to `f` by its full name (`set: option`), or as the GUID it is in a file; what `f`
/// makes of it, as the option's own name, or the GUID it is in a file.
fn option_ref(set: &str, option: &str, f: &mut dyn FnMut(&Kind, &mut String)) -> String {
    let mut full = if Guid::parse(option).is_some_and(|g| g.pending().is_none()) { option.to_string() } else { format!("{set}: {option}") };
    f(&Kind::DesignOption, &mut full);
    full.rsplit_once(": ").map_or(full.clone(), |(_, o)| o.to_string())
}

/// The fields, and the phases and design options compared, a schedule's or a view filter's rules name.
fn rules_refs(fields: &mut [&mut String], rules: &mut [crate::schedule::Filter], f: &mut dyn FnMut(&Kind, &mut String)) {
    for name in fields.iter_mut() {
        f(&Kind::Parameter, name);
    }
    for r in rules {
        let kind = match r.field.as_str() {
            crate::phasing::CREATED | crate::phasing::DEMOLISHED => Some(Kind::Phase),
            crate::phasing::OPTION => Some(Kind::DesignOption),
            _ => None,
        };
        f(&Kind::Parameter, &mut r.field);
        if let (Some(kind), serde_json::Value::String(v)) = (kind, &mut r.value) {
            f(&kind, v);
        }
    }
}

impl crate::model::Element {
    /// Each name it holds of a library entry, given to `f` with what it names, which may put another in its place: its
    /// type, its object, the phases, the design option and the materials painted its `params` hold, a view's template,
    /// filters, phases and options, a schedule's parameter fields and the phases its filters compare, and the materials its imported
    /// shape is drawn in. (An object's variants
    /// are its own: a component's or an object door's type is the object's.)
    pub fn lib_refs_mut(&mut self, f: &mut dyn FnMut(&Kind, &mut String)) {
        use crate::model::{Element, run_arm};
        let category = self.category().to_string();
        // The materials its imported shape is drawn in.
        for p in self.imported_mut().into_iter().flatten().flat_map(|s| s.parts.iter_mut()).filter(|p| !p.material.is_empty()) {
            f(&Kind::Material, &mut p.material);
        }
        match self {
            Element::Wall(w) => {
                f(&Kind::Type(category), &mut w.type_name);
                if let Some(c) = &mut w.curtain {
                    c.names_mut(f);
                }
            }
            Element::Floor(x) => {
                f(&Kind::Type(category), &mut x.type_name);
                if let Some(framing) = &mut x.framing {
                    f(&Kind::Type("framing".into()), framing);
                }
            }
            Element::Ceiling(x) => f(&Kind::Type(category), &mut x.type_name),
            Element::Roof(x) => {
                f(&Kind::Type(category), &mut x.type_name);
                if let Some(framing) = &mut x.framing {
                    f(&Kind::Type("framing".into()), framing);
                }
            }
            Element::Toposolid(x) => f(&Kind::Type(category), &mut x.type_name),
            Element::Shell(x) => f(&Kind::Type(category), &mut x.type_name),
            Element::Morph(x) => {
                for name in std::iter::once(&mut x.material).chain(&mut x.surface).filter(|n| !n.is_empty()) {
                    f(&Kind::Material, name);
                }
                // Only a body that has finishes is taken apart from those it is shared with.
                if x.body.faces.iter().any(|f| f.finish.is_some()) {
                    x.body.faces.iter_mut().filter_map(|f| f.finish.as_mut()).for_each(|name| f(&Kind::Material, name));
                }
            }
            Element::Railing(x) => {
                f(&Kind::Type(category), &mut x.type_name);
                for material in x.parts.iter_mut().filter_map(|p| p.material.as_mut()).filter(|m| !m.is_empty()) {
                    f(&Kind::Material, material);
                }
            }
            Element::Room(x) => f(&Kind::Type(category), &mut x.type_name),
            // A stair of no type names none.
            Element::Stair(x) if !x.type_name.is_empty() => f(&Kind::Type(category), &mut x.type_name),
            Element::Ramp(x) if !x.type_name.is_empty() => f(&Kind::Type(category), &mut x.type_name),
            Element::Column(c) | Element::StructuralColumn(c) | Element::Footing(c) => f(&Kind::Type(category), &mut c.type_name),
            run_arm!(r) => f(&Kind::Type(category), &mut r.type_name),
            Element::Door(o) | Element::Window(o) => {
                match &mut o.object {
                    Some(object) => object_and_type(object, &mut o.type_name, f),
                    None => f(&Kind::Type(category), &mut o.type_name),
                }
                if let Some(surround) = o.surround.as_mut().filter(|n| !n.is_empty()) {
                    f(&Kind::Type("openingsurround".into()), surround);
                }
            }
            Element::Circuit(c) => {
                for v in c.voltages_mut() {
                    f(&Kind::Voltage, v);
                }
                if let Some(w) = &mut c.wires {
                    for t in w.wire_types_mut() {
                        f(&Kind::WireType, t);
                    }
                }
            }
            Element::Component(c) => {
                object_and_type(&mut c.object, &mut c.type_name, f);
                if let Some(d) = c.panel.as_mut().and_then(|p| p.distribution.as_mut()) {
                    f(&Kind::DistributionSystem, d);
                }
            }
            Element::Annotation(a) => object_and_type(&mut a.object, &mut a.type_name, f),
            Element::PointCloud(pc) => f(&Kind::Cloud, &mut pc.cloud),
            Element::FramingSystem(sys) if !sys.type_name.is_empty() => f(&Kind::Type("framingsystem".into()), &mut sys.type_name),
            // A framing member's material is the library's, as a run's type's is.
            Element::FramingMember(mb) if !mb.material.trim().is_empty() => f(&Kind::Material, &mut mb.material),
            Element::Tag(t) => {
                if let Some(label) = &mut t.label {
                    f(&Kind::Parameter, label);
                }
            }
            Element::DetailLine(l) => f(&Kind::LineStyle, &mut l.style),
            Element::DetailGroup(g) => f(&Kind::DetailGroup, &mut g.type_name),
            Element::ModelGroup(g) => f(&Kind::ModelGroup, &mut g.type_name),
            Element::RepeatingDetail(r) => f(&Kind::DetailGroup, &mut r.type_name),
            Element::FilledRegion(r) => {
                f(&Kind::FilledRegionType, &mut r.type_name);
                if let Some(st) = &mut r.line_style {
                    f(&Kind::LineStyle, st);
                }
                for st in r.sketch.iter_mut().filter_map(|l| l.style.as_mut()) {
                    f(&Kind::LineStyle, st);
                }
            }
            Element::CadImport(ci) => f(&Kind::Cad, &mut ci.cad),
            Element::Image(im) if !im.external_only => f(&Kind::Picture, &mut im.picture),
            Element::View3D(v) => {
                if let crate::view3d::background::Fill::Image { picture, .. } = &mut v.background.fill {
                    f(&Kind::Picture, picture);
                }
            }
            Element::Text(n) => f(&Kind::TextType, &mut n.type_name),
            Element::Dimension(d) => f(&Kind::DimensionType, &mut d.type_name),
            Element::Dimension3D(d) => f(&Kind::DimensionType, &mut d.type_name),
            Element::Grid(g) => f(&Kind::GridType, &mut g.type_name),
            Element::Section(v) => {
                if let Some(t) = &mut v.type_name {
                    f(&Kind::SectionType, t);
                }
            }
            Element::Elevation(v) => {
                if let Some(t) = &mut v.type_name {
                    f(&Kind::ElevationType, t);
                }
            }
            // Neither the built-in one nor none is an entry of the library.
            Element::Sheet(sh) if !sh.title_block.is_empty() && !sh.has_no_title_block() => f(&Kind::TitleBlock, &mut sh.title_block),
            Element::Spot(sp) => {
                if let Some(t) = &mut sp.type_name {
                    f(if sp.coordinate { &Kind::SpotCoordinateType } else { &Kind::SpotElevationType }, t);
                }
            }
            Element::Level(l) => {
                if let Some(t) = &mut l.type_name {
                    f(&Kind::LevelType, t);
                }
            }
            Element::Schedule(sc) => {
                let mut fields: Vec<&mut String> =
                    sc.fields.iter_mut().map(|x| &mut x.name).chain(sc.sort.iter_mut().map(|x| &mut x.field)).collect();
                rules_refs(&mut fields, &mut sc.filters, f);
            }
            _ => {}
        }
        if let Some(g) = crate::graphics::graphics_mut(self) {
            graphics_refs(g, f);
        }
        if let Some(params) = self.params_mut() {
            for (key, kind) in [
                (crate::phasing::CREATED, Kind::Phase),
                (crate::phasing::DEMOLISHED, Kind::Phase),
                (crate::phasing::OPTION, Kind::DesignOption),
            ] {
                if let Some(serde_json::Value::String(v)) = params.get_mut(key) {
                    f(&kind, v);
                }
            }
            if let Some(serde_json::Value::Object(paint)) = params.get_mut(crate::paint::KEY) {
                for v in paint.values_mut() {
                    if let serde_json::Value::String(m) = v {
                        f(&Kind::Material, m);
                    }
                }
            }
        }
    }
}

/// Each key of `map` is a name of a library entry of `kind`: each is given to `f`, which may put another in its place.
fn rekey_names<T>(map: &mut BTreeMap<String, T>, kind: &Kind, f: &mut dyn FnMut(&Kind, &mut String)) {
    let keys: Vec<String> = map.keys().cloned().collect();
    let mut moved = Vec::new();
    for key in keys {
        let mut name = key.clone();
        f(kind, &mut name);
        if name != key
            && let Some(value) = map.remove(&key)
        {
            moved.push((name, value));
        }
    }
    for (name, value) in moved {
        map.insert(name, value);
    }
}

impl Model {
    /// Each name the model holds of a library entry, given to `f` with what it names, which may put another in its place:
    /// its elements' ([`Element::lib_refs_mut`](crate::model::Element::lib_refs_mut)), its types' layers' and runs'
    /// materials, its materials' pictures, its view filters' rules, its view templates' graphics, its option sets'
    /// primaries, its distribution systems' voltages. (An object's forms name their materials themselves.)
    pub fn lib_refs_mut(&mut self, f: &mut dyn FnMut(&Kind, &mut String)) {
        for e in self.elements.values_mut() {
            e.lib_refs_mut(f);
        }
        for d in self.parameters.values_mut().filter_map(|p| p.dictionary.as_mut()) {
            f(&Kind::Dictionary, d);
        }
        self.classification.lib_refs_mut(f);
        for layout in self.browser.masters.values_mut() {
            for image in &mut layout.settings.pictures {
                f(&Kind::Picture, &mut image.picture);
            }
            if let Some(block) = &mut layout.title_block
                && !block.is_empty()
            {
                let (name, ty) = block.split_once(": ").map_or((block.as_str(), None), |(n, t)| (n, Some(t)));
                let mut object = name.to_owned();
                f(&Kind::Object, &mut object);
                *block = match ty {
                    Some(t) => format!("{object}: {t}"),
                    None => object,
                };
            }
        }
        for tree in crate::browser::Tree::ALL {
            if let Some(scheme) = self.browser.branch_mut(tree).scheme.as_mut() {
                f(&Kind::BrowserScheme, scheme);
            }
        }
        let t = &mut *self.types;
        let layers = t
            .wall
            .values_mut()
            .flat_map(|x| x.layers.iter_mut())
            .chain(t.floor.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.roof.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.ceiling.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.toposolid.values_mut().flat_map(|x| x.layers.iter_mut()))
            .chain(t.shell.values_mut().flat_map(|x| x.layers.iter_mut()));
        for l in layers.filter(|l| !l.material.is_empty()) {
            f(&Kind::Material, &mut l.material);
        }
        for types in [&mut t.column, &mut t.structural_column, &mut t.footing] {
            for c in types.values_mut().filter(|c| !c.material.is_empty()) {
                f(&Kind::Material, &mut c.material);
            }
        }
        for r in t.runs.values_mut().flat_map(|x| x.values_mut()).filter(|r| !r.material.is_empty()) {
            f(&Kind::Material, &mut r.material);
        }
        for framing in t.framing.values_mut() {
            if let Some(m) = framing.material.as_mut() {
                f(&Kind::Material, m);
            }
            for section in framing.sections.values_mut().filter(|x| !x.material.is_empty()) {
                f(&Kind::Material, &mut section.material);
            }
        }
        for lintel in t.opening_surround.values_mut().filter_map(|x| x.lintel.as_mut()).filter(|l| !l.material.is_empty()) {
            f(&Kind::Material, &mut lintel.material);
        }
        for frame in t.opening_surround.values_mut().filter_map(|x| x.subframe.as_mut()).filter(|l| !l.material.is_empty()) {
            f(&Kind::Material, &mut frame.material);
        }
        for s in t.opening_surround.values_mut().flat_map(|x| [&mut x.outer_sill, &mut x.inner_sill]).flatten() {
            if !s.material.is_empty() {
                f(&Kind::Material, &mut s.material);
            }
        }
        for of in &mut t.surround_of {
            match &mut of.object {
                Some(object) => object_and_type(object, &mut of.variant, f),
                None => f(&Kind::Type(of.category.clone()), &mut of.variant),
            }
            f(&Kind::Type("openingsurround".into()), &mut of.surround);
        }
        // A Framing System type follows a Framing Rule, and each role's section may name a material.
        for s in t.framing_system.values_mut() {
            if let Some(rule) = s.framing_type.as_mut().filter(|r| !r.is_empty()) {
                f(&Kind::Type("framing".into()), rule);
            }
            for section in s.sections.values_mut().filter(|x| !x.material.is_empty()) {
                f(&Kind::Material, &mut section.material);
            }
        }
        // A room type's floor and ceiling are types of the project's.
        for r in t.room.values_mut() {
            if let Some(floor) = &mut r.floor {
                f(&Kind::Type("floor".into()), floor);
            }
            if let Some(ceiling) = &mut r.ceiling {
                f(&Kind::Type("ceiling".into()), ceiling);
            }
        }
        for l in t.wall.values_mut().filter_map(|x| x.curtain.as_mut()) {
            l.names_mut(f);
        }
        // A wall type's framing type, and a floor's or a roof's.
        for material in t
            .wall
            .values_mut()
            .filter_map(|x| x.wall_section.as_mut())
            .flat_map(|section| &mut section.skins)
            .filter_map(|s| s.material.as_mut())
        {
            f(&Kind::Material, material);
        }
        for framing in t.wall.values_mut().filter_map(|x| x.framing.as_mut()) {
            f(&Kind::Type("framing".into()), framing);
        }
        for framing in t.floor.values_mut().filter_map(|x| x.framing.as_mut()).chain(t.roof.values_mut().filter_map(|x| x.framing.as_mut()))
        {
            f(&Kind::Type("framing".into()), framing);
        }
        let mullions = t.mullion.values_mut().chain(t.corner_mullion.values_mut()).map(|x| &mut x.material);
        for material in t.curtain_panel.values_mut().map(|x| &mut x.material).chain(mullions) {
            if !material.is_empty() {
                f(&Kind::Material, material);
            }
        }
        // A railing type's parts' materials.
        for r in t.railing.values_mut() {
            let rails = r.rails.iter_mut().map(|x| &mut x.material);
            let posts = r.posts.iter_mut().map(|x| &mut x.material);
            for material in rails.chain(posts).chain(r.panel.iter_mut().map(|x| &mut x.material)) {
                if !material.is_empty() {
                    f(&Kind::Material, material);
                }
            }
        }
        for t in self.section_types.values_mut() {
            if let Some(h) = &mut t.heading.object {
                f(&Kind::Object, &mut h.name);
            }
            for object in [&mut t.start_object, &mut t.end_object].into_iter().flatten() {
                f(&Kind::Object, &mut object.name);
            }
        }
        for t in self.elevation_types.values_mut() {
            if let Some(h) = &mut t.heading.object {
                f(&Kind::Object, &mut h.name);
            }
        }
        for t in self.level_types.values_mut() {
            if let Some(h) = &mut t.heading.object {
                f(&Kind::Object, &mut h.name);
            }
        }
        for t in self.spot_elevation_types.values_mut() {
            if let Some(h) = &mut t.heading.object {
                f(&Kind::Object, &mut h.name);
            }
        }
        for t in self.grid_types.values_mut() {
            if let Some(h) = &mut t.heading.object {
                f(&Kind::Object, &mut h.name);
            }
        }
        for p in self.fill_patterns.values_mut() {
            if let Some(crate::fills::Paint::Image { picture: Some(id), .. }) = &mut p.paint {
                f(&Kind::Picture, id);
            }
        }
        for m in self.materials.values_mut() {
            for tx in m.pictures_mut().filter(|tx| !tx.image.is_empty()) {
                f(&Kind::Picture, &mut tx.image);
            }
        }
        for l in self.title_blocks.values_mut().flat_map(|t| t.logos.iter_mut()) {
            f(&Kind::Picture, &mut l.image);
        }
        for vf in self.view_filters.values_mut() {
            rules_refs(&mut [], &mut vf.rules, f);
        }
        for vt in self.view_templates.values_mut() {
            graphics_refs(&mut vt.graphics, f);
        }
        for o in self.phase_overrides.values_mut() {
            for name in o.patterns_mut() {
                f(&Kind::FillPattern, name);
            }
        }
        for (set, s) in self.option_sets.iter_mut() {
            s.primary = option_ref(set, &s.primary, f);
        }
        for fam in self.objects.values_mut() {
            fam.library_refs_mut(f);
        }
        for t in self.region_types.values_mut() {
            for p in [&mut t.foreground, &mut t.background].into_iter().flatten() {
                f(&Kind::FillPattern, p);
            }
        }
        for p in self.line_styles.values_mut().filter_map(|s| s.pattern.as_mut()) {
            f(&Kind::LinePattern, p);
        }
        for p in self.grid_types.values_mut().filter_map(|t| t.line_pattern.as_mut()) {
            f(&Kind::LinePattern, p);
        }
        for m in self.detail_groups.values_mut().chain(self.model_groups.values_mut()).flat_map(|g| g.members.iter_mut()) {
            m.element.lib_refs_mut(f);
        }
        for x in self.materials.values_mut() {
            for p in x.fills_mut() {
                f(&Kind::FillPattern, p);
            }
        }
        f(&Kind::Location, &mut self.coordinates.active);
        for e in self.publish_sets.values_mut().flat_map(|s| &mut s.folders).flat_map(|x| &mut x.entries) {
            f(&Kind::PrintSet, &mut e.print_set);
        }
        for d in self.distribution_systems.values_mut() {
            for v in d.voltages_mut() {
                f(&Kind::Voltage, v);
            }
        }
        if let Some(crate::standards::StandardRef::Custom(name)) = &mut self.standard {
            f(&Kind::Standard, name);
        }
        for definition in self.standards.values_mut() {
            if let Some(custom) = definition.base.as_mut().and_then(|base| base.custom.as_mut()) {
                f(&Kind::Standard, custom);
            }
            rekey_names(&mut definition.level_heads, &Kind::LevelType, f);
            rekey_names(&mut definition.spot_elevations, &Kind::SpotElevationType, f);
            rekey_names(&mut definition.section_types, &Kind::SectionType, f);
            rekey_names(&mut definition.elevation_types, &Kind::ElevationType, f);
            rekey_names(&mut definition.text_types, &Kind::TextType, f);
            rekey_names(&mut definition.annotation_objects, &Kind::Object, f);
            for heading in definition
                .section_types
                .values_mut()
                .map(|t| &mut t.heading)
                .chain(definition.elevation_types.values_mut().map(|t| &mut t.heading))
                .chain(definition.level_heads.values_mut().map(|t| &mut t.heading))
                .chain(definition.spot_elevations.values_mut().map(|t| &mut t.heading))
            {
                if let Some(object) = &mut heading.object {
                    f(&Kind::Object, &mut object.name);
                }
            }
            if let Some(block) = &mut definition.title_block {
                for logo in &mut block.logos {
                    f(&Kind::Picture, &mut logo.image);
                }
            }
        }
    }

    /// Each component's and object door's or window's values of its object's instance parameters, keyed by what `key`
    /// makes of `object: parameter` (a GUID in a file); the value of one that names a material, a line style or a fill
    /// pattern, by what `entry` makes of it.
    fn rekey_object_values(&mut self, key: &dyn Fn(&str, &str) -> Option<String>, entry: &dyn Fn(&Kind, &str) -> Option<String>) {
        let objects = &self.objects;
        for e in self.elements.values_mut() {
            let Some((object, _)) = e.object_ref() else { continue };
            let Some(fam) = objects.get(object) else { continue };
            let object = object.to_string();
            let Some(params) = e.params_mut() else { continue };
            let names: Vec<String> = params.keys().cloned().collect();
            for n in names {
                let Some(k) = key(&object, &n) else { continue };
                let Some(mut v) = params.remove(&n) else { continue };
                // The parameter, by its name: the one given, or the one the key is.
                let named = fam.parameters.iter().find(|p| p.name == n || p.name == k);
                if let (Some(kind), Value::String(name)) = (named.and_then(|p| p.kind.entry()), &mut v)
                    && let Some(to) = entry(&kind, name)
                {
                    *name = to;
                }
                params.insert(k, v);
            }
        }
    }

    /// Each element's values of project parameters, keyed by what `key` makes of each parameter's name.
    fn rekey_params(&mut self, key: &dyn Fn(&str) -> Option<String>) {
        for params in self.elements.values_mut().filter_map(crate::model::Element::params_mut) {
            let names: Vec<_> = params.keys().filter_map(|n| key(n).map(|k| (n.clone(), k))).collect();
            for (n, k) in names {
                if let Some(v) = params.remove(&n) {
                    params.insert(k, v);
                }
            }
        }
    }

    /// The project as a file holds it: every name of a library entry its GUID, and the values of project parameters
    /// keyed by theirs.
    pub fn to_json(&self) -> Result<String, String> {
        self.project_json(false, false)
    }

    /// Keep editable definitions and only reference unused, exactly reproducible built-ins.
    pub fn to_archive_json(&self) -> Result<String, String> {
        self.project_json(true, false)
    }

    /// The editor's ZIP can store original image files outside the JSON.
    /// Plain JSON and worksharing snapshots remain self-contained text.
    pub fn to_project_archive(&self) -> Result<Vec<u8>, String> {
        if crate::project_file::store_pictures(&self.images) {
            crate::project_file::archive_pictures(self.project_json(true, true)?, &self.images)
        } else {
            crate::project_file::archive(self.to_archive_json()?)
        }
    }

    fn project_json(&self, compact: bool, separate_images: bool) -> Result<String, String> {
        let mut m = self.clone();
        m.sync_library();
        // The reference visitors only need the name lookup through their
        // callbacks. Keep the working copy's registry apart while visiting
        // its values instead of copying every identity and index again.
        let lib = std::mem::take(&mut m.library);
        let originals = m.objects.clone();
        let mut used = std::collections::BTreeSet::new();
        // While the objects have their names: their instance parameters' values, by the parameters' GUIDs.
        m.rekey_object_values(
            &|object, n| lib.guid(&Kind::ObjectInput, &format!("{object}: {n}")).map(|g| g.to_string()),
            &|kind, name| lib.guid(kind, name).map(|g| g.to_string()),
        );
        m.lib_refs_mut(&mut |kind, name| {
            if compact {
                match kind {
                    Kind::Object => {
                        used.insert(name.clone());
                    }
                    Kind::ObjectVariant | Kind::ObjectInput => {
                        if let Some((key, _)) = name.split_once(": ") {
                            used.insert(key.to_string());
                        }
                    }
                    _ => {}
                }
            }
            if let Some(g) = lib.guid(kind, name) {
                *name = g.to_string();
            }
        });
        if compact {
            let catalog = starter_catalog(m.language);
            for (name, original) in originals.iter() {
                if used.contains(name) || original.library_id.is_empty() || !original.library_id.starts_with("oas.") {
                    continue;
                }
                let Some(revision) = catalog.revision(name) else { continue };
                let mut link = CatalogReference {
                    id: original.library_id.clone(),
                    revision: revision.clone(),
                    parts: Vec::new(),
                    entries: Vec::new(),
                };
                object_parts(original, |_, _, id, guid| link.parts.push((id, guid)));
                if catalog.instantiate(name, &link).as_ref() == Some(original) {
                    m.objects.remove(name);
                    m.catalog_refs.insert(name.clone(), link);
                }
            }
        }
        m.rekey_params(&|n| lib.guid(&Kind::Parameter, n).map(|g| g.to_string()));
        m.library = lib;
        for link in m.catalog_refs.values_mut() {
            for (id, entry) in link.entries.drain(..) {
                m.library.insert(id, entry)?;
            }
        }
        // Compact, its elements written on every core (`project_file::json`): pretty JSON made a file a third bigger, and slower to read.
        // All picture IDs and GUIDs have already participated in rekeying.
        if separate_images {
            m.images.clear();
        }
        let elements = std::mem::take(&mut m.elements);
        crate::project_file::json(m, elements)
    }

    pub(crate) fn unresolved_identities(&self) -> impl Iterator<Item = (Id, Guid)> + '_ {
        self.catalog_refs.values().flat_map(|link| link.parts.iter().copied().chain(link.entries.iter().map(|(id, e)| (*id, e.guid))))
    }

    pub(crate) fn restore_catalog(&mut self, left_out: &mut Vec<String>) -> Result<(), String> {
        if self.catalog_refs.is_empty() {
            return Ok(());
        }
        let catalog = starter_catalog(self.language);
        for (name, link) in std::mem::take(&mut self.catalog_refs) {
            if self.objects.contains_key(&name) {
                return Err(format!("duplicate catalog definition: {name}"));
            }
            if let Some(object) = catalog.instantiate(&name, &link) {
                self.objects.insert(name, object);
            } else {
                left_out.push(format!("unavailable catalog revision: {name} ({})", link.revision));
                self.catalog_refs.insert(name, link);
            }
        }
        if !self.catalog_refs.is_empty() {
            // Reserve the original IDs before syncing. Missing objects must neither become
            // selectable nor acquire the identities of unrelated objects added in the meantime.
            for (id, entry) in self.library.entries() {
                let owner = match entry.kind {
                    Kind::Object => entry.name.as_str(),
                    Kind::ObjectInput | Kind::ObjectVariant => {
                        let Some((name, _)) = entry.name.split_once(": ") else { continue };
                        name
                    }
                    _ => continue,
                };
                if let Some(link) = self.catalog_refs.get_mut(owner) {
                    link.entries.push((id, entry.clone()));
                }
            }
            let mut ids = std::collections::HashSet::new();
            let mut guids = std::collections::HashSet::new();
            for (id, guid) in self.unresolved_identities() {
                if crate::ids::unset(&id)
                    || id == Id::MAX
                    || guid.is_nil()
                    || guid.pending().is_some()
                    || !ids.insert(id)
                    || !guids.insert(guid)
                    || self.elements.contains_key(id)
                    || self.elements.contains_key(guid)
                {
                    return Err(format!("invalid or duplicate catalog identity {id}"));
                }
            }
            if self.parts_now().iter().any(|(id, part)| ids.contains(id) || guids.contains(&part.guid)) {
                return Err("unavailable catalog revision shares an identity with an active part".into());
            }
            for link in self.catalog_refs.values() {
                for (id, _) in &link.entries {
                    self.library.remove(*id);
                }
            }
            if self.library.entries().any(|(id, e)| ids.contains(&id) || guids.contains(&e.guid)) {
                return Err("unavailable catalog revision shares an identity with an active entry".into());
            }
            if let Some(lowest) = ids.into_iter().min() {
                self.library.hold(lowest);
            }
        }
        Ok(())
    }

    /// What a file's GUIDs name, named again, and what has no id and GUID given them: what [`Model::to_json`] did, undone.
    pub fn names_from_file(&mut self) {
        // As on save, only the callbacks need the registry while references
        // are rewritten. Keep its indexes intact for the subsequent sync.
        let lib = std::mem::take(&mut self.library);
        let name = |kind: &Kind, text: &str| {
            let (_, e) = lib.by_guid(Guid::parse(text).filter(|g| g.pending().is_none())?)?;
            (e.kind == *kind).then(|| e.name.clone())
        };
        self.lib_refs_mut(&mut |kind, text| {
            if let Some(n) = name(kind, text) {
                *text = n;
            }
        });
        self.rekey_params(&|k| name(&Kind::Parameter, k));
        self.rekey_object_values(
            &|object, k| name(&Kind::ObjectInput, k).and_then(|n| n.strip_prefix(&format!("{object}: ")).map(String::from)),
            &name,
        );
        self.library = lib;
        self.sync_library();
    }
}

/// A named definition or a project element whose parts occupy one run in `parts_now`.
enum PartOwner {
    Wall,
    Floor,
    Toposolid,
    Shell,
    Roof,
    Ceiling,
    Object,
    DetailGroup,
    ModelGroup,
    Browser,
    Element(Id),
}

impl PartOwner {
    fn assign(self, m: &mut Model, name: &str, assigned: &[(Id, Guid)]) -> Option<()> {
        let mut index = 0;
        let mut give = |id: &mut Id, guid: &mut Guid| {
            if let Some(&identity) = assigned.get(index) {
                (*id, *guid) = identity;
            }
            index += 1;
        };
        let mut layers = |layers: &mut [crate::model::Layer]| {
            layers.iter_mut().for_each(|l| give(&mut l.id, &mut l.guid));
        };
        match self {
            Self::Wall => layers(&mut m.types.wall.get_mut(name)?.layers),
            Self::Floor => layers(&mut m.types.floor.get_mut(name)?.layers),
            Self::Toposolid => layers(&mut m.types.toposolid.get_mut(name)?.layers),
            Self::Shell => layers(&mut m.types.shell.get_mut(name)?.layers),
            Self::Roof => layers(&mut m.types.roof.get_mut(name)?.layers),
            Self::Ceiling => layers(&mut m.types.ceiling.get_mut(name)?.layers),
            Self::Object => assign_object_parts(m.objects.get_mut(name)?, &mut give),
            Self::DetailGroup | Self::ModelGroup => {
                let groups = if matches!(self, Self::DetailGroup) { &mut m.detail_groups } else { &mut m.model_groups };
                for member in &mut groups.get_mut(name)?.members {
                    give(&mut member.id, &mut member.guid);
                }
            }
            Self::Browser => m.browser.folders_mut(&mut |x| give(&mut x.id, &mut x.guid)),
            Self::Element(id) => element_parts_mut(m.elements.get_mut(id)?, &mut give),
        }
        debug_assert_eq!(index, assigned.len());
        Some(())
    }
}

/// Visit in the archive order used by assign_object_parts. Reference planes
/// shared by every definition have no project-owned identity.
fn object_parts(f: &crate::object::ObjectDefinition, mut visit: impl FnMut(&'static str, usize, Id, Guid)) {
    macro_rules! group {
        ($kind:literal, $parts:expr) => {
            for (index, part) in $parts.enumerate() {
                visit($kind, index, part.id, part.guid);
            }
        };
    }
    group!("form", f.forms.iter());
    group!("sketch line", f.forms.iter().flat_map(|x| x.all_lines()));
    group!("symbol", f.symbols.iter());
    group!("connector", f.connectors.iter());
    group!("plane", f.planes.iter().filter(|x| !x.datum()));
    group!("line", f.lines.iter());
    group!("dimension", f.dimensions.iter());
    group!("part", f.nested.iter());
    group!("placement", f.nested_instances.iter());
}

/// The kinds of part an element holds, as [`element_parts`] names them.
const ELEMENT_PARTS: [&str; 7] =
    ["sketch line", "shape point", "split line", "curtain part", "curtain grid", "framing edit", "railing part"];

/// An element's own parts, in the order [`Model::parts_now`] walks them: its sketch lines, then a floor's or a roof's shape's
/// points and its split lines, then a curtain wall's edited parts, then a wall's framing members' edits, then a railing's
/// parts, each with what it is, its place in its list, its id and its GUID.
fn element_parts(e: &Element) -> Vec<(&'static str, usize, Id, Guid)> {
    let mut out: Vec<(&'static str, usize, Id, Guid)> = Vec::new();
    if let Some(lines) = e.sketch() {
        out.extend(lines.iter().enumerate().map(|(k, l)| ("sketch line", k, l.id, l.guid)));
    }
    if let Some(sh) = e.shape().filter(|sh| !sh.is_empty()) {
        out.extend(sh.points.iter().enumerate().map(|(k, x)| ("shape point", k, x.id, x.guid)));
        out.extend(sh.lines.iter().enumerate().map(|(k, x)| ("split line", k, x.id, x.guid)));
    }
    if let Element::Wall(Wall { curtain: Some(c), .. }) = e {
        out.extend(c.parts.iter().enumerate().map(|(k, x)| ("curtain part", k, x.id, x.guid)));
        out.extend(c.grids.iter().enumerate().map(|(k, x)| ("curtain grid", k, x.id, x.guid)));
    }
    if let Element::Wall(w) = e {
        out.extend(w.framing_edits.iter().enumerate().map(|(k, x)| ("framing edit", k, x.id, x.guid)));
    }
    if let Element::Railing(rl) = e {
        out.extend(rl.parts.iter().enumerate().map(|(k, x)| ("railing part", k, x.id, x.guid)));
    }
    out
}

/// Each of an element's own parts' id and GUID, given to `f` in the order of [`element_parts`].
fn element_parts_mut(e: &mut Element, f: &mut dyn FnMut(&mut Id, &mut Guid)) {
    if let Some(lines) = e.sketch_mut() {
        lines.iter_mut().for_each(|l| f(&mut l.id, &mut l.guid));
    }
    if let Some(sh) = e.shape_mut().filter(|sh| !sh.is_empty()) {
        sh.points.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
        sh.lines.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
    }
    if let Element::Wall(Wall { curtain: Some(c), .. }) = e {
        c.parts.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
        c.grids.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
    }
    if let Element::Wall(w) = e {
        w.framing_edits.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
    }
    if let Element::Railing(rl) = e {
        rl.parts.iter_mut().for_each(|x| f(&mut x.id, &mut x.guid));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn project_member_buffers_resolve_each_project_key_once_and_keep_other_values() {
        let mut m = Model::new("Project keys");
        let id = m.insert(
            serde_json::from_value(serde_json::json!({
                "category":"door", "variant":"Test", "host":Guid::new(), "offset":500,
                "values":{"registered":4,"other":{"value":true}}
            }))
            .unwrap(),
        );
        let calls = std::cell::Cell::new(0);
        m.rekey_params(&|key| {
            if matches!(key, "registered" | "other") {
                calls.set(calls.get() + 1);
            }
            (key == "registered").then(|| "converted".to_string())
        });
        assert_eq!(calls.get(), 2);
        let values = m.elements.get(id).unwrap().params().unwrap();
        assert_eq!(values.len(), 2);
        assert_eq!(values["converted"], 4);
        assert_eq!(values["other"], serde_json::json!({"value":true}));
    }

    #[test]
    fn project_picture_members_use_the_same_model_reader_and_registry() {
        use crate::project_file;
        let mut model = Model::new("Pictures");
        model.sync_library();
        assert!(!model.images.is_empty());
        let all =
            model.library_uses().into_keys().filter_map(|(kind, name)| (kind == crate::library::Kind::Picture).then_some(name)).collect();
        assert_eq!(model.used_pictures(), all);
        let ordinary = model.to_archive_json().unwrap();
        let budget = crate::memory::Budget::none();
        let expected = Model::read_within(&ordinary, &budget).unwrap();
        // Exercise the new member even on this deliberately small fixture.
        let packed = project_file::archive_pictures(model.project_json(true, true).unwrap(), &model.images).unwrap();
        assert_eq!(project_file::unpack_zip(&packed, u64::MAX).unwrap(), ordinary);
        let parts = || project_file::unpack_parts(packed.clone(), u64::MAX).unwrap();
        let (text, files) = parts();
        assert!(files.is_some());
        let restored = Model::read_document(&text, files, &budget).unwrap();
        assert_eq!(restored, expected);
        let missing = text.replace("\"images\":", "\"missing\":");
        assert!(Model::read_document(&missing, parts().1, &budget).is_err());
        let duplicate = text.replacen('{', "{\"images\":{},", 1);
        assert!(Model::read_document(&duplicate, parts().1, &budget).is_err());
        let progress = std::sync::Arc::new(crate::progress::Progress::new());
        progress.cancel();
        let stopped = budget.watched(Some(progress));
        assert_eq!(Model::read_document(&text, parts().1, &stopped).unwrap_err(), stopped.check().unwrap_err());
        assert_eq!(project_file::unpack(model.to_project_archive().unwrap(), u64::MAX).unwrap(), ordinary);
    }

    #[test]
    fn parts_are_kept_by_id_and_by_guid_and_a_copy_shares_what_it_didnt_change() {
        let part = |i: usize, guid: Guid| Part { what: "sketch line", of: "floor x".into(), owner: "x".into(), index: i, guid };
        let (a, b, c) = (Guid::new(), Guid::new(), Guid::new());
        let mut parts: Parts = [(999_000, part(0, a)), (999_001, part(1, b)), (5_000, part(2, c))].into_iter().collect();
        assert_eq!(parts.len(), 3);
        assert_eq!(parts.iter().map(|(id, _)| id).collect::<Vec<_>>(), [5_000, 999_000, 999_001]);
        assert_eq!((parts.first_id(), parts.last_id()), (Some(5_000), Some(999_001)));
        assert_eq!((parts.by_guid(a), parts.by_guid(c)), (Some(999_000), Some(5_000)));
        let copy = parts.clone();
        assert_eq!(copy, parts);
        // Two parts of one GUID (out of step): the other keeps it when one goes.
        parts.insert(999_002, part(3, a));
        assert_ne!(copy, parts);
        assert_eq!(parts.remove(999_000).map(|p| p.index), Some(0));
        assert_eq!(parts.by_guid(a), Some(999_002));
        assert_eq!(parts.remove(999_002).map(|p| p.guid), Some(a));
        assert_eq!(parts.by_guid(a), None);
        assert_eq!(parts.remove(999_002), None);
        // A part given again with another GUID.
        parts.insert(5_000, part(2, b));
        assert_eq!((parts.by_guid(c), parts.len()), (None, 2));
        parts.remove(999_001);
        assert_eq!(parts.by_guid(b), Some(5_000));
        // What the copy didn't change, it shares; and it holds what it held.
        assert_eq!(copy.len(), 3);
        assert_eq!(copy.by_guid(a), Some(999_000));
    }

    #[test]
    fn parts_registry_follows_swapped_guids_and_a_removed_layer() {
        let mut m = Model::new("Layers");
        let name = "Exterior - 300mm";
        let layers = &mut m.types.wall.get_mut(name).unwrap().layers;
        let (first, second) = (layers[0].clone(), layers[1].clone());
        layers[0].guid = second.guid;
        layers[1].guid = first.guid;
        m.sync_library();
        assert_eq!(m.library.part_by_guid(second.guid).unwrap().0, first.id);
        assert_eq!(m.library.part_by_guid(first.guid).unwrap().0, second.id);
        assert!(m.library_in_step());

        m.types.wall.get_mut(name).unwrap().layers.remove(0);
        m.sync_library();
        assert!(m.library.part(first.id).is_none());
        assert!(m.library.part_by_guid(second.guid).is_none());
        let (id, part) = m.library.part_by_guid(first.guid).unwrap();
        assert_eq!((id, part.index), (second.id, 0));
        assert!(m.library_in_step());
    }
}
