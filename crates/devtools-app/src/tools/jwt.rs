use std::sync::Arc;
use std::time::{Duration, UNIX_EPOCH};

use devtools_core::ToolError;
use devtools_core::jwt::{self, Body, Claim, Json, Status, Token, Validity};
use eframe::egui::{
    Align, Context, Frame, Label, Layout, Margin, RichText, ScrollArea, TextStyle, Ui, Vec2,
};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, header, not_saved, open, paste, placeholder, split, strip, toolbar,
};
use crate::widgets::document::clip;
use crate::widgets::error_view::{Excerpt, error_view, excerpt};
use crate::widgets::text_pane::{TextPane, forget_undo};
use crate::{notice, theme};

/// Longer JSON scrolls inside its own box, so the claims stay within reach.
const MAX_JSON_ROWS: usize = 18;

/// More than fits in that many rows, even on a very wide screen.
const MAX_MEASURED_CHARS: usize = 10_000;

/// The whole value is in the payload above the claims.
const MAX_VALUE_CHARS: usize = 300;

/// There is no Save button here: a token is a password for as long as it lives.
#[derive(Default)]
pub struct JwtTool {
    input: TextPane,
    job: Job<Outcome>,
    /// The running job only compares the same token with the clock again.
    ticking: bool,
}

enum Outcome {
    Decoded { view: Arc<View>, validity: Validity, now: f64 },
    Failed { error: ToolError, excerpt: Option<Excerpt> },
}

/// What a token says, ready to draw. None of it changes with time.
struct View {
    header: Option<Section>,
    payload: Option<Section>,
    body: Body,
    claims: Option<Vec<Claim>>,
    errors: Vec<(ToolError, Option<Excerpt>)>,
    warnings: Vec<String>,
}

struct Section {
    pane: TextPane,
    /// As much of the text as its box can show, for measuring the box.
    start: String,
}

impl From<Json> for Section {
    fn from(json: Json) -> Self {
        let lines: Vec<&str> = json.text.lines().take(MAX_JSON_ROWS).collect();
        let start = clip(&lines.join("\n"), MAX_MEASURED_CHARS).0.to_owned();
        Self { pane: json.text.into(), start }
    }
}

fn now() -> f64 {
    // A clock before 1970 is wrong anyway.
    UNIX_EPOCH.elapsed().unwrap_or_default().as_secs_f64()
}

fn decoded(view: Arc<View>) -> Outcome {
    let now = now();
    let validity = jwt::check(view.claims.as_deref().unwrap_or_default(), now);
    Outcome::Decoded { view, validity, now }
}

fn decode(input: &str) -> Outcome {
    let locate = |error: &ToolError| error.position.map(|p| excerpt(input, p));
    match jwt::decode(input) {
        Err(error) => Outcome::Failed { excerpt: locate(&error), error },
        Ok(Token { header, payload, body, claims, errors, warnings, .. }) => {
            decoded(Arc::new(View {
                header: header.map(Into::into),
                payload: payload.map(Into::into),
                body,
                claims,
                errors: errors.into_iter().map(|e| (e.clone(), locate(&e))).collect(),
                warnings,
            }))
        }
    }
}

impl JwtTool {
    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.run(ctx);
    }

    fn run(&mut self, ctx: &Context) {
        self.ticking = false;
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let input = self.input.shared();
        self.job.submit(ctx, move || decode(&input));
    }

    /// Once a second, compare the token on screen with the clock again.
    fn tick(&mut self, ctx: &Context) {
        if self.job.busy() {
            return;
        }
        self.ticking = false;
        let Some(Outcome::Decoded { view, now: checked_at, .. }) = self.job.result() else {
            return;
        };
        let timed = |claims: &Vec<Claim>| claims.iter().any(|claim| claim.seconds.is_some());
        if !view.claims.as_ref().is_some_and(timed) {
            return;
        }
        // The clock may have been set back.
        let age = (now() - *checked_at).abs();
        if age < 1.0 {
            ctx.request_repaint_after(Duration::from_secs_f64(1.0 - age));
            return;
        }
        let view = Arc::clone(view);
        self.ticking = true;
        self.job.submit(ctx, move || decoded(view));
    }

    fn clear(&mut self, ctx: &Context) {
        self.set_input(ctx, String::new());
        // The decoded text cannot be edited, but the editor remembers it too.
        for id in ["jwt-input", "jwt-header", "jwt-payload"] {
            forget_undo(ctx, id);
        }
        ctx.request_repaint();
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let note = if self.input.is_read_only() { "Large text, read-only" } else { "" };
        header(ui, "Token", note, |ui| {
            if action(ui, "Clear", !self.input.is_empty()) {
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
                self.set_input(&ctx, text);
            }
        });
        if self.input.edit(ui, "jwt-input", "Paste a JWT or an Authorization header") {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy() && !self.ticking;
        header(ui, "Decoded", if busy { "Working…" } else { "" }, |_| {});
        if busy {
            // The old token's status must not stand next to the new token.
            return;
        }
        let (view, validity) = match self.job.result() {
            Some(Outcome::Decoded { view, validity, .. }) => (view, validity),
            Some(Outcome::Failed { error, excerpt }) => {
                return error_view(ui, error, excerpt.as_ref());
            }
            None => {
                return placeholder(ui, "The header, payload and claims appear here");
            }
        };
        ScrollArea::vertical().id_salt("jwt-output").auto_shrink(false).show(ui, |ui| {
            status(ui, view, validity.status);
            for (error, excerpt) in &view.errors {
                error_view(ui, error, excerpt.as_ref());
            }
            for warning in view.warnings.iter().chain(&validity.warnings) {
                strip(ui, theme::WARN, warning);
            }
            if let Some(section) = &view.header {
                json(ui, "Header", "jwt-header", section);
            }
            if let Some(section) = &view.payload {
                json(ui, "Payload", "jwt-payload", section);
            }
            if let Some(claims) = view.claims.as_ref().filter(|claims| !claims.is_empty()) {
                header(ui, "Claims", "", |_| {});
                rows(ui, |ui| {
                    for (claim, relative) in claims.iter().zip(&validity.relative) {
                        claim_row(ui, claim, relative.as_deref());
                    }
                });
            }
            if let Body::Encrypted { sizes } = &view.body {
                header(ui, "Encrypted parts", "", |_| {});
                rows(ui, |ui| {
                    for (label, size) in sizes {
                        row(ui, label, None, |ui| {
                            let unit = if *size == 1 { "byte" } else { "bytes" };
                            ui.label(format!("{size} {unit}"));
                        });
                    }
                });
            }
        });
    }
}

fn status(ui: &mut Ui, view: &View, status: Status) {
    let encrypted = matches!(view.body, Body::Encrypted { .. });
    let (color, text) = match status {
        _ if encrypted => (theme::FG, "This token is encrypted"),
        // The payload could not be read, and its error says why.
        _ if view.claims.is_none() => (theme::DEL, "Expiry unknown"),
        Status::Valid => (theme::ADD, "Not expired"),
        Status::Expired => (theme::DEL, "Expired"),
        Status::NotYetValid => (theme::WARN, "Not valid yet"),
        Status::NoExpiry => (theme::WARN, "Never expires"),
        Status::Unknown => (theme::WARN, "Expiry unknown"),
    };
    let note = match &view.body {
        Body::Encrypted { .. } => "Its payload can only be read with the key.",
        Body::Signed { .. } => "Signature not verified",
    };
    Frame::new().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 12.0;
            ui.label(RichText::new(text).font(theme::semibold(13.0)).color(color));
            ui.label(RichText::new(note).color(theme::MUTED));
        });
    });
}

fn json(ui: &mut Ui, title: &str, id: &str, section: &Section) {
    header(ui, title, "", |ui| {
        if action(ui, "Copy", true) {
            copy(ui.ctx(), section.pane.text());
        }
    });
    let width = ui.available_width();
    // The viewer for large text does not wrap lines.
    let wrap = if section.pane.is_read_only() { f32::INFINITY } else { width - 24.0 };
    let font = TextStyle::Monospace.resolve(ui.style());
    let most = MAX_JSON_ROWS as f32 * ui.text_style_height(&TextStyle::Monospace);
    let text = ui.painter().layout(section.start.clone(), font, theme::FG, wrap);
    let size = Vec2::new(width, text.size().y.min(most) + 20.0);
    ui.allocate_ui(size, |ui| {
        ui.set_min_size(size);
        section.pane.show(ui, id);
    });
}

fn rows(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 6.0;
        add(ui);
    });
}

/// A name on the left and whatever belongs to it on the right.
fn row(ui: &mut Ui, label: &str, name: Option<&str>, add: impl FnOnce(&mut Ui)) {
    ui.horizontal_top(|ui| {
        let size = Vec2::new(140.0, 0.0);
        ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Min), |ui| {
            ui.set_min_width(size.x);
            ui.spacing_mut().item_spacing.x = 6.0;
            ui.label(RichText::new(label).color(theme::MUTED));
            if let Some(name) = name {
                ui.label(RichText::new(name).monospace().color(theme::FAINT));
            }
        });
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 2.0;
            add(ui);
        });
    });
}

fn claim_row(ui: &mut Ui, claim: &Claim, relative: Option<&str>) {
    row(ui, claim.label, Some(claim.name), |ui| {
        let (value, more) = clip(&claim.value, MAX_VALUE_CHARS);
        let value = if more > 0 { format!("{value}…") } else { value.to_owned() };
        if let Some(date) = &claim.date {
            let when = match relative {
                Some(relative) => format!("{date} ({relative})"),
                None => date.clone(),
            };
            ui.add(Label::new(when).wrap());
        }
        let color = if claim.date.is_some() { theme::MUTED } else { theme::FG };
        ui.add(Label::new(RichText::new(value).monospace().color(color)).wrap());
    });
}

impl Tool for JwtTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        self.tick(&ctx);
        toolbar(ui, "jwt-toolbar", |ui| {
            not_saved(ui);
            ui.add_space(6.0);
            let text = "Decodes only. Anyone can write a token that looks like this.";
            ui.label(RichText::new(text).color(theme::MUTED));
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_text_is_never_taken_for_a_tick_of_the_old_token() {
        // While ticking, the old result stays on screen.
        let ctx = Context::default();
        let mut tool = JwtTool { ticking: true, ..JwtTool::default() };
        tool.set_input(&ctx, "a.b.c".into());
        assert!(tool.job.busy() && !tool.ticking);
    }
}
