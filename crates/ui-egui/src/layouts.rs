//! Project numbering and subset settings for the layout book.
use crate::{
    BimApp,
    lang::t,
    objects::section,
    popup::{Modal, body, footer},
};
use egui::{Context, DragValue, TextEdit, Ui};
use openarchistudio_core::{
    browser::{
        Tree,
        layouts::{Book, Sequence, Subset},
    },
    ids::Guid,
};
use openarchistudio_i18n::msg;
use serde_json::json;

pub(crate) struct Dialog {
    folder: Option<Guid>,
    parent: Option<Guid>,
    new: bool,
    name: String,
    original: String,
    book: Book,
    subset: Subset,
    error: String,
    field: String,
}

pub(crate) fn sequence(ui: &mut Ui, seq: &mut Sequence, key: &str) {
    ui.horizontal_top(|ui| {
        ui.vertical(|ui| {
            ui.set_width(300.);
            ui.horizontal(|ui| {
                ui.label(t(msg!("ID prefix")));
                ui.add(TextEdit::singleline(&mut seq.prefix).desired_width(160.));
            });
            ui.horizontal(|ui| {
                let styles = ["1, 2, 3…", "01, 02, 03…", "001, 002, 003…", "A, B, C…", "a, b, c…"];
                crate::dropdown::sized(ui, key, 128.).selected_text(styles[seq.style.min(4) as usize]).show_ui(ui, |ui| {
                    for (i, s) in styles.iter().enumerate() {
                        ui.selectable_value(&mut seq.style, i as u8, *s);
                    }
                });
                ui.label(t(msg!("Start at")));
                ui.add(DragValue::new(&mut seq.first).range(0..=999999));
            });
        });
        ui.add_space(8.);
        ui.vertical(|ui| {
            ui.weak(t("Preview"));
            ui.label((0..3).map(|i| seq.label(i)).collect::<Vec<_>>().join(", "));
        });
    });
}

pub(crate) fn history(ui: &mut Ui, rows: &mut Vec<[String; 3]>, key: &str, button: &str, number: Option<&Sequence>) {
    let mut remove = None;
    egui::ScrollArea::vertical().id_salt(key).max_height(122.).show(ui, |ui| {
        egui::Grid::new(key).striped(true).min_col_width(20.).spacing(egui::vec2(6., 4.)).show(ui, |ui| {
            for (width, title) in [(72., "ID"), (214., t("Name")), (125., t(msg!("Issue date")))] {
                ui.add_sized([width, 22.], egui::Label::new(egui::RichText::new(title).strong()).truncate());
            }
            ui.end_row();
            for (i, row) in rows.iter_mut().enumerate() {
                if let Some(seq) = number {
                    ui.label(seq.label(i));
                } else {
                    ui.add_sized([72., 22.], TextEdit::singleline(&mut row[0]));
                }
                ui.add_sized([214., 22.], TextEdit::singleline(&mut row[1]));
                ui.add_sized([125., 22.], TextEdit::singleline(&mut row[2]));
                if ui.small_button("×").on_hover_text(t("Remove")).clicked() {
                    remove = Some(i);
                }
                ui.end_row();
            }
        });
    });
    if let Some(i) = remove {
        rows.remove(i);
    }
    if ui.button(t(button)).clicked() {
        rows.push([(rows.len() + 1).to_string(), String::new(), String::new()]);
    }
}
pub(crate) fn fields(book: &Book) -> Vec<String> {
    [msg!("Status"), msg!("Status code"), msg!("Comment"), msg!("Changed by"), msg!("Checked by"), msg!("Approved by")]
        .into_iter()
        .map(str::to_string)
        .chain(book.fields.iter().cloned())
        .collect()
}

impl BimApp {
    pub(crate) fn layout_organization(&mut self, folder: Option<Guid>, new: bool) {
        let org = &self.session.model.browser;
        let found = folder.and_then(|g| org.find(g)).and_then(|(tree, path)| org.at(tree, &path));
        let original = if new { String::new() } else { found.map(|f| f.name.clone()).unwrap_or_default() };
        self.ac.book = Some(Dialog {
            folder: if new { None } else { folder },
            parent: folder,
            new,
            name: original.clone(),
            original,
            book: org.book.clone(),
            subset: if new { Subset::default() } else { found.and_then(|f| f.subset.clone()).unwrap_or_default() },
            error: String::new(),
            field: String::new(),
        });
    }

    pub(crate) fn layout_organization_window(&mut self, ctx: &Context) {
        let Some(mut d) = self.ac.book.take() else { return };
        let subset = d.folder.is_some() || d.new;
        let title = t(if d.new {
            msg!("New subset")
        } else if subset {
            msg!("Subset settings")
        } else {
            msg!("Layout book settings")
        });
        let (mut apply, mut cancel, mut schema) = (false, false, None);
        let popup = Modal::new(egui::Id::new("layout-book-options"), title).width(532.).show(ctx, |ui| {
            body(ui, |ui| {
                if subset {
                    let s = &mut d.subset;
                    section(ui, msg!("Subset identification"), true, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(t("Name"));
                            ui.add(TextEdit::singleline(&mut d.name).desired_width(338.));
                        });
                        ui.checkbox(&mut s.excluded, t(msg!("Exclude from the ID sequence")));
                        let mut custom = s.custom_id.is_some();
                        ui.horizontal(|ui| {
                            ui.radio_value(&mut custom, false, t(msg!("Automatic ID")));
                            ui.radio_value(&mut custom, true, t(msg!("Custom ID")));
                            if custom {
                                ui.add(TextEdit::singleline(s.custom_id.get_or_insert_with(String::new)).desired_width(120.));
                            } else {
                                s.custom_id = None;
                            }
                        });
                    });
                    section(ui, msg!("IDs of items in this subset"), true, |ui| {
                        ui.radio_value(&mut s.separate, false, t(msg!("Continue numbering from the parent")));
                        ui.radio_value(&mut s.separate, true, t(msg!("Custom numbering")));
                        ui.add_enabled_ui(s.separate, |ui| {
                            ui.checkbox(&mut s.include_parent, t(msg!("Include parent ID")));
                            sequence(ui, &mut s.ids, "subset-format");
                        });
                        if d.book.linear {
                            ui.weak(t(msg!("Linear numbering is active in the layout book.")));
                        }
                    });
                } else {
                    let b = &mut d.book;
                    section(ui, msg!("IDs of items in this book"), true, |ui| {
                        ui.radio_value(&mut b.linear, false, t(msg!("Hierarchy by subsets")));
                        ui.radio_value(&mut b.linear, true, t(msg!("Linear layout order")));
                        sequence(ui, &mut b.ids, "book-format");
                    });
                    section(ui, msg!("Issue history"), true, |ui| {
                        history(ui, &mut b.issues, "book-issues", msg!("New issue"), None);
                    });
                    section(ui, msg!("Change numbering"), true, |ui| {
                        ui.radio_value(&mut b.by_revision, false, t(msg!("Use change ID")));
                        ui.radio_value(&mut b.by_revision, true, t(msg!("Number by revision")));
                        if b.by_revision {
                            sequence(ui, &mut b.changes, "rev-format");
                        }
                    });
                    section(ui, msg!("Layout information scheme"), true, |ui| {
                        let mut remove = None;
                        egui::ScrollArea::vertical().id_salt("fields-list").max_height(165.).show(ui, |ui| {
                            for (i, label) in fields(b).iter().enumerate() {
                                ui.horizontal(|ui| {
                                    ui.add(egui::Label::new(t(label)).truncate()).on_hover_text(t(label));
                                    if i >= 6 && ui.small_button(t("Delete")).clicked() {
                                        remove = Some(i - 6);
                                    }
                                });
                            }
                        });
                        if let Some(i) = remove {
                            b.fields.remove(i);
                        }
                        ui.horizontal_wrapped(|ui| {
                            ui.add(TextEdit::singleline(&mut d.field).desired_width(153.).hint_text(t("Name")));
                            let name = d.field.trim();
                            if ui
                                .add_enabled(!name.is_empty() && !fields(b).iter().any(|k| t(k) == name), egui::Button::new(t("New")))
                                .clicked()
                            {
                                b.fields.push(name.into());
                                d.field.clear();
                            }
                            if ui.button(t("Import…")).clicked() {
                                schema = Some(false);
                            }
                            if ui.button(t("Export…")).clicked() {
                                schema = Some(true);
                            }
                        });
                    });
                }
                if !d.error.is_empty() {
                    ui.colored_label(crate::pal().error, &d.error);
                }
            });
            footer(ui, |ui| {
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    apply = ui
                        .add_enabled(!subset || !d.name.trim().is_empty(), egui::Button::new(t("OK")).min_size(egui::vec2(90., 24.)))
                        .clicked();
                    cancel = ui.add_sized([90., 24.], egui::Button::new(t("Cancel"))).clicked();
                });
            });
        });
        if cancel || popup.should_close() {
            return;
        }
        if let Some(save) = schema {
            self.ask_file(
                ctx,
                rfd::AsyncFileDialog::new().add_filter("JSON", &["json"]).set_file_name("layout-fields.json"),
                save,
                move |app, path| {
                    if let Some(d) = app.ac.book.as_mut() {
                        let result = (|| -> Result<(), String> {
                            if save {
                                std::fs::write(path, serde_json::to_string_pretty(&d.book.fields).map_err(|e| e.to_string())?)
                                    .map_err(|e| e.to_string())?;
                            } else {
                                let data = std::fs::read_to_string(path).map_err(|e| e.to_string())?;
                                for label in serde_json::from_str::<Vec<String>>(&data).map_err(|e| e.to_string())? {
                                    if !label.trim().is_empty() && !fields(&d.book).contains(&label) {
                                        d.book.fields.push(label);
                                    }
                                }
                            }
                            Ok(())
                        })();
                        d.error = result.err().unwrap_or_default();
                    }
                },
            );
        }
        if apply {
            let result = (|| -> Result<(), String> {
                if !subset {
                    self.exec("layout_settings", &json!({"book":d.book}))?;
                    return Ok(());
                }
                let name = d.name.trim();
                if d.new {
                    let reply = self.exec("browser_folder", &json!({"tree":"sheets","name":name,"in":d.parent}))?;
                    let path: Vec<_> = reply["folder"].as_str().unwrap_or_default().split('/').collect();
                    let org = &self.session.model.browser;
                    d.folder = org.find_path(Tree::Sheets, &path).and_then(|p| org.at(Tree::Sheets, &p)).map(|f| f.guid);
                    d.new = false;
                    d.original = name.into();
                    self.browser_reveal = Some(name.to_string());
                    self.browser_scroll = true;
                }
                let id = d.folder.ok_or_else(|| t(msg!("Subset")).to_string())?;
                let mut cmds = Vec::new();
                if name != d.original {
                    cmds.push(("browser_folder", json!({"folder":id,"rename":name})));
                }
                cmds.push(("layout_settings", json!({"folder":id,"subset":d.subset})));
                self.exec_batch(title, &cmds)?;
                Ok(())
            })();
            match result {
                Ok(()) => return,
                Err(e) => d.error = e,
            }
        }
        self.ac.book = Some(d);
    }
}
