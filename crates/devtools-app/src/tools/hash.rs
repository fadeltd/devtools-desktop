use std::sync::Arc;

use devtools_core::hash::{self, Algorithm, Digest, Format, KeyEncoding, Notes};
use devtools_core::{ErrorKind, ToolError};
use eframe::egui::{
    Align, Context, Event, Frame, Id, Label, Layout, Margin, Panel, RichText, ScrollArea, TextEdit,
    TextStyle, Ui,
};

use crate::files::{OpenedFile, size_label};
use crate::job::Job;
use crate::registry::Tool;
use crate::theme;
use crate::widgets::controls::{
    action, copy, header, not_saved, open, paste, placeholder, segmented, split, strip, toolbar,
};
use crate::widgets::error_view::error_view;
use crate::widgets::text_pane::{TextPane, forget_undo};

/// One-line fields lay out all of their text, so they need a limit. Real keys
/// and hashes are far shorter.
const MAX_FIELD_CHARS: usize = 16 * 1024;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    Hash,
    Hmac,
}

/// There is no Save button here: the input, the key and the signature can all
/// be secrets.
pub struct HashTool {
    mode: Mode,
    format: Format,
    key: String,
    key_encoding: KeyEncoding,
    show_key: bool,
    /// The key was pasted with line breaks, which the field turned into spaces.
    key_had_lines: bool,
    ignore_newline: bool,
    input: TextPane,
    /// A file to hash byte for byte. It takes the place of `input`.
    file: Option<(String, Arc<[u8]>)>,
    expected: String,
    job: Job<Outcome>,
}

struct Outcome {
    digests: Result<Arc<[Digest]>, ToolError>,
    notes: Notes,
    /// Which digest `expected` is, or `None` if there is nothing to compare.
    verdict: Option<Result<Option<Algorithm>, ToolError>>,
}

impl Default for HashTool {
    fn default() -> Self {
        Self {
            mode: Mode::Hash,
            format: Format::Hex,
            key: String::new(),
            key_encoding: KeyEncoding::Text,
            show_key: false,
            key_had_lines: false,
            ignore_newline: false,
            input: TextPane::default(),
            file: None,
            expected: String::new(),
            job: Job::default(),
        }
    }
}

fn compare(expected: &str, digests: &[Digest]) -> Option<Result<Option<Algorithm>, ToolError>> {
    match hash::find(expected, digests) {
        Err(error) if error.kind == ErrorKind::Empty => None,
        verdict => Some(verdict),
    }
}

impl HashTool {
    fn has_input(&self) -> bool {
        self.file.is_some() || !self.input.is_empty()
    }

    fn run(&mut self, ctx: &Context) {
        if !self.has_input() || (self.mode == Mode::Hmac && self.key.is_empty()) {
            self.job.clear();
            return;
        }
        let file = self.file.as_ref().map(|(_, bytes)| Arc::clone(bytes));
        let text = self.input.shared();
        let ignore_newline = self.ignore_newline;
        let key = (self.mode == Mode::Hmac).then(|| (self.key.clone(), self.key_encoding));
        let expected = self.expected.clone();
        self.job.submit(ctx, move || {
            let notes = match &file {
                Some(bytes) => inspect_file(bytes),
                None => hash::inspect(&text),
            };
            let data = match &file {
                Some(bytes) => bytes,
                None if ignore_newline => hash::without_final_newline(&text).as_bytes(),
                None => text.as_bytes(),
            };
            let digests: Result<Arc<[Digest]>, _> = match key {
                None => Ok(hash::digests(data).into()),
                Some((key, encoding)) => {
                    parse_key(&key, encoding).map(|key| hash::hmacs(&key, data).into())
                }
            };
            let verdict = digests.as_ref().ok().and_then(|digests| compare(&expected, digests));
            Outcome { digests, notes, verdict }
        });
    }

    /// Only the expected hash changed, so a large file need not be read again.
    fn run_comparison(&mut self, ctx: &Context) {
        if self.job.busy() {
            self.run(ctx);
            return;
        }
        let Some(Outcome { digests: Ok(digests), notes, .. }) = self.job.result() else { return };
        let (digests, notes) = (Arc::clone(digests), *notes);
        let expected = self.expected.clone();
        self.job.submit(ctx, move || Outcome {
            verdict: compare(&expected, &digests),
            digests: Ok(digests),
            notes,
        });
    }

    fn clear(&mut self, ctx: &Context) {
        self.input = TextPane::default();
        self.file = None;
        self.key.clear();
        self.key_had_lines = false;
        self.expected.clear();
        self.job.clear();
        for id in ["hash-input", "hash-key", "hash-expected"] {
            forget_undo(ctx, id);
        }
        // The key row is already drawn, and must not keep showing the key.
        ctx.request_repaint();
    }

    fn key_bar(&mut self, ui: &mut Ui) {
        toolbar(ui, "hash-key-bar", |ui| {
            ui.label(RichText::new("Key").color(theme::MUTED));
            if let Some(pasted) = pasted_into(ui, "hash-key") {
                self.key_had_lines |= pasted.trim().contains(['\n', '\r']);
            }
            let field = field(&mut self.key, "hash-key", "The secret to sign with")
                .password(!self.show_key)
                .desired_width(280.0);
            let mut changed = ui.add(field).changed();
            ui.checkbox(&mut self.show_key, "Show");
            ui.add_space(6.0);
            let encodings = [
                (KeyEncoding::Text, "Text"),
                (KeyEncoding::Hex, "Hex"),
                (KeyEncoding::Base64, "Base64"),
            ];
            changed |=
                ui.push_id("key", |ui| segmented(ui, &mut self.key_encoding, &encodings)).inner;
            if self.key.is_empty() {
                self.key_had_lines = false;
            }
            if changed {
                let ctx = ui.ctx().clone();
                self.run(&ctx);
            }
        });
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let note = if self.input.is_read_only() { "Large text, read-only" } else { "" };
        header(ui, "Text or file", note, |ui| {
            let anything = self.has_input() || !self.key.is_empty() || !self.expected.is_empty();
            if action(ui, "Clear", anything) {
                self.clear(&ctx);
            }
            if action(ui, "Open…", true)
                && let Some(file) = open(&ctx)
            {
                self.accept_files(&ctx, vec![file]);
            }
            if action(ui, "Paste", true)
                && let Some(text) = paste(&ctx)
            {
                self.file = None;
                self.input = text.into();
                self.run(&ctx);
            }
        });
        if let Some((name, bytes)) = &self.file {
            Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                ui.label(RichText::new(name).font(theme::semibold(13.0)));
                ui.label(RichText::new(size_label(bytes.len())).color(theme::MUTED));
            });
        }
        let notes = self.job.result().map(|outcome| outcome.notes);
        if let Some(notes) = notes.filter(|n| n.crlf > 0 || n.trailing_newlines > 0) {
            Panel::bottom("hash-notes").frame(Frame::NONE).show(ui, |ui| self.notes(ui, notes));
        }
        if self.file.is_some() {
            return;
        }
        if self.input.edit(ui, "hash-input", "Type or paste text, or drop any file here") {
            self.run(&ctx);
        }
    }

    fn notes(&mut self, ui: &mut Ui, notes: Notes) {
        if notes.crlf > 0 {
            let text = "Has Windows line endings (\\r\\n), which give a different hash than \\n.";
            strip(ui, theme::WARN, text);
        }
        if notes.trailing_newlines == 0 {
            return;
        }
        let text = match (notes.trailing_newlines, self.ignore_newline) {
            (1, false) => "Ends with a line break, which is hashed too.".to_owned(),
            (1, true) => "Ends with a line break, which is not hashed.".to_owned(),
            (n, false) => format!("Ends with {n} line breaks, which are hashed too."),
            (n, true) => format!("Ends with {n} line breaks. The last one is not hashed."),
        };
        strip(ui, theme::WARN, &text);
        Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(12, 2)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            if ui.checkbox(&mut self.ignore_newline, "Ignore one final line break").changed() {
                let ctx = ui.ctx().clone();
                self.run(&ctx);
            }
        });
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy();
        let signing = self.mode == Mode::Hmac;
        let title = if signing { "Signatures" } else { "Hashes" };
        header(ui, title, if busy { "Working…" } else { "" }, |_| {});
        Panel::bottom("hash-compare")
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(12, 8)))
            .show(ui, |ui| self.comparison(ui));
        // The one-line field turns line breaks into spaces.
        let had_lines = self.key_had_lines && self.key.contains(' ');
        let key_note = if had_lines {
            "The pasted key had line breaks, and each is now a space. If they belong to the key, \
             this signature is wrong."
        } else {
            "The key starts or ends with a space, which is used as part of it. It may have been \
             copied with a line break."
        };
        if signing
            && self.key_encoding == KeyEncoding::Text
            && (had_lines || self.key.trim() != self.key)
        {
            Panel::bottom("hash-key-note")
                .frame(Frame::NONE)
                .show(ui, |ui| strip(ui, theme::WARN, key_note));
        }
        let has_input = self.has_input();
        let format = self.format;
        let Some(outcome) = self.job.result() else {
            if !busy {
                placeholder(
                    ui,
                    match (signing, has_input) {
                        (true, true) => "Enter a key to sign with",
                        (true, false) => "Signatures appear here",
                        (false, _) => "Hashes appear here",
                    },
                );
            }
            return;
        };
        let digests = match &outcome.digests {
            Ok(digests) => digests,
            // Without the excerpt, which would show the hidden key.
            Err(error) => return error_view(ui, error, None),
        };
        let matched = match outcome.verdict {
            Some(Ok(matched)) if !busy => matched,
            _ => None,
        };
        ScrollArea::vertical().id_salt("hash-output").auto_shrink(false).show(ui, |ui| {
            Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
                for digest in digests.iter() {
                    let is_match = matched == Some(digest.algorithm);
                    row(ui, digest, format, is_match, !busy);
                }
                if !signing {
                    let text = "MD5 and SHA-1 are broken. Use them only to check existing hashes.";
                    ui.label(RichText::new(text).small().color(theme::MUTED));
                }
            });
        });
    }

    fn comparison(&mut self, ui: &mut Ui) {
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(RichText::new("Compare with").color(theme::MUTED));
        let hint = "Paste a hash: hex, Base64 or sha256=…";
        let field = field(&mut self.expected, "hash-expected", hint).desired_width(f32::INFINITY);
        if ui.add(field).changed() {
            let ctx = ui.ctx().clone();
            self.run_comparison(&ctx);
        }
        let busy = self.job.busy();
        let ignoring = self.ignore_newline;
        let Some(outcome) = self.job.result().filter(|_| !busy) else { return };
        let (color, text) = match &outcome.verdict {
            None => return,
            Some(Ok(Some(algorithm))) => (theme::ADD, format!("Matches {}", algorithm.name())),
            Some(Ok(None)) if outcome.notes.trailing_newlines > 0 && !ignoring => {
                (theme::DEL, "No match. Try ignoring the final line break.".into())
            }
            Some(Ok(None)) => (theme::DEL, "No match".into()),
            Some(Err(error)) => (theme::WARN, error.message.clone()),
        };
        ui.label(RichText::new(text).color(color));
    }
}

/// Line breaks at the end belong to a file, so only Windows ones get a remark,
/// and only in text: in an image they mean nothing.
fn inspect_file(bytes: &[u8]) -> Notes {
    let text = std::str::from_utf8(bytes).ok().filter(|text| !text.contains('\0'));
    Notes { trailing_newlines: 0, ..hash::inspect(text.unwrap_or_default()) }
}

/// What is about to be pasted into a field. Look before the field takes it.
fn pasted_into(ui: &Ui, id: &str) -> Option<String> {
    if !ui.memory(|memory| memory.has_focus(Id::unique(id))) {
        return None;
    }
    ui.input(|input| {
        input.events.iter().find_map(|event| match event {
            Event::Paste(text) => Some(text.clone()),
            _ => None,
        })
    })
}

fn parse_key(key: &str, encoding: KeyEncoding) -> Result<Vec<u8>, ToolError> {
    // The field cuts longer text off, and a cut key would sign wrongly.
    if key.chars().count() >= MAX_FIELD_CHARS {
        return Err(ToolError {
            kind: ErrorKind::TooLarge,
            message: format!("The key is too long. The limit is {MAX_FIELD_CHARS} characters."),
            hint: None,
            position: None,
        });
    }
    hash::parse_key(key, encoding)
}

fn field<'a>(text: &'a mut String, id: &str, hint: &str) -> TextEdit<'a> {
    TextEdit::singleline(text)
        .id(Id::unique(id))
        .font(TextStyle::Monospace)
        .hint_text(hint.to_owned())
        .char_limit(MAX_FIELD_CHARS)
}

fn row(ui: &mut Ui, digest: &Digest, format: Format, is_match: bool, ready: bool) {
    let text = hash::format(&digest.bytes, format);
    let name = digest.algorithm.name();
    ui.spacing_mut().item_spacing.y = 2.0;
    ui.horizontal(|ui| {
        ui.label(RichText::new(name).color(theme::MUTED));
        if is_match {
            ui.label(RichText::new("Match").color(theme::ADD));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if action(ui, "Copy", ready) {
                copy(ui.ctx(), &text);
            }
        });
    });
    let color = if is_match { theme::ADD } else { theme::FG };
    ui.add(Label::new(RichText::new(text).monospace().color(color)).wrap());
    ui.add_space(8.0);
}

impl Tool for HashTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "hash-toolbar", |ui| {
            if segmented(ui, &mut self.mode, &[(Mode::Hash, "Hash"), (Mode::Hmac, "HMAC")]) {
                // A hash must never be taken for a signature.
                self.job.clear();
                self.run(&ctx);
            }
            ui.add_space(6.0);
            let formats = [
                (Format::Hex, "hex"),
                (Format::UpperHex, "HEX"),
                (Format::Base64, "Base64"),
                (Format::Base64Url, "Base64url"),
            ];
            segmented(ui, &mut self.format, &formats);
            if self.mode == Mode::Hmac {
                ui.add_space(6.0);
                not_saved(ui);
            }
        });
        if self.mode == Mode::Hmac {
            self.key_bar(ui);
        }
        split(ui, |ui, side| if side == 0 { self.input_ui(ui) } else { self.output_ui(ui) });
    }

    fn accept_files(&mut self, ctx: &Context, mut files: Vec<OpenedFile>) {
        let file = files.swap_remove(0);
        self.input = TextPane::default();
        self.file = Some((file.name, file.bytes.into()));
        // A large file takes a while. Its name must not sit next to old hashes.
        self.job.clear();
        self.run(ctx);
    }
}
