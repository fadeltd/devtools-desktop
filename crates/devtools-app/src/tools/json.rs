use devtools_core::json::{self, LossyNumber, Options, Style};
use devtools_core::{ErrorKind, ToolError};
use eframe::egui::{Context, Panel, Ui};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, header, open, paste, placeholder, save, segmented, split, strip, toolbar,
};
use crate::widgets::error_view::{Excerpt, error_view, excerpt};
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

pub struct JsonTool {
    input: TextPane,
    options: Options,
    job: Job<Outcome>,
}

enum Outcome {
    Formatted { output: TextPane, lossy: Option<String> },
    Failed { error: ToolError, excerpt: Option<Excerpt> },
}

impl Default for JsonTool {
    fn default() -> Self {
        Self {
            input: TextPane::default(),
            options: Options { style: Style::Two, sort_keys: false },
            job: Job::default(),
        }
    }
}

impl JsonTool {
    fn run(&mut self, ctx: &Context) {
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let (input, options) = (self.input.shared(), self.options);
        self.job.submit(ctx, move || match json::format(&input, &options) {
            Ok(done) => Outcome::Formatted {
                lossy: lossy_note(&done.lossy, done.lossy_total),
                output: done.text.into(),
            },
            Err(error) => {
                Outcome::Failed { excerpt: error.position.map(|p| excerpt(&input, p)), error }
            }
        });
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.run(ctx);
    }

    fn output(&mut self) -> Option<&TextPane> {
        match self.job.result() {
            Some(Outcome::Formatted { output, .. }) => Some(output),
            _ => None,
        }
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let note = if self.input.is_read_only() { "Large text, read-only" } else { "" };
        header(ui, "Input", note, |ui| {
            if action(ui, "Clear", !self.input.is_empty()) {
                self.set_input(&ctx, String::new());
            }
            if action(ui, "Open…", true)
                && let Some(file) = open(&ctx)
            {
                self.accept_files(&ctx, vec![file]);
            }
            if action(ui, "Paste", true)
                && let Some(text) = paste(&ctx)
            {
                self.set_input(&ctx, text);
            }
        });
        if self.input.edit(ui, "json-input", "Paste JSON, or drop a file here") {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy();
        let ready = !busy && self.output().is_some();
        header(ui, "Output", if busy { "Working…" } else { "" }, |ui| {
            let save_clicked = action(ui, "Save…", ready);
            let copy_clicked = action(ui, "Copy", ready);
            let ctx = ui.ctx().clone();
            if let Some(output) = self.output() {
                if save_clicked {
                    save(&ctx, "formatted.json", output.text().as_bytes());
                }
                if copy_clicked {
                    copy(&ctx, output.text());
                }
            }
        });
        match self.job.result() {
            Some(Outcome::Formatted { output, lossy }) => {
                if let Some(note) = lossy {
                    Panel::bottom("json-lossy")
                        .frame(eframe::egui::Frame::NONE)
                        .show(ui, |ui| strip(ui, theme::WARN, note));
                }
                output.show(ui, "json-output");
            }
            Some(Outcome::Failed { error, .. }) if error.kind == ErrorKind::Empty => {}
            Some(Outcome::Failed { error, excerpt }) => error_view(ui, error, excerpt.as_ref()),
            None if busy => {}
            None => placeholder(ui, "Formatted JSON appears here"),
        }
    }
}

impl Tool for JsonTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "json-toolbar", |ui| {
            let styles = [
                (Style::Two, "2 spaces"),
                (Style::Four, "4 spaces"),
                (Style::Tab, "Tabs"),
                (Style::Minified, "Minify"),
            ];
            let restyled = segmented(ui, &mut self.options.style, &styles);
            ui.add_space(6.0);
            let resorted = ui.checkbox(&mut self.options.sort_keys, "Sort keys").changed();
            if restyled || resorted {
                self.run(&ctx);
            }
            ui.add_space(6.0);
            let ready = !self.job.busy() && self.output().is_some();
            if ui.add_enabled(ready, eframe::egui::Button::new("Use output as input")).clicked()
                && let Some(text) = self.output().map(|output| output.text().to_owned())
            {
                self.set_input(&ctx, text);
            }
        });
        split(ui, |ui, side| if side == 0 { self.input_ui(ui) } else { self.output_ui(ui) });
    }

    fn accept_files(&mut self, ctx: &Context, mut files: Vec<OpenedFile>) {
        match files::to_text(files.swap_remove(0)) {
            Ok(text) => self.set_input(ctx, text),
            Err(error) => notice::error(ctx, error),
        }
    }
}

fn lossy_note(lossy: &[LossyNumber], total: usize) -> Option<String> {
    let first = lossy.first()?;
    let rest = match total {
        1 => String::new(),
        2 => ", and 1 more like it".into(),
        n => format!(", and {} more like it", n - 1),
    };
    Some(format!(
        "Kept exactly here, but JavaScript would read {} as {} (line {}){rest}.",
        shorten(&first.literal),
        shorten(&first.as_double),
        first.position.line,
    ))
}

/// A number of thousands of digits is valid JSON, but not a readable notice.
fn shorten(number: &str) -> String {
    match number.get(..32) {
        Some(start) => format!("{start}…"),
        None => number.to_owned(),
    }
}
