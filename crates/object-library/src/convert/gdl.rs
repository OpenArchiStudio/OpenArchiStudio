//! Translate a bounded subset of GDL. Unresolved expressions never become zero.
use super::*;
pub(super) mod access;
mod algebra;
mod array;
mod bent;
pub(super) mod bodies;
mod cases;
mod cells;
mod contour;
mod cut;
mod queue;
// Scalar parameters can occupy both names. Keep space for a full table,
// its copy and the script's local variables, without reserving any of it.
const MAX_VARIABLES: usize = 2 * (source::MAX_SOURCE_FIELDS + source::MAX_ARRAY_CELLS) + 8192;
pub(super) use algebra::Comparisons;
pub(super) use array::LoopNames;
pub(super) use cases::{ChoiceAnswers, Questions, settled};
pub(super) use cut::{Cut, settle};
pub(super) use flow::Loaded;
mod expr;
mod faces;
mod flow;
mod frame;
pub(super) mod labels;
mod leaning;
pub(super) mod lists;
mod mapping;
pub(super) use mapping::adds_projections;
mod snaps;
use snaps::plan_point;
mod mass;
pub(super) mod materials;
pub(super) mod outputs;
mod polyops;
mod prism;
mod profiles;
mod reckon;
mod roles;
#[cfg(test)]
mod script_tests;
mod section;
mod settings;
mod skin;
mod spline;
pub(super) mod surfaces;
pub(super) mod tiles;
use frame::Frame;
use openarchistudio_oas::{FILL_DISC_SIDES, MAX_COMPACT_FILL_POINTS, MAX_LOOP_POINTS, max_fill_loops};

/// When the plan script projects the model: never, always, for the inputs that
/// pass a test, or in a view of its own that the model's top view is not.
#[derive(Clone, Default, PartialEq)]
enum Projection {
    #[default]
    Never,
    When(String),
    Always,
    Other,
}

/// Pass values by copy, including all indexed entries of a named array.
/// A formula is never parsed as a name in the caller's scope.
#[derive(PartialEq, Clone)]
enum Binding {
    Number(String),
    /// The number of a surface, and which input's it is.
    Surface(String, String),
    Text(String),
    /// Declared dimensions, the live length of a growing list, and
    /// the cells of all branches (kind, subscript and value).
    Array(String, Option<String>, Vec<(&'static str, String, String)>),
    Dictionary(Vec<(String, String, String)>),
}

// A field path cannot collide with an ordinary GDL variable name.
// Store leaves in the same journal as scalar and indexed variables.
const FIELDS: [&str; 6] = ["", "string:", "dict:", "array:", cells::OPEN, SURFACE];
/// Beside the number of a surface, the object's own input that stands for it, or a choice among several.
pub(super) const SURFACE: &str = "surface:";

/// A scalar has at most 128 bytes in its name. Looking up its other
/// representations should not allocate a String for every absent key.
/// Indexed names and dictionary paths can be longer; never truncate them.
fn with_tag<T>(prefix: &str, name: &str, use_key: impl FnOnce(&str) -> T) -> T {
    let mut buffer = [0; 144];
    if let Some(key) = buffer.get_mut(..prefix.len() + name.len()) {
        key[..prefix.len()].copy_from_slice(prefix.as_bytes());
        key[prefix.len()..].copy_from_slice(name.as_bytes());
        if let Ok(key) = std::str::from_utf8(key) {
            return use_key(key);
        }
    }
    use_key(&format!("{prefix}{name}"))
}

fn tagged<'a>(vars: &'a BTreeMap<String, String>, prefix: &str, name: &str) -> Option<&'a String> {
    with_tag(prefix, name, |key| vars.get(key))
}

fn descendants(vars: &BTreeMap<String, String>, prefix: String) -> impl Iterator<Item = (&String, &String)> {
    vars.range(prefix.clone()..).take_while(move |(key, _)| key.starts_with(&prefix))
}

fn has_field(vars: &BTreeMap<String, String>, path: &str) -> bool {
    FIELDS.iter().any(|prefix| {
        let name = format!("{prefix}{path}");
        vars.contains_key(&name)
            || descendants(vars, format!("{name}.")).next().is_some()
            || descendants(vars, format!("{name}[")).next().is_some()
    })
}

impl Binding {
    /// The fields of a dictionary by its name.
    fn fields(b: &Builder, key: &str) -> Result<Self> {
        let mut fields = Vec::new();
        for prefix in FIELDS {
            for (path, value) in descendants(&b.vars, format!("{prefix}{key}.")) {
                fields.push((prefix.to_owned(), path[prefix.len() + key.len()..].to_owned(), value.clone()));
            }
        }
        if fields.is_empty() { Err("undeclared dictionary".into()) } else { Ok(Self::Dictionary(fields)) }
    }

    fn read(b: &mut Builder, source: &str) -> Result<Self> {
        let raw = source.trim();
        let lower;
        let name = if raw.bytes().all(|c| c.is_ascii() && !c.is_ascii_uppercase()) {
            raw
        } else {
            lower = raw.to_lowercase();
            &lower
        };
        if (name.contains('.') || tagged(&b.vars, "dict:", name).is_some())
            && let Ok(key) = expr::key(b, source)
            && (b.vars.contains_key(&format!("dict:{key}"))
                || key.contains('.') && FIELDS.iter().any(|p| descendants(&b.vars, format!("{p}{key}.")).next().is_some()))
        {
            let Self::Dictionary(fields) = Self::fields(b, &key).unwrap_or(Self::Dictionary(Vec::new())) else {
                return Err("undeclared dictionary".into());
            };
            b.steps += fields.len();
            b.step()?;
            return Ok(Self::Dictionary(fields));
        }
        if source.contains('[')
            && let Ok(key) = expr::target(b, source)
            && key.contains(cells::INDEX)
            && let Ok(Self::Dictionary(fields)) =
                cells::read(b, &key, &|cell| Self::fields(b, cell), &|test, a, c| cells::either(&b.shared, test, a, c))
        {
            b.steps += fields.len();
            b.step()?;
            return Ok(Self::Dictionary(fields));
        }
        if let Some(size) = tagged(&b.vars, "array:", name).cloned() {
            let length = cells::copied_length(b, name, &size)?;
            let prefix = format!("{name}[");
            let mut cells = Vec::new();
            for kind in ["", "string:", SURFACE] {
                for (key, value) in descendants(&b.vars, format!("{kind}{prefix}")) {
                    cells.push((kind, key[kind.len() + name.len()..].to_string(), value.clone()));
                }
            }
            b.steps += cells.len();
            b.step()?;
            return Ok(Self::Array(size, length, cells));
        }
        let value = expr::rhs_with_outputs(b, source)?;
        if value.starts_with('"') {
            return Ok(Self::Text(string(&value)?));
        }
        // Only a variable on its own hands its surface on.
        if expr::identifier(name) {
            return Ok(match tagged(&b.vars, SURFACE, name) {
                Some(surface) if surface != "0" => Self::Surface(value, surface.clone()),
                _ => Self::Number(value),
            });
        }
        let Ok(key) = expr::target(b, source) else { return Ok(Self::Number(value)) };
        let own = |key: &str| Ok(tagged(&b.vars, SURFACE, key).cloned().unwrap_or_else(|| "0".into()));
        let surface = cells::read(b, &key, &own, &|test, a, c| b.shared.keep(format!("if({test},{a},{c})")))?;
        Ok(if surface == "0" { Self::Number(value) } else { Self::Surface(value, surface) })
    }

    fn set(mut self, vars: &mut Variables, name: String) -> Result<()> {
        if let Some((list, _)) = name.split_once('[')
            && vars.get(&format!("array:{list}")).is_some_and(|size| cells::variable_columns(size).is_some())
        {
            return Err("dynamic array size".into());
        }
        if tagged(vars, "dict:", &name).is_some() && !name.contains('.') && !matches!(&self, Self::Dictionary(_)) {
            // What nobody has set has no fields.
            if !matches!(&self, Self::Number(value) if value == "0") {
                return Err("cannot change dictionary type".into());
            }
            self = Self::Dictionary(Vec::new());
        }
        if with_tag("dict:", &name, |key| vars.remove(key)).is_some() || name.contains('.') {
            for prefix in FIELDS {
                for suffix in [".", "["] {
                    let keys = descendants(vars, format!("{prefix}{name}{suffix}")).map(|(k, _)| k.clone()).collect::<Vec<_>>();
                    for key in keys {
                        vars.remove(&key);
                    }
                }
            }
        }
        // A write breaks the link even if it writes the same spelling.
        // Only a proven copy can install a new one after this assignment.
        if with_tag("string:", &name, |key| vars.remove(key)).is_some() {
            vars.remove(&format!("{}{name}", labels::INPUT));
        }
        // A numeric assignment replaces this slot directly, including
        // the original value in the enclosing branch's undo journal.
        if !matches!(self, Self::Number(_) | Self::Surface(..)) {
            vars.remove(&name);
        }
        with_tag(SURFACE, &name, |key| vars.remove(key));
        with_tag(cells::OPEN, &name, |key| vars.remove(key));
        if with_tag("array:", &name, |key| vars.remove(key)).is_some() {
            for prefix in ["", "string:", SURFACE, labels::INPUT].map(|kind| format!("{kind}{name}[")) {
                let keys =
                    vars.range(prefix.clone()..).take_while(|(k, _)| k.starts_with(&prefix)).map(|(k, _)| k.clone()).collect::<Vec<_>>();
                for key in keys {
                    vars.remove(&key);
                }
            }
        }
        match self {
            Self::Number(value) => {
                vars.assign(name, value);
            }
            Self::Surface(value, surface) => {
                vars.insert(format!("{SURFACE}{name}"), surface);
                vars.assign(name, value);
            }
            Self::Text(value) => {
                vars.insert(format!("string:{name}"), value);
            }
            Self::Dictionary(fields) => {
                vars.insert(format!("dict:{name}"), String::new());
                for (prefix, path, value) in fields {
                    if name.len() + path.len() > 255 {
                        return Err("dictionary path limit".into());
                    }
                    vars.insert(format!("{prefix}{name}{path}"), value);
                }
            }
            Self::Array(size, length, cells) => {
                if name.contains('[') {
                    return Err("nested array binding".into());
                }
                vars.insert(format!("array:{name}"), size);
                if let Some(length) = length {
                    vars.insert(format!("{}{name}", cells::OPEN), length);
                }
                for (kind, index, value) in cells {
                    vars.insert(format!("{kind}{name}{index}"), value);
                }
            }
        }
        if vars.len() > MAX_VARIABLES {
            return Err("variable limit".into());
        }
        Ok(())
    }
}

pub(super) struct Attempt {
    pub(super) dialog: bool,
    /// How thick the frame of a door or a window is, in millimetres.
    pub(super) depth: String,
    /// The model's script placed the bodies stored with the part itself.
    pub(super) stored: bool,
    pub(super) stopped: [bool; 2],
}

pub(super) fn translate(
    catalog: &Catalog,
    loaded: &Loaded,
    entry: &Entry,
    scripts: &source::Scripts,
    b: &mut Builder,
    issues: &mut Vec<String>,
    dialog_only: bool,
) -> Result<Attempt> {
    let mut ctx = Context::for_part(catalog, loaded, issues, entry, scripts, b);
    let depth = ctx.frame_depth.as_deref().map_or("0".to_owned(), mm);
    let mut inputs = b.vars.clone();
    b.shared.structural = true;
    let derived = ctx.settle(b, entry, scripts, &mut inputs);
    // Speculative settings reads do not describe what either drawing requested.
    b.component.set(None);
    if b.size_trial && !derived {
        return Err("no verified opening dimensions".into());
    }
    let mut stopped = [false; 2];
    for dialog in [false, true] {
        // Some parts intentionally draw nothing without a model view option.
        // Try the part's own settings preview for the view that is empty.
        // Keep the same source and operation budgets.
        if dialog_only && !dialog {
            continue;
        }
        if dialog && !dialog_only {
            if !(b.is_empty("forms") || b.is_empty("symbols")) || !ctx.view_options_missing || !ctx.uses_preview {
                break;
            }
            ctx.warn("no shape with missing view options, retrying in settings dialog preview");
        }
        ctx.dialog = dialog;
        for (index, (role, list)) in [("3DSC", "forms"), ("2DSC", "symbols")].into_iter().enumerate() {
            if !b.is_empty(list) || dialog && ctx.model_option_used[index] {
                continue;
            }
            b.shared.structural = role != "2DSC";
            stopped[index] = false;
            if index == 1 {
                ctx.projection = Projection::Never;
                b.plan_points.clear();
                b.projected_points.clear();
                b.plan_valid_if.clear();
                b.edge_valid_if = None;
                b.ordered_plan = false;
            }
            let prior = b.needs.borrow().len();
            if let Err(e) = ctx.cases(b, entry, scripts, role, &inputs, 0) {
                b.evidence.stopped(b, prior);
                stopped[index] = true;
                if index == 1 && (!b.plan_points.is_empty() || !b.projected_points.is_empty()) {
                    b.plan_points.clear();
                    b.projected_points.clear();
                    ctx.warn("hotspot2 requires mapping");
                }
                // The preview retries only an empty view. When a speculative
                // replacement must finish both views, a stopped nonempty
                // model already rules it out. Keep inspecting both views
                // when looking for the first usable set of inputs.
                if index == 0 && b.require_both && !b.is_empty(list) {
                    b.evidence.attempt(b.steps);
                    return Ok(Attempt { dialog, depth, stored: ctx.bodies.contains_key(&entry.path), stopped: [true; 2] });
                }
                if dialog {
                    ctx.warn(&format!("dialog: {e}"));
                } else {
                    ctx.warn(&e);
                }
            }
        }
    }
    // A part without a plan script shows its stored drawing.
    let level = ctx.origins[1].clone();
    let scripted = scripts.by_role.get("2DSC").is_some_and(|script| !script.trim().is_empty());
    if !scripted && !dialog_only && b.is_empty("symbols") && entry.part.as_ref().is_some_and(|part| part.drawing_section.is_some()) {
        b.guard = None;
        if let Err(why) = ctx.fragment(b, entry, &level, None, false) {
            ctx.warn(&why);
        }
    }
    // Distinct polygon topologies can cross this threshold together even
    // when no single plan does. Keep the original line sequence for the
    // comparison of the active marks and all subsequent sizes.
    if !b.ordered_plan
        && let Some(lines) =
            b.data["symbols"].as_array_mut().filter(|v| v.len() > 64 && v.iter().filter(|m| m["text"].is_null()).take(65).count() > 64)
    {
        chain_lines(lines);
    }
    if b.lettering.estimated_width.get() {
        ctx.warn("widths of texts estimated from the usual width of letters");
    }
    if b.lettering.used_defaults.get() {
        ctx.warn("label text formatting uses default settings where the placement supplied none");
    }
    if b.texture_issue {
        ctx.warn("texture coordinates require mapping");
    }
    if !b.unset.borrow().is_empty() {
        let names: Vec<_> = b.unset.borrow().iter().take(8).map(|name| short(name)).collect();
        ctx.warn(&format!("variables nothing sets, read as zero: {}", names.join(", ")));
    }
    if !b.has_geometry()
        && let Some((source, name)) = b.component.get()
    {
        ctx.warn(&format!("component requested unavailable {name} from {source}"));
    }
    // A plan script that ran to its end says all there is in the plan.
    if !stopped[1] && b.data["symbols"].as_array().is_some_and(|v| !v.is_empty()) {
        match std::mem::take(&mut ctx.projection) {
            Projection::Never => b.data["plan_forms"] = json!(0),
            Projection::When(test) => b.data["plan_forms"] = json!(test),
            Projection::Always => b.data["plan_forms"] = json!(1),
            Projection::Other => {}
        }
    }
    b.evidence.attempt(b.steps);
    Ok(Attempt { dialog: ctx.dialog, depth, stored: ctx.bodies.contains_key(&entry.path), stopped })
}

// Preserve drawing order, every vertex, each pen and visibility predicate.
// Closed paths stay separate, even when two outlines share a corner.
fn chain_lines(lines: &mut Vec<Value>) {
    for mut item in std::mem::take(lines) {
        if let Some(last) = lines.last_mut()
            && ["visible", "repeat", "pen", "style", "order"].iter().all(|key| last.get(key) == item.get(key))
            && let Some(previous) = last.get_mut("line").and_then(Value::as_array_mut)
            && let Some(next) = item.get_mut("line").and_then(Value::as_array_mut)
            && next.len() == 2
            && previous.len() < openarchistudio_oas::MAX_LINE_POINTS
            && previous.first() != previous.last()
        {
            if previous.len() == 2 && (previous.first() == next.first() || previous.first() == next.last()) {
                previous.reverse();
            }
            if previous.last() == next.first() {
                previous.push(next[1].take());
                continue;
            }
            if previous.last() == next.last() {
                previous.push(next[0].take());
                continue;
            }
        }
        lines.push(item);
    }
}

const PREVIEW_PLACEMENT: &[&str] = &["symb_rotangle", "symb_mirrored", "symb_pos_x", "symb_pos_y", "symb_pos_z", "wido_position"];
/// Attributes a placement takes from its settings and its wall. A library part alone has neither, so each is the first.
const SYMBOL_ATTRIBUTES: &[&str] =
    &["symb_linetype", "symb_fill", "symb_fill_pen", "symb_fbgd_pen", "symb_sect_pen", "symb_view_pen", "symb_mat"];
const WALL_ATTRIBUTES: &[&str] = &[
    "wall_linetype",
    "wall_fill",
    "wall_fill_pen",
    "wall_fbgd_pen",
    "wall_sect_pen",
    "wall_view_pen",
    "wall_mat_a",
    "wall_mat_b",
    "wall_mat_edge",
];
/// What a script reads the thickness of a straight wall by, and how deep in it a door or a window sits.
pub(crate) const WALL_THICKNESS: &[&str] = &["wall_thickness", "wall_start_thickness", "wall_end_thickness"];
pub(crate) const WALL_REVEAL: &[&str] = &["wido_sill"];

type MacroKey = (String, String, String);
type LoadedMacro = (usize, std::rc::Rc<source::Scripts>);

/// Statements that draw a body or a face.
const BODIES: &[&str] = &[
    "arc",
    "armc",
    "arme",
    "bbox",
    "beam",
    "binary",
    "block",
    "body",
    "bprism_",
    "brick",
    "bwall_",
    "circle",
    "cone",
    "coons",
    "coor",
    "coor{2}",
    "coor{3}",
    "cprism_",
    "cprism_{2}",
    "cprism_{3}",
    "cprism_{4}",
    "croof_",
    "croof_{2}",
    "croof_{3}",
    "croof_{4}",
    "cslab_",
    "cwall_",
    "cwall_{2}",
    "cwall_{3}",
    "cylind",
    "edge",
    "elbow",
    "ellips",
    "extrude",
    "extrude{2}",
    "fprism_",
    "hprism_",
    "mass",
    "mass{2}",
    "mesh",
    "pgon",
    "pgon{2}",
    "pgon{3}",
    "plane",
    "plane_",
    "poly",
    "poly_",
    "prism",
    "prism_",
    "pyramid",
    "revolve",
    "revolve{2}",
    "revolve{3}",
    "revolve{4}",
    "revolve{5}",
    "rect",
    "ruled",
    "ruled{2}",
    "ruledsegmented",
    "ruledsegmented{2}",
    "slab",
    "slab_",
    "sphere",
    "sprism_",
    "sprism_{2}",
    "sprism_{3}",
    "sprism_{4}",
    "sweep",
    "sweepgroup",
    "tube",
    "tube{2}",
    "tubea",
    "vect",
    "vert",
    "vert{2}",
    "xwall_",
    "xwall_{2}",
    "xwall_{3}",
];

/// The variable that says whether bodies are drawn by their edges alone. No script can name it, and it joins after a branch
/// as the others do.
pub(super) const WIRE: &str = "\u{2}wire";
/// A body's solar shadow settings, joined numerically like WIRE across conditional directives.
/// An unset variable reads as zero, hence automatic casting and receiving by default.
const SHADOW_CAST: &str = "\u{2}shadowCast";
const NO_RECEIVE: &str = "\u{2}noReceive";
/// How many sides a round body has.
const RESOL: &str = "\u{2}resol";
// The numeric indicator for a current resolution directive. Branch joins
// preserve it as a 0/1 expression independently of the segment count.
const EXPLICIT_RESOL: &str = "\u{2}explicitResol";
/// The index of the fill that areas of a plan are drawn with.
const FILL: &str = "\u{2}fill";
/// The input that names that fill, and the one that names the line type a plan draws with, as a surface has its own.
const HATCH: &str = "surface:\u{2}fill";
const LINE: &str = "surface:\u{2}line";
/// How high the letters of the text style are, in millimetres of the drawing. The styles a script describes add their names.
const STYLE: &str = "\u{2}style";
/// The pen a plan draws with: a number, or a formula of one.
const PEN: &str = "\u{2}pen";
/// The script's current plan priority. Zero is internal, for an arm before its first DRAWINDEX.
const ORDER: &str = "\u{2}order";
/// The pen the placement of the object has of its own, which no part of a library knows.
const OWN: &str = "-1";
/// Ordinary polygons and solid profiles. Plan regions can instead use the
/// shared compact-fill budget, counting generated chords and holes together.
const POLYGON_ROWS: usize = 512;
/// The fills Archicad paints with its pen alone and with its background alone. Every project has them there.
pub(super) const FOREGROUND: f64 = 64.;
pub(super) const BACKGROUND: f64 = 65.;
/// Says of a fill that its polygon is outlined too, until the object is done.
pub(super) const OUTLINED: &str = "outlined";

/// The same section is inspected whenever a part is tried with another set of
/// inputs. Only the presence of a word or a call is independent of the trial.
#[derive(Default)]
struct SourceFacts {
    words: BTreeMap<&'static str, bool>,
    ind: Option<bool>,
    role_reads: Option<roles::Reads>,
    // Only shared by placements. Record the names of this section alone:
    // another variant may call a different set of macros.
    parsed: Option<(std::rc::Rc<flow::Program>, BTreeSet<String>)>,
}

/// Private to one part. Match the entire source so even a macro name shared
/// by two library revisions cannot give the other one's warnings. Past the
/// cache budget keep inspecting each section as usual.
#[derive(Default)]
pub(super) struct Reviews {
    scripts: BTreeMap<Box<str>, SourceFacts>,
    bytes: usize,
    defaults: roles::Defaults,
}

impl Reviews {
    fn facts(&mut self, source: &str) -> Option<&mut SourceFacts> {
        if !self.scripts.contains_key(source) {
            if self.scripts.len() >= 128 || source.len() > (1 << 20) - self.bytes {
                return None;
            }
            self.scripts.insert(source.into(), SourceFacts::default());
            self.bytes += source.len();
        }
        self.scripts.get_mut(source)
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ViewSource {
    Active,
    // Use the loaded library's default now, but keep a link for other views.
    OtherView,
    Library,
    // No installed part. Only views that store this field can answer.
    Saved(bool),
}

struct Context<'a> {
    catalog: &'a Catalog<'a>,
    issues: &'a mut Vec<String>,
    stack: Vec<String>,
    remaining: usize,
    loaded: &'a Loaded,
    /// The scripts gone over for what they ask of the place.
    seen: BTreeMap<(String, String), roles::Seen>,
    dialog: bool,
    view_options_missing: bool,
    model_option_used: [bool; 2],
    uses_preview: bool,
    straight_wall: bool,
    /// The main placement determines which markers its helpers query.
    door: bool,
    /// The part belongs in an element, not in a room of its own.
    hosted: bool,
    opening: Option<&'a Opening>,
    frame_depth: Option<String>,
    /// Where the model's and the plan's script start.
    origins: [Frame; 2],
    /// What the scripts read of the wall it stands in, by name.
    wall: Vec<(String, String)>,
    bodies: BTreeMap<String, std::rc::Rc<Vec<crate::solid::Body>>>,
    drawings: BTreeMap<String, std::rc::Rc<crate::drawing::Drawing>>,
    projection: Projection,
    /// What the parameter script has set, while it runs.
    settings: Option<settings::Settings>,
    /// What the parameter script lets the inputs be, while that is what it is run for.
    lists: Option<lists::Lists>,
    access: Option<access::Access>,
    /// The parameter buffer on its way into a macro or out of it.
    handed: queue::Buffer,
    /// How many conditions, loops and subroutines stand in one another now, those of the macros together.
    deep: usize,
}

impl<'a> Context<'a> {
    /// Settings, the dialog and both views see the same placement, also inside macros.
    fn for_part(
        catalog: &'a Catalog<'a>,
        loaded: &'a Loaded,
        issues: &'a mut Vec<String>,
        entry: &'a Entry,
        scripts: &source::Scripts,
        b: &Builder,
    ) -> Self {
        let straight_wall = entry.part.as_ref().is_some_and(Part::is_opening);
        let opening = entry.part.as_ref().and_then(|part| part.opening.as_ref());
        let frame_depth = opening
            .and_then(|o| super::host::frame_depth(o, scripts))
            .map(|mm| (mm / 1000.).to_string())
            .or_else(|| b.vars.get(super::host::FRAME).cloned());
        let hosted = straight_wall || entry.part.as_ref().is_some_and(|part| part.signature != "GSYM");
        let mut ctx = Self { straight_wall, hosted, frame_depth, opening, ..Self::new(catalog, loaded, issues) };
        if straight_wall {
            ctx.door = entry.part.as_ref().is_some_and(|part| !super::host::is_window(part));
            ctx.origins = Frame::on_wall(super::host::FACE);
            let own = |name: &&str| Some(((*name).to_owned(), b.vars.get(*name)?.clone()));
            ctx.wall = WALL_THICKNESS.iter().chain(WALL_REVEAL).filter_map(own).collect();
        }
        ctx
    }

    fn new(catalog: &'a Catalog<'a>, loaded: &'a Loaded, issues: &'a mut Vec<String>) -> Self {
        Self {
            catalog,
            issues,
            stack: Vec::new(),
            remaining: 32 << 20,
            loaded,
            seen: BTreeMap::new(),
            straight_wall: false,
            door: false,
            hosted: false,
            frame_depth: None,
            opening: None,
            origins: Default::default(),
            wall: Vec::new(),
            dialog: false,
            view_options_missing: false,
            model_option_used: [false; 2],
            uses_preview: false,
            bodies: BTreeMap::new(),
            drawings: BTreeMap::new(),
            projection: Projection::Never,
            settings: None,
            lists: None,
            access: None,
            handed: queue::Buffer::default(),
            deep: 0,
        }
    }
}

/// What a view drew: its forms, its marks and where it projects the model.
type Drawn = ([Vec<Value>; 2], Projection);

/// A restricted contour can only contribute new bodies. Retain the
/// exact source predicate, including its calling branch. Other branches
/// do not have to satisfy it, even when they share the same source array.
fn contour_domain(b: &mut Builder, condition: String) -> Result<()> {
    let trial = b.loop_cases.as_mut().filter(|t| t.try_contours && !t.active.is_empty()).ok_or("dynamic polygon edge")?;
    trial.before_contour.get_or_insert(b.data["forms"].as_array().ok_or("missing forms")?.len());
    let mut guard = b.guard.clone();
    for (test, yes) in &b.shared.answers {
        let when = if *yes { test.clone() } else { flow::negated(test) };
        guard = flow::guard(&b.shared, &guard, &when)?;
    }
    let domain = match guard {
        Some(test) => b.shared.keep(format!("or(not({test}),{condition})"))?,
        None => condition,
    };
    if trial.domains.len() >= 64 && !trial.domains.contains(&domain) {
        return Err("polygon domain limit".into());
    }
    trial.domains.insert(domain);
    Ok(())
}

/// The low three bits of a prism edge select line visibility. Only
/// discard them when every possible status specifies the same ordinary
/// edge or arc, including its side face (8) and the separate high bit (64).
fn closed_prism_edge(b: &Builder, status: &str) -> Option<i32> {
    let codes = cells::whole(b, status)?;
    let first = *codes.first()?;
    let code = first / 100 * 100;
    let mask = first % 100;
    if !matches!(code, 0 | 1000 | 2000 | 3000 | 4000) || !matches!(mask, 8..=15 | 72..=79) {
        return None;
    }
    let base = code + (mask & !7);
    codes.iter().all(|n| (base..=base + 7).contains(n)).then_some(base as i32)
}

/// A loop can test for an early return to the start at each vertex
/// of an inner ring. Keep its explicit closing row. Draw the additional
/// body only when the script walks the intervening edges without a break.
fn inner_edge(b: &mut Builder, status: &str) -> Result<i32> {
    let why = "dynamic polygon edge";
    let args = arguments(status.strip_prefix("if").and_then(algebra::inner).ok_or(why)?)?;
    let [test, yes, no] = args.as_slice() else { return Err(why.into()) };
    let (other, condition) = match (*yes, *no) {
        ("-1", other) => (other, flow::negated(test)),
        (other, "-1") => (other, test.to_string()),
        _ => return Err(why.into()),
    };
    let flag = other.parse::<i32>().map_err(|_| why)?;
    if !(0..=79).contains(&flag) || flag & 8 == 0 {
        return Err(why.into());
    }
    contour_domain(b, condition)?;
    Ok(flag)
}

/// Both cases of a replayed view. An item without a guard belongs to its whole arm.
fn merge(b: &Builder, test: &str, yes: Vec<Value>, no: Vec<Value>) -> Result<Vec<Value>> {
    merge_arms(&b.shared, Some(test), b.lettering.compact, yes, no)
}

/// An ordinary branch, or a statement run at alternative coordinates, already put the
/// condition on each item. Only compare the two arms, never two marks in the same one.
fn join_captions(b: &mut Builder, begin: usize, middle: usize) -> Result<()> {
    if !b.lettering.compact || begin >= middle {
        return Ok(());
    }
    let Some(list) = b.data["symbols"].as_array_mut() else { return Ok(()) };
    let has_text = |items: &[Value]| items.iter().any(|m| m.get("text").is_some());
    if middle >= list.len() || !has_text(&list[middle..]) || !has_text(&list[begin..middle]) {
        return Ok(());
    }
    let no = list.split_off(middle);
    let yes = list.split_off(begin);
    // Keep charging the work of both arms to the builder's existing byte limit.
    list.extend(merge_arms(&b.shared, None, true, yes, no)?);
    Ok(())
}

fn same_caption(a: &Value, b: &Value) -> bool {
    if !a["text"].is_object() || !b["text"].is_object() {
        return false;
    }
    let (Some(a), Some(b)) = (a.as_object(), b.as_object()) else { return false };
    let count = |m: &serde_json::Map<String, Value>| m.len() - usize::from(m.contains_key("visible"));
    count(a) == count(b) && a.iter().all(|(k, v)| k == "visible" || b.get(k) == Some(v))
}

/// Merge a pair of mutually exclusive sequences in drawing order. The weight of one
/// exact match exceeds that of all the possible extra caption matches together. Sharing
/// text can therefore never cost a line, a mask or a fill that the two arms shared.
fn merge_arms(shared: &Shared, test: Option<&str>, compact: bool, yes: Vec<Value>, no: Vec<Value>) -> Result<Vec<Value>> {
    let under = |test: Option<&str>, mut item: Value| -> Result<Value> {
        if let Some(test) = test {
            item["visible"] = json!(match item["visible"].as_str() {
                Some(own) => shared.keep(format!("and({test},{own})"))?,
                None => test.to_owned(),
            });
        }
        Ok(item)
    };
    let (n, m) = (yes.len(), no.len());
    let weight = n.min(m) as u32 + 1;
    let score = |a: &Value, b: &Value| {
        if test.is_some() && a == b {
            weight
        } else if compact && same_caption(a, b) && (test.is_some() || a["visible"].is_string() && b["visible"].is_string()) {
            1
        } else {
            0
        }
    };
    let wide = m + 1;
    let small = n > 0 && m > 0 && n.saturating_mul(m) <= 1 << 20;
    let mut common = vec![0_u32; if small { (n + 1) * wide } else { 0 }];
    for i in (0..if small { n } else { 0 }).rev() {
        for j in (0..m).rev() {
            let next = (i + 1) * wide + j;
            let share = score(&yes[i], &no[j]) + common[next + 1];
            common[i * wide + j] = share.max(common[next]).max(common[i * wide + j + 1]);
        }
    }
    let other = test.map(flow::negated);
    let mut merged = Vec::with_capacity(n.max(m));
    let (mut left, mut right) = (yes.into_iter().peekable(), no.into_iter().peekable());
    let (mut i, mut j) = (0, 0);
    let longest = |i: usize, j: usize| common.get(i * wide + j).copied().unwrap_or(0);
    loop {
        let pair = left.peek().zip(right.peek()).map(|(a, c)| (a, c, score(a, c)));
        if let Some((a, c, points)) = pair
            && points > 0
            && points + longest(i + 1, j + 1) == longest(i, j)
        {
            if points == weight {
                merged.extend(left.next());
                right.next();
            } else {
                let x = a["visible"].as_str().unwrap_or("1");
                let y = c["visible"].as_str().unwrap_or("1");
                let visible = match test {
                    Some(test) => format!("if({test},{x},{y})"),
                    None => format!("or({x},{y})"),
                };
                if let Ok(visible) = shared.keep(visible) {
                    if let Some(mut item) = left.next() {
                        item["visible"] = json!(visible);
                        merged.push(item);
                    }
                    right.next();
                } else {
                    // There is no room to name another shared expression. Keep both marks.
                    merged.extend(left.next().map(|item| under(test, item)).transpose()?);
                    merged.extend(right.next().map(|item| under(other.as_deref(), item)).transpose()?);
                }
            }
            (i, j) = (i + 1, j + 1);
        } else if i < n && (j == m || longest(i + 1, j) >= longest(i, j + 1)) {
            merged.extend(left.next().map(|item| under(test, item)).transpose()?);
            i += 1;
        } else if j < m {
            merged.extend(right.next().map(|item| under(other.as_deref(), item)).transpose()?);
            j += 1;
        } else {
            return Ok(merged);
        }
    }
}

impl Projection {
    /// This one where `test` holds and `other` where it doesn't.
    fn or(self, b: &Builder, test: &str, other: Self) -> Result<Self> {
        if self == other {
            return Ok(self);
        }
        let when = |projection| match projection {
            Self::Never => Some("0".to_owned()),
            Self::When(own) => Some(own),
            Self::Always => Some("1".to_owned()),
            Self::Other => None,
        };
        Ok(match (when(self), when(other)) {
            (Some(yes), Some(no)) => Self::When(b.shared.keep(format!("if({test},{yes},{no})"))?),
            _ => Self::Other,
        })
    }
}

/// A closed contour and the turns of its arcs by edge.
type Ring = (Vec<[String; 2]>, BTreeMap<usize, Value>);

/// Closed contours in the plane of a frame, the turns of their arcs by edge,
/// and whole circles in its local coordinates.
#[derive(Default)]
struct Outline {
    rings: Vec<Ring>,
    /// Visibility of plan edges and whether each contour returned to its first corner.
    edges: Vec<(contour::Edges, bool)>,
    circles: Vec<([String; 2], String)>,
    /// Whether a solid it draws lacks a side.
    open: bool,
}

impl Outline {
    fn is_empty(&self) -> bool {
        self.rings.is_empty() && self.circles.is_empty()
    }

    /// One that has to hold an area.
    fn filled(self) -> Result<Self> {
        if self.is_empty() { Err("empty polygon".into()) } else { Ok(self) }
    }

    /// The outline as a form's profile, a whole turn of its arcs drawn with `sides`.
    fn sketch(self, frame: &Frame, sides: Value) -> Result<Value> {
        let Self { mut rings, circles, .. } = self;
        if rings.len() == 1
            && circles.is_empty()
            && rings[0].1.is_empty()
            && let Some((mut contour, _)) = rings.pop()
        {
            contour.pop();
            return Ok(json!({"profile":contour}));
        }
        let mut sketch = Vec::new();
        let curved = !circles.is_empty() || rings.iter().any(|(_, turns)| !turns.is_empty());
        for (contour, turns) in rings {
            for (i, segment) in contour.windows(2).enumerate() {
                let mut edge = json!({"start":segment[0],"end":segment[1]});
                if let Some(angle) = turns.get(&i) {
                    edge["turn"] = json!(angle);
                }
                sketch.push(edge);
            }
        }
        for ([u, v], radius) in circles {
            sketch.push(json!({"centre":frame.profile(&u, &v)?,"radius":frame.radius(&radius, false)?}));
        }
        Ok(if curved { json!({"sketch":sketch,"circle_segments":sides}) } else { json!({"sketch":sketch}) })
    }
}

impl Context<'_> {
    /// Take what the view has drawn past `marks`.
    fn drawn(&mut self, b: &mut Builder, marks: [usize; 2]) -> Drawn {
        let mut own = [Vec::new(), Vec::new()];
        for ((key, mark), own) in ["forms", "symbols"].into_iter().zip(marks).zip(&mut own) {
            if let Some(list) = b.data[key].as_array_mut() {
                *own = list.split_off(mark.min(list.len()));
            }
        }
        (own, std::mem::take(&mut self.projection))
    }

    fn redraw(&mut self, b: &mut Builder, (lists, projection): Drawn) {
        for (key, own) in ["forms", "symbols"].into_iter().zip(lists) {
            if let Some(list) = b.data[key].as_array_mut() {
                list.extend(own);
            }
        }
        self.projection = projection;
    }

    /// Run one view's script. Where a test leaves what no formula can join,
    /// a material or a number of points, run it once for each answer.
    fn cases(
        &mut self,
        b: &mut Builder,
        entry: &Entry,
        scripts: &source::Scripts,
        role: &str,
        inputs: &Variables,
        depth: u8,
    ) -> Result<()> {
        let marks = ["forms", "symbols"].map(|key| b.data[key].as_array().map_or(0, Vec::len));
        let before = self.projection.clone();
        let base = b.size;
        b.vars.clone_from(inputs);
        b.guard = None;
        b.surface.clear();
        b.cuts.clear();
        b.groups = 0;
        b.shared.choice.take();
        let origin = self.origins[usize::from(role == "2DSC")].clone();
        let prior = b.needs.borrow().len();
        let Err(why) = self.run(b, entry, scripts, role, origin) else { return Ok(()) };
        if role == "2DSC" && b.size > b.byte_limit {
            b.plan_overflow = true;
        }
        // Inheriting either of two coincident source edges can be harmless:
        // the script may read only the points, or draw both tags alike.
        // Compare both complete plans at this exact threshold. Never choose
        // the appearance of an ambiguous source by insertion order.
        if role == "2DSC" && b.size_trial && b.edge_choice.is_none() && why.ends_with("ambiguous inherited polygon edge") {
            let stopped = self.drawn(b, marks);
            let stopped_size = b.size;
            let mut first: Option<Drawn> = None;
            let mut points = None;
            b.plan_points.clear();
            b.projected_points.clear();
            let exclusion = b.edge_valid_if.take();
            for answer in [false, true] {
                self.projection = before.clone();
                b.size = base;
                b.edge_choice = Some(answer);
                b.edge_seen = false;
                let result = self.cases(b, entry, scripts, role, inputs, 4);
                b.edge_choice = None;
                let seen = std::mem::take(&mut b.edge_seen);
                let drawn = self.drawn(b, marks);
                let snaps = (std::mem::take(&mut b.plan_points), std::mem::take(&mut b.projected_points));
                if !answer {
                    points = Some(snaps);
                } else if points.as_ref() != Some(&snaps) {
                    points = None;
                    self.warn("hotspot2 requires mapping");
                }
                if let Some(prior) = &first
                    && result.is_ok()
                    && seen
                    && prior.0[0] == drawn.0[0]
                    && prior.1 == drawn.1
                    && prior.0[1] != drawn.0[1]
                    && let Some((name, test)) = exclusion.as_ref()
                {
                    let guard =
                        if let Some(prev) = b.plan_valid_if.get(name) { limited(format!("and({prev},{test})"))? } else { test.clone() };
                    b.plan_valid_if.insert(name.clone(), guard);
                    self.projection = before;
                    b.size = base;
                    return Ok(());
                }
                if result.is_err() || !seen || first.as_ref().is_some_and(|prior| *prior != drawn) {
                    b.size = stopped_size;
                    self.redraw(b, stopped);
                    return Err(why);
                }
                first = Some(drawn);
            }
            self.redraw(b, first.ok_or("missing polygon plan")?);
            if let Some((ordinary, projected)) = points {
                b.plan_points = ordinary;
                b.projected_points = projected;
            }
            return Ok(());
        }
        // A probe to complete a contour does not also need to resolve
        // later structural choices in every branch of the script.
        let polygon = why.ends_with("dynamic polygon resize count") || why.ends_with("conditional polygon operation");
        let boundary = b.loop_cases.as_ref().and_then(|trial| trial.before_contour);
        let probing = boundary.is_some();
        let Some(Replay { test, cut }) = b.shared.choice.take().filter(|_| depth < 4 && b.shared.on && (!probing || polygon)) else {
            return Err(why);
        };
        let mut stopped = self.drawn(b, marks);
        // A replay can reach a new loop or read an unassigned variable far
        // beyond the stopped model. If we keep the earlier bodies, only
        // their own assumptions apply. Work and exploration stay charged.
        let assumptions = b.loop_cases.as_ref().map(|trial| {
            (trial.tests.clone(), trial.active.clone(), trial.omitted.clone(), b.unset.borrow().clone(), trial.domains.clone())
        });
        // A plan retry replaces the discarded marks. Charge model exploration cumulatively:
        // the bodies produced while resolving a model choice still count against its work limit.
        let plan = role == "2DSC";
        let stopped_size = b.size;
        if plan {
            // Only completed executions may supply points. The abandoned
            // prefix may have used a different transformation.
            b.plan_points.clear();
            b.projected_points.clear();
            b.size = base;
        }
        let mut first_points = None;
        let mut sides = Vec::new();
        let mut common_stop = None;
        let mut ends = [None; 2];
        for answer in [true, false] {
            // A view replay starts before its first FOR. Counts learned
            // later may not select a different path in the old prefix.
            if let Some(trial) = &mut b.loop_cases {
                trial.active.clear();
                trial.before_contour = None;
            }
            self.projection = before.clone();
            b.shared.answers.push((test.clone(), answer));
            let retry = b.needs.borrow().len();
            let result = self.cases(b, entry, scripts, role, inputs, depth + 1);
            b.shared.answers.pop();
            if plan && answer && result.is_ok() {
                first_points = Some((std::mem::take(&mut b.plan_points), std::mem::take(&mut b.projected_points)));
            }
            let own = self.drawn(b, marks);
            ends[usize::from(answer)] = b.loop_cases.as_ref().and_then(|trial| trial.before_contour);
            // A contour retry can sit inside the initial coordinate split.
            // Both polygon counts must reach the same later stop and draw
            // more before it. The caller still checks both old prefixes.
            let turn = depth == 0 && why.ends_with("conditional coordinate limit");
            let contour = probing && polygon;
            if let Err(problem) = &result
                && (turn || contour)
                && !plan
                && assumptions.as_ref().is_some_and(|(_, active, _, unset, _)| !active.is_empty() && b.unset.borrow().is_subset(unset))
                && problem != &why
                && own.0[0].len() > stopped.0[0].len()
                && (answer || common_stop.is_some())
                && common_stop.as_ref().is_none_or(|first| first == problem)
            {
                common_stop = Some(problem.clone());
                sides.push(own);
                continue;
            }
            if result.is_err() || common_stop.is_some() {
                // Replaying the view can keep a conditional cut editable. If that path
                // stopped on a new input (e.g. the size of the profile being cut), try
                // it before fixing the cut. Keep earlier views and all fallback choices.
                if cut && prior < retry {
                    let mut needs = b.needs.borrow_mut();
                    if retry < needs.len() {
                        needs[prior..].rotate_left(retry - prior);
                    }
                }
                if plan {
                    b.size = stopped_size;
                }
                if let (Some(trial), Some((tests, active, omitted, unset, domains))) = (&mut b.loop_cases, assumptions) {
                    trial.before_contour = boundary;
                    trial.domains = domains;
                    trial.tests = tests;
                    trial.active = active;
                    trial.omitted = omitted;
                    b.unset.replace(unset);
                }
                self.redraw(b, stopped);
                return Err(why);
            }
            sides.push(own);
        }
        let (Some((no, off)), Some((yes, on))) = (sides.pop(), sides.pop()) else { return Err(why) };
        let [mut forms, symbols] = yes;
        let [mut other_forms, other_symbols] = no;
        // A replay can simplify earlier expressions under its answer.
        // Keep the unconditional prefix from before the polygon choice.
        // Merge a surrounding split in the original order, then append
        // the additional bodies. The caller verifies both prefixes.
        let joined = if !plan && ends != [None, None] {
            let at = |end: Option<usize>, len: usize| match end {
                None if !probing => Ok(len),
                _ => end.and_then(|n| n.checked_sub(marks[0])).filter(|&n| n <= len).ok_or("inconsistent polygon prefix"),
            };
            let tail = forms.split_off(at(ends[1], forms.len())?);
            let other_tail = other_forms.split_off(at(ends[0], other_forms.len())?);
            let mut prefix = if let Some(end) = boundary {
                let mut prefix = std::mem::take(&mut stopped.0[0]);
                prefix.truncate(at(Some(end), prefix.len())?);
                prefix
            } else {
                merge(b, &test, forms, other_forms)?
            };
            if let Some(trial) = &mut b.loop_cases {
                trial.before_contour = Some(marks[0] + prefix.len());
            }
            prefix.extend(merge(b, &test, tail, other_tail)?);
            prefix
        } else {
            merge(b, &test, forms, other_forms)?
        };
        let lists = [joined, merge(b, &test, symbols, other_symbols)?];
        let projection = on.or(b, &test, off)?;
        if plan {
            if let Some((points, extra)) = first_points {
                let mut partial = false;
                let ordinary = snaps::replayed(&b.shared, &test, points, std::mem::take(&mut b.plan_points), &mut partial);
                let projected = snaps::replayed(&b.shared, &test, extra, std::mem::take(&mut b.projected_points), &mut partial);
                if let (Some(ordinary), Some(projected)) = (ordinary, projected) {
                    b.plan_points = ordinary;
                    b.projected_points = projected;
                } else {
                    // The two lists can share an ID. Do not retain half a conflict.
                    partial = true;
                }
                if partial {
                    self.warn("hotspot2 requires mapping");
                }
            }
            // Include the new visibility conditions in the same mark budget.
            b.size = base + lists.iter().flatten().map(|item| item.to_string().len()).sum::<usize>();
            if b.size > b.byte_limit {
                b.plan_overflow = true;
                b.size = stopped_size;
                self.redraw(b, stopped);
                return Err("generated definition too large".into());
            }
        }
        self.redraw(b, (lists, projection));
        common_stop.map_or(Ok(()), Err)
    }

    /// Draw a fragment of the drawing stored with the part, or all of it.
    fn fragment(&mut self, b: &mut Builder, entry: &Entry, frame: &Frame, index: Option<&str>, current: bool) -> Result<()> {
        use crate::drawing::{Shape, runs};
        let drawing = match self.drawings.get(&entry.path) {
            Some(drawing) => drawing.clone(),
            None => {
                // The rest of the plan is worth having without it.
                let drawing = match source::drawing(entry) {
                    Ok(drawing) => std::rc::Rc::new(drawing),
                    Err(why) => {
                        self.warn(&why);
                        return Ok(());
                    }
                };
                self.drawings.insert(entry.path.clone(), drawing.clone());
                drawing
            }
        };
        if drawing.current_only && !current {
            self.warn("stored attributes of a revision 35 drawing not translated");
            return Ok(());
        }
        if drawing.partial {
            self.warn("fills, texts and curves of the stored drawing not translated");
        }
        let guard = b.guard.clone();
        let line = |points: &[[f64; 2]]| -> Result<Value> {
            let points: Result<Vec<_>> =
                points.iter().map(|p| frame.profile(&(p[0] * 1000.).to_string(), &(p[1] * 1000.).to_string())).collect();
            Ok(json!({"line":points?}))
        };
        for (&number, shapes) in &drawing.fragments {
            if let Some(index) = index {
                // Which one it is may depend on an input.
                match expr::expr(b, &format!("({index}) = {number}"))?.as_str() {
                    "0" => continue,
                    "1" => {}
                    test => b.guard = flow::guard(&b.shared, &guard, test)?,
                }
            }
            for run in runs(shapes) {
                b.step()?;
                b.push("symbols", line(&run)?)?;
            }
            for shape in shapes {
                let Shape::Arc { centre, radii: [r, other], axis, turn } = shape else { continue };
                b.step()?;
                if r == other {
                    let [x, y, r] = [centre[0], centre[1], *r].map(|v| (v * 1000.).to_string());
                    let whole = turn[1] - turn[0] >= 360.;
                    let turn = if whole { [0., 360.] } else { *turn }.map(|a| a.to_string());
                    b.push("symbols", frame.arc([&x, &y], &r, [&turn[0], &turn[1]])?)?;
                    continue;
                }
                let steps = ((turn[1] - turn[0]).min(360.) / 6.).ceil().max(1.) as usize;
                let (s, c) = axis.to_radians().sin_cos();
                let points: Vec<_> = (0..=steps)
                    .map(|i| {
                        let (v, u) = (turn[0] + (turn[1] - turn[0]) * i as f64 / steps as f64).to_radians().sin_cos();
                        let (u, v) = (u * r, v * other);
                        [centre[0] + u * c - v * s, centre[1] + u * s + v * c]
                    })
                    .collect();
                b.push("symbols", line(&points)?)?;
            }
            b.guard.clone_from(&guard);
        }
        Ok(())
    }

    fn warn(&mut self, warning: &str) {
        if !self.issues.iter().any(|issue| issue == warning) {
            self.issues.push(warning.into());
        }
    }

    fn run(&mut self, b: &mut Builder, entry: &Entry, scripts: &source::Scripts, role: &str, origin: Frame) -> Result<Vec<Binding>> {
        let script = roles::Script::read(role)?;
        if self.stack.len() > 12 || self.stack.contains(&entry.path) {
            return Err("macro cycle or nesting limit".into());
        }
        // A part may delegate both views to a macro from the master script.
        // In that case the section directory need not contain either view.
        let master = scripts.by_role.get("1DSC").filter(|s| !s.trim().is_empty());
        let body = scripts.by_role.get(role).filter(|s| !s.trim().is_empty());
        if master.is_none() && body.is_none() {
            return Ok(vec![]);
        }
        self.stack.push(entry.path.clone());
        b.vars.known = scripts.names.iter().cloned().collect();
        b.vars.hosted = self.hosted;
        b.vars.assigned = script.settings() && self.opening.is_some_and(|o| o.assigned);
        if !scripts.constants.is_empty() && !self.issues.iter().any(|s| s == "text, array or attribute parameters kept at defaults") {
            self.issues.push("text, array or attribute parameters kept at defaults".into());
        }
        let mut scope = flow::Scope::new(entry, role, origin);
        scope.first_form = mapping::count(b);
        scope.inherited_cuts = b.cuts.len();
        // A part placed on its own starts with nothing put aside.
        let handed = std::mem::take(&mut self.handed);
        scope.buffer = if self.stack.len() > 1 { handed } else { Default::default() };
        scope.parameters.extend(b.vars.keys().cloned());
        // This is the library preview of an opening. Nested calls inherit
        // the same host, irrespective of the signature of the helper part.
        if self.straight_wall {
            for &key in roles::STRAIGHT_WALL {
                b.vars.insert(key.into(), "0".into());
            }
            if let Some(depth) = &self.frame_depth {
                b.vars.insert("wido_frame_thickness".into(), depth.clone());
            }
            for (name, value) in &self.wall {
                b.vars.insert(name.clone(), value.clone());
            }
            let side = self.opening.is_some_and(|o| o.reveal_side == Some(true));
            b.vars.insert("wido_reveal_side".into(), u8::from(side).to_string());
            for (name, value) in crate::Opening::reveal_globals(self.opening) {
                b.vars.insert(name.into(), value.unwrap_or_default().to_string());
            }
        }
        for &name in PREVIEW_PLACEMENT {
            b.vars.insert(name.into(), "0".into());
        }
        // A 3D macro inherits its caller's current pen, including for
        // MATERIAL 0. The private parameters of the call already hold it.
        if role != "3DSC" || self.stack.len() == 1 || !b.vars.contains_key(PEN) {
            b.vars.insert(PEN.into(), OWN.into());
        }
        if role == "2DSC" {
            b.vars.insert(ORDER.into(), "0".into());
        }
        let mut attribute = |name: &str| {
            b.vars.insert(name.into(), "1".into());
            if name.ends_with("_pen") {
                b.vars.insert(format!("{SURFACE}{name}"), OWN.into());
            }
        };
        SYMBOL_ATTRIBUTES.iter().for_each(|name| attribute(name));
        if self.straight_wall {
            WALL_ATTRIBUTES.iter().for_each(|name| attribute(name));
            b.vars.insert("wall_direction".into(), "0".into());
            b.vars.insert("wall_resol".into(), "36".into());
        }
        if let Some(host) = self.opening {
            for (key, value) in [("wall_height", host.wall_height_mm), ("wido_sill_height", host.sill_mm)] {
                if let Some(mm) = value {
                    b.vars.insert(key.into(), (mm / 1000.).to_string());
                }
            }
            if let Some(hand) = host.flip_hand {
                b.vars.insert("symb_mirrored".into(), u8::from(hand).to_string());
            }
            if let Some(index) = host.building_material {
                b.vars.insert("wall_bmat".into(), index.to_string());
            }
            // The project reader resolves the building material's surface.
            // Independent finish overrides for each side are not decoded.
            if let Some(index) = host.base_surface {
                for key in ["wall_mat_a", "wall_mat_b", "wall_mat_edge"] {
                    b.vars.insert(key.into(), index.to_string());
                }
            }
        }
        let scale = self.catalog.drawing_scale.map_or(100, |s| s.get());
        script.install(&mut b.vars, scale, self.dialog);
        for (k, v) in &scripts.by_role {
            if !matches!(k.as_str(), "1DSC" | "3DSC" | "2DSC") && !v.trim().is_empty() {
                let warning = format!("{k} requires review");
                if !self.issues.contains(&warning) {
                    self.issues.push(warning);
                }
            }
        }
        let result = (|| {
            for (section, source) in [("1DSC", master), (role, body)] {
                let Some(source) = source else { continue };
                let seen = self.seen.entry((entry.path.clone(), section.to_owned())).or_default();
                if seen.first() {
                    self.remaining = self.remaining.checked_sub(source.len()).ok_or("macro source limit")?;
                }
                // The master is shared, but its context is the caller's.
                if seen.enter(script) {
                    if script.settings() {
                        self.loaded.reviews.borrow_mut().note_defaults(script, source);
                    } else {
                        self.review(source, scale);
                    }
                }
                scope.in_master = section == "1DSC";
                let program = self.loaded.program(&entry.path, section, source)?;
                self.program(b, &mut scope, section, &program)?;
            }
            Ok(std::mem::take(&mut scope.returned))
        })();
        self.stack.pop();
        self.handed = std::mem::take(&mut scope.buffer);
        let mut closed = Ok(());
        while b.cuts.len() > scope.inherited_cuts
            && let Some(cut) = b.cuts.pop()
        {
            self.warn("cutting planes still active at section exit");
            closed = closed.and(cut.close(b));
        }
        result.and_then(|returned| closed.map(|()| returned))
    }

    /// Say what a script asks of its place that a library alone does not have.
    fn review(&mut self, source: &str, scale: u32) {
        let loaded = self.loaded;
        let mut reviews = loaded.reviews.borrow_mut();
        let mut scratch = SourceFacts::default();
        let facts = reviews.facts(source).unwrap_or(&mut scratch);
        let mut lower = None;
        let mut has = |name: &'static str| {
            *facts.words.entry(name).or_insert_with(|| lower.get_or_insert_with(|| source.to_ascii_lowercase()).contains(name))
        };
        self.uses_preview |= has("glob_preview_mode");
        if has("str{2}") || has("str(") {
            self.warn("formatted dimensions require locale review");
        }
        if has("glob_structure_display") {
            self.warn("preview shows the entire structure including finishes");
        }
        if has("wido_position") {
            self.warn("drawn as at the start of its wall");
        }
        if *facts.ind.get_or_insert_with(|| first_call(source, &[*b"ind"]).is_some()) {
            self.warn("attributes asked for by name require mapping");
        }
        if has("glob_scale") {
            let warning = format!("glob_scale evaluated at 1:{scale}");
            if !self.issues.contains(&warning) {
                self.issues.push(warning);
            }
        }
        for &key in roles::VIEW_GLOBALS {
            if has(key) {
                let warning = format!("{key} evaluated for the placed object");
                if !self.issues.contains(&warning) {
                    self.issues.push(warning)
                }
            }
        }
        if self.straight_wall
            && (self.opening.and_then(|o| o.reveal_side).is_none() && has("wido_reveal_side")
                || crate::Opening::reveal_globals(self.opening).into_iter().any(|(name, v)| v.is_none() && has(name)))
        {
            self.warn("jambs and thresholds of the wall itself read as none");
        }
        let known = |name: &&&str| self.opening.is_some_and(|o| o.base_surface.is_some()) && name.starts_with("wall_mat_");
        if SYMBOL_ATTRIBUTES.iter().chain(WALL_ATTRIBUTES).filter(|name| !known(name)).any(|name| has(name)) {
            self.warn("attributes of the placement and its wall evaluated as the first of each table");
        }
        if PREVIEW_PLACEMENT.iter().any(|name| has(name)) {
            if self.opening.is_some_and(|o| o.flip_hand.is_some()) {
                self.warn("preview at origin without rotation, reflection estimated from PLN door handing");
            } else {
                self.warn("library preview at origin without rotation or reflection");
            }
        }
        if has("wall_mat_")
            && let Some(index) = self.opening.and_then(|o| o.base_surface)
        {
            if self.opening.is_some_and(|o| o.assigned) {
                // A shared definition can stand in several wall materials.
                self.warn("Each wall's PLN base surface is used on all its faces. Check finish overrides.");
            } else {
                self.warn(&format!("PLN base surface {index} used on all wall faces. Check finish overrides."));
            }
        }
        if self.straight_wall && self.frame_depth.is_some() && has("wido_frame_thickness") {
            if self.opening.is_some_and(|o| o.frame_depth_mm.is_some()) {
                self.warn("nominal frame depth estimated from PLN lining or frame");
            } else {
                self.warn("nominal frame depth estimated from gs_frame_thk");
            }
        }
        if self.straight_wall && roles::STRAIGHT_WALL.iter().any(|name| has(name)) {
            self.warn("opening evaluated on a straight unflipped single-layer wall");
        }
    }

    /// The part a script calls by `name`, `link` being what it was saved to mean by that.
    fn part(&self, name: &str, link: Option<&crate::Dependency>) -> Result<(usize, std::rc::Rc<source::Scripts>)> {
        // Repeated macro calls share only immutable source data. The cache
        // belongs to this translation, not to the catalog or another project.
        let target = link.filter(|d| !d.guid.is_empty());
        let cache_key = target.map_or_else(
            || (name.to_ascii_lowercase(), String::new(), String::new()),
            |d| (String::new(), d.guid.clone(), d.revision.clone()),
        );
        let known = self.loaded.macros.borrow().get(&cache_key).cloned();
        if let Some(hit) = known {
            return Ok(hit);
        }
        let find = |exact: bool| {
            let mut found = self.catalog.entries.iter().enumerate().filter(|(_, item)| {
                let Some(p) = &item.part else { return false };
                if let Some(target) = target {
                    return p.guid == target.guid && (!exact || target.revision.is_empty() || p.revision == target.revision);
                }
                Path::new(&item.path).file_stem().and_then(|s| s.to_str()).is_some_and(|s| s.eq_ignore_ascii_case(name))
            });
            match (found.next(), found.next()) {
                (Some(_), Some(_)) => Err(format!("ambiguous macro {}", short(name))),
                (one, _) => Ok(one),
            }
        };
        // As in Archicad, a loaded library's own revision of the same
        // part stands in for the one the caller was saved with.
        let (index, item) = match find(true)? {
            Some(found) => found,
            None => find(false)?.ok_or_else(|| format!("missing macro {}", short(name)))?,
        };
        if let Some(issue) = &item.error {
            return Err(issue.clone());
        }
        let scripts = std::rc::Rc::new(source::load(item)?);
        if self.loaded.macros.borrow().len() < 64 {
            let bytes = scripts.by_role.values().map(String::len).sum::<usize>()
                + scripts.fields.keys().map(|k| k.len() + 96).sum::<usize>()
                + scripts.constants.iter().map(|(k, v)| k.len() + v.len() + 96).sum::<usize>()
                + scripts.native.as_ref().map_or(0, String::len);
            let bytes = self.loaded.bytes.get() + bytes;
            if bytes <= 4 << 20 {
                self.loaded.bytes.set(bytes);
                self.loaded.macros.borrow_mut().insert(cache_key, (index, scripts.clone()));
            }
        }
        Ok((index, scripts))
    }

    fn global_query(code: &str) -> Result<Option<[&str; 3]>> {
        let Some((name, args)) = code.trim().strip_suffix(')').and_then(|code| code.split_once('(')) else { return Ok(None) };
        if !name.trim().eq_ignore_ascii_case("libraryglobal") {
            return Ok(None);
        }
        Ok(arguments(args)?.try_into().ok())
    }

    /// A loaded part supplies its own defaults. An unloaded one is available
    /// only while its table belongs to the selected view.
    fn view_option(&self, role: &str, part: &str, option: &str) -> Option<(Binding, ViewSource)> {
        let key = option.to_ascii_lowercase();
        let working = !self.dialog && matches!(role, "3DSC" | "2DSC");
        let active = |guid: &str, revision: &str| {
            self.catalog
                .model_options
                .get(role)?
                .get(&guid.to_ascii_lowercase())
                .filter(|v| v.revision.is_empty() || v.revision.eq_ignore_ascii_case(revision))
        };
        let number = |kind: &str, value: f64| Binding::Number(if kind == "length" { value / 1000. } else { value }.to_string());
        let Ok((index, scripts)) = self.part(part, None) else {
            if !working {
                return None;
            }
            let (guid, kind, revision) = self.catalog.model_fields.saved(part, &key)?;
            let data = active(guid, revision);
            if kind == "text" {
                return Some((Binding::Text(data?.text.get(&key)?.clone()), ViewSource::Saved(true)));
            }
            let field = data.and_then(|v| v.fields.get(&key)).filter(|&&(ty, _)| ty == kind);
            // Without a table the call leaves the output untouched. The
            // placeholder is only used to build a guarded numeric input.
            return Some((number(kind, field.map_or(0., |&(_, value)| value)), ViewSource::Saved(field.is_some())));
        };
        let identity = self.catalog.entries.get(index).and_then(|e| e.part.as_ref()).filter(|_| working);
        let data = identity.and_then(|p| active(&p.guid, &p.revision));
        if let Some(&(kind, default)) = scripts.fields.get(&key) {
            let field = data.and_then(|v| v.fields.get(&key)).filter(|&&(ty, _)| ty == kind);
            let source = if field.is_some() {
                ViewSource::Active
            } else if identity.is_some_and(|p| self.catalog.model_fields.contains(p, &key, kind)) {
                ViewSource::OtherView
            } else {
                ViewSource::Library
            };
            return Some((number(kind, field.map_or(default, |&(_, value)| value)), source));
        }
        let default = scripts.constants.get(&format!("string:{key}"))?;
        let text = data.and_then(|v| v.text.get(&key));
        let source = if text.is_some() { ViewSource::Active } else { ViewSource::Library };
        Some((Binding::Text(text.unwrap_or(default).clone()), source))
    }

    /// One immutable source of view-dependent numbers per role, library
    /// identity and field. A placement must never own a display setting.
    fn display_parameter(b: &mut Builder, setting: Value, fallback: f64) -> Result<String> {
        let bindings = b.data.get("view_bindings").and_then(Value::as_object);
        if let Some((name, _)) = bindings.and_then(|rows| rows.iter().find(|(_, value)| **value == setting)) {
            return Ok(name.clone());
        }
        let name = format!("ViewSetting_{}", bindings.map_or(0, |rows| rows.len()) + 1);
        b.push("parameters", json!({"name":name, "kind":"number", "formula":fallback.to_string()}))?;
        b.data["view_bindings"][&name] = setting;
        Ok(name)
    }

    fn bind_option(&self, b: &mut Builder, role: &str, part: &str, option: &str, output: &str, saved: bool) -> Result<(Binding, String)> {
        let key = option.to_ascii_lowercase();
        let plan = role == "2DSC";
        if saved {
            let (guid, kind, revision) = self.catalog.model_fields.saved(part, &key).ok_or("missing saved view field")?;
            let mut setting = json!({"plan":plan, "library":guid, "revision":revision, "field":key, "kind":kind});
            let value = Self::display_parameter(b, setting.clone(), 0.)?;
            setting["availability"] = json!(true);
            let success = Self::display_parameter(b, setting, 0.)?;
            let previous = b.vars.get(output).map_or("0", String::as_str);
            let result = b.shared.keep(format!("if({success},{value},{previous})"))?;
            return Ok((Binding::Number(result), success));
        }
        let (index, scripts) = self.part(part, None)?;
        let identity = self.catalog.entries.get(index).and_then(|e| e.part.as_ref()).ok_or("missing view library identity")?;
        let &(kind, fallback) = scripts.fields.get(&key).ok_or("missing numeric view field")?;
        let setting = json!({"plan":plan, "library":identity.guid, "revision":identity.revision, "field":key, "kind":kind});
        let fallback = if kind == "length" { fallback / 1000. } else { fallback };
        Ok((Binding::Number(Self::display_parameter(b, setting, fallback)?), "1".into()))
    }

    fn call(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, origin: Frame, args: &str) -> Result<()> {
        let (entry, role) = (scope.entry, scope.role);
        let args = args.trim_start();
        let (name, rest) = if let Some(quote @ ('"' | '\'' | '\u{60}')) = args.chars().next() {
            args[1..].split_once(quote).ok_or("macro name")?
        } else {
            let (raw, rest) = args.split_once(|c: char| c.is_whitespace() || c == ',').unwrap_or((args, ""));
            let k = expr::key(b, raw)?;
            let name = b.vars.get(&format!("string:{k}")).map_or(raw, String::as_str);
            if !expr::settled(b, name) {
                return Err("macro chosen by the inputs".into());
            }
            (name, rest)
        };
        let rest = rest.trim().trim_start_matches(',').trim_start();
        let (extra, outputs) = flow::call_lists(rest);
        let outputs = arguments(outputs.trim())?.into_iter().map(|x| expr::key(b, x)).collect::<Result<Vec<_>>>()?;
        let extra = extra.trim().trim_end_matches(',');
        let refs = entry.part.as_ref().ok_or("missing source")?;
        let link = refs.dependencies.iter().find(|r| r.name.eq_ignore_ascii_case(name));
        let (index, scripts) = self.part(name, link)?;
        let item = &self.catalog.entries[index];
        if let (Some(d), Some(p)) = (link, &item.part)
            && !d.revision.is_empty()
            && d.revision != p.revision
        {
            if d.guid.is_empty()
                || self.catalog.project.contains(&(refs.guid.clone(), refs.revision.clone()))
                || self.catalog.project.contains(&(p.guid.clone(), p.revision.clone()))
            {
                return Err(format!("macro revision mismatch: {}", short(name)));
            }
            self.warn(&format!("macro {} read at the revision its library has", short(name)));
        }
        let panel = role == "UISC"
            && self.access.as_ref().is_some_and(|access| access.delegated)
            && scripts.by_role.get("UISC").is_some_and(|s| !s.trim().is_empty());
        let sizing = role == "VLSC"
            && self.access.as_ref().is_some_and(|access| access.delegated)
            && self.stack.len() == 1
            && scripts.by_role.get("VLSC").is_some_and(|s| !s.trim().is_empty());
        let mut replaced = None;
        let mut params = Variables { values: scripts.constants.clone(), ..Default::default() };
        for (k, &(kind, x)) in &scripts.fields {
            params.insert(k.clone(), if kind == "length" { (x / 1000.).to_string() } else { x.to_string() });
        }
        if let Some(p) = &item.part {
            for (key, n) in &p.sizes_mm {
                params.insert(key.to_lowercase(), (n / 1000.).to_string());
            }
        }
        if !extra.is_empty() {
            let rest =
                extra.get(10..).filter(|_| extra[..10].eq_ignore_ascii_case("parameters")).ok_or("unsupported macro invocation")?.trim();
            let mut rest = rest;
            if rest.get(..3).is_some_and(|s| s.eq_ignore_ascii_case("all"))
                && rest[3..].chars().next().is_none_or(|c| c.is_whitespace() || c == ',')
            {
                // ALL passes the caller's parameters, never temporary variables.
                // Explicit named arguments following ALL take precedence.
                if (panel || sizing) && scope.in_master && self.stack.len() == 1 && b.guard.is_none() {
                    replaced = Some(BTreeSet::new());
                }
                for key in &scope.parameters {
                    if let Some(value) = b.vars.get(key) {
                        params.insert(key.clone(), value.clone());
                    }
                }
                rest = rest[3..].trim_start().trim_start_matches(',').trim_start();
            }
            // Some window macros forward hundreds of named fields. Charge
            // the extended part of the list to the existing evaluation limit.
            let pairs = arguments_up_to(rest, 1024)?;
            b.steps += pairs.len().saturating_sub(257);
            for pair in pairs {
                let (k, v) = pair.split_once('=').ok_or("expected named macro arguments")?;
                let key = expr::key(b, k)?;
                let value = Binding::read(b, v)?;
                if let Some(keys) = &mut replaced {
                    keys.insert(key.clone());
                }
                params.remove(&format!("{}{key}", labels::INPUT));
                if let Binding::Text(text) = &value
                    && let Some(template) = labels::passing(b, v, text)
                {
                    value.set(&mut params, key.clone())?;
                    labels::associate(&mut params, &key, &template);
                } else {
                    value.set(&mut params, key)?;
                }
            }
            // A parameter that counts takes the nearest whole number.
            for (key, _) in scripts.fields.iter().filter(|(_, (kind, _))| *kind == "integer") {
                if let Some(value) = params.get(key) {
                    let near = cells::nearest(b, value)?;
                    params.insert(key.clone(), near);
                }
            }
        }
        if panel && let Some(access) = &mut self.access {
            access.forwarded(replaced)?;
        } else if sizing && let Some(access) = &mut self.access {
            access.forwarded_rules(&scope.parameters, &params, replaced);
        }
        // A macro without this view's script draws nothing in it, and its
        // outputs are then all zero.
        // GLOB_MODPAR_NAME identifies the edit in called parameter scripts too.
        // It is not a parameter that depends on whether the caller used ALL.
        for setting in
            [settings::EDITING, WIRE, SHADOW_CAST, NO_RECEIVE, RESOL, EXPLICIT_RESOL, FILL, HATCH, LINE, STYLE, labels::FACE, PEN]
        {
            if let Some(value) = b.vars.get(setting) {
                params.insert(setting.into(), value.clone());
            }
        }
        // A local surface remains available to macros called after its definition.
        for (key, value) in descendants(&b.vars, materials::PREFIX.into()) {
            params.insert(key.clone(), value.clone());
        }
        let vars = std::mem::replace(&mut b.vars, params);
        let surface = b.surface.clone();
        // What PUT has left is there for the macro, and what the macro leaves is there for its caller.
        self.handed = std::mem::take(&mut scope.buffer);
        let result = self.run(b, item, &scripts, role, origin);
        scope.buffer = std::mem::take(&mut self.handed);
        b.vars = vars;
        scope.buffer.sync_count(b)?;
        b.surface = surface;
        let mut returned = result?.into_iter();
        for k in outputs {
            // GDL's RETURNED_PARAMETERS assigns integer zero to trailing
            // output variables. A dynamic array collects the remaining values.
            if b.vars.get(&format!("array:{k}")).is_some_and(|size| size == "0") {
                if returned.len() == 1 && matches!(returned.as_slice()[0], Binding::Array(..)) {
                    returned.next().ok_or("missing array")?.set(&mut b.vars, k)?;
                } else {
                    // Profile macros return coordinates followed by a parallel
                    // array of edge flags. Concatenate in numeric index order,
                    // retaining holes even for sparse one-dimensional arrays.
                    let mut cells = Vec::new();
                    let mut offset = 0usize;
                    for result in returned {
                        match result {
                            Binding::Array(dimensions, length, rows) => {
                                // Concatenation shifts every subsequent value.
                                // An input-dependent offset is not a fixed row.
                                if let Some(length) = &length {
                                    cells::fixed_length(b, length)?;
                                }
                                let mut width = dimensions.parse::<usize>().map_err(|_| "multidimensional return list")?;
                                for (kind, index, value) in rows {
                                    let i = index
                                        .strip_prefix('[')
                                        .and_then(|v| v.strip_suffix(']'))
                                        .and_then(|s| s.parse::<usize>().ok())
                                        .filter(|i| (1..=32767).contains(i))
                                        .ok_or("invalid flat return index")?;
                                    width = width.max(i);
                                    cells.push((kind, format!("[{}]", offset + i), value));
                                }
                                offset = offset.checked_add(width).ok_or("macro return limit")?;
                            }
                            Binding::Text(v) => {
                                offset += 1;
                                cells.push(("string:", format!("[{offset}]"), v));
                            }
                            Binding::Number(v) => {
                                offset += 1;
                                cells.push(("", format!("[{offset}]"), v));
                            }
                            Binding::Surface(v, surface) => {
                                offset += 1;
                                cells.extend([("", format!("[{offset}]"), v), (SURFACE, format!("[{offset}]"), surface)]);
                            }
                            Binding::Dictionary(_) => return Err("nested dynamic return value".into()),
                        }
                        if offset > 32767 || cells.len() > 8192 {
                            return Err("macro return limit".into());
                        }
                    }
                    Binding::Array("0".into(), None, cells).set(&mut b.vars, k)?;
                }
                break;
            }
            returned.next().unwrap_or_else(|| Binding::Number("0".into())).set(&mut b.vars, k)?;
        }
        Ok(())
    }

    /// The surface of a solid whose top, bottom and sides are each given one: its sides', where they are not the same.
    fn coat(&mut self, b: &mut Builder, faces: &[&str]) -> String {
        let read = |face: &&str| Binding::read(b, face).ok().and_then(|binding| materials::read(b, binding));
        let found: Vec<_> = faces.iter().map(read).collect();
        if found.contains(&None) {
            self.warn("material requires mapping");
        }
        if found.windows(2).any(|pair| pair[0] != pair[1]) {
            self.warn("faces of a solid share the surface of its sides");
        }
        found.into_iter().nth(2).flatten().unwrap_or_default()
    }

    /// The contours a polygon's rows of coordinates and edge flags draw. A
    /// solid's or a void's `frame` is first made one that can hold them.
    /// The edges of a polygon of the plan, where `marks` ask for them.
    fn contour(&self, b: &mut Builder, frame: &Frame, outline: &Outline, marks: i32) -> Result<()> {
        if marks & 1 == 0 {
            return Ok(());
        }
        for ([u, v], r) in &outline.circles {
            b.push("symbols", frame.arc([u, v], r, ["0", "360"])?)?;
        }
        for ((points, _), (edges, back)) in outline.rings.iter().zip(&outline.edges) {
            edges.draw(b, points, *back || marks & 4 != 0)?;
        }
        Ok(())
    }

    /// Draw one style of a plan polygon. The caller has already consumed
    /// its points, pens and any operands from the parameter buffer.
    fn plan_polygon(&mut self, b: &mut Builder, frame: &Frame, outline: &Outline, marks: i32, inks: [Option<String>; 2]) -> Result<()> {
        let clear = inks[1].as_deref() == Some("0");
        if marks & 2 != 0 {
            let hatch = b.vars.get(HATCH).filter(|input| *input != "0").cloned().map(|input| b.shared.paint(input));
            if let Some(hatch) = hatch.filter(|input| !input.is_empty()) {
                self.hatched(b, frame, outline, &hatch, inks, marks)?;
                return self.contour(b, frame, outline, marks);
            }
            // A fill of the paper's own hides what is under it. One of the pen's own is seen, and so is any other without a
            // contour.
            let index = b.vars.get(FILL).and_then(|index| number(index).ok()).unwrap_or(BACKGROUND);
            let paper = index == BACKGROUND;
            let solid = !paper && (marks & 1 == 0 || index == FOREGROUND);
            if !paper && index != FOREGROUND {
                self.warn(if solid { "fills without a contour drawn solid" } else { "fills of plan symbols drawn without their pattern" });
            }
            if solid || !clear {
                let [lines, ground] = inks;
                let ink = if solid { lines } else { Some(ground.unwrap_or_else(|| OWN.into())) };
                // Whoever sets the pen of a ground to none lets through what is under it.
                let guard = b.guard.clone();
                if let Some(ink) = ink.as_deref().filter(|ink| !solid && number(ink).is_err()) {
                    let none = expr::equal(b, ink, 0)?;
                    b.guard = flow::both(&b.shared, &guard, &Some(flow::negated(&none)))?;
                }
                let before = b.vars.get(PEN).cloned();
                if let Some(ink) = ink {
                    b.vars.insert(PEN.into(), ink);
                }
                let mut draw = |mut mark: Value| {
                    if !solid {
                        mark["mask"] = json!(true);
                    }
                    b.push("symbols", mark)
                };
                let rings: Vec<_> = outline.fill_rings().collect();
                if !rings.is_empty() {
                    draw(json!({"fill":{"rings":rings}}))?;
                }
                for (centre, radius) in &outline.circles {
                    if let Ok(radius) = frame.radius(radius, false) {
                        draw(json!({"dot":{"centre":frame.profile(&centre[0], &centre[1])?,"radius":radius}}))?;
                    } else if let Some(line) = frame.arc([&centre[0], &centre[1]], radius, ["0", "360"])?["line"].as_array() {
                        // Scaled more one way than the other it is no circle.
                        draw(json!({"fill":{"rings":[line[..line.len().saturating_sub(1)]]}}))?;
                    }
                }
                b.guard = guard;
                if let Some(before) = before {
                    b.vars.insert(PEN.into(), before);
                }
            }
        }
        self.contour(b, frame, outline, marks)
    }

    /// What a polygon of the plan encloses, filled with the pattern that input `hatch` names: its lines in the first of the pens
    /// `inks`, over the ground the second paints.
    fn hatched(
        &mut self,
        b: &mut Builder,
        frame: &Frame,
        outline: &Outline,
        hatch: &str,
        inks: [Option<String>; 2],
        marks: i32,
    ) -> Result<()> {
        let mut rings: Vec<_> = outline.fill_rings().map(|ring| ring.to_vec()).collect();
        let mut circles = Vec::new();
        for ([u, v], r) in &outline.circles {
            let arc = frame.arc([u, v], r, ["0", "360"])?;
            if let Some(circle) = arc.get("arc") {
                circles.push(json!({"centre":circle["centre"],"radius":circle["radius"]}));
            } else {
                // A non-uniform transform makes this an ellipse.
                let mut ring = frame.chords([u, v], r, ["0", "360"])?;
                ring.pop();
                rings.push(ring);
            }
        }
        if rings.is_empty() && circles.is_empty() {
            return Ok(());
        }
        // A projected circle may now cost more points than a disc.
        let points = rings.iter().map(Vec::len).sum::<usize>() + circles.len() * FILL_DISC_SIDES;
        if rings.len() + circles.len() > max_fill_loops(points) {
            return Err("plan fill ring limit".into());
        }
        let [lines, ground] = inks;
        let ground = ground.unwrap_or_else(|| OWN.into());
        // Said even where nothing is under the pattern: rings of no area then draw nothing.
        let ground = number(&ground).map_or_else(|_| json!(ground), |pen| json!(pen as i64));
        let mut fill = json!({"rings":rings,"pattern":hatch,"ground":ground});
        if !circles.is_empty() {
            fill["circles"] = json!(circles);
        }
        // The pattern lies by the drawing unless the polygon has directions of its own.
        if marks & 8 == 0 {
            fill["fixed"] = json!(true);
        }
        if marks & 1 != 0 {
            fill[OUTLINED] = json!(true);
        }
        let before = b.vars.get(PEN).cloned();
        if let Some(lines) = lines {
            b.vars.insert(PEN.into(), lines);
        }
        let made = b.push("symbols", json!({"fill":fill}));
        if let Some(before) = before {
            b.vars.insert(PEN.into(), before);
        }
        made
    }

    fn outline(&mut self, b: &mut Builder, frame: &mut Frame, points: &[String], stride: usize, plan: bool) -> Result<Outline> {
        if !plan {
            let ring = |p: &[String]| {
                stride > 2 && p[stride - if stride == 5 { 2 } else { 1 }].starts_with('4') && p[1].trim_start_matches('-') == "360"
            };
            *frame = frame.workable(points.chunks_exact(stride).any(ring))?;
        }
        let n = points.len() / stride;
        let mut expanded = 0;
        let mut charge = |b: &mut Builder, corners: usize, count: usize| -> Result<()> {
            if plan && n > POLYGON_ROWS {
                expanded += corners;
                if corners > MAX_LOOP_POINTS || expanded > MAX_COMPACT_FILL_POINTS || count > max_fill_loops(expanded) {
                    return Err("plan fill boundary limit".into());
                }
                b.steps += corners;
                b.step()?;
            }
            Ok(())
        };
        let direction = if plan { None } else { frame.arc_direction().ok() };
        let mut profile = Vec::new();
        let mut rings = Vec::new();
        let mut centre = None;
        let mut circles = Vec::new();
        let mut open = false;
        let (mut edges, mut strokes) = (Vec::new(), contour::Edges::default());
        let mut path = contour::Path::default();
        let mut corner: Option<&[String]> = None;
        for (index, point) in points.chunks_exact(stride).enumerate() {
            if stride == 5 && b.fixed::<f64>(&point[2], "inclined prism face")? != 0. {
                return Err("inclined prism face".into());
            }
            let status = if stride == 2 { "1" } else { &point[if stride == 5 { 3 } else { 2 }] };
            let show = plan && contour::visibility_bit(b, status);
            let flag = match if show {
                Ok(1)
            } else if !plan
                && number(status).is_err()
                && let Some(edge) = closed_prism_edge(b, status)
            {
                self.warn("conditional prism edge visibility requires review");
                Ok(edge)
            } else {
                b.whole(status, "dynamic polygon edge")
            } {
                Ok(flag) => flag,
                Err(_)
                    if !plan
                        && !rings.is_empty()
                        && !profile.is_empty()
                        && index + 1 < n
                        && b.loop_cases.as_ref().is_some_and(|t| t.try_contours) =>
                {
                    inner_edge(b, status)?
                }
                Err(reason) => return Err(reason),
            };
            // The low visibility bits and bit 6 are independent of the
            // additional geometry code. Preserve complete circles as
            // native sketch rings, including concentric holes.
            let (mut code, mask) = (flag / 100 * 100, flag % 100);
            // Where a contour starts is said as its first corner is.
            if code == 600 && profile.is_empty() {
                code = 0;
            }
            // One that starts with an arc sets off from where the contour before it ended.
            if profile.is_empty()
                && !rings.is_empty()
                && matches!(code, 1000 | 2000 | 3000 | 4000)
                && !(code == 4000 && number(&point[1]).is_ok_and(|turn| turn.abs() == 360.))
                && let Some(start) = corner
            {
                centre = None;
                path.line(start, frame, true);
                profile.push(frame.profile(&mm(&start[0]), &mm(&start[1]))?);
            }
            if code == 0 {
                corner = Some(point);
            }
            let before = profile.len();
            let onward = path.onward(code, point, b)?.map(|end| [&end[..], &point[2..]].concat());
            let point = match &onward {
                Some(end) => {
                    code = 0;
                    end
                }
                None => point,
            };
            // The contour goes back to where it began.
            let flag = if code == 700 { -1 } else { flag };
            if flag < -1 {
                return Err("unsupported polygon mask".into());
            }
            if matches!(flag / 100, 4 | 5) {
                self.warn("polygon rows of no known kind left out");
                continue;
            }
            if !plan && flag >= 0 && mask & !79 != 0 {
                self.warn("edge flags without a meaning left out");
            }
            // An edge's side is there where its flag has 8. A centre has no edge.
            open |= stride > 2 && flag >= 0 && !matches!(flag / 100, 6..=9) && mask & 8 == 0;
            match code {
                900 if profile.is_empty() => {
                    centre = Some([mm(&point[0]), mm(&point[1])]);
                    path.centre = number(&point[0]).ok().zip(number(&point[1]).ok()).map(|(x, y)| [x, y]);
                    path.pivot = Some([point[0].clone(), point[1].clone()]);
                    continue;
                }
                4000 if profile.is_empty() && number(&point[1])?.abs() == 360. => {
                    // It may turn about the centre of the contour before.
                    let origin = path.pivot.as_ref().ok_or("missing circle centre")?.each_ref().map(|x| mm(x));
                    charge(b, FILL_DISC_SIDES, circles.len() + rings.len() + 1)?;
                    circles.push((origin, mm(&point[0])));
                    continue;
                }
                0 => {
                    centre = None;
                    let next = frame.profile(&mm(&point[0]), &mm(&point[1]))?;
                    // A repeated endpoint can carry the closing flag.
                    // Keep the flag, without a zero-length edge that
                    // would also overwrite the previous tangent.
                    if profile.last() != Some(&next) {
                        if path.line(point, frame, profile.is_empty()) {
                            profile.pop();
                            self.warn("rounded endpoints joined to adjacent arcs within 0.002 mm");
                        }
                        profile.push(next);
                    }
                }
                700 => {}
                _ => {
                    if code == 900 {
                        path.pivot = Some([point[0].clone(), point[1].clone()]);
                    }
                    path.curve(code, point, b, frame, &mut profile, direction)?;
                    if direction.is_none() && !matches!(code, 800 | 900) {
                        self.warn("polygon arcs approximated with chords up to 5 degrees");
                    }
                }
            }
            // A corner's mark is that of the edge that leaves it.
            if plan && profile.len() > before {
                strokes.start(profile.len() - 1, mask & 1 != 0, show.then_some(status));
            }
            if flag != -1 && index + 1 != n {
                continue;
            }
            if !plan && path.unsettled(b) {
                return Err("dynamic closing arc".into());
            }
            let back = profile.len() > 1 && (profile.first() == profile.last() || path.closed(frame) || path.returned(b) == Some(true));
            if back {
                profile.pop();
            }
            let ring_edges = std::mem::take(&mut strokes);
            if profile.len() < 3 && (profile.len() < 2 || path.turns.is_empty() && !plan) {
                // It has no area. Holes of nothing are nothing too.
                if rings.is_empty() && circles.is_empty() {
                    return Ok(Outline::default());
                }
                profile.clear();
                path = path.afresh();
                continue;
            }
            charge(b, profile.len(), circles.len() + rings.len() + 1)?;
            profile.push(profile[0].clone());
            edges.push((ring_edges, back));
            rings.push((std::mem::take(&mut profile), std::mem::take(&mut path.turns)));
            path = path.afresh();
        }
        if centre.is_some() && circles.is_empty() {
            return Err("missing circular contour".into());
        }
        Ok(Outline { rings, edges, circles, open })
    }

    fn statement(&mut self, b: &mut Builder, scope: &mut flow::Scope<'_>, code: &str) -> Result<()> {
        let offsets = &mut scope.offsets;
        // A sign may follow at once, as in MULY-1.
        let (op, rest) = code.split_at(code.find(|c: char| c.is_whitespace() || matches!(c, '-' | '+' | '(')).unwrap_or(code.len()));
        let rest = rest.trim();
        let op = if op.eq_ignore_ascii_case("brick") { "block".into() } else { op.to_ascii_lowercase() };
        // The master is evaluated in both contexts. A shape intended for
        // one representation must not be emitted again in the other.
        if scope.in_master
            && (matches!(scope.role, "2DSC")
                && matches!(
                    op.as_str(),
                    "block"
                        | "cylind"
                        | "cone"
                        | "sphere"
                        | "binary"
                        | "prism"
                        | "prism_"
                        | "cprism_"
                        | "cprism_{2}"
                        | "cprism_{3}"
                        | "sprism_"
                        | "sprism_{2}"
                )
                || matches!(scope.role, "3DSC")
                    && matches!(
                        op.as_str(),
                        "wallline2"
                            | "wallarc2"
                            | "drawindex"
                            | "line2"
                            | "circle2"
                            | "arc2"
                            | "rect2"
                            | "poly2"
                            | "poly2_"
                            | "poly2_a"
                            | "poly2_b"
                            | "poly2_b{2}"
                            | "poly2_b{3}"
                            | "poly2_b{4}"
                            | "poly2_b{5}"
                            | "poly2_b{6}"
                            | "project2"
                            | "project2{2}"
                            | "project2{3}"
                            | "project2{4}"
                    ))
        {
            return Ok(());
        }
        if matches!(op.as_str(), "preparefunction" | "closeaddonscope") {
            return scope.polygons.command(b, &op, &arguments(rest)?);
        }
        // Only drawing commands that change or take ownership of the
        // coordinate frame need a copy of its formulas and transforms.
        let frame = offsets.last().ok_or("coordinate stack")?;
        // SET is optional for these attribute directives. Preserve geometry
        // while recording the same style loss with either spelling.
        if op == "set"
            && let Some(kind) = rest.split_whitespace().next()
            && matches!(kind.to_ascii_lowercase().as_str(), "fill" | "line_type" | "material" | "building_material" | "style")
        {
            return self.statement(b, scope, rest);
        }
        if op == "material" {
            if scope.role == "3DSC" {
                let found = taken(b, rest, &mut scope.buffer, Binding::read).ok().and_then(|binding| materials::read(b, binding));
                b.surface = found.unwrap_or_else(|| {
                    self.warn("material requires mapping");
                    String::new()
                });
            }
            return Ok(());
        }
        if op == "put" {
            let values = operands(b, rest, &mut scope.buffer)?;
            return scope.buffer.put(b, values);
        }
        if op == "call" {
            let frame = frame.clone();
            return self.call(b, scope, frame, rest);
        }
        if BODIES.contains(&op.as_str()) && b.vars.get(WIRE).is_some_and(|wire| wire == "1") {
            // Nothing of it is drawn but edges. It still reads the buffer.
            operands(b, rest, &mut scope.buffer)?;
            return Ok(());
        }
        if op == "lin_" {
            let line = operands(b, rest, &mut scope.buffer)?;
            if line.len() != 6 {
                return Err("invalid 3D line".into());
            }
            if line[..3] != line[3..] {
                self.warn("3D wire edges not translated");
            }
            return Ok(());
        }
        if let Some(drawn) = op.strip_prefix("wall") {
            match op.as_str() {
                "wallline2" | "wallarc2" => {
                    self.warn("wall outline drawn without the host's line attributes");
                    return self.statement(b, scope, &format!("{drawn} {rest}"));
                }
                "wallhole" | "wallniche" if self.straight_wall => return self.wall_cut(b, scope, op == "wallniche", rest),
                "wallhole" | "wallniche" | "wallhole2" | "wallhole2{2}" | "wallniche2" | "wallblock2" | "wallblock2{2}" => {
                    // Host cuts and masks are not positive object solids. Do not
                    // draw them on the detached preview. GET still consumes the
                    // parameter buffer before any subsequent object geometry.
                    let fields = arguments(rest)?;
                    if fields.is_empty() {
                        return Err("missing wall cut arguments".into());
                    }
                    for field in fields {
                        let lower = field.to_ascii_lowercase();
                        let compact = lower.split_whitespace().collect::<String>();
                        if compact.starts_with("get(") {
                            operands(b, field, &mut scope.buffer)?;
                        } else if compact.contains("get(") {
                            return Err("unsupported wall cut buffer expression".into());
                        }
                    }
                    self.warn(&format!("{op} affects the host only. Custom cuts and masks require review."));
                    return Ok(());
                }
                _ => {}
            }
        }
        if matches!(op.as_str(), "project2" | "project2{2}" | "project2{3}" | "project2{4}") {
            // The projection may be of the model with other parameters.
            let end = rest.to_ascii_lowercase().find("parameters").filter(|at| {
                let word = |c: char| c.is_alphanumeric() || c == '_';
                !rest[..*at].ends_with(word) && !rest[at + 10..].starts_with(word)
            });
            let (raw, other) = end.map_or((rest, ""), |at| rest.split_at(at));
            let view = operands(b, raw.trim_end().trim_end_matches(','), &mut scope.buffer)?;
            if !other.is_empty() {
                self.warn("projection of the model with other parameters requires mapping");
            }
            // From above at 270 degrees the model lies as in its own axes.
            let own = frame == &self.origins[1] && matches!(view.as_slice(), [code, angle, ..] if code == "3" && angle == "270");
            if !own {
                self.warn("projection from another side or in turned axes requires mapping");
            }
            self.projection = match (std::mem::take(&mut self.projection), &b.guard) {
                (Projection::Other, _) => Projection::Other,
                _ if !own => Projection::Other,
                (Projection::Always, _) | (_, None) => Projection::Always,
                (Projection::Never, Some(test)) => Projection::When(test.clone()),
                (Projection::When(known), Some(test)) if known == *test => Projection::When(known),
                (Projection::When(known), Some(test)) => Projection::When(b.shared.keep(format!("or({known},{test})"))?),
            };
            return Ok(());
        }
        if op == "shadow" {
            if let Err(problem) = shadow(b, rest) {
                self.warn(&format!("shadow: {problem}"));
            }
            return Ok(());
        }
        if op == "model" {
            let wire = match rest.to_ascii_lowercase().as_str() {
                "solid" => "0",
                "surface" => {
                    self.warn("surface model shown as a solid. Section faces require review");
                    "0"
                }
                "wire" => {
                    self.warn("3D wire edges not translated");
                    "1"
                }
                _ => return Err("unknown model representation".into()),
            };
            b.vars.insert(WIRE.into(), wire.into());
            return Ok(());
        }
        if matches!(op.as_str(), "text" | "richtext" | "text2" | "richtext2" | "textblock" | "textblock_") {
            let applicable = match op.as_str() {
                "text" | "richtext" => scope.role == "3DSC",
                "text2" | "richtext2" => scope.role == "2DSC",
                _ => matches!(scope.role, "2DSC" | "3DSC"),
            };
            if applicable && let Err(problem) = b.lettering(|b| labels::command(b, frame, &op, rest, &mut scope.buffer)) {
                if b.size > b.byte_limit {
                    return Err(problem);
                }
                let part = if scope.role == "2DSC" { "symbol" } else { "model" };
                self.warn(&format!("{part} {op}: {problem}"));
            }
            return Ok(());
        }
        if matches!(op.as_str(), "picture" | "picture2" | "picture2{2}" | "light") {
            for arg in arguments(rest)?.into_iter().filter(|arg| arg.to_ascii_lowercase().contains("get")) {
                operands(b, arg, &mut scope.buffer)?;
            }
            self.warn(match op.as_str() {
                "light" => "light source not translated",
                _ => "picture not translated",
            });
            return Ok(());
        }
        if op == "fragment2" {
            let args = arguments(rest)?;
            let [index, current] = args[..] else { return Err("invalid arguments for fragment2".into()) };
            return self.fragment(b, scope.entry, frame, (!index.eq_ignore_ascii_case("all")).then_some(index), current.trim() == "1");
        }
        if op == "resol" {
            // It only says how fine a round body is, so no reason to stop.
            let sides = operands(b, rest, &mut scope.buffer).ok();
            let explicit = sides.as_deref().is_some_and(
                |values| matches!(values, [value] if number(value).ok().is_none_or(|n| (3.0..=256.).contains(&n) && n.fract() == 0.)),
            );
            b.vars.insert(EXPLICIT_RESOL.into(), if explicit { "1" } else { "0" }.into());
            match sides.and_then(|sides| sides.into_iter().next()) {
                Some(sides) => b.vars.insert(RESOL.into(), sides),
                None => {
                    b.vars.remove(RESOL);
                }
            };
            return Ok(());
        }
        if matches!(op.as_str(), "radius" | "toler") {
            b.vars.remove(EXPLICIT_RESOL);
        }
        if op == "print" {
            return Ok(());
        }
        if op == "file_dependence" {
            if !self.issues.iter().any(|w| w == "external resource dependency") {
                self.issues.push("external resource dependency".into());
            }
            return Ok(());
        }
        if matches!(op.as_str(), "del" | "del2") {
            // Both DEL TOP and DEL 0 may have nothing to remove.
            let all = rest.eq_ignore_ascii_case("top") || rest.eq_ignore_ascii_case("all");
            let n = if all {
                offsets.len() - 1
            } else {
                b.fixed::<f64>(&expr::expr(b, rest)?, "dynamic stack depth")?.round().max(0.) as usize
            };
            let known = offsets.len() - 1;
            offsets.truncate(1.max(offsets.len() - n.min(known)));
            if n > known {
                self.warn("more axes deleted than were moved");
            }
            return Ok(());
        }
        if matches!(
            op.as_str(),
            "vert"
                | "vert{2}"
                | "teve"
                | "vect"
                | "edge"
                | "pgon"
                | "pgon{2}"
                | "pgon{3}"
                | "pipg"
                | "coor"
                | "coor{2}"
                | "coor{3}"
                | "base"
                | "body"
        ) {
            let args = if op == "base" { Vec::new() } else { operands(b, rest, &mut scope.buffer)? };
            match op.as_str() {
                "vert" | "vert{2}" | "teve" => scope.faces.point(frame, &args, op == "teve")?,
                "edge" => scope.faces.edge(&args)?,
                "pgon" => scope.faces.face(args.get(3..).ok_or("invalid face")?)?,
                // After the wrap come the axes of a texture, or a place on it after each edge.
                "pgon{2}" | "pgon{3}" => {
                    let [count, _, _, wrap, edges @ ..] = args.as_slice() else { return Err("invalid face".into()) };
                    let count = b.fixed::<usize>(count, "dynamic vertex count")?;
                    let wrap = b.fixed::<u32>(wrap, "dynamic texture of a face")?;
                    let (wrap, edges) = if op == "pgon{3}" {
                        let [flags, edges @ ..] = edges else { return Err("invalid face".into()) };
                        let flags = b.fixed::<u32>(flags, "dynamic texture of a face")?;
                        if wrap != 0 || !matches!(flags, 0 | 4 | 8 | 16) {
                            return Err("unsupported texture projection of a face".into());
                        }
                        let needed = if flags == 0 { Some(count) } else { count.checked_mul(3) };
                        if needed != Some(edges.len()) {
                            return Err("invalid face".into());
                        }
                        (flags << 8, edges)
                    } else {
                        (wrap, edges)
                    };
                    if matches!(wrap & !256, 1024 | 2048 | 4096) && count.checked_mul(3) == Some(edges.len()) {
                        if wrap & !256 != 4096 {
                            self.warn("per-face texture coordinates interpolated on triangles");
                        }
                        scope.faces.textured_face(edges)?;
                    } else {
                        if wrap != 0 {
                            self.warn("texture coordinates require mapping");
                        }
                        let edges: Vec<String> = match edges.len().checked_sub(count) {
                            Some(0) => edges.to_vec(),
                            Some(12) if wrap == 6 && b.tiles.is_some() => {
                                scope.faces.picture_plane(frame, &edges[..12]);
                                edges[12..].to_vec()
                            }
                            Some(12) if wrap & 0xff != 0 => edges[12..].to_vec(),
                            Some(more) if more == count * 2 => edges.iter().step_by(3).cloned().collect(),
                            _ => return Err("invalid face".into()),
                        };
                        scope.faces.face(&edges)?;
                    }
                }
                "pipg" => scope.faces.face(args.get(7..).ok_or("invalid face")?)?,
                "base" | "body" => {
                    scope.faces.finish(b)?;
                    if op == "body" {
                        scope.first_form = mapping::count(b);
                    }
                }
                "vect" => {}
                _ => {
                    if let Err(why) = scope.faces.wrap(b, frame, scope.first_form, &op, &args) {
                        b.texture_issue = true;
                        self.warn(&format!("texture mapping: {why}"));
                    }
                }
            }
            return Ok(());
        }
        if !scope.faces.is_empty() && BODIES.contains(&op.as_str()) {
            scope.faces.finish(b)?;
        }
        if op == "define" {
            if let Some((kind, definition)) = rest.split_once(char::is_whitespace)
                && kind.eq_ignore_ascii_case("material")
                && scope.role == "3DSC"
            {
                match materials::define(b, definition) {
                    Ok(true) => self.warn("local surface lighting, fill or texture requires review"),
                    Ok(false) => {}
                    Err(problem) => {
                        if let Some(trace) = &mut b.tiles {
                            trace.invalid = true;
                        }
                        self.warn(&format!("local material: {problem}"));
                    }
                }
                return Ok(());
            }
            if let Some((kind, definition)) = rest.split_once(char::is_whitespace)
                && matches!(kind.to_ascii_lowercase().as_str(), "style" | "style{2}")
                && matches!(scope.role, "2DSC" | "3DSC")
            {
                if let Err(problem) = b.lettering(|b| labels::define(b, definition, kind.ends_with("{2}"))) {
                    self.warn(&format!("symbol style: {problem}"));
                }
                return Ok(());
            }
            self.warn("local attribute definition requires mapping");
            let (kind, rest) = rest.split_once(char::is_whitespace).unwrap_or((rest, ""));
            if kind.eq_ignore_ascii_case("texture") && scope.role == "3DSC" {
                if b.tiles.is_some() {
                    tiles::define(b, scope.entry, rest);
                } else if b.saw_textures == Some(false) && tiles::candidate(rest) {
                    b.saw_textures = Some(true);
                }
            }
            if matches!(kind.to_ascii_lowercase().as_str(), "style" | "style{2}")
                && let Some((name, rest)) = expr::quoted(rest)
                && let Some(size) = arguments(rest.trim_start().trim_start_matches(','))?.get(1)
                && let Ok(size) = expr::expr(b, size)
            {
                b.vars.insert(format!("{STYLE}{}", name.to_lowercase()), size);
            }
            return Ok(());
        }
        if op == "style" && matches!(scope.role, "2DSC" | "3DSC") {
            if let Err(problem) = b.lettering(|b| labels::select(b, rest)) {
                self.warn(&format!("symbol style: {problem}"));
            }
            return Ok(());
        }
        if op == "style" {
            let name = expr::rhs(b, rest).and_then(|name| string(&name)).unwrap_or_default().to_lowercase();
            match b.vars.get(&format!("{STYLE}{name}")).cloned() {
                Some(size) => b.vars.insert(STYLE.into(), size),
                None => {
                    b.vars.remove(STYLE);
                }
            };
        }
        if matches!(op.as_str(), "fill" | "line_type") && scope.role != "3DSC" {
            let (setting, kind) = if op == "fill" { (HATCH, source::FILL_PATTERN) } else { (LINE, source::LINE_STYLE) };
            // The number, and the input it is of.
            let (index, input) = match taken(b, rest, &mut scope.buffer, Binding::read) {
                Ok(Binding::Surface(index, input)) if b.names(kind, &input) => (Some(index), input),
                Ok(Binding::Surface(index, _) | Binding::Number(index)) => (Some(index), "0".into()),
                _ => (None, "0".into()),
            };
            let plain_line = op == "line_type"
                && input == "0"
                && index.as_ref().is_some_and(|x| {
                    number(x).is_err()
                        && cells::whole(b, x).is_some_and(|values| !values.is_empty() && values.iter().all(|n| (0..=1).contains(n)))
                });
            let index = index.filter(|index| number(index).is_ok());
            // The first line type is a line without breaks.
            let plain = index.as_deref().and_then(|index| number(index).ok());
            let plain = plain.is_some_and(|index| if op == "fill" { [FOREGROUND, BACKGROUND].contains(&index) } else { index <= 1. });
            if input == "0" && !plain && !plain_line {
                self.warn(&format!("{op} requires mapping"));
            }
            b.vars.insert(setting.into(), input);
            match index.filter(|_| op == "fill") {
                Some(index) => b.vars.insert(FILL.into(), index),
                None if op == "fill" => drop(b.vars.remove(FILL)),
                None => {}
            }
            return Ok(());
        }
        if op == "drawindex" && scope.role == "2DSC" {
            let value = taken(b, rest, &mut scope.buffer, |b, s| expr::expr(b, s));
            match value.and_then(|v| draw_order(b, v)) {
                Ok(order) => {
                    b.vars.insert(ORDER.into(), order);
                }
                Err(reason) => self.warn(&format!("drawindex: {reason}")),
            }
            return Ok(());
        }
        if op == "pen"
            && let Ok(mut pen) = pen(b, rest, &mut scope.buffer)
        {
            if scope.role == "3DSC" {
                self.warn("3D contour pen requires review");
                // A missing GDL pen index selects pen 1. Set it where PEN runs:
                // MATERIAL 0 follows subsequent changes of pen. OWN denotes the
                // placement's pen, and a live choice still belongs to the user.
                if number(&pen).is_ok_and(|p| p != -1. && p.fract() == 0. && !(1.0..=255.).contains(&p)) {
                    pen = "1".into();
                }
            }
            b.vars.insert(PEN.into(), pen);
            return Ok(());
        }
        // The size replay belongs to one directly called parameter script.
        // The same names in helper scripts need not be the caller's inputs.
        if scope.role == "VLSC"
            && self.access.as_ref().is_some_and(|access| access.delegated)
            && (scope.in_master || self.stack.len() != 2)
            && matches!(op.as_str(), "values" | "values{2}" | "lock" | "unlock" | "hideparameter")
        {
            return Ok(());
        }
        if let Some(access) = &mut self.access
            && ((scope.role == "VLSC" && matches!(op.as_str(), "lock" | "unlock" | "hideparameter"))
                || (scope.role == "UISC" && op.starts_with("ui_")))
        {
            if scope.role == "UISC" && !scope.in_master && self.stack.len() == 1 {
                access.note_control(b, &op, rest);
            }
            if (access.delegated && (scope.in_master || self.stack.len() != 2)) || access.read(b, &op, rest).is_err() {
                access.partial = true;
            }
            return Ok(());
        }
        if op == "parameters"
            && let Some(mut settings) = self.settings.take()
        {
            let read = settings.read(b, rest);
            self.settings = Some(settings);
            return read;
        }
        if matches!(op.as_str(), "values" | "values{2}")
            && let Some(mut lists) = self.lists.take()
        {
            let read = lists.read(b, rest, op == "values{2}");
            self.lists = Some(lists);
            return read;
        }
        if op == "hotspot2"
            && scope.role == "2DSC"
            && !scope.in_master
            && !self.dialog
            && !self.hosted
            && self.stack.len() == 1
            && !b.in_pass
            && let Some((point, projected)) = plan_point(b, frame, rest)
        {
            if projected {
                if b.projected_points.len() < openarchistudio_oas::MAX_LINE_POINTS {
                    b.projected_points.push(point);
                } else {
                    self.warn("hotspot2 requires mapping");
                }
                return Ok(());
            }
            if b.plan_points.len() >= openarchistudio_oas::MAX_LINE_POINTS {
                self.warn("hotspot2 requires mapping");
                // A new optional point must never displace an ordinary one.
                let Some(i) = b.plan_points.iter().rposition(|p| !p["visible"].is_null()).filter(|_| b.guard.is_none()) else {
                    return Ok(());
                };
                b.plan_points.remove(i);
            }
            b.plan_points.push(point);
            return Ok(());
        }
        if matches!(
            op.as_str(),
            "parameters"
                | "values"
                | "values{2}"
                | "lock"
                | "unlock"
                | "hideparameter"
                | "style"
                | "drawindex"
                | "sect_fill"
                | "sect_cont"
                | "sect_attrs"
                | "sect_attrs{2}"
                | "sect_attrs{3}"
                | "pen"
                | "fill"
                | "line_type"
                | "line_property"
                | "hotspot"
                | "hotspot2"
                | "building_material"
                | "resol"
                | "hotline"
                | "hotline2"
                | "hotarc"
                | "hotarc2"
                | "toler"
        ) {
            let warning = format!("{op} requires mapping");
            if !self.issues.contains(&warning) {
                self.issues.push(warning)
            }
            // It takes its share of the buffer all the same.
            for arg in arguments(rest).unwrap_or_default() {
                if taking(arg) == Some((0, arg.len())) {
                    operands(b, arg, &mut scope.buffer)?;
                }
            }
            return Ok(());
        }
        if let Some((key, value)) = code.split_once('=')
            && let Ok(key) = expr::target(b, key)
        {
            if !key.contains('.')
                && let Some((name, _)) = key.split_once('[')
                && !b.vars.contains_key(&format!("array:{name}"))
            {
                return Err("undeclared array".into());
            }
            let trimmed = value.trim();
            if let Some((verb, inner)) = polyops::call(trimmed) {
                return scope.polygons.assign(b, key, verb, inner, &mut None);
            }
            if flow::group_call(trimmed).is_some() {
                let name = scope.keep_group(b, trimmed)?;
                return Binding::Text(name).set(&mut b.vars, key);
            }
            if let Some((verb, inner)) = trimmed.strip_suffix(')').and_then(|s| s.split_once('('))
                && let verb = verb.trim().to_ascii_lowercase()
                && matches!(verb.as_str(), "application_query" | "request" | "request{2}" | "request{3}" | "request{4}")
                && let [request, argument, targets @ ..] = arguments(inner)?.as_slice()
            {
                let request = string(&expr::rhs(b, request)?)?;
                let argument = expr::rhs(b, argument).and_then(|argument| string(&argument));
                if verb == "request"
                    && argument.as_deref() == Ok("")
                    && let [target] = targets
                    && let Some(markers) = match request.to_ascii_lowercase().as_str() {
                        "window_show_dim" => Some("window"),
                        "door_show_dim" => Some("door"),
                        "window_door_show_dim" => Some(if self.door { "door" } else { "window" }),
                        _ => None,
                    }
                {
                    let output = expr::key(b, target)?;
                    if scope.role == "VLSC" {
                        self.warn("marker visibility unavailable in parameter script");
                        Binding::Number("0".into()).set(&mut b.vars, output)?;
                        return Binding::Number("0".into()).set(&mut b.vars, key);
                    }
                    let mut visible = "1".to_owned();
                    if !self.dialog && matches!(scope.role, "2DSC" | "3DSC") {
                        let plan = scope.role == "2DSC";
                        let view = usize::from(plan);
                        self.model_option_used[view] = true;
                        b.asks_view_settings[view] = true;
                        if b.bind_view_settings[view] {
                            visible = Self::display_parameter(b, json!({"markers":markers,"plan":plan}), 1.)?;
                        }
                    }
                    Binding::Number(visible).set(&mut b.vars, output)?;
                    return Binding::Number("1".into()).set(&mut b.vars, key);
                }
                // A helper can ask for its outermost caller. Never expose a library path or let a
                // malformed filename introduce the control characters reserved for text fields.
                if verb == "request"
                    && request.eq_ignore_ascii_case("name_of_main")
                    && argument.as_deref() == Ok("")
                    && let [target] = targets
                    && self.stack.len() > 1
                    && let Some(main) = self.stack[0].rsplit(['/', '\\']).next()
                    && !main.is_empty()
                    && !main.chars().any(char::is_control)
                    && limited(json!(main).to_string()).is_ok()
                {
                    let output = expr::key(b, target)?;
                    Binding::Text(main.into()).set(&mut b.vars, output)?;
                    return Binding::Number("1".into()).set(&mut b.vars, key);
                }
                if verb == "request"
                    && matches!(scope.role, "2DSC" | "3DSC")
                    && request.eq_ignore_ascii_case("height_of_style")
                    && matches!(targets.len(), 1 | 3)
                    && let Ok(name) = &argument
                    && let Ok(metrics) = labels::measure::style_metrics(b, name)
                {
                    let outputs = targets.iter().map(|name| expr::key(b, name)).collect::<Result<Vec<_>>>()?;
                    self.warn("Height_of_style estimates font metrics from the native line pitch");
                    for (output, value) in outputs.into_iter().zip(metrics) {
                        let metric = b.shared.keep(value)?;
                        Binding::Number(metric).set(&mut b.vars, output)?;
                    }
                    return Binding::Number(targets.len().to_string()).set(&mut b.vars, key);
                }
                if verb == "request"
                    && matches!(scope.role, "2DSC" | "3DSC")
                    && request.eq_ignore_ascii_case("textblock_info")
                    && let (Ok(name), [width, height]) = (&argument, targets)
                    && let Ok([w, h]) = labels::measure::size(b, name)
                {
                    let width = expr::key(b, width)?;
                    let height = expr::key(b, height)?;
                    self.warn("TEXTBLOCK_INFO estimates text dimensions from styles and usual letter widths");
                    Binding::Number(w).set(&mut b.vars, width)?;
                    Binding::Number(h).set(&mut b.vars, height)?;
                    return Binding::Number("2".into()).set(&mut b.vars, key);
                }
                let argument = argument.unwrap_or_default();
                let warning = if verb == "application_query"
                    && request.eq_ignore_ascii_case("MEPMODELER")
                    && argument.eq_ignore_ascii_case("IsAvailable()")
                {
                    Some("MEP Modeler unavailable during local import")
                } else if verb == "request" && request.eq_ignore_ascii_case("view_rotangle") && argument.is_empty() {
                    Some("plan geometry evaluated in unrotated object coordinates")
                } else {
                    None
                };
                if let (Some(warning), [target]) = (warning, targets) {
                    let output = expr::key(b, target)?;
                    self.warn(warning);
                    Binding::Number("0".into()).set(&mut b.vars, output)?;
                    return Binding::Number("1".into()).set(&mut b.vars, key);
                }
                // The units a project of ours works in.
                let unit = match request.to_ascii_lowercase().as_str() {
                    "working_length_unit" | "linear_dimension" | "radial_dimension" | "sill_height_dimension" | "window_door_dimension" => {
                        Some("%.0mm")
                    }
                    "area_dimension" => Some("%.2sqm"),
                    "elevation_dimension" | "level_dimension" => Some("%.3m"),
                    "working_angle_unit" | "angular_dimension" | "calc_angle_unit" => Some("%.2dd"),
                    "calc_length_unit" => Some("%.3m"),
                    "calc_area_unit" => Some("%.2sqm"),
                    "calc_volume_unit" => Some("%.2cum"),
                    _ => None,
                };
                if let (Some(unit), "request", [target]) = (unit, verb.as_str(), targets) {
                    let output = expr::key(b, target)?;
                    Binding::Text(unit.into()).set(&mut b.vars, output)?;
                    return Binding::Number("1".into()).set(&mut b.vars, key);
                }
                // Nobody answers. A script reads that from the zero, and its variables stay as they are.
                self.warn(&format!("request {} unanswered during local import", short(&request)));
                for target in targets.iter().skip(usize::from(verb != "request" && verb != "application_query" && targets.len() > 1)) {
                    if let Ok(name) = expr::key(b, target)
                        && !name.contains(['.', '['])
                        && !["", "string:", "array:", "dict:"].iter().any(|kind| b.vars.contains_key(&format!("{kind}{name}")))
                    {
                        b.vars.insert(name, "0".into());
                    }
                }
                return Binding::Number("0".into()).set(&mut b.vars, key);
            }
            if let Some([part, option, output]) = Self::global_query(trimmed)? {
                let names = [part, option].map(|name| expr::rhs(b, name).and_then(|name| string(&name)).ok());
                if let [Some(part), Some(option)] = names
                    && let Some((value, source)) = self.view_option(scope.role, &part, &option)
                {
                    if !self.dialog && matches!(scope.role, "3DSC" | "2DSC") {
                        self.model_option_used[usize::from(scope.role == "2DSC")] = true;
                    }
                    if matches!(source, ViewSource::Library | ViewSource::OtherView) {
                        self.warn("view options read as their library has them");
                    }
                    let output = expr::key(b, output)?;
                    let (value, success) = if source != ViewSource::Library && matches!(value, Binding::Number(_)) {
                        let view = usize::from(scope.role == "2DSC");
                        b.asks_view_settings[view] = true;
                        if b.bind_view_settings[view] {
                            self.bind_option(b, scope.role, &part, &option, &output, matches!(source, ViewSource::Saved(_)))?
                        } else if source == ViewSource::Saved(false) {
                            return Binding::Number("0".into()).set(&mut b.vars, key);
                        } else {
                            (value, "1".into())
                        }
                    } else {
                        if matches!(source, ViewSource::Active | ViewSource::Saved(true)) {
                            self.warn("text view option fixed at import for this object");
                        }
                        (value, "1".into())
                    };
                    value.set(&mut b.vars, output)?;
                    return Binding::Number(success).set(&mut b.vars, key);
                }
                // No view-option object is loaded. Honor the source's own
                // failure branch, leaving its output parameter untouched.
                self.view_options_missing = true;
                let warning = "LIBRARYGLOBAL unavailable, using script fallback";
                if !self.issues.iter().any(|s| s == warning) {
                    self.issues.push(warning.into())
                }
                return Binding::Number("0".into()).set(&mut b.vars, key);
            }
            if let Some((verb, inner)) = trimmed.strip_suffix(')').and_then(|value| value.split_once('('))
                && verb.trim().eq_ignore_ascii_case("split")
                && let [text, format, targets @ ..] = arguments(inner)?.as_slice()
            {
                let parts = expr::split(&string(&expr::rhs(b, text)?)?, &string(&expr::rhs(b, format)?)?);
                let count = parts.len().min(targets.len());
                for (part, target) in parts.into_iter().zip(targets) {
                    let output = expr::key(b, target)?;
                    part.set(&mut b.vars, output)?;
                }
                return Binding::Number(count.to_string()).set(&mut b.vars, key);
            }
            let value = if let Some(inner) = trimmed.strip_prefix("_(").and_then(|s| s.strip_suffix(')')) {
                if !self.issues.iter().any(|v| v == "localized text uses source language") {
                    self.issues.push("localized text uses source language".into());
                }
                inner
            } else {
                value
            };
            if let Some((verb, _)) = value.trim().split_once('(')
                && (verb.trim().eq_ignore_ascii_case("get") || verb.trim().eq_ignore_ascii_case("use"))
            {
                let values = operands(b, value, &mut scope.buffer)?;
                let [v] = values.as_slice() else { return Err("expected a single buffer value".into()) };
                return Binding::Number(v.clone()).set(&mut b.vars, key);
            }
            if let Some((verb @ ("min" | "max"), inner)) =
                value.trim().strip_suffix(')').and_then(|v| v.split_once('(')).map(|(verb, inner)| (verb.trim(), inner))
                && taking(inner).is_some_and(|(start, end)| inner[..start].trim().is_empty() && inner[end..].trim().is_empty())
            {
                let values = operands(b, inner, &mut scope.buffer)?;
                let least = expr::extreme(b, verb, &values)?;
                return Binding::Number(least).set(&mut b.vars, key);
            }
            let result = taken(b, value, &mut scope.buffer, Binding::read)?;
            if matches!(scope.role, "2DSC" | "3DSC")
                && !key.contains(['.', cells::INDEX])
                && let Binding::Text(text) = &result
                && let Some(template) = labels::passing(b, value, text)
            {
                cells::write(b, key.clone(), result)?;
                labels::associate(&mut b.vars, &key, &template);
                return Ok(());
            }
            return cells::write(b, key, result);
        }
        let mut frame = frame.clone();
        if matches!(
            op.as_str(),
            "poly2"
                | "poly2_"
                | "poly2_a"
                | "poly2_b"
                | "poly2_b{2}"
                | "poly2_b{3}"
                | "poly2_b{4}"
                | "poly2_b{5}"
                | "poly2_b{6}"
                | "prism"
                | "prism_"
                | "cprism_"
                | "cprism_{2}"
                | "cprism_{3}"
                | "sprism_"
                | "sprism_{2}"
                | "fprism_"
                | "hprism_"
                | "poly"
                | "poly_"
                | "rect"
                | "circle"
        ) {
            let start = match op.as_str() {
                "poly2_a" => 3,
                "poly2_b" => 4,
                // The fill's origin and directions, then its gradient, then
                // its category and distortion, all of them its appearance.
                "poly2_b{2}" => 7,
                "poly2_b{3}" => 10,
                "poly2_b{4}" => 11,
                "poly2_b{5}" | "poly2_b{6}" => 13,
                _ => 2,
            };
            // Read the polygon once even if two display styles share it.
            let mut marks = 5;
            let mut alternative = None;
            // The pens of the fill's lines and ground.
            let mut inks = [None, None];
            // What a solid says of its own faces, whatever the script draws with.
            let mut own = None;
            let fields = if op.starts_with("poly2") {
                let raw = arguments_up_to(rest, 8192)?;
                // The buffer may hold what comes before the points too.
                let whole = raw.iter().take(start).any(|arg| taking(arg) == Some((0, arg.len())));
                let all = if whole { operands(b, rest, &mut scope.buffer)? } else { Vec::new() };
                let raw = if whole { all.iter().map(String::as_str).collect() } else { raw };
                if raw.len() <= start {
                    return Err("missing polygon arguments".into());
                }
                // Whether it has a contour, a fill, and an edge back to its start.
                let display = expr::expr(b, raw[1])?;
                if let Some(value) = number(&display).ok().or_else(|| settled(&b.shared, &b.guard, &display)) {
                    marks = value as i32;
                } else if let Some(values) = cells::whole(b, &display)
                    && values.len() == 2
                    && let (Some(&first), Some(&last)) = (values.first(), values.last())
                    && first >= 0
                    && last <= i32::MAX as i64
                {
                    marks = first as i32;
                    alternative = Some((last as i32, expr::equal(b, &display, last)?));
                } else {
                    b.need(&display);
                    self.warn("dynamic polygon display drawn as a closed outline");
                }
                let back = match op.as_str() {
                    "poly2_b" | "poly2_b{2}" | "poly2_b{3}" | "poly2_b{4}" => Some(3),
                    "poly2_b{5}" | "poly2_b{6}" => Some(5),
                    _ => None,
                };
                if marks & 2 != 0 || alternative.as_ref().is_some_and(|(other, _)| other & 2 != 0) {
                    let at = back.map(|at| at - 1).or((op == "poly2_a").then_some(2));
                    inks = [at, back].map(|at| pen(b, raw[at?], &mut scope.buffer).ok());
                }
                let mut fields = vec![expr::expr(b, raw[0])?];
                fields.resize(start, String::new());
                fields.extend(operands(b, &raw[start..].join(","), &mut scope.buffer)?);
                fields
            } else if matches!(op.as_str(), "sprism_" | "sprism_{2}") {
                let raw = arguments_up_to(rest, 528)?;
                if raw.len() <= 3 || raw[..3].iter().any(|a| a.is_empty() || a.contains('(')) {
                    return Err("invalid sloped prism materials".into());
                }
                self.warn("prism edge display requires review");
                own = Some(self.coat(b, &raw[..3]));
                let pair = op == "sprism_{2}";
                let mut args = raw[3..].to_vec();
                // Literal side materials describe appearance only. GET and
                // USE can expand to several fields, so resolve them in order.
                if pair && args.len() > 13 && args[0].parse::<usize>().is_ok_and(|n| n <= 128 && 13 + n * 4 == args.len()) {
                    for row in args[13..].as_chunks_mut::<4>().0 {
                        if string(row[3]).is_ok() {
                            row[3] = "0";
                        }
                    }
                }
                let values = operands(b, &args.join(","), &mut scope.buffer)?;
                frame = frame.workable(false)?;
                let before = own.as_ref().map(|own| std::mem::replace(&mut b.surface, own.clone()));
                let made = prism::translate(b, &mut frame, &values, pair).and_then(|made| match made {
                    prism::Made::Flat(fields) => Ok(Some(fields)),
                    prism::Made::Drawn => Ok(None),
                    prism::Made::Tilted([low, high], corners) => self.tilted(b, &frame, [&low, &high], &corners).map(|()| None),
                });
                b.surface = before.unwrap_or_default();
                let Some(flat) = made? else { return Ok(()) };
                flat
            } else if matches!(op.as_str(), "fprism_" | "hprism_") {
                let raw = arguments_up_to(rest, 528)?;
                if raw.len() <= 4 || raw[..4].iter().any(|a| a.is_empty() || a.contains('(')) {
                    return Err("invalid hilled prism materials".into());
                }
                self.warn("prism edge display requires review");
                let coat = self.coat(b, &raw[..4]);
                let values = operands(b, &raw[4..].join(","), &mut scope.buffer)?;
                let before = std::mem::replace(&mut b.surface, coat.clone());
                let rest = self.hilled(b, &frame, &values, if op == "hprism_" { 5 } else { 4 });
                b.surface = before;
                own = Some(coat);
                let Some(fields) = rest? else { return Ok(()) };
                fields
            } else if matches!(op.as_str(), "poly" | "poly_" | "rect" | "circle") {
                // A face in the axes' own plane is a prism with no height.
                let mut fields = operands(b, rest, &mut scope.buffer)?;
                if op == "circle" {
                    let [radius] = fields.as_slice() else { return Err("invalid circle".into()) };
                    fields = ["2", "0", "0", "900", radius, "360", "4001"].map(str::to_owned).to_vec();
                }
                if op == "rect" {
                    let [x, y] = fields.as_slice() else { return Err("invalid rectangle".into()) };
                    let none = "0".to_owned();
                    fields = [&"4".to_owned(), &none, &none, x, &none, x, y, &none, y].map(String::clone).to_vec();
                }
                fields.insert(1.min(fields.len()), "0".into());
                fields
            } else if op.starts_with("cprism_") {
                let raw = arguments(rest)?;
                let first = if op == "cprism_{3}" { 4 } else { 3 };
                if raw.len() <= first || raw[..first].iter().any(|a| a.is_empty() || a.contains('(')) {
                    return Err("invalid coloured prism header".into());
                }
                self.warn("prism edge display requires review");
                own = Some(self.coat(b, &raw[..3]));
                operands(b, &raw[first..].join(","), &mut scope.buffer)?
            } else {
                operands(b, rest, &mut scope.buffer)?
            };
            let n = b.fixed::<usize>(fields.first().ok_or("missing vertex count")?, "dynamic vertex count")?;
            let stride = match op.as_str() {
                "poly" | "poly2" | "prism" | "rect" => 2,
                "cprism_{2}" | "cprism_{3}" => 5,
                _ => 3,
            };
            if n == 0 && fields.len() <= start {
                self.warn("outlines without area not drawn");
                return Ok(());
            }
            let plan = op.starts_with("poly2");
            let limit = if plan { MAX_COMPACT_FILL_POINTS } else { POLYGON_ROWS };
            if !(2..=limit).contains(&n) || fields.len() != start + n * stride {
                return Err("invalid polygon arguments".into());
            }
            if stride == 5 && fields[start..].as_chunks::<5>().0.iter().any(|row| !section::same(&row[2], "0")) {
                let before = own.map(|own| std::mem::replace(&mut b.surface, own));
                let made = self.spread(b, &frame, &fields[1], &fields[start..]);
                b.surface = before.unwrap_or_else(|| std::mem::take(&mut b.surface));
                return made;
            }
            if plan
                && stride == 3
                && alternative.is_none()
                && let Some(tests) = polyops::closings(b, &fields[start..])
            {
                let parent = b.guard.clone();
                let result = (|| {
                    let mut points = fields[start..].to_vec();
                    let mut active = parent.clone();
                    for (i, test) in tests.into_iter().enumerate() {
                        let last = 3 * i + 2;
                        if let Some(test) = test {
                            if i >= 2 {
                                b.guard = flow::guard(&b.shared, &active, &test)?;
                                points[last] = "-1".into();
                                let outline = self.outline(b, &mut frame, &points[..=last], stride, true)?;
                                if !outline.is_empty() {
                                    self.plan_polygon(b, &frame, &outline, marks, inks.clone())?;
                                }
                            }
                            active = flow::guard(&b.shared, &active, &flow::negated(&test))?;
                        }
                        points[last] = "0".into();
                    }
                    b.guard = active;
                    let outline = self.outline(b, &mut frame, &points, stride, true)?;
                    if !outline.is_empty() {
                        self.plan_polygon(b, &frame, &outline, marks, inks)?;
                    }
                    Ok(())
                })();
                b.guard = parent;
                return result;
            }
            let outline = self.outline(b, &mut frame, &fields[start..], stride, plan)?;
            if outline.is_empty() {
                self.warn("outlines without area not drawn");
                return Ok(());
            }
            if !plan {
                if op == "prism_" {
                    self.warn("prism edge display requires review");
                }
                let open = outline.open;
                let notch = outline.notch();
                let area = outline.moving_edges(b, notch.is_some())?;
                let mut form =
                    if let Some(profile) = notch { json!({"profile":profile}) } else { outline.sketch(&frame, frame::sides(b))? };
                // A prism whose height evaluates to zero leaves the same face as
                // one drawn with a literal zero. Its next instance can be a solid.
                let height = number(&fields[1]).ok();
                if height.is_none_or(|h| h == 0.) {
                    form["allow_surface"] = json!(true);
                }
                if open && height != Some(0.) {
                    form["no_volume"] = json!(true);
                }
                let surface = own.map(|own| std::mem::replace(&mut b.surface, own));
                let guard = area.map(|test| b.guard.replace(test));
                let made = frame.extrude(b, form, &mm(&fields[1]));
                if let Some(outer) = guard {
                    b.guard = outer;
                }
                b.surface = surface.unwrap_or_else(|| std::mem::take(&mut b.surface));
                return made;
            }
            let Some((other, test)) = alternative else {
                return self.plan_polygon(b, &frame, &outline, marks, inks);
            };
            let parent = b.guard.clone();
            let result = (|| {
                b.guard = flow::guard(&b.shared, &parent, &test)?;
                self.plan_polygon(b, &frame, &outline, other, inks.clone())?;
                b.guard = flow::guard(&b.shared, &parent, &flow::negated(&test))?;
                self.plan_polygon(b, &frame, &outline, marks, inks)
            })();
            b.guard = parent;
            return result;
        }
        if matches!(op.as_str(), "spline2" | "spline2a") {
            let args = operands(b, rest, &mut scope.buffer)?;
            let line = spline::line(b, &frame, &args, op == "spline2a")?;
            return b.push("symbols", json!({"line":line}));
        }
        if matches!(op.as_str(), "xform" | "rot" | "rot2" | "rotx" | "roty" | "rotz" | "mul2" | "mul" | "mulx" | "muly" | "mulz") {
            if offsets.len() >= 128 {
                return Err("transformation limit".into());
            }
            let mut args = operands(b, rest, &mut scope.buffer)?;
            if op == "xform" {
                // Which way its axes go is no formula.
                for (_, factor) in args.iter_mut().enumerate().filter(|(k, _)| k % 4 != 3) {
                    *factor = b.fixed::<f64>(factor, "dynamic xform")?.to_string();
                }
            }
            if scope.role == "3DSC" {
                frame.model_transform(&op, &args)?;
            } else {
                frame.plan_transform(&op, &args)?;
            }
            for part in &mut frame.at {
                *part = b.shared.keep(std::mem::take(part))?;
            }
            offsets.push(frame);
            return Ok(());
        }
        if matches!(
            op.as_str(),
            "armc"
                | "arme"
                | "bprism_"
                | "coons"
                | "elbow"
                | "ellips"
                | "extrude"
                | "plane"
                | "plane_"
                | "pyramid"
                | "revolve"
                | "ruled"
                | "ruled{2}"
                | "sweep"
                | "tube"
                | "tube{2}"
                | "tubea"
                | "mesh"
                | "mass"
                | "slab_"
                | "cslab_"
                | "roof_"
                | "croof_"
                | "cwall_"
        ) {
            if matches!(op.as_str(), "bprism_" | "tube{2}" | "mass" | "cslab_" | "croof_" | "cwall_") {
                let raw = arguments_up_to(rest, 8192)?;
                if raw.len() <= 3 || raw[..3].iter().any(|a| a.is_empty() || a.contains('(')) {
                    return Err(format!("invalid surfaces of {op}"));
                }
                let coat = self.coat(b, &raw[..3]);
                let mut args = operands(b, &raw[3..].join(","), &mut scope.buffer)?;
                let before = std::mem::replace(&mut b.surface, coat);
                let made = match op.as_str() {
                    "bprism_" => self.bent(b, &frame, &args),
                    "mass" => self.mass(b, &frame, &args),
                    "cslab_" => self.slab(b, &frame, &args),
                    "croof_" => self.pitched(b, &frame, &args),
                    "cwall_" => self.straight(b, frame, &args),
                    _ => {
                        // Each side has a surface of its own after its status.
                        let count = args.first().map(|n| b.fixed::<usize>(n, "dynamic vertex count")).transpose()?.unwrap_or(0);
                        if count > 256 || args.len() < 3 + count * 4 {
                            return Err("invalid tube".into());
                        }
                        let mut k = 0;
                        args.retain(|_| {
                            k += 1;
                            k <= 3 || k > 3 + count * 4 || k % 4 != 3
                        });
                        self.tube(b, &frame, &args)
                    }
                };
                b.surface = before;
                return made;
            }
            let args = operands(b, rest, &mut scope.buffer)?;
            return match op.as_str() {
                "armc" | "arme" => self.arm(b, frame, &args),
                "coons" => self.coons(b, &frame, &args),
                "elbow" => self.elbow(b, &frame, &args),
                "ellips" => self.ellipsoid(b, frame, &args),
                "extrude" => self.extrude(b, frame, &args),
                "plane" | "plane_" => self.plane(b, &frame, &op, &args),
                "pyramid" => self.pyramid(b, &frame, &args),
                "revolve" => self.revolve(b, &frame, &args),
                "sweep" => self.sweep(b, &frame, &args),
                "tube" => self.tube(b, &frame, &args),
                "tubea" => self.level_pipe(b, &frame, &args),
                "mesh" => self.net(b, &frame, &args),
                "slab_" => self.slab(b, &frame, &args),
                "roof_" => self.pitched(b, &frame, &args),
                _ => self.ruled(b, &frame, &args),
            };
        }
        if !matches!(
            op.as_str(),
            "binary"
                | "cone"
                | "sphere"
                | "add"
                | "addx"
                | "addy"
                | "addz"
                | "add2"
                | "block"
                | "cylind"
                | "line2"
                | "rect2"
                | "arc2"
                | "circle2"
        ) {
            // An assignment that got here has no place to go to.
            if let Some((name, _)) = code.split_once('=')
                && op.contains(['[', '.'])
            {
                expr::key(b, name)?;
            }
            return Err(format!("unsupported {}", short(&op)));
        }
        let operands = operands(b, rest, &mut scope.buffer)?;
        if op == "binary" {
            let (mode, body) = match operands.iter().map(String::as_str).collect::<Vec<_>>()[..] {
                [mode] | [mode, "1"] | [mode, "0", _] => (mode, None),
                [mode, "1", index] => {
                    let index = b.fixed::<i32>(index, "dynamic body index")?;
                    (mode, usize::try_from(index).ok().map(|n| n.checked_sub(1).ok_or("invalid body index")).transpose()?)
                }
                _ => return Err("unsupported stored body".into()),
            };
            if mode != "0" {
                self.warn("surfaces of a stored body require mapping");
            }
            let bodies = match self.bodies.get(&scope.entry.path) {
                Some(bodies) => bodies.clone(),
                None => {
                    let bodies = std::rc::Rc::new(source::stored_bodies(scope.entry)?);
                    self.bodies.insert(scope.entry.path.clone(), bodies.clone());
                    bodies
                }
            };
            // Without an index, or with a negative one, every body is placed.
            let chosen = match body {
                Some(n) => bodies.get(n..=n).ok_or("missing stored body")?,
                None => bodies.as_slice(),
            };
            for body in chosen {
                b.steps += body.triangles.len() / 16;
                b.step()?;
                if body.closed {
                    let mut form = json!({"mesh":body.triangles,"material":b.surface});
                    frame.hold(&mut form)?;
                    b.body(form)?;
                    continue;
                }
                // A sheet holds no volume.
                let mut sheet = reckon::Body::default();
                for corners in &body.triangles {
                    let ring = corners.iter().map(|p| sheet.corner(&reckon::numbers(*p))).collect::<Result<Vec<_>>>()?;
                    sheet.face([ring]);
                }
                sheet.draw(b, &frame)?;
            }
            return Ok(());
        }
        let args = operands.iter().map(|arg| mm(arg)).collect::<Vec<_>>();
        if matches!((op.as_str(), args.len()), ("block", 3) | ("cylind", 2) | ("sphere", 1)) && args.iter().any(|dim| number(dim) == Ok(0.))
        {
            self.warn("zero-volume primitive omitted");
            return Ok(());
        }
        let point = match (op.as_str(), args.as_slice()) {
            ("add", [a, b, c]) => frame.point(a, b, c),
            ("add2", [a, b]) => frame.point(a, b, "0"),
            ("addx", [a]) => frame.point(a, "0", "0"),
            ("addy", [a]) => frame.point("0", a, "0"),
            ("addz", [a]) => frame.point("0", "0", a),
            ("block", [w, d, h]) => {
                let frame = frame.workable(false)?;
                let profile = [frame.profile("0", "0")?, frame.profile(w, "0")?, frame.profile(w, d)?, frame.profile("0", d)?];
                return frame.extrude(b, json!({"profile":profile}), h);
            }
            ("sphere", [r]) => {
                let [x, y, z] = &frame.at;
                // An upright ball on the object's own XZ needs no placement.
                let own = y == "0" && frame.radius(r, true).is_ok();
                let (centre, r) = if own { ([x.as_str(), z.as_str()], frame.radius(r, true)?) } else { (["0", "0"], r.clone()) };
                let mut profile = Vec::new();
                for i in -8..=8 {
                    let a = f64::from(i) * std::f64::consts::PI / 16.;
                    let u = if i == -8 || i == 8 { centre[0].into() } else { add(centre[0], &format!("({r})*{:.12}", a.cos())) };
                    profile.push([u, add(centre[1], &format!("({r})*{:.12}", a.sin()))]);
                }
                let axis = [[centre[0], "0"], [centre[0], "1"]];
                let mut form = json!({"plane":"xz","profile":profile,"axis":axis,"to":360,"material":b.surface});
                if own {
                    frame.orient(&mut form);
                } else {
                    frame.hold(&mut form)?;
                }
                return b.body(form);
            }
            ("cylind", [h, r]) => return frame.cylinder(b, h, r),
            ("cone", [h, low, high, _, _]) => {
                // Its ends are square to the axis at 90 degrees.
                let upright = |a: &String| number(a).is_ok_and(|a| a == 90.);
                if !(upright(&operands[3]) && upright(&operands[4])) {
                    return self.leaning(b, &frame, h, [low, high], [&operands[3], &operands[4]]);
                }
                if low == high {
                    return frame.cylinder(b, h, low);
                }
                return frame.cone(b, h, [low, high]);
            }
            ("line2" | "rect2", [a, c, d, e]) => {
                let (p, q) = (frame.profile(a, c)?, frame.profile(d, e)?);
                if op == "line2" {
                    return b.push("symbols", json!({"line":[p,q]}));
                }
                let (r, s) = (frame.profile(d, c)?, frame.profile(a, e)?);
                return b.push("symbols", json!({"line":[p,r,q,s,p]}));
            }
            ("arc2", [a, c, r, _, _]) => return b.push("symbols", frame.arc([a, c], r, [&operands[3], &operands[4]])?),
            ("circle2", [a, c, r]) => return b.push("symbols", frame.arc([a, c], r, ["0", "360"])?),
            _ => return Err(format!("invalid arguments for {op}")),
        };
        if offsets.len() >= 128 || point.iter().any(|s| s.len() > 900) {
            return Err("transformation limit".into());
        }
        frame.at = point;
        offsets.push(frame);
        Ok(())
    }
}

fn mm(s: &str) -> String {
    number(s).map_or_else(|_| format!("({s})*1000"), |n| (n * 1000.).to_string())
}

fn operands(b: &mut Builder, rest: &str, buffer: &mut queue::Buffer) -> Result<Vec<String>> {
    let mut values = Vec::new();
    let mut remaining = queue::MAX_BYTES;
    let args = arguments_up_to(rest, 8192)?;
    if args.len() > 257 {
        b.steps += args.len() - 257;
        b.step()?;
    }
    for arg in args {
        let start = values.len();
        // The whole operand is one call, not a formula that begins and ends with one.
        if taking(arg) == Some((0, arg.len()))
            && let Some((op, inner)) = arg.strip_suffix(')').and_then(|v| v.split_once('('))
        {
            let n = b.fixed::<usize>(&expr::expr(b, inner)?, "dynamic buffer count")?;
            buffer.read(b, n, op.trim().eq_ignore_ascii_case("get"), &mut values)?;
        } else if let Some(list) = cells::spread(b, arg)? {
            if list.len() > queue::MAX_VALUES - start {
                return Err("operand limit".into());
            }
            values.extend(list);
        } else {
            if start == queue::MAX_VALUES {
                return Err("operand limit".into());
            }
            values.push(taken(b, arg, buffer, |b, arg| expr::expr(b, arg))?);
        }
        remaining = remaining.checked_sub(queue::bytes(&values[start..])).ok_or("operand limit")?;
    }
    Ok(values)
}

/// Where a formula takes a value of the parameter buffer.
fn taking(source: &str) -> Option<(usize, usize)> {
    first_call(source, &[*b"get", *b"use"])
}

/// Find the first GET, USE or IND without allocating a lowercase copy
/// and two lists of matches for every operand. A match is ASCII, so
/// both ends of the name are character boundaries even in Unicode text.
fn first_call(source: &str, names: &[[u8; 3]]) -> Option<(usize, usize)> {
    if !source.contains('(') {
        return None;
    }
    source.as_bytes().windows(3).enumerate().find_map(|(start, word)| {
        if !names.iter().any(|name| word.eq_ignore_ascii_case(name)) {
            return None;
        }
        if source[..start].ends_with(|c: char| c.is_alphanumeric() || matches!(c, '_' | '~' | '.' | '"' | '`' | '\'')) {
            return None;
        }
        let rest = &source[start + word.len()..];
        let open = start + word.len() + rest.len() - rest.trim_start().len();
        if !source[open..].starts_with('(') {
            return None;
        }
        let mut depth = 0_usize;
        let close = source[open..].char_indices().find_map(|(i, c)| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            (depth == 0).then_some(open + i)
        })?;
        Some((start, close + 1))
    })
}

/// The number of a pen, that of an input where the script has it from one; [`OWN`], the placement's.
fn pen(b: &mut Builder, source: &str, buffer: &mut queue::Buffer) -> Result<String> {
    match taken(b, source, buffer, Binding::read)? {
        Binding::Number(value) => Ok(value),
        // Of several, one with no input has its own number.
        Binding::Surface(value, input) if [",0,", ",0)", "Value_"].iter().any(|some| input.contains(some)) => {
            let none = expr::equal(b, &input, 0)?;
            b.shared.keep(format!("if({none},{value},{input})"))
        }
        Binding::Surface(_, input) => Ok(input),
        _ => Err("invalid pen".into()),
    }
}

/// Keep the actual input, including a formula. The object rounds it to a display level after evaluation.
/// An out-of-range choice leaves the last valid setting in effect.
fn draw_order(b: &Builder, value: String) -> Result<String> {
    if let Ok(index) = number(&value) {
        return if index > 0. && index <= 50. { Ok(value) } else { Err("expected a number above 0 and at most 50".into()) };
    }
    let previous = b.vars.get(ORDER).map_or("0", String::as_str);
    b.shared.keep(format!("if(and(({value})>0,({value})<=50),{value},{previous})"))
}

/// Give a mark its display priority and pen, and a line its type.
pub(super) fn inked(b: &Builder, mark: &mut Value) {
    if let Some(order) = b.vars.get(ORDER) {
        match number(order) {
            Ok(0.) => {}
            Ok(n) => mark["order"] = json!(n),
            Err(_) => mark["order"] = json!(order),
        }
    }
    if let Some(pen) = b.vars.get(PEN) {
        match number(pen) {
            Ok(pen) if (1.0..=255.0).contains(&pen) => mark["pen"] = json!(pen as u8),
            Ok(_) => {}
            Err(_) => mark["pen"] = json!(pen),
        }
    }
    if (!mark["line"].is_null() || !mark["arc"].is_null())
        && let Some(line) = b.vars.get(LINE).map(|line| b.shared.paint(line.clone())).filter(|line| !line.is_empty())
    {
        mark["style"] = json!(line);
    }
}

fn shadow(b: &mut Builder, source: &str) -> Result<()> {
    let args = arguments_up_to(source, 2)?;
    let (cast, receive) = match args[..] {
        [cast] => (cast, "on"),
        [cast, receive] => (cast, receive),
        _ => return Err("missing casting mode".into()),
    };
    let cast = match cast.to_ascii_lowercase().as_str() {
        "auto" => "0",
        "on" => "1",
        "off" => "2",
        _ => return Err("unknown casting mode".into()),
    };
    let ignore = match receive.to_ascii_lowercase().as_str() {
        "on" => "0",
        "off" => "1",
        _ => return Err("unknown receiving mode".into()),
    };
    b.vars.insert(SHADOW_CAST.into(), cast.into());
    b.vars.insert(NO_RECEIVE.into(), ignore.into());
    Ok(())
}

pub(super) fn shadowed(b: &Builder, form: &mut Value) -> Result<()> {
    if form["void"] == true {
        return Ok(());
    }
    let Some(cast) = b.vars.get(SHADOW_CAST) else { return Ok(()) };
    let ignore = b.vars.get(NO_RECEIVE).map_or("0", String::as_str);
    let mode = match cast.as_str() {
        "0" => Some("auto"),
        "1" => Some("on"),
        "2" => Some("off"),
        _ => None,
    };
    form["shadow"] = match (mode, ignore) {
        (Some(mode), "0" | "1") => json!({"cast":mode, "receive":ignore=="0"}),
        _ => {
            let receive = b.shared.keep(format!("not({ignore})"))?;
            json!({"cast_formula":cast, "receive_formula":receive})
        }
    };
    Ok(())
}

/// Read a formula with the values it takes of the parameter buffer, each under a name of its own meanwhile.
fn taken<T>(b: &mut Builder, source: &str, buffer: &mut queue::Buffer, read: impl FnOnce(&mut Builder, &str) -> Result<T>) -> Result<T> {
    let Some(mut at) = taking(source) else { return read(b, source) };
    // These are parser temporaries, not script assignments. Never obscure a
    // script name (including a read of an unset one), or bypass a path's
    // write log by removing an existing variable when the read ends.
    const PREFIX: &str = "value_taken_";
    let reserved: BTreeSet<_> = words(source)
        .filter(|s| s.len() > PREFIX.len() && s.starts_with(['v', 'V']))
        .filter_map(|s| s.to_lowercase().strip_prefix(PREFIX)?.parse::<usize>().ok())
        .collect();
    let (mut formula, mut slots, mut next) = (source.to_owned(), Vec::new(), 0_usize);
    loop {
        if slots.len() == 64 {
            return Err("operand limit".into());
        }
        let (start, end) = at;
        let values = operands(b, &formula[start..end], buffer)?;
        let [value] = values.as_slice() else { return Err("expected a single buffer value".into()) };
        let name = loop {
            let index = next;
            next += 1;
            let name = format!("{PREFIX}{index}");
            if !reserved.contains(&index) && !FIELDS.iter().any(|tag| tagged(&b.vars, tag, &name).is_some()) {
                break name;
            }
            b.step()?;
        };
        formula.replace_range(start..end, &name);
        slots.push((name, value.clone()));
        let Some(more) = taking(&formula) else { break };
        at = more;
    }
    // A later GET can fail. Do not expose any temporary until all have succeeded.
    for (name, value) in &mut slots {
        b.vars.values.insert(name.clone(), std::mem::take(value));
    }
    let result = read(b, &formula);
    for (name, _) in slots {
        b.vars.values.remove(&name);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn library_globals_use_the_matching_view_in_the_master_and_keep_settings_independent() {
        let mut defaults = source::Scripts::default();
        defaults.scalar("span", "length", 250.).unwrap();
        defaults.scalar("visible", "yesno", 0.).unwrap();
        defaults.constants.insert("string:caption".into(), "default".into());
        let loaded = Loaded::default();
        loaded.macros.borrow_mut().insert(("display".into(), String::new(), String::new()), (0, std::rc::Rc::new(defaults)));
        let object = Part { guid: "display".into(), revision: "edition".into(), ..Part::default() };
        let mut catalog = Catalog { entries: vec![Entry { part: Some(object), ..Entry::default() }], ..Catalog::default() };
        for (role, width, revision) in [("3DSC", 0.75f64, "edition"), ("2DSC", 0.5, "")] {
            let start: usize = 16 + 72 * 3;
            let mut table = vec![0; start];
            table[0] = 3;
            let (records, _) = table[16..].as_chunks_mut::<72>();
            for (record, (tag, name)) in records.iter_mut().zip([(2, "span"), (13, "visible"), (12, "caption")]) {
                record[0] = tag;
                record[24..24 + name.len()].copy_from_slice(name.as_bytes());
            }
            table[32..40].copy_from_slice(&width.to_le_bytes());
            table[104] = 1;
            table[216..220].copy_from_slice(&(start as u32).to_le_bytes());
            table[220] = 4;
            table.extend([b'X', 0, 0, 0]);
            let options = crate::placed::ModelOptions::read(revision, &table).unwrap();
            catalog.model_options.entry(role).or_default().insert("display".into(), options);
        }
        let mut source = source::Scripts::default();
        source.by_role.insert(
            "1DSC".into(),
            "if glob_preview_mode = 1 then\nwidth_used = 8\nelse\n\
            ok = libraryglobal('Display', 'Span', width_used)\nendif"
                .into(),
        );
        let mut issues = Vec::new();
        let caller = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        for (role, width) in [("3DSC", 0.75), ("2DSC", 0.5)] {
            let mut b = Builder::new();
            ctx.run(&mut b, &caller, &source, role, Frame::default()).unwrap();
            assert_eq!(number(&expr::rhs(&b, "width_used").unwrap()), Ok(width));
            assert!(matches!(ctx.view_option(role, "Display", "visible"), Some((Binding::Number(v), ViewSource::Active)) if v == "1"));
            assert!(matches!(ctx.view_option(role, "Display", "caption"), Some((Binding::Text(v), ViewSource::Active)) if v == "X"));
        }
        for role in ["UISC", "VLSC"] {
            assert!(matches!(ctx.view_option(role, "Display", "span"), Some((Binding::Number(v), ViewSource::Library)) if v == "0.25"));
        }
        ctx.dialog = true;
        assert!(matches!(ctx.view_option("3DSC", "Display", "caption"), Some((Binding::Text(v), ViewSource::Library)) if v == "default"));
        catalog.entries[0].part.as_mut().unwrap().revision = "other".into();
        let ctx = Context::new(&catalog, &loaded, &mut issues);
        assert!(matches!(ctx.view_option("3DSC", "Display", "visible"), Some((Binding::Number(v), ViewSource::Library)) if v == "0"));
    }

    #[test]
    fn marker_requests_follow_the_main_opening_and_do_not_create_instance_inputs() {
        let catalog = Catalog::default();
        let loaded = Loaded::default();
        let mut scripts = source::Scripts::default();
        let body = "ok = REQUEST('Window_Door_Show_Dim', '', local_flag)\n\
                    win = REQUEST('window_show_dim', '', window_flag)\n\
                    door = REQUEST('door_show_dim', '', door_flag)";
        for role in ["2DSC", "3DSC", "VLSC"] {
            scripts.by_role.insert(role.into(), body.into());
        }
        for signature in ["DSYM", "WSYM", "GSYM"] {
            let part = Part { signature: signature.into(), ..Part::default() };
            let entry = Entry { path: "Fixture.gsm".into(), part: Some(part), ..Entry::default() };
            for role in ["2DSC", "3DSC", "VLSC"] {
                let mut issues = Vec::new();
                let mut b = Builder::new();
                b.bind_view_settings = [true; 2];
                let mut ctx = Context::for_part(&catalog, &loaded, &mut issues, &entry, &scripts, &b);
                ctx.run(&mut b, &entry, &scripts, role, Frame::default()).unwrap();
                let value = |name| expr::rhs(&b, name).unwrap();
                if role == "VLSC" {
                    assert_eq!((number(&value("ok")), number(&value("local_flag"))), (Ok(0.), Ok(0.)));
                    assert_eq!(b.asks_view_settings, [false; 2]);
                    continue;
                }
                assert_eq!(b.asks_view_settings, [role == "3DSC", role == "2DSC"]);
                assert_eq!(number(&value("ok")), Ok(1.));
                let bindings = b.data["view_bindings"].as_object().unwrap();
                assert_eq!(bindings.len(), 2);
                assert_eq!(value("local_flag"), value(if signature == "DSYM" { "door_flag" } else { "window_flag" }));
                for (name, markers) in [("door_flag", "door"), ("window_flag", "window")] {
                    assert_eq!(bindings[&value(name)], json!({"markers":markers,"plan":role == "2DSC"}));
                }
            }
        }
    }

    #[test]
    fn library_globals_become_distinct_plan_and_model_guards_only_when_read() {
        let mut defaults = source::Scripts::default();
        defaults.scalar("draw", "yesno", 1.).unwrap();
        defaults.scalar("extra", "yesno", 0.).unwrap();
        let loaded = Loaded::default();
        loaded.macros.borrow_mut().insert(("display".into(), String::new(), String::new()), (0, std::rc::Rc::new(defaults)));
        let object = Part { guid: "screen".into(), ..Part::default() };
        let mut catalog = Catalog { entries: vec![Entry { part: Some(object), ..Entry::default() }], ..Catalog::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert(
            "1DSC".into(),
            "ok = libraryglobal('Display', 'Draw', show_it)\n\
            ok = libraryglobal('Display', 'Extra', unused)"
                .into(),
        );
        for (role, body) in [("3DSC", "block 1,1,1"), ("2DSC", "line2 0,0,1,1")] {
            let options = crate::placed::ModelOptions {
                revision: String::new(),
                fields: BTreeMap::from([("draw".into(), ("yesno", 0.)), ("extra".into(), ("yesno", 1.))]),
                text: BTreeMap::new(),
            };
            catalog.model_options.entry(role).or_default().insert("screen".into(), options);
            scripts.by_role.insert(role.into(), format!("if show_it then\n{body}\nendif"));
        }
        let mut issues = Vec::new();
        let caller = Entry { path: "Panel.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        let mut b = Builder::new();
        b.data["name"] = json!("Panel");
        b.bind_view_settings = [true; 2];
        for role in ["3DSC", "2DSC"] {
            ctx.run(&mut b, &caller, &scripts, role, Frame::default()).unwrap();
        }
        let mut definition = b.finish().unwrap();
        let usage = geometry_inputs(&mut definition, "0");
        assert_eq!(usage["plan"], json!([]));
        assert_eq!(usage["model"], json!([]));
        assert_eq!(usage["unlinked"], 0);
        let bindings = definition["view_bindings"].as_object().unwrap();
        assert_eq!(bindings.len(), 2);
        for (name, value) in bindings {
            assert_eq!(value["field"], "draw");
            let list = if value["plan"] == true { "symbols" } else { "forms" };
            assert!(definition[list][0]["visible"].as_str().unwrap().contains(name), "{definition}");
        }
    }

    #[test]
    fn library_globals_in_other_views_bind_only_matching_scalars_and_keep_loaded_defaults() {
        use openarchistudio_oas::model_options::{Field, Library};
        let mut defaults = source::Scripts::default();
        defaults.scalar("draw", "yesno", 1.).unwrap();
        defaults.scalar("label", "yesno", 1.).unwrap();
        defaults.scalar("trim", "yesno", 1.).unwrap();
        let loaded = Loaded::default();
        loaded.macros.borrow_mut().insert(("display".into(), String::new(), String::new()), (0, std::rc::Rc::new(defaults)));
        let object = Part { guid: "screen".into(), revision: "v2".into(), ..Part::default() };
        let mut catalog = Catalog { entries: vec![Entry { part: Some(object), ..Entry::default() }], ..Catalog::default() };
        let mut panel = Library {
            guid: "another".into(),
            revision: "v2".into(),
            fields: vec![
                Field { name: "Draw".into(), kind: "yesno".into(), values: vec![json!(false)], ..Field::default() },
                Field { name: "Label".into(), kind: "integer".into(), values: vec![json!(0)], ..Field::default() },
                Field { name: "Trim".into(), kind: "yesno".into(), rows: 1, values: vec![json!(false)], ..Field::default() },
            ],
            ..Library::default()
        };
        let part = catalog.entries[0].part.as_ref().unwrap();
        catalog.model_fields.include(&panel);
        assert!(!catalog.model_fields.contains(part, "draw", "yesno"));
        panel.guid = "Screen".into();
        catalog.model_fields.include(&panel);
        assert!(!catalog.model_fields.contains(&Part { guid: "screen".into(), revision: "v1".into(), ..Part::default() }, "draw", "yesno"));
        let mut issues = Vec::new();
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        for (role, key) in [("2DSC", "trim"), ("3DSC", "label"), ("VLSC", "draw"), ("UISC", "draw")] {
            assert!(matches!(ctx.view_option(role, "Display", key), Some((Binding::Number(v), ViewSource::Library)) if v == "1"));
        }
        let caller = Entry { path: "Frame.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), "ok = libraryglobal('Display', 'Draw', show_it)".into());
        let mut b = Builder::new();
        b.data["name"] = json!("Frame");
        b.bind_view_settings = [true; 2];
        for (role, body) in [("3DSC", "block 1,1,1"), ("2DSC", "line2 0,0,1,1")] {
            assert!(matches!(ctx.view_option(role, "Display", "Draw"), Some((Binding::Number(v), ViewSource::OtherView)) if v == "1"));
            scripts.by_role.insert(role.into(), format!("if show_it then\n{body}\nendif"));
            ctx.run(&mut b, &caller, &scripts, role, Frame::default()).unwrap();
        }
        assert!(b.asks_view_settings.contains(&true));
        let mut def = b.finish().unwrap();
        let _ = geometry_inputs(&mut def, "0");
        let bindings = def["view_bindings"].as_object().unwrap();
        assert_eq!(bindings.len(), 2);
        for (name, binding) in bindings {
            assert_eq!(binding["library"], "screen");
            assert_eq!(binding["field"], "draw");
            let list = if binding["plan"] == true { "symbols" } else { "forms" };
            assert!(def[list][0]["visible"].as_str().unwrap().contains(name));
            let field = def["parameters"].as_array().unwrap().iter().find(|f| f["name"].as_str() == Some(name.as_str())).unwrap();
            assert_eq!(field["formula"], "1");
        }
    }

    #[test]
    fn library_globals_in_other_views_do_not_turn_working_views_into_dialog_previews() {
        use openarchistudio_oas::model_options::{Field, Library};
        let mut defaults = source::Scripts::default();
        defaults.scalar("extent", "length", 250.).unwrap();
        let loaded = Loaded::default();
        loaded.macros.borrow_mut().insert(("display".into(), String::new(), String::new()), (0, std::rc::Rc::new(defaults)));
        let object = Part { guid: "screen".into(), ..Part::default() };
        let mut catalog = Catalog { entries: vec![Entry { part: Some(object), ..Entry::default() }], ..Catalog::default() };
        catalog.model_fields.include(&Library {
            guid: "screen".into(),
            fields: vec![Field { name: "Extent".into(), kind: "length".into(), values: vec![json!(900)], ..Field::default() }],
            ..Library::default()
        });
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert(
            "1DSC".into(),
            "if glob_preview_mode = 1 then\ndepth_used = 8\nelse\nok = libraryglobal('Display', 'Extent', depth_used)\nendif".into(),
        );
        let caller = Entry { path: "Frame.gsm".into(), part: Some(Part::default()), ..Entry::default() };
        for role in ["2DSC", "3DSC"] {
            for dialog in [false, true] {
                let mut issues = Vec::new();
                let mut ctx = Context::new(&catalog, &loaded, &mut issues);
                let mut b = Builder::new();
                ctx.dialog = dialog;
                ctx.run(&mut b, &caller, &scripts, role, Frame::default()).unwrap();
                assert_eq!(number(&expr::rhs(&b, "depth_used").unwrap()), Ok(if dialog { 8. } else { 0.25 }));
                assert_eq!(b.asks_view_settings[usize::from(role == "2DSC")], !dialog);
                assert_eq!(ctx.model_option_used[usize::from(role == "2DSC")], !dialog);
            }
        }
    }

    #[test]
    fn library_globals_unloaded_panel_keeps_the_output_when_its_table_is_absent() {
        use openarchistudio_oas::model_options::{Field, Library};
        let mut catalog = Catalog::default();
        let mut panel = Library {
            name: "Shading".into(),
            guid: "brise".into(),
            fields: vec![Field { name: "Gap".into(), kind: "length".into(), values: vec![json!(125)], ..Default::default() }],
            ..Default::default()
        };
        catalog.model_fields.include(&panel);
        let model = crate::placed::ModelOptions {
            revision: String::new(),
            fields: BTreeMap::from([("gap".into(), ("length", 125.))]),
            text: BTreeMap::new(),
        };
        catalog.model_options.entry("3DSC").or_default().insert("brise".into(), model);
        let loaded = Loaded::default();
        let caller = Entry { path: "Shield.gsm".into(), part: Some(Part::default()), ..Default::default() };
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("1DSC".into(), "span = 0.4\nok = libraryglobal('shading', 'Gap', span)".into());
        let mut issues = Vec::new();
        let mut ctx = Context::new(&catalog, &loaded, &mut issues);
        for (role, expected, success) in [("2DSC", 0.4, 0.), ("3DSC", 0.125, 1.)] {
            let mut b = Builder::new();
            ctx.run(&mut b, &caller, &scripts, role, Frame::default()).unwrap();
            assert_eq!(number(&expr::rhs(&b, "span").unwrap()), Ok(expected));
            assert_eq!(number(&expr::rhs(&b, "ok").unwrap()), Ok(success));
            assert_eq!(b.asks_view_settings, [role == "3DSC", role == "2DSC"]);
            let mut live = Builder::new();
            live.bind_view_settings = [true; 2];
            ctx.run(&mut live, &caller, &scripts, role, Frame::default()).unwrap();
            let flag = expr::rhs(&live, "ok").unwrap();
            let binding = &live.data["view_bindings"][&flag];
            assert_eq!(binding["availability"], true);
            assert_eq!(binding["plan"], role == "2DSC");
            assert_eq!(binding["library"], "brise");
            assert_eq!(live.data["view_bindings"].as_object().unwrap().len(), 2);
        }
        assert!(ctx.view_option("VLSC", "shading", "gap").is_none());
        panel.guid = "unrelated".into();
        catalog.model_fields.include(&panel);
        assert!(catalog.model_fields.saved("Shading", "gap").is_none());
    }

    #[test]
    fn placement_worker_slots_keep_buffer_operands_apart_from_script_names_on_every_path() {
        assert_eq!(taking("λget(1) + my.use(2)"), None);
        assert_eq!(taking("USE (1) + Get(2)"), Some((0, 7)));
        assert_eq!(taking("Get(USE(1))"), Some((0, 11)));
        let (mut b, mut buffer) = (Builder::new(), queue::Buffer::default());
        b.vars.insert("value_taken_0".into(), "17".into());
        b.vars.insert("string:value_taken_1".into(), "script".into());
        b.vars.insert("surface:value_taken_2".into(), "Input_Paint".into());
        let before = b.vars.values.clone();
        buffer.put(&mut b, vec!["3".into()]).unwrap();
        for _ in 0..2 {
            b.vars.open_branch();
            let read = taken(&mut b, "use(1) + VALUE_TAKEN_0 + value_taken_3", &mut buffer, |b, s| expr::expr(b, s)).unwrap();
            assert_eq!(number(&read).unwrap(), 20.);
            assert!(matches!(taken(&mut b, "use(1)", &mut buffer, Binding::read).unwrap(), Binding::Number(s) if s == "3"));
            assert!(b.vars.finish_branch().unwrap().is_empty());
            assert_eq!(b.vars.values, before);
        }
    }

    #[test]
    fn placement_worker_slots_discard_temporaries_on_a_failed_later_operand_or_read() {
        let (mut b, mut buffer) = (Builder::new(), queue::Buffer::default());
        let before = b.vars.values.clone();
        buffer.put(&mut b, vec!["5".into()]).unwrap();
        let failed = taken(&mut b, "use(1) + get(2)", &mut buffer, Binding::read);
        assert!(matches!(failed, Err(problem) if problem == "invalid parameter buffer count"));
        assert_eq!(b.vars.values, before);
        assert!(taken(&mut b, "use(1) +", &mut buffer, Binding::read).is_err());
        assert_eq!(b.vars.values, before);
    }

    #[test]
    fn stored_drawing_35_keeps_the_script_scale_and_requires_current_attributes() {
        use crate::drawing::{read, tests::circular_section};
        let entry = Entry { path: "Insignia.gsm".into(), ..Entry::default() };
        let catalog = Catalog::default();
        for (command, expected) in [("fragment2 1,1", 2), ("fragment2 all,1", 2), ("fragment2 2,1", 0), ("fragment2 1,0", 0)] {
            let (mut issues, loaded) = (Vec::new(), Loaded::default());
            let mut context = Context::new(&catalog, &loaded, &mut issues);
            context.drawings.insert(entry.path.clone(), std::rc::Rc::new(read(&circular_section()).unwrap()));
            let mut b = Builder::new();
            b.input("Width", "length", json!(1000)).unwrap();
            b.vars.insert("a".into(), "(Width / 1000)".into());
            let mut scripts = source::Scripts::default();
            scripts.by_role.insert("2DSC".into(), format!("mul2 a, 2\n{command}\ndel 1"));
            context.run(&mut b, &entry, &scripts, "2DSC", Frame::default()).unwrap();
            let marks = b.data["symbols"].as_array().unwrap();
            assert_eq!(marks.len(), expected, "{command}: {issues:?}");
            for mark in marks {
                assert!(mark["line"][0][0].as_str().unwrap().contains("Width"));
            }
            assert_eq!(issues.iter().any(|issue| issue.contains("stored attributes")), command.ends_with(",0"));
        }
    }

    #[test]
    fn a_fragment_of_the_stored_drawing_stands_in_the_axes_and_under_its_condition() {
        use crate::drawing::{read, tests::section};
        let entry = Entry { path: "Seat.gsm".into(), ..Entry::default() };
        let catalog = Catalog::default();
        let data = section(2, &[(3, 1, &[0., 0., 1., 0.]), (3, 1, &[1., 0., 1., 1.]), (4, 2, &[1., 2., 3., 0., 1., 0., 0.])]);
        let run = |script: &str| {
            let (mut issues, loaded) = (Vec::new(), Loaded::default());
            let mut context = Context::new(&catalog, &loaded, &mut issues);
            context.drawings.insert(entry.path.clone(), std::rc::Rc::new(read(&data).unwrap()));
            let mut b = Builder::new();
            b.input("Width", "length", json!(1000)).unwrap();
            b.vars.insert("a".into(), "(Width / 1000)".into());
            let mut scripts = source::Scripts::default();
            scripts.by_role.insert("2DSC".into(), script.into());
            context.run(&mut b, &entry, &scripts, "2DSC", Frame::default()).map(|_| b.data["symbols"].as_array().unwrap().clone())
        };
        let drawn = run("fragment2 1, 1\nadd2 1, 0\nfragment2 all, 1").unwrap();
        assert_eq!(drawn[0], json!({"line":[["0","0"],["1000","0"],["1000","1000"]]}));
        assert_eq!(drawn[1]["line"][0], json!(["1000", "0"]));
        assert_eq!(drawn[2]["arc"], json!({"centre":["(1000)+(1000)","2000"],"radius":"3000","from":"0","to":"360"}));
        assert_eq!(drawn.len(), 3);
        // The size chooses the fragment.
        let drawn = run("n = 1\nif a > 2 then n = 2\nfragment2 n, 1").unwrap();
        assert_eq!(drawn.len(), 2);
        assert!(drawn.iter().all(|mark| mark["visible"].as_str().unwrap().contains("Width")));
        assert!(run("fragment2 3, 1").unwrap().is_empty());
    }

    #[test]
    fn a_stored_body_stands_in_the_axes_and_under_the_condition_it_is_placed_in() {
        let entry = Entry { path: "Seat.gsm".into(), ..Entry::default() };
        let catalog = Catalog::default();
        let corner = |x: f64| crate::solid::Body { triangles: vec![[[x, 0., 0.], [0., x, 0.], [0., 0., x]]], closed: true };
        let run = |script: &str| {
            let mut issues = Vec::new();
            let loaded = Loaded::default();
            let mut context = Context::new(&catalog, &loaded, &mut issues);
            context.bodies.insert(entry.path.clone(), std::rc::Rc::new(vec![corner(10.), corner(20.)]));
            let mut b = Builder::new();
            b.input("Width", "length", json!(1000)).unwrap();
            b.vars.insert("a".into(), "(Width / 1000)".into());
            let mut scripts = source::Scripts::default();
            scripts.by_role.insert("3DSC".into(), script.into());
            context.run(&mut b, &entry, &scripts, "3DSC", Frame::default()).map(|_| b.data["forms"].take())
        };
        let forms = run("binary 0\nif a > 2 then\naddx 1\nmulx a / 2\nbinary 1, 1, 2\ndel 2\nendif").unwrap();
        let forms = forms.as_array().unwrap();
        assert_eq!(forms.iter().map(|f| f["mesh"][0][0][0].as_f64().unwrap()).collect::<Vec<_>>(), [10., 20., 20.]);
        assert!(forms[0].get("transforms").is_none() && forms[0].get("visible").is_none());
        assert!(forms[2]["visible"].as_str().unwrap().contains("Width"));
        let steps = forms[2]["transforms"].as_array().unwrap();
        // It moves first, then stretches about the origin it moved to.
        let scale = &steps[0]["scale"];
        assert!(scale["by"].as_str().unwrap().contains("Width") && scale["origin"] == json!(["1000", "0", "0"]));
        assert_eq!(steps[1..], [json!({"move":["1000", "0", "0"]})]);
        for (bad, why) in [
            ("binary 0, 1, 3", "missing stored body"),
            ("binary 0, 1, a", "dynamic body index"),
            ("binary 0, 2", "unsupported stored body"),
        ] {
            assert!(run(bad).unwrap_err().ends_with(why), "{bad}");
        }
    }
}
