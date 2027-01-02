//! Read the criterion tree and the element property columns of a scheme.
//! A schedule's cached rows can be from a different scheme after a copy.
//! Build a live table only for predicates we can evaluate completely.
use super::{Data, Id, Records, Result, marks::ELEMENT_ID, native_guid, require};
use openarchistudio_core::{
    browser::SourceReport,
    model::{Element, Model, Schedule},
    schedule::{Field, Filter, Op, Sort},
};
use std::collections::BTreeMap;

// AC27 stores a numeric element type, AC30 stores the ROF class GUID.
// Category-value filters in AC30 share the field tag but do not name a
// class. Keep those separate and reject unknown classes in live schedules.
pub(super) struct Criteria<'a> {
    data: Data<'a>,
    pub stride: usize,
    pub extra: usize,
    pub header: usize,
}

impl<'a> Criteria<'a> {
    pub fn new(data: Data<'a>) -> Result<Self> {
        Ok(match data.short(43)? {
            130 => Self { data, stride: 254, extra: 0, header: 0 },
            131 => Self { data, stride: 272, extra: 10, header: 4 },
            _ => return Err("unsupported criteria format".into()),
        })
    }

    pub fn element(&self, at: usize) -> Result<f64> {
        if self.header == 0 {
            require(self.data.id(at)? == 0x7e33bfe0c240c44386e5fb8f2186d7f1, "element criterion")?;
            return self.data.number(at + 24);
        }
        require(self.data.id(at)? == 0x5ba38b7f11ed5247aff1d4bcf0a0317d, "element class criterion")?;
        let code = match self.data.id(at + 24)? {
            0 => 0,
            0xea1de36e221d7b489464ebef72c2c497 => 9,
            0x46ee2f8f3f6aac41a32b69e44dc6276d => 10,
            0x2e33d03ae2ef1a4992a65b14bfdd7229 => 17,
            0xbd19ff350a0a374289b8536f4b5d0d75 => 39,
            0x3d2db16730c3d1408c43887d5c5e2b01 => 40,
            0x71414c8354966046aaed05b2bf046e2a => 41,
            0xe535c29ba97b154db825d0a898b5c21b => 42,
            0x8870694e21d97044b8d350425e05eaa5 => 43,
            0x6ef0a954293e304888803cf85eb0ad27 => 44,
            0x7c7cb8797a604d4daf57d57c7e92c8de => 50,
            0x9756eb59ba837848bdd460e7a3ffc9f5 => 52,
            0x9e6a18376e8a0044b0efc0545e4ac3bf => 53,
            0xf9501618bec1cc4f8581f4f4f756d906 => 54,
            0x1fe1c6a6774fb147a328f7ac3fa37a5f => 55,
            0x9933f3121b116241ad9934ccf0713f46 => 56,
            0x9a13a3f44455cf4fb9d4bd231992da4b => 57,
            0x62125bbd6c31d24f8eff64f58d76308f => 58,
            0x9995f52972f9f744af1d1f24770725c3 => 59,
            0x9d98dc1d6d8d8642ad6bcf46e9d7cb3a => 63,
            0xd1d5ae0cec97134d85a3bc42ec49c354 => 64,
            0x529622de07a5084ca81e536f20ad1660 => 65,
            0xed10259d1b36774fbadff6af6008b907 => 66,
            0xd4c915efc6a0c04b868eeb4b2625f50d => 67,
            0x793053542b888547b6b247054ed0b0ff => 68,
            class => match super::rof::role(class) {
                Some("wall") => 1,
                Some("column") => 2,
                Some("beam") => 3,
                Some("window") => 4,
                Some("door") => 5,
                Some("object") => 6,
                Some("floor") => 8,
                Some("hatch") => 18,
                Some("riser") => 48,
                Some("tread") => 49,
                Some("colseg") => 70,
                Some("beamseg") => 71,
                _ => return Err("unknown element class in schedule".into()),
            },
        };
        Ok(f64::from(code))
    }

    pub fn flag(&self, at: usize) -> Result<usize> {
        self.data.byte(at + if self.header == 0 { 50 } else { 58 })
    }

    pub fn text_value(&self, at: usize) -> Result<(String, usize)> {
        let b = self.data;
        const CODE: Id = 0x4f5a48b0a8f79847a06a8efa6ec97e59;
        let p = at + 26;
        require(b.id(at)? == CODE && b.bytes(at + 16, 10)? == [2, 0, 2, 0, 0, 0, 0, 0, 1, 0], "unsupported schedule conditions")?;
        let value = b.text(p)?;
        let op = p + 2 * b.int(p)?;
        require(!value.is_empty() && b.bytes(op + 4, 10)? == [0, 0, 1, 0, 0, 0, 0, 0, 1, 0], "unsupported text criterion")?;
        let next = op + 2 * b.int(op + 14)? + 226 + self.extra;
        Ok((value, next))
    }

    pub fn id_contains(&self, at: usize) -> Result<(Filter, usize)> {
        let (value, next) = self.text_value(at)?;
        Ok((Filter { field: ELEMENT_ID.into(), op: Op::Contains, value: value.into() }, next))
    }
}

pub(super) fn schemes(db: &Records) -> BTreeMap<Id, Data<'_>> {
    ["schedule-scheme", "component-scheme", "surface-scheme"]
        .into_iter()
        .flat_map(|role| db.ids(role))
        .filter_map(|&id| {
            let b = db.get(id);
            let code = 87 + 2 * b.int(81).ok()?;
            let key = b.id(49).ok()?;
            (b.id(code + 4 + 2 * b.int(code).ok()?).ok()? == key).then_some((key, b))
        })
        .collect()
}

fn column(key: Id) -> Result<&'static str> {
    Ok(match key {
        0x331f227e9b82bc4fa670e74dabce6289 => ELEMENT_ID,
        0xb8ec9411c505a24e9cc68096849840c8 => "All Surfaces",
        0x48341ba2507e6146b57a39841dd2fa1f => "Top Surface Area",
        0xa72176f2dacf74468d144184eb3d210f => "Bottom Surface Area",
        0x768db2deb6c9904d8260857cd91ffa0d => "Edge Surface Area",
        0x98158bfc3b3e4f4abbce277f83bc8598 => "Net Volume",
        0xee8efb3cbb22fc449b501c73ed16ac42 => "Gross Top Surface Area",
        0x2134b6fa2ce3c04092382ece1bb1f499 => "Gross Bottom Surface Area",
        0x3b9a6cb004d3ab45a581e6b42d104950 => "Gross Edge Surface Area",
        0xb7473adb2397eb47b8bf224761379150 => "Gross Volume",
        0x8aa5a46a2fd3ab4abd84e881f55d4122 => "Surface Area",
        _ => return Err("unknown schedule property".into()),
    })
}

fn read(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let c = Criteria::new(b)?;
    let first = 153 + 2 * b.int(81)?;
    require(b.int(first - 13)? == 3 && c.element(first)? == 0., "unsupported schedule conditions")?;
    let (filter, last) = c.id_contains(first + c.stride)?;
    let of = match c.element(last)? {
        8. => "floor",
        6. => "component",
        _ => return Err("unsupported schedule category".into()),
    };
    let title = last + c.stride + 1234 + c.header;
    require(title == columns.title_at, "inconsistent schedule title")?;
    let mut sc = Schedule { name: item.name.clone(), of: of.into(), filters: vec![filter], ..Default::default() };
    for (key, field) in &columns.fields {
        let name = column(*key)?;
        let total = field.total && !matches!(name, ELEMENT_ID | "All Surfaces");
        let precision = match name {
            ELEMENT_ID | "All Surfaces" => None,
            "Gross Volume" | "Net Volume" => Some(4),
            _ => Some(2),
        };
        let subtotal = field.subtotal;
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(if field.heading.is_empty() { &field.name } else { &field.heading }.clone()),
            total,
            subtotal,
            precision,
            ..Default::default()
        });
        if field.sorted {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    openarchistudio_core::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

/// A component scheme addresses the construction layers, not a library
/// object. Blank records in the field tree are spanning column headings.
fn materials(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let mut sc = Schedule { name: item.name.clone(), of: "buildingmaterial".into(), ..Default::default() };
    let offset = 2 * b.int(81)?;
    let c = Criteria::new(b)?;
    let count = b.int(140 + offset)?;
    if count != 0 {
        require(count == 7, "unsupported material filter")?;
        for (i, kind) in [1., 2., 3., 8., 9., 71., 70.].into_iter().enumerate() {
            let at = offset + 153 + i * c.stride;
            require(c.element(at)? == kind && c.flag(at)? == usize::from(i >= 4), "unsupported material criterion")?;
        }
        // Wall, column, beam, slab and roof. The last two exclusions are
        // non-physical items, absent from a material breakdown.
        for value in ["ceiling", "footing"] {
            sc.filters.push(Filter { field: "Category".into(), op: Op::NotEquals, value: value.into() });
        }
    }
    require(columns.title_at == offset + 1327 + c.header + count * c.stride, "unsupported material header")?;
    for (key, f) in &columns.fields {
        let name = match *key {
            0 if f.code == 0 && f.name.is_empty() => continue,
            0x6f8fa5693bdd8d47b5ef09a16bd0c548 => "Mark",
            0x53628225f226304dbe1b0ffbb1314903 => "Layer",
            0xce6c902e429a494eae45193d0d709cc4 => "Cut Pattern",
            0xa0562790d1712b40b639640ba5837a95 => "ID",
            0xcbc536a926513541bd87d2a46aef5a07 => "Material",
            0x3403ff88b9fa104b936133d4b6903b91 => "Thickness",
            0xfa71a3b532fd8746adad6dde020cce0a => "Volume",
            0xd219a7a603c31d4e8c29c33b6d03e2a5 => "Area",
            _ => return Err("unsupported construction field".into()),
        };
        let label = if f.heading.is_empty() { &f.name } else { &f.heading };
        let heading = if name == "Thickness" {
            // Thickness is a length in the project's display units.
            label.split('[').next().unwrap_or(label).trim_end().to_owned()
        } else {
            label.clone()
        };
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(heading),
            total: f.total,
            precision: match name {
                "Volume" => Some(4),
                "Area" => Some(2),
                _ => None,
            },
            ..Default::default()
        });
        if f.sorted {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    openarchistudio_core::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

/// Surface schemes carry a second, independent condition block for the
/// elements which cover the measured finish.
fn surfaces(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let mut sc = Schedule { name: item.name.clone(), of: "finish".into(), ..Default::default() };
    let offset = 2 * b.int(81)?;
    let count = b.int(140 + offset)?;
    let c = Criteria::new(b)?;
    let start = 153 + offset;
    let category = |pos, value: f64, end: bool| -> Result<()> {
        require(c.element(pos)? == value && c.flag(pos)? == usize::from(end), "unsupported finish category")
    };
    let last = match count {
        3 => {
            category(start, 0., true)?;
            start + c.stride
        }
        7 => {
            // Window, door, skylight or corner window. The following
            // predicate excludes a substring in the finish name.
            for (i, n) in [4., 5., 44., 4.].into_iter().enumerate() {
                category(start + c.stride * i, n, i == 3)?;
            }
            let p = start + 4 * c.stride;
            require(b.id(p)? == 0x4f5a48b0a8f79847a06a8efa6ec97e59 && b.byte(p + 24)? == 1, "unsupported finish predicate")?;
            let text = b.text(p + 26)?;
            require(!text.is_empty(), "empty finish condition")?;
            sc.filters.push(Filter { field: "Opening".into(), op: Op::Equals, value: true.into() });
            sc.filters.push(Filter { field: "Surface".into(), op: Op::NotContains, value: text.into() });
            p + 252 + c.extra + 2 * b.int(p + 26)?
        }
        9 => {
            for (i, n) in [1., 2., 3., 8., 9.].into_iter().enumerate() {
                category(start + c.stride * i, n, false)?;
            }
            let p = start + 5 * c.stride;
            require(b.id(p)? == 0xb925cea2602c52488ac062fefe90d34f && b.byte(p + 27)? == 1, "unsupported stair predicate")?;
            category(p + 247 + c.extra, 43., true)?;
            sc.filters.push(Filter { field: "Construction".into(), op: Op::Equals, value: true.into() });
            p + 247 + c.extra + c.stride
        }
        _ => return Err("unsupported surface criteria".into()),
    };
    category(last, 71., true)?;
    category(last + c.stride, 70., true)?;
    require(columns.title_at == last + 2 * c.stride + 1174 + c.header, "unsupported surface header")?;
    if let Some(at) = b.0.len().checked_sub(if c.header == 0 { 4676 } else { 4984 })
        && b.id(at)? == 0x992035b625bdba45bfbebcb486224a5d
    {
        require(b.int(at - 13)? == 18, "unsupported contact group")?;
        let key = b.int(at + 26)?.checked_add(5).ok_or("invalid contact layer combination")?;
        sc.contact_layers = Some(u32::try_from(key).map_err(|_| "invalid contact layers")?);
    }
    for (key, f) in &columns.fields {
        let name = match (*key, f.code) {
            (0x00a26ba1c1271a4d9c7f4f2f9c5c6e21, _) => "Category",
            (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) => "Mark",
            (0xc98b270d5c6cc848a339ee710606e848, _) => "Surface",
            (0x5ebe1845efaa034ab77f64d95f7ac219, _) => "Surface Override",
            (0x9f74e505e2a8a845bc4dcef89b76b079, _) => "RGB",
            (0x42f22a8fb9a6bf468b3aa9ae5a9d0eac, _) => "Surface Pattern",
            (0, -1600) => "Axonometric Preview",
            (0, -1596) => "Color",
            (0, -1592) => "Area",
            _ => return Err("unsupported finish field".into()),
        };
        let label = if f.heading.is_empty() { &f.name } else { &f.heading };
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(label.clone()),
            total: f.total && name == "Area",
            precision: (name == "Area").then_some(2),
            ..Default::default()
        });
        if f.sorted && !openarchistudio_core::schedule::is_preview(name) {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    openarchistudio_core::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

// The subject is a model element, with category-specific cells left
// empty on other kinds of elements. Both scheme headers store a second
// counted string (the optional code) after the title.
fn inventory(m: &Model, item: &SourceReport, b: Data<'_>, columns: &super::report_fields::Columns) -> Result<Element> {
    let title = 2 * b.int(81)?;
    let offset = title + 2 * b.int(87 + title)?;
    let c = Criteria::new(b)?;
    let excluded: &[u8] = match b.int(140 + offset)? {
        3 => &[71, 70],
        24 => &[39, 40, 41, 42, 48, 49, 50, 52, 53, 54, 55, 56, 57, 58, 59, 63, 64, 65, 66, 67, 68, 71, 70],
        _ => return Err("unsupported inventory predicate count".into()),
    };
    for (i, code) in std::iter::once(0).chain(excluded.iter().copied()).enumerate() {
        let p = 153 + offset + i * c.stride;
        require(
            c.element(p)? == f64::from(code) && c.flag(p)? == 1 && b.short(p - 7)? == if i == 0 { 1 } else { 6 },
            "unsupported inventory condition",
        )?;
    }
    let mut sc = Schedule { name: item.name.clone(), of: "inventory".into(), ..Default::default() };
    for (key, f) in &columns.fields {
        let (name, precision) = match (*key, f.code) {
            (0x00a26ba1c1271a4d9c7f4f2f9c5c6e21, -1604) => ("Category", None),
            (0x6f8fa5693bdd8d47b5ef09a16bd0c548, -1604) => ("Mark", None),
            (0x5723b6c48912434da3f6ab02b192864c, -1604) => ("Height", None),
            (0x0ab19937c5616645bf9ceaa9ce49196e, -1604) => ("Width", None),
            (0x435eb5a7567c9e4c836d7a56f1d9d760, -1604) => ("Thickness", None),
            (0xcc76627325083847a2e8cdd740c7f635, -1604) => ("Wall Reference Length", None),
            (0x40b310f155cf3446ade1352093207c7a, -1604) => ("Sill", None),
            (0xeb95a75ca3230f4495ef72839a12bfd0, -1604) => ("Wall Inside Angle", None),
            (0xc220597d66fceb41baec54b9bfc47f73, -1604) => ("Roof Pitch", None),
            (0xa29a4c8cdc5d1240b41867d53674ba53, -1604) => ("Roof Top Area", Some(2)),
            (0x6a0d75bfd39fab4884be1b1a9d621448, -1604) => ("Shell Reference Area", Some(2)),
            (0x2087d752c62bc542beafd620b361b697, -1604) => ("Core Width", None),
            (0xe760350178ed8243993732dcb47ee13a, -1604) => ("Core Depth", None),
            (0x364efc3304a0fe46a8c7acc1792f2b49, -1604) => ("Column Angle", None),
            (0x424b7c5604497248bdfd8bab914989bc, -1604) => ("Object Length", None),
            (0x4cdb0d64dfb4174fbfa8fe8df46a2bf9, -1604) => ("Curtain Wall Angle", None),
            (0xfa3d8b9fd7392d47a258b988427c7ef9, -1604) => ("Room Area", Some(2)),
            (0x2e7c872ae6d0424487338ed7cb6e2b60, -1604) => ("Beam Left Length", None),
            (0x1eedc9ccd6320c419928ef4c629afafb, -1604) => ("Beam Angle", None),
            (0x8aa5a46a2fd3ab4abd84e881f55d4122, -1604) => ("Surface Area", Some(2)),
            (0x98158bfc3b3e4f4abbce277f83bc8598, -1604) => ("Net Volume", Some(4)),
            (0x2da0edc93aea04469e25dd597361f472, -1604) => ("Material Reference", None),
            (0xcec95286777397439fa3bd507cb057de, -1604) => ("Opening Height", None),
            (0xc825baf3b9caa342a7f19241809243c5, -1604) => ("Opening Width", None),
            (0x1676c4c1dd2bbf4992fbcac1206bf171, -1604) => ("Wall Height", None),
            (0x521bc0db19b14e4e91f04721ec8b6920, -1604) => ("Wall Thickness", None),
            (0x6cdc35f14b61894099ff2bde127af250, -1604) => ("Wall Material", None),
            (0xd6fac594561c7e4abb276ad6ad5dca07, -1604) => ("Skylight Height", None),
            (0x470175b688b74e40b1a7bf7e0f3791ca, -1604) => ("Skylight Width", None),
            (0xb06e70482a15a0478963ad00aa7cc11d, -1604) => ("Roof Thickness", None),
            (0x896c2aef0c0e5746bd6d9c0cbf673d8e, -1604) => ("Roof Material", None),
            (0xdafad511f1517c449955e1520b146d71, -1604) => ("Shell Thickness", None),
            (0xc20051d354ffbd4a8444cb8db843e697, -1604) => ("Conditional Shell Volume", Some(4)),
            (0x2ad5825f97be8b41876478c12c5da2d1, -1604) => ("Shell Material", None),
            (0x1fa356fe4bcfa744abe0da22a895845e, -1604) => ("Column Material", None),
            (0xf5faebc468d04643ba880fc86121c741, -1604) => ("Column Height", None),
            (0x45a024a8d7803d4e82a8c82bd15ef0e5, -1604) => ("Floor Thickness", None),
            (0x2e4c1003ccdf8b42860d81afeb331ac0, -1604) => ("Floor Material", None),
            (0x1fd1324b2a5da246b611372a1672a517, -1604) => ("Floor Volume", Some(4)),
            (0x695d7e9235fdc04d8cfc5a92aa497741, -1604) => ("Floor Top Area", Some(2)),
            (0xde233605d509544a854d19a083c1c58f, -1604) => ("Terrain Top Area", Some(2)),
            (0xa4f83669bcdba944be7655ba94ec9ae5, -1604) => ("Terrain Volume", Some(4)),
            (0x6fd3753cf7ca2b48a3c2cf0b46d2ef83, -1604) => ("Curtain Wall Height", None),
            (0xcae1f1fc1fe8aa4a906618ebd54d05bd, -1604) => ("Curtain Wall Thickness", None),
            (0x76bcce0990394a499f855b5dfd6b16fe, -1604) => ("Room Height", None),
            (0xcf0eb85c73690c439c7b7dd0e7378f44, -1604) => ("Room Volume", Some(4)),
            (0x1ee6e916d3e84e4f8c559192febde605, -1604) => ("Object Height", None),
            (0x78769a12d552a84581f15d860585ceef, -1604) => ("Object Width", None),
            (0x8e7e973e025adc429dd57eefa631539d, -1604) => ("Freeform Surface Area", Some(2)),
            (0xa246aab07a809248bae541fe932d98bc, -1604) => ("Freeform Plan Area", Some(2)),
            (0xfc1c8c8085345947933337debbb7df7f, -1604) => ("Freeform Volume", Some(4)),
            (0xc6dfdcdaff3a5b4198edfdf9ef4b1807, -1604) => ("Beam Height", None),
            (0xa8267bd05ddcce4eb09a0125be66bc9a, -1604) => ("Beam Material", None),
            (0x5a1a92c92cbc9e4fb8a8e240c495f56d, -1604) => ("Frame Length", None),
            (0x703856bad84a4f40a5dd1164f372c39c, -1604) => ("Frame Width", None),
            (0x206b8fc436e2e0428a4b4fa6642f10fa, -1604) => ("Frame Depth", None),
            (0x41f9ba6c6475a24ca28b0183c8f184d6, -1604) => ("Frame Angle", None),
            (0x555a98fddcc81c4ab5b07cf71673e281, -1604) => ("Panel Height", None),
            (0x8e98deb8e65600459599f0b161192081, -1604) => ("Panel Width", None),
            (0xe8cd72df51e2ad46805d7fd1e53d65a5, -1604) => ("Panel Thickness", None),
            (0x69e56765ee9ff14caa72d8ce22a2c38b, -1604) => ("Panel Angle", None),
            // Some project templates refer to an optional property by
            // name alone. Do not invent a binding for a missing definition.
            (0, 0) if m.parameters.contains_key(&f.name) => (f.name.as_str(), None),
            (0, 0) => continue,
            _ => return Err("unsupported inventory property".into()),
        };
        let label = if f.heading.is_empty() { &f.name } else { &f.heading };
        sc.fields.push(Field { name: name.into(), heading: Some(label.clone()), precision, ..Default::default() });
        if f.sorted {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    openarchistudio_core::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}

pub(super) fn definition(
    db: &Records,
    id: Id,
    schemes: &BTreeMap<Id, Data<'_>>,
    item: &mut SourceReport,
    m: &Model,
    levels: &BTreeMap<i32, super::Level>,
) -> Result<(Id, Element)> {
    let key = db.link(db.get(id), "sheet-index")?;
    let scheme = schemes.get(&db.get(key).id(56)?).ok_or("no schedule scheme")?;
    require(native_guid(key) == item.definition, "schedule identity")?;
    let table = super::report_fields::read(*scheme)?;
    item.title = table.title.clone();
    item.columns = table.fields.iter().map(|(_, f)| f.clone()).collect();
    if item.subject == openarchistudio_core::browser::ReportSubject::Components {
        return Ok((key, materials(m, item, *scheme, &table)?));
    }
    if item.subject == openarchistudio_core::browser::ReportSubject::Surfaces {
        return Ok((key, surfaces(m, item, *scheme, &table)?));
    }
    require(item.subject == openarchistudio_core::browser::ReportSubject::Elements, "unsupported schedule type")?;
    if table.fields.first().is_some_and(|(key, _)| *key == 0x00a26ba1c1271a4d9c7f4f2f9c5c6e21)
        && table.fields.iter().any(|(key, _)| *key == 0x424b7c5604497248bdfd8bab914989bc)
    {
        return Ok((key, inventory(m, item, *scheme, &table)?));
    }
    let result = if scheme.int(140 + 2 * scheme.int(81)?)? == 3 && Criteria::new(*scheme)?.element(153 + 2 * scheme.int(81)?)? == 0. {
        read(m, item, *scheme, &table)?
    } else {
        super::catalogues::read(db, m, item, *scheme, levels, &table)?
    };
    Ok((key, result))
}
