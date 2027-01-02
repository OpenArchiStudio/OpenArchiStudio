//! Library parts read by the translator and brought into a project, as the command line and the desktop do.
use openarchistudio_core::{engine::Session, model::Model, object::Kind};
use openarchistudio_objects::LibraryWatch;
use serde_json::{Value, json};

#[cfg(test)]
mod input_access {
    use super::{Session, Value, json};

    #[allow(clippy::unwrap_used)] // Test fixture creation must succeed.
    fn panel(settings: &str, ui: &str) -> (Session, Value) {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("Divider.xml");
        let text = format!(
            r#"<Symbol IsPlaceable="true">
            <ParamSection><Parameters>
              <Length Name="A"><Value>1</Value></Length>
              <Length Name="Leaf"><Value>0.25</Value></Length>
              <Length Name="Gap"><Value>0.02</Value></Length>
              <Boolean Name="Manual"><Value>1</Value></Boolean>
            </Parameters></ParamSection>
            <Script_3D><![CDATA[block a, leaf, gap]]></Script_3D>
            <Script_2D><![CDATA[line2 0,0,a,leaf]]></Script_2D>
            <Script_VL><![CDATA[{settings}]]></Script_VL>
            <Script_UI><![CDATA[{ui}]]></Script_UI>
            </Symbol>"#
        );
        std::fs::write(&part, text).unwrap();
        let mut s = Session::new();
        openarchistudio_archicad::attach(&mut s);
        let report = s.execute("library_import", &json!({"paths":[part], "allow_partial":true})).unwrap();
        assert!(report["totals"]["static"].is_null(), "{report}");
        let id = s.execute("object_place", &json!({"object":"Divider","at":[0,0]})).unwrap()["id"].clone();
        (s, id)
    }

    #[allow(clippy::unwrap_used)] // Test fixture query.
    fn info(s: &mut Session, id: &Value) -> Value {
        s.execute("object_info", &json!({"id":id})).unwrap()
    }

    #[allow(clippy::unwrap_used, clippy::panic)] // Assert the input exists.
    fn field(info: &Value, name: &str) -> Value {
        info["inputs"].as_array().unwrap().iter().find(|v| v["name"] == name).unwrap_or_else(|| panic!("missing {name} in {info}")).clone()
    }

    fn state(info: &Value, name: &str) -> (bool, bool) {
        let input = field(info, name);
        (input["locked"].as_bool().unwrap_or(false), input["hidden"].as_bool().unwrap_or(false))
    }

    #[test]
    fn input_access_rules_retain_a_switch_used_only_in_settings() {
        // The switch drives no geometry. A geometry-only prune would silently lose it.
        let (mut s, first) = panel(
            r#"if not manual then
                lock "LEAF"
                hideparameter "Gap"
            endif"#,
            "",
        );
        let second = s.execute("object_place", &json!({"object":"Divider","at":[2000,0]})).unwrap()["id"].clone();
        let before = info(&mut s, &first);
        assert_eq!(field(&before, "Input_manual")["default"], true);
        assert_eq!(state(&before, "Input_leaf"), (false, false));
        s.execute("object_edit", &json!({"id":first,"values":{"Input_leaf":475}})).unwrap();
        s.execute("object_edit", &json!({"id":first,"values":{"Input_manual":false}})).unwrap();
        let locked = info(&mut s, &first);
        assert_eq!(state(&locked, "Input_leaf"), (true, false));
        assert_eq!(state(&locked, "Input_gap"), (false, true));
        assert_eq!(state(&info(&mut s, &second), "Input_leaf"), (false, false));
        assert_eq!(locked["local"]["Input_leaf"], 475);
        // Failed commands must not change any component or enter the undo history.
        for (command, payload) in [
            ("object_edit", json!({"id":first,"values":{"leaf":315}})),
            ("modify", json!({"ids":[second,first],"params":{"Input_leaf":315}})),
            ("modify", json!({"id":first,"values":{"Input_leaf":null}})),
        ] {
            let why = s.execute(command, &payload).unwrap_err();
            assert!(why.to_lowercase().contains("lock"), "{why}");
        }
        assert_eq!(info(&mut s, &first)["local"], locked["local"]);
        assert!(info(&mut s, &second)["local"]["Input_leaf"].is_null());
        s.execute("undo", &json!({})).unwrap();
        assert_eq!(state(&info(&mut s, &first), "Input_leaf"), (false, false));
        s.execute("redo", &json!({})).unwrap();
        assert_eq!(state(&info(&mut s, &first), "Input_leaf"), (true, false));
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("controls.arch");
        s.execute("save", &json!({"path":path})).unwrap();
        drop(s);
        let mut reopened = Session::new();
        reopened.execute("open", &json!({"path":path})).unwrap();
        assert_eq!(state(&info(&mut reopened, &first), "Input_leaf"), (true, false));
        reopened.execute("object_edit", &json!({"id":first,"values":{"Input_manual":true}})).unwrap();
        assert_eq!(state(&info(&mut reopened, &first), "Input_gap"), (false, false));
        reopened.execute("object_edit", &json!({"id":first,"values":{"Input_leaf":350}})).unwrap();
        assert_eq!(info(&mut reopened, &first)["local"]["Input_leaf"], 350);
    }

    #[test]
    fn input_access_all_except_does_not_confuse_hiding_with_locking() {
        let (mut s, id) = panel(
            r#"lock all "a", "Leaf"
            hideparameter all "leaf", "gap""#,
            r#"ui_dialog "Divider options"
            ui_page 1, 0, "Settings"
            ui_page 2, 1, "Size"
            if glob_script_type = 4 and leaf > 0.3 then
                ui_infield "A", 10,20,90,20
            endif
            ui_infield "Gap", 10,44,90,20"#,
        );
        let before = info(&mut s, &id);
        assert_eq!(state(&before, "Width"), (false, true));
        assert_eq!(state(&before, "Input_leaf"), (false, false));
        assert_eq!(state(&before, "Input_gap"), (true, false));
        assert!(field(&before, "Width")["controls"].as_array().is_none_or(Vec::is_empty));
        s.execute("object_edit", &json!({"id":id,"values":{"Input_leaf":410}})).unwrap();
        let after = info(&mut s, &id);
        let width = field(&after, "Width");
        assert_eq!(width["controls"][0]["page"], 2);
        assert_eq!(width["controls"][0]["title"], "Settings / Size");
        assert_eq!(width["controls"][0]["parent"], 1);
        assert_eq!(field(&after, "Input_gap")["controls"][0]["page"], 2);
        assert_eq!(state(&after, "Width"), (false, true));
        s.execute("object_edit", &json!({"id":id,"values":{"Width":1750}})).unwrap();
        assert_eq!(info(&mut s, &id)["local"]["Width"], 1750);
        let error = s.execute("object_edit", &json!({"id":id,"values":{"Input_gap":40}})).unwrap_err();
        assert!(error.to_lowercase().contains("lock"), "{error}");
    }

    #[test]
    fn input_access_static_name_expression_preserves_ranges_and_variant_identity() {
        let (mut s, id) = panel(
            r#"values "leaf" range [0.1, 0.9]
            key = "Le" + "Af"
            lock key"#,
            "",
        );
        let before = info(&mut s, &id);
        let leaf = field(&before, "Input_leaf");
        assert_eq!(state(&before, "Input_leaf"), (true, false));
        assert_eq!(leaf["input"]["id"], "leaf");
        assert_eq!(leaf["input"]["min"].as_f64(), Some(100.));
        assert_eq!(leaf["input"]["max"].as_f64(), Some(900.));
        for (cmd, args) in [
            ("component", json!({"object":"Divider","at":[2000,0],"values":{"Input_leaf":300}})),
            ("object", json!({"name":"Divider","types":{"Standard":{"Input_leaf":300}}})),
            ("object_place", json!({"object":"Divider","at":[3000,0],"values":{"Input_leaf":300}})),
            ("object_edit", json!({"object":"Divider","variant":"Standard","shared":true,"values":{"leaf":300}})),
            ("object_edit", json!({"id":id,"save_as":"Wider","values":{"Input_leaf":300}})),
        ] {
            let error = s.execute(cmd, &args).unwrap_err();
            assert!(error.to_string().to_lowercase().contains("lock"), "{error}");
        }
        let after = info(&mut s, &id);
        assert_eq!(after["variants"], before["variants"]);
        assert_eq!(after["linked"], before["linked"]);
        assert_eq!(after["local"], before["local"]);
        assert_eq!(field(&after, "Input_leaf"), leaf);
    }

    #[test]
    fn input_access_a_patch_can_unlock_an_input_without_depending_on_key_order() {
        let (mut s, id) = panel(r#"if not manual then lock "Leaf""#, "");
        s.execute("object_edit", &json!({"id":id,"values":{"Input_manual":false}})).unwrap();
        s.execute("object_edit", &json!({"id":id,"values":{"Input_leaf":300,"Input_manual":true}})).unwrap();
        assert_eq!(info(&mut s, &id)["local"]["Input_leaf"], 300);
        let (mut s, id) = panel(r#"if leaf < 0.3 then lock "Leaf""#, "");
        assert!(s.execute("modify", &json!({"id":id,"values":{"Input_leaf":600}})).unwrap_err().contains("locked"));
    }

    #[test]
    fn input_access_inherited_values_load_before_order_independent_local_and_variant_rules() {
        let mut s = Session::new();
        let data = json!({"name":"Frame","library_id":"sample.frame",
            "parameters":[
                {"name":"Length","value":100,"input":{"id":"length","locked":"Keep","hidden":"not(Shown)"}},
                {"name":"Shown","value":true,"kind":"yesno"},
                {"name":"Fixed","value":true,"kind":"yesno"}],
            "locals":[{"name":"Keep","formula":"Fixed"}],
            "types":{"Base":{"Length":400,"Shown":false},"Editable":{"Length":200,"Fixed":false}},
            "symbols":[{"line":[[0,0],["Length",0]]}]});
        s.execute("object", &data).unwrap();
        let id = s.execute("component", &json!({"object":"Frame","variant":"Base","at":[0,0]})).unwrap()["id"].clone();
        assert_eq!(state(&info(&mut s, &id), "Length"), (true, true));
        assert_eq!(field(&info(&mut s, &id), "Length")["default"], 400);
        s.execute("object_edit", &json!({"id":id,"variant":"Editable","values":{"Length":320}})).unwrap();
        assert_eq!(state(&info(&mut s, &id), "Length"), (false, false));
        assert_eq!(info(&mut s, &id)["local"]["Length"], 320);
    }
}

fn library_session() -> Session {
    let mut session = Session::new();
    openarchistudio_archicad::attach(&mut session);
    session
}

#[cfg(test)]
fn package_rows(done: &Value) -> Vec<Value> {
    let text = std::fs::read_to_string(done["report"].as_str().unwrap()).unwrap();
    text.lines().map(|line| serde_json::from_str(line).unwrap()).collect()
}

#[cfg(test)]
fn package_path(done: &Value, row: &Value) -> std::path::PathBuf {
    std::path::Path::new(done["directory"].as_str().unwrap()).join(row["package"].as_str().unwrap())
}

#[test]
fn library_package_accounts_for_preview_metadata_before_writing() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("parts");
    std::fs::create_dir(&src).unwrap();
    for i in 1..=3 {
        std::fs::write(src.join(format!("Slab{i}.gdl")), "block 1,1,1").unwrap();
    }
    // Exercise a split caused only by the reader budget without a large allocation.
    let mut s = library_session();
    s.object_stream.as_mut().unwrap().preview_bytes = |_, _| Ok(40 << 20);
    let params = json!({"paths":[src],"directory":dir.path()});
    let done = s.execute("library_package", &params).unwrap();
    assert_eq!(done["packages"], 3, "{done}");
    for row in package_rows(&done) {
        let path = package_path(&done, &row);
        let bytes = std::fs::read(&path).unwrap();
        let entries = openarchistudio_core::project_file::unzip_files(&bytes, 64 << 20).unwrap();
        let objects = entries.iter().find(|(k, _)| k == "objects.json").unwrap();
        let records = serde_json::from_slice::<Vec<Value>>(&objects.1).unwrap();
        assert_eq!(records.len(), 1);
        let preview = openarchistudio_objects::package_preview_bytes(row["package"].as_str().unwrap(), &records[0]).unwrap();
        let report = openarchistudio_objects::read_sources(&[path], &Value::Null, &|| false).unwrap();
        assert_eq!(preview, report["entries"][0].to_string().len());
    }
}

#[test]
fn library_package_uses_one_macro_index_and_restores_deferred_dimensions() {
    let dir = tempfile::tempdir().unwrap();
    let parts = dir.path().join("parts");
    let macros = dir.path().join("macros");
    std::fs::create_dir(&parts).unwrap();
    std::fs::create_dir(&macros).unwrap();
    std::fs::write(macros.join("Rail.xml"), r#"<Symbol IsPlaceable="false"><Script_3D>block span,0.2,0.1</Script_3D></Symbol>"#).unwrap();
    std::fs::write(
        parts.join("Bench.xml"),
        r#"<Symbol IsPlaceable="true"><Parameters><Length Name="A"><Value>1.3</Value></Length></Parameters>
        <Script_3D>call "Rail" parameters span=A</Script_3D><Script_2D>line2 0,0,A,0</Script_2D></Symbol>"#,
    )
    .unwrap();
    let params = [vec![0; 49], parameter_table(&[(2, "A", 1.25), (2, "B", 0.3)])].concat();
    let part = library_part(&[(b"DRAP", &params), (b"CSD3", b"block a,b,0.1"), (b"CSD2", b"line2 0,0,a,0")]);
    std::fs::write(parts.join("Seating.lcf"), library_container(&[("Seat.gsm", &part)])).unwrap();
    let mut s = library_session();
    let before = std::sync::Arc::clone(&s.model);
    let params = json!({"paths":[parts,macros],"directory":dir.path(),"max_objects":1});
    let done = s.execute("library_package", &params).unwrap();
    assert!(std::sync::Arc::ptr_eq(&before, &s.model));
    assert_eq!(done["totals"], json!({"converted":2,"dependency":1}), "{done} {:?}", package_rows(&done));
    assert_eq!((&done["packages"], &done["objects"]), (&json!(2), &json!(2)));
    let rows = package_rows(&done);
    assert_eq!(rows.len(), 3);
    for (name, initial) in [("Bench (2)", 1300.), ("Seat", 1250.)] {
        let row = rows.iter().find(|row| row["name"] == name).unwrap();
        assert_eq!(row["library_source"]["status"], "converted");
        let package = package_path(&done, row);
        let mut clean = library_session();
        let original = clean.model.objects["Bench"].clone();
        let load = json!({"paths":[package]});
        assert_eq!(clean.execute("library_import", &load).unwrap()["loaded"], json!([name]));
        let object = &clean.model.objects[name];
        let source = object.library_source.as_ref().unwrap();
        assert_eq!(source.name, if name == "Seat" { "Seat.gsm" } else { "Bench.xml" });
        if name == "Seat" {
            assert_eq!(source.guid, "00000001-0000-0000-0000-000000000000");
            assert_eq!(source.revision, "00000002-0000-0000-0000-000000000000");
        }
        for (changes, length) in [(Default::default(), initial), (std::collections::BTreeMap::from([("Width".into(), json!(1500))]), 1500.)]
        {
            let values = object.values("Standard", &changes).unwrap();
            let pieces = object.pieces(&values).unwrap();
            assert_eq!(pieces.len(), 1);
            let x = || pieces[0].tris.iter().flatten().map(|p| p[0]);
            assert!((x().fold(f64::NEG_INFINITY, f64::max) - x().fold(f64::INFINITY, f64::min) - length).abs() < 1e-6);
            assert!(matches!(object.marks(&values).unwrap().as_slice(),
                [openarchistudio_core::object::Mark::Line(p)] if (p[1].0 - p[0].0 - length).abs() < 1e-6));
        }
        assert_eq!(clean.execute("library_import", &load).unwrap()["kept"], json!([name]));
        clean.execute("undo", &json!({})).unwrap();
        assert!(!clean.model.objects.contains_key(name));
        assert_eq!(clean.model.objects["Bench"], original);
        clean.execute("redo", &json!({})).unwrap();
        assert!(clean.model.objects.contains_key(name));
        assert_eq!(clean.model.objects["Bench"], original);
        let raw = std::fs::read(package).unwrap();
        let files = openarchistudio_core::project_file::unzip_files(&raw, 64 << 20).unwrap();
        assert_eq!(files.len(), 3);
        assert!(files.iter().all(|(_, v)| !String::from_utf8_lossy(v).contains("block span")));
    }
}

#[test]
fn library_package_preserves_same_name_revisions_and_recognizes_exact_duplicates_after_flush() {
    let dir = tempfile::tempdir().unwrap();
    let parts = dir.path().join("parts");
    std::fs::create_dir(&parts).unwrap();
    let base = library_part(&[(b"CSD3", b"block 1,1,1")]);
    let mut next = base.clone();
    next[88] += 1;
    let mut other = base.clone();
    other[72] += 1;
    for (filename, name, gsm) in
        [("First", "Beam.gsm", &base), ("Second", "Plate.gsm", &other), ("Third", "Beam.gsm", &base), ("Updated", "Beam.gsm", &next)]
    {
        std::fs::write(parts.join(format!("{filename}.lcf")), library_container(&[(name, gsm)])).unwrap();
    }
    let params = json!({"paths":[parts],"directory":dir.path(),"max_objects":1});
    let done = library_session().execute("library_package", &params).unwrap();
    assert_eq!(done["objects"], 3, "{done}");
    assert_eq!(done["duplicates"], 1);
    assert_eq!(done["alternatives"], 1);
    let rows = package_rows(&done);
    assert_eq!(rows[0]["package"], rows[2]["package"]);
    assert_eq!(rows[2]["outcome"], "duplicate");
    assert_ne!(rows[0]["revision"], rows[3]["revision"]);
    assert_eq!(rows[0]["package"], rows[3]["alternative_to"]);
    assert_ne!(rows[0]["package"], rows[3]["package"]);
}

#[test]
fn library_package_isolates_incompatible_palettes_even_when_object_bytes_match() {
    let dir = tempfile::tempdir().unwrap();
    let mut maker = Session::new();
    maker.execute("fill_pattern", &json!({"name":"Veneer","lines":[{"angle":10,"spacing":2}]})).unwrap();
    maker.execute("material", &json!({"name":"Board","color":"#bba084","cut_background":"Veneer"})).unwrap();
    maker
        .execute(
            "object",
            &json!({"name":"Ledge","id":"fixture.ledge","category":"furniture","variants":{"90":{}},
                "body":[{"profile":[[0,0],[900,0],[900,300],[0,300]],"to":18,"material":"Board"}]}),
        )
        .unwrap();
    let mut paths = Vec::new();
    let colors = [[187, 160, 132], [90, 140, 180]];
    for (i, color) in colors.iter().enumerate() {
        let folder = dir.path().join(i.to_string());
        std::fs::create_dir(&folder).unwrap();
        let path = folder.join("Parts.oaslib");
        maker.model_mut().materials.get_mut("Board").unwrap().color = *color;
        maker.execute("object_export", &json!({"objects":["Ledge"],"path":path})).unwrap();
        paths.push(path);
    }
    let params = json!({"paths":paths,"directory":dir.path(),"origin":"Studio"});
    let done = library_session().execute("library_package", &params).unwrap();
    assert_eq!(done["alternatives"], 1, "{done}");
    assert_eq!(done["packages"], 2);
    let mut largest = 0;
    for (i, row) in package_rows(&done).iter().enumerate() {
        let path = package_path(&done, row);
        let bytes = std::fs::read(&path).unwrap();
        let entries = openarchistudio_core::project_file::unzip_files(&bytes, 64 << 20).unwrap();
        largest = largest.max(entries.iter().map(|(_, v)| v.len()).sum::<usize>());
        let mut clean = library_session();
        clean.execute("library_import", &json!({"paths":[path]})).unwrap();
        assert!(clean.model.objects["Ledge"].library_source.is_none());
        assert_eq!(clean.model.objects["Ledge"].library_id, "fixture.ledge");
        assert_eq!(clean.model.materials["Board"].color, colors[i]);
        assert_eq!(clean.model.fill_patterns["Veneer"], maker.model.fill_patterns["Veneer"]);
    }
    let mut limited = params;
    limited["max_bytes"] = json!(largest);
    assert_eq!(library_session().execute("library_package", &limited).unwrap()["packages"], 2);
    limited["max_bytes"] = json!(largest - 1);
    assert!(library_session().execute("library_package", &limited).unwrap_err().contains("does not fit"));
}

#[test]
fn library_package_keeps_partial_and_static_opt_ins_separate() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("sources");
    std::fs::create_dir(&source).unwrap();
    for (name, model, plan) in [("Partial", "block A,gap_extra,0.2", "rect2 0,0,A,B"), ("Fixed", "block 1,1,1", "")] {
        std::fs::write(
            source.join(format!("{name}.xml")),
            format!(
                r#"<Symbol IsPlaceable="true"><Parameters>
                <Length Name="A"><Value>1</Value></Length><Length Name="B"><Value>2</Value></Length>
                <Length Name="gap"><Value>0.1</Value></Length><Length Name="gap_extra"><Value>0.2</Value></Length>
                </Parameters><Script_3D>{model}
                block gap,missing,1
                </Script_3D><Script_2D>{plan}</Script_2D></Symbol>"#
            ),
        )
        .unwrap();
    }
    std::fs::write(source.join("Bad.lcf"), b"incomplete").unwrap();
    for (partial, fixed) in [(false, false), (true, false), (false, true), (true, true)] {
        let params = json!({"paths":[source],"directory":dir.path(),"allow_partial":partial,"allow_static":fixed});
        let done = library_session().execute("library_package", &params).unwrap();
        assert_eq!(done["totals"], json!({"partial":1,"static":1,"unsupported":1}), "{done}");
        assert_eq!(done["objects"], usize::from(partial) + usize::from(fixed));
        for row in package_rows(&done) {
            let included = (row["status"] == "partial" && partial) || (row["status"] == "static" && fixed);
            assert_eq!(row["outcome"] == "saved", included, "{row}");
            if row["status"] == "unsupported" {
                assert_eq!(row["name"], "Bad");
                assert_eq!(row["reason"], "unsupported source");
            }
        }
        if partial && fixed {
            let mut s = library_session();
            let mut request = json!({"paths":[done["directory"]]});
            let expected = json!({"partial":1,"static":1});
            assert_eq!(s.execute("library_scan", &request).unwrap()["totals"], expected);
            assert!(s.execute("library_import", &request).is_err());
            request["allow_partial"] = json!(true);
            assert_eq!(s.execute("library_import", &request).unwrap()["loaded"], json!(["Partial"]));
            request["allow_partial"] = json!(false);
            request["allow_static"] = json!(true);
            assert_eq!(s.execute("library_import", &request).unwrap()["loaded"], json!(["Fixed"]));
            let path = dir.path().join("Transfer.arch");
            s.execute("save", &json!({"path":path})).unwrap();
            let mut again = library_session();
            again.execute("open", &json!({"path":path})).unwrap();
            let package = dir.path().join("Transfer.oaslib");
            again.execute("object_export", &json!({"objects":["Partial","Fixed"],"path":package})).unwrap();
            assert_eq!(s.execute("library_scan", &json!({"paths":[package]})).unwrap()["totals"], expected);
            let loose = dir.path().join("Piece.oas");
            again.execute("object_export", &json!({"objects":["Partial"],"path":loose})).unwrap();
            let report = s.execute("library_scan", &json!({"paths":[loose]})).unwrap();
            assert_eq!(report["entries"][0]["library_source"]["name"], "Partial.xml");
            assert_eq!(report["entries"][0]["status"], "partial");
        }
    }
}

#[test]
fn library_package_requires_an_explicit_matching_status_for_every_member() {
    use openarchistudio_core::project_file::{unzip_files, zip_files};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Native.oaslib");
    let mut s = library_session();
    s.execute("object_export", &json!({"objects":["oas.table"],"path":path})).unwrap();
    let files = unzip_files(&std::fs::read(&path).unwrap(), 64 << 20).unwrap();
    let member = |key| files.iter().find(|(k, _)| k == key).unwrap().1.as_slice();
    let original: Value = serde_json::from_slice(member("manifest.json")).unwrap();
    assert_eq!(original["oaslib"], 3);
    assert_eq!(original["objects"][0]["source_status"], "native");
    let row = &s.execute("library_scan", &json!({"paths":[path],"details":true})).unwrap()["entries"][0];
    assert!(row["definition"].get("library_source").is_none());
    for wrong in [None, Some("partial"), Some("not_a_status")] {
        let mut manifest = original.clone();
        let item = &mut manifest["objects"][0];
        match wrong {
            Some(status) => item["source_status"] = json!(status),
            None => {
                item.as_object_mut().unwrap().remove("source_status");
            }
        }
        let bytes = zip_files(&[
            ("manifest.json", &serde_json::to_vec(&manifest).unwrap(), true),
            ("objects.json", member("objects.json"), true),
            ("materials.json", member("materials.json"), true),
        ])
        .unwrap();
        let bad = dir.path().join("Wrong.oaslib");
        std::fs::write(&bad, bytes).unwrap();
        assert!(s.execute("library_scan", &json!({"paths":[bad]})).unwrap_err().contains("source status"));
    }
}

#[test]
fn library_package_cancels_after_one_package_without_touching_a_prior_run() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("src");
    let dest = dir.path().join("dest");
    std::fs::create_dir(&src).unwrap();
    std::fs::create_dir(&dest).unwrap();
    let old = dest.join("Library-0001.oaslib");
    std::fs::write(&old, b"preserve").unwrap();
    for i in 0..3 {
        std::fs::write(src.join(format!("Panel{i}.gdl")), "block 1,1,1").unwrap();
    }
    let params = json!({"paths":[src],"directory":dest,"max_objects":1});
    let cancel = std::cell::Cell::new(false);
    let stream = library_session().object_stream.unwrap();
    let failure = openarchistudio_core::commands::objects::packages::write(stream, &params, &|| cancel.get(), &mut |n| cancel.set(n == 2));
    assert_eq!(failure.unwrap_err(), "cancelled");
    assert_eq!(std::fs::read_dir(&dest).unwrap().count(), 1);
    assert_eq!(std::fs::read(old).unwrap(), b"preserve");
    let mut s = library_session();
    assert!(s.execute("library_package", &json!({"paths":[src],"directory":src})).is_err());
    let mut invalid = params;
    invalid["max_objects"] = json!(0);
    assert!(s.execute("library_package", &invalid).is_err());
}

#[test]
fn plan_text_projected_baseline_follows_a_variable_stretch_and_a_reflection() {
    use openarchistudio_core::object::Mark;
    let imported = Translated::with(
        "",
        "block a, 0.6, 0.1",
        r#"mul2 a,1
        rot2 45
        text2 0,0,"Left"
        mul2 -1,1
        text2 0,0,"Right""#,
    );
    for width in [0.5, 2.] {
        let marks = imported.0.model.objects["Part"].marks(&imported.values(width)).unwrap();
        let angles: Vec<_> = marks
            .iter()
            .filter_map(|m| match m {
                Mark::Label { layout, .. } => layout.angle,
                _ => None,
            })
            .collect();
        assert_eq!(angles.len(), 2);
        let expected = 1_f64.atan2(width).to_degrees();
        for (found, angle) in angles.iter().zip([expected, expected + 180.]) {
            assert!((found - angle).to_radians().cos() > 0.999999);
        }
    }
}

#[test]
fn plan_text_measured_input_uses_the_printed_width_even_after_a_rename() {
    use openarchistudio_core::object::{Mark, label_layout};
    let imported = Translated::with(
        r#"<String Name="Caption"><Value>Лестница</Value></String>"#,
        "block a, 0.6, 0.1",
        r#"define style "Body" "Arial", 2.5, 5, 1
        style "Body"
        line2 0,0,stw(Caption)/1000,0
        text2 0,0,Caption"#,
    );
    let mut object = imported.0.model.objects["Part"].clone();
    assert_eq!(object.locals.iter().filter(|l| l.measure.is_some()).count(), 1);
    object.rename_parameter("Input_caption", "Caption Text");
    object.check(&|_| true).unwrap();
    let mut widths = Vec::new();
    for word in ["iii", "WWW", "Лестница 27"] {
        let v = object.values("Standard", &std::collections::BTreeMap::from([("Caption Text".to_owned(), json!(word))])).unwrap();
        let marks = object.marks(&v).unwrap();
        let Mark::Line(points) = &marks[0] else { panic!("no measured line") };
        let (_, text, ..) = label_layout::shaped_label(&object.text_types, &marks[1]).unwrap();
        assert!((points[1].0 - text.width).abs() < 1e-8, "{} and {}", points[1].0, text.width);
        widths.push(text.width);
    }
    assert!(widths[1] > widths[0] && widths[2] > widths[1]);
}

#[test]
fn plan_text_optional_caption_can_be_filled_and_cleared_again() {
    use openarchistudio_core::object::Mark;
    let Translated(mut s, _) =
        Translated::with(r#"<String Name="Caption"><Value></Value></String>"#, "block a, 0.6, 0.1", "line2 0,0,a,0\ntext2 a/2,0.2,Caption");
    let id = s.execute("object_place", &json!({"object":"Part","at":[0,0]})).unwrap()["id"].clone();
    for word in ["Лестница", ""] {
        s.execute("object_edit", &json!({"id":id,"values":{"Input_caption":word}})).unwrap();
        let local = s.execute("object_info", &json!({"id":id})).unwrap()["local"].clone();
        let f = &s.model.objects["Part"];
        let values = f.values("Standard", &serde_json::from_value(local).unwrap()).unwrap();
        let marks = f.marks(&values).unwrap();
        assert_eq!(marks.len(), if word.is_empty() { 1 } else { 2 });
        if !word.is_empty() {
            assert!(matches!(&marks[1], Mark::Label { text, .. } if text == word));
        }
    }
}

#[test]
fn plan_text_imported_into_a_component_follows_edit_history_and_reopens_without_the_source() {
    use openarchistudio_core::object::Mark;
    let Translated(mut s, _) = Translated::with(
        r#"<String Name="Caption"><Value>Лестница</Value></String>"#,
        "block a, 0.6, 0.1",
        r#"define style "Body" "Arial", 2.5, 5, 1
        style "Body"
        line2 0,0,a,0
        text2 a/2,0.2,Caption
        rot2 30
        text2 0,0,str("%.1mm",a)"#,
    );
    let id = s.execute("object_place", &json!({"object":"Part","at":[0,0]})).unwrap()["id"].clone();
    let labels = |s: &mut Session| {
        let local = s.execute("object_info", &json!({"id":id})).unwrap()["local"].clone();
        let f = &s.model.objects["Part"];
        let values = f.values("Standard", &serde_json::from_value(local).unwrap()).unwrap();
        f.marks(&values)
            .unwrap()
            .into_iter()
            .filter_map(|m| match m {
                Mark::Label { text, layout, .. } => {
                    let t = layout.own.as_ref().unwrap();
                    assert!(t.bold);
                    assert_eq!(t.size, 2.5);
                    Some(text)
                }
                _ => None,
            })
            .collect::<Vec<_>>()
    };
    let before = ["Лестница", "1000.0"];
    let after = ["Холл", "1250.0"];
    assert_eq!(labels(&mut s), before);
    s.execute("object_edit", &json!({"id":id,"values":{"Width":1250,"Input_caption":"Холл"}})).unwrap();
    assert_eq!(labels(&mut s), after);
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(labels(&mut s), before);
    s.execute("redo", &json!({})).unwrap();
    assert_eq!(labels(&mut s), after);
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("lettering.arch");
    s.execute("save", &json!({"path":path})).unwrap();
    drop(s);
    let mut again = Session::new();
    again.execute("open", &json!({"path":path})).unwrap();
    assert_eq!(labels(&mut again), after);
}

#[test]
fn portable_library_transfers_selected_materials_and_rejects_conflicts() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Studio.oaslib");
    let source = dir.path().join("Shelf.oas");
    let mut s = Session::new();
    s.execute("fill_pattern", &json!({"name":"Studio grain","lines":[{"angle":30,"spacing":2}]})).unwrap();
    s.execute("material", &json!({"name":"Studio ash","color":"#bba084","cut_background":"Studio grain"})).unwrap();
    s.execute(
        "object",
        &json!({"name":"Shelf","id":"studio.shelf","category":"furniture","variants":{"90":{}},
        "body":[{"profile":[[0,0],[900,0],[900,300],[0,300]],"to":18,"material":"Studio ash"}]}),
    )
    .unwrap();
    s.execute("object_export", &json!({"objects":["studio.shelf"],"path":source})).unwrap();
    let v: serde_json::Value = serde_json::from_slice(&std::fs::read(&source).unwrap()).unwrap();
    assert_eq!(v["oas"], 2);
    assert_eq!(v["id"], "studio.shelf");
    assert_eq!(v["body"][0]["material"], "Studio ash");
    let catalogue = openarchistudio_core::engine::commands();
    assert!(catalogue.iter().any(|c| c.id == "object"));
    assert!(!catalogue.iter().any(|c| c.id == "family" || c.id.starts_with("family_")));
    assert_eq!(s.execute("object", &json!({"name":"Shelf"})).unwrap()["object"], v);
    assert_eq!(s.execute("object", &json!({"id":"studio.shelf"})).unwrap()["object"], v);
    let found = s.execute("object", &json!({})).unwrap();
    assert!(found["objects"].as_array().unwrap().iter().any(|entry| entry["id"] == "studio.shelf" && entry["variants"] == 1));
    assert!(found.get("families").is_none());
    assert!(s.execute("FAMILY", &json!({"name":"Shelf"})).is_err());
    for command in ["section_type", "grid_type", "elevation_type", "level_type", "spot_elevation_type"] {
        assert!(s.execute(command, &json!({"name":"Test","heading":{"family":null}})).is_err());
    }
    assert!(s.execute("section_type", &json!({"name":"Cut","start_object":{"name":"Tag","type":"A"}})).is_err());
    let old = json!({"family":"Shelf","type":"90","at":[0,0]});
    for command in ["component", "annotation", "adaptive_place", "edit_work_plane", "object_place"] {
        assert!(s.execute(command, &old).is_err(), "{command}");
    }
    let id = s.execute("component", &json!({"object":"studio.shelf","variant":"90","at":[0,0]})).unwrap()["id"].clone();
    assert!(s.execute("modify", &json!({"id":id,"family":"Shelf"})).is_err());
    assert!(s.execute("component", &json!({"object":"studio.shelf","type":"90","at":[0,0]})).is_err());
    let mut native = Session::new();
    native.execute("material", &json!({"name":"Studio ash","color":"#bba084"})).unwrap();
    native.execute("object_load", &json!({"objects":[v]})).unwrap();
    assert_eq!(native.model.objects["Shelf"].library_id, "studio.shelf");
    for extension in ["json", "txt"] {
        let legacy = source.with_extension(extension);
        std::fs::write(&legacy, "original").unwrap();
        for dry in [true, false] {
            assert!(s.execute("object", &json!({"name":"Shelf","save":legacy,"dry_run":dry})).is_err());
        }
        assert_eq!(std::fs::read_to_string(legacy).unwrap(), "original");
    }
    s.execute("object_export", &json!({"objects":["Shelf","oas.table"],"path":path,"origin":"Local studio"})).unwrap();
    let mut other = Session::new();
    openarchistudio_archicad::attach(&mut other);
    let params = json!({"paths":[path]});
    let report = other.execute("library_scan", &params).unwrap();
    assert_eq!(report["totals"]["converted"], 2);
    assert!(report.get("materials").is_none());
    assert_eq!(report["packages"]["Studio.oaslib"]["origin"], "Local studio");
    let response = other.execute("library_import", &params).unwrap();
    assert_eq!(response["loaded"], json!(["Shelf"]));
    assert_eq!(other.model.materials["Studio ash"], s.model.materials["Studio ash"]);
    assert_eq!(other.model.fill_patterns["Studio grain"], s.model.fill_patterns["Studio grain"]);
    other.execute("render", &json!({"object":"Shelf","width":200,"height":200})).unwrap();
    assert_eq!(other.model.objects["Shelf"], s.model.objects["Shelf"]);
    other.execute("undo", &json!({})).unwrap();
    assert!(!other.model.materials.contains_key("Studio ash"));
    assert!(!other.model.fill_patterns.contains_key("Studio grain"));
    other.execute("fill_pattern", &json!({"name":"Studio grain","lines":[{"angle":45,"spacing":3}]})).unwrap();
    assert!(other.execute("library_import", &params).unwrap_err().contains("conflicting fill pattern"));
    assert!(!other.model.materials.contains_key("Studio ash"));
    other.execute("undo", &json!({})).unwrap();
    assert!(!other.model.objects.contains_key("Shelf"));
    other.execute("material", &json!({"name":"Studio ash","color":"#889977"})).unwrap();
    assert!(other.execute("library_import", &params).unwrap_err().contains("conflicting material"));
    assert!(!other.model.objects.contains_key("Shelf"));
    let mut bytes = std::fs::read(&path).unwrap();
    bytes[50] ^= 0x40;
    std::fs::write(&path, bytes).unwrap();
    assert!(other.execute("library_scan", &params).is_err());
}

/// Exercise mixed dimensions such as the shortest chair with the highest
/// seat. A different project material for each slot catches unused finishes.
fn check_sizes_and_materials(m: &Model, key: &str, variant: &str, has_symbol: bool) -> Result<usize, String> {
    let f = &m.objects[m.library_key(key)?.ok_or_else(|| format!("unknown object {key}"))?];
    let mut cases = vec![std::collections::BTreeMap::new()];
    let mut finishes = Vec::new();
    for p in &f.parameters {
        if p.kind == Kind::Material {
            let material = ["Concrete", "Metal", "Timber", "Glass"][finishes.len()];
            assert!(m.materials.contains_key(material));
            finishes.push((p.name.clone(), material));
            continue;
        }
        let Some(input) = &p.input else { continue };
        let (Some(min), Some(max)) = (input.min, input.max) else { continue };
        let bounds = [json!(min), json!(max)];
        let options = if input.choices.is_empty() { &bounds[..] } else { &input.choices };
        let previous = std::mem::take(&mut cases);
        for values in previous {
            for option in options {
                let mut values = values.clone();
                values.insert(p.name.clone(), option.clone());
                cases.push(values);
            }
        }
    }
    for local in &mut cases {
        for (name, material) in &finishes {
            local.insert(name.clone(), json!(material));
        }
        let values = f.values(variant, local).map_err(|e| format!("{key} {variant} {local:?}: {e}"))?;
        let pieces = f.pieces(&values).map_err(|e| format!("{key} {variant} {local:?}: {e}"))?;
        assert!(!pieces.is_empty(), "{key} {variant} {local:?}");
        for piece in &pieces {
            assert!(piece.top > piece.bottom && !piece.tris.is_empty(), "{key} {variant} {local:?}");
            assert!(piece.tris.iter().flatten().flatten().all(|n| n.is_finite()), "{key} {variant} {local:?}");
        }
        // These starter parts are designed to meet at faces. Disjoint bounding boxes
        // also rule out collisions for the chamfered pieces, without running a boolean cut.
        let shapes = f.shapes(&values);
        assert_eq!(shapes.len(), pieces.len(), "{key} {variant} {local:?}");
        for (i, a) in shapes.iter().enumerate() {
            for b in &shapes[..i] {
                assert!(
                    (0..3).any(|axis| a.max[axis].min(b.max[axis]) - a.min[axis].max(b.min[axis]) <= 1e-6),
                    "{key} {variant} {local:?}: parts {} and {} overlap",
                    a.index,
                    b.index
                );
            }
        }
        for (name, material) in &finishes {
            assert!(pieces.iter().any(|p| p.material == *material), "{key} {variant} {name} {local:?}");
        }
        if has_symbol {
            assert!(!f.marks(&values)?.is_empty(), "{key} {variant} {local:?}");
        }
    }
    Ok(cases.len())
}

#[test]
fn gdl_translates_parameters_macro_returns_arrays_and_visibility_offline() {
    let dir = tempfile::tempdir().unwrap();
    // Original scripts. CR-only lines are common in binary library parts.
    let part = r#"<Symbol MainGUID="5d066331-1f3a-46ec-8d85-af1a69fd19a4" IsPlaceable="true">
        <Parameters><Length Name="A"><Value>1.2</Value></Length><Length Name="B"><Value>0.6</Value></Length></Parameters>
        <Script_1D><![CDATA[
        dim spans[2]
        for i = 1 to 2
            spans[i] = A / 2
        next i
        ]]></Script_1D>
        <Script_3D><![CDATA[
        dim names[2]
        names[1] = `Leg` : names[2] = "Spare:1"
        labels = names
        partName = labels[1]
        CALL partName, PARAMETERS ALL side=spans[1], depth=B RETURNED_PARAMETERS dimensions, missingOutput
        dim rest[]
        call "Spacing" parameters pitch=A / 2 returned_parameters head, rest
        if A > 1 & \
          (labels[2] = "Spare:1" | 1 = 0) then
          addx dimensions[1]
          gosub "Slab"
          del 1
        endif
        end
        "Slab":
          if bittest(5,2) then
            if missingOutput = 0 and vardim1(rest) = 2 and rest[1] = "end" then
                put spans[min(2, max(1,vardim1(spans)))] + rest[2] - head, B, 0.04
            endif
            block get(nsp)
          endif
        return
        ]]></Script_3D><Script_2D>rect2 0,0,A,B</Script_2D></Symbol>"#;
    let leg = r#"<Symbol IsPlaceable="false"><Script_3D>block side, depth, 0.04
        dim sizes[1]
        sizes[1]=side
        end sizes</Script_3D></Symbol>"#;
    std::fs::write(dir.path().join("Leg.xml"), leg).unwrap();
    let spacing = r#"<Symbol IsPlaceable="false"><Script_3D>put pitch
        dim tags[], distances[1]
        tags[1]="end"
        distances[1]=get(nsp)
        exit pitch, tags, distances</Script_3D></Symbol>"#;
    std::fs::write(dir.path().join("Spacing.xml"), spacing).unwrap();
    std::fs::write(dir.path().join("Platform.xml"), part).unwrap();
    // Both representations are delegated by master scripts. The branch
    // only writes one field, even when the scope already holds 520 cells.
    let panel = r#"<Symbol IsPlaceable="true">
        <Parameters><Length Name="A"><Value>1.2</Value></Length></Parameters>
        <Script_1D>call "PanelViews" parameters all</Script_1D></Symbol>"#;
    let views = r#"<Symbol IsPlaceable="false"><Script_1D><![CDATA[
        dim grid[520]
        for i = 1 to 520
            grid[i] = i / 1000
        next i
        dict layout, snapshot
        layout.slats[1].size = A
        layout.note = "pine"
        snapshot = layout
        dict old
        old.stale = 1
        dict old
        if haskey(old.stale) then end
        if A > 1 then
            if A > 1.4 then
                layout.slats[1].size = A / 3
            else
                layout.slats[1].size = A / 2
            endif
        endif
        if haskey(snapshot.slats) and vardim1(snapshot.slats) = 1 and snapshot.note = "pine" then
            if glob_script_type = 3 then
                dest = round_int(99.5)
                if int(-1.25) = -2 and fra(-1.25) = 0.75 then gosub dest
            else
                rect2 0,0,layout.slats[1].size,round_int(grid[520]*1000)/1000
            endif
        endif
        end
        100:
        brick snapshot.slats[1].size,grid[520],-layout.slats[1].size
        return
        ]]></Script_1D></Symbol>"#;
    std::fs::write(dir.path().join("Panel.xml"), panel).unwrap();
    std::fs::write(dir.path().join("PanelViews.xml"), views).unwrap();
    std::fs::write(dir.path().join("Broken.gdl"), "block 1, missing, 1").unwrap();
    std::fs::write(dir.path().join("Damaged.lcf"), b"truncated").unwrap();
    std::fs::write(dir.path().join("Two.gdl"), "! test\rblock 1, 1, 1\raddz 1\rblock 1, 1, 1").unwrap();
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let params = json!({"paths":[dir.path()]});
    let report = s.execute("library_scan", &params).unwrap();
    assert_eq!(report["totals"], json!({"converted":3,"dependency":3,"unsupported":2}), "{}", report["entries"]);
    assert_eq!(report["summary"]["failed"], 1);
    assert!(!s.model.objects.contains_key("Platform"));
    s.execute("library_import", &params).unwrap();
    assert_eq!(s.model.objects["Two"].forms.len(), 2);
    let panel = &s.model.objects["Panel"];
    for (width, edge) in [(700, 700.), (1200, 600.), (1500, 500.)] {
        let values = panel.values("Standard", &std::collections::BTreeMap::from([("Width".to_owned(), json!(width))])).unwrap();
        let pieces = panel.pieces(&values).unwrap();
        assert_eq!(pieces.len(), 1);
        let bottom = pieces[0].tris.iter().flatten().map(|p| p[2]).fold(f64::INFINITY, f64::min);
        assert!((bottom + edge).abs() < 1e-6);
        let marks = panel.marks(&values).unwrap();
        assert!(
            matches!(marks.as_slice(), [openarchistudio_core::object::Mark::Line(p)] if (p[1].0 - edge).abs() < 1e-6),
            "requested {width}, resolved {values:?}, got {marks:?}"
        );
    }
    let f = &s.model.objects["Platform"];
    let values = f.values("Standard", &Default::default()).unwrap();
    let marks = f.marks(&values).unwrap();
    assert!(matches!(marks.as_slice(), [openarchistudio_core::object::Mark::Line(p)] if p.len() == 5 && p.first() == p.last()));
    assert_eq!(f.pieces(&values).unwrap().len(), 2);
    let values = f.values("Standard", &std::collections::BTreeMap::from([("Width".to_owned(), json!(700))])).unwrap();
    assert_eq!(f.pieces(&values).unwrap().len(), 1);
    let id = s.execute("object_place", &json!({"object":"Platform","at":[0,0],"values":{"Width":1500}})).unwrap()["id"].clone();
    assert_eq!(s.execute("object_info", &json!({"id":id})).unwrap()["local"]["Width"], 1500);
}

/// An original single-block WW45 part in a single-file GLCF, with no vendor content.
fn single_block_library() -> Vec<u8> {
    library_container(&[("Плита.gsm", &library_part(&[(b"CSD3", b"block 1, 0.6, 0.03")]))])
}

/// An original WW45 part of `sections`, each its tag as it is stored and what follows its header.
fn library_part(sections: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut gsm = vec![0u8; 128 + 16 * sections.len()];
    gsm[..4].copy_from_slice(b"WW\x2d\0");
    gsm[36] = sections.len() as u8;
    gsm[40..44].copy_from_slice(b"BMYS");
    gsm[48..52].copy_from_slice(b"DAEH");
    gsm[52] = 128;
    gsm[56] = 16 * sections.len() as u8;
    gsm[72] = 1;
    gsm[88] = 2;
    gsm[104] = 1;
    for (i, (tag, data)) in sections.iter().enumerate() {
        let (row, start, len) = (128 + 16 * i, gsm.len() as u32, (16 + data.len()) as u32);
        let mut header = [0u8; 16];
        header[..4].copy_from_slice(*tag);
        header[6] = 27;
        header[8..12].copy_from_slice(&len.to_le_bytes());
        gsm[row..row + 4].copy_from_slice(*tag);
        gsm[row + 4..row + 8].copy_from_slice(&start.to_le_bytes());
        gsm[row + 8..row + 12].copy_from_slice(&len.to_le_bytes());
        gsm.extend(header);
        gsm.extend(*data);
    }
    gsm
}

/// A table of parameters, each its kind's number, its name and its value: the same in a part's file and in a project's placement.
fn parameter_table(fields: &[(u8, &str, f64)]) -> Vec<u8> {
    let mut table = vec![0u8; 16];
    table[..4].copy_from_slice(&(fields.len() as u32).to_le_bytes());
    for (kind, name, value) in fields {
        let mut record = [0u8; 72];
        record[0] = *kind;
        record[24..24 + name.len()].copy_from_slice(name.as_bytes());
        if matches!(kind, 2..=4) {
            record[16..24].copy_from_slice(&value.to_le_bytes());
        } else {
            record[16..20].copy_from_slice(&(*value as i32).to_le_bytes());
        }
        table.extend(record);
    }
    table
}

/// One requested GUID, one project revision, one placed parameter table.
#[cfg(test)]
fn embedded_result(
    paths: &[std::path::PathBuf],
    project: &[(u128, String, &[u8])],
    revision: u8,
) -> (Vec<openarchistudio_core::engine::PlacedPart>, Vec<u128>) {
    use std::collections::BTreeMap;
    let key = ("00000001-0000-0000-0000-000000000000".to_owned(), format!("{revision:08x}-0000-0000-0000-000000000000"));
    let table = parameter_table(&[(2, "A", 1.25), (2, "B", 0.7), (2, "ZZYZX", 0.45)]);
    let tables = BTreeMap::from([(key.clone(), BTreeMap::from([(42, (table, Value::Null))]))]);
    let mut partial = Vec::new();
    let (_, mut objects) = openarchistudio_objects::library_assets(
        paths,
        &Default::default(),
        &tables,
        &mut [],
        project,
        &mut |id, _| partial.push(id),
        LibraryWatch::new(&|| false),
    )
    .unwrap();
    (objects.remove(&key).unwrap_or_default(), partial)
}

#[test]
fn embedded_gsm_uses_only_the_requested_identity_and_its_placed_values_offline() {
    let own = [vec![0; 49], parameter_table(&[(2, "A", 1.), (2, "B", 0.5), (2, "ZZYZX", 0.4)])].concat();
    let part = library_part(&[(b"DRAP", &own), (b"CSD3", b"block a,b,zzyzx"), (b"CSD2", b"rect2 0,0,a,b")]);
    let mut other = part.clone();
    other[72] = 9;
    let project = [
        (1, "Shelf.gsm".to_owned(), other.as_slice()),
        (2, "Полка.GSM".to_owned(), part.as_slice()),
        (3, "Полка.GSM".to_owned(), part.as_slice()),
        (4, "Bad.gsm".to_owned(), &part[..95]),
        (5, "../Outside.gsm".to_owned(), part.as_slice()),
    ];
    let (placed, partial) = embedded_result(&[], &project, 2);
    assert_eq!(partial, [4, 5]);
    assert_eq!(placed.len(), 1);
    let (row, instances) = &placed[0];
    assert_eq!(row["whole"], true, "{row}");
    assert_eq!(row["definition"]["name"], "Полка");
    assert_eq!(instances[&42]["Width"], 1250.);
    assert_eq!(instances[&42]["Depth"], 700.);
    assert!(embedded_result(&[], &project, 3).0.is_empty());
    assert!(embedded_result(&[], &project[..1], 2).0.is_empty());
}

#[test]
fn embedded_gsm_keeps_the_two_library_globals_out_of_the_instance_and_the_variant() {
    use std::collections::BTreeMap;
    let dims = parameter_table(&[(2, "A", 1.25), (2, "B", 0.6), (2, "ZZYZX", 0.8)]);
    let own = [vec![0; 49], dims.clone()].concat();
    let part = library_part(&[
        (b"DRAP", &own),
        (b"CSD3", b"block a,b,zzyzx\nok = libraryglobal('Display','Draw',show_it)\nif show_it then\nblock a,b,0.1\nendif"),
        (b"CSD2", b"rect2 0,0,a,b\nok = libraryglobal('Display','Draw',show_it)\nif show_it then\nline2 0,0,a,b\nendif"),
    ]);
    let defaults = [vec![0; 49], parameter_table(&[(13, "Draw", 1.)])].concat();
    let mut display = library_part(&[(b"DRAP", &defaults)]);
    display[72] = 3;
    display[88] = 4;
    display[104] = 0;
    let project = [(1, "Cabinet.gsm".into(), part.as_slice()), (2, "Display.gsm".into(), display.as_slice())];
    let id = |n: u32| format!("{n:08x}-0000-0000-0000-000000000000");
    let key = (id(1), id(2));
    let tables = BTreeMap::from([(key.clone(), BTreeMap::from([(42, (dims, Value::Null))]))]);
    let hidden = parameter_table(&[(13, "Draw", 0.)]);
    let shown = parameter_table(&[(13, "Draw", 1.)]);
    use openarchistudio_core::model_options::{Library, ProjectLibrary};
    let library = Library { guid: id(3), revision: id(4), ..Default::default() };
    let mut options = [
        ProjectLibrary { id: 3, model: true, table: &hidden, library: library.clone(), ..Default::default() },
        ProjectLibrary { id: 4, plan: true, table: &shown, library, ..Default::default() },
    ];
    let mut partial = Vec::new();
    let (_, objects) = openarchistudio_objects::library_assets(
        &[],
        &Default::default(),
        &tables,
        &mut options,
        &project,
        &mut |id, _| partial.push(id),
        LibraryWatch::new(&|| false),
    )
    .unwrap();
    assert!(partial.is_empty());
    let (row, instances) = &objects[&key][0];
    let def = &row["definition"];
    let mut session = Session::new();
    session.execute("object_load", &json!({"objects":[def]})).unwrap();
    let object = &session.model.objects[def["name"].as_str().unwrap()];
    object.check(&|_| true).unwrap();
    assert_eq!(object.view_bindings.len(), 2, "{row}");
    for plan in [false, true] {
        let mut fields = object.view_bindings.iter().map(|(key, value)| (key, value.library().expect("library display field")));
        let (key, binding) = fields.find(|(_, b)| b.plan == plan).unwrap();
        assert_eq!(binding.library, id(3));
        assert_eq!(binding.field, "draw");
        assert!(!instances[&42].contains_key(key));
        assert!(def["types"]["Standard"].get(key).is_none());
        let forms = if plan { "symbols" } else { "forms" };
        assert!(def[forms].as_array().unwrap().iter().any(|f| f["visible"].as_str().is_some_and(|s| s.contains(key.as_str()))));
    }

    // A variable STEP cannot be reduced to an array here. Freeze just
    // that drawing, leaving the other one's display switch independent.
    for fixed_plan in [false, true] {
        let body = |shape: &str, detail: &str, fixed| {
            let extra = if fixed {
                format!("for j = 1 to 3 step 1 + show_it\n{detail}\nnext j")
            } else {
                format!("if show_it then\n{detail}\nendif")
            };
            format!("{shape}\nok = libraryglobal('Display','Draw',show_it)\n{extra}")
        };
        let model = body("block a,b,zzyzx", "block a,b,0.2", !fixed_plan);
        let plan = body("rect2 0,0,a,b", "line2 0,0,a,b", fixed_plan);
        let part = library_part(&[(b"DRAP", &own), (b"CSD3", model.as_bytes()), (b"CSD2", plan.as_bytes())]);
        let project = [(1, "Cabinet.gsm".into(), part.as_slice()), (2, "Display.gsm".into(), display.as_slice())];
        let (_, objects) = openarchistudio_objects::library_assets(
            &[],
            &Default::default(),
            &tables,
            &mut options,
            &project,
            &mut |_, _| {},
            LibraryWatch::new(&|| false),
        )
        .unwrap();
        let (row, instances) = &objects[&key][0];
        let def = &row["definition"];
        let bindings = def["view_bindings"].as_object().unwrap();
        assert_eq!(bindings.len(), 1, "{row}");
        let (name, field) = bindings.iter().next().unwrap();
        assert_eq!(field["plan"], !fixed_plan);
        assert!(!instances[&42].contains_key(name));
        let (fixed, live) = if fixed_plan { ("symbols", "forms") } else { ("forms", "symbols") };
        assert!(!def[fixed].as_array().unwrap().is_empty());
        assert!(def[live].as_array().unwrap().iter().any(|item| item["visible"].as_str().is_some_and(|v| v.contains(name.as_str()))));
    }
}

#[test]
fn embedded_gsm_labels_library_globals_by_guid_for_each_saved_combination_without_placements() {
    use openarchistudio_core::model_options::{Field, Library, ProjectLibrary};
    let options = |visible: f64| parameter_table(&[(7, "Detail", 1.), (13, "Shown", visible), (7, "Cache", 5.)]);
    let (a, b) = (options(0.), options(1.));
    let defaults = [vec![0; 49], b.clone()].concat();
    let mut panel = library_part(&[
        (b"DRAP", &defaults),
        (b"CSD1", b"heading = 'Grille settings'\ndim names[2]\nnames[1]='Wire'\nnames[2]='Solid'"),
        (b"CSLV", b"values{2} 'Detail' 1,names[1],3,names[2]\nhideparameter 'Cache'\nif not Shown then lock 'Detail'"),
        (
            b"CSIU",
            b"ui_dialog heading,230,90\nui_groupbox 'Face',0,0,220,80\nui_outfield 'Pattern',10,20,90,18\nui_infield 'Detail',110,20,90,18",
        ),
    ]);
    panel[104] = 0;
    let project = [(7, "Renamed.gsm".to_owned(), panel.as_slice())];
    let mut panels = Vec::new();
    for (n, table, revision) in [(1, &a, 2), (2, &b, 2), (3, &b, 5)] {
        let fields = openarchistudio_objects::view_parameters(table, |key, kind, hidden, [rows, columns], values| Field {
            name: key.into(),
            kind: kind.into(),
            hidden,
            rows,
            columns,
            values,
            ..Default::default()
        })
        .unwrap();
        let library = Library {
            name: "Overlay".into(),
            guid: "00000001-0000-0000-0000-000000000000".into(),
            revision: format!("{revision:08x}-0000-0000-0000-000000000000"),
            fields,
            ..Default::default()
        };
        panels.push(ProjectLibrary { id: n, table, library, ..Default::default() });
    }
    let (_, objects) = openarchistudio_objects::library_assets(
        &[],
        &Default::default(),
        &Default::default(),
        &mut panels,
        &project,
        &mut |_, _| {},
        LibraryWatch::new(&|| false),
    )
    .unwrap();
    assert!(objects.is_empty());
    assert!(panels[2].library.title.is_empty());
    for (i, panel) in panels[..2].iter().enumerate() {
        let lib = &panel.library;
        assert_eq!(lib.title, "Grille settings");
        let detail = &lib.fields[0];
        assert_eq!(detail.name, "Detail");
        assert_eq!(detail.label, "Pattern");
        assert_eq!(detail.group, "Face");
        assert_eq!(detail.locked, i == 0);
        assert!(lib.fields[2].hidden);
        assert_eq!(json!(detail.choices), json!([{"value":1,"label":"Wire"},{"value":3,"label":"Solid"}]));
    }
}

#[test]
fn embedded_gsm_conflict_never_selects_an_external_or_arbitrary_copy() {
    let own = [vec![0; 49], parameter_table(&[(2, "A", 1.), (2, "B", 0.5), (2, "ZZYZX", 0.4)])].concat();
    let project = library_part(&[(b"DRAP", &own), (b"CSD3", b"block a,b,zzyzx")]);
    let external = library_part(&[(b"DRAP", &own), (b"CSD3", b"block a,b,zzyzx\naddz 1\nblock a,b,zzyzx")]);
    let dir = tempfile::tempdir().unwrap();
    let paths = [dir.path().join("companions.lcf")];
    std::fs::write(&paths[0], library_container(&[("A.gsm", &external)])).unwrap();
    let files = [(8, "B.gsm".into(), project.as_slice()), (9, "C.gsm".into(), external.as_slice())];
    let (one, issues) = embedded_result(&paths, &files[..1], 2);
    assert!(issues.is_empty());
    assert_eq!(one[0].0["definition"]["forms"].as_array().unwrap().len(), 1);
    let (none, issues) = embedded_result(&paths, &files, 2);
    assert!(none.is_empty());
    assert_eq!(issues, [8, 9]);
}

#[test]
fn embedded_gsm_calls_its_unplaced_macro_by_exact_revision_even_after_renaming() {
    let own = [vec![0; 49], parameter_table(&[(2, "A", 1.), (2, "B", 0.5), (2, "ZZYZX", 0.4)])].concat();
    // A reference table, version 1, with one UTF-16 label and a pair of GUIDs.
    let mut refs = vec![1, 0, 1, 0, 0, 0, 1, 0, 4, 0, 0, 0, b'P', 0, b'o', 0, b's', 0, b't', 0];
    let mut ids = [0; 32];
    ids[0] = 3;
    ids[16] = 4;
    refs.extend(ids);
    let mut part = library_part(&[(b"SRCM", &refs), (b"DRAP", &own), (b"CSD3", b"call \"Post\"")]);
    part[128 + 16 * 3 + 6] = 2;
    let mut post = library_part(&[(b"CSD3", b"block 1,1,0.2")]);
    post[72] = 3;
    post[88] = 4;
    post[104] = 0;
    let placed = |post: &[u8]| embedded_result(&[], &[(1, "Table.gsm".into(), &part), (2, "Renamed.gsm".into(), post)], 2).0;
    let translated = placed(&post);
    assert_eq!(translated[0].0["definition"]["forms"].as_array().unwrap().len(), 1);
    post[88] = 5;
    assert!(placed(&post).iter().all(|(row, _)| row["definition"]["forms"].as_array().is_none_or(Vec::is_empty)));
}

#[test]
fn a_placed_part_keeps_the_values_its_project_gave_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("shelves.lcf");
    let table =
        |a: f64, top: f64, kind: f64| parameter_table(&[(2, "A", a), (2, "B", 0.4), (2, "ZZYZX", 0.9), (9, "top", top), (0, "kind", kind)]);
    let own = [vec![0; 49], table(1., 3., 1.)].concat();
    let model = b"material top\ngosub 100 * kind\nend\n100:\n200:\nblock a, b, 0.02\nreturn\n300:\nblock a, b, 0.02\naddz 0.3\nblock a, b, 0.02\ndel 1\nreturn";
    let part = library_part(&[(b"DRAP", &own), (b"CSD3", model), (b"CSD2", b"rect2 0, 0, a, b")]);
    std::fs::write(&path, library_container(&[("Стеллаж.gsm", &part)])).unwrap();
    let key = |revision: u8| ("00000001-0000-0000-0000-000000000000".to_owned(), format!("{revision:08x}-0000-0000-0000-000000000000"));
    let tables = |revision| {
        let placed = [(11, table(1.2, 5., 2.)), (12, table(0.8, 6., 2.)), (13, table(1.2, 5., 3.)), (14, table(0.6, 6., 1.))]
            .map(|(id, table)| (id, (table, Value::Null)));
        std::collections::BTreeMap::from([(key(revision), std::collections::BTreeMap::from(placed))])
    };
    let names = std::collections::BTreeSet::new();
    let counts = std::cell::Cell::new((0, 0, 0));
    let read = |revision| {
        openarchistudio_objects::library_assets(
            std::slice::from_ref(&path),
            &names,
            &tables(revision),
            &mut [],
            &[],
            &mut |_, _| {},
            LibraryWatch { cancelled: &|| false, converting: &|done, total, steps| counts.set((done, total, steps)) },
        )
    };
    let (_, parts) = read(2).unwrap();
    assert!(matches!(counts.get(), (4, 4, 1..)));
    // What chooses another body makes another object. The size and the finish are values of the same one, whichever way the
    // script came to it.
    let found = &parts[&key(2)];
    assert_eq!(found.len(), 2, "{found:?}");
    let (two, three) = if found[0].1.len() == 3 { (&found[0], &found[1]) } else { (&found[1], &found[0]) };
    for ((row, _), bodies) in [(two, 1), (three, 2)] {
        assert_eq!((&row["whole"], row["definition"]["forms"].as_array().unwrap().len()), (&json!(true), bodies), "{row}");
    }
    let value = |id: u128, name: &str| two.1[&id][name].clone();
    assert_eq!([value(11, "Width"), value(12, "Width"), value(12, "Depth")], [json!(1200.), json!(800.), json!(400.)]);
    assert_eq!(value(14, "Width"), json!(600.));
    assert_eq!([value(11, "Input_top"), value(12, "Input_top")], [5, 6]);
    assert_eq!(three.1.keys().collect::<Vec<_>>(), [&13]);
    // Another revision of the part is another part.
    assert!(read(4).unwrap().1.is_empty());
    assert!(
        openarchistudio_objects::library_assets(&[path], &names, &tables(2), &mut [], &[], &mut |_, _| {}, LibraryWatch::new(&|| true))
            .is_err()
    );
}

fn library_container(files: &[(&str, &[u8])]) -> Vec<u8> {
    let mut lcf = vec![0u8; 44];
    lcf[..4].copy_from_slice(b"GLCF");
    lcf[9] = 1;
    lcf[24..28].copy_from_slice(b"MAIN");
    lcf[36..40].copy_from_slice(&(files.len() as u32).to_be_bytes());
    for (name, data) in files {
        let name = name.encode_utf16().flat_map(u16::to_be_bytes).collect::<Vec<_>>();
        let mut record = [0u8; 20 + 56 + 12];
        let size = (record.len() + name.len() + data.len()) as u32;
        record[..4].copy_from_slice(b"FILE");
        record[16..20].copy_from_slice(&size.to_be_bytes());
        record[27] = 56;
        record[28..32].copy_from_slice(&((12 + name.len()) as u32).to_be_bytes());
        record[64..68].copy_from_slice(&(data.len() as u32).to_be_bytes());
        record[84..88].copy_from_slice(&((name.len() / 2) as u32).to_be_bytes());
        lcf.extend(record);
        lcf.extend(name);
        lcf.extend(*data);
    }
    let bytes = lcf.len() as u32;
    lcf[40..44].copy_from_slice(&(bytes - 24).to_be_bytes());
    lcf
}

#[test]
fn packages_resolve_dependencies_and_keep_the_same_gsm_in_a_folder_or_archive() {
    let dir = tempfile::tempdir().unwrap();
    let folder = dir.path().join("base");
    std::fs::create_dir(&folder).unwrap();
    let info = r#"<Package packageID="base" version="28" subVersion="3"><LCFPath lcfPath="example.lcf"/></Package>"#;
    std::fs::write(folder.join("package.info"), info).unwrap();
    let lcf = single_block_library();
    std::fs::write(folder.join("example.lcf"), &lcf).unwrap();
    let archive = dir.path().join("parts.libpack");
    let bytes = openarchistudio_core::project_file::zip_files(&[
        ("package.info",br#"<Package packageID="extra"><Dependency packageID="base" minSubVersion="3"/><LCFPath lcfPath="example.lcf"/><LocDataPath>loc.info</LocDataPath></Package>"#,true),
        ("loc.info",b"<Localization><MappingDefinitions>definitions.json</MappingDefinitions></Localization>",true),
        ("definitions.json",b"{}",true),
        ("example.lcf",&lcf,true),
    ]).unwrap();
    std::fs::write(&archive, bytes).unwrap();
    let read = |paths: &[std::path::PathBuf]| openarchistudio_objects::read_sources(paths, &serde_json::Value::Null, &|| false).unwrap();
    let single = read(std::slice::from_ref(&archive));
    assert_eq!(single["packages"]["parts.libpack"]["dependencies"][0]["resolved"], false);
    let subset =
        |ids: serde_json::Value| openarchistudio_objects::read_sources(std::slice::from_ref(&archive), &json!({"guids":ids}), &|| false);
    assert_eq!(subset(json!([single["entries"][0]["guid"]])).unwrap(), single);
    let empty = subset(json!([])).unwrap();
    assert_eq!(empty["summary"], single["summary"]);
    assert_eq!(empty["entries"], json!([]));
    assert!(subset(json!(["bad id"])).is_err());
    // The list alone says what may be placed and converts nothing.
    let ask = |settings: serde_json::Value| openarchistudio_objects::read_sources(std::slice::from_ref(&archive), &settings, &|| false);
    let index = ask(json!({"index":true})).unwrap();
    assert_eq!((&index["totals"], index["entries"].as_array().unwrap().len()), (&json!({"listed":1}), 1));
    for key in ["path", "guid", "revision", "source_version"] {
        assert_eq!(index["entries"][0][key], single["entries"][0][key], "{key}");
    }
    assert!(index["entries"][0].get("definition").is_none() && index["entries"][0]["kind"].is_string());
    assert_eq!(ask(json!({"index":false})).unwrap(), single);
    assert!(ask(json!({"index":1})).is_err() && ask(json!({"index":true,"guids":[]})).is_err());
    let both = read(&[folder.clone(), archive]);
    assert_eq!(both["packages"]["parts.libpack"]["dependencies"][0]["resolved"], true);
    assert_eq!(both["packages"]["parts.libpack"]["tables"][0]["path"], "definitions.json");
    assert_eq!(both["totals"], json!({"converted":1,"partial":1}), "{both}");
    assert_eq!(both["entries"][0]["definition"]["forms"], both["entries"][1]["definition"]["forms"]);
    assert_eq!(both["entries"][0]["definition"]["forms"].as_array().unwrap().len(), 1);
    let native = dir.path().join("embedded.libpack");
    let metadata = info.replace("subVersion", "subversion");
    let packed = library_container(&[("package.info", metadata.as_bytes()), ("example.lcf", &lcf)]);
    std::fs::write(&native, packed).unwrap();
    let result = read(std::slice::from_ref(&native));
    assert_eq!(result["packages"]["embedded.libpack"]["subversion"], 3);
    assert_eq!(result["totals"], json!({"converted":1}));
    assert_eq!(result["entries"][0]["definition"], both["entries"][0]["definition"]);
    // The inner directory must end within its own entry, even with more files after it.
    let bad = library_container(&[("package.info", info.as_bytes()), ("example.lcf", &lcf[..lcf.len() - 1]), ("next", &[0])]);
    std::fs::write(&native, bad).unwrap();
    assert!(openarchistudio_objects::inspect(&native, &|| false).is_err());
    std::fs::write(folder.join("package.info"), info.replace("example.lcf", "../untrusted.lcf")).unwrap();
    assert!(openarchistudio_objects::inspect(&folder, &|| false).is_err());
    let mut broken = lcf;
    broken.truncate(140);
    let path = dir.path().join("broken.lcf");
    std::fs::write(&path, broken).unwrap();
    assert!(openarchistudio_objects::inspect(&path, &|| false).is_err());
}

#[test]
fn additional_catalog_places_a_sheet_marker_adaptive_panel_and_site_objects() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/object-library/catalog");
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let params = json!({"paths":[source]});
    let imported = s.execute("library_import", &params).unwrap();
    assert_eq!(imported["totals"], json!({"converted":9}));
    s.execute("sheet", &json!({"number":"S10","name":"Courtyard"})).unwrap();
    let frame = s.execute("object_place", &json!({"object":"oas.drawing-frame","variant":"A3","sheet":"S10"})).unwrap();
    assert!(frame["id"].is_number());
    assert_eq!(frame["title_block"], "Drawing Frame: A3");
    for (number, size, orientation, dims) in [
        ("S11", "A2", "landscape", [594., 420.]),
        ("S12", "A3", "portrait", [297., 420.]),
        // Custom sizes keep the entered order. Portrait swaps the two axes.
        ("S13", "360x510", "landscape", [360., 510.]),
        ("S14", "510x360", "portrait", [360., 510.]),
    ] {
        s.execute("sheet", &json!({"number":number,"name":number,"size":size,"orientation":orientation,"title_block":"none"})).unwrap();
        let frame = s.execute("object_place", &json!({"object":"oas.drawing-frame","sheet":number})).unwrap();
        let (_, variant) = frame["title_block"].as_str().unwrap().split_once(": ").unwrap();
        let paper = s.model.objects["Drawing Frame"].paper(variant).unwrap();
        assert_eq!([paper.0, paper.1], dims);
    }
    assert_eq!(s.model.objects["Drawing Frame"].types.len(), 5);
    let card = s.execute("object_place", &json!({"object":"oas.room-card","sheet":"S10","at":[55,48],"values":{"Name":"Hall"}})).unwrap();
    s.execute("object_edit", &json!({"id":card["id"],"values":{"Name":"Studio 01"}})).unwrap();
    assert_eq!(s.execute("object_info", &json!({"id":card["id"]})).unwrap()["local"]["Name"], "Studio 01");
    s.execute("object_place", &json!({"object":"oas.axis-tag","sheet":"S10","at":[30,48],"values":{"Code":"D4"}})).unwrap();
    let frame = json!({"frames":{"1":{"origin":[0,0,50]},"2":{"origin":[1500,0,50]},"3":{"origin":[1500,0,900]},"4":{"origin":[0,0,900]}}});
    let placed = s.execute("object_place", &json!({"object":"oas.guard-panel","at":[0,0],"adaptive":frame})).unwrap();
    assert_eq!(s.execute("object_info", &json!({"id":placed["id"]})).unwrap()["adaptive"], true);
    let mut cases = 0;
    for (i, key) in ["oas.site-tree", "oas.standing-figure", "oas.parking-car", "oas.angle-section", "oas.service-unit"].iter().enumerate()
    {
        let info = s.execute("object_info", &json!({"object":key})).unwrap();
        for (j, size) in info["variants"].as_array().unwrap().iter().enumerate() {
            cases += check_sizes_and_materials(&s.model, key, size.as_str().unwrap(), true).unwrap();
            let placed = s.execute("object_place", &json!({"object":key,"variant":size,"at":[i*8000,j*8000],"mirrored":j%2==1})).unwrap();
            let info = s.execute("object_info", &json!({"id":placed["id"]})).unwrap();
            assert_eq!(info["grips"].as_array().unwrap().len(), [2, 0, 4, 1, 3][i], "{key} {size}");
        }
    }
    assert_eq!(cases, 94);
    let text = s.model.to_archive_json().unwrap();
    let (back, skipped) = Model::read(&text).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(back.to_json().unwrap(), s.model.to_json().unwrap());
}

#[test]
fn an_assembly_keeps_individual_sizes_and_can_be_placed_without_its_sources() {
    let mut s = Session::new();
    let first =
        s.execute("object_place", &json!({"object":"oas.studio-table","at":[2000,1100],"values":{"width":1660}})).unwrap()["id"].clone();
    let next =
        s.execute("object_place", &json!({"object":"oas.studio-table","at":[4000,1600],"angle":90,"offset":35})).unwrap()["id"].clone();
    let before = s.model.elements.len();
    s.execute("object_compose", &json!({"ids":[first,next],"name":"Workspace"})).unwrap();
    assert_eq!(s.model.elements.len(), before);
    let f = &s.model.objects["Workspace"];
    assert_eq!(f.nested.len(), 1);
    let parts = serde_json::to_value(&f.nested_instances).unwrap();
    assert_eq!(parts[0]["values"]["Width"], 1660.0);
    assert_eq!(parts[1]["at"], json!([2000.0, 500.0]));
    assert_eq!(parts[1]["offset"], 35.0);
    assert_eq!(parts[1]["angle"], 90.0);
    let dir = tempfile::tempdir().unwrap();
    let pack = dir.path().join("Workspace.oaslib");
    let file = dir.path().join("Workspace.oas");
    s.execute("object_export", &json!({"objects":["Workspace"],"path":file})).unwrap();
    let source: serde_json::Value = serde_json::from_slice(&std::fs::read(file).unwrap()).unwrap();
    assert!(source["parts"][0]["object"]["body"].is_array());
    assert!(source["parts"][0].get("family").is_none());
    assert_eq!(source["placements"][0]["object"], parts[0]["object"]);
    assert_eq!(source["placements"][0]["variant"], parts[0]["variant"]);
    assert_eq!(source["placements"][0]["values"], parts[0]["values"]);
    let mut inline = source.clone();
    inline.as_object_mut().unwrap().remove("oas");
    let mut direct = Session::new();
    let loaded = direct.execute("object", &json!({"definition":inline})).unwrap();
    assert_eq!(loaded["object"]["variants"], source["variants"]);
    assert_eq!(loaded["object"]["placements"], source["placements"]);
    let mut batch = Session::new();
    batch.execute("object_load", &json!({"objects":[inline]})).unwrap();
    assert_eq!(batch.model.objects["Workspace"].nested_instances, direct.model.objects["Workspace"].nested_instances);
    let part = &mut inline["parts"][0];
    part["family"] = part["object"].take();
    part.as_object_mut().unwrap().remove("object");
    assert!(direct.execute("object", &json!({"definition":inline})).is_err());
    assert!(batch.execute("object_load", &json!({"objects":[inline]})).is_err());
    let mut ambiguous = source.clone();
    ambiguous["placements"][0]["family"] = json!("Other");
    assert!(s.execute("object_load", &json!({"objects":[ambiguous],"update":true})).is_err());
    s.execute("object_export", &json!({"objects":["Workspace"],"path":pack})).unwrap();
    let mut clean = Session::new();
    openarchistudio_archicad::attach(&mut clean);
    clean.execute("library_import", &json!({"paths":[pack]})).unwrap();
    clean.execute("object_place", &json!({"object":"Workspace","at":[0,0]})).unwrap();
    let text = clean.model.to_archive_json().unwrap();
    let data: serde_json::Value = serde_json::from_str(&text).unwrap();
    let assembly = &data["objects"]["Workspace"];
    assert!(assembly["parts"][0]["object"]["body"].is_array());
    assert!(assembly["placements"][0]["variant"].is_string());
    let placement = data["elements"].as_object().unwrap().values().find(|e| e["category"] == "component").unwrap();
    assert!(placement["object"].is_string() && placement["variant"].is_string());
    assert!(placement.get("family").is_none());
    let (back, skipped) = Model::read(&text).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(back.to_json().unwrap(), clean.model.to_json().unwrap());
}

#[test]
fn local_axes_survive_an_import_and_a_return_to_the_previous_frame() {
    let dir = tempfile::tempdir().unwrap();
    let src = dir.path().join("Axles.gdl");
    std::fs::write(&src, "roty 90\naddz 0.2\ncylind 0.7,0.07\ndel 2\nrotx 90\nblock 1.2,0.4,0.2\ndel 1\nrotz 45\nmulx -1\nblock 1,0.5,0.1")
        .unwrap();
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let report = s.execute("library_import", &json!({"paths":[src]})).unwrap();
    assert_eq!(report["totals"], json!({"converted":1}), "{report}");
    let f = &s.model.objects["Axles"];
    let v = f.values("Standard", &Default::default()).unwrap();
    let pieces = f.pieces(&v).unwrap();
    assert_eq!(pieces.len(), 3);
    let bounds = |i: usize, axis: usize| {
        pieces[i].tris.iter().flatten().map(|p| p[axis]).fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], x| [a.min(x), b.max(x)])
    };
    assert_eq!(bounds(0, 0), [200., 900.]);
    assert_eq!(bounds(1, 1), [-200., 0.]);
    assert_eq!(bounds(2, 2), [0., 100.]);

    // Two parameter-driven turns about distinct local origins. The
    // second axis follows the first turn. DEL restores the outer frame.
    let turned = dir.path().join("Tilt.gdl");
    std::fs::write(&turned, "addx 2\nrotx A*90\naddy 1\nroty A*90\nblock 1,2,3\ndel 4\nblock 0.1,0.2,0.3").unwrap();
    let report = s.execute("library_import", &json!({"paths":[turned],"settings":{"sizes_mm":{"A":1000}}})).unwrap();
    assert_eq!(report["totals"], json!({"converted":1}), "{report}");
    let f = &s.model.objects["Tilt"];
    for (width, lo, hi) in [(1000, [2000., 0., 1000.], [5000., 1000., 3000.]), (2000, [1000., -3000., 0.], [2000., -1000., 3000.])] {
        let v = f.values("Standard", &std::collections::BTreeMap::from([("Width".to_owned(), json!(width))])).unwrap();
        let pieces = f.pieces(&v).unwrap();
        assert_eq!(pieces.len(), 2);
        let [min, max] = f.conservative_bounds(&v).unwrap();
        for j in 0..3 {
            let axis = pieces[0].tris.iter().flatten().map(|p| p[j]);
            let lower = axis.clone().fold(f64::INFINITY, f64::min);
            let upper = axis.fold(f64::NEG_INFINITY, f64::max);
            assert!((lower - lo[j]).abs() < 1e-7 && (upper - hi[j]).abs() < 1e-7);
            assert!(min[j] <= lower && max[j] >= upper);
        }
        assert_eq!((pieces[1].bottom, pieces[1].top), (0., 300.));
    }

    // Arms that turn differently each place what follows in their own axes.
    let turned = dir.path().join("Arms.gdl");
    std::fs::write(&turned, "block 1,1,1\nif A > 1 then\nrotx A*30\nelse\nroty A*30\nendif\nblock 1,2,3").unwrap();
    let report = s.execute("library_scan", &json!({"paths":[turned],"settings":{"sizes_mm":{"A":1000}},"details":true})).unwrap();
    assert_eq!(report["totals"], json!({"converted":1}), "{report}");
    assert_eq!(report["entries"][0]["features"]["model"]["forms"], 3, "{report}");

    // A group starts in its own frame. Its local hole must not punch a
    // previously placed solid. A singular matrix has no usable local basis.
    let grouped = dir.path().join("Sleeve.gdl");
    let sleeve = "addx 2\ngroup \"stock\"\nblock 1,1,1\nendgroup\ngroup \"bore\"\nadd 0.5,0.5,-0.1\ncylind 1.2,0.15\nendgroup\n";
    std::fs::write(&grouped, format!("{sleeve}placegroup subgroup(\"stock\",\"bore\")")).unwrap();
    s.execute("library_import", &json!({"paths":[grouped]})).unwrap();
    let f = &s.model.objects["Sleeve"];
    assert_eq!(f.forms.len(), 2);
    assert!(f.forms[1].void);
    let solids = f.pieces(&f.values("Standard", &Default::default()).unwrap()).unwrap();
    assert!(!solids.is_empty());
    assert!(solids.iter().flat_map(|p| p.tris.iter().flatten()).all(|p| (2000.0..=3000.0).contains(&p[0])));
    let grouped = dir.path().join("Separate.gdl");
    std::fs::write(&grouped, format!("{sleeve}block 2,2,2\nplacegroup subgroup(\"stock\",\"bore\")")).unwrap();
    let report = s.execute("library_import", &json!({"paths":[grouped]})).unwrap();
    assert_eq!(report["totals"], json!({"converted":1}), "{report}");
    let f = &s.model.objects["Separate"];
    let solids = f.pieces(&f.values("Standard", &Default::default()).unwrap()).unwrap();
    // The bore is cut from the group's own block, never from the one placed before.
    assert!(solids[0].tris.iter().flatten().all(|p| p.iter().all(|v| [2000., 4000., 0.].contains(v))), "{:?}", solids[0].tris);
    assert_eq!(solids.len(), 2);
    std::fs::write(&grouped, "xform 1,0,0,0,1,0,0,0,0,0,1,0\nblock 1,1,1").unwrap();
    let report = s.execute("library_scan", &json!({"paths":[grouped]})).unwrap();
    assert_eq!(report["totals"], json!({"unsupported":1}));

    // Multiple outlines must not be joined by an artificial diagonal.
    let part = dir.path().join("Panel.xml");
    std::fs::write(
        &part,
        r#"<Symbol IsPlaceable="true">
        <Script_3D>put 0,0,0,15,2, 0.3,0,0,15,2, 0.3,0.2,0,15,2, 0,0.2,0,15,2
            cprism_{3} "top","base","edge",7,nsp/5,0.01,get(nsp)</Script_3D>
        <Script_2D>poly2_ 8,1, 0,0,1, 0.3,0,1, 0.3,0.2,1, 0,0.2,-1,
            0.1,0.1,1, 0.2,0.1,1, 0.2,0.15,1, 0.1,0.15,-1</Script_2D></Symbol>"#,
    )
    .unwrap();
    let report = s.execute("library_import", &json!({"paths":[part],"allow_partial":true})).unwrap();
    assert_eq!(report["totals"], json!({"partial":1}), "{report}");
    let panel = &s.model.objects["Panel"];
    let values = panel.values("Standard", &Default::default()).unwrap();
    assert_eq!(panel.pieces(&values).unwrap().len(), 1);
    let outlines = panel.marks(&values).unwrap();
    assert_eq!(outlines.len(), 2);
    for line in outlines {
        // Its flags ask for the contour alone, and not for the side that would close it.
        assert!(matches!(&line, openarchistudio_core::object::Mark::Line(p) if p.len() == 4), "{line:?}");
    }

    // Only the matching revision receives the recorded host values. This
    // original fixture hides the model when its view options are missing.
    let path = dir.path().join("Opening.xml");
    let id = "00000001-1234-1234-1234-000000000001";
    let revision = "00000002-1234-1234-1234-000000000002";
    let xml = format!(
        r#"<Symbol Signature="{}" IsPlaceable="true" UNID="{{{id}}}-{{{revision}}}">
    <Parameters><Length Name="A"><Value>1</Value></Length><Length Name="B"><Value>2</Value></Length></Parameters>
    <Script_3D><![CDATA[
        ok = libraryglobal("View","Detail",detail)
        if ok = 0 and glob_preview_mode = 0 then 100
        if wall_mat_b <> 9 goto 100
        put 0,0,15,A,0,15,A,B,15,0,B,15
        wallhole 4,1,get(nsp)
        addx 0.1
        xform 0,-1,0,A, 1,0,0,0, 0,0,1,wido_sill_height
        block B,not(ok)*wall_thickness,wido_frame_thickness
        del 1 + 1
        prism_ 3,0.1, 0,0,979, 0.4,360,4079, 0.2,360,4079
        100:
        end
    ]]></Script_3D></Symbol>"#,
        u32::from_be_bytes(*b"WSYM")
    );
    std::fs::write(&path, xml).unwrap();
    let host = |rev: &str| {
        json!({"pln_openings":{(format!("{id}/{rev}")):{
            "kind":"window","width_mm":1300,"height_mm":1700,"wall_thickness_mm":325,"sill_mm":850,
            "frame_depth_mm":120,"base_surface":9
        }}})
    };
    let read = |rev: &str| openarchistudio_objects::read_sources(std::slice::from_ref(&path), &host(rev), &|| false).unwrap();
    assert!(s.execute("library_scan", &json!({"paths":[path],"settings":host(revision)})).is_err());
    let other = read(id);
    assert_eq!(other["entries"][0]["sizes_mm"]["A"], 1000.);
    // With nothing to show, a window is still a live hole of its own width and height.
    let unhosted = &other["entries"][0];
    assert_eq!((&other["totals"], &unhosted["features"]["model"]["forms"]), (&json!({"partial":1}), &json!(1)));
    let cut = &unhosted["definition"]["forms"][0];
    assert_eq!(cut["cuts"], "host");
    assert_eq!(cut["profile"][2], json!(["Width / 2", "Height"]));
    let report = read(revision);
    let imported = &report["entries"][0];
    assert_eq!(imported["status"], "partial", "{imported}");
    // The hole its script cuts in the wall, and two bodies.
    assert_eq!(imported["features"]["model"]["forms"], 3, "{imported}");
    s.execute("object_load", &json!({"objects":[imported["definition"]]})).unwrap();
    let f = &s.model.objects["Opening"];
    let v = f.values("Standard", &Default::default()).unwrap();
    let geometry = f.pieces(&v).unwrap();
    assert_eq!((geometry.len(), f.host_voids(&v).unwrap().len()), (2, 1));
    // As it stands in the wall it goes to, 200 mm thick unless one is given: along it, out of its face and up.
    for (axis, expected) in [[1200., 1400.], [-870., -750.], [0., 1700.]].into_iter().enumerate() {
        let coords = geometry[0].tris.iter().flatten().map(|p| p[axis]);
        assert_eq!(coords.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], x| [a.min(x), b.max(x)]), expected);
    }
    assert_eq!(f.forms[2].sketch.len(), 2);

    // A draft view exits before the detailed view. Its offset, buffer and
    // writes must affect only its own geometry when the input changes.
    let draft = dir.path().join("Detail.xml");
    std::fs::write(
        &draft,
        r#"<Symbol IsPlaceable="true">
        <Parameters><Length Name="A"><Value>1</Value></Length></Parameters>
        <Script_3D><![CDATA[
            h = 0.3
            if A < 1 then
                h = 0.1
                addx 0.2
                put 1
                block A,0.2,h
                end
            endif
            block A,0.2,h+nsp
        ]]></Script_3D>
    </Symbol>"#,
    )
    .unwrap();
    s.execute("library_import", &json!({"paths":[draft]})).unwrap();
    let f = &s.model.objects["Detail"];
    for (width, x, height) in [(800, 200., 100.), (1200, 0., 300.)] {
        let v = f.values("Standard", &std::collections::BTreeMap::from([("Width".to_string(), json!(width))])).unwrap();
        let geometry = f.pieces(&v).unwrap();
        assert_eq!(geometry.len(), 1);
        let points = geometry[0].tris.iter().flatten();
        assert_eq!(points.clone().map(|p| p[0]).fold(f64::INFINITY, f64::min), x);
        assert_eq!(points.map(|p| p[2]).fold(0., f64::max), height);
    }

    // Do not count a name just because it prefixes a different parameter.
    // Once the only dependent shape is lost the result is a snapshot.
    let linked = dir.path().join("Linked.xml");
    for (model, plan, status) in [("block A,gap_extra,0.2", "rect2 0,0,A,B", "partial"), ("block 1,1,1", "", "static")] {
        std::fs::write(
            &linked,
            format!(
                r#"<Symbol IsPlaceable="true">
            <Parameters><Length Name="A"><Value>1</Value></Length><Length Name="B"><Value>2</Value></Length>
                <Length Name="gap"><Value>0.1</Value></Length><Length Name="gap_extra"><Value>0.2</Value></Length>
            </Parameters>
            <Script_3D>{model}
                block gap,missing,1
            </Script_3D>
            <Script_2D>{plan}</Script_2D>
        </Symbol>"#
            ),
        )
        .unwrap();
        let report = s.execute("library_scan", &json!({"paths":[linked],"details":true})).unwrap();
        let entry = &report["entries"][0];
        let params = &entry["features"]["parameters"];
        assert_eq!(entry["status"], status, "{report}");
        if status == "partial" {
            assert_eq!(params["usage"], json!({"plan":["Depth","Width"],"model":["Input_gap_extra","Width"],"unlinked":1}), "{report}");
            assert_eq!(params["editable"], 3);
            assert_eq!(entry["definition"]["parameters"].as_array().unwrap().len(), 3);
        } else {
            assert_eq!(params["editable"], 0);
            assert_eq!(params["usage"]["unlinked"], 4);
            assert!(s.execute("library_import", &json!({"paths":[linked],"allow_partial":true})).is_err());
        }
    }

    // A translated form may be visible only in an alternate level of
    // detail. Report the actual initial pieces separately from the recipe.
    let detail = dir.path().join("DetailModes.xml");
    for (width, expected) in [(0.8, 0), (1.2, 1)] {
        std::fs::write(
            &detail,
            format!(
                r#"<Symbol IsPlaceable="true">
            <Parameters><Length Name="A"><Value>{width}</Value></Length></Parameters>
            <Script_3D><![CDATA[
                if A > 1 then
                    block A,0.2,0.1
                endif
            ]]></Script_3D>
            <Script_2D>rect2 0,0,A,0.2</Script_2D>
        </Symbol>"#
            ),
        )
        .unwrap();
        let report = s.execute("library_scan", &json!({"paths":[detail]})).unwrap();
        let features = &report["entries"][0]["features"];
        assert_eq!(features["model"]["forms"], 1, "{report}");
        assert_eq!(features["initial"], json!({"variant":"Standard","pieces":expected,"marks":1}), "{report}");
        if expected == 0 {
            assert_eq!(features["section"], "no_initial_body");
        }
    }

    let many = dir.path().join("Outlines.xml");
    std::fs::write(
        &many,
        r#"<Symbol IsPlaceable="true"><Script_2D>
        for i = 1 to 1027
            rect2 i,0,i+0.5,0.5
        next i
    </Script_2D></Symbol>"#,
    )
    .unwrap();
    let report = s.execute("library_scan", &json!({"paths":[many]})).unwrap();
    assert_eq!(report["totals"], json!({"converted":1}), "{report}");
    assert_eq!(report["entries"][0]["features"]["plan"], json!({"symbols":1027}));

    let limit = openarchistudio_core::object::MAX_SYMBOLS;
    let more = dir.path().join("MoreOutlines.xml");
    std::fs::write(
        &more,
        format!("<Symbol IsPlaceable=\"true\"><Script_2D>\nfor i = 1 to {}\nrect2 i,0,i+0.5,0.5\nnext i\n</Script_2D></Symbol>", limit + 3),
    )
    .unwrap();
    let report = s.execute("library_scan", &json!({"paths":[more]})).unwrap();
    assert_eq!(report["totals"], json!({"partial":1}), "{report}");
    assert_eq!(report["entries"][0]["features"]["plan"], json!({"symbols":limit,"omitted":3}));

    let plate = dir.path().join("Plate.xml");
    std::fs::write(
        &plate,
        r#"<Symbol IsPlaceable="true">
        <Script_3D><![CDATA[
            thickness = 3/8" ! fractional inches
            width = 1'-3 1/2"
            if str{2}("%0.64fi", width) = `15 1/2"` then block width,2.54E-1,thickness
            addx 0.125
            roty 90
            cutplane{2} 0,3
            del 2
            addz 0.05
            cutplane 0
            del 1
            block 0.4,0.4,0.4
            cutend
            cutend
            cutform 4,1,18,0,0,-1,0, 0.1,0,31, 0.2,0,31, 0.2,0.2,31, 0.1,0.2,31
            block 0.3,0.2,0.1
            cutend
            prism_ 3,0, 0,0,15, 1,0,15, 1,1,15
            cylind 0,0.02
            block 1,0,1
            group "quarter"
                prism_ 8,0.05, 0,0,900, 0.003,0,15, 0.005,0,15, 0.005,0,15, 0,90,4015, 0,0.003,15, 0,0,900, 0,-90,4015
            endgroup
            mulx -1
            placegroup "quarter"
            del 1
            gosub "finish"
            block 1,1,1
            "finish":
        ]]></Script_3D>
        <Script_2D>poly2_ 7,1, 0,0,1, 0.1,0,1, 0,1,800, 0,0.1,1001, 0,0,900, 0,90,4001, -0.100001,0,1</Script_2D>
    </Symbol>"#,
    )
    .unwrap();
    let report = s.execute("library_import", &json!({"paths":[plate],"allow_partial":true})).unwrap();
    let f = s.model.objects.get("Plate").unwrap_or_else(|| panic!("{report}"));
    let v = f.values("Standard", &Default::default()).unwrap();
    let shapes = f.pieces(&v).unwrap();
    assert_eq!(shapes.len(), 5);
    let sketches = f.forms.iter().map(|form| serde_json::to_value(&form.sketch).unwrap());
    let turned = |edges: &serde_json::Value| edges.as_array().is_some_and(|edges| edges.iter().any(|edge| edge["turn"].is_number()));
    let edges = sketches.into_iter().find(turned).expect("a quarter of a ring keeps its arcs");
    assert_eq!(edges.as_array().unwrap().len(), 4);
    assert_eq!([&edges[1]["turn"], &edges[3]["turn"]], [-90., 90.]);
    for [x, y, _] in shapes[4].tris.iter().flatten() {
        assert!(*x <= 1e-8 && *y >= -1e-8 && (2.999999..=5.000001).contains(&x.hypot(*y)));
    }
    // The slot leaves the two ends of its block, and a prism of no height is a face.
    assert!(shapes[2].tris.iter().flatten().all(|p| [0., 100., 200., 300.].contains(&p[0])), "{:?}", shapes[2].tris);
    let six = |[a, b, c]: &[[f64; 3]; 3]| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    assert!((shapes[2].tris.iter().map(six).sum::<f64>() / 6. - 2. * 100. * 200. * 100.).abs() < 1.);
    assert!(shapes[3].surface);
    for (piece, extents) in shapes.iter().zip([[393.7, 254., 9.525], [125., 400., 50.]]) {
        for (axis, expected) in extents.into_iter().enumerate() {
            let extent = piece.tris.iter().flatten().map(|p| p[axis]).fold(0., f64::max);
            assert!((extent - expected).abs() < 1e-8);
        }
    }
    let marks = f.marks(&v).unwrap();
    assert!(matches!(&marks[..], [openarchistudio_core::object::Mark::Line(line)] if line.len()>=38));

    let bevel = dir.path().join("Bevel.xml");
    std::fs::write(
        &bevel,
        r#"<Symbol IsPlaceable="true"><Script_3D>
        model solid
        sprism_ 1,1,1, 4, 0,0,1,0,0.2,45, 0,0,15, 0.4,0,15, 0.4,0.1,15, 0,0.1,15
        sprism_{2} 1,1,1, 4, 0,0,0,1,0.5,45, 0,0,0,1,0.05,-45,
            0,0,15,1, 0.1,0,15,2, 0.1,0.1,15,3, 0,0.1,15,"side"
        put 0,0,15,1, 0.1,0,15,1, 0.1,0.1,15,1, 0,0.1,15,1
        sprism_{2} 1,1,1, 4, 0,0,1,0,0.15,0, 0,0,1,0,0.2,0, get(nsp)
    </Script_3D></Symbol>"#,
    )
    .unwrap();
    let report = s.execute("library_import", &json!({"paths":[bevel],"allow_partial":true})).unwrap();
    let f = s.model.objects.get("Bevel").unwrap_or_else(|| panic!("{report}"));
    let shapes = f.pieces(&f.values("Standard", &Default::default()).unwrap()).unwrap();
    assert_eq!(shapes.len(), 3, "{report}");
    for (i, axis, heights) in [(0, 1, [[0., 200.], [0., 300.]]), (1, 0, [[50., 500.], [150., 400.]]), (2, 1, [[150., 200.]; 2])] {
        for (edge, [lo, hi]) in heights.into_iter().enumerate() {
            let at = edge as f64 * 100.;
            let ends = shapes[i].tris.iter().flatten().filter(|p| (p[axis] - at).abs() < 1e-8).map(|p| p[2]);
            let (min, max) = ends.fold((f64::INFINITY, f64::NEG_INFINITY), |(a, b), z| (a.min(z), b.max(z)));
            assert!((min - lo).abs() < 1e-8 && (max - hi).abs() < 1e-8, "section {i}, edge {edge}, {min} to {max}");
        }
    }

    // Both circular contours have sub-millimetre chords. They must be
    // nested, and must still fail validation when their boundaries cross.
    let ring = dir.path().join("Ring.xml");
    for (shift, expected) in [(0., "partial"), (0.004, "unsupported")] {
        std::fs::write(
            &ring,
            format!(
                r#"<Symbol IsPlaceable="true"><Script_3D>
            prism_ 4,0.05, 0,0,979, 0.005,360,4079, {shift},0,979, 0.003,360,4079
        </Script_3D></Symbol>"#
            ),
        )
        .unwrap();
        let report = s.execute("library_scan", &json!({"paths":[ring]})).unwrap();
        assert_eq!(report["entries"][0]["status"], expected, "{report}");
    }
}

/// An imported script's object, and what it builds and draws at one width in metres.
struct Translated(Session, serde_json::Value);

#[allow(clippy::unwrap_used, clippy::panic)] // Test fixture creation must succeed.
impl Translated {
    fn new(script: &str, plan: &str) -> Self {
        Self::with("", script, plan)
    }

    /// Of a part that has other inputs beside its width.
    fn with(inputs: &str, script: &str, plan: &str) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let part = dir.path().join("Part.xml");
        let text = format!(
            r#"<Symbol IsPlaceable="true"><ParamSection><Parameters><Length Name="A"><Value>1</Value></Length>{inputs}</Parameters></ParamSection>
            <Script_3D><![CDATA[{script}]]></Script_3D><Script_2D><![CDATA[{plan}]]></Script_2D></Symbol>"#
        );
        std::fs::write(&part, text).unwrap();
        let mut s = Session::new();
        openarchistudio_archicad::attach(&mut s);
        let report = s
            .execute("library_import", &json!({"paths":[part],"allow_partial":true}))
            .unwrap_or_else(|why| panic!("{script}\n{plan}\n{why}"));
        assert!(!report.to_string().contains("stopped early"), "{script}\n{plan}\n{report}");
        assert!(report["totals"]["static"].is_null(), "{script}\n{plan}\n{report}");
        let report = s.execute("library_scan", &json!({"paths":[part]})).unwrap();
        assert!(!report.to_string().contains("stopped early"), "{script}\n{plan}\n{report}");
        Self(s, report)
    }

    fn values(&self, width: f64) -> std::collections::BTreeMap<String, openarchistudio_core::object::Val> {
        let sizes = std::collections::BTreeMap::from([("Width".to_owned(), json!(width * 1000.))]);
        self.0.model.objects["Part"].values("Standard", &sizes).unwrap()
    }

    /// The box round each solid, metres.
    fn boxes(&self, width: f64) -> Vec<[[f64; 2]; 3]> {
        let (f, values) = (&self.0.model.objects["Part"], self.values(width));
        let pieces = f.pieces(&values).unwrap();
        if let Some([lo, hi]) = f.conservative_bounds(&values) {
            assert!(pieces.iter().flat_map(|p| p.tris.iter().flatten()).all(|p| (0..3).all(|i| lo[i] <= p[i] && p[i] <= hi[i])));
        }
        let reach = |p: &openarchistudio_core::object::Piece, i: usize| {
            p.tris.iter().flatten().fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], q| [a.min(q[i] / 1000.), b.max(q[i] / 1000.)])
        };
        pieces.iter().map(|p| [reach(p, 0), reach(p, 1), reach(p, 2)]).collect()
    }

    /// The points of each plan line, metres. What they are drawn over is hidden, and has none.
    fn lines(&self, width: f64) -> Vec<Vec<[f64; 2]>> {
        let marks = self.0.model.objects["Part"].marks(&self.values(width)).unwrap();
        let line = |mark| match mark {
            openarchistudio_core::object::Mark::Line(p) => Some(p.iter().map(|p| [p.0 / 1000., p.1 / 1000.]).collect()),
            openarchistudio_core::object::Mark::Mask(_) => None,
            _ => panic!("expected a line"),
        };
        marks.into_iter().filter_map(line).collect()
    }
}

/// What each solid holds, cubic metres.
#[allow(clippy::unwrap_used)] // The test made the part itself.
fn volumes(part: &Translated, width: f64) -> Vec<f64> {
    let pieces = part.0.model.objects["Part"].pieces(&part.values(width)).unwrap();
    let six = |[a, b, c]: &[[f64; 3]; 3]| {
        a[0] * (b[1] * c[2] - b[2] * c[1]) - a[1] * (b[0] * c[2] - b[2] * c[0]) + a[2] * (b[0] * c[1] - b[1] * c[0])
    };
    pieces.iter().map(|p| p.tris.iter().map(six).sum::<f64>() / 6e9).collect()
}

fn holds(script: &str, cases: &[(f64, &[f64])]) -> Translated {
    let part = Translated::new(script, "line2 0,0,A,1");
    for (width, expected) in cases {
        let found = volumes(&part, *width);
        assert_eq!(found.len(), expected.len(), "{script} at {width}: {found:?}");
        assert!(found.iter().zip(*expected).all(|(a, b)| (a - b).abs() < 1e-6), "{script} at {width}: {found:?} is not {expected:?}");
    }
    part
}

#[test]
fn a_rounded_prism_holds_what_its_round_edge_leaves() {
    // The corners round too, and the hill, the height and the outline follow the input.
    let script = "hprism_ 1,2,3,4, 4, A/4, 0, A/10, 1, 0,0,79, A,0,79, A,2,79, 0,2,79\n\
        addz 5\nresol 8\ntube 2, 4, 63, 0,0,901, A/10,360,4001, 0,0,-1,0, 0,0,0,0, 0,0,A,0, 0,0,2*A,0";
    let part = Translated::new(script, "line2 0,0,A,1");
    for width in [1., 2.] {
        let [prism, tube] = volumes(&part, width)[..] else { panic!("two bodies") };
        let (hill, quarter) = (width / 10., std::f64::consts::FRAC_PI_4);
        let taken = 2. * (width + 2.) * hill * hill * (1. - quarter) - 4. * hill.powi(3) * (5. / 3. - 2. * quarter);
        assert!((prism - (width * 2. * width / 4. - taken)).abs() < 0.03 * taken, "{width}: {prism}, {taken} taken");
        let section = 4. * (2. * quarter / 2.).sin() * hill * hill;
        assert!((tube - section * width).abs() < 1e-6, "{width}: {tube}");
    }
    let ends = part.boxes(1.);
    close(&ends[..1], &[[[0., 1.], [0., 2.], [0., 0.25]]], script);
}

fn close(found: &[[[f64; 2]; 3]], expected: &[[[f64; 2]; 3]], script: &str) {
    assert_eq!(found.len(), expected.len(), "{script}: {found:?}");
    for (a, b) in found.iter().flatten().flatten().zip(expected.iter().flatten().flatten()) {
        // A round form reaches its radius within the sagitta of one chord.
        assert!((a - b).abs() < 0.003, "{script}: {found:?} is not {expected:?}");
    }
}

#[test]
fn scales_from_an_input_follow_their_local_axes() {
    let half = 0.5;
    let (c, s) = (30_f64.to_radians().cos(), 30_f64.to_radians().sin());
    for (script, width, expected) in [
        ("addx 1\nmulx A\nblock 1,2,3\ndel 2\nblock 1,1,1", 1.5, vec![[[1., 2.5], [0., 2.], [0., 3.]], [[0., 1.]; 3]]),
        ("addx 1\nmulx A\nblock 1,2,3", -2., vec![[[-1., 1.], [0., 2.], [0., 3.]]]),
        ("muly A\ncylind 1,0.2", 2., vec![[[-0.2, 0.2], [-0.4, 0.4], [0., 1.]]]),
        ("mulx A\nrotz 90\nblock 1,2,3", 2., vec![[[-4., 0.], [0., 1.], [0., 3.]]]),
        ("rotz 90\nmulx A\nblock 1,2,3", 2., vec![[[-2., 0.], [0., 2.], [0., 3.]]]),
        ("mul A,2,A*2\nblock 1,1,1", 3., vec![[[0., 3.], [0., 2.], [0., 6.]]]),
        // The turn follows an uneven scale: the turned block is stretched.
        ("mulx 2\nroty A*30\nblock 1,2,3", 1., vec![[[0., 2. * (c + 3. * s)], [0., 2.], [-s, 3. * c]]]),
        ("mulx A\nroty 30\nblock 1,2,3", 2., vec![[[0., 2. * (c + 3. * s)], [0., 2.], [-s, 3. * c]]]),
        // A static turn in an uneven scale is a sheared basis.
        (
            "mul 1,2,1\nrotz 30\ncylind 1,0.1\nblock A,1,1",
            1.,
            vec![[[-0.1, 0.1], [-0.2, 0.2], [0., 1.]], [[-s, c], [0., 2. * (s + c)], [0., 1.]]],
        ),
        ("xform 1,0,0.5,0, 0,1,0,0, 0,0,1,0\nmulz A\nblock 1,1,2", 2., vec![[[0., 3.], [0., 1.], [0., 4.]]]),
        ("add 1,2,3\nmulz A\nsphere 0.5", 2., vec![[[half, 1.5], [1.5, 2.5], [2., 4.]]]),
        ("sphere A", half, vec![[[-half, half]; 3]]),
        ("addz 1\nmulx 2\nrotx 90\ncone 2,0.5,A,90,90", 0.25, vec![[[-1., 1.], [-2., 0.], [half, 1.5]]]),
        (
            "cone 2,0,A,90,90\ncone A,0.5,0.5,90,90",
            0.25,
            vec![[[-0.25, 0.25], [-0.25, 0.25], [0., 2.]], [[-half, half], [-half, half], [0., 0.25]]],
        ),
        (
            "group \"arm\"\naddx 1\nroty A*90\ncylind 1,0.1\nsphere 0.2\nendgroup\naddy 5\nrotz 90\nmulx 3\nplacegroup \"arm\"",
            1.,
            vec![[[-0.1, 0.1], [8., 11.], [-0.1, 0.1]], [[-0.2, 0.2], [7.4, 8.6], [-0.2, 0.2]]],
        ),
    ] {
        close(&Translated::new(script, "").boxes(width), &expected, script);
    }
}

#[test]
fn arms_of_a_condition_may_end_the_script_or_keep_their_own_axes() {
    let unit = [[0., 1.]; 3];
    let at = |x: f64| [[x, x + 1.], [0., 1.], [0., 1.]];
    for (script, small, large) in [
        // Nothing restores the frame an arm leaves behind.
        ("if A > 1 then\naddx 5\nroty 90\nendif\nblock 1,1,1", vec![unit], vec![[[5., 6.], [0., 1.], [-1., 0.]]]),
        ("if A > 1 then\naddx 5\naddx 1\nelse\naddx 2\nendif\nblock 1,1,1\ndel 1\nblock 1,1,1", vec![at(2.), unit], vec![at(6.), at(5.)]),
        ("if A > 1 then\naddx 5\naddx 1\nelse\naddx 2\nendif\nblock 1,1,1\ndel top\nblock 1,1,1", vec![at(2.), unit], vec![at(6.), unit]),
        ("if A > 1 then\naddx 5\nblock 1,1,1\nend\nelse\naddx 2\nendif\nblock 1,1,1", vec![at(2.)], vec![at(5.)]),
        // The end of a nested arm ends the whole script for those inputs only.
        ("if A > 0 then\nx = 3\nif A > 1 then\nend\nendif\naddx x\nblock 1,1,1\ndel 1\nendif\nblock 1,1,1", vec![at(3.), unit], vec![]),
        ("for i = 1 to 3\nif A * 2 < i then end\naddx i\nblock 1,1,1\ndel 1\nnext i", vec![at(1.), at(2.)], vec![at(1.), at(2.), at(3.)]),
        (
            "gosub 10\nblock 1,1,1\nend\n10:\nif A > 1 then goto 20\naddx 2\nblock 1,1,1\ndel 1\nreturn\n20:\naddx 5\nblock 1,1,1",
            vec![at(2.), unit],
            vec![at(5.)],
        ),
    ] {
        let part = Translated::new(script, "");
        close(&part.boxes(1.), &small, script);
        close(&part.boxes(1.5), &large, script);
    }
}

#[test]
fn some_inputs_may_leave_a_subroutine_early() {
    let cube = |x: f64, size: f64| [[x, x + size], [0., size], [0., size]];
    for (script, small, large) in [
        // What the inputs that returned set, and what the others went on to do.
        (
            "h = 1\ngosub 1\nblock h,h,h\nend\n1:\nif A > 1.2 then\nh = 2\nreturn\nendif\nblock 5,5,5\nreturn",
            vec![cube(0., 5.), cube(0., 1.)],
            vec![cube(0., 2.)],
        ),
        (
            "gosub 1\nend\n1:\nfor i=1 to 3\nif A < i then return\nblock i,i,i\nnext i\nreturn",
            vec![cube(0., 1.)],
            vec![cube(0., 1.), cube(0., 2.)],
        ),
        ("gosub 1\nblock 1,1,1\nend\n1:\nif A > 1.2 then end\nblock 2,2,2\nreturn", vec![cube(0., 2.), cube(0., 1.)], vec![]),
        // The axes each way out leaves behind.
        ("gosub 1\nblock 1,1,1\nend\n1:\nif A > 1.2 then\naddx 3\nreturn\nendif\naddx 5\nreturn", vec![cube(5., 1.)], vec![cube(3., 1.)]),
    ] {
        let part = Translated::new(script, "");
        close(&part.boxes(1.), &small, script);
        close(&part.boxes(2.5), &large, script);
    }
}

#[test]
fn only_the_inputs_that_choose_the_structure_are_held() {
    let inputs = r#"<Integer Name="n"><Value>3</Value></Integer><Length Name="h"><Value>0.5</Value></Length>"#;
    for script in ["for i=1 to n\nblock A,1,h\naddx 2*A\nnext i", "gosub n\nend\n3:\nfor i=1 to 3\nblock A,1,h\naddx 2*A\nnext i\nreturn"] {
        let part = Translated::with(inputs, script, "line2 0,0,A,h");
        let boxes: Vec<_> = (0..3).map(|i| [[4. * i as f64, 4. * i as f64 + 2.], [0., 1.], [0., 0.5]]).collect();
        close(&part.boxes(2.), &boxes, script);
        let object = &part.0.model.objects["Part"];
        let names: Vec<_> = object.parameters.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Width", "Input_h"], "{script}");
        let selection = &part.1["entries"][0]["features"]["parameters"]["selection"];
        assert_eq!(selection["held"], 1, "{script}");
        assert_eq!(selection["requested"], 1, "{script}");
        assert_eq!(selection["requests"][0]["inputs"], serde_json::json!(["Input_n"]), "{script}");
    }
}

#[test]
fn a_name_nothing_sets_reads_as_zero_but_an_unread_parameter_stops_the_script() {
    let part = Translated::new("if A > eps then block A,1,1+eps", "");
    close(&part.boxes(2.), &[[[0., 2.], [0., 1.], [0., 1.]]], "eps");
    assert!(part.1.to_string().contains("variables nothing sets, read as zero: eps"), "{}", part.1);
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("Part.xml");
    let text = r#"<Symbol IsPlaceable="true"><ParamSection><Parameters><Length Name="A"><Value>1</Value></Length>
        <Dictionary Name="q"/></Parameters></ParamSection><Script_3D><![CDATA[block A,1,q]]></Script_3D></Symbol>"#;
    std::fs::write(&source, text).unwrap();
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let report = s.execute("library_scan", &json!({"paths":[source]})).unwrap();
    assert!(report.to_string().contains("unknown variable q"), "{report}");
    assert_eq!(report["totals"], json!({"unsupported":1}), "{report}");
}

#[test]
fn polygons_keep_arcs_that_follow_an_input() {
    let part = Translated::new("prism_ 4, 1, A,0,15, 0,0,915, 0,90,4015, 0,0,-1", "poly2_b 4, 7, 1, 1, A,0,1, 0,0,901, 0,90,4001, 0,0,-1");
    for width in [1., 2.5] {
        close(&part.boxes(width), &[[[0., width], [0., width], [0., 1.]]], "sector");
        let lines = part.lines(width);
        let [ring] = lines.as_slice() else { panic!("{lines:?}") };
        let [arc @ .., centre, last] = ring.as_slice() else { panic!("{ring:?}") };
        assert!(arc.len() > 15 && arc.iter().all(|p| (p[0].hypot(p[1]) - width).abs() < 1e-6), "{ring:?}");
        assert!(arc[arc.len() - 1][0].abs() < 1e-6 && *centre == [0., 0.] && *last == ring[0], "{ring:?}");
    }
    // The fields before the points only say how the area is filled.
    for (version, fill) in [("", ""), ("{2}", "0,0,45, "), ("{3}", "0,0,1,0,0,1, "), ("{4}", "0,0,1,0,0,1,0, ")] {
        let plan = format!("poly2_b{version} 4, 7, 1, 1, {fill}0,0,1, A,0,1, A,1,1, 0,1,1");
        let part = Translated::new("block A,1,1", &plan);
        assert_eq!(part.lines(2.), [[[0., 0.], [2., 0.], [2., 1.], [0., 1.], [0., 0.]]], "{plan}");
    }
    let part = Translated::new("block A,1,1", "poly2_b{5} 4, 7, 0, 0, 1, 1, 0,0,1,0,0,1,0, 0,0,1, A,0,1, A,1,1, 0,1,1");
    assert_eq!(part.lines(2.)[0].len(), 5);
}

#[test]
fn an_arc_of_a_plan_outline_follows_the_inputs() {
    // Each outline with sizes a formula gives, and with the numbers it comes to.
    for (arc, known) in [
        ("0, a, 1001", "0, 2, 1001"),
        ("a / 4, 45 * a, 2001", "0.5, 90, 2001"),
        ("a, a / 2, 900,\n0, a, 3001", "2, 1, 900,\n0, 2, 3001"),
        ("a / 2, 0, 900,\n0, 90 * a, 4001", "1, 0, 900,\n0, 180, 4001"),
    ] {
        let rows = arc.matches(',').count() / 2 + 3;
        let outline = |x: &str, arc: &str| {
            let part = Translated::new("block a,1,1", &format!("poly2_ {rows}, 5, 0, 0, 1, {x}, 0, 1, {arc}, -1, 0, 1"));
            part.lines(2.).concat()
        };
        let (own, other) = (outline("a", arc), outline("2", known));
        assert!(own.len() > 24, "{arc}: {}", own.len());
        // Every corner of one lies on the other.
        for [x, y] in own {
            let off = |side: &[[f64; 2]]| {
                let ([ax, ay], [bx, by]) = (side[0], side[1]);
                let (dx, dy) = (bx - ax, by - ay);
                let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-12)).clamp(0., 1.);
                (x - ax - t * dx).hypot(y - ay - t * dy)
            };
            let off = other.windows(2).map(off).fold(f64::INFINITY, f64::min);
            assert!(off < 0.003, "{arc}: {x} {y} is {off} m off");
        }
    }
}

#[test]
fn a_body_of_faces_follows_the_inputs_as_the_numbers_they_come_to() {
    let edges = "edge 1,2,-1,-1\nedge 2,3,-1,-1\nedge 3,1,-1,-1\nedge 1,4,-1,-1\nedge 2,4,-1,-1\nedge 3,4,-1,-1";
    let sides = "pgon 3,0,0,-3,-2,-1\npgon 3,0,0,1,5,-4\npgon 3,0,0,2,6,-5\npgon 3,0,0,3,4,-6\nbody -1";
    let faces = format!("vert 0,0,0\nvert X,0,0\nvert 0,X,0\nvert 0,0,X\n{edges}\n{sides}");
    // Each body with sizes a formula gives, and with a number in their place.
    for script in [
        "pyramid 4, X, 15, 0,0,15, X,0,15, X,X,15, 0,X,15",
        "resol 12\nrevolve 4, X * 45, 15, 0,X,0, 1,X,0, 2,X / 2,0, 3,X,0",
        "resol 12\nrevolve 3, 360, 3, 0,X,0, 1,X,0, 2,X / 2,0",
        // A path that turns, one that comes back on itself and one that leaves straight down.
        "sweep 4, 3, 0, 1, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, 0,0,0, 0,0,X, X,0,2 * X",
        "sweep 4, 3, 10, 0.5, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, 0,0,0, 0,X,X, X,X,2 * X",
        "sweep 4, 2, 0, 1, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, 0,0,0, 0,0,-X",
        "tube 4, 5, 63, 0,0,0, 0.1,0,0, 0.1,0.1,0, 0,0.1,0, -1,0,0,0, 0,0,0,0, X,0,0,0, X,X,X,0, X,X,2 * X,0",
        "coons 3, 3, 0, 0,0,0, X / 2,0,X, X,0,0, 0,X,0, X / 2,X,1, X,X,1, 0,0,0, 0,X / 2,1, 0,X,0, X,0,0, X,X / 2,0, X,X,1",
        "ruled 4, 63, 0,0,0, X,0,0, X,1,0, 0,1,0, 0,0,X, X,0,1, X,1,X, 0,1,2",
        &faces,
    ] {
        let own = Translated::new(&script.replace('X', "A"), "line2 0,0,A,1");
        for width in [2., 0.75, 3.] {
            let known = Translated::new(&script.replace('X', &width.to_string()), "line2 0,0,A,1");
            let (found, expected) = (own.boxes(width), known.boxes(width));
            assert_eq!(found.len(), 1, "{script}");
            let apart = found.iter().flatten().flatten().zip(expected.iter().flatten().flatten()).map(|(a, b)| (a - b).abs());
            assert!(apart.fold(0., f64::max) < 1e-5, "{script} at {width}: {found:?} is not {expected:?}");
            let (found, expected) = (volumes(&own, width)[0], volumes(&known, width)[0]);
            assert!((found - expected).abs() < 1e-5 * expected.abs().max(1.), "{script} at {width}: {found} is not {expected}");
        }
    }
}

#[test]
fn a_plan_turned_or_scaled_by_an_input_keeps_its_shape() {
    let near = |found: Vec<Vec<[f64; 2]>>, expected: Vec<Vec<[f64; 2]>>, plan: &str| {
        assert_eq!(found.len(), expected.len(), "{plan}: {found:?}");
        for (a, b) in found.iter().zip(&expected) {
            assert!(
                a.len() == b.len() && a.iter().flatten().zip(b.iter().flatten()).all(|(x, y)| (x - y).abs() < 1e-9),
                "{plan}: {found:?}"
            );
        }
    };
    let square = |x: f64| vec![[x, 0.], [x + 1., 0.], [x + 1., 1.], [x, 1.], [x, 0.]];
    let line = |plan: &str, width: f64| Translated::new("block 1,1,1", plan).lines(width);
    let plan = "rot2 A*90\nline2 0,0,1,0\nadd2 1,0\nline2 0,0,0,1\ndel 2\nline2 0,0,1,0";
    near(line(plan, 1.), vec![vec![[0., 0.], [0., 1.]], vec![[0., 1.], [-1., 1.]], vec![[0., 0.], [1., 0.]]], plan);
    let plan = "add2 1,0\nmul2 A,A*2\nrot2 90\nline2 0,0,1,2";
    near(line(plan, 2.), vec![vec![[1., 0.], [-3., 4.]]], plan);
    let plan = "if A > 1 then\nadd2 5,0\nmul2 -1,1\nelse\nadd2 2,0\nendif\nrect2 0,0,1,1\nend";
    near(line(plan, 1.), vec![square(2.)], plan);
    near(line(plan, 2.), vec![square(0.).iter().map(|p| [5. - p[0], p[1]]).collect()], plan);

    // An arc's ends and middle, in its own order or reversed by a mirror.
    for (plan, width, ends) in [
        ("rot2 A*90\narc2 1,0,0.5,0,90", 1., [[0., 1.5], [-0.5, 1.]]),
        ("mul2 A,A\narc2 1,0,0.5,0,90", 2., [[3., 0.], [2., 1.]]),
        ("mul2 A,A\narc2 1,0,0.5,0,90", -2., [[-3., 0.], [-2., -1.]]),
        ("rot2 A*90\nmul2 -1,1\narc2 1,0,0.5,0,90", 1., [[-0.5, -1.], [0., -1.5]]),
        ("mul2 A,1\narc2 1,0,0.5,0,90", 2., [[3., 0.], [2., 0.5]]),
        ("mul2 2,1\nrot2 A*90\narc2 1,0,0.5,0,A*90", 1., [[0., 1.5], [-1., 1.]]),
    ] {
        let found = line(plan, width);
        let [one] = found.as_slice() else { panic!("{plan}: {found:?}") };
        near(vec![vec![one[0], one[one.len() - 1]]], vec![ends.to_vec()], plan);
    }
    let ellipse = line("mul2 A,1\ncircle2 0,0,0.5", 3.);
    assert!(ellipse[0].iter().all(|[x, y]| ((x / 1.5).hypot(y / 0.5) - 1.).abs() < 1e-9) && ellipse[0].len() > 48);
}

#[test]
fn a_plan_script_says_when_its_plan_is_the_model_from_above() {
    for (plan, small, large) in [
        ("line2 0,0,1,1", Some(false), Some(false)),
        ("line2 0,0,1,1\nproject2 3, 270, 2", Some(true), Some(true)),
        (
            "if A > 1 then\nproject2{2} 3, 270, 3, 1\nproject2{3} 3, 270, 2 + 32, 2 + 8, 1, 0, 0, 90\nelse\nline2 0,0,1,1\nendif",
            Some(false),
            Some(true),
        ),
        ("if A > 1 then\nproject2 3, 270, 2\nendif\nif A < 0.5 then\nproject2 3, 270, 2\nendif\nline2 0,0,1,1", Some(false), Some(true)),
        // A side view, or a plan that turns the model, isn't its forms from above.
        ("line2 0,0,1,1\nproject2 4, 270, 2", None, None),
        ("line2 0,0,1,1\nrot2 90\nproject2 3, 270, 2", None, None),
    ] {
        let part = Translated::new("block A,1,1", plan);
        let drawn = |width: f64| part.0.model.objects["Part"].draws_forms_in_plan(&part.values(width));
        assert_eq!((drawn(1.), drawn(1.5)), (small, large), "{plan}");
    }
}

#[test]
fn an_object_shares_results_between_its_formulas() {
    let mut s = Session::new();
    let object = |locals: serde_json::Value| {
        json!({"name":"Post","category":"generic","types":{"A":{}},
            "parameters":[{"name":"Width","instance":true,"value":400}, {"name":"Gap","instance":true,"value":0}],
            "locals":locals,
            "forms":[{"profile":[[0,0],["Half",0],["Half","Half"],[0,"Half"]],"to":"Rise"},
                {"profile":[[0,0],["Share",0],["Share",10],[0,10]],"to":10,"visible":"Gap > 0"}]})
    };
    let all =
        json!([{"name":"Half","formula":"Width / 2"}, {"name":"Rise","formula":"Half * 3"}, {"name":"Share","formula":"Width / Gap"}]);
    s.execute("object", &object(all.clone())).unwrap();
    let boxes = |s: &Session, sizes: serde_json::Value| -> Result<Vec<[f64; 2]>, String> {
        let f = &s.model.objects["Post"];
        let pieces = f.pieces(&f.values("A", &serde_json::from_value(sizes).unwrap())?)?;
        let far = |p: &openarchistudio_core::object::Piece, i: usize| p.tris.iter().flatten().fold(0_f64, |b, q| b.max(q[i]));
        Ok(pieces.iter().map(|p| [far(p, 0), far(p, 2)]).collect())
    };
    // A result no number comes out of matters only to what reads it.
    assert_eq!(boxes(&s, json!({})), Ok(vec![[200., 600.]]));
    assert_eq!(boxes(&s, json!({"Width":1000,"Gap":4})), Ok(vec![[500., 1500.], [250., 10.]]));
    // It isn't an input, and the file holds it.
    let id = s.execute("component", &json!({"object":"Post","at":[0,0]})).unwrap()["id"].as_u64().unwrap();
    assert!(s.execute("object_edit", &json!({"id":id,"values":{"Half":5}})).is_err());
    let (read, left_out) = Model::read(&s.model.to_json().unwrap()).unwrap();
    assert!(left_out.is_empty(), "{left_out:?}");
    assert_eq!(serde_json::to_value(&read.objects["Post"].locals).unwrap(), all);
    // An edit that says nothing of them keeps them, and a parameter's new name reaches them.
    s.execute("object", &json!({"name":"Post","options":{"plan_forms":"Half > 1"}})).unwrap();
    assert_eq!(s.model.objects["Post"].locals.len(), 3);
    let mut renamed = s.model.objects["Post"].clone();
    renamed.rename_parameter("Width", "Breadth");
    assert_eq!(serde_json::to_value(&renamed.locals[0].formula).unwrap(), "Breadth / 2");
    let limit = openarchistudio_core::object::MAX_LOCALS;
    let mut at_limit = all.as_array().unwrap().clone();
    at_limit.extend((3..limit).map(|i| json!({"name":format!("L{i}"),"formula":1})));
    s.execute("object", &object(json!(&at_limit))).unwrap();
    assert_eq!(s.model.objects["Post"].locals.len(), limit);
    at_limit.push(json!({"name":"OneMore","formula":1}));
    for (bad, why) in [
        (json!([{"name":"Half","formula":"Rise / 3"}, {"name":"Rise","formula":"Width"}]), "put `Rise` first"),
        (json!([{"name":"Half","formula":"Half"}, {"name":"Rise","formula":1}]), "put `Half` first"),
        (json!([{"name":"Half","formula":1}, {"name":"Width","formula":1}]), "named twice"),
        (json!([{"name":"Half","formula":1}, {"name":"Half","formula":2}]), "named twice"),
        (json!([{"name":"2 x","formula":1}]), "starts with a letter"),
        (json!([{"name":"Half","formula":"Depth"}]), "Depth"),
        (json!([{"name":"Half","formula":1, "value":3}]), "locals"),
        (json!(at_limit), "locals"),
    ] {
        let error = s.execute("object", &object(bad)).unwrap_err();
        assert!(error.contains(why), "{error}");
    }
}

#[test]
fn a_translated_part_takes_its_surfaces_from_its_inputs() {
    let inputs = r#"<Boolean Name="flag"><Value>1</Value></Boolean><Material Name="wood"><Value>12</Value></Material>
        <Material Name="metal"><Value>45</Value></Material><Material Name="spare"><Value>3</Value></Material>"#;
    let script = "dim m[2]\nm[1] = wood\nm[2] = metal\nmaterial wood\nblock A,1,1\naddz 1\nif flag then material metal\nblock A,1,1\n\
        addz 1\nmaterial m[1 + (A > 2)]\nblock A,1,1";
    let mut part = Translated::with(inputs, script, "line2 0,0,A,1");
    let object = &part.0.model.objects["Part"];
    let given: Vec<_> = object.parameters.iter().filter(|p| p.kind == Kind::Material).map(|p| p.name.clone()).collect();
    assert_eq!(given, ["Input_metal", "Input_wood"], "only what a body is made of");
    // A part from a library has no project's surfaces yet, so it is in the colour of its category.
    let made_of = |part: &Translated, sizes: serde_json::Value| -> Vec<String> {
        let f = &part.0.model.objects["Part"];
        let values = f.values("Standard", &serde_json::from_value(sizes).unwrap()).unwrap();
        f.pieces(&values).unwrap().into_iter().map(|p| p.material).collect()
    };
    assert_eq!(made_of(&part, json!({"Width":1000})), [""; 3]);
    let types = json!({"Standard":{"Input_wood":"Brick","Input_metal":"Concrete"}});
    part.0.execute("object", &json!({"name":"Part","variants":types})).unwrap();
    let given = |name: &str| part.0.model.objects["Part"].types["Standard"][name].as_str().unwrap().to_owned();
    let (wood, metal) = (given("Input_wood"), given("Input_metal"));
    let flag = |on: bool, width: i32| json!({"Width":width,"Input_flag":on});
    assert_eq!(made_of(&part, flag(true, 1000)), [&*wood, &*metal, &*wood]);
    assert_eq!(made_of(&part, flag(false, 3000)), [&*wood, &*wood, &*metal]);
}

#[test]
fn a_long_script_shares_its_results_instead_of_outgrowing_a_formula() {
    // Each step reads the one before it twice, so written out it doubles.
    let script = "x = A\nfor i = 1 to 24\nif x > i then x = (x + 1) / 2 + x / 8 else x = x + 0.5\nnext i\nblock x,1,1";
    let part = Translated::new(script, "line2 0,0,A,1");
    for width in [0.25, 1., 7.5, 40.] {
        let mut x: f64 = width;
        for i in 1..=24 {
            x = if x > f64::from(i) { (x + 1.) / 2. + x / 8. } else { x + 0.5 };
        }
        close(&part.boxes(width), &[[[0., x], [0., 1.], [0., 1.]]], script);
    }
    let object = &part.0.model.objects["Part"];
    assert!(!object.locals.is_empty() && object.parameters.len() == 1);
    // What no geometry reads isn't kept.
    let part = Translated::new("x = A\nfor i = 1 to 24\nif x > i then x = (x + 1) / 2 + x / 8 else x = x + 0.5\nnext i\nblock A,1,1", "");
    assert!(part.0.model.objects["Part"].locals.is_empty());
}

#[test]
fn what_no_formula_can_join_is_drawn_for_each_answer() {
    let unit = [[0., 1.]; 3];
    let small = |x: f64| [[x, x + 1.], [0., 1.], [0., 1.]];
    for (script, below, above) in [
        // The number of points a test leaves in the buffer.
        (
            "if A > 1 then\nput 0,0, 2,0, 2,1, 0,1\nelse\nput 0,0, 1,0, 0,1\nendif\nprism nsp/2, 1, get(nsp)\naddx 3\nblock 1,1,1",
            vec![unit, small(3.)],
            vec![[[0., 2.], [0., 1.], [0., 1.]], small(3.)],
        ),
        // Two tests, one within the other's answer.
        (
            "n = 1\nif A > 1 then\nm = 'steel'\nif A > 2 then n = 2\nelse\nm = 'wood'\nendif\nif m = 'steel' then block n,1,1 else addx 5\nblock 1,1,1",
            vec![small(5.)],
            vec![unit, unit],
        ),
    ] {
        let part = Translated::new(script, "line2 0,0,A,1");
        close(&part.boxes(1.), &below, script);
        close(&part.boxes(1.5), &above, script);
    }
    // What both answers draw stays one form, and the plan has its own answers.
    let part = Translated::new(
        "block 1,1,1\nif A > 1 then\nput 1\nelse\nput 1, 1\nendif\nblock 1,1,nsp\naddx 4\nblock 1,1,1",
        "if A > 2 then\nput 0,1\nendif\nif nsp > 0 then line2 0,0,1,1\nline2 0,0,2,2",
    );
    let object = &part.0.model.objects["Part"];
    assert!(object.forms.iter().all(|f| f.visible.is_none()), "how many numbers wait is a formula");
    assert_eq!(object.forms.len(), 3);
    close(&part.boxes(1.), &[unit, [[0., 1.], [0., 1.], [0., 2.]], small(4.)], "shared");
    close(&part.boxes(1.5), &[unit, unit, small(4.)], "shared");
    assert_eq!([part.lines(1.).len(), part.lines(3.).len()], [1, 2]);
}

#[test]
fn a_cutting_plane_follows_the_inputs_and_takes_what_stands_in_it() {
    let slope = |a: f64| a.to_radians().tan();
    // Above its own XY, the solids before and after it left whole.
    let part = holds(
        "block 1,1,4\naddz A\ncutplane\ndel 1\nblock 1,1,2\nif A > 1 then cylind 0.5,0.1\ncutend\naddx 3\nblock 1,1,4",
        &[(1., &[4., 1., 4.]), (0.5, &[4., 0.5, 4.]), (9., &[4., 2., 0.5 * 0.031_256_672, 4.])],
    );
    close(&part.boxes(1.)[1..2], &[[[0., 1.]; 3]], "cut");
    // About X, by a fixed angle or the input's, each side by the way its Z points.
    holds("addz 1\ncutplane 45\ndel 1\nblock 1,1,3", &[(1., &[1.5])]);
    holds("addz 1\ncutplane A\ndel 1\nblock 1,1,3", &[(45., &[1.5]), (30., &[1. + slope(30.) / 2.]), (-30., &[1. - slope(30.) / 2.])]);
    holds("addz A\ncutplane 180\ndel 1\nblock 1,1,3\ncutend", &[(1., &[2.]), (2.5, &[0.5])]);
    holds("addz A\nmulz -1\ncutplane\ndel 2\nblock 1,1,3\ncutend", &[(1., &[2.]), (2.5, &[0.5])]);
    holds("roty A\naddz 1\ncutplane{2} 0, 3\ndel 2\nblock 1,1,4\ncutend", &[(0., &[1.])]);
    // By where it meets the axes, and to either side.
    holds("cutplane 2,2\nblock 2,2,A\ncutend", &[(1., &[2.]), (3., &[6.])]);
    holds("cutplane 0,0.5\nblock 2,2,A\ncutend\ncutplane 0.5,0\nblock 2,2,A\ncutend", &[(1., &[1., 1.])]);
    holds("cutplane 0,0\nblock 1,1,2\ncutend\naddz -1\nblock 1,1,A\ncutplane 1,1,0,1\naddz -1\nblock 1,1,A", &[(3., &[3., 2.])]);
    holds("cutplane 1,1,1\nblock A,1,1\ncutend\ncutplane 1,1,1,1\nblock A,1,1\ncutend", &[(1., &[1. / 6., 5. / 6.])]);
    holds("cutplane 1,1,1,1,3\nblock A,1,1\ncutend\ncutplane{3} 1,1,1,1,3\nblock A,1,1\ncutend", &[(1., &[1. / 6., 5. / 6.])]);
    // In axes the input turns and stretches, across a solid it turns as well.
    holds("rotz A\nmulx 2\naddx 0.5\nroty 90\ncutplane\ndel 2\nblock 1,1,1", &[(0., &[1.]), (35., &[1.])]);
    // One inside the other, one from a macro's own end, one with no end.
    holds(
        "addz A\ncutplane\ndel 1\nblock 1,1,3\naddx 0.5\nroty 90\ncutplane\ndel 2\nblock 1,1,3\ncutend\nblock 2,1,3\ncutend\nblock 1,1,1",
        &[(1., &[1., 0.5, 2., 1.]), (2., &[2., 1., 4., 1.])],
    );
    holds("cutend\naddz 1\ncutplane\ndel 1\nblock 1,1,A\nif A > 2 then end\nblock 2,1,A", &[(2., &[1., 2.]), (3., &[1.])]);
}

#[test]
fn a_cut_opened_for_some_inputs_takes_for_those_alone() {
    // Each arm has its own, both ended together.
    holds(
        "block 1,1,3\nif A > 1 then\nblock 1,1,3\naddz 1\ncutplane\ndel 1\nelse\nblock 2,1,3\naddz 2\ncutplane\ndel 1\nendif\nblock 1,1,3\ncutend\nblock 1,1,3",
        &[(1., &[3., 6., 2., 3.]), (2., &[3., 3., 1., 3.])],
    );
    // One arm alone has a cut, opened and ended under the same condition.
    holds("addz 1\nif A > 1 then cutplane\ndel 1\nblock 1,1,3\nif A > 1 then cutend\nblock 1,1,2", &[(1., &[3., 2.]), (2., &[1., 2.])]);
    // In coordinates that differ by input.
    holds("addz 1\nif A > 1 then\nrotx 45\nelse\nrotx 180\nendif\ncutplane\ndel 2\nblock 1,1,3\ncutend", &[(1., &[2.]), (2., &[1.5])]);
    // An arm that ends the script ends its cuts, and leaves the others theirs.
    holds(
        "addz 1\ncutplane\ndel 1\nblock 1,1,3\nif A > 1 then\nblock 2,1,3\nend\nendif\nblock 3,1,3\ncutend\nblock 1,1,3",
        &[(1., &[1., 3., 3.]), (2., &[1., 2.])],
    );
    // A subroutine that returns early within a cut.
    holds(
        "addz 1\ncutplane\ndel 1\ngosub 1\ncutend\nblock 1,1,3\nend\n1:\nblock 1,1,3\nif A > 1 then return\nblock 2,1,3\nreturn",
        &[(1., &[1., 2., 3.]), (2., &[1., 3.])],
    );
}

#[test]
fn a_cutting_shape_is_a_void_of_its_own_extent() {
    let square = "0.25,0.25,15, 0.75,0.25,15, 0.75,0.75,15, 0.25,0.75,15";
    holds("addx A\ncutpoly 4, 0,0, 1,0, 1,1, 0,1\ndel 1\nblock 2,1,2", &[(0., &[2.]), (0.5, &[2.]), (1.5, &[3.]), (5., &[4.])]);
    holds("cutpoly 3, 0,0, 2,0, 0,2, 1,0,1\naddz -5\nblock 1,1,A", &[(1., &[1.])]);
    // Half a cylinder of the 36 sides a circle has unless the script says.
    holds("rotx 90\ncutpolya 2,1,0, 0,0,901, 0.5,360,4001\ndel 1\naddy -2\nblock 1,4,A", &[(1., &[4. - 4.5 * 0.173_648_178])]);
    for (status, d, left) in [(3, "0.5", [0.875, 1.875]), (19, "0.5", [0.875, 1.875]), (27, "0.5", [0.75, 1.5]), (3, "A/2", [0.875, 1.75])]
    {
        holds(&format!("cutform 4,1,{status}, 0,0,1,{d}, {square}\nblock 1,1,A\ncutend"), &[(1., &[left[0]]), (2., &[left[1]])]);
    }
    // Down from 0.5 along a leaning direction, its length told along it.
    holds(&format!("addz 1\ncutform 4,1,3, 0,0,-2,A, {square}\ndel 1\nblock 1,1,1\ncutend"), &[(0.5, &[0.875]), (3., &[0.75])]);
    holds(&format!("cutform 4,1,3, 0.6,0,0.8,0.5, {square}\nblock 2,1,A\ncutend"), &[(1., &[1.9])]);
}

#[test]
fn a_group_is_placed_whole_or_less_another() {
    let make = "group \"box\"\nblock 1,1,A\nendgroup\ngroup \"hole\"\nadd 0.25,0.25,-1\nblock 0.5,0.5,9\ndel 1\nendgroup\n";
    holds(
        &format!(
            "block 1,1,1\n{make}addx 3\nplacegroup subgroup(\"box\", \"hole\")\nkillgroup \"hole\"\nrotx A*20\nplacegroup \"box\"\ndel 2\nblock 1,1,1"
        ),
        &[(1., &[1., 0.75, 1., 1.]), (2., &[1., 1.5, 2., 1.])],
    );
    // A result named by a variable, placed in turned and mirrored axes, and cut again.
    holds(
        &format!(
            "{make}x = subgroup(\"box\", \"hole\")\ny = addgroup{{2}}(x, \"box\", 0, 0, 0)\nkillgroup \"box\"\nplacegroup y\nmulz -1\nroty 90\naddx -5\nplacegroup x\ndel 3\naddz 0.5\ncutplane\ndel 1\nplacegroup y\ncutend"
        ),
        &[(1., &[0.75, 1., 0.75, 0.375, 0.5]), (2., &[1.5, 2., 1.5, 0.375, 0.5])],
    );
    // A cut within a group ends with it, and one round its definition isn't its own.
    holds(
        "addz 1\ncutplane\ngroup \"post\"\nblock 1,1,A\naddx 0.5\nroty 90\ncutplane\ndel 2\nblock 1,1,A\nendgroup\ncutend\ndel 1\nplacegroup \"post\"\naddy 2\nplacegroup \"post\"",
        &[(2., &[2., 1., 2., 1.])],
    );
    // Arms may each make the group, and end it for their inputs alone.
    holds(
        "if A > 1 then\ngroup \"leg\"\nblock 1,1,A\nendgroup\nelse\ngroup \"leg\"\nblock 2,1,A\nendgroup\nendif\nplacegroup \"leg\"\nif A > 2 then killgroup \"leg\"\naddx 4\nplacegroup \"leg\"",
        &[(1., &[2., 2.]), (2., &[2., 2.]), (3., &[3.])],
    );
}

#[test]
fn a_cylinder_may_lean_at_its_ends() {
    let (r, h) = (0.2_f64, 1.);
    // The bore of a 32-sided or finer circle's prism is all a leaning end changes.
    let round = |part: &Translated, width: f64| volumes(part, width)[0];
    let upright = Translated::new("cylind A,0.2", "");
    let part = Translated::new("cone 1,0.2,0.2,A,A\naddx 5\ncone A/45,0.2,0.2,60,120\naddx 5\nblock 1,1,1", "");
    for angle in [30., 60., 90., 135.] {
        assert!((round(&part, angle) - round(&upright, h)).abs() < 1e-4, "{angle}");
        let [_, _, z] = part.boxes(angle)[0];
        let over = r * f64::to_radians(90. - angle).tan().abs();
        assert!((z[0] + over).abs() < 0.003 && (z[1] - h - over).abs() < 0.003, "{angle}: {z:?}");
        assert!((volumes(&part, angle)[1] - round(&upright, angle / 45.)).abs() < 1e-4);
    }
    // Which side of an end is up: its plane turns about Y by what its angle has over 90, so a rail that climbs by B
    // stands between upright planes with both ends at 90+B.
    let part = Translated::new("cone 1,0.2,0.2,A,90", "");
    let far = |width: f64| {
        let pieces = part.0.model.objects["Part"].pieces(&part.values(width)).unwrap();
        pieces[0].tris.iter().flatten().fold([0., 0., 1e9], |low: [f64; 3], p| if p[2] < low[2] { *p } else { low })
    };
    assert!(far(60.)[0] < -190. && far(120.)[0] > 190., "{:?} {:?}", far(60.), far(120.));
}

#[test]
fn a_fixed_import_requires_its_own_opt_in_and_does_not_offer_dead_controls() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("Steps.xml");
    let source = r#"<Symbol IsPlaceable="true">
        <Parameters><Length Name="A"><Value>2</Value></Length></Parameters>
        <Script_3D>
            for i = 1 to A
                block 0.4, 0.7, 0.25
                addx 0.4
            next i
        </Script_3D></Symbol>"#;
    std::fs::write(&path, source).unwrap();
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let report = s.execute("library_scan", &json!({"paths":[path]})).unwrap();
    assert_eq!(report["totals"], json!({"static":1}), "{report}");
    assert!(s.execute("library_import", &json!({"paths":[path],"allow_partial":true})).is_err());
    assert!(!s.model.objects.contains_key("Steps"));
    s.execute("library_import", &json!({"paths":[path],"allow_static":true})).unwrap();
    let f = &s.model.objects["Steps"];
    assert_eq!(f.forms.len(), 2);
    assert!(f.parameters.is_empty());
}

#[test]
fn residential_library_places_its_variants_and_reports_wall_capacity() {
    let source = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/object-library/residential");
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    let imported = s.execute("library_import", &json!({"paths":[source]})).unwrap();
    assert_eq!(imported["totals"], json!({"converted":11}), "{imported}");
    let wall = s.execute("wall", &json!({"points":[[0,0],[65000,0]]})).unwrap()["ids"][0].clone();
    let mut hosted = vec![];
    let mut cases = 0;
    for (i, key) in imported["loaded"].as_array().unwrap().iter().enumerate() {
        let info = s.execute("object_info", &json!({"object":key})).unwrap();
        for (j, variant) in info["variants"].as_array().unwrap().iter().enumerate() {
            cases += check_sizes_and_materials(&s.model, key.as_str().unwrap(), variant.as_str().unwrap(), true).unwrap();
            if matches!(info["category"].as_str(), Some("door" | "window")) {
                let id=s.execute("object_place",&json!({"object":key,"variant":variant,"wall":wall,"offset":2000+hosted.len()*3000,"flip_facing":j==1,"flip_hand":j==1})).unwrap()["id"].clone();
                assert_eq!(s.model.object_plan_grips(id.as_u64().unwrap()).len(), 2, "{key} {variant}");
                hosted.push(id);
            } else {
                let placed =
                    s.execute("object_place", &json!({"object":key,"variant":variant,"at":[i*3500,4000+j*3000],"mirrored":j==1})).unwrap();
                let handles = s.model.object_plan_grips(placed["id"].as_u64().unwrap());
                assert_eq!(handles.iter().filter(|h| h.input == "width").count(), 2, "{key} {variant}");
                assert!(handles.iter().any(|h| h.input == "depth"), "{key} {variant}");
            }
        }
    }
    assert_eq!(cases, 424);
    assert_eq!(hosted.len(), 8);
    let second = s.model.opening_type(s.model.elements.get(hosted[1].as_u64().unwrap()).unwrap()).unwrap();
    let room = s.execute("object_info", &json!({"id":hosted[0]})).unwrap()["clearance"].clone();
    assert_eq!(room["width_mm"], 4000.);
    let (gap, other) = s.model.opening_clearance(hosted[0].as_u64().unwrap(), 600., None, None).unwrap();
    assert_eq!(other, hosted[1].as_u64());
    assert_eq!(gap, 4800. - second.width);
    let (back, skipped) = Model::read(&s.model.to_archive_json().unwrap()).unwrap();
    assert!(skipped.is_empty());
    assert_eq!(back.to_json().unwrap(), s.model.to_json().unwrap());
}

#[test]
fn a_library_of_many_parts_comes_in_as_one_step_without_those_that_fail() {
    let dir = tempfile::tempdir().unwrap();
    let guid = |i: usize| format!("0d7f1a2b-0000-4000-8000-{i:012}");
    for i in 0..60 {
        // One has a script nothing reads, and one a name the project has for another object.
        let script = if i == 7 { "nonsense" } else { "block A,0.2,0.1" };
        let part = format!(
            r#"<Symbol IsPlaceable="true" MainGUID="{}"><Parameters><Length Name="A"><Value>1</Value></Length></Parameters>
            <Script_3D>{script}</Script_3D></Symbol>"#,
            guid(i)
        );
        let name = if i == 50 { "Table".into() } else { format!("Rail {i:02}") };
        std::fs::write(dir.path().join(format!("{name}.xml")), part).unwrap();
    }
    let mut s = Session::new();
    openarchistudio_archicad::attach(&mut s);
    s.execute("object_place", &json!({"object":"oas.table","at":[0,0]})).unwrap();
    let before = s.model.to_json().unwrap();
    let guids: Vec<_> = (0..60).map(guid).collect();
    let ask = |more: serde_json::Value| {
        let mut p = json!({"paths":[dir.path()],"allow_partial":true,"settings":{"guids":guids}});
        p.as_object_mut().unwrap().extend(more.as_object().cloned().unwrap());
        p
    };
    let r = s.execute("library_import", &ask(json!({}))).unwrap();
    assert_eq!(r["loaded"].as_array().unwrap().len(), 58, "{}", r["skipped"]);
    let skipped: Vec<_> = r["skipped"].as_array().unwrap().iter().map(|row| row["path"].as_str().unwrap()).collect();
    assert_eq!(skipped, ["Rail 07.xml", "Table.xml"]);
    assert!(s.model.objects.contains_key("Rail 00") && s.model.objects.contains_key("Rail 59"));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(s.model.to_json().unwrap(), before);
    // Asked for by name, it is the whole request that fails.
    let e = s.execute("library_import", &ask(json!({"select":["Rail 01.xml", "Table.xml"]}))).unwrap_err();
    assert!(e.contains("Table"), "{e}");
    assert_eq!(s.model.to_json().unwrap(), before);
    assert!(s.execute("library_import", &json!({"paths":[dir.path()],"settings":{"index":true}})).unwrap_err().contains("guids"));
}
