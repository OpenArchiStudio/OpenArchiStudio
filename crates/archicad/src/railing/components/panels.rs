//! Panel infill carried by pattern instances. The pattern, inner post
//! and panel templates are interleaved with their placements. A profile
//! owns the two clipped edges of the installed panel in project space.
use super::*;
use crate::railing::placements;
use openarchistudio_core::model::{PanelPart, RailingPartEdit};

const PANEL: Id = 0x18ff3c660fc9e54f8c99d103d5e704db;
const INNER: Id = 0xb5de3fc11fd1544c9deb1d0990abf7ec;
type Profile = [[f64; 3]; 4];

pub(crate) struct Imported {
    pub name: String,
    pub edits: Vec<RailingPartEdit>,
    pub note: &'static str,
}

fn profile(v: Data<'_>) -> Result<Profile> {
    require(
        v.0.len() == 616
            && v.short(39)? == 1026
            && v.short(41)? == 531
            && v.int(48)? == 2
            && v.int(110)? == 2
            && v.int(192)? == 4
            && v.int(358)? == 4,
        "unsupported panel profile",
    )?;
    let corners = [v.point(52)?, v.point(76)?, v.point(138)?, v.point(114)?];
    // Both polygon lists must describe just this quadrilateral. More
    // complex infill cannot be replaced with a rectangle on its bounds.
    for (i, &p) in corners.iter().enumerate() {
        require(v.point(196 + 40 * i)? == p && v.point(362 + 40 * i)? == p, "different panel outline")?;
    }
    Ok(corners)
}

fn material(project: &Project<'_>, p: &Params, part: &str) -> Result<String> {
    let (surface, key) = material_key(p, part)?;
    let table = if surface { &project.surfaces } else { &project.building_names };
    table.get(&key).cloned().ok_or_else(|| "unknown component material".into())
}

fn material_key(p: &Params, part: &str) -> Result<(bool, usize)> {
    let flag = format!("boverride{part}surface");
    require(p.has(&flag) && matches!(p.get(&flag), 0. | 1.), "unknown surface switch")?;
    let surface = p.get(&flag) == 1.;
    let key = if surface { format!("mat{part}") } else { format!("bmat{part}") };
    require(p.has(&key), "missing component material")?;
    Ok((surface, p.get(&key) as usize))
}

fn panel(project: &Project<'_>, owner: Id) -> Result<(PanelPart, Profile)> {
    let db = project.db;
    let ids = db.many(db.get(owner), "panel");
    let &[id] = placements(db.get(owner), PANEL, &ids)? else { return Err("multiple panel leaves".into()) };
    let v = db.get(id);
    require(db.link(v, "pattern")? == owner, "foreign panel")?;
    let shape = db.one(v, "railing-panel-profile")?;
    require(db.link(shape, "panel")? == id, "foreign panel profile")?;
    let corners = profile(shape)?;
    let (origin, params) = symbol(db, id, "panel")?;
    require(origin.dist(P2(corners[0][0], corners[0][1])) <= POINT_TOLERANCE, "shifted panel symbol")?;
    let text = 121 + directory(v, 49, 7)?;
    v.text(text)?;
    let a = text + 4 + v.int(text)? * 2;
    require(
        v.bytes(a, 5)? == [0; 5]
            && v.short(a + 5)? == 2
            && v.int(a + 31)? == 0
            && v.int(a + 35)? == 2
            && v.short(a + 39)? == 0
            && v.int(a + 41)? == 1
            && v.mm(a + 15)? == v.mm(a + 23)?,
        "unsupported panel attachment",
    )?;
    let pane = PanelPart {
        thickness: params.get("ac_panelthickness"),
        offset: -v.mm(a + 7)?,
        side_gap: v.mm(a + 15)?,
        bottom: v.mm(a + 45)?,
        top_gap: v.mm(a + 53)?,
        material: material(project, &params, "panel")?,
        ..Default::default()
    };
    require(pane.thickness > 0. && params.has("bframe") && params.get("bframe") == 0., "unsupported panel construction")?;
    Ok((pane, corners))
}

fn support(project: &Project<'_>, owner: Id, inner: bool) -> Result<Option<(P2, Section)>> {
    let db = project.db;
    let (role, tag, parent) = if inner { ("inner-post", INNER, "pattern") } else { ("post", POST, "railing-node") };
    let ids = db.many(db.get(owner), role);
    if ids.len() == 1 {
        return Ok(None);
    }
    let &[id] = placements(db.get(owner), tag, &ids)? else { return Err("multiple panel supports".into()) };
    let v = db.get(id);
    require(db.link(v, parent)? == owner, "foreign support")?;
    if db.many(v, "object").is_empty() {
        return Ok(None);
    }
    let (point, params) = symbol(db, id, role)?;
    let mut section = Section::new(params.get("ac_postwidth"), params.get("ac_postthickness"), params.get("iprofile"))?;
    section.material = material(project, &params, "post")?;
    Ok(Some((point, section)))
}

fn top_rail(project: &Project<'_>, owner: Id, height: f64) -> Result<Option<RailPart>> {
    let db = project.db;
    let id = db.link(db.get(owner), "toprail")?;
    let v = db.get(id);
    let joints = db.many(v, "toprail-end").len() + db.many(v, "toprail-link").len();
    if joints == 0 {
        return Ok(None);
    }
    require(joints == 2 && db.link(v, "railing-segment")? == owner, "unknown rail attachment")?;
    let (_, params) = symbol(db, id, "toprail")?;
    let mut section = Section::new(params.get("ac_railwidth"), params.get("ac_railheight"), params.get("iprofile"))?;
    section.material = material(project, &params, "rail")?;
    let offset = db.get(owner).mm(segment_fields(db.get(owner))? + 8)?;
    Ok(Some(section.rail("Top Rail", RailRole::Top, offset, height)))
}

#[derive(Default)]
struct Infill {
    panel: Option<PanelPart>,
    profiles: Vec<Profile>,
    rail: Option<Option<RailPart>>,
    uprights: Vec<Option<(P2, Section)>>,
    inner: Option<Section>,
    spacing: Option<f64>,
    joined: bool,
}

fn read(project: &Project<'_>, nodes: &[Id], segments: &[Id], height: f64) -> Result<Infill> {
    let db = project.db;
    let mut remaining: HashSet<_> = segments.iter().copied().collect();
    let mut row = Infill::default();
    for (index, &node) in nodes.iter().enumerate() {
        row.uprights.push(support(project, node, false)?);
        if index + 1 == nodes.len() {
            break;
        }
        let id = db.link(db.get(node), "railing-segment")?;
        let v = db.get(id);
        require(remaining.remove(&id) && db.link(v, "railing-node")? == node, "ambiguous panel segment")?;
        let at = segment_fields(v)?;
        require(
            v.mm(at + 16)? == 0.
                && [v.number(at + 24)?, v.number(at + 32)?].iter().all(|x| (*x - std::f64::consts::FRAC_PI_2).abs() < 1e-8),
            "slanted panel",
        )?;
        agree(&mut row.rail, top_rail(project, id, height)?)?;
        let ids = db.many(v, "pattern");
        let patterns = placements(v, PATTERN, &ids)?;
        require((row.profiles.len() + patterns.len()) as f64 <= MAX_BALUSTERS, "too many panels")?;
        let mut no_posts = None;
        let begin = row.profiles.len();
        for (i, &pat) in patterns.iter().enumerate() {
            let item = db.get(pat);
            require(
                db.link(item, "railing-segment")? == id && db.many(db.one(item, "baluster-set")?, "baluster").is_empty(),
                "unsupported mixed infill",
            )?;
            let (pane, outline) = panel(project, pat)?;
            agree(&mut row.panel, pane)?;
            row.profiles.push(outline);
            let post = support(project, pat, true)?;
            if i + 1 == patterns.len() {
                require(post.is_none(), "unexpected terminal support")?;
                continue;
            }
            agree(&mut no_posts, post.is_none())?;
            if let Some((_, section)) = &post {
                let base = 125 + directory(item, 49, 7)?;
                require(item.int(base)? == 2 && item.int(base + 12)? == 1, "unsupported panel distribution")?;
                agree(&mut row.spacing, item.mm(base + 4)?)?;
                agree(&mut row.inner, section.clone())?;
                row.uprights.push(post);
            }
        }
        // Without posts the native panel spans the whole straight run.
        // Join only equal, coplanar leaves separated by the two clearances.
        if no_posts == Some(true) {
            let gap = row.panel.as_ref().ok_or("missing panel")?.side_gap;
            let single = join(&row.profiles[begin..], gap)?;
            row.profiles.truncate(begin);
            row.profiles.push(single);
            row.joined = true;
        }
    }
    require(remaining.is_empty(), "extra panel segments")?;
    Ok(row)
}

fn join(panes: &[Profile], gap: f64) -> Result<Profile> {
    let mut q = *panes.first().ok_or("missing panel")?;
    let xy = |p: [f64; 3]| P2(p[0], p[1]);
    let u = (xy(q[1]) - xy(q[0])).unit();
    for p in &panes[1..] {
        let start = xy(q[1]) + u * (gap * 2.);
        let d = xy(p[1]) - xy(p[0]);
        require(
            start.dist(xy(p[0])) <= POINT_TOLERANCE
                && d.dot(u) > 0.
                && d.cross(u).abs() <= POINT_TOLERANCE
                && p[0][2] == q[0][2]
                && p[1][2] == q[0][2]
                && p[2][2] == q[3][2]
                && p[3][2] == q[3][2]
                && xy(p[0]) == xy(p[3])
                && xy(p[1]) == xy(p[2]),
            "nonuniform panel seams",
        )?;
        q[1] = p[1];
        q[2] = p[2];
    }
    Ok(q)
}

struct Native {
    kind: RailingType,
    edits: Vec<RailingPartEdit>,
    note: &'static str,
}

fn native(session: &Session, row: Infill, line: Vec<(P2, f64)>, height: f64) -> Result<Native> {
    let mut panel = row.panel.ok_or("missing panels")?;
    let standard = row.inner.or_else(|| row.uprights.iter().flatten().map(|(_, s)| s.clone()).next());
    let mut kind = RailingType { height, ..Default::default() };
    if let Some(rail) = row.rail.flatten() {
        kind.rails.push(rail);
    }
    if let Some(section) = &standard {
        let mut post = section.clone().upright("Post", 0., PostKind::Post);
        post.spacing = row.spacing.unwrap_or_default();
        // Source side clearances measure from the support axis. The
        // native type measures them from each face.
        panel.side_gap -= post.depth / 2.;
        kind.posts.push(post);
    }
    kind.panel = Some(panel);
    railings::check_type(&session.model, "railing", &kind)?;
    let length = line.windows(2).map(|w| w[0].0.dist(w[1].0)).sum();
    railings::check_count("railing", &kind, length)?;
    railings::check_node_row("railing", &kind, &line, false)?;
    let mut expected = row.profiles.into_iter();
    let mut supports = row.uprights.into_iter();
    let mut edits = Vec::new();
    let mut mixed = false;
    for part in railings::build(&kind, line, &Ground::none(), false) {
        match part.which {
            Which::Rail(_) => (),
            Which::Panel => {
                let Piece::Prism(ring, lo, hi) = part.piece else { return Err("nonplanar panel".into()) };
                require(ring.len() == 4, "unexpected panel section")?;
                let a = (ring[0] + ring[3]) * 0.5;
                let b = (ring[1] + ring[2]) * 0.5;
                let heights = [(a, lo.at(a)), (b, lo.at(b)), (b, hi.at(b)), (a, hi.at(a))];
                let outline = expected.next().ok_or("extra panel")?;
                for ((point, z), [x, y, h]) in heights.into_iter().zip(outline) {
                    require(point.dist(P2(x, y)) <= POINT_TOLERANCE && (z - h).abs() <= POINT_TOLERANCE, "different panel extents")?;
                }
            }
            Which::Post(_) => {
                let (material, excluded) = if let Some((point, section)) = supports.next().ok_or("extra panel support")? {
                    let centre = match part.piece {
                        Piece::Tube(g) => P2(g.a[0], g.a[1]),
                        Piece::Prism(ring, _, _) if ring.len() == 4 => (ring[0] + ring[2]) * 0.5,
                        _ => return Err("unsupported panel support".into()),
                    };
                    require(point.dist(centre) <= POINT_TOLERANCE, "shifted panel support")?;
                    let first = standard.as_ref().ok_or("missing panel section")?;
                    mixed |= (section.width, section.depth, section.shape) != (first.width, first.depth, first.shape);
                    ((first.material != section.material).then_some(section.material), false)
                } else {
                    // The station still divides the panels, but this
                    // particular node has no placed upright.
                    (None, true)
                };
                if excluded || material.is_some() {
                    edits.push(RailingPartEdit { at: part.at, excluded, material, ..Default::default() });
                }
            }
        }
    }
    require(
        expected.next().is_none() && (standard.is_none() || supports.next().is_none()) && edits.len() <= railings::MAX_EDITS,
        "incomplete panel row",
    )?;
    let note = if mixed {
        "panel geometry and materials; uniform post section, simplified connections and rails"
    } else if row.joined {
        "panel geometry and materials; adjacent leaves without posts combined, simplified connections and rails"
    } else {
        "panel geometry and materials; simplified connections and rails"
    };
    Ok(Native { kind, edits, note })
}

pub(crate) fn import(
    project: &mut Project<'_>,
    nodes: &[Id],
    segments: &[Id],
    line: Vec<(P2, f64)>,
    height: f64,
) -> Result<Option<Imported>> {
    let result = read(project, nodes, segments, height).and_then(|row| native(&project.session, row, line, height));
    let Ok(Native { kind, edits, note }) = result else { return Ok(None) };
    let name = insert(&mut project.session, &kind)?;
    Ok(Some(Imported { name, edits, note }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use openarchistudio_core::model::{Element, Model};
    fn outline(a: f64, b: f64) -> Profile {
        [[a, 8., 30.], [b, 8., 30.], [b, 8., 1010.], [a, 8., 1010.]]
    }
    #[test]
    fn railing_panel_profile_needs_two_matching_boundaries() {
        let mut bytes = vec![0; 616];
        for (i, n) in [(39, 1026u16), (41, 531), (48, 2), (110, 2), (192, 4), (358, 4)] {
            bytes[i..i + 2].copy_from_slice(&n.to_le_bytes());
        }
        let source = outline(12., 686.);
        for (i, p) in source.into_iter().enumerate() {
            for j in [[52, 76, 138, 114][i], 196 + i * 40, 362 + i * 40] {
                for (d, x) in p.into_iter().enumerate() {
                    bytes[j + 8 * d..j + 8 * d + 8].copy_from_slice(&(x / 1000.).to_le_bytes());
                }
            }
        }
        assert_eq!(profile(Data(&bytes)).unwrap(), source);
        bytes[362..370].copy_from_slice(&0.9f64.to_le_bytes());
        assert!(profile(Data(&bytes)).is_err());
        assert_eq!(join(&[outline(12., 156.), outline(180., 686.)], 12.).unwrap(), source);
        assert!(join(&[outline(12., 156.), outline(181., 686.)], 12.).is_err());
    }

    #[test]
    fn railing_panel_keeps_the_building_material_until_the_surface_switch_is_set() {
        let source = |flag| Params::from_numbers([("boverridepanelsurface", flag), ("matpanel", 22.), ("bmatpanel", 79.)]);
        assert_eq!(material_key(&source(0.), "panel").unwrap(), (false, 79));
        assert_eq!(material_key(&source(1.), "panel").unwrap(), (true, 22));
        assert!(material_key(&source(2.), "panel").is_err());
    }

    fn sample() -> Infill {
        let post = Section::new(32., 32., 1.).unwrap();
        Infill {
            panel: Some(PanelPart {
                thickness: 14.,
                offset: 8.,
                bottom: 30.,
                top_gap: 40.,
                side_gap: 24.,
                material: "Frosted glass".into(),
                ..Default::default()
            }),
            profiles: vec![outline(24., 776.), outline(824., 1576.)],
            uprights: vec![None, Some((P2(800., 0.), post.clone())), None],
            inner: Some(post),
            spacing: Some(840.),
            ..Default::default()
        }
    }

    #[test]
    fn railing_panel_row_preserves_open_ends_and_editable_infill() {
        let mut s = Session::new();
        s.execute("material", &json!({"name":"Frosted glass","color":[158,177,191],"transparency":55})).unwrap();
        let line = vec![(P2(0., 0.), 0.), (P2(1600., 0.), 0.)];
        let mut wrong = sample();
        wrong.profiles[1][1][0] += 3.;
        assert!(native(&s, wrong, line.clone(), 1050.).is_err());
        let row = native(&s, sample(), line, 1050.).unwrap();
        assert_eq!(row.edits.len(), 2);
        let name = insert(&mut s, &row.kind).unwrap();
        let reply = construct(&mut s, "railing", &json!({"type":name,"path":[[0,0],[1600,0]]})).unwrap();
        let id = reply["ids"][0].as_u64().unwrap();
        let Some(Element::Railing(r)) = s.model_mut().elements.get_mut(id) else { panic!("missing railing") };
        r.parts = row.edits;
        s.model_mut().resolve();
        crate::sync_attributes(s.model_mut());
        s.model.check().unwrap();
        let (m, left) = Model::read(&s.model.to_json().unwrap()).unwrap();
        assert!(left.is_empty());
        assert_eq!(m.types.railing[&name], row.kind);
        let Some(Element::Railing(r)) = m.elements.get(id) else { panic!("missing saved railing") };
        let pieces = railings::parts(&m, r);
        assert_eq!(pieces.iter().filter(|p| p.which == Which::Panel && p.material == "Frosted glass").count(), 2);
        assert_eq!(pieces.iter().filter(|p| matches!(p.which, Which::Post(_))).count(), 1);
        assert_eq!(pieces.iter().filter(|p| p.symbol == railings::Symbol::InnerPost).count(), 1);
        let mut panel = row.kind.panel.unwrap();
        panel.thickness = 22.;
        s.execute("type", &json!({"category":"railing","name":name,"panel":panel})).unwrap();
        assert_eq!(s.model.types.railing[&name].panel.as_ref().unwrap().thickness, 22.);
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(s.model.types.railing[&name].panel.as_ref().unwrap().thickness, 14.);
    }
}
