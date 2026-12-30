//! The window's state and every action on it. What it looks like is in `chrome.rs`,
//! `sidebar.rs`, `git_panel.rs` and `modals`.

use crate::{
    agent::{urgency, AgentState, AgentStatus},
    chrome::ProjectFilter,
    commands::{self, *},
    comments::Comment,
    element,
    git::{self, changes::WorktreeChanges, CreateWorktreeResult, RepoInfo, WorktreeInfo},
    git_panel::{self, GitPanel, PanelEvent},
    git_watcher::{git_probe_non_git_projects, git_sync_watchers, WatchedProjectInput},
    host::{async_runtime, new_id, HostEvent, Services},
    messaging::LaunchRequest,
    modals::{AgentHooks, CreateWorktree, EmojiPicker, Modal, RemoveWorktree, Shortcuts, Themes},
    notifications::{self, Cooldown},
    persist::{self, Saver},
    pty_host::RunningTerminal,
    session::GridSize,
    shortcuts::{self, Keybindings},
    sidebar::SidebarEdge,
    store::{PersistedState, PersistedTab, Project},
    text_field::{FieldEvent, TextField},
    theme, ui,
    view::{TabEvent, TerminalView},
};
use futures::{channel::mpsc::UnboundedReceiver, StreamExt};
use gpui::{
    deferred, div, prelude::*, px, rgb, AnyElement, App, Context, Div, DragMoveEvent, Entity,
    FocusHandle, Focusable, KeyDownEvent, PathPromptOptions, Pixels, Point, ScrollHandle,
    SharedString, Stateful, StyleRefinement, Subscription, SystemNotification, Task, WeakEntity,
    Window,
};
use std::{
    collections::{HashMap, HashSet},
    path::PathBuf,
    sync::{
        atomic::{AtomicUsize, Ordering},
        Arc,
    },
    time::{Duration, Instant},
};

pub const DEFAULT_FONT_SIZE: f32 = 13.;
pub const DEFAULT_SIDEBAR: f32 = 256.;
const SIDEBAR_RANGE: (f32, f32) = (210., 520.);
const ACTIVITY_BAR: f32 = 48.;
/// The minimal layout's title bar, its row of tabs over the terminal, the bar under the
/// terminal, and the space around the card that holds both.
pub const TITLE_BAR: f32 = 40.;
pub const HEADER: f32 = 46.;
pub const BAR: f32 = 34.;
pub const CARD_MARGIN: f32 = 16.;
/// A worktree's changes are read again after this long, at the next chance.
const CHANGES_STALE: Duration = Duration::from_secs(2);
/// How long the terminal on screen stays quiet before its changes are read.
const CHANGES_QUIET: Duration = Duration::from_millis(800);
/// Workspaces the back button remembers.
const HISTORY: usize = 50;
const TOAST: Duration = Duration::from_millis(3500);
const HINT: Duration = Duration::from_millis(2200);
const SAVE_DELAY: Duration = Duration::from_millis(150);
const FONTS: &[&str] = &[
    "JetBrains Mono",
    "SF Mono",
    "Fira Code",
    "Menlo",
    "Monaco",
    "Cascadia Mono",
    "Consolas",
    "DejaVu Sans Mono",
];

/// The open tabs of one project folder or worktree.
#[derive(Default)]
pub struct Space {
    pub tabs: Vec<Entity<TerminalView>>,
    pub active: usize,
}

/// A tab requested on the command line.
pub struct TabSpec {
    pub cwd: PathBuf,
    pub prefill: Option<String>,
}

/// The most urgent agent among some tabs, and how many tabs share its status.
pub struct Summary {
    pub state: AgentState,
    pub count: usize,
}

/// A tab being renamed in place.
pub struct Rename {
    pub tab: usize,
    pub field: Entity<TextField>,
    _watch: [Subscription; 2],
}

/// A part of the window that repaints only when the workspace changes, so terminal output
/// never costs a sidebar layout.
struct Pane {
    workspace: WeakEntity<Workspace>,
    render: fn(&mut Workspace, &mut Window, &mut Context<Workspace>) -> AnyElement,
}

/// Pane renders so far, to check that the caching holds.
pub static PANE_RENDERS: AtomicUsize = AtomicUsize::new(0);

impl Render for Pane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        PANE_RENDERS.fetch_add(1, Ordering::Relaxed);
        let content = self
            .workspace
            .update(cx, |workspace, cx| (self.render)(workspace, window, cx));
        div().size_full().children(content.ok())
    }
}

/// How the window is laid out. Both have the same features.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Layout {
    /// Title bar, activity bar, explorer, tab bar and status bar.
    #[default]
    Classic,
    /// A title bar with back and forward, an explorer of rounded rows, a header with the
    /// tabs over the terminal, and the review across the whole window.
    Minimal,
}

impl Layout {
    pub const ALL: [Layout; 2] = [Layout::Classic, Layout::Minimal];

    pub fn id(self) -> &'static str {
        match self {
            Layout::Classic => "classic",
            Layout::Minimal => "minimal",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Layout::Classic => "Classic",
            Layout::Minimal => "Minimal",
        }
    }

    pub fn from_id(id: Option<&str>) -> Self {
        Self::ALL
            .into_iter()
            .find(|layout| Some(layout.id()) == id)
            .unwrap_or_default()
    }
}

/// The parts of the window that redraw on their own. Only the layout in use has them.
enum Panes {
    Classic {
        title: Entity<Pane>,
        activity: Entity<Pane>,
        sidebar: Entity<Pane>,
        tabs: Entity<Pane>,
        status: Entity<Pane>,
    },
    Minimal {
        title: Entity<Pane>,
        sidebar: Entity<Pane>,
        header: Entity<Pane>,
        bar: Entity<Pane>,
    },
}

impl Panes {
    fn new(layout: Layout, cx: &mut Context<Workspace>) -> Self {
        let workspace = cx.entity();
        let mut pane = |render| {
            let workspace = workspace.clone();
            cx.new(|cx| {
                cx.observe(&workspace, |_, _, cx| cx.notify()).detach();
                Pane {
                    workspace: workspace.downgrade(),
                    render,
                }
            })
        };
        match layout {
            Layout::Classic => Panes::Classic {
                title: pane(Workspace::render_title),
                activity: pane(Workspace::render_activity),
                sidebar: pane(Workspace::render_sidebar),
                tabs: pane(Workspace::render_tabs),
                status: pane(Workspace::render_status),
            },
            Layout::Minimal => Panes::Minimal {
                title: pane(Workspace::render_minimal_title),
                sidebar: pane(Workspace::render_minimal_sidebar),
                header: pane(Workspace::render_minimal_header),
                bar: pane(Workspace::render_minimal_bar),
            },
        }
    }

    /// The panes that show every agent's spinner, then the one with the open tabs only.
    fn spinning(&self) -> ([&Entity<Pane>; 2], &Entity<Pane>) {
        match self {
            Panes::Classic {
                sidebar,
                tabs,
                status,
                ..
            } => ([sidebar, status], tabs),
            Panes::Minimal {
                title,
                sidebar,
                header,
                ..
            } => ([title, sidebar], header),
        }
    }
}

pub struct Workspace {
    pub services: Arc<Services>,
    pub projects: Vec<Project>,
    /// Ids of the projects the explorer shows; empty shows all.
    pub filter: Vec<String>,
    /// By project id, like the maps below.
    pub repos: HashMap<String, RepoInfo>,
    pub collapsed: HashSet<String>,
    /// The workspace each project goes back to.
    last_space: HashMap<String, String>,
    /// Folder of the workspace on screen; empty before the first one is opened.
    pub current: String,
    pub spaces: HashMap<String, Space>,
    /// Worktrees the app itself is removing, so the watcher's news of it is not news.
    removing: HashSet<String>,
    /// The Git panel, which takes the place of the terminal to review changes.
    pub git: Option<Entity<GitPanel>>,
    /// Files marked as reviewed, by repository and path, with the changes they had then
    /// once those were read.
    pub reviewed: HashMap<String, HashMap<String, Option<u64>>>,
    /// Diffs side by side rather than in one column, where there is room.
    pub split_diff: bool,
    /// Review comments waiting to go to an agent, by repository.
    pub comments: HashMap<String, Vec<Comment>>,
    pub modal: Option<Modal>,
    pub project_filter: Option<Entity<ProjectFilter>>,
    /// The "..." menu of a project, and where it was opened.
    pub project_menu: Option<(String, Point<Pixels>)>,
    pub rename: Option<Rename>,
    pub toast: Option<(SharedString, Task<()>)>,
    pub shortcut_hint: Option<(&'static str, String, Task<()>)>,
    pub keybindings: Keybindings,
    pub shortcut_hints: bool,
    pub notifications: bool,
    cooldown: Cooldown,
    pub family: SharedString,
    pub font_size: f32,
    pub sidebar_open: bool,
    sidebar_width: f32,
    pub section_open: bool,
    pub comfortable: bool,
    pub layout: Layout,
    /// Workspaces shown before and after the current one, for back and forward.
    back: Vec<String>,
    forward: Vec<String>,
    navigating: bool,
    pub sidebar_scroll: ScrollHandle,
    pub tabs_scroll: ScrollHandle,
    /// The explorer should scroll to the current workspace.
    pub reveal: bool,
    /// Width left for the terminal or the Git panel.
    pub content_width: f32,
    focus: FocusHandle,
    window_active: bool,
    spinning: bool,
    /// What the current worktree has changed, for the minimal layout's bar, and when it
    /// was read. Read when it is looked at, never on a timer.
    pub changes: Option<(String, WorktreeChanges)>,
    changes_read: Option<(String, Instant)>,
    changes_task: Option<Task<()>>,
    changes_quiet: Option<Task<()>>,
    /// The title bar is held down, and moving the mouse will drag the window.
    pub title_pressed: bool,
    saver: Arc<Saver>,
    /// What was last handed to `saver`.
    saved: String,
    /// A write is due.
    saving: bool,
    panes: Panes,
}

impl Workspace {
    /// Opens the projects in `state` and one tab per spec, showing the first. Without specs,
    /// returns to the last workspace. A shell starts when its tab is first shown.
    pub fn new(
        (services, events): (Arc<Services>, UnboundedReceiver<HostEvent>),
        state: PersistedState,
        specs: Vec<TabSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::set_by_id(
            state.theme.as_deref().unwrap_or_default(),
            state.terminal_default_theme,
        );
        let keybindings = shortcuts::sanitize(&state.keybindings);
        commands::bind(&keybindings, cx);
        let installed = cx.text_system().all_font_names();
        let family = FONTS
            .iter()
            .find(|font| installed.iter().any(|name| name == *font))
            .unwrap_or(&"Menlo");
        let layout = Layout::from_id(state.layout.as_deref());
        let panes = Panes::new(layout, cx);
        let mut filter = state.project_filter_ids;
        filter.retain(|id| state.projects.iter().any(|project| project.id == *id));
        let data = services.app.data_dir().to_path_buf();
        let mut this = Self {
            services,
            projects: state.projects,
            filter,
            repos: HashMap::new(),
            collapsed: HashSet::new(),
            last_space: HashMap::new(),
            current: String::new(),
            spaces: HashMap::new(),
            removing: HashSet::new(),
            git: None,
            reviewed: HashMap::new(),
            split_diff: true,
            comments: HashMap::new(),
            modal: None,
            project_filter: None,
            project_menu: None,
            rename: None,
            toast: None,
            shortcut_hint: None,
            keybindings,
            shortcut_hints: state.shortcut_hints.unwrap_or(true),
            notifications: state.agent_notifications.unwrap_or(true),
            cooldown: Cooldown::default(),
            family: SharedString::from(*family),
            font_size: clamp_font(
                state
                    .terminal_font_size
                    .map_or(DEFAULT_FONT_SIZE, f32::from),
            ),
            sidebar_open: !state.sidebar_collapsed,
            sidebar_width: clamp_sidebar(state.sidebar_width.map_or(DEFAULT_SIDEBAR, f32::from)),
            section_open: true,
            back: Vec::new(),
            forward: Vec::new(),
            navigating: false,
            comfortable: state.sidebar_density.as_deref() == Some("comfortable"),
            layout,
            sidebar_scroll: ScrollHandle::new(),
            tabs_scroll: ScrollHandle::new(),
            reveal: true,
            content_width: 0.,
            focus: cx.focus_handle(),
            window_active: window.is_window_active(),
            spinning: false,
            changes: None,
            changes_read: None,
            changes_task: None,
            changes_quiet: None,
            title_pressed: false,
            saver: Arc::new(Saver::new(&data)),
            saved: String::new(),
            saving: false,
            panes,
        };

        let mut shown = HashMap::new();
        let running = this.services.left_running();
        for (terminal, saved) in restore_order(state.terminal_tabs, running) {
            let path = terminal.workspace.clone();
            let tab = this.add_tab(&path, window, cx);
            let space = this.spaces.get_mut(&path).unwrap();
            let active = saved.as_ref().is_some_and(|saved| saved.active);
            // `add_tab` shows the tab it adds; only the saved one should be.
            space.active = match active {
                true => space.tabs.len() - 1,
                false => shown.get(&path).copied().unwrap_or(0),
            };
            shown.insert(path, space.active);
            tab.update(cx, |tab, cx| {
                if let Some(saved) = saved {
                    tab.title = saved.title.into();
                }
                tab.restore(terminal, cx);
            });
        }

        let mut first = None;
        let mut opened = HashMap::new();
        for spec in specs {
            let path = persist::canonical(&spec.cwd)
                .unwrap_or_else(|| spec.cwd.to_string_lossy().into_owned());
            let tab = this.add_tab(&path, window, cx);
            tab.update(cx, |tab, _| tab.prefill = spec.prefill);
            let space = this.spaces.get_mut(&path).unwrap();
            space.active = *opened.entry(path.clone()).or_insert(space.tabs.len() - 1);
            first.get_or_insert(path);
        }
        let first = first
            .or(state.last_workspace_path)
            .or(this.projects.first().map(|p| p.path.clone()));
        match first {
            Some(path) => this.select(&path, window, cx),
            None => this.sync(window, cx),
        }
        this.inspect_all(window, cx);
        this.sync_watchers();
        this.spin(cx);
        this.listen(events, window, cx);

        cx.observe_window_activation(window, |this, window, cx| {
            this.window_active = window.is_window_active();
            if this.window_active {
                this.probe_folders();
                this.spin(cx);
                this.read_changes(true, cx);
            }
        })
        .detach();
        this.saved = this.snapshot(cx);
        cx.observe_self(Self::save).detach();
        cx.on_release(|this, _| this.leave()).detach();
        cx.on_app_quit(|this, _| {
            this.leave();
            async {}
        })
        .detach();
        this
    }

    /// News from the agent hooks and the Git watcher.
    fn listen(
        &self,
        mut events: UnboundedReceiver<HostEvent>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                let alive = this.update_in(cx, |this, window, cx| match event {
                    HostEvent::Agent(event) => {
                        if let Some((path, _, tab)) = this.find_tab(&event.tab_id, cx) {
                            tab.update(cx, |tab, cx| tab.on_hook(&event, cx));
                            // Files change while an agent works: read them when it stops,
                            // not at each tool call.
                            let stopped = event.status != AgentStatus::Working;
                            if stopped && path == this.current {
                                this.read_changes(true, cx);
                            }
                        }
                    }
                    HostEvent::Launch(launch) => this.launch(launch, window, cx),
                    HostEvent::Repo(news) => {
                        this.apply_repo(&news.project_id, news.repo_info, window, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        })
        .detach();
        let this = cx.weak_entity();
        let window = window.window_handle();
        cx.on_system_notification_response(move |response, cx| {
            let this = this.clone();
            let _ = window.update(cx, |_, window, cx| {
                window.activate_window();
                let _ = this.update(cx, |this, cx| this.show_tab(&response.tag, window, cx));
            });
        });
    }

    /// The window is going away. Its hosted terminals keep running.
    fn leave(&self) {
        self.saver.write();
        self.services.hooks.shutdown();
    }

    /// The tabs to bring back, for terminals that outlive the app.
    fn saved_tabs(&self, cx: &App) -> Vec<PersistedTab> {
        if !self.services.pty_host.is_detached() {
            return Vec::new();
        }
        let mut spaces: Vec<_> = self.spaces.iter().collect();
        spaces.sort_by_key(|(path, _)| *path);
        let tabs = spaces.into_iter().flat_map(|(path, space)| {
            space.tabs.iter().enumerate().filter_map(|(ix, tab)| {
                let tab = tab.read(cx);
                tab.exit.is_none().then(|| PersistedTab {
                    id: tab.id.clone(),
                    workspace_path: path.clone(),
                    title: tab.title.to_string(),
                    active: ix == space.active,
                })
            })
        });
        tabs.collect()
    }

    fn snapshot(&self, cx: &App) -> String {
        let not_default = |value: f32, default: f32| (value != default).then_some(value);
        let state = PersistedState {
            projects: self.projects.clone(),
            last_workspace_path: (!self.current.is_empty()).then(|| self.current.clone()),
            theme: Some(theme::active().id.into()),
            terminal_default_theme: theme::native_terminal(),
            project_filter_ids: self.filter.clone(),
            terminal_font_size: not_default(self.font_size, DEFAULT_FONT_SIZE).map(|v| v as u8),
            sidebar_width: not_default(self.sidebar_width, DEFAULT_SIDEBAR).map(|v| v as u16),
            sidebar_collapsed: !self.sidebar_open,
            sidebar_density: self.comfortable.then(|| "comfortable".into()),
            agent_notifications: (!self.notifications).then_some(false),
            keybindings: self.keybindings.clone(),
            shortcut_hints: (!self.shortcut_hints).then_some(false),
            layout: (self.layout != Layout::Classic).then(|| self.layout.id().into()),
            terminal_tabs: self.saved_tabs(cx),
        };
        serde_json::to_string_pretty(&state).expect("plain data")
    }

    /// Switches the layout; only the new one's panes are kept.
    pub fn set_layout(&mut self, layout: Layout, cx: &mut Context<Self>) {
        if self.layout != layout {
            self.layout = layout;
            self.panes = Panes::new(layout, cx);
            self.read_changes(true, cx);
            cx.notify();
        }
    }

    /// Runs after every change; most do not touch what is saved.
    fn save(&mut self, cx: &mut Context<Self>) {
        let state = self.snapshot(cx);
        if state == self.saved {
            return;
        }
        self.saver.queue(state.clone());
        self.saved = state;
        if !std::mem::replace(&mut self.saving, true) {
            let saver = Arc::clone(&self.saver);
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(SAVE_DELAY).await;
                let _ = this.update(cx, |this, _| this.saving = false);
                cx.background_spawn(async move { saver.write() }).await;
            })
            .detach();
        }
    }

    pub fn active_tab(&self) -> Option<&Entity<TerminalView>> {
        let space = self.spaces.get(&self.current)?;
        space.tabs.get(space.active)
    }

    /// Where review comments go: the tab of the open worktree that last heard from an agent,
    /// else the tab last shown. With the agent's name, or the tab's when none is known.
    pub fn agent_target(&self, cx: &App) -> Option<(usize, SharedString)> {
        self.comment_target(cx).map(|(ix, name, _)| (ix, name))
    }

    /// Also tells whether an agent was heard from there.
    fn comment_target(&self, cx: &App) -> Option<(usize, SharedString, bool)> {
        let space = self.spaces.get(&self.current)?;
        let agents = space.tabs.iter().enumerate().filter_map(|(ix, tab)| {
            let tab = tab.read(cx);
            let (name, at) = tab.agent.seen().filter(|_| tab.exit.is_none())?;
            let name = name.map_or_else(|| tab.label(), |name| name.to_string().into());
            Some((at, ix, name))
        });
        match agents.max_by_key(|(at, ..)| *at) {
            Some((_, ix, name)) => Some((ix, name, true)),
            None => {
                let tab = space.tabs.get(space.active)?;
                Some((space.active, tab.read(cx).label(), false))
            }
        }
    }

    /// Shows the agent's tab with `text` typed into it, not submitted: the user sends it.
    /// A program that would run each pasted line as it comes gets nothing.
    pub fn send_to_agent(
        &mut self,
        text: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Result<String, SharedString> {
        let target = self.comment_target(cx);
        let space = self.spaces.get(&self.current);
        let found = target
            .and_then(|(ix, name, agent)| Some((ix, name, agent, space?.tabs.get(ix)?.clone())));
        let Some((ix, name, agent, tab)) = found else {
            return Err("Open a terminal to send the comments to.".into());
        };
        if !tab.read(cx).accepts_paste() {
            return Err(format!(
                "{name} would run each line as a command. Start the agent there first."
            )
            .into());
        }
        tab.update(cx, |tab, cx| tab.paste(text, cx));
        self.activate(ix, window, cx);
        Ok(match agent {
            true => format!("into {name}. Press Enter there to send."),
            false => format!("into {name}."),
        })
    }

    fn find_tab(&self, id: &str, cx: &App) -> Option<(String, usize, Entity<TerminalView>)> {
        self.spaces.iter().find_map(|(path, space)| {
            let index = space.tabs.iter().position(|tab| tab.read(cx).id == id)?;
            Some((path.clone(), index, space.tabs[index].clone()))
        })
    }

    pub fn project(&self, id: &str) -> Option<&Project> {
        self.projects.iter().find(|project| project.id == id)
    }

    /// What the filter lets through; a filter that matches nothing hides nothing.
    pub fn visible_projects(&self) -> Vec<&Project> {
        let shown: Vec<_> = self
            .projects
            .iter()
            .filter(|p| self.filter.contains(&p.id))
            .collect();
        if shown.is_empty() {
            self.projects.iter().collect()
        } else {
            shown
        }
    }

    /// The worktrees of a project other than its own folder.
    pub fn extra_worktrees(&self, project: &Project) -> Vec<&WorktreeInfo> {
        let worktrees = self.repos.get(&project.id).map(|repo| &repo.worktrees);
        let worktrees = worktrees.into_iter().flatten();
        worktrees
            .filter(|w| !w.is_main && w.path != project.path)
            .collect()
    }

    /// Workspaces of a project: its folder, then its other worktrees.
    fn project_spaces(&self, project: &Project) -> Vec<String> {
        let extra = self.extra_worktrees(project);
        let extra = extra.into_iter().map(|w| w.path.clone());
        std::iter::once(project.path.clone()).chain(extra).collect()
    }

    fn owner(&self, path: &str) -> Option<&Project> {
        self.projects.iter().find(|project| {
            project.path == path || self.extra_worktrees(project).iter().any(|w| w.path == path)
        })
    }

    pub fn current_project(&self) -> Option<&Project> {
        self.owner(&self.current)
    }

    /// Name shown for the current workspace, `None` before the first one is opened.
    pub fn current_name(&self) -> Option<String> {
        match self.current_project() {
            Some(project) => Some(project.name.clone()),
            None if self.current.is_empty() => None,
            None => Some(persist::base_name(&self.current).into()),
        }
    }

    pub fn is_git(&self) -> bool {
        let repo = self.current_project().and_then(|p| self.repos.get(&p.id));
        repo.is_some_and(|repo| repo.is_git_repo)
    }

    /// Branch on screen, or the commit of a detached worktree.
    pub fn current_branch(&self) -> Option<String> {
        let project = self.current_project()?;
        let repo = self.repos.get(&project.id)?;
        if project.path == self.current {
            return repo.current_branch.clone();
        }
        let worktree = repo.worktrees.iter().find(|w| w.path == self.current)?;
        let detached = worktree.is_detached.then(|| worktree.head.clone());
        worktree.branch.clone().or(detached)
    }

    pub fn summary<'a>(&self, paths: impl Iterator<Item = &'a str>, cx: &App) -> Option<Summary> {
        let mut best: Option<(&AgentState, _, usize)> = None;
        for tab in paths
            .filter_map(|path| self.spaces.get(path))
            .flat_map(|s| &s.tabs)
        {
            let agent = &tab.read(cx).agent;
            let Some(state) = agent.state() else { continue };
            let since = agent.since();
            best = Some(match best {
                Some((top, at, count)) if top.status == state.status => {
                    let (top, at) = if since > at {
                        (state, since)
                    } else {
                        (top, at)
                    };
                    (top, at, count + 1)
                }
                Some(top) if urgency(top.0.status) > urgency(state.status) => top,
                _ => (state, since, 1),
            });
        }
        best.map(|(state, _, count)| Summary {
            state: state.clone(),
            count,
        })
    }

    /// The summary of every open tab.
    pub fn overall(&self, cx: &App) -> Option<Summary> {
        self.summary(self.spaces.keys().map(String::as_str), cx)
    }

    /// Whether something on top owns the keyboard.
    fn busy(&self) -> bool {
        self.modal.is_some() || self.project_filter.is_some() || self.rename.is_some()
    }

    /// Applies what is on screen to the tabs (hidden ones never repaint) and to the focus.
    /// Reads the current worktree's changes in the background, for the minimal layout's
    /// bar. Without `force`, a recent reading of the same worktree is kept.
    pub fn read_changes(&mut self, force: bool, cx: &mut Context<Self>) {
        if self.layout != Layout::Minimal || self.current.is_empty() || !self.is_git() {
            return;
        }
        let path = self.current.clone();
        let fresh = self
            .changes_read
            .as_ref()
            .is_some_and(|(read, at)| *read == path && at.elapsed() < CHANGES_STALE);
        if fresh && !force {
            return;
        }
        self.changes_read = Some((path.clone(), Instant::now()));
        self.changes_task = Some(cx.spawn(async move |this, cx| {
            let read = git::changes::git_worktree_changes(path.clone()).await;
            let _ = this.update(cx, |this, cx| {
                this.changes_task = None;
                let news = read.ok().map(|changes| (path, changes));
                if news.is_some() && this.changes != news {
                    this.changes = news;
                    cx.notify();
                }
            });
        }));
    }

    /// Reads the changes once the terminal on screen has been quiet a moment: a shell
    /// command, or an editor saving, may have changed files.
    fn changes_after_output(&mut self, cx: &mut Context<Self>) {
        if self.layout != Layout::Minimal {
            return;
        }
        self.changes_quiet = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(CHANGES_QUIET).await;
            let _ = this.update(cx, |this, cx| {
                this.changes_quiet = None;
                this.read_changes(true, cx);
            });
        }));
    }

    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.read_changes(false, cx);
        for (path, space) in &self.spaces {
            for (ix, tab) in space.tabs.iter().enumerate() {
                let visible = self.git.is_none() && *path == self.current && ix == space.active;
                tab.update(cx, |tab, cx| tab.set_visible(visible, cx));
            }
        }
        if !self.busy() {
            let focus = match (&self.git, self.active_tab()) {
                (Some(panel), _) => panel.read(cx).focus_now(),
                (None, Some(tab)) => tab.read(cx).focus.clone(),
                _ => self.focus.clone(),
            };
            window.focus(&focus, cx);
        }
        cx.notify();
    }

    fn add_tab(
        &mut self,
        path: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<TerminalView> {
        let count = self.spaces.get(path).map_or(0, |space| space.tabs.len());
        let title = format!("Terminal {}", count + 1);
        let (family, font_size) = (self.family.clone(), px(self.font_size));
        let services = Arc::clone(&self.services);
        let tab = cx.new(|cx| {
            TerminalView::new(path.into(), title.into(), family, font_size, services, cx)
        });
        cx.subscribe_in(&tab, window, |this, tab, event, window, cx| {
            match event {
                // Nothing to draw: a command may have changed files.
                TabEvent::Output => return this.changes_after_output(cx),
                TabEvent::Agent(before) => {
                    this.announce(tab, before.as_ref(), window, cx);
                    this.spin(cx);
                }
                TabEvent::Exited | TabEvent::Restarted | TabEvent::Renamed => {}
            }
            cx.notify();
        })
        .detach();
        let space = self.spaces.entry(path.to_string()).or_default();
        space.tabs.push(tab.clone());
        space.active = space.tabs.len() - 1;
        self.tabs_scroll.scroll_to_item(space.active);
        tab
    }

    /// An agent's `orca-lite-msg send` or `open` asked for another agent: adds its project
    /// if needed and starts it in a new tab, in the background.
    fn launch(&mut self, launch: LaunchRequest, window: &mut Window, cx: &mut Context<Self>) {
        let path = launch.workspace_path.clone();
        cx.spawn_in(window, async move |this, cx| {
            // A worktree's project is its main checkout.
            let info = git::git_inspect_repo(path.clone()).await.ok();
            let main = info
                .filter(|info| info.is_git_repo)
                .and_then(|info| info.worktrees.into_iter().find(|w| w.is_main))
                .map_or(path, |w| w.path);
            let _ = this.update_in(cx, |this, window, cx| {
                this.open_launched(launch, main, window, cx)
            });
        })
        .detach();
    }

    fn open_launched(
        &mut self,
        launch: LaunchRequest,
        main: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = launch.workspace_path;
        if self.owner(&path).is_none() && !self.projects.iter().any(|p| p.path == main) {
            let project = new_project(main.clone());
            let id = project.id.clone();
            self.projects.push(project);
            self.sync_watchers();
            self.refresh_project(&id, window, cx);
        }
        let owner = self
            .owner(&path)
            .or_else(|| self.projects.iter().find(|p| p.path == main));
        if let Some(id) = owner.map(|p| p.id.clone()) {
            if !self.filter.is_empty() && !self.filter.contains(&id) {
                self.filter.push(id);
            }
        }
        // The tab stays in the background: what is on screen keeps the focus.
        let shown = self.spaces.get(&path).map(|space| space.active);
        let size = self
            .active_tab()
            .and_then(|tab| tab.read(cx).geometry.grid_size());
        let size = size.unwrap_or(GridSize {
            cols: 100,
            rows: 30,
            cell_width: 8,
            cell_height: 17,
        });
        let title = match launch.title.is_empty() {
            true => launch.agent_name.to_string(),
            false => launch.title,
        };
        let tab = self.add_tab(&path, window, cx);
        if let (Some(shown), Some(space)) = (shown, self.spaces.get_mut(&path)) {
            space.active = shown;
        }
        tab.update(cx, |tab, cx| {
            tab.id = launch.tab_id;
            tab.title = title.clone().into();
            tab.prefill = Some(format!("{}\r", launch.command));
            tab.start(size, cx);
        });
        let text = format!(
            "{title} opened in a new tab for a message from {}.",
            launch.sender
        );
        self.show_toast(text, cx);
        self.sync(window, cx);
    }

    /// Desktop notification for an agent that needs its user, unless its tab is in view.
    fn announce(
        &mut self,
        tab: &Entity<TerminalView>,
        before: Option<&AgentState>,
        window: &Window,
        cx: &App,
    ) {
        let before = before.map_or(AgentStatus::Idle, |state| state.status);
        let view = tab.read(cx);
        let Some(state) = view.agent.state() else {
            return;
        };
        let in_view = window.is_window_active() && self.active_tab() == Some(tab);
        if !self.notifications || in_view || !notifications::announces(before, state.status) {
            return;
        }
        if !self.cooldown.allows(&view.id, state.status) {
            return;
        }
        let path = view.cwd.to_string_lossy();
        let name = match self.owner(&path) {
            Some(project) => {
                let extra = self.extra_worktrees(project);
                let worktree = extra.into_iter().find(|w| w.path == path);
                match worktree.and_then(|w| w.branch.as_ref()) {
                    Some(branch) => format!("{} ({branch})", project.name),
                    None => project.name.clone(),
                }
            }
            None => persist::base_name(&path).into(),
        };
        let body = notifications::body(&name, &view.label(), state.message.as_deref());
        cx.show_system_notification(SystemNotification {
            // Clicking it comes back with this tag.
            tag: view.id.clone().into(),
            title: notifications::title(state).into(),
            body: body.into(),
            actions: Vec::new(),
        });
    }

    fn should_spin(&self, cx: &App) -> bool {
        // Each open tab has its own spinner; elsewhere, only the most urgent agent shows.
        let working = |path: &String| {
            self.summary(std::iter::once(path.as_str()), cx)
                .is_some_and(|summary| summary.state.status == AgentStatus::Working)
        };
        self.window_active
            && (self.is_working(&self.current, cx) || self.spaces.keys().any(working))
    }

    fn is_working(&self, path: &str, cx: &App) -> bool {
        self.spaces.get(path).is_some_and(|space| {
            let mut tabs = space.tabs.iter();
            tabs.any(|tab| tab.read(cx).agent.status() == AgentStatus::Working)
        })
    }

    /// Turns the spinners while an agent works and someone may be looking.
    fn spin(&mut self, cx: &mut Context<Self>) {
        if self.spinning || !self.should_spin(cx) {
            return;
        }
        self.spinning = true;
        cx.spawn(async move |this, cx| loop {
            cx.background_executor().timer(ui::until_spin()).await;
            let spinning = this.update(cx, |this, cx| {
                this.spinning = this.should_spin(cx);
                let (everywhere, tabs) = this.panes.spinning();
                // Unless it just stopped there: then the last spinner has to go away.
                let here = this.is_working(&this.current, cx) || !this.spinning;
                for pane in everywhere.into_iter().chain(here.then_some(tabs)) {
                    pane.update(cx, |_, cx| cx.notify());
                }
                this.spinning
            });
            if !spinning.unwrap_or(false) {
                break;
            }
        })
        .detach();
    }

    pub fn open_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.is_empty() {
            return;
        }
        self.git = None;
        self.add_tab(&self.current.clone(), window, cx);
        self.sync(window, cx);
    }

    pub fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.spaces.get_mut(&self.current) else {
            return;
        };
        if index >= space.tabs.len() {
            return;
        }
        let closed = space.tabs.remove(index);
        closed.read(cx).close();
        if index < space.active {
            space.active -= 1;
        }
        space.active = space.active.min(space.tabs.len().saturating_sub(1));
        self.rename = None;
        self.sync(window, cx);
    }

    /// Shows a tab. Choosing the one already shown dismisses its "done" badge; coming from
    /// another keeps it, as news.
    pub fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.git = None;
        if let Some(space) = self.spaces.get_mut(&self.current) {
            if index < space.tabs.len() {
                if space.active == index {
                    space.tabs[index].update(cx, |tab, cx| tab.dismiss_done(cx));
                }
                space.active = index;
                self.tabs_scroll.scroll_to_item(index);
            }
        }
        self.sync(window, cx);
    }

    fn cycle_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let space = self.spaces.get(&self.current);
        let next = space.and_then(|s| cycle(Some(s.active), delta, s.tabs.len()));
        if let Some(next) = next {
            self.activate(next, window, cx);
        }
    }

    /// Shows the tab a notification was about.
    fn show_tab(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((path, index, _)) = self.find_tab(id, cx) {
            self.spaces.get_mut(&path).unwrap().active = index;
            self.git = None;
            self.select(&path, window, cx);
        }
    }

    pub fn start_rename(&mut self, tab: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(view) = self.spaces.get(&self.current).and_then(|s| s.tabs.get(tab)) else {
            return;
        };
        let title = view.read(cx).label();
        let field = cx.new(|cx| {
            let mut field = TextField::new("", cx);
            field.set_text(title, cx);
            field.select_all(cx);
            field
        });
        let focus = field.read(cx).focus.clone();
        let watch = [
            cx.subscribe_in(&field, window, |this, _, event, window, cx| {
                if matches!(event, FieldEvent::Submit) {
                    this.finish_rename(true, window, cx);
                }
            }),
            cx.on_blur(&focus, window, |this, window, cx| {
                this.finish_rename(true, window, cx)
            }),
        ];
        self.rename = Some(Rename {
            tab,
            field,
            _watch: watch,
        });
        window.focus(&focus, cx);
        cx.notify();
    }

    pub fn finish_rename(&mut self, keep: bool, window: &mut Window, cx: &mut Context<Self>) {
        let Some(rename) = self.rename.take() else {
            return;
        };
        let title = rename.field.read(cx).text().trim().to_string();
        let tab = self.spaces.get(&self.current).map(|s| &s.tabs);
        if let Some(tab) = tab.and_then(|tabs| tabs.get(rename.tab)) {
            // Left as it was, the name still follows what the agent works on.
            if keep && !title.is_empty() && title != tab.read(cx).label().as_ref() {
                tab.update(cx, |tab, _| tab.rename(title.into()));
            }
        }
        self.sync(window, cx);
    }

    /// Shows a project folder or worktree, opening its first tab when it has none.
    pub fn select(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(owner) = self.owner(path).map(|project| project.id.clone()) {
            self.last_space.insert(owner, path.to_string());
        }
        let moved = self.current != path;
        if moved && !self.current.is_empty() && !self.navigating {
            self.back.push(self.current.clone());
            if self.back.len() > HISTORY {
                self.back.remove(0);
            }
            self.forward.clear();
        }
        self.current = path.to_string();
        self.reveal |= moved;
        if moved {
            self.rename = None;
            if self.git.is_some() {
                self.open_git(window, cx);
            }
        }
        if self.active_tab().is_none() {
            self.add_tab(path, window, cx);
        }
        self.sync(window, cx);
    }

    /// Whether the back (or forward) button has somewhere to go.
    pub fn can_navigate(&self, forward: bool) -> bool {
        !if forward { &self.forward } else { &self.back }.is_empty()
    }

    /// Back or forward through the workspaces shown, skipping any closed since.
    pub fn navigate(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
        loop {
            let stack = if forward {
                &mut self.forward
            } else {
                &mut self.back
            };
            let Some(path) = stack.pop() else {
                return cx.notify();
            };
            if path == self.current || self.owner(&path).is_none() {
                continue;
            }
            let current = self.current.clone();
            if forward {
                self.back.push(current);
            } else {
                self.forward.push(current);
            }
            self.navigating = true;
            self.select(&path, window, cx);
            self.navigating = false;
            return;
        }
    }

    /// `select`, from a click in the explorer: teaches the shortcut that does the same.
    pub fn select_by_click(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.current != path {
            let project = self.current_project();
            let spaces = project.map_or(Vec::new(), |p| self.project_spaces(p));
            if spaces.iter().any(|space| space == path) {
                self.hint("worktreeNav", cx);
            } else if self.visible_projects().len() > 1 {
                self.hint("projectNav", cx);
            }
        }
        self.select(path, window, cx);
    }

    fn cycle_worktree(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.current_project() else {
            return;
        };
        let (id, spaces) = (project.id.clone(), self.project_spaces(project));
        let at = spaces.iter().position(|path| *path == self.current);
        if let Some(next) = cycle(at, delta, spaces.len()) {
            self.collapsed.remove(&id);
            self.select(&spaces[next], window, cx);
        }
    }

    fn cycle_project(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current_project().map(|p| p.id.clone());
        let visible = self.visible_projects();
        let at = visible.iter().position(|p| Some(&p.id) == current.as_ref());
        let Some(next) = cycle(at, delta, visible.len()) else {
            return;
        };
        let next = visible[next];
        let remembered = self.last_space.get(&next.id);
        let path = remembered
            .filter(|path| self.project_spaces(next).contains(path))
            .unwrap_or(&next.path)
            .clone();
        self.select(&path, window, cx);
    }

    pub fn zoom(&mut self, font_size: f32, cx: &mut Context<Self>) {
        self.font_size = clamp_font(font_size);
        for tab in self.spaces.values().flat_map(|space| &space.tabs) {
            tab.update(cx, |tab, cx| {
                tab.font_size = px(self.font_size);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn inspect(&self, ids: Vec<String>, window: &mut Window, cx: &mut Context<Self>) {
        let projects: Vec<_> = ids
            .into_iter()
            .filter_map(|id| Some((self.project(&id)?.path.clone(), id)))
            .collect();
        cx.spawn_in(window, async move |this, cx| {
            let infos = projects
                .into_iter()
                .map(|(path, id)| async { (id, git::git_inspect_repo(path).await) });
            let infos = futures::future::join_all(infos).await;
            let _ = this.update_in(cx, |this, window, cx| {
                for (id, info) in infos {
                    match info {
                        Ok(info) => this.apply_repo(&id, info, window, cx),
                        Err(error) => eprintln!("{error}"),
                    }
                }
                this.adopt_folders(window, cx);
            });
        })
        .detach();
    }

    fn inspect_all(&self, window: &mut Window, cx: &mut Context<Self>) {
        let ids = self.projects.iter().map(|p| p.id.clone()).collect();
        self.inspect(ids, window, cx);
    }

    pub fn refresh_project(&self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.inspect(vec![id.to_string()], window, cx);
    }

    /// Takes in a project's Git state, closing what belonged to worktrees deleted elsewhere.
    pub fn apply_repo(
        &mut self,
        id: &str,
        info: RepoInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        // The first reading of the repo is what lets the bar read its changes.
        let ours = self.current_project().is_some_and(|p| p.id == id);
        let before = self.repos.get(id);
        if before == Some(&info) {
            if ours {
                self.read_changes(true, cx);
            }
            return;
        }
        let became_git = info.is_git_repo && before.is_some_and(|before| !before.is_git_repo);
        let kept: HashSet<&str> = if info.is_git_repo {
            info.worktrees.iter().map(|w| w.path.as_str()).collect()
        } else {
            HashSet::new()
        };
        let gone: Vec<WorktreeInfo> = self
            .extra_worktrees(&project)
            .into_iter()
            .filter(|w| !kept.contains(w.path.as_str()) && !self.removing.contains(&w.path))
            .cloned()
            .collect();
        self.repos.insert(id.to_string(), info);
        self.forget_spaces(&project, gone.iter().map(|w| w.path.as_str()), window, cx);
        match &gone[..] {
            [] => {}
            [one] => {
                let name = one.branch.as_deref();
                let name = name.unwrap_or(persist::base_name(&one.path));
                self.show_toast(format!("Worktree \"{name}\" was removed."), cx);
            }
            many => self.show_toast(format!("{} worktrees were removed.", many.len()), cx),
        }
        if became_git {
            self.sync_watchers();
        }
        if self.git.is_some() && !self.is_git() {
            self.git = None;
            self.sync(window, cx);
        }
        if ours {
            self.read_changes(true, cx);
        }
        cx.notify();
    }

    /// Closes the tabs of worktrees that no longer exist, going back to the project.
    fn forget_spaces<'a>(
        &mut self,
        project: &Project,
        paths: impl Iterator<Item = &'a str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            for tab in self.spaces.remove(path).iter().flat_map(|s| &s.tabs) {
                tab.read(cx).close();
            }
            self.last_space.retain(|_, last| last != path);
            if self.current == path {
                self.select(&project.path, window, cx);
            }
        }
    }

    fn watched(&self, wanted: impl Fn(&Project) -> bool) -> Vec<WatchedProjectInput> {
        let projects = self.projects.iter().filter(|project| wanted(project));
        projects
            .map(|project| WatchedProjectInput {
                project_id: project.id.clone(),
                path: project.path.clone(),
            })
            .collect()
    }

    /// Tells the watcher which repositories matter, after the project list changes.
    fn sync_watchers(&self) {
        let (services, projects) = (Arc::clone(&self.services), self.watched(|_| true));
        async_runtime::spawn(async move {
            let synced = git_sync_watchers(projects, &services.watcher).await;
            if let Err(error) = synced {
                eprintln!("{error}");
            }
        });
    }

    /// Plain folders are not watched: a `git init` is noticed on coming back to the window.
    fn probe_folders(&self) {
        let plain = |p: &Project| self.repos.get(&p.id).is_some_and(|repo| !repo.is_git_repo);
        let projects = self.watched(plain);
        if !projects.is_empty() {
            let services = Arc::clone(&self.services);
            async_runtime::spawn(async move {
                let _ = git_probe_non_git_projects(projects, &services.watcher).await;
            });
        }
    }

    /// Folders opened from the command line that no project covers become projects.
    fn adopt_folders(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let strays: Vec<_> = self
            .spaces
            .keys()
            .filter(|path| self.owner(path).is_none())
            .map(|path| new_project(path.clone()))
            .collect();
        if !strays.is_empty() {
            let ids = strays.iter().map(|project| project.id.clone()).collect();
            self.projects.extend(strays);
            self.sync_watchers();
            self.inspect(ids, window, cx);
            cx.notify();
        }
    }

    /// Asks for a folder and opens it.
    pub fn pick_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Open".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let path = cx
                .background_spawn(async move { persist::canonical(&path) })
                .await;
            let _ = this.update_in(cx, |this, window, cx| {
                if let Some(path) = path {
                    this.add_project(path, window, cx);
                }
            });
        })
        .detach();
    }

    pub fn add_project(&mut self, path: String, window: &mut Window, cx: &mut Context<Self>) {
        let known = self.projects.iter().find(|p| p.path == path).cloned();
        let project = known.clone().unwrap_or_else(|| new_project(path));
        if !self.filter.is_empty() && !self.filter.contains(&project.id) {
            self.filter.push(project.id.clone());
        }
        if known.is_some() {
            let text = format!("Project \"{}\" is already in the list.", project.name);
            self.show_toast(text, cx);
        } else {
            self.projects.push(project.clone());
            self.sync_watchers();
            self.refresh_project(&project.id, window, cx);
        }
        self.select(&project.path, window, cx);
    }

    /// Takes a project off the list, closing its tabs. Nothing on disk changes.
    pub fn remove_project(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.project(id).cloned() else {
            return;
        };
        let spaces = self.project_spaces(&project);
        self.projects.retain(|p| p.id != id);
        self.filter.retain(|p| p != id);
        self.repos.remove(id);
        self.collapsed.remove(id);
        self.last_space.remove(id);
        for path in &spaces {
            for tab in self.spaces.remove(path).iter().flat_map(|s| &s.tabs) {
                tab.read(cx).close();
            }
        }
        self.sync_watchers();
        if spaces.contains(&self.current) {
            self.git = None;
            self.current = String::new();
            let next = self.visible_projects().first().map(|p| p.path.clone());
            if let Some(next) = next {
                return self.select(&next, window, cx);
            }
        }
        self.sync(window, cx);
    }

    pub fn set_emoji(&mut self, id: &str, emoji: Option<String>, cx: &mut Context<Self>) {
        if let Some(project) = self.projects.iter_mut().find(|p| p.id == id) {
            project.emoji = emoji;
            cx.notify();
        }
    }

    /// Opens the panel on the current workspace, on the tab it was already showing.
    fn open_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.git.take();
        if !self.is_git() {
            return;
        }
        let tab = before.map_or(git_panel::Tab::Changes, |panel| panel.read(cx).tab);
        let (this, repo, mono) = (cx.weak_entity(), self.current.clone(), self.family.clone());
        let panel = cx.new(|cx| GitPanel::new(this, repo, tab, mono, cx));
        cx.subscribe_in(&panel, window, |this, _, event, window, cx| match event {
            PanelEvent::Close => {
                this.git = None;
                this.sync(window, cx);
            }
            PanelEvent::Refresh => {
                if let Some(id) = this.current_project().map(|p| p.id.clone()) {
                    this.refresh_project(&id, window, cx);
                }
            }
            PanelEvent::Refocus => this.sync(window, cx),
        })
        .detach();
        self.git = Some(panel);
    }

    pub fn toggle_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.git.take().is_none() {
            if !self.is_git() {
                return;
            }
            self.open_git(window, cx);
            if let Some(id) = self.current_project().map(|p| p.id.clone()) {
                self.refresh_project(&id, window, cx);
            }
        }
        self.sync(window, cx);
    }

    pub fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(TOAST).await;
            let _ = this.update(cx, |this, cx| {
                this.toast = None;
                cx.notify();
            });
        });
        self.toast = Some((text.into(), expire));
        cx.notify();
    }

    /// Shows in the status bar which keys do what was just clicked.
    pub fn hint(&mut self, target: &str, cx: &mut Context<Self>) {
        if !self.shortcut_hints {
            return;
        }
        let Some((label, keys)) = shortcuts::hint(&self.keybindings, target) else {
            return;
        };
        let expire = cx.spawn(async move |this, cx| {
            cx.background_executor().timer(HINT).await;
            let _ = this.update(cx, |this, cx| {
                this.shortcut_hint = None;
                cx.notify();
            });
        });
        self.shortcut_hint = Some((label, keys, expire));
        cx.notify();
    }

    pub fn set_shortcut_hints(&mut self, on: bool, cx: &mut Context<Self>) {
        self.shortcut_hints = on;
        self.shortcut_hint = self.shortcut_hint.take().filter(|_| on);
        cx.notify();
    }

    pub fn set_keybindings(&mut self, keybindings: Keybindings, cx: &mut Context<Self>) {
        commands::bind(&keybindings, cx);
        self.keybindings = keybindings;
        cx.notify();
    }

    pub fn tooltip(&self, label: &str, id: &str) -> String {
        shortcuts::tooltip(&self.keybindings, label, id)
    }

    pub fn toggle_sidebar(&mut self, cx: &mut Context<Self>) {
        self.sidebar_open = !self.sidebar_open;
        self.reveal = true;
        cx.notify();
    }

    pub fn set_sidebar_width(&mut self, width: f32, cx: &mut Context<Self>) {
        self.sidebar_width = clamp_sidebar(width);
        cx.notify();
    }

    pub fn show_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.rename = None;
        let this = cx.weak_entity();
        let filter = cx.new(|cx| ProjectFilter::new(this, window, cx));
        let focus = filter.read(cx).focus_handle(cx);
        window.focus(&focus, cx);
        self.project_filter = Some(filter);
        cx.notify();
    }

    pub fn close_filter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.project_filter = None;
        self.sync(window, cx);
    }

    fn show_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        self.rename = None;
        self.project_filter = None;
        self.project_menu = None;
        window.focus(&modal.focus(cx), cx);
        self.modal = Some(modal);
        cx.notify();
    }

    pub fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        self.sync(window, cx);
    }

    pub fn show_themes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let dialog = cx.new(|cx| Themes::new(this, cx));
        self.show_modal(Modal::Themes(dialog), window, cx);
    }

    pub fn show_hooks(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (this, services) = (cx.weak_entity(), Arc::clone(&self.services));
        let dialog = cx.new(|cx| AgentHooks::new(this, services, cx));
        self.show_modal(Modal::Hooks(dialog), window, cx);
    }

    pub fn show_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let this = cx.weak_entity();
        let dialog = cx.new(|cx| Shortcuts::new(this, window, cx));
        self.show_modal(Modal::Shortcuts(dialog), window, cx);
    }

    pub fn show_emoji(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.project(id).cloned() {
            let this = cx.weak_entity();
            let dialog = cx.new(|cx| EmojiPicker::new(this, project, window, cx));
            self.show_modal(Modal::Emoji(dialog), window, cx);
        }
    }

    pub fn new_worktree(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(project) = self.project(id).cloned() {
            let this = cx.weak_entity();
            let mono = self.family.clone();
            let dialog = cx.new(|cx| CreateWorktree::new(this, project, mono, window, cx));
            self.show_modal(Modal::Create(dialog), window, cx);
        }
    }

    pub fn confirm_removal(
        &mut self,
        project: Project,
        worktree: WorktreeInfo,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (this, mono) = (cx.weak_entity(), self.family.clone());
        let dialog = cx.new(|cx| RemoveWorktree::new(this, project, worktree, mono, cx));
        self.show_modal(Modal::Remove(dialog), window, cx);
    }

    /// Reports to the dialog that asked or, if it is gone, to the user.
    fn git_failed(&mut self, error: String, cx: &mut Context<Self>) {
        match &self.modal {
            Some(Modal::Create(dialog)) => dialog.update(cx, |d, cx| d.failed(error, cx)),
            Some(Modal::Remove(dialog)) => dialog.update(cx, |d, cx| d.failed(error, cx)),
            _ => self.show_toast(error, cx),
        }
    }

    pub fn create_worktree(
        &mut self,
        id: String,
        branch: String,
        base: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(project) = self.project(&id) else {
            return;
        };
        let work = git::git_create_worktree(project.path.clone(), branch.clone(), base);
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| match result {
                Ok(created) => this.worktree_created(&id, &branch, created, window, cx),
                Err(error) => this.git_failed(error, cx),
            });
        })
        .detach();
    }

    fn worktree_created(
        &mut self,
        id: &str,
        branch: &str,
        created: CreateWorktreeResult,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(repo) = self.repos.get_mut(id) {
            repo.worktrees = created.worktrees;
        }
        self.collapsed.remove(id);
        if matches!(self.modal, Some(Modal::Create(_))) {
            self.modal = None;
        }
        let name = created.worktree.branch.as_deref().unwrap_or(branch);
        self.show_toast(format!("Worktree \"{name}\" created."), cx);
        self.select(&created.worktree.path, window, cx);
    }

    /// Its shells close only once Git agrees: if it refuses, nothing was lost.
    pub fn remove_worktree(
        &mut self,
        project: Project,
        worktree: &WorktreeInfo,
        force: bool,
        delete_branch: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let path = worktree.path.clone();
        self.removing.insert(path.clone());
        let work = git::git_remove_worktree(
            project.path.clone(),
            path.clone(),
            force,
            delete_branch,
            worktree.branch.clone(),
        );
        cx.spawn_in(window, async move |this, cx| {
            let result = work.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.removing.remove(&path);
                if let Err(error) = result {
                    return this.git_failed(error, cx);
                }
                if let Some(repo) = this.repos.get_mut(&project.id) {
                    repo.worktrees.retain(|w| w.path != path);
                }
                if matches!(this.modal, Some(Modal::Remove(_))) {
                    this.modal = None;
                }
                this.forget_spaces(&project, std::iter::once(path.as_str()), window, cx);
                this.show_toast("Worktree removed.", cx);
                this.sync(window, cx);
            });
        })
        .detach();
    }

    /// Commands that act on the workspace; whatever is on top disables them.
    fn with_commands(&self, root: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        macro_rules! on {
            ($root:expr; $($action:ident => $run:expr;)*) => {
                $root$(.on_action(cx.listener(|this: &mut Self, _: &$action, window, cx| {
                    let run: fn(&mut Self, &mut Window, &mut Context<Self>) = $run;
                    run(this, window, cx)
                })))*
            };
        }
        let root = on! { root;
            Minimize => |_, window, _| window.minimize_window();
            Zoom => |_, window, _| window.zoom_window();
            ToggleFullScreen => |_, window, _| window.toggle_fullscreen();
            CloseWindow => |_, window, _| window.remove_window();
        };
        if self.busy() {
            return root;
        }
        on! { root.key_context(WORKSPACE);
            NewTab => Self::open_tab;
            CloseTab => |this, window, cx| {
                let active = this.spaces.get(&this.current).map_or(0, |s| s.active);
                this.close_tab(active, window, cx);
            };
            PrevTab => |this, window, cx| this.cycle_tab(-1, window, cx);
            NextTab => |this, window, cx| this.cycle_tab(1, window, cx);
            PrevWorktree => |this, window, cx| this.cycle_worktree(-1, window, cx);
            NextWorktree => |this, window, cx| this.cycle_worktree(1, window, cx);
            PrevProject => |this, window, cx| this.cycle_project(-1, window, cx);
            NextProject => |this, window, cx| this.cycle_project(1, window, cx);
            AddProject => Self::pick_project;
            FilterProjects => Self::show_filter;
            ToggleGit => Self::toggle_git;
            ToggleSidebar => |this, _, cx| this.toggle_sidebar(cx);
            ZoomIn => |this, _, cx| this.zoom(this.font_size + 1., cx);
            ZoomOut => |this, _, cx| this.zoom(this.font_size - 1., cx);
            ZoomReset => |this, _, cx| this.zoom(DEFAULT_FONT_SIZE, cx);
            ChooseTheme => Self::show_themes;
            ShowShortcuts => Self::show_shortcuts;
            ConfigureHooks => Self::show_hooks;
        }
        .on_action(cx.listener(|this, tab: &SelectTab, window, cx| {
            let tabs = this.spaces.get(&this.current).map_or(0, |s| s.tabs.len());
            if tab.0 < tabs {
                this.activate(tab.0, window, cx);
            }
        }))
    }
}

/// Which terminals to bring back, and in what order. The host knows which are alive; saved
/// tabs only add order, titles and which one was shown. One that was never saved still gets
/// a tab, so no process is left running out of reach.
fn restore_order(
    saved: Vec<PersistedTab>,
    mut running: Vec<RunningTerminal>,
) -> Vec<(RunningTerminal, Option<PersistedTab>)> {
    let mut order = Vec::new();
    for tab in saved {
        if let Some(ix) = running.iter().position(|terminal| terminal.tab == tab.id) {
            order.push((running.remove(ix), Some(tab)));
        }
    }
    running.sort_by(|a, b| a.pty.cmp(&b.pty));
    order.extend(running.into_iter().map(|terminal| (terminal, None)));
    order
}

fn new_project(path: String) -> Project {
    Project {
        id: new_id("proj"),
        name: persist::base_name(&path).to_string(),
        path,
        emoji: None,
    }
}

fn clamp_font(size: f32) -> f32 {
    size.round().clamp(8., 32.)
}

fn clamp_sidebar(width: f32) -> f32 {
    width.round().clamp(SIDEBAR_RANGE.0, SIDEBAR_RANGE.1)
}

/// The next of `count` items, wrapping around; `None` when there is nowhere to go.
/// From outside the list, enters at the near end.
fn cycle(at: Option<usize>, delta: isize, count: usize) -> Option<usize> {
    let at = match at {
        Some(at) => at as isize + delta,
        None if delta > 0 => 0,
        None => -1,
    };
    (count > 1).then(|| at.rem_euclid(count as isize) as usize)
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let row = |height: f32| {
            StyleRefinement::default()
                .w_full()
                .h(px(height))
                .flex_none()
        };
        let column = |width: f32| StyleRefinement::default().h_full().w(px(width)).flex_none();
        let content = match (&self.git, self.active_tab()) {
            (Some(panel), _) => panel.clone().into_any_element(),
            // Cached, or every step of a spinner would draw the whole grid again.
            (None, Some(tab)) => tab
                .clone()
                .cached(StyleRefinement::default().size_full())
                .into_any_element(),
            (None, None) => self.render_empty(cx),
        };
        let opened = !self.current.is_empty();
        let reviewing = self.git.is_some();
        let width = f32::from(window.viewport_size().width);
        let sidebar = self.sidebar_width.min((width * 0.48).round());
        let root = self
            .with_commands(div().id("workspace"), cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.app)
            .text_color(ui.fg)
            .track_focus(&self.focus)
            .on_drag_move(
                cx.listener(|this, drag: &DragMoveEvent<SidebarEdge>, _, cx| {
                    let left = match this.layout {
                        Layout::Classic => ACTIVITY_BAR,
                        Layout::Minimal => 0.,
                    };
                    let width = f32::from(drag.event.position.x) - left;
                    this.set_sidebar_width(width, cx);
                }),
            );
        let root = match &self.panes {
            Panes::Classic {
                title,
                activity,
                sidebar: explorer,
                tabs,
                status,
            } => {
                let beside = if self.sidebar_open { sidebar } else { 0. };
                self.content_width = width - ACTIVITY_BAR - beside;
                root.child(title.clone().cached(row(35.)))
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_h_0()
                            .child(activity.clone().cached(column(ACTIVITY_BAR)))
                            .when(self.sidebar_open, |body| {
                                body.child(explorer.clone().cached(column(sidebar)))
                            })
                            .child(
                                div()
                                    .relative()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .min_w_0()
                                    .when(opened, |main| main.child(tabs.clone().cached(row(35.))))
                                    .child(div().flex_1().min_h_0().child(content))
                                    .children(self.render_toast()),
                            ),
                    )
                    .child(status.clone().cached(row(30.)))
            }
            Panes::Minimal {
                title,
                sidebar: explorer,
                header,
                bar,
            } => {
                let content = match opened && !reviewing {
                    true => div()
                        .size_full()
                        .flex()
                        .flex_col()
                        .child(div().flex_1().min_h_0().child(content))
                        .child(bar.clone().cached(row(BAR)))
                        .into_any_element(),
                    false => content,
                };
                // A rounded card when a workspace is open. Its children paint square
                // corners, so a small inset keeps them inside the curve.
                let content = div()
                    .flex_1()
                    .min_h_0()
                    .when(reviewing, |review| {
                        review.border_t_1().border_color(ui.line_subtle)
                    })
                    .when(opened && !reviewing, |card| {
                        card.mx(px(CARD_MARGIN))
                            .mb(px(CARD_MARGIN))
                            .p(px(2.))
                            .rounded(px(8.))
                            .border_1()
                            .border_color(ui.line_subtle)
                            .bg(rgb(theme::term().background))
                            .overflow_hidden()
                    })
                    .child(content);
                let beside = self.sidebar_open && !reviewing;
                self.content_width = match (reviewing, beside) {
                    (true, _) => width,
                    (_, true) => width - sidebar - 2. * CARD_MARGIN,
                    _ => width - 2. * CARD_MARGIN,
                };
                root.child(title.clone().cached(row(TITLE_BAR))).child(
                    div()
                        .flex()
                        .flex_1()
                        .min_h_0()
                        .when(beside, |body| {
                            body.child(explorer.clone().cached(column(sidebar)))
                        })
                        .child(
                            div()
                                .relative()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .when(opened && !reviewing, |main| {
                                    main.child(header.clone().cached(row(HEADER)))
                                })
                                .child(content)
                                .children(self.render_toast()),
                        ),
                )
            }
        };
        root.children(self.render_popups(cx))
            .children(self.modal.as_ref().map(|modal| {
                let escape = cx.listener(|this, event: &KeyDownEvent, window, cx| {
                    if event.keystroke.key == "escape" {
                        cx.stop_propagation();
                        this.close_modal(window, cx);
                    }
                });
                let layer = div().absolute().top_0().left_0().size_full();
                deferred(layer.on_key_down(escape).child(modal.view())).with_priority(2)
            }))
    }
}

/// Scripted run measured by `bench/run.py`:
/// open `tabs` tabs, two per second, then scroll the last one at a fixed 60 Hz.
pub fn run_bench(tabs: usize, workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    // The window never takes the focus, and spinners only turn in an active one.
    workspace.update(cx, |this, _| this.window_active = true);
    window
        .spawn(cx, async move |cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            let frames = element::FRAMES.load(Ordering::Relaxed);
            let panes = PANE_RENDERS.load(Ordering::Relaxed);
            eprintln!("frames {frames} panes {panes}");
        })
        .detach();

    const SCROLL_AT: Duration = Duration::from_secs(20);
    const SCROLL_FOR: Duration = Duration::from_secs(10);
    fn scroll(workspace: &mut Workspace, lines: i32, cx: &mut Context<Workspace>) {
        if let Some(tab) = workspace.active_tab() {
            tab.clone()
                .update(cx, |tab, cx| tab.scroll_lines(lines, cx));
        }
    }
    window
        .spawn(cx, async move |cx| {
            let executor = cx.background_executor().clone();
            let start = std::time::Instant::now();
            for _ in 1..tabs {
                executor.timer(Duration::from_millis(500)).await;
                let _ = workspace.update_in(cx, |this, window, cx| this.open_tab(window, cx));
            }
            executor
                .timer(SCROLL_AT.saturating_sub(start.elapsed()))
                .await;
            while start.elapsed() < SCROLL_AT + SCROLL_FOR {
                executor.timer(Duration::from_millis(16)).await;
                workspace.update(cx, |this, cx| scroll(this, 3, cx));
            }
            workspace.update(cx, |this, cx| scroll(this, -100_000, cx));
        })
        .detach();
}

pub fn bench_tabs() -> Option<usize> {
    std::env::var("ORCA_BENCH_TABS").ok()?.parse().ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restores_running_terminals_in_their_saved_order() {
        let running = |tab: &str| RunningTerminal {
            pty: format!("pty_{tab}"),
            tab: tab.into(),
            workspace: "/repo".into(),
            attached: false,
        };
        let saved = |id: &str| PersistedTab {
            id: id.into(),
            workspace_path: "/repo".into(),
            title: id.to_uppercase(),
            active: false,
        };
        let order = restore_order(
            vec![saved("b"), saved("ended"), saved("a")],
            vec![running("z"), running("a"), running("new"), running("b")],
        );
        let order: Vec<_> = order
            .iter()
            .map(|(terminal, saved)| {
                let title = saved.as_ref().map(|saved| saved.title.as_str());
                (terminal.tab.as_str(), title)
            })
            .collect();
        assert_eq!(
            order,
            [
                ("b", Some("B")),
                ("a", Some("A")),
                ("new", None),
                ("z", None)
            ]
        );
    }
}
