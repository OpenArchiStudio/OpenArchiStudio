use super::*;
use egui::{Button, CollapsingHeader, Color32, Painter, Rect, Response, Shape, Stroke, Ui, WidgetInfo, WidgetType, Window, pos2, vec2};

const OPS: [Kind; 5] = [Kind::Subtract, Kind::SubtractUp, Kind::SubtractDown, Kind::Intersect, Kind::Union];

/// Original diagram of two intersecting solids, projected onto the front face.
/// The wireframe cutter remains visible when the resulting target is smaller.
pub(super) fn diagram(p: &Painter, rect: Rect, kind: Kind, operator: bool) {
    let c = rect.center();
    let size = rect.width().min(rect.height());
    let point = |x: f32, y: f32| c + vec2(x - 10., y - 10.) * (size / 20.);
    let outline = Stroke::new(1., Color32::from_rgb(50, 94, 132));
    let target = Color32::from_rgb(112, 194, 235);
    let cutter = Color32::from_rgb(238, 158, 72);
    let face = |x, y, w, h, color| p.rect_filled(Rect::from_min_size(point(x, y), vec2(w, h) * size / 20.), 0., color);
    if kind == Kind::Intersect {
        face(9., 7., 5., 6., target);
    } else {
        face(1., 3., 8., 14., target);
        if kind != Kind::SubtractUp {
            face(9., 3., 5., 4., target);
        }
        if kind != Kind::SubtractDown {
            face(9., 13., 5., 4., target);
        }
        if kind == Kind::Union {
            face(9., 7., 9., 6., target);
        }
    }
    let ring = |x, y, w, h, stroke| {
        p.add(Shape::closed_line(vec![point(x, y), point(x + w, y), point(x + w, y + h), point(x, y + h)], stroke));
    };
    ring(1., 3., 13., 14., outline);
    if operator {
        face(9., 7., 9., 6., cutter);
    }
    ring(9., 7., 9., 6., Stroke::new(1., Color32::from_rgb(160, 84, 21)));
    if matches!(kind, Kind::SubtractUp | Kind::SubtractDown) {
        let (y, end) = if kind == Kind::SubtractUp { (6., 1.) } else { (14., 19.) };
        p.arrow(point(16., y), point(16., end) - point(16., y), outline);
    }
}

fn recall(ui: &mut Ui, label: &'static str, enabled: bool, operator: bool) -> Response {
    let r = ui.add_enabled(enabled, Button::new("").min_size(vec2(34., 25.)));
    r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, enabled, t(label)));
    let p = ui.painter_at(r.rect);
    diagram(&p, r.rect.shrink(2.), Kind::Subtract, operator);
    let at = r.rect.right_bottom() - vec2(5., 3.);
    p.arrow(at, vec2(-7., -7.), Stroke::new(1.5, ui.visuals().text_color()));
    r.on_hover_text(t(label))
}

fn button(ui: &mut Ui, label: &'static str, enabled: bool) -> bool {
    ui.add_enabled(enabled, Button::new(t(label)).min_size(vec2(ui.available_width(), 25.))).clicked()
}

fn row(ui: &mut Ui, app: &mut BimApp, targets: bool, eligible: &[Id], stored: &[Id]) -> bool {
    let (get, pick) = if targets {
        (msg!("Get Target Elements"), msg!("Select stored targets"))
    } else {
        (msg!("Get Operator Elements"), msg!("Select stored operators"))
    };
    ui.horizontal(|ui| {
        let w = (ui.available_width() - 112.).max(156.);
        let get = ui.add_enabled(!eligible.is_empty(), Button::new(t(get)).min_size(vec2(w, 25.)));
        ui.add_sized([48., 25.], egui::Label::new(egui::RichText::new(stored.len().to_string()).strong()));
        if recall(ui, pick, !stored.is_empty(), !targets).clicked() {
            select(app, stored.to_vec(), false);
        }
        get.clicked()
    })
    .inner
}

impl Palette {
    fn new_operation(&mut self, app: &mut BimApp, ui: &mut Ui) {
        let m = Arc::clone(&app.session.model);
        let picked = candidates(app);
        let mut targets = remembered(&m, &self.targets);
        let mut operators = remembered(&m, &self.operators);
        if row(ui, app, true, &picked, &targets) {
            self.store(&m, &picked, true);
            targets.clone_from(&picked);
        }
        if row(ui, app, false, &picked, &operators) {
            self.store(&m, &picked, false);
            operators.clone_from(&picked);
        }
        if stories(&m, &targets).len() > 1 {
            ui.colored_label(crate::pal().error, t(msg!("Targets are on different stories.")));
        }
        if picked.len() < app.selection.len() {
            ui.weak(t(msg!("Only solid elements can be stored.")));
        }
        ui.separator();
        ui.label(t(msg!("Choose operation")));
        ui.horizontal(|ui| {
            let (r, _) = ui.allocate_exact_size(vec2(28., 28.), egui::Sense::hover());
            diagram(ui.painter(), r, self.operation, false);
            crate::dropdown::field(ui, "solid-operation").selected_text(t(name(self.operation))).show_ui(ui, |ui| {
                for op in OPS {
                    ui.horizontal(|ui| {
                        let (r, _) = ui.allocate_exact_size(vec2(22., 22.), egui::Sense::hover());
                        diagram(ui.painter(), r, op, false);
                        ui.selectable_value(&mut self.operation, op, t(name(op)));
                    });
                }
            });
        });
        ui.separator();
        ui.label(t(msg!("New surfaces of target")));
        for s in [Surface::Operator, Surface::Target] {
            ui.radio_value(&mut self.surface, s, t(surface_name(s)));
        }
        ui.separator();
        let problem = if targets.len() != self.targets.len() || operators.len() != self.operators.len() {
            Some(msg!("Stored elements are missing. Get the affected selection again."))
        } else if targets.iter().any(|&id| !unlocked(app, id)) {
            Some(msg!("A target is locked or pinned."))
        } else {
            let ids: BTreeSet<_> = targets.iter().copied().collect();
            operators.iter().any(|id| ids.contains(id)).then_some(msg!("An element cannot be both a target and an operator."))
        };
        if let Some(reason) = problem {
            ui.colored_label(crate::pal().error, t(reason));
        }
        if button(ui, msg!("Execute"), problem.is_none() && !targets.is_empty() && !operators.is_empty()) {
            self.execute(
                app,
                json!({"action":"apply","targets":targets,"operators":operators,"operation":self.operation,"surface":self.surface}),
            );
        }
    }

    fn maintain(&mut self, app: &mut BimApp, ui: &mut Ui, links: &[Link]) {
        let r = Related::of(app, links);
        let mut cutters = r.operators.clone();
        cutters.extend(&r.add_operators);
        if cutters.is_empty() && app.selection.is_empty() {
            let stored: BTreeSet<_> = remembered(&app.session.model, &self.operators).into_iter().collect();
            cutters.extend(links.iter().map(|link| link.operator).filter(|id| stored.contains(id)));
        }
        let hidden = app.temporary().map(|temp| &temp.operators);
        let can_hide = cutters.iter().any(|id| hidden.is_none_or(|h| !h.contains(id)));
        let can_show = hidden.is_some_and(|h| !h.is_empty());
        ui.horizontal(|ui| {
            if ui.add_enabled(can_hide, Button::new(t(msg!("Hide operators")))).clicked() {
                app.temporary.entry(app.sheet).or_default().operators.extend(&cutters);
                app.selection.retain(|id| !cutters.contains(id));
            }
            if ui.add_enabled(can_show, Button::new(t(msg!("Show operators")))).clicked()
                && let Some(temp) = app.temporary.get_mut(&app.sheet)
            {
                temp.operators.clear();
            }
        });
        ui.separator();
        ui.label(t(msg!("Add to selection")));
        if button(ui, msg!("Targets of selected elements"), !r.add_targets.is_empty()) {
            select(app, r.add_targets.into_iter().collect(), true);
        }
        if button(ui, msg!("Operators of selected elements"), !r.add_operators.is_empty()) {
            select(app, r.add_operators.into_iter().collect(), true);
        }
        ui.separator();
        ui.label(t(msg!("Cancel operations of selected elements with")));
        if button(ui, msg!("All targets"), r.remove_targets) {
            self.execute(app, json!({"action":"remove","operators": r.operators}));
        }
        if button(ui, msg!("All operators"), r.remove_operators) {
            self.execute(app, json!({"action":"remove","targets": r.targets}));
        }
        if button(ui, msg!("Other selected elements"), r.remove_internal) {
            self.execute(app, json!({"action":"remove","targets":r.targets,"operators":r.operators}));
        }
    }

    pub(super) fn show(&mut self, app: &mut BimApp, ctx: &Context, links: &[Link]) -> bool {
        let mut open = true;
        let width = if t(msg!("Solid Element Operations")).chars().count() > 25 { 426. } else { 360. };
        Window::new(t(msg!("Solid Element Operations")))
            .id(egui::Id::new("solid-operations"))
            .default_pos(pos2(335., 115.))
            .default_height(590.)
            .open(&mut open)
            .fade_in(false)
            .collapsible(false)
            .resizable(false)
            .vscroll(true)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 5.;
                ui.add_enabled_ui(app.solid_view(), |ui| {
                    CollapsingHeader::new(t(msg!("New operation"))).default_open(true).show(ui, |ui| {
                        self.new_operation(app, ui);
                    });
                    ui.separator();
                    CollapsingHeader::new(t(msg!("Maintain operations"))).default_open(true).show(ui, |ui| {
                        self.maintain(app, ui, links);
                    });
                });
                if !self.message.is_empty() {
                    ui.colored_label(crate::pal().error, &self.message);
                }
            });
        open
    }
}
