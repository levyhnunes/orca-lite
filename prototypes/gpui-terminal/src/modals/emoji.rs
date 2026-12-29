//! Picks the emoji shown next to a project.

use super::closer;
use crate::{
    icons::icon,
    store::Project,
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Kind, Tip},
    workspace::Workspace,
};
use gpui::{
    div, prelude::*, px, rgb, App, Context, Entity, FocusHandle, Focusable, FontWeight, WeakEntity,
    Window,
};
use std::sync::LazyLock;
use unicode_segmentation::UnicodeSegmentation;

/// The app's own list.
static PRESETS: LazyLock<Vec<&str>> = LazyLock::new(|| {
    let source = include_str!("../../../../src/lib/emoji.ts");
    let list = source
        .split_once("PRESETS = [")
        .and_then(|(_, rest)| rest.split_once(']'));
    let list = list.expect("emoji presets").0;
    list.split('"').skip(1).step_by(2).collect()
});

/// What the field keeps after an edit: one emoji, the newest.
fn single(before: &str, after: &str) -> String {
    let mut all = after.trim().graphemes(true);
    let appended = !before.is_empty() && after.starts_with(before);
    let kept = if appended {
        all.next_back()
    } else {
        all.next()
    };
    kept.unwrap_or_default().to_string()
}

pub struct EmojiPicker {
    workspace: WeakEntity<Workspace>,
    project: Project,
    field: Entity<TextField>,
    emoji: String,
}

impl Focusable for EmojiPicker {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.field.focus_handle(cx)
    }
}

impl EmojiPicker {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        project: Project,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let emoji = project.emoji.clone().unwrap_or_default();
        let field = cx.new(|cx| {
            let mut field = TextField::new("Pick or paste an emoji...", cx);
            field.set_text(emoji.clone(), cx);
            field
        });
        cx.subscribe_in(&field, window, |this, field, event, window, cx| {
            let typed = field.read(cx);
            match event {
                FieldEvent::Submit => this.apply(window, cx),
                FieldEvent::Changed if typed.composing() => {}
                FieldEvent::Changed => {
                    this.emoji = single(&this.emoji, typed.text());
                    if typed.text() != this.emoji {
                        let emoji = this.emoji.clone();
                        field.update(cx, |field, cx| field.set_text(emoji, cx));
                    }
                    cx.notify();
                }
            }
        })
        .detach();
        Self {
            workspace,
            project,
            field,
            emoji,
        }
    }

    fn choose(&self, emoji: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.set_emoji(&self.project.id, emoji, cx);
            workspace.close_modal(window, cx);
        });
    }

    fn apply(&self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.emoji.is_empty() {
            self.choose(Some(self.emoji.clone()), window, cx);
        }
    }
}

impl Render for EmojiPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let label = |text: &'static str| {
            div()
                .mb_2()
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.fg_muted)
                .child(text)
        };
        let focused = self.field.read(cx).focus.is_focused(window);
        let presets = PRESETS.iter().enumerate().map(|(ix, emoji)| {
            let selected = self.project.emoji.as_deref() == Some(*emoji);
            div()
                .id(("emoji", ix))
                .flex()
                .h(px(36.))
                .items_center()
                .justify_center()
                .rounded(px(3.))
                .border_1()
                .cursor_pointer()
                .text_size(px(16.))
                .map(|cell| {
                    if selected {
                        cell.border_color(ui.accent).bg(ui.accent_soft)
                    } else {
                        cell.border_color(ui.surface)
                            .bg(ui.input.opacity(0.6))
                            .hover(|style| style.bg(ui.surface_hover))
                    }
                })
                .child(*emoji)
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.choose(Some(PRESETS[ix].to_string()), window, cx)
                }))
        });
        let presets: Vec<_> = presets.collect();
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div().child(label("More emojis")).child(
                    div()
                        .flex()
                        .items_center()
                        .gap_2()
                        .child(
                            ui::field_box(focused)
                                .flex_1()
                                .min_w_0()
                                .child(self.field.clone()),
                        )
                        .child(
                            ui::icon_text_button(
                                "picker",
                                Some(icon("smile-plus", 14., rgb(theme::AMBER))),
                                "Open picker",
                                Kind::Plain,
                                true,
                            )
                            .tip("Open system emoji picker (⌃⌘Space)")
                            .on_click(cx.listener(
                                |this, _, window, cx| {
                                    let focus = this.field.focus_handle(cx);
                                    window.focus(&focus, cx);
                                    this.field.update(cx, |field, cx| field.select_all(cx));
                                    window.show_character_palette();
                                },
                            )),
                        )
                        .child(
                            ui::button("apply", "Apply", Kind::Primary, !self.emoji.is_empty())
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.apply(window, cx)),
                                ),
                        ),
                ),
            )
            .child(
                div()
                    .child(label("Quick picks"))
                    .child(div().grid().grid_cols(8).gap(px(6.)).children(presets)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(div().when(self.project.emoji.is_some(), |side| {
                        side.child(
                            ui::icon_text_button(
                                "remove-emoji",
                                Some(icon("trash-2", 14., ui.danger_text)),
                                "Remove emoji",
                                Kind::Plain,
                                true,
                            )
                            .border_color(ui.surface)
                            .text_color(ui.danger_text)
                            .on_click(
                                cx.listener(|this, _, window, cx| this.choose(None, window, cx)),
                            ),
                        )
                    }))
                    .child({
                        let close = close.clone();
                        ui::button("close", "Close", Kind::Plain, true)
                            .on_click(move |_, window, cx| close(window, cx))
                    }),
            );
        ui::dialog(
            format!("Project Emoji — {}", self.project.name),
            icon("smile", 16., ui.accent_icon),
            448.,
            body,
            close,
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_one_emoji() {
        assert_eq!(PRESETS.len(), 48);
        assert_eq!(PRESETS[5], "🛠️");
        assert_eq!(single("", "👩‍💻x"), "👩‍💻");
        assert_eq!(single("🚀", "🚀🔥"), "🔥", "typing another replaces it");
        assert_eq!(single("🚀", "🔥"), "🔥");
        assert_eq!(single("🚀", ""), "");
    }
}
