//! Bounded control flow. Static labels belong to one script section.
use super::*;
use expr::{expr, key};
use faces::Faces;
use queue::Buffer;
mod counted;
pub(super) use counted::{Header, local, local_name};
mod prune;

pub(super) type Lines = [(usize, String)];
type Stack = Vec<Frame>;
type Pop<'a> = (String, &'a Stack, usize);
/// Coordinates that differ by input: the test each stack holds under. The
/// tests exclude each other and cover every input. Empty for a single stack.
type Paths = Vec<(String, Stack)>;

/// What the inputs that came to the end of a block do next.
#[derive(Clone, Copy, PartialEq)]
enum Next {
    Run,
    End,
    Return,
}

/// How a block was left, and the inputs a branch inside had already taken to
/// the end of the script or back out of the subroutine.
pub(super) struct Exit {
    next: Next,
    dead: Option<String>,
    back: Option<String>,
}

impl Exit {
    /// Whether every input goes on after it.
    pub(super) fn runs(&self) -> bool {
        self.next == Next::Run && self.dead.is_none() && self.back.is_none()
    }

    /// The arm that runs under `test`, as its enclosing block sees it: the
    /// inputs that ended, and those that returned.
    fn under(&self, shared: &Shared, test: &str) -> Result<[Option<String>; 2]> {
        let part = |own: &Option<String>, all: Next, other: &Option<String>| -> Result<Option<String>> {
            match (own, other) {
                (_, None) if self.next == all => Ok(Some(test.to_owned())),
                (_, Some(other)) if self.next == all => guard(shared, &Some(test.to_owned()), &negated(other)),
                (Some(own), _) => guard(shared, &Some(test.to_owned()), own),
                (None, _) => Ok(None),
            }
        };
        Ok([part(&self.dead, Next::End, &self.back)?, part(&self.back, Next::Return, &self.dead)?])
    }
}

/// A group that has begun, and what stands aside until it ends.
struct Open {
    first_form: usize,
    name: String,
    offsets: Stack,
    paths: Paths,
    cuts: Vec<Cut>,
    inherited: usize,
    forms: Value,
}

/// What a script has when some inputs leave it early.
#[derive(PartialEq)]
pub(super) struct State {
    first_form: usize,
    vars: BTreeMap<String, String>,
    stacks: (Stack, Paths),
    cuts: Vec<Cut>,
    buffer: Buffer,
    faces: Faces,
    polygons: polyops::Channel,
    surface: String,
}

/// Labels and the block boundaries actually reached in one immutable
/// program. A block can be visited in loops, replayed under several
/// guards and executed again for another placement.
#[derive(Default)]
struct Locations {
    targets: BTreeMap<String, usize>,
    loops: BTreeMap<String, counted::Header>,
    bounds: std::cell::RefCell<BTreeMap<usize, (usize, Bounds)>>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Bounds {
    close: usize,
    alternative: Option<usize>,
    jumps: bool,
}

impl Locations {
    fn bounds(&self, source: &Lines, head: &(usize, String), rest: &Lines, name: &str) -> Result<Bounds> {
        // Several statements can share a source line. A rewrite for GOTO
        // can also keep its line number while changing the body. Cache
        // only an exact subslice of the original program.
        let original = |at: usize| {
            source.get(at).is_some_and(|line| std::ptr::eq(line, head))
                && source.get(at + 1).zip(rest.first()).is_some_and(|(a, b)| std::ptr::eq(a, b))
        };
        if let Some(&(at, found)) = self.bounds.borrow().get(&head.0)
            && original(at)
            && found.close < rest.len()
        {
            return Ok(found);
        }
        let (close, alternative) = end(rest, name)?;
        let jumps = rest[..close].iter().any(|(_, s)| token(s).eq_ignore_ascii_case("goto"));
        let found = Bounds { close, alternative, jumps };
        if self.bounds.borrow().len() < 4096 {
            let at = source.partition_point(|(n, _)| *n < head.0);
            if original(at) {
                self.bounds.borrow_mut().insert(head.0, (at, found));
            }
        }
        Ok(found)
    }
}

/// A script taken apart, as every run of it reads it.
pub(in crate::convert) struct Program {
    lines: std::sync::Arc<Lines>,
    labels: std::rc::Rc<Locations>,
    counters: std::rc::Rc<BTreeSet<String>>,
    plan_locals: std::cell::OnceCell<std::rc::Rc<BTreeSet<String>>>,
    counted: bool,
}

// A local updated as x = x + step can be read on the first iteration,
// before any assignment. GDL gives it integer zero. Do not infer this for
// a missing attribute of the host, a parameter, a field or an array cell.
fn counter(code: &str) -> Option<String> {
    let (name, value) = code.split_once('=')?;
    let name = name.trim();
    if words(name).next()? != name {
        return None;
    }
    let value = value.trim_start();
    if !value.get(..name.len())?.eq_ignore_ascii_case(name) || !value[name.len()..].trim_start().starts_with(['+', '-']) {
        return None;
    }
    let name = name.to_lowercase();
    (!["ac_", "glob_", "roof_", "slab_", "shell_", "wall_", "wido_", "symb_"].iter().any(|prefix| name.starts_with(prefix))).then_some(name)
}

impl Program {
    /// A plan can read a local in one arm and assign it only in another.
    /// GDL starts such a variable at zero. Require a direct assignment in
    /// this script and a simple name, excluding host and dimension names.
    /// Parameter names and failed joins are still checked by never_set.
    fn plan_locals(&self) -> &std::rc::Rc<BTreeSet<String>> {
        self.plan_locals.get_or_init(|| {
            let mut initial = self.counters.clone();
            for (_, code) in self.lines.iter() {
                let Some((name, _)) = code.split_once('=') else { continue };
                let name = name.trim();
                if expr::identifier(name) && !name.contains('_') {
                    let name = name.to_ascii_lowercase();
                    if !matches!(name.as_str(), "a" | "b" | "zzyzx") {
                        std::rc::Rc::make_mut(&mut initial).insert(name);
                    }
                }
            }
            initial
        })
    }

    pub(super) fn read(source: &str) -> Result<Self> {
        let lines: std::sync::Arc<Lines> = lines(source)?.into();
        let mut labels = BTreeMap::new();
        for (i, (_, code)) in lines.iter().enumerate() {
            if let Some(name) = code.strip_prefix('\0')
                && labels.insert(name.to_owned(), i + 1).is_some()
            {
                return Err("duplicate script label".into());
            }
        }
        // Keep invalid headers on the ordinary reached-statement error path.
        let loops = lines
            .iter()
            .filter(|(_, s)| token(s).eq_ignore_ascii_case("for"))
            .take(4096)
            .filter_map(|(_, code)| Some((code.clone(), counted::Header::parse(code).ok()?)))
            .collect();
        let counters = lines.iter().filter_map(|(_, code)| counter(code)).collect::<BTreeSet<_>>();
        Ok(Self {
            lines,
            labels: std::rc::Rc::new(Locations { targets: labels, loops, ..Default::default() }),
            counters: counters.into(),
            plan_locals: Default::default(),
            counted: words(source).any(|word| word.eq_ignore_ascii_case("ntr")),
        })
    }
}

/// The macros a part calls and their scripts taken apart, kept from one attempt at it to the next.
#[derive(Default)]
pub(in crate::convert) struct Loaded {
    pub(in crate::convert) workers: Option<std::sync::Arc<crate::placed::Workers>>,
    pub(super) reviews: std::cell::RefCell<Reviews>,
    variants: bool,
    pub(super) macros: std::cell::RefCell<BTreeMap<MacroKey, LoadedMacro>>,
    pub(super) bytes: std::cell::Cell<usize>,
    programs: std::cell::RefCell<BTreeMap<(String, String), std::rc::Rc<Program>>>,
    /// Every name its scripts and their macros say.
    pub(in crate::convert) words: std::cell::RefCell<std::collections::BTreeSet<String>>,
    /// What its parameter script comes to the part's own values of.
    pub(super) settled: std::cell::RefCell<Option<std::collections::BTreeSet<String>>>,
}

/// Repeating the same limit on an already clamped value is idempotent.
/// Preserve the original comparison exactly, including its tolerance.
fn repeated_clamp(shared: &Shared, test: &str, bound: &str, value: &str) -> bool {
    let Some((current, op, limit)) = algebra::sides(test) else { return false };
    if current != value || limit != bound || !matches!(op, "<" | ">" | "<=" | ">=") {
        return false;
    }
    let inner = shared.formula(value);
    let Some(body) = inner.as_deref().unwrap_or(value).strip_prefix("if(").and_then(|s| s.strip_suffix(')')) else { return false };
    let Ok(args) = arguments(body) else { return false };
    let [condition, then, other] = args.as_slice() else { return false };
    let Some((raw, cmp, to)) = algebra::sides(condition) else { return false };
    *then == bound && raw == *other && cmp == op && to == bound
}

impl Loaded {
    /// Keep only the bounded map keyed by the exact source. In particular
    /// a parameter script's result, the paths visited and their names all
    /// belong to one placement. File-backed macros are read afresh too.
    pub(in crate::convert) fn with_reviews(previous: Option<Reviews>) -> Self {
        Self { variants: previous.is_some(), reviews: previous.unwrap_or_default().into(), ..Self::default() }
    }

    pub(in crate::convert) fn into_reviews(self) -> Option<Reviews> {
        self.variants.then(|| self.reviews.into_inner())
    }

    /// Only consulted for a spare replay after the model kept stopping.
    /// Read the already parsed statements of the part and its called macros
    /// once. A repeated name in the plan is a hint, never a proof of use.
    pub(in crate::convert) fn plan_switches(&self, mut names: BTreeSet<String>) -> BTreeSet<String> {
        let mut hits: BTreeMap<_, u8> = names.iter().filter_map(|s| Some((s.strip_prefix("Input_")?.to_owned(), 0))).collect();
        for ((_, role), program) in self.programs.borrow().iter() {
            if hits.is_empty() {
                break;
            }
            for (_, line) in program.lines.iter() {
                for word in words(&line.to_lowercase()) {
                    if role != "2DSC" {
                        if hits.remove(word).is_some() && hits.is_empty() {
                            return BTreeSet::new();
                        }
                    } else if let Some(count) = hits.get_mut(word) {
                        *count = count.saturating_add(1);
                    }
                }
            }
        }
        names.retain(|name| name.strip_prefix("Input_").and_then(|key| hits.get(key)).is_some_and(|count| *count > 1));
        names
    }

    /// Look for a selector or section size used in a product with a
    /// restored row count. The companion size may be governed by the
    /// same access rule. Neither hint alone can admit an input.
    pub(in crate::convert) fn row_profiles(&self, b: &Builder, restored: &BTreeSet<String>, names: &BTreeMap<String, bool>) -> Vec<String> {
        let counts: BTreeSet<_> = b.data["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["kind"] == "integer")
            .filter_map(|p| p["name"].as_str())
            .filter(|name| restored.contains(*name))
            .filter_map(|name| name.strip_prefix("Input_"))
            .collect();
        if counts.is_empty() || names.is_empty() {
            return Vec::new();
        }
        let mut rank: BTreeMap<String, usize> = BTreeMap::new();
        let mut pairs = BTreeSet::new();
        for ((_, role), program) in self.programs.borrow().iter() {
            if role != "VLSC" {
                continue;
            }
            for (_, line) in program.lines.iter() {
                let product = line.contains('*');
                if product || token(line).eq_ignore_ascii_case("if") {
                    let line = line.to_lowercase();
                    if (product || line.contains("glob_modpar_name")) && words(&line).any(|s| counts.contains(s)) {
                        for key in words(&line).filter(|k| names.get(*k).is_some_and(|size| product || !size)) {
                            *rank.entry(key.to_owned()).or_default() += 1;
                        }
                    }
                }
                if pairs.len() < 128 && line.contains(',') && matches!(op(line).as_ref(), "lock" | "hideparameter") {
                    let line = line.to_lowercase();
                    let mut sizes = words(&line).filter(|s| names.get(*s) == Some(&true));
                    if let (Some(a), Some(b), None) = (sizes.next(), sizes.next(), sizes.next()) {
                        pairs.insert((a.to_owned(), b.to_owned()));
                    }
                }
            }
        }
        let mut secondary = BTreeSet::new();
        for (a, b) in pairs {
            if rank.contains_key(&a) && !rank.contains_key(&b) {
                secondary.insert(b);
            } else if rank.contains_key(&b) && !rank.contains_key(&a) {
                secondary.insert(a);
            }
        }
        let mut found: Vec<_> = rank.keys().chain(&secondary).collect();
        found.sort_by_key(|k| (!names[*k], std::cmp::Reverse(rank.get(*k).copied().unwrap_or_default())));
        found.into_iter().map(|k| format!("Input_{k}")).collect()
    }

    /// A direct sum or difference from the wall datum in a cutting
    /// section is a hint for one replay, never a dependency by itself.
    pub(in crate::convert) fn cut_offset(&self, held: &BTreeSet<String>) -> Option<String> {
        if held.is_empty() || !WALL_REVEAL.iter().any(|&v| self.words.borrow().contains(v)) {
            return None;
        }
        let mut candidate = None;
        for ((_, role), program) in self.programs.borrow().iter() {
            if role != "3DSC" || !program.lines.iter().any(|(_, line)| matches!(&*op(line), "wallhole" | "wallniche")) {
                continue;
            }
            for (_, line) in program.lines.iter() {
                let Some((lhs, rhs)) = line.split_once('=') else { continue };
                let Some((a, b)) = rhs.split_once(['+', '-']) else { continue };
                let datum = |s: &str| WALL_REVEAL.iter().any(|v| v.eq_ignore_ascii_case(s.trim()));
                let offset = if datum(a) {
                    b
                } else if datum(b) {
                    a
                } else {
                    continue;
                }
                .trim();
                if words(lhs).next() != Some(lhs.trim()) || words(offset).next() != Some(offset) {
                    continue;
                }
                let name = format!("Input_{}", offset.to_lowercase());
                if held.contains(&name) {
                    if candidate.as_ref().is_some_and(|earlier| earlier != &name) {
                        return None;
                    }
                    candidate = Some(name);
                }
            }
        }
        candidate
    }

    pub(super) fn program(&self, path: &str, section: &str, source: &str) -> Result<std::rc::Rc<Program>> {
        let key = (path.to_owned(), section.to_owned());
        if let Some(known) = self.programs.borrow().get(&key) {
            return Ok(known.clone());
        }
        let names = || crate::convert::words(source).map(str::to_lowercase);
        let program = if self.variants
            && let Some(facts) = self.reviews.borrow_mut().facts(source)
        {
            let (program, read) = match &mut facts.parsed {
                Some(hit) => hit,
                slot @ None => slot.insert((std::rc::Rc::new(Program::read(source)?), names().collect())),
            };
            self.words.borrow_mut().extend(read.iter().cloned());
            program.clone()
        } else {
            let program = std::rc::Rc::new(Program::read(source)?);
            self.words.borrow_mut().extend(names());
            program
        };
        self.programs.borrow_mut().insert(key, program.clone());
        Ok(program)
    }
}

impl Builder {
    /// Only endpoints of existing host sketches may change. Fold the
    /// recovered length at its source value using the bounded expression
    /// reader. Keep Face symbolic so matching one wall depth cannot pass.
    pub(in crate::convert) fn same_profile_geometry(&self, before: &Self, name: &str, mm: f64) -> bool {
        fn same(a: &Value, b: &Value, check: &Builder, name: &str) -> bool {
            if a == b {
                return true;
            }
            match (a, b) {
                (Value::Array(a), Value::Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y, check, name)),
                (Value::Object(a), Value::Object(b)) => {
                    a.len() == b.len()
                        && a.iter().all(|(key, x)| {
                            b.get(key).is_some_and(|y| {
                                x == y || matches!(key.as_str(), "profile" | "sketch" | "start" | "end") && same(x, y, check, name)
                            })
                        })
                }
                (Value::String(x), Value::String(y)) if words(y).any(|s| s == name) => {
                    let allowed = |s: &str| s == name || matches!(s, "Face" | "max" | "min" | "abs");
                    words(x).chain(words(y)).all(allowed)
                        && expr(check, x).is_ok_and(|v| expr(check, y).is_ok_and(|w| v == w))
                        && check.unset.borrow().is_empty()
                }
                _ => false,
            }
        }
        if ["symbols", "plan_forms", "plan_points"].iter().any(|&key| self.data[key] != before.data[key])
            || before.formulas().iter().any(|key| self.shared.formula(key) != before.shared.formula(key))
        {
            return false;
        }
        let mut check = Self::new();
        check.vars.insert("face".into(), "Face".into());
        check.vars.insert(name.to_lowercase(), mm.to_string());
        let (Some(a), Some(b)) = (before.data["forms"].as_array(), self.data["forms"].as_array()) else { return false };
        a.len() == b.len() && a != b && a.iter().zip(b).all(|(x, y)| x == y || x["cuts"] == "host" && same(x, y, &check, name))
    }
}

fn label(raw: &str) -> Result<String> {
    let name = raw.trim();
    if name.is_empty() || name.len() > 128 {
        return Err("invalid label".into());
    }
    if name.bytes().all(|c| c.is_ascii_digit()) {
        return Ok(name.to_owned());
    }
    string(name)
}

pub(super) fn lines(source: &str) -> Result<Vec<(usize, String)>> {
    let mut result = Vec::new();
    // Where a line that says what its ELSE does has ended.
    let mut short: Vec<usize> = Vec::new();
    let mut code = String::new();
    let mut first = 0;
    for (i, line) in source.replace("\r\n", "\n").split(['\n', '\r']).enumerate() {
        if line.len() > 1 << 16 || line.contains('\0') || result.len() > 1 << 17 {
            return Err("source complexity limit".into());
        }
        let mut quote = None;
        let mut start = 0;
        let mut statements = Vec::new();
        let mut last = line.len();
        for (n, c) in line.char_indices() {
            if quote == Some(c) {
                quote = None
            } else if quote.is_none() {
                if c == '!' {
                    last = n;
                    break;
                }
                if c == ':' {
                    let segment = &line[start..n];
                    if code.is_empty()
                        && let Ok(target) = label(segment)
                    {
                        result.push((i + 1, format!("\0{target}")));
                    } else {
                        statements.push(segment);
                    }
                    start = n + 1;
                }
                if matches!(c, '"' | '\'' | '\u{60}') && !unit_suffix(line, n, c) {
                    quote = Some(c)
                }
            }
        }
        statements.push(&line[start..last]);
        for statement in statements {
            let text = statement.trim();
            if text.is_empty() {
                continue;
            }
            if code.is_empty() {
                first = i + 1
            }
            code.push_str(text);
            if code.len() > 1 << 18 {
                return Err("statement length limit".into());
            }
            if code.ends_with('\\') {
                code.pop();
                code.push(' ');
                continue;
            }
            if code.ends_with(',') {
                continue;
            }
            if op(&code) == "let" {
                code.drain(..4);
            }
            let inline = op(&code) == "else" && code.trim_end().len() > 4;
            if inline {
                result.push((first, "else".to_owned()));
                code = code[4..].trim_start().to_owned();
            }
            let lower = code.to_ascii_lowercase();
            if op(&lower) == "if" {
                // Compact conditional jumps also allow IF condition THEN 100,
                // or GOTO/GOSUB in place of THEN. Ignore quoted keywords.
                let then = word(&lower, "then");
                let jump = word(&lower, "goto").or_else(|| word(&lower, "gosub"));
                if let Some(pos) = then.or(jump) {
                    let start = pos + if then.is_some() { 4 } else { 0 };
                    if !code[start..].trim().is_empty() {
                        result.push((first, format!("{}then", &code[..pos])));
                        let split = word(&lower[start..], "else").map(|offset| start + offset);
                        let yes = code[start..split.unwrap_or(code.len())].trim();
                        result.push((first, inline_statement(yes)?));
                        if let Some(mid) = split {
                            result.push((first, "else".into()));
                            result.push((first, inline_statement(code[mid + 4..].trim())?));
                        }
                        result.push((first, "endif".into()));
                        code.clear();
                        if inline {
                            short.push(result.len());
                        }
                        continue;
                    }
                }
            }
            result.push((first, std::mem::take(&mut code)));
            if inline {
                short.push(result.len());
            }
        }
    }
    // The end of a script ends its last list.
    let code = code.trim_end_matches([',', ' ', '\t']);
    if !code.is_empty() {
        result.push((first, code.to_owned()));
    }
    // One line of ELSE may end its condition without a word. It does so where the conditions don't come out even otherwise.
    if !short.is_empty() && !even(&result) {
        let mut closed = result.clone();
        for at in short.into_iter().rev() {
            if closed.get(at).is_none_or(|(_, code)| op(code) != "endif") {
                let line = closed[at - 1].0;
                closed.insert(at, (line, "endif".into()));
            }
        }
        if even(&closed) {
            return Ok(closed);
        }
    }
    Ok(result)
}

/// Whether each condition and each loop has its end.
fn even(lines: &Lines) -> bool {
    let mut stack = Vec::new();
    for (_, code) in lines {
        match op(code).as_ref() {
            name @ ("if" | "for" | "repeat" | "do") => stack.push(name.to_owned()),
            "while" if opens(code) => stack.push("while".into()),
            "endif" if stack.pop().as_deref() != Some("if") => return false,
            "next" if stack.pop().as_deref() != Some("for") => return false,
            "endwhile" if stack.pop().as_deref() != Some("while") => return false,
            "while" if stack.pop().as_deref() != Some("do") => return false,
            "until" if stack.pop().as_deref() != Some("repeat") => return false,
            _ => {}
        }
    }
    stack.is_empty()
}

fn inline_statement(code: &str) -> Result<String> {
    if code.is_empty() {
        return Err("empty inline branch".into());
    }
    Ok(if label(code).is_ok() { format!("goto {code}") } else { code.to_owned() })
}

/// Whether this ends with a number, which a keyword may follow at once.
fn counted(before: &str) -> bool {
    let rest = before.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.');
    rest.len() < before.len() && !rest.ends_with(|c: char| c.is_alphanumeric() || c == '_')
}

const RETURNS: &str = "returned_parameters";
const EXTRA: &str = "additional_data";

/// A renderer's optional data follows the standard attribute fields, with
/// or without a comma. Keep the payload opaque, including any expressions.
pub(super) fn attribute_fields(source: &str) -> (&str, bool) {
    let lower = source.to_ascii_lowercase();
    let Some(i) = lower.contains(EXTRA).then(|| word(&lower, EXTRA)).flatten() else { return (source, false) };
    let fields = source[..i].trim_end();
    (fields.strip_suffix(',').unwrap_or(fields), true)
}

/// A macro may receive the keyword as text or as part of a name.
/// Only a separate, unquoted word starts the output list.
pub(super) fn call_lists(source: &str) -> (&str, &str) {
    let lower = source.to_ascii_lowercase();
    if lower.contains(RETURNS)
        && let Some(i) = word(&lower, RETURNS)
    {
        (&source[..i], &source[i + RETURNS.len()..])
    } else {
        (source, "")
    }
}

/// UI_TOOLTIP is an inline suffix, not part of the last numeric
/// argument. Like a macro's output list it can follow a quoted string.
pub(super) fn tooltip(source: &str) -> (&str, Option<&str>) {
    const KEY: &str = "ui_tooltip";
    let lower = source.to_ascii_lowercase();
    if lower.contains(KEY)
        && let Some(i) = word(&lower, KEY)
    {
        (source[..i].trim_end(), Some(source[i + KEY.len()..].trim_start()))
    } else {
        (source, None)
    }
}

fn word(lower: &str, keyword: &str) -> Option<usize> {
    let mut quote = None;
    for (i, c) in lower.char_indices() {
        if quote == Some(c) {
            quote = None
        } else if quote.is_none() {
            if matches!(c, '"' | '\'' | '\u{60}') && !unit_suffix(lower, i, c) {
                quote = Some(c)
            } else if lower[i..].starts_with(keyword)
                && (lower[..i].ends_with(|c: char| c.is_whitespace() || c == ')')
                    || matches!(keyword, RETURNS | EXTRA) && (i == 0 || lower[..i].ends_with(','))
                    || keyword == "then" && counted(&lower[..i]))
                && (i + keyword.len() == lower.len() || lower[i + keyword.len()..].starts_with(char::is_whitespace))
            {
                return Some(i);
            }
        }
    }
    None
}

fn token(code: &str) -> &str {
    code.split([' ', '\t', '(', '-', '+']).next().unwrap_or_default()
}

fn op(code: &str) -> std::borrow::Cow<'_, str> {
    let name = token(code);
    if name.bytes().any(|c| c.is_ascii_uppercase()) { name.to_ascii_lowercase().into() } else { name.into() }
}

/// A polygon command acts on local coordinates, not on the active frame.
/// Replay it under every guard, without giving it access to the coordinate
/// stack or parameter buffer. Commit one transition only if both its state
/// and all of its writes (including output arrays) agree on every path.
fn common_polygon_operation(b: &mut Builder, scope: &mut Scope<'_>, name: &str, code: &str) -> Result<bool> {
    let call = if matches!(name, "preparefunction" | "closeaddonscope") {
        None
    } else {
        let Some((key, rhs)) = code.split_once('=') else { return Ok(false) };
        let Some((verb, inner)) = polyops::call(rhs) else { return Ok(false) };
        if !expr::identifier(key.trim()) {
            return Ok(false);
        }
        Some((key, verb, inner))
    };
    if words(code).any(|word| ["ntr", "nsp", "put", "get", "use"].iter().any(|name| word.eq_ignore_ascii_case(name))) {
        return Ok(false);
    }

    let parent = b.guard.clone();
    let mut opened = None;
    let mut common = None;
    for (test, _) in &scope.paths {
        let mut channel = scope.polygons.clone();
        let start = b.steps;
        b.guard = guard(&b.shared, &parent, test)?;
        b.vars.open_branch();
        let result = if let Some((key, verb, inner)) = call {
            expr::target(b, key).and_then(|key| channel.assign(b, key, verb, inner, &mut opened))
        } else {
            arguments(code[name.len()..].trim()).and_then(|args| channel.command(b, name, &args))
        };
        b.guard.clone_from(&parent);
        let changes = b.vars.finish_branch()?;
        result?;
        let next = (channel, changes, b.steps - start);
        if common.as_ref().is_some_and(|first| first != &next) {
            b.choose(test);
            return Err("conditional polygon operation".into());
        }
        common = Some(next);
    }
    let Some((channel, changes, _)) = common else { return Ok(false) };
    scope.polygons = channel;
    b.vars.apply(changes);
    Ok(true)
}

/// Where in `after`, outside anything it opens, the label is that `code` jumps to.
fn forward(after: &Lines, code: &str) -> Option<usize> {
    let target = label(code.get(4..).filter(|_| token(code).eq_ignore_ascii_case("goto"))?).ok()?;
    let mut depth = 0_usize;
    for (i, (_, code)) in after.iter().enumerate() {
        if depth == 0 && code.strip_prefix('\0') == Some(target.as_str()) {
            return Some(i);
        }
        match op(code).as_ref() {
            "if" | "for" | "repeat" | "do" => depth += 1,
            "while" if opens(code) => depth += 1,
            "endif" | "next" | "endwhile" | "while" | "until" => depth = depth.checked_sub(1)?,
            _ => {}
        }
    }
    None
}

/// The lines from a condition or a loop up to a label further down, when anything nested in them jumps there, and where
/// the label is in `rest`. Such a jump comes to the end of these lines as a RETURN does. One jump that ends an arm of
/// this very condition needs no such care.
fn passed(line: usize, code: &str, rest: &Lines, bounds: Bounds) -> Option<(Vec<(usize, String)>, usize)> {
    let (i, alt) = (bounds.close, bounds.alternative);
    let (body, after) = (&rest[..i], &rest[i + 1..]);
    let mut jumps = body.iter().enumerate().filter_map(|(j, (_, code))| Some((j, forward(after, code)?)));
    let (first, at) = jumps.next()?;
    let own = token(code).eq_ignore_ascii_case("if") && (first + 1 == i || alt == Some(first + 1));
    let target = after[at].1.clone();
    let leaves = |code: &str| forward(&after[at..=at], code).is_some();
    if own && !after[..at].iter().any(|(_, code)| leaves(code)) && jumps.next().is_none() {
        return None;
    }
    let mut lines = vec![(line, code.to_owned())];
    for (line, code) in rest[..i + 1 + at].iter() {
        if op(code) == "return" || *code == target {
            return None;
        }
        lines.push((*line, if leaves(code) { "return".to_owned() } else { code.clone() }));
    }
    lines.push((after[at].0, "return".to_owned()));
    Some((lines, i + 1 + at))
}

/// Whether a WHILE begins a loop, not ends one.
fn opens(code: &str) -> bool {
    code.to_ascii_lowercase().strip_suffix("do").is_some_and(|head| head.ends_with(|c: char| c.is_whitespace() || c == ')'))
}

pub(super) fn end(lines: &Lines, block: &str) -> Result<(usize, Option<usize>)> {
    let mut stack = vec![block.to_string()];
    let mut alt = None;
    for (i, (_, s)) in lines.iter().enumerate() {
        match op(s).as_ref() {
            name @ ("if" | "for" | "repeat" | "do") => stack.push(name.to_owned()),
            "while" if opens(s) => stack.push("while".into()),
            "else" if stack.len() == 1 && (block != "if" || alt.replace(i).is_some()) => {
                return Err("unexpected else".into());
            }
            close @ ("endif" | "next" | "endwhile" | "while" | "until") => {
                let expected = match close {
                    "next" => "for",
                    "while" => "do",
                    "until" => "repeat",
                    _ => &close[3..],
                };
                if stack.pop().as_deref() != Some(expected) {
                    return Err("unmatched control statement".into());
                }
                if stack.is_empty() {
                    return Ok((i, alt));
                }
            }
            _ => {}
        }
    }
    Err(format!("unterminated {block}"))
}

/// Recognize a second, side-effect-free, single-statement IF. Its
/// condition can only read an existing scalar with an optional numeric
/// comparison. Do not speculatively consume a buffer, call or assignment.
fn next_cut(b: &Builder, after: &Lines) -> Option<String> {
    let [(_, header), (_, close), (_, end), ..] = after else { return None };
    if op(header) != "if" || !close.eq_ignore_ascii_case("cutend") || !end.eq_ignore_ascii_case("endif") {
        return None;
    }
    let lower = header[2..].to_ascii_lowercase();
    let test = lower.strip_suffix("then")?.trim();
    let name = match test.split_once(['=', '<', '>']) {
        Some((variable, limit)) if limit.trim().parse::<f64>().ok()?.is_finite() => variable.trim(),
        _ => test,
    };
    if !expr::identifier(name) || !b.vars.contains_key(name) {
        return None;
    }
    let value = b.shared.answered(expr(b, test).ok()?);
    (number(&value).is_err() && cases::settled(&b.shared, &b.guard, &value).is_none()).then_some(value)
}

/// CUTEND followed by a second, invariant IF ... THEN CUTEND. Examine
/// only scalar flags and comparisons between scalars or literals. The
/// loop counter, calls, subscripts, buffer reads and assignments are out.
fn repeated_cut(b: &Builder, body: &Lines, counter: &str) -> Option<String> {
    let [(_, first), (_, header), (_, close), (_, end)] = body else { return None };
    if !first.eq_ignore_ascii_case("cutend")
        || op(header) != "if"
        || !close.eq_ignore_ascii_case("cutend")
        || !end.eq_ignore_ascii_case("endif")
        || !expr::identifier(counter)
        || header.len() > 900
    {
        return None;
    }
    let lower = header[2..].to_ascii_lowercase();
    let test = lower.strip_suffix("then")?.trim();
    let scalar = |name: &str| {
        expr::identifier(name)
            && name != counter
            && !matches!(name, "nsp" | "ntr" | "glob_preview_mode")
            && b.vars.contains_key(name)
            && tagged(&b.vars, "string:", name).is_none()
    };
    let operand = |s: &str| scalar(s.trim()) || numeric(s.trim()).is_some();
    if !test.split(" and ").all(|term| match term.split_once('=') {
        Some((a, c)) => operand(a) && operand(c),
        None => scalar(term.trim()),
    }) {
        return None;
    }
    Some(b.shared.answered(expr(b, test).ok()?))
}

/// Two adjacent IFs can populate the same record under complementary
/// flags. Joining after either IF alone would discard fields missing from
/// its other arm. Only fold simple stores, which cannot change the next
/// scalar flag, and prove that exactly one arm runs in the current scope.
fn record_alternative<'a>(b: &Builder, test: &str, yes: &Lines, after: &'a Lines) -> Option<(&'a Lines, &'a Lines)> {
    fn ident(name: &str) -> bool {
        name.starts_with(|c: char| c.is_alphabetic() || c == '_') && name.chars().all(|c| c.is_alphanumeric() || c == '_')
    }
    fn store(code: &str) -> Option<&str> {
        let (key, value) = code.split_once('=')?;
        let (key, value) = (key.trim(), value.trim());
        // No calls, indirect writes, buffer reads or output arguments.
        (key.contains('.')
            && key.split('.').all(ident)
            && !value.is_empty()
            && value.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '.' | '[' | ']')))
        .then_some(key)
    }
    let ((_, header), rest) = after.split_first()?;
    if yes.is_empty() || op(header) != "if" || !rest.get(yes.len())?.1.eq_ignore_ascii_case("endif") {
        return None;
    }
    let condition = header[2..].to_lowercase();
    let name = condition.strip_suffix("then")?.trim();
    if !ident(name) || !b.vars.contains_key(name) {
        return None;
    }
    let no = &rest[..yes.len()];
    for ((_, left), (_, right)) in yes.iter().zip(no) {
        let key = store(left)?;
        if !key.eq_ignore_ascii_case(store(right)?) || key.split_once('.')?.0.to_lowercase() == name {
            return None;
        }
    }
    let next = b.shared.answered(expr(b, name).ok()?);
    if b.vars.get(name) != Some(&next) || number(&next).is_ok() {
        return None;
    }
    let complementary = format!("if({test},not({next}),not(not({next})))");
    (cases::settled(&b.shared, &b.guard, &complementary) == Some(1.)).then_some((no, &rest[yes.len() + 1..]))
}

pub(super) fn guard(shared: &Shared, parent: &Option<String>, cond: &str) -> Result<Option<String>> {
    let test = match parent {
        Some(p) => format!("and({p},{cond})"),
        None => cond.into(),
    };
    shared.keep(test).map(Some)
}

pub(super) fn negated(test: &str) -> String {
    format!("not({test})")
}

/// On a bounded dialog search, assigning the exact final index ends
/// that arm without changing the value of the counter after NEXT.
/// A preceding conditional pass leaves its own guard around the update.
fn continue_search(shared: &Shared, running: &Option<String>, counter: &str, current: f64, stop: f64) -> Option<String> {
    if current.fract() != 0. || stop.fract() != 0. || !(0. ..=64.).contains(&current) || !(current..=64.).contains(&stop) {
        return None;
    }
    let mut value = counter.to_owned();
    for _ in 0..2 {
        let local = shared.formula(&value);
        let expr = local.as_deref().unwrap_or(&value);
        let body = expr.strip_prefix("if(")?.strip_suffix(')')?;
        let args = arguments(body).ok()?;
        let [test, yes, no] = args[..] else {
            return None;
        };
        let at = |s: &str| s.parse::<f64>().ok();
        if running.as_deref() == Some(test) && at(no) == Some(current) {
            if at(yes) == Some(stop) {
                return Some("0".into());
            }
            value = yes.to_owned();
            continue;
        }
        let keep = match (at(yes), at(no)) {
            (Some(a), Some(b)) if a == stop && b == current => false,
            (Some(a), Some(b)) if a == current && b == stop => true,
            _ => return None,
        };
        if !cases::mentions_profile(shared, test) {
            return None;
        }
        return Some(if keep { test.into() } else { negated(test) });
    }
    None
}

fn finite(n: f64) -> Result<f64> {
    if n.is_finite() { Ok(n) } else { Err("non-finite loop bound".into()) }
}

/// Pick a case to try, not a bound on future values. The test on the
/// original expression below is what proves the number of passes. Keep
/// it safe to evaluate outside this arm: no arrays or varying divisors.
fn loop_case(b: &mut Builder, first: f64, last: &str) -> Option<f64> {
    fn sample(b: &Builder, text: &str, left: &mut usize) -> Option<f64> {
        *left = left.checked_sub(1)?;
        if let Some(n) = numeric(text) {
            return Some(n);
        }
        if let Some(inner) = algebra::inner(text) {
            return sample(b, inner, left);
        }
        if let Some((a, op, c)) = algebra::sides(text) {
            if op == "/" && numeric(c)? == 0. {
                return None;
            }
            let (a, c) = (sample(b, a, left)?, sample(b, c, left)?);
            return numeric(&expr::combine(&a.to_string(), op, &c.to_string()).ok()?);
        }
        if let Some((call, parts)) = text.strip_suffix(')').and_then(|s| s.split_once('(')) {
            return match (call, arguments(parts).ok()?.as_slice()) {
                ("rounddown", [x]) => Some(sample(b, x, left)?.floor()),
                ("not", [x]) => Some(f64::from(sample(b, x, left)? == 0.)),
                ("if", [test, yes, no]) => {
                    let on = sample(b, test, left)? != 0.;
                    let (yes, no) = (sample(b, yes, left)?, sample(b, no, left)?);
                    Some(if on { yes } else { no })
                }
                _ => None,
            };
        }
        if let Some(local) = b.shared.formula(text) {
            return sample(b, &local, left);
        }
        let input = b.data["parameters"].as_array()?.iter().find(|p| p["name"] == text && p["kind"] == "integer")?;
        input["value"].as_f64()
    }

    if b.in_pass || first.fract() != 0. || !(0. ..=64.).contains(&first) || b.loop_cases.is_none() {
        return None;
    }
    let stop = sample(b, last, &mut 128)?.floor();
    if !(first..=64.).contains(&stop) {
        return None;
    }
    let cases = b.loop_cases.as_mut()?;
    let test = format!("and(({last})>=({stop}),({last})<({}))", stop + 1.);
    cases.add(test)?;
    Some(stop)
}

/// `guard`, made inside `outer`, without repeating it.
fn relative(outer: &Option<String>, guard: &str) -> String {
    let Some(outer) = outer else { return guard.to_owned() };
    let head = format!("and({outer},");
    let Some(at) = guard.find(&head).filter(|&at| "and(".repeat(at / 4) == guard[..at]) else { return guard.to_owned() };
    let mut depth = 0;
    for (i, c) in guard.char_indices().skip_while(|(i, _)| *i < at + 3) {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if depth == 0 {
            return format!("{}{}{}", &guard[..at], &guard[at + head.len()..i], &guard[i + 1..]);
        }
    }
    guard.to_owned()
}

/// Both tests at once, without repeating one made inside the other.
pub(super) fn both(shared: &Shared, a: &Option<String>, b: &Option<String>) -> Result<Option<String>> {
    let inside = |outer: &Option<String>, test: &String| outer.as_ref() == Some(test) || relative(outer, test) != *test;
    match (a, b) {
        (None, one) | (one, None) => Ok(one.clone()),
        (Some(x), Some(_)) if inside(b, x) => Ok(a.clone()),
        (Some(_), Some(y)) if inside(a, y) => Ok(b.clone()),
        (_, Some(y)) => guard(shared, a, y),
    }
}

fn either(shared: &Shared, a: Option<String>, b: Option<String>) -> Result<Option<String>> {
    match (a, b) {
        (Some(a), Some(b)) => shared.keep(format!("or({a},{b})")).map(Some),
        (a, b) => Ok(a.or(b)),
    }
}

fn literal_values(fields: &str) -> bool {
    fields.split(',').all(|field| field.trim().parse::<f64>().is_ok_and(f64::is_finite))
}

/// A conditional stack still has to support a later DEL at every level.
/// The two guards came from separate arms of the same decision tree,
/// so only one origin and one pair of axes can be active at a time.
fn moved_stack(shared: &Shared, test: &str, a: &[Frame], b: &[Frame], turns: bool) -> Result<Option<Stack>> {
    if a.len() != b.len() {
        return Ok(None);
    }
    let moved: Option<Stack> =
        a.iter().zip(b).map(|(x, y)| x.or_moved(test, y).or_else(|| if turns { x.or_turned(shared, test, y) } else { None })).collect();
    let Some(mut stack) = moved else { return Ok(None) };
    stack.iter_mut().try_for_each(|frame| frame.share(shared))?;
    Ok(Some(stack))
}

/// Combine disjoint offsets before a turn records their origins in
/// its transform. Incompatible rotations and stack depths stay separate.
fn pack_offsets(shared: &Shared, joined: Paths) -> Result<Paths> {
    pack(shared, joined, false)
}

fn pack(shared: &Shared, joined: Paths, turns: bool) -> Result<Paths> {
    let mut packed: Paths = Vec::new();
    let mut pending = joined.into_iter();
    'path: while let Some((test, stack)) = pending.next() {
        for (known, prior) in &mut packed {
            if let Some(moved) = moved_stack(shared, &test, &stack, prior, turns)? {
                *prior = moved;
                *known = shared.keep(format!("or({known},{test})"))?;
                continue 'path;
            }
        }
        if packed.len() >= 8 {
            if turns {
                return Err("conditional coordinate limit".into());
            }
            // Only on overflow, discard proven contradictions. The count
            // solver has its own bounds and unknown paths always survive.
            packed.push((test, stack));
            packed.extend(pending);
            packed.retain(|(guard, _)| cases::settled(shared, &None, guard) != Some(0.));
            if packed.len() <= 8 {
                return Ok(packed);
            }
            return pack(shared, packed, true);
        }
        packed.push((test, stack));
    }
    Ok(packed)
}

/// Paths that came to the same coordinates are one again.
fn collapse(shared: &Shared, paths: Paths) -> Result<(Stack, Paths)> {
    collapse_paths(shared, paths, false)
}

fn collapse_paths(shared: &Shared, paths: Paths, separate: bool) -> Result<(Stack, Paths)> {
    let mut joined: Paths = Vec::new();
    for (test, mut stack) in paths {
        stack.iter_mut().try_for_each(|frame| frame.share(shared))?;
        match joined.iter_mut().find(|(_, other)| *other == stack) {
            Some((known, _)) => *known = shared.keep(format!("or({known},{test})"))?,
            None => joined.push((test, stack)),
        }
    }
    if separate || joined.len() > 8 {
        joined = pack_offsets(shared, joined)?;
    }
    let stack = joined.first().ok_or("coordinate stack")?.1.clone();
    if joined.len() == 1 {
        joined.clear();
    }
    Ok((stack, joined))
}

/// An exact choice (radius zero) or a strict tolerance on one value.
/// Distinct choices of a selector cannot add offsets to the same stack.
struct Band<'a> {
    name: &'a str,
    centre: f64,
    radius: f64,
}

impl<'a> Band<'a> {
    fn read(test: &'a str) -> Option<Self> {
        let (name, centre, radius) = match algebra::sides(test)? {
            (name, "=", level) => (name, numeric(level)?, 0.),
            (left, "<", right) => {
                let magnitude = left.strip_prefix("abs(")?.strip_suffix(')')?;
                let (name, centre) = match algebra::sides(magnitude) {
                    Some((name, "-", level)) => (name, numeric(level)?),
                    None => (magnitude, 0.),
                    _ => return None,
                };
                (name, centre, numeric(right).filter(|r| *r > 0.)?)
            }
            _ => return None,
        };
        if name.is_empty() || !name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            return None;
        }
        Some(Self { name, centre, radius })
    }

    /// Conjunctions need one proof, disjunctions need every arm. Unknown
    /// tests, negations and exhausted work never rule out a path.
    fn excludes(&self, shared: &Shared, guard: &str, left: &mut usize) -> bool {
        if *left == 0 {
            return false;
        }
        *left -= 1;
        if let Some(other) = Band::read(guard) {
            let gap = (self.centre - other.centre).abs();
            let radii = self.radius + other.radius;
            let margin = 1e-8 * self.centre.abs().max(other.centre.abs()).max(radii).max(1.);
            return self.name == other.name && gap.is_finite() && gap > radii + margin;
        }
        if let Some(formula) = shared.formula(guard) {
            return self.excludes(shared, &formula, left);
        }
        let Some((op @ ("and" | "or"), parts)) = guard.strip_suffix(')').and_then(|s| s.split_once('(')) else { return false };
        let Ok(parts) = arguments(parts) else { return false };
        if op == "and" {
            parts.iter().any(|part| self.excludes(shared, part, left))
        } else {
            !parts.is_empty() && parts.iter().all(|part| self.excludes(shared, part, left))
        }
    }
}

/// A row can already have several possible origins. When each arm only
/// translates the same paths, keep their exact guards: popping the new
/// frames must restore the incoming paths, not a split of every guard.
fn row_origins(shared: &Shared, test: &str, yes: &Paths, no: &Paths) -> Result<Option<(Stack, Paths)>> {
    if yes.is_empty() || yes.len() != no.len() || yes == no || yes.iter().zip(no).any(|(a, b)| a.0 != b.0) {
        return Ok(None);
    }
    let mut paths = Vec::with_capacity(yes.len());
    for ((guard, a), (_, b)) in yes.iter().zip(no) {
        let Some(stack) = moved_stack(shared, test, a, b, false)? else { return Ok(None) };
        paths.push((guard.clone(), stack));
    }
    collapse(shared, paths).map(Some)
}

/// One stack where the arms only moved, a path for each otherwise.
fn join_stacks(shared: &Shared, test: &str, yes: (Stack, Paths), no: (Stack, Paths)) -> Result<(Stack, Paths)> {
    // An unrelated conditional must not duplicate every guard of the incoming paths.
    if yes == no {
        return Ok(yes);
    }
    if yes.1.is_empty()
        && no.1.is_empty()
        && let Some(stack) = moved_stack(shared, test, &yes.0, &no.0, false)?
    {
        return Ok((stack, Vec::new()));
    }
    let mut paths = Vec::new();
    let mut separate = false;
    for (test, (stack, inner)) in [(test.to_owned(), yes), (negated(test), no)] {
        if inner.is_empty() {
            paths.push((test, stack));
            continue;
        }
        let band = Band::read(&test);
        for (own, stack) in inner {
            if band.as_ref().is_some_and(|range| range.excludes(shared, &own, &mut 64)) {
                separate = true;
                continue;
            }
            // Test the outer branch first. The inner path can read locals defined only there.
            paths.push((shared.keep(format!("and({test},{own})"))?, stack));
        }
    }
    collapse_paths(shared, paths, separate)
}

pub(super) struct Scope<'a> {
    pub(super) entry: &'a Entry<'a>,
    pub(super) in_master: bool,
    /// A jump can enter a label in the other section without changing the caller's role.
    shared_label: bool,
    pub(super) role: &'a str,
    pub(super) offsets: Stack,
    paths: Paths,
    pub(super) inherited_cuts: usize,
    pub(super) parameters: Vec<String>,
    /// Local arrays written for the next interpretation while reading VALUES.
    outputs: counted::Outputs,
    pub(super) series: Option<array::Series>,
    pub(super) returned: Vec<Binding>,
    pub(super) buffer: Buffer,
    pub(super) faces: Faces,
    pub(super) polygons: polyops::Channel,
    /// Compound forms in the current body begin here. BASE only resets the vertex counters.
    pub(super) first_form: usize,
    groups: BTreeMap<String, Vec<Value>>,
    /// The group being described, which may begin under one condition and end under another.
    open: Option<Open>,
    /// Under what test the master script ended early, and its variables then.
    exits: Vec<(String, BTreeMap<String, String>)>,
    outer: Option<String>,
    /// What each way out of this section returns.
    results: Vec<(String, Vec<Binding>)>,
    /// The guard the running subroutine was entered under, and what the
    /// inputs that left it early had.
    called: Option<String>,
    returns: Vec<(String, State)>,
    labels: std::rc::Rc<Locations>,
    lines: std::sync::Arc<Lines>,
    /// The labels and lines of the master script, whose subroutines the view's own may call.
    shared: (std::rc::Rc<Locations>, std::sync::Arc<Lines>),
    /// The script asks how many axes stand on the stack.
    counted: bool,
}

impl<'a> Scope<'a> {
    pub(super) fn new(entry: &'a Entry<'a>, role: &'a str, origin: Frame) -> Self {
        Self {
            entry,
            role,
            offsets: vec![origin],
            paths: Vec::new(),
            inherited_cuts: 0,
            in_master: false,
            shared_label: false,
            parameters: Vec::new(),
            outputs: Default::default(),
            series: None,
            returned: Vec::new(),
            buffer: Default::default(),
            faces: Faces::default(),
            polygons: Default::default(),
            first_form: 0,
            groups: BTreeMap::new(),
            open: None,
            exits: Vec::new(),
            outer: None,
            results: Vec::new(),
            called: None,
            returns: Vec::new(),
            labels: Default::default(),
            lines: Default::default(),
            shared: Default::default(),
            counted: false,
        }
    }
}

fn group_name(b: &Builder, raw: &str) -> Result<String> {
    let name = string(&expr::rhs(b, raw.trim())?)?;
    if !expr::settled(b, &name) {
        return Err("group the inputs choose".into());
    }
    if name.is_empty() || name.len() > 256 {
        return Err("invalid group name".into());
    }
    Ok(name)
}

/// A call that makes one group of others: its name and what it is given.
pub(super) fn group_call(source: &str) -> Option<(String, &str)> {
    let (op, inner) = source.trim().strip_suffix(')')?.split_once('(')?;
    let op = op.trim().to_ascii_lowercase();
    if op.is_empty() {
        return group_call(inner);
    }
    let name = op.split_once('{').map_or(op.as_str(), |(name, _)| name);
    let known = ["addgroup", "subgroup", "isectgroup", "isectlines", "sweepgroup", "creategroupwithmaterial"].contains(&name);
    known.then(|| (name.to_owned(), inner))
}

impl Scope<'_> {
    /// Each view's script runs after the master, whichever way it ended. A
    /// cut with no CUTEND lasts to the end.
    fn leave(&mut self, b: &mut Builder) -> Result<()> {
        self.faces.finish(b)?;
        if self.open.is_some() {
            return Err("unfinished group".into());
        }
        while b.cuts.len() > self.inherited_cuts
            && let Some(cut) = b.cuts.pop()
        {
            cut.close(b)?;
        }
        if self.in_master
            && b.guard != self.outer
            && let Some(test) = &b.guard
        {
            if self.exits.len() >= 16 {
                return Err("conditional end limit".into());
            }
            self.exits.push((test.clone(), b.vars.values.clone()));
        }
        Ok(())
    }

    /// End the open group, whatever happened inside, and give its solids.
    fn shut(&mut self, b: &mut Builder) -> Result<Value> {
        let mut result = std::mem::take(&mut self.faces).finish(b);
        while let Some(cut) = b.cuts.pop() {
            result = result.and_then(|()| cut.close(b));
        }
        let Some(open) = self.open.take() else { return Err("no group to end".into()) };
        let shapes = std::mem::replace(&mut b.data["forms"], open.forms);
        self.first_form = open.first_form;
        (self.offsets, self.paths) = (open.offsets, open.paths);
        b.cuts = open.cuts;
        self.inherited_cuts = open.inherited;
        result.map(|()| shapes)
    }

    /// Only a literal, section-local GOSUB that defines texture
    /// coordinates can accompany a row without inspecting its counters.
    pub(super) fn maps_row(&self, raw: &str, counter: &str, index: &str) -> bool {
        let Ok(label) = label(raw) else { return false };
        let Some(&start) = self.labels.targets.get(&label) else { return false };
        let Some(lines) = self.lines.get(start..) else { return false };
        let mut depth = 0;
        for (_, code) in lines.iter().take(32) {
            if words(code).any(|s| s.eq_ignore_ascii_case(counter) || s.eq_ignore_ascii_case(index)) {
                return false;
            }
            match op(code).as_ref() {
                "base" | "vert" | "coor" | "body" => {}
                "rotx" | "roty" | "rotz" => depth += 1,
                "del" if code[3..].trim() == "1" && depth > 0 => depth -= 1,
                "return" => return depth == 0 && code.len() == 6,
                _ => return false,
            }
        }
        false
    }

    /// The ordinary IF must skip the whole section. Neither an ELSE
    /// nor a dynamic condition can disappear from the row's aftermath.
    pub(super) fn row_end(&self, b: &Builder, after: &Lines) -> Option<usize> {
        let (head, rest) = after.split_first()?;
        if op(&head.1) != "if" {
            return Some(0);
        }
        let guard = head.1[2..].trim().to_ascii_lowercase();
        let name = guard.strip_suffix("then")?.trim();
        if !expr::identifier(name) || b.vars.get(name)?.as_str() != "0" {
            return None;
        }
        let bounds = self.labels.bounds(&self.lines, head, rest, "if").ok()?;
        (bounds.alternative.is_none() && !bounds.jumps).then_some(2 + bounds.close)
    }

    /// How much this section has set aside for later: groups, ways out and what they return.
    pub(super) fn kept(&self) -> [usize; 6] {
        [self.groups.len(), self.exits.len(), self.results.len(), self.returns.len(), self.returned.len(), usize::from(self.open.is_some())]
    }

    /// Stand where `state` was taken, with its variables.
    pub(super) fn restore(&mut self, b: &mut Builder, state: State) {
        self.first_form = state.first_form;
        b.vars.values = state.vars;
        (self.offsets, self.paths) = state.stacks;
        b.cuts = state.cuts;
        self.buffer = state.buffer;
        self.faces = state.faces;
        self.polygons = state.polygons;
        b.surface = state.surface;
    }

    /// Where the next body would stand and how it would look.
    pub(super) fn place(&self, b: &Builder) -> ((Stack, Paths), Vec<Cut>, Faces, String) {
        ((self.offsets.clone(), self.paths.clone()), b.cuts.clone(), self.faces.clone(), b.surface.clone())
    }

    pub(super) fn state(&self, b: &Builder) -> State {
        State {
            first_form: self.first_form,
            vars: b.vars.values.clone(),
            stacks: (self.offsets.clone(), self.paths.clone()),
            cuts: b.cuts.clone(),
            buffer: self.buffer.clone(),
            faces: self.faces.clone(),
            polygons: self.polygons.clone(),
            surface: b.surface.clone(),
        }
    }

    /// Go on with what `early` left where `test` holds.
    fn rejoin(&mut self, b: &mut Builder, test: &str, early: State) -> Result<()> {
        if self.polygons != early.polygons {
            return Err("conditional state change".into());
        }
        self.faces = early.faces.join(b, test, std::mem::take(&mut self.faces), "conditional state change")?;
        b.surface = b.shared.tint(test, early.surface, std::mem::take(&mut b.surface));
        let now = std::mem::take(&mut b.cuts);
        b.cuts = cut::join(b, usize::MAX, early.cuts, now).ok_or("conditional cutting plane")?;
        let now = (std::mem::take(&mut self.offsets), std::mem::take(&mut self.paths));
        (self.offsets, self.paths) = join_stacks(&b.shared, test, early.stacks, now)?;
        self.buffer = Buffer::join(b, test, early.buffer, std::mem::take(&mut self.buffer))?;
        b.vars.rejoin(&b.shared, test, &early.vars);
        Ok(())
    }

    /// The solids of a group expression and the voids that cut them, apart
    /// from any other use of the same groups.
    fn group(&self, b: &mut Builder, source: &str, depth: u8) -> Result<Vec<Value>> {
        let Some((op, inner)) = group_call(source) else {
            let forms = self.groups.get(&group_name(b, source)?).ok_or("unknown group")?.clone();
            return cut::apart(b, forms);
        };
        let args = arguments(inner)?;
        let ([first, second, ..], "addgroup" | "subgroup" | "isectgroup") = (args.as_slice(), op.as_str()) else {
            return Err(format!("unsupported {op}"));
        };
        if depth > 16 {
            return Err("group nesting limit".into());
        }
        let (mut forms, others) = (self.group(b, first, depth + 1)?, self.group(b, second, depth + 1)?);
        if b.too_many_forms(forms.len() + others.len()) {
            return Err("group limit".into());
        }
        if op == "addgroup" {
            forms.extend(others);
            return Ok(forms);
        }
        let made = if op == "subgroup" { cut::difference(b, forms, others) } else { cut::common(b, forms, others) }?;
        if b.too_many_forms(made.len()) { Err("group limit".into()) } else { Ok(made) }
    }

    /// Keep what a group expression makes, for a variable to name.
    pub(super) fn keep_group(&mut self, b: &mut Builder, source: &str) -> Result<String> {
        if self.groups.len() >= 1024 {
            return Err("group limit".into());
        }
        let forms = self.group(b, source, 0)?;
        let name = format!("\u{1}{}", self.groups.len());
        self.groups.insert(name.clone(), forms);
        Ok(name)
    }

    fn place_group(&self, b: &mut Builder, source: &str) -> Result<()> {
        let forms = self.group(b, source, 0)?;
        let count = b.data["forms"].as_array().ok_or("missing forms")?.len();
        let frame = self.offsets.last().ok_or("coordinate stack")?;
        let outer = b.guard.clone();
        let result = forms.iter().try_for_each(|form| {
            b.step()?;
            let mut placed = frame.place(form)?;
            array::place_rows(&b.shared, frame, &mut placed)?;
            if let Some(map) = placed.get_mut("texture_map").filter(|v| v.get("points").is_some())
                && frame.hold(map).is_err()
            {
                b.texture_issue = true;
                if let Some(fields) = placed.as_object_mut() {
                    fields.remove("texture_map");
                }
            }
            b.guard = both(&b.shared, &placed["visible"].as_str().map(str::to_owned), &outer)?;
            b.push("forms", placed)
        });
        b.guard = outer;
        if result.is_err() {
            b.data["forms"].as_array_mut().ok_or("missing forms")?.truncate(count);
        }
        result
    }

    /// Empty a group for the inputs that are here.
    fn kill_group(&mut self, b: &Builder, source: &str) -> Result<()> {
        let forms = self.groups.get_mut(&group_name(b, source)?).ok_or("unknown group")?;
        let mut kept = Vec::new();
        for mut form in std::mem::take(forms) {
            let own = form["visible"].as_str().map(str::to_owned);
            let Some(test) = b.guard.as_ref().filter(|_| both(&b.shared, &own, &b.guard).ok() != Some(own.clone())) else { continue };
            form["visible"] = json!(both(&b.shared, &own, &Some(negated(test)))?);
            kept.push(form);
        }
        *forms = kept;
        Ok(())
    }
}

/// A number, a list entry, or a text definition ID. A missing definition has ID zero
/// and is checked against the active branch when the definition is used.
fn plain(key: &str, value: &str) -> bool {
    (!key.contains([':', '.']) || labels::definition_id(key)) && !value.starts_with(['"', '\u{1}'])
}

/// The surface of a number that has one or none in either case.
fn surfaces(test: &str, yes: Option<&String>, no: Option<&String>) -> String {
    let or = |surface: Option<&String>| surface.map_or("0", String::as_str).to_owned();
    format!("if({test},{},{})", or(yes), or(no))
}

/// A scan over an open array can have more combinations than the general
/// condition solver visits. Prove its last pass from integer bounds alone.
/// A false conjunct ends DO, a true disjunct ends REPEAT.
fn past_end(b: &Builder, formula: &str, until: bool) -> bool {
    let names = b.shared.list.borrow();
    let formula = formula
        .strip_prefix("Value_")
        .and_then(|i| i.parse::<usize>().ok())
        .and_then(|i| names.get(i.checked_sub(1)?))
        .map_or(formula, |(_, value)| value.as_str());
    let done = |term: &str| {
        let (left, op, right) = algebra::sides(term)?;
        let a = cells::whole(b, left)?;
        let z = cells::whole(b, right)?;
        Some(match (op, until) {
            ("<", false) | (">=", true) => a.first()? >= z.last()?,
            ("<=", false) | (">", true) => a.first()? > z.last()?,
            (">", false) | ("<=", true) => a.last()? <= z.first()?,
            (">=", false) | ("<", true) => a.last()? < z.first()?,
            _ => false,
        })
    };
    if let Some(parts) = formula.strip_prefix(if until { "or(" } else { "and(" }).and_then(|s| s.strip_suffix(')')) {
        arguments(parts).is_ok_and(|parts| parts.into_iter().any(|term| done(term) == Some(true)))
    } else {
        done(formula) == Some(true)
    }
}

/// Two texts to show, neither of them the name of a group.
pub(super) fn worded(key: &str, a: &str, b: &str) -> bool {
    key.starts_with("string:") && ![a, b].iter().any(|text| text.starts_with('\u{1}'))
}

/// What a macro returns, whichever way out its inputs take.
fn join_results(shared: &Shared, test: &str, yes: Vec<Binding>, no: Vec<Binding>) -> Result<Vec<Binding>> {
    let count = yes.len().max(no.len());
    let padded = |v: Vec<Binding>| v.into_iter().chain(std::iter::repeat_with(|| Binding::Number("0".into()))).take(count);
    padded(yes).zip(padded(no)).map(|(a, b)| cells::either(shared, test, a, b)).collect()
}

pub(super) type Changes = BTreeMap<String, Option<String>>;

impl Variables {
    /// Restore the incoming state in place and keep only the writes from
    /// this arm. The enclosing arm sees the eventual joined result once.
    pub(super) fn open_branch(&mut self) {
        self.branches.push(Changes::new());
    }

    pub(super) fn apply(&mut self, changes: Changes) {
        for (key, value) in changes {
            match value {
                Some(value) => self.insert(key, value),
                None => {
                    self.remove(&key);
                }
            }
        }
    }

    /// Each placement of the same statement starts with the same variables.
    /// Undo just its writes. An enclosing branch must still remember every
    /// touched key, including keys the last placement leaves alone.
    fn rewind_path(&mut self) -> Result<()> {
        let changes = self.branches.pop().ok_or("missing coordinate scope")?;
        for (name, old) in changes {
            if let Some(parent) = self.branches.last_mut() {
                parent.entry(name.clone()).or_insert_with(|| old.clone());
            }
            if let Some(value) = old {
                self.values.insert(name, value);
            } else {
                self.values.remove(&name);
            }
        }
        Ok(())
    }

    pub(super) fn finish_branch(&mut self) -> Result<Changes> {
        let mut writes = self.branches.pop().ok_or("missing conditional scope")?;
        if writes.len() > 512 {
            return Err("conditional write limit".into());
        }
        for (name, value) in &mut writes {
            *value = match value.take() {
                Some(saved) => self.values.insert(name.clone(), saved),
                None => self.values.remove(name),
            };
        }
        Ok(writes)
    }

    /// Take the variables of the inputs that left early, where `test` holds.
    /// One that differs in more than a number is not safe to read.
    fn rejoin(&mut self, shared: &Shared, test: &str, early: &BTreeMap<String, String>) {
        let only = early
            .keys()
            .filter(|key| !self.contains_key(*key) || (key.starts_with(cells::OPEN) && self.get(*key) != early.get(*key)))
            .chain(self.keys().filter(|key| !early.contains_key(*key)));
        let branches = [early, &self.values].map(cells::Branch::original);
        let lengths = cells::uneven(shared, test, only.cloned(), branches).unwrap_or_default();
        for key in early.keys().chain(self.values.keys()).cloned().collect::<BTreeSet<_>>() {
            let joined = match (early.get(&key), self.get(&key)) {
                (a, now) if a == now => continue,
                _ if key.starts_with(labels::INPUT) => {
                    self.remove(&key);
                    continue;
                }
                (a, now) if key.starts_with(SURFACE) => shared.keep(surfaces(test, a, now)).ok(),
                (a, now) if key.starts_with(cells::OPEN) => a.or(now).cloned(),
                // An early return can leave a shorter list. Keep the other
                // path's numeric cells as well as its logical length. An
                // unwritten number is zero, as for an ordinary IF branch.
                (Some(a), None) if key.ends_with(']') && plain(&key, a) => shared.keep(format!("if({test},{a},0)")).ok(),
                (None, Some(now)) if key.ends_with(']') && plain(&key, now) => shared.keep(format!("if({test},0,{now})")).ok(),
                (Some(a), Some(now)) if worded(&key, a, now) => Some(expr::chosen(shared, test, a, now)),
                (Some(a), Some(now)) if !key.starts_with("array:") && !key.starts_with("string:") => {
                    shared.keep(format!("if({test},{a},{now})")).ok()
                }
                _ => None,
            };
            match joined {
                Some(value) => self.insert(key, value),
                None => {
                    self.remove(&key);
                    if !key.starts_with(SURFACE) {
                        self.known.insert(key);
                    }
                }
            }
        }
        for (list, length) in lengths {
            self.insert(list, length);
        }
    }

    pub(super) fn join_branches(&mut self, shared: &Shared, test: &str, yes: Changes, no: Changes) -> Result<()> {
        let listed = |changes: &Changes| {
            changes.iter().any(|(key, value)| {
                key.starts_with(cells::OPEN)
                    || key.starts_with("array:") && value.as_ref() != self.get(key)
                    || key.contains('[') && value.is_some() != self.contains_key(key)
            })
        };
        let mut columns = BTreeMap::new();
        let lengths = if listed(&yes) || listed(&no) {
            let branches = [&yes, &no].map(|changes| cells::Branch { values: &self.values, changes });
            let written = || yes.keys().chain(no.keys()).cloned();
            columns = cells::columns(shared, test, written(), branches)?;
            cells::uneven(shared, test, written(), branches)?
        } else {
            Vec::new()
        };
        // A text in one arm and nothing in the other, where an unset name stands for an empty one.
        let after = |changes: &Changes, key: &str| changes.get(key).map_or_else(|| self.get(key).cloned(), Clone::clone);
        let mut texts = BTreeMap::new();
        for key in yes.keys().chain(no.keys()) {
            let Some(name) = key.strip_prefix("string:") else { continue };
            let (text, other, positive) = match (after(&yes, key), after(&no, key)) {
                (Some(text), None) => (text, &no, true),
                (None, Some(text)) => (text, &yes, false),
                _ => continue,
            };
            if !text.starts_with('\u{1}') && !name.contains(['[', '.']) && after(other, name).is_none_or(|value| value == "0") {
                texts.insert(
                    name.to_owned(),
                    if text.is_empty() {
                        text
                    } else if positive {
                        expr::chosen(shared, test, &text, "")
                    } else {
                        expr::chosen(shared, test, "", &text)
                    },
                );
            }
        }
        // Keep the caption choice apart from the choice of actual values.
        // Two fields with identical defaults are still separate inputs.
        let mut captions = BTreeMap::new();
        let keys = yes.keys().chain(no.keys()).collect::<BTreeSet<_>>();
        for name in keys.iter().filter_map(|key| key.strip_prefix(labels::INPUT)) {
            let arm = |changes: &Changes| {
                let value = after(changes, &format!("string:{name}")).or_else(|| texts.contains_key(name).then(String::new))?;
                let Some(link) = after(changes, &format!("{}{name}", labels::INPUT)) else {
                    return (!value.starts_with('\u{1}')).then_some((false, value));
                };
                let (template, expected) = link.strip_prefix('\u{2}')?.split_once('\0')?;
                (expected == value).then(|| (true, template.to_owned()))
            };
            if let (Some((a, first)), Some((b, second))) = (arm(&yes), arm(&no))
                && (a || b)
            {
                captions.insert(name.to_owned(), if first == second { first } else { expr::chosen(shared, test, &first, &second) });
            }
        }
        for key in keys {
            if key.starts_with(labels::INPUT) {
                self.remove(key);
                continue;
            }
            if texts.contains_key(key.strip_prefix("string:").unwrap_or(key)) {
                continue;
            }
            if let Some(size) = columns.remove(key) {
                self.insert(key.clone(), size);
                continue;
            }
            let before = self.get(key);
            let positive = yes.get(key).map_or(before, Option::as_ref);
            let negative = no.get(key).map_or(before, Option::as_ref);
            match (positive, negative) {
                (Some(a), Some(b)) if a == b => self.insert(key.clone(), a.clone()),
                (None, None) if key.starts_with(SURFACE) => {
                    self.remove(key);
                }
                (a, b) if key.starts_with(SURFACE) => self.insert(key.clone(), shared.keep(surfaces(test, a, b))?),
                (Some(a), _) | (None, Some(a)) if key.starts_with(cells::OPEN) => self.insert(key.clone(), a.clone()),
                (Some(a), Some(b)) if worded(key, a, b) => self.insert(key.clone(), expr::chosen(shared, test, a, b)),
                // An anonymous group result often dies in the arm that
                // placed it. Only replay the choice if it is actually read.
                // Keep the marker so this never becomes ordinary text.
                (Some(a), Some(b)) if key.starts_with("string:") && a.starts_with('\u{1}') && b.starts_with('\u{1}') => {
                    self.insert(key.clone(), format!("\u{1}{}", expr::chosen(shared, test, a, b)));
                }
                (Some(_), Some(_)) if key.starts_with("array:") || key.starts_with("string:") => {
                    return Err("conditional text or array declaration".into());
                }
                (Some(a), Some(b)) => {
                    let value = if repeated_clamp(shared, test, a, b) { b.clone() } else { shared.keep(format!("if({test},{a},{b})"))? };
                    self.insert(key.clone(), value);
                }
                // An absent number or text definition ID is zero.
                (Some(a), None) if plain(key, a) => self.insert(key.clone(), shared.keep(format!("if({test},{a},0)"))?),
                (None, Some(b)) if plain(key, b) => self.insert(key.clone(), shared.keep(format!("if({test},0,{b})"))?),
                // Text and lists set in only one arm are not safe to read.
                _ => {
                    self.remove(key);
                    self.known.insert(key.split_once(':').map_or(key.as_str(), |(_, name)| name).to_owned());
                }
            }
        }
        for (list, length) in lengths {
            self.insert(list, length);
        }
        for (name, text) in texts {
            self.remove(&name);
            self.insert(format!("string:{name}"), text);
        }
        for (name, template) in captions {
            labels::associate(self, &name, &template);
        }
        Ok(())
    }
}

impl Context<'_> {
    pub(super) fn program(&mut self, b: &mut Builder, scope: &mut Scope<'_>, section: &str, program: &Program) -> Result<()> {
        let lines = program.lines.clone();
        b.vars.initially_zero.clone_from(if section == "2DSC" { program.plan_locals() } else { &program.counters });
        scope.shared = (std::mem::replace(&mut scope.labels, program.labels.clone()), std::mem::replace(&mut scope.lines, lines.clone()));
        scope.counted |= program.counted;
        if scope.role == "3DSC" && !b.vars.contains_key(super::WIRE) {
            b.vars.insert(super::WIRE.into(), "0".into());
        }
        let mut n = 1;
        scope.outer.clone_from(&b.guard);
        scope.called.clone_from(&b.guard);
        let result = self.block(b, scope, &lines, 0, &mut n);
        if scope.open.is_some() {
            // Even a failed group must leak no solids.
            scope.shut(b).ok();
        }
        b.guard.clone_from(&scope.outer);
        let exits = std::mem::take(&mut scope.exits);
        let mut results = std::mem::take(&mut scope.results);
        let exit = result.map_err(|e| format!("{section}:{n} {e}"))?;
        for (test, before) in exits.into_iter().rev() {
            b.vars.rejoin(&b.shared, &relative(&scope.outer, &test), &before);
        }
        if !results.is_empty() {
            // The last way out is what the others leave, unless the script
            // ran past its end, where it returns nothing.
            let last = if exit.next == Next::End { results.pop().map(|(_, values)| values) } else { None };
            scope.returned = last.unwrap_or_default();
            for (test, values) in results.into_iter().rev() {
                scope.returned = join_results(&b.shared, &relative(&scope.outer, &test), values, std::mem::take(&mut scope.returned))
                    .inspect_err(|_| b.choose(&test))
                    .map_err(|e| format!("{section}:{n} {e}"))?;
            }
        }
        if exit.next == Next::Return || exit.back.is_some() {
            return Err(format!("{section}:{n} RETURN without GOSUB"));
        }
        Ok(())
    }

    /// Whether a condition only asks for the settings dialog, which shows a part in full, before it reads how much of the
    /// part the view options show. Preserve the actual branch when it can
    /// read settings from this view, even if it intentionally hides geometry.
    fn previews(&self, b: &mut Builder, role: &str, condition: &str, otherwise: &Lines) -> Result<bool> {
        const MODE: &str = "glob_preview_mode";
        let asks = |code: &str| code.to_ascii_lowercase().contains("libraryglobal");
        if self.dialog || !condition.to_ascii_lowercase().contains(MODE) || !otherwise.iter().any(|(_, code)| asks(code)) {
            return Ok(false);
        }
        // A loaded panel also answers from its own defaults. A saved
        // panel may need the normal branch even when this view lacks it.
        for (_, code) in otherwise {
            if let Some((_, rhs)) = code.split_once('=')
                && let Ok(Some([part, option, _])) = Self::global_query(rhs)
                && let [Some(part), Some(option)] = [part, option].map(|s| expr::rhs(b, s).and_then(|v| string(&v)).ok())
                && self.view_option(role, &part, &option).is_some()
            {
                return Ok(false);
            }
        }
        b.vars.insert(MODE.into(), "1".into());
        let shown = expr(b, condition);
        b.vars.insert(MODE.into(), "0".into());
        Ok(number(&shown?).is_ok_and(|x| x != 0.))
    }

    pub(super) fn block(&mut self, b: &mut Builder, scope: &mut Scope<'_>, lines: &Lines, depth: u8, n: &mut usize) -> Result<Exit> {
        if depth > 40 || self.deep > 200 {
            return Err("control nesting limit".into());
        }
        self.deep += 1;
        let caller = b.site;
        let exit = self.steps(b, scope, lines, depth, n);
        b.site = caller;
        self.deep -= 1;
        exit
    }

    fn steps(&mut self, b: &mut Builder, scope: &mut Scope<'_>, mut lines: &Lines, depth: u8, n: &mut usize) -> Result<Exit> {
        let (mut dead, mut back) = (None, None);
        while let Some((head @ (line, code), rest)) = lines.split_first() {
            b.step()?;
            if let Some(workers) = &self.loaded.workers {
                workers.statement()?;
            }
            *n = *line;
            scope.buffer.sync_count(b)?;
            if scope.counted {
                let mut paths = scope.paths.iter().rev().map(|(test, stack)| (test, stack.len() - 1));
                let mut count = paths.next().map_or(scope.offsets.len() - 1, |(_, count)| count).to_string();
                for (test, own) in paths {
                    if own.to_string() != count {
                        count = b.shared.keep(format!("if({test},{own},{count})"))?;
                    }
                }
                b.vars.insert("ntr".into(), count);
            }
            lines = rest;
            if code.starts_with('\0') {
                continue;
            }
            let name = op(code);
            let expanded;
            let code = if let Some(series) = &scope.series
                && let Some(line) = series.read(b, &name, code, scope.paths.is_empty().then_some(scope.offsets.len()))?
            {
                expanded = line;
                &expanded
            } else {
                code
            };
            if b.tiles.is_some() && name == "pgon{2}" {
                scope.faces.check_plane(&scope.paths);
            }
            if scope.outputs.export(&name, code)? {
                b.step()?;
                continue;
            }
            b.site =
                selection::Site::at(scope.role, scope.in_master ^ scope.shared_label, *line, &name, self.stack.len().saturating_sub(1));
            let (i, alt) = if matches!(name.as_ref(), "if" | "for" | "while" | "do" | "repeat") {
                let bounds = scope.labels.bounds(&scope.lines, head, rest, &name)?;
                // Jumps need the current continuation even if the body is unchanged.
                if bounds.jumps
                    && let Some((passed, at)) = passed(*line, code, rest, bounds)
                {
                    match self.called(b, scope, &passed, depth, n)? {
                        Some(ended) => dead = either(&b.shared, dead, ended)?,
                        None => return Ok(Exit { next: Next::End, dead, back }),
                    }
                    lines = &rest[at + 1..];
                    continue;
                }
                (bounds.close, bounds.alternative)
            } else {
                (0, None)
            };
            match name.as_ref() {
                "return" if code.trim().len() == 6 => {
                    // Only inputs that go their own way need their state kept.
                    if b.guard != scope.called || !scope.returns.is_empty() {
                        if scope.returns.len() >= 16 {
                            return Err("conditional return limit".into());
                        }
                        let state = scope.state(b);
                        scope.returns.push((b.guard.clone().unwrap_or_else(|| "1".into()), state));
                    }
                    return Ok(Exit { next: Next::Return, dead, back });
                }
                "gosub" | "goto" => {
                    let raw = code[name.len()..].trim();
                    let target = match label(raw) {
                        // Without quotes it is a name that holds one, unless the script has a label written so.
                        Ok(name) if raw.starts_with(['"', '\'', '\u{60}']) || !raw.contains(char::is_alphabetic) => name,
                        Ok(name) if scope.labels.targets.contains_key(&name) || scope.shared.0.targets.contains_key(&name) => name,
                        _ => {
                            let value = expr::rhs(b, raw)?;
                            let known = label(&value).inspect_err(|_| b.need(&value)).ok();
                            known.filter(|text| expr::settled(b, text)).ok_or("dynamic script label")?
                        }
                    };
                    // Further down the same block there is nothing to come back from.
                    if name == "goto"
                        && let Some(i) = rest.iter().position(|(_, code)| code.strip_prefix('\0') == Some(target.as_str()))
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    if !scope.labels.targets.contains_key(&target) && scope.shared.0.targets.contains_key(&target) {
                        let turn = |scope: &mut Scope<'_>| {
                            scope.shared_label = !scope.shared_label;
                            std::mem::swap(&mut scope.labels, &mut scope.shared.0);
                            std::mem::swap(&mut scope.lines, &mut scope.shared.1);
                        };
                        turn(scope);
                        let exit = self.block(b, scope, &[(*line, code.clone())], depth + 1, n);
                        turn(scope);
                        let exit = exit?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        continue;
                    }
                    let pos = *scope.labels.targets.get(&target).ok_or("missing script label")?;
                    let source = scope.lines.clone();
                    // An explicit jump to an end-of-section label has no
                    // following statements and ends that section.
                    if pos == source.len() {
                        scope.leave(b)?;
                        return Ok(Exit { next: Next::End, dead, back });
                    }
                    if name == "goto" {
                        // Nothing after the jump runs, even when its target
                        // reached the end of the section on its own.
                        let mut exit = self.block(b, scope, &source[pos..], depth + 1, n)?;
                        if exit.next == Next::Run {
                            scope.leave(b)?;
                            exit.next = Next::End;
                        }
                        return Ok(Exit {
                            next: exit.next,
                            dead: either(&b.shared, dead, exit.dead)?,
                            back: either(&b.shared, back, exit.back)?,
                        });
                    }
                    match self.called(b, scope, &source[pos..], depth, n)? {
                        Some(ended) => dead = either(&b.shared, dead, ended)?,
                        None => return Ok(Exit { next: Next::End, dead, back }),
                    }
                }
                "end" | "exit" => {
                    let mut returned = Vec::new();
                    for arg in arguments(code[name.len()..].trim())? {
                        if arg.split_once('(').is_some_and(|(op, _)| matches!(op.trim().to_ascii_lowercase().as_str(), "get" | "use")) {
                            returned.extend(operands(b, arg, &mut scope.buffer)?.into_iter().map(Binding::Number));
                        } else {
                            returned.push(Binding::read(b, arg)?);
                        }
                        if returned.len() > 4096 {
                            return Err("macro return limit".into());
                        }
                    }
                    scope.results.push((b.guard.clone().unwrap_or_else(|| "1".into()), returned));
                    scope.leave(b)?;
                    return Ok(Exit { next: Next::End, dead, back });
                }
                "if" => {
                    let mut yes = &rest[..alt.unwrap_or(i)];
                    let mut no = alt.map_or(&rest[..0], |a| &rest[a + 1..i]);
                    let mut after = &rest[i + 1..];
                    // An arm that ends by jumping further down this block goes past what the other still does.
                    let mut arms: [Vec<(usize, String)>; 2];
                    let jumps = |arm: &Lines, after: &Lines| arm.last().and_then(|(_, code)| forward(after, code));
                    if jumps(yes, after).or_else(|| jumps(no, after)).is_some() {
                        arms = [yes.to_vec(), no.to_vec()];
                        for _ in 0..16 {
                            // The nearest label first.
                            let next = (0..2).filter_map(|k| Some((jumps(&arms[k], after)?, k))).min();
                            let Some((at, k)) = next else { break };
                            arms[k].pop();
                            let away =
                                arms[1 - k].last().is_some_and(|(_, code)| matches!(op(code).as_ref(), "goto" | "return" | "end" | "exit"));
                            if !away {
                                arms[1 - k].extend_from_slice(&after[..at]);
                            }
                            after = &after[at + 1..];
                        }
                        (yes, no) = (&arms[0], &arms[1]);
                    }
                    let condition = code[2..].trim();
                    if !condition.to_ascii_lowercase().ends_with("then") {
                        return Err("expected THEN".into());
                    }
                    let mut test = match expr(b, &condition[..condition.len() - 4]) {
                        Err(why) if why.starts_with("undeclared dictionary") => {
                            self.warn("tests of a dictionary nobody has passed read as false");
                            "0".into()
                        }
                        test => b.shared.answered(test?),
                    };
                    // What the arms around this one say already.
                    let mut value = numeric(&test);
                    if value.is_none() {
                        if let Some(x) = cases::settled(&b.shared, &b.guard, &test) {
                            let truth = u8::from(x != 0.);
                            test = truth.to_string();
                            value = Some(f64::from(truth));
                        } else if b.shared.limits.as_ref().is_some_and(|s| s.profile) && cases::excluded_by_choices(&b.shared, &None, &test)
                        {
                            test = "0".into();
                            value = Some(0.);
                        }
                    }
                    if scope.role == "3DSC"
                        && !scope.in_master
                        && !b.in_pass
                        && no.is_empty()
                        && !b.shared.answers.is_empty()
                        && b.loop_cases.as_mut().is_some_and(|trial| trial.omit(&test))
                    {
                        lines = after;
                        continue;
                    }
                    if value == Some(0.) && self.previews(b, scope.role, &condition[..condition.len() - 4], no)? {
                        test = "1".into();
                        value = Some(1.);
                    }
                    b.shared.tests.borrow_mut().insert(positive(&test).0.to_owned());
                    let exit = if let Some(value) = value {
                        if value == 0. && scope.role == "2DSC" && alt.is_none() && no.is_empty() {
                            labels::optional_append(b, &condition[..condition.len() - 4], &rest[..i]);
                        }
                        self.block(b, scope, if value == 0. { no } else { yes }, depth + 1, n)?
                    } else {
                        if alt.is_none()
                            && matches!(yes, [(_, statement)] if statement.eq_ignore_ascii_case("cutend"))
                            && b.cuts.len().saturating_sub(scope.inherited_cuts) >= 2
                            && let Some(next) = next_cut(b, after)
                            && cut::close_pair(b, scope.inherited_cuts, &test, &next)?
                        {
                            b.shared.tests.borrow_mut().insert(positive(&next).0.to_owned());
                            lines = &after[3..];
                            continue;
                        }
                        if alt.is_none()
                            && no.is_empty()
                            && let Some(pair) = record_alternative(b, &test, yes, after)
                        {
                            b.step()?;
                            (no, after) = pair;
                        }
                        self.branch(b, scope, &test, [yes, no], depth + 1, n)?
                    };
                    (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                    if exit.next != Next::Run {
                        return Ok(Exit { next: exit.next, dead, back });
                    }
                    lines = after;
                }
                "for" => {
                    let labels = scope.labels.clone();
                    let fresh;
                    let header = match labels.loops.get(code) {
                        Some(cached) => cached,
                        None => {
                            fresh = counted::Header::parse(code)?;
                            &fresh
                        }
                    };
                    let var = key(b, &header.variable)?;
                    if roles::is_global(&var) {
                        return Err("global loop counter".into());
                    }
                    if rest[i].1[4..].trim().to_lowercase() != var {
                        return Err("NEXT variable mismatch".into());
                    }
                    let (start, stop, step) = (header.start.as_str(), header.stop.as_str(), header.step.as_str());
                    let num = |b: &Builder, s: &str| b.fixed::<f64>(&expr(b, s)?, "dynamic loop bound").and_then(finite);
                    let step = match num(b, step) {
                        Err(why)
                            if why == "dynamic loop bound"
                                && scope.role == "3DSC"
                                && !scope.in_master
                                && scope.open.is_none()
                                && b.loop_cases.is_some()
                                && !b.in_pass
                                && start.trim() == "0" =>
                        {
                            // Only the isolated extrusion can be recovered. The counter
                            // after a variable step and subsequent commands remain open.
                            self.extruded_row(b, scope, (&var, stop, step), (&rest[..i], &rest[i + 1..]), (depth + 1, n))?;
                            return Err(why);
                        }
                        result => result?,
                    };
                    let (first, last) = (expr(b, start)?, expr(b, stop)?);
                    // Bounds the inputs choose from a few: each pass it may come to is one of its own.
                    if (number(&first).is_err() || number(&last).is_err())
                        && step.abs() == 1.
                        && let Some(starts) = cells::whole(b, &first)
                        && let Some(ends) = cells::whole(b, &last).or_else(|| {
                            (scope.role == "3DSC" && !b.in_pass && first == "1" && step == 1.).then_some(())?;
                            b.loop_cases.as_mut()?.choices(&b.shared, &last)
                        })
                        && let (Some(low), Some(high)) = (starts.first().min(ends.first()), starts.last().max(ends.last()))
                        && high - low <= 64
                    {
                        if first == "1"
                            && step == 1.
                            && let Some(runs) = scope.buffer.records(b, &last)
                            && rest[..i].iter().any(|(_, code)| taking(code).is_some())
                        {
                            let exit = self.read_records(b, scope, &runs, (&var, &rest[..i]), depth + 1, n)?;
                            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                            if exit.next != Next::Run {
                                return Ok(Exit { next: exit.next, dead, back });
                            }
                            lines = &rest[i + 1..];
                            continue;
                        }
                        // Keep the normal final value of the counter below.
                        let closed = if first != "1" || step != 1. {
                            false
                        } else if matches!(&rest[..i], [(_, line)] if line.eq_ignore_ascii_case("cutend")) {
                            cut::close_counted(b, scope.inherited_cuts, &last, None)?
                        } else if depth <= 38
                            && self.deep <= 199
                            && *low >= 0
                            && *high <= 64
                            && let Some(test) = repeated_cut(b, &rest[..i], &var)
                            && cut::close_counted(b, scope.inherited_cuts, &last, Some((&test, &ends)))?
                        {
                            b.shared.tests.borrow_mut().insert(positive(&test).0.to_owned());
                            true
                        } else {
                            false
                        };
                        let mut passes: Vec<i64> = if closed { Vec::new() } else { (*low..=*high).collect() };
                        if step < 0. {
                            passes.reverse();
                        }
                        let (from, to) = ((first.as_str(), &starts), (last.as_str(), &ends));
                        let reach = if step > 0. { [from, to] } else { [to, from] };
                        // A single optional pass can temporarily double the
                        // coordinate paths. If NEXT is immediately followed
                        // by DEL of that same count, the inactive path pops
                        // zero and the active one can pop before they join.
                        let count = stop.trim();
                        let unwind = scope.paths.len() > 4
                            && first == "1"
                            && step == 1.
                            && ends.len() == 2
                            && ends.contains(&0)
                            && ends.contains(&1)
                            && count != var
                            && !matches!(count, "top" | "all" | "nsp" | "ntr")
                            && count.chars().all(|c| c.is_alphanumeric() || c == '_')
                            && b.vars.get(count) == Some(&last)
                            && rest.get(i + 1).is_some_and(|(_, next)| {
                                let op = op(next);
                                matches!(op.as_ref(), "del" | "del2") && next[op.len()..].trim().eq_ignore_ascii_case(count)
                            });
                        let mut unwound = false;
                        for k in passes {
                            b.step()?;
                            let test = expr::within(b, k, reach)?;
                            let k = k.to_string();
                            b.vars.insert(var.clone(), k.clone());
                            let exit = match number(&test) {
                                Ok(0.) => {
                                    // A replay of the inactive arm has proved the
                                    // optional count is zero. Its DEL is a no-op,
                                    // even if the variable still holds the formula.
                                    unwound |= unwind && k == "1";
                                    continue;
                                }
                                Ok(_) => self.block(b, scope, &rest[..i], depth + 1, n)?,
                                Err(_) => {
                                    b.shared.tests.borrow_mut().insert(positive(&test).0.to_owned());
                                    if unwind && k == "1" && cases::settled(&b.shared, &Some(negated(&test)), &last) == Some(0.) {
                                        self.branch_with(b, scope, &test, |ctx, b, scope, active| {
                                            let body = if active { &rest[..i] } else { &[] };
                                            let exit = ctx.block(b, scope, body, depth + 1, n)?;
                                            if active
                                                && exit.runs()
                                                && b.vars.get(count) == Some(&last)
                                                && cases::settled(&b.shared, &b.guard, &last) == Some(1.)
                                            {
                                                unwound = true;
                                                return ctx.block(b, scope, &rest[i + 1..i + 2], depth + 1, n);
                                            }
                                            Ok(exit)
                                        })?
                                    } else {
                                        self.branch(b, scope, &test, [&rest[..i], &[]], depth + 1, n)?
                                    }
                                }
                            };
                            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                            if exit.next != Next::Run {
                                return Ok(Exit { next: exit.next, dead, back });
                            }
                            if b.vars.get(&var) != Some(&k) {
                                return Err("dynamic loop counter".into());
                            }
                        }
                        let after = expr::extreme(
                            b,
                            if step > 0. { "max" } else { "min" },
                            &[expr::combine(&last, "+", &step.to_string())?, first],
                        )?;
                        b.vars.insert(var, after);
                        lines = &rest[i + 1 + usize::from(unwound)..];
                        continue;
                    }
                    if scope.role == "2DSC"
                        && first == "1"
                        && step == 1.
                        && number(&last).is_err()
                        && !scope.counted
                        && !b.in_pass
                        && scope.paths.is_empty()
                        && scope.open.is_none()
                        && !scope.shared_label
                        && depth < 39
                        && self.deep < 200
                        && counted::local(&b.vars, &var)
                    {
                        if scope.in_master
                            && depth == 0
                            && scope.exits.is_empty()
                            && scope.series.is_none()
                            && let Some(series) = array::Series::capture(b, scope, &rest[..i], (&var, stop, &last))?
                        {
                            scope.series = Some(series);
                            lines = &rest[i + 1..];
                            continue;
                        }
                        if !scope.in_master
                            && scope.series.is_some()
                            && let Some((_, pop)) = rest.get(i + 1)
                            && self.plan_series(b, scope, &rest[..i], pop, (&var, stop, &last), (depth + 1, n))?
                        {
                            lines = &rest[i + 2..];
                            continue;
                        }
                    }
                    if scope.role == "VLSC"
                        && self.lists.is_some()
                        // A placement may also be collecting the settings
                        // for its profile. It must read that script in full.
                        && !b.size_trial
                        && !scope.in_master
                        && !scope.shared_label
                        && first == "1"
                        && step == 1.
                        && depth < 39
                        && self.deep < 200
                        && counted::output(b, scope, &rest[..i], &var, stop, &last)?
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    if first == "1"
                        && step == 1.
                        && number(&last).is_err()
                        && scope.role == "3DSC"
                        && !scope.in_master
                        && !scope.counted
                        && !scope.shared_label
                        && !b.in_pass
                        && depth < 39
                        && self.deep < 200
                        && b.profile_trial
                        && scope.open.is_none()
                        && counted::local(&b.vars, &var)
                    {
                        let after = &rest[i + 1..];
                        if let Some((_, pop)) = after.first()
                            && self.radial_row(b, scope, &rest[..i], pop, (&var, &last), (depth + 1, n))?
                        {
                            lines = &after[1..];
                            continue;
                        }
                        if scope.paths.is_empty()
                            && let Some(next) = after.first()
                            && self.profile_row(b, scope, &rest[..i], next, (&var, &last), (depth + 1, n))?
                        {
                            lines = &after[1..];
                            continue;
                        }
                        if scope.paths.is_empty()
                            && let Some(skip) = self.profile_arc(b, scope, &rest[..i], after, (&var, &last), (depth + 1, n))?
                        {
                            lines = &after[skip..];
                            continue;
                        }
                    }
                    if first == "1"
                        && step == 1.
                        && number(&last).is_err()
                        && scope.paths.is_empty()
                        && !scope.counted
                        && let Some((_, reset)) = rest.get(i + 1)
                        && self.advancing(b, scope, &rest[..i], reset, (&var, stop, &last), (depth + 1, n))?
                    {
                        lines = &rest[i + 2..];
                        continue;
                    }
                    if first == "1"
                        && step == 1.
                        && number(&last).is_err()
                        && scope.role == "3DSC"
                        && !b.in_pass
                        && !scope.counted
                        && !scope.in_master
                        && scope.open.is_none()
                        && b.size_trial
                        && let Some(skipped) = self.tallied(b, scope, &rest[..i], &rest[i + 1..], (&var, &last), (depth + 1, n))?
                    {
                        lines = &rest[i + 1 + skipped..];
                        continue;
                    }
                    // As many as the inputs say, from one of a few on: those few, and then an array.
                    if step == 1.
                        && number(&last).is_err()
                        && let Some(starts) = cells::whole(b, &first)
                        && let (Some(low), Some(high)) = (starts.first(), starts.last())
                        && high - low <= 16
                        && self.repeated(b, scope, &rest[..i], (&var, (&first, &starts), &last), (depth + 1, n))?
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    // Prefer a closed form or an array when one was proved.
                    if (number(&first).is_err() || number(&last).is_err())
                        && matches!(scope.role, "2DSC" | "3DSC")
                        && scope.paths.is_empty()
                        && scope.open.is_none()
                        && depth < 39
                        && self.deep < 200
                        && counted::accumulate(b, &rest[..i], &scope.parameters, &var, stop, (&first, &last, step))?
                    {
                        lines = &rest[i + 1..];
                        continue;
                    }
                    let mut current = b.fixed::<f64>(&first, "dynamic loop bound").and_then(finite)?;
                    let (stop, conditional) = match b.fixed::<f64>(&last, "dynamic loop bound").and_then(finite) {
                        Err(why) if why == "dynamic loop bound" && scope.role == "3DSC" && step == 1. => {
                            (loop_case(b, current, &last).ok_or(why)?, true)
                        }
                        result => (result?, false),
                    };
                    if step == 0. {
                        return Err("zero loop step".into());
                    }
                    let mut running: Option<String> = None;
                    while if step > 0. { current <= stop } else { current >= stop } {
                        b.step()?;
                        b.vars.insert(var.clone(), current.to_string());
                        let exit = match &running {
                            Some(test) => self.branch(b, scope, test, [&rest[..i], &[]], depth + 1, n)?,
                            None => self.block(b, scope, &rest[..i], depth + 1, n)?,
                        };
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        let next = b.vars.get(&var).ok_or("dynamic loop counter")?;
                        if scope.role == "UISC"
                            && step == 1.
                            && next.parse::<f64>().is_err()
                            && let Some(test) = continue_search(&b.shared, &running, next, current, stop)
                        {
                            if test == "0" {
                                current = stop + step;
                                break;
                            }
                            running = guard(&b.shared, &running, &test)?;
                            current += step;
                            continue;
                        }
                        let now = b.fixed::<f64>(next, "dynamic loop counter")?;
                        if conditional && now != current {
                            return Err("dynamic loop counter".into());
                        }
                        current = now + step;
                    }
                    b.vars.insert(var, current.to_string());
                    lines = &rest[i + 1..];
                }
                "paragraph" => {
                    let ends = rest.iter().position(|(_, code)| op(code) == "endparagraph").ok_or("unterminated paragraph")?;
                    if matches!(scope.role, "2DSC" | "3DSC")
                        && let Err(problem) = b.lettering(|b| super::labels::paragraph(b, &code[name.len()..], &rest[..ends]))
                    {
                        self.warn(&format!("symbol paragraph: {problem}"));
                    }
                    lines = &rest[ends + 1..];
                }
                // A jump into one arm of a condition goes on past the other.
                "else" => lines = &rest[end(rest, "if")?.0 + 1..],
                "endif" => {}
                "while" => {
                    let test = &code[5..code.len() - 2];
                    let holds = |b: &Builder| b.fixed::<f64>(&expr(b, test)?, "dynamic loop condition").map(|x| x != 0.);
                    while holds(b)? {
                        b.step()?;
                        let exit = self.block(b, scope, &rest[..i], depth + 1, n)?;
                        (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                        if exit.next != Next::Run {
                            return Ok(Exit { next: exit.next, dead, back });
                        }
                        scope.outputs.check(test)?;
                    }
                    lines = &rest[i + 1..];
                }
                "do" | "repeat" => {
                    let test = &rest[i].1.trim()[5..];
                    if let Some(series) = &scope.series {
                        series.read(b, "", test, None)?;
                    }
                    let exit = self.post_test(b, scope, (&rest[..i], test, name == "repeat"), (depth + 1, n), None)?;
                    (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
                    if exit.next != Next::Run {
                        return Ok(Exit { next: exit.next, dead, back });
                    }
                    lines = &rest[i + 1..];
                }
                "group" => {
                    let key = group_name(b, &code[name.len()..])?;
                    // Arms that exclude each other may each define a group of one name.
                    let same = |form: &Value| form["visible"].as_str() == b.guard.as_deref();
                    if scope.open.is_some()
                        || scope.groups.len() >= 1024
                        || scope.groups.get(&key).is_some_and(|forms| forms.iter().any(same))
                    {
                        return Err("nested or repeated group".into());
                    }
                    // GROUP has its own basis but shares the attribute and variable state.
                    scope.open = Some(Open {
                        first_form: std::mem::take(&mut scope.first_form),
                        name: key,
                        offsets: std::mem::replace(&mut scope.offsets, vec![Frame::default()]),
                        paths: std::mem::take(&mut scope.paths),
                        cuts: std::mem::take(&mut b.cuts),
                        inherited: std::mem::take(&mut scope.inherited_cuts),
                        forms: std::mem::replace(&mut b.data["forms"], json!([])),
                    });
                }
                "endgroup" => {
                    let name = scope.open.as_ref().ok_or("no group to end")?.name.clone();
                    let mut shapes = scope.shut(b)?;
                    scope.groups.entry(name).or_default().append(shapes.as_array_mut().ok_or("missing group bodies")?);
                }
                "killgroup" => scope.kill_group(b, &code[name.len()..])?,
                "placegroup" => self.each_path(b, scope, |_, b, scope| scope.place_group(b, code[name.len()..].trim()))?,
                "dict" => {
                    for var in arguments(code[4..].trim())? {
                        let name = key(b, var)?;
                        // Repeating DICT resets the previous dictionary, for
                        // example a fresh result record inside a loop.
                        if name.contains(['.', '[']) {
                            return Err("invalid dictionary declaration".into());
                        }
                        b.vars.insert(format!("dict:{name}"), String::new());
                        Binding::Dictionary(Vec::new()).set(&mut b.vars, name)?;
                    }
                }
                "dim" => {
                    for var in arguments(code[3..].trim())? {
                        let (name, dims) = var.split_once('[').ok_or("invalid array declaration")?;
                        let k = key(b, name)?;
                        let dims = dims.strip_suffix(']').ok_or("invalid array declaration")?;
                        let mut sizes = Vec::new();
                        for item in dims.split(']') {
                            let dim =
                                if sizes.is_empty() { item } else { item.trim().strip_prefix('[').ok_or("invalid dimension")? }.trim();
                            let len = if dim.is_empty() {
                                0
                            } else {
                                let count = b.fixed::<usize>(&expr(b, dim)?, "unsupported array dimensions")?;
                                Some(count).filter(|n| (1..=65536).contains(n)).ok_or("unsupported array dimensions")?
                            };
                            sizes.push(len.to_string());
                            if sizes.len() > 2 {
                                return Err("unsupported array dimensions".into());
                            }
                        }
                        b.vars.insert(format!("array:{k}"), sizes.join(","));
                    }
                }
                "del" | "del2" if self.pop_counted(b, scope, &code[name.len()..])? => {}
                "cutend" => {
                    if b.cuts.len() > scope.inherited_cuts
                        && let Some(cut) = b.cuts.pop()
                    {
                        cut.end(b)?;
                    } else {
                        self.warn("CUTEND with no cut to end");
                    }
                }
                "cutplane" | "cutplane{2}" | "cutplane{3}" | "cutpoly" | "cutpolya" | "cutform" | "cutform{2}" | "cutshape" => {
                    if b.cuts.len() >= 256 {
                        return Err("cutting plane limit".into());
                    }
                    let mut voids = Vec::new();
                    self.each_way(b, scope, code, |context, b, scope| {
                        voids.extend(context.cutter(b, scope, &name, code[name.len()..].trim())?);
                        Ok(())
                    })?;
                    let cut = Cut::new(b, voids)?;
                    b.cuts.push(cut);
                }
                "vert" | "vert{2}" | "teve" if !scope.paths.is_empty() && literal_values(&code[name.len()..]) => {
                    // A numeric vertex only reads the current frame. The parser
                    // still checks its operands. Nothing here changes the paths,
                    // the variables, or any of the preceding mesh records.
                    let before = std::mem::take(&mut scope.faces);
                    let mut paths = std::mem::take(&mut scope.paths);
                    let mut vertex = None;
                    let mut raw = faces::Vertex::default();
                    let result = paths.iter_mut().try_for_each(|(test, stack)| {
                        std::mem::swap(&mut scope.offsets, stack);
                        let result = self.statement(b, scope, code);
                        std::mem::swap(&mut scope.offsets, stack);
                        result?;
                        let current = std::mem::take(&mut scope.faces);
                        if b.tiles.is_some() {
                            raw.observe(&current);
                        }
                        vertex = Some(match vertex.take() {
                            Some(other) => current.join(b, test, other, "conditional face").inspect_err(|_| b.choose(test))?,
                            None => current,
                        });
                        Ok::<_, String>(())
                    });
                    scope.paths = paths;
                    scope.faces = before;
                    result?;
                    if let Some(vertex) = vertex.filter(|v| !v.is_empty()) {
                        if b.tiles.is_some() {
                            scope.faces.local_vertex(&scope.paths, raw);
                        }
                        scope.faces.append_vertex(vertex)?;
                    }
                }
                "vert" | "vert{2}" | "teve" if !scope.paths.is_empty() => {
                    let before = std::mem::take(&mut scope.faces);
                    let mut raw = faces::Vertex::default();
                    let result = self.each_way(b, scope, code, |context, b, scope| {
                        context.statement(b, scope, code)?;
                        if b.tiles.is_some() {
                            raw.observe(&scope.faces);
                        }
                        Ok(())
                    });
                    let vertex = std::mem::replace(&mut scope.faces, before);
                    result?;
                    if b.tiles.is_some() {
                        scope.faces.local_vertex(&scope.paths, raw);
                    }
                    scope.faces.append_vertex(vertex)?;
                }
                // The normal does not address the vertex table. Avoid copying
                // thousands of points and edges for every normal in a mesh.
                "vect" if !scope.paths.is_empty() && literal_values(&code[name.len()..]) => {
                    self.statement(b, scope, code)?;
                }
                "vect" | "material" | "pen" if !scope.paths.is_empty() => {
                    let faces = std::mem::take(&mut scope.faces);
                    let result = self.each_way(b, scope, code, |context, b, scope| context.statement(b, scope, code));
                    scope.faces = faces;
                    result?;
                }
                // A fixed connectivity record or a body terminator has no
                // coordinates to evaluate for each path. The vertices already
                // carry the placement. Keep dynamic operands on the normal path.
                "edge" | "pgon" | "pgon{2}" | "pipg" | "base" | "body"
                    if !scope.paths.is_empty()
                        && (name == "base" || code[name.len()..].split(',').all(|field| field.trim().parse::<i32>().is_ok())) =>
                {
                    self.statement(b, scope, code)?;
                }
                _ if !scope.paths.is_empty() && common_polygon_operation(b, scope, &name, code)? => {}
                _ => self.each_way(b, scope, code, |context, b, scope| context.statement(b, scope, code))?,
            }
        }
        Ok(Exit { next: Next::Run, dead, back })
    }

    /// Run lines that end in RETURN, and tell which inputs ended the script inside. Nothing when all of them did.
    fn called(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        lines: &Lines,
        depth: u8,
        n: &mut usize,
    ) -> Result<Option<Option<String>>> {
        let entered = b.guard.clone();
        let called = std::mem::replace(&mut scope.called, entered.clone());
        let outer = std::mem::take(&mut scope.returns);
        let exit = self.block(b, scope, lines, depth + 1, n);
        let mut returns = std::mem::replace(&mut scope.returns, outer);
        scope.called = called;
        let exit = exit?;
        let ended = match exit.next {
            Next::Run | Next::End => {
                // The script ends where nothing says to go back.
                if exit.next == Next::Run {
                    scope.leave(b)?;
                }
                let Some(back) = exit.back.as_deref() else { return Ok(None) };
                Some(negated(back))
            }
            Next::Return => exit.dead,
        };
        b.guard = match &ended {
            Some(test) => guard(&b.shared, &entered, &negated(test))?,
            None => entered.clone(),
        };
        if let Some((_, last)) = returns.pop() {
            (scope.offsets, scope.paths) = last.stacks;
            b.cuts = last.cuts;
            scope.buffer = last.buffer;
            scope.faces = last.faces;
            scope.polygons = last.polygons;
            b.surface = last.surface;
            b.vars.replace(last.vars);
            for (test, early) in returns.into_iter().rev() {
                let test = relative(&entered, &test);
                scope.rejoin(b, &test, early).inspect_err(|_| b.choose(&test))?;
            }
        }
        Ok(Some(ended))
    }

    /// Offsets with a common basis can share an origin formula even when
    /// a later DEL still depends on the earlier choices. Split that operation
    /// only for a counter with a proven finite set of whole values.
    fn pop_counted(&mut self, b: &mut Builder, scope: &mut Scope<'_>, argument: &str) -> Result<bool> {
        let name = argument.trim().to_lowercase();
        if matches!(name.as_str(), "top" | "all") || numeric(&name).is_some() {
            return Ok(false);
        }
        if let Some(routes) = prune::pops(b, scope, argument)? {
            (scope.offsets, scope.paths) = self.popped(b, routes)?;
            return Ok(true);
        }
        let shifted;
        let value = if name.chars().all(|c| c.is_alphanumeric() || c == '_') {
            let Some(value) = b.vars.get(&name) else { return Ok(false) };
            value
        } else {
            // The same whole counter may pop a fixed extra frame. Keep
            // exactly one scalar and a literal, never a buffer operation.
            let Some((counter, amount)) = name.split_once(['+', '-']) else { return Ok(false) };
            if !expr::identifier(counter.trim()) || !b.vars.contains_key(counter.trim()) || amount.trim().parse::<u16>().is_err() {
                return Ok(false);
            }
            shifted = expr(b, argument)?;
            &shifted
        };
        if number(value).is_ok() || cases::settled(&b.shared, &b.guard, value).is_some() {
            return Ok(false);
        }
        let Some(counts) = cells::whole(b, value).filter(|v| (2..=8).contains(&v.len())) else { return Ok(false) };
        let mut states: Vec<_> = scope.paths.iter().map(|(test, stack)| (Some(test.clone()), stack)).collect();
        if states.is_empty() {
            states.push((None, &scope.offsets));
        }
        let mut split = false;
        let mut routes = Vec::new();
        for (prior, stack) in states {
            let active = both(&b.shared, &b.guard, &prior)?;
            if let Some(n) = cases::settled(&b.shared, &active, value) {
                routes.push((prior.unwrap_or_else(|| "1".into()), stack, n.round().max(0.) as usize));
                continue;
            }
            split = true;
            for &n in &counts {
                let test = expr::equal(b, value, n)?;
                if cases::settled(&b.shared, &active, &test) == Some(0.) {
                    continue;
                }
                let test = guard(&b.shared, &prior, &test)?.ok_or("missing stack test")?;
                routes.push((test, stack, n.max(0) as usize));
            }
        }
        if !split || routes.is_empty() {
            return Ok(false);
        }
        (scope.offsets, scope.paths) = self.popped(b, routes)?;
        Ok(true)
    }

    fn popped(&mut self, b: &mut Builder, routes: Vec<Pop<'_>>) -> Result<(Stack, Paths)> {
        // A path and a count can be chosen independently. Fold prefixes
        // as we go, keeping at most two eight-path arms of real stacks.
        // Retain the guard even on a single prefix until all are present.
        let mut paths = Vec::new();
        for (test, stack, count) in routes {
            if paths.len() == 16 {
                paths = pack_offsets(&b.shared, paths)?;
            }
            let keep = stack.len().saturating_sub(count).max(1);
            b.steps += keep;
            b.step()?;
            if count >= stack.len() {
                self.warn("more axes deleted than were moved");
            }
            paths.push((test, stack[..keep].to_vec()));
        }
        collapse_paths(&b.shared, paths, true)
    }

    /// Run a statement in each set of coordinates an input chooses between.
    /// It reads the same variables and parameter buffer every time.
    pub(super) fn each_path<'a>(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'a>,
        mut run: impl FnMut(&mut Self, &mut Builder, &mut Scope<'a>) -> Result<()>,
    ) -> Result<()> {
        if scope.paths.is_empty() {
            run(self, b, scope)?;
            return scope.offsets.last_mut().map_or(Ok(()), |frame| frame.share(&b.shared));
        }
        let (parent, buffer) = (b.guard.clone(), scope.buffer.clone());
        let faces = scope.faces.clone();
        let polygons = scope.polygons.clone();
        let mut left: Option<Faces> = None;
        let mut after = Vec::new();
        let begin = b.data["symbols"].as_array().map_or(0, Vec::len);
        let mut paths = std::mem::take(&mut scope.paths).into_iter();
        while let Some((test, stack)) = paths.next() {
            let repeat = !paths.as_slice().is_empty();
            if repeat {
                b.vars.open_branch();
            }
            scope.buffer.clone_from(&buffer);
            scope.faces.clone_from(&faces);
            scope.offsets = stack;
            b.guard = guard(&b.shared, &parent, &test)?;
            let middle = b.data["symbols"].as_array().map_or(0, Vec::len);
            run(self, b, scope)?;
            if repeat {
                b.vars.rewind_path()?;
            }
            join_captions(b, begin, middle)?;
            if polygons != scope.polygons {
                b.choose(&test);
                return Err("conditional polygon operation".into());
            }
            let current = std::mem::take(&mut scope.faces);
            left = Some(match left {
                Some(other) => current.join(b, &test, other, "conditional face").inspect_err(|_| b.choose(&test))?,
                None => current,
            });
            after.push((test, std::mem::take(&mut scope.offsets)));
        }
        scope.faces = left.unwrap_or_default();
        b.guard = parent;
        (scope.offsets, scope.paths) = collapse(&b.shared, after)?;
        Ok(())
    }

    /// Once the number of passes depends on inputs, only the continuing arm
    /// advances. Join its final state with the stopped arm on the way out.
    /// Bound even unconditional steps after a split, and require every arm
    /// to finish. A truncated scan is never a successful translation.
    fn post_test(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        (body, test, until): (&Lines, &str, bool),
        (depth, n): (u8, &mut usize),
        mut remaining: Option<u8>,
    ) -> Result<Exit> {
        let (mut dead, mut back) = (None, None);
        loop {
            b.step()?;
            let exit = self.block(b, scope, body, depth, n)?;
            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
            if exit.next != Next::Run {
                return Ok(Exit { next: exit.next, dead, back });
            }
            scope.outputs.check(test)?;
            let value = expr(b, test)?;
            let known = number(&value).ok().or_else(|| cases::settled(&b.shared, &b.guard, &value));
            if known.is_some_and(|x| (x != 0.) == until) || known.is_none() && past_end(b, &value, until) {
                return Ok(Exit { next: Next::Run, dead, back });
            }
            if remaining == Some(0) || known.is_none() && !b.shared.on {
                b.need(&value);
                return Err("dynamic loop condition".into());
            }
            if known.is_some() {
                remaining = remaining.map(|left| left - 1);
                continue;
            }
            let condition = if until { negated(&value) } else { value };
            let marks = ["forms", "symbols"].map(|key| b.data[key].as_array().map_or(0, Vec::len));
            let projection = self.projection.clone();
            let left = remaining.unwrap_or(8) - 1;
            let result = self.branch_with(b, scope, &condition, |ctx, b, scope, active| {
                if active {
                    ctx.post_test(b, scope, (body, test, until), (depth + 1, n), Some(left))
                } else {
                    Ok(Exit { next: Next::Run, dead: None, back: None })
                }
            });
            let exit = result.inspect_err(|_| {
                // Preserve only the passes that preceded the failed split.
                for (key, mark) in ["forms", "symbols"].into_iter().zip(marks) {
                    if let Some(list) = b.data[key].as_array_mut() {
                        list.truncate(mark);
                    }
                }
                self.projection = projection;
            })?;
            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
            return Ok(Exit { next: exit.next, dead, back });
        }
    }

    /// Partition the loop once, before a GET changes the remaining lengths.
    /// Joining after every pass would pair exhausted queues with later passes
    /// whenever the general condition solver cannot separate the two.
    fn read_records(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        runs: &[(String, Buffer, usize)],
        (var, body): (&str, &Lines),
        depth: u8,
        n: &mut usize,
    ) -> Result<Exit> {
        if depth > 40 {
            return Err("control nesting limit".into());
        }
        let (test, buffer, count) = runs.first().ok_or("parameter buffer")?;
        if runs.len() > 1 {
            b.step()?;
            return self.branch_with(b, scope, test, |context, b, scope, yes| {
                let left = if yes { &runs[..1] } else { &runs[1..] };
                context.read_records(b, scope, left, (var, body), depth + 1, n)
            });
        }
        scope.buffer.clone_from(buffer);
        let (mut dead, mut back) = (None, None);
        for k in 1..=*count {
            b.step()?;
            let k = k.to_string();
            b.vars.insert(var.to_owned(), k.clone());
            let exit = self.block(b, scope, body, depth, n)?;
            (dead, back) = (either(&b.shared, dead, exit.dead)?, either(&b.shared, back, exit.back)?);
            if exit.next != Next::Run {
                return Ok(Exit { next: exit.next, dead, back });
            }
            if b.vars.get(var) != Some(&k) {
                return Err("dynamic loop counter".into());
            }
        }
        b.vars.insert(var.to_owned(), (count + 1).to_string());
        Ok(Exit { next: Next::Run, dead, back })
    }

    /// Run both arms from the same state under their own tests, then join
    /// what they left. An arm that ends the script leaves the rest of it to
    /// the inputs of the other, wherever the condition is nested.
    pub(super) fn branch(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        test: &str,
        [yes, no]: [&Lines; 2],
        depth: u8,
        n: &mut usize,
    ) -> Result<Exit> {
        self.branch_with(b, scope, test, |context, b, scope, on| context.block(b, scope, if on { yes } else { no }, depth, n))
    }

    fn branch_with(
        &mut self,
        b: &mut Builder,
        scope: &mut Scope<'_>,
        test: &str,
        mut run: impl FnMut(&mut Self, &mut Builder, &mut Scope<'_>, bool) -> Result<Exit>,
    ) -> Result<Exit> {
        let shorter = (scope.role == "UISC").then(|| cases::simple_choice(&b.shared, test)).flatten();
        let test = shorter.as_deref().unwrap_or(test);
        // The loop bound may be fixed on just this arm of a finite
        // selector. Building the other arm could invent an impossible
        // coordinate stack and a spurious failure of DEL.
        if b.shared.limits.as_ref().is_some_and(|s| s.profile && !s.choices.is_empty())
            && let Some(x) = cases::settled(&b.shared, &b.guard, test)
        {
            return run(self, b, scope, x != 0.);
        }
        let live = prune::paths(b, scope, test);
        if let Some([on, off]) = live
            && (on == 0 || off == 0)
        {
            prune::keep(scope, on | off);
            return run(self, b, scope, on != 0);
        }
        let parent = b.guard.clone();
        let stacks = (scope.offsets.clone(), scope.paths.clone());
        let (queue, surface) = ((scope.buffer.clone(), scope.faces.clone()), b.surface.clone());
        let (cuts, opened) = (b.cuts.clone(), b.opened);
        let polygons = scope.polygons.clone();
        let mut unchanged = live.is_some();
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, test: &str, yes: bool| {
            b.vars.open_branch();
            b.guard = guard(&b.shared, &parent, test)?;
            // The paths partition the inputs. A repeated test selects its
            // own stack, including when undoing a conditional rotation.
            // Running DEL on the other stacks would invent an underflow
            // and leave contradictory paths for a later counted DEL.
            if let Some(at) = scope.paths.iter().position(|(when, _)| when == test) {
                scope.offsets = scope.paths.swap_remove(at).1;
                scope.paths.clear();
            } else if let Some([on, off]) = live {
                prune::keep(scope, if yes { on } else { off });
            }
            let incoming = unchanged.then(|| (scope.offsets.clone(), scope.paths.clone()));
            let group = scope.open.as_ref().map(|open| open.name.clone());
            let exit = run(context, b, scope, yes)?;
            // If neither arm changed its own coordinates, retain the original
            // partition. Rejoining subsets would repeatedly split every guard.
            unchanged = incoming.is_some_and(|(offsets, paths)| offsets == scope.offsets && paths == scope.paths);
            if polygons != scope.polygons {
                b.choose(test);
                return Err("conditional polygon operation".into());
            }
            if group.as_ref() != scope.open.as_ref().map(|open| &open.name) {
                b.choose(test);
                return Err("conditional group".into());
            }
            b.guard.clone_from(&parent);
            let left = std::mem::replace(&mut scope.offsets, stacks.0.clone());
            let paths = std::mem::replace(&mut scope.paths, stacks.1.clone());
            let buffer = (std::mem::replace(&mut scope.buffer, queue.0.clone()), std::mem::replace(&mut scope.faces, queue.1.clone()));
            let own = std::mem::replace(&mut b.surface, surface.clone());
            let open = std::mem::replace(&mut b.cuts, cuts.clone());
            Ok((exit, (left, paths), buffer, (own, open), b.vars.finish_branch()?))
        };
        // What stops one arm may be what the other never does.
        let mut arm = |context: &mut Self, b: &mut Builder, scope: &mut Scope<'_>, own: &str, yes: bool| {
            arm(context, b, scope, own, yes).inspect_err(|_: &String| b.need(test))
        };
        let begin = b.data["symbols"].as_array().map_or(0, Vec::len);
        let (on, stack, buffer, (surface, cuts), changes) = arm(self, b, scope, test, true)?;
        let middle = b.data["symbols"].as_array().map_or(0, Vec::len);
        let (off, other, other_buffer, (other_surface, other_cuts), other_changes) = arm(self, b, scope, &negated(test), false)?;
        join_captions(b, begin, middle)?;
        let ([dead, back], [dead_off, back_off]) = (on.under(&b.shared, test)?, off.under(&b.shared, &negated(test))?);
        let (dead, back) = (either(&b.shared, dead, dead_off)?, either(&b.shared, back, back_off)?);
        if on.next != Next::Run && off.next != Next::Run {
            // Whatever did not return has ended, and the other way round.
            return Ok(match back {
                Some(_) => Exit { next: Next::Return, dead, back: None },
                None => Exit { next: Next::End, dead: None, back: None },
            });
        }
        if on.next != Next::Run || off.next != Next::Run {
            let (stack, buffer, surface, cuts, changes) = if on.next != Next::Run {
                (other, other_buffer, other_surface, other_cuts, other_changes)
            } else {
                (stack, buffer, surface, cuts, changes)
            };
            (scope.offsets, scope.paths) = stack;
            b.cuts = cuts;
            (scope.buffer, scope.faces) = buffer;
            b.surface = surface;
            b.vars.apply(changes);
        } else {
            scope.faces = buffer.1.join(b, test, other_buffer.1, "conditional state change").inspect_err(|_| b.choose(test))?;
            let aligned = if b.in_pass { row_origins(&b.shared, test, &stack.1, &other.1).inspect_err(|_| b.choose(test))? } else { None };
            (scope.offsets, scope.paths) = match aligned {
                _ if unchanged => stacks,
                Some(paths) => paths,
                None => join_stacks(&b.shared, test, stack, other).inspect_err(|_| b.choose(test))?,
            };
            b.surface = b.shared.tint(test, surface, other_surface);
            b.cuts = cut::join_branch(b, opened, test, cuts, other_cuts)
                .ok_or("conditional cutting plane")
                .inspect_err(|_| b.choose_cut(test))?;
            scope.buffer = Buffer::join(b, test, buffer.0, other_buffer.0).inspect_err(|_| b.choose(test))?;
            b.vars.join_branches(&b.shared, test, changes, other_changes).inspect_err(|_| b.choose(test))?;
        }
        if let Some(gone) = either(&b.shared, dead.clone(), back.clone())? {
            b.guard = guard(&b.shared, &parent, &negated(&gone))?;
        }
        Ok(Exit { next: Next::Run, dead, back })
    }
}

#[test]
fn coordinate_ranges_distinguish_exclusive_values_from_overlapping_guards() {
    let shared = Shared { on: true, ..Shared::default() };
    let choice = Band::read("(Side)=(4)").unwrap();
    let left = shared.named("and(Present,(Side)=(5))".into(), 0).unwrap();
    assert!(choice.excludes(&shared, &format!("or({left},(Side)=(6))"), &mut 64));
    for guard in
        ["(Side)=(4)", "(Other)=(5)", "or((Side)=(5),Present)", "not((Side)=(5))", "(abs((Side)-(4.5)))<(1)", "(Side)=(4.00000000001)"]
    {
        assert!(!choice.excludes(&shared, guard, &mut 64), "{guard}");
    }
    assert!(Band::read("(Side)=(Limit)").is_none());
    assert!(!choice.excludes(&shared, &left, &mut 0));
}

#[test]
fn coordinate_ranges_stack_each_exact_choice_at_most_once() {
    let shared = Shared { on: true, ..Shared::default() };
    let mut state = (vec![Frame::default()], Paths::new());
    for side in 1..=5 {
        let test = format!("(Side)=({side})");
        let mut moved = state.clone();
        let mut offset = Frame::default();
        offset.at[0] = format!("Offset_{side}");
        moved.0.push(offset.clone());
        for (_, stack) in &mut moved.1 {
            stack.push(offset.clone());
        }
        state = join_stacks(&shared, &test, moved, state).unwrap();
    }
    assert_eq!(state.1.len(), 2);
    assert!(state.1.iter().any(|(_, stack)| stack.len() == 1));
    let (_, shifted) = state.1.iter().find(|(_, stack)| stack.len() == 2).unwrap();
    let names = shared.reads(vec![&shifted[1].at[0]]);
    for side in 1..=5 {
        assert!(names.contains(&format!("Offset_{side}")), "{names:?}");
    }
}

#[test]
fn polygon_scope_coordinate_paths_require_identical_state_and_a_fresh_handle_per_opening() {
    let entry = Entry::default();
    let mut scope = Scope::new(&entry, "3DSC", Frame::default());
    scope.paths = vec![("Flag".into(), vec![Frame::default(); 2]), ("not(Flag)".into(), vec![Frame::default()])];
    let stacks = scope.paths.clone();
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("distance".into(), "if(Flag,1,2)".into());
    let run = |b: &mut Builder, scope: &mut Scope<'_>, code: &str| common_polygon_operation(b, scope, &op(code), code);
    let open = r#"ch = initaddonscope("PolyOperations", "", "")"#;
    assert!(run(&mut b, &mut scope, open).unwrap());
    let first = b.vars["ch"].clone();
    let before = scope.polygons.clone();
    let prepare = |value: &str| format!(r#"preparefunction ch, "OffsetParams", "", 1, {value}"#);
    for arg in ["nTr()", "NSP", "Get(1)", "use(1)"] {
        assert!(!run(&mut b, &mut scope, &prepare(arg)).unwrap());
    }
    let error = run(&mut b, &mut scope, &prepare("distance")).unwrap_err();
    assert!(error.contains("conditional polygon operation"), "{error}");
    assert!(scope.polygons == before && scope.paths == stacks);
    assert_eq!(b.vars["ch"], first);
    assert_eq!(b.guard, None);
    assert!(run(&mut b, &mut scope, "closeaddonscope ch").unwrap());
    assert!(run(&mut b, &mut scope, open).unwrap());
    assert_ne!(b.vars["ch"], first);
}

#[test]
fn polygon_scope_coordinate_paths_charge_all_attempts_before_publishing_the_handle() {
    let entry = Entry::default();
    let mut scope = Scope::new(&entry, "2DSC", Frame::default());
    scope.paths = ["Flag", "not(Flag)"].map(|s| (s.to_owned(), vec![Frame::default()])).into();
    let mut b = Builder::new();
    b.limit = 1;
    let code = r#"ch = initaddonscope("PolyOperations", "", "")"#;
    let error = common_polygon_operation(&mut b, &mut scope, &op(code), code).unwrap_err();
    assert!(error.contains("operation limit"), "{error}");
    assert!(!b.vars.contains_key("ch"));
    assert!(scope.polygons == polyops::Channel::default());
    assert_eq!(b.guard, None);
}

#[test]
fn coordinate_variables_restart_at_each_origin_and_only_commit_the_last_statement() {
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let entry = Entry::default();
    let mut scope = Scope::new(&entry, "2DSC", Frame::default());
    scope.paths = ["Flag", "not(Flag)"].map(|s| (s.to_owned(), vec![Frame::default()])).into();
    let mut b = Builder::new();
    b.vars.insert("width".to_owned(), "900".to_owned());
    b.vars.insert("pen".to_owned(), "3".to_owned());
    b.vars.open_branch();
    b.vars.insert("pen".to_owned(), "4".to_owned());
    let mut runs = 0;
    context
        .each_path(&mut b, &mut scope, |_, b, _| {
            assert_eq!(b.vars["width"], "900");
            assert_eq!(b.vars["pen"], "4");
            assert!(!b.vars.contains_key("local"));
            runs += 1;
            b.vars.insert("local".to_owned(), runs.to_string());
            b.vars.remove("pen");
            if runs == 1 {
                b.vars.insert("width".to_owned(), "700".to_owned());
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(runs, 2);
    assert_eq!(b.vars["width"], "900");
    assert_eq!(b.vars["local"], "2");
    assert!(!b.vars.contains_key("pen"));
    let changes = b.vars.finish_branch().unwrap();
    assert_eq!(changes["width"].as_deref(), Some("900"));
    assert_eq!(changes["local"].as_deref(), Some("2"));
    assert_eq!(changes["pen"], None);
    assert_eq!(b.vars["pen"], "3");
    assert!(!b.vars.contains_key("local"));
}

#[test]
fn coordinate_ranges_fixed_extra_offset_preserves_every_pop_depth() {
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let entry = Entry::default();
    let mut scope = Scope::new(&entry, "3DSC", Frame::default());
    scope.offsets.resize(4, Frame::default());
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("layers".into(), "if(Flag,1,2)".into());
    assert!(!context.pop_counted(&mut b, &mut scope, "layers+Other").unwrap());
    assert!(!context.pop_counted(&mut b, &mut scope, "layers+get(1)").unwrap());
    assert!(context.pop_counted(&mut b, &mut scope, "layers + 1").unwrap());
    let mut depths = scope.paths.iter().map(|(_, stack)| stack.len()).collect::<Vec<_>>();
    depths.sort_unstable();
    assert_eq!(depths, [1, 2]);
}

#[test]
fn coordinate_ranges_pop_independent_counts_without_dropping_a_prefix() {
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let entry = Entry::default();
    let mut scope = Scope::new(&entry, "2DSC", Frame::default());
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("moves".into(), "if(A,if(B,0,1),if(B,2,3))".into());
    // Five depths and four independent pop counts produce twenty
    // alternatives but only eight distinct stack depths.
    for depth in 4..=8 {
        let stack = (0..depth)
            .map(|i| {
                let mut frame = Frame::default();
                frame.at[0] = (i * 100).to_string();
                frame
            })
            .collect();
        scope.paths.push((format!("(Position)=({depth})"), stack));
    }
    assert!(context.pop_counted(&mut b, &mut scope, "moves").unwrap());
    scope.paths.sort_by_key(|(_, stack)| stack.len());
    assert_eq!(scope.paths.len(), 8);
    for (i, (_, stack)) in scope.paths.iter().enumerate() {
        assert_eq!(stack.len(), i + 1);
        assert_eq!(stack[i].at[0], (i * 100).to_string());
    }
}

#[test]
fn coordinate_ranges_repeated_offsets_keep_only_reachable_stack_depths() {
    let shared = Shared { on: true, ..Shared::default() };
    let mut state = (vec![Frame::default()], Paths::new());
    // At most one of the offsets can be selected. A value between all
    // the bands must still leave the original origin on the stack.
    for level in [0, 12, 24, 36] {
        let test = if level == 0 { "(abs(Position))<(0.02)".into() } else { format!("(abs((Position)-({level})))<(0.02)") };
        let mut shifted = state.clone();
        let mut start = Frame::default();
        start.at[0] = format!("Shift_{level}");
        shifted.0.push(start.clone());
        for (_, stack) in &mut shifted.1 {
            stack.push(start.clone());
        }
        state = join_stacks(&shared, &test, shifted, state).unwrap();
    }
    let mut depths = state.1.iter().map(|(_, stack)| stack.len()).collect::<Vec<_>>();
    depths.sort_unstable();
    assert_eq!(depths, [1, 2]);
    let (_, shifted) = state.1.iter().find(|(_, stack)| stack.len() == 2).unwrap();
    let read = shared.reads(vec![&shifted[1].at[0]]);
    for name in ["Position", "Shift_0", "Shift_12", "Shift_24", "Shift_36"] {
        assert!(read.contains(name), "{read:?}");
    }
}

#[test]
fn branch_cut_pair_repeated_closures_need_a_pure_invariant_condition() {
    let mut b = Builder::new();
    for (name, value) in [("i", "1"), ("n", "Count"), ("style", "Style"), ("straight", "2"), ("nsp", "3")] {
        b.vars.insert(name.into(), value.into());
    }
    let body = |test: &str| [(1, "cutend".into()), (2, format!("IF {test} THEN")), (3, "cutend".into()), (4, "endif".into())];
    assert!(repeated_cut(&b, &body("n = 3 AND style=straight"), "i").is_some());
    for test in ["i=1", "n=3 and I=1", "style=i", "nsp=3", "get(1)", "style[1]=2", "unknown", "n=3 or i=1"] {
        assert!(repeated_cut(&b, &body(test), "i").is_none(), "{test}");
    }
    let mut other = body("n=3");
    other[2].1 = "block 1,1,1".into();
    assert!(repeated_cut(&b, &other, "i").is_none());
}

#[test]
fn coordinate_ranges_keep_overlapping_or_independent_offsets() {
    let shared = Shared::default();
    let first = "(abs(A))<(1)";
    let prior = || vec![(first.into(), vec![Frame::default(); 2]), (negated(first), vec![Frame::default()])];
    for test in ["(abs((A)-(1.5)))<(1)", "(abs((B)-(9)))<(1)", "(abs((A)-(9)))<(Tolerance)", "not((abs((A)-(9)))<(1))"] {
        let mut yes = prior();
        for (_, stack) in &mut yes {
            stack.push(Frame::default());
        }
        let (_, paths) = join_stacks(&shared, test, (vec![], yes), (vec![], prior())).unwrap();
        assert!(paths.iter().any(|(_, stack)| stack.len() == 3), "{test}");
    }
}

#[test]
fn placed_reveal_offset_needs_one_candidate_in_a_cutting_section() {
    let loaded = Loaded::default();
    let held = ["Input_lip", "Input_lining"].map(str::to_owned).into();
    loaded.program("plan", "2DSC", "gap = WIDO_SILL - Lip\nwallhole 3, 1").unwrap();
    loaded.program("body", "3DSC", "offset = WIDO_SILL - Lining").unwrap();
    assert_eq!(loaded.cut_offset(&held), None);
    loaded.program("cut", "3DSC", "gap = WIDO_SILL - Lip\nwallniche 3, 1").unwrap();
    assert_eq!(loaded.cut_offset(&held).as_deref(), Some("Input_lip"));
    loaded.program("more", "3DSC", "gap = Lining + WIDO_SILL\nwallhole 3, 1").unwrap();
    assert_eq!(loaded.cut_offset(&held), None);
}

#[test]
fn placed_reveal_offset_keeps_the_other_cut_and_source_geometry() {
    use crate::convert::search::{Found, restore_offset};
    let loaded = Loaded::default();
    loaded.program("cut", "3DSC", "depth = WIDO_SILL - Lip\nwallniche 3, 1").unwrap();
    let draw = |held: BTreeSet<String>| -> Result<Found> {
        let mut builder = Builder::new();
        builder.input("Width", "length", json!(900))?;
        let end = if held.contains("Input_lip") {
            "((Face)+(20))+(180)"
        } else {
            builder.input("Input_lip", "length", json!(40))?;
            "((Face)+(20))+((max(0.001,(0.22)-((Input_lip / 1000))))*1000)"
        };
        builder.data["forms"] = json!([
            {"cuts":"host","void":true,"to":"Width","visible":"Width > 700"},
            {"cuts":"host","void":true,"sketch":[{"start":["0","Face"],"end":["0",end]}]}
        ]);
        builder.data["symbols"] = json!([{"text":"Panel"}]);
        Ok(Found {
            builder,
            attempt: Attempt { dialog: false, depth: "0".into(), stored: false, stopped: [false; 2] },
            notes: Vec::new(),
            held,
        })
    };
    for fault in 0..8 {
        let mut found = draw(["Input_lip".to_string()].into()).unwrap();
        let run = |held| {
            let mut next = draw(held)?;
            match fault {
                1 => next.builder.data["forms"][0]["visible"] = json!("Width > 800"),
                2 => next.builder.data["forms"][1]["sketch"][0]["end"][1] = json!("Face + 245 - Input_lip"),
                3 => next.builder.data["symbols"][0]["text"] = json!("Changed"),
                4 => next.attempt.stopped[1] = true,
                5 => next.attempt.stored = true,
                6 => next.attempt.dialog = true,
                7 => next.builder.data["parameters"][0]["value"] = json!(800),
                _ => {}
            }
            Ok(next)
        };
        assert_eq!(restore_offset(&run, &mut found, &loaded).is_some(), fault == 0);
        assert_eq!(found.builder.used().contains("Input_lip"), fault == 0);
        assert!(found.builder.used().contains("Width"));
    }
}

#[test]
fn plan_switches_read_called_sections_once_and_ignore_master_and_model_names() {
    let loaded = Loaded::default();
    let source = "x = Side + Frame + Panels + Width + Alone\ny = SIDE + Frame + Panels + Width ! Alone";
    for _ in 0..2 {
        loaded.program("macro", "2DSC", source).unwrap();
    }
    loaded.program("part", "1DSC", "x = Frame").unwrap();
    loaded.program("part", "3DSC", "x = Panels").unwrap();
    let names = ["side", "frame", "panels", "width", "alone", "absent"].map(|n| format!("Input_{n}"));
    let selected = loaded.plan_switches(BTreeSet::from(names));
    assert_eq!(selected, BTreeSet::from(["Input_side", "Input_width"].map(str::to_owned)));
}

#[test]
fn coordinate_paths_merge_identical_alternatives_without_growing_the_guards() {
    let shared = Shared::default();
    let paths = vec![("Side".into(), vec![Frame::default(); 2]), (negated("Side"), vec![Frame::default()])];
    let state = (Vec::new(), paths);
    let joined = join_stacks(&shared, "Unrelated", state.clone(), state.clone()).unwrap();
    assert!(joined == state);
}

#[test]
fn coordinate_overflow_excludes_a_turn_only_when_the_same_input_forbids_it() {
    let shared = Shared { on: true, ..Shared::default() };
    let turn = "and((if(and(Flip,1),180,0))>(89.9999),(if(and(Flip,1),180,0))<(270.0001))";
    let angle = shared.named(turn.into(), 0).unwrap();
    for (flag, impossible) in [("Flip", true), ("Other", false)] {
        let mut paths: Paths = (1..=8).map(|i| (format!("(Side)=({i})"), vec![Frame::default(); i])).collect();
        let ninth = format!("and((Side)=(9),and(not(and({flag},1)),{angle}))");
        paths.push((ninth, vec![Frame::default(); 9]));
        let result = collapse(&shared, paths);
        if impossible {
            let (_, kept) = result.unwrap();
            assert_eq!(kept.len(), 8);
            assert!(kept.iter().all(|(_, stack)| stack.len() <= 8));
        } else {
            assert_eq!(result.err().as_deref(), Some("conditional coordinate limit"));
        }
    }
}

#[test]
fn coordinate_overflow_selects_plan_axes_and_retains_the_turn_before_a_pop() {
    let shared = Shared { on: true, ..Shared::default() };
    let mut paths: Paths = (1..=9).map(|i| (format!("(Side)=({i})"), vec![Frame::default(); i.max(2)])).collect();
    for (i, (_, stack)) in paths.iter_mut().take(2).enumerate() {
        stack[0].plan_transform("rot2", &[format!("Earlier_{i}")]).unwrap();
        stack[1].plan_transform("rot2", &[format!("Turn_{i}")]).unwrap();
    }
    for factors in [["1", "-1"], ["2", "2"]] {
        let mut changed = paths.clone();
        changed[0].1[1].plan_transform("mul2", &factors.map(str::to_owned)).unwrap();
        assert_eq!(collapse(&shared, changed).err().as_deref(), Some("conditional coordinate limit"));
    }
    let (_, mut kept) = collapse(&shared, paths).unwrap();
    assert_eq!(kept.len(), 8);
    let (_, stack) = &mut kept[0];
    let frame = stack.pop().unwrap();
    assert_eq!(frame.baseline("0", &shared).unwrap(), "if((Side)=(2),Turn_1,Turn_0)");
    for coordinate in &frame.point("1", "0", "0")[..2] {
        let names = shared.reads(vec![coordinate]);
        assert!(names.contains("Turn_0") && names.contains("Turn_1") && names.contains("Side"));
    }
    assert_eq!(stack.pop().unwrap().baseline("0", &shared).unwrap(), "if((Side)=(2),Earlier_1,Earlier_0)");
}

#[test]
fn coordinate_overflow_keeps_the_pivot_and_angle_of_each_model_turn_together() {
    let shared = Shared { on: true, ..Shared::default() };
    let mut paths: Paths = (1..=9).map(|i| (format!("(Side)=({i})"), vec![Frame::default(); i.max(2)])).collect();
    for (i, (_, stack)) in paths.iter_mut().take(2).enumerate() {
        let mut frame = Frame::default();
        frame.at[1] = format!("Pivot_{i}");
        frame.model_transform("rotx", &[format!("Pitch_{i}")]).unwrap();
        stack[0] = frame.clone();
        frame.at[1] = format!("Offset_{i}");
        frame.model_transform("rotz", &[format!("Yaw_{i}")]).unwrap();
        stack[1] = frame;
    }
    for op in ["roty", "mulz"] {
        let mut changed = paths.clone();
        let frame = &mut changed[0].1[1];
        frame.transforms.pop();
        frame.model_transform(op, &["Other".into()]).unwrap();
        assert_eq!(collapse(&shared, changed).err().as_deref(), Some("conditional coordinate limit"));
    }
    for missing in [0, 1] {
        let mut optional = paths.clone();
        optional[missing].1[1].transforms.pop();
        let (_, merged) = collapse(&shared, optional).unwrap();
        assert_eq!(merged.len(), 8);
        let stack = &merged[0].1;
        assert_eq!(stack.len(), 2);
        assert_eq!(stack[0].transforms, stack[1].transforms[..1]);
        let extra = &stack[1].transforms[1]["turn"];
        for side in [0, 1] {
            let active = side != missing;
            let read = |s: &Value| {
                openarchistudio_oas::formula::eval(s.as_str().unwrap(), &mut |name| match name {
                    "Side" => Ok((side + 1) as f64),
                    _ if active && name == format!("Offset_{side}") => Ok(40.),
                    _ if active && name == format!("Yaw_{side}") => Ok(-30.),
                    _ => Err(name.to_owned()),
                })
                .unwrap()
            };
            assert_eq!(read(&extra["origin"][1]), if active { 40. } else { 0. });
            assert_eq!(read(&extra["degrees"]), if active { -30. } else { 0. });
        }
    }
    let (_, mut kept) = collapse(&shared, paths).unwrap();
    assert_eq!(kept.len(), 8);
    let (_, stack) = &mut kept[0];
    let after = stack.pop().unwrap();
    let before = stack.pop().unwrap();
    assert_eq!(before.transforms.len(), 1);
    assert_eq!(after.transforms.len(), 2);
    assert_eq!(before.transforms[0], after.transforms[0]);
    for (side, delta) in [(1., 0.), (2., 1.)] {
        let read = |s: &str| {
            openarchistudio_oas::formula::eval(s, &mut |name| match name {
                "Side" => Ok(side),
                "Pivot_0" => Ok(40.),
                "Pivot_1" => Ok(41.),
                "Offset_0" => Ok(65.),
                "Offset_1" => Ok(66.),
                "Pitch_0" => Ok(-20.),
                "Pitch_1" => Ok(-19.),
                "Yaw_0" => Ok(85.),
                "Yaw_1" => Ok(86.),
                _ => Err(name.to_owned()),
            })
            .unwrap()
        };
        let turns = &after.transforms;
        assert_eq!(read(&before.at[1]), 40. + delta);
        assert_eq!(read(&after.at[1]), 65. + delta);
        assert_eq!(read(turns[0]["turn"]["origin"][1].as_str().unwrap()), 40. + delta);
        assert_eq!(read(turns[0]["turn"]["degrees"].as_str().unwrap()), -20. + delta);
        assert_eq!(read(turns[1]["turn"]["origin"][1].as_str().unwrap()), 65. + delta);
        assert_eq!(read(turns[1]["turn"]["degrees"].as_str().unwrap()), 85. + delta);
    }
}

#[test]
fn coordinate_paths_merge_only_translations_and_keep_the_popped_frame() {
    let mut paths: Paths = (1..=9).map(|i| (format!("(Side)=({i})"), vec![Frame::default(); i.max(2)])).collect();
    paths[0].1[0].at[0] = "Left".into();
    paths[1].1[0].at[0] = "Right".into();
    paths[0].1[1].at[1] = "Top".into();
    paths[1].1[1].at[1] = "Bottom".into();
    let mut rotated = paths.clone();
    rotated[0].1[0].axes[0][0] = -1.;
    assert_eq!(collapse(&Shared::default(), rotated).err().as_deref(), Some("conditional coordinate limit"));
    let (_, mut merged) = collapse(&Shared::default(), paths).unwrap();
    assert_eq!(merged.len(), 8);
    let (guard, stack) = &mut merged[0];
    assert_eq!(guard.as_str(), "or((Side)=(1),(Side)=(2))");
    assert_eq!(stack.pop().unwrap().at[1], "if((Side)=(2),Bottom,Top)");
    assert_eq!(stack.pop().unwrap().at[0], "if((Side)=(2),Right,Left)");
}

#[test]
fn placement_worker_bounds_preserve_alternatives_and_forward_jumps_at_each_depth() {
    let source = "IF a then\nfor n=1 to 3\nif b then GOTO 10\nnext n\nelse\nx=2\nendif\n10:\nend";
    let p = Program::read(source).unwrap();
    let top = &p.lines;
    for _ in 0..2 {
        for (index, (n, code)) in top.iter().enumerate() {
            let name = op(code);
            if !matches!(name.as_ref(), "if" | "for") {
                continue;
            }
            let rest = &top[index + 1..];
            let found = p.labels.bounds(top, &top[index], rest, &name).unwrap();
            assert_eq!((found.close, found.alternative), end(rest, &name).unwrap(), "line {n}");
            assert!(found.jumps);
            if index == 0 {
                assert!(found.alternative.is_some());
                assert!(passed(*n, code, rest, found).is_some());
                // A shorter invocation has the same end but cannot reach the target label.
                assert!(passed(*n, code, &rest[..=found.close], found).is_none());
            }
        }
        assert_eq!(p.labels.bounds.borrow().len(), 3);
    }
}

#[test]
fn placement_worker_bounds_never_reuse_the_original_for_a_rewrite_or_incomplete_block() {
    let p = Program::read("if a then\nx=3\nendif\nend").unwrap();
    let top = &p.lines;
    let normal = p.labels.bounds(top, &top[0], &top[1..], "if").unwrap();
    assert_eq!(normal, Bounds { close: 1, alternative: None, jumps: false });
    let altered = [(1, "if a then".into()), (2, "goto 20".into()), (3, "else".into()), (3, "endif".into())];
    let other = p.labels.bounds(top, &altered[0], &altered[1..], "if").unwrap();
    assert_eq!(other, Bounds { close: 2, alternative: Some(1), jumps: true });
    assert_eq!(p.labels.bounds(top, &top[0], &top[1..2], "if").unwrap_err(), "unterminated if");
    assert_eq!(p.labels.bounds(top, &top[0], &top[1..], "if").unwrap(), normal);
}

#[test]
fn placement_programs_reuse_the_source_but_keep_only_current_dependencies() {
    let first = Loaded::with_reviews(Some(Reviews::default()));
    let code = "block Width, width, 1";
    let body = first.program("Body.gsm", "3DSC", code).unwrap();
    first.program("Optional.gsm", "3DSC", "block Extra,1,1").unwrap();
    first.settled.replace(Some(BTreeSet::from(["old".to_owned()])));
    let second = Loaded::with_reviews(first.into_reviews());
    assert!(second.settled.borrow().is_none() && second.words.borrow().is_empty());
    let reused = second.program("Body.gsm", "3DSC", code).unwrap();
    assert!(std::rc::Rc::ptr_eq(&body, &reused));
    assert_eq!(*second.words.borrow(), BTreeSet::from(["block", "width"].map(str::to_owned)));
    let third = Loaded::with_reviews(second.into_reviews());
    let changed = third.program("Body.gsm", "3DSC", "block Height,1,1").unwrap();
    assert!(!std::rc::Rc::ptr_eq(&body, &changed));
    assert_eq!(*third.words.borrow(), BTreeSet::from(["block", "height"].map(str::to_owned)));
}

#[test]
fn placement_programs_read_new_sections_normally_after_the_cache_limit() {
    let first = Loaded::with_reviews(Some(Reviews::default()));
    for i in 0..128 {
        first.program(&format!("{i}.gsm"), "3DSC", &format!("block {i},1,1")).unwrap();
    }
    let code = "block Remaining,1,1";
    let last = first.program("Next.gsm", "3DSC", code).unwrap();
    let second = Loaded::with_reviews(first.into_reviews());
    let read = second.program("Next.gsm", "3DSC", code).unwrap();
    assert!(!std::rc::Rc::ptr_eq(&last, &read));
    assert!(second.words.borrow().contains("remaining"));
    assert!(Loaded::with_reviews(None).into_reviews().is_none());
}

#[test]
fn open_array_copies_keep_cells_written_after_an_early_return() {
    let mut vars = Variables::default();
    let shared = Shared::default();
    vars.insert("array:rows".into(), "0".into());
    vars.insert("rows[1]".into(), "1".into());
    let short = vars.values.clone();
    vars.insert("rows[2]".into(), "2".into());
    vars.rejoin(&shared, "Flip", &short);
    assert_eq!(vars.get("rows[2]").map(String::as_str), Some("if(Flip,0,2)"));
    assert_eq!(vars.get("open:rows").map(String::as_str), Some("if(Flip,1,2)"));
}

#[test]
fn conditional_columns_keep_both_dimensions_of_an_optional_table() {
    let mut b = Builder::new();
    b.vars.insert("array:rows".into(), "0,0".into());
    let assigned = Changes::from([
        ("array:rows".into(), Some("0,2".into())),
        ("rows[1][1]".into(), Some("4".into())),
        ("rows[1][2]".into(), Some("8".into())),
    ]);
    b.vars.join_branches(&b.shared, "Flip", assigned, Changes::new()).unwrap();
    assert_eq!(expr::rhs(&b, "vardim1(rows)").unwrap(), "if(Flip,1,0)");
    assert_eq!(expr::rhs(&b, "vardim2(rows)").unwrap(), "if(Flip,2,0)");
    assert_eq!(b.vars["rows[1][2]"], "if(Flip,8,0)");
    assert!(cells::spread(&mut b, "rows").is_err());
    assert!(Binding::read(&mut b, "rows").is_err());
    assert!(Binding::Number("1".into()).set(&mut b.vars, "rows[1][2]".into()).is_err());
    Binding::Array("0,3".into(), None, Vec::new()).set(&mut b.vars, "rows".into()).unwrap();
    assert_eq!(expr::rhs(&b, "vardim2(rows)").unwrap(), "3");
    assert!(!b.vars.contains_key("rows[1][2]"));
}

#[test]
fn conditional_columns_refuse_a_populated_growing_table_or_a_different_rank() {
    for (before, after) in [("0,0", "0,2"), ("0", "0,2"), ("0,2", "0,3")] {
        let mut b = Builder::new();
        b.vars.insert("array:rows".into(), before.into());
        b.vars.insert("rows[1][3]".into(), "7".into());
        let changed = Changes::from([("array:rows".into(), Some(after.into()))]);
        let error = b.vars.join_branches(&b.shared, "Flip", Changes::new(), changed).unwrap_err();
        assert_eq!(error, "conditional text or array declaration");
    }
}

#[test]
fn branch_search_placed_profile_keeps_a_repeated_size_limit_in_one_expression() {
    let shared = Shared { on: true, ..Shared::default() };
    let first = shared.named("if((Span)<(Minimum),Minimum,Span)".to_owned(), 0).unwrap();
    let test = format!("({first})<(Minimum)");
    assert!(repeated_clamp(&shared, &test, "Minimum", &first));
    assert!(!repeated_clamp(&shared, &test, "Other", &first));
    assert!(!repeated_clamp(&shared, &format!("({first})>(Minimum)"), "Minimum", &first));
    assert!(!repeated_clamp(&shared, "(Other)<(Minimum)", "Minimum", &first));
}

#[test]
fn branch_search_placed_profile_search_stops_at_the_last_position_and_nowhere_else() {
    let mut shared = Shared::default();
    let mut limits = crate::convert::InputLimits { profile: true, ..Default::default() };
    for key in ["Input_left", "Input_right"] {
        limits.choices.insert(key.into(), vec![1., 2., 3.]);
    }
    shared.use_limits(Some(limits.into()));
    let first = continue_search(&shared, &None, "if(Input_left=2,4,1)", 1., 4.);
    assert_eq!(first.as_deref(), Some("not(Input_left=2)"));
    let next = |counter| continue_search(&shared, &first, counter, 2., 4.);
    assert_eq!(next("if(not(Input_left=2),if(Input_right=1,4,2),2)").as_deref(), Some("not(Input_right=1)"));
    assert_eq!(next("if(not(Input_left=2),4,2)").as_deref(), Some("0"));
    assert!(next("if(Input_right=1,3,2)").is_none());
    assert!(next("if(Input_right=1,5,2)").is_none());
    assert!(next("if(Input_right=1,1,2)").is_none());
    assert!(next("if(Other,4,2)").is_none());
    assert!(next("if(Input_right=1,4,Other)").is_none());
}

#[test]
fn branch_search_placed_profile_ranks_only_settings_of_recovered_counts() {
    let source = "allowance = (bars-1)*rail*(pattern=4)\n\
                  lock 'rail','flange'\n\
                  if GLOB_MODPAR_NAME='Bars' or GLOB_MODPAR_NAME='Panel' then update=1\n\
                  span=(tiers+1)*unrelated";
    let loaded = Loaded::default();
    loaded.program("Frame.gsm", "VLSC", source).unwrap();
    let mut b = Builder::new();
    b.input("Input_bars", "integer", json!(6)).unwrap();
    b.input("Input_tiers", "integer", json!(2)).unwrap();
    let names = BTreeMap::from([
        ("rail".into(), true),
        ("flange".into(), true),
        ("pattern".into(), false),
        ("panel".into(), false),
        ("unrelated".into(), true),
    ]);
    let found = loaded.row_profiles(&b, &BTreeSet::from(["Input_bars".to_owned()]), &names);
    assert_eq!(found, ["Input_rail", "Input_flange", "Input_panel", "Input_pattern"]);
}
