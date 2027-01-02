//! A pen chosen by eye, as Archicad's pen fields choose one: beside the number typed, a sample of the pen, which opens the palette of
//! all its set's pens, each in its colour, with the weight and the description of the one under the pointer. And the line weights'
//! field, a list of the pens 0 to 16 as wide as they draw.
use crate::{graphics::pen_name, lang::t, pal};
use egui::{
    Align2, Color32, DragValue, FontId, Painter, PopupCloseBehavior, Rect, Response, Sense, Stroke, StrokeKind, Ui, WidgetInfo, WidgetType,
    pos2, vec2,
};
use openarchistudio_core::{
    pen::{MAX_PEN, Pen},
    pen_sets::{Entry, Set},
};
use openarchistudio_i18n::msg;

/// What a field takes besides the pens: its number, what it is called, and the colour it stands for, if it is one.
#[derive(Clone, Copy)]
pub(crate) struct Other {
    pub number: i16,
    pub label: &'static str,
    pub color: Option<[u8; 3]>,
}

/// No pen, paper's own.
pub(crate) const TRANSPARENT: Other = Other { number: 0, label: msg!("Transparent"), color: None };
/// The colour of the window or the paper.
pub(crate) const WINDOW: Other = Other { number: -1, label: msg!("Window background"), color: Some([255; 3]) };

/// A pen's place in the palette: its colour, and its line under it.
const CELL: egui::Vec2 = vec2(18.0, 23.0);
const LINE: f32 = 7.0;
const COLUMNS: usize = 20;
/// How many times its size on paper a sample's line is, at 96 dots an inch.
const ENLARGED: f32 = 1.5;

fn rgb([r, g, b]: [u8; 3]) -> Color32 {
    Color32::from_rgb(r, g, b)
}

/// What a pen is: its number, weight and use.
pub(crate) fn about(number: i16, e: &Entry) -> String {
    let what = if e.description.is_empty() { String::new() } else { format!("  ·  {}", e.description) };
    format!("{number}  ·  {:.2} mm{what}", e.mm)
}

/// A line `mm` wide in `color` across `rect`, on paper.
fn line(p: &Painter, rect: Rect, color: Color32, mm: f64) {
    p.rect(rect, 1.0, Color32::WHITE, Stroke::new(1.0, pal().border), StrokeKind::Inside);
    let width = (mm as f32 * 96.0 / 25.4 * ENLARGED).clamp(0.6, rect.height() - 2.0);
    let y = rect.center().y;
    p.line_segment([pos2(rect.left() + 3.0, y), pos2(rect.right() - 3.0, y)], Stroke::new(width, color));
}

/// What `number` draws: its pen's colour beside its line, or one of the `others`: a colour, or nothing.
fn sample(p: &Painter, rect: Rect, set: &Set, number: i16, others: &[Other]) {
    let entry = u8::try_from(number).ok().and_then(|n| set.entry(n));
    let Some(e) = entry else {
        let color = others.iter().find(|o| o.number == number).and_then(|o| o.color);
        p.rect(rect, 1.0, color.map_or(Color32::WHITE, rgb), Stroke::new(1.0, pal().border), StrokeKind::Inside);
        if color.is_none() {
            p.line_segment([rect.left_bottom(), rect.right_top()], Stroke::new(1.0, pal().error));
        }
        return;
    };
    let (chip, rest) = rect.split_left_right_at_x(rect.left() + rect.height());
    line(p, rest, rgb(e.rgb), e.mm);
    p.rect(chip, 1.0, rgb(e.rgb), Stroke::new(1.0, pal().border), StrokeKind::Inside);
}

/// The sample of pen `number` of `set`, a button named `name`, and the palette it opens, whose pick `number` becomes. True when it did.
pub(crate) fn pen_button(ui: &mut Ui, set: &Set, name: &str, number: &mut i16, others: &[Other]) -> bool {
    let (rect, r) = ui.allocate_exact_size(vec2(46.0, 20.0), Sense::click());
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, tip(name)));
    sample(ui.painter(), rect, set, *number, others);
    if r.hovered() || r.has_focus() {
        ui.painter().rect_stroke(rect, 1.0, Stroke::new(1.5, pal().accent), StrokeKind::Outside);
    }
    let mut picked = None;
    egui::Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).show(|ui| {
        picked = palette(ui, set, *number, others);
        if picked.is_some() {
            ui.close();
        }
    });
    let shown = match u8::try_from(*number).ok().and_then(|n| set.entry(n)) {
        Some(e) => about(*number, e),
        None => others.iter().find(|o| o.number == *number).map(|o| t(o.label).to_owned()).unwrap_or_default(),
    };
    r.on_hover_text(shown);
    let changed = picked.is_some_and(|n| n != *number);
    if let Some(n) = picked {
        *number = n;
    }
    changed
}

/// What the button that opens a palette is called: the field's name, so the two are told apart.
fn tip(name: &str) -> String {
    format!("{name}: {}", t(msg!("Pen palette")))
}

/// Every pen of `set`, and the `others` over them. The one clicked.
fn palette(ui: &mut Ui, set: &Set, number: i16, others: &[Other]) -> Option<i16> {
    let mut picked = None;
    let width = COLUMNS as f32 * CELL.x;
    ui.set_width(width);
    ui.strong(&set.name);
    if !others.is_empty() {
        ui.horizontal(|ui| {
            for other in others {
                if ui.selectable_label(number == other.number, t(other.label)).clicked() {
                    picked = Some(other.number);
                }
            }
        });
    }
    let rows = set.pens.len().div_ceil(COLUMNS);
    let (rect, _) = ui.allocate_exact_size(vec2(width, rows as f32 * CELL.y), Sense::hover());
    let id = ui.id().with("pens");
    let mut over = None;
    let place = |i: usize| Rect::from_min_size(rect.min + vec2((i % COLUMNS) as f32 * CELL.x, (i / COLUMNS) as f32 * CELL.y), CELL);
    for (n, e) in (1..).zip(&set.pens) {
        let cell = place(n as usize - 1);
        let r = ui.interact(cell, id.with(n), Sense::click());
        r.widget_info(|| WidgetInfo::selected(WidgetType::Button, true, n == number, format!("{} {n}", t(msg!("Pen")))));
        let (chip, under) = cell.shrink(0.5).split_top_bottom_at_y(cell.bottom() - LINE);
        ui.painter().rect_filled(chip, 0.0, rgb(e.rgb));
        // How heavy it draws, in the interface's ink: a pale pen's own colour wouldn't be seen.
        let high = (e.mm as f32 * 96.0 / 25.4 * ENLARGED).clamp(0.6, LINE - 2.0);
        let y = under.center().y;
        ui.painter().line_segment([pos2(under.left(), y), pos2(under.right(), y)], Stroke::new(high, pal().text));
        if r.hovered() || r.has_focus() {
            over = Some((cell, n));
        }
        if r.clicked() {
            picked = Some(n);
        }
    }
    let ring = |cell: Rect| {
        ui.painter().rect_stroke(cell, 0.0, Stroke::new(3.0, Color32::WHITE), StrokeKind::Middle);
        ui.painter().rect_stroke(cell, 0.0, Stroke::new(1.0, Color32::BLACK), StrokeKind::Middle);
    };
    if let Some(i) = usize::try_from(number).ok().and_then(|n| n.checked_sub(1)).filter(|i| *i < set.pens.len()) {
        ring(place(i));
    }
    if let Some((cell, _)) = over {
        ring(cell);
    }
    // The pen under the pointer, else the one chosen.
    let n = over.map_or(number, |(_, n)| n);
    let (row, _) = ui.allocate_exact_size(vec2(width, 24.0), Sense::hover());
    if let Some(e) = u8::try_from(n).ok().and_then(|n| set.entry(n)) {
        let (left, right) = row.split_left_right_at_x(row.left() + 92.0);
        sample(ui.painter(), left.shrink2(vec2(0.0, 2.0)), set, n, others);
        let at = pos2(right.left() + 8.0, right.center().y);
        ui.painter().with_clip_rect(row).text(at, Align2::LEFT_CENTER, about(n, e), FontId::proportional(12.5), pal().text);
    }
    picked
}

/// A pen's field: its number typed, and the sample that opens the palette. True when it changed.
pub(crate) fn pen_field(ui: &mut Ui, set: &Set, name: &str, label: Option<egui::Id>, number: &mut i16, others: &[Other]) -> bool {
    let least = others.iter().map(|o| o.number).min().unwrap_or(1).min(1);
    // What is no pen has no number to show: a colour of its own, or what it is instead.
    let own = others.iter().find(|o| o.number == *number && o.number == 0).map(|o| if o.color.is_some() { "—" } else { t(o.label) });
    ui.horizontal(|ui| {
        let value = DragValue::new(number).range(least..=255).speed(0.2);
        let r = ui.add(match own {
            Some(own) => value.custom_formatter(move |_, _| own.to_owned()),
            None => value,
        });
        let r = match label {
            Some(label) => r.labelled_by(label),
            None => {
                r.widget_info(|| WidgetInfo::labeled(WidgetType::DragValue, true, name));
                r
            }
        };
        pen_button(ui, set, name, number, others) | r.changed()
    })
    .inner
}

/// [`pen_field`] on a number from 1, or from 0 where one of the `others` is 0.
pub(crate) fn pen_field_u8(ui: &mut Ui, set: &Set, name: &str, label: Option<egui::Id>, number: &mut u8, others: &[Other]) -> bool {
    let mut n = i16::from(*number);
    let changed = pen_field(ui, set, name, label, &mut n, others);
    *number = u8::try_from(n).unwrap_or(*number);
    changed
}

/// One of the pens 0 to 16: a list of them, each as wide as it draws. Named `name` for screen readers.
pub(crate) fn weight_field(ui: &mut Ui, pen: &mut Pen, name: &str, width: f32) -> Response {
    let r = crate::dropdown::sized(ui, name, width)
        .selected_text(pen_name(*pen))
        .height(420.0)
        .show_ui(ui, |ui| {
            for each in (0..=MAX_PEN).map(Pen) {
                ui.horizontal(|ui| {
                    ui.selectable_value(pen, each, pen_name(each));
                    // The samples stand in a column, clear of the longest name.
                    ui.add_space((98.0 - ui.min_rect().width()).max(0.0));
                    let (rect, r) = ui.allocate_exact_size(vec2(ui.available_width().max(74.0), 18.0), Sense::click());
                    line(ui.painter(), rect, Color32::BLACK, each.mm());
                    if r.clicked() {
                        *pen = each;
                        ui.close();
                    }
                });
            }
        })
        .response;
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, name));
    r
}
