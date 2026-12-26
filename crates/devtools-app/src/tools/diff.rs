use std::time::Duration;

use devtools_core::diff::{self, Diff, Row, RowKind, Stats};
use eframe::egui::{
    Align, Color32, Context, FontId, Panel, ScrollArea, Sense, Ui, Vec2,
    text::{LayoutJob, TextFormat},
};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, header, open, paste, placeholder, save, split, strip, toolbar,
};
use crate::widgets::document::{MAX_LINE_CHARS, clip};
use crate::widgets::more;
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

/// How long to look for the smallest diff before settling for a cruder one.
const TIME_LIMIT: Duration = Duration::from_secs(2);
const MAX_SIDE_BYTES: usize = 10 * 1024 * 1024;
const ROW_HEIGHT: f32 = 22.0;
const GUTTER_WIDTH: f32 = 52.0;
const TITLES: [&str; 2] = ["Original", "Changed"];

#[derive(Default)]
pub struct DiffTool {
    sides: [TextPane; 2],
    job: Job<Diff>,
}

impl DiffTool {
    fn too_large(&self) -> bool {
        self.sides.iter().any(|side| side.text().len() > MAX_SIDE_BYTES)
    }

    fn run(&mut self, ctx: &Context) {
        if self.sides.iter().all(TextPane::is_empty) || self.too_large() {
            self.job.clear();
            return;
        }
        let [old, new] = [self.sides[0].shared(), self.sides[1].shared()];
        self.job.submit(ctx, move || diff::compare(&old, &new, TIME_LIMIT));
    }

    fn set_side(&mut self, ctx: &Context, side: usize, file: OpenedFile) {
        match files::to_text(file) {
            Ok(text) => {
                self.sides[side] = text.into();
                self.run(ctx);
            }
            Err(error) => notice::error(ctx, error),
        }
    }

    fn side_ui(&mut self, ui: &mut Ui, side: usize) {
        let ctx = ui.ctx().clone();
        let note = if self.sides[side].is_read_only() { "Large text, read-only" } else { "" };
        header(ui, TITLES[side], note, |ui| {
            if action(ui, "Clear", !self.sides[side].is_empty()) {
                self.sides[side] = TextPane::default();
                self.run(&ctx);
            }
            if action(ui, "Open…", true)
                && let Some(file) = open(&ctx)
            {
                self.set_side(&ctx, side, file);
            }
            if action(ui, "Paste", true)
                && let Some(text) = paste(&ctx)
            {
                self.sides[side] = text.into();
                self.run(&ctx);
            }
        });
        let id = ["diff-original", "diff-changed"][side];
        if self.sides[side].edit(ui, id, "Paste text, or drop a file here") {
            self.run(&ctx);
        }
    }

    fn result_ui(&mut self, ui: &mut Ui) {
        let (busy, too_large) = (self.job.busy(), self.too_large());
        let one_side_missing = self.sides.iter().any(TextPane::is_empty);
        let result = self.job.result();
        let summary = match &result {
            _ if busy => "Working…".into(),
            Some(diff) => diff.stats.to_string(),
            None => String::new(),
        };
        header(ui, "Difference", &summary, |ui| {
            let ready = !busy && result.is_some();
            let save_clicked = action(ui, "Save…", ready);
            let copy_clicked = action(ui, "Copy", ready);
            if let Some(diff) = &result {
                if save_clicked {
                    save(ui.ctx(), "changes.txt", as_text(&diff.rows).as_bytes());
                }
                if copy_clicked {
                    copy(ui.ctx(), &as_text(&diff.rows));
                }
            }
        });
        if too_large {
            placeholder(ui, "Each side can be up to 10 MB");
            return;
        }
        let Some(diff) = result else {
            if !busy {
                placeholder(ui, "Differences appear here");
            }
            return;
        };
        for note in notes(diff, one_side_missing) {
            strip(ui, theme::MUTED, note);
        }
        rows_ui(ui, &diff.rows);
    }
}

impl Tool for DiffTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "diff-toolbar", |ui| {
            let any = self.sides.iter().any(|side| !side.is_empty());
            if ui.add_enabled(any, eframe::egui::Button::new("Swap sides")).clicked() {
                self.sides.swap(0, 1);
                self.run(&ctx);
            }
        });
        let height = ui.available_height();
        Panel::bottom("diff-result")
            .frame(eframe::egui::Frame::NONE)
            .resizable(true)
            .default_size(height * 0.55)
            .size_range(120.0..=(height - 120.0).max(120.0))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 0.0;
                // A panel shrinks to its content, and would stay that small.
                ui.set_min_height(ui.available_height());
                self.result_ui(ui);
            });
        split(ui, |ui, side| self.side_ui(ui, side));
    }

    /// Two files are the two sides. One file fills the first empty side.
    fn accept_files(&mut self, ctx: &Context, files: Vec<OpenedFile>) {
        let first = usize::from(files.len() == 1 && !self.sides[0].is_empty());
        for (side, file) in (first..2).zip(files) {
            self.set_side(ctx, side, file);
        }
    }
}

fn notes(diff: &Diff, one_side_missing: bool) -> Vec<&'static str> {
    let same = diff.stats == Stats::default();
    let mut notes = Vec::new();
    if diff.line_endings_differ {
        notes.push(if same {
            "Only the line endings differ, such as CRLF against LF."
        } else {
            "The line endings differ too, such as CRLF against LF. They are not marked below."
        });
    }
    if diff.final_newline_differs {
        notes.push(if same && !diff.line_endings_differ {
            "The only difference is the line break at the end."
        } else {
            "Only one side ends with a line break."
        });
    }
    if same && notes.is_empty() && !one_side_missing {
        notes.push("Both sides are identical.");
    }
    if diff.approximate {
        notes.push("This was a slow comparison, so it may show more changes than necessary.");
    }
    notes
}

fn sign(kind: RowKind) -> char {
    match kind {
        RowKind::Same => ' ',
        RowKind::Removed => '-',
        RowKind::Added => '+',
    }
}

fn as_text(rows: &[Row]) -> String {
    let mut text = String::new();
    for row in rows {
        text.push(sign(row.kind));
        text.extend(row.segments.iter().map(|segment| segment.text.as_str()));
        text.push('\n');
    }
    text
}

fn rows_ui(ui: &mut Ui, rows: &[Row]) {
    ui.spacing_mut().item_spacing = Vec2::ZERO;
    ScrollArea::both().id_salt("diff-rows").auto_shrink(false).show_rows(
        ui,
        ROW_HEIGHT,
        rows.len(),
        |ui, visible| {
            for row in &rows[visible] {
                row_ui(ui, row);
            }
        },
    );
}

fn row_ui(ui: &mut Ui, row: &Row) {
    let color = match row.kind {
        RowKind::Same => theme::FG,
        RowKind::Removed => theme::DEL,
        RowKind::Added => theme::ADD,
    };
    let (background, emphasis) = match row.kind {
        RowKind::Same => (Color32::TRANSPARENT, Color32::TRANSPARENT),
        _ => (color.gamma_multiply(0.12), color.gamma_multiply(0.32)),
    };
    let font = FontId::monospace(12.0);
    let format = |background| TextFormat {
        font_id: font.clone(),
        color,
        background,
        valign: Align::Center,
        ..Default::default()
    };
    let mut job = LayoutJob::default();
    job.wrap.max_width = f32::INFINITY;
    let mut room = MAX_LINE_CHARS;
    let mut omitted = 0;
    for segment in &row.segments {
        let (shown, cut) = clip(&segment.text, room);
        room -= shown.chars().count();
        omitted += cut;
        let mark = if segment.emphasized { emphasis } else { Color32::TRANSPARENT };
        job.append(shown, 0.0, format(mark));
    }
    if omitted > 0 {
        job.append(
            &more(omitted),
            12.0,
            TextFormat { color: theme::MUTED, ..format(Color32::TRANSPARENT) },
        );
    }
    let galley = ui.painter().layout_job(job);

    let left = 2.0 * GUTTER_WIDTH + 24.0;
    let width = (left + galley.size().x + 12.0).max(ui.available_width());
    let (rect, response) = ui.allocate_exact_size(Vec2::new(width, ROW_HEIGHT), Sense::hover());
    let painter = ui.painter();
    let mut gutter = rect;
    gutter.set_width(2.0 * GUTTER_WIDTH);
    painter.rect_filled(rect, 0.0, background);
    painter.rect_filled(gutter, 0.0, theme::GUTTER);
    for (column, number) in [row.old_line, row.new_line].into_iter().enumerate() {
        if let Some(number) = number {
            let right = rect.left() + GUTTER_WIDTH * (column + 1) as f32 - 8.0;
            painter.text(
                eframe::egui::pos2(right, rect.center().y),
                eframe::egui::Align2::RIGHT_CENTER,
                number,
                font.clone(),
                theme::FAINT,
            );
        }
    }
    painter.text(
        eframe::egui::pos2(gutter.right() + 8.0, rect.center().y),
        eframe::egui::Align2::LEFT_CENTER,
        sign(row.kind),
        font,
        color,
    );
    let at = eframe::egui::pos2(rect.left() + left, rect.center().y - galley.size().y / 2.0);
    // Selectable, like any label.
    eframe::egui::text_selection::LabelSelectionState::label_text_selection(
        ui,
        &response,
        at,
        galley,
        color,
        eframe::egui::Stroke::NONE,
    );
}
