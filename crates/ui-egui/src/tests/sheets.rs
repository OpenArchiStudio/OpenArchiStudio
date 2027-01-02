//! A sheet drawn with no title block is a choice of its Title Block, beside the built-in one and the project's, not a
//! separate drawing path.
use super::*;

#[test]
fn model_view_options_cancel_is_local_and_ok_creates_one_undo_step() {
    let mut h = harness(BOX, 0.25, true);
    let id = 100000;
    let key = openarchistudio_core::ids::Guid::new();
    let panel = json!({"name":"Fixture symbols","guid":"fixture","revision":"r1","fields":[
        {"name":"Marker","label":"Display of fixture markers in reflected ceiling plans","kind":"integer",
         "control":"picture_radio","choices":[{"label":"Short tick","value":1},{"label":"Filled diamond","value":2}],
         "hidden":false,"rows":0,"columns":0,"values":[1]},
        {"name":"Outline","label":"Show outline","kind":"yesno","control":"picture_toggle",
         "hidden":false,"rows":0,"columns":0,"values":[false]}
    ]});
    h.state_mut().run("model_options", json!({"catalogue":{"plan":key,"sets":{(key.to_string()):{"name":"Sketch","libraries":[panel]}}}}));
    h.run();
    for apply in [false, true] {
        h.state_mut().edit_model_options(json!(id));
        h.run();
        if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
            h.render().unwrap().save(std::path::Path::new(&folder).join("options.png")).unwrap();
        }
        h.get_by_value("Show full doors").click();
        h.run();
        press(&mut h, "Hide on floor plans");
        press(&mut h, "Construction element options");
        press(&mut h, "Fixture symbols");
        press(&mut h, "Filled diamond");
        press(&mut h, "Off");
        if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
            h.render().unwrap().save(std::path::Path::new(&folder).join("library-options.png")).unwrap();
        }
        press(&mut h, "Fixture symbols");
        press(&mut h, "Construction element options");
        press(&mut h, if apply { "OK" } else { "Cancel" });
        assert!(h.state().select_title_block.is_none());
        let m = &h.state().session.model;
        let set = &m.model_options.sets[&key];
        assert_eq!(set.construction.doors.showing == openarchistudio_core::model_options::Showing::Hidden, apply);
        assert_eq!(set.libraries[0].fields[0].values[0], if apply { 2 } else { 1 });
        assert_eq!(set.libraries[0].fields[1].values[0], apply);
        assert_eq!(openarchistudio_core::graphics::graphics_of(m, id).unwrap().model_options_id, apply.then_some(key));
    }
    h.state_mut().run("undo", json!({}));
    h.run();
    let m = &h.state().session.model;
    assert_eq!(m.model_options.sets[&key].construction, Default::default());
    assert_eq!(m.model_options.sets[&key].libraries[0].fields[0].values[0], 1);
    assert_eq!(m.model_options.sets[&key].libraries[0].fields[1].values[0], json!(false));
    assert_eq!(openarchistudio_core::graphics::graphics_of(m, id).unwrap().model_options_id, None);
}

#[test]
fn saved_window_settings_keep_the_working_3d_view_virtual_until_an_edit_is_applied() {
    let mut h = harness(BOX, 0.25, true);
    let key = h.state().session.model.guid(100000);
    h.state_mut().edit_source_view(key);
    h.run();
    let column = h.get_by_value("Entire model").rect();
    for value in ["All layers", "Fine", "Automatic", "Default", "No Overrides", "No renovation filter", "Project settings", "Original zoom"]
    {
        let aligned = h.get_all_by_role(Role::ComboBox).any(|n| {
            let r = n.rect();
            n.value().as_deref() == Some(value) && (r.left() - column.left()).abs() < 1. && (r.right() - column.right()).abs() < 1.
        });
        assert!(aligned, "{value} should line up with {column:?}");
    }
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("plan-view.png")).unwrap();
    }
    press(&mut h, "Cancel");
    let set = openarchistudio_core::ids::Guid::new();
    let name = "Рабочая документация с обозначениями дверей и окон, лестниц, ограждений и навесных стен";
    h.state_mut().run("model_options", json!({"catalogue":{"plan":set,"sets":{(set.to_string()):{"name":name}}}}));
    for width in [600., 1280.] {
        h.set_size(egui::vec2(width, 800.));
        h.state_mut().edit_source_view(key);
        h.run();
        let short = h.get_by_value("Entire model").rect();
        // The working plan also shows the active set in the main window.
        // Measure the selector in the settings column, even if its label
        // is long enough to displace the edit button.
        let long = h
            .get_all_by_role(Role::ComboBox)
            .filter(|n| n.value().as_deref() == Some(name))
            .map(|n| n.rect())
            .min_by(|a, b| (a.left() - short.left()).abs().total_cmp(&(b.left() - short.left()).abs()))
            .expect("model view options selector");
        assert!((long.left() - short.left()).abs() < 1. && (long.right() - short.right()).abs() < 1., "{long:?} vs {short:?}");
        assert!(
            h.query_all_by_label("…").any(|n| {
                let r = n.rect();
                r.y_range().contains(long.center().y) && r.left() >= long.right() && r.right() <= width
            }),
            "the edit button must fit beside {long:?} at {width}"
        );
        if width == 600.
            && let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS")
        {
            h.render().unwrap().save(std::path::Path::new(&folder).join("narrow-view.png")).unwrap();
        }
        press(&mut h, "Cancel");
    }
    h.state_mut().open_3d(None);
    h.run();
    for apply in [false, true] {
        assert!(h.state().session.model.default_3d().is_none());
        h.state_mut().edit_working_3d();
        h.run();
        if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
            h.render().unwrap().save(std::path::Path::new(&folder).join("view3d.png")).unwrap();
        }
        h.get_by_value("Entire model").click();
        h.run();
        press(&mut h, "Without finishes");
        press(&mut h, if apply { "OK" } else { "Cancel" });
        assert!(h.state().select_title_block.is_none());
    }
    let m = &h.state().session.model;
    let g = openarchistudio_core::graphics::graphics_of(m, m.default_3d().unwrap()).unwrap();
    assert_eq!(g.structure, openarchistudio_core::graphics::StructureDisplay::WithoutFinishes);
    h.state_mut().run("undo", json!({}));
    h.run();
    assert!(h.state().session.model.default_3d().is_none());
}

#[test]
fn model_view_combinations_can_be_edited_in_russian_and_discarded_with_the_parent_view() {
    use crate::lang::Lang;
    let mut h = harness(BOX, 0.25, true);
    let id = 100000;
    let key = h.state().session.model.guid(id);
    h.state_mut().lang = Lang::Russian;
    h.state_mut().edit_source_view(key);
    h.run();
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("view-ru.png")).unwrap();
    }
    press(&mut h, "…");
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("options-ru.png")).unwrap();
    }
    h.get_by_value("Полный показ окон").click();
    h.run();
    press(&mut h, "Только проём");
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("opening-ru.png")).unwrap();
    }
    let (ok, cancel) = (crate::lang::t("OK"), crate::lang::t("Cancel"));
    press(&mut h, ok);
    assert!(h.state().session.model.model_options.is_default());
    press(&mut h, cancel);
    let m = &h.state().session.model;
    assert!(m.model_options.is_default());
    assert!(openarchistudio_core::graphics::graphics_of(m, id).unwrap().model_options_id.is_none());
}

#[test]
fn document_from_3d_window() {
    let mut h = harness(BOX, 0.25, true);
    h.state_mut().open_3d(None);
    h.run();
    let one = ids(&h, "wall")[0];
    h.state_mut().selection = vec![one];
    h.state_mut().act(crate::context::Action::Isolate3D);
    h.run();
    h.state_mut().act(crate::context::Action::NewDocument);
    h.run();
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("document.png")).unwrap();
    }
    press(&mut h, "OK");
    let key = h.state().active_3d().unwrap();
    let m = &h.state().session.model;
    let Some(openarchistudio_core::model::Element::View3D(view)) = m.elements.get(key) else { panic!() };
    assert_eq!(view.document.as_ref().unwrap().members.as_ref().unwrap(), &std::collections::BTreeSet::from([m.guid(one)]));
    assert_eq!(h.state().vector_document(), Some(key));
    let source = m.guid(key);
    h.state_mut().edit_source_view(source);
    h.run();
    press(&mut h, "Cast shadows");
    press(&mut h, "Shadow contours");
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("document-display.png")).unwrap();
    }
    press(&mut h, "OK");
    let sun = openarchistudio_core::graphics::graphics_of(&h.state().session.model, key).unwrap().sun;
    assert!(sun.shadows && sun.contours);
    h.state_mut().paper.orbit_of = Some(key);
    h.run();
    h.state_mut().act(crate::context::Action::ReplaceDocument);
    h.run();
    press(&mut h, "OK");
    assert_eq!(h.state().active_3d(), Some(key));
    assert_eq!(openarchistudio_core::graphics::graphics_of(&h.state().session.model, key).unwrap().sun, sun);
}

#[test]
fn pen_dialog() {
    let mut h = harness(BOX, 0.25, true);
    assert_eq!(h.state().session.model.pen_sets.sets.len(), 9);
    assert_eq!(h.state().session.model.pen_sets.model, 2);
    press(&mut h, "Pens and Colors");
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("pens.png")).unwrap();
    }
    press(&mut h, "OK");
    assert!(h.state().pens.is_none());
}

#[test]
fn placed_drawing_settings() {
    let mut h = harness(
        r#"wall {"points":[[0,0],[8000,0],[8000,6000],[0,6000]],"closed":true}
           sheet {"name":"Ground floor","title_block":"none"}
           place {"sheet":"A101","view":"Level 1","at":[195,148],"scale":50}"#,
        0.25,
        true,
    );
    let sheet = ids(&h, "sheet")[0];
    let vp = ids(&h, "viewport")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    h.state_mut().selection = vec![vp];
    assert!(h.state_mut().edit_drawing());
    h.run();
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("drawing.png")).unwrap();
    }
    press(&mut h, "View Settings");
    if let Ok(folder) = std::env::var("OAS_LAYOUT_SCREENSHOTS") {
        h.render().unwrap().save(std::path::Path::new(&folder).join("view.png")).unwrap();
    }
    press(&mut h, "Back to drawing");
    press(&mut h, "Size and appearance");
    press(&mut h, "Transparent background");
    press(&mut h, "OK");
    assert!(h.state().select_title_block.is_none());
    assert!(matches!(h.state().session.model.elements.get(vp),Some(Element::Viewport(v)) if v.transparent));
}

#[test]
fn a_sheets_size_and_orientation_are_chosen_from_dropdowns_and_custom_takes_numbers() {
    // A sheet with a title block is on its type's paper: Size and Orientation are a sheet's of none, as Revit's.
    let mut h = harness("sheet {\"size\": \"A4\"}", 0.25, false);
    let titled = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(titled));
    h.run();
    assert!(h.query_by_role_and_label(Role::ComboBox, "Size").is_none(), "its title block type's paper");
    let mut h = harness("sheet {\"size\": \"A4\", \"title_block\": \"none\"}", 0.25, false);
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    assert_eq!(combo_value(&h, "Size"), "A4");
    assert_eq!(combo_value(&h, "Orientation"), "Landscape");
    assert!(h.query_by_role_and_label(Role::TextInput, "Size").is_none(), "Size is a choice, not a typed string");

    choose(&mut h, "Size", "A3");
    assert_eq!(field(&h, sheet, "size"), json!("A3"));
    choose(&mut h, "Orientation", "Portrait");
    assert_eq!(field(&h, sheet, "orientation"), json!("portrait"));
    assert_eq!(h.state().session.model.sheet(sheet).unwrap().paper(), Some(P2(297.0, 420.0)));
    choose(&mut h, "Orientation", "Landscape");
    assert_eq!(h.state().session.model.sheet(sheet).unwrap().paper(), Some(P2(420.0, 297.0)));

    choose(&mut h, "Size", "Custom…");
    type_into(&mut h, "Width", "500");
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, sheet, "size"), json!("500 x 297"));
    type_into(&mut h, "Height", "400");
    key(&mut h, Key::Enter);
    assert_eq!(field(&h, sheet, "size"), json!("500 x 400"));
    choose(&mut h, "Orientation", "Portrait");
    assert_eq!(h.state().session.model.sheet(sheet).unwrap().paper(), Some(P2(400.0, 500.0)));
}

#[test]
fn a_viewport_turns_in_properties_and_by_rotate() {
    let mut h = harness(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
           sheet {"name": "Plans"}
           place {"sheet": "A101", "view": "Level 1"}"#,
        0.25,
        true,
    );
    let sheet = ids(&h, "sheet")[0];
    let viewport = ids(&h, "viewport")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    h.state_mut().selection = vec![viewport];
    h.run();
    let angle = |h: &Harness<BimApp>| match h.state().session.model.elements.get(viewport) {
        Some(Element::Viewport(v)) => v.angle,
        _ => panic!("the viewport is gone"),
    };
    assert_eq!(angle(&h), 0.0);
    h.get_by_label("Rotation").scroll_to_me();
    h.run();
    type_into(&mut h, "Rotation", "90");
    key(&mut h, Key::Enter);
    assert!((angle(&h) - 90.0).abs() < 1e-3);
    h.get_by_label("270°").scroll_to_me();
    h.run();
    press(&mut h, "270°");
    assert!((angle(&h) - 270.0).abs() < 1e-3);
    // The Rotate tool on the sheet: 30° more, typed in its Options Bar.
    shortcut(&mut h, "RO");
    type_into(&mut h, "Angle:", "30");
    key(&mut h, Key::Enter);
    assert!((angle(&h) - 300.0).abs() < 1e-3, "{}", angle(&h));
}

#[test]
fn a_sheets_title_block_is_shown_and_set_to_none_in_properties_in_both_profiles_and_every_look() {
    for profile in [true, false] {
        for (theme, light_canvas) in
            [(egui::ThemePreference::Light, false), (egui::ThemePreference::Dark, false), (egui::ThemePreference::Dark, true)]
        {
            let mut h = harness("sheet {}", 0.25, profile);
            let sheet = ids(&h, "sheet")[0];
            h.state_mut().open_sheet(Sheet::Paper(sheet));
            h.ctx.set_theme(theme);
            h.state_mut().light_canvas = light_canvas;
            h.run();
            assert_eq!(field(&h, sheet, "title_block"), json!("Default Title Block: A3"));
            h.get_by_role_and_label(Role::ComboBox, "Title Block").scroll_to_me();
            h.run();
            assert_eq!(h.get_by_role_and_label(Role::ComboBox, "Title Block").value().as_deref(), Some("Default Title Block: A3"));
            choose(&mut h, "Title Block", "None");
            assert_eq!(field(&h, sheet, "title_block"), Value::Null, "{profile:?}");
            assert!(h.state().session.model.title_block_on(sheet).is_none());
            assert_eq!(h.get_by_role_and_label(Role::ComboBox, "Title Block").value().as_deref(), Some("None"));
            choose(&mut h, "Title Block", "Default Title Block: A3");
            assert_eq!(field(&h, sheet, "title_block"), json!("Default Title Block: A3"), "{profile:?}");
        }
    }
}

/// The middle of sheet `id`'s paper, in paper mm.
fn paper_centre(h: &Harness<BimApp>, id: Id) -> P2 {
    let size = openarchistudio_core::model::paper(&h.state().session.model.sheet(id).unwrap().size).unwrap();
    P2(size.0 / 2.0, size.1 / 2.0)
}

/// A schedule dragged from its row in the Project Browser and let go at paper point `at`: the row
/// is its Button; a selected viewport's name in Properties is a Label of the same text.
fn drag_schedule(h: &mut Harness<BimApp>, label: &str, at: P2) {
    h.get_by_role_and_label(Role::Button, label).scroll_to_me();
    h.run();
    let from = h.get_by_role_and_label(Role::Button, label).rect().center();
    let to = h.state().screen(at);
    drag_screen(h, from, to, PointerButton::Primary);
}

/// Viewport `id`'s frame on its sheet, paper mm.
fn viewport_size(h: &Harness<BimApp>, id: Id) -> P2 {
    let m = &h.state().session.model;
    let Some(Element::Viewport(vp)) = m.elements.get(id) else { panic!("viewport {id}") };
    openarchistudio_core::sheet::size(m, vp.view, vp.scale).expect("its view's size")
}

#[test]
fn a_builtin_schedule_dragged_from_the_browser_lands_on_the_sheet_through_place() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let at = paper_centre(&h, sheet);
    let steps = h.state().session.history().len();
    drag_schedule(&mut h, "Room Schedule", at);
    let (schedules, viewports) = (ids(&h, "schedule"), ids(&h, "viewport"));
    assert_eq!((schedules.len(), viewports.len()), (1, 1), "the built-in schedule became the project's, and it sits on the sheet");
    let vp = viewports[0];
    assert_eq!(field(&h, vp, "view"), json!(schedules[0]), "the viewport shows the schedule");
    let placed = field(&h, vp, "at");
    let (x, y) = (placed[0].as_f64().unwrap(), placed[1].as_f64().unwrap());
    assert!((x - at.0).abs() <= 0.5 && (y - at.1).abs() <= 0.5, "placed where it was let go: {placed} vs {at:?}");
    assert_eq!(h.state().selection, vec![vp], "the new viewport is selected");
    assert_eq!(h.state().status.text, "Placed Room Schedule on A101 - Plans");
    assert!(!h.state().status.error);
    assert_eq!(h.state().session.history().len(), steps + 1, "one undo step");
    h.state_mut().run("undo", json!({}));
    assert!(ids(&h, "viewport").is_empty(), "undo takes the viewport away");
}

#[test]
fn a_project_schedule_dragged_to_a_sheet_is_placed_as_it_is_without_making_another() {
    let mut h =
        app(&format!("{BOX}\nschedule {{\"name\": \"My Schedule\", \"category\": \"multicategory\"}}\nsheet {{\"name\": \"Plans\"}}"));
    let sc = find(&h, |e| matches!(e, Element::Schedule(s) if s.name == "My Schedule"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let at = paper_centre(&h, sheet);
    drag_schedule(&mut h, "My Schedule", at);
    assert_eq!(ids(&h, "schedule"), [sc], "the project's own schedule is the one placed");
    let viewports = ids(&h, "viewport");
    assert_eq!(viewports.len(), 1);
    assert_eq!(field(&h, viewports[0], "view"), json!(sc));
}

#[test]
fn a_schedule_row_is_picked_by_a_click_and_opened_by_a_double_click_now_that_it_can_be_dragged() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    h.get_by_label("Room Schedule").scroll_to_me();
    h.run();
    let row = h.get_by_label("Room Schedule").rect().center();
    click_at(&mut h, row);
    assert!(matches!(h.state().sheet, Sheet::Plan(_)), "a click picks the schedule, it does not open it");
    assert!(matches!(
        h.state().browser_sel.first(),
        Some(crate::browser::BrowserSel::View(crate::browser::Pick::View(Sheet::Schedule("room"))))
    ));
    double_click_at(&mut h, row);
    assert_eq!(h.state().sheet, Sheet::Schedule("room"));
}

#[test]
fn a_schedule_let_go_off_the_paper_or_with_no_sheet_open_places_nothing() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    // No sheet on screen: a drop on the plan says where a schedule may go, and makes nothing.
    let plan = P2(4000.0, 3000.0);
    drag_schedule(&mut h, "Room Schedule", plan);
    assert!(ids(&h, "viewport").is_empty() && ids(&h, "schedule").is_empty());
    assert_eq!(h.state().status.text, "open a sheet to drop a view or a schedule on it");
    // With the sheet open, a release beside its paper makes nothing either.
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let size = openarchistudio_core::model::paper(&h.state().session.model.sheet(sheet).unwrap().size).unwrap();
    drag_schedule(&mut h, "Room Schedule", P2(size.0 / 2.0, -40.0));
    assert!(ids(&h, "viewport").is_empty() && ids(&h, "schedule").is_empty());
}

#[test]
fn a_dragged_schedule_snaps_its_corner_to_a_title_block_corner() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let (title, half) = {
        let m = &h.state().session.model;
        // The title box's top left corner: of the ends of the title block's lines in the paper's bottom right, the leftmost
        // of the highest.
        let paper = m.sheet_paper(sheet).unwrap();
        let ends = openarchistudio_core::sheet::title_corners(m, sheet);
        let in_box = ends.iter().filter(|p| p.0 > paper.0 * 0.4 && p.1 < paper.1 * 0.5);
        let top = in_box.clone().map(|p| p.1).fold(f64::MIN, f64::max);
        let lo = *in_box.filter(|p| p.1 == top).min_by(|a, b| a.0.total_cmp(&b.0)).expect("a title box");
        let sc = openarchistudio_core::schedule::standard(m, "room").1;
        let size = openarchistudio_core::sheet::schedule_size(m, &sc);
        (lo, P2(size.0 / 2.0, size.1 / 2.0))
    };
    // Its bottom left corner would meet the title block's, with the pointer a little off.
    let target = P2(title.0 + half.0, title.1 + half.1);
    drag_schedule(&mut h, "Room Schedule", P2(target.0 + 1.5, target.1 + 1.5));
    let vp = ids(&h, "viewport")[0];
    let at = field(&h, vp, "at");
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    assert!((x - target.0).abs() < 0.01 && (y - target.1).abs() < 0.01, "snapped to the title block: {at} vs {target:?}");
    assert!((x - half.0 - title.0).abs() < 0.01 && (y - half.1 - title.1).abs() < 0.01, "the schedule's corner is on it");
}

#[test]
fn a_dragged_schedule_snaps_its_corner_to_the_sheet_border_too() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let (border, half) = {
        let m = &h.state().session.model;
        // The border's bottom left corner: the lowest, leftmost end of the title block's lines.
        let lo = openarchistudio_core::sheet::title_corners(m, sheet)
            .into_iter()
            .min_by(|a, b| (a.0 + a.1).total_cmp(&(b.0 + b.1)))
            .expect("a border");
        let sc = openarchistudio_core::schedule::standard(m, "door").1;
        let size = openarchistudio_core::sheet::schedule_size(m, &sc);
        (lo, P2(size.0 / 2.0, size.1 / 2.0))
    };
    let target = P2(border.0 + half.0, border.1 + half.1);
    drag_schedule(&mut h, "Door Schedule", P2(target.0 + 1.5, target.1 + 1.5));
    let vp = ids(&h, "viewport")[0];
    let at = field(&h, vp, "at");
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    assert!((x - target.0).abs() < 0.01 && (y - target.1).abs() < 0.01, "snapped to the border: {at} vs {target:?}");
    assert!((x - half.0 - border.0).abs() < 0.01 && (y - half.1 - border.1).abs() < 0.01, "the schedule's corner is on it");
}

#[test]
fn a_dragged_schedule_snaps_its_corner_to_another_schedule_on_the_sheet() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    // A3: the first schedule goes a quarter of the paper in, leaving room for the second at its top right.
    let paper = openarchistudio_core::model::paper(&h.state().session.model.sheet(sheet).unwrap().size).unwrap();
    let start = P2(paper.0 * 0.25, paper.1 * 0.25);
    h.state_mut().run("place", json!({"sheet": sheet, "view": "Room Schedule", "at": [start.0, start.1]})).unwrap();
    h.run();
    let first = ids(&h, "viewport")[0];
    let at = field(&h, first, "at");
    let (x, y) = (at[0].as_f64().unwrap(), at[1].as_f64().unwrap());
    let size = viewport_size(&h, first);
    let door = {
        let m = &h.state().session.model;
        let sc = openarchistudio_core::schedule::standard(m, "door").1;
        openarchistudio_core::sheet::schedule_size(m, &sc)
    };
    // The dragged schedule's bottom left meets the placed one's top right, the pointer a little off.
    let target = P2(x + size.0 / 2.0 + door.0 / 2.0, y + size.1 / 2.0 + door.1 / 2.0);
    drag_schedule(&mut h, "Door Schedule", P2(target.0 + 1.5, target.1 + 1.5));
    let vp = ids(&h, "viewport")[1];
    let placed = field(&h, vp, "at");
    let (px, py) = (placed[0].as_f64().unwrap(), placed[1].as_f64().unwrap());
    assert!((px - target.0).abs() < 0.01 && (py - target.1).abs() < 0.01, "snapped to the schedule: {placed} vs {target:?}");
    assert!(
        (px - door.0 / 2.0 - x - size.0 / 2.0).abs() < 0.01 && (py - door.1 / 2.0 - y - size.1 / 2.0).abs() < 0.01,
        "their corners meet"
    );
}

#[test]
fn a_schedule_already_on_the_sheet_is_not_placed_again_and_an_escape_cancels_a_drag() {
    let mut h = app(&format!("{BOX}\nsheet {{\"name\": \"Plans\"}}"));
    let sheet = ids(&h, "sheet")[0];
    h.state_mut().open_sheet(Sheet::Paper(sheet));
    h.run();
    let at = paper_centre(&h, sheet);
    drag_schedule(&mut h, "Room Schedule", at);
    assert_eq!(ids(&h, "viewport").len(), 1);
    // The same schedule again: `place` refuses it and the status says why.
    drag_schedule(&mut h, "Room Schedule", at);
    assert_eq!(ids(&h, "viewport").len(), 1);
    assert!(h.state().status.error && h.state().status.text.contains("already"), "{:?}", h.state().status);
    // Escape mid-drag: nothing is placed and the model stays as it was.
    let steps = h.state().session.history().len();
    h.get_by_label("Door Schedule").scroll_to_me();
    h.run();
    let from = h.get_by_label("Door Schedule").rect().center();
    let to = h.state().screen(paper_centre(&h, sheet));
    h.hover_at(from);
    h.run();
    h.event(button(from, true));
    h.run();
    h.hover_at(to);
    h.run();
    key(&mut h, Key::Escape);
    h.event(button(to, false));
    h.run();
    assert_eq!(ids(&h, "viewport").len(), 1);
    assert_eq!(h.state().session.history().len(), steps);
}

#[test]
fn paper_frame_returns_without_redrawing_and_never_uses_another_revision() {
    let mut h = app("sheet {\"name\":\"A\"}\nsheet {\"name\":\"B\"}");
    let ids = ids(&h, "sheet");
    let [a, b] = ids[..] else { panic!("two sheets expected") };
    let page = |h: &mut Harness<'static, BimApp>, id| {
        h.state_mut().open_sheet(Sheet::Paper(id));
        h.run();
        h.state().paper.owners(&h.state().session.model, id).unwrap()
    };
    let first = page(&mut h, a);
    let second = page(&mut h, b);
    assert!(std::sync::Arc::ptr_eq(&page(&mut h, a), &first));
    assert!(std::sync::Arc::ptr_eq(&page(&mut h, b), &second));
    h.state_mut().session.execute("rename", &json!({"id":a,"rename":"New name"})).unwrap();
    let edited = page(&mut h, a);
    assert!(!std::sync::Arc::ptr_eq(&edited, &first));
    h.state_mut().session.execute("undo", &json!({})).unwrap();
    assert!(std::sync::Arc::ptr_eq(&page(&mut h, b), &second));
    h.state_mut().session.execute("redo", &json!({})).unwrap();
    assert!(std::sync::Arc::ptr_eq(&page(&mut h, a), &edited));
}
