//! Grouped length lists whose displayed measure is a calculated project
//! property. The hidden column supplies the source quantity, not a value
//! to read from the previous calculation.
use super::*;
use openarchistudio_core::{
    model::{MAX_PROJECT_PARAMETERS, ProjectParameter, Schedule},
    schedule::{Field, Filter, Kind, Op, Sort},
};

fn id_filters(b: Data<'_>, (count, mut at): (usize, usize), field: &str) -> Result<Vec<Filter>> {
    let c = schedules::Criteria::new(b)?;
    require(count >= 2 && b.bytes(at - c.stride + 46, 6)? == [0, 0, 0, 0, 1, 1], "unsupported length list owner")?;
    let mut group = Vec::new();
    let mut filters = Vec::new();
    for _ in 1..count {
        let op = match b.short(at - 7)? {
            9 => Op::Contains,
            12 => Op::NotContains,
            _ => return Err("unsupported element ID test".into()),
        };
        let (text, next) = c.text_value(at)?;
        require(b.id(next - 43)? == 0x454db5b151c9c9429af8898f0bf212ab, "expected element ID")?;
        at = next;
        let value = match b.bytes(next - 208, 6)? {
            [0, 0, 0, 0, 1, 1] if group.is_empty() => Value::String(text),
            [start, 0, 0, 0, 0, 1] if *start == u8::from(group.is_empty()) && op == Op::Contains => {
                group.push(text);
                continue;
            }
            [0, 0, 1, 0, 1, 1] if !group.is_empty() && op == Op::Contains => {
                group.push(text);
                Value::from(std::mem::take(&mut group))
            }
            _ => return Err("unsupported element ID group".into()),
        };
        filters.push(Filter { field: field.into(), op, value });
    }
    require(group.is_empty() && b.bytes(at - 9, 6)? == [4, 0, 1, 0, 0, 0], "incomplete element ID group")?;
    Ok(filters)
}

fn reveal_width(name: &str) -> bool {
    let name = name.to_lowercase();
    (name.starts_with("номинальная ширина") && name.ends_with("со стороны четверти"))
        || (name.starts_with("nominal") && name.contains("width") && name.ends_with("on reveal side"))
}

impl Project<'_> {
    pub(super) fn length_schedule(
        &mut self,
        id: Id,
        source: &SourceView,
        scheme: Data<'_>,
        criteria: (usize, usize),
        of: &str,
    ) -> Result<()> {
        let field = if of == "window" { "Mark" } else { marks::ELEMENT_ID };
        let filters = id_filters(scheme, criteria, field)?;
        let columns = report_fields::read(scheme)?;
        let [(mark_id, mark), (operand, hidden), (key, result)] = columns.fields.as_slice() else {
            return Err("unsupported length list columns".into());
        };
        require(
            columns.fields.iter().all(|(_, f)| !f.subtotal && f.sorted)
                && hidden.code == -1604
                && result.code == -1604
                && !mark.total
                && !hidden.total
                && scheme.byte(columns.end + 45)? == 0
                && self.db.is(*key, "project-property"),
            "unsupported length list layout",
        )?;
        let definition = self.db.get(*key);
        require(
            definition.text(59)? == result.name
                && properties::metres_from(definition)? == *operand
                && *operand != 0
                && !self.db.is(*operand, "project-property"),
            "length conversion does not reference its hidden measurement",
        )?;
        let mut page = index::page_format(scheme, &columns, Vec::new())?;
        require(matches!(page.widths.as_slice(), [_, w, _] if *w == 0.) && page.alignment.len() == 3, "expected hidden quantity")?;
        page.widths.remove(1);
        page.alignment.remove(1);
        page.omit_total = !result.total;
        let (formula, note, label) = match (of, *mark_id, mark.code) {
            ("wall", 0x331f227e9b82bc4fa670e74dabce6289, -1604) => match *operand {
                0x5723b6c48912434da3f6ab02b192864c => ("Height / 1000", "live wall heights with partial paper styling", None),
                _ if matches!(hidden.name.as_str(), "3D Length" | "3D-длина") => {
                    ("Body Length / 1000", "straight wall body lengths with partial joins and paper styling", None)
                }
                _ => return Err("unsupported wall length measurement".into()),
            },
            ("window", 0, -1236) if reveal_width(&hidden.name) => {
                let m = &self.session.model;
                require(m.parameters.len() < MAX_PROJECT_PARAMETERS, "window parameter count")?;
                let base =
                    openarchistudio_core::import::parameter_name(&format!("Window {}", mark.name)).ok_or("window text parameter name")?;
                let name = classifications::unique_name(&base, |n| m.parameters.contains_key(n));
                ("Width / 1000", "window widths without custom cell values or separate reveal allowances", Some(name))
            }
            _ => return Err("unsupported length grouping".into()),
        };
        let group = label.as_deref().unwrap_or(field);
        let sc = Schedule {
            of: of.into(),
            name: source.name.clone(),
            fields: vec![
                Field {
                    name: group.into(),
                    heading: Some(if mark.heading.is_empty() { &mark.name } else { &mark.heading }.clone()),
                    ..Default::default()
                },
                Field {
                    name: result.name.clone(),
                    heading: Some(if result.heading.is_empty() { &result.name } else { &result.heading }.clone()),
                    formula: Some(formula.into()),
                    kind: Some(Kind::Number),
                    total: true,
                    ..Default::default()
                },
            ],
            filters,
            sort: vec![Sort { field: group.into(), descending: false }],
            grouped: true,
            sheet_index: Some(page),
            ..Default::default()
        };
        if let Some(name) = &label {
            self.session
                .model_mut()
                .parameters
                .insert(name.clone(), ProjectParameter { categories: vec![of.into()], ..Default::default() });
        }
        let installed = openarchistudio_core::schedule::check(&self.session.model, &sc)
            .and_then(|()| self.add_paper_element(id, Element::Schedule(sc)));
        if let Err(e) = installed {
            if let Some(name) = label {
                self.session.model_mut().parameters.remove(&name);
            }
            return Err(e);
        }
        self.report.partial(id, note);
        Ok(())
    }
}

#[test]
fn grouped_ids_use_any_substring_and_keep_the_final_exclusion() {
    use openarchistudio_core::schedule;
    let start = 254;
    let mut b = vec![0; start];
    b[43] = 130;
    b[50..52].fill(1);
    for (word, op, flags) in [("pier", 9, [1, 0, 0, 0, 0, 1]), ("rib", 9, [0, 0, 1, 0, 1, 1]), ("dummy", 12, [0, 0, 0, 0, 1, 1])] {
        let at = b.len();
        let end = at + 252 + 2 * word.len();
        b.resize(end, 0);
        b[at - 7] = op;
        b[at..at + 16].copy_from_slice(&0x4f5a48b0a8f79847a06a8efa6ec97e59u128.to_be_bytes());
        b[at + 16..at + 26].copy_from_slice(&[2, 0, 2, 0, 0, 0, 0, 0, 1, 0]);
        b[at + 26] = word.len() as u8;
        for (i, c) in word.bytes().enumerate() {
            b[at + 30 + 2 * i] = c;
        }
        b[end - 222..end - 212].copy_from_slice(&[0, 0, 1, 0, 0, 0, 0, 0, 1, 0]);
        b[end - 208..end - 202].copy_from_slice(&flags);
        b[end - 43..end - 27].copy_from_slice(&0x454db5b151c9c9429af8898f0bf212abu128.to_be_bytes());
    }
    let end = b.len();
    b[end - 9] = 4;
    b[end - 7] = 1;
    let filters = id_filters(Data(&b), (4, start), marks::ELEMENT_ID).unwrap();
    let windows = id_filters(Data(&b), (4, start), "Mark").unwrap();
    b[start + 260 - 208] = 0;
    assert!(id_filters(Data(&b), (4, start), marks::ELEMENT_ID).is_err());
    let mut s = Session::new();
    s.execute("parameter", &json!({"name":"Element ID","categories":["wall"]})).unwrap();
    for (i, mark) in ["Pier", "Pier", "West RIB", "Dummy pier", "Stud"].iter().enumerate() {
        let y = i * 3000;
        let wall = s.execute("wall", &json!({"points":[[0,y],[2400,y]],"height":2450})).unwrap();
        s.execute("modify", &json!({"id":wall["ids"][0], "params":{"Element ID":mark}})).unwrap();
    }
    let mut sc = Schedule {
        of: "wall".into(),
        name: "Uprights".into(),
        filters,
        fields: vec![
            Field { name: marks::ELEMENT_ID.into(), ..Default::default() },
            Field {
                name: "Metres".into(),
                formula: Some("Height / 1000".into()),
                kind: Some(Kind::Number),
                total: true,
                ..Default::default()
            },
        ],
        sort: vec![Sort { field: marks::ELEMENT_ID.into(), descending: false }],
        grouped: true,
        ..Default::default()
    };
    schedule::check(&s.model, &sc).unwrap();
    let table = schedule::table(&s.model, &sc).unwrap();
    assert_eq!(table.rows.len(), 2);
    assert_eq!(table.rows[0][0], "Pier");
    assert!((table.rows[0][1].as_f64().unwrap() - 4.9).abs() < 1e-6);
    assert_eq!(table.rows[1][0], "West RIB");
    sc.filters[0].value = json!(["pier", ""]);
    assert!(schedule::check(&s.model, &sc).is_err());

    assert!(reveal_width("Nominal opening width on reveal side"));
    assert!(!reveal_width("Nominal opening width opposite reveal side"));
    let mut s = Session::new();
    s.script(
        r#"wall {"points":[[0,0],[12000,0]]}
        window {"at":[3000,0],"mark":"Rib"}
        window {"at":[9000,0],"mark":"Dummy rib"}"#,
    )
    .unwrap();
    s.execute("parameter", &json!({"name":"Window note","categories":["window"]})).unwrap();
    let list = Schedule {
        of: "window".into(),
        name: "Sills".into(),
        filters: windows,
        fields: vec![
            Field { name: "Window note".into(), ..Default::default() },
            Field { name: "Metres".into(), formula: Some("Width / 1000".into()), total: true, ..Default::default() },
        ],
        sort: vec![Sort { field: "Window note".into(), descending: false }],
        grouped: true,
        ..Default::default()
    };
    schedule::check(&s.model, &list).unwrap();
    let first = schedule::table(&s.model, &list).unwrap();
    assert_eq!(first.ids[0].len(), 1);
    let ignored = *s.model.elements.iter().find(|(_, e)| matches!(e,Element::Window(w) if w.mark == "Dummy rib")).unwrap().0;
    s.execute("modify", &json!({"id":ignored,"mark":"Second rib"})).unwrap();
    let both = schedule::table(&s.model, &list).unwrap();
    assert_eq!(both.ids[0].len(), 2);
    assert!((both.rows[0][1].as_f64().unwrap() - first.rows[0][1].as_f64().unwrap() * 2.).abs() < 1e-6);
}
