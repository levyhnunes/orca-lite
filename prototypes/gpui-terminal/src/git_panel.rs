//! Source control: pending changes, commit history and a virtualized diff.

use crate::{
    diff::{self, Anchor, Kind, Line},
    git::{self, GitCommitDetail, GitCommitSummary, GitDiffResult, GitFileChange},
    icons::icon,
    theme,
    ui::{self, Tip},
    workspace::Workspace,
};
use gpui::{
    div, list, prelude::*, px, rgb, uniform_list, AnyElement, ClipboardItem, Context, Div,
    EventEmitter, FocusHandle, FontWeight, KeyDownEvent, ListAlignment, ListOffset, ListState,
    ScrollStrategy, SharedString, Stateful, Svg, Task, UniformListScrollHandle, WeakEntity, Window,
};
use jiff::tz::TimeZone;
use std::{
    cell::RefCell,
    collections::VecDeque,
    future::Future,
    ops::Range,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Below this width the history's two lists are stacked.
const STACKED: f32 = 660.;
/// Narrower windows leave the branch name out.
const BRANCH_LABEL: f32 = 1024.;
const COPIED: Duration = Duration::from_millis(1600);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    Changes,
    History,
}

/// The list the arrow keys move in.
#[derive(Clone, Copy, PartialEq, Eq)]
enum List {
    Pending,
    Commits,
    CommitFiles,
}

pub enum PanelEvent {
    Close,
    /// The button that reloads everything, the project's branches included.
    Refresh,
}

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
        let same = items.iter().position(|file| Some(&file.path) == path);
        self.selected = same.unwrap_or(0);
        self.items = items;
    }

    fn file(&self) -> Option<&GitFileChange> {
        self.items.get(self.selected)
    }
}

struct Diff {
    lines: Vec<Line>,
    /// The whole file instead of only the hunks.
    full: bool,
    binary: bool,
    truncated: bool,
    additions: u32,
    deletions: u32,
}

impl Diff {
    fn new(result: GitDiffResult, full: bool) -> Self {
        Self {
            lines: if result.is_binary {
                Vec::new()
            } else {
                diff::parse(&result.diff, full)
            },
            full,
            binary: result.is_binary,
            truncated: result.truncated,
            additions: result.additions,
            deletions: result.deletions,
        }
    }

    fn bytes(&self) -> usize {
        let text: usize = self.lines.iter().map(|line| line.text.len()).sum();
        text + self.lines.len() * size_of::<Line>()
    }
}

/// Commits never change, so what was read of them outlives the panel, within limits.
struct Cache<V> {
    /// Oldest first, with the size of each.
    entries: VecDeque<(String, usize, Rc<V>)>,
    bytes: usize,
}

impl<V> Cache<V> {
    const ENTRIES: usize = 40;
    const BYTES: usize = 4 << 20;

    const fn new() -> Self {
        Self {
            entries: VecDeque::new(),
            bytes: 0,
        }
    }

    fn get(&mut self, key: &str) -> Option<Rc<V>> {
        let at = self.entries.iter().position(|(k, ..)| k == key)?;
        let entry = self.entries.remove(at)?;
        self.entries.push_back(entry);
        self.entries.back().map(|(.., value)| Rc::clone(value))
    }

    fn put(&mut self, key: String, bytes: usize, value: Rc<V>) {
        if bytes > Self::BYTES {
            return;
        }
        while self.entries.len() >= Self::ENTRIES || self.bytes + bytes > Self::BYTES {
            let Some((_, size, _)) = self.entries.pop_front() else {
                break;
            };
            self.bytes -= size;
        }
        self.bytes += bytes;
        self.entries.push_back((key, bytes, value));
    }
}

thread_local! {
    static DETAILS: RefCell<Cache<GitCommitDetail>> = const { RefCell::new(Cache::new()) };
    static DIFFS: RefCell<Cache<Diff>> = const { RefCell::new(Cache::new()) };
}

pub struct GitPanel {
    workspace: WeakEntity<Workspace>,
    repo: String,
    mono: SharedString,
    zone: TimeZone,
    pub focus: FocusHandle,
    pub tab: Tab,
    list: List,
    pending: Files,
    pending_error: Option<SharedString>,
    commits: Vec<GitCommitSummary>,
    commits_loaded: bool,
    commits_error: Option<SharedString>,
    has_more: bool,
    commit: usize,
    commits_list: ListState,
    body: SharedString,
    commit_files: Files,
    detail_error: Option<SharedString>,
    /// Which file of which commit the diff column is about.
    identity: Option<String>,
    /// Its diff, once loaded; the previous version stays while another loads.
    diff: Option<Rc<Diff>>,
    diff_list: ListState,
    diff_error: Option<SharedString>,
    full_file: bool,
    /// Where to scroll when the other version of the same diff arrives.
    anchor: Option<Anchor>,
    copied: Option<(String, Task<()>)>,
    spinning: bool,
    // Each is there while it loads. Replacing one cancels it, so late results never land.
    pending_task: Option<Task<()>>,
    commits_task: Option<Task<()>>,
    more_task: Option<Task<()>>,
    detail_task: Option<Task<()>>,
    diff_task: Option<Task<()>>,
}

impl EventEmitter<PanelEvent> for GitPanel {}

impl GitPanel {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        repo: String,
        tab: Tab,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut this = Self {
            workspace,
            repo,
            mono,
            zone: TimeZone::system(),
            focus: cx.focus_handle(),
            tab,
            list: first_list(tab),
            pending: Files::default(),
            pending_error: None,
            commits: Vec::new(),
            commits_loaded: false,
            commits_error: None,
            has_more: false,
            commit: 0,
            commits_list: ListState::new(0, ListAlignment::Top, px(200.)),
            body: SharedString::default(),
            commit_files: Files::default(),
            detail_error: None,
            identity: None,
            diff: None,
            diff_list: ListState::new(0, ListAlignment::Top, px(200.)),
            diff_error: None,
            full_file: false,
            anchor: None,
            copied: None,
            spinning: false,
            pending_task: None,
            commits_task: None,
            more_task: None,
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
        match (self.file(), &self.diff) {
            (Some(file), Some(diff)) => (&file.path, &diff.lines),
            _ => ("", &[]),
        }
    }

    fn busy(&self) -> bool {
        let tasks = [
            &self.pending_task,
            &self.commits_task,
            &self.more_task,
            &self.detail_task,
            &self.diff_task,
        ];
        tasks.into_iter().any(Option::is_some)
    }

    /// Turns the spinners until nothing loads. Most reads end before its first step.
    fn spin(&mut self, cx: &mut Context<Self>) {
        if std::mem::replace(&mut self.spinning, true) {
            return;
        }
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(ui::SPIN_EVERY).await;
            let busy = this.update(cx, |this, cx| {
                this.spinning = this.busy();
                cx.notify();
                this.spinning
            });
            if !busy.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    fn fetch<T: 'static>(
        &mut self,
        work: impl Future<Output = Result<T, String>> + 'static,
        apply: impl FnOnce(&mut Self, Result<T, SharedString>, &mut Context<Self>) + 'static,
        cx: &mut Context<Self>,
    ) -> Option<Task<()>> {
        self.spin(cx);
        Some(cx.spawn(async move |this, cx| {
            let result = work.await.map_err(SharedString::from);
            let _ = this.update(cx, |this, cx| {
                apply(this, result, cx);
                cx.notify();
            });
        }))
    }

    pub fn refresh(&mut self, cx: &mut Context<Self>) {
        self.pending_task = self.fetch(
            git::git_pending_changes(self.repo.clone()),
            |this, files, cx| {
                this.pending_task = None;
                this.pending_error = files.as_ref().err().cloned();
                this.pending.set(files.unwrap_or_default());
                if this.tab == Tab::Changes {
                    this.load_diff(cx);
                }
            },
            cx,
        );
        self.commits_loaded = false;
        self.load_commits(cx);
    }

    /// Reads the history when it is first looked at, and after each refresh.
    fn load_commits(&mut self, cx: &mut Context<Self>) {
        if self.tab != Tab::History || self.commits_loaded {
            return;
        }
        self.more_task = None;
        self.commits_error = None;
        self.commits_task = self.fetch(
            git::git_commit_history(self.repo.clone(), None, None),
            |this, page, cx| {
                this.commits_task = None;
                let hash = this.commits.get(this.commit).map(|c| c.hash.clone());
                match page {
                    Ok(page) => {
                        let same = page
                            .commits
                            .iter()
                            .position(|c| Some(&c.hash) == hash.as_ref());
                        this.commit = same.unwrap_or(0);
                        this.commits = page.commits;
                        this.has_more = page.has_more;
                        this.commits_loaded = true;
                    }
                    Err(error) => {
                        this.commits = Vec::new();
                        this.has_more = false;
                        this.commits_error = Some(error);
                    }
                }
                this.commits_list.reset(this.commit_rows());
                this.commits_list.scroll_to_reveal_item(this.commit);
                this.load_commit(cx);
            },
            cx,
        );
    }

    /// The commits, and the button that loads more of them.
    fn commit_rows(&self) -> usize {
        self.commits.len() + usize::from(self.has_more)
    }

    fn load_more(&mut self, cx: &mut Context<Self>) {
        if self.more_task.is_some() || self.commits_task.is_some() {
            return;
        }
        let skip = self.commits.len() as u32;
        self.more_task = self.fetch(
            git::git_commit_history(self.repo.clone(), None, Some(skip)),
            |this, page, _| {
                this.more_task = None;
                match page {
                    Ok(page) => {
                        let from = this.commits.len()..this.commit_rows();
                        this.commits.extend(page.commits);
                        this.has_more = page.has_more;
                        let added = this.commit_rows() - from.start;
                        this.commits_list.splice(from, added);
                    }
                    Err(error) => this.commits_error = Some(error),
                }
            },
            cx,
        );
        cx.notify();
    }

    fn load_commit(&mut self, cx: &mut Context<Self>) {
        self.detail_task = None;
        self.detail_error = None;
        let Some(commit) = self.commits.get(self.commit) else {
            self.commit_files.set(Vec::new());
            return self.load_diff(cx);
        };
        let key = format!("{}:{}", self.repo, commit.hash);
        if let Some(detail) = DETAILS.with_borrow_mut(|cache| cache.get(&key)) {
            return self.show_commit(&detail, cx);
        }
        self.detail_task = self.fetch(
            git::git_commit_files(self.repo.clone(), commit.hash.clone()),
            move |this, detail, cx| {
                this.detail_task = None;
                match detail {
                    Ok(detail) => {
                        let detail = Rc::new(detail);
                        let text = |f: &GitFileChange| f.path.len() + size_of::<GitFileChange>();
                        let files: usize = detail.files.iter().map(text).sum();
                        let bytes = detail.body.len() + files;
                        DETAILS.with_borrow_mut(|cache| cache.put(key, bytes, Rc::clone(&detail)));
                        this.show_commit(&detail, cx);
                    }
                    Err(error) => {
                        this.detail_error = Some(error);
                        this.body = SharedString::default();
                        this.commit_files.set(Vec::new());
                        this.load_diff(cx);
                    }
                }
            },
            cx,
        );
        // The files on screen are another commit's.
        self.load_diff(cx);
    }

    fn show_commit(&mut self, detail: &GitCommitDetail, cx: &mut Context<Self>) {
        self.body = detail.body.trim().to_string().into();
        self.commit_files.set(detail.files.clone());
        self.load_diff(cx);
    }

    /// The file whose diff is shown.
    fn file(&self) -> Option<&GitFileChange> {
        match self.tab {
            Tab::Changes => self.pending.file(),
            Tab::History if self.detail_task.is_some() => None,
            Tab::History => self.commit_files.file(),
        }
    }

    fn load_diff(&mut self, cx: &mut Context<Self>) {
        let file = self.file().cloned();
        let hash = match self.tab {
            Tab::Changes => None,
            Tab::History => self.commits.get(self.commit).map(|c| c.hash.clone()),
        };
        let identity = file.as_ref().map(|file| {
            let commit = hash.as_deref().unwrap_or("changes");
            format!("{commit}:{}", file.path)
        });
        if self.identity != identity {
            self.identity = identity.clone();
            self.diff = None;
            self.full_file = false;
            self.anchor = None;
        }
        self.diff_task = None;
        self.diff_error = None;
        cx.notify();
        let (Some(file), Some(identity)) = (file, identity) else {
            return;
        };
        let (repo, full) = (self.repo.clone(), self.full_file);
        // Commits never change; the working tree does.
        let key = hash.is_some().then(|| format!("{repo}:{identity}:{full}"));
        let cached = key.as_ref();
        let cached = cached.and_then(|key| DIFFS.with_borrow_mut(|cache| cache.get(key)));
        if let Some(diff) = cached {
            return self.show_diff(diff);
        }
        let background = cx.background_executor().clone();
        let work = async move {
            let (path, old_path, full_file) = (file.path, file.old_path, Some(full));
            let result = match hash {
                Some(hash) => git::git_commit_diff(repo, hash, path, old_path, full_file).await?,
                None => git::git_working_diff(repo, path, file.status, old_path, full_file).await?,
            };
            let parsed = background.spawn(async move { Diff::new(result, full) });
            Ok(parsed.await)
        };
        self.diff_task = self.fetch(
            work,
            move |this, diff, _| {
                this.diff_task = None;
                match diff {
                    Ok(diff) => {
                        let diff = Rc::new(diff);
                        if let Some(key) = key {
                            let (bytes, diff) = (diff.bytes(), Rc::clone(&diff));
                            DIFFS.with_borrow_mut(|cache| cache.put(key, bytes, diff));
                        }
                        this.show_diff(diff);
                    }
                    Err(error) => {
                        this.diff = None;
                        this.diff_error = Some(error);
                    }
                }
            },
            cx,
        );
    }

    fn show_diff(&mut self, diff: Rc<Diff>) {
        let anchored = self.anchor.take().and_then(|a| a.resolve(&diff.lines));
        let reloaded = self.diff.as_ref().is_some_and(|old| old.full == diff.full);
        let top = match anchored {
            Some((row, below)) => {
                let above = ((below / diff::ROW).ceil() as usize).min(row);
                let hidden = (above as f32 * diff::ROW - below).max(0.);
                ListOffset {
                    item_ix: row - above,
                    offset_in_item: px(hidden),
                }
            }
            // A refresh of the same diff keeps the reader's place.
            None if reloaded => self.diff_list.logical_scroll_top(),
            None => ListOffset::default(),
        };
        self.diff_list.reset(diff.lines.len());
        self.diff_list.scroll_to(top);
        self.diff = Some(diff);
    }

    pub fn toggle_full_file(&mut self, cx: &mut Context<Self>) {
        if self.diff_task.is_some() {
            return;
        }
        self.full_file = !self.full_file;
        let top = self.diff_list.logical_scroll_top();
        self.anchor = self.diff.as_ref().and_then(|diff| {
            if self.full_file && top.item_ix < 2 {
                return Some(Anchor::FirstChange);
            }
            let rows = diff.lines.iter().enumerate().skip(top.item_ix).take(30);
            let mut code = rows.filter(|(_, l)| !matches!(l.kind, Kind::Hunk | Kind::Meta));
            let (ix, line) = code.next()?;
            let rows = (ix - top.item_ix) as f32;
            let below = rows * diff::ROW - f32::from(top.offset_in_item);
            Some(Anchor::Line {
                old: line.old,
                new: line.new,
                below: below.max(0.),
            })
        });
        self.load_diff(cx);
    }

    fn show_tab(&mut self, tab: Tab, cx: &mut Context<Self>) {
        if self.tab == tab {
            return;
        }
        self.tab = tab;
        self.list = first_list(tab);
        self.load_commits(cx);
        self.load_diff(cx);
    }

    fn select(&mut self, list: List, index: usize, cx: &mut Context<Self>) {
        self.list = list;
        cx.notify();
        if list == List::Commits {
            if index < self.commits.len() && self.commit != index {
                self.commit = index;
                self.commits_list.scroll_to_reveal_item(index);
                self.load_commit(cx);
            }
            return;
        }
        let files = match list {
            List::Pending => &mut self.pending,
            _ => &mut self.commit_files,
        };
        if index < files.items.len() && files.selected != index {
            files.selected = index;
            files.scroll.scroll_to_item(index, ScrollStrategy::Nearest);
            self.load_diff(cx);
        }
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
            ("escape", _) => cx.emit(PanelEvent::Close),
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

    fn copy_hash(&mut self, cx: &mut Context<Self>) {
        let Some(commit) = self.commits.get(self.commit) else {
            return;
        };
        cx.write_to_clipboard(ClipboardItem::new_string(commit.hash.clone()));
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(COPIED).await;
            let _ = this.update(cx, |this, cx| {
                this.copied = None;
                cx.notify();
            });
        });
        self.copied = Some((commit.hash.clone(), expire));
        cx.notify();
    }

    fn file_list(&self, list: List, cx: &mut Context<Self>) -> AnyElement {
        let (files, id) = match list {
            List::Pending => (&self.pending, "pending"),
            _ => (&self.commit_files, "commit-files"),
        };
        if files.items.is_empty() {
            return message("No changed files.").into_any_element();
        }
        let rows = cx.processor(move |this, range: Range<usize>, _, cx| {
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
        let (symbol, label, color) = match file.status.as_str() {
            "added" => ("A", "Added", theme::EMERALD),
            "untracked" => ("U", "Untracked", theme::EMERALD),
            "deleted" => ("D", "Deleted", theme::RED),
            "renamed" => ("R", "Renamed", theme::SKY),
            "copied" => ("C", "Copied", theme::SKY),
            "conflicted" => ("!", "Conflicted", theme::ORANGE),
            _ => ("M", "Modified", theme::AMBER),
        };
        let (stage, staged) = match (file.staged, file.unstaged) {
            (true, true) => (" (staged and modified)", "Partially staged"),
            (true, false) => (" (staged)", "Staged for commit"),
            _ => ("", ""),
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
                    .child(
                        div()
                            .max_w_full()
                            .flex_none()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(if active {
                                ui.list_active_fg.opacity(0.7)
                            } else {
                                ui.fg_muted
                            })
                            .child(dir.to_string()),
                    ),
            )
            .when(file.staged, |row| {
                row.child(
                    div()
                        .id("staged")
                        .flex_none()
                        .px_1()
                        .rounded(px(2.))
                        .bg(theme::tint(theme::EMERALD, 0x26))
                        .font_family(self.mono.clone())
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(rgb(theme::EMERALD))
                        .text_size(px(9.))
                        .child("S")
                        .tip(staged),
                )
            })
            .child(
                div()
                    .id("status")
                    .flex_none()
                    .w(px(14.))
                    .font_family(self.mono.clone())
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(11.))
                    .text_color(rgb(color))
                    .child(symbol)
                    .tip(format!("{label}{stage}")),
            )
            .tip(describe(file))
            .on_click(cx.listener(move |this, _, _, cx| this.select(list, ix, cx)))
    }

    fn commit_row(&self, ix: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let Some(commit) = self.commits.get(ix) else {
            let loading = self.more_task.is_some();
            let spinner = loading.then(|| ui::spinner(12., ui.fg_secondary));
            let more = "Load more commits";
            let button =
                ui::icon_text_button("load-more", spinner, more, ui::Kind::Plain, !loading);
            let button = button.text_size(px(11.)).text_color(ui.fg_secondary);
            return div()
                .flex()
                .flex_col()
                .p_2()
                .child(button.on_click(cx.listener(|this, _, _, cx| this.load_more(cx))))
                .into_any_element();
        };
        let active = self.commit == ix && self.list == List::Commits;
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs() as i64);
        let when = diff::relative_time(commit.timestamp, now, &self.zone);
        let date = diff::absolute_time(commit.timestamp, &self.zone);
        row(ix, self.commit == ix, active)
            .flex()
            .flex_col()
            .gap(px(2.))
            .px(px(10.))
            .py(px(6.))
            .border_b_1()
            .border_color(ui.line_subtle.opacity(0.6))
            .child(
                div()
                    .text_size(px(12.))
                    .line_height(px(16.5))
                    .font_weight(FontWeight::MEDIUM)
                    .line_clamp(2)
                    .child(commit.subject.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(10.5))
                    .text_color(if active {
                        ui.list_active_fg.opacity(0.75)
                    } else {
                        ui.fg_muted
                    })
                    .child(format!("{} • {when}", commit.author)),
            )
            .tip(format!("{}\n{} • {date}", commit.subject, commit.author))
            .on_click(cx.listener(move |this, _, _, cx| this.select(List::Commits, ix, cx)))
            .into_any_element()
    }

    fn diff_row(&self, ix: usize) -> AnyElement {
        let ui = theme::ui();
        let Some(line) = self.diff.as_ref().and_then(|diff| diff.lines.get(ix)) else {
            return div().into_any_element();
        };
        let edge = ui.line_subtle.opacity(0.6);
        let base = div().flex().w_full().min_h(px(diff::ROW));
        let text = div().flex_1().min_w_0().whitespace_normal();
        let (background, gutter, accent, sign) = match line.kind {
            Kind::Hunk | Kind::Meta => {
                let hunk = line.kind == Kind::Hunk;
                return base
                    .map(|row| {
                        if hunk {
                            row.bg(ui.diff_hunk_bg).text_color(ui.diff_hunk_text)
                        } else {
                            row.italic().text_color(ui.fg_muted)
                        }
                    })
                    .child(
                        div()
                            .flex()
                            .flex_none()
                            .w(px(72.))
                            .justify_center()
                            .border_r_1()
                            .border_color(edge)
                            .text_size(px(10.))
                            .opacity(0.7)
                            .when(hunk, |gutter| gutter.child("···")),
                    )
                    .child(text.px_3().child(line.text.clone()))
                    .into_any_element();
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
            Kind::Context => (None, None, ui.fg_muted.opacity(0.7), ""),
        };
        let number = |n: Option<u32>| {
            div()
                .flex()
                .flex_none()
                .w(px(36.))
                .justify_end()
                .px(px(6.))
                .text_size(px(10.5))
                .text_color(accent)
                .when_some(gutter, |cell, color| cell.bg(color))
                .children(n.map(|n| n.to_string()))
        };
        base.when_some(background, |row, color| row.bg(color))
            .child(number(line.old))
            .child(number(line.new).border_r_1().border_color(edge))
            .child(
                div()
                    .flex_none()
                    .w(px(20.))
                    .pl_2()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(accent)
                    .child(sign),
            )
            .child(text.pr_2().text_color(ui.fg).child(line.text.clone()))
            .into_any_element()
    }

    fn render_diff(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let column = div().flex().flex_col().flex_1().min_w_0().bg(ui.app);
        let Some(file) = self.file() else {
            return column.child(if self.detail_task.is_some() {
                loading("Loading diff...")
            } else {
                notice(
                    icon("file-code-2", 24., ui.fg_muted),
                    "Select a file to view its diff.",
                )
            });
        };
        let diff = self.diff.as_deref();
        let shown_full = diff.is_some_and(|diff| diff.full);
        let reloading = self.diff_task.is_some() && diff.is_some();
        let full = self.full_file;
        let whole = ["added", "untracked", "deleted"].contains(&file.status.as_str());
        let can_toggle = diff.is_some_and(|diff| {
            let expanded = full || shown_full || diff.truncated;
            !diff.binary && (expanded || !diff.lines.is_empty()) && (expanded || !whole)
        });
        let (dir, name) = match file.path.rfind('/') {
            Some(at) => file.path.split_at(at + 1),
            None => ("", file.path.as_str()),
        };
        let toggle = can_toggle.then(|| {
            let color = if full { ui.accent_text } else { ui.fg_muted };
            let mark = match (reloading, full) {
                (true, _) => ui::spinner(12., color),
                (_, true) => icon("fold-vertical", 12., color),
                _ => icon("unfold-vertical", 12., color),
            };
            let button = div()
                .id("full-file")
                .flex()
                .flex_none()
                .h(px(18.))
                .items_center()
                .gap_1()
                .px(px(6.))
                .rounded(px(3.))
                .border_1()
                .border_color(if full { ui.accent_ring } else { ui.line_subtle })
                .bg(if full { ui.accent_soft } else { ui.surface })
                .text_size(px(10.5))
                .font_weight(FontWeight::MEDIUM)
                .text_color(color)
                .when(!full, |button| {
                    button.hover(|style| style.bg(ui.surface_hover).text_color(ui.fg))
                });
            ui::enable(button, !reloading)
                .child(mark)
                .child("Full file")
                .tip(if full {
                    "Show changes only (compact hunks)"
                } else {
                    "Show full file diff"
                })
                .on_click(cx.listener(|this, _, _, cx| this.toggle_full_file(cx)))
        });
        let count = |n: u32, sign: &str, color| {
            (n > 0).then(|| div().text_color(color).child(format!("{sign}{n}")))
        };
        let counts = diff.filter(|diff| !diff.binary).map(|diff| {
            div()
                .flex()
                .gap(px(6.))
                .font_family(self.mono.clone())
                .font_weight(FontWeight::MEDIUM)
                .text_size(px(11.))
                .children(count(diff.additions, "+", ui.diff_add_text))
                .children(count(diff.deletions, "−", ui.diff_del_text))
        });
        let header = section()
            .px_3()
            .gap_2()
            .bg(ui.header)
            .child(
                div()
                    .id("diff-path")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .font_family(self.mono.clone())
                    .text_size(px(11.5))
                    .child(div().min_w_0().truncate().child(dir.to_string()))
                    .child(
                        div()
                            .flex_none()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui.fg)
                            .child(name.to_string()),
                    )
                    .children(file.old_path.as_ref().map(|old| {
                        div()
                            .ml_2()
                            .min_w_0()
                            .truncate()
                            .text_size(px(10.5))
                            .child(format!("← {old}"))
                    }))
                    .tip(describe(file)),
            )
            .children(toggle)
            .children(counts);
        let amber = rgb(theme::AMBER);
        let truncated = diff.filter(|diff| diff.truncated).map(|_| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .px_3()
                .py(px(6.))
                .border_b_1()
                .border_color(ui.line_subtle)
                .bg(theme::tint(theme::AMBER, 0x1a))
                .text_size(px(11.))
                .text_color(amber)
                .child(icon("triangle-alert", 14., amber))
                .child(div().flex_1().min_w_0().truncate().child(if shown_full {
                    "Large file — showing only the first lines."
                } else {
                    "Large diff — showing only the first hunks."
                }))
                .when(shown_full, |banner| {
                    banner.child(
                        div()
                            .id("changes-only")
                            .flex_none()
                            .px(px(6.))
                            .py(px(1.))
                            .rounded(px(3.))
                            .border_1()
                            .border_color(theme::tint(theme::AMBER, 0x66))
                            .font_weight(FontWeight::MEDIUM)
                            .text_size(px(10.5))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme::tint(theme::AMBER, 0x33)))
                            .child("Show changes only")
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.full_file {
                                    this.toggle_full_file(cx);
                                }
                            })),
                    )
                })
        });
        let content = match (diff, &self.diff_error) {
            (_, Some(error)) => notice(icon("file-warning", 20., ui.danger_text), error.clone())
                .text_color(ui.danger_text)
                .into_any_element(),
            (None, _) => loading("Loading diff...").into_any_element(),
            (Some(diff), _) if diff.binary => notice(
                icon("file-code-2", 24., ui.fg_muted),
                "Binary file — diff preview unavailable.",
            )
            .into_any_element(),
            (Some(diff), _) if diff.lines.is_empty() => {
                message("No content changes to display.").into_any_element()
            }
            _ => {
                let rows = cx.processor(|this, ix, _, _| this.diff_row(ix));
                div()
                    .flex_1()
                    .min_h_0()
                    .font_family(self.mono.clone())
                    .text_size(px(11.5))
                    .line_height(px(diff::ROW))
                    .child(list(self.diff_list.clone(), rows).size_full())
                    .into_any_element()
            }
        };
        column.child(header).children(truncated).child(content)
    }

    fn render_changes(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let loading = self.pending_task.is_some();
        let count = self.pending.items.len();
        let title = if loading {
            "LOADING...".into()
        } else {
            count_files(count).to_uppercase()
        };
        let files = if let Some(error) = &self.pending_error {
            failure(error).into_any_element()
        } else if count > 0 {
            self.file_list(List::Pending, cx)
        } else if loading {
            div().into_any_element()
        } else {
            notice(
                icon("circle-check", 24., theme::tint(theme::EMERALD, 0xb3)),
                div()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.fg_secondary)
                            .child("Clean working tree"),
                    )
                    .child(
                        div()
                            .text_size(px(11.))
                            .child("No pending changes on this branch."),
                    ),
            )
            .into_any_element()
        };
        column()
            .flex_none()
            .w(px(288.))
            .border_r_1()
            .child(heading().child(title))
            .child(files)
    }

    fn render_commits(&self, cx: &mut Context<Self>) -> Div {
        let count = self.commits.len();
        let commits = if self.commits_task.is_some() {
            loading("Loading...").into_any_element()
        } else if let Some(error) = &self.commits_error {
            failure(error).into_any_element()
        } else if count == 0 {
            message("No commits found on this branch.").into_any_element()
        } else {
            let rows = cx.processor(|this, ix, _, cx| this.commit_row(ix, cx));
            div()
                .flex_1()
                .min_h_0()
                .child(list(self.commits_list.clone(), rows).size_full())
                .into_any_element()
        };
        let more = if self.has_more { "+" } else { "" };
        let heading = heading()
            .justify_between()
            .child("COMMITS")
            .when(count > 0, |heading| {
                heading.child(
                    div()
                        .font_family(self.mono.clone())
                        .text_size(px(10.))
                        .child(format!("{count}{more}")),
                )
            });
        column().child(heading).child(commits)
    }

    fn render_commit(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let Some(commit) = self.commits.get(self.commit) else {
            return column().child(message("Select a commit."));
        };
        let reading = self.detail_task.is_some();
        let copied = matches!(&self.copied, Some((hash, _)) if *hash == commit.hash);
        let copy = div()
            .id("copy-hash")
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .bg(ui.badge)
            .cursor_pointer()
            .hover(|style| style.bg(ui.surface_hover).text_color(ui.fg))
            .font_family(self.mono.clone())
            .text_size(px(10.5))
            .text_color(ui.fg_secondary)
            .child(icon("git-commit-horizontal", 12., ui.fg_muted))
            .child(commit.short_hash.clone())
            .child(if copied {
                icon("check", 10., rgb(theme::EMERALD))
            } else {
                icon("copy", 10., ui.fg_muted)
            })
            .tip(format!("Copy full hash ({})", commit.hash))
            .on_click(cx.listener(|this, _, _, cx| this.copy_hash(cx)));
        let about = div()
            .flex()
            .flex_col()
            .flex_none()
            .gap(px(6.))
            .px(px(10.))
            .py_2()
            .border_b_1()
            .border_color(ui.line_subtle)
            .bg(ui.header.opacity(0.7))
            .text_size(px(11.))
            .text_color(ui.fg_muted)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(6.))
                    .child(
                        div()
                            .id("author")
                            .min_w_0()
                            .truncate()
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.fg_secondary)
                            .child(commit.author.clone())
                            .tip(commit.author.clone()),
                    )
                    .child(copy),
            )
            .when(!self.body.is_empty() && !reading, |about| {
                about.child(
                    div()
                        .id("body")
                        .max_h(px(64.))
                        .overflow_y_scroll()
                        .line_height(px(15.))
                        .child(self.body.clone()),
                )
            })
            .child(div().text_size(px(10.5)).child(if reading {
                "Loading files...".into()
            } else {
                count_files(self.commit_files.items.len())
            }));
        let files = if reading {
            loading("").into_any_element()
        } else if let Some(error) = &self.detail_error {
            failure(error).into_any_element()
        } else {
            self.file_list(List::CommitFiles, cx)
        };
        column().child(about).child(files)
    }
}

fn first_list(tab: Tab) -> List {
    match tab {
        Tab::Changes => List::Pending,
        Tab::History => List::Commits,
    }
}

fn describe(file: &GitFileChange) -> String {
    match &file.old_path {
        Some(old) => format!("{old} → {}", file.path),
        None => file.path.clone(),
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

fn column() -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .border_color(ui.line_subtle)
        .bg(ui.sidebar)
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

fn heading() -> Div {
    section()
        .text_size(px(10.5))
        .font_weight(FontWeight::SEMIBOLD)
}

fn message(content: impl IntoElement) -> Div {
    div()
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .p_4()
        .text_color(theme::ui().fg_muted)
        .child(content)
}

fn loading(text: &'static str) -> Div {
    message(ui::spinner(16., theme::ui().fg_muted)).child(text)
}

fn notice(mark: Svg, content: impl IntoElement) -> Div {
    message(mark)
        .flex_col()
        .p_6()
        .child(div().max_w(px(384.)).child(content))
}

fn failure(error: &SharedString) -> Div {
    div()
        .p_3()
        .text_color(theme::ui().danger_text)
        .child(error.clone())
}

fn count_files(n: usize) -> String {
    match n {
        1 => "1 changed file".into(),
        _ => format!("{n} changed files"),
    }
}

impl Render for GitPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let Some(workspace) = self.workspace.upgrade() else {
            return div();
        };
        let workspace = workspace.read(cx);
        let stacked = workspace.content_width < STACKED;
        let close_tip = workspace.tooltip("Close Source Control view", "toggleGitPanel");
        let wide = f32::from(window.viewport_size().width) >= BRANCH_LABEL;
        let branch = workspace.current_branch().filter(|_| wide);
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
                .font_weight(FontWeight::MEDIUM)
                .text_color(if active { ui.fg } else { ui.fg_muted })
                .hover(|style| style.text_color(ui.fg))
                .on_click(cx.listener(move |this, _, _, cx| this.show_tab(tab, cx)))
        };
        let count = self.pending.items.len();
        let lit = self.tab == Tab::Changes && count > 0;
        let refreshing = self.pending_task.is_some() || self.commits_task.is_some();
        let refresh = if refreshing {
            ui::spinner(14., ui.fg_muted)
        } else {
            ui::lit_icon("refresh-cw", 14., "refresh", false)
        };
        let header = div()
            .flex()
            .flex_none()
            .h(px(35.))
            .items_center()
            .gap_3()
            .pl_3()
            .pr_2()
            .bg(ui.header)
            .border_b_1()
            .border_color(ui.line_subtle)
            .child(
                tab("tab-changes", Tab::Changes, cx).child("CHANGES").child(
                    div()
                        .px(px(6.))
                        .rounded_full()
                        .font_family(self.mono.clone())
                        .text_size(px(10.))
                        .map(|badge| {
                            if lit {
                                badge.bg(ui.accent).text_color(ui.accent_fg)
                            } else {
                                badge.bg(ui.badge).text_color(ui.fg_muted)
                            }
                        })
                        .child(count.to_string()),
                ),
            )
            .child(
                tab("tab-history", Tab::History, cx)
                    .child(icon("history", 12., ui.fg_muted))
                    .child("HISTORY"),
            )
            .child(div().flex_1())
            .children(branch.map(|branch| {
                div()
                    .id("panel-branch")
                    .flex()
                    .max_w(px(140.))
                    .items_center()
                    .gap_1()
                    .font_family(self.mono.clone())
                    .text_size(px(11.))
                    .text_color(ui.fg_muted)
                    .child(icon("git-branch", 12., ui.fg_muted))
                    .child(div().min_w_0().truncate().child(branch.clone()))
                    .tip(branch)
            }))
            .child(
                div()
                    .flex()
                    .gap(px(2.))
                    .child(
                        div()
                            .id("refresh")
                            .group("refresh")
                            .flex()
                            .size(px(24.))
                            .items_center()
                            .justify_center()
                            .rounded(px(3.))
                            .cursor_pointer()
                            .hover(|style| style.bg(ui.surface_hover))
                            .child(refresh)
                            .tip("Refresh changes and history")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.refresh(cx);
                                cx.emit(PanelEvent::Refresh);
                            })),
                    )
                    .child(
                        ui::icon_button("close-panel", "x", 24., false)
                            .tip(close_tip)
                            .on_click(cx.listener(|this, _, _, cx| {
                                let _ = this
                                    .workspace
                                    .update(cx, |w, cx| w.hint("toggleGitPanel", cx));
                                cx.emit(PanelEvent::Close);
                            })),
                    ),
            );

        let lists = match self.tab {
            Tab::Changes => self.render_changes(cx),
            Tab::History => {
                let (commits, commit) = (self.render_commits(cx), self.render_commit(cx));
                if stacked {
                    column()
                        .flex_none()
                        .w(px(224.))
                        .border_r_1()
                        .child(commits.flex_1().border_b_1())
                        .child(commit.flex_1())
                } else {
                    div()
                        .flex()
                        .flex_none()
                        .child(commits.w(px(256.)).border_r_1())
                        .child(commit.w(px(256.)).border_r_1())
                }
            }
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.surface)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cache_forgets_the_oldest_first() {
        let mut cache = Cache::new();
        for n in 0..Cache::<usize>::ENTRIES {
            cache.put(n.to_string(), 1, Rc::new(n));
        }
        assert_eq!(cache.get("0").as_deref(), Some(&0), "now the most recent");
        cache.put("new".into(), 1, Rc::new(99));
        assert!(cache.get("0").is_some() && cache.get("1").is_none());
        cache.put("huge".into(), Cache::<usize>::BYTES + 1, Rc::new(0));
        assert!(cache.get("huge").is_none() && cache.get("new").is_some());
        cache.put("big".into(), Cache::<usize>::BYTES, Rc::new(7));
        assert_eq!(
            (cache.entries.len(), cache.bytes),
            (1, Cache::<usize>::BYTES)
        );
    }
}
