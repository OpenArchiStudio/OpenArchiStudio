//! The shapes under a moving pointer. Only the current immutable model
//! and view can lend them. A stationary drag can repeat the last pick
//! while its exclusions, reach, settings and origin stay the same.

use super::*;
use crate::component_geometry::Components;
use crate::model::Component;
use crate::object::Mark;
use std::collections::HashMap;
use std::sync::{Arc, Weak};

#[derive(Default)]
pub struct Cursor {
    owner: Weak<Model>,
    view: Id,
    look: Look,
    nearby: Nearby,
    last: Option<(Pick, Found)>,
}

/// One hover or drag. Longer chains and selections still share the shape
/// cache without copying their points and ids on each frame.
#[derive(Clone, Copy, PartialEq)]
struct Pick {
    p: P2,
    reach: Reach,
    from: Option<P2>,
    square: bool,
    options: Snaps,
    avoid: Option<Id>,
}

impl Cursor {
    #[allow(clippy::too_many_arguments)]
    pub fn snap_without(
        &mut self,
        m: &Arc<Model>,
        view: Id,
        p: P2,
        reach: Reach,
        from: &[P2],
        square: bool,
        o: &Snaps,
        under: &[(P2, P2)],
        avoid: &BTreeSet<Id>,
    ) -> Found {
        if self.view != view || !self.owner.ptr_eq(&Arc::downgrade(m)) {
            self.owner = Arc::downgrade(m);
            self.view = view;
            self.look = Look::visibility(m, view);
            self.nearby = Nearby::default();
            self.last = None;
        }
        // Underlays and scan data can change independently of the model.
        let query = (from.len() <= 1 && avoid.len() <= 1 && under.is_empty() && (!o.cloud || m.clouds.is_empty())).then(|| Pick {
            p,
            reach,
            from: from.first().copied(),
            square,
            options: *o,
            avoid: avoid.first().copied(),
        });
        let found = if let Some((previous, found)) = self.last
            && Some(previous) == query
        {
            found
        } else {
            // A sweep across the entire building must not retain every
            // evaluated object. Discard old shapes between picks.
            self.nearby.trim();
            self.nearby.focus = focus(p, reach, from, square);
            let found = pick(m, view, p, reach, from, square, o, under, avoid, &self.look, &mut self.nearby);
            self.last = query.map(|key| (key, found));
            found
        };
        #[cfg(any(test, feature = "oracles"))]
        if crate::oracles::held() {
            // The uncached query lends every stroke. Check the actual hit,
            // including the guide, tie order and chosen owner.
            assert_eq!(found, super::snap_without(m, view, p, reach, from, square, o, under, avoid));
        }
        found
    }
}

/// Only straight segments and points come from a component's cached
/// projection. Every eligible segment (including those used to find
/// crossings or perpendiculars) meets this box. The broad phase and its
/// cap on components stay centred at the raw pointer. Here we must use
/// the point the solver will actually test after an orthogonal step.
fn focus(p: P2, reach: Reach, from: &[P2], square: bool) -> Option<[P2; 2]> {
    let at = if square && let Some(&last) = from.last() { orthogonal_step(last, p).0 } else { p };
    let radius = reach.point.max(reach.line) + TOL;
    let pad = P2(radius, radius);
    (at.is_finite() && radius.is_finite() && radius >= 0.).then_some([at - pad, at + pad])
}

type BoxAndOrigin = (Option<[[f64; 3]; 2]>, Option<P2>);

#[derive(Default)]
pub(super) struct Nearby {
    pub(super) focus: Option<[P2; 2]>,
    pub(super) boxes: HashMap<Id, BoxAndOrigin>,
    pub(super) holes: HashMap<Id, Option<walls::Hole>>,
    walls: HashMap<Id, Vec<P2>>,
    objects: HashMap<Id, Symbol>,
    points: usize,
}

impl Nearby {
    #[cfg(any(test, feature = "oracles"))]
    pub(super) fn empty(&self) -> Self {
        Self { focus: self.focus, ..Self::default() }
    }

    fn trim(&mut self) {
        if self.boxes.len() + self.holes.len() + self.walls.len() > 4096 || self.objects.len() > MAX_COMPONENTS * 4 || self.points > 131_072
        {
            *self = Self::default();
        }
    }

    pub(super) fn wall(&mut self, m: &Model, id: Id) -> &[P2] {
        self.walls.entry(id).or_insert_with(|| {
            let ring = walls::outline_in(m, id, None);
            self.points += ring.len();
            ring
        })
    }

    pub(super) fn symbol(&mut self, m: &Model, id: Id, c: &Component, components: &mut Components) -> Option<&Symbol> {
        let symbol = self.objects.entry(id).or_insert_with(|| {
            let rings = components.plan_rings(c);
            let nodes = object_nodes(c, rings.iter().flatten().copied());
            let mut snaps = Vec::new();
            let marks = m.component_marks_at(c, None, Some(&mut |point| snaps.push(point.at)));
            let mut strokes = Vec::new();
            for (mark, _) in marks {
                match mark {
                    Mark::Line(pts) => strokes.push(Stroke::Line(pts)),
                    Mark::Dot { centre, .. } => strokes.push(Stroke::Point(centre, Kind::Centre)),
                    Mark::Label { at, .. } => strokes.push(Stroke::Point(at, Kind::Anchor)),
                    Mark::Fill { rings, .. } => strokes.extend(rings.into_iter().map(Stroke::Ring)),
                    Mark::Mask(_) => {}
                }
            }
            self.points += snaps.len()
                + rings.iter().map(|r| r.len() + 2).sum::<usize>()
                + strokes
                    .iter()
                    .map(|s| match s {
                        Stroke::Line(pts) | Stroke::Ring(pts) => pts.len() + 2,
                        Stroke::Point(..) => 2,
                    })
                    .sum::<usize>();
            let mut symbol = Symbol { nodes, rings, snaps, strokes, bounds: None };
            if self.focus.is_some() {
                symbol.bounds = symbol.extent();
            }
            symbol
        });
        if let (Some([a, b]), Some([lo, hi])) = (self.focus, symbol.bounds)
            && (a.0 > hi.0 || a.1 > hi.1 || b.0 < lo.0 || b.1 < lo.1)
        {
            return None;
        }
        Some(symbol)
    }
}

enum Stroke {
    Line(Vec<P2>),
    Ring(Vec<P2>),
    Point(P2, Kind),
}

pub(super) struct Symbol {
    nodes: Option<[P2; 9]>,
    rings: Vec<Vec<P2>>,
    snaps: Vec<P2>,
    strokes: Vec<Stroke>,
    bounds: Option<[P2; 2]>,
}

impl Symbol {
    /// Include symbol-only marks, grip points and moved symbols. Their
    /// extents need not be contained in the object's 3D envelope.
    fn extent(&self) -> Option<[P2; 2]> {
        let marks = self.strokes.iter().flat_map(|stroke| match stroke {
            Stroke::Line(pts) | Stroke::Ring(pts) => pts.as_slice(),
            Stroke::Point(p, _) => std::slice::from_ref(p),
        });
        let mut lo = P2(f64::INFINITY, f64::INFINITY);
        let mut hi = P2(f64::NEG_INFINITY, f64::NEG_INFINITY);
        for p in self.nodes.iter().flatten().chain(self.rings.iter().flatten()).chain(&self.snaps).chain(marks) {
            if !p.is_finite() {
                return None;
            }
            lo = P2(lo.0.min(p.0), lo.1.min(p.1));
            hi = P2(hi.0.max(p.0), hi.1.max(p.1));
        }
        (lo.0 <= hi.0).then_some([lo, hi])
    }

    pub(super) fn lend(&self, s: &mut Scene, id: Id, near: impl Fn(&[P2]) -> bool, focus: Option<[P2; 2]>) {
        // A detailed symbol can cover the cursor with only one edge.
        // Keep the entire segment if its box touches the pick area. Clipping
        // would move the midpoint and introduce endpoints that do not exist.
        let reaches = |a: P2, b: P2| {
            focus.is_none_or(|[lo, hi]| {
                !(a.0 < lo.0 && b.0 < lo.0 || a.0 > hi.0 && b.0 > hi.0 || a.1 < lo.1 && b.1 < lo.1 || a.1 > hi.1 && b.1 > hi.1)
            })
        };
        if let Some(nodes) = self.nodes {
            for (i, p) in nodes.into_iter().enumerate() {
                if !reaches(p, p) {
                    continue;
                }
                let kind = if i == 4 {
                    Kind::Centre
                } else if i % 2 == 0 {
                    Kind::Endpoint
                } else {
                    Kind::Midpoint
                };
                s.points.push((p, kind, Some(id)));
            }
        }
        for ring in &self.rings {
            s.ring(ring, Some(id), reaches);
        }
        for &p in &self.snaps {
            if reaches(p, p) && near(&[p]) {
                s.points.push((p, Kind::Endpoint, Some(id)));
            }
        }
        for stroke in &self.strokes {
            match stroke {
                Stroke::Line(pts) => {
                    for w in pts.windows(2) {
                        if reaches(w[0], w[1]) {
                            s.segment(w[0], w[1], Some(id));
                        }
                    }
                }
                Stroke::Point(p, kind) => {
                    if reaches(*p, *p) {
                        s.points.push((*p, *kind, Some(id)));
                    }
                }
                Stroke::Ring(ring) => s.ring(ring, Some(id), reaches),
            }
        }
    }
}

#[test]
fn cursor_limits_dense_component_projections_at_the_solved_point() {
    use serde_json::json;
    let view = 100000;
    let mut m = Model::new("Rows");
    let level = m.guid(view);
    m.objects.insert(
        "Board".into(),
        serde_json::from_value(json!({
            "types":{"Oak":{}},
            "symbols":[{"line":[[0,0],[120,0]]}]
        }))
        .unwrap(),
    );
    let mut ids = Vec::new();
    for y in 0..24 {
        let c: Component = serde_json::from_value(json!({"object":"Board","variant":"Oak","level":level,"at":[0,y*80]})).unwrap();
        ids.push(m.insert(Element::Component(c)));
    }
    let model = Arc::new(m);
    let mut cursor = Cursor::default();
    let options = Snaps::default();
    let from = [P2(-700., 0.)];
    let mut check = |at, square, avoid: &BTreeSet<Id>| {
        let reach = Reach { point: 5., line: 14. };
        let found = cursor.snap_without(&model, view, at, reach, &from, square, &options, &[], avoid);
        assert_eq!(found, super::snap_without(&model, view, at, reach, &from, square, &options, &[], avoid));
        assert_eq!(cursor.snap_without(&model, view, at, reach, &from, square, &options, &[], avoid), found);
        found
    };
    let empty = BTreeSet::new();
    let at = P2(120., 160.);
    assert_eq!(check(at, false, &empty).source, Some(ids[2]));
    assert_eq!(check(at, true, &empty).source, Some(ids[0]));
    assert_ne!(check(at, true, &BTreeSet::from([ids[0]])).source, Some(ids[0]));
    assert_eq!(check(P2(120., 320.), false, &empty).source, Some(ids[4]));
    // The full set was still ranked and cached. The next frame can
    // change the reach, exclusions and Shift without rebuilding it.
    assert_eq!(cursor.nearby.objects.len(), ids.len());
    let mut components = Components::new(&model);
    let mut kept = Vec::new();
    for id in ids.iter().copied() {
        let Some(Element::Component(c)) = model.elements.get(id) else { panic!("missing board") };
        if cursor.nearby.symbol(&model, id, c, &mut components).is_some() {
            kept.push(id);
        }
    }
    assert_eq!(kept, [ids[4]]);
    let p = P2(120., 320.);
    let reach = Reach { point: 5., line: 14. };
    assert!(cursor.last.is_some());
    assert_eq!(cursor.snap_without(&model, view, p, reach, &from, false, &Snaps::none(), &[], &empty).kind, Kind::Free);
    let lines = [(P2(120., 320.), P2(120., 450.))];
    cursor.snap_without(&model, view, p, reach, &from, false, &options, &lines, &empty);
    assert!(cursor.last.is_none());
    assert_eq!(cursor.snap_without(&model, view, p, reach, &from, false, &options, &[], &empty).source, Some(ids[4]));
    let other = Arc::new(Model::new("Empty"));
    assert_eq!(cursor.snap_without(&other, view, p, reach, &from, false, &options, &[], &empty).source, None);
}

#[test]
fn cursor_projection_bounds_cover_all_marks_and_both_snap_radii() {
    let s = Symbol {
        nodes: Some([P2(-80., 1.); 9]),
        rings: vec![vec![P2(-7., -4.), P2(4., 2.)]],
        snaps: vec![P2(75., 0.)],
        strokes: vec![Stroke::Point(P2(0., -13.), Kind::Anchor), Stroke::Ring(vec![P2(1., 9.)]), Stroke::Line(vec![P2(3., 21.)])],
        bounds: None,
    };
    assert_eq!(s.extent(), Some([P2(-80., -13.), P2(75., 21.)]));
    let mut scene = Scene { points: Vec::new(), lines: Vec::new(), walls: Vec::new(), curves: Vec::new(), chords: Vec::new(), cloud: None };
    let left = P2(-100., 2.);
    let right = P2(100., 2.);
    let outline = vec![right, P2(100., 70.), P2(-100., 70.), left];
    let detailed = Symbol {
        rings: vec![outline.clone()],
        strokes: vec![
            Stroke::Line(vec![P2(-90., 40.), P2(-90., 0.), P2(30., 0.)]),
            Stroke::Point(P2(10., 10.), Kind::Anchor),
            Stroke::Ring(outline),
        ],
        ..s
    };
    detailed.lend(&mut scene, 7, |_| true, Some([P2(-2., -2.), P2(2., 2.)]));
    // Both closing edges are nearest targets. The crossing stroke keeps
    // its original midpoint even though neither end is in reach.
    let closing = (left, right, Some(7));
    assert_eq!(scene.lines, [closing, (P2(-90., 0.), P2(30., 0.), Some(7)), closing]);
    assert_eq!(scene.curves.len(), 2);
    assert_eq!(scene.points.len(), 9);
    assert_eq!(scene.points[5], (P2(-30., 0.), Kind::Midpoint, Some(7)));
    for reach in [Reach { point: 20., line: 5. }, Reach { point: 2., line: 20. }] {
        let [lo, hi] = focus(P2(8., 9.), reach, &[], false).unwrap();
        assert!(lo.0 <= -12. && lo.1 <= -11. && hi.0 >= 28. && hi.1 >= 29.);
    }
}
