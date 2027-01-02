//! Typed project properties and the classification rows which make them
//! available. An empty value is distinct from an unavailable property.
use super::{Data, Project, Records, Result, native_guid, require};
use openarchistudio_core::library::{Entry, Kind};
use openarchistudio_core::model::{MAX_PROJECT_PARAMETERS, MAX_TEXT, Model, PARAMETER_CATEGORIES, ParameterKind, ProjectParameter};

/// The numeric expression must be precisely a length property divided by
/// a metre literal. Return its operand so the caller can check the field
/// identity against the scheme before generating a native formula.
pub(super) fn metres_from(data: Data<'_>) -> Result<super::Id> {
    let desc = 65 + 2 * data.int(59)?;
    let at = desc + 4 + 2 * data.int(desc)?;
    require(
        data.short(41)? == 130
            && data.int(35)? == at + 101
            && data.id(at)? == 0xad96285184f7fb49b45eb741e45ccc7a
            && data.int(at + 18)? == 2
            && data.bytes(at + 24, 15)? == [1, 0, 2, 0, 2, 0, 1, 0, 0, 0, 1, 0, 1, 1, 0],
        "unsupported calculated property",
    )?;
    let expr = at + 39;
    require(
        data.id(expr)? == 0x617ad2eaf536ab45bef18e8a47f2819c
            && data.bytes(expr + 16, 8)? == [1, 0, 2, 0, 0, 0, 1, 0]
            && data.id(expr + 24)? == 0x28c2f51a077675419b78a1779295614e
            && data.short(expr + 40)? == 1
            && data.bytes(expr + 58, 6)? == [0, 0, 0, 0, 1, 0]
            && data.id(expr + 64)? == 0xf8c1d49e47c95a4593d329756d1dccc8
            && data.short(expr + 80)? == 1
            && data.int(expr + 82)? == 1000
            && data.short(expr + 86)? == 1
            && data.text(expr + 88)? == "mm"
            && data.int(expr + 96)? == 0,
        "unsupported length conversion",
    )?;
    data.id(expr + 42)
}

#[test]
fn metre_conversion_requires_the_source_unit_and_complete_binary_expression() {
    let mut b = vec![0; 209];
    let at = 69;
    let expr = at + 39;
    b[35] = (at + 101) as u8;
    b[41] = 130;
    b[at..at + 16].copy_from_slice(&0xad96285184f7fb49b45eb741e45ccc7au128.to_be_bytes());
    b[at + 18] = 2;
    b[at + 24..expr].copy_from_slice(&[1, 0, 2, 0, 2, 0, 1, 0, 0, 0, 1, 0, 1, 1, 0]);
    b[expr..expr + 16].copy_from_slice(&0x617ad2eaf536ab45bef18e8a47f2819cu128.to_be_bytes());
    b[expr + 16..expr + 24].copy_from_slice(&[1, 0, 2, 0, 0, 0, 1, 0]);
    b[expr + 24..expr + 40].copy_from_slice(&0x28c2f51a077675419b78a1779295614eu128.to_be_bytes());
    b[expr + 40] = 1;
    b[expr + 42..expr + 58].copy_from_slice(&42u128.to_be_bytes());
    b[expr + 62] = 1;
    b[expr + 64..expr + 80].copy_from_slice(&0xf8c1d49e47c95a4593d329756d1dccc8u128.to_be_bytes());
    b[expr + 80] = 1;
    b[expr + 82..expr + 86].copy_from_slice(&1000u32.to_le_bytes());
    b[expr + 86] = 1;
    b[expr + 88] = 2;
    b[expr + 92..expr + 96].copy_from_slice(b"m\0m\0");
    assert_eq!(metres_from(Data(&b)).unwrap(), 42);
    for i in [35, expr, expr + 82, expr + 92] {
        let mut bad = b.clone();
        bad[i] ^= 1;
        assert!(metres_from(Data(&bad)).is_err());
    }
    assert!(metres_from(Data(&b[..expr + 99])).is_err());
}

fn read(db: &Records, m: &Model, data: Data<'_>) -> Result<(String, ProjectParameter)> {
    let name = data.text(59)?;
    let desc = 65 + 2 * data.int(59)?;
    let description = data.text(desc)?;
    let at = desc + 4 + 2 * data.int(desc)?;
    require(
        openarchistudio_core::parameters::property_name(&name) && description.chars().count() <= MAX_TEXT,
        "invalid property name or description",
    )?;
    let kind = match (data.int(at + 18)?, data.id(at + 28)?) {
        (1, 0x23c3a7befbace44d83fa22f8439fb713) => ParameterKind::Integer,
        (2, 0x7e33bfe0c240c44386e5fb8f2186d7f1) => ParameterKind::Number,
        (3, 0x4f5a48b0a8f79847a06a8efa6ec97e59) => ParameterKind::Text,
        _ => return Err("unsupported property type".into()),
    };
    let (value, offset) = match data.int(at + 48)? {
        3 => (None, at + 53),
        0 if kind == ParameterKind::Text => {
            let text = data.text(at + 54)?;
            require(text.chars().count() <= MAX_TEXT, "property default too long")?;
            (Some(serde_json::Value::String(text)), at + 59 + 2 * data.int(at + 54)?)
        }
        _ => return Err("unsupported property default".into()),
    };
    require(data.id(offset + 7)? == 0x7f3db1b0e9534e4481aaa11e9b3227fd, "unknown property availability")?;
    let count = data.int(offset + 23)?;
    let first = offset + 27;
    require(count > 0 && count <= openarchistudio_core::classification::MAX_ITEMS, "unsupported property availability count")?;
    let mut available_for = Vec::new();
    for i in 0..count {
        let key = native_guid(data.id(first + i * 16)?);
        require(m.classification.tables.values().any(|t| t.item_ids.values().any(|&v| v == key)), "missing property classification")?;
        available_for.push(key);
    }
    let group = data.id(first + 16 * count + 17)?;
    require(db.is(group, "property-group"), "missing property group")?;
    let title = db.get(group).text(63)?;
    require(!title.trim().is_empty() && title.chars().count() <= MAX_TEXT, "invalid property group")?;
    let parameter = ProjectParameter {
        kind,
        categories: PARAMETER_CATEGORIES.iter().map(|cat| cat.to_string()).collect(),
        group: Some(openarchistudio_core::object::Under::Own(title)),
        description,
        available_for,
        default_value: value,
        ..Default::default()
    };
    Ok((name, parameter))
}

impl Project<'_> {
    pub(super) fn project_properties(&mut self) -> Result<()> {
        let db = self.db;
        let m = self.session.model_mut();
        for &id in db.ids("project-property") {
            self.progress.check()?;
            let guid = native_guid(id);
            let (name, p) = match read(db, m, db.get(id)) {
                Ok(pair) => pair,
                Err(why) => {
                    self.report.partial(id, &why);
                    continue;
                }
            };
            if m.parameters.len() >= MAX_PROJECT_PARAMETERS
                || m.parameters.contains_key(&name)
                || m.library.by_guid(guid).is_some()
                || m.elements.contains_key(guid)
                || openarchistudio_core::paint::reserved(&name)
                || openarchistudio_core::phasing::reserved(&name)
                || openarchistudio_core::massing::reserved(&name)
            {
                self.report.partial(id, "property name or identity conflict");
                continue;
            }
            let key = m.fresh_library_id();
            m.library.insert(key, Entry { kind: Kind::Parameter, name: name.clone(), guid })?;
            m.parameters.insert(name, p);
        }
        Ok(())
    }
}
