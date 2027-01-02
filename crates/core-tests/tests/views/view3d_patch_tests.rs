//! An edit's patch over a scene and over its mesh (`view3d/patch.rs`, `Mesh::patched`), held to the scene and the mesh of the model
//! after the edit, made whole: what each holds of every element, what a view finds in them, and what it picks.

use openarchistudio_core::engine::Session;
use openarchistudio_core::graphics::Look;
use openarchistudio_core::ids::Id;
use openarchistudio_core::model::Model;
use openarchistudio_core::testing::random::Dice;
use openarchistudio_core::testing::random::edit;
use openarchistudio_core::testing::random::edit_more;
use openarchistudio_core::view3d::AZIMUTH;
use openarchistudio_core::view3d::Camera;
use openarchistudio_core::view3d::CapSource;
use openarchistudio_core::view3d::ELEVATION;
use openarchistudio_core::view3d::Patched;
use openarchistudio_core::view3d::Scene;
use openarchistudio_core::view3d::Tri;
use openarchistudio_core::view3d::gpu::Mesh;
use openarchistudio_core::view3d::gpu::Owner;
use openarchistudio_core::view3d::gpu::Vertex;
use serde_json::Value;
use serde_json::json;
use std::collections::BTreeMap;
use std::collections::BTreeSet;
use std::collections::HashMap;
use std::collections::HashSet;
use std::sync::Arc;

/// Element by element, what a scene holds of it: its triangles, their faces, normals and planes.
type Held = BTreeMap<Id, Vec<(Tri, String, Option<[[f64; 3]; 3]>, u32)>>;

fn held(scene: &Scene) -> Held {
    let of = |s: &Scene, at: std::ops::Range<usize>| {
        at.map(|i| {
            let smooth = s.smooth.get(i).cloned().flatten().map(|n| *n);
            (s.tris.get(i).unwrap(), s.faces.get(i).unwrap_or("").to_string(), smooth, s.planes[i])
        })
        .collect()
    };
    scene.runs().map(|(s, span)| (span.id, of(s, span.at.clone()))).collect()
}

/// That `a` numbers planes as `b` does: the same triangles share one.
fn planes_alike(a: &[u32], b: &[u32], what: &str) {
    assert_eq!(a.len(), b.len(), "{what}: planes");
    let (mut there, mut back) = (HashMap::new(), HashMap::new());
    for (k, (p, q)) in a.iter().zip(b).enumerate() {
        assert_eq!(*there.entry(*p).or_insert(*q), *q, "{what}: triangle {k}'s plane is another's");
        assert_eq!(*back.entry(*q).or_insert(*p), *p, "{what}: triangle {k}'s plane is another's");
    }
}

/// That `patch`, a scene with an edit's patch over it, is `whole`, the scene of the model made whole, however a view reads it.
fn same_scene(m: &Model, patch: &Scene, whole: &Scene, look: &Look, step: usize, what: &str) {
    let (a, b) = (held(patch), held(whole));
    let differ: Vec<Id> = a.keys().chain(b.keys()).copied().collect::<BTreeSet<Id>>().into_iter().collect();
    let strip = |h: &Held, id: &Id| h.get(id).map(|v| v.iter().map(|(t, f, s, _)| (*t, f.clone(), *s)).collect::<Vec<_>>());
    let differ: Vec<Id> = differ.into_iter().filter(|id| strip(&a, id) != strip(&b, id)).collect();
    assert!(differ.is_empty(), "{what}: the triangles of {differ:?}");
    let planes = |h: &Held| h.values().flatten().map(|t| t.3).collect::<Vec<_>>();
    planes_alike(&planes(&a), &planes(&b), what);
    assert_eq!((&patch.masses, &patch.levels, &patch.boxes), (&whole.masses, &whole.levels, &whole.boxes), "{what}: masses, levels, boxes");
    assert_eq!(patch.frames, whole.frames, "{what}: frames");
    let ids: HashSet<Id> = m.elements.keys().copied().collect();
    assert_eq!(patch.boxes(&ids), whole.boxes(&ids), "{what}: the boxes");
    assert_eq!(patch.ids().collect::<BTreeSet<Id>>(), whole.ids().collect(), "{what}: the elements");
    assert_eq!(patch.bounds(), whole.bounds(), "{what}: the bounds");
    let cam = whole.fit_from(whole.fit_in(AZIMUTH, ELEVATION, 320, 240, look), look);
    let near = |a: Camera, b: Camera| {
        assert!(
            (a.scale - b.scale).abs() < 1e-9 * b.scale.abs() && (0..3).all(|k| (a.target[k] - b.target[k]).abs() < 1e-6),
            "{what}: {a:?} {b:?}"
        );
    };
    near(patch.fit_from(patch.fit_in(AZIMUTH, ELEVATION, 320, 240, look), look), cam);
    let some: Vec<Id> = whole.ids().step_by(3).collect();
    near(patch.fit_selected(cam, look, &some), whole.fit_selected(cam, look, &some));
    let close = Camera {
        target: whole.bounds().map_or(cam.target, |(lo, hi)| [hi[0], lo[1], (lo[2] + hi[2]) / 2.0]),
        ..cam.zoom(3.0, (160.0, 120.0))
    };
    for cam in [cam, Camera { azimuth: cam.azimuth + 140.0, lens: Some(35.0), ..cam }, close] {
        for (a, b, crossing) in
            [((60.0, 50.0), (200.0, 180.0), true), ((60.0, 50.0), (200.0, 180.0), false), ((0.0, 0.0), (320.0, 240.0), false)]
        {
            assert_eq!(patch.in_box(&cam, a, b, crossing, look), whole.in_box(&cam, a, b, crossing, look), "{what}: the box {a:?} {b:?}");
        }
        for y in (4..240).step_by(17 * step) {
            for x in (3..320).step_by(19 * step) {
                let at = (f64::from(x) + 0.5, f64::from(y) + 0.5);
                let face = |s: &Scene| s.face_at(&cam, at, look).map(|f| format!("{f:?}"));
                assert_eq!(face(patch), face(whole), "{what}: the face at {at:?}");
                assert_eq!(patch.corner_near(&cam, at, 9.0, look), whole.corner_near(&cam, at, 9.0, look), "{what}: the corner at {at:?}");
                assert_eq!(patch.edge_near(&cam, at, 7.0, look), whole.edge_near(&cam, at, 7.0, look), "{what}: the edge at {at:?}");
            }
        }
        let all = |s: &Scene, at| s.pick_all(&cam, at, look, None, &[], 4.0, &Default::default()).iter().map(|c| c.id).collect::<Vec<_>>();
        for at in [(100.0, 100.0), (160.0, 120.0), (210.0, 140.0), (150.0, 90.0)] {
            assert_eq!(all(patch, at), all(whole, at), "{what}: Tab at {at:?}");
        }
    }
}

/// A triangle as a mesh draws it, but for how its owner and plane are numbered: its owner in full, its corners in the model, their
/// normals and its own, its colour and texture; and its plane.
type Drawn = (Owner, [[[f64; 3]; 3]; 3], u32, u32, u32);

/// What `m` draws of each element, but those `gone`, in the order it draws it.
fn drawn(m: &Mesh, gone: Option<&BTreeSet<Id>>, out: &mut BTreeMap<Id, Vec<Drawn>>) {
    let mut put = |t: &[Vertex], n: u32, plane: u32, place: &dyn Fn([f32; 3]) -> [f64; 3], turn: &dyn Fn([f32; 3]) -> [f64; 3]| {
        let owner = m.owners[(n - 1 - m.owners_from) as usize];
        if !gone.is_some_and(|g| g.contains(&owner.id)) {
            let corners = std::array::from_fn(|k| [place(t[k].position), turn(t[k].normal), turn(t[k].face)]);
            out.entry(owner.id).or_default().push((owner, corners, t[0].color, t[0].tex, plane));
        }
    };
    let far = |p: [f32; 3]| std::array::from_fn(|k| f64::from(p[k]) + m.origin[k]);
    for t in m.vertices.chunks(3) {
        put(t, t[0].owner, t[0].plane, &far, &|n| n.map(f64::from));
    }
    for shape in &m.shapes {
        for i in &m.instances[shape.instances.clone()] {
            let turned = |p: [f32; 3]| std::array::from_fn(|k| (0..3).map(|a| f64::from(i.axes[a][k]) * f64::from(p[a])).sum::<f64>());
            let placed = |p: [f32; 3]| {
                let q: [f64; 3] = turned(p);
                std::array::from_fn(|k| q[k] + f64::from(i.at[k]) + m.origin[k])
            };
            for (n, first) in shape.vertices.clone().step_by(3).enumerate() {
                let owner = if first >= shape.clear_from { i.clear_owner } else { i.owner };
                put(&m.shape_vertices[first..first + 3], owner, m.instance_planes[i.planes as usize + n], &placed, &turned);
            }
        }
    }
}

/// That `patch`, a mesh with an edit's over it, draws and picks as `whole`, the mesh of the model made whole.
fn same_mesh(patch: &Mesh, whole: &Mesh, scene: &Scene, look: &Look, what: &str) {
    let (mut both, mut all) = (BTreeMap::new(), BTreeMap::new());
    if let Some(u) = &patch.under {
        drawn(&u.mesh, Some(&u.gone), &mut both);
    }
    drawn(patch, None, &mut both);
    drawn(whole, None, &mut all);
    assert_eq!(both.keys().collect::<Vec<_>>(), all.keys().collect::<Vec<_>>(), "{what}: the elements drawn");
    for (id, (a, b)) in both.iter().zip(all.values()).map(|((id, a), b)| (id, (a, b))) {
        assert_eq!(a.len(), b.len(), "{what}: the triangles of {id}");
        for (a, b) in a.iter().zip(b) {
            let near = a.1.iter().flatten().flatten().zip(b.1.iter().flatten().flatten()).all(|(p, q)| (p - q).abs() < 0.02);
            assert!(near && (a.0, a.2, a.3) == (b.0, b.2, b.3), "{what}: of {id}, drawn {a:?}, whole {b:?}");
        }
    }
    let planes = |m: &BTreeMap<Id, Vec<Drawn>>| m.values().flatten().map(|t| t.4).collect::<Vec<_>>();
    planes_alike(&planes(&both), &planes(&all), what);
    let cut = whole.section_box;
    let cam = scene.fit_from(scene.fit_in(AZIMUTH, ELEVATION, 320, 240, look), look);
    for cam in [cam, Camera { azimuth: cam.azimuth + 140.0, lens: Some(35.0), ..cam }] {
        for y in (1..240).step_by(7) {
            for x in (2..320).step_by(9) {
                let at = (f64::from(x), f64::from(y));
                let (a, b) = (patch.pick_capped(&cam, &[], cut, None, at), whole.pick_capped(&cam, &[], cut, None, at));
                let (p, q) = (patch.point(&cam, at.0, at.1), whole.point(&cam, at.0, at.1));
                let close = match (p, q) {
                    (Some(p), Some(q)) => (0..3).all(|k| (p[k] - q[k]).abs() < 1.0),
                    (p, q) => p.is_none() && q.is_none(),
                };
                assert!(close, "{what}: the point at {at:?}: {p:?} {q:?}");
                // Two faces in one place, either of which may be the first.
                assert!(a == b || (a.is_some() && b.is_some() && p.is_some()), "{what}: the pick at {at:?}: {a:?} {b:?}");
            }
        }
    }
}

/// How many times an edit was made as a patch, as nothing the view shows, and whole.
#[derive(Default, Debug)]
struct Made {
    patches: usize,
    same: usize,
    whole: usize,
}

/// A session's 3D view kept by patches: over one scene and mesh while edits can be, each held to what is made whole.
struct Kept {
    model: Arc<Model>,
    scene: Arc<Scene>,
    mesh: Arc<Mesh>,
    made: Made,
    /// How far apart the pixels it asks a corner and an edge near are, of the few dozen a small model's are.
    step: usize,
}

impl Kept {
    fn of(s: &Session) -> Kept {
        let look = Look::of_3d(&s.model);
        let scene = Arc::new(Scene::for_look(&s.model, &look));
        let mesh = Arc::new(Mesh::new(&scene, &look).unwrap());
        Kept { model: Arc::clone(&s.model), scene, mesh, made: Made::default(), step: 1 }
    }

    fn follow(&mut self, s: &Session, what: &str) {
        if Arc::ptr_eq(&self.model, &s.model) {
            return;
        }
        let look = Look::of_3d(&s.model);
        match self.scene.patched(&self.model, &s.model, &|m| Look::of_3d(m), &|| false) {
            Patched::Some(patch) => {
                self.made.patches += 1;
                let whole = Scene::for_look(&s.model, &look);
                same_scene(&s.model, &patch, &whole, &look, self.step, what);
                let mesh = Mesh::patched(&self.mesh, &patch, &look, &|| false).unwrap().unwrap();
                same_mesh(&mesh, &Mesh::new(&whole, &look).unwrap(), &whole, &look, what);
                // What a section box cuts, of the solids found before the edit.
                let reached = &patch.under.as_ref().unwrap().reached;
                if look.section_box().is_some() {
                    let base = CapSource::for_look_cancellable(&patch.under.as_ref().unwrap().model, &look, &|| false).unwrap();
                    let again = base.updated_cancellable(&s.model, &look, reached, &|| false).unwrap();
                    let all = CapSource::for_look_cancellable(&s.model, &look, &|| false).unwrap();
                    assert!(again.caps_in(&s.model, None, &look) == all.caps_in(&s.model, None, &look), "{what}: the caps");
                }
                // Made whole of what the patch holds, as a view does once editing pauses.
                if self.made.patches % 4 == 1 {
                    let settled = patch.update_cancellable(&s.model, &s.model, &|| false).unwrap();
                    assert!(settled.under.is_none(), "{what}: a patch still");
                    same_scene(&s.model, &settled, &whole, &look, 4 * self.step, &format!("{what}, made whole"));
                }
                (self.scene, self.mesh) = (Arc::new(*patch), Arc::new(mesh));
                self.model = Arc::clone(&s.model);
            }
            Patched::Same => {
                self.made.same += 1;
                // What lies under is the model's scene now.
                let base = Arc::clone(self.scene.settled(&self.model).1);
                same_scene(&s.model, &base, &Scene::for_look(&s.model, &look), &look, self.step, what);
                let mesh = self.mesh.under.as_ref().map_or(&self.mesh, |u| &u.mesh);
                (self.mesh, self.scene, self.model) = (Arc::clone(mesh), base, Arc::clone(&s.model));
            }
            Patched::Whole => {
                self.made.whole += 1;
                let made = std::mem::take(&mut self.made);
                *self = Kept { made, step: self.step, ..Kept::of(s) };
            }
            Patched::Cancelled => panic!("{what}: cancelled"),
        }
    }

    fn run(&mut self, s: &mut Session, cmd: &str, p: &Value) {
        s.execute(cmd, p).unwrap_or_else(|e| panic!("{cmd} {p}: {e}"));
        assert!(!Arc::ptr_eq(&self.model, &s.model), "{cmd} {p} changed nothing");
        self.follow(s, &format!("{cmd} {p}"));
    }
}

fn of(s: &Session, category: &str) -> Vec<Id> {
    s.model.elements.iter().filter(|(_, e)| e.category() == category).map(|(id, _)| *id).collect()
}

/// A house, and columns far from it: enough elements for an edit to reach few of them.
fn house() -> Session {
    let mut s = Session::new();
    s.script(
        r#"wall {"points": [[0,0],[8000,0],[8000,6000],[0,6000]], "closed": true}
               door {"at": [2000, 0]}
               window {"at": [8000, 3000]}
               floor {}
               component {"object": "Table", "variant": "1600 x 900", "at": [2000, 3000], "angle": 30}
               component {"object": "Table", "variant": "1600 x 900", "at": [5000, 3000]}"#,
    )
    .unwrap();
    for i in 0..60 {
        s.execute("column", &json!({"at": [20000 + i % 10 * 3000, 20000 + i / 10 * 3000]})).unwrap();
    }
    s
}

#[test]
fn an_edit_s_patch_over_a_scene_is_read_and_picked_as_the_whole_scene() {
    let mut s = house();
    let mut kept = Kept::of(&s);
    let (walls, tables) = (of(&s, "wall"), of(&s, "component"));
    for (cmd, p) in [
        ("move", json!({"ids": [walls[1]], "by": [500, 0]})),
        ("modify", json!({"id": walls[2], "height": 4000})),
        ("paint", json!({"ids": [walls[0]], "face": "exterior", "material": "Timber"})),
        ("shaft", json!({"boundary": [[3000, 3000], [4000, 3000], [4000, 4000], [3000, 4000]]})),
        ("move", json!({"ids": [tables[0]], "by": [1000, 500]})),
        ("copy", json!({"ids": [tables[0]], "by": [0, 1500]})),
        ("component", json!({"object": "Chair", "at": [6000, 1000]})),
        ("delete", json!({"ids": [of(&s, "door")[0]]})),
        ("wall", json!({"points": [[4000, 0], [4000, 6000]]})),
        ("delete", json!({"ids": [walls[3]]})),
        ("undo", json!({})),
        ("undo", json!({})),
        ("redo", json!({})),
        ("delete", json!({"ids": tables})),
    ] {
        kept.run(&mut s, cmd, &p);
    }
    assert_eq!((kept.made.patches, kept.made.whole), (14, 0), "each edit reached few of the elements");
}

#[test]
fn structural_edits_keep_the_same_scene_and_mesh_as_a_full_build() {
    let mut s = house();
    s.script(
        r#"wall {"points":[[0,12000],[8500,12000]],"height":3600}
           door {"at":[1200,12000]}
           window {"at":[4500,12000]}
           floor {"boundary":[[0,14000],[6000,14000],[6000,18000],[0,18000]],"openings":[[[1000,15000],[2000,15000],[2000,16000],[1000,16000]]]}
           beam {"points":[[0,19000],[5800,19000]],"offset":3400,"end_offset":3600}"#,
    )
    .unwrap();
    let last = |category| *of(&s, category).last().unwrap();
    let (wall, door, window, slab, beam, column) =
        (last("wall"), last("door"), last("window"), last("floor"), last("beam"), last("column"));
    let mut kept = Kept::of(&s);
    let far = of(&s, "column")[0];
    let edits = [
        ("move", json!({"ids":[wall],"by":[0,-300]})),
        ("wall_length", json!({"id":wall,"value":8750})),
        ("modify", json!({"id":wall,"height":3800})),
        ("edit_contour", json!({"id":slab,"node":[6000,18000],"action":"move_node","to":[6300,18000]})),
        ("edit_contour", json!({"id":slab,"edge":[3000,14000],"action":"offset_edge","to":[3000,13700]})),
        ("modify", json!({"id":slab,"offset":120})),
        ("move", json!({"ids":[slab],"by":[200,100]})),
        ("move", json!({"ids":[beam],"end":"end","by":[300,0]})),
        ("modify", json!({"id":beam,"offset":3200,"end_offset":3400})),
        ("move", json!({"ids":[beam],"by":[0,-100]})),
        ("modify", json!({"id":column,"height":3875,"base_offset":50})),
        ("move", json!({"ids":[column],"by":[-250,120]})),
        ("undo", json!({})),
        ("redo", json!({})),
    ];
    let count = edits.len();
    for (cmd, params) in edits {
        kept.run(&mut s, cmd, &params);
        let under = kept.scene.under.as_ref().unwrap();
        assert!(!under.reached.contains(&far), "{cmd} {params} reached an unrelated column");
        assert!([wall, door, window].iter().all(|id| under.gone.contains(id)), "the wall and both inserts moved");
    }
    assert_eq!((kept.made.patches, kept.made.whole), (count, 0));

    // An ordinary slab and a straight cross member overlap the swept
    // bounds but neither joins a beam curved in elevation.
    let mut s = house();
    s.script(
        r#"beam {"points":[[4000,1600],[4000,4600]],"offset":600}
        beam {"points":[[1800,3000],[6200,3000]],"offset":0,"rise":650,"tangent_segments":48}"#,
    )
    .unwrap();
    let beams = of(&s, "beam");
    let (cross, arch, floor) = (beams[0], beams[1], of(&s, "floor")[0]);
    let mut kept = Kept::of(&s);
    kept.run(&mut s, "modify", &json!({"id":arch,"rise":810}));
    let reach = &kept.scene.under.as_ref().unwrap().reached;
    assert!(reach.contains(&arch) && !reach.contains(&cross) && !reach.contains(&floor));
    kept.run(&mut s, "undo", &json!({}));
    kept.run(&mut s, "redo", &json!({}));

    // The edit must still propagate into a lower priority wall seat.
    s.script(
        r#"material {"name":"Masonry bed","building":{"priority":250}}
        material {"name":"Precast lintel","building":{"priority":720}}
        type {"category":"wall","name":"Pier","layers":[{"function":"structure","thickness":300,"material":"Masonry bed"}]}
        type {"category":"beam","name":"Lintel","width":250,"depth":180,"material":"Precast lintel"}
        wall {"type":"Pier","points":[[4000,13000],[4000,15000]],"height":3200,"location":"center"}
        beam {"type":"Lintel","points":[[1800,14000],[6200,14000]],"offset":1300,"rise":600}"#,
    )
    .unwrap();
    let pier = *of(&s, "wall").last().unwrap();
    let lintel = *of(&s, "beam").last().unwrap();
    let mut kept = Kept::of(&s);
    kept.run(&mut s, "modify", &json!({"id":lintel,"rise":850}));
    assert!(kept.scene.under.as_ref().unwrap().reached.contains(&pier));
}

#[test]
fn moving_and_resizing_one_window_reuses_the_other_inserts_in_its_wall() {
    let mut s = house();
    let wall = s.execute("wall", &json!({"points":[[0,12000],[32000,12000]],"height":3500})).unwrap()["ids"][0].as_u64().unwrap();
    let mut windows = Vec::new();
    for i in 0..15 {
        let placed = s
            .execute(
                "object_place",
                &json!({"object":"oas.transom-window","variant":"1500 × 1700","wall":wall,"offset":1400 + 2000 * i,"sill":800}),
            )
            .unwrap();
        windows.push(placed["id"].as_u64().unwrap());
    }
    let id = windows[0];
    let mut kept = Kept::of(&s);
    let base = Arc::clone(&kept.mesh);
    for (cmd, edit) in [
        ("modify", json!({"id":id,"offset":1300})),
        ("object_edit", json!({"id":id,"jamb":"start","values":{"Width":1650}})),
        ("object_edit", json!({"id":id,"values":{"Height":1850}})),
        ("undo", json!({})),
        ("redo", json!({})),
    ] {
        kept.run(&mut s, cmd, &edit);
        let under = kept.scene.under.as_ref().unwrap();
        assert!(under.gone.contains(&id) && under.gone.contains(&wall));
        assert!(windows[1..].iter().all(|other| !under.reached.contains(other)));
        assert!(Arc::ptr_eq(&base, &kept.mesh.under.as_ref().unwrap().mesh));
    }
    // Changing the wall itself must still reposition its windows.
    kept.run(&mut s, "move", &json!({"ids":[wall],"by":[0,600]}));
    let under = kept.scene.under.as_ref().unwrap();
    assert!(windows.iter().all(|other| under.gone.contains(other)));
    assert_eq!(kept.made.whole, 0);
}

#[test]
fn temporary_isolation_patches_opening_edits_undo_and_changes_of_visibility() {
    let mut project = house();
    project.execute("filter", &json!({"name": "Glazing", "categories": ["window"]})).unwrap();
    let window = of(&project, "window")[0];
    let columns = of(&project, "column");
    // As the editor does when isolating without a saved default 3D view, apply
    // the same overrides to a new snapshot of the project after every command.
    let isolated = |s: &Session| {
        assert!(s.model.default_3d().is_none());
        let mut view = Session::new();
        view.reset_shared(Arc::clone(&s.model), None);
        view.execute("graphics", &json!({"view": "{3D}", "hide_elements": columns})).unwrap();
        view
    };
    let initial = isolated(&project);
    let mut kept = Kept::of(&initial);
    project.execute("modify", &json!({"id": window, "offset": 2300})).unwrap();
    let edited = isolated(&project);
    let view_guid = |s: &Session| s.model.guid(s.model.default_3d().unwrap());
    assert_ne!(view_guid(&initial), view_guid(&edited));
    kept.follow(&edited, "move the isolated opening");
    assert_eq!(kept.made.patches, 1);
    project.execute("undo", &json!({})).unwrap();
    let mut restored = isolated(&project);
    kept.follow(&restored, "undo while the patch is on screen");
    assert_eq!(kept.made.whole, 0);
    // Undo must also work after the previous patch has settled.
    let mut settled = Kept::of(&edited);
    settled.follow(&restored, "undo from a settled scene");
    assert_eq!(settled.made.patches, 1);

    // Visibility alone still changes the mesh and picking in both directions.
    let column = columns[0];
    for (params, show_column, show_window) in [
        (json!({"view": "{3D}", "show_elements": [column]}), true, true),
        (json!({"view": "{3D}", "filters": [{"filter": "Glazing", "hidden": true}]}), true, false),
        (json!({"view": "{3D}", "hide_elements": [column]}), false, false),
        (json!({"view": "{3D}", "filters": []}), false, true),
    ] {
        let mut base = Kept::of(&restored);
        base.run(&mut restored, "graphics", &params);
        assert_eq!(base.made.patches, 1, "{params}");
        let look = Look::of_3d(&restored.model);
        assert_eq!((look.shows(column), look.shows(window)), (show_column, show_window));
    }
}

#[test]
fn a_patch_follows_what_the_view_shows_otherwise() {
    let mut s = house();
    let walls = of(&s, "wall");
    s.execute("graphics", &json!({"view": "{3D}", "elements": {walls[0].to_string(): {"transparency": 40}}})).unwrap();
    let (lo, hi) = Scene::new(&s.model).bounds().unwrap();
    s.execute("section_box", &json!({"min": [lo[0] - 100.0, lo[1] + 900.0, lo[2] - 100.0], "max": [hi[0], hi[1], 2000.0]})).unwrap();
    let mut kept = Kept::of(&s);
    for (cmd, p) in [
        ("move", json!({"ids": [walls[1]], "by": [500, 0]})),
        // Shown otherwise, and made as it was.
        ("graphics", json!({"view": "{3D}", "elements": {walls[2].to_string(): {"transparency": 30}}})),
        ("graphics", json!({"view": "{3D}", "elements": {of(&s, "floor")[0].to_string(): {"hidden": true}}})),
        ("section_box", json!({"min": [lo[0] - 100.0, lo[1] + 1500.0, lo[2] - 100.0], "max": [hi[0], hi[1], 1700.0]})),
        ("modify", json!({"id": walls[0], "height": 3500})),
    ] {
        kept.run(&mut s, cmd, &p);
    }
    assert!(kept.made.patches >= 4, "{:?}", kept.made);
}

#[test]
fn a_material_edit_patches_its_users_and_an_unchanged_scene_is_reused() {
    let mut s = house();
    let mut kept = Kept::of(&s);
    kept.run(&mut s, "material", &json!({"name": "Timber", "color": [200, 40, 40]}));
    assert_eq!((kept.made.patches, kept.made.whole), (1, 0), "only users of Timber need new geometry");
    // Same means returning to the underlying model. The tint is still a
    // patch until the worker has folded it into a new base.
    let scene = Arc::new(kept.scene.update_cancellable(&s.model, &s.model, &|| false).unwrap());
    assert!(matches!(scene.patched(&s.model, &s.model, &|m| Look::of_3d(m), &|| false), Patched::Same), "nothing changed");
    let before = Arc::clone(&s.model);
    s.execute("move", &json!({"ids": [of(&s, "wall")[0]], "by": [0, 10]})).unwrap();
    assert!(matches!(scene.patched(&before, &s.model, &|m| Look::of_3d(m), &|| true), Patched::Cancelled));
}

#[test]
fn random_edits_of_a_tower_are_patches_as_the_whole_scene_and_mesh() {
    let model = openarchistudio_core::sample::tower::small_tower(1).unwrap();
    openarchistudio_test_support::at_once([(1u64, false), (2, true)], |(seed, more)| {
        let mut s = Session::new();
        s.reset(model.clone(), None);
        let mut kept = Kept { step: 4, ..Kept::of(&s) };
        let mut dice = Dice(0x5a5a_0f0f_1234_9876 ^ seed);
        for _ in 0..12 {
            let (cmd, p) = if more { edit_more(&mut s, &mut dice) } else { edit(&mut s, &mut dice) };
            if s.execute(&cmd, &p).is_ok() {
                kept.follow(&s, &format!("seed {seed}: {cmd} {p}"));
            }
        }
        eprintln!("seed {seed}: {:?}", kept.made);
        assert!(kept.made.patches > 2, "{:?}", kept.made);
    });
}

#[test]
fn an_edit_of_a_wall_that_runs_on_into_another_makes_both_again() {
    let mut s = Session::new();
    for (name, priority) in [("Plaster", 100), ("Block", 700), ("Partition block", 600)] {
        s.execute("material", &json!({"name": name, "building": {"priority": priority}})).unwrap();
    }
    for (name, core) in [("Outer", "Block"), ("Inner", "Partition block")] {
        let layers = json!([
            {"function": "structure", "material": core, "thickness": 200},
            {"function": "finish", "material": "Plaster", "thickness": 60}
        ]);
        s.execute("type", &json!({"category": "wall", "name": name, "layers": layers})).unwrap();
    }
    let mut wall = |a: [f64; 2], b: [f64; 2], kind: &str| {
        s.execute("wall", &json!({"points": [a, b], "type": kind, "location": "center"})).unwrap()["ids"][0].as_u64().unwrap() as Id
    };
    for i in 0..40 {
        let y = 20_000.0 + 3000.0 * f64::from(i);
        wall([0.0, y], [6000.0, y], "Outer");
    }
    wall([0.0, 0.0], [6000.0, 0.0], "Outer");
    let stem = wall([3000.0, -3000.0], [3000.0, 0.0], "Inner");
    let mut kept = Kept::of(&s);
    kept.step = 4;
    kept.run(&mut s, "move", &json!({"ids": [stem], "by": [700, 0]}));
    kept.run(&mut s, "move", &json!({"ids": [stem], "by": [0, -900]}));
    kept.run(&mut s, "undo", &json!({}));
    kept.run(&mut s, "modify", &json!({"id": stem, "height": 1500}));
    kept.run(&mut s, "delete", &json!({"ids": [stem]}));
    assert!(kept.made.patches >= 4, "{:?}", kept.made);
}
