use std::sync::Arc;

use devtools_core::base64::{self, EncodeOptions, NotText};
use devtools_core::{ErrorKind, ToolError};
use eframe::egui::{Button, Context, Frame, Margin, RichText, Ui};

use crate::files::{self, OpenedFile, size_label};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, header, open, paste, placeholder, save, segmented, split, toolbar,
};
use crate::widgets::error_view::{Excerpt, error_view, excerpt};
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Encode,
    Decode,
}

pub struct Base64Tool {
    direction: Direction,
    options: EncodeOptions,
    input: TextPane,
    /// A file to encode byte for byte. It takes the place of `input`.
    file: Option<(String, Arc<[u8]>)>,
    job: Job<Outcome>,
}

enum Outcome {
    Text(TextPane),
    Binary { bytes: Arc<[u8]>, error: ToolError },
    Failed { error: ToolError, excerpt: Option<Excerpt> },
}

impl Default for Base64Tool {
    fn default() -> Self {
        Self {
            direction: Direction::Encode,
            options: EncodeOptions { url_safe: false, padding: true },
            input: TextPane::default(),
            file: None,
            job: Job::default(),
        }
    }
}

impl Base64Tool {
    fn run(&mut self, ctx: &Context) {
        let options = self.options;
        if let Some((_, bytes)) = &self.file {
            let bytes = Arc::clone(bytes);
            self.job.submit(ctx, move || Outcome::Text(base64::encode(&bytes, &options).into()));
            return;
        }
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let input = self.input.shared();
        match self.direction {
            Direction::Encode => self.job.submit(ctx, move || {
                Outcome::Text(base64::encode(input.as_bytes(), &options).into())
            }),
            Direction::Decode => self.job.submit(ctx, move || decode(&input)),
        }
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.file = None;
        self.input = text.into();
        self.run(ctx);
    }

    /// Turn around, with the current result as the new input.
    fn swap(&mut self, ctx: &Context) {
        match self.job.result() {
            Some(Outcome::Text(output)) => {
                self.input = std::mem::take(output);
                self.file = None;
            }
            Some(Outcome::Binary { bytes, .. }) => {
                self.file = Some(("Decoded bytes".into(), Arc::clone(bytes)));
                self.input = TextPane::default();
            }
            Some(Outcome::Failed { .. }) | None => self.file = None,
        }
        self.direction = match self.direction {
            Direction::Encode => Direction::Decode,
            Direction::Decode => Direction::Encode,
        };
        // The old result is now the input; keep it from flashing as output.
        self.job.clear();
        self.run(ctx);
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let encoding = self.direction == Direction::Encode;
        let note = if self.input.is_read_only() { "Large text, read-only" } else { "" };
        header(ui, if encoding { "Text or file" } else { "Base64" }, note, |ui| {
            if action(ui, "Clear", self.file.is_some() || !self.input.is_empty()) {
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
        if let Some((name, bytes)) = &self.file {
            Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.label(RichText::new(name).font(theme::semibold(13.0)));
                ui.label(RichText::new(size_label(bytes.len())).color(theme::MUTED));
            });
            return;
        }
        let hint = if encoding {
            "Type or paste text, or drop any file here"
        } else {
            "Paste Base64, or drop a text file here"
        };
        if self.input.edit(ui, "base64-input", hint) {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let encoding = self.direction == Direction::Encode;
        let busy = self.job.busy();
        let result = self.job.result();
        let title = if encoding { "Base64" } else { "Text" };
        header(ui, title, if busy { "Working…" } else { "" }, |ui| {
            let output = match &result {
                Some(Outcome::Text(output)) => Some(output.text()),
                _ => None,
            };
            let ready = !busy && output.is_some();
            let save_clicked = action(ui, "Save…", ready);
            let copy_clicked = action(ui, "Copy", ready);
            if let Some(text) = output {
                if save_clicked {
                    let name = if encoding { "encoded.txt" } else { "decoded.txt" };
                    save(&ctx, name, text.as_bytes());
                }
                if copy_clicked {
                    copy(&ctx, text);
                }
            }
        });
        match result {
            Some(Outcome::Text(output)) => output.show(ui, "base64-output"),
            Some(Outcome::Binary { bytes, error }) => {
                error_view(ui, error, None);
                Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                    if ui.add_enabled(!busy, Button::new("Save as file…")).clicked() {
                        save(&ctx, "decoded.bin", bytes);
                    }
                });
            }
            Some(Outcome::Failed { error, .. }) if error.kind == ErrorKind::Empty => {}
            Some(Outcome::Failed { error, excerpt }) => error_view(ui, error, excerpt.as_ref()),
            None if busy => {}
            None => {
                placeholder(ui, if encoding { "Base64 appears here" } else { "Text appears here" })
            }
        }
    }
}

fn decode(input: &str) -> Outcome {
    match base64::decode(input) {
        Ok(bytes) => match base64::utf8(bytes) {
            Ok(text) => Outcome::Text(text.into()),
            Err(NotText { bytes, error }) => Outcome::Binary { bytes: bytes.into(), error },
        },
        Err(error) => Outcome::Failed { excerpt: error.position.map(|p| excerpt(input, p)), error },
    }
}

impl Tool for Base64Tool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "base64-toolbar", |ui| {
            let directions = [(Direction::Encode, "Encode"), (Direction::Decode, "Decode")];
            if segmented(ui, &mut self.direction, &directions) {
                self.file = None;
                self.job.clear();
                self.run(&ctx);
            }
            if ui.add_enabled(!self.job.busy(), Button::new("Swap")).clicked() {
                self.swap(&ctx);
            }
            if self.direction == Direction::Encode {
                ui.add_space(6.0);
                let url_safe = ui.checkbox(&mut self.options.url_safe, "URL-safe").changed();
                let padding = ui.checkbox(&mut self.options.padding, "Padding").changed();
                if url_safe || padding {
                    self.run(&ctx);
                }
            }
        });
        split(ui, |ui, side| if side == 0 { self.input_ui(ui) } else { self.output_ui(ui) });
    }

    fn accept_files(&mut self, ctx: &Context, mut files: Vec<OpenedFile>) {
        let file = files.swap_remove(0);
        if self.direction == Direction::Encode {
            self.input = TextPane::default();
            self.file = Some((file.name, file.bytes.into()));
            self.run(ctx);
            return;
        }
        match files::to_text(file) {
            Ok(text) => self.set_input(ctx, text),
            Err(error) => notice::error(ctx, error),
        }
    }
}
