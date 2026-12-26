use devtools_core::list::{self, Blanks, Duplicates, Ending, Options, Output, Sort};
use eframe::egui::{Checkbox, Context, Ui};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    dropdown, input_header, output_header, placeholder, split, strips, toolbar,
};
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

#[derive(Default)]
pub struct ListTool {
    input: TextPane,
    options: Options,
    job: Job<Outcome>,
}

struct Outcome {
    output: TextPane,
    lines: String,
    warnings: Vec<String>,
}

impl Outcome {
    fn new(output: Output, options: &Options) -> Self {
        let mut warnings = Vec::new();
        if output.ending == Ending::Mixed && !options.strip_cr {
            warnings.push("The lines ended in different ways. Now they all end with \\n.".into());
        }
        if output.lookalikes > 0 {
            warnings.push(format!(
                "{} lines look the same as another one but are encoded differently, such as é as \
                 one character or as two. Duplicates treats them as the same line.",
                output.lookalikes
            ));
        }
        let unit = if output.lines_out == 1 { "line" } else { "lines" };
        Self {
            lines: format!("{} → {} {unit}", output.lines_in, output.lines_out),
            output: output.text.into(),
            warnings,
        }
    }
}

impl ListTool {
    fn run(&mut self, ctx: &Context) {
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let (input, options) = (self.input.shared(), self.options);
        self.job.submit(ctx, move || Outcome::new(list::run(&input, &options), &options));
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.run(ctx);
    }

    fn options_ui(&mut self, ui: &mut Ui) -> bool {
        let options = &mut self.options;
        let sorts = [
            (Some(Sort::Natural), "Natural"),
            (Some(Sort::Alphabetical), "Alphabetical"),
            (Some(Sort::CodePoint), "Code point"),
            (Some(Sort::Length), "Length"),
            (None, "Off"),
        ];
        let mut changed = dropdown(ui, "Sort", &mut options.sort, &sorts);
        let sorted = options.sort.is_some();
        changed |=
            ui.add_enabled(sorted, Checkbox::new(&mut options.descending, "Descending")).changed();
        ui.add_enabled_ui(sorted, |ui| {
            let blanks = [
                (Blanks::InOrder, "In order"),
                (Blanks::First, "First"),
                (Blanks::Last, "Last"),
                (Blanks::Remove, "Remove"),
            ];
            changed |= dropdown(ui, "Blank lines", &mut options.blanks, &blanks);
        });
        ui.add_space(6.0);

        let duplicates = [
            (Duplicates::Keep, "Keep"),
            (Duplicates::Remove, "Remove"),
            (Duplicates::OnlyRepeated, "Only repeated lines"),
            (Duplicates::OnlyUnique, "Only unique lines"),
            (Duplicates::Count, "Count"),
        ];
        changed |= dropdown(ui, "Duplicates", &mut options.duplicates, &duplicates);
        // With the other two, there is nothing to choose from.
        let chooses = !matches!(options.duplicates, Duplicates::Keep | Duplicates::OnlyUnique);
        changed |= ui
            .add_enabled(chooses, Checkbox::new(&mut options.keep_last, "Keep the last one"))
            .changed();
        ui.add_space(6.0);

        changed |= ui.checkbox(&mut options.case_sensitive, "Case-sensitive").changed();
        ui.add_space(6.0);
        changed |= ui.checkbox(&mut options.trim.start, "Trim start").changed();
        changed |= ui.checkbox(&mut options.trim.end, "Trim end").changed();
        changed |= ui.checkbox(&mut options.trim.inner, "Single spaces").changed();
        changed |= ui
            .checkbox(&mut options.strip_cr, "Strip \\r")
            .on_hover_text("Turn Windows line endings into \\n")
            .changed();
        changed
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if let Some(text) = input_header(ui, "Input", "", &self.input) {
            self.set_input(&ctx, text);
        }
        if self.input.edit(ui, "list-input", "Paste a list, one item per line, or drop a file here")
        {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy();
        let Some(outcome) = self.job.result() else {
            output_header(ui, if busy { "Working…" } else { "" }, None, "");
            if !busy {
                placeholder(ui, "The list appears here");
            }
            return;
        };
        let note = if busy { "Working…" } else { &outcome.lines };
        output_header(ui, note, (!busy).then_some(&outcome.output), "list.txt");
        let warnings: Vec<_> =
            outcome.warnings.iter().map(|text| (theme::WARN, text.as_str())).collect();
        strips(ui, "list-warnings", &warnings);
        outcome.output.show(ui, "list-output");
    }
}

impl Tool for ListTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "list-toolbar", |ui| {
            if self.options_ui(ui) {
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
