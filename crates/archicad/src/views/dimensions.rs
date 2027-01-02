//! Dimension references and standards linked to a saved view or working plan.
//! Names may be localized, renamed or repeated. Follow the association.

use super::{Data, Id, Records, Result, require};
use openarchistudio_core::{
    dims::DimensionFormat,
    geom::P2,
    ids::Guid,
    model::{Element, End, Face, Model, Reference, WitnessAttachment},
    units::Units,
};

const STANDARD: Id = 0xd8bc931c56d42a4ba06292c3133b5afa;
const OWNER: Id = 0xd590d08f4fb9ad4a8b5de5409c90bf4f;

// Special points on a line are signed. Keep the same bit pattern in
// a vertex table unsigned, since it can be a valid corner identity.
pub(super) fn line_pick(w: Data<'_>) -> Option<i32> {
    if w.0.len() != 345 || w.bytes(198, 4).ok()? != [1, 0, 1, 0] || w.short(206).ok()? != 135 {
        return None;
    }
    Some(w.int(202).ok()? as i32)
}

/// Wall end numbers run in source order. The native wall can run in
/// the other direction to keep its exterior on the left.
pub(super) fn plan_point(m: &Model, id: Guid, w: Data<'_>, origin: [f64; 3], reversed: Option<bool>) -> Option<WitnessAttachment> {
    if let Some(Element::Wall(wall)) = m.elements.get(id) {
        let agrees = |q: P2| q.dist(P2(origin[0], origin[1])) < 0.001;
        let native_end = |end: End| reversed.map(|rev| if rev { end.other() } else { end });
        if wall.plan_profile.is_empty()
            && let Some(pick) = line_pick(w)
        {
            if pick == -4 && wall.arc == 0. {
                let mut faces = [Face::Left, Face::Right].into_iter().filter_map(|face| {
                    let (a, b) = m.reference_line(&Reference::line(id, face)).ok()?;
                    let point = (a + b) * 0.5;
                    agrees(point).then_some(WitnessAttachment::Reference { face, end: None, point })
                });
                let selected = faces.next()?;
                return faces.next().is_none().then_some(selected);
            }
            let end = native_end(match pick {
                1 => End::Start,
                2 => End::End,
                _ => return None,
            })?;
            let point = if end == End::Start { wall.start } else { wall.end };
            return agrees(point).then_some(WitnessAttachment::WallEnd { end, point });
        }
        if w.0.len() != 355 || w.bytes(198, 8).ok()? != [1, 0, 0, 0, 0, 0, 1, 0] || w.bytes(210, 8).ok()? != [1, 0, 1, 0, 0, 0, 135, 0] {
            return None;
        }
        let key = w.int(206).ok()? as u32;
        if wall.plan_profile.is_empty() {
            // The four corners of a regular wall are numbered around
            // its two faces. A join can extend either beyond the axis.
            let (face, end) = match key {
                1 => (Face::Left, End::Start),
                2 => (Face::Left, End::End),
                3 => (Face::Right, End::End),
                4 => (Face::Right, End::Start),
                _ => return None,
            };
            let end = native_end(end);
            let point = m.reference_point(&Reference { point: end, ..Reference::line(id, face) }).ok()?;
            return agrees(point).then_some(WitnessAttachment::Reference { face, end, point });
        }
        let point = wall.plan_vertex(key)?;
        return agrees(point).then_some(WitnessAttachment::WallVertex { key, point });
    }
    if matches!(m.elements.get(id), Some(Element::Door(_) | Element::Window(_))) {
        if w.0.len() != 343 || w.short(198).ok()? != 1 || w.short(204).ok()? != 135 {
            return None;
        }
        // Jamb numbers follow the drawn wall, independent of the leaf's
        // swing. Require a unique match on the inner or outer face.
        let start = match w.int(200).ok()? {
            1 | 2 => true,
            3 | 4 => false,
            _ => return None,
        };
        let face = if start ^ reversed? { Face::Start } else { Face::End };
        let (a, b) = m.reference_line(&Reference::line(id, face)).ok()?;
        let p = P2(origin[0], origin[1]);
        let (end, point) = match (p.dist(a) < 0.001, p.dist(b) < 0.001) {
            (true, false) => (End::Start, a),
            (false, true) => (End::End, b),
            _ => return None,
        };
        return Some(WitnessAttachment::Reference { face, end: Some(end), point });
    }
    column_point(m, id, w, origin)
}

/// A circular column has two diameters. Keep the end of the actual
/// reference axis even if the displayed polygon misses that quadrant.
fn column_point(m: &Model, id: Guid, w: Data<'_>, origin: [f64; 3]) -> Option<WitnessAttachment> {
    let e @ (Element::Column(_) | Element::StructuralColumn(_)) = m.elements.get(id)? else { return None };
    let ty = m.column_type(e)?;
    if !ty.round
        || ty.profile.is_some()
        || !ty.steps.is_empty()
        || w.0.len() != 361
        || w.bytes(198, 16).ok()? != [1, 0, 2, 0, 0, 1, 1, 0, 1, 0, 1, 0, 0, 0, 1, 0]
        || w.short(222).ok()? != 135
    {
        return None;
    }
    let (face, end) = match (w.int(214).ok()?, w.int(218).ok()?) {
        (1, 1) => (Face::Across, Some(End::Start)),
        (1, 3) => (Face::Centre, Some(End::End)),
        (1, 5) => (Face::Across, Some(End::End)),
        (1, 7) => (Face::Centre, Some(End::Start)),
        (2, 9) => (Face::Centre, None),
        _ => return None,
    };
    let r = Reference { point: end, ..Reference::line(id, face) };
    let (a, b) = m.reference_geometry(&r).ok()?;
    let point = (a + b) * 0.5;
    (point.dist(P2(origin[0], origin[1])) < 0.001).then_some(WitnessAttachment::Reference { face, end, point })
}

pub(super) fn format(db: &Records, options: Data<'_>) -> Result<Option<DimensionFormat>> {
    let ids = db.many(options, "view-dimensions");
    if ids.is_empty() {
        return Ok(None);
    }
    let &[id] = ids.as_slice() else { return Err("ambiguous dimension settings".into()) };
    let row = db.get(id);
    let (parent, standard) = links(row)?;
    require(db.is(parent, "view-options") && std::ptr::eq(db.get(parent).0, options.0), "mismatched dimension settings owner")?;
    let Some(standard) = standard else { return Ok(None) };
    require(db.is(standard, "dimension-standard"), "missing dimension standard")?;
    let record = db.get(standard);
    require(row.text(53)? == record.text(49)?, "stale dimension standard link")?;
    read(record).map(Some)
}

/// A named setting without a standard link is only source metadata.
fn links(v: Data<'_>) -> Result<(Id, Option<Id>)> {
    let n = v.int(53)?;
    require(
        n <= 65536
            && v.int(35)? == 18 + 2 * n
            && v.short(39)? == 1
            && matches!(v.short(41)?, 130 | 131)
            && v.int(43)? == 3
            && v.short(51)? == 1,
        "dimension settings record",
    )?;
    let at = 57 + 2 * n;
    let size = v.int(at)?;
    require(
        matches!(size, 36 | 69) && v.0.len() == at + 4 + size && v.short(at + 4)? == 1 && v.byte(at + 3 + size)? == 0,
        "dimension settings links",
    )?;
    let (mut owner, mut standard) = (None, None);
    for link in v.bytes(at + 6, size - 3)?.as_chunks::<33>().0 {
        let link = Data(link);
        require(link.byte(0)? == 0x12, "dimension settings relation")?;
        let key = link.id(17)?;
        match link.id(1)? {
            OWNER if owner.is_none() => owner = Some(key),
            STANDARD if standard.is_none() => standard = Some(key),
            _ => return Err("ambiguous dimension settings link".into()),
        }
    }
    Ok((owner.ok_or("missing dimension settings owner")?, standard))
}

fn read(v: Data<'_>) -> Result<DimensionFormat> {
    let n = v.int(49)?;
    require(
        n <= 65536
            && v.int(35)? == 122 + 2 * n
            && matches!(v.short(39)?, 130 | 131)
            && v.int(41)? == 3
            && v.short(45)? == 1
            && v.short(47)? == 1,
        "dimension standard header",
    )?;
    let base = 53 + 2 * n;
    require(v.short(base)? > 0 && v.short(base + 2)? == 1, "dimension standard index")?;
    v.bytes(base, 108)?;
    // The first three fields are linear, angular and radial preferences.
    // The view currently uses one format for both kinds of length.
    let at = base + 4;
    require(v.bytes(at, 12)? == v.bytes(at + 24, 12)?, "separate linear and radial dimension formats")?;
    let units = match v.short(at)? {
        1 => Units::Metres,
        3 => Units::Millimetres,
        _ => return Err("unsupported dimension length unit".into()),
    };
    let places = v.short(at + 4)?;
    require(
        places <= 4 && v.short(at + 6)? == 1 && v.byte(at + 8)? == 0 && v.byte(at + 9)? <= 1 && v.short(at + 10)? == 1,
        "unsupported dimension precision or zero settings",
    )?;
    let format = DimensionFormat { units, decimals: Some(places as u8), trim_zeros: v.byte(at + 9)? != 0 };
    format.check()?;
    Ok(format)
}

#[test]
fn plan_corners_keep_their_wall_through_split_mirror_and_reopen() {
    use openarchistudio_core::{dims3d, engine::Session, model::DimKind, view3d};
    use serde_json::json;

    let mut row = vec![0; 480];
    let put = |b: &mut [u8], at, value: u32| b[at..at + 4].copy_from_slice(&value.to_le_bytes());
    put(&mut row, 249, 5);
    let end = 277 + 5 * 16;
    put(&mut row, end + 4, 5);
    row[end + 8] = 1;
    put(&mut row, end + 10, 6);
    for (i, key) in [31, 4, 17, 8, 31].into_iter().enumerate() {
        put(&mut row, end + 18 + i * 4, key);
    }
    let keys = crate::wall_data::vertex_keys(Data(&row), 0).unwrap();
    put(&mut row, end + 18, 8);
    assert!(crate::wall_data::vertex_keys(Data(&row), 0).is_err());
    let mut s = Session::new();
    let reply = s
        .execute(
            "wall",
            &json!({
                "points":[[0,0],[4000,0]],"height":3000,"plan_profile":[[0,0],[1,0],[1,300],[0,200]]
            }),
        )
        .unwrap();
    let wall = reply["ids"][0].as_u64().unwrap();
    let axis = s.execute("wall", &json!({"points":[[-2500,-800],[0,-800]],"height":3000})).unwrap()["ids"][0].as_u64().unwrap();
    let Some(Element::Wall(w)) = s.model_mut().elements.get_mut(wall) else { panic!() };
    w.plan_vertex_keys = keys;
    let m = &s.model;
    let id = m.guid(wall);
    let at = [4000., 300., 0.];
    let mut bytes = [0; 355];
    bytes[198] = 1;
    bytes[204] = 1;
    bytes[206] = 17;
    bytes[210] = 1;
    bytes[212] = 1;
    bytes[216] = 135;
    let hosts = view3d::witness_geometry(m, &[wall, axis].into());
    let mut anchor = hosts[&wall].anchor(m, id, at);
    anchor.attachment = Some(plan_point(m, id, Data(&bytes), at, Some(false)).unwrap());
    bytes[206] = 4;
    assert!(plan_point(m, id, Data(&bytes), at, Some(false)).is_none());
    let line = m.guid(axis);
    let q = m.reference_point(&Reference { point: Some(End::End), ..Reference::line(line, Face::Right) }).unwrap();
    assert!(matches!(
        plan_point(m, line, Data(&bytes), [q.0, q.1, 0.], Some(true)),
        Some(WitnessAttachment::Reference { face: Face::Right, end: Some(End::End), .. })
    ));
    let mut row = [0; 345];
    row[198] = 1;
    row[200] = 1;
    row[202] = 1;
    row[206] = 135;
    let tip = [0., -800., 0.];
    let mut pick = hosts[&axis].anchor(m, line, tip);
    assert!(plan_point(m, line, Data(&row), tip, Some(false)).is_none());
    pick.attachment = Some(plan_point(m, line, Data(&row), tip, Some(true)).unwrap());
    row[202..206].copy_from_slice(&(-4i32).to_le_bytes());
    let (a, b) = m.reference_line(&Reference::line(line, Face::Right)).unwrap();
    let mid = (a + b) * 0.5;
    assert!(matches!(
        plan_point(m, line, Data(&row), [mid.0, mid.1, 0.], Some(true)),
        Some(WitnessAttachment::Reference { face: Face::Right, end: None, .. })
    ));
    assert!(plan_point(m, line, Data(&row), tip, Some(true)).is_none());
    let dim = serde_json::from_value(json!({
        "view":m.guid(m.levels()[0].0),"type":m.dimension_type_for_new(DimKind::Aligned),
        "refs":[{"at":[0,600,0]},{"at":[4000,600,0]}],"at":[0,600,0],
        "chain":{"source":Guid::new(),"witnesses":[Guid::new(),Guid::new()],
            "origins":[tip,at],"anchors":[pick,anchor]}
    }))
    .unwrap();
    let key = s.model_mut().insert(Element::Dimension3D(dim));
    let dimension = s.model.guid(key);
    let corner = |m: &Model, i: usize| {
        let Some(Element::Dimension3D(d)) = m.elements.get(dimension) else { panic!() };
        let c = dims3d::resolved(m, d, &dims3d::current_bounds(m, std::iter::once(d))).chain.unwrap();
        assert!(!c.detached);
        (c.anchors[i].as_ref().unwrap().element, c.origins[i])
    };
    let split = s.execute("split", &json!({"id":wall,"at":[1500,0]})).unwrap();
    let next = split["ids"][1].as_u64().unwrap();
    let host = s.model.guid(next);
    assert_eq!(corner(&s.model, 1), (host, at));
    s.execute("mirror", &json!({"ids":[next],"axis":[[0,-1000],[0,1000]],"copy":false})).unwrap();
    let (saved, warnings) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(corner(&saved, 1), (host, [-4000., 300., 0.]));
    s.execute("undo", &json!({})).unwrap();
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(corner(&s.model, 1), (id, at));
    let split = s.execute("split", &json!({"id":axis,"at":[-1000,-800]})).unwrap();
    let next = split["ids"][1].as_u64().unwrap();
    let host = s.model.guid(next);
    assert_eq!(corner(&s.model, 0), (host, tip));
    s.execute("flip", &json!({"ids":[next]})).unwrap();
    assert_eq!(corner(&s.model, 0), (host, tip));
    s.execute("mirror", &json!({"ids":[next],"axis":[[500,-1000],[500,1000]],"copy":false})).unwrap();
    assert_eq!(corner(&s.model, 0), (host, [1000., -800., 0.]));
}

#[test]
fn plan_jamb_numbers_use_the_host_direction_and_the_selected_face() {
    use openarchistudio_core::engine::Session;
    use serde_json::json;
    let mut s = Session::new();
    let wall = s.execute("wall", &json!({"points":[[0,0],[6000,0]],"location":"exterior-finish","height":3000})).unwrap()["ids"][0]
        .as_u64()
        .unwrap();
    let section = |width| json!({"category":"door","name":"Panel","width":width,"height":2100});
    s.execute("type", &section(1200)).unwrap();
    let door = s.execute("door", &json!({"wall":wall,"type":"Panel","offset":2000})).unwrap()["id"].as_u64().unwrap();
    let id = s.model.guid(door);
    let pick = |code, x, rev| {
        let mut row = [0; 343];
        row[198] = 1;
        row[200] = code;
        row[204] = 135;
        plan_point(&s.model, id, Data(&row), [x, 0., 0.], Some(rev))
    };
    assert!(pick(1, 1400., true).is_none());
    assert!(pick(2, 1400., false).is_some());
    assert!(pick(3, 2600., false).is_some());
    assert!(pick(4, 1400., true).is_some());
    let Some(WitnessAttachment::Reference { face, end, point }) = pick(1, 2600., true) else { panic!() };
    assert_eq!((face, end), (Face::End, Some(End::End)));
    s.execute("type", &section(1500)).unwrap();
    let moved = s.model.reference_point(&Reference { point: end, ..Reference::line(id, face) }).unwrap();
    assert_eq!(moved - point, P2(150., 0.));
}

#[test]
fn plan_witnesses_follow_the_centre_and_diameter_of_a_round_column() {
    use openarchistudio_core::{dims3d, engine::Session, model::DimKind, view3d};
    use serde_json::json;

    let mut s = Session::new();
    let section = |width| json!({"category":"column","name":"Drum","width":width,"depth":width,"round":true});
    s.execute("type", &section(400)).unwrap();
    let id = s.execute("column", &json!({"at":[1000,0],"height":3200,"type":"Drum"})).unwrap()["id"].as_u64().unwrap();
    let m = &s.model;
    let guid = m.guid(id);
    let hosts = view3d::witness_geometry(m, &[id].into());
    let pick = |kind, code, x, y| {
        let mut bytes = [0; 361];
        bytes[198..214].copy_from_slice(&[1, 0, 2, 0, 0, 1, 1, 0, 1, 0, 1, 0, 0, 0, 1, 0]);
        bytes[214] = kind;
        bytes[218] = code;
        bytes[222] = 135;
        let at = [x, y, 0.];
        let mut anchor = hosts[&id].anchor(m, guid, at);
        anchor.attachment = Some(column_point(m, guid, Data(&bytes), at)?);
        Some(anchor)
    };
    assert!(pick(1, 7, 1200., 0.).is_none());
    assert!(pick(1, 9, 1000., 0.).is_none());
    assert!(pick(1, 7, 800., 0.).is_some());
    assert!(pick(1, 1, 1000., -200.).is_some());
    assert!(pick(1, 5, 1000., 200.).is_some());
    let anchors = [pick(2, 9, 1000., 0.).unwrap(), pick(1, 3, 1200., 0.).unwrap()];
    let dim = serde_json::from_value(json!({
        "view":m.guid(m.levels()[0].0),"type":m.dimension_type_for_new(DimKind::Aligned),
        "refs":[{"at":[1000,500,0]},{"at":[1200,500,0]}],"at":[1000,500,0],
        "chain":{"source":Guid::new(),"witnesses":[Guid::new(),Guid::new()],
            "origins":[[1000,0,0],[1200,0,0]],"anchors":anchors}
    }))
    .unwrap();
    let key = s.model_mut().insert(Element::Dimension3D(dim));
    let dimension = s.model.guid(key);
    let length = |model: &Model| {
        let Some(Element::Dimension3D(d)) = model.elements.get(dimension) else { panic!() };
        let live = dims3d::resolved(model, d, &dims3d::current_bounds(model, std::iter::once(d)));
        assert_eq!(live.refs[0].at, [1000., 500., 0.]);
        dims3d::length(&live)
    };
    s.execute("type", &section(500)).unwrap();
    let (mut saved, warnings) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(warnings.is_empty());
    assert_eq!(length(&saved), 250.);
    // The global bounds of a round section cannot identify the end of
    // an axis after a turn. Only its projection along the span counts.
    let Some(Element::Column(column)) = saved.elements.get_mut(guid) else { panic!() };
    column.angle = 60.;
    assert!((length(&saved) - 125.).abs() < 1e-6);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(length(&s.model), 200.);
}

#[test]
fn view_dimension_format_uses_the_linked_record_and_declines_mixed_precision() {
    let mut row = vec![0u8; 57];
    row[35] = 18;
    row[39] = 1;
    row[41] = 130;
    row[43] = 3;
    row[51] = 1;
    row.extend(69u32.to_le_bytes());
    row.extend(1u16.to_le_bytes());
    for (role, key) in [(OWNER, 17u128), (STANDARD, 24u128)] {
        row.push(0x12);
        row.extend(role.to_be_bytes());
        row.extend(key.to_be_bytes());
    }
    row.push(0);
    assert_eq!(links(Data(&row)).unwrap(), (17, Some(24)));
    row[97..113].copy_from_slice(&OWNER.to_be_bytes());
    assert!(links(Data(&row)).is_err());

    let mut bytes = vec![0u8; 163];
    bytes[35] = 124;
    bytes[39] = 131;
    bytes[41] = 3;
    bytes[45] = 1;
    bytes[47] = 1;
    bytes[49] = 1;
    bytes[53] = b'F';
    bytes[55] = 5;
    bytes[57] = 1;
    for at in [59, 83] {
        bytes[at] = 1;
        bytes[at + 2] = 8;
        bytes[at + 4] = 3;
        bytes[at + 6] = 1;
        bytes[at + 9] = 1;
        bytes[at + 10] = 1;
    }
    let format = read(Data(&bytes)).unwrap();
    assert_eq!(format.units, Units::Metres);
    assert_eq!(format.decimals, Some(3));
    assert!(format.trim_zeros);
    assert_eq!(format.length(&Default::default(), 1250.), "1.25");
    assert!(read(Data(&bytes[..100])).is_err());
    bytes[63] = 0;
    assert!(read(Data(&bytes)).is_err());
    bytes[87] = 0;
    bytes[59] = 3;
    bytes[83] = 3;
    assert_eq!(read(Data(&bytes)).unwrap().units, Units::Millimetres);
    bytes[67] = 1;
    bytes[91] = 1;
    assert!(read(Data(&bytes)).is_err());
}
