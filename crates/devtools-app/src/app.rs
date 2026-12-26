//! The window: sidebar, current tool, footer, palette and file drops.

use eframe::egui::{
    self, Align, Button, CentralPanel, Color32, Context, Frame, Id, Key, KeyboardShortcut, LayerId,
    Layout, Margin, Modifiers, Order, Panel, RichText, Ui, Vec2,
};

use crate::palette::Palette;
use crate::registry::{TOOLS, Tool};
use crate::{files, notice, theme};

const PALETTE_SHORTCUT: KeyboardShortcut = KeyboardShortcut::new(Modifiers::COMMAND, Key::K);
/// Below this width, the palette button replaces the sidebar.
const HIDE_SIDEBAR_BELOW: f32 = 720.0;

pub struct App {
    tools: Vec<Box<dyn Tool>>,
    current: usize,
    palette: Palette,
}

impl App {
    pub fn new(ctx: &Context) -> Self {
        theme::apply(ctx);
        Self {
            tools: TOOLS.iter().map(|tool| (tool.create)()).collect(),
            current: 0,
            palette: Palette::default(),
        }
    }

    pub fn show(&mut self, ui: &mut Ui) {
        let ctx = ui.ctx().clone();
        if ctx.input_mut(|input| input.consume_shortcut(&PALETTE_SHORTCUT)) {
            self.palette.toggle();
        }
        self.accept_drops(&ctx);

        if ui.available_width() < HIDE_SIDEBAR_BELOW {
            self.top_bar(ui);
        } else {
            self.sidebar(ui);
        }
        footer(ui);
        CentralPanel::default()
            .frame(Frame::new().fill(theme::BG))
            .show(ui, |ui| self.tools[self.current].ui(ui));

        if let Some(chosen) = self.palette.show(&ctx) {
            self.current = chosen;
        }
        drop_hint(&ctx, TOOLS[self.current].title);
    }

    fn sidebar(&mut self, ui: &mut Ui) {
        Panel::left("sidebar")
            .exact_size(208.0)
            .resizable(false)
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin::same(8)))
            .show(ui, |ui| {
                ui.spacing_mut().item_spacing.y = 2.0;
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.add_space(4.0);
                    ui.heading("DevTools");
                });
                ui.add_space(6.0);
                self.palette_button(ui, "Go to a tool");
                ui.add_space(8.0);
                for (index, tool) in TOOLS.iter().enumerate() {
                    let current = index == self.current;
                    let color = if current { theme::FG } else { theme::MUTED };
                    let button = Button::selectable(
                        current,
                        (RichText::new(tool.title).color(color), egui::Atom::grow()),
                    )
                    .fill(if current { theme::SURFACE_2 } else { theme::SURFACE })
                    .min_size(Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT));
                    let response = ui.add(button);
                    if current {
                        let mut tick = response.rect;
                        tick.set_width(2.0);
                        ui.painter().rect_filled(tick, 0.0, theme::ACCENT);
                    }
                    if response.clicked() {
                        self.current = index;
                    }
                }
            });
    }

    fn top_bar(&mut self, ui: &mut Ui) {
        Panel::top("top-bar")
            .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin::same(8)))
            .show(ui, |ui| self.palette_button(ui, TOOLS[self.current].title));
    }

    fn palette_button(&mut self, ui: &mut Ui, label: &str) {
        let shortcut =
            RichText::new(ui.ctx().format_shortcut(&PALETTE_SHORTCUT)).small().color(theme::MUTED);
        let button = Button::new((RichText::new(label), egui::Atom::grow(), shortcut))
            .min_size(Vec2::new(ui.available_width(), theme::CONTROL_HEIGHT));
        if ui.add(button).clicked() {
            self.palette.toggle();
        }
    }

    fn accept_drops(&mut self, ctx: &Context) {
        let dropped = ctx.input_mut(|input| std::mem::take(&mut input.raw.dropped_files));
        let mut opened = Vec::new();
        for file in dropped {
            match files::read(file.path()) {
                Ok(file) => opened.push(file),
                Err(error) => notice::error(ctx, error),
            }
        }
        if !opened.is_empty() {
            self.tools[self.current].accept_files(ctx, opened);
        }
    }
}

impl eframe::App for App {
    fn ui(&mut self, ui: &mut Ui, _frame: &mut eframe::Frame) {
        self.show(ui);
    }
}

fn footer(ui: &mut Ui) {
    Panel::bottom("footer")
        .exact_size(28.0)
        .frame(Frame::new().fill(theme::SURFACE).inner_margin(Margin::symmetric(12, 0)))
        .show(ui, |ui| {
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.label(RichText::new("Offline · Nothing saved").small().color(theme::MUTED));
                if let Some(notice) = notice::current(ui.ctx()) {
                    let color = if notice.is_error { theme::DEL } else { theme::FG };
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.add(
                            egui::Label::new(RichText::new(notice.text).color(color)).truncate(),
                        );
                    });
                }
            });
        });
}

/// Dim the window while a file hovers over it.
fn drop_hint(ctx: &Context, tool: &str) {
    if ctx.input(|input| input.raw.hovered_files.is_empty()) {
        return;
    }
    let area = ctx.content_rect();
    let painter = ctx.layer_painter(LayerId::new(Order::Foreground, Id::unique("drop-hint")));
    painter.rect_filled(area, 0.0, Color32::from_rgba_unmultiplied(10, 10, 12, 191));
    painter.text(
        area.center(),
        egui::Align2::CENTER_CENTER,
        format!("Drop to open in {tool}"),
        theme::semibold(16.0),
        theme::FG,
    );
}

#[cfg(test)]
mod tests {
    use std::path::{Path, PathBuf};
    use std::sync::Arc;
    use std::time::{Duration, Instant};

    use devtools_core::hash;
    use egui::accesskit::Role;
    use egui_kittest::Harness;
    use egui_kittest::kittest::{NodeT, Queryable};

    use super::*;

    #[derive(Debug)]
    struct Dropped(PathBuf);

    impl egui::DroppedFile for Dropped {
        fn path(&self) -> &Path {
            &self.0
        }
        fn bytes(&self) -> Result<Vec<u8>, String> {
            std::fs::read(&self.0).map_err(|e| e.to_string())
        }
    }

    fn harness_sized(width: f32, height: f32) -> Harness<'static, Option<App>> {
        harness_scaled(width, height, 1.0)
    }

    fn harness_scaled(width: f32, height: f32, scale: f32) -> Harness<'static, Option<App>> {
        let mut harness = Harness::builder()
            .with_size(Vec2::new(width, height))
            .with_pixels_per_point(scale)
            .build_ui_state(
                |ui, app: &mut Option<App>| {
                    app.get_or_insert_with(|| App::new(ui.ctx())).show(ui);
                },
                None,
            );
        // As eframe does, so Japanese and emoji come from the system's fonts.
        harness
            .ctx
            .add_font_provider(Arc::new(egui_system_font_provider::SystemFontProvider::new()));
        // Fonts set during the first frame apply from the next one.
        harness.run_steps(2);
        harness
    }

    fn harness() -> Harness<'static, Option<App>> {
        harness_sized(1180.0, 760.0)
    }

    fn shows(harness: &Harness<'static, Option<App>>, text: &str) -> bool {
        harness.query_all_by_label_contains(text).next().is_some()
            || harness.query_all_by_value(text).next().is_some()
    }

    /// Step until some text is on screen; engines answer from another thread.
    fn wait_for(harness: &mut Harness<'static, Option<App>>, text: &str) {
        let start = Instant::now();
        while !shows(harness, text) {
            assert!(start.elapsed() < Duration::from_secs(20), "never showed {text:?}");
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
        harness.step();
    }

    fn type_into(harness: &mut Harness<'static, Option<App>>, id: &'static str, text: &str) {
        harness.ctx.memory_mut(|memory| memory.request_focus(Id::unique(id)));
        harness.step();
        harness.event(egui::Event::Paste(text.into()));
        harness.step();
    }

    fn drop_files(harness: &mut Harness<'static, Option<App>>, files: &[(&str, &[u8])]) {
        let folder = std::env::temp_dir().join(format!(
            "devtools-drop-{}-{:?}",
            std::process::id(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(&folder).unwrap();
        for (name, bytes) in files {
            let path = folder.join(name);
            std::fs::write(&path, bytes).unwrap();
            harness.input_mut().dropped_files.push(Arc::new(Dropped(path)));
        }
        harness.step();
        std::fs::remove_dir_all(&folder).unwrap();
    }

    fn open_tool(harness: &mut Harness<'static, Option<App>>, query: &str) {
        harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
        harness.step();
        harness.step();
        harness.event(egui::Event::Text(query.into()));
        harness.step();
        harness.key_press(Key::Enter);
        harness.run_steps(2);
    }

    #[test]
    fn formats_json_as_it_is_typed_and_explains_errors() {
        let mut harness = harness();
        type_into(&mut harness, "json-input", r#"{"b":1,"a":[]}"#);
        wait_for(&mut harness, "{\n  \"b\": 1,\n  \"a\": []\n}");
        harness.get_by_label("Sort keys").click();
        harness.step();
        wait_for(&mut harness, "{\n  \"a\": [],\n  \"b\": 1\n}");
        type_into(&mut harness, "json-input", "x");
        wait_for(&mut harness, "Line 1, column 15");
    }

    #[test]
    fn the_palette_works_from_the_keyboard_alone() {
        let mut harness = harness();
        open_tool(&mut harness, "compare");
        harness.get_by_label("Swap sides");
        // Up wraps to the end of the list and down wraps back. Base64 is third.
        harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
        harness.run_steps(2);
        for key in [Key::ArrowUp, Key::ArrowDown, Key::ArrowDown, Key::ArrowDown] {
            harness.key_press(key);
            harness.step();
        }
        harness.key_press(Key::Enter);
        harness.run_steps(2);
        harness.get_by_label("URL-safe");
        // Escape closes it and changes nothing.
        harness.key_press_modifiers(Modifiers::COMMAND, Key::K);
        harness.run_steps(2);
        harness.key_press(Key::Escape);
        harness.run_steps(2);
        assert!(!shows(&harness, "Compare two texts"));
        harness.get_by_label("URL-safe");
    }

    #[test]
    fn a_dropped_binary_file_is_encoded_byte_for_byte() {
        let mut harness = harness();
        open_tool(&mut harness, "base64");
        drop_files(&mut harness, &[("pixel.bin", b"\xfb\xff\r\n")]);
        wait_for(&mut harness, "+/8NCg==");
        harness.get_by_label("pixel.bin");
    }

    #[test]
    fn a_file_that_is_not_text_leaves_the_input_alone() {
        let mut harness = harness();
        type_into(&mut harness, "json-input", "[1]");
        wait_for(&mut harness, "[\n  1\n]");
        drop_files(&mut harness, &[("photo.png", b"\x89PNG\r\n")]);
        wait_for(&mut harness, "photo.png is not UTF-8 text");
        assert!(shows(&harness, "[1]"));
    }

    #[test]
    fn two_dropped_files_become_the_two_sides_of_a_diff() {
        let mut harness = harness();
        open_tool(&mut harness, "diff");
        drop_files(&mut harness, &[("a.txt", b"one\r\ntwo\r\n"), ("b.txt", b"one\n2\n")]);
        wait_for(&mut harness, "~1");
        wait_for(&mut harness, "The line endings differ too");
    }

    #[test]
    fn swapping_base64_carries_the_result_over() {
        let mut harness = harness();
        open_tool(&mut harness, "base64");
        type_into(&mut harness, "base64-input", "héllo");
        wait_for(&mut harness, "aMOpbGxv");
        harness.get_by_label("Swap").click();
        harness.step();
        wait_for(&mut harness, "héllo");
        type_into(&mut harness, "base64-input", "$");
        wait_for(&mut harness, "Unexpected character '$'");
    }

    #[test]
    fn encodes_a_url_as_it_is_typed_and_swaps_back() {
        let mut harness = harness();
        open_tool(&mut harness, "url encoder");
        type_into(&mut harness, "url-input", "a b&c/é");
        wait_for(&mut harness, "a%20b%26c%2F%C3%A9");
        harness.get_by_label("Full URL").click();
        harness.step();
        wait_for(&mut harness, "a%20b&c/%C3%A9");
        harness.get_by_label("Swap").click();
        harness.step();
        wait_for(&mut harness, "a b&c/é");
    }

    #[test]
    fn explains_a_bad_escape_and_can_skip_it() {
        let mut harness = harness();
        open_tool(&mut harness, "url encoder");
        harness.get_by_label("Decode").click();
        harness.step();
        type_into(&mut harness, "url-input", "a%20b%G1");
        wait_for(&mut harness, "“%G1” is not a valid escape");
        wait_for(&mut harness, "Line 1, column 6");
        assert!(!shows(&harness, "Save as file"));
        harness.get_by_label("Skip malformed").click();
        harness.step();
        wait_for(&mut harness, "a b%G1");
        wait_for(&mut harness, "Left 1 malformed sequence as written");
    }

    #[test]
    fn url_escapes_that_are_not_text_can_be_saved() {
        let mut harness = harness();
        open_tool(&mut harness, "url encoder");
        harness.get_by_label("Decode").click();
        harness.step();
        type_into(&mut harness, "url-input", "caf%E9");
        wait_for(&mut harness, "“%E9” is an incomplete UTF-8 character");
        harness.get_by_label("Save as file…");
    }

    fn undo(harness: &mut Harness<'static, Option<App>>, id: &'static str) {
        harness.ctx.memory_mut(|memory| memory.request_focus(Id::unique(id)));
        harness.step();
        harness.key_press_modifiers(Modifiers::COMMAND, Key::Z);
        harness.run_steps(2);
    }

    const SHA256_ABC: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

    #[test]
    fn hashes_text_and_recognises_a_pasted_hash() {
        let mut harness = harness();
        open_tool(&mut harness, "sha256");
        harness.get_by_label("HMAC");
        type_into(&mut harness, "hash-input", "abc");
        wait_for(&mut harness, SHA256_ABC);
        assert!(shows(&harness, "900150983cd24fb0d6963f7d28e17f72"));
        type_into(&mut harness, "hash-expected", &format!("sha256:{}", SHA256_ABC.to_uppercase()));
        wait_for(&mut harness, "Matches SHA-256");
        harness.get_by_label("Base64url").click();
        harness.step();
        wait_for(&mut harness, "ungWv48Bz-pBQUDeXa4iI7ADYaOWF3qctBD_YfIAFa0");
        type_into(&mut harness, "hash-input", "d");
        wait_for(&mut harness, "No match");
    }

    #[test]
    fn points_out_the_newline_that_echo_adds() {
        let mut harness = harness();
        open_tool(&mut harness, "sha256");
        harness.get_by_label("HMAC");
        type_into(&mut harness, "hash-expected", SHA256_ABC);
        type_into(&mut harness, "hash-input", "abc\n");
        wait_for(&mut harness, "No match");
        wait_for(&mut harness, "Ends with a line break");
        harness.get_by_label("Ignore one final line break").click();
        harness.step();
        wait_for(&mut harness, "Matches SHA-256");
    }

    #[test]
    fn a_dropped_file_is_hashed_byte_for_byte() {
        let mut harness = harness();
        open_tool(&mut harness, "sha256");
        harness.get_by_label("HMAC");
        // printf '\xff\r\n' | md5
        drop_files(&mut harness, &[("pixel.bin", b"\xff\r\n")]);
        wait_for(&mut harness, "99bdabbc213b859aced015a18d1374a7");
        harness.get_by_label("pixel.bin");
        assert!(!shows(&harness, "Ends with a line break"));
    }

    #[test]
    fn signs_with_a_hidden_key_that_cannot_be_saved() {
        let mut harness = harness();
        open_tool(&mut harness, "hmac");
        assert!(!shows(&harness, "Not saved"));
        harness.get_by_label("HMAC").click();
        harness.step();
        harness.get_by_label("Not saved");
        type_into(&mut harness, "hash-input", "what do ya want for nothing?");
        wait_for(&mut harness, "Enter a key");
        type_into(&mut harness, "hash-key", "Jefe");
        wait_for(&mut harness, "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843");
        assert!(!shows(&harness, "Jefe"));
        assert!(!shows(&harness, "Save…"));
        harness.get_by_label("Show").click();
        harness.step();
        wait_for(&mut harness, "Jefe");
    }

    #[test]
    fn explains_a_bad_key_without_showing_it() {
        let mut harness = harness();
        open_tool(&mut harness, "hmac");
        harness.get_by_label("HMAC").click();
        harness.step();
        harness.get_by_label("Not saved");
        type_into(&mut harness, "hash-input", "abc");
        type_into(&mut harness, "hash-key", "4a6g");
        harness.get_by_label("Hex").click();
        harness.step();
        wait_for(&mut harness, "'g' is not a hex digit");
        wait_for(&mut harness, "Line 1, column 4");
        assert!(!shows(&harness, "4a6g"));
    }

    #[test]
    fn points_out_a_key_pasted_with_its_line_break() {
        let mut harness = harness();
        open_tool(&mut harness, "hmac");
        harness.get_by_label("HMAC").click();
        harness.step();
        harness.get_by_label("Not saved");
        type_into(&mut harness, "hash-input", "abc");
        type_into(&mut harness, "hash-key", "secret\n");
        wait_for(&mut harness, "The key starts or ends with a space");
    }

    #[test]
    fn a_cleared_key_cannot_be_brought_back() {
        let mut harness = harness();
        open_tool(&mut harness, "hmac");
        harness.get_by_label("HMAC").click();
        harness.step();
        harness.get_by_label("Show").click();
        harness.step();
        for (id, text) in [("hash-key", "hunter2"), ("hash-input", "my message")] {
            type_into(&mut harness, id, text);
            // The editor records an undo step once the text has settled.
            harness.run_steps(20);
            assert!(shows(&harness, text));
        }
        harness.get_by_label("Clear").click();
        harness.run_steps(2);
        for (id, text) in [("hash-key", "hunter2"), ("hash-input", "my message")] {
            assert!(!shows(&harness, text));
            undo(&mut harness, id);
            assert!(!shows(&harness, text), "undo brought {text} back");
        }
    }

    /// A token with some payload. Its signature is the three bytes `sig`.
    fn jwt(payload: &str) -> String {
        let part = |text: &str| {
            let encoded = hash::format(text.as_bytes(), hash::Format::Base64Url);
            encoded.trim_end_matches('=').to_owned()
        };
        format!("{}.{}.{}", part(r#"{"alg":"HS256","typ":"JWT"}"#), part(payload), part("sig"))
    }

    #[test]
    fn decodes_a_token_without_offering_to_save_it() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        let token = jwt(r#"{"sub":"user-42","iat":1700000000,"exp":1700003600,"n":1e5}"#);
        type_into(&mut harness, "jwt-input", &format!("Authorization: Bearer {token}"));
        wait_for(&mut harness, "{\n  \"alg\": \"HS256\",\n  \"typ\": \"JWT\"\n}");
        let payload = "{\n  \"sub\": \"user-42\",\n  \"iat\": 1700000000,\n  \"exp\": 1700003600,\n  \"n\": 1e5\n}";
        assert!(shows(&harness, payload));
        harness.get_by_label("Expired");
        harness.get_by_label("Signature not verified");
        assert!(shows(&harness, "2023-11-14 23:13:20 UTC"));
        assert!(shows(&harness, "user-42"));
        assert!(!shows(&harness, "Save"));
    }

    #[test]
    fn a_broken_payload_does_not_hide_the_header() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        type_into(&mut harness, "jwt-input", "eyJhbGciOiJIUzI1NiJ9.e30!.c2ln");
        wait_for(&mut harness, "{\n  \"alg\": \"HS256\"\n}");
        assert!(shows(&harness, "Line 1, column 25"));
        assert!(!shows(&harness, "Expired"));
    }

    #[test]
    fn an_encrypted_token_shows_the_size_of_its_parts() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        // {"alg":"dir","enc":"A256GCM"}
        let header = "eyJhbGciOiJkaXIiLCJlbmMiOiJBMjU2R0NNIn0";
        type_into(
            &mut harness,
            "jwt-input",
            &format!("{header}..AAAAAAAAAAAAAAAA.AAAA.AAAAAAAAAAAAAAAAAAAAAA"),
        );
        wait_for(&mut harness, "This token is encrypted");
        assert!(shows(&harness, "Initialization vector"));
        assert!(shows(&harness, "12 bytes"));
        assert!(shows(&harness, "16 bytes"));
    }

    #[test]
    fn a_token_expires_while_it_is_on_screen() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        let now = std::time::UNIX_EPOCH.elapsed().unwrap().as_secs();
        type_into(&mut harness, "jwt-input", &jwt(&format!(r#"{{"exp":{}}}"#, now + 3)));
        wait_for(&mut harness, "Not expired");
        harness.run_steps(3);
        assert!(!shows(&harness, "Working…"));
        // Without another key press or mouse move.
        while harness.query_by_label("Expired").is_none() {
            assert!(std::time::UNIX_EPOCH.elapsed().unwrap().as_secs() < now + 10, "never expired");
            std::thread::sleep(Duration::from_millis(50));
            harness.step();
        }
    }

    #[test]
    fn a_cleared_token_cannot_be_brought_back() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        let token = jwt(r#"{"sub":"user-42"}"#);
        type_into(&mut harness, "jwt-input", &token);
        wait_for(&mut harness, "user-42");
        // The editor records an undo step once the text has settled.
        harness.run_steps(20);
        harness.get_by_label("Clear").click();
        harness.run_steps(2);
        undo(&mut harness, "jwt-input");
        assert!(!shows(&harness, &token), "undo brought the token back");
        assert!(!shows(&harness, "user-42"));
    }

    #[test]
    fn an_old_status_never_shows_next_to_a_new_token() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        type_into(&mut harness, "jwt-input", &jwt(r#"{"exp":1700003600}"#));
        wait_for(&mut harness, "Expired");
        let new = jwt(r#"{"exp":4000000000}"#);
        drop_files(&mut harness, &[("new.txt", new.as_bytes())]);
        for _ in 0..1000 {
            if shows(&harness, &new) {
                assert!(harness.query_by_label("Expired").is_none(), "showed the old status");
            }
            if harness.query_by_label("Not expired").is_some() {
                return;
            }
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
        panic!("never showed the new status");
    }

    #[test]
    fn a_payload_with_long_values_is_not_cut_off() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        let id = "407408718192-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com";
        let picture = format!("https://lh3.googleusercontent.com/a-/{}", "x".repeat(120));
        let payload =
            format!(r#"{{"azp":"{id}","aud":"{id}","picture":"{picture}","exp":1700003600}}"#);
        type_into(&mut harness, "jwt-input", &jwt(&payload));
        wait_for(&mut harness, "Claims");
        let shown = format!(
            "{{\n  \"azp\": \"{id}\",\n  \"aud\": \"{id}\",\n  \"picture\": \"{picture}\",\n  \"exp\": 1700003600\n}}"
        );
        // The text is as tall as all of its rows, even where its box cuts it off.
        let text = harness.get_by_value(&shown).rect();
        let claims = harness.get_by_label("Claims").rect();
        assert!(text.bottom() <= claims.top(), "{text:?} runs into {claims:?}");
    }

    #[test]
    fn clear_forgets_the_decoded_payload_too() {
        let mut harness = harness();
        open_tool(&mut harness, "jwt");
        harness.get_by_label("Not saved");
        type_into(&mut harness, "jwt-input", &jwt(r#"{"sub":"user-42"}"#));
        wait_for(&mut harness, "user-42");
        for id in ["jwt-header", "jwt-payload"] {
            harness.ctx.memory_mut(|memory| memory.request_focus(Id::unique(id)));
            harness.run_steps(20);
        }
        let remembered = |harness: &Harness<'static, Option<App>>, id: &str| {
            let state = egui::TextEdit::load_state(&harness.ctx, Id::unique(id)).unwrap();
            state.undoer().has_undo(&Default::default())
        };
        assert!(remembered(&harness, "jwt-payload"), "nothing to forget");
        harness.get_by_label("Clear").click();
        harness.run_steps(2);
        for id in ["jwt-header", "jwt-payload"] {
            assert!(!remembered(&harness, id), "{id} is still in memory");
        }
    }

    #[test]
    fn points_out_windows_line_endings_in_a_text_file() {
        let mut harness = harness();
        open_tool(&mut harness, "sha256");
        harness.get_by_label("HMAC");
        drop_files(&mut harness, &[("notes.txt", b"a\r\nb\r\n")]);
        wait_for(&mut harness, "SHA-512");
        assert!(shows(&harness, "Has Windows line endings"));
        assert!(!shows(&harness, "Ignore one final line break"));
    }

    #[test]
    fn says_when_the_final_line_break_is_left_out() {
        let mut harness = harness();
        open_tool(&mut harness, "sha256");
        harness.get_by_label("HMAC");
        type_into(&mut harness, "hash-input", "abc\n");
        wait_for(&mut harness, "which is hashed too");
        harness.get_by_label("Ignore one final line break").click();
        harness.step();
        wait_for(&mut harness, SHA256_ABC);
        assert!(!shows(&harness, "hashed too"));
        assert!(shows(&harness, "which is not hashed"));
    }

    #[test]
    fn points_out_line_breaks_inside_a_pasted_key() {
        let mut harness = harness();
        open_tool(&mut harness, "hmac");
        harness.get_by_label("HMAC").click();
        harness.step();
        harness.get_by_label("Not saved");
        type_into(&mut harness, "hash-input", "abc");
        type_into(&mut harness, "hash-key", "my key");
        wait_for(&mut harness, "SHA-512");
        assert!(!shows(&harness, "line breaks"));
        harness.get_by_label("Clear").click();
        harness.run_steps(2);
        type_into(&mut harness, "hash-input", "abc");
        type_into(&mut harness, "hash-key", "line1\nline2");
        wait_for(&mut harness, "SHA-512");
        assert!(shows(&harness, "The pasted key had line breaks"));
        harness.get_by_label("Clear").click();
        harness.run_steps(2);
        assert!(!shows(&harness, "The pasted key had line breaks"));
    }

    fn choose(harness: &mut Harness<'static, Option<App>>, dropdown: &str, option: &str) {
        harness.get_by_role_and_label(Role::ComboBox, dropdown).click();
        harness.run_steps(2);
        harness.get_by_role_and_label(Role::Button, option).click();
        harness.run_steps(2);
    }

    fn click(harness: &mut Harness<'static, Option<App>>, label: &str) {
        harness.get_by_label(label).click();
        harness.run_steps(2);
    }

    #[test]
    fn sorts_a_list_as_it_is_typed() {
        let mut harness = harness();
        open_tool(&mut harness, "dedupe");
        type_into(&mut harness, "list-input", "item10\nitem9\nItem9\n\nitem1\n");
        wait_for(&mut harness, "\nitem1\nitem9\nItem9\nitem10\n");
        assert!(shows(&harness, "5 → 5 lines"));
        choose(&mut harness, "Duplicates", "Remove");
        choose(&mut harness, "Blank lines", "Remove");
        wait_for(&mut harness, "item1\nitem9\nitem10\n");
        assert!(shows(&harness, "5 → 3 lines"));
        click(&mut harness, "Keep the last one");
        click(&mut harness, "Descending");
        wait_for(&mut harness, "item10\nItem9\nitem1\n");
        choose(&mut harness, "Sort", "Off");
        wait_for(&mut harness, "item10\nItem9\n\nitem1\n");
        click(&mut harness, "Clear");
        wait_for(&mut harness, "The list appears here");
    }

    #[test]
    fn a_dropped_list_loses_its_carriage_returns_unless_told_otherwise() {
        let mut harness = harness();
        open_tool(&mut harness, "dedupe");
        drop_files(&mut harness, &[("list.txt", b"b \r\na\r\n")]);
        wait_for(&mut harness, "a\nb \n");
        click(&mut harness, "Trim end");
        wait_for(&mut harness, "a\nb\n");
        click(&mut harness, "Strip \\r");
        wait_for(&mut harness, "a\r\nb\r\n");
        drop_files(&mut harness, &[("mixed.txt", b"b\r\na\n")]);
        wait_for(&mut harness, "ended in different ways");
    }

    #[test]
    fn counts_text_and_ranks_its_words() {
        let mut harness = harness();
        open_tool(&mut harness, "word count");
        type_into(&mut harness, "stats-input", "The cat and the dog. The end!");
        wait_for(&mut harness, "42.9%");
        assert!(shows(&harness, "Most frequent words"));
        click(&mut harness, "Ignore common words");
        wait_for(&mut harness, "33.3%");
        click(&mut harness, "Two-word phrases");
        wait_for(&mut harness, "cat dog");
        choose(&mut harness, "Word length", "5 or more characters");
        wait_for(&mut harness, "No words match these options");
        harness.get_by_label("Copy stats").click();
        harness.step();
        let copied = harness.output().platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.clone()),
            _ => None,
        });
        let copied = copied.expect("nothing was copied");
        assert!(copied.starts_with("Characters: 29\n"), "{copied}");
        assert!(copied.contains("\nWords: 7\n"), "{copied}");
        click(&mut harness, "Clear");
        wait_for(&mut harness, "Counts and frequent words appear here");
    }

    #[test]
    fn a_word_of_a_megabyte_is_clipped() {
        let mut harness = harness();
        open_tool(&mut harness, "word count");
        type_into(&mut harness, "stats-input", &"x".repeat(1_000_000));
        wait_for(&mut harness, "1,000,000");
        // As the longest word, and as the most frequent one.
        let clipped = format!("{}…", "x".repeat(60));
        assert_eq!(harness.query_all_by_label(&clipped).count(), 2);
    }

    #[test]
    fn statistics_fit_the_window_at_any_width() {
        let long = "x".repeat(70);
        // The panes are side by side down to 880, where they are narrowest, and then stacked.
        for width in [1180.0, 1080.0, 1000.0, 880.0, 800.0, 420.0] {
            // Tall enough not to scroll, so that nothing is behind the footer.
            let mut harness = harness_sized(width, 3000.0);
            open_tool(&mut harness, "word count");
            click(&mut harness, "Three-word phrases");
            type_into(&mut harness, "stats-input", &format!("{long} {long} {long} the end"));
            wait_for(&mut harness, "33.3%");
            for label in [
                "As people count them: an emoji is one.",
                "Ignoring case.",
                "A final line break does not start a new one.",
                "What files and most databases count.",
                "xxx",
            ] {
                let mut found = 0;
                for node in harness.query_all_by_label_contains(label) {
                    let right = node.rect().right();
                    assert!(right <= width, "{label:?} ends at {right} of {width}");
                    found += 1;
                }
                assert!(found > 0, "{label:?} is missing at {width}");
            }
            let average = harness.get_by_label("43.2").rect();
            assert!(average.height() < 20.0, "a count wraps at {width}: {average:?}");
            let rects: Vec<_> =
                harness.query_all_by_role(Role::Label).map(|node| node.rect()).collect();
            assert!(rects.len() > 40, "only {} labels at {width}", rects.len());
            for (index, a) in rects.iter().enumerate() {
                for b in &rects[index + 1..] {
                    let shared = a.intersect(*b);
                    assert!(!shared.is_positive(), "{a:?} covers {b:?} at {width}");
                }
            }
        }
    }

    #[test]
    fn converts_as_it_is_typed_and_back() {
        let mut harness = harness();
        open_tool(&mut harness, "yaml");
        type_into(&mut harness, "convert-input", "a: no # why\nb: [1.0]\n");
        wait_for(&mut harness, "{\n  \"a\": \"no\",\n  \"b\": [\n    1.0\n  ]\n}");
        assert!(shows(&harness, "Detected YAML"));
        assert!(shows(&harness, "Kept as text: no (line 1)"));
        assert!(shows(&harness, "Comments are not carried over"));
        click(&mut harness, "Swap");
        wait_for(&mut harness, "a: \"no\"\nb:\n  - 1.0\n");
        assert!(shows(&harness, "{\n  \"a\": \"no\",\n  \"b\": [\n    1.0\n  ]\n}"));
        click(&mut harness, "Clear");
        wait_for(&mut harness, "The converted text appears here");
    }

    #[test]
    fn the_same_format_is_explained() {
        let mut harness = harness();
        open_tool(&mut harness, "yaml");
        type_into(&mut harness, "convert-input", "{\"a\": null}");
        wait_for(&mut harness, "This is already JSON");
        harness.get_all_by_label("TOML").last().unwrap().click();
        harness.step();
        wait_for(&mut harness, ".a is null, and TOML has no null");
        assert!(shows(&harness, "Line 1, column 2"));
        // There is no result to carry over, so the input stays.
        click(&mut harness, "Swap");
        assert!(shows(&harness, "{\"a\": null}"));
    }

    #[test]
    fn one_document_of_a_stream_can_be_picked() {
        let mut harness = harness();
        open_tool(&mut harness, "yaml");
        type_into(&mut harness, "convert-input", "a: 1\n---\nb: 2\n");
        wait_for(&mut harness, "2 YAML documents are written as one JSON array");
        harness.get_all_by_label("TOML").last().unwrap().click();
        harness.step();
        wait_for(&mut harness, "Pick the document to convert");
        choose(&mut harness, "Document", "2 of 2");
        wait_for(&mut harness, "b = 2\n");
        // The first document would be lost.
        let swap_is_off = |harness: &Harness<Option<App>>| {
            harness.get_by_label("Swap").accesskit_node().is_disabled()
        };
        assert!(swap_is_off(&harness));
        // Without a result, Swap keeps the input.
        harness.get_all_by_label("YAML").last().unwrap().click();
        harness.step();
        wait_for(&mut harness, "This is already YAML");
        assert!(!swap_is_off(&harness));
        harness.get_all_by_label("TOML").last().unwrap().click();
        harness.step();
        wait_for(&mut harness, "b = 2\n");
        choose(&mut harness, "Document", "All");
        wait_for(&mut harness, "Pick the document to convert");
        assert!(!swap_is_off(&harness));
        choose(&mut harness, "Document", "2 of 2");
        wait_for(&mut harness, "b = 2\n");
        // New text starts over.
        drop_files(&mut harness, &[("a.yaml", b"a: 1\r\nb: |\r\n  x\r\n  y\r\n")]);
        wait_for(&mut harness, "a = 1\nb = \"x\\ny\\n\"\n");
        assert!(harness.query_by_role_and_label(Role::ComboBox, "Document").is_none());
    }

    #[test]
    fn every_control_fits_in_a_narrow_window() {
        for (tool, labels) in [
            ("yaml", &["Swap", "Minify"][..]),
            ("dedupe", &["Sort", "Blank lines", "Duplicates", "Strip \\r"]),
            ("word count", &["Three-word phrases", "Word length"]),
            ("url encoder", &["Form"]),
        ] {
            let mut harness = harness_sized(460.0, 700.0);
            open_tool(&mut harness, tool);
            for label in labels {
                for control in harness.query_all_by_label(label) {
                    let right = control.rect().right();
                    assert!(right <= 460.0, "{label} in {tool} ends at {right}");
                }
            }
        }
    }

    #[test]
    fn a_large_paste_goes_to_the_viewer_with_every_character() {
        let mut harness = harness();
        let one_line = format!("[\"{}\"]", "x".repeat(3 * 1024 * 1024));
        type_into(&mut harness, "json-input", &one_line);
        wait_for(&mut harness, "Large text, read-only");
        wait_for(&mut harness, "more characters, included when you copy or save");
        while harness.get_by_label("Copy").accesskit_node().is_disabled() {
            std::thread::sleep(Duration::from_millis(5));
            harness.step();
        }
        harness.get_by_label("Copy").click();
        harness.step();
        let copied = harness.output().platform_output.commands.iter().find_map(|c| match c {
            egui::OutputCommand::CopyText(text) => Some(text.len()),
            _ => None,
        });
        // Two line breaks and one level of indentation.
        assert_eq!(copied, Some(one_line.len() + 4));
    }

    #[test]
    fn typing_past_the_limit_does_not_lock_the_text() {
        let mut harness = harness();
        let full = "x\n".repeat(crate::widgets::text_pane::MAX_EDITABLE_BYTES / 2);
        type_into(&mut harness, "json-input", &full);
        // A keystroke, then a small paste.
        harness.event(egui::Event::Text("y".into()));
        harness.step();
        type_into(&mut harness, "json-input", "z");
        harness.run_steps(2);
        assert!(!shows(&harness, "Large text, read-only"));
    }

    #[test]
    fn the_diff_result_gets_about_half_the_window() {
        let mut harness = harness();
        open_tool(&mut harness, "diff");
        type_into(&mut harness, "diff-original", "a\n");
        type_into(&mut harness, "diff-changed", "b\n");
        wait_for(&mut harness, "~1");
        let top = harness.get_by_label("Difference").rect().top();
        assert!((250.0..450.0).contains(&top), "the result starts at {top} of 760");
    }

    /// `cargo test --release -p devtools-app timings -- --ignored --nocapture`
    #[test]
    #[ignore = "prints timings; only meaningful in release builds"]
    fn timings() {
        let time = |label: &str, work: &mut dyn FnMut()| {
            let start = Instant::now();
            work();
            println!("{label}: {:.1?}", start.elapsed());
        };
        let record = r#"{"id":12345678901234567890,"name":"é item","tags":["a","b"],"ok":true},"#;
        let json = |bytes: usize| {
            let body = record.repeat(bytes / record.len());
            format!("[{}]", body.trim_end_matches(','))
        };

        for (label, text) in [
            ("250 KB on one line", json(250_000)),
            ("250 KB on many lines", json(250_000).replace("},", "},\n")),
        ] {
            let mut harness = harness();
            time(&format!("{label}: paste"), &mut || {
                type_into(&mut harness, "json-input", &text);
            });
            time(&format!("{label}: formatted"), &mut || {
                wait_for(&mut harness, "Kept exactly here");
            });
            time(&format!("{label}: idle frame"), &mut || harness.step());
            time(&format!("{label}: typed character"), &mut || {
                harness.event(egui::Event::Text(" ".into()));
                harness.step();
            });
        }

        let mut harness = harness();
        let big = json(20_000_000);
        time("20 MB: paste", &mut || type_into(&mut harness, "json-input", &big));
        time("20 MB: formatted", &mut || wait_for(&mut harness, "Kept exactly here"));
        time("20 MB: idle frame", &mut || harness.step());

        let lines = "item 10 of the list, in no order\nitem 9\n\nÉcole\n".repeat(20_000_000 / 48);
        for (tool, id, text, done) in [
            ("yaml", "convert-input", &big, "This is already JSON"),
            ("dedupe", "list-input", &lines, " → "),
            ("word count", "stats-input", &lines, "Most frequent words"),
        ] {
            let mut harness = self::harness();
            open_tool(&mut harness, tool);
            time(&format!("20 MB, {tool}: paste"), &mut || type_into(&mut harness, id, text));
            time(&format!("20 MB, {tool}: done"), &mut || wait_for(&mut harness, done));
            if tool == "yaml" {
                time("20 MB, JSON to YAML", &mut || {
                    harness.get_all_by_label("YAML").last().unwrap().click();
                    wait_for(&mut harness, "- id: 1234");
                });
                time("20 MB, YAML to JSON", &mut || {
                    harness.get_by_label("Swap").click();
                    harness.run_steps(2);
                    wait_for(&mut harness, "JavaScript rounds");
                });
            }
            time(&format!("20 MB, {tool}: idle frame"), &mut || harness.step());
        }
    }

    /// `cargo test -p devtools-app screenshots -- --ignored` draws each tool
    /// into `target/screenshots`. Needs a GPU.
    #[test]
    #[ignore = "writes images for a person to look at"]
    fn screenshots() {
        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/screenshots");
        std::fs::create_dir_all(&folder).unwrap();
        let shot = |harness: &mut Harness<'static, Option<App>>, name: &str| {
            harness.run_steps(2);
            harness.render().unwrap().save(folder.join(format!("{name}.png"))).unwrap();
        };

        let mut json = harness();
        type_into(
            &mut json,
            "json-input",
            "{\"name\":\"日本語 😀 émoji\",\"id\":12345678901234567890,\"tags\":[\"a\",\"b\"],\"nested\":{\"ok\":true,\"none\":null}}",
        );
        wait_for(&mut json, "Kept exactly here");
        shot(&mut json, "json");
        type_into(&mut json, "json-input", " oops");
        wait_for(&mut json, "Unexpected content");
        shot(&mut json, "json-error");
        json.key_press_modifiers(Modifiers::COMMAND, Key::K);
        shot(&mut json, "palette");

        let mut diff = harness();
        open_tool(&mut diff, "diff");
        shot(&mut diff, "diff-empty");
        type_into(
            &mut diff,
            "diff-original",
            "fn main() {\n    let greeting = \"hello\";\n    println!(\"{greeting}\");\n}\n",
        );
        type_into(
            &mut diff,
            "diff-changed",
            "fn main() {\n    let greeting = \"こんにちは\";\n    println!(\"{greeting}\");\n    done();\n}\n",
        );
        wait_for(&mut diff, "+1 ~1");
        shot(&mut diff, "diff");

        let mut base64 = harness();
        open_tool(&mut base64, "base64");
        type_into(&mut base64, "base64-input", "//4AAQ==");
        base64.get_by_label("Decode").click();
        base64.step();
        wait_for(&mut base64, "Save as file");
        shot(&mut base64, "base64-binary");

        let mut url = harness();
        open_tool(&mut url, "url encoder");
        type_into(&mut url, "url-input", "名前 = a&b/c?d");
        wait_for(&mut url, "%E5%90%8D%E5%89%8D%20%3D%20a%26b%2Fc%3Fd");
        shot(&mut url, "url");

        let mut hash = harness();
        open_tool(&mut hash, "sha256");
        type_into(&mut hash, "hash-input", "abc\n");
        type_into(&mut hash, "hash-expected", SHA256_ABC);
        wait_for(&mut hash, "No match");
        shot(&mut hash, "hash");
        hash.get_by_label("HMAC").click();
        hash.step();
        type_into(&mut hash, "hash-key", "secret ");
        wait_for(&mut hash, "starts or ends with a space");
        wait_for(&mut hash, "SHA-512");
        shot(&mut hash, "hmac");

        let mut token = harness();
        open_tool(&mut token, "jwt");
        let payload = r#"{"iss":"https://auth.example.com","sub":"user-42","aud":"407408718192-abcdefghijklmnopqrstuvwxyz012345.apps.googleusercontent.com","iat":1700000000,"exp":1700003600,"name":"山田 😀","roles":["admin","editor"]}"#;
        type_into(&mut token, "jwt-input", &jwt(payload));
        wait_for(&mut token, "Signature not verified");
        shot(&mut token, "jwt");
        token.get_by_label("Clear").click();
        token.run_steps(2);
        type_into(
            &mut token,
            "jwt-input",
            "eyJhbGciOiJub25lIn0.eyJzdWIiOiJhIiwibmJmIjo5OTk5OTk5OTk5fQ.c2ln!",
        );
        wait_for(&mut token, "Signature not verified");
        shot(&mut token, "jwt-problems");

        let mut convert = harness();
        open_tool(&mut convert, "yaml");
        shot(&mut convert, "convert-empty");
        type_into(
            &mut convert,
            "convert-input",
            "# deploy\nbase: &base\n  image: app\n  mode: 0755\nweb:\n  <<: *base\n  debug: no\n---\nid: 12345678901234567890\n名前: 山田 😀\n",
        );
        wait_for(&mut convert, "2 YAML documents");
        shot(&mut convert, "convert");
        convert.get_by_role_and_label(Role::ComboBox, "Document").click();
        shot(&mut convert, "convert-documents");
        convert.key_press(Key::Escape);
        convert.run_steps(2);
        click(&mut convert, "Clear");
        type_into(&mut convert, "convert-input", "a: !Ref x\nb: !Sub y\nc: *z\n");
        wait_for(&mut convert, "The alias");
        shot(&mut convert, "convert-errors");

        let mut list = harness();
        open_tool(&mut list, "dedupe");
        type_into(&mut list, "list-input", "item10\nitem9\n\nItem9\né\ne\u{301}\n");
        wait_for(&mut list, "encoded differently");
        shot(&mut list, "list");

        let mut stats = harness_sized(1180.0, 1080.0);
        open_tool(&mut stats, "word count");
        type_into(
            &mut stats,
            "stats-input",
            "The quick brown fox jumps over the lazy dog. 素早い茶色の狐 👩‍👩‍👧.\n\nThe end, at 9 p.m.\n",
        );
        wait_for(&mut stats, "Most frequent words");
        shot(&mut stats, "stats");

        for (tool, id, name) in [
            ("yaml", "convert-input", "convert-narrow"),
            ("dedupe", "list-input", "list-narrow"),
            ("word count", "stats-input", "stats-narrow"),
        ] {
            let mut narrow = harness_sized(460.0, 700.0);
            open_tool(&mut narrow, tool);
            type_into(&mut narrow, id, "b: no\na: 1\n");
            while narrow.query_by_label("Working…").is_some() {
                narrow.step();
            }
            narrow.run_steps(2);
            shot(&mut narrow, name);
        }

        let mut narrow = harness_sized(460.0, 700.0);
        type_into(&mut narrow, "json-input", "[1,2,3]");
        wait_for(&mut narrow, "[\n  1,\n  2,\n  3\n]");
        shot(&mut narrow, "narrow");
    }

    /// The windows in the Mac App Store screenshots, without their captions.
    /// Run `scripts/app-store-screenshots.py`, which calls this and adds them.
    #[test]
    #[ignore = "writes images for the App Store"]
    fn store_shots() {
        /// SHA-256 of the made-up installer below.
        const FILE_HASH: &str = "5c1e05aa70b7e6b07a616b80de6d8e01abe0d8d68628bbd39ffbb6eef47ef443";
        /// HMAC-SHA-256 of the made-up webhook below.
        const SIGNATURE: &str = "06894ab17f64bdb610c69b1c40e4e682fa6f6dec51665f21024f0640b0118d82";

        let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/app-store-raw");
        std::fs::create_dir_all(&folder).unwrap();
        // Every window is 2250 × 1395 pixels, plus the 8 points that the
        // harness leaves around the app, which the script crops.
        let store_scaled = |scale: f32| {
            let mut harness = harness_scaled(2250.0 / scale + 16.0, 1395.0 / scale + 16.0, scale);
            harness.ctx.set_os(egui::os::OperatingSystem::Mac);
            harness.run_steps(2);
            harness
        };
        let store = || store_scaled(2.25);
        // For results that have no label of their own to wait for.
        let settle = |harness: &mut Harness<'static, Option<App>>| {
            for _ in 0..60 {
                std::thread::sleep(Duration::from_millis(10));
                harness.step();
            }
        };
        let shot = |harness: &mut Harness<'static, Option<App>>, name: &str| {
            harness.event(egui::Event::PointerGone);
            harness.run_steps(3);
            harness.render().unwrap().save(folder.join(format!("{name}.png"))).unwrap();
        };
        let unfocus = |harness: &Harness<'static, Option<App>>| {
            harness.ctx.memory_mut(|memory| {
                if let Some(id) = memory.focused() {
                    memory.surrender_focus(id);
                }
            });
        };

        let mut json = store();
        type_into(
            &mut json,
            "json-input",
            r#"{"order":"ord_7Qm2","id":9007199254740993,"customer":{"name":"Zoë Tanaka","email":"zoe@example.com"},"items":[{"sku":"KB-87","qty":1,"price":129.00},{"sku":"USB-C-2M","qty":2,"price":12.50}],"paid":true,"note":null}"#,
        );
        wait_for(&mut json, "Kept exactly here");
        unfocus(&json);
        shot(&mut json, "json");
        json.key_press_modifiers(Modifiers::COMMAND, Key::K);
        json.run_steps(2);
        shot(&mut json, "palette");

        let mut diff = store();
        open_tool(&mut diff, "diff");
        type_into(
            &mut diff,
            "diff-original",
            "server:\n  host: localhost\n  port: 8080\n  timeout: 30\nlogging:\n  level: debug\n  format: text\n",
        );
        type_into(
            &mut diff,
            "diff-changed",
            "server:\n  host: 0.0.0.0\n  port: 8080\n  timeout: 60\n  keep_alive: true\nlogging:\n  level: info\n",
        );
        wait_for(&mut diff, "~3");
        unfocus(&diff);
        shot(&mut diff, "diff");

        let mut token = store();
        open_tool(&mut token, "jwt");
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap();
        let payload = format!(
            r#"{{"iss":"https://auth.example.com","sub":"user-42","exp":{},"role":"editor"}}"#,
            now.as_secs() + 2 * 3600 + 30
        );
        type_into(&mut token, "jwt-input", &jwt(&payload));
        wait_for(&mut token, "Not expired");
        unfocus(&token);
        shot(&mut token, "jwt");

        let mut hmac = store();
        open_tool(&mut hmac, "sha256");
        hmac.get_by_label("HMAC").click();
        hmac.step();
        type_into(&mut hmac, "hash-key", "example-webhook-key");
        type_into(
            &mut hmac,
            "hash-input",
            r#"{"event":"payment.paid","id":"evt_4821","amount":129900}"#,
        );
        type_into(&mut hmac, "hash-expected", SIGNATURE);
        wait_for(&mut hmac, "Matches SHA-256");
        unfocus(&hmac);
        shot(&mut hmac, "hmac");

        let file: Vec<u8> =
            (0..4_404_019_u32).map(|n| (n.wrapping_mul(2_654_435_761) >> 13) as u8).collect();
        let mut hash = store();
        open_tool(&mut hash, "sha256");
        drop_files(&mut hash, &[("installer-2.4.1.dmg", &file)]);
        type_into(&mut hash, "hash-expected", FILE_HASH);
        wait_for(&mut hash, "Matches SHA-256");
        unfocus(&hash);
        shot(&mut hash, "hash");

        let mut base64 = store();
        open_tool(&mut base64, "base64");
        type_into(
            &mut base64,
            "base64-input",
            "Hello from DevTools 👋\n\nText, emoji and accents like é and ü\nsurvive the round trip.\n",
        );
        settle(&mut base64);
        unfocus(&base64);
        shot(&mut base64, "base64");

        let mut convert = store();
        open_tool(&mut convert, "yaml");
        type_into(
            &mut convert,
            "convert-input",
            "defaults: &defaults\n  image: web:2.4\n  retries: 3\n\nstaging:\n  <<: *defaults\n  debug: true\n\nproduction:\n  <<: *defaults\n  replicas: 6\n  regions: [sin, nrt]\n",
        );
        wait_for(&mut convert, "merge key");
        unfocus(&convert);
        shot(&mut convert, "convert");

        let mut list = store();
        open_tool(&mut list, "dedupe");
        list.get_by_role_and_label(Role::ComboBox, "Duplicates").click();
        list.run_steps(2);
        click(&mut list, "Remove");
        type_into(
            &mut list,
            "list-input",
            "web-10.example.com\nweb-2.example.com\ndb-1.example.com\nweb-1.example.com\ncache-3.example.com\nweb-2.example.com\nweb-11.example.com\ndb-2.example.com\ncache-1.example.com\nweb-3.example.com\ndb-1.example.com\nqueue-1.example.com\nweb-10.example.com\ncache-2.example.com\nweb-20.example.com\n",
        );
        wait_for(&mut list, "15 → 12 lines");
        unfocus(&list);
        shot(&mut list, "list");

        // The notes next to the numbers need a wider window.
        let mut stats = store_scaled(1.875);
        open_tool(&mut stats, "word count");
        type_into(
            &mut stats,
            "stats-input",
            "Version 2.4 is here 🎉\n\nThis release makes search faster and adds shared folders. Search now finds results as you type, even in large projects.\n\nShared folders let your team work on the same files. Invite people by name, choose what they can change, and see who edited each file last.\n\nWe also fixed 14 bugs. Thank you to everyone who reported one! 💙\n",
        );
        wait_for(&mut stats, "Longest line");
        unfocus(&stats);
        shot(&mut stats, "stats");
    }
}
