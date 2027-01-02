//! The Shell tool's Options Bar and the shell its clicks draw; how they make one is the core's (`shells::tool`).
use egui::{TextEdit, Ui};
use openarchistudio_core::{
    geom::P2,
    model::{Id, Model},
    shells::{
        Shell,
        tool::{Drawn, Method, Shape},
    },
};

use crate::{
    BimApp, Tool,
    lang::{t, tf},
    properties::number,
};

impl BimApp {
    /// How the tool draws one, its profile's shape and height, and how far a revolved one turns.
    pub(crate) fn shell_options(&mut self, ui: &mut Ui) {
        let was = self.shell_method;
        let l = ui.label(t("Method:"));
        crate::dropdown::sized(ui, "shell-method", 150.0)
            .selected_text(t(was.name()))
            .show_ui(ui, |ui| {
                for m in Method::ALL {
                    ui.selectable_value(&mut self.shell_method, m, t(m.name()));
                }
            })
            .response
            .labelled_by(l.id);
        // The clicks of one method mean nothing to another.
        if self.shell_method != was {
            self.tool = Tool::Shell(Vec::new());
        }
        let l = ui.label(t("Profile:"));
        crate::dropdown::sized(ui, "shell-shape", 150.0)
            .selected_text(t(self.shell_shape.name()))
            .show_ui(ui, |ui| {
                for s in Shape::ALL {
                    ui.selectable_value(&mut self.shell_shape, s, t(s.name()));
                }
            })
            .response
            .labelled_by(l.id);
        if self.shell_shape != Shape::Flat {
            let l = ui.label(t("Height:"));
            let hint = self.session.model.units.name();
            ui.add(TextEdit::singleline(&mut self.shell_rise).desired_width(64.0).hint_text(hint)).labelled_by(l.id);
        }
        if self.shell_method == Method::Revolved {
            let l = ui.label(t("Angle:"));
            ui.add(TextEdit::singleline(&mut self.shell_turn).desired_width(48.0).hint_text("°")).labelled_by(l.id);
        }
    }

    /// The shell the points clicked make on `level`, as the Options Bar sets it.
    pub(crate) fn shell_drawn(&self, m: &Model, level: Id, pts: &[P2]) -> Result<Shell, String> {
        let (method, shape) = (self.shell_method, self.shell_shape);
        // Only what the Options Bar shows for this method and shape is read.
        let rise = match shape {
            Shape::Flat => 0.0,
            _ => m.units.parse(&self.shell_rise).ok_or_else(|| tf("shell: `{}` is not a height", &[&self.shell_rise]))?,
        };
        let turn = match method {
            Method::Revolved => number(&self.shell_turn).ok_or_else(|| tf("shell: `{}` is not an angle", &[&self.shell_turn]))?,
            _ => 360.0,
        };
        let mut shell = Drawn { method, shape, rise, turn }.shell(pts)?;
        shell.level = m.guid(level);
        shell.type_name = self.types.get("shell").cloned().or_else(|| m.default_type("shell").map(String::from)).unwrap_or_default();
        Ok(shell)
    }
}
