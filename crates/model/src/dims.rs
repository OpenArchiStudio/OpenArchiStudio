//! Dimension types, as Revit's: how a dimension draws (its string, ticks, lines and witness lines) and letters its
//! numbers (a font, a size, bold, italic, underline, a width factor, an offset from its line, an opaque or transparent
//! background, which way it reads, its units and rounding, and the symbols a radius, a diameter and equal segments
//! show). Lengths are mm on paper, so a dimension reads the same at any scale. A project starts with two: diagonal
//! ticks, which aligned, linear, angular and arc length dimensions take, and arrows, which radial and diameter ones do.

use crate::geom::P2;
use crate::ids::Key;
use crate::model::DimKind;
use crate::model::Face;
use crate::model::Model;
use crate::model::Orient;
use crate::model::Reference;
use crate::pen::Pen;
use crate::text::TextType;
use crate::units::Units;
pub use openarchistudio_parametric::dims::*;
use serde::Deserialize;
use serde::Serialize;
use std::collections::BTreeMap;

/// Lengths in dimension strings of one view, including its appearances
/// on sheets. Explicit units and precision on a dimension type take
/// precedence. Model coordinates and editable values remain in mm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DimensionFormat {
    pub units: Units,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub trim_zeros: bool,
}

impl DimensionFormat {
    /// Round before suppressing fractional zeros. A type's explicit
    /// precision is part of its lettering and stays as specified.
    pub fn length(self, style: &DimensionType, mm: f64) -> String {
        let mut text = style.length(self.units, self.decimals, mm);
        if self.trim_zeros && style.units.is_none() && style.decimals.is_none() && text.contains('.') {
            let digits = text.strip_suffix('\'').unwrap_or(&text);
            let end = digits.len();
            let keep = digits.trim_end_matches('0').trim_end_matches('.').len();
            text.replace_range(keep..end, "");
        }
        text
    }

    pub fn check(&self) -> Result<(), String> {
        if let Some(n) = self.decimals
            && !self.units.decimals().is_some_and(|range| range.contains(&n))
        {
            return Err(format!("invalid dimension precision {n} for {:?}", self.units));
        }
        Ok(())
    }
}

impl Model {
    pub fn dimension_format(&self, view: impl Key) -> DimensionFormat {
        crate::graphics::graphics_of(self, view).and_then(|g| g.dimension_format).unwrap_or(DimensionFormat {
            units: self.units,
            decimals: self.decimals,
            trim_zeros: false,
        })
    }
}

/// The type aligned, linear, angular and arc length dimensions start in.
pub const DIAGONAL: &str = "Diagonal - 2.5mm Arial";

/// The type radial and diameter dimensions start in.
pub const ARROW: &str = "Arrow - 2.5mm Arial";

/// Characters a prefix, suffix, symbol or any of a dimension's own texts may have.
pub const MAX_DIM_TEXT: usize = 200;

/// A custom label may keep its live measurement between literal words.
/// This is the only substitution, independent of the source file format.
pub const MEASURED_VALUE: &str = "{value}";

pub fn custom_label(template: &str, measured: &str) -> String {
    template.replace(MEASURED_VALUE, measured)
}

/// How a dimension of several segments is drawn: Revit's Dimension String Type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DimString {
    /// Segment after segment, on one line.
    #[default]
    Continuous,
    /// Each from the first reference, on lines stacked out from `at`.
    Baseline,
    /// On one line, each witness line with its distance from the first.
    Ordinate,
}

/// What marks where a witness line meets the dimension line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Tick {
    #[default]
    Diagonal,
    /// A filled arrowhead.
    Arrow,
    /// An arrowhead of two strokes.
    OpenArrow,
    HollowArrow,
    WideArrow,
    WideOpenArrow,
    WideHollowArrow,
    NotchedArrow,
    NotchedOpenArrow,
    NotchedHollowArrow,
    /// A filled dot.
    Dot,
    Ring,
    CrossedRing,
    Target,
    HalfDiagonal,
    RightAngle,
    Crossbar,
    Chevron,
    None,
}

impl Tick {
    /// Arrowheads belong to each adjacent span. A slash or circle is
    /// centred on the witness shared by the two spans and painted once.
    pub fn directional(self) -> bool {
        use Tick::*;
        matches!(
            self,
            Arrow
                | OpenArrow
                | HollowArrow
                | WideArrow
                | WideOpenArrow
                | WideHollowArrow
                | NotchedArrow
                | NotchedOpenArrow
                | NotchedHollowArrow
                | RightAngle
                | Chevron
        )
    }

    /// Marker coordinates in the dimension line's local frame, with x
    /// pointing into the measured interval and y across it. Paper and
    /// model projections supply their own transform and pen.
    pub fn paths(self, size: f64, mut emit: impl FnMut(Vec<[f64; 2]>, bool)) {
        use Tick::*;
        if size <= 0. {
            return;
        }
        let half = size * 0.5;
        let radius = half * 0.5;
        let circle = |r: f64| {
            (0..=24)
                .map(|i| {
                    let a = std::f64::consts::TAU * f64::from(i) / 24.;
                    [r * a.cos(), r * a.sin()]
                })
                .collect::<Vec<_>>()
        };
        match self {
            None => {}
            Diagonal | HalfDiagonal => {
                let d = half * std::f64::consts::FRAC_1_SQRT_2;
                let end = if self == Diagonal { d } else { 0. };
                emit(vec![[-d, -d], [end, end]], false);
            }
            Dot | Ring | CrossedRing | Target => {
                emit(circle(radius), self == Dot);
                if self == CrossedRing {
                    emit(vec![[0., -radius], [0., radius]], false);
                } else if self == Target {
                    emit(circle(radius * 0.5), true);
                }
            }
            Crossbar => emit(vec![[0., -half], [0., half]], false),
            RightAngle => emit(vec![[0., -half], [0., 0.], [half, 0.]], false),
            Chevron => emit(vec![[size, half], [radius, half], [0., 0.], [radius, -half], [size, -half]], false),
            _ => {
                let wide = matches!(self, WideArrow | WideHollowArrow | WideOpenArrow);
                let notched = matches!(self, NotchedArrow | NotchedHollowArrow | NotchedOpenArrow);
                let fill = matches!(self, Arrow | WideArrow | NotchedArrow);
                let closed = matches!(self, HollowArrow | WideHollowArrow | NotchedHollowArrow);
                let y = if wide { size * std::f64::consts::FRAC_1_SQRT_2 } else { size * 0.268 };
                let x = if wide { y } else { size };
                let a = [x, y];
                let b = [x, -y];
                let tip = [0., 0.];
                let notch = [0.72 * x, 0.];
                if notched && fill {
                    emit(vec![a, tip, notch], true);
                    emit(vec![b, tip, notch], true);
                } else {
                    let mut path = vec![a, tip, b];
                    if closed {
                        if notched {
                            path.push(notch);
                        }
                        path.push(a);
                    } else if notched {
                        path.insert(0, [0.84 * x, 0.44 * y]);
                        path.push([0.84 * x, -0.44 * y]);
                    }
                    emit(path, fill);
                }
            }
        }
    }
}

/// How far each witness line reaches on paper.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Witness {
    Hidden,
    /// A short stroke normal to the dimension line, centred on the station.
    Short,
    /// `witness_gap` off what it measures.
    #[default]
    GapToElement,
    /// Extend a fixed distance towards the measured element.
    Fixed,
}

/// Whether the paper shows behind a dimension's numbers, hiding what they cross.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Background {
    #[default]
    Opaque,
    Transparent,
}

/// Location of an automatic number relative to the dimension line.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextPosition {
    #[default]
    Above,
    Inline,
    Below,
}

/// How automatically positioned numbers share space on a dimension chain.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TextFit {
    Classic,
    #[default]
    Flexible,
    Centred,
    None,
}

/// One measured interval in paper mm. All offsets are relative to its
/// midpoint in witness order. Manual numbers occupy space but never move.
pub struct NumberSpace {
    pub adjacent: [Option<usize>; 2],
    pub offset: [f64; 2],
    fit: TextFit,
    below: bool,
    shift: bool,
    fixed: bool,
    span: f64,
    width: f64,
    height: f64,
    usual: f64,
    gap: f64,
    reverse: f64,
}

impl NumberSpace {
    pub fn new(t: &DimensionType, text: &str, span: f64, direction: (f64, f64), manual: Option<[f64; 2]>) -> Self {
        let ty = t.lettering();
        let layout = crate::text::layout(&ty, text, &crate::text::styles(&ty, text, false, &[]));
        let (cos, sin) = if t.horizontal_text { direction } else { (1., 0.) };
        let rows = layout.lines.first().zip(layout.lines.last()).map_or(0., |(a, b)| b.baseline - a.baseline);
        let text_height = t.text_size + rows;
        let width = cos.abs() * layout.width + sin.abs() * text_height;
        let height = cos.abs() * text_height + sin.abs() * layout.width;
        let gap = if t.text_fit == TextFit::Centred && t.overlap_markers || t.text_only { 0. } else { t.tick_size * 0.4 };
        let above = t.label_height();
        Self {
            adjacent: [None, None],
            offset: manual.unwrap_or([0., above]),
            fit: t.text_fit,
            below: t.allow_below && t.text_fit != TextFit::Classic,
            shift: t.text_fit == TextFit::Classic || t.shift_neighbours,
            fixed: manual.is_some() || t.text_fit == TextFit::None,
            span,
            width,
            height,
            usual: above,
            gap,
            reverse: if above == 0. { -height - t.text_offset } else { -above },
        }
    }

    fn fits(&self) -> bool {
        self.width + 2. * self.gap <= self.span
    }

    pub fn arrange(numbers: &mut [Self]) {
        if numbers.iter().all(|n| n.fixed) || numbers.iter().all(|n| !n.fixed && n.fits()) {
            return;
        }
        // A projected view can interleave unrelated chains. Walk by
        // witness, so neither the element IDs nor worker order set priority.
        let mut visited = vec![false; numbers.len()];
        let mut placed: Vec<_> = numbers.iter().map(|n| n.fixed).collect();
        let mut chain = Vec::new();
        // Start at free ends first. A closed chain has no such end.
        let starts: Vec<_> = (0..numbers.len()).filter(|&i| numbers[i].adjacent[0].is_none()).collect();
        for start in starts.into_iter().chain(0..numbers.len()) {
            if visited[start] {
                continue;
            }
            chain.clear();
            let mut cursor = Some(start);
            let mut x = 0.;
            while let Some(i) = cursor {
                if visited[i] {
                    break;
                }
                visited[i] = true;
                let n = &numbers[i];
                chain.push((i, x + n.span * 0.5));
                x += n.span;
                cursor = n.adjacent[1];
            }
            Self::sideways(numbers, &chain);
            Self::separate_rows(numbers, &mut chain, &mut placed);
        }
    }

    fn sideways(numbers: &mut [Self], chain: &[(usize, f64)]) {
        for &(i, _) in chain {
            let current = &numbers[i];
            if current.fixed || current.fits() {
                continue;
            }
            let [left, right] = current.adjacent;
            let outside = (current.span + current.width) * 0.5 + current.gap;
            let reverse = current.reverse;
            let raised = current.usual + (current.height * 1.2).copysign(current.usual);
            if current.fit == TextFit::Centred {
                if current.gap > 0. {
                    numbers[i].offset[1] = if current.below { reverse } else { raised };
                }
                continue;
            }
            // A free end needs no second row. Prefer the larger gap beside
            // an adjacent number over putting two short labels in one gap.
            let (Some(a), Some(b)) = (left, right) else {
                numbers[i].offset[0] = if left.is_none() && right.is_some() { -outside } else { outside };
                continue;
            };
            let mut best = None;
            let mut room = f64::NEG_INFINITY;
            for (j, side) in [(a, -1.), (b, 1.)] {
                let next = &numbers[j];
                if !next.fixed && !next.fits() {
                    continue;
                }
                let free = (next.span - next.width) * 0.5;
                let available = free + side * next.offset[0];
                let needed = current.width + current.gap + next.gap;
                let shift = (needed - available).max(0.);
                if shift > 0. && (!current.shift || next.fixed || shift > free - side * next.offset[0] - next.gap) {
                    continue;
                }
                if available > room {
                    best = Some((j, side, shift));
                    room = available;
                }
            }
            if let Some((j, side, shift)) = best {
                numbers[j].offset[0] += side * shift;
                numbers[i].offset[0] = side * outside;
                continue;
            }
            numbers[i].offset = if current.below { [outside, reverse] } else { [0., raised] };
        }
    }

    // Two short intervals can borrow the same space or meet a manually
    // moved label several spans away. Reserve manual labels first, then
    // numbers which fit, then displaced ones. Only compare nearby ink.
    fn separate_rows(numbers: &mut [Self], chain: &mut [(usize, f64)], placed: &mut [bool]) {
        if chain.len() < 2 {
            return;
        }
        let mut widest: f64 = 0.;
        for (i, x) in chain.iter_mut() {
            let n = &numbers[*i];
            *x += n.offset[0];
            widest = widest.max(n.width);
        }
        chain.sort_by(|a, b| a.1.total_cmp(&b.1));
        let mut blocked = Vec::new();
        for fits in [true, false] {
            for &(i, x) in chain.iter() {
                let n = &numbers[i];
                if placed[i] || n.fits() != fits {
                    continue;
                }
                let reach = (widest + n.width) * 0.5;
                let sign = 1_f64.copysign(n.usual);
                let first = chain.partition_point(|&(_, u)| u < x - reach);
                blocked.clear();
                for &(j, u) in &chain[first..] {
                    if u > x + reach {
                        break;
                    }
                    let other = &numbers[j];
                    if placed[j] && (u - x).abs() < (n.width + other.width) * 0.5 {
                        let pad = (n.height + other.height) * 0.5 + n.height.min(other.height) * 0.1;
                        let y = sign * other.offset[1];
                        blocked.push((y - pad, y + pad));
                    }
                }
                placed[i] = true;
                let clear = |y: f64| !blocked.iter().any(|&(a, b)| a < sign * y && sign * y < b);
                if clear(n.offset[1]) {
                    continue;
                }
                if n.below && clear(n.reverse) {
                    numbers[i].offset[1] = n.reverse;
                    continue;
                }
                // Find the nearest clear row on the normal side, without
                // jumping past unrelated notes placed far from the line.
                blocked.sort_unstable_by(|a, b| a.0.total_cmp(&b.0));
                let mut y = n.usual.abs();
                if !fits {
                    y += n.height * 1.2;
                }
                for &(lo, hi) in &blocked {
                    if lo < y {
                        y = y.max(hi);
                    }
                }
                numbers[i].offset[1] = sign * y;
            }
        }
    }
}

/// Which way the numbers of a dimension running up the page read: Revit's Read Convention. Up, then left: from the
/// bottom up, read from the right of the page; up, then right: from the top down, read from the left.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    #[default]
    UpThenLeft,
    UpThenRight,
}

/// Local lettering for a single number. Markers, units, witness lines and
/// placement rules always belong to the dimension type.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NumberStyle {
    pub font: String,
    pub text_size: f64,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub width_factor: f64,
    pub tracking: f64,
    pub horizontal_text: bool,
    pub text_number: u8,
    pub background: Background,
    pub background_number: u8,
    pub framed: bool,
    pub frame_number: u8,
}

impl From<&DimensionType> for NumberStyle {
    fn from(t: &DimensionType) -> Self {
        Self {
            font: t.font.clone(),
            text_size: t.text_size,
            bold: t.bold,
            italic: t.italic,
            underline: t.underline,
            width_factor: t.width_factor,
            tracking: t.tracking,
            horizontal_text: t.horizontal_text,
            text_number: t.text_number,
            background: t.background,
            background_number: t.background_number,
            framed: t.framed,
            frame_number: t.frame_number,
        }
    }
}

impl NumberStyle {
    pub fn apply(&self, t: &mut DimensionType) {
        t.font = self.font.clone();
        t.text_size = self.text_size;
        t.bold = self.bold;
        t.italic = self.italic;
        t.underline = self.underline;
        t.width_factor = self.width_factor;
        t.tracking = self.tracking;
        t.horizontal_text = self.horizontal_text;
        t.text_number = self.text_number;
        t.background = self.background;
        t.background_number = self.background_number;
        t.framed = self.framed;
        t.frame_number = self.frame_number;
    }

    pub fn check(&self, name: &str) -> Result<(), String> {
        let mut t = DimensionType::default();
        self.apply(&mut t);
        t.check(name)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DimensionType {
    #[serde(default)]
    pub string: DimString,
    #[serde(default)]
    pub tick: Tick,
    #[serde(default = "tick_size")]
    pub tick_size: f64,
    #[serde(default = "line_pen")]
    pub line_pen: Pen,
    #[serde(default = "tick_pen")]
    pub tick_pen: Pen,
    /// Optional indices in the pen set of the view or placed drawing.
    /// Zero inherits the element pen or the type's own colour and weight.
    #[serde(default)]
    pub line_number: u8,
    #[serde(default)]
    pub marker_number: u8,
    #[serde(default)]
    pub text_number: u8,
    #[serde(default)]
    pub color: [u8; 3],
    /// How far the dimension line runs past its outermost witness lines.
    #[serde(default = "extension")]
    pub line_extension: f64,
    #[serde(default)]
    pub witness: Witness,
    #[serde(default = "witness_length")]
    pub witness_length: f64,
    #[serde(default = "witness_gap")]
    pub witness_gap: f64,
    /// How far a witness line runs past the dimension line.
    #[serde(default = "extension")]
    pub witness_extension: f64,
    /// How far apart a baseline string's lines are.
    #[serde(default = "baseline_spacing")]
    pub baseline_spacing: f64,
    /// A cross at a radial or diameter dimension's centre.
    #[serde(default = "yes")]
    pub centre_mark: bool,
    #[serde(default = "font")]
    pub font: String,
    #[serde(default = "text_size")]
    pub text_size: f64,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default = "one")]
    pub width_factor: f64,
    /// Scale the spacing between successive glyphs without stretching the glyphs.
    #[serde(default = "one")]
    pub tracking: f64,
    #[serde(default)]
    pub horizontal_text: bool,
    /// How far its numbers stand off the dimension line.
    #[serde(default = "text_offset")]
    pub text_offset: f64,
    #[serde(default)]
    pub text_position: TextPosition,
    #[serde(default)]
    pub text_fit: TextFit,
    #[serde(default = "yes")]
    pub allow_below: bool,
    #[serde(default)]
    pub shift_neighbours: bool,
    #[serde(default)]
    pub overlap_markers: bool,
    #[serde(default)]
    pub text_only: bool,
    #[serde(default)]
    pub background: Background,
    /// Zero uses unprinted paper, independent of the dimension's own pen.
    #[serde(default)]
    pub background_number: u8,
    #[serde(default)]
    pub framed: bool,
    #[serde(default)]
    pub frame_number: u8,
    #[serde(default)]
    pub read: Read,
    /// Its own units, else the project's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub units: Option<Units>,
    /// Places after the point, in mm, cm, m or decimal feet; else as the units show them.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub decimals: Option<u8>,
    #[serde(default = "radius_symbol")]
    pub radius_symbol: String,
    #[serde(default = "diameter_symbol")]
    pub diameter_symbol: String,
    #[serde(default = "equality_text")]
    pub equality_text: String,
}

fn tick_size() -> f64 {
    2.0
}

fn line_pen() -> Pen {
    Pen::PROJECTION
}

fn tick_pen() -> Pen {
    Pen::HEAVY
}

fn extension() -> f64 {
    0.8
}

fn witness_length() -> f64 {
    5.0
}

fn witness_gap() -> f64 {
    0.6
}

fn baseline_spacing() -> f64 {
    7.0
}

fn yes() -> bool {
    true
}

fn font() -> String {
    crate::text::ARIAL.into()
}

fn text_size() -> f64 {
    2.5
}

fn one() -> f64 {
    1.0
}

fn text_offset() -> f64 {
    1.0
}

fn radius_symbol() -> String {
    "R".into()
}

fn diameter_symbol() -> String {
    "Ø".into()
}

fn equality_text() -> String {
    "EQ".into()
}

impl Default for DimensionType {
    fn default() -> DimensionType {
        DimensionType {
            string: DimString::Continuous,
            tick: Tick::Diagonal,
            tick_size: tick_size(),
            line_pen: line_pen(),
            tick_pen: tick_pen(),
            line_number: 0,
            marker_number: 0,
            text_number: 0,
            color: [0, 0, 0],
            line_extension: extension(),
            witness: Witness::GapToElement,
            witness_length: witness_length(),
            witness_gap: witness_gap(),
            witness_extension: extension(),
            baseline_spacing: baseline_spacing(),
            centre_mark: true,
            font: font(),
            text_size: text_size(),
            bold: false,
            italic: false,
            underline: false,
            width_factor: 1.0,
            tracking: 1.0,
            horizontal_text: false,
            text_offset: text_offset(),
            text_position: TextPosition::Above,
            text_fit: TextFit::Flexible,
            allow_below: true,
            shift_neighbours: false,
            overlap_markers: false,
            text_only: false,
            background: Background::Opaque,
            background_number: 0,
            framed: false,
            frame_number: 0,
            read: Read::UpThenLeft,
            units: None,
            decimals: None,
            radius_symbol: radius_symbol(),
            diameter_symbol: diameter_symbol(),
            equality_text: equality_text(),
        }
    }
}

impl DimensionType {
    pub fn label_height(&self) -> f64 {
        let h = self.text_offset + self.text_size * 0.5;
        match self.text_position {
            TextPosition::Above => h,
            TextPosition::Inline => 0.,
            TextPosition::Below => -h,
        }
    }

    /// Signed limits along the normal pointing from the dimension line
    /// towards the reference. All three distances are in paper millimetres.
    pub fn witness_span(&self, distance: f64) -> Option<(f64, f64)> {
        let ext = self.witness_extension;
        let reach = match self.witness {
            Witness::Hidden => return None,
            Witness::Short => ext,
            Witness::Fixed => self.witness_length,
            Witness::GapToElement if distance <= self.witness_gap => ext,
            Witness::GapToElement => distance - self.witness_gap,
        };
        (reach + ext > 0.).then_some((-ext, reach))
    }

    /// An error saying what to fix, unless it is one a dimension can be drawn in.
    pub fn check(&self, name: &str) -> Result<(), String> {
        let who = format!("dimension type `{name}`");
        let n = self.font.trim().chars().count();
        if n == 0 || n > crate::model::MAX_TEXT || self.font.chars().any(char::is_control) {
            return Err(format!("{who}: a font is named by up to {} characters", crate::model::MAX_TEXT));
        }
        if !(self.text_size > 0.0 && self.text_size <= 100.0) {
            return Err(format!("{who}: its text size, {} mm, isn't above 0 and at most 100", self.text_size));
        }
        if !(0.1..=10.0).contains(&self.width_factor) {
            return Err(format!("{who}: its width factor, {}, isn't from 0.1 to 10", self.width_factor));
        }
        if !(0.1..=10.0).contains(&self.tracking) {
            return Err(format!("{who}: its tracking, {}, isn't from 0.1 to 10", self.tracking));
        }
        for (what, x) in [
            ("tick size", self.tick_size),
            ("dimension line extension", self.line_extension),
            ("witness line length", self.witness_length),
            ("witness line gap", self.witness_gap),
            ("witness line extension", self.witness_extension),
            ("baseline spacing", self.baseline_spacing),
            ("text offset", self.text_offset),
        ] {
            if !(0.0..=50.0).contains(&x) {
                return Err(format!("{who}: its {what}, {x} mm on paper, isn't from 0 to 50"));
            }
        }
        if self.decimals.is_some_and(|d| d > 6) {
            return Err(format!("{who}: it rounds to at most 6 places, not {}", self.decimals.unwrap_or_default()));
        }
        for (what, t) in
            [("radius symbol", &self.radius_symbol), ("diameter symbol", &self.diameter_symbol), ("equality text", &self.equality_text)]
        {
            dim_text(&who, what, t)?;
        }
        Ok(())
    }

    /// The text type its numbers are lettered in.
    pub fn lettering(&self) -> TextType {
        TextType {
            font: self.font.clone(),
            size: self.text_size,
            bold: self.bold,
            italic: self.italic,
            underline: self.underline,
            width_factor: self.width_factor,
            tracking: self.tracking,
            color: self.color,
            ..TextType::default()
        }
    }

    /// A length as it shows one, in `project` units unless it has its own, to its own decimals, else (in the project's
    /// units) the project's `project_decimals`.
    pub fn length(&self, project: Units, project_decimals: Option<u8>, mm: f64) -> String {
        match self.units {
            Some(own) => rounded(own, self.decimals, mm),
            None if self.decimals.is_some() => rounded(project, self.decimals, mm),
            None => project.length_to(mm, project_decimals),
        }
    }
}

/// A length in `units` to `decimals`, signed as `signs` says. Rounding comes first: -0.0004 m at three places is
/// `±0.000`, not `-0.000`.
pub fn signed(units: Units, decimals: Option<u8>, signs: &Signs, mm: f64) -> String {
    let zero = rounded(units, decimals, 0.0);
    signed_text(rounded(units, decimals, mm), &zero, signs)
}

/// `shown` with the sign `signs` asks for; `zero` is how zero reads in the same units and precision, so a value that
/// rounds to nothing is the zero sign. A negative value keeps its `-`. A suffix sign follows the number, as Dutch
/// elevations write it, and `text` stands outside the sign: `P+3000` before the number, `3000+P` after it. A number
/// with no sign is left plain, so a plain zero reads `0` whatever its text.
pub fn signed_text(shown: String, zero: &str, signs: &Signs) -> String {
    let magnitude = shown.strip_prefix('-').unwrap_or(&shown);
    let sign = if magnitude == zero {
        match signs.zero {
            ZeroSign::Signed => "±",
            ZeroSign::Plain => "",
        }
    } else if shown.starts_with('-') {
        "-"
    } else {
        match signs.positive {
            PositiveSign::Always => "+",
            PositiveSign::Never => "",
        }
    };
    if sign.is_empty() {
        return magnitude.to_string();
    }
    let text = signs.text.as_deref().filter(|t| !t.trim().is_empty()).unwrap_or("");
    if signs.suffix { format!("{magnitude}{sign}{text}") } else { format!("{text}{sign}{magnitude}") }
}

/// An error unless `t`, a dimension's or a type's `what`, is up to [`MAX_DIM_TEXT`] characters on one line.
pub fn dim_text(who: &str, what: &str, t: &str) -> Result<(), String> {
    if t.chars().count() > MAX_DIM_TEXT || t.chars().any(char::is_control) {
        return Err(format!("{who}: its {what} is up to {MAX_DIM_TEXT} characters on one line"));
    }
    Ok(())
}

/// The dimension types a project starts with.
pub fn types() -> BTreeMap<String, DimensionType> {
    BTreeMap::from([
        (DIAGONAL.to_string(), DimensionType::default()),
        (ARROW.to_string(), DimensionType { tick: Tick::Arrow, tick_size: 2.5, ..DimensionType::default() }),
    ])
}

/// The type a new dimension of `kind` gets when none is named: [`ARROW`] for a radius or a diameter, else [`DIAGONAL`];
/// else the first there is.
pub fn default_type(types: &BTreeMap<String, DimensionType>, kind: DimKind) -> Option<&String> {
    let wanted = if matches!(kind, DimKind::Radial | DimKind::Diameter) { ARROW } else { DIAGONAL };
    types.get_key_value(wanted).map(|(k, _)| k).or_else(|| types.keys().next())
}

/// How the desktop's Dimension tool lays a dimension between what was picked: as the cursor says (between points only:
/// aligned among them, else horizontal or vertical, [`Orient::follow`]), aligned, horizontal or vertical.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Placing {
    #[default]
    Auto,
    Aligned,
    Horizontal,
    Vertical,
}

impl Placing {
    pub const ALL: [Placing; 4] = [Placing::Auto, Placing::Aligned, Placing::Horizontal, Placing::Vertical];

    /// The next, as Space steps through them.
    pub fn next(self) -> Placing {
        match self {
            Placing::Auto => Placing::Aligned,
            Placing::Aligned => Placing::Horizontal,
            Placing::Horizontal => Placing::Vertical,
            Placing::Vertical => Placing::Auto,
        }
    }

    /// The kind and orientation of a dimension placed this way through `at` between `refs`. A line picked fixes the way
    /// an automatic one runs: square to it.
    pub fn kind(self, m: &Model, refs: &[Reference], at: P2) -> (DimKind, Option<Orient>) {
        self.kind_in(m, None, refs, at)
    }

    pub fn kind_in(self, m: &Model, view: Option<crate::ids::Guid>, refs: &[Reference], at: P2) -> (DimKind, Option<Orient>) {
        match self {
            Placing::Aligned => (DimKind::Aligned, None),
            Placing::Horizontal => (DimKind::Linear, Some(Orient::Horizontal)),
            Placing::Vertical => (DimKind::Linear, Some(Orient::Vertical)),
            Placing::Auto if refs.iter().any(|r| r.point.is_none()) => (DimKind::Aligned, None),
            Placing::Auto => {
                let points: Vec<P2> =
                    refs.iter().filter_map(|r| crate::drawing_plane::reference(m, view, r).ok().map(|(a, _)| a)).collect();
                match Orient::follow(&points, at) {
                    Some(o) => (DimKind::Linear, Some(o)),
                    None => (DimKind::Aligned, None),
                }
            }
        }
    }
}

/// Of element `id`'s round lines a dimension of `kind` measures (radial and diameter: a round column's edge, a curved
/// wall's centre line or faces, a circle or an arc; arc length: a curved wall's or an arc), the one passing nearest `p`.
pub fn round_at(m: &Model, id: impl Key, p: P2, kind: DimKind) -> Option<Reference> {
    let id = m.guid(id);
    [Face::Centre, Face::Left, Face::Right]
        .into_iter()
        .map(|face| Reference::line(id, face))
        .filter_map(|r| {
            let (c, radius) = match kind {
                DimKind::ArcLength => m.reference_sweep(&r).ok().map(|(c, radius, _, _)| (c, radius))?,
                _ => m.reference_arc(&r).ok()?,
            };
            Some((r, (p.dist(c) - radius).abs()))
        })
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(r, _)| r)
}

/// Of element `id`'s ends, the one within `near` mm of `p` that lies on the arc `arc` measures along: where an arc length
/// dimension between two points starts or ends.
pub fn arc_point(m: &Model, arc: &Reference, id: impl Key, p: P2, near: f64) -> Option<Reference> {
    let (c, radius, _, _) = m.reference_sweep(arc).ok()?;
    let (r, d) = m.endpoint_at(id, p)?;
    let q = m.reference_point(&r).ok()?;
    (d <= near && (q.dist(c) - radius).abs() <= crate::model::TOL).then_some(r)
}

#[test]
fn crowded_dimension_text_keeps_manual_positions_and_the_requested_side() {
    let chain = |text_fit, allow_below| {
        let t = DimensionType { text_fit, allow_below, ..DimensionType::default() };
        let mut labels: Vec<_> = (0usize..5)
            .map(|i| {
                let manual = (i == 4).then_some([-1., t.label_height()]);
                let mut n = NumberSpace::new(&t, "120", 0.5, (1., 0.), manual);
                n.adjacent = [i.checked_sub(1), (i < 4).then_some(i + 1)];
                n
            })
            .collect();
        NumberSpace::arrange(&mut labels);
        assert_eq!(labels[4].offset, [-1., t.label_height()]);
        labels
    };
    for (fit, below) in [(TextFit::Centred, false), (TextFit::Flexible, false), (TextFit::Classic, true)] {
        let labels = chain(fit, below);
        for (i, n) in labels.iter().enumerate() {
            assert!(n.offset[1] > 0.);
            if !n.fixed && fit == TextFit::Centred {
                assert_eq!(n.offset[0], 0.);
            }
            for (j, other) in labels[..i].iter().enumerate() {
                let dx = (i - j) as f64 * 0.5 + n.offset[0] - other.offset[0];
                assert!(dx.abs() >= n.width || (n.offset[1] - other.offset[1]).abs() >= n.height);
            }
        }
    }
    let centred = chain(TextFit::Centred, true);
    assert!(centred.iter().any(|n| n.offset[1] < 0.));
    let off = chain(TextFit::None, true);
    assert!(off[..4].iter().all(|n| n.offset == [0., n.usual]));
}

#[cfg(test)]
mod signs_tests {
    use super::*;
    use crate::units::Units;

    #[test]
    fn a_project_sign_writes_positives_and_zero_as_its_two_lists_say() {
        let m = Units::Metres;
        let signs = |positive, zero| Signs { positive, zero, ..Signs::default() };
        assert_eq!(signed(m, Some(3), &signs(PositiveSign::Always, ZeroSign::Signed), 3600.0), "+3.600");
        assert_eq!(signed(m, Some(3), &signs(PositiveSign::Never, ZeroSign::Signed), 3600.0), "3.600");
        assert_eq!(signed(m, Some(3), &signs(PositiveSign::Always, ZeroSign::Plain), 0.0), "0.000");
        assert_eq!(signed(m, Some(3), &signs(PositiveSign::Never, ZeroSign::Signed), 0.0), "±0.000");
        assert_eq!(signed(m, Some(3), &signs(PositiveSign::Never, ZeroSign::Plain), -450.0), "-0.450");
    }

    #[test]
    fn rounding_comes_before_the_sign_so_almost_nothing_is_zero() {
        let signs = Signs::default();
        assert_eq!(signed(Units::Metres, Some(3), &signs, -0.4), "±0.000");
        assert_eq!(signed(Units::Metres, Some(3), &signs, -0.5), "-0.001");
    }

    #[test]
    fn a_suffix_sign_and_its_text_write_dutch_elevations() {
        let signs =
            |positive, zero, suffix, text: &str| Signs { positive, zero, suffix, text: (!text.is_empty()).then(|| text.to_string()) };
        // Above PEIL, below it, and the datum itself, as Dutch drawings write them: 3000+P, 800-P, 0.
        assert_eq!(signed(Units::Millimetres, None, &signs(PositiveSign::Always, ZeroSign::Plain, true, "P"), 3000.0), "3000+P");
        assert_eq!(signed(Units::Millimetres, None, &signs(PositiveSign::Always, ZeroSign::Plain, true, "P"), -800.0), "800-P");
        assert_eq!(signed(Units::Millimetres, None, &signs(PositiveSign::Always, ZeroSign::Plain, true, "P"), 0.0), "0");
        // Before the number, the text leads and the sign follows it: P+3000.
        assert_eq!(signed(Units::Millimetres, None, &signs(PositiveSign::Always, ZeroSign::Plain, false, "P"), 3000.0), "P+3000");
        // No text, no mark.
        assert_eq!(signed(Units::Millimetres, None, &signs(PositiveSign::Always, ZeroSign::Plain, true, ""), 3000.0), "3000+");
    }
}
