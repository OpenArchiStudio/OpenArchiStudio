//! Experimental, read-only import of Archicad projects and archives.
//! The decoder only produces data. Commands are chosen here and executed on a
//! private session, never parsed from file text or run against the live model.
mod content;
mod earlier;
mod embedded;
mod hatch;
mod layers;
mod library;
mod library_objects;
mod lighting;
mod line_types;
mod marks;
mod object_definitions;
mod object_tiles;
pub use library::source_report;
mod catalogues;
mod categories;
mod classifications;
mod columns;
mod curtain_walls;
mod navigator;
mod objects;
mod openings;
mod overrides;
mod paper;
mod properties;
mod publishers;
mod railing;
mod report_fields;
mod resources;
mod rof;
mod roofs;
mod schedules;
mod selection_groups;
mod shells;
mod skylights;
mod solids;
mod source_parameters;
mod stair_components;
mod stored;
mod views;
mod wall_cuts;
mod wall_data;
mod wall_sections;

use object_definitions::{ObjectDefinitions, Params};
use openarchistudio_core::{
    engine::{Imported, Session},
    files::is_archicad_project,
    model::{Model, Reflectance},
    progress::Progress,
};
use openarchistudio_i18n::ui_msg;
use rof::{Data, Id, Records};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use wall_data::wall_start;

type Result<T> = std::result::Result<T, String>;

/// Hands `session` what reads Archicad's files: a project (`open`, Import PLN) and library parts, on their own or those a
/// project places. The core knows neither.
pub fn attach(session: &mut Session) {
    session.project_reader = Some(read);
    session.object_reader = Some(|paths, settings, cancelled| {
        #[cfg(feature = "archicad")]
        let reader = object_tiles::read_sources;
        #[cfg(not(feature = "archicad"))]
        let reader = openarchistudio_objects::read_sources;
        source_report(reader, paths, settings, cancelled)
    });
    session.object_stream = Some(openarchistudio_core::engine::ObjectStream {
        #[cfg(feature = "archicad")]
        visit: object_tiles::visit_sources,
        #[cfg(not(feature = "archicad"))]
        visit: openarchistudio_objects::visit_sources,
        preview_bytes: openarchistudio_objects::package_preview_bytes,
    });
    #[cfg(feature = "archicad")]
    {
        session.library_reader = Some(openarchistudio_objects::library_assets);
        session.object_sources = Some(openarchistudio_objects::discover);
    }
}

fn require(ok: bool, what: &str) -> Result<()> {
    if ok { Ok(()) } else { Err(format!("PLN: {what}")) }
}
fn round(x: f64) -> f64 {
    (x * 1e5).round_ties_even() / 1e5
}

/// Match the physical eave loop to the bearing polygon by direction
/// and signed distance. Its first vertex need not be the same.
fn eave_loop(v: Data<'_>, at: usize, pivots: &[[f64; 2]], offsets: &[f64]) -> Result<Vec<[f64; 2]>> {
    use openarchistudio_core::geom::{self, P2};

    let n = pivots.len();
    require(v.int(at)? == n + 1 && v.int(at + 8)? == 1, "roof eave contour")?;
    let mut rim = (0..=n).map(|i| v.point::<2>(at + 28 + i * 16)).collect::<Result<Vec<_>>>()?;
    require(rim.pop() == rim.first().copied(), "open eave contour")?;
    let point = |[x, y]: [f64; 2]| P2(x, y);
    let pivot: Vec<_> = pivots.iter().copied().map(point).collect();
    let side = geom::area(&pivot).signum();
    let outer: Vec<_> = rim.iter().copied().map(point).collect();
    if side != geom::area(&outer).signum() {
        rim.reverse();
    }
    for _ in 0..n {
        let matches = geom::ring_edges(&pivot).zip(offsets).enumerate().all(|(i, ((a, b), d))| {
            let inward = (b - a).unit().perp() * side;
            *d >= 0. && [rim[i], rim[(i + 1) % n]].into_iter().all(|p| ((point(p) - a).dot(inward) + d).abs() <= 0.01)
        });
        if matches {
            return Ok(rim);
        }
        rim.rotate_left(1);
    }
    Err("eave and bearing lines do not agree".into())
}

fn records(source: &Path, progress: &Progress) -> Result<Records> {
    records_with_cancel(source, progress, &|| false)
}

fn records_with_cancel(source: &Path, progress: &Progress, cancelled: &dyn Fn() -> bool) -> Result<Records> {
    progress.check()?;
    progress.phase(ui_msg!("Reading the file"), 0, 0, 3);
    let input = std::fs::File::open(source).map_err(|e| e.to_string())?;
    rof::decode(input, progress, cancelled)
}

/// A project as the engine takes it (`openarchistudio_core::engine::ProjectReader`).
pub fn read(source: &Path, progress: Arc<Progress>, reader: Option<openarchistudio_core::engine::LibraryReader>) -> Result<Imported> {
    let db = records(source, &progress)?;
    let mut project = Project::new(&db, &progress)?;
    project.session.library_reader = reader;
    if let Some(name) = source.file_stem().and_then(|s| s.to_str()) {
        project.session.model_mut().name = name.to_owned();
    }
    project.build(source)?;
    progress.check()?;
    // Archicad opens on the ground storey, which is not the lowest of a project with foundations.
    let start = project.levels.get(&0).map(|level| native_guid(level.source));
    let model = project.session.model_mut();
    cut_below_next_storey(model);
    progress.check()?;
    progress.phase(ui_msg!("Checking the project"), model.elements.len() as u64, 97, 99);
    model.resolve();
    sync_attributes(model);
    model.check_with_progress(Some(&progress)).map_err(|e| format!("PLN: {e}"))?;
    progress.check()?;
    progress.phase(ui_msg!("Finalizing the project"), 0, 99, 99);
    let compatibility = project.report.report(&db, model);
    Ok(Imported {
        model: project.session.model,
        start,
        proxies: project.objects.proxies,
        skipped_drawings: project.skipped_drawings,
        skipped_elements: project.report.skipped.values().map(Vec::len).sum(),
        compatibility,
    })
}

// A library entry without a native identifier still needs the same GUID
// on repeated reads. Use the same namespace for early folder references,
// sketch lines and the final library pass. Explicit identities win.
fn sync_attributes(m: &mut Model) {
    let seed = m.uid;
    m.sync_library_with(&mut |_, kind, name| {
        let key = format!("{}/{name}", kind.map_or_else(|| "part".to_owned(), ToString::to_string));
        openarchistudio_core::ids::Guid::seeded(seed, openarchistudio_core::import::seed(key.as_bytes()))
    });
}

struct Wall {
    offsets: HashMap<Id, f64>,
    id: Value,
    level: i32,
    length: f64,
    reversed: bool,
    base_offset: f64,
}
struct Level {
    source: Id,
    name: String,
    elevation: f64,
}
struct Project<'a> {
    db: &'a Records,
    progress: &'a Progress,
    session: Session,
    levels: BTreeMap<i32, Level>,
    databases: HashMap<Id, i32>,
    line_types: HashMap<usize, String>,
    fill_names: HashMap<usize, String>,
    building_names: HashMap<usize, String>,
    composites: wall_data::Composites,
    surfaces: HashMap<usize, String>,
    materials: HashMap<usize, usize>,
    /// The types made for what the file's elements are built of, by what tells them apart.
    types: HashMap<String, String>,
    walls: HashMap<Id, Wall>,
    floor_styles: HashMap<Id, (usize, usize)>,
    objects: ObjectDefinitions,
    library: library_objects::LibraryObjects,
    /// Additional native views for the parallel runs of a stepped section.
    section_steps: HashMap<openarchistudio_core::ids::Guid, Vec<openarchistudio_core::ids::Guid>>,
    skipped_drawings: usize,
    report: Compatibility,
}

// The ROF identifier uses Windows GUID field order. Assign it before a
// dependent element can hold a reference to the newly built host.
fn native_guid(id: Id) -> openarchistudio_core::ids::Guid {
    let mut b = id.to_be_bytes();
    b[..4].reverse();
    b[4..6].reverse();
    b[6..8].reverse();
    openarchistudio_core::ids::Guid::from_u128(u128::from_be_bytes(b))
}

fn identify(session: &mut Session, reply: &Value, id: Id) -> Result<()> {
    identify_checked(session, reply, id, |m, key| m.check_import_element(key))
}

fn identify_checked(session: &mut Session, reply: &Value, id: Id, check: impl FnOnce(&mut Model, u64) -> Result<()>) -> Result<()> {
    let key = reply["id"].as_u64().or_else(|| reply["ids"][0].as_u64()).ok_or("PLN: no created element")?;
    let elements = &mut session.model_mut().elements;
    let element = elements.get(key).cloned().ok_or("PLN: missing created element")?;
    let result = elements.insert_as(key, native_guid(id), element).and_then(|()| check(session.model_mut(), key));
    if result.is_err() {
        session.model_mut().elements.remove(key);
    }
    result
}

// Only for the private session discarded on failure. The enclosing open
// command commits a single checked model. Thousands of undo snapshots and
// whole-model validations here would make loading a project quadratic.
fn construct(s: &mut Session, name: &'static str, p: &Value) -> Result<Value> {
    require(
        matches!(
            name,
            "type"
                | "material"
                | "wall"
                | "stair"
                | "railing"
                | "floor"
                | "roof"
                | "shell"
                | "column"
                | "beam"
                | "paint"
                | "filled_region"
                | "object"
                | "window"
                | "door"
                | "component"
                | "sheet"
                | "master_layout"
                | "place"
                | "elevation"
                | "browser_folder"
                | "browser_organization"
        ),
        "unsupported construction",
    )?;
    if name == "floor" {
        return openarchistudio_core::commands::floor_with_vertices(s, p, true);
    }
    let command = openarchistudio_core::engine::find(name).ok_or("PLN: missing constructor")?;
    (command.run)(s, p)
}

#[derive(Default)]
struct Compatibility {
    missing_fonts: BTreeMap<String, String>,
    skipped: BTreeMap<String, Vec<String>>,
    partial: BTreeMap<String, Vec<String>>,
}

impl Compatibility {
    fn skip(&mut self, kind: &str, id: Id, why: &str) {
        self.skipped.entry(format!("{kind}: {why}")).or_default().push(native_guid(id).to_string());
    }
    fn partial(&mut self, id: Id, why: &str) {
        self.partial.entry(why.to_owned()).or_default().push(native_guid(id).to_string());
    }
    /// The report describes evidence in the native project, including after a save and reload.
    fn source_record(source: openarchistudio_core::model::DimensionWitnessSource) -> Option<Value> {
        use openarchistudio_core::model::{DimensionSourceOwner, DimensionWitnessSource};
        match source {
            DimensionWitnessSource::MissingElement { reference, recorded } => {
                let mut record = json!({"document_element":reference});
                if let Some(owner) = recorded {
                    let (kind, id) = match owner {
                        DimensionSourceOwner::Object(g) => ("object", g),
                        DimensionSourceOwner::Floor(g) => ("floor", g),
                    };
                    record["recorded_element"] = json!(id);
                    record["recorded_type"] = json!(kind);
                }
                Some(record)
            }
            DimensionWitnessSource::MissingVertex { element, vertex, reference } => {
                let mut record = json!({"element":element, "vertex":vertex});
                if let Some(g) = reference {
                    record["document_element"] = json!(g);
                }
                Some(record)
            }
            DimensionWitnessSource::Independent => None,
        }
    }

    /// Adjacent segments must agree on every part of a shared witness's source.
    fn dimensions(m: &Model) -> Value {
        use openarchistudio_core::model::{DimensionWitnessSource, Element, WitnessAttachment};
        let mut witnesses = BTreeMap::new();
        let mut missing = BTreeMap::new();
        let mut segments = 0;
        let mut detached = 0;
        let mut retained = 0;
        for (_, e) in m.elements.iter() {
            let Element::Dimension3D(d) = e else { continue };
            let Some(chain) = d.chain.as_deref() else { continue };
            segments += 1;
            detached += usize::from(chain.detached);
            retained += usize::from(!chain.detached && chain.saved_span().is_some());
            for ((&key, a), source) in chain.witnesses.iter().zip(&chain.anchors).zip(chain.witness_sources) {
                let link = match a {
                    None => match source {
                        Some(DimensionWitnessSource::Independent) => "fixed_point",
                        Some(DimensionWitnessSource::MissingElement { .. }) => "missing_source_element",
                        Some(DimensionWitnessSource::MissingVertex { .. }) => "missing_slab_vertex",
                        None => "unresolved",
                    },
                    Some(a) => match a.attachment {
                        Some(WitnessAttachment::SlabMidpoint { .. }) => "slab_midpoint",
                        Some(WitnessAttachment::WallEnd { .. }) => "wall_end",
                        Some(WitnessAttachment::WallVertex { .. }) => "wall_vertex",
                        Some(WitnessAttachment::Reference { .. }) => "reference_point",
                        Some(WitnessAttachment::Drawing { .. }) => "drawing_curve",
                        Some(WitnessAttachment::Boundary { .. }) => "sketch_vertex",
                        Some(WitnessAttachment::Object { .. }) => "object_axes",
                        None => "host_bounds",
                    },
                };
                // Neighbouring spans may name different hosts or corners
                // even though both picks have the same kind.
                let evidence = (link, source, a.as_ref());
                let previous = witnesses.entry(key).or_insert(evidence);
                if *previous != evidence {
                    *previous = ("unresolved", None, None);
                    missing.remove(&key);
                } else if let Some(record) = source.and_then(Self::source_record) {
                    missing.insert(key, json!({"reason":link, "view":d.view, "chain":chain.source, "source":record}));
                }
            }
        }
        let mut links = BTreeMap::<_, usize>::new();
        for (kind, _, _) in witnesses.into_values() {
            *links.entry(kind).or_default() += 1;
        }
        json!({"segments":segments,"detached_segments":detached,"retained_segments":retained,"witnesses":links,"missing":missing})
    }

    fn report(&self, db: &Records, m: &Model) -> Value {
        let mut classes = BTreeMap::new();
        for (&class, &count) in &db.classes {
            classes.insert(native_guid(class).to_string(), json!({"records":count, "role":rof::role(class)}));
        }
        json!({"records":db.classes.values().sum::<usize>(), "classes":classes,
            "dimensions": Self::dimensions(m),
            "unmapped_view_settings": library::unmapped_view_settings(db, &m.model_options),
            "skipped":self.skipped,"partial":self.partial,"missing_fonts":self.missing_fonts,
            "unresolved": ["library scripts and dependencies", "view settings and layers", "dimensions and annotations", "layout graphics and external files"]})
    }
}

// AC27 stores a variable UTF-16 user ID immediately before the wall axis.
fn wall_outline(v: Data<'_>, at: usize) -> Result<Vec<openarchistudio_core::geom::P2>> {
    use openarchistudio_core::geom::P2;
    let [x, y, a, b] = v.point(at)?;
    let start = P2(x, y);
    let axis = P2(a, b) - start;
    let len = axis.length();
    require(len > 0.001, "wall length")?;
    let mut profile = Vec::new();
    for j in 0..v.int(at + 249)? {
        let [x, y] = v.point(at + 277 + 16 * j)?;
        let delta = P2(x, y) - start;
        profile.push(P2(delta.dot(axis) / (len * len), axis.cross(delta) / len));
    }
    require(profile.first() == profile.last(), "open wall outline")?;
    profile.pop();
    Ok(profile)
}

/// The reference line of a polygonal wall need not follow any particular
/// face. Door and window positions use its local axes. Align the editable
/// stations with the common opening direction, preserving every vertex.
struct HostingAxis {
    ends: [openarchistudio_core::geom::P2; 2],
    profile: Vec<openarchistudio_core::geom::P2>,
    thickness: f64,
    offsets: HashMap<Id, f64>,
}
fn hosting_axis(db: &Records, v: Data<'_>, at: usize) -> Result<HostingAxis> {
    use openarchistudio_core::geom::P2;
    let [x, y, a, b] = v.point(at)?;
    let origin = P2(x, y);
    let u = (P2(a, b) - origin).unit();
    let world = |p: P2| origin + u * p.0 + u.perp() * p.1;
    let length = (P2(a, b) - origin).length();
    let ring = wall_outline(v, at)?.into_iter().map(|p| P2(p.0 * length, p.1)).collect::<Vec<_>>();
    let mut basis: Option<(P2, P2)> = None;
    let mut positions = Vec::new();
    for id in db.many(v, "door").into_iter().chain(db.many(v, "window")) {
        let d = openings::fields(db, db.get(id))?;
        let at = openings::station_at(d)?;
        let [x, y] = d.point(at + 8)?;
        let p = P2(x, y);
        let n = P2(d.number(at + 24)?, d.number(at + 32)?);
        require((n.length() - 1.).abs() < 1e-5, "opening normal")?;
        let (start, normal) = *basis.get_or_insert((p, n.unit()));
        require(normal.cross(n).abs() < 1e-5 && (p - start).dot(normal).abs() < 0.1, "multiple hosting planes")?;
        positions.push((id, p));
    }
    let (p, n) = basis.ok_or("no polygonal inserts")?;
    let tangent = n.perp();
    let station = |q: P2| (q - p).dot(tangent);
    let min = ring.iter().map(|&q| station(q)).fold(f64::INFINITY, f64::min);
    let max = ring.iter().map(|&q| station(q)).fold(f64::NEG_INFINITY, f64::max);
    require(max - min > 0.001, "wall length")?;
    let mut depth = f64::INFINITY;
    for (a, b) in openarchistudio_core::geom::ring_edges(&ring) {
        let (x, y) = (station(a), station(b));
        if (x > 0.) != (y > 0.) {
            let hit = (a + (b - a) * (x / (x - y)) - p).dot(n);
            if hit > 0.1 {
                depth = depth.min(hit);
            }
        }
    }
    require(depth.is_finite(), "missing opposite face")?;
    let center = p + n * (depth / 2.);
    let ends = [min, max].map(|s| world(center + tangent * s));
    let profile = ring.iter().map(|&q| P2((station(q) - min) / (max - min), tangent.cross(q - center))).collect();
    let offsets = positions.into_iter().map(|(id, q)| (id, station(q) - min)).collect();
    Ok(HostingAxis { ends, profile, thickness: round(depth), offsets })
}

// Two AC27 slab layouts are in use. A texture transform can precede
// the polygon table. Verify closed contours and cumulative ends for both.
fn slab(v: Data<'_>, p: &mut Value) -> Result<(usize, f64, usize)> {
    let n = v.int(110)?;
    require(n <= 65536, "slab id length")?;
    let shift = n * 2;
    let thickness = v.mm(shift + 131)?;
    require(thickness > 0., "slab thickness")?;
    p["offset"] = json!(round(v.mm(shift + 114)? + v.mm(shift + 123)?));
    let (profile, side) = slab_contour(v, shift + 323).or_else(|_| slab_contour(v, shift + 427))?;
    for (field, value) in profile.as_object().ok_or("floor profile")? {
        p[field] = value.clone();
    }
    Ok((shift, thickness, side))
}

fn slab_contour(v: Data<'_>, at: usize) -> Result<(Value, usize)> {
    let (n, arcs, k) = (v.int(at)?, v.int(at + 4)?, v.int(at + 8)?);
    // Two arcs (or an arc and its chord) close a ring with just three
    // stored points, counting the repeated start. Check each ring below.
    require((3..=65536).contains(&n) && (1..=n / 3).contains(&k), "slab contours")?;
    require(arcs <= n, "slab arc count")?;
    let points = at + 28;
    let data = points + 16 * n;
    let ends = data + if arcs > 0 { 16 * (arcs + 1) } else { 0 };
    let mut sweeps = HashMap::new();
    for i in 1..=arcs {
        let p = data + i * 16;
        let j = v.int(p)?;
        let angle = v.number(p + 8)?.to_degrees();
        require(j > 0 && j < n && v.int(p + 4)? == j + 1 && angle.abs() < 360. && sweeps.insert(j, angle).is_none(), "slab arc indices")?;
    }
    let mut start = v.int(ends)?;
    require(start == 0 && v.int(ends + 4 * k)? == n, "contour limits")?;
    let mut loops = Vec::new();
    let mut sketch = Vec::<openarchistudio_core::sketch::SketchLine>::new();
    for j in 1..=k {
        let end = v.int(ends + 4 * j)?;
        require(end >= start + 3 && end <= n, "slab contour")?;
        if end == start + 3 {
            require((start + 1..end).any(|i| sweeps.get(&i).is_some_and(|&a| a != 0.)), "straight two-edge contour")?;
        }
        let mut ring = (start..end).map(|i| v.point::<2>(points + 16 * i)).collect::<Result<Vec<_>>>()?;
        if arcs > 0 {
            for (i, pair) in ring.windows(2).enumerate() {
                let [x, y] = pair[0];
                let [a, b] = pair[1];
                let angle = sweeps.remove(&(start + i + 1)).unwrap_or(0.);
                sketch.push(
                    openarchistudio_core::curves::Curve::arc(
                        openarchistudio_core::geom::P2(x, y),
                        openarchistudio_core::geom::P2(a, b),
                        angle,
                    )
                    .into(),
                );
            }
        }
        require(ring.pop() == ring.first().copied(), "open contour")?;
        loops.push(ring);
        start = end;
    }
    require(sweeps.is_empty(), "unused slab arc")?;
    let fields = if arcs > 0 { json!({"sketch":sketch}) } else { json!({"boundary":loops[0],"openings":loops[1..]}) };
    // The default edge finish follows the polygon, loop indices, and one
    // 27-byte trim record for each edge (closing vertices excluded).
    let side = ends + 81 + 8 * k + 8 * n + 27 * (n - k);
    Ok((fields, side))
}

// Some fillets meet a straight edge less than a millimetre long. A
// drawing snap can weld that edge away or even create a crossing.
// Only retry a rejected sketch, preserving all the checked vertices
// and holes, without asking the interactive editor to own short lines.
fn slab_vertices(sketch: &Value) -> Option<openarchistudio_core::geom::Region> {
    let lines: Vec<openarchistudio_core::sketch::SketchLine> = serde_json::from_value(sketch.clone()).ok()?;
    let mut profile = openarchistudio_core::sketch::solve_contours(&lines).ok()?;
    if profile.regions.len() != 1 {
        return None;
    }
    profile.regions.pop()
}

#[test]
fn curved_slabs_accept_two_edge_rings_and_preserve_the_hole() {
    let data = 28 + 16 * 6;
    let ends = data + 16 * 5;
    let mut b = vec![0; ends + 12];
    b[0] = 6;
    b[4] = 4;
    b[8] = 2;
    for (i, x) in [-3.0_f64, 3., -3., -1., 1., -1.].into_iter().enumerate() {
        b[28 + 16 * i..36 + 16 * i].copy_from_slice(&x.to_le_bytes());
    }
    for (i, j) in [1, 2, 4, 5].into_iter().enumerate() {
        let at = data + 16 * (i + 1);
        b[at] = j;
        b[at + 4] = j + 1;
        b[at + 8..at + 16].copy_from_slice(&std::f64::consts::PI.to_le_bytes());
    }
    b[ends + 4] = 3;
    b[ends + 8] = 6;
    let (p, _) = slab_contour(Data(&b), 0).unwrap();
    let lines = serde_json::from_value::<Vec<openarchistudio_core::sketch::SketchLine>>(p["sketch"].clone()).unwrap();
    let region = openarchistudio_core::sketch::solve_one(&lines).unwrap();
    assert_eq!(region.holes.len(), 1);
    assert!((region.area() - 8e6 * std::f64::consts::PI).abs() < 1e5);
    b[ends + 4] = 2;
    assert!(slab_contour(Data(&b), 0).is_err());
    b[0] = 3;
    b[4] = 0;
    b[8] = 1;
    b[28 + 16 * 3..28 + 16 * 3 + 8].fill(0);
    b[28 + 16 * 3 + 4] = 3;
    assert!(slab_contour(Data(&b), 0).is_err());
}

#[test]
fn slab_vertices_keep_submillimetre_edges_but_refuse_a_crossing() {
    use openarchistudio_core::{geom::P2, sketch};
    let mut ring = [P2(0., 0.), P2(0.25, 0.), P2(800., 20.), P2(800., 500.), P2(0., 500.)];
    let lines = sketch::lines_of(&ring, &[]);
    assert!(sketch::solve_one(&lines).is_err());
    let region = slab_vertices(&json!(lines)).unwrap();
    assert_eq!(region.outer.len(), ring.len());
    assert!(region.outer.contains(&ring[1]));
    ring.swap(2, 3);
    assert!(slab_vertices(&json!(sketch::lines_of(&ring, &[]))).is_none());
}

/// A storey lower than the default cut height would show the walls of the storey over it as cut, and its own as uncut. Only a
/// plan the file gives no cut of its own is lowered.
fn cut_below_next_storey(m: &mut Model) {
    let levels: Vec<_> = m.levels().into_iter().map(|(id, l)| (id, l.elevation, l.view_range)).collect();
    for pair in levels.windows(2) {
        let &[(id, base, range), (_, next, _)] = pair else { continue };
        let height = next - base;
        if range == Default::default()
            && height > 2.
            && height <= range.cut
            && let Some(openarchistudio_core::model::Element::Level(level)) = m.elements.get_mut(id)
        {
            level.view_range.cut = height - 1.;
        }
    }
}

#[test]
fn a_low_storey_is_cut_under_the_storey_above() {
    let mut s = Session::new();
    for (id, elevation) in [(100000, -900.), (100001, 0.)] {
        s.execute("modify", &json!({"id": id, "elevation": elevation})).unwrap();
    }
    s.execute("level", &json!({"name": "Upper", "elevation": 2800})).unwrap();
    let upper = s.execute("wall", &json!({"points": [[0, 0], [4000, 0]], "level": 100001, "height": 2800})).unwrap();
    let lower = s.execute("wall", &json!({"points": [[0, 2000], [4000, 2000]], "level": 100000, "top_level": 100001})).unwrap();
    let wall = |m: &Model, reply: &Value| m.wall(reply["ids"][0].as_u64().unwrap() as openarchistudio_core::model::Id).unwrap().clone();
    let (upper, lower) = (wall(&s.model, &upper), wall(&s.model, &lower));
    let cut = |m: &Model| m.plan_range(100000).cut;
    assert!(s.model.spans(&upper, cut(&s.model)) && !s.model.spans(&lower, cut(&s.model)));
    cut_below_next_storey(s.model_mut());
    assert!(!s.model.spans(&upper, cut(&s.model)) && s.model.spans(&lower, cut(&s.model)));
    assert_eq!(s.model.view_range_of(100001), Default::default());
    // A cut the file gives stays.
    let Some(openarchistudio_core::model::Element::Level(level)) = s.model_mut().elements.get_mut(100000) else { panic!() };
    level.view_range.cut = 1100.;
    cut_below_next_storey(s.model_mut());
    assert_eq!(s.model.view_range_of(100000).cut, 1100.);
}

struct Storeys {
    databases: HashMap<Id, i32>,
    levels: BTreeMap<i32, Level>,
}

impl Storeys {
    // Archicad distinguishes stories by their signed index. Model commands
    // also use their names, so keep unique originals and reserve them before
    // supplying names for blank labels or qualifying duplicates.
    fn name_levels(levels: &mut BTreeMap<i32, Level>) {
        let mut reserved: HashSet<_> = levels.values().map(|l| l.name.clone()).collect();
        let mut seen = HashSet::new();
        for (&number, level) in levels {
            let base = if level.name.trim().is_empty() {
                format!("Storey {number}")
            } else if seen.insert(level.name.clone()) {
                continue;
            } else {
                format!("{number}. {}", level.name)
            };
            let mut name = base.clone();
            let mut n = 1;
            while !reserved.insert(name.clone()) {
                n += 1;
                name = format!("{base} · {n}");
            }
            level.name = name;
        }
    }

    // A sized storey row includes its final flags, but neither the revision
    // nor the length word. Check each row against its independent story.
    fn elevations(v: Data<'_>, levels: &mut BTreeMap<i32, Level>) -> Result<()> {
        let mut cursor = 50;
        let sized = v.short(cursor)? == 0x101;
        for level in levels.values_mut() {
            let at = if sized {
                require(v.short(cursor)? == 0x101, "storey row revision")?;
                let len = v.int(cursor + 2)?;
                let at = cursor + 6;
                let row = Data(v.bytes(at, len)?);
                require(row.int(10)? <= 65536 && len == 18 + 2 * row.int(10)?, "storey row length")?;
                cursor = at + len;
                at
            } else {
                let at = cursor + 2;
                cursor = at + 17 + 2 * v.int(at + 10)?;
                at
            };
            require(v.text(at + 10)? == level.name, "storey table mismatch")?;
            level.elevation = v.mm(at)?;
        }
        Ok(())
    }

    fn read(db: &Records) -> Result<Self> {
        let mut databases = HashMap::new();
        let mut levels = BTreeMap::new();
        for &id in db.ids("story") {
            let v = db.get(id);
            let database = db.link(v, "database")?;
            let linked = db.get(database);
            let (index, label) = if v.int(49)? == 4 && v.short(53)? == 3 && linked.short(39)? == 4 { (57, 54) } else { (60, 49) };
            let i = i32::from(v.short(index)? as i16);
            let name = v.text(index + 4)?;
            require(name == linked.text(label)? && !levels.contains_key(&i) && databases.insert(database, i).is_none(), "storey mismatch")?;
            levels.insert(i, Level { source: id, name, elevation: f64::NAN });
        }
        require(!levels.is_empty(), "no supported Archicad storeys")?;
        if let [table] = db.ids("storeys") {
            Self::elevations(db.get(*table), &mut levels)?;
        } else {
            // A wall constrained to the next storey supplies both datums.
            for &id in db.ids("wall") {
                let v = db.get(id);
                if let [vertical] = db.many(v, "vertical").as_slice() {
                    let top = db.get(*vertical).mm(118)?;
                    let i = *databases.get(&db.link(v, "database")?).ok_or("unknown wall storey")?;
                    for (n, z) in [(i, top - v.mm(293)?), (i + 1, top)] {
                        if let Some(level) = levels.get_mut(&n)
                            && level.elevation.is_nan()
                        {
                            level.elevation = z;
                        }
                    }
                }
            }
        }
        Self::name_levels(&mut levels);
        Ok(Self { databases, levels })
    }

    fn elevation(&self, db: &Records, item: Data<'_>) -> Result<f64> {
        let database = db.link(item, "database")?;
        self.databases
            .get(&database)
            .and_then(|i| self.levels.get(i))
            .map(|level| level.elevation)
            .filter(|z| z.is_finite())
            .ok_or_else(|| "unknown storey elevation".into())
    }
}

#[test]
fn sized_storeys_use_utf16_lengths_and_signed_elevations() {
    let mut table = vec![0; 50];
    let mut levels = BTreeMap::new();
    for (number, name, z) in [(-1, "Lower 🌱", -2.75_f64), (0, "", 0.)] {
        let n = name.encode_utf16().count() as u32;
        table.extend([1, 1]);
        table.extend((18 + 2 * n).to_le_bytes());
        table.extend(z.to_le_bytes());
        table.extend([1, 0]);
        table.extend(n.to_le_bytes());
        table.extend(name.encode_utf16().flat_map(u16::to_le_bytes));
        table.extend([0; 4]);
        levels.insert(number, Level { source: 1, name: name.into(), elevation: f64::NAN });
    }
    Storeys::elevations(Data(&table), &mut levels).unwrap();
    assert_eq!([levels[&-1].elevation, levels[&0].elevation], [-2750., 0.]);
    assert!(Storeys::elevations(Data(&table[..table.len() - 1]), &mut levels).is_err());
    table[52] -= 1;
    assert!(Storeys::elevations(Data(&table), &mut levels).is_err());
}

#[test]
fn archive_storeys_keep_the_index_and_identity_of_unnamed_and_repeated_levels() {
    let mut levels: BTreeMap<_, _> = [(-2, ""), (-1, " "), (0, "Hall"), (1, "Hall"), (2, "Storey -1"), (3, "1. Hall")]
        .into_iter()
        .map(|(i, label)| (i, Level { source: (i + 3) as Id, name: label.into(), elevation: f64::from(i) * 3000. }))
        .collect();
    Storeys::name_levels(&mut levels);
    assert_eq!(
        levels.values().map(|level| level.name.as_str()).collect::<Vec<_>>(),
        ["Storey -2", "Storey -1 · 2", "Hall", "1. Hall · 2", "Storey -1", "1. Hall"]
    );
    for (number, level) in levels {
        assert_eq!(level.source, (number + 3) as Id);
        assert_eq!(level.elevation, f64::from(number) * 3000.);
    }
}

/// How a building material's cut fill is laid: from the project's origin, from the element's, or fitted to the skin.
fn fill_orientation(v: Data<'_>, pos: usize) -> Result<openarchistudio_core::model::FillOrientation> {
    use openarchistudio_core::model::FillOrientation;
    Ok(match v.int(pos + 20)? {
        1 => FillOrientation::Element,
        2 => FillOrientation::Layer,
        _ => FillOrientation::Project,
    })
}

#[test]
fn a_cut_fill_reads_its_own_orientation_beside_the_constant_flags() {
    use openarchistudio_core::model::FillOrientation;
    let mut record = vec![0; 40];
    // Both words before it read the same in every material.
    (record[14], record[17]) = (1, 0x80);
    for (value, orientation) in [(0, FillOrientation::Project), (1, FillOrientation::Element), (2, FillOrientation::Layer)] {
        record[20] = value;
        assert_eq!(fill_orientation(Data(&record), 0).unwrap(), orientation);
    }
    assert!(fill_orientation(Data(&record[..22]), 0).is_err());
}

fn building_surface(v: Data<'_>, start: usize) -> Result<usize> {
    v.int(start + 57 + 2 * v.int(start + 37)?)
}

// The three reflection percentages lie between the 16-bit base colour
// and the separate transparency percentage of a surface attribute.
fn surface_reflectance(v: Data<'_>, start: usize) -> Option<Reflectance> {
    let read = |offset| u8::try_from(v.short(start + offset).ok()?).ok();
    let r = Reflectance { ambient: read(43)?, diffuse: read(45)?, specular: read(47)? };
    r.valid().then_some(r)
}

#[test]
fn material_reflectance_reads_only_the_three_percentage_words() {
    let mut record = vec![0; 91];
    let start = record.len();
    record.extend([0; 37]);
    for word in [0x1200u16, 0x4567, 0xffff, 0, 100, 34, 62, 890] {
        record.extend(word.to_le_bytes());
    }
    let read = |bytes: &[u8]| surface_reflectance(Data(bytes), start);
    assert_eq!(read(&record), Some(Reflectance { ambient: 0, diffuse: 100, specular: 34 }));
    assert_eq!(read(&record[..start + 48]), None);
    record[start + 48] = 1;
    assert_eq!(read(&record), None);
    record[start + 48] = 0;
    record[start + 43] = 101;
    assert_eq!(read(&record), None);
}

impl<'a> Project<'a> {
    fn new(db: &'a Records, progress: &'a Progress) -> Result<Self> {
        let Storeys { databases, levels } = Storeys::read(db)?;
        let mut session = Session::from_model(std::sync::Arc::new(Model::for_archicad_import()));
        session.model_mut().pen_sets = Default::default();
        for (i, level) in levels.values().enumerate() {
            require(level.elevation.is_finite(), "missing storey elevation")?;
            let mut p = json!({"name":level.name,"elevation":level.elevation});
            let cmd = if i < 2 {
                p["id"] = json!(100000 + i);
                "modify"
            } else {
                "level"
            };
            let reply = session.execute(cmd, &p)?;
            // The first two levels reuse the starter elements. Bind all
            // levels to the story, which is also the saved plan's source.
            identify(&mut session, if i < 2 { &p } else { &reply }, level.source)?;
        }
        // The starter template has already assigned random IDs. No
        // imported element refers to the template at this point.
        let model = session.model_mut();
        let project_id = db
            .ids("project-fields")
            .first()
            .copied()
            .or_else(|| levels.values().next().map(|l| l.source))
            .ok_or("missing project identity")?;
        model.uid = openarchistudio_core::import::seed(&project_id.to_be_bytes());
        model.library = Default::default();
        model.forget_parts();
        sync_attributes(model);
        let objects = ObjectDefinitions::beside(&session.model.objects);
        Ok(Self {
            db,
            progress,
            session,
            levels,
            databases,
            line_types: HashMap::new(),
            fill_names: HashMap::new(),
            building_names: HashMap::new(),
            composites: wall_data::Composites::read(db),
            surfaces: HashMap::new(),
            materials: HashMap::new(),
            types: HashMap::new(),
            walls: HashMap::new(),
            floor_styles: HashMap::new(),
            objects,
            library: Default::default(),
            section_steps: HashMap::new(),
            skipped_drawings: 0,
            report: Compatibility::default(),
        })
    }
    fn build(&mut self, source: &Path) -> Result<()> {
        let db = self.db;
        let layout = earlier::Layout::read(db);
        if let Some(layout) = layout
            && layout.short_indices()
        {
            return self.earlier_project(layout);
        }
        self.progress.phase(
            ui_msg!("Reading fills and surfaces"),
            (db.ids("fill-definition").len() + db.ids("surface").len()) as u64,
            9,
            10,
        );
        let parts = self.placed_parts()?;
        let (pictures, mut placed, tiles) = self.fill_attributes(source, &parts)?;
        self.progress.phase(ui_msg!("Reading materials"), (db.ids("surface").len() + db.ids("building").len()) as u64, 72, 73);
        self.attributes(pictures)?;
        let locations = db.ids("project-location");
        if let Some(&id) = locations.first() {
            if locations.len() == 1
                && let Some(site) = lighting::site(db.get(id))
            {
                self.session.model_mut().set_site(site);
            } else {
                self.report.partial(id, "unrecognized or ambiguous project location");
            }
        }
        let settings = db.ids("project-settings");
        if let Some(&id) = settings.first() {
            if settings.len() == 1
                && let Some(daylight) = lighting::daylight(db.get(id))
            {
                self.session.model_mut().daylight = Some(daylight);
            } else {
                self.report.partial(id, "unrecognized or ambiguous project daylight settings");
            }
        }
        self.line_types()?;
        self.progress.phase(ui_msg!("Preparing object surfaces"), 0, 73, 73);
        // Each photo and drawing-data record may still supply a picture
        // when we load the sheets. Optional object surfaces come last.
        let coat = |id| {
            if db.is(id, "skylight") {
                None
            } else if let Some(layout) = layout {
                layout.object_fields(db.get(id)).and_then(objects::coat)
            } else {
                objects::coat(db.get(id))
            }
        };
        let pending = object_tiles::prepare(
            &self.session.model,
            &mut placed,
            tiles,
            db.ids("photo").len() + db.ids("drawing-data").len(),
            &mut self.report,
            coat,
            || self.progress.check(),
        )?;
        self.progress.phase(ui_msg!("Checking library objects"), placed.values().map(Vec::len).sum::<usize>() as u64, 73, 75);
        for row in placed.into_values().flatten() {
            self.progress.check()?;
            self.library.add(row, coat, &self.session.model.model_options);
            self.progress.step(1);
        }
        self.progress.phase(ui_msg!("Building object geometry"), parts.len() as u64, 75, 78);
        self.objects(parts)?;
        if pending.has_surfaces() {
            pending.install(self.session.model_mut(), &self.objects);
        }
        if let Some(layout) = layout {
            return self.earlier_project(layout);
        }
        for kind in ["elevation", "interior-elevation"] {
            for &id in db.ids(kind) {
                if db.link(db.get(id), "interior-plane").is_ok() {
                    continue;
                }
                self.report.skip(kind, id, "unsupported class");
            }
        }
        // Preserve host-before-opening order. Each group counts its own
        // records, including those diagnosed and skipped by the reader.
        let groups: [(&str, &[&str]); 5] = [
            (ui_msg!("Building walls and slabs"), &["wall", "curtain-wall", "floor"]),
            (ui_msg!("Building stairs and railings"), &["stair", "railing"]),
            (ui_msg!("Building roofs"), &["roof", "multi-roof"]),
            (ui_msg!("Building columns, morphs, shells and beams"), &["column", "morph", "shell", "beam"]),
            (ui_msg!("Building windows, doors and openings"), &["window", "door", "opening", "skylight"]),
        ];
        let mut count = 0;
        for (index, (name, kinds)) in groups.into_iter().enumerate() {
            let total = kinds.iter().map(|k| db.ids(k).len()).sum::<usize>();
            count += total;
            let start = 78 + index as u8;
            self.progress.phase(name, total as u64, start, start + 1);
            for (kind, id) in kinds.iter().flat_map(|&kind| db.ids(kind).iter().map(move |&id| (kind, id))) {
                self.progress.check()?;
                let v = db.get(id);
                let result = if kind == "opening" {
                    self.wall_cut(id, v)
                } else if kind == "skylight" {
                    self.skylight(id, v)
                } else {
                    db.link(v, "database")
                        .and_then(|database| self.databases.get(&database).copied().ok_or_else(|| "unknown storey".to_string()))
                        .and_then(|floor| self.element(kind, id, v, floor))
                };
                if let Err(e) = result {
                    self.report.skip(kind, id, &e);
                }
                self.progress.step(1);
            }
        }
        require(count > 0 || !self.objects.instances.is_empty() || !db.ids("layout").is_empty(), "no supported project elements")?;
        self.objects.install(&mut self.session, self.progress, &mut self.report)?;
        // A wall lists its independent openings in evaluation order. The
        // physical order of their records in the archive is unrelated.
        for &wall in db.ids("wall") {
            let links = db.many(db.get(wall), "opening");
            for (position, id) in links.into_iter().enumerate() {
                if let Some(openarchistudio_core::model::Element::Component(c)) = self.session.model_mut().elements.get_mut(native_guid(id))
                    && let Some(h) = c.host.as_mut()
                    && matches!(h.host, openarchistudio_core::hosting::HostRef::Face { element, .. } if element == native_guid(wall))
                {
                    h.cut_order = Some(u32::try_from(position).map_err(|_| "opening order overflow")?);
                }
            }
        }
        self.progress.check()?;
        self.progress.phase(ui_msg!("Preparing views and attributes"), 5, 87, 88);
        self.source_parameters()?;
        self.progress.step(1);
        self.element_marks()?;
        self.progress.step(1);
        self.category_values()?;
        self.progress.step(1);
        self.column_joins()?;
        self.progress.step(1);
        self.saved_views()?;
        self.progress.step(1);
        // A witness can snap to a plan line or the edge of a fill in
        // an elevation. Install these hosts before binding any chain.
        self.progress.check()?;
        self.progress.phase(ui_msg!("Preparing graphics and dimensions"), 4, 88, 90);
        let owners = self.dimension_sources()?;
        self.progress.step(1);
        self.palettes()?;
        self.progress.step(1);
        let ink = self.model_graphics()?;
        self.progress.step(1);
        self.document_dimensions(owners)?;
        self.progress.step(1);
        self.book(ink)?;
        self.progress.check()?;
        self.progress.phase(ui_msg!("Loading layers and project settings"), 7, 93, 94);
        self.publishers()?;
        self.progress.step(1);
        self.graphic_attributes()?;
        self.progress.step(1);
        for &id in db.ids("arc") {
            if self.session.model.elements.get(native_guid(id)).is_none() {
                self.report.skip("arc", id, "unresolved drawing or curve");
            }
        }
        let (schedule_layers, working_layers) = self.project_layers()?;
        self.progress.step(1);
        self.selection_groups()?;
        self.progress.step(1);
        self.classifications()?;
        self.progress.step(1);
        self.project_properties()?;
        self.progress.step(1);
        self.project_resources(&schedule_layers)?;
        self.progress.step(1);
        self.progress.check()?;
        self.progress.phase(ui_msg!("Joining model elements"), 4, 94, 97);
        self.wall_trims()?;
        self.progress.step(1);
        let pairs = self.wall_joins()?;
        self.progress.step(1);
        self.solid_joins(&pairs)?;
        self.progress.step(1);
        self.settle_layers();
        self.progress.step(1);
        let structure = layers::model_window_options(db).and_then(|v| views::structure_option(db, v).ok().flatten());
        layers::working_view(self.session.model_mut(), working_layers, settings, layers::model_window_edges(db), structure)
    }
    fn attributes(&mut self, mut pictures: hatch::SurfacePictures) -> Result<()> {
        for role in ["surface", "building"] {
            for &id in self.db.ids(role) {
                self.progress.check()?;
                let v = self.db.get(id);
                let name = v.text(55)?;
                let start = 59 + 2 * v.int(55)?;
                let index = v.int(start + 2)?;
                require(!name.trim().is_empty(), "empty material name")?;
                if role == "surface" {
                    let channel = |i| v.short(start + i).map(|x| (x + 128) / 257);
                    let color = [channel(37)? as u8, channel(39)? as u8, channel(41)? as u8];
                    let alpha = v.short(start + 49)?;
                    require(alpha <= 100 && self.surfaces.insert(index, name.clone()).is_none(), "invalid surface")?;
                    let reflectance = surface_reflectance(v, start);
                    if reflectance.is_none() {
                        self.report.partial(id, "invalid surface reflectance");
                    }
                    // Install the complete attribute before pruning orphan pictures.
                    // An individual material edit would drop tiles needed by later surfaces.
                    let mat = self.session.model_mut().materials.entry(name.clone()).or_default();
                    mat.color = color;
                    mat.surface_index = Some(index);
                    mat.transparency = alpha as u8;
                    mat.reflectance = reflectance;
                    if let Some((reference, texture)) = pictures.remove(&id) {
                        mat.texture_reference = Some(reference);
                        mat.texture = texture;
                    }
                    if let Ok(key) = v.int(start + 71)
                        && let Some(fill) = self.fill_names.get(&key)
                    {
                        mat.surface_pattern = Some(fill.clone());
                    }
                } else {
                    let surface = building_surface(v, start)?;
                    if !self.surfaces.contains_key(&surface) {
                        // The building material still names a real layer.
                        // Don't make every host and opening depend on an
                        // optional surface or invent a link to another one.
                        self.plain_material(index, surface, &name);
                        self.report.partial(id, "building material without a resolved surface or physical properties");
                    } else if let Err(why) = self.building_attribute(v, start, index, surface, name) {
                        self.report.partial(id, &why);
                    }
                    require(self.materials.insert(index, surface).is_none(), "ambiguous material")?;
                }
                self.progress.step(1);
            }
        }
        Ok(())
    }
    fn plain_material(&mut self, index: usize, surface: usize, name: &str) {
        use openarchistudio_core::model::MAX_TEXT;
        let m = self.session.model_mut();
        let mut mat = self.surfaces.get(&surface).and_then(|s| m.materials.get(s)).cloned().unwrap_or_default();
        mat.surface_index = None;
        let label_for = |suffix: &str| {
            let stem: String = name.trim().chars().take(MAX_TEXT - suffix.chars().count()).collect();
            format!("{}{suffix}", stem.trim_end())
        };
        let mut label = label_for("");
        let mut suffix = index;
        while m.materials.contains_key(&label) {
            label = label_for(&format!(" · {suffix}"));
            suffix += 1;
        }
        self.building_names.insert(index, label.clone());
        m.materials.insert(label, mat);
    }

    fn building_attribute(&mut self, v: Data<'_>, start: usize, index: usize, surface: usize, mut name: String) -> Result<()> {
        let finish = self.finish(surface)?.to_owned();
        let m = self.session.model_mut();
        let mut mat = m.materials.get(&finish).ok_or("building surface")?.clone();
        let pos = start + 41 + 2 * v.int(start + 37)?;
        let key = v.int(pos + 6)?;
        mat.cut_pattern = Some(self.fill_names.get(&key).ok_or("missing cut fill")?.clone());
        mat.density = v.number(pos + 32)?;
        // The serialized intersection rank is a linear internal scale.
        let priority = ((v.int(pos)? as f64 - 4298.) / 1.613).round().clamp(0., 999.) as u16;
        let foreground = u8::try_from(v.short(pos + 10)?).map_err(|_| "building pen")?;
        let background = v.short(pos + 12)? as i16;
        require(
            foreground > 0 && (-1..=255).contains(&background) && (0.0..=openarchistudio_core::takeoff::MAX_DENSITY).contains(&mat.density),
            "building properties",
        )?;
        mat.building = Some(openarchistudio_core::model::BuildingMaterial {
            source_index: Some(index),
            code: v.text(start + 37)?,
            finish,
            priority,
            foreground,
            background,
            orientation: fill_orientation(v, pos)?,
            conductivity: v.number(pos + 24)?,
            heat_capacity: v.number(pos + 40)?,
            collisions: v.byte(pos + 61)? != 0,
            embodied_energy: v.number(pos + 62)?,
            embodied_carbon: v.number(pos + 70)?,
            ..Default::default()
        });
        if m.materials.contains_key(&name) {
            name = format!("{name} · {index}");
        }
        require(!m.materials.contains_key(&name), "duplicate construction name")?;
        self.building_names.insert(index, name.clone());
        m.materials.insert(name, mat);
        Ok(())
    }
    fn base(&self, v: Data<'_>, at: usize) -> Result<usize> {
        let key = v.int(at)?;
        self.materials.contains_key(&key).then_some(key).ok_or_else(|| "unknown building material".into())
    }
    fn finish(&self, i: usize) -> Result<&str> {
        self.surfaces.get(&i).map(String::as_str).ok_or_else(|| "unknown surface".into())
    }
    fn element(&mut self, kind: &'static str, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        self.construct_element(kind, id, v, floor, None)
    }

    fn construct_element(&mut self, kind: &'static str, id: Id, v: Data<'_>, floor: i32, layout: Option<earlier::Layout>) -> Result<()> {
        let db = self.db;
        let level = native_guid(self.levels[&floor].source);
        let mut p = json!({"level":level});
        let mut circular = false;
        let mut finishes = Vec::new();
        let mut hosting = None;
        let mut wall_section = None;
        let mut wall_base = 0.;
        let mut wall_vertices = Vec::new();
        let mut wall_cut_pen = None;
        let mut wall_axis = None;
        let mut beam_section = None;
        let mut column_steps = Vec::new();
        let mut composite = None;
        let mut reversed = false;
        let mut roof_shape = None;
        let mut plumb = 1.;
        let (base, dims) = match (kind, layout) {
            ("wall", Some(layout)) if layout.short_indices() => {
                let wall = layout.wall(v, &self.levels, floor)?;
                reversed = wall.reversed;
                wall_base = wall.base;
                wall_axis = Some(wall.axis);
                wall.apply(&mut p);
                self.report.partial(id, "wall without skin assembly or edge overrides");
                (wall.material, vec![wall.thickness])
            }
            ("floor", Some(layout)) => {
                let (material, thickness) = layout.floor(v, &mut p)?;
                self.report.partial(id, "slab without skin assembly or edge overrides");
                (material, vec![thickness])
            }
            ("wall", _) => {
                let wall = wall_data::Section::read(v, Some((&self.levels, floor)), &self.composites)?;
                let at = wall.at;
                wall_cut_pen = wall.cut_pen(v);
                let [x, y, u, w] = v.point(at)?;
                let mut t = wall.thickness;
                require((x - u).hypot(y - w) > 0.001, "wall length")?;
                // The two ordering words after the layer and story fields
                // survive a save to a newer file and a change of record order.
                p["takeoff_order"] = json!([v.int(100)?, v.int(104)?]);
                reversed = wall.reversed;
                if wall.polygon {
                    match wall_data::vertex_keys(v, at) {
                        Ok(keys) => wall_vertices = keys,
                        Err(e) => self.report.partial(id, &e),
                    }
                    // First and last exterior edges, inclusive. The chain
                    // can pass the last vertex and continue at the first.
                    let (first, last, n) = (v.int(at + 32)?, v.int(at + 36)?, v.int(at + 249)? - 1);
                    if (1..=n).contains(&first) && (1..=n).contains(&last) {
                        let count = (last + n - first) % n + 1;
                        p["exterior_edges"] = json!((0..count).map(|i| (first - 1 + i) % n + 1).collect::<Vec<_>>());
                    } else {
                        self.report.partial(id, "polygonal wall without a valid exterior edge chain");
                    }
                    hosting = hosting_axis(db, v, at).ok();
                    if let Some(axis) = &hosting {
                        p["opening_depth"] = json!(axis.thickness);
                        p["plan_profile"] = json!(axis.profile);
                        self.report.partial(id, "polygonal wall with opening-aligned reference axis");
                    } else {
                        p["plan_profile"] = json!(wall_outline(v, at)?);
                    }
                } else if wall.profile {
                    match wall_sections::read(db, v, &self.building_names) {
                        Ok(profile) => {
                            let (lo, hi) = profile.bounds();
                            t = round(hi.0 - lo.0);
                            wall_section = Some(profile);
                            self.report.partial(id, "wall section with skin materials, no profile modifiers");
                        }
                        Err(_) => self.report.partial(id, "profiled wall approximated by rectangular section"),
                    }
                }
                let mut location = wall.location(v)?;
                let mut origin = openarchistudio_core::geom::P2(0., 0.);
                p["points"] = if reversed { json!([[u, w], [x, y]]) } else { json!([[x, y], [u, w]]) };
                if let Some(profile) = &wall_section {
                    (location, origin) = wall_sections::placement(profile, wall.thickness, wall.height);
                    if (x - u).hypot(y - w) <= openarchistudio_core::model::TOL {
                        p["room_bounding"] = json!(false);
                        self.report.partial(id, "short profiled wall retained as a reference axis without a body");
                    }
                }
                if let Some(axis) = &hosting {
                    p["points"] = json!(axis.ends);
                    location = "centre";
                }
                p["location"] = json!(location);
                p["reference_offset"] = json!(round(wall.reference_offset + origin.0));
                p["height"] = json!(wall.height);
                if let Some((upper, offset)) = wall.top {
                    p["top_level"] = json!(native_guid(upper));
                    p["top_offset"] = json!(round(offset + origin.1));
                }
                wall_base = round(v.mm(at + 161)? + origin.1);
                p["base_offset"] = json!(wall_base);
                let base = wall.material;
                let mut surfaces = [*self.materials.get(&base).ok_or("unknown building material")?; 3];
                if let Some(c) = wall.composite {
                    let outside = c.skins.first().ok_or("empty wall composite")?;
                    let inside = c.skins.last().ok_or("empty wall composite")?;
                    surfaces[0] = *self.materials.get(&outside.material).ok_or("missing exterior skin")?;
                    surfaces[1] = *self.materials.get(&inside.material).ok_or("missing interior skin")?;
                    composite = Some(c);
                }
                for (n, i) in [56, 62, 68].into_iter().enumerate() {
                    if v.byte(at + i)? == 1 {
                        surfaces[n] = v.int(at + i + 2)?;
                    }
                }
                let [outside, inside, side] = surfaces;
                if side != outside && side != inside && (composite.is_none() || v.byte(at + 68)? == 1) {
                    self.report.partial(id, "independent wall end finish");
                }
                if composite.is_some() {
                    // Keep the unpainted faces dependent on their editable skins.
                    for (face, flag, value) in [("exterior", 56, outside), ("interior", 62, inside)] {
                        if v.byte(at + flag)? == 1 {
                            finishes.push((face, value));
                        }
                    }
                } else if outside == inside && side == outside {
                    finishes.push(("all", outside));
                } else {
                    finishes.extend([("exterior", outside), ("interior", inside)]);
                }
                (base, vec![t])
            }
            ("floor", _) => {
                let (shift, thickness, side) = slab(v, &mut p)?;
                p["home_plan_only"] = json!(true);
                self.floor_styles.insert(id, (shift, side));
                for (face, at) in [("top", shift + 144), ("bottom", shift + 153), ("sides", side)] {
                    if v.byte(at - 3) == Ok(1)
                        && let Ok(i) = v.int(at)
                    {
                        finishes.push((face, i));
                    }
                }
                composite = self.composites.of(v, shift + 187, wall_data::SLAB, thickness).unwrap_or_else(|why| {
                    self.report.partial(id, &why);
                    None
                });
                (composite.map_or_else(|| self.base(v, shift + 187), |c| Ok(c.core()))?, vec![thickness])
            }
            ("multi-roof", _) => {
                let roof = roofs::read_multi(v, layout, &mut p, &mut finishes, |reason| self.report.partial(id, reason))?;
                composite = self.composites.of(v, roof.material_at, wall_data::ROOF, roof.thickness).unwrap_or_else(|why| {
                    self.report.partial(id, &why);
                    None
                });
                (composite.map_or_else(|| self.base(v, roof.material_at), |c| Ok(c.core()))?, vec![roof.thickness])
            }
            ("roof", _) => {
                let plane = roofs::read(v, layout, &mut p, &mut finishes)?;
                let base = if layout == Some(earlier::Layout::Indexed) {
                    v.short(plane.material_at)?
                } else {
                    composite = self.composites.of(v, plane.material_at, wall_data::ROOF, plane.thickness).unwrap_or_else(|why| {
                        self.report.partial(id, &why);
                        None
                    });
                    composite.map_or_else(|| self.base(v, plane.material_at), |c| Ok(c.core()))?
                };
                plumb = plane.plumb;
                roof_shape = plane.shape;
                let detail = if roof_shape.is_some() {
                    "roof pitch represented by editable vertex heights, plumb thickness and vertical end cuts"
                } else {
                    "pitched roof with vertical end cuts"
                };
                self.report.partial(id, detail);
                (base, vec![round(plane.thickness * plumb)])
            }
            ("column", Some(layout)) if layout.short_indices() => {
                let (material, dims, circle) = layout.column(v, &mut p, self.levels[&floor].elevation)?;
                circular = circle;
                self.report.partial(id, "column without veneer or surface overrides");
                (material, dims)
            }
            ("beam", Some(layout)) if layout.short_indices() => {
                let section = layout.beam(v, &mut p)?;
                self.report.partial(id, "straight beam without lateral reference, end cuts or surface overrides");
                section
            }
            ("column" | "beam", _) => {
                let col = kind == "column";
                let segments = db.many(v, if col { "colseg" } else { "beamseg" });
                let v = match layout {
                    Some(layout) => layout.member(v, col)?,
                    None => v,
                };
                let stack = if col && (segments.len() > 1 || v.int(113).is_ok_and(|n| n > 1)) {
                    Some(columns::read(db, v, &segments).inspect_err(|reason| self.report.partial(id, reason))?)
                } else {
                    None
                };
                let segment_id = match segments.as_slice() {
                    [id] => *id,
                    [first, ..] if stack.is_some() => *first,
                    _ => return Err(format!("ambiguous or missing {} link", if col { "colseg" } else { "beamseg" })),
                };
                let segment = db.get(segment_id);
                let segment = if let Some(layout) = layout {
                    layout.header(segment, 47)?;
                    Data(&segment.0[4..])
                } else {
                    segment
                };
                let [mut x, mut y, mut z, mut u, mut w, mut h] = v.point(if col { 119 } else { 123 })?;
                let mut plan_arc = 0.;
                let curvature = if layout.is_some() { 831 } else { 821 };
                let (base, dimensions) = if !col && layout.is_none() && segment.id(240).is_ok_and(|link| db.is(link, "beam-section")) {
                    use openarchistudio_core::geom::P2;
                    require(v.short(821)? == 0 && (z - h).abs() < 0.001, "curved or sloping profiled beam")?;
                    let section = wall_sections::beam(db, v, segment_id)?;
                    require(self.materials.contains_key(&section.material), "unknown beam section material")?;
                    let shift = P2(u - x, w - y).unit().perp() * section.centre.0;
                    x += shift.0;
                    u += shift.0;
                    y += shift.1;
                    w += shift.1;
                    z += section.centre.1;
                    h += section.centre.1;
                    let pair = (section.material, section.size.to_vec());
                    beam_section = Some(section);
                    pair
                } else {
                    let profile = if let Ok(circle) = db.one(segment, "circle-profile") {
                        require((circle.mm(79)? - circle.mm(87)?).abs() < 0.001, "elliptical section")?;
                        if !col {
                            if layout.is_some() {
                                require(v.short(curvature)? == 0, "unsupported circular beam curvature")?;
                            } else {
                                plan_arc = wall_sections::round_beam_turn(v, circle.mm(79)?)?;
                            }
                        }
                        circular = true;
                        circle
                    } else {
                        db.one(segment, "profile")?
                    };
                    (self.base(segment, 119)?, vec![profile.mm(79)?, profile.mm(87)?])
                };
                if col {
                    require(x == u && y == w, "sloping column")?;
                    p = json!({"level":level,"at":[x,y],"height":h-z,"base_offset":z});
                    if let Some(stack) = stack {
                        p["height"] = json!(stack.top - z);
                        p["angle"] = json!(stack.angle);
                        column_steps = stack.steps;
                    } else if !circular
                        && v.int(113)? == 1
                        && let (Ok(dx), Ok(dy)) = (v.number(481), v.number(489))
                        && (dx.hypot(dy) - 1.).abs() < 1e-8
                    {
                        p["angle"] = json!(dy.atan2(dx).to_degrees().rem_euclid(360.));
                    }
                } else {
                    if layout.is_some() {
                        require(matches!(v.short(curvature)?, 0 | 2), "unsupported beam curvature")?;
                    }
                    let rise = if v.short(curvature) == Ok(2) { v.mm(curvature + 2)? } else { 0.0 };
                    let justify = if circular || beam_section.is_some() { "centre" } else { "top" };
                    p = json!({"level":level,"points":[[x,y],[u,w]],"offset":z,"end_offset":h,"rise":rise,"justify":justify});
                    if plan_arc != 0. {
                        p["plan_arc"] = json!(plan_arc);
                    }
                    if rise != 0. {
                        let chord = (u - x).hypot(w - y).hypot(h - z);
                        let radius = chord * chord / (8. * rise.abs()) + rise.abs() / 2.;
                        // A tangent sweep with roughly 1.25 mm radial deviation.
                        // Preserve the same pitch on each portion of a split arc.
                        let n = (std::f64::consts::PI * (radius / 2.5).sqrt()).floor();
                        p["tangent_segments"] = json!(n.clamp(12., 256.) as u16);
                    }
                }
                if col
                    && segment.byte(137) == Ok(1)
                    && let Ok(side) = segment.int(139)
                {
                    finishes.push(("all", side));
                    if segment.byte(144) == Ok(1) && segment.int(146) != Ok(side) {
                        self.report.partial(id, "separate column end finish");
                    }
                }
                (base, dimensions)
            }
            ("window" | "door", _) => return self.opening(id, v, kind, floor),
            ("morph", _) => return self.solid(id, v, floor),
            ("shell", _) => return self.shell(id, v, floor),
            ("curtain-wall", _) => return self.curtain_wall(id, v, floor),
            ("stair", _) if v.int(6128).is_ok_and(|n| (2..=256).contains(&n)) => return self.straight_stair(id, v, floor),
            ("stair", _) => return self.stair(id, v, floor),
            ("railing", _) => return self.railing(id, v, floor),
            _ => return Err("unsupported element".into()),
        };
        let kind = if kind == "multi-roof" { "roof" } else { kind };
        let size = dims.iter().map(f64::to_string).collect::<Vec<_>>().join("x");
        let section = if circular { "Ø" } else { "" };
        let mat = match self.building_names.get(&base) {
            Some(name) => name.clone(),
            None => self.finish(*self.materials.get(&base).ok_or("unknown building material")?)?.to_owned(),
        };
        // What it is built of and how thick, as nothing in the file names it.
        let (what, title) = match (&wall_section, composite, &beam_section) {
            (Some(profile), _, _) => (format!("{kind} {} {size} {base}", profile.name), format!("{} {size}", profile.name)),
            (_, Some(c), _) => (format!("{kind} composite {} {plumb}", c.index), c.name.clone()),
            (_, _, Some(profile)) => {
                (format!("beam section {base} {:?}", profile.outline), profile.name.clone().unwrap_or_else(|| format!("{mat} {size}")))
            }
            _ if !column_steps.is_empty() => {
                (format!("column {size} {base} {column_steps:?}"), format!("{mat} {size} × {}", column_steps.len() + 1))
            }
            _ => (format!("{kind} {section}{size} {base}"), format!("{mat} {section}{size}")),
        };
        let name = self.type_name(kind, &what, &title);
        if !self.types.contains_key(&what) {
            let mut ty = json!({"category":kind,"name":name});
            if !column_steps.is_empty() {
                ty["steps"] = json!(column_steps);
            }
            if kind == "floor" {
                ty["tangent_arcs"] = json!(true);
            }
            if let Some(profile) = wall_section {
                ty["wall_section"] = json!(profile);
            }
            if let Some(profile) = beam_section {
                ty["shape"] = json!("outline");
                ty["outline"] = json!(profile.outline);
            }
            if let Some(c) = composite {
                let mut layers = Vec::with_capacity(c.skins.len());
                for skin in &c.skins {
                    let name = match self.building_names.get(&skin.material) {
                        Some(name) => name,
                        None => self
                            .surfaces
                            .get(self.materials.get(&skin.material).ok_or("missing composite skin material")?)
                            .ok_or("missing composite skin surface")?,
                    };
                    layers.push(json!({"function":skin.function,"material":name,"thickness":round(skin.thickness * plumb)}));
                }
                ty["layers"] = json!(layers);
            } else if dims.len() == 1 {
                ty["layers"] = json!([{"function":"structure","material":mat,"thickness":dims[0]}]);
            } else {
                ty["width"] = json!(dims[0]);
                ty["depth"] = json!(dims[1]);
                if circular {
                    ty["round"] = json!(true);
                    // The AC27 circular section is measured on its chords,
                    // including in net volume and subtractions from slabs.
                    if kind == "column" {
                        ty["sides"] = json!(28);
                    }
                }
                if matches!(kind, "beam" | "column") {
                    ty["material"] = json!(mat);
                }
            }
            construct(&mut self.session, "type", &ty)?;
            self.types.insert(what, name.clone());
        }
        p["type"] = json!(name);
        let reply = match construct(&mut self.session, kind, &p) {
            Err(error) if kind == "floor" && p.get("sketch").is_some() => {
                let Some(region) = slab_vertices(&p["sketch"]) else { return Err(error) };
                p.as_object_mut().ok_or("floor profile")?.remove("sketch");
                p["boundary"] = json!(region.outer);
                p["openings"] = json!(region.holes);
                let reply = construct(&mut self.session, kind, &p)?;
                self.report.partial(id, "slab arcs represented by chords at the original contour precision");
                reply
            }
            other => other?,
        };
        if let Some(shape) = roof_shape {
            roofs::identify_shaped(&mut self.session, &reply, id, shape)?;
        } else if !wall_vertices.is_empty() {
            identify_checked(&mut self.session, &reply, id, |m, key| {
                let Some(openarchistudio_core::model::Element::Wall(w)) = m.elements.get_mut(key) else {
                    return Err("missing polygonal wall".into());
                };
                w.plan_vertex_keys = wall_vertices;
                m.check_import_element(key)
            })?;
        } else {
            identify(&mut self.session, &reply, id)?;
        }
        if kind == "wall" {
            if let Some(pen) = wall_cut_pen {
                self.session.model_mut().project_layers.symbols.entry(native_guid(id)).or_default().fill_pen = Some(pen);
            }
            let [x, y, u, w] = match wall_axis {
                Some(axis) => axis,
                None => v.point(wall_start(v)?)?,
            };
            self.walls.insert(
                id,
                Wall {
                    id: reply["ids"][0].clone(),
                    level: floor,
                    length: hosting.as_ref().map_or_else(|| (x - u).hypot(y - w), |axis| (axis.ends[1] - axis.ends[0]).length()),
                    offsets: hosting.map(|axis| axis.offsets).unwrap_or_default(),
                    reversed,
                    base_offset: wall_base,
                },
            );
        }
        if kind == "column" && finishes.is_empty() {
            finishes.push(("all", self.materials[&base]));
        }
        let shared = finishes.len() == 3 && finishes.iter().all(|x| x.1 == finishes[0].1);
        if shared {
            finishes.truncate(1);
        }
        for (face, surface) in finishes {
            if let Some(material) = self.surfaces.get(&surface) {
                let target = if kind == "wall" { &reply["ids"][0] } else { &reply["id"] };
                let mut args = json!({"id":target,"material":material});
                if !shared && face != "all" {
                    args["face"] = json!(face);
                }
                if let Err(e) = construct(&mut self.session, "paint", &args) {
                    self.report.partial(id, &e);
                }
            } else {
                self.report.partial(id, "unknown finish");
            }
        }
        Ok(())
    }
    /// The type of `category` made for `what`, else the name for a new one: `title`, numbered where another has it.
    fn type_name(&self, category: &str, what: &str, title: &str) -> String {
        if let Some(name) = self.types.get(what) {
            return name.clone();
        }
        let there = self.session.model.type_names(category);
        let taken = |n: &str| there.contains(&n);
        if !taken(title) {
            return title.to_owned();
        }
        (2..).map(|i| format!("{title} ({i})")).find(|n| !taken(n)).unwrap_or_default()
    }

    // The local baseline belongs to the walking line. The plane origin
    // can lie well inside the flight and is not the first riser.
    fn straight_stair(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let n = v.int(6128)?;
        let width = v.mm(6099)?;
        let rise = v.mm(6107)?;
        let tread = v.mm(6140)?;
        let [x, y, z] = v.point(6161)?;
        let [u, w, a, b] = v.point(2989)?;
        let (xx, xy, yx, yy) = (v.number(6185)?, v.number(6193)?, v.number(6209)?, v.number(6217)?);
        require(
            (2..=256).contains(&n)
                && rise > 0.
                && tread > 0.
                && (v.mm(6132)? * n as f64 - rise).abs() < 0.5
                && (a - u).abs() < 0.1
                && (b - w - tread * n as f64).abs() < 0.5
                && (xx.hypot(xy) - 1.).abs() < 1e-6
                && (yx.hypot(yy) - 1.).abs() < 1e-6
                && (xx * yy - xy * yx - 1.).abs() < 1e-6,
            "unsupported stair baseline",
        )?;
        let start = [x + u * xx + w * yx, y + u * xy + w * yy];
        let angle = yy.atan2(yx).to_degrees();
        let level = &self.levels[&floor];
        let flight = stair_components::Flight {
            count: n,
            width,
            going: tread,
            each: rise / n as f64,
            start: [start[0], start[1], level.elevation + z],
            axis: [yx, yy],
        };
        let mut params = json!({
            "level":native_guid(level.source),"base_offset":-z,"height":rise,"width":width,
            "riser":flight.each,"tread":tread,"start":start,"angle":angle,"railings":false
        });
        let reason = if let Some(name) = stair_components::type_for(self, id, flight)? {
            params["type"] = json!(name);
            if self.session.model.types.stair.get(&name).is_some_and(|t| t.free_waist) {
                "straight monolithic flight with a terminal tread, simplified joints and finishes"
            } else {
                "straight flight with paired stringers, terminal tread and simplified nosings, joints, profiles and finishes"
            }
        } else {
            "straight flight, standard supports and nosings"
        };
        let reply = construct(&mut self.session, "stair", &params)?;
        identify(&mut self.session, &reply, id)?;
        self.report.partial(id, reason);
        Ok(())
    }

    fn railing(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let mut path = Vec::new();
        let mut offsets = Vec::new();
        let nodes = self.db.many(v, "railing-node");
        let list = railing::placements(v, railing::NODES, &nodes)?;
        for &node in list {
            let key = self.db.link(self.db.get(node), "railing-point")?;
            let [x, y, z] = self.db.get(key).point(49)?;
            path.push([x, y]);
            offsets.push(z);
        }
        require(path.len() >= 2, "missing railing path")?;
        let mut params = json!({"level":native_guid(self.levels[&floor].source),"path":path,"node_offsets":offsets});
        let ids = self.db.many(v, "railing-segment");
        let mut edits = Vec::new();
        let reason = match railing::uniform_height(v, path.len(), &ids, |key| self.db.get(key)) {
            Ok(h) => {
                let segments = railing::placements(v, railing::LIST, &ids)?;
                let level = self.levels[&floor].elevation;
                let line = path.iter().zip(&offsets).map(|(&[x, y], &z)| (openarchistudio_core::geom::P2(x, y), z + level)).collect();
                if let Some(row) = railing::panels::import(self, list, segments, line, h)? {
                    params["type"] = json!(row.name);
                    edits = row.edits;
                    row.note
                } else if let Some(name) = railing::component_type(self, list, segments, &path, &offsets, h)? {
                    params["type"] = json!(name);
                    "original reference line, segment height, rail sections and upright pattern; simplified joints, finishes and vertical connections"
                } else {
                    params["type"] = json!(railing::type_for(&mut self.session, h)?);
                    "original reference line and segment height with standard posts and handrails"
                }
            }
            Err(_) => "original reference line with standard height, posts and handrails",
        };
        let reply = construct(&mut self.session, "railing", &params)?;
        if !edits.is_empty() {
            let key = reply["ids"][0].as_u64().ok_or("missing railing")?;
            let Some(openarchistudio_core::model::Element::Railing(rail)) = self.session.model_mut().elements.get_mut(key) else {
                return Err("missing railing".into());
            };
            rail.parts = edits;
        }
        identify(&mut self.session, &reply, id)?;
        self.report.partial(id, reason);
        Ok(())
    }
    fn stair(&mut self, id: Id, v: Data<'_>, floor: i32) -> Result<()> {
        let count = self.db.many(v, "riser").len();
        let treads = self.db.many(v, "tread").len();
        if count == treads + 1 {
            return stair_components::sketch::import(self, id, floor);
        }
        require((4..=256).contains(&count) && count.is_multiple_of(2) && count == treads, "stair runs")?;
        let n = count / 2;
        let [dx, dy] = v.point(9903)?;
        let (width, step) = (v.mm(10031)?, v.mm(2620)?);
        let x1 = dx + v.mm(3325)? - width / 2.;
        let x2 = dx + v.mm(3357)? - width / 2.;
        let y0 = dy + v.mm(3333)?;
        let y1 = y0 + (n - 1) as f64 * step;
        let yl = dy + v.mm(3349)? + width / 2.;
        let mut sketch = Vec::new();
        for j in 0..count {
            let (x, y) = if j < n { (x1, y0 + j as f64 * step) } else { (x2, y1 - (j - n) as f64 * step) };
            let y = (y * 1e4).round() / 1e4;
            sketch.push(json!({"riser":[[x,y],[x+width,y]]}));
        }
        sketch[n - 1]["outline"] = json!([[x1, y1], [x2 + width, y1], [x2 + width, yl], [x1, yl]]);
        let top = &self.levels.get(&(floor + 1)).ok_or("missing upper storey")?.name;
        let reply = construct(
            &mut self.session,
            "stair",
            &json!({"level":native_guid(self.levels[&floor].source),"top_level":top,"sketch":sketch,"width":width,"railings":false}),
        )?;
        identify(&mut self.session, &reply, id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dimension_sources_report_distinguishes_unresolved_fixed_and_shared_broken_witnesses() {
        use openarchistudio_core::ids::Guid;
        use openarchistudio_core::model::{DimKind, DimensionWitnessSource, Element};
        let mut m = Model::new("Witness report");
        let (source, record, slab) = (Guid::new(), Guid::new(), Guid::new());
        let keys = [Guid::new(), Guid::new(), Guid::new(), Guid::new()];
        let evidence = [
            Some(DimensionWitnessSource::MissingElement { reference: record, recorded: None }),
            Some(DimensionWitnessSource::MissingVertex { element: slab, vertex: 17, reference: None }),
            Some(DimensionWitnessSource::Independent),
            None,
        ];
        let mut ids = Vec::new();
        for i in 0..3 {
            let points = [[i * 200, 0, 0], [(i + 1) * 200, 0, 0]];
            let dimension = serde_json::from_value(json!({
                "view":m.guid(100000), "type":m.dimension_type_for_new(DimKind::Aligned),
                "refs":[{"at":points[0]}, {"at":points[1]}], "at":[0,200,0],
                "chain":{
                    "source":source, "witnesses":[keys[i],keys[i+1]], "origins":points,
                    "detached":i < 2, "witness_sources":[evidence[i],evidence[i+1]], "retained_measure":(i == 2).then_some(125.)
                }
            }))
            .unwrap();
            ids.push(m.insert(Element::Dimension3D(dimension)));
        }
        let report = Compatibility::dimensions(&m);
        assert_eq!(report["segments"], 3);
        assert_eq!(report["detached_segments"], 2);
        assert_eq!(report["retained_segments"], 1);
        assert_eq!(
            report["witnesses"],
            json!({
                "missing_source_element":1,"missing_slab_vertex":1,"fixed_point":1,"unresolved":1
            })
        );
        let missing = &report["missing"];
        assert_eq!(missing.as_object().unwrap().len(), 2);
        assert_eq!(missing[keys[0].to_string()]["source"], json!({"document_element":record}));
        assert_eq!(missing[keys[1].to_string()]["source"], json!({"element":slab,"vertex":17}));
        // Two different IDs in the source records are not a confirmed match.
        let Some(Element::Dimension3D(d)) = m.elements.get_mut(ids[1]) else { panic!("missing dimension") };
        d.chain.as_mut().unwrap().witness_sources[0] =
            Some(DimensionWitnessSource::MissingVertex { element: slab, vertex: 18, reference: None });
        let report = Compatibility::dimensions(&m);
        assert_eq!(report["witnesses"]["unresolved"], 2);
        assert!(report["missing"].get(keys[1].to_string()).is_none());
        use openarchistudio_core::{
            geom::P2,
            model::{DimensionHost, WitnessAttachment},
        };
        let host = Guid::new();
        let set = |m: &mut Model, i: usize, element, key| {
            let Some(Element::Dimension3D(d)) = m.elements.get_mut(ids[i]) else { panic!() };
            let c = d.chain.as_mut().unwrap();
            c.witness_sources[1 - i] = None;
            c.anchors[1 - i] = Some(DimensionHost {
                element,
                bounds: [[0.; 3]; 2],
                attachment: Some(WitnessAttachment::WallVertex { key, point: P2(200., 0.) }),
            });
        };
        set(&mut m, 0, host, 4);
        set(&mut m, 1, host, 4);
        assert_eq!(Compatibility::dimensions(&m)["witnesses"]["wall_vertex"], 1);
        set(&mut m, 1, host, 5);
        assert_eq!(Compatibility::dimensions(&m)["witnesses"]["unresolved"], 2);
        set(&mut m, 1, Guid::new(), 4);
        assert_eq!(Compatibility::dimensions(&m)["witnesses"]["unresolved"], 2);
    }

    #[test]
    fn dimension_sources_reopen_the_complete_report_without_the_source_project() {
        use openarchistudio_core::ids::Guid;
        use openarchistudio_core::model::{DimKind, DimensionSourceOwner, DimensionWitnessSource, Element};
        let mut m = Model::new("Detached sources");
        let (chain, owner, floor, a, b) = (Guid::new(), Guid::new(), Guid::new(), Guid::new(), Guid::new());
        let keys = [Guid::new(), Guid::new(), Guid::new()];
        let sources = [
            DimensionWitnessSource::MissingElement { reference: a, recorded: Some(DimensionSourceOwner::Object(owner)) },
            DimensionWitnessSource::MissingVertex { element: floor, vertex: 42, reference: Some(b) },
            DimensionWitnessSource::Independent,
        ];
        let mut ids = Vec::new();
        for i in 0..2 {
            let points = [[i * 200, 0, 0], [(i + 1) * 200, 0, 0]];
            let d = serde_json::from_value(json!({
                "view":m.guid(100000), "type":m.dimension_type_for_new(DimKind::Aligned),
                "refs":[{"at":points[0]}, {"at":points[1]}], "at":[0,200,0],
                "chain":{
                    "source":chain, "witnesses":[keys[i],keys[i+1]], "origins":points,
                    "detached":true, "witness_sources":[sources[i],sources[i+1]]
                }
            }))
            .unwrap();
            ids.push(m.insert(Element::Dimension3D(d)));
        }
        let report = Compatibility::dimensions(&m);
        let (reopened, warnings) = Model::read(&m.to_json().unwrap()).unwrap();
        assert!(warnings.is_empty());
        assert_eq!(report, Compatibility::dimensions(&reopened));
        assert_eq!(report["detached_segments"], 2);
        assert_eq!(report["witnesses"]["missing_slab_vertex"], 1);
        assert_eq!(
            report["missing"][keys[0].to_string()]["source"],
            json!({
                "document_element":a,"recorded_element":owner,"recorded_type":"object"
            })
        );
        assert_eq!(
            report["missing"][keys[1].to_string()]["source"],
            json!({
                "document_element":b,"element":floor,"vertex":42
            })
        );
        for &id in &ids {
            let element = reopened.elements.get(id).unwrap();
            assert!(element.refs().iter().all(|g| ![a, b, owner, floor].contains(g)));
            let Element::Dimension3D(d) = element else { panic!("no dimension") };
            let data = d.chain.as_ref().unwrap();
            assert!(data.detached);
            assert_eq!(data.anchors, [None, None]);
        }
        // Even when the owner and vertex agree, two projections are not proof of one source.
        let Some(Element::Dimension3D(d)) = m.elements.get_mut(ids[1]) else { panic!("no dimension") };
        d.chain.as_mut().unwrap().witness_sources[0] =
            Some(DimensionWitnessSource::MissingVertex { element: floor, vertex: 42, reference: Some(Guid::new()) });
        let inconsistent = Compatibility::dimensions(&m);
        assert_eq!(inconsistent["witnesses"]["unresolved"], 1);
        assert!(inconsistent["missing"].get(keys[1].to_string()).is_none());
    }

    #[test]
    fn large_sparse_project_checks_the_directory_and_can_cancel() {
        let file = tempfile::NamedTempFile::new().unwrap();
        file.as_file().set_len((128 << 20) + 1).unwrap();
        let progress = Progress::new();
        let error = records(file.path(), &progress).err().unwrap();
        assert!(error.contains("ROF FDB"), "{error}");
        progress.cancel();
        assert_eq!(records(file.path(), &progress).err().unwrap(), openarchistudio_core::progress::CANCELLED);
    }

    #[test]
    fn a_thin_slab_retains_four_vertices_and_the_external_guid() {
        let mut s = Session::new();
        let source = 0x78563412bc9af0de9123456789abcdef;
        let reply = construct(&mut s, "floor", &json!({"boundary":[[0,0],[600,0],[600,1],[0,1]],"offset":32})).unwrap();
        identify(&mut s, &reply, source).unwrap();
        let id = reply["id"].as_u64().unwrap();
        assert_eq!(s.model.guid(id).to_string(), "12345678-9abc-def0-9123-456789abcdef");
        let Some(openarchistudio_core::model::Element::Floor(f)) = s.model.elements.get(id) else { panic!("missing floor") };
        assert_eq!((f.boundary.len(), f.offset), (4, 32.));
        s.model.check().unwrap();
    }

    #[test]
    fn the_host_rejects_an_overlapping_import_without_losing_the_first_opening() {
        let mut s = Session::new();
        let wall = s.execute("wall", &json!({"points":[[0,0],[4000,0]],"height":5200})).unwrap()["ids"][0].clone();
        for (index, sill) in [0., 2600., 2500.].into_iter().enumerate() {
            let reply = construct(&mut s, "door", &json!({"wall":wall,"offset":2000,"sill":sill})).unwrap();
            let result = identify(&mut s, &reply, 0x78563412bc9af0de9123456789abcdef + index as u128);
            assert_eq!(result.is_ok(), index != 2, "{result:?}");
        }
        assert_eq!(s.model.rare("door").len(), 2);
        s.model.check().unwrap();
    }
}
