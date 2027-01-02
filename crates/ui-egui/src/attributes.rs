//! Attribute selectors shared by the Info Box and element settings.
use super::*;
use crate::{icons::Icon, objects::controls};
use egui::{FontId, Rect, Sense, Shape, Stroke, StrokeKind, WidgetInfo, WidgetType};
use openarchistudio_core::model::{Material, Pattern};

#[derive(Default, Clone)]
struct Filter {
    search: String,
    folder: String,
    flat: bool,
    reverse: bool,
}

#[derive(Clone, Copy)]
enum Preview<'a> {
    Layer { hidden: bool, locked: bool },
    Surface(Option<&'a Material>),
}

struct Item<'a, K> {
    value: K,
    label: &'a str,
    folder: &'a str,
    preview: Preview<'a>,
    enabled: bool,
    selected: bool,
}

fn colour([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

pub(crate) fn material_sample(ui: &Ui, model: &Model, rect: Rect, mat: &Material) {
    if !ui.is_rect_visible(rect) {
        return;
    }
    let mut cut = rect;
    cut.max.x = rect.center().x - 1.;
    let surface = cut.translate(vec2(cut.width() + 2., 0.));
    for (r, pattern, fill, ink, bg, texture) in [
        (cut, mat.cut, mat.cut_pattern.as_ref(), mat.cut_color, &mat.cut_background, mat.cut_image.as_ref()),
        (
            surface,
            mat.surface,
            mat.surface_pattern.as_ref(),
            mat.surface_color,
            &mat.surface_background,
            mat.surface_image.as_ref().or(mat.texture.as_ref()),
        ),
    ] {
        let painter = ui.painter_at(r);
        painter.rect_filled(r, 0., if r == cut { colour(mat.color).lerp_to_gamma(Color32::WHITE, 0.65) } else { colour(mat.color) });
        if let Some(texture) = texture {
            let key = egui::Id::new(("attribute-preview", mat.color, format!("{texture:?}")));
            let tile = ui.data(|d| d.get_temp::<egui::TextureHandle>(key)).or_else(|| {
                if !crate::materials::tile_ready(ui.ctx(), texture, &model.images) {
                    return None;
                }
                let rgb = openarchistudio_core::texture::Sampler::new(texture, mat.color, &model.images)?.swatch(48);
                let tile = ui.ctx().load_texture("attribute", egui::ColorImage::from_rgb([48, 48], &rgb), egui::TextureOptions::LINEAR);
                ui.data_mut(|d| d.insert_temp(key, tile.clone()));
                Some(tile)
            });
            if let Some(tile) = tile {
                painter.image(tile.id(), r, Rect::from_min_max(egui::Pos2::ZERO, egui::pos2(1., 1.)), Color32::WHITE);
            }
        }
        if let Some(bg) = bg {
            crate::materials::paint_choice(ui, r, model, (bg.pattern, bg.fill.as_ref()), colour(bg.color.unwrap_or(mat.color)));
        }
        if pattern != Pattern::None || fill.is_some() {
            crate::materials::paint_choice(
                ui,
                r,
                model,
                (pattern, fill),
                colour(ink.unwrap_or(if pattern == Pattern::Solid { mat.color } else { [55, 55, 55] })),
            );
        }
        painter.rect_stroke(r, 0., Stroke::new(1., Color32::from_black_alpha(140)), StrokeKind::Inside);
    }
}

fn paint(ui: &Ui, model: &Model, r: Rect, preview: Preview<'_>, text: Color32) {
    match preview {
        Preview::Layer { hidden, .. } => {
            controls::picture(ui, if hidden { Icon::EyeClosed } else { Icon::EyeOpen }, r.left_center() + vec2(9., 0.), 18., text);
            let c = r.right_center() - vec2(8., 0.);
            let stroke = Stroke::new(1.1, text);
            let at = |x, y| c + vec2(x, y);
            ui.painter().add(Shape::closed_line(vec![at(-8., 3.), at(-2., -4.), at(8., -4.), at(2., 3.)], stroke));
            ui.painter().add(Shape::line(vec![at(-6., 5.), at(3., 5.), at(9., -2.)], stroke));
        }
        Preview::Surface(Some(mat)) => material_sample(ui, model, r, mat),
        Preview::Surface(None) => controls::picture(ui, Icon::Materials, r.center(), 16., text),
    }
}

pub(crate) fn caption(ui: &Ui, rect: Rect, label: &str, ink: Color32) {
    let text = egui::text::LayoutJob::simple_singleline(label.to_owned(), FontId::proportional(13.), ink);
    let mut job = text;
    job.wrap.max_rows = 1;
    job.wrap.max_width = rect.width().max(1.);
    let galley = ui.painter().layout_job(job);
    ui.painter_at(rect).galley(rect.left_center() - vec2(0., galley.size().y * 0.5), galley, ink);
}

fn field(ui: &mut Ui, model: &Model, width: f32, label: &str, tip: &str, preview: Preview<'_>) -> Response {
    let (r, response) =
        ui.allocate_exact_size(vec2(width, ui.spacing().interact_size.y.clamp(26., crate::info_box::HEIGHT)), Sense::click());
    response.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, ui.is_enabled(), label));
    let p = ui.painter();
    p.rect(
        r,
        1.,
        pal().surface,
        Stroke::new(1., if response.hovered() || response.has_focus() { controls::blue(ui) } else { pal().border }),
        StrokeKind::Inside,
    );
    paint(ui, model, Rect::from_center_size(r.left_center() + vec2(21., 0.), vec2(35., (r.height() - 8.).min(23.))), preview, pal().text);
    let c = r.right_center() - vec2(10., 0.);
    p.add(Shape::convex_polygon(vec![c + vec2(-4., -2.), c + vec2(4., -2.), c + vec2(0., 3.)], pal().text, Stroke::NONE));
    caption(ui, Rect::from_min_max(r.min + vec2(43., 0.), r.max - vec2(18., 0.)), label, pal().text);
    response.on_hover_ui(|ui| {
        ui.strong(t(tip));
        ui.label(label);
        if let Preview::Surface(Some(mat)) = preview {
            let (r, _) = ui.allocate_exact_size(vec2(154., 72.), Sense::hover());
            material_sample(ui, model, r, mat);
            ui.small(t(msg!("Cut and surface")));
        }
    })
}

// Build the catalogue only while open. Keep the display mode per field, reveal the
// current item on each opening, and search across folders.
fn popup<'a, K: Copy>(
    button: &Response,
    model: &Model,
    layers: bool,
    items: impl FnOnce() -> Vec<Item<'a, Option<K>>>,
) -> Option<Option<K>> {
    let mut picked = None;
    let width: f32 = if layers { 516. } else { 352. };
    let width = width.min(button.ctx.content_rect().width() - 28.);
    egui::Popup::menu(button).width(width).close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing = vec2(2., 0.);
        let row_height = if layers { 27. } else { 21. };
        ui.spacing_mut().interact_size.y = row_height;
        let id = button.id.with("attributes");
        let mut filter = ui.data(|d| d.get_temp::<Filter>(id)).unwrap_or_default();
        let mut rows = items();
        // Keep the automatic / inherited option above the sorted catalogue.
        let leading = usize::from(rows.first().is_some_and(|row| row.value.is_none()));
        let pinned = rows.drain(..leading).next();
        if button.clicked() {
            filter.search.clear();
            filter.folder = rows.iter().find(|row| row.selected).map_or("", |row| row.folder).to_owned();
        }
        let folders = rows.iter().map(|row| row.folder).filter(|s| !s.is_empty()).collect::<std::collections::BTreeSet<_>>();
        let find = if layers { msg!("Search layers") } else { msg!("Search materials") };
        ui.horizontal(|ui| {
            controls::search(ui, &mut filter.search, find, width - 54.);
            if controls::tool(ui, Icon::LibraryFolder, msg!("Folder view"), !filter.flat) {
                filter.flat = false;
            }
            if controls::tool(ui, Icon::DetailList, msg!("List view"), filter.flat) {
                filter.flat = true;
            }
        });
        let query = filter.search.trim().to_lowercase();
        let tree = !filter.flat && !folders.is_empty() && query.is_empty();
        let height = (ui.ctx().content_rect().height() - button.rect.bottom() - 76.).clamp(166., if layers { 518. } else { 398. });
        ui.add_space(5.);
        let folder_height = if tree { (height * 0.34).min(if layers { 142. } else { 105. }) } else { 0. };
        if tree {
            controls::well().show(ui, |ui| {
                ui.set_width(width - 6.);
                ScrollArea::vertical().id_salt("folders").max_height(folder_height).auto_shrink([false, false]).show(ui, |ui| {
                    if crate::objects::folder_row(ui, t(msg!("All folders")), filter.folder.is_empty(), ui.available_width()) {
                        filter.folder.clear();
                    }
                    ui.indent("sub", |ui| {
                        for folder in folders {
                            let active = filter.folder == folder;
                            if crate::objects::folder_row(ui, folder, active, ui.available_width()) {
                                filter.folder = folder.to_string();
                            }
                            if active && button.clicked() {
                                ui.scroll_to_rect(ui.min_rect(), Some(Align::Max));
                            }
                        }
                    });
                });
            });
            ui.add_space(6.);
        }
        controls::well().show(ui, |ui| {
            ui.set_width(width - 6.);
            let (r, header) = ui.allocate_exact_size(vec2(ui.available_width(), 21.), Sense::click());
            if header.clicked() {
                filter.reverse = !filter.reverse;
            }
            caption(ui, Rect::from_min_max(r.min + vec2(42., 0.), r.max), t("Name"), pal().text);
            let folder_col = layers && width > 370.;
            let folder_width = if folder_col { (width * 0.32).min(160.) } else { 0. };
            let c = r.right_center() - vec2(55. + folder_width, 0.);
            if folder_col {
                caption(
                    ui,
                    Rect::from_min_max(r.right_top() - vec2(folder_width + 40., 0.), r.max - vec2(38., 0.)),
                    t("Folder"),
                    pal().text,
                );
            }
            let d = if filter.reverse { -2.5 } else { 2.5 };
            ui.painter().add(Shape::convex_polygon(vec![c + vec2(-4., d), c + vec2(4., d), c - vec2(0., d)], pal().muted, Stroke::NONE));
            if layers {
                controls::picture(ui, Icon::LayerLocked, r.right_center() - vec2(26., 0.), 14., pal().muted);
            } else {
                controls::picture(ui, Icon::Paint, r.right_center() - vec2(26., 0.), 15., pal().muted);
            }
            rows.retain(|row| {
                (!tree || filter.folder.is_empty() || row.folder == filter.folder)
                    && (query.is_empty() || row.label.to_lowercase().contains(&query) || row.folder.to_lowercase().contains(&query))
            });
            rows.sort_by(|a, b| {
                let names = a.label.cmp(b.label);
                if filter.reverse { names.reverse() } else { names }
            });
            if let Some(row) = pinned.filter(|row| row.label.to_lowercase().contains(&query)) {
                rows.insert(0, row);
            }
            let list_height = (height - folder_height - 24.).min((rows.len().max(5) as f32) * row_height);
            ScrollArea::vertical().id_salt("items").max_height(list_height).auto_shrink([false, false]).show(ui, |ui| {
                if rows.is_empty() {
                    ui.weak(t(msg!("No matches")));
                }
                for row in rows {
                    let (r, hit) = ui.allocate_exact_size(
                        vec2(ui.available_width(), row_height),
                        if row.enabled { Sense::click() } else { Sense::hover() },
                    );
                    if row.selected && button.clicked() {
                        hit.scroll_to_me(Some(Align::Center));
                    }
                    if !ui.is_rect_visible(r) {
                        continue;
                    }
                    hit.widget_info(|| WidgetInfo::labeled(WidgetType::Button, row.enabled, row.label));
                    let p = ui.painter();
                    let ink = if row.selected {
                        Color32::WHITE
                    } else if row.enabled {
                        pal().text
                    } else {
                        pal().muted
                    };
                    if row.selected || hit.hovered() {
                        p.rect_filled(r, 0., if row.selected { controls::blue(ui) } else { controls::selected(ui) });
                    }
                    p.line_segment([r.left_bottom(), r.right_bottom()], Stroke::new(1., pal().border.gamma_multiply(0.35)));
                    paint(ui, model, Rect::from_center_size(r.left_center() + vec2(19., 0.), vec2(36., 17.)), row.preview, ink);
                    caption(ui, Rect::from_min_max(r.min + vec2(42., 0.), r.max - vec2(48. + folder_width, 0.)), row.label, ink);
                    if folder_col {
                        caption(
                            ui,
                            Rect::from_min_max(r.right_top() - vec2(folder_width + 40., 0.), r.max - vec2(35., 0.)),
                            row.folder,
                            if row.selected { ink } else { pal().muted },
                        );
                    }
                    match row.preview {
                        Preview::Layer { locked, .. } => controls::picture(
                            ui,
                            if locked { Icon::LayerLocked } else { Icon::LayerUnlocked },
                            r.right_center() - vec2(17., 0.),
                            15.,
                            ink,
                        ),
                        Preview::Surface(Some(mat)) => {
                            p.rect_filled(Rect::from_center_size(r.right_center() - vec2(17., 0.), vec2(23., 13.)), 0., colour(mat.color));
                        }
                        _ => {}
                    }
                    let tip = if let Preview::Layer { hidden, locked } = row.preview {
                        let path = if row.folder.is_empty() { row.label.to_owned() } else { format!("{} / {}", row.folder, row.label) };
                        format!(
                            "{}\n{} · {}",
                            path,
                            t(if hidden { "Hidden" } else { "Visible" }),
                            t(if locked { "Locked" } else { msg!("Unlocked") })
                        )
                    } else {
                        row.label.to_owned()
                    };
                    if hit.on_hover_text(tip).clicked() && row.enabled {
                        picked = Some(row.value);
                        ui.close();
                    }
                }
            });
        });
        ui.data_mut(|d| d.insert_temp(id, filter));
    });
    picked
}
impl BimApp {
    pub(crate) fn layer_field(&self, ui: &mut Ui, current: &mut Option<u32>, empty: bool) {
        self.layer_field_width(ui, current, empty, 174.);
    }
    pub(crate) fn layer_field_width(&self, ui: &mut Ui, current: &mut Option<u32>, empty: bool, width: f32) {
        let model = &self.session.model;
        let cat = &model.project_layers.catalogue;
        let state = self.layer_id().and_then(|v| model.layer_state(v));
        let preview = |key| Preview::Layer {
            hidden: state.is_some_and(|s| s.hidden.contains(&key)),
            locked: state.is_some_and(|s| s.locked.contains(&key)),
        };
        let title =
            current.and_then(|key| cat.layers.get(&key)).map_or_else(|| if empty { t("Automatic") } else { t("Multiple") }, |l| t(&l.name));
        let button = field(ui, model, width, title, msg!("Layer assignment"), preview(current.unwrap_or_default()));
        if let Some(key) = popup(&button, model, true, || {
            let mut rows = Vec::new();
            if empty {
                rows.push(Item {
                    value: None,
                    label: t("Automatic"),
                    folder: "",
                    preview: preview(0),
                    enabled: true,
                    selected: current.is_none(),
                });
            }
            for (&key, layer) in &cat.layers {
                let enabled = state.is_none_or(|s| !s.locked.contains(&key) && (!empty || !s.hidden.contains(&key)));
                rows.push(Item {
                    value: Some(key),
                    label: t(&layer.name),
                    folder: t(&layer.folder),
                    preview: preview(key),
                    enabled,
                    selected: *current == Some(key),
                });
            }
            rows
        }) {
            *current = key;
        }
    }

    pub(crate) fn finish_selector(&mut self, ui: &mut Ui, model: &Model) {
        use openarchistudio_core::paint;
        let Some(e) = self.selection.first().and_then(|id| model.elements.get(*id)) else { return };
        let category = e.category();
        let faces = paint::faces(category);
        if faces.is_empty()
            || !self.selection.iter().all(|id| model.elements.get(*id).is_some_and(|e| e.category() == category && e.params().is_some()))
        {
            return;
        }
        // A swatch, its face indicator and the palette command start together.
        if ui.layout().main_wrap() && ui.available_size_before_wrap().x < 26. + 15. + 181. + 2. * ui.spacing().item_spacing.x {
            ui.end_row();
        }
        let manager = ui.allocate_exact_size(vec2(26., crate::info_box::HEIGHT), Sense::click()).1;
        if manager.hovered() {
            ui.painter().rect_filled(manager.rect, 1., controls::selected(ui));
        }
        controls::picture(ui, Icon::Materials, manager.rect.center(), 19., pal().text);
        if manager.on_hover_text(t("Materials")).clicked() {
            self.materials_dialog = Some(crate::materials::MaterialsDialog::new(model, self.favorites_path.as_ref()));
        }
        for &face in faces {
            let name = match face {
                "exterior" => msg!("Exterior face"),
                "interior" => msg!("Interior face"),
                "top" => msg!("Top face"),
                "bottom" => msg!("Bottom face"),
                "sides" => msg!("Sides"),
                _ => msg!("Finishes"),
            };
            let mut values = self.selection.iter().filter_map(|id| model.elements.get(*id)).filter_map(|e| {
                let assigned = e.params()?.get(paint::KEY).and_then(|p| p.get(face)).and_then(Value::as_str);
                Some((assigned, assigned.or_else(|| substrate(model, e, face))))
            });
            let Some((assigned, shown)) = values.next() else { return };
            let mixed = values.any(|v| v != (assigned, shown));
            let width = if category == "wall" && shown.is_some() { 138. } else { 181. };
            let picked = ui
                .allocate_ui_with_layout(
                    vec2(width + 15. + ui.spacing().item_spacing.x, crate::info_box::HEIGHT),
                    egui::Layout::left_to_right(Align::Center),
                    |ui| {
                        let (r, side) = ui.allocate_exact_size(vec2(15., crate::info_box::HEIGHT), Sense::hover());
                        side.on_hover_text(t(name));
                        let ink = if assigned.is_some() && !mixed { controls::blue(ui) } else { pal().text };
                        if face == "all" {
                            controls::picture(ui, Icon::Paint, r.center(), 15., ink);
                        } else {
                            let p = ui.painter();
                            let b = Rect::from_center_size(r.center(), vec2(12., 18.));
                            p.rect_stroke(b, 0., Stroke::new(1., pal().muted), StrokeKind::Inside);
                            let (a, c) = match face {
                                "exterior" => (b.left_top(), b.left_bottom()),
                                "interior" => (b.right_top(), b.right_bottom()),
                                "top" => (b.left_top(), b.right_top()),
                                _ => (b.left_bottom(), b.right_bottom()),
                            };
                            p.line_segment([a, c], Stroke::new(3., controls::blue(ui)));
                        }
                        material_field(ui, model, width, SurfaceChoice { shown, assigned, mixed, clearable: true, tip: name })
                    },
                )
                .inner;
            if let Some(value) = picked {
                self.run("paint", json!({"ids":self.selection,"face":face,"material":value}));
            }
        }
    }
}

fn substrate<'a>(model: &'a Model, e: &Element, face: &str) -> Option<&'a str> {
    let layers = match e {
        Element::Wall(w) => &model.types.wall.get(&w.type_name)?.layers,
        Element::Floor(f) => &model.types.floor.get(&f.type_name)?.layers,
        Element::Roof(r) => &model.types.roof.get(&r.type_name)?.layers,
        Element::Ceiling(c) => &model.types.ceiling.get(&c.type_name)?.layers,
        _ => return None,
    };
    let layer = if matches!(face, "interior" | "bottom") { layers.last() } else { layers.first() }?;
    Some(&layer.material)
}

fn group(mat: &Material) -> &'static str {
    if mat.texture.is_some() || mat.surface_image.is_some() || mat.cut_image.is_some() {
        msg!("With textures")
    } else if mat.cut_pattern.is_some()
        || mat.surface_pattern.is_some()
        || [mat.cut, mat.surface].iter().any(|p| !matches!(p, Pattern::None | Pattern::Solid))
    {
        msg!("With hatches")
    } else {
        msg!("Plain surfaces")
    }
}

struct SurfaceChoice<'a> {
    shown: Option<&'a str>,
    assigned: Option<&'a str>,
    mixed: bool,
    clearable: bool,
    tip: &'static str,
}

/// The field a material is chosen in; `automatic`, what having none is called, or none where there must be one. The name picked,
/// if one was.
pub(crate) fn material_or(
    ui: &mut Ui,
    model: &Model,
    width: f32,
    shown: Option<&str>,
    automatic: Option<&'static str>,
    tip: &'static str,
) -> Option<Option<String>> {
    let choice = SurfaceChoice { shown, assigned: shown, mixed: false, clearable: automatic.is_some(), tip };
    named_field(ui, model, width, choice, automatic.unwrap_or(msg!("None"))).map(|name| name.map(str::to_owned))
}

fn material_field<'a>(ui: &mut Ui, model: &'a Model, width: f32, choice: SurfaceChoice<'_>) -> Option<Option<&'a str>> {
    named_field(ui, model, width, choice, msg!("By construction"))
}

fn named_field<'a>(
    ui: &mut Ui,
    model: &'a Model,
    width: f32,
    choice: SurfaceChoice<'_>,
    automatic: &'static str,
) -> Option<Option<&'a str>> {
    let SurfaceChoice { shown, assigned, mixed, clearable, tip } = choice;
    let automatic = t(automatic);
    let label = if mixed { t("Multiple") } else { shown.map_or(automatic, |key| crate::objects::material_caption(model, key)) };
    let mat = shown.filter(|_| !mixed).and_then(|key| model.materials.get(key));
    let button = field(ui, model, width, label, tip, Preview::Surface(mat));
    popup(&button, model, false, || {
        let mut rows = Vec::new();
        if clearable {
            rows.push(Item {
                value: None,
                label: automatic,
                folder: "",
                preview: Preview::Surface(None),
                enabled: true,
                selected: assigned.is_none() && !mixed,
            });
        }
        for (key, material) in &model.materials {
            rows.push(Item {
                value: Some(key.as_str()),
                label: crate::objects::material_caption(model, key),
                folder: t(group(material)),
                preview: Preview::Surface(Some(material)),
                enabled: true,
                selected: assigned == Some(key.as_str()) && !mixed,
            });
        }
        rows
    })
}

/// A drop-down of what a parameter of `kind` may name of the project's: a line style or a fill pattern, or none.
pub(crate) fn named_parameter(
    ui: &mut Ui,
    model: &Model,
    kind: openarchistudio_core::object::Kind,
    width: f32,
    value: &mut serde_json::Value,
) {
    let entries = crate::properties::Entries::of(model);
    let now = value.as_str().unwrap_or_default().to_owned();
    let mut picked = now.clone();
    crate::dropdown::sized(ui, "named", width).selected_text(&now).show_ui(ui, |ui| {
        for name in entries.names(kind) {
            ui.selectable_value(&mut picked, name.clone(), name);
        }
    });
    if picked != now {
        *value = serde_json::json!(picked);
    }
}

pub(crate) fn material_parameter(ui: &mut Ui, model: &Model, width: f32, key: &mut String) {
    if let Some(Some(value)) = material_field(
        ui,
        model,
        width,
        SurfaceChoice { shown: Some(key), assigned: Some(key), mixed: false, clearable: false, tip: msg!("Building material") },
    ) {
        *key = value.to_owned();
    }
}
