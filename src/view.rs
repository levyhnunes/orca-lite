//! Interaction for one terminal tab: keyboard, IME, mouse, scrolling, selection, links.

use crate::{
    agent::{AgentState, AgentStatusEvent, AgentTracker},
    agent_hooks::canonical_agent_id,
    commands::{ClearTerminal, Copy, Paste, SelectAll, MAC},
    element::TerminalElement,
    host::{new_id, Services},
    icons::icon,
    keys, links,
    pty_host::RunningTerminal,
    session::{GridSize, Launch, Session, SessionEvent},
    theme, ui,
    wheel::Wheel,
};
use alacritty_terminal::{
    grid::{Dimensions, Scroll},
    index::{Column, Line, Point as GridPoint, Side},
    selection::{Selection, SelectionType},
    term::{viewport_to_point, TermMode},
};
use futures::{channel::mpsc::UnboundedReceiver, StreamExt};
use gpui::{
    div, point, prelude::*, px, size, App, Bounds, ClipboardItem, Context, CursorStyle,
    DispatchPhase, Div, Entity, EventEmitter, ExternalPaths, FocusHandle, InputHandler,
    KeyDownEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, ScrollEvent, SharedString, Size, Task, UTF16Selection, Window,
};
use std::{
    ops::Range,
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

/// After something that may start or end an agent, when to look at what runs: once the shell
/// had time to act, and once a slow start or end is over.
const LOOKS: [Duration; 2] = [Duration::from_millis(300), Duration::from_millis(1700)];
const BLINK: Duration = Duration::from_millis(530);

#[derive(Clone, Copy, Default)]
pub struct Geometry {
    pub bounds: Bounds<Pixels>,
    pub cell: Size<Pixels>,
}

impl Geometry {
    pub fn grid_size(&self) -> Option<GridSize> {
        let cols = (self.bounds.size.width / self.cell.width).floor();
        let rows = (self.bounds.size.height / self.cell.height).floor();
        (cols >= 2. && rows >= 2.).then(|| GridSize {
            cols: cols as u16,
            rows: rows as u16,
            cell_width: f32::from(self.cell.width).round() as u16,
            cell_height: f32::from(self.cell.height).round() as u16,
        })
    }

    /// Cell rectangle snapped to half points, so neighbouring fills never leave seams.
    pub fn cell_bounds(&self, row: usize, col: usize, cols: usize) -> Bounds<Pixels> {
        let snap = |v: Pixels| px((f32::from(v) * 2.).round() / 2.);
        let left = self.bounds.left() + self.cell.width * col as f32;
        let top = self.bounds.top() + self.cell.height * row as f32;
        Bounds::from_corners(
            point(snap(left), snap(top)),
            point(
                snap(left + self.cell.width * cols as f32),
                snap(top + self.cell.height),
            ),
        )
    }

    /// Viewport row/column under the pointer, clamped to the grid, and the cell half.
    fn hit(&self, position: Point<Pixels>, grid: GridSize) -> (usize, usize, Side) {
        let x = ((position.x - self.bounds.left()) / self.cell.width).max(0.);
        let y = ((position.y - self.bounds.top()) / self.cell.height).max(0.);
        let col = (x as usize).min(usize::from(grid.cols) - 1);
        let row = (y as usize).min(usize::from(grid.rows) - 1);
        let side = if x - col as f32 > 0.5 {
            Side::Right
        } else {
            Side::Left
        };
        (row, col, side)
    }
}

pub struct Link {
    start: GridPoint,
    end: GridPoint,
    pub uri: String,
}

impl Link {
    pub fn contains(&self, point: GridPoint) -> bool {
        self.start <= point && point <= self.end
    }
}

/// Something the rest of the window shows about a tab has changed.
pub enum TabEvent {
    Exited,
    Restarted,
    /// Carries the agent's previous state.
    Agent(Option<AgentState>),
    Renamed,
    /// The tab on screen printed something. Sent at most once a second.
    Output,
}

/// How often a busy tab on screen says it printed something.
const OUTPUT_EVERY: Duration = Duration::from_secs(1);

pub struct TerminalView {
    pub id: String,
    /// New at every spawn, so reports from an earlier shell are told apart.
    pty: String,
    services: Arc<Services>,
    pub session: Option<Session>,
    pub focus: FocusHandle,
    pub geometry: Geometry,
    pub cursor_on: bool,
    pub marked: Option<String>,
    pub link: Option<Link>,
    pub title: SharedString,
    /// What the program says it is about, as its terminal title.
    topic: Option<SharedString>,
    /// The label the rest of the app was last told.
    told: SharedString,
    pub agent: AgentTracker,
    pub font_size: Pixels,
    family: SharedString,
    pub cwd: PathBuf,
    /// Typed at the first prompt but not submitted, so nothing runs without the user.
    pub prefill: Option<String>,
    pub focused: bool,
    visible: bool,
    selecting: bool,
    wheel: Wheel,
    last_report: Option<(usize, usize)>,
    output_told: Option<Instant>,
    /// Looks at which agent runs, while `looking`.
    _look: Option<Task<()>>,
    looking: bool,
    /// Set once the shell ends, with its code when known.
    pub exit: Option<Option<u32>>,
    error: Option<SharedString>,
    _events: Option<Task<()>>,
    _blink: Task<()>,
}

/// A terminal title without the marks and spinners that agents put before it.
fn topic(title: &str) -> Option<SharedString> {
    let mark = |c: char| c.is_whitespace() || (!c.is_alphanumeric() && (!c.is_ascii() || c == '*'));
    let topic = title.trim_start_matches(mark).trim_end();
    (!topic.is_empty()).then(|| topic.to_string().into())
}

impl EventEmitter<TabEvent> for TerminalView {}

impl TerminalView {
    pub fn new(
        cwd: PathBuf,
        title: SharedString,
        family: SharedString,
        font_size: Pixels,
        services: Arc<Services>,
        cx: &mut Context<Self>,
    ) -> Self {
        let blink = cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(BLINK).await;
            let alive = this.update(cx, |view, cx| {
                // Hidden tabs and unfocused windows never repaint just to blink.
                if view.visible && view.focused {
                    view.cursor_on = !view.cursor_on;
                    cx.notify();
                }
            });
            if alive.is_err() {
                break;
            }
        });
        // Closed tabs leave the messaging hub, and their PTY can no longer be written to.
        cx.on_release(|view: &mut Self, _| {
            view.services.ptys.unregister(&view.pty);
            view.services
                .hub
                .remove_tabs(std::slice::from_ref(&view.id));
        })
        .detach();
        Self {
            id: new_id("term"),
            pty: String::new(),
            services,
            session: None,
            focus: cx.focus_handle(),
            geometry: Geometry::default(),
            cursor_on: true,
            marked: None,
            link: None,
            told: title.clone(),
            title,
            topic: None,
            agent: AgentTracker::default(),
            font_size,
            family,
            cwd,
            prefill: None,
            focused: false,
            visible: false,
            selecting: false,
            wheel: Wheel::default(),
            last_report: None,
            output_told: None,
            _look: None,
            looking: false,
            exit: None,
            error: None,
            _events: None,
            _blink: blink,
        }
    }

    pub fn set_visible(&mut self, visible: bool, cx: &mut Context<Self>) {
        self.visible = visible;
        if visible {
            self.cursor_on = true;
            cx.notify();
        }
    }

    /// Called from layout: spawns the PTY on first paint, at its real size.
    pub fn set_geometry(&mut self, geometry: Geometry, cx: &mut Context<Self>) {
        self.geometry = geometry;
        let Some(size) = geometry.grid_size() else {
            return;
        };
        if let Some(session) = &self.session {
            session.resize(size);
            return;
        }
        if self.exit.is_some() {
            return;
        }
        self.start(size, cx);
    }

    /// Spawns the shell. Tabs on screen start at their first paint, at their real size;
    /// an agent opened for a message starts at once, in the background.
    pub fn start(&mut self, size: GridSize, cx: &mut Context<Self>) {
        if self.session.is_some() {
            return;
        }
        self.register(new_id("pty"));
        let launch = Launch {
            pty: self.pty.clone(),
            tab: self.id.clone(),
            cwd: self.cwd.clone(),
            env: self.services.shell_env(&self.id, &self.pty, &self.cwd),
        };
        let opened = Session::spawn(launch, size, &self.services.pty_host);
        self.connect(opened, cx);
    }

    /// Shows a terminal that kept running while the app was closed.
    pub fn restore(&mut self, terminal: RunningTerminal, cx: &mut Context<Self>) {
        self.id = terminal.tab;
        self.register(terminal.pty);
        // What its agent did last. If it is gone by now, `look_for_agent` finds out.
        if let Some(last) = self.services.hooks.read_last(&self.id, &self.pty) {
            self.agent.on_hook(&last);
            let agent = last.agent_name.as_deref().and_then(canonical_agent_id);
            let (status, ended) = (last.status, last.session_ended);
            // Nothing waits to be delivered to a tab that was just registered.
            let hub = &self.services.hub;
            hub.on_status(&self.id, Some(&self.pty), agent, status, ended);
            // The script leaves the whole event, with what a tool was asked: keep less.
            self.services.remember(&self.pty, self.agent.last());
        }
        let opened = Session::attach(self.pty.clone(), &self.services.pty_host);
        self.connect(opened, cx);
    }

    /// Ends the shell. A tab that is only dropped leaves a hosted one running.
    pub fn close(&self) {
        if let Some(session) = &self.session {
            session.close();
            self.services.withdraw(&self.pty);
        }
    }

    fn register(&mut self, pty: String) {
        let previous = std::mem::replace(&mut self.pty, pty);
        self.services.ptys.unregister(&previous);
        self.services.publish(&self.pty);
        // Another shell in this tab: any agent that ran there before is gone.
        let cwd = self.cwd.to_string_lossy();
        let title = Some(self.title.as_ref());
        self.told = self.title.clone();
        self.services
            .hub
            .register_pty(&self.id, &self.pty, &cwd, title);
    }

    fn connect(
        &mut self,
        opened: Result<(Session, UnboundedReceiver<SessionEvent>), String>,
        cx: &mut Context<Self>,
    ) {
        match opened {
            Ok((session, mut events)) => {
                if let Some(command) = self.prefill.take() {
                    session.write(command);
                }
                self.services.ptys.register(&self.pty, session.agent_port());
                self.session = Some(session);
                self.look_for_agent(cx);
                self._events = Some(cx.spawn(async move |this, cx| {
                    while let Some(event) = events.next().await {
                        if this
                            .update(cx, |view, cx| view.on_event(event, cx))
                            .is_err()
                        {
                            break;
                        }
                    }
                }));
            }
            Err(error) => self.failed(error, cx),
        }
    }

    fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.session = None;
        self.error = Some(format!("Failed to start PTY: {error}").into());
        self.exit = Some(Some(1));
        cx.emit(TabEvent::Exited);
        cx.notify();
    }

    fn exit_bar(&self, code: Option<u32>, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let code = code.map_or(String::new(), |code| format!(" with code {code}"));
        div()
            .flex()
            .flex_none()
            .items_center()
            .justify_between()
            .px_3()
            .py(px(6.))
            .border_t_1()
            .border_color(ui.line_subtle)
            .bg(ui.header)
            .text_size(px(12.))
            .text_color(ui.fg_muted)
            .child(format!("Terminal process exited{code}."))
            .child(
                ui::icon_text_button(
                    "restart-terminal",
                    Some(icon("rotate-cw", 12., ui.accent_fg)),
                    "Restart Terminal",
                    ui::Kind::Primary,
                    true,
                )
                .h(px(24.))
                .text_size(px(11.5))
                .on_click(cx.listener(|this, _, window, cx| {
                    this.restart(cx);
                    window.focus(&this.focus, cx);
                })),
            )
    }

    /// Starts a new shell in the same tab.
    pub fn restart(&mut self, cx: &mut Context<Self>) {
        self.close();
        self.session = None;
        self._events = None;
        self.exit = None;
        self.error = None;
        self.link = None;
        self.track(cx, AgentTracker::forget);
        cx.emit(TabEvent::Restarted);
        cx.notify();
    }

    /// Feeds the agent tracker and reports a change of state.
    fn track(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut AgentTracker) -> bool) {
        let before = self.agent.state().cloned();
        if f(&mut self.agent) {
            if self.session.is_some() && self.exit.is_none() {
                self.services.remember(&self.pty, self.agent.last());
            }
            self.relabel();
            cx.emit(TabEvent::Agent(before));
        }
    }

    /// The name shown: the user's, or else what the agent in it works on.
    pub fn label(&self) -> SharedString {
        let numbered = self.title.strip_prefix("Terminal ");
        let unnamed = numbered.is_some_and(|n| n.parse::<u32>().is_ok());
        match &self.topic {
            Some(topic) if unnamed && self.agent.name().is_some() => topic.clone(),
            _ => self.title.clone(),
        }
    }

    pub fn rename(&mut self, title: SharedString) {
        self.title = title;
        self.relabel();
    }

    /// Agents address each other by the name on the tab. Returns whether it changed.
    fn relabel(&mut self) -> bool {
        let label = self.label();
        let changed = self.told != label;
        if changed {
            self.services.hub.set_title(&self.id, &label);
            self.told = label;
        }
        changed
    }

    /// Asks the system which agent runs here, off the UI thread. Never on a timer of its own:
    /// only after a key, a title or a hook that may have started or ended one.
    fn look_for_agent(&mut self, cx: &mut Context<Self>) {
        self.looking = true;
        self._look = Some(cx.spawn(async move |this, cx| {
            for wait in LOOKS {
                cx.background_executor().timer(wait).await;
                let port = this.read_with(cx, |view, _| {
                    view.session.as_ref().map(|session| session.agent_port())
                });
                let Ok(Some(port)) = port else { break };
                let found = cx.background_spawn(async move { port.foreground() }).await;
                let told = this.update(cx, |view, cx| {
                    if let Some(found) = found.filter(|_| view.exit.is_none()) {
                        view.track(cx, |agent| agent.on_foreground(found));
                    }
                });
                if told.is_err() {
                    return;
                }
            }
            let _ = this.update(cx, |view, _| view.looking = false);
        }));
    }

    pub fn on_hook(&mut self, event: &AgentStatusEvent, cx: &mut Context<Self>) {
        let current = event.pty_id.as_ref().is_none_or(|pty| *pty == self.pty);
        if current && self.session.is_some() && self.exit.is_none() {
            self.track(cx, |agent| agent.on_hook(event));
            if event.session_ended {
                self.look_for_agent(cx);
            }
        }
    }

    pub fn dismiss_done(&mut self, cx: &mut Context<Self>) {
        self.track(cx, AgentTracker::dismiss_done);
    }

    fn on_event(&mut self, event: SessionEvent, cx: &mut Context<Self>) {
        match event {
            SessionEvent::Wake => {
                if self.visible {
                    // The cells under the pointer may have changed: a stale link would
                    // open the wrong URL. The next mouse move finds it again.
                    self.link = None;
                    cx.notify();
                    if self
                        .output_told
                        .is_none_or(|at| at.elapsed() >= OUTPUT_EVERY)
                    {
                        self.output_told = Some(Instant::now());
                        cx.emit(TabEvent::Output);
                    }
                }
            }
            SessionEvent::Title(title) => {
                self.track(cx, |agent| agent.on_title(&title));
                // Without the spinner some agents put in it, it seldom changes: then another
                // program may be there, such as the shell after an agent that died.
                let topic = topic(&title);
                if self.topic != topic {
                    self.topic = topic;
                    if !self.looking {
                        self.look_for_agent(cx);
                    }
                    if self.relabel() {
                        cx.emit(TabEvent::Renamed);
                    }
                }
            }
            SessionEvent::Osc(osc) => self.track(cx, |agent| agent.on_osc(&osc)),
            SessionEvent::Bell => {
                let visible = self.visible;
                self.track(cx, |agent| agent.on_bell(visible));
            }
            SessionEvent::Copy(text) => cx.write_to_clipboard(ClipboardItem::new_string(text)),
            SessionEvent::Failed(error) => self.failed(error, cx),
            SessionEvent::Exit(code) => {
                self.services.withdraw(&self.pty);
                self.exit = Some(code);
                cx.notify();
                self.track(cx, AgentTracker::forget);
                cx.emit(TabEvent::Exited);
            }
        }
    }

    fn mode(&self) -> TermMode {
        self.session
            .as_ref()
            .map_or(TermMode::NONE, |s| *s.term.lock().mode())
    }

    /// Sends user input: snaps to the prompt and drops the selection, like xterm.js.
    fn send(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        let Some(session) = &self.session else { return };
        {
            let mut term = session.term.lock();
            term.selection = None;
            term.scroll_display(Scroll::Bottom);
        }
        session.write(bytes);
        self.cursor_on = true;
        cx.notify();
    }

    /// Whether pasted lines arrive as one block. Without it, each line would run.
    pub fn accepts_paste(&self) -> bool {
        self.session.is_some()
            && self.exit.is_none()
            && self.mode().contains(TermMode::BRACKETED_PASTE)
    }

    pub fn paste(&mut self, text: &str, cx: &mut Context<Self>) {
        let bytes = keys::paste_bytes(text, self.mode());
        self.send(bytes, cx);
    }

    /// Scrolls the scrollback by whole lines (positive = towards older output).
    pub fn scroll_lines(&mut self, lines: i32, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            session.term.lock().scroll_display(Scroll::Delta(lines));
            cx.notify();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // While composing (dead keys, CJK), every key belongs to the input method.
        // AltGr reports Ctrl+Alt on Windows, yet types a character.
        if self.marked.is_some() || event.prefer_character_input {
            return;
        }
        let key = &event.keystroke;
        // Windows and Linux: Ctrl+C copies a selection, and interrupts without one.
        let ctrl_c = key.key == "c" && key.modifiers == Modifiers::control();
        if !MAC && ctrl_c && self.selected_text().is_some() {
            self.copy(&Copy, window, cx);
            if let Some(session) = &self.session {
                session.term.lock().selection = None;
            }
            cx.notify();
            return cx.stop_propagation();
        }
        if let Some(bytes) = keys::to_bytes(key, self.mode()) {
            let interrupt = key.key == "escape" || ctrl_c;
            self.track(cx, |agent| agent.on_key(key.key == "enter", interrupt));
            // What starts an agent, and what ends or suspends one.
            let ends = key.modifiers == Modifiers::control()
                && matches!(key.key.as_str(), "c" | "d" | "z");
            if key.key == "enter" || ends {
                if self.agent.name().is_none() {
                    // The shell's own title is not what the next program is about.
                    self.topic = None;
                }
                self.look_for_agent(cx);
            }
            let pages = match key.key.as_str() {
                "pageup" => 1,
                "pagedown" => -1,
                _ => 0,
            };
            // Shift+PageUp/PageDown read the scrollback, as in xterm.js.
            if pages != 0 && key.modifiers.shift {
                let rows = self
                    .session
                    .as_ref()
                    .map_or(0, |s| i32::from(s.size().rows));
                self.scroll_lines(pages * (rows - 1), cx);
            } else {
                self.send(bytes, cx);
            }
            cx.stop_propagation();
        }
    }

    fn selected_text(&self) -> Option<String> {
        let text = self.session.as_ref()?.term.lock().selection_to_string()?;
        (!text.is_empty()).then_some(text)
    }

    fn copy(&mut self, _: &Copy, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = self.selected_text() {
            cx.write_to_clipboard(ClipboardItem::new_string(text));
        }
    }

    fn paste_clipboard(&mut self, _: &Paste, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
            self.paste(&text, cx);
        }
    }

    fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            let start = GridPoint::new(term.topmost_line(), Column(0));
            let end = GridPoint::new(term.bottommost_line(), term.last_column());
            let mut all = Selection::new(SelectionType::Simple, start, Side::Left);
            all.update(end, Side::Right);
            term.selection = Some(all);
        }
        cx.notify();
    }

    /// Keeps only the line the cursor is on, moved to the top, like xterm.js's `clear()`.
    fn clear(&mut self, _: &ClearTerminal, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(session) = &self.session {
            let mut term = session.term.lock();
            term.selection = None;
            let grid = term.grid_mut();
            let (row, rows) = (grid.cursor.point.line, grid.screen_lines() as i32);
            if row.0 > 0 {
                grid.scroll_up(&(Line(0)..Line(rows)), row.0 as usize);
                grid.cursor.point.line = Line(0);
            }
            grid.reset_region(Line(1)..);
            grid.clear_history();
            grid.scroll_display(Scroll::Bottom);
        }
        cx.notify();
    }

    /// Grid point under the pointer, in scrollback coordinates.
    fn grid_point(&self, position: Point<Pixels>) -> Option<(GridPoint, Side)> {
        let session = self.session.as_ref()?;
        let (row, col, side) = self.geometry.hit(position, session.size());
        let offset = session.term.lock().grid().display_offset();
        Some((
            viewport_to_point(offset, GridPoint::new(row, Column(col))),
            side,
        ))
    }

    /// Reports a mouse event when the program asked for it; Shift bypasses tracking.
    fn report_mouse(
        &mut self,
        button: u8,
        pressed: bool,
        position: Point<Pixels>,
        modifiers: &Modifiers,
    ) {
        let mode = self.mode();
        let Some(session) = &self.session else { return };
        let (row, col, _) = self.geometry.hit(position, session.size());
        let code = button + 8 * u8::from(modifiers.alt) + 16 * u8::from(modifiers.control);
        if mode.contains(TermMode::SGR_MOUSE) {
            let suffix = if pressed { 'M' } else { 'm' };
            session.write(format!("\x1b[<{code};{};{}{suffix}", col + 1, row + 1));
        } else if col < 223 && row < 223 {
            let code = if pressed { code } else { 3 };
            session.write(vec![
                0x1b,
                b'[',
                b'M',
                32 + code,
                33 + col as u8,
                33 + row as u8,
            ]);
        }
    }

    fn tracks_mouse(&self, modifiers: &Modifiers) -> bool {
        !modifiers.shift && self.mode().intersects(TermMode::MOUSE_MODE)
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus, cx);
        let button = match event.button {
            MouseButton::Left => 0,
            MouseButton::Middle => 1,
            MouseButton::Right => 2,
            _ => return,
        };
        if self.tracks_mouse(&event.modifiers) && !event.modifiers.platform {
            self.report_mouse(button, true, event.position, &event.modifiers);
            return;
        }
        if button != 0 {
            return;
        }
        let Some((point, side)) = self.grid_point(event.position) else {
            return;
        };
        let kind = match event.click_count {
            1 if event.modifiers.alt => SelectionType::Block,
            1 => SelectionType::Simple,
            2 => SelectionType::Semantic,
            _ => SelectionType::Lines,
        };
        if let Some(session) = &self.session {
            session.term.lock().selection = Some(Selection::new(kind, point, side));
        }
        self.selecting = true;
        cx.notify();
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if !self.selecting {
            if self.tracks_mouse(&event.modifiers) {
                let button = match event.button {
                    MouseButton::Left => 0,
                    MouseButton::Middle => 1,
                    _ => 2,
                };
                self.report_mouse(button, false, event.position, &event.modifiers);
            }
            return;
        }
        self.selecting = false;
        let Some(session) = &self.session else { return };
        let clicked = {
            let mut term = session.term.lock();
            let empty = term.selection.as_ref().is_none_or(Selection::is_empty);
            if empty {
                term.selection = None;
            }
            empty
        };
        if clicked {
            if let Some(link) = &self.link {
                cx.open_url(&link.uri);
            }
        }
        cx.notify();
    }

    /// Window-level listener, so a drag keeps selecting outside the terminal's bounds.
    pub fn track_drag(view: &Entity<Self>, window: &mut Window) {
        let view = view.clone();
        window.on_mouse_event(move |event: &MouseMoveEvent, phase, _, cx| {
            if phase == DispatchPhase::Capture && view.read(cx).selecting {
                view.update(cx, |view, cx| view.drag_to(event.position, cx));
            }
        });
    }

    fn drag_to(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let bounds = self.geometry.bounds;
        if position.y < bounds.top() {
            self.scroll_lines(1, cx);
        } else if position.y > bounds.bottom() {
            self.scroll_lines(-1, cx);
        }
        let Some((point, side)) = self.grid_point(position) else {
            return;
        };
        if let Some(session) = &self.session {
            if let Some(selection) = &mut session.term.lock().selection {
                selection.update(point, side);
            }
        }
        cx.notify();
    }

    fn on_mouse_move(&mut self, event: &MouseMoveEvent, _: &mut Window, cx: &mut Context<Self>) {
        if self.selecting {
            return;
        }
        let mode = self.mode();
        if self.tracks_mouse(&event.modifiers) {
            let button = match event.pressed_button {
                Some(MouseButton::Left) => 32,
                Some(MouseButton::Middle) => 33,
                Some(MouseButton::Right) => 34,
                _ => 35,
            };
            let wanted = mode.contains(TermMode::MOUSE_MOTION)
                || mode.contains(TermMode::MOUSE_DRAG) && button != 35;
            let cell = self
                .session
                .as_ref()
                .map(|s| self.geometry.hit(event.position, s.size()))
                .map(|(row, col, _)| (row, col));
            if wanted && cell != self.last_report {
                self.last_report = cell;
                self.report_mouse(button, true, event.position, &event.modifiers);
            }
        }
        // In mouse-tracking programs a link needs Cmd, as plain clicks belong to them.
        let link = if mode.intersects(TermMode::MOUSE_MODE) && !event.modifiers.platform {
            None
        } else {
            self.link_at(event.position)
        };
        let key = |l: &Option<Link>| l.as_ref().map(|l| (l.start, l.end));
        if key(&link) != key(&self.link) {
            self.link = link;
            cx.notify();
        }
    }

    fn link_at(&self, position: Point<Pixels>) -> Option<Link> {
        let (at, _) = self.grid_point(position)?;
        let term = self.session.as_ref()?.term.lock();
        let grid = term.grid();

        // Explicit OSC 8 hyperlink: extend over the neighbouring cells that share it.
        if let Some(target) = grid[at].hyperlink() {
            let shares =
                |col: usize| grid[at.line][Column(col)].hyperlink().as_ref() == Some(&target);
            let start = (0..at.column.0).rev().take_while(|c| shares(*c)).last();
            let end = (at.column.0 + 1..grid.columns())
                .take_while(|c| shares(*c))
                .last();
            let is_http =
                target.uri().starts_with("http://") || target.uri().starts_with("https://");
            return is_http.then(|| Link {
                start: GridPoint::new(at.line, Column(start.unwrap_or(at.column.0))),
                end: GridPoint::new(at.line, Column(end.unwrap_or(at.column.0))),
                uri: target.uri().to_string(),
            });
        }

        let (start, end) = (term.line_search_left(at), term.line_search_right(at));
        let cols = grid.columns();
        let mut chars = Vec::new();
        for line in start.line.0..=end.line.0 {
            chars.extend((0..cols).map(|col| grid[Line(line)][Column(col)].c));
        }
        let index = (at.line.0 - start.line.0) as usize * cols + at.column.0;
        let range = links::find_urls(&chars)
            .into_iter()
            .find(|range| range.contains(&index))?;
        let locate =
            |i: usize| GridPoint::new(Line(start.line.0 + (i / cols) as i32), Column(i % cols));
        Some(Link {
            start: locate(range.start),
            end: locate(range.end - 1),
            uri: chars[range].iter().collect(),
        })
    }

    fn on_scroll(&mut self, event: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        if event.modifiers.control {
            return;
        }
        let rows = self.session.as_ref().map_or(0, |s| s.size().rows);
        let tracking = self.tracks_mouse(&event.modifiers);
        let mode = self.mode();
        let row_height = f32::from(self.geometry.cell.height);
        let fast = event.modifiers.alt;
        let steps = self
            .wheel
            .steps(event.delta, row_height, rows, tracking, fast);
        if steps == 0 {
            return;
        }
        if tracking {
            let button = if steps > 0 { 64 } else { 65 };
            for _ in 0..steps.abs() {
                self.report_mouse(button, true, event.position, &event.modifiers);
            }
        } else if mode.contains(TermMode::ALT_SCREEN) {
            let prefix = if mode.contains(TermMode::APP_CURSOR) {
                "\x1bO"
            } else {
                "\x1b["
            };
            let arrow = if steps > 0 { "A" } else { "B" };
            if let Some(session) = &self.session {
                session.write(format!("{prefix}{arrow}").repeat(steps.unsigned_abs() as usize));
            }
        } else {
            self.scroll_lines(steps, cx);
        }
    }

    fn on_drop(&mut self, paths: &ExternalPaths, _: &mut Window, cx: &mut Context<Self>) {
        let mut text = String::new();
        for path in paths.paths() {
            text.push_str(&shell_escape(&path.to_string_lossy()));
            text.push(' ');
        }
        self.paste(&text, cx);
    }
}

fn shell_escape(path: &str) -> String {
    if cfg!(windows) {
        let plain = !path.contains([' ', '&', '(', ')', '^', ';', ',', '=']);
        return if plain {
            path.into()
        } else {
            format!("\"{path}\"")
        };
    }
    let safe = |c: char| c.is_alphanumeric() || "/._-+@%:,=".contains(c);
    path.chars()
        .flat_map(|c| (!safe(c)).then_some('\\').into_iter().chain([c]))
        .collect()
}

impl Render for TerminalView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let buttons = [MouseButton::Left, MouseButton::Middle, MouseButton::Right];
        let mut root = div()
            .flex_1()
            .min_h_0()
            .pt_2()
            .pr(px(10.))
            .pb(px(6.))
            .pl_3()
            .track_focus(&self.focus)
            .cursor(if self.link.is_some() {
                CursorStyle::PointingHand
            } else {
                CursorStyle::IBeam
            })
            .on_key_down(cx.listener(Self::on_key_down))
            .on_action(cx.listener(Self::copy))
            .on_action(cx.listener(Self::paste_clipboard))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::clear))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_scroll(cx.listener(Self::on_scroll))
            .on_drop(cx.listener(Self::on_drop));
        for button in buttons {
            root = root
                .on_mouse_down(button, cx.listener(Self::on_mouse_down))
                .on_mouse_up(button, cx.listener(Self::on_mouse_up))
                .on_mouse_up_out(button, cx.listener(Self::on_mouse_up));
        }
        let root = match &self.error {
            Some(error) => root.text_color(gpui::rgb(theme::RED)).child(error.clone()),
            None => root.child(TerminalElement {
                view: cx.entity(),
                family: self.family.clone(),
                font_size: self.font_size,
            }),
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(gpui::rgb(theme::term().background))
            .child(root)
            .children(self.exit.map(|code| self.exit_bar(code, cx)))
    }
}

/// Bridges the OS input method (typed text, dead keys, CJK, dictation) to the PTY.
pub struct TerminalInput {
    pub view: Entity<TerminalView>,
    pub cursor: Bounds<Pixels>,
}

impl InputHandler for TerminalInput {
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut App,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: 0..0,
            reversed: false,
        })
    }

    fn marked_text_range(&mut self, _: &mut Window, cx: &mut App) -> Option<Range<usize>> {
        let marked = self.view.read(cx).marked.as_ref()?;
        Some(0..marked.encode_utf16().count())
    }

    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<String> {
        None
    }

    fn replace_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.marked = None;
            if text.is_empty() {
                cx.notify();
            } else {
                view.track(cx, |agent| agent.on_key(false, false));
                view.send(text.as_bytes().to_vec(), cx);
            }
        });
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        _: Option<Range<usize>>,
        _: &mut Window,
        cx: &mut App,
    ) {
        self.view.update(cx, |view, cx| {
            view.marked = (!text.is_empty()).then(|| text.to_string());
            cx.notify();
        });
    }

    fn unmark_text(&mut self, _: &mut Window, cx: &mut App) {
        self.view.update(cx, |view, cx| {
            view.marked = None;
            cx.notify();
        });
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(
            self.cursor.origin,
            size(px(1.), self.cursor.size.height),
        ))
    }

    fn character_index_for_point(
        &mut self,
        _: Point<Pixels>,
        _: &mut Window,
        _: &mut App,
    ) -> Option<usize> {
        None
    }

    /// Key repeat instead of the macOS accent popup, as terminals expect.
    fn apple_press_and_hold_enabled(&mut self) -> bool {
        false
    }
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[test]
    fn a_topic_has_no_spinner() {
        let of = |title| topic(title).map(|topic| topic.to_string());
        assert_eq!(of("\u{2733} Fix the tabs"), Some("Fix the tabs".into()));
        assert_eq!(of("\u{280b} Fix the tabs "), Some("Fix the tabs".into()));
        assert_eq!(of("* ~/code"), Some("~/code".into()));
        assert_eq!(of("\u{e7}a vai"), Some("\u{e7}a vai".into()));
        assert_eq!(of("\u{2733} "), None);
    }

    #[test]
    fn escapes_dropped_paths() {
        assert_eq!(shell_escape("/a b/c'd(é).png"), "/a\\ b/c\\'d\\(é\\).png");
    }
}
