//! A big project opened, linked or imported on a thread of its own: the window keeps drawing, a box shows how far the read has
//! got (the core's [`Progress`], stage by stage, the elements counted), and Cancel stops it where the read next checks its memory,
//! the project that was open staying as it was. A file linked or imported is handed, read, to its command
//! ([`Session::ready`]), which runs in the frame as any other. Small files open synchronously.

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::time::{Duration, Instant};

use egui::{Context, Id, ProgressBar, RichText};
use openarchistudio_core::engine::Session;
use openarchistudio_core::files;
use openarchistudio_core::model::Model;
use openarchistudio_core::progress::{CANCELLED, Progress};
use openarchistudio_i18n::msg;
use serde_json::{Value, json};

use crate::lang::{t, tf};
use crate::popup::Modal;
use crate::style::pal;
use crate::{BimApp, Status};

fn count_text(count: u64) -> String {
    let mut digits = count.to_string();
    for i in (1..digits.len()).rev().skip(2).step_by(3) {
        digits.insert(i, '\u{2009}');
    }
    digits
}

/// Files at least this big open on a thread of their own, with the box.
pub(crate) const IN_BACKGROUND: u64 = 16 << 20;
/// Repetitions compress well. Even 10,000 placed tables fit in a 443 KB archive.
/// Use the file metadata so opening a network path never needs a second read to pick the worker.
const ARCH_IN_BACKGROUND: u64 = 256 << 10;
/// IFC files at least this big too: an IFC file takes longer to read for its size than a project (a 5 MB one of a tower's rooms
/// held the window still for 22 seconds).
pub(crate) const IFC_IN_BACKGROUND: u64 = 1 << 20;

/// What the thread hands back: the model read, the path it was read from, and `open`'s reply; or why not.
type Answer = Result<(Arc<Model>, Option<PathBuf>, Value), String>;

/// What a file read on a thread of its own is for.
#[derive(Clone)]
pub(crate) enum Then {
    /// File > Open: it becomes the project, or with `template` a new one from it.
    Open { template: bool },
    /// Link Model: `link`, positioned `by` (`location` for shared coordinates).
    Link { by: &'static str, location: String },
    /// Import IFC or an Archicad project into the current project (`insert`).
    Import,
}

/// Whether the file at `path` is read on a thread of its own, with the box.
pub(crate) fn big(path: &Path) -> bool {
    let limit = match path.extension() {
        Some(e) if e.eq_ignore_ascii_case(openarchistudio_core::files::PROJECT) => ARCH_IN_BACKGROUND,
        Some(e) if e.eq_ignore_ascii_case("ifc") => IFC_IN_BACKGROUND,
        _ => IN_BACKGROUND,
    };
    std::fs::metadata(path).is_ok_and(|m| m.len() >= limit)
}

/// A project being read.
pub(crate) struct Opening {
    then: Then,
    path: PathBuf,
    file: String,
    progress: Arc<Progress>,
    answer: Receiver<Answer>,
    since: Instant,
}

impl BimApp {
    /// Insert into the current project. Opening a project uses the regular project dialog.
    pub(crate) fn import_archicad_dialog(&mut self, ctx: &Context) {
        let dialog = rfd::AsyncFileDialog::new().add_filter("Archicad PLN/PLA", &files::ARCHICAD_PROJECTS);
        self.ask_file(ctx, dialog, false, |app, path| {
            if !files::is_archicad_project(&path) {
                app.status = Status { text: t(msg!("Choose an Archicad .pln or .pla file.")).into(), error: true };
            } else {
                app.read_in_background(&path, Then::Import);
            }
        });
    }

    /// Starts reading the project at `path` on a thread of its own. Whether it started: the project is replaced later, by
    /// [`poll_opening`](Self::poll_opening), and only if the file comes through.
    pub(crate) fn open_in_background(&mut self, path: &Path, template: bool) -> bool {
        let started = self.read_in_background(path, Then::Open { template });
        if started {
            self.card.warm();
        }
        started
    }

    /// Starts reading the file at `path` on a thread of its own, for `then`. Whether it started: what it is for is done later,
    /// by [`poll_opening`](Self::poll_opening), and only if the file comes through.
    pub(crate) fn read_in_background(&mut self, path: &Path, then: Then) -> bool {
        let file = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
        if let Some(job) = &self.opening {
            self.status = Status { text: tf("{} is still being read.", &[&job.file]), error: true };
            return false;
        }
        let progress = Arc::new(Progress::new());
        let (send, answer) = channel();
        let (to, watched, dwg) = (path.to_path_buf(), Arc::clone(&progress), self.session.dwg.clone());
        // Opening and importing an Archicad project both resolve library textures on this worker.
        let (library_reader, project_reader) = (self.session.library_reader, self.session.project_reader);
        let index_dir = self.session.index_dir.clone();
        if files::is_archicad_project(path) && matches!(self.cowork, Some(crate::cowork::Live::Guest(_))) {
            self.status = Status { text: t(msg!("PLN/PLA import requires a local project.")).into(), error: true };
            return false;
        }
        let template = match then {
            Then::Open { template } => template,
            // Keep the conversion notes for an import as well as an open.
            Then::Import if files::is_archicad_project(path) => false,
            // Read as the command reads it (its own links not followed), and handed to it.
            Then::Link { .. } | Then::Import => {
                let spawned = std::thread::Builder::new().name("read".into()).spawn(move || {
                    let read = openarchistudio_core::engine::read_project(&to, Some(watched)).map(|m| (m, None, Value::Null));
                    let _ = send.send(read);
                });
                return self.started(spawned, path, file, then, progress, answer);
            }
        };
        let spawned = std::thread::Builder::new().name("open".into()).spawn(move || {
            let mut s = Session::new();
            let mut phase = crate::bench::phases();
            s.dwg = dwg;
            s.library_reader = library_reader;
            s.project_reader = project_reader;
            // `open` looks there for the scans' indexes the project's paths don't find.
            s.index_dir = index_dir;
            s.progress = Some(watched);
            // The engine runs the command under `catch_unwind` and leaves the scratch session as it was on any failure.
            let read = s
                .execute("open", &json!({"path": to.to_string_lossy(), "as_template": template}))
                .map(|reply| (Arc::clone(&s.model), s.path.clone(), reply));
            phase("open project");
            drop(s);
            let _ = send.send(read);
        });
        self.started(spawned, path, file, then, progress, answer)
    }

    /// The read under way, if its thread started.
    fn started(
        &mut self,
        spawned: std::io::Result<std::thread::JoinHandle<()>>,
        path: &Path,
        file: String,
        then: Then,
        progress: Arc<Progress>,
        answer: Receiver<Answer>,
    ) -> bool {
        if let Err(e) = spawned {
            self.status = Status { text: tf("Couldn't open {}: {}", &[&file, &e.to_string()]), error: true };
            return false;
        }
        self.home.cancel_pictures();
        self.opening = Some(Opening { then, path: path.to_path_buf(), file, progress, answer, since: Instant::now() });
        true
    }

    /// Whether a project is being read.
    pub(crate) fn opening_busy(&self) -> bool {
        self.opening.is_some()
    }

    /// Takes the read's answer when it has come: the project replaces this one, or the status says why not.
    pub(crate) fn poll_opening(&mut self, ctx: &Context) {
        let Some(job) = &self.opening else { return };
        let answer = match job.answer.try_recv() {
            Ok(answer) => answer,
            Err(TryRecvError::Empty) => {
                ctx.request_repaint_after(Duration::from_millis(50));
                return;
            }
            Err(TryRecvError::Disconnected) => Err("the read stopped without an answer".to_string()),
        };
        let Some(Opening { then, path, file, progress, .. }) = self.opening.take() else { return };
        // Cancel can arrive between the worker's last check and this frame.
        let answer = progress.check().and(answer);
        match (answer, then) {
            (Ok((model, at, reply)), Then::Open { .. }) => {
                self.session.reset_shared(model, at);
                if reply["left_out_count"].as_u64().unwrap_or(0) > 0 {
                    self.session.incomplete_source = Some(path.clone());
                }
                if files::is_archicad_project(&path) {
                    self.session.mark_unsaved();
                }
                self.status = Status::default();
                self.opened(&path, &reply);
                self.prepare_default_3d = matches!(self.sheet, crate::Sheet::Plan(_));
                if files::is_archicad_project(&path) {
                    self.open_3d(None);
                    self.status.text = tf("Opened {} as a new project. Save as .arch to keep it.", &[&file]);
                    self.archicad_notes(&reply);
                }
            }
            // The command takes the model read; what it didn't take is let go.
            (Ok((model, _, _)), Then::Link { by, location }) => {
                self.session.ready = Some((path.clone(), model));
                self.link_path_by(&path, by, &location);
                self.session.ready = None;
            }
            (Ok((model, _, reply)), Then::Import) => {
                self.session.ready = Some((path.clone(), model));
                if self.insert_project(&path) {
                    self.archicad_notes(&reply);
                }
                self.session.ready = None;
            }
            (Err(e), _) if e.ends_with(CANCELLED) => {
                self.status = Status { text: tf("Reading {} was cancelled; the project stays as it was.", &[&file]), error: false };
            }
            (Err(e), Then::Open { .. }) => {
                if files::is_archicad_project(&path) {
                    self.status = Status { text: tf("Couldn't read {}: {}", &[&file, &e]), error: true };
                    self.forget_recent_if_gone(&path);
                } else {
                    self.status = Status { text: e, error: true };
                    self.open_failed(&path);
                }
            }
            (Err(e), _) => self.status = Status { text: tf("Couldn't read {}: {}", &[&file, &e]), error: true },
        }
    }

    fn archicad_notes(&mut self, reply: &Value) {
        if let Some(fonts) = reply["compatibility"]["missing_fonts"].as_object() {
            for (name, substitute) in fonts {
                if let Some(face) = substitute.as_str() {
                    self.status.text.push_str(&format!("  {name} → {face}."));
                }
            }
        }
        let witnesses = &reply["compatibility"]["dimensions"]["witnesses"];
        for (count, message) in [
            (&reply["skipped_elements"], msg!("Elements not converted: {}.")),
            (&reply["proxies"], msg!("Objects shown by size only: {}.")),
            (&reply["skipped_drawings"], msg!("Drawings not placed: {}.")),
            (&witnesses["missing_source_element"], msg!("{} dimension points have no source element.")),
            (&witnesses["missing_slab_vertex"], msg!("{} dimension points refer to missing slab vertices.")),
            (&witnesses["unresolved"], msg!("Could not identify the references for {} dimension points.")),
            (&reply["compatibility"]["dimensions"]["retained_segments"], msg!("Review {} dimension labels from broken chains.")),
        ] {
            if let Some(n) = count.as_u64().filter(|n| *n != 0) {
                self.status.text.push(' ');
                self.status.text.push_str(&tf(message, &[&n.to_string()]));
            }
        }
    }

    /// The box over the window while a project is read: its stage, a bar for what is counted, and Cancel.
    pub(crate) fn opening_box(&mut self, ctx: &Context) {
        let Some(job) = &self.opening else { return };
        let progress = job.progress.snapshot();
        let cancelled = job.progress.cancelled();
        let seconds = job.since.elapsed().as_secs();
        let mut cancel = false;
        let (title, doing) = match job.then {
            Then::Open { .. } if files::is_archicad_project(&job.path) => (msg!("Importing"), msg!("Importing {}")),
            Then::Open { .. } => (msg!("Opening"), msg!("Opening {}")),
            Then::Link { .. } => (msg!("Linking"), msg!("Linking {}")),
            Then::Import => (msg!("Importing"), msg!("Importing {}")),
        };
        // A command-line open can start before the main viewport has uploaded its
        // font atlas. Keep progress in that viewport so both paint in one pass.
        Modal::new(Id::new("opening"), t(title)).width(440.0).closable(false).show_embedded(ctx, |ui| {
            crate::popup::body(ui, |ui| {
                ui.add(egui::Label::new(RichText::new(tf(doing, &[&job.file])).strong()).truncate());
                ui.add_space(6.0);
                let stage = if cancelled {
                    msg!("Cancelling…")
                } else if progress.name.is_empty() {
                    msg!("Starting")
                } else {
                    progress.name
                };
                ui.horizontal(|ui| {
                    if cancelled || progress.count.is_none() {
                        ui.spinner();
                    }
                    ui.label(t(stage));
                });
                ui.add_space(4.0);
                let bar = match progress.fraction {
                    Some(f) => ProgressBar::new(f).show_percentage(),
                    None => ProgressBar::new(0.0).animate(true),
                };
                ui.add(bar.desired_width(ui.available_width()));
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    if !cancelled {
                        if let Some((done, total)) = progress.count {
                            ui.strong(format!("{} / {}", count_text(done), count_text(total)));
                        }
                        if let Some((label, count)) = progress.detail {
                            ui.label(RichText::new(tf(label, &[&count_text(count)])).color(pal().muted));
                        }
                    }
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.label(RichText::new(format!("{:02}:{:02}", seconds / 60, seconds % 60)).color(pal().muted));
                    });
                });
            });
            crate::popup::footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Min), |ui| {
                    if ui.add_enabled(!cancelled, egui::Button::new(t("Cancel"))).clicked() {
                        cancel = true;
                    }
                });
            });
        });
        if cancel {
            job.progress.cancel();
        }
        ctx.request_repaint_after(Duration::from_millis(100));
    }
}
