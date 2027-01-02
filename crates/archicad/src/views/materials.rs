//! Placed component lists. Select the construction material, independently of
//! the finish applied to it. Group layers by their owners and actual thickness.
use super::*;
use openarchistudio_core::{
    model::{MAX_PROJECT_PARAMETERS, ProjectParameter, Schedule},
    schedule::{Field, Filter, Op, SheetIndex, Sort},
};

const OWNERS: [&str; 4] = ["wall", "roof", "column", "structuralcolumn"];

fn list(name: String, materials: Vec<String>, note: &str, headings: [String; 4], page: SheetIndex) -> Schedule {
    let fields = ["Material", note, "Volume", "Thickness"]
        .into_iter()
        .zip(headings)
        .map(|(field, heading)| Field {
            name: field.into(),
            heading: Some(heading),
            total: field == "Volume",
            precision: (field == "Volume").then_some(2),
            ..Default::default()
        })
        .collect();
    Schedule {
        name,
        of: "buildingmaterial".into(),
        fields,
        filters: vec![
            Filter { field: "Category".into(), op: Op::Equals, value: json!(OWNERS) },
            Filter { field: "Material".into(), op: Op::Equals, value: materials.into() },
        ],
        sort: ["Material", "Category", note, "Thickness"]
            .into_iter()
            .map(|field| Sort { field: field.into(), descending: false })
            .collect(),
        grouped: true,
        sheet_index: Some(page),
        ..Default::default()
    }
}

impl Project<'_> {
    pub(super) fn material_schedule(&mut self, id: Id, source: &SourceView, scheme: Data<'_>) -> Result<()> {
        let m = &self.session.model;
        let mut attributes = HashMap::new();
        for (name, mat) in &m.materials {
            if let Some(i) = mat.building.as_ref().and_then(|b| b.source_index) {
                require(attributes.insert(i, name.clone()).is_none(), "ambiguous building material")?;
            }
        }
        let names = finishes::selection(scheme, &attributes, finishes::Attribute::Material)?;
        let columns = report_fields::read(scheme)?;
        let [(mat, material), (cat, owner), (0, text), (vol, volume), (depth, thickness)] = columns.fields.as_slice() else {
            return Err("unsupported material list columns".into());
        };
        require(
            *mat == 0xcbc536a926513541bd87d2a46aef5a07
                && *cat == 0x00a26ba1c1271a4d9c7f4f2f9c5c6e21
                && *vol == 0x98158bfc3b3e4f4abbce277f83bc8598
                && *depth == 0x3403ff88b9fa104b936133d4b6903b91
                && text.code == -1236
                && [material, owner, volume, thickness].iter().all(|f| f.code == -1604)
                && columns.fields.iter().all(|(_, f)| f.sorted)
                && material.subtotal
                && [owner, text, volume, thickness].iter().all(|f| !f.subtotal)
                && [material, owner, text, thickness].iter().all(|f| !f.total)
                && scheme.byte(columns.end + 45)? == 1,
            "unsupported material list grouping",
        )?;
        let mut page = index::page_format(scheme, &columns, Vec::new())?;
        require(
            matches!(page.widths.as_slice(), [_, w, _, _, _] if *w == 0.) && page.alignment.len() == 5,
            "expected hidden material owner",
        )?;
        page.widths.remove(1);
        page.alignment.remove(1);
        page.omit_total = !volume.total;
        require(m.parameters.len() < MAX_PROJECT_PARAMETERS, "material parameter count")?;
        let base =
            openarchistudio_core::import::parameter_name(&format!("Material {}", text.name)).ok_or("material text parameter name")?;
        let note = classifications::unique_name(&base, |n| m.parameters.contains_key(n));
        let headings = [material, text, volume, thickness].map(|f| f.heading.clone());
        let sc = list(source.name.clone(), names, &note, headings, page);
        self.session
            .model_mut()
            .parameters
            .insert(note.clone(), ProjectParameter { categories: OWNERS.map(str::to_owned).to_vec(), ..Default::default() });
        let installed = openarchistudio_core::schedule::check(&self.session.model, &sc)
            .and_then(|()| self.add_paper_element(id, Element::Schedule(sc)));
        if let Err(e) = installed {
            self.session.model_mut().parameters.remove(&note);
            return Err(e);
        }
        self.report.partial(id, "live layer volumes grouped by material without original custom cell text or full paper styling");
        Ok(())
    }
}

#[test]
fn placed_layers_regroup_by_owner_note_without_duplicating_the_volume() {
    use openarchistudio_core::{schedule, sheet};
    let mut s = Session::new();
    s.execute("parameter", &json!({"name":"Layer note","categories":OWNERS})).unwrap();
    let mut ids = Vec::new();
    for y in [0, 5000] {
        let w = s.execute("wall", &json!({"points":[[0,y],[4000,y]],"type":"Exterior - 300mm","height":3000})).unwrap();
        ids.push(w["ids"][0].as_u64().unwrap());
    }
    let page = serde_json::from_value(json!({
        "title":"Materials","font":"Mono","size":2.5,"row":8.0,
        "widths":[50.,40.,30.,30.],"sheets":[],"omit_total":true
    }))
    .unwrap();
    let sc =
        list("Layers".into(), vec!["Brick".into()], "Layer note", ["Material", "Note", "Volume", "Thickness"].map(str::to_owned), page);
    schedule::check(&s.model, &sc).unwrap();
    let before = schedule::table(&s.model, &sc).unwrap();
    assert_eq!(before.rows.len(), 1);
    assert_eq!(before.ids[0].len(), 2);
    assert_eq!(before.rows[0][3].as_f64(), Some(100.));
    assert!(before.totals.is_none());
    let volume = before.rows[0][2].as_f64().unwrap();
    assert!((volume - 2.4).abs() < 1e-6);
    s.execute("modify", &json!({"id":ids[0],"params":{"Layer note":"North"}})).unwrap();
    let after = schedule::table(&s.model, &sc).unwrap();
    assert_eq!(after.rows.len(), 2);
    assert!((after.rows.iter().map(|r| r[2].as_f64().unwrap()).sum::<f64>() - volume).abs() < 1e-6);
    let printed = sheet::table_of(&s.model, None, &sc);
    assert_eq!(printed.rows.len(), 3);
    assert_eq!(printed.rows[0][0], "Brick");
    assert!(printed.rows[1..].iter().all(|r| r[0].is_empty()));
    assert!(printed.rows[1..].iter().any(|r| r[1] == "North"));
    s.execute("undo", &json!({})).unwrap();
    assert_eq!(schedule::table(&s.model, &sc).unwrap().rows, before.rows);
}
