//! One short message in the footer, such as "Copied" or why a file was refused.

use eframe::egui::{Context, Id};

#[derive(Clone)]
pub struct Notice {
    pub text: String,
    pub is_error: bool,
    until: f64,
}

pub fn info(ctx: &Context, text: impl Into<String>) {
    set(ctx, text.into(), false, 2.5);
}

pub fn error(ctx: &Context, text: impl Into<String>) {
    set(ctx, text.into(), true, 8.0);
}

fn set(ctx: &Context, text: String, is_error: bool, seconds: f64) {
    let notice = Notice { text, is_error, until: ctx.input(|i| i.time) + seconds };
    ctx.data_mut(|data| data.insert_temp(Id::unique("notice"), notice));
    ctx.request_repaint_after(std::time::Duration::from_secs_f64(seconds));
}

pub fn current(ctx: &Context) -> Option<Notice> {
    let notice: Notice = ctx.data(|data| data.get_temp(Id::unique("notice")))?;
    (ctx.input(|i| i.time) < notice.until).then_some(notice)
}
