//! The Cmd/Ctrl+K command palette.

use eframe::egui::{
    Align2, Button, Color32, Context, Frame, Id, Key, Margin, Modal, Modifiers, RichText, TextEdit,
    Vec2,
};

use crate::registry::TOOLS;
use crate::theme;

#[derive(Default)]
pub struct Palette {
    open: bool,
    query: String,
    selected: usize,
}

impl Palette {
    pub fn toggle(&mut self) {
        *self = Self { open: !self.open, ..Self::default() };
    }

    /// Show the palette if it is open. Returns the chosen tool.
    pub fn show(&mut self, ctx: &Context) -> Option<usize> {
        if !self.open {
            return None;
        }
        let found = matches(&self.query);
        let last = found.len().saturating_sub(1);
        // Taken before the text field sees them, or it would move its cursor.
        let mut chosen = None;
        ctx.input_mut(|input| {
            if input.consume_key(Modifiers::NONE, Key::ArrowDown) {
                self.selected = if self.selected >= last { 0 } else { self.selected + 1 };
            }
            if input.consume_key(Modifiers::NONE, Key::ArrowUp) {
                self.selected = if self.selected == 0 { last } else { self.selected - 1 };
            }
            if input.consume_key(Modifiers::NONE, Key::Enter) {
                chosen = found.get(self.selected).copied();
            }
        });

        let id = Id::unique("palette");
        let frame = Frame::new()
            .fill(theme::SURFACE)
            .stroke(theme::HAIRLINE)
            .corner_radius(theme::PANEL_RADIUS);
        let width = (ctx.content_rect().width() - 32.0).min(560.0);
        let modal = Modal::new(id)
            .area(Modal::default_area(id).anchor(Align2::CENTER_TOP, Vec2::new(0.0, 96.0)))
            .backdrop_color(Color32::from_rgba_unmultiplied(10, 10, 12, 191))
            .frame(frame)
            .show(ctx, |ui| {
                ui.set_width(width);
                ui.spacing_mut().item_spacing.y = 0.0;
                let field = ui.add(
                    TextEdit::singleline(&mut self.query)
                        .id(Id::unique("palette-query"))
                        .hint_text("Go to a tool")
                        .frame(Frame::new().inner_margin(Margin::symmetric(12, 11)))
                        .desired_width(f32::INFINITY),
                );
                field.request_focus();
                if field.changed() {
                    self.selected = 0;
                }
                ui.painter().hline(field.rect.x_range(), field.rect.bottom(), theme::HAIRLINE);
                Frame::new().inner_margin(Margin::same(4)).show(ui, |ui| {
                    let found = matches(&self.query);
                    if found.is_empty() {
                        ui.add_space(8.0);
                        ui.label(RichText::new("  No tool matches").color(theme::MUTED));
                        ui.add_space(8.0);
                    }
                    for (row, tool) in found.into_iter().enumerate() {
                        let selected = row == self.selected;
                        let color = if selected { theme::ACCENT } else { theme::FG };
                        let blurb = RichText::new(TOOLS[tool].blurb).small().color(theme::MUTED);
                        let button = Button::selectable(
                            selected,
                            (RichText::new(TOOLS[tool].title).color(color), blurb),
                        )
                        .fill(if selected { theme::SURFACE_2 } else { theme::SURFACE })
                        .min_size(Vec2::new(ui.available_width(), 32.0));
                        if ui.add(button).clicked() {
                            chosen = Some(tool);
                        }
                    }
                });
            });
        if chosen.is_some() || modal.should_close() {
            *self = Self::default();
        }
        chosen
    }
}

/// Tools matching every word of the query, title matches first.
pub fn matches(query: &str) -> Vec<usize> {
    let query = query.to_lowercase();
    let words: Vec<&str> = query.split_whitespace().collect();
    let mut found: Vec<(bool, usize)> = Vec::new();
    for (index, tool) in TOOLS.iter().enumerate() {
        let title = tool.title.to_lowercase();
        let in_title = words.iter().all(|word| title.contains(word));
        let anywhere = words.iter().all(|word| {
            title.contains(word) || tool.keywords.iter().any(|keyword| keyword.contains(word))
        });
        if anywhere {
            found.push((!in_title, index));
        }
    }
    found.sort();
    found.into_iter().map(|(_, index)| index).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn titles(query: &str) -> Vec<&'static str> {
        matches(query).into_iter().map(|i| TOOLS[i].title).collect()
    }

    #[test]
    fn an_empty_query_lists_everything_in_order() {
        assert_eq!(titles("  "), TOOLS.iter().map(|t| t.title).collect::<Vec<_>>());
    }

    #[test]
    fn matches_titles_and_keywords_in_any_case() {
        assert_eq!(titles("JSON"), ["JSON Formatter", "YAML / TOML / JSON"]);
        assert_eq!(titles("minify"), ["JSON Formatter"]);
        assert_eq!(titles("b64"), ["Base64"]);
        assert_eq!(titles("compare text"), ["Diff Checker"]);
        assert!(titles("zzz").is_empty());
    }

    #[test]
    fn puts_title_matches_before_keyword_matches() {
        // Every tool can format, encode or check something; titles win.
        assert_eq!(titles("format").first(), Some(&"JSON Formatter"));
        assert_eq!(titles("check").first(), Some(&"Diff Checker"));
    }
}
