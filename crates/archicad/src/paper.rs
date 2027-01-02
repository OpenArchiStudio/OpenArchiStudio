//! Native title blocks, layouts and placed views.
use super::*;

// A browser path must be unambiguous after both trimming and shortening.
// Count characters, not UTF-8 bytes, and reserve space for the suffix.
pub(super) fn folder_label(source: &str, mut taken: impl FnMut(&str) -> bool) -> String {
    let base = source.trim().replace('/', "∕");
    let mut suffix = String::new();
    let mut index = 1;
    loop {
        let room = openarchistudio_core::browser::MAX_NAME - suffix.len();
        let prefix: String = base.chars().take(room).collect();
        let name = format!("{}{suffix}", prefix.trim_end());
        if !taken(&name) {
            return name;
        }
        index += 1;
        suffix = format!(" ({index})");
    }
}

#[test]
fn folder_labels_keep_their_suffix_beyond_the_browser_limit() {
    let stem = "界".repeat(openarchistudio_core::browser::MAX_NAME);
    let first = folder_label(&format!("  {stem} A"), |_| false);
    let second = folder_label(&format!("{stem} B"), |name| name == first);
    assert_eq!(first, stem);
    assert_eq!(second.chars().count(), openarchistudio_core::browser::MAX_NAME);
    assert!(second.ends_with(" (2)"));
    assert_eq!(folder_label("  A/B  ", |_| false), "A∕B");
}

fn point(v: Data<'_>, at: usize) -> Result<[f64; 2]> {
    let p = v.point::<2>(at)?;
    require(p.iter().all(|x| x.abs() < 20000.), "drawing extent")?;
    Ok(p.map(|x| (x * 1e4).round() / 1e4))
}
fn paper_size(name: &str, [x, y]: [f64; 2]) -> [usize; 2] {
    let sizes = [[841, 1189], [594, 841], [420, 594], [297, 420], [210, 297]];
    let sheet = name.match_indices(['A', 'А']).find_map(|(i, a)| {
        let mut chars = name[i + a.len()..].chars();
        let k = chars.next()?.to_digit(10)? as usize;
        if chars.next().is_some_and(|c| c.is_alphanumeric() || c == '_') { None } else { sizes.get(k).copied() }
    });
    let distance = |[w, h]: [usize; 2]| (x.min(y) - w as f64).abs() + (x.max(y) - h as f64).abs();
    let [w, h] = sheet.or_else(|| sizes.into_iter().min_by(|&a, &b| distance(a).total_cmp(&distance(b)))).unwrap_or([210, 297]);
    if x > y { [h, w] } else { [w, h] }
}

// Paper belongs to the master navigator item. Layout and master
// databases have different GUIDs from their corresponding navigator nodes.
fn paper(db: &Records, v: Data<'_>) -> Result<([f64; 2], [f64; 4])> {
    let mut r = v;
    for kind in ["master-info", "master-link", "master-node", "navigator-data"] {
        r = db.one(r, kind)?;
    }
    let at = if earlier::Layout::read(db) == Some(earlier::Layout::Short) { 91 } else { 94 };
    let size = r.point::<2>(at)?;
    let [left, top, right, bottom] = r.point::<4>(at + 16)?;
    let margins = [top, bottom, left, right];
    require(
        size.into_iter().all(|v| (openarchistudio_core::model::MIN_PAPER..=openarchistudio_core::model::MAX_PAPER).contains(&v))
            && margins.into_iter().all(|v| v >= 0.)
            && left + right < size[0]
            && top + bottom < size[1],
        "master paper",
    )?;
    Ok((size, margins))
}

struct BookOrder {
    folders: Vec<(String, Option<String>, Id, String)>,
    sheets: Vec<(Id, Option<String>)>,
    seen: HashSet<Id>,
}

impl BookOrder {
    fn visit(&mut self, db: &Records, id: Id, folder: Option<&str>, depth: usize) -> Result<()> {
        require(depth < 32, "layout nesting")?;
        if !self.seen.insert(id) {
            return Ok(());
        }
        let v = db.get(id);
        let mut children = Vec::new();
        for kind in ["subset", "layout-node"] {
            for child in db.many(v, kind) {
                if !self.seen.contains(&child) {
                    children.push((child, kind));
                }
            }
        }
        // Links may include the parent. Walk children once and keep the
        // serialized order even when sheets and subsets are interleaved.
        let positions: HashMap<_, _> = children.into_iter().collect();
        for bytes in v.0.windows(16) {
            let Ok(key) = bytes.try_into() else { continue };
            let child = Id::from_be_bytes(key);
            let Some(&kind) = positions.get(&child) else { continue };
            if self.seen.contains(&child) {
                continue;
            }
            let node = db.get(child);
            if kind == "subset" {
                let at = if earlier::Layout::read(db) == Some(earlier::Layout::Short) { 55 } else { 58 };
                let code = node.text(at)?;
                let name = node.text(at + 7 + 2 * node.int(at)?)?;
                let label = if name.is_empty() { code.clone() } else { name };
                if label.trim().is_empty() {
                    continue;
                }
                // The native browser addresses a folder by its path, even
                // when the source has distinct nodes with identical names.
                let label = folder_label(&label, |candidate| {
                    self.folders.iter().any(|(name, parent, ..)| parent.as_deref() == folder && name == candidate)
                });
                let path = folder.map_or_else(|| label.clone(), |p| format!("{p}/{label}"));
                self.folders.push((label, folder.map(str::to_owned), child, code));
                self.visit(db, child, Some(&path), depth + 1)?;
            } else {
                self.seen.insert(child);
                let layout =
                    db.one(node, "layout-link").and_then(|link| db.one(link, "layout-info")).and_then(|info| db.link(info, "layout"));
                if let Ok(layout) = layout
                    && self.seen.insert(layout)
                {
                    self.sheets.push((layout, folder.map(str::to_owned)));
                }
            }
        }
        Ok(())
    }
    fn read(db: &Records) -> Result<Self> {
        let mut order = Self { folders: Vec::new(), sheets: Vec::new(), seen: HashSet::new() };
        for &id in db.ids("book") {
            order.visit(db, id, None, 0)?;
        }
        for &id in db.ids("layout") {
            if order.seen.insert(id) {
                order.sheets.push((id, None));
            }
        }
        Ok(order)
    }
}

impl Project<'_> {
    pub(super) fn model_graphics(&mut self) -> Result<hatch::Ink> {
        let db = self.db;
        let mut ink = hatch::Ink::read(db, &self.session.model.pen_sets);
        // AC27 stores a variable run table between the edge material
        // and the cover fill. Read graphic attributes separately from
        // construction so a missing pattern never drops the slab.
        for &id in db.ids("floor") {
            let guid = native_guid(id);
            if self.session.model.elements.get(guid).is_none() {
                continue;
            }
            let v = db.get(id);
            let parse = || -> Result<_> {
                let (shift, side) = self.floor_styles.get(&id).copied().ok_or("missing floor styles")?;
                let count = v.int(side + 10)?;
                require(count <= 100000, "floor edge attributes")?;
                let at = side + 26 + 8 * count;
                let contour = u8::try_from(v.short(at)?).ok().filter(|n| *n > 0);
                let fill = if v.byte(shift + 383)? == 1 { ink.slab_pen(v, at)? } else { None };
                Ok((contour, fill))
            };
            let result = parse();
            let m = self.session.model_mut();
            // The import initially limits each slab to its own storey.
            // Later, a saved manual visibility range can override this.
            let symbol = m.project_layers.symbols.entry(guid).or_insert_with(|| openarchistudio_core::project_layers::PlanSymbol {
                stories: openarchistudio_core::project_layers::Stories::Home,
                ..Default::default()
            });
            match result {
                Ok((contour, fill)) => {
                    if let Some(n) = contour {
                        m.pen_sets.outlines.insert(guid, n);
                    }
                    symbol.fill_pen = fill;
                }
                Err(e) => self.report.partial(id, &e),
            }
        }
        self.plan_annotations(&mut ink)?;
        for &key in db.ids("elevation-db") {
            if let Ok(id) = self.elevation_key(key)
                && self.session.model.elements.get(native_guid(id)).is_some()
            {
                self.fills_on(key, native_guid(id), &mut ink, None)?;
            }
        }
        for &base in db.ids("document-3d").iter().chain(db.ids("interior-source")).chain(db.ids("worksheet")) {
            if let Ok(key) = views::projection_owner(db, db.get(base))
                && let Some(view) = self
                    .session
                    .model
                    .browser
                    .sources
                    .iter()
                    .find(|v| v.source == native_guid(base) && self.session.model.elements.get(v.id).is_some())
                    .map(|v| v.id)
            {
                self.fills_on(key, view, &mut ink, None)?;
            }
        }
        Ok(ink)
    }

    pub(super) fn book(&mut self, mut ink: hatch::Ink) -> Result<()> {
        let db = self.db;
        let layout = earlier::Layout::read(db);
        let label = if layout == Some(earlier::Layout::Short) { 56 } else { 59 };
        // Short layout records list the drawing rather than its reference.
        // Resolve only unambiguous owner/drawing pairs, in the owner's order.
        let mut references = HashMap::new();
        if layout == Some(earlier::Layout::Short) {
            for &key in db.ids("drawref") {
                self.progress.check()?;
                let row = db.get(key);
                let owner = db.link(row, "layout").or_else(|_| db.link(row, "master"));
                if let (Ok(owner), Ok(drawing)) = (owner, db.link(row, "drawing")) {
                    references.entry((owner, drawing)).and_modify(|v| *v = None).or_insert(Some(key));
                }
            }
        }
        let drawings = |id| {
            if layout == Some(earlier::Layout::Short) {
                db.many(db.get(id), "drawing").into_iter().filter_map(|drawing| *references.get(&(id, drawing))?).collect()
            } else {
                db.many(db.get(id), "drawref")
            }
        };
        let mut skipped = 0;
        let mut masters = HashMap::new();
        let mut stored = stored::Stored::new()?;
        self.progress.phase(
            openarchistudio_i18n::ui_msg!("Preparing layouts and drawings"),
            (db.ids("master").len() + db.ids("layout").len()) as u64,
            90,
            93,
        );
        for &id in db.ids("master") {
            self.progress.check()?;
            let v = db.get(id);
            let mut name = v.text(label)?.trim().to_owned();
            let base = name.clone();
            let mut suffix = 1;
            while self.session.model.browser.masters.contains_key(&name) {
                suffix += 1;
                name = format!("{base} ({suffix})");
            }
            let mut symbols = Vec::new();
            self.paper_fills(id, &mut ink, Some(&mut symbols))?;
            let mut extent = [0.0_f64; 2];
            for kind in ["line", "border"] {
                for ref_id in db.many(v, kind) {
                    let r = db.get(ref_id);
                    let at = layout.map_or(164, |l| l.line_at(r, kind == "border"));
                    let (Ok([x, y]), Ok([a, b])) = (point(r, at), point(r, at + 16)) else {
                        self.report.skip(kind, ref_id, "drawing extent");
                        continue;
                    };
                    extent = [extent[0].max(x).max(a), extent[1].max(y).max(b)];
                    if kind == "line" {
                        let pen = if layout == Some(earlier::Layout::Wide) { 126 } else { 112 };
                        let style = r.short(pen + 6).ok().and_then(|index| self.line_types.get(&index));
                        symbols.push(json!({"line":[[x,y],[a,b]],"style":style,"guid":native_guid(ref_id)}));
                        if let Ok(n) = r.short(pen)
                            && (1..=255).contains(&n)
                        {
                            self.session.model_mut().pen_sets.numbers.insert(native_guid(ref_id), n as u8);
                        }
                    } else {
                        symbols.push(json!({"line":[[x,y],[a,y],[a,b],[x,b],[x,y]]}));
                    }
                }
            }
            let mut types = BTreeMap::new();
            for note in db.many(v, "note") {
                if let Err(e) = self.master_text(note, &mut symbols, &mut types) {
                    self.report.skip("master text", note, &e);
                }
            }
            let ([w, h], margins) = paper(db, v).unwrap_or_else(|_| {
                self.report.partial(id, "estimated paper");
                (paper_size(&name, extent).map(|v| v as f64), [5.; 4])
            });
            construct(
                &mut self.session,
                "object",
                &json!({"category":"title_block","name":name,"types":{"Standard":{}},"parameters":[{"name":"Sheet Width","value":w},{"name":"Sheet Height","value":h}],"symbols":symbols,"text_types":types}),
            )?;
            let master = name.clone();
            construct(
                &mut self.session,
                "master_layout",
                &json!({"name":master,"definition":{"size":format!("{w}x{h}"),"orientation":"landscape","title_block":format!("{name}: Standard"),"settings":{"margins":margins,"rounded_print_origin":true}}}),
            )?;
            for key in drawings(id) {
                match self.stored_drawing(&mut stored, id, Some(&master), key) {
                    Ok(true) => {}
                    Ok(false) => {
                        skipped += 1;
                        self.report.skip("master drawing", key, "unresolved view");
                    }
                    Err(e) => {
                        self.progress.check()?;
                        skipped += 1;
                        self.report.skip("master drawing", key, &e);
                    }
                }
            }
            masters.insert(id, master);
            self.progress.step(1);
        }
        let order = match BookOrder::read(db) {
            Ok(order) => order,
            Err(reason) if layout.is_some() => {
                let sheets = db
                    .ids("layout")
                    .iter()
                    .map(|&id| {
                        self.report.partial(id, &reason);
                        (id, None)
                    })
                    .collect();
                BookOrder { folders: Vec::new(), sheets, seen: HashSet::new() }
            }
            Err(reason) => return Err(reason),
        };
        // A repeated number across two subsets is evidence of independent
        // numbering. Preserve the actual number in every view of the book.
        let mut assigned = HashMap::new();
        let mut independent = HashSet::new();
        for (id, folder) in &order.sheets {
            let v = db.get(*id);
            let number = v.text(label + 6 + 2 * v.int(label)?)?;
            if !number.trim().is_empty()
                && let Some(previous) = assigned.insert(number, folder)
                && previous != folder
            {
                independent.extend(previous.iter().chain(folder.iter()).cloned());
            }
        }
        let reserved: HashSet<_> = assigned.into_keys().collect();
        for (name, parent, source, code) in order.folders {
            let result = construct(&mut self.session, "browser_folder", &json!({"name":name,"tree":"sheets","in":parent}))?;
            let path = result["folder"].as_str().ok_or("missing subset path")?;
            let mut list = &mut self.session.model_mut().browser.sheets.folders;
            let mut parts = path.split('/').peekable();
            while let Some(label) = parts.next() {
                let folder = list.iter_mut().find(|f| f.name == label).ok_or("missing subset")?;
                if parts.peek().is_none() {
                    folder.guid = native_guid(source);
                    folder.subset = Some(openarchistudio_core::browser::layouts::Subset {
                        separate: independent.contains(path),
                        custom_id: (!code.is_empty()).then_some(code),
                        ..Default::default()
                    });
                    break;
                }
                list = &mut folder.folders;
            }
        }
        super::sync_attributes(self.session.model_mut());
        let mut numbers = HashSet::new();
        let mut sheets = Vec::new();
        for (id, folder) in order.sheets {
            let v = db.get(id);
            let source = v.text(label + 6 + 2 * v.int(label)?)?;
            // Unnumbered covers may use a single space. Keep the numbers
            // of later sheets available when assigning a fallback.
            let missing = source.trim().is_empty();
            let base = if missing { (sheets.len() + 1).to_string() } else { source.clone() };
            let mut number = base.clone();
            let mut n = 1;
            let scope = folder.as_ref().filter(|name| independent.contains(*name)).cloned();
            while ((missing || n > 1) && reserved.contains(&number)) || !numbers.insert((scope.clone(), number.clone())) {
                n += 1;
                number = format!("{base} ({n})");
            }
            if number != source {
                self.report.partial(id, "missing or repeated sheet number in the same subset");
            }
            sheets.push((folder, number, id));
        }
        let mut views = HashSet::new();
        let mut resources = content::Resources::default();
        for (folder, number, id) in sheets {
            self.progress.check()?;
            let v = db.get(id);
            let master = masters.get(&db.link(v, "master")?).ok_or("missing sheet master")?;
            self.report.partial(id, "incomplete sheet graphics");
            openarchistudio_core::commands::sheet_with_guid(
                &mut self.session,
                &json!({"number":number,"name":v.text(label)?,"master":master,"subset":folder,"info":{}}),
                Some(native_guid(id)),
            )?;
            // The master is shared. Its title block instance belongs to
            // the individual layout, as does the layout information record.
            if let Ok(info) = db.link(v, "layout-info")
                && let Some((stamp, _)) = self.session.model.title_block_on(native_guid(id))
            {
                identify(&mut self.session, &json!({"id":stamp}), info)?;
            }
            self.content(&mut resources, id)?;
            self.paper_fills(id, &mut ink, None)?;
            for key in drawings(id) {
                match self.stored_drawing(&mut stored, id, None, key) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(e) => {
                        self.progress.check()?;
                        skipped += 1;
                        self.report.skip("drawing", key, &e);
                        continue;
                    }
                }
                match self.linked_drawing(id, key) {
                    Ok(true) => continue,
                    Ok(false) => {}
                    Err(e) => {
                        self.progress.check()?;
                        skipped += 1;
                        self.report.skip("drawing", db.link(db.get(key), "drawing").unwrap_or(key), &e);
                        continue;
                    }
                }
                let drawing = || -> Result<_> {
                    let item = db.get(key);
                    let view = db.one(item, "drawing")?;
                    let position = views::DrawingPosition::read(view)?;
                    require(position.angle()? == 0., "rotated drawing")?;
                    let plan = || -> Result<_> {
                        let linked = db.one(view, "linked-drawing")?;
                        let source = db.one(linked, "drawing-source")?;
                        let saved = db.get(navigator::view_link(db, source)?);
                        let story = db.link(db.one(saved, "view-source")?, "story")?;
                        self.levels.values().find(|level| level.source == story).ok_or_else(|| "drawing storey".into())
                    };
                    let name = if layout == Some(earlier::Layout::Wide)
                        && let Ok(level) = plan()
                    {
                        level.name.clone()
                    } else {
                        item.text(if layout == Some(earlier::Layout::Short) { 112 } else { 101 })?.trim().to_owned()
                    };
                    Ok((name, point(view, views::drawing_origin(view))?, position.scale()?.round() as u32))
                };
                let (name, at, scale) = match drawing() {
                    Ok(drawing) => drawing,
                    Err(e) => {
                        self.report.skip("drawing", db.link(db.get(key), "drawing").unwrap_or(key), &e);
                        skipped += 1;
                        continue;
                    }
                };
                if !self.levels.values().any(|l| l.name == name) && !views.contains(&name) {
                    let facing = match name.split_whitespace().next().unwrap_or_default() {
                        "Западный" => "west",
                        "Северный" => "north",
                        "Восточный" => "east",
                        "Южный" => "south",
                        _ => "",
                    };
                    if facing.is_empty() || !name.to_lowercase().contains("фасад") {
                        skipped += 1;
                        continue;
                    }
                    if let Err(e) = construct(&mut self.session, "elevation", &json!({"facing":facing,"name":name})) {
                        self.progress.check()?;
                        self.report.skip("drawing", key, &e);
                        skipped += 1;
                        continue;
                    }
                    views.insert(name.clone());
                }
                if let Err(e) = self.place_named(id, key, &name, at, scale) {
                    self.progress.check()?;
                    self.report.skip("drawing", db.link(db.get(key), "drawing").unwrap_or(key), &e);
                    skipped += 1;
                }
            }
            self.progress.step(1);
        }
        self.skipped_drawings = skipped;
        // Follow future changes to a subset only if its full ordered
        // membership was confirmed by the stored index.
        let m = self.session.model_mut();
        let folders = m.browser.folders(openarchistudio_core::browser::Tree::Sheets);
        for (_, element) in m.elements.iter_mut() {
            if let openarchistudio_core::model::Element::Schedule(sc) = element
                && let Some(index) = &mut sc.sheet_index
                && !index.sheets.is_empty()
            {
                index.folder = folders
                    .iter()
                    .find(|f| {
                        f.items
                            .iter()
                            .filter_map(|item| match item {
                                openarchistudio_core::browser::Item::View(g) => Some(*g),
                                _ => None,
                            })
                            .eq(index.sheets.iter().copied())
                    })
                    .map(|f| f.guid);
            }
        }
        for &id in db.ids("hatch") {
            if !ink.seen.contains(&id) {
                self.report.skip("hatch", id, "model fill");
            }
        }
        Ok(())
    }

    /// A drawing whose source is not among the saved views, on the view of its name. A whole view goes on one sheet, so
    /// each further drawing of a plan shows the frame it was saved with, or all of the plan where Archicad never made
    /// one. The element is checked here: an error in the final check would reject the project for one drawing.
    pub(super) fn place_named(&mut self, sheet: Id, key: Id, name: &str, at: [f64; 2], scale: u32) -> Result<()> {
        use openarchistudio_core::{geom::P2, model::Element, sheet::framing};
        let m = &self.session.model;
        let view = m.view_named(name).ok_or("missing named view")?;
        let guid = m.guid(view);
        let mut place = json!({"sheet":native_guid(sheet),"view":name,"at":at,"scale":scale});
        let earlier_plan = earlier::Layout::read(self.db).is_some() && matches!(m.elements.get(view), Some(Element::Level(_)));
        if earlier_plan || m.elements.values().any(|e| matches!(e, Element::Viewport(v) if v.view == guid && v.crop.is_none())) {
            require(
                matches!(m.elements.get(view), Some(Element::Level(_) | Element::PlanView(_))),
                "the view is on another sheet and only a plan can be repeated",
            )?;
            let drawing = self.db.one(self.db.get(key), "drawing")?;
            if views::never_updated(drawing)? {
                // Where the plan would lie in it is unknown, so it stands in the middle, as the first one does.
                let v = framing(m, view, f64::from(scale)).ok_or("the plan has no extent")?;
                let (middle, half) = (P2(v.cx, v.cy), P2(f64::from(v.width), f64::from(v.height)) * (0.5 / v.scale));
                place["crop"] = json!([middle - half, middle + half]);
            } else {
                let (centre, crop, polygon) = views::plan_frame(drawing, f64::from(scale))?;
                place["at"] = json!(centre);
                place["crop"] = json!(crop);
                place["polygon"] = json!(polygon);
            }
        }
        let reply = construct(&mut self.session, "place", &place)?;
        let id = reply["id"].as_u64().ok_or("PLN: no created element")?;
        let m = self.session.model_mut();
        m.check_import_element(id).inspect_err(|_| {
            m.elements.remove(id);
        })
    }
}
