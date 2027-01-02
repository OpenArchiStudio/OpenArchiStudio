//! Placed surface schemes measure the current faces of selected elements.
//! Neither a cached owner list nor a cached area is a source of quantities.
use super::*;
use openarchistudio_core::{
    model::Schedule,
    schedule::{Field, Filter, MAX_FIELDS, Op, Sort},
};

#[derive(Clone, Copy)]
pub(super) enum Attribute {
    Surface,
    Material,
}

pub(super) fn selection(b: Data<'_>, attributes: &HashMap<usize, String>, kind: Attribute) -> Result<Vec<String>> {
    let c = schedules::Criteria::new(b)?;
    let name = b.int(81)?;
    require(c.header == 0 && name <= 65536, "unsupported finish scheme")?;
    let code = b.int(87 + 2 * name)?;
    require(code <= 65536, "finish scheme code")?;
    let first = 153 + 2 * (name + code);
    let count = b.int(first - 13)?;
    let owners: &[f64] = match kind {
        Attribute::Surface => &[1.],
        Attribute::Material => &[1., 9., 2.],
    };
    require(count > owners.len() && count <= MAX_FIELDS, "unsupported attribute group")?;
    let mut at = first;
    for (i, &owner) in owners.iter().enumerate() {
        require(
            b.short(at - 7)? == 1 && c.element(at)? == owner && b.bytes(at + 46, 6)? == [0, 0, 0, 0, u8::from(i + 1 == owners.len()), 1],
            "unsupported attribute owner",
        )?;
        at += c.stride;
    }
    let count = count - owners.len();
    let mut property = None;
    let mut names = Vec::new();
    for i in 0..count {
        // Attribute indices also occur in layer and building-material
        // predicates. Require an equality on the same attribute property
        // throughout one complete group, with no trailing conditions.
        require(
            b.short(at - 7)? == 1
                && b.id(at)? == 0x992035b625bdba45bfbebcb486224a5d
                && b.bytes(at + 16, 10)? == [2, 0, 2, 0, 0, 0, 0, 0, 1, 0]
                && b.bytes(at + 30, 10)? == [0, 0, 1, 0, 0, 0, 0, 0, 1, 0]
                && matches!(
                    (kind, b.text(at + 40)?.as_str()),
                    (Attribute::Surface, "Surface" | "Покрытие") | (Attribute::Material, "Building Material" | "Строительный Материал")
                ),
            "unsupported schedule attribute",
        )?;
        let flags = at + 44 + 2 * b.int(at + 40)?;
        let key = b.id(flags + 165)?;
        let last = i + 1 == count;
        let open = u8::from(count > 1 && i == 0);
        let close = u8::from(count > 1 && last);
        require(
            key != 0 && *property.get_or_insert(key) == key && b.bytes(flags, 6)? == [open, 0, close, 0, u8::from(last), 1],
            "unsupported finish alternatives",
        )?;
        let value = attributes.get(&b.int(at + 26)?).ok_or("unknown schedule attribute")?;
        names.push(value.clone());
        at = flags + 208;
    }
    require(b.bytes(at - 9, 6)? == [4, 0, 1, 0, 0, 0], "unsupported finish terminator")?;
    Ok(names)
}

impl Project<'_> {
    pub(super) fn finish_schedule(&mut self, id: Id, source: &SourceView, scheme: Data<'_>) -> Result<()> {
        let names = selection(scheme, &self.surfaces, Attribute::Surface)?;
        let columns = report_fields::read(scheme)?;
        let [(key, surface), (0, area)] = columns.fields.as_slice() else { return Err("unsupported finish columns".into()) };
        require(
            *key == 0xc98b270d5c6cc848a339ee710606e848
                && area.code == -1592
                && surface.sorted
                && !surface.total
                && !surface.subtotal
                && !area.subtotal
                && scheme.byte(columns.end + 45)? == 0,
            "unsupported finish layout",
        )?;
        let mut page = index::page_format(scheme, &columns, Vec::new())?;
        page.omit_total = !area.total;
        let fields = [("Surface", surface), ("Area", area)]
            .into_iter()
            .map(|(name, f)| Field {
                name: name.into(),
                heading: Some(if f.heading.is_empty() { &f.name } else { &f.heading }.clone()),
                total: name == "Area",
                precision: (name == "Area").then_some(2),
                ..Default::default()
            })
            .collect();
        let sc = grouped(&source.name, names, fields, page);
        openarchistudio_core::schedule::check(&self.session.model, &sc)?;
        self.add_paper_element(id, Element::Schedule(sc))?;
        self.report.partial(id, "live wall finish areas with partial contact and page settings");
        Ok(())
    }
}

fn grouped(name: &str, names: Vec<String>, fields: Vec<Field>, page: openarchistudio_core::schedule::SheetIndex) -> Schedule {
    Schedule {
        of: "finish".into(),
        name: name.into(),
        sheet_index: Some(page),
        fields,
        filters: vec![
            Filter { field: "Category".into(), op: Op::Equals, value: "wall".into() },
            Filter { field: "Surface".into(), op: Op::Equals, value: names.into() },
        ],
        sort: vec![Sort { field: "Surface".into(), descending: false }],
        grouped: true,
        ..Default::default()
    }
}

#[test]
fn wall_finish_selection_requires_a_closed_group_of_known_attributes() {
    use openarchistudio_core::schedule;
    let surfaces = HashMap::from([(8, "Timber".to_owned()), (3, "Ochre".to_owned())]);
    let first = 153;
    let start = first + 254;
    let step = 252 + 14;
    let end = start + step * 2;
    let mut b = vec![0; end];
    b[43] = 130;
    b[first - 13] = 3;
    b[first - 7] = 1;
    b[first..first + 16].copy_from_slice(&0x7e33bfe0c240c44386e5fb8f2186d7f1u128.to_be_bytes());
    b[first + 24..first + 32].copy_from_slice(&1f64.to_le_bytes());
    b[first + 50..first + 52].fill(1);
    for (at, index, flags) in [(start, 8, [1, 0, 0, 0, 0, 1]), (start + step, 3, [0, 0, 1, 0, 1, 1])] {
        b[at - 7] = 1;
        b[at..at + 16].copy_from_slice(&0x992035b625bdba45bfbebcb486224a5du128.to_be_bytes());
        b[at + 16] = 2;
        b[at + 18] = 2;
        b[at + 24] = 1;
        b[at + 26] = index;
        b[at + 32] = 1;
        b[at + 38] = 1;
        b[at + 40] = 7;
        for (i, c) in b"Surface".iter().enumerate() {
            b[at + 44 + 2 * i] = *c;
        }
        b[at + 58..at + 64].copy_from_slice(&flags);
        b[at + 58 + 165] = 3;
    }
    b[end - 9] = 4;
    b[end - 7] = 1;
    let read = |b: &[u8]| selection(Data(b), &surfaces, Attribute::Surface);
    assert_eq!(read(&b).unwrap(), ["Timber", "Ochre"]);
    for i in [first - 7, start + 26, start + 44, start + step + 60, start + step + 58 + 165, end - 9] {
        let mut bad = b.clone();
        bad[i] = 0;
        assert!(read(&bad).is_err());
    }
    let mut s = Session::new();
    let sc = grouped(
        "Exterior",
        read(&b).unwrap(),
        vec![Field { name: "Surface".into(), ..Default::default() }, Field { name: "Area".into(), total: true, ..Default::default() }],
        serde_json::from_value(
            json!({"title":"Envelope","font":"Mono","size":2.5,"row":8.0,"widths":[50.,30.],"sheets":[],"omit_total":true}),
        )
        .unwrap(),
    );
    for y in [0, 5000] {
        let wall = s.execute("wall", &json!({"points":[[0,y],[4000,y]],"type":"Exterior - 300mm","height":3000})).unwrap();
        s.execute("paint", &json!({"ids":wall["ids"],"face":"exterior","material":"Timber"})).unwrap();
    }
    schedule::check(&s.model, &sc).unwrap();
    let table = |s: &Session| schedule::table(&s.model, &sc).unwrap();
    let both = table(&s);
    assert_eq!(both.rows.len(), 1);
    assert_eq!(both.rows[0][0], "Timber");
    assert!(both.totals.is_none());
    s.execute("undo", &json!({})).unwrap();
    let one = table(&s);
    assert_eq!(one.rows.len(), 1);
    let area = one.rows[0][1].as_f64().unwrap();
    assert!(area > 0. && (both.rows[0][1].as_f64().unwrap() - 2. * area).abs() < 1e-6);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(table(&s).rows, both.rows);
}
