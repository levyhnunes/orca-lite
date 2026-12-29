//! Creates a worktree for a new or existing branch, after an optional fetch or pull.

use super::{closer, named};
use crate::{
    git::{self, GitBranchInfo, GitSyncResult, RepoInfo},
    icons::icon,
    store::Project,
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Kind, Tip},
    workspace::Workspace,
};
use gpui::{
    deferred, div, percentage, prelude::*, px, App, Context, Div, Entity, FocusHandle, Focusable,
    FontWeight, KeyDownEvent, MouseButton, ScrollHandle, SharedString, Stateful, Transformation,
    WeakEntity, Window,
};
use std::future::Future;

/// Rows a list shows at most; typing narrows it down.
const MAX_ROWS: usize = 150;

#[derive(Clone, Copy, PartialEq)]
enum Sync {
    Fetch,
    Pull,
}

/// The open list under one of the two fields.
enum Menu {
    Closed,
    /// Branch suggestions. Opened by hand, it stays even when nothing matches.
    Branches {
        by_hand: bool,
        at: Option<usize>,
    },
    Base {
        query: Entity<TextField>,
        at: usize,
    },
}

pub struct CreateWorktree {
    workspace: WeakEntity<Workspace>,
    project: Project,
    mono: SharedString,
    pub name: Entity<TextField>,
    /// What a new branch starts from; `None` is the current HEAD.
    pub base: Option<String>,
    pub branches: Vec<GitBranchInfo>,
    loading: bool,
    menu: Menu,
    scroll: ScrollHandle,
    syncing: Option<Sync>,
    notice: Option<SharedString>,
    creating: bool,
    error: Option<SharedString>,
}

impl Focusable for CreateWorktree {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.name.focus_handle(cx)
    }
}

fn matches(branch: &GitBranchInfo, query: &str) -> bool {
    let query = query.to_lowercase();
    branch.name.to_lowercase().contains(&query) || branch.short_name.to_lowercase().contains(&query)
}

/// The folder Git will get, as `git.rs` names it.
fn slug(branch: &str) -> String {
    let safe = |c: char| c.is_ascii_alphanumeric() || "._-".contains(c);
    let slug: String = branch
        .trim()
        .chars()
        .map(|c| if safe(c) { c } else { '-' })
        .collect();
    slug.trim_matches('-').to_string()
}

impl CreateWorktree {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        project: Project,
        mono: SharedString,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| {
            TextField::new("Type a new branch or search existing...", cx).font(mono.clone())
        });
        cx.subscribe_in(&name, window, |this, _, event, window, cx| match event {
            FieldEvent::Changed => {
                this.menu = Menu::Branches {
                    by_hand: false,
                    at: None,
                };
                cx.notify();
            }
            FieldEvent::Submit => this.enter(window, cx),
        })
        .detach();
        let repo = project.path.clone();
        cx.spawn(async move |this, cx| {
            let found = git::git_list_branches(repo).await;
            let _ = this.update(cx, |this, cx| {
                this.loading = false;
                this.branches = found.unwrap_or_default();
                cx.notify();
            });
        })
        .detach();
        Self {
            workspace,
            project,
            mono,
            name,
            base: None,
            branches: Vec::new(),
            loading: true,
            menu: Menu::Closed,
            scroll: ScrollHandle::new(),
            syncing: None,
            notice: None,
            creating: false,
            error: None,
        }
    }

    fn busy(&self) -> bool {
        self.creating || self.syncing.is_some()
    }

    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.creating = false;
        self.error = Some(error.into());
        self.lock_name(cx);
    }

    /// The field ignores typing while Git runs.
    fn lock_name(&self, cx: &mut Context<Self>) {
        let busy = self.busy();
        self.name.update(cx, |name, cx| {
            name.disabled = busy;
            cx.notify();
        });
        if busy {
            ui::animate(Self::busy, cx);
        }
        cx.notify();
    }

    fn repo<'a>(&self, cx: &'a App) -> Option<&'a RepoInfo> {
        let workspace = self.workspace.upgrade()?;
        workspace.read(cx).repos.get(&self.project.id)
    }

    fn typed(&self, cx: &App) -> String {
        self.name.read(cx).text().trim().to_string()
    }

    fn is_local(&self, name: &str) -> bool {
        self.branches.iter().any(|b| !b.is_remote && b.name == name)
    }

    fn checked_out(&self, branch: &GitBranchInfo, cx: &App) -> bool {
        let repo = self.repo(cx);
        !branch.is_remote
            && repo.is_some_and(|repo| {
                let mut used = repo.worktrees.iter().filter_map(|w| w.branch.as_ref());
                used.any(|name| *name == branch.name)
            })
    }

    fn current_branch(&self, cx: &App) -> Option<String> {
        let current = self.branches.iter().find(|b| b.is_current);
        match current {
            Some(branch) => Some(branch.name.clone()),
            None => self.repo(cx)?.current_branch.clone(),
        }
    }

    /// Branches matching the name being typed, and how many more there are.
    fn suggestions(&self, cx: &App) -> (Vec<GitBranchInfo>, usize) {
        let typed = self.typed(cx);
        let found: Vec<_> = self
            .branches
            .iter()
            .filter(|b| matches(b, &typed))
            .collect();
        let hidden = found.len().saturating_sub(MAX_ROWS);
        (found.into_iter().take(MAX_ROWS).cloned().collect(), hidden)
    }

    fn shows_suggestions(&self, cx: &App) -> bool {
        match self.menu {
            Menu::Branches { by_hand: true, .. } => true,
            Menu::Branches { .. } => {
                !self.typed(cx).is_empty() && !self.suggestions(cx).0.is_empty()
            }
            _ => false,
        }
    }

    /// Bases matching the search, `None` standing for HEAD, and how many more there are.
    fn bases(&self, query: &str, cx: &App) -> (Vec<Option<GitBranchInfo>>, usize) {
        let query = query.trim().to_lowercase();
        let head = "current head".contains(&query)
            || self
                .current_branch(cx)
                .is_some_and(|branch| branch.to_lowercase().contains(&query));
        let found = |remote: bool| {
            let all = self.branches.iter().filter(move |b| b.is_remote == remote);
            all.filter(|b| matches(b, &query))
        };
        let all: Vec<_> = found(false).chain(found(true)).collect();
        let hidden = all.len().saturating_sub(MAX_ROWS);
        let shown = all.into_iter().take(MAX_ROWS).cloned().map(Some);
        (
            head.then_some(None).into_iter().chain(shown).collect(),
            hidden,
        )
    }

    fn suggest(&mut self, branch: &GitBranchInfo, cx: &mut Context<Self>) {
        if self.checked_out(branch, cx) {
            return;
        }
        let remote = branch.is_remote;
        let name = if remote {
            &branch.short_name
        } else {
            &branch.name
        };
        self.base = (remote && !self.is_local(name)).then(|| branch.name.clone());
        self.name
            .update(cx, |field, cx| field.set_text(name.clone(), cx));
        self.menu = Menu::Closed;
        self.error = None;
        cx.notify();
    }

    fn choose_base(&mut self, base: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.base = base;
        self.menu = Menu::Closed;
        window.focus(&self.name.focus_handle(cx), cx);
        cx.notify();
    }

    fn open_bases(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let query = cx.new(|cx| TextField::new("Search local & remote branches...", cx));
        cx.subscribe_in(&query, window, |this, query, event, window, cx| {
            let Menu::Base { at, .. } = &mut this.menu else {
                return;
            };
            match event {
                FieldEvent::Changed => *at = 0,
                FieldEvent::Submit => {
                    let at = *at;
                    let (bases, _) = this.bases(query.read(cx).text(), cx);
                    if let Some(base) = bases.into_iter().nth(at) {
                        this.choose_base(base.map(|b| b.name), window, cx);
                    }
                }
            }
            cx.notify();
        })
        .detach();
        window.focus(&query.focus_handle(cx), cx);
        self.menu = Menu::Base { query, at: 0 };
        cx.notify();
    }

    /// Arrows and Escape while a list is open. Returns whether the key was for it.
    fn menu_key(&mut self, key: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let delta = match key {
            "down" => 1,
            "up" => -1,
            _ => 0,
        };
        let open = self.shows_suggestions(cx);
        match &mut self.menu {
            Menu::Base { query, at } => match key {
                "escape" => {
                    let base = self.base.clone();
                    self.choose_base(base, window, cx);
                }
                _ if delta != 0 => {
                    let (query, from) = (query.read(cx).text().to_string(), *at);
                    let (bases, _) = self.bases(&query, cx);
                    let count = bases.len().max(1) as isize;
                    let to = (from as isize + delta).rem_euclid(count) as usize;
                    self.scroll.scroll_to_item(base_row(&bases, to));
                    if let Menu::Base { at, .. } = &mut self.menu {
                        *at = to;
                    }
                }
                _ => return false,
            },
            Menu::Branches { .. } if key == "escape" && open => self.menu = Menu::Closed,
            _ if delta == 1 || delta == -1 && open => {
                let from = match self.menu {
                    Menu::Branches { at, .. } if open => at,
                    _ => None,
                };
                let (found, _) = self.suggestions(cx);
                let usable = |ix: &usize| !self.checked_out(&found[*ix], cx);
                let count = found.len() as isize;
                let start = from.map_or(if delta > 0 { -1 } else { 0 }, |ix| ix as isize);
                let at = (1..=count)
                    .map(|step| (start + delta * step).rem_euclid(count) as usize)
                    .find(usable);
                if let Some(at) = at {
                    self.scroll.scroll_to_item(at);
                }
                let by_hand = match self.menu {
                    Menu::Branches { by_hand, .. } => by_hand || !open,
                    _ => true,
                };
                self.menu = Menu::Branches { by_hand, at };
            }
            _ => return false,
        }
        cx.notify();
        true
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Menu::Branches { at: Some(at), .. } = self.menu {
            if let Some(branch) = self.suggestions(cx).0.get(at) {
                return self.suggest(branch, cx);
            }
        }
        self.submit(window, cx);
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        self.menu = Menu::Closed;
        let branch = self.typed(cx);
        let existing = self
            .branches
            .iter()
            .find(|b| !b.is_remote && b.name == branch);
        if branch.is_empty() {
            return self.failed("Enter a branch name.".into(), cx);
        }
        if existing.is_some_and(|existing| self.checked_out(existing, cx)) {
            let error = format!("Branch \"{branch}\" is already checked out in another worktree.");
            return self.failed(error, cx);
        }
        let base = self.base.clone().filter(|_| existing.is_none());
        self.creating = true;
        self.error = None;
        self.lock_name(cx);
        let id = self.project.id.clone();
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.create_worktree(id, branch, base, window, cx)
        });
    }

    /// The branch a pull updates: the one named, else the base, else the current one.
    fn pull_target(&self, cx: &App) -> Option<String> {
        let typed = self.typed(cx);
        if !typed.is_empty() && self.is_local(&typed) {
            return Some(typed);
        }
        self.base.clone()
    }

    fn sync(&mut self, sync: Sync, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy() {
            return;
        }
        let repo = self.project.path.clone();
        match sync {
            Sync::Fetch => self.run_sync(sync, git::git_fetch(repo), window, cx),
            Sync::Pull => {
                let work = git::git_pull(repo, self.pull_target(cx));
                self.run_sync(sync, work, window, cx);
            }
        }
    }

    fn run_sync(
        &mut self,
        sync: Sync,
        work: impl Future<Output = Result<GitSyncResult, String>> + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.syncing = Some(sync);
        self.error = None;
        self.notice = None;
        self.lock_name(cx);
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.syncing = None;
                match result {
                    Ok(result) => {
                        this.branches = result.branches;
                        this.notice = Some(result.message.into());
                        let branches = &this.branches;
                        this.base = this
                            .base
                            .take()
                            .filter(|base| branches.iter().any(|b| b.name == *base));
                        let id = this.project.id.clone();
                        let _ = this.workspace.update(cx, |workspace, cx| {
                            workspace.refresh_project(&id, window, cx)
                        });
                    }
                    Err(error) => this.error = Some(error.into()),
                }
                this.lock_name(cx);
            });
        })
        .detach();
    }

    fn sync_bar(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let idle = !self.busy();
        let current = self.current_branch(cx);
        let target = self.pull_target(cx);
        let remote = target
            .as_ref()
            .is_some_and(|name| self.branches.iter().any(|b| b.is_remote && b.name == *name));
        let pull_tip = match target {
            Some(name) if remote => format!("Fetch latest \"{name}\""),
            target => format!(
                "Pull latest changes into \"{}\" (--ff-only)",
                target
                    .or(current.clone())
                    .unwrap_or("current branch".into())
            ),
        };
        let button = |id: &'static str, label: &'static str, name: &'static str, spinning: bool| {
            ui::icon_text_button(
                id,
                Some(if spinning {
                    ui::spinner(12., ui.fg_secondary)
                } else {
                    icon(name, 12., ui.fg_secondary)
                }),
                label,
                Kind::Plain,
                idle,
            )
            .h(px(23.))
            .px_2()
            .gap_1()
            .text_size(px(11.))
            .text_color(ui.fg_secondary)
        };
        let status = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .text_size(px(11.));
        let status = match self.notice.clone() {
            Some(notice) => status
                .child(icon("check", 14., ui.worktree_icon))
                .child(div().min_w_0().truncate().child(notice)),
            None => status
                .text_color(ui.fg_muted)
                .font_family(self.mono.clone())
                .child(icon("git-branch", 14., ui.fg_muted))
                .child(
                    div()
                        .min_w_0()
                        .truncate()
                        .child(current.unwrap_or("HEAD".into())),
                ),
        };
        div()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(10.))
            .py(px(5.))
            .rounded(px(3.))
            .border_1()
            .border_color(ui.line_subtle)
            .bg(ui.input.opacity(0.5))
            .child(status)
            .child(
                button(
                    "fetch",
                    "Fetch",
                    "refresh-cw",
                    self.syncing == Some(Sync::Fetch),
                )
                .tip("Run git fetch --all --prune")
                .on_click(cx.listener(|this, _, window, cx| this.sync(Sync::Fetch, window, cx))),
            )
            .child(
                button(
                    "pull",
                    "Pull",
                    "arrow-down-to-line",
                    self.syncing == Some(Sync::Pull),
                )
                .tip(pull_tip)
                .on_click(cx.listener(|this, _, window, cx| this.sync(Sync::Pull, window, cx))),
            )
    }

    fn suggestion_list(&self, at: Option<usize>, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let list = list_frame("branch-list", &self.scroll);
        if self.loading {
            return list.child(
                centered()
                    .child(ui::spinner(14., ui.fg_muted))
                    .child("Loading branches..."),
            );
        }
        let (found, hidden) = self.suggestions(cx);
        if found.is_empty() {
            let typed = self.typed(cx);
            return list.child(centered().child(format!("No existing branches match “{typed}”.")));
        }
        let rows: Vec<_> = found
            .into_iter()
            .enumerate()
            .map(|(ix, branch)| {
                let used = self.checked_out(&branch, cx);
                let tags = [
                    used.then_some("in worktree"),
                    (branch.is_current && !used).then_some("HEAD"),
                    branch.is_remote.then_some("remote"),
                ];
                let tip = match (used, branch.is_remote) {
                    (true, _) => "Already checked out in a worktree".into(),
                    (_, true) => format!(
                        "Checkout local \"{}\" tracking \"{}\"",
                        branch.short_name, branch.name
                    ),
                    _ => format!("Checkout existing local branch \"{}\"", branch.name),
                };
                list_row(ix, at == Some(ix))
                    .when(used, |row| row.opacity(0.55).cursor_not_allowed())
                    .child(branch_icon(&branch))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(self.mono.clone())
                            .child(branch.name.clone()),
                    )
                    .children(tags.into_iter().flatten().map(tag))
                    .tip(tip)
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Menu::Branches { at, .. } = &mut this.menu {
                            let to = (!used).then_some(ix);
                            if *at != to {
                                *at = to;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, _, cx| this.suggest(&branch, cx)))
            })
            .collect();
        list.children(rows)
            .children((hidden > 0).then(|| more(format!("+{hidden} more — keep typing to filter"))))
    }

    fn name_field(&self, window: &Window, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let typed = self.typed(cx);
        let idle = !self.busy();
        let open = self.shows_suggestions(cx);
        let local = self
            .branches
            .iter()
            .find(|b| !b.is_remote && b.name == typed);
        let tracked = self.base.as_ref().filter(|base| {
            let mut remotes = self.branches.iter().filter(|b| b.is_remote);
            remotes.any(|b| b.name == **base && b.short_name == typed)
        });
        let note = match (local, tracked) {
            (Some(branch), _) if self.checked_out(branch, cx) => Some((
                "Already checked out in another worktree. Pick another branch or enter a new name."
                    .to_string(),
                ui.danger_text,
            )),
            (Some(_), _) => Some((
                "Existing local branch — will be checked out directly.".into(),
                ui.accent_text,
            )),
            (None, Some(base)) => Some((
                format!("Will create local branch {typed} tracking {base}."),
                ui.accent_text,
            )),
            _ => None,
        };
        let count = match self.branches.len() {
            0 => None,
            1 => Some("1 branch".into()),
            count => Some(format!("{count} branches")),
        };
        let focused = self.name.read(cx).focus.is_focused(window);
        let at = match self.menu {
            Menu::Branches { at, .. } => at,
            _ => None,
        };
        div()
            .child(
                div()
                    .flex()
                    .justify_between()
                    .child(label("Branch name"))
                    .children(count.map(|count| {
                        div()
                            .text_size(px(11.))
                            .text_color(ui.fg_muted)
                            .child(count)
                    })),
            )
            .child(
                div()
                    .relative()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        ui::field_box(focused)
                            .gap(px(2.))
                            .pr_1()
                            .child(self.name.clone())
                            .when(!typed.is_empty() && idle, |field| {
                                field.child(
                                    ui::icon_button("clear-name", "x", 20., false)
                                        .tip("Clear branch name")
                                        .on_click(cx.listener(|this, _, window, cx| {
                                            this.name.update(cx, |n, cx| n.set_text("", cx));
                                            window.focus(&this.name.focus_handle(cx), cx);
                                            cx.notify();
                                        })),
                                )
                            })
                            .child(
                                div()
                                    .id("browse")
                                    .p(px(3.))
                                    .rounded(px(2.))
                                    .cursor_pointer()
                                    .hover(|style| style.bg(ui.surface_hover))
                                    .child(chevron(open))
                                    .tip("Browse & search branches")
                                    .on_click(cx.listener(move |this, _, window, cx| {
                                        if this.busy() {
                                            return;
                                        }
                                        this.menu = if open {
                                            Menu::Closed
                                        } else {
                                            Menu::Branches {
                                                by_hand: true,
                                                at: None,
                                            }
                                        };
                                        window.focus(&this.name.focus_handle(cx), cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .when(open, |field| {
                        field.child(below(self.suggestion_list(at, cx)))
                    }),
            )
            .children(note.map(|(text, color)| {
                div()
                    .mt_1()
                    .text_size(px(11.))
                    .text_color(color)
                    .child(text)
            }))
    }

    fn base_list(&self, query: &Entity<TextField>, at: usize, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let typed = query.read(cx).text().to_string();
        let (bases, hidden) = self.bases(&typed, cx);
        let current = self.current_branch(cx);
        let (first_local, first_remote) = sections(&bases);
        let mut list = list_frame("base-list", &self.scroll)
            .border_0()
            .rounded_none();
        if bases.is_empty() {
            list = list.child(centered().child("No matching branches."));
        }
        for (ix, base) in bases.into_iter().enumerate() {
            let heading = match ix {
                _ if Some(ix) == first_local => Some("LOCAL"),
                _ if Some(ix) == first_remote => Some("REMOTE"),
                _ => None,
            };
            list = list.children(heading.map(|text| {
                div()
                    .px(px(10.))
                    .pt(px(6.))
                    .text_size(px(10.))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(ui.fg_muted)
                    .child(text)
            }));
            let value = base.as_ref().map(|base| base.name.clone());
            let chosen = value == self.base;
            let row = list_row(ix, at == ix);
            let row =
                match &base {
                    None => row.child("Current HEAD").child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .children(current.as_ref().map(|name| {
                                div()
                                    .font_family(self.mono.clone())
                                    .text_size(px(11.))
                                    .opacity(0.7)
                                    .child(format!("({name})"))
                            })),
                    ),
                    Some(branch) => row
                        .child(branch_icon(branch))
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(self.mono.clone())
                                .child(branch.name.clone()),
                        )
                        .children(branch.is_current.then(|| tag("HEAD"))),
                };
            list = list.child(
                row.children(chosen.then(|| icon("check", 14., ui.fg)))
                    .on_mouse_move(cx.listener(move |this, _, _, cx| {
                        if let Menu::Base { at, .. } = &mut this.menu {
                            if *at != ix {
                                *at = ix;
                                cx.notify();
                            }
                        }
                    }))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.choose_base(value.clone(), window, cx)
                    })),
            );
        }
        let list = list.children(
            (hidden > 0).then(|| more(format!("+{hidden} more — type to narrow results"))),
        );
        div()
            .rounded(px(4.))
            .border_1()
            .border_color(ui.line)
            .bg(ui.surface)
            .shadow_xl()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .px(px(10.))
                    .h(px(30.))
                    .border_b_1()
                    .border_color(ui.line_subtle)
                    .child(icon("search", 14., ui.fg_muted))
                    .child(query.clone())
                    .when(!typed.is_empty(), |row| {
                        row.child(ui::icon_button("clear-base", "x", 18., false).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Menu::Base { query, at } = &mut this.menu {
                                    *at = 0;
                                    query.update(cx, |query, cx| query.set_text("", cx));
                                    cx.notify();
                                }
                            }),
                        ))
                    }),
            )
            .child(list)
    }

    fn base_field(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let idle = !self.busy();
        let open = matches!(self.menu, Menu::Base { .. });
        let chosen = self.base.as_ref();
        let chosen = chosen.and_then(|base| self.branches.iter().find(|b| b.name == *base));
        let value = div()
            .flex()
            .flex_1()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .text_color(ui.fg);
        let value = match chosen {
            Some(branch) => value
                .font_family(self.mono.clone())
                .child(branch_icon(branch))
                .child(div().min_w_0().truncate().child(branch.name.clone()))
                .children(branch.is_remote.then(|| tag("remote"))),
            None => value
                .child("Current HEAD")
                .children(self.current_branch(cx).map(|name| {
                    div()
                        .min_w_0()
                        .truncate()
                        .font_family(self.mono.clone())
                        .text_color(ui.fg_muted)
                        .child(format!("({name})"))
                })),
        };
        let list = match &self.menu {
            Menu::Base { query, at } => Some(self.base_list(&query.clone(), *at, cx)),
            _ => None,
        };
        div().child(label("Base branch (optional)")).child(
            div()
                .relative()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    ui::field_box(open)
                        .id("base")
                        .map(|field| ui::enable(field, idle))
                        .pr(px(6.))
                        .when(!open, |field| {
                            field.hover(|style| style.border_color(ui.line_strong))
                        })
                        .child(value)
                        .when(self.base.is_some() && idle, |field| {
                            field.child(
                                ui::icon_button("reset-base", "x", 18., false)
                                    .tip("Reset to Current HEAD")
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.base = None;
                                        cx.notify();
                                    })),
                            )
                        })
                        .child(chevron(open))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            if open {
                                let base = this.base.clone();
                                this.choose_base(base, window, cx);
                            } else if !this.busy() {
                                this.open_bases(window, cx);
                            }
                        })),
                )
                .children(list.map(below)),
        )
    }
}

/// Where the local and the remote branches start.
fn sections(bases: &[Option<GitBranchInfo>]) -> (Option<usize>, Option<usize>) {
    let first = |remote: bool| {
        let mut all = bases.iter();
        all.position(|base| base.as_ref().is_some_and(|b| b.is_remote == remote))
    };
    (first(false), first(true))
}

/// The list row of a base, counting the headings above it.
fn base_row(bases: &[Option<GitBranchInfo>], at: usize) -> usize {
    let (local, remote) = sections(bases);
    let above = |first: Option<usize>| usize::from(first.is_some_and(|first| first <= at));
    at + above(local) + above(remote)
}

fn label(text: &'static str) -> Div {
    div()
        .mb(px(6.))
        .font_weight(FontWeight::MEDIUM)
        .text_color(theme::ui().fg_secondary)
        .child(text)
}

fn tag(text: &'static str) -> Div {
    let ui = theme::ui();
    div()
        .flex_none()
        .px_1()
        .rounded(px(2.))
        .bg(ui.badge)
        .text_size(px(10.))
        .text_color(ui.fg_muted)
        .child(text)
}

fn branch_icon(branch: &GitBranchInfo) -> gpui::Svg {
    let name = if branch.is_remote {
        "cloud"
    } else {
        "git-branch"
    };
    icon(name, 12., theme::ui().fg_muted)
}

fn chevron(open: bool) -> gpui::Svg {
    let turn = percentage(if open { 0.5 } else { 0. });
    icon("chevron-down", 14., theme::ui().fg_muted)
        .with_transformation(Transformation::rotate(turn))
}

/// Hangs a list under its field, over the rest of the dialog.
fn below(list: impl IntoElement) -> gpui::Deferred {
    let place = div().absolute().top(px(34.)).left_0().right_0().occlude();
    deferred(place.child(list)).with_priority(3)
}

fn list_frame(id: &'static str, scroll: &ScrollHandle) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(id)
        .max_h(px(208.))
        .py_1()
        .overflow_y_scroll()
        .track_scroll(scroll)
        .rounded(px(4.))
        .border_1()
        .border_color(ui.line)
        .bg(ui.surface)
        .shadow_xl()
}

fn list_row(ix: usize, lit: bool) -> Stateful<Div> {
    let ui = theme::ui();
    div()
        .id(ix)
        .flex()
        .h(px(26.))
        .items_center()
        .gap(px(6.))
        .px(px(10.))
        .cursor_pointer()
        .text_color(ui.fg)
        .when(lit, |row| {
            row.bg(ui.list_active).text_color(ui.list_active_fg)
        })
}

fn centered() -> Div {
    div()
        .flex()
        .justify_center()
        .items_center()
        .gap(px(6.))
        .p_3()
        .text_color(theme::ui().fg_muted)
}

fn more(text: String) -> Div {
    let ui = theme::ui();
    centered()
        .py(px(6.))
        .border_t_1()
        .border_color(ui.line_subtle)
        .text_size(px(11.))
        .child(text)
}

impl Render for CreateWorktree {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let typed = self.typed(cx);
        let local = self
            .branches
            .iter()
            .find(|b| !b.is_remote && b.name == typed);
        let used = local.is_some_and(|branch| self.checked_out(branch, cx));
        let pick_base = local.is_none() && !self.branches.is_empty();
        let folder = match slug(&typed) {
            empty if empty.is_empty() => "<branch>".into(),
            slug => slug,
        };
        let dir = self.repo(cx).and_then(|repo| repo.worktrees_dir.clone());
        let dir = dir.unwrap_or_else(|| format!("../{}.worktrees", self.project.name));
        let separator = if dir.contains('\\') { '\\' } else { '/' };
        let destination = format!("{dir}{separator}{folder}");
        let idle = !self.busy();
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            // A click anywhere else closes the open list.
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.menu = Menu::Closed;
                    cx.notify();
                }),
            )
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if this.menu_key(&event.keystroke.key, window, cx) {
                    cx.stop_propagation();
                }
            }))
            .child(self.sync_bar(cx))
            .child(self.name_field(window, cx))
            .when(pick_base, |body| body.child(self.base_field(cx)))
            .child(
                div()
                    .id("destination")
                    .flex()
                    .gap_1()
                    .px(px(10.))
                    .py(px(6.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(ui.line_subtle)
                    .bg(ui.input.opacity(0.6))
                    .text_size(px(11.))
                    .text_color(ui.fg_muted)
                    .child("Destination:")
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .font_family(self.mono.clone())
                            .text_color(ui.fg_secondary)
                            .child(destination.clone()),
                    )
                    .tip(destination),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(ui::button("cancel", "Cancel", Kind::Plain, idle).on_click({
                        let close = close.clone();
                        move |_, window, cx| close(window, cx)
                    }))
                    .child(
                        ui::icon_text_button(
                            "create",
                            self.creating.then(|| ui::spinner(14., ui.accent_fg)),
                            "Create worktree",
                            Kind::Primary,
                            idle && !used,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
                    ),
            )
            .children(self.error.clone().map(ui::error_box));
        ui::dialog(
            named("New Git Worktree", &self.project),
            icon("git-branch-plus", 16., ui.worktree_icon),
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
    fn previews_the_folder() {
        assert_eq!(slug(" feat/Nova tela_2.0/ "), "feat-Nova-tela_2.0");
        assert_eq!(slug("ação"), "a--o");
        assert_eq!(slug("//"), "");
    }

    #[test]
    fn headings_shift_the_rows() {
        let branch = |name: &str, is_remote| {
            Some(GitBranchInfo {
                name: name.into(),
                short_name: name.into(),
                is_remote,
                is_current: false,
                remote: None,
            })
        };
        let bases = [None, branch("main", false), branch("origin/main", true)];
        assert_eq!([0, 1, 2].map(|at| base_row(&bases, at)), [0, 2, 4]);
    }
}
