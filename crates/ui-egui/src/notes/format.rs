//! A text's settings, as Archicad has them. Over a note being written, the Text Formatting palette sets what of it is selected: font,
//! size, pen, style, script, alignment, leading, indents and tabs ([`super::ruler`] sets those by hand). Of a whole note, or of the
//! next ones, Properties and the Info Box set the same and its block: the anchor point, the width its lines wrap to, its ground and
//! its frame. The font's list holds fonts alone.
use super::{NoteEdit, Which, leader_type};
use crate::{
    BimApp, Status,
    lang::t,
    pal,
    pen_palette::{Other, pen_field_u8, weight_field},
    properties::{grid, group_header},
};
use egui::{
    Align2, Color32, DragValue, FontId, Id as UiId, Painter, Rect, Response, Sense, Stroke, StrokeKind, TextEdit, Ui, WidgetInfo,
    WidgetType, pos2, vec2,
};
use openarchistudio_core::{
    model::{Element, Id, Model, Note, TextAnchor},
    object::Align,
    pen_sets::Set,
    render,
    text::{self, Format, LINE_PITCH, Paragraph, Script, TextType},
};
use openarchistudio_i18n::msg;
use serde_json::{Map, Value, json};
use std::sync::Arc;

/// Signs that no keyboard has.
const SYMBOLS: [char; 48] = [
    '°', '±', 'Ø', '²', '³', '№', '×', '÷', '≤', '≥', '≈', '≠', '∅', '√', '∞', '∠', '⊥', '∥', '∆', 'Σ', '½', '¼', '¾', '‰', '←', '→', '↑',
    '↓', '↔', '↕', '•', '·', '…', '–', '—', '«', '»', '„', '“', '”', '§', '©', '®', '™', '€', '₽', 'µ', 'Ω',
];

/// A small button that stays pressed, its picture drawn by `paint`.
fn press(ui: &mut Ui, name: &str, on: bool, paint: impl FnOnce(&Painter, Rect, Color32)) -> Response {
    let (rect, r) = ui.allocate_exact_size(vec2(24.0, 22.0), Sense::click());
    let enabled = ui.is_enabled();
    r.widget_info(|| WidgetInfo::selected(WidgetType::Button, enabled, on, name));
    if on || r.hovered() {
        let fill = if on { crate::objects::controls::selected(ui) } else { pal().hover_fill };
        ui.painter().rect(rect, 3.0, fill, Stroke::new(1.0, pal().border), StrokeKind::Inside);
    }
    if r.has_focus() {
        ui.painter().rect_stroke(rect, 3.0, crate::style::focus_ring(), StrokeKind::Inside);
    }
    paint(ui.painter(), rect, if enabled { pal().text } else { pal().muted });
    r.on_hover_text(name)
}

/// Bold, italic, underlined and struck out, each on or not. The one pressed.
fn styles(ui: &mut Ui, on: [bool; 4]) -> Option<Which> {
    let mut pressed = None;
    ui.spacing_mut().item_spacing.x = 2.0;
    for ((which, letter, name), on) in [
        (Which::Bold, "B", msg!("Bold (Ctrl+B)")),
        (Which::Italic, "I", msg!("Italic (Ctrl+I)")),
        (Which::Underline, "U", msg!("Underline (Ctrl+U)")),
        (Which::Strike, "S", msg!("Strikethrough")),
    ]
    .into_iter()
    .zip(on)
    {
        let r = press(ui, t(name), on, |p, rect, ink| {
            let mut job = egui::text::LayoutJob::default();
            let line = |yes: bool| if yes { Stroke::new(1.2, ink) } else { Stroke::NONE };
            job.append(
                letter,
                0.0,
                egui::TextFormat {
                    font_id: FontId::proportional(14.0),
                    color: ink,
                    italics: which == Which::Italic,
                    underline: line(which == Which::Underline),
                    strikethrough: line(which == Which::Strike),
                    ..Default::default()
                },
            );
            let galley = p.layout_job(job);
            let at = rect.center() - galley.size() / 2.0;
            // The interface's font has no bold face: a letter over itself is one.
            for x in if which == Which::Bold { &[-0.4, 0.4][..] } else { &[0.0] } {
                p.galley(at + vec2(*x, 0.0), galley.clone(), ink);
            }
        });
        if r.clicked() {
            pressed = Some(which);
        }
    }
    pressed
}

/// The four alignments of a paragraph, `now` pressed. The one clicked.
fn alignments(ui: &mut Ui, now: Option<Align>) -> Option<Align> {
    let mut pressed = None;
    ui.spacing_mut().item_spacing.x = 2.0;
    for (align, name) in [
        (Align::Left, msg!("Align left")),
        (Align::Center, msg!("Align centre")),
        (Align::Right, msg!("Align right")),
        (Align::Justify, msg!("Justify")),
    ] {
        let r = press(ui, t(name), now == Some(align), |p, rect, ink| {
            for (i, short) in [0.0, 5.0, 1.0, 6.0].into_iter().enumerate() {
                let y = rect.top() + 6.0 + 3.5 * i as f32;
                let (l, r) = (rect.left() + 5.0, rect.right() - 5.0);
                let (l, r) = match align {
                    Align::Left => (l, r - short),
                    Align::Center => (l + short / 2.0, r - short / 2.0),
                    Align::Right => (l + short, r),
                    Align::Justify => (l, r),
                };
                p.line_segment([pos2(l, y), pos2(r, y)], Stroke::new(1.3, ink));
            }
        });
        if r.clicked() {
            pressed = Some(align);
        }
    }
    pressed
}

/// The nine points a block may be anchored at, `now` filled. The one clicked.
fn anchors(ui: &mut Ui, now: TextAnchor) -> Option<TextAnchor> {
    const NAMES: [&str; 9] = [
        msg!("Anchor: top left"),
        msg!("Anchor: top"),
        msg!("Anchor: top right"),
        msg!("Anchor: left"),
        msg!("Anchor: centre"),
        msg!("Anchor: right"),
        msg!("Anchor: bottom left"),
        msg!("Anchor: bottom"),
        msg!("Anchor: bottom right"),
    ];
    let (rect, _) = ui.allocate_exact_size(vec2(51.0, 39.0), Sense::hover());
    let inner = rect.shrink2(vec2(6.0, 5.0));
    ui.painter().rect_stroke(inner, 0.0, Stroke::new(1.0, pal().border), StrokeKind::Middle);
    let mut picked = None;
    for (anchor, name) in TextAnchor::ALL.into_iter().zip(NAMES) {
        let (x, y) = anchor.shares();
        let at = inner.min + vec2(inner.width() * x as f32, inner.height() * y as f32);
        let r = ui.interact(Rect::from_center_size(at, vec2(14.0, 12.0)), ui.id().with(name), Sense::click());
        r.widget_info(|| WidgetInfo::selected(WidgetType::RadioButton, true, anchor == now, t(name)));
        let dot = Rect::from_center_size(at, vec2(7.0, 7.0));
        let fill = if anchor == now { pal().accent } else { pal().surface };
        let edge = if r.hovered() || r.has_focus() { pal().accent } else { pal().text };
        ui.painter().rect(dot, 0.0, fill, Stroke::new(1.0, edge), StrokeKind::Inside);
        if r.on_hover_text(t(name)).clicked() {
            picked = Some(anchor);
        }
    }
    picked
}

/// The fonts there are, `shown` picked of them, or several fonts when `mixed`. The one clicked. What is typed over the list narrows it.
fn fonts(ui: &mut Ui, salt: &str, shown: &str, mixed: bool, width: f32) -> (Option<String>, Response) {
    let mut picked = None;
    let find_id = UiId::new(("font-find", salt));
    let r = crate::dropdown::sized(ui, salt, width)
        .selected_text(if mixed { "—" } else { shown })
        .height(320.0)
        .show_ui(ui, |ui| {
            let mut find: String = ui.data(|d| d.get_temp(find_id)).unwrap_or_default();
            ui.add(TextEdit::singleline(&mut find).hint_text(t("Search fonts")).desired_width(180.0));
            let typed = find.trim().to_lowercase();
            for f in text::families() {
                if f.to_lowercase().contains(&typed) && ui.selectable_label(!mixed && f == shown, f.as_str()).clicked() {
                    picked = Some(f);
                }
            }
            if picked.is_some() {
                find.clear();
            }
            ui.data_mut(|d| d.insert_temp(find_id, find));
        })
        .response;
    r.widget_info(|| WidgetInfo::labeled(WidgetType::ComboBox, true, t("Text Font")));
    (picked, r.on_hover_text(t("Text Font")))
}

fn mm(value: &mut f64, range: std::ops::RangeInclusive<f64>) -> DragValue<'_> {
    DragValue::new(value).range(range).speed(0.05).max_decimals(3).suffix(" mm")
}

/// A factor as a percentage of `whole`.
fn percent(value: &mut f64, whole: f64, range: std::ops::RangeInclusive<f64>) -> DragValue<'_> {
    let (least, most) = range.into_inner();
    DragValue::from_get_set(move |set| {
        if let Some(v) = set {
            *value = (v / 100.0 * whole).clamp(least, most);
        }
        *value / whole * 100.0
    })
    .range(least / whole * 100.0..=most / whole * 100.0)
    .speed(1.0)
    .max_decimals(1)
    .suffix(" %")
}

fn varied(value: DragValue<'_>, mixed: bool) -> DragValue<'_> {
    if mixed { value.custom_formatter(|_, _| "—".into()) } else { value }
}

fn named(r: Response, name: &str) -> Response {
    r.widget_info(|| WidgetInfo::labeled(WidgetType::DragValue, true, name));
    r.on_hover_text(name)
}

impl NoteEdit {
    /// Whether all of the note is selected, so what is set is the note's own.
    pub(crate) fn whole(&self) -> bool {
        let (a, b) = self.range();
        b - a == self.chars.len()
    }

    /// What is typed where the caret is takes this format: the character's before it, as a word processor does, unless another was
    /// asked for; at the start of a paragraph, that paragraph's.
    pub(crate) fn typing(&self) -> Format {
        if let Some(next) = &self.next {
            return next.clone();
        }
        let (a, _) = self.range();
        let starts = a == 0 || self.chars.get(a - 1) == Some(&'\n');
        let own = self.chars.get(a).is_some_and(|c| *c != '\n');
        let from = if starts && own { Some(a) } else { a.checked_sub(1) };
        from.and_then(|i| self.formats.get(i)).cloned().unwrap_or_default()
    }

    /// The format of what is selected, or of what is typed next.
    pub(crate) fn format(&mut self, mut edit: impl FnMut(&mut Format)) {
        let (a, b) = self.range();
        if a == b {
            let mut next = self.typing();
            edit(&mut next);
            self.next = Some(next);
        } else {
            self.formats[a..b].iter_mut().for_each(edit);
        }
    }

    /// What `get` says of the first character selected, or of what is typed next, and whether the rest of the selection says otherwise.
    pub(crate) fn shown<T: PartialEq>(&self, get: impl Fn(&Format) -> T) -> (T, bool) {
        let (a, b) = self.range();
        if a == b {
            return (get(&self.typing()), false);
        }
        let first = get(&self.formats[a]);
        let mixed = self.formats[a..b].iter().any(|f| get(f) != first);
        (first, mixed)
    }

    /// Lettering for the selection: all of the note's, its own (`whole`), with what its parts had of it cleared; else those parts'.
    fn letter(&mut self, m: &Model, whole: impl FnOnce(&mut TextType), clear: impl FnMut(&mut Format), part: impl FnMut(&mut Format)) {
        if !self.whole() {
            return self.format(part);
        }
        let mut own = m.note_lettering(&self.note).into_owned();
        whole(&mut own);
        self.note.lettering = Some(Box::new(own));
        self.formats.iter_mut().for_each(clear);
    }

    /// The selection made bold, italic, underlined or struck out, or not: not when all of it is already.
    pub(crate) fn toggle(&mut self, m: &Model, which: Which) {
        let base = m.note_lettering(&self.note).style();
        let (on, mixed) = self.shown(|f| which.of(f.over(base)));
        let on = !on || mixed;
        self.letter(m, |own| *which.own(own) = on, |f| *which.part(f) = None, |f| *which.part(f) = Some(on));
    }

    /// The paragraphs the caret or the selection is in, set each on its own.
    pub(crate) fn paragraphs(&mut self, mut edit: impl FnMut(&mut Paragraph)) {
        let mut set = |f: &mut Format| {
            let mut p = f.paragraph.as_deref().cloned().unwrap_or_default();
            edit(&mut p);
            f.paragraph = (p != Paragraph::default()).then(|| Arc::new(p));
        };
        let mut next = self.typing();
        set(&mut next);
        text::edit_paragraphs(&self.chars, &mut self.formats, (self.caret, self.anchor), &mut set);
        if self.caret == self.anchor {
            self.next = Some(next);
        }
    }

    /// How the first paragraph of the selection, or the caret's, is set.
    pub(crate) fn paragraph(&self) -> Paragraph {
        let (a, b) = text::paragraphs_of(&self.chars, self.range());
        let of = |f: &Format| f.paragraph.as_deref().cloned().unwrap_or_default();
        if a < b { of(&self.formats[a]) } else { of(&self.typing()) }
    }

    /// How the paragraphs of the selection are aligned: none when not all alike.
    fn aligned(&self) -> Option<Align> {
        let (a, b) = text::paragraphs_of(&self.chars, self.range());
        let of = |f: &Format| f.align.unwrap_or(self.note.align);
        let Some(first) = self.formats.get(a..b).and_then(|f| f.first()) else { return Some(of(&self.typing())) };
        self.formats[a..b].iter().all(|f| of(f) == of(first)).then(|| of(first))
    }

    fn align(&mut self, align: Align) {
        let (a, b) = text::paragraphs_of(&self.chars, self.range());
        if b - a == self.chars.len() {
            self.note.align = align;
            self.formats.iter_mut().for_each(|f| f.align = None);
            return;
        }
        let own = (align != self.note.align).then_some(align);
        let mut next = self.typing();
        next.align = own;
        text::edit_paragraphs(&self.chars, &mut self.formats, (self.caret, self.anchor), |f| f.align = own);
        if self.caret == self.anchor {
            self.next = Some(next);
        }
    }

    /// The palette's rows. True when the note is finished.
    fn palette(&mut self, ui: &mut Ui, m: &Model, set: &Set) -> bool {
        let base = m.note_lettering(&self.note).into_owned();
        ui.horizontal(|ui| {
            let (font, mixed) = self.shown(|f| f.font.clone().unwrap_or_else(|| base.font.as_str().into()));
            if let (Some(font), _) = fonts(ui, "note-font", &font, mixed, 168.0) {
                let face: Arc<str> = font.as_str().into();
                self.letter(m, |own| own.font = font, |f| f.font = None, |f| f.font = Some(face.clone()));
            }
            let (mut size, mixed) = self.shown(|f| f.size.unwrap_or(base.size));
            if named(ui.add(varied(mm(&mut size, 0.1..=100.0), mixed)), t("Text Size")).changed() {
                self.letter(m, |own| own.size = size, |f| f.size = None, |f| f.size = Some(size));
            }
            let (pen, _) = self.shown(|f| f.pen.or(base.pen));
            let mut number = pen.unwrap_or(0);
            if pen_field_u8(ui, set, t(msg!("Text pen")), None, &mut number, &[by_colour(base.color)]) {
                let pen = (number != 0).then_some(number);
                self.letter(m, |own| own.pen = pen, |f| f.pen = None, |f| f.pen = pen);
            }
        });
        ui.horizontal(|ui| {
            let style = base.style();
            let on =
                [Which::Bold, Which::Italic, Which::Underline, Which::Strike].map(|w| self.shown(|f| w.of(f.over(style))) == (true, false));
            if let Some(which) = styles(ui, on) {
                self.toggle(m, which);
            }
            let (script, mixed) = self.shown(|f| f.script);
            for (kind, letter, name) in [(Script::Super, "x²", msg!("Superscript")), (Script::Sub, "x₂", msg!("Subscript"))] {
                let on = script == Some(kind) && !mixed;
                let r = press(ui, t(name), on, |p, rect, ink| {
                    p.text(rect.center(), Align2::CENTER_CENTER, letter, FontId::proportional(13.0), ink);
                });
                if r.clicked() {
                    self.format(|f| f.script = (!on).then_some(kind));
                }
            }
            ui.separator();
            if let Some(align) = alignments(ui, self.aligned()) {
                self.align(align);
            }
            ui.separator();
            let mut pitch = self.paragraph().line_spacing.unwrap_or(base.line_spacing);
            if named(ui.add(percent(&mut pitch, LINE_PITCH, 0.5..=10.0)), t(msg!("Leading"))).changed() {
                let own = (pitch != base.line_spacing).then_some(pitch);
                self.paragraphs(|p| p.line_spacing = own);
            }
        });
        let finish = ui.horizontal(|ui| {
            let r = ui.button("Ω").on_hover_text(t(msg!("Insert symbol")));
            r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, t(msg!("Insert symbol"))));
            egui::Popup::menu(&r).show(|ui| {
                ui.spacing_mut().item_spacing = vec2(2.0, 2.0);
                for row in SYMBOLS.chunks(12) {
                    ui.horizontal(|ui| {
                        for c in row {
                            if ui.add_sized([24.0, 24.0], egui::Button::new(c.to_string())).clicked() {
                                self.insert(&c.to_string());
                                ui.close();
                            }
                        }
                    });
                }
            });
            ui.toggle_value(&mut self.tabs_open, t(msg!("Indents and Tabs")));
            if ui.button(t(msg!("Clear formatting"))).clicked() {
                let (a, b) = self.range();
                self.formats[a..b].fill(Format::default());
                self.next = None;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| ui.button(t("Finish")).clicked()).inner
        });
        if self.tabs_open {
            self.indents(ui);
        }
        finish.inner
    }

    /// Indents and tab stops in figures: what the ruler over the note sets by hand.
    fn indents(&mut self, ui: &mut Ui) {
        let now = self.paragraph();
        let mut p = now.clone();
        ui.separator();
        ui.horizontal(|ui| {
            for (value, label) in
                [(&mut p.first, msg!("First line")), (&mut p.left, msg!("Left indent")), (&mut p.right, msg!("Right indent"))]
            {
                ui.label(t(label));
                named(ui.add(mm(value, 0.0..=1000.0)), t(label));
            }
        });
        ui.horizontal_wrapped(|ui| {
            ui.label(t(msg!("Tab stops")));
            let mut gone = None;
            for (i, stop) in p.tabs.iter_mut().enumerate() {
                let name = format!("{} {}", t(msg!("Tab stop")), i + 1);
                named(ui.add(mm(stop, 0.1..=1000.0)), &name);
                let r = ui.small_button("×").on_hover_text(t("Delete"));
                r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, format!("{}: {name}", t("Delete"))));
                if r.clicked() {
                    gone = Some(i);
                }
            }
            if let Some(i) = gone {
                p.tabs.remove(i);
            }
            let full = p.tabs.len() >= text::MAX_TABS;
            if ui.add_enabled(!full, egui::Button::new("+").small()).on_hover_text(t(msg!("Add a tab stop"))).clicked() {
                p.tabs.push(p.tabs.last().map_or(10.0, |last| last + 10.0));
            }
        });
        if p != now {
            p.tabs.sort_by(f64::total_cmp);
            self.paragraphs(|own| *own = p.clone());
        }
    }
}

/// A pen of none: the text is in its colour, `color`.
fn by_colour(color: [u8; 3]) -> Other {
    Other { number: 0, label: msg!("By colour"), color: Some(color) }
}

/// The settings of notes, or of those to come: what the first of them has, changed as the rows are.
struct Block<'a> {
    m: &'a Model,
    set: &'a Set,
    note: Note,
    own: TextType,
    /// The pen the element itself was given, where its lettering has none.
    element: Option<u8>,
    others: Vec<(Note, TextType)>,
}

impl Block<'_> {
    fn mixed<T: PartialEq>(&self, get: impl Fn(&Note, &TextType) -> T) -> bool {
        let first = get(&self.note, &self.own);
        self.others.iter().any(|(n, own)| get(n, own) != first)
    }

    fn font(&mut self, ui: &mut Ui, salt: &str, width: f32) {
        let mixed = self.mixed(|_, own| own.font.clone());
        if let (Some(font), _) = fonts(ui, salt, &self.own.font.clone(), mixed, width) {
            self.own.font = font;
        }
    }

    fn size(&mut self, ui: &mut Ui) {
        let mixed = self.mixed(|_, own| own.size);
        named(ui.add(varied(mm(&mut self.own.size, 0.1..=100.0), mixed)), t("Text Size"));
    }

    fn pen(&mut self, ui: &mut Ui) {
        let mut number = self.own.pen.or(self.element).unwrap_or(0);
        if pen_field_u8(ui, self.set, t(msg!("Text pen")), None, &mut number, &[by_colour(self.own.color)]) {
            self.own.pen = (number != 0).then_some(number);
        }
    }

    fn style(&mut self, ui: &mut Ui) {
        let on = [Which::Bold, Which::Italic, Which::Underline, Which::Strike].map(|w| *w.own(&mut self.own));
        if let Some(which) = styles(ui, on) {
            *which.own(&mut self.own) ^= true;
        }
    }

    fn align(&mut self, ui: &mut Ui) {
        let mixed = self.mixed(|n, _| n.align);
        if let Some(align) = alignments(ui, (!mixed).then_some(self.note.align)) {
            self.note.align = align;
        }
    }

    fn anchor(&mut self, ui: &mut Ui) {
        if let Some(anchor) = anchors(ui, self.note.anchor) {
            self.note.anchor = anchor;
        }
    }

    /// The note as it is set now.
    fn done(&self) -> Note {
        let mut note = self.note.clone();
        let was = self.m.note_lettering(&note);
        if *was != self.own {
            let mut own = self.own.clone();
            super::reframe(&was, &mut own);
            note.lettering = Some(Box::new(own));
        }
        if note.wrap && note.alignment_width.is_none() {
            let width = render::note_layout(self.m, &Note { wrap: false, ..note.clone() }).width;
            note.alignment_width = Some((width * 10.0).ceil().max(10.0) / 10.0);
        }
        note
    }

    fn text_rows(&mut self, ui: &mut Ui) {
        let row = |ui: &mut Ui, label: &str| {
            ui.label(t(label));
        };
        row(ui, "Text Font");
        let width = ui.available_width();
        self.font(ui, "properties-font", width);
        ui.end_row();
        let drawn = text::resolve(&self.own.font, false, false);
        if !drawn.family().eq_ignore_ascii_case(self.own.font.trim()) {
            ui.label("");
            ui.label(crate::lang::tf("Not on this system: drawn with {}", &[drawn.family()]));
            ui.end_row();
        }
        row(ui, "Text Size");
        self.size(ui);
        ui.end_row();
        row(ui, msg!("Text pen"));
        self.pen(ui);
        ui.end_row();
        if self.own.pen.or(self.element).is_none() {
            row(ui, "Color");
            crate::colour::srgb(ui, &mut self.own.color);
            ui.end_row();
        }
        row(ui, msg!("Text style"));
        ui.horizontal(|ui| self.style(ui));
        ui.end_row();
        row(ui, msg!("Alignment"));
        ui.horizontal(|ui| self.align(ui));
        ui.end_row();
        for (value, whole, range, label) in [
            (&mut self.own.line_spacing, LINE_PITCH, 0.5..=10.0, msg!("Leading")),
            (&mut self.own.width_factor, 1.0, 0.1..=10.0, msg!("Letter width")),
            (&mut self.own.tracking, 1.0, 0.1..=10.0, "Letter spacing"),
        ] {
            row(ui, label);
            named(ui.add(percent(value, whole, range)), t(label));
            ui.end_row();
        }
    }

    fn block_rows(&mut self, ui: &mut Ui) {
        ui.label(t(msg!("Anchor point")));
        self.anchor(ui);
        ui.end_row();
        ui.label(t(msg!("Wrap Text")));
        let r = ui.checkbox(&mut self.note.wrap, "").on_hover_text(t(msg!("Break the lines to fit the block's width")));
        r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, self.note.wrap, t(msg!("Wrap Text"))));
        ui.end_row();
        if self.note.wrap || self.note.alignment_width.is_some() {
            ui.label(t(msg!("Block width")));
            let mut width = self.done().alignment_width.unwrap_or_default();
            if named(ui.add(mm(&mut width, 0.5..=20000.0).speed(0.5)), t(msg!("Block width"))).changed() {
                self.note.alignment_width = Some(width);
            }
            ui.end_row();
        }
        ui.label(t(msg!("Rotation Angle")));
        let mut angle = self.note.angle;
        if named(ui.add(DragValue::new(&mut angle).speed(1.0).max_decimals(3).suffix("°")), t(msg!("Rotation Angle"))).changed() {
            self.note.angle = angle.rem_euclid(360.0);
        }
        ui.end_row();
        ui.label(t(msg!("Always readable")));
        let r =
            ui.checkbox(&mut self.note.readable, "").on_hover_text(t(msg!("Turned upside down, the text turns half round in its place")));
        r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, self.note.readable, t(msg!("Always readable"))));
        ui.end_row();
        ui.label(t("Opaque"));
        ui.horizontal(|ui| {
            let mut on = self.own.background.is_some();
            let r = ui.checkbox(&mut on, "").on_hover_text(t(msg!("Hide the drawing under the text")));
            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, on, t("Opaque")));
            if r.changed() {
                self.own.background = on.then_some(0);
            }
            if let Some(pen) = &mut self.own.background {
                pen_field_u8(
                    ui,
                    self.set,
                    t("Background pen"),
                    None,
                    pen,
                    &[Other { number: 0, label: msg!("Paper"), color: Some([255; 3]) }],
                );
            }
        });
        ui.end_row();
        ui.label(t("Frame"));
        ui.horizontal(|ui| {
            let r = ui.checkbox(&mut self.own.border, "");
            r.widget_info(|| WidgetInfo::selected(WidgetType::Checkbox, true, self.own.border, t("Frame")));
            if self.own.border {
                named(ui.add(mm(&mut self.own.border_offset, 0.0..=50.0)), t(msg!("Offset from the text")));
            }
        });
        ui.end_row();
        if self.own.border && self.own.pen.or(self.element).is_none() {
            ui.label(t("Line Weight"));
            weight_field(ui, &mut self.own.border_pen, t("Line Weight"), 110.0);
            ui.end_row();
        }
        if self.note.leader.is_some() {
            ui.label(t("Leader Type:"));
            ui.horizontal_wrapped(|ui| leader_type(ui, &mut self.note.leader_kind));
            ui.end_row();
        }
    }
}

/// What a setting made of note `was`, as `modify` takes it.
fn change(m: &Model, was: &Note, now: &Note) -> Map<String, Value> {
    let mut out = Map::new();
    let (a, b) = (m.note_lettering(was), m.note_lettering(now));
    let mut own = Map::new();
    for (key, was, now) in [
        ("font", json!(a.font), json!(b.font)),
        ("size", json!(a.size), json!(b.size)),
        ("bold", json!(a.bold), json!(b.bold)),
        ("italic", json!(a.italic), json!(b.italic)),
        ("underline", json!(a.underline), json!(b.underline)),
        ("strike", json!(a.strike), json!(b.strike)),
        ("width_factor", json!(a.width_factor), json!(b.width_factor)),
        ("tracking", json!(a.tracking), json!(b.tracking)),
        ("line_spacing", json!(a.line_spacing), json!(b.line_spacing)),
        ("color", json!(a.color), json!(b.color)),
        ("border", json!(a.border), json!(b.border)),
        ("border_offset", json!(a.border_offset), json!(b.border_offset)),
        ("border_pen", json!(a.border_pen), json!(b.border_pen)),
        ("border_size", json!(a.border_size), json!(b.border_size)),
        ("background", json!(a.background), json!(b.background)),
        ("pen", json!(a.pen), json!(b.pen)),
    ] {
        if was != now {
            own.insert(key.into(), now);
        }
    }
    if !own.is_empty() {
        out.insert("lettering".into(), Value::Object(own));
    }
    for (key, was, now) in [
        ("align", json!(was.align), json!(now.align)),
        ("alignment_width", json!(was.alignment_width), json!(now.alignment_width)),
        ("wrap", json!(was.wrap), json!(now.wrap)),
        ("anchor", json!(was.anchor), json!(now.anchor)),
        ("readable", json!(was.readable), json!(now.readable)),
        ("angle", json!(was.angle), json!(now.angle)),
        ("leader_kind", json!(was.leader_kind.name()), json!(now.leader_kind.name())),
    ] {
        if was != now {
            out.insert(key.into(), now);
        }
    }
    out
}

/// Settings of notes being changed, till the pointer or the keyboard lets go: whose, and as they are now.
pub(crate) type Draft = (Vec<Id>, Note);

impl BimApp {
    /// The notes Properties and the Info Box set: those selected; none, when the Text tool's next ones are.
    fn set_notes(&self) -> Option<Vec<Id>> {
        use crate::properties::Subject;
        match self.subject() {
            Subject::Element(id) if super::is_note(&self.session.model, id) => Some(vec![id]),
            Subject::Elements("text") => Some(self.palette_ids()),
            Subject::New("text") => Some(Vec::new()),
            _ => None,
        }
    }

    /// Notes' settings, by the rows `draw` shows of them; false when what is selected is no text.
    fn note_block(&mut self, ui: &mut Ui, draw: impl FnOnce(&mut Ui, &mut Block)) -> bool {
        let m = Arc::clone(&self.session.model);
        let writing = self.note_edit.is_some();
        let Some(ids) = (if writing { Some(Vec::new()) } else { self.set_notes() }) else { return false };
        let notes: Vec<&Note> = ids
            .iter()
            .filter_map(|id| match m.elements.get(*id) {
                Some(Element::Text(n)) => Some(n),
                _ => None,
            })
            .collect();
        let was = match (&self.note_edit, notes.first()) {
            (Some(e), _) => e.draft(),
            (None, Some(n)) => (*n).clone(),
            (None, None) => self.next_note(),
        };
        let start = match &self.note_draft {
            Some((of, n)) if !writing && *of == ids => n.clone(),
            _ => was.clone(),
        };
        let mut block = Block {
            m: &m,
            set: m.pens(self.layer_id()),
            own: m.note_lettering(&start).into_owned(),
            element: ids.first().and_then(|id| m.element_pen(*id)),
            others: notes.iter().skip(1).map(|n| ((*n).clone(), m.note_lettering(n).into_owned())).collect(),
            note: start,
        };
        draw(ui, &mut block);
        let now = block.done();
        if let Some(e) = &mut self.note_edit {
            if now != was {
                // The block stays where it is on the drawing, whichever point of it holds it.
                let at = render::note_anchored(&m, &was, now.anchor);
                e.note = Note { text: String::new(), runs: Vec::new(), at, ..now };
            }
            return true;
        }
        if ids.is_empty() {
            if now != was {
                self.note_look = Some(now);
            }
            return true;
        }
        // One step for a setting, however long the pointer drags it or the keyboard types it.
        let busy = ui.input(|i| i.pointer.any_down()) || ui.ctx().egui_wants_keyboard_input();
        let said = change(&m, &was, &now);
        if said.is_empty() {
            self.note_draft = None;
        } else if busy {
            self.note_draft = Some((ids, now));
        } else {
            self.note_draft = None;
            let mut p = said;
            p.insert("ids".into(), json!(ids));
            self.run("modify", Value::Object(p));
        }
        true
    }

    /// The settings of the notes selected, or of those the Text tool writes, in Properties.
    pub(crate) fn note_settings(&mut self, ui: &mut Ui) {
        for (group, block) in [(msg!("Text Style"), false), (msg!("Text Block Formatting"), true)] {
            let open = !self.collapsed.contains(group);
            if group_header(ui, t(group), open) && !self.collapsed.remove(group) {
                self.collapsed.insert(group);
            }
            if open {
                self.note_block(ui, |ui, b| {
                    grid(ui, ("note-settings", group), |ui| if block { b.block_rows(ui) } else { b.text_rows(ui) });
                });
            }
        }
    }

    /// The same in the Info Box: the font where other elements have their type, and what is set most often.
    pub(crate) fn note_strip(&mut self, ui: &mut Ui) -> bool {
        self.note_block(ui, |ui, b| {
            b.font(ui, "info-font", 160.0);
            b.size(ui);
            b.pen(ui);
            b.style(ui);
            b.align(ui);
        })
    }

    /// The Options Bar while a note is being written: its block, and Finish.
    pub(crate) fn note_options(&mut self, ui: &mut Ui) {
        self.note_block(ui, |ui, b| {
            ui.checkbox(&mut b.note.wrap, t(msg!("Wrap Text")));
            if b.note.wrap {
                let mut width = b.done().alignment_width.unwrap_or_default();
                if named(ui.add(mm(&mut width, 0.5..=20000.0).speed(0.5)), t(msg!("Block width"))).changed() {
                    b.note.alignment_width = Some(width);
                }
            }
            ui.checkbox(&mut b.note.readable, t(msg!("Always readable")));
            let mut opaque = b.own.background.is_some();
            if ui.checkbox(&mut opaque, t("Opaque")).changed() {
                b.own.background = opaque.then_some(0);
            }
            ui.checkbox(&mut b.own.border, t("Frame"));
            if b.note.leader.is_some() {
                leader_type(ui, &mut b.note.leader_kind);
            }
        });
    }

    /// The Text Formatting palette by the note being written, whose box on the screen is `block`, in view `view`. It stays where it is
    /// put.
    pub(super) fn format_palette(&mut self, ui: &Ui, block: Rect, view: Rect) {
        let m = Arc::clone(&self.session.model);
        let set = Arc::clone(m.pens(self.layer_id()));
        let Some(mut e) = self.note_edit.take() else { return };
        let id = UiId::new(("text-formatting", e.id, e.note.at.0.to_bits(), e.note.at.1.to_bits()));
        // Over the note and its ruler, or under it where there is no room over it, until it is moved by hand: as high as it was
        // last drawn, so it is put there once that is known, and again as what it shows changes it.
        let was = ui.ctx().memory(|mem| mem.area_rect(id));
        let mut area = egui::Area::new(id).order(egui::Order::Middle).movable(true).default_pos(block.left_bottom()).constrain_to(view);
        if let Some(was) = was
            && e.palette.is_none_or(|put| put.min.distance(was.min) < 1.0 && (put.size() - was.size()).length() > 1.0)
        {
            let over = block.top() - super::ruler::ROOM - 8.0 - was.height();
            let y = if over < view.top() + 4.0 { block.bottom() + 12.0 } else { over };
            let most = (view.max - was.size()).max(view.min);
            let at = pos2(block.left(), y).clamp(view.min, most);
            area = area.current_pos(at);
            e.palette = Some(Rect::from_min_size(at, was.size()));
        }
        let mut finish = false;
        area.show(ui.ctx(), |ui| {
            crate::style::card([false; 4]).inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                ui.set_width(394.0);
                ui.spacing_mut().interact_size.y = 22.0;
                ui.label(egui::RichText::new(t(msg!("Text Formatting"))).color(pal().muted).size(11.5));
                finish = e.palette(ui, &m, &set);
            });
        });
        self.note_edit = Some(e);
        if finish {
            self.finish_note();
        }
    }

    /// The note the Text tool writes next, as its settings are: a blank one of the project's usual text type until some are made.
    pub(crate) fn next_note(&self) -> Note {
        let type_name = self.note_type();
        match &self.note_look {
            Some(n) => Note { type_name, ..n.clone() },
            None => super::blank(type_name),
        }
    }

    pub(super) fn say_how_to_write(&mut self) {
        self.status =
            Status { text: t("Type the note: Shift+Enter breaks the line, Enter or a click outside it finishes.").into(), error: false };
    }
}
