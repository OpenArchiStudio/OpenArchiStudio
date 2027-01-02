//! Fill patterns, filled region types and filled regions, as Revit's Manage > Additional Settings > Fill Patterns and
//! Annotate > Region.
//!
//! A [`FillPattern`] is families of parallel lines, as a PAT file has them: each family at an angle through an origin, its
//! lines `spacing` apart and each `shift` along from the one before, dashed or not; a pattern with no lines is solid. A
//! drafting pattern's lengths are mm on paper, so it reads the same at any scale; a model pattern's are mm in the building
//! (a brick's course, a tile). A [`FilledRegionType`] is a foreground and a background pattern, each in its colour, over
//! the paper when it masks; a [`FilledRegion`] is a sketch's outlines (`crate::sketch`) in one view, filled as its type
//! says, its boundary in a line style or unseen. Patterns and types are entries of the project's library; a type names its
//! patterns, a region its type and its line style.

use crate::geom;
use crate::geom::P2;
use crate::language::Language;
use openarchistudio_i18n::msg;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

/// What a pattern's lengths are measured in: mm on paper (drafting), or mm in the building (model).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Target {
    #[default]
    Drafting,
    Model,
}

/// A family of parallel lines in a pattern: at `angle` degrees through `origin`, each line `spacing` from the last across
/// it and `shift` along it; dashed by `dashes` (a dash's length, a space's as a negative one, 0 a dot), or whole.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HatchLine {
    pub angle: f64,
    #[serde(default, skip_serializing_if = "is_origin")]
    pub origin: P2,
    #[serde(default, skip_serializing_if = "is_zero")]
    pub shift: f64,
    pub spacing: f64,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub dashes: Vec<f64>,
}

fn is_origin(p: &P2) -> bool {
    *p == P2(0.0, 0.0)
}

pub fn is_zero(x: &f64) -> bool {
    *x == 0.0
}

impl HatchLine {
    /// Whole lines at `angle`, `spacing` apart.
    pub fn simple(angle: f64, spacing: f64) -> HatchLine {
        HatchLine { angle, origin: P2(0.0, 0.0), shift: 0.0, spacing, dashes: Vec::new() }
    }
}

/// Repeating linework. The two repeat vectors may form an oblique lattice.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SymbolTile {
    pub axes: [P2; 2],
    pub segments: Vec<[P2; 2]>,
}

impl SymbolTile {
    fn scaled(&self, k: f64) -> Self {
        Self { axes: self.axes.map(|p| p * k), segments: self.segments.iter().map(|line| line.map(|p| p * k)).collect() }
    }

    fn valid(&self) -> bool {
        let [a, b] = self.axes;
        let inside = |p: P2| p.is_finite() && p.length() <= MAX_SPACING;
        inside(a)
            && inside(b)
            && (a.0 * b.1 - a.1 * b.0).abs() >= MIN_SPACING * MIN_SPACING
            && (1..=8192).contains(&self.segments.len())
            && self.segments.iter().flatten().all(|p| inside(*p))
    }
}

/// Project fill availability is independent of paper/model scaling.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields, default)]
pub struct FillUsage {
    pub drafting: bool,
    pub cover: bool,
    pub cut: bool,
}

impl Default for FillUsage {
    fn default() -> Self {
        Self { drafting: true, cover: true, cut: true }
    }
}

impl FillUsage {
    fn all(&self) -> bool {
        *self == Self::default()
    }
}

/// A fill pattern: its lines, in drafting or model lengths; none, it fills solid. One made of lines drawn in a view
/// ([`make`]) remembers that view's scale, `drawn`: drafting, it is the drawing on paper at that scale, model, the drawing
/// itself, so turning it from one to the other rescales it; and the desktop offers to redefine it from lines again.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FillPattern {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub paint: Option<Paint>,
    #[serde(default, skip_serializing_if = "FillUsage::all")]
    pub usage: FillUsage,
    /// Fraction of ink for a uniform fill. Zero leaves just the background.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub coverage: Option<f64>,
    /// Scale-free screen pattern, top row first and high bit on the left.
    /// Paper uses its ink fraction when there is no physical repeat.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bitmap: Option<[u8; 8]>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tile: Option<SymbolTile>,
    #[serde(default)]
    pub target: Target,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<HatchLine>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub drawn: Option<f64>,
}

/// Continuous colour over a bounded region. Missing image resources keep
/// their logical name and tile size so that a user can relink them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum Paint {
    Linear,
    Radial,
    Image {
        source: String,
        size: [f64; 2],
        #[serde(default)]
        angle: f64,
        #[serde(default)]
        picture: Option<String>,
    },
}

impl Paint {
    pub fn picture(&self) -> Option<&str> {
        match self {
            Self::Image { picture, .. } => picture.as_deref(),
            _ => None,
        }
    }
    fn scaled(&self, k: f64) -> Self {
        let mut out = self.clone();
        if let Self::Image { size, .. } = &mut out {
            *size = size.map(|v| v * k)
        }
        out
    }
}

/// The most line families a pattern has, and dashes a family has.
// Dense decking and textile patterns can contain hundreds of short
// families. The stroke budget in strokes() still bounds the rendered work.
pub const MAX_FAMILIES: usize = 1024;

pub const MAX_DASHES: usize = 16;

/// The closest a family's lines may be, and the furthest apart, in the pattern's lengths; and the longest dash.
pub const MIN_SPACING: f64 = 0.05;

pub const MAX_SPACING: f64 = 100_000.0;

impl FillPattern {
    pub fn ink_coverage(&self) -> Option<f64> {
        self.bitmap.map(|bits| f64::from(u64::from_be_bytes(bits).count_ones()) / 64.).or(self.coverage)
    }

    pub fn opacity(&self) -> u8 {
        (255.0 * self.ink_coverage().unwrap_or(1.)).round() as u8
    }

    pub fn is_solid(&self) -> bool {
        self.paint.is_none() && self.tile.is_none() && self.lines.is_empty()
    }

    /// Whether it is lines alone, whole (no dashes) and not shifted along: what the Fill Patterns dialog's Simple Lines
    /// makes and its Edit Lines edits, an angle, an origin and a spacing for each family. A shift only staggers dashes.
    pub fn whole_lines(&self) -> bool {
        !self.lines.is_empty() && self.lines.iter().all(|l| l.dashes.is_empty() && l.shift == 0.0)
    }

    /// The pattern as a `target` one: one made of lines drawn is rescaled (drafting, the drawing on paper at the scale it was
    /// drawn at; model, the drawing), any other only told so.
    pub fn retargeted(&self, target: Target) -> FillPattern {
        let k = match (self.drawn, self.target, target) {
            (Some(k), Target::Model, Target::Drafting) => 1.0 / k,
            (Some(k), Target::Drafting, Target::Model) => k,
            _ => 1.0,
        };
        FillPattern { target, ..self.scaled(k) }
    }

    /// The same pattern `k` times as big: its origins, shifts, spacings and dashes.
    pub fn scaled(&self, k: f64) -> FillPattern {
        let lines = (self.lines.iter())
            .map(|l| HatchLine {
                angle: l.angle,
                origin: l.origin * k,
                shift: l.shift * k,
                spacing: l.spacing * k,
                dashes: l.dashes.iter().map(|d| d * k).collect(),
            })
            .collect();
        FillPattern {
            target: self.target,
            lines,
            drawn: self.drawn,
            usage: self.usage,
            coverage: self.coverage,
            bitmap: self.bitmap,
            tile: self.tile.as_ref().map(|s| s.scaled(k)),
            paint: self.paint.as_ref().map(|s| s.scaled(k)),
        }
    }

    /// Whether it's one family or two square to each other, all whole and through the origin: what the Fill Patterns
    /// dialog's simple pattern edits (an angle, a spacing, crosshatched or not).
    pub fn simple(&self) -> Option<(f64, f64, bool)> {
        let plain = |l: &HatchLine| l.dashes.is_empty() && l.shift == 0.0 && l.origin == P2(0.0, 0.0);
        match self.lines.as_slice() {
            [a] if plain(a) => Some((a.angle, a.spacing, false)),
            [a, b] if plain(a) && plain(b) && a.spacing == b.spacing && ((b.angle - a.angle).rem_euclid(180.0) - 90.0).abs() < 1e-9 => {
                Some((a.angle, a.spacing, true))
            }
            _ => None,
        }
    }

    /// An error saying what to fix, unless its families are few enough and each is a family of lines.
    pub fn check(&self, name: &str) -> Result<(), String> {
        let who = format!("fill pattern `{name}`");
        if self.bitmap.is_some() && (!self.is_solid() || self.coverage.is_some() || self.drawn.is_some()) {
            return Err(format!("{who}: an 8 by 8 bitmap supplies its own coverage and has no physical repeat"));
        }
        if self.paint.is_some() && (self.tile.is_some() || !self.lines.is_empty() || self.coverage.is_some()) {
            return Err(format!("{who}: choose one kind of fill"));
        }
        if let Some(Paint::Image { source, size, angle, .. }) = &self.paint
            && (source.is_empty()
                || source.chars().count() > 4096
                || size.iter().any(|v| !(MIN_SPACING..=MAX_SPACING).contains(v))
                || !angle.is_finite()
                || angle.abs() > 1e6)
        {
            return Err(format!("{who}: invalid image pattern dimensions or name"));
        }
        if self.tile.as_ref().is_some_and(|s| !s.valid() || !self.lines.is_empty()) {
            return Err(format!("{who}: the symbol needs independent repeat directions and 1 to 8192 segments"));
        }
        if self.coverage.is_some_and(|x| !(0.0..=1.0).contains(&x) || !self.is_solid()) {
            return Err(format!("{who}: coverage is a fraction from zero to one for a uniform fill"));
        }
        if self.drawn.is_some_and(|k| !(k.is_finite() && k > 0.0 && k <= MAX_SPACING)) {
            return Err(format!("{who}: the scale it was drawn at is a number above 0, at most {MAX_SPACING}"));
        }
        if self.lines.len() > MAX_FAMILIES {
            return Err(format!("{who}: {} line families, more than {MAX_FAMILIES}", self.lines.len()));
        }
        for (i, l) in self.lines.iter().enumerate() {
            let fam = format!("{who} line {}", i + 1);
            if !(l.angle.is_finite() && l.origin.is_finite() && l.shift.is_finite() && l.shift.abs() <= MAX_SPACING) {
                return Err(format!("{fam}: its angle, origin and shift are numbers, the shift within {MAX_SPACING}"));
            }
            if l.origin.0.abs() > MAX_SPACING || l.origin.1.abs() > MAX_SPACING {
                return Err(format!("{fam}: its origin is within {MAX_SPACING} of the pattern's"));
            }
            if !(l.spacing.is_finite() && (MIN_SPACING..=MAX_SPACING).contains(&l.spacing)) {
                return Err(format!("{fam}: its lines are {MIN_SPACING} to {MAX_SPACING} apart, not {}", l.spacing));
            }
            if l.dashes.len() > MAX_DASHES {
                return Err(format!("{fam}: {} dashes and spaces, more than {MAX_DASHES}", l.dashes.len()));
            }
            if l.dashes.iter().any(|x| !x.is_finite() || x.abs() > MAX_SPACING) {
                return Err(format!("{fam}: a dash or a space is a length within {MAX_SPACING}"));
            }
            // Something drawn (a dash, or a dot: 0), a space between, and a pattern that repeats no closer than lines may lie.
            if !l.dashes.is_empty()
                && (l.dashes.iter().map(|x| x.abs()).sum::<f64>() < MIN_SPACING
                    || !l.dashes.iter().any(|x| *x < 0.0)
                    || !l.dashes.iter().any(|x| *x >= 0.0))
            {
                return Err(format!(
                    "{fam}: dashes need a dash (0 is a dot) and a space (a negative length) among them, and {MIN_SPACING} or more in all"
                ));
            }
        }
        Ok(())
    }
}

/// How short a dot draws, in the pattern's lengths.
const DOT: f64 = 0.15;

/// As [`strokes`], the pattern started at `origin` and turned `angle` degrees counter-clockwise.
pub fn strokes_placed(
    p: &FillPattern,
    rings: &[Vec<P2>],
    k: f64,
    window: (P2, P2),
    max: usize,
    (origin, angle): (P2, f64),
) -> Option<Vec<[P2; 2]>> {
    if at_origin(&origin) && angle == 0.0 {
        return strokes(p, rings, k, window, max);
    }
    let (sin, cos) = angle.to_radians().sin_cos();
    let into = |q: P2| {
        let d = q - origin;
        P2(d.0 * cos + d.1 * sin, d.1 * cos - d.0 * sin)
    };
    let back = |q: P2| origin + P2(q.0 * cos - q.1 * sin, q.0 * sin + q.1 * cos);
    let rings: Vec<Vec<P2>> = rings.iter().map(|r| r.iter().map(|q| into(*q)).collect()).collect();
    let (lo, hi) = window;
    let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)].map(into);
    let fold = |f: fn(f64, f64) -> f64, start: f64, of: fn(&P2) -> f64| corners.iter().map(of).fold(start, f);
    let w = (
        P2(fold(f64::min, f64::INFINITY, |q| q.0), fold(f64::min, f64::INFINITY, |q| q.1)),
        P2(fold(f64::max, f64::NEG_INFINITY, |q| q.0), fold(f64::max, f64::NEG_INFINITY, |q| q.1)),
    );
    Some(strokes(p, &rings, k, w, max)?.into_iter().map(|[a, b]| [back(a), back(b)]).collect())
}

/// The pattern's strokes over the area inside `rings` (outlines and holes, either way round: inside is inside an odd number
/// of them), each as a straight piece in model mm, `k` model mm to each of the pattern's (the view's scale for a drafting
/// pattern, 1 for a model one); within `window` (its lowest and its highest corner), and no more than `max` of them. None
/// when it would take more, too dense to draw.
pub fn strokes(p: &FillPattern, rings: &[Vec<P2>], k: f64, window: (P2, P2), max: usize) -> Option<Vec<[P2; 2]>> {
    let mut out = Vec::new();
    let pts = rings.iter().flatten();
    let (mut lo, mut hi) = (P2(f64::INFINITY, f64::INFINITY), P2(f64::NEG_INFINITY, f64::NEG_INFINITY));
    for q in pts {
        (lo, hi) = (P2(lo.0.min(q.0), lo.1.min(q.1)), P2(hi.0.max(q.0), hi.1.max(q.1)));
    }
    let (lo, hi) = (P2(lo.0.max(window.0.0), lo.1.max(window.0.1)), P2(hi.0.min(window.1.0), hi.1.min(window.1.1)));
    if !(lo.0 < hi.0 && lo.1 < hi.1 && k.is_finite() && k > 0.0) {
        return Some(out);
    }
    let corners = [lo, P2(hi.0, lo.1), hi, P2(lo.0, hi.1)];
    let edges = rings.iter().map(Vec::len).sum::<usize>().max(1);
    let mut work = 0usize;
    if let Some(tile) = &p.tile {
        if !tile.valid() {
            return None;
        }
        let [a, b] = tile.axes.map(|p| p * k);
        let det = a.0 * b.1 - a.1 * b.0;
        // Bound each segment separately in lattice coordinates. A motif can
        // cross the tile edges or extend outside the first cell entirely.
        let uv = |x: P2| [(x.0 * b.1 - x.1 * b.0) / det, (x.1 * a.0 - x.0 * a.1) / det];
        for line in &tile.segments {
            let [from, to] = line.map(|q| q * k);
            let d = to - from;
            let len = d.length();
            if len < 1e-10 {
                continue;
            }
            let dir = d * (1. / len);
            let n = P2(-dir.1, dir.0);
            let mut first = [f64::INFINITY; 2];
            let mut last = [f64::NEG_INFINITY; 2];
            for v in corners {
                for q in [from, to] {
                    let pos = uv(v - q);
                    for i in 0..2 {
                        if !pos[i].is_finite() || pos[i].abs() > 1e12 {
                            return None;
                        }
                        first[i] = first[i].min(pos[i]);
                        last[i] = last[i].max(pos[i]);
                    }
                }
            }
            let [x, y] = first.map(|p| p.ceil() as i64);
            let [u, v] = last.map(|p| p.floor() as i64);
            let cells = ((u + 1 - x).max(0) as usize).saturating_mul((v + 1 - y).max(0) as usize);
            if cells == 0 {
                continue;
            }
            work = work.saturating_add(cells.saturating_mul(edges));
            if work > MAX_WORK {
                return None;
            }
            for i in x..=u {
                for j in y..=v {
                    let base = from + a * i as f64 + b * j as f64;
                    let Some((l, r)) = reach(base, dir, lo, hi) else { continue };
                    for (t, s) in spans(rings, base, dir, n) {
                        let (t, s) = (t.max(l).max(0.), s.min(r).min(len));
                        if t < s {
                            if out.len() >= max {
                                return None;
                            }
                            out.push([base + dir * t, base + dir * s]);
                        }
                    }
                }
            }
        }
        return Some(out);
    }
    for l in &p.lines {
        let (sin, cos) = l.angle.to_radians().sin_cos();
        let (u, n) = (P2(cos, sin), P2(-sin, cos));
        let (origin, step, shift) = (l.origin * k, l.spacing * k, l.shift * k);
        // The lines that cross the box: their numbers across it.
        let across = corners.iter().map(|c| (*c - origin).dot(n));
        let (c0, c1) = across.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), x| (a.min(x), b.max(x)));
        let (first, last) = ((c0 / step).ceil(), (c1 / step).floor());
        if !(first.is_finite() && last.is_finite()) || last - first > max as f64 {
            return None;
        }
        // Each line is tried against every edge, and each dash stepped over: too much to ask of a drawing, when it comes to it.
        work = work.saturating_add(((last - first + 1.0).max(0.0) as usize).saturating_mul(edges));
        if work > MAX_WORK {
            return None;
        }
        let dashes: Vec<f64> = l.dashes.iter().map(|x| x * k).collect();
        let repeat: f64 = dashes.iter().map(|x| x.abs()).sum();
        if !dashes.is_empty() && !(repeat.is_finite() && repeat > 0.0) {
            continue;
        }
        let mut j = first;
        while j <= last {
            let base = origin + n * (j * step) + u * (j * shift);
            // Only the stretch of the line over the box is wanted: what lies past it is never drawn.
            let Some((w0, w1)) = reach(base, u, lo, hi) else {
                j += 1.0;
                continue;
            };
            for (t0, t1) in spans(rings, base, u, n).into_iter().map(|(a, b)| (a.max(w0), b.min(w1))).filter(|(a, b)| b > a) {
                if dashes.is_empty() {
                    out.push([base + u * t0, base + u * t1]);
                } else {
                    // Each repeat of the dashes from the base along the line, where it's inside.
                    let mut r = (t0 / repeat).floor();
                    while r * repeat <= t1 {
                        let mut s = r * repeat;
                        for d in &dashes {
                            let len = d.abs();
                            if *d >= 0.0 {
                                let (a, b) = (s.max(t0), (s + if *d == 0.0 { DOT * k } else { len }).min(t1));
                                if b > a {
                                    out.push([base + u * a, base + u * b]);
                                }
                            }
                            s += len;
                        }
                        r += 1.0;
                        #[cfg(any(test, feature = "oracles"))]
                        done(dashes.len());
                        work = work.saturating_add(dashes.len());
                        if out.len() > max || work > MAX_WORK {
                            return None;
                        }
                    }
                }
                if out.len() > max {
                    return None;
                }
            }
            j += 1.0;
        }
    }
    Some(out)
}

/// The most work (an edge tried against a line, a dash stepped over) one pattern may ask of a drawing, however dense it is.
pub const MAX_WORK: usize = 5_000_000;

#[cfg(any(test, feature = "oracles"))]
thread_local! {
    /// What [`strokes`] has done on this thread: the edges tried against a line, the dashes stepped over. The tests assert on it,
    /// not on time, which varies with the load of the machine.
    static DONE: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(any(test, feature = "oracles"))]
fn done(n: usize) {
    DONE.with(|d| d.set(d.get().saturating_add(n)));
}

/// The stretch of the line through `base` along unit `u` that lies in the box from `lo` to `hi`, as distances from `base`.
pub fn reach(base: P2, u: P2, lo: P2, hi: P2) -> Option<(f64, f64)> {
    let mut t = (f64::NEG_INFINITY, f64::INFINITY);
    for (b, d, a, z) in [(base.0, u.0, lo.0, hi.0), (base.1, u.1, lo.1, hi.1)] {
        if d.abs() < 1e-12 {
            if b < a || b > z {
                return None;
            }
        } else {
            let (x, y) = ((a - b) / d, (z - b) / d);
            t = (t.0.max(x.min(y)), t.1.min(x.max(y)));
        }
    }
    (t.0 < t.1).then_some(t)
}

/// Where the line through `base` along unit `u` (`n` square to it) is inside `rings`, as runs along it from `base`: it
/// crosses a ring's edge where the edge's ends lie on either side, and between each two crossings it's in or out by turns.
pub fn spans(rings: &[Vec<P2>], base: P2, u: P2, n: P2) -> Vec<(f64, f64)> {
    #[cfg(any(test, feature = "oracles"))]
    done(rings.iter().map(Vec::len).sum());
    let mut ts: Vec<f64> = Vec::new();
    for (a, b) in rings.iter().flat_map(|r| geom::ring_edges(r)) {
        let (sa, sb) = ((a - base).dot(n), (b - base).dot(n));
        if (sa > 0.0) != (sb > 0.0) {
            let x = a + (b - a) * (sa / (sa - sb));
            ts.push((x - base).dot(u));
        }
    }
    ts.sort_by(f64::total_cmp);
    ts.as_chunks::<2>().0.iter().map(|&[a, b]| (a, b)).filter(|(a, b)| b > a).collect()
}

/// A filled region type: its foreground and background patterns (none, nothing) and their colours, and whether it masks
/// what's under it, the paper showing through around its patterns.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilledRegionType {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub foreground: Option<String>,
    #[serde(default)]
    pub foreground_color: [u8; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub background: Option<String>,
    #[serde(default)]
    pub background_color: [u8; 3],
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub masking: bool,
}

impl FilledRegionType {
    /// An error saying what to fix, unless the patterns it names are `patterns`'.
    pub fn check(&self, name: &str, patterns: &BTreeMap<String, FillPattern>) -> Result<(), String> {
        for p in [&self.foreground, &self.background].into_iter().flatten() {
            if !patterns.contains_key(p) {
                let there: Vec<&str> = patterns.keys().map(String::as_str).collect();
                return Err(format!("filled region type `{name}`: there's no fill pattern `{p}` (there are: {})", there.join(", ")));
            }
        }
        Ok(())
    }
}

pub fn at_origin(p: &P2) -> bool {
    *p == P2(0.0, 0.0)
}

/// The fill pattern every project has, which fills solid: in English.
pub const SOLID_FILL: &str = msg!("Solid fill");

/// The filled region type a region takes unless told another, and the one Masking Region takes: in English.
pub const SOLID_BLACK: &str = msg!("Solid Black");

pub const MASKING: &str = msg!("Masking");

/// The fill patterns a project starts with, named in `language`: our own, drafting ones mm on paper and model ones mm in the
/// building.
pub fn patterns(language: Language) -> BTreeMap<String, FillPattern> {
    let drafting = |lines: Vec<HatchLine>| FillPattern { target: Target::Drafting, lines, ..Default::default() };
    let model = |lines: Vec<HatchLine>| FillPattern { target: Target::Model, lines, ..Default::default() };
    let s = HatchLine::simple;
    [
        (SOLID_FILL, drafting(Vec::new())),
        (msg!("Diagonal Up"), drafting(vec![s(45.0, 1.5)])),
        (msg!("Diagonal Down"), drafting(vec![s(135.0, 1.5)])),
        (msg!("Diagonal Crosshatch"), drafting(vec![s(45.0, 2.0), s(135.0, 2.0)])),
        (msg!("Crosshatch"), drafting(vec![s(0.0, 2.0), s(90.0, 2.0)])),
        (msg!("Horizontal"), drafting(vec![s(0.0, 1.5)])),
        (msg!("Vertical"), drafting(vec![s(90.0, 1.5)])),
        // A dot every mm, each row half a step along from the last.
        (msg!("Sand"), drafting(vec![HatchLine { shift: 0.5, dashes: vec![0.0, -1.0], ..s(0.0, 1.0) }])),
        // Courses 75 mm high; joints every 225 mm, half a brick along from one course to the next.
        (
            msg!("Brick 225 x 75"),
            model(vec![
                s(0.0, 75.0),
                HatchLine { angle: 90.0, origin: P2(0.0, 0.0), shift: 75.0, spacing: 112.5, dashes: vec![75.0, -75.0] },
            ]),
        ),
        (msg!("Tile 300"), model(vec![s(0.0, 300.0), s(90.0, 300.0)])),
    ]
    .into_iter()
    .map(|(n, p)| (language.word(n).to_string(), p))
    .collect()
}

pub fn default_patterns() -> BTreeMap<String, FillPattern> {
    patterns(Language::English)
}

/// The filled region types a project starts with, named in `language`.
pub fn region_types(language: Language) -> BTreeMap<String, FilledRegionType> {
    let fg = |p: &str| FilledRegionType { foreground: Some(language.word(p).to_string()), ..Default::default() };
    [
        (SOLID_BLACK, fg(SOLID_FILL)),
        ("Diagonal Up", fg("Diagonal Up")),
        ("Crosshatch", fg("Crosshatch")),
        ("Sand", fg("Sand")),
        ("Brick", fg("Brick 225 x 75")),
        (MASKING, FilledRegionType { masking: true, ..Default::default() }),
    ]
    .into_iter()
    .map(|(n, t)| (language.word(n).to_string(), t))
    .collect()
}

pub fn default_region_types() -> BTreeMap<String, FilledRegionType> {
    region_types(Language::English)
}

/// The type a filled region takes unless told another, of `types` in `language`: Solid Black by the name the language gives it,
/// else by its English name (the types of a file from before they were named in a language), else the first.
pub fn default_region_type(types: &BTreeMap<String, FilledRegionType>, language: Language) -> Option<&String> {
    [language.word(SOLID_BLACK), SOLID_BLACK]
        .into_iter()
        .find_map(|n| types.get_key_value(n).map(|(k, _)| k))
        .or_else(|| types.keys().next())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn square(x: f64, y: f64, s: f64) -> Vec<P2> {
        vec![P2(x, y), P2(x + s, y), P2(x + s, y + s), P2(x, y + s)]
    }

    const ALL: (P2, P2) = (P2(-1e6, -1e6), P2(1e6, 1e6));

    #[test]
    fn a_placed_pattern_turns_its_lines_by_its_angle() {
        let p = FillPattern { target: Target::Model, lines: vec![HatchLine::simple(0.0, 1000.0)], ..Default::default() };
        let rings = vec![square(0.0, 0.0, 5000.0)];
        let flat = strokes_placed(&p, &rings, 1.0, ALL, 10_000, (P2(0.0, 0.0), 0.0)).unwrap();
        let turned = strokes_placed(&p, &rings, 1.0, ALL, 10_000, (P2(0.0, 0.0), 30.0)).unwrap();
        let heading = |s: &[P2; 2]| (s[1].1 - s[0].1).atan2(s[1].0 - s[0].0).to_degrees();
        assert!(flat.iter().all(|s| heading(s).abs() < 1e-6), "level at 0°");
        // 30° counter-clockwise: every line now runs up at 30°, or down at its opposite.
        let turned_off: Vec<f64> = turned.iter().map(heading).filter(|a| a.abs() > 1e-6).collect();
        assert!(!turned_off.is_empty(), "the lines turned");
        assert!(turned_off.iter().all(|a| (a.abs() - 30.0).abs() < 1e-6), "{turned_off:?}");
    }

    #[test]
    fn a_family_of_lines_fills_inside_the_outline_and_not_its_hole() {
        let p = FillPattern { target: Target::Model, lines: vec![HatchLine::simple(0.0, 100.0)], ..Default::default() };
        let rings = vec![square(0.0, 0.0, 1000.0), square(400.0, 400.0, 200.0)];
        let s = strokes(&p, &rings, 1.0, ALL, 10_000).unwrap();
        // Lines at y = 0 … 900 (an edge's lower side is inside, its upper side out, so 1000 is left out); those through the
        // hole broken round it.
        let at = |y: f64| s.iter().filter(|l| (l[0].1 - y).abs() < 1e-9).count();
        assert_eq!((at(0.0), at(100.0), at(500.0), at(1000.0)), (1, 1, 2, 0));
        let length: f64 = s.iter().map(|l| l[0].dist(l[1])).sum();
        assert!((length - (10.0 * 1000.0 - 2.0 * 200.0)).abs() < 1e-6, "{length}");
        assert!(s.iter().all(|l| !(l[0].0 > 400.0 && l[1].0 < 600.0 && l[0].1 > 400.0 && l[0].1 < 600.0)), "none inside the hole");
    }

    #[test]
    fn a_drafting_patterns_lengths_grow_with_the_scale_and_dashes_and_dots_repeat_along_it() {
        let p = FillPattern {
            target: Target::Drafting,
            lines: vec![HatchLine { dashes: vec![2.0, -1.0, 0.0, -1.0], ..HatchLine::simple(0.0, 1.0) }],
            ..Default::default()
        };
        let ring = vec![square(0.0, 0.0, 400.0)];
        // At 1 : 100 a mm of paper is 100 mm: lines 100 apart, a 200 dash, a dot, every 400.
        let s = strokes(&p, &ring, 100.0, ALL, 10_000).unwrap();
        let row: Vec<&[P2; 2]> = s.iter().filter(|l| (l[0].1 - 100.0).abs() < 1e-9).collect();
        assert_eq!(row.len(), 2, "{row:?}");
        assert!((row[0][1].0 - row[0][0].0 - 200.0).abs() < 1e-9 && (row[1][1].0 - row[1][0].0 - 15.0).abs() < 1e-9, "{row:?}");
        assert_eq!(s.iter().map(|l| l[0].1).fold(0.0, f64::max), 300.0);
    }

    #[test]
    fn running_bond_staggers_its_joints_half_a_brick_course_by_course() {
        let brick = &default_patterns()["Brick 225 x 75"];
        let s = strokes(brick, &[square(1.0, 1.0, 1000.0)], 1.0, ALL, 100_000).unwrap();
        let joints = |y: f64| {
            let mut x: Vec<f64> =
                s.iter().filter(|l| l[0].0 == l[1].0 && l[0].1.min(l[1].1) < y && l[0].1.max(l[1].1) > y).map(|l| l[0].0).collect();
            x.sort_by(f64::total_cmp);
            x
        };
        let (first, second) = (joints(40.0), joints(115.0));
        assert!(first.iter().all(|x| (x / 225.0).fract().abs() < 1e-9 || (x / 225.0).fract() > 1.0 - 1e-9), "{first:?}");
        assert!(second.iter().all(|x| ((x - 112.5) / 225.0).fract().abs() < 1e-9), "{second:?}");
    }

    #[test]
    fn too_dense_a_pattern_draws_nothing_rather_than_too_much() {
        let p = &default_patterns()["Diagonal Up"];
        assert_eq!(strokes(p, &[square(0.0, 0.0, 1e6)], 0.001, ALL, 10_000), None);
        assert!(strokes(&default_patterns()[SOLID_FILL], &[square(0.0, 0.0, 10.0)], 1.0, ALL, 10).is_some_and(|s| s.is_empty()));
    }

    #[test]
    fn patterns_are_checked_and_a_simple_one_is_read_back_as_its_angle_spacing_and_crosshatch() {
        assert_eq!(default_patterns()["Crosshatch"].simple(), Some((0.0, 2.0, true)));
        assert_eq!(default_patterns()["Diagonal Down"].simple(), Some((135.0, 1.5, false)));
        assert_eq!(default_patterns()["Brick 225 x 75"].simple(), None);
        for (n, p) in default_patterns() {
            assert_eq!(p.check(&n), Ok(()));
        }
        let bad = FillPattern { target: Target::Drafting, lines: vec![HatchLine::simple(0.0, 0.0)], ..Default::default() };
        assert!(bad.check("x").unwrap_err().contains("apart"));
        let gapless =
            FillPattern { lines: vec![HatchLine { dashes: vec![1.0, 2.0], ..HatchLine::simple(0.0, 1.0) }], ..Default::default() };
        assert!(gapless.check("x").unwrap_err().contains("space"));
        for (n, t) in default_region_types() {
            assert_eq!(t.check(&n, &default_patterns()), Ok(()));
        }
    }

    /// What `f` did, in [`super::done`]'s steps.
    fn counted<T>(f: impl FnOnce() -> T) -> (T, usize) {
        let before = super::DONE.with(std::cell::Cell::get);
        (f(), super::DONE.with(std::cell::Cell::get) - before)
    }

    #[test]
    fn a_pattern_over_more_than_the_view_shows_draws_only_what_the_view_shows() {
        // Sand at 1 : 100 over 200 m square, seen through a window 20 by 15 m: 200 rows of 200 dots, not 2000 dots in each of them.
        let sand = &default_patterns()["Sand"];
        let window = (P2(90_000.0, 90_000.0), P2(110_000.0, 105_000.0));
        let s = strokes(sand, &[square(0.0, 0.0, 200_000.0)], 100.0, window, 50_000).expect("what the window holds is under the cap");
        assert!((30_000..=50_000).contains(&s.len()), "{}", s.len());
        assert!(s.iter().all(|l| l.iter().all(|q| q.0 >= 90_000.0 - 1e-6 && q.0 <= 110_000.0 + 1e-6)), "none past the window");
    }

    #[test]
    fn a_dense_pattern_over_an_outline_of_thousands_of_corners_is_refused_in_time() {
        let p = FillPattern {
            target: Target::Model,
            lines: (0..32).map(|i| HatchLine::simple(f64::from(i) * 5.0, 20.0)).collect(),
            ..Default::default()
        };
        let ring: Vec<P2> = (0..10_000)
            .map(|i| {
                let a = std::f64::consts::TAU * f64::from(i) / 10_000.0;
                P2(1e5 * a.cos(), 1e5 * a.sin())
            })
            .collect();
        let (r, steps) = counted(|| strokes(&p, &[ring], 1.0, (P2(-1e5, -1e5), P2(1e5, 1e5)), 50_000));
        assert_eq!(r, None);
        // Refused from the count of lines times the count of edges, before any line was tried against one.
        assert_eq!(steps, 0, "{steps} steps");
    }

    #[test]
    fn dots_a_twentieth_of_a_millimetre_apart_cost_a_bounded_amount() {
        let p = FillPattern {
            target: Target::Model,
            lines: vec![HatchLine { dashes: vec![0.0, -0.05], ..HatchLine::simple(0.0, 10_000.0) }],
            ..Default::default()
        };
        assert_eq!(p.check("dots"), Ok(()));
        let (r, steps) = counted(|| strokes(&p, &[square(0.0, 0.0, 100_000.0)], 1.0, (P2(-1.0, -1.0), P2(101_000.0, 101_000.0)), 50_000));
        assert_eq!(r, None);
        assert!(steps <= super::MAX_WORK, "{steps} steps");
    }
}
