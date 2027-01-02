//! Cross-section of a straight wall or a profiled beam. The draft stays in the type
//! dialog until Apply, so edits to all of its contours are a single command.
use crate::lang::t;
use crate::style::pal;
use egui::{Color32, Rect, Shape, Stroke, Ui, pos2, vec2};
use openarchistudio_core::geom::{self, P2};
use openarchistudio_core::model::Model;
use openarchistudio_core::wall_section::{Section, Skin};

#[derive(Clone, Debug)]
pub(crate) struct Draft {
    pub section: Option<Section>,
    skin: usize,
    vertex: usize,
    initial_width: f64,
    initial_material: Option<String>,
    beam: Option<(Vec<P2>, bool)>,
}

fn rectangle(x: f64, width: f64, height: f64, material: Option<String>) -> Skin {
    Skin { material, exterior_edges: None, outline: vec![P2(x, 0.), P2(x + width, 0.), P2(x + width, height), P2(x, height)] }
}

/// A split gives both halves their old role. When removing a corner,
/// keep the merged edge selected if either of its halves was selected.
fn split_edge(skin: &mut Skin, vertex: usize) {
    let r = &mut skin.outline;
    let p = (r[vertex] + r[(vertex + 1) % r.len()]) * 0.5;
    let edge = vertex + 1;
    r.insert(edge, p);
    if let Some(selected) = &mut skin.exterior_edges {
        let extend = selected.contains(&edge);
        *selected = selected.iter().map(|&i| if i > edge { i + 1 } else { i }).collect();
        if extend {
            selected.insert(edge + 1);
        }
    }
}

fn remove_corner(skin: &mut Skin, vertex: usize) {
    skin.outline.remove(vertex);
    if let Some(selected) = &mut skin.exterior_edges {
        *selected = selected
            .iter()
            .map(|&i| {
                if vertex == 0 && i == 1 {
                    skin.outline.len()
                } else if i > vertex {
                    i - 1
                } else {
                    i
                }
            })
            .collect();
    }
}

fn choose_exterior(skin: &mut Skin, vertex: usize, enabled: bool) {
    let mut edges = skin.exterior_edges.take().unwrap_or_else(|| skin.automatic_exterior());
    if enabled {
        edges.insert(vertex + 1);
    } else {
        edges.remove(&(vertex + 1));
    }
    skin.exterior_edges = Some(edges);
}

impl Draft {
    pub fn new(model: &Model, name: &str) -> Self {
        let ty = model.types.wall.get(name);
        Self {
            section: ty.and_then(|t| t.wall_section.clone()),
            skin: 0,
            vertex: 0,
            initial_width: ty.map_or(200., |t| t.thickness),
            initial_material: ty.and_then(|t| t.layers.first()).map(|l| l.material.clone()),
            beam: None,
        }
    }

    pub fn beam(model: &Model, name: &str) -> Option<Self> {
        let ty = model.types.runs.get("beam")?.get(name)?;
        let profile = ty.profile.as_ref().filter(|p| p.shape == openarchistudio_core::profiles::Shape::Outline)?;
        let outline = profile.rings(ty.width, ty.depth).pop()?;
        Some(Self {
            section: Some(Section {
                name: name.to_owned(),
                skins: vec![Skin { outline: outline.clone(), material: Some(ty.material.clone()), exterior_edges: None }],
            }),
            skin: 0,
            vertex: 0,
            initial_width: ty.width,
            initial_material: None,
            beam: Some((outline, profile.turned)),
        })
    }

    /// Keep a type's turn separate from the points being edited in place.
    pub fn changed_outline(&self) -> Option<Vec<P2>> {
        let (original, turned) = self.beam.as_ref()?;
        let now = &self.section.as_ref()?.skins.first()?.outline;
        (original != now).then(|| now.iter().map(|&p| if *turned { p * -1. } else { p }).collect())
    }

    pub fn show(&mut self, ui: &mut Ui, model: &Model, materials: &[String]) {
        let mut on = self.section.is_some();
        if ui.checkbox(&mut on, t("Profile")).changed() {
            self.section = on.then(|| Section {
                name: t("Profile").to_string(),
                skins: vec![rectangle(0., self.initial_width, 3000., self.initial_material.clone())],
            });
            self.skin = 0;
            self.vertex = 0;
        }
        let Some(section) = &mut self.section else { return };
        ui.horizontal(|ui| {
            ui.label(t("Name"));
            ui.text_edit_singleline(&mut section.name);
            let mut k = self.skin + 1;
            if ui.add(egui::DragValue::new(&mut k).range(1..=section.skins.len())).changed() {
                self.skin = k - 1;
                self.vertex = 0;
            }
            ui.label(format!("/ {}", section.skins.len()));
            if ui.add_enabled(section.skins.len() < 128, egui::Button::new("+")).on_hover_text(t("Add")).clicked() {
                let edge = section.skins.iter().flat_map(|s| &s.outline).map(|p| p.0).fold(f64::NEG_INFINITY, f64::max);
                self.skin = section.skins.len();
                section.skins.push(rectangle(edge, 50., 3000., None));
                self.vertex = 0;
            }
            if ui.add_enabled(section.skins.len() > 1, egui::Button::new("−")).on_hover_text(t("Remove")).clicked() {
                section.skins.remove(self.skin);
                self.skin = self.skin.min(section.skins.len() - 1);
                self.vertex = 0;
            }
        });
        self.points(ui, model, Some(materials));
    }

    /// The beam has one contour. Its material belongs to the whole type.
    pub fn show_beam(&mut self, ui: &mut Ui, model: &Model, material: &str) {
        if let Some(skin) = self.section.as_mut().and_then(|s| s.skins.first_mut()) {
            skin.material = Some(material.to_owned());
        }
        self.points(ui, model, None);
    }

    fn points(&mut self, ui: &mut Ui, model: &Model, materials: Option<&[String]>) {
        let Some(section) = &mut self.section else { return };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 184.), egui::Sense::click_and_drag());
        let (centre, scale) = paint(ui, rect, model, section, Some((self.skin, self.vertex)));
        if (response.clicked() || response.drag_started())
            && let Some(cursor) = response.interact_pointer_pos()
        {
            let mut best = f32::INFINITY;
            for (i, skin) in section.skins.iter().enumerate() {
                for (j, &p) in skin.outline.iter().enumerate() {
                    let dist = (centre + vec2(p.0 as f32, -p.1 as f32) * scale).distance_sq(cursor);
                    if dist < best {
                        self.skin = i;
                        self.vertex = j;
                        best = dist;
                    }
                }
            }
        }
        let skin = &mut section.skins[self.skin];
        if let Some(materials) = materials {
            ui.horizontal(|ui| {
                ui.label(t("Material"));
                crate::dropdown::sized(ui, "section-material", (ui.available_width() - 10.).max(60.))
                    .selected_text(skin.material.as_deref().unwrap_or("—"))
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut skin.material, None, "—");
                        for name in materials {
                            ui.selectable_value(&mut skin.material, Some(name.clone()), name);
                        }
                    });
            });
        }
        ui.horizontal(|ui| {
            ui.label(t("Point"));
            let len = skin.outline.len();
            let mut j = self.vertex + 1;
            if ui.add(egui::DragValue::new(&mut j).range(1..=len)).changed() {
                self.vertex = j - 1;
            }
            ui.label(format!("/ {len}"));
            if ui.add_enabled(materials.is_some() || len < 512, egui::Button::new("+")).on_hover_text(t("Insert")).clicked() {
                split_edge(skin, self.vertex);
                self.vertex += 1;
            }
            if ui.add_enabled(skin.outline.len() > 3, egui::Button::new("−")).on_hover_text(t("Remove")).clicked() {
                remove_corner(skin, self.vertex);
                self.vertex = self.vertex.min(skin.outline.len() - 1);
            }
            let p = &mut skin.outline[self.vertex];
            if response.dragged() {
                let delta = response.drag_delta() / scale;
                p.0 += f64::from(delta.x);
                p.1 -= f64::from(delta.y);
            }
            for (axis, v) in [("X", &mut p.0), ("Z", &mut p.1)] {
                ui.label(axis);
                ui.add(egui::DragValue::new(v).speed(1.).range(-1e6..=1e6).max_decimals(3).suffix(" mm"));
            }
        });
        if materials.is_some() {
            ui.horizontal(|ui| {
                let edge = self.vertex + 1;
                ui.label(format!("{edge} → {}", edge % skin.outline.len() + 1));
                let mut selected =
                    skin.exterior_edges.as_ref().map_or_else(|| skin.automatic_exterior().contains(&edge), |s| s.contains(&edge));
                if ui.checkbox(&mut selected, t("Exterior face")).changed() {
                    choose_exterior(skin, self.vertex, selected);
                }
                if ui.add_enabled(skin.exterior_edges.is_some(), egui::Button::new(t("Automatic"))).clicked() {
                    skin.exterior_edges = None;
                }
            });
        }
    }
}

pub fn paint(ui: &Ui, rect: Rect, model: &Model, section: &Section, selected: Option<(usize, usize)>) -> (egui::Pos2, f32) {
    let painter = ui.painter_at(rect);
    painter.rect_filled(rect, 0., pal().surface);
    let mut bounds = Rect::NOTHING;
    let flat = |p: P2| pos2(p.0 as f32, -p.1 as f32);
    for &p in section.skins.iter().flat_map(|s| &s.outline) {
        bounds.extend_with(flat(p));
    }
    let picture = rect.shrink(if selected.is_some() { 10. } else { 1. });
    let scale = (picture.width() / bounds.width().max(0.1)).min(picture.height() / bounds.height().max(0.1)).max(1e-6);
    let centre = picture.center() - bounds.center().to_vec2() * scale;
    for (i, s) in section.skins.iter().enumerate() {
        let points: Vec<_> = s.outline.iter().map(|&p| centre + flat(p).to_vec2() * scale).collect();
        let fill = s.material.as_ref().and_then(|n| model.materials.get(n)).map_or(pal().select_fill, |mat| {
            let [r, g, b] = mat.color;
            Color32::from_rgb(r, g, b)
        });
        // Thin skins contain very acute triangles. Antialias only the
        // final outline, never the interior edges of the triangulation.
        let mut mesh = egui::Mesh::default();
        for &p in &points {
            mesh.colored_vertex(p, fill);
        }
        for [a, b, c] in geom::triangulate(&s.outline) {
            mesh.add_triangle(a as u32, b as u32, c as u32);
        }
        painter.add(Shape::mesh(mesh));
        if let Some((k, v)) = selected
            && k == i
        {
            painter.line_segment([points[v], points[(v + 1) % points.len()]], Stroke::new(4., pal().accent));
            for (j, &p) in points.iter().enumerate() {
                painter.circle_filled(p, if v == j { 4.5 } else { 2. }, if v == j { pal().accent } else { pal().text });
            }
        }
        painter.add(Shape::closed_line(
            points,
            Stroke::new(1., if selected.is_some_and(|(k, _)| k == i) { pal().accent } else { pal().muted }),
        ));
    }
    (centre, scale)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn wall_section_exterior_selection_tracks_the_edited_corner() {
        let mut skin = rectangle(0., 250., 800., None);
        choose_exterior(&mut skin, 1, false);
        assert_eq!(skin.exterior_edges, Some(BTreeSet::new()));
        choose_exterior(&mut skin, 3, true);
        split_edge(&mut skin, 3);
        assert_eq!(skin.exterior_edges, Some(BTreeSet::from([4, 5])));
        remove_corner(&mut skin, 0);
        assert_eq!(skin.exterior_edges, Some(BTreeSet::from([3, 4])));
        remove_corner(&mut skin, 3);
        assert_eq!(skin.exterior_edges, Some(BTreeSet::from([3])));
        skin.exterior_edges = None;
        split_edge(&mut skin, 1);
        assert_eq!(skin.exterior_edges, None);
    }
}
