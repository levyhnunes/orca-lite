//! Source control: pending changes, commit history and a virtualized diff.

use crate::{
    comments::{self, Comment},
    diff::{self, Anchor, Kind, Line, Pair},
    git::{self, GitCommitDetail, GitCommitSummary, GitDiffResult, GitFileChange},
    icons::icon,
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Tip},
    workspace::Workspace,
};
use gpui::{
    div, list, prelude::*, px, rgb, uniform_list, AnyElement, App, ClipboardItem, Context, Div,
    Entity, EventEmitter, FocusHandle, FontWeight, KeyDownEvent, ListAlignment, ListOffset,
    ListState, MouseButton, MouseDownEvent, MouseMoveEvent, ScrollStrategy, SharedString, Stateful,
    Svg, Task, UniformListScrollHandle, WeakEntity, Window,
};
use jiff::tz::TimeZone;
use std::{
    cell::RefCell,
    collections::{HashMap, VecDeque},
    future::Future,
    ops::Range,
    rc::Rc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

/// Below this width the history's two lists are stacked.
const STACKED: f32 = 660.;
/// Narrower than this, diffs stay in one column.
const SPLIT_MIN: f32 = 900.;
/// The file list, and the bars above it and above the diff.
const LIST: f32 = 272.;
const BAR: f32 = 52.;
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
    /// Focus should go where `focus_now` says.
    Refocus,
}

/// Diff lines picked for a comment, as indexes into its lines, both ends included.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Pick {
    /// The first row clicked, which Shift-clicks extend from.
    anchor: (usize, usize),
    range: (usize, usize),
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
    /// The rows of the side-by-side view.
    pairs: Vec<Pair>,
    /// Removes and adds lines: one side alone reads better in one column.
    two_sided: bool,
    fingerprint: u64,
}

impl Diff {
    fn new(result: GitDiffResult, full: bool) -> Self {
        let lines = if result.is_binary {
            Vec::new()
        } else {
            diff::parse(&result.diff, full)
        };
        Self {
            pairs: diff::pairs(&lines),
            two_sided: [Kind::Add, Kind::Del]
                .iter()
                .all(|&kind| lines.iter().any(|line| line.kind == kind)),
            fingerprint: diff::fingerprint(&lines),
            lines,
            full,
            binary: result.is_binary,
            truncated: result.truncated,
            additions: result.additions,
            deletions: result.deletions,
        }
    }

    fn bytes(&self) -> usize {
        let text: usize = self.lines.iter().map(|line| line.text.len()).sum();
        text + self.lines.len() * size_of::<Line>() + self.pairs.len() * size_of::<Pair>()
    }

    fn rows(&self, split: bool) -> usize {
        if split {
            self.pairs.len()
        } else {
            self.lines.len()
        }
    }

    /// The first line on a row.
    fn line_of(&self, split: bool, row: usize) -> usize {
        match self.pairs.get(row) {
            Some(pair) if split => pair.left.or(pair.right).unwrap_or(row),
            _ => row,
        }
    }

    /// The row a line is on.
    fn row_of(&self, split: bool, line: usize) -> usize {
        let on = |pair: &Pair| pair.left == Some(line) || pair.right == Some(line);
        match split {
            true => self.pairs.iter().position(on).unwrap_or(0),
            false => line,
        }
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
    /// Whether the diff list holds side-by-side rows.
    split: bool,
    /// Where to scroll when the other version of the same diff arrives.
    anchor: Option<Anchor>,
    pick: Option<Pick>,
    /// The pointer is still down on a "+": the comment opens when it lets go.
    dragging: bool,
    /// What the user says about the picked lines.
    note: Entity<TextField>,
    note_focus: FocusHandle,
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
        let note = cx.new(|cx| TextField::new("Leave a comment for the agent", cx));
        let note_focus = note.read(cx).focus.clone();
        cx.subscribe(&note, |this, _, event: &FieldEvent, cx| {
            if matches!(event, FieldEvent::Submit) {
                this.add_comment(cx);
            }
        })
        .detach();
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
            split: false,
            anchor: None,
            pick: None,
            dragging: false,
            note,
            note_focus,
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

    /// The comment field while lines are picked, else the panel.
    pub fn focus_now(&self) -> FocusHandle {
        match self.pick {
            Some(_) => self.note_focus.clone(),
            None => self.focus.clone(),
        }
    }

    pub fn note(&self) -> &Entity<TextField> {
        &self.note
    }

    pub fn picked_lines(&self) -> Option<(usize, usize)> {
        self.pick.map(|pick| pick.range)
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
            cx.background_executor().timer(ui::until_spin()).await;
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
                let paths: Vec<_> = this.pending.items.iter().map(|f| f.path.clone()).collect();
                this.with_marks(cx, |marks| marks.retain(|path, _| paths.contains(path)));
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
            self.pick = None;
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
            move |this, diff, cx| {
                this.diff_task = None;
                match diff {
                    Ok(diff) => {
                        let diff = Rc::new(diff);
                        if let Some(key) = key {
                            let (bytes, diff) = (diff.bytes(), Rc::clone(&diff));
                            DIFFS.with_borrow_mut(|cache| cache.put(key, bytes, diff));
                        }
                        this.show_diff(diff);
                        this.check_mark(cx);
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
        let split = self.split;
        let anchored = self.anchor.take().and_then(|a| a.resolve(&diff.lines));
        let anchored = anchored.map(|(line, below)| (diff.row_of(split, line), below));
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
        self.diff_list.reset(diff.rows(split));
        self.diff_list.scroll_to(top);
        // Picked lines are indexes: they mean nothing in other lines.
        if self.diff.as_ref().is_none_or(|old| old.lines != diff.lines) {
            self.pick = None;
        }
        self.diff = Some(diff);
    }

    /// The lines on a row: one, or one per side.
    fn row_lines(&self, row: usize) -> Option<(usize, usize)> {
        let diff = self.diff.as_ref()?;
        match self.split {
            true => {
                let pair = diff.pairs.get(row)?;
                let mut ends = [pair.left, pair.right].into_iter().flatten();
                let first = ends.next()?;
                Some(ends.fold((first, first), |(lo, hi), at| (lo.min(at), hi.max(at))))
            }
            false => (row < diff.lines.len()).then_some((row, row)),
        }
    }

    /// Rows grow and shrink with the comment box and the comments under them.
    fn reshape(&mut self, cx: &mut Context<Self>) {
        self.diff_list.remeasure();
        cx.notify();
    }

    /// Picks the lines of a row, or with `extend` everything from the first row picked.
    pub fn pick(&mut self, row: usize, extend: bool, cx: &mut Context<Self>) {
        let Some((lo, hi)) = self.row_lines(row) else {
            return;
        };
        let next = match self.pick {
            Some(Pick { anchor, .. }) if extend => Pick {
                anchor,
                range: (anchor.0.min(lo), anchor.1.max(hi)),
            },
            _ => Pick {
                anchor: (lo, hi),
                range: (lo, hi),
            },
        };
        if self.pick != Some(next) {
            self.pick = Some(next);
            self.reshape(cx);
        }
    }

    /// A press on a "+" picks its row; dragging over others adds them.
    fn start_drag(&mut self, row: usize, event: &MouseDownEvent, cx: &mut Context<Self>) {
        self.pick(row, event.modifiers.shift, cx);
        self.dragging = self.pick.is_some();
        cx.stop_propagation();
        self.reshape(cx);
    }

    fn drag_over(
        &mut self,
        row: usize,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.dragging {
            return;
        }
        match event.pressed_button {
            Some(MouseButton::Left) => self.pick(row, true, cx),
            _ => self.end_drag(window, cx),
        }
    }

    fn end_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !std::mem::take(&mut self.dragging) {
            return;
        }
        window.focus(&self.note_focus, cx);
        self.reshape(cx);
    }

    fn cancel_pick(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.pick = None;
        self.dragging = false;
        self.note.update(cx, |note, cx| note.set_text("", cx));
        window.focus(&self.focus, cx);
        self.reshape(cx);
    }

    /// Where comments made here point to: the file, and the commit in the history.
    fn comment_place(&self) -> Option<(String, Option<String>)> {
        let file = self.file()?;
        let commit = match self.tab {
            Tab::Changes => None,
            Tab::History => Some(self.commits.get(self.commit)?.hash.clone()),
        };
        Some((file.path.clone(), commit))
    }

    /// Queues a comment on the picked lines.
    pub fn add_comment(&mut self, cx: &mut Context<Self>) {
        let (Some(pick), Some(diff)) = (self.pick, self.diff.as_ref()) else {
            return;
        };
        let Some((path, commit)) = self.comment_place() else {
            return;
        };
        let (lo, hi) = pick.range;
        let lines = &diff.lines[lo..=hi.min(diff.lines.len() - 1)];
        let note = self.note.read(cx).text().to_string();
        let comment = Comment::new(&path, commit.as_deref(), lines, &note);
        let repo = self.repo.clone();
        let _ = self.workspace.update(cx, |w, _| {
            w.comments.entry(repo).or_default().push(comment);
        });
        self.pick = None;
        self.note.update(cx, |note, cx| note.set_text("", cx));
        cx.emit(PanelEvent::Refocus);
        self.reshape(cx);
    }

    pub fn comments<'a>(&self, cx: &'a App) -> &'a [Comment] {
        let workspace = self.workspace.upgrade();
        let comments = workspace.map(|w| w.read(cx).comments.get(&self.repo));
        comments.flatten().map_or(&[], Vec::as_slice)
    }

    fn remove_comment(&mut self, ix: usize, cx: &mut Context<Self>) {
        let repo = self.repo.clone();
        let _ = self.workspace.update(cx, |w, _| {
            if let Some(comments) = w.comments.get_mut(&repo) {
                if ix < comments.len() {
                    comments.remove(ix);
                }
            }
        });
        self.reshape(cx);
    }

    /// Types every queued comment into the agent's tab and shows it.
    pub fn send_comments(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.pick.is_some() {
            self.add_comment(cx);
        }
        let repo = self.repo.clone();
        let _ = self.workspace.update(cx, |w, cx| {
            let Some(comments) = w.comments.get(&repo).filter(|c| !c.is_empty()) else {
                return;
            };
            let (text, count) = (comments::prompt(comments), comments.len());
            match w.send_to_agent(&text, window, cx) {
                Ok(into) => {
                    w.comments.remove(&repo);
                    let what = match count {
                        1 => "1 comment".to_string(),
                        n => format!("{n} comments"),
                    };
                    w.show_toast(format!("{what} typed {into}"), cx);
                }
                Err(why) => w.show_toast(why, cx),
            }
        });
    }

    /// Switches between one column and two, keeping the same line at the top.
    fn set_split(&mut self, split: bool) {
        if self.split == split {
            return;
        }
        let top = self.diff_list.logical_scroll_top();
        let was = std::mem::replace(&mut self.split, split);
        if let Some(diff) = &self.diff {
            let row = diff.row_of(split, diff.line_of(was, top.item_ix));
            self.diff_list.reset(diff.rows(split));
            self.diff_list.scroll_to(ListOffset {
                item_ix: row,
                offset_in_item: top.offset_in_item,
            });
        }
    }

    fn with_marks<R>(
        &self,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut HashMap<String, Option<u64>>) -> R,
    ) -> Option<R> {
        let repo = self.repo.clone();
        let update =
            |w: &mut Workspace, _: &mut Context<Workspace>| f(w.reviewed.entry(repo).or_default());
        self.workspace.update(cx, update).ok()
    }

    fn is_reviewed(&self, path: &str, cx: &App) -> bool {
        let workspace = self.workspace.upgrade();
        let marks = workspace
            .as_ref()
            .and_then(|w| w.read(cx).reviewed.get(&self.repo));
        marks.is_some_and(|marks| marks.contains_key(path))
    }

    /// The changes of the pending file on screen, once they are read.
    fn shown_print(&self, path: &str) -> Option<u64> {
        let shown = self.tab == Tab::Changes && self.diff_task.is_none();
        let file = self
            .pending
            .file()
            .filter(|file| shown && file.path == path);
        file.and(self.diff.as_ref()).map(|diff| diff.fingerprint)
    }

    /// A file that changed after it was reviewed needs another look.
    fn check_mark(&mut self, cx: &mut Context<Self>) {
        let Some(path) = self.pending.file().map(|f| f.path.clone()) else {
            return;
        };
        let Some(print) = self.shown_print(&path) else {
            return;
        };
        self.with_marks(cx, |marks| match marks.get(&path) {
            Some(None) => _ = marks.insert(path, Some(print)),
            Some(Some(old)) if *old != print => _ = marks.remove(&path),
            _ => {}
        });
    }

    pub fn toggle_reviewed(&mut self, ix: usize, cx: &mut Context<Self>) {
        let Some(path) = self.pending.items.get(ix).map(|f| f.path.clone()) else {
            return;
        };
        let print = self.shown_print(&path);
        let marked = self.with_marks(cx, |marks| match marks.remove(&path) {
            Some(_) => false,
            None => {
                marks.insert(path, print);
                true
            }
        });
        // Reviewing the file on screen moves on to the next one still to review.
        if marked == Some(true) && self.pending.selected == ix && self.tab == Tab::Changes {
            let count = self.pending.items.len();
            let next = (1..count)
                .map(|step| (ix + step) % count)
                .find(|&at| !self.is_reviewed(&self.pending.items[at].path, cx));
            if let Some(next) = next {
                self.select(List::Pending, next, cx);
            }
        }
        cx.notify();
    }

    pub fn reviewed_count(&self, cx: &App) -> usize {
        let files = self.pending.items.iter();
        files.filter(|f| self.is_reviewed(&f.path, cx)).count()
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
            let first = diff.line_of(self.split, top.item_ix);
            let rows = diff.lines.iter().enumerate().skip(first).take(30);
            let mut code = rows.filter(|(_, l)| !matches!(l.kind, Kind::Hunk | Kind::Meta));
            let (ix, line) = code.next()?;
            let rows = (diff.row_of(self.split, ix) - top.item_ix) as f32;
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

    /// ⌘↩ (Ctrl+Enter elsewhere) sends, even from the comment field.
    fn on_capture_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let key = &event.keystroke;
        let send = if cfg!(target_os = "macos") {
            key.modifiers.platform
        } else {
            key.modifiers.control
        };
        if key.key == "enter" && send && !key.modifiers.shift && !key.modifiers.alt {
            self.send_comments(window, cx);
            cx.stop_propagation();
        }
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if key.modifiers.modified() {
            return;
        }
        if self.pick.is_some() && key.key == "escape" {
            self.cancel_pick(window, cx);
            cx.stop_propagation();
            return;
        }
        // Keys typed into the comment are not commands.
        if self.note_focus.is_focused(window) {
            return;
        }
        match (key.key.as_str(), self.list) {
            ("escape", _) => cx.emit(PanelEvent::Close),
            ("r", List::Pending) => self.toggle_reviewed(self.pending.selected, cx),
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
            .px_2()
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
        let selected = files.selected == ix;
        let (dir, name) = file.path.rsplit_once('/').unwrap_or(("", &file.path));
        let label = match file.status.as_str() {
            "added" => "Added",
            "untracked" => "Untracked",
            "deleted" => "Deleted",
            "renamed" => "Renamed",
            "copied" => "Copied",
            "conflicted" => "Conflicted",
            _ => "Modified",
        };
        let stage = match (file.staged, file.unstaged) {
            (true, true) => ", partially staged",
            (true, false) => ", staged",
            _ => "",
        };
        let pending = list == List::Pending;
        let done = pending && self.is_reviewed(&file.path, cx);
        let gone = file.status == "deleted";
        let mark = pending.then(|| {
            div()
                .id("mark")
                .flex_none()
                .p(px(2.))
                .rounded_full()
                .child(review_mark(done))
                .tip(if done {
                    "Reviewed"
                } else {
                    "Mark as reviewed (R)"
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.toggle_reviewed(ix, cx);
                }))
        });
        div()
            .id(ix)
            .flex()
            .items_center()
            .gap(px(8.))
            .w_full()
            .h(px(32.))
            .px(px(8.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(if done || gone {
                ui.fg_muted
            } else {
                ui.fg_secondary
            })
            .map(|row| match selected {
                true => row.bg(ui.fg.opacity(0.12)).text_color(ui.fg),
                false => row.hover(|style| style.bg(ui.fg.opacity(0.06))),
            })
            .children(mark)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(8.))
                    .child(
                        div()
                            .max_w_full()
                            .flex_none()
                            .truncate()
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.))
                            .text_color(ui.fg_muted)
                            .child(dir.to_string()),
                    ),
            )
            .tip(format!("{}\n{label}{stage}", describe(file)))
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
        let now = SystemTime::now().duration_since(UNIX_EPOCH);
        let now = now.map_or(0, |now| now.as_secs() as i64);
        let when = diff::relative_time(commit.timestamp, now, &self.zone);
        let date = diff::absolute_time(commit.timestamp, &self.zone);
        let selected = self.commit == ix;
        let row = div()
            .id(ix)
            .flex()
            .flex_col()
            .w_full()
            .gap(px(2.))
            .px(px(10.))
            .py(px(7.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_color(ui.fg_secondary)
            .map(|row| match selected {
                true => row.bg(ui.fg.opacity(0.12)).text_color(ui.fg),
                false => row.hover(|style| style.bg(ui.fg.opacity(0.06))),
            })
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(18.))
                    .font_weight(FontWeight::MEDIUM)
                    .line_clamp(2)
                    .child(commit.subject.clone()),
            )
            .child(
                div()
                    .truncate()
                    .text_size(px(11.5))
                    .text_color(ui.fg_muted)
                    .child(format!("{} • {when}", commit.author)),
            )
            .tip(format!("{}\n{} • {date}", commit.subject, commit.author))
            .on_click(cx.listener(move |this, _, _, cx| this.select(List::Commits, ix, cx)));
        div().px_2().pb(px(2.)).child(row).into_any_element()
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

    /// The comments on this diff, with their places in the queue.
    fn comments_here<'a>(&self, cx: &'a App) -> Vec<(usize, &'a Comment)> {
        let Some((path, commit)) = self.comment_place() else {
            return Vec::new();
        };
        let same_commit = |c: &Comment| match (&c.commit, &commit) {
            (None, None) => true,
            (Some(short), Some(hash)) => hash.starts_with(short.as_str()),
            _ => false,
        };
        let all = self.comments(cx).iter().enumerate();
        all.filter(|(_, c)| c.path == path && same_commit(c))
            .collect()
    }

    /// A diff row with a "+" to comment on it, and the comments under it.
    fn pickable_row(&self, row: usize, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let content = match self.split {
            true => self.split_row(row),
            false => self.diff_row(row),
        };
        let Some(diff) = self.diff.as_ref() else {
            return content;
        };
        let own = match self.split {
            true => diff
                .pairs
                .get(row)
                .map_or([None, None], |p| [p.left, p.right]),
            false => [Some(row), None],
        };
        let own: Vec<usize> = own.into_iter().flatten().collect();
        let code = own.iter().any(|&at| {
            let kind = diff.lines.get(at).map(|line| line.kind);
            matches!(kind, Some(Kind::Add | Kind::Del | Kind::Context))
        });
        let range = self.pick.map(|pick| pick.range);
        let picked = range.is_some_and(|(lo, hi)| own.iter().any(|at| (lo..=hi).contains(at)));
        let first = range.is_some_and(|(lo, _)| own.contains(&lo));
        // Over the row, so the colors of the change still show through.
        let mark = picked.then(|| {
            div()
                .absolute()
                .inset_0()
                .bg(ui.accent_soft)
                .border_l_2()
                .border_color(ui.accent_icon)
        });
        let plus = code.then(|| {
            div()
                .id(("comment-on", row))
                .absolute()
                .left(px(3.))
                .top(px(1.))
                .flex()
                .size(px(diff::ROW - 2.))
                .items_center()
                .justify_center()
                .rounded(px(5.))
                .cursor_pointer()
                .bg(ui.accent)
                .when(!first, |plus| {
                    plus.invisible()
                        .group_hover("diff-row", |style| style.visible())
                })
                .hover(|style| style.bg(ui.accent_hover))
                .child(icon("plus", 13., ui.accent_fg))
                .tip("Comment on this line. Drag, or Shift-click, for more.")
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, event, _, cx| this.start_drag(row, event, cx)),
                )
        });
        let line = div()
            .relative()
            .w_full()
            .child(content)
            .children(mark)
            .children(plus);
        let hosts = |numbers: (Option<u32>, Option<u32>)| {
            own.iter().any(|&at| {
                let line = &diff.lines[at];
                (line.old, line.new) == numbers
            })
        };
        let here: Vec<(usize, Comment)> = self
            .comments_here(cx)
            .into_iter()
            .filter(|(_, comment)| hosts(comment.after))
            .map(|(ix, comment)| (ix, comment.clone()))
            .collect();
        let cards: Vec<_> = here
            .iter()
            .map(|(ix, comment)| self.pending_card(*ix, comment, cx))
            .collect();
        let composer = range
            .filter(|&(_, hi)| !self.dragging && own.contains(&hi))
            .and_then(|_| self.render_composer(cx));
        div()
            .id(("diff-row", row))
            .group("diff-row")
            .w_full()
            .on_mouse_move(
                cx.listener(move |this, event, window, cx| this.drag_over(row, event, window, cx)),
            )
            .child(line)
            .children(cards)
            .children(composer)
            .into_any_element()
    }

    /// Text inside the diff list is code; boxes in it go back to the interface's type.
    fn inline_box(&self) -> Div {
        let ui = theme::ui();
        div()
            .ml(px(56.))
            .mr(px(16.))
            .my(px(8.))
            .rounded(px(8.))
            .border_1()
            .border_color(ui.line)
            .bg(ui.surface)
            .font_family(".SystemUIFont")
            .text_size(px(13.))
            .line_height(px(19.))
            .text_color(ui.fg_secondary)
            .whitespace_normal()
    }

    /// A queued comment, under the line it is about.
    fn pending_card(&self, ix: usize, comment: &Comment, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let remove = div()
            .id(("remove-pending", ix))
            .flex()
            .flex_none()
            .size(px(24.))
            .items_center()
            .justify_center()
            .rounded(px(5.))
            .cursor_pointer()
            .hover(|style| style.bg(ui.fg.opacity(0.08)))
            .child(icon("trash-2", 13., ui.fg_muted))
            .tip("Remove this comment")
            .on_click(cx.listener(move |this, _, _, cx| this.remove_comment(ix, cx)));
        let note = match comment.note.is_empty() {
            true => div()
                .italic()
                .text_color(ui.fg_muted)
                .child("No note, only the lines"),
            false => div().text_color(ui.fg).child(comment.note.clone()),
        };
        self.inline_box()
            .flex()
            .gap(px(10.))
            .px(px(14.))
            .py(px(10.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .text_size(px(12.))
                            .child(
                                div()
                                    .px(px(7.))
                                    .rounded(px(10.))
                                    .border_1()
                                    .border_color(theme::tint(theme::AMBER, 0x66))
                                    .text_size(px(11.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(rgb(theme::AMBER))
                                    .child("Pending"),
                            )
                            .child(div().text_color(ui.fg_muted).child(comment.lines.clone())),
                    )
                    .child(note),
            )
            .child(remove)
    }

    /// A row of the side-by-side view: what was on the left, what is now on the right.
    fn split_row(&self, ix: usize) -> AnyElement {
        let ui = theme::ui();
        let Some(diff) = self.diff.as_ref() else {
            return div().into_any_element();
        };
        let Some(&Pair { left, right }) = diff.pairs.get(ix) else {
            return div().into_any_element();
        };
        if let Some(at) = left.filter(|&at| Some(at) == right) {
            if matches!(diff.lines[at].kind, Kind::Hunk | Kind::Meta) {
                return self.diff_row(at);
            }
        }
        let half = |at: Option<usize>, old: bool| {
            let Some(line) = at.map(|at| &diff.lines[at]) else {
                return div().flex_1().min_w_0().bg(ui.fg.opacity(0.025));
            };
            let (background, gutter, accent) = match line.kind {
                Kind::Add => (
                    Some(ui.diff_add_bg),
                    Some(ui.diff_add_gutter),
                    ui.diff_add_text,
                ),
                Kind::Del => (
                    Some(ui.diff_del_bg),
                    Some(ui.diff_del_gutter),
                    ui.diff_del_text,
                ),
                _ => (None, None, ui.fg_muted.opacity(0.7)),
            };
            div()
                .flex()
                .flex_1()
                .min_w_0()
                .when_some(background, |half, color| half.bg(color))
                .child(
                    div()
                        .flex()
                        .flex_none()
                        .w(px(44.))
                        .justify_end()
                        .pr(px(10.))
                        .text_size(px(10.5))
                        .text_color(accent)
                        .when_some(gutter, |cell, color| cell.bg(color))
                        .children(if old { line.old } else { line.new }.map(|n| n.to_string())),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .whitespace_normal()
                        .pl(px(10.))
                        .pr_2()
                        .text_color(ui.fg)
                        .child(line.text.clone()),
                )
        };
        div()
            .flex()
            .w_full()
            .min_h(px(diff::ROW))
            .child(half(left, true))
            .child(div().w(px(1.)).flex_none().bg(ui.line_subtle))
            .child(half(right, false))
            .into_any_element()
    }

    /// `wide` when there is room for two columns.
    fn render_diff(&self, wide: bool, cx: &mut Context<Self>) -> Div {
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
            let color = if full {
                ui.accent_text
            } else {
                ui.fg_secondary
            };
            let mark = match (reloading, full) {
                (true, _) => ui::spinner(13., color),
                (_, true) => icon("fold-vertical", 13., color),
                _ => icon("unfold-vertical", 13., color),
            };
            let button = div()
                .id("full-file")
                .flex()
                .flex_none()
                .h(px(30.))
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .rounded(px(6.))
                .border_1()
                .border_color(if full { ui.accent_ring } else { ui.line_subtle })
                .when(full, |button| button.bg(ui.accent_soft))
                .text_size(px(12.5))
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
        let split_on = self.split;
        let segment = |id: &'static str, mark: &'static str, label: &'static str, on: bool| {
            let color = if on { ui.accent_text } else { ui.fg_secondary };
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(6.))
                .h(px(26.))
                .px(px(9.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_color(color)
                .map(|segment| match on {
                    true => segment.bg(ui.accent_soft),
                    false => segment.hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg)),
                })
                .child(icon(
                    mark,
                    13.,
                    if on { ui.accent_text } else { ui.fg_muted },
                ))
                .child(label)
        };
        let layout = |split: bool| {
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, _, cx| {
                let _ = this.workspace.update(cx, |w, _| w.split_diff = split);
                cx.notify();
            })
        };
        let switch = wide.then(|| {
            div()
                .flex()
                .flex_none()
                .gap(px(2.))
                .p(px(2.))
                .rounded(px(8.))
                .border_1()
                .border_color(ui.line_subtle)
                .child(
                    segment("split", "columns-2", "Split", split_on)
                        .tip("Old and new side by side")
                        .on_click(layout(true)),
                )
                .child(
                    segment("unified", "rows-2", "Unified", !split_on)
                        .tip("Old and new in one column")
                        .on_click(layout(false)),
                )
        });
        let pending = (self.tab == Tab::Changes).then_some(self.pending.selected);
        let done = pending.is_some() && self.is_reviewed(&file.path, cx);
        let reviewed = pending.map(|ix| {
            div()
                .id("reviewed")
                .flex()
                .flex_none()
                .items_center()
                .gap(px(8.))
                .h(px(30.))
                .px(px(11.))
                .rounded(px(6.))
                .border_1()
                .cursor_pointer()
                .text_size(px(12.5))
                .map(|button| match done {
                    true => button
                        .border_color(theme::tint(theme::EMERALD, 0x66))
                        .bg(theme::tint(theme::EMERALD, 0x1f))
                        .text_color(rgb(theme::EMERALD)),
                    false => button
                        .border_color(ui.line_subtle)
                        .text_color(ui.fg_secondary)
                        .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg)),
                })
                .child(review_mark(done))
                .child("Reviewed")
                .child(div().text_size(px(11.)).text_color(ui.fg_muted).child("R"))
                .tip(if done {
                    "Mark as not reviewed (R)"
                } else {
                    "Mark as reviewed and go to the next file (R)"
                })
                .on_click(cx.listener(move |this, _, _, cx| this.toggle_reviewed(ix, cx)))
        });
        let header = div()
            .flex()
            .flex_none()
            .h(px(BAR))
            .items_center()
            .gap(px(10.))
            .pl(px(18.))
            .pr(px(12.))
            .border_b_1()
            .border_color(ui.line_subtle)
            .bg(ui.sidebar)
            .child(
                div()
                    .id("diff-path")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_baseline()
                    .gap(px(8.))
                    .overflow_hidden()
                    .child(
                        div()
                            .flex_none()
                            .text_size(px(13.5))
                            .font_weight(FontWeight::MEDIUM)
                            .text_color(ui.fg)
                            .child(name.to_string()),
                    )
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(12.))
                            .text_color(ui.fg_muted)
                            .child(dir.trim_end_matches('/').to_string()),
                    )
                    .children(file.old_path.as_ref().map(|old| {
                        div()
                            .min_w_0()
                            .truncate()
                            .text_size(px(11.5))
                            .text_color(ui.fg_muted)
                            .child(format!("← {old}"))
                    }))
                    .children(counts)
                    .tip(describe(file)),
            )
            .children(toggle)
            .children(switch)
            .children(reviewed);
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
                let rows = cx.processor(|this: &mut Self, ix, _, cx| this.pickable_row(ix, cx));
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

    /// The box for a comment on the picked lines, under the last of them.
    fn render_composer(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ui = theme::ui();
        let (lo, hi) = self.pick?.range;
        let lines = self.diff.as_ref()?;
        let lines = comments::describe(&lines.lines[lo..=hi.min(lines.lines.len() - 1)]);
        let waiting = self.comments(cx).len();
        let plain = |id: &'static str, label: &'static str| {
            ui::icon_text_button(id, None, label, ui::Kind::Plain, true)
                .h(px(30.))
                .rounded(px(6.))
        };
        let keys = if cfg!(target_os = "macos") {
            "⌘↩"
        } else {
            "Ctrl+↩"
        };
        let send = ui::icon_text_button(
            "send-now",
            Some(icon("send", 13., ui.fg_secondary)),
            "Send",
            ui::Kind::Plain,
            true,
        )
        .h(px(30.))
        .rounded(px(6.))
        .child(div().text_size(px(11.)).text_color(ui.fg_muted).child(keys))
        .tip(match waiting {
            0 => "Send this comment to the agent now".to_string(),
            n => format!("Send this comment and the {n} waiting to the agent"),
        })
        .on_click(cx.listener(|this, _, window, cx| this.send_comments(window, cx)));
        let add = ui::icon_text_button(
            "add-comment",
            Some(icon("message-square", 13., ui.accent_fg)),
            if waiting == 0 {
                "Start a review"
            } else {
                "Add to review"
            },
            ui::Kind::Primary,
            true,
        )
        .h(px(30.))
        .rounded(px(6.))
        .child(div().text_size(px(11.)).opacity(0.75).child("↩"))
        .tip("Keep it with the others, to send them together")
        .on_click(cx.listener(|this, _, _, cx| this.add_comment(cx)));
        Some(
            self.inline_box()
                .flex()
                .flex_col()
                .gap(px(10.))
                .p(px(14.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .gap(px(8.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.fg)
                                .child(format!("Comment on {lines}")),
                        )
                        .child(div().flex_1())
                        .child(
                            div()
                                .text_size(px(11.5))
                                .text_color(ui.fg_muted)
                                .child("Shift-click a \"+\" to extend"),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .h(px(38.))
                        .items_center()
                        .px(px(12.))
                        .rounded(px(6.))
                        .border_1()
                        .border_color(ui.accent_ring)
                        .bg(ui.input)
                        .child(self.note.clone()),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            plain("cancel-comment", "Cancel")
                                .child(
                                    div()
                                        .text_size(px(11.))
                                        .text_color(ui.fg_muted)
                                        .child("Esc"),
                                )
                                .on_click(
                                    cx.listener(|this, _, window, cx| this.cancel_pick(window, cx)),
                                ),
                        )
                        .child(send)
                        .child(add),
                ),
        )
    }

    /// The comments waiting to go to the agent, under the file list.
    fn render_queue(&self, cx: &mut Context<Self>) -> Option<Div> {
        let ui = theme::ui();
        let comments = self.comments(cx);
        let showing_diff = self
            .diff
            .as_ref()
            .is_some_and(|diff| !diff.lines.is_empty());
        if comments.is_empty() {
            // Says once, where the queue will be, how to start one.
            return showing_diff.then(|| {
                div()
                    .flex_none()
                    .px(px(18.))
                    .py(px(12.))
                    .border_t_1()
                    .border_color(ui.line_subtle)
                    .text_size(px(11.5))
                    .text_color(ui.fg_muted)
                    .child("Hover a line and press + to comment on it for the agent.")
            });
        }
        let workspace = self.workspace.upgrade()?;
        let target = workspace.read(cx).agent_target(cx).map(|(_, name)| name);
        let items = comments.iter().enumerate().map(|(ix, comment)| {
            let remove = div()
                .id(("remove-comment", ix))
                .flex()
                .flex_none()
                .size(px(20.))
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .invisible()
                .group_hover("comment", |style| style.visible())
                .hover(|style| style.bg(ui.fg.opacity(0.08)))
                .child(icon("x", 12., ui.fg_muted))
                .tip("Remove this comment")
                .on_click(cx.listener(move |this, _, _, cx| this.remove_comment(ix, cx)));
            let note = match comment.note.is_empty() {
                true => div().italic().child("No note, only the lines"),
                false => div()
                    .text_color(ui.fg_secondary)
                    .child(comment.note.clone()),
            };
            div()
                .id(("comment", ix))
                .group("comment")
                .flex()
                .gap(px(8.))
                .px(px(8.))
                .py(px(6.))
                .rounded(px(6.))
                .hover(|style| style.bg(ui.fg.opacity(0.04)))
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .gap(px(1.))
                        .child(div().truncate().text_color(ui.fg).child(comment.place()))
                        .child(note.truncate().text_color(ui.fg_muted)),
                )
                .child(remove)
        });
        let send_label = match &target {
            Some(name) => format!("Send to {name}"),
            None => "Send to the terminal".into(),
        };
        let keys = if cfg!(target_os = "macos") {
            "⌘↩"
        } else {
            "Ctrl+↩"
        };
        let send = ui::icon_text_button(
            "send-comments",
            Some(icon("send", 13., ui.accent_fg)),
            send_label,
            ui::Kind::Primary,
            target.is_some(),
        )
        .w_full()
        .h(px(32.))
        .rounded(px(6.))
        .child(div().text_size(px(11.)).opacity(0.75).child(keys))
        .tip("Types the comments into the agent's terminal. You press Enter there.")
        .on_click(cx.listener(|this, _, window, cx| this.send_comments(window, cx)));
        Some(
            div()
                .flex()
                .flex_none()
                .flex_col()
                .gap(px(6.))
                .px(px(10.))
                .pt(px(10.))
                .pb(px(12.))
                .border_t_1()
                .border_color(ui.line_subtle)
                .text_size(px(12.))
                .child(
                    div()
                        .flex()
                        .items_baseline()
                        .px(px(8.))
                        .gap(px(6.))
                        .child(
                            div()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ui.fg)
                                .child("Comments"),
                        )
                        .child(
                            div()
                                .text_color(ui.fg_muted)
                                .child(comments.len().to_string()),
                        ),
                )
                .child(
                    div()
                        .id("comments")
                        .flex()
                        .flex_col()
                        .max_h(px(200.))
                        .overflow_y_scroll()
                        .children(items),
                )
                .child(send),
        )
    }

    /// The pending files, or why there are none.
    fn render_changes(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        if let Some(error) = &self.pending_error {
            return failure(error).into_any_element();
        }
        if !self.pending.items.is_empty() {
            return self.file_list(List::Pending, cx);
        }
        if self.pending_task.is_some() {
            return div().into_any_element();
        }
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
    }

    fn render_commits(&self, cx: &mut Context<Self>) -> AnyElement {
        if self.commits_task.is_some() {
            return loading("Loading...").into_any_element();
        }
        if let Some(error) = &self.commits_error {
            return failure(error).into_any_element();
        }
        if self.commits.is_empty() {
            return message("No commits found on this branch.").into_any_element();
        }
        let rows = cx.processor(|this, ix, _, cx| this.commit_row(ix, cx));
        div()
            .flex_1()
            .min_h_0()
            .child(list(self.commits_list.clone(), rows).size_full())
            .into_any_element()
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

fn column() -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .flex_col()
        .min_h_0()
        .border_color(ui.line_subtle)
        .bg(ui.sidebar)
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
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let Some(workspace) = self.workspace.upgrade() else {
            return div();
        };
        let workspace = workspace.read(cx);
        let width = workspace.content_width;
        let stacked = width < STACKED;
        let wide = width >= SPLIT_MIN;
        let split = wide && workspace.split_diff;
        let back_tip = workspace.tooltip("Back to the terminal", "toggleGitPanel");
        let two_sided = self.diff.as_ref().is_some_and(|diff| diff.two_sided);
        self.set_split(split && two_sided);

        let back = div()
            .id("back")
            .flex()
            .items_center()
            .gap(px(6.))
            .h(px(30.))
            .pl(px(6.))
            .pr(px(10.))
            .rounded(px(6.))
            .cursor_pointer()
            .text_size(px(13.))
            .text_color(ui.fg_secondary)
            .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg))
            .child(icon("chevron-left", 14., ui.fg_muted))
            .child("Terminal")
            .child(
                div()
                    .text_size(px(11.))
                    .text_color(ui.fg_muted)
                    .child("Esc"),
            )
            .tip(back_tip)
            .on_click(cx.listener(|this, _, _, cx| {
                let _ = this
                    .workspace
                    .update(cx, |w, cx| w.hint("toggleGitPanel", cx));
                cx.emit(PanelEvent::Close);
            }));
        let history_on = self.tab == Tab::History;
        let history = ui::icon_button("history", "history", 28., history_on)
            .tip(if history_on {
                "Back to the changes"
            } else {
                "Commit history"
            })
            .on_click(cx.listener(move |this, _, _, cx| {
                let tab = if history_on {
                    Tab::Changes
                } else {
                    Tab::History
                };
                this.show_tab(tab, cx);
            }));
        let refreshing = self.pending_task.is_some() || self.commits_task.is_some();
        let refresh = div()
            .id("refresh")
            .group("refresh")
            .flex()
            .size(px(28.))
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .cursor_pointer()
            .hover(|style| style.bg(ui.surface_hover))
            .child(if refreshing {
                ui::spinner(14., ui.fg_muted)
            } else {
                ui::lit_icon("refresh-cw", 14., "refresh", false)
            })
            .tip("Refresh changes and history")
            .on_click(cx.listener(|this, _, _, cx| {
                this.refresh(cx);
                cx.emit(PanelEvent::Refresh);
            }));
        let nav = div()
            .flex()
            .flex_none()
            .h(px(BAR))
            .items_center()
            .gap(px(2.))
            .px(px(10.))
            .child(back)
            .child(div().flex_1())
            .child(history)
            .child(refresh);

        let count = self.pending.items.len();
        let (title, note) = match self.tab {
            Tab::Changes if count > 0 => {
                ("Review", format!("{} of {count}", self.reviewed_count(cx)))
            }
            Tab::Changes => ("Review", String::new()),
            Tab::History => {
                let more = if self.has_more { "+" } else { "" };
                let count = self.commits.len();
                let note = match count {
                    0 => String::new(),
                    1 => "1 commit".into(),
                    n => format!("{n}{more} commits"),
                };
                ("History", note)
            }
        };
        let title = div()
            .flex()
            .flex_none()
            .items_baseline()
            .justify_between()
            .px(px(18.))
            .pb(px(10.))
            .child(
                div()
                    .text_size(px(16.))
                    .line_height(px(22.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(ui.fg)
                    .child(title),
            )
            .child(
                div()
                    .text_size(px(12.5))
                    .text_color(ui.fg_muted)
                    .child(note),
            );
        let left = column()
            .flex_none()
            .w(px(LIST))
            .border_r_1()
            .child(nav)
            .child(title);
        let queue = self.render_queue(cx);
        let (left, commit) = match self.tab {
            Tab::Changes => (left.child(self.render_changes(cx)), None),
            Tab::History if stacked => {
                let commits = div().flex().flex_col().flex_1().min_h_0().border_b_1();
                let commits = commits.border_color(ui.line_subtle);
                let commit = self.render_commit(cx).flex_1();
                let left = left
                    .child(commits.child(self.render_commits(cx)))
                    .child(commit);
                (left, None)
            }
            Tab::History => {
                let commit = self.render_commit(cx).flex_none().w(px(256.)).border_r_1();
                (left.child(self.render_commits(cx)), Some(commit))
            }
        };
        let left = left.children(queue);
        div()
            .size_full()
            .flex()
            .bg(ui.surface)
            .track_focus(&self.focus)
            .capture_key_down(cx.listener(Self::on_capture_key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.end_drag(window, cx)),
            )
            .on_key_down(cx.listener(Self::on_key_down))
            .text_size(px(12.))
            .text_color(ui.fg_secondary)
            .child(left)
            .children(commit)
            .child(self.render_diff(wide && two_sided, cx))
    }
}

/// The circle that a reviewed file fills.
fn review_mark(on: bool) -> Div {
    let ui = theme::ui();
    let circle = div()
        .flex()
        .flex_none()
        .size(px(14.))
        .items_center()
        .justify_center()
        .rounded_full()
        .border_1();
    match on {
        true => circle
            .bg(rgb(theme::EMERALD))
            .border_color(rgb(theme::EMERALD))
            .child(icon("check", 10., ui.app)),
        false => circle.border_color(ui.fg_muted.opacity(0.6)),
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
