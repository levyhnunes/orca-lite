//! Paints the visible grid. Everything is recomputed per frame from a short lock on the
//! terminal; GPUI's line cache makes unchanged rows cheap to reshape.

use crate::{
    boxes, theme,
    view::{Geometry, TerminalInput, TerminalView},
};
use alacritty_terminal::{index::Point as GridPoint, term::cell::Flags, vte::ansi::CursorShape};
use gpui::{
    fill, outline, point, px, relative, size, App, BorderStyle, Bounds, Element, ElementId, Entity,
    Font, FontFeatures, FontStyle, FontWeight, GlobalElementId, Hsla, InspectorElementId, LayoutId,
    Pixels, ShapedLine, SharedString, StrikethroughStyle, Style, TextAlign, TextRun,
    UnderlineStyle, Window,
};
use std::sync::atomic::{AtomicUsize, Ordering};

/// Painted frames, logged by the bench to prove the window was really drawing.
pub static FRAMES: AtomicUsize = AtomicUsize::new(0);

const LINE_HEIGHT: f32 = 1.25;

pub struct TerminalElement {
    pub view: Entity<TerminalView>,
    pub family: SharedString,
    pub font_size: Pixels,
}

struct Batch {
    row: usize,
    col: usize,
    /// Columns per glyph: wide (CJK/emoji) cells get a batch of their own.
    stride: usize,
    text: String,
    runs: Vec<TextRun>,
    pending_spaces: usize,
}

struct Span {
    row: usize,
    cols: std::ops::Range<usize>,
    color: u32,
}

#[derive(Default)]
pub struct Frame {
    backgrounds: Vec<Span>,
    glyphs: Vec<(usize, usize, char, Hsla)>,
    lines: Vec<(usize, usize, ShapedLine)>,
    cursor: Option<(Bounds<Pixels>, CursorShape)>,
    cursor_cell: Bounds<Pixels>,
    marked: Option<ShapedLine>,
}

impl TerminalElement {
    fn font(&self, flags: Flags) -> Font {
        Font {
            family: self.family.clone(),
            features: FontFeatures::disable_ligatures(),
            fallbacks: None,
            weight: if flags.contains(Flags::BOLD) {
                FontWeight::BOLD
            } else {
                FontWeight::NORMAL
            },
            style: if flags.contains(Flags::ITALIC) {
                FontStyle::Italic
            } else {
                FontStyle::Normal
            },
        }
    }

    fn geometry(&self, bounds: Bounds<Pixels>, window: &Window) -> Geometry {
        let text = window.text_system();
        let font = text.resolve_font(&self.font(Flags::empty()));
        let scale = window.scale_factor();
        let cell_width = text
            .advance(font, self.font_size, 'm')
            .map_or(self.font_size * 0.6, |advance| advance.width);
        let content = text.ascent(font, self.font_size) + text.descent(font, self.font_size).abs();
        let line_height = px((f32::from(content) * LINE_HEIGHT * scale).round() / scale);
        Geometry {
            bounds,
            cell: size(cell_width, line_height),
        }
    }
}

impl Element for TerminalElement {
    type RequestLayoutState = ();
    type PrepaintState = Frame;

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, ()) {
        let mut style = Style::default();
        style.size.width = relative(1.).into();
        style.size.height = relative(1.).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        window: &mut Window,
        cx: &mut App,
    ) -> Frame {
        let geometry = self.geometry(bounds, window);
        self.view
            .update(cx, |view, cx| view.set_geometry(geometry, cx));

        let fonts = [
            Flags::empty(),
            Flags::BOLD,
            Flags::ITALIC,
            Flags::BOLD_ITALIC,
        ]
        .map(|flags| self.font(flags));

        let focused = self.view.read(cx).focus.is_focused(window) && window.is_window_active();
        self.view.update(cx, |view, _| view.focused = focused);

        let view = self.view.read(cx);
        let Some(session) = view.session.as_ref() else {
            return Frame::default();
        };
        let mut frame = Frame::default();
        let mut batches: Vec<Batch> = Vec::new();

        session.dirty.store(false, Ordering::Release);
        {
            let term = session.term.lock();
            let content = term.renderable_content();
            let offset = content.display_offset as i32;
            let cursor = content.cursor;
            let shape = match cursor.shape {
                CursorShape::Hidden => CursorShape::Hidden,
                _ if !focused => CursorShape::HollowBlock,
                _ if !view.cursor_on && term.cursor_style().blinking => CursorShape::Hidden,
                shape => shape,
            };
            let cursor_row = (cursor.point.line.0 + offset) as usize;
            let wide = term.grid()[cursor.point].flags.contains(Flags::WIDE_CHAR);
            frame.cursor_cell =
                geometry.cell_bounds(cursor_row, cursor.point.column.0, if wide { 2 } else { 1 });
            if shape != CursorShape::Hidden && cursor_row < term.grid_rows() {
                frame.cursor = Some((frame.cursor_cell, shape));
            }

            for cell in content.display_iter {
                let GridPoint { line, column } = cell.point;
                let (row, col) = ((line.0 + offset) as usize, column.0);
                let flags = cell.flags;
                if flags.intersects(Flags::WIDE_CHAR_SPACER | Flags::LEADING_WIDE_CHAR_SPACER) {
                    continue;
                }
                let stride = if flags.contains(Flags::WIDE_CHAR) {
                    2
                } else {
                    1
                };

                let mut fg = theme::resolve(cell.fg, content.colors);
                let mut bg = theme::resolve(cell.bg, content.colors);
                if flags.contains(Flags::INVERSE) {
                    std::mem::swap(&mut fg, &mut bg);
                }
                if content.selection.is_some_and(|s| s.contains(cell.point)) {
                    bg = theme::term().selection;
                }
                if shape == CursorShape::Block && cell.point == cursor.point {
                    fg = bg;
                    bg = theme::term().cursor;
                }
                if bg != theme::term().background {
                    match frame.backgrounds.last_mut() {
                        Some(span)
                            if span.row == row && span.cols.end == col && span.color == bg =>
                        {
                            span.cols.end += stride
                        }
                        _ => frame.backgrounds.push(Span {
                            row,
                            cols: col..col + stride,
                            color: bg,
                        }),
                    }
                }

                let mut color = theme::hsla(fg);
                if flags.contains(Flags::DIM) {
                    color = color.opacity(0.6);
                }
                let linked = view.link.as_ref().is_some_and(|l| l.contains(cell.point));
                let underline =
                    (linked || flags.intersects(Flags::ALL_UNDERLINES)).then(|| UnderlineStyle {
                        thickness: px(1.),
                        color: cell
                            .underline_color()
                            .map(|c| theme::hsla(theme::resolve(c, content.colors))),
                        wavy: flags.contains(Flags::UNDERCURL),
                    });
                let strikethrough = flags
                    .contains(Flags::STRIKEOUT)
                    .then(|| StrikethroughStyle {
                        thickness: px(1.),
                        color: None,
                    });

                let hidden = flags.contains(Flags::HIDDEN);
                let c = if hidden || cell.c == '\t' || cell.c == '\0' {
                    ' '
                } else {
                    cell.c
                };
                let drawn = boxes::is_drawn(c);
                if drawn {
                    frame.glyphs.push((row, col, c, color));
                }
                let zerowidth = cell.zerowidth().filter(|z| !z.is_empty() && !hidden);
                let blank = drawn
                    || c == ' '
                        && underline.is_none()
                        && strikethrough.is_none()
                        && zerowidth.is_none();

                let continues = batches
                    .last()
                    .is_some_and(|b| b.row == row && b.stride == 1 && stride == 1);
                if blank {
                    if continues {
                        batches.last_mut().unwrap().pending_spaces += 1;
                    }
                    continue;
                }
                if !continues {
                    batches.push(Batch {
                        row,
                        col,
                        stride,
                        text: String::new(),
                        runs: Vec::new(),
                        pending_spaces: 0,
                    });
                }
                let batch = batches.last_mut().unwrap();
                if batch.pending_spaces > 0 {
                    let spaces = std::mem::take(&mut batch.pending_spaces);
                    batch.text.extend(std::iter::repeat_n(' ', spaces));
                    push_run(
                        &mut batch.runs,
                        TextRun {
                            len: spaces,
                            font: fonts[0].clone(),
                            color,
                            background_color: None,
                            underline: None,
                            strikethrough: None,
                        },
                    );
                }
                let start = batch.text.len();
                batch.text.push(c);
                batch.text.extend(zerowidth.into_iter().flatten());
                let font = usize::from(flags.contains(Flags::BOLD))
                    + 2 * usize::from(flags.contains(Flags::ITALIC));
                push_run(
                    &mut batch.runs,
                    TextRun {
                        len: batch.text.len() - start,
                        font: fonts[font].clone(),
                        color,
                        background_color: None,
                        underline,
                        strikethrough,
                    },
                );
            }
        }

        let text_system = window.text_system();
        frame.lines = batches
            .into_iter()
            .map(|batch| {
                let line = text_system.shape_line(
                    batch.text.into(),
                    self.font_size,
                    &batch.runs,
                    Some(geometry.cell.width * batch.stride as f32),
                );
                (batch.row, batch.col, line)
            })
            .collect();
        frame.marked = view.marked.as_ref().map(|text| {
            let run = TextRun {
                len: text.len(),
                font: fonts[0].clone(),
                color: theme::hsla(theme::term().foreground),
                background_color: None,
                underline: Some(UnderlineStyle {
                    thickness: px(1.),
                    color: None,
                    wavy: false,
                }),
                strikethrough: None,
            };
            text_system.shape_line(text.clone().into(), self.font_size, &[run], None)
        });
        frame
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut (),
        frame: &mut Frame,
        window: &mut Window,
        cx: &mut App,
    ) {
        FRAMES.fetch_add(1, Ordering::Relaxed);
        let view = self.view.read(cx);
        let geometry = view.geometry;
        let focus = view.focus.clone();
        window.handle_input(
            &focus,
            TerminalInput {
                view: self.view.clone(),
                cursor: frame.cursor_cell,
            },
            cx,
        );
        TerminalView::track_drag(&self.view, window);

        window.with_content_mask(Some(gpui::ContentMask { bounds }), |window| {
            for span in &frame.backgrounds {
                let cell = geometry.cell_bounds(span.row, span.cols.start, span.cols.len());
                window.paint_quad(fill(cell, theme::hsla(span.color)));
            }
            if let Some((cell, CursorShape::Block)) = frame.cursor {
                window.paint_quad(fill(cell, theme::hsla(theme::term().cursor)));
            }
            for (row, col, c, color) in &frame.glyphs {
                boxes::paint(*c, geometry.cell_bounds(*row, *col, 1), *color, window);
            }
            for (row, col, line) in &frame.lines {
                let origin = geometry.cell_bounds(*row, *col, 1).origin;
                let _ = line.paint(
                    origin,
                    geometry.cell.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
            if let Some(marked) = &frame.marked {
                let origin = frame.cursor_cell.origin;
                let area = Bounds::new(origin, size(marked.width(), geometry.cell.height));
                window.paint_quad(fill(area, theme::hsla(theme::term().background)));
                let _ = marked.paint(
                    origin,
                    geometry.cell.height,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            } else if let Some((cell, shape)) = frame.cursor {
                let color = theme::hsla(theme::term().cursor);
                match shape {
                    CursorShape::Beam => window.paint_quad(fill(
                        Bounds::new(cell.origin, size(px(1.), cell.size.height)),
                        color,
                    )),
                    CursorShape::Underline => {
                        let origin = point(cell.left(), cell.bottom() - px(2.));
                        window.paint_quad(fill(
                            Bounds::new(origin, size(cell.size.width, px(2.))),
                            color,
                        ))
                    }
                    CursorShape::HollowBlock => {
                        window.paint_quad(outline(cell, color, BorderStyle::Solid))
                    }
                    CursorShape::Block | CursorShape::Hidden => {}
                }
            }
        });
    }
}

fn push_run(runs: &mut Vec<TextRun>, run: TextRun) {
    if let Some(last) = runs.last_mut() {
        if last.font == run.font
            && last.color == run.color
            && last.underline == run.underline
            && last.strikethrough == run.strikethrough
        {
            last.len += run.len;
            return;
        }
    }
    runs.push(run);
}

trait GridRows {
    fn grid_rows(&self) -> usize;
}

impl<T> GridRows for alacritty_terminal::Term<T> {
    fn grid_rows(&self) -> usize {
        use alacritty_terminal::grid::Dimensions;
        self.screen_lines()
    }
}
