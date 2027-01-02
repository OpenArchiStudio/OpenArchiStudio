//! Opening surrounds in the window: a door's or a window's own and its type's, rows of Properties, and a surround's Type Properties
//! (`openarchistudio_core::surround`).

use std::collections::BTreeSet;

use egui::{Button, Ui, WidgetInfo, WidgetType, vec2};
use openarchistudio_core::model::{Element, Id, Model, Opening};
use openarchistudio_core::surround::{self, MOST_TURNED};
use openarchistudio_core::units::Units;
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

use crate::BimApp;
use crate::lang::{t, tf};
use crate::properties::{TypeDialog, combo};
use crate::typeprops::Table;

/// The groups of a surround's Type Properties.
pub(crate) const GROUPS: [&str; 6] =
    [msg!("Jambs From Outside"), msg!("Jambs From Inside"), msg!("Hole"), msg!("Lintel"), msg!("Outer Sill"), msg!("Inner Sill")];

/// What a row of Properties asks for.
pub(crate) enum Ask {
    /// The openings' own: a name, "" for none, null for their types'.
    Own(Value),
    /// Their types': a name, or null for none.
    OfType(Value),
    /// A surround's Type Properties, or a new one's, which the openings then have.
    Edit(Option<String>),
}

fn openings<'a>(m: &'a Model, ids: &'a [Id]) -> impl Iterator<Item = (&'a Element, &'a Opening)> {
    ids.iter().filter_map(|id| match m.elements.get(*id)? {
        e @ (Element::Door(o) | Element::Window(o)) => Some((e, o)),
        _ => None,
    })
}

/// What they all have, or none where they differ.
fn common<T: Ord>(all: impl Iterator<Item = T>) -> Option<T> {
    let mut all: BTreeSet<T> = all.collect();
    if all.len() == 1 { all.pop_first() } else { None }
}

/// The doors' and windows' `ids` own surround in Properties, or with `of_type` their types'.
pub(crate) fn row(ui: &mut Ui, m: &Model, ids: &[Id], of_type: bool, label: egui::Id) -> Option<Ask> {
    let typed = |(e, o): (&Element, &Opening)| surround::of_type(m, e.category(), o.object.as_deref(), &o.type_name).map(str::to_owned);
    let (none, by_type) = (t("None").to_owned(), t(msg!("By Type")).to_owned());
    let several = || t("Multiple").to_owned();
    let names = m.types.opening_surround.keys().cloned();
    let salt = (ids.first().copied().unwrap_or_default(), if of_type { "surround-of-type" } else { "surround" });
    if of_type {
        let now = common(openings(m, ids).map(typed)).map_or_else(several, |n| n.unwrap_or_else(|| none.clone()));
        let options: Vec<String> = std::iter::once(none.clone()).chain(names).collect();
        let picked = combo(ui, salt, label, &now, &options)?;
        return Some(Ask::OfType(if picked == none { Value::Null } else { json!(picked) }));
    }
    let now = common(openings(m, ids).map(|(_, o)| o.surround.clone())).map_or_else(several, |own| match own {
        None => by_type.clone(),
        Some(n) if n.is_empty() => none.clone(),
        Some(n) => n,
    });
    let options: Vec<String> = [by_type.clone(), none.clone()].into_iter().chain(names).collect();
    let mut asked = None;
    ui.horizontal(|ui| {
        let tall = ui.spacing().interact_size.y;
        let wide = (ui.available_width() - tall - ui.spacing().item_spacing.x).max(40.0);
        if let Some(n) = ui.allocate_ui(vec2(wide, tall), |ui| combo(ui, salt, label, &now, &options)).inner {
            asked = Some(Ask::Own(match n {
                n if n == by_type => Value::Null,
                n if n == none => json!(""),
                n => json!(n),
            }));
        }
        let has = common(openings(m, ids).map(|(e, _)| surround::name_of(m, e).map(str::to_owned))).flatten();
        let about = if has.is_some() { t(msg!("Edit Opening Surround")) } else { t(msg!("New Opening Surround")) };
        let r = ui.add(Button::new("…").min_size(vec2(tall, tall)));
        r.widget_info(|| WidgetInfo::labeled(WidgetType::Button, true, about));
        if r.on_hover_text(about).clicked() {
            asked = Some(Ask::Edit(has));
        }
    });
    asked
}

/// Whether parameter `name` of a window is the switch of its own sill board.
pub(crate) fn is_board(m: &Model, name: &str) -> bool {
    name == "Sill Board" || name == m.language.word("Sill Board")
}

/// The surround whose sill takes the place of window `e`'s own board: the library's is on the inside until the window is turned
/// round.
pub(crate) fn replaced<'a>(m: &'a Model, e: &'a Element) -> Option<&'a str> {
    let Element::Window(o) = e else { return None };
    surround::sill_from(m, e, o.flip_facing)
}

pub(crate) fn sill_note(surround: &str) -> String {
    tf(msg!("The opening surround “{}” makes the sill here, so the window's own sill board isn't used."), &[surround])
}

/// A placed opening's own surround in its Settings.
pub(crate) fn choice(ui: &mut Ui, m: &Model, own: &mut Option<String>) {
    let (none, by_type) = (t("None"), t(msg!("By Type")));
    ui.horizontal(|ui| {
        let label = ui.add_sized([108., 21.], egui::Label::new(t(msg!("Opening Surround"))).wrap());
        let shown = own.as_deref().map_or(by_type, |n| if n.is_empty() { none } else { n }).to_owned();
        let r = egui::ComboBox::from_id_salt("opening-surround").width(117.).truncate().selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(own, None, by_type);
            ui.selectable_value(own, Some(String::new()), none);
            for n in m.types.opening_surround.keys() {
                ui.selectable_value(own, Some(n.clone()), n);
            }
        });
        r.response.labelled_by(label.id);
    });
}

impl BimApp {
    /// Does what a row of Properties asked for openings `ids`.
    pub(crate) fn surround_asked(&mut self, ids: &[Id], ask: Ask) {
        let m = std::sync::Arc::clone(&self.session.model);
        match ask {
            Ask::Own(name) => {
                self.run("modify", json!({"ids": ids, "surround": name}));
            }
            Ask::OfType(name) => {
                let types: BTreeSet<(&str, Option<&str>, &str)> =
                    openings(&m, ids).map(|(e, o)| (e.category(), o.object.as_deref(), o.type_name.as_str())).collect();
                let commands: Vec<(&'static str, Value)> = types
                    .into_iter()
                    .map(|(category, object, ty)| {
                        let p = match object {
                            Some(object) => json!({"object": object, "variant": ty, "surround": name}),
                            None => json!({"category": category, "type": ty, "surround": name}),
                        };
                        ("opening_surround", p)
                    })
                    .collect();
                if let Err(text) = self.exec_batch(t(msg!("Opening Surround")), &commands) {
                    self.status = crate::Status { text, error: true };
                }
            }
            Ask::Edit(Some(name)) => {
                self.type_dialog = Some(TypeDialog::new(&m, "openingsurround", name, Vec::new(), self.show_units));
            }
            Ask::Edit(None) => {
                let base = crate::lang::category("openingsurround", false);
                let free = |n: &String| !m.types.opening_surround.contains_key(n);
                let name = (1..=9999).map(|n| format!("{base} {n}")).find(free).unwrap_or(base);
                self.type_dialog = Some(TypeDialog::new(&m, "openingsurround", name, ids.to_vec(), self.show_units));
            }
        }
    }
}

/// A length typed, or nothing; not typed over, the one it opened with.
#[derive(Clone, Debug, Default, PartialEq)]
struct Length {
    was: Option<f64>,
    shown: String,
    typed: String,
}

impl Length {
    fn new(units: Units, was: Option<f64>) -> Length {
        let shown = was.map_or_else(String::new, |x| units.length(x));
        Length { was, typed: shown.clone(), shown }
    }

    fn read(&self, units: Units, label: &str) -> Result<Option<f64>, String> {
        match self.typed.trim() {
            _ if self.typed == self.shown => Ok(self.was),
            "" => Ok(None),
            s => units.parse(s).map(Some).ok_or_else(|| tf("{}: `{}` is not a length", &[label, s])),
        }
    }
}

/// A surround's Type Properties, as typed.
pub(crate) struct SurroundRows {
    /// From outside and from inside: how many layers turn, how thick each is there, and how far in they go.
    sides: [(String, Vec<Length>, Length); 2],
    lintel: bool,
    material: String,
    /// Its height, its bearing and its depth.
    sizes: [Length; 3],
    head: bool,
    jambs: bool,
    sill_return: bool,
    fixed_hole: bool,
    /// Whether the frame is fixed in a subframe, and its material.
    subframe: bool,
    subframe_material: String,
    /// How much the opening widens inside each side, and whether at once.
    widen: Length,
    straight: bool,
    /// The outer and the inner.
    sills: [SillRows; 2],
}

/// A sill, as typed: whether there is one, its material, and its thickness, overhang, sides and slope.
struct SillRows {
    on: bool,
    material: String,
    sizes: [Length; 3],
    slope: String,
}

impl SillRows {
    fn new(units: Units, s: Option<&surround::Sill>) -> SillRows {
        SillRows {
            on: s.is_some(),
            material: s.map(|s| s.material.clone()).unwrap_or_default(),
            sizes: [s.map(|s| s.thickness), s.map(|s| s.overhang), s.map(|s| s.sides)].map(|v| Length::new(units, v)),
            slope: s.map_or_else(String::new, |s| s.slope.to_string()),
        }
    }

    fn rows(&mut self, tb: &mut Table, label: &str, materials: &[String]) {
        tb.check(label, &mut self.on);
        if !self.on {
            return;
        }
        material_row(tb, &mut self.material, materials);
        let [thickness, overhang, sides] = &mut self.sizes;
        tb.text(t("Thickness"), &mut thickness.typed, "");
        tb.text(t(msg!("Past the Wall Face")), &mut overhang.typed, "0");
        tb.text(t(msg!("Into Each Jamb")), &mut sides.typed, "0");
        tb.text(t(msg!("Slope, %")), &mut self.slope, "0");
    }

    fn params(&self, units: Units) -> Result<Value, String> {
        if !self.on {
            return Ok(Value::Null);
        }
        let [thickness, overhang, sides] = &self.sizes;
        let slope = match self.slope.trim() {
            "" => 0.0,
            s => s.replace(',', ".").parse::<f64>().map_err(|_| tf("{}: `{}` is not a number", &[t(msg!("Slope, %")), s]))?,
        };
        Ok(json!({
            "material": self.material,
            "thickness": needed(thickness, units, t("Thickness"))?,
            "overhang": overhang.read(units, t(msg!("Past the Wall Face")))?.unwrap_or_default(),
            "sides": sides.read(units, t(msg!("Into Each Jamb")))?.unwrap_or_default(),
            "slope": slope,
        }))
    }
}

fn needed(x: &Length, units: Units, label: &str) -> Result<f64, String> {
    x.read(units, label)?.ok_or_else(|| tf("{}: `{}` is not a length", &[label, x.typed.trim()]))
}

fn material_row(tb: &mut Table, material: &mut String, materials: &[String]) {
    let none = t("None").to_owned();
    let options: Vec<String> = std::iter::once(none.clone()).chain(materials.iter().cloned()).collect();
    let mut shown = if material.is_empty() { none.clone() } else { material.clone() };
    tb.pick(t("Material"), &mut shown, &options);
    *material = if shown == none { String::new() } else { shown };
}

impl SurroundRows {
    pub(crate) fn new(m: &Model, name: &str) -> SurroundRows {
        // A new one turns the layer at each face, round the jambs and the head.
        let one = surround::Turned { layers: 1, ..Default::default() };
        let new = || surround::Surround {
            outside: one.clone(),
            inside: one.clone(),
            head: true,
            subframe: Some(surround::Subframe::default()),
            ..Default::default()
        };
        let s = m.types.opening_surround.get(name).cloned().unwrap_or_else(new);
        let side = |x: &surround::Turned| {
            let thick = x.thicknesses.iter().map(|v| Length::new(m.units, *v)).collect();
            (x.layers.to_string(), thick, Length::new(m.units, x.depth))
        };
        let l = s.lintel.as_ref();
        SurroundRows {
            sides: [side(&s.outside), side(&s.inside)],
            lintel: l.is_some(),
            material: l.map(|l| l.material.clone()).unwrap_or_default(),
            head: s.head,
            jambs: !s.omit_jambs,
            sill_return: s.sill_return,
            fixed_hole: s.fixed_hole,
            subframe: s.subframe.is_some(),
            subframe_material: s.subframe.as_ref().map(|f| f.material.clone()).unwrap_or_default(),
            widen: Length::new(m.units, s.inner_reveal.as_ref().map(|r| r.widen)),
            straight: s.inner_reveal.as_ref().is_some_and(|r| r.shape == surround::RevealShape::Straight),
            sills: [&s.outer_sill, &s.inner_sill].map(|s| SillRows::new(m.units, s.as_ref())),
            sizes: [l.map(|l| l.height), l.map(|l| l.bearing), l.and_then(|l| l.depth)].map(|v| Length::new(m.units, v)),
        }
    }

    pub(crate) fn rows(&mut self, tb: &mut Table, group: &str, materials: &[String]) {
        if let Some(side) = GROUPS.iter().take(2).position(|g| *g == group)
            && let Some((count, thick, depth)) = self.sides.get_mut(side)
        {
            tb.text(t(msg!("Layers to Turn")), count, "");
            let n = count.trim().parse::<usize>().unwrap_or_default().min(MOST_TURNED);
            if thick.len() < n {
                thick.resize_with(n, Length::default);
            }
            for (i, x) in thick.iter_mut().take(n).enumerate() {
                tb.text(&tf(msg!("Layer {}: Thickness in the Jamb"), &[&(i + 1).to_string()]), &mut x.typed, t(msg!("As in the wall")));
            }
            if n > 0 {
                tb.text(t(msg!("Depth")), &mut depth.typed, t(msg!("Up to the frame")));
            }
        }
        if GROUPS.get(1) == Some(&group) {
            tb.text(t(msg!("Widen Each Side")), &mut self.widen.typed, "0");
            let shapes = [t(msg!("Splayed")).to_owned(), t(msg!("Straight, behind the frame")).to_owned()];
            let mut shown = shapes.get(usize::from(self.straight)).cloned().unwrap_or_default();
            tb.pick(t(msg!("Widening")), &mut shown, &shapes);
            self.straight = shapes.get(1) == Some(&shown);
        }
        if GROUPS.get(2) == Some(&group) {
            tb.check(t(msg!("Turn at the Jambs")), &mut self.jambs);
            tb.check(t(msg!("Turn Under the Head")), &mut self.head);
            tb.check(t(msg!("Turn at the Sill")), &mut self.sill_return);
            let given = [t(msg!("The opening: the hole grows")).to_owned(), t(msg!("The masonry hole: the opening shrinks")).to_owned()];
            let mut shown = given.get(usize::from(self.fixed_hole)).cloned().unwrap_or_default();
            tb.pick(t(msg!("Size Given Is Of")), &mut shown, &given);
            self.fixed_hole = given.get(1) == Some(&shown);
            tb.check(t(msg!("Subframe Behind the Frame")), &mut self.subframe);
            if self.subframe {
                material_row(tb, &mut self.subframe_material, materials);
            }
        }
        for (i, (sill, label)) in self.sills.iter_mut().zip([t(msg!("Outer Sill")), t(msg!("Inner Sill"))]).enumerate() {
            if GROUPS.get(4 + i) == Some(&group) {
                sill.rows(tb, label, materials);
            }
        }
        if GROUPS.get(3) == Some(&group) {
            tb.check(t(msg!("Lintel")), &mut self.lintel);
            if !self.lintel {
                return;
            }
            material_row(tb, &mut self.material, materials);
            let [height, bearing, depth] = &mut self.sizes;
            tb.text(t("Height"), &mut height.typed, "");
            tb.text(t(msg!("Bearing Each Side")), &mut bearing.typed, "");
            tb.text(t(msg!("Depth")), &mut depth.typed, t(msg!("The whole core")));
        }
    }

    /// The surround as the `type` command takes it, or why what was typed can't be.
    pub(crate) fn params(&self, p: &mut Value, units: Units) -> Result<(), String> {
        for (key, (count, thick, depth)) in ["outside", "inside"].into_iter().zip(&self.sides) {
            let layers: usize = match count.trim() {
                "" => 0,
                s => s.parse().map_err(|_| tf("{}: `{}` is not a whole number", &[t(msg!("Layers to Turn")), s]))?,
            };
            let label = t("Thickness");
            let mut each = thick.iter().take(layers).map(|x| x.read(units, label)).collect::<Result<Vec<_>, _>>()?;
            while each.last().is_some_and(Option::is_none) {
                each.pop();
            }
            p[key] = json!({"layers": layers, "thicknesses": each, "depth": depth.read(units, t(msg!("Depth")))?});
        }
        p["omit_jambs"] = json!(!self.jambs);
        p["sill_return"] = json!(self.sill_return);
        p["inner_reveal"] = match self.widen.read(units, t(msg!("Widen Each Side")))?.filter(|x| *x != 0.0) {
            Some(x) => json!({"widen": x, "shape": if self.straight { "straight" } else { "splayed" }}),
            None => Value::Null,
        };
        (p["head"], p["fixed_hole"]) = (json!(self.head), json!(self.fixed_hole));
        p["subframe"] = if self.subframe { json!({"material": self.subframe_material}) } else { Value::Null };
        for (key, sill) in ["outer_sill", "inner_sill"].into_iter().zip(&self.sills) {
            p[key] = sill.params(units)?;
        }
        p["lintel"] = if self.lintel {
            let [height, bearing, depth] = &self.sizes;
            json!({
                "material": self.material,
                "height": needed(height, units, t("Height"))?,
                "bearing": needed(bearing, units, t(msg!("Bearing Each Side")))?,
                "depth": depth.read(units, t(msg!("Depth")))?,
            })
        } else {
            Value::Null
        };
        Ok(())
    }
}
