//! The action panel, Archicad's pet palette, in every view a contour shows in: a plan, a section or an elevation, a sheet, a 3D
//! document and the 3D view. It comes up where the pointer rests by a node or an edge; a click there, or on one of its icons, begins
//! an edit, which follows the pointer with no button held; the icons change what the edit does; the next click, or a typed number and
//! Enter, ends it. What an edit makes is the core's (`openarchistudio_core::contour`); how a view shows it is its [`Board`]'s; what is
//! under the pointer in space is `orbit/contours.rs`'s.
use super::*;
use openarchistudio_core::contour::{Action, Contour, Edit, Edited, Kind, Part, Tier};
use openarchistudio_core::view3d::Camera;
use openarchistudio_core::walls::Plane;
use openarchistudio_i18n::msg;

mod palette;
use palette::{Gesture, Method, Operation};

/// How near a node and an edge is the pointer's, pixels.
pub(crate) const NODE: f64 = 8.0;
pub(crate) const EDGE: f64 = 7.0;
/// How long the pointer rests by a part of what is selected, or of what is not, before the panel comes up, seconds.
const REST: f64 = 0.15;
const REST_BESIDE: f64 = 0.6;
/// How long the pointer is away before the panel goes, seconds, and how near the panel it isn't away, pixels.
const LEAVE: f64 = 0.4;
const BESIDE: f32 = 26.0;
/// How far an edit's pointer gets from the panel before the panel comes along, pixels: nearer, it stands still to be reached.
const TETHER: f32 = 110.0;
/// A second click this near the first, with nothing between, is no edit but a double click, pixels.
const STILL: f32 = 4.0;
/// The most elements selected whose contours are looked at.
const MOST: usize = 32;

/// A view on the screen, and how it shows the points a contour is kept by.
#[derive(Clone)]
pub(crate) struct Board {
    /// The view; 0 for the 3D view no element keeps.
    pub(crate) key: Id,
    pub(crate) rect: Rect,
    pub(crate) shows: Shows,
}

#[derive(Clone)]
pub(crate) enum Shows {
    /// A plan of a level.
    Plan { view: View, level: Id },
    /// A section, an elevation, a detail, a sheet or a 3D document: what is drawn in that view alone, in its own terms. A point that
    /// nothing there holds is rounded to `step`, mm.
    Drawing { view: View, step: f64 },
    /// The model in space, a point of the screen `ppp` pixels.
    Space { cam: Camera, ppp: f32 },
}

impl Board {
    fn in_space(&self) -> bool {
        matches!(self.shows, Shows::Space { .. })
    }

    /// Whether the view has element `id`'s contour: what is drawn in one view is edited there alone, and all else in a plan or in space.
    pub(super) fn has(&self, m: &Model, id: Id) -> bool {
        let own = match m.elements.get(id) {
            Some(Element::DetailLine(l)) => Some(l.view),
            Some(Element::FilledRegion(r)) => Some(r.view),
            Some(Element::Text(n)) => Some(n.view),
            Some(_) => None,
            None => return false,
        };
        match (own, &self.shows) {
            (Some(view), Shows::Plan { level, .. }) => m.plan_level(view) == Some(*level),
            (Some(view), Shows::Drawing { .. }) => m.same(view, self.key),
            (None, Shows::Drawing { .. }) | (Some(_), Shows::Space { .. }) => false,
            (None, _) => true,
        }
    }

    /// Where a point in space shows on the screen.
    pub(crate) fn above(&self, q: [f64; 3]) -> Pos2 {
        match &self.shows {
            Shows::Plan { view, .. } | Shows::Drawing { view, .. } => pos(self.rect.min, view.px(P2(q[0], q[1]))),
            Shows::Space { cam, ppp } => {
                let (x, y, _) = cam.project(q);
                self.rect.min + vec2(x as f32 / ppp, y as f32 / ppp)
            }
        }
    }

    /// Where a spot's point `q` shows on the screen.
    fn at(&self, spot: &Spot, q: P2) -> Pos2 {
        self.above([q.0, q.1, spot.tier.map_or(0.0, |(_, plane)| plane.at(q))])
    }

    /// A line through `points`, drawn.
    fn trace(&self, p: &Painter, points: impl Iterator<Item = [f64; 3]>, stroke: Stroke) {
        let points: Vec<[f64; 3]> = points.collect();
        match &self.shows {
            Shows::Space { cam, .. } => {
                for ends in points.windows(2) {
                    if let &[a, b] = ends
                        && let Some(ends) = cam.in_front(a, b)
                    {
                        p.line_segment(ends.map(|q| self.above(q)), stroke);
                    }
                }
            }
            _ => {
                p.add(Shape::line(points.into_iter().map(|q| self.above(q)).collect(), stroke));
            }
        }
    }
}

/// A node or an edge of an element, in a view.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spot {
    pub(crate) id: Id,
    pub(crate) part: Part,
    /// The place taken on what the view shows: beside the part's own point, on a wall's face or corner.
    pub(crate) shown: P2,
    /// Which of its contour's sides it is on; none at a node.
    pub(crate) side: Option<usize>,
    /// In space, which of the heights its contour stands at it is of, and the plane an edit of it moves over.
    pub(crate) tier: Option<(usize, Plane)>,
    /// Whether the element is edited by its contour; one that isn't is moved, turned and copied by its nodes.
    pub(crate) contour: bool,
}

impl Spot {
    /// Whether it is the same part of the same element: an edge is, wherever along it.
    fn same(&self, other: &Spot) -> bool {
        let part = matches!((self.part, other.part), (Part::Edge(_), Part::Edge(_))) || self.part == other.part;
        self.id == other.id && self.side == other.side && self.tier.map(|t| t.0) == other.tier.map(|t| t.0) && part
    }

    fn on_edge(&self) -> bool {
        matches!(self.part, Part::Edge(_))
    }

    /// From the place taken to the part's own point.
    fn shift(&self) -> P2 {
        self.part.at() - self.shown
    }
}

/// An edit begun: it goes where the pointer does until it is ended.
struct Editing {
    spot: Spot,
    key: Id,
    contour: Arc<Contour>,
    /// The heights it stands at, in space.
    tiers: Arc<Vec<Tier>>,
    action: Action,
    /// Every corner of the outline, for a rounding or a cut.
    all: bool,
    /// Begun by a press still held, which its release ends.
    held: bool,
    /// Where on the screen it began.
    from: Pos2,
    /// Where the part goes: the pointer, by as much beside it as the part is beside the place taken.
    to: P2,
    /// The resolved input for the current preview of this immutable contour.
    preview: Option<Edit>,
    made: Result<Edited, String>,
}

/// The panel by a part the pointer rested at.
struct Panel {
    spot: Spot,
    /// Its corner on the screen.
    at: Pos2,
}

/// Every contour looked at, of one model, and the heights it stands at where it was looked at in space.
#[derive(Default)]
struct Looked {
    of: Weak<Model>,
    contours: HashMap<Id, Option<Arc<Contour>>>,
    tiers: HashMap<Id, Arc<Vec<Tier>>>,
}

#[derive(Default)]
pub(crate) struct Contours {
    looked: Looked,
    /// The view on the screen, for a test to point at.
    #[cfg(test)]
    pub(crate) board: Option<Board>,
    /// What the 3D view had under the pointer last frame.
    pub(crate) hovered: Option<Id>,
    /// What the pointer is by, and since when.
    rest: Option<(Spot, f64)>,
    /// The element under the pointer that isn't selected, and since when.
    over: Option<(Id, f64)>,
    panel: Option<Panel>,
    /// Since when the pointer has been away from the panel.
    away: Option<f64>,
    edit: Option<Editing>,
    gesture: Option<Gesture>,
    method: Method,
    /// Once the grip has been dragged, leave the panel where it was put for this edit.
    parked: Option<Pos2>,
    /// Where the panel was drawn.
    bounds: Option<Rect>,
    /// Temporary dimensions, including the space to type a replacement value.
    pub(super) numbers: Vec<Rect>,
    /// A modifier click changes the selection. Don't put a panel over the next pick.
    selected_at: Option<Pos2>,
    /// What was last done at a node and at an edge, which the next click does first.
    node: Option<Action>,
    edge: Option<Action>,
}

impl Contours {
    fn of(&mut self, m: &Arc<Model>, id: Id) -> Option<Arc<Contour>> {
        let now = Arc::downgrade(m);
        if !self.looked.of.ptr_eq(&now) {
            self.looked = Looked { of: now, ..Default::default() };
        }
        self.looked.contours.entry(id).or_insert_with(|| Contour::of(m, id).map(Arc::new)).clone()
    }

    /// The heights element `id`'s contour stands at: none for one with no place in space.
    pub(crate) fn tiers(&mut self, m: &Arc<Model>, id: Id) -> Arc<Vec<Tier>> {
        let contour = self.of(m, id);
        let tiers = self.looked.tiers.entry(id);
        Arc::clone(tiers.or_insert_with(|| Arc::new(contour.map(|c| c.tiers(m, id)).unwrap_or_default())))
    }

    fn put_away(&mut self) {
        self.parked = None;
        self.gesture = None;
        (self.rest, self.over, self.panel, self.away) = (None, None, None, None);
    }
}

/// The tools the panel offers for the whole element: their actions, icons and names.
const WHOLE: [(&str, Icon, &str); 4] = [
    ("cmd.move", Icon::MoveSolid, msg!("Move")),
    ("cmd.rotate", Icon::RotateSolid, msg!("Rotate")),
    ("ui.edit.mirror", Icon::MirrorSolid, msg!("Mirror")),
    ("ui.edit.multiply", Icon::MultiplySolid, msg!("Multiply selection")),
];

/// The line through `points` moved `by` mm to its left.
fn beside(points: &[P2], by: f64) -> Vec<P2> {
    let way = |a: Option<&P2>, b: Option<&P2>| a.zip(b).map(|(a, b)| (*b - *a).unit()).unwrap_or_default();
    let shifted = points.iter().enumerate().map(|(i, p)| {
        let (before, after) = (way(i.checked_sub(1).and_then(|j| points.get(j)), Some(p)), way(Some(p), points.get(i + 1)));
        *p + (before + after).unit().perp() * by
    });
    shifted.collect()
}

fn icon(action: Action) -> (Icon, &'static str) {
    match action {
        Action::MoveNode => (Icon::MoveNode, msg!("Move node")),
        Action::Fillet => (Icon::Fillet, msg!("Round the corner")),
        Action::Chamfer => (Icon::Chamfer, msg!("Cut the corner")),
        Action::RemoveNode => (Icon::DeleteVertex, msg!("Remove node")),
        Action::OffsetEdge => (Icon::OffsetEdge, msg!("Offset edge")),
        Action::AddNode => (Icon::AddVertex, msg!("Insert node")),
        Action::CurveEdge => (Icon::CurveEdge, msg!("Curve edge")),
        Action::TangentEdge => (Icon::TangentEdge, msg!("Curve edge by tangent")),
        Action::StraightenEdge => (Icon::Line, msg!("Straighten edge")),
        Action::OffsetAll => (Icon::OffsetAll, msg!("Offset all edges")),
    }
}

/// What the number by the pointer is.
fn measures(action: Action) -> &'static str {
    match action {
        Action::Fillet | Action::CurveEdge | Action::TangentEdge => msg!("Radius"),
        _ => msg!("Distance"),
    }
}

impl BimApp {
    /// Whether a contour's edit follows the pointer, or a morph's in the 3D view, which takes the numbers typed.
    pub(crate) fn editing_contour(&self) -> bool {
        self.canvas.contours.edit.is_some() || self.canvas.contours.gesture.is_some() || self.morph3d.editing()
    }

    /// Escape: a number typed for the edit goes first, then the edit, with nothing changed. A panel that only offers goes as well,
    /// and the key does what else it does.
    pub(crate) fn cancel_contour(&mut self) -> bool {
        if self.morph3d.editing() {
            if self.typed_length.is_empty() {
                self.morph3d.cancel();
            }
            self.clear_typed();
            return true;
        }
        self.morph3d.cancel();
        if self.canvas.contours.edit.is_some() || self.canvas.contours.gesture.is_some() {
            if self.typed_length.is_empty() {
                self.canvas.contours.edit = None;
                self.canvas.contours.put_away();
            }
            self.clear_typed();
            return true;
        }
        self.canvas.contours.panel = None;
        false
    }

    /// Enter: the edit ends where the pointer is, by the number typed.
    pub(crate) fn enter_contour(&mut self) -> bool {
        if let Some(gesture) = self.canvas.contours.gesture.take() {
            self.finish_gesture(gesture);
            return true;
        }
        match self.canvas.contours.edit.take() {
            Some(edit) => {
                self.finish_reshape(edit);
                true
            }
            None => self.enter_shaping(),
        }
    }

    /// F, or Shift+F: the edit does the panel's next thing, or the one before.
    pub(crate) fn next_contour_action(&mut self, back: bool) {
        let Some(edit) = self.canvas.contours.edit.as_ref() else { return self.next_shaping(back) };
        let actions: Vec<Action> = edit.contour.actions(edit.spot.part).into_iter().filter(|a| !a.at_once()).collect();
        let Some(i) = actions.iter().position(|a| *a == edit.action) else { return };
        let n = actions.len();
        if let Some(action) = actions.get(if back { i + n - 1 } else { i + 1 } % n) {
            self.set_contour_action(*action);
        }
    }

    /// Where the panel is, for what is drawn by the pointer to keep off it.
    pub(crate) fn contour_bounds(&self) -> Option<Rect> {
        self.canvas.contours.bounds
    }

    /// Whether element `id` may be edited by its parts here: not pinned, nor held by a group.
    pub(crate) fn free_to_edit(&self, id: Id) -> bool {
        let m = &self.session.model;
        !m.is_pinned(id)
            && (self.group_suspended || m.selection_group(id).is_none())
            && openarchistudio_core::groups::held(m, &[id], self.session.group_scope().as_ref()).is_none()
    }

    /// The node or edge the pointer is by at `p`: of what is selected, else of `beside`, an element that isn't.
    fn contour_spot(&mut self, m: &Arc<Model>, board: &Board, p: Pos2, nodes: &[(Id, P2)], beside: Option<Id>, held: bool) -> Option<Spot> {
        let mut ids: Vec<Id> = if self.selection.len() <= MOST { self.selection.clone() } else { Vec::new() };
        ids.extend(beside);
        ids.retain(|id| self.free_to_edit(*id) && board.has(m, *id));
        let view = match &board.shows {
            Shows::Plan { view, .. } | Shows::Drawing { view, .. } => view,
            Shows::Space { .. } => {
                let shapes: Vec<_> = ids.into_iter().map(|id| (id, self.canvas.contours.tiers(m, id))).collect();
                return self.spot_in_space(m, board, p, &shapes, held);
            }
        };
        let q = (p.x - board.rect.left(), p.y - board.rect.top());
        let at = view.mm(q);
        let shapes: Vec<(Id, Arc<Contour>)> = ids.iter().filter_map(|&id| Some((id, self.canvas.contours.of(m, id)?))).collect();
        // The nearest node of any, then an object's, a door's or a window's own, then the nearest edge.
        let near = shapes.iter().filter_map(|(id, c)| c.near(at, NODE / view.scale, EDGE / view.scale).map(|n| (*id, n)));
        let near = near.min_by(|(_, a), (_, b)| {
            (a.side.is_some(), a.shown.dist(at)).partial_cmp(&(b.side.is_some(), b.shown.dist(at))).unwrap_or(std::cmp::Ordering::Equal)
        });
        if near.is_none_or(|(_, n)| n.side.is_some())
            && let Some((id, node)) = guides::near_node(nodes, view, q)
            && ids.contains(&id)
            && !shapes.iter().any(|(s, _)| *s == id)
        {
            return Some(Spot { id, part: Part::Node(node), shown: node, side: None, tier: None, contour: false });
        }
        near.map(|(id, n)| Spot { id, part: n.part, shown: n.shown, side: n.side, tier: None, contour: true })
    }

    /// This frame's part in it: true while an edit, or the click that began or ended one, has the pointer.
    pub(crate) fn contour_controls(
        &mut self,
        ui: &Ui,
        response: &Response,
        board: &Board,
        nodes: &[(Id, P2)],
        hovered: Option<Id>,
        ready: bool,
    ) -> bool {
        #[cfg(test)]
        {
            self.canvas.contours.board = Some(board.clone());
        }
        if !ready || self.tool != Tool::Modify {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
            return false;
        }
        let model = Arc::clone(&self.session.model);
        if let Some(gesture) = self.canvas.contours.gesture.take() {
            return self.continue_gesture(ui, response, board, hovered, gesture);
        }
        if let Some(edit) = self.canvas.contours.edit.take() {
            return self.go_on_with_contour(ui, response, board, hovered, &model, edit);
        }
        if self.transfer_keys(click_modifiers(ui)).is_some() {
            self.canvas.contours.put_away();
            return false;
        }
        let (now, down, at) = ui.input(|i| (i.time, i.pointer.any_down(), i.pointer.latest_pos()));
        // A press on a node held and moved is the same edit, ended where it is let go. A wall's ends in space are its handles'.
        if response.drag_started_by(PointerButton::Primary)
            && !click_modifiers(ui).any()
            && self.canvas.grip.is_none()
            && self.drawing.grip.is_none()
            // Several selected are moved together by a node of one.
            && let &[one] = &self.selection[..]
            && !(board.in_space() && model.wall(one).is_some())
            && let Some(from) = ui.input(|i| i.pointer.press_origin())
            && let Some(spot) = self.contour_spot(&model, board, from, &[], None, true)
            && spot.contour
            && let Some(action) = (match spot.part {
                Part::Node(_) => Some(Action::MoveNode),
                // A slab edge offsets just that side. The elevation arrow
                // can also be on an edge when the middle is inside a void.
                Part::Edge(_) if matches!(model.elements.get(one), Some(Element::Floor(_)))
                    && !(board.in_space() && openarchistudio_core::handles::of(&model, one)
                        .iter().any(|(_, q)| board.above(*q).distance(from) <= crate::section_box::GRIP + 2.))
                    && self.canvas.contours.of(&model, one).is_some_and(|c| c.actions(spot.part).contains(&Action::OffsetEdge)) =>
                    Some(Action::OffsetEdge),
                _ => None,
            })
        {
            self.begin_reshape(ui.ctx(), board.key, spot, action, from, true);
            return true;
        }
        if self.canvas.drag.is_some() || down && response.dragged() {
            self.canvas.contours.put_away();
            return false;
        }
        let click = self.contour_click(response, board);
        if click.is_some() && click_modifiers(ui).any() {
            self.canvas.contours.put_away();
            self.canvas.contours.selected_at = click;
            return false;
        }
        if click.is_none() && self.canvas.contours.selected_at.zip(at).is_some_and(|(p, q)| p.distance(q) < 4.) {
            return false;
        }
        self.canvas.contours.selected_at = None;
        if let Some(p) = click
            && !self.over_dimension_control
            && let Some(spot) = self.contour_spot(&model, board, p, nodes, None, false)
        {
            if !spot.contour {
                if matches!(model.elements.get(spot.id), Some(Element::Column(_) | Element::StructuralColumn(_) | Element::Component(_))) {
                    self.canvas.contours.panel = Some(Panel { spot, at: p });
                    self.start_gesture(board.key, spot, p, Operation::Move);
                    return true;
                }
                return false;
            }
            let contour = self.canvas.contours.of(&model, spot.id);
            let can = contour.map(|c| c.actions(spot.part)).unwrap_or_default();
            let last = if spot.on_edge() { self.canvas.contours.edge } else { self.canvas.contours.node };
            if let Some(action) = last.filter(|a| can.contains(a)).or_else(|| can.first().copied()) {
                self.begin_reshape(ui.ctx(), board.key, spot, action, p, false);
                return true;
            }
        }
        self.rest_by_contour(ui, response, board, &model, nodes, hovered, now, at);
        false
    }

    #[cfg(test)]
    pub(crate) fn contour_board(&self) -> Option<&Board> {
        self.canvas.contours.board.as_ref()
    }

    /// Where the view was clicked: in space, by a press let go quickly too, however far the hand went with it.
    fn contour_click(&self, response: &Response, board: &Board) -> Option<Pos2> {
        self.clicked_at(response).or_else(|| self.canvas.quick_press().filter(|_| board.in_space()))
    }

    /// The panel comes up where the pointer rests by a part, and goes once it has been away from both a while.
    #[allow(clippy::too_many_arguments)]
    fn rest_by_contour(
        &mut self,
        ui: &Ui,
        response: &Response,
        board: &Board,
        model: &Arc<Model>,
        nodes: &[(Id, P2)],
        hovered: Option<Id>,
        now: f64,
        at: Option<Pos2>,
    ) {
        let wait = |seconds: f64| ui.ctx().request_repaint_after(std::time::Duration::from_secs_f64(seconds.clamp(0.01, 1.0)));
        let on_view = response.hover_pos().filter(|p| !egui::Popup::is_any_open(ui.ctx()) && self.palette_bounds(ui.ctx()).contains(*p));
        // What isn't selected has its contour looked at once the pointer has stayed over it a little.
        let beside = hovered.filter(|id| on_view.is_some() && !self.selection.contains(id));
        let contours = &mut self.canvas.contours;
        match beside {
            Some(id) if contours.over.is_none_or(|(was, _)| was != id) => contours.over = Some((id, now)),
            Some(_) => {}
            None => contours.over = None,
        }
        let stayed = contours.over.filter(|(_, since)| now - since >= REST).map(|(id, _)| id);
        if contours.over.is_some() && stayed.is_none() {
            wait(REST);
        }
        let spot = on_view.and_then(|p| self.contour_spot(model, board, p, nodes, stayed, false));
        let selected = spot.is_some_and(|s| self.selection.contains(&s.id));
        let bounds = self.canvas.contours.bounds;
        let contours = &mut self.canvas.contours;
        match (spot, contours.rest.as_mut()) {
            (Some(s), Some((was, _))) if was.same(&s) => *was = s,
            (Some(s), _) => contours.rest = Some((s, now)),
            (None, _) => contours.rest = None,
        }
        if let (Some((spot, since)), Some(p)) = (contours.rest, on_view) {
            let need = if selected { REST } else { REST_BESIDE };
            match contours.panel.as_mut() {
                // Along the edge the panel is of, it keeps its place and takes the point the pointer is at.
                Some(panel) if panel.spot.same(&spot) => panel.spot = spot,
                _ if now - since >= need => {
                    contours.panel = Some(Panel { spot, at: p });
                    contours.bounds = None;
                    contours.parked = None;
                }
                _ => wait(need - (now - since)),
            }
        }
        let Some(panel) = contours.panel.as_ref() else { return };
        let gone = !model.elements.contains_key(panel.spot.id);
        let near = spot.is_some_and(|s| s.same(&panel.spot))
            || at.is_some_and(|p| bounds.is_none_or(|b| b.expand(BESIDE).contains(p)) || p.distance(panel.at) <= BESIDE);
        if near {
            contours.away = None;
        } else {
            let since = *contours.away.get_or_insert(now);
            wait(LEAVE - (now - since));
            if now - since >= LEAVE {
                contours.put_away();
            }
        }
        if gone {
            contours.put_away();
        }
    }

    /// Begin `action` at `spot`, or do it, when it is done at once.
    fn begin_reshape(&mut self, ctx: &egui::Context, key: Id, spot: Spot, action: Action, at: Pos2, held: bool) {
        self.canvas.contours.gesture = None;
        let model = Arc::clone(&self.session.model);
        let Some(contour) = self.canvas.contours.of(&model, spot.id) else { return };
        let tiers = if spot.tier.is_some() { self.canvas.contours.tiers(&model, spot.id) } else { Default::default() };
        if !self.selection.contains(&spot.id) {
            self.selection = vec![spot.id];
            self.raise_context();
        }
        self.clear_typed();
        self.status = Status::default();
        let made = Ok(Edited { lines: contour.lines.clone(), value: 0.0 });
        let edit = Editing { spot, key, contour, tiers, action, all: false, held, from: at, to: spot.part.at(), preview: None, made };
        if action.at_once() {
            self.finish_reshape(edit);
            return;
        }
        self.canvas.contours.rest = None;
        self.canvas.contours.edit = Some(edit);
        self.remember_contour_action(spot, action);
        ctx.request_repaint();
    }

    fn remember_contour_action(&mut self, spot: Spot, action: Action) {
        if spot.on_edge() {
            self.canvas.contours.edge = Some(action);
        } else {
            self.canvas.contours.node = Some(action);
        }
    }

    /// An icon of the panel while an edit is on: the edit goes on, doing that.
    fn set_contour_action(&mut self, action: Action) {
        let Some(mut edit) = self.canvas.contours.edit.take() else { return };
        edit.action = action;
        if action.at_once() {
            self.finish_reshape(edit);
            return;
        }
        self.remember_contour_action(edit.spot, action);
        self.preview_reshape(&mut edit);
        self.canvas.contours.edit = Some(edit);
    }

    /// What `edit` makes, with the number typed.
    fn contour_change(&self, edit: &Editing) -> Result<Edit, String> {
        let (to, value) = self.contour_aim(edit)?;
        Ok(Edit { part: edit.spot.part, action: edit.action, to, value, all: edit.all })
    }

    fn preview_reshape(&self, edit: &mut Editing) {
        // Movement within a snap can leave the actual target unchanged.
        // Resolve typed distances, action and corner scope before comparing.
        match self.contour_change(edit) {
            Ok(change) => {
                if edit.preview != Some(change) {
                    edit.made = edit.contour.edited(&change);
                    edit.preview = Some(change);
                }
            }
            Err(why) => {
                edit.preview = None;
                edit.made = Err(why);
            }
        }
    }

    /// Where `edit` goes and by how much: a number typed is a radius or a distance, and for a node how far along the way to the
    /// pointer.
    fn contour_aim(&self, edit: &Editing) -> Result<(P2, Option<f64>), String> {
        let typed = self.typed_length.trim();
        if typed.is_empty() {
            return Ok((edit.to, None));
        }
        let value = self.session.model.units.parse(typed).filter(|v| *v > 0.0 && *v <= MAX_COORD);
        let value = value.ok_or_else(|| format!("{} {typed}", t(msg!("Not a length:"))))?;
        if matches!(edit.action, Action::MoveNode | Action::AddNode) {
            let from = edit.spot.part.at();
            return Ok((from + (edit.to - from).unit() * value, None));
        }
        Ok((edit.to, Some(value)))
    }

    fn go_on_with_contour(
        &mut self,
        ui: &Ui,
        response: &Response,
        board: &Board,
        hovered: Option<Id>,
        model: &Arc<Model>,
        mut edit: Editing,
    ) -> bool {
        // An undo, a command or another view takes the edit's contour from under it.
        let same =
            self.canvas.contours.of(model, edit.spot.id).is_some_and(|now| Arc::ptr_eq(&now, &edit.contour) || *now == *edit.contour);
        if edit.key != board.key || edit.spot.tier.is_some() != board.in_space() || !same {
            self.canvas.contours.put_away();
            self.clear_typed();
            return false;
        }
        let released = edit.held && response.drag_stopped_by(PointerButton::Primary);
        // On a fast held drag the synthetic click points back to the
        // press. The button-up event, not that click, ends a node move.
        let click = if released { None } else { self.contour_click(response, board) };
        let at = if released {
            primary_release(ui)
        } else {
            click.or_else(|| ui.input(|i| i.pointer.latest_pos()).filter(|p| edit.held || response.hovered() && board.rect.contains(*p)))
        };
        let square = ui.input(|i| i.modifiers.shift) || self.constrain;
        if let Some(to) = at.and_then(|p| self.contour_point(model, board, &edit.spot, p, square, hovered)) {
            edit.to = to + edit.spot.shift();
        }
        if response.secondary_clicked() {
            self.canvas.contours.put_away();
            self.clear_typed();
            return true;
        }
        if released || click.is_some() {
            // The second click of a double click, where the first was: nothing was meant to change.
            if click.is_some_and(|p| p.distance(edit.from) <= STILL) && self.typed_length.is_empty() {
                self.canvas.contours.put_away();
                return false;
            }
            self.finish_reshape(edit);
            return true;
        }
        if edit.held && !ui.input(|i| i.pointer.primary_down()) {
            self.canvas.contours.put_away();
            return true;
        }
        if edit.held {
            ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
        }
        // A release goes through finish_reshape, which validates the final point itself.
        self.preview_reshape(&mut edit);
        self.canvas.contours.edit = Some(edit);
        true
    }

    /// Where the pointer at `p` has the place taken of an element's contour: snapped as the view snaps, but never to the element itself,
    /// which is still where it was. None where the view is edge-on to the plane the edit moves over.
    fn contour_point(&self, m: &Arc<Model>, board: &Board, spot: &Spot, p: Pos2, square: bool, hovered: Option<Id>) -> Option<P2> {
        let q = (p.x - board.rect.left(), p.y - board.rect.top());
        let from = spot.shown;
        match &board.shows {
            Shows::Plan { view, level } => Some(self.snap_point_without(m, *level, view, q, &[from], square, &[spot.id])),
            Shows::Drawing { view, step } => {
                let raw = view.mm(q);
                let reach = Reach { point: SNAP / view.scale, line: f64::from(PICK) / view.scale };
                let under = openarchistudio_core::drawing_plane::snap_lines(m, board.key, hovered);
                let avoid = std::collections::BTreeSet::from([spot.id]);
                let found = self.canvas.targets.borrow_mut().snap_without(
                    m,
                    board.key,
                    raw,
                    reach,
                    &[from],
                    square,
                    &self.snaps_now(),
                    &under,
                    &avoid,
                );
                if found.kind != snap::Kind::Free {
                    return Some(found.at);
                }
                let by = raw - from;
                let raw = match (square, by.0.abs() > by.1.abs()) {
                    (true, true) => P2(raw.0, from.1),
                    (true, false) => P2(from.0, raw.1),
                    _ => raw,
                };
                let grid = self.background_grid();
                let on_grid = if self.grid_snapping && !square { grid.nearest(raw) } else { None };
                Some(on_grid.unwrap_or_else(|| {
                    let round = |v: f64, held: f64| if v == held { v } else { (v / step).round() * step };
                    P2(round(raw.0, from.0), round(raw.1, from.1))
                }))
            }
            Shows::Space { cam, ppp } => {
                let (_, plane) = spot.tier?;
                self.point_in_space(m, cam, (f64::from(q.0 * ppp), f64::from(q.1 * ppp)), *ppp, plane, spot.id, from, square)
            }
        }
    }

    /// End `edit`: the model changes as it shows. What can't be made says why, and the edit goes on.
    fn finish_reshape(&mut self, mut edit: Editing) {
        let checked = self.contour_change(&edit).and_then(|change| edit.contour.edited(&change).map(|made| (change, made)));
        let (Edit { to, value, .. }, made) = match checked {
            Ok(result) => result,
            Err(why) => {
                if !edit.held && !edit.action.at_once() {
                    edit.preview = None;
                    edit.made = Err(why.clone());
                    self.canvas.contours.edit = Some(edit);
                }
                self.status = Status { text: why, error: true };
                return;
            }
        };
        self.canvas.contours.put_away();
        self.clear_typed();
        let still = matches!(edit.action, Action::MoveNode) && to.dist(edit.spot.part.at()) <= TOL;
        if still || !edit.action.at_once() && made.value <= TOL {
            return;
        }
        let mut params = json!({"id": edit.spot.id, "action": edit.action.name(), "to": point(to)});
        params[if edit.spot.on_edge() { "edge" } else { "node" }] = point(edit.spot.part.at());
        if let Some(value) = value {
            params["value"] = json!(value);
        }
        if edit.all {
            params["all"] = json!(true);
        }
        self.apply_plan_edit("edit_contour", params);
    }

    /// The part under the pointer, or what the edit under way would make, over the view.
    pub(crate) fn paint_contour(&self, p: &Painter, board: &Board) {
        let m = &self.session.model;
        let contours = &self.canvas.contours;
        let accent = canvas_pal().accent;
        let flat = |q: P2| [q.0, q.1, 0.0];
        if let Some(gesture) = &contours.gesture {
            self.paint_gesture(p, board, gesture);
            return;
        }
        if let Some(edit) = &contours.edit {
            let (lines, ink, width) = match &edit.made {
                Ok(made) => (&made.lines, accent, 2.0),
                Err(_) => (&edit.contour.lines, pal().error, 1.5),
            };
            let faces = m.wall(edit.spot.id).map(|w| walls::faces(m, w));
            for line in lines {
                let points = line.points();
                // A wall by its faces, at every height the contour stands at; its line only guides in a plan.
                let runs: Vec<(Vec<P2>, f32)> = match faces {
                    Some((ext, int)) => {
                        let line = (!board.in_space()).then(|| (points.clone(), 1.0));
                        [(beside(&points, ext), width), (beside(&points, int), width)].into_iter().chain(line).collect()
                    }
                    None => vec![(points, width)],
                };
                for (run, width) in runs {
                    let stroke = Stroke::new(width, ink);
                    if edit.tiers.is_empty() {
                        board.trace(p, run.iter().map(|q| flat(*q)), stroke);
                    }
                    for tier in edit.tiers.iter() {
                        board.trace(p, run.iter().map(|q| tier.at(*q)), stroke);
                    }
                    for end in run.first().into_iter().chain(run.last()) {
                        board.trace(p, edit.tiers.iter().map(|t| t.at(*end)), Stroke::new(1.0, ink));
                    }
                }
            }
            let to = edit.to - edit.spot.shift();
            if matches!(edit.action, Action::MoveNode | Action::AddNode)
                && let Ok((to, _)) = self.contour_aim(edit)
            {
                let ends = [edit.spot.shown, to - edit.spot.shift()].map(|q| board.at(&edit.spot, q));
                p.add(Shape::dashed_line(&ends, Stroke::new(1.0, accent), 5.0, 4.0));
                p.circle(ends[1], 4.5, accent, Stroke::new(1.0, canvas_pal().surface));
            }
            if edit.action == Action::TangentEdge
                && let Some(start) = edit.contour.tangent_origin(edit.spot.part.at())
            {
                let a = board.at(&edit.spot, start);
                let b = board.at(&edit.spot, to);
                p.line_segment([a, b], Stroke::new(1.3, accent));
                p.circle_filled(a, 3., accent);
                p.add(Shape::dashed_line(&[a - (b - a) * 0.25, a], Stroke::new(1., accent), 4., 3.));
            }
            let typed = !self.typed_length.is_empty();
            let value = match &edit.made {
                _ if typed => self.typed_length.clone(),
                Ok(made) => m.with_unit(made.value),
                Err(_) => "–".to_owned(),
            };
            let mut fields = vec![(t(measures(edit.action)), value.as_str(), typed)];
            let (distance, angle);
            if matches!(edit.action, Action::MoveNode | Action::AddNode | Action::TangentEdge) {
                let from = if edit.action == Action::TangentEdge {
                    edit.contour.tangent_origin(edit.spot.part.at()).unwrap_or(edit.spot.shown)
                } else {
                    edit.spot.shown
                };
                distance = m.with_unit(from.dist(to));
                angle = degrees(snap::ruler(from, to).angle);
                if edit.action == Action::TangentEdge {
                    fields.push((t(msg!("Distance")), distance.as_str(), false));
                }
                fields.push((t(msg!("Angle")), angle.as_str(), false));
            }
            tracker::draw(p, board.at(&edit.spot, to), &fields, typed.then_some(0), true, [contours.bounds, self.canvas.badge.get()]);
            return;
        }
        let Some(spot) = contours.panel.as_ref().map(|panel| panel.spot).or(contours.rest.map(|(spot, _)| spot)) else { return };
        if spot.tier.is_some() != board.in_space() {
            return;
        }
        let tiers = contours.looked.tiers.get(&spot.id).filter(|_| board.in_space());
        let tier = spot.tier.and_then(|(i, _)| tiers?.get(i));
        let contour = tier.map(|t| &t.contour).or_else(|| contours.looked.contours.get(&spot.id)?.as_deref());
        let side = spot.side.and_then(|i| contour?.sides().into_iter().nth(i));
        if let Some(side) = &side {
            let points = side.shown.points();
            board.trace(p, points.into_iter().map(|q| tier.map_or_else(|| flat(q), |t| t.at(q))), Stroke::new(3.0, accent));
        }
        if side.is_none() || !spot.on_edge() {
            // A corner in space is an edge from its lowest height to its highest.
            if side.is_none() && spot.contour {
                let near = |t: &Tier| {
                    let corners = t.contour.corners().into_iter().map(|(q, _)| q);
                    corners.min_by(|a, b| a.dist(spot.shown).total_cmp(&b.dist(spot.shown))).map(|q| t.at(q))
                };
                board.trace(p, tiers.into_iter().flat_map(|t| t.iter()).filter_map(near), Stroke::new(3.0, accent));
            }
            p.circle(board.at(&spot, spot.shown), 5.0, accent, Stroke::new(1.0, canvas_pal().surface));
        }
    }

    /// The view on the screen that a contour is edited in, if it is one, as [`Board::key`] has it.
    fn contour_key(&self) -> Option<Id> {
        match self.sheet {
            Sheet::Plan(key) | Sheet::Ceiling(key) | Sheet::Section(key) | Sheet::Paper(key) => Some(key),
            Sheet::View3D => Some(self.active_3d().unwrap_or_default()),
            _ => None,
        }
    }

    /// The panel itself, over the view.
    pub(crate) fn contour_panel(&mut self, ui: &Ui) {
        // A view that shows no contours takes it away.
        let key = self.contour_key();
        if key.is_none() {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
        }
        let active = self.canvas.contours.gesture.as_ref().map(|g| g.operation);
        let shown = if let Some(g) = &self.canvas.contours.gesture {
            Some((g.spot, None, g.at))
        } else {
            match (&self.canvas.contours.edit, &self.canvas.contours.panel) {
                (Some(edit), _) if edit.held => None,
                (Some(edit), panel) => Some((edit.spot, Some(edit.action), panel.as_ref().map_or(edit.from, |p| p.at))),
                (None, Some(panel)) => Some((panel.spot, None, panel.at)),
                (None, None) => None,
            }
        };
        let bounds = self.palette_bounds(ui.ctx());
        let Some((spot, on, at)) = shown.filter(|_| bounds.width() >= 191. && bounds.height() >= 85.) else {
            self.canvas.contours.bounds = None;
            return;
        };
        let model = Arc::clone(&self.session.model);
        let contour = if spot.contour { self.canvas.contours.of(&model, spot.id) } else { None };
        let mut actions = contour.as_ref().map(|c| c.actions(spot.part)).unwrap_or_default();
        // The default drag stays the same even though the palette groups
        // bending and straightening next to the insert-node tool.
        if spot.on_edge() {
            actions.sort_by_key(|a| match a {
                Action::AddNode => 0,
                Action::CurveEdge => 1,
                Action::TangentEdge => 2,
                Action::StraightenEdge => 3,
                Action::OffsetEdge => 4,
                _ => 5,
            });
        }
        let outline = contour.is_some_and(|c| c.kind == Kind::Sketch);
        let all = self.canvas.contours.edit.as_ref().map(|e| e.all);
        let (mut pick, mut every, mut whole, mut redraw) = (None, false, None, false);
        let mut special = None;
        let mut method = self.canvas.contours.method;
        let operations = palette::operations(&model, spot, outline);
        // Paper takes none of the tools for the whole element, and a section's drawing plane Move alone.
        let paper = matches!(self.sheet, Sheet::Paper(_)) || self.sheet == Sheet::View3D && self.vector_document().is_some();
        let tools: &[(&str, Icon, &str)] = match self.sheet {
            _ if paper => &[],
            Sheet::Section(_) => &WHOLE[..1],
            _ => &WHOLE,
        };
        // Prefer the outside of the selection. The next point of a cut is
        // usually inside the contour, on the other side of the picked edge.
        let size = self.canvas.contours.bounds.map_or(vec2(325., 76.), |b| b.size());
        let below = spot.tier.is_none() && at.y > bounds.center().y && at.y + 22. + size.y < bounds.bottom();
        let (left, right) = (at.x - 18. - size.x, at.x + 18.);
        let (above, under) = (at.y - 22. - size.y, at.y + 22.);
        let (x, other_x) = if right + size.x > bounds.right() { (left, right) } else { (right, left) };
        let (y, other_y) = if below || above < bounds.top() { (under, above) } else { (above, under) };
        let mut corner = pos2(x, y);
        // A two-row palette can cover a temporary dimension on either side of the picked wall.
        // Try the other corners first, leaving the number and its edit field clickable.
        if matches!(self.sheet, Sheet::Plan(_) | Sheet::Ceiling(_)) && !self.canvas.contours.numbers.is_empty() {
            let clear = |p: &Pos2| {
                let area = Rect::from_min_size(*p, size);
                bounds.contains_rect(area) && !self.canvas.contours.numbers.iter().any(|r| r.intersects(area))
            };
            corner = [corner, pos2(other_x, y), pos2(x, other_y), pos2(other_x, other_y)].into_iter().find(clear).unwrap_or(corner);
        }
        // Once an edit is on, it stays where it is, and comes along when the pointer goes far: behind it, never in its way.
        let corner = match (self.canvas.contours.bounds.filter(|_| on.is_some() || active.is_some()), ui.input(|i| i.pointer.latest_pos()))
        {
            (Some(was), Some(p)) => {
                let away = p - was.clamp(p);
                was.min + away * (1.0 - TETHER / away.length().max(TETHER))
            }
            _ => corner,
        };
        let mut shift = egui::Vec2::ZERO;
        let corner = self.canvas.contours.parked.unwrap_or(corner);
        let response = egui::Area::new(egui::Id::new("contour-panel"))
            .order(egui::Order::Middle)
            .constrain_to(bounds)
            .fixed_pos(corner)
            .show(ui.ctx(), |ui| {
                egui::Frame::popup(ui.style())
                    .corner_radius(3.)
                    .inner_margin(egui::Margin { left: 16, ..egui::Margin::same(4) })
                    .fill(pal().surface)
                    .show(ui, |ui| {
                        let start = ui.cursor().min;
                        ui.spacing_mut().item_spacing.y = 2.;
                        if !actions.is_empty() || !operations.is_empty() {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 1.;
                                for action in &actions {
                                    let (icon, name) = icon(*action);
                                    if crate::archicad::palette_action(ui, icon, name, on == Some(*action)).clicked() {
                                        pick = Some(*action);
                                    }
                                }
                                if outline && matches!(on, Some(Action::Fillet | Action::Chamfer)) {
                                    every = ui.selectable_label(all == Some(true), t(msg!("All corners"))).clicked();
                                }
                                for &(op, icon, name) in &operations {
                                    if crate::archicad::palette_action(ui, icon, name, active == Some(op)).clicked() {
                                        special = Some(op);
                                    }
                                }
                            });
                        }
                        if !tools.is_empty() || outline && !paper {
                            ui.horizontal(|ui| {
                                ui.spacing_mut().item_spacing.x = 1.;
                                for &(id, icon, name) in tools {
                                    let keys = self.shortcuts.hints(id, 1).join(" ");
                                    if crate::archicad::palette_action(ui, icon, name, id == "cmd.move" && active == Some(Operation::Move))
                                        .on_hover_text(keys)
                                        .clicked()
                                    {
                                        whole = Some(id);
                                    }
                                }
                                if outline && !paper {
                                    redraw = crate::archicad::palette_action(ui, Icon::EditProfile, msg!("Edit Boundary"), false).clicked();
                                }
                                if matches!(active, Some(Operation::Polygon(_))) {
                                    ui.separator();
                                    method.buttons(ui);
                                }
                            });
                        }
                        let center = pos2(start.x - 8., ui.min_rect().center().y);
                        let handle = Rect::from_center_size(center, vec2(13., ui.min_rect().height()));
                        let drag = ui.interact(handle, ui.id().with("drag"), Sense::drag());
                        let ink = if drag.hovered() || drag.dragged() { pal().accent } else { pal().muted };
                        ui.painter().line_segment([center - vec2(0., 11.), center + vec2(0., 11.)], Stroke::new(1.3, ink));
                        shift = drag.on_hover_cursor(egui::CursorIcon::Grab).drag_delta();
                    });
            });
        if shift != egui::Vec2::ZERO {
            self.canvas.contours.parked = Some(response.response.rect.min + shift);
        }
        self.canvas.contours.bounds = Some(response.response.rect);
        if method != self.canvas.contours.method {
            self.canvas.contours.method = method;
            special = active;
        }
        if let (Some(op), Some(key)) = (special, key) {
            self.start_gesture(key, spot, at, op);
        }
        if every && let Some(mut edit) = self.canvas.contours.edit.take() {
            edit.all = !edit.all;
            self.preview_reshape(&mut edit);
            self.canvas.contours.edit = Some(edit);
        }
        if let Some(action) = pick {
            if on.is_some() {
                self.set_contour_action(action);
            } else if let Some(key) = key {
                self.begin_reshape(ui.ctx(), key, spot, action, at, false);
            }
        }
        if whole.is_some() || redraw {
            self.canvas.contours.edit = None;
            self.canvas.contours.put_away();
            self.clear_typed();
            if !self.selection.contains(&spot.id) {
                self.selection = vec![spot.id];
                self.raise_context();
            }
        }
        if redraw {
            self.selection = vec![spot.id];
            self.edit_boundary();
        }
        if let Some(id) = whole {
            self.execute_action(ui.ctx(), id);
            if let Tool::Rotate { place, .. } = &mut self.tool {
                *place = true;
            }
            // Moved by the part the panel is of: the next click puts it down.
            if let Tool::Move(from @ None) = &mut self.tool {
                *from = Some(spot.shown);
                if let Some((_, plane)) = spot.tier {
                    self.base_in_space(&model, spot.id, spot.shown, plane.at(spot.shown));
                }
            }
        }
    }
}
