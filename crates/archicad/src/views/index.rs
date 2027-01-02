//! A layout index selects sheets by their source IDs, independently of
//! captions, the number of criteria and the language of the field names.
use super::*;
use openarchistudio_core::{
    model::{MAX_PROJECT_PARAMETERS, ProjectParameter, Schedule},
    schedule::{Field, SheetIndex},
};

struct Cell {
    font: String,
    size: f64,
    row: f64,
}

/// The ten text styles precede the ten line styles. Walk back from the
/// validated column tree since the criteria ahead of them vary in length.
fn cells(v: Data<'_>, title: usize, current: bool) -> Result<(Cell, Cell, bool)> {
    let rules = title.checked_sub(if current { 339 } else { 335 }).ok_or("short index styles")?;
    let mut at = rules.checked_sub(57).ok_or("short index styles")?;
    let mut starts = [0; 10];
    for (i, start) in starts.iter_mut().enumerate().rev() {
        let rule = rules + i * 17;
        require(v.short(rule)? == 0x201 && v.int(rule + 2)? == 11, "unsupported index line style")?;
        let mut choices = (0..=1024).map_while(|units| at.checked_sub(2 * units).map(|p| (p, units))).take_while(|(p, _)| *p >= 10).filter(
            |&(p, units)| {
                v.short(p - 2) == Ok(1) && v.int(p) == Ok(units) && v.number(p - 10).is_ok_and(|size| (0.1..=100.).contains(&size))
            },
        );
        *start = choices.next().ok_or("missing index text style")?.0;
        require(choices.next().is_none(), "ambiguous index text style")?;
        at = start.checked_sub(67).ok_or("short index text style")?;
    }
    let cell = |p: usize| -> Result<Cell> {
        let mut font = v.text(p)?;
        if let Some((name, _)) = font.split_once(" Кириллический") {
            font = name.into();
        }
        Ok(Cell { font, size: v.number(p - 10)?, row: v.number(p + 6 + 2 * v.int(p)?)? })
    };
    Ok((cell(starts[0])?, cell(starts[2])?, v.byte(rules + 6)? == 1 && v.byte(rules + 40)? == 1))
}

struct Index {
    format: SheetIndex,
    fields: Vec<Field>,
    notes: Option<String>,
    layouts: Vec<Id>,
}

pub(super) fn first_criterion(v: Data<'_>) -> Result<usize> {
    let name = v.int(81)?;
    require(name <= 65536, "schedule name")?;
    let code = v.int(87 + 2 * name)?;
    require(code <= 65536, "schedule code")?;
    Ok(153 + 2 * (name + code))
}

/// Placed element, surface and component lists have two independent
/// switches before the criteria. A copied list may retain the original
/// title and captions even when neither is printed.
pub(super) fn scheme_format(v: Data<'_>, columns: &report_fields::Columns) -> Result<SheetIndex> {
    require(v.short(43)? == 130, "unsupported schedule page format")?;
    let first = first_criterion(v)?;
    let mut page = page_format(v, columns, Vec::new())?;
    let [title @ 0..=1, headings @ 0..=1] = v.bytes(first - 40, 2)? else {
        return Err("unsupported schedule headings".into());
    };
    page.omit_title = *title == 1;
    page.omit_headings = *headings == 1;
    Ok(page)
}

fn page_format(v: Data<'_>, columns: &report_fields::Columns, sheets: Vec<openarchistudio_core::ids::Guid>) -> Result<SheetIndex> {
    let (title, body, column_rules) = cells(v, columns.title_at, v.short(43)? == 131)?;
    let widths = columns.headings.iter().map(|&p| v.number(p + 12 + 2 * v.int(p)?)).collect::<Result<Vec<_>>>()?;
    let mut alignment = Vec::new();
    let mut omit_title = false;
    if v.short(43)? == 130 {
        use openarchistudio_core::table::Align;
        let align = |n| match n {
            1 => Align::Left,
            3 => Align::Right,
            _ => Align::Center,
        };
        // Each heading, including the root, has its own visibility bit.
        // Do not collapse the root if that would also suppress the labels.
        let end = |at| -> Result<usize> { Ok(at + 4 + 2 * v.int(at)?) };
        omit_title = v.short(end(columns.title_at)? + 72)? == 1;
        for &heading in &columns.headings {
            let at = end(heading)?;
            omit_title &= v.short(at + 72)? == 0;
            alignment.push([align(v.short(at + 42)?), align(v.short(at + 40)?)]);
        }
    }
    Ok(SheetIndex {
        title: columns.title.clone(),
        metrics: content::cell_metrics(&body.font),
        font: body.font,
        size: body.size,
        row: body.row,
        title_row: (title.row != body.row).then_some(title.row),
        title_size: (title.size != body.size).then_some(title.size),
        column_rules,
        alignment,
        omit_title,
        omit_headings: false,
        omit_total: false,
        level_headings: false,
        widths,
        sheets,
        folder: None,
    })
}

fn read_index(v: Data<'_>, model: &Model) -> Result<Index> {
    let current = v.short(43)? == 131;
    let columns = report_fields::read(v)?;
    let mut fields = Vec::new();
    let mut notes = None;
    for (key, field) in &columns.fields {
        let name = match (*key, field.code) {
            (0, -1247) => "Number".to_owned(),
            (0, -1246) => "Name".to_owned(),
            (0, -1237) if notes.is_none() => {
                require(model.parameters.len() < MAX_PROJECT_PARAMETERS, "sheet parameter count")?;
                let label = if field.heading.is_empty() { &field.name } else { &field.heading };
                let base = openarchistudio_core::import::parameter_name(&format!("Sheet {label}")).ok_or("sheet text parameter name")?;
                let name = classifications::unique_name(&base, |n| model.parameters.contains_key(n));
                notes = Some(name.clone());
                name
            }
            _ => return Err("unsupported project index column".into()),
        };
        fields.push(Field { name, heading: Some(field.heading.clone()), ..Default::default() });
    }

    // The selection follows the last field, including its variable-length
    // property record. A row also carries a second ID which is not the sheet.
    let at = columns.end + if current { 123 } else { 72 };
    let count = v.int(at)?;
    require((1..=100_000).contains(&count), "invalid index selection size")?;
    v.bytes(at + 4, count * 162)?;
    let mut seen = HashSet::new();
    let mut layouts = Vec::with_capacity(count);
    for i in 0..count {
        let p = at + 4 + i * 162;
        let id = v.id(p + 26)?;
        require(v.short(p)? == 5 && v.int(p + 2)? == 3 && id != 0 && seen.insert(id), "unsupported index selection")?;
        layouts.push(id);
    }
    let format = page_format(v, &columns, layouts.iter().copied().map(native_guid).collect())?;
    Ok(Index { format, fields, notes, layouts })
}

impl Project<'_> {
    pub(super) fn sheet_index(&mut self, id: Id, base: Id, source: &SourceView) -> Result<()> {
        let db = self.db;
        let source_record = db.get(base);
        require(source_record.bytes(72, 8)? == b"COTDYALT", "unsupported report type for sheet list")?;
        let scheme = source_record.id(56)?;
        let mut choices = db.ids("index-definition").iter().map(|&g| db.get(g)).filter(|v| v.id(49) == Ok(scheme));
        let v = choices.next().ok_or("missing index definition")?;
        require(choices.next().is_none(), "ambiguous index definition")?;
        let Index { format, fields, notes, layouts } = read_index(v, &self.session.model)?;
        let found = layouts.iter().filter(|&&key| db.is(key, "layout")).count();
        require(found > 0, "missing sheet index layouts")?;
        let sc = Schedule { name: source.name.clone(), of: "sheet".into(), fields, sheet_index: Some(format), ..Default::default() };
        if let Some(name) = &notes {
            self.session
                .model_mut()
                .parameters
                .insert(name.clone(), ProjectParameter { categories: vec!["sheet".into()], ..Default::default() });
        }
        if let Err(why) = self.add_paper_element(id, Element::Schedule(sc)) {
            if let Some(name) = notes {
                self.session.model_mut().parameters.remove(&name);
            }
            return Err(why);
        }
        if found < layouts.len() {
            self.report.partial(id, "sheet list with unresolved layouts");
        }
        if notes.is_some() {
            self.report.partial(id, "editable sheet text column without original custom cell values");
        }
        self.report.partial(id, "live sheet list with stored selection and inferred column breaks");
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EAST: Id = 0x7d3b8c2f59a041f49400000000000101;
    const WEST: Id = 0x7d3b8c2f59a041f49400000000000102;
    const OTHER: Id = 0x7d3b8c2f59a041f49400000000000103;

    fn number(bytes: &mut [u8], at: usize, n: usize) {
        bytes[at..at + 4].copy_from_slice(&(n as u32).to_le_bytes());
    }

    fn text(bytes: &mut [u8], at: usize, value: &str) -> usize {
        bytes[at - 2] = 1;
        let n = value.encode_utf16().count();
        number(bytes, at, n);
        for (pair, ch) in bytes[at + 4..].as_chunks_mut::<2>().0.iter_mut().zip(value.encode_utf16()) {
            pair.copy_from_slice(&ch.to_le_bytes());
        }
        2 * n
    }

    fn definition(current: bool, custom: bool) -> Vec<u8> {
        let mut b = vec![0; 8192];
        b[43] = if current { 131 } else { 130 };
        let mut at = if current { 313 } else { 477 };
        for i in 0..10 {
            let size: f64 = if i == 0 { 4. } else { 2. };
            let row: f64 = if i == 0 { 12. } else { 7. };
            b[at - 10..at - 2].copy_from_slice(&size.to_le_bytes());
            let len = text(&mut b, at, if i % 3 == 0 { "Test Type" } else { "Mono" });
            b[at + len + 6..at + len + 14].copy_from_slice(&row.to_le_bytes());
            at += len + 67;
        }
        let rules = at - 10;
        for i in 0..10 {
            let p = rules + i * 17;
            b[p..p + 6].copy_from_slice(&[1, 2, 11, 0, 0, 0]);
            b[p + 6] = u8::from(custom);
        }
        let (tag, header, count, next) = if current { (3, 160, 98, 152) } else { (2, 144, 43, 97) };
        let mut heading = rules + if current { 339 } else { 335 };
        let mut end = 0;
        for (i, (label, name, code, width)) in [
            ("Catalogue", "", 0i16, 0f64),
            ("Code", "Layout ID", -1247, 18.),
            ("Sheet", "Drawing name", -1246, 62.),
            ("Note", "Extra text", -1237, 24.),
        ]
        .into_iter()
        .take(if custom { 4 } else { 3 })
        .enumerate()
        {
            let off = heading + text(&mut b, heading, label);
            b[off + 12..off + 20].copy_from_slice(&width.to_le_bytes());
            let p = off + header;
            if !current && custom {
                b[p - 68] = u8::from(i == 0);
                b[p - 100] = 1;
                b[p - 98] = 2;
            }
            let size = (if current { 215 } else { 217 }) + text(&mut b, p, name);
            b[p - 22..p - 20].copy_from_slice(&[4, tag]);
            number(&mut b, p - 20, size);
            b[p - 14..p - 12].copy_from_slice(&code.to_le_bytes());
            end = p + size;
            if i == 0 {
                b[end + count] = if custom { 3 } else { 2 };
            }
            heading = end + next;
        }
        let count = end + if current { 123 } else { 72 };
        number(&mut b, count, 2);
        for (i, key) in [EAST, WEST].into_iter().enumerate() {
            let p = count + 4 + i * 162;
            b[p] = 5;
            b[p + 2] = 3;
            b[p + 26..p + 42].copy_from_slice(&key.to_be_bytes());
        }
        b.truncate(count + 4 + 2 * 162);
        b
    }

    #[test]
    fn sheet_index_follows_the_column_tree_and_preserves_live_sheet_text() {
        for (current, custom) in [(false, true), (true, false)] {
            let mut s = Session::new();
            for (id, name) in [(WEST, "West"), (EAST, "East"), (OTHER, "Not listed")] {
                let reply = s.execute("sheet", &json!({"name":name,"title_block":"none"})).unwrap();
                identify(&mut s, &reply, id).unwrap();
            }
            let mut bytes = definition(current, custom);
            let Index { format, fields, notes, layouts } = read_index(Data(&bytes), &s.model).unwrap();
            assert_eq!(layouts, [EAST, WEST]);
            assert_eq!(format.title_row, Some(12.));
            assert_eq!(format.row, 7.);
            assert_eq!(format.column_rules, custom);
            assert_eq!(format.omit_title, !current && custom);
            if format.omit_title {
                use openarchistudio_core::table::Align;
                assert_eq!(format.alignment, [[Align::Center, Align::Left]; 3]);
            }
            assert_eq!(format.widths, if custom { vec![18., 62., 24.] } else { vec![18., 62.] });
            let sc = Schedule { name: "Register".into(), of: "sheet".into(), fields, sheet_index: Some(format), ..Default::default() };
            if let Some(name) = notes {
                let m = s.model_mut();
                m.parameters.insert(name.clone(), ProjectParameter { categories: vec!["sheet".into()], ..Default::default() });
                if let Some(Element::Sheet(sheet)) = m.elements.get_mut(native_guid(WEST)) {
                    sheet.params.insert(name, json!("Revised"));
                }
            }
            openarchistudio_core::schedule::check(&s.model, &sc).unwrap();
            let table = openarchistudio_core::schedule::table(&s.model, &sc).unwrap();
            assert_eq!(table.rows.len(), 2);
            assert_eq!(table.rows[0][1], "East");
            assert_eq!(table.rows[1][1], "West");
            if custom {
                assert_eq!(table.rows[1][2], "Revised");
            }
            bytes.pop();
            assert!(read_index(Data(&bytes), &s.model).is_err());
        }
    }
}
