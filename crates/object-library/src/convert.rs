//! Translate known source operations into validated model input, never host code.
//! Unhandled geometry stops that script. A partial definition must be opted into.
use super::*;
use serde_json::{Value, json};
#[cfg(feature = "archicad")]
mod gdl;
#[cfg(feature = "archicad")]
mod host;
#[cfg(feature = "archicad")]
pub(super) mod options;
#[cfg(feature = "archicad")]
mod search;
#[cfg(feature = "archicad")]
mod selection;
#[cfg(feature = "archicad")]
pub(super) use gdl::{WALL_REVEAL, WALL_THICKNESS, bodies::placements};
#[cfg(feature = "archicad")]
pub(super) use host::{REVEAL, frame_depth};
#[cfg(feature = "archicad")]
use openarchistudio_oas::{MAX_FORMS, MAX_LOCALS, MAX_PARAMETERS as MAX_INPUTS, MAX_SYMBOLS};
/// Whether a mark is only there to hide or to hatch what others outline.
#[cfg(feature = "archicad")]
fn blank(mark: &Value) -> bool {
    mark["mask"] == true || mark["fill"][gdl::OUTLINED] == true
}
/// What a part's own dimensions are called.
#[cfg(feature = "archicad")]
const MAIN_SIZES: [&str; 4] = ["Width", "Depth", "Height", "ObjectZ"];
/// The most formulas named while a part is read. Most name what is never drawn.
#[cfg(feature = "archicad")]
const MAX_NAMES: usize = 32_768;
#[cfg(feature = "archicad")]
// Count the output from all model branches, including discarded replays.
// No buffer is reserved. The package, opcode and live form limits still apply.
const MAX_DEFINITION: usize = 32 << 20;
// Search several alternatives within the space of a single full replay.
// A much larger speculative tree can finish and then overflow the form
// count, forcing every visibility switch to be frozen at once.
#[cfg(feature = "archicad")]
const SEARCH_DEFINITION: usize = MAX_DEFINITION / 4;
const STATIC: &str = "static geometry at source defaults, no editable inputs";

#[derive(Debug, Serialize)]
pub struct Conversion {
    pub path: String,
    pub status: &'static str,
    pub issues: Vec<String>,
    /// Output inventory, distinct from the issues and from model validation.
    pub features: Value,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub definition: Option<Value>,
}

pub fn convert(catalog: &Catalog, entry: &Entry) -> Conversion {
    translated(catalog, entry, None).0
}

/// The scripts and the values of one placement of a part, and the inputs held in another placement of it.
pub(super) type Given<'a> = (source::Scripts, Option<&'a BTreeSet<String>>);

const UNREADABLE: &str = "the part could not be read";

fn failed(entry: &Entry, why: &str) -> Conversion {
    Conversion { path: entry.path.clone(), status: "unsupported", issues: vec![why.into()], features: json!({}), definition: None }
}

pub(super) fn worker() -> std::thread::Builder {
    std::thread::Builder::new().stack_size(64 << 20)
}

/// Already running on a worker with space for the nested script reader.
/// As for a single part, a failure belongs to this part alone.
pub(super) fn on_worker(catalog: &Catalog, entry: &Entry) -> Conversion {
    read_on_worker(catalog, entry, None, &mut Sections::default()).0
}

/// Proven outputs of a size replay. A hidden count is considered a
/// branch result only if the part's own settings never expose it.
#[cfg(feature = "archicad")]
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Derived {
    Cells,
    Dimension(&'static str),
    Count,
}

/// Script data and symbolic proofs for successive variants of a single part on one worker.
#[derive(Default)]
pub(super) struct Sections {
    #[cfg(feature = "archicad")]
    pub(super) workers: Option<std::sync::Arc<placed::Workers>>,
    #[cfg(feature = "archicad")]
    previous: Option<gdl::Reviews>,
    #[cfg(feature = "archicad")]
    questions: Option<std::rc::Rc<std::cell::RefCell<gdl::Questions>>>,
    /// Scalar fields that actually differ between tables of this revision.
    #[cfg(feature = "archicad")]
    pub(super) varying: BTreeSet<String>,
    /// Recovered inputs requiring an independent translation at other values.
    #[cfg(feature = "archicad")]
    pub(super) recovered: BTreeSet<String>,
    /// Discrete inputs that determine the shape of stored arrays.
    #[cfg(feature = "archicad")]
    pub(super) counters: BTreeMap<String, Value>,
    #[cfg(feature = "archicad")]
    pub(super) driven: BTreeMap<String, Derived>,
    /// Candidate assignments, checked against every table before publication.
    #[cfg(feature = "archicad")]
    pub(super) outputs: Option<gdl::outputs::Outputs>,
    /// Recompute a placement's own input bounds when trying the previous set
    /// of editable inputs. The bounds themselves are never inherited.
    #[cfg(feature = "archicad")]
    prove_bounds: bool,
    /// Names only. A second placement must establish its own VALUES again.
    #[cfg(feature = "archicad")]
    profiles: BTreeSet<String>,
}

#[cfg(feature = "archicad")]
impl Sections {
    pub(super) fn for_variants(count: usize) -> Self {
        Self { previous: (count > 1).then(gdl::Reviews::default), questions: (count > 1).then(Default::default), ..Self::default() }
    }
}

/// Already on a large-stack worker. Reading an instance must not spawn
/// a second thread per placement or lose the names held by the translation.
pub(super) fn read_on_worker(
    catalog: &Catalog,
    entry: &Entry,
    given: Option<Given>,
    sections: &mut Sections,
) -> (Conversion, BTreeSet<String>, BTreeSet<String>) {
    // Drop even a partially filled cache if a reader unwinds.
    // The local parser cache contains interior mutability. It crosses
    // this boundary by value and is returned only on success.
    let mut previous = std::panic::AssertUnwindSafe(std::mem::take(sections));
    match std::panic::catch_unwind(move || (read(catalog, entry, given, &mut previous), previous)) {
        Ok((made, saved)) => {
            *sections = saved.0;
            made
        }
        Err(_) => (failed(entry, UNREADABLE), BTreeSet::new(), BTreeSet::new()),
    }
}

/// A part as its library has it, or as `given`. With it, the names its scripts read and the inputs it holds.
///
/// Scripts call one another and nest as deep as they like within the limits, so they are read on a stack of a known size.
pub(super) fn translated(catalog: &Catalog, entry: &Entry, given: Option<Given>) -> (Conversion, BTreeSet<String>, BTreeSet<String>) {
    let rejected = |why: &str| (failed(entry, why), BTreeSet::new(), BTreeSet::new());
    std::thread::scope(|scope| {
        let work = worker().spawn_scoped(scope, || read(catalog, entry, given, &mut Sections::default()));
        match work.map(std::thread::ScopedJoinHandle::join) {
            Ok(Ok(made)) => made,
            Ok(Err(_)) => rejected(UNREADABLE),
            Err(_) => rejected("not enough memory to read the part"),
        }
    })
}

fn read(
    catalog: &Catalog,
    entry: &Entry,
    given: Option<Given>,
    _sections: &mut Sections,
) -> (Conversion, BTreeSet<String>, BTreeSet<String>) {
    #[cfg(feature = "archicad")]
    let placed = given.is_some();
    #[cfg(feature = "archicad")]
    let mut surface_tiles = None;
    let (given, like) = given.map_or((None, None), |(scripts, like)| (Some(scripts), like));
    #[cfg(not(feature = "archicad"))]
    let (kept, _) = (BTreeSet::new(), like);
    #[cfg(feature = "archicad")]
    let mut kept = BTreeSet::new();
    let mut issues = Vec::new();
    #[cfg(feature = "archicad")]
    let mut loaded = gdl::Loaded::with_reviews(_sections.previous.take());
    #[cfg(feature = "archicad")]
    loaded.workers.clone_from(&_sections.workers);
    #[cfg(feature = "archicad")]
    let mut stopped = [false; 2];
    #[cfg(feature = "archicad")]
    let mut omitted = 0usize;
    #[cfg(feature = "archicad")]
    let mut links = None;
    #[cfg(feature = "archicad")]
    let mut selection = None;
    #[cfg(feature = "archicad")]
    let mut surface = None;
    let result = (|| {
        let part = entry.part.as_ref().ok_or_else(|| entry.error.clone().unwrap_or_else(|| "missing part".into()))?;
        if !part.placeable {
            return Ok(None);
        }
        issues.extend(part.warnings.iter().cloned());
        if entry.source.as_os_str().is_empty()
            && let Some(data) = catalog.native.get(&entry.path)
        {
            return Ok(Some(data.clone()));
        }
        let scripts = given.map_or_else(|| source::load(entry), Ok)?;
        if let Some(text) = scripts.native {
            let value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
            return openarchistudio_oas::decode(value).map(Some);
        }
        #[cfg(not(feature = "archicad"))]
        {
            Err("expected native object".into())
        }
        #[cfg(feature = "archicad")]
        {
            surface = gdl::surfaces::declared(part, &scripts);
            let name = Path::new(&entry.path).file_stem().unwrap_or_default().to_string_lossy();
            // Placement can supply three schedule dimensions and a finish. An opening
            // also has its reveal depth and an empty opening can measure its reveals.
            let reserve = match (placed, part.is_opening()) {
                (true, true) => 6, // width, height, sill, reveal, finish and measurement
                (true, false) => 4,
                (false, true) => 3,
                (false, false) => 0,
            };
            let evidence = selection::Evidence::default();
            // An input a script needs the value of is held at its own instead.
            let draft = |held: &BTreeSet<String>| -> Result<Builder> {
                let mut builder = Builder::new();
                builder.evidence = evidence.clone();
                builder.opening = part.is_opening();
                builder.saw_textures = ((placed || catalog.trace_pictures) && !part.is_opening()).then_some(false);
                // Only attempts with the previous complete placement's controls
                // benefit from this cache. Keep speculative passes out of it.
                if like == Some(held) {
                    builder.shared.questions.clone_from(&_sections.questions);
                }
                builder.input_limit -= reserve;
                builder.shared.on = true;
                builder.limit *= 4;
                builder.data["name"] = json!(name);
                builder.data["category"] = json!("generic");
                if !part.guid.is_empty()
                    && part.guid.bytes().all(|c| c.is_ascii_hexdigit() || c == b'-')
                    && part.guid.bytes().any(|b| b != b'0' && b != b'-')
                {
                    builder.data["library_id"] = json!(format!("gsm.{}", part.guid));
                } else {
                    // A loose script has no vendor ID. Keep the same identity across
                    // machines and changes to preview scale or dimension overrides.
                    // Changed source requires explicit reconciliation on a name clash.
                    let id = openarchistudio_oas::revision(&json!([name, scripts.by_role]));
                    builder.data["library_id"] = json!(format!("source.{id}"));
                }
                for (var, key) in dimensions(part) {
                    if let Some(mm) = part.sizes_mm.get(var) {
                        if held.contains(key) {
                            builder.fixed_size = true;
                            builder.vars.insert(var.to_lowercase(), (mm / 1000.).to_string());
                            continue;
                        }
                        builder.input(key, "length", json!(mm))?;
                        builder.vars.insert(var.to_lowercase(), format!("({key} / 1000)"));
                    }
                }
                if part.is_opening() {
                    host::inputs(&mut builder, part, held)?;
                }
                builder.vars.values.extend(scripts.constants.clone());
                // A scalar string used directly as lettering stays editable. Keep its value for
                // comparisons, macro selection and every other use outside the displayed text.
                for name in &scripts.names {
                    if !name.starts_with("ac_")
                        && !name.starts_with("glob_")
                        && name.len() <= 122
                        && name.chars().all(|c| c.is_alphanumeric() || c == '_')
                        && !held.contains(&format!("Input_{name}"))
                        && let Some(value) = scripts.constants.get(&format!("string:{name}"))
                        && value.chars().count() <= 256
                        && !value.chars().any(char::is_control)
                    {
                        builder.vars.insert(format!("\u{2}input:{name}"), format!("{name}\0{value}"));
                    }
                }
                builder.attributes(&scripts);
                builder.pens(&scripts, held)?;
                for (var, &(kind, x)) in &scripts.fields {
                    if builder.vars.contains_key(var) {
                        continue;
                    }
                    // The current dialog page and global response fields are context.
                    if var.starts_with("ac_") || var.starts_with("glob_") || var == gdl::access::CURRENT_PAGE {
                        if !var.starts_with("glob_") {
                            builder.vars.insert(var.clone(), if kind == "length" { x / 1000. } else { x }.to_string());
                        }
                        continue;
                    }
                    let key = format!("Input_{var}");
                    if held.contains(&key) {
                        builder.vars.insert(var.clone(), if kind == "length" { x / 1000. } else { x }.to_string());
                        continue;
                    }
                    let value = match kind {
                        "yesno" => json!(x != 0.),
                        "integer" => json!(x as i64),
                        _ => json!(x),
                    };
                    builder.input(&key, kind, value)?;
                    builder.vars.insert(var.clone(), if kind == "length" { format!("({key} / 1000)") } else { key });
                }
                Ok(builder)
            };
            let opening_bounds = |builder: &mut Builder, held: &BTreeSet<String>, profiles: &BTreeSet<String>| -> Result<()> {
                let mut probe = draft(held)?;
                let selectors: BTreeSet<_> = profiles
                    .difference(held)
                    .filter(|name| {
                        name.strip_prefix("Input_").and_then(|key| scripts.fields.get(key)).is_some_and(|(kind, _)| *kind == "integer")
                    })
                    .cloned()
                    .collect();
                if !selectors.is_empty() {
                    // Establish the candidate selector's VALUES without
                    // relying on its own branches. It must still declare
                    // exactly that domain when made editable.
                    let mut fixed = draft(&held.union(&selectors).cloned().collect())?;
                    let (initial, _) = gdl::lists::told(catalog, &loaded, entry, &scripts, &mut fixed, gdl::lists::Mode::Values);
                    let mut settings = builder.data.clone();
                    dress(&mut settings, &scripts, dimensions(part), &initial);
                    let mut limits = InputLimits::read(&settings);
                    limits.choices.retain(|name, _| selectors.contains(name));
                    if limits.choices.len() == selectors.len() {
                        limits.profile = true;
                        limits.bounds.clear();
                        probe.shared.use_limits(Some(limits.into()));
                    }
                }
                // Replay the selected placement's sizing settings exactly
                // as the dialog will. A lost bound must reject the new field.
                probe.size_trial = !profiles.is_empty() && builder.size_trial;
                let mode = if profiles.is_empty() { gdl::lists::Mode::Values } else { gdl::lists::Mode::Bounds };
                let (lists, _) = gdl::lists::told(catalog, &loaded, entry, &scripts, &mut probe, mode);
                let mut settings = builder.data.clone();
                dress(&mut settings, &scripts, dimensions(part), &lists);
                let mut limits = InputLimits::read(&settings);
                limits.choices.retain(|name, _| selectors.contains(name));
                if !selectors.is_empty() && probe.shared.limits.as_ref().is_none_or(|fixed| fixed.choices != limits.choices) {
                    return Err("unavailable row selector".into());
                }
                limits.profile = !profiles.is_empty();
                // A formula evaluated at today's size is not a bound. The
                // section may have its own explicit, open-ended lower bound.
                limits.bounds.retain(|name, span| {
                    matches!(name.as_str(), "Width / 1000" | "Height / 1000")
                        || name.starts_with("Input_") && !name.contains(' ')
                        || *span == (0., f64::INFINITY) && name.strip_suffix(" / 1000").is_some_and(|s| profiles.contains(s))
                });
                if !limits.bounds.is_empty() || limits.profile {
                    builder.shared.use_limits(Some(std::rc::Rc::new(limits)));
                }
                Ok(())
            };
            let sizing = placed && part.is_opening() && host::delegates_sizes(&scripts);
            let large_plan = std::cell::OnceCell::new();
            let run = |held: BTreeSet<String>, probe: bool, require_both: bool, structure: Option<search::Structure>| {
                let draw = |fixed: &BTreeSet<String>, compact| {
                    let (mut builder, mut notes) = (draft(fixed)?, Vec::new());
                    if !require_both && like != Some(fixed) && !builder.is_empty("parameters") {
                        builder.byte_limit = SEARCH_DEFINITION;
                    }
                    builder.lettering.compact = compact;
                    builder.branch_probe = probe;
                    builder.deferred_projection = Some(false);
                    // Resolve nested intersections on the selected inputs. Freezing
                    // more controls just to simplify the cutter can lose a view.
                    builder.defer_intersections = true;
                    if sizing {
                        builder.counts.clone_from(&structure);
                    } else {
                        builder.shape.clone_from(&structure);
                    }
                    builder.require_both = require_both;
                    if _sections.prove_bounds && like == Some(fixed) {
                        opening_bounds(&mut builder, fixed, &_sections.profiles)?;
                    }
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut builder, &mut notes, false)?;
                    Ok::<_, String>((builder, attempt, notes))
                };
                let mut held = held;
                let (mut builder, mut attempt, mut notes) = draw(&held, false)?;
                let mut budget = builder.text_budget(&attempt.depth);
                if let Some((_, _, Some(preset))) = &budget {
                    let mut fixed = held.clone();
                    fixed.insert(preset.clone());
                    let (retry, view, messages) = draw(&fixed, false)?;
                    if view.stopped.iter().filter(|v| **v).count() <= attempt.stopped.iter().filter(|v| **v).count()
                        && retry.has_geometry()
                        && !retry.is_empty("symbols")
                        && !search::exceeds_model(&retry)
                    {
                        budget = retry.text_budget(&view.depth);
                        (builder, attempt, notes, held) = (retry, view, messages, fixed);
                    }
                }
                if let Some((compact, extra, _)) = budget {
                    let fixed = held.union(&extra).cloned().collect();
                    let (retry, view, mut messages) = draw(&fixed, compact)?;
                    if view.stopped.iter().filter(|v| **v).count() <= attempt.stopped.iter().filter(|v| **v).count() && retry.has_geometry()
                    {
                        if !extra.is_empty() {
                            messages.push(format!(
                                "symbol text: {} lettering inputs kept at source values for the {} input limit",
                                extra.len(),
                                builder.input_limit
                            ));
                        }
                        (builder, attempt, notes) = (retry, view, messages);
                    }
                }
                // A failed nested plan replay restores the prefix and its
                // size. Remember only the first rejected input set, never
                // its marks, and never retry each branch at the full limit.
                if !placed
                    && like.is_none()
                    && !probe
                    && !require_both
                    && builder.plan_overflow
                    && builder.is_empty("forms")
                    && attempt.stopped == [false, true]
                {
                    large_plan.get_or_init(|| held.clone());
                }
                Ok(search::Found { builder, attempt, notes, held })
            };
            let whole = draft(&BTreeSet::new())?;
            let (pens, names) = whole.inputs(|_| true).into_iter().partition::<Vec<_>, _>(|name| whole.pens.contains(name));
            let count = names.len();
            if part.parameters.is_some_and(|n| n as usize > count + pens.len()) {
                issues.push("additional source parameters require mapping".into());
            }
            let exceeds_model = search::exceeds_model;
            let mut selected = if sizing {
                search::opening_counts(&run, &names, &pens, like)?
            } else {
                search::solve(&run, &names, &pens, like, placed, &loaded)?
            };
            // A large drawing may have no cheaper topology. The winning
            // inputs can spend the full allowance once, without restarting
            // the search or mixing geometry from two executions.
            if selected.builder.byte_limit < MAX_DEFINITION
                && selected.attempt.stopped.contains(&true)
                && (selected.builder.size > selected.builder.byte_limit
                    || selected.notes.iter().any(|note| note.ends_with("generated definition too large")))
                && let Ok(next) = run(selected.held.clone(), false, true, None)
                && search::complete_replay(&selected, &next)
            {
                selected = next;
            } else if let Some(trial) = large_plan.get() {
                selected = search::retry_plan(&|held| run(held, false, true, None), selected, trial);
            }
            let arrays = placed
                && !part.is_opening()
                && scripts.constants.keys().any(|key| key.starts_with("array:"))
                && scripts.by_role.get("VLSC").is_some_and(|s| s.contains('['));
            if sizing || arrays {
                let compact = selected.builder.lettering.compact;
                use search::SizeReplay;
                let limits = selected.builder.shared.limits.clone();
                let previous = selected.builder.size_trial;
                let retry = |held: BTreeSet<String>, mode: SizeReplay| {
                    let (mut builder, mut notes) = (draft(&held)?, Vec::new());
                    builder.size_trial = mode != SizeReplay::Reference || previous;
                    builder.profile_trial = mode == SizeReplay::Profiles;
                    if mode == SizeReplay::Reference {
                        builder.shared.use_limits(limits.clone());
                    }
                    builder.deferred_projection = matches!(mode, SizeReplay::Draft | SizeReplay::Profiles).then_some(false);
                    builder.require_both = true;
                    builder.lettering.compact = compact;
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut builder, &mut notes, false)?;
                    Ok(search::Found { builder, attempt, notes, held })
                };
                selected = search::follow_sizes(&retry, selected, part);
                if part.is_opening() && (loaded.words.borrow().contains("put") || loaded.words.borrow().contains("rotz")) {
                    selected = search::follow_profiles(&retry, selected, part);
                }
            }
            // A buffer length or closing edge may only be ambiguous outside
            // the part's declared inputs. Give the selected set one more pass
            // with exactly the constraints that will reach the editor.
            if selected.attempt.stopped == [true, false]
                && selected.notes.iter().any(|note| {
                    ["dynamic vertex count", "dynamic closing arc", "group of a cut intersection"]
                        .iter()
                        .any(|reason| note.ends_with(reason))
                })
                && let (Ok(mut next), Ok(mut probe)) = (draft(&selected.held), draft(&selected.held))
            {
                let (lists, _) = gdl::lists::told(catalog, &loaded, entry, &scripts, &mut probe, gdl::lists::Mode::Values);
                let mut settings = next.data.clone();
                dress(&mut settings, &scripts, dimensions(part), &lists);
                next.shared.use_limits(Some(std::rc::Rc::new(InputLimits::read(&settings))));
                next.lettering.compact = selected.builder.lettering.compact;
                next.size_trial = selected.builder.size_trial;
                next.require_both = true;
                next.deferred_projection = Some(false);
                let mut notes = Vec::new();
                if let Ok(view) = gdl::translate(catalog, &loaded, entry, &scripts, &mut next, &mut notes, false)
                    && !view.stopped.contains(&true)
                    && view.depth == selected.attempt.depth
                    && view.stored == selected.attempt.stored
                    && view.dialog == selected.attempt.dialog
                    && !exceeds_model(&next)
                    && !next.is_empty("forms")
                    && ["forms", "symbols"]
                        .iter()
                        .all(|&key| next.data[key].as_array().map(Vec::len) >= selected.builder.data[key].as_array().map(Vec::len))
                    && search::keeps_plan(&selected.builder, &next)
                    && search::keeps_view_controls(&selected.builder, &next)
                {
                    selected = search::Found { builder: next, attempt: view, notes, held: selected.held };
                }
            }
            // An unbounded FOR may still draw a useful additional case. Only
            // try it after selection, never while ranking or holding inputs.
            if selected.attempt.stopped == [true, false]
                && !selected.builder.is_empty("forms")
                && (selected.builder.data["plan_forms"] == 0 || selected.builder.data["plan_forms"].is_string())
                && selected.notes.iter().any(|note| note.starts_with("3DSC:") && note.ends_with("dynamic loop bound"))
                && let (Ok(next), Ok(mut probe)) = (draft(&selected.held), draft(&selected.held))
            {
                let mut cases = gdl::lists::loop_cases(catalog, &loaded, entry, &scripts, &mut probe);
                let used = selected.builder.used();
                for param in next.data["parameters"].as_array().into_iter().flatten() {
                    if param["kind"] == "yesno"
                        && param["value"] == false
                        && let Some(key) = param["name"].as_str()
                        && !used.contains(key)
                    {
                        cases.inactive.insert(key.to_owned());
                    }
                }
                let attempt = |mut next: Builder, cases: gdl::lists::LoopCases| -> Option<search::Found> {
                    next.loop_cases = Some(Box::new(cases));
                    next.lettering.compact = selected.builder.lettering.compact;
                    next.size_trial = selected.builder.size_trial;
                    next.deferred_projection = Some(false);
                    let mut notes = Vec::new();
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut next, &mut notes, false).ok()?;
                    Some(search::Found { builder: next, attempt, notes, held: selected.held.clone() })
                };
                if let Some(first) = attempt(next, cases.clone()) {
                    let retry = first.builder.loop_cases.as_ref().is_some_and(|trial| trial.needs_contours);
                    let mut best = search::loop_extension(&selected, first);
                    // A conditional contour may improve the tail of a loop.
                    // It may not restrict bodies already available without it.
                    cases.try_contours = true;
                    if retry
                        && let Ok(next) = draft(&selected.held)
                        && let Some(next) = attempt(next, cases)
                        && let Some(extra) = search::contour_extension(&selected, best.as_ref().unwrap_or(&selected), next)
                    {
                        best = Some(extra);
                    }
                    if let Some(candidate) = best {
                        selected = candidate;
                    }
                }
            }
            // Only the first placement of a revision has this evidence. Retry
            // the complete views before optional texture passes. Never transfer
            // a proof relying on the original placement's restricted domain.
            // Even a single placement may have a repeated pattern. A declared
            // integer range supplies candidates, never a replacement count.
            let rows = placed
                && like.is_none()
                && !selected.attempt.stopped.contains(&true)
                && selected.builder.data["forms"].as_array().is_some_and(|forms| forms.iter().any(|f| f.get("repeat").is_some()))
                && whole.data["parameters"].as_array().is_some_and(|params| {
                    params.iter().any(|p| p["kind"] == "integer" && p["name"].as_str().is_some_and(|k| selected.held.contains(k)))
                });
            // Nominal sizes are stored on the part and host separately from
            // the scalar table. They can be editable even when every instance
            // has the same size, or when there is only one placement.
            let newly_fixed = |name: &str| selected.held.contains(name) && like.is_none_or(|prior| !prior.contains(name));
            let nominal = placed && MAIN_SIZES.iter().any(|name| newly_fixed(name));
            // The wall record also supplies the frame setback. Two otherwise
            // identical placements can differ only in this dimension.
            let setback = placed && part.opening.as_ref().is_some_and(|o| o.reveal_mm.is_some()) && newly_fixed(host::REVEAL);
            if (rows || nominal || setback || !_sections.varying.is_empty()) && selected.builder.shared.limits.is_none() {
                let mut differing = std::mem::take(&mut _sections.varying);
                let mut profiles = BTreeMap::new();
                if rows && let Ok(mut probe) = draft(&selected.held) {
                    let (lists, _) = gdl::lists::told(catalog, &loaded, entry, &scripts, &mut probe, gdl::lists::Mode::Values);
                    for (name, list) in lists {
                        if part.is_opening()
                            && let Some(&(kind, value)) = scripts.fields.get(&name)
                        {
                            if kind == "length" && value > 0. && list.range == Some([Some(0.), None]) && list.expressions == [None, None] {
                                profiles.insert(name.clone(), true);
                            } else if kind == "integer" && InputLimits::selector(&list, value) {
                                profiles.insert(name.clone(), false);
                            }
                        }
                        if let Some([Some(min), _]) = list.range
                            && matches!(min, 0. | 1.)
                            && scripts.fields.get(&name).is_some_and(|&(kind, value)| kind == "integer" && (min..=256.).contains(&value))
                        {
                            differing.insert(name);
                        }
                    }
                }
                differing.retain(|name| loaded.words.borrow().contains(name));
                let sizes = dimensions(part);
                let mut changed: BTreeSet<_> = differing
                    .into_iter()
                    .map(|name| {
                        sizes
                            .iter()
                            .find(|(raw, _)| raw.eq_ignore_ascii_case(&name))
                            .map_or_else(|| format!("Input_{name}"), |(_, input)| (*input).to_owned())
                    })
                    .collect();
                if nominal {
                    changed.extend(MAIN_SIZES.iter().map(|name| (*name).to_owned()));
                }
                if setback {
                    changed.insert(host::REVEAL.to_owned());
                }
                let compact = selected.builder.lettering.compact;
                let size_trial = selected.builder.size_trial;
                let profile_trial = selected.builder.profile_trial;
                let intersections = selected.builder.defer_intersections;
                let retry = |held: BTreeSet<String>, steps: usize, active: &BTreeSet<String>| {
                    let (mut builder, mut notes) = (draft(&held)?, Vec::new());
                    builder.size_trial = size_trial;
                    builder.profile_trial = profile_trial || nominal && part.is_opening();
                    builder.defer_intersections = intersections;
                    builder.deferred_projection = Some(false);
                    builder.require_both = true;
                    builder.lettering.compact = compact;
                    builder.limit = builder.limit.min(steps);
                    // Count settings can select a branch of a profile whose
                    // direction depends on the opening's allowed dimensions.
                    if (rows || nominal || setback) && part.is_opening() {
                        opening_bounds(&mut builder, &held, active)?;
                    }
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut builder, &mut notes, false)?;
                    Ok(search::Found { builder, attempt, notes, held })
                };
                _sections.recovered =
                    search::varying_inputs(&|held, steps| retry(held, steps, &BTreeSet::new()), &mut selected, &whole, &changed, part);
                if !profiles.is_empty() && !_sections.recovered.is_empty() && _sections.profiles.is_empty() {
                    let names = loaded.row_profiles(&selected.builder, &_sections.recovered, &profiles);
                    let active = names.iter().filter(|name| selected.held.contains(*name)).cloned().collect();
                    _sections.profiles = search::row_profiles(&|held, steps| retry(held, steps, &active), &mut selected, part, names);
                    _sections.recovered.extend(_sections.profiles.iter().cloned());
                }
                _sections.prove_bounds = !_sections.recovered.is_empty() && selected.builder.shared.limits.is_some();
            }
            // Extra axes must never compete with a shape for the size budget
            // or change which controls stay editable. Try once with exactly the
            // selected controls. Discard the pass unless it only adds mappings.
            if selected.builder.deferred_projection == Some(true)
                && !selected.attempt.stopped.contains(&true)
                && !exceeds_model(&selected.builder)
                && let Ok(mut next) = draft(&selected.held)
            {
                let mut notes = Vec::new();
                next.shared.use_limits(selected.builder.shared.limits.clone());
                next.lettering.compact = selected.builder.lettering.compact;
                next.size_trial = selected.builder.size_trial;
                next.profile_trial = selected.builder.profile_trial;
                next.require_both = true;
                if let Ok(view) = gdl::translate(catalog, &loaded, entry, &scripts, &mut next, &mut notes, false)
                    && !view.stopped.contains(&true)
                    && view.depth == selected.attempt.depth
                    && view.stored == selected.attempt.stored
                    && view.dialog == selected.attempt.dialog
                    && !exceeds_model(&next)
                    && gdl::adds_projections(&selected.builder, &next)
                {
                    selected.notes.retain(|note| !note.starts_with("texture mapping: ") && note != "texture coordinates require mapping");
                    selected.notes.extend(notes);
                    selected.builder = next;
                }
            }
            // Optional pictures must not cost any geometry or editable controls.
            // Trace the selected surfaces only on a complete object.
            if selected.builder.saw_textures == Some(true)
                && !selected.attempt.stopped.contains(&true)
                && !exceeds_model(&selected.builder)
                && let Ok(mut next) = draft(&selected.held)
            {
                next.tiles = Some(Box::default());
                next.shared.use_limits(selected.builder.shared.limits.clone());
                next.lettering.compact = selected.builder.lettering.compact;
                next.size_trial = selected.builder.size_trial;
                next.profile_trial = selected.builder.profile_trial;
                next.deferred_projection = selected.builder.deferred_projection.map(|_| false);
                next.require_both = true;
                if let Ok(view) = gdl::translate(catalog, &loaded, entry, &scripts, &mut next, &mut Vec::new(), false)
                    && !view.stopped.contains(&true)
                    && view.depth == selected.attempt.depth
                    && view.stored == selected.attempt.stored
                    && view.dialog == selected.attempt.dialog
                    && !exceeds_model(&next)
                {
                    surface_tiles = gdl::tiles::plan(&selected.builder, next);
                }
            }
            let offset = if placed && part.is_opening() {
                let prior = &selected.builder;
                let compact = prior.lettering.compact;
                let size_trial = prior.size_trial;
                let profile_trial = prior.profile_trial;
                let projection = prior.deferred_projection.map(|_| false);
                let limits = prior.shared.limits.clone();
                let intersections = prior.defer_intersections;
                let retry = |held: BTreeSet<String>| {
                    let (mut builder, mut notes) = (draft(&held)?, Vec::new());
                    builder.size_trial = size_trial;
                    builder.profile_trial = profile_trial;
                    builder.deferred_projection = projection;
                    builder.shared.use_limits(limits.clone());
                    builder.defer_intersections = intersections;
                    builder.require_both = true;
                    builder.lettering.compact = compact;
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut builder, &mut notes, false)?;
                    Ok(search::Found { builder, attempt, notes, held })
                };
                search::restore_offset(&retry, &mut selected, &loaded)
            } else {
                None
            };
            // Some openings keep both dimensions equal whichever one is edited.
            // Check this once, after the controls and both drawings are settled.
            let pair = |selected: &search::Found| {
                let retry = || -> Result<search::Found> {
                    let mut builder = draft(&selected.held)?;
                    builder.size_trial = true;
                    builder.profile_trial = selected.builder.profile_trial;
                    builder.bind_view_settings = selected.builder.bind_view_settings;
                    builder.require_both = true;
                    builder.shared.use_limits(selected.builder.shared.limits.clone());
                    builder.lettering.compact = selected.builder.lettering.compact;
                    let mut notes = Vec::new();
                    let attempt = gdl::translate(catalog, &loaded, entry, &scripts, &mut builder, &mut notes, false)?;
                    Ok(search::Found { builder, attempt, notes, held: selected.held.clone() })
                };
                retry().ok().and_then(|next| search::linked_axes(part, selected, next))
            };
            let mut linked = if placed
                && part.is_opening()
                && !sizing
                && selected.attempt.stopped == [false; 2]
                && part.sizes_mm.get("A").is_some_and(|x| *x > 0. && Some(x) == part.sizes_mm.get("B"))
                && scripts.by_role.get("VLSC").is_some_and(|source| !source.trim().is_empty())
                && ["Width", "Height"].iter().all(|&name| !selected.held.contains(name))
            {
                pair(&selected)
            } else {
                None
            };
            // Bind display settings only after the editable controls are
            // settled. When just one projection stops, retry with its saved
            // values and keep the other live. Both attempts share one budget.
            let requested = selected.builder.asks_view_settings;
            if requested.contains(&true)
                && surface_tiles.is_none()
                && selected.attempt.stopped == [false; 2]
                && !selected.attempt.dialog
                && !exceeds_model(&selected.builder)
            {
                let mut bind = [true; 2];
                let mut left = selected.builder.limit;
                while left > 0 {
                    let Ok(mut next) = draft(&selected.held) else { break };
                    let prior = &selected.builder;
                    next.bind_view_settings = bind;
                    next.limit = next.limit.min(left);
                    next.size_trial = prior.size_trial;
                    next.profile_trial = prior.profile_trial;
                    next.deferred_projection = prior.deferred_projection.map(|_| false);
                    next.shared.use_limits(prior.shared.limits.clone());
                    next.defer_intersections = prior.defer_intersections;
                    next.lettering.compact = prior.lettering.compact;
                    next.require_both = true;
                    let mut notes = Vec::new();
                    let Ok(attempt) = gdl::translate(catalog, &loaded, entry, &scripts, &mut next, &mut notes, false) else { break };
                    if attempt.stopped.contains(&true) && requested == [true; 2] && bind == [true; 2] {
                        // A stopped model can skip the plan and report both
                        // as stopped. In that case try the plan on its own.
                        bind = if attempt.stopped[0] { [false, true] } else { [true, false] };
                        left = left.saturating_sub(next.steps);
                        continue;
                    }
                    if attempt.depth == selected.attempt.depth
                        && attempt.stored == selected.attempt.stored
                        && !attempt.dialog
                        && !next.too_many_inputs()
                        && next.data["view_bindings"].is_object()
                        && ["forms", "symbols"]
                            .iter()
                            .all(|&key| next.data[key].as_array().map_or(0, Vec::len) >= prior.data[key].as_array().map_or(0, Vec::len))
                    {
                        let actual = search::Found { builder: next, attempt, notes, held: selected.held.clone() };
                        if search::complete_replay(&selected, &actual) {
                            // Paired dimensions replace the final geometry. Never swap
                            // a live drawing for an earlier, fixed copy of its guards.
                            if linked.is_none() {
                                selected = actual;
                            } else if let Some(replacement) = pair(&actual) {
                                linked = Some(replacement);
                                selected = actual;
                            }
                        }
                    }
                    break;
                }
            }
            if requested.contains(&true) {
                match selected.builder.bind_view_settings {
                    [false, false] => issues.push("view options fixed at import for this object".into()),
                    [false, true] => issues.push("3D view options fixed at import for this object".into()),
                    [true, false] => issues.push("plan view options fixed at import for this object".into()),
                    [true, true] => {}
                }
            }
            let search::Found { mut builder, attempt, notes, held } = selected;
            for note in notes {
                if !issues.contains(&note) {
                    issues.push(note);
                }
            }
            kept.clone_from(&held);
            let held: BTreeSet<_> = held.into_iter().filter(|name| !whole.pens.contains(name)).collect();
            let count = count - held.len();
            stopped = attempt.stopped;
            if part.body_section.is_some() && !attempt.stored {
                if builder.data["forms"].as_array().is_some_and(Vec::is_empty)
                    && !part.is_opening()
                    && ["A", "B", "ZZYZX"].iter().all(|&key| part.sizes_mm.contains_key(key))
                {
                    match source::placed_forms(entry, part, &scripts) {
                        Ok(forms) => {
                            for mut form in forms {
                                let raw = form["material"].as_str().unwrap_or_default();
                                form["material"] = json!(gdl::materials::stored(&mut builder, raw).unwrap_or_default());
                                builder.push("forms", form)?;
                            }
                            issues.push("detailed binary geometry, materials require a project attribute table".into());
                        }
                        Err(why) => issues.push(format!("3DBN: {why}")),
                    }
                } else {
                    issues.push("binary geometry not translated".into());
                }
            }
            // Unrolling both arms of a conditional may exceed the model's
            // limits even when the default configuration fits. Retry from
            // scratch, never mixing frozen geometry and editable parameters.
            let failed = !builder.has_geometry() && issues.iter().any(|i| i.get(1..5) == Some("DSC:") || i.starts_with("dialog: "));
            if count != 0 && (failed || exceeds_model(&builder)) {
                let mut fixed = Builder::new();
                fixed.evidence = evidence.clone();
                fixed.input_limit -= reserve;
                // Nested library calls can need more work to produce a
                // single fixed view. Keep the larger allowance confined to
                // the fallback after an empty translation with macros.
                if failed && !part.dependencies.is_empty() {
                    fixed.limit *= 4;
                }
                for key in ["name", "category", "library_id"] {
                    if let Some(value) = builder.data.get(key) {
                        fixed.data[key] = value.clone();
                    }
                }
                fixed.vars.values.clone_from(&scripts.constants);
                fixed.attributes(&scripts);
                for (var, &(kind, x)) in &scripts.fields {
                    if !var.starts_with("glob_") {
                        fixed.vars.insert(var.clone(), if kind == "length" { x / 1000. } else { x }.to_string());
                    }
                }
                for (key, n) in &part.sizes_mm {
                    fixed.vars.insert(key.to_lowercase(), (n / 1000.).to_string());
                }
                if part.is_opening() {
                    host::inputs(&mut fixed, part, &host::whole())?;
                }
                let mut notes = Vec::new();
                // If missing view options hid the part, spend the static retry
                // on the fallback view instead of re-running both hidden views.
                let retry = gdl::translate(catalog, &loaded, entry, &scripts, &mut fixed, &mut notes, attempt.dialog)?;
                // Prefer an intact fixed view to an overflowing editable one.
                // If neither fits, keep editable inputs where possible.
                if failed || builder.data["forms"].as_array().is_some_and(|v| v.len() > MAX_FORMS) {
                    omitted = fixed.keep_plan_prefix(&mut issues);
                }
                if fixed.has_geometry() && !exceeds_model(&fixed) {
                    selection = evidence.describe(&names.into_iter().collect(), &mut issues);
                    surface_tiles = None;
                    stopped = retry.stopped;
                    if !failed {
                        issues.push("editable geometry exceeds model limits".into());
                    }
                    for cause in notes {
                        if !issues.contains(&cause) {
                            issues.push(cause);
                        }
                    }
                    issues.push(STATIC.into());
                    fixed.keep_plan_points(&mut issues);
                    let mut def = fixed.finish()?;
                    if part.is_opening() {
                        host::stand(&mut def, part, &retry.depth, &host::whole(), [None, None])?;
                    }
                    return Ok(Some(def));
                }
                if exceeds_model(&fixed) && !search::crowded(&builder) {
                    return Err(format!("default geometry exceeds the model limit of {MAX_SYMBOLS} symbols or {MAX_FORMS} forms"));
                }
                for cause in notes {
                    if (cause.get(1..5) == Some("DSC:") || cause.starts_with("dialog: ")) && !issues.contains(&cause) {
                        issues.push(format!("static: {cause}"));
                    }
                }
            }
            omitted = builder.keep_plan_prefix(&mut issues);
            if exceeds_model(&builder) {
                return Err(format!("geometry exceeds the model limit of {MAX_SYMBOLS} symbols or {MAX_FORMS} forms"));
            }
            // A partial script may stop before emitting the shape that
            // needed an input. Inspect the final branches and plan prefix,
            // not the source declarations or the geometry of a retry.
            let hole = part.is_opening() && !stopped.contains(&true);
            let size_trial = builder.size_trial;
            _sections.driven = std::mem::take(&mut builder.driven);
            let size_sources = std::mem::take(&mut builder.size_sources);
            let plan_valid_if = std::mem::take(&mut builder.plan_valid_if);
            let material_lists = std::mem::take(&mut builder.material_lists);
            builder.keep_plan_points(&mut issues);
            if !hole && !builder.has_geometry() && !held.is_empty() {
                selection = Some(evidence.report(&held));
            }
            let profile_options = builder.shared.limits.clone().filter(|s| s.profile).map(|s| (s, builder.used()));
            let mut def = if hole { builder.empty_or_not()? } else { builder.finish()? };
            selection = evidence.describe(&held, &mut issues);
            if count == 0 && !held.is_empty() {
                issues.push(STATIC.into());
            }
            if count > 0 || def["view_bindings"].is_object() {
                let usage = geometry_inputs(&mut def, attempt.depth.as_str());
                if count > 0 {
                    links = Some(usage);
                }
            }
            if part.is_opening() {
                host::stand(&mut def, part, &attempt.depth, &held, size_sources)?;
            }
            let mut plain = draft(&kept)?;
            plain.size_trial = size_trial;
            if let Some((limits, _)) = &profile_options {
                plain.shared.use_limits(Some(InputLimits { profile: true, choices: limits.choices.clone(), ..Default::default() }.into()));
            }
            // Lists and access follow this placement. The next one must start
            // with the original branch selection, not the extra profile input.
            kept.extend(offset);
            let (lists, access) = gdl::lists::told(catalog, &loaded, entry, &scripts, &mut plain, gdl::lists::Mode::Dialog);
            if placed && size_trial && !part.is_opening() && !_sections.driven.is_empty() && held.len() <= 128 {
                _sections.driven.retain(|key, derived| match derived {
                    Derived::Cells => true,
                    Derived::Dimension(axis) => def["parameters"].as_array().is_some_and(|p| p.iter().any(|field| field["name"] == *axis)),
                    Derived::Count => access.concealed(&plain, key),
                });
                let mut counters = Vec::new();
                for label in &held {
                    let Some(key) = label.strip_prefix("Input_") else { continue };
                    if let Some(&("integer", number)) = scripts.fields.get(key)
                        && number.fract() == 0.
                        && (1. ..=4096.).contains(&number)
                        && scripts.titles.get(key).is_some_and(|t| !t.hidden && !t.text.is_empty())
                        && access.unrestricted(&plain, key)
                    {
                        counters.push(json!({"name":label,"kind":"integer","value":number}));
                    }
                }
                let mut fields = json!({"parameters":counters});
                dress(&mut fields, &scripts, dimensions(part), &lists);
                for field in fields["parameters"].as_array().into_iter().flatten() {
                    if let Some(key) = field["name"].as_str() {
                        _sections.counters.insert(key.into(), field.clone());
                    }
                }
            }
            let restored = access.apply(&plain, &mut def, dimensions(part), &mut issues);
            if let Some(usage) = &mut links {
                let unused = usage["unlinked"].as_u64().unwrap_or(0).saturating_sub(restored.len() as u64);
                if !restored.is_empty() {
                    usage["settings"] = json!(restored);
                    usage["unlinked"] = json!(unused);
                }
                if unused > 0 {
                    issues.push(format!("{unused} inputs absent from the transferred plan and model. Excluded from editing."));
                    if def["parameters"].as_array().is_none_or(Vec::is_empty) {
                        issues.push(STATIC.into());
                    }
                }
            }
            if def["parameters"].as_array().is_some_and(|p| p.len() > MAX_INPUTS) {
                return Err(format!("object exceeds the model limit of {MAX_INPUTS} parameters"));
            }
            dress(&mut def, &scripts, dimensions(part), &lists);
            if let Some((limits, used)) = profile_options
                && !InputLimits::read(&def).covers(&limits, &used)
            {
                return Err("unavailable row constraints".into());
            }
            for (name, test) in plan_valid_if {
                let field = def["parameters"]
                    .as_array_mut()
                    .and_then(|list| list.iter_mut().find(|p| p["name"] == name && p["formula"].is_null()))
                    .ok_or("missing polygon driver")?;
                if field["input"].is_null() {
                    let raw = dimensions(part).into_iter().find(|(_, key)| *key == name).ok_or("missing polygon dimension")?.0;
                    field["input"] = json!({"id":raw.to_lowercase()});
                }
                field["input"]["valid_if"] = json!(test);
            }
            if placed
                && !part.is_opening()
                && part.signature == "GSYM"
                && gdl::outputs::applicable(&def, &scripts)
                && let Ok(probe) = draft(&held)
            {
                _sections.outputs = gdl::outputs::probe(catalog, &loaded, entry, &scripts, &def, probe);
            }
            if let Some((next, limits)) = linked
                && let Some(replacement) = host::paired(&def, next, limits)
            {
                def = replacement;
            }
            // Only the choices actually delivered to the editor constrain a surface switch.
            if !gdl::materials::covered(&def, &material_lists) && !issues.iter().any(|issue| issue == "material requires mapping") {
                let end = issues.len() - usize::from(issues.last().is_some_and(|s| s == STATIC));
                issues.insert(end, "material requires mapping".into());
            }
            Ok(Some(def))
        }
    })();
    #[cfg(feature = "archicad")]
    loaded.report_role_defaults(&mut issues);
    #[cfg(feature = "archicad")]
    let truncated = omitted > 0;
    #[cfg(not(feature = "archicad"))]
    let truncated = false;
    let (mut definition, mut status) = match result {
        Ok(None) => (None, "dependency"),
        Ok(Some(d)) if issues.is_empty() && !truncated => (Some(d), "converted"),
        Ok(Some(d)) if issues.last().is_some_and(|s| s == STATIC) => (Some(d), "static"),
        Ok(Some(d)) => (Some(d), "partial"),
        Err(e) => {
            issues.push(e);
            (None, "unsupported")
        }
    };
    // Keep source warnings meaningful when a converted object is read again
    // from a native package, a loose object or a project export.
    if let (Some(part), Some(data)) = (&entry.part, definition.as_mut()) {
        use openarchistudio_oas::{LibrarySource, TransferStatus};
        if part.signature == "OAS" {
            match openarchistudio_oas::source_status(data) {
                Ok("native" | "converted") => {}
                Ok(previous) => status = previous,
                Err(problem) => {
                    status = "unsupported";
                    definition = None;
                    issues.push(problem);
                }
            }
        } else {
            let source = LibrarySource {
                name: entry.path.rsplit(['/', '\\']).next().unwrap_or_default().into(),
                guid: part.guid.clone(),
                revision: part.revision.clone(),
                status: match status {
                    "static" => TransferStatus::Static,
                    "partial" => TransferStatus::Partial,
                    _ => TransferStatus::Converted,
                },
            };
            data["library_source"] = json!(source);
        }
    }
    let features = inventory(entry, definition.as_ref(), status);
    // Keep diagnostics from previous attempts, but flag interruptions only
    // for the attempt that actually produced the returned geometry.
    #[cfg(feature = "archicad")]
    let features = {
        let mut features = features;
        // A catalog surface is evidence for an attribute, never a placed object.
        if let Some(value) = surface {
            features["surface"] = value;
        }
        if let Some(def) = &definition
            && let Some(tiles) = surface_tiles.and_then(|plan| plan.resolve(def))
        {
            features["surface_tiles"] = tiles;
        }
        if let Some(usage) = links {
            features["parameters"]["usage"] = usage;
        }
        if let Some(report) = selection {
            let key = if definition.is_some() { "selection" } else { "failed_selection" };
            features["parameters"][key] = report;
        }
        if definition.is_some() && omitted > 0 {
            features["plan"]["omitted"] = json!(omitted);
            issues.insert(0, format!("Incomplete plan. The {MAX_SYMBOLS} symbol limit excluded {omitted} marks."));
        }
        if definition.is_some() {
            for (interrupted, key, label) in [(stopped[0], "model", "3D"), (stopped[1], "plan", "2D")] {
                if interrupted {
                    features[key]["interrupted"] = json!(true);
                    issues.insert(0, format!("{label} script stopped early. Output may be incomplete."));
                }
            }
        }
        features
    };
    #[cfg(feature = "archicad")]
    let words = {
        let words = loaded.words.take();
        _sections.previous = loaded.into_reviews();
        words
    };
    #[cfg(not(feature = "archicad"))]
    let words = BTreeSet::new();
    (Conversion { path: entry.path.clone(), status, issues, features, definition }, words, kept)
}

/// The part's own three sizes, and what an object calls them.
#[cfg(feature = "archicad")]
fn dimensions(part: &crate::Part) -> [(&'static str, &'static str); 3] {
    if part.is_opening() {
        [("A", "Width"), ("B", "Height"), ("ZZYZX", "ObjectZ")]
    } else {
        [("A", "Width"), ("B", "Depth"), ("ZZYZX", "Height")]
    }
}

/// The language of a title nobody has said the language of: that of the library.
#[cfg(feature = "archicad")]
const LIBRARY: &str = "und";

/// Give the inputs the titles, the headings and the values the source has for them.
#[cfg(feature = "archicad")]
fn dress(def: &mut Value, scripts: &source::Scripts, sizes: [(&str, &str); 3], lists: &BTreeMap<String, gdl::lists::List>) {
    let dimensions = def["parameters"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|p| p["formula"].is_null())
        .filter_map(|p| {
            let name = p["name"].as_str()?;
            let value = p["value"].as_f64().or_else(|| p["value"].as_bool().map(f64::from))?;
            let dimension = matches!(name, "Width" | "Height" | "Depth") && p["kind"] == "length";
            let input =
                name.starts_with("Input_") && matches!(p["kind"].as_str(), Some("integer" | "length" | "yesno" | "number" | "angle"));
            (dimension || input).then(|| (name.to_owned(), value))
        })
        .collect();
    for input in def["parameters"].as_array_mut().into_iter().flatten().filter(|input| input["formula"].is_null()) {
        let Some(name) = input["name"].as_str() else { continue };
        let size = sizes.iter().find(|(_, own)| *own == name).map(|(own, _)| own.to_lowercase());
        let Some(own) = size.clone().or_else(|| name.strip_prefix("Input_").map(str::to_owned)) else { continue };
        if !own.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            continue;
        }
        let mut about = input.get("input").cloned().unwrap_or_else(|| json!({ "id": own }));
        // Sizes have names of their own.
        if let Some(title) = scripts.titles.get(&own).filter(|_| size.is_none()) {
            if !title.text.is_empty() {
                about["labels"] = json!({ LIBRARY: title.text });
            }
            if title.hidden {
                about["hidden"] = json!(1);
            } else if !title.heading.is_empty() {
                input["group"] = json!(title.heading);
            }
        }
        if let Some(list) = lists.get(&own) {
            limit(&mut about, list, input);
            for (key, term) in ["min", "max"].into_iter().zip(&list.expressions) {
                if about.get(key).is_none()
                    && let Some(expr) = term.as_deref().and_then(|expr| gdl::lists::dimension_bound(expr, &dimensions, input, key == "min"))
                {
                    about[format!("{key}_expr")] = json!(expr);
                }
            }
        }
        if about.as_object().is_some_and(|about| about.len() > 1) {
            input["input"] = about;
        }
    }
}

/// Hold an input to a list or a range, as long as what it is now is in it.
#[cfg(feature = "archicad")]
fn limit(about: &mut Value, list: &gdl::lists::List, input: &Value) {
    let kind = input["kind"].as_str().unwrap_or("length");
    let Some(now) = input["value"].as_f64().filter(|_| matches!(kind, "length" | "angle" | "number" | "integer")) else { return };
    // Free of what is left of a sum in metres.
    let own = |x: f64| if kind == "length" { (x * 1e9).round() / 1e6 } else { x };
    let same = |x: f64| (own(x) - now).abs() < 1e-6;
    if let Some([low, high]) = list.range {
        if low.is_some_and(|low| own(low) > now + 1e-6) || high.is_some_and(|high| own(high) < now - 1e-6) {
            return;
        }
        for (key, end) in [("min", low), ("max", high)] {
            if let Some(end) = end {
                about[key] = json!(if same(end) { now } else { own(end) });
            }
        }
    } else if list.items.iter().any(|(x, _)| same(*x)) {
        let value = |x: f64| match kind {
            _ if same(x) => input["value"].clone(),
            "integer" => json!(x as i64),
            _ => json!(own(x)),
        };
        if kind == "integer" && !InputLimits::integer_items(list) {
            return;
        }
        about["choices"] = list.items.iter().map(|(x, _)| value(*x)).collect();
        if list.items.iter().any(|(_, word)| !word.is_empty()) {
            let word = |(x, word): &(f64, String)| if word.is_empty() { value(*x).to_string() } else { word.clone() };
            about["choice_labels"] = json!({ LIBRARY: list.items.iter().map(word).collect::<Vec<_>>() });
        }
    }
}

/// Static constraints copied from the native parameter definitions. A length
/// enters the script in metres, while the editor holds its bounds in mm.
#[cfg(feature = "archicad")]
#[derive(Default)]
struct InputLimits {
    /// A finite row selector is usable while replaying its own branches.
    profile: bool,
    /// Dynamic bounds delivered by the editor. They are never used as
    /// unconditional bounds during symbolic translation.
    expressions: BTreeSet<(String, &'static str)>,
    choices: BTreeMap<String, Vec<f64>>,
    bounds: BTreeMap<String, (f64, f64)>,
}

#[cfg(feature = "archicad")]
impl InputLimits {
    const MAX_CHOICES: usize = 16;

    fn integer_items(list: &gdl::lists::List) -> bool {
        list.items.iter().all(|(x, _)| x.fract() == 0. && x.abs() <= 1e9)
    }

    fn selector(list: &gdl::lists::List, value: f64) -> bool {
        list.range.is_none()
            && (2..=Self::MAX_CHOICES).contains(&list.items.len())
            && Self::integer_items(list)
            && list.items.iter().any(|(x, _)| *x == value)
    }

    /// A replay can add dependencies to a range but must still express both
    /// ends. A constant bound or finite domain used in a proof stays exact.
    fn covers(&self, prior: &Self, active: &BTreeSet<String>) -> bool {
        prior.expressions.iter().all(|item| !active.contains(&item.0) || self.expressions.contains(item))
            && prior
                .bounds
                .iter()
                .all(|(k, span)| !active.contains(k.strip_suffix(" / 1000").unwrap_or(k)) || self.bounds.get(k) == Some(span))
            && prior.choices.iter().all(|(k, choices)| self.choices.get(k) == Some(choices))
    }

    fn read(settings: &Value) -> Self {
        let mut limits = Self::default();
        for field in settings["parameters"].as_array().into_iter().flatten() {
            let Some(name) = field["name"].as_str() else { continue };
            let input = &field["input"];
            for key in ["min_expr", "max_expr"] {
                if input[key].is_string() {
                    limits.expressions.insert((name.to_owned(), key));
                }
            }
            if field["kind"] == "integer"
                && let Some(items) = input["choices"].as_array().filter(|v| (1..=Self::MAX_CHOICES).contains(&v.len()))
                && let Some(values) = items.iter().map(Value::as_f64).collect::<Option<Vec<_>>>()
            {
                limits.choices.insert(name.to_owned(), values);
            }
            if field["kind"] == "integer"
                && let Some(low) = input["min"].as_f64().filter(|x| x.is_finite())
            {
                limits.bounds.insert(name.to_owned(), (low, f64::INFINITY));
            }
            if field["kind"].as_str().unwrap_or("length") == "length" {
                let low = input["min"].as_f64().unwrap_or(f64::NEG_INFINITY);
                let high = input["max"].as_f64().unwrap_or(f64::INFINITY);
                if low <= high && (low.is_finite() || high.is_finite()) {
                    limits.bounds.insert(format!("{name} / 1000"), (low / 1000., high / 1000.));
                }
            }
        }
        limits
    }
}

#[cfg(all(test, feature = "archicad"))]
#[test]
fn branch_search_placed_profile_ranks_only_admissible_integer_domains() {
    let mut list = gdl::lists::List { items: (1..=16).map(|i| (f64::from(i), String::new())).collect(), ..Default::default() };
    assert!(InputLimits::selector(&list, 3.));
    assert!(!InputLimits::selector(&list, 0.));
    list.items.push((17., String::new()));
    assert!(!InputLimits::selector(&list, 3.));
    list.items.truncate(3);
    list.items[1].0 = 2.5;
    assert!(!InputLimits::selector(&list, 3.));
    list.items[1].0 = 2.;
    list.range = Some([Some(1.), Some(3.)]);
    assert!(!InputLimits::selector(&list, 3.));
}

/// The names a formula reads, among its functions.
#[cfg(feature = "archicad")]
fn words(formula: &str) -> impl Iterator<Item = &str> {
    formula.split(|c: char| !c.is_alphanumeric() && c != '_').filter(|w| w.starts_with(|c: char| c.is_alphabetic() || c == '_'))
}

/// The formulas of emitted geometry, among its other words.
#[cfg(feature = "archicad")]
fn texts<'a>(node: &'a Value, found: &mut Vec<&'a str>) {
    match node {
        Value::String(text) => found.push(text),
        Value::Array(values) => values.iter().for_each(|v| texts(v, found)),
        Value::Object(values) => {
            // These can also be names of the project's own.
            let formula = |key: &str, v: &Value| match key {
                "material" | "style" | "pattern" => v.as_str().is_some_and(|name| name.starts_with("Input_") || name.starts_with("Value_")),
                _ => key != "plane",
            };
            values.iter().filter(|(key, v)| formula(key, v)).for_each(|(_, v)| texts(v, found))
        }
        _ => {}
    }
}

/// GDL variables are inlined into the emitted expressions. Track only
/// complete identifiers in numerical and visibility expressions. A link
/// describes a reference, not a guarantee of change at every input value.
/// Never prune typed native objects, which can have schedule-only fields.
#[cfg(feature = "archicad")]
fn geometry_inputs(def: &mut Value, depth: &str) -> Value {
    let inputs: BTreeSet<_> = def["parameters"].as_array().into_iter().flatten().filter_map(|p| p["name"].as_str()).collect();
    let linked = |keys: &[&str], depth: &str| -> Vec<String> {
        let mut formulas = Vec::new();
        keys.iter().for_each(|key| texts(&def[*key], &mut formulas));
        formulas.push(depth);
        let shared = def["locals"].as_array().map_or(&[][..], Vec::as_slice);
        let found = reads(
            formulas,
            shared.iter().flat_map(|local| {
                let name = local["name"].as_str();
                let measure = &local["measure"];
                [&local["formula"], &measure["input"], &measure["bold"], &measure["italic"]]
                    .into_iter()
                    .filter_map(move |expr| Some((name?, expr.as_str()?)))
            }),
        );
        inputs.intersection(&found).map(|name| name.to_string()).collect()
    };
    let (mut plan, mut model) = (linked(&["symbols", "plan_forms"], depth), linked(&["forms"], depth));
    // Report only controls that would be lost if we kept the drawing
    // alone. A width shared by a line and a snap is already in plan.
    let mut known: BTreeSet<_> = plan.iter().chain(&model).map(String::as_str).collect();
    let mut snaps = if def["plan_points"].is_array() { linked(&["plan_points"], "") } else { Vec::new() };
    snaps.retain(|name| !known.contains(name.as_str()));
    known.extend(snaps.iter().map(String::as_str));
    let count = inputs.len();
    if let Some(inputs) = def["parameters"].as_array_mut() {
        inputs.retain(|p| p["name"].as_str().is_none_or(|name| known.contains(name)));
    }
    let mut unlinked = count - def["parameters"].as_array().map_or(0, Vec::len);
    if let Some(bindings) = def.get_mut("view_bindings").and_then(Value::as_object_mut) {
        let declared = bindings.len();
        bindings.retain(|name, _| known.contains(name.as_str()));
        // Unused view settings were never offered for editing on an instance.
        unlinked = unlinked.saturating_sub(declared - bindings.len());
        plan.retain(|name| !bindings.contains_key(name));
        model.retain(|name| !bindings.contains_key(name));
        snaps.retain(|name| !bindings.contains_key(name));
        if bindings.is_empty()
            && let Some(map) = def.as_object_mut()
        {
            map.remove("view_bindings");
        }
    }
    let mut usage = json!({"plan":plan, "model":model, "unlinked":unlinked});
    if !snaps.is_empty() {
        usage["snaps"] = json!(snaps);
    }
    usage
}

/// Count emitted data, never infer visual parity from a successfully parsed script.
/// Non-geometric BIM behaviour needs a separate mapping on external imports.
fn inventory(entry: &Entry, def: Option<&Value>, status: &str) -> Value {
    let Some(part) = entry.part.as_ref().filter(|p| p.placeable) else { return Value::Null };
    let native = part.signature == "OAS";
    let d = def.unwrap_or(&Value::Null);
    let count = |k: &str| d[k].as_array().map_or(0, Vec::len);
    let inputs = count("parameters");
    let body = count("forms");
    let symbols = count("symbols");
    let host = part.is_opening();
    let behaviour = if def.is_none() {
        "unavailable"
    } else if native {
        "native"
    } else {
        "requires_review"
    };
    json!({
        "parameters":{"source":part.parameters,"editable":inputs},
        "variants":d["types"].as_object().map_or(0,serde_json::Map::len),
        "editing":if status == "static" { "fixed" } else if inputs == 0 { "no_inputs" } else { behaviour },
        "plan":{"symbols":symbols},
        "model":{"forms":body},
        "section":if body > 0 { "from_model" } else { "no_body" },
        "placement":if host && def.is_some() { "hosted" } else { behaviour },
        "cut":behaviour,
        "materials":behaviour,
        "properties":behaviour,
        "schedules":behaviour
    })
}

#[cfg(feature = "archicad")]
#[derive(Clone, Default)]
struct Variables {
    values: BTreeMap<String, String>,
    /// Locals the current script may read at their GDL initial value.
    #[cfg(feature = "archicad")]
    initially_zero: std::rc::Rc<BTreeSet<String>>,
    #[cfg(feature = "archicad")]
    branches: Vec<BTreeMap<String, Option<String>>>,
    /// Names whose value may exist though it isn't in `values`: the
    /// parameters, whatever the scripts may set, and joins that failed.
    known: BTreeSet<String>,
    /// The part stands in a wall or a roof, which says more about its shape than its own parameters do.
    hosted: bool,
    /// Settings scripts can distinguish an assigned element from the defaults.
    #[cfg(feature = "archicad")]
    assigned: bool,
}

#[cfg(feature = "archicad")]
impl std::ops::Deref for Variables {
    type Target = BTreeMap<String, String>;
    fn deref(&self) -> &Self::Target {
        &self.values
    }
}

#[cfg(feature = "archicad")]
impl Variables {
    /// A binding writes the slot even when the new value equals the old
    /// one. Move the old value into the journal on the first write.
    fn assign(&mut self, key: String, value: String) {
        if let Some(changes) = self.branches.last_mut() {
            let old = self.values.insert(key.clone(), value);
            changes.entry(key).or_insert(old);
        } else {
            self.values.insert(key, value);
        }
    }

    fn insert(&mut self, key: String, value: String) {
        if self.values.get(&key) == Some(&value) {
            return;
        }
        #[cfg(feature = "archicad")]
        if let Some(changes) = self.branches.last_mut() {
            changes.entry(key.clone()).or_insert_with(|| self.values.get(&key).cloned());
        }
        self.values.insert(key, value);
    }

    /// Become `values`, each change known to an enclosing branch.
    fn replace(&mut self, values: BTreeMap<String, String>) {
        let gone: Vec<_> = self.values.keys().filter(|key| !values.contains_key(*key)).cloned().collect();
        for key in gone {
            self.remove(&key);
        }
        for (key, value) in values {
            self.insert(key, value);
        }
    }

    /// A name nothing has set, which a script reads as zero. What the place of an object says about its shape is no such name:
    /// drawn as if it were zero, the object would be another one.
    fn never_set(&self, name: &str) -> bool {
        const SHAPES: [&str; 6] = ["glob_scale", "roof_", "shell_", "slab_", "wall_", "wido_"];
        const TELLS: [&str; 8] = ["_mat", "_bmat", "_pen", "_name", "_id", "_guid", "_fill", "_color"];
        !self.known.contains(name)
            && (!self.hosted || !SHAPES.iter().any(|kind| name.starts_with(kind)) || TELLS.iter().any(|kind| name.ends_with(kind)))
    }

    fn remove(&mut self, key: &str) -> Option<String> {
        let value = self.values.remove(key)?;
        #[cfg(feature = "archicad")]
        if let Some(changes) = self.branches.last_mut() {
            changes.entry(key.to_owned()).or_insert_with(|| Some(value.clone()));
        }
        Some(value)
    }
}

/// A choice whose arms require separate passes through the view.
#[cfg(feature = "archicad")]
#[derive(Clone)]
struct Replay {
    test: String,
    cut: bool,
}

/// Results the object works out once and its formulas share by name, so that
/// a value carried through a long script never grows past what one may hold.
#[cfg(feature = "archicad")]
#[derive(Default)]
struct Shared {
    on: bool,
    limits: Option<std::rc::Rc<InputLimits>>,
    names: std::cell::RefCell<BTreeMap<String, String>>,
    list: std::cell::RefCell<Vec<(String, String)>>,
    counter_names: std::cell::RefCell<gdl::LoopNames>,
    carried_names: std::cell::RefCell<gdl::LoopNames>,
    // The dependency graph uses the expression in list. The emitted local
    // stores a native text measurement with an explicit input and face.
    measures: std::cell::RefCell<BTreeMap<String, (Value, String)>>,
    /// A structural or parameter script needs distinct execution paths for
    /// control flow, even if both strings would render alike on the plan.
    structural: bool,
    /// Tests and the two strings each selects, shared by all uses of a conditional label.
    strings: std::cell::RefCell<Vec<[String; 3]>>,
    string_bytes: std::cell::Cell<usize>,
    /// A zero span suppresses degenerate geometry. It does not choose which
    /// part of the script runs or require fixing either dimension in advance.
    span_checks: std::cell::RefCell<BTreeSet<String>>,
    /// Condition proofs from earlier attempts, rechecked against the current local definitions.
    questions: Option<std::rc::Rc<std::cell::RefCell<gdl::Questions>>>,
    /// Named project surfaces that never select a local pigment or the current pen.
    plain_surfaces: std::cell::RefCell<BTreeSet<String>>,
    /// Every test a script branched on.
    tests: std::cell::RefCell<BTreeSet<String>>,
    /// Those with an answer of their own in the case being run.
    answers: Vec<(String, bool)>,
    /// The test whose arms last left what no formula can join.
    choice: std::cell::RefCell<Option<Replay>>,
    /// What formulas came to where a test holds.
    settled: std::cell::RefCell<BTreeMap<(String, String), Option<f64>>>,
    /// Proofs under one value of a selector, shared only within this pass.
    choice_answers: std::cell::RefCell<gdl::ChoiceAnswers>,
    /// Normalisation of a pair of operands is independent of the surrounding guards.
    comparisons: std::cell::RefCell<gdl::Comparisons>,
}

#[cfg(feature = "archicad")]
impl Shared {
    fn use_limits(&mut self, limits: Option<std::rc::Rc<InputLimits>>) {
        *self.choice_answers.get_mut() = Default::default();
        // The cross-placement cache key does not include the input domain.
        if limits.is_some() {
            self.questions = None;
        }
        self.limits = limits;
    }

    /// Local results are numbered consecutively as they are appended. Verify
    /// the spelling too, so a similarly named input never aliases a result.
    fn local<'a>(list: &'a [(String, String)], name: &str) -> Option<&'a (String, String)> {
        let n: usize = name.strip_prefix("Value_")?.parse().ok()?;
        list.get(n.checked_sub(1)?).filter(|(own, _)| own == name)
    }

    fn lookup<'a>(list: &'a [(String, String)], name: &str) -> Option<&'a str> {
        Self::local(list, name).map(|(_, formula)| formula.as_str())
    }

    fn formula(&self, name: &str) -> Option<String> {
        Self::lookup(&self.list.borrow(), name).map(str::to_owned)
    }

    /// `formula`, or the name of its result once it is long.
    fn keep(&self, formula: String) -> Result<String> {
        self.named(formula, 160)
    }

    /// `formula`, or the name of its result where it takes more than `short` characters.
    fn named(&self, formula: String, short: usize) -> Result<String> {
        if !self.on || formula.len() <= short || formula.starts_with('"') {
            return limited(formula);
        }
        if let Some(name) = self.names.borrow().get(&formula) {
            return Ok(name.clone());
        }
        let formula = limited(formula)?;
        let mut list = self.list.borrow_mut();
        if list.len() >= MAX_NAMES {
            return Err("too many formulas".into());
        }
        let name = format!("Value_{}", list.len() + 1);
        self.names.borrow_mut().insert(formula.clone(), name.clone());
        list.push((name.clone(), formula));
        Ok(name)
    }

    /// The name of a `surface` to draw with: an input's, or that of a choice among several.
    fn paint(&self, surface: String) -> String {
        if surface == "0" {
            return String::new();
        }
        if !surface.contains('(') {
            return surface;
        }
        if self.on { self.named(surface, 0).unwrap_or_default() } else { String::new() }
    }

    /// Whether every input that `choice` may come to passes `test`.
    fn arms(&self, choice: &str, test: &mut dyn FnMut(&str) -> bool, depth: u8) -> bool {
        if choice == "0" {
            return true;
        }
        if depth > 32 {
            return false;
        }
        if let Some(inner) = choice.strip_prefix("if(").and_then(|s| s.strip_suffix(')')) {
            let arms = arguments(inner).unwrap_or_default();
            let [_, yes, no] = arms[..] else { return false };
            return self.arms(yes, test, depth + 1) && self.arms(no, test, depth + 1);
        }
        // The results are named in their order.
        if let Some(n) = choice.strip_prefix("Value_") {
            let known = n.parse::<usize>().ok().and_then(|n| self.list.borrow().get(n.checked_sub(1)?).map(|(_, formula)| formula.clone()));
            return known.is_some_and(|formula| self.arms(&formula, test, depth + 1));
        }
        test(choice)
    }

    /// What to draw with past a `test` whose arms left `yes` and `no`.
    fn tint(&self, test: &str, yes: String, no: String) -> String {
        if yes == no {
            return yes;
        }
        let or = |surface: String| if surface.is_empty() { "0".to_owned() } else { surface };
        self.paint(format!("if({test},{},{})", or(yes), or(no)))
    }

    /// `test`, or its answer in this case.
    fn answered(&self, test: String) -> String {
        let (inner, negative) = positive(&test);
        match self.answers.iter().find(|(known, _)| known == inner) {
            Some((_, answer)) => u8::from(*answer != negative).to_string(),
            None => test,
        }
    }

    /// The test to answer for the arms that `guard` tells apart to go their
    /// own ways: the last it was made of. Of a value, the first it depends on.
    fn deciding(&self, guard: &str, depth: u8) -> Option<String> {
        let test = positive(guard).0;
        if self.tests.borrow().contains(test) && !self.answers.iter().any(|(known, _)| known == test) {
            return Some(test.to_owned());
        }
        if depth > 32 {
            return None;
        }
        if let Some(formula) = self.formula(test) {
            return self.deciding(&formula, depth + 1);
        }
        let (call, parts) = test.strip_suffix(')')?.split_once('(')?;
        let mut parts = arguments(parts).ok()?;
        match call {
            "and" | "or" => parts.reverse(),
            "if" => {}
            _ => return None,
        }
        parts.into_iter().find_map(|part| self.deciding(part, depth + 1))
    }

    /// Every name `formula` reads, through the results it shares.
    fn reads(&self, formulas: Vec<&str>) -> BTreeSet<String> {
        let list = self.list.borrow();
        // A structural choice often reads just a handful of the results
        // accumulated for a large solid. Follow only those dependencies.
        let mut pending = formulas;
        let mut found = BTreeSet::new();
        while let Some(expr) = pending.pop() {
            for word in words(expr) {
                if found.insert(word)
                    && let Some(local) = Self::lookup(&list, word)
                {
                    pending.push(local);
                }
            }
        }
        found.into_iter().map(str::to_owned).collect()
    }
}

#[cfg(all(test, feature = "archicad"))]
#[test]
fn branch_search_visits_only_registered_local_names() {
    let shared = Shared { on: true, ..Default::default() };
    let width = shared.named("Input_width".into(), 0).unwrap();
    let unused = shared.named("Input_height".into(), 0).unwrap();
    let joined = shared.named(format!("{width} + {width}"), 0).unwrap();
    assert_eq!(shared.formula(&width).as_deref(), Some("Input_width"));
    for alias in ["Value_01", "Value_0", "Value_4", "value_1", "Input_width"] {
        assert!(shared.formula(alias).is_none());
    }
    let inputs = shared.reads(vec![&joined, "Value_01"]);
    assert!(!inputs.contains(&unused));
    assert_eq!(inputs, BTreeSet::from([width, joined, "Input_width".to_string(), "Value_01".to_string()]));
}

#[cfg(all(test, feature = "archicad"))]
#[test]
fn branch_search_cut_switch_keeps_the_detail_gate_editable() {
    let mut b = Builder::new();
    b.shared.on = true;
    for name in ["Detail", "Left", "Right"] {
        b.input(name, "integer", json!(1)).unwrap();
    }
    let inside = "or((Left)>(0),(Right)>(0))";
    b.shared.tests.borrow_mut().extend(["Detail".into(), inside.into()]);
    let active = b.shared.named(format!("and(Detail,{inside})"), 0).unwrap();
    b.choose_cut(&active);
    assert_eq!(b.structural(), ["Left", "Right"]);
    assert_eq!(b.switches(), ["Detail", "Left", "Right"]);
    let replay = b.shared.choice.take().unwrap();
    assert!(replay.cut);
    assert_eq!(replay.test, inside);
}

#[cfg(all(test, feature = "archicad"))]
#[test]
fn branch_search_cut_switch_keeps_unknown_guards_whole_and_preserves_prior_requests() {
    let mut b = Builder::new();
    for name in ["Count", "Detail", "Hole"] {
        b.input(name, "integer", json!(1)).unwrap();
    }
    b.choose_cut("and(Detail,Hole)");
    assert_eq!(b.structural(), ["Detail", "Hole"]);
    assert!(b.shared.choice.take().is_none());
    b.needs.borrow_mut().clear();
    b.shared.tests.borrow_mut().insert("Hole".into());
    b.need("Count");
    b.choose_cut("and(Detail,Hole)");
    assert_eq!(b.structural(), ["Count"]);
    assert_eq!(b.switches(), ["Count", "Detail", "Hole"]);
}

/// What a test asks without its negations, and whether they reverse it.
#[cfg(feature = "archicad")]
fn positive(mut test: &str) -> (&str, bool) {
    let mut negative = false;
    while let Some(inner) = test.strip_prefix("not(").and_then(|t| t.strip_suffix(')')) {
        (test, negative) = (inner, !negative);
    }
    (test, negative)
}

/// Every name `formulas` read, through the shared results, each of which
/// reads only those before it.
#[cfg(feature = "archicad")]
fn reads<'a>(formulas: Vec<&'a str>, shared: impl DoubleEndedIterator<Item = (&'a str, &'a str)>) -> BTreeSet<&'a str> {
    let mut found: BTreeSet<&str> = formulas.into_iter().flat_map(words).collect();
    for (name, formula) in shared.rev() {
        if found.contains(name) {
            found.extend(words(formula));
        }
    }
    found
}

#[cfg(feature = "archicad")]
struct Builder {
    /// An opening with no leaf can still supply a complete cut of its host.
    opening: bool,
    /// The cuts open where the script is.
    cuts: Vec<gdl::Cut>,
    /// A principal dimension was replaced with its initial value during selection.
    fixed_size: bool,
    /// Full plan replay at changing polygon topology. A coincident edge
    /// with conflicting metadata is only accepted after comparing both plans.
    ordered_plan: bool,
    edge_choice: Option<bool>,
    edge_seen: bool,
    edge_valid_if: Option<(String, String)>,
    plan_valid_if: BTreeMap<String, String>,
    lettering: gdl::labels::Definitions,
    /// Optional snap references. They cannot decide which geometry or inputs fit.
    plan_points: Vec<Value>,
    /// Candidates with projected coordinates or a branch-local ID stay out
    /// of geometry selection until the winning translation is known.
    projected_points: Vec<Value>,
    opened: usize,
    groups: usize,
    /// Coordinates may include the temporary counter of an array candidate.
    in_pass: bool,
    /// Only during a final 3D retry. All new bodies must satisfy every count.
    loop_cases: Option<Box<gdl::lists::LoopCases>>,
    branch_probe: bool,
    shape: Option<search::Structure>,
    /// Just the counts of moving rows while finding an opening's first complete pair of views.
    counts: Option<search::Structure>,
    /// Only for a speculative expansion of a part whose two views already work.
    require_both: bool,
    data: Value,
    vars: Variables,
    surface: String,
    /// Local surface colours in order of definition, independent of the project's indices.
    colours: Vec<[String; 4]>,
    /// Local surface switches with a blank name outside the listed integers.
    #[cfg(feature = "archicad")]
    material_lists: BTreeSet<(String, Vec<i32>)>,
    guard: Option<String>,
    steps: usize,
    input_limit: usize,
    limit: usize,
    byte_limit: usize,
    /// An alternative during a plan search exceeded the preview size.
    plan_overflow: bool,
    size: usize,
    /// Dropped texture information must not discard the geometry of the same body.
    #[cfg(feature = "archicad")]
    texture_issue: bool,
    saw_textures: Option<bool>,
    tiles: Option<Box<gdl::tiles::Tiles>>,
    /// While searching, record requests for optional projections. Only
    /// the selected drawing is eligible for a pass that adds them.
    #[cfg(feature = "archicad")]
    deferred_projection: Option<bool>,
    defer_intersections: bool,
    /// Formulas a script stopped at for want of their value, innermost first.
    needs: std::cell::RefCell<Vec<selection::Need>>,
    site: selection::Site,
    evidence: selection::Evidence,
    /// Names read as zero because nothing sets them.
    unset: std::cell::RefCell<BTreeSet<String>>,
    /// First unavailable component global. This diagnostic never ranks alternative inputs.
    component: std::cell::Cell<Option<(&'static str, &'static str)>>,
    shared: Shared,
    /// The inputs that number a pen.
    pens: BTreeSet<String>,
    /// Dimensions explicitly assigned to this opening's nominal width and height.
    size_sources: [Option<String>; 2],
    /// Bounds of the two axes that an edit of one copies to the other.
    #[cfg(feature = "archicad")]
    paired_minima: Option<[String; 2]>,
    /// One final attempt to derive the dimensions of a placed opening from a macro.
    size_trial: bool,
    /// Re-evaluate the selected opening after choosing all ordinary inputs.
    /// The unmodified placement must remain available for comparison.
    profile_trial: bool,
    /// Independent unknown scalar reads while proving a delegated size.
    #[cfg(feature = "archicad")]
    size_unknowns: std::cell::Cell<Option<usize>>,
    /// The sizing pass had to prove that separate declarations agree.
    #[cfg(feature = "archicad")]
    size_choices: bool,
    /// Coordinates and dependent values verified by the size replay.
    #[cfg(feature = "archicad")]
    driven: BTreeMap<String, Derived>,
    /// Display controls in script order, first the model, then the plan.
    asks_view_settings: [bool; 2],
    bind_view_settings: [bool; 2],
    /// Those that name an attribute of the user's: the kind of each, and what the part's own number is.
    named: BTreeMap<String, (&'static str, String)>,
}

#[cfg(feature = "archicad")]
impl Builder {
    fn new() -> Self {
        Self {
            opening: false,
            cuts: vec![],
            fixed_size: false,
            ordered_plan: false,
            edge_choice: None,
            edge_seen: false,
            edge_valid_if: None,
            plan_valid_if: BTreeMap::new(),
            lettering: Default::default(),
            plan_points: Vec::new(),
            projected_points: Vec::new(),
            opened: 0,
            groups: 0,
            in_pass: false,
            loop_cases: None,
            branch_probe: false,
            shape: None,
            counts: None,
            require_both: false,
            data: json!({"parameters":[],"types":{"Standard":{}},"forms":[],"symbols":[]}),
            vars: Variables::default(),
            surface: String::new(),
            colours: Vec::new(),
            #[cfg(feature = "archicad")]
            material_lists: BTreeSet::new(),
            guard: None,
            steps: 0,
            input_limit: MAX_INPUTS,
            // A full array can pass through PUT and GET, each charged in full,
            // with room left for the script that prepares and consumes it.
            limit: 3 * source::MAX_ARRAY_CELLS,
            byte_limit: MAX_DEFINITION,
            plan_overflow: false,
            size: 0,
            #[cfg(feature = "archicad")]
            texture_issue: false,
            saw_textures: None,
            tiles: None,
            #[cfg(feature = "archicad")]
            deferred_projection: None,
            defer_intersections: false,
            needs: Default::default(),
            site: Default::default(),
            evidence: Default::default(),
            unset: Default::default(),
            component: Default::default(),
            shared: Default::default(),
            pens: Default::default(),
            size_sources: Default::default(),
            #[cfg(feature = "archicad")]
            paired_minima: None,
            size_trial: false,
            profile_trial: false,
            #[cfg(feature = "archicad")]
            size_unknowns: Default::default(),
            #[cfg(feature = "archicad")]
            size_choices: false,
            #[cfg(feature = "archicad")]
            driven: BTreeMap::new(),
            asks_view_settings: [false; 2],
            bind_view_settings: [false; 2],
            named: Default::default(),
        }
    }

    /// A value the script's own course depends on, so not a formula.
    fn fixed<T: std::str::FromStr>(&self, value: &str, why: &str) -> Result<T> {
        if let Ok(value) = value.parse() {
            return Ok(value);
        }
        gdl::settled(&self.shared, &self.guard, value).and_then(|x| x.to_string().parse().ok()).ok_or_else(|| {
            self.need(value);
            why.into()
        })
    }

    /// A flag. One written with a fraction counts as the nearest whole number.
    fn whole(&self, value: &str, why: &str) -> Result<i32> {
        Ok(self.fixed::<f64>(value, why)?.clamp(-1e9, 1e9).round() as i32)
    }

    fn need(&self, formula: &str) {
        let mut needs = self.needs.borrow_mut();
        if needs.len() < 64 && !needs.iter().any(|known| known.formula == formula) {
            needs.push(selection::Need { formula: formula.to_owned(), site: self.site });
        }
    }

    /// The arms of `test` left what no one formula can hold.
    fn choose(&self, test: &str) {
        self.need(test);
        self.shared.choice.replace(self.shared.deciding(test, 0).map(|test| Replay { test, cut: false }));
    }

    fn choose_cut(&self, test: &str) {
        let choice = self.shared.deciding(test, 0);
        // A cut opened inside a conditional view carries both guards.
        // Try its own registered decision before freezing the entire view,
        // keeping the full guard as a fallback and earlier requests first.
        if let Some(inner) = choice.as_deref()
            && inner != test
            && self.needs.borrow().len() < 63
            && let Some(both) = self.shared.formula(test).as_deref().unwrap_or(test).strip_prefix("and(").and_then(|s| s.strip_suffix(')'))
            && let Ok(parts) = arguments(both)
            && let [_, own] = parts.as_slice()
            && positive(own).0 == inner
        {
            self.need(inner);
        }
        self.need(test);
        self.shared.choice.replace(choice.map(|test| Replay { test, cut: true }));
    }

    /// The inputs to hold for the script to go further: those of the first
    /// formula it stopped at, counts and switches before any dimension.
    fn structural(&self) -> Vec<String> {
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        for dimensions in [false, true] {
            for need in self.needs.borrow().iter() {
                let names = self.shared.reads(vec![&need.formula]);
                let read =
                    |p: &&Value| (p["kind"] == "length") == dimensions && p["name"].as_str().is_some_and(|name| names.contains(name));
                let found: Vec<_> = inputs.iter().filter(read).filter_map(|p| p["name"].as_str().map(str::to_owned)).collect();
                if !found.is_empty() {
                    return found;
                }
            }
        }
        Vec::new()
    }

    /// The inputs of every formula whose value was asked for, but for dimensions.
    #[cfg(feature = "archicad")]
    fn switches(&self) -> Vec<String> {
        let names = self.shared.reads(self.needs.borrow().iter().map(|need| need.formula.as_str()).collect());
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        let found = inputs.iter().filter(|p| p["kind"] != "length").filter_map(|p| p["name"].as_str());
        found.filter(|name| names.contains(*name)).map(str::to_owned).collect()
    }

    /// The names of its inputs that `takes` picks.
    #[cfg(feature = "archicad")]
    fn inputs(&self, takes: impl Fn(&str) -> bool) -> Vec<String> {
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        inputs.iter().filter_map(|p| p["name"].as_str()).filter(|name| takes(name)).map(str::to_owned).collect()
    }

    /// All that what it draws reads.
    #[cfg(feature = "archicad")]
    fn read(&self) -> BTreeSet<String> {
        let mut read = Vec::new();
        for key in ["forms", "symbols", "plan_forms", "plan_points"] {
            texts(&self.data[key], &mut read);
        }
        self.shared.reads(read)
    }

    /// Reserve the controls of the geometry, including the pens and attributes
    /// added at the end. Only a value read exclusively by new lettering may be
    /// fixed for lack of space. Reinterpreting it also updates metrics and style.
    fn text_budget(&self, depth: &str) -> Option<(bool, BTreeSet<String>, Option<String>)> {
        let marks = self.data["symbols"].as_array()?;
        let compact = marks.len() > MAX_SYMBOLS;
        let params = self.data["parameters"].as_array()?;
        if (!compact && params.len() + self.named.len() + self.lettering.inputs.len() <= self.input_limit)
            || marks.iter().all(|m| m["text"].is_null())
        {
            return None;
        }
        let mut shape = vec![depth];
        for k in ["forms", "plan_forms"] {
            texts(&self.data[k], &mut shape);
        }
        for mark in marks.iter().filter(|v| v["text"].is_null()) {
            texts(mark, &mut shape);
        }
        let required = self.shared.reads(shape);
        let all = self.read();
        let mut hold = Vec::new();
        let mut count = 0;
        for key in params.iter().filter_map(|p| p["name"].as_str()).chain(self.lettering.inputs.keys().map(String::as_str)) {
            if required.contains(key) {
                count += 1;
            } else if all.contains(key) {
                hold.push(key.to_owned());
            }
        }
        count += self.named.keys().filter(|name| required.contains(*name)).count();
        let spill = (count + hold.len()).saturating_sub(self.input_limit);
        if spill == 0 && !compact {
            return None;
        }
        // Favour fields that actually change the words over typography settings.
        let mut words = Vec::new();
        for mark in marks.iter().filter(|m| !m["text"].is_null()) {
            texts(&mark["text"]["value"], &mut words);
            texts(&mark["text"]["overrides"]["choices"], &mut words);
        }
        let content = self.shared.reads(words);
        hold.sort_by_key(|name| (content.contains(name), MAIN_SIZES.contains(&name.as_str())));
        let preset = (count > self.input_limit).then(|| self.preset(&required)).flatten();
        Some((compact, hold.into_iter().take(spill).collect(), preset))
    }

    /// When even the geometry cannot fit, look for a switch between two sets
    /// of dimensions. Keeping its initial setting can leave the entire active
    /// set, including line and fill controls, editable. Count distinct pairs,
    /// not how many times a drawing repeats a dimension.
    fn preset(&self, required: &BTreeSet<String>) -> Option<String> {
        let mut formulas = Vec::new();
        texts(&self.data["symbols"], &mut formulas);
        let list = self.shared.list.borrow();
        formulas.extend(list.iter().filter(|(k, _)| required.contains(k)).map(|(_, v)| v.as_str()));
        let mut pairs = BTreeMap::<_, BTreeSet<_>>::new();
        for part in formulas.into_iter().flat_map(|f| f.split("if(").skip(1)) {
            let Some((test, rest)) = part.split_once(',') else { continue };
            if !test.starts_with("Input_") || !required.contains(test) {
                continue;
            }
            let mut fields = words(rest);
            if let (Some(a), Some(b)) = (fields.next(), fields.next())
                && a != b
                && a.starts_with("Input_")
                && b.starts_with("Input_")
            {
                pairs.entry(test).or_default().insert((a, b));
            }
        }
        pairs.into_iter().filter(|(_, group)| group.len() >= 2).max_by_key(|(_, group)| group.len()).map(|(key, _)| key.to_owned())
    }

    /// The named formulas that what it draws reads.
    #[cfg(feature = "archicad")]
    fn formulas(&self) -> BTreeSet<String> {
        let mut names = self.read();
        names.retain(|name| name.starts_with("Value_"));
        names
    }

    /// The inputs that what it draws reads.
    #[cfg(feature = "archicad")]
    fn used(&self) -> BTreeSet<String> {
        let names = self.read();
        let mut used: BTreeSet<_> = self.inputs(|name| names.contains(name)).into_iter().collect();
        used.extend(self.named.keys().chain(self.lettering.inputs.keys()).filter(|name| names.contains(*name)).cloned());
        used
    }

    fn too_many_inputs(&self) -> bool {
        let declared = self.data["parameters"].as_array().map_or(0, Vec::len) + self.named.len() + self.lettering.inputs.len();
        declared > self.input_limit && self.used().len() > self.input_limit
    }

    /// How many marks have a pen that each input numbers.
    #[cfg(feature = "archicad")]
    fn marked(&self) -> BTreeMap<String, usize> {
        let (mut pens, mut inputs) = (BTreeMap::<&str, usize>::new(), BTreeMap::new());
        let marks = self.data["symbols"].as_array().into_iter().flatten();
        for pen in marks.flat_map(|mark| [&mark["pen"], &mark["fill"]["ground"]]).filter_map(Value::as_str) {
            *pens.entry(pen).or_default() += 1;
        }
        for (pen, marks) in pens {
            for name in self.shared.reads(vec![pen]) {
                *inputs.entry(name).or_default() += marks;
            }
        }
        inputs
    }

    /// The inputs that choose what is drawn, apart from the dimensions.
    #[cfg(feature = "archicad")]
    fn choices(&self) -> Vec<String> {
        let drawn = ["forms", "symbols"].map(|key| self.data[key].as_array().map_or(&[][..], Vec::as_slice));
        let tests: BTreeSet<&str> = drawn.iter().copied().flatten().filter_map(|item| item["visible"].as_str()).collect();
        let checks = self.shared.span_checks.borrow();
        let list = self.shared.list.borrow();
        let structural = list.iter().filter(|(name, _)| !checks.contains(name));
        let names = reads(tests.into_iter().collect(), structural.map(|(name, formula)| (name.as_str(), formula.as_str())));
        let inputs = self.data["parameters"].as_array().map_or(&[][..], Vec::as_slice);
        let chooses = |p: &&Value| p["kind"] != "length" && p["name"].as_str().is_some_and(|name| names.contains(name));
        inputs.iter().filter(chooses).filter_map(|p| p["name"].as_str().map(str::to_owned)).collect()
    }

    /// A mark is atomic. Never truncate its path, synthesize connections,
    /// or omit any solid or void to make a definition fit the model.
    #[cfg(feature = "archicad")]
    fn keep_plan_prefix(&mut self, issues: &mut Vec<String>) -> usize {
        let Some(marks) = self.data["symbols"].as_array_mut().filter(|v| v.len() > MAX_SYMBOLS) else { return 0 };
        // What only hides others goes first.
        marks.retain(|mark| !blank(mark));
        issues.push("plan fills that hide what is under them left out for the symbol limit".into());
        if marks.len() <= MAX_SYMBOLS {
            return 0;
        }
        let skipped = marks.len() - MAX_SYMBOLS;
        marks.truncate(MAX_SYMBOLS);
        skipped
    }

    /// A failed formatting expression can explain a missing label. It cannot
    /// decide which dimensions must be held to construct the body or its plan.
    fn lettering<T>(&mut self, read: impl FnOnce(&mut Self) -> Result<T>) -> Result<T> {
        let len = self.needs.borrow().len();
        let choice = self.shared.choice.take();
        let result = read(self);
        self.needs.borrow_mut().truncate(len);
        self.shared.choice.replace(choice);
        result
    }

    fn step(&mut self) -> Result<()> {
        self.steps += 1;
        if self.steps > self.limit {
            return Err("operation limit".into());
        }
        Ok(())
    }

    /// A name for solids that voids take apart from the others.
    fn group(&mut self) -> String {
        self.groups += 1;
        format!("Cut_{}", self.groups)
    }

    fn push(&mut self, key: &str, mut v: Value) -> Result<()> {
        if matches!(key, "forms" | "symbols")
            && let Some(expr) = &self.guard
        {
            v["visible"] = json!(expr);
        }
        #[cfg(feature = "archicad")]
        if key == "symbols" {
            gdl::inked(self, &mut v);
        }
        self.size += v.to_string().len();
        if self.size > self.byte_limit {
            return Err("generated definition too large".into());
        }
        self.data[key].as_array_mut().ok_or("expected array")?.push(v);
        Ok(())
    }

    /// Add a solid, unless the script draws only its edges there.
    #[cfg(feature = "archicad")]
    fn body(&mut self, mut form: Value) -> Result<()> {
        gdl::shadowed(self, &mut form)?;
        gdl::materials::finish(self, &mut form)?;
        let wire = match self.vars.get(gdl::WIRE).map(String::as_str) {
            None | Some("0") => return self.push("forms", form),
            Some("1") => return Ok(()),
            Some(wire) => format!("not({wire})"),
        };
        let test = match &self.guard {
            Some(guard) => format!("and({guard},{wire})"),
            None => wire,
        };
        let test = self.shared.keep(test)?;
        let outer = self.guard.replace(test);
        let result = self.push("forms", form);
        self.guard = outer;
        result
    }

    /// The part's own surfaces, line types and fills, each an input that names a material, a line style or a pattern of the user's.
    fn attributes(&mut self, scripts: &source::Scripts) {
        for (name, kind) in &scripts.named {
            if name.starts_with("glob_") || (name.starts_with("ac_") && *kind != source::MATERIAL) {
                continue;
            }
            // Input names from the part are lower case. Keep array cells disjoint from them,
            // including two cells whose current indices happen to be equal.
            let key = if let Some((base, address)) = name.split_once('[') {
                let Some(address) = address.strip_suffix(']') else { continue };
                let (row, column) = address.split_once("][").unwrap_or((address, "0"));
                format!("Input_Cell_{row}_{column}_{base}")
            } else {
                format!("Input_{name}")
            };
            if key.len() > 128 {
                continue;
            }
            self.vars.values.insert(format!("{}{name}", gdl::SURFACE), key.clone());
            self.named.insert(key, (kind, scripts.constants.get(name).cloned().unwrap_or_default()));
        }
    }

    /// Whether `choice` comes to an input that names a `kind`, or to none, whatever its tests say.
    fn names(&self, kind: &str, choice: &str) -> bool {
        self.shared.arms(choice, &mut |input| self.named.get(input).is_some_and(|(own, _)| *own == kind), 0)
    }

    /// The part's own pens, each an input that numbers one. A script goes its way by what they are here.
    fn pens(&mut self, scripts: &source::Scripts, held: &BTreeSet<String>) -> Result<()> {
        for name in scripts.pens.iter().filter(|name| !name.starts_with("ac_") && !name.starts_with("glob_")) {
            let (key, own) = (format!("Input_{name}"), scripts.constants.get(name).and_then(|own| own.parse::<i64>().ok()));
            if let Some(own) = own.filter(|_| !held.contains(&key)) {
                self.input(&key, "integer", json!(own))?;
                self.vars.values.insert(format!("{}{name}", gdl::SURFACE), key.clone());
                self.pens.insert(key);
            }
        }
        Ok(())
    }

    fn input(&mut self, name: &str, kind: &str, value: Value) -> Result<()> {
        if self.vars.contains_key(name) || name.len() > 128 || name.is_empty() {
            return Err("duplicate or invalid input".into());
        }
        self.push("parameters", json!({"name":name,"kind":kind,"value":value}))?;
        self.vars.insert(name.to_owned(), name.to_owned());
        Ok(())
    }

    /// Whether nothing has been drawn in one of the views.
    fn is_empty(&self, list: &str) -> bool {
        self.data[list].as_array().is_none_or(Vec::is_empty)
    }

    fn has_geometry(&self) -> bool {
        ["forms", "symbols"].iter().any(|k| self.data[k].as_array().is_some_and(|v| !v.is_empty()))
    }

    fn finish(self) -> Result<Value> {
        if !self.has_geometry() {
            return Err("no supported geometry".into());
        }
        self.empty_or_not()
    }

    /// A definition that may draw nothing, as an opening without a leaf does.
    fn empty_or_not(mut self) -> Result<Value> {
        if self.data["name"].as_str().is_none_or(|n| n.trim().is_empty()) {
            return Err("missing object name".into());
        }
        if let Some(forms) = self.data["forms"].as_array_mut() {
            gdl::settle(forms);
        }
        let used = self.read();
        let read: BTreeSet<_> = used.iter().filter(|name| name.starts_with("Value_")).collect();
        let mut measures = self.shared.measures.take();
        for (name, (local, value)) in &measures {
            if read.contains(name)
                && let Some(input) = local["measure"]["input"].as_str()
            {
                self.lettering.inputs.entry(input.to_owned()).or_insert_with(|| value.clone());
            }
        }
        for (name, value) in std::mem::take(&mut self.lettering.inputs) {
            if used.contains(&name) {
                self.input(&name, "text", json!(value))?;
            }
        }
        let numeric = self.inputs(|name| used.contains(name)).len();
        let list = self.shared.list.take();
        let coats = self.coats(&list, numeric)?;
        let used: Vec<_> = list
            .into_iter()
            .filter(|(name, _)| read.contains(name))
            .map(|(name, formula)| match coats.get(&name) {
                Some((kind, choice)) => json!({"name":name,"kind":kind,"formula":choice}),
                None => measures.remove(&name).map_or_else(|| json!({"name":name,"formula":formula}), |(local, _)| local),
            })
            .collect();
        if !used.is_empty() {
            self.data["locals"] = Value::Array(used);
        }
        Ok(self.data)
    }
}

#[cfg(feature = "archicad")]
impl Builder {
    /// Add the inputs that what it draws takes its materials, its line types and its patterns from. Returns the named choices among
    /// them, each with its kind and as the object's own formula, where none at all is 0.
    fn coats(&mut self, list: &[(String, String)], numeric: usize) -> Result<BTreeMap<String, (&'static str, String)>> {
        let mut found = Coats::default();
        for name in self.data["forms"].as_array().into_iter().flatten().filter_map(|form| form["material"].as_str()) {
            found.add(list, source::MATERIAL, name)?;
        }
        // Materials first, then what the most marks are drawn in, as long as the object has room for another input.
        let room = self.input_limit.saturating_sub(numeric + found.inputs.len());
        let mut marks: BTreeMap<String, (&'static str, usize, bool)> = BTreeMap::new();
        for mark in self.data["symbols"].as_array().into_iter().flatten() {
            for (kind, name) in [(source::LINE_STYLE, &mark["style"]), (source::FILL_PATTERN, &mark["fill"]["pattern"])] {
                if let Some(name) = name.as_str() {
                    let uses = marks.entry(name.to_owned()).or_insert((kind, 0, true));
                    uses.1 += 1;
                    uses.2 &= mark["fill"][gdl::OUTLINED].is_null();
                }
            }
        }
        let mut names: Vec<_> = marks.iter().collect();
        names.sort_by_key(|(_, (_, uses, _))| std::cmp::Reverse(*uses));
        let (materials, mut left, mut areas) = (found.inputs.len(), BTreeSet::new(), BTreeSet::new());
        for (name, (kind, _, bare)) in names {
            let mut own = Coats::default();
            own.add(list, kind, name)?;
            let more = own.inputs.keys().filter(|input| !found.inputs.contains_key(*input)).count();
            if found.inputs.len() - materials + more > room {
                left.insert(name.clone());
                continue;
            }
            if !bare {
                areas.extend(own.inputs.keys().cloned());
            }
            found.inputs.extend(own.inputs);
            found.choices.extend(own.choices);
        }
        for mark in self.data["symbols"].as_array_mut().into_iter().flatten().filter_map(Value::as_object_mut) {
            if mark.get("style").and_then(Value::as_str).is_some_and(|name| left.contains(name)) {
                mark.remove("style");
            }
            if let Some(fill) = mark.get_mut("fill").and_then(Value::as_object_mut) {
                fill.remove(gdl::OUTLINED);
                if fill.get("pattern").and_then(Value::as_str).is_some_and(|name| left.contains(name)) {
                    fill.insert("pattern".into(), json!(""));
                }
            }
        }
        // A part tells its fills by their numbers in a project it does not name. The one that is all pen is that everywhere, and an
        // area with no outline would not be seen without any.
        let solid = |name: &String, kind: &str| {
            let own = self.named.get(name).and_then(|(_, index)| number(index).ok());
            kind == source::FILL_PATTERN && (own == Some(gdl::FOREGROUND) || own != Some(gdl::BACKGROUND) && !areas.contains(name))
        };
        let inputs: Vec<_> = found.inputs.iter().map(|(name, kind)| (name, *kind, solid(name, kind))).collect();
        if inputs.iter().any(|(.., solid)| *solid) {
            self.data["fill_patterns"] = json!({ SOLID: {"target":"drafting"} });
        }
        let known = self.data["parameters"].as_array_mut().ok_or("expected array")?;
        known.extend(inputs.into_iter().map(|(name, kind, solid)| json!({"name":name,"kind":kind,"value":if solid { SOLID } else { "" }})));
        Ok(found.choices)
    }
}

/// The pattern that is all pen, as a new project calls it.
#[cfg(feature = "archicad")]
pub(super) const SOLID: &str = "Solid fill";

/// The inputs that name an attribute, with the kind of each, and the named choices among them.
#[cfg(feature = "archicad")]
#[derive(Default)]
struct Coats {
    inputs: BTreeMap<String, &'static str>,
    choices: BTreeMap<String, (&'static str, String)>,
}

#[cfg(feature = "archicad")]
impl Coats {
    /// Take `name`, an input or a choice of `list`, with all it may come to.
    fn add(&mut self, list: &[(String, String)], kind: &'static str, name: &str) -> Result<()> {
        if name.starts_with("Input_") {
            self.inputs.insert(name.into(), kind);
        }
        let mut next: Vec<_> = Some(name.to_owned()).filter(|name| name.starts_with("Value_")).into_iter().collect();
        while let Some(name) = next.pop() {
            if self.choices.contains_key(&name) {
                continue;
            }
            let formula = Shared::lookup(list, &name).ok_or("missing choice of a surface")?;
            let own = self.choice(formula, kind, &mut next, 0)?;
            self.choices.insert(name, (kind, own));
        }
        Ok(())
    }

    fn choice(&mut self, formula: &str, kind: &'static str, next: &mut Vec<String>, depth: u8) -> Result<String> {
        if formula == "0" {
            return Ok("0".into());
        }
        if let Some(inner) = formula.strip_prefix("if(").and_then(|s| s.strip_suffix(')')) {
            let [test, yes, no] = arguments(inner)?[..] else { return Err("invalid choice of a surface".into()) };
            if depth > 32 {
                return Err("nested choice of a surface".into());
            }
            let mut arm = |formula: &str| self.choice(formula, kind, next, depth + 1);
            return Ok(format!("if({test},{},{})", arm(yes)?, arm(no)?));
        }
        if formula.starts_with("Value_") {
            next.push(formula.into());
        } else {
            self.inputs.insert(formula.into(), kind);
        }
        Ok(formula.into())
    }
}

#[cfg(feature = "archicad")]
fn numeric(s: &str) -> Option<f64> {
    s.trim().parse::<f64>().ok().filter(|x| x.is_finite() && x.abs() <= 1e12)
}
#[cfg(feature = "archicad")]
fn number(s: &str) -> Result<f64> {
    numeric(s).ok_or_else(|| "invalid number".into())
}
#[cfg(feature = "archicad")]
fn short(s: &str) -> String {
    s.chars().take(64).collect()
}
#[cfg(feature = "archicad")]
fn add(a: &str, b: &str) -> String {
    match (a, b) {
        ("0", _) => b.into(),
        (_, "0") => a.into(),
        _ => format!("({a})+({b})"),
    }
}

#[cfg(feature = "archicad")]
fn limited(text: String) -> Result<String> {
    if text.len() > 900 { Err("formula too long".into()) } else { Ok(text) }
}

#[cfg(feature = "archicad")]
fn string(s: &str) -> Result<String> {
    if s.starts_with('\'') && s.ends_with('\'') && s.len() >= 2 && !s[1..s.len() - 1].contains('\'') {
        return Ok(s[1..s.len() - 1].to_owned());
    }
    serde_json::from_str::<String>(s).map_err(|_| "expected a quoted string".to_string())
}

#[cfg(feature = "archicad")]
fn unit_suffix(s: &str, index: usize, c: char) -> bool {
    matches!(c, '"' | '\'') && index > 0 && s.as_bytes()[index - 1].is_ascii_digit()
}

#[cfg(feature = "archicad")]
fn arguments(s: &str) -> Result<Vec<&str>> {
    arguments_up_to(s, 257)
}
#[cfg(feature = "archicad")]
fn arguments_up_to(s: &str, max: usize) -> Result<Vec<&str>> {
    if s.trim().is_empty() {
        return Ok(Vec::new());
    }
    let mut args = Vec::new();
    let mut start = 0;
    let mut quote = None;
    let mut level = 0;
    let mut escape = false;
    for (i, c) in s.char_indices() {
        if escape {
            escape = false;
            continue;
        }
        if c == '\\' && quote.is_some() {
            escape = true;
            continue;
        }
        if quote == Some(c) {
            quote = None;
            continue;
        }
        if quote.is_some() {
            continue;
        }
        match c {
            '"' | '\'' | '\u{60}' if !unit_suffix(s, i, c) => quote = Some(c),
            '(' => level += 1,
            ')' => level -= 1,
            ',' if level == 0 => {
                args.push(s[start..i].trim());
                start = i + 1;
            }
            _ => (),
        }
        if !(0..=32).contains(&level) || args.len() >= max {
            return Err("invalid parameter list".into());
        }
    }
    if quote.is_some() || level != 0 {
        return Err("unclosed argument".into());
    }
    args.push(s[start..].trim());
    Ok(args)
}
