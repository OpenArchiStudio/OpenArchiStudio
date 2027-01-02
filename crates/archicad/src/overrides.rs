//! AC27 graphic attributes. Follow the combination's ordered assignment
//! records, not the catalogue enumeration order or localized display names.
use super::*;
use openarchistudio_core::graphic_overrides::{Book, Combination, Criterion, Ink, Rule, Scope, Test, ZoneType};

fn status_table(db: &Records, owner: Id) -> Option<([Id; 3], openarchistudio_core::phasing::Status)> {
    use openarchistudio_core::phasing::Status;
    let v = db.get(owner);
    let offset = v.0.windows(68).position(|w| {
        w.starts_with(&4u32.to_le_bytes()) && (0..4).all(|i| Data(w).id(4 + 16 * i).is_ok_and(|id| db.is(id, "status-option")))
    })?;
    let ids = [v.id(offset + 20).ok()?, v.id(offset + 36).ok()?, v.id(offset + 52).ok()?];
    let choice = v.id(offset.checked_sub(56)?).ok()?;
    let default = [Status::Existing, Status::Demolished, Status::New][ids.iter().position(|&id| id == choice)?];
    Some((ids, default))
}

fn element_statuses(db: &Records, model: &mut openarchistudio_core::model::Model) -> Vec<(Id, String)> {
    use openarchistudio_core::phasing::{self, Status};
    let mut warnings = Vec::new();
    let Some(at) = model.phases.len().checked_sub(1).filter(|n| *n > 0) else { return warnings };
    for &owner in db.ids("status-enumeration") {
        let Some((ids, default)) = status_table(db, owner) else {
            warnings.push((owner, "unresolved renovation status table".into()));
            continue;
        };
        // Most elements inherit the enumeration default. Non-default links
        // live on the option, after the record header. Only consider IDs
        // belonging to actual project elements, never names or enum labels.
        let mut explicit = HashMap::new();
        for (option, s) in ids.into_iter().zip([Status::Existing, Status::Demolished, Status::New]) {
            let v = db.get(option);
            for bytes in v.0.get(100..).unwrap_or_default().array_windows() {
                let source = Id::from_be_bytes(*bytes);
                if let Some(id) = model.elements.id(native_guid(source))
                    && model.elements.get(id).is_some_and(|e| e.params().is_some())
                {
                    explicit.insert(id, s);
                }
            }
        }
        let mut assignments = Vec::new();
        for (&id, e) in model.elements.iter().filter(|(_, e)| e.params().is_some()) {
            let status = explicit.get(&id).copied().unwrap_or(default);
            let host = match e {
                openarchistudio_core::model::Element::Door(o) | openarchistudio_core::model::Element::Window(o) => {
                    model.elements.id(o.host)
                }
                _ => None,
            };
            if status != Status::Existing || host.is_some_and(|k| explicit.get(&k).copied().unwrap_or(default) != status) {
                assignments.push((id, status));
            }
        }
        for (id, s) in assignments {
            if let Err(why) = phasing::give_status(model, id, s, at) {
                warnings.push((owner, why))
            }
        }
    }
    warnings
}

// A saved view can retain an earlier spelling of a renamed filter.
// The view settings link the current catalogue entry by identity.
fn saved_filter(db: &Records, view: openarchistudio_core::ids::Guid) -> Option<Id> {
    let node = native_guid(view.as_u128()).as_u128();
    if !db.is(node, "saved-view") && !db.is(node, "navigator-clone") {
        return None;
    }
    let options = navigator::options(db, node).ok()?;
    let setting = db.one(options, "view-renovation").ok()?;
    db.link(setting, "renovation-filter").ok()
}

fn renovation_filter(v: Data<'_>, id: Id) -> Result<(String, openarchistudio_core::phasing::PhaseFilter)> {
    let name = v.text(64)?;
    let p = 68 + 2 * v.int(64)?;
    require(!name.trim().is_empty() && v.int(p)? == 3 && v.int(p + 7)? == 3, "invalid renovation filter")?;
    let mut options = openarchistudio_core::renovation::Options { source: Some(native_guid(id)), ..Default::default() };
    let mut codes = [0; 3];
    for (i, c) in codes.iter_mut().enumerate() {
        *c = v.byte(p + 4 + i)?;
        let q = p + 11 + 8 * i;
        require(v.int(q)? == 2, "renovation option pair")?;
        options.available[i] = v.short(q + 4)? as u16;
        options.checked[i] = v.short(q + 6)? as u16;
    }
    Ok((name, openarchistudio_core::phasing::PhaseFilter::from_codes(codes, options)?))
}

pub(super) fn zone(v: Data<'_>, id: Id) -> Result<(String, [u8; 3], ZoneType)> {
    let name = v.text(55)?;
    require(!name.trim().is_empty(), "empty zone category")?;
    let p = 59 + 2 * v.int(55)?;
    let code = v.text(p + 37)?;
    let k = p + 41 + 2 * v.int(p + 37)?;
    let file = v.text(k + 2)?;
    let j = k + 6 + 2 * v.int(k + 2)?;
    let stamp = v.text(j + 2)?;
    let i = j + 6 + 2 * v.int(j + 2)?;
    let color = |k| v.short(k).map(|c| ((c + 128) / 257) as u8);
    let rgb = [color(i)?, color(i + 2)?, color(i + 4)?];
    let end = v.0.len();
    require(end >= i + 6 + 105, "truncated zone stamp")?;
    Ok((
        name,
        rgb,
        ZoneType {
            source: native_guid(id),
            index: v.int(p + 2)? as u32,
            code,
            file,
            stamp,
            main: native_guid(v.id(end - 105)?),
            revision: native_guid(v.id(end - 89)?),
        },
    ))
}

// Positions in the rule tail are relative to the surface scope. The
// preceding fill and surface can each use indexed or direct colours.
fn criteria(b: Data<'_>) -> Result<Vec<Criterion>> {
    require(b.int(48)? == 1 && b.int(22)? == 1, "unsupported graphic criterion group")?;
    let count = b.int(74)?;
    require((1..=64).contains(&count), "graphic criteria count")?;
    let mut out = Vec::new();
    let mut start = 78;
    for _ in 0..count {
        let size = b.int(start + 14)?;
        require(b.bytes(start, 8)? == [88, 106, 53, 93, 23, 185, 30, 160] && matches!(size, 42 | 60), "unsupported graphic criterion")?;
        let exclude = match b.int(start + 14 + size)? {
            1 => false,
            2 => true,
            _ => return Err("unsupported graphic comparison".into()),
        };
        let record = start;
        start += 18 + size;
        // Revision 131 uses class GUIDs in place of four-byte tool codes.
        let code: &[u8] = if size == 60 {
            require(b.short(record + 18)? == 2 && b.short(record + 20)? == 1, "graphic class format")?;
            match b.id(record + 22)? {
                0 => &[0; 4],
                0x2e33d03ae2ef1a4992a65b14bfdd7229 => b"MOOR",
                0x8c19202117d3ea4cab4ec7b6ceb5156e | 0xfa7808691fb1c946953c3864d85bdee6 | 0x42d63899afad7144944d1801372afe10 => b"MIDA",
                id => match super::rof::role(id) {
                    Some("label") => b"LBAL",
                    Some("note") => b"DROW",
                    Some("dimension") => b"_MID",
                    _ => return Err("unsupported graphic class".into()),
                },
            }
        } else {
            b.bytes(record + 20, 4)?
        };
        let name = match code {
            [0, 0, 0, 0] if !exclude => continue,
            b"MOOR" => "room",
            b"LBAL" => "tag",
            b"DROW" => "text",
            b"MIDA" | b"MIDL" | b"_MID" | b"MIDR" => "dimension",
            _ => return Err("unsupported graphic element criterion".into()),
        };
        let term = Criterion { test: Test::Category(name.into()), exclude };
        if !out.contains(&term) {
            out.push(term);
        }
    }
    Ok(out)
}

struct RuleColours<'a> {
    background: Option<Ink>,
    scope_at: usize,
    surface_at: usize,
    direct_surface: bool,
    tail: Data<'a>,
}

fn rule_colours(b: Data<'_>) -> Result<RuleColours<'_>> {
    let (ink, scope_at) = match b.byte(39)? {
        0 => {
            let n = b.short(40)? as i16;
            require(b.byte(38)? == 0 || (-1..=255).contains(&n) || n == 1001, "graphic pen index")?;
            (if n == 1001 { Ink::Category } else { Ink::Pen(n) }, 42)
        }
        1 => {
            let channel = |at| b.short(at).map(|v| ((v + 128) / 257) as u8);
            (Ink::Color([channel(40)?, channel(42)?, channel(44)?]), 46)
        }
        _ => return Err("unsupported graphic background".into()),
    };
    let surface_at = scope_at + 5;
    let (direct_surface, end) = match b.byte(surface_at + 1)? {
        0 => (false, surface_at + 8),
        1 => (true, surface_at + 6),
        _ => return Err("unsupported graphic surface".into()),
    };
    Ok(RuleColours {
        background: (b.byte(38)? != 0).then_some(ink),
        scope_at,
        surface_at,
        direct_surface,
        tail: Data(b.0.get(end..).ok_or("short graphic surface")?),
    })
}

#[test]
fn graphic_rgb_keeps_the_following_scopes_and_criteria_aligned() {
    let mut bytes = vec![0; 38];
    bytes.extend([1, 1, 0, 0, 0x80, 0x80, 0xff, 0xff]);
    bytes.extend([1, 0, 1, 3, 0]);
    bytes.extend([1, 1, 0, 128, 255, 125]);
    bytes.extend([0, 1, 1, 0]);
    let rgb = rule_colours(Data(&bytes)).unwrap();
    assert_eq!(rgb.background, Some(Ink::Color([0, 128, 255])));
    assert!(rgb.direct_surface);
    assert_eq!(rgb.tail.0, &[0, 1, 1, 0]);
    let mut normal = vec![0; 55];
    normal[38] = 1;
    normal[40..42].copy_from_slice(&(-1i16).to_le_bytes());
    normal.extend([1, 0, 0, 0]);
    let indexed = rule_colours(Data(&normal)).unwrap();
    assert_eq!(indexed.background, Some(Ink::Pen(-1)));
    assert_eq!(indexed.tail.0, &[1, 0, 0, 0]);
    normal[39] = 2;
    assert!(rule_colours(Data(&normal)).is_err());
}

impl Project<'_> {
    fn graphic_rule(&mut self, id: Id) -> Result<Rule> {
        let v = self.db.get(id);
        let name = v.text(49)?;
        let b = Data(v.0.get(53 + 2 * v.int(49)?..).ok_or("graphic rule header")?);
        require(b.short(0)? == 3 && b.short(2)? == 3, "unsupported graphic rule style")?;
        let scope =
            |i: usize| -> Result<Scope> { Ok(Scope { cut: b.byte(i)? != 0, cover: b.byte(i + 1)? != 0, drafting: b.byte(i + 2)? != 0 }) };
        let colours = rule_colours(b)?;
        let tail = colours.tail;
        let surfaces =
            |i: usize| -> Result<Scope> { Ok(Scope { cut: tail.byte(i)? != 0, cover: tail.byte(i + 1)? != 0, drafting: false }) };
        let ink = |flag, pos, min| -> Result<Option<Ink>> {
            if b.byte(flag)? == 0 {
                return Ok(None);
            }
            let n = b.short(pos)? as i16;
            if n == 1001 {
                return Ok(Some(Ink::Category));
            }
            require((min..=255).contains(&n), "graphic pen index")?;
            Ok(Some(Ink::Pen(n)))
        };
        let attr = |flag, pos, map: &HashMap<usize, String>| -> Result<Option<String>> {
            if b.byte(flag)? == 0 {
                return Ok(None);
            }
            Ok(Some(map.get(&b.int(pos)?).ok_or("unresolved graphic attribute")?.clone()))
        };
        let tests = criteria(tail);
        let status_at = match tail.int(92) {
            Ok(42) => 180,
            Ok(60) => 198,
            _ => 0,
        };
        let renovation = status_at != 0 && tail.int(48)? == 2 && tail.id(status_at) == Ok(0x6140f19c9c6ebe45bd8fd3bcf59d218e);
        // Resolve the project's own enumeration. Do not equate an
        // unassigned source element with an existing native element.
        let mut criteria = tests.clone().unwrap_or_default();
        if renovation {
            use openarchistudio_core::phasing::Status;
            let option = tail.id(status_at + 51)?;
            if self.db.is(option, "status-option")
                && let Ok(owner) = self.db.link(self.db.get(option), "status-enumeration")
                && let Some((ids, _)) = status_table(self.db, owner)
            {
                for (id, s) in ids.into_iter().zip([Status::Existing, Status::Demolished, Status::New]) {
                    if id == option {
                        criteria.push(Criterion { test: Test::Status(s), exclude: false });
                    }
                }
            }
        }
        let pattern_scope = scope(25)?;
        let hide_dividers = tail.byte(6)? == 0 && b.byte(18)? != 0 && pattern_scope.cut;
        let surface = if colours.direct_surface {
            if b.byte(colours.surface_at)? != 0 {
                self.report.partial(id, "direct surface colour without a material reference");
            }
            None
        } else {
            attr(colours.surface_at, colours.surface_at + 4, &self.surfaces)?
        };
        Ok(Rule {
            name,
            source: Some(native_guid(id)),
            inactive: tests.is_err() && !(renovation && criteria.len() == 1 && matches!(criteria[0].test, Test::Status(_))),
            renovation,
            criteria,
            any: false,
            properties: None,
            line: attr(4, 7, &self.line_types)?,
            pen: ink(13, 14, 1)?,
            color_only: tail.byte(2)? == 0,
            pattern: attr(18, 21, &self.fill_names)?,
            pattern_scope,
            foreground: ink(30, 31, 1)?,
            foreground_scope: scope(33)?,
            background: colours.background,
            background_scope: scope(colours.scope_at)?,
            surface,
            surface_scope: surfaces(0)?,
            hide_contours: tail.byte(3)? != 0,
            contour_scope: surfaces(4)?,
            hide_dividers,
        })
    }

    pub(super) fn graphic_attributes(&mut self) -> Result<()> {
        let db = self.db;
        let mut book = Book::default();
        for &id in db.ids("zone-category") {
            match zone(db.get(id), id) {
                Ok((name, rgb, def)) => {
                    book.zone_types.insert(name.clone(), def);
                    self.session.model_mut().types.room.entry(name).or_default().colour = Some(rgb);
                }
                Err(reason) => self.report.partial(id, &reason),
            }
        }
        let mut ids = Vec::new();
        for &owner in db.ids("graphic-book") {
            ids.extend(db.many(db.get(owner), "graphic-rule"))
        }
        ids.extend_from_slice(db.ids("graphic-rule"));
        let mut keys = HashMap::new();
        let c = &mut book.catalogue;
        for id in ids {
            if keys.contains_key(&id) {
                continue;
            }
            self.progress.check()?;
            match self.graphic_rule(id) {
                Ok(rule) => {
                    if rule.inactive {
                        self.report.partial(id, "graphic rule disabled pending source criteria");
                    }
                    let key = keys.len() as u32 + 1;
                    keys.insert(id, key);
                    c.rules.insert(key, rule);
                }
                Err(reason) => self.report.partial(id, &reason),
            }
        }
        let mut names = HashMap::new();
        for &id in db.ids("graphic-combination") {
            let v = db.get(id);
            let Ok(name) = v.text(49) else {
                self.report.partial(id, "graphic combination name");
                continue;
            };
            let mut rules = Vec::new();
            for a in db.many(v, "graphic-assignment") {
                if let Ok(rule) = db.link(db.get(a), "graphic-rule")
                    && let Some(&key) = keys.get(&rule)
                    && !rules.contains(&key)
                {
                    rules.push(key)
                } else {
                    self.report.partial(a, "unresolved graphic assignment");
                }
            }
            let key = if rules.is_empty() && v.byte(53 + 2 * v.int(49)?)? == 1 { 0 } else { c.combinations.len() as u32 + 1 };
            names.insert(name.clone(), key);
            c.combinations.insert(key, Combination { name, rules, source: Some(native_guid(id)) });
        }
        for src in &self.session.model.browser.sources {
            if let Some(&key) = names.get(&src.overrides) {
                book.assigned.insert(src.id, key);
            }
        }
        if let Err(why) = book.validate() {
            if let Some(&id) = db.ids("graphic-rule").first().or_else(|| db.ids("graphic-combination").first()) {
                self.report.partial(id, &why);
            }
            book.catalogue = Default::default();
            book.assigned.clear();
        }
        let mut filters = std::collections::BTreeMap::new();
        let system = db
            .ids("renovation-book")
            .iter()
            .filter_map(|&owner| db.many(db.get(owner), "renovation-filter").into_iter().next())
            .collect::<Vec<_>>();
        for &id in db.ids("renovation-filter") {
            if system.contains(&id) {
                continue;
            }
            match renovation_filter(db.get(id), id) {
                Ok((name, f)) if !filters.contains_key(&name) && filters.len() < openarchistudio_core::phasing::MAX_PHASE_FILTERS => {
                    filters.insert(name, f);
                }
                Ok(_) => self.report.partial(id, "duplicate or excessive renovation filters"),
                Err(reason) => self.report.partial(id, &reason),
            }
        }
        if !filters.is_empty() {
            let m = self.session.model_mut();
            for src in &m.browser.sources {
                let name = match saved_filter(db, src.id) {
                    Some(id) => {
                        filters.iter().find_map(|(name, f)| (f.renovation.as_ref()?.source == Some(native_guid(id))).then_some(name))
                    }
                    None => filters.contains_key(&src.renovation).then_some(&src.renovation),
                };
                if let Some(name) = name
                    && let Some(g) = m.elements.get_mut(src.id).and_then(openarchistudio_core::graphics::graphics_mut)
                {
                    g.phase_filter = Some(name.clone());
                }
            }
            // The assignment is bidirectional. Exclude navigator records
            // that only name a filter in their saved display settings.
            for (name, f) in &filters {
                let Some(src) = f.renovation.as_ref().and_then(|o| o.source) else { continue };
                let Some(&id) = db.ids("renovation-filter").iter().find(|&&id| native_guid(id) == src) else { continue };
                let v = db.get(id);
                let offset = 68 + 2 * v.int(64)? + 35;
                for bytes in v.0.get(offset..).unwrap_or_default().array_windows() {
                    let source = Id::from_be_bytes(*bytes);
                    let key = native_guid(source);
                    if db.contains_record(source)
                        && let Some(e) = m.elements.get(key)
                        && openarchistudio_core::graphics::drawn(openarchistudio_core::graphics::category_of(m, e))
                        && db.many(db.get(source), "renovation-filter").contains(&id)
                    {
                        book.element_filters.insert(key, name.clone());
                    }
                }
            }
            m.phase_filters = filters;
        }
        for (id, why) in element_statuses(db, self.session.model_mut()) {
            self.report.partial(id, &why);
        }
        self.session.model_mut().project_layers.overrides = book;
        Ok(())
    }
}
