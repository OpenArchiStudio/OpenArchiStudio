//! Display combinations are shared by views. A library value belongs to the combination,
//! never to an individual placed object.
use crate::ids::Guid;
use crate::shared::Shared;
pub use openarchistudio_oas::model_options::{Choice, Control, Field, Library, ProjectLibrary};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
mod parts;
pub use parts::{CurtainParts, PartDetail, Parts, RailingParts, StairParts, SupportSymbols};

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Book {
    pub sets: Shared<BTreeMap<Guid, Combination>>,
    /// Working window settings only. Saved views keep an explicit reference.
    pub plan: Option<Guid>,
    pub model: Option<Guid>,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Combination {
    /// An unnamed entry is a snapshot for a custom view.
    pub name: String,
    pub construction: Construction,
    pub parts: Parts,
    pub libraries: Vec<Library>,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Showing {
    #[default]
    Full,
    Opening,
    Hidden,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Aperture {
    pub showing: Showing,
    pub markers: bool,
    pub outline: bool,
}

impl Default for Aperture {
    fn default() -> Self {
        Self { showing: Showing::Full, markers: true, outline: true }
    }
}

impl Aperture {
    pub fn shows_markers(self) -> bool {
        self.showing == Showing::Full && self.markers
    }
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BeamLines {
    #[default]
    Both,
    Axes,
    Outlines,
}

#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SlabEdges {
    #[default]
    Show,
    Hidden,
    Dashed,
}

#[derive(Copy, Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct Construction {
    pub doors: Aperture,
    pub windows: Aperture,
    pub skylights: Aperture,
    pub openings: Showing,
    pub opening_axes: bool,
    pub column_axes: bool,
    pub column_hidden_under_slabs: bool,
    pub beam_lines: BeamLines,
    pub beam_hidden_under_slabs: bool,
    pub slab_edges: SlabEdges,
    pub zone_stamps: bool,
}

impl Default for Construction {
    fn default() -> Self {
        Self {
            doors: Aperture::default(),
            windows: Aperture::default(),
            skylights: Aperture::default(),
            openings: Showing::default(),
            opening_axes: false,
            column_axes: false,
            column_hidden_under_slabs: false,
            beam_lines: BeamLines::Both,
            beam_hidden_under_slabs: false,
            slab_edges: SlabEdges::Show,
            zone_stamps: true,
        }
    }
}

impl Construction {
    pub fn aperture(self, element: &crate::model::Element) -> Option<Aperture> {
        match element {
            crate::model::Element::Door(_) => Some(self.doors),
            crate::model::Element::Window(_) => Some(self.windows),
            _ => None,
        }
    }
    pub fn hides(self, element: &crate::model::Element) -> bool {
        self.aperture(element).is_some_and(|a| a.showing == Showing::Hidden)
    }
    pub fn marker_for(self, m: &crate::model::Model, host: Guid) -> bool {
        if m.elements.id(host).and_then(|id| m.plan_symbol(id)).is_some_and(|s| s.skylight) {
            self.skylights.shows_markers()
        } else {
            m.elements.get(host).is_none_or(|e| self.shows_marker(e))
        }
    }
    fn shows_marker(self, host: &crate::model::Element) -> bool {
        self.aperture(host).is_none_or(Aperture::shows_markers)
    }
}

/// Geometry may depend on the settings of another object, e.g. a body
/// used as a cutting operator. Neither element revisions nor the selected
/// combination's id change when the user edits its library values.
#[derive(Clone)]
pub struct Revision {
    sets: crate::shared::Identity<BTreeMap<Guid, Combination>>,
    model: Option<Guid>,
    plan: Option<Guid>,
    hide_shafts: bool,
}

impl Revision {
    pub fn of(m: &crate::model::Model) -> Self {
        let options = &m.model_options;
        Self { sets: options.sets.identity(), model: options.model, plan: options.plan, hide_shafts: m.derived.hide_shafts }
    }

    pub fn is_of(&self, m: &crate::model::Model) -> bool {
        let options = &m.model_options;
        self.model == options.model
            && self.plan == options.plan
            && self.hide_shafts == m.derived.hide_shafts
            && self.sets.is_of(&options.sets)
    }

    /// Compare a prepared scene with a requested view without cloning a model.
    pub fn is_for(&self, m: &crate::model::Model, explicit: Option<Guid>) -> bool {
        let options = &m.model_options;
        let explicit = m.geometry_options_id(explicit);
        self.model == explicit.or(options.model)
            && self.plan == explicit.or(options.plan)
            && self.sets.is_of(&options.sets)
            && self.hide_shafts == options.hides_shafts(self.model)
    }
}

impl Book {
    pub(crate) fn hides_shafts(&self, selected: Option<Guid>) -> bool {
        selected.and_then(|id| self.sets.get(&id)).is_some_and(|set| set.construction.openings == Showing::Hidden)
    }

    pub fn construction(&self, explicit: Option<Guid>) -> Construction {
        explicit.or(self.plan).and_then(|id| self.sets.get(&id)).map(|set| set.construction).unwrap_or_default()
    }
    pub fn in_use(&self, m: &crate::model::Model, id: Guid) -> bool {
        self.plan == Some(id)
            || self.model == Some(id)
            || m.elements.iter().any(|(_, e)| crate::graphics::graphics_of_element(e).is_some_and(|g| g.model_options_id == Some(id)))
    }
    pub fn is_default(&self) -> bool {
        self.sets.is_empty() && self.plan.is_none() && self.model.is_none()
    }
    pub fn validate(&self) -> Result<(), String> {
        if self.sets.len() > 4096 {
            return Err("too many model view combinations".into());
        }
        for (&key, set) in self.sets.iter() {
            if key.is_nil() || set.name.encode_utf16().count() > 512 || set.libraries.len() > 512 {
                return Err("invalid model view combination".into());
            }
            if set.parts.curtain.panels == PartDetail::Axis || set.parts.railing.detail == PartDetail::Axis {
                return Err("only curtain frames have an axis-only display".into());
            }
            for lib in &set.libraries {
                if [&lib.name, &lib.title, &lib.guid, &lib.revision].into_iter().any(|v| v.encode_utf16().count() > 512)
                    || lib.fields.len() > 8192
                {
                    return Err("invalid model view library".into());
                }
                for f in &lib.fields {
                    if !f.valid() {
                        return Err(format!("invalid model view field '{}'", f.name));
                    }
                }
            }
        }
        self.check_id(self.plan)?;
        self.check_id(self.model)
    }
    pub fn check_id(&self, id: Option<Guid>) -> Result<(), String> {
        if id.is_some_and(|id| !self.sets.contains_key(&id)) {
            return Err("unknown model view combination".into());
        }
        Ok(())
    }
}

/// Which kind of object reads the option, and in which projection.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Usage {
    pub category: crate::object::Category,
    pub plan: bool,
}

type FieldKey = (String, String, String, String);

/// Indexed once for the settings dialog. A library may supply the same
/// panel in many combinations. Its readers are independent of their values.
#[derive(Default)]
pub struct Uses(BTreeMap<FieldKey, Vec<Usage>>);

impl Uses {
    pub fn of(model: &crate::model::Model) -> Self {
        let mut uses = Self::default();
        for object in model.objects.values() {
            for binding in object.view_bindings.values().filter_map(crate::object::ViewBinding::library) {
                let usage = Usage { category: object.category, plan: binding.plan };
                // A combination without a revision identifies only the main part.
                for revision in ["", &binding.revision] {
                    let key = (
                        binding.library.to_ascii_lowercase(),
                        revision.to_ascii_lowercase(),
                        binding.field.to_ascii_lowercase(),
                        binding.kind.clone(),
                    );
                    let readers = uses.0.entry(key).or_default();
                    if !readers.contains(&usage) {
                        readers.push(usage);
                    }
                }
            }
        }
        uses
    }

    pub fn for_field(&self, library: &str, revision: &str, field: &Field) -> &[Usage] {
        if field.rows != 0 || field.columns != 0 {
            return &[];
        }
        let key = (library.to_ascii_lowercase(), revision.to_ascii_lowercase(), field.name.to_ascii_lowercase(), field.kind.clone());
        self.0.get(&key).map_or(&[], Vec::as_slice)
    }
}

#[test]
fn library_globals_readers_keep_category_projection_and_type() {
    use crate::object::{Category, LibraryBinding, ObjectDefinition, ViewBinding};
    let mut m = crate::model::Model::new("Studio");
    for (name, category, plan) in [("A", Category::Door, true), ("B", Category::Door, true), ("C", Category::Window, false)] {
        let mut part = ObjectDefinition { category, ..ObjectDefinition::default() };
        part.view_bindings.insert(
            "Symbol".into(),
            ViewBinding::Library(LibraryBinding {
                library: "Shelf".into(),
                revision: "r2".into(),
                field: "Mode".into(),
                kind: "integer".into(),
                plan,
                availability: false,
            }),
        );
        m.objects.insert(name.into(), part);
    }
    let uses = Uses::of(&m);
    let mut f = Field { name: "mode".into(), kind: "integer".into(), ..Field::default() };
    let hits = uses.for_field("shelf", "", &f);
    assert_eq!(hits.len(), 2);
    assert!(hits.contains(&Usage { category: Category::Door, plan: true }));
    assert!(hits.contains(&Usage { category: Category::Window, plan: false }));
    assert_eq!(uses.for_field("shelf", "R2", &f), hits);
    assert!(uses.for_field("shelf", "r1", &f).is_empty());
    assert!(uses.for_field("other", "", &f).is_empty());
    f.kind = "number".into();
    assert!(uses.for_field("shelf", "", &f).is_empty());
}
