//! Scalable diagrams for the combinations dialog. Coordinates on a 128 × 64 drafting sheet.
use super::*;
use crate::lang::tc;
use egui::{Color32, Pos2, Rect, Stroke, Ui, vec2};
use openarchistudio_core::model_options::{Aperture, BeamLines, PartDetail, Showing, SlabEdges};

type Point = [f32; 2];
struct Sketch<'a> {
    painter: &'a egui::Painter,
    origin: Pos2,
    scale: f32,
    ink: Color32,
    guide: Color32,
    fill: Color32,
    paper: Color32,
}

impl Sketch<'_> {
    fn p(&self, [x, y]: Point) -> Pos2 {
        self.origin + vec2(x, y) * self.scale
    }
    fn path(&self, points: &[Point], color: Color32) {
        self.painter.add(egui::Shape::line(points.iter().map(|&p| self.p(p)).collect(), Stroke::new(1.15, color)));
    }
    fn line(&self, a: Point, b: Point) {
        self.path(&[a, b], self.ink);
    }
    fn rect(&self, a: Point, b: Point, c: Color32) {
        self.painter.rect(Rect::from_two_pos(self.p(a), self.p(b)), 0., c, Stroke::new(1., self.ink), egui::StrokeKind::Inside);
    }
    fn dashed(&self, a: Point, b: Point) {
        self.painter.extend(egui::Shape::dashed_line(&[self.p(a), self.p(b)], Stroke::new(1., self.guide), 4., 2.));
    }
    fn marker(&self, x: f32, y: f32) {
        self.path(&[[x, 27.], [x, y - 5.]], self.guide);
        self.painter.circle(self.p([x, y]), self.scale * 5., self.paper, Stroke::new(1.2, self.guide));
        self.path(&[[x - 3., y], [x + 3., y]], self.guide);
    }
    fn aperture(&self, kind: Opening, a: Aperture) {
        let door = kind == Opening::Door;
        if kind == Opening::Skylight {
            for i in 0..10 {
                let y = 5. + i as f32 * 5.;
                self.path(&[[12., y], [79., y]], self.fill);
            }
            self.path(&[[96., 6.], [116., 56.]], self.ink);
            self.line([100., 6.], [120., 56.]);
            if a.showing != Showing::Hidden {
                self.rect([29., 10.], [62., 45.], self.paper);
                self.rect([100., 16.], [115., 43.], self.paper);
                if a.showing == Showing::Full {
                    self.rect([32., 13.], [59., 42.], self.paper);
                    self.path(&[[32., 27.], [45., 14.], [58., 27.], [45., 41.], [32., 27.]], self.guide);
                    self.line([103., 15.], [114., 43.]);
                    if a.markers {
                        self.marker(45., 54.)
                    }
                }
            }
            return;
        }
        let y = if door { 35. } else { 25. };
        if a.showing == Showing::Hidden {
            self.rect([6., y], [90., y + 10.], self.fill);
            self.rect([103., 4.], [114., 58.], self.fill);
            return;
        }
        for (x0, x1) in [(6., 31.), (64., 90.)] {
            self.rect([x0, y], [x1, y + 10.], self.fill);
        }
        let bottom = if door { 58. } else { 42. };
        self.rect([103., 4.], [114., 14.], self.fill);
        if !door {
            self.rect([103., bottom], [114., 58.], self.fill);
        }
        self.line([97., 58.], [121., 58.]);
        if a.showing == Showing::Full {
            self.rect([31., y], [34., y + 10.], self.paper);
            self.rect([61., y], [64., y + 10.], self.paper);
            self.rect([106., 14.], [110., bottom], self.paper);
            if door {
                self.rect([32., y - 28.], [35., y + 1.], self.paper);
                let arc: Vec<_> = (0..=20)
                    .map(|i| {
                        let angle = std::f32::consts::FRAC_PI_2 * (i as f32 / 20.);
                        [34. + 27. * angle.cos(), y - 27. * angle.sin()]
                    })
                    .collect();
                self.path(&arc, self.ink);
                self.line([35., y - 24.], [39., y - 24.]);
            } else {
                self.rect([34., y + 3.], [61., y + 7.], self.paper);
                self.line([47., y + 2.], [47., y + 8.]);
                self.path(&[[35., y + 5.], [46., y + 5.]], self.guide);
                self.line([101., bottom], [116., bottom]);
            }
            if a.markers {
                self.marker(47., 55.)
            }
        } else if a.outline {
            for h in [y, y + 10.] {
                self.line([31., h], [64., h]);
            }
        }
    }
}

fn preview(ui: &mut Ui, height: f32, paint: impl FnOnce(&Sketch<'_>)) {
    let w = ui.available_width().max(20.);
    let (r, _) = ui.allocate_exact_size(vec2(w, height), egui::Sense::hover());
    if !ui.is_rect_visible(r) {
        return;
    }
    let pal = crate::pal();
    let paper = ui.visuals().extreme_bg_color;
    let painter = ui.painter_at(r);
    painter.rect(r, 0., paper, Stroke::new(1., pal.border), egui::StrokeKind::Inside);
    let scale = ((r.width() - 4.) / 128.).min((r.height() - 4.) / 64.).max(0.1);
    let origin = r.center() - vec2(64., 32.) * scale;
    let guide = if ui.visuals().dark_mode { Color32::from_rgb(112, 191, 255) } else { controls::blue(ui) };
    paint(&Sketch { painter: &painter, origin, scale, ink: pal.text, guide, fill: pal.border.gamma_multiply(0.65), paper });
}

#[derive(Clone, Copy, PartialEq)]
enum Opening {
    Door,
    Window,
    Skylight,
}
fn aperture(ui: &mut Ui, title: &str, kind: Opening, a: &mut Aperture) {
    ui.push_id(title, |ui| {
        ui.strong(title);
        preview(ui, 76., |p| p.aperture(kind, *a));
        let full = match kind {
            Opening::Door => msg!("Show full doors"),
            Opening::Window => msg!("Show full windows"),
            Opening::Skylight => msg!("Show full skylights"),
        };
        choice(
            ui,
            &mut a.showing,
            &[(Showing::Full, full), (Showing::Opening, msg!("Show opening only")), (Showing::Hidden, msg!("Hide on floor plans"))],
        );
        match a.showing {
            Showing::Full => {
                ui.checkbox(&mut a.markers, t(msg!("With markers")));
            }
            Showing::Opening if kind != Opening::Skylight => {
                ui.checkbox(&mut a.outline, t(msg!("With contours")));
            }
            _ => {}
        }
    });
}

fn choice<T: Copy + PartialEq>(ui: &mut Ui, value: &mut T, choices: &[(T, &str)]) {
    let label = choices.iter().find(|(k, _)| k == value).map_or("", |(_, s)| *s);
    let id = ui.next_auto_id();
    crate::dropdown::field(ui, id)
        .selected_text(t(label))
        .show_ui(ui, |ui| {
            for &(k, name) in choices {
                ui.selectable_value(value, k, t(name));
            }
        })
        .response
        .on_hover_text(t(label));
}

pub(super) fn construction(ui: &mut Ui, c: &mut openarchistudio_core::model_options::Construction) {
    let n = if ui.available_width() >= 550. { 4 } else { 2 };
    let mut index = 0;
    while index < 8 {
        if index > 0 {
            ui.separator();
        }
        ui.columns(n, |columns| {
            for ui in columns {
                let k = index;
                index += 1;
                ui.push_id(k, |ui| {
                    ui.spacing_mut().item_spacing.y = 3.;
                    ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Truncate);
                    match k {
                        0 => {
                            ui.strong(tc("category-plural", "Columns"));
                            preview(ui, 47., |p| {
                                for (x, y) in [(31., 31.), (95., 31.)] {
                                    if x < 50. {
                                        p.rect([x - 15., y - 15.], [x + 15., y + 15.], p.fill);
                                    } else {
                                        p.painter.circle(p.p([x, y]), p.scale * 16., p.fill, Stroke::new(1.1, p.ink));
                                    }
                                    if c.column_axes {
                                        p.dashed([x - 26., y], [x + 26., y]);
                                        p.dashed([x, 4.], [x, 58.]);
                                    }
                                    if c.column_hidden_under_slabs {
                                        p.dashed([x - 12., y + 12.], [x + 12., y - 12.]);
                                    }
                                }
                            });
                            ui.checkbox(&mut c.column_axes, t(msg!("With axes")));
                            under_slabs(ui, &mut c.column_hidden_under_slabs);
                        }
                        1 => {
                            ui.strong(tc("category-plural", "Beams"));
                            preview(ui, 47., |p| {
                                if c.beam_lines != BeamLines::Axes {
                                    if c.beam_hidden_under_slabs {
                                        for y in [18., 46.] {
                                            p.dashed([10., y], [118., y]);
                                        }
                                    } else {
                                        p.rect([10., 18.], [118., 46.], p.paper);
                                    }
                                }
                                if c.beam_lines != BeamLines::Outlines {
                                    p.dashed([3., 32.], [125., 32.]);
                                }
                            });
                            choice(
                                ui,
                                &mut c.beam_lines,
                                &[
                                    (BeamLines::Both, msg!("Outlines and axes")),
                                    (BeamLines::Axes, msg!("Axes only")),
                                    (BeamLines::Outlines, msg!("Outlines only")),
                                ],
                            );
                            under_slabs(ui, &mut c.beam_hidden_under_slabs);
                        }
                        2 => {
                            ui.strong(t(msg!("Slabs")));
                            preview(ui, 47., |p| {
                                p.path(
                                    &[
                                        [8., 6.],
                                        [65., 6.],
                                        [65., 14.],
                                        [119., 14.],
                                        [119., 58.],
                                        [65., 58.],
                                        [65., 50.],
                                        [8., 50.],
                                        [8., 6.],
                                    ],
                                    p.ink,
                                );
                                let (a, b) = ([65., 14.], [65., 50.]);
                                match c.slab_edges {
                                    SlabEdges::Show => p.line(a, b),
                                    SlabEdges::Dashed => p.dashed(a, b),
                                    SlabEdges::Hidden => (),
                                }
                            });
                            choice(
                                ui,
                                &mut c.slab_edges,
                                &[
                                    (SlabEdges::Show, msg!("Show adjoining edges")),
                                    (SlabEdges::Hidden, msg!("Hide adjoining edges")),
                                    (SlabEdges::Dashed, msg!("Use hidden lines")),
                                ],
                            );
                        }
                        3 => {
                            ui.strong(t(msg!("Zones")));
                            preview(ui, 47., |p| {
                                p.rect([18., 4.], [110., 60.], p.fill);
                                p.rect([22., 8.], [106., 56.], p.paper);
                                if c.zone_stamps {
                                    p.rect([41., 14.], [87., 50.], p.paper);
                                    p.line([41., 31.], [87., 31.]);
                                    p.painter.text(
                                        p.p([64., 22.]),
                                        egui::Align2::CENTER_CENTER,
                                        "01",
                                        egui::FontId::proportional(10.),
                                        p.guide,
                                    );
                                    p.path(&[[49., 39.], [78., 39.]], p.ink);
                                    p.path(&[[55., 44.], [72., 44.]], p.ink);
                                }
                            });
                            ui.checkbox(&mut c.zone_stamps, t(msg!("Show zone stamps"))).on_hover_text(t(msg!("Show zone stamps")));
                        }
                        4 => aperture(ui, tc("category-plural", "Doors"), Opening::Door, &mut c.doors),
                        5 => aperture(ui, tc("category-plural", "Windows"), Opening::Window, &mut c.windows),
                        6 => aperture(ui, t(msg!("Skylights")), Opening::Skylight, &mut c.skylights),
                        _ => {
                            ui.strong(tc("model-view", "Openings"));
                            preview(ui, 76., |p| {
                                p.rect([12., 8.], [114., 54.], p.fill);
                                if c.openings != Showing::Hidden {
                                    p.rect([35., 16.], [91., 46.], p.paper);
                                    if c.openings == Showing::Full {
                                        for x in [36., 90.] {
                                            p.painter.add(egui::Shape::convex_polygon(
                                                vec![p.p([x, 18.]), p.p([63., 31.]), p.p([x, 44.])],
                                                p.ink,
                                                Stroke::NONE,
                                            ));
                                        }
                                    }
                                    if c.opening_axes {
                                        p.dashed([63., 4.], [63., 59.]);
                                        p.dashed([21., 31.], [105., 31.]);
                                    }
                                }
                            });
                            choice(
                                ui,
                                &mut c.openings,
                                &[
                                    (Showing::Full, msg!("With symbols")),
                                    (Showing::Opening, msg!("Openings only")),
                                    (Showing::Hidden, "Hide"),
                                ],
                            );
                            ui.add_enabled_ui(c.openings != Showing::Hidden, |ui| {
                                ui.checkbox(&mut c.opening_axes, t(msg!("With axes")));
                            });
                        }
                    }
                });
            }
        });
    }
}
fn under_slabs(ui: &mut Ui, on: &mut bool) {
    let label = t(msg!("Hidden lines under slabs"));
    ui.scope(|ui| {
        ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
        ui.checkbox(on, label).on_hover_text(label);
    });
}

fn detail_text(value: PartDetail) -> &'static str {
    match value {
        PartDetail::Full => msg!("Full detail"),
        PartDetail::Simplified => msg!("Simplified"),
        PartDetail::Schematic => msg!("Schematic"),
        PartDetail::Axis => msg!("Axes only"),
        PartDetail::Hidden => "Hide",
    }
}

fn detail_button(ui: &mut Ui, current: &mut PartDetail, value: PartDetail, panel: bool) {
    let (r, response) = ui.allocate_exact_size(vec2(32., 26.), egui::Sense::click());
    if response.clicked() {
        *current = value;
    }
    let active = *current == value;
    let title = t(detail_text(value));
    response.widget_info(|| egui::WidgetInfo::selected(egui::WidgetType::Button, ui.is_enabled(), active, title));
    let ink = crate::pal().text;
    let p = ui.painter();
    if active || response.hovered() {
        p.rect(r, 2., controls::selected(ui), Stroke::new(1., controls::blue(ui)), egui::StrokeKind::Inside);
    }
    let w = if panel { 8. } else { 3. };
    let center = r.center();
    let at = |x, y| center + vec2(x, y);
    let line = Stroke::new(1., ink);
    match value {
        PartDetail::Hidden => {
            p.line_segment([at(-7., -7.), at(7., 7.)], line);
            p.line_segment([at(-7., 7.), at(7., -7.)], line);
        }
        PartDetail::Schematic => {
            p.line_segment([at(0., -9.), at(0., 9.)], line);
            if panel {
                p.line_segment([at(-8., 0.), at(8., 0.)], line);
            }
        }
        PartDetail::Axis => {
            for (a, b) in [(-10., -4.), (-1., 1.), (4., 10.)] {
                p.line_segment([at(0., a), at(0., b)], line);
            }
        }
        _ => {
            p.rect(Rect::from_two_pos(at(-w, -8.), at(w, 8.)), 0., Color32::TRANSPARENT, line, egui::StrokeKind::Inside);
            if value == PartDetail::Full {
                p.line_segment([at(-w, -8.), at(2. - w, -10.)], line);
                p.line_segment([at(2. - w, -10.), at(w + 2., -10.)], line);
                p.line_segment([at(w + 2., -10.), at(w + 2., 6.)], line);
                p.line_segment([at(w + 2., 6.), at(w, 8.)], line);
                p.line_segment([at(-w + 1., 6.), at(w - 1., -6.)], line);
            }
        }
    }
    response.on_hover_text(title);
}

pub(super) fn parts(ui: &mut Ui, parts: &mut openarchistudio_core::model_options::Parts) {
    use PartDetail::*;
    section(ui, msg!("Curtain wall options"), false, |ui| {
        ui.columns(2, |cols| {
            let c = &mut parts.curtain;
            let ui = &mut cols[0];
            ui.strong(t(msg!("Curtain wall components")));
            for (panel, name, value) in [(false, msg!("Frames"), &mut c.frames), (true, msg!("Panels"), &mut c.panels)] {
                ui.push_id(name, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        let mut on = *value != Hidden;
                        if ui.checkbox(&mut on, t(name)).changed() {
                            *value = if on { Full } else { Hidden };
                        }
                        for option in [Full, Simplified, Schematic, Axis, Hidden] {
                            if option == Axis && panel {
                                continue;
                            }
                            detail_button(ui, value, option, panel);
                        }
                    });
                });
            }
            preview(&mut cols[1], 101., |p| {
                if c.panels != Hidden {
                    for i in 0..3 {
                        let x = 12. + 34. * i as f32;
                        p.rect([x, 9.], [x + 34., 54.], if c.panels == Full { p.guide.gamma_multiply(0.13) } else { p.paper });
                        if c.panels == Full {
                            p.path(&[[x + 11., 26.], [x + 20., 15.]], p.guide);
                            p.path(&[[x + 12., 29.], [x + 16., 24.]], p.guide);
                        }
                    }
                }
                if c.frames == Axis {
                    for x in [12., 46., 80., 114.] {
                        p.path(&[[x, 7.], [x, 56.]], p.guide);
                    }
                    for y in [9., 35., 54.] {
                        p.path(&[[10., y], [116., y]], p.guide);
                    }
                } else if c.frames != Hidden {
                    let w = if c.frames == Full { 2. } else { 0.8 };
                    for x in [12., 46., 80., 114.] {
                        p.rect([x - w, 7.], [x + w, 56.], p.fill);
                    }
                    for y in [9., 54.] {
                        p.rect([10., y - w], [116., y + w], p.fill);
                    }
                    if c.frames != Schematic {
                        p.rect([10., 35. - w], [116., 35. + w], p.fill);
                    }
                }
            });
        });
    });
    section(ui, msg!("Stair options"), false, |ui| {
        let s = &mut parts.stair;
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong(t(msg!("3D and sections/elevations")));
            ui.horizontal_wrapped(|ui| {
                ui.radio_value(&mut s.schematic, false, t(msg!("Full detail")));
                ui.radio_value(&mut s.schematic, true, t(msg!("Schematic")));
            });
            ui.checkbox(&mut s.headroom, t(msg!("Headroom")));
            preview(ui, 106., |p| {
                let mut stair = vec![[18., 51.]];
                for i in 0..5 {
                    let x = 18. + i as f32 * 12.;
                    let y = 51. - i as f32 * 7.;
                    stair.extend([[x, y - 7.], [x + 12., y - 7.]]);
                    p.line([x, y - 7.], [x + 21., y - 16.]);
                    p.line([x + 21., y - 16.], [x + 33., y - 16.]);
                    if i == 4 {
                        p.line([x + 12., y - 7.], [x + 33., y - 16.]);
                    }
                }
                if !s.schematic {
                    stair.extend([[78., 23.], [18., 58.], [18., 51.]]);
                }
                p.path(&stair, p.ink);
                if s.headroom {
                    p.dashed([12., 38.], [72., 3.]);
                }
            });
            let ui = &mut cols[1];
            ui.strong(t(msg!("Stair symbol")));
            choice(ui, &mut s.ceiling, &[(false, msg!("Floor plan")), (true, msg!("Reflected ceiling plan"))]);
            let (supports, members, path) = if s.ceiling {
                (&mut s.reflected_supports, &mut s.reflected_support_symbols, &mut s.reflected_path)
            } else {
                (&mut s.supports, &mut s.support_symbols, &mut s.path)
            };
            for (name, on) in [
                (msg!("Flights"), &mut s.runs),
                (msg!("Risers"), &mut s.risers),
                (msg!("Landings"), &mut s.landings),
                (msg!("Finishes"), &mut s.finishes),
                (msg!("Walking line"), path),
                (msg!("Break mark"), &mut s.cut_mark),
            ] {
                ui.checkbox(on, t(name));
            }
            if !s.ceiling {
                ui.checkbox(&mut s.numbers, t(msg!("Numbering")));
                ui.checkbox(&mut s.direction_text, format!("{} / {}", t(msg!("UP")), t(msg!("DN"))));
            }
            ui.checkbox(supports, t(msg!("Supports")));
            ui.add_enabled_ui(*supports, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.checkbox(&mut members.carriage, t(msg!("Carriage")));
                    ui.checkbox(&mut members.stringers, t(msg!("Stringers")));
                });
            });
        });
    });
    section(ui, msg!("Railing options"), false, |ui| {
        let s = &mut parts.railing;
        ui.columns(2, |cols| {
            let ui = &mut cols[0];
            ui.strong(t(msg!("3D and sections/elevations")));
            for v in [Full, Simplified, Schematic] {
                ui.radio_value(&mut s.detail, v, t(detail_text(v)));
            }
            preview(ui, 88., |p| {
                if s.detail == Schematic {
                    p.rect([12., 10.], [116., 57.], p.guide.gamma_multiply(0.10));
                    return;
                }
                for x in [13., 65.] {
                    p.rect([x, 20.], [x + 49., 49.], p.guide.gamma_multiply(0.10));
                }
                for x in [12., 64., 116.] {
                    p.rect([x - 1.6, 14.], [x + 1.6, 57.], p.fill);
                }
                if s.detail == Full {
                    for i in 1..12 {
                        let x = 12. + i as f32 * 104. / 12.;
                        p.line([x, 16.], [x, 50.]);
                    }
                }
                p.rect([8., 9.], [120., 14.], p.fill);
                p.line([12., 50.], [116., 50.]);
            });
            let ui = &mut cols[1];
            ui.strong(t(msg!("Railing symbol")));
            for (name, on) in [
                (msg!("Posts"), &mut s.posts),
                (msg!("Top rail"), &mut s.top_rail),
                (msg!("Handrail"), &mut s.handrails),
                (msg!("Intermediate rail"), &mut s.rails),
                (msg!("Inner posts"), &mut s.inner_posts),
                (msg!("Balusters"), &mut s.balusters),
                (msg!("Panels"), &mut s.panels),
            ] {
                ui.checkbox(on, t(name));
            }
            preview(ui, 64., |p| {
                if s.panels {
                    for x in [13., 65.] {
                        p.rect([x, 24.], [x + 49., 30.], p.guide.gamma_multiply(0.12));
                    }
                }
                if s.balusters {
                    for i in [1, 2, 3, 5, 6, 7] {
                        let x = 12. + i as f32 * 13.;
                        p.rect([x - 1., 25.], [x + 1., 29.], p.fill);
                    }
                }
                for (on, x) in [(s.posts, 12.), (s.inner_posts, 64.), (s.posts, 116.)] {
                    if on {
                        p.rect([x - 3., 22.], [x + 3., 32.], p.fill);
                    }
                }
                for (on, y) in [(s.top_rail, 19.), (s.rails, 34.), (s.handrails, 42.)] {
                    if on {
                        p.line([9., y], [119., y]);
                    }
                }
            });
        });
    });
}
