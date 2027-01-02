//! Object formulas run in local coordinates. Only the definition,
//! variant, overrides and effective wall thickness enter that evaluation.
//! Keep placement, handedness and the wall cut outside this cache.

use super::{BTreeMap, Derived, HashMap};
use crate::graphics::Detail;
use crate::model::{Component, Model, Opening};
use crate::model_options::Book;
use crate::object::{ObjectDefinition, Piece, PreparedLocals, Tagged, Val};
use crate::shared::{Identity, Shared};
use crate::view3d::P3;
use std::hash::Hash;
use std::sync::Arc;

type Objects = BTreeMap<String, ObjectDefinition>;
type Inputs = BTreeMap<String, Val>;
type Marks = Arc<Vec<Tagged>>;
type Voids = Vec<Vec<[P3; 3]>>;
/// The width and height an opening's hole leaves it, in place of its own ([`Model::fitted`]).
pub(crate) type Size = Option<[f64; 2]>;
const BUDGET: usize = 64 << 20;

/// What is worked out of one state of the objects, by what it is of. Past [`BUDGET`] all of it is let go.
struct Kept<K, V> {
    entries: HashMap<K, V>,
    bytes: usize,
}

impl<K, V> Default for Kept<K, V> {
    fn default() -> Self {
        Self { entries: HashMap::new(), bytes: 0 }
    }
}

#[derive(Default)]
pub(super) struct Values {
    objects: Option<Identity<Objects>>,
    bound: Option<(Identity<Objects>, bool)>,
    inputs: Kept<String, Arc<Inputs>>,
    prepared: Kept<String, Option<Arc<PreparedLocals>>>,
    // Unlike components the same door variant may have several wall depths.
    // Keep successful evaluation only, before handing, offsets or placement.
    inserts: Kept<(u64, String), Arc<Vec<Piece>>>,
    voids: Kept<(u64, String), Arc<Voids>>,
    insert_marks: Kept<(u64, String), Marks>,
    /// What the symbols of a variant draw at a detail level, in the object's axes ([`Model::kept_marks`]).
    marks: Kept<(Option<Detail>, String), Marks>,
    /// The box a variant's forms are within, in the object's axes ([`Model::component_box`]).
    boxes: Kept<String, Option<[P3; 2]>>,
}

impl Book {
    /// Resolve only the scalar display settings this definition reads. A
    /// missing or ambiguous identity retains the object's own fallback.
    /// Current library values for a translated definition, including a candidate
    /// that has not yet been accepted into the project's object dictionary.
    pub fn view_seeds(&self, object: &ObjectDefinition) -> BTreeMap<String, Val> {
        use crate::object::{OpeningMarkers, ViewBinding};
        let mut seeds = BTreeMap::new();
        for (name, binding) in &object.view_bindings {
            let binding = match binding {
                ViewBinding::Library(field) => field,
                ViewBinding::Markers { plan, markers } => {
                    let selected = if *plan { self.plan } else { self.model };
                    let Some(set) = selected.and_then(|id| self.sets.get(&id)) else { continue };
                    let aperture = match markers {
                        OpeningMarkers::Door => set.construction.doors,
                        OpeningMarkers::Window => set.construction.windows,
                    };
                    seeds.insert(name.clone(), Val::Number(f64::from(aperture.shows_markers())));
                    continue;
                }
            };
            let selected = if binding.plan { self.plan } else { self.model };
            let Some(set) = selected.and_then(|id| self.sets.get(&id)) else { continue };
            let mut matching = set.libraries.iter().filter(|l| l.guid.eq_ignore_ascii_case(&binding.library));
            let Some(library) = matching.next() else { continue };
            if matching.next().is_some() || !library.revision.is_empty() && !library.revision.eq_ignore_ascii_case(&binding.revision) {
                continue;
            }
            let mut fields = library.fields.iter().filter(|f| f.name.eq_ignore_ascii_case(&binding.field));
            let Some(field) = fields.next() else { continue };
            if fields.next().is_some() || field.rows != 0 || field.columns != 0 || field.kind != binding.kind {
                continue;
            }
            let [value] = field.values.as_slice() else { continue };
            // The converted formula uses source scalar units. A project
            // length stored in mm supplies metres to that formula.
            let number = match field.kind.as_str() {
                "yesno" => value.as_bool().map(f64::from),
                "length" => value.as_f64().map(|mm| mm / 1000.),
                "number" | "angle" | "integer" => value.as_f64(),
                _ => None,
            };
            if let Some(value) = number.filter(|x| x.is_finite()) {
                seeds.insert(name.clone(), Val::Number(if binding.availability { 1. } else { value }));
            }
        }
        seeds
    }
}

impl Model {
    /// Apply a saved view to a drawing snapshot. Without an explicit set
    /// each script reads its own working window. Never change placements.
    pub fn with_model_options(&self, explicit: Option<crate::ids::Guid>) -> std::borrow::Cow<'_, Self> {
        self.render_options(explicit, self.model_options.model)
    }

    /// Resolve just the geometry used by a scene, cut face or section.
    /// The look already controls appearance. A view with the same physical
    /// parts and no dependent library objects can reuse the working indexes.
    pub fn with_geometry_options(&self, explicit: Option<crate::ids::Guid>) -> std::borrow::Cow<'_, Self> {
        self.with_model_options(self.geometry_options_id(explicit))
    }

    pub(crate) fn geometry_options_id(&self, explicit: Option<crate::ids::Guid>) -> Option<crate::ids::Guid> {
        let options = &self.model_options;
        let key = explicit?;
        if options.plan == explicit && options.model == explicit {
            return None;
        }
        let distinct = options.model_parts(explicit) != options.model_parts(None)
            || options.hides_shafts(explicit) != options.hides_shafts(options.model)
            || self.has_view_bindings();
        distinct.then_some(key)
    }

    fn has_view_bindings(&self) -> bool {
        if self.objects.is_empty() {
            return false;
        }
        let any = || self.objects.values().any(|o| !o.view_bindings.is_empty());
        let Ok(mut cache) = self.derived.values.lock() else { return any() };
        if let Some((objects, bound)) = &cache.bound
            && objects.is_of(&self.objects)
        {
            return *bound;
        }
        let bound = any();
        cache.bound = Some((self.objects.identity(), bound));
        bound
    }

    pub fn with_plan_options(&self, explicit: Option<crate::ids::Guid>) -> std::borrow::Cow<'_, Self> {
        self.render_options(explicit, self.model_options.plan)
    }

    fn render_options(&self, explicit: Option<crate::ids::Guid>, working: Option<crate::ids::Guid>) -> std::borrow::Cow<'_, Self> {
        let id = explicit.filter(|key| self.model_options.sets.contains_key(key));
        let hidden = self.model_options.hides_shafts(id.or(working));
        if self.derived.hide_shafts == hidden
            && id.is_none_or(|k| self.model_options.model == Some(k) && self.model_options.plan == Some(k))
        {
            return std::borrow::Cow::Borrowed(self);
        }
        let mut view = self.clone();
        if let Some(key) = id {
            view.model_options.model = Some(key);
            view.model_options.plan = Some(key);
        }
        // Only these two caches use exact per-definition view seeds in
        // every affected key. Host cuts, spatial lookups and drawings must
        // start afresh even when the element revisions stayed the same.
        view.derived = Derived {
            hide_shafts: hidden,
            values: Arc::clone(&self.derived.values),
            shapes: Arc::clone(&self.derived.shapes),
            ..Derived::default()
        };
        std::borrow::Cow::Owned(view)
    }

    /// Only resolved variant inputs, never a document or executable state.
    pub fn resolved_inputs(&self) -> BTreeMap<String, Arc<BTreeMap<String, Val>>> {
        self.derived
            .values
            .lock()
            .ok()
            .filter(|v| v.objects.as_ref().is_some_and(|id| id.is_of(&self.objects)))
            .map(|v| v.inputs.entries.iter().map(|(k, v)| (k.clone(), Arc::clone(v))).collect())
            .unwrap_or_default()
    }

    /// Seed the normal bounded memo table for exactly the same checked document.
    /// A library change drops the entire table through its allocation identity.
    pub fn seed_resolved_inputs(&self, inputs: BTreeMap<String, Arc<BTreeMap<String, Val>>>) {
        for (k, v) in inputs {
            let _ = self.derived.kept(&self.objects, |v| &mut v.inputs, k, input_weight, || Ok(v));
        }
    }

    pub(crate) fn opening_body(
        &self,
        o: &Opening,
        (depth, size): (f64, Size),
        make: impl FnOnce() -> Result<Vec<Piece>, String>,
    ) -> Result<Arc<Vec<Piece>>, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth, size) else { return make() };
        let weigh = |(_, text): &(_, String), p: &Arc<Vec<Piece>>| text.capacity() + crate::cut_bodies::bytes(p);
        self.derived.kept(&self.objects, |v| &mut v.inserts, key, weigh, make)
    }

    pub(crate) fn insert_symbols(
        &self,
        o: &Opening,
        (depth, size): (f64, Size),
        make: impl FnOnce() -> Result<Vec<Tagged>, String>,
    ) -> Result<Marks, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth, size) else { return make() };
        let weigh = |(_, text): &(_, String), marks: &Marks| text.capacity() + crate::component_geometry::marks_weight(marks);
        self.derived.kept(&self.objects, |v| &mut v.insert_marks, key, weigh, make)
    }

    pub(crate) fn insert_voids(
        &self,
        o: &Opening,
        (depth, size): (f64, Size),
        make: impl FnOnce() -> Result<Voids, String>,
    ) -> Result<Arc<Voids>, String> {
        let make = || make().map(Arc::new);
        let Some(key) = self.insert_key(o, depth, size) else { return make() };
        let weigh = |(_, text): &(_, String), cuts: &Arc<Voids>| {
            text.capacity() + cuts.iter().map(|t| std::mem::size_of_val(t) + t.capacity() * size_of::<[P3; 3]>()).sum::<usize>()
        };
        self.derived.kept(&self.objects, |v| &mut v.voids, key, weigh, make)
    }

    fn insert_key(&self, o: &Opening, depth: f64, size: Size) -> Option<(u64, String)> {
        let mut key = self.variant(o.object.as_deref()?, &o.type_name, &o.params)?;
        if let Some([width, height]) = size {
            key.push_str(&format!(" {width} {height}"));
        }
        Some((depth.to_bits(), key))
    }

    /// Resolved inputs shared by equal variants. Each placement still owns
    /// its transform, adaptive frames, paint and solid operations.
    pub fn component_values(&self, c: &Component) -> Result<Arc<BTreeMap<String, Val>>, String> {
        self.derived.variant_values(&self.objects, &self.model_options, &c.object, &c.type_name, &c.params, crate::object::DEFAULT_WALL)
    }

    /// The marks `make` works out of component `c`'s symbols at `detail`: what they are of is what its values are of, so they are
    /// kept as those are, for every view and every copy of the model.
    pub(crate) fn kept_marks(
        &self,
        c: &Component,
        detail: Option<Detail>,
        make: impl FnOnce() -> Result<Vec<Tagged>, String>,
    ) -> Result<Marks, String> {
        let make = || make().map(Arc::new);
        let Some(variant) = self.variant(&c.object, &c.type_name, &c.params) else { return make() };
        let weigh = |(_, text): &(_, String), marks: &Marks| text.capacity() + crate::component_geometry::marks_weight(marks);
        self.derived.kept(&self.objects, |v| &mut v.marks, (detail, variant), weigh, make)
    }

    /// The box the forms of a component of `object`, of type `type_name` with `params` of its own, are within, in its own axes
    /// ([`ObjectDefinition::conservative_bounds`]); none where that isn't known. Asked of each component a view may show: an
    /// imported table's took twelve milliseconds of its formulas each time.
    pub fn component_box(&self, object: &str, type_name: &str, params: &BTreeMap<String, serde_json::Value>) -> Option<[P3; 2]> {
        let definition = self.objects.get(object)?;
        let make = || {
            let values =
                self.derived.variant_values(&self.objects, &self.model_options, object, type_name, params, crate::object::DEFAULT_WALL)?;
            Ok(definition.conservative_bounds(&values))
        };
        let Some(variant) = self.variant(object, type_name, params) else { return make().ok().flatten() };
        self.derived.kept(&self.objects, |v| &mut v.boxes, variant, |text, _| text.capacity(), make).ok().flatten()
    }

    /// A component's object, type and those of its own values its object has, as text: what its values are of.
    fn variant(&self, object: &str, type_name: &str, params: &BTreeMap<String, serde_json::Value>) -> Option<String> {
        let definition = self.objects.get(object)?;
        let overrides = Model::object_overrides(definition, params);
        let seeds = self.model_options.view_seeds(definition);
        let base = (object, type_name, overrides);
        if seeds.is_empty() { serde_json::to_string(&base) } else { serde_json::to_string(&(base, seeds)) }.ok()
    }
}

impl Derived {
    pub(crate) fn opening_values(
        &self,
        objects: &Shared<Objects>,
        book: &Book,
        o: &Opening,
        (wall, size): (f64, Size),
    ) -> Result<Arc<Inputs>, String> {
        let name = o.object.as_ref().ok_or("missing opening object")?;
        self.seeded_values(objects, book, (name, &o.type_name, &o.params), wall, size)
    }

    fn variant_values(
        &self,
        objects: &Shared<Objects>,
        book: &Book,
        name: &str,
        variant: &str,
        params: &BTreeMap<String, serde_json::Value>,
        wall: f64,
    ) -> Result<Arc<Inputs>, String> {
        self.seeded_values(objects, book, (name, variant, params), wall, None)
    }

    fn seeded_values(
        &self,
        objects: &Shared<Objects>,
        book: &Book,
        (name, variant, params): (&str, &str, &BTreeMap<String, serde_json::Value>),
        wall: f64,
        size: Size,
    ) -> Result<Arc<Inputs>, String> {
        let object = objects.get(name).ok_or_else(|| format!("object `{name}` doesn't exist"))?;
        let mut seeds = book.view_seeds(object);
        if let Some([width, height]) = size {
            seeds.insert(crate::object::WIDTH.into(), Val::Number(width));
            seeds.insert(crate::object::HEIGHT.into(), Val::Number(height));
        }
        let make = || {
            // Different edits and wall depths can share syntax, never a
            // result. The enclosing object identity invalidates both.
            if object.locals.len() >= 64
                && let Some(syntax) = self.kept(
                    objects,
                    |v| &mut v.prepared,
                    name.to_owned(),
                    |key, entry| key.capacity() + entry.as_ref().map_or(0, |p| p.bytes()),
                    || Ok(object.prepare_locals(BUDGET / 2).map(Arc::new)),
                )?
            {
                return object.values_seeded_prepared(variant, params, wall, &seeds, &syntax).map(Arc::new);
            }
            object.values_seeded(variant, params, wall, &seeds).map(Arc::new)
        };
        // Only declared parameters reach resolve(). Include their exact
        // sorted overrides and compare keys, not just their hashes.
        let overrides = Model::object_overrides(object, params);
        let base = (name, variant, wall.to_bits(), overrides);
        let key = if seeds.is_empty() { serde_json::to_string(&base) } else { serde_json::to_string(&(base, &seeds)) };
        let Ok(key) = key else { return make() };
        self.kept(objects, |v| &mut v.inputs, key, input_weight, make)
    }

    /// What `make` works out of `key` and `objects`: kept in `slot` of the values, or made now and kept there.
    fn kept<K: Eq + Hash, V: Clone>(
        &self,
        objects: &Shared<Objects>,
        slot: impl Fn(&mut Values) -> &mut Kept<K, V>,
        key: K,
        weigh: impl Fn(&K, &V) -> usize,
        make: impl FnOnce() -> Result<V, String>,
    ) -> Result<V, String> {
        let current = |v: &Values| v.objects.as_ref().is_some_and(|id| id.is_of(objects));
        if let Ok(mut v) = self.values.lock()
            && current(&v)
            && let Some(kept) = slot(&mut v).entries.get(&key)
        {
            return Ok(kept.clone());
        }
        // Never hold the lock during formula evaluation or while cutting a
        // custom void for the reported opening area. Failures are not cached.
        let made = make()?;
        let bytes = 192 + weigh(&key, &made);
        if bytes <= BUDGET
            && let Ok(mut v) = self.values.lock()
        {
            if !current(&v) {
                *v = Values { objects: Some(objects.identity()), ..Values::default() };
            }
            let kept = slot(&mut v);
            // Another thread worked it out meanwhile: one copy of it is shared.
            if let Some(first) = kept.entries.get(&key) {
                return Ok(first.clone());
            }
            if kept.bytes + bytes > BUDGET {
                *kept = Kept::default();
            }
            kept.entries.insert(key, made.clone());
            kept.bytes += bytes;
        }
        Ok(made)
    }
}

fn input_weight(key: &String, made: &Arc<Inputs>) -> usize {
    key.capacity()
        + made
            .iter()
            .map(|(k, v)| {
                let text = if let Val::Text(s) = v { s.capacity() } else { 0 };
                128 + k.capacity() + text
            })
            .sum::<usize>()
}

#[test]
fn marker_visibility_is_scoped_to_the_view_and_the_opening_category() {
    use crate::ids::Guid;
    use crate::model_options::Combination;
    use serde_json::json;
    let mut definition = json!({
        "types":{"Base":{}},
        "parameters":[
            {"name":"DoorFlag","kind":"number","formula":"1"},
            {"name":"WindowFlag","kind":"number","formula":"1"}
        ],
        "view_bindings":{
            "DoorFlag":{"markers":"door","plan":true},
            "WindowFlag":{"markers":"window","plan":false}
        },
        "symbols":[{"line":[[0,0],[100,0]],"visible":"DoorFlag"}],
        "forms":[{"profile":[[0,0],[100,0],[100,100],[0,100]],"from":0,"to":100,"visible":"WindowFlag"}]
    });
    let object: ObjectDefinition = serde_json::from_value(definition.clone()).unwrap();
    object.check(&|_| true).unwrap();
    let mut m = Model::new("Marker settings");
    let (a, b) = (Guid::from_u128(1), Guid::from_u128(2));
    let mut plan = Combination { name: "Plan".into(), ..Default::default() };
    plan.construction.doors.markers = false;
    let mut model = Combination { name: "Model".into(), ..Default::default() };
    model.construction.windows.markers = false;
    m.model_options.sets.insert(a, plan);
    m.model_options.sets.insert(b, model);
    m.model_options.plan = Some(a);
    m.model_options.model = Some(b);
    m.objects.insert("Box".into(), object);
    let c: Component = serde_json::from_value(json!({"object":"Box","variant":"Base","level":m.guid(100000),"at":[0,0]})).unwrap();
    let view = |m: &Model| (m.component_marks(&c).len(), m.component_local_pieces(&c).len());
    assert_eq!(view(&m), (0, 0));
    assert_eq!(view(&m.with_model_options(Some(a))), (0, 1));
    assert_eq!(view(&m.with_model_options(Some(b))), (1, 0));
    assert_eq!(view(&m), (0, 0));
    let mut saved = Model::from_json(&m.to_json().unwrap()).unwrap();
    assert_eq!(view(&saved), (0, 0));
    saved.model_options.sets.get_mut(&a).unwrap().construction.doors.markers = true;
    assert_eq!(view(&saved), (1, 0));
    use crate::model_options::Showing;
    for showing in [Showing::Opening, Showing::Hidden, Showing::Full] {
        saved.model_options.sets.get_mut(&a).unwrap().construction.doors.showing = showing;
        assert_eq!(view(&saved), (usize::from(showing == Showing::Full), 0));
    }
    saved.model_options.model = None;
    assert_eq!(view(&saved), (1, 1));
    definition["parameters"][0]["formula"] = json!("2");
    assert!(serde_json::from_value::<ObjectDefinition>(definition.clone()).unwrap().check(&|_| true).is_err());
    definition["view_bindings"]["DoorFlag"]["markers"] = json!("unknown");
    assert!(serde_json::from_value::<ObjectDefinition>(definition).is_err());
}

#[test]
fn library_globals_change_a_saved_view_without_changing_the_placement_or_its_cached_neighbours() {
    use crate::ids::Guid;
    use crate::model_options::{Combination, Field, Library};
    use serde_json::json;
    let mut m = Model::new("Displays");
    let component: Component = serde_json::from_value(json!({
        "object":"Box", "variant":"Base", "level":m.guid(100000), "at":[0,0]
    }))
    .unwrap();
    let part: ObjectDefinition = serde_json::from_value(json!({
        "types":{"Base":{}},
        "parameters":[
            {"name":"InPlan","kind":"number","formula":"1"},
            {"name":"InModel","kind":"number","formula":"1"}
        ],
        "view_bindings":{
            "InPlan":{"library":"screen","field":"seen","plan":true,"kind":"yesno"},
            "InModel":{"library":"screen","field":"seen","plan":false,"kind":"yesno"}
        },
        "symbols":[{"line":[[0,0],[100,0]],"visible":"InPlan"}],
        "forms":[{"profile":[[0,0],[100,0],[100,100],[0,100]],"from":0,"to":100,"visible":"InModel"}]
    }))
    .unwrap();
    part.check(&|_| true).unwrap();
    let original = serde_json::to_value(&part).unwrap();
    m.objects.insert("Box".into(), serde_json::from_value(original.clone()).unwrap());
    let mut plain = component.clone();
    plain.object = "Plain".to_string();
    let mut independent = part;
    independent.view_bindings.clear();
    m.objects.insert(plain.object.clone(), independent);
    let visible = Guid::from_u128(1);
    let hidden = Guid::from_u128(2);
    for (id, value) in [(visible, true), (hidden, false)] {
        let field = Field {
            name: "Seen".into(),
            kind: "yesno".into(),
            hidden: false,
            rows: 0,
            columns: 0,
            values: vec![json!(value)],
            ..Field::default()
        };
        let library = Library { name: "Screen".into(), guid: "screen".into(), fields: vec![field], ..Library::default() };
        m.model_options.sets.insert(id, Combination { name: value.to_string(), libraries: vec![library], ..Combination::default() });
    }
    m.model_options.plan = Some(visible);
    m.model_options.model = Some(hidden);
    let view = |model: &Model| (model.component_marks(&component).len(), model.component_local_pieces(&component).len());
    assert_eq!(view(&m.with_model_options(None)), (1, 0));
    let mut unbound = m.clone();
    let dynamic = unbound.objects.remove("Box").unwrap();
    assert!(matches!(unbound.with_geometry_options(Some(visible)), std::borrow::Cow::Borrowed(_)));
    assert_eq!(unbound.with_model_options(Some(visible)).model_options.model, Some(visible));
    unbound.objects.insert("Box".into(), dynamic);
    assert_eq!(view(&unbound.with_geometry_options(Some(visible))), (1, 1));
    let _ = unbound.objects.remove("Box");
    assert!(matches!(unbound.with_geometry_options(Some(visible)), std::borrow::Cow::Borrowed(_)));
    unbound.model_options.sets.get_mut(&visible).unwrap().parts.stair.schematic = true;
    assert!(unbound.with_geometry_options(Some(visible)).model_options.model_parts(None).stair.schematic);
    unbound.model_options.sets.get_mut(&visible).unwrap().parts.stair.schematic = false;
    unbound.model_options.sets.get_mut(&visible).unwrap().construction.openings = crate::model_options::Showing::Hidden;
    assert!(unbound.with_geometry_options(Some(visible)).derived.hide_shafts);
    let key = m.shape_key(&component);
    let inputs = m.component_values(&plain).unwrap();
    let plain_key = m.shape_key(&plain);
    let body = crate::component_geometry::Built::body(&plain, &m, &plain_key).unwrap();
    // A view where the library panel was never saved uses the definition's
    // own defaults, even immediately after a view that overrides them.
    let defaults = Guid::from_u128(3);
    m.model_options.sets.insert(defaults, Combination { name: "Defaults".into(), ..Combination::default() });
    for (id, expected) in [(visible, (1, 1)), (defaults, (1, 1)), (hidden, (0, 0)), (defaults, (1, 1)), (visible, (1, 1))] {
        let saved = m.with_model_options(Some(id));
        assert_eq!(view(&saved), expected);
        assert!(Arc::ptr_eq(&inputs, &saved.component_values(&plain).unwrap()));
        assert_eq!(plain_key, saved.shape_key(&plain));
        let next = crate::component_geometry::Built::body(&plain, &saved, &plain_key).unwrap();
        assert!(Arc::ptr_eq(&body, &next));
        assert_eq!(view(&m), (1, 0));
    }
    // A settings edit and undo may share the object's cache, even when
    // both snapshots point at the same combination id.
    let mut changed = m.clone();
    changed.model_options.sets.get_mut(&hidden).unwrap().libraries[0].fields[0].values[0] = json!(true);
    assert_eq!(view(&changed), (1, 1));
    assert_ne!(key, changed.shape_key(&component));
    assert_eq!(view(&m), (1, 0));
    assert_eq!(original, serde_json::to_value(&m.objects["Box"]).unwrap());
    assert!(component.params.is_empty());
}

#[test]
fn library_globals_in_a_cutting_operator_refresh_the_same_target_between_views() {
    use crate::ids::Guid;
    use crate::model::Element;
    use crate::model_options::{Combination, Field, Library};
    use serde_json::json;

    let mut m = Model::new("Studio");
    let level = m.guid(100000);
    let insert: Component = serde_json::from_value(json!({"object":"Cutter","variant":"Base","level":level,"at":[0,0]})).unwrap();
    let cutter = serde_json::from_value(json!({
        "types":{"Base":{}},
        "parameters":[{"name":"Active","kind":"number","formula":"1"}],
        "view_bindings":{"Active":{"library":"tools","field":"active","plan":false,"kind":"yesno"}},
        "forms":[{"profile":[[0,0],[100,0],[100,100],[0,100]],"from":0,"to":100,"visible":"Active"}]
    }))
    .unwrap();
    let block = serde_json::from_value(json!({
        "types":{"Base":{}},
        "forms":[{"profile":[[25,10],[125,10],[125,90],[25,90]],"from":10,"to":90}]
    }))
    .unwrap();
    m.objects.insert("Cutter".into(), cutter);
    m.objects.insert("Block".into(), block);
    let id = m.insert(Element::Component(insert.clone()));
    let mut target = insert;
    target.object = "Block".into();
    target.solid_cuts = vec![m.guid(id)];
    let (active, inactive) = (Guid::from_u128(17), Guid::from_u128(23));
    for (key, value) in [(active, true), (inactive, false)] {
        let field = Field { name: "active".into(), kind: "yesno".into(), values: vec![json!(value)], ..Field::default() };
        let library = Library { guid: "tools".into(), fields: vec![field], ..Library::default() };
        m.model_options.sets.insert(key, Combination { libraries: vec![library], ..Combination::default() });
    }
    m.model_options.model = Some(inactive);
    let check = |model: &Model, x: f64| {
        let body = crate::component_geometry::Built::body(&target, model, &model.shape_key(&target)).unwrap();
        let extent = body.iter().flat_map(|p| p.tris.iter().flatten()).map(|pt| pt[0]).fold(f64::INFINITY, f64::min);
        assert!((extent - x).abs() < 1e-6, "left edge at {extent} instead of {x}");
    };
    check(&m, 25.);
    check(&m.with_model_options(Some(active)), 100.);
    check(&m, 25.);
    let before = m.clone();
    m.model_options.sets.get_mut(&inactive).unwrap().libraries[0].fields[0].values[0] = json!(true);
    check(&m, 100.);
    check(&before, 25.);
}

#[test]
fn prepared_locals_follow_the_definition_across_project_changes() {
    use serde_json::json;
    let objects = |plus: u32| {
        let locals: Vec<_> = (0..64)
            .map(|i| {
                json!({
                    "name": format!("Size{i}"),
                    "formula": format!("Width + {plus} + {i}")
                })
            })
            .collect();
        let f: ObjectDefinition = serde_json::from_value(json!({
            "types":{"Base":{}},
            "parameters":[{"name":"Width","value":200,"instance":true}],
            "locals": locals
        }))
        .unwrap();
        Shared::new(BTreeMap::from([("Unit".into(), f)]))
    };
    let derived = Derived::default();
    let value = |library: &Shared<Objects>, width: u32| {
        let changes = BTreeMap::from([("Width".into(), json!(width))]);
        let result = derived.variant_values(library, &Book::default(), "Unit", "Base", &changes, 200.).unwrap();
        let syntax = derived.values.lock().unwrap().prepared.entries["Unit"].clone().unwrap();
        (result["Size0"].clone(), syntax)
    };
    let a = objects(10);
    let b = objects(20);
    let (first, original) = value(&a, 200);
    let (second, changed) = value(&a, 250);
    assert_eq!(first, Val::Number(210.));
    assert_eq!(second, Val::Number(260.));
    assert!(Arc::ptr_eq(&original, &changed));
    let (next, new) = value(&b, 250);
    assert_eq!(next, Val::Number(270.));
    assert!(!Arc::ptr_eq(&original, &new));
    assert_eq!(value(&a, 250).0, second);
}
