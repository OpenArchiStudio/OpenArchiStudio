//! Capture the current window without taking a screenshot. Isolation is
//! stored as stable references by the shared document command.
use super::{BimApp, Sheet, lang::t, objects::section, popup};
use egui::{Context, DragValue, Id as UiId};
use openarchistudio_core::{
    graphics::{self, Look},
    model::{Element, Id},
};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

pub(crate) struct Draft {
    name: String,
    replace: Option<Id>,
    documents: Vec<(Id, String)>,
    frame: Value,
    scale: f64,
    selected: Vec<Id>,
    selection_only: bool,
    sun: graphics::Sun,
    copy_angles: bool,
    sheet: Option<Id>,
    error: Option<String>,
}

impl BimApp {
    pub(crate) fn projection_from_window(&mut self) -> Option<(Value, Vec<Id>, graphics::Sun)> {
        let camera = self.orbit.camera?;
        let source = self.active_3d();
        let working = self.view_model();
        let m = &self.session.model;
        let mut frame = json!({"azimuth":camera.azimuth,"elevation":camera.elevation,"lens":camera.lens,
            "target":camera.target,"width":f64::from(camera.width)/camera.scale,"height":f64::from(camera.height)/camera.scale});
        if let Some(key) = source {
            frame["view"] = json!(key);
        }
        let live = source.or_else(|| working.default_3d());
        let look = Look::of_3d_view(&working, live);
        if self.temporary().is_some_and(|t| t.hides()) {
            let members: Vec<Id> = working
                .elements
                .iter()
                .filter_map(|(&id, e)| (graphics::is_model(graphics::category_of(&working, e)) && look.shows(id)).then_some(id))
                .collect();
            frame["ids"] = json!(members);
        }
        if let Some((lo, hi)) = look.section_box() {
            frame["section_box"] = json!({"min":lo,"max":hi,"on":true});
        }
        let selected = self
            .selection
            .iter()
            .copied()
            .filter(|&key| m.elements.get(key).is_some_and(|e| graphics::is_model(graphics::category_of(m, e)) && look.shows(key)))
            .collect::<Vec<_>>();
        Some((frame, selected, look.sun))
    }

    pub(crate) fn document_from_window(&mut self, replace: bool) {
        let Some((frame, selected, sun)) = self.projection_from_window() else {
            return;
        };
        let source = self.active_3d();
        let m = &self.session.model;
        let documents: Vec<_> = m
            .elements
            .iter()
            .filter_map(|(&id, e)| match e {
                Element::View3D(v) if v.document.is_some() => Some((id, v.name.clone())),
                _ => None,
            })
            .collect();
        let mut n = documents.len() + 1;
        let mut name = format!("{} {n}", t(msg!("3D Document")));
        while m.view_named(&name).is_some() {
            n += 1;
            name = format!("{} {n}", t(msg!("3D Document")));
        }
        let replace = if replace {
            source.filter(|id| documents.iter().any(|d| d.0 == *id)).or_else(|| documents.first().map(|d| d.0))
        } else {
            None
        };
        let scale = replace.or(source).and_then(|id| graphics::graphics_of(m, id)).and_then(|g| g.scale).unwrap_or(100.);
        self.document_draft = Some(Draft {
            name,
            replace,
            documents,
            frame,
            scale,
            sun,
            copy_angles: replace.is_none(),
            selection_only: !selected.is_empty(),
            selected,
            sheet: None,
            error: None,
        });
    }

    pub(crate) fn document_dialog(&mut self, ctx: &Context) {
        let Some(mut d) = self.document_draft.take() else { return };
        let m = &self.session.model;
        let mut apply = false;
        let mut cancel = false;
        let title = if d.replace.is_some() { msg!("Redefine 3D Document") } else { msg!("New 3D Document from Window") };
        let res = popup::Modal::new(UiId::new("document-3d"), t(title)).width(460.).show(ctx, |ui| {
            popup::body_salted(ui, "projection", |ui| {
                section(ui, msg!("3D Document"), true, |ui| {
                    if let Some(key) = &mut d.replace {
                        let current = d.documents.iter().find(|row| row.0 == *key).map(|row| row.1.as_str()).unwrap_or_default();
                        crate::dropdown::field(ui, "doc").selected_text(current).show_ui(ui, |ui| {
                            for (id, name) in &d.documents {
                                ui.selectable_value(key, *id, name);
                            }
                        });
                    } else {
                        ui.label(t("Name"));
                        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(f32::INFINITY));
                        ui.horizontal(|ui| {
                            ui.label(t("Scale"));
                            ui.add(DragValue::new(&mut d.scale).prefix("1:").range(1.0..=100000.));
                        });
                    }
                    if d.replace.is_some() {
                        ui.checkbox(&mut d.copy_angles, t(msg!("Copy sun position from the 3D window")));
                    } else {
                        ui.label(t(msg!("Sun position saved with this view")));
                    }
                    if d.copy_angles {
                        ui.horizontal(|ui| {
                            ui.label(format!("{}  {:.1}°", t("Sun azimuth"), d.sun.azimuth));
                            ui.label(format!("{}  {:.1}°", t("Altitude"), d.sun.altitude));
                        });
                    }
                    if !d.selected.is_empty() {
                        ui.checkbox(&mut d.selection_only, format!("{} · {}", t(msg!("Selection only")), d.selected.len()));
                    }
                    ui.horizontal(|ui| {
                        ui.label(t("Width"));
                        ui.monospace(format!("{:.0} mm", d.frame["width"].as_f64().unwrap_or_default()));
                        ui.separator();
                        ui.label(t("Height"));
                        ui.monospace(format!("{:.0} mm", d.frame["height"].as_f64().unwrap_or_default()));
                    });
                    if d.replace.is_none() && !m.sheets().is_empty() {
                        ui.separator();
                        ui.label(t("Place on Sheet"));
                        let label = |id| m.sheet(id).map(|s| format!("{}  {}", s.number, s.name)).unwrap_or_default();
                        let none = t("None");
                        crate::dropdown::field(ui, "doc-sheet")
                            .selected_text(d.sheet.map(label).unwrap_or_else(|| none.to_string()))
                            .show_ui(ui, |ui| {
                                ui.selectable_value(&mut d.sheet, None, none);
                                for id in m.sheets() {
                                    ui.selectable_value(&mut d.sheet, Some(id), label(id));
                                }
                            });
                    }
                });
                if let Some(error) = &d.error {
                    ui.colored_label(crate::pal().error, error);
                }
            });
            popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if cancel || res.should_close() {
            return;
        }
        if apply {
            let mut args = d.frame.clone();
            if let Some(id) = d.replace {
                args["replace"] = json!(id);
                if d.copy_angles {
                    args["sun"] = json!({"azimuth":d.sun.azimuth,"altitude":d.sun.altitude});
                }
            } else {
                args["sun"] = json!(d.sun);
                args["name"] = json!(d.name);
                args["scale"] = json!(d.scale);
            }
            if d.selection_only {
                args["ids"] = json!(d.selected);
            }
            if let Some(sheet) = d.sheet {
                args["sheet"] = json!(sheet);
            }
            match self.exec("document_3d", &args) {
                Ok(result) => {
                    self.temp_reset();
                    self.selection.clear();
                    if let Some(sheet) = d.sheet {
                        self.open_sheet(Sheet::Paper(sheet));
                    } else {
                        self.open_3d(result["id"].as_u64());
                    }
                    return;
                }
                Err(e) => d.error = Some(e),
            }
        }
        self.document_draft = Some(d);
    }
}
