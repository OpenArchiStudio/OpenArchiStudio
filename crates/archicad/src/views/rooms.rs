//! Archicad zone boundaries and their room lists. A zone can have extra
//! contributions beyond its first outline. Its final, calculated contour
//! is the one that determines the scheduled area.
use super::*;
use openarchistudio_core::{
    geom::{self, Region},
    ids::Guid,
    model::{Kept, Room, Schedule, region_holds},
    schedule::{Field, Filter, Op, Sort},
};

fn polygon(v: Data<'_>, at: usize, flags: usize) -> Result<(Data<'_>, usize)> {
    require(v.short(at)? == 0x102, "zone polygon header")?;
    let size = v.int(at + 2)?;
    let blob = Data(v.bytes(at + 6, size)?);
    require(blob.byte(0)? == 1 && blob.short(1)? == flags, "zone polygon type")?;
    Ok((Data(&blob.0[3..]), at + 6 + size))
}

fn calculated(v: Data<'_>, at: usize) -> Result<Region> {
    let (_, end) = polygon(v, at, 0x1f)?;
    // A second source polygon can precede the additions. Neither
    // source polygon replaces the final calculated boundary.
    let additions = match v.byte(end)? {
        0 => end + 1,
        1 => polygon(v, end + 1, 0x1f)?.1,
        _ => return Err("unsupported zone polygon flag".into()),
    };
    require(v.short(additions)? == 3, "zone additions")?;
    let count = v.int(additions + 2)?;
    require(count <= 4096, "zone addition count")?;
    let mut at = additions + 6;
    for _ in 0..count {
        let (_, end) = polygon(v, at, 0x1f)?;
        v.number(end)?;
        at = end + 8;
    }
    require(v.short(at)? == 1 && v.int(at + 2)? == 1, "zone calculation")?;
    let (b, _) = polygon(v, at + 6, 0x0f)?;
    let (n, rings) = (b.int(32)?, b.int(40)?);
    require((4..=65_536).contains(&n) && (1..=n / 4).contains(&rings) && b.int(36)? == 0, "zone contour counts or arcs")?;
    let ends = 60 + 16 * n;
    let tables = ends + 4 * (rings + 1);
    require(
        b.int(ends)? == 0
            && b.int(ends + 4 * rings)? == n
            && b.int(tables + 2)? == n + 1
            && b.int(tables + 12 + 4 * n)? == n + 1
            && b.int(tables + 22 + 8 * n)? == rings + 1,
        "zone contour directory",
    )?;
    let mut loops = Vec::with_capacity(rings);
    let mut start = 0;
    for i in 1..=rings {
        let end = b.int(ends + 4 * i)?;
        require((start + 4..=n).contains(&end), "zone contour end")?;
        let mut ring = Vec::with_capacity(end - start);
        for j in start..end {
            let [x, y] = b.point(60 + 16 * j)?;
            ring.push(P2(x, y));
        }
        require(ring.pop() == ring.first().copied(), "open zone contour")?;
        let area = geom::area(&ring);
        require(if i == 1 { area > 0. } else { area < 0. }, "zone contour orientation")?;
        loops.push(ring);
        start = end;
    }
    let region = Region { outer: loops.remove(0), holes: loops };
    require(region.area() > 0., "empty zone")?;
    Ok(region)
}

fn interior(region: &Region, seed: P2) -> Result<P2> {
    if region_holds(region, seed) {
        return Ok(seed);
    }
    // Manually drawn zones can have their label outside their outline.
    // Choose a scan line away from the rings' vertices, then the midpoint
    // of its widest interior span.
    let mut heights = std::iter::once(&region.outer).chain(&region.holes).flatten().map(|p| p.1).collect::<Vec<_>>();
    heights.sort_by(f64::total_cmp);
    let band = heights.windows(2).max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0]))).ok_or("empty zone")?;
    let y = (band[0] + band[1]) / 2.;
    let mut cuts = Vec::new();
    for ring in std::iter::once(&region.outer).chain(&region.holes) {
        for (a, b) in geom::ring_edges(ring) {
            if (a.1 > y) != (b.1 > y) {
                cuts.push(a.0 + (y - a.1) * (b.0 - a.0) / (b.1 - a.1));
            }
        }
    }
    cuts.sort_by(f64::total_cmp);
    cuts.as_chunks::<2>()
        .0
        .iter()
        .max_by(|a, b| (a[1] - a[0]).total_cmp(&(b[1] - b[0])))
        .map(|pair| P2((pair[0] + pair[1]) / 2., y))
        .filter(|&p| region_holds(region, p))
        .ok_or_else(|| "no point inside zone".into())
}

type Categories = BTreeMap<usize, String>;

fn category(v: Data<'_>, id: Id, layout: Option<earlier::Layout>) -> Result<(usize, String)> {
    let at = match layout {
        Some(earlier::Layout::Short) if v.short(47)? == 3 => 52,
        Some(earlier::Layout::Indexed) if v.short(47)? == 129 => 55,
        _ => {
            let (name, _, def) = overrides::zone(v, id)?;
            return Ok((def.index as usize, name));
        }
    };
    let name = v.text(at)?;
    require(!name.trim().is_empty(), "empty zone category")?;
    Ok((v.short(at + 4 + 2 * v.int(at)?)?, name))
}

fn room(v: Data<'_>, level: Guid, categories: &Categories) -> Result<Room> {
    // The short category and pen fields precede the seed. The two
    // labels, height and calculated polygon keep their order after it.
    let (identifier, compact) = match (v.short(47)?, v.short(49)?) {
        (130, _) => (110, false),
        (4, 130) => (124, false),
        (4, 129) => (116, true),
        (4, 3) => (83, true),
        _ => return Err("unsupported zone revision".into()),
    };
    let length = v.int(identifier)?;
    require(length <= 65536, "zone identifier length")?;
    let at = identifier + 4 + 2 * length;
    let (index, name) = if compact { (v.short(at)?, at + 50) } else { (v.int(at + 2)?, at + 58) };
    let type_name = categories.get(&index).ok_or("missing zone category")?.clone();
    let [x, y] = v.point(name - 42)?;
    let number = name + 6 + 2 * v.int(name)?;
    require(v.short(name - 2)? == 1 && v.short(number - 2)? == 1, "zone text fields")?;
    let name = v.text(name)?;
    let height = number + 12 + 2 * v.int(number)?;
    let number = v.text(number)?;
    let limit_offset = v.mm(height)?;
    require(limit_offset > 0. && v.number(height - 8)? == 0. && v.number(height + 8)? == 0., "unsupported zone offsets")?;
    let region = calculated(v, height + 46)?;
    let point = interior(&region, P2(x, y))?;
    // One fixed outline is available regardless of the model's wall
    // measurement setting. Unfreezing restores ordinary wall tracing.
    let kept = Kept { centre: Some(region.clone()), finish: Some(region.clone()), each_wall: Some(region) };
    Ok(Room {
        type_name,
        level,
        point,
        name,
        number,
        params: Default::default(),
        base_offset: 0.,
        top_level: None,
        limit_offset,
        frozen: true,
        kept: Some(kept),
        floor: Default::default(),
        ceiling: Default::default(),
    })
}

pub(super) struct Zones {
    categories: Categories,
    count: usize,
}

impl Zones {
    pub(super) fn import(project: &mut Project<'_>) -> Result<Self> {
        let db = project.db;
        let mut categories = Categories::new();
        let mut ambiguous = HashSet::new();
        let layout = earlier::Layout::read(db);
        for &id in db.ids("zone-category") {
            if let Ok((index, name)) = category(db.get(id), id, layout)
                && categories.insert(index, name).is_some()
            {
                ambiguous.insert(index);
            }
        }
        categories.retain(|key, _| !ambiguous.contains(key));
        let mut count = 0;
        for &id in db.ids("zone") {
            project.progress.check()?;
            let mut add = || -> Result<()> {
                let v = db.get(id);
                let floor = project.databases.get(&db.link(v, "database")?).ok_or("missing zone storey")?;
                let level = project.levels.get(floor).ok_or("missing zone level")?;
                let room = room(v, native_guid(level.source), &categories)?;
                project.session.model_mut().types.room.entry(room.type_name.clone()).or_default();
                project.add_paper_element(id, Element::Room(room))
            };
            match add() {
                Ok(()) => {
                    count += 1;
                    project.report.partial(id, "room with fixed calculated boundary, nominal height and native room label");
                }
                Err(why) => project.report.skip("zone", id, &why),
            }
        }
        Ok(Self { categories, count })
    }

    pub(super) fn schedule(&self, project: &mut Project<'_>, id: Id, source: &SourceView, scheme: Data<'_>) -> Result<()> {
        let columns = report_fields::read(scheme)?;
        if columns.fields.len() == 1 {
            let sc = quantity(scheme, &columns, &source.name, &self.categories, &project.levels)?;
            require(sc.of == "region" || self.count > 0, "no imported rooms")?;
            openarchistudio_core::schedule::check(&project.session.model, &sc)?;
            project.add_paper_element(id, Element::Schedule(sc))?;
            project.report.partial(id, "live quantity of resolved elements with partial page styling");
            return Ok(());
        }
        require(self.count > 0, "no imported rooms")?;
        let filters = room_filters(scheme, &self.categories, &project.levels)?;
        require(columns.fields.len() == 3, "unsupported room list columns")?;
        let mut fields = Vec::new();
        let mut sort = Vec::new();
        for (i, (key, field)) in columns.fields.iter().enumerate() {
            let name = catalogues::property(*key, field.code, "room")?;
            require(
                matches!((i, name), (0, "Level" | "Number") | (1, "Name") | (2, "Area"))
                    && !field.subtotal
                    && (!field.total || name == "Area"),
                "unsupported room property or subtotal",
            )?;
            fields.push(Field {
                name: name.into(),
                heading: Some(if field.heading.is_empty() { &field.name } else { &field.heading }.clone()),
                total: field.total,
                precision: (name == "Area").then_some(2),
                ..Default::default()
            });
            if field.sorted {
                sort.push(Sort { field: name.into(), descending: false });
            }
        }
        let mut format = index::scheme_format(scheme, &columns)?;
        format.level_headings = sort.first().is_some_and(|s| s.field == "Level")
            && grouped_levels(scheme, columns.end, fields[2].total, &project.session.model).unwrap_or(false);
        let grouped = format.level_headings;
        let schedule = Schedule {
            name: source.name.clone(),
            of: "room".into(),
            fields,
            filters,
            sort,
            sheet_index: Some(format),
            ..Default::default()
        };
        openarchistudio_core::schedule::check(&project.session.model, &schedule)?;
        project.add_paper_element(id, Element::Schedule(schedule))?;
        if self.count != project.db.ids("zone").len() {
            project.report.partial(id, "room list missing unresolved zones");
        }
        project.report.partial(
            id,
            if grouped {
                "live room list with level headings and partial page styling"
            } else {
                "live room list without source subtables and full page styling"
            },
        );
        Ok(())
    }
}

/// The saved rows confirm the grouping rule, not the live membership.
/// A header starts a new storey, a detail references a zone, and the
/// final sum has no owner. Discard the cache after verifying every group.
fn grouped_levels(v: Data<'_>, end: usize, total: bool, m: &Model) -> Result<bool> {
    if v.short(43)? != 130 || v.byte(end + 45)? != 1 {
        return Ok(false);
    }
    let count = v.int(end + 72)?;
    require((1..=100_000).contains(&count), "invalid room list row count")?;
    v.bytes(end + 76, count * 162)?;
    let mut members = HashSet::new();
    let mut levels = HashSet::new();
    let mut header = false;
    let mut current = None;
    let mut summed = false;
    for i in 0..count {
        let p = end + 76 + 162 * i;
        if v.short(p)? != 5 {
            return Ok(false);
        }
        match (v.int(p + 2)?, v.int(p + 6)?, v.id(p + 10)?) {
            (0, 1, 0) if !header => header = true,
            (1, 0, id) if id != 0 && members.insert(id) => {
                let Some(Element::Room(r)) = m.elements.get(native_guid(id)) else { return Ok(false) };
                if header && levels.insert(r.level) {
                    current = Some(r.level);
                    header = false;
                } else if header || current != Some(r.level) {
                    return Ok(false);
                }
            }
            (0, 3, 0) if i + 1 == count => summed = true,
            _ => return Ok(false),
        }
    }
    Ok(!header && !levels.is_empty() && total == summed)
}

// A one-cell AC27 quantity has a single merged, unruled column.
// The saved row directory may still describe a previous selection.
// Keep the predicate and combine the current measurements instead.
fn quantity(
    b: Data<'_>,
    columns: &report_fields::Columns,
    name: &str,
    categories: &Categories,
    levels: &BTreeMap<i32, Level>,
) -> Result<Schedule> {
    let [(key, field)] = columns.fields.as_slice() else { return Err("expected one quantity".into()) };
    let rules = columns.title_at.checked_sub(335).ok_or("short quantity scheme")?;
    require(
        b.short(43)? == 130
            && field.sorted
            && !field.total
            && !field.subtotal
            && (0..10).all(|i| b.byte(rules + 6 + 17 * i).ok() == Some(0))
            && b.byte(columns.end + 45)? == 0,
        "unsupported single-column layout",
    )?;
    let (of, measure, filters) = match *key {
        0xfa3d8b9fd7392d47a258b988427c7ef9 => ("room", "Area", room_filters(b, categories, levels)?),
        0x98158bfc3b3e4f4abbce277f83bc8598 => ("room", "Volume", room_filters(b, categories, levels)?),
        0x52ca5cac9bf7504892a9bed7cb7c3847 => ("region", "Area", vec![region_filter(b)?]),
        _ => return Err("unsupported single quantity".into()),
    };
    Ok(Schedule {
        name: name.into(),
        of: of.into(),
        fields: vec![Field {
            name: measure.into(),
            heading: Some(if field.heading.is_empty() { &field.name } else { &field.heading }.clone()),
            total: true,
            precision: Some(2),
            ..Default::default()
        }],
        grouped: true,
        filters,
        sheet_index: Some(index::scheme_format(b, columns)?),
        ..Default::default()
    })
}

pub(super) fn criteria(b: Data<'_>, kind: f64) -> Result<(usize, usize)> {
    let dialect = schedules::Criteria::new(b)?;
    let at = index::first_criterion(b)?;
    let count = b.int(at - 13)?;
    require(
        dialect.header == 0 && (1..=64).contains(&count) && b.short(at - 7)? == 1 && dialect.element(at)? == kind && dialect.flag(at)? == 1,
        "unsupported element schedule criteria",
    )?;
    Ok((count, at + dialect.stride))
}

fn region_filter(b: Data<'_>) -> Result<Filter> {
    let (count, at) = criteria(b, 18.)?;
    require(count == 2 && b.short(at - 7)? == 9, "unsupported fill selection")?;
    let (filter, end) = schedules::Criteria::new(b)?.id_contains(at)?;
    require(
        b.id(end - 43)? == 0x454db5b151c9c9429af8898f0bf212ab && b.bytes(end - 9, 6)? == [4, 0, 1, 0, 0, 0],
        "unsupported fill criteria terminator",
    )?;
    Ok(filter)
}

fn room_filters(b: Data<'_>, categories: &Categories, levels: &BTreeMap<i32, Level>) -> Result<Vec<Filter>> {
    let (count, mut at) = criteria(b, 17.)?;
    if count == 2 && b.id(at)? == 0x4f5a48b0a8f79847a06a8efa6ec97e59 {
        // Storey numbers are signed indices in the source, independent of
        // the names the architect chose for the storeys and the schedule.
        let (value, end) = schedules::Criteria::new(b)?.text_value(at)?;
        require(
            b.short(at - 7)? == 1
                && b.id(end - 43)? == 0xed022079648de44d877e817d5cdf798f
                && b.bytes(end - 208, 6)? == [0, 0, 0, 0, 1, 1]
                && b.bytes(end - 9, 6)? == [4, 0, 1, 0, 0, 0],
            "unsupported room storey predicate",
        )?;
        let floor = value.parse::<i32>().map_err(|_| "invalid room storey number")?;
        let level = levels.get(&floor).ok_or("missing room storey")?;
        return Ok(vec![Filter { field: "Level".into(), op: Op::Equals, value: level.name.clone().into() }]);
    }
    let mut filters = Vec::new();
    let mut alternative = None;
    for _ in 1..count {
        // Category and storey criteria share a value representation.
        // Match the property ID beyond its variable-length caption as well.
        let units = b.int(at + 38)?;
        require(units <= 1024, "zone category caption")?;
        let shift = units * 2;
        require(
            b.id(at)? == 0x23c3a7befbace44d83fa22f8439fb713 && b.id(at + 207 + shift)? == 0x22c9b4857989ae41b7a2ed5db25821ad,
            "unsupported zone category predicate",
        )?;
        let op = match b.short(at - 7)? {
            1 => Op::Equals,
            6 => Op::NotEquals,
            _ => return Err("unsupported zone category comparison".into()),
        };
        let name = categories.get(&b.int(at + 24)?).ok_or("unknown zone category")?;
        // Only a complete parenthesised pair of equalities is an OR.
        // A missing closing marker must never broaden the selection.
        match (b.bytes(at + 42 + shift, 6)?, alternative.take()) {
            ([0, 0, 0, 0, 1, 1], None) => filters.push(Filter { field: "Type".into(), op, value: name.clone().into() }),
            ([1, 0, 0, 0, 0, 1], None) if op == Op::Equals => alternative = Some(name),
            ([0, 0, 1, 0, 1, 1], Some(first)) if op == Op::Equals => {
                filters.push(Filter { field: "Type".into(), op, value: serde_json::json!([first, name]) });
            }
            _ => return Err("unsupported grouped zone predicate".into()),
        }
        at += 250 + shift;
    }
    require(alternative.is_none() && b.bytes(at - 9, 6)? == [4, 0, 1, 0, 0, 0], "unsupported room criteria terminator")?;
    Ok(filters)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn put(bytes: &mut [u8], at: usize, n: u32) {
        bytes[at..at + 4].copy_from_slice(&n.to_le_bytes());
    }

    fn ring_table(v: &mut Vec<u8>, flags: u8, holes: bool) {
        let start = v.len();
        v.extend([2, 1, 0, 0, 0, 0, 1, flags, 0]);
        let at = v.len();
        let n = if holes { 10 } else { 5 };
        let rings = if holes { 2 } else { 1 };
        v.resize(at + 60, 0);
        put(v, at + 32, n);
        put(v, at + 40, rings);
        let points = [(0., 0.), (6., 0.), (6., 6.), (0., 6.), (0., 0.), (2., 2.), (2., 3.), (3., 3.), (3., 2.), (2., 2.)];
        for (x, y) in points.into_iter().take(n as usize) {
            v.extend(f64::to_le_bytes(x));
            v.extend(f64::to_le_bytes(y));
        }
        for i in 0..=rings {
            v.extend((i * 5).to_le_bytes());
        }
        for count in [n + 1, n + 1, rings + 1] {
            v.extend([1, 0]);
            v.extend(count.to_le_bytes());
            v.resize(v.len() + count as usize * 4, 0);
        }
        let size = (v.len() - start - 6) as u32;
        put(v, start + 2, size);
    }

    fn zone() -> Vec<u8> {
        let mut v = vec![0; 174];
        v[47] = 130;
        put(&mut v, 110, 1);
        put(&mut v, 118, 7);
        v[132..140].copy_from_slice(&2.5f64.to_le_bytes());
        v[140..148].copy_from_slice(&2.5f64.to_le_bytes());
        v.truncate(172);
        for text in ["Gallery", "A-12"] {
            v.extend([1, 0]);
            v.extend((text.encode_utf16().count() as u32).to_le_bytes());
            v.extend(text.encode_utf16().flat_map(u16::to_le_bytes));
        }
        v.extend([0; 8]);
        v.extend(3.2f64.to_le_bytes());
        v.extend([0; 38]);
        ring_table(&mut v, 31, false);
        v.extend([0, 3, 0, 1, 0, 0, 0]);
        ring_table(&mut v, 31, false);
        v.extend(1.5f64.to_le_bytes());
        v.extend([1, 0, 1, 0, 0, 0]);
        ring_table(&mut v, 15, true);
        v
    }

    #[test]
    fn optional_zone_outline_precedes_the_contributions() {
        let mut v = Vec::new();
        ring_table(&mut v, 31, false);
        v.push(1);
        ring_table(&mut v, 31, false);
        v.extend([3, 0, 0, 0, 0, 0, 1, 0, 1, 0, 0, 0]);
        ring_table(&mut v, 15, true);
        assert_eq!(calculated(Data(&v), 0).unwrap().holes.len(), 1);
        v.pop();
        assert!(calculated(Data(&v), 0).is_err());
    }

    #[test]
    fn earlier_zones_retain_the_label_seed_category_and_hole() {
        let original = zone();
        let categories = Categories::from([(7, "Gallery".into())]);
        for (revision, id, fields) in [(3, 83, 50), (129, 116, 50), (130, 124, 58)] {
            let at = id + 6;
            let mut b = vec![0; at + fields - 42];
            b[47] = 4;
            b[49] = revision;
            b[id] = 1;
            b[at + if fields == 50 { 0 } else { 2 }] = 7;
            b.extend_from_slice(&original[132..]);
            let r = room(Data(&b), native_guid(9), &categories).unwrap();
            assert_eq!(r.type_name, "Gallery");
            assert_eq!(r.number, "A-12");
            assert_eq!(r.kept.unwrap().centre.unwrap().holes.len(), 1);
            b[id] = 9;
            assert!(room(Data(&b), native_guid(9), &categories).is_err());
        }
    }

    #[test]
    fn zone_rooms_keep_the_calculated_hole_and_a_point_outside_it() {
        let mut v = zone();
        let categories = Categories::from([(7, "Exhibition".into())]);
        let r = room(Data(&v), native_guid(9), &categories).unwrap();
        assert_eq!((r.name.as_str(), r.number.as_str(), r.type_name.as_str()), ("Gallery", "A-12", "Exhibition"));
        assert_eq!(r.limit_offset, 3200.);
        let g = r.kept.unwrap().centre.unwrap();
        assert_eq!(g.area(), 35_000_000.);
        assert!(!region_holds(&g, P2(2500., 2500.)));
        assert!(region_holds(&g, r.point));
        v.pop();
        assert!(room(Data(&v), native_guid(9), &categories).is_err());
    }

    #[test]
    fn zone_room_lists_verify_level_breaks_and_regroup_live_areas_for_paper() {
        use openarchistudio_core::{schedule, sheet};
        let mut s = Session::new();
        let upper = s.model.guid(s.model.levels()[0].0);
        s.execute("level", &serde_json::json!({"name":"Z lower","elevation":-4000})).unwrap();
        let m = s.model_mut();
        let lower = m.guid(m.levels()[0].0);
        let categories = Categories::from([(7, "Exhibition".into())]);
        m.types.room.entry("Exhibition".into()).or_default();
        let ids = [0x6ab5cd432ceb4116947e0c3f35952a3fu128, 0x7ab5cd432ceb4116947e0c3f35952a3f, 0x8ab5cd432ceb4116947e0c3f35952a3f];
        for ((level, name), id) in [(lower, "Courtyard"), (lower, "Gallery"), (upper, "Exhibit")].into_iter().zip(ids) {
            let mut r = room(Data(&zone()), level, &categories).unwrap();
            r.name = name.into();
            let e = Element::Room(r);
            let local = m.insert(e.clone());
            m.elements.insert_as(local, native_guid(id), e).unwrap();
        }
        let mut b = vec![0; 76 + 6 * 162];
        b[43] = 130;
        b[45] = 1;
        put(&mut b, 72, 6);
        for (i, (kind, marker, id)) in
            [(0, 1, 0), (1, 0, ids[0]), (1, 0, ids[1]), (0, 1, 0), (1, 0, ids[2]), (0, 3, 0)].into_iter().enumerate()
        {
            let p = 76 + i * 162;
            b[p] = 5;
            put(&mut b, p + 2, kind);
            put(&mut b, p + 6, marker);
            b[p + 10..p + 26].copy_from_slice(&id.to_be_bytes());
        }
        assert!(grouped_levels(Data(&b), 0, true, m).unwrap());
        assert!(!grouped_levels(Data(&b), 0, false, m).unwrap());
        let index = schedule::SheetIndex {
            title: "Room register".into(),
            font: "Mono".into(),
            size: 2.5,
            metrics: None,
            row: 7.,
            title_size: None,
            title_row: None,
            column_rules: true,
            omit_title: false,
            omit_headings: false,
            omit_total: false,
            level_headings: true,
            alignment: vec![],
            widths: vec![30., 60., 20.],
            sheets: vec![],
            folder: None,
        };
        let names = ["Level", "Name", "Area"];
        let sc = Schedule {
            of: "room".into(),
            name: "Room register".into(),
            sheet_index: Some(index),
            fields: names.map(|name| Field { name: name.into(), total: name == "Area", ..Default::default() }).to_vec(),
            sort: names.map(|name| Sort { field: name.into(), descending: false }).to_vec(),
            ..Default::default()
        };
        schedule::check(m, &sc).unwrap();
        let table = schedule::table(m, &sc).unwrap();
        assert_eq!(table.rows.len(), 3);
        assert_eq!(table.rows[0][0], "Z lower");
        assert_eq!(table.totals.unwrap()[2].as_f64(), Some(105.));
        let printed = sheet::table_of(m, None, &sc);
        assert_eq!(printed.rows.len(), 6);
        assert_eq!(printed.rows[0][0], "Z lower");
        assert_eq!(printed.rows[1][0], "");
        assert_eq!(printed.rows[2][1], "Gallery");
        assert_eq!(printed.rows[5][0], "");
        assert!(printed.rows[5][2].starts_with("105"));
        let Some(Element::Room(r)) = m.elements.get_mut(native_guid(ids[2])) else { panic!() };
        r.level = lower;
        assert!(!grouped_levels(Data(&b), 0, true, m).unwrap());
        let printed = sheet::table_of(m, None, &sc);
        assert_eq!(printed.rows.len(), 5);
        assert_eq!(printed.rows[2][1], "Exhibit");
    }

    #[test]
    fn single_quantities_recompute_for_edited_room_types_and_region_marks() {
        use openarchistudio_core::{schedule, sheet};
        let definition = |kind: f64, key: Id| {
            let mut b = vec![0; 3200];
            b[43] = 130;
            let first = 153;
            b[first - 7] = 1;
            b[first..first + 16].copy_from_slice(&0x7e33bfe0c240c44386e5fb8f2186d7f1u128.to_be_bytes());
            b[first + 24..first + 32].copy_from_slice(&kind.to_le_bytes());
            b[first + 50] = 1;
            // A one-column report with no ruling and a left-aligned value.
            let rules = 1700;
            for i in 0..10 {
                let at = rules - 57 - 8 - 75 * i;
                b[at - 10..at - 2].copy_from_slice(&2f64.to_le_bytes());
                b[at - 2] = 1;
                put(&mut b, at, 4);
                b[at + 4..at + 12].copy_from_slice(b"M\0o\0n\0o\0");
                b[at + 14..at + 22].copy_from_slice(&8f64.to_le_bytes());
                let p = rules + 17 * i;
                b[p..p + 6].copy_from_slice(&[1, 2, 11, 0, 0, 0]);
            }
            let mut heading = rules + 335;
            for property in [0, key] {
                b[heading - 2] = 1;
                put(&mut b, heading, 4);
                b[heading + 4..heading + 12].copy_from_slice(b"D\0a\0t\0a\0");
                b[heading + 20..heading + 28].copy_from_slice(&40f64.to_le_bytes());
                let at = heading + 152;
                b[at - 100] = 1;
                b[at - 66] = 1;
                b[at - 22..at - 16].copy_from_slice(&[4, 2, 215, 0, 0, 0]);
                b[at + 115..at + 131].copy_from_slice(&property.to_be_bytes());
                b[at + 215 + 43] = 1;
                heading = at + 215 + 97;
            }
            b
        };
        let categories = Categories::from([(7, "Workshop".into()), (8, "Vault".into()), (9, "Shop".into())]);
        let read = |b: &[u8]| quantity(Data(b), &report_fields::read(Data(b))?, "Works", &categories, &BTreeMap::new());
        let mut b = definition(17., 0xfa3d8b9fd7392d47a258b988427c7ef9);
        put(&mut b, 140, 3);
        let p = 153 + 254;
        for (at, code, flags) in [(p, 7, [1, 0, 0, 0, 0, 1]), (p + 250, 9, [0, 0, 1, 0, 1, 1])] {
            b[at - 7] = 1;
            b[at..at + 16].copy_from_slice(&0x23c3a7befbace44d83fa22f8439fb713u128.to_be_bytes());
            put(&mut b, at + 24, code);
            b[at + 42..at + 48].copy_from_slice(&flags);
            b[at + 207..at + 223].copy_from_slice(&0x22c9b4857989ae41b7a2ed5db25821adu128.to_be_bytes());
        }
        b[p + 491..p + 497].copy_from_slice(&[4, 0, 1, 0, 0, 0]);
        b[113..115].copy_from_slice(&[1, 0]);
        let captions = read(&b).unwrap().sheet_index.unwrap();
        assert!(captions.omit_title && !captions.omit_headings);
        b[114] = 2;
        assert!(read(&b).is_err());
        b[114] = 1;
        let mut sc = read(&b).unwrap();
        assert!(sc.sheet_index.as_ref().is_some_and(|page| page.omit_title && page.omit_headings));
        let mut s = Session::new();
        let m = s.model_mut();
        let level = m.guid(m.levels()[0].0);
        let mut r = room(Data(&zone()), level, &categories).unwrap();
        for name in categories.values() {
            m.types.room.entry(name.clone()).or_default();
            r.type_name.clone_from(name);
            m.insert(Element::Room(r.clone()));
        }
        schedule::check(m, &sc).unwrap();
        let t = schedule::table(m, &sc).unwrap();
        assert_eq!(t.ids[0].len(), 2);
        assert_eq!(t.rows[0][0].as_f64(), Some(70.));
        assert_eq!(sheet::table_of(m, None, &sc).rows.len(), 1);
        r.type_name = "Workshop".into();
        m.insert(Element::Room(r));
        assert_eq!(schedule::table(m, &sc).unwrap().rows[0][0].as_f64(), Some(105.));
        sc.filters[0].value = json!(["Shop", 7]);
        assert!(schedule::check(m, &sc).is_err());
        b[p + 250 + 44] = 0;
        assert!(read(&b).is_err());

        let mut b = definition(18., 0x52ca5cac9bf7504892a9bed7cb7c3847);
        put(&mut b, 140, 2);
        b[p - 7] = 9;
        b[p..p + 16].copy_from_slice(&0x4f5a48b0a8f79847a06a8efa6ec97e59u128.to_be_bytes());
        b[p + 16..p + 26].copy_from_slice(&[2, 0, 2, 0, 0, 0, 0, 0, 1, 0]);
        put(&mut b, p + 26, 2);
        b[p + 30..p + 34].copy_from_slice(b"R\0X\0");
        b[p + 34..p + 44].copy_from_slice(&[0, 0, 1, 0, 0, 0, 0, 0, 1, 0]);
        let end = p + 30 + 226;
        b[end - 43..end - 27].copy_from_slice(&0x454db5b151c9c9429af8898f0bf212abu128.to_be_bytes());
        b[end - 9..end - 3].copy_from_slice(&[4, 0, 1, 0, 0, 0]);
        let sc = read(&b).unwrap();
        let mut s = Session::new();
        s.execute("parameter", &json!({"name":"Element ID","categories":["region"]})).unwrap();
        let reply = s.execute("filled_region", &json!({"sketch":[[[0,0],[4000,0]],[[4000,0],[0,3000]],[[0,3000],[0,0]]]})).unwrap();
        schedule::check(&s.model, &sc).unwrap();
        assert!(schedule::table(&s.model, &sc).unwrap().rows.is_empty());
        s.execute("modify", &json!({"id":reply["id"],"params":{"Element ID":"Block-RX-2"}})).unwrap();
        assert_eq!(schedule::table(&s.model, &sc).unwrap().rows[0][0].as_f64(), Some(6.));
        s.execute("modify", &json!({"id":reply["id"],"params":{"Element ID":"Drop"}})).unwrap();
        assert!(schedule::table(&s.model, &sc).unwrap().rows.is_empty());
        b[p - 7] = 1;
        assert!(read(&b).is_err());
    }

    #[test]
    fn zone_room_lists_use_the_type_predicate_and_reject_grouped_criteria() {
        let mut b = vec![0; 800];
        b[43] = 130;
        put(&mut b, 140, 2);
        let first = 153;
        b[first - 7] = 1;
        b[first..first + 16].copy_from_slice(&0x7e33bfe0c240c44386e5fb8f2186d7f1u128.to_be_bytes());
        b[first + 24..first + 32].copy_from_slice(&17f64.to_le_bytes());
        b[first + 50] = 1;
        let at = first + 254;
        b[at - 7] = 6;
        b[at..at + 16].copy_from_slice(&0x23c3a7befbace44d83fa22f8439fb713u128.to_be_bytes());
        put(&mut b, at + 24, 8);
        let caption = "Category";
        put(&mut b, at + 38, caption.len() as u32);
        let end = at + 42 + 2 * caption.len();
        for (pair, ch) in b[at + 42..end].as_chunks_mut::<2>().0.iter_mut().zip(caption.encode_utf16()) {
            pair.copy_from_slice(&ch.to_le_bytes());
        }
        b[end + 4..end + 6].copy_from_slice(&[1, 1]);
        b[end + 165..end + 181].copy_from_slice(&0x22c9b4857989ae41b7a2ed5db25821adu128.to_be_bytes());
        b[end + 199..end + 205].copy_from_slice(&[4, 0, 1, 0, 0, 0]);
        let categories = Categories::from([(7, "Exhibition".into()), (8, "Shaft".into())]);
        let filters = room_filters(Data(&b), &categories, &BTreeMap::new()).unwrap();
        let mut s = Session::new();
        let m = s.model_mut();
        let level = m.guid(m.levels()[0].0);
        let mut r = room(Data(&zone()), level, &categories).unwrap();
        for name in categories.values() {
            m.types.room.entry(name.clone()).or_default();
            r.type_name.clone_from(name);
            m.insert(Element::Room(r.clone()));
        }
        let fields = ["Type", "Area"].map(|name| Field { name: name.into(), ..Default::default() }).to_vec();
        let sc = Schedule { name: "All public areas".into(), of: "room".into(), fields, filters, ..Default::default() };
        openarchistudio_core::schedule::check(m, &sc).unwrap();
        let table = openarchistudio_core::schedule::table(m, &sc).unwrap();
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0][0], "Exhibition");
        b[end] = 1;
        assert!(room_filters(Data(&b), &categories, &BTreeMap::new()).is_err());

        let levels = BTreeMap::from([(-2, Level { source: 2, name: "Lower hall".into(), elevation: -6. })]);
        b[at - 7..].fill(0);
        b[at - 7] = 1;
        b[at..at + 16].copy_from_slice(&0x4f5a48b0a8f79847a06a8efa6ec97e59u128.to_be_bytes());
        b[at + 16..at + 26].copy_from_slice(&[2, 0, 2, 0, 0, 0, 0, 0, 1, 0]);
        put(&mut b, at + 26, 2);
        b[at + 30..at + 34].copy_from_slice(b"-\x002\x00");
        b[at + 34..at + 44].copy_from_slice(&[0, 0, 1, 0, 0, 0, 0, 0, 1, 0]);
        let end = at + 256;
        b[end - 204..end - 202].fill(1);
        b[end - 43..end - 27].copy_from_slice(&0xed022079648de44d877e817d5cdf798fu128.to_be_bytes());
        b[end - 9..end - 3].copy_from_slice(&[4, 0, 1, 0, 0, 0]);
        assert!(room_filters(Data(&b), &categories, &BTreeMap::new()).is_err());
        let filters = room_filters(Data(&b), &categories, &levels).unwrap();
        assert_eq!(filters[0].field, "Level");
        assert_eq!(filters[0].value, "Lower hall");
        b[end - 43] ^= 1;
        assert!(room_filters(Data(&b), &categories, &levels).is_err());
    }
}
