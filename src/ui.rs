//! Small pieces every part of the window is built from.

use crate::{icons::icon, theme};
use gpui::{
    div, percentage, prelude::*, px, rgb, AnyElement, AnyView, App, Context, Div, ElementId,
    FontWeight, Hsla, SharedString, Stateful, Svg, Transformation, Window,
};
use std::{
    sync::LazyLock,
    time::{Duration, Instant},
};

const TOOLTIP_DELAY: Duration = Duration::from_millis(500);

struct Tooltip(SharedString);

impl Render for Tooltip {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        div()
            .max_w(px(420.))
            .px_2()
            .py_1()
            .rounded(px(3.))
            .border_1()
            .border_color(ui.line)
            .bg(ui.surface)
            .shadow_md()
            .text_size(px(11.5))
            .text_color(ui.fg)
            .child(self.0.clone())
    }
}

pub trait Tip: StatefulInteractiveElement + Sized {
    /// Text shown after resting the pointer on the element.
    fn tip(self, text: impl Into<SharedString>) -> Self {
        let text = text.into();
        self.tooltip(move |_, cx| -> AnyView { cx.new(|_| Tooltip(text.clone())).into() })
            .tooltip_show_delay(TOOLTIP_DELAY)
    }
}
impl<E: StatefulInteractiveElement> Tip for E {}

/// How long a spinner takes to turn once, and how many times a second it moves.
const SPIN_TURN: Duration = Duration::from_secs(1);
const SPIN_FPS: u128 = 60;

static SPIN_START: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Turns only when its view is redrawn; see `Workspace::spin` and `animate`.
pub fn spinner(size: f32, color: impl Into<Hsla>) -> Svg {
    let into_turn = SPIN_START.elapsed().as_nanos() % SPIN_TURN.as_nanos();
    let turn = into_turn as f32 / SPIN_TURN.as_nanos() as f32;
    icon("loader-circle", size, color).with_transformation(Transformation::rotate(percentage(turn)))
}

/// Time left until spinners move again. Counted from a fixed start, so the time spent
/// drawing never slows them down.
pub fn until_spin() -> Duration {
    until_step(SPIN_START.elapsed())
}

fn until_step(elapsed: Duration) -> Duration {
    let next = elapsed.as_nanos() * SPIN_FPS / 1_000_000_000 + 1;
    let at = (next * 1_000_000_000).div_ceil(SPIN_FPS);
    Duration::from_nanos((at - elapsed.as_nanos()) as u64)
}

/// Redraws a dialog until `busy` says it has nothing left to spin.
pub fn animate<T: 'static>(busy: fn(&T) -> bool, cx: &mut Context<T>) {
    cx.spawn(async move |this, cx| loop {
        cx.background_executor().timer(until_spin()).await;
        let busy = this.update(cx, |this, cx| {
            cx.notify();
            busy(this)
        });
        if !busy.unwrap_or(false) {
            break;
        }
    })
    .detach();
}

/// A key, as printed on a keyboard.
pub fn kbd(keys: impl Into<SharedString>, font: &SharedString) -> Div {
    let ui = theme::ui();
    div()
        .flex_none()
        .px(px(6.))
        .py(px(1.))
        .rounded(px(3.))
        .border_1()
        .border_color(ui.line)
        .bg(ui.surface)
        .font_family(font.clone())
        .text_size(px(11.5))
        .line_height(px(14.))
        .text_color(ui.fg_secondary)
        .child(keys.into())
}

/// A square button with only an icon, which lights up under the pointer.
pub fn icon_button(id: &'static str, name: &'static str, size: f32, on: bool) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(id)
        .group(id)
        .flex()
        .flex_none()
        .size(px(size))
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .when(on, |button| button.bg(ui.surface_hover))
        .hover(|style| style.bg(ui.surface_hover))
        .child(lit_icon(name, if size > 26. { 17. } else { 14. }, id, on))
}

/// An icon that brightens when `group` is under the pointer.
pub fn lit_icon(name: &'static str, size: f32, group: impl Into<SharedString>, on: bool) -> Svg {
    let ui = theme::ui();
    icon(name, size, if on { ui.fg } else { ui.fg_muted })
        .group_hover(group, |style| style.text_color(ui.fg))
}

pub fn checkbox(on: bool) -> Div {
    let ui = theme::ui();
    let (border, background) = if on {
        (ui.accent, ui.accent)
    } else {
        (ui.line_strong, ui.input)
    };
    div()
        .flex()
        .flex_none()
        .size(px(14.))
        .items_center()
        .justify_center()
        .rounded(px(2.))
        .border_1()
        .border_color(border)
        .bg(background)
        .when(on, |tick| tick.child(icon("check", 10., ui.accent_fg)))
}

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Primary,
    Plain,
    Danger,
}

/// A dialog button. A disabled one ignores the pointer.
pub fn button(
    id: impl Into<ElementId>,
    text: impl Into<SharedString>,
    kind: Kind,
    enabled: bool,
) -> Stateful<Div> {
    icon_text_button(id, None, text, kind, enabled)
}

pub fn icon_text_button(
    id: impl Into<ElementId>,
    icon: Option<Svg>,
    text: impl Into<SharedString>,
    kind: Kind,
    enabled: bool,
) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .h(px(29.))
        .px_3()
        .rounded(px(2.))
        .border_1()
        .text_size(px(12.))
        .font_weight(FontWeight::MEDIUM)
        .map(|button| match kind {
            Kind::Primary => button
                .bg(ui.accent)
                .border_color(ui.accent)
                .text_color(ui.accent_fg)
                .hover(|style| style.bg(ui.accent_hover)),
            Kind::Danger => button
                .bg(rgb(0xdc2626))
                .border_color(rgb(0xdc2626))
                .text_color(rgb(0xffffff))
                .hover(|style| style.bg(rgb(0xef4444))),
            Kind::Plain => button
                .bg(ui.surface)
                .border_color(ui.line)
                .text_color(ui.fg)
                .hover(|style| style.bg(ui.surface_hover)),
        })
        .map(|button| enable(button, enabled))
        .children(icon)
        .child(text.into())
}

/// Grays out and silences a control. Its click listeners must also check `enabled`, as a
/// key press may still reach them.
pub fn enable(control: Stateful<Div>, enabled: bool) -> Stateful<Div> {
    if enabled {
        control.cursor_pointer()
    } else {
        control.opacity(0.45).cursor_not_allowed()
    }
}

/// A bordered area inside a dialog.
pub fn card() -> Div {
    let ui = theme::ui();
    div()
        .rounded(px(4.))
        .border_1()
        .border_color(ui.line_subtle)
        .bg(ui.input.opacity(0.6))
        .px_3()
        .py(px(10.))
}

/// The box around a text field.
pub fn field_box(focused: bool) -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .items_center()
        .gap_2()
        .h(px(30.))
        .px(px(10.))
        .rounded(px(2.))
        .border_1()
        .border_color(if focused { ui.accent } else { ui.line })
        .bg(ui.input)
        .text_size(px(12.))
}

pub fn error_box(text: impl Into<SharedString>) -> Div {
    let ui = theme::ui();
    div()
        .px_3()
        .py_2()
        .rounded(px(3.))
        .border_1()
        .border_color(theme::tint(theme::RED, 0x59))
        .bg(ui.danger_soft)
        .text_size(px(12.))
        .text_color(ui.danger_text)
        .child(text.into())
}

/// A title over an explanation.
pub fn setting(title: &'static str, text: &'static str) -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .flex_col()
        .flex_1()
        .min_w_0()
        .gap(px(2.))
        .child(
            div()
                .text_size(px(12.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.fg)
                .child(title),
        )
        .child(
            div()
                .text_size(px(11.))
                .line_height(px(15.))
                .text_color(ui.fg_muted)
                .child(text),
        )
}

/// A dialog over the dimmed window. `close` runs on the X and clicks outside; the workspace
/// handles Escape.
pub fn dialog(
    title: impl Into<SharedString>,
    icon: impl IntoElement,
    width: f32,
    body: impl IntoElement,
    close: impl Fn(&mut Window, &mut App) + Clone + 'static,
) -> AnyElement {
    let ui = theme::ui();
    let on_backdrop = close.clone();
    div()
        .id("backdrop")
        .occlude()
        .size_full()
        .flex()
        .items_center()
        .justify_center()
        .p_4()
        .bg(theme::tint(0x000000, 0x73))
        .text_size(px(12.))
        .text_color(ui.fg_secondary)
        .on_click(move |_, window, cx| on_backdrop(window, cx))
        .child(
            div()
                .id("dialog")
                .occlude()
                .on_click(|_, _, cx| cx.stop_propagation())
                .flex()
                .flex_col()
                .w(px(width))
                .max_w_full()
                .max_h_full()
                .rounded(px(6.))
                .border_1()
                .border_color(ui.line)
                .bg(ui.surface)
                .shadow_2xl()
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap_2()
                        .px_4()
                        .py(px(10.))
                        .rounded_t(px(5.))
                        .border_b_1()
                        .border_color(ui.line_subtle)
                        .bg(ui.header)
                        .child(icon)
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(13.))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(ui.fg)
                                .child(title.into()),
                        )
                        .child(
                            icon_button("dialog-close", "x", 22., false)
                                .on_click(move |_, window, cx| close(window, cx)),
                        ),
                )
                .child(div().p_4().child(body)),
        )
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spinners_move_sixty_times_a_second_however_long_drawing_takes() {
        let mut now = Duration::from_secs(100_000);
        let end = now + Duration::from_secs(1);
        let mut steps = 0;
        while now < end {
            now += until_step(now) + Duration::from_millis(5);
            steps += 1;
        }
        assert_eq!(steps, 60);
    }
}
