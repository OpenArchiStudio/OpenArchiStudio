//! Dimension Type Properties, the dialog Edit Type opens for a dimension, as Revit's: its graphics (the string, the tick
//! mark, the pens, the colour, the dimension line's extension and the witness lines) and its text (font, size, lettering,
//! offset, background, read convention, units and the symbols), Duplicate and Rename, and OK, Cancel and Apply. And which
//! type a new dimension of a kind takes.

use crate::popup::Modal;

use egui::{Context, DragValue, Grid, Id as UiId, RichText, TextEdit};
use openarchistudio_core::dims::{Background, DimString, DimensionType, NumberStyle, Read, TextFit, TextPosition, Tick, Witness};
use openarchistudio_core::model::{DimKind, Element, Id, Model};
use openarchistudio_core::units::Units;
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

use crate::BimApp;
use crate::lang::{t, tf};
use crate::typeprops::{self, Head, Naming, Table};

/// Dimension Type Properties: one dimension type's values, and the dimensions it opened for, which OK puts on the type shown.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DimensionTypeDialog {
    name: String,
    t: DimensionType,
    elements: Vec<Id>,
    naming: Naming,
    error: Option<String>,
    find: String,
}

impl DimensionTypeDialog {
    pub(crate) fn new(m: &Model, name: String, elements: Vec<Id>) -> DimensionTypeDialog {
        let t = m.dimension_types.get(&name).cloned().unwrap_or_default();
        DimensionTypeDialog { name, t, elements, naming: Naming::None, error: None, find: String::new() }
    }

    /// What stopped OK, Apply, Duplicate or Rename, if anything did.
    #[cfg(test)]
    pub(crate) fn error(&self) -> Option<&str> {
        self.error.as_deref()
    }

    /// The `dimension_type` command for the type as typed, under `name` (from the one shown, for a duplicate).
    fn params(&self, name: &str) -> Value {
        let mut p = serde_json::to_value(&self.t).unwrap_or_else(|_| json!({}));
        if let Some(o) = p.as_object_mut() {
            o.insert("name".into(), json!(name));
            o.insert("like".into(), json!(self.name));
            // What isn't set is set back to the project's: null.
            o.entry("units").or_insert(Value::Null);
            o.entry("decimals").or_insert(Value::Null);
            // False flags are omitted in saved project data. The command
            // patches an existing type and needs the explicit off state.
            o.insert("bold".into(), json!(self.t.bold));
            o.insert("italic".into(), json!(self.t.italic));
            o.insert("underline".into(), json!(self.t.underline));
        }
        p
    }
}

/// Lengths on paper, from 0 to 50 mm.
fn mm(x: &mut f64) -> DragValue<'_> {
    DragValue::new(x).range(0.0..=50.0).speed(0.05).max_decimals(4).suffix(" mm")
}

pub(crate) const MARKERS: &[(Tick, &str)] = &[
    (Tick::WideOpenArrow, msg!("Wide open arrow")),
    (Tick::WideHollowArrow, msg!("Wide hollow arrow")),
    (Tick::WideArrow, msg!("Wide filled arrow")),
    (Tick::OpenArrow, msg!("Open Arrow")),
    (Tick::HollowArrow, msg!("Hollow arrow")),
    (Tick::Arrow, msg!("Arrow")),
    (Tick::NotchedOpenArrow, msg!("Open arrow with returns")),
    (Tick::NotchedHollowArrow, msg!("Hollow notched arrow")),
    (Tick::NotchedArrow, msg!("Filled notched arrow")),
    (Tick::Diagonal, msg!("Diagonal")),
    (Tick::HalfDiagonal, msg!("Half diagonal")),
    (Tick::RightAngle, msg!("Corner mark")),
    (Tick::Ring, msg!("Hollow circle")),
    (Tick::Dot, msg!("Dot")),
    (Tick::CrossedRing, msg!("Circle with cross")),
    (Tick::Target, msg!("Circle with dot")),
    (Tick::Crossbar, msg!("Perpendicular bar")),
    (Tick::Chevron, msg!("Chevron mark")),
    (Tick::None, msg!("None")),
];

pub(crate) const WITNESSES: &[(Witness, &str)] = &[
    (Witness::Hidden, msg!("None")),
    (Witness::Short, msg!("Short witness line")),
    (Witness::Fixed, msg!("Fixed to Dimension Line")),
    (Witness::GapToElement, msg!("Gap to Element")),
];

pub(crate) const POSITIONS: &[(TextPosition, &str)] =
    &[(TextPosition::Above, msg!("Above line")), (TextPosition::Inline, msg!("On line")), (TextPosition::Below, msg!("Below line"))];

pub(crate) fn numbers(t: &mut DimensionType) -> [(&'static str, &mut u8); 3] {
    [
        (msg!("Dimension line pen"), &mut t.line_number),
        (msg!("Dimension marker pen"), &mut t.marker_number),
        (msg!("Dimension text pen"), &mut t.text_number),
    ]
}

/// The pen of the dimension itself, which its parts are in till they are given their own.
pub(crate) const INHERIT: crate::pen_palette::Other = crate::pen_palette::Other { number: 0, label: msg!("Inherit pen"), color: None };

/// Keep only the latest sample while dragging a value. The source of
/// the image is the same dimension renderer used on the printed page.
pub(crate) fn preview(ui: &mut egui::Ui, m: &Model, dim: &DimensionType, set: u32) {
    use openarchistudio_core::render;
    let id = ui.id().with("dimension-sample");
    let pens = [dim.line_number, dim.marker_number, dim.text_number].map(|n| m.pen_sets.sets.get(&set)?.entry(n));
    let key = format!("{dim:?} {:?} {:?} {pens:?} {:?}", m.units, m.decimals, m.line_weights().at(50.));
    let cached = ui.data(|d| d.get_temp::<(String, egui::TextureHandle)>(id));
    let texture = if let Some((_, texture)) = cached.filter(|(k, _)| k == &key) {
        texture
    } else {
        let drawing = render::dimension_preview(m, dim, set);
        let Ok(pixels) = render::raster(&drawing, 720, 200, 2., (0., 0.), None) else { return };
        let sample = egui::ColorImage::from_rgba_unmultiplied([720, 200], &pixels);
        let texture = ui.ctx().load_texture("dimension-sample", sample, egui::TextureOptions::LINEAR);
        ui.data_mut(|d| d.insert_temp(id, (key, texture.clone())));
        texture
    };
    let width = ui.available_width().min(360.);
    ui.vertical_centered(|ui| ui.image((texture.id(), egui::vec2(width, width / 3.6))));
}

/// A row choosing one of `options`, each a value and its label.
fn choice<T: Copy + PartialEq>(tb: &mut Table, label: &str, value: &mut T, options: &[(T, &str)]) {
    let labels: Vec<String> = options.iter().map(|(_, l)| t(l).to_string()).collect();
    let mut now = options.iter().position(|(v, _)| v == value).and_then(|i| labels.get(i)).cloned().unwrap_or_default();
    tb.pick(label, &mut now, &labels);
    if let Some((v, _)) = labels.iter().position(|l| *l == now).and_then(|i| options.get(i)) {
        *value = *v;
    }
}

impl BimApp {
    /// The type a new dimension of `kind` is placed in: the one the Type Selector names, while the project has it, else the
    /// one its kind starts in.
    pub(crate) fn dimension_type_for(&self, kind: DimKind) -> Option<String> {
        let m = &self.session.model;
        if m.adopt_dimension_types {
            return Some(m.standard_dimension_type_name());
        }
        let types = &m.dimension_types;
        match self.types.get("dimension") {
            Some(name) if types.contains_key(name) => Some(name.clone()),
            _ => openarchistudio_core::dims::default_type(types, kind).cloned(),
        }
    }

    /// Dimension Type Properties, while it's open.
    pub(crate) fn dimension_type_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.dimension_type_dialog.take() else { return };
        let model = std::sync::Arc::clone(&self.session.model);
        let names: Vec<String> = model.dimension_types.keys().cloned().collect();
        let locked = model.adopt_dimension_types;
        let (mut ok, mut cancel, mut apply, mut asked) = (false, false, false, None);
        let r = Modal::new(UiId::new("dimension-type-properties"), t("Type Properties")).width(crate::typeprops::WIDTH).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                if locked {
                    ui.label(RichText::new(t("Adopt Dimensions & Annotations")).strong());
                    ui.label(t("The project adopts its technical standard's dimension type: change the standard or turn Adopt Dimensions & Annotations off in Manage > Technical Standards."));
                }
                asked = typeprops::head(
                    ui,
                    "dimension-type",
                    &tf("System object · {}", &[t("Dimension")]),
                    &names,
                    &d.name,
                    &mut d.naming,
                    !locked,
                    !locked,
                );
                let set = self.layer_id().map_or(model.pen_sets.model, |v| model.pen_set(v));
                let mut sample = d.t.clone();
                if let Some(number) = d.elements.first().and_then(|id| model.element_pen(*id)) {
                    for (_, pen) in numbers(&mut sample) {
                        if *pen == 0 { *pen = number; }
                    }
                }
                preview(ui, &model, &sample, set);
                let below = typeprops::foot_height(ui, d.error.is_some());
                ui.add_enabled_ui(!locked, |ui| {
                    typeprops::table(ui, "dimension-type", below, |tb| {
                    tb.group("Graphics");
                    tb.check(t(msg!("Show dimension text only")), &mut d.t.text_only);
                    choice(
                        tb,
                        t("Dimension String Type"),
                        &mut d.t.string,
                        &[
                            (DimString::Continuous, msg!("Continuous")),
                            (DimString::Baseline, msg!("Baseline")),
                            (DimString::Ordinate, msg!("Ordinate")),
                        ],
                    );
                    if !d.t.text_only {
                    choice(tb, t("Tick Mark"), &mut d.t.tick, MARKERS);
                    tb.drag(t("Tick Mark Size"), mm(&mut d.t.tick_size));
                    if model.pen_sets.sets.contains_key(&set) {
                        for (label, pen) in numbers(&mut d.t).into_iter().take(2) {
                            tb.pen(t(label), model.pens_of(set), pen, &[INHERIT]);
                        }
                    }
                    tb.weight(t("Line Weight"), &mut d.t.line_pen);
                    tb.weight(t("Tick Mark Line Weight"), &mut d.t.tick_pen);
                    tb.drag(t("Dimension Line Extension"), mm(&mut d.t.line_extension));
                    choice(
                        tb,
                        t("Witness Line Control"),
                        &mut d.t.witness,
                        WITNESSES,
                    );
                    if d.t.witness == Witness::Fixed {
                        tb.drag(t("Witness Line Length"), mm(&mut d.t.witness_length));
                    }
                    if d.t.witness == Witness::GapToElement {
                        tb.drag(t("Witness Line Gap to Element"), mm(&mut d.t.witness_gap));
                    }
                    if d.t.witness != Witness::Hidden {
                        tb.drag(t("Witness Line Extension"), mm(&mut d.t.witness_extension));
                    }
                    tb.check(t("Center Marks"), &mut d.t.centre_mark);
                    }
                    tb.drag(t("Baseline Spacing"), mm(&mut d.t.baseline_spacing));
                    tb.color(t("Color"), &mut d.t.color);
                    tb.group("Text");
                    lettering_fields(tb, &mut d.t, model.pen_sets.sets.get(&set), &mut d.find);
                    choice(tb, t(msg!("Text position")), &mut d.t.text_position, POSITIONS);
                    if d.t.text_position != TextPosition::Inline {
                        tb.drag(t("Text Offset"), mm(&mut d.t.text_offset));
                    }
                    if d.t.string == DimString::Continuous {
                        choice(tb, t(msg!("Short intervals")), &mut d.t.text_fit, &[
                            (TextFit::Classic, msg!("Classic placement")),
                            (TextFit::Flexible, msg!("Flexible placement")),
                            (TextFit::Centred, msg!("Centred placement")),
                            (TextFit::None, msg!("No adjustment")),
                        ]);
                        if matches!(d.t.text_fit, TextFit::Flexible | TextFit::Centred) {
                            tb.check(t(msg!("Allow the opposite side")), &mut d.t.allow_below);
                        }
                        if d.t.text_fit == TextFit::Flexible {
                            tb.check(t(msg!("Shift adjacent numbers")), &mut d.t.shift_neighbours);
                        } else if d.t.text_fit == TextFit::Centred {
                            tb.check(t(msg!("Allow numbers over markers")), &mut d.t.overlap_markers);
                        }
                    }
                    choice(
                        tb,
                        t("Read Convention"),
                        &mut d.t.read,
                        &[(Read::UpThenLeft, msg!("Up, then Left")), (Read::UpThenRight, msg!("Up, then Right"))],
                    );
                    let mut units: Vec<(Option<Units>, &str)> = vec![(None, msg!("Use Project Settings"))];
                    units.extend(Units::ALL.iter().map(|u| (Some(*u), u.label())));
                    choice(tb, t("Units Format"), &mut d.t.units, &units);
                    let mut places: Vec<(Option<u8>, String)> = vec![(None, t("As the units show").to_string())];
                    places.extend((0..=6u8).map(|n| (Some(n), n.to_string())));
                    let options: Vec<(Option<u8>, &str)> = places.iter().map(|(v, l)| (*v, l.as_str())).collect();
                    choice(tb, t("Decimal Places"), &mut d.t.decimals, &options);
                    tb.text(t("Radius Symbol"), &mut d.t.radius_symbol, "R");
                    tb.text(t("Diameter Symbol"), &mut d.t.diameter_symbol, "Ø");
                    tb.text(t("Equality Text"), &mut d.t.equality_text, "EQ");
                    });
                });
                typeprops::error(ui, d.error.as_deref());
            });
            crate::popup::footer(ui, |ui| {
                (ok, cancel, apply) = typeprops::foot(ui);
            });
        });
        if cancel || r.should_close() {
            return;
        }
        match asked {
            Some(Head::Switch(name)) => {
                d = DimensionTypeDialog { elements: d.elements, ..DimensionTypeDialog::new(&model, name, Vec::new()) }
            }
            Some(Head::Duplicate(name)) => match self.exec("dimension_type", &d.params(&name)) {
                Ok(_) => {
                    d = DimensionTypeDialog { elements: d.elements, ..DimensionTypeDialog::new(&self.session.model, name, Vec::new()) }
                }
                Err(e) => d.error = Some(e),
            },
            Some(Head::Rename(to)) => match self.exec("dimension_type", &json!({"name": d.name, "rename": to})) {
                Ok(_) => {
                    if self.types.get("dimension") == Some(&d.name) {
                        self.types.insert("dimension", to.clone());
                    }
                    let typed = d.t.clone();
                    d = DimensionTypeDialog { elements: d.elements, ..DimensionTypeDialog::new(&self.session.model, to, Vec::new()) };
                    d.t = typed;
                }
                Err(e) => d.error = Some(e),
            },
            None => {}
        }
        if ok || apply {
            let changed = model.dimension_types.get(&d.name) != Some(&d.t);
            let mut result = if changed { self.exec("dimension_type", &d.params(&d.name)).map(|_| ()) } else { Ok(()) };
            let moved: Vec<Id> = d
                .elements
                .iter()
                .copied()
                .filter(|id| match self.session.model.elements.get(*id) {
                    Some(Element::Dimension(x)) => x.type_name != d.name,
                    Some(Element::Dimension3D(x)) => x.type_name != d.name,
                    _ => false,
                })
                .collect();
            if result.is_ok() && !moved.is_empty() {
                result = self.exec("modify", &json!({"ids": moved, "type": d.name})).map(|_| ());
            }
            match result {
                Ok(()) if ok => {
                    if d.elements.is_empty() {
                        self.types.insert("dimension", d.name);
                    }
                    return;
                }
                Ok(()) => d.error = None,
                Err(e) => d.error = Some(e),
            }
        }
        self.dimension_type_dialog = Some(d);
    }
}

fn lettering_fields(
    tb: &mut Table,
    ty: &mut DimensionType,
    pens: Option<&std::sync::Arc<openarchistudio_core::pen_sets::Set>>,
    find: &mut String,
) {
    let fonts = openarchistudio_core::text::families();
    if let Some(set) = pens {
        tb.pen(t(msg!("Dimension text pen")), set, &mut ty.text_number, &[INHERIT]);
    }
    let font = &mut ty.font;
    tb.row(t("Text Font"), |ui, l| {
        crate::dropdown::field(ui, "dimension-type-font")
            .selected_text(font.as_str())
            .height(320.0)
            .show_ui(ui, |ui| {
                ui.add(TextEdit::singleline(find).hint_text(t("Search fonts")).desired_width(180.0));
                let find = find.trim().to_lowercase();
                for f in fonts.iter().filter(|f| f.to_lowercase().contains(&find)) {
                    ui.selectable_value(font, f.clone(), f);
                }
            })
            .response
            .labelled_by(l)
    });
    tb.drag(t("Text Size"), DragValue::new(&mut ty.text_size).range(0.1..=100.0).speed(0.1).max_decimals(2).suffix(" mm"));
    tb.check(t("Bold"), &mut ty.bold);
    tb.check(t("Italic"), &mut ty.italic);
    tb.check(t("Underline"), &mut ty.underline);
    tb.check(t(msg!("Keep numbers horizontal")), &mut ty.horizontal_text);
    tb.drag(t("Width Factor"), DragValue::new(&mut ty.width_factor).range(0.1..=10.0).speed(0.01).max_decimals(2));
    tb.drag(t(msg!("Number tracking")), DragValue::new(&mut ty.tracking).range(0.1..=10.0).speed(0.01).max_decimals(2));
    choice(
        tb,
        t("Text Background"),
        &mut ty.background,
        &[(Background::Opaque, msg!("Opaque")), (Background::Transparent, msg!("Transparent"))],
    );
    if ty.background == Background::Opaque
        && let Some(set) = pens
    {
        tb.pen(t(msg!("Number background pen")), set, &mut ty.background_number, &[INHERIT]);
    }
    tb.check(t(msg!("Frame numbers")), &mut ty.framed);
    if ty.framed
        && let Some(set) = pens
    {
        tb.pen(t(msg!("Number frame pen")), set, &mut ty.frame_number, &[INHERIT]);
    }
}

/// Text, location and optional lettering for one dimension number.
/// A dimension of one number edits its own text; of several, the number double-clicked's.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct DimensionTextDialog {
    id: Id,
    projected: bool,
    /// Saved subspan, original distance between surviving points (mm) and the user's choice.
    recovered: Option<(f64, f64, bool)>,
    movable: bool,
    customised: bool,
    lettering: DimensionType,
    find: String,
    offset: Option<[f64; 2]>,
    /// Which number, when the dimension has several.
    segment: Option<usize>,
    /// Prefix, suffix, above, below and the replacement, as typed.
    typed: [String; 5],
    error: Option<String>,
}

const FIELDS: [(&str, &str); 5] = [
    ("prefix", msg!("Prefix:")),
    ("suffix", msg!("Suffix:")),
    ("above", msg!("Above:")),
    ("below", msg!("Below:")),
    ("replace", msg!("Replace With Text:")),
];

impl DimensionTextDialog {
    pub(crate) fn new(m: &Model, id: Id, segment: usize) -> DimensionTextDialog {
        let (segment, typed) = match m.elements.get(id) {
            Some(Element::Dimension(d)) => {
                let several = m.dimension_labels(d).len() > 1;
                let segment = several.then_some(segment);
                // A segment's own text; the dimension's shows through where it has none, as it draws.
                let typed = FIELDS.map(|(f, _)| match segment {
                    Some(i) => d.texts.iter().find(|t| t.segment == i).map_or_else(String::new, |t| {
                        t.fields().into_iter().find(|(n, _)| *n == f).map_or_else(String::new, |(_, v)| v.clone())
                    }),
                    None => d.text(0, f).to_string(),
                });
                (segment, typed)
            }
            _ => (None, Default::default()),
        };
        let (projected, movable, offset) = match m.elements.get(id) {
            Some(Element::Dimension(d)) => (
                false,
                matches!(d.kind, DimKind::Aligned | DimKind::Linear),
                d.texts.iter().find(|t| t.segment == segment.unwrap_or(0)).and_then(|t| t.offset),
            ),
            Some(Element::Dimension3D(d)) => (true, d.chain.is_some(), d.chain.as_ref().and_then(|c| c.label)),
            _ => (false, false, None),
        };
        let mut typed = typed;
        let mut recovered = None;
        if let Some(Element::Dimension3D(d)) = m.elements.get(id) {
            typed[4] = d.chain.as_ref().and_then(|c| c.value.clone()).unwrap_or_default();
            if let Some(chain) = d.chain.as_deref().filter(|c| !c.detached)
                && let Some(saved) = chain.retained_measure
            {
                recovered = Some((saved, openarchistudio_core::dims3d::length(d), chain.full_span));
            }
        }
        let (mut lettering, style) = match m.elements.get(id) {
            Some(Element::Dimension(d)) => {
                (m.dimension_type(d), d.texts.iter().find(|t| t.segment == segment.unwrap_or(0)).and_then(|t| t.lettering.as_ref()))
            }
            Some(Element::Dimension3D(d)) => {
                (m.dimension_types.get(&d.type_name).cloned().unwrap_or_default(), d.chain.as_ref().and_then(|c| c.lettering.as_ref()))
            }
            _ => (DimensionType::default(), None),
        };
        if let Some(style) = style {
            style.apply(&mut lettering);
        }
        DimensionTextDialog {
            id,
            segment,
            typed,
            projected,
            recovered,
            movable,
            offset,
            lettering,
            customised: style.is_some(),
            find: String::new(),
            error: None,
        }
    }

    /// The `dimension_text` command for what is typed.
    fn params(&self) -> Value {
        let mut p = json!({"id": self.id});
        if let Some((_, _, full)) = self.recovered {
            p["full_span"] = json!(full);
        }
        if let Some(i) = self.segment {
            p["segment"] = json!(i);
        }
        for ((f, _), t) in FIELDS.iter().zip(&self.typed) {
            if !self.projected || *f == "replace" {
                p[*f] = json!(t);
            }
        }
        if self.movable {
            p["offset"] = json!(self.offset);
            p["lettering"] = json!(self.customised.then(|| NumberStyle::from(&self.lettering)));
        }
        p
    }
}

impl BimApp {
    /// Dimension Text, while it's open.
    pub(crate) fn dimension_text_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.dimension_text_dialog.take() else { return };
        let (mut ok, mut cancel) = (false, false);
        let r = Modal::new(UiId::new("dimension-text"), t("Dimension Text")).width(580.0).show(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                if let Some(i) = d.segment {
                    ui.label(tf("Segment {}", &[&(i + 1).to_string()]));
                }
                if let Some((saved, original, full)) = &mut d.recovered {
                    let mm = |n: f64| ((n * 1000.).round() / 1000.).to_string();
                    ui.label(tf(
                        msg!("The imported label reads {} mm. The surviving points were {} mm apart."),
                        &[&mm(*saved), &mm(*original)],
                    ));
                    ui.checkbox(full, t(msg!("Always measure the full span")));
                }
                Grid::new("dimension-text-fields").num_columns(2).spacing([12.0, 6.0]).show(ui, |ui| {
                    for ((field, label), typed) in FIELDS.iter().zip(d.typed.iter_mut()) {
                        if d.projected && *field != "replace" {
                            continue;
                        }
                        let l = ui.label(t(label));
                        if *field == "replace" {
                            ui.horizontal(|ui| {
                                ui.add_sized(
                                    [210.0, ui.spacing().interact_size.y],
                                    TextEdit::singleline(typed).hint_text(t(msg!("Measured value"))),
                                )
                                .labelled_by(l.id);
                                if ui.small_button(t(msg!("Insert value"))).clicked() {
                                    typed.push_str(openarchistudio_core::dims::MEASURED_VALUE);
                                }
                                if ui.small_button(t(msg!("Clear"))).clicked() {
                                    typed.clear();
                                }
                            });
                        } else {
                            ui.add_sized([260.0, ui.spacing().interact_size.y], TextEdit::singleline(typed)).labelled_by(l.id);
                        }
                        ui.end_row();
                    }
                    if d.movable {
                        let mut automatic = d.offset.is_none();
                        ui.label(t(msg!("Text position")));
                        if ui.checkbox(&mut automatic, t(msg!("Automatic placement"))).changed() {
                            d.offset = (!automatic).then_some([0., 0.]);
                        }
                        ui.end_row();
                        if let Some(offset) = &mut d.offset {
                            for (label, distance) in [msg!("Along dimension line"), msg!("Above dimension line")].into_iter().zip(offset) {
                                ui.label(t(label));
                                ui.add(DragValue::new(distance).speed(0.5).max_decimals(4).suffix(" mm"));
                                ui.end_row();
                            }
                        }
                    }
                });
                if d.movable {
                    ui.checkbox(&mut d.customised, t(msg!("Custom lettering for this number")));
                    if d.customised {
                        let model = &self.session.model;
                        let set = self.layer_id().map_or(model.pen_sets.model, |v| model.pen_set(v));
                        let below = typeprops::foot_height(ui, d.error.is_some());
                        typeprops::table(ui, "number-lettering", below, |tb| {
                            lettering_fields(tb, &mut d.lettering, model.pen_sets.sets.get(&set), &mut d.find);
                        });
                    }
                }
                if let Some(e) = &d.error {
                    ui.colored_label(crate::style::pal().error, e);
                }
            });
            crate::popup::footer(ui, |ui| {
                ui.horizontal(|ui| {
                    ok = ui.button(t("OK")).clicked();
                    cancel = ui.button(t("Cancel")).clicked();
                });
            });
        });
        if cancel || r.should_close() {
            return;
        }
        if ok {
            match self.exec("dimension_text", &d.params()) {
                Ok(_) => return,
                Err(e) => d.error = Some(e),
            }
        }
        self.dimension_text_dialog = Some(d);
    }
}
