//! Color theme, window layout, explorer spacing and the terminal's palette.

use super::{closer, on_workspace};
use crate::{
    icons::icon,
    theme::{self, Theme},
    ui::{self, Kind},
    workspace::{Layout, Workspace},
};
use gpui::{
    div, prelude::*, px, rgb, App, Context, Div, FocusHandle, Focusable, FontWeight, Rgba,
    ScrollHandle, Stateful, WeakEntity, Window,
};

pub struct Themes {
    workspace: WeakEntity<Workspace>,
    focus: FocusHandle,
    /// The list scrolls when the window is short; it opens on the theme in use.
    scroll: ScrollHandle,
}

impl Focusable for Themes {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

/// A tiny drawing of the window in a theme's colors.
fn preview(choice: &Theme) -> Div {
    let ui = &choice.ui;
    let terminal = rgb(choice.terminal().background);
    let text = rgb(choice.terminal().foreground);
    let bar = |width: f32, color: Rgba, alpha: f32| {
        div()
            .flex_none()
            .h(px(4.))
            .w(px(width))
            .bg(color.opacity(alpha))
    };
    let column = |width: f32| {
        div()
            .flex()
            .flex_col()
            .flex_none()
            .gap_1()
            .w(px(width))
            .border_r_1()
            .border_color(ui.line_subtle)
    };
    div()
        .flex()
        .flex_col()
        .flex_none()
        .h(px(68.))
        .overflow_hidden()
        .rounded_t(px(3.))
        .bg(terminal)
        .border_b_1()
        .border_color(ui.line)
        .child(
            div()
                .flex()
                .flex_none()
                .h(px(10.))
                .items_center()
                .justify_center()
                .bg(ui.titlebar)
                .border_b_1()
                .border_color(ui.line_subtle)
                .child(bar(40., ui.fg, 0.2)),
        )
        .child(
            div()
                .flex()
                .flex_1()
                .min_h_0()
                .child(
                    column(10.)
                        .items_center()
                        .pt_1()
                        .bg(ui.activitybar)
                        .child(bar(4., ui.accent, 1.))
                        .child(bar(4., ui.fg, 0.3)),
                )
                .child(
                    column(36.)
                        .p(px(6.))
                        .bg(ui.sidebar)
                        .child(bar(24., ui.list_active, 1.))
                        .child(bar(19., ui.fg, 0.35))
                        .child(bar(14., ui.fg, 0.2)),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .child(
                            div()
                                .flex()
                                .h(px(12.))
                                .bg(ui.tab_inactive)
                                .border_b_1()
                                .border_color(ui.line_subtle)
                                .child(
                                    div()
                                        .flex()
                                        .w(px(36.))
                                        .items_center()
                                        .px_1()
                                        .border_t_1()
                                        .border_color(ui.accent)
                                        .bg(terminal)
                                        .child(bar(20., ui.fg, 0.65)),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .w(px(28.))
                                        .items_center()
                                        .px_1()
                                        .child(bar(16., ui.fg, 0.25)),
                                ),
                        )
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .justify_center()
                                .gap_1()
                                .px_2()
                                .child(
                                    div()
                                        .flex()
                                        .gap_1()
                                        .child(bar(8., ui.accent_icon, 1.))
                                        .child(bar(40., text, 0.75)),
                                )
                                .child(bar(56., text, 0.35)),
                        ),
                ),
        )
        .child(
            div()
                .flex_none()
                .h(px(8.))
                .bg(ui.statusbar)
                .border_t_1()
                .border_color(ui.line_subtle)
                .child(div().h_full().w(px(16.)).bg(ui.badge_bg)),
        )
}

/// A row of buttons of which one is on, for a setting of the workspace.
fn segmented<T: Copy + PartialEq + 'static>(
    options: impl IntoIterator<Item = (&'static str, &'static str, &'static str, T)>,
    current: T,
    set: fn(&mut Workspace, T, &mut Context<Workspace>),
    cx: &mut Context<Themes>,
) -> Div {
    let ui = theme::ui();
    let buttons = options.into_iter().map(|(id, label, name, value)| {
        let on = value == current;
        let color = if on { ui.accent_fg } else { ui.fg_muted };
        div()
            .id(id)
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(3.))
            .rounded(px(3.))
            .cursor_pointer()
            .font_weight(FontWeight::MEDIUM)
            .text_size(px(11.))
            .text_color(color)
            .when(on, |button| button.bg(ui.accent))
            .child(icon(name, 12., color))
            .child(label)
            .on_click(cx.listener(move |this: &mut Themes, _, window, cx| {
                on_workspace(&this.workspace, cx, |w, cx| set(w, value, cx));
                window.refresh();
            }))
    });
    div()
        .flex()
        .flex_none()
        .p(px(2.))
        .rounded(px(4.))
        .border_1()
        .border_color(ui.line)
        .bg(ui.surface)
        .children(buttons)
}

impl Themes {
    pub fn new(workspace: WeakEntity<Workspace>, cx: &mut Context<Self>) -> Self {
        let scroll = ScrollHandle::new();
        let active = theme::THEMES
            .iter()
            .position(|t| t.id == theme::active().id);
        scroll.scroll_to_item(active.unwrap_or(0));
        Self {
            workspace,
            focus: cx.focus_handle(),
            scroll,
        }
    }

    /// Cached panes hold the old colors, so everything is drawn again.
    fn repaint(&self, window: &mut Window, cx: &mut Context<Self>) {
        on_workspace(&self.workspace, cx, |_, _| {});
        window.refresh();
    }

    fn choice(&self, ix: usize, choice: &'static Theme, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let active = choice.id == theme::active().id;
        div()
            .id(choice.id)
            .flex()
            .flex_col()
            .rounded(px(4.))
            .border_1()
            .cursor_pointer()
            .map(|card| {
                if active {
                    card.border_color(ui.accent).bg(ui.accent_soft)
                } else {
                    card.border_color(ui.line)
                        .bg(ui.input.opacity(0.6))
                        .hover(|style| style.border_color(ui.line_strong).bg(ui.surface_hover))
                }
            })
            .child(preview(choice))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .py(px(7.))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .truncate()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(ui.fg)
                                    .child(choice.name),
                            )
                            .child(
                                div()
                                    .truncate()
                                    .text_size(px(10.))
                                    .text_color(ui.fg_muted)
                                    .child(choice.description),
                            ),
                    )
                    .when(active, |row| {
                        row.child(
                            div()
                                .flex()
                                .flex_none()
                                .size(px(16.))
                                .items_center()
                                .justify_center()
                                .rounded(px(2.))
                                .bg(ui.accent)
                                .child(icon("check", 12., ui.accent_fg)),
                        )
                    }),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                theme::set(ix);
                this.repaint(window, cx);
            }))
    }
}

impl Render for Themes {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let tall = f32::from(window.viewport_size().height) * 0.38;
        let workspace = self.workspace.upgrade();
        let (comfortable, layout) = workspace.map_or((false, Layout::Classic), |workspace| {
            let workspace = workspace.read(cx);
            (workspace.comfortable, workspace.layout)
        });
        let choices: Vec<_> = theme::THEMES
            .iter()
            .enumerate()
            .map(|(ix, choice)| self.choice(ix, choice, cx))
            .collect();
        let layouts = segmented(
            Layout::ALL.map(|layout| {
                let name = match layout {
                    Layout::Classic => "panel-left",
                    Layout::Minimal => "columns-2",
                };
                (layout.id(), layout.name(), name, layout)
            }),
            layout,
            Workspace::set_layout,
            cx,
        );
        let spacings = segmented(
            [
                ("compact", "Compact", "rows-3", false),
                ("comfortable", "Comfortable", "rows-2", true),
            ],
            comfortable,
            |w, value, _| w.comfortable = value,
            cx,
        );
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .id("theme-list")
                    .grid()
                    .grid_cols(2)
                    .gap(px(10.))
                    .max_h(px(tall))
                    .pr(px(6.))
                    .overflow_y_scroll()
                    .track_scroll(&self.scroll)
                    .children(choices),
            )
            .child(
                ui::card()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(ui::setting(
                        "Layout",
                        "Same features; Minimal drops the activity and status bars.",
                    ))
                    .child(layouts),
            )
            .child(
                ui::card()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(ui::setting(
                        "Explorer spacing",
                        "Choose tighter rows or extra breathing room in the sidebar.",
                    ))
                    .child(spacings),
            )
            .child(
                ui::card()
                    .id("native-terminal")
                    .flex()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|style| style.border_color(ui.line))
                    .child(ui::checkbox(theme::native_terminal()))
                    .child(ui::setting(
                        "Use native terminal default",
                        "Keeps the terminal in its default palette instead of following the workbench color theme.",
                    ))
                    .on_click(cx.listener(|this, _, window, cx| {
                        theme::set_native_terminal(!theme::native_terminal());
                        this.repaint(window, cx);
                    })),
            )
            .child(div().flex().justify_end().child({
                let close = close.clone();
                ui::button("close", "Close", Kind::Plain, true)
                    .on_click(move |_, window, cx| close(window, cx))
            }));
        div().size_full().track_focus(&self.focus).child(ui::dialog(
            "Color Theme",
            icon("palette", 16., ui.accent_icon),
            448.,
            body,
            close,
        ))
    }
}
