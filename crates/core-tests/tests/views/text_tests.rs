//! Text notes and their types, driven through commands as a front end drives them: the types, the fonts, the parts of
//! a note bold, italic or underlined, a file from before text types, and what is drawn (pixels of the PNG).

use serde_json::{Value, json};

use openarchistudio_core::engine::Session;
use openarchistudio_core::geom::P2;
use openarchistudio_core::model::{Element, Id, LeaderKind, Model, Note};
use openarchistudio_core::render::{self, Drawing, Prim, View};

fn run(s: &mut Session, c: &str, p: Value) -> Value {
    s.execute(c, &p).unwrap_or_else(|e| panic!("{c} {p}: {e}"))
}

fn err(s: &mut Session, c: &str, p: Value) -> String {
    s.execute(c, &p).err().unwrap_or_else(|| panic!("{c} {p} was accepted"))
}

fn id_of(v: &Value) -> Id {
    v["id"].as_u64().unwrap_or_else(|| panic!("no id in {v}"))
}

fn note(s: &Session, id: Id) -> Note {
    match s.model.elements.get(id) {
        Some(Element::Text(n)) => n.clone(),
        e => panic!("{id} is {e:?}"),
    }
}

/// How many dark pixels the plan of the first level draws at 0.1 px a mm round its middle (at 1 : 100, a 5 mm capital
/// is 50 px high), and the leftmost and rightmost of them.
fn ink(m: &Model) -> (usize, u32, u32) {
    let view = View { angle: 0.0, scale: 0.1, cx: 0.0, cy: 0.0, width: 800, height: 400 };
    let d = render::draw(m, 100_000, view);
    let pm = tiny_skia::Pixmap::decode_png(&render::png(&d).unwrap()).unwrap();
    let (mut n, mut lo, mut hi) = (0, u32::MAX, 0);
    for (i, p) in pm.pixels().iter().enumerate() {
        if u32::from(p.red()) + u32::from(p.green()) + u32::from(p.blue()) < 300 {
            n += 1;
            let x = i as u32 % pm.width();
            (lo, hi) = (lo.min(x), hi.max(x));
        }
    }
    (n, lo, hi)
}

/// A session whose plan holds one note saying `text` at the plan's middle, at 1:100, of `type`.
fn with_note(text: &str, kind: &str, more: Value) -> (Session, Id) {
    let mut s = Session::new();
    let mut p = json!({"text": text, "at": [-3000, 500], "type": kind});
    if let (Some(p), Some(more)) = (p.as_object_mut(), more.as_object()) {
        p.extend(more.clone());
    }
    let id = id_of(&run(&mut s, "text", p));
    (s, id)
}

#[test]
fn a_project_starts_with_text_types_that_are_library_entries_and_text_type_makes_renames_and_deletes_them() {
    let mut s = Session::new();
    let listed = run(&mut s, "text_type", json!({}));
    assert_eq!(listed["types"].as_object().unwrap().keys().collect::<Vec<_>>(), ["2.5mm", "3.5mm", "5mm"]);
    let fonts: Vec<&str> = listed["fonts"].as_array().unwrap().iter().filter_map(Value::as_str).collect();
    for f in ["Arial", "IBM Plex Sans", "IBM Plex Mono", "OpenArchiStudio Lettering"] {
        assert!(fonts.contains(&f), "{f} in {fonts:?}");
    }
    assert_eq!(listed["types"]["2.5mm"]["font"], "Arial", "the default font");
    assert!(listed["drawn_with"]["2.5mm"].is_string());
    // A new one, from another, in another font with a border.
    let t = run(&mut s, "text_type", json!({"name": "Title", "like": "5mm", "font": "ibm plex mono", "bold": true, "border": true}));
    assert_eq!(
        (t["type"]["size"].as_f64(), t["type"]["font"].as_str(), t["type"]["border"].as_bool()),
        (Some(5.0), Some("IBM Plex Mono"), Some(true))
    );
    assert!(s.model.library.id(&openarchistudio_core::library::Kind::TextType, "Title").is_some(), "a text type is a library entry");
    let n = id_of(&run(&mut s, "text", json!({"text": "Hall", "at": [0, 0], "type": "Title"})));
    // Its notes follow a rename; it can't go while one is of it.
    run(&mut s, "text_type", json!({"name": "Title", "rename": "Heading"}));
    assert_eq!(note(&s, n).type_name, "Heading");
    assert!(err(&mut s, "text_type", json!({"name": "Heading", "delete": true})).contains(&n.to_string()));
    // A file names it by GUID, and opens with it.
    let file = s.model.to_json().unwrap();
    let guid = s.model.library.guid(&openarchistudio_core::library::Kind::TextType, "Heading").unwrap().to_string();
    assert!(file.contains(&guid));
    let (opened, left_out) = Model::read(&file).unwrap();
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(opened.elements.get(n).map(|e| matches!(e, Element::Text(t) if t.type_name == "Heading")), Some(true));
    for (p, what) in [
        (json!({"name": "X", "font": "No Such Font Zq"}), "no font `No Such Font Zq`"),
        (json!({"name": "X", "size": 0}), "size"),
        (json!({"name": "X", "width_factor": 20}), "width factor"),
        (json!({"name": "X", "border_offset": -1}), "border offset"),
        (json!({"name": "X", "border_pen": 17}), "pen"),
        (json!({"name": "X", "like": "Nope"}), "Nope"),
        (json!({"name": "2.5mm", "rename": "3.5mm"}), "already"),
        (json!({"name": "X", "colour": "#ff0000"}), "colour"),
    ] {
        let e = err(&mut s, "text_type", p.clone());
        assert!(e.contains(what), "{p}: {e}");
    }
}

#[test]
fn a_note_is_of_a_type_and_its_runs_override_its_formatting_where_it_lets_them() {
    let mut s = Session::new();
    let n = id_of(&run(&mut s, "text", json!({"text": "Bold and plain", "at": [0, 0]})));
    assert_eq!(note(&s, n).type_name, "2.5mm", "the type a new note gets");
    assert!(err(&mut s, "text", json!({"text": "x", "at": [0, 0], "size": 3})).contains("text type"));
    assert!(err(&mut s, "text", json!({"text": "x", "at": [0, 0], "type": "Nope"})).contains("2.5mm"));
    assert!(err(&mut s, "text", json!({"text": "x", "at": [0, 0], "runs": [{"from": 0, "to": 9, "bold": true}]})).contains("run 0"));
    let runs = json!([{"from": 0, "to": 4, "bold": true}]);
    run(&mut s, "modify", json!({"id": n, "override_format": true, "runs": runs}));
    // A new type keeps them; so does new text, on what didn't change.
    run(&mut s, "modify", json!({"id": n, "type": "5mm"}));
    assert_eq!(serde_json::to_value(&note(&s, n).runs).unwrap(), runs);
    run(&mut s, "modify", json!({"id": n, "text": "Very Bold and plain"}));
    let r = note(&s, n).runs;
    assert_eq!((r[0].from, r[0].to), (5, 9), "the bold word moved along with what came before it");
    // Lines and every character count: a note in Hungarian, Greek and Cyrillic.
    let u = id_of(&run(&mut s, "text", json!({"text": "Árvíztűrő\nΣ Ж", "at": [0, 0], "runs": [{"from": 10, "to": 11, "italic": true}]})));
    assert_eq!(note(&s, u).runs[0].from, 10);
    let e = s.execute("elements", &json!({"ids": [u]})).unwrap();
    assert!(e.to_string().contains("Árvíztűrő"), "{e}");
}

#[test]
fn a_note_is_drawn_in_its_types_font_size_and_weight_and_its_bold_runs_draw_heavier() {
    let (plain, _) = with_note("Heavy text", "5mm", json!({}));
    let (bold, _) = with_note("Heavy text", "5mm", json!({"override_format": true, "runs": [{"from": 0, "to": 5, "bold": true}]}));
    let (ignored, _) = with_note("Heavy text", "5mm", json!({"runs": [{"from": 0, "to": 5, "bold": true}]}));
    let (small, _) = with_note("Heavy text", "2.5mm", json!({}));
    let (p, b, i, sm) = (ink(&plain.model), ink(&bold.model), ink(&ignored.model), ink(&small.model));
    assert!(p.0 > 200, "{p:?}");
    assert!(b.0 > p.0 * 11 / 10, "bold draws heavier: {} against {}", b.0, p.0);
    assert_eq!(i, p, "runs do nothing until the note overrides its formatting");
    assert!(sm.0 < p.0 / 2 && sm.2 - sm.1 < (p.2 - p.1) * 2 / 3, "half the size: {sm:?} against {p:?}");
    // Underlined, a line under it; in the stroke lettering, other letters.
    let (under, _) = with_note("Heavy text", "5mm", json!({"override_format": true, "runs": [{"from": 0, "to": 10, "underline": true}]}));
    assert!(ink(&under.model).0 > p.0 + 100);
    let (mut lettered, n) = with_note("Heavy text", "5mm", json!({}));
    run(&mut lettered, "text_type", json!({"name": "5mm", "font": "OpenArchiStudio Lettering"}));
    assert_ne!(ink(&lettered.model), p);
    // A border round it, which a leader starts from.
    let (mut boxed, _) = with_note("Heavy text", "5mm", json!({}));
    run(&mut boxed, "text_type", json!({"name": "5mm", "border": true, "border_offset": 2}));
    let x = ink(&boxed.model);
    assert!(x.0 > p.0 && x.1 < p.1 && x.2 > p.2, "a box round it, past its letters: {x:?} against {p:?}");
    assert!(note(&lettered, n).text == "Heavy text");
}

#[test]
fn letters_no_font_has_are_question_marks_and_every_other_one_is_drawn() {
    let (hungarian, _) = with_note("őű", "5mm", json!({}));
    // Of the last private-use plane: no font has them.
    let (unknown, _) = with_note("\u{10FFFD}\u{10FFFD}", "5mm", json!({}));
    let (mut asked, n) = with_note("??", "5mm", json!({}));
    run(&mut asked, "text_type", json!({"name": "Lettered", "font": "OpenArchiStudio Lettering", "size": 5}));
    run(&mut asked, "modify", json!({"id": n, "type": "Lettered"}));
    assert_eq!(ink(&unknown.model), ink(&asked.model), "drawn as the lettering's question mark");
    assert_ne!(ink(&hungarian.model), ink(&unknown.model));
    assert!(ink(&hungarian.model).0 > 50);
}

#[test]
fn a_notes_frame_turns_its_layout_into_the_drawing_and_back() {
    let (s, n) = with_note("Turned\nnote", "5mm", json!({"angle": 30}));
    let view = View { angle: 0.0, scale: 0.1, cx: 0.0, cy: 0.0, width: 800, height: 400 };
    let d = render::draw(&s.model, 100_000, view);
    let n = note(&s, n);
    let layout = render::note_layout(&s.model, &n);
    let f = d.note_frame(&n, &layout);
    let (x, y) = (layout.lines[1].chars[2].x, layout.lines[1].baseline);
    let back = f.mm(f.px((x, y)));
    assert!((back.0 - x).abs() < 1e-3 && (back.1 - y).abs() < 1e-3, "{back:?}");
    assert_eq!(layout.index_at(back), layout.lines[1].chars[2].index);
}

/// The last line a note draws, past its lettering and its border: its leader.
fn leader_line(s: &Session, id: Id) -> (render::Drawing, Vec<(f32, f32)>) {
    let view = View { scale: 0.1, cx: 0.0, cy: 0.0, width: 800, height: 400, angle: 0.0 };
    let d = render::draw(&s.model, 100_000, view);
    let pts = d
        .prims
        .iter()
        .zip(&d.owners)
        .filter(|(_, o)| **o == Some(id))
        .filter_map(|(p, _)| match p {
            render::Prim::Line { pts, .. } => Some(pts.clone()),
            _ => None,
        })
        .next_back()
        .unwrap_or_else(|| panic!("{id} draws no leader"));
    (d, pts)
}

/// #381: a note's leader is straight, in two segments (level out of the note for its lettering's height, then to the
/// point), or an arc bowing from that shoulder's corner.
#[test]
fn a_notes_leader_is_straight_two_segments_or_an_arc() {
    let target = [3000.0, 1500.0];
    let at = |d: &render::Drawing| d.view.px(P2(target[0], target[1]));
    // Straight: from the note's side to the point in one stroke.
    let (s, n) = with_note("Lintel", "5mm", json!({"leader": target}));
    let (d, straight) = leader_line(&s, n);
    assert_eq!(straight.len(), 2);
    assert_eq!(straight[1], at(&d));
    // Two segments: level out of the note, then to the point.
    let (s, n) = with_note("Lintel", "5mm", json!({"leader": target, "leader_kind": "two_segment"}));
    let (d, two) = leader_line(&s, n);
    assert_eq!((two.len(), two[2]), (3, at(&d)));
    assert_eq!(two[0].1, two[1].1, "the shoulder runs level");
    assert!(two[1].0 - two[0].0 > 1.0, "the shoulder runs toward the point");
    // A point the note's lettering itself stands over still gets its shoulder away from the note, never back across the
    // text it belongs to: the point sits just inside where its straight leader leaves the note, in the note's own frame.
    let from = d.view.mm(straight[0]);
    let (s, n) = with_note("Lintel", "5mm", json!({"leader": [from.0 - 200.0, 1200.0], "leader_kind": "two_segment"}));
    let (_, over) = leader_line(&s, n);
    assert_eq!(over.len(), 3);
    assert!(over[1].0 > over[0].0, "the shoulder runs away from the note");
    // Curved: an arc, in steps, bowed away from the straight line between its ends.
    let (s, n) = with_note("Lintel", "5mm", json!({"leader": target, "leader_kind": "curved"}));
    let (d, curve) = leader_line(&s, n);
    assert!(curve.len() > 3);
    assert_eq!(curve[curve.len() - 1], at(&d));
    let (a, b) = (curve[0], curve[curve.len() - 1]);
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let len = dx.hypot(dy).max(1e-6);
    let bow = curve.iter().map(|p| ((p.0 - a.0) * dy - (p.1 - a.1) * dx).abs() / len).fold(0.0, f32::max);
    assert!(bow > 1.0, "bowed {bow} px from the chord");
}

/// #381: a leader's kind is the note's, straight unless told, and left out of the file while it is straight.
#[test]
fn a_leader_kind_is_the_notes_and_a_straight_one_is_left_out_of_the_file() {
    let mut s = Session::new();
    let n = id_of(&run(&mut s, "text", json!({"text": "Note", "at": [0, 0], "leader": [1000, 1000]})));
    assert_eq!(note(&s, n).leader_kind, LeaderKind::Straight);
    assert!(!s.model.to_json().unwrap().contains("leader_kind"), "a straight leader writes nothing extra");
    run(&mut s, "modify", json!({"id": n, "leader_kind": "curved"}));
    assert_eq!(note(&s, n).leader_kind, LeaderKind::Curved);
    assert_eq!(serde_json::to_value(note(&s, n)).unwrap()["leader_kind"], json!("curved"));
    // A kind given before the note has a leader is kept for the one it may get.
    let m = id_of(&run(&mut s, "text", json!({"text": "Note", "at": [0, 0], "leader_kind": "two_segment"})));
    assert_eq!(note(&s, m).leader_kind, LeaderKind::TwoSegment);
    let e = err(&mut s, "text", json!({"text": "x", "at": [0, 0], "leader_kind": "zigzag"}));
    assert!(e.contains("two_segment"), "{e}");
}

#[test]
fn a_font_this_system_has_not_opens_and_is_drawn_with_what_stands_in_for_it() {
    let (mut s, n) = with_note("Elsewhere", "5mm", json!({}));
    run(&mut s, "text_type", json!({"name": "5mm", "font": "IBM Plex Sans"}));
    let plex = ink(&s.model);
    // As a project from a machine with Futura Zq names it.
    let mut file: Value = serde_json::from_str(&s.model.to_json().unwrap()).unwrap();
    let types = file["text_types"].as_object_mut().unwrap();
    let five = types.values_mut().find(|t| t["size"] == 5.0).unwrap();
    five["font"] = json!("Futura Zq");
    let (m, left_out) = Model::read(&file.to_string()).unwrap();
    assert!(left_out.is_empty() && m.check().is_ok());
    assert_eq!(m.text_types["5mm"].font, "Futura Zq", "kept as the file has it");
    assert_eq!(ink(&m), plex, "drawn in Plex Sans, which stands in for what no one has");
    // A command may not name it, but Type Properties' OK sends it back unchanged, and that stands.
    let mut t = Session::new();
    t.model = std::sync::Arc::new(m);
    assert!(err(&mut t, "text_type", json!({"name": "3.5mm", "font": "Futura Zq"})).contains("no font"));
    run(&mut t, "text_type", json!({"name": "5mm", "font": "futura zq", "size": 6}));
    assert_eq!(t.model.text_types["5mm"].font, "Futura Zq");
    assert!(note(&s, n).type_name == "5mm");
}

#[test]
fn glyph_identity_keeps_unicode_ranges_fallbacks_and_spacing() {
    use openarchistudio_core::text::{self, Face, Source, TextType};
    let t = TextType { font: text::LETTERING.into(), size: 3.5, width_factor: 1.2, ..TextType::default() };
    let source = "Ae\u{301} Σ\n\té\u{10fffd}";
    let l = text::layout(&t, source, &[]);
    let placed: Vec<_> = l.lines.iter().flat_map(|l| &l.chars).collect();
    let expected: Vec<_> = source.char_indices().filter(|(_, c)| *c != '\n').collect();
    let sans = ttf_parser::Face::parse(text::PLEX_SANS, 0).unwrap();
    for (p, &(start, ch)) in placed.iter().zip(&expected) {
        assert_eq!(p.text_range, start..start + ch.len_utf8());
        assert_eq!(&source[p.text_range.clone()], ch.to_string());
        if matches!(ch, '\u{301}' | 'Σ') {
            let g = p.shape.glyph.as_ref().unwrap();
            assert_eq!(g.face, Face::bundled(Source::Sans, false, false));
            assert_eq!(g.id, sans.glyph_index(ch).unwrap().0);
            assert_eq!(g.cap_to_em, f32::from(sans.units_per_em()) / f32::from(sans.capital_height().unwrap()));
        } else {
            assert!(p.shape.glyph.is_none(), "lettering, tabs and the missing-glyph question mark have no font glyph");
        }
    }
    assert_eq!(placed.len(), expected.len());
    assert_eq!(l.lines[1].chars[0].index, 6, "caret indices still count characters, not bytes");
}

#[test]
fn glyph_identity_keeps_spaces_and_variable_weight_faces() {
    use openarchistudio_core::text::{self, Face, Source, Style, TextType};
    for (font, source, data) in [(text::SANS, Source::Sans, text::PLEX_SANS), (text::MONO, Source::Mono, text::PLEX_MONO)] {
        let t = TextType { font: font.into(), ..TextType::default() };
        let text = "H H";
        let styles = [Style::default(), Style::default(), Style { bold: true, italic: true, ..Style::default() }];
        let l = text::layout(&t, text, &styles);
        let mut parsed = ttf_parser::Face::parse(data, 0).unwrap();
        for p in &l.lines[0].chars {
            let g = p.shape.glyph.as_ref().unwrap();
            assert_eq!(g.face, Face::bundled(source.clone(), p.style.bold, p.style.italic));
            if let Some(w) = g.face.weight {
                assert!(parsed.set_variation(ttf_parser::Tag::from_bytes(b"wght"), f32::from(w)).is_some());
            }
            assert_eq!(g.id, parsed.glyph_index(p.ch).unwrap().0);
            assert_eq!(g.cap_to_em, f32::from(parsed.units_per_em()) / f32::from(parsed.capital_height().unwrap()));
            assert_eq!(p.text_range, p.index..p.index + 1);
        }
        let chars = &l.lines[0].chars;
        let space = &chars[1].shape;
        assert!(space.fill.is_empty() && space.strokes.is_empty() && chars[1].advance > 0.0);
        let bold = &chars[2];
        let glyph = bold.shape.glyph.as_ref().unwrap();
        if source == Source::Sans {
            assert_eq!(glyph.face.weight, Some(700));
            assert_ne!(chars[0].shape.fill, bold.shape.fill);
        } else {
            assert!(glyph.face.heavy && !bold.shape.strokes.is_empty());
            assert!(bold.advance > chars[0].advance, "synthetic bold adds its stroke width to the advance");
        }
    }
}

/// The plan of the first level at 0.1 px a mm, (3000, 2000) in its middle.
fn plan(s: &Session) -> Drawing {
    render::draw(&s.model, 100_000, View { width: 800, height: 600, scale: 0.1, cx: 3000.0, cy: 2000.0, angle: 0.0 })
}

/// A new project with note `p` in its first plan, and that plan.
fn drawn(p: Value) -> (Session, Id, Drawing) {
    let mut s = Session::new();
    let id = id_of(&run(&mut s, "text", p));
    let d = plan(&s);
    (s, id, d)
}

#[test]
fn a_note_has_a_lettering_of_its_own_that_no_other_shares_and_a_type_takes_back() {
    let (mut s, id, _) = drawn(json!({"text": "Own words", "at": [3000, 2000], "lettering": {"size": 5, "strike": true}}));
    let types = s.model.text_types.clone();
    let lettering = |s: &Session| s.model.note_lettering(&note(s, id)).into_owned();
    assert_eq!((lettering(&s).size, lettering(&s).strike, lettering(&s).font.as_str()), (5.0, true, "Arial"));
    // A change of one thing keeps the rest, and takes that thing's overrides off its parts.
    let runs = json!([{"from": 0, "to": 3, "font": "IBM Plex Mono", "bold": true}]);
    run(&mut s, "modify", json!({"id": id, "override_format": true, "runs": runs}));
    run(&mut s, "modify", json!({"id": id, "lettering": {"font": "IBM Plex Sans"}}));
    let n = note(&s, id);
    assert_eq!((lettering(&s).font.as_str(), lettering(&s).size), ("IBM Plex Sans", 5.0));
    assert_eq!((n.runs.len(), n.runs[0].font.clone(), n.runs[0].bold), (1, None, Some(true)));
    assert_eq!(s.model.text_types, types, "no type is made or changed");
    // A text type is the note's lettering again, as null is.
    run(&mut s, "modify", json!({"id": id, "type": "3.5mm"}));
    assert_eq!((lettering(&s).size, note(&s, id).lettering), (3.5, None));
    for bad in [json!({"size": 0}), json!({"wide": 1}), json!(5), json!({"background": 300}), json!({"font": "No Such Font Here"})] {
        assert!(s.execute("modify", &json!({"id": id, "lettering": bad})).is_err(), "{bad}");
    }
}

#[test]
fn a_space_in_a_sized_text_box_can_be_filled_in_and_restored() {
    let (mut s, id, _) = drawn(json!({"text":" ", "at":[3000, 2000], "alignment_width":12}));
    let slot = note(&s, id);
    assert!(slot.is_space_placeholder());
    assert_eq!(render::note_layout(&s.model, &slot).width, 12.);
    for fields in [json!({"alignment_width":null}), json!({"text":""}), json!({"text":"\t"})] {
        let mut p = fields;
        p["id"] = json!(id);
        assert!(s.execute("modify", &p).is_err());
    }
    run(&mut s, "modify", json!({"id":id, "text":"A"}));
    let filled = note(&s, id);
    assert_eq!(filled.at, slot.at);
    assert_eq!(filled.alignment_width, slot.alignment_width);
    assert!(!filled.is_space_placeholder());
    run(&mut s, "undo", json!({}));
    assert_eq!(note(&s, id), slot);
    run(&mut s, "redo", json!({}));
    assert_eq!(note(&s, id), filled);
}

#[test]
fn a_wrapped_note_breaks_at_its_width_and_its_anchor_stays_where_it_was_put() {
    let long = "a rather long line of words that wraps";
    let wrapped = json!({"text": long, "at": [3000, 2000], "alignment_width": 20, "wrap": true, "align": "justify"});
    let (s, id, _) = drawn(wrapped.clone());
    let layout = render::note_layout(&s.model, &note(&s, id));
    assert!(layout.lines.len() > 2 && layout.width == 20.0, "{} lines, {}", layout.lines.len(), layout.width);
    assert!(layout.lines[0].left + layout.lines[0].width > 20.0 - 1e-6, "justified");
    let points = |anchor: &str, text: &str| {
        let mut p = wrapped.clone();
        (p["anchor"], p["text"]) = (json!(anchor), json!(text));
        let (_, id, d) = drawn(p);
        d.text_points_of(id)[0]
    };
    let at = (400.0, 300.0);
    let near = |p: (f32, f32)| (p.0 - at.0).abs() < 0.01 && (p.1 - at.1).abs() < 0.01;
    // The centre of its bottom side, however many lines there are.
    for text in ["one", long] {
        let q = points("bottom", text);
        let low = q.iter().map(|p| p.1).fold(f32::MIN, f32::max);
        assert!(q.iter().any(|&p| near(p) && p.1 == low), "{text}: {q:?}");
        assert!(q.iter().all(|p| p.1 <= at.1 + 0.01));
    }
    let q = points("right", long);
    assert!(q.iter().all(|p| p.0 <= at.0 + 0.01) && q.iter().any(|p| (p.0 - at.0).abs() < 0.01));
    let mut s = s;
    assert!(s.execute("modify", &json!({"id": id, "alignment_width": null})).is_err(), "a note that wraps needs a width");
    // Another anchor point leaves the block where it is, however it is turned.
    run(&mut s, "modify", json!({"id": id, "angle": 30}));
    let was = plan(&s).text_points_of(id)[0];
    run(&mut s, "modify", json!({"id": id, "anchor": "bottom_right"}));
    let now = plan(&s).text_points_of(id)[0];
    assert!(was.iter().zip(&now).all(|(a, b)| (a.0 - b.0).abs() < 0.05 && (a.1 - b.1).abs() < 0.05), "{was:?} {now:?}");
    assert_ne!(note(&s, id).at, P2(3000.0, 2000.0));
}

#[test]
fn a_readable_note_turned_upside_down_reads_the_right_way_up_in_the_same_place() {
    let at = |angle: f64, readable: bool| {
        let (_, id, d) = drawn(json!({"text": "Up", "at": [3000, 2000], "angle": angle, "readable": readable}));
        let Some(Prim::Text { frame, .. }) =
            d.prims.iter().zip(&d.owners).find(|(p, o)| **o == Some(id) && matches!(p, Prim::Text { .. })).map(|p| p.0)
        else {
            panic!("no text")
        };
        let q = d.text_points_of(id)[0];
        (frame.angle.rem_euclid(std::f32::consts::TAU), *q.last().unwrap())
    };
    let ((down, a), (up, b)) = (at(180.0, false), at(180.0, true));
    assert!((down - std::f32::consts::PI).abs() < 1e-4 && up.min(std::f32::consts::TAU - up) < 1e-4, "{down} {up}");
    assert!((a.0 - b.0).abs() < 0.1 && (a.1 - b.1).abs() < 3.0, "{a:?} {b:?}");
    assert_eq!(at(30.0, true), at(30.0, false));
}

#[test]
fn a_part_of_a_note_has_its_own_pen_and_a_ground_hides_what_is_under() {
    let (mut s, id, _) = drawn(json!({"text": "ab", "at": [3000, 2000], "lettering": {"background": 0}, "override_format": true,
        "runs": [{"from": 1, "to": 2, "pen": 7}]}));
    run(&mut s, "pen_sets", json!({"save_as": "Mine"}));
    let d = plan(&s);
    let mine: Vec<_> = (0..d.prims.len()).filter(|&i| d.owners[i] == Some(id)).collect();
    assert_eq!(d.parts[mine[0]], render::Part::Paper, "its ground is under its letters");
    let parts: Vec<_> = mine[1..].iter().map(|&i| d.parts[i]).collect();
    assert_eq!(parts, [render::Part::Text, render::Part::IndexedPen(7)]);
    // Without a set a pen given is the standard one of its number, and the whole note's is its border's too.
    let (mut s, id, d) = drawn(json!({"text": "ab", "at": [3000, 2000], "lettering": {"pen": 3, "border": true}}));
    let ink = s.model.pens(Some(100_000)).entry(3).unwrap().rgb;
    let inks: Vec<_> = (0..d.prims.len())
        .filter(|&i| d.owners[i] == Some(id))
        .map(|i| match &d.prims[i] {
            Prim::Text { fallback, .. } => fallback
                .iter()
                .map(|p| match p {
                    Prim::Fill { color, .. } | Prim::Line { color, .. } => [color.0, color.1, color.2],
                    _ => panic!("neither a letter nor a line"),
                })
                .collect(),
            Prim::Line { color, .. } => vec![[color.0, color.1, color.2]],
            _ => panic!("neither a letter nor a line"),
        })
        .collect();
    assert!(inks.len() == 2 && inks.iter().flatten().all(|c| *c == ink), "{inks:?} {ink:?}");
    assert!(s.execute("modify", &json!({"id": id, "lettering": {"pen": 0}})).is_err());
    let runs = json!([{"from": 0, "to": 1, "pen": 0}]);
    assert!(s.execute("modify", &json!({"id": id, "runs": runs})).is_err(), "pens start at 1");
}

#[test]
fn a_side_of_a_text_brought_in_breaks_its_lines_and_leaves_the_other_side() {
    use openarchistudio_core::render::{note_box, note_widened};
    let mut s = Session::new();
    let text = "Walls of the ground floor are of brick on a lime mortar";
    for (anchor, angle) in [("top_left", 0.0), ("center", 90.0), ("bottom_right", 30.0)] {
        let id = s.execute("text", &json!({"text": text, "at": [1000, 2000], "anchor": anchor, "angle": angle})).unwrap()["id"]
            .as_u64()
            .unwrap();
        for right in [true, false] {
            let Some(Element::Text(n)) = s.model.elements.get(id) else { panic!("a text") };
            let [a, b, _, d] = note_box(&s.model, n);
            // A third of the way in from the side taken, off to one side of the block's own line.
            let (stays, taken) = if right { (a, b) } else { (b, a) };
            let to = stays + (taken - stays) * (2.0 / 3.0) + (d - a) * 0.4;
            let now = note_widened(&s.model, n, right, to);
            let fields = json!({"id": id, "wrap": now.wrap, "alignment_width": now.alignment_width, "at": [now.at.0, now.at.1]});
            s.execute("modify", &fields).unwrap();
            let Some(Element::Text(n)) = s.model.elements.get(id) else { panic!("a text") };
            let [c, e, _, f] = note_box(&s.model, n);
            let along = |p: P2| (p - stays).dot((b - a).unit());
            let kept = if right { c } else { e };
            assert!(along(kept).abs() < 1.0, "{anchor}, {right}: the other side went {}", along(kept));
            assert!((e.dist(c) / b.dist(a) - 2.0 / 3.0).abs() < 0.05, "{anchor}, {right}: {} of {}", e.dist(c), b.dist(a));
            assert!(f.dist(c) > d.dist(a) + 1.0, "{anchor}, {right}: more lines than there were");
        }
    }
}
