//! Project transfer sets. The picked sample stays complete when the active set changes.
use std::collections::BTreeSet;

use egui::{Context, Id, Ui, vec2};
use openarchistudio_core::transfer::{Group, Set, Sets, validate_sets};
use openarchistudio_i18n::msg;
use serde::{Deserialize, Serialize};
use serde_json::json;

use super::Held;
use crate::lang::t;
use crate::popup::Modal;
use crate::style::pal;
use crate::{BimApp, Status};

fn name(key: &str) -> &str {
    match key {
        "all" => t(msg!("All settings")),
        "keep_dimensions" => t(msg!("Keep height and placement")),
        "appearance" => t(msg!("Appearance only")),
        "properties" => t(msg!("Properties only")),
        _ => key,
    }
}

fn label(group: Group) -> &'static str {
    t(match group {
        Group::Type => msg!("Type, object and variant"),
        Group::Height => msg!("Height and top link"),
        Group::Elevation => msg!("Elevation and sill height"),
        Group::Reference => msg!("Reference line, alignment and slant"),
        Group::Appearance => msg!("Pens, lines, fills, surfaces and text"),
        Group::Properties => msg!("Properties and object inputs"),
        Group::Layer => msg!("Layer"),
        Group::Surround => msg!("Opening Surround"),
        Group::Construction => msg!("Construction and systems"),
    })
}

pub(crate) struct Editor {
    sets: Sets,
    selected: String,
    draft: String,
    tool: String,
    error: String,
}

#[derive(Serialize, Deserialize)]
#[serde(rename = "OpenArchiStudioTransferSets", deny_unknown_fields)]
struct Document {
    #[serde(rename = "@version")]
    version: u32,
    #[serde(rename = "Set")]
    sets: Vec<Entry>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Entry {
    #[serde(rename = "@name")]
    name: String,
    #[serde(rename = "$text")]
    definition: String,
}

pub(crate) fn encode(sets: &Sets) -> Result<String, String> {
    validate_sets(sets)?;
    let entries = sets
        .iter()
        .map(|(key, set)| Ok(Entry { name: key.clone(), definition: serde_json::to_string(set).map_err(|e| e.to_string())? }))
        .collect::<Result<Vec<_>, String>>()?;
    quick_xml::se::to_string(&Document { version: 1, sets: entries }).map_err(|e| e.to_string())
}

pub(crate) fn decode(xml: &str) -> Result<Sets, String> {
    if xml.len() > 4 * 1024 * 1024 {
        return Err(t(msg!("Transfer set file is too large.")).into());
    }
    let doc: Document = quick_xml::de::from_str(xml).map_err(|e| e.to_string())?;
    if doc.version != 1 {
        return Err(t(msg!("Unknown transfer set format.")).into());
    }
    let mut sets = Sets::new();
    for entry in doc.sets {
        let set = serde_json::from_str(&entry.definition).map_err(|e| e.to_string())?;
        if sets.insert(entry.name, set).is_some() {
            return Err(t(msg!("Duplicate transfer set name.")).into());
        }
    }
    validate_sets(&sets)?;
    Ok(sets)
}

impl Editor {
    fn choose(&mut self, key: &str) {
        self.selected = key.to_owned();
        self.draft = name(key).to_owned();
        self.error.clear();
    }

    fn contents(&mut self, ui: &mut Ui, tools: &BTreeSet<String>) {
        ui.horizontal(|ui| {
            let mut selected = self.selected.clone();
            crate::dropdown::sized(ui, "transfer-edit", 245.).selected_text(name(&selected)).show_ui(ui, |ui| {
                for k in Set::PRESETS.into_iter().chain(self.sets.keys().map(String::as_str)) {
                    ui.selectable_value(&mut selected, k.to_owned(), name(k));
                }
            });
            if selected != self.selected {
                self.choose(&selected)
            }
            if ui.add_enabled(self.sets.contains_key(&self.selected), egui::Button::new(t("Delete"))).clicked() {
                self.sets.remove(&self.selected);
                self.choose("all");
            }
        });
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.draft).desired_width(200.).hint_text(t("Name")));
            let key = self.draft.trim().to_owned();
            let free = !key.is_empty() && !self.sets.contains_key(&key) && !Set::PRESETS.contains(&key.as_str());
            if ui.add_enabled(free, egui::Button::new(t(msg!("Save a copy")))).clicked() {
                let set = Set::named(&self.sets, &self.selected).unwrap_or_default();
                self.sets.insert(key.clone(), set);
                self.choose(&key);
            }
            if ui.add_enabled(free && self.sets.contains_key(&self.selected), egui::Button::new(t("Rename"))).clicked()
                && let Some(set) = self.sets.remove(&self.selected)
            {
                self.sets.insert(key.clone(), set);
                self.choose(&key);
            }
        });
        ui.separator();
        let all = t(msg!("All tools"));
        let shown = if self.tool.is_empty() { all.to_owned() } else { super::kind(&self.tool) };
        crate::dropdown::sized(ui, "transfer-tool", 245.).selected_text(shown).show_ui(ui, |ui| {
            ui.selectable_value(&mut self.tool, String::new(), all);
            for k in tools {
                ui.selectable_value(&mut self.tool, k.clone(), super::kind(k));
            }
        });
        let builtin = !self.sets.contains_key(&self.selected);
        if builtin {
            ui.weak(t(msg!("Save a copy to customize these settings.")));
        }
        let mut preset = Set::named(&self.sets, &self.selected).unwrap_or_default();
        let set = self.sets.get_mut(&self.selected).unwrap_or(&mut preset);
        ui.add_enabled_ui(!builtin, |ui| {
            if !self.tool.is_empty() {
                let mut own = set.tools.contains_key(&self.tool);
                if ui.checkbox(&mut own, t(msg!("Use separate settings for this tool"))).changed() {
                    if own {
                        set.tools.insert(self.tool.clone(), set.omit.clone());
                    } else {
                        set.tools.remove(&self.tool);
                    }
                }
            }
            let enabled = self.tool.is_empty() || set.tools.contains_key(&self.tool);
            let omit = set.tools.get_mut(&self.tool).unwrap_or(&mut set.omit);
            ui.add_enabled_ui(enabled, |ui| {
                for group in Group::ALL {
                    let mut include = !omit.contains(&group);
                    if ui.checkbox(&mut include, label(group)).changed() {
                        if include {
                            omit.remove(&group);
                        } else {
                            omit.insert(group);
                        }
                    }
                }
            });
        });
        ui.weak(t(msg!("Checked settings are injected. Geometry, host, mark and element ID stay with the target.")));
        if !self.error.is_empty() {
            ui.colored_label(pal().error, &self.error);
        }
    }
}

impl Held {
    /// Keep the label still while the pointer travels from the tip to the menu.
    fn show_selector(&mut self, ctx: &Context, sets: &Sets) {
        let at = self.hover.take();
        if let Some(at) = at {
            if self.anchor.is_none_or(|r| !r.expand(58.).contains(at)) && !self.popup {
                let start = at + vec2(23., 17.);
                self.anchor = Some(egui::Rect::from_min_size(start, vec2(160., 26.)));
            }
        } else if !self.popup && !self.anchor.is_some_and(|r| ctx.pointer_hover_pos().is_some_and(|q| r.expand(4.).contains(q))) {
            self.anchor = None;
        }
        let Some(anchor) = self.anchor else { return };
        if self.editor.is_some() {
            self.anchor = None;
            self.popup = false;
            return;
        }
        let response = egui::Area::new(Id::new("transfer-selector"))
            .order(egui::Order::Foreground)
            .movable(false)
            .fixed_pos(anchor.min)
            .show(ctx, |ui| {
                egui::Frame::popup(ui.style()).inner_margin(2.).show(ui, |ui| {
                    self.popup = ui.menu_button(name(&self.set).to_owned(), |ui| self.set_menu(ui, sets)).inner.is_some();
                });
            });
        self.anchor = Some(response.response.rect);
    }

    pub(crate) fn edit(&mut self, sets: &Sets) {
        let mut editor =
            Editor { sets: sets.clone(), selected: String::new(), draft: String::new(), tool: String::new(), error: String::new() };
        editor.choose(&self.set);
        self.editor = Some(editor);
    }

    pub(crate) fn set_menu(&mut self, ui: &mut Ui, sets: &Sets) {
        for k in Set::PRESETS.into_iter().chain(sets.keys().map(String::as_str)) {
            if ui.selectable_label(k == self.set, name(k)).clicked() {
                self.set = k.to_owned();
                ui.close();
            }
        }
        ui.separator();
        if ui.button(t(msg!("Element Transfer Settings"))).clicked() {
            self.edit(sets);
            ui.close();
        }
    }
}

impl BimApp {
    pub(crate) fn transfer_window(&mut self, ctx: &Context) {
        let model = &self.session.model;
        let held = &mut self.ac.transfer;
        if held.project.is_some_and(|uid| uid != model.uid) {
            *held = Held::default();
        }
        held.set = held.active_set(model).to_owned();
        held.show_selector(ctx, &model.types.transfer_sets);
        let Some(mut d) = held.editor.take() else { return };
        let mut tools: BTreeSet<_> = [
            "wall",
            "door",
            "window",
            "column",
            "floor",
            "ceiling",
            "roof",
            "beam",
            "component",
            "morph",
            "text",
            "line",
            "region",
            "pipe",
            "duct",
            "stair",
            "railing",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect();
        tools.extend(model.elements.iter().map(|(_, e)| e.category().to_owned()));
        tools.extend(d.sets.values().flat_map(|s| s.tools.keys().cloned()));
        let (mut apply, mut cancel, mut import, mut export) = (false, false, false, false);
        let response = Modal::new(Id::new("transfer-settings"), t(msg!("Element Transfer Settings"))).width(460.).show(ctx, |ui| {
            d.contents(ui, &tools);
            ui.separator();
            ui.horizontal(|ui| {
                import = ui.button(t("Import")).clicked();
                export = ui.add_enabled(!d.sets.is_empty(), egui::Button::new(t("Export"))).clicked();
                ui.separator();
                apply = ui.button(t("OK")).clicked();
                cancel = ui.button(t("Cancel")).clicked();
            });
        });
        if cancel || response.should_close() {
            return;
        }
        if apply {
            if d.sets == model.types.transfer_sets || self.run("transfer_sets", json!({"sets":d.sets})).is_some() {
                self.ac.transfer.set = d.selected;
                return;
            }
            d.error = self.status.text.clone();
        }
        if export {
            let xml = encode(&d.sets);
            let dialog = rfd::AsyncFileDialog::new().add_filter("XML", &["xml"]).set_file_name("openarchistudio-transfer-sets.xml");
            self.ask_file(ctx, dialog, true, move |app, path| {
                if let Err(text) = xml.and_then(|xml| openarchistudio_core::export::write_file(&path, xml.as_bytes())) {
                    app.status = Status { text, error: true };
                }
            });
        }
        if import {
            let dialog = rfd::AsyncFileDialog::new().add_filter("XML", &["xml"]);
            self.ask_file(ctx, dialog, false, |app, path| {
                let Some(d) = app.ac.transfer.editor.as_mut() else { return };
                let read = || {
                    use std::io::Read;
                    let mut xml = String::new();
                    std::fs::File::open(&path)
                        .and_then(|f| f.take(4 * 1024 * 1024 + 1).read_to_string(&mut xml))
                        .map_err(|e| e.to_string())?;
                    decode(&xml)
                };
                match read() {
                    Ok(sets) => {
                        let mut merged = d.sets.clone();
                        for (key, value) in sets {
                            let mut unique = key.clone();
                            let mut i = 2;
                            while merged.contains_key(&unique) {
                                unique = format!("{key} ({i})");
                                i += 1;
                            }
                            merged.insert(unique, value);
                        }
                        if let Err(e) = validate_sets(&merged) {
                            d.error = e;
                        } else {
                            d.sets = merged;
                            d.error.clear();
                        }
                    }
                    Err(e) => d.error = e,
                }
            });
        }
        self.ac.transfer.editor = Some(d);
    }
}
