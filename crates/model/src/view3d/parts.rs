//! Display-only substitutions for a model view. The physical solids,
//! including inputs to quantity and boolean operations, use full detail.
use super::*;

pub fn for_view(m: &Model, among: Option<&BTreeSet<Id>>, joins: u32, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Vec<Solid>> {
    let mut out = Vec::new();
    by_batch(m, among, joins, cancelled, |s| out.extend(s))?;
    Some(out)
}

pub fn by_batch(
    m: &Model,
    among: Option<&BTreeSet<Id>>,
    joins: u32,
    cancelled: &(dyn Fn() -> bool + Sync),
    put: impl FnMut(Vec<Solid>),
) -> Option<()> {
    batches(m, among, joins, cancelled, m.model_options.model_parts(None), put)
}

pub fn section(m: &Model, joins: u32, cancelled: &(dyn Fn() -> bool + Sync)) -> Option<Made> {
    parts_and_extremes(m, None, joins, cancelled, m.model_options.model_parts(None))
}

pub fn with_components(
    m: &Model,
    elements: &[(Id, &Element)],
    index: Option<&walls::Index>,
    components: &mut crate::component_geometry::Components,
) -> Vec<Solid> {
    make_solids(m, elements, index, components, true, m.model_options.model_parts(None))
}

pub fn in_view(m: &Model, elements: &[(Id, &Element)], index: Option<&walls::Index>) -> Vec<Solid> {
    solids(m, elements, index, m.model_options.model_parts(None))
}

pub(super) fn solids(m: &Model, elements: &[(Id, &Element)], index: Option<&walls::Index>, parts: Parts) -> Vec<Solid> {
    make_solids(m, elements, index, &mut crate::component_geometry::Components::new(m), true, parts)
}

pub(super) fn sheet(out: &mut Vec<Solid>, owner: Id, (color, tex): (Rgb, u32), tris: Vec<[P3; 3]>, part: u32) {
    if !tris.is_empty() {
        out.push(Solid::Mesh { owner, color, tex, tris, caps: 0, round: false, shared: false, cut: false, vis: 0, part });
    }
}

pub(super) fn quad(out: &mut Vec<Solid>, owner: Id, paint: (Rgb, u32), [a, b, c, d]: [P3; 4], tag: u32) {
    sheet(out, owner, paint, vec![[a, b, c], [a, c, d]], tag)
}

/// Connect successive tread surfaces, including the first rise from the
/// lower floor and the last rise onto a landing or the upper floor.
fn risers(st: &crate::model::Stair, layout: &stairs::Layout, base: f64, each: f64) -> Vec<[P3; 3]> {
    let mut tris = Vec::new();
    let mut face = |mut a: P2, mut b: P2, down: P2, bottom: f64, top: f64| {
        if top <= bottom || a.dist(b) < 1e-6 {
            return;
        }
        if (b - a).perp().dot(down) > 0. {
            std::mem::swap(&mut a, &mut b);
        }
        let [p, q, r, s] = [[a.0, a.1, bottom], [b.0, b.1, bottom], [b.0, b.1, top], [a.0, a.1, top]];
        tris.extend([[p, q, r], [p, r, s]]);
    };
    if !st.sketch.is_empty() {
        for (i, step) in st.sketch.iter().enumerate() {
            let [a, b] = step.riser;
            let down = if let Some(next) = st.sketch.get(i + 1) {
                step.mid() - next.mid()
            } else if let Some(prev) = i.checked_sub(1).and_then(|j| st.sketch.get(j)) {
                prev.mid() - step.mid()
            } else {
                (a - b).perp()
            };
            let z = base + i as f64 * each;
            face(a, b, down, z, z + each);
        }
        return tris;
    }
    for run in &layout.runs {
        let offset = run.u.perp() * (run.width / 2.);
        for i in 0..run.risers {
            let step = (run.z.1 - run.z.0) / f64::from(run.risers);
            let at = run.start + run.u * (f64::from(i) * run.going());
            let z = run.z.0 + f64::from(i) * step;
            face(at + offset, at - offset, run.u * -1., z, z + step);
        }
    }
    // A spiral already has every riser. No pairwise tread search is
    // needed there, even when it turns through several revolutions.
    let extra;
    let nosings = if st.spiral.is_some() || layout.winders == 0 {
        &layout.nosings
    } else {
        extra = stairs::all_nosings(layout, each);
        &extra
    };
    for n in nosings {
        face(n.a, n.b, n.out, n.z - n.rise, n.z);
    }
    tris
}

pub(super) fn stair(out: &mut Vec<Solid>, m: &Model, id: Id, st: &crate::model::Stair, paint: (Rgb, u32)) {
    for ((_, layout), (_, base, rise)) in stairs::storeys(m, st).into_iter().zip(m.storeys(st)) {
        let faces = risers(st, &layout, base, m.flight_of(st, rise).1);
        sheet(out, id, paint, faces, u32::from(stairs::PartKind::Risers.tag()));
        for (kind, ring, z) in stairs::tread_surfaces(layout) {
            let tris = geom::triangulate(&ring).into_iter().map(|tri| tri.map(|i| [ring[i].0, ring[i].1, z])).collect();
            sheet(out, id, paint, tris, u32::from(kind.tag()));
        }
    }
}

pub(super) fn railing(out: &mut Vec<Solid>, m: &Model, id: Id, r: &crate::model::Railing) {
    let h = m.types.railing.get(&r.type_name).map_or_else(|| crate::model::RailingType::default().height, crate::railings::height);
    for stretch in stairs::railing(m, r).windows(2) {
        let [(a, z), (b, w)] = [stretch[0], stretch[1]];
        if a.dist(b) > 1e-6 {
            quad(out, id, (RAIL, 0), [[a.0, a.1, z], [b.0, b.1, w], [b.0, b.1, w + h], [a.0, a.1, z + h]], 0);
        }
    }
}
