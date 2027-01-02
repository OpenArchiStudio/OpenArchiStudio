//! Catalogue columns and predicates. Resolve references to editable category
//! values, stories and opening types without copying cached table cells.
use super::{Data, Id, Level, Result, require};
use openarchistudio_core::{
    browser::SourceReport,
    model::{Element, Model, Schedule},
    schedule::{Field, Filter, Op, Sort},
};
use std::collections::BTreeMap;

pub(super) fn property(key: Id, code: i16, category: &str) -> Result<&'static str> {
    Ok(match (key, code) {
        (0x95bc83855dc8a3489c2e1ebed328bbfe, _) if category == "room" => "Level",
        (0x807936775a3d2b459900d88c53e82176, _) => "Number",
        (0xebd1f8caad0bde48aea49932eca3d913, _) => "Name",
        (0xfa3d8b9fd7392d47a258b988427c7ef9, _) => "Area",
        (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) if matches!(category, "door" | "window" | "opening") => "Mark",
        (0x6f8fa5693bdd8d47b5ef09a16bd0c548, _) => super::marks::ELEMENT_ID,
        (0x90c5cfb8a358cf43a1591b23bd3e8596, _) => "Library Part Name",
        (0x424b7c5604497248bdfd8bab914989bc, _) => "Length A",
        (0x78769a12d552a84581f15d860585ceef, _) => "Width B",
        (0x1ee6e916d3e84e4f8c559192febde605, _) => "Height Z",
        (0x0e28c5fdd8898f48a9cb0f1aeafb2c31, _) => "From Room Number",
        (0x59fa184e6edcf449ba59eaaabb3245bf, _) => "To Room Number",
        (0xc80fcac0efe1e841a8c56b1e1ca6b865, _) => "Nominal Size",
        (0xc46b5e3ce9e8344baac4637532d440eb, _) => "Handing",
        (0x40b310f155cf3446ade1352093207c7a, _) => "Sill",
        (0x3ed95c94c4f41d4fb97af50c23b101f9, _) => "Head Height",
        (0x6cdc35f14b61894099ff2bde127af250, _) if category == "wall" => "Material",
        (0x0bb1b630edb0ea468ba004230bf038d0, _) if category == "wall" => "Net Volume",
        (0x521bc0db19b14e4e91f04721ec8b6920, _) if category == "wall" => "Thickness",
        (0x1676c4c1dd2bbf4992fbcac1206bf171, _) if category == "wall" => "Height",
        (0x9bffdc3a07ff11418540d2f733aa9a84, _) if category == "wall" => "Plan Area",
        (0x32a839d84778f24fa0e01063d358a953, _) if category == "wall" => "Perimeter",
        (0xde233605d509544a854d19a083c1c58f, _) if category == "toposolid" => "Top Surface Area",
        (0, -1003) => "Count",
        (0, -1599) => "Plan Symbol",
        (0, -1046) => "Axonometric Preview",
        (0, -1032) => "Front Preview",
        (0, -1033) => "Rear Preview",
        (0x27ab0c14cf7c6f40b714049ffb4b4d16, _) => "Room Number",
        (0xbaa90b8c3f7be611b8e2ac87a323bd0c, _) if category == "region" => "Perimeter",
        _ => return Err("unsupported catalogue property".into()),
    })
}

pub(super) fn read(
    db: &super::Records,
    m: &Model,
    item: &SourceReport,
    b: Data<'_>,
    levels: &BTreeMap<i32, Level>,
    columns: &super::report_fields::Columns,
) -> Result<Element> {
    let c = super::schedules::Criteria::new(b)?;
    let offset = 2 * b.int(81)?;
    let count = b.int(offset + 140)?;
    let first = offset + 153;
    require((3..=5).contains(&count), "unsupported catalogue predicate")?;
    let kind = c.element(first)?;
    let mut sc = Schedule { name: item.name.clone(), ..Default::default() };
    let mut exclude = first + (count - 2) * c.stride;
    let mut title = offset + 1327 + c.header + count * c.stride;
    let mut blank_title = false;
    let category = if count == 5 {
        let second = first + c.stride;
        let third = second + c.stride;
        match (kind, c.element(second)?, b.id(third)?) {
            // Door OR Window OR Corner Window. The latter is a window
            // subtype, not another instance of a matching window.
            (5., 4., _)
                if c.element(third)? == 4.
                    && c.flag(first)? == 0
                    && c.flag(second)? == 0
                    && b.id(third + if c.header == 0 { 55 } else { 77 })? == 0xc49dde7dbd66c841837646d0b352f69b =>
            {
                title += 48;
                "opening"
            }
            // (Window OR Door) AND a project category value.
            (4., 5., 0x5ba38b7f11ed5247aff1d4bcf0a0317d) if c.flag(first)? == 0 && c.flag(second)? == 1 => {
                let key = b.id(third + 24)?;
                require(db.is(key, "category-value"), "missing schedule category")?;
                let (field, literal) = super::categories::value(db.get(key)).ok_or("unknown schedule category")?;
                sc.filters.push(Filter { field: field.into(), op: Op::Equals, value: literal.into() });
                exclude = third + 262 + c.extra;
                title = exclude + 2 * c.stride + 1174 + c.header;
                blank_title = true;
                "opening"
            }
            (0., 18., 0x23c3a7befbace44d83fa22f8439fb713) if b.short(third + 28)? == 0 => {
                let floor = b.int(third + 24)? as i32;
                let name = &levels.get(&floor).ok_or("missing region storey")?.name;
                sc.filters.push(Filter { field: "Level".into(), op: Op::Equals, value: name.clone().into() });
                exclude = third + 282 + c.extra;
                title = exclude + 2 * c.stride + 1300 + c.header;
                "region"
            }
            _ => return Err("unsupported mixed catalogue".into()),
        }
    } else {
        match kind {
            1. => "wall",
            10. => "toposolid",
            17. => "room",
            6. => "component",
            4. => "window",
            5. => {
                title += 234;
                "door"
            }
            _ => return Err("unsupported catalogue category".into()),
        }
    };
    sc.of = category.into();
    if category == "component" {
        // Imported shells, voids and free-form bodies are also components.
        // They are not placed library parts.
        sc.filters.push(Filter { field: "Library Part Name".into(), op: Op::HasValue, value: serde_json::Value::Null });
    }
    if count == 4 {
        let at = first + c.stride;
        exclude = at + 254 + c.extra;
        title = exclude + 2 * c.stride + 1174 + c.header;
        require(
            b.id(at)? == 0x4f5a48b0a8f79847a06a8efa6ec97e59 && b.short(at + 24)? == 1 && b.byte(at + 46)? == 0,
            "unsupported storey predicate",
        )?;
        let floor = b.text(at + 26)?.parse::<i32>().map_err(|_| "invalid storey number")?;
        let name = &levels.get(&floor).ok_or("missing catalogue storey")?.name;
        sc.filters.push(Filter { field: "Level".into(), op: Op::Equals, value: name.clone().into() });
    }
    for (p, value) in [(exclude, 71.), (exclude + c.stride, 70.)] {
        require(c.element(p)? == value, "unsupported catalogue exclusions")?;
    }
    require(if blank_title { b.int(title)? == 0 } else { b.text(title)? == b.text(81)? }, "inconsistent catalogue title")?;
    require(title == columns.title_at, "inconsistent catalogue columns")?;
    for (key, field) in &columns.fields {
        let name = property(*key, field.code, category)?;
        let preview = openarchistudio_core::schedule::is_preview(name);
        sc.fields.push(Field {
            name: name.into(),
            heading: Some(if field.heading.is_empty() { &field.name } else { &field.heading }.clone()),
            total: field.total,
            precision: match name {
                "Area" | "Plan Area" | "Top Surface Area" => Some(2),
                "Net Volume" => Some(4),
                "Thickness" | "Height" | "Perimeter" => Some(0),
                _ => None,
            },
            ..Default::default()
        });
        if !preview && field.sorted {
            sc.sort.push(Sort { field: name.into(), descending: false });
        }
    }
    openarchistudio_core::schedule::check(m, &sc)?;
    Ok(Element::Schedule(sc))
}
