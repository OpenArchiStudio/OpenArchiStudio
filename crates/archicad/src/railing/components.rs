//! Uniform, upright railings with placed library sections. A segment's
//! prototype records carry plausible dimensions too. Follow ownership links
//! and accept a row only when the native solver reproduces the placed axes.
use super::{Data, Id, Result, Session, construct, json, require, segment_fields};
use crate::{Params, Project, Records};
use openarchistudio_core::{
    geom::P2,
    model::{MAX_BALUSTERS, PartShape, PostKind, PostPart, RailPart, RailRole, RailingType, Transition},
    railings::{self, Ground, Piece, Which},
};
use std::collections::HashSet;

pub(crate) mod panels;

const POINT_TOLERANCE: f64 = 0.001;

// These are relation tags, not classes. A template with the same cross
// section as a placed component must never contribute an extra solid.
const POST: Id = 0x2c0e14c226e1d749ba4d91c32b747ffb;
const PATTERN: Id = 0x30a5613f5678014caeeb5f84c4a65512;
const BARS: Id = 0x8147c618d6e39e4c8c0654add42eb02d;

fn relation(v: Data<'_>, tag: Id, ids: &[Id]) -> Result<()> {
    let first = ids.first().ok_or("empty component list")?;
    let i = v.0.windows(16).position(|bytes| bytes == first.to_be_bytes()).ok_or("missing component position")?;
    let (begin, code) = if ids.len() == 1 { (i.checked_sub(17), 0x11) } else { (i.checked_sub(21), 1) };
    let begin = begin.ok_or("short railing link")?;
    require(v.byte(begin)? == code && v.id(begin + 1)? == tag, "wrong component relation")?;
    if ids.len() > 1 {
        require(v.int(begin + 17)? == ids.len(), "inconsistent component count")?;
        for (j, id) in ids.iter().enumerate().skip(1) {
            require(v.id(i + j * 16)? == *id, "inconsistent component order")?;
        }
    }
    Ok(())
}

// Optional components have independent revisions. Keep their version checks
// local: failing one must not abort the load of the owning path.
fn directory(v: Data<'_>, at: usize, words: usize) -> Result<usize> {
    require(v.short(at + 2)? == 3 && v.id(at + 6)? == v.id(0)? && v.short(at + 22)? == words, "railing component version table")?;
    match v.short(at)? {
        130 => Ok(0),
        131 if v.int(at + 24 + words * 2 + 16)? == 98 => Ok(words * 4 + 98),
        _ => Err("unknown railing component layout".into()),
    }
}

fn labelled(v: Data<'_>, class: usize) -> Result<usize> {
    let text = class + 74 + directory(v, class, 8)?;
    v.text(text)?;
    Ok(text + 4 + v.int(text)? * 2)
}

// A straight extension of the profile along the end stretch. Other returns,
// hooks and connector angles cannot be represented by an extra length.
fn extension(v: Data<'_>) -> Result<f64> {
    let at = labelled(v, 51)?;
    require(
        v.byte(at)? == 0
            && v.int(at + 1)? == 1
            && v.mm(at + 13)? == 0.
            && v.int(at + 21)? == 1
            && v.number(at + 25)? == 90.
            && v.bytes(at + 33, 20)? == [0; 20]
            && v.int(at + 53)? == 1
            && v.mm(at + 57)? == 0.
            && v.int(at + 65)? == 2
            && v.mm(at + 69)? == 0.
            && v.int(at + 77)? == 1,
        "unsupported rail termination",
    )?;
    let length = v.mm(at + 5)?;
    require(length > 0. && length <= openarchistudio_core::model::MAX_COORD, "invalid rail extension")?;
    Ok(length)
}

fn section_height(v: Data<'_>, handrail: bool) -> Result<f64> {
    let class = if handrail { 55 } else { 51 };
    let end = labelled(v, class)?;
    require(v.bytes(end, 5)? == [0; 5] && v.mm(end + 13)? == 0., "unsupported rail height or offset")?;
    v.mm(end + 5)
}

#[derive(Clone, PartialEq, Debug)]
struct Section {
    width: f64,
    depth: f64,
    shape: PartShape,
    material: String,
}

impl Section {
    fn new(width: f64, depth: f64, profile: f64) -> Result<Self> {
        require(width > 0. && depth > 0., "empty railing section")?;
        let shape = match profile {
            1. => PartShape::Rectangle,
            2. if width == depth => PartShape::Circle,
            _ => return Err("unsupported railing section".into()),
        };
        Ok(Self { width, depth, shape, material: String::new() })
    }

    fn finish(mut self, project: &Project<'_>, params: &Params, flag: &str, index: &str) -> Self {
        if params.get(flag) == 1.
            && params.has(index)
            && let Some(name) = project.surfaces.get(&(params.get(index) as usize))
        {
            self.material = name.clone();
        }
        self
    }

    fn upright(self, name: &str, offset: f64, kind: PostKind) -> PostPart {
        PostPart {
            name: name.into(),
            kind,
            offset,
            shape: self.shape,
            width: self.width,
            depth: self.depth,
            at_nodes: kind == PostKind::Post,
            material: self.material,
            ..PostPart::default()
        }
    }

    fn rail(self, name: &str, role: RailRole, offset: f64, height: f64) -> RailPart {
        RailPart {
            name: name.into(),
            role,
            offset,
            height,
            shape: self.shape,
            width: self.width,
            depth: self.depth,
            material: self.material,
            ..RailPart::default()
        }
    }
}

fn symbol(db: &Records, id: Id, kind: &str) -> Result<(P2, Params)> {
    let v = db.one(db.get(id), "object")?;
    require(db.link(v, kind)? == id, "ambiguous component owner")?;
    let p = Params::load(db, db.link(v, "part")?, "part")?;
    let [x, y] = v.point::<2>(129)?;
    Ok((P2(x, y), p))
}

fn upright(project: &Project<'_>, id: Id, kind: &str) -> Result<(P2, Section)> {
    let (xy, p) = symbol(project.db, id, kind)?;
    let part = Section::new(p.get("ac_postwidth"), p.get("ac_postthickness"), p.get("iprofile"))?;
    Ok((xy, part.finish(project, &p, "boverridepostsurface", "matpost")))
}

fn agree<T: PartialEq>(common: &mut Option<T>, value: T) -> Result<()> {
    require(common.as_ref().is_none_or(|first| *first == value), "varying railing component settings")?;
    *common = Some(value);
    Ok(())
}

#[derive(Default)]
struct Row {
    transition: Transition,
    posts: Vec<P2>,
    post: Option<Section>,
    bars: Vec<P2>,
    bar: Option<Section>,
    rails: Option<Vec<RailPart>>,
    ends: Vec<(usize, Id, f64)>,
    uncertain_links: bool,
    offset: Option<f64>,
    spacing: Option<f64>,
    start: Option<f64>,
}

// Compare every centre against the actual native output. This also keeps
// uneven sets, omitted posts, other offsets and unsupported patterns out.
fn check_centres(actual: &[P2], expected: &[P2]) -> Result<()> {
    require(
        actual.len() == expected.len() && actual.iter().zip(expected).all(|(p, q)| p.dist(*q) <= POINT_TOLERANCE),
        "different upright positions",
    )
}

fn post_link(v: Data<'_>, depth: f64) -> Result<bool> {
    let at = labelled(v, 51)?;
    Ok(v.byte(at)? == 0
        && v.short(at + 1)? == 2
        && v.int(at + 3)? == 0
        && v.int(at + 7)? == u32::MAX as usize
        && v.mm(at + 11)? == 0.
        && v.mm(at + 19)? == depth / 2.
        && v.byte(at + 27)? == 0)
}

fn bar_link(v: Data<'_>, clearance: Option<f64>) -> Result<bool> {
    let at = labelled(v, 51)?;
    Ok(v.byte(at)? == 0 && v.short(at + 1)? == 1 && Some(v.mm(at + 3)?) == clearance)
}

// In this layout slots 0 and -1 attach the post to the cap and the
// base. The infill spans slots 2 and 3. The second rail is measured at
// its centre, the handrail at its top. Keep both live height references.
fn link_uprights(post: &mut PostPart, bar: &mut PostPart, rails: &[RailPart], clearance: f64) {
    // Native order groups the handrail before the intermediate rails.
    let [top, hand, _, upper] = rails else { return };
    if top.depth != post.depth
        || (top.height - hand.height - clearance).abs() > POINT_TOLERANCE
        || upper.height >= hand.height
        || top.shape != PartShape::Circle
        || bar.shape != PartShape::Circle
        || post.shape != PartShape::Circle
    {
        return;
    }
    post.top_offset = top.depth / 2.;
    bar.bottom = Some(upper.name.clone());
    bar.bottom_offset = -upper.depth / 2.;
    bar.top = Some(hand.name.clone());
    bar.top_offset = hand.depth;
}

fn native_type(s: &Session, row: Row, line: Vec<(P2, f64)>, height: f64) -> Result<RailingType> {
    let offset = row.offset.ok_or("missing railing offset")?;
    let mut post = row.post.ok_or("missing post")?.upright("Post", offset, PostKind::Post);
    let mut bar = row.bar.ok_or("missing baluster")?.upright("Baluster", offset, PostKind::Baluster);
    bar.spacing = row.spacing.ok_or("missing baluster spacing")?;
    let rails = row.rails.ok_or("missing rails")?;
    let top = rails.first().ok_or("missing top rail")?;
    let start = row.start.ok_or("unknown baluster base")?;
    require(start >= 0. && start < height - top.depth, "invalid baluster height")?;
    post.top = Some(top.name.clone());
    bar.top = Some(top.name.clone());
    bar.bottom_offset = start;
    if !row.uncertain_links {
        link_uprights(&mut post, &mut bar, &rails, start);
    }
    let t = RailingType { height, rails, posts: vec![post, bar], transition: row.transition, ..RailingType::default() };
    railings::check_type(&s.model, "railing", &t)?;
    let length = line.windows(2).map(|w| w[0].0.dist(w[1].0)).sum();
    railings::check_count("railing", &t, length)?;
    railings::check_node_row("railing", &t, &line, false)?;
    let mut posts = Vec::new();
    let mut bars = Vec::new();
    for piece in railings::build(&t, line, &Ground::none(), false) {
        let Which::Post(i) = piece.which else { continue };
        let centre = match piece.piece {
            Piece::Tube(g) => P2(g.a[0], g.a[1]),
            Piece::Prism(ring, _, _) if ring.len() == 4 => (ring[0] + ring[2]) * 0.5,
            _ => return Err("unsupported upright geometry".into()),
        };
        if i == 0 {
            posts.push(centre);
        } else {
            bars.push(centre);
        }
    }
    check_centres(&posts, &row.posts)?;
    check_centres(&bars, &row.bars)?;
    Ok(t)
}

fn insert(s: &mut Session, t: &RailingType) -> Result<String> {
    let stem = if t.panel.is_some() { format!("Panel railing {} mm", t.height) } else { format!("Railing with posts {} mm", t.height) };
    let mut name = stem.clone();
    let mut i = 1;
    while let Some(old) = s.model.types.railing.get(&name) {
        if old == t {
            return Ok(name);
        }
        i += 1;
        name = format!("{stem} ({i})");
    }
    let mut spec = json!({"category":"railing","name":name,"height":t.height,"rails":t.rails,"posts":t.posts,"transition":t.transition});
    if let Some(panel) = &t.panel {
        spec["spacing"] = json!(t.spacing);
        spec["panel"] = json!(panel);
    }
    construct(s, "type", &spec)?;
    Ok(name)
}

fn posts(project: &Project<'_>, row: &mut Row, node: Id, vertical: bool) -> Result<()> {
    let db = project.db;
    let ids = db.many(db.get(node), "post");
    if vertical {
        let [prototype] = ids.as_slice() else { return Err("multiple posts at a step".into()) };
        return require(db.many(db.get(*prototype), "post").is_empty(), "placed step post");
    }
    let &[prototype, id] = ids.as_slice() else { return Err("missing node post".into()) };
    relation(db.get(node), POST, &[id])?;
    let placed = db.get(id);
    require(
        db.link(placed, "railing-node")? == node && db.link(placed, "post")? == prototype && db.link(db.get(prototype), "post")? == id,
        "ambiguous post pair",
    )?;
    let (xy, section) = upright(project, id, "post")?;
    row.uncertain_links |= !post_link(placed, section.depth).unwrap_or(false);
    agree(&mut row.post, section)?;
    row.posts.push(xy);
    Ok(())
}

fn baluster_row(v: Data<'_>) -> Result<(f64, f64)> {
    let extra = directory(v, 49, 7)?;
    // Only the observed vertical attachment layout and equal distribution
    // mode. The spacing is also checked independently against placed centres.
    require(
        v.short(149 + extra)? == 2
            && v.int(151 + extra)? == 2
            && v.int(155 + extra)? == 3
            && v.mm(159 + extra)? == 0.
            && v.int(182 + extra)? == 2,
        "unsupported baluster attachments or spacing",
    )?;
    Ok((v.mm(167 + extra)?, v.mm(186 + extra)?))
}

fn bars(project: &Project<'_>, row: &mut Row, segment: Id) -> Result<()> {
    let db = project.db;
    let ids = db.many(db.get(segment), "pattern");
    let &[prototype, id] = ids.as_slice() else { return Err("unsupported railing pattern".into()) };
    relation(db.get(segment), PATTERN, &[id])?;
    let placed = db.get(id);
    require(db.link(placed, "railing-segment")? == segment && db.link(placed, "pattern")? == prototype, "unconfirmed railing pattern")?;
    for kind in ["panel", "inner-post"] {
        let part = db.one(placed, kind)?;
        require(db.link(part, "pattern")? == id && db.one(part, "object")?.point::<2>(129)? == [0., 0.], "additional placed infill")?;
    }
    let sets = db.many(placed, "baluster-set");
    require(sets.len() == 2, "unsupported baluster rows")?;
    let mut pattern = None;
    for key in sets {
        let set = db.get(key);
        require(db.link(set, "pattern")? == id, "foreign baluster set")?;
        let (start, spacing) = baluster_row(set)?;
        agree(&mut row.start, start)?;
        agree(&mut row.spacing, spacing)?;
        let bars = db.many(set, "baluster");
        if !bars.is_empty() {
            relation(set, BARS, &bars)?;
            require(pattern.replace((key, bars)).is_none(), "overlapping rows")?;
        }
    }
    if let Some((key, bars)) = pattern {
        require((row.bars.len() + bars.len() + row.posts.len()) as f64 <= MAX_BALUSTERS, "oversized baluster row")?;
        for id in bars {
            require(db.link(db.get(id), "baluster-set")? == key, "foreign baluster")?;
            let (xy, section) = upright(project, id, "baluster")?;
            row.uncertain_links |= !bar_link(db.get(id), row.start).unwrap_or(false);
            agree(&mut row.bar, section)?;
            row.bars.push(xy);
        }
    }
    Ok(())
}

const GROUPS: [(&str, &str, &str); 3] =
    [("toprail", "toprail-end", "toprail-link"), ("handrail", "handrail-end", "handrail-link"), ("rail", "rail-end", "rail-link")];

// A change of level can belong just to the last post. The rail ends on the
// preceding node in that case. Its sibling on the vertical span is a template.
// The native transition applies to the whole type, so don't split a second
// joint, nor infer an end from an empty segment alone.
fn terminal_break(nodes: &[Id], line: &[(P2, f64)], many: impl Fn(Id, &str) -> Vec<Id>) -> bool {
    let [.., from, cut, last] = nodes else { return false };
    let [body @ .., (a, za), (b, zb)] = line else { return false };
    if nodes.len() != line.len()
        || a.dist(*b) >= 1e-6
        || (za - zb).abs() <= 1.
        || line[..=body.len()].windows(2).any(|p| p[0].0.dist(p[1].0) <= 1. + 1e-9)
    {
        return false;
    }
    let incoming = many(*from, "railing-segment");
    let vertical = many(*cut, "railing-segment");
    let ([incoming], [vertical]) = (incoming.as_slice(), vertical.as_slice()) else { return false };
    let mut confirmed = false;
    for (kind, ends, links) in GROUPS {
        let placed = |rail| !many(rail, ends).is_empty() || !many(rail, links).is_empty();
        if many(*vertical, kind).into_iter().any(placed)
            || [(*cut, links), (*last, links), (*last, ends)]
                .into_iter()
                .any(|(node, tag)| many(node, tag).into_iter().any(|joint| !many(joint, kind).is_empty()))
        {
            return false;
        }
        let mut active: HashSet<_> = many(*incoming, kind).into_iter().filter(|&rail| placed(rail)).collect();
        for end in many(*cut, ends) {
            let rails = many(end, kind);
            if rails.is_empty() {
                continue;
            }
            let [rail] = rails.as_slice() else { return false };
            if !active.remove(rail) || many(end, "railing-node") != [*cut] || !many(*rail, ends).contains(&end) {
                return false;
            }
            confirmed = true;
        }
        if !active.is_empty() {
            return false;
        }
    }
    confirmed
}

// Follow only reciprocal links from the placed rail, never the end
// prototypes on the node. Save its index after sorting the profiles.
fn terminal(db: &Records, element: Id, kind: &str, end_kind: &str, tail: Id) -> Option<(Id, f64)> {
    let v = db.get(tail);
    let node = db.link(v, "railing-node").ok()?;
    if db.link(v, kind).ok()? != element || !db.many(db.get(node), end_kind).contains(&tail) {
        return None;
    }
    Some((node, extension(v).ok()?))
}

fn apply_extensions(row: &mut Row, nodes: &[Id]) {
    let nodes = match (row.transition, nodes) {
        (Transition::Separate, [used @ .., _]) => used,
        _ => nodes,
    };
    let (Some(rails), [first, .., last]) = (&mut row.rails, nodes) else { return };
    for (index, r) in rails.iter_mut().enumerate() {
        let length = |node| {
            let mut candidates = row.ends.iter().filter(|(i, id, _)| *i == index && id == node);
            let d = candidates.next()?.2;
            candidates.next().is_none().then_some(d)
        };
        r.extend_start = length(first).unwrap_or_default();
        r.extend_end = length(last).unwrap_or_default();
        r.extend_along = r.extend_start > 0. || r.extend_end > 0.;
    }
}

fn rail_group(project: &Project<'_>, segment: Id, owner: P2, offset: f64, height: f64, row: &mut Row) -> Result<Vec<RailPart>> {
    let db = project.db;
    let mut result = Vec::new();
    for (kind, ends, links) in GROUPS {
        let mut group = Vec::new();
        for id in db.many(db.get(segment), kind) {
            let v = db.get(id);
            let joints = db.many(v, ends).len() + db.many(v, links).len();
            if joints == 0 {
                continue;
            }
            require(joints == 2 && db.link(v, "railing-segment")? == segment, "unconfirmed rail ends")?;
            let (origin, params) = symbol(db, id, kind)?;
            require(origin.dist(owner) <= POINT_TOLERANCE, "shifted rail")?;
            let part = Section::new(params.get("ac_railwidth"), params.get("ac_railheight"), params.get("iprofile"))?;
            let (label, role, z) = match kind {
                "toprail" => ("Top Rail", RailRole::Top, height),
                "handrail" => ("Handrail", RailRole::Handrail, section_height(v, true)?),
                _ => ("Rail", RailRole::Intermediate, section_height(v, false)?),
            };
            let reference = params.get("ac_rail_boundingbox_top");
            row.uncertain_links |=
                if kind == "rail" { part.shape != PartShape::Rectangle || reference != part.depth / 2. } else { reference != 0. };
            let z = z + reference;
            require(z > 0. && z <= height, "unsupported rail anchor")?;
            group.push((id, part.finish(project, &params, "boverriderailsurface", "matrail").rail(label, role, offset, z)));
        }
        if kind == "toprail" {
            require(group.len() == 1 && group[0].1.height == height, "missing top rail")?;
        }
        row.uncertain_links |= if kind == "rail" { group.len() != 2 || group[0].1.height >= group[1].1.height } else { group.len() != 1 };
        group.sort_by(|a, b| a.1.height.total_cmp(&b.1.height));
        if group.len() > 1 {
            require(group.windows(2).all(|pair| pair[0].1.height != pair[1].1.height), "multiple rails at one height")?;
            for (i, (_, p)) in group.iter_mut().enumerate() {
                p.name = format!("{} {}", p.name, i + 1);
            }
        }
        for (id, part) in group {
            if kind != "rail" {
                for e in db.many(db.get(id), ends) {
                    if let Some((node, length)) = terminal(db, id, kind, ends, e) {
                        row.ends.push((result.len(), node, length));
                    }
                }
            }
            result.push(part);
        }
    }
    Ok(result)
}

fn placed(project: &Project<'_>, nodes: &[Id], segments: &[Id], path: &[[f64; 2]], height: f64) -> Result<Row> {
    let db = project.db;
    let mut row = Row::default();
    let mut segments: HashSet<_> = segments.iter().copied().collect();
    require(path.len() == nodes.len() && path.len() == segments.len() + 1 && (path.len() as f64) <= MAX_BALUSTERS, "railing path extent")?;
    for (i, &node) in nodes.iter().enumerate() {
        let Some(next) = path.get(i + 1) else {
            posts(project, &mut row, node, false)?;
            break;
        };
        // The segment list need not be in walking order. A node owns its outgoing segment.
        let id = db.link(db.get(node), "railing-segment")?;
        let v = db.get(id);
        require(segments.remove(&id) && db.link(v, "railing-node")? == node, "unconfirmed outgoing segment")?;
        let at = segment_fields(v)?;
        require(
            v.mm(at + 16)? == 0.
                && [v.number(at + 24)?, v.number(at + 32)?].iter().all(|a| (*a - std::f64::consts::FRAC_PI_2).abs() < 1e-8),
            "raised or tilted railing segment",
        )?;
        let here = P2(path[i][0], path[i][1]);
        let direction = P2(next[0], next[1]) - here;
        let vertical = direction.length() < 1e-6;
        posts(project, &mut row, node, vertical)?;
        if vertical {
            require(db.many(v, "pattern").len() == 1, "infill at a vertical transition")?;
            continue;
        }
        let owner = *row.posts.last().ok_or("missing post centre")?;
        let offset = v.mm(at + 8)?;
        let cross = direction.unit().cross(owner - here);
        require((cross.abs() - offset.abs()).abs() <= POINT_TOLERANCE, "unconfirmed segment offset")?;
        let offset = offset.abs().copysign(cross);
        agree(&mut row.offset, offset)?;
        let rails = rail_group(project, id, owner, offset, height, &mut row)?;
        agree(&mut row.rails, rails)?;
        bars(project, &mut row, id)?;
    }
    Ok(row)
}

pub(crate) fn component_type(
    project: &mut Project<'_>,
    nodes: &[Id],
    segments: &[Id],
    path: &[[f64; 2]],
    offsets: &[f64],
    height: f64,
) -> Result<Option<String>> {
    let t = placed(project, nodes, segments, path, height).and_then(|mut row| {
        let line: Vec<_> = path.iter().zip(offsets).map(|(&[x, y], &z)| (P2(x, y), z)).collect();
        if terminal_break(nodes, &line, |id, kind| project.db.many(project.db.get(id), kind)) {
            row.transition = Transition::Separate;
        }
        apply_extensions(&mut row, nodes);
        native_type(&project.session, row, line, height)
    });
    let Ok(t) = t else { return Ok(None) };
    insert(&mut project.session, &t).map(Some)
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::model::{Element, Model};

    fn component(revision: u16, base: usize, count: usize, text: &str, z: f64) -> Vec<u8> {
        let mut v = vec![0; base + 74];
        v[base..base + 2].copy_from_slice(&revision.to_le_bytes());
        v[base + 2] = 3;
        v[base + 22] = count as u8;
        if revision == 131 {
            v[base + 24 + count * 2 + 16] = 98;
            v.resize(v.len() + count * 4 + 98, 0);
        }
        v.extend((text.encode_utf16().count() as u32).to_le_bytes());
        v.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        v.extend([0; 5]);
        v.extend(z.to_le_bytes());
        v.extend(0.0f64.to_le_bytes());
        v
    }

    #[test]
    fn railing_components_distinguish_placements_from_templates_and_check_counts() {
        let ids = [0x7523de1978194ec982210987145a97ae_u128, 0x0feb413c23334fa69067781de9f5add8];
        let mut bytes = vec![1];
        bytes.extend(BARS.to_be_bytes());
        bytes.extend(2u32.to_le_bytes());
        bytes.extend(ids.iter().flat_map(|id| id.to_be_bytes()));
        assert!(relation(Data(&bytes), BARS, &ids).is_ok());
        assert!(relation(Data(&bytes), POST, &ids).is_err());
        assert!(relation(Data(&bytes), BARS, &ids[..1]).is_err());
        bytes[17] = 3;
        assert!(relation(Data(&bytes), BARS, &ids).is_err());
        for (revision, extra) in [(130_u16, 0), (131, 126)] {
            let mut row = vec![0; 194 + extra];
            row[49..51].copy_from_slice(&revision.to_le_bytes());
            row[51] = 3;
            row[71] = 7;
            if revision == 131 {
                row[103] = 98;
            }
            for (at, value) in [(149, 2), (151, 2), (155, 3), (182, 2)] {
                row[at + extra] = value;
            }
            row[167 + extra..175 + extra].copy_from_slice(&0.085f64.to_le_bytes());
            row[186 + extra..194 + extra].copy_from_slice(&0.135f64.to_le_bytes());
            assert_eq!(baluster_row(Data(&row)).unwrap(), (85., 135.));
            row[182 + extra] = 1;
            assert!(baluster_row(Data(&row)).is_err());
        }
    }

    #[test]
    fn railing_components_follow_the_component_directory_and_variable_name() {
        for revision in [130, 131] {
            for name in ["", "bar", "Пролёт №3"] {
                for (hand, base) in [(true, 55), (false, 51)] {
                    let mut data = component(revision, base, 8, name, 0.835);
                    assert_eq!(section_height(Data(&data), hand).unwrap(), 835.);
                    data[base + 22] = 6;
                    assert!(section_height(Data(&data), hand).is_err());
                }
            }
        }
        assert!(Section::new(22., 20., 2.).is_err());
        assert!(Section::new(0., 20., 1.).is_err());
        assert!(Section::new(10., 10., 3.).is_err());
    }

    fn sample() -> (Row, Vec<(P2, f64)>) {
        let post = Section::new(44., 44., 2.).unwrap();
        let bar = Section::new(16., 16., 2.).unwrap();
        let off = -30.;
        let rails = vec![
            post.clone().rail("Top Rail", RailRole::Top, off, 960.),
            Section::new(20., 15., 1.).unwrap().rail("Rail", RailRole::Intermediate, off, 108.),
        ];
        let row = Row {
            transition: Transition::Continuous,
            posts: vec![P2(0., off), P2(360., off), P2(540., off)],
            bars: vec![P2(120., off), P2(240., off), P2(450., off)],
            post: Some(post),
            bar: Some(bar),
            spacing: Some(130.),
            start: Some(108.),
            offset: Some(off),
            rails: Some(rails),
            ends: Vec::new(),
            uncertain_links: false,
        };
        (row, vec![(P2(0., 0.), 0.), (P2(360., 0.), 180.), (P2(540., 0.), 180.)])
    }

    #[test]
    fn railing_components_bind_straight_extensions_to_the_two_active_nodes() {
        for revision in [130, 131] {
            let mut bytes = component(revision, 51, 8, "Edge β", 0.185);
            let at = bytes.len() - 21;
            bytes.resize(at + 81, 0);
            for (p, n) in [(1, 1), (21, 1), (53, 1), (65, 2), (77, 1)] {
                bytes[at + p] = n;
            }
            bytes[at + 25..at + 33].copy_from_slice(&90f64.to_le_bytes());
            assert_eq!(extension(Data(&bytes)).unwrap(), 185.);
            bytes[at + 21] = 3;
            assert!(extension(Data(&bytes)).is_err());
            assert!(extension(Data(&bytes[..at + 5])).is_err());
        }
        let (mut row, _) = sample();
        row.ends = vec![(0, 1, 125.), (0, 3, 200.), (0, 4, 50.), (1, 1, 40.), (1, 1, 45.)];
        row.transition = Transition::Separate;
        apply_extensions(&mut row, &[1, 2, 3, 4]);
        let rails = row.rails.unwrap();
        assert_eq!((rails[0].extend_start, rails[0].extend_end), (125., 200.));
        assert!(rails[0].extend_along);
        assert!(!rails[1].extend_along);
    }

    #[test]
    fn railing_components_keep_uprights_attached_to_the_confirmed_profiles() {
        for revision in [130, 131] {
            let mut bytes = component(revision, 51, 8, "P", 0.);
            let at = bytes.len() - 21;
            bytes.resize(at + 28, 0);
            bytes[at + 1] = 2;
            bytes[at + 7..at + 11].copy_from_slice(&u32::MAX.to_le_bytes());
            bytes[at + 19..at + 27].copy_from_slice(&0.022f64.to_le_bytes());
            assert!(post_link(Data(&bytes), 44.).unwrap());
            assert!(!post_link(Data(&bytes), 40.).unwrap());
            bytes[at + 1] = 1;
            bytes[at + 3..at + 11].copy_from_slice(&0.108f64.to_le_bytes());
            assert!(bar_link(Data(&bytes), Some(108.)).unwrap());
            assert!(!bar_link(Data(&bytes), Some(98.)).unwrap());
        }
        let make = |uncertain| {
            let (mut row, line) = sample();
            let rails = row.rails.as_mut().unwrap();
            rails.insert(1, Section::new(32., 28., 1.).unwrap().rail("Grip", RailRole::Handrail, -30., 852.));
            rails.push(Section::new(22., 14., 1.).unwrap().rail("Upper", RailRole::Intermediate, -30., 227.));
            row.uncertain_links = uncertain;
            let t = native_type(&Session::new(), row, line.clone(), 960.).unwrap();
            (t, line)
        };
        let (mut t, line) = make(false);
        let visible = openarchistudio_core::model_options::RailingParts {
            top_rail: false,
            rails: false,
            posts: false,
            inner_posts: false,
            balusters: false,
            panels: false,
            ..Default::default()
        };
        let parts = railings::build(&t, line.clone(), &Ground::none(), false);
        let grips: Vec<_> = parts.iter().filter(|p| visible.shows(p.symbol)).collect();
        assert!(!grips.is_empty() && grips.iter().all(|p| p.which == Which::Rail(1)));
        let heights = |t: &RailingType, which| {
            let parts = railings::build(t, line.clone(), &Ground::none(), false);
            let Piece::Tube(g) = &parts.iter().find(|p| p.which == Which::Post(which)).unwrap().piece else { panic!("no upright") };
            (g.a[2], g.b[2])
        };
        assert_eq!(heights(&t, 0), (0., 938.));
        assert_eq!(heights(&t, 1), (280., 912.));
        t.rails[1].height -= 15.;
        t.rails[3].height += 30.;
        assert_eq!(heights(&t, 1), (310., 897.));
        let (fallback, _) = make(true);
        assert!(fallback.posts[1].bottom.is_none());
        assert_eq!(fallback.posts[0].top_offset, 0.);
    }

    #[test]
    fn railing_components_reject_unconfirmed_spacing_sections_and_post_positions() {
        let s = Session::new();
        let (mut row, line) = sample();
        row.bars.pop();
        assert!(native_type(&s, row, line, 960.).is_err());
        let (mut row, line) = sample();
        row.posts[1].0 += 1.;
        assert!(native_type(&s, row, line, 960.).is_err());
        let (mut row, line) = sample();
        row.spacing = Some(190.);
        assert!(native_type(&s, row, line, 960.).is_err());
        let (mut row, _) = sample();
        assert!(agree(&mut row.bar, Section::new(18., 18., 2.).unwrap()).is_err());
    }

    #[test]
    fn railing_components_terminal_step_requires_reciprocal_ends_for_every_rail() {
        let mut line = vec![(P2(0., 0.), 0.), (P2(320., 0.), 0.), (P2(320., 0.), -85.)];
        let records = |id, kind: &str| match (id, kind) {
            (1, "railing-segment") => vec![4],
            (2, "railing-segment") => vec![5],
            (4, "toprail") => vec![6],
            (5, "toprail") => vec![7],
            (6, "toprail-end") => vec![8, 9],
            (2, "toprail-end") => vec![9],
            (9, "toprail") => vec![6],
            (9, "railing-node") => vec![2],
            _ => vec![],
        };
        assert!(terminal_break(&[1, 2, 3], &line, records));
        for (id, tag, replacement) in [
            (2, "toprail-end", vec![]),
            (9, "railing-node", vec![3]),
            (6, "toprail-end", vec![8, 10]),
            (7, "toprail-link", vec![10]),
            (4, "toprail", vec![6, 11]),
        ] {
            assert!(!terminal_break(&[1, 2, 3], &line, |i, key| match (i, key) {
                (11, "toprail-link") => vec![10],
                _ if i == id && key == tag => replacement.clone(),
                _ => records(i, key),
            }));
        }
        line.insert(0, (P2(0., 0.), 40.));
        assert!(!terminal_break(&[12, 1, 2, 3], &line, records));
    }

    #[test]
    fn railing_components_terminal_step_preserves_post_base_and_rail_top_after_reload() {
        let mut s = Session::new();
        let (mut row, mut line) = sample();
        row.transition = Transition::Separate;
        line.push((P2(540., 0.), 110.));
        let t = native_type(&s, row, line, 960.).unwrap();
        let name = insert(&mut s, &t).unwrap();
        let reply =
            construct(&mut s, "railing", &json!({"type":name,"path":[[0,0],[360,0],[540,0],[540,0]],"node_offsets":[0,180,180,110]}))
                .unwrap();
        let source = 0x992d73abc63e42fe81bcbe1808734539;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty());
        assert_eq!(m.types.railing[&name], t);
        let Some(Element::Railing(r)) = m.elements.get(crate::native_guid(source)) else { panic!("missing railing") };
        let parts = railings::parts(&m, r);
        let posts: Vec<_> = parts.iter().filter(|p| p.which == Which::Post(0)).collect();
        assert_eq!(posts.len(), 3);
        let Piece::Tube(g) = &posts[2].piece else { panic!("missing final post") };
        assert_eq!((g.a[2], g.b[2]), (110., 180. + 960. - 44.));
        let top = parts.iter().find(|p| p.which == Which::Rail(0)).unwrap();
        let Piece::Sweep { path, .. } = &top.piece else { panic!("missing top rail") };
        assert_eq!(path.last(), Some(&[540., -30., 180. + 960. - 22.]));
    }

    #[test]
    fn railing_components_round_trip_as_one_editable_native_row() {
        let mut s = Session::new();
        let (mut row, line) = sample();
        row.ends = vec![(0, 1, 75.), (0, 3, 170.)];
        apply_extensions(&mut row, &[1, 2, 3]);
        let t = native_type(&s, row, line, 960.).unwrap();
        assert_eq!((t.rails[0].extend_along, t.rails[0].extend_start, t.rails[0].extend_end), (true, 75., 170.));
        let name = insert(&mut s, &t).unwrap();
        assert_eq!(insert(&mut s, &t).unwrap(), name);
        let reply = construct(&mut s, "railing", &json!({"type":name,"path":[[0,0],[360,0],[540,0]],"node_offsets":[0,180,180]})).unwrap();
        let source = 0x43f300afe05c9d51cdca2af010005680;
        crate::identify(&mut s, &reply, source).unwrap();
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left_out.is_empty());
        assert_eq!(m.types.railing[&name], t);
        assert_eq!((t.rails[0].role, t.rails[1].role), (RailRole::Top, RailRole::Intermediate));
        let key = crate::native_guid(source);
        let count = |m: &Model| {
            let Some(Element::Railing(r)) = m.elements.get(key) else { panic!("missing railing") };
            railings::parts(m, r).iter().filter(|p| p.which == Which::Post(1)).count()
        };
        assert_eq!(count(&m), 3);
        let mut posts = t.posts.clone();
        posts[1].spacing = 220.;
        s.execute("type", &json!({"category":"railing","name":name,"posts":posts})).unwrap();
        assert_eq!(count(&s.model), 1);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(count(&s.model), 3);
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(count(&s.model), 1);
    }
}
