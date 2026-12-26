use std::sync::Arc;

use devtools_core::text_stats::{self, FrequencyOptions, Phrase, Stats, duration};
use eframe::egui::{
    Align, Color32, Context, Frame, Galley, Layout, Margin, RichText, ScrollArea, TextStyle, Ui,
    vec2,
};

use crate::files::{self, OpenedFile, size_label};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    action, copy, dropdown, header, input_header, placeholder, segmented, split, toolbar,
};
use crate::widgets::document::clip;
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

/// A "word" can be megabytes long, and laying it out would freeze the window.
const MAX_WORD_CHARS: usize = 60;

const LABEL_WIDTH: f32 = 124.0;
const COLUMN_GAP: f32 = 24.0;
const ROW_HEIGHT: f32 = 20.0;
/// The notes go below the values where the two don't get this much each.
const MIN_NOTE_WIDTH: f32 = 120.0;
const MIN_VALUE_WIDTH: f32 = 90.0;

pub struct TextStatsTool {
    input: TextPane,
    options: FrequencyOptions,
    job: Job<Outcome>,
}

/// Long words are already cut to the length that is shown.
struct Outcome {
    stats: Stats,
    phrases: Vec<Phrase>,
    /// The options that `phrases` belong to.
    size: usize,
}

impl Default for TextStatsTool {
    fn default() -> Self {
        Self {
            input: TextPane::default(),
            options: FrequencyOptions { size: 1, ignore_common: false, min_length: 1, limit: 25 },
            job: Job::default(),
        }
    }
}

impl TextStatsTool {
    fn run(&mut self, ctx: &Context) {
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let (input, options) = (self.input.shared(), self.options);
        self.job.submit(ctx, move || {
            let mut stats = text_stats::analyze(&input);
            stats.longest_word = shown(&stats.longest_word);
            let mut phrases = text_stats::frequencies(&input, &options);
            for phrase in &mut phrases {
                phrase.text = shown(&phrase.text);
            }
            Outcome { stats, phrases, size: options.size }
        });
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.run(ctx);
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(text) = input_header(ui, "Text", "", &self.input) {
            self.set_input(&ctx, text);
        }
        if self.input.edit(ui, "stats-input", "Type or paste text, or drop a text file here") {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy();
        let result = self.job.result();
        header(ui, "Statistics", if busy { "Working…" } else { "" }, |ui| {
            if action(ui, "Copy stats", !busy && result.is_some())
                && let Some(outcome) = &result
            {
                copy(ui.ctx(), &summary(&outcome.stats));
            }
        });
        let Some(Outcome { stats, phrases, size }) = result else {
            if !busy {
                placeholder(ui, "Counts and frequent words appear here");
            }
            return;
        };
        ScrollArea::vertical().id_salt("stats-output").auto_shrink(false).show(ui, |ui| {
            for (title, rows) in groups(stats) {
                header(ui, title, "", |_| {});
                counts(ui, &rows);
            }
            let title = match size {
                1 => "Most frequent words",
                2 => "Most frequent two-word phrases",
                _ => "Most frequent three-word phrases",
            };
            header(ui, title, "", |_| {});
            frequencies(ui, phrases);
        });
    }
}

/// A name, a value and what the value means.
type Row = (&'static str, String, &'static str);

fn groups(stats: &Stats) -> [(&'static str, Vec<Row>); 4] {
    let words = stats.words > 0;
    let average = if words { format!("{:.1}", stats.average_word_length) } else { "—".into() };
    let longest = if words { stats.longest_word.clone() } else { "—".into() };
    [
        (
            "Characters",
            vec![
                ("Characters", grouped(stats.characters), "As people count them: an emoji is one."),
                ("Without whitespace", grouped(stats.characters_without_spaces), ""),
                ("Letters", grouped(stats.letters), ""),
                ("Digits", grouped(stats.digits), ""),
                ("Punctuation", grouped(stats.punctuation), ""),
                ("Symbols", grouped(stats.symbols), ""),
                ("Whitespace", grouped(stats.whitespace), ""),
                ("Other", grouped(stats.other), "Combining accents, joiners and so on."),
            ],
        ),
        (
            "Words",
            vec![
                ("Words", grouped(stats.words), ""),
                ("Unique words", grouped(stats.unique_words), "Ignoring case."),
                ("Average length", average, ""),
                ("Longest word", longest, ""),
            ],
        ),
        (
            "Structure",
            vec![
                ("Lines", grouped(stats.lines), "A final line break does not start a new one."),
                ("Lines with text", grouped(stats.non_blank_lines), ""),
                ("Sentences", grouped(stats.sentences), "Approximate."),
                ("Paragraphs", grouped(stats.paragraphs), "Separated by blank lines."),
                ("Longest line", grouped(stats.longest_line), "In characters."),
            ],
        ),
        (
            "Size and time",
            vec![
                ("UTF-8 size", size_label(stats.bytes), "What files and most databases count."),
                ("Code points", grouped(stats.code_points), "What many character limits count."),
                ("UTF-16 units", grouped(stats.utf16_units), "What JavaScript and Java count."),
                ("Reading time", duration(stats.reading_seconds), "At 238 words a minute."),
                ("Speaking time", duration(stats.speaking_seconds), "At 150 words a minute."),
            ],
        ),
    ]
}

fn summary(stats: &Stats) -> String {
    format!(
        "Characters: {}\nCharacters (no spaces): {}\nLetters: {}\nDigits: {}\nWords: {}\n\
         Unique words: {}\nSentences: {}\nParagraphs: {}\nLines: {}\nBytes (UTF-8): {}\n\
         Reading time: {}",
        stats.characters,
        stats.characters_without_spaces,
        stats.letters,
        stats.digits,
        stats.words,
        stats.unique_words,
        stats.sentences,
        stats.paragraphs,
        stats.lines,
        stats.bytes,
        duration(stats.reading_seconds),
    )
}

/// Text, the width of its column, and the side of the column it is on.
type Cell = (Arc<Galley>, f32, Align);

fn lay_out(ui: &Ui, text: &str, style: TextStyle, color: Color32, width: f32) -> Arc<Galley> {
    ui.painter().layout(text.to_owned(), style.resolve(ui.style()), color, width)
}

/// The width of a column. Short ones are all the same, so that they line up between groups.
fn widest(texts: &[Arc<Galley>]) -> f32 {
    texts.iter().map(|text| text.size().x).fold(40.0, f32::max)
}

fn table(ui: &mut Ui, add: impl FnOnce(&mut Ui)) {
    Frame::new().inner_margin(Margin::symmetric(12, 8)).show(ui, |ui| {
        ui.spacing_mut().item_spacing = vec2(0.0, 2.0);
        add(ui);
    });
}

/// Not a `Grid`: that takes row heights from the frame before, so wrapped text would overlap
/// until it settles.
fn row(ui: &mut Ui, cells: &[Cell]) {
    let height = cells.iter().map(|(text, ..)| text.size().y).fold(ROW_HEIGHT, f32::max);
    let size = vec2(ui.available_width(), height);
    ui.allocate_ui_with_layout(size, Layout::left_to_right(Align::Center), |ui| {
        for (index, (text, width, side)) in cells.iter().enumerate() {
            let spare = (width - text.size().x).max(0.0);
            let before = if *side == Align::Max { spare } else { 0.0 };
            ui.add_space(before + if index > 0 { COLUMN_GAP } else { 0.0 });
            ui.label(text.clone());
            ui.add_space(spare - before);
        }
    });
}

fn counts(ui: &mut Ui, rows: &[Row]) {
    table(ui, |ui| {
        let full = ui.available_width();
        let beside_label = full - LABEL_WIDTH - COLUMN_GAP;
        let values = |width: f32| -> Vec<_> {
            rows.iter()
                .map(|(_, value, _)| lay_out(ui, value, TextStyle::Monospace, theme::FG, width))
                .collect()
        };
        // A long word wraps, which leaves room for the notes. A count never does.
        let room = beside_label - COLUMN_GAP - MIN_NOTE_WIDTH;
        let mut texts = values(room);
        let one_line = rows
            .iter()
            .zip(&texts)
            .all(|((.., note), text)| note.is_empty() || text.rows.len() == 1);
        let notes_beside = room >= MIN_VALUE_WIDTH && one_line;
        if !notes_beside {
            texts = values(beside_label);
        }
        let value_width = widest(&texts);
        let note_width = if notes_beside { beside_label - value_width - COLUMN_GAP } else { full };

        for ((label, _, note), value) in rows.iter().zip(texts) {
            let label = lay_out(ui, label, TextStyle::Body, theme::MUTED, LABEL_WIDTH);
            let mut cells =
                vec![(label, LABEL_WIDTH, Align::Min), (value, value_width, Align::Min)];
            if note.is_empty() {
                row(ui, &cells);
                continue;
            }
            let note = lay_out(ui, note, TextStyle::Small, theme::MUTED, note_width);
            if notes_beside {
                cells.push((note, note_width, Align::Min));
                row(ui, &cells);
            } else {
                row(ui, &cells);
                ui.label(note);
                ui.add_space(4.0);
            }
        }
    });
}

fn frequencies(ui: &mut Ui, phrases: &[Phrase]) {
    if phrases.is_empty() {
        Frame::new().inner_margin(Margin::symmetric(12, 10)).show(ui, |ui| {
            ui.label(RichText::new("No words match these options").color(theme::MUTED));
        });
        return;
    }
    table(ui, |ui| {
        let mono = |text: &str, color, width| lay_out(ui, text, TextStyle::Monospace, color, width);
        let counts: Vec<_> =
            phrases.iter().map(|p| mono(&grouped(p.count), theme::FG, f32::INFINITY)).collect();
        let shares: Vec<_> = phrases
            .iter()
            .map(|p| mono(&format!("{:.1}%", p.share * 100.0), theme::MUTED, f32::INFINITY))
            .collect();
        let (count_width, share_width) = (widest(&counts), widest(&shares));
        let text_width = ui.available_width() - count_width - share_width - 2.0 * COLUMN_GAP;
        let texts: Vec<_> = phrases.iter().map(|p| mono(&p.text, theme::FG, text_width)).collect();
        for ((count, share), text) in counts.into_iter().zip(shares).zip(texts) {
            row(
                ui,
                &[
                    (count, count_width, Align::Max),
                    (share, share_width, Align::Max),
                    (text, text_width, Align::Min),
                ],
            );
        }
    });
}

fn shown(word: &str) -> String {
    match clip(word, MAX_WORD_CHARS) {
        (start, 0) => start.to_owned(),
        (start, _) => format!("{start}…"),
    }
}

/// A count with a comma between every three digits.
fn grouped(count: usize) -> String {
    let digits = count.to_string();
    let mut out = String::new();
    for (index, digit) in digits.chars().enumerate() {
        if index > 0 && (digits.len() - index).is_multiple_of(3) {
            out.push(',');
        }
        out.push(digit);
    }
    out
}

impl Tool for TextStatsTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "stats-toolbar", |ui| {
            let sizes = [(1, "Words"), (2, "Two-word phrases"), (3, "Three-word phrases")];
            let mut changed = segmented(ui, &mut self.options.size, &sizes);
            ui.add_space(6.0);
            changed |=
                ui.checkbox(&mut self.options.ignore_common, "Ignore common words").changed();
            ui.add_space(6.0);
            let lengths = [
                (1, "Any"),
                (3, "3 or more characters"),
                (4, "4 or more characters"),
                (5, "5 or more characters"),
            ];
            changed |= dropdown(ui, "Word length", &mut self.options.min_length, &lengths);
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn groups_digits_in_threes() {
        for (count, text) in [(0, "0"), (999, "999"), (1000, "1,000"), (1234567, "1,234,567")] {
            assert_eq!(grouped(count), text);
        }
    }
}
