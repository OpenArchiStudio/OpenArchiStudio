use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Id;
use openarchistudio_core::render::*;
use serde_json::json;

/// The sample house and a far row of rooms, and a view of each storey's plan: fitted, and zoomed in on a corner.
fn house() -> (Session, Id) {
    let mut s = Session::new();
    s.script(openarchistudio_core::sample::SAMPLE).unwrap();
    s.script(
        r#"wall {"points": [[60000, 0], [60000, 5000], [84000, 5000], [84000, 0]], "closed": true, "type": "Exterior - 300mm"}
            wall {"points": [[64000, 0], [64000, 5000]], "type": "Interior - 100mm"}
            wall {"points": [[72000, 0], [72000, 5000]], "type": "Interior - 100mm"}
            door {"at": [62000, 0], "type": "Single 800 x 2100"}
            door {"at": [64000, 2500], "type": "Single 800 x 2100"}
            floor {"boundary": [[60000, 0], [84000, 0], [84000, 5000], [60000, 5000]]}
            room {"point": [62000, 2500], "name": "Far"}
            room {"point": [78000, 2500], "name": "Farther"}
            tag {}"#,
    )
    .unwrap();
    let level = s.model.levels().into_iter().next().unwrap().0;
    (s, level)
}

fn of_kind(s: &Session, kind: &str) -> Vec<Id> {
    s.model.elements.iter().filter(|(_, e)| e.category() == kind).map(|(id, _)| *id).collect()
}

/// Each edit of `edits` run, the plan drawn again after it from the draw before (the twin in [`draw_kept`] holds it to the whole
/// plan), and its pixels compared with the whole plan's; how many were drawn again rather than whole.
fn edits(s: &mut Session, level: Id, view: View, ceiling: bool, edits: &[(&str, serde_json::Value)]) -> usize {
    let (_, mut kept) = openarchistudio_core::render::draw_near_kept(&s.model, level, view, ceiling, None);
    let mut again = 0;
    for (command, params) in edits {
        s.execute(command, params).unwrap_or_else(|e| panic!("{command} {params}: {e}"));
        let (d, k) = openarchistudio_core::render::draw_near_kept(&s.model, level, view, ceiling, Some(kept));
        again += usize::from(k.again);
        let whole = if ceiling { draw_ceiling_near(&s.model, level, view) } else { draw_near(&s.model, level, view) };
        assert!(rgba(&d, None).unwrap() == rgba(&whole, None).unwrap(), "after {command} {params}: other pixels than the whole plan's");
        kept = k;
    }
    again
}

#[test]
fn plan_keeps_an_unreferenced_opening_mark_but_redraws_a_tag_or_moved_opening() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0, 0], [6000, 0]]}
            door {"at": [2500, 0], "type": "Single 800 x 2100", "mark": "A"}"#,
    )
    .unwrap();
    let door = of_kind(&s, "door")[0];
    let level = s.model.levels()[0].0;
    let view = plan_fit(&s.model, level, 600, 400, false);
    let (unchanged, mut kept) = draw_near_kept(&s.model, level, view, false, None);
    s.execute("modify", &json!({"id":door, "mark":"B"})).unwrap();
    assert!(kept.advance_marks(&s.model));
    assert!(rgba(&unchanged, None).unwrap() == rgba(&draw_near(&s.model, level, view), None).unwrap());
    s.execute("move", &json!({"ids":[door], "by":[100,0]})).unwrap();
    assert!(!kept.advance_marks(&s.model));
    s.execute("tag", &json!({"ids":[door]})).unwrap();
    let (_, mut tagged) = draw_near_kept(&s.model, level, view, false, None);
    s.execute("modify", &json!({"id":door, "mark":"C"})).unwrap();
    assert!(!tagged.advance_marks(&s.model));
}

#[test]
fn a_recovered_number_can_measure_the_surviving_span_without_losing_the_saved_subspan() {
    use openarchistudio_core::commands::element_json;
    use openarchistudio_core::model::{DimKind, Element, Model};
    let mut s = Session::new();
    let level = s.model.levels()[0].0;
    let fresh = || s.model.elements.fresh();
    let d = serde_json::from_value(json!({
        "view":s.model.guid(level), "type":s.model.dimension_type_for_new(DimKind::Aligned),
        "refs":[{"at":[0,0,0]},{"at":[2400,0,0]}], "at":[0,600,0],
        "chain":{"source":fresh(),"witnesses":[fresh(), fresh()],"origins":[[0,0,0],[2400,0,0]],"retained_measure":900.}
    }))
    .unwrap();
    let id = s.model_mut().insert(Element::Dimension3D(d));
    let label = |m: &Model| {
        let view = View { width: 640, height: 480, scale: 0.1, cx: 1200., cy: 300., angle: 0. };
        let drawing = draw_near(m, level, view);
        drawing.dimension_labels.iter().find(|l| l.owner == id).unwrap().text.clone()
    };
    let original = label(&s.model);
    assert_eq!(element_json(&s.model, id)["original_label_active"], true);
    let full = json!({"id":id, "full_span":true});
    s.execute("dimension_text", &full).unwrap();
    let measured = label(&s.model);
    assert_ne!(original, measured);
    let (saved, warnings) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(warnings.is_empty(), "{warnings:?}");
    assert_eq!(label(&saved), measured);
    let fields = element_json(&saved, id);
    assert_eq!(fields["original_label_active"], false);
    assert_eq!(fields["original_label_mm"], 900.);
    assert_eq!(fields["length"], 2400.);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(label(&s.model), original);
    s.execute("dimension_text", &full).unwrap();
    s.execute("dimension_text", &json!({"id":id, "full_span":false})).unwrap();
    assert_eq!(label(&s.model), original);
}

#[test]
fn plan_again_after_a_free_instance_move_keeps_cuts_and_updates_dimension_witnesses() {
    use openarchistudio_core::model::Element;
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0, 0], [6000, 0]]}
            door {"at": [2500, 0], "type": "Single 800 x 2100"}
            component {"object": "Table", "variant": "1600 x 900", "at": [1500, 1800]}
            component {"object": "Table", "variant": "1600 x 900", "at": [4500, 1800]}"#,
    )
    .unwrap();
    let level = s.model.levels()[0].0;
    let tables = of_kind(&s, "component");
    let hosts = openarchistudio_core::view3d::witness_geometry(&s.model, &tables.iter().copied().collect());
    let anchors: Vec<_> = tables.iter().map(|&id| json!({"element":s.model.guid(id),"bounds":hosts[&id].bounds})).collect();
    let fresh = || s.model.elements.fresh();
    let d = serde_json::from_value(json!({
        "view":s.model.guid(level), "refs":[{"at":[1500,1800,0]},{"at":[4500,1800,0]}], "at":[3000,3300,0],
        "chain":{"source":fresh(),"witnesses":[fresh(), fresh()],"origins":[[1500,1800,0],[4500,1800,0]],"anchors":anchors}
    }))
    .unwrap();
    let dim = s.model_mut().insert(Element::Dimension3D(d));
    let view = plan_fit(&s.model, level, 640, 480, false);
    let (a, kept) = draw_near_kept(&s.model, level, view, false, None);
    let Some(Element::Component(c)) = s.model_mut().elements.get_mut(tables[0]) else { panic!() };
    c.at.0 += 300.;
    let (b, next) = draw_near_kept(&s.model, level, view, false, Some(kept));
    assert!(next.again);
    let whole = draw_near(&s.model, level, view);
    assert!(rgba(&b, None).unwrap() == rgba(&whole, None).unwrap());
    let label = |d: &Drawing| d.dimension_labels.iter().find(|l| l.owner == dim).unwrap().text.clone();
    assert_ne!(label(&a), label(&b));
    assert_eq!(label(&b), label(&whole));
}

/// What dimensions measure is asked again only of what an edit is near or that points at it, and of nothing where only the view
/// changed: an imported plan's nine hundred spans took most of the time it was drawn in after a wall was moved.
#[test]
fn a_plan_drawn_again_measures_again_only_the_hosts_near_the_edit() {
    use openarchistudio_core::model::Element;
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0, 0], [6000, 0]]}
            component {"object": "Table", "variant": "1600 x 900", "at": [1500, 2800]}
            wall {"points": [[40000, 0], [46000, 0]]}
            component {"object": "Table", "variant": "1600 x 900", "at": [41500, 2800]}"#,
    )
    .unwrap();
    let level = s.model.levels()[0].0;
    let (walls, tables) = (of_kind(&s, "wall"), of_kind(&s, "component"));
    let hosts = openarchistudio_core::view3d::witness_geometry(&s.model, &walls.iter().chain(&tables).copied().collect());
    assert_eq!(hosts.len(), 4);
    let mut dims = Vec::new();
    for (wall, table, x) in [(walls[0], tables[0], 1500.0), (walls[1], tables[1], 41500.0)] {
        let anchors = [wall, table].map(|id| json!({"element": s.model.guid(id), "bounds": hosts[&id].bounds}));
        let fresh = || s.model.elements.fresh();
        let (from, to) = (hosts[&wall].bounds[1][1], hosts[&table].bounds[0][1]);
        let d = serde_json::from_value(json!({
            "type": "Diagonal - 2.5mm Arial", "view": s.model.guid(level), "refs": [{"at": [x, from, 0]}, {"at": [x, to, 0]}], "at": [x + 1500.0, from, 0],
            "chain": {"source": fresh(), "witnesses": [fresh(), fresh()], "origins": [[x, from, 0], [x, to, 0]], "anchors": anchors}
        }))
        .unwrap();
        dims.push(s.model_mut().insert(Element::Dimension3D(d)));
    }
    let view = plan_fit(&s.model, level, 900, 400, false);
    let label = |d: &Drawing, dim: Id| d.dimension_labels.iter().find(|l| l.owner == dim).unwrap().text.clone();
    let (first, kept) = draw_near_kept(&s.model, level, view, false, None);
    assert_eq!(kept.hosts_kept, 0);
    s.execute("move", &json!({"ids": [walls[0]], "by": [0, 300]})).unwrap();
    let (moved, kept) = draw_near_kept(&s.model, level, view, false, Some(kept));
    assert!(kept.again);
    assert_eq!(kept.hosts_kept, 3, "all but the wall moved: both tables stand clear of it");
    assert!(rgba(&moved, None).unwrap() == rgba(&draw_near(&s.model, level, view), None).unwrap());
    assert_ne!(label(&moved, dims[0]), label(&first, dims[0]));
    assert_eq!(label(&moved, dims[1]), label(&first, dims[1]));
    // Closer in, the plan is another drawing of the same model.
    let near = View { scale: view.scale * 2.0, ..view };
    let (closer, kept) = draw_near_kept(&s.model, level, near, false, Some(kept));
    assert!(!kept.again);
    assert_eq!(kept.hosts_kept, 4);
    assert!(rgba(&closer, None).unwrap() == rgba(&draw_near(&s.model, level, near), None).unwrap());
}

#[test]
fn a_plan_drawn_again_after_an_edit_is_the_whole_plan_drawn_again() {
    let (s, level) = house();
    let fit = plan_fit(&s.model, level, 900, 600, false);
    for (zoom, at) in [(1.0, (fit.cx, fit.cy)), (6.0, (64000.0, 2500.0)), (3.0, (5000.0, 3500.0))] {
        let view = View { scale: fit.scale * zoom, cx: at.0, cy: at.1, ..fit };
        for ceiling in [false, true] {
            let (mut s, level) = house();
            let list = list(&s);
            let again = edits(&mut s, level, view, ceiling, &list);
            assert!(again * 2 >= list.len(), "zoom {zoom}, ceiling {ceiling}: only {again} of {} edits drawn again", list.len());
        }
    }
}

/// Edits of the house: walls, doors, rooms, components and tags moved, made and deleted, undone and done again.
fn list(s: &Session) -> Vec<(&'static str, serde_json::Value)> {
    let walls = of_kind(s, "wall");
    let doors = of_kind(s, "door");
    let rooms = of_kind(s, "room");
    let components = of_kind(s, "component");
    let tags = of_kind(s, "tag");
    vec![
        ("move", json!({"ids": [walls[0]], "by": [0, 120]})),
        ("move", json!({"ids": [walls[walls.len() - 1]], "by": [250, 0]})),
        ("move", json!({"ids": [doors[0]], "by": [300, 0]})),
        ("delete", json!({"ids": [doors[doors.len() - 1]]})),
        ("undo", json!({})),
        ("redo", json!({})),
        ("modify", json!({"ids": [rooms[0]], "name": "Kitchen again"})),
        ("move", json!({"ids": [rooms[1]], "by": [400, 300]})),
        ("move", json!({"ids": [components[0]], "by": [200, 200]})),
        ("move", json!({"ids": [tags[0]], "by": [500, 0]})),
        ("wall", json!({"points": [[61000, 1000], [63000, 1000]], "type": "Interior - 100mm"})),
        ("wall", json!({"points": [[1000, 3500], [4000, 3500]], "type": "Interior - 100mm"})),
        ("delete", json!({"ids": [walls[1]]})),
        ("undo", json!({})),
        ("door", json!({"at": [68000, 5000], "type": "Single 800 x 2100"})),
        ("room", json!({"point": [68000, 2500], "name": "Between"})),
    ]
}

/// A plane's name cuts the traces it lies on and keeps off an elevation mark: drawn again, each piece of a cut trace is in its
/// place and the names stand where the whole plan puts them.
#[test]
fn named_planes_cut_and_beside_a_mark_are_drawn_again_as_the_whole_plan() {
    let mut s = Session::new();
    s.script(
        r#"reference_plane {"start": [0, 0], "end": [4000, 0], "name": "Axis"}
            reference_plane {"start": [4200, -3000], "end": [4200, 3000], "name": "Cross"}
            elevation {"start": [-600, -500], "end": [-600, 500]}"#,
    )
    .unwrap();
    let level = s.model.levels().into_iter().next().unwrap().0;
    let view = View { scale: 0.1, cx: 2000.0, cy: 0.0, ..plan_fit(&s.model, level, 900, 600, false) };
    let (planes, marks) = (of_kind(&s, "refplane"), of_kind(&s, "elevation"));
    let list = [
        ("move", json!({"ids": [planes[0]], "by": [0, 100]})),
        ("move", json!({"ids": [marks[0]], "by": [100, 0]})),
        ("delete", json!({"ids": [marks[0]]})),
        ("undo", json!({})),
    ];
    assert!(edits(&mut s, level, view, false, &list) > 0);
}

/// The shells are drawn after every component, whichever is older, and a framed wall's members after every wall's layers: kept as
/// if each was drawn where its element comes, a plan with a shell older than a component was drawn whole after every edit.
#[test]
fn shells_among_components_framed_walls_and_regions_are_drawn_again_in_their_places() {
    let mut s = Session::new();
    s.script(
        r#"shell {"profile": {"points": [[0, 0], [3000, 0]]}, "sweep": {"kind": "extruded", "along": [0, 2000, 0]}, "at": [0, 0]}
            component {"object": "Table", "variant": "1600 x 900", "at": [1500, 6000]}
            shell {"profile": {"points": [[0, 0], [3000, 0]]}, "sweep": {"kind": "extruded", "along": [0, 2000, 0]}, "at": [5000, 0]}
            morph {"boundary": [[9000, 0], [10000, 0], [10000, 1000], [9000, 1000]], "height": 500}
            component {"object": "Table", "variant": "1600 x 900", "at": [6500, 6000]}
            morph {"boundary": [[11000, 0], [12000, 0], [12000, 1000], [11000, 1000]], "height": 2500}
            wall {"points": [[0, 9000], [8000, 9000]], "type": "Exterior - 300mm"}
            wall {"points": [[0, 12000], [8000, 12000]], "type": "Interior - 100mm"}
            filled_region {"type": "Diagonal Up", "sketch": [[[500, 4900], [2500, 4900]], [[2500, 4900], [2500, 5600]], [[2500, 5600], [500, 5600]], [[500, 5600], [500, 4900]]]}"#,
    )
    .unwrap();
    let level = s.model.levels()[0].0;
    let view = plan_fit(&s.model, level, 700, 700, false);
    let (walls, tables, shells) = (of_kind(&s, "wall"), of_kind(&s, "component"), of_kind(&s, "shell"));
    let morphs = of_kind(&s, "morph");
    let region = of_kind(&s, "region")[0];
    let list = [
        ("move", json!({"ids": [walls[0]], "by": [100, 0]})),
        ("move", json!({"ids": [tables[0]], "by": [0, 100]})),
        ("move", json!({"ids": [shells[1]], "by": [100, 0]})),
        ("move", json!({"ids": [morphs[0]], "by": [100, 0]})),
        ("edit_morph", json!({"id": morphs[1], "action": "stretch", "at": [11000, 0, 0], "scale": [1, 2, 1]})),
        ("move", json!({"ids": [walls[1]], "by": [0, 100]})),
        ("move", json!({"ids": [region], "by": [200, 0]})),
        ("undo", json!({})),
    ];
    assert_eq!(edits(&mut s, level, view, false, &list), list.len(), "each drawn again, not whole");
}

#[test]
fn what_reaches_the_whole_plan_draws_it_whole() {
    let (mut s, level) = house();
    let view = plan_fit(&s.model, level, 900, 600, false);
    let (_, kept) = openarchistudio_core::render::draw_near_kept(&s.model, level, view, false, None);
    // The plan's level moved: everything it shows is elsewhere.
    s.execute("modify", &json!({"ids": [level], "elevation": 200})).unwrap();
    let (_, kept) = openarchistudio_core::render::draw_near_kept(&s.model, level, view, false, Some(kept));
    assert!(!kept.again);
    // A type changed: what draws in it is drawn otherwise.
    s.execute("move", &json!({"ids": [of_kind(&s, "wall")[0]], "by": [0, 50]})).unwrap();
    let (_, kept) = openarchistudio_core::render::draw_near_kept(&s.model, level, view, false, Some(kept));
    assert!(kept.again);
    // Another view: drawn whole.
    let moved = View { cx: view.cx + 100.0, ..view };
    let (_, kept) = openarchistudio_core::render::draw_near_kept(&s.model, level, moved, false, Some(kept));
    assert!(!kept.again);
}
