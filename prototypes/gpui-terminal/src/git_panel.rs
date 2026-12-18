//! Source control: pending changes, commit history and a virtualized diff.

use crate::{
    diff::{self, Kind, Line},
    git::{self, GitCommitSummary, GitFileChange},
    icons::icon,
    theme,
};
use gpui::{
    div, prelude::*, px, rgb, uniform_list, AnyElement, Context, Div, EventEmitter, FocusHandle,
    KeyDownEvent, ListHorizontalSizingBehavior, ScrollStrategy, SharedString, Stateful, Task,
    UniformListScrollHandle, Window,
};
use std::{
    future::Future,
    time::{SystemTime, UNIX_EPOCH},
};

const DIFF_ROW: f32 = 20.;
/// Context kept above the first change when the whole file is shown.
const HEADROOM: usize = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Changes,
    History,
}

/// Which list the arrow keys move in the history tab.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Pending,
    Commits,
    CommitFiles,
}

pub struct ClosePanel;

#[derive(Default)]
struct Files {
    items: Vec<GitFileChange>,
    selected: usize,
    scroll: UniformListScrollHandle,
}

impl Files {
    /// Replaces the list, staying on the same file when it is still there.
    fn set(&mut self, items: Vec<GitFileChange>) {
        let path = self.items.get(self.selected).map(|file| &file.path);
        self.selected = items
            .iter()
            .position(|file| Some(&file.path) == path)
            .unwrap_or(0);
        self.items = items;
    }
}

#[derive(Default)]
struct Diff {
    path: String,
    lines: Vec<Line>,
    widest: usize,
    first_change: usize,
    binary: bool,
    truncated: bool,
    additions: u32,
    deletions: u32,
}

pub struct GitPanel {
    repo: String,
    mono: SharedString,
    pub focus: FocusHandle,
    pub tab: Tab,
    list: List,
    pending: Files,
    loaded: bool,
    commits: Vec<GitCommitSummary>,
    has_more: bool,
    commit: usize,
    commits_scroll: UniformListScrollHandle,
    body: SharedString,
    commit_files: Files,
    diff: Diff,
    diff_scroll: UniformListScrollHandle,
    full_file: bool,
    error: Option<SharedString>,
    // Replacing a task cancels the previous one, so late results never land.
    list_task: Option<Task<()>>,
    detail_task: Option<Task<()>>,
    diff_task: Option<Task<()>>,
}

impl EventEmitter<ClosePanel> for GitPanel {}

impl GitPanel {
    pub fn new(repo: String, mono: SharedString, cx: &mut Context<Self>) -> Self {
        let mut this = Self {
            repo,
            mono,
            focus: cx.focus_handle(),
            tab: Tab::Changes,
            list: List::Pending,
            pending: Files::default(),
            loaded: false,
            commits: Vec::new(),
            has_more: false,
            commit: 0,
            commits_scroll: UniformListScrollHandle::new(),
            body: SharedString::default(),
            commit_files: Files::default(),
            diff: Diff::default(),
            diff_scroll: UniformListScrollHandle::new(),
            full_file: false,
            error: None,
            list_task: None,
            detail_task: None,
            diff_task: None,
        };
        this.refresh(cx);
        this
    }

    pub fn changed_paths(&self) -> Vec<&str> {
        self.pending.items.iter().map(|f| f.path.as_str()).collect()
    }

    pub fn subjects(&self) -> Vec<&str> {
        self.commits.iter().map(|c| c.subject.as_str()).collect()
    }

    /// Path and rows of the diff on screen.
    pub fn shown_diff(&self) -> (&str, &[Line]) {
        (&self.diff.path, &self.diff.lines)
    }

    fn fetch<T: 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + 'static,
        apply: impl FnOnce(&mut Self, T, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        Some(cx.spawn(async move |this, cx| {
            let result = work.await;
            let _ = this.update(cx, |this, cx| {
                match result {
                    Ok(value) => {
                        this.error = None;
                        apply(this, value, cx);
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                cx.notify();
            });
        }))
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        self.list_task = match self.tab {
            Tab::Changes => self.fetch(
                git::git_pending_changes(repo),
                |this, files, cx| {
                    this.loaded = true;
                    this.pending.set(files);
                    this.load_diff(cx);
                },
                cx,
            ),
            Tab::History => self.fetch(
                git::git_commit_history(repo, None, None),
                |this, page, cx| {
                    let hash = this.commits.get(this.commit).map(|c| c.hash.clone());
                    this.commit = page
                        .commits
                        .iter()
                        .position(|c| Some(&c.hash) == hash.as_ref())
                        .unwrap_or(0);
                    this.commits = page.commits;
                    this.has_more = page.has_more;
                    this.load_commit(cx);
                },
                cx,
            ),
        };
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        let skip = self.commits.len() as u32;
        self.list_task = self.fetch(
            git::git_commit_history(self.repo.clone(), None, Some(skip)),
            |this, page, _| {
                this.commits.extend(page.commits);
                this.has_more = page.has_more;
            },
            cx,
        );
    }

    fn load_commit(&mut self, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.get(self.commit) else {
            self.commit_files.set(Vec::new());
            return self.load_diff(cx);
        };
        self.detail_task = self.fetch(
            git::git_commit_files(self.repo.clone(), commit.hash.clone()),
            |this, detail, cx| {
                this.body = detail.body.trim().to_string().into();
                this.commit_files.set(detail.files);
                this.load_diff(cx);
            },
            cx,
        );
    }

    fn load_diff(&mut self, cx: &mut Context<Self>) {
        let files = match self.tab {
            Tab::Changes => &self.pending,
            Tab::History => &self.commit_files,
        };
        let Some(file) = files.items.get(files.selected).cloned() else {
            self.diff = Diff::default();
            self.diff_task = None;
            return cx.notify();
        };
        let repo = self.repo.clone();
        let hash = (self.tab == Tab::History).then(|| self.commits[self.commit].hash.clone());
        let full = self.full_file;
        let background = cx.background_executor().clone();
        let path = file.path.clone();
        let work = async move {
            let result = match hash {
                Some(hash) => {
                    git::git_commit_diff(repo, hash, file.path, file.old_path, Some(full)).await?
                }
                None => {
                    git::git_working_diff(repo, file.path, file.status, file.old_path, Some(full))
                        .await?
                }
            };
            let parse = move || {
                let lines = diff::parse(&result.diff, full);
                let widest = (0..lines.len()).max_by_key(|&ix| lines[ix].text.len());
                let change = |line: &Line| matches!(line.kind, Kind::Add | Kind::Del);
                Diff {
                    path,
                    widest: widest.unwrap_or(0),
                    first_change: lines.iter().position(change).unwrap_or(0),
                    lines,
                    binary: result.is_binary,
                    truncated: result.truncated,
                    additions: result.additions,
                    deletions: result.deletions,
                }
            };
            Ok(background.spawn(async move { parse() }).await)
        };
        self.diff_task = self.fetch(
            work,
            move |this, diff, _| {
                // A refresh of the same file keeps the reader's place.
                if this.diff.path != diff.path || this.diff.lines.len() != diff.lines.len() {
                    let top = if full {
                        diff.first_change.saturating_sub(HEADROOM)
                    } else {
                        0
                    };
                    this.diff_scroll.scroll_to_item(top, ScrollStrategy::Top);
                }
                this.diff = diff;
            },
            cx,
        );
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.list = match tab {
            Tab::Changes => List::Pending,
            Tab::History => List::Commits,
        };
        self.diff = Diff::default();
        self.refresh(cx);
        cx.notify();
    }

    fn select(&mut self, list: List, index: usize, cx: &mut Context<Self>) {
        self.list = list;
        let (selected, scroll, count) = match list {
            List::Pending => (
                &mut self.pending.selected,
                &self.pending.scroll,
                self.pending.items.len(),
            ),
            List::Commits => (&mut self.commit, &self.commits_scroll, self.commits.len()),
            List::CommitFiles => (
                &mut self.commit_files.selected,
                &self.commit_files.scroll,
                self.commit_files.items.len(),
            ),
        };
        if index < count && *selected != index {
            *selected = index;
            scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            match list {
                List::Commits => self.load_commit(cx),
                _ => self.load_diff(cx),
            }
        }
        cx.notify();
    }

    fn step(&mut self, delta: isize, cx: &mut Context<Self>) {
        let selected = match self.list {
            List::Pending => self.pending.selected,
            List::Commits => self.commit,
            List::CommitFiles => self.commit_files.selected,
        };
        if let Some(index) = selected.checked_add_signed(delta) {
            self.select(self.list, index, cx);
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        match (key.key.as_str(), self.list) {
            ("escape", _) => cx.emit(ClosePanel),
            ("up", _) => self.step(-1, cx),
            ("down", _) => self.step(1, cx),
            ("right", List::Pending) => self.show_tab(Tab::History, cx),
            ("left", List::Commits) => self.show_tab(Tab::Changes, cx),
            ("right", List::Commits) if !self.commit_files.items.is_empty() => {
                self.list = List::CommitFiles;
                cx.notify();
            }
            ("left", List::CommitFiles) => {
                self.list = List::Commits;
                cx.notify();
            }
            _ => return,
        }
        cx.stop_propagation();
    }

    fn file_list(&self, list: List, cx: &mut Context<Self>) -> AnyElement {
        let files = match list {
            List::Pending => &self.pending,
            _ => &self.commit_files,
        };
        let id = match list {
            List::Pending => "pending",
            _ => "commit-files",
        };
        let rows = cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
            range
                .map(|ix| this.file_row(list, ix, cx))
                .collect::<Vec<_>>()
        });
        uniform_list(id, files.items.len(), rows)
            .track_scroll(&files.scroll)
            .flex_1()
            .py_1()
            .into_any_element()
    }

    fn file_row(&self, list: List, ix: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let files = match list {
            List::Pending => &self.pending,
            _ => &self.commit_files,
        };
        let file = &files.items[ix];
        let active = files.selected == ix && self.list == list;
        let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let (symbol, color) = match file.status.as_str() {
            "added" => ("A", theme::EMERALD),
            "untracked" => ("U", theme::EMERALD),
            "deleted" => ("D", theme::RED),
            "renamed" => ("R", theme::SKY),
            "copied" => ("C", theme::SKY),
            "conflicted" => ("!", theme::ORANGE),
            _ => ("M", theme::AMBER),
        };
        row(ix, files.selected == ix, active)
            .h(px(24.))
            .flex()
            .items_center()
            .gap_2()
            .px(px(10.))
            .text_size(px(12.))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(6.))
                    .child(div().flex_none().child(name.to_string()))
                    .child(
                        div()
                            .truncate()
                            .text_size(px(11.))
                            .when(!active, |dir| dir.text_color(ui.fg_muted))
                            .child(dir.to_string()),
                    ),
            )
            .when(file.staged, |row| {
                row.child(
                    div()
                        .px_1()
                        .rounded(px(2.))
                        .bg(theme::tint(theme::EMERALD, 0x26))
                        .text_color(rgb(theme::EMERALD))
                        .text_size(px(9.))
                        .child("S"),
                )
            })
            .child(
                div()
                    .flex_none()
                    .w(px(14.))
                    .font_family(self.mono.clone())
                    .text_size(px(11.))
                    .text_color(rgb(color))
                    .child(symbol),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(list, ix, cx)))
    }

    fn commit_row(&self, ix: usize, now: i64, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let Some(commit) = self.commits.get(ix) else {
            return row(ix, false, false)
                .h(px(44.))
                .flex()
                .items_center()
                .justify_center()
                .text_size(px(11.))
                .child("Load more commits")
                .on_click(cx.listener(|this, _, _, cx| this.load_more(cx)));
        };
        let active = self.commit == ix && self.list == List::Commits;
        let when = diff::relative_time(commit.timestamp, now);
        row(ix, self.commit == ix, active)
            .h(px(44.))
            .flex()
            .flex_col()
            .justify_center()
            .px(px(10.))
            .border_b_1()
            .border_color(ui.line_subtle)
            .child(
                div()
                    .truncate()
                    .text_size(px(12.))
                    .child(commit.subject.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(10.5))
                    .when(!active, |meta| meta.text_color(ui.fg_muted))
                    .child(format!("{} • {when}", commit.author)),
            )
            .on_click(cx.listener(move |this, _, _, cx| this.select(List::Commits, ix, cx)))
    }

    fn diff_row(&self, ix: usize) -> Div {
        let ui = theme::ui();
        let line = &self.diff.lines[ix];
        let base = div()
            .flex()
            .w_full()
            .h(px(DIFF_ROW))
            .items_center()
            .whitespace_nowrap();
        let (background, gutter, accent, sign) = match line.kind {
            Kind::Hunk | Kind::Meta => {
                return base
                    .pl(px(84.))
                    .when(line.kind == Kind::Hunk, |row| row.bg(ui.diff_hunk_bg))
                    .text_color(ui.diff_hunk_text)
                    .child(line.text.clone())
            }
            Kind::Add => (
                Some(ui.diff_add_bg),
                Some(ui.diff_add_gutter),
                ui.diff_add_text,
                "+",
            ),
            Kind::Del => (
                Some(ui.diff_del_bg),
                Some(ui.diff_del_gutter),
                ui.diff_del_text,
                "−",
            ),
            Kind::Context => (None, None, ui.fg_muted, " "),
        };
        let number = |n: Option<u32>| {
            div()
                .w(px(36.))
                .h_full()
                .flex()
                .items_center()
                .justify_end()
                .pr_1()
                .children(n.map(|n| n.to_string()))
        };
        base.when_some(background, |row, color| row.bg(color))
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h_full()
                    .text_size(px(10.5))
                    .text_color(accent)
                    .when_some(gutter, |cell, color| cell.bg(color))
                    .child(number(line.old))
                    .child(number(line.new)),
            )
            .child(
                div()
                    .w(px(20.))
                    .flex_none()
                    .text_center()
                    .text_color(accent)
                    .child(sign),
            )
            .child(div().pr_2().text_color(ui.fg).child(line.text.clone()))
    }

    fn render_diff(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let column = div().flex().flex_col().flex_1().min_w_0().bg(ui.app);
        if let Some(error) = &self.error {
            return column.child(div().p_3().text_color(ui.danger_text).child(error.clone()));
        }
        let diff = &self.diff;
        if diff.path.is_empty() {
            return column.child(message("Select a file to see its diff."));
        }
        let full = self.full_file;
        let note = if diff.binary {
            Some("Binary file: no preview.")
        } else if diff.lines.is_empty() {
            Some("No text changes.")
        } else {
            None
        };
        let rows = cx.processor(|this, range: std::ops::Range<usize>, _, _| {
            range.map(|ix| this.diff_row(ix)).collect::<Vec<_>>()
        });
        column
            .child(
                section()
                    .h(px(30.))
                    .gap_2()
                    .child(icon("file-code-2", 14., ui.fg_muted))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(ui.fg)
                            .child(diff.path.clone()),
                    )
                    .when(diff.truncated, |bar| {
                        bar.child(
                            div()
                                .text_color(rgb(theme::AMBER))
                                .child("Truncated: file too large"),
                        )
                    })
                    .child(
                        div()
                            .text_color(ui.diff_add_text)
                            .child(format!("+{}", diff.additions)),
                    )
                    .child(
                        div()
                            .text_color(ui.diff_del_text)
                            .child(format!("−{}", diff.deletions)),
                    )
                    .child(
                        button("full-file")
                            .when(full, |button| button.bg(ui.accent_soft))
                            .child(icon(
                                if full {
                                    "fold-vertical"
                                } else {
                                    "unfold-vertical"
                                },
                                14.,
                                if full { ui.accent_text } else { ui.fg_muted },
                            ))
                            .child(if full { "Changes only" } else { "Full file" })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.full_file = !this.full_file;
                                this.load_diff(cx);
                            })),
                    ),
            )
            .child(match note {
                Some(note) => message(note).into_any_element(),
                None => uniform_list("diff", diff.lines.len(), rows)
                    .track_scroll(&self.diff_scroll)
                    .with_width_from_item(Some(diff.widest))
                    .with_horizontal_sizing_behavior(ListHorizontalSizingBehavior::Unconstrained)
                    .flex_1()
                    .font_family(self.mono.clone())
                    .text_size(px(11.5))
                    .into_any_element(),
            })
    }
}

/// One selectable list row; `active` means the arrow keys are moving this list.
fn row(ix: usize, selected: bool, active: bool) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(ix)
        .w_full()
        .cursor_pointer()
        .text_color(ui.fg_secondary)
        .map(|row| match (selected, active) {
            (true, true) => row.bg(ui.list_active).text_color(ui.list_active_fg),
            (true, false) => row.bg(ui.surface_hover).text_color(ui.fg),
            _ => row.hover(|style| style.bg(ui.surface_hover).text_color(ui.fg)),
        })
}

fn section() -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .flex_none()
        .h(px(26.))
        .items_center()
        .px(px(10.))
        .border_b_1()
        .border_color(ui.line_subtle)
        .text_size(px(11.))
        .text_color(ui.fg_muted)
}

fn message(text: &'static str) -> Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .p_4()
        .text_color(theme::ui().fg_muted)
        .child(text)
}

fn button(id: &'static str) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .h(px(22.))
        .px(px(6.))
        .rounded(px(3.))
        .cursor_pointer()
        .text_color(ui.fg_secondary)
        .hover(|style| style.bg(ui.surface_hover))
}

fn count_files(n: usize) -> String {
    format!("{n} file{}", if n == 1 { "" } else { "s" })
}

impl Render for GitPanel {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let tab = |id: &'static str, tab: Tab, cx: &mut Context<Self>| {
            let active = self.tab == tab;
            div()
                .id(id)
                .flex()
                .h_full()
                .items_center()
                .gap(px(6.))
                .cursor_pointer()
                .border_b_2()
                .border_color(if active { ui.accent } else { ui.header })
                .text_size(px(11.))
                .text_color(if active { ui.fg } else { ui.fg_muted })
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        };
        let column = || {
            div()
                .flex()
                .flex_col()
                .flex_none()
                .border_r_1()
                .border_color(ui.line_subtle)
                .bg(ui.sidebar)
        };
        let header = div()
            .flex()
            .flex_none()
            .h(px(35.))
            .items_center()
            .gap_3()
            .px_3()
            .bg(ui.header)
            .border_b_1()
            .border_color(ui.line_subtle)
            .child(
                tab("tab-changes", Tab::Changes, cx).child("CHANGES").child(
                    div()
                        .px(px(6.))
                        .rounded_full()
                        .bg(ui.badge)
                        .text_size(px(10.))
                        .child(self.pending.items.len().to_string()),
                ),
            )
            .child(
                tab("tab-history", Tab::History, cx)
                    .child(icon("history", 12., ui.fg_muted))
                    .child("HISTORY"),
            )
            .child(div().flex_1())
            .child(
                button("refresh")
                    .child(icon("refresh-cw", 14., ui.fg_muted))
                    .on_click(cx.listener(|this, _, _, cx| this.refresh(cx))),
            )
            .child(
                button("close-panel")
                    .child(icon("x", 14., ui.fg_muted))
                    .on_click(cx.listener(|_, _, _, cx| cx.emit(ClosePanel))),
            );

        let lists = match self.tab {
            Tab::Changes => column()
                .w(px(288.))
                .child(section().child(if self.loaded {
                    count_files(self.pending.items.len())
                } else {
                    "Loading...".into()
                }))
                .child(if self.loaded && self.pending.items.is_empty() {
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .items_center()
                        .justify_center()
                        .gap_2()
                        .text_color(ui.fg_muted)
                        .child(icon("circle-check", 24., rgb(theme::EMERALD)))
                        .child("Clean working tree")
                        .into_any_element()
                } else {
                    self.file_list(List::Pending, cx)
                }),
            Tab::History => {
                let rows = cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
                    let now = SystemTime::now().duration_since(UNIX_EPOCH);
                    let now = now.map_or(0, |now| now.as_secs() as i64);
                    range
                        .map(|ix| this.commit_row(ix, now, cx))
                        .collect::<Vec<_>>()
                });
                let count = self.commits.len() + usize::from(self.has_more);
                div()
                    .flex()
                    .flex_none()
                    .child(
                        column()
                            .w(px(256.))
                            .child(section().child(format!(
                                "COMMITS  {}{}",
                                self.commits.len(),
                                if self.has_more { "+" } else { "" }
                            )))
                            .child(
                                uniform_list("commits", count, rows)
                                    .track_scroll(&self.commits_scroll)
                                    .flex_1(),
                            ),
                    )
                    .child(
                        column()
                            .w(px(240.))
                            .children(self.commits.get(self.commit).map(|commit| {
                                div()
                                    .flex_none()
                                    .px(px(10.))
                                    .py_2()
                                    .border_b_1()
                                    .border_color(ui.line_subtle)
                                    .text_size(px(11.))
                                    .text_color(ui.fg_muted)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .truncate()
                                                    .text_color(ui.fg_secondary)
                                                    .child(commit.author.clone()),
                                            )
                                            .child(icon("git-commit-horizontal", 12., ui.fg_muted))
                                            .child(
                                                div()
                                                    .font_family(self.mono.clone())
                                                    .child(commit.short_hash.clone()),
                                            ),
                                    )
                                    .when(!self.body.is_empty(), |info| {
                                        info.child(
                                            div()
                                                .id("body")
                                                .mt(px(6.))
                                                .max_h(px(64.))
                                                .overflow_y_scroll()
                                                .child(self.body.clone()),
                                        )
                                    })
                                    .child(
                                        div()
                                            .mt(px(6.))
                                            .child(count_files(self.commit_files.items.len())),
                                    )
                            }))
                            .child(self.file_list(List::CommitFiles, cx)),
                    )
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .text_size(px(12.))
            .text_color(ui.fg_secondary)
            .child(header)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(lists)
                    .child(self.render_diff(cx)),
            )
    }
}
