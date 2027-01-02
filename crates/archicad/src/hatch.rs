//! Paper fills. Ring offsets are one-based cumulative indices.
//! Each circular edge refers to a pair of adjacent vertices.
use super::*;
use openarchistudio_core::fills::{FillPattern, FillUsage, HatchLine, Paint, SymbolTile, Target};
use openarchistudio_core::{curves::Curve, geom::P2, sketch::SketchLine};

// Attribute units are metres. Family offsets and symbol geometry live in
// the local basis before rotation and before scaling from paper to model.
fn pattern(v: Data<'_>) -> Result<(usize, String, FillPattern, bool)> {
    let name = v.text(55)?.trim().to_owned();
    require(!name.is_empty() && name.chars().count() <= openarchistudio_core::model::MAX_TEXT, "invalid fill name")?;
    let at = 94 + 2 * v.int(55)?;
    let index = v.int(at - 33)?;
    let flags = v.short(at - 29)?;
    let target = if flags & 1 != 0 { Target::Model } else { Target::Drafting };
    let usage = FillUsage { drafting: flags & 4 != 0, cover: flags & 8 != 0, cut: flags & 2 != 0 };
    let mut p = FillPattern { target, usage, ..Default::default() };
    let kind = v.short(at + 64)?;
    let (x, y) = (v.mm(at + 8)?, v.mm(at + 16)?);
    let angle = v.number(at + 24)?;
    let (sin, cos) = angle.sin_cos();
    let rotate = |a: f64, b: f64| P2(a * x * cos - b * y * sin, a * x * sin + b * y * cos);
    let point = |i| -> Result<P2> { Ok(rotate(v.number(i)?, v.number(i + 8)?)) };
    let mut approximate = false;
    match kind {
        // A scale-free fill may have a unit line in both collapsed axes.
        // Require the complete placeholder. A corrupt vector table must
        // still fail instead of being silently replaced by its preview.
        0 if x == 0. && y == 0. => {
            let i = at + 82;
            require(
                v.int(at + 74)? == 1
                    && v.int(at + 78)? == 56
                    && v.number(i)? == 1.
                    && v.bytes(i + 8, 32)? == [0; 32]
                    && v.int(i + 40)? == 1
                    && v.int(i + 44)? == 0
                    && v.number(i + 48)? == 1.,
                "invalid scale-free vector fill",
            )?;
            p.bitmap = Some(v.bytes(at, 8)?.try_into().map_err(|_| "fill bitmap")?);
            approximate = true;
        }
        0 => {
            let count = v.int(at + 74)?;
            require((1..=openarchistudio_core::fills::MAX_FAMILIES).contains(&count) && x > 0. && y > 0., "invalid vector fill")?;
            let mut i = at + 82;
            let end = i + v.int(at + 78)?;
            for _ in 0..count {
                let (s, c) = v.number(i + 8)?.sin_cos();
                let along = rotate(c, s);
                let len = along.length();
                let n = v.int(i + 40)?;
                require(n <= openarchistudio_core::fills::MAX_DASHES && len > 0., "invalid fill dashes")?;
                let delta = along * v.number(i + 16)? + rotate(-s, c) * v.number(i)?;
                let mut dashes = Vec::with_capacity(n);
                for j in 0..n {
                    let dash = v.number(i + 48 + j * 8)? * len;
                    dashes.push(if j % 2 == 0 { dash } else { -dash });
                }
                p.lines.push(HatchLine {
                    angle: along.1.atan2(along.0).to_degrees().rem_euclid(360.),
                    origin: point(i + 24)?,
                    shift: if n == 0 { 0. } else { delta.dot(along) / len },
                    spacing: (along.0 * delta.1 - along.1 * delta.0).abs() / len,
                    dashes,
                });
                i += 48 + 8 * n;
            }
            require(i == end, "vector fill length")?;
        }
        1 => {
            let (points, lines, arcs, polygons) = (v.int(at + 74)?, v.int(at + 78)?, v.int(at + 82)?, v.int(at + 86)?);
            require(points <= 8192 && lines + arcs * 32 <= 8192 && polygons <= 256, "symbol fill size")?;
            let mut segments = Vec::new();
            // Hotspots locate the motif but have no stroke of their own.
            v.bytes(at + 90, 16 * points)?;
            let mut i = at + 90 + 16 * points;
            for _ in 0..lines {
                segments.push([point(i)?, point(i + 16)?]);
                i += 32;
            }
            for _ in 0..arcs {
                let (cx, cy) = (v.number(i)?, v.number(i + 8)?);
                let (dx, dy) = (v.number(i + 16)? - cx, v.number(i + 24)? - cy);
                let sweep = v.number(i + 32)?;
                let turn = std::f64::consts::TAU;
                let sweep = if sweep.abs() < 1e-10 { turn } else { sweep };
                require(sweep.abs() <= turn + 1e-6, "symbol arc angle")?;
                let steps = (sweep.abs() * 32. / turn).ceil().clamp(2., 32.) as usize;
                let mut last = point(i + 16)?;
                for j in 1..=steps {
                    let (s, c) = (sweep * j as f64 / steps as f64).sin_cos();
                    let next = rotate(cx + dx * c - dy * s, cy + dx * s + dy * c);
                    segments.push([last, next]);
                    last = next;
                }
                i += 40;
            }
            approximate = arcs + polygons > 0;
            if polygons > 0 {
                // A single byte count covers the entire array of polygons.
                let size = v.int(i)?;
                i += 4;
                v.bytes(i, size)?;
                let end = i + size;
                for _ in 0..polygons {
                    let n = v.int(i)?;
                    require(
                        (4..=8192).contains(&n) && segments.len() + n - 1 <= 8192 && v.int(i + 4)? == 1 && v.int(i + 8)? == 0,
                        "symbol polygon",
                    )?;
                    let limits = i + 32 + n * 16;
                    require(limits + 8 <= end && v.int(limits)? == 0 && v.int(limits + 4)? == n, "symbol polygon extent")?;
                    let mut last = point(i + 32)?;
                    for j in 1..n {
                        let next = point(i + 32 + 16 * j)?;
                        segments.push([last, next]);
                        last = next;
                    }
                    i = limits + 8;
                }
                require(i == end, "symbol polygon length")?;
            }
            p.tile = Some(SymbolTile { axes: [point(at + 32)?, point(at + 48)?], segments });
        }
        2 => p.coverage = Some(v.number(at + 72)?),
        4 => p.paint = Some(Paint::Linear),
        5 => p.paint = Some(Paint::Radial),
        6 => {
            let n = v.int(at + 74)?;
            require((1..=4096).contains(&n), "image fill name")?;
            let source = v.text(at + 74)?;
            let pos = at + 80 + 2 * n;
            p.paint =
                Some(Paint::Image { source, size: [v.mm(pos)?, v.mm(pos + 8)?], angle: v.number(pos + 16)?.to_degrees(), picture: None });
        }
        _ => return Err("unknown fill kind".into()),
    }
    p.check(&name)?;
    Ok((index, name, p, approximate))
}

#[test]
fn symbol_hotspots_and_multiple_polygons_keep_their_own_boundaries() {
    let at = 96;
    let mut v = vec![0; at + 90];
    v[55] = 1;
    v[59] = b'X';
    v[61 + 2] = 8;
    let mut screen = v.clone();
    screen[at..at + 8].copy_from_slice(&[0x0f, 0xf0, 0x0f, 0xf0, 0x0f, 0xf0, 0x0f, 0xf0]);
    screen[at + 74] = 1;
    screen[at + 78] = 56;
    screen[at + 82..at + 90].copy_from_slice(&1f64.to_le_bytes());
    screen.extend([0; 32]);
    screen.extend(1u64.to_le_bytes());
    screen.extend(1f64.to_le_bytes());
    let (_, _, fill, partial) = pattern(Data(&screen)).unwrap();
    assert!(partial);
    assert_eq!(fill.ink_coverage(), Some(0.5));
    screen[at + 78] -= 1;
    assert!(pattern(Data(&screen)).is_err());
    v[at + 64] = 1;
    v[at + 74] = 1;
    v[at + 86] = 2;
    for offset in [8, 16, 32, 56] {
        v[at + offset..at + offset + 8].copy_from_slice(&1f64.to_le_bytes());
    }
    v.extend([0; 16]);
    let size = v.len();
    v.extend(208u32.to_le_bytes());
    for x in [0., 0.5f64] {
        v.extend(4u32.to_le_bytes());
        v.extend(1u32.to_le_bytes());
        v.extend([0; 24]);
        v.extend([x, 0., x + 0.2, 0., x, 0.3, x, 0.].into_iter().flat_map(f64::to_le_bytes));
        v.extend(0u32.to_le_bytes());
        v.extend(4u32.to_le_bytes());
    }
    let (_, _, fill, partial) = pattern(Data(&v)).unwrap();
    let tile = fill.tile.unwrap();
    assert!(partial);
    assert_eq!(tile.segments.len(), 6);
    assert_eq!(tile.segments[0], [P2(0., 0.), P2(200., 0.)]);
    assert_eq!(tile.segments[3][0], P2(500., 0.));
    v[size] -= 1;
    assert!(pattern(Data(&v)).is_err());
}

// Never derive a filesystem path from a name embedded in a PLN. Local
// companion archives win. A machine with no vendor installation can use
// exactly the same LCFs next to the file or in its Libraries directory.
fn library_sources(source: &Path) -> (Vec<std::path::PathBuf>, bool) {
    use std::path::PathBuf;
    fn collect(dir: &Path, depth: u8, files: &mut Vec<PathBuf>, budget: &mut usize) -> bool {
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(error) => return error.kind() == std::io::ErrorKind::NotFound,
        };
        let mut complete = true;
        let mut children = Vec::new();
        for entry in entries {
            if *budget == 0 || files.len() >= 128 {
                return false;
            }
            let Ok(entry) = entry else {
                complete = false;
                continue;
            };
            *budget -= 1;
            let Ok(t) = entry.file_type() else {
                complete = false;
                continue;
            };
            let path = entry.path();
            if t.is_file() && path.extension().is_some_and(|s| s.eq_ignore_ascii_case("lcf") || s.eq_ignore_ascii_case("libpack")) {
                files.push(path);
            } else if depth > 0 && t.is_dir() {
                children.push(path);
            }
        }
        children.sort();
        for child in children {
            if *budget == 0 || files.len() >= 128 {
                return false;
            }
            complete &= collect(&child, depth - 1, files, budget);
        }
        complete
    }
    let mut files = Vec::new();
    let mut complete = true;
    if let Some(parent) = source.parent() {
        complete &= collect(parent, 0, &mut files, &mut 4096);
        complete &= collect(&parent.join("Libraries"), 2, &mut files, &mut 8192);
        files.sort();
    }
    #[cfg(windows)]
    if let Some(root) = std::env::var_os("ProgramFiles") {
        let graphisoft = PathBuf::from(root).join("Graphisoft");
        for version in ["Archicad 27", "Archicad 30"] {
            let start = files.len();
            complete &= collect(&graphisoft.join(version), 3, &mut files, &mut 32768);
            files[start..].sort();
        }
    }
    (files, complete)
}

use openarchistudio_core::texture::{Kind, Texture, TileReference};
pub(super) type SurfacePictures = BTreeMap<Id, (TileReference, Option<Texture>)>;

// GDL refers to pictures by their stem. A duplicate stem or a different
// image type must also shadow an image of the same name on this computer.
#[derive(Default)]
struct LibraryPictures<'a> {
    names: BTreeMap<String, Option<&'a [u8]>>,
}

impl<'a> LibraryPictures<'a> {
    fn add(&mut self, name: &str, ext: &str, bytes: &'a [u8]) {
        let valid = ((ext.eq_ignore_ascii_case("jpg") || ext.eq_ignore_ascii_case("jpeg")) && bytes.starts_with(b"\xff\xd8\xff"))
            || (ext.eq_ignore_ascii_case("png") && bytes.starts_with(b"\x89PNG\r\n\x1a\n"));
        self.names.entry(name.to_lowercase()).and_modify(|value| *value = None).or_insert(valid.then_some(bytes));
    }

    fn tiles(
        &self,
        placed: &openarchistudio_core::engine::PlacedParts,
        artwork: &mut object_tiles::Pictures,
        embedded_complete: bool,
        external_complete: bool,
    ) -> object_tiles::Pictures {
        let mut tiles = object_tiles::Pictures::new();
        let mut left = 16usize << 20;
        // Share the library reader's picture budget. Select only those
        // textures that the converted parts actually reference.
        #[cfg(feature = "archicad")]
        if embedded_complete && !self.names.is_empty() {
            let wanted = openarchistudio_objects::tile_names(placed.values().flatten().map(|(row, _)| row));
            if wanted.len() <= 64 {
                for name in wanted {
                    if let Some(Some(bytes)) = self.names.get(&name)
                        && let Some(next) = left.checked_sub(bytes.len())
                    {
                        tiles.insert(name, bytes.to_vec());
                        left = next;
                    }
                }
            }
        }
        #[cfg(not(feature = "archicad"))]
        let _ = placed;
        let extra: Vec<_> = artwork.keys().filter(|s| s.starts_with("\0tile:")).cloned().collect();
        for key in extra {
            if let Some(data) = artwork.remove(&key)
                && let Some(name) = key.strip_prefix("\0tile:")
                && (name.starts_with("\0gsm:") || (external_complete && embedded_complete))
                && !self.names.contains_key(name)
                && let Some(next) = left.checked_sub(data.len())
            {
                tiles.insert(name.to_owned(), data);
                left = next;
            }
        }
        tiles
    }
}

#[cfg(feature = "archicad")]
#[test]
fn archive_tiles_prefer_unique_project_pictures_and_keep_unrelated_external_ones() {
    let mut pictures = LibraryPictures::default();
    let jpeg = b"\xff\xd8\xff\xe0";
    pictures.add("Paper", "JPEG", jpeg);
    pictures.add("Stone", "jpg", jpeg);
    pictures.add("STONE", "png", b"other");
    pictures.add("Unused", "jpg", jpeg);
    let row = json!({"surface_tiles":[{"tiles":[{"file":"paper"}, {"file":"stone"}, {"file":"wood"}]}]});
    let placed = BTreeMap::from([(("part".into(), "revision".into()), vec![(row, BTreeMap::new())])]);
    let mut artwork = BTreeMap::from([
        ("\0tile:paper".into(), vec![1]),
        ("\0tile:stone".into(), vec![2]),
        ("\0tile:wood".into(), vec![3]),
        ("fill".into(), vec![4]),
    ]);
    let tiles = pictures.tiles(&placed, &mut artwork, true, true);
    assert_eq!(tiles, BTreeMap::from([("paper".into(), jpeg.to_vec()), ("wood".into(), vec![3])]));
    assert_eq!(artwork, BTreeMap::from([("fill".into(), vec![4])]));
    assert_eq!(pictures.tiles(&placed, &mut artwork, true, false).len(), 1);
    assert!(pictures.tiles(&placed, &mut artwork, false, false).is_empty());
}

fn surface_picture(v: Data<'_>) -> Result<Option<TileReference>> {
    let at = 59 + 2 * v.int(55)? + 77;
    let n = v.int(at)?;
    if n == 0 {
        return Ok(None);
    }
    require(n <= 4096, "surface texture name")?;
    let pos = at + 8 + n * 2;
    // Unlike the fill definition the surface stores the rotation in degrees.
    let r = TileReference { name: v.text(at)?, size: [v.mm(pos)?, v.mm(pos + 8)?], angle: v.number(pos + 16)? };
    require(r.valid(), "invalid surface texture")?;
    Ok(Some(r))
}

impl Project<'_> {
    pub(super) fn fill_attributes(
        &mut self,
        source: &Path,
        parts: &[(Id, Id)],
    ) -> Result<(SurfacePictures, openarchistudio_core::engine::PlacedParts, object_tiles::Pictures)> {
        let mut tiles = object_tiles::Pictures::new();
        for &(id, why) in &self.db.archive_issues {
            self.report.partial(id, why);
        }
        let mut requests: BTreeMap<String, Vec<(Id, String)>> = BTreeMap::new();
        for &id in self.db.ids("fill-definition") {
            self.progress.check()?;
            match pattern(self.db.get(id)) {
                Ok((key, mut name, p, approximate)) => {
                    let m = self.session.model_mut();
                    if m.fill_patterns.contains_key(&name) {
                        let base = name;
                        name = format!("{base} · {key}");
                        let mut n = 1;
                        while m.fill_patterns.contains_key(&name) {
                            n += 1;
                            name = format!("{base} · {key} ({n})");
                        }
                    }
                    require(self.fill_names.insert(key, name.clone()).is_none(), "duplicate fill index")?;
                    if let Some(Paint::Image { source, .. }) = &p.paint {
                        requests.entry(source.to_lowercase()).or_default().push((id, name.clone()));
                    }
                    if p.bitmap.is_some() {
                        self.report.partial(id, "fill has no physical scale, retained editable bitmap and printed ink fraction");
                    } else if approximate {
                        self.report.partial(id, "symbol arcs segmented or polygon outlined");
                    }
                    m.fill_patterns.insert(name, p);
                }
                Err(reason) => self.report.skip("fill definition", id, &reason),
            }
            self.progress.step(1);
        }
        let mut surfaces = SurfacePictures::new();
        let mut linked: BTreeMap<String, Vec<Id>> = BTreeMap::new();
        for &id in self.db.ids("surface") {
            self.progress.check()?;
            match surface_picture(self.db.get(id)) {
                Ok(Some(r)) => {
                    let key = r.name.to_lowercase();
                    requests.entry(key.clone()).or_default();
                    linked.entry(key).or_default().push(id);
                    surfaces.insert(id, (r, None));
                }
                Ok(None) => {}
                Err(why) => self.report.partial(id, &why),
            }
            self.progress.step(1);
        }
        let mut placed = openarchistudio_core::engine::PlacedParts::new();
        let mut tables = openarchistudio_core::engine::PlacedTables::new();
        let db = self.db;
        let skylights = if earlier::Layout::read(db).is_none() { db.ids("skylight") } else { &[] };
        let total = parts.len() + skylights.len() + db.ids("door").len() + db.ids("window").len();
        self.progress.phase(ui_msg!("Reading object parameters"), total as u64, 10, 11);
        let (mut options, mut globals) = library::model_globals(db, self.progress, |id, issue| self.report.partial(id, issue))?;
        let need_panels = !globals.is_empty();
        let mut wanted = |id: Id, part: Id, wall: Value| {
            if let Some(key) = library::revision(db, db.get(id), db.get(part))
                && let Some(table) = Params::table(db, part)
            {
                tables.entry(key).or_default().insert(id, (table.to_vec(), wall));
            }
        };
        for &(id, part) in parts {
            self.progress.check()?;
            wanted(id, part, Value::Null);
            self.progress.step(1);
        }
        {
            for &id in skylights {
                self.progress.check()?;
                if let Ok(part) = db.link(db.get(id), "part") {
                    wanted(id, part, Value::Null);
                }
                self.progress.step(1);
            }
            let mut hosts = library::HostIndex::read(db, &|| self.progress.cancelled())?;
            for kind in ["door", "window"] {
                for &id in db.ids(kind) {
                    self.progress.check()?;
                    if let Ok(part) = db.link(db.get(id), "part") {
                        wanted(id, part, hosts.placed(db, id, part, kind));
                    }
                    self.progress.step(1);
                }
            }
        }
        if !requests.is_empty() || !tables.is_empty() || need_panels {
            let mut local = BTreeMap::new();
            let mut pictures = LibraryPictures::default();
            let mut embedded_complete = true;
            let mut parts = Vec::new();
            self.progress.phase(ui_msg!("Reading embedded library files"), db.ids("library-entry").len() as u64, 11, 12);
            for &id in self.db.ids("library-entry") {
                self.progress.check()?;
                match embedded::file(self.db.get(id)) {
                    Ok(Some((leaf, payload))) => {
                        if let Some((name, ext)) = leaf.rsplit_once('.')
                            && matches!(ext.to_ascii_lowercase().as_str(), "tif" | "tiff" | "jpg" | "jpeg" | "png" | "bmp")
                        {
                            pictures.add(name, ext, payload);
                            if !ext.eq_ignore_ascii_case("bmp") && requests.contains_key(&name.to_lowercase()) {
                                local.entry(name.to_lowercase()).or_insert(payload);
                            }
                        } else if (!tables.is_empty() || need_panels)
                            && leaf.rsplit_once('.').is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("gsm"))
                        {
                            // Include unplaced macros: an exact revision can refer to them by GUID.
                            parts.push((id, leaf, payload));
                        }
                    }
                    Ok(None) => {}
                    Err(why) => {
                        embedded_complete = false;
                        self.report.partial(id, &why);
                    }
                }
                self.progress.step(1);
            }
            let missing: std::collections::BTreeSet<_> = requests.keys().filter(|s| !local.contains_key(*s)).cloned().collect();
            let bytes = if let Some(read) = self.session.library_reader.filter(|_| !missing.is_empty() || !tables.is_empty() || need_panels)
            {
                let progress = self.progress;
                progress.phase(ui_msg!("Reading libraries"), 0, 12, 13);
                let (libraries, complete) = library_sources(source);
                let watch = openarchistudio_oas::LibraryWatch {
                    cancelled: &|| progress.cancelled(),
                    converting: &|done, total, steps| {
                        if done == 0 && steps == 0 {
                            progress.phase(ui_msg!("Converting library objects"), total as u64, 13, 71);
                        }
                        progress.report(done as u64, ui_msg!("Calculation steps: {}"), steps as u64);
                    },
                };
                let (mut artwork, converted) =
                    read(&libraries, &missing, &tables, &mut globals, &parts, &mut |id, issue| self.report.partial(id, issue), watch)?;
                placed = converted;
                #[cfg(feature = "archicad")]
                for (key, rows) in &mut placed {
                    self.progress.check()?;
                    if let Some(instances) = tables.get(key)
                        && let Some(joined) =
                            openarchistudio_objects::join_reveals(rows, |id| instances.get(&id)?.1["reveal_side"].as_bool())
                        && library_objects::accepts_definition(&joined.0["definition"], false)
                    {
                        *rows = vec![joined];
                    }
                }
                tiles = pictures.tiles(&placed, &mut artwork, embedded_complete, complete);
                artwork
            } else {
                BTreeMap::new()
            };
            self.progress.phase(ui_msg!("Loading textures"), requests.len() as u64, 71, 72);
            // Share the decode budget between unique tiles, reserving room
            // for the project artwork and avoiding a cutoff by name order.
            let side = (64 * 1024 * 1024 / (bytes.len() + local.len()).max(1)).isqrt().min(openarchistudio_core::texture::MAX_SIDE);
            for (resource, patterns) in requests {
                self.progress.check()?;
                let m = self.session.model_mut();
                let picture = local
                    .remove(&resource)
                    .or_else(|| bytes.get(&resource).map(Vec::as_slice))
                    .filter(|_| m.images.len() < openarchistudio_core::texture::MAX_IMAGES && side > 0)
                    .and_then(|b| embedded::picture(&resource, b, side).ok())
                    .map(|pic| {
                        let key = pic.id();
                        m.images.entry(key.clone()).or_insert(pic);
                        key
                    });
                for id in linked.remove(&resource).into_iter().flatten() {
                    let Some((r, slot)) = surfaces.get_mut(&id) else { continue };
                    if let Some(image) = &picture {
                        *slot = Some(Texture {
                            kind: Kind::Image,
                            size: r.size,
                            angle: r.angle,
                            offset: [0.; 2],
                            image: image.clone(),
                            use_alpha: false,
                        });
                    } else {
                        self.report.partial(id, "surface retains dimensions and name without its library picture");
                    }
                }
                for (id, name) in patterns {
                    if let Some(Paint::Image { picture: slot, .. }) = m.fill_patterns.get_mut(&name).and_then(|p| p.paint.as_mut()) {
                        *slot = picture.clone();
                    }
                    if picture.is_none() {
                        self.report.partial(id, "image fill retained without its library picture");
                    }
                }
                self.progress.step(1);
            }
        }
        for panel in globals {
            let set = options.sets.get_mut(&native_guid(panel.id)).ok_or("missing model options set")?;
            set.libraries.push(panel.library);
        }
        self.session.model_mut().model_options = options;
        Ok((surfaces, placed, tiles))
    }
}

#[derive(Default)]
pub(super) struct Ink {
    pub(super) seen: HashSet<Id>,
    patterns: HashMap<usize, [u8; 8]>,
    hatch: HashMap<usize, openarchistudio_core::fills::HatchLine>,
    colors: HashMap<usize, [u8; 3]>,
}
fn pens(v: Data<'_>) -> Result<(u32, openarchistudio_core::pen_sets::Set)> {
    let name = v.text(55)?;
    let off = 96 + 2 * v.int(55)?;
    let key = v.int(off - 35)? as u32;
    require(
        key > 0 && !name.trim().is_empty() && name.chars().count() <= openarchistudio_core::model::MAX_TEXT && v.int(off)? == 255,
        "pen set header",
    )?;
    let mut at = off + 12;
    let mut list = Vec::with_capacity(255);
    for n in 1..=255 {
        let q = at + 4 + 2 * v.int(at)?;
        let channel = |i| v.short(q + i).map(|x| ((x + 128) / 257) as u8);
        let mm = v.number(q + 16)?;
        let description = v.text(q + 36)?;
        require(
            v.int(q)? == n && (0.0..=100.0).contains(&mm) && description.chars().count() <= openarchistudio_core::model::MAX_TEXT,
            "pen value",
        )?;
        list.push(openarchistudio_core::pen_sets::Entry { mm, description, rgb: [channel(24)?, channel(26)?, channel(28)?] });
        at = q + 48 + 2 * v.int(q + 36)?;
    }
    Ok((key, openarchistudio_core::pen_sets::Set { name, pens: list }))
}

impl Project<'_> {
    pub(super) fn palettes(&mut self) -> Result<()> {
        let db = self.db;
        let wide = earlier::Layout::read(db) == Some(earlier::Layout::Wide);
        let m = self.session.model_mut();
        let book = &mut m.pen_sets;
        let mut names = HashMap::new();
        for &id in db.ids("pen-set") {
            self.progress.check()?;
            match pens(db.get(id)) {
                Ok((key, set)) if !book.sets.contains_key(&key) && !names.contains_key(&set.name.trim().to_lowercase()) => {
                    names.insert(set.name.trim().to_lowercase(), key);
                    book.sets.insert(key, Arc::new(set));
                }
                Ok(_) => self.report.skip("pen set", id, "duplicate name or key"),
                Err(e) => self.report.skip("pen set", id, &e),
            }
        }
        let mut use_count = BTreeMap::<u32, usize>::new();
        for v in &m.browser.sources {
            if let Some(&key) = names.get(&v.pens.trim().to_lowercase()) {
                *use_count.entry(key).or_default() += 1;
                if m.elements.get(v.id).is_some() {
                    book.assigned.insert(v.id, key);
                }
            }
        }
        if let Some((key, _)) = use_count.into_iter().max_by_key(|(_, n)| *n) {
            book.model = key;
            book.layout = key;
            if let Some(&id) = db.ids("pen-set").iter().find(|&&id| db.get(id).text(55).ok().is_some_and(|s| s == book.sets[&key].name)) {
                self.report.partial(id, "default model and layout pen set inferred from views");
            }
        }
        for role in ["wall", "column", "floor"] {
            for &id in db.ids(role) {
                let guid = native_guid(id);
                if m.elements.get(guid).is_none() {
                    continue;
                }
                let v = db.get(id);
                // AC27 stores a separate contour for the uncut portion.
                // The column pair follows the profile axes in reverse order.
                let (cut, projection) = match role {
                    "wall" => {
                        let at = if wide { wall_start(earlier::Layout::wide_wall(v)?)? + 14 } else { wall_start(v)? };
                        (at + 107, Some(at + 115))
                    }
                    "column" if v.short(785) == Ok(1) && v.short(795) == Ok(1) => (793, Some(783)),
                    "column" => continue,
                    _ => {
                        // The slab's projected edge precedes the cut pen.
                        // The cover-fill contour follows the polygon and
                        // is only used for the plan representation.
                        let at = if wide { 187 + 2 * v.int(124)? } else { 177 + 2 * v.int(110)? };
                        (at, Some(at - 8))
                    }
                };
                let pen = |at| v.short(at).ok().and_then(|n| u8::try_from(n).ok()).filter(|n| *n != 0);
                if let Some(n) = pen(cut) {
                    book.numbers.insert(guid, n);
                }
                if let Some(n) = projection.and_then(pen) {
                    book.projected.insert(guid, n);
                }
            }
        }
        Ok(())
    }
}
impl Ink {
    // A solid foreground or background fill follows its own indexed
    // pen in every drawing, independent of the contour and 3D surface.
    pub(super) fn slab_pen(&self, v: Data<'_>, at: usize) -> Result<Option<u8>> {
        let pattern = v.int(at + 6)?;
        let front = v.short(at + 2)?;
        let back = v.short(at + 10)?;
        let pen = match self.patterns.get(&pattern) {
            _ if front == back => front,
            Some(bits) if *bits == [255; 8] => front,
            Some(bits) if *bits == [0; 8] => back,
            _ => return Err("non-solid floor cover fill".into()),
        };
        Ok(u8::try_from(pen).ok().filter(|n| *n > 0))
    }
    pub(super) fn read(db: &Records, book: &openarchistudio_core::pen_sets::Book) -> Self {
        let mut ink = Self::default();
        for &id in db.ids("fill-definition") {
            let v = db.get(id);
            if let Ok(n) = v.int(55)
                && let (Ok(k), Ok(bits)) = (v.int(61 + 2 * n), v.bytes(94 + 2 * n, 8))
            {
                let mut pattern = [0; 8];
                pattern.copy_from_slice(bits);
                ink.patterns.insert(k, pattern);
                let at = 94 + 2 * n;
                if let (Ok(step), Ok(angle)) = (v.mm(at + 8), v.number(at + 24))
                    && (openarchistudio_core::fills::MIN_SPACING..=openarchistudio_core::fills::MAX_SPACING).contains(&step)
                {
                    ink.hatch.insert(k, openarchistudio_core::fills::HatchLine::simple(angle.to_degrees().rem_euclid(360.), step));
                }
            }
        }
        if let Some(set) = book.sets.get(&book.layout).or_else(|| book.sets.values().next()) {
            for (i, p) in set.pens.iter().enumerate() {
                ink.colors.insert(i + 1, p.rgb);
            }
        }
        ink
    }
}
struct Area {
    pattern: usize,
    bits: [u8; 8],
    background: Option<u8>,
    foreground: Option<u8>,
    outline_style: usize,
    pen: Option<u8>,
    color: [u8; 3],
    rings: Vec<Vec<P2>>,
    edges: Vec<SketchLine>,
    solid: bool,
    masking: bool,
    curved: bool,
    outline: Option<u8>,
}
struct FillLayout {
    start: usize,
    n: usize,
    curves: usize,
    loops: usize,
    ends: usize,
    style: usize,
}

fn fill_layout(v: Data<'_>) -> Result<FillLayout> {
    // The sized revision has a longer directory but a shorter block
    // between the ring indices and the pens. The vertices are unchanged.
    let (shift, gap) = match (v.byte(39)?, v.short(47)?) {
        (15, 1) if v.short(51)? == 4 => (earlier::Layout::graphic_offset(v, 53)?, 114),
        (16, 4) => (earlier::Layout::graphic_offset(v, 49)?, 142),
        _ => (0, 142),
    };
    // Extra UTF-16 code units in a custom element ID shift the geometry.
    let start = shift + 245 + 2 * v.int(shift + 106)?;
    let (n, curves, loops) = (v.int(start - 28)?, v.int(start - 24)?, v.int(start - 20)?);
    require((3..=100_000).contains(&n) && curves <= n && loops > 0 && loops <= n / 3, "paper fill counts")?;
    let ends = start + 16 * n + if curves == 0 { 0 } else { 16 * (curves + 1) };
    let style = ends + gap + 8 * n + 16 * loops;
    Ok(FillLayout { start, n, curves, loops, ends, style })
}

pub(super) fn label_origin(v: Data<'_>) -> Result<P2> {
    let FillLayout { style, .. } = fill_layout(v)?;
    let links = style + 54;
    require(v.short(47)? == 130 && links + 4 + v.int(links)? == v.0.len(), "fill label layout")?;
    let [x, y] = v.point(style + 18)?;
    Ok(P2(x, y))
}

fn area(v: Data<'_>, ink: &Ink) -> Result<Area> {
    let FillLayout { start, n, curves, loops, ends, style } = fill_layout(v)?;
    let arc = start + 16 * n + 16;
    let pattern = v.int(style - 4)?;
    let bits = ink.patterns.get(&pattern).ok_or("fill definition")?;
    let front = v.short(style)?;
    let back = v.short(style + 4)?;
    let index = if *bits == [0; 8] { back } else { front };
    // API_PrimHatchBorder uses 1008 for direct RGB. The foreground
    // triplet precedes the contour pen. It must not be remapped by
    // a sheet's pen set or narrowed to an unrelated palette entry.
    let (pen, color) = if index == 1008 && *bits != [0; 8] {
        let rgb = v.bytes(style - 21, 3)?;
        (None, [rgb[0], rgb[1], rgb[2]])
    } else {
        (Some(u8::try_from(index).map_err(|_| "fill pen")?), *ink.colors.get(&index).ok_or("fill pen")?)
    };
    let mut sweeps = HashMap::new();
    for i in 0..curves {
        let p = arc + 16 * i;
        let j = v.int(p)?;
        require(j > 0 && j < n && v.int(p + 4)? == j + 1, "fill arc indices")?;
        sweeps.insert(j, v.number(p + 8)?.to_degrees());
    }
    // Disabling the contour retains its previous pen and line type in
    // the record. Only a visible boundary should create a stroked edge.
    let outline = if v.byte(style + 17)? != 0 { u8::try_from(v.short(style - 18)?).ok().filter(|n| *n > 0) } else { None };
    let mut area = Area {
        pattern,
        bits: *bits,
        foreground: u8::try_from(front).ok().filter(|n| *n > 0),
        background: u8::try_from(back).ok().filter(|n| *n > 0),
        outline_style: v.int(style - 12)?,
        outline,
        pen,
        rings: Vec::new(),
        edges: Vec::new(),
        color,
        solid: *bits == [255; 8] || *bits == [0; 8],
        masking: back == u16::MAX as usize,
        curved: curves > 0,
    };
    let mut first = 0;
    for i in 0..loops {
        let end = v.int(ends + 4 + 4 * i)?;
        require(end >= first + 3 && end <= n, "fill loop")?;
        let mut ring = Vec::with_capacity(end - first);
        for j in first..end {
            let [x, y] = v.point(start + j * 16)?;
            ring.push(P2(x, y));
        }
        require(ring.first() == ring.last(), "open paper fill")?;
        for (k, pts) in ring.windows(2).enumerate() {
            let angle = sweeps.remove(&(first + k + 1)).unwrap_or(0.);
            area.edges.push(Curve::arc(pts[0], pts[1], angle).into());
        }
        ring.pop();
        area.rings.push(ring);
        first = end;
    }
    require(first == n && sweeps.is_empty(), "unused paper fill vertices")?;
    Ok(area)
}

#[test]
fn wide_fill_keeps_ring_coordinates_separate_from_the_shorter_style_block() {
    for (revision, at, start, gap) in [(15, 53, 265, 114), (16, 49, 261, 142)] {
        let mut bytes = vec![0; 680];
        bytes[39] = revision;
        bytes[47] = 1;
        bytes[at - 2] = 4;
        bytes[at] = 130;
        bytes[at + 2] = 3;
        bytes[at + 22] = 7;
        bytes[start - 141] = 1;
        bytes[start - 28] = 5;
        bytes[start - 20] = 1;
        let fill = fill_layout(Data(&bytes)).unwrap();
        assert_eq!(fill.start, start);
        assert_eq!(fill.style, start + 5 * 24 + gap + 16);
        bytes[at + 22] = 0;
        assert!(fill_layout(Data(&bytes)).is_err());
    }
}

#[test]
fn label_origin_follows_the_custom_fill_id_and_boundaries() {
    for units in [0, 3, 10] {
        let start = 245 + 2 * units;
        let style = start + 16 * 4 + 142 + 8 * 4 + 16;
        let mut bytes = vec![0; style + 54 + 4 + 69];
        bytes[47] = 130;
        bytes[106] = units as u8;
        bytes[start - 28] = 4;
        bytes[start - 20] = 1;
        bytes[style + 18..style + 26].copy_from_slice(&1.25_f64.to_le_bytes());
        bytes[style + 26..style + 34].copy_from_slice(&(-2.5_f64).to_le_bytes());
        bytes[style + 54] = 69;
        assert_eq!(label_origin(Data(&bytes)).unwrap(), P2(1250., -2500.));
        bytes[start - 28] = 0;
        assert!(label_origin(Data(&bytes)).is_err());
    }
}

#[test]
fn direct_hatch_rgb_is_not_a_palette_index_and_keeps_the_contour_pen() {
    let start = 245;
    let end = start + 4 * 16;
    let style = end + 142 + 4 * 8 + 16;
    let mut bytes = vec![0; style + 18];
    bytes[start - 28] = 4;
    bytes[start - 20] = 1;
    bytes[start + 16..start + 24].copy_from_slice(&2f64.to_le_bytes());
    bytes[start + 40..start + 48].copy_from_slice(&3f64.to_le_bytes());
    bytes[end + 4] = 4;
    bytes[style - 21..style - 18].copy_from_slice(&[65, 107, 213]);
    bytes[style - 18] = 12;
    bytes[style - 4] = 5;
    bytes[style..style + 2].copy_from_slice(&1008u16.to_le_bytes());
    bytes[style + 17] = 1;
    let mut ink = Ink::default();
    ink.patterns.insert(5, [255; 8]);
    ink.colors.insert(9, [1, 2, 3]);
    let direct = area(Data(&bytes), &ink).unwrap();
    assert_eq!(direct.color, [65, 107, 213]);
    assert_eq!((direct.foreground, direct.pen, direct.outline), (None, None, Some(12)));
    assert!(!direct.masking);
    bytes[style..style + 2].copy_from_slice(&9u16.to_le_bytes());
    bytes[style + 4..style + 6].copy_from_slice(&u16::MAX.to_le_bytes());
    let indexed = area(Data(&bytes), &ink).unwrap();
    assert_eq!(indexed.color, [1, 2, 3]);
    assert_eq!((indexed.foreground, indexed.pen, indexed.background), (Some(9), Some(9), None));
    assert!(indexed.masking);
    bytes[style..style + 2].copy_from_slice(&1007u16.to_le_bytes());
    assert!(area(Data(&bytes), &ink).is_err());
}
impl Project<'_> {
    pub(super) fn paper_fills(&mut self, owner: Id, ink: &mut Ink, symbols: Option<&mut Vec<Value>>) -> Result<()> {
        self.fills_on(owner, native_guid(owner), ink, symbols)
    }

    pub(super) fn fills_on(
        &mut self,
        owner: Id,
        target: openarchistudio_core::ids::Guid,
        ink: &mut Ink,
        mut symbols: Option<&mut Vec<Value>>,
    ) -> Result<()> {
        for id in self.db.many(self.db.get(owner), "hatch") {
            ink.seen.insert(id);
            self.progress.check()?;
            let result = (|| -> Result<()> {
                let a = area(self.db.get(id), ink)?;
                if let Some(symbols) = symbols.as_deref_mut() {
                    require(
                        !a.curved
                            && a.rings.len() <= openarchistudio_core::object::annotation::MAX_RINGS
                            && a.rings.iter().map(Vec::len).sum::<usize>() <= openarchistudio_core::object::annotation::MAX_FILL_POINTS
                            && a.rings.iter().all(|r| (3..=openarchistudio_core::object::forms::MAX_RING).contains(&r.len())),
                        "unsupported master fill outline",
                    )?;
                    symbols.push(json!({"fill":{"rings":a.rings,"type":openarchistudio_core::fills::SOLID_BLACK},"color":a.color,"guid":native_guid(id)}));
                    if let Some(pen) = a.pen {
                        self.session.model_mut().pen_sets.numbers.insert(native_guid(id), pen);
                    }
                } else {
                    let m = self.session.model_mut();
                    let mut name = format!("Fill {} #{:02x}{:02x}{:02x}", a.pattern, a.color[0], a.color[1], a.color[2]);
                    let mut base = openarchistudio_core::fills::default_region_type(&m.region_types, m.language)
                        .and_then(|k| m.region_types.get(k))
                        .ok_or("solid region type")?
                        .clone();
                    let fill = self.fill_names.get(&a.pattern);
                    if let Some(key) = fill {
                        name = match a.foreground.or(a.pen) {
                            Some(index) => format!("{key} · {index}"),
                            None => format!("{key} · #{:02x}{:02x}{:02x}", a.color[0], a.color[1], a.color[2]),
                        };
                        base.foreground = Some(key.clone());
                    } else if !a.solid {
                        let key = format!("Fill {}", a.pattern);
                        m.fill_patterns.entry(key.clone()).or_insert_with(|| match ink.hatch.get(&a.pattern) {
                            Some(line) => FillPattern { lines: vec![line.clone()], ..Default::default() },
                            None => FillPattern { bitmap: Some(a.bits), ..Default::default() },
                        });
                        base.foreground = Some(key);
                    }
                    if a.masking {
                        name.push_str(" · -1");
                        base.masking = true;
                    }
                    m.region_types
                        .entry(name.clone())
                        .or_insert(openarchistudio_core::fills::FilledRegionType { foreground_color: a.color, ..base });
                    let view = m.elements.id(target).ok_or("missing drawing plane")?;
                    let border = a.outline;
                    let style = border.and_then(|_| {
                        self.line_types
                            .get(&a.outline_style)
                            .or_else(|| openarchistudio_core::lines::default_style(&m.line_styles, m.language))
                    });
                    let args = json!({"view":view,"type":name,"sketch":a.edges,"line_style":style,
                        "foreground_pen":a.foreground,"background_pen":a.background,"border_pen":border,"overlay":true});
                    let reply = construct(&mut self.session, "filled_region", &args)?;
                    identify(&mut self.session, &reply, id)?;
                    if let Some(mark) = super::marks::element_id(self.db.get(id), 106) {
                        if !mark.is_empty() {
                            let params = self
                                .session
                                .model_mut()
                                .elements
                                .get_mut(native_guid(id))
                                .and_then(|e| e.params_mut())
                                .ok_or("missing filled region")?;
                            params.insert(super::marks::ELEMENT_ID.into(), mark.into());
                        }
                    } else {
                        self.report.partial(id, "unreadable element ID");
                    }
                }
                self.report.partial(
                    id,
                    if a.solid {
                        "fill boundary requires visual verification"
                    } else if symbols.is_some() {
                        "master pattern approximated as a solid"
                    } else {
                        "vector hatch requires visual verification"
                    },
                );
                Ok(())
            })();
            if let Err(e) = result {
                self.report.skip("paper fill", id, &e);
            }
        }
        Ok(())
    }
}
