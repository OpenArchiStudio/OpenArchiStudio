use super::query::Action;
use super::*;
use crate::icons::{self, Icon};
use crate::lang::tc;
use egui::{Align, Button, Color32, Frame, Key, Layout, Rect, RichText, ScrollArea, TextEdit, Ui, Window, pos2, vec2};
use std::collections::BTreeMap;

const PANEL: f32 = 482.;
const BLUE: Color32 = Color32::from_rgb(44, 139, 220);
const PAPER: Color32 = Color32::WHITE;
const BASE: Color32 = Color32::from_rgb(240, 240, 240);
const INK: Color32 = Color32::from_rgb(31, 35, 39);

fn label(key: &str) -> &str {
    match key {
        "Category" => t("Element type"),
        "Level" => t("Home story"),
        "Object" => t("Library object"),
        "Layer" => t("Layer"),
        "Type" => t("Type"),
        "Mark" => t("Mark"),
        "Surface" => t("Surface"),
        "Text" => t("Text"),
        "ID" | "GUID" => key,
        _ => t(key),
    }
}

fn category_name(key: &str) -> String {
    match key {
        "*" => t("All types").into(),
        "2d" => t("2D types").into(),
        "3d" => t("3D types").into(),
        "component" => t("Object").into(),
        other => category(other, false),
    }
}

fn icon(key: &str) -> Option<Icon> {
    Some(match key {
        "door" => Icon::Door,
        "window" => Icon::Window,
        "wall" => Icon::Wall,
        "floor" => Icon::Floor,
        "beam" => Icon::Beam,
        "column" => Icon::Column,
        "component" => Icon::Component,
        "room" => Icon::Room,
        "sheet" => Icon::Sheet,
        "level" => Icon::Level,
        "*" => return None,
        _ => Icon::TypeProperties,
    })
}

fn op_name(op: Operator) -> &'static str {
    use Operator::*;
    match op {
        Equal => t("Equals"),
        NotEqual => t("Does not equal"),
        Contains => t("Contains"),
        NotContains => t("Does not contain"),
        StartsWith => t("Starts with"),
        EndsWith => t("Ends with"),
        Less => "<",
        Greater => ">",
        LessOrEqual => "≤",
        GreaterOrEqual => "≥",
        IsEmpty => t("Is empty"),
        IsNotEmpty => t("Is not empty"),
    }
}

fn op_choice(ui: &mut Ui, i: usize, r: &mut Criterion, numeric: bool) {
    use Operator::*;
    let options =
        [Equal, NotEqual, Contains, NotContains, StartsWith, EndsWith, Less, LessOrEqual, Greater, GreaterOrEqual, IsEmpty, IsNotEmpty];
    crate::dropdown::sized(ui, ("comparison", i), 95.).selected_text(op_name(r.op)).show_ui(ui, |ui| {
        for op in options {
            if (r.field == "Category" && !matches!(op, Equal | NotEqual)) || (op.numeric() && !numeric) {
                continue;
            }
            ui.selectable_value(&mut r.op, op, op_name(op));
        }
    });
}

fn group(key: &str) -> &'static str {
    match key {
        "Category" | "Type" | "Object" | "Layer" | "Layer Combination" => t("General"),
        "Level" | "Offset" | "Base Offset" | "Top Level" | "Elevation" | "Room" | "Storey" => t("Positioning"),
        "Area" | "Volume" | "Width" | "Height" | "Length" | "Thickness" | "Depth" | "Perimeter" | "Angle" => t("Geometry"),
        "Surface" | "Material" | "Building Material" | "Finish" => t("Surfaces and materials"),
        "ID" | "Element ID" | "GUID" | "Mark" | "Name" | "Text" => t("Identification"),
        _ if key.starts_with("IFC") => "IFC",
        _ => t("Properties"),
    }
}

fn category_row(ui: &mut Ui, key: &str, current: bool) -> bool {
    let title = category_name(key);
    let response = ui.add_sized([ui.available_width(), 21.], Button::new(format!("       {title}")).selected(current).frame(current));
    if let Some(icon) = icon(key) {
        let at = pos2(response.rect.left() + 12., response.rect.center().y);
        icons::paint(ui.painter(), icon, Rect::from_center_size(at, vec2(16., 16.)), INK);
    }
    response.clicked()
}

fn style(ui: &mut Ui) {
    ui.spacing_mut().item_spacing = vec2(4., 4.);
    ui.spacing_mut().interact_size.y = 22.;
    let v = ui.visuals_mut();
    v.dark_mode = false;
    v.override_text_color = Some(INK);
    v.extreme_bg_color = PAPER;
    v.window_fill = BASE;
    v.panel_fill = BASE;
    v.faint_bg_color = BASE;
    v.selection.bg_fill = BLUE;
    v.selection.stroke = egui::Stroke::new(1., PAPER);
    for (state, c) in [
        (&mut v.widgets.inactive, Color32::from_gray(226)),
        (&mut v.widgets.hovered, Color32::from_rgb(207, 231, 250)),
        (&mut v.widgets.active, Color32::from_rgb(182, 217, 248)),
        (&mut v.widgets.open, Color32::from_rgb(201, 226, 250)),
    ] {
        state.corner_radius = egui::CornerRadius::ZERO;
        state.fg_stroke.color = INK;
        state.bg_stroke = egui::Stroke::new(1., Color32::from_gray(175));
        state.weak_bg_fill = c;
        state.bg_fill = c;
    }
}

// With OR, another field can match outside every listed category. A negative
// alternative in an automatic group also opens the group up to other types.
fn catalog_types(criteria: &Criteria) -> Vec<String> {
    let mut keys = Vec::new();
    if criteria.mode != MatchMode::Any {
        for r in criteria.rules.iter().filter(|r| r.field == "Category") {
            if r.op == Operator::Equal {
                if r.value != "*" {
                    keys.push(r.value.clone());
                }
            } else if criteria.mode == MatchMode::Auto {
                return Vec::new();
            }
        }
    }
    keys
}

#[test]
fn find_select_or_offers_fields_outside_the_selected_type() {
    let mut criteria = Criteria { mode: MatchMode::Auto, rules: vec![rule("Category", "wall")] };
    assert_eq!(catalog_types(&criteria), ["wall"]);
    criteria.mode = MatchMode::Any;
    assert!(catalog_types(&criteria).is_empty());
    let mut except = rule("Category", "door");
    except.op = Operator::NotEqual;
    criteria.rules.push(except);
    criteria.mode = MatchMode::Auto;
    assert!(catalog_types(&criteria).is_empty());
    criteria.mode = MatchMode::All;
    assert_eq!(catalog_types(&criteria), ["wall"]);
}

impl Palette {
    fn catalog(&mut self, model: &Arc<Model>) {
        let selected = catalog_types(&self.criteria);
        if self.source.ptr_eq(&Arc::downgrade(model)) && self.types == selected {
            return;
        }
        self.types = selected;
        self.source = Arc::downgrade(model);
        let mut categories: BTreeSet<_> = openarchistudio_core::schedule::all_categories().into_iter().map(String::from).collect();
        let mut represented = BTreeMap::new();
        for (id, e) in model.elements.iter() {
            let key = e.category();
            if !represented.contains_key(key) {
                categories.insert(key.to_owned());
                represented.insert(key, *id);
            }
        }
        let ids: Vec<_> = self.types.iter().filter_map(|s| represented.get(s.as_str()).copied()).collect();
        let fields = if !ids.is_empty() && ids.len() == self.types.len() {
            selection::criteria_fields(model, &ids)
        } else {
            selection::all_criteria_fields(model)
        };
        use openarchistudio_core::schedule::Kind;
        self.numeric = fields
            .iter()
            .filter(|(_, kind)| matches!(kind, Kind::Number | Kind::Length | Kind::Area | Kind::Volume))
            .map(|(key, _)| key.clone())
            .collect();
        self.catalog = fields.into_iter().map(|(key, _)| key).collect();
        self.catalog.sort_by_cached_key(|s| label(s).to_lowercase());
        self.categories = categories.into_iter().collect();
        self.categories.sort_by_cached_key(|s| category_name(s).to_lowercase());
        for v in ["3d", "2d", "*"] {
            self.categories.insert(0, v.into());
        }
    }

    fn set_name(&self) -> &str {
        if self.name.is_empty() {
            t("Custom set")
        } else if self.sets.mine().contains_key(&self.name) {
            &self.name
        } else {
            t(&self.name)
        }
    }

    fn set_bar(&mut self, app: &mut BimApp, ui: &mut Ui) {
        ui.horizontal(|ui| {
            ui.add_sized([156., 22.], egui::Label::new(t("Criteria set name")).halign(Align::Min).truncate());
            let mut selected = None;
            crate::dropdown::sized(ui, "criteria-set", PANEL - 192.).selected_text(self.set_name()).show_ui(ui, |ui| {
                ui.strong(t("Built-in criteria sets"));
                for (name, c) in sets::builtins() {
                    if ui.selectable_label(name == self.name, t(&name)).clicked() {
                        selected = Some((name, c));
                    }
                }
                if !self.sets.mine().is_empty() {
                    ui.separator();
                    ui.strong(t("My criteria sets"));
                    for (n, c) in self.sets.mine() {
                        if ui.selectable_label(n == &self.name, n).clicked() {
                            selected = Some((n.clone(), c.clone()));
                        }
                    }
                }
            });
            if let Some((n, c)) = selected {
                self.set(n, c)
            }
            ui.menu_button("▶", |ui| {
                style(ui);
                let mine = self.sets.mine().contains_key(&self.name);
                for (enabled, text, action) in [
                    (true, t("Save as…"), Management::Save),
                    (mine, t("Rename…"), Management::Rename),
                    (mine, t("Delete…"), Management::Remove),
                ] {
                    if ui.add_enabled(enabled, Button::new(text)).clicked() {
                        self.draft = if matches!(action, Management::Save) { String::new() } else { self.name.clone() };
                        self.manage = Some(action);
                        ui.close();
                    }
                }
                ui.separator();
                if ui.button(t("Export XML…")).clicked() {
                    sets::export(app, ui.ctx(), self.set_name(), &self.criteria);
                    ui.close();
                }
                if ui.button(t("Import XML…")).clicked() {
                    sets::import(app, ui.ctx(), |app, name, criteria| {
                        if let Some(p) = &mut app.find_select {
                            match p.sets.import(name.trim(), &criteria) {
                                Ok(saved) => p.set(saved, criteria),
                                Err(e) => p.message = e,
                            }
                        }
                    });
                    ui.close();
                }
            });
        });
        if let Some(action) = self.manage.take() {
            let mut keep = true;
            ui.horizontal(|ui| {
                let remove = matches!(action, Management::Remove);
                if remove {
                    ui.label(&self.name);
                } else {
                    ui.add(TextEdit::singleline(&mut self.draft).desired_width(222.).hint_text(t("Name")));
                }
                let save = if remove { t("Delete") } else { t("Save") };
                if ui.button(save).clicked() {
                    let name = self.draft.trim();
                    let result = match action {
                        Management::Save => {
                            selection::matching(&app.session.model, &[], &self.criteria).and_then(|_| self.sets.save(name, &self.criteria))
                        }
                        Management::Rename => self.sets.rename(&self.name, name),
                        Management::Remove => self.sets.remove(&self.name),
                    };
                    match result {
                        Ok(()) => {
                            self.name = if remove { String::new() } else { name.into() };
                            self.message.clear();
                            keep = false
                        }
                        Err(e) => self.message = e,
                    }
                }
                if ui.button(t("Cancel")).clicked() {
                    keep = false
                }
            });
            if keep {
                self.manage = Some(action)
            }
        }
    }

    fn rows(&mut self, app: &mut BimApp, ui: &mut Ui) {
        let mut choose = None;
        let old_area = self.area;
        let old = self.criteria.clone();
        let table = Frame::new().fill(PAPER).stroke((1., Color32::from_gray(188))).inner_margin(3);
        table.show(ui, |ui| {
            ui.set_width(PANEL - 8.);
            ui.horizontal(|ui| {
                ui.add_sized([129., 19.], egui::Label::new(t("Criteria")).halign(Align::Min));
                ui.add_sized([95., 19.], egui::Label::new(t("Condition")).halign(Align::Min));
                ui.label(t("Value"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    crate::dropdown::sized(ui, "logic", 66.)
                        .selected_text(match self.criteria.mode {
                            MatchMode::Auto => t("Auto"),
                            MatchMode::All => t("AND"),
                            MatchMode::Any => t("OR"),
                        })
                        .show_ui(ui, |ui| {
                            ui.selectable_value(&mut self.criteria.mode, MatchMode::Auto, t("Auto"));
                            ui.selectable_value(&mut self.criteria.mode, MatchMode::All, t("AND"));
                            ui.selectable_value(&mut self.criteria.mode, MatchMode::Any, t("OR"));
                        })
                        .response
                        .on_hover_text(t("Auto combines alternatives for the same field with OR and different fields with AND."));
                });
            });
            ui.separator();
            let height = (self.criteria.rules.len() as f32 * 27. + 2.).clamp(82., 216.);
            ScrollArea::vertical().id_salt("criteria").max_height(height).auto_shrink([false, false]).show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 1.;
                for i in 0..self.criteria.rules.len() {
                    let selected = i == self.row;
                    let group_with_next = self.criteria.rules.get(i + 1).is_some_and(|next| next.field == self.criteria.rules[i].field);
                    let logic = if i + 1 == self.criteria.rules.len() {
                        ""
                    } else if self.criteria.mode == MatchMode::Any || (self.criteria.mode == MatchMode::Auto && group_with_next) {
                        t("OR")
                    } else {
                        t("AND")
                    };
                    let r = &mut self.criteria.rules[i];
                    let fg = if selected { PAPER } else { INK };
                    ui.push_id(i, |ui| {
                        Frame::new().fill(if selected { BLUE } else { PAPER }).inner_margin(2).show(ui, |ui| {
                            ui.set_width(PANEL - 25.);
                            ui.horizontal(|ui| {
                                let field = if r.field == "Object" { t("Object name") } else { label(&r.field) };
                                let row = ui
                                    .add_sized(
                                        [126., 21.],
                                        egui::Label::new(RichText::new(field).color(fg))
                                            .halign(Align::Min)
                                            .truncate()
                                            .selectable(false)
                                            .sense(egui::Sense::click()),
                                    )
                                    .on_hover_text(field);
                                if row.clicked() {
                                    self.row = i;
                                }
                                op_choice(ui, i, r, self.numeric.contains(&r.field));
                                let no_value = matches!(r.op, Operator::IsEmpty | Operator::IsNotEmpty);
                                if r.field == "Category" {
                                    let rect = ui.allocate_space(vec2(17., 18.)).1;
                                    if let Some(icon) = icon(&r.value) {
                                        icons::paint(ui.painter(), icon, rect, fg);
                                    }
                                    if ui
                                        .add_sized(
                                            [126., 21.],
                                            egui::Label::new(RichText::new(category_name(&r.value)).color(fg))
                                                .halign(Align::Min)
                                                .truncate()
                                                .selectable(false)
                                                .sense(egui::Sense::click()),
                                        )
                                        .clicked()
                                    {
                                        choose = Some(i)
                                    }
                                } else {
                                    let edit = ui.add_enabled(
                                        !no_value,
                                        TextEdit::singleline(&mut r.value).desired_width(147.).hint_text(if no_value {
                                            "—"
                                        } else {
                                            t("Value")
                                        }),
                                    );
                                    if edit.has_focus() {
                                        self.row = i;
                                    }
                                }
                                if ui
                                    .add_enabled(!no_value, Button::new("▶").min_size(vec2(21., 20.)))
                                    .on_hover_text(t("Choose value"))
                                    .clicked()
                                {
                                    choose = Some(i);
                                }
                                ui.label(RichText::new(logic).color(fg).small());
                            });
                        });
                    });
                }
                if let Some(ref mut area) = self.area {
                    ui.horizontal(|ui| {
                        ui.label(t("Marquee"));
                        ui.selectable_value(area, Area::Inside, t("Inside"));
                        ui.selectable_value(area, Area::Outside, t("Outside"));
                    });
                }
            });
        });
        if self.area != old_area {
            self.menu = None;
            self.task = None;
            self.message.clear();
        }
        if old != self.criteria {
            if let Some(i) = old.rules.iter().zip(&self.criteria.rules).position(|(a, b)| a != b) {
                self.row = i;
            }
            self.changed();
        }
        if let Some(i) = choose {
            self.row = i;
            self.add = false;
            if self.criteria.rules[i].field == "Category" {
                self.task = None;
                self.choice_view = None;
                self.menu = Some(i);
                self.search.clear();
                self.focus_search = true;
                self.choices = self.categories.clone();
            } else {
                self.menu = None;
                self.request(app, ui.ctx(), Action::Values(i));
            }
        }
    }

    fn controls(&mut self, app: &mut BimApp, ui: &mut Ui) {
        ui.horizontal(|ui| {
            if ui.add_sized([104., 24.], Button::new(format!("{}    ▼", t("Add…")))).clicked() {
                self.add = !self.add;
                self.highlighted = None;
                self.menu = None;
                self.search.clear();
                self.focus_search = true;
                self.task = None;
            }
            if ui.add_enabled(self.row > 0, Button::new(t("Remove")).min_size(vec2(94., 24.))).clicked() {
                self.criteria.rules.remove(self.row);
                self.row = self.row.saturating_sub(1);
                self.menu = None;
                self.changed();
            }
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let id = app.selection.last().copied();
                let copy = ui
                    .add_enabled(id.is_some(), Button::new("       ↖").min_size(vec2(44., 24.)))
                    .on_hover_text(t("Copy criteria from the last selected element"));
                icons::paint(
                    ui.painter(),
                    Icon::Copy,
                    Rect::from_center_size(copy.rect.center() - vec2(8., 0.), vec2(15., 15.)),
                    if id.is_some() { INK } else { Color32::GRAY },
                );
                if copy.clicked()
                    && let Some(id) = id
                {
                    self.copy(&app.session.model, id);
                }
                let pick = ui
                    .add(Button::new("       ↖").min_size(vec2(44., 24.)).selected(self.picking))
                    .on_hover_text(t("Pick up criteria with Alt+click"));
                let at = pick.rect.center() - vec2(8., 0.);
                let painter = ui.painter();
                painter.line_segment([at - vec2(7., -7.), at + vec2(5., -5.)], (2., INK));
                painter.line_segment([at + vec2(2., -7.), at + vec2(7., -2.)], (2., INK));
                painter.circle_filled(at + vec2(6., -6.), 2., INK);
                if pick.clicked() {
                    self.picking = !self.picking;
                }
            });
        });
        if self.picking {
            ui.label(t("Pick up criteria with Alt+click"));
        }
        ui.separator();
        let m = &app.session.model;
        let layer = app.layer_id().and_then(|id| m.layer_state(id));
        let scope = app.session.group_scope();
        let editable = app
            .selection
            .iter()
            .filter(|&&id| {
                app.session.read_only.is_none()
                    && m.elements.contains_key(id)
                    && !m.is_pinned(id)
                    && scope.as_ref().is_none_or(|s| s.editable(id))
                    && layer.is_none_or(|v| !v.locked.contains(&m.project_layer(id)))
            })
            .count();
        let busy = self.busy();
        ui.horizontal(|ui| {
            ui.vertical(|ui| {
                ui.set_width(163.);
                for (title, count) in [(t("Selected"), app.selection.len()), (t("Editable elements"), editable)] {
                    ui.horizontal(|ui| {
                        ui.label(title);
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(count.to_string()));
                    });
                }
            });
            ui.separator();
            ui.add_space(11.);
            if ui
                .add_enabled(!busy, Button::new(RichText::new("−").size(18.)).min_size(vec2(61., 24.)))
                .on_hover_text(t("Remove matches from selection"))
                .clicked()
            {
                self.request(app, ui.ctx(), Action::Remove);
            }
            ui.add_sized([123., 24.], egui::Label::new(tc("find-select", "Selection")));
            if ui
                .add_enabled(!busy, Button::new(RichText::new("+").size(18.)).min_size(vec2(61., 24.)))
                .on_hover_text(t("Add matches to selection"))
                .clicked()
            {
                self.request(app, ui.ctx(), Action::Add);
            }
        });
        if self.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(t("Finding elements…"));
                if ui.button(t("Cancel")).clicked() {
                    self.task = None;
                }
            });
        } else if !self.message.is_empty() {
            ui.label(&self.message);
        }
    }

    fn picker(&mut self, ctx: &Context, anchor: Rect) {
        if !self.add && self.menu.is_none() {
            return;
        }
        let mut open = true;
        let mut choice = None;
        let adding = self.add;
        let categories = self.menu.is_some_and(|i| self.criteria.rules.get(i).is_some_and(|r| r.field == "Category"));
        let x = if anchor.left() >= 331. { anchor.left() - 331. } else { anchor.right() + 4. };
        Window::new(if adding { t("Add criteria") } else { t("Choose value") })
            .id(egui::Id::new("criteria-list"))
            .fixed_pos(pos2(x, anchor.top()))
            .constrain(true)
            .collapsible(false)
            .resizable(false)
            .open(&mut open)
            .frame(Frame::window(&ctx.global_style()).fill(BASE).corner_radius(1.))
            .show(ctx, |ui| {
                style(ui);
                ui.set_width(310.);
                let search = ui.add(TextEdit::singleline(&mut self.search).desired_width(298.).hint_text(t("Search")));
                if self.focus_search {
                    search.request_focus();
                    self.focus_search = false;
                }
                if search.changed() {
                    self.highlighted = None;
                }
                let filter = self.search.trim().to_lowercase();
                let mut first = None;
                let enter = ui.input(|i| i.key_pressed(Key::Enter));
                if ui.input(|i| i.key_pressed(Key::Escape)) {
                    ui.close();
                }
                Frame::new().fill(PAPER).inner_margin(3).show(ui, |ui| {
                    ui.set_width(304.);
                    ScrollArea::vertical().id_salt(("criteria-list", self.menu)).auto_shrink([false, false]).max_height(322.).show(
                        ui,
                        |ui| {
                            ui.spacing_mut().item_spacing.y = 1.;
                            if adding {
                                let mut groups = BTreeMap::<&str, Vec<&String>>::new();
                                for field in &self.catalog {
                                    if label(field).to_lowercase().contains(&filter) || field.to_lowercase().contains(&filter) {
                                        groups.entry(group(field)).or_default().push(field);
                                    }
                                }
                                let mut ordered: Vec<_> = groups.into_iter().collect();
                                ordered.sort_by_key(|(name, _)| *name != t("General"));
                                for (name, fields) in ordered {
                                    let mut header = egui::CollapsingHeader::new(name).default_open(name == t("General"));
                                    if !filter.is_empty() {
                                        header = header.open(Some(true))
                                    }
                                    header.show(ui, |ui| {
                                        for f in fields {
                                            first.get_or_insert_with(|| f.clone());
                                            let item = ui.selectable_label(self.highlighted.as_ref() == Some(f), label(f));
                                            if item.double_clicked() {
                                                choice = Some(f.clone());
                                            } else if item.clicked() {
                                                self.highlighted = Some(f.clone());
                                            }
                                        }
                                    });
                                }
                            } else {
                                let filtered: Vec<_> = self
                                    .choices
                                    .iter()
                                    .filter(|c| {
                                        filter.is_empty()
                                            || (if categories { category_name(c) } else { (*c).clone() }).to_lowercase().contains(&filter)
                                    })
                                    .collect();
                                first = filtered.first().map(|s| (*s).clone());
                                let selected = self.menu.and_then(|i| self.criteria.rules.get(i)).map(|r| r.value.as_str());
                                if filtered.is_empty() {
                                    ui.label(t("No matches"));
                                }
                                let height = 22.;
                                ScrollArea::vertical().id_salt("values").max_height(307.).show_rows(
                                    ui,
                                    height,
                                    filtered.len(),
                                    |ui, range| {
                                        for i in range {
                                            let v = filtered[i];
                                            let checked = selected == Some(v.as_str());
                                            if if categories {
                                                category_row(ui, v, checked)
                                            } else {
                                                ui.selectable_label(checked, if v.is_empty() { t("Empty") } else { v.as_str() }).clicked()
                                            } {
                                                choice = Some(v.clone());
                                            }
                                        }
                                    },
                                );
                            }
                        },
                    );
                });
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui.button(if adding { t("Add") } else { t("Choose") }).clicked() || enter {
                        choice = if adding { self.highlighted.take().or(first) } else { first };
                    }
                });
            });
        if let Some(v) = choice {
            if adding {
                let pos = self.criteria.rules.iter().rposition(|r| r.field == v).map_or(self.criteria.rules.len(), |i| i + 1);
                self.row = pos;
                self.criteria.rules.insert(pos, rule(&v, if v == "Category" { "*" } else { "" }));
            } else if let Some(i) = self.menu {
                self.criteria.rules[i].value = v;
            }
            self.changed();
            open = false;
        }
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.add = false;
            self.menu = None;
        }
    }

    pub(super) fn show(&mut self, app: &mut BimApp, ctx: &Context) -> bool {
        self.catalog(&app.session.model);
        let mut open = true;
        let panel = Window::new(t("Find and Select"))
            .id(egui::Id::new("find-select"))
            .default_pos(pos2(335., 155.))
            .fade_in(false)
            .resizable(false)
            .title_bar(false)
            .frame(Frame::window(&ctx.global_style()).fill(BASE).inner_margin(6).corner_radius(1.).stroke((1., Color32::from_gray(152))))
            .show(ctx, |ui| {
                style(ui);
                ui.set_width(PANEL);
                Frame::new().fill(PAPER).inner_margin(3).show(ui, |ui| {
                    ui.set_width(PANEL - 6.);
                    ui.horizontal(|ui| {
                        ui.strong(t("Find and Select"));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .add(
                                    Button::new(RichText::new("×").color(PAPER).size(16.))
                                        .min_size(vec2(22., 20.))
                                        .fill(Color32::from_rgb(196, 74, 68)),
                                )
                                .on_hover_text(t("Close"))
                                .clicked()
                            {
                                open = false;
                            }
                        });
                    });
                });
                self.set_bar(app, ui);
                self.rows(app, ui);
                self.controls(app, ui);
            });
        if let Some(panel) = panel
            && open
        {
            self.picker(ctx, panel.response.rect);
        }
        open
    }
}
