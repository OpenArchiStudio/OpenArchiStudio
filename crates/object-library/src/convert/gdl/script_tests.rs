//! Scripts of our own, and what the translator draws for them.
use super::*;

type P3 = [f64; 3];

struct Drawn {
    forms: Vec<Value>,
    symbols: Vec<Value>,
    points: Vec<Value>,
    needs: Vec<String>,
    issues: Vec<String>,
    locals: Vec<(String, String)>,
}

/// Runs one script of a part placed on its own, with the inputs `Width` as `a` and `Flag` as `flag`.
fn run_in(signature: &str, role: &str, script: &str) -> Result<Drawn> {
    let part = Part { signature: signature.into(), ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let (catalog, mut issues) = (Catalog::default(), Vec::new());
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Width", "length", json!(1000)).unwrap();
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("a".into(), "(Width / 1000)".into());
    b.vars.insert("flag".into(), "Flag".into());
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert(role.into(), script.into());
    let attempt = translate(&catalog, &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false)?;
    if attempt.stopped.contains(&true) {
        return Err(issues.iter().find(|i| i.contains("DSC:")).cloned().unwrap_or_default());
    }
    b.keep_plan_points(&mut issues);
    let mut take = |key: &str| b.data[key].as_array_mut().map(std::mem::take).unwrap_or_default();
    Ok(Drawn {
        forms: take("forms"),
        symbols: take("symbols"),
        points: take("plan_points"),
        needs: b.structural(),
        issues,
        locals: b.shared.list.take(),
    })
}

#[test]
fn plan_points_transform_like_lines_and_keep_identity_without_ink() {
    let drawn = run_in("GSYM", "2DSC", "id = 32\nadd2 0.1, 0.2\nhotspot2 a, 0, id\nhotspot2 0, 0\nline2 a,0,0,0").unwrap();
    assert_eq!(drawn.symbols.len(), 1);
    assert_eq!(drawn.points.len(), 2);
    assert_eq!(drawn.points[0]["at"], drawn.symbols[0]["line"][0]);
    assert!(drawn.points[0]["at"][0].as_str().unwrap().contains("Width"));
    assert_eq!(drawn.points[0]["source_id"], 32);
    assert_eq!(drawn.points[1]["at"], drawn.symbols[0]["line"][1]);
    assert!(drawn.points[1].get("source_id").is_none());
    assert!(!drawn.issues.iter().any(|issue| issue.contains("hotspot2")));
}

#[test]
fn plan_points_accept_arithmetic_without_changing_the_drawing_or_its_inputs() {
    let lines = "id = 20\nline2 -a/2, 0, (a + a)/4, 0.125";
    let snaps = "hotspot2 -A/2, 0, id+1\nhotspot2 (a+a)/4, 1/8, id+2";
    let plain = run_in("GSYM", "2DSC", lines).unwrap();
    let drawn = run_in("GSYM", "2DSC", &format!("{lines}\n{snaps}")).unwrap();
    assert_eq!(drawn.symbols, plain.symbols);
    assert_eq!(drawn.locals, plain.locals);
    assert_eq!(drawn.needs, plain.needs);
    assert_eq!(drawn.issues, plain.issues);
    assert_eq!(drawn.points.len(), 2);
    for (i, p) in drawn.points.iter().enumerate() {
        assert_eq!(p["source_id"], 21 + i);
        assert_eq!(p["at"], drawn.symbols[0]["line"][i]);
    }
}

fn projected_points(script: &str) -> crate::convert::Conversion {
    let entry = Entry {
        path: "Offset.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("span", "length", 800.).unwrap();
    scripts.scalar("inset", "length", 50.).unwrap();
    scripts.scalar("pitch", "angle", 30.).unwrap();
    scripts.scalar("mode", "integer", 2.).unwrap();
    scripts.by_role.insert("2DSC".into(), format!("line2 0,0,span,0\n{script}"));
    crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0
}

#[test]
fn plan_points_projection_keeps_the_edited_offsets_and_angle_separate_from_ink() {
    let result = projected_points("hotspot2 span*COS(pitch)/2, inset+SIN(pitch)*span, 61\nhotspot2 inset/2,0,62");
    let def = result.definition.unwrap();
    assert_eq!(def["symbols"].as_array().unwrap().len(), 1);
    let points = def["plan_points"].as_array().unwrap();
    assert_eq!(points.len(), 2, "{points:?} {:?}", result.issues);
    let point = |id| points.iter().find(|p| p["source_id"] == id).unwrap();
    assert!(point(61)["at"][0].as_str().unwrap().contains("cos(Input_pitch)"));
    assert!(point(61)["at"][1].as_str().unwrap().contains("sin(Input_pitch)"));
    assert!(point(62)["at"][0].as_str().unwrap().contains("Input_inset"));
    let usage = &result.features["parameters"]["usage"];
    assert_eq!(usage["plan"], json!(["Input_span"]));
    assert_eq!(usage["model"], json!([]));
    assert_eq!(usage["snaps"], json!(["Input_inset", "Input_pitch"]));
    assert_eq!(usage["unlinked"], 1);
}

#[test]
fn plan_points_projection_proves_the_counter_under_the_guard_and_merges_exclusive_ids() {
    let result = projected_points(
        "counter=40\nif mode=1 then\nhotspot2 span/2,0,counter\ncounter=counter+2\nendif\n\
        if mode=2 then\nhotspot2 span*cos(pitch)/2,0,counter\ncounter=counter+1\nhotspot2 span*cos(pitch),inset,counter\nendif",
    );
    let def = result.definition.unwrap();
    let points = def["plan_points"].as_array().unwrap();
    assert_eq!(points.len(), 2, "{points:?} {:?}", result.issues);
    assert_eq!(points[0]["source_id"], 40);
    assert_eq!(points[1]["source_id"], 41);
    let x = points[0]["at"][0].as_str().unwrap();
    assert!(x.starts_with("if(") && x.contains("cos(Input_pitch)"), "{x}");
    assert!(points[0]["visible"].as_str().unwrap().starts_with("or("));
    assert!(points[1]["visible"].as_str().unwrap().contains("Input_mode"));
    assert_eq!(result.features["parameters"]["usage"]["snaps"], json!(["Input_inset", "Input_mode", "Input_pitch"]));
}

#[test]
fn plan_points_projection_rejects_opaque_id_unsafe_math_and_conflicts_without_consuming_the_buffer() {
    let plain = run_in("GSYM", "2DSC", "put 2\nhotspot2 0,0,7\nline2 0,0,a,get(1)").unwrap();
    let script = "put 2\nhotspot2 0,0,7\nhotspot2 a*cos(60),0,7\nhotspot2 sin(get(1)),0,8\n\
        hotspot2 sin(unknown),0,9\nhotspot2 tan(a),0,10\nhotspot2 1/cos(a),0,11\n\
        hotspot2 a*sin(45),0,12,a,2\nhotspot2 a*cos(45),0,flag\nline2 0,0,a,get(1)";
    let drawn = run_in("GSYM", "2DSC", script).unwrap();
    assert_eq!(drawn.symbols, plain.symbols);
    assert_eq!(drawn.points, plain.points);
    assert_eq!(drawn.locals, plain.locals);
    assert_eq!(drawn.needs, plain.needs);
    assert!(drawn.issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
}

#[test]
fn plan_points_projection_reuses_a_checked_local_only_for_the_same_kind_and_shallower_paths() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Input_axis", "yesno", json!(false)).unwrap();
    b.input("Input_length", "length", json!(500.)).unwrap();
    let axis = b.shared.named("Input_axis".to_owned(), 0).unwrap();
    let length = b.shared.named("Input_length".to_owned(), 0).unwrap();
    let mut repeated = axis.clone();
    for _ in 0..10 {
        repeated = b.shared.named(format!("and({repeated},{repeated})"), 0).unwrap();
    }
    // Both positions of a conditional use the same local at the same
    // depth, but a yes/no test cannot be reused as a position.
    let invalid = format!("if({axis},{axis},0)");
    // A shallow first use does not certify the local below the depth cap.
    let deeper = format!("({length})+({}{length}{})", "abs(".repeat(31), ")".repeat(31));
    b.projected_points = vec![
        json!({"at":["5","0"],"visible":repeated,"source_id":16}),
        json!({"at":[invalid,"0"],"source_id":17}),
        json!({"at":[deeper,"0"],"source_id":18}),
    ];
    let mut issues = Vec::new();
    b.keep_plan_points(&mut issues);
    assert_eq!(b.data["plan_points"], json!([{"at":["5","0"],"visible":repeated,"source_id":16}]));
    assert!(issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
}

#[test]
fn plan_points_projection_prunes_an_impossible_transform_but_keeps_ambiguous_branches_out() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Input_pitch", "angle", json!(20.)).unwrap();
    let mut path = "1".to_owned();
    for i in 0..8 {
        let name = format!("Input_turn{i}");
        b.input(&name, "yesno", json!(false)).unwrap();
        path = b.shared.named(format!("and({name},{path})"), 0).unwrap();
    }
    let active = "or(and((Input_pitch)>(0),(Input_pitch)<(45)),and((Input_pitch)<(0),(Input_pitch)>(-45)))";
    let end = "or((Input_pitch)=(45),(Input_pitch)=(-45))";
    let point = |id, guard: &str, x: &str| json!({"at":[x,"0"],"visible":guard,"source_id":id});
    let distinct = format!("and({active},not({end}))");
    let first = b.shared.named(format!("and({distinct},or(and({end},{path}),not({end})))"), 0).unwrap();
    for (id, interval) in [(12, distinct.as_str()), (13, "(Input_pitch)>(0)"), (14, active)] {
        let a = b.shared.named(format!("and({interval},or(and({end},{path}),not({end})))"), 0).unwrap();
        let c = b.shared.named(format!("and({interval},and({end},{path}))"), 0).unwrap();
        b.plan_points.push(point(id, &a, "2"));
        b.plan_points.push(point(id, &c, "8"));
    }
    let mut issues = Vec::new();
    b.keep_plan_points(&mut issues);
    // At 45 degrees both uses of 13 can be active. Native equality also
    // overlaps a strict "< 45" just below 45. Only 12 rules it out.
    assert_eq!(b.data["plan_points"], json!([point(12, &first, "2")]));
    assert!(issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
}

#[test]
fn plan_points_projection_keeps_nearby_angles_ambiguous_for_positions_and_counter_values() {
    let mut b = Builder::new();
    b.input("Input_pitch", "angle", json!(44.99999999)).unwrap();
    let end = "(Input_pitch)=(45)";
    let near = "(Input_pitch)=(44.99999999)";
    let inside = "(Input_pitch)<(45)";
    b.projected_points = vec![
        json!({"at":["5","0"],"visible":end,"source_id":16}),
        json!({"at":["8","0"],"visible":near,"source_id":16}),
        json!({"at":["5","0"],"visible":end,"source_id":17}),
        json!({"at":["8","0"],"visible":inside,"source_id":17}),
        json!({"at":["5","0"],"visible":inside,"source_id":format!("if({end},18,19)")}),
        json!({"at":["8","0"],"visible":format!("and({inside},{end})"),"source_id":20}),
    ];
    let mut issues = Vec::new();
    b.keep_plan_points(&mut issues);
    assert_eq!(b.data["plan_points"], json!([{"at":["8","0"],"visible":format!("and({inside},{end})"),"source_id":20}]));
    assert!(issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
}

#[test]
fn plan_points_projection_preserves_prior_slots_including_unnumbered_points() {
    let mut b = Builder::new();
    b.input("Input_pitch", "angle", json!(30.)).unwrap();
    let boundary = json!({"at":["1","0"],"visible":"and((Input_pitch)<(45),(Input_pitch)=(45))","source_id":33});
    let anonymous = json!({"at":["2","0"]});
    let ordinary = json!({"at":["3","0"],"source_id":34});
    b.plan_points = vec![boundary.clone(), anonymous.clone(), ordinary.clone()];
    b.keep_plan_points(&mut Vec::new());
    assert_eq!(b.data["plan_points"], json!([anonymous, ordinary, boundary]));
}

#[test]
fn plan_points_switches_keep_access_rules_but_are_not_drawing_inputs() {
    let entry = Entry {
        path: "Panel.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("span", "length", 800.).unwrap();
    scripts.scalar("extra", "yesno", 0.).unwrap();
    scripts.scalar("fixed", "yesno", 1.).unwrap();
    scripts.by_role.insert("VLSC".into(), "hideparameter 'extra'\nif fixed then lock 'extra'".into());
    scripts.by_role.insert("UISC".into(), "ui_page 1,0,'Plan'\nui_infield 'extra',0,0,90,16".into());
    scripts.by_role.insert(
        "2DSC".into(),
        "line2 0,0,span,0\nhotspot2 0,0,1\nid=2\n\
        if extra=1 then hotspot2 span,0,id : id=id+1\nif extra then hotspot2 0,0.2,3"
            .into(),
    );
    let result = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    let def = result.definition.unwrap();
    assert_eq!(def["symbols"].as_array().unwrap().len(), 1);
    let points = def["plan_points"].as_array().unwrap();
    assert_eq!(points.len(), 3, "{points:?} {:?}", result.issues);
    assert!(points[0]["visible"].is_null());
    assert_eq!(points[1]["source_id"], 2);
    assert_eq!(points[1]["at"], def["symbols"][0]["line"][1]);
    assert_eq!(points[2]["visible"], "Input_extra");
    let usage = &result.features["parameters"]["usage"];
    assert_eq!(usage["plan"], json!(["Input_span"]));
    assert_eq!(usage["model"], json!([]));
    assert_eq!(usage["snaps"], json!(["Input_extra"]));
    assert_eq!(usage["settings"], json!(["Input_fixed"]));
    assert_eq!(usage["unlinked"], 0);
    let extra = &def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_extra").unwrap()["input"];
    assert_eq!(extra["hidden"], "1");
    assert_eq!(extra["locked"], "Input_fixed");
    assert_eq!(extra["controls"][0]["page"], 1);
}

#[test]
fn plan_points_merge_the_same_id_only_on_exclusive_paths() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Input_extra", "yesno", json!(false)).unwrap();
    b.input("Input_left", "yesno", json!(true)).unwrap();
    b.input("Input_right", "yesno", json!(false)).unwrap();
    let first = b.shared.named("and(Input_extra,or(Input_left,Input_right))".to_owned(), 0).unwrap();
    let other = "and(Input_extra,and(not(Input_left),not(Input_right)))";
    let p = |test: &str, id, x| json!({"source_id":id,"at":[x,"0"],"visible":test});
    b.plan_points = vec![p(&first, 7, "5"), p(other, 7, "10"), p("Input_left", 8, "2"), p("Input_right", 8, "5")];
    let mut issues = Vec::new();
    b.keep_plan_points(&mut issues);
    assert_eq!(
        b.data["plan_points"],
        json!([{"source_id":7,"at":[format!("if({first},5,10)"),"0"],"visible":format!("or({first},{other})")}])
    );
    assert!(issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
}

#[test]
fn plan_points_switches_never_displace_ordinary_points_or_add_unproved_expressions() {
    for (test, id, coordinate, limit) in [
        ("Input_extra", 7, "0", 2),
        ("Input_extra", 8, "0", 1),
        ("Input_extra", 8, "Input_extra/2", 2),
        ("not(1/Input_extra)", 8, "0", 2),
        ("Input_absent", 8, "0", 2),
    ] {
        let mut b = Builder::new();
        b.input("Input_extra", "yesno", json!(false)).unwrap();
        b.input("Width", "length", json!(1000)).unwrap();
        b.input_limit = limit;
        b.plan_points = vec![json!({"at":[coordinate,"0"],"source_id":id,"visible":test}), json!({"at":["5","0"],"source_id":7})];
        let mut issues = Vec::new();
        b.keep_plan_points(&mut issues);
        assert_eq!(b.data["plan_points"], json!([{"at":["5","0"],"source_id":7}]));
        assert!(issues.iter().any(|issue| issue == "hotspot2 requires mapping"));
    }
}

#[test]
fn plan_points_exclude_unresolved_conditional_duplicate_and_editing_handles() {
    for code in [
        "hotspot2 0,0,5\nhotspot2 1,0,5",
        "hotspot2 0,0,1,a,1+128",
        "hotspot2 0,1,1,a,3",
        "hotspot2 unknown,0,3",
        "hotspot2 unknown+1,0,3",
        "hotspot2 0/a,0,3",
        "hotspot2 1/0,0,3",
        "hotspot2 1=1,0,3",
        "hotspot2 1,0,1.5+2",
        "hotspot2 0,0,3\nhotspot2 (1+1)/2,0,1+2",
        "hotspot2 1+get(1),0,3",
        "hotspot2 0,0,flag",
        "hotspot2 a,0,1",
        "if flag then\nhotspot2 0,0,1\nendif",
    ] {
        let drawn = run_in("GSYM", "2DSC", &format!("{code}\nline2 0,0,1,0")).unwrap();
        assert_eq!(drawn.symbols.len(), 1, "{code}");
        assert!(drawn.points.is_empty(), "{code}");
        assert!(drawn.issues.iter().any(|issue| issue.contains("hotspot2")), "{code}");
    }
}

#[test]
fn branch_search_records_failed_attempts_separately_from_installed_controls() {
    let entry = Entry {
        path: "Empty.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Default::default() }),
        ..Default::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("rows", "integer", 2.).unwrap();
    scripts.by_role.insert("3DSC".into(), "for i=1 to rows\nput i\nnext i".into());
    let result = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    assert!(result.definition.is_none());
    let fields = &result.features["parameters"];
    assert!(fields.get("selection").is_none());
    assert_eq!(fields["failed_selection"]["requested"], 1, "{:?}", result.issues);
    assert_eq!(fields["failed_selection"]["requests"][0]["role"], "3DSC");
}

#[test]
fn branch_search_reports_the_request_in_the_callers_role_even_when_the_final_script_finishes() {
    let entry = Entry {
        path: "Slats.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Default::default() }),
        ..Default::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("rows", "integer", 2.).unwrap();
    scripts.scalar("span", "length", 800.).unwrap();
    scripts.by_role.insert("1DSC".into(), "area=1\nfor i=1 to rows\narea=area+i\nput i\nnext i".into());
    scripts.by_role.insert("3DSC".into(), "block span,area,1".into());
    scripts.by_role.insert("2DSC".into(), "line2 0,0,span,area".into());
    let result = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    let selection = &result.features["parameters"]["selection"];
    assert_eq!(selection["held"], 1, "{:?} {:?}", result.features, result.issues);
    assert_eq!(selection["requested"], 1);
    assert_eq!(selection["pending"], 0);
    let first = &selection["requests"][0];
    assert_eq!(first["role"], "3DSC");
    assert_eq!(first["section"], "1DSC");
    assert_eq!(first["line"], 2);
    assert_eq!(first["operation"], "for");
    assert_eq!(first["inputs"], json!(["Input_rows"]));
    assert!(!selection.to_string().contains("area"));
    for (view, key) in [("model", "forms"), ("plan", "symbols")] {
        assert!(result.features[view]["interrupted"].is_null());
        assert_eq!(result.features[view][key], 1);
        assert_eq!(result.features["parameters"]["usage"][view], json!(["Input_span"]));
    }
}

#[test]
fn branch_search_only_skips_a_plan_for_an_already_rejected_replacement() {
    let entry =
        Entry { path: "Example.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Default::default() }), ..Default::default() };
    let run = |model: &str, require_both| {
        let mut b = Builder::new();
        b.require_both = require_both;
        let mut src = source::Scripts::default();
        src.by_role.insert("3DSC".into(), model.into());
        src.by_role.insert("2DSC".into(), "line2 0,0,1,1".into());
        let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &src, &mut b, &mut Vec::new(), false).unwrap();
        (attempt.stopped, !b.is_empty("symbols"))
    };
    assert_eq!(run("block 1,1,1\nunknown_command", false), ([true, false], true));
    assert_eq!(run("block 1,1,1\nunknown_command", true), ([true, true], false));
    assert_eq!(run("unknown_command", true), ([true, false], true));
    assert_eq!(run("block 1,1,1", true), ([false, false], true));
}

fn model(script: &str) -> Vec<Value> {
    run_in("GSYM", "3DSC", script).unwrap_or_else(|why| panic!("{why}: {script}")).forms
}

fn plan(script: &str) -> Vec<Value> {
    run_in("GSYM", "2DSC", script).unwrap_or_else(|why| panic!("{why}: {script}")).symbols
}

#[test]
fn plan_order_drawindex_keeps_its_value_and_consumes_the_buffer_once() {
    let source = "line2 0,-1,a,-1\ndrawindex 1\nline2 0,0,a,0\n\
                  drawindex 19\nline2 0,1,a,1\nline2 0,2,a,2\n\
                  drawindex 32\nline2 0,3,a,3\n\
                  put 41,50\ndrawindex get(1)\nline2 0,4,a,4\n\
                  drawindex get(1)\nline2 0,5,a,5";
    let out = run_in("GSYM", "2DSC", source).unwrap();
    assert!(out.issues.iter().all(|i| !i.contains("drawindex")), "{:?}", out.issues);
    assert!(out.needs.is_empty(), "{:?}", out.needs);
    assert!(out.symbols[0].get("order").is_none());
    let order: Vec<_> = out.symbols[1..].iter().map(|m| m["order"].as_f64().unwrap()).collect();
    assert_eq!(order, [1., 19., 19., 32., 41., 50.]);
}

#[test]
fn plan_order_may_change_with_the_instance_without_fixing_the_switch() {
    for (setup, previous) in [("", "0"), ("drawindex 10\n", "10")] {
        let out = run_in("GSYM", "2DSC", &format!("{setup}if flag then drawindex 40\nline2 0,0,a,0")).unwrap();
        assert!(out.needs.is_empty(), "{:?}", out.needs);
        assert_eq!(out.symbols.len(), 1);
        assert_eq!(out.symbols[0]["order"], format!("if(Flag,40,{previous})"));
    }
    let marks = plan("drawindex 30\ndrawindex 10*a\nline2 0,0,1,1");
    let value = marks[0]["order"].as_str().expect("a formula of the width");
    assert!(value.contains("Width") && value.ends_with(",30)"), "{value}");
}

#[test]
fn plan_order_marks_polygons_captions_masks_and_arcs() {
    let marks = plan(
        "drawindex 30\nfill 64\npoly2 4,7, 0,0, 2,0, 2,1, 0,1\n\
         drawindex 10\ntext2 0,0,\"Door\"\n\
         drawindex 20\nfill 65\npoly2 4,2, 0,0, 2,0, 2,1, 0,1\n\
         drawindex 40\narc2 0,0,1,0,90",
    );
    for (key, order) in [("fill", 30.), ("line", 30.), ("text", 10.), ("mask", 20.), ("arc", 40.)] {
        let mark = marks.iter().find(|m| !m[key].is_null()).unwrap_or_else(|| panic!("{key}: {marks:?}"));
        assert_eq!(mark["order"].as_f64(), Some(order), "{mark}");
    }
}

#[test]
fn plan_order_chain_lines_cannot_cross_a_change_of_order() {
    // Compaction starts above 64 marks. Only the first two segments share an endpoint.
    let mut source = String::from("drawindex 20\nline2 0,0,1,0\ndrawindex 40\nline2 1,0,1,1");
    for x in 2..67 {
        source.push_str(&format!("\nline2 {x},0,{x},1"));
    }
    let marks = plan(&source);
    assert_eq!(marks.len(), 67);
    assert_eq!(marks[0]["order"].as_f64(), Some(20.));
    assert_eq!(marks[1]["order"].as_f64(), Some(40.));
    assert_eq!(marks[0]["line"].as_array().unwrap().len(), 2);
}

#[test]
fn plan_order_invalid_drawindex_leaves_the_previous_setting_and_a_diagnostic() {
    for value in ["0", "-1", "51", "\"bad\""] {
        let source = format!("drawindex 20\nline2 0,0,1,0\ndrawindex {value}\nline2 0,1,1,1");
        let out = run_in("GSYM", "2DSC", &source).unwrap();
        assert_eq!(out.symbols.len(), 2);
        assert!(out.issues.iter().any(|i| i.contains("drawindex")), "{value}: {:?}", out.issues);
        assert!(out.symbols.iter().all(|s| s["order"].as_f64() == Some(20.)), "{value}: {:?}", out.symbols);
    }
}

fn stop(script: &str) -> String {
    run_in("GSYM", "3DSC", script).err().unwrap_or_default()
}

const CHANNEL: &str = r#"
h = initaddonscope("PolyOperations", "", "")
preparefunction h, "CreateContainer", "in", ""
preparefunction h, "CreateContainer", "out", ""
preparefunction h, "SetSourceContainer", "in", ""
preparefunction h, "SetDestinationContainer", "out", ""
dim names[], result[], vertices[], ends[], labels[]
"#;

fn store_ring(id: &str, points: &str, tags: &str, n: usize, last: usize) -> String {
    format!(
        r#"
dim {id}p[][3], {id}m[], {id}e[]
put {points}
for k = 1 to {n}
    {id}p[k][1] = get(1)
    {id}p[k][2] = get(1)
    {id}p[k][3] = 0
next k
put {tags}
for k = 1 to {n}
    {id}m[k] = get(1)
next k
{id}e[1] = {last}
preparefunction h, "Store", "{id}", {n}, 1, {id}p, {id}e, 0, {id}m
"#
    )
}

#[test]
fn polygon_scope_grid_replays_both_sides_of_a_stepped_intersection_and_their_exact_ties() {
    use openarchistudio_oas::formula::eval;
    let build = |consume: &str, initial: f64| -> Result<Builder> {
        let moving = store_ring("opening", "lo,-2, hi,-2, hi,3, lo,3", "7,7,7,7", 4, 5);
        let fixed = store_ring("step", "0,0, 2,0, 2,1, 1,1, 1,2, 0,2", "3,3,3,3,3,3", 6, 7);
        let script = format!(
            r#"{CHANNEL}{moving}{fixed}
n = callfunction(h, "step / opening", "", result)
nv = callfunction(h, "GetVertices", result[1], vertices)
ne = callfunction(h, "GetInhEdgeInfos", result[1], labels)
{consume}
closeaddonscope h"#
        );
        let entry =
            Entry { path: "Panel.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
        let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
        let mut b = Builder::new();
        b.shared.on = true;
        b.size_trial = true;
        b.input("Width", "length", json!(initial))?;
        let edge = "max((Width / 1000),0.2)";
        b.vars.insert("hi".into(), edge.into());
        b.vars.insert("lo".into(), format!("(0)-({edge})"));
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("2DSC".into(), script);
        let mut ctx = Context::for_part(&catalog, &loaded, &mut issues, &entry, &scripts, &b);
        ctx.projection = Projection::Never;
        let inputs = b.vars.clone();
        ctx.cases(&mut b, &entry, &scripts, "2DSC", &inputs, 0)?;
        Ok(b)
    };
    let b = build("line2 vertices[1],vertices[2],vertices[4],vertices[5]", 600.).unwrap();
    assert!(b.plan_valid_if.is_empty());
    assert!(b.ordered_plan);
    assert!(b.needs.borrow().is_empty());
    for width in [600_f64, 1000., 1200., 2000., 2500.] {
        let mut values = BTreeMap::from([("Width".to_owned(), width)]);
        let read =
            |key: &str, values: &BTreeMap<String, f64>| eval(key, &mut |name| values.get(name).copied().ok_or_else(String::new)).unwrap();
        for (name, expression) in b.shared.list.borrow().iter() {
            values.insert(name.clone(), read(expression, &values));
        }
        let visible: Vec<_> = b.data["symbols"]
            .as_array()
            .unwrap()
            .iter()
            .filter(|mark| mark["visible"].as_str().is_none_or(|key| read(key, &values) != 0.))
            .collect();
        assert_eq!(visible.len(), 1);
        assert!((read(visible[0]["line"][1][0].as_str().unwrap(), &values) - width.min(2000.)).abs() < 1e-8);
    }
    // Either tag could own the common edge. A plan that depends on
    // this distinction cannot be accepted by picking one of them.
    let guarded = build("line2 0,0,labels[2],0", 600.).unwrap();
    for x in [600., 1999.999999, 2000., 2000.000001] {
        let valid = eval(&guarded.plan_valid_if["Width"], &mut |name| (name == "Width").then_some(x).ok_or_else(String::new)).unwrap();
        assert_eq!(valid != 0., x != 2000.);
    }
    assert!(build("line2 0,0,labels[2],0", 2000.).is_err());
}

#[test]
fn polygon_scope_offsets_then_clips_a_reveal_and_inherits_each_edge() {
    let hole = store_ring("opening", "1,1, 1,3, 3,3, 3,1", "1,-1,4,-1", 4, 5);
    let wall = store_ring("wall", "-1,0, 5,0, 5,4, 2,4, 2,2, -1,2", "10,20,30,40,50,60", 6, 7);
    let script = format!(
        r#"{CHANNEL}{hole}
n = callfunction(h, "GetSourcePolygons", "", names)
preparefunction h, "OffsetParams", "", 1, 2
n = callfunction(h, "OffsetEdge", names[1], result)
n = callfunction(h, "GetInhEdgeInfos", result[1], labels)
for j = 1 to n
    if labels[j] = -1 then topEdge = j
next j
preparefunction h, "DeleteContainer", "in", ""
preparefunction h, "SetSourceContainer", "out", ""
preparefunction h, "CreateContainer", "wide", ""
preparefunction h, "SetDestinationContainer", "wide", ""
preparefunction h, "OffsetParams", "", topEdge, 2
n = callfunction(h, "OffsetEdge", result[1], names)
preparefunction h, "SetSourceContainer", "wide", ""
preparefunction h, "CreateContainer", "cut", ""
preparefunction h, "SetDestinationContainer", "cut", ""
{wall}
n = callfunction(h, "wall / " + names[1], "", result)
n = callfunction(h, "GetDestinationPolygons", "", names)
nv = callfunction(h, "GETVERTICES", names[1], vertices)
ne = callfunction(h, "GetContourEnds", names[1], ends)
nm = callfunction(h, "GetInhEdgeInfos", names[1], labels)
closeaddonscope h
if n=1 & nv=18 & ne=1 & ends[1]=7 & nm=6 & vardim1(vertices)=18 then
    for i = 1 to nm
        line2 vertices[3*i-2], vertices[3*i-1], labels[i], -1
    next i
endif"#
    );
    let marks = plan(&script);
    let expected = [(1, 0, 10), (3, 0, 4), (3, 4, 30), (2, 4, 40), (2, 2, 50), (1, 2, 1)];
    assert_eq!(marks.len(), expected.len());
    for (mark, (x, y, label)) in marks.iter().zip(expected) {
        let value = |v: i32| (v * 1000).to_string();
        assert_eq!(mark["line"], json!([[value(x), value(y)], [value(label), "-1000"]]));
    }
}

#[test]
fn polygon_scope_uses_written_rows_and_columns_and_disposes_only_the_named_polygon() {
    let ring = store_ring("item", "0,0, 3,0, 3,1, 0,1", "5,6,7,8", 4, 5).replace("[][3]", "[][]");
    let script = format!(
        r#"{CHANNEL}{ring}
preparefunction h, "OffsetParams", "", 2, 1
n = callfunction(h, "OffsetEdge", "item", result)
k = callfunction(h, "GetVertices", result[1], vertices)
preparefunction h, "Dispose", result[1], "out"
m = callfunction(h, "GetDestinationPolygons", "", result)
p = callfunction(h, "GetSourcePolygons", "", names)
closeaddonscope h"#
    );
    assert_eq!(size(&script, "k+vertices[4]+m+p"), 17_000.);
    let wrong = script.replace("result[1], \"out\"", "result[1], \"in\"");
    assert!(stop(&wrong).contains("unknown polygon"));
    // The total number of cells is still 12. A flat length check is insufficient.
    let transposed = ring.replace("itemp[k][1]", "itemp[1][k]").replace("itemp[k][2]", "itemp[2][k]").replace("itemp[k][3]", "itemp[3][k]");
    assert!(stop(&format!("{CHANNEL}{transposed}")).contains("unexpected polygon array dimensions"));
}

#[test]
fn polygon_scope_preserves_explicit_closure_and_replaces_empty_results() {
    let main = store_ring("one", "0,0, 4,0, 4,2, 0,2, 0,0", "7,8,9,10,0", 5, 5);
    let touching = store_ring("two", "4,0, 5,0, 5,1, 4,1, 4,0", "2,3,4,5,0", 5, 5);
    let setup = format!(
        r#"{CHANNEL}{main}{touching}
preparefunction h, "OffsetParams", "", 2, 1
n = callfunction(h, "OffsetEdge", "one", result)
k = callfunction(h, "GetVertices", result[1], vertices)
m = callfunction(h, "one / two", "", result)
closeaddonscope h"#
    );
    assert_eq!(size(&setup, "k+vertices[4]+vertices[13]+vertices[14]+m+vardim1(result)"), 20_000.);
}

#[test]
fn polygon_scope_subtracts_across_a_border_and_can_empty_the_container() {
    let top = store_ring("top", "0,0, 4,0, 4,2, 0,2", "1,2,3,4", 4, 5);
    let notch = store_ring("slot", "1,0, 3,0, 3,1, 1,1", "5,6,7,8", 4, 5);
    let script = format!(
        r#"{CHANNEL}{top}{notch}
n = callfunction(h, "top - slot", "", result)
k = callfunction(h, "GetVertices", result[1], vertices)
m = callfunction(h, "GetInhEdgeInfos", result[1], labels)
preparefunction h, "EmptyContainer", "out", ""
p = callfunction(h, "GetDestinationPolygons", "", result)
q = callfunction(h, "slot - slot", "", names)
closeaddonscope h"#
    );
    assert_eq!(size(&script, "n+k+m+p+q"), 33_000.);
    assert_eq!(size(&script, "labels[2]*100+labels[3]*10+labels[4]"), 876_000.);
    let skew = script.replace("4,2, 0,2", "4,2, cos(-89.999),2");
    assert!(stop(&skew).contains("orthogonal polygon"));
}

#[test]
fn polygon_scope_retrieves_an_opening_without_cutting_or_filling_it() {
    let script = format!(
        r#"{CHANNEL}
dim path[][], finish[], tags[]
put 0,0, 5,0, 5,4, 0,4, 0,0, 1,1, 4,1, 4,3, 1,3, 1,1
for i = 1 to 10
    path[i][1] = get(1)
    path[i][2] = get(1)
    path[i][3] = 0
    tags[i] = i
next i
finish[1] = 5
finish[2] = 10
preparefunction h, "Store", "frame", 10, 2, path, finish, 0, tags
preparefunction h, "SetDestinationContainer", "in", ""
n = callfunction(h, "GetVertices", "frame", vertices)
c = callfunction(h, "GetContourEnds", "frame", ends)
m = callfunction(h, "GetInhEdgeInfos", "frame", labels)
closeaddonscope h"#
    );
    assert_eq!(size(&script, "n+c+m+ends[2]+ends[3]"), 49_000.);
    assert_eq!(size(&script, "vertices[17]*10+labels[5]"), 39_000.);
    let touching = script.replace("1,1", "0,1").replace("1,3", "0,3");
    assert!(stop(&touching).contains("hole touches"));
    let invalid = script.replace("finish[2] = 10", "finish[2] = 9");
    assert!(stop(&invalid).contains("invalid polygon contour ends"));
    let resize = script.replace(
        "closeaddonscope h",
        "preparefunction h, \"OffsetParams\", \"\", 1, 0.1\nn = callfunction(h, \"ResizeContour\", \"frame\", result)",
    );
    assert!(stop(&resize).contains("polygon with holes"));
}

#[test]
fn polygon_scope_open_array_checks_the_contour_table_on_the_active_path() {
    let ring = store_ring("item", "0,0, 4,0, 4,3, 0,3", "7,8,9,10", 4, 5);
    let (data, store) = ring.split_once("preparefunction").unwrap();
    let data = data.replace("iteme[1] = 5", "if flag then iteme[1] = 5");
    let script = format!(
        r#"{data}
if flag then
{CHANNEL}
preparefunction{store}
preparefunction h, "OffsetParams", "", 1, -1
n = callfunction(h, "ResizeContour", "item", result)
k = callfunction(h, "GetVertices", result[1], vertices)
closeaddonscope h
line2 vertices[1],vertices[2],vertices[7],vertices[8]
endif"#
    );
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.symbols, plan("if flag then line2 1,1,3,2"));
    let missing = script.replace("if flag then iteme", "if not(flag) then iteme");
    assert!(stop(&missing).contains("unexpected polygon array dimensions"));
}

#[test]
fn polygon_scope_coordinate_paths_keep_the_buffer_and_place_a_shared_resize_twice() {
    let panel = store_ring("panel", "0,0, 6,0, 6,4, 0,4", "1,2,3,4", 4, 5);
    let script = format!(
        r#"if flag then add2 7,0
{CHANNEL}{panel}
put 26,27
preparefunction h, "OffsetParams", "", 1, -1
n = callfunction(h, "ResizeContour", "panel", result)
k = callfunction(h, "GetVertices", result[1], vertices)
closeaddonscope h
line2 vertices[1], vertices[2], vertices[7], vertices[8]
del top
line2 0,0,get(2)"#
    );
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.symbols.len(), 3);
    assert_eq!(drawn.symbols, plan("if flag then add2 7,0\nline2 1,1,5,3\ndel top\nline2 0,0,26,27"));
}

#[test]
fn polygon_scope_resize_contour_retains_each_side_and_both_closing_conventions() {
    // Store turns the clockwise ring round, retaining its starting corner.
    let ring = store_ring("item", "1,2, 1,8, 9,8, 9,2, 1,2", "11,12,13,14,15", 5, 5);
    for (distance, x, y, u, v) in [(-1, 2, 3, 8, 7), (0, 1, 2, 9, 8), (2, -1, 0, 11, 10)] {
        let script = format!(
            r#"{CHANNEL}{ring}
preparefunction h, "OffsetParams", "", 1, {distance}
n = callfunction(h, "ResizeContour", "item", result)
k = callfunction(h, "GetVertices", result[1], vertices)
c = callfunction(h, "GetContourEnds", result[1], ends)
m = callfunction(h, "GetInhEdgeInfos", result[1], labels)
closeaddonscope h
if n=1 & k=15 & c=1 & ends[1]=5 & m=5 then
    for i = 1 to m
        line2 vertices[3*i-2], vertices[3*i-1], labels[i], -1
    next i
endif"#
        );
        let drawn = plan(&script);
        let expected = [(x, y, 14), (u, y, 13), (u, v, 12), (x, v, 11), (x, y, 15)];
        assert_eq!(drawn.len(), expected.len());
        for (mark, (x, y, label)) in drawn.iter().zip(expected) {
            let mm = |v: i32| (v * 1000).to_string();
            assert_eq!(mark["line"], json!([[mm(x), mm(y)], [mm(label), "-1000"]]));
        }
    }

    let open = store_ring("cover", "9,8, 1,8, 1,2, 9,2", "4,5,6,7", 4, 5);
    let setup = format!(
        r#"{CHANNEL}{open}
preparefunction h, "OffsetParams", "", 1, -1
n = callfunction(h, "resizecontour", "cover", result)
k = callfunction(h, "GetVertices", result[1], vertices)
m = callfunction(h, "GetInhEdgeInfos", result[1], labels)
closeaddonscope h"#
    );
    assert_eq!(size(&setup, "k+m+vertices[1]+vertices[2]+labels[1]"), 35_000.);
}

#[test]
fn polygon_scope_triangle_offset_preserves_tags_and_clears_the_collapsed_result() {
    let ring = store_ring("item", "0,0, 0,3, 4,0, 0,0", "11,12,13,14", 4, 4);
    let resize = |distance: &str| {
        format!(
            r#"{CHANNEL}{ring}
preparefunction h, "OffsetParams", "", 1, {distance}
n=callfunction(h,"ResizeContour","item",result)
m=callfunction(h,"GetDestinationPolygons","",names)"#
        )
    };
    for (distance, expected) in [("-0.5", [500, 2500, 2000]), ("0", [0, 4000, 3000]), ("1", [-1000, 7000, 5000])] {
        let script = format!(
            r#"{}
k=callfunction(h,"GetVertices",result[1],vertices)
c=callfunction(h,"GetContourEnds",names[1],ends)
t=callfunction(h,"GetInhEdgeInfos",names[1],labels)
closeaddonscope h
if n=1 & m=1 & k=12 & c=1 & ends[1]=4 & t=4 then
    for i=1 to t
        line2 vertices[3*i-2],vertices[3*i-1],labels[i],-1
    next i
endif"#,
            resize(distance)
        );
        let drawn = plan(&script);
        let [a, x, y] = expected;
        assert_eq!(drawn.len(), 4);
        for (mark, (u, v, id)) in drawn.iter().zip([(a, a, 13), (x, a, 12), (a, y, 11), (a, a, 14)]) {
            assert_eq!(mark["line"], json!([[u.to_string(), v.to_string()], [(id * 1000).to_string(), "-1000"]]));
        }
    }
    for d in ["-1", "-2"] {
        assert_eq!(size(&format!("{}\ncloseaddonscope h", resize(d)), "1+n+m"), 1000.);
    }
    let skew = resize("1").replace("0,0, 0,3, 4,0, 0,0", "0,0, 0,3, 0,2, 0,0");
    assert!(stop(&skew).contains("degenerate polygon triangle"));
    let edge = resize("1").replace("ResizeContour", "OffsetEdge");
    assert!(stop(&edge).contains("orthogonal polygon"));
}

#[test]
fn polygon_scope_triangle_two_result_counts_replay_the_same_live_offset() {
    let ring = store_ring("item", "0,0, 4,0, 0,3, 0,0", "1,2,3,4", 4, 4);
    let script = format!(
        r#"{CHANNEL}{ring}
preparefunction h,"OffsetParams","",1,-a
n=callfunction(h,"ResizeContour","item",result)
if n=1 then
    k=callfunction(h,"GetVertices",result[1],vertices)
    line2 vertices[1],vertices[2],vertices[4],vertices[5]
else
    line2 0,0,1,1
endif
closeaddonscope h"#
    );
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.symbols.len(), 2);
    let gates: Vec<_> = drawn.symbols.iter().map(|mark| mark["visible"].as_str().unwrap()).collect();
    assert!(gates.iter().all(|gate| gate.contains("Width")));
    assert_eq!(gates.iter().filter(|gate| gate.starts_with("not(")).count(), 1);
    assert!(drawn.symbols.iter().any(|mark| mark["line"].to_string().contains("Width")));
    let missing = script.replace("line2 0,0,1,1", "k=callfunction(h,\"GetVertices\",result[1],vertices)");
    assert!(run_in("GSYM", "2DSC", &missing).is_err());
}

#[test]
fn polygon_scope_resize_contour_requires_one_rectangle_and_strictly_positive_spans() {
    let rect = store_ring("item", "0,0, 4,0, 4,2, 0,2", "1,2,3,4", 4, 5);
    let resize = "n = callfunction(h, \"ResizeContour\", \"item\", result)";
    let attempt = |ring: &str, item: usize, delta: &str| {
        stop(&format!("{CHANNEL}{ring}preparefunction h, \"OffsetParams\", \"\", {item}, {delta}\n{resize}"))
    };
    assert!(stop(&format!("{CHANNEL}{rect}{resize}")).contains("missing polygon offset parameters"));
    for index in [0, 2] {
        assert!(attempt(&rect, index, "1").contains("contour index"));
    }
    for distance in ["-1", "-1.1", "-3", "-a"] {
        assert!(attempt(&rect, 1, distance).contains("topology"), "{distance}");
    }
    let elbow = store_ring("item", "0,0, 4,0, 4,1, 1,1, 1,2, 0,2", "1,2,3,4,5,6", 6, 7);
    assert!(attempt(&elbow, 1, "1").contains("rectangular"));
}

#[test]
fn polygon_scope_resize_contour_keeps_a_proven_variable_inset_live() {
    let rect = store_ring("item", "0,0, 4,0, 4,4, 0,4", "1,2,3,4", 4, 5);
    let script = format!(
        r#"if a < 2 then
{CHANNEL}{rect}
inset = -a
preparefunction h, "OffsetParams", "", 1, inset
inset = 0
n = callfunction(h, "ResizeContour", "item", result)
k = callfunction(h, "GetVertices", result[1], vertices)
closeaddonscope h
line2 vertices[1], vertices[2], vertices[7], vertices[8]
endif"#
    );
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.symbols.len(), 1);
    for (corner, point) in drawn.symbols[0]["line"].as_array().unwrap().iter().enumerate() {
        for coordinate in point.as_array().unwrap() {
            let mut formula = coordinate.as_str().unwrap().to_owned();
            for (name, value) in drawn.locals.iter().rev() {
                formula = formula.replace(name, &format!("({value})"));
            }
            for width in [500, 1250] {
                let expected = if corner == 0 { width } else { 4000 - width };
                // Use the arithmetic reader on the resulting coordinate;
                // the branch prover recognises only a subset of formulas.
                let mm = formula.replace("Width", &width.to_string());
                assert_eq!(size("", &format!("({mm}) / 1000")), f64::from(expected), "{formula}");
            }
        }
    }
}

#[test]
fn polygon_scope_resize_contour_keeps_the_source_dimension_and_rejects_an_unproven_span() {
    let rect = store_ring("item", "0,0, a,0, a,2, 0,2", "1,2,3,4", 4, 5);
    let operation = format!(
        r#"{CHANNEL}{rect}
preparefunction h, "OffsetParams", "", 1, -0.25
n = callfunction(h, "ResizeContour", "item", result)
k = callfunction(h, "GetVertices", result[1], vertices)
closeaddonscope h"#
    );
    assert!(stop(&operation).contains("polygon"));
    let script = format!("if a > 0.5 then\n{operation}\nline2 vertices[1], vertices[2], vertices[7], vertices[8]\nendif");
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let line = &drawn.symbols[0]["line"];
    assert_eq!(line[0], json!(["250", "250"]));
    assert!(line[1][0].as_str().unwrap().contains("Width"), "{line}");
    assert_eq!(line[1][1], "1750");
}

#[test]
fn polygon_scope_keeps_both_dimensions_of_a_stored_rectangle_live() {
    let table = store_ring("rail", "0,0, a,0, a,1+flag, 0,1+flag", "1,2,3,4", 4, 5).replace("[][3]", "[][]");
    let script = format!(
        r#"{CHANNEL}{table}
preparefunction h, "SetDestinationContainer", "in", ""
n = callfunction(h, "GetVertices", "rail", vertices)
m = callfunction(h, "GetInhEdgeInfos", "rail", labels)
line2 0,0,vertices[7],vertices[8]
closeaddonscope h"#
    );
    let line = &plan(&script)[0]["line"][1];
    assert!(line[0].as_str().unwrap().contains("Width") && line[1].as_str().unwrap().contains("Flag"), "{line}");
    let zero = script.replace("a,1+flag, 0,1+flag", "a,0, 0,0");
    assert!(stop(&zero).contains("polygon"));
    let skew = script.replace("a,1+flag, 0,1+flag", "a+1,1+flag, 0,1+flag");
    assert!(stop(&skew).contains("polygon"));
    let offset =
        format!("{CHANNEL}{table}preparefunction h, \"OffsetParams\", \"\", 2, 1\nn = callfunction(h, \"OffsetEdge\", \"rail\", result)");
    assert!(stop(&offset).contains("dynamic polygon vertex order"));
}

#[test]
fn polygon_scope_short_contours_keep_the_closing_test_and_following_line() {
    let script = "edge=0\nif flag then edge=-1\npoly2_b 4,2,1,19, 0,0,0, a,0,0, a,2,edge, 0,2,0\nline2 0,0,1,1";
    let marks = plan(script);
    assert_eq!(marks.len(), 3, "{marks:?}");
    assert_eq!(marks[0]["visible"], "Flag");
    assert_eq!(marks[1]["visible"], "not(Flag)");
    assert!(marks[2]["visible"].is_null());
    let sizes = marks[..2].iter().map(|m| m["fill"]["rings"][0].as_array().unwrap().len()).collect::<Vec<_>>();
    assert_eq!(sizes[0] + 1, sizes[1]);
    let early = plan(&script.replace("a,0,0, a,2,edge", "a,0,edge, a,2,0"));
    assert_eq!(early.len(), 2);
    assert_eq!(early[0]["visible"], "not(Flag)");
}

#[test]
fn polygon_scope_retains_conditional_edge_information_through_a_clip() {
    let a = store_ring("top", "0,0, 4,0, 4,2, 0,2", "1,2,3,4", 4, 5);
    let a = a.replace("tope[1] = 5", "if flag then topm[1] = 6\ntope[1] = 5");
    let b = store_ring("box", "1,-1, 3,-1, 3,3, 1,3", "7,8,9,10", 4, 5);
    let script = format!(
        r#"{CHANNEL}{a}{b}
n = callfunction(h, "top / box", "", result)
m = callfunction(h, "GetInhEdgeInfos", result[1], labels)
line2 0,0,labels[1],labels[2]
closeaddonscope h"#
    );
    let line = &plan(&script)[0]["line"][1];
    assert!(line[0].as_str().unwrap().contains("if(Flag,6,1)"), "{line}");
    assert_eq!(line[1], "8000");
    assert!(stop(&script.replace("topm[1] = 6", "topm[1] = 6.5")).contains("dynamic polygon edge information"));
}

#[test]
fn polygon_scope_is_bounded_and_never_opens_external_extensions() {
    assert!(stop("h=initaddonscope(\"NotPolyOperations\",\"\",\"\")").contains("unsupported function initaddonscope"));
    let box4 = store_ring("unit", "0,0, 1,0, 1,1, 0,1", "0,0,0,0", 4, 5);
    let prepare = format!("{CHANNEL}{box4}");
    let offset = "n = callfunction(h, \"OffsetEdge\", \"unit\", result)";
    assert!(stop(&format!("{prepare}closeaddonscope h\n{offset}")).contains("invalid polygon channel"));
    assert!(stop(&format!("{prepare}preparefunction h, \"OffsetParams\", \"\", 1, -2\n{offset}")).contains("topology"));
    assert!(stop(&format!("{prepare}n = callfunction(h, \"unit # unit\", \"\", result)")).contains("unsupported polygon operation"));
    let arc = box4.replace("unitp[k][3] = 0", "unitp[k][3] = 90");
    assert!(stop(&format!("{CHANNEL}{arc}")).contains("curved polygon edge"));
    let crossed = store_ring("looped", "0,0, 3,0, 3,2, 2,2, 2,-1, 0,-1", "1,2,3,4,5,6", 6, 7);
    assert!(stop(&format!("{CHANNEL}{crossed}")).contains("self-intersecting polygon"));
}

#[test]
fn polygon_scope_keeps_editable_coordinates_when_the_order_is_fixed() {
    let panel = store_ring("panel", "a,0, a+1,0, a+1,2, a,2", "7,8,9,10", 4, 5);
    let script = format!(
        r#"{CHANNEL}{panel}
preparefunction h, "OffsetParams", "", 2, 0.25
n = callfunction(h, "OffsetEdge", "panel", result)
k = callfunction(h, "GetVertices", result[1], vertices)
closeaddonscope h
line2 vertices[1],vertices[2],vertices[4],vertices[5]"#
    );
    let drawn = run_in("GSYM", "2DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.symbols.len(), 1);
    for point in drawn.symbols[0]["line"].as_array().unwrap() {
        assert!(point[0].as_str().is_some_and(|x| x.contains("Width")), "{point}");
    }
}

#[test]
fn polygon_scope_returns_disconnected_intersections_without_joining_across_a_gap() {
    let fork = store_ring("fork", "0,0, 5,0, 5,5, 4,5, 4,1, 2,1, 2,5, 0,5", "1,2,3,4,5,6,7,8", 8, 9);
    let strip = store_ring("strip", "-2,2, 7,2, 7,4, -2,4", "1,2,3,4", 4, 5);
    let setup = format!(
        r#"{CHANNEL}{fork}{strip}
n = callfunction(h, "fork / strip", "", result)
nv = callfunction(h, "GetVertices", result[1], vertices)
span = vertices[4] - vertices[1]
nv = callfunction(h, "GetVertices", result[2], vertices)
span = span + vertices[4] - vertices[1]
closeaddonscope h"#
    );
    assert_eq!(size(&setup, "10*n+span"), 23_000.);
}

#[test]
fn polygon_scope_edge_attributes_can_set_a_bit_without_an_explicit_value() {
    assert_eq!(size("", "bitset(1,2)"), 5000.);
    assert_eq!(size("", "bitset(7,2,0)"), 3000.);
    assert_eq!(size("", "bittest(bitset(0,4),4)"), 1000.);
    assert!(stop("mask = bittest(1,2,1)").contains("invalid bit operation"));
}

/// How wide the block is that a formula sizes, in millimetres.
fn size(setup: &str, formula: &str) -> f64 {
    let forms = model(&format!("{setup}\nblock {formula}, 1, 1"));
    let xs = forms[0]["profile"].as_array().unwrap().iter().map(|p| p[0].as_str().unwrap().parse::<f64>().unwrap());
    xs.fold(0., f64::max)
}

/// The faces of a body as fans, by the point each starts from. They cover a hollow face more than once, and cancel out.
fn faces_of(form: &Value) -> Vec<Vec<[P3; 3]>> {
    let points: Vec<P3> = serde_json::from_value(form["polyhedron"]["points"].clone()).unwrap();
    let faces: Vec<Vec<Vec<usize>>> = serde_json::from_value(form["polyhedron"]["faces"].clone()).unwrap();
    let fan = |ring: &Vec<usize>| (1..ring.len() - 1).map(|i| [ring[0], ring[i], ring[i + 1]].map(|i| points[i])).collect::<Vec<_>>();
    faces.iter().map(|face| face.iter().flat_map(fan).collect()).collect()
}

/// What a closed body holds, in cubic metres.
fn volume(form: &Value) -> f64 {
    assert!(form.get("allow_surface").is_none(), "an open surface");
    let dot = |a: P3, b: P3| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let cross = |a: P3, b: P3| [a[1] * b[2] - a[2] * b[1], a[2] * b[0] - a[0] * b[2], a[0] * b[1] - a[1] * b[0]];
    faces_of(form).iter().flatten().map(|[p, q, r]| dot(*p, cross(*q, *r))).sum::<f64>().abs() / 6e9
}

fn area(form: &Value) -> f64 {
    let part = |[p, q, r]: &[P3; 3]| -> P3 {
        let (u, v): (P3, P3) = (std::array::from_fn(|i| q[i] - p[i]), std::array::from_fn(|i| r[i] - p[i]));
        std::array::from_fn(|i| u[(i + 1) % 3] * v[(i + 2) % 3] - u[(i + 2) % 3] * v[(i + 1) % 3])
    };
    let whole = |face: Vec<[P3; 3]>| (0..3).map(|i| face.iter().map(|t| part(t)[i]).sum::<f64>().powi(2)).sum::<f64>().sqrt() / 2e6;
    faces_of(form).into_iter().map(whole).sum()
}

fn near(found: f64, expected: f64, share: f64) {
    assert!((found - expected).abs() <= expected.abs() * share + 1e-9, "{found} is not {expected}");
}

#[test]
fn component_inputs_explain_empty_views_without_creating_geometry() {
    for (role, test, source) in [
        ("3DSC", "vardim1(STAIR_RISER_GEOMETRY)", "stair_riser_geometry from stair"),
        ("3DSC", "vardim2(RAIL_POLYLINE_GEOMETRY)", "rail_polyline_geometry from railing"),
        ("2DSC", "STAIR2D_CURRSTORY_LOCATION", "stair2d_currstory_location from stair"),
        ("2DSC", "STAIR2D_LAYOUT_TYPES[2]", "stair2d_layout_types from stair"),
        ("3DSC", "GLOB_MVO_CWFRAME_DETLEVEL", "glob_mvo_cwframe_detlevel from model view options"),
    ] {
        let draw = if role == "2DSC" { "line2 0,0,1,1" } else { "block 1,1,1" };
        let empty = run_in("GSYM", role, &format!("if {test} = 0 then end\n{draw}")).unwrap();
        assert!(empty.forms.is_empty() && empty.symbols.is_empty());
        assert!(empty.issues.contains(&format!("component requested unavailable {source}")), "{:?}", empty.issues);
    }
}

#[test]
fn component_inputs_ignore_locals_declared_arrays_and_unread_branches() {
    for script in [
        "dim stair_riser_geometry[][]\nn=vardim1(stair_riser_geometry)",
        "rail_type=0\nif rail_type=0 then end",
        "n=vardim1(stair_riser_geometry_copy)",
        "n=vardim1(rail_type)",
        "dim stair2d_layout_types[5]\nn=stair2d_layout_types[2]",
        "if 0 then n=vardim1(rail_polyline_geometry)",
        "n=vardim1(stair_tread_geometry)\nblock 1,1,1",
    ] {
        let drawn = run_in("GSYM", "3DSC", script).unwrap();
        assert!(!drawn.issues.iter().any(|issue| issue.starts_with("component requested unavailable")), "{:?}", drawn.issues);
        assert_eq!(drawn.forms.len(), usize::from(script.ends_with("block 1,1,1")));
    }
}

#[test]
fn local_accumulators_start_at_zero_only_when_the_script_owns_them() {
    let loop_body = "for i = 1 to 3\nline2 0,0,i,offset\noffset = Offset + 2\nnext i";
    let initial = run_in("GSYM", "2DSC", loop_body).unwrap();
    let explicit = plan(&format!("offset=0\n{loop_body}"));
    assert_eq!(initial.symbols, explicit);
    assert!(!initial.issues.iter().any(|message| message.contains("offset")), "{:?}", initial.issues);
    let given = plan(&format!("offset=3\n{loop_body}"));
    assert_eq!(given[0]["line"][1][1], "3000");
    let other = run_in("GSYM", "2DSC", "line2 0,0,1,missing\nmissing2=missing2+1").unwrap();
    assert!(other.issues.iter().any(|message| message.contains("missing")));
    assert!(run_in("DSYM", "2DSC", "line2 0,0,1,wall_unknown\nwall_unknown=wall_unknown+1").is_err());
}

#[test]
fn conditional_row_origins_preserve_the_last_assignment_or_the_entry_value() {
    let row = "tag = 7
        for i = 1 to int(a*4)
            addy i*0.25
            block 1,1,1
            if flag then tag = i*3+1
            del 1
        next i
        addx tag
        block 1,1,1";
    let drawn = run_in("GSYM", "3DSC", row).unwrap();
    assert_eq!(drawn.forms.len(), 2);
    assert_eq!(drawn.forms[0]["repeat"][0][2], "250");
    let mut x = drawn.forms[1]["profile"][0][0].as_str().unwrap().to_owned();
    for (name, value) in drawn.locals.iter().rev() {
        x = x.replace(name, value);
    }
    assert!(x.contains("if(Flag,") && x.contains("rounddown(") && x.contains(",7)"), "{x}");
    assert!(!x.contains("Loop_"));
    for change in ["if i>1 then tag=i*3+1", "if flag then tag=tag+i", "if flag then tag=i*i", "if flag then tag=tag+1"] {
        let why = stop(&row.replace("if flag then tag = i*3+1", change));
        assert!(why.contains("dynamic loop bound"), "{change}: {why}");
    }
}

#[test]
fn conditional_row_origins_keep_incoming_paths_and_restore_them_after_a_shift() {
    let parent = "if flag then addx 0.4";
    let stem = "block 1,1,1";
    let row = "for i = 1 to int(a*4)
        if a > 1 then
            add 0,i*0.25,0.1
        else
            add 0,i*0.25,-0.2
        endif
        block 0.05,0.05,0.02
        del 1
    next i";
    let forms = model(&format!("{parent}\n{row}\n{stem}"));
    assert_eq!(forms.len(), 4);
    assert_eq!(&forms[2..], model(&format!("{parent}\n{stem}")));
    for item in &forms[..2] {
        assert_eq!(item["repeat"][0][2], "250");
        assert!(item["visible"].as_str().unwrap().contains("Flag"));
        let z = item["from"].as_str().unwrap();
        assert!(z.contains("if(") && z.contains("Width"), "{item}");
        assert!(!item.to_string().contains("Loop_"));
    }
}

#[test]
fn advancing_array_keeps_the_spacing_and_restores_the_parent_axes() {
    let script = "addx 0.3
        slots = int(a*4)
        if slots > 0 then
            addy -0.125
            for i = 1 to slots
                addy 0.25
                rotx 30
                addz -0.01
                block 1,0.2,0.02
                del 2
            next i
            del slots + 1
        endif
        block 2,1,1";
    let forms = model(script);
    assert_eq!(forms.len(), 2);
    let row = &forms[0]["repeat"][0];
    assert!(row[0].as_str().unwrap().contains("Width"));
    assert_eq!(&row.as_array().unwrap()[1..], &[json!("0"), json!("250"), json!("0")]);
    assert_eq!(forms[1], model("addx 0.3\nblock 2,1,1")[0]);
    assert!(!forms.iter().any(|f| f.to_string().contains("Loop_")));
}

#[test]
fn advancing_array_repeats_independent_rows_in_local_axes() {
    let grid = "rows = min(7, int(a*4))
        cols = min(5, int(a*2))
        gap = 0.02
        addx 0.25
        rotx 90
        for col = 1 to cols + 1
            for row = 1 to rows + 1
                block 0.1, 0.05, 0.004
                addy 0.05 + gap
            next row
            del rows + 1
            addx 0.1 + gap
        next col
        del cols + 2
        block 0.2,0.2,0.2";
    let forms = model(grid);
    assert_eq!(forms.len(), 2);
    let copies = forms[0]["repeat"].as_array().unwrap();
    assert_eq!(copies.len(), 2);
    for (row, step) in copies.iter().zip([[0., 0., 70.], [120., 0., 0.]]) {
        assert!(row[0].as_str().unwrap().contains("Width"));
        for (expr, expected) in row.as_array().unwrap()[1..].iter().zip(step) {
            assert!((number(expr.as_str().unwrap()).unwrap() - expected).abs() < 1e-8);
        }
    }
    assert_eq!(forms[1], model("addx 0.25\nblock 0.2,0.2,0.2")[0]);
    for (before, after) in [
        ("rows + 1\n                block", "col + 1\n                block"),
        ("0.05 + gap", "0.05 + col"),
        ("0.004", "row"),
        ("del rows + 1", "del rows + 2"),
        ("next row", "next col"),
    ] {
        assert!(run_in("GSYM", "3DSC", &grid.replace(before, after)).is_err(), "{after}");
    }
}

#[test]
fn advancing_array_repeats_a_shifted_row_between_each_pair_of_members() {
    let source = "posts=max(2,int(a*3))
        pins=2
        group 'strip'
        for span=1 to posts-1
            add 0,0.07,0.03
            addx -0.02
            for pin=1 to pins+1
                cylind 0.02,0.005
                addx 0.02
            next pin
            del pins+3
            addx 0.25
        next span
        del posts-1
        endgroup
        rotz 90
        placegroup 'strip'";
    let forms = model(source);
    assert_eq!(forms.len(), 1);
    let rows = forms[0]["repeat"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, y) in rows.iter().zip([20., 250.]) {
        assert!(number(row[1].as_str().unwrap()).unwrap().abs() < 1e-8);
        assert!((number(row[2].as_str().unwrap()).unwrap() - y).abs() < 1e-8);
    }
    for (before, after) in
        [("del pins+3", "del pins+2"), ("del posts-1", "del posts-2"), ("addx -0.02", "addx span*0.02"), ("max(2,int(a*3))", "int(a*3)")]
    {
        assert!(run_in("GSYM", "3DSC", &source.replace(before, after)).is_err(), "{after}");
    }
}

#[test]
fn advancing_array_places_the_same_rows_in_a_group_and_a_local_subtraction() {
    use openarchistudio_oas::formula::eval;
    let row = "slots=max(2,int(a*4))
        for i=1 to slots
            cylind 0.1,0.01
            addx 0.03*2
        next i
        del slots";
    let placement = "addy 0.2
        rotz a*90
        mulx -2";
    let grouped = format!(
        r#"group "sheet"
        block 0.5,0.5,0.05
        endgroup
        group "holes"
        {row}
        endgroup
        {placement}
        placegroup "holes"
        placegroup subgroup("sheet","holes")"#
    );
    let read = |script: &str, width: f64| {
        let drawn = run_in("GSYM", "3DSC", script).unwrap();
        let mut values = BTreeMap::from([("Width".to_owned(), width)]);
        let n = |s: &str, values: &BTreeMap<String, f64>| eval(s, &mut |k| values.get(k).copied().ok_or_else(String::new)).unwrap();
        for (name, value) in drawn.locals {
            values.insert(name, n(&value, &values));
        }
        let steps = drawn
            .forms
            .iter()
            .filter_map(|form| {
                let axis = form.get("repeat")?[0].as_array()?;
                Some(axis.iter().map(|x| n(x.as_str().unwrap(), &values)).collect::<Vec<_>>())
            })
            .collect::<Vec<_>>();
        (drawn.forms, steps)
    };
    for (width, expected) in [(1000., [4., 0., -120., 0.]), (2000., [8., 120., 0., 0.])] {
        let (forms, rows) = read(&grouped, width);
        assert_eq!(forms.len(), 3);
        assert_eq!(forms[2]["cuts"], "forms");
        assert_eq!(forms[2]["cut_groups"][0], forms[1]["group"]);
        let (_, direct) = read(&format!("{placement}\n{row}"), width);
        assert_eq!((rows.len(), direct.len()), (2, 1));
        for axis in rows.iter().chain(&direct) {
            assert!(axis.iter().zip(expected).all(|(v, t)| (v - t).abs() < 1e-7), "{axis:?}");
        }
    }
    let unsupported = grouped.replace("subgroup", "isectgroup");
    assert!(run_in("GSYM", "3DSC", &unsupported).is_err());
}

#[test]
fn advancing_array_inclined_rows_share_only_stationary_clipping_planes() {
    let source = "count=max(2,int(a*3))
        slope=20
        gap=0.15
        group 'posts'
            for i=1 to count
                cone 0.3,0.02,0.02,90,90-slope
                add gap,0,gap*tan(slope)
            next i
            del count
        endgroup
        placegroup 'posts'";
    let forms = model(source);
    assert_eq!(forms.len(), 2);
    let row = &forms[0]["repeat"][0];
    assert!((number(row[1].as_str().unwrap()).unwrap() - 150.).abs() < 1e-8);
    assert!((number(row[3].as_str().unwrap()).unwrap() - 150. * 20f64.to_radians().tan()).abs() < 1e-8);
    assert_eq!(forms[1]["void"], true);
    assert_eq!(forms[1]["cut_groups"][0], forms[0]["group"]);
    assert!(forms[1].get("repeat").is_none());
    let tilted = source.replace("cone ", "roty 10\ncone ").replace("add gap", "del 1\nadd gap");
    assert!(run_in("GSYM", "3DSC", &tilted).is_err());
    let tapped = source.replace("gap=0.15", "gap=0.15\nput 0.3").replace("cone 0.3", "cone get(1)");
    assert!(run_in("GSYM", "3DSC", &tapped).is_err());
    for bad in ["gap*tan(slope+1)", "gap*tan(slope)*2", "gap", "get(1)", "gap*i"] {
        assert!(run_in("GSYM", "3DSC", &source.replace("gap*tan(slope)", bad)).is_err(), "{bad}");
    }
}

#[test]
fn advancing_array_inner_vectors_use_the_rotated_basis() {
    let source = "count=max(2,int(a*4))
        pins=2
        for s=1 to count-1
            rotx 90
            add 0,0.05,0.02
            for i=1 to pins
                block 0.01,0.01,0.01
                add 0.05,0.01,0
            next i
            del pins+2
            add 0.3,0,0.06
        next s
        del count-1";
    let forms = model(source);
    let rows = forms[0]["repeat"].as_array().unwrap();
    assert_eq!(rows.len(), 2);
    for (row, want) in rows.iter().zip([[50., 0., 10.], [300., 0., 60.]]) {
        for (expr, n) in row.as_array().unwrap()[1..].iter().zip(want) {
            assert!((number(expr.as_str().unwrap()).unwrap() - n).abs() < 1e-8);
        }
    }
    assert!(run_in("GSYM", "3DSC", &source.replace("rotx 90", "rotx a*45")).is_err());
}

#[test]
fn advancing_array_offsets_the_first_bar_and_restores_the_axes_after_a_grid() {
    let grid = "rows = min(9, int(a*6))
        bays = min(4, int(a*3))
        lip = 0.02
        addx 0.35
        for bay = 1 to bays + 1
            for bar = 1 to rows
                addz (a - lip) / (rows + 1)
                add -0.02, 0.01, 0.01
                if lip > 0 then
                    block 0.2, 0.01, lip
                else
                    lin_ 0,0,0, 0.2,0,0
                endif
                del 1
            next bar
            del rows
            addx (a + lip) / (bays + 1)
        next bay
        del bays + 2
        block 1,1,1";
    let forms = model(grid);
    assert_eq!(forms.len(), 2);
    let copies = forms[0]["repeat"].as_array().unwrap();
    assert_eq!(copies.len(), 2);
    assert!(copies[0][3].as_str().unwrap().contains("Width"));
    assert!(copies[1][1].as_str().unwrap().contains("Width"));
    assert!(forms[0]["from"].as_str().unwrap().contains("Width"));
    assert_eq!(forms[1], model("block 1,1,1")[0]);
    for (before, after) in [("del 1", "del 2"), ("a - lip", "a - bar"), ("a + lip", "a + ntr"), ("0.01, lip", "0.01, ntr")] {
        assert!(run_in("GSYM", "3DSC", &grid.replace(before, after)).is_err(), "{after}");
    }
}

#[test]
fn advancing_array_hides_an_empty_row_and_resumes_at_the_parent_origin() {
    let forms = model("n=int(a*2)\nfor k=1 to n\nblock 0.02,0.05,0.1\naddz 0.1\nnext k\ndel n\nblock 1,1,1");
    assert_eq!(forms.len(), 2);
    assert!(forms[0]["visible"].as_str().unwrap().contains("Width"));
    assert_eq!(forms[0]["repeat"][0][3], "100");
    assert_eq!(forms[1], model("block 1,1,1")[0]);
}

#[test]
fn advancing_array_names_the_moving_origin_before_checking_the_body() {
    let forms = model(
        "span = a-0.045-0.065-0.085
        n = int(span/0.04)
        if n>0 then
            pitch=span/n
            addy -pitch/2
            for i=1 to n
                addy pitch
                rotx 40
                addz -0.024
                block a,0.04,0.048
                del 2
            next i
            del n+1
        endif
        block a,1,1",
    );
    assert_eq!(forms.len(), 2);
    let repeat = &forms[0]["repeat"][0];
    assert_eq!(repeat[1], "0");
    assert_ne!(repeat[2], "0");
    assert_eq!(repeat[3], "0");
    assert_eq!(forms[1], model("block a,1,1")[0]);
    assert!(!forms.iter().any(|f| f.to_string().contains("Loop_")));
}

#[test]
fn placed_advancing_counts_defer_only_a_named_moving_origin() {
    let entry =
        Entry { path: "Example.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Default::default() }), ..Default::default() };
    let run = |pitch: &str, selecting: bool| {
        let mut b = Builder::new();
        b.shared.on = true;
        if selecting {
            b.counts = Some(Default::default());
        }
        b.input("Width", "length", json!(1000)).unwrap();
        b.vars.insert("a".into(), "(Width / 1000)".into());
        let mut src = source::Scripts::default();
        let code = format!(
            "span=a-0.045-0.065-0.085
            n=int(span/0.04)
            if n>0 then
                pitch={pitch}
                addy -pitch/2
                for i=1 to n
                    addy pitch
                    rotx 40
                    addz -0.024
                    block a,0.04,0.048
                    del 2
                next i
                del n+1
            endif
            block a,1,1"
        );
        src.by_role.insert("3DSC".into(), code);
        let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &src, &mut b, &mut Vec::new(), false).unwrap();
        (b, attempt.stopped)
    };
    let (b, stopped) = run("span/n", true);
    assert!(stopped[0]);
    assert!(b.structural().iter().any(|name| name == "Width"));
    for (pitch, selecting) in [("0.04", true), ("span/n", false)] {
        let (b, stopped) = run(pitch, selecting);
        assert_eq!(stopped, [false; 2]);
        assert_eq!(b.data["forms"].as_array().unwrap().len(), 2);
        assert!(b.data["forms"][0]["repeat"].is_array());
        assert!(!b.data["forms"].to_string().contains("Loop_"));
    }
}

#[test]
fn advancing_array_needs_a_matching_reset_and_a_constant_step() {
    let script =
        |body: &str, reset: &str| format!("n=int(a*3)\npitch=0.1\nif n>0 then\nfor i=1 to n\n{body}\nblock 1,1,1\nnext i\n{reset}\nendif");
    for (body, reset) in [
        ("addx pitch", "del n+1"),
        ("addx pitch", "del 1"),
        ("addx i", "del n"),
        ("addx pitch\npitch=pitch+0.1", "del n"),
        ("addx pitch\naddy pitch", "del n"),
        ("addx pitch\naddz ntr\ndel 1", "del n"),
    ] {
        let why = stop(&script(body, reset));
        assert!(why.contains("dynamic loop bound"), "{body} / {reset}: {why}");
    }
}

#[test]
fn deferred_for_keeps_control_inputs_in_both_views_and_returns_the_exit_counter() {
    let source = r#"total=0.1
    i=99
    for i=1 to a step 1
        if i<=2 then
            total=total+0.1
        else
            TOTAL=total+0.2
        endif
    next I"#;
    for (role, draw) in [("2DSC", "line2 0,0,total,i"), ("3DSC", "block total,i,0.2")] {
        let v = run_in("GSYM", role, &format!("{source}\n{draw}")).unwrap();
        let folds: Vec<_> = v.locals.iter().filter(|(_, f)| f.starts_with("fold(")).collect();
        assert_eq!(folds.len(), 1, "{:?}", v.locals);
        let (key, f) = folds[0];
        assert!(f.contains("iteration()") && f.contains("carry()") && f.contains("Width") && f.contains("if("), "{f}");
        let geometry = json!([v.forms, v.symbols]).to_string();
        assert!(geometry.contains(key) && geometry.contains("rounddown") && !geometry.contains("carry("), "{geometry}");
        assert!(v.needs.is_empty(), "{:?}", v.needs);
    }
}

#[test]
fn deferred_for_counts_both_directions_and_keeps_constant_increments_cheap() {
    for (first, step) in [(0, 2), (7, -2)] {
        let source = format!("total=1\nfor j={first} to a step {step}\ntotal=2*total+j\nnext j\nblock total,j+10,1");
        let v = run_in("GSYM", "3DSC", &source).unwrap();
        let formula = v.locals.iter().find(|(_, f)| f.starts_with("fold(")).unwrap().1.as_str();
        assert!(formula.contains(&format!("(iteration()-1)*({step})")), "{formula}");
        assert!(formula.contains(&format!("-({first}))/({step})")), "{formula}");
        assert!(v.needs.is_empty(), "{:?}", v.needs);
    }
    assert!(stop("for i=1 to a step 0\nblock i,1,1\nnext i").contains("loop"));
}

#[test]
fn deferred_for_keeps_an_integer_start_and_the_exit_counter_in_both_views() {
    let entry = Entry {
        path: "Steps.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Default::default() }),
        ..Default::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("begin_at", "integer", 3.).unwrap();
    for (role, stop, step, draw) in [("2DSC", 9, 2, "line2 0,0,total,j"), ("3DSC", 1, -2, "block total,j+10,1")] {
        scripts.by_role.insert(role.into(), format!("total=1\nfor j=begin_at to {stop} step {step}\ntotal=2*total+j\nnext j\n{draw}"));
    }
    let result = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    for view in ["plan", "model"] {
        assert_eq!(result.features["parameters"]["usage"][view], json!(["Input_begin_at"]), "{:?}", result.issues);
    }
    let def = result.definition.unwrap();
    for key in ["forms", "symbols"] {
        assert!(def[key].to_string().contains("Input_begin_at"));
    }
    assert!(def["locals"].to_string().contains("iteration()"));
    assert!(run_in("GSYM", "3DSC", "total=1\nfor j=a to 8 step 2\ntotal=2*total+j\nnext j\nblock total,j,1").is_err());
}

#[test]
fn deferred_for_never_consumes_an_unproved_loop_or_writes_into_an_input() {
    for (bound, step) in [
        ("a", "total=total+i\nput i"),
        ("total", "total=total+i"),
        ("a", "a=a+i"),
        ("a", "total=total+get(1)"),
        ("a", "i=i+1"),
        ("a", "total=total+2\nblock total,1,1"),
    ] {
        let script = format!("total=a\nfor i=1 to {bound}\n{step}\nnext i\nblock total,1,1");
        assert!(run_in("GSYM", "3DSC", &script).is_err(), "{script}");
    }
    for addend in ["missing", "1"] {
        let script = format!("total=a\nfor i=1 to a\ntotal=total+{addend}\nnext i\nblock total,1,1");
        let v = run_in("GSYM", "3DSC", &script).unwrap();
        assert!(v.locals.iter().all(|(_, f)| !f.starts_with("fold(")));
        if addend == "missing" {
            assert_eq!(v.forms, model("block a,1,1"));
        } else {
            assert_ne!(v.forms, model("block a,1,1"));
        }
    }
    assert!(stop("for glob_scale=1 to 3\nblock 1,1,1\nnext glob_scale").ends_with("global loop counter"));
    let script = "total=1\nfor i=1 to 3\ntotal=2*total+i\nnext i\nblock total,i,1";
    assert_eq!(model(script), model("block 19,4,1"));
}

#[test]
fn every_kind_of_loop_draws_as_often_as_it_says() {
    for (script, count) in [
        ("i = 0\nwhile i < 3 do\nblock 1, 1, 1\ni = i + 1\nendwhile", 3),
        ("i = 5\nwhile i < 3 do\nblock 1, 1, 1\nendwhile\nblock 1, 1, 1", 1),
        ("i = 5\ndo\nblock 1, 1, 1\ni = i + 1\nwhile i < 7", 2),
        ("i = 5\nrepeat\nblock 1, 1, 1\ni = i + 1\nuntil i > 5", 1),
        ("for i = 1 to 4 step 2\nblock 1, 1, 1\nnext i", 2),
    ] {
        assert_eq!(model(script).len(), count, "{script}");
    }
    assert!(stop("while a < 3 do\nblock 1, 1, 1\nendwhile").ends_with("dynamic loop condition"));
}

#[test]
fn a_jump_out_of_nested_blocks_goes_past_what_lies_between() {
    let script =
        "for i = 1 to 3\nif i > 1 then\nblock 1, 1, 1\nif i = 2 then\ngoto 10\nendif\nblock 2, 1, 1\nendif\nblock 3, 1, 1\n10:\nnext i";
    // The first round draws the third block, the second only the first, and the last all three.
    assert_eq!(model(script).len(), 1 + 1 + 3);
    let script = "if a > 2 then\nblock 1, 1, 1\nif flag then goto 10\nblock 2, 1, 1\nendif\nblock 3, 1, 1\n10:\nblock 4, 1, 1";
    let forms = model(script);
    let when = |i: usize| forms[i]["visible"].as_str().unwrap_or("1").to_owned();
    assert_eq!(forms.len(), 4);
    assert!(when(0).contains("Width") && !when(0).contains("Flag"));
    assert!(when(1).contains("Flag") && when(2).contains("Flag"));
    assert_eq!(when(3), "1");
}

#[test]
fn numbers_and_text_follow_the_language() {
    for (formula, value) in [
        ("(-1) mod 4", 3.),
        ("7 mod 4", 3.),
        ("ceil(1.2)", 2.),
        ("lgt(1000)", 3.),
        ("log(exp(2))", 2.),
        ("strlen(\"окно\")", 4.),
        ("strstr(\"door 900\", \"900\")", 6.),
        ("strlen(strsub(\"window\", 2, 3))", 3.),
        ("strlen(strtrim(\"  ab \"))", 2.),
        ("1 + (strtoupper(\"ab\") = \"AB\")", 2.),
        ("strlen(str(\"%.2m\", 1.5))", 4.),
        ("1 + (str(\"%.0mm\", 1.2) = \"1200\")", 2.),
        ("1 + (str(\"%.0\", 3) = \"3\")", 2.),
        ("1 + (str(\"%~\", 3) = \"3\")", 2.),
        ("1 + (str(\"%~0.\", 2.4) = \"2\")", 2.),
        ("1 + (str(\"%.1dm\", 1.25) = \"12.5\")", 2.),
        ("1 + (str(12.345, 8, 2) = \"   12.35\")", 2.),
        ("1 + (\"text\" = 1)", 1.),
    ] {
        near(size("", formula) / 1000., value, 1e-9);
    }
    let setup = "n = split(\"%.2mm\", \"%s %n %s\", flags, digits, unit)";
    near(size(setup, "n") / 1000., 3., 0.);
    near(size(setup, "digits + 10 * (unit = \"mm\")") / 1000., 10.2, 1e-9);
    near(size("n = split(\"abc\", \"%n\", x)\nx = 5", "n + x") / 1000., 5., 0.);
    // A request for the units is answered as in a project in millimetres.
    near(size("n = request(\"Linear_dimension\", \"\", form)", "n + strlen(str(form, 0.25))") / 1000., 4., 0.);
}

#[test]
fn a_text_the_inputs_choose_is_no_obstacle_until_it_is_compared() {
    let chosen = "if flag then\ntitle = \"wide\"\nelse\ntitle = \"narrow\"\nendif\n";
    assert_eq!(model(&format!("{chosen}block a, 1, 1")).len(), 1);
    let drawn = run_in("GSYM", "3DSC", &format!("{chosen}if title = \"wide\" then\nblock a, 1, 1\nendif")).unwrap();
    // Each answer is drawn on its own, so the input goes on choosing.
    assert_eq!(drawn.forms.len(), 1);
    assert_eq!(drawn.forms[0]["visible"], "Flag");
    assert!(drawn.needs.is_empty() || drawn.needs == ["Flag"]);
    let written = run_in("GSYM", "2DSC", "text2 0, 0, str(\"%.2m\", a)\nline2 0, 0, a, 0").unwrap();
    assert_eq!(written.symbols.len(), 2, "{:?}", written.issues);
    assert!(written.symbols[0]["text"]["value"].as_str().is_some_and(|s| s.ends_with(":%.2m}")));
    assert!(written.symbols[1]["line"].is_array());
}

#[test]
fn the_buffer_gives_its_values_inside_formulas() {
    near(size("put 2, 3, 4", "get(1) + 10 * get(1)") / 1000., 32., 0.);
    near(size("put 2, 7, 4\nm = max(get(nsp))", "m + nsp") / 1000., 7., 0.);
}

#[test]
fn parameter_buffer_large_lists_keep_their_order_across_get_and_use() {
    let (mut b, mut buffer) = (Builder::new(), queue::Buffer::default());
    for first in (0..6_000).step_by(15) {
        buffer.put(&mut b, (first..first + 15).map(|i| i.to_string()).collect()).unwrap();
    }
    let snapshot = buffer.clone();
    let mut before = Vec::new();
    buffer.read(&mut b, 5_003, false, &mut before).unwrap();
    assert_eq!(buffer.count(&b.shared, &b.guard).unwrap(), "6000");
    let mut first = Vec::new();
    buffer.read(&mut b, 5_003, true, &mut first).unwrap();
    assert_eq!(first, before);
    assert_eq!(buffer.count(&b.shared, &b.guard).unwrap(), "997");
    buffer.put(&mut b, vec!["6000".into()]).unwrap();
    buffer.read(&mut b, 998, true, &mut first).unwrap();
    assert_eq!(first, (0..=6_000).map(|i| i.to_string()).collect::<Vec<_>>());
    assert_eq!(buffer.count(&b.shared, &b.guard).unwrap(), "0");
    assert_eq!(snapshot.count(&b.shared, &b.guard).unwrap(), "6000");
}

#[test]
fn parameter_buffer_large_prisms_consume_one_batch_at_a_time() {
    let forms = model(
        r#"for i = 1 to 300
            put i,0,15, i+0.5,0,15, i+0.5,1,15, i,1,15, i,0,-1
        next i
        for i = 1 to 300
            prism_ 5,0.2,get(15)
        next i
        if nsp then block 1,1,1"#,
    );
    assert_eq!(forms.len(), 300);
    assert_eq!(forms[0]["profile"][0][0], "1000");
    assert_eq!(forms[299]["profile"][0][0], "300000");
}

#[test]
fn parameter_buffer_only_rules_out_counts_excluded_by_the_delivered_integer_choices() {
    let guard = Some("not((Input_detail)=(4))".to_owned());
    let test = "not((if((Input_detail)=(1),3,Input_detail))=(3))";
    let limits = |items: Value| {
        let settings = json!({"parameters":[{"name":"Input_detail","kind":"integer","input":{"choices":items}}]});
        let mut shared = Shared::default();
        shared.use_limits(Some(std::rc::Rc::new(InputLimits::read(&settings))));
        shared
    };
    let fixed = limits(json!([1, 3, 4]));
    assert!(cases::excluded_by_choices(&fixed, &guard, test));
    assert!(!cases::excluded_by_choices(&fixed, &None, test));
    assert!(!cases::excluded_by_choices(&fixed, &guard, "and((Input_detail)=(3),Other)"));
    assert!(!cases::excluded_by_choices(&fixed, &guard, "(Input_detail)=(3.000000001)"));
    for items in [json!([1, 2, 3, 4]), json!([]), json!(null)] {
        assert!(!cases::excluded_by_choices(&limits(items), &guard, test));
    }
}

#[test]
fn parameter_buffer_respects_the_native_length_bounds_without_reusing_unbounded_answers() {
    let compare = "(((Width / 1000))/(2))<>(0.14)";
    let mut shared = Shared { questions: Some(Default::default()), ..Shared::default() };
    assert_eq!(settled(&shared, &None, compare), None);
    for (low, answer) in [(300, Some(1.)), (280, None), (100, None)] {
        let settings = json!({"parameters":[{"name":"Width","kind":"length","input":{"min":low,"max":500}}]});
        let mut next = Shared { questions: shared.questions.clone(), ..Shared::default() };
        next.use_limits(Some(std::rc::Rc::new(InputLimits::read(&settings))));
        assert!(next.questions.is_none());
        assert_eq!(settled(&next, &None, compare), answer);
    }
    shared.questions = None;
    assert_eq!(settled(&shared, &None, compare), None);
}

#[test]
fn parameter_buffer_one_repeated_test_selects_only_two_counts() {
    let marks = plan(
        r#"for i = 1 to 300
            if flag then
                put i,2,3,4,5,6,7,8,9,10,11,12,13,14,15
            endif
        next i
        if flag then
            line2 0,0,nsp/1000,use(1)/1000
            line2 0,0,get(1)/1000,nsp/1000
        else
            line2 0,0,1,nsp
        endif"#,
    );
    assert_eq!(marks.len(), 3, "{marks:?}");
    assert_eq!(marks[0]["line"][1], json!(["4500", "1"]));
    assert_eq!(marks[1]["line"][1], json!(["1", "4499"]));
    assert_eq!(marks[2]["line"][1], json!(["1000", "0"]));
    assert!(marks.iter().all(|m| m["visible"].as_str().is_some_and(|s| s.contains("Flag"))));
}

#[test]
fn parameter_buffer_caps_words_bytes_operations_and_independent_choices() {
    let (mut b, mut buffer) = (Builder::new(), queue::Buffer::default());
    assert!(buffer.put(&mut b, vec![String::new(); queue::MAX_VALUES + 1]).is_err());
    assert!(buffer.put(&mut b, vec![String::with_capacity(queue::MAX_BYTES)]).is_err());
    assert!(buffer.read(&mut b, 1, false, &mut Vec::new()).is_err());
    let mut many = queue::Buffer::default();
    for i in 1..8 {
        let mut alt = queue::Buffer::default();
        alt.put(&mut b, vec!["1".into(); i]).unwrap();
        many = queue::Buffer::join(&mut b, &format!("Flag{i}"), alt, many).unwrap();
    }
    buffer.put(&mut b, vec!["1".into(); 8]).unwrap();
    assert!(queue::Buffer::join(&mut b, "Flag8", buffer, many).is_err());
    b.limit = b.steps;
    assert!(queue::Buffer::default().put(&mut b, vec!["2".into()]).is_err());
}

#[test]
fn an_input_may_choose_how_many_values_the_buffer_holds() {
    let bevelled = "put 0, 0, 1, a, 0, 1\nif flag then\nput a, 1, 1, a / 2, 2, 1\nelse\nput a, 2, 1\nendif\nput 0, 2, 1, 0, 0, -1\n";
    let drawn = plan(&format!("{bevelled}poly2_ nsp / 3, 1, get(nsp)"));
    let corners: Vec<_> = drawn.iter().map(|s| s["line"].as_array().or(s["fill"].as_array()).map_or(0, Vec::len)).collect();
    let seen: Vec<_> = drawn.iter().map(|s| s["visible"].as_str().unwrap_or_default()).collect();
    assert_eq!((drawn.len(), seen[0], seen[1]), (2, "Flag", "not(Flag)"), "{drawn:?}");
    assert_eq!(corners[0], corners[1] + 1);
    // What is read of it is a number the input chooses, and what is left over is one buffer again.
    let read = "last = 0\nfor i = 1 to nsp / 3\nx = get(1)\ny = get(1)\ns = get(1)\nlast = last + x\nnext i";
    let forms = model(&format!("{bevelled}n = nsp\n{read}\nblock n, last, nsp + 1"));
    assert_eq!(forms.len(), 1);
    let sizes = serde_json::to_string(&forms[0]["profile"]).unwrap();
    assert!(sizes.contains("if(Flag,18,15)") || sizes.contains("if(Flag,18000,15000)"), "{sizes}");
    // Inside the arm of the same input there is nothing to choose.
    let known = model(&format!("{bevelled}if flag then\nn = nsp\nelse\nn = 1\nendif\nif flag then\nblock get(1) + nsp, 1, 1\nendif"));
    assert_eq!(known.len(), 1);
}

// More independent comparisons than the general case enumerator can exhaust.
const RECORDS: &str = r#"
if flag and a > 0.1 and sin(a) > 0 and cos(a) > 0 and a*a < 9 and abs(a-1) < 1 then
    put 1, 2, 3, 7, 8, 9
else
    put 4, 5, 6
endif
"#;

#[test]
fn parameter_buffer_loop_uses_the_initial_count_of_each_queue() {
    for bound in ["nsp/3", "rows"] {
        let run = run_in(
            "GSYM",
            "2DSC",
            &format!(
                "{RECORDS}
            rows = nsp/3
            dim samples[][]
            for i = 1 to {bound}
                samples[i][1] = get(1)
                samples[i][2] = get(1)
                x = get(1)
            next i
            line2 0,0,x,nsp"
            ),
        )
        .unwrap();
        assert_eq!(run.symbols.len(), 1);
        assert_eq!(run.symbols[0]["line"][1][1], "0");
        let drawn = serde_json::to_string(&(&run.symbols, &run.locals)).unwrap();
        assert!(drawn.contains(",9,6)") && drawn.contains("Flag"), "{drawn}");
    }
}

#[test]
fn parameter_buffer_loop_keeps_the_last_value_and_checks_each_read() {
    let line = plan(&format!(
        "{RECORDS}
        for i = 1 to nsp
            x = get(1)
        next i
        line2 0,0,x,nsp"
    ));
    assert_eq!(line.len(), 1);
    assert_eq!(line[0]["line"][1][1], "0");
    assert_ne!(line[0]["line"][1][0], "0");
    // A saved count that no longer describes the queue must not shorten the loop.
    let bad = stop("put 1,2,3\nif flag then put 4\nsize = nsp\nx = get(1)\nfor i = 1 to size\nx = get(1)\nnext i");
    assert!(bad.contains("invalid parameter buffer count"), "{bad}");
    let bad = stop(&format!("{RECORDS}\nfor i = 1 to nsp\nx = get(1)\ny = get(1)\nnext i"));
    assert!(bad.contains("invalid parameter buffer count"), "{bad}");
}

#[test]
fn plan_outline_strokes_share_each_boundary_without_losing_vertices() {
    let pairs = (0..127).map(|i| format!("{i},{}", i % 2)).collect::<Vec<_>>().join(",");
    let lines = plan(&format!("poly2 127, 1, {pairs}"));
    let paths = lines.iter().map(|s| s["line"].as_array().unwrap()).collect::<Vec<_>>();
    assert_eq!(paths.iter().map(|p| p.len()).collect::<Vec<_>>(), [64, 64]);
    assert_eq!(paths[0].last(), paths[1].first());
    assert_eq!(paths[0][0], json!(["0", "0"]));
    assert_eq!(paths[1][63], json!(["126000", "0"]));
}

#[test]
fn a_plan_outline_draws_the_edges_its_marks_say() {
    let lines = |script: &str| -> Vec<Vec<[f64; 2]>> {
        let point = |p: &Value| [0, 1].map(|i| p[i].as_str().unwrap().parse::<f64>().unwrap());
        plan(script).iter().map(|s| s["line"].as_array().unwrap().iter().map(point).collect()).collect()
    };
    let (o, x, xy, y) = ([0., 0.], [2000., 0.], [2000., 1000.], [0., 1000.]);
    // The mark of a corner is that of the edge that leaves it.
    assert_eq!(lines("poly2_ 5, 1, 0, 0, 1, 2, 0, 0, 2, 1, 1, 0, 1, 1, 0, 0, -1"), [vec![o, x], vec![xy, y, o]]);
    // Nothing goes back to the start unless it is asked for.
    assert_eq!(lines("poly2 4, 1, 0, 0, 2, 0, 2, 1, 0, 1"), [vec![o, x, xy, y]]);
    assert_eq!(lines("poly2 4, 5, 0, 0, 2, 0, 2, 1, 0, 1"), [vec![o, x, xy, y, o]]);
    // A fill without its contour is all there is to see. The paper's only hides what is under it.
    let filled = plan("fill 64\npoly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1");
    assert_eq!(filled[0]["fill"]["rings"][0].as_array().unwrap().len(), 4);
    for script in ["fill 65\npoly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1", "poly2 4, 2, 0, 0, 2, 0, 2, 1, 0, 1"] {
        assert!(matches!(plan(script).as_slice(), [only] if only["mask"] == true && only["line"].is_null()), "{script}");
    }
    // An outline without area has only the lines it has.
    assert_eq!(lines("poly2_ 3, 1, 0, 0, 1, 2, 0, 1, 0, 0, -1"), [vec![o, x, o]]);
    assert!(model("prism_ 4, 1, 0, 0, 15, 1, 0, 15, 1, 0, 15, 0, 0, -1").is_empty());
}

#[test]
fn an_arc_of_a_plan_outline_may_follow_the_inputs() {
    for arc in ["0, a, 1001", "a, 90 * a, 2001", "a, a, 900,\n0, a, 3001", "a, 0, 900,\n0, 90 * a, 4001"] {
        let rows = arc.matches(',').count() / 2 + 3;
        let drawn = run_in("GSYM", "2DSC", &format!("poly2_ {rows}, 5, 0, 0, 1, a, 0, 1, {arc}, -1, 0, 1")).unwrap();
        assert!(drawn.needs.is_empty(), "{arc}: {:?}", drawn.needs);
        let corners: usize = drawn.symbols.iter().map(|mark| mark["line"].as_array().unwrap().len()).sum();
        assert!(corners > 24, "{arc}: {corners}");
    }
}

#[test]
fn the_axes_know_how_many_they_are() {
    near(size("addx 1\nrotz 90\nn = ntr()\ndel ntr()", "n + ntr()") / 1000., 2., 0.);
    let drawn = run_in("GSYM", "3DSC", "addx 1\ndel 3\nblock 1, 1, 1").unwrap();
    assert_eq!(drawn.forms[0]["profile"][0], json!(["0", "0"]));
    assert!(drawn.issues.iter().any(|i| i == "more axes deleted than were moved"));
}

#[test]
fn repeated_axes_test_keeps_the_rotation_and_pops_its_own_depth() {
    let script = "if flag then rotx 90
        if flag then del 1
        n = 0
        if flag then
            rotx 90
            n = n + 1
        endif
        addz 1
        block 1,2,3
        del 1 + n
        block 2,1,1";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert!(drawn.issues.is_empty(), "{:?}", drawn.issues);
    assert_eq!(drawn.forms.len(), 3);
    assert_eq!(drawn.forms[0]["visible"], "Flag");
    assert_eq!(drawn.forms[1]["visible"], "not(Flag)");
    assert_eq!(drawn.forms[2], model("block 2,1,1")[0]);
}

#[test]
fn coordinate_ranges_pop_the_count_selected_independently_of_the_stack() {
    let source = "
        steps = 1
        if flag then steps = 2
        add2 1,0
        add2 0,1
        del steps
        line2 0,0,1,0";
    let drawn = run_in("GSYM", "2DSC", source).unwrap();
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    assert_eq!(drawn.symbols.len(), 2);
    for (guard, start) in [("Flag", "0"), ("not(Flag)", "1000")] {
        let active =
            drawn.symbols.iter().filter(|mark| settled(&shared, &Some(guard.into()), mark["visible"].as_str().unwrap()) == Some(1.));
        let active: Vec<_> = active.collect();
        assert_eq!(active.len(), 1, "{guard}");
        assert_eq!(active[0]["line"][0], json!([start, "0"]));
    }
}

#[test]
fn coordinate_overflow_unwinds_an_optional_row_before_combining_its_depths() {
    let mut setup = "rows = 0\nif flag then rows = 1\n".to_owned();
    for level in 1..=7 {
        setup.push_str(&format!("if a > {level} then add2 1,0\n"));
    }
    let body = "for i = 1 to rows\nadd2 0,1\nline2 0,0,1,0";
    let after = "next i\ndel rows\nline2 0,0,1,0";
    let drawn = run_in("GSYM", "2DSC", &format!("{setup}{body}\n{after}")).unwrap();
    assert!(drawn.issues.is_empty() && drawn.needs.is_empty(), "{:?} {:?}", drawn.issues, drawn.needs);
    for y in ["1000", "0"] {
        assert_eq!(drawn.symbols.iter().filter(|mark| mark["line"][0][1] == y).count(), 8);
    }
    // The active pass now leaves its extra level in place. All nine
    // depths remain possible and the coordinate limit still applies.
    let changed = format!("{setup}{body}\nrows = 0\n{after}");
    let (catalog, loaded, mut issues) = (Catalog::default(), Loaded::default(), Vec::new());
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let entry = Entry { path: "Part.gsm".into(), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), changed.clone());
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Width", "length", json!(1000)).unwrap();
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("a".into(), "(Width / 1000)".into());
    b.vars.insert("flag".into(), "Flag".into());
    let problem = context.run(&mut b, &entry, &scripts, "2DSC", Frame::default()).err().unwrap();
    assert!(problem.ends_with("conditional coordinate limit"), "{problem}");

    // The full translator can recover by replaying the two arms. Both
    // lines in an active row keep their extra offset and the other arm
    // has nothing to delete.
    let replayed = run_in("GSYM", "2DSC", &format!("hotspot2 0,0,31\n{changed}")).unwrap();
    assert!(replayed.issues.is_empty(), "{:?}", replayed.issues);
    assert_eq!(replayed.points, [json!({"at":["0","0"],"source_id":31})]);
    assert_eq!(replayed.symbols.len(), 24);
    assert_eq!(replayed.symbols.iter().filter(|mark| mark["line"][0][1] == "1000").count(), 16);
}

#[test]
fn plan_points_replay_preserves_shared_anchors_and_guards_every_changed_location() {
    let mut b = Builder::new();
    b.input("Input_side", "yesno", json!(true)).unwrap();
    let edge = |x: &str| json!({"at":[x,"0"],"source_id":8});
    let common = json!({"at":["100","50"]});
    let mut partial = false;
    b.plan_points =
        snaps::replayed(&b.shared, "Input_side", vec![edge("0"), common.clone()], vec![edge("50"), common.clone()], &mut partial).unwrap();
    assert!(!partial);
    assert_eq!(b.plan_points[0]["visible"], "Input_side");
    assert_eq!(b.plan_points[1]["visible"], "not(Input_side)");
    let retained = b.retained_plan_points();
    assert_eq!(retained.len(), 2);
    assert_eq!(retained[0]["source_id"], 8);
    assert_eq!(retained[0]["at"][0], "if(Input_side,0,50)");
    assert_eq!(retained[1], common);

    // A branch may run out of optional marks, never out of half an ID pair.
    let full = vec![common.clone(); openarchistudio_oas::MAX_LINE_POINTS];
    let retained = snaps::replayed(&b.shared, "Input_side", full.clone(), vec![edge("0")], &mut partial).unwrap();
    assert!(partial);
    assert_eq!(retained.len(), full.len());
    assert_eq!(retained.last().unwrap()["source_id"], 8);
    assert!(snaps::replayed(&b.shared, "Input_side", vec![edge("1"); full.len()], vec![edge("0")], &mut partial).is_none());
}

#[test]
fn plan_points_replay_reserves_room_for_reachable_positions_before_truncation() {
    let mut b = Builder::new();
    b.shared.answers.push(("(Input_index)=(2)".into(), true));
    let unreachable = json!({"at":["100","0"],"visible":"(Input_index)=(3)"});
    let other = json!({"at":["Input_span","0"]});
    let mut partial = false;
    let full = vec![unreachable; openarchistudio_oas::MAX_LINE_POINTS];
    let points = snaps::replayed(&b.shared, "Input_turn", full, vec![other.clone()], &mut partial).unwrap();
    assert!(!partial);
    assert_eq!(points, [json!({"at":["Input_span","0"],"visible":"not(Input_turn)"})]);
    // Close real values can compare equal in the editor. Keep the original fallback.
    let nearby = json!({"at":["100","0"],"visible":"(Input_index)=(2.0000000001)"});
    let full = vec![nearby; openarchistudio_oas::MAX_LINE_POINTS];
    let points = snaps::replayed(&b.shared, "Input_turn", full, vec![other], &mut partial).unwrap();
    assert!(partial);
    assert_eq!(points.len(), openarchistudio_oas::MAX_LINE_POINTS);
}

#[test]
fn plan_points_projection_accepts_a_selected_rotation_but_not_unbounded_products() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.input("Input_span", "length", json!(400)).unwrap();
    b.input("Input_pitch", "angle", json!(12)).unwrap();
    b.input("Input_turn", "yesno", json!(false)).unwrap();
    let axis = b.shared.named("if(Input_turn,((cos(Input_pitch))*(0.6))+((sin(Input_pitch))*(0.8)),1)".into(), 1).unwrap();
    let snap = |axis: &str| json!({"at":[format!("(Input_span)*({axis})"),"50"]});
    b.data["symbols"] = json!([{"visible":"Input_turn", "line":[[0,0],[1,1]]}]);
    let mut mask = b.shared.named("if((Input_pitch)>(0),Input_turn,0)".into(), 1).unwrap();
    for angle in 1..6 {
        mask = b.shared.named(format!("if((Input_pitch)>({angle}),{mask},if(Input_turn,0,{mask}))"), 1).unwrap();
    }
    let extent = json!({"at":[format!("max(({mask})*(Input_span),50)"),"0"]});
    b.plan_points = vec![snap(&axis), extent.clone(), snap("Input_pitch"), snap("cos((1)/(Input_span))")];
    assert_eq!(b.retained_plan_points(), [snap(&axis), extent]);
}

#[test]
fn plan_points_a_local_assigned_in_the_other_arm_starts_at_zero() {
    let run =
        |name| run_in("GSYM", "2DSC", &format!("if flag then\nline2 {name},0,a,0\nelse\nshift = a/3\nline2 shift,0,a,0\nendif")).unwrap();
    let local = run("shift");
    assert_eq!(local.symbols[0]["line"][0][0], "0");
    assert!(!local.issues.iter().any(|s| s.contains("nothing sets")));
    assert!(run("absent").issues.iter().any(|s| s.contains("nothing sets") && s.contains("absent")));
}

#[test]
fn coordinate_ranges_never_guess_a_pop_count_from_an_arbitrary_length() {
    let script = "steps = a\nadd2 1,0\ndel steps\nline2 0,0,1,0";
    let problem = run_in("GSYM", "2DSC", script).err().unwrap();
    assert!(problem.ends_with("dynamic stack depth"), "{problem}");
}

#[test]
fn repeated_axes_test_does_not_hide_an_independent_underflow() {
    let script = "if flag then rot2 45
        if a > 0.1 then del 1
        del top
        line2 0,0,1,0";
    let drawn = run_in("GSYM", "2DSC", script).unwrap();
    assert!(drawn.issues.iter().any(|i| i == "more axes deleted than were moved"));
    assert_eq!(drawn.symbols, plan("line2 0,0,1,0"));
}

#[test]
fn alternative_face_axes_keep_an_offset_and_an_optional_turn_in_one_body() {
    let solid = "vert 0,0,0\nvert a,0,0\nvert 0,1,0\nvert 0,0,1\n\
        edge 1,2,-1,-1,0\nedge 2,3,-1,-1,0\nedge 3,1,-1,-1,0\nedge 1,4,-1,-1,0\nedge 2,4,-1,-1,0\nedge 3,4,-1,-1,0\n\
        pgon 3,0,0,-3,-2,-1\npgon 3,0,0,1,5,-4\npgon 3,0,0,2,6,-5\npgon 3,0,0,3,4,-6\nbody -1";
    let script = format!("rotz a*10\nif flag then\naddz 0.1\nrotz a*45\nendif\n{solid}");
    let drawn = run_in("GSYM", "3DSC", &script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let [form] = drawn.forms.as_slice() else { panic!("{:?}", drawn.forms) };
    assert!(form["visible"].is_null() && form["allow_surface"].is_null());
    assert_eq!(form["polyhedron"]["points"].as_array().unwrap().len(), 4);
    assert_eq!(form["polyhedron"]["faces"].as_array().unwrap().len(), 4);
    let steps = form["transforms"].as_array().unwrap();
    assert!(steps[0]["turn"]["degrees"].as_str().is_some_and(|v| v.contains("Width") && !v.contains("Flag")));
    let angle = steps[1]["turn"]["degrees"].as_str().unwrap();
    assert!(angle.contains("Flag") && angle.contains("Width") && angle.contains("45"), "{angle}");
    let z = steps[2]["move"][2].as_str().unwrap();
    assert!(z.contains("Flag") && z.contains("100"), "{z}");
}

#[test]
fn alternative_face_axes_join_rotated_coordinates_and_direct_vertex_choices() {
    let triangle = "edge 1,2,-1,-1\nedge 2,3,-1,-1\nedge 3,1,-1,-1\npgon 3,0,0,1,2,3\nbody -1";
    for vertices in [
        "if flag then rotz 90\nvert 0,0,0\nvert a,0,0\nvert 0,1,0\ndel top",
        "vert 0,0,0\nif flag then\nvert a,0,0\nelse\nvert 2,0,0\nendif\nvert 0,1,0",
    ] {
        let drawn = run_in("GSYM", "3DSC", &format!("{vertices}\n{triangle}")).unwrap();
        assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
        let [form] = drawn.forms.as_slice() else { panic!("{:?}", drawn.forms) };
        assert_eq!(form["allow_surface"], true);
        assert!(form["visible"].is_null());
        let points = &form["polyhedron"]["points"];
        assert_eq!(points.as_array().unwrap().len(), 3);
        let p = points[1].to_string();
        assert!(p.contains("Width") && p.contains("Flag"), "{p}");
    }
}

#[test]
fn alternative_face_axes_keep_an_indexed_mesh_across_normals_and_pen_changes() {
    let source = "if flag then rotz 90\nvert 0,0,0\nvert 1,0,0\nvert 0,1,0\n\
        edge 1,2,-1,-1,0\nedge 2,3,-1,-1,0\nedge 3,1,-1,-1,0\n\
        vect 0,0,1.0e0\npen 1\nmaterial 4\npgon 3,1,0,1,2,3\nbody -1\ndel top\nblock 1,1,1";
    let literal = model(source);
    let variable = model(&format!("u = 1\n{}", source.replace("vert 1,0,0", "vert u,0,0").replace("1.0e0", "u")));
    assert_eq!(literal, variable);
    assert_eq!(literal.len(), 2);
    assert_eq!(literal[0]["polyhedron"]["points"].as_array().unwrap().len(), 3);
    assert!(literal[0]["polyhedron"]["points"].to_string().contains("Flag"));
    assert_eq!(literal[1]["to"], "1000");
}

#[test]
fn a_body_of_faces_is_a_solid_when_they_close_it() {
    let points = "vert 0, 0, 0\nvert 1, 0, 0\nvert 0, 1, 0\nvert 0, 0, 1\n";
    let edges = "edge 1, 2, -1, -1, 0\nedge 2, 3, -1, -1, 0\nedge 3, 1, -1, -1, 0\nedge 1, 4, -1, -1, 0\nedge 2, 4, -1, -1, 0\nedge 3, 4, -1, -1, 0\n";
    let faces = "pgon 3, 0, 0, -3, -2, -1\npgon 3, 0, 0, 1, 5, -4\npgon 3, 0, 0, 2, 6, -5\n";
    let whole = model(&format!("{points}{edges}{faces}pgon 3, 0, 0, 3, 4, -6\nbody -1"));
    assert_eq!(whole.len(), 1);
    near(volume(&whole[0]), 1. / 6., 1e-9);
    let open = model(&format!("{points}{edges}{faces}body -1"));
    assert_eq!(open[0]["allow_surface"], true);
    assert_eq!(faces_of(&open[0]).len(), 3);
    // A texture given with a face changes nothing of its shape.
    let mapped = model(&format!("{points}{edges}{faces}pgon{{2}} 3, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 3, 4, -6\nbody -1"));
    near(volume(&mapped[0]), 1. / 6., 1e-9);
    let holed = model("plane_ 8, 0, 0, 0, 1, 4, 0, 0, 1, 4, 4, 0, 1, 0, 4, 0, -1, 1, 1, 0, 1, 1, 2, 0, 1, 2, 2, 0, 1, 2, 1, 0, -1");
    near(area(&holed[0]), 15., 1e-9);
    assert!(stop("vert 0, 0, 0\nedge 1, 2, -1, -1, 0").ends_with("missing point or edge of a face"));
}

#[test]
fn turned_and_swept_bodies_keep_their_size() {
    let pi = std::f64::consts::PI;
    // A closed one is a native body that follows its input, and an open one a surface.
    let solid = model("revolve 4, 360, 63, 0, 0, 0, 0, a, 0, 2, a, 0, 2, 0, 0");
    assert!(solid[0].get("mesh").is_none() && solid[0]["axis"].is_array());
    let open = model("revolve 2, 360, 0, 0, 1, 0, 2, 1, 0");
    near(area(&open[0]), 4. * pi, 0.01);
    assert_eq!(open[0]["allow_surface"], true);
    assert!(model("revolve 2, 360, 0, 0, a, 0, 2, a, 0")[0].get("mesh").is_none());
    let ball = model("ellips 1, 1");
    assert!(ball[0]["axis"].is_array());
    near(volume(&model("pyramid 4, 3, 15, 0, 0, 15, 2, 0, 15, 2, 2, 15, 0, 2, 15")[0]), 4., 1e-6);
    // Along a straight path a sweep and a tube both hold what the section's prism does.
    let section = "0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0";
    let sweep = model(&format!("sweep 4, 2, 0, 1, 63, {section}, 0, 0, 0, 0, 0, 3"));
    near(volume(&sweep[0]), 3., 1e-6);
    let tapered = model(&format!("sweep 4, 2, 0, 0.5, 63, {section}, 0, 0, 0, 0, 0, 3"));
    assert!(volume(&tapered[0]) < 3.);
}

#[test]
fn the_corners_of_a_body_may_follow_the_inputs() {
    // A pyramid, a leaning prism, a surface of revolution, a sweep, a mitred tube, a patch and a body of faces.
    let edges = "edge 1,2,-1,-1\nedge 2,3,-1,-1\nedge 3,1,-1,-1\nedge 1,4,-1,-1\nedge 2,4,-1,-1\nedge 3,4,-1,-1";
    let sides = "pgon 3,0,0,-3,-2,-1\npgon 3,0,0,1,5,-4\npgon 3,0,0,2,6,-5\npgon 3,0,0,3,4,-6\nbody -1";
    let faces = format!("vert 0,0,0\nvert a,0,0\nvert 0,a,0\nvert 0,0,a\n{edges}\n{sides}");
    for (script, open) in [
        ("pyramid 4, a, 15, 0,0,15, a,0,15, a,a,15, 0,a,15", false),
        ("resol 12\nrevolve 3, 360, 3, 0,a,0, 1,a,0, 2,a/2,0", false),
        ("sweep 4, 3, 0, 1, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, 0,0,0, 0,0,a, a,0,2*a", false),
        ("coons 2, 2, 0, 0,0,0, a,0,0, 0,a,0, a,a,1, 0,0,0, 0,a,0, a,0,0, a,a,1", true),
        (faces.as_str(), false),
    ] {
        let found = run_in("GSYM", "3DSC", script).unwrap_or_else(|why| panic!("{why}: {script}"));
        assert!(found.needs.is_empty(), "{script} holds {:?}", found.needs);
        let [form] = found.forms.as_slice() else { panic!("one body: {script}") };
        assert_eq!(form.get("allow_surface").is_some(), open, "{script}");
        let corners = form.to_string();
        assert!(corners.contains("Width") || corners.contains("Value_"), "{script}: {corners}");
    }
}

#[test]
fn profile_precision_normalises_only_a_proven_open_notch() {
    let face = |cut: &str| model(&format!("prism_ 10,0.2, 0,0,15, a,0,15, a,1,15, 0,1,15, 0,0,-1, {cut}")).remove(0);
    let right = face("a/4,0,15, a/4,0.6,15, 3*a/4,0.6,15, 3*a/4,0,15, a/4,0,-1");
    let left = face("a/4,0,15, 3*a/4,0,15, 3*a/4,0.6,15, a/4,0.6,15, a/4,0,-1");
    assert_eq!(right["profile"], left["profile"]);
    let profile = right["profile"].as_array().unwrap();
    assert_eq!(profile.len(), 8);
    assert_eq!(profile[0], json!(["0", "0"]));
    assert_eq!(profile[1][1], "0");
    assert_eq!(profile[2][1], "600");
    assert_eq!(profile[3][1], "600");
    assert_eq!(profile[4][1], "0");
    assert!(profile[1][0].as_str().unwrap().contains("Width"));
    // A real hole, a crossing and a cut whose location is not fixed relative
    // to the panel are still separate loops, checked by the model.
    for cut in [
        "a/4,0.001,15, a/4,0.6,15, 3*a/4,0.6,15, 3*a/4,0.001,15, a/4,0.001,-1",
        "a/4,0,15, a/4,2,15, 3*a/4,2,15, 3*a/4,0,15, a/4,0,-1",
        "0.1,0,15, 0.1,0.6,15, 0.3,0.6,15, 0.3,0,15, 0.1,0,-1",
    ] {
        assert_eq!(face(cut)["sketch"].as_array().unwrap().len(), 8);
    }
}

fn guarded_row(script: &str) -> (Vec<Value>, String) {
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    let mut test = drawn.forms[0]["visible"].as_str().unwrap().to_owned();
    for (name, definition) in drawn.locals.iter().rev() {
        test = test.replace(name, definition);
    }
    (drawn.forms, test)
}

#[test]
fn profile_precision_moving_sides_keep_the_dimensions_and_the_outer_condition() {
    let (forms, test) = guarded_row("if flag then\nprism 4,0.1, 0,a/2, 1,a/2, 1,a-0.5, 0,a-0.5\nblock 1,1,1\nendif");
    assert_eq!(forms.len(), 2);
    assert!(test.contains("Flag") && test.contains("Width") && test.contains("abs("), "{test}");
    assert_eq!(forms[0]["profile"].as_array().unwrap().len(), 4);
    assert_eq!(forms[1]["visible"], "Flag");
    let fixed = model("prism 4,0.1, 0,a, 1,a, 1,a+0.5, 0,a+0.5");
    assert!(fixed[0]["visible"].is_null());
}

#[test]
fn profile_precision_moving_edges_follow_the_width_of_the_whole_row() {
    let (forms, test) = guarded_row("for i = 1 to int(a*4)\nprism 4,0.2, i,0, i+a/4,0, i+a/4,1, i,1\nnext i");
    assert_eq!(forms.len(), 1);
    let form = &forms[0];
    assert!(form["repeat"][0][0].as_str().unwrap().contains("Width"));
    assert_eq!(form["repeat"][0][1], "1000");
    assert!(test.contains("Width") && test.contains("abs("), "{test}");
    assert!(!test.contains("Loop_"));
    assert!(!form.to_string().contains("Loop_"));
}

#[test]
fn profile_precision_flat_fills_never_erase_the_original_strokes() {
    let row = "a,0, a,1, a,3, a,1";
    assert!(plan(&format!("fill 64\npoly2 4,2,{row}")).is_empty());
    assert!(plan(&format!("fill 65\npoly2 4,2,{row}")).is_empty());
    let edges = plan(&format!("fill 64\npoly2 4,7,{row}"));
    assert_eq!(edges.len(), 1);
    assert_eq!(edges[0]["line"].as_array().unwrap().len(), 5);
    let bow = plan("fill 64\npoly2 4,2, 0,0, 1,1, 0,1, 1,0");
    assert!(bow[0]["fill"].is_object());
}

#[test]
fn prism_sheet_a_coloured_opening_keeps_the_dynamic_height_and_visibility() {
    // At the host's own depth the face is still drawn. Either side of it the
    // same input can give a solid, and the formula must stay editable.
    let script = "if a >= wall_thickness then\n\
        cprism_ 0,0,0, 3,(a-wall_thickness)/4, 0,0,15, a,0,15, 0,b,15\nendif";
    let object = hosted("DSYM", [script, ""], Value::Null);
    let form = &object["forms"][0];
    assert_eq!(form["allow_surface"], true, "{form}");
    assert!(form["no_volume"].is_null());
    for name in ["visible", "from", "to"] {
        let field = form[name].as_str().unwrap();
        assert!(field.contains("Width") && field.contains("Wall_Thickness"), "{name}: {field}");
    }
}

#[test]
fn prism_sheet_a_signed_height_keeps_open_sides_and_constant_solids_keep_their_contract() {
    let square = |height: &str, flag: u8| model(&format!("prism_ 4, {height}, 0,0,{flag}, 1,0,{flag}, 1,1,{flag}, 0,1,{flag}")).remove(0);
    for h in ["0", "a-1"] {
        assert_eq!(square(h, 15)["allow_surface"], true);
    }
    let pane = square("a-1", 5);
    assert_eq!(pane["allow_surface"], true);
    assert_eq!(pane["no_volume"], true);
    for h in ["0.25", "-0.25"] {
        assert!(square(h, 15).get("allow_surface").is_none());
    }
    assert!(model("block 1,1,a")[0].get("allow_surface").is_none());
}

#[test]
fn prism_sheet_a_flat_tool_cannot_cut_and_an_intersection_needs_its_volume() {
    let cut = |op: &str| {
        model(&format!(
            "group \"piece\"\nblock 1,1,1\nendgroup\n\
         group \"tool\"\nprism 3,a-1, 0,0, 1,0, 0,1\nendgroup\n\
         placegroup {op}(\"piece\",\"tool\")"
        ))
    };
    for op in ["subgroup", "isectgroup"] {
        let forms = cut(op);
        assert_eq!(forms.len(), 2, "{forms:?}");
        assert_eq!(forms[1]["void"], true);
        assert!(forms[1].get("allow_surface").is_none());
        let visible = forms[1]["visible"].as_str().expect("the cutter must have a nonzero depth");
        assert!(visible.contains("Width") && visible.contains('>'), "{visible}");
        if op == "isectgroup" {
            assert_eq!(forms[0]["visible"], visible);
        } else {
            assert!(forms[0]["visible"].is_null());
        }
    }
}

#[test]
fn opening_master_prism_distinguishes_edge_visibility_from_a_missing_side() {
    let shape = "prism_ 4,0.07, 0,0,15, a,0,edgeCode, a,0.6,15, 0,0.6,15";
    let edge = |mask| format!("edgeCode=15\nif flag then edgeCode={mask}\n{shape}");
    let drawn = run_in("GSYM", "3DSC", &edge(13)).unwrap();
    assert_eq!(drawn.forms, model(&shape.replace("edgeCode", "15")));
    assert_eq!(drawn.forms.len(), 1);
    assert!(drawn.forms[0].get("no_volume").is_none());
    assert!(drawn.needs.is_empty());
    assert!(drawn.issues.iter().any(|issue| issue.contains("conditional prism edge visibility")));
    for mask in [-1, 5, 901, 4015] {
        assert!(stop(&edge(mask)).contains("dynamic polygon edge"), "{mask}");
    }
}

#[test]
fn opening_master_prism_keeps_the_same_arc_when_only_its_lines_change() {
    let prism = "prism_ 5,0.12, 0,0,15, 2,0,15, 2,1,15, 1,2,edgeCode, 0,1,15";
    let dynamic = |other: i32| format!("hide = 0\nif flag then hide = {}\nedgeCode = 1079 - hide\n{prism}", 1079 - other);
    let drawn = run_in("GSYM", "3DSC", &dynamic(1077)).unwrap();
    assert_eq!(drawn.forms, model(&prism.replace("edgeCode", "1079")));
    assert_ne!(drawn.forms, model(&prism.replace("edgeCode", "79")));
    assert!(drawn.needs.is_empty());
    assert!(drawn.issues.iter().any(|issue| issue.contains("conditional prism edge visibility")));
    for other in [79, 1015, 1071, 2079, 3079, 4079] {
        assert!(stop(&dynamic(other)).contains("dynamic polygon edge"), "{other}");
    }
}

#[test]
fn a_prism_without_its_sides_encloses_nothing() {
    let marked = |script: &str| model(script)[0].get("no_volume").is_some();
    assert!(!marked("prism_ 4, 0.02, 0,0,15, a,0,15, a,a,13, 0,a,15"));
    // A pane shows its two faces alone.
    assert!(marked("prism_ 4, 0.02, 0,0,5, a,0,5, a,a,5, 0,a,5"));
    // A centre is no edge, and neither is the way back to the start.
    assert!(!marked("prism_ 6, 0.02, 0,0,15, a,0,15, a,a,15, a/2,a,900, 0,a,4015, 0,0,-1"));
    assert!(marked("prism_ 6, 0.02, 0,0,15, a,0,15, a,a,15, a/2,a,900, 0,a,3005, 0,0,-1"));
    assert!(!marked("prism 4, 0.02, 0,0, a,0, a,a, 0,a"));
}

#[test]
fn surfaces_between_lines_meet_them() {
    let flat = model("ruled 2, 16, 0, 0, 0, 2, 0, 0, 0, 0, 3, 2, 0, 3");
    near(area(&flat[0]), 6., 1e-9);
    let patch = model("coons 2, 2, 64, 0, 0, 0, 2, 0, 0, 0, 3, 0, 2, 3, 0, 0, 0, 0, 0, 3, 0, 2, 0, 0, 2, 3, 0");
    near(area(&patch[0]), 6., 1e-9);
    let sheet = model("rect a, 2");
    assert_eq!(
        (sheet[0]["from"].clone(), sheet[0]["to"].clone(), sheet[0]["allow_surface"].clone()),
        (json!("0"), json!("0"), json!(true))
    );
}

#[test]
fn a_tube_arm_reaches_from_the_axis_it_leaves() {
    for script in ["armc 1, 0.5, 3, 0, 0, 45", "arme 3, 1, 0.5, 2, 0"] {
        let drawn = run_in("GSYM", "3DSC", script).unwrap();
        assert_eq!(drawn.forms.len(), 1, "{script}");
        assert!(drawn.issues.iter().any(|i| i.starts_with("tube arm")));
    }
}

#[test]
fn a_contour_goes_on_from_its_last_point() {
    let whole = |script: &str| plan(script)[0].clone();
    let expected = whole("poly2_ 4, 1, 0, 0, 1, 2, 0, 1, 2, 3, 1, 0, 3, 1");
    for script in [
        "poly2_ 4, 1, 0, 0, 1, 2, 0, 101, 0, 3, 101, -2, 0, 101",
        "poly2_ 4, 1, 0, 0, 1, 2, 0, 201, 3, 90, 201, 2, 180, 201",
        "poly2_ 5, 1, 0, 0, 1, 2, 0, 1, 2, 3, 1, 0, 3, 1, 0, 0, 701",
    ] {
        let text = |v: &Value| v.to_string().replace("-0\"", "0\"");
        assert_eq!(text(&whole(script)), text(&expected), "{script}");
    }
    let dynamic = whole("poly2_ 4, 1, 0, 0, 1, a, 0, 101, 0, 3, 101, -a, 0, 101");
    assert!(dynamic.to_string().contains("Width"));
}

#[test]
fn only_a_part_that_belongs_in_a_wall_misses_the_wall() {
    let script = "block 1 + wall_thickness, 1, 1";
    assert_eq!(run_in("GSYM", "3DSC", script).unwrap().forms.len(), 1);
    assert!(run_in("RSYM", "3DSC", script).err().unwrap().ends_with("unknown variable wall_thickness"));
}

#[test]
fn part_solid_text_plain_keeps_thickness_style_material_and_local_axes() {
    let (definition, issues) = painted(
        "define style 'Carved' 'IBM Plex Sans', 175, 5, 2\nset style 'Carved'\nmaterial wood\n\
         rotx 90\naddx 0.3\ntext 0.012, 0, 'O'\nblock 1,1,1",
    );
    let forms = definition["forms"].as_array().unwrap();
    assert_eq!(forms.len(), 2, "{issues:?}");
    assert_eq!(coats(&definition), ["Input_wood", "Input_wood"]);
    let text = &forms[0]["inscription"];
    assert_eq!(text["value"], "O");
    assert_eq!(text["height"], "175");
    assert_eq!(text["size_mode"], "model");
    assert_eq!(text["align"], "center");
    assert_eq!(text["valign"], "middle");
    assert_eq!(definition["text_types"][text["text_type"].as_str().unwrap()]["italic"], true);
    assert_eq!(forms[0]["to"], "12");
    assert!(forms[0]["transforms"].as_array().is_some_and(|t| t.len() >= 2));
    assert!(definition["symbols"].as_array().is_none_or(Vec::is_empty));
}

#[test]
fn part_solid_text_numeric_loop_can_leave_letters_flat_and_keep_model_inputs() {
    let forms = model("define style 'Dial' 'IBM Plex Sans', a*75, 5, 0\nstyle 'Dial'\nfor k=1 to 3\ntext 0,0,k\nnext k");
    assert_eq!(forms.len(), 3);
    for (i, form) in forms.iter().enumerate() {
        assert_eq!(form["inscription"]["value"], (i + 1).to_string());
        assert_eq!(form["allow_surface"], true);
        assert_eq!(form["to"], "0");
        assert!(form["inscription"]["height"].as_str().unwrap().contains("Width"));
    }
    let forms = model("text a/2,0,'mark'");
    assert!(forms[0]["to"].as_str().unwrap().contains("Width"));
}

#[test]
fn part_solid_text_master_style_and_scalar_string_survive_assignment() {
    let entry = Entry { path: "Panel.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("1DSC".into(), "define style 'Face' 'IBM Plex Sans', 17, 7, 0\nset style 'Face'".into());
    scripts.by_role.insert("3DSC".into(), "copy=message\ntext 0.01,0,copy".into());
    let mut b = Builder::new();
    b.shared.on = true;
    b.data["name"] = json!("Panel");
    b.vars.insert("string:message".into(), "OPEN".into());
    b.vars.insert("\u{2}input:message".into(), "message\0OPEN".into());
    let mut issues = Vec::new();
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    let object = b.finish().unwrap();
    let text = &object["forms"][0]["inscription"];
    assert_eq!(text["value"], "{Input_message}", "{issues:?} {object}");
    assert_eq!(text["height"], "17");
    assert!(object["parameters"].as_array().unwrap().iter().any(|p| p["name"] == "Input_message" && p["value"] == "OPEN"));
}

#[test]
fn part_solid_text_rich_block_retains_runs_anchor_angle_and_insertion_point() {
    let (object, issues) = painted(
        r#"define style{2} "normal" "IBM Plex Sans", 20, 0
        define style{2} "accent" "IBM Plex Sans", 35, 1
        paragraph "line" 1,0,0,0,1
            style "normal"
            "A"
            style "accent"
            "B"
        endparagraph
        textblock "block" 120,9,30,1,1,1,"line"
        richtext 0.25,0.5,0.008,0,"block""#,
    );
    let body = &object["forms"][0];
    let text = &body["inscription"];
    assert_eq!(body["to"], "8", "{issues:?} {object}");
    assert_eq!(text["at"], json!(["250", "500"]));
    assert_eq!(text["value"], "AB");
    assert_eq!(text["wrap"], "120");
    assert_eq!(text["align"], "right");
    assert_eq!(text["valign"], "bottom");
    assert_eq!(text["angle"], "30");
    assert!(text["runs"].as_array().unwrap().iter().any(|r| r["from"] == 1 && r["bold"] == true && r["size"] == 35.));
}

#[test]
fn part_solid_text_reserved_operands_do_not_invent_new_shapes() {
    let result = run_in("GSYM", "3DSC", "text 0.01,1,'bad'\nblock 1,1,1").unwrap();
    assert_eq!(result.forms.len(), 1);
    assert!(result.issues.iter().any(|s| s.contains("reserved operand")));
}

#[test]
fn what_is_only_shown_does_not_stop_a_script() {
    let forms = model("text 0.1, 0, \"mark\"\nblock 1, 1, 1");
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0]["inscription"]["value"], "mark");
    assert!(forms[1]["profile"].is_array());
    for line in
        ["light 1, 1, 1, 1", "define material \"m\" 2, 1, 0, 0", "toler 0.01", "paragraph \"p\" 1, 0, 0, 0, 1\n\"text\"\nendparagraph"]
    {
        assert_eq!(model(&format!("{line}\nblock 1, 1, 1")).len(), 1, "{line}");
    }
    assert_eq!(model("block 1,\n1, 1,").len(), 1);
}

#[test]
fn the_inputs_choose_a_cell_of_a_list() {
    let wide = |script: &str| model(script)[0]["profile"].to_string();
    // Read: each cell the index may come to, under the test that it does.
    let read = wide("dim x[3]\nx[1] = 1\nx[2] = 2\nx[3] = 3\ni = 1\nif flag then i = 3\nblock x[i], 1, 1");
    assert!(read.contains("if((if(Flag,3,1))=(1),1,3)"), "{read}");
    // An index of its own: any cell there is.
    let any = wide("dim x[2]\nx[1] = 1\nx[2] = 2\nblock x[int(a)], 1, 1");
    assert!(any.contains("rounddown") && any.contains("=(1),1,2)"), "{any}");
    // Written: the cell the index gives is the new one, the others stay.
    let script = "dim x[2]\nx[1] = 5\nx[2] = 6\ni = 1\nif flag then i = 2\nx[i] = 9\n";
    let (first, last) = (wide(&format!("{script}block x[1], 1, 1")), wide(&format!("{script}block x[2], 1, 1")));
    assert!(first.contains("=(1),9,5)") && !first.contains('6'), "{first}");
    assert!(last.contains("=(2),9,6)") && !last.contains('5'), "{last}");
    // A cell of the same value whichever it is needs no test.
    assert_eq!(wide("dim x[2]\nx[1] = 4\nx[2] = 4\ni = 1\nif flag then i = 2\nblock x[i], 1, 1"), wide("block 4, 1, 1"));
    // Entries of a dictionary, as whole ones and by their fields.
    let entries = "dict d\nd.p[1].x = 1\nd.p[2].x = 2\ni = 1\nif flag then i = 2\n";
    for rest in ["block d.p[i].x, 1, 1", "dict e\ne.q = d.p[i]\nblock e.q.x, 1, 1", "d.p[i].x = 2\nblock d.p[1].x, 1, 1"] {
        let found = wide(&format!("{entries}{rest}"));
        assert!(found.contains("if((if(Flag,2,1))=(1),"), "{rest}: {found}");
    }
}

#[test]
fn a_list_is_as_long_as_the_inputs_make_it() {
    let script = "dim x[]\nx[1] = 1\ni = 1\nif flag then i = 2\nx[i] = 3\n";
    let count = |script: &str| model(&format!("{script}for k = 1 to vardim1(x)\nblock 1, 1, x[k]\nnext k"));
    let two = count(script);
    assert_eq!((two.len(), &two[0]["visible"]), (2, &Value::Null));
    assert!(two[1]["visible"].to_string().contains("Flag"), "{}", two[1]);
    // With every cell it may reach there already it is as long as it was, and a cell written for certain counts.
    assert_eq!(count("dim x[]\nx[1] = 1\nx[2] = 1\ni = 1\nif flag then i = 2\nx[i] = 3\n")[1]["visible"], Value::Null);
    assert_eq!(count(&format!("{script}x[3] = 1\n"))[2]["visible"], Value::Null);
}

#[test]
fn a_cutting_shape_may_narrow_to_a_point_or_an_edge() {
    let cut = |shape: &str| {
        let forms = model(&format!("cutform 4, {shape}, 0, 0, 7, a, 0, 7, a, 2, 7, 0, 2, 7\nblock 5, 5, 1\ncutend"));
        let void = forms.iter().find(|f| f["void"] == true).unwrap().clone();
        assert_eq!(void["cuts"], "forms", "{shape}");
        void
    };
    // Half of the way to a point, which is three metres off.
    let point = cut("2, 1 + 2, 2, 1, 2, 1.5");
    assert_eq!((&point["from"], &point["to"]), (&json!("0"), &json!("1000")), "{point}");
    assert_eq!(point["top"][0]["start"], json!(["1000", "500"]), "{point}");
    assert!(point["top"][0]["end"].to_string().contains("Width"));
    // An arch narrows to a smaller one, however wide it is.
    let arch = "cutform 5, 2, 1 + 2, 0, 0, 2, 1, -a, 0, 7, -a, 1, 7, 0, 1, 907, a, 1, 3007, a, 0, 7\nblock 5, 5, 1\ncutend";
    let forms = model(arch);
    let [low, high] = ["sketch", "top"].map(|key| forms.iter().find(|f| f["void"] == true).unwrap()[key].clone());
    assert_eq!(low.as_array().map(Vec::len), Some(5), "{low}");
    for ring in [&low, &high] {
        assert_eq!([&ring[1]["turn"], &ring[2]["turn"]], [&json!(-90.), &json!(-90.)], "{ring}");
    }
    let over = low[2]["start"][1].as_str().unwrap();
    assert_eq!(algebra::together(over, -1., "((1)+((Width / 1000)))*(1000)"), Some(0.), "{over}");
    assert!(stop(&arch.replacen("2, 1 + 2", "3, 1 + 2", 1)).ends_with("tapered cutting shape"));
    // To an edge along the Y axis: only X narrows.
    let edge = cut("3, 1 + 2, 0.5, 1, 2, 1");
    assert_eq!(edge["top"][0]["start"], json!(["250", "0"]), "{edge}");
    // All the way it ends just short of nothing.
    assert_eq!(cut("2, 1 + 2, 0.5, 1, 2, 0")["to"], "1999.8");
    // The other way from there it has no end, and only widens.
    let open = cut("2, 1 + 2 + 16, 0, 0, 2, 1");
    assert_eq!((&open["from"], &open["to"], &open["sketch"][1]["end"][1]), (&json!("-10000"), &json!("1000"), &json!("12000")), "{open}");
    let down = cut("2, 1 + 2 + 16, 0, 0, -2, 1");
    assert_eq!((&down["from"], &down["to"], &down["top"][1]["end"][1]), (&json!("-1000"), &json!("10000"), &json!("12000")), "{down}");
    assert!(
        stop("cutform 4, 2, 1 + 2, 0, 0, 1, 2, 0, 0, 7, a, 0, 7, a, 2, 7, 0, 2, 7\nblock 5, 5, 1\ncutend")
            .ends_with("invalid cutting shape")
    );
}

#[test]
fn the_inputs_choose_how_often_a_loop_goes_round() {
    let seen = |script: &str| -> Vec<(String, String)> {
        let text = |v: &Value| v.as_str().unwrap_or("").to_owned();
        model(script).iter().map(|f| (text(&f["to"]), text(&f["visible"]))).collect()
    };
    let shown = |to: &str, test: &str| (to.to_owned(), test.to_owned());
    // From one of two starts, down to one of two ends, and past both.
    let from = seen("n = 2\nif flag then n = 1\nfor i = n to 3\nblock 1, 1, i\nnext i");
    assert_eq!(from, [shown("1000", "(if(Flag,1,2))<=(1)"), shown("2000", ""), shown("3000", "")]);
    let down = seen("n = 2\nif flag then n = 1\nfor i = 3 to n step -1\nblock 1, 1, i\nnext i");
    assert_eq!(down, [shown("3000", ""), shown("2000", ""), shown("1000", "(if(Flag,1,2))<=(1)")]);
    let after = seen("n = 0\nif flag then n = 2\nfor i = 1 to n\nnext i\nblock 1, 1, i");
    assert_eq!(after, [shown("max(0,(max((if(Flag,2,0))+(1),1))*1000)", "")]);
    // As many as the list has.
    let script = "dim x[]\nx[1] = 1\nif flag then x[2] = 2\nfor k = 1 to vardim1(x)\nblock 1, 1, x[k]\nnext k";
    assert_eq!(seen(script).len(), 2);
    assert_eq!(seen(script)[0].1, "");
    assert!(seen(script)[1].1.contains("Flag"));
}

#[test]
fn bounded_group_difference_reuses_a_finite_trim_instead_of_expanding_all_holes() {
    let mut setup = String::from("group \"frame\"\nblock 3, 2, 2\nendgroup\ngroup \"blades\"\n");
    for i in 0..12 {
        setup.push_str(&format!("addx {i} * 0.2\nblock 0.1,1,1\ndel 1\n"));
    }
    setup.push_str("endgroup\ngroup \"slot\"\naddz 0.2\nblock 3,2,0.3\ndel 1\nendgroup\n");
    setup.push_str("placegroup subgroup(\"frame\",subgroup(\"blades\",\"slot\"))");
    let mut forms = model(&setup);
    cut::settle(&mut forms);
    assert_eq!(forms.len(), 14);
    let slot = &forms[13];
    assert!(slot.get("reach").is_none());
    assert_eq!(slot["void"], true);
    for blade in &forms[1..13] {
        assert_eq!(blade["cut_groups"][0], forms[0]["group"]);
        assert!(slot["cut_groups"].as_array().unwrap().contains(&blade["group"]));
    }
}

#[test]
fn bounded_group_difference_preserves_the_inside_of_each_trimmed_blade() {
    let mut forms = model(
        "group 'panel'\nblock 3,2,2\nendgroup\ngroup 'tools'\n\
         cutform 4,1,1+2+32,0,0,1,1,0,0,7,1,0,7,1,1,7,0,1,7\n\
         block 0.1,2,2\naddx 0.5\nblock 0.1,2,2\ndel 1\ncutend\nendgroup\n\
         placegroup subgroup('panel','tools')",
    );
    cut::settle(&mut forms);
    assert_eq!(forms.len(), 4);
    assert_eq!(forms[3]["inside"], true);
    for blade in &forms[1..3] {
        assert_eq!(blade["void"], true);
        assert!(blade["inside"].is_null());
        assert_eq!(blade["cut_groups"][0], forms[0]["group"]);
        assert!(forms[3]["cut_groups"].as_array().unwrap().contains(&blade["group"]));
    }
}

#[test]
fn bounded_group_difference_keeps_each_body_and_its_original_cutting_planes_once() {
    let mut setup = String::from("group \"frame\"\nblock 3, 2, 2\nendgroup\ngroup \"openings\"\ncutplane 1,1,1,0\n");
    for i in 0..12 {
        setup.push_str(&format!("addx {i} * 0.2\nblock 0.1,1,1\ndel 1\n"));
    }
    setup.push_str("cutend\nendgroup\nplacegroup subgroup(\"frame\",\"openings\")");
    let mut forms = model(&setup);
    assert_eq!(forms.len(), 14);
    cut::settle(&mut forms);
    let groups = forms[13]["cut_groups"].as_array().unwrap();
    assert_eq!(forms[13]["void"], true);
    assert!(forms[13]["reach"].is_string());
    assert!(forms[0].get("void").is_none());
    assert!(forms[0]["group"].is_string());
    for form in &forms[1..13] {
        assert_eq!(form["cut_groups"][0], forms[0]["group"]);
        assert_eq!(form["void"], true);
        assert_eq!(form["cuts"], "forms");
        assert!(groups.contains(&form["group"]));
        assert!(form.get("material").is_none());
    }
}

#[test]
fn branch_record_coordinates_follow_complementary_choices() {
    let source = "
        dict point, base, edges
        base.x = a
        base.y = 3
        edges.item[1].corner.x = 2
        edges.item[1].corner.y = 4
        useBase = 0
        useEdge = 0
        if flag then
            useBase = 1
        else
            useEdge = 1
        endif
        if useBase then
            point.start.x = base.x
            point.start.y = base.y
    ";
    let finish = "
            point.start.x = edges.item[1].corner.x
            point.start.y = edges.item[1].corner.y
        endif
        block point.start.x, point.start.y, 1
    ";
    let separate = model(&format!("{source}endif\nif useEdge then\n{finish}"));
    let together = model(&format!("{source}else\n{finish}"));
    assert_eq!(separate, together);
    let dimensions = separate[0]["profile"].to_string();
    assert!(dimensions.contains("Width") && dimensions.contains("Flag"), "{dimensions}");
}

#[test]
fn branch_record_coordinates_keep_noncomplementary_writes_in_order() {
    for other in ["flag", "flag & (a > 1)", "not(flag) & (a > 1)", "not(flag) | (a > 1)"] {
        let start = format!("dict p\np.corner.x = 4\nsecond = {other}\nif flag then p.corner.x = 2\n");
        let end = "if second then p.corner.x = 3\nblock p.corner.x, 1, 1";
        let expected = model(&format!("{start}unrelated = 1\n{end}"));
        assert_eq!(model(&format!("{start}{end}")), expected, "{other}");
    }
}

#[test]
fn branch_group_results_already_placed_do_not_replay_the_view() {
    let script = r#"
        group "first"
            block 1,1,1
        endgroup
        group "second"
            block 2,1,1
        endgroup
        if flag then
            pieces = addgroup("first","second")
            placegroup pieces
            killgroup pieces
        else
            pieces = addgroup("second","first")
            placegroup pieces
            killgroup pieces
        endif
        block 3,1,1"#;
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let arms: Vec<_> = drawn.forms.iter().map(|f| f["visible"].as_str()).collect();
    assert_eq!(arms, [Some("Flag"), Some("Flag"), Some("not(Flag)"), Some("not(Flag)"), None]);
    assert_eq!(drawn.forms[0]["profile"], drawn.forms[3]["profile"]);
    assert_ne!(drawn.forms[0]["profile"], drawn.forms[1]["profile"]);
}

#[test]
fn branch_group_results_still_resolve_the_choice_if_read_after_joining() {
    let forms = model(
        r#"
        group "left"
            block 1,1,1
        endgroup
        group "right"
            block 2,1,1
        endgroup
        if flag then
            parts = addgroup("left","left")
        else
            parts = addgroup("right","right")
        endif
        placegroup parts"#,
    );
    assert_eq!(forms.len(), 4, "{forms:?}");
    assert!(forms[..2].iter().all(|f| f["visible"] == "Flag"));
    assert!(forms[2..].iter().all(|f| f["visible"] == "not(Flag)"));
    assert_ne!(forms[0]["profile"], forms[2]["profile"]);
}

#[test]
fn conditional_cuts_retry_the_unresolved_profile_before_fixing_the_opening() {
    let entry = Entry { path: "Panel.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let draw = |vertices: &str, replay: bool| {
        let (mut b, mut issues) = (Builder::new(), Vec::new());
        b.shared.on = true;
        for (var, input) in [("outer", "Opening"), ("inner", "Detail")] {
            b.input(input, "yesno", json!(true)).unwrap();
            b.vars.insert(var.into(), input.into());
        }
        b.input("Count", "integer", json!(4)).unwrap();
        b.vars.insert("vertices".into(), vertices.into());
        // The two arms have different first cuts. A plain conditional
        // suffix would join directly and no longer exercise replay.
        let other = if replay { "else\ncutplane" } else { "" };
        let close = if replay { "if not(inner) then cutend" } else { "" };
        let script = format!(
            "if outer then
            if inner then
                cutpolya 4,0,0, 0.2,0.2,7, 0.4,0.2,7, 0.4,0.4,7, 0.2,0.4,7
                cutpolya 4,0,0, 0.6,0.6,7, 0.8,0.6,7, 0.8,0.8,7, 0.6,0.8,7
            {other}
            endif
            {close}
        endif
        prism vertices,1, 0,0, 1,0, 1,1, 0,1
        if outer then
            if inner then
                cutend
                cutend
            endif
        endif"
        );
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script);
        let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
        (b, attempt.stopped[0])
    };
    let (direct, stopped) = draw("4", false);
    assert!(!stopped);
    let run = |vertices: &str| draw(vertices, true);
    let (b, stopped) = run("Count");
    assert!(stopped);
    assert_eq!(b.structural(), ["Count"]);
    assert!(b.needs.borrow().iter().any(|need| need.formula == "Detail"));

    let (b, stopped) = run("4");
    assert!(!stopped);
    let forms = b.data["forms"].as_array().unwrap();
    let cuts: Vec<_> = forms.iter().filter(|f| f["cut_groups"].is_array()).collect();
    assert_eq!(cuts.len(), 2);
    for variant in [&b, &direct] {
        let cuts = variant.data["forms"].as_array().unwrap().iter().filter(|f| f["cut_groups"].is_array()).collect::<Vec<_>>();
        assert_eq!(cuts.len(), 2);
        for cut in cuts {
            let inputs = variant.shared.reads(vec![cut["visible"].as_str().unwrap()]);
            assert!(inputs.contains("Opening") && inputs.contains("Detail"), "{cut}");
        }
    }

    // A literal count at odds with the coordinate list is still rejected.
    let (b, stopped) = run("5");
    assert!(stopped);
    assert_eq!(b.structural(), ["Detail"]);
}

#[test]
fn sliding_cutplane_matches_axis_direction_and_the_distinct_zero_case() {
    let cut = |fields: &str| model(&format!("cutplane {fields}\nblock 1,1,1\ncutend"));
    for (fields, plane) in [("a,0", "yz"), ("0,a", "xz")] {
        let made = cut(fields);
        let [solid, pos, neg, zero] = made.as_slice() else { panic!("{made:?}") };
        for tool in &made[1..] {
            assert_eq!(tool["cut_groups"], json!([solid["group"]]));
        }
        assert_eq!(pos["plane"], plane);
        assert_eq!(neg["plane"], plane);
        assert_eq!(pos["reach"], "above");
        assert_eq!(neg["reach"], "below");
        assert!(pos["from"].as_str().unwrap().contains("Width"));
        assert_eq!(pos["from"], neg["to"]);
        let (gt, lt) = (pos["visible"].as_str().unwrap(), neg["visible"].as_str().unwrap());
        assert!(gt.ends_with(">(0)") && lt.ends_with("<(0)"));
        assert_eq!(zero["visible"], format!("not(or({gt},{lt}))"));
        let mut through_origin = zero.clone();
        through_origin.as_object_mut().unwrap().remove("visible");
        assert_eq!(through_origin, cut("0,0")[1]);
    }
}

#[test]
fn sliding_cutplane_follows_a_guarded_turn_and_closes_all_sides_once() {
    let drawn = run_in(
        "GSYM",
        "3DSC",
        "if flag then
            rotz -a*30
            cutplane a*cos(a*30),0
            del 1
        else
            cutplane 1,0
        endif
        block 2,1,1
        cutend
        block 1,1,1",
    )
    .unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = drawn.forms;
    assert_eq!(forms.len(), 6);
    for tool in &forms[1..4] {
        assert!(tool["visible"].as_str().unwrap().contains("Flag"));
        assert!(tool["transforms"].to_string().contains("Width"));
        assert_eq!(tool["cut_groups"], json!([forms[0]["group"]]));
    }
    assert!(forms[1]["from"].as_str().unwrap().contains("cos("));
    assert_eq!(forms[4]["visible"], "not(Flag)");
    assert!(forms[5]["group"].is_null());
}

#[test]
fn sliding_cutplane_does_not_change_other_signatures_or_guess_a_slope() {
    for fields in ["a,1", "a,a", "a,0,0"] {
        assert!(stop(&format!("cutplane {fields}")).ends_with("dynamic cutting plane"));
    }
    let angle = model("cutplane{2} a,0\nblock 1,1,1\ncutend");
    assert_eq!(angle.len(), 2);
    assert!(angle[1]["transforms"].to_string().contains("Width"));
    assert_eq!(model("cutplane -1,0\nblock 1,1,1\ncutend")[1]["reach"], "below");
}

#[test]
fn branch_cut_pair_adjacent_closures_pop_in_stack_order_without_replaying_the_view() {
    let script = "block 1,1,1
        if flag then cutplane 1,0
        block 2,2,2
        if a > 0.4 then cutplane 0,1
        block 3,3,3
        if flag then cutend
        if a > 0.4 then cutend
        block 4,4,4";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = drawn.forms;
    assert_eq!(forms.len(), 6);
    assert!(forms[0]["group"].is_null() && forms[5]["group"].is_null());
    assert_eq!(forms[3]["cut_groups"], json!([forms[2]["group"]]));
    assert_eq!(forms[4]["cut_groups"], json!([forms[1]["group"], forms[2]["group"]]));
    assert!(forms[3]["visible"].as_str().unwrap().contains("Width"));
    assert!(forms[4]["visible"].as_str().unwrap().contains("Flag"));
}

#[test]
fn branch_cut_pair_adjacent_closures_require_both_original_tests_and_no_intervening_body() {
    for between in ["block 3,3,3\nif a > 0.4 then cutend", "if a > 0.7 then cutend"] {
        let script = format!(
            "if flag then cutplane 1,0
            if a > 0.4 then cutplane 0,1
            block 1,1,1
            if flag then cutend
            {between}
            block 2,2,2"
        );
        let drawn = run_in("GSYM", "3DSC", &script).unwrap();
        assert!(!drawn.needs.is_empty());
    }
}

#[test]
fn branch_cut_pair_keeps_multiple_planes_on_the_same_arm() {
    let script = "block 1,1,1
        if flag then
            cutplane 1,0
            cutplane 0,1
            cutplane 1,1,1,0
        endif
        block 2,2,2
        if flag and 1 then
            cutend
            cutend
            cutend
        endif
        block 3,3,3";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = drawn.forms;
    assert_eq!(forms.len(), 6);
    assert!(forms[0]["group"].is_null() && forms[5]["group"].is_null());
    for void in &forms[2..5] {
        assert_eq!(void["cut_groups"], json!([forms[1]["group"]]));
        assert!(void["visible"].as_str().unwrap().contains("Flag"));
    }
}

#[test]
fn branch_cut_pair_closes_the_proven_count_of_nested_planes() {
    let script = "n = 0
        if flag then
            if a > 0.5 then
                cutplane 1,0
                n = n + 1
            endif
            cutplane 0,1
            n = n + 1
        endif
        block 2,2,2
        for i = 1 to n
            cutend
        next i
        block 3,3,3";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = drawn.forms;
    assert_eq!(forms.len(), 4);
    assert!(forms[3]["group"].is_null());
    for void in &forms[1..3] {
        assert_eq!(void["cut_groups"], json!([forms[0]["group"]]));
        assert!(void["visible"].as_str().unwrap().contains("Flag"));
    }
    assert!(forms[2]["visible"].as_str().unwrap().contains("Width"));
}

#[test]
fn branch_cut_pair_repeated_closures_end_before_the_next_body() {
    let script = "n = 1
        if flag then n = 2
        edgekind = 1
        if a > 0.5 then edgekind = 2
        straight = 2
        block 1,1,1
        for i = 1 to n
            cutplane 1,0
            if n = 2 and edgekind = straight then cutplane 0,1
        next i
        block 2,2,2
        for j = 1 to n
            cutend
            if n = 2 and edgekind = straight then cutend
        next j
        block j,3,3";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = drawn.forms;
    assert_eq!(forms.len(), 7);
    assert!(forms[0]["group"].is_null() && forms[6]["group"].is_null());
    for void in &forms[2..6] {
        assert_eq!(void["cut_groups"], json!([forms[1]["group"]]));
    }
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    for (guard, expected) in [("not(Flag)", 1.), ("and(Flag,((Width / 1000))>(0.5))", 4.), ("and(Flag,not(((Width / 1000))>(0.5)))", 2.)] {
        let under = Some(guard.to_string());
        let count = forms[2..6].iter().map(|void| settled(&shared, &under, void["visible"].as_str().unwrap_or("1")).unwrap());
        assert_eq!(count.sum::<f64>(), expected, "{guard}");
    }
    let mut last = Vec::new();
    texts(&forms[6], &mut last);
    assert!(shared.reads(last).contains("Flag"));
}

#[test]
fn branch_cut_pair_keeps_only_the_solids_between_matching_guards() {
    let script = "block 1,1,1
        if a > 0.3 then
            rotx 90
            cutpolya 4,0,0, 0,0,7, a,0,7, a,1,7, 0,1,7
            del 1
        endif
        block 2,2,2
        if a > 0.3 then cutend
        block 3,3,3";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    let forms = &drawn.forms;
    assert_eq!(forms.len(), 4, "{forms:?}");
    assert!(forms[0]["group"].is_null() && forms[3]["group"].is_null());
    assert!(forms[1]["visible"].is_null() && forms[1]["group"].is_string());
    assert_eq!(forms[2]["cut_groups"], json!([forms[1]["group"]]));
    assert_eq!(forms[2]["reach"], "through");
    assert!(forms[2]["visible"].as_str().is_some_and(|s| s.contains("Width")));
}

#[test]
fn branch_cut_pair_cannot_take_a_different_guard_or_pop_an_inherited_cut() {
    let script = "cutplane
        if flag then
            cutplane
        endif
        block 1,1,1
        if a > 0.4 then cutend
        block 2,2,2
        cutend";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    // Different conditions can select different stack depths. Retain the
    // ordinary replay instead of closing a cut for the other branch.
    assert!(!drawn.needs.is_empty());
    assert!(drawn.forms.iter().any(|f| f["void"] == true));
}

#[test]
fn groups_have_in_common_what_native_voids_leave() {
    let group = |name: &str, body: &str| format!("group \"{name}\"\n{body}\nendgroup\n");
    let (a, c) = (group("a", "block 2, 2, 2"), group("c", "block 1, 1, 1\naddx 5\nblock 1, 1, 1\ndel 1"));
    let holed = group("c", "cutplane 1, 1, 1, 0\nblock 1, 1, 1\ncutend");
    let made = |setup: &str, expression: &str| model(&format!("{setup}placegroup {expression}"));
    let count = |forms: &[Value], key: &str| forms.iter().filter(|f| f.get(key).is_some()).count();
    // A pane that counts only by area can also be used as a cutting tool.
    let pane = group("pane", "prism_ 4, 0.02, 0,0,5, a,0,5, a,a,5, 0,a,5");
    let cut = made(&format!("{a}{pane}"), "subgroup(\"a\", \"pane\")");
    assert_eq!(count(&cut, "void"), 1);
    assert_eq!(count(&cut, "no_volume"), 0);
    // One copy for each body it is to share, which leaves only what is inside of it.
    let common = made(&format!("{a}{c}"), "isectgroup(\"a\", \"c\")");
    assert_eq!((common.len(), count(&common, "void"), count(&common, "inside")), (4, 2, 2));
    assert_ne!(common[1]["cut_groups"], common[3]["cut_groups"]);
    // The voids of what it shares cut it too.
    let less = made(&format!("{a}{holed}"), "isectgroup(\"a\", \"c\")");
    assert_eq!((less.len(), count(&less, "void"), count(&less, "inside")), (3, 2, 1));
    // Less a cut body: without the whole of it, and with what was cut off it.
    let rest = made(&format!("{a}{holed}"), "subgroup(\"a\", \"c\")");
    assert_eq!((rest.len(), count(&rest, "void"), count(&rest, "inside")), (5, 3, 2));
    // A shape that leaves what it encloses, and one that is there for some inputs alone.
    let shape = model("cutform 4, 1, 1 + 2 + 32, 0, 0, 1, 1, 0, 0, 7, 1, 0, 7, 1, 1, 7, 0, 1, 7\nblock 2, 2, 2\ncutend");
    assert_eq!(count(&shape, "inside"), 1);
    let some = format!("{a}group \"c\"\nif flag then\nblock 1, 1, 1\nendif\nendgroup\n");
    assert_eq!(made(&some, "isectgroup(\"a\", \"c\")")[0]["visible"], "Flag");
}

#[test]
fn plan_marker_nested_axes_only_read_intersection_coordinates_in_the_selected_branch() {
    // At the default width the denominator vanishes. The flag selects the first
    // arm, which doesn't need the intersection. Both arms can reach the same axes.
    let marks = plan(
        r#"if flag then
            rot2 45
        else
            cross = 1 / (a - 1)
            if cross > 0 then
                rot2 90
            else
                rot2 45
            endif
        endif
        line2 0,0,1,0"#,
    );
    assert_eq!(marks.len(), 2, "{marks:?}");
    for mark in &marks {
        let condition = mark["visible"].as_str().unwrap();
        assert!(condition.contains("and(not(Flag),"), "{condition}");
        assert!(condition.contains("Width"), "{condition}");
    }
}

#[test]
fn a_branch_knows_what_its_test_says_of_other_formulas() {
    let shared = Shared::default();
    let known = |test: &str, formula: &str| cases::settled(&shared, &Some(test.to_owned()), formula);
    assert_eq!(known("(Width)>(2)", "(1)+((Width)>(1))"), Some(2.));
    assert_eq!(known("(Width)>(2)", "((Width)*(1000))<=(2000)"), Some(0.));
    assert_eq!(known("(Width)>(2)", "(Width)>(3)"), None);
    assert_eq!(known("and((Rows)=(3),not(Flag))", "if(or(Flag,(Rows)<(2)),7,(Rows)>(2))"), Some(1.));
    assert_eq!(known("(Width)>(Depth)", "((Depth)-(Width))>=(0)"), Some(0.));
    assert_eq!(known("Flag", "(Width)>(2)"), None);
    assert_eq!(known("(Width)>(2)", "Width"), None);
    assert_eq!(known("(Rows)=(3)", "(Rows)*(2)"), None);
    // A choice between two is never a third, whatever the inputs.
    assert_eq!(cases::settled(&shared, &None, "(if((Width)>(2),1,5))=(7)"), Some(0.));
    assert_eq!(known("Flag", "if((Width)>(2),4,4)"), Some(4.));
    // One kept in bounds never gets past them, whatever is made of it.
    let kept = "if(((Width / 1000))<(0.2),0.2,(Width / 1000))";
    assert_eq!(cases::settled(&shared, &None, &format!("(({kept})/(2))<(0.0001)")), Some(0.));
    assert_eq!(cases::settled(&shared, &None, &format!("if((max({kept},1))>(0.5),3,Width)")), Some(3.));
    assert_eq!(cases::settled(&shared, &None, &format!("((0)-({kept}))>=(0)")), Some(0.));
    assert_eq!(cases::settled(&shared, &None, "(1)/(if((Width)>(3),3,Width))=(0)"), None);
    for open in [format!("(({kept})/(2))<(0.2)"), "(if((Width)<(3),Width,3))>(1)".into(), "(if((Width)<(3),Depth,3))<(1)".into()] {
        assert_eq!(cases::settled(&shared, &None, &open), None, "{open}");
    }
    let bent = format!("(sqrt((({kept})+(1))^(2)))-(0.5)");
    assert_eq!(cases::settled(&shared, &None, &format!("(abs({bent}))>(0.001)")), Some(1.));
    // The same length by two ways is one length.
    let same = "(sqrt(((((Width)/(2))+((Width)/(2)))-(0.1))^(2)))";
    assert_eq!(algebra::together(same, -1., "sqrt(((Width)+(-0.1))^(2))"), Some(0.));
    assert_eq!(algebra::together(same, -1., "sqrt(((Width)+(0.1))^(2))"), None);
    let shapes = model("shape = 2\nif a < 1 then shape = 1\nif shape = 7 then\nsphere a / 0\nendif\nblock 2, 1, 1");
    assert_eq!(shapes, model("block 2, 1, 1"));
    // As many axes to take back as the inputs moved.
    let steps = model("n = 1 + (a > 2)\nfor i = 1 to n\naddx 1\nblock 1, 1, 1\nnext i\ndel n\nblock 2, 1, 1");
    let whole = model("block 2, 1, 1");
    assert_eq!((steps.len(), &steps[2]), (3, &whole[0]));
    let counted = model("if flag then addx 1\ndel ntr()\nblock 2, 1, 1");
    assert_eq!(counted, whole);
    // An arm that cannot be is no part of the object.
    let arms = model("if flag then\nblock 2, 1, 1\nif not(flag) then\nsphere a / 0\nendif\nendif");
    assert_eq!(arms.len(), 1);
    // The script is over where a subroutine at its end is.
    assert_eq!(model("gosub \"draw\"\nblock 1, 1, 1\nend\n\"draw\":\nblock 2, 1, 1"), whole);
}

#[test]
fn plan_text_array_fields_keep_a_dynamic_row_count() {
    let labels = plan("for i=0 to int(a)-1\ntext2 i*0.1,0,i+1\nnext i");
    assert_eq!(labels.len(), 1);
    let mark = &labels[0];
    assert!(mark["repeat"][0][0].as_str().unwrap().contains("Width"));
    assert_eq!(mark["repeat"][0][1], "100");
    let name = mark["text"]["value"].as_str().unwrap().trim_matches(['{', '}']);
    assert_eq!(mark["text"]["overrides"]["series"][name], json!(["1", "1"]));
    assert!(!mark.to_string().contains("Loop_"));
}

#[test]
fn a_loop_as_long_as_the_inputs_say_is_an_array() {
    let text = |v: &Value| v.as_str().map_or_else(|| v.to_string(), str::to_owned);
    let row = |form: &Value| form["repeat"][0].as_array().map(|row| row.iter().map(&text).collect::<Vec<_>>()).unwrap_or_default();
    // Seats side by side, as many as the width takes.
    let made = model("n = int(a / 0.5)\nfor i = 1 to n\naddx 0.5 * (i - 1)\nblock 0.4, 1, 1\ndel 1\nnext i\nblock n, 1, 1");
    assert_eq!(made.len(), 2);
    let seat = row(&made[0]);
    assert_eq!(&seat[1..], ["500", "0", "0"]);
    assert!(seat[0].starts_with("max(1,min(256,") && seat[0].contains("Width"), "{}", seat[0]);
    assert!(text(&made[0]["visible"]).contains("Width"));
    assert_eq!(made[0]["profile"], model("block 0.4, 1, 1")[0]["profile"]);
    assert!(made[1].get("repeat").is_none());
    // A step the inputs size, upwards on a plane that stands, and what counts along.
    let up =
        model("n = int(a / 0.5)\nk = 7\nfor i = 1 to n\nk = k + 2\naddz i * a / n\nrotx 90\nblock 0.4, 1, 1\ndel 2\nnext i\nblock k, i, 1");
    assert_eq!((row(&up[0])[1].as_str(), row(&up[0])[2].as_str()), ("0", "0"));
    assert!(row(&up[0])[0].starts_with("if(abs(") && row(&up[0])[3].contains("Width"), "{:?}", row(&up[0]));
    let sides = up[1]["profile"].to_string();
    assert!(sides.contains("if(") && !sides.contains("Loop_"), "{sides}");
    // Turned by an input, each moves along the object's own axes.
    let turned = model("for i = 1 to int(a / 0.5)\naddx i\nroty a * 10\nblock 0.4, 1, 1\ndel 2\nnext i");
    assert_eq!(&row(&turned[0])[1..], ["1000", "0", "0"]);
    let about = model("addx 3\nroty a * 10\nfor i = 1 to int(a / 0.5)\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    let far = row(&about[0]);
    assert!(far[1].contains("cos(") && far[3].contains("sin(") && far[2] == "0", "{far:?}");
    let wide = model("mulx a\nfor i = 1 to int(a / 0.5)\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    assert!(row(&wide[0])[1].contains("Width"), "{:?}", row(&wide[0]));
    // One of a few starts is as good, and a loop that never goes round draws nothing.
    let from = model("k = 2\nif flag then k = 1\nfor i = k to int(a / 0.5) + 1\naddx i\nblock 0.4, 1, 1\ndel 1\nnext i");
    assert_eq!((from.len(), row(&from[0]).len(), row(&from[1])[1].as_str()), (2, 0, "1000"));
    assert!(text(&from[0]["visible"]).contains("Flag"));
    // The same on the plan.
    let marks = plan(
        "n = int(a / 0.5)\nfor i = 1 to n\nadd2 a / n * (i - 1), 0\nline2 0, 0, 0, 1\ncircle2 0.2, 0.5, 0.1\ndel 1\nnext i\nline2 0, 0, 1, 1",
    );
    assert_eq!(marks.len(), 3);
    assert_eq!((marks[0]["line"].clone(), marks[1]["arc"]["centre"].clone()), (json!([["0", "0"], ["0", "1000"]]), json!(["200", "500"])));
    for mark in &marks[..2] {
        let step = row(mark);
        assert!(step.len() == 3 && step[1].contains("Width") && step[2] == "0" && step[0].starts_with("if(abs("), "{step:?}");
    }
    assert!(marks[2].get("repeat").is_none());
    // What no straight line says is up to the inputs still.
    for body in ["addx i * i", "addx 1 / i", "addx i * a * i", "addx sin(i)", "if i = 1 then addx 1 else addx i"] {
        let script = format!("for i = 1 to int(a / 0.5)\n{body}\nblock 0.4, 1, 1\ndel 1\nnext i");
        assert!(stop(&script).ends_with("dynamic loop bound"), "{body}: {}", stop(&script));
    }
    for body in ["block i, 1, 1", "block 1, 1, 1\naddx 1", "k = k * 2\nblock k, 1, 1", "k = i - k\nblock 1, 1, k"] {
        let script = format!("k = 1\nfor i = 1 to int(a / 0.5)\n{body}\nnext i");
        assert!(stop(&script).ends_with("dynamic loop bound"), "{body}: {}", stop(&script));
    }
}

/// A part with the surfaces `wood` and `metal`, as the object its model script makes.
fn painted(script: &str) -> (Value, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    for (name, index) in [("wood", "12"), ("metal", "45")] {
        scripts.constant(name.into(), index.into()).unwrap();
        scripts.named.insert(name.into(), source::MATERIAL);
    }
    scripts.by_role.insert("3DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Part");
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.values.extend(scripts.constants.clone());
    b.attributes(&scripts);
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap(), issues)
}

/// The material of each body, a choice among several as its formula.
fn coats(object: &Value) -> Vec<String> {
    let locals = object["locals"].as_array().cloned().unwrap_or_default();
    let choice = |name: &str| {
        let local = locals.iter().find(|local| local["name"] == name)?;
        assert_eq!(local["kind"], "material", "{local}");
        local["formula"].as_str().map(str::to_owned)
    };
    let own = |form: &Value| form["material"].as_str().map(|name| choice(name).unwrap_or_else(|| name.to_owned())).unwrap();
    object["forms"].as_array().unwrap().iter().map(own).collect()
}

#[test]
fn part_material_local_rgb_and_transparency_follow_the_selected_definition() {
    let (definition, issues) = painted(
        "define material \"First\" 1, 0.1, 0.2, 0.3, 0, 0, 0, 0.4, 0, 0\n\
         define material \"Second\" 2, 1, 0, 0\n\
         material \"First\"\nblock 1,1,1\n\
         n=ind(material,\"Second\")\nmaterial n\nblock 1,1,1\n\
         material wood\nblock 1,1,1",
    );
    assert_eq!(coats(&definition), ["", "", "Input_wood"]);
    let forms = &definition["forms"];
    assert_eq!(forms[0]["tint"]["rgb"], json!([0.1, 0.2, 0.3]));
    assert_eq!(forms[0]["tint"]["transparency"], 0.4);
    assert_eq!(forms[1]["tint"]["rgb"], json!([1.0, 0.0, 0.0]));
    assert!(forms[2].get("tint").is_none());
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
}

#[test]
fn part_material_chosen_name_keeps_live_local_colours_and_transparency() {
    let (definition, issues) = painted(
        "define material \"Pale\" 1, 0.8, 0.5, 0.3, 0, 0, 0, 0.25, 0, 0\n\
         define material \"Dark\" 2, 0.1, 0.5, 0.6\n\
         coating = \"pale\"\nif flag then coating = \"DARK\"\nmaterial coating\nblock 1,1,1\nmaterial metal\nblock 1,1,1",
    );
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
    let tint = &definition["forms"][0]["tint"];
    assert_eq!(tint["rgb"], json!(["if(Flag,0.1,0.8)", 0.5, "if(Flag,0.6,0.3)"]));
    assert_eq!(tint["transparency"], "if(Flag,0,0.25)");
    assert_eq!(definition["forms"][1]["material"], "Input_metal");
    assert!(definition["forms"][1].get("tint").is_none());
    assert!(!definition.to_string().contains("inline:"));
}

#[test]
fn part_material_chosen_name_is_defined_in_the_arm_that_selects_it() {
    let (definition, issues) = painted(
        "if flag then\n\
         define material \"Front\" 2, 1, 0, 0\nfinish = \"Front\"\nelse\n\
         define material \"Back\" 2, 0, 1, 0\nfinish = \"Back\"\nendif\nmaterial finish\nblock 1,1,1",
    );
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
    assert_eq!(definition["forms"][0]["tint"]["rgb"], json!(["if(Flag,1,0)", "if(Flag,0,1)", 0.0]));
}

#[test]
fn part_picture_keeps_the_texture_of_each_local_material_despite_identical_colours() {
    let panel = |mask: i32, file: &str, section: &str, redefine: &str| {
        let entry = Entry {
            path: "Panel.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        scripts.scalar("finish_id", "integer", 7.).unwrap();
        scripts.by_role.insert("VLSC".into(), "values 'finish_id' 3, 7".into());
        scripts.by_role.insert(
            section.into(),
            format!(
                r#"
            define texture "a" "blue", 0.6, 1, 0, 0
            define material "First" 22, 0.5, 0.4, 0, -1, -1, ind(texture, "a")
            define texture "b" "{file}", 2, 0.5, {mask}, 0
            define material "Second" 20, 0.5, 0.4, 0, 0.4,0.2,0,0,0,0,1,1,1,0,0,0,0,-1,-1,ind(texture,"b")
            {redefine}
        "#
            ),
        );
        scripts.by_role.entry("3DSC".into()).or_default().push_str(
            r#"
            finish = ""
            if finish_id = 3 then finish = "First"
            if finish_id = 7 then finish = "Second"
            material finish
            block 1,1,1
            block 2,1,1
        "#,
        );
        crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0
    };
    let made = panel(0, "red", "3DSC", "");
    assert_eq!(made.features["surface_tiles"], panel(0, "red", "1DSC", "").features["surface_tiles"]);
    let group = &made.features["surface_tiles"][0];
    assert_eq!(group["forms"], json!([0, 1]), "{:?}", made.issues);
    assert_eq!(group["input"], "Input_finish_id");
    assert_eq!(
        group["tiles"],
        json!([
            {"index":7,"file":"red","size":[2000.,500.],"color":[128,102,0]},
            {"index":3,"file":"blue","size":[600.,1000.],"color":[128,102,0]}
        ])
    );
    let def = made.definition.unwrap();
    assert!(def["forms"][0]["tint"]["enabled"].as_str().unwrap().contains("Input_finish_id"));
    assert!(def["forms"][0][tiles::TRACE].is_null());
    for incomplete in [panel(64, "red", "3DSC", ""), panel(0, "../red", "3DSC", ""), panel(0, "red", "3DSC", "define material 'Second' 99")]
    {
        assert!(incomplete.features["surface_tiles"].is_null());
        // A part without an ID gets one derived from the source script.
        // Unsupported texture declarations change that ID alone.
        let mut fallback = incomplete.definition.unwrap();
        assert_ne!(fallback["library_id"], def["library_id"]);
        fallback["library_id"] = def["library_id"].clone();
        assert_eq!(fallback, def);
    }
}

#[test]
fn part_material_chosen_name_keeps_colours_but_only_clears_a_gap_proven_unreachable() {
    let panel = |values: &str| {
        let entry = Entry {
            path: "Panel.gsm".into(),
            part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
            ..Entry::default()
        };
        let mut scripts = source::Scripts::default();
        scripts.scalar("shade", "integer", 2.).unwrap();
        scripts.by_role.insert("VLSC".into(), values.into());
        scripts.by_role.insert(
            "3DSC".into(),
            "define material \"Red\" 2, 1, 0, 0\ndefine material \"Blue\" 2, 0, 0, 1\nfinish = \"\"\n\
             if shade = 2 then finish = \"Red\"\nif shade = 5 then finish = \"Blue\"\nmaterial finish\nblock 1,1,1"
                .into(),
        );
        crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0
    };
    for (values, review) in [("values 'shade' 2, 5", false), ("values 'shade' 2, 3, 5", true), ("", true)] {
        let made = panel(values);
        assert_eq!(made.issues.iter().any(|s| s == "material requires mapping"), review, "{values}: {:?}", made.issues);
        let def = made.definition.unwrap();
        let shade = def["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_shade").unwrap();
        assert_eq!(shade["kind"], "integer");
        let tint = &def["forms"][0]["tint"];
        assert!(tint["enabled"].as_str().is_some_and(|s| s.contains("Input_shade")), "{tint}");
        assert!(tint["rgb"][0].as_str().is_some_and(|s| s.contains("Input_shade")), "{tint}");
    }
}

#[test]
fn part_material_chosen_name_preserves_unresolved_references_for_review() {
    let (definition, issues) = painted(
        "define material \"Known\" 2, 0.4, 0.2, 0.1\n\
         finish = \"Known\"\nif flag then finish = \"Unknown\"\nmaterial finish\nblock 1,1,1",
    );
    assert!(issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
    assert!(definition["forms"][0].get("tint").is_none());
}

#[test]
fn part_material_additional_data_keeps_base_colour_and_transparency_without_evaluating_vendor_settings() {
    for separator in [",", ", ", " "] {
        let payload = "vendor_gain=unavailable(1,2),".repeat(360);
        let (definition, issues) = painted(&format!(
            "define material \"Test ADDITIONAL_DATA name\" 1, 0.1, 0.2, 0.3, 0, 0, 0, 0.4, 0, 0{separator}Additional_Data {payload}tail=0\n\
             material \"Test ADDITIONAL_DATA name\"\nblock 1,1,1"
        ));
        let tint = &definition["forms"][0]["tint"];
        assert_eq!(tint["rgb"], json!([0.1, 0.2, 0.3]), "{issues:?}");
        assert_eq!(tint["transparency"], 0.4);
        assert!(issues.iter().any(|issue| issue == "local surface lighting, fill or texture requires review"));
        assert!(!definition.to_string().contains("vendor_gain"));
    }
    let mut b = Builder::new();
    assert!(materials::define(&mut b, "\"Short\" 2,1,0, additional_data v=1").is_err());
    assert!(materials::define(&mut b, "\"Extra\" 2,1,0,0, additional_data_more=1").is_err());
}

#[test]
fn part_material_zero_uses_the_active_pen_but_not_for_the_next_named_material() {
    let (definition, issues) = painted("pen 13\nmaterial 0\nblock 1,1,1\npen 17\nblock 1,1,1\nmaterial metal\nblock 1,1,1");
    let forms = &definition["forms"];
    assert_eq!(forms[0]["tint"]["pen"], 13.0);
    assert_eq!(forms[1]["tint"]["pen"], 17.0);
    assert!(forms[2].get("tint").is_none());
    assert_eq!(forms[2]["material"], "Input_metal");
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
}

#[test]
fn part_material_matte_pen_uses_the_first_pen_for_missing_3d_indices_only() {
    let (definition, issues) = painted(
        "index3d = 0\nfinish = 0\npen index3d\nmaterial finish\nblock 1,1,1\npen 255\nblock 1,1,1\npen 256\nblock 1,1,1\nmaterial wood\nblock 1,1,1",
    );
    let forms = &definition["forms"];
    assert_eq!(forms[0]["tint"]["pen"], 1.0);
    assert_eq!(forms[1]["tint"]["pen"], 255.0);
    assert_eq!(forms[2]["tint"]["pen"], 1.0);
    assert!(forms[3].get("tint").is_none());
    assert_eq!(forms[3]["material"], "Input_wood");
    assert!(issues.iter().any(|s| s == "3D contour pen requires review"), "{issues:?}");
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
}

#[test]
fn part_material_matte_pen_retains_the_placement_and_the_choice_of_ink() {
    let (definition, issues) = painted("material 0\nblock 1,1,1\npen 18\nif flag then pen 0\nblock 1,1,1");
    let forms = &definition["forms"];
    assert_eq!(forms[0]["tint"]["pen"], -1.0);
    assert_eq!(forms[1]["tint"]["pen"], "if(Flag,1,18)");
    assert!(!issues.iter().any(|s| s == "material requires mapping"), "{issues:?}");
}

#[test]
fn part_material_local_colour_can_alternate_with_a_real_surface_input() {
    let (definition, _) =
        painted("define material \"Pigment\" 2, 0.2, 0, 0.5\nmaterial wood\nif flag then material \"Pigment\"\nblock 1,1,1");
    assert_eq!(coats(&definition), ["if(Flag,0,Input_wood)"]);
    let form = &definition["forms"][0];
    assert!(form["visible"].is_null());
    assert!(form["tint"]["enabled"].as_str().is_some_and(|s| s.contains("Flag")), "{form}");
    assert!(!definition.to_string().contains("inline:"));
}

#[test]
fn part_material_long_runs_keep_their_project_inputs_and_current_pen() {
    let mut b = Builder::new();
    b.shared.on = true;
    let mut name = "Input_wood".to_owned();
    for i in 0..400 {
        name = b.shared.tint(&format!("Height>{i}"), "Input_metal".into(), name);
    }
    b.vars.insert(PEN.into(), "12".into());
    let mut form = json!({"material":name});
    materials::finish(&b, &mut form).unwrap();
    assert_eq!(form, json!({"material":name}));
    let mut mixed = materials::read(&mut b, Binding::Number("0".into())).unwrap();
    for i in 0..45 {
        mixed = b.shared.tint(&format!("Width>{i}"), name.clone(), mixed);
    }
    for pen in [12, 17] {
        b.vars.insert(PEN.into(), pen.to_string());
        let mut form = json!({"material":mixed});
        materials::finish(&b, &mut form).unwrap();
        assert_eq!(form["tint"]["pen"], f64::from(pen));
        assert!(form["tint"]["enabled"].is_string());
        assert!(!form.to_string().contains("inline:"));
    }
}

#[test]
fn part_material_rgb_alternative_still_disables_the_pen() {
    let (definition, _) =
        painted("define material \"Tint\" 2, 0.2, 0, 0.5\npen 17\nmaterial 0\nif flag then material \"Tint\"\nblock 1,1,1");
    let tint = &definition["forms"][0]["tint"];
    assert_eq!(tint["pen"], "if(Flag,0,17)");
    assert_eq!(tint["rgb"], json!([0.2, 0.0, 0.5]));
}

#[test]
fn part_material_project_index_is_a_separate_input_from_an_equal_named_value() {
    let (definition, _) = painted("material wood\nblock 1,1,1\nmaterial 12\nblock 1,1,1\nmaterial 12\nblock 1,1,1");
    assert_eq!(coats(&definition), ["Input_wood", "Input_Surface_12", "Input_Surface_12"]);
    let surfaces = definition["parameters"].as_array().unwrap().iter().filter(|v| v["kind"] == "material").count();
    assert_eq!(surfaces, 2);
}

#[test]
fn part_material_parameter_arrays_and_reserved_materials_retain_their_own_sources() {
    let entry = Entry { path: "Sample.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Default::default() };
    let mut scripts = source::Scripts::default();
    scripts.constant("array:panels".into(), "2".into()).unwrap();
    for (name, index) in [("panels[1]", "9"), ("panels[2]", "12"), ("ac_coat", "7")] {
        scripts.constant(name.into(), index.into()).unwrap();
        scripts.named.insert(name.into(), source::MATERIAL);
    }
    scripts.by_role.insert("3DSC".into(), "material panels[2]\nblock 1,1,1\nmaterial ac_coat\nblock 1,1,1".into());
    let mut b = Builder::new();
    b.shared.on = true;
    b.data["name"] = json!("Sample");
    b.vars.values.extend(scripts.constants.clone());
    b.attributes(&scripts);
    let mut issues = Vec::new();
    translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    let definition = b.finish().unwrap();
    assert_eq!(coats(&definition), ["Input_Cell_2_0_panels", "Input_ac_coat"]);
    assert_eq!(definition["parameters"].as_array().unwrap().len(), 2);
}

#[test]
fn a_body_has_the_surface_the_inputs_give_it() {
    let (object, issues) = painted(
        "dim mats[2]\nmats[1] = wood\nmats[2] = metal\nother = wood\nif flag then other = metal\nmaterial wood\nblock 1, 1, 1\n\
         material other\nblock 1, 1, 1\nmaterial mats[2]\nblock 1, 1, 1\nset material 0\nblock 1, 1, 1\n\
         if flag then\nmaterial metal\nendif\nblock 1, 1, 1\n\
         cprism_ wood, wood, wood, 4, 1, 0,0,15, 1,0,15, 1,1,15, 0,1,15\nblock 1, 1, 1\n\
         cprism_ wood, 0, metal, 4, 1, 0,0,15, 1,0,15, 1,1,15, 0,1,15",
    );
    let chosen = "if(Flag,Input_metal,Input_wood)";
    let some = "if(Flag,Input_metal,0)";
    assert_eq!(coats(&object), ["Input_wood", chosen, "Input_metal", "", some, "Input_wood", some, "Input_metal"]);
    let inputs: Vec<_> = object["parameters"].as_array().unwrap().iter().skip(1).cloned().collect();
    assert_eq!(inputs, ["Input_metal", "Input_wood"].map(|name| json!({"name":name,"kind":"material","value":""})));
    // Index zero follows the active pen. Both named inputs are resolved as well.
    assert!(!issues.iter().any(|i| i.contains("material requires mapping")), "{issues:?}");
    assert!(issues.iter().any(|i| i.contains("share the surface of its sides")), "{issues:?}");
}

#[test]
fn a_surface_nothing_is_drawn_with_is_no_input() {
    let (object, _) = painted("material metal\nmaterial wood\nif wood > 3 then block 1, 1, 1");
    assert_eq!(coats(&object), ["Input_wood"]);
    assert_eq!(object["parameters"].as_array().map(Vec::len), Some(2));
}

#[test]
fn a_rounded_prism_is_one_body_with_a_round_end() {
    let ring = "0,0,79, 2,0,79, 2,1,79, 0,1,79, 0,0,-1";
    let four = "0,0,79, 2,0,79, 2,1,79, 0,1,79";
    let hollow = "0,0,15, 2,0,15, 2,1,15, 1,1,15, 1,2,15, 0,2,15";
    // Its height, its hill and its outline follow the inputs.
    for (script, height, hill) in [
        (format!("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, {four}"), "500", "50"),
        (format!("fprism_ 1,2,3,4, 4, 0.5, 0, 0.05, {four}"), "500", "50"),
        (format!("hprism_ 1,2,3,4, 4, a, 0, a/10, 1, {four}"), "Width", "Width"),
        (format!("hprism_ 1,2,3,4, 6, 0.5, 0, 0.05, 1, {hollow}"), "500", "50"),
        ("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, 0,0,15, a,0,15, a,1,15, 0,1,15".to_owned(), "500", "50"),
    ] {
        let forms = model(&script);
        let [form] = forms.as_slice() else { panic!("{script}: {forms:?}") };
        assert!(form["sketch"][0]["end"][1].as_str().unwrap().contains(height), "{form}");
        assert!(form["end_radius"].as_str().unwrap().contains(hill), "{form}");
        assert_eq!(form["sweep"]["profile"].as_array().unwrap().len(), if script.contains(hollow) { 6 } else { 4 });
    }
    // The section's first direction is the Y axis on the way up.
    let form = &model(&format!("hprism_ 1,2,3,4, 4, 0.5, 0, 0.05, 1, {four}"))[0];
    assert_eq!(form["sweep"]["profile"][0], json!({"start":["0", "0"],"end":["0", "2000"]}));
    // A corner given twice is one.
    let form = &model("hprism_ 1,2,3,4, 6, 0.5, 0, 0.05, 1, 0,0,79, a,0,79, a+0,0,79, a,1,79, 0,1,79, 0,0.0000000000001,79")[0];
    assert_eq!(form["sweep"]["profile"].as_array().unwrap().len(), 4);
    // Without a hill, or with one no round end fits, it is a plain prism.
    for (args, omitted) in [("0.5, 0, 0, 1", false), ("0.5, 30, 0.05, 1", true), ("0.5, 0, 0.6, 1", true), ("2, 0, 0.6, 1", true)] {
        let drawn = run_in("GSYM", "3DSC", &format!("hprism_ 1,2,3,4, 4, {args}, {four}")).unwrap();
        assert_eq!(drawn.issues.iter().any(|i| i.contains("rounded prism edge omitted")), omitted, "{args}");
        assert!(drawn.forms.len() == 1 && drawn.forms[0]["sweep"].is_null(), "{args}");
    }
    assert!(stop(&format!("hprism_ 1,2,3,4, 5, 0.5, 0, 0.05, 1, {ring}")).is_empty());
}

#[test]
fn a_tube_has_the_sides_the_script_asks_for() {
    let tube = "tube 2, 4, 63, 0,0,901, 0.02,360,4001, 0,0,-1,0, 0,0,0,0, 0,0,1,0, 0,0,2,0";
    for (script, sides) in [(tube.to_owned(), json!(36.)), (format!("resol 24/3\n{tube}"), json!(8.))] {
        let forms = model(&script);
        assert!(!forms[0]["sweep"].is_null() && forms[0]["circle_segments"] == sides, "{forms:?}");
    }
}

/// The marks of a plan script.
fn drawn(script: &str) -> (Vec<Value>, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.data["name"] = json!("Part");
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap()["symbols"].as_array().unwrap().clone(), issues)
}

#[test]
fn a_filled_outline_hides_what_is_under_it() {
    let ring = "0,0,1, 2,0,1, 2,1,1, 0,1,1, 0,0,-1";
    let kinds = |script: &str| {
        let (marks, issues) = drawn(script);
        let kind = |mark: &Value| {
            let kind = ["line", "arc", "fill", "dot"].into_iter().find(|key| !mark[*key].is_null()).unwrap();
            format!("{}{kind}", if mark["mask"] == true { "mask " } else { "" })
        };
        (marks.iter().map(kind).collect::<Vec<_>>(), issues.iter().any(|i| i.contains("without their pattern")))
    };
    assert_eq!(kinds(&format!("fill 65\npoly2_b 5, 7, 19, 19, {ring}")), (vec!["mask fill".into(), "line".into()], false));
    assert_eq!(kinds(&format!("fill 65\npoly2_b{{5}} 5, 2, 0, 0, 19, 19, 0,0,1,0,0,1,0, {ring}")), (vec!["mask fill".into()], false));
    // With no pen behind it, what is under it shows.
    assert_eq!(kinds(&format!("fill 65\npoly2_b 5, 7, 19, 0, {ring}")), (vec!["line".into()], false));
    assert_eq!(kinds(&format!("poly2_b 5, 5, 19, 19, {ring}")), (vec!["line".into()], false));
    // The pattern of another is not known here.
    assert_eq!(kinds(&format!("fill 12\npoly2_b 5, 7, 1, 19, {ring}")), (vec!["mask fill".into(), "line".into()], true));
    assert_eq!(kinds(&format!("fill 12\npoly2_b 5, 2, 1, 19, {ring}")), (vec!["fill".into()], false));
    assert_eq!(kinds("fill 65\npoly2_b 2, 7, 19, 19, 1,1,901, 1,360,4001"), (vec!["mask dot".into(), "arc".into()], false));
}

/// A plan of a part with the line types `edge` and `axis`, the fills `hatch` and `solid` and the pens `ink` and `ground`.
fn styled(script: &str) -> (Value, Vec<String>) {
    let entry = Entry { path: "Part.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    let own = [("edge", "7", source::LINE_STYLE), ("axis", "12", source::LINE_STYLE)];
    for (name, index, kind) in own.into_iter().chain([("hatch", "21", source::FILL_PATTERN), ("solid", "64", source::FILL_PATTERN)]) {
        scripts.constant(name.into(), index.into()).unwrap();
        scripts.named.insert(name.into(), kind);
    }
    for (name, pen) in [("ink", "3"), ("ground", "19")] {
        scripts.constant(name.into(), pen.into()).unwrap();
        scripts.pens.insert(name.into());
    }
    scripts.by_role.insert("2DSC".into(), script.into());
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Part");
    b.input("Flag", "yesno", json!(true)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.values.extend(scripts.constants.clone());
    b.attributes(&scripts);
    b.pens(&scripts, &BTreeSet::new()).unwrap();
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap(), issues)
}

/// The inputs of `object` of one kind, with their values.
fn named(object: &Value, kind: &str) -> Vec<(String, String)> {
    let text = |value: &Value| value.as_str().unwrap().to_owned();
    let inputs = object["parameters"].as_array().unwrap().iter().filter(|own| own["kind"] == kind);
    inputs.map(|own| (text(&own["name"]), text(&own["value"]))).collect()
}

#[test]
fn plan_text_positions_use_model_units_before_local_transforms() {
    let marks = plan(
        r#"add2 0.1,0.2
        line2 0,0,0.25,1.21
        text2 0.25,1.21,"A"
        rot2 90
        line2 0,0,0.3,0.025
        textblock "B" 0,5,0,1,1,1,"B"
        richtext2 0.3,0.025,"B""#,
    );
    assert_eq!(marks.len(), 4);
    for pair in marks.as_chunks::<2>().0 {
        assert!(pair[0]["line"][1].is_array());
        assert_eq!(pair[0]["line"][1], pair[1]["text"]["at"]);
    }
}

#[test]
fn plan_text_nested_plan_axes_stay_editable_for_the_label_and_its_frame() {
    let moves = "rot2 15*a\nadd2 a/8, a/4\n".repeat(6);
    let drawing = run_in("GSYM", "2DSC", &format!("{moves}rect2 0,0,a,a/2\ntext2 a,a/2,\"A\"")).unwrap();
    assert!(drawing.issues.is_empty(), "{:?}", drawing.issues);
    assert_eq!(drawing.symbols.len(), 2);
    assert_eq!(drawing.symbols[0]["line"][2], drawing.symbols[1]["text"]["at"]);
    assert!(drawing.symbols[1]["text"]["at"][0].as_str().is_some_and(|s| s.contains("Value_")));
}

#[test]
fn plan_text_keeps_its_anchor_face_rotation_and_dynamic_fields() {
    let (object, issues) = styled(
        r#"define style "Title" "Arial", 2.5, 9, 7
        set style "Title"
        pen ink
        rot2 30
        text2 0, 0, "Ось " + str(flag + 2, 4, 1)
        if flag then
            tag = "Да"
        else
            tag = "Нет"
        endif
        text2 1, 0, tag + str("%.1mm", flag / 1000)"#,
    );
    let marks = object["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 3, "{issues:?} {object}");
    let label = &marks[0]["text"];
    let style = &object["text_types"][label["text_type"].as_str().unwrap()];
    assert_eq!(style["font"], "Arial");
    assert_eq!(style["size"], 2.5);
    assert!(["bold", "italic", "underline"].iter().all(|k| style[k] == true));
    assert_eq!(label["align"], "right");
    assert_eq!(label["valign"], "bottom");
    assert!((number(label["angle"].as_str().unwrap()).unwrap() - 30.).abs() < 1e-8);
    assert!(label["value"].as_str().unwrap().ends_with(":%4.1}"));
    assert_eq!(marks[0]["pen"], "Input_ink");
    for word in ["Да", "Нет"] {
        assert!(
            marks
                .iter()
                .any(|m| !m["visible"].is_null()
                    && m["text"]["value"].as_str().is_some_and(|s| s.starts_with(word) && s.ends_with(":%.1mm}")))
        );
    }
    assert_eq!(issues, ["text, array or attribute parameters kept at defaults", "formatted dimensions require locale review"]);
}

#[test]
fn plan_text_style_follows_the_inputs_for_the_face_and_the_anchor() {
    let (obj, issues) = styled(
        r#"define style "Body" "Arial", 2, 1 + flag * 8, flag * 5
    style "Body"
    text2 0,0,"Стена""#,
    );
    let format = &obj["symbols"][0]["text"]["overrides"];
    assert!(format["anchor"].as_str().is_some_and(|s| s.contains("Flag")), "{obj} {issues:?}");
    for key in ["bold", "italic", "underline"] {
        assert!(format[key].is_string(), "{format}");
    }
    assert_eq!(issues, ["text, array or attribute parameters kept at defaults"]);
}

#[test]
fn plan_text_paragraph_margins_and_tab_stops_use_the_blocks_own_units() {
    let (obj, issues) = styled(
        r#"
        paragraph "caption" 4,0.001,0.002,0.003,1.25,0.005,0.010
            "A"
        endparagraph
        textblock "block" 0.1,1,0,1,1,0,"caption"
        richtext2 0,0,"block""#,
    );
    let p = &obj["symbols"][0]["text"]["overrides"]["paragraphs"][0];
    assert_eq!(p["align"], "4", "{issues:?}");
    assert_eq!(p["line_spacing"], "2");
    assert_eq!(p["indents"], json!(["1", "2", "3"]));
    assert_eq!(p["tabs"], json!(["5", "10"]));
    assert!(!issues.iter().any(|issue| issue.contains("symbol paragraph")), "{issues:?}");
}

#[test]
fn plan_text_measure_style_height_uses_paper_mm_and_reports_estimates() {
    let (obj, issues) = styled(
        r#"define style{2} "body" "Arial", 2.5, 0
        define style "other" "Arial", 5, 1, 0
        style "other"
        n = REQUEST("HEIGHT_OF_STYLE", "Body", height)
        if n = 1 then line2 0,0,height/1000,height*GLOB_SCALE/1000
        n = request("Height_of_style", "other", height, descent, gap)
        if n = 3 then line2 0,0,(height-descent-gap)/1000,(descent+gap)/1000"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?}");
    for (mark, expected) in marks.iter().zip([[4., 400.], [6., 2.]]) {
        for (i, end) in expected.into_iter().enumerate() {
            let actual = number(mark["line"][1][i].as_str().unwrap()).unwrap();
            assert!((actual - end).abs() < 1e-8, "{mark:?}");
        }
    }
    assert!(issues.iter().any(|issue| issue.contains("Height_of_style estimates")));
}

#[test]
fn plan_text_measure_style_height_keeps_the_selected_size_editable() {
    let (obj, issues) = styled(
        r#"define style{2} "captionA" "Arial", 2, 0
        define style{2} "captionB" "Georgia", 3, 0
        if flag then
            suffix = "A"
        else
            suffix = "B"
        endif
        ok = request("Height_of_style", "caption" + suffix, pitch)
        if ok then line2 0,0,1,pitch/1000"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 1, "{issues:?}");
    let y = marks[0]["line"][1][1].as_str().unwrap();
    assert!(y.contains("Flag") && y.contains("1.6"), "{marks:?}");
    assert!(!issues.iter().any(|issue| issue.contains("unanswered")));
}

#[test]
fn plan_text_measure_style_height_leaves_unknown_requests_unanswered() {
    let (obj, issues) = styled(
        r#"define style "known" "Arial", 5, 1, 0
        style "known"
        height = 7
        ok = request("Height_of_style", "absent", height)
        if ok = 0 & height = 7 then line2 0,0,1,1
        ok = request("Height_of_style", "known", height, descent)
        if ok = 0 & height = 7 then line2 0,0,2,1"#,
    );
    assert_eq!(obj["symbols"].as_array().unwrap().len(), 2, "{issues:?}");
    assert!(issues.iter().any(|issue| issue.contains("Height_of_style unanswered")));
    assert!(!issues.iter().any(|issue| issue.contains("Height_of_style estimates")));
}

#[test]
fn plan_text_measure_preserves_paper_millimetres_and_model_metres() {
    let (obj, issues) = styled(
        r#"define style "paper" "Arial", 3, 1, 0
        define style "model" "Arial", 0.003, 1, 0
        style "paper"
        textblock "sheet" 0,1,0,1,1,1,"MM"
        n = REQUEST("TEXTBLOCK_INFO", "sheet", w, h)
        if n = 2 then line2 0,0,w/1000,h/1000
        style "model"
        textblock "full" 0,1,0,1,1,0,"MM"
        n = request("Textblock_Info", "full", w, h)
        if n = 2 then line2 1,0,w,h"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?}");
    for i in [0, 1] {
        let paper = number(marks[0]["line"][1][i].as_str().unwrap()).unwrap();
        let model = number(marks[1]["line"][1][i].as_str().unwrap()).unwrap();
        assert!(paper > 0. && (model - paper).abs() < 1e-8, "{marks:?}");
    }
    assert!(issues.iter().any(|issue| issue.contains("TEXTBLOCK_INFO estimates")));
}

#[test]
fn plan_text_measure_empty_and_missing_blocks_are_distinct() {
    let (obj, issues) = styled(
        r#"textblock "blank" 0,1,0,1,1,1,""
        ok = REQUEST("TEXTBLOCK_INFO", "blank", w, h)
        if ok = 2 & w = 0 & h = 0 then line2 0,0,1,0
        ok = REQUEST("TEXTBLOCK_INFO", "unknown", w, h)
        if not(ok) then line2 1,0,1,1"#,
    );
    assert_eq!(obj["symbols"].as_array().unwrap().len(), 2, "{issues:?}");
    assert!(issues.iter().any(|issue| issue.contains("TEXTBLOCK_INFO unanswered")));
}

#[test]
fn plan_text_measure_keeps_a_dynamic_caption_behind_its_width_test() {
    let (obj, issues) = styled(
        r#"words = ""
        if flag then
            words = "Корпус"
        endif
        paragraph "line" 1,0,0,0,1
            words
        endparagraph
        textblock "title" 0,1,0,1,1,1,"line"
        ok = REQUEST("TEXTBLOCK_INFO", "title", w, h)
        if w > 0.0001 then
            line2 0,0,w/1000,h/1000
            richtext2 0,h/1000,"title"
        endif"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?}");
    assert!(marks[0]["visible"].as_str().is_some_and(|s| s.contains("Flag")), "{marks:?}");
    assert_eq!(marks[1]["text"]["value"], "Корпус");
    assert!(marks[1]["visible"].is_string());
    assert!(!issues.iter().any(|issue| issue.contains("unanswered")));
}

#[test]
fn plan_text_measure_decimal_columns_follow_the_number_and_the_other_row() {
    // At 3 mm a single digit fits in either margin. A four-digit quantity
    // determines the width itself. The maximum must still read both inputs.
    let drawn = run_in(
        "GSYM",
        "2DSC",
        r#"define style{2} "count" "Arial", 3, 0
        paragraph "line" 1,0,0,0,1
            style "count"
            str("%~.2sqm", a)
        endparagraph
        textblock "quantity" 0,1,0,1,1,1,"line"
        n = request("TEXTBLOCK_INFO", "quantity", w, h)
        widest = 5
        if flag then widest = 6
        if w > widest then widest = w
        line2 0,0,widest/1000,h/1000"#,
    )
    .unwrap();
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    let extent = drawn.symbols[0]["line"][1][0].as_str().unwrap();
    let used = shared.reads(vec![extent]);
    assert!(used.contains("Width") && used.contains("Flag"), "{extent}: {used:?}");
    assert!(!drawn.issues.iter().any(|issue| issue.contains("unanswered")));
}

#[test]
fn plan_text_measure_stw_tracks_both_forms_of_str_like_the_same_unwrapped_block() {
    let drawn = run_in(
        "GSYM",
        "2DSC",
        r#"define style "digits" "Arial", 3, 5, 0
        style "digits"
        paragraph "line" 1,0,0,0,1
            style "digits"
            "№ " + str("%.0", a)
        endparagraph
        textblock "tag" 0,1,0,1,1,1,"line"
        n = request("TEXTBLOCK_INFO", "tag", w, h)
        line2 0,0,stw("№ " + str(a,1,0))/1000,w/1000
        line2 0,0,stw("№ " + str("%.0",a))/1000,h/1000"#,
    )
    .unwrap();
    assert_eq!(drawn.symbols.len(), 2, "{:?}", drawn.issues);
    let end = &drawn.symbols[0]["line"][1];
    assert_eq!(end[0], end[1]);
    assert_eq!(drawn.symbols[1]["line"][1][0], end[0]);
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    assert!(shared.reads(vec![end[0].as_str().unwrap()]).contains("Width"));
    assert!(drawn.issues.iter().any(|issue| issue.contains("widths of texts estimated")));
}

#[test]
fn plan_text_measure_decimal_columns_keep_the_rule_below_an_area_attached_to_the_quantity() {
    let drawn = run_in(
        "GSYM",
        "2DSC",
        r#"caption = str(a,4,2)
        if flag then caption = caption + " m2"
        half = stw(caption)/2000
        line2 -half,0,half,0"#,
    )
    .unwrap();
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    for point in drawn.symbols[0]["line"].as_array().unwrap() {
        let used = shared.reads(vec![point[0].as_str().unwrap()]);
        assert!(used.contains("Width") && used.contains("Flag"), "{point}: {used:?}");
    }
}

#[test]
fn plan_text_measure_stw_keeps_an_empty_choice_and_its_visibility_condition() {
    let drawn = run_in(
        "GSYM",
        "2DSC",
        r#"caption = ""
        if flag then caption = "Подпись"
        w = stw(caption)
        if w > 0 then line2 0,0,w/1000,1"#,
    )
    .unwrap();
    assert_eq!(drawn.symbols.len(), 1, "{:?}", drawn.issues);
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    let mark = &drawn.symbols[0];
    for field in [&mark["visible"], &mark["line"][1][0]] {
        assert!(shared.reads(vec![field.as_str().unwrap()]).contains("Flag"), "{mark:?}");
    }
}

#[test]
fn plan_text_measure_stw_limit_preserves_the_prior_estimate_and_formula_budget() {
    let shared = Shared { on: true, ..Default::default() };
    let existing = shared.named("Height+1".into(), 0).unwrap();
    let mut deep = "word".to_owned();
    for _ in 0..18 {
        deep = expr::chosen(&shared, "Flag", &deep, "");
    }
    let mark = expr::FOLLOWS;
    let text = format!("{mark}Width:%.0{mark}{deep}");
    let width = labels::measure::string_width(&shared, &text, "3").unwrap();
    assert_eq!(width, expr::width(&shared, &text, "3").unwrap());
    assert_eq!(shared.formula(&existing).as_deref(), Some("Height+1"));
    assert_eq!(shared.names.borrow().len(), 1);
    assert_eq!(shared.list.borrow().len(), 1);
    let fresh = shared.named("Width+1".into(), 0).unwrap();
    assert_eq!(shared.formula(&fresh).as_deref(), Some("Width+1"));
}

#[test]
fn plan_text_measure_reads_each_size_and_wraps_at_the_given_width() {
    let (obj, issues) = styled(
        r#"define style{2} "small" "Arial", 2, 0
        define style{2} "large" "Arial", 5, 0
        paragraph "mix" 1,0,0,0,1
            style "small"
            "i"
            style "large"
            "MMMM"
        endparagraph
        textblock "single" 0,1,0,1,1,1,"mix"
        textblock "wrapped" 10,1,0,1,1,1,"mix"
        n = REQUEST("TEXTBLOCK_INFO", "single", w1, h1)
        n = REQUEST("TEXTBLOCK_INFO", "wrapped", w2, h2)
        line2 0,0,w1/1000,h1/1000
        line2 0,0,w2/1000,h2/1000"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?}");
    let measure = |i: usize, k: usize| number(marks[i]["line"][1][k].as_str().unwrap()).unwrap();
    assert!(measure(0, 0) > 20. && measure(1, 0) == 10.);
    assert!(measure(0, 1) >= 5. && measure(1, 1) > measure(0, 1));
}

#[test]
fn plan_text_legacy_label_uses_default_typography_for_the_words_it_supplies() {
    let (object, issues) = styled(
        r#"define style{2} "letters" LABEL_FONT_NAME, LABEL_TEXT_SIZE, LABEL_FONT_STYLE2
        paragraph "note" LABEL_TEXT_ALIGN,0,0,0,LABEL_TEXT_LEADING
            style "letters"
            "Ось "
            "Б"
        endparagraph
        textblock "block" 0,1,0,LABEL_TEXT_WIDTH_FACT,LABEL_TEXT_CHARSPACE_FACT,1,"note"
        richtext2 0,0,"block""#,
    );
    let text = &object["symbols"][0]["text"];
    assert_eq!(text["value"], "Ось Б", "{issues:?}");
    assert_eq!(text["height"], "3");
    assert_eq!(object["text_types"][text["text_type"].as_str().unwrap()]["font"], "Arial");
    assert!(issues.iter().any(|issue| issue.contains("label text formatting uses default settings")));
    assert!(!issues.iter().any(|issue| issue.contains("symbol ") || issue.contains("read as zero")));
}

#[test]
fn plan_text_legacy_label_keeps_supplied_settings_and_empty_content() {
    let (object, issues) = styled(
        r#"LABEL_FONT_NAME = "Georgia"
        LABEL_TEXT_SIZE = 4
        LABEL_TEXT_ALIGN = 2
        define style{2} "letters" LABEL_FONT_NAME, LABEL_TEXT_SIZE, 0
        paragraph "note" LABEL_TEXT_ALIGN,0,0,0,1
            style "letters"
            "Двор"
        endparagraph
        paragraph "empty" LABEL_TEXT_ALIGN,0,0,0,1
            ""
        endparagraph
        textblock "block" 0,2,0,1,1,1,"note"
        textblock "blank" 0,2,0,1,1,1,"empty"
        richtext2 0,0,"block"
        richtext2 0,1,"blank""#,
    );
    assert_eq!(object["symbols"].as_array().unwrap().len(), 1, "{issues:?}");
    let text = &object["symbols"][0]["text"];
    assert_eq!(text["value"], "Двор");
    assert_eq!(text["height"], "4");
    assert_eq!(object["text_types"][text["text_type"].as_str().unwrap()]["font"], "Georgia");
    assert!(!issues.iter().any(|issue| issue.contains("label text formatting uses default settings")));
}

#[test]
fn library_review_reuses_source_facts_but_rechecks_the_scale_host_and_issue_order() {
    let catalog = Catalog::default();
    let loaded = Loaded::default();
    let opening: Opening = serde_json::from_value(json!({"base_surface":11,"flip_hand":true,"frame_depth_mm":60})).unwrap();
    let source = "GLOB_PREVIEW_MODE + Glob_Scale + ind (1) + WALL_MAT_A + WIDO_REVEAL_SIDE + SYMB_ROTANGLE + WIDO_FRAME_THICKNESS";
    let review = |loaded: &Loaded, source: &str, wall: bool, scale| {
        let mut notes = Vec::new();
        let mut ctx = Context::new(&catalog, loaded, &mut notes);
        if wall {
            ctx.opening = Some(&opening);
            ctx.straight_wall = true;
            ctx.frame_depth = Some("60".to_owned());
        }
        ctx.review(source, scale);
        ctx.review(source, scale);
        (ctx.uses_preview, notes)
    };
    let detached = review(&loaded, source, false, 100);
    assert!(detached.0);
    assert_eq!(detached.1[0], "attributes asked for by name require mapping");
    assert_eq!(detached.1[1], "glob_scale evaluated at 1:100");
    assert_eq!(detached.1.len(), 5);
    let placed = review(&loaded, source, true, 50);
    assert_eq!(placed, review(&Loaded::default(), source, true, 50));
    assert_eq!(placed.1[1], "glob_scale evaluated at 1:50");
    assert!(placed.1.iter().any(|n| n.contains("PLN base surface 11")));
    let attached = Opening { assigned: true, ..opening.clone() };
    let mut notes = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut notes);
    context.opening = Some(&attached);
    context.review(source, 50);
    assert!(notes.iter().any(|n| n.contains("Each wall's PLN base surface")));
    assert!(!notes.iter().any(|n| n.contains("surface 11")));
    assert!(placed.1.iter().any(|n| n.contains("nominal frame depth")));
    assert_eq!(detached, review(&loaded, source, false, 100));
    assert_eq!(review(&loaded, "kind(1)", false, 50), (false, Vec::new()));
}

#[test]
fn plan_text_legacy_label_helper_reads_the_outermost_filename_without_its_path() {
    let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Layout.gsm"), entry("Title.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let script = |body: &str| {
        let mut part = source::Scripts::default();
        part.by_role.insert("2DSC".into(), body.into());
        part
    };
    for (i, (name, body)) in [
        ("layout", "call 'Title' parameters all"),
        (
            "title",
            r#"ok = request("Name_of_main", "", sourceName)
        if ok then text2 0,0,sourceName"#,
        ),
    ]
    .into_iter()
    .enumerate()
    {
        loaded.macros.borrow_mut().insert((name.into(), String::new(), String::new()), (i, std::rc::Rc::new(script(body))));
    }
    let mut issues = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let mut b = Builder::new();
    let caller = entry("Private/Parts/Метка.gsm");
    context.run(&mut b, &caller, &script("call 'Layout' parameters all"), "2DSC", Frame::default()).unwrap();
    assert_eq!(b.data["symbols"][0]["text"]["value"], "Метка.gsm", "{issues:?}");
    assert!(!issues.iter().any(|issue| issue.contains("unanswered")));
}

#[test]
fn plan_text_keeps_changes_of_font_and_alignment_inside_a_paragraph() {
    let (object, issues) = styled(
        r#"define style{2} "normal" "Arial", 3, 0
    define style{2} "large" "Georgia", 5, 5
    paragraph "one" 3,0,0,0,1
        style "normal"
        "Вход "
        style "large"
        "А"
    endparagraph
    textblock "block" 25,1,0,1,1,1,"one"
    richtext2 0,0,"block""#,
    );
    let text = &object["symbols"][0]["text"];
    assert_eq!(text["value"], "Вход А", "{issues:?}");
    assert_eq!(text["runs"][0]["align"], "right");
    let last = &text["runs"][1];
    assert_eq!(last["from"], 5);
    assert_eq!(last["to"], 6);
    assert_eq!(last["font"], "Georgia");
    assert_eq!(last["size"], 5.);
    assert_eq!(last["underline"], true);
    assert_eq!(last["bold"], true);
    assert!(!issues.iter().any(|i| i.contains("simplified")));
}

#[test]
fn plan_text_blocks_keep_paragraphs_and_paper_or_model_units() {
    let (object, issues) = styled(
        r#"define style{2} "Body" "Arial", 3, 2
        paragraph "p" 2, 0, 0, 0, 1
            style "Body"
            "Этаж "
            "первый"
        endparagraph
        textblock "block" 32, 2, 15, 1.2, 1, 1, "p", "p"
        richtext2 0, 0, "block"
        define style{2} "Site" "Arial", 0.1, 1
        style "Site"
        textblock_ "second" 0, 5, 0, 1, 1, 0, 1, "Лестница"
        richtext2 1, 0, "second""#,
    );
    let marks = object["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?} {object}");
    let label = &marks[0]["text"];
    assert_eq!(label["value"], "Этаж первый\nЭтаж первый");
    assert_eq!(label["align"], "center");
    assert_eq!(label["valign"], "top");
    assert_eq!(label["wrap"], "32");
    let style = &object["text_types"][label["text_type"].as_str().unwrap()];
    assert_eq!(style["italic"], true);
    assert_eq!(style["width_factor"], 1.2);
    assert_eq!(marks[1]["text"]["size_mode"], "model");
    assert_eq!(marks[1]["text"]["height"], "100");
    assert_eq!(issues, ["text, array or attribute parameters kept at defaults"]);
}

#[test]
fn a_line_is_drawn_in_the_line_type_the_inputs_give_it() {
    let line = "line2 0, 0, 1, 0";
    let (object, issues) = styled(&format!(
        "{line}\nline_type edge\n{line}\nother = edge\nif flag then other = axis\nset line_type other\n{line}\ncircle2 0, 0, 1\n\
         line_type 1\n{line}\nif flag then line_type axis\n{line}\nline_type ink\n{line}"
    ));
    let locals = object["locals"].as_array().unwrap();
    let whole = |style: &Value| {
        let local = locals.iter().find(|local| local["name"] == *style && !style.is_null());
        local.map_or_else(|| style.clone(), |local| (assert_eq!(local["kind"], "linestyle"), local["formula"].clone()).1)
    };
    let styles: Vec<_> = object["symbols"].as_array().unwrap().iter().map(|mark| whole(&mark["style"])).collect();
    let chosen = json!("if(Flag,Input_axis,Input_edge)");
    // A pen is no line type.
    let some = json!("if(Flag,Input_axis,0)");
    assert_eq!(styles, [json!(null), json!("Input_edge"), chosen.clone(), chosen, json!(null), some, json!(null)], "{object}");
    assert_eq!(named(&object, "linestyle"), [("Input_axis".into(), String::new()), ("Input_edge".into(), String::new())]);
    assert_eq!(issues.iter().filter(|issue| issue.contains("line_type")).count(), 1, "{issues:?}");
    let (object, issues) = styled(&format!("line_type 1\n{line}\nline_type symb_linetype\n{line}"));
    assert!(named(&object, "linestyle").is_empty() && !issues.iter().any(|issue| issue.contains("line_type")), "{issues:?}");
    // One the project alone has by that number is not known here.
    assert!(styled(&format!("line_type 9\n{line}")).1.iter().any(|issue| issue.contains("line_type")));
}

#[test]
fn plan_line_style_requires_a_plain_index_on_every_array_branch() {
    for index in [0, 1, 7] {
        let script = format!("dim rows[][2]\nrows[1][1]=1\nif flag then rows[1][1]={index}\nline_type rows[1][1]\nline2 0,0,1,0");
        let (def, issues) = styled(&script);
        assert!(def["symbols"][0]["style"].is_null());
        assert_eq!(issues.iter().any(|issue| issue.contains("line_type")), index > 1);
    }
}

#[test]
fn plan_polygon_display_preserves_both_strokes_and_the_optional_pattern() {
    let ring = "0,0,1, 2,0,1, 2,1,1, 0,1,1, 0,0,-1";
    let (object, issues) = styled(&format!(
        "display = 1
        if flag then display = 7
        fill hatch
        poly2_b 5, display, ink, ground, {ring}
        line2 0,0,2,1"
    ));
    let marks = object["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 4, "{marks:?}");
    let fill = marks.iter().find(|m| !m["fill"].is_null()).unwrap();
    assert_eq!(fill["fill"]["pattern"], "Input_hatch");
    assert_eq!(fill["fill"]["ground"], "Input_ground");
    assert_eq!(fill["pen"], "Input_ink");
    let on = fill["visible"].as_str().unwrap();
    assert!(on.contains("Flag"), "{on}");
    assert!(marks.iter().any(|m| m["line"].is_array() && m["visible"] == on));
    assert!(marks.last().unwrap()["visible"].is_null());
    assert!(!issues.iter().any(|issue| issue.contains("polygon display")));
}

#[test]
fn plan_polygon_display_keeps_an_unbounded_mask_visible_in_the_report() {
    let drawn = run_in("GSYM", "2DSC", "poly2 3, a, 0,0, 1,0, 0,1").unwrap();
    assert_eq!(drawn.needs, ["Width"]);
    assert!(drawn.issues.iter().any(|issue| issue.contains("dynamic polygon display")));
    assert!(drawn.symbols.iter().all(|mark| mark["fill"].is_null()));
}

#[test]
fn parameter_buffer_plan_grid_keeps_one_hatch_and_exactly_the_source_edges() {
    let (object, issues) = styled(
        r#"fill hatch
        for i = 0 to 18
            for j = 0 to 18
                if flag then
                    put i+0.2,j+0.2,1, i+0.2,j+0.8,1, i+0.8,j+0.8,1, i+0.8,j+0.2,1, i+0.2,j+0.2,-1
                endif
            next j
        next i
        if flag then
            poly2_b 5+nsp/3,7,ink,ground, 0,0,1, 19,0,1, 19,19,1, 0,19,1, 0,0,-1, use(nsp)
        endif"#,
    );
    let marks = object["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 363, "{issues:?}");
    assert!(marks.iter().all(|m| m["visible"].as_str().is_some_and(|s| s.contains("Flag"))));
    let fill = &marks[0]["fill"];
    assert_eq!(fill["pattern"], "Input_hatch");
    assert_eq!(fill["ground"], "Input_ground");
    assert_eq!(fill["fixed"], true);
    assert_eq!(marks[0]["pen"], "Input_ink");
    let rings = fill["rings"].as_array().unwrap();
    assert_eq!(rings.len(), 362);
    for (ring, stroke) in rings.iter().zip(&marks[1..]) {
        let edges = stroke["line"].as_array().unwrap();
        assert_eq!(edges.len(), 5);
        assert_eq!(edges.first(), edges.last());
        assert_eq!(&edges[..4], ring.as_array().unwrap().as_slice());
    }
}

#[test]
fn parameter_buffer_plan_grid_refuses_too_many_boundaries_before_drawing() {
    let result = run_in(
        "GSYM",
        "2DSC",
        r#"for i = 1 to 513
            put i,0,1, i+0.5,0,1, i,1,1, i,0,-1
        next i
        poly2_b nsp/3,7,1,0,get(nsp)"#,
    );
    let error = result.err().unwrap_or_default();
    assert!(error.contains("plan fill boundary limit"), "{error}");
}

#[test]
fn an_area_has_the_pattern_the_inputs_give_it_over_its_ground() {
    let ring = "0,0,1, 2,0,1, 2,1,1, 0,1,1, 0,0,-1";
    let (object, issues) = styled(&format!(
        "fill hatch\npoly2_b 5, 7, ink, ground, {ring}\npoly2_b 5, 7, 4, 0, {ring}\npoly2_b{{2}} 5, 10, 4, -1, 0, 0, 0, {ring}\n\
         fill 64\npoly2_b 5, 7, 4, 19, {ring}\nfill 65\npoly2_b 5, 2, 4, 19, {ring}\nfill hatch\npoly2_b 2, 6, 4, 19, 1,1,901, 1,360,4001"
    ));
    let marks = object["symbols"].as_array().unwrap();
    let kinds: Vec<_> = marks.iter().map(|mark| if mark["fill"].is_null() { "line" } else { "fill" }).collect();
    assert_eq!(kinds, ["fill", "line", "fill", "line", "fill", "fill", "line", "fill", "fill"], "{object}");
    let fill = |i: usize| ["pattern", "ground", "fixed"].map(|key| marks[i]["fill"][key].clone());
    assert_eq!((fill(0), &marks[0]["pen"]), ([json!("Input_hatch"), json!("Input_ground"), json!(true)], &json!("Input_ink")));
    assert_eq!((fill(2), &marks[2]["pen"]), ([json!("Input_hatch"), json!(0), json!(true)], &json!(4)));
    assert_eq!(fill(4), [json!("Input_hatch"), json!(-1), json!(null)], "it lies by the polygon");
    assert_eq!((fill(5), &marks[5]["mask"]), ([json!(null), json!(null), json!(null)], &json!(null)), "all pen");
    assert_eq!((fill(7), &marks[7]["mask"], &marks[7]["pen"]), ([json!(null), json!(null), json!(null)], &json!(true), &json!(19)));
    assert_eq!(marks[8]["fill"]["circles"], json!([{"centre":["1000","1000"],"radius":"1000"}]));
    assert_eq!(marks[8]["fill"]["rings"], json!([]));
    assert!(marks.iter().all(|mark| mark["fill"]["outlined"].is_null()), "{object}");
    assert!(!issues.iter().any(|issue| issue.contains("fill")), "{issues:?}");
    assert_eq!((named(&object, "fillpattern"), &object["fill_patterns"]), (vec![("Input_hatch".into(), String::new())], &json!(null)));
    // What the part's own number says of the fill where it is all that is known.
    let (object, _) = styled(&format!("fill solid\npoly2_b 5, 7, ink, ground, {ring}"));
    assert_eq!(named(&object, "fillpattern"), [("Input_solid".into(), "Solid fill".into())]);
    assert_eq!(object["fill_patterns"], json!({"Solid fill":{"target":"drafting"}}));
    let (object, _) = styled(&format!("fill hatch\npoly2_b 5, 2, ink, ground, {ring}"));
    assert_eq!(named(&object, "fillpattern"), [("Input_hatch".into(), "Solid fill".into())], "nothing else shows where it is");
}

#[test]
fn a_mark_has_the_pen_the_script_draws_it_with() {
    let part = Part {
        signature: "GSYM".into(),
        placeable: true,
        sizes_mm: [("A", 900.), ("B", 600.), ("ZZYZX", 100.)].map(|(name, mm)| (name.to_owned(), mm)).into(),
        ..Part::default()
    };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let drawn = |script: &str| {
        let mut own = source::Scripts::default();
        own.by_role.insert("2DSC".into(), script.into());
        for (name, pen) in [("edge", "7"), ("ground", "19"), ("nothing", "0"), ("spare", "4")] {
            own.constant(name.into(), pen.into()).unwrap();
            own.pens.insert(name.into());
        }
        own.scalar("thick", "yesno", 1.).unwrap();
        for n in 0..61 {
            own.scalar(&format!("n{n}"), "number", f64::from(n)).unwrap();
        }
        crate::convert::translated(&Catalog::default(), &entry, Some((own, None))).0.definition.unwrap()
    };
    let pens = |object: &Value| -> Vec<Value> {
        let locals = object["locals"].as_array().cloned().unwrap_or_default();
        let whole = |pen: &Value| locals.iter().find(|own| own["name"] == *pen).map_or_else(|| pen.clone(), |own| own["formula"].clone());
        object["symbols"].as_array().unwrap().iter().map(|mark| whole(&mark["pen"])).collect()
    };
    let line = "line2 0, 0, a, 0";
    // One of the script's own, that of an input, a choice, and the pen of the placement before any and once it asks for it.
    let object = drawn(&format!(
        "{line}\npen 3\n{line}\npen edge\n{line}\nif thick then pen 5\n{line}\npen symb_view_pen\n{line}\nother = symb_view_pen\n\
         if thick then other = edge\npen other\n{line}"
    ));
    let chosen = ["if(Input_thick,5,Input_edge)", "if(Input_thick,Input_edge,-1)"].map(|pen| json!(pen));
    assert_eq!(pens(&object), [json!(null), json!(3), json!("Input_edge"), chosen[0].clone(), json!(null), chosen[1].clone()], "{object}");
    let input = |name: &str| object["parameters"].as_array().unwrap().iter().find(|own| own["name"] == name).cloned();
    assert_eq!(input("Input_edge").map(|own| (own["kind"].clone(), own["value"].clone())), Some((json!("integer"), json!(7))));
    assert_eq!(input("Input_spare"), None, "one nothing is drawn with is no input");
    // The ground of a fill has its own, and with none lets through what is under it.
    let ring = "0,0,1, a,0,1, a,b,1, 0,b,1, 0,0,-1";
    let object = drawn(&format!("fill 65\npen 2\npoly2_b 5, 3, edge, ground, {ring}\npoly2_b 5, 3, edge, 21, {ring}"));
    assert_eq!(pens(&object), [json!("Input_ground"), json!(2), json!(21), json!(2)], "{object}");
    assert_eq!(object["symbols"][0]["visible"], "not((Input_ground)=(0))");
    assert!(object["symbols"][1]["visible"].is_null() && object["symbols"][2]["visible"].is_null(), "{object}");
    let object = drawn(&format!("fill 65\npoly2_b 5, 3, edge, nothing, {ring}\nfill 12\npoly2_b 5, 2, edge, ground, {ring}"));
    assert_eq!(pens(&object), [json!("Input_nothing"), json!(null), json!("Input_edge")], "{object}");
    assert_eq!(object["symbols"][0]["visible"], "not((Input_nothing)=(0))", "none until it is given one");
    // Keep all four pens editable even with more than 64 inputs.
    let many: String = (0..61).map(|n| format!("line2 0, n{n}, a, 0\n")).collect();
    let last = |object: &Value| pens(object).into_iter().skip_while(Value::is_null).collect::<Vec<_>>();
    let object =
        drawn(&format!("{many}pen spare\n{line}\npen ground\n{line}\npen nothing\n{line}\npen edge\n{line}\n{line}\nline2 1, 1, 2, 2"));
    let inputs = object["parameters"].as_array().unwrap();
    assert_eq!(
        (inputs.len(), inputs.iter().filter(|own| own["name"].as_str().unwrap().starts_with("Input_n")).count()),
        (66, 62),
        "{object}"
    );
    // Lines in one pen are joined, those in another are not.
    assert_eq!(
        last(&object),
        [json!("Input_spare"), json!("Input_ground"), json!("Input_nothing"), json!("Input_edge"), json!("Input_edge")],
        "{object}"
    );
}

#[test]
fn plan_text_budget_reserves_attributes_and_keeps_the_last_editable_caption() {
    let mut b = Builder::new();
    b.input_limit = 4;
    b.input("Width", "length", json!(600)).unwrap();
    b.input("Pen", "integer", json!(3)).unwrap();
    b.named.insert("Input_edge".into(), (source::LINE_STYLE, "3".into()));
    b.lettering.inputs.insert("Caption".into(), "Hall".into());
    b.push("symbols", json!({"line":[[0,0],["Width",0]], "pen":"Pen","style":"Input_edge"})).unwrap();
    b.push("symbols", json!({"text":{"at":[0,0],"height":2.5,"value":"{Caption}"}})).unwrap();
    assert!(!b.too_many_inputs());
    assert!(b.text_budget("").is_none());
    b.input("FontSize", "number", json!(3.)).unwrap();
    b.data["symbols"][1]["text"]["height"] = json!("FontSize");
    assert!(b.too_many_inputs());
    let (compact, held, preset) = b.text_budget("").unwrap();
    assert!(!compact && preset.is_none());
    assert_eq!(held, BTreeSet::from(["FontSize".to_owned()]));
}

#[test]
fn plan_text_budget_keeps_geometry_pens_patterns_and_optional_fields() {
    let entry = Entry {
        path: "Parts.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    own.constant("edge".into(), "9".into()).unwrap();
    own.named.insert("edge".into(), source::LINE_STYLE);
    own.constant("ink".into(), "4".into()).unwrap();
    own.pens.insert("ink".into());
    let mut script = "pen ink\nline_type edge\n".to_string();
    for i in 0..62 {
        own.scalar(&format!("x{i}"), "length", 75.).unwrap();
        script.push_str(&format!("line2 x{i},0,x{i},1\n"));
    }
    own.scalar("size", "number", 3.).unwrap();
    script.push_str("define style \"caption\" \"Arial\",size,1,0\nstyle \"caption\"\ntext2 0,0,\"Name\"");
    own.by_role.insert("2DSC".into(), script);
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    let names = def["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<BTreeSet<_>>();
    assert_eq!(names.len(), 65, "{names:?}");
    assert!(names.contains("Input_size"));
    assert!(
        names.contains("Input_edge") && names.contains("Input_ink") && (0..62).all(|i| names.contains(format!("Input_x{i}").as_str())),
        "{names:?}"
    );
    assert_eq!(def["symbols"][62]["text"]["value"], "Name");
    assert!(!result.issues.iter().any(|issue| issue.contains("limit")), "{:?}", result.issues);
}

#[test]
fn plan_text_budget_counts_body_materials_and_plan_styles_before_adding_pen_controls() {
    let entry = Entry {
        path: "Panel.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    for (name, kind) in [("edge", source::LINE_STYLE), ("surface", source::MATERIAL)] {
        own.constant(name.into(), "9".into()).unwrap();
        own.named.insert(name.into(), kind);
    }
    own.constant("ink".into(), "4".into()).unwrap();
    own.pens.insert("ink".into());
    let mut script = "pen ink\nline_type edge\n".to_string();
    for i in 0..62 {
        own.scalar(&format!("x{i}"), "length", 75.).unwrap();
        script.push_str(&format!("line2 x{i},0,x{i},1\n"));
    }
    own.by_role.insert("2DSC".into(), script);
    own.by_role.insert("3DSC".into(), "material surface\nblock 1,1,1".into());
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    assert_eq!(def["parameters"].as_array().unwrap().len(), 65);
    assert_eq!(def["forms"][0]["material"], "Input_surface");
    assert_eq!(def["symbols"][0]["style"], "Input_edge");
    assert_eq!(def["symbols"][0]["pen"], "Input_ink");
}

#[test]
fn plan_text_budget_keeps_both_sets_of_controls_with_their_attributes() {
    let entry = Entry {
        path: "Guide.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    own.constant("edge".into(), "9".into()).unwrap();
    own.named.insert("edge".into(), source::LINE_STYLE);
    own.scalar("detailed", "yesno", 1.).unwrap();
    let mut script = "line_type edge\n".to_string();
    for i in 0..32 {
        own.scalar(&format!("near{i}"), "length", 250.).unwrap();
        own.scalar(&format!("far{i}"), "length", 100.).unwrap();
        script.push_str(&format!("if detailed then x=near{i} else x=far{i}\nline2 x,0,x,1\n"));
    }
    script.push_str("text2 0,0,\"Guide\"");
    own.by_role.insert("2DSC".into(), script);
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    let names = def["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap()).collect::<BTreeSet<_>>();
    assert!(names.contains("Input_edge") && (0..32).all(|i| names.contains(format!("Input_near{i}").as_str())), "{names:?}");
    assert!(names.contains("Input_detailed") && (0..32).all(|i| names.contains(format!("Input_far{i}").as_str())));
    assert_eq!(names.len(), 66);
}

#[test]
fn plan_text_budget_compacts_conditional_captions_before_holding_a_switch() {
    let entry = Entry {
        path: "Options.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut own = source::Scripts::default();
    own.scalar("show", "yesno", 1.).unwrap();
    let n = MAX_SYMBOLS / 2;
    own.by_role.insert("2DSC".into(), format!("if show then s=\"A\" else s=\"B\"\nfor i=1 to {n}\ntext2 i,0,s\nnext i\nline2 0,0,1,1"));
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    let def = result.definition.unwrap();
    assert_eq!(def["parameters"][0]["name"], "Input_show", "{:?}", result.issues);
    assert_eq!(def["symbols"].as_array().unwrap().len(), n + 1, "{:?}", result.issues);
    assert!(def["symbols"][0]["text"]["overrides"]["choices"].is_object());
    assert!(def["symbols"][n]["line"].is_array());
}

#[test]
fn a_plan_with_too_many_marks_keeps_its_lines_before_its_blank_fills() {
    let mut b = Builder::new();
    let n = MAX_SYMBOLS / 2 + 1;
    for i in 0..n {
        b.push("symbols", json!({"fill":{"rings":[]},"mask":true})).unwrap();
        b.push("symbols", json!({"line":[[i, 0], [i, 1]]})).unwrap();
    }
    let mut issues = Vec::new();
    assert!(!search::crowded(&b));
    assert_eq!(b.keep_plan_prefix(&mut issues), 0);
    assert_eq!((b.data["symbols"].as_array().map(Vec::len), issues.len()), (Some(n), 1));
}

/// A door or a window of our own, 900 by 2100, translated as a library part. `place` is what a project says of its wall.
fn hosted(signature: &str, scripts: [&str; 2], place: Value) -> Value {
    let opening = (!place.is_null()).then(|| serde_json::from_value(place).unwrap());
    let sizes_mm = [("A", 900.), ("B", 2100.)].map(|(name, mm)| (name.to_owned(), mm)).into();
    let part = Part { signature: signature.into(), placeable: true, sizes_mm, opening, ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let mut own = source::Scripts::default();
    for (role, script) in ["3DSC", "2DSC"].into_iter().zip(scripts) {
        own.by_role.insert(role.into(), script.into());
    }
    own.scalar("gs_frame_thk", "length", 70.).unwrap();
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
    result.definition.unwrap_or_else(|| panic!("{:?}: {scripts:?}", result.issues))
}

#[test]
fn what_the_parameter_script_works_out_follows_the_others() {
    let run = |top: f64, vl: &str| {
        let sizes_mm = [("A", 900.), ("B", 2100.)].map(|(name, mm)| (name.to_owned(), mm)).into();
        let part = Part { signature: "GSYM".into(), placeable: true, sizes_mm, ..Part::default() };
        let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
        let mut own = source::Scripts::default();
        own.by_role.insert("3DSC".into(), "block a, top, 1".into());
        own.by_role.insert("VLSC".into(), vl.into());
        own.scalar("top", "length", top).unwrap();
        let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
        let object = result.definition.unwrap_or_else(|| panic!("{:?}: {vl}", result.issues));
        let names = object["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<Vec<_>>();
        (names, object["forms"][0]["profile"][2][1].as_str().unwrap().to_owned())
    };
    let tied = "values 'a' range [0.1,]\nif GLOB_MODPAR_NAME = 'top' then\nparameters b = top + 0.1\nelse\ntop = b - 0.1\n\
                parameters top = top\nendif\nlock 'top'";
    let (names, top) = run(2000., tied);
    assert_eq!(names, ["Width", "Depth"]);
    assert!(top.contains("Depth") && top.contains("0.1"), "{top}");
    // One value or another, whatever the inputs.
    let (names, top) = run(1000., "if a < 2 then parameters top = 1 else parameters top = 3");
    assert_eq!(names, ["Width"]);
    assert!(top.contains("<(2)") && top.contains("if(") && top.contains('3'), "{top}");
    // One the part has another value of was set otherwise, and one kept in bounds is still typed in.
    for (value, vl) in [(1900., tied), (1000., "if top < 0.5 then parameters top = 0.5"), (1000., "parameters top = 'text'")] {
        let (names, top) = run(value, vl);
        assert_eq!(names, ["Width", "Input_top"], "{vl}");
        assert!(top.contains("Input_top"), "{top}");
    }
}

#[test]
fn a_door_stands_in_its_wall() {
    let scripts = ["addx -a / 2\nblock a, b, gs_frame_thk", "rect2 -a / 2, 0, a / 2, -gs_frame_thk"];
    let door = hosted("DSYM", scripts, Value::Null);
    assert_eq!(door["category"], "door");
    // Its height goes up and its depth into the wall, which lies towards smaller y.
    let form = &door["forms"][0];
    assert_eq!(form["plane"], "xz", "{form}");
    assert!(form["profile"][2][1].as_str().unwrap().contains("Height"), "{form}");
    let [from, to] = ["from", "to"].map(|key| form[key].as_str().unwrap());
    assert!(from.starts_with("(Face)+(min(0,") && from.contains("Input_gs_frame_thk") && to.starts_with("(Face)+(max(0,"), "{form}");
    assert!(door["symbols"].to_string().contains("Face"), "{door}");
    let local = |def: &Value, name: &str| {
        let own = def["locals"].as_array().unwrap().iter().find(|l| l["name"] == name).unwrap();
        own["formula"].as_str().unwrap().to_owned()
    };
    assert_eq!([local(&door, "Wall_Thickness"), local(&door, "Face")], ["Wall Thickness", "Wall Thickness / 2 - Reveal"]);
    let names =
        |def: &Value| def["parameters"].as_array().unwrap().iter().map(|p| p["name"].as_str().unwrap().to_owned()).collect::<BTreeSet<_>>();
    assert_eq!(names(&door), ["Height", "Input_gs_frame_thk", "Reveal", "Width"].map(String::from).into());
    // One set back from the other side has its frame's far face there.
    let turned = hosted("DSYM", scripts, json!({"kind":"window","reveal_side":true,"reveal_mm":40,"wall_thickness_mm":300}));
    assert_eq!(turned["category"], "window");
    let face = local(&turned, "Face");
    assert!(face.starts_with("Reveal + (") && face.contains("Input_gs_frame_thk") && face.ends_with("- Wall Thickness / 2"), "{face}");
    let reveal = turned["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Reveal").unwrap();
    assert_eq!(reveal["value"], 40.);
}

#[test]
fn a_door_reads_its_builtin_reveal_separately_from_the_frame_inset() {
    let draw = |enabled| {
        let place = json!({"kind":"door","wall_thickness_mm":300,"reveal_mm":140,
            "built_in_reveal":{"enabled":enabled,"head_mm":60,"sill_mm":12,"left_mm":30,"right_mm":50}});
        let script = "block a,b,gs_frame_thk\nif wido_reveal_on then\nblock wido_left_jamb,wido_right_jamb,wido_head_depth\nendif";
        let plan = "line2 wido_left_jamb,wido_thres_depth,1+wido_right_jamb,wido_head_depth";
        hosted("DSYM", [script, plan], place)
    };
    let off = draw(false);
    let on = draw(true);
    assert_eq!(off["forms"].as_array().unwrap().len(), 1);
    assert_eq!(on["forms"].as_array().unwrap().len(), 2);
    assert_eq!(on["forms"][0], off["forms"][0]);
    assert_eq!(off["symbols"][0]["line"][0][0], "0");
    assert_eq!(off["symbols"][0]["line"][1][0], "1000");
    assert_eq!(off["symbols"][0]["line"][0][1], off["symbols"][0]["line"][1][1]);
    assert_eq!(on["parameters"], off["parameters"]);
    let line = &on["symbols"][0]["line"];
    assert_eq!(line[0][0], "30");
    assert_eq!(line[1][0], "1050");
    assert!(line[0][1].as_str().unwrap().contains("12"), "{line}");
    assert!(line[1][1].as_str().unwrap().contains("60"), "{line}");
    assert_eq!(on["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Reveal").unwrap()["value"], 140.);
}

#[test]
fn a_door_reads_its_wall() {
    // A lining as deep as the wall is, however thick that comes to be.
    let door = hosted("DSYM", ["addz -wido_sill\nblock 0.02, b, wall_thickness", ""], Value::Null);
    let form = door["forms"][0].to_string();
    assert!(form.contains("Wall_Thickness") && form.contains("Reveal"), "{form}");
    // One that counts by it keeps the wall and the depth it has.
    let door =
        hosted("DSYM", ["for i = 1 to wall_thickness * 10\nblock 0.02, b, 0.05\naddx 0.1\nnext i", ""], json!({"wall_thickness_mm":300}));
    assert_eq!(door["forms"].as_array().unwrap().len(), 3);
    assert_eq!(door["locals"], json!([{"name":"Face","formula":"Wall Thickness / 2 - Reveal"}]));
    let door = hosted("DSYM", ["for i = 1 to wido_sill * 10\nblock 0.02, b, 0.05\naddx 0.1\nnext i", ""], json!({"reveal_mm":200}));
    assert!(door["parameters"].as_array().unwrap().contains(&json!({"name":"Reveal","kind":"length","formula":"200"})), "{door}");
}

#[test]
fn the_view_options_nobody_has_chosen_hide_nothing_of_a_part() {
    let detail = "if glob_preview_mode = 1 | glob_preview_mode = 3 then\ndetail = 2\nelse\ndetail = 0\n\
                  found = libraryglobal('view', 'detail', detail)\nendif\nif detail = 0 then end\nblock a, b, detail";
    let forms = |script: &str| hosted("DSYM", [script, "line2 0, 0, a, 0"], Value::Null)["forms"].as_array().unwrap().clone();
    let door = forms(detail);
    assert_eq!(door.len(), 1, "{door:?}");
    // What only the dialog shows is no part of the door.
    let sample = "block a, b, 0.05\nif glob_preview_mode = 1 then\nblock a, b, 1\nelse\nfound = 0\nendif";
    assert_eq!(forms(sample).len(), 1);
}

fn arch_hole(bottom_x: &str, spring: &str, crown: &str) -> Value {
    let hole = format!(
        "wallhole 8, 1, {bottom_x},0,15, 0.6,{spring},15, 0,{spring},900, 0,{crown},3015, \
         0,{spring},900, -0.6,{spring},3015, -0.6,0,15, {bottom_x},0,-1"
    );
    let door = hosted("DSYM", [&hole, ""], Value::Null);
    door["forms"].as_array().unwrap().iter().find(|f| f["cuts"] == "host" && !f["sketch"].is_null()).unwrap().clone()
}

#[test]
fn opening_arc_divisions_require_a_current_resolution_directive() {
    let cut = |settings: &str| {
        let script = format!(
            "{settings}\nwallhole 8, 1, 0.6,0,15, 0.6,0.2,15, 0,0.2,900, 0,0.8,3015, \
             0,0.2,900, -0.6,0.2,3015, -0.6,0,15, 0.6,0,-1"
        );
        let door = hosted("DSYM", [&script, ""], Value::Null);
        door["forms"].as_array().unwrap().iter().find(|f| f["cuts"] == "host" && !f["sketch"].is_null()).unwrap().clone()
    };
    let explicit = cut("resol 27 / 3");
    assert_eq!(explicit["circle_segments"], json!(9.));
    assert_eq!(explicit["nearest_arc_segments"], json!(1.));
    for mode in ["", "resol 0", "resol 9\ntoler 0.01"] {
        assert!(cut(mode).get("nearest_arc_segments").is_none(), "{mode}");
    }
    assert_eq!(cut("toler 0.01\nresol 11")["nearest_arc_segments"], json!(1.));
    // Both branches keep nine segments, but only one still has a current
    // RESOL. Only the indicator, not the segment count, can tell them apart.
    let one_arm = cut("resol 9\nif a > 0.8 then toler 0.01");
    assert_eq!(one_arm["circle_segments"], json!(9.));
    assert!(one_arm["nearest_arc_segments"].as_str().is_some_and(|rule| rule.contains("if(")), "{one_arm}");
    let conditional = cut("if a > 0.8 then resol 9");
    assert!(conditional["nearest_arc_segments"].is_string(), "{conditional}");
}

#[test]
fn an_arched_wall_hole_keeps_its_curve_when_the_sill_crosses_it() {
    let hole = arch_hole("0.6", "-0.2", "0.4");
    let lines = &hole["sketch"];
    assert_eq!(lines.as_array().unwrap().len(), 5);
    assert!(!lines[1]["turn"].is_null() && !lines[2]["turn"].is_null());
    assert_eq!(lines[0]["start"], lines[0]["end"]);
    assert_eq!(lines[3]["start"], lines[3]["end"]);
    assert_eq!(lines[4]["end"], lines[0]["start"]);
    assert_eq!(lines[4]["start"], lines[3]["end"]);
    assert_eq!(lines[1]["end"][1], "400");
    assert_eq!(hole["profile_bounds"][1], "0");

    // Raising and lowering the crown must still work after conversion.
    let live = arch_hole("0.6", "b - 0.6", "b");
    assert!(live["profile_bounds"][1].is_string(), "{live}");
    assert_ne!(live["sketch"][0]["start"][1], "0");
    assert_ne!(live["sketch"][0]["start"][1], live["sketch"][0]["end"][1]);
}

#[test]
fn an_arched_wall_hole_leaves_a_sloping_jamb_and_an_uncrossed_sill_alone() {
    for hole in [arch_hole("0.75", "-0.2", "0.4"), arch_hole("0.6", "0.2", "0.8")] {
        assert!(hole["profile_bounds"].is_null());
        assert_eq!(hole["sketch"][0]["start"][1], "0");
        assert_ne!(hole["sketch"][0]["end"][1], "0");
    }
}

#[test]
fn dynamic_cut_method_preserves_the_static_tools_their_guard_and_targets() {
    let shape = |method: &str, x: &str, z: &str| {
        format!("block 2,1,1\nif flag then\ncutform 4,{method},34,{x},0,{z},0.25, 0,0,7, 1,0,7, 1,1,7, 0,1,7\nblock 1,1,1\ncutend\nendif")
    };
    let script = format!(
        "if a > 0.6 then
        how = 3
        shift = 0.5
        tip = 2
    else
        how = 1
        shift = 0
        tip = 1
    endif
    {}",
        shape("how", "shift", "tip")
    );
    let live = model(&script);
    let tools: Vec<_> = live.iter().filter(|v| v["void"] == true).collect();
    assert_eq!(tools.len(), 2, "{live:?}");
    assert!(live[0]["group"].is_null());
    for (method, x, z) in [("1", "0", "1"), ("3", "0.5", "2")] {
        let fixed = model(&shape(method, x, z)).into_iter().find(|f| f["void"] == true).unwrap();
        let mut own = live.iter().find(|f| f["void"] == true && f["top"].is_null() == (method == "1")).unwrap().clone();
        assert_eq!(own["cut_groups"], json!([live[1]["group"]]));
        assert_eq!(own["inside"], true);
        let seen = own["visible"].as_str().unwrap();
        assert!(seen.contains("Flag") && seen.contains("Width") && seen.contains(&format!("=({method})")), "{seen}");
        own["visible"] = fixed["visible"].clone();
        assert_eq!(own, fixed);
    }
}

#[test]
fn dynamic_cut_method_resolves_negated_offsets_and_only_proven_axial_directions() {
    let script = "if flag then
        how = 3
        shift = 0.5
        tip = -2
    else
        how = 1
        shift = 0
        tip = -a
    endif
    if a > 0.1 and a < 2 then
        cutform 4,how,18,-shift,0,tip,0.25, 0,0,7, 1,0,7, 1,1,7, 0,1,7
        block 1,1,1
        cutend
    endif";
    let forms = model(script);
    let prism = forms.iter().find(|f| f["void"] == true && f["top"].is_null()).unwrap();
    assert_eq!(prism["reach"], "above");
    assert_eq!(prism["from"], "-250");
    let taper = forms.iter().find(|f| f["top"].is_array()).unwrap();
    assert_eq!(taper["sketch"][0]["start"], json!(["-62.5", "0"]));
    assert!(stop(&script.replace("a > 0.1 and ", "")).ends_with("dynamic cutting direction"));
    assert!(stop(&script.replace("tip = -a", "tip = 0")).ends_with("invalid cutting direction"));
}

#[test]
fn dynamic_cut_method_keeps_scaled_vertical_niches_live_and_checks_the_axis() {
    let script = "gain = max(1, a*3)
        wallniche 4,1,18,0,0,-gain,0.2, 0,0,7, a,0,7, a,2,7, 0,2,7";
    let draw = |s: &str| run_in("DSYM", "3DSC", s);
    let down = draw(script).unwrap();
    let up = draw(&script.replace("-gain", "gain")).unwrap();
    assert_eq!(down.forms.len(), 1);
    assert_eq!(up.forms.len(), 1);
    assert_ne!(down.forms[0]["from"], up.forms[0]["from"]);
    for arm in [down, up] {
        assert!(arm.needs.is_empty(), "{:?}", arm.needs);
        assert!(arm.forms[0]["visible"].is_string());
        assert!(arm.locals.iter().any(|(_, f)| f.contains("max(")));
    }
    for bad in [script.replace("max(1,", "max(0,"), script.replace("0,0,-gain", "1,0,-gain")] {
        assert!(draw(&bad).err().unwrap().ends_with("dynamic cutting direction"));
    }
}

#[test]
fn dynamic_cut_method_keeps_a_size_dependent_niche_with_a_logical_allowance() {
    let script = "reach = 0.25 + 0.08 * (flag and a > 0.7)
        wallniche 4,1,18,0,0,-reach,0.2, 0,0,7, a,0,7, a,2,7, 0,2,7";
    let draw = |s: &str| run_in("DSYM", "3DSC", s);
    let result = draw(script).unwrap();
    assert_eq!(result.forms.len(), 1);
    assert!(result.needs.is_empty(), "{:?}", result.needs);
    // Without the fixed length this axis can vanish. If the allowance
    // can reverse it, the two sweeps are different as well.
    for bad in [script.replace("0.25 +", "0 +"), script.replace("0.25 +", "-0.04 +")] {
        assert!(draw(&bad).err().unwrap().ends_with("dynamic cutting direction"));
    }
}

#[test]
fn dynamic_cut_method_removes_only_a_proven_common_scale_from_an_oblique_sweep() {
    let draw = |way: &str| {
        let script = format!(
            "pitch = max(0.5,a)
            reach = max(1,2*a)
            wallniche 4,1,18,{way},0.3, 0,0,7, 1,0,7, 1,2,7, 0,2,7"
        );
        run_in("DSYM", "3DSC", &script)
    };
    let mut scaled = draw("-(pitch*reach),pitch*reach,-(pitch/0.5*reach)").unwrap();
    let direct = draw("-0.5,0.5,-1").unwrap();
    assert_eq!(scaled.forms.len(), 1);
    assert!(scaled.forms[0].as_object_mut().unwrap().remove("visible").is_some());
    assert_eq!(scaled.forms, direct.forms);
    for way in ["pitch,0,reach", "a,0,a", "pitch*reach,pitch,2*pitch*reach"] {
        assert!(draw(way).err().unwrap().ends_with("dynamic cutting direction"), "{way}");
    }
}

#[test]
fn placement_nominal_width_drives_the_plan_and_oblique_cut_with_a_declared_minimum() {
    let read = |lower: &str| {
        let sizes_mm = [("A".into(), 800.), ("B".into(), 1200.)].into();
        let part = Part { signature: "WSYM".into(), placeable: true, sizes_mm, ..Part::default() };
        let entry = Entry { path: "Sloping reveal.gsm".into(), part: Some(part), ..Entry::default() };
        let mut own = source::Scripts::default();
        own.by_role.insert("VLSC".into(), format!("values 'a' range [{lower}, ]"));
        own.by_role.insert("2DSC".into(), "line2 0,0,a,0".into());
        own.by_role.insert(
            "3DSC".into(),
            "block a,b,0.07
wallniche 4,1,18,-a,0,-2*a,0.1, 0,0,7, a,0,7, a,b,7, 0,b,7"
                .into(),
        );
        let (made, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
        let object = made.definition.unwrap_or_else(|| panic!("{:?}", made.issues));
        let width = object["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Width").unwrap().clone();
        assert!(object["forms"].as_array().unwrap().iter().any(|form| form["cuts"] == "host"));
        (width, object["symbols"].to_string())
    };
    let (width, plan) = read("0.3");
    assert_eq!(width["input"]["min"], 300.);
    assert_eq!(width["value"], 800.);
    assert!(plan.contains("Width"));
    // The zero vector has no direction. The default alone is insufficient.
    assert!(read("0").0["formula"].is_string());
}

#[test]
fn dynamic_cut_method_splits_a_nonzero_vertical_axis_only_for_the_guarded_vector() {
    let script = "if flag then
        how = 3
        shift = 0.5
        tip = -2
    else
        how = 1
        shift = 0
        tip = -(a-1)
    endif
    if abs(shift^2 + tip^2) > 0.0001 then
        wallniche 4,how,18,-shift,0,tip,a-1, 0,0,7, 1,0,7, 1,1,7, 0,1,7
    endif";
    let drawn = run_in("DSYM", "3DSC", script).unwrap();
    let prisms: Vec<_> = drawn.forms.iter().filter(|v| v["profile"].is_array()).collect();
    assert_eq!(prisms.len(), 2, "{:?}", drawn.forms);
    assert_eq!(drawn.forms.iter().filter(|v| v["top"].is_array()).count(), 1);
    let expand = |text: &str| drawn.locals.iter().find(|(name, _)| name == text).map_or_else(|| text.to_owned(), |(_, f)| f.clone());
    let tests = prisms.iter().map(|p| expand(p["visible"].as_str().unwrap())).collect::<Vec<_>>();
    assert!(tests.iter().any(|test| test.contains(")<(0)")), "{tests:?}");
    assert!(tests.iter().any(|test| test.contains(")>(0)")), "{tests:?}");
    assert_ne!(prisms[0]["from"], prisms[1]["from"]);
    assert_ne!(prisms[0]["to"], prisms[1]["to"]);
    for bad in [script.replace("tip^2", "(tip+1)^2"), script.replace("shift^2", "(shift+1)^2"), script.replace("0.0001", "0")] {
        let why = run_in("DSYM", "3DSC", &bad).err().unwrap();
        assert!(why.ends_with("dynamic cutting direction"), "{why}");
    }
}

#[test]
fn dynamic_cut_method_taper_orders_both_profiles_with_their_elevations() {
    let drawn = run_in(
        "GSYM",
        "3DSC",
        "if flag then
        tip = -2
    else
        tip = 3
    endif
    cutform 4,3,2,0.5,0,tip,0, 0,0,7, 1,0,7, 1,1,7, 0,1,7
    block 1,1,1
    cutend",
    )
    .unwrap();
    let tool = drawn.forms.iter().find(|f| f["void"] == true).unwrap();
    let shared = Shared::default();
    shared.list.borrow_mut().extend(drawn.locals);
    for (guard, want) in [("Flag", [-1999.8, 0., 499.95, 0.]), ("not(Flag)", [0., 2999.7, 0., 499.95])] {
        let values = [&tool["from"], &tool["to"], &tool["sketch"][0]["start"][0], &tool["top"][0]["start"][0]];
        for (expr, expected) in values.into_iter().zip(want) {
            let actual = settled(&shared, &Some(guard.into()), expr.as_str().unwrap()).unwrap();
            assert!((actual - expected).abs() < 1e-8, "{guard}: {actual} instead of {expected}");
        }
    }
}

#[test]
fn dynamic_cut_method_does_not_merge_wall_profiles_or_extend_an_empty_cut() {
    let ring = "0,0,7, 1,0,7, 1,1,7, 0,1,7";
    let niche = format!("wallniche 4,1+2*(a>1),2,0,0,2,0.2, {ring}");
    let holes = run_in("DSYM", "3DSC", &niche).unwrap().forms;
    assert_eq!(holes.len(), 2, "{holes:?}");
    assert!(holes.iter().all(|v| v["cuts"] == "host" && v["visible"].as_str().unwrap().contains("Width")));
    assert_ne!(holes[0]["visible"], holes[1]["visible"]);
    assert!(holes.iter().any(|v| v["profile"].is_array()));
    assert!(holes.iter().any(|v| v["top"].is_array()));
    let cut = |method: &str| format!("cutform 4,{method},2,0,0,2,0, {ring}\nblock 1,1,1\ncutend");
    let forms = model(&cut("1+(a>1)"));
    let tools: Vec<_> = forms.iter().filter(|f| f["void"] == true).collect();
    assert_eq!(tools.len(), 1);
    assert!(tools[0]["top"].is_array());
    assert!(tools[0]["visible"].as_str().unwrap().contains("=(2)"));
    assert!(stop(&cut("1+3*(a>1)")).ends_with("invalid cutting shape"));
    assert!(stop(&cut("a")).ends_with("dynamic cutting shape"));
}

#[test]
fn dynamic_cut_status_keeps_a_niche_depth_live_across_the_reveal_threshold() {
    let hole = |status: &str| {
        let script = format!("wallniche 4,1,{status}, 0,0,-1,wall_thickness-wido_sill, 0,0,15, a,0,15, a,1,15, 0,1,15");
        hosted("WSYM", [&script, ""], json!({"wall_thickness_mm":360, "reveal_mm":70}))
    };
    let live = hole("2 + 8 * (wido_sill < 0.0001) + 16");
    let reveal = live["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Reveal").unwrap();
    assert!(reveal["formula"].is_null(), "{reveal}");
    assert_eq!(live["forms"].as_array().unwrap().len(), 1);
    let form = &live["forms"][0];
    let (semi, through) = (hole("18"), hole("26"));
    let (semi, through) = (&semi["forms"][0], &through["forms"][0]);
    assert_eq!(form["cuts"], "host");
    assert_eq!(form["profile"], semi["profile"]);
    for bound in ["from", "to"] {
        if semi[bound] == through[bound] {
            assert_eq!(form[bound], semi[bound]);
        } else {
            assert_ne!(form[bound], semi[bound]);
            assert_ne!(form[bound], through[bound]);
        }
    }
    let formulas = live.to_string();
    assert!(formulas.contains("0.0001") && formulas.contains("=(18)") && formulas.contains("Reveal / 1000"), "{formulas}");
}

#[test]
fn dynamic_cut_status_preserves_the_outer_guard_boolean_operation_and_cut_group() {
    let shapes =
        model("block 2,1,1\nif flag then\ncutform 4,1,34+16*(a>1),0,0,1,0.2, 0,0,7, 1,0,7, 1,1,7, 0,1,7\nblock 1,1,1\ncutend\nendif");
    let tools: Vec<_> = shapes.iter().filter(|v| v["void"] == true).collect();
    assert_eq!(tools.len(), 2, "{shapes:?}");
    assert_eq!(tools[0]["cut_groups"], tools[1]["cut_groups"]);
    assert!(shapes[0]["group"].is_null());
    assert!(!shapes[1]["group"].is_null());
    assert_eq!(tools[0]["cut_groups"], json!([shapes[1]["group"]]));
    assert!(tools.iter().all(|v| v["inside"] == true && v["visible"].as_str().is_some_and(|s| s.contains("Flag") && s.contains("Width"))));
    assert_ne!(tools[0]["visible"], tools[1]["visible"]);
    assert!(tools.iter().any(|v| v["reach"] == "below"));
    assert!(tools.iter().any(|v| v["reach"].is_null()));
}

#[test]
fn dynamic_cut_status_keeps_the_material_stride_and_reports_unsupported_attribute_changes() {
    // The switches for the side material and the depth are independent.
    // Each arm fixes the stride, but must keep both possible depths.
    let guarded = "mode=2+256*flag+16*(a>1)
        if flag then
            cutform 4,1,mode,0,0,1,0.3, 0,0,7,2, 1,0,7,3, 1,1,7,4, 0,1,7,5
        else
            cutform 4,1,mode,0,0,1,0.3, 0,0,7, 1,0,7, 1,1,7, 0,1,7
        endif
        block 2,2,2
        cutend";
    let drawn = run_in("GSYM", "3DSC", guarded).unwrap();
    let tools: Vec<_> = drawn.forms.iter().filter(|v| v["void"] == true).collect();
    assert_eq!(tools.len(), 4, "{tools:?}");
    assert!(tools.iter().all(|v| v["profile"].as_array().is_some_and(|p| p.len() == 4)));
    assert_eq!(tools.iter().filter(|v| v["reach"] == "below").count(), 2);
    assert!(drawn.issues.iter().any(|e| e.contains("cut side materials")));
    let script = "cutform 4,1,274+8*(a>1),0,0,1,0.1, 0,0,7,2, 1,0,7,3, 1,1,7,4, 0,1,7,5\nblock 1,1,1\ncutend";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.issues.iter().any(|e| e.contains("cut face attributes")));
    assert!(drawn.issues.iter().any(|e| e.contains("cut side materials")));
    assert_eq!(drawn.forms.iter().filter(|v| v["void"] == true && v["profile"].as_array().is_some_and(|p| p.len() == 4)).count(), 2);
    for (status, why) in [("2+8*(a>1)", "unsupported cutting status"), ("2+256*(a>1)", "dynamic cutting attributes")] {
        assert!(stop(&script.replace("274+8*(a>1)", status)).ends_with(why), "{status}");
    }
    let intersection = "wallniche 4,1,2+32*(a>1),0,0,1,0.1, 0,0,7, 1,0,7, 1,1,7, 0,1,7";
    for status in ["2+32*(a>1)", "34"] {
        let error = run_in("DSYM", "3DSC", &intersection.replace("2+32*(a>1)", status)).err().unwrap();
        assert!(error.ends_with("unsupported wall niche intersection"), "{error}");
    }
}

#[test]
fn dynamic_cut_status_does_not_extend_an_empty_cut_to_all_depths() {
    let script = "cutform 4,1,66+16*(a>1),0,0,1,0, 0,0,7, 1,0,7, 1,1,7, 0,1,7\nblock 1,1,1\ncutend";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.issues.iter().any(|e| e.contains("cut edge visibility")));
    let tools: Vec<_> = drawn.forms.iter().filter(|v| v["void"] == true).collect();
    assert_eq!(tools.len(), 1);
    assert_eq!(tools[0]["reach"], "below");
    assert!(tools[0]["visible"].as_str().is_some_and(|s| s.contains("Width") && s.contains("=(82)")));
}

#[test]
fn a_door_cuts_its_wall() {
    // Nothing but a hole is an opening all the same.
    let empty = hosted("DSYM", ["", ""], Value::Null);
    let holes = |def: &Value| def["forms"].as_array().unwrap().iter().filter(|f| f["cuts"] == "host").cloned().collect::<Vec<_>>();
    assert_eq!((holes(&empty).len(), empty["forms"].as_array().unwrap().len()), (1, 1));
    // A door with a body of its own has the hole every door has, unsaid.
    assert!(holes(&hosted("DSYM", ["block a, b, 0.05", ""], Value::Null)).is_empty());
    // Its own holes stand for that one. A wider one goes through the wall and a niche as far as it says.
    let own = "wallhole 4, 1, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nwallniche 4, 1, 2, 0, 0, 1, 0.12, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let door = hosted("DSYM", [own, ""], Value::Null);
    let cuts = holes(&door);
    assert_eq!(cuts.len(), 2, "{cuts:?}");
    assert!(cuts.iter().all(|cut| cut["void"] == true && cut["plane"] == "xz" && cut.get("reach").is_none()), "{cuts:?}");
    assert_eq!([&cuts[0]["from"], &cuts[0]["to"]], ["-Wall Thickness / 2 - 2", "Wall Thickness / 2 + 2"]);
    assert!(cuts[1]["from"].as_str().unwrap().contains("Face") && cuts[1]["to"] == "Face", "{}", cuts[1]);
    // One without an end goes past the wall, and has a length where it starts beyond a thin one.
    let endless = "wallniche 4, 1, 18, 0, 0, 1, 0.12, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let cuts = holes(&hosted("DSYM", [endless, ""], Value::Null));
    let ends = ["from", "to"].map(|key| cuts[0][key].as_str().unwrap());
    assert!(ends.iter().any(|end| end.starts_with("max(Wall Thickness / 2 + 2, (") && end.ends_with(") + 1)")), "{ends:?}");
    // One of its own for some inputs only leaves the usual one for the others.
    let some = "if a > 1 then wallhole 4, 1, -a, 0, 15, a, 0, 15, a, b, 15, -a, b, 15\nblock a, b, 0.05";
    let cuts = holes(&hosted("DSYM", [some, ""], Value::Null));
    assert_eq!(cuts.len(), 2);
    let test = cuts[1]["visible"].as_str().unwrap();
    assert_eq!(cuts[0]["visible"], format!("not(or({test},0))"));
}

#[test]
fn a_tube_that_runs_back_along_itself_ends_there_and_starts_anew() {
    let square = "0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, 0, 0, 0";
    let back = model(&format!("tube 5, 5, 51, {square}, -1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0.5, 0, 0, 0, 0.4, 0, 0, 0"));
    assert_eq!(back.len(), 2);
    assert!(back.iter().all(|form| form.get("allow_surface").is_none()), "{back:?}");
}

#[test]
fn flat_faces_and_their_edges_are_read_as_loosely_as_they_are_written() {
    // A disc, and a hole that says where it starts.
    let disc = model("circle a");
    assert_eq!((disc[0]["allow_surface"].clone(), disc[0]["sketch"].as_array().map(Vec::len)), (json!(true), Some(1)));
    let tray = |start: &str| {
        let hole = format!("0.3,0.1,{start}, 1.7,0.1,0, 1.7,0.9,0, 0.3,0.9,0, 0.3,0.1,-1");
        model(&format!("poly_ 10, 0,0,0, 2,0,0, 2,1,0, 0,1,0, 0,0,-1, {hole}"))[0]["sketch"].clone()
    };
    assert!(tray("0").is_array());
    assert_eq!(tray("600"), tray("0"));
    // Flags that mean nothing change nothing.
    let plain = |flag: &str| model(&format!("prism_ 4, 1, 0,0,15, 1,0,{flag}, 1,1,15, 0,1,15"))[0]["profile"].clone();
    assert_eq!(plain("15"), plain("31"));
}

/// Whether every side of a body's faces meets another one the other way round.
fn is_solid(form: &Value) -> bool {
    form.get("polyhedron").is_some() && form.get("allow_surface").is_none()
}

#[test]
fn an_upright_section_keeps_its_width_round_the_corners_of_its_path() {
    let square = "0, 0, 0, 0.1, 0, 0, 0.1, 0.2, 0, 0, 0.2, 0, 0, 0, 0";
    // Along X, then along Y. The first and the last point only say which way the ends look.
    let path = "-1, 0, 0, 0, 0, 0, 1, 0, 0.5, 1, 1, 0.5, 1, 2, 0.5";
    let tube = model(&format!("tubea 5, 5, 3, {square}, {path}"));
    assert!(is_solid(&tube[0]), "{tube:?}");
    let points: Vec<P3> = serde_json::from_value(tube[0]["polyhedron"]["points"].clone()).unwrap();
    let has = |p: P3| points.iter().any(|q| p.iter().zip(q).all(|(a, b)| (a - b).abs() < 1e-6));
    let side = 100. * 0.5_f64.sqrt();
    assert!(has([0., 0., 0.]) && has([0., 100., 200.]), "{points:?}");
    assert!(has([1000., 0., 500.]) && has([1000. - side, side, 700.]) && has([900., 1000., 500.]), "{points:?}");
    // One that comes back to its start needs no ends.
    let ring = "0, 1, 0, 0, 0, 0, 1, 0, 0, 1, 1, 0, 0, 1, 0, 0, 0, 0, 1, 0, 0";
    assert!(is_solid(&model(&format!("tubea 5, 7, 0, {square}, {ring}"))[0]));
}

#[test]
fn a_net_of_heights_is_a_body_with_a_base_and_sides() {
    let heights = "0.1, 0.2, 0.1, 0.1, 0.3, 0.1";
    let net = model(&format!("mesh a, 1, 3, 2, 5, {heights}"));
    assert!(is_solid(&net[0]), "{net:?}");
    assert_eq!(net[0]["polyhedron"]["points"].as_array().unwrap().len(), 12);
    assert_eq!(model(&format!("mesh 1, 1, 3, 2, 0, {heights}"))[0]["allow_surface"], true);
}

/// The bodies of a script that calls the macro `Rows`, and that macro's.
#[test]
fn part_uv_compound_axes_stop_at_body_and_do_not_create_geometry() {
    let axes = "base\nvert 0,0,0\nvert 1,0,0\nvert 0,1,0\nvert 0,0,1";
    let source = format!(
        "block 1,1,1\n{axes}\ncoor 2+256,-1,-2,-3,-4\nbody 1\n\
         block 1,1,2\n{axes}\ncoor{{2}} 5,32+128,1,2,3,4\nbody 1\nblock 1,1,3"
    );
    let out = run_in("GSYM", "3DSC", &source).unwrap();
    assert!(out.issues.iter().all(|i| !i.contains("texture")), "{:?}", out.issues);
    assert_eq!(out.forms.len(), 3);
    assert_eq!(out.forms[0]["texture_map"]["projection"], "box");
    let second = &out.forms[1]["texture_map"];
    assert_eq!(second["projection"], "capped");
    assert_eq!(second["align"], json!([true, false, true]));
    assert_eq!(second["points"][1][0], "1000");
    assert!(out.forms[2]["texture_map"].is_null());
}

#[test]
fn part_uv_conditional_axes_keep_the_body_and_follow_the_original_switch() {
    let rows = "block a,1,1\nif flag then\nbase\nvert 0,0,0\nvert a,0,0\nvert 0,1,0\nvert 0,0,1\n\
                coor 2,-1,-2,-3,-4\nbase\nendif\nbody 1\nblock 1,1,1";
    let out = run_in("GSYM", "3DSC", rows).unwrap();
    assert!(out.issues.iter().all(|i| !i.contains("texture")), "{:?}", out.issues);
    assert_eq!(out.forms.len(), 2);
    assert!(out.forms[0]["visible"].is_null());
    assert_eq!(out.forms[0]["texture_map"]["enabled"], "Flag");
    assert_eq!(out.forms[0]["texture_map"]["projection"], "box");
    assert!(out.forms[0]["texture_map"]["points"][1][0].as_str().unwrap().contains("Width"));
    assert!(out.forms[1]["texture_map"].is_null());
}

#[test]
fn part_uv_conditional_projection_never_selects_a_different_body_or_drops_a_control() {
    let mut before = Builder::new();
    before.deferred_projection = Some(false);
    before.guard = Some("Flag".into());
    before.data["forms"] = json!([{"from":"0","to":"Width"}]);
    let axes = json!({"projection":"box","points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]]});
    assert!(mapping::attach(&mut before, 0, &axes).is_err());
    assert_eq!(before.deferred_projection, Some(true));
    assert_eq!(before.size, 0);
    assert!(before.data["forms"][0]["texture_map"].is_null());
    let mut after = Builder::new();
    after.guard = before.guard.clone();
    after.data.clone_from(&before.data);
    mapping::attach(&mut after, 0, &axes).unwrap();
    assert!(adds_projections(&before, &after));
    after.data["forms"][0]["to"] = json!("120");
    assert!(!adds_projections(&before, &after));
    after.data["forms"][0]["to"] = json!("Width");
    after.shared.list.borrow_mut().push(("Value_1".into(), "Width / 2".into()));
    assert!(!adds_projections(&before, &after));
}

#[test]
fn part_uv_conditional_axes_are_independent_of_a_missing_local_picture() {
    let (definition, issues) = painted(
        "define texture \"Swatch\" \"unavailable.png\",0.3,0.5,1,0\n\
         define material \"Panel\" 21,0.2,0.3,0.4,0,0,0,0.1,0,0,0,0,ind(texture,\"Swatch\")\n\
         material \"Panel\"\nblock 1,1,1\nif flag then\ncoor{3} 2,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1\nendif\nbody 1",
    );
    let form = &definition["forms"][0];
    assert_eq!(form["texture_map"]["enabled"], "Flag");
    assert_eq!(form["tint"]["rgb"], json!([0.2, 0.3, 0.4]));
    assert_eq!(form["tint"]["transparency"], 0.1);
    assert!(issues.iter().any(|i| i == "local surface lighting, fill or texture requires review"), "{issues:?}");
    assert!(!issues.iter().any(|i| i == "texture coordinates require mapping" || i == "material requires mapping"), "{issues:?}");
}

#[test]
fn part_uv_conditional_axes_keep_disjoint_arms_and_reject_conflicting_overrides() {
    let a = "coor{3} 2,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1";
    let b = "coor{3} 3,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1";
    let rows = format!("if flag then\nblock 1,1,1\n{a}\nelse\nblock 1,1,2\n{b}\nendif\nbody 1");
    let out = run_in("GSYM", "3DSC", &rows).unwrap();
    assert!(out.issues.iter().all(|i| !i.contains("texture")), "{:?}", out.issues);
    assert_eq!(out.forms.len(), 2);
    assert_eq!(out.forms[0]["texture_map"]["projection"], "box");
    assert_eq!(out.forms[1]["texture_map"]["projection"], "cylinder");
    assert!(out.forms.iter().all(|form| form["texture_map"]["enabled"].is_null()));
    let conflict = format!("block 1,1,1\n{a}\nblock 1,1,2\nif flag then\n{b}\nendif\nbody 1");
    let out = run_in("GSYM", "3DSC", &conflict).unwrap();
    assert!(out.issues.iter().any(|i| i == "texture coordinates require mapping"));
    assert_eq!(out.forms[0]["texture_map"]["projection"], "box");
    assert!(out.forms[1]["texture_map"].is_null());
}

#[test]
fn part_uv_conditional_axes_check_the_whole_transaction_before_writing() {
    let mut b = Builder::new();
    b.data["forms"] = json!([{},{"void":true}]);
    let before = b.data["forms"].clone();
    let axes = json!({"projection":"box","points":[[0,0,0],[1,0,0],[0,1,0],[0,0,1]]});
    b.guard = Some("Flag".into());
    b.in_pass = true;
    assert!(mapping::attach(&mut b, 0, &axes).is_err());
    assert_eq!(b.data["forms"], before);
    b.in_pass = false;
    b.size = MAX_DEFINITION - 2 * (axes.to_string().len() + 16);
    assert!(mapping::attach(&mut b, 0, &axes).is_err());
    assert_eq!(b.data["forms"], before);
    b.size = 0;
    mapping::attach(&mut b, 0, &axes).unwrap();
    assert_eq!(b.data["forms"][0]["texture_map"]["enabled"], "Flag");
    assert!(b.data["forms"][1]["texture_map"].is_null());
}

#[test]
fn part_uv_retention_keeps_body_boundaries_and_translates_a_texture_with_its_array() {
    let source = "for i=1 to int(a/0.1)\naddx 0.1*i\nblock 0.02,0.02,0.2\n\
                  roty 90\nvert 0,0,0\nvert 1,0,0\nvert 0,1,0\nvert 0,0,1\ndel 1\n\
                  coor 2,-1,-2,-3,-4\nbase\nbody -1\ndel 1\nnext i\n\
                  block 1,1,1\ncoor{3} 6,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1\nbody 1";
    let out = run_in("GSYM", "3DSC", source).unwrap();
    assert_eq!(out.forms.len(), 2);
    assert_eq!(out.forms[0]["texture_map"]["projection"], "box");
    assert_eq!(out.forms[1]["texture_map"]["projection"], "plane");
    assert!(out.forms[0]["repeat"][0][0].as_str().is_some_and(|x| x.contains("Width")));
    assert!(!out.forms[0].to_string().contains("Loop_Counter"));
    assert!(out.issues.iter().all(|i| !i.contains("texture")));
}

#[test]
fn part_uv_retention_does_not_repeat_an_independently_moving_projection() {
    let source = "for i=1 to int(a/0.1)\naddx 0.1*i\nblock 0.02,0.02,0.2\n\
                  addx 0.1*i\ncoor{3} 6,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1\nbody 1\ndel 2\nnext i";
    assert!(run_in("GSYM", "3DSC", source).is_err_and(|e| e.contains("dynamic loop bound")));
}

#[test]
fn part_uv_inline_projection_keeps_the_texture_origin_editable() {
    let out = run_in("GSYM", "3DSC", "block 1,1,1\ncoor{3} 6,0, a,0,0, a+1,0,0, a,1,0, a,0,1\nbody -1").unwrap();
    assert_eq!(out.forms.len(), 1);
    let map = &out.forms[0]["texture_map"];
    assert_eq!(map["projection"], "plane");
    assert!(map["points"][0][0].as_str().is_some_and(|x| x.contains("Width")), "{map}");
    assert!(out.needs.is_empty(), "{:?}", out.needs);
}

#[test]
fn part_uv_texture_vertices_follow_the_mesh_and_never_change_its_outline() {
    let edges = "edge 1,2,0,0,0\nedge 2,3,0,0,0\nedge 3,1,0,0,0\npgon 3,0,0,1,2,3\nbody -1";
    let vertices = "teve 0,0,0,0,0\nteve 1,0,0,2,0\nteve 0,1,0,0,1";
    let textured = model(&format!("{vertices}\n{edges}"));
    let ordinary = model(&format!("vert 0,0,0\nvert 1,0,0\nvert 0,1,0\n{edges}"));
    let mixed = model(&format!("vert 0,0,0\nteve 1,0,0,2,0\nteve 0,1,0,0,1\n{edges}"));
    assert_eq!(textured[0]["polyhedron"], ordinary[0]["polyhedron"]);
    assert_eq!(textured[0]["texture_map"]["uv"][1][0].as_f64(), Some(2.));
    assert_eq!(mixed, ordinary);
}

#[test]
fn part_uv_seam_preserves_the_shared_edge_and_each_faces_texture_choice() {
    let rows = "teve 0,0,0,0,0\nteve 1,0,0,1,0\nteve 1,1,0,1,1\nteve 0,1,0,0,1\nteve 0,0,0,a,0\n\
                edge 1,2,0,0,0\nedge 2,3,0,0,0\nedge 3,1,0,0,0\n\
                edge 3,5,0,0,0\nedge 3,4,0,0,0\nedge 4,5,0,0,0\n\
                pgon 3,0,0,1,2,3\npgon 3,0,0,-4,5,6\nbody -1";
    let out = run_in("GSYM", "3DSC", rows).unwrap();
    assert!(out.issues.iter().all(|i| !i.contains("texture")), "{:?}", out.issues);
    let form = &out.forms[0];
    assert_eq!(form["polyhedron"]["points"].as_array().unwrap().len(), 4);
    assert_eq!(form["polyhedron"]["faces"], json!([[[0, 1, 2]], [[0, 2, 3]]]));
    let map = &form["texture_map"];
    assert_eq!(map["corner_indices"], json!([0, 1, 2, 3, 2, 4]));
    assert_eq!(map["uv"][0][0].as_f64(), Some(0.));
    assert!(map["uv"][3][0].as_str().unwrap().contains("Width"));
    let joined = model(&rows.replace("0,0,0,a,0", "0,0,0,0,0"));
    assert_eq!(form["polyhedron"], joined[0]["polyhedron"]);
    assert!(joined[0]["texture_map"].get("corner_indices").is_none());
}

#[test]
fn part_uv_seam_uses_a_polygons_own_coordinates_and_preserves_its_neighbors() {
    let vertices = "vert 0,0,0\nvert 1,0,0\nvert 1,1,0\nvert 0,1,0";
    let textured = "teve 0,0,0,0,0\nteve 1,0,0,1,0\nteve 1,1,0,1,1\nteve 0,1,0,0,1";
    let edges = "edge 1,2,0,0,0\nedge 2,3,0,0,0\nedge 3,1,0,0,0\nedge 3,4,0,0,0\nedge 4,1,0,0,0";
    let first = "pgon{2} 3,0,0,4096,1,0,0,2,1,0,3,1,1";
    let ordinary = "pgon 3,0,0,1,2,3";
    for (points, top) in [(vertices, first), (textured, ordinary)] {
        for header in ["pgon{2} 3,0,0,4096", "pgon{3} 3,0,0,0,16"] {
            let script = format!("{points}\n{edges}\n{top}\n{header},-3,2,0,4,3,1,5,2,1\nbody -1");
            let out = run_in("GSYM", "3DSC", &script).unwrap();
            assert!(out.issues.iter().all(|i| !i.contains("texture")), "{:?}", out.issues);
            let map = &out.forms[0]["texture_map"];
            assert_eq!(map["corner_indices"], json!([0, 1, 2, 3, 4, 5]));
            assert_eq!(map["uv"][0][0].as_f64(), Some(0.));
            assert_eq!(map["uv"][3][0].as_f64(), Some(2.));
        }
    }
    let partial = format!("{vertices}\n{edges}\n{ordinary}\npgon{{2}} 3,0,0,4096,-3,2,0,4,3,1,5,2,1\nbody -1");
    let out = run_in("GSYM", "3DSC", &partial).unwrap();
    assert_eq!(out.forms.len(), 1);
    assert!(out.forms[0].get("texture_map").is_none());
    assert!(out.issues.iter().any(|i| i == "texture coordinates require mapping"));
}

#[test]
fn part_uv_seam_normalizes_the_same_rings_as_the_geometry() {
    let uv = ["0", "1", "2", "3", "4", "0"].map(|u| [u.to_owned(), "0".into()]);
    let ids = [0, 1, 2, 0, 3, 0];
    let rings = [vec![vec![0, 5, 1, 2, 0], vec![1, 2, 2]], vec![vec![0, 1]], vec![vec![3, 2, 4]]];
    let map = mapping::vertices(&uv, &ids, 4, &rings).unwrap();
    assert_eq!(map["corner_indices"], json!([0, 1, 2, 3, 2, 4]));
    assert!(mapping::vertices(&uv, &ids, 4, &[vec![vec![0, 3, 1, 2]]]).is_none());
}

#[test]
fn part_uv_custom_projection_prefers_face_vertices_to_auxiliary_coordinates() {
    let forms = model(
        "teve 0,0,0,0,0\nteve 1,0,0,0,0\nteve 0,1,0,0,0\nteve 0,0,1,0,0\ncoor 1024,-1,-2,-3,-4\n\
         teve 0,0,0,1,2\nteve 1,0,0,2,2\nteve 0,1,0,1,3\n\
         edge 5,6,0,0,0\nedge 6,7,0,0,0\nedge 7,5,0,0,0\npgon 3,0,0,1,2,3\nbody -1",
    );
    let uv = &forms[0]["texture_map"]["uv"];
    assert_eq!(uv[0][0].as_f64(), Some(1.));
    assert_eq!(uv[2][1].as_f64(), Some(3.));
}

#[test]
fn part_uv_bad_mapping_keeps_the_form_and_a_diagnostic() {
    for bad in ["coor 2,-1,-2,-3,-4", "coor{3} 7,0, 0,0,0, 1,0,0, 0,1,0, 0,0,1", "coor{3} 2,0, 0,0,0, 0,0,0, 0,1,0, 0,0,1"] {
        let out = run_in("GSYM", "3DSC", &format!("block 1,1,1\n{bad}\nbody -1")).unwrap();
        assert_eq!(out.forms.len(), 1);
        assert!(out.forms[0]["texture_map"].is_null());
        assert!(out.issues.iter().any(|i| i == "texture coordinates require mapping"), "{:?}", out.issues);
    }
}

#[test]
fn part_shadow_casting_is_independent_of_receiving() {
    let out = run_in(
        "GSYM",
        "3DSC",
        "shadow off, on\nblock 1,1,1\n\
        addx 2\nshadow on, off\nblock 1,1,1\n\
        addx 2\nshadow auto, off\nblock 1,1,1",
    )
    .unwrap();
    assert_eq!(out.forms.len(), 3);
    assert!(out.issues.iter().all(|i| !i.contains("shadow")), "{:?}", out.issues);
    for (form, (cast, receive)) in out.forms.iter().zip([("off", true), ("on", false), ("auto", false)]) {
        assert_eq!(form["shadow"]["cast"], cast, "{form}");
        assert_eq!(form["shadow"]["receive"].as_bool().unwrap_or(true), receive, "{form}");
        assert!(form["visible"].is_null(), "shadow policy must not hide a body");
    }
}

#[test]
fn part_material_matte_pen_survives_a_macro_call_and_returns_to_the_caller() {
    let caller = "pen 13\nmaterial 0\ncall 'Rows'\naddx 4\nblock 1,1,1";
    let callee = "block 1,1,1\naddx 2\npen 21\nblock 1,1,1";
    let forms = with_macro(caller, callee);
    assert_eq!(forms.len(), 3);
    assert_eq!(forms[0]["tint"]["pen"], 13.0);
    assert_eq!(forms[1]["tint"]["pen"], 21.0);
    assert_eq!(forms[2]["tint"]["pen"], 13.0);
}

#[test]
fn part_shadow_a_macro_inherits_its_callers_policy_and_restores_it_on_return() {
    let caller = "shadow off, on\ncall 'Rows'\naddx 4\nblock 1,1,1";
    let callee = "block 1,1,1\naddx 2\nshadow on, off\nblock 1,1,1";
    let forms = with_macro(caller, callee);
    assert_eq!(forms.len(), 3);
    assert_eq!(forms[0]["shadow"]["cast"], "off");
    assert_eq!(forms[1]["shadow"]["cast"], "on");
    assert_eq!(forms[1]["shadow"]["receive"], false);
    assert_eq!(forms[2]["shadow"], forms[0]["shadow"]);
}

#[test]
fn part_shadow_follows_a_switch_without_making_the_body_conditional() {
    let source = "shadow auto\nif flag then shadow off,off\nblock 1,1,1";
    let out = run_in("GSYM", "3DSC", source).unwrap();
    assert!(out.needs.is_empty(), "{:?}", out.needs);
    assert_eq!(out.forms.len(), 1);
    let form = &out.forms[0];
    assert!(form["visible"].is_null());
    for name in ["cast_formula", "receive_formula"] {
        assert!(form["shadow"][name].as_str().is_some_and(|s| s.contains("Flag")), "{form}");
    }
}

#[test]
fn part_shadow_rejects_bad_arguments_and_keeps_the_last_valid_setting() {
    for invalid in ["on,auto", "maybe", "on,on,off"] {
        let out = run_in("GSYM", "3DSC", &format!("block 1,1,1\nshadow off,off\nshadow {invalid}\nblock 1,1,1")).unwrap();
        assert_eq!(out.forms.len(), 2);
        assert!(out.forms[0].get("shadow").is_none());
        assert_eq!(out.forms[1]["shadow"], json!({"cast":"off","receive":false}));
        assert!(out.issues.iter().any(|issue| issue.contains("shadow")), "{:?}", out.issues);
    }
}

fn with_macro(script: &str, rows: &str) -> Vec<Value> {
    let part = |script: &str| {
        let mut scripts = source::Scripts::default();
        scripts.by_role.insert("3DSC".into(), script.into());
        scripts
    };
    let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Rows.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let mut called = part(rows);
    called.scalar("count", "integer", 1.).unwrap();
    called.scalar("share", "number", 1.).unwrap();
    loaded.macros.borrow_mut().insert(("rows".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
    let mut issues = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let mut b = Builder::new();
    b.input("Width", "length", json!(1000)).unwrap();
    b.input("Rows", "integer", json!(3)).unwrap();
    b.vars.insert("a".into(), "(Width / 1000)".into());
    b.vars.insert("rows".into(), "Rows".into());
    context.run(&mut b, &entry("Part.gsm"), &part(script), "3DSC", Frame::default()).unwrap();
    b.data["forms"].as_array().unwrap().clone()
}

#[test]
fn open_array_argument_keeps_the_chosen_length_and_returns_a_separate_copy() {
    // All seven cells exist in the translation. A short list has only
    // its first cell until the macro writes the second one.
    let caller = "dim x[], result[]\nx[1] = 1\nif a > 1 and rows > 0 then\nfor j = 2 to 7\nx[j] = j\nnext j\nendif\n\
                  call 'Rows' parameters data=x returned_parameters result\n\
                  for i = 1 to vardim1(result)\nblock 1, 1, i\nnext i\n\
                  for i = 1 to vardim1(x)\nblock 1, 1, i\nnext i";
    let forms = with_macro(caller, "block 1,1,data[1]\ndata[2] = 2\nend data");
    assert_eq!(forms.len(), 15);
    assert_eq!(forms[0]["to"], "1000");
    assert_eq!(forms[2]["visible"], Value::Null);
    assert!(forms[7]["visible"].to_string().contains("Width"));
    assert!(forms[9]["visible"].to_string().contains("Rows"));
    assert_eq!(forms[14]["to"], "7000");
}

#[test]
fn open_array_assignment_keeps_conditional_growth_inside_existing_storage() {
    let forms = model(
        "dim x[], y[]\nx[1] = 1\nif flag then x[2] = 2\ny = x\n\
                       if a > 1 then y[2] = 3\nfor i = 1 to vardim1(y)\nblock 1,1,i\nnext i",
    );
    assert_eq!(forms.len(), 2);
    let shown = forms[1]["visible"].to_string();
    assert!(shown.contains("Width") && shown.contains("Flag"), "{shown}");
}

#[test]
fn open_array_table_passes_its_row_count_without_changing_the_columns() {
    for width in [2, 7] {
        let caller = format!(
            "dim table[][{width}], result[][{width}]\ntable[1][{width}] = 3\n\
             if a > 1 then table[3][{width}] = 9\n\
             call 'Rows' parameters data=table returned_parameters result\n\
             for i = 1 to vardim1(result)\nblock 1,1,vardim2(result)\nnext i"
        );
        let forms = with_macro(&caller, "block 1,1,data[1][vardim2(data)]\ndata[2][1] = 4\nend data");
        assert_eq!(forms.len(), 4);
        assert_eq!(forms[0]["to"], "3000");
        assert_eq!(forms[2]["visible"], Value::Null);
        assert!(forms[3]["visible"].to_string().contains("Width"));
        assert_eq!(forms[3]["to"], (width * 1000).to_string());
    }
}

#[test]
fn open_array_table_rejects_a_variable_column_count_and_flattening() {
    for script in ["dim t[][]\nt[1][1]=1\nif flag then t[2][2]=2\nu=t", "dim t[][3]\nt[1][1]=1\nif flag then t[2][2]=2\nput t"] {
        assert!(stop(script).ends_with("dynamic array size"), "{script}");
    }
}

#[test]
fn open_array_spread_under_a_repeated_test_uses_the_logical_stride() {
    let script = "dim pair[][2]
        pair[1][1] = 2
        pair[1][2] = 5
        if flag then pair[2][1] = 7
        if flag then
            put pair
            block nsp, get(1), get(1)
            extra = get(1)
            unused = get(1)
        else
            put pair
            block nsp, get(1), get(1)
        endif
        block nsp+1, 1, 1";
    let drawn = run_in("GSYM", "3DSC", script).unwrap();
    assert!(drawn.needs.is_empty(), "{:?}", drawn.needs);
    assert_eq!(drawn.forms, model("if flag then\nblock 4,2,5\nelse\nblock 2,2,5\nendif\nblock 1,1,1"));
}

#[test]
fn open_array_spread_still_requires_a_fixed_number_of_operands() {
    let script = "dim x[]\nx[1] = 1\nif flag then x[2] = 2\nput x";
    assert!(stop(script).ends_with("dynamic array size"));
}

#[test]
fn plan_text_optional_macro_argument_keeps_the_callers_name_and_allows_overrides() {
    let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Tag.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let mut called = source::Scripts::default();
    called.by_role.insert("2DSC".into(), "text2 0,0,words".into());
    loaded.macros.borrow_mut().insert(("tag".into(), String::new(), String::new()), (0, std::rc::Rc::new(called)));
    let mut issues = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("string:title".into(), String::new());
    b.vars.insert("\u{2}input:title".into(), "title\0".into());
    let mut caller = source::Scripts::default();
    caller.by_role.insert("2DSC".into(), "call 'Tag' parameters words=title\ncall 'Tag' parameters words='Pinned'".into());
    context.run(&mut b, &entry("Part.gsm"), &caller, "2DSC", Frame::default()).unwrap();
    let marks = &b.data["symbols"];
    assert_eq!(marks[0]["text"]["value"], "{Input_title}");
    assert_eq!(marks[0]["text"]["overrides"]["hide_empty"], true);
    assert_eq!(marks[1]["text"]["value"], "Pinned");
    assert!(!b.lettering.inputs.contains_key("Input_words"));
}

fn optional_row(master: &str) -> Value {
    let entry = |path: &str| Entry { path: path.into(), part: Some(Part::default()), ..Entry::default() };
    let catalog = Catalog { entries: vec![entry("Tag.gsm")], ..Catalog::default() };
    let loaded = Loaded::default();
    let mut tag = source::Scripts::default();
    tag.by_role.insert(
        "2DSC".into(),
        r#"paragraph "p" 1,0,0,0,1
            words
        endparagraph
        textblock "block" 0,1,0,1,1,1,"p"
        richtext2 0,0,"block""#
            .into(),
    );
    loaded.macros.borrow_mut().insert(("tag".into(), String::new(), String::new()), (0, std::rc::Rc::new(tag)));
    let mut b = Builder::new();
    b.shared.on = true;
    b.vars.insert("flag".into(), "Flag".into());
    b.vars.insert("string:title".into(), String::new());
    b.vars.insert("\u{2}input:title".into(), "title\0".into());
    let mut caller = source::Scripts::default();
    caller.by_role.insert("1DSC".into(), format!("row = ''\nsep = 'old'\n{master}"));
    caller.by_role.insert("2DSC".into(), "text2 0,0,row\ncall 'Tag' parameters words=row\ntext2 0,0,sep".into());
    let mut issues = Vec::new();
    let mut context = Context::new(&catalog, &loaded, &mut issues);
    context.run(&mut b, &entry("Part.gsm"), &caller, "2DSC", Frame::default()).unwrap();
    assert!(!issues.iter().any(|e| e.starts_with("symbol ")), "{issues:?}");
    b.data["symbols"].clone()
}

#[test]
fn plan_text_optional_row_keeps_the_empty_field_and_switch_without_running_the_skipped_arm() {
    let marks = optional_row(
        r#"if flag then
            if Title <> "" then
                if row <> "" then
                    sep = "-"
                else
                    sep = ""
                endif
                row = row + sep + title
            endif
        endif"#,
    );
    assert_eq!(marks.as_array().unwrap().len(), 3, "{marks}");
    for i in [0, 1] {
        assert_eq!(marks[i]["text"]["value"], "{Input_title}");
        assert_eq!(marks[i]["text"]["overrides"]["hide_empty"], true);
        assert_eq!(marks[i]["visible"], "Flag");
    }
    assert_eq!(marks[2]["text"]["value"], "old");
}

#[test]
fn plan_text_optional_row_accepts_direct_append_but_never_invents_a_prefix_or_copies_an_unrelated_field() {
    let marks = optional_row("if title <> '' then row = row + title");
    assert_eq!(marks[0]["text"]["value"], "{Input_title}");
    for script in [
        "if title <> '' then row = row + ' ' + title",
        "if title <> '' then row = row + sep",
        "if title <> '' then row = row + title + title",
        "if title <> '' then row = row + title else row = ''",
        "title = ''\nif title <> '' then row = row + title",
        "if title <> '' then\nif row <> '' then\nsep = '-'\nelse\nsep = '+'\nendif\nrow = row + sep + title\nendif",
    ] {
        let marks = optional_row(script);
        assert_eq!(marks.as_array().unwrap().len(), 1, "{script}\n{marks}");
        assert_eq!(marks[0]["text"]["value"], "old");
    }
}

#[test]
fn macro_output_keyword_inside_a_caption_or_a_field_does_not_consume_the_value() {
    let forms = with_macro(
        "call 'Rows' parameters note='A RETURNED_PARAMETERS B', scale_returned_parameters=rows,Returned_Parameters depth\nblock 1,1,depth",
        "if note='A RETURNED_PARAMETERS B' then\nblock 1,1,1\nendif\nend scale_returned_parameters",
    );
    assert_eq!(forms.len(), 2);
    assert_eq!(forms[0]["to"], "1000");
    assert!(forms[1]["to"].as_str().unwrap().contains("Rows"));
}

#[test]
fn macro_output_keyword_preserves_quoted_arguments_and_the_optional_input_list() {
    for arg in [
        "parameters s='До RETURNED_PARAMETERS после'",
        "parameters s=\"A returned_parameters B\"",
        "parameters s=\u{60}A returned_parameters B\u{60}",
        "parameters k_returned_parameters=2, returned_parameters_more=5",
    ] {
        assert_eq!(flow::call_lists(arg), (arg, ""));
    }
    assert_eq!(flow::call_lists("RETURNED_PARAMETERS h"), ("", " h"));
    let arg = "parameters s='До RETURNED_PARAMETERS после',";
    let call = format!("{arg}RETURNED_PARAMETERS h, w");
    assert_eq!(flow::call_lists(&call), (arg, " h, w"));
}

#[test]
fn a_macro_and_its_caller_share_the_values_put_aside() {
    let caller = "put 0.2\ncall 'Rows'\nblock 1, 1, get(1)\nblock nsp, 1, get(1)";
    let forms = with_macro(caller, "block 1, 1, get(1)\nput 0.3, 0.4");
    let tops: Vec<_> = forms.iter().map(|form| form["to"].as_str().unwrap().parse::<f64>().unwrap()).collect();
    assert_eq!(tops, [200., 300., 400.]);
    assert_eq!(forms[2]["profile"][1][0], "1000");
}

#[test]
fn a_count_of_a_macro_takes_the_nearest_whole_number() {
    let wide = |given: &str| {
        let forms = with_macro(&format!("call 'Rows' parameters {given}"), "block count, share, 1");
        [forms[0]["profile"][1][0].clone(), forms[0]["profile"][2][1].clone()].map(|x| x.as_str().unwrap_or_default().to_owned())
    };
    assert_eq!(wide("count = 29 / 4, share = 29 / 4"), ["7000", "7250"]);
    assert_eq!(wide("count = 6.96")[0], "7000");
    // One the inputs make is rounded as they change, unless it's whole in any case.
    assert!(wide("count = a / 0.3")[0].contains("round("), "{:?}", wide("count = a / 0.3"));
    for whole in ["rows", "rows * 2 + 1", "int(a / 0.3)", "max(2, rows)", "(a > 2)"] {
        assert!(!wide(&format!("count = {whole}"))[0].contains("round("), "{whole}: {:?}", wide(&format!("count = {whole}")));
    }
}

#[test]
fn a_line_of_else_may_end_its_condition() {
    let forms = model("if a > 2 then\nx = 1\nelse x = 2\nif flag then\nblock x, 1, 1\nendif\nblock 1, 1, 1");
    assert_eq!(forms.len(), 2);
    assert!(forms[0]["profile"][1][0].as_str().unwrap().contains("Width"));
    // With its end said it is an ordinary one.
    let forms = model("x = 0\nif x > 2 then\nx = 1\nelse x = 2\nendif\nblock x, 1, 1");
    assert_eq!(forms[0]["profile"][1][0], "2000");
}

#[test]
fn a_text_has_about_the_width_of_its_letters() {
    let style = "define style 'note' 'Arial', 5, 1, 0\n";
    let wide = |text: &str| size(&format!("{style}style 'note'"), &format!("stw({text}) / 1000")) / 5.;
    assert!((0.7..0.85).contains(&wide("'0'")), "{}", wide("'0'"));
    assert!(wide("'WW'") > 2. * wide("'il'"));
    assert_eq!(size("", "stw('') / 1000 + 1"), 1000.);
}

#[test]
fn a_shape_that_narrows_to_a_point_may_have_no_end() {
    let forms = model("cutform 2, 2, 25, 0, 0, 0.5, 0.2, 0, 0, 900, 0.1, 360, 4000\nblock 1, 1, 1\ncutend");
    let cut = forms.iter().find(|form| form["void"] == true).unwrap();
    let ends = ["from", "to"].map(|key| cut[key].as_str().unwrap().parse::<f64>().unwrap());
    assert!(ends[0] < -999. && (499.0..500.).contains(&ends[1]), "{cut}");
    assert_eq!(cut["sketch"].as_array().unwrap().len(), 2);
}

#[test]
fn a_turn_about_any_axis_is_one() {
    let forms = model("rot 1, 1, 0, 30\nblock 1, 1, 1");
    let turn = &forms[0]["transforms"][0]["turn"];
    assert!(turn["degrees"] == "30" && (turn["axis"][0].as_f64().unwrap() - 0.5_f64.sqrt()).abs() < 1e-12, "{turn}");
}

#[test]
fn a_bent_prism_may_have_steps_holes_and_curves() {
    let form = |rows: &str, n: usize| model(&format!("bprism_ 1, 1, 1, {n}, 0.02, 1, {rows}")).remove(0);
    let volume = |form: &Value| {
        let mesh: Vec<[P3; 3]> = serde_json::from_value(form["mesh"].clone()).unwrap();
        mesh.iter()
            .map(|[a, b, c]| (0..3).map(|i| a[i] * (b[(i + 1) % 3] * c[(i + 2) % 3] - b[(i + 2) % 3] * c[(i + 1) % 3])).sum::<f64>())
            .sum::<f64>()
            / 6e9
    };
    // A step, then two spans one over the other.
    let step = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.2, 15, 0.2, 0.2, 15, 0.2, 0.6, 15, 0, 0.6, 15, 0, 0, -1", 7);
    assert!((volume(&step) / (0.18 * 0.02) - 1.).abs() < 0.03, "{}", volume(&step));
    let cup = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.2, 15, 0.2, 0.2, 15, 0.2, 0.4, 15, 0.5, 0.4, 15, 0.5, 0.6, 15, 0, 0.6, 15, 0, 0, -1", 9);
    assert!((volume(&cup) / (0.24 * 0.02) - 1.).abs() < 0.03, "{}", volume(&cup));
    let hole = form("0, 0, 15, 0.5, 0, 15, 0.5, 0.6, 15, 0, 0.6, 15, 0, 0, -1, 0.1, 0.1, 15, 0.1, 0.2, 15, 0.2, 0.2, 15, 0.1, 0.1, -1", 9);
    assert!((volume(&hole) / (0.295 * 0.02) - 1.).abs() < 0.03, "{}", volume(&hole));
    let round = form("0, 0.1, 15, 0, 0, 900, 0.1, 360, 4015", 3);
    assert!((volume(&round) / (std::f64::consts::PI * 0.01 * 0.02) - 1.).abs() < 0.05, "{}", volume(&round));
}

#[test]
fn a_mass_rises_to_its_ridges() {
    let rows = "0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 0, 15, 0, 1, 0, 15, 0, 0, 0, -1";
    let mass = model(&format!("mass 1, 1, 1, 5, 2, 5, 0.1, {rows}, 0.5, 0.5, 0.5, 0, 1.5, 0.5, 0.5, -1"));
    assert!(is_solid(&mass[0]), "{mass:?}");
    let points: Vec<P3> = serde_json::from_value(mass[0]["polyhedron"]["points"].clone()).unwrap();
    assert!(points.len() == 10 && points.contains(&[500., 500., 500.]) && points.contains(&[2000., 1000., -100.]));
    let slab = model("cslab_ 1, 1, 1, 4, 0.2, 0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 1, 15, 0, 1, 1, 15");
    assert!(is_solid(&slab[0]) && slab[0]["polyhedron"]["points"].as_array().unwrap().len() == 8);
    let tube = model(
        "tube{2} 1, 1, 1, 5, 4, 3, 0, 0, 0, 1, 0.1, 0, 0, 1, 0.1, 0.1, 0, 1, 0, 0.1, 0, 1, 0, 0, -1, 1, -1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0",
    );
    assert!(is_solid(&tube[0]), "{tube:?}");
}

#[test]
fn curves_go_through_their_points_the_way_they_are_told() {
    let line = |script: &str| -> Vec<[f64; 2]> {
        let marks = plan(script);
        let points: Vec<[Value; 2]> = serde_json::from_value(marks[0]["line"].clone()).unwrap();
        points.iter().map(|p| p.each_ref().map(|x| x.as_f64().unwrap_or_else(|| x.as_str().unwrap().parse().unwrap()))).collect()
    };
    let wave = line("spline2a 2, 0, 0, 0, 90, 0, 0.5, 1, 0, -90, 0.5, 0");
    assert_eq!((wave.len(), wave[0]), (9, [0., 0.]));
    assert!((wave[4][0] - 500.).abs() < 1e-6 && (wave[4][1] - 375.).abs() < 1e-6, "{wave:?}");
    let ring = line("spline2 3, 1, 0, 0, 0, 1, 0, 120, 0.5, 0.8, 240");
    assert!(ring.len() == 25 && ring[0] == ring[24]);
}

#[test]
fn a_text_unset_in_one_arm_is_an_empty_one_there() {
    let forms = model("if flag then note = ''\nboth = note + ''\nif both = '' then block 1, 1, 1");
    assert_eq!(forms.len(), 1);
}

#[test]
fn jumps_past_one_another_leave_each_arm_its_own_lines() {
    let script = "for t = 1 to 2\nif a > t then goto 20\nblock 1, 1, 1\ngoto 30\n20: block 2, 1, 1\n30: next t\nblock 3, 1, 1";
    let forms = model(script);
    assert_eq!(forms.len(), 5);
    assert_eq!(forms.iter().filter(|form| form.get("visible").is_none()).count(), 1);
    let forms =
        model("where = 'SPOT_' + str('%.0m', 2)\ngosub where\nend\n'SPOT_1':\nblock 1, 1, 1\nreturn\n'SPOT_2':\nblock 2, 1, 1\nreturn");
    assert_eq!((forms.len(), &forms[0]["profile"][1][0]), (1, &json!("2000")));
}

#[test]
fn an_asymmetric_tube_keeps_the_section_on_its_side_of_the_path() {
    // Unequal legs, entirely on the positive side of both section axes.
    let section = "0,0,0, 0.125,0,0, 0.125,0.25,0, 0,0.25,0, 0,0,-1";
    let ends = |n: usize, path: &str| -> Vec<P3> {
        let forms = model(&format!("tube 5,{n},51,{section},{path}"));
        assert!(is_solid(&forms[0]));
        serde_json::from_value(forms[0]["polyhedron"]["points"].clone()).unwrap()
    };
    let level = ends(4, "0,-1,0,0, 0,0,0,0, 0,2,0,0, 0,3,0,0");
    assert!(level.contains(&[-125., 2000., 250.]));
    let down = ends(4, "0,0,3,0, 0,0,2,0, 0,0,0,0, 0,0,-1,0");
    assert!(down.contains(&[125., -250., 2000.]));
    let up = ends(4, "0,0,-1,0, 0,0,0,0, 0,0,2,0, 0,0,3,0");
    assert!(up.contains(&[125., 250., 2000.]));
    // Reaching a vertical segment after turning, keep U from the level run.
    let bent = ends(5, "0,-1,0,0, 0,0,0,0, 0,2,0,0, 0,2,1,0, 0,2,3,0");
    assert!(bent.contains(&[-125., 1750., 1000.]));
}

#[test]
fn a_tube_told_nothing_about_its_ends_has_square_ones() {
    let ends = |rows: &str| -> Vec<P3> {
        let forms = model(&format!("tube 4, 4, 63, 0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, {rows}"));
        serde_json::from_value(forms[0]["polyhedron"]["points"].clone()).unwrap()
    };
    let told = ends("-1, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 2, 0, 0, 0");
    assert_eq!(told, ends("0, 0, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0"));
    assert!(model("tube 4, 4, 63, 0, 0, 0, 0.1, 0, 0, 0.1, 0.1, 0, 0, 0.1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0").is_empty());
}

#[test]
fn an_outline_without_points_draws_nothing() {
    let marks = plan(
        "if kind = 1 then put 0, 0, 1, 1, 0, 1, 1, 1, 1\nif kind = 2 then put 0, 0, 1, 1, 0, 1, 1, 1, 1, 0, 1, 1\npoly2_b nsp / 3, 1, 1, 1, get(nsp)",
    );
    assert!(marks.is_empty(), "{marks:?}");
}

#[test]
fn a_list_among_values_stands_for_all_of_its_cells() {
    let script = "dim rows[3][2], more[]\nrows[1][1] = 0.5\nrows[2][2] = 1\nrows[3][1] = 0.5\nmore[1] = 0\nmore[2] = 1\nput rows, more\nprism 4, 1, get(nsp)";
    assert_eq!(model(script)[0]["profile"], json!([["500", "0"], ["0", "1000"], ["500", "0"], ["0", "1000"]]));
}

#[test]
fn prisms_lean_at_the_top_or_at_their_sides() {
    let corners = |script: &str| -> Vec<P3> {
        let forms = model(script);
        assert!(forms.len() == 1 && is_solid(&forms[0]), "{script}: {forms:?}");
        serde_json::from_value(forms[0]["polyhedron"]["points"].clone()).unwrap()
    };
    // The top rises to the left of the X axis by one in one.
    let top = corners("sprism_ 1, 1, 1, 3, 0, 0, 1, 0, 0.5, 45, 0, 0, 15, 2, 0, 15, 0, 1, 15");
    assert!(top.contains(&[0., 1000., 1500.]) && top.contains(&[2000., 0., 500.]) && top.contains(&[0., 1000., 0.]), "{top:?}");
    let roof = corners("croof_ 1, 1, 1, 4, 0, 0, 1, 0, 0, 45, sqr(2), 0, 0, 0, 15, 2, 0, 0, 15, 2, 1, 0, 15, 0, 1, 0, 15");
    let near = |list: &[P3], p: P3| list.iter().any(|q| (0..3).all(|i| (p[i] - q[i]).abs() < 1e-6));
    assert!(near(&roof, [2000., 1000., 1000.]) && near(&roof, [2000., 0., 2000.]), "{roof:?}");
    let hip = corners("cprism_{2} 1, 1, 1, 5, 1, 0, 0, -45, 15, 1, 4, 0, 0, 15, 1, 4, 4, 0, 15, 1, 0, 4, 0, 15, 1, 0, 0, -45, -1, 1");
    assert!(near(&hip, [0., 1000., 0.]) && near(&hip, [0., 0., 1000.]) && near(&hip, [4000., 4000., 0.]), "{hip:?}");
    let wall = model("cwall_ 1, 1, 1, 3, 0, 5, 5, 0, 0.2, 15, 15, 15, 15, 1, 1, 1, 2, 2, 1, 0");
    assert_eq!(wall.len(), 1);
}

#[test]
fn small_liberties_of_a_script_are_understood() {
    assert_eq!(size("size = 0\nif 2 < 180then size = 3", "size"), 3000.);
    assert_eq!(size("dim list[3][2]\nlist[2][1] = 4\nk = 1", "list[k + 1.0][1]"), 4000.);
    assert_eq!(size("dict shape\nshape.at[1] = 2", "shape.at[0] + 1"), 1000.);
    assert_eq!(plan("text2 0, 0, str (y~, 6, 3)").len(), plan("text2 0, 0, '0'").len());
    let moved = model("rotz(90)\nblock 1, 2, 3");
    assert_eq!(moved.len(), 1);
}

#[test]
fn a_contour_that_starts_with_an_arc_sets_off_from_the_one_before() {
    let marks = plan("poly2_ 6, 7, 0,0,1, 4,0,1, 4,4,1, 0,4,-1, 0,5,900, 0,90,4001");
    assert!(!marks.is_empty());
    let forms = model("add 1, 0, 0\nprism_ 6, 1, 0,0,15, 4,0,15, 4,4,15, 0,4,-1, 1,1,915, 1,360,4015");
    assert_eq!(forms.len(), 1);
}

/// The inputs of a part with the lengths `depth` and `gap`, the whole number `style` and the angle `turn`, by its parameter script.
fn inputs(script: &str) -> BTreeMap<String, Value> {
    let part = Part { signature: "GSYM".into(), placeable: true, ..Part::default() };
    let entry = Entry { path: "Part.gsm".into(), part: Some(part), ..Entry::default() };
    let mut scripts = source::Scripts::default();
    for (name, kind, value) in [("depth", "length", 200.), ("gap", "length", 20.), ("style", "integer", 2.), ("turn", "angle", 30.)] {
        scripts.scalar(name, kind, value).unwrap();
    }
    let title = |text: &str, heading: &str, hidden| source::Title { text: text.into(), heading: heading.into(), hidden };
    scripts.titles.insert("depth".into(), title("Board depth", "Board", false));
    scripts.titles.insert("gap".into(), title("Gap", "Board", true));
    scripts.by_role.insert("3DSC".into(), "rotz turn\nblock depth, gap, style".into());
    scripts.by_role.insert("VLSC".into(), script.into());
    let made = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
    let list = made.definition.unwrap()["parameters"].as_array().unwrap().clone();
    list.into_iter().map(|input| (input["name"].as_str().unwrap().trim_start_matches("Input_").to_owned(), input)).collect()
}

#[test]
fn placement_dimension_edit_drives_indexed_positions_in_both_views_only_when_the_table_agrees() {
    let read = |last: &str| {
        let sizes_mm = [("A".into(), 1500.), ("B".into(), 500.), ("ZZYZX".into(), 800.)].into();
        let part = Part { signature: "GSYM".into(), placeable: true, sizes_mm, ..Part::default() };
        let entry = Entry { path: "Two rails.gsm".into(), part: Some(part), ..Entry::default() };
        let mut own = source::Scripts::default();
        for (key, value) in [("array:ends", "2"), ("ends[1]", "0.75"), ("ends[2]", last)] {
            own.constant(key.into(), value.into()).unwrap();
        }
        own.by_role.insert(
            "VLSC".into(),
            "if GLOB_MODPAR_NAME = 'A' then
parameters ends[1] = a / 2, ends[2] = a
endif"
                .into(),
        );
        own.by_role.insert(
            "3DSC".into(),
            "block ends[1], b, zzyzx
block ends[2], b, zzyzx"
                .into(),
        );
        own.by_role.insert(
            "2DSC".into(),
            "line2 0,0,ends[1],0
line2 0,b,ends[2],b"
                .into(),
        );
        let (made, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((own, None)));
        made.definition.unwrap_or_else(|| panic!("{:?}", made.issues))
    };
    let active = read("1.5");
    let stored = read("1.4");
    for key in ["forms", "symbols"] {
        assert!(active[key].to_string().contains("Width"), "{key}: {}", active[key]);
        assert!(!stored[key].to_string().contains("Width"));
    }
}

#[test]
fn placement_varying_measurement_keeps_the_range_of_a_dependent_length() {
    let part = Part { signature: "GSYM".into(), placeable: true, sizes_mm: BTreeMap::from([("A".into(), 900.)]), ..Part::default() };
    let entry = Entry { path: "Panel.gsm".into(), part: Some(part), ..Entry::default() };
    let read = |bound: &str| {
        let mut scripts = source::Scripts::default();
        scripts.scalar("gap", "length", 250.).unwrap();
        scripts.by_role.insert("3DSC".into(), "block a, gap, 1".into());
        scripts.by_role.insert("VLSC".into(), format!("values 'gap' range [0.1, {bound}]"));
        let made = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None))).0;
        let definition = made.definition.unwrap();
        definition["parameters"].as_array().unwrap().iter().find(|p| p["name"] == "Input_gap").unwrap()["input"].clone()
    };
    let input = read("a - 0.1");
    assert_eq!(input["min"], 100.);
    assert!(input["max_expr"].as_str().unwrap().contains("Width"));
    assert!(input.get("max").is_none());
    assert!(read("a / 10").get("max_expr").is_none());
    assert!(read("gap + 0.2").get("max_expr").is_none());

    let field = json!({"name":"Bar","kind":"length","value":250.});
    let vars = BTreeMap::from([("Width".to_owned(), 900.), ("Input_panes".to_owned(), 2.), ("Input_pitch".to_owned(), 250.)]);
    let clamp = "if(((Width / 1000))<(0.6),0.6,(Width / 1000))";
    let high = format!("({clamp})-((Input_panes)*(0.1))");
    assert!(lists::dimension_bound(&high, &vars, &field, false).is_some());
    assert!(lists::dimension_bound(&high, &vars, &field, true).is_none());
    assert!(lists::dimension_bound(&high, &BTreeMap::new(), &field, false).is_none());
    let bound = "((Width / 1000))-((Input_panes)*(Input_pitch / 1000))";
    assert!(lists::dimension_bound(bound, &vars, &field, false).is_some());
    assert!(lists::dimension_bound(bound, &vars, &field, true).is_none());
    for missing in ["Input_missing", "Bar", "unknown(Width)"] {
        let skipped = format!("if(Input_panes,{bound},{missing})");
        assert!(lists::dimension_bound(&skipped, &vars, &field, false).is_none());
    }
}

#[test]
fn inputs_have_the_titles_and_the_values_of_the_source() {
    let script = "dim sizes[], words[]
        sizes[1] = 0.1 : sizes[2] = 0.2 : words[1] = 'thin' : words[2] = 'thick'
        values{2} 'depth' sizes, words
        values 'gap' range (0, 0.5 - 0.1]
        if depth > 0.1 then
            values{2} 'style' 1, 'plain', 2, 'round'
        else
            values 'style' 1, 3
        endif
        values 'turn' 0, 30, 60, custom";
    let all = inputs(script);
    let depth = &all["depth"];
    assert_eq!(
        (&depth["input"]["id"], &depth["input"]["labels"], &depth["group"]),
        (&json!("depth"), &json!({"und":"Board depth"}), &json!("Board"))
    );
    assert_eq!(depth["input"]["choices"], json!([100.0, 200.0]));
    assert_eq!(depth["input"]["choice_labels"], json!({"und":["thin","thick"]}));
    let gap = &all["gap"];
    assert_eq!((&gap["input"]["min"], &gap["input"]["max"], &gap["group"]), (&json!(0.0), &json!(400.0), &Value::Null));
    // Whichever way the other input takes it.
    assert_eq!(all["style"]["input"]["choices"], json!([1, 2, 3]));
    assert_eq!(all["style"]["input"]["choice_labels"], json!({"und":["plain","round","3"]}));
    assert!(all["turn"].get("input").is_none(), "{:?}", all["turn"]);
}

#[test]
fn a_list_that_does_not_always_hold_limits_nothing() {
    for script in [
        "if depth > 0.1 then values 'gap' 0.02, 0.03",
        "values 'gap' 0.02, depth",
        "values 'gap' 0.05, 0.06",
        "values 'gap' range [0.05, 1]",
    ] {
        let gap = &inputs(script)["gap"]["input"];
        assert!(["choices", "min", "max"].iter().all(|key| gap.get(key).is_none()), "{script}: {gap}");
    }
    // The last one said holds, and the name may be in a variable.
    let gap = &inputs("own = 'gap'\nvalues own 0.05\nvalues own 0.02, 0.03")["gap"]["input"];
    assert_eq!(gap["choices"], json!([20.0, 30.0]));
}

#[test]
fn plan_text_reference_reachable_block_survives_an_undefined_name_in_the_other_arm() {
    let (obj, issues) = styled(
        r#"suffix = "missing"
        if flag then suffix = "known"
        textblock "block.known" 0,1,0,1,1,1,"А"
        if flag then
            richtext2 0,0,"block." + suffix
        endif"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 1, "{issues:?}");
    assert_eq!(marks[0]["text"]["value"], "А");
    assert!(marks[0]["visible"].is_string());
    assert!(!issues.iter().any(|issue| issue.contains("symbol ")), "{issues:?}");
}

#[test]
fn plan_text_reference_unconditional_use_still_reports_the_unknown_arm() {
    let (obj, issues) = styled(
        r#"name = "known"
        if flag then name = "unknown"
        textblock "known" 0,1,0,1,1,1,"Б"
        richtext2 0,0,name"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 1, "{issues:?}");
    assert_eq!(marks[0]["text"]["value"], "Б");
    assert!(marks[0]["visible"].as_str().is_some_and(|s| s.contains("not(Flag)")));
    assert!(issues.iter().any(|issue| issue.contains("missing text definition")));
}

#[test]
fn plan_text_selection_parses_composed_definition_names_before_the_first_operand() {
    let (obj, issues) = styled(
        r#"suffix = "lower"
        define style{2} "font " + suffix "Arial", 2, 1
        paragraph "row " + suffix 3, 0, 0, 0, 1
            style "font " + suffix
            "Лоджия"
        endparagraph
        textblock "block " + suffix (15 + 1) * 2, 1, 0, 1, 1, 1, "row " + suffix
        richtext2 0, 0, "block " + suffix"#,
    );
    let label = &obj["symbols"][0]["text"];
    assert_eq!(label["value"], "Лоджия", "{issues:?}");
    assert_eq!(label["wrap"], "32");
    assert_eq!(label["runs"][0]["align"], "right");
    assert_eq!(obj["text_types"][label["text_type"].as_str().unwrap()]["bold"], true);
}

#[test]
fn plan_text_conditional_block_survives_until_the_same_test_is_used_again() {
    let (obj, issues) = styled(
        r#"if flag then
            textblock "north" 0,1,0,1,1,1,"Север"
        else
            textblock "south" 0,1,0,1,1,1,"Юг"
        endif
        if flag then
            richtext2 0,0,"north"
        else
            richtext2 0,0,"south"
        endif"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?} {marks:?}");
    assert_eq!(marks[0]["text"]["value"], "Север");
    assert_eq!(marks[1]["text"]["value"], "Юг");
    assert!(marks.iter().all(|m| m["visible"].as_str().is_some_and(|s| s.contains("Flag"))));
    assert_ne!(marks[0]["visible"], marks[1]["visible"]);
    assert!(!issues.iter().any(|issue| issue.contains("symbol ")), "{issues:?}");
}

#[test]
fn plan_text_conditional_paragraph_never_leaks_its_name_into_a_label() {
    let (obj, issues) = styled(
        r#"if flag then
            paragraph "caption" 1,0,0,0,1
                "Этаж"
            endparagraph
        endif
        if flag then
            textblock "note" 0,1,0,1,1,1,"caption"
            richtext2 0,0,"note"
        endif"#,
    );
    let text = &obj["symbols"][0]["text"];
    assert_eq!(text["value"], "Этаж", "{issues:?}");
    assert!(!issues.iter().any(|issue| issue.contains("symbol ")), "{issues:?}");
}

#[test]
fn plan_text_conditional_block_is_missing_where_the_script_did_not_define_it() {
    let (obj, issues) = styled(
        r#"line2 0,0,1,0
        if flag then
            textblock "one" 0,1,0,1,1,1,"Только здесь"
        endif
        richtext2 0,0,"one""#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?} {marks:?}");
    assert_eq!(marks[1]["text"]["value"], "Только здесь");
    assert!(marks[1]["visible"].as_str().is_some_and(|s| s.contains("Flag")));
    assert!(issues.iter().any(|issue| issue.contains("missing text definition")));
}

#[test]
fn plan_text_selection_keeps_style_and_block_chosen_by_a_switch() {
    let (obj, issues) = styled(
        r#"define style "left" "Arial", 2, 1, 1
        define style "right" "Georgia", 3, 9, 2
        if flag then
            style "left"
            textblock "room" 24, 1, 0, 1, 1, 1, "Кухня"
        else
            style "right"
            textblock "room" 35, 9, 0, 1, 1, 1, "Холл"
        endif
        richtext2 0, 0, "room"
        text2 1, 0, "Этаж""#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 4, "{issues:?} {marks:?}");
    for (word, align, font) in [("Кухня", "left", "Arial"), ("Холл", "right", "Georgia")] {
        let pair: Vec<_> = marks.iter().filter(|m| m["text"]["align"] == align).collect();
        assert_eq!(pair.len(), 2);
        assert_eq!(pair[0]["text"]["value"], word);
        assert_eq!(pair[1]["text"]["value"], "Этаж");
        assert_eq!(pair[0]["visible"], pair[1]["visible"]);
        assert!(pair[0]["visible"].as_str().is_some_and(|s| s.contains("Flag")));
        for mark in pair {
            assert_eq!(obj["text_types"][mark["text"]["text_type"].as_str().unwrap()]["font"], font);
        }
    }
}

#[test]
fn plan_text_selection_reuses_one_answer_across_many_fields() {
    let repeated = vec!["tag"; 64].join(" + ");
    let (obj, issues) = styled(&format!(
        r#"if flag then
            tag = "Да"
        else
            tag = "Нет"
        endif
        text2 0, 0, {repeated}"#
    ));
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?}");
    for word in ["Да", "Нет"] {
        assert!(marks.iter().any(|m| m["text"]["value"] == word.repeat(64)));
    }
}

#[test]
fn plan_text_selection_keeps_independent_fragments_without_doubling_the_marks() {
    let entry = Entry { path: "Tag.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Tag");
    let mut script = String::from("words = \"Этажи\"\n");
    for k in 1..=8 {
        let name = format!("Room_{k}");
        b.input(&name, "yesno", json!(false)).unwrap();
        b.vars.insert(name.to_lowercase(), name);
        script.push_str(&format!("if room_{k} then\nwords = words + \" {k}\"\nendif\n"));
    }
    script.push_str("text2 0, 0, words");
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), script);
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    let obj = b.finish().unwrap();
    assert_eq!(obj["symbols"].as_array().unwrap().len(), 1);
    let label = &obj["symbols"][0]["text"];
    assert!(label["value"].as_str().unwrap().contains("{Choice_"));
    let choices = label["overrides"]["choices"].as_object().unwrap();
    assert_eq!(choices.len(), 8);
    for k in 1..=8 {
        assert!(choices.values().any(|c| c["test"].as_str().unwrap().contains(&format!("Room_{k}"))));
    }
}

#[test]
fn plan_text_selection_resolves_a_computed_style_name_inside_a_paragraph() {
    let (obj, issues) = styled(
        r#"define style{2} "captionA" "Arial", 2, 1
        define style{2} "captionB" "Georgia", 3, 2
        if flag then
            suffix = "A"
        else
            suffix = "B"
        endif
        paragraph "row" 1, 0, 0, 0, 1
            style "caption" + suffix
            "Спальня"
        endparagraph
        textblock "block" 0, 1, 0, 1, 1, 1, "row"
        richtext2 0, 0, "block""#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2, "{issues:?} {marks:?}");
    for (mark, family) in marks.iter().zip(["Arial", "Georgia"]) {
        assert_eq!(mark["text"]["value"], "Спальня");
        assert!(mark["visible"].as_str().is_some_and(|s| s.contains("Flag")));
        let name = mark["text"]["text_type"].as_str().unwrap();
        assert_eq!(obj["text_types"][name]["font"], family);
    }
}

#[test]
fn plan_text_mixed_dynamic_face_can_be_reset_by_a_static_style_and_uses_the_second_pen() {
    let (obj, issues) = styled(
        r#"define style{2} "first" "Arial", 2, flag
        define style{2} "second" "Arial", 3, 0
        paragraph "line" 1,0,0,0,1
            style "first"
            pen ink
            "A"
            style "second"
            pen ground
            "B"
        endparagraph
        textblock "block" 0,1,0,1,1,1,"line"
        richtext2 0,0,"block""#,
    );
    let mark = &obj["symbols"][0];
    assert_eq!(mark["pen"], "Input_ink");
    let text = &mark["text"];
    assert_eq!(text["value"], "AB");
    assert!(text["overrides"]["bold"].is_string());
    let run = &text["runs"][0];
    assert_eq!(run["from"], 1);
    assert_eq!(run["to"], 2);
    assert_eq!(run["bold"], false);
    assert_eq!(run["italic"], false);
    assert_eq!(run["underline"], false);
    assert_eq!(run["size"], 3.);
    assert_eq!(run["binding"], 0);
    assert_eq!(text["overrides"]["run_styles"][0]["pen"], "Input_ground");
    assert!(!issues.iter().any(|e| e.contains("simplified")), "{issues:?}");
}

#[test]
fn plan_text_mixed_blank_paragraphs_never_supply_a_face_warning() {
    let (obj, issues) = styled(
        r#"define style{2} "empty" "Arial",2,32
        define style{2} "body" "Georgia",3,1
        paragraph "first" 1,0,0,0,1
            style "empty"
            ""
        endparagraph
        paragraph "next" 1,0,0,0,1
            style "body"
            "Text"
        endparagraph
        textblock "block" 0,1,0,1,1,1,"first","next"
        richtext2 0,0,"block""#,
    );
    let text = &obj["symbols"][0]["text"];
    assert_eq!(text["value"], "\nText");
    assert!(!issues.iter().any(|e| e.contains("simplified")), "{issues:?}");
}

#[test]
fn plan_text_recovery_one_simplified_face_keeps_the_other_branch() {
    let (obj, issues) = styled(
        r#"define style "other" "Arial", 2, 1, 32
        define style "regular" "Georgia", 3, 5, 0
        if flag then
            style "other"
            textblock "block" 0, 1, 0, 1, 1, 1, "верх"
        else
            style "regular"
            textblock "block" 0, 5, 0, 1, 1, 1, "низ"
        endif
        text2 0, 0, "Ось"
        richtext2 1, 1, "block""#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 4, "{issues:?} {marks:?}");
    assert_eq!(marks.iter().filter(|m| m["text"]["value"] == "Ось").count(), 2);
    for value in ["верх", "низ"] {
        assert!(marks.iter().any(|m| m["text"]["value"] == value));
    }
    assert!(issues.iter().any(|issue| issue.contains("extra face simplified")));
}

#[test]
fn plan_text_recovery_unresolved_face_keeps_the_words_and_reports_the_gap() {
    let (obj, issues) = styled(
        r#"paragraph "typedRow" 1, 0, 0, 0, 1
            "Этаж "
            style "missing"
            "первый"
        endparagraph
        textblock "block" 0, 1, 0, 1, 1, 1, "typedRow"
        richtext2 0, 0, "block""#,
    );
    assert_eq!(obj["symbols"][0]["text"]["value"], "Этаж первый", "{issues:?}");
    assert!(issues.iter().any(|issue| issue.contains("unknown paragraph style")));
}

#[test]
fn plan_text_recovery_invalid_paragraph_never_becomes_a_literal_and_keeps_other_rows() {
    let (obj, issues) = styled(
        r#"paragraph "brokenRow" 0, 0, 0, 0, 1
            "Строка"
        endparagraph
        textblock "block" 0, 1, 0, 1, 1, 1, "brokenRow", "Примечание"
        richtext2 0, 0, "block""#,
    );
    let value = obj["symbols"][0]["text"]["value"].as_str().unwrap();
    assert!(!value.contains("brokenRow"), "{issues:?} {value}");
    assert!(value.contains("Примечание"));
    assert!(issues.iter().any(|issue| issue.contains("invalid alignment")));
}

#[test]
fn plan_text_join_common_labels_keeps_multiplicity_and_both_drawing_orders() {
    let entry = Entry {
        path: "Caption.gsm".into(),
        part: Some(Part { signature: "GSYM".into(), placeable: true, ..Part::default() }),
        ..Entry::default()
    };
    let mut scripts = source::Scripts::default();
    scripts.scalar("reverse", "yesno", 1.).unwrap();
    let n = MAX_SYMBOLS / 6 + 1;
    scripts.by_role.insert(
        "2DSC".into(),
        r#"
        for i = 1 to {n}
            if reverse then
                text2 i, 0, "Ось"
                text2 i, 1, "Юг"
                text2 i, 0, "Ось"
            else
                text2 i, 0, "Ось"
                text2 i, 1, "Север"
                text2 i, 0, "Ось"
            endif
        next i"#
            .replace("{n}", &n.to_string()),
    );
    let (result, ..) = crate::convert::translated(&Catalog::default(), &entry, Some((scripts, None)));
    let def = result.definition.unwrap();
    let marks = def["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), n * 4, "{:?}", result.issues);
    assert_eq!(def["parameters"][0]["name"], "Input_reverse");
    for row in marks.as_chunks::<4>().0 {
        let words: Vec<_> = row.iter().map(|m| m["text"]["value"].as_str().unwrap()).collect();
        assert_eq!(words, ["Ось", "Юг", "Север", "Ось"]);
        assert_eq!(row[1]["visible"], "Input_reverse");
        assert_eq!(row[2]["visible"], "not(Input_reverse)");
    }
}

#[test]
fn plan_text_join_case_visibility_is_scoped_and_other_fields_stay_distinct() {
    let mut b = Builder::new();
    b.shared.on = true;
    b.lettering.compact = true;
    let tag = |pen, visible| json!({"text":{"value":"A","height":"2","at":["0","0"]},"pen":pen,"visible":visible});
    let yes = vec![tag(2, "Left"), tag(4, "Left")];
    let no = vec![tag(3, "Right"), tag(4, "Right")];
    let marks = merge(&b, "Flag", yes, no).unwrap();
    assert_eq!(marks.len(), 3);
    assert_eq!(marks[0]["pen"], 2);
    assert_eq!(marks[0]["visible"], "and(Flag,Left)");
    assert_eq!(marks[1]["pen"], 3);
    assert_eq!(marks[1]["visible"], "and(not(Flag),Right)");
    assert_eq!(marks[2]["pen"], 4);
    assert_eq!(marks[2]["visible"], "if(Flag,Left,Right)");
}

#[test]
fn conditional_post_test_loop_preserves_optional_rows_and_the_exit_counter() {
    let forms = model(
        "dim rows[]\nrows[1] = 4\nif flag then rows[3] = 7\ni = 1\n\
         do\nblock 1,1,i\ni = i + 1\nwhile i <= vardim1(rows) & a > 1\nblock 1,1,i",
    );
    assert_eq!(forms.len(), 4, "{forms:?}");
    for (i, form) in forms[..3].iter().enumerate() {
        assert_eq!(form["to"], ((i + 1) * 1000).to_string());
    }
    assert!(forms[0]["visible"].is_null());
    let second = forms[1]["visible"].as_str().unwrap();
    assert!(second.contains("Width") && second.contains("Flag"), "{second}");
    assert!(!forms[2]["visible"].is_null());
    assert!(forms[3]["visible"].is_null());
    assert!(forms[3]["to"].as_str().unwrap().contains("if("), "{forms:?}");
}

#[test]
fn conditional_post_test_loop_retains_until_polarity_and_outer_guard() {
    let marks = plan("if a > 1 then\ni = 1\nrepeat\nline2 0,0,i,0\ni = i + 1\nuntil flag | i > 2\nendif");
    assert_eq!(marks.len(), 2, "{marks:?}");
    let first = marks[0]["visible"].as_str().unwrap();
    let second = marks[1]["visible"].as_str().unwrap();
    assert!(first.contains("Width") && !first.contains("Flag"), "{first}");
    assert!(second.contains("Width") && second.contains("Flag") && second.contains("not("), "{second}");
}

#[test]
fn conditional_post_test_loop_refuses_unbounded_or_nonadvancing_paths() {
    for script in [
        "do\ni = 1\nwhile flag",
        "i = 1\nrepeat\ni = i + 1\nuntil i > a",
        "i = 1\ndo\ni = i + 1\nwhile flag | i <= 3",
        "dim rows[]\nrows[1] = 4\nif flag then rows[12] = 7\ni = 1\ndo\ni = i + 1\nwhile i <= vardim1(rows)",
    ] {
        let why = stop(script);
        assert!(why.ends_with("dynamic loop condition"), "{why}");
    }
}

fn variable_contour() -> String {
    format!(
        r#"{CHANNEL}
dim path[][3], marks[], finish[]
put a,0, a+3,0, a+3,2, a,2
for i = 1 to 4
    path[i][1] = get(1)
    path[i][2] = get(1)
    path[i][3] = 0
    marks[i] = i
next i
if flag then
    path[3][2] = 1
    path[4][1] = a+1
    path[4][2] = 1
    path[5][1] = a+1
    path[5][2] = 2
    path[5][3] = 0
    path[6][1] = a
    path[6][2] = 2
    path[6][3] = 0
    marks[5] = 5
    marks[6] = 6
endif
countRows = vardim1(path)
finish[1] = countRows + 1
if countRows >= 2 then
    preparefunction h, "Store", "panel", countRows, 1, path, finish, 0, marks
endif
preparefunction h, "OffsetParams", "", 1, 0.5
n = callfunction(h, "OffsetEdge", "panel", result)
k = callfunction(h, "GetVertices", result[1], vertices)
ne = callfunction(h, "GetContourEnds", result[1], ends)
nm = callfunction(h, "GetInhEdgeInfos", result[1], labels)
closeaddonscope h
line2 vertices[1], vertices[2], ends[1], labels[nm]"#
    )
}

#[test]
fn polygon_scope_index_rebuilds_every_contour_with_its_own_vertices_and_edge_tags() {
    let marks = plan(&variable_contour());
    assert_eq!(marks.len(), 2, "{marks:?}");
    for (guard, end, tag) in [("Flag", "7000", "6000"), ("not(Flag)", "5000", "4000")] {
        let line = &marks.iter().find(|m| m["visible"] == guard).unwrap()["line"];
        assert!(line[0][0].as_str().unwrap().contains("Width"), "{line}");
        assert_eq!(line[1], json!([end, tag]));
    }
}

#[test]
fn polygon_scope_index_replays_the_count_of_packed_coordinates_and_edge_tags() {
    let script = format!(
        r#"{CHANNEL}
dim path[][3], marks[], finish[]
put a,0,1, a+3,0,2
if flag then
    put a+3,1,3, a+1,1,4, a+1,2,5, a,2,6
else
    put a+3,2,3, a,2,4
endif
rows = nsp / 3
for i = 1 to rows
    path[i][1] = get(1)
    path[i][2] = get(1)
    path[i][3] = 0
    marks[i] = get(1)
next i
finish[1] = rows + 1
preparefunction h, "Store", "panel", rows, 1, path, finish, 0, marks
preparefunction h, "OffsetParams", "", 1, 0.5
n = callfunction(h, "OffsetEdge", "panel", result)
k = callfunction(h, "GetVertices", result[1], vertices)
ne = callfunction(h, "GetContourEnds", result[1], ends)
nm = callfunction(h, "GetInhEdgeInfos", result[1], labels)
closeaddonscope h
line2 vertices[1], vertices[2], ends[1], labels[nm]"#
    );
    let marks = plan(&script);
    assert_eq!(marks.len(), 2, "{marks:?}");
    for (guard, end, tag) in [("Flag", "7000", "6000"), ("not(Flag)", "5000", "4000")] {
        let line = &marks.iter().find(|m| m["visible"] == guard).unwrap()["line"];
        assert!(line[0][0].as_str().unwrap().contains("Width"), "{line}");
        assert_eq!(line[1], json!([end, tag]));
    }
    // The broken six-corner path must never be replaced with the rectangle.
    let broken = script.replace("a+1,1,4", "a+1,1.5,4");
    let why = run_in("GSYM", "2DSC", &broken).err().unwrap();
    assert!(why.contains("dynamic polygon index"), "{why}");
}

#[test]
fn polygon_scope_index_never_uses_one_path_for_a_broken_or_unbounded_alternative() {
    let broken = variable_contour().replace("path[5][3] = 0", "path[5][3] = 30");
    let unknown = variable_contour().replace("countRows = vardim1(path)", "countRows = a");
    assert!(run_in("GSYM", "2DSC", &broken.replace("if flag then", "if 1 then")).err().unwrap().contains("curved polygon edge"));
    for script in [broken, unknown] {
        let why = run_in("GSYM", "2DSC", &script).err().unwrap();
        assert!(why.contains("dynamic polygon index"), "{why}");
    }
}

fn independent_text_styles(distinct_fonts: bool) -> (Value, Vec<String>) {
    let entry = Entry { path: "Note.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let (mut b, mut issues) = (Builder::new(), Vec::new());
    b.shared.on = true;
    b.data["name"] = json!("Note");
    let mut script = String::from("line2 0,0,1,0\ndim names[3], words[3]\n");
    for k in 0..5 {
        let family = if distinct_fonts { format!("Family{k}") } else { "Arial".to_owned() };
        script.push_str(&format!("define style{{2}} \"s{k}\" \"{family}\", {}, {k}\n", k + 2));
    }
    for i in 1..=3 {
        let name = format!("Pick_{i}");
        b.input(&name, "integer", json!(0)).unwrap();
        b.vars.insert(name.to_lowercase(), name);
        script.push_str(&format!("names[{i}] = \"s0\"\nwords[{i}] = \"zero\"\n"));
        for k in 1..5 {
            script.push_str(&format!("if pick_{i} = {k} then\nnames[{i}] = \"s{k}\"\nwords[{i}] = \"v{k}\"\nendif\n"));
        }
    }
    script.push_str(
        r#"paragraph "note" 1,0,0,0,1
            style names[1]
            "[" + words[1]
            style names[2]
            words[2]
            style names[3]
            words[3] + "]"
        endparagraph
        textblock "block" 0,1,0,1,1,1,"note"
        richtext2 0,0,"block""#,
    );
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), script);
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    (b.finish().unwrap(), issues)
}

#[test]
fn plan_text_selection_packs_independent_style_fields_without_losing_substitutions() {
    let (obj, issues) = independent_text_styles(false);
    assert!(!issues.iter().any(|e| e.starts_with("symbol ")), "{issues:?}");
    assert_eq!(obj["symbols"].as_array().unwrap().len(), 2);
    let text = &obj["symbols"][1]["text"];
    let fields = &text["overrides"];
    assert_eq!(text["value"].as_str().unwrap().matches("{Choice_").count(), 3);
    assert!(text["height"].is_string() && fields["bold"].is_string());
    let runs = fields["run_styles"].as_array().unwrap();
    assert_eq!(runs.len(), 2);
    assert!(runs.iter().all(|run| run["size"].is_string() && run["italic"].is_string() && run["underline"].is_string()));
    let choices = fields["choices"].as_object().unwrap();
    let locals = obj["locals"].as_array().map_or(&[][..], Vec::as_slice);
    for (i, size) in [&text["height"], &runs[0]["size"], &runs[1]["size"]].into_iter().enumerate() {
        let name = format!("Pick_{}", i + 1);
        assert!(choices.values().any(|field| field["test"].as_str().unwrap().contains(&name)));
        let mut used =
            reads(vec![size.as_str().unwrap()], locals.iter().map(|v| (v["name"].as_str().unwrap(), v["formula"].as_str().unwrap())));
        used.retain(|key| key.starts_with("Pick_"));
        assert_eq!(used, BTreeSet::from([name.as_str()]));
    }
}

#[test]
fn plan_text_selection_packs_only_compatible_fonts_and_keeps_the_limit() {
    let (obj, issues) = independent_text_styles(true);
    assert!(issues.iter().any(|e| e.contains("text selection limit")), "{issues:?}");
    assert_eq!(obj["symbols"].as_array().unwrap().len(), 1);
    assert!(obj["symbols"][0].get("line").is_some());
}

fn passed_strings(script: &str) -> Value {
    let entry = Entry { path: "Tag.gsm".into(), part: Some(Part { signature: "GSYM".into(), ..Part::default() }), ..Entry::default() };
    let mut b = Builder::new();
    b.shared.on = true;
    b.data["name"] = json!("Tag");
    b.input("Flag", "yesno", json!(false)).unwrap();
    b.vars.insert("flag".into(), "Flag".into());
    for name in ["title", "subtitle"] {
        b.vars.insert(format!("string:{name}"), "same".into());
        b.vars.insert(format!("\u{2}input:{name}"), format!("{name}\0same"));
    }
    let mut scripts = source::Scripts::default();
    scripts.by_role.insert("2DSC".into(), script.into());
    let mut issues = Vec::new();
    let attempt = translate(&Catalog::default(), &Loaded::default(), &entry, &scripts, &mut b, &mut issues, false).unwrap();
    assert_eq!(attempt.stopped, [false; 2], "{issues:?}");
    assert!(!issues.iter().any(|e| e.starts_with("symbol ")), "{issues:?}");
    b.finish().unwrap()
}

#[test]
fn plan_text_passing_keeps_each_source_through_cells_and_uses_actual_strings_in_tests() {
    let obj = passed_strings(
        r#"dim aList[2], outList[2]
        aList[1] = title
        aList[2] = subtitle
        for i = 1 to 2
            outList[i] = "+" + aList[i]
        next i
        aList[1] = "changed"
        if outList[1] = "+same" & strlen(outList[2]) = 5 then
            paragraph "caption" 1,0,0,0,1
                outList[1] + " / " + outList[2]
            endparagraph
            textblock "block" 0,1,0,1,1,1,"caption"
            richtext2 0,0,"block"
        endif"#,
    );
    assert_eq!(obj["symbols"][0]["text"]["value"], "+{Input_title} / +{Input_subtitle}");
    assert_eq!(named(&obj, "text").len(), 2);
}

#[test]
fn plan_text_passing_keeps_distinct_sources_even_when_their_defaults_match() {
    let obj = passed_strings(
        r#"dim words[1]
        words[1] = subtitle
        if flag then words[1] = title
        text2 0,0,words[1]"#,
    );
    let marks = obj["symbols"].as_array().unwrap();
    assert_eq!(marks.len(), 2);
    for (guard, value) in [("Flag", "{Input_title}"), ("not(Flag)", "{Input_subtitle}")] {
        assert!(marks.iter().any(|m| m["visible"] == guard && m["text"]["value"] == value), "{marks:?}");
    }
}

#[test]
fn plan_text_passing_drops_a_replaced_or_transformed_field_even_with_matching_text() {
    let obj = passed_strings(
        r#"dim words[1]
        words[1] = title
        words[1] = "same"
        title = "same"
        alias = subtitle
        alias = strtrim(alias)
        text2 0,0,words[1]
        text2 1,0,title
        text2 2,0,alias"#,
    );
    assert!(obj["symbols"].as_array().unwrap().iter().all(|m| m["text"]["value"] == "same"));
    assert!(named(&obj, "text").is_empty());
}
