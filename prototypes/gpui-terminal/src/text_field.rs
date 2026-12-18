//! Single-line text input, just enough for a branch name: typing, IME, paste, delete.
//! The caret stays at the end.

use crate::{
    commands::{Paste, MAC},
    theme,
};
use gpui::{
    canvas, div, prelude::*, px, Bounds, Context, ElementInputHandler, EntityInputHandler,
    EventEmitter, FocusHandle, KeyDownEvent, Pixels, SharedString, UTF16Selection, Window,
};
use std::ops::Range;

pub enum FieldEvent {
    Changed,
    Submit,
}

pub struct TextField {
    pub text: String,
    marked: String,
    placeholder: SharedString,
    pub focus: FocusHandle,
}

impl EventEmitter<FieldEvent> for TextField {}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            text: String::new(),
            marked: String::new(),
            placeholder: placeholder.into(),
            focus: cx.focus_handle(),
        }
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(FieldEvent::Changed);
        cx.notify();
    }

    fn insert(&mut self, text: &str, cx: &mut Context<Self>) {
        self.marked.clear();
        self.text.extend(text.chars().filter(|c| !c.is_control()));
        self.changed(cx);
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        let word = if MAC {
            key.modifiers.alt
        } else {
            key.modifiers.control
        };
        match key.key.as_str() {
            "enter" => cx.emit(FieldEvent::Submit),
            "backspace" if key.modifiers.platform => {
                self.text.clear();
                self.changed(cx);
            }
            "backspace" if word => {
                let kept = self.text.trim_end_matches(|c: char| !c.is_alphanumeric());
                let kept = kept.trim_end_matches(char::is_alphanumeric).len();
                self.text.truncate(kept);
                self.changed(cx);
            }
            "backspace" => {
                self.text.pop();
                self.changed(cx);
            }
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl TextField {
    fn paste_clipboard(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.insert(&text, cx);
        }
    }
}

impl Render for TextField {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let focused = self.focus.is_focused(window);
        let (entity, focus) = (cx.entity(), self.focus.clone());
        let empty = self.text.is_empty() && self.marked.is_empty();
        div()
            .id("field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::paste_clipboard))
            .relative()
            .flex()
            .items_center()
            .h(px(30.))
            .px_2()
            .rounded(px(3.))
            .bg(ui.input)
            .border_1()
            .border_color(if focused { ui.accent } else { ui.line })
            .text_color(ui.fg)
            .child(self.text.clone())
            .child(div().underline().child(self.marked.clone()))
            .when(focused, |field| {
                field.child(div().w(px(1.)).h(px(15.)).flex_none().bg(ui.fg))
            })
            .when(empty, |field| {
                field.child(
                    div()
                        .text_color(ui.fg_muted)
                        .child(self.placeholder.clone()),
                )
            })
            .child(
                canvas(
                    |_, _, _| {},
                    move |bounds, _, window, cx| {
                        window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx)
                    },
                )
                .absolute()
                .size_full(),
            )
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        None
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        let end = self.text.encode_utf16().count();
        Some(UTF16Selection {
            range: end..end,
            reversed: false,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        let start = self.text.encode_utf16().count();
        (!self.marked.is_empty()).then(|| start..start + self.marked.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked.clear();
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.insert(text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.marked = text.to_string();
        cx.notify();
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(bounds)
    }

    fn character_index_for_point(
        &mut self,
        _: gpui::Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        None
    }
}
