//! A schedule's rows kept between edits (`schedule/rows.rs`). `table_kept` holds each table it brings up to date to the one
//! made whole itself, where tests hold the twins: these make the edits.

use openarchistudio_core::engine::Session;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Element;
use openarchistudio_core::model::Schedule;
use openarchistudio_core::schedule::AGAIN;
use openarchistudio_core::schedule::categories;
use openarchistudio_core::schedule::fields;
use openarchistudio_core::schedule::table;
use openarchistudio_core::schedule::table_kept;
use openarchistudio_core::testing::random::Dice;
use openarchistudio_core::testing::random::edit;
use openarchistudio_core::testing::random::edit_more;
use openarchistudio_core::testing::random::frame_some;
use serde_json::Value;
use serde_json::json;

fn schedules(s: &Session) -> Vec<(Id, Schedule)> {
    s.model.elements.iter().filter_map(|(id, e)| if let Element::Schedule(sc) = e { Some((*id, sc.clone())) } else { None }).collect()
}

/// Every schedule of `s`, held to the one made whole; how many of them were brought up to date.
fn held(s: &Session, what: &str) -> usize {
    let mut again = 0;
    for (id, sc) in schedules(s) {
        table_kept(&s.model, Some(id), &sc).unwrap_or_else(|e| panic!("{what}: {}: {e}", sc.name));
        again += usize::from(AGAIN.get().is_some());
    }
    again
}

fn add(s: &mut Session, p: Value) {
    s.execute("schedule", &p).unwrap_or_else(|e| panic!("schedule {p}: {e}"));
}

/// A schedule for each of `cats`' fields by itself, so each is held to what it says it reads.
fn a_schedule_for_each_field(s: &mut Session, cats: &[&str]) {
    for cat in cats {
        for (name, _) in fields(&s.model, cat) {
            add(s, json!({"name": format!("{cat}: {name}"), "category": cat, "fields": [{"name": name}]}));
        }
    }
}

/// Edits `s` at random and holds every schedule to the one made whole after each, and after its undo and redo now and then.
fn random(s: &mut Session, dice: &mut Dice, edits: usize, edit: fn(&mut Session, &mut Dice) -> (String, Value)) -> usize {
    let mut again = held(s, "at first");
    for n in 0..edits {
        let (cmd, p) = edit(s, dice);
        if s.execute(&cmd, &p).is_err() {
            continue;
        }
        again += held(s, &format!("{cmd} {p}"));
        if n % 5 == 4 {
            for cmd in ["undo", "redo"] {
                if s.execute(cmd, &json!({})).is_ok() {
                    again += held(s, &format!("{cmd} of the last"));
                }
            }
        }
    }
    again
}

const PARTS: &[&[&str]] = &[
    &["wall", "room", "ceiling"],
    &["door", "window", "opening"],
    &["floor", "roof", "structuralcolumn", "column"],
    &["component", "beam", "pipe", "conduit"],
];

#[test]
fn random_edits_of_a_tower_bring_every_field_up_to_date_as_made_whole() {
    // Clones share a schedule edit history. Independent edit streams must
    // not evict each other's rows or compete for the same history lock.
    openarchistudio_test_support::at_once(0..PARTS.len(), |k| {
        let mut s = Session::new();
        s.reset(openarchistudio_core::sample::tower::small_tower(1).unwrap(), None);
        frame_some(&mut s);
        a_schedule_for_each_field(&mut s, PARTS[k]);
        let again = random(&mut s, &mut Dice(0x51ed_270b_9c4d_1177 ^ k as u64), 6, edit);
        assert!(again > 50, "{:?}: only {again} tables were brought up to date", PARTS[k]);
    });
}

/// The tower's other kinds, edited by the commands the other mix leaves out: levels, shapes, bars, types, undo and redo.
#[test]
fn random_edits_of_the_other_kinds_bring_the_schedules_up_to_date_as_made_whole() {
    openarchistudio_test_support::at_once(0..PARTS.len(), |k| {
        let mut s = Session::new();
        s.reset(openarchistudio_core::sample::tower::small_tower(1).unwrap(), None);
        a_schedule_for_each_field(&mut s, PARTS[k]);
        random(&mut s, &mut Dice(0x7c3a_10f2_66d1_9e35 ^ k as u64), 6, edit_more);
    });
}

/// The lists that measure every element, one of each category's usual fields, sorted, grouped and summed, and filtered.
#[test]
fn random_edits_bring_the_inventories_and_grouped_schedules_up_to_date_as_made_whole() {
    openarchistudio_test_support::at_once([edit as fn(&mut Session, &mut Dice) -> (String, Value), edit_more], |edit| {
        let mut s = Session::new();
        s.reset(openarchistudio_core::sample::tower::small_tower(1).unwrap(), None);
        for cat in ["inventory", "finish", "buildingmaterial"] {
            let all: Vec<Value> = fields(&s.model, cat).iter().take(60).map(|(n, _)| json!({"name": n})).collect();
            add(&mut s, json!({"name": format!("{cat} whole"), "category": cat, "fields": all}));
        }
        for cat in categories() {
            add(&mut s, json!({"name": format!("{cat} usual"), "category": cat}));
        }
        let area = json!({"name": "Area", "total": true});
        for p in [
            json!({"category": "wall", "fields": [{"name": "Type"}, area, {"name": "Count"}], "sort": [{"field": "Type", "descending": true}], "grouped": true}),
            json!({"category": "wall", "fields": [{"name": "Id"}, {"name": "Length"}], "filters": [{"field": "Length", "op": "greater", "value": 3000}], "sort": [{"field": "Length"}]}),
            json!({"category": "buildingmaterial", "fields": [{"name": "Material"}, {"name": "Volume", "total": true}], "sort": [{"field": "Material"}], "grouped": true}),
            json!({"category": "multicategory", "sort": [{"field": "Type"}]}),
            json!({"category": "wall", "fields": [{"name": "Id"}, {"name": "Long", "formula": "Length * 2", "kind": "length"}]}),
        ] {
            let mut p = p;
            p["name"] = json!(format!("Made {}", s.model.elements.len()));
            add(&mut s, p);
        }
        random(&mut s, &mut Dice(0x1f2e_3d4c_5b6a_7988), 8, edit);
    });
}

/// A finish covered by what stands against it: moving that uncovers it, though nothing of the finish's own element changes.
#[test]
fn a_wall_body_length_follows_the_finished_join_and_undo() {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[3000,4000]], "type":"Exterior - 300mm"}
           wall {"points": [[3000,4000],[-1000,7000]], "type":"Exterior - 300mm"}"#,
    )
    .unwrap();
    add(
        &mut s,
        json!({"name":"Wall cuts", "category":"wall", "fields":[{"name":"Length"},{"name":"Body Length"},
        {"name":"Metres", "formula":"Body Length / 1000"}]}),
    );
    let (_, sc) = schedules(&s).remove(0);
    let joined = table(&s.model, &sc).unwrap();
    assert_eq!(joined.rows.len(), 2);
    for row in &joined.rows {
        assert_eq!(row[0].as_f64(), Some(5000.));
        assert!((row[1].as_f64().unwrap() - 1000. * row[2].as_f64().unwrap()).abs() < 1e-6);
    }
    assert!(joined.rows.iter().any(|r| (r[1].as_f64().unwrap() - 5000.).abs() > 1.));
    held(&s, "joined");
    let id = joined.ids[0][0];
    s.execute("move", &json!({"ids":[id],"by":[9000,0]})).unwrap();
    held(&s, "separated");
    let free = table(&s.model, &sc).unwrap();
    assert!(free.rows.iter().all(|r| (r[1].as_f64().unwrap() - 5000.).abs() < 1e-6));
    s.execute("undo", &json!({})).unwrap();
    held(&s, "rejoined");
    assert_eq!(table(&s.model, &sc).unwrap().rows, joined.rows);
}

#[test]
fn a_finish_is_measured_again_when_what_covers_it_moves() {
    use openarchistudio_core::project_layers::Combination;
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0]], "type": "Exterior - 300mm"}
           floor {"boundary": [[0,150],[8000,150],[8000,6000],[0,6000]], "offset": 1000}
           wall {"points": [[20000,0],[28000,0]], "type": "Exterior - 300mm"}"#,
    )
    .unwrap();
    let mut m = (*s.model).clone();
    m.project_layers.catalogue.combinations.insert(7, Combination::default());
    s.reset(m, None);
    add(&mut s, json!({"name": "Finishes", "category": "finish", "fields": [{"name": "Surface"}, {"name": "Area", "total": true}]}));
    let id = schedules(&s)[0].0;
    let mut m = (*s.model).clone();
    if let Some(Element::Schedule(sc)) = m.elements.get_mut(id) {
        sc.contact_layers = Some(7);
    }
    s.reset(m, None);
    held(&s, "at first");
    let before = table(&s.model, &schedules(&s)[0].1).unwrap().totals;
    let floor = s.model.elements.iter().find(|(_, e)| matches!(e, Element::Floor(_))).map(|(id, _)| *id).unwrap();
    for by in [[0, 3000], [0, -3000], [0, 1000]] {
        s.execute("move", &json!({"ids": [floor], "by": by})).unwrap();
        held(&s, &format!("the floor moved {by:?}"));
    }
    assert_ne!(before, table(&s.model, &schedules(&s)[0].1).unwrap().totals, "the wall's face the floor covered counts");
}

#[test]
fn an_edit_makes_the_rows_it_reaches_not_the_schedule() {
    let mut s = Session::new();
    s.reset(openarchistudio_core::sample::tower::small_tower(2).unwrap(), None);
    add(&mut s, json!({"name": "Walls", "category": "wall"}));
    add(&mut s, json!({"name": "Doors", "category": "door", "fields": [{"name": "Mark"}, {"name": "Width"}]}));
    add(&mut s, json!({"name": "Rooms", "category": "room"}));
    let again = |s: &Session| -> Vec<Option<usize>> {
        let one = |(id, sc): (Id, Schedule)| table_kept(&s.model, Some(id), &sc).map(|_| AGAIN.get()).unwrap();
        schedules(s).into_iter().map(one).collect()
    };
    assert_eq!(again(&s), [None; 3], "made whole at first");
    let walls: Vec<Id> = s.model.elements.iter().filter(|(_, e)| matches!(e, Element::Wall(_))).map(|(id, _)| *id).collect();
    let all = s.model.elements.len();
    let mut left = walls.iter();
    for _ in 0..2 {
        left.find(|w| s.execute("move", &json!({"ids": [w], "by": [0, 200]})).is_ok()).unwrap();
        again(&s);
    }
    left.find(|w| s.execute("move", &json!({"ids": [w], "by": [0, 200]})).is_ok()).unwrap();
    let [walls, doors, _] = again(&s)[..] else { panic!() };
    let few = |n: Option<usize>| n.is_some_and(|n| n > 0 && n * 10 < all);
    assert!(few(walls) && few(doors), "{walls:?} walls and {doors:?} doors of {all} elements made again");
    // What is only drawn reaches no row but its own.
    s.execute("text", &json!({"text": "A note", "at": [0, 0]})).unwrap();
    let [walls, doors, _] = again(&s)[..] else { panic!() };
    assert!(few(walls) && few(doors), "{walls:?} walls and {doors:?} doors made again by a note");
}
