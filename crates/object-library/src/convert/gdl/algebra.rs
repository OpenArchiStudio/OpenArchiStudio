//! What a formula comes to whatever the inputs are. Scripts compare an edge with itself moved by nothing, or by zero times an
//! input, and such a test decides how many points a polygon has.
use super::*;

/// A formula as so much of each part it is made of, and a constant.
#[derive(Default)]
struct Sum {
    parts: BTreeMap<String, f64>,
    constant: f64,
}

/// The end of the bracket that opens at `start`.
fn close(text: &str, start: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (i, c) in text.bytes().enumerate().skip(start) {
        match c {
            b'(' => depth += 1,
            b')' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(i);
                }
            }
            _ => {}
        }
    }
    None
}

/// `(a)op(b)` taken apart, or `(a)op` and a number or a name.
pub(super) fn sides(text: &str) -> Option<(&str, &str, &str)> {
    let end = text.starts_with('(').then(|| close(text, 0)).flatten()?;
    let rest = &text[end + 1..];
    let op = ["<=", ">=", "<>", "+", "-", "*", "/", "<", ">", "="].into_iter().find(|op| rest.starts_with(op))?;
    let other = &rest[op.len()..];
    let plain = numeric(other).is_some() || !other.is_empty() && other.chars().all(|c| c.is_alphanumeric() || c == '_');
    let other = if plain { other } else { inner(other)? };
    Some((&text[1..end], op, other))
}

/// Separate a constant coefficient from the remaining factors of a
/// coordinate. Keep variable expressions intact, including both arms of
/// a conditional. Bound expansion even when a formula has many users.
pub(super) fn factors<'a>(names: &'a [(String, String)], text: &'a str, terms: &mut Vec<&'a str>, left: &mut usize) -> Option<f64> {
    *left = left.checked_sub(1)?;
    let text = Shared::lookup(names, text).unwrap_or(text);
    if let Some(value) = numeric(text) {
        return Some(value);
    }
    if let Some(inner) = inner(text) {
        return factors(names, inner, terms, left);
    }
    let value = match sides(text) {
        Some(("0", "-", a)) => -factors(names, a, terms, left)?,
        Some((a, "*", b)) => factors(names, a, terms, left)? * factors(names, b, terms, left)?,
        Some((a, "/", b)) => factors(names, a, terms, left)? / numeric(Shared::lookup(names, b).unwrap_or(b))?,
        _ => {
            terms.push(text);
            1.
        }
    };
    (value.is_finite() && value != 0.).then_some(value)
}

/// `(a)^(b)` taken apart.
pub(super) fn power(text: &str) -> Option<(&str, &str)> {
    let end = text.starts_with('(').then(|| close(text, 0)).flatten()?;
    Some((&text[1..end], inner(text[end + 1..].strip_prefix('^')?)?))
}

/// One way to write a formula, whatever order its sums came about in.
fn plain(text: &str, depth: usize) -> String {
    let mut sum = Sum::default();
    if sum.add(text, 1., depth + 1).is_none() {
        return text.to_owned();
    }
    sum.parts.retain(|_, by| by.abs() >= 1e-12);
    let mut all: Vec<_> = sum.parts.into_iter().map(|(part, by)| if by == 1. { part } else { format!("{by}*{part}") }).collect();
    if sum.constant != 0. || all.is_empty() {
        all.push(sum.constant.to_string());
    }
    all.join("+")
}

/// The same of what a sum can't be taken apart into.
fn part(text: &str, depth: usize) -> String {
    let both = |a: &str, op: &str, b: &str| format!("({}){op}({})", plain(a, depth), plain(b, depth));
    if depth > 24 {
        return text.to_owned();
    }
    if let Some((a, op, b)) = sides(text) {
        return both(a, op, b);
    }
    if let Some((a, b)) = power(text) {
        return both(a, "^", b);
    }
    match text.strip_suffix(')').and_then(|text| text.split_once('(')) {
        Some((call, list)) if !call.is_empty() => match arguments(list) {
            Ok(list) => format!("{call}({})", list.into_iter().map(|a| plain(a, depth)).collect::<Vec<_>>().join(",")),
            Err(_) => text.to_owned(),
        },
        _ => text.to_owned(),
    }
}

/// What stands in the brackets around a whole formula.
pub(super) fn inner(text: &str) -> Option<&str> {
    (text.starts_with('(') && close(text, 0) == Some(text.len() - 1)).then(|| &text[1..text.len() - 1])
}

impl Sum {
    fn add(&mut self, text: &str, by: f64, depth: usize) -> Option<()> {
        if depth > 48 || self.parts.len() > 64 {
            return None;
        }
        if let Some(x) = numeric(text) {
            self.constant += by * x;
            return Some(());
        }
        if let Some(inner) = inner(text) {
            return self.add(inner, by, depth + 1);
        }
        match sides(text) {
            Some((a, "+", b)) => self.add(a, by, depth + 1).and_then(|()| self.add(b, by, depth + 1)),
            Some((a, "-", b)) => self.add(a, by, depth + 1).and_then(|()| self.add(b, -by, depth + 1)),
            Some((a, "*", b)) if numeric(a).is_some() => self.add(b, by * numeric(a)?, depth + 1),
            Some((a, "*", b)) if numeric(b).is_some() => self.add(a, by * numeric(b)?, depth + 1),
            Some((a, "/", b)) if numeric(b).is_some_and(|x| x != 0.) => self.add(a, by / numeric(b)?, depth + 1),
            _ => {
                *self.parts.entry(part(text, depth)).or_default() += by;
                Some(())
            }
        }
    }
}

/// `a` and `sign` times `b` together, where no input changes that.
pub(super) fn together(a: &str, sign: f64, b: &str) -> Option<f64> {
    let mut sum = Sum::default();
    sum.add(a, 1., 0)?;
    sum.add(b, sign, 0)?;
    let still = |x: f64| x.abs() < 1e-12;
    (sum.constant.is_finite() && sum.parts.values().all(|by| still(*by))).then(|| if still(sum.constant) { 0. } else { sum.constant })
}

/// Where a point lies on an edge, provided the fraction is independent of every
/// input. The offsets must both be constant or both multiples of one expression.
pub(super) fn fraction(start: &str, end: &str, point: &str) -> Option<f64> {
    let offset = |value: &str| {
        let mut sum = Sum::default();
        sum.add(value, 1., 0)?;
        sum.add(start, -1., 0)?;
        sum.parts.retain(|_, by| *by != 0.);
        if sum.parts.is_empty() {
            Some((None, sum.constant))
        } else if sum.constant == 0. && sum.parts.len() == 1 {
            sum.parts.pop_first().map(|(key, by)| (Some(key), by))
        } else {
            None
        }
    };
    let (a, span) = offset(end)?;
    let (b, distance) = offset(point)?;
    let f = distance / span;
    (a == b && f > 0. && f < 1.).then_some(f)
}

/// Either the difference is fixed, or it depends on an input crossing a level.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum Difference {
    Fixed(f64),
    Level(String, f64, bool),
}

/// Scripts ask many different questions about the same two operands.
/// Keep the exact, ordered pair. Neither the operator nor the conditions
/// around it participate in the expansion of a difference.
#[derive(Default)]
pub(in crate::convert) struct Comparisons {
    entries: BTreeMap<(String, String), Option<Difference>>,
    bytes: usize,
}

impl Comparisons {
    pub(super) fn get(&mut self, a: &str, b: &str) -> Option<Difference> {
        const PAIRS: usize = 2048;
        const BYTES: usize = 256 << 10;
        let key = (a.to_owned(), b.to_owned());
        if let Some(found) = self.entries.get(&key) {
            return found.clone();
        }
        let answer = against(a, b);
        let bytes = a.len()
            + b.len()
            + match &answer {
                Some(Difference::Level(name, ..)) => name.len(),
                _ => 0,
            };
        if self.entries.len() < PAIRS && bytes <= BYTES - self.bytes {
            self.bytes += bytes;
            self.entries.insert(key, answer.clone());
        }
        answer
    }
}

/// Normalise both sides only once, including when a term cancels.
pub(super) fn against(a: &str, b: &str) -> Option<Difference> {
    let mut sum = Sum::default();
    sum.add(a, 1., 0)?;
    sum.add(b, -1., 0)?;
    if !sum.constant.is_finite() || sum.parts.values().any(|by| !by.is_finite()) {
        return None;
    }
    sum.parts.retain(|_, by| by.abs() >= 1e-12);
    if sum.parts.is_empty() {
        return Some(Difference::Fixed(if sum.constant.abs() < 1e-12 { 0. } else { sum.constant }));
    }
    let lead = *sum.parts.first_key_value()?.1;
    let part: Vec<_> = sum.parts.iter().map(|(part, by)| format!("{}*{part}", by / lead)).collect();
    let level = -sum.constant / lead;
    level.is_finite().then(|| Difference::Level(part.join("+"), level, lead < 0.))
}

#[test]
fn branch_search_reuses_ordered_differences_and_falls_back_when_full() {
    let mut pairs = Comparisons::default();
    let a = "(Width)+(4)";
    for _ in 0..2 {
        for (left, right) in [(a, "Height"), ("Height", a), (a, "Width"), ("Length", "2")] {
            assert_eq!(pairs.get(left, right), against(left, right));
        }
    }
    assert_eq!(pairs.entries.len(), 4);
    let bytes = pairs.bytes;
    let too_large = "x".repeat(256 << 10);
    assert_eq!(pairs.get(&too_large, &too_large), Some(Difference::Fixed(0.)));
    assert_eq!((pairs.bytes, pairs.entries.len()), (bytes, 4));
    let deep = format!("{}Height{}", "(".repeat(60), ")".repeat(60));
    for _ in 0..2 {
        assert_eq!(pairs.get(&deep, a), None);
    }
    assert_eq!(pairs.entries.len(), 5);
}

/// Whether a formula is already 1 or 0.
pub(super) fn is_test(text: &str) -> bool {
    let call = ["and(", "or(", "not("].iter().any(|name| text.starts_with(name) && close(text, name.len() - 1) == Some(text.len() - 1));
    call || sides(text).is_some_and(|(_, op, _)| matches!(op, "<" | ">" | "<=" | ">=" | "="))
}
