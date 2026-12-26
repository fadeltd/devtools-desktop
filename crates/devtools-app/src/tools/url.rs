use std::sync::Arc;

use devtools_core::ToolError;
use devtools_core::url::{self, Failure, Output, Variant};
use eframe::egui::{Button, Context, Frame, Margin, Panel, Ui};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, header, open, paste, placeholder, save, segmented, split, strip, toolbar,
};
use crate::widgets::error_view::{Excerpt, error_view, excerpt};
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

#[derive(Clone, Copy, PartialEq, Eq)]
enum Direction {
    Encode,
    Decode,
}

pub struct UrlTool {
    direction: Direction,
    variant: Variant,
    skip_malformed: bool,
    input: TextPane,
    job: Job<Outcome>,
}

enum Outcome {
    Text { output: TextPane, warnings: Vec<String> },
    Failed { error: ToolError, excerpt: Option<Excerpt>, bytes: Option<Arc<[u8]>> },
}

impl From<Output> for Outcome {
    fn from(output: Output) -> Self {
        Self::Text { output: output.text.into(), warnings: output.warnings }
    }
}

impl Default for UrlTool {
    fn default() -> Self {
        Self {
            direction: Direction::Encode,
            variant: Variant::Component,
            skip_malformed: false,
            input: TextPane::default(),
            job: Job::default(),
        }
    }
}

impl UrlTool {
    fn run(&mut self, ctx: &Context) {
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let (input, variant, skip) = (self.input.shared(), self.variant, self.skip_malformed);
        match self.direction {
            Direction::Encode => {
                self.job.submit(ctx, move || url::encode(&input, variant).into());
            }
            Direction::Decode => {
                self.job.submit(ctx, move || match url::decode(&input, variant, skip) {
                    Ok(output) => output.into(),
                    Err(Failure { error, bytes }) => Outcome::Failed {
                        excerpt: error.position.map(|p| excerpt(&input, p)),
                        error,
                        bytes: bytes.map(Into::into),
                    },
                });
            }
        }
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.run(ctx);
    }

    /// Turn around, with the current result as the new input.
    fn swap(&mut self, ctx: &Context) {
        if let Some(Outcome::Text { output, .. }) = self.job.result() {
            self.input = std::mem::take(output);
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
        header(ui, if encoding { "Text or URL" } else { "Encoded" }, note, |ui| {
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
        let hint = if encoding {
            "Type or paste text or a URL, or drop a text file here"
        } else {
            "Paste an encoded value, query string or URL"
        };
        if self.input.edit(ui, "url-input", hint) {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let encoding = self.direction == Direction::Encode;
        let busy = self.job.busy();
        let result = self.job.result();
        let title = if encoding { "Encoded" } else { "Decoded" };
        header(ui, title, if busy { "Working…" } else { "" }, |ui| {
            let output = match &result {
                Some(Outcome::Text { output, .. }) => Some(output.text()),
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
            Some(Outcome::Text { output, warnings }) => {
                if !warnings.is_empty() {
                    Panel::bottom("url-warnings").frame(Frame::NONE).show(ui, |ui| {
                        for warning in warnings.iter() {
                            strip(ui, theme::WARN, warning);
                        }
                    });
                }
                output.show(ui, "url-output");
            }
            Some(Outcome::Failed { error, excerpt, bytes }) => {
                error_view(ui, error, excerpt.as_ref());
                let Some(bytes) = bytes else { return };
                Frame::new().inner_margin(Margin::symmetric(12, 0)).show(ui, |ui| {
                    if ui.add_enabled(!busy, Button::new("Save as file…")).clicked() {
                        save(&ctx, "decoded.bin", bytes);
                    }
                });
            }
            None if busy => {}
            None if encoding => placeholder(ui, "Encoded text appears here"),
            None => placeholder(ui, "Decoded text appears here"),
        }
    }
}

impl Tool for UrlTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "url-toolbar", |ui| {
            let directions = [(Direction::Encode, "Encode"), (Direction::Decode, "Decode")];
            if segmented(ui, &mut self.direction, &directions) {
                self.job.clear();
                self.run(&ctx);
            }
            if ui.add_enabled(!self.job.busy(), Button::new("Swap")).clicked() {
                self.swap(&ctx);
            }
            ui.add_space(6.0);
            let variants = [
                (Variant::Component, "Component"),
                (Variant::FullUrl, "Full URL"),
                (Variant::Form, "Form"),
            ];
            let mut changed = segmented(ui, &mut self.variant, &variants);
            if self.direction == Direction::Decode {
                ui.add_space(6.0);
                changed |= ui.checkbox(&mut self.skip_malformed, "Skip malformed").changed();
            }
            if changed {
                self.run(&ctx);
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
