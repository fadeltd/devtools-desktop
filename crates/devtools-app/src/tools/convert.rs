use devtools_core::ToolError;
use devtools_core::convert::{self, Format, Options};
use devtools_core::json::Style;
use eframe::egui::{Button, Color32, Context, ScrollArea, Ui};

use crate::files::{self, OpenedFile};
use crate::job::Job;
use crate::registry::Tool;
use crate::widgets::controls::{
    input_header, labelled_segments, menu, output_header, placeholder, segmented, split, strips,
    toolbar,
};
use crate::widgets::error_view::{Excerpt, error_view, excerpt};
use crate::widgets::text_pane::TextPane;
use crate::{notice, theme};

/// A menu lays out all of its items while it is open.
const MAX_LISTED_DOCUMENTS: usize = 1000;

pub struct ConvertTool {
    /// `None` to detect it.
    from: Option<Format>,
    to: Format,
    json_style: Style,
    yaml_style: Style,
    document: Option<usize>,
    input: TextPane,
    job: Job<Conversion>,
}

struct Conversion {
    detected: Option<Format>,
    documents: usize,
    outcome: Outcome,
}

enum Outcome {
    Empty,
    SameFormat,
    Converted { output: TextPane, strips: Vec<(Color32, String)> },
    Failed(Vec<(ToolError, Option<Excerpt>)>),
}

impl Conversion {
    fn new(input: &str, options: &Options) -> Self {
        let result = convert::convert(input, options);
        let outcome = match result.outcome {
            convert::Outcome::Empty => Outcome::Empty,
            convert::Outcome::SameFormat => Outcome::SameFormat,
            convert::Outcome::Converted { text, warnings, notes } => Outcome::Converted {
                output: text.into(),
                strips: (warnings.into_iter().map(|text| (theme::WARN, text)))
                    .chain(notes.into_iter().map(|text| (theme::MUTED, text)))
                    .collect(),
            },
            convert::Outcome::Failed(errors) => {
                let with_excerpt = |error: ToolError| {
                    let excerpt = error.position.map(|position| excerpt(input, position));
                    (error, excerpt)
                };
                Outcome::Failed(errors.into_iter().map(with_excerpt).collect())
            }
        };
        Self { detected: result.detected, documents: result.documents, outcome }
    }
}

impl Default for ConvertTool {
    fn default() -> Self {
        Self {
            from: None,
            to: Format::Json,
            json_style: Style::Two,
            yaml_style: Style::Two,
            document: None,
            input: TextPane::default(),
            job: Job::default(),
        }
    }
}

impl ConvertTool {
    fn run(&mut self, ctx: &Context) {
        if self.input.is_empty() {
            self.job.clear();
            return;
        }
        let style = if self.to == Format::Yaml { self.yaml_style } else { self.json_style };
        let options = Options { from: self.from, to: self.to, style, document: self.document };
        let input = self.input.shared();
        self.job.submit(ctx, move || Conversion::new(&input, &options));
    }

    fn set_input(&mut self, ctx: &Context, text: String) {
        self.input = text.into();
        self.document = None;
        self.run(ctx);
    }

    /// Turn around, with the current result as the new input. Without a
    /// result, the input stays.
    fn swap(&mut self, ctx: &Context) {
        let mut detected = None;
        if let Some(conversion) = self.job.result() {
            detected = conversion.detected;
            if let Outcome::Converted { output, .. } = &mut conversion.outcome
                && !output.is_empty()
            {
                self.input = std::mem::take(output);
            }
        }
        let other = if self.to == Format::Json { Format::Yaml } else { Format::Json };
        let from = self.from.or(detected).filter(|from| *from != self.to).unwrap_or(other);
        self.from = Some(self.to);
        self.to = from;
        self.document = None;
        // The old result is now the input; keep it from flashing as output.
        self.job.clear();
        self.run(ctx);
    }

    fn options_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let formats = [Format::Yaml, Format::Json, Format::Toml];
        let mut from = vec![(None, "Auto")];
        from.extend(formats.map(|format| (Some(format), format.name())));
        let mut changed = labelled_segments(ui, "From", &mut self.from, &from);
        let result = self.job.result();
        let documents = result.as_ref().map_or(0, |conversion| conversion.documents);
        let picked = self.document.is_some_and(|picked| picked < documents);
        // The result has only one of the documents, and would replace them all.
        let loses_documents = documents > 1
            && picked
            && result.is_some_and(|c| matches!(c.outcome, Outcome::Converted { .. }));
        let swap = ui.add_enabled(!self.job.busy() && !loses_documents, Button::new("Swap"));
        let swap = if loses_documents {
            swap.on_disabled_hover_text("Swap would drop the other documents")
        } else {
            swap
        };
        if swap.clicked() {
            self.swap(&ctx);
        }
        let to = formats.map(|format| (format, format.name()));
        changed |= labelled_segments(ui, "To", &mut self.to, &to);
        ui.add_space(6.0);

        let styles = [
            (Style::Two, "2 spaces"),
            (Style::Four, "4 spaces"),
            (Style::Tab, "Tabs"),
            (Style::Minified, "Minify"),
        ];
        changed |= match self.to {
            Format::Json => segmented(ui, &mut self.json_style, &styles),
            Format::Yaml => segmented(ui, &mut self.yaml_style, &styles[..2]),
            Format::Toml => false,
        };

        if documents > 1 {
            ui.add_space(6.0);
            changed |= pick_document(ui, &mut self.document, documents);
        }
        if changed {
            self.run(&ctx);
        }
    }

    fn input_ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        let detected = match self.job.result() {
            Some(Conversion { detected: Some(format), .. }) if self.from.is_none() => {
                format!("Detected {}", format.name())
            }
            _ => String::new(),
        };
        if let Some(text) = input_header(ui, "Input", &detected, &self.input) {
            self.set_input(&ctx, text);
        }
        if self.input.edit(ui, "convert-input", "Paste YAML, TOML or JSON, or drop a file here") {
            self.run(&ctx);
        }
    }

    fn output_ui(&mut self, ui: &mut Ui) {
        let busy = self.job.busy();
        let file_name = match self.to {
            Format::Yaml => "converted.yaml",
            Format::Json => "converted.json",
            Format::Toml => "converted.toml",
        };
        let result = self.job.result();
        let output = match &result {
            Some(Conversion { outcome: Outcome::Converted { output, .. }, .. }) if !busy => {
                Some(output)
            }
            _ => None,
        };
        output_header(ui, if busy { "Working…" } else { "" }, output, file_name);
        match result.map(|conversion| (&conversion.outcome, conversion.detected)) {
            Some((Outcome::Converted { output, strips: notes }, _)) => {
                let notes: Vec<_> =
                    notes.iter().map(|(color, text)| (*color, text.as_str())).collect();
                strips(ui, "convert-notes", &notes);
                output.show(ui, "convert-output");
            }
            Some((Outcome::Failed(errors), _)) => {
                ScrollArea::vertical().id_salt("convert-errors").auto_shrink(false).show(
                    ui,
                    |ui| {
                        for (error, excerpt) in errors {
                            error_view(ui, error, excerpt.as_ref());
                        }
                    },
                );
            }
            None if busy => {}
            Some((Outcome::SameFormat, Some(format))) => {
                let name = format.name();
                placeholder(
                    ui,
                    &format!("This is already {name}. Choose another format under To."),
                );
            }
            Some(_) => placeholder(ui, "There is nothing here to convert"),
            None => placeholder(ui, "The converted text appears here"),
        }
    }
}

fn pick_document(ui: &mut Ui, picked: &mut Option<usize>, documents: usize) -> bool {
    let before = *picked;
    let name = |index: usize| format!("{} of {documents}", index + 1);
    // While typing, a document can be gone for a moment.
    let shown = picked.filter(|index| *index < documents).map_or("All".into(), name);
    menu(ui, "Document", &shown, |ui| {
        ui.selectable_value(picked, None, "All");
        for index in 0..documents.min(MAX_LISTED_DOCUMENTS) {
            ui.selectable_value(picked, Some(index), name(index));
        }
        if documents > MAX_LISTED_DOCUMENTS {
            ui.label(format!("Only the first {MAX_LISTED_DOCUMENTS} are listed"));
        }
    });
    *picked != before
}

impl Tool for ConvertTool {
    fn ui(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        self.job.poll(&ctx);
        toolbar(ui, "convert-toolbar", |ui| self.options_ui(ui));
        split(ui, |ui, side| if side == 0 { self.input_ui(ui) } else { self.output_ui(ui) });
    }

    fn accept_files(&mut self, ctx: &Context, mut files: Vec<OpenedFile>) {
        match files::to_text(files.swap_remove(0)) {
            Ok(text) => self.set_input(ctx, text),
            Err(error) => notice::error(ctx, error),
        }
    }
}
