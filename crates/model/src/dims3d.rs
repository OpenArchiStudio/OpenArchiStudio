//! What `dims3d` has for the crates below `openarchistudio-drawing`, which holds the rest of it.

use crate::model::Dimension3D;
use crate::model::Element;
use crate::model::Id;
use crate::model::Model;
use crate::model::Ref3;
use crate::view3d::P3;
use crate::view3d::add;
use crate::view3d::dot;
use crate::view3d::mul;
use crate::view3d::sub;
use crate::view3d::unit;

/// The foot of the square from `p` to the line through edge `e`.
fn foot(p: P3, [a, b]: [P3; 2]) -> P3 {
    let d = sub(b, a);
    let l = dot(d, d);
    if l <= 1e-12 { a } else { add(a, mul(d, dot(sub(p, a), d) / l)) }
}

pub fn dist(a: P3, b: P3) -> f64 {
    let d = sub(b, a);
    dot(d, d).sqrt()
}

/// The two points `d` measures between: its first reference's and its second's; to an edge, the foot of the square to it.
pub fn measured(d: &Dimension3D) -> (P3, P3) {
    ends(d.refs)
}

/// The two points a dimension of references `a` and `b` measures between, as [`measured`] says.
pub fn ends([a, b]: [Ref3; 2]) -> (P3, P3) {
    match (a.edge, b.edge) {
        (_, Some(e)) => (a.at, foot(a.at, e)),
        (Some(e), None) => (foot(b.at, e), b.at),
        (None, None) => (a.at, b.at),
    }
}

/// How long `d` is, mm.
pub fn length(d: &Dimension3D) -> f64 {
    let (p, q) = measured(d);
    dist(p, q)
}

#[derive(Clone, Copy)]
pub struct ObjectFrame {
    origin: P3,
    axes: [P3; 3],
    extent: [P3; 2],
}

impl ObjectFrame {
    pub(crate) fn new(m: &Model, c: &crate::model::Component, points: &[P3]) -> Option<Self> {
        let placed = m.component_placement(c);
        let mut axes = placed.axes;
        if c.mirrored {
            axes[1] = mul(axes[1], -1.)
        }
        let mut frame = Self { origin: placed.origin, axes, extent: [[0.; 3]; 2] };
        frame.extent = crate::view3d::bounds(points.iter().map(|&p| frame.local(p)))?;
        Some(frame)
    }
    /// The corners of the box round it in its own axes.
    pub fn corners(&self) -> [P3; 8] {
        std::array::from_fn(|k| self.world(std::array::from_fn(|i| self.extent[(k >> i) & 1][i])))
    }
    fn local(&self, p: P3) -> P3 {
        self.axes.map(|v| dot(v, sub(p, self.origin)))
    }
    fn world(&self, p: P3) -> P3 {
        self.axes.into_iter().zip(p).fold(self.origin, |pos, (v, t)| add(pos, mul(v, t)))
    }
}

pub struct HostGeometry {
    pub bounds: [P3; 2],
    pub frame: Option<ObjectFrame>,
}

type Bounds = std::collections::BTreeMap<Id, HostGeometry>;

/// A line or a fill is drawn in the axes of its view. Elevation values
/// are already in model millimetres, not coordinates on the layout.
fn drawing_axes(m: &Model, view: crate::ids::Guid) -> [P3; 2] {
    if let Some(Element::View3D(v)) = m.elements.get(view)
        && let Some(axes) = v.document.as_ref().and_then(|d| d.axes)
    {
        return axes;
    }
    [[1., 0., 0.], [0., 1., 0.]]
}

fn drawn_curve(e: &Element, key: crate::ids::Guid) -> Option<(crate::ids::Guid, &crate::curves::Curve)> {
    match e {
        Element::DetailLine(l) => Some((l.view, &l.curve)),
        Element::FilledRegion(r) => Some((r.view, &r.sketch.iter().find(|s| s.guid == key)?.curve)),
        _ => None,
    }
}

fn drawing_snap(m: &Model, e: &Element, owner: crate::ids::Guid, p: P3) -> Option<crate::model::WitnessAttachment> {
    let candidate = |view, line: crate::ids::Guid, curve: &crate::curves::Curve| {
        let [u, v] = drawing_axes(m, view);
        let q = crate::geom::P2(dot(p, u), dot(p, v));
        let (parameter, distance) = curve.nearest(q);
        let point = curve.at(parameter);
        (!line.is_nil() && distance <= 0.05 && point.dist(q) <= 0.05).then_some(crate::model::WitnessAttachment::Drawing {
            line,
            parameter,
            point,
        })
    };
    match e {
        Element::DetailLine(l) => candidate(l.view, owner, &l.curve),
        Element::FilledRegion(r) => r.sketch.iter().find_map(|s| candidate(r.view, s.guid, &s.curve)),
        _ => None,
    }
}

fn boundary_snap(f: &crate::model::Floor, q: crate::geom::P2) -> Option<crate::model::WitnessAttachment> {
    let mut ends = f.sketch.iter().filter(|s| !s.guid.is_nil()).flat_map(|s| [(s.guid, false, s.start()), (s.guid, true, s.end())]);
    let (line, end, vertex) = ends.find(|(_, _, v)| v.dist(q) <= 0.05)?;
    // Both edge identities must come from the original corner. Once edited,
    // a line passing through the same coordinates proves nothing.
    let mut others = ends.filter(|&(id, _, v)| id != line && v.dist(vertex) <= 1e-6);
    let adjacent = others.next().and_then(|(line, end, _)| others.next().is_none().then_some(crate::model::WitnessEdge { line, end }));
    Some(crate::model::WitnessAttachment::Boundary { line, end, vertex, adjacent, projection: None })
}

/// Station in the drawing, independent of movement towards the viewer.
/// A folded or sloping slab has no single horizontal silhouette edge.
fn slab_station(f: &crate::model::Floor, axis: crate::geom::P2) -> Option<f64> {
    if f.slope != 0. || !f.shape.is_empty() || (axis.dot(axis) - 1.).abs() >= 1e-8 {
        return None;
    }
    let (lo, hi) = f.boundary.iter().map(|&q| axis.dot(q)).fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), s| (lo.min(s), hi.max(s)));
    (hi - lo > 0.001).then_some((lo + hi) * 0.5)
}

impl HostGeometry {
    pub fn slab_midpoint(&self, f: &crate::model::Floor, axis: crate::geom::P2, p: P3) -> Option<crate::model::WitnessAttachment> {
        let station = slab_station(f, axis)?;
        if (station - axis.dot(crate::geom::P2(p[0], p[1]))).abs() >= 0.001 {
            return None;
        }
        let top = match self.bounds.map(|q| (q[2] - p[2]).abs() < 0.001) {
            [true, false] => false,
            [false, true] => true,
            _ => return None,
        };
        Some(crate::model::WitnessAttachment::SlabMidpoint { axis, station, top })
    }

    // Voids have no visible solid. A dimension can still refer to the
    // opening itself, including an arch without a frame or door leaf.
    pub(crate) fn without_solid(m: &Model, e: &Element) -> Option<Self> {
        let mut frame = None;
        let points: Vec<P3> = match e {
            Element::DetailLine(l) => [l.curve.start(), l.curve.end()].map(|p| [p.0, p.1, 0.]).to_vec(),
            Element::FilledRegion(r) => r.sketch.iter().flat_map(|s| [s.start(), s.end()]).map(|p| [p.0, p.1, 0.]).collect(),
            Element::Component(c) => {
                let points: Vec<_> = m.face_voids(c).into_iter().flatten().flatten().collect();
                frame = ObjectFrame::new(m, c, &points);
                points
            }
            Element::Window(o) | Element::Door(o) => {
                let placed = m.opening_placement(o)?;
                let mut points: Vec<_> = m.opening_voids(e).into_iter().flatten().flatten().collect();
                if points.is_empty() {
                    let dims = m.opening_type(e)?;
                    let depth = m.opening_depth_at(m.wall(o.host)?, o.offset);
                    for sx in [-0.5, 0.5] {
                        for sy in [-0.5, 0.5] {
                            for z in [0., dims.height] {
                                points.push(placed.place([sx * dims.width, sy * depth, z]));
                            }
                        }
                    }
                }
                let mut local = ObjectFrame { origin: placed.origin, axes: placed.axes, extent: [[0.; 3]; 2] };
                if local.axes[2][0].abs() < 1e-8 && local.axes[2][1].abs() < 1e-8 {
                    local.extent = crate::view3d::bounds(points.iter().map(|&p| local.local(p)))?;
                    frame = Some(local);
                }
                points
            }
            _ => return None,
        };
        let bounds = crate::view3d::bounds(points.into_iter())?;
        Some(Self { bounds, frame })
    }
}

impl HostGeometry {
    pub fn anchor(&self, m: &Model, element: crate::ids::Guid, p: P3) -> crate::model::DimensionHost {
        use crate::model::WitnessAttachment;
        // Match only the exact corner, never a nearby edge or a different
        // host. The sketch line keeps its identity across boundary edits.
        let attachment = match m.elements.get(element) {
            Some(Element::Floor(f)) => boundary_snap(f, crate::geom::P2(p[0], p[1])),
            Some(e @ (Element::DetailLine(_) | Element::FilledRegion(_))) => drawing_snap(m, e, element, p),
            Some(Element::Component(_) | Element::Door(_) | Element::Window(_)) => {
                self.frame.map(|frame| WitnessAttachment::Object { at: frame.local(p), extent: frame.extent })
            }
            _ => None,
        };
        crate::model::DimensionHost { element, bounds: self.bounds, attachment }
    }
}

fn axis_delta(point: f64, [old, end]: [f64; 2], [lo, hi]: [f64; 2]) -> f64 {
    let extent = end - old;
    let fraction = if extent > 1e-6 { ((point - old) / extent).clamp(0., 1.) } else { 0.5 };
    lo - old + fraction * (hi - lo - extent)
}

fn extent_delta(point: P3, [old, end]: [P3; 2], [lo, hi]: [P3; 2]) -> P3 {
    std::array::from_fn(|j| axis_delta(point[j], [old[j], end[j]], [lo[j], hi[j]]))
}

/// An elevation witness follows the same fraction of its host's height
/// as a dimension endpoint, without a second, fictitious reference.
pub fn spot_elevation(m: &Model, sp: &crate::model::Spot, boxes: &Bounds) -> f64 {
    let host = sp.host.and_then(|g| m.elements.id(g)).and_then(|id| boxes.get(&id));
    match (host, sp.projection.as_ref().and_then(|p| p.host_span)) {
        (Some(h), Some(before)) => sp.at.1 + axis_delta(sp.at.1, before, h.bounds.map(|p| p[2])),
        _ => sp.at.1,
    }
}

pub fn current_bounds<'a>(m: &Model, dims: impl Iterator<Item = &'a Dimension3D>) -> Bounds {
    let ids =
        dims.filter_map(|d| d.chain.as_deref()).flat_map(|c| c.anchors.iter().flatten()).filter_map(|a| m.elements.id(a.element)).collect();
    crate::view3d::witness_geometry(m, &ids)
}

// Keep the dimension line in its construction plane. Each moving snap
// changes just the measured component along that line.
pub fn resolved(m: &Model, d: &Dimension3D, boxes: &Bounds) -> Dimension3D {
    let mut live = d.clone();
    if let Some(chain) = &mut live.chain {
        let direction = chain.axis.unwrap_or_else(|| unit(sub(d.refs[1].at, d.refs[0].at)));
        for (i, key) in chain.anchors.iter().enumerate() {
            let Some(a) = key else { continue };
            use crate::model::WitnessAttachment;
            let Some(k) = m.elements.id(a.element) else { continue };
            let Some(h) = boxes.get(&k) else { continue };
            let point = chain.origins[i];
            let mut delta = extent_delta(point, a.bounds, h.bounds);
            match a.attachment {
                Some(WitnessAttachment::SlabMidpoint { axis, station, top }) => {
                    let Some(now) = m.elements.get(k).and_then(|e| match e {
                        Element::Floor(f) => slab_station(f, axis),
                        _ => None,
                    }) else {
                        chain.detached = true;
                        continue;
                    };
                    let along = axis * (now - station);
                    let side = usize::from(top);
                    delta = [along.0, along.1, h.bounds[side][2] - a.bounds[side][2]];
                }
                Some(pick @ (WitnessAttachment::WallVertex { point: before, .. } | WitnessAttachment::WallEnd { point: before, .. })) => {
                    let Some(q) = m.wall(k).and_then(|wall| match pick {
                        WitnessAttachment::WallVertex { key, .. } => wall.plan_vertex(key),
                        WitnessAttachment::WallEnd { end, .. } => Some(if end == crate::model::End::Start { wall.start } else { wall.end }),
                        _ => None,
                    }) else {
                        chain.detached = true;
                        continue;
                    };
                    delta[0] = q.0 - before.0;
                    delta[1] = q.1 - before.1;
                }
                Some(WitnessAttachment::Reference { face, end, point: before }) => {
                    use crate::model::Reference;
                    let r = Reference { point: end, ..Reference::line(a.element, face) };
                    let Ok((a, b)) = m.reference_geometry(&r) else {
                        chain.detached = true;
                        continue;
                    };
                    let shift = (a + b) * 0.5 - before;
                    delta[0] = shift.0;
                    delta[1] = shift.1;
                }
                Some(WitnessAttachment::Drawing { line, parameter, point: before }) => {
                    let Some((view, curve)) = m.elements.get(k).and_then(|e| drawn_curve(e, line)) else { continue };
                    let q = curve.at(parameter) - before;
                    let [u, v] = drawing_axes(m, view);
                    delta = add(mul(u, q.0), mul(v, q.1));
                }
                Some(WitnessAttachment::Boundary { line, end, vertex, adjacent, projection }) => {
                    let corner = |id, end| {
                        let Element::Floor(f) = m.elements.get(k)? else { return None };
                        let s = f.sketch.iter().find(|s| s.guid == id)?;
                        Some(if end { s.end() } else { s.start() })
                    };
                    let Some(q) = corner(line, end).or_else(|| adjacent.and_then(|edge| corner(edge.line, edge.end))) else {
                        // Hide only the resolved span. Undo can restore the original
                        // edge, and the saved dimension still carries both references.
                        chain.detached = true;
                        continue;
                    };
                    let moved = q - vertex;
                    let shift = projection.map_or(moved, |u| u * u.dot(moved));
                    delta[0] = shift.0;
                    delta[1] = shift.1;
                }
                Some(WitnessAttachment::Object { at, extent }) => {
                    if let Some(frame) = h.frame {
                        delta = sub(frame.world(add(at, extent_delta(at, extent, frame.extent))), point);
                    }
                }
                None => {}
            }
            chain.origins[i] = add(point, delta);
            live.refs[i].at = add(d.refs[i].at, mul(direction, dot(delta, direction)));
        }
    }
    if let Some(c) = &mut live.chain
        && c.retained_measure.is_some()
        && (dist(live.refs[0].at, live.refs[1].at) - length(d)).abs() > 0.001
    {
        c.retained_measure = None;
        c.full_span = false;
    }
    live
}

pub(crate) fn live_length(m: &Model, d: &Dimension3D) -> f64 {
    if d.chain.is_none() {
        return length(d);
    }
    length(&resolved(m, d, &current_bounds(m, std::iter::once(d))))
}
