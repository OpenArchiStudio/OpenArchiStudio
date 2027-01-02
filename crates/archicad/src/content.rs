//! AC27 text boxes and embedded pictures on the actual paper. Coordinates
//! are metres on paper, text dimensions are millimetres. No external paths.
mod labels;
use super::*;
use openarchistudio_core::{
    geom::P2,
    model::{Element, Note, PlacedImage},
    text::TextType,
    texture::Picture,
};

#[derive(Default)]
pub(super) struct Resources {
    pictures: HashMap<Id, String>,
}

struct TextBox {
    line_widths: Vec<f64>,
    pen: Option<u8>,
    runs: Vec<openarchistudio_core::text::Run>,
    full_runs: bool,
    border: bool,
    text: String,
    font: String,
    size: f64,
    angle: f64,
    at: P2,
    width: f64,
    height: f64,
    justify: usize,
    factor: f64,
    tracking: f64,
    bold: bool,
    horizontal: usize,
    vertical: usize,
}

// The run origins are paragraph-local UTF-16 offsets. The editor uses
// Unicode character indices, including explicit and soft line breaks.
struct Span {
    start: usize,
    end: usize,
    justify: usize,
    face: std::sync::Arc<str>,
    size: f64,
    bits: usize,
    pen: usize,
}

fn justification(v: Data<'_>, p: usize) -> Result<usize> {
    Ok(match v.byte(p + 18)? {
        1 => 1,
        255 => 2,
        _ => 0,
    })
}

fn paragraph_runs(v: Data<'_>, p: usize, start: usize, len: usize, lines: usize, spans: &mut Vec<Span>) -> Result<()> {
    let justify = justification(v, p)?;
    let end = p + 10 + v.int(p + 6)?;
    let mut at = p + 58 + 4 * lines;
    let count = v.int(at)?;
    require(count > 0 && count <= len + 1 && spans.len() + count <= openarchistudio_core::text::MAX_NOTE * 2 + 1, "text segment count")?;
    at += 4;
    let mut pos = 0;
    for _ in 0..count {
        let from = v.int(at + 2)?;
        let to = from + v.int(at + 6)?;
        require(from == pos && to <= len && (to > from || len == 0), "text segment range")?;
        pos = to;
        let bits = v.byte(at + 18)?;
        at += 22;
        // The family name can differ from either platform-specific name.
        let mut face = None;
        for _ in 0..3 {
            let n = v.int(at + 2)?;
            require(n <= 128, "font length")?;
            if face.is_none() && n > 0 {
                face = Some(v.text(at + 2)?);
            }
            at += 6 + 2 * n;
        }
        let name = face.ok_or("missing run font")?;
        require(!name.trim().is_empty() && !name.chars().any(char::is_control), "font name")?;
        let n = v.int(at + 6)?;
        require(n <= 4096, "font table length")?;
        at += 10 + 4 * n;
        let size = round(v.number(at)?);
        let pen = v.short(at + 8)?;
        require(size > 0. && size <= 100. && at + 12 <= end, "text run height")?;
        if from < to {
            spans.push(Span { start: start + from, end: start + to, justify, bits, pen, face: name.into(), size });
        }
        at += 12;
    }
    let tabs = v.int(at)?;
    require(tabs <= 4096, "tab count")?;
    at += 14 * tabs;
    require(pos == len && at + 8 + 8 * lines == end && v.int(at + 4)? == lines, "text line widths")?;
    Ok(())
}

#[derive(Default)]
struct Paragraphs {
    line_widths: Vec<f64>,
    text: String,
    justify: usize,
    bold: bool,
    spans: Vec<Span>,
    valid: bool,
}
impl Paragraphs {
    /// The runs that differ from the box's own lettering, and whether they say all the file does.
    fn formats(&self, font: &str, size: f64, pen: Option<u8>) -> (Vec<openarchistudio_core::text::Run>, bool) {
        if !self.valid {
            return (Vec::new(), false);
        }
        let mut runs = Vec::new();
        let mut supported = true;
        for s in &self.spans {
            let own = u8::try_from(s.pen).ok().filter(|n| *n != 0);
            supported &= (own.is_some() || pen.is_none()) && s.bits & !7 == 0;
            let run = openarchistudio_core::text::Run {
                binding: None,
                from: s.start,
                to: s.end,
                align: (s.justify != self.justify).then(|| {
                    use openarchistudio_core::object::Align;
                    [Align::Left, Align::Center, Align::Right][s.justify]
                }),
                bold: ((s.bits & 1 != 0) != self.bold).then_some(!self.bold),
                italic: (s.bits & 2 != 0).then_some(true),
                underline: (s.bits & 4 != 0).then_some(true),
                font: (font != s.face.as_ref()).then(|| s.face.clone()),
                size: (size != s.size).then_some(s.size),
                pen: own.filter(|_| own != pen),
                ..Default::default()
            };
            if !run.format().is_empty() {
                runs.push(run);
            }
        }
        if openarchistudio_core::text::check_runs("Imported text", &runs, self.text.chars().count()).is_err() {
            return (Vec::new(), false);
        }
        (runs, supported)
    }
}

// The paragraph records count UTF-16 code units. A soft line ending
// points at the last unit before the break, including a trailing space.
fn paragraphs(v: Data<'_>, start: usize, raw: &str) -> Result<Paragraphs> {
    let mut spans = Vec::new();
    let mut valid = true;
    let n = v.int(start)?;
    let mut p = start + 4 + 2 * n;
    let justify = justification(v, p)?;
    let mut breaks = Vec::new();
    let mut line_widths = Vec::new();
    let mut bold = false;
    let count = v.int(p)?;
    require(count > 0 && count <= n + 1, "paragraph count")?;
    for k in 0..count {
        let start = v.int(p + 10)?;
        let len = v.int(p + 14)?;
        let lines = v.int(p + 54)?;
        let bytes = v.int(p + 6)?;
        require(start + len <= n && lines > 0 && lines <= len + 1 && bytes >= 52 + lines * 4, "paragraph bounds")?;
        if valid {
            valid = paragraph_runs(v, p, start, len, lines, &mut spans).is_ok();
            if valid {
                let base = p + 10 + bytes - 8 * lines;
                for line in 0..lines {
                    line_widths.push(v.number(base + line * 8).unwrap_or_default());
                }
            }
        }
        if k == 0 {
            bold = v.byte(p + 58 + 4 * lines + 22)? & 1 != 0;
        }
        for j in 0..lines - 1 {
            let at = start + 1 + v.int(p + 58 + 4 * j)?;
            require(at <= start + len && breaks.last().is_none_or(|&b| b < at), "paragraph lines")?;
            breaks.push(at);
        }
        p += 6 + bytes;
    }
    let mut text = String::new();
    let mut next = breaks.into_iter().peekable();
    let mut starts = vec![None; n + 1];
    let mut ends = vec![None; n + 1];
    let mut pos = 0;
    let mut chars = 0;
    let mut cr = false;
    for c in raw.chars() {
        if next.peek() == Some(&pos) {
            next.next();
            if !matches!(c, '\n' | '\r') {
                text.push('\n');
                chars += 1;
            }
        }
        starts[pos] = Some(chars);
        if !(cr && c == '\n') {
            text.push(if c == '\r' { '\n' } else { c });
            chars += 1;
        }
        cr = c == '\r';
        pos += c.len_utf16();
        ends[pos] = Some(chars);
    }
    require(next.next().is_none(), "line offset")?;
    let mut last = 0;
    for span in &mut spans {
        let (Some(a), Some(b)) = (starts[span.start], ends[span.end]) else {
            valid = false;
            break;
        };
        if a < last || b <= a {
            valid = false;
            break;
        }
        span.start = a;
        span.end = b;
        last = b;
    }
    Ok(Paragraphs { text, justify, bold, spans, valid, line_widths })
}

/// Paper text is measured in integer steps at 48 units per em. Glyph
/// outlines in the editor use the actual cap height in font units.
struct PaperMetrics {
    cap: f64,
    asc: f64,
    desc: f64,
    actual_cap: f64,
}

impl PaperMetrics {
    fn read(family: &str, bold: bool) -> Option<Self> {
        let face = openarchistudio_core::text::resolve(family, bold, false);
        if !face.family().eq_ignore_ascii_case(family) {
            return None;
        }
        let openarchistudio_core::text::Source::File { path, index, .. } = &face.source else { return None };
        let bytes = openarchistudio_core::text::system::load(path)?;
        let font = ttf_parser::Face::parse(&bytes, *index).ok()?;
        Self::from_units(font.units_per_em(), font.capital_height()?, font.ascender(), font.descender())
    }

    fn from_units(em: u16, height: i16, ascent: i16, descent: i16) -> Option<Self> {
        if em == 0 {
            return None;
        }
        let metric = |v: i16| 48. * f64::from(v) / f64::from(em);
        let actual_cap = metric(height);
        let (cap, asc, desc) = (actual_cap.round(), metric(ascent).round(), metric(descent).round().abs());
        if cap <= 0. || asc < cap || desc > cap {
            return None;
        }
        Some(Self { cap, asc, desc, actual_cap })
    }

    fn cell(&self) -> Option<openarchistudio_core::schedule::CellMetrics> {
        let cap = self.actual_cap / self.cap;
        let baseline = (self.asc - self.desc) * 0.5 / self.cap;
        ((0.9..=1.1).contains(&cap) && (0.0..=1.5).contains(&baseline))
            .then_some(openarchistudio_core::schedule::CellMetrics { cap, baseline })
    }
}

pub(super) fn cell_metrics(family: &str) -> Option<openarchistudio_core::schedule::CellMetrics> {
    PaperMetrics::read(family, false)?.cell()
}

#[test]
fn sheet_index_lettering_uses_rounded_line_metrics_and_unrounded_glyphs() {
    let m = PaperMetrics::from_units(1000, 702, 910, -236).unwrap().cell().unwrap();
    assert!((m.cap - 33.696 / 34.).abs() < 1e-10);
    assert!((m.baseline - 16.5 / 34.).abs() < 1e-10);
    assert!(PaperMetrics::from_units(0, 0, 0, 0).is_none());
    assert!(PaperMetrics::from_units(1024, 600, 580, -250).is_none());
}

impl TextBox {
    /// Match the source line height against the font's integer metrics.
    /// Use the measured ascent only on agreement: font substitution,
    /// mixed sizes and custom leading can all invalidate that assumption.
    fn master_baseline(&self) -> Option<f64> {
        let PaperMetrics { cap, asc, desc, .. } = PaperMetrics::read(&self.font, self.bold)?;
        let unit = self.size / cap;
        let pitch = self.height / self.text.split('\n').count() as f64;
        ((pitch - (asc + desc) * unit).abs() <= 0.001).then_some((asc - desc) * 0.5 * unit)
    }

    fn read(v: Data<'_>) -> Result<Self> {
        // A text box has two independent anchors: the counted string
        // following its style and the position relative to the link table.
        let (start, tail) = match (v.short(39)?, v.short(47)?, v.short(49)?) {
            (10, 4, 3) => (112, 107),
            (10, 4, 129) => (145, 107),
            (0x10a, 1, 7) if v.short(53)? == 130 => (159, 120),
            (11, 4, 130) => (155, 148),
            (_, 131, _) => (141, 171),
            _ => (141, 148),
        };
        let raw = v.text(start)?;
        let parts = paragraphs(v, start, &raw)
            .unwrap_or_else(|_| Paragraphs { text: raw.replace("\r\n", "\n").replace('\r', "\n"), ..Default::default() });
        let text = &parts.text;
        require(!text.is_empty() && text.chars().count() <= openarchistudio_core::text::MAX_NOTE, "empty or oversized text")?;
        let i = (0..5)
            .filter_map(|links| v.0.len().checked_sub(tail + 33 * links))
            .find(|&at| {
                at > 181
                    && v.real(at - 8).is_ok_and(|s| (s - 1.).abs() < 1e-8)
                    && [at + 16, at + 24].into_iter().all(|p| v.real(p).is_ok_and(|x| (0.0001..=20000.).contains(&x)))
                    && [at + 39, at + 47].into_iter().all(|p| v.byte(p).is_ok_and(|n| n < 3))
            })
            .ok_or("text box position")?;
        let [x, y] = v.point(i)?;
        let width = v.number(i + 16)?;
        let height = v.number(i + 24)?;
        let angle = v.number(start - 31)?;
        let horizontal = v.byte(i + 47)?;
        let vertical = v.byte(i + 39)?;
        // A variable run table ends in a counted array of line widths.
        let mut size = None;
        for extra in [0, 14] {
            for n in 0..256 {
                let Some(at) = i.checked_sub(36 + extra + 8 * n).filter(|at| *at >= start + 4) else { break };
                let h = v.real(at)?;
                if (0.1..=100.).contains(&h) && v.int(i - 20 - 8 * n)? == n + 1 {
                    size = Some((round(h), at));
                    break;
                }
            }
            if size.is_some() {
                break;
            }
        }
        let (size, at) = size.ok_or("text height")?;
        // The last font field before the line table is the base face.
        let font = (at.saturating_sub(512).max(start + 4 + 2 * v.int(start)?)..at)
            .rev()
            .find_map(|p| {
                let n = v.int(p).ok()?;
                if !(1..=128).contains(&n) || p + 4 + n * 2 > at {
                    return None;
                }
                let value = v.text(p).ok()?;
                (value.chars().any(char::is_alphabetic) && value.chars().all(|ch| ch.is_alphanumeric() || " ._()-".contains(ch)))
                    .then_some(value)
            })
            .ok_or("text font")?;
        let factor = round(v.number(start - 23)?);
        let tracking = round(v.number(start - 15)?);
        let pen = u8::try_from(v.short(at + 8)?).ok().filter(|n| *n != 0);
        let border = v.byte(i + 77)? == 1;
        let (runs, full_runs) = parts.formats(&font, size, pen);
        let (justify, bold) = (parts.justify, parts.bold);
        Ok(Self {
            border,
            pen,
            runs,
            full_runs,
            text: parts.text,
            line_widths: parts.line_widths,
            font,
            size,
            angle,
            justify,
            factor,
            tracking,
            bold,
            at: P2(x, y),
            width,
            height,
            horizontal,
            vertical,
        })
    }
}

/// The name of `value` among `types`: that of one just like it, else `name`, with a number where another has it.
pub(super) fn named<T: Clone + PartialEq>(types: &mut BTreeMap<String, T>, name: &str, value: &T) -> String {
    let mut key = name.to_owned();
    let mut n = 1;
    while let Some(there) = types.get(&key) {
        if there == value {
            return key;
        }
        n += 1;
        key = format!("{name} ({n})");
    }
    types.insert(key.clone(), value.clone());
    key
}

#[test]
fn looks_that_are_the_same_share_a_name_and_others_are_numbered() {
    let mut types = BTreeMap::from([("Arial 2.5".to_owned(), 1)]);
    let names = [1, 2, 3, 2].map(|look| named(&mut types, "Arial 2.5", &look));
    assert_eq!(names, ["Arial 2.5", "Arial 2.5 (2)", "Arial 2.5 (3)", "Arial 2.5 (2)"]);
    assert_eq!(types.len(), 3);
}

/// Soft line breaks can split a token in a narrow cell. Keep authored
/// spaces, line breaks and punctuation between complete fields. Unknown
/// tokens leave the original text intact for the import report.
fn master_fields(text: &str) -> Option<String> {
    if text.contains(['{', '}']) || !text.contains('<') {
        return None;
    }
    let mut value = String::new();
    let mut tail = text;
    while let Some((prefix, field)) = tail.split_once('<') {
        let (key, mut rest) = field.split_once('>')?;
        let reference;
        let parameter = match key.replace(['\n', '\r'], "").as_str() {
            "LAYOUTNAME" => "Sheet Name",
            "LAYOUTID" => "Sheet Number",
            "DRAWINGSCALE" => "Scale",
            "PROJECTNAME" => "Project Name",
            "PROJECTNUMBER" => "Project Number",
            "PROJECTSTATUS" => "Project Status",
            "CONTACTCOMPANY" => "Organization Name",
            "CONTACTFULLNAME" => "Author",
            "CLIENTCOMPANY" => "Client Name",
            "SITEFULLADDRESS" => "Project Address",
            "LAYOUTNUMBER" => "Sheet Index",
            "SHORTDATE" => "Sheet Issue Date",
            "LONGDATE" => "Long Date",
            "MONTHNUMBER" => "Month Number",
            "SUBSETNAME" => "Sheet Subset",
            "SUBSETID" => "Sheet Subset ID",
            "REF-SUBSETCOUNT" => {
                // A reference contains exactly three more tokens. Only
                // remove soft breaks inside them, never in the suffix.
                let mut token = || {
                    let (part, next) = rest.strip_prefix('<')?.split_once('>')?;
                    rest = next;
                    Some(part.replace(['\n', '\r'], ""))
                };
                let id = openarchistudio_core::ids::Guid::parse(&token()?)?;
                if id.is_nil() || token()? != "DUMMY" || token()? != "DUMMY" {
                    return None;
                }
                reference = openarchistudio_core::object::title_block::subset_count_field(id);
                &reference
            }
            _ => return None,
        };
        value.push_str(prefix);
        value.push('{');
        value.push_str(parameter);
        value.push('}');
        tail = rest;
    }
    value.push_str(tail);
    Some(value)
}

#[test]
fn master_fields_preserve_literal_separators_and_only_join_inside_tokens() {
    assert_eq!(master_fields("<PROJECT\nNUMBER>/<SUBSETID>").as_deref(), Some("{Project Number}/{Sheet Subset ID}"));
    assert_eq!(
        master_fields("Issue <MON\r\nTHNUMBER>\n\n<LAYOUTID>. <LAYOUTNAME>").as_deref(),
        Some("Issue {Month Number}\n\n{Sheet Number}. {Sheet Name}")
    );
    for fixed in ["Plain", "<UNKNOWN>-<LAYOUTID>", "<LAYOUTID", "{Notes}<LAYOUTID>"] {
        assert!(master_fields(fixed).is_none());
    }
    let id = openarchistudio_core::ids::Guid::new();
    let upper = id.to_string().to_uppercase();
    let source = format!("<REF-SUB\nSETCOUNT><{}\n{}><DUMMY><DU\r\nMMY>", &upper[..7], &upper[7..]);
    assert_eq!(master_fields(&format!("Pages {source}\n<LAYOUTID>")), Some(format!("Pages {{Sheet Count in {id}}}\n{{Sheet Number}}")));
    assert!(master_fields(&source.replace(&upper[..7], "invalid")).is_none());
    assert!(master_fields(&source.replace("<DUMMY>", "")).is_none());
}

// Text boxes on a master may hold whole paragraphs. A native title block
// limits each symbol independently. Keep the line breaks and all characters
// of a literal note even if a single source line exceeds that limit.
fn master_lines(text: &str) -> Vec<&str> {
    let mut lines = Vec::new();
    for mut line in text.split('\n') {
        while let Some((at, _)) = line.char_indices().nth(openarchistudio_core::model::MAX_TEXT) {
            lines.push(&line[..at]);
            line = &line[at..];
        }
        lines.push(line);
    }
    lines
}

#[test]
fn long_master_notes_keep_unicode_and_blank_lines() {
    let first = "Ж".repeat(openarchistudio_core::model::MAX_TEXT);
    let note = format!("{first}中\n\nLast");
    assert_eq!(master_lines(&note), [first.as_str(), "中", "", "Last"]);
}

impl Project<'_> {
    /// The lettering of `t`, which is its own: a text of the file has no type to be of.
    fn lettering(&mut self, t: &TextBox) -> Result<TextType> {
        let mut style = TextType {
            font: t.font.clone(),
            size: t.size,
            width_factor: t.factor,
            tracking: t.tracking,
            bold: t.bold,
            ..TextType::default()
        };
        if t.border {
            style.border = true;
            style.border_offset = 0.;
            style.border_size = Some([round(t.width), round(t.height)]);
        }
        let lines = t.text.split('\n').count();
        let pitch = round(t.height / lines as f64 / t.size);
        if lines > 1 && (0.5..=10.).contains(&pitch) {
            style.line_spacing = pitch;
        }
        style.check(&t.font)?;
        self.note_font(&t.font, t.bold, false);
        Ok(style)
    }

    /// Say it of a font that isn't on this system.
    fn note_font(&mut self, font: &str, bold: bool, italic: bool) {
        if self.report.missing_fonts.contains_key(font) {
            return;
        }
        let actual = openarchistudio_core::text::resolve(font, bold, italic);
        if !actual.family().eq_ignore_ascii_case(font) {
            self.report.missing_fonts.insert(font.to_owned(), actual.family().to_owned());
        }
    }

    /// A master layout's text as a symbol of its title block, lettered in one of the block's own text types.
    pub(super) fn master_text(&mut self, id: Id, symbols: &mut Vec<Value>, types: &mut BTreeMap<String, TextType>) -> Result<()> {
        let t = TextBox::read(self.db.get(id))?;
        require(!t.text.trim().is_empty(), "empty master text")?;
        let style = self.lettering(&t)?;
        let name = named(types, &format!("{} {}", t.font, t.size), &style);
        require(types.len() <= openarchistudio_core::object::MAX_TEXT_TYPES, "text types limit")?;
        let dx = t.width * (t.justify as f64 - t.horizontal as f64) * 0.5;
        // Native middle alignment includes a descender allowance below
        // the last baseline. A measured line box can be asymmetric about
        // the capitals, especially on large centred titles.
        let baseline = t.master_baseline().unwrap_or(t.size * 0.5);
        let dy = t.height * (1. - t.vertical as f64) * 0.5 + 0.35 * t.size - baseline;
        let (sin, cos) = t.angle.sin_cos();
        let P2(x, y) = t.at + P2(dx * cos - dy * sin, dx * sin + dy * cos);
        let mut label = json!({"at":[x,y],"height":t.size,"angle":t.angle.to_degrees(),"align":(["left","center","right"][t.justify]),"valign":"middle","text_type":name,"value":t.text});
        if let Some(value) = master_fields(t.text.trim()) {
            // Wrap the resolved name in the source text box, not the
            // placeholder. Identifiers and counters stay on one line.
            if ["{Project Name}", "{Sheet Name}", "{Organization Name}", "{Client Name}", "{Project Address}", "{Sheet Subset}"]
                .into_iter()
                .any(|field| value.contains(field))
                && t.width >= t.size
            {
                label["wrap"] = json!(round(t.width));
            }
            // Parts insert a space between adjacent parameters. Retain
            // the expression for labels with a tight separator instead.
            if let Some(parts) = openarchistudio_core::object::Label::parts_of(&value) {
                label["value"] = json!("");
                label["parts"] = json!(parts);
            } else {
                label["value"] = json!(value);
            }
        } else if t.text.contains('<') {
            self.report.partial(id, "unresolved master field");
        } else {
            // Derive tracking, not a fixed width. Title fields with auto-text
            // substitutions must use the width of their live value.
            let layout =
                openarchistudio_core::text::layout(&style, &t.text, &openarchistudio_core::text::styles(&style, &t.text, false, &[]));
            if layout.lines.len() == t.line_widths.len() {
                let spacing: Vec<_> = layout
                    .lines
                    .iter()
                    .zip(&t.line_widths)
                    .map(|(line, &width)| {
                        if line.chars.len() < 2 || !(0.9..=1.1).contains(&(width / line.width)) {
                            return 0.;
                        }
                        round((width - line.width) / (line.chars.len() - 1) as f64 / t.size).clamp(-1., 1.)
                    })
                    .collect();
                if spacing.iter().any(|s| s.abs() > 1e-5) {
                    label["letter_spacing"] = json!(spacing);
                }
            }
        }
        if label["value"].as_str().is_some_and(|s| s.chars().count() > openarchistudio_core::model::MAX_TEXT) {
            // Never break a parameter expression in the middle of a field.
            require(!t.text.contains(['{', '}']) && master_fields(t.text.trim()).is_none(), "oversized master field")?;
            let lines = master_lines(&t.text);
            require(lines.len() <= openarchistudio_core::object::MAX_SYMBOLS.saturating_sub(symbols.len()), "master text line count")?;
            let pitch = t.height / lines.len() as f64;
            let centre = (lines.len() - 1) as f64 * 0.5;
            let seed = openarchistudio_core::import::seed(&id.to_be_bytes());
            let mut first = true;
            let mut plain = style.clone();
            plain.border = false;
            plain.border_size = None;
            let name = named(types, &format!("{} {}", t.font, t.size), &plain);
            require(types.len() <= openarchistudio_core::object::MAX_TEXT_TYPES, "text types limit")?;
            for (i, text) in lines.into_iter().enumerate() {
                if text.trim().is_empty() {
                    continue;
                }
                let offset = (centre - i as f64) * pitch;
                let guid = if first { native_guid(id) } else { openarchistudio_core::ids::Guid::seeded(seed, i as u64) };
                first = false;
                let angle = t.angle.to_degrees();
                let align = ["left", "center", "right"][t.justify];
                symbols.push(json!({"text":{"at":[x-offset*sin,y+offset*cos],"height":t.size,"angle":angle,"align":align,"valign":"middle","text_type":name,"value":text},"guid":guid}));
                if let Some(n) = t.pen {
                    self.session.model_mut().pen_sets.numbers.insert(guid, n);
                }
            }
            self.report.partial(id, "master note split across text symbols");
            return Ok(());
        }
        symbols.push(json!({"text":label,"guid":native_guid(id)}));
        if let Some(n) = t.pen {
            self.session.model_mut().pen_sets.numbers.insert(native_guid(id), n);
        }
        self.report.partial(id, "base master text style only");
        Ok(())
    }

    fn add_note(&mut self, id: Id, owner: Id, sheet: Id, scale: f64) -> Result<()> {
        let v = self.db.get(id);
        let mut leader = None;
        let mut associated = false;
        let t = if self.db.is(id, "label") {
            let note = self.db.link(v, "note")?;
            let mut t = TextBox::read(self.db.get(note))?;
            let position = labels::position(self.db, &self.session.model, id, note, owner, sheet, &t)?;
            t.at = position.at;
            leader = position.leader;
            associated = position.associated;
            t
        } else {
            TextBox::read(v)?
        };
        let mut style = self.lettering(&t)?;
        style.pen = t.pen;
        let layout = openarchistudio_core::text::note_layout(&style, &t.text, true, &t.runs);
        for r in &t.runs {
            if let Some(font) = &r.font {
                self.note_font(font, r.bold.unwrap_or(t.bold), r.italic.unwrap_or_default());
            }
        }
        // In a document the model stores the anchor. Its offset to the top
        // left of the text is in paper units, even across sibling views.
        let document = matches!(self.session.model.elements.get(native_guid(sheet)),Some(Element::View3D(v)) if v.document.is_some());
        // Readable notes retain the same text box when turned through half
        // a turn. Invert both anchor coordinates for sheets and plans too.
        let flip = t.angle.cos() < -1e-8;
        let angle = if flip { t.angle - std::f64::consts::PI } else { t.angle };
        let anchor = |x: usize| if flip { (2 - x) as f64 } else { x as f64 };
        // The first line need not be the widest. A paragraph centred in a
        // left-anchored box uses the box width, even if no line fills it.
        let alignment_width = (t.text.bytes().all(|c| c == b' ') || t.runs.iter().any(|r| r.align.is_some())).then_some(t.width);
        let width = alignment_width.unwrap_or_default().max(layout.width);
        let dx = ((t.width - width) * t.justify as f64 - t.width * anchor(t.horizontal)) * 0.5;
        let caps = layout.height - 0.3 * t.size;
        let dy = (caps + t.height * (1. - anchor(t.vertical))) * 0.5;
        let (sin, cos) = angle.sin_cos();
        let offset = P2(dx * cos - dy * sin, dx * sin + dy * cos);
        let at = if document { t.at } else { t.at + offset * scale };
        let note = Note {
            alignment_width,
            align: [
                openarchistudio_core::object::Align::Left,
                openarchistudio_core::object::Align::Center,
                openarchistudio_core::object::Align::Right,
            ][t.justify],
            view: native_guid(sheet),
            ceiling: false,
            at,
            text: t.text,
            type_name: self.session.model.default_type("text").ok_or("no text type")?.to_owned(),
            wrap: false,
            anchor: Default::default(),
            readable: false,
            lettering: Some(Box::new(style)),
            size: None,
            angle: angle.to_degrees().rem_euclid(360.),
            leader,
            leader_kind: if leader.is_some() { openarchistudio_core::model::LeaderKind::TwoSegment } else { Default::default() },
            override_format: !t.runs.is_empty(),
            runs: t.runs,
        };
        self.add_paper_element(id, Element::Text(note))?;
        if associated {
            self.report
                .partial(id, "label imported as editable text with a fixed leader tip and native shoulder, without host association");
        } else if leader.is_some() {
            self.report.partial(id, "label uses the native leader shoulder and arrowhead");
        }
        if document
            && let Some(Element::View3D(v)) = self.session.model_mut().elements.get_mut(native_guid(sheet))
            && let Some(doc) = &mut v.document
        {
            doc.paper_offsets.insert(native_guid(id), offset);
        }
        if !t.full_runs {
            self.report.partial(id, "source text includes unsupported character styles");
        }
        Ok(())
    }

    pub(super) fn add_paper_element(&mut self, id: Id, item: Element) -> Result<()> {
        let m = self.session.model_mut();
        let key = m.fresh_id();
        m.elements.insert_as(key, native_guid(id), item)?;
        if let Err(e) = m.check_import_element(key) {
            m.elements.remove(key);
            return Err(e);
        }
        Ok(())
    }

    fn add_picture(&mut self, resources: &mut Resources, id: Id, sheet: Id) -> Result<()> {
        let v = self.db.get(id);
        let fields = if earlier::Layout::read(self.db) == Some(earlier::Layout::Wide) { earlier::Layout::graphic(v, 49)? } else { v };
        let [x, y, r, t] = fields.point(112)?;
        let width = round(r - x);
        require(width > 0. && t > y && fields.real(144)? == 0., "unsupported picture transform")?;
        let key = self.db.link(v, "photo")?;
        let picture = if let Some(name) = resources.pictures.get(&key) {
            name.clone()
        } else {
            let photo = self.db.get(key);
            let bytes = photo.bytes(48, photo.int(44)?)?;
            self.progress.check()?;
            let img = Picture::import_at(&format!("Picture {:08x}", key >> 96), bytes, openarchistudio_core::texture::MAX_PLACED_SIDE)?;
            let name = img.id();
            let images = &mut self.session.model_mut().images;
            require(images.contains_key(&name) || images.len() < openarchistudio_core::texture::MAX_IMAGES, "picture count")?;
            images.entry(name.clone()).or_insert(img);
            resources.pictures.insert(key, name.clone());
            name
        };
        let im = PlacedImage {
            external_only: false,
            manual_update: false,
            source_size: None,
            linked_image: None,
            angle: 0.,
            crop: None,
            picture,
            level: native_guid(sheet),
            view: None,
            at: P2((x + r) / 2., (y + t) / 2.),
            width,
            path: None,
            page: None,
            front: true,
            flip_x: false,
            flip_y: false,
            snaps: false,
        };
        if !im.height(&self.session.model).is_some_and(|h| (t - y - h).abs() < 0.1) {
            self.report.partial(id, "picture height follows embedded aspect ratio");
        }
        self.add_paper_element(id, Element::Image(im))
    }

    pub(super) fn content(&mut self, resources: &mut Resources, sheet: Id) -> Result<()> {
        let v = self.db.get(sheet);
        for id in self.db.many(v, "picture") {
            self.progress.check()?;
            if let Err(e) = self.add_picture(resources, id, sheet) {
                self.report.skip("picture", id, &e);
            }
        }
        self.annotations_on(sheet, sheet, 1.)
    }

    pub(super) fn plan_annotations(&mut self, ink: &mut hatch::Ink) -> Result<()> {
        let m = &self.session.model;
        let mut plans = Vec::new();
        for (&database, n) in &self.databases {
            let Some(id) = m.view_named(&self.levels[n].name) else { continue };
            let level = m.guid(id);
            let mut scales = BTreeMap::<u64, usize>::new();
            for view in &m.browser.sources {
                if matches!(m.elements.get(view.id),Some(Element::PlanView(p)) if p.level==level) {
                    *scales.entry(view.scale.to_bits()).or_default() += 1;
                }
            }
            let scale = scales.into_iter().max_by_key(|(_, n)| *n).map_or(100., |(k, _)| f64::from_bits(k));
            plans.push((*n, database, level, scale));
        }
        plans.sort_by_key(|p| p.0);
        for (_, database, level, scale) in plans {
            self.fills_on(database, level, ink, None)?;
            self.annotations_on(database, native_guid(level.as_u128()).as_u128(), scale)?;
        }
        Ok(())
    }

    pub(super) fn detail_line(&mut self, id: Id, view: openarchistudio_core::ids::Guid) {
        let result = (|| -> Result<()> {
            let data = self.db.get(id);
            let arc = self.db.is(id, "arc");
            let layout = earlier::Layout::read(self.db);
            let pen = if layout == Some(earlier::Layout::Wide) { 126 } else { 112 } - if arc { 4 } else { 0 };
            let index = data.short(pen + 6)?;
            let m = &self.session.model;
            let style = match self.line_types.get(&index) {
                Some(name) => name.clone(),
                None => {
                    self.report.partial(id, "missing line type");
                    openarchistudio_core::lines::default_style(&m.line_styles, m.language).ok_or("missing line style")?.clone()
                }
            };
            let curve = if arc {
                let at = match layout {
                    Some(earlier::Layout::Wide) => match data.short(41)? {
                        3 => 146,
                        4 => 174,
                        _ => return Err("unsupported arc revision".into()),
                    },
                    Some(_) => return Err("unsupported arc revision".into()),
                    None => 160,
                };
                detail_arc(data, at)?
            } else {
                let [x, y, a, b] = data.point(layout.map_or(164, |l| l.line_at(data, false)))?;
                openarchistudio_core::curves::Curve::line(P2(x, y), P2(a, b))
            };
            let pair = self.db.one(data, "line-marker").ok();
            let mut read = |end| match pair.map(|v| line_marker(v, end)).transpose() {
                Ok(marker) => marker.flatten(),
                Err(e) => {
                    self.report.partial(id, &e);
                    None
                }
            };
            let line = openarchistudio_core::lines::DetailLine {
                start_marker: read(false),
                end_marker: read(true),
                view,
                ceiling: false,
                curve,
                style,
                insulation: None,
                centre_mark: false,
                cloud: None,
                revision: None,
            };
            self.add_paper_element(id, Element::DetailLine(line))?;
            if let Ok(n) = data.short(pen)
                && (1..=255).contains(&n)
            {
                self.session.model_mut().pen_sets.numbers.insert(native_guid(id), n as u8);
            }
            Ok(())
        })();
        if let Err(e) = result {
            self.report.skip("detail line", id, &e);
        }
    }

    pub(super) fn annotations_on(&mut self, owner: Id, sheet: Id, scale: f64) -> Result<()> {
        let v = self.db.get(owner);
        for id in self.db.many(v, "line").into_iter().chain(self.db.many(v, "arc")) {
            self.progress.check()?;
            self.detail_line(id, native_guid(sheet));
        }
        for id in self.db.many(v, "note").into_iter().chain(self.db.many(v, "label")) {
            self.progress.check()?;
            if let Err(e) = self.add_note(id, owner, sheet, scale) {
                self.report.skip("text note", id, &e);
            }
        }
        Ok(())
    }
}

fn detail_arc(v: Data<'_>, at: usize) -> Result<openarchistudio_core::curves::Curve> {
    use openarchistudio_core::curves::Curve;
    let [x, y] = v.point(at)?;
    let centre = P2(x, y);
    let radius = v.mm(at + 16)?;
    let ratio = v.number(at + 32)?;
    require(radius > 0. && ratio > 0., "invalid arc axes")?;
    let whole = v.byte(at + 89)? == 1;
    let sign = if v.byte(at + 88)? == 1 { -1. } else { 1. };
    if (ratio - 1.).abs() >= 1e-8 {
        let angle = v.number(at + 24)?;
        let radii = [radius, sign * radius / ratio];
        // The directions stored with an arc aren't ellipse parameters.
        // Recover those from the actual endpoints in the rotated basis.
        // A signed second radius preserves the start and end arrowheads.
        let ends = if whole {
            None
        } else {
            let [x, y, a, b] = v.point(at + 56)?;
            Some([P2(x, y), P2(a, b)])
        };
        let (s, c) = angle.sin_cos();
        let parameter = |p: P2| {
            let d = p - centre;
            (d.dot(P2(-s, c)) / radii[1]).atan2(d.dot(P2(c, s)) / radii[0]).to_degrees()
        };
        let span = ends.map(|pair| pair.map(parameter));
        let curve = Curve::Ellipse { centre, radii, angle: angle.to_degrees(), span };
        curve.check("elliptical arc")?;
        if let Some([start, end]) = ends {
            require(curve.start().dist(start) <= 0.001 && curve.end().dist(end) <= 0.001, "inconsistent ellipse endpoints")?;
        }
        return Ok(curve);
    }
    if whole {
        return Ok(Curve::Circle { centre, radius });
    }
    let [x, y, a, b] = v.point(at + 56)?;
    let begin = v.number(at + 40)?;
    let end = v.number(at + 48)?;
    let sweep = sign * ((end - begin) * sign).to_degrees().rem_euclid(360.);
    require(sweep.abs() > 1e-6, "empty circular arc")?;
    Ok(Curve::arc(P2(x, y), P2(a, b), sweep))
}

#[test]
fn rotated_ellipses_keep_their_axes_and_directed_endpoints() {
    let mut data = vec![0; 90];
    let values = [3., 4., 2., std::f64::consts::FRAC_PI_2, 2., 0., 0., 3., 6., 4., 4.];
    for (i, value) in values.iter().enumerate() {
        data[8 * i..8 * i + 8].copy_from_slice(&value.to_le_bytes());
    }
    data[89] = 1;
    let full = detail_arc(Data(&data), 0).unwrap();
    assert!(full.at(90.).dist(P2(2000., 4000.)) < 1e-8);
    data[89] = 0;
    for (reflected, sweep) in [(0, 270.), (1, 90.)] {
        data[88] = reflected;
        let arc = detail_arc(Data(&data), 0).unwrap();
        assert!(arc.start().dist(P2(3000., 6000.)) < 1e-8);
        assert!(arc.end().dist(P2(4000., 4000.)) < 1e-8);
        let (start, end) = arc.domain();
        assert!((end - start - sweep).abs() < 1e-8);
    }
    data[72..80].copy_from_slice(&5f64.to_le_bytes());
    assert!(detail_arc(Data(&data), 0).is_err());
}

// The arrow record stores two independently styled heads and a visibility
// mask. The source's linkage flag does not change the resolved per-end ink.
fn line_marker(v: Data<'_>, end: bool) -> Result<Option<openarchistudio_core::lines::Marker>> {
    use openarchistudio_core::lines::{Marker, MarkerShape::*};
    let side = if end { 2 } else { 1 };
    if v.byte(94)? & side == 0 {
        return Ok(None);
    }
    let at = if end { 82 } else { 71 };
    let shape = match v.byte(at + 2)? {
        20 => Circle,
        21 => CrossCircle,
        22 => Disc,
        23 => Slash15,
        24 => Open15,
        25 => Closed15,
        26 => Filled15,
        27 => Slash30,
        28 => Open30,
        29 => Closed30,
        30 => Filled30,
        31 => Slash45,
        32 => Open45,
        33 => Closed45,
        34 => Filled45,
        35 => Slash60,
        36 => Open60,
        37 => Closed60,
        38 => Filled60,
        39 => Slash90,
        40 => Target,
        41 => Band,
        42 => Left15,
        43 => Right15,
        44 => Left30,
        45 => Right30,
        46 => Left45,
        47 => Right45,
        48 => Left60,
        49 => Right60,
        50 => Slash75,
        _ => return Err("unknown line marker".into()),
    };
    let marker = Marker { shape, size: v.number(at + 3)?, pen: u8::try_from(v.short(at)?).map_err(|_| "invalid marker pen")? };
    marker.check()?;
    Ok(Some(marker))
}
