//! Author a parametric object using an existing construction as a starting point.
//! The form and source views edit the same typed draft. Only Create changes the model.
use super::*;
use openarchistudio_core::object::grips::{Origin, PlanGrip};
use openarchistudio_core::{files, ids::Guid};

pub(super) struct Draft {
    templates: Vec<(String, ObjectDefinition)>,
    selected: usize,
    name: String,
    variant: String,
    object: ObjectDefinition,
    source: Option<String>,
    model: bool,
    problem: Option<String>,
}

impl Draft {
    pub(super) fn new(m: &Model, d: &Dialog) -> Option<Self> {
        let mut templates = Vec::new();
        let keys: &[&str] = match d.category {
            "door" => &["oas.rebated-door"],
            "window" => &["oas.transom-window"],
            _ => &["oas.shelf", "oas.studio-table"],
        };
        let library = openarchistudio_core::object::library(m.language);
        for id in keys {
            if let Some((key, f)) = library.iter().find(|(_, f)| f.library_id == *id) {
                templates.push((alias(f, key).into(), f.clone()));
            }
        }
        if let Some(f) = m.objects.get(&d.object)
            && templates.iter().all(|(_, t)| t.library_id != f.library_id)
        {
            templates.push((alias(f, &d.object).into(), f.clone()));
        }
        let object = templates.first()?.1.clone();
        let mut draft =
            Self { templates, selected: 0, name: String::new(), variant: String::new(), object, source: None, model: true, problem: None };
        draft.reset();
        Some(draft)
    }

    fn reset(&mut self) {
        self.object = self.templates[self.selected].1.clone();
        self.object.library_id = format!("project.{}", Guid::new());
        self.object.localized_names.clear();
        self.variant = self.object.types.keys().next().cloned().unwrap_or_default();
        self.name = format!("{} 1", self.templates[self.selected].0);
        self.problem = None;
    }

    fn apply_text(&mut self, source: &str) -> Result<(), String> {
        let value = serde_json::from_str(source).map_err(|e| e.to_string())?;
        let mut def = files::decode_object(std::path::Path::new("source.oas"), value)?;
        let name = def.as_object_mut().and_then(|o| o.remove("name")).ok_or("missing object name")?;
        let f: ObjectDefinition = serde_json::from_value(def).map_err(|e| e.to_string())?;
        if f.library_id != self.object.library_id || f.category != self.object.category {
            return Err(t(msg!("Keep the object ID and category")).into());
        }
        if !f.types.contains_key(&self.variant) {
            self.variant = f.types.keys().next().cloned().ok_or("missing variant")?;
        }
        self.name = name.as_str().ok_or("missing object name")?.to_owned();
        self.object = f;
        Ok(())
    }

    fn fields(&mut self, ui: &mut Ui, m: &Model) {
        let prev = self.selected;
        crate::dropdown::field(ui, "object-template").selected_text(&self.templates[self.selected].0).show_ui(ui, |ui| {
            for (i, (name, _)) in self.templates.iter().enumerate() {
                ui.selectable_value(&mut self.selected, i, name);
            }
        });
        if prev != self.selected {
            self.reset();
        }
        ui.label(t("Name"));
        ui.text_edit_singleline(&mut self.name);
        ui.label(t(msg!("Variant")));
        crate::dropdown::field(ui, "object-size").selected_text(&self.variant).show_ui(ui, |ui| {
            for key in self.object.types.keys() {
                ui.selectable_value(&mut self.variant, key.clone(), key);
            }
        });
        ui.separator();
        let states = self.object.input_states(&self.variant, &BTreeMap::new());
        let Some(values) = self.object.types.get_mut(&self.variant) else { return };
        ScrollArea::vertical().max_height(240.).show(ui, |ui| {
            for (i, detail) in self.object.nested_instances.iter_mut().enumerate() {
                ui.push_id(i, |ui| {
                    ui.label(format!("{} · {}", detail.object, detail.type_name));
                    if let Some(part) = self.object.nested.iter().find(|f| f.name == detail.object) {
                        crate::dropdown::field(ui, "detail-size").selected_text(&detail.type_name).show_ui(ui, |ui| {
                            for name in part.object.types.keys() {
                                ui.selectable_value(&mut detail.type_name, name.clone(), name);
                            }
                        });
                    }
                    ui.horizontal_wrapped(|ui| {
                        let [x, y] = &mut detail.at;
                        for (label, v) in [("X ", x), ("Y ", y), ("Z ", &mut detail.offset), ("° ", &mut detail.angle)] {
                            if let openarchistudio_core::object::Expr::Number(n) = v {
                                ui.add(egui::DragValue::new(n).prefix(label).speed(1.));
                            }
                        }
                    });
                    ui.separator();
                });
            }
            let hosted = self.object.category.hosted();
            let supports_grips = !self.object.category.is_paper() && self.object.adaptive.is_none();
            for p in &mut self.object.parameters {
                if p.instance || p.reporting || p.formula.is_some() || p.kind == Kind::ObjectVariant {
                    continue;
                }
                let mut value = values.get(&p.name).unwrap_or(&p.value).clone();
                let previous = value.clone();
                let range = p.input_range(states.get(&p.name));
                ui.push_id(&p.name, |ui| {
                    ui.label(p.input.as_ref().and_then(|s| s.title(crate::lang::get().code())).unwrap_or_else(|| t(&p.name)));
                    let field_width = ui.available_width();
                    if let Some(data) = p.input.as_ref().filter(|s| !s.choices.is_empty()) {
                        let text = |v: &Value| crate::properties::choice_word(data, v);
                        crate::dropdown::field(ui, "choices").selected_text(text(&value)).show_ui(ui, |ui| {
                            for v in data.choices.iter().filter(|v| range.allows(v)) {
                                ui.selectable_value(&mut value, v.clone(), text(v));
                            }
                        });
                    } else if p.kind == Kind::Material {
                        let mut name = value.as_str().unwrap_or_default().to_owned();
                        crate::attributes::material_parameter(ui, m, field_width, &mut name);
                        value = json!(name);
                    } else if p.kind.entry().is_some() {
                        crate::attributes::named_parameter(ui, m, p.kind, field_width, &mut value);
                    } else if p.kind.text() {
                        let mut s = value.as_str().unwrap_or_default().to_owned();
                        if ui.text_edit_singleline(&mut s).changed() {
                            value = json!(s);
                        }
                    } else if p.kind == Kind::YesNo {
                        let mut checked = value.as_bool().unwrap_or_else(|| value.as_f64().unwrap_or_default() != 0.);
                        if ui.checkbox(&mut checked, "").changed() {
                            value = json!(checked);
                        }
                    } else {
                        let mut x = value.as_f64().unwrap_or_default();
                        let mut drag = egui::DragValue::new(&mut x);
                        if range.min.is_some() || range.max.is_some() {
                            drag = drag
                                .range(range.min.unwrap_or(f64::NEG_INFINITY)..=range.max.unwrap_or(f64::INFINITY))
                                .clamp_existing_to_range(false);
                        }
                        drag = match p.kind {
                            Kind::Length => drag.suffix(" mm"),
                            Kind::Angle => drag.suffix("°"),
                            Kind::Integer => drag.max_decimals(0),
                            _ => drag,
                        };
                        let response = ui.add(drag);
                        if response.changed() {
                            value = if p.kind == Kind::Integer { json!(x.round() as i64) } else { json!(x) };
                        }
                        if let Some(bounds) = range.label(p.kind) {
                            response.on_hover_text(bounds);
                        }
                    }
                    if supports_grips
                        && let Some(input) = &mut p.input
                        && matches!(input.role, Some(InputRole::Width | InputRole::Depth))
                        && (!hosted || (p.name == "Width" && input.role == Some(InputRole::Width)))
                        && input.choices.is_empty()
                        && range.min.zip(range.max).is_some_and(|(lo, hi)| lo > 0. && hi > lo)
                    {
                        ui.horizontal_wrapped(|ui| {
                            ui.label(t(msg!("Plan grip"))).on_hover_text(t(msg!(
                                "Choose where the insertion point lies along this dimension. The step applies only to dragging."
                            )));
                            let label = |origin| match origin {
                                Some(Origin::Center) => t("Centre"),
                                Some(Origin::Start) => t("Start"),
                                Some(Origin::End) => t("End"),
                                None => t("Off"),
                            };
                            let mut origin = input.grip.map(|g| g.origin);
                            crate::dropdown::sized(ui, "grip", 78.).selected_text(label(origin)).show_ui(ui, |ui| {
                                for option in [None, Some(Origin::Center), Some(Origin::Start), Some(Origin::End)] {
                                    if !hosted || matches!(option, None | Some(Origin::Center)) {
                                        ui.selectable_value(&mut origin, option, label(option));
                                    }
                                }
                            });
                            input.grip = origin.map(|origin| PlanGrip { origin, step: input.grip.map_or(10., |g| g.step) });
                            if let Some(grip) = &mut input.grip {
                                ui.label(t("Step"));
                                ui.add(egui::DragValue::new(&mut grip.step).range(0.001..=f64::MAX).suffix(" mm"));
                            }
                        });
                    }
                });
                if value != previous {
                    values.insert(p.name.clone(), value);
                }
            }
        });
    }
}

impl BimApp {
    pub(crate) fn compose_object(&mut self) {
        let m = &self.session.model;
        match m.object_from_selection(&self.selection) {
            Ok(object) => {
                let label = t(msg!("Assembly"));
                let name = (1..).map(|i| format!("{label} {i}")).find(|name| !m.objects.contains_key(name)).unwrap_or_default();
                self.ac.objects.author = Some(Draft {
                    templates: vec![(label.into(), object.clone())],
                    selected: 0,
                    name,
                    variant: "Standard".into(),
                    object,
                    model: true,
                    source: None,
                    problem: None,
                });
            }
            Err(text) => self.status = Status { text, error: true },
        }
    }

    pub(super) fn author_object(&mut self, ctx: &Context, mut draft: Draft) {
        let m = Arc::clone(&self.session.model);
        let mut create = false;
        let mut cancel = false;
        let mut valid = false;
        let r = popup::Modal::new(UiId::new("object-author"), t(msg!("Create object"))).width(760.).show(ctx, |ui| {
            popup::body(ui, |ui| {
                ui.horizontal(|ui| {
                    if ui.selectable_label(draft.source.is_none(), t(msg!("Parameters"))).clicked() && draft.problem.is_none() {
                        draft.source = None;
                    }
                    if ui.selectable_label(draft.source.is_some(), t(msg!("Source"))).clicked() && draft.source.is_none() {
                        match files::object_source(&draft.name, &draft.object)
                            .and_then(|v| serde_json::to_string_pretty(&v).map_err(|e| e.to_string()))
                        {
                            Ok(source) => draft.source = Some(source),
                            Err(e) => draft.problem = Some(e),
                        }
                    }
                });
                ui.horizontal_top(|ui| {
                    ui.vertical(|ui| {
                        ui.set_width(355.);
                        if let Some(mut source) = draft.source.take() {
                            ScrollArea::both().max_height(390.).show(ui, |ui| {
                                if ui
                                    .add(egui::TextEdit::multiline(&mut source).code_editor().desired_width(330.).char_limit(2 << 20))
                                    .changed()
                                {
                                    draft.problem = draft.apply_text(&source).err();
                                }
                            });
                            draft.source = Some(source);
                        } else {
                            draft.fields(ui, &m);
                        }
                    });
                    controls::divider(ui, 409.);
                    ui.vertical(|ui| {
                        ui.set_width(352.);
                        ui.horizontal(|ui| {
                            ui.selectable_value(&mut draft.model, false, t("Plan"));
                            ui.selectable_value(&mut draft.model, true, "3D");
                        });
                        let f = &draft.object;
                        let result = (|| -> Result<_, String> {
                            if let Some(e) = &draft.problem {
                                return Err(e.clone());
                            }
                            if draft.name.trim().is_empty()
                                || m.objects.contains_key(draft.name.trim())
                                || m.objects.values().any(|old| old.library_id == f.library_id)
                            {
                                return Err(t(msg!("Choose a unique name and object ID")).into());
                            }
                            f.check(&|n| m.materials.contains_key(n))?;
                            let values = f.values(&draft.variant, &BTreeMap::new())?;
                            Ok((f.pieces(&values)?, f.marks(&values)?))
                        })();
                        match result {
                            Ok((pieces, marks)) => {
                                preview(
                                    ui,
                                    &m,
                                    &Preview { model: draft.model, front: f.category.hosted(), ..Default::default() },
                                    &pieces,
                                    &marks,
                                    327.,
                                    None,
                                );
                                valid = true;
                            }
                            Err(e) => {
                                ui.colored_label(pal().error, e);
                            }
                        }
                    });
                });
            });
            popup::footer(ui, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    create = ui.add_enabled(valid, egui::Button::new(t(msg!("Create")))).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if create {
            let mut def = json!(draft.object);
            def["name"] = json!(draft.name.trim());
            match self.exec("object_load", &json!({"objects":[def]})) {
                Ok(_) => {
                    if let Some(d) = self.ac.objects.dialog.as_mut() {
                        d.search.clear();
                        d.folder = None;
                        d.thumbnails.clear();
                        d.impact = None;
                        pick_entry(d, &self.session.model, draft.name.trim(), &draft.variant);
                    } else {
                        self.status = Status { text: format!("{} · {}", t(msg!("Created object")), draft.name.trim()), error: false };
                    }
                    return;
                }
                Err(e) => draft.problem = Some(e),
            }
        }
        self.ac.objects.author = Some(draft);
    }
}
