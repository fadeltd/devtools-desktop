//! Buttons, headers and the two-pane layout shared by every tool.

use eframe::egui::{
    self, Align, Button, Color32, ComboBox, Frame, Layout, Margin, Panel, Rect, RichText, Stroke,
    TextStyle, Ui, UiBuilder, Vec2,
};

use super::text_pane::TextPane;
use crate::{files, notice, theme};

/// Below this width, two panes sit on top of each other.
const STACK_BELOW: f32 = 640.0;

/// A row of controls across the top of a tool.
pub fn toolbar(ui: &mut Ui, id: &str, add: impl FnOnce(&mut Ui)) {
    Panel::top(egui::Id::unique(id))
        .frame(Frame::new().fill(theme::BG).inner_margin(Margin::symmetric(12, 8)))
        .show(ui, |ui| ui.horizontal_wrapped(add));
}

/// A pane's title bar, with actions on the right.
pub fn header(ui: &mut Ui, title: &str, note: &str, actions: impl FnOnce(&mut Ui)) {
    let size = Vec2::new(ui.available_width(), 36.0);
    let (rect, _) = ui.allocate_exact_size(size, egui::Sense::hover());
    ui.painter().rect_filled(rect, 0.0, theme::SURFACE);
    ui.painter().hline(rect.x_range(), rect.bottom() - 0.5, theme::HAIRLINE);
    let inner = rect.shrink2(Vec2::new(8.0, 0.0));
    ui.scope_builder(
        UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)),
        |ui| {
            ui.spacing_mut().item_spacing.x = 2.0;
            actions(ui);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                ui.label(RichText::new(title).color(theme::MUTED));
                ui.add(
                    egui::Label::new(RichText::new(note).small().color(theme::MUTED)).truncate(),
                );
            });
        },
    );
}

/// The title bar of an input. Returns the text that should replace it.
pub fn input_header(ui: &mut Ui, title: &str, note: &str, input: &TextPane) -> Option<String> {
    let ctx = ui.ctx().clone();
    let note = if input.is_read_only() { "Large text, read-only" } else { note };
    let mut replacement = None;
    header(ui, title, note, |ui| {
        if action(ui, "Clear", !input.is_empty()) {
            replacement = Some(String::new());
        }
        if action(ui, "Open…", true)
            && let Some(file) = open(&ctx)
        {
            replacement = files::to_text(file).map_err(|error| notice::error(&ctx, error)).ok();
        }
        if action(ui, "Paste", true) {
            replacement = paste(&ctx);
        }
    });
    replacement
}

/// The title bar of a result, which can be copied and saved once it is there.
pub fn output_header(ui: &mut Ui, note: &str, output: Option<&TextPane>, file_name: &str) {
    header(ui, "Output", note, |ui| {
        let save_clicked = action(ui, "Save…", output.is_some());
        let copy_clicked = action(ui, "Copy", output.is_some());
        let Some(output) = output else { return };
        if save_clicked {
            save(ui.ctx(), file_name, output.text().as_bytes());
        }
        if copy_clicked {
            copy(ui.ctx(), output.text());
        }
    });
}

/// Marks a tool that handles secrets. Those tools have no Save button.
pub fn not_saved(ui: &mut Ui) {
    Frame::new()
        .stroke(theme::HAIRLINE)
        .corner_radius(theme::CONTROL_RADIUS)
        .inner_margin(Margin::symmetric(8, 3))
        .show(ui, |ui| ui.label(RichText::new("Not saved").small().color(theme::MUTED)))
        .response
        .on_hover_text(
            "What you enter here stays in memory. It is never written to disk or sent anywhere, \
             and Clear removes it. Copying puts it on your clipboard.",
        );
}

/// A borderless button for headers.
pub fn action(ui: &mut Ui, label: &str, enabled: bool) -> bool {
    let button = Button::new(RichText::new(label).color(theme::FG)).frame_when_inactive(false);
    ui.add_enabled(enabled, button).clicked()
}

/// Start a new row if a group of widgets does not fit in this one. A toolbar
/// wraps single widgets by itself, but a group would run off the edge.
fn wrap_before(ui: &mut Ui, width: f32) {
    let at_start = ui.cursor().left() <= ui.max_rect().left();
    if ui.layout().main_wrap() && !at_start && width > ui.available_size_before_wrap().x {
        ui.end_row();
    }
}

fn text_width(ui: &Ui, text: &str) -> f32 {
    let font = TextStyle::Button.resolve(ui.style());
    ui.painter().layout_no_wrap(text.to_owned(), font, theme::FG).size().x
}

fn segments_width<T>(ui: &Ui, options: &[(T, &str)]) -> f32 {
    let padding = 2.0 * ui.spacing().button_padding.x;
    options.iter().map(|(_, label)| text_width(ui, label) + padding).sum()
}

/// One choice out of a few, with a name before it that stays in the same row.
pub fn labelled_segments<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    wrap_before(ui, text_width(ui, label) + 12.0 + segments_width(ui, options));
    ui.label(RichText::new(label).color(theme::MUTED));
    segmented(ui, value, options)
}

/// One choice out of a few. Returns whether it changed.
pub fn segmented<T: PartialEq + Copy>(ui: &mut Ui, value: &mut T, options: &[(T, &str)]) -> bool {
    let before = *value;
    wrap_before(ui, segments_width(ui, options));
    Frame::new().stroke(theme::HAIRLINE).corner_radius(theme::CONTROL_RADIUS).show(ui, |ui| {
        ui.spacing_mut().item_spacing.x = 0.0;
        ui.horizontal(|ui| {
            for (option, label) in options {
                let selected = *value == *option;
                let text =
                    RichText::new(*label).color(if selected { theme::FG } else { theme::MUTED });
                let mut button = Button::selectable(selected, text);
                if selected {
                    button = button
                        .fill(theme::SURFACE_2)
                        .stroke(Stroke::new(1.0, theme::BORDER_STRONG));
                }
                if ui.add(button).clicked() {
                    *value = *option;
                }
            }
        });
    });
    *value != before
}

/// One choice out of more than fit in a row. Returns whether it changed.
pub fn dropdown<T: PartialEq + Copy>(
    ui: &mut Ui,
    label: &str,
    value: &mut T,
    options: &[(T, &str)],
) -> bool {
    let before = *value;
    let selected = options.iter().find(|(option, _)| option == value).map_or("", |(_, name)| name);
    menu(ui, label, selected, |ui| {
        for (option, name) in options {
            ui.selectable_value(value, *option, *name);
        }
    });
    *value != before
}

/// A dropdown whose choices are only made while it is open.
pub fn menu(ui: &mut Ui, label: &str, selected: &str, choices: impl FnOnce(&mut Ui)) {
    wrap_before(ui, text_width(ui, label) + 12.0 + ui.spacing().combo_width);
    ui.horizontal(|ui| {
        let name = ui.label(RichText::new(label).color(theme::MUTED));
        ComboBox::from_id_salt(label)
            .selected_text(selected)
            .show_ui(ui, choices)
            .response
            .labelled_by(name.id);
    });
}

/// Two equal panes, side by side or stacked. `add` runs with 0, then 1.
pub fn split(ui: &mut Ui, mut add: impl FnMut(&mut Ui, usize)) {
    let area = ui.available_rect_before_wrap();
    let (first, second) = if area.width() < STACK_BELOW {
        area.split_top_bottom_at_fraction(0.5)
    } else {
        area.split_left_right_at_fraction(0.5)
    };
    for (index, rect) in [first, second].into_iter().enumerate() {
        ui.scope_builder(UiBuilder::new().id_salt(index).max_rect(rect), |ui| {
            ui.set_clip_rect(rect.intersect(ui.clip_rect()));
            ui.spacing_mut().item_spacing.y = 0.0;
            add(ui, index);
        });
    }
    if area.width() < STACK_BELOW {
        ui.painter().hline(area.x_range(), second.top() + 0.5, theme::HAIRLINE);
    } else {
        ui.painter().vline(second.left() + 0.5, area.y_range(), theme::HAIRLINE);
    }
    ui.allocate_rect(area, egui::Sense::hover());
}

/// A centred line in place of content.
pub fn placeholder(ui: &mut Ui, text: &str) {
    ui.centered_and_justified(|ui| ui.label(RichText::new(text).color(theme::MUTED)));
}

/// A coloured strip for something worth knowing about a result.
pub fn strip(ui: &mut Ui, color: Color32, text: &str) {
    Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(12, 6)).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.label(RichText::new(text).color(color));
    });
}

/// Strips below a result. Many of them scroll instead of covering it.
pub fn strips(ui: &mut Ui, id: &str, strips: &[(Color32, &str)]) {
    if strips.is_empty() {
        return;
    }
    let most = ui.available_height() * 0.4;
    Panel::bottom(egui::Id::unique(id)).frame(Frame::NONE).show(ui, |ui| {
        egui::ScrollArea::vertical().max_height(most).min_scrolled_height(most).show(ui, |ui| {
            for (color, text) in strips {
                strip(ui, *color, text);
            }
        });
    });
}

/// The keyboard focus ring around a pane.
pub fn focus_ring(ui: &Ui, rect: Rect) {
    ui.painter().rect_stroke(rect, 0.0, Stroke::new(2.0, theme::ACCENT), egui::StrokeKind::Inside);
}

pub fn copy(ctx: &egui::Context, text: &str) {
    ctx.copy_text(text.to_owned());
    notice::info(ctx, "Copied");
}

pub fn paste(ctx: &egui::Context) -> Option<String> {
    match arboard::Clipboard::new().and_then(|mut clipboard| clipboard.get_text()) {
        Ok(text) => Some(as_pasted(text)),
        Err(_) => {
            notice::error(ctx, "There is no text on the clipboard");
            None
        }
    }
}

/// The keyboard shortcut turns Windows line breaks into `\n` before the app
/// sees them, so the button does too. Otherwise the same clipboard would encode
/// to different Base64. Opened files keep their line breaks.
fn as_pasted(text: String) -> String {
    text.replace("\r\n", "\n")
}

/// Ask for a file and read it.
pub fn open(ctx: &egui::Context) -> Option<files::OpenedFile> {
    let path = rfd::FileDialog::new().pick_file()?;
    files::read(&path).map_err(|error| notice::error(ctx, error)).ok()
}

/// Ask where to save. Nothing reaches the disk any other way.
pub fn save(ctx: &egui::Context, name: &str, bytes: &[u8]) {
    let Some(path) = rfd::FileDialog::new().set_file_name(name).save_file() else { return };
    match std::fs::write(&path, bytes) {
        Ok(()) => notice::info(ctx, "Saved"),
        Err(error) => notice::error(ctx, format!("Could not save the file: {error}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_paste_button_gives_the_same_text_as_the_shortcut() {
        assert_eq!(as_pasted("a\r\nb\n\r\n".into()), "a\nb\n\n");
        assert_eq!(as_pasted("a\rb".into()), "a\rb");
    }
}
