//! Single-line text input: caret, selection, clipboard, word jumps, mouse and IME.

use crate::{
    commands::{Copy, Cut, Paste, SelectAll, MAC},
    theme,
};
use gpui::{
    canvas, div, fill, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context,
    CursorStyle, DispatchPhase, ElementInputHandler, EntityInputHandler, EventEmitter, FocusHandle,
    Focusable, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ShapedLine, SharedString, TextAlign, TextRun, UTF16Selection, UnderlineStyle, Window,
};
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

pub enum FieldEvent {
    Changed,
    Submit,
}

pub struct TextField {
    text: String,
    selected: Range<usize>,
    /// The caret is at the start of the selection.
    reversed: bool,
    marked: Option<Range<usize>>,
    placeholder: SharedString,
    font: Option<SharedString>,
    pub disabled: bool,
    pub focus: FocusHandle,
    line: Option<ShapedLine>,
    /// How far the text is scrolled to keep the caret in view.
    scroll: Pixels,
    bounds: Bounds<Pixels>,
    selecting: bool,
}

impl EventEmitter<FieldEvent> for TextField {}

impl Focusable for TextField {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl TextField {
    pub fn new(placeholder: impl Into<SharedString>, cx: &mut Context<Self>) -> Self {
        Self {
            text: String::new(),
            selected: 0..0,
            reversed: false,
            marked: None,
            placeholder: placeholder.into(),
            font: None,
            disabled: false,
            focus: cx.focus_handle(),
            line: None,
            scroll: px(0.),
            bounds: Bounds::default(),
            selecting: false,
        }
    }

    pub fn font(mut self, font: SharedString) -> Self {
        self.font = Some(font);
        self
    }

    pub fn text(&self) -> &str {
        &self.text
    }

    /// Whether an input method is still composing.
    pub fn composing(&self) -> bool {
        self.marked.is_some()
    }

    /// Replaces the text without reporting a change.
    pub fn set_text(&mut self, text: impl Into<String>, cx: &mut Context<Self>) {
        self.text = text.into();
        self.marked = None;
        self.move_to(self.text.len(), cx);
    }

    pub fn select_all(&mut self, cx: &mut Context<Self>) {
        self.selected = 0..self.text.len();
        self.reversed = false;
        cx.notify();
    }

    fn caret(&self) -> usize {
        if self.reversed {
            self.selected.start
        } else {
            self.selected.end
        }
    }

    fn move_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        self.selected = offset..offset;
        self.reversed = false;
        cx.notify();
    }

    fn select_to(&mut self, offset: usize, cx: &mut Context<Self>) {
        let anchor = if self.reversed {
            self.selected.end
        } else {
            self.selected.start
        };
        self.reversed = offset < anchor;
        self.selected = offset.min(anchor)..offset.max(anchor);
        cx.notify();
    }

    fn replace(&mut self, range: Range<usize>, text: &str, cx: &mut Context<Self>) {
        if self.disabled {
            return;
        }
        let text: String = text.chars().filter(|c| !c.is_control()).collect();
        self.text.replace_range(range.clone(), &text);
        self.marked = None;
        self.move_to(range.start + text.len(), cx);
        cx.emit(FieldEvent::Changed);
    }

    /// Where a move of one character, word or line from the caret ends.
    fn target(&self, forward: bool, word: bool, line: bool) -> usize {
        let caret = self.caret();
        let (before, after) = self.text.split_at(caret);
        match (forward, line, word) {
            (false, true, _) => 0,
            (true, true, _) => self.text.len(),
            (false, _, true) => before
                .unicode_word_indices()
                .next_back()
                .map_or(0, |(ix, _)| ix),
            (true, _, true) => after
                .unicode_word_indices()
                .next()
                .map_or(self.text.len(), |(ix, word)| caret + ix + word.len()),
            (false, ..) => before
                .grapheme_indices(true)
                .next_back()
                .map_or(0, |(ix, _)| ix),
            (true, ..) => caret + after.graphemes(true).next().map_or(0, str::len),
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        // Keys belong to the input method while it composes.
        if self.marked.is_some() {
            return;
        }
        let key = &event.keystroke;
        let modifiers = key.modifiers;
        let word = if MAC {
            modifiers.alt
        } else {
            modifiers.control
        };
        let line = MAC && modifiers.platform;
        match key.key.as_str() {
            "enter" => cx.emit(FieldEvent::Submit),
            "left" | "right" | "home" | "end" => {
                let forward = matches!(key.key.as_str(), "right" | "end");
                let edge = line || matches!(key.key.as_str(), "home" | "end");
                if modifiers.shift {
                    self.select_to(self.target(forward, word, edge), cx);
                } else if !self.selected.is_empty() && !word && !edge {
                    let side = if forward {
                        self.selected.end
                    } else {
                        self.selected.start
                    };
                    self.move_to(side, cx);
                } else {
                    self.move_to(self.target(forward, word, edge), cx);
                }
            }
            "backspace" | "delete" => {
                let range = if self.selected.is_empty() {
                    let to = self.target(key.key == "delete", word, line);
                    to.min(self.caret())..to.max(self.caret())
                } else {
                    self.selected.clone()
                };
                if !range.is_empty() {
                    self.replace(range, "", cx);
                }
            }
            // Elsewhere, Ctrl with Shift belongs to the terminal and plain Ctrl to fields.
            "a" if !MAC && modifiers.control => self.select_all(cx),
            "c" if !MAC && modifiers.control => self.copy_selection(cx),
            "x" if !MAC && modifiers.control => self.cut_selection(cx),
            "v" if !MAC && modifiers.control => self.paste_clipboard(cx),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn copy_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            let text = self.text[self.selected.clone()].to_string();
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn cut_selection(&mut self, cx: &mut Context<Self>) {
        if !self.selected.is_empty() {
            self.copy_selection(cx);
            self.replace(self.selected.clone(), "", cx);
        }
    }

    fn paste_clipboard(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.replace(
                self.selected.clone(),
                text.trim_end_matches(['\r', '\n']),
                cx,
            );
        }
    }

    fn index_at(&self, position: Point<Pixels>) -> usize {
        let x = position.x - self.bounds.left() + self.scroll;
        match &self.line {
            Some(line) if !self.text.is_empty() => line.closest_index_for_x(x).min(self.text.len()),
            _ => 0,
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        cx.stop_propagation();
        let at = self.index_at(event.position);
        match event.click_count {
            1 if event.modifiers.shift => self.select_to(at, cx),
            1 => self.move_to(at, cx),
            2 => {
                let words = self.text.unicode_word_indices();
                let mut words = words.map(|(ix, word)| ix..ix + word.len());
                if let Some(word) = words.find(|word| word.start <= at && at <= word.end) {
                    self.selected = word;
                    self.reversed = false;
                    cx.notify();
                }
            }
            _ => self.select_all(cx),
        }
        self.selecting = event.click_count == 1;
    }

    fn byte_at(&self, offset: usize) -> usize {
        let mut seen = 0;
        for (ix, c) in self.text.char_indices() {
            if seen >= offset {
                return ix;
            }
            seen += c.len_utf16();
        }
        self.text.len()
    }

    fn to_utf16(&self, range: &Range<usize>) -> Range<usize> {
        let count = |end: usize| self.text[..end].encode_utf16().count();
        count(range.start)..count(range.end)
    }

    /// The range an input method means: what it names, else its composition, else the selection.
    fn edited(&self, range: Option<Range<usize>>) -> Range<usize> {
        match range {
            Some(range) => self.byte_at(range.start)..self.byte_at(range.end),
            None => self.marked.clone().unwrap_or(self.selected.clone()),
        }
    }

    /// Shapes the text for this frame and scrolls it to the caret.
    fn shape(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let ui = theme::ui();
        let style = window.text_style();
        let run = |len: usize| TextRun {
            len,
            font: style.font(),
            color: style.color,
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        let (text, runs): (SharedString, _) = if self.text.is_empty() {
            let mut run = run(self.placeholder.len());
            run.color = ui.fg_muted.into();
            (self.placeholder.clone(), vec![run])
        } else {
            let marked = self.marked.clone().unwrap_or(0..0);
            let mut middle = run(marked.len());
            middle.underline = Some(UnderlineStyle {
                color: Some(style.color),
                thickness: px(1.),
                wavy: false,
            });
            let runs = [run(marked.start), middle, run(self.text.len() - marked.end)];
            let runs = runs.into_iter().filter(|run| run.len > 0).collect();
            (self.text.clone().into(), runs)
        };
        let font_size = style.font_size.to_pixels(window.rem_size());
        let line = window
            .text_system()
            .shape_line(text, font_size, &runs, None);
        let caret = if self.text.is_empty() {
            px(0.)
        } else {
            line.x_for_index(self.caret())
        };
        let room = bounds.size.width - px(2.);
        self.scroll = self.scroll.min(caret).max(caret - room).max(px(0.));
        self.line = Some(line);
        self.bounds = bounds;
    }

    fn paint(&self, window: &mut Window, cx: &mut App) {
        let Some(line) = &self.line else { return };
        let (ui, bounds) = (theme::ui(), self.bounds);
        let x = |index: usize| bounds.left() - self.scroll + line.x_for_index(index);
        let focused = self.focus.is_focused(window) && window.is_window_active();
        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            if !self.selected.is_empty() {
                let from = point(x(self.selected.start), bounds.top());
                let to = point(x(self.selected.end), bounds.bottom());
                window.paint_quad(fill(Bounds::from_corners(from, to), ui.accent_soft));
            }
            let origin = point(bounds.left() - self.scroll, bounds.top());
            let _ = line.paint(
                origin,
                bounds.size.height,
                TextAlign::Left,
                None,
                window,
                cx,
            );
            if focused && self.selected.is_empty() && !self.disabled {
                let at = if self.text.is_empty() {
                    bounds.left()
                } else {
                    x(self.caret())
                };
                let caret = Bounds::new(point(at, bounds.top()), size(px(1.), bounds.size.height));
                window.paint_quad(fill(caret, ui.fg));
            }
        });
    }
}

impl Render for TextField {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let entity = cx.entity();
        div()
            .id("field")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(|this, _: &Copy, _, cx| this.copy_selection(cx)))
            .on_action(cx.listener(|this, _: &Cut, _, cx| this.cut_selection(cx)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste_clipboard(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, cx| this.select_all(cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .cursor(CursorStyle::IBeam)
            .flex_1()
            .min_w_0()
            .h(px(16.))
            .text_color(theme::ui().fg)
            .when(self.disabled, |field| field.opacity(0.6))
            .when_some(self.font.clone(), |field, font| field.font_family(font))
            .child(
                canvas(
                    {
                        let entity = entity.clone();
                        move |bounds, window, cx| {
                            entity.update(cx, |field, _| field.shape(bounds, window));
                        }
                    },
                    move |bounds, _, window, cx| {
                        let focus = entity.read(cx).focus.clone();
                        let input = ElementInputHandler::new(bounds, entity.clone());
                        window.handle_input(&focus, input, cx);
                        entity.update(cx, |field, cx| field.paint(window, cx));
                        // Window-level, so a drag keeps selecting outside the field.
                        let field = entity.clone();
                        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
                            if phase == DispatchPhase::Capture && field.read(cx).selecting {
                                field.update(cx, |field, cx| {
                                    let at = field.index_at(event.position);
                                    field.select_to(at, cx);
                                });
                            }
                        });
                        window.on_mouse_event(move |_: &MouseUpEvent, _, _, cx| {
                            entity.update(cx, |field, _| field.selecting = false);
                        });
                    },
                )
                .size_full(),
            )
    }
}

impl EntityInputHandler for TextField {
    fn text_for_range(
        &mut self,
        range: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let range = self.edited(Some(range));
        actual.replace(self.to_utf16(&range));
        Some(self.text[range].to_string())
    }

    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: self.to_utf16(&self.selected),
            reversed: self.reversed,
        })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.marked.as_ref().map(|range| self.to_utf16(range))
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.marked = None;
        cx.notify();
    }

    fn replace_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.replace(self.edited(range), text, cx);
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        range: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let range = self.edited(range);
        let start = range.start;
        self.replace(range, text, cx);
        if !self.disabled && !text.is_empty() {
            self.marked = Some(start..self.selected.end);
        }
    }

    fn bounds_for_range(
        &mut self,
        range: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let line = self.line.as_ref().filter(|_| !self.text.is_empty());
        let x = line.map_or(px(0.), |line| {
            line.x_for_index(self.byte_at(range.start)) - self.scroll
        });
        let origin = point(bounds.left() + x, bounds.top());
        Some(Bounds::new(origin, size(px(1.), bounds.size.height)))
    }

    fn character_index_for_point(
        &mut self,
        at: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let at = self.index_at(at);
        Some(self.to_utf16(&(0..at)).end)
    }
}
