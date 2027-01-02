//! Opening surrounds in the window: Properties gives a window one of its own and its type's, and makes and edits them.

use super::*;
use openarchistudio_core::surround::Turned;

const WINDOW: &str = "wall {\"points\": [[0,0],[6000,0]]}\nwindow {\"at\": [3000,0]}";

fn one(h: &Harness<BimApp>, name: &str) -> openarchistudio_core::surround::Surround {
    h.state().session.model.types.opening_surround.get(name).cloned().unwrap_or_else(|| panic!("no surround `{name}`"))
}

fn picked(commands: &str) -> (Harness<'static, BimApp>, u64) {
    let mut h = app(&format!("{WINDOW}\n{commands}"));
    let id = ids(&h, "window")[0];
    h.state_mut().selection = vec![id];
    h.run();
    (h, id)
}

#[test]
fn a_new_surround_is_made_from_a_window_and_given_to_it() {
    let (mut h, id) = picked("");
    press(&mut h, "New Opening Surround");
    press(&mut h, "OK");
    assert_eq!(field(&h, id, "surround"), json!("Opening Surround 1"), "{}", h.state().status.text);
    let turned = Turned { layers: 1, ..Default::default() };
    assert_eq!(one(&h, "Opening Surround 1").outside, turned);
    assert_eq!(one(&h, "Opening Surround 1").subframe, Some(Default::default()), "a new one has a subframe");
    press(&mut h, "Edit Opening Surround");
    let all: Vec<_> = h.get_all_by_role_and_label(Role::CheckBox, "Lintel").collect();
    all.last().expect("the lintel's box").click_accesskit();
    drop(all);
    h.run();
    for (label, text) in [("Height", "200"), ("Bearing Each Side", "250")] {
        let all: Vec<_> = h.get_all_by_role_and_label(Role::TextInput, label).collect();
        let field = all.last().expect("the field");
        field.focus();
        field.type_text(text);
        drop(all);
        h.run();
    }
    let all: Vec<_> = h.get_all_by_role_and_label(Role::CheckBox, "Outer Sill").collect();
    all.last().expect("the sill's box").click_accesskit();
    drop(all);
    h.run();
    for (label, text) in [("Thickness", "30"), ("Past the Wall Face", "40"), ("Slope, %", "2.5"), ("Widen Each Side", "60")] {
        let all: Vec<_> = h.get_all_by_role_and_label(Role::TextInput, label).collect();
        let field = all.last().expect("the field");
        field.focus();
        field.type_text(text);
        drop(all);
        h.run();
    }
    press(&mut h, "OK");
    let made = one(&h, "Opening Surround 1");
    let sill = made.outer_sill.unwrap_or_else(|| panic!("no sill: {}", h.state().status.text));
    assert_eq!((sill.thickness, sill.overhang, sill.sides, sill.slope), (30.0, 40.0, 0.0, 2.5));
    let reveal = made.inner_reveal.expect("a reveal");
    assert_eq!((reveal.widen, reveal.shape), (60.0, openarchistudio_core::surround::RevealShape::Splayed));
    assert!(made.head && !made.fixed_hole && made.inner_sill.is_none() && made.subframe.is_some());
    let lintel = one(&h, "Opening Surround 1").lintel.expect("a lintel");
    assert_eq!((lintel.height, lintel.bearing, lintel.depth), (200.0, 250.0, None), "{}", h.state().status.text);
}

#[test]
fn a_window_has_its_type_s_surround_its_own_or_none() {
    let (mut h, id) = picked("type {\"category\": \"opening surround\", \"name\": \"Coat\", \"outside\": {\"layers\": 1}}");
    choose(&mut h, "Opening Surround of Type", "Coat");
    let name = |h: &Harness<BimApp>| {
        let m = &h.state().session.model;
        openarchistudio_core::surround::name_of(m, m.elements.get(id).unwrap()).map(str::to_owned)
    };
    assert_eq!(name(&h).as_deref(), Some("Coat"), "{}", h.state().status.text);
    assert_eq!(field(&h, id, "surround"), Value::Null);
    choose(&mut h, "Opening Surround", "None");
    assert_eq!((name(&h), field(&h, id, "surround")), (None, json!("")));
    choose(&mut h, "Opening Surround", "By Type");
    assert_eq!(name(&h).as_deref(), Some("Coat"));
}

#[test]
fn a_window_s_settings_say_when_the_surround_makes_its_sill() {
    let surround =
        |sill: &str| format!("type {{\"category\": \"opening surround\", \"name\": \"Coat\", \"{sill}\": {{\"thickness\": 30}}}}");
    for (sill, said) in [("inner_sill", true), ("outer_sill", false)] {
        // A wall of no layers takes no surround.
        let layers = r#"type {"category": "wall", "name": "Layered", "layers": [{"function": "structure", "thickness": 200}, {"function": "finish", "thickness": 20}]}"#;
        let (mut h, id) = picked(&format!("{}\n{layers}", surround(sill)));
        let wall = ids(&h, "wall")[0];
        h.state_mut().session.execute("modify", &json!({"id": wall, "type": "Layered"})).unwrap();
        let p = json!({"id": id, "object": "Casement Window", "variant": "1200 x 1500", "surround": "Coat"});
        h.state_mut().session.execute("modify", &p).unwrap();
        let m = &h.state().session.model;
        let given = openarchistudio_core::surround::sill_from(m, m.elements.get(id).unwrap(), false);
        assert_eq!(given.is_some(), said, "{sill}");
        h.run();
        assert_eq!(h.query_by_label("Not used: “Coat” makes the sill").is_some(), said, "{sill}: in Properties");
        h.state_mut().open_element_settings();
        h.run();
        // Properties lists the board too, so its page in the dialog is looked for by turning them all.
        let mut found = false;
        for _ in 0..7 {
            found |= h.query_by_label_contains("“Coat” makes the sill here").is_some();
            press(&mut h, ">");
        }
        assert_eq!(found, said, "{sill}: in the window's settings");
    }
}
