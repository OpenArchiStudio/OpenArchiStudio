//! Parametric library browser. Edits are staged until OK. Instances use the project's
//! view overrides, so the plan pen and 3D colour never change the definition or its materials.
use super::*;
mod author;
pub(crate) mod controls;
mod import;
mod openings;
mod quick;
mod replace;
use openarchistudio_core::model::Component;
use openarchistudio_core::object::grips::dimension_source;
use openarchistudio_core::object::{
    Category, Control, InputRole, InputState, Kind, Mark, ObjectDefinition, Parameter as ObjectParameter, Piece,
};
use openarchistudio_core::project_layers::{PlanSymbol, Representation, Stories};
pub(crate) use openings::folder_row;
pub(crate) use quick::QuickAction;

/// Inputs a placement can change without rewriting its definition. A variant
/// supplies inherited defaults alongside the author's instance-only inputs.
pub(crate) fn editable_input(p: &ObjectParameter) -> bool {
    !p.reporting && p.formula.is_none() && p.kind != Kind::ObjectVariant
}

fn local_inputs(f: &ObjectDefinition, params: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
    f.parameters.iter().filter(|p| editable_input(p)).filter_map(|p| Some((p.name.clone(), params.get(&p.name)?.clone()))).collect()
}

/// Read and edit the same dimension, even when the author chose a different name.
/// Only unassigned parameters can supply a dimension by its project or English name.
pub(crate) fn dimension_parameter<'a>(f: &'a ObjectDefinition, model: &Model, field: &str) -> Option<&'a ObjectParameter> {
    nominal_dimension(f, model, field).map(|p| dimension_source(f, p))
}

pub(crate) use openarchistudio_core::object::grips::nominal_dimension;

/// Keep authored captions when present. Otherwise follow the dimension's
/// role, including parts whose author interchanged the names Width and Depth.
pub(crate) fn dimension_aliases(f: &ObjectDefinition, m: &Model) -> BTreeMap<String, &'static str> {
    let mut aliases = BTreeMap::new();
    let names = ["Width", "Height", "Depth"];
    for field in names {
        if let Some(p) = nominal_dimension(f, m, field) {
            let source = dimension_source(f, p);
            if source.name != p.name || names.iter().any(|name| p.name == *name || p.name == m.language.word(name)) {
                aliases.entry(source.name.clone()).or_insert(field);
            }
        }
    }
    aliases
}

#[derive(Default, Clone, Copy, PartialEq)]
struct Appearance {
    pen: Option<[u8; 3]>,
    surface: Option<[u8; 3]>,
}

#[derive(Default)]
pub(crate) struct Library {
    pub dialog: Option<Dialog>,
    import: Option<import::Panel>,
    sources: Option<import::Sources>,
    author: Option<author::Draft>,
    replacement: Option<replace::Panel>,
    pub offset: Option<f64>,
    mirror: bool,
    anchor: Option<usize>,
    defaults: BTreeMap<&'static str, Appearance>,
    inputs: BTreeMap<&'static str, PlacementInputs>,
    recent: Vec<String>,
}

struct PlacementInputs {
    object: String,
    variant: String,
    values: BTreeMap<String, Value>,
}

impl Library {
    pub(crate) fn settings_open(&self) -> bool {
        self.dialog.is_some() || self.replacement.is_some()
    }

    /// The values the next object of `category` is placed with, while it is this one.
    pub(crate) fn set_inputs(&mut self, category: &'static str, object: &str, variant: &str, values: BTreeMap<String, Value>) {
        self.inputs.insert(category, PlacementInputs { object: object.to_owned(), variant: variant.to_owned(), values });
    }

    fn inputs(&self, category: &str, key: &str, variant: &str) -> Option<&BTreeMap<String, Value>> {
        self.inputs.get(category).filter(|v| v.object == key && v.variant == variant).map(|v| &v.values)
    }
}

pub(crate) struct Dialog {
    category: &'static str,
    quick_size: bool,
    ids: Vec<Id>,
    layer: Option<u32>,
    object: String,
    variant: String,
    search: String,
    source_search: String,
    source_table: u8,
    mode: u8,
    orbit: f64,
    opening_lines: bool,
    list: bool,
    name_lang: crate::lang::Lang,
    labels: BTreeMap<String, BTreeMap<String, String>>,
    page: &'static str,
    input_page: Option<u32>,
    transoms: BTreeMap<String, f64>,
    angle: f64,
    mirror: bool,
    offset: Option<f64>,
    anchor: Option<usize>,
    plan: Option<Id>,
    view: Option<Id>,
    appearance: Appearance,
    original: Appearance,
    symbol: PlanSymbol,
    order: Option<u8>,
    error: Option<String>,
    edits: BTreeMap<String, Value>,
    // Move the centre in the same transaction when resizing from a jamb.
    opening_shift: f64,
    frame_offset: f64,
    /// A placed opening's own surround (`surround_ui`).
    surround: Option<String>,
    shared: bool,
    save_as: Option<String>,
    other_scope: BTreeMap<String, Value>,
    impact: Option<(usize, BTreeMap<String, usize>)>,
    folder: Option<&'static str>,
    thumbnails: BTreeMap<String, Vec<Piece>>,
    favorites: Option<BTreeSet<String>>,
    reading_favorites: Option<std::sync::mpsc::Receiver<Result<BTreeSet<String>, String>>>,
    link: bool,
    system: Option<(String, Arc<ObjectDefinition>)>,
    sill: Option<f64>,
    hand: bool,
    facing: bool,
}

impl BimApp {
    pub(crate) fn object_at(&self, m: &Model, object: String, type_name: String, level: Id, at: P2) -> Component {
        let options = &self.ac.objects;
        let regular = self.tool == Tool::Component;
        let params = if regular { options.inputs("component", &object, &type_name).cloned().unwrap_or_default() } else { BTreeMap::new() };
        let mut c = Component {
            solid_cuts: Vec::new(),
            at,
            level: m.guid(level),
            angle: self.component_angle,
            mirrored: regular && options.mirror,
            offset: if regular { options.offset.unwrap_or_default() } else { 0.0 },
            object,
            type_name,
            host: None,
            panel: None,
            tilt: None,
            adaptive: None,
            params,
        };
        if regular
            && let Some(i) = options.anchor
            && let Some(nodes) = openarchistudio_core::snap::object_nodes(&c, m.component_pieces(&c).into_iter().flat_map(|x| x.outline))
        {
            c.at = at + (at - nodes[i]);
        }
        c
    }

    pub(crate) fn object_defaults(&self, category: &str, p: &mut Value) {
        if let (Some(key), Some(variant)) = (p["object"].as_str(), p["variant"].as_str())
            && let Some(values) = self.ac.objects.inputs(category, key, variant)
            && !values.is_empty()
        {
            p["values"] = json!(values);
        }
        let Some(a) = self.ac.objects.defaults.get(category) else { return };
        if let Some(rgb) = a.pen {
            p["plan_pen"] = json!(rgb);
            if let Some(id) = self.plan_key() {
                p["plan_view"] = json!(id);
            }
        }
        if let Some(rgb) = a.surface {
            p["model_fill"] = json!(rgb);
            if let Some(id) = self.active_3d() {
                p["model_view"] = json!(id);
            }
        }
    }

    pub(crate) fn open_element_settings(&mut self) {
        if self.object_doc() {
            self.edit_type();
            return;
        }
        if self.edit_drawing() || self.open_stair_settings() {
            return;
        }
        if self.selection.is_empty()
            && let Sheet::Paper(id) = self.sheet
        {
            self.open_select_title_block(Some(id));
            return;
        }
        let m = &self.session.model;
        if self.selection.len() > 1
            && let Some(panel) = replace::Panel::open(m, &self.selection)
        {
            self.ac.objects.replacement = Some(panel);
            return;
        }
        let mut system = None;
        let mut sill = None;
        let mut frame_offset = 0.;
        let mut surround = None;
        let pick = match self.selection.as_slice() {
            [] => match self.tool {
                Tool::Component => self.placing().map(|(f, ty)| ("component", f, ty)),
                Tool::Door | Tool::Window => {
                    let cat = if self.tool == Tool::Door { "door" } else { "window" };
                    let (f, ty) = self.opening_pick(cat);
                    f.zip(ty).or_else(|| m.default_object(cat).map(|(f, n)| (f.to_owned(), n.to_owned()))).map(|(f, n)| (cat, f, n))
                }
                _ => None,
            },
            [id] => m.elements.get(*id).and_then(|e| match e {
                Element::Component(c) if c.adaptive.is_none() && c.host.is_none() => {
                    Some(("component", c.object.clone(), c.type_name.clone()))
                }
                Element::Door(o) | Element::Window(o) => match &o.object {
                    Some(f) => Some((e.category(), f.clone(), o.type_name.clone())),
                    None => {
                        // Legacy openings stay system types. Use the project's default geometry only for a schematic preview.
                        let (template, _) = m.default_object(e.category())?;
                        let mut f = m.objects.get(template)?.clone();
                        let types = if e.category() == "door" { &m.types.door } else { &m.types.window };
                        f.types = types
                            .iter()
                            .map(|(name, kind)| {
                                let mut fields =
                                    BTreeMap::from([("Width".to_string(), json!(kind.width)), ("Height".to_string(), json!(kind.height))]);
                                if e.category() == "window" {
                                    fields.insert("Sill Height".to_string(), json!(kind.sill));
                                }
                                (name.clone(), fields)
                            })
                            .collect();
                        system = Some((o.type_name.clone(), Arc::new(f)));
                        Some((e.category(), String::new(), o.type_name.clone()))
                    }
                },
                _ => None,
            }),
            _ => None,
        };
        let Some((category, object, ty)) = pick.filter(|(_, f, _)| {
            system.is_some() || m.objects.get(f).is_some_and(|x| !x.is_annotation() && !x.is_paper() && x.adaptive.is_none())
        }) else {
            if self.type_subject().is_some() {
                self.edit_type();
            } else {
                self.show_palette(dock::Palette::Properties, true);
                self.docking.activate(dock::Palette::Properties);
            }
            return;
        };
        let state = &self.ac.objects;
        let (mut angle, mut mirror, mut offset) = (self.component_angle, state.mirror, state.offset);
        let mut plan = self.plan_key();
        let view = self.active_3d();
        let mut appearance = state.defaults.get(category).copied().unwrap_or_default();
        let (mut hand, mut facing) = (false, false);
        if let Some(&id) = self.selection.first() {
            if let Some(Element::Component(c)) = m.elements.get(id) {
                (angle, mirror, offset) = (c.angle, c.mirrored, Some(c.offset));
                plan = plan.or_else(|| m.elements.id(c.level));
            } else if let Some(Element::Door(o) | Element::Window(o)) = m.elements.get(id) {
                (hand, facing) = (o.flip_hand, o.flip_facing);
                sill = Some(o.sill);
                frame_offset = o.frame_offset;
                surround = o.surround.clone();
                plan = plan.or_else(|| m.wall(o.host).and_then(|w| m.elements.id(w.level)));
            }
            let over = |v: Id| self.graphics_for(v).elements.get(&m.guid(id)).cloned().unwrap_or_default();
            appearance.pen = plan.and_then(|v| over(v).projection.color);
            appearance.surface = view.and_then(|v| over(v).projection.fill);
        }
        let edits = match self.selection.first().and_then(|id| m.elements.get(*id)) {
            Some(e) => m.objects.get(&object).zip(e.params()).map(|(f, p)| local_inputs(f, p)).unwrap_or_default(),
            None => state.inputs(category, &object, &ty).cloned().unwrap_or_default(),
        };
        self.ac.objects.dialog = Some(Dialog {
            quick_size: false,
            ids: self.selection.clone(),
            layer: self.selection.first().map(|id| m.project_layer(*id)).or_else(|| self.tool_layer()),
            category,
            object,
            variant: ty,
            angle,
            mirror,
            offset,
            anchor: state.anchor,
            appearance,
            original: appearance,
            symbol: self.selection.first().and_then(|id| m.plan_symbol(*id)).cloned().unwrap_or_default(),
            order: self.selection.first().and_then(|id| m.project_layers.display_order.get(&m.guid(*id)).copied()),
            plan,
            view,
            // Keep plan anchors available for placement. Inspect an existing
            // object in 3D, even when its settings were opened on a floor plan.
            mode: if self.sheet == Sheet::View3D
                || category == "window"
                || category == "door"
                || (category == "component" && !self.selection.is_empty() && self.shortcuts.profile == crate::shortcuts::Profile::Archicad)
            {
                2
            } else {
                0
            },
            orbit: 0.,
            list: false,
            name_lang: crate::lang::get(),
            labels: Default::default(),
            page: "",
            input_page: None,
            transoms: Default::default(),
            opening_lines: true,
            search: String::new(),
            source_search: String::new(),
            source_table: 0,
            error: None,
            edits,
            opening_shift: 0.,
            frame_offset,
            surround,
            shared: false,
            save_as: None,
            other_scope: BTreeMap::new(),
            impact: None,
            folder: None,
            thumbnails: BTreeMap::new(),
            favorites: None,
            reading_favorites: None,
            link: false,
            system,
            sill,
            hand,
            facing,
        });
    }

    /// Use the same placement overrides, validation and undo transaction as Ctrl+T.
    pub(crate) fn resize_in_box(&mut self, field: &str, size: f64, shift: f64) {
        if size <= 0. || self.ac.objects.dialog.is_some() {
            return;
        }
        self.open_element_settings();
        let Some(mut d) = self.ac.objects.dialog.take() else { return };
        let m = &self.session.model;
        let key = if d.system.is_some() {
            Some(field.to_owned())
        } else {
            m.objects
                .get(&d.object)
                .and_then(|f| {
                    let p = dimension_parameter(f, m, field)?;
                    let states = f.input_states_in(&d.variant, &d.edits, d.wall_depth(m));
                    (editable_input(p) && states.get(&p.name).is_none_or(|s| s.listed() && !s.locked)).then_some(p)
                })
                .map(|p| p.name.clone())
        };
        if let Some(key) = key {
            d.edits.insert(key, json!(size));
            d.opening_shift = shift;
            match self.accept_object(&d) {
                Ok(()) => return,
                Err(err) => {
                    d.error = Some(err);
                    d.opening_shift = 0.;
                }
            }
        }
        self.ac.objects.dialog = Some(d);
    }

    fn accept_object(&mut self, d: &Dialog) -> Result<(), String> {
        if self.selection != d.ids {
            return Err(t(msg!("The selection changed. Open settings again.")).to_owned());
        }
        let system = d.system_definition();
        let f = system.as_deref().or_else(|| self.session.model.objects.get(&d.object)).ok_or_else(|| t("Object").to_owned())?;
        let original = f.types.get(&d.variant).ok_or_else(|| t("Type").to_owned())?;
        let mut ty = d.variant.clone();
        let mut changes = Vec::new();
        for (key, labels) in &d.labels {
            if !labels.is_empty() {
                changes.push(("object", json!({"name":key,"names":labels})));
            }
        }
        if system.is_none() {
            let current = d.ids.first().and_then(|id| self.session.model.elements.get(*id));
            let replace = current.is_some_and(|e| e.object_ref() != Some((d.object.as_str(), d.variant.as_str())));
            let mut values = d.edits.clone();
            let mut individual = BTreeMap::new();
            if !d.shared {
                // Send only changed fields on an existing placement. An absent
                // draft entry removes a local value, including instance-only ones.
                let old = current.filter(|e| e.object_ref().is_some_and(|(key, _)| key == d.object)).and_then(Element::params);
                for p in f.parameters.iter().filter(|p| editable_input(p)) {
                    if p.instance || (!replace && d.save_as.is_none()) {
                        let before = old.and_then(|map| map.get(&p.name));
                        if before == d.edits.get(&p.name) {
                            values.remove(&p.name);
                        } else if before.is_some() && !d.edits.contains_key(&p.name) {
                            values.insert(p.name.clone(), Value::Null);
                        }
                    }
                    // A saved variant must never acquire instance-only data.
                    if p.instance
                        && d.save_as.is_some()
                        && let Some(v) = values.remove(&p.name)
                    {
                        individual.insert(p.name.clone(), v);
                    }
                }
            }
            if replace || d.save_as.is_some() || ((current.is_some() || d.shared) && !values.is_empty()) {
                let mut edit =
                    json!({"object":d.object, "variant":d.variant, "values":values, "shared":d.shared,"reset":d.save_as.is_some()});
                if let Some(id) = d.ids.first() {
                    edit["id"] = json!(id);
                }
                if let Some(name) = &d.save_as {
                    ty = name.trim().to_owned();
                    edit["save_as"] = json!(ty);
                }
                changes.push(("object_edit", edit));
                if let Some(id) = d.ids.first()
                    && !individual.is_empty()
                {
                    changes.push(("object_edit", json!({"id":id, "values":individual})));
                }
            }
        } else if !d.edits.is_empty() {
            let mut values = original.clone();
            values.extend(d.edits.clone());
            if values != *original {
                if !d.shared {
                    let mut n = 2;
                    let base = d
                        .variant
                        .rsplit_once(" · ")
                        .filter(|(_, s)| s.parse::<usize>().is_ok())
                        .map_or(d.variant.as_str(), |(base, _)| base);
                    loop {
                        ty = format!("{base} · {n}");
                        if !f.types.contains_key(&ty) {
                            break;
                        }
                        n += 1;
                    }
                }
                {
                    let m = &self.session.model;
                    let types = if d.category == "door" { &m.types.door } else { &m.types.window };
                    let mut definition = *types.get(&d.variant).ok_or_else(|| t("Type").to_owned())?;
                    for (name, value) in &d.edits {
                        let v = value.as_f64().ok_or_else(|| name.clone())?;
                        match name.as_str() {
                            "Width" => definition.width = v,
                            "Height" => definition.height = v,
                            "Sill Height" => definition.sill = v,
                            _ => return Err(name.clone()),
                        }
                    }
                    let mut p = json!({"name":ty,"category":d.category,"width":definition.width,"height":definition.height});
                    if d.category == "window" {
                        p["sill"] = json!(definition.sill);
                    }
                    if let Some(op) = definition.operation {
                        p["operation"] = json!(op);
                    }
                    changes.push(("type", p));
                    if !d.shared {
                        changes.push(("type_parameter", json!({"category":d.category,"type":d.variant,"copy_to":ty})));
                    }
                }
            }
        }
        if let Some(&id) = d.ids.first() {
            let Some(e) = self.session.model.elements.get(id) else { return Err(t("Object").to_owned()) };
            let mut params = json!({"id":id});
            let m = &self.session.model;
            let mut rules = json!({"ids":d.ids});
            if d.symbol != m.plan_symbol(id).cloned().unwrap_or_default() {
                rules["symbol"] = json!(d.symbol);
            }
            if d.order != m.project_layers.display_order.get(&m.guid(id)).copied() {
                rules["display_order"] = json!(d.order);
            }
            if rules.get("symbol").is_some() || rules.get("display_order").is_some() {
                changes.push(("layers", rules));
            }
            if d.category == "component" {
                self.push_layer_change(id, d.layer, &mut changes);
            }
            if system.is_some() && matches!(e,Element::Door(o)|Element::Window(o) if o.type_name!=ty) {
                params["type"] = json!(ty);
            }
            if let Element::Component(c) = e {
                if c.angle != d.angle {
                    params["angle"] = json!(d.angle);
                }
                if c.mirrored != d.mirror {
                    params["mirrored"] = json!(d.mirror);
                }
                if let Some(offset) = d.offset.filter(|&o| o != c.offset) {
                    params["offset"] = json!(offset);
                }
            } else if let Element::Door(o) | Element::Window(o) = e {
                if d.opening_shift != 0. {
                    params["offset"] = json!(o.offset + d.opening_shift);
                }
                if d.frame_offset != o.frame_offset {
                    params["frame_offset"] = json!(d.frame_offset);
                }
                if d.surround != o.surround {
                    params["surround"] = json!(d.surround);
                }
                if let Some(z) = d.sill.filter(|s| *s != o.sill) {
                    params["sill"] = json!(z);
                }
                if o.flip_hand != d.hand {
                    params["flip_hand"] = json!(d.hand);
                }
                if o.flip_facing != d.facing {
                    params["flip_facing"] = json!(d.facing);
                }
            }
            if params.as_object().is_some_and(|o| o.len() > 1) {
                changes.push(("modify", params));
            }
            if let Some(plan) = d.plan
                && d.appearance.pen != d.original.pen
            {
                let rgb = d.appearance.pen;
                changes
                    .push(("graphics", json!({"view":plan,"elements":{id.to_string():{"projection":{"color":rgb},"cut":{"color":rgb}}}})));
            }
            if d.appearance.surface != d.original.surface {
                let v = d.view.map_or_else(|| json!("{3D}"), |id| json!(id));
                changes.push(("graphics", json!({"view":v,"elements":{id.to_string():{"projection":{"fill":d.appearance.surface}}}})));
            }
            if !changes.is_empty() {
                self.exec_batch(t("Object Settings"), &changes)?;
            }
        } else {
            let defaults = if d.save_as.is_some() {
                f.parameters.iter().filter(|p| p.instance).filter_map(|p| Some((p.name.clone(), d.edits.get(&p.name)?.clone()))).collect()
            } else {
                d.edits.clone()
            };
            if !changes.is_empty() {
                self.exec_batch(t("Object Settings"), &changes)?;
            }
            if system.is_none() && !d.shared && !defaults.is_empty() {
                self.ac
                    .objects
                    .inputs
                    .insert(d.category, PlacementInputs { object: d.object.clone(), variant: ty.clone(), values: defaults });
            } else {
                self.ac.objects.inputs.remove(d.category);
            }
            if d.category == "component" {
                self.set_tool_layer(d.layer);
                self.component = Some((d.object.clone(), ty));
                self.component_angle = d.angle;
                self.ac.objects.anchor = d.anchor;
                self.ac.objects.mirror = d.mirror;
                self.ac.objects.offset = d.offset;
            } else {
                self.opening_objects.insert(d.category, d.object.clone());
                self.types.insert(d.category, ty);
            }
            self.ac.objects.defaults.insert(d.category, d.appearance);
        }
        self.keep_visible_selection();
        Ok(())
    }

    pub(crate) fn object_settings_window(&mut self, ctx: &Context) {
        if let Some(panel) = self.ac.objects.replacement.take() {
            self.replace_objects(ctx, panel);
            return;
        }
        if let Some(sources) = self.ac.objects.sources.take() {
            self.source_list(ctx, sources);
            return;
        }
        if let Some(draft) = self.ac.objects.author.take() {
            self.author_object(ctx, draft);
            return;
        }
        if let Some(panel) = self.ac.objects.import.take() {
            self.library_import(ctx, panel);
            return;
        }
        let Some(mut d) = self.ac.objects.dialog.take() else { return };
        if d.quick_size {
            self.quick_size_window(ctx, d);
            return;
        }
        let m = Arc::clone(&self.session.model);
        let (mut ok, mut cancel, mut valid) = (false, false, false);
        let title = format!(
            "{} · {}",
            t(match d.category {
                "door" => msg!("Door Settings"),
                "window" => msg!("Window Settings"),
                _ => msg!("Object Settings"),
            }),
            t(if d.ids.is_empty() { "Default Settings" } else { "Selection Settings" })
        );
        let r = popup::Modal::new(UiId::new("ac-object"), title).width(914.).min_height(550.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(331.);
                        if ui.add_sized([331., 24.], egui::Button::new(t(msg!("Starter Library")))).clicked() {
                            self.starter_library();
                        }
                        if self.session.object_reader.is_some() {
                            ui.horizontal(|ui| {
                                ui.strong(t(msg!("Import")));
                                if ui.button(t(msg!("Files"))).clicked() {
                                    self.choose_library(ctx, false);
                                }
                                if ui.button(t(msg!("Folder"))).clicked() {
                                    self.choose_library(ctx, true);
                                }
                                if ui
                                    .add_enabled(m.objects.contains_key(&d.object), egui::Button::new(t(msg!("Export"))))
                                    .on_hover_text(t(msg!("Save object with materials")))
                                    .clicked()
                                {
                                    self.export_library(ctx, &d.object);
                                }
                            });
                        }
                        ui.horizontal(|ui| {
                            if ui.button(t(msg!("Create object…"))).clicked() {
                                self.ac.objects.author = author::Draft::new(&m, &d);
                            }
                            if let Some(discover) = self.session.object_sources
                                && ui.button("Archicad…").on_hover_text(t(msg!("Find Libraries"))).clicked()
                            {
                                self.ac.objects.sources = Some(import::Sources::new(discover));
                            }
                        });
                        ok |= browser(ui, &m, &mut d, &self.ac.objects.recent, self.favorites_path.as_ref());
                    });
                    controls::divider(ui, 606.);
                    ui.vertical(|ui| {
                        ui.set_width(536.);
                        let system = d.system_definition();
                        let Some(f) = system.as_deref().or_else(|| m.objects.get(&d.object)) else { return };
                        ui.horizontal(|ui| {
                            let label = if system.is_some() { t(msg!("System type · schematic preview")) } else { alias(f, &d.object) };
                            let (r, tip) = ui.allocate_exact_size(vec2(324., 23.), Sense::hover());
                            ui.painter_at(r).text(
                                r.left_center() + vec2(2., 0.),
                                Align2::LEFT_CENTER,
                                label,
                                egui::FontId::proportional(14.),
                                pal().text,
                            );
                            tip.on_hover_text(label);

                            let old = d.variant.clone();
                            crate::dropdown::field(ui, "object-type").selected_text(&d.variant).show_ui(ui, |ui| {
                                for ty in f.types.keys() {
                                    ui.selectable_value(&mut d.variant, ty.clone(), ty);
                                }
                            });
                            if old != d.variant {
                                d.reset_type(&m);
                            }
                        });
                        let instance = d.ids.first().and_then(|id| m.elements.get(*id));
                        let wall = d.wall_depth(&m);
                        let mut params = instance
                            .filter(|e| e.object_ref().is_some_and(|(name, _)| name == d.object))
                            .and_then(|e| e.params())
                            .cloned()
                            .unwrap_or_default();
                        // The staged draft includes local inputs. An old override must
                        // never hide a reset, another variant or a new shared value.
                        for p in f.parameters.iter().filter(|p| editable_input(p) && (!p.instance || !d.shared)) {
                            params.remove(&p.name);
                        }
                        let states = f.input_states_in(&d.variant, &d.edits, wall);
                        let mut geometry_error = None;
                        section(ui, msg!("Preview and Positioning"), true, |ui| {
                            ui.horizontal_top(|ui| {
                                ui.vertical(|ui| {
                                    ui.set_width(241.);
                                    if d.category == "component" {
                                        ui.horizontal(|ui| {
                                            ui.add_sized([108., 21.], egui::Label::new(t("Offset")));
                                            let mut z = d.offset.unwrap_or(f.default_elevation);
                                            if ui.add(egui::DragValue::new(&mut z).speed(1.).suffix(" mm")).changed() {
                                                d.offset = Some(z);
                                            }
                                        });
                                    }
                                    parameter_rows(ui, &m, f, &mut d, &states, true);
                                    if let Some(Element::Door(o) | Element::Window(o)) = instance {
                                        opening_position(ui, f, &mut d, o.offset, wall);
                                        crate::surround_ui::choice(ui, &m, &mut d.surround);
                                    }
                                    if f.category.hosted() && !d.object.is_empty() {
                                        opening_measurements(ui, &m, f, &d);
                                        if openings::swings(f) {
                                            ui.checkbox(&mut d.opening_lines, t(msg!("Opening lines")));
                                        }
                                    }
                                    if d.category == "component" && d.ids.is_empty() && d.mode == 0 {
                                        ui.separator();
                                        ui.weak(t(msg!("Insertion point")));
                                        if ui.selectable_label(d.anchor.is_none(), t(msg!("Original origin"))).clicked() {
                                            d.anchor = None;
                                        }
                                        ui.small(t(msg!("Click a cross on the plan symbol")));
                                    }
                                });
                                ui.add_space(6.);
                                ui.vertical(|ui| {
                                    ui.set_width(25.);
                                    openings::preview_modes(ui, &mut d.mode);
                                });
                                ui.vertical(|ui| {
                                    ui.set_width(218.);
                                    let mut edits = d.edits.clone();
                                    if d.mode == 0 && f.category.hosted() {
                                        for name in ["Model Opening Angle", "Left Sash Angle", "Right Sash Angle"] {
                                            let key = m.language.word(name);
                                            if f.parameters.iter().any(|p| p.name == key) {
                                                edits.insert(key.to_owned(), json!(0.));
                                            }
                                        }
                                    }
                                    let mut changed;
                                    let draft = if edits.is_empty() {
                                        f
                                    } else if f.allows_overrides() {
                                        params.extend(edits);
                                        if !d.shared
                                            && d.save_as.is_none()
                                            && let Some(e @ (Element::Door(o) | Element::Window(o))) = instance
                                            && e.object_ref() == Some((&d.object, &d.variant))
                                        {
                                            m.fit_opening_inputs(o, &mut params, |name| d.edits.get(name) != o.params.get(name));
                                        }
                                        f
                                    } else {
                                        changed = f.clone();
                                        if let Some(set) = changed.types.get_mut(&d.variant) {
                                            set.extend(edits);
                                        }
                                        &changed
                                    };
                                    let geometry =
                                        draft.values_in(&d.variant, &params, wall).and_then(|v| Ok((draft.pieces(&v)?, draft.marks(&v)?)));
                                    match geometry {
                                        Ok((pieces, marks)) => {
                                            if d.mode != 0 && !marks.is_empty() && pieces.iter().all(|p| p.tris.is_empty()) {
                                                d.mode = 0;
                                            }
                                            let a = Preview {
                                                swings: openings::swing_lines(&m, f, &d),
                                                model: d.mode != 0,
                                                front: matches!(d.mode, 1 | 3),
                                                angle: (if d.category == "component" { d.angle } else { 0. })
                                                    + match d.mode {
                                                        0 | 2 => d.orbit,
                                                        3 => 90.,
                                                        _ => 0.,
                                                    },
                                                mirror: if d.category == "component" { d.mirror } else { d.facing },
                                                hand: d.hand,
                                                appearance: d.appearance,
                                            };
                                            let pick =
                                                (d.mode == 0 && d.ids.is_empty() && d.category == "component").then_some(&mut d.anchor);
                                            // Clicking an insertion cross still sets the anchor.
                                            // Turning a preview never rotates the placed element.
                                            let can_turn = pick.is_none() && matches!(d.mode, 0 | 2);
                                            let area = ui.scope(|ui| {
                                                preview(ui, &m, &a, &pieces, &marks, if f.category.hosted() { 208. } else { 181. }, pick)
                                            });
                                            if can_turn
                                                && area
                                                    .response
                                                    .interact(Sense::click())
                                                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                                                    .on_hover_text(t(msg!("Rotate preview")))
                                                    .clicked()
                                            {
                                                let angle = if ui.input(|i| i.modifiers.shift) { -90. } else { 90. };
                                                d.orbit = (d.orbit + angle).rem_euclid(360.);
                                            }
                                            if d.mode == 2 {
                                                ui.horizontal(|ui| {
                                                    ui.spacing_mut().item_spacing.x = 3.;
                                                    if controls::tool(ui, Icon::Rotate, msg!("Rotate preview"), false) {
                                                        d.orbit = (d.orbit + 90.).rem_euclid(360.);
                                                    }
                                                    ui.add(egui::DragValue::new(&mut d.orbit).speed(1.).suffix("°"))
                                                        .on_hover_text(t(msg!("Preview angle")));
                                                    if controls::tool(ui, Icon::ResetShape, msg!("Reset preview"), false) {
                                                        d.orbit = 0.;
                                                    }
                                                    ui.weak(t(msg!("Preview")));
                                                });
                                            }
                                        }
                                        Err(e) => {
                                            geometry_error = Some(e);
                                            ui.allocate_space(vec2(225., 180.));
                                        }
                                    }
                                    if d.category == "component" {
                                        ui.horizontal(|ui| {
                                            ui.label(t("Angle"));
                                            ui.add(egui::DragValue::new(&mut d.angle).speed(1.).suffix("°"));
                                            ui.checkbox(&mut d.mirror, t(msg!("Mirror object")));
                                        });
                                    } else if !d.ids.is_empty() {
                                        ui.horizontal(|ui| {
                                            let flips = m.door_flips((!d.object.is_empty()).then_some(d.object.as_str()), &d.variant);
                                            if d.category == "door" && flips.hand {
                                                ui.checkbox(&mut d.hand, t(msg!("Swap hinges")));
                                            } else if d.category == "window" {
                                                ui.checkbox(&mut d.hand, t("Mirror"));
                                            }
                                            if d.category == "window" || flips.facing {
                                                ui.checkbox(&mut d.facing, t(msg!("Reverse facing")));
                                            }
                                        });
                                    }
                                });
                            });
                        });
                        let label = match d.category {
                            "door" => msg!("Door and opening settings"),
                            "window" => msg!("Window and opening settings"),
                            _ => msg!("Object Parameters"),
                        };
                        section(ui, label, true, |ui| {
                            opening_controls(ui, &m, f, &mut d);
                            if !d.object.is_empty() && m.objects.get(&d.object).is_none_or(|active| !std::ptr::eq(f, active)) {
                                return;
                            }
                            ScrollArea::vertical()
                                .id_salt(("object-params", &d.object, d.page))
                                .max_height(171.)
                                .auto_shrink([false, true])
                                .show(ui, |ui| {
                                    if matches!(d.page, SHAPE | TRIM_IN | TRIM_OUT)
                                        && f.parameters.iter().any(|p| p.name == m.language.word("Top Transom Height"))
                                    {
                                        ui.horizontal_top(|ui| {
                                            ui.vertical(|ui| {
                                                ui.set_width(315.);
                                                if d.page == SHAPE {
                                                    openings::shape(ui, &m, f, &mut d);
                                                }
                                                parameter_rows(ui, &m, f, &mut d, &states, false);
                                            });
                                            openings::diagram(ui, &m, f, &d);
                                        });
                                    } else {
                                        parameter_rows(ui, &m, f, &mut d, &states, false);
                                    }
                                });
                            d.edit_scope(ui, &m);
                        });
                        section(ui, msg!("Floor plan and section"), false, |ui| {
                            plan_settings(ui, &m, &mut d);
                            ui.add_enabled_ui(d.plan.is_some() || d.ids.is_empty(), |ui| {
                                colour_option(ui, t(msg!("Plan pen")), &mut d.appearance.pen, [30, 60, 90]);
                            });
                        });
                        section(ui, msg!("Model · 3D"), false, |ui| {
                            colour_option(ui, t(msg!("Surface override")), &mut d.appearance.surface, [184, 143, 93]);
                        });
                        source_parameters(ui, &m, &mut d);
                        section(ui, msg!("Classification and properties"), false, |ui| {
                            ui.label(format!("{} · {}", t(folder(f.category)), d.variant));
                            object_names(ui, &mut d, f);
                            if let Some(id) = d.ids.first() {
                                ui.monospace(format!("ID {id}"));
                            }
                        });
                        if f.category.hosted()
                            && !d.object.is_empty()
                            && let Some(set) = f.types.get(&d.variant)
                        {
                            let value = |name: &str| {
                                let field = dimension_parameter(f, &m, name)
                                    .or_else(|| f.parameters.iter().find(|p| p.name == name || p.name == m.language.word(name)))
                                    .filter(|p| editable_input(p))?;
                                d.edits.get(&field.name).or_else(|| set.get(&field.name)).unwrap_or(&field.value).as_f64()
                            };
                            if !d.shared
                                && let Some(&id) = d.ids.first()
                                && let Some(w) = value("Width")
                                && let Some((available, other)) = m.opening_limit(id, d.opening_shift, d.sill, value("Height"))
                                && w > available + 0.001
                            {
                                let why = format!("{} {other}", t(msg!("Conflicts with opening")));
                                geometry_error = Some(format!("{why} · {} {available:.1} {}", t(msg!("Available width")), t("mm")));
                            }
                            if let (Some(h), Some(w), Some(b), Some(top)) =
                                (value("Height"), value("Width"), value("Frame Width"), value("Top Transom Height"))
                            {
                                let bottom = value("Bottom Transom Height").unwrap_or_default();
                                let clear = h - b * (if d.category == "door" { 1. } else { 2. }) - top - bottom;
                                if b <= 0. || w <= 2. * b || clear <= 0. || [top, bottom].iter().any(|&v| v != 0. && v <= b) {
                                    geometry_error = Some(
                                        t(msg!("Transom height must exceed the frame width and leave space for the leaves.")).to_string(),
                                    );
                                }
                            }
                        }
                        valid = geometry_error.is_none();
                        if let Some(err) = geometry_error.as_ref().or(d.error.as_ref()) {
                            ui.colored_label(pal().error, err);
                        }
                    });
                });
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ok |= ui.add_enabled(valid, egui::Button::new(t("OK")).min_size(vec2(90., 24.))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    if ui.button(t(msg!("Restore original colours"))).clicked() {
                        d.appearance = Appearance::default();
                    }
                    if d.category == "component" {
                        self.layer_field(ui, &mut d.layer, d.ids.is_empty());
                        ui.label(t(msg!("Layer")));
                    } else {
                        if let Some(key) = d.layer
                            && let Some(layer) = m.project_layers.catalogue.layers.get(&key)
                        {
                            ui.label(t(&layer.name));
                        }
                        ui.weak(t(msg!("Layer of host wall")));
                    }
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if ok && valid {
            match self.accept_object(&d) {
                Ok(()) => {
                    if let Some(f) = m.objects.get(&d.object) {
                        let key = browser_key(&d.object, f);
                        let recent = &mut self.ac.objects.recent;
                        recent.retain(|entry| entry != key);
                        recent.insert(0, key.to_owned());
                        recent.truncate(20);
                    }
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.ac.objects.dialog = Some(d);
    }
}

impl Dialog {
    fn wall_depth(&self, m: &Model) -> f64 {
        self.ids
            .first()
            .and_then(|id| m.elements.get(*id))
            .and_then(|e| match e {
                Element::Window(o) | Element::Door(o) => m.wall(o.host).map(|w| m.opening_depth_at(w, o.offset)),
                _ => None,
            })
            .unwrap_or(openarchistudio_core::object::DEFAULT_WALL)
    }

    fn system_definition(&self) -> Option<Arc<ObjectDefinition>> {
        if self.object.is_empty() { self.system.as_ref().map(|(_, f)| Arc::clone(f)) } else { None }
    }

    fn reset_type(&mut self, model: &Model) {
        self.edits.clear();
        if let Some(e) = self.ids.first().and_then(|id| model.elements.get(*id))
            && e.object_ref().is_some_and(|(key, _)| key == self.object)
            && let Some(f) = model.objects.get(&self.object)
            && let Some(params) = e.params()
        {
            for p in f.parameters.iter().filter(|p| p.instance && editable_input(p)) {
                if let Some(value) = params.get(&p.name) {
                    self.edits.insert(p.name.clone(), value.clone());
                }
            }
        }
        self.transoms.clear();
        self.page = "";
        self.input_page = None;
        self.shared = false;
        self.other_scope.clear();
        self.impact = None;
        self.save_as = None;
        self.error = None;
    }

    fn edit_scope(&mut self, ui: &mut Ui, model: &Model) {
        ui.horizontal_wrapped(|ui| {
            let was_shared = self.shared;
            if self.object.is_empty() {
                ui.checkbox(&mut self.shared, t(msg!("Edit shared type")));
            } else {
                let one = if self.ids.is_empty() { msg!("Next objects") } else { msg!("This object") };
                if ui.selectable_label(!self.shared && self.save_as.is_none(), t(one)).clicked() {
                    self.shared = false;
                    self.save_as = None;
                }
                if ui.selectable_label(self.shared, t(msg!("Linked variant"))).clicked() {
                    self.shared = true;
                    self.save_as = None;
                }
                if ui.selectable_label(self.save_as.is_some(), t(msg!("Save as variant"))).clicked() {
                    self.shared = false;
                    self.save_as.get_or_insert_default();
                }
                if self.shared != was_shared {
                    std::mem::swap(&mut self.edits, &mut self.other_scope);
                    self.transoms.clear();
                    self.error = None;
                }
            }
            if ui.add_enabled(!self.edits.is_empty(), egui::Button::new(t(msg!("Reset parameters")))).clicked() {
                if !self.shared
                    && let Some(f) = model.objects.get(&self.object)
                {
                    let states = f.input_states_in(&self.variant, &self.edits, self.wall_depth(model));
                    self.edits.retain(|name, _| states.get(name).is_some_and(|s| s.locked || !s.listed()));
                } else {
                    self.edits.clear();
                }
                self.transoms.clear();
                self.error = None;
            }
        });
        if let Some(name) = &mut self.save_as {
            ui.horizontal(|ui| {
                ui.label(t(msg!("Variant name")));
                if ui.text_edit_singleline(name).changed() {
                    self.error = None;
                }
            });
        }
        if self.shared && !self.object.is_empty() {
            let (count, differences) = self.impact.get_or_insert_with(|| model.variant_impact(&self.object, &self.variant));
            ui.label(format!("{} · {count}", t(msg!("Linked objects"))));
            if !differences.is_empty() {
                let summary = differences.iter().map(|(key, n)| format!("{} ({n})", t(key))).collect::<Vec<_>>().join(", ");
                ui.add(egui::Label::new(format!("{} · {summary}", t(msg!("Individual values retained")))).truncate())
                    .on_hover_text(summary);
            }
        } else if self.shared {
            ui.colored_label(pal().error, t(msg!("Changes affect all instances of this type")));
        }
    }
}

pub(crate) fn section(ui: &mut Ui, label: &str, open: bool, body: impl FnOnce(&mut Ui)) {
    controls::bar(ui, label, open, body);
}

fn folder(category: Category) -> &'static str {
    match category {
        Category::Door => "Doors",
        Category::Window => "Windows",
        Category::Furniture | Category::Casework => "Furniture",
        Category::Plumbing | Category::Drain | Category::PipeFitting | Category::PipeAccessory => msg!("Plumbing"),
        Category::Lighting => msg!("Lighting"),
        Category::Generic => "Other",
        _ => msg!("Electrical equipment"),
    }
}

pub(super) fn alias<'a>(f: &'a ObjectDefinition, key: &'a str) -> &'a str {
    if f.localized_names.is_empty() {
        return key;
    }
    f.display_name(key, crate::lang::get().code())
}
pub(crate) fn story_options() -> [(Stories, &'static str); 8] {
    [
        (Stories::Home, msg!("Home story only")),
        (Stories::HomeAbove, msg!("Home and one story up")),
        (Stories::HomeBelow, msg!("Home and one story down")),
        (Stories::HomeAdjacent, msg!("Home and adjacent stories")),
        (Stories::Above, msg!("One story up")),
        (Stories::Below, msg!("One story down")),
        (Stories::All, msg!("All stories")),
        (Stories::Relevant, msg!("All relevant stories")),
    ]
}

fn plan_settings(ui: &mut Ui, m: &Model, d: &mut Dialog) {
    if d.ids.is_empty() {
        return;
    }
    let stories = story_options();
    let display = [
        (Representation::Projected, msg!("Projected")),
        (Representation::ProjectedOverhead, msg!("Projected with overhead")),
        (Representation::Symbolic, msg!("Symbolic")),
        (Representation::Overhead, msg!("Overhead all")),
    ];
    fn choice<T: Copy + PartialEq>(ui: &mut Ui, label: &str, value: &mut T, choices: &[(T, &str)]) {
        ui.horizontal(|ui| {
            crate::dropdown::label(ui, 212., t(label));
            let selected = choices.iter().find(|(k, _)| k == value).map(|(_, n)| t(n)).unwrap_or_default();
            crate::dropdown::field(ui, label).selected_text(selected).show_ui(ui, |ui| {
                for &(k, name) in choices {
                    ui.selectable_value(value, k, t(name));
                }
            });
        });
    }
    fn optional(ui: &mut Ui, label: &str, slot: &mut Option<u8>, initial: u8, max: u8) {
        ui.horizontal(|ui| {
            let mut active = slot.is_some();
            if ui.checkbox(&mut active, t(label)).changed() {
                *slot = active.then_some(initial);
            }
            if let Some(v) = slot {
                ui.add(egui::DragValue::new(v).range(1..=max));
            }
        });
    }
    if d.category == "component" {
        choice(ui, msg!("Show on stories"), &mut d.symbol.stories, &stories);
    } else {
        choice(ui, msg!("Floor plan display"), &mut d.symbol.display, &display);
    }
    optional(ui, msg!("Display order"), &mut d.order, if d.category == "component" { 8 } else { 7 }, 14);
    ui.separator();
    ui.horizontal(|ui| {
        let style = &mut d.symbol.line_style;
        let mut active = style.is_some();
        let toggle = ui.allocate_ui(vec2(212., ui.spacing().interact_size.y), |ui| {
            ui.set_width(212.);
            ui.add_enabled(!m.line_styles.is_empty(), egui::Checkbox::new(&mut active, t(msg!("Override symbol lines"))))
        });
        if toggle.inner.changed() {
            *style = if active { m.line_styles.keys().next().cloned() } else { None };
        }
        if let Some(key) = style {
            crate::dropdown::field(ui, "symbol_style").selected_text(key.as_str()).show_ui(ui, |ui| {
                for name in m.line_styles.keys() {
                    ui.selectable_value(key, name.clone(), name.as_str());
                }
            });
        }
    });
    optional(ui, msg!("Symbol line pen"), &mut d.symbol.pen, 1, 255);
    if d.category == "component" {
        optional(ui, msg!("Symbol background pen"), &mut d.symbol.fill_pen, 19, 255);
    }
}

fn object_names(ui: &mut Ui, d: &mut Dialog, f: &ObjectDefinition) {
    if d.object.is_empty() {
        return;
    }
    ui.horizontal(|ui| {
        ui.label(t(msg!("Library ID")));
        ui.monospace(if f.library_id.is_empty() { &d.object } else { &f.library_id });
    });
    let lang = &mut d.name_lang;
    ui.horizontal(|ui| {
        crate::dropdown::sized(ui, "name-language", 139.).selected_text(lang.label()).show_ui(ui, |ui| {
            for l in crate::lang::Lang::ALL {
                ui.selectable_value(lang, l, l.label());
            }
        });
        let locale = lang.code();
        let original = f.localized_names.get(locale).cloned().unwrap_or_default();
        let mut name = d.labels.get(&d.object).and_then(|names| names.get(locale)).cloned().unwrap_or_else(|| original.clone());
        if ui.add(TextEdit::singleline(&mut name).desired_width(257.).hint_text(&d.object).id_salt((&d.object, locale))).changed() {
            let entries = d.labels.entry(d.object.clone()).or_default();
            if name == original {
                entries.remove(locale);
            } else {
                entries.insert(locale.to_string(), name);
            }
        }
    });
    ui.weak(t(msg!("The name applies to every instance in this project.")));
}
fn pick_entry(d: &mut Dialog, m: &Model, name: &str, ty: &str) {
    if name == d.object {
        return;
    }
    d.object = name.to_owned();
    d.variant = ty.to_owned();
    d.reset_type(m);
    d.orbit = 0.;
    if d.ids.is_empty() {
        d.offset = None;
        d.anchor = None;
    }
}

fn browser_key<'a>(name: &'a str, f: &'a ObjectDefinition) -> &'a str {
    if f.library_id.is_empty() { name } else { &f.library_id }
}

fn browser(ui: &mut Ui, m: &Model, d: &mut Dialog, recent: &[String], favorites_path: Option<&std::path::PathBuf>) -> bool {
    let mut ok = false;
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 2.;
        if controls::tool(ui, Icon::TileView, msg!("Thumbnails"), !d.list) {
            d.list = false;
        }
        if controls::tool(ui, Icon::DetailList, msg!("List"), d.list) {
            d.list = true;
        }
        controls::search(ui, &mut d.search, msg!("Search library"), 278.);
    });
    let search = d.search.trim().to_lowercase();
    if let Some((name, _)) = &d.system
        && ui.selectable_label(d.object.is_empty(), format!("{} · {}", t(msg!("System type")), name)).clicked()
        && !d.object.is_empty()
    {
        d.variant = name.clone();
        d.object.clear();
        d.reset_type(m);
    }
    let objects = m.objects.iter().filter(|(_, f)| {
        !f.types.is_empty()
            && match d.category {
                "door" => f.category == Category::Door,
                "window" => f.category == Category::Window,
                _ => !f.category.hosted() && !f.is_paper() && !f.is_annotation() && f.adaptive.is_none(),
            }
    });
    let mut folders = BTreeMap::new();
    for (_, f) in objects.clone() {
        *folders.entry(openings::group(f)).or_insert(0usize) += 1;
    }
    controls::well().show(ui, |ui| {
        ui.set_width(325.);
        ui.spacing_mut().item_spacing.y = 0.;
        ScrollArea::vertical().id_salt("library-tree").max_height(162.).auto_shrink([false, false]).show(ui, |ui| {
            if openings::folder_row(ui, t(msg!("Object Library")), d.folder.is_none(), 313.) {
                d.folder = None;
            }
            ui.indent("folder-tree", |ui| {
                for name in [msg!("Recent"), msg!("Favorites")] {
                    if openings::folder_row(ui, t(name), d.folder == Some(name), 294.) {
                        d.folder = Some(name);
                    }
                }
                for (name, n) in folders {
                    if openings::folder_row(ui, &format!("{}  ({})", t(name), n), d.folder == Some(name), 294.) {
                        d.folder = Some(name);
                    }
                }
            });
        });
    });
    // Opening the browser or dragging a handle must not read the user's
    // favorites. Resolve the saved IDs only when this folder is requested.
    if d.folder == Some("Favorites") && d.favorites.is_none() {
        if let Some(reader) = &d.reading_favorites {
            match reader.try_recv() {
                Ok(Ok(ids)) => d.favorites = Some(ids),
                Ok(Err(e)) => {
                    d.error = Some(e);
                    d.folder = None;
                }
                Err(std::sync::mpsc::TryRecvError::Disconnected) => d.folder = None,
                Err(std::sync::mpsc::TryRecvError::Empty) => {
                    ui.spinner();
                    return ok;
                }
            }
            d.reading_favorites = None;
        } else {
            let (send, receive) = std::sync::mpsc::channel();
            let ctx = ui.ctx().clone();
            let path = favorites_path.cloned();
            match std::thread::Builder::new().name("object-favorites".into()).spawn(move || {
                let found = crate::favorites::read(path.as_ref())
                    .map(|saved| saved.objects.iter().map(|(name, entry)| browser_key(name, &entry.object).to_owned()).collect());
                let _ = send.send(found);
                ctx.request_repaint();
            }) {
                Ok(_) => d.reading_favorites = Some(receive),
                Err(e) => {
                    d.error = Some(e.to_string());
                    d.folder = None;
                }
            }
            ui.spinner();
            return ok;
        }
    }
    let mut entries: Vec<_> = objects
        .filter(|(name, f)| {
            let group = openings::group(f);
            let visible = match d.folder {
                Some("Recent") => recent.iter().any(|key| key == browser_key(name, f)),
                Some("Favorites") => d.favorites.as_ref().is_some_and(|ids| ids.contains(browser_key(name, f))),
                Some(key) => key == group,
                None => true,
            };
            visible
                && (f.matches_name(name, &search)
                    || t(group).to_lowercase().contains(&search)
                    || t(folder(f.category)).to_lowercase().contains(&search)
                    || f.types.keys().any(|key| key.to_lowercase().contains(&search)))
        })
        .collect();
    if d.folder == Some("Recent") {
        entries.sort_by_key(|(name, f)| recent.iter().position(|k| k == browser_key(name, f)));
    } else {
        entries.sort_by_key(|(_, f)| match f.library_id.as_str() {
            "oas.casement-window" => 0,
            "oas.fixed-window" => 1,
            "oas.sliding-window" => 2,
            _ if f.category == Category::Furniture => 0,
            _ => 3,
        });
    }
    controls::well().show(ui, |ui| {
        ui.set_width(325.);
        ui.spacing_mut().item_spacing = vec2(4., 4.);
        let columns = if d.list { 1 } else { 2 };
        let height = if d.list { 27. } else { 119. };
        if entries.is_empty() {
            ui.label(t(msg!("No matching objects")));
        }
        ScrollArea::vertical().id_salt(("object-pages", d.folder, &search, d.list)).max_height(370.).auto_shrink([false, false]).show_rows(
            ui,
            height,
            entries.len().div_ceil(columns),
            |ui, range| {
                for row in range {
                    ui.horizontal(|ui| {
                        for &(name, f) in &entries[row * columns..entries.len().min(row * columns + columns)] {
                            let Some(first) = f.types.keys().next() else { continue };
                            let selected = d.object == *name;
                            let label = alias(f, name);
                            let (rect, r) = ui.allocate_exact_size(vec2(if d.list { 311. } else { 152. }, height), Sense::click());
                            if !d.list {
                                let pieces = d
                                    .thumbnails
                                    .entry(name.clone())
                                    .or_insert_with(|| f.values(first, &Default::default()).and_then(|v| f.pieces(&v)).unwrap_or_default());
                                let image = Rect::from_min_max(rect.min + vec2(2., 2.), rect.max - vec2(2., 21.));
                                ui.scope_builder(
                                    egui::UiBuilder::new().max_rect(image).layout(egui::Layout::top_down(egui::Align::Center)),
                                    |ui| {
                                        preview(
                                            ui,
                                            m,
                                            &Preview { model: true, front: f.category.hosted(), ..Default::default() },
                                            pieces,
                                            &[],
                                            image.height(),
                                            None,
                                        );
                                    },
                                );
                                if selected || r.hovered() {
                                    ui.painter().rect_stroke(
                                        image,
                                        0.,
                                        Stroke::new(if selected { 2. } else { 1. }, controls::blue(ui)),
                                        StrokeKind::Inside,
                                    );
                                }
                            }
                            let text = if d.list { rect } else { Rect::from_min_max(pos2(rect.left(), rect.bottom() - 19.), rect.max) };
                            let p = ui.painter_at(text);
                            if selected || r.hovered() {
                                p.rect_filled(text, 0., if selected { controls::blue(ui) } else { controls::selected(ui) });
                            }
                            let ink = if selected { Color32::WHITE } else { pal().text };
                            if d.list {
                                let symbol = match f.category {
                                    Category::Door => Icon::Door,
                                    Category::Window => Icon::Window,
                                    _ => Icon::Component,
                                };
                                controls::picture(ui, symbol, text.left_center() + vec2(12., 0.), 16., ink);
                                p.text(
                                    text.left_center() + vec2(26., 0.),
                                    Align2::LEFT_CENTER,
                                    label,
                                    egui::FontId::proportional(13.),
                                    ink,
                                );
                            } else {
                                let galley = egui::WidgetText::from(egui::RichText::new(label).size(12.).color(ink)).into_galley(
                                    ui,
                                    Some(egui::TextWrapMode::Truncate),
                                    text.width() - 6.,
                                    egui::TextStyle::Small,
                                );
                                p.galley(text.center() - galley.size() * 0.5, galley, ink);
                            }
                            if r.clicked() {
                                pick_entry(d, m, name, first);
                            }
                            ok |= r.double_clicked();
                            r.on_hover_ui(|ui| {
                                ui.strong(label);
                                if name != label {
                                    ui.label(name);
                                }
                                if !f.library_id.is_empty() {
                                    ui.weak(&f.library_id);
                                }
                            });
                        }
                    });
                }
            },
        );
    });
    ok
}

const SHAPE: &str = msg!("Shape and transoms");
const FRAME: &str = msg!("Frame and leaf");
const SWING: &str = msg!("Opening type and angles");
const TRIM_OUT: &str = msg!("Exterior casing");
const TRIM_IN: &str = msg!("Interior casing");
const SILL: &str = msg!("Sill board settings");
const FINISH: &str = msg!("Part surfaces");

fn field_page(m: &Model, key: &str, kind: Kind) -> &'static str {
    let is = |names: &[&str]| names.iter().any(|name| key == *name || key == m.language.word(name));
    if is(&["Top Transom Height", "Bottom Transom Height", "Sash Count"]) {
        SHAPE
    } else if is(&["Sill Board", "Sill Projection", "Sill Thickness", "Sill Extension", "Sill Material"]) {
        SILL
    } else if is(&[
        "Outer Casing",
        "Outer Equal Sides",
        "Outer Right Width",
        "Outer Side Width",
        "Outer Head Width",
        "Outer Casing Depth",
        "Outer Casing Finish",
        "Outer Bottom Casing",
    ]) {
        TRIM_OUT
    } else if is(&[
        "Inner Casing",
        "Inner Equal Sides",
        "Inner Right Width",
        "Inner Side Width",
        "Inner Head Width",
        "Inner Casing Depth",
        "Inner Casing Finish",
        "Inner Bottom Casing",
    ]) {
        TRIM_IN
    } else if kind == Kind::Angle || is(&["Handle Height"]) {
        SWING
    } else if kind == Kind::Material {
        FINISH
    } else {
        FRAME
    }
}

// Keep the operation and IFC type consistent with the number of door leaves.
// The counterpart is another native definition. Preserve common dimensions and finishes.
fn door_count(ui: &mut Ui, m: &Model, d: &mut Dialog, f: &ObjectDefinition) {
    let names = [m.language.word("Single Door"), m.language.word("Double Door")];
    let Some(current) = names.iter().position(|name| *name == d.object) else { return };
    let mut choice = current;
    ui.horizontal(|ui| {
        ui.add_sized([194., 21.], egui::Label::new(t(msg!("Door leaves"))));
        ui.selectable_value(&mut choice, 0, "1");
        ui.selectable_value(&mut choice, 1, "2");
    });
    if current == choice {
        return;
    }
    let name = names[choice];
    let Some(target) = m.objects.get(name).filter(|x| x.category == Category::Door) else { return };
    let Some(ty) = target.types.keys().next() else { return };
    let mut set = f.types[&d.variant].clone();
    set.extend(d.edits.clone());
    set.retain(|key, _| target.parameters.iter().any(|p| &p.name == key && !p.instance && !p.reporting && p.formula.is_none()));
    d.object = name.to_owned();
    d.variant = ty.clone();
    d.reset_type(m);
    d.edits.extend(set);
}

/// The surround whose sill takes the place of the placed window's own board, as the dialog has the window now.
fn sill_of_surround(m: &Model, d: &Dialog) -> Option<String> {
    let mut e = m.elements.get(*d.ids.first()?)?.clone();
    let (Element::Door(o) | Element::Window(o)) = &mut e else { return None };
    (o.surround, o.flip_facing) = (d.surround.clone(), d.facing);
    crate::surround_ui::replaced(m, &e).map(str::to_owned)
}

fn opening_controls(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &mut Dialog) {
    if d.category == "component"
        || d.object.is_empty()
        || f.parameters.iter().any(|p| p.group.is_some() || p.input.as_ref().is_some_and(|i| !i.controls.is_empty()))
    {
        d.page = "";
        return;
    }
    let pages: Vec<_> = [SHAPE, FRAME, SWING, SILL, TRIM_OUT, TRIM_IN, FINISH]
        .into_iter()
        .filter(|&p| {
            f.parameters.iter().any(|a| {
                editable_input(a)
                    && (!a.instance || !d.shared)
                    && !matches!(a.name.as_str(), "Width" | "Height" | "Sill Height")
                    && field_page(m, &a.name, a.kind) == p
            })
        })
        .collect();
    if pages.is_empty() {
        d.page = "";
        return;
    }
    let index = pages.iter().position(|p| *p == d.page).unwrap_or(0);
    d.page = pages[index];
    ui.horizontal(|ui| {
        if ui.add_enabled(index > 0, egui::Button::new("<")).clicked() {
            d.page = pages[index - 1];
        }
        if ui.add_enabled(index + 1 < pages.len(), egui::Button::new(">")).clicked() {
            d.page = pages[index + 1];
        }
        ComboBox::from_id_salt("opening-pages").width(303.).selected_text(t(d.page)).show_ui(ui, |ui| {
            for &page in &pages {
                ui.selectable_value(&mut d.page, page, t(page));
            }
        });
        ui.weak(format!("{} / {}", pages.iter().position(|v| *v == d.page).unwrap_or_default() + 1, pages.len()));
    });
    if d.page == SHAPE && d.category == "door" {
        door_count(ui, m, d, f);
    }
}

/// The station follows the axis, the sill follows the host base, and the
/// frame depth follows its reference face. Only the first two move the cut.
fn opening_position(ui: &mut Ui, f: &ObjectDefinition, d: &mut Dialog, station: f64, thickness: f64) {
    fn distance(ui: &mut Ui, label: &str, value: &mut f64) -> bool {
        ui.horizontal(|ui| {
            ui.add_sized([129., 21.], egui::Label::new(label).wrap());
            ui.add_sized([96., 21.], egui::DragValue::new(value).speed(1.).suffix(" mm")).changed()
        })
        .inner
    }
    let mut along = station + d.opening_shift;
    if distance(ui, t(msg!("Along wall")), &mut along) {
        d.opening_shift = along - station;
    }
    if let Some(z) = &mut d.sill {
        let label = if d.category == "window" { t(msg!("Sill of selected window")) } else { t(msg!("From wall base")) };
        distance(ui, label, z);
    }
    let reveal = f
        .parameters
        .iter()
        .find(|p| matches!(p.name.as_str(), "Reveal" | "BackReveal") && p.kind == Kind::Length && !p.instance && p.formula.is_none())
        .filter(|_| f.parameters.iter().any(|p| p.name == "FrameFace"));
    if let Some(field) = reveal {
        let key = &field.name;
        let base = f.types.get(&d.variant).and_then(|v| v.get(key)).unwrap_or(&field.value).as_f64().unwrap_or_default();
        let mut depth = d.edits.get(key).and_then(Value::as_f64).unwrap_or(base);
        let back = key == "BackReveal";
        let label = if back ^ d.facing { t(msg!("Reveal from inside")) } else { t(msg!("Reveal from outside")) };
        if distance(ui, label, &mut depth) {
            if depth == base {
                d.edits.remove(key);
            } else {
                d.edits.insert(key.clone(), json!(depth));
            }
        }
        let lining = d.edits.get("Depth").or_else(|| f.types.get(&d.variant)?.get("Depth")).and_then(Value::as_f64).unwrap_or_default();
        let face = if back ^ d.facing { thickness - depth - lining } else { depth };
        let a = face - d.frame_offset;
        let b = a + lining;
        let left = a.min(0.);
        let span = b.max(thickness) - left;
        if span.is_finite() && span > 0. {
            let (r, _) = ui.allocate_exact_size(vec2(225., 15.), egui::Sense::hover());
            let x = |pos: f64| r.left() + r.width() * ((pos - left) / span) as f32;
            let block =
                |lo: f64, hi: f64, v: f32| egui::Rect::from_min_max(egui::pos2(x(lo), r.top() + v), egui::pos2(x(hi), r.bottom() - v));
            ui.painter().rect_filled(block(0., thickness, 3.), 1., ui.visuals().widgets.noninteractive.bg_fill);
            ui.painter().rect_filled(block(a, b, 0.), 1., ui.visuals().selection.bg_fill);
        }
    }
    if reveal.is_none() || d.frame_offset != 0. {
        distance(ui, t(msg!("Frame offset")), &mut d.frame_offset);
    }
}

fn opening_measurements(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &Dialog) {
    let Some(set) = f.types.get(&d.variant) else { return };
    let length = |name: &str| {
        let p =
            dimension_parameter(f, m, name).or_else(|| f.parameters.iter().find(|p| p.name == name || p.name == m.language.word(name)))?;
        d.edits.get(&p.name).or_else(|| set.get(&p.name)).unwrap_or(&p.value).as_f64()
    };
    let (Some(w), Some(h), Some(b)) = (length("Width"), length("Height"), length("Frame Width")) else { return };
    let h = h
        - b * if d.category == "door" { 1. } else { 2. }
        - length("Top Transom Height").unwrap_or_default()
        - length("Bottom Transom Height").unwrap_or_default();
    ui.separator();
    ui.small(t(msg!("Inside frame · mm")));
    ui.strong(format!("{:.0} × {:.0}", w - 2. * b, h));
}

pub(crate) fn material_caption<'a>(m: &Model, key: &'a str) -> &'a str {
    const NAMES: &[&str] = &[
        "Timber",
        "Metal",
        "Glass",
        "Fabric",
        "Porcelain",
        "Concrete",
        "PVC",
        "Plaster",
        "Steel",
        "Brick",
        "Insulation",
        "Sand",
        "Concrete block",
        "Screed",
        "Gypsum board",
        "Ceramic tile",
        "Roof tiles",
        "Copper",
        "Grass",
        "Gravel",
        "Wood",
        "Paving",
        "Water",
        "Pine",
        "OSB",
        "MDF",
        "Siding",
        "Marble",
    ];
    m.language.find(key, NAMES).map_or(key, |english| crate::lang::get().project().word(english))
}

/// Source fields are a record of the imported placement. Keep them out
/// of the editor's draft and show units even where the name is abbreviated.
fn source_parameters(ui: &mut Ui, m: &Model, d: &mut Dialog) {
    let [id] = d.ids.as_slice() else { return };
    let Some((origin, fields)) = m.source_parameters(*id) else { return };
    section(ui, msg!("Original parameters"), false, |ui| {
        if !origin.name.is_empty() {
            ui.horizontal_wrapped(|ui| {
                if !origin.original_name.is_empty() && origin.original_name != origin.name {
                    ui.weak(&origin.original_name).on_hover_text(origin.revision.to_string());
                    ui.label("→");
                }
                ui.strong(&origin.name).on_hover_text(origin.resolved_revision.to_string());
            });
        }
        ui.weak(t(msg!("Values at import · read only")));
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(&mut d.source_table, 0, t(msg!("User inputs")));
            if origin.current.is_some() {
                ui.selectable_value(&mut d.source_table, 1, t(msg!("Effective values")));
            }
            if origin.program.is_some() {
                ui.selectable_value(&mut d.source_table, 2, t(msg!("Program values")));
            }
        });
        let chosen = match d.source_table {
            1 => origin.current.as_ref(),
            2 => origin.program.as_ref(),
            _ => None,
        };
        let fields = chosen.and_then(|r| m.source_inputs.tables.get(&r.data)).map_or(fields, Vec::as_slice);
        ui.horizontal(|ui| {
            controls::search(ui, &mut d.source_search, msg!("Search parameters"), ui.available_width() - 62.);
            ui.label(fields.len().to_string()).on_hover_text(format!("{}\n{}", origin.object, origin.revision));
        });
        let query = d.source_search.trim().to_lowercase();
        let rows: Vec<_> = fields
            .iter()
            .filter(|f| {
                query.is_empty()
                    || f.name.to_lowercase().contains(&query)
                    || f.descriptions.iter().any(|s| s.to_lowercase().contains(&query))
                    || f.value.as_str().is_some_and(|s| s.to_lowercase().contains(&query))
            })
            .collect();
        egui::ScrollArea::vertical().id_salt(("original", id)).max_height(211.).auto_shrink([false, true]).show_rows(
            ui,
            21.,
            rows.len(),
            |ui, range| {
                for row in &rows[range] {
                    let unit = match row.kind.as_str() {
                        "length_mm" => " mm",
                        "angle_deg" => "°",
                        _ => "",
                    };
                    let value = match &row.value {
                        Value::String(s) => s.clone(),
                        Value::Bool(v) => t(if *v { "Yes" } else { "No" }).to_owned(),
                        v => v.to_string(),
                    };
                    let label = row.descriptions.iter().filter(|s| !s.is_empty()).cloned().collect::<Vec<_>>().join(", ");
                    let text =
                        if label.is_empty() || label == value { format!("{value}{unit}") } else { format!("{value}{unit} · {label}") };
                    ui.horizontal(|ui| {
                        let width = ui.available_width() * 0.49;
                        ui.add_sized([width, 21.], egui::Label::new(&row.name).truncate()).on_hover_text(&row.name);
                        ui.add_sized([ui.available_width(), 21.], egui::Label::new(&text).truncate().selectable(true)).on_hover_text(text);
                    });
                }
            },
        );
    });
}

fn primary_dimensions<'a>(m: &Model, f: &'a ObjectDefinition, fields: &[&'a ObjectParameter]) -> Vec<&'a str> {
    let names = if f.category.hosted() { ["Width", "Height", "Sill Height"] } else { ["Width", "Depth", "Height"] };
    let mut keys = Vec::new();
    for name in names {
        let p = if name == "Sill Height" {
            fields.iter().copied().find(|p| p.kind == Kind::Length && (p.name == name || p.name == m.language.word(name)))
        } else {
            dimension_parameter(f, m, name).filter(|p| fields.iter().any(|q| q.name == p.name))
        };
        if let Some(p) = p
            && !keys.contains(&p.name.as_str())
        {
            keys.push(p.name.as_str());
        }
    }
    if !f.category.hosted() {
        let dimensions = names.map(|name| nominal_dimension(f, m, name));
        if dimensions.iter().all(Option::is_none) {
            keys.extend(fields.iter().filter(|p| p.kind == Kind::Length).take(3).map(|p| p.name.as_str()));
        } else if dimensions.iter().flatten().any(|p| p.formula.is_some()) {
            // A directly editable depth can coexist with a calculated span.
            // Follow derived lengths too. A shared driver gets one control.
            let by_name: BTreeMap<_, _> = f.parameters.iter().map(|p| (p.name.as_str(), p)).collect();
            let available: std::collections::BTreeSet<_> = fields.iter().map(|p| p.name.as_str()).collect();
            let mut seen = std::collections::BTreeSet::new();
            let mut pending = dimensions.into_iter().flatten().collect::<Vec<_>>();
            while let Some(p) = pending.pop() {
                if !seen.insert(p.name.as_str()) {
                    continue;
                }
                let Some(formula) = &p.formula else { continue };
                for name in openarchistudio_core::object::names(formula).unwrap_or_default() {
                    let Some(&q) = by_name.get(name.as_str()) else { continue };
                    if q.formula.is_some() {
                        pending.push(q);
                    } else if q.kind == Kind::Length && available.contains(q.name.as_str()) && !keys.contains(&q.name.as_str()) {
                        keys.push(q.name.as_str());
                    }
                }
            }
        }
    }
    keys
}

fn calculated_dimensions(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &Dialog, primary: &[&str]) {
    let mut values = None;
    for name in ["Width", "Height", "Depth"] {
        if name == "Depth" && f.category.hosted() {
            continue;
        }
        let Some(p) = nominal_dimension(f, m, name) else { continue };
        if editable_input(p) || primary.contains(&dimension_source(f, p).name.as_str()) {
            continue;
        }
        let computed = values.get_or_insert_with(|| f.values_in(&d.variant, &d.edits, d.wall_depth(m)).unwrap_or_default());
        if let Some(openarchistudio_core::object::Val::Number(mm)) = computed.get(&p.name) {
            ui.horizontal(|ui| {
                ui.add_sized([108., 21.], egui::Label::new(t(name)).truncate());
                let value = ui.weak(m.length(*mm));
                if let Some(formula) = &p.formula {
                    value.on_hover_text(format!("{} · {formula}", t("Formula")));
                }
            });
        }
    }
}

fn parameter_rows(ui: &mut Ui, m: &Model, f: &ObjectDefinition, d: &mut Dialog, states: &BTreeMap<String, InputState>, dimensions: bool) {
    let Some(set) = f.types.get(&d.variant) else { return };
    let system = d.object.is_empty();
    let fields: Vec<_> = f
        .parameters
        .iter()
        .filter(|p| {
            editable_input(p)
                && (!p.instance || (!d.shared && !system))
                && (!system || set.contains_key(&p.name))
                && states.get(&p.name).is_none_or(|state| state.listed())
        })
        .collect();
    let mut primary = primary_dimensions(m, f, &fields);
    // A schedule can list a fixed nominal size even though the part
    // is adjustable by other lengths. Keep those controls within reach
    // in the short dialog without moving them off their authored pages.
    if d.quick_size && !f.category.hosted() && primary.iter().any(|key| states.get(*key).is_some_and(|s| s.locked)) {
        for p in &fields {
            if p.kind == Kind::Length && !primary.contains(&p.name.as_str()) && states.get(&p.name).is_none_or(|s| !s.locked) {
                primary.push(&p.name);
            }
        }
    }
    if dimensions {
        calculated_dimensions(ui, m, f, d, &primary);
    }
    let aliases = dimension_aliases(f, m);
    let value = |name: &str, edits: &BTreeMap<String, Value>| {
        edits
            .get(name)
            .or_else(|| set.get(name))
            .or_else(|| f.parameters.iter().find(|p| p.name == name).map(|p| &p.value))
            .cloned()
            .unwrap_or_default()
    };
    let mut visible = fields.into_iter().filter(|p| primary.contains(&p.name.as_str()) == dimensions).collect::<Vec<_>>();
    if !dimensions {
        let mut pages = Vec::new();
        for p in &visible {
            if let Some(state) = states.get(&p.name) {
                pages.extend(state.controls.iter());
            }
        }
        pages.sort_by_key(|c| Control::position(Some(c)));
        let mut seen = std::collections::BTreeSet::new();
        pages.retain(|c| c.page != 0 && seen.insert(c.page));
        d.input_page = d.input_page.filter(|id| seen.contains(id));
        if !pages.is_empty() {
            let label = pages.iter().find(|c| Some(c.page) == d.input_page).map_or_else(|| t("All").to_string(), |c| c.page_name());
            crate::dropdown::field(ui, "object-input-pages").selected_text(label).show_ui(ui, |ui| {
                ui.selectable_value(&mut d.input_page, None, t("All"));
                for page in pages {
                    ui.selectable_value(&mut d.input_page, Some(page.page), page.page_name());
                }
            });
        }
    }
    let panel = if dimensions { None } else { d.input_page };
    let control = |key: &str| states.get(key).and_then(|state| state.control(panel));
    if panel.is_some() {
        visible.retain(|p| control(&p.name).is_some());
    }
    if dimensions {
        visible.sort_by_key(|p| primary.iter().position(|key| *key == p.name));
    } else {
        visible.sort_by_key(|p| (Control::position(control(&p.name)), p.group.as_ref()));
    }
    if !dimensions && matches!(d.page, TRIM_OUT | TRIM_IN) {
        let order = if d.page == TRIM_OUT {
            ["Outer Casing", "Outer Equal Sides", "Outer Side Width", "Outer Right Width", "Outer Head Width"]
        } else {
            ["Inner Casing", "Inner Equal Sides", "Inner Side Width", "Inner Right Width", "Inner Head Width"]
        };
        visible.sort_by_key(|p| order.iter().position(|&n| p.name == n || p.name == m.language.word(n)).unwrap_or(order.len()));
    }
    let mut previous = None;
    for p in visible {
        let key = &p.name;
        if !p.instance
            && !d.ids.is_empty()
            && f.category.hosted()
            && matches!(key.as_str(), "Reveal" | "BackReveal")
            && f.parameters.iter().any(|p| p.name == "FrameFace")
        {
            continue;
        }
        if !dimensions && !d.page.is_empty() && field_page(m, key, p.kind) != d.page {
            continue;
        }
        let is = |s: &str| key == s || key == m.language.word(s);
        if !dimensions
            && d.page == SHAPE
            && f.parameters.iter().any(|p| p.name == m.language.word("Top Transom Height"))
            && (is("Top Transom Height") || is("Bottom Transom Height") || is("Sash Count"))
        {
            continue;
        }
        let equal = if d.page == TRIM_OUT { "Outer Equal Sides" } else { "Inner Equal Sides" };
        let coupled = value(m.language.word(equal), &d.edits).as_bool() == Some(true);
        if !dimensions && (is("Outer Right Width") || is("Inner Right Width")) && coupled {
            continue;
        }
        let switch = match d.page {
            TRIM_OUT => Some("Outer Casing"),
            TRIM_IN => Some("Inner Casing"),
            SILL => Some("Sill Board"),
            _ => None,
        };
        let active = dimensions
            || switch.is_none_or(|name| {
                let k = m.language.word(name);
                key == k || !f.parameters.iter().any(|p| p.name == k) || value(k, &d.edits).as_bool() == Some(true)
            });
        // Beside the board's own switch, whether its parameters have a page or are listed with the others.
        if !dimensions
            && crate::surround_ui::is_board(m, key)
            && let Some(name) = sill_of_surround(m, d)
        {
            ui.label(crate::surround_ui::sill_note(&name));
        }
        let mut v = value(key, &d.edits);
        let old = v.clone();
        let range = p.input_range(states.get(key));
        if !dimensions {
            let heading = control(key).map(Control::heading).or_else(|| p.group.as_ref().map(|g| t(g.label()).to_owned()));
            if previous != heading {
                if let Some(text) = &heading {
                    ui.strong(text.as_str());
                } else {
                    ui.separator();
                }
                previous = heading;
            }
        }
        ui.push_id(key, |ui| {
            if !active || states.get(key).is_some_and(|state| state.locked) {
                ui.disable();
            }
            ui.horizontal(|ui| {
                let overridden = !d.shared && d.edits.contains_key(key);
                if dimensions && f.category.hosted() {
                    controls::dimension(ui, dimension_parameter(f, m, "Width").is_none_or(|p| p.name != *key), is("Sill Height"), key);
                }
                let name = ui
                    .add_sized(
                        [
                            (if dimensions {
                                if f.category.hosted() { 79. } else { 108. }
                            } else if matches!(d.page, TRIM_OUT | TRIM_IN) {
                                170.
                            } else {
                                194.
                            }) - if d.shared { 0. } else { 25. },
                            21.,
                        ],
                        egui::Label::new(
                            if let Some(label) = control(key)
                                .and_then(Control::label)
                                .or_else(|| p.input.as_ref().and_then(|i| i.title(crate::lang::get().code())))
                                .filter(|label| *label != key)
                            {
                                label
                            } else if let Some(name) = aliases.get(key) {
                                t(name)
                            } else if f.category.hosted() && f.parameters.iter().any(|q| q.name == "FrameFace") && !dimensions {
                                match key.as_str() {
                                    "Frame" => t("Frame Width"),
                                    "Depth" => t("Frame Depth"),
                                    "Leaf" => t("Leaf Thickness"),
                                    "TransomHeight" => t("Top Transom Height"),
                                    "Rail" => t("Mullion Width"),
                                    "Reveal" => t(msg!("Reveal from outside")),
                                    "BackReveal" => t(msg!("Reveal from inside")),
                                    "Rebate" => t(msg!("Rebate width")),
                                    "Glass" => t(msg!("Glass thickness")),
                                    _ if key.starts_with("RatioLeaf") => t(msg!("Cumulative leaf ratio")),
                                    _ => t(key),
                                }
                            } else if key == "Sill Height" && d.sill.is_none() {
                                t(msg!("Sill level"))
                            } else if key == "Sill Height" && d.sill.is_some() {
                                t("Default Sill Height")
                            } else if is("Outer Equal Sides") || is("Inner Equal Sides") {
                                t(msg!("Equal side widths"))
                            } else if is("Outer Side Width") || is("Inner Side Width") {
                                t(if coupled { msg!("Side width") } else { msg!("Left width") })
                            } else if is("Outer Right Width") || is("Inner Right Width") {
                                t(msg!("Right width"))
                            } else {
                                t(key)
                            },
                        )
                        .truncate(),
                    )
                    .on_hover_ui(|ui| {
                        if let Some(help) = control(key).and_then(Control::help) {
                            ui.label(help);
                        }
                        ui.label(key.as_str());
                        if let Some(bounds) = range.label(p.kind) {
                            ui.label(bounds);
                        }
                        if !system {
                            ui.weak(t(if p.instance { msg!("This object") } else { msg!("Linked variant") }));
                        }
                    });
                // A first keystroke can already create an override. Keep the
                // following editor's ID and keyboard focus stable while typing.
                if !d.shared {
                    let base = set.get(key).unwrap_or(&p.value);
                    let value = base.as_str().map_or_else(|| base.to_string(), str::to_owned);
                    if ui
                        .add_visible(overridden, egui::Button::new("↶").small())
                        .on_hover_text(format!("{} · {value}", t(msg!("Restore inherited value"))))
                        .clicked()
                    {
                        d.edits.remove(key);
                        d.error = None;
                        return;
                    }
                }
                if let Some(input) = p.input.as_ref().filter(|input| !input.choices.is_empty()) {
                    let label = |choice: &Value| crate::properties::choice_word(input, choice);
                    crate::dropdown::field(ui, "choice").selected_text(label(&v)).show_ui(ui, |ui| {
                        for option in input.choices.iter().filter(|v| range.allows(v)) {
                            ui.selectable_value(&mut v, option.clone(), label(option));
                        }
                    });
                    return;
                }
                let field_width = ui.available_width();
                match p.kind {
                    Kind::LineStyle | Kind::FillPattern => {
                        crate::attributes::named_parameter(ui, m, p.kind, field_width, &mut v);
                    }
                    Kind::Material => {
                        let mut text = v.as_str().unwrap_or_default().to_owned();
                        crate::attributes::material_parameter(ui, m, field_width, &mut text);
                        if v.as_str() != Some(text.as_str()) {
                            v = json!(text);
                        }
                    }
                    Kind::Text | Kind::Url => {
                        let mut text = v.as_str().unwrap_or_default().to_owned();
                        if ui.text_edit_singleline(&mut text).changed() {
                            v = json!(text);
                        }
                    }
                    Kind::YesNo => {
                        let mut checked = v.as_bool().unwrap_or_else(|| v.as_f64().unwrap_or_default() != 0.);
                        if ui.checkbox(&mut checked, "").changed() {
                            v = json!(checked);
                        }
                    }
                    _ => {
                        let mut x = v.as_f64().unwrap_or_default();
                        let mut drag = egui::DragValue::new(&mut x).speed(1.);
                        drag = match p.kind {
                            Kind::Length => drag.suffix(" mm"),
                            Kind::Angle if f.category.hosted() => drag.range(0.0..=180.).suffix("°"),
                            Kind::Angle => drag.suffix("°"),
                            Kind::Integer if key == m.language.word("Sash Count") => drag.range(1.0..=4.0).max_decimals(0),
                            Kind::Integer => drag.max_decimals(0),
                            Kind::Number => drag.speed(0.1),
                            _ => drag,
                        };
                        if range.min.is_some() || range.max.is_some() {
                            drag = drag
                                .range(range.min.unwrap_or(f64::NEG_INFINITY)..=range.max.unwrap_or(f64::INFINITY))
                                .clamp_existing_to_range(false);
                        }
                        let response = ui.add_sized([100., 21.], drag).labelled_by(name.id);
                        if response.changed() {
                            v = if p.kind == Kind::Integer { json!(x.round() as i64) } else { json!(x) };
                        }
                        if let Some(bounds) = range.label(p.kind) {
                            response.on_hover_text(bounds);
                        }
                    }
                }
            });
        });
        if old != v {
            if d.link && dimensions && primary.len() >= 2 && primary[..2].contains(&key.as_str()) {
                let other = primary[usize::from(primary[0] == key)];
                let before = old.as_f64().unwrap_or_default();
                if before > 0.
                    && states.get(other).is_none_or(|state| !state.locked)
                    && let Some(n) = value(other, &d.edits).as_f64()
                {
                    d.edits.insert(other.to_string(), json!(n * v.as_f64().unwrap_or_default() / before));
                }
            }
            d.edits.insert(key.clone(), v);
            d.error = None;
        }
    }
    if dimensions && primary.len() >= 2 && d.category == "component" {
        ui.checkbox(&mut d.link, t(msg!("Keep proportions")));
    }
}

#[derive(Default)]
struct Preview {
    swings: Vec<[[f64; 3]; 3]>,
    front: bool,
    hand: bool,
    model: bool,
    mirror: bool,
    angle: f64,
    appearance: Appearance,
}
fn colour_option(ui: &mut Ui, name: &str, colour: &mut Option<[u8; 3]>, default: [u8; 3]) {
    ui.horizontal(|ui| {
        let mut enabled = colour.is_some();
        if ui.checkbox(&mut enabled, name).changed() {
            *colour = enabled.then_some(default);
        }
        if let Some(rgb) = colour {
            crate::colour::srgb(ui, rgb);
        }
    });
}

fn preview(ui: &mut Ui, m: &Model, d: &Preview, pieces: &[Piece], marks: &[Mark], height: f32, pick: Option<&mut Option<usize>>) {
    let (r, response) =
        ui.allocate_exact_size(vec2(ui.available_width(), height), if pick.is_some() { Sense::click() } else { Sense::hover() });
    let p = ui.painter_at(r);
    p.rect(r, 0., pal().surface, Stroke::new(1., pal().border), StrokeKind::Inside);
    let angle = d.angle.to_radians();
    let (sin, cos) = angle.sin_cos();
    let proj = |[x, y, z]: [f64; 3]| {
        let x = if d.hand { -x } else { x };
        let y = if d.mirror { -y } else { y };
        let (x, y) = (x * cos - y * sin, x * sin + y * cos);
        if d.front {
            [x, -z, -y]
        } else if d.model {
            [(x + y) * 0.866, (x - y) * 0.5 - z, x - y + z]
        } else {
            [x, -y, z]
        }
    };
    let mut bounds = Rect::NOTHING;
    let mut include = |v: [f64; 3]| {
        let [x, y, _] = proj(v);
        bounds.extend_with(pos2(x as f32, y as f32));
    };
    for piece in pieces {
        for v in piece.tris.iter().flatten() {
            include(*v);
        }
    }
    // A symbol can consist of lettering or a single dot without a body.
    // Use the same strokes for measuring and drawing its plan.
    let mut lettering = Vec::new();
    if !d.model {
        for mark in marks {
            match mark {
                Mark::Line(path) => {
                    for a in path {
                        include([a.0, a.1, 0.]);
                    }
                }
                Mark::Dot { centre, radius } => {
                    for x in [-radius, *radius] {
                        for y in [-radius, *radius] {
                            include([centre.0 + x, centre.1 + y, 0.]);
                        }
                    }
                }
                Mark::Label { .. } => {
                    lettering.extend(openarchistudio_core::render::symbol_lettering(mark));
                }
                Mark::Fill { rings, .. } | Mark::Mask(rings) => {
                    for a in rings.iter().flatten() {
                        include([a.0, a.1, 0.]);
                    }
                }
            }
        }
        for a in lettering.iter().flatten() {
            include([a.0, a.1, 0.]);
        }
    }
    if !bounds.is_finite() || bounds.is_negative() {
        return;
    }
    let scale = ((r.width() - 28.) / bounds.width().max(1.)).min((r.height() - 28.) / bounds.height().max(1.));
    let screen = |v: [f64; 3]| {
        let [x, y, _] = proj(v);
        r.center() + (pos2(x as f32, y as f32) - bounds.center()) * scale
    };
    let colour = |[r, g, b]: [u8; 3]| Color32::from_rgb(r, g, b);
    let pen = Stroke::new(1.35, d.appearance.pen.map_or(pal().text, colour));
    if d.model {
        let mut tris = Vec::new();
        for piece in pieces {
            let rgb = d.appearance.surface.or_else(|| m.materials.get(&piece.material).map(|v| v.color)).unwrap_or([184, 173, 153]);
            for tri in &piece.tris {
                let depth = tri.iter().map(|v| proj(*v)[2]).sum::<f64>();
                let points = tri.map(screen);
                let a = points[1] - points[0];
                let b = points[2] - points[0];
                if (a.x * b.y - a.y * b.x > 0.) != (d.mirror ^ d.hand) {
                    continue;
                }
                let [a, b, c] = *tri;
                let u = std::array::from_fn::<_, 3, _>(|i| b[i] - a[i]);
                let v = std::array::from_fn::<_, 3, _>(|i| c[i] - a[i]);
                let n = [u[1] * v[2] - u[2] * v[1], u[2] * v[0] - u[0] * v[2], u[0] * v[1] - u[1] * v[0]];
                let light = 0.63 + 0.36 * (n[2] + n[1] * 0.55).abs() / n.iter().map(|v| v * v).sum::<f64>().sqrt().max(1e-8);
                tris.push((depth, points, colour(rgb.map(|x| (x as f64 * light) as u8))));
            }
        }
        tris.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Draw a single mesh. Outlining individual triangles leaves spikes at acute corners.
        let mut mesh = egui::Mesh::default();
        for (_, points, c) in tris {
            let base = mesh.vertices.len() as u32;
            for pt in points {
                mesh.colored_vertex(pt, c);
            }
            mesh.add_triangle(base, base + 1, base + 2);
        }
        p.add(egui::Shape::mesh(mesh));
        for line in &d.swings {
            p.line(line.map(screen).to_vec(), Stroke::new(1.15, Color32::from_rgb(212, 101, 43)));
        }
    } else {
        let path = |pts: &[P2]| pts.iter().map(|a| screen([a.0, a.1, 0.])).collect::<Vec<_>>();
        for piece in pieces {
            p.add(egui::Shape::closed_line(path(&piece.outline), pen));
        }
        for mark in marks {
            match mark {
                Mark::Line(pts) => {
                    p.add(egui::Shape::line(path(pts), pen));
                }
                Mark::Dot { centre, radius } => {
                    p.circle_filled(screen([centre.0, centre.1, 0.]), (*radius as f32 * scale).max(0.5), pen.color);
                }
                Mark::Fill { rings, .. } => {
                    // Show every boundary, including the holes. Pattern
                    // rendering belongs to the project drawing.
                    for ring in rings {
                        p.add(egui::Shape::closed_line(path(ring), pen));
                    }
                }
                Mark::Label { .. } | Mark::Mask(_) => {}
            }
        }
        for stroke in &lettering {
            p.add(egui::Shape::line(path(stroke), pen));
        }
        if let Some(anchor) = pick {
            let mut extent = Rect::NOTHING;
            for a in pieces.iter().flat_map(|piece| &piece.outline) {
                extent.extend_with(pos2(a.0 as f32, if d.mirror { -a.1 as f32 } else { a.1 as f32 }));
            }
            if extent.is_finite() && !extent.is_negative() {
                let nodes: [Pos2; 9] = std::array::from_fn(|i| {
                    let x = extent.left() + extent.width() * (i % 3) as f32 * 0.5;
                    let y = extent.bottom() - extent.height() * (i / 3) as f32 * 0.5;
                    screen([x as f64, if d.mirror { -y as f64 } else { y as f64 }, 0.])
                });
                let nearest = ui.input(|i| i.pointer.hover_pos()).and_then(|pt| {
                    nodes
                        .iter()
                        .enumerate()
                        .map(|(i, a)| (i, pt.distance(*a)))
                        .filter(|(_, r)| *r < 9.)
                        .min_by(|a, b| a.1.total_cmp(&b.1))
                        .map(|(i, _)| i)
                });
                if let Some(i) = nearest {
                    response.clone().on_hover_cursor(egui::CursorIcon::PointingHand);
                    if response.clicked() {
                        *anchor = Some(i);
                    }
                }
                let ink = Color32::from_rgb(28, 114, 200);
                for (i, pt) in nodes.iter().enumerate() {
                    let size = if nearest == Some(i) { 5.5 } else { 3.5 };
                    let stroke = Stroke::new(1.6, ink);
                    for dy in [-size, size] {
                        let v = vec2(size, dy);
                        p.line_segment([*pt - v, *pt + v], stroke);
                    }
                }
                let active = anchor.map_or_else(|| screen([0.; 3]), |n| nodes[n]);
                p.rect_stroke(Rect::from_center_size(active, vec2(12., 12.)), 0., Stroke::new(2., ink), StrokeKind::Inside);
            }
        }
    }
}
