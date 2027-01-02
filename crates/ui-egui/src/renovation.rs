//! Project filters and their lower-priority graphic rules share one undo step.
use super::{BimApp, lang::t, popup};
use egui::{Button, Color32, Context, Id as UiId, Rect, Sense, StrokeKind, Ui, pos2, vec2};
use openarchistudio_core::{
    graphic_overrides::{Catalogue, Criterion, Ink, Rule, Test},
    graphics,
    model::{Element, Id, Model},
    phasing::{PhaseFilter, Presentation, Status},
    renovation::*,
};
use openarchistudio_i18n::msg;
use serde_json::json;
use std::collections::BTreeMap;

pub(crate) const TITLE: &str = msg!("Renovation Filter Options");
const FILTERS: &str = msg!("Renovation Filters");
const NONE: &str = msg!("No renovation filter");
const ROWS: [(usize, &str); 3] = [(0, msg!("Existing elements")), (2, msg!("Elements to demolish")), (1, msg!("New elements"))];
const FLAGS: [(u16, &str); 11] = [
    (HIDE_MARKERS, msg!("Hide opening dimension markers")),
    (HIDE_SYMBOL, msg!("Hide door, window, skylight and opening symbols")),
    (HIDE_ROOMS, msg!("Hide zones")),
    (HIDE_OBJECTS, msg!("Hide objects")),
    (SOLID, msg!("Solid cut fill")),
    (TRANSPARENT, msg!("Transparent cut fill")),
    (NO_JOIN, msg!("Do not intersect")),
    (CROSS, msg!("Mark openings with an X")),
    (DEMOLISH_INFILL, msg!("Draw infill outlines as demolished")),
    (KEEP_NOTES, msg!("Keep original dimensions, text and labels")),
    (KEEP_DRAFTING, msg!("Keep original lines and drafting fills")),
];

pub(super) fn combo(ui: &mut Ui, m: &Model, id: Id, chosen: &mut Option<String>, drawing: bool) {
    let inherited = if let Some(Element::Viewport(v)) = m.elements.get(id) {
        format!("{} · {}", t(msg!("Source view")), m.renovation_name(v.view).unwrap_or(t(NONE)))
    } else {
        t(NONE).to_owned()
    };
    let name = chosen.as_deref().map_or(inherited.as_str(), |s| if s.is_empty() { t(NONE) } else { s });
    crate::dropdown::field(ui, ("renovation", id)).selected_text(name).show_ui(ui, |ui| {
        ui.selectable_value(chosen, None, inherited);
        if drawing {
            ui.selectable_value(chosen, Some(String::new()), t(NONE));
        }
        for name in m.phase_filters.keys() {
            ui.selectable_value(chosen, Some(name.clone()), name);
        }
    });
}

pub(crate) struct Editor {
    filters: BTreeMap<String, PhaseFilter>,
    renamed: BTreeMap<String, String>,
    current: String,
    typing: Option<String>,
    target: Option<Id>,
    pub(super) rules: Catalogue,
    error: Option<String>,
}
impl BimApp {
    pub(crate) fn edit_renovation(&mut self) {
        let m = &self.session.model;
        let target = self
            .layer_id()
            .filter(|&id| graphics::graphics_of(m, id).is_some_and(|g| g.controlled_by(m, graphics::Group::Phase).is_none()));
        let mut filters = m.phase_filters.clone();
        if filters.is_empty() {
            filters.insert(t(msg!("All elements")).to_owned(), PhaseFilter::default());
        }
        let current = target
            .and_then(|id| m.renovation_name(m.guid(id)))
            .map(str::to_owned)
            .or_else(|| filters.keys().next().cloned())
            .unwrap_or_default();
        self.renovation_editor = Some(Editor {
            filters,
            current,
            target,
            renamed: Default::default(),
            rules: m.project_layers.overrides.catalogue.clone(),
            typing: None,
            error: None,
        });
    }
    pub(crate) fn renovation_choices(&mut self, ui: &mut Ui) {
        let m = self.session.model.clone();
        if let Some(id) = self.layer_id().filter(|&id| graphics::graphics_of(&m, id).is_some()) {
            let now = m.renovation_name(m.guid(id));
            ui.add_enabled_ui(self.controlled_by(graphics::Group::Phase).is_none(), |ui| {
                for choice in std::iter::once(None).chain(m.phase_filters.keys().map(|n| Some(n.as_str()))) {
                    if ui.selectable_label(now == choice, choice.unwrap_or(t(NONE))).clicked() {
                        self.run("renovation_filters", json!({"target":id,"set":choice}));
                        ui.close();
                    }
                }
            });
            ui.separator();
        }
        if ui.button(t(TITLE)).clicked() {
            self.edit_renovation();
            ui.close();
        }
    }
    pub(crate) fn renovation_window(&mut self, ctx: &Context) {
        if self.graphic_editor.is_some() {
            return;
        }
        let Some(mut d) = self.renovation_editor.take() else { return };
        let m = self.session.model.clone();
        let (mut ok, mut cancel, mut import, mut export, mut rules) = (false, false, false, false, false);
        let width = (ctx.content_rect().width() - 44.).clamp(590., 776.);
        let height = (ctx.content_rect().height() - 138.).clamp(420., 520.);
        let modal = popup::Modal::new(UiId::new("renovation-editor"), t(TITLE)).width(width).show(ctx, |ui| {
            popup::body_salted(ui, "renovation", |ui| {
                let left = ui.available_width() * 0.569;
                ui.horizontal_top(|ui| {
                    ui.allocate_ui_with_layout(vec2(left, height), egui::Layout::top_down(egui::Align::Min), |ui| {
                        ui.set_width(left);
                        bar(ui, FILTERS);
                        d.list(ui, &m, &mut import, &mut export);
                        ui.add_space(3.);
                        bar(ui, msg!("Filter settings"));
                        d.settings(ui, height);
                    });
                    let (r, _) = ui.allocate_exact_size(vec2(1., height), Sense::hover());
                    ui.painter().vline(r.center().x, r.y_range(), ui.visuals().widgets.noninteractive.bg_stroke);
                    ui.vertical(|ui| {
                        ui.label(t("Preview"));
                        d.preview(ui, &m, height - 59.);
                        rules = ui.add_sized([ui.available_width(), 25.], Button::new(t(msg!("Graphic Override Rules")))).clicked();
                    });
                });
                if let Some(e) = &d.error {
                    ui.colored_label(crate::pal().error, e);
                }
            });
            popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ok = ui.add_sized([90., 24.], Button::new(t("OK"))).clicked();
                    cancel = ui.add_sized([90., 24.], Button::new(t("Cancel"))).clicked();
                })
                .inner
            });
        });
        if cancel || modal.should_close() {
            return;
        }
        if ok && d.commit_name(&m) {
            let mut args = json!({"catalogue":d.filters,"renamed":d.renamed});
            if let Some(id) = d.target {
                args["target"] = json!(id);
                args["set"] = json!(d.current);
            }
            let mut cmds = vec![("renovation_filters", args)];
            if d.rules != m.project_layers.overrides.catalogue {
                cmds.push(("graphic_overrides", json!({"catalogue":d.rules})));
            }
            match self.exec_batch(TITLE, &cmds) {
                Ok(_) => return,
                Err(e) => d.error = Some(e),
            }
        }
        if rules {
            d.defaults();
            self.open_renovation_rules(&d.rules);
        }
        if import {
            let dialog = rfd::AsyncFileDialog::new().add_filter(t(FILTERS), &["xml", "XML"]);
            self.ask_file(ctx, dialog, false, |app, path| {
                let Some(d) = app.renovation_editor.as_mut() else { return };
                match std::fs::read_to_string(path).map_err(|e| e.to_string()).and_then(|xml| parse_xml(&xml)) {
                    Ok((name, filter)) => d.add(name, filter),
                    Err(e) => d.error = Some(e),
                }
            });
        }
        if export
            && d.commit_name(&m)
            && let Some(f) = d.filters.get(&d.current)
        {
            let xml = f.renovation_xml(&d.current);
            let name = format!("{}.xml", d.current.replace(['/', '\\', ':', '*', '?', '"', '<', '>', '|'], "-"));
            let dialog = rfd::AsyncFileDialog::new().add_filter(t(FILTERS), &["xml"]).set_file_name(name);
            self.ask_file(ctx, dialog, true, move |app, path| {
                if let Err(e) = std::fs::write(path, &xml)
                    && let Some(d) = app.renovation_editor.as_mut()
                {
                    d.error = Some(e.to_string())
                }
            });
        }
        self.renovation_editor = Some(d);
    }
}
fn bar(ui: &mut Ui, label: &str) {
    egui::Frame::new().fill(ui.visuals().widgets.inactive.bg_fill).inner_margin(5).show(ui, |ui| {
        ui.set_min_width(ui.available_width());
        ui.strong(t(label).to_uppercase());
    });
}
impl Editor {
    fn defaults(&mut self) {
        for (i, label) in ROWS {
            let s = ORDER[i];
            if self.rules.rules.values().any(|r| r.renovation_status() == Some(s)) {
                continue;
            }
            let Some(key) = (1..).find(|k| !self.rules.rules.contains_key(k)) else { return };
            let color = match s {
                Status::New => [30, 91, 178],
                Status::Demolished => [195, 52, 36],
                _ => [83, 83, 83],
            };
            let name = format!("{} · {}", t(msg!("Renovation")), t(label));
            self.rules.rules.insert(
                key,
                Rule {
                    name,
                    renovation: true,
                    criteria: vec![Criterion { test: Test::Status(s), exclude: false }],
                    pen: Some(Ink::Color(color)),
                    ..Default::default()
                },
            );
        }
        if let Some(f) = self.filters.get_mut(&self.current) {
            f.renovation.get_or_insert_with(Default::default);
        }
    }
    fn add(&mut self, base: String, mut f: PhaseFilter) {
        let mut names = std::iter::once(base.clone()).chain((2..).map(|i| format!("{base} ({i})")));
        let Some(name) = names.find(|n| !self.filters.contains_key(n)) else { return };
        f.renovation.get_or_insert_with(Default::default).source = None;
        self.filters.insert(name.clone(), f);
        self.current = name;
        self.typing = None;
        self.error = None;
    }
    fn commit_name(&mut self, m: &Model) -> bool {
        if let Some(name) = &self.typing {
            let name = name.trim().to_owned();
            if name != self.current {
                if name.is_empty() || self.filters.keys().any(|n| n.to_lowercase() == name.to_lowercase()) {
                    self.error = Some(t(msg!("Choose a unique filter name")).to_owned());
                    return false;
                }
                let old =
                    self.renamed.iter().find(|(_, v)| **v == self.current).map(|(k, _)| k.clone()).unwrap_or_else(|| self.current.clone());
                if m.phase_filters.contains_key(&old) {
                    self.renamed.insert(old, name.clone());
                }
                if let Some(f) = self.filters.remove(&self.current) {
                    self.filters.insert(name.clone(), f);
                }
                self.current = name;
            }
        }
        self.typing = None;
        self.error = None;
        true
    }
    fn list(&mut self, ui: &mut Ui, m: &Model, import: &mut bool, export: &mut bool) {
        if let Some(name) = &mut self.typing {
            let mut save = false;
            ui.horizontal(|ui| {
                let r = ui.add_sized([ui.available_width() - 61., 22.], egui::TextEdit::singleline(name));
                save = ui.button(t("OK")).clicked() || r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            });
            if save {
                self.commit_name(m);
            }
        }
        ui.horizontal_top(|ui| {
            let w = (ui.available_width() * 0.38).min(157.);
            let left = ui.available_width() - w - 10.;
            ui.allocate_ui_with_layout(vec2(left, 136.), egui::Layout::top_down(egui::Align::Min), |ui| {
                ui.set_width(left);
                egui::Frame::new().fill(ui.visuals().extreme_bg_color).show(ui, |ui| {
                    egui::ScrollArea::vertical().id_salt("filters").auto_shrink([false, false]).max_height(136.).show(ui, |ui| {
                        ui.spacing_mut().item_spacing.y = 1.;
                        for name in self.filters.keys() {
                            let r = ui
                                .add_sized([ui.available_width(), 21.], Button::selectable(self.current == *name, name).truncate())
                                .on_hover_text(name);
                            if r.clicked() {
                                self.current = name.clone();
                                self.typing = None;
                                self.error = None;
                            }
                            if r.double_clicked() {
                                self.typing = Some(name.clone());
                            }
                        }
                    });
                });
            });
            ui.vertical(|ui| {
                ui.spacing_mut().item_spacing.y = 4.;
                if ui.add_sized([w, 24.], Button::new(t("Duplicate"))).clicked()
                    && let Some(f) = self.filters.get(&self.current).cloned()
                {
                    self.add(self.current.clone(), f);
                    self.typing = Some(self.current.clone());
                }
                if ui.add_sized([w, 24.], Button::new(t("Rename"))).clicked() {
                    self.typing = Some(self.current.clone());
                }
                let used = m
                    .elements
                    .values()
                    .filter_map(graphics::graphics_of_element)
                    .chain(m.view_templates.values().map(|t| &t.graphics))
                    .filter_map(|g| g.phase_filter.as_ref())
                    .chain(m.project_layers.overrides.drawing_filters.values())
                    .chain(m.project_layers.overrides.element_filters.values())
                    .any(|n| *self.renamed.get(n).unwrap_or(n) == self.current);
                if ui
                    .add_enabled_ui(!used && self.filters.len() > 1, |ui| ui.add_sized([w, 24.], Button::new(t("Delete"))))
                    .inner
                    .on_disabled_hover_text(t(msg!("Remove assignments before deleting")))
                    .clicked()
                {
                    self.filters.remove(&self.current);
                    self.renamed.retain(|_, n| *n != self.current);
                    self.current = self.filters.keys().next().cloned().unwrap_or_default();
                    self.typing = None;
                }
                *import = ui.add_sized([w, 24.], Button::new(t("Import…"))).clicked();
                *export = ui.add_sized([w, 24.], Button::new(t("Export…"))).clicked();
            });
        });
    }
    fn settings(&mut self, ui: &mut Ui, h: f32) {
        let Some(f) = self.filters.get_mut(&self.current) else { return };
        let action = |how| {
            t(match how {
                Presentation::ByCategory => msg!("Show"),
                Presentation::Overridden => msg!("Override"),
                Presentation::NotDisplayed => msg!("Hide"),
            })
        };
        for (i, label) in ROWS {
            let s = ORDER[i];
            ui.horizontal(|ui| {
                let w = ui.available_width() * 0.56;
                ui.add_sized([w, 23.], egui::Label::new(t(label)).halign(egui::Align::Min).truncate());
                let mut how = f.of(s);
                crate::dropdown::sized(ui, ("action", i), ui.available_width() - 2.).selected_text(action(how)).show_ui(ui, |ui| {
                    for value in [Presentation::ByCategory, Presentation::NotDisplayed, Presentation::Overridden] {
                        ui.selectable_value(&mut how, value, action(value));
                    }
                });
                if how != f.of(s) {
                    f.set(s, how);
                    f.renovation.get_or_insert_with(Default::default);
                }
            });
        }
        ui.label(t(msg!("Additional filter options")));
        egui::Frame::new().fill(ui.visuals().extreme_bg_color).inner_margin(3).show(ui, |ui| {
            egui::ScrollArea::vertical()
                .id_salt(("extra", &self.current))
                .max_height((h - 324. - if self.typing.is_some() { 28. } else { 0. }).max(89.))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    let mut options = f.renovation.clone().unwrap_or_default();
                    for (i, label) in ROWS {
                        ui.add_enabled_ui(f.of(ORDER[i]) != Presentation::NotDisplayed, |ui| {
                            ui.strong(t(label));
                            for (flag, word) in FLAGS {
                                if options.available[i] & flag == 0 {
                                    continue;
                                }
                                if flag == KEEP_NOTES {
                                    ui.strong(t(msg!("Annotation elements")));
                                }
                                let bits = &mut options.checked[i];
                                let mut checked = *bits & flag != 0;
                                if ui.checkbox(&mut checked, t(word)).changed() {
                                    if checked {
                                        if flag == SOLID || flag == TRANSPARENT {
                                            *bits &= !(SOLID | TRANSPARENT);
                                        }
                                        *bits |= flag;
                                    } else {
                                        *bits &= !flag;
                                    }
                                    f.renovation = Some(options.clone());
                                }
                            }
                        });
                        ui.separator();
                    }
                });
        });
    }
    fn preview(&self, ui: &mut Ui, m: &Model, h: f32) {
        let Some(f) = self.filters.get(&self.current) else { return };
        let palette = self.target.map_or(m.pen_sets.model, |id| m.pen_set(id));
        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), h), Sense::hover());
        let p = ui.painter_at(r);
        p.rect(r, 0., Color32::WHITE, (1., Color32::LIGHT_GRAY), StrokeKind::Inside);
        let k = ((r.width() - 16.) / 230.).min((r.height() - 20.) / 226.);
        let xy = |x: f32, y: f32| r.center() + vec2((x - 115.) * k, (y - 113.) * k);
        for (i, _) in ROWS {
            let s = ORDER[i];
            let how = f.of(s);
            if how == Presentation::NotDisplayed {
                continue;
            }
            let flags = f.flags(s);
            let custom =
                self.rules.rules.values().find(|r| !r.inactive && r.renovation_status() == Some(s) && how == Presentation::Overridden);
            let rgb = |v: Ink| crate::graphic_overrides::rgb(m, palette, v);
            let line = custom.and_then(|r| r.pen).map(rgb).unwrap_or(Color32::from_gray(53));
            let fill = if flags & TRANSPARENT != 0 {
                Color32::TRANSPARENT
            } else if flags & SOLID != 0 {
                line
            } else {
                custom.and_then(|r| r.background).map(rgb).unwrap_or(Color32::from_gray(225))
            };
            let stroke = (1.1, line);
            let wall = |x, y, w, b| {
                let a = Rect::from_min_max(xy(x, y), xy(x + w, y + b));
                p.rect(a, 0., fill, stroke, StrokeKind::Inside);
                if flags & (SOLID | TRANSPARENT) == 0 {
                    let q = p.with_clip_rect(a.intersect(p.clip_rect()));
                    for j in -40..40 {
                        let x = a.left() + j as f32 * 6. * k;
                        q.line_segment([pos2(x, a.bottom()), pos2(x + a.height(), a.top())], (0.55, line.gamma_multiply(0.65)));
                    }
                }
            };
            let door = |x, y| {
                let width = 34.;
                if flags & HIDE_SYMBOL == 0 {
                    p.line_segment([xy(x, y), xy(x, y - width)], stroke);
                    let mut a = xy(x, y - width);
                    for i in 1..=16 {
                        let t = std::f32::consts::FRAC_PI_2 * i as f32 / 16.;
                        let b = xy(x + width * t.sin(), y - width * t.cos());
                        p.line_segment([a, b], (0.7, line));
                        a = b;
                    }
                }
                if flags & CROSS != 0 {
                    for (dy, ey) in [(-5., 5.), (5., -5.)] {
                        p.line_segment([xy(x, y + dy), xy(x + width, y + ey)], stroke);
                    }
                }
                if flags & HIDE_MARKERS == 0 {
                    p.circle_stroke(xy(x + width / 2., y + 10.), 4. * k, stroke);
                }
            };
            match s {
                Status::Existing => {
                    wall(12., 15., 12., 196.);
                    wall(206., 15., 12., 196.);
                    wall(24., 15., 182., 12.);
                    wall(24., 199., 24., 12.);
                    wall(82., 199., 124., 12.);
                    door(48., 199.);
                    if flags & HIDE_OBJECTS == 0 {
                        for x in [36., 73., 110.] {
                            p.rect(Rect::from_min_max(xy(x, 36.), xy(x + 33., 56.)), 2., Color32::WHITE, stroke, StrokeKind::Inside);
                        }
                    }
                }
                Status::Demolished => {
                    wall(24., 113., 36., 8.);
                    wall(94., 113., 112., 8.);
                    door(60., 113.);
                    if flags & HIDE_OBJECTS == 0 {
                        p.circle_stroke(xy(157., 76.), 22. * k, stroke);
                    }
                }
                _ => {
                    wall(121., 70., 8., 129.);
                    wall(129., 155., 22., 8.);
                    wall(185., 155., 21., 8.);
                    door(151., 155.);
                }
            }
        }
    }
}
