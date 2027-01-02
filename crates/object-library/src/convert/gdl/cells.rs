//! Cells of a list that the inputs choose. Read, one is each cell the index may come to, under the test that it does. Written,
//! each of them is the new value or what it was.
use super::*;

/// Stands around a formula inside a name, in place of the index it gives.
pub(super) const INDEX: char = '\u{5}';
/// How long a list is, where that is up to the inputs. It may have more cells than that.
pub(super) const OPEN: &str = "open:";
/// The most cells one index chooses from.
const MOST: usize = 64;

/// What stands before the first index left to the inputs, its formula, and what stands after.
fn opened(name: &str) -> Option<(&str, &str, &str)> {
    let (head, rest) = name.split_once(INDEX)?;
    let (formula, tail) = rest.split_once(INDEX)?;
    Some((head, formula, tail))
}

/// Keep explicit choices while they fit. Beyond that only the two
/// extrema survive. They prove a bound, not a choice between two values.
#[derive(Clone)]
struct Values {
    points: BTreeSet<i64>,
    between: bool,
}

impl Values {
    fn exact(points: impl Into<BTreeSet<i64>>) -> Self {
        Self { points: points.into(), between: false }
    }

    fn zero_possible(&self) -> bool {
        self.points.contains(&0)
            || (self.between && self.points.first().is_some_and(|x| *x < 0) && self.points.last().is_some_and(|x| *x > 0))
    }

    // The extrema of a sum, difference, product, min or max occur
    // at endpoints. The same goes for rounding a quotient if the
    // denominator cannot cross zero.
    fn each(&self, other: &Self, f: fn(i64, i64) -> i64) -> Option<Self> {
        if self.points.len() * other.points.len() > 4096 {
            return None;
        }
        let points = self.points.iter().flat_map(|x| other.points.iter().map(|y| f(*x, *y))).collect::<BTreeSet<_>>();
        // Native scalar expressions use f64. Do not rely on exact integer
        // arithmetic outside its consecutive integer range.
        if points.iter().any(|x| x.unsigned_abs() > 1 << 53) {
            return None;
        }
        Some(Self { points, between: self.between || other.between })
    }
}

/// The whole numbers a formula may come to, or a conservative interval.
fn come(shared: &Shared, formula: &str, known: &mut BTreeMap<String, Values>, depth: usize) -> Option<Values> {
    if let Ok(x) = number(formula) {
        return (x.fract() == 0. && x.abs() <= 65536.).then(|| Values::exact([x as i64]));
    }
    if depth > 256 {
        return None;
    }
    if let Some(found) = known.get(formula) {
        return Some(found.clone());
    }
    let pair = |known: &mut BTreeMap<String, Values>, a: &str, b: &str| {
        Some((come(shared, a, known, depth + 1)?, come(shared, b, known, depth + 1)?))
    };
    let mut found = if algebra::is_test(formula) {
        Values::exact([0, 1])
    } else if let Some(inner) = algebra::inner(formula) {
        come(shared, inner, known, depth + 1)?
    } else if let Some((a, op, b)) = algebra::sides(formula) {
        let (a, b) = pair(known, a, b)?;
        match op {
            "+" => a.each(&b, |x, y| x + y)?,
            "-" => a.each(&b, |x, y| x - y)?,
            "*" => a.each(&b, i64::saturating_mul)?,
            // Divisibility at both endpoints does not prove that the
            // values in between give integers.
            "/" if !a.between && !b.between && !b.zero_possible() && a.points.iter().all(|x| b.points.iter().all(|y| x % y == 0)) => {
                a.each(&b, |x, y| x / y)?
            }
            _ => return None,
        }
    } else if let Some((call, parts)) = formula.strip_suffix(')').and_then(|f| f.split_once('(')) {
        match (call, arguments(parts).ok()?.as_slice()) {
            ("if", [test, a, b]) => {
                if let Some(condition) = known.get(*test)
                    && !condition.between
                    && condition.points.len() == 1
                {
                    let arm = if condition.points.contains(&0) { b } else { a };
                    come(shared, arm, known, depth + 1)?
                } else {
                    let (mut both, other) = pair(known, a, b)?;
                    both.points.extend(other.points);
                    both.between |= other.between;
                    both
                }
            }
            ("round" | "rounddown" | "roundup", [a]) => match come(shared, a, known, depth + 1) {
                Some(found) => found,
                None => {
                    let (a, _, b) = algebra::sides(algebra::inner(a).unwrap_or(a)).filter(|(_, op, _)| *op == "/")?;
                    let (a, b) = pair(known, a, b)?;
                    if b.zero_possible() {
                        return None;
                    }
                    // Match the native formula evaluator, including ties
                    // and negative values. Integer division truncates instead.
                    match call {
                        "round" => a.each(&b, |x, y| (x as f64 / y as f64).round() as i64)?,
                        "roundup" => a.each(&b, |x, y| (x as f64 / y as f64).ceil() as i64)?,
                        _ => a.each(&b, |x, y| (x as f64 / y as f64).floor() as i64)?,
                    }
                }
            },
            ("min" | "max", [a, b]) => {
                let (a, b) = pair(known, a, b)?;
                a.each(&b, if call == "min" { i64::min } else { i64::max })?
            }
            _ => return None,
        }
    } else {
        let named = shared.formula(formula)?;
        come(shared, &named, known, depth + 1)?
    };
    if found.between || found.points.len() > MOST {
        found.between = true;
        found.points = BTreeSet::from([*found.points.first()?, *found.points.last()?]);
    }
    known.insert(formula.to_owned(), found.clone());
    Some(found)
}

/// Whether a formula gives whole numbers only, whatever the inputs are.
fn counts(b: &Builder, formula: &str, known: &mut BTreeMap<String, bool>, depth: usize) -> bool {
    if let Ok(x) = number(formula) {
        return x.fract() == 0.;
    }
    if depth > 256 {
        return false;
    }
    if let Some(&found) = known.get(formula) {
        return found;
    }
    let mut all = |parts: &[&str]| parts.iter().all(|part| counts(b, part, known, depth + 1));
    let found = if algebra::is_test(formula) {
        true
    } else if let Some(inner) = algebra::inner(formula) {
        all(&[inner])
    } else if let Some((x, op, y)) = algebra::sides(formula) {
        matches!(op, "+" | "-" | "*") && all(&[x, y])
    } else if let Some((call, parts)) = formula.strip_suffix(')').and_then(|f| f.split_once('(')) {
        match (call, arguments(parts).as_deref()) {
            ("round" | "rounddown", Ok([_])) => true,
            ("if", Ok([_, x, y])) => all(&[x, y]),
            ("min" | "max" | "abs", Ok(parts)) => all(parts),
            _ => false,
        }
    } else {
        let local = b.shared.formula(formula);
        let input = |p: &Value| p["name"] == formula && matches!(p["kind"].as_str(), Some("integer" | "yesno"));
        match local {
            Some(local) => all(&[&local]),
            None => b.data["parameters"].as_array().is_some_and(|inputs| inputs.iter().any(input)),
        }
    };
    known.insert(formula.to_owned(), found);
    found
}

pub(super) fn integral(b: &Builder, formula: &str) -> bool {
    counts(b, formula, &mut BTreeMap::new(), 0)
}

/// What a parameter that counts takes a value as: the nearest whole number.
pub(super) fn nearest(b: &Builder, value: &str) -> Result<String> {
    match number(value) {
        Ok(x) if x.fract() == 0. => Ok(value.to_owned()),
        Ok(x) => Ok((x.round() + 0.).to_string()),
        Err(_) if integral(b, value) => Ok(value.to_owned()),
        Err(_) => b.shared.keep(format!("round({value})")),
    }
}

pub(super) fn whole(b: &Builder, formula: &str) -> Option<BTreeSet<i64>> {
    whole_given(b, formula, BTreeMap::new())
}

/// Seed only this evaluation with the binary terms fixed by its caller.
/// Another branch can evaluate the same local under the opposite condition.
pub(super) fn whole_given(b: &Builder, formula: &str, fixed: BTreeMap<String, bool>) -> Option<BTreeSet<i64>> {
    let mut known = fixed.into_iter().map(|(name, on)| (name, Values::exact([i64::from(on)]))).collect();
    let values = come(&b.shared, formula, &mut known, 0)?;
    if !values.between {
        return Some(values.points);
    }
    let (a, z) = (*values.points.first()?, *values.points.last()?);
    (z - a < MOST as i64).then(|| (a..=z).collect())
}

/// The cells `head` has: what its keys say after it, up to the bracket.
fn cells(vars: &BTreeMap<String, String>, head: &str) -> BTreeSet<i64> {
    Branch::original(vars).indices(head).collect()
}

/// What an index that is `formula` may be in a list that starts with `head`.
fn choices(b: &Builder, head: &str, formula: &str) -> Result<Vec<i64>> {
    let mut found = whole(b, formula).unwrap_or_else(|| cells(&b.vars, head));
    found.retain(|k| (1..=65536).contains(k));
    if found.is_empty() || found.len() > MOST {
        b.need(formula);
        return Err("dynamic array index".into());
    }
    Ok(found.into_iter().collect())
}

/// What every cell `name` may stand for gives, read by `one`, each under the index that chooses it.
pub(super) fn read<T: PartialEq>(
    b: &Builder,
    name: &str,
    one: &impl Fn(&str) -> Result<T>,
    either: &impl Fn(&str, T, T) -> Result<T>,
) -> Result<T> {
    let Some((head, formula, tail)) = opened(name) else { return one(name) };
    let mut found: Option<T> = None;
    for k in choices(b, head, formula)?.into_iter().rev() {
        let value = read(b, &format!("{head}{k}{tail}"), one, either)?;
        found = Some(match found {
            Some(rest) if rest != value => either(&expr::equal(b, formula, k)?, value, rest).inspect_err(|_| b.need(formula))?,
            _ => value,
        });
    }
    found.ok_or_else(|| "dynamic array index".into())
}

/// The lists a name is in a cell of, and which.
fn holders(name: &str) -> impl Iterator<Item = (&str, i64)> {
    let name = name.split_once(':').map_or(name, |(_, name)| name);
    name.match_indices('[').filter_map(|(at, _)| Some((&name[..at], name[at + 1..].split_once(']')?.0.parse().ok()?)))
}

/// Only array dimensions and the presence of cells matter at a join. Read
/// through each arm's writes without copying all the variables twice.
#[derive(Clone, Copy)]
pub(super) struct Branch<'a> {
    pub values: &'a BTreeMap<String, String>,
    pub changes: &'a flow::Changes,
}

impl<'a> Branch<'a> {
    pub(super) fn original(values: &'a BTreeMap<String, String>) -> Self {
        static EMPTY: flow::Changes = BTreeMap::new();
        Self { values, changes: &EMPTY }
    }

    fn get(self, key: &str) -> Option<&'a String> {
        self.changes.get(key).map_or_else(|| self.values.get(key), Option::as_ref)
    }

    fn keys(self, start: String) -> impl Iterator<Item = &'a String> {
        let unchanged = descendants(self.values, start.clone()).filter_map(move |(k, _)| (!self.changes.contains_key(k)).then_some(k));
        let changed = self.changes.range(start.clone()..).take_while(move |(k, _)| k.starts_with(&start));
        unchanged.chain(changed.filter_map(|(k, v)| v.as_ref().map(|_| k)))
    }

    fn indices(self, head: &str) -> impl Iterator<Item = i64> {
        FIELDS.iter().flat_map(move |prefix| {
            let start = format!("{prefix}{head}");
            let offset = start.len();
            self.keys(start).filter_map(move |name| name[offset..].split_once(']')?.0.parse::<i64>().ok())
        })
    }

    fn length(self, list: &str) -> String {
        self.get(&format!("{OPEN}{list}")).cloned().unwrap_or_else(|| self.indices(&format!("{list}[")).max().unwrap_or(0).to_string())
    }

    fn grows(self, list: &str) -> bool {
        self.get(&format!("array:{list}")).is_none_or(|size| size.split(',').next() == Some("0"))
    }
}

/// A temporary matrix can start empty and receive a table on one branch.
/// Its row count is handled by `uneven`. Keep its column count in the
/// declaration, where VARDIM2 can read it independently of the stored cells.
/// No cell is allocated from that expression.
pub(super) fn columns(
    shared: &Shared,
    test: &str,
    written: impl Iterator<Item = String>,
    branches: [Branch<'_>; 2],
) -> Result<BTreeMap<String, String>> {
    let mut shapes = BTreeMap::new();
    for key in written.filter(|k| k.starts_with("array:")).collect::<BTreeSet<_>>() {
        let name = &key["array:".len()..];
        let [Some(a), Some(b)] = branches.map(|vars| vars.get(&key).and_then(|v| v.strip_prefix("0,"))) else { continue };
        if a == b || [a, b].iter().all(|w| w.parse::<usize>().is_ok_and(|n| n > 0)) {
            continue;
        }
        // An open dimension of zero can already contain values. It means
        // zero columns only while the table on that path is genuinely empty.
        if branches.into_iter().zip([a, b]).any(|(vars, width)| {
            width == "0"
                && (vars.get(&format!("{OPEN}{name}")).is_some()
                    || FIELDS.iter().any(|prefix| vars.keys(format!("{prefix}{name}[")).next().is_some()))
        }) {
            continue;
        }
        let width = shared.keep(format!("if({test},{a},{b})"))?;
        shapes.insert(key, format!("0,{width}"));
    }
    Ok(shapes)
}

/// A branch-dependent column count may be queried, but is not a fixed
/// stride for writes, array arguments or flattened operands.
pub(super) fn variable_columns(size: &str) -> Option<&str> {
    size.strip_prefix("0,").filter(|width| width.parse::<usize>().is_err())
}

/// The lists that come out longer from one of two states than from the other, and how long each of them is.
pub(super) fn uneven(
    shared: &Shared,
    test: &str,
    written: impl Iterator<Item = String>,
    [yes, no]: [Branch<'_>; 2],
) -> Result<Vec<(String, String)>> {
    let mut lists = BTreeSet::new();
    for name in written {
        lists.extend(holders(&name).map(|(list, _)| list.to_owned()));
        // A branch may extend a list into cells already allocated for
        // another branch. Then only its length, not its keys, changed.
        if let Some(list) = name.strip_prefix(OPEN) {
            lists.insert(list.to_owned());
        }
    }
    let mut found = Vec::new();
    for list in lists {
        let (a, c) = (yes.length(&list), no.length(&list));
        if a != c && (yes.grows(&list) || no.grows(&list)) {
            found.push((format!("{OPEN}{list}"), shared.keep(format!("if({test},{a},{c})"))?));
        }
    }
    Ok(found)
}

/// A list whose length is up to the inputs keeps it when a cell is written.
fn lengthen(b: &mut Builder, list: &str, before: &str, cell: &str) -> Result<()> {
    let length = expr::extreme(b, "max", &[before.to_owned(), cell.to_owned()])?;
    b.vars.insert(format!("{OPEN}{list}"), length);
    Ok(())
}

/// Set `name`, or every cell it may stand for to `value` where its index is that cell's.
pub(super) fn write(b: &mut Builder, name: String, value: Binding) -> Result<()> {
    let Some((head, formula, tail)) = opened(&name) else {
        let lists: Vec<_> = holders(&name).map(|(list, k)| (list.to_owned(), k)).collect();
        for (list, k) in lists {
            if let Some(before) = b.vars.get(&format!("{OPEN}{list}")).cloned() {
                lengthen(b, &list, &before, &k.to_string())?;
            }
        }
        return value.set(&mut b.vars, name);
    };
    let found = choices(b, head, formula)?;
    if tail.contains(INDEX) {
        b.need(formula);
        return Err("dynamic array index".into());
    }
    let list = head.strip_suffix('[').unwrap_or(head);
    let before = Branch::original(&b.vars).length(list);
    let had = cells(&b.vars, head);
    for k in &found {
        b.step()?;
        let cell = format!("{head}{k}{tail}");
        let value = if found.len() == 1 {
            value.clone()
        } else {
            let test = expr::equal(b, formula, *k)?;
            let known = if has_field(&b.vars, &cell) { Some(Binding::read(b, &cell)?) } else { None };
            match (known, &value) {
                (Some(known), _) => either(&b.shared, &test, value.clone(), known).inspect_err(|_| b.need(formula))?,
                // A script reads no cell before it sets it, but a number it has not set is 0.
                (None, Binding::Number(_) | Binding::Surface(..)) => {
                    either(&b.shared, &test, value.clone(), Binding::Number("0".into())).inspect_err(|_| b.need(formula))?
                }
                (None, value) => value.clone(),
            }
        };
        value.set(&mut b.vars, cell)?;
    }
    if Branch::original(&b.vars).grows(list) && (b.vars.contains_key(&format!("{OPEN}{list}")) || !found.iter().all(|k| had.contains(k))) {
        lengthen(b, list, &before, formula)?;
    }
    Ok(())
}

/// A list or a table with an open first dimension and a fixed stride.
fn open_rows(size: &str) -> bool {
    size == "0" || size.strip_prefix("0,").and_then(|width| width.parse::<usize>().ok()).is_some_and(|n| (1..=65536).contains(&n))
}

/// A named one-dimensional list keeps its logical length on a copy.
/// Its storage is already bounded by the variables and evaluation
/// limits. Never allocate from a size supplied by an input.
pub(super) fn copied_length(b: &Builder, list: &str, size: &str) -> Result<Option<String>> {
    if let Some(width) = variable_columns(size) {
        fixed_length(b, width)?;
    }
    let Some(length) = b.vars.get(&format!("{OPEN}{list}")) else { return Ok(None) };
    if let Some(shape) = &b.shape {
        fixed_length(b, length).inspect_err(|_| shape.record(b, length))?;
    }
    // A table with fixed columns grows by rows just like a list.
    // The second dimension stays in the declaration, so the copy
    // needs no per-row metadata and never allocates rows * columns.
    if open_rows(size) {
        let last = cells(&b.vars, &format!("{list}[")).last().copied().unwrap_or(0);
        if come(&b.shared, length, &mut BTreeMap::new(), 0)
            .is_some_and(|sizes| sizes.points.iter().all(|n| (0..=last.min(65536)).contains(n)))
        {
            return Ok(Some(length.clone()));
        }
    }
    if size.split(',').any(|n| n == "0") {
        fixed_length(b, length)?;
    }
    Ok(None)
}

/// Operand lists and concatenated macro returns still require fixed offsets.
pub(super) fn fixed_length(b: &Builder, length: &str) -> Result<()> {
    if number(length).is_err() {
        b.need(length);
        return Err("dynamic array size".into());
    }
    Ok(())
}

/// Every value of a list named on its own among others, row by row. What nobody has set is 0.
pub(super) fn spread(b: &mut Builder, name: &str) -> Result<Option<Vec<String>>> {
    Ok(spread_with_size(b, name)?.map(|array| array.values))
}

/// Dimensions and row-major cells from the same expansion. An open dimension
/// is determined by the last written index, not by its zero in the declaration.
pub(super) struct Expanded {
    pub(super) size: [usize; 2],
    pub(super) values: Vec<String>,
}

fn entries<'a>(vars: &'a Variables, name: &'a str) -> impl Iterator<Item = ([usize; 2], bool, &'a String)> {
    ["", "string:"].into_iter().flat_map(move |kind| {
        let head = format!("{kind}{name}[");
        let start = head.len();
        descendants(vars, head).filter_map(move |(key, value)| {
            let mut at = key[start..].trim_end_matches(']').split("][").map(str::parse::<usize>);
            let row = at.next()?.ok()?;
            let column = at.next().transpose().ok()?.unwrap_or(1);
            at.next().is_none().then_some(([row, column], !kind.is_empty(), value))
        })
    })
}

pub(super) fn spread_with_size(b: &mut Builder, name: &str) -> Result<Option<Expanded>> {
    let name = name.trim().to_lowercase();
    let Some(size) = b.vars.get(&format!("array:{name}")).cloned() else { return Ok(None) };
    if let Some(width) = variable_columns(&size) {
        fixed_length(b, width)?;
    }
    // Both arms can have left cells in the same storage. A later branch
    // may prove exactly how many rows its operand list contains. Never
    // infer the logical length from the longest arm or from default inputs.
    let rows = match b.vars.get(&format!("{OPEN}{name}")) {
        Some(length) if open_rows(&size) => Some(b.fixed::<usize>(length, "dynamic array size")?),
        Some(length) => {
            fixed_length(b, length)?;
            None
        }
        None => None,
    };
    let mut sizes = [1, 1];
    for (dim, given) in size.split(',').enumerate().take(2) {
        // One that grows is as long as it is written.
        let written = || entries(&b.vars, &name).map(|(at, _, _)| at[dim]).max().unwrap_or(0);
        sizes[dim] = given.parse::<usize>().ok().filter(|n| *n != 0).unwrap_or_else(written);
    }
    if sizes[0].saturating_mul(sizes[1]) > source::MAX_ARRAY_CELLS {
        return Err("operand limit".into());
    }
    b.steps += sizes[0] * sizes[1];
    b.step()?;
    // Charge and bound the whole stored extent, including inactive rows.
    // The logical count can only shorten it, never create extra cells.
    if let Some(rows) = rows {
        if rows > sizes[0] {
            return Err("array length exceeds written rows".into());
        }
        sizes[0] = rows;
    }
    // Place cells directly in row order. No second index or copies of the
    // inactive strings. Empty numeric slots read as zero.
    let count = sizes[0] * sizes[1];
    let mut bytes = queue::MAX_BYTES - count * (size_of::<String>() + 1);
    let mut values = vec![String::new(); count];
    for ([row, column], text, value) in entries(&b.vars, &name) {
        if !(1..=sizes[0]).contains(&row) || !(1..=sizes[1]).contains(&column) {
            continue;
        }
        let item = if text { json!(value).to_string() } else { value.clone() };
        let slot = &mut values[(row - 1) * sizes[1] + column - 1];
        bytes = (bytes + slot.capacity().max(1)).checked_sub(item.capacity().max(1)).ok_or("operand limit")?;
        *slot = item;
    }
    for item in &mut values {
        if item.is_empty() {
            *item = "0".to_owned();
        }
    }
    Ok(Some(Expanded { size: sizes, values }))
}

/// `a` where `test` holds and `c` where it does not.
pub(super) fn either(shared: &Shared, test: &str, a: Binding, c: Binding) -> Result<Binding> {
    let number = |a: String, c: String| if a == c { Ok(a) } else { shared.keep(format!("if({test},{a},{c})")) };
    match (a, c) {
        (a, c) if a == c => Ok(a),
        (Binding::Number(a), Binding::Number(c)) => number(a, c).map(Binding::Number),
        (a @ (Binding::Number(_) | Binding::Surface(..)), c @ (Binding::Number(_) | Binding::Surface(..))) => {
            let parts = |x: Binding| match x {
                Binding::Surface(value, surface) => (value, surface),
                Binding::Number(value) => (value, "0".to_owned()),
                _ => Default::default(),
            };
            let ((a, own), (c, other)) = (parts(a), parts(c));
            Ok(Binding::Surface(number(a, c)?, number(own, other)?))
        }
        (Binding::Text(a), Binding::Text(c)) if flow::worded("string:", &a, &c) => Ok(Binding::Text(expr::chosen(shared, test, &a, &c))),
        (Binding::Array(size, yes, a), Binding::Array(other, no, c))
            if size == other
                && a.len() == c.len()
                && a.iter().zip(&c).all(|(x, y)| (x.0, &x.1) == (y.0, &y.1) && (x.0 != "string:" || x.2 == y.2)) =>
        {
            let length = match (yes, no) {
                (Some(a), Some(c)) => Some(number(a, c)?),
                (None, None) => None,
                _ => return Err("conditional macro return".into()),
            };
            let cells = a.into_iter().zip(c).map(|((kind, at, x), (_, _, y))| Ok((kind, at, number(x, y)?)));
            Ok(Binding::Array(size, length, cells.collect::<Result<_>>()?))
        }
        (Binding::Dictionary(a), Binding::Dictionary(c)) => {
            let leaves = |fields: Vec<(String, String, String)>| fields.into_iter().map(|(kind, path, x)| ((kind, path), x)).collect();
            let (a, c): (BTreeMap<_, String>, BTreeMap<_, String>) = (leaves(a), leaves(c));
            let mut fields = Vec::new();
            for key in a.keys().chain(c.keys()).collect::<BTreeSet<_>>() {
                let value = match (key.0.as_str(), a.get(key), c.get(key)) {
                    (_, Some(x), Some(y)) if x == y => x.clone(),
                    ("" | SURFACE, x, y) => number(x.cloned().unwrap_or_else(|| "0".into()), y.cloned().unwrap_or_else(|| "0".into()))?,
                    ("string:", Some(x), Some(y)) if flow::worded("string:", x, y) => expr::chosen(shared, test, x, y),
                    ("dict:" | OPEN, x, y) => x.or(y).cloned().unwrap_or_default(),
                    _ => return Err("conditional dictionary".into()),
                };
                fields.push((key.0.clone(), key.1.clone(), value));
            }
            Ok(Binding::Dictionary(fields))
        }
        _ => Err("conditional macro return".into()),
    }
}

#[test]
fn open_array_binary_cells_round_trip_through_the_full_parameter_buffer() {
    let rows = source::MAX_ARRAY_CELLS / 4;
    let mut table = vec![0u8; 88];
    table[0] = 1;
    table[18] = 1;
    table[20..24].copy_from_slice(&(rows as u32).to_le_bytes());
    table[24] = 4;
    table[40..45].copy_from_slice(b"Panel");
    table[72] = 88;
    table[76..80].copy_from_slice(&((rows * 16) as u32).to_le_bytes());
    table.extend((1..=source::MAX_ARRAY_CELLS as i32).flat_map(i32::to_le_bytes));
    let mut scripts = source::Scripts::default();
    binary::placed(&table, &mut Part::default(), &mut scripts).unwrap();
    let (mut b, mut buffer) = (Builder::new(), queue::Buffer::default());
    b.vars.values = scripts.constants;
    let batch = operands(&mut b, "panel", &mut buffer).unwrap();
    buffer.put(&mut b, batch).unwrap();
    let all = operands(&mut b, &format!("get({})", source::MAX_ARRAY_CELLS), &mut buffer).unwrap();
    assert_eq!(all.len(), source::MAX_ARRAY_CELLS);
    assert!(all.iter().enumerate().all(|(i, v)| *v == (i + 1).to_string()));
    assert_eq!(buffer.count(&b.shared, &None).unwrap(), "0");

    // A placed array must also fit together with untouched library defaults.
    let mut combined = source::Scripts::default();
    combined.constant("other[1]".into(), "7".into()).unwrap();
    assert_eq!(binary::placed(&table, &mut Part::default(), &mut combined).unwrap_err(), "parameter array limit");
    table[20..24].copy_from_slice(&(rows as u32 + 1).to_le_bytes());
    assert_eq!(binary::placed(&table, &mut Part::default(), &mut source::Scripts::default()).unwrap_err(), "parameter array limit");
}

#[test]
fn open_array_operands_still_bound_escaped_bytes_and_retain_inactive_strings() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("array:words".into(), "0".into());
    b.vars.insert("open:words".into(), "if(Flag,1,200)".into());
    b.vars.insert("string:words[1]".into(), "part".into());
    for row in 2..=200 {
        b.vars.insert(format!("string:words[{row}]"), "\u{1}".repeat(4096));
    }
    b.guard = Some("Flag".into());
    assert_eq!(spread(&mut b, "words").unwrap().unwrap(), ["\"part\""]);
    b.guard = Some("not(Flag)".into());
    assert_eq!(spread(&mut b, "words").unwrap_err(), "operand limit");
}

#[test]
fn open_array_spread_uses_only_proven_rows_and_charges_the_full_storage() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("array:table".into(), "0,2".into());
    b.vars.insert("open:table".into(), "if(Flag,1,2)".into());
    b.vars.insert("table[1][1]".into(), "3".into());
    b.vars.insert("table[2][2]".into(), "9".into());
    assert_eq!(spread(&mut b, "table").unwrap_err(), "dynamic array size");
    b.guard = Some("Flag".into());
    let before = b.steps;
    let short = spread_with_size(&mut b, "table").unwrap().unwrap();
    assert_eq!(short.size, [1, 2]);
    assert_eq!(short.values, ["3", "0"]);
    assert_eq!(b.steps - before, 5);
    b.guard = Some("not(Flag)".into());
    let full = spread_with_size(&mut b, "table").unwrap().unwrap();
    assert_eq!(full.size, [2, 2]);
    assert_eq!(full.values, ["3", "0", "0", "9"]);
    b.vars.insert("open:table".into(), "if(Flag,1,3)".into());
    assert_eq!(spread(&mut b, "table").unwrap_err(), "array length exceeds written rows");
    b.guard = Some("Flag".into());
    b.vars.insert(format!("table[{}][1]", source::MAX_ARRAY_CELLS / 2 + 1), "2".into());
    assert_eq!(spread(&mut b, "table").unwrap_err(), "operand limit");
}

#[test]
fn open_array_bounds_survive_more_lengths_than_can_be_enumerated() {
    let mut b = Builder::new();
    b.shared.on = true;
    let mut length = "0".to_owned();
    for n in 1..=112 {
        length = b.shared.keep(format!("if((Width)>({n}),{n},{length})")).unwrap();
    }
    b.vars.insert("open:data".into(), length.clone());
    b.vars.insert("data[111]".into(), "1".into());
    assert!(copied_length(&b, "data", "0").is_err());
    b.vars.insert("data[112]".into(), "2".into());
    assert_eq!(copied_length(&b, "data", "0").unwrap(), Some(length.clone()));
    assert_eq!(whole(&b, &length), None);
    assert_eq!(whole(&b, &format!("({length})/(7)")), None);
    assert_eq!(whole(&b, &format!("round(({length})/(7))")), Some((0..=16).collect()));
    assert_eq!(whole(&b, &format!("round((7)/(({length})-(50)))")), None);
    assert_eq!(whole(&b, &format!("min(5,({length})-(10))")), Some((-10..=5).collect()));
}

#[test]
fn open_array_rounded_counts_follow_native_evaluation_and_reject_zero_divisors() {
    let b = Builder::new();
    for (op, expected) in [("round", [-2, 1]), ("rounddown", [-2, 0]), ("roundup", [-1, 1])] {
        let n = format!("{op}((if(Flag,-3,1))/(2))");
        assert_eq!(whole(&b, &n), Some(BTreeSet::from(expected)), "{n}");
        assert_eq!(whole(&b, &format!("{op}((7)/(if(Flag,0,1)))")), None);
    }
    assert_eq!(whole(&b, "round((if(Flag,1,42))/(7))"), Some(BTreeSet::from([0, 6])));
}
