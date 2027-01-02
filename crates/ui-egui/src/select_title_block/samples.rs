//! Placed objects reading the library panel. Render the draft with the same
//! local symbols and projected edges as an object in a catalogue.
use crate::{
    lang::t,
    view_worker::{self, Cancel, Latest},
};
use egui::{ColorImage, TextureHandle, Ui, pos2, vec2};
use openarchistudio_core::{
    ids::Guid,
    model::{Element, Id, Model},
    model_options::{Book, Combination, Library},
    render, schedule,
};
use std::{
    collections::{BTreeMap, BTreeSet, VecDeque},
    sync::{Arc, Weak},
};

const VIEWS: [&str; 2] = ["Plan Symbol", "Axonometric Preview"];
const KINDS: [&str; 3] = ["Door", "Window", "Object"];
const W: u32 = 172;
const H: u32 = 96;

// A new draft is sent once per edit, shared by every open library panel.
struct Draft {
    source: Arc<Model>,
    key: Guid,
    set: Combination,
}

struct Job {
    library: String,
    draft: Option<Draft>,
}

type Worker = Latest<Job, Vec<Sample<ColorImage>>>;

#[derive(Default)]
pub(super) struct Samples {
    owner: Weak<Model>,
    version: Option<(Guid, u64)>,
    worker: Option<Worker>,
    active: Option<String>,
    queued: VecDeque<String>,
    ready: BTreeMap<String, Vec<Sample<TextureHandle>>>,
}

impl Drop for Samples {
    fn drop(&mut self) {
        view_worker::let_go(&mut self.worker, None);
    }
}

impl Samples {
    pub(super) fn show(&mut self, ui: &mut Ui, m: &Arc<Model>, key: Guid, set: &Combination, lib: &Library, revision: u64) {
        if lib.guid.is_empty() || cfg!(target_arch = "wasm32") {
            return;
        }
        let library = lib.guid.to_ascii_lowercase();
        let worker = self.worker.get_or_insert_with(|| {
            let mut work = Work::default();
            let ctx = ui.ctx().clone();
            Latest::new(move |job, cancel| work.render(job, cancel), move || ctx.request_repaint())
        });
        let owner = Arc::downgrade(m);
        if !self.owner.ptr_eq(&owner) || self.version != Some((key, revision)) {
            self.owner = owner;
            self.version = Some((key, revision));
            self.ready.clear();
            self.queued.clear();
            self.active = Some(library.clone());
            let draft = Draft { source: Arc::clone(m), key, set: set.clone() };
            worker.request(Job { library: library.clone(), draft: Some(draft) });
        } else if !self.ready.contains_key(&library) && self.active.as_ref() != Some(&library) && !self.queued.contains(&library) {
            self.queued.push_back(library.clone());
        }

        if let Some(active) = &self.active {
            if let Some(result) = worker.take() {
                let samples = result.into_iter().map(|sample| sample.upload(ui.ctx())).collect();
                self.ready.insert(active.clone(), samples);
                self.active = None;
            } else if worker.take_error().is_some() {
                self.ready.insert(active.clone(), Vec::new());
                self.active = None;
            }
        }
        if self.active.is_none()
            && let Some(next) = self.queued.pop_front()
        {
            self.active = Some(next.clone());
            worker.request(Job { library: next, draft: None });
        }
        if let Some(active) = &self.active {
            if worker.start().is_ok() {
                // Retry a saturated shared worker pool even if no job wakes this window.
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(80));
            } else {
                self.ready.insert(active.clone(), Vec::new());
                self.active = None;
            }
        }
        if let Some(samples) = self.ready.get(&library) {
            paint(ui, samples);
        }
    }
}

fn placement(e: &Element) -> Option<(usize, &str)> {
    match e {
        Element::Door(o) => Some((0, o.object.as_deref()?)),
        Element::Window(o) => Some((1, o.object.as_deref()?)),
        Element::Component(c) => Some((2, &c.object)),
        _ => None,
    }
}

#[derive(Default)]
struct Work {
    owner: Weak<Model>,
    readers: BTreeMap<String, Vec<Id>>,
    view: Option<Model>,
}

impl Work {
    fn render(&mut self, job: Job, cancel: &Cancel) -> Option<Vec<Sample<ColorImage>>> {
        if let Some(Draft { source, key, set }) = job.draft {
            self.view = None;
            let owner = Arc::downgrade(&source);
            if !self.owner.ptr_eq(&owner) {
                self.readers = readers(&source, cancel)?;
                self.owner = owner;
            }
            if self.readers.is_empty() {
                return Some(Vec::new());
            }
            // Discard the saved selection before applying the draft. This makes the
            // model reset any derived caches which do not include the view seeds.
            let mut draft = source.as_ref().clone();
            draft.model_options = Book::default();
            draft.model_options.sets.insert(key, set);
            self.view = Some(draft.with_model_options(Some(key)).into_owned());
        }
        let mut samples = Vec::new();
        let Some(ids) = self.readers.get(&job.library) else { return Some(samples) };
        let view = self.view.as_ref()?;
        let set = view.model_options.sets.values().next()?;
        let mut libraries = set.libraries.iter().filter(|l| l.guid.eq_ignore_ascii_case(&job.library));
        let Some(lib) = libraries.next() else { return Some(samples) };
        if libraries.next().is_some() {
            return Some(samples);
        }

        // Prefer a definition reading more of this panel, independently per
        // projection. Do not invent a plan for a 3D-only binding or vice versa.
        let mut fields = BTreeMap::new();
        for field in &lib.fields {
            let valid = field.rows == 0
                && field.columns == 0
                && matches!(field.values.as_slice(),
                [v] if match field.kind.as_str() {
                    "yesno" => v.is_boolean(),
                    "length" | "number" | "angle" | "integer" => v.as_f64().is_some_and(f64::is_finite),
                    _ => false,
                });
            fields.entry(field.name.to_ascii_lowercase()).and_modify(|f| *f = None).or_insert(valid.then_some(field.kind.as_str()));
        }
        let mut best = [[None::<(usize, Id)>; KINDS.len()]; VIEWS.len()];
        for &id in ids {
            if cancel.cancelled() {
                return None;
            }
            let (kind, name) = placement(view.elements.get(id)?)?;
            let mut score = [0usize; 2];
            for binding in view.objects.get(name)?.view_bindings.values().filter_map(openarchistudio_core::object::ViewBinding::library) {
                if !binding.library.eq_ignore_ascii_case(&job.library) {
                    continue;
                }
                if fields.get(&binding.field.to_ascii_lowercase()).copied().flatten() == Some(binding.kind.as_str()) {
                    score[usize::from(!binding.plan)] += 1;
                }
            }
            for (row, n) in best.iter_mut().zip(score) {
                if n > row[kind].map_or(0, |(old, _)| old) {
                    row[kind] = Some((n, id));
                }
            }
        }
        for (role, row) in best.into_iter().enumerate() {
            for (kind, winner) in row.into_iter().enumerate() {
                let Some((_, id)) = winner else { continue };
                if cancel.cancelled() {
                    return None;
                }
                let lines = schedule::preview(view, id, VIEWS[role], W as f32, H as f32);
                if lines.is_empty() {
                    continue;
                }
                let (_, name) = placement(view.elements.get(id)?)?;
                let plot = if lines.len() > 256
                    && let Some(mask) = mask(&lines, cancel)
                {
                    Plot::Dense(mask)
                } else {
                    Plot::Lines(lines)
                };
                samples.push(Sample { role, kind, name: name.to_owned(), plot });
            }
        }
        Some(samples)
    }
}

/// One actual placement per definition suffices. Index once per project
/// snapshot, even when the user edits several fields in quick succession.
fn readers(m: &Model, cancel: &Cancel) -> Option<BTreeMap<String, Vec<Id>>> {
    let mut seen = BTreeSet::new();
    let mut readers = BTreeMap::<String, Vec<Id>>::new();
    for (id, e) in m.elements.iter() {
        if cancel.cancelled() {
            return None;
        }
        let Some((kind, name)) = placement(e) else { continue };
        if !seen.insert((kind, name)) {
            continue;
        }
        let Some(definition) = m.objects.get(name) else { continue };
        for binding in definition.view_bindings.values().filter_map(openarchistudio_core::object::ViewBinding::library) {
            let ids = readers.entry(binding.library.to_ascii_lowercase()).or_default();
            if ids.last() != Some(id) {
                ids.push(*id);
            }
        }
    }
    Some(readers)
}

type Line = [(f32, f32); 2];
enum Plot<T> {
    Lines(Vec<Line>),
    Dense(T),
}
struct Sample<T> {
    role: usize,
    kind: usize,
    name: String,
    plot: Plot<T>,
}

impl Sample<ColorImage> {
    fn upload(self, ctx: &egui::Context) -> Sample<TextureHandle> {
        let Self { role, kind, name, plot } = self;
        let plot = match plot {
            Plot::Lines(lines) => Plot::Lines(lines),
            Plot::Dense(mask) => Plot::Dense(ctx.load_texture("object-option-preview", mask, egui::TextureOptions::LINEAR)),
        };
        Sample { role, kind, name, plot }
    }
}

/// Tessellating a dense projection every frame can cost more than the
/// dialog itself. Cache just coverage so theme changes need no redraw.
fn mask(lines: &[Line], cancel: &Cancel) -> Option<ColorImage> {
    let mut d = render::Drawing::new(render::View { cx: 0., cy: 0., scale: 1., width: W, height: H, angle: 0. });
    for line in lines {
        if cancel.cancelled() {
            return None;
        }
        d.push(render::Prim::Line { pts: line.to_vec(), width: 0.9, color: render::Rgb(0, 0, 0), dash: None, closed: false });
    }
    let mut rgba = render::raster(&d, W * 2, H * 2, 2., (0., 0.), None).ok()?;
    for pixel in rgba.as_chunks_mut::<4>().0 {
        let opacity = 255 - pixel[0];
        pixel.fill(opacity);
    }
    Some(ColorImage::from_rgba_premultiplied([(W * 2) as usize, (H * 2) as usize], &rgba))
}

fn paint(ui: &mut Ui, samples: &[Sample<TextureHandle>]) {
    for (role, title) in VIEWS.iter().enumerate() {
        let row = samples.iter().filter(|sample| sample.role == role);
        let count = row.clone().count() as f32;
        if count == 0. {
            continue;
        }
        let gap = ui.spacing().item_spacing.x;
        let width = ((ui.available_width() - gap * (count - 1.)) / count).clamp(1., W as f32);
        let scale = width / W as f32;
        ui.weak(t(title));
        ui.horizontal(|ui| {
            for sample in row {
                let (cell, response) = ui.allocate_exact_size(vec2(width, H as f32 * scale + 20.), egui::Sense::hover());
                response.on_hover_text(&sample.name);
                if !ui.is_rect_visible(cell) {
                    continue;
                }
                let painter = ui.painter_at(cell);
                let color = ui.visuals().text_color();
                painter.rect_filled(cell, 4., ui.visuals().faint_bg_color);
                let image = egui::Rect::from_min_size(cell.min, vec2(width, H as f32 * scale));
                match &sample.plot {
                    Plot::Lines(lines) => {
                        for line in lines {
                            painter.line_segment(line.map(|(x, y)| image.min + vec2(x, y) * scale), (1., color));
                        }
                    }
                    Plot::Dense(tex) => {
                        painter.image(tex.id(), image, egui::Rect::from_min_max(pos2(0., 0.), pos2(1., 1.)), color);
                    }
                }
                painter.text(
                    cell.center_bottom() - vec2(0., 10.),
                    egui::Align2::CENTER_CENTER,
                    t(KINDS[sample.kind]),
                    egui::TextStyle::Small.resolve(ui.style()),
                    color,
                );
            }
        });
    }
}
