//! Read-only text of any size. Only the visible rows are laid out.

use eframe::egui::{Label, RichText, ScrollArea, Ui};

use super::document::Document;
use crate::theme;

const ROW_HEIGHT: f32 = 18.0;

pub fn viewer(ui: &mut Ui, id: &str, document: &Document) {
    let digits = document.line_count().to_string().len();
    ui.spacing_mut().item_spacing = [12.0, 0.0].into();
    ui.spacing_mut().interact_size.y = ROW_HEIGHT;
    ScrollArea::both().id_salt(id).auto_shrink(false).show_rows(
        ui,
        ROW_HEIGHT,
        document.line_count(),
        |ui, rows| {
            for index in rows {
                let (line, omitted) = document.line(index);
                ui.horizontal(|ui| {
                    ui.set_height(ROW_HEIGHT);
                    let number = format!(" {:>digits$}", index + 1);
                    ui.add(
                        Label::new(RichText::new(number).monospace().color(theme::FAINT))
                            .selectable(false),
                    );
                    ui.add(Label::new(RichText::new(line).monospace()).extend());
                    if omitted > 0 {
                        ui.label(RichText::new(more(omitted)).color(theme::MUTED));
                    }
                });
            }
        },
    );
}

pub fn more(omitted: usize) -> String {
    format!("… {omitted} more characters, included when you copy or save")
}
