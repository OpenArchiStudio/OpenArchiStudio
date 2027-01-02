//! Indexed pen sets. A draft belongs to this dialog until the user applies it.
use super::{
    BimApp,
    lang::t,
    objects::{controls, section},
    popup,
};
use egui::{Color32, Context, DragValue, Id as UiId, Rect, Sense, Stroke, StrokeKind, Ui, pos2, vec2};
use openarchistudio_core::{
    model::{Id, Model},
    pen_sets::{Book, Set},
};
use openarchistudio_i18n::msg;
use serde_json::json;
use std::sync::Arc;

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Editor {
    target: Option<Id>,
    book: Book,
    current: u32,
    number: u8,
    search: String,
    naming: Option<(bool, String)>,
    color: Option<Color32>,
    points: bool,
    error: Option<String>,
    assign: bool,
}
fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub(super) fn combo(ui: &mut Ui, m: &Model, id: Id, chosen: &mut u32, drawing: bool) {
    let inherited = if drawing { t(msg!("Source view")) } else { t("Automatic") };
    let label = m.pen_sets.sets.get(chosen).map_or(inherited, |s| &s.name);
    crate::dropdown::field(ui, ("pen-choice", id)).selected_text(label).show_ui(ui, |ui| {
        ui.selectable_value(chosen, 0, inherited);
        for (k, set) in m.pen_sets.ordered() {
            ui.selectable_value(chosen, k, &set.name);
        }
    });
}

fn nib(ui: &mut Ui) -> egui::Response {
    let (r, response) = ui.allocate_exact_size(vec2(21., 21.), Sense::click());
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, t(msg!("Pens and Colors"))));
    let p = ui.painter();
    let at = r.center();
    if response.hovered() {
        p.rect_filled(r, 1., ui.visuals().widgets.hovered.bg_fill);
    }
    let ink = ui.visuals().text_color();
    let line = Stroke::new(1.2, ink);
    let dot = |x, y| at + vec2(x, y);
    p.line_segment([dot(-3., -8.), dot(-3., 1.)], line);
    p.line_segment([dot(3., -8.), dot(3., 1.)], line);
    p.line_segment([dot(-3., 1.), dot(3., 1.)], line);
    p.line_segment([dot(-3., 1.), dot(0., 6.)], line);
    p.line_segment([dot(3., 1.), dot(0., 6.)], line);
    p.line_segment([dot(0., 4.), dot(0., 9.)], line);
    response.on_hover_text(t(msg!("Pens and Colors")))
}
impl BimApp {
    pub(crate) fn open_pens(&mut self) {
        let m = &self.session.model;
        let target = self.layer_id();
        let mut book = m.pen_sets.clone();
        let mut current = target.map_or(book.model, |v| m.pen_set(v));
        if current == 0 {
            let mut n = 1;
            while book.sets.contains_key(&n) {
                n += 1;
            }
            let mut name = t("Line Weights").to_string();
            while book.sets.values().any(|s| s.name.eq_ignore_ascii_case(&name)) {
                name.push_str(" ·");
            }
            book.sets.insert(n, Arc::new(Set::new(name)));
            current = n;
        }
        let number = self.selection.first().and_then(|id| m.element_pen(*id)).or(self.ac.transfer.pen).unwrap_or(1);
        self.pens = Some(Editor {
            target,
            book,
            current,
            number,
            search: String::new(),
            naming: None,
            color: None,
            points: false,
            error: None,
            assign: false,
        });
    }
    pub(crate) fn pen_picker(&mut self, ui: &mut Ui) {
        if nib(ui).clicked() {
            self.open_pens();
        }
        let m = Arc::clone(&self.session.model);
        let target = self.layer_id();
        let active = target.map_or(m.pen_sets.model, |v| m.pen_set(v));
        let name = m.pen_sets.sets.get(&active).map_or(t("Line Weights"), |v| v.name.as_str());
        let r = crate::footer::selector(ui, name).on_hover_text(name);
        egui::Popup::menu(&r).show(|ui| {
            ui.set_min_width(182.);
            let mut selected = active;
            for (key, s) in m.pen_sets.ordered() {
                let mark = if key == active { "✓" } else { "   " };
                if ui.selectable_label(key == active, format!("{mark}  {}", s.name)).clicked() {
                    selected = key;
                    ui.close();
                }
            }
            if !m.pen_sets.sets.is_empty() {
                ui.separator();
                if ui.button(t("Automatic")).clicked() {
                    selected = 0;
                    ui.close();
                }
            }
            if ui.button(t(msg!("Pens and Colors"))).clicked() {
                self.open_pens();
                ui.close();
            }
            if selected != active {
                let mut args = json!({"set":selected});
                if let Some(id) = target {
                    args["view"] = json!(id);
                }
                self.run("pen_sets", args);
            }
        });
    }
    pub(crate) fn pens_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.pens.take() else { return };
        let m = Arc::clone(&self.session.model);
        let layout = d.target.is_some_and(|id| m.sheet(id).is_some());
        let title = if layout { msg!("Pens and Colors (Layout Book)") } else { msg!("Pens and Colors (Model Views)") };
        let mut apply = false;
        let mut close = false;
        let coloring = d.color.is_some();
        let editing = d.naming.is_some();
        let heading = if coloring { format!("{} · {}", t("Color"), d.number) } else { t(title).to_string() };
        let result =
            popup::Modal::new(UiId::new(("pen-sets", coloring)), &heading).width(if coloring { 478. } else { 570. }).show(ctx, |ui| {
                popup::body_salted(ui, coloring, |ui| {
                    if let Some(color) = &mut d.color {
                        color_panel(ui, color);
                        return;
                    }
                    ui.spacing_mut().item_spacing.y = 4.;
                    section(ui, msg!("Available pen sets"), true, |ui| d.list(ui, &m));
                    let caption = d.book.sets[&d.current].name.clone();
                    section(ui, &caption, true, |ui| d.grid(ui));
                    if !self.selection.is_empty()
                        && self.selection.iter().all(|i| m.elements.get(*i).is_some_and(openarchistudio_core::project_layers::assignable))
                    {
                        ui.checkbox(&mut d.assign, format!("{} · {}", t(msg!("Assign pen to selection")), self.selection.len()));
                    }
                    if let Some(e) = &d.error {
                        ui.colored_label(crate::pal().error, e);
                    }
                });
                popup::footer(ui, |ui| {
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        apply = ui.add_sized([90., 24.], egui::Button::new(t("OK"))).clicked();
                        close = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                    });
                });
            });
        if close || result.should_close() {
            if coloring {
                d.color = None;
            } else if editing {
                d.naming = None;
                d.error = None;
            } else {
                return;
            }
        } else if apply {
            if let Some(c) = d.color.take() {
                d.pen_mut().rgb = [c.r(), c.g(), c.b()];
            } else if d.naming.is_some() {
                d.finish_name(&m);
            } else {
                let mut args = json!({"set":d.current});
                if d.book.sets != m.pen_sets.sets {
                    args["catalogue"] = json!(d.book.sets);
                }
                if let Some(id) = d.target {
                    args["view"] = json!(id);
                }
                if d.assign {
                    args["ids"] = json!(self.selection);
                    args["number"] = json!(d.number);
                }
                match self.exec("pen_sets", &args) {
                    Ok(_) => return,
                    Err(e) => d.error = Some(e),
                }
            }
        }
        self.pens = Some(d);
    }
}
impl Editor {
    fn pen_mut(&mut self) -> &mut openarchistudio_core::pen_sets::Entry {
        let i = self.number as usize - 1;
        let set = self.book.sets.entry(self.current).or_insert_with(|| Arc::new(Set::new(t("Line Weights").to_string())));
        &mut Arc::make_mut(set).pens[i]
    }
    fn finish_name(&mut self, m: &Model) {
        let Some((copy, text)) = &self.naming else { return };
        let name = text.trim().to_string();
        if name.is_empty()
            || self.book.sets.iter().any(|(&id, s)| (*copy || id != self.current) && s.name.trim().to_lowercase() == name.to_lowercase())
        {
            self.error = Some(t(msg!("Choose a unique pen set name")).to_string());
            return;
        }
        let mut set = self.book.sets[&self.current].clone();
        if *copy {
            if let Some(original) = m.pen_sets.sets.get(&self.current) {
                self.book.sets.insert(self.current, original.clone());
            }
            let mut key = 1;
            while self.book.sets.contains_key(&key) {
                key += 1;
            }
            self.current = key;
        }
        Arc::make_mut(&mut set).name = name;
        self.book.sets.insert(self.current, set);
        self.search.clear();
        self.error = None;
        self.naming = None;
    }
    fn list(&mut self, ui: &mut Ui, m: &Model) {
        ui.add_sized([ui.available_width(), 23.], egui::TextEdit::singleline(&mut self.search).hint_text(t("Search…")));
        let q = self.search.to_lowercase();
        controls::well().show(ui, |ui| {
            ui.spacing_mut().item_spacing.y = 0.;
            egui::ScrollArea::vertical().id_salt("pen-names").max_height(122.).auto_shrink([false, false]).show(ui, |ui| {
                for (id, set) in self.book.ordered() {
                    if !q.is_empty() && !set.name.to_lowercase().contains(&q) {
                        continue;
                    }
                    let r = ui.add_sized([ui.available_width(), 20.], egui::Button::selectable(id == self.current, &set.name).truncate());
                    if r.clicked() {
                        self.current = id;
                        self.naming = None;
                        self.error = None;
                    }
                }
            });
        });
        ui.horizontal(|ui| {
            let title = &self.book.sets[&self.current].name;
            if ui.add_sized([157., 23.], egui::Button::new(t("Save As"))).clicked() {
                self.naming = Some((true, format!("{title} (2)")));
            }
            if ui.add_sized([157., 23.], egui::Button::new(t("Rename"))).clicked() {
                self.naming = Some((false, title.clone()));
            }
            let can = self.book.sets.len() > 1 && !self.book.in_use(self.current);
            if ui.add_enabled_ui(can, |ui| ui.add_sized([157., 23.], egui::Button::new(t("Delete")))).inner.clicked() {
                self.book.sets.remove(&self.current);
                if let Some((&key, _)) = self.book.sets.first_key_value() {
                    self.current = key;
                }
                self.naming = None;
            }
        });
        let mut confirm = false;
        if let Some((copy, name)) = &mut self.naming {
            ui.horizontal(|ui| {
                ui.label(t("Name"));
                ui.add_sized([286., 23.], egui::TextEdit::singleline(name));
                confirm = ui.button(t(if *copy { "Save As" } else { "Rename" })).clicked();
            });
        }
        if confirm {
            self.finish_name(m);
        }
    }
    fn grid(&mut self, ui: &mut Ui) {
        ui.horizontal_top(|ui| {
            let step = 16.;
            let (r, response) = ui.allocate_exact_size(vec2(20. * step, 13. * step), Sense::click());
            let p = ui.painter_at(r);
            let mut hover = None;
            let number = &mut self.number;
            for (i, e) in self.book.sets[&self.current].pens.iter().enumerate() {
                let item = (i + 1) as u8;
                let rect = Rect::from_min_size(r.min + vec2((i % 20) as f32 * step, (i / 20) as f32 * step), vec2(step, step));
                let color = rgb(e.rgb);
                p.rect_filled(rect.shrink(0.5), 0., color);
                if response.hover_pos().is_some_and(|pt| rect.contains(pt)) {
                    hover = Some(format!("{item}  ·  {:.2} mm  ·  {}", e.mm, e.description));
                    if response.clicked() || response.double_clicked() {
                        *number = item;
                    }
                    if response.double_clicked() {
                        self.color = Some(color);
                    }
                }
                if *number == item {
                    p.rect_stroke(rect, 0., Stroke::new(3., Color32::WHITE), StrokeKind::Inside);
                    p.rect_stroke(rect.shrink(1.), 0., Stroke::new(1., Color32::BLACK), StrokeKind::Inside);
                }
            }
            p.rect_stroke(r, 0., Stroke::new(1., crate::pal().border), StrokeKind::Outside);
            if let Some(s) = hover {
                response.on_hover_text(s);
            }
            ui.add_space(12.);
            ui.vertical(|ui| {
                ui.set_width(178.);
                ui.horizontal(|ui| {
                    let c = rgb(self.book.sets[&self.current].pens[self.number as usize - 1].rgb);
                    if ui.add_sized([82., 24.], egui::Button::new("").fill(c)).on_hover_text(t("Color")).clicked() {
                        self.color = Some(c);
                    }
                    ui.label(t("Pen"));
                    ui.add(DragValue::new(&mut self.number).range(1..=255));
                });
                ui.add_space(7.);
                ui.label(t(msg!("Pen weight")));
                let factor = if self.points { 72. / 25.4 } else { 1. };
                let mut width = self.pen_mut().mm * factor;
                ui.horizontal(|ui| {
                    if ui
                        .add_sized(
                            [85., 23.],
                            DragValue::new(&mut width).range(0.0..=100. * factor).speed(0.01).min_decimals(2).max_decimals(4),
                        )
                        .changed()
                    {
                        self.pen_mut().mm = width / factor;
                    }
                    crate::dropdown::sized(ui, "pen-units", 59.).selected_text(if self.points { "pt" } else { "mm" }).show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.points, false, "mm");
                        ui.selectable_value(&mut self.points, true, "pt");
                    });
                });
                ui.add_space(6.);
                ui.label(t("Description"));
                ui.add_sized([174., 23.], egui::TextEdit::singleline(&mut self.pen_mut().description));
                let entry = &self.book.sets[&self.current].pens[self.number as usize - 1];
                let (rect, _) = ui.allocate_exact_size(vec2(174., 26.), Sense::hover());
                let y = rect.center().y;
                ui.painter().line_segment(
                    [pos2(rect.left(), y), pos2(rect.right(), y)],
                    Stroke::new((entry.mm as f32 * 96. / 25.4).clamp(1., 23.), rgb(entry.rgb)),
                );
            });
        });
    }
}

fn color_panel(ui: &mut Ui, c: &mut Color32) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(174.);
            ui.label(t("Color"));
            for j in 0_i32..6 {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.;
                    for i in 0_u32..8 {
                        let h = i as f32 / 8.;
                        let shade = if j == 5 {
                            Color32::from_gray((i * 255 / 7) as u8)
                        } else {
                            Color32::from(egui::ecolor::Hsva::new(h, if j == 0 { 0.42 } else { 1. }, 1. - (j - 1).max(0) as f32 * 0.19, 1.))
                        };
                        if ui.add_sized([18., 18.], egui::Button::new("").fill(shade)).clicked() {
                            *c = shade;
                        }
                    }
                });
            }
            ui.add_space(8.);
            ui.colored_label(ui.visuals().text_color(), format!("#{:02X}{:02X}{:02X}", c.r(), c.g(), c.b()));
            let mut channels = [c.r(), c.g(), c.b()];
            for (name, value) in ["R", "G", "B"].into_iter().zip(&mut channels) {
                ui.horizontal(|ui| {
                    ui.label(name);
                    ui.add(egui::Slider::new(value, 0..=255));
                });
            }
            *c = rgb(channels);
        });
        ui.separator();
        ui.vertical(|ui| {
            ui.set_width(225.);
            egui::color_picker::color_picker_color32(ui, c, egui::color_picker::Alpha::Opaque);
        });
    });
}
