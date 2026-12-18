//! The window: projects and their tabs, shortcuts, and everything around the terminal.

use crate::{
    agent::AgentStatus,
    commands::*,
    element,
    git::{self, GitBranchInfo, RepoInfo, WorktreeInfo},
    git_panel::{ClosePanel, GitPanel},
    icons::icon,
    sidebar::{status_badge, status_style, SidebarEdge},
    store::{self, Project, State},
    text_field::{FieldEvent, TextField},
    theme,
    view::{TabChanged, TerminalView},
};
use gpui::{
    deferred, div, prelude::*, px, rgb, uniform_list, AnyElement, App, Context, Div, DragMoveEvent,
    Entity, FocusHandle, KeyDownEvent, MouseButton, MouseUpEvent, PathPromptOptions, SharedString,
    Stateful, StyleRefinement, Task, WeakEntity, Window, WindowControlArea,
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::atomic::{AtomicUsize, Ordering},
    time::Duration,
};

const DEFAULT_FONT_SIZE: f32 = 13.;
const DEFAULT_SIDEBAR: f32 = 244.;
const ACTIVITY_BAR: f32 = 48.;
const TOAST: Duration = Duration::from_secs(5);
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

pub enum Modal {
    Create {
        project: String,
        field: Entity<TextField>,
        branches: Vec<GitBranchInfo>,
        base: Option<String>,
        busy: bool,
        error: Option<SharedString>,
    },
    Remove {
        project: String,
        worktree: WorktreeInfo,
        force: bool,
        delete_branch: bool,
        busy: bool,
        error: Option<SharedString>,
    },
    Themes,
}

impl Modal {
    pub fn remove(project: String, worktree: WorktreeInfo) -> Self {
        Self::Remove {
            project,
            worktree,
            force: false,
            delete_branch: false,
            busy: false,
            error: None,
        }
    }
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

struct Panes {
    title: Entity<Pane>,
    activity: Entity<Pane>,
    sidebar: Entity<Pane>,
    tabs: Entity<Pane>,
    status: Entity<Pane>,
}

pub struct Workspace {
    pub projects: Vec<Project>,
    filter: Vec<String>,
    pub repos: HashMap<String, RepoInfo>,
    pub collapsed: HashSet<String>,
    /// Folder of the workspace on screen; empty before the first one is opened.
    pub current: String,
    pub spaces: HashMap<String, Space>,
    pub git: Option<Entity<GitPanel>>,
    pub modal: Option<Modal>,
    toast: Option<(SharedString, Task<()>)>,
    pub family: SharedString,
    font_size: f32,
    sidebar_open: bool,
    sidebar_width: f32,
    pub comfortable: bool,
    focus: FocusHandle,
    /// The title bar is held down, and moving the mouse will drag the window.
    title_pressed: bool,
    panes: Panes,
}

impl Workspace {
    /// Opens the projects in `state` and one tab per spec, showing the first. Without specs,
    /// returns to the last workspace. A shell starts when its tab is first shown.
    pub fn new(
        state: State,
        specs: Vec<TabSpec>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        theme::set_by_id(
            state.theme.as_deref().unwrap_or_default(),
            state.terminal_default_theme,
        );
        let installed = cx.text_system().all_font_names();
        let family = FONTS
            .iter()
            .find(|font| installed.iter().any(|name| name == *font))
            .unwrap_or(&"Menlo");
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
        let panes = Panes {
            title: pane(Self::render_title),
            activity: pane(Self::render_activity),
            sidebar: pane(Self::render_sidebar),
            tabs: pane(Self::render_tabs),
            status: pane(Self::render_status),
        };
        let mut this = Self {
            projects: state.projects,
            filter: state.project_filter_ids,
            repos: HashMap::new(),
            collapsed: HashSet::new(),
            current: String::new(),
            spaces: HashMap::new(),
            git: None,
            modal: None,
            toast: None,
            family: SharedString::from(*family),
            font_size: state
                .terminal_font_size
                .map_or(DEFAULT_FONT_SIZE, f32::from),
            sidebar_open: !state.sidebar_collapsed,
            sidebar_width: state.sidebar_width.map_or(DEFAULT_SIDEBAR, f32::from),
            comfortable: state.sidebar_density.as_deref() == Some("comfortable"),
            focus: cx.focus_handle(),
            title_pressed: false,
            panes,
        };

        let mut first = None;
        for spec in specs {
            let path = store::normalize_path_clean(&spec.cwd);
            let path = path.to_string_lossy().into_owned();
            let tab = this.add_tab(&path, cx);
            tab.update(cx, |tab, _| tab.prefill = spec.prefill);
            this.spaces.get_mut(&path).unwrap().active = 0;
            first.get_or_insert(path);
        }
        let first = first
            .or(state.last_workspace_path)
            .filter(|path| Path::new(path).is_dir())
            .or(this.projects.first().map(|p| p.path.clone()));
        match first {
            Some(path) => this.select(&path, window, cx),
            None => this.sync(window, cx),
        }
        this.refresh_repos(cx);
        cx.observe_window_activation(window, |this, window, cx| {
            if window.is_window_active() {
                this.refresh_repos(cx);
                if let Some(panel) = &this.git {
                    panel.update(cx, |panel, cx| panel.refresh(cx));
                }
            }
        })
        .detach();
        this
    }

    pub fn active_tab(&self) -> Option<&Entity<TerminalView>> {
        let space = self.spaces.get(&self.current)?;
        space.tabs.get(space.active)
    }

    pub fn visible_projects(&self) -> impl Iterator<Item = &Project> {
        self.projects
            .iter()
            .filter(|p| self.filter.is_empty() || self.filter.contains(&p.id))
    }

    /// Workspaces of a project: its folder, then its other worktrees.
    fn project_spaces(&self, project: &Project) -> Vec<String> {
        let worktrees = self.repos.get(&project.path).map(|repo| &repo.worktrees);
        let extra = worktrees.into_iter().flatten();
        std::iter::once(project.path.clone())
            .chain(
                extra
                    .filter(|w| !w.is_main && w.path != project.path)
                    .map(|w| w.path.clone()),
            )
            .collect()
    }

    fn current_project(&self) -> Option<&Project> {
        self.projects
            .iter()
            .find(|p| self.project_spaces(p).contains(&self.current))
    }

    /// Branch on screen, `None` outside Git.
    pub fn current_branch(&self) -> Option<String> {
        let repo = self.repos.get(&self.current_project()?.path)?;
        let worktree = repo.worktrees.iter().find(|w| w.path == self.current);
        match worktree {
            Some(worktree) => Some(crate::sidebar::worktree_label(worktree)),
            None => repo.current_branch.clone(),
        }
    }

    /// The most urgent agent status among `paths`, and how many tabs share it.
    pub fn agent_summary<'a>(
        &self,
        paths: impl Iterator<Item = &'a str>,
        cx: &App,
    ) -> Option<(AgentStatus, usize)> {
        let statuses: Vec<_> = paths
            .filter_map(|path| self.spaces.get(path))
            .flat_map(|space| &space.tabs)
            .map(|tab| tab.read(cx).agent.status)
            .collect();
        [
            AgentStatus::Waiting,
            AgentStatus::Working,
            AgentStatus::Done,
        ]
        .into_iter()
        .map(|status| (status, statuses.iter().filter(|s| **s == status).count()))
        .find(|(_, count)| *count > 0)
    }

    /// Applies what is on screen to the tabs (hidden ones never repaint) and to the focus.
    fn sync(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        for (path, space) in &self.spaces {
            for (ix, tab) in space.tabs.iter().enumerate() {
                let visible = self.git.is_none() && *path == self.current && ix == space.active;
                tab.update(cx, |tab, cx| tab.set_visible(visible, cx));
            }
        }
        let focus = match (&self.modal, &self.git, self.active_tab()) {
            (Some(Modal::Create { field, .. }), _, _) => field.read(cx).focus.clone(),
            (Some(_), _, _) => self.focus.clone(),
            (None, Some(panel), _) => panel.read(cx).focus.clone(),
            (None, None, Some(tab)) => tab.read(cx).focus.clone(),
            _ => self.focus.clone(),
        };
        window.focus(&focus, cx);
        cx.notify();
    }

    fn add_tab(&mut self, path: &str, cx: &mut Context<Self>) -> Entity<TerminalView> {
        let (family, font_size) = (self.family.clone(), px(self.font_size));
        let tab = cx.new(|cx| TerminalView::new(path.into(), family, font_size, cx));
        cx.subscribe(&tab, |_, _, _: &TabChanged, cx| cx.notify())
            .detach();
        let space = self.spaces.entry(path.to_string()).or_default();
        space.tabs.push(tab.clone());
        space.active = space.tabs.len() - 1;
        tab
    }

    fn open_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.current.is_empty() {
            return;
        }
        self.git = None;
        self.add_tab(&self.current.clone(), cx);
        self.sync(window, cx);
    }

    fn close_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(space) = self.spaces.get_mut(&self.current) else {
            return;
        };
        if index >= space.tabs.len() {
            return;
        }
        space.tabs.remove(index);
        if index < space.active {
            space.active -= 1;
        }
        space.active = space.active.min(space.tabs.len().saturating_sub(1));
        self.sync(window, cx);
    }

    fn activate(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.git = None;
        if let Some(space) = self.spaces.get_mut(&self.current) {
            if index < space.tabs.len() {
                space.active = index;
            }
        }
        self.sync(window, cx);
    }

    fn cycle_tab(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(space) = self.spaces.get(&self.current) {
            if let Some(next) = cycle(space.active, delta, space.tabs.len()) {
                self.activate(next, window, cx);
            }
        }
    }

    /// Shows a project folder or worktree, opening its first tab when it has none.
    pub fn select(&mut self, path: &str, window: &mut Window, cx: &mut Context<Self>) {
        if self.current != path {
            self.git = None;
        }
        self.current = path.to_string();
        if self.active_tab().is_none() {
            self.add_tab(path, cx);
        }
        self.sync(window, cx);
    }

    fn cycle_worktree(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(project) = self.current_project() else {
            return;
        };
        let spaces = self.project_spaces(project);
        let at = spaces.iter().position(|path| *path == self.current);
        if let Some(next) = cycle(at.unwrap_or(0), delta, spaces.len()) {
            self.select(&spaces[next], window, cx);
        }
    }

    fn cycle_project(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
        let current = self.current_project().map(|p| p.path.clone());
        let paths: Vec<_> = self.visible_projects().map(|p| p.path.clone()).collect();
        let at = paths.iter().position(|path| Some(path) == current.as_ref());
        if let Some(next) = cycle(at.unwrap_or(0), delta, paths.len()) {
            self.select(&paths[next], window, cx);
        }
    }

    fn zoom(&mut self, font_size: f32, cx: &mut Context<Self>) {
        self.font_size = font_size.clamp(8., 32.);
        for tab in self.spaces.values().flat_map(|space| &space.tabs) {
            tab.update(cx, |tab, cx| {
                tab.font_size = px(self.font_size);
                cx.notify();
            });
        }
        cx.notify();
    }

    fn refresh_repos(&mut self, cx: &mut Context<Self>) {
        let paths: Vec<_> = self.projects.iter().map(|p| p.path.clone()).collect();
        cx.spawn(async move |this, cx| {
            let infos = paths.into_iter().map(|path| async {
                let info = git::git_inspect_repo(path.clone()).await;
                (path, info.unwrap_or_default())
            });
            let infos = futures::future::join_all(infos).await;
            let _ = this.update(cx, |this, cx| {
                this.repos.extend(infos);
                this.adopt_folders(cx);
                cx.notify();
            });
        })
        .detach();
    }

    /// Folders opened from the command line that no project covers become projects.
    fn adopt_folders(&mut self, cx: &mut Context<Self>) {
        let known: HashSet<String> = self
            .projects
            .iter()
            .flat_map(|p| self.project_spaces(p))
            .collect();
        let new: Vec<_> = self
            .spaces
            .keys()
            .filter(|path| !known.contains(*path))
            .cloned()
            .collect();
        if !new.is_empty() {
            self.projects.extend(new.into_iter().map(new_project));
            self.refresh_repos(cx);
        }
    }

    pub fn add_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            let Some(path) = paths.first() else { return };
            let path = store::normalize_path_clean(path);
            let path = path.to_string_lossy().into_owned();
            let _ = this.update_in(cx, |this, window, cx| {
                if !this.projects.iter().any(|p| p.path == path) {
                    let project = new_project(path.clone());
                    if !this.filter.is_empty() {
                        this.filter.push(project.id.clone());
                    }
                    this.projects.push(project);
                    this.refresh_repos(cx);
                }
                this.select(&path, window, cx);
            });
        })
        .detach();
    }

    fn toggle_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.git.take().is_none() {
            if self.current_branch().is_none() {
                return;
            }
            let (repo, mono) = (self.current.clone(), self.family.clone());
            let panel = cx.new(|cx| GitPanel::new(repo, mono, cx));
            cx.subscribe_in(&panel, window, |this, _, _: &ClosePanel, window, cx| {
                this.git = None;
                this.sync(window, cx);
            })
            .detach();
            self.git = Some(panel);
            self.refresh_repos(cx);
        }
        self.sync(window, cx);
    }

    fn show_toast(&mut self, text: impl Into<SharedString>, cx: &mut Context<Self>) {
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

    pub fn show_modal(&mut self, modal: Modal, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = Some(modal);
        self.sync(window, cx);
    }

    fn close_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.modal = None;
        self.sync(window, cx);
    }

    pub fn new_worktree(&mut self, project: &str, window: &mut Window, cx: &mut Context<Self>) {
        let field = cx.new(|cx| TextField::new("feature/my-branch", cx));
        cx.subscribe_in(&field, window, |this, _, event, window, cx| match event {
            FieldEvent::Submit => this.submit_modal(window, cx),
            FieldEvent::Changed => cx.notify(),
        })
        .detach();
        let modal = Modal::Create {
            project: project.to_string(),
            field,
            branches: Vec::new(),
            base: None,
            busy: false,
            error: None,
        };
        self.show_modal(modal, window, cx);
        let repo = project.to_string();
        cx.spawn(async move |this, cx| {
            let found = git::git_list_branches(repo).await;
            let _ = this.update(cx, |this, cx| {
                if let Some(Modal::Create {
                    branches, error, ..
                }) = &mut this.modal
                {
                    match found {
                        Ok(found) => *branches = found,
                        Err(e) => *error = Some(e.into()),
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }

    fn modal_failed(&mut self, message: String, cx: &mut Context<Self>) {
        match &mut self.modal {
            Some(Modal::Create { busy, error, .. } | Modal::Remove { busy, error, .. }) => {
                *busy = false;
                *error = Some(message.into());
                cx.notify();
            }
            // Dismissed while Git was running: still say what happened.
            _ => self.show_toast(message, cx),
        }
    }

    /// Confirms the open dialog.
    pub fn submit_modal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match &mut self.modal {
            Some(Modal::Create {
                project,
                field,
                base,
                busy,
                ..
            }) if !*busy => {
                let branch = field.read(cx).text.trim().to_string();
                if branch.is_empty() {
                    return;
                }
                *busy = true;
                let project = project.clone();
                let work = git::git_create_worktree(project.clone(), branch, base.clone());
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(created) => {
                            if let Some(repo) = this.repos.get_mut(&project) {
                                repo.worktrees = created.worktrees;
                            }
                            this.modal = None;
                            this.select(&created.worktree.path, window, cx);
                        }
                        Err(error) => this.modal_failed(error, cx),
                    });
                })
                .detach();
            }
            Some(Modal::Remove {
                project,
                worktree,
                force,
                delete_branch,
                busy,
                ..
            }) if !*busy => {
                *busy = true;
                let (project, path) = (project.clone(), worktree.path.clone());
                let work = git::git_remove_worktree(
                    project.clone(),
                    path.clone(),
                    *force,
                    *delete_branch,
                    worktree.branch.clone(),
                );
                cx.spawn_in(window, async move |this, cx| {
                    let result = work.await;
                    let _ = this.update_in(cx, |this, window, cx| match result {
                        Ok(()) => {
                            // Its shells go only now: if Git refuses, nothing was lost.
                            this.spaces.remove(&path);
                            if let Some(repo) = this.repos.get_mut(&project) {
                                repo.worktrees.retain(|w| w.path != path);
                            }
                            this.modal = None;
                            this.show_toast("Worktree removed.", cx);
                            if this.current == path {
                                this.select(&project, window, cx);
                            } else {
                                this.sync(window, cx);
                            }
                        }
                        Err(error) => this.modal_failed(error, cx),
                    });
                })
                .detach();
            }
            _ => return,
        }
        cx.notify();
    }

    fn on_key_down(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let key = &event.keystroke;
        if self.modal.is_some() {
            match key.key.as_str() {
                "escape" => self.close_modal(window, cx),
                "enter" => self.submit_modal(window, cx),
                _ => return,
            }
            cx.stop_propagation();
        }
    }

    /// Commands that act on the workspace; a dialog on top disables them.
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
        if self.modal.is_some() {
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
            AddProject => Self::add_project;
            ToggleGit => Self::toggle_git;
            ToggleSidebar => |this, _, cx| {
                this.sidebar_open = !this.sidebar_open;
                cx.notify();
            };
            ZoomIn => |this, _, cx| this.zoom(this.font_size + 1., cx);
            ZoomOut => |this, _, cx| this.zoom(this.font_size - 1., cx);
            ZoomReset => |this, _, cx| this.zoom(DEFAULT_FONT_SIZE, cx);
            ChooseTheme => |this, window, cx| this.show_modal(Modal::Themes, window, cx);
        }
        .on_action(
            cx.listener(|this, tab: &SelectTab, window, cx| this.activate(tab.0, window, cx)),
        )
    }

    /// Drag and double click, as on any title bar. Windows does both by itself.
    fn title_area(&self, area: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
        if cfg!(windows) {
            return area.window_control_area(WindowControlArea::Drag);
        }
        let release = |this: &mut Self, _: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>| {
            this.title_pressed = false
        };
        area.on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, _, _, _| this.title_pressed = true),
        )
        .on_mouse_up(MouseButton::Left, cx.listener(release))
        .on_mouse_up_out(MouseButton::Left, cx.listener(release))
        .on_mouse_move(cx.listener(|this, _, window, _| {
            if std::mem::take(&mut this.title_pressed) {
                window.start_window_move();
            }
        }))
        .on_click(|event, window, _| {
            if event.click_count() == 2 {
                // macOS: whatever System Settings says a double click does.
                if MAC {
                    window.titlebar_double_click();
                } else {
                    window.zoom_window();
                }
            }
        })
    }

    /// Minimize, maximize and close. macOS draws its own.
    fn window_buttons(&self, window: &Window, cx: &App) -> Option<Div> {
        if MAC {
            return None;
        }
        let ui = theme::ui();
        // Windows 11's icon font; Windows 10 has the same glyphs under the older name.
        let fonts = cx.text_system().all_font_names();
        let font = ["Segoe Fluent Icons", "Segoe MDL2 Assets"]
            .into_iter()
            .find(|font| fonts.iter().any(|name| name == font));
        let button = |id: &'static str, glyph: &'static str, plain: &'static str, area| {
            let close = id == "window-close";
            div()
                .id(id)
                .flex()
                .w(px(46.))
                .h_full()
                .items_center()
                .justify_center()
                .window_control_area(area)
                .hover(|style| {
                    if close {
                        style.bg(rgb(0xc42b1c)).text_color(rgb(0xffffff))
                    } else {
                        style.bg(ui.surface_hover)
                    }
                })
                .map(|button| match font {
                    Some(font) => button.font_family(font).text_size(px(10.)).child(glyph),
                    None => button.child(plain),
                })
        };
        let (maximize, plain) = if window.is_maximized() {
            ("\u{e923}", "❐")
        } else {
            ("\u{e922}", "□")
        };
        let buttons = [
            button("window-min", "\u{e921}", "–", WindowControlArea::Min)
                .when(!cfg!(windows), |b| {
                    b.on_click(|_, window, _| window.minimize_window())
                }),
            button("window-max", maximize, plain, WindowControlArea::Max)
                .when(!cfg!(windows), |b| {
                    b.on_click(|_, window, _| window.zoom_window())
                }),
            button("window-close", "\u{e8bb}", "×", WindowControlArea::Close)
                .when(!cfg!(windows), |b| {
                    b.on_click(|_, window, _| window.remove_window())
                }),
        ];
        Some(div().flex().flex_none().h_full().children(buttons))
    }

    fn render_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let project = self.current_project();
        let title = div()
            .id("title")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .justify_center()
            .gap_2()
            .children(project.and_then(|p| p.emoji.clone()))
            .child(project.map_or("Orca Lite".into(), |p| p.name.clone()))
            .children(self.current_branch().map(|branch| {
                div()
                    .flex()
                    .items_center()
                    .gap_1()
                    .text_color(ui.fg_muted)
                    .child(icon("git-branch", 12., ui.fg_muted))
                    .child(branch)
            }));
        div()
            .size_full()
            .flex()
            .bg(ui.titlebar)
            .border_b_1()
            .border_color(ui.line_subtle)
            .text_size(px(12.))
            .text_color(ui.fg_secondary)
            .child(self.title_area(title, cx))
            .children(self.window_buttons(window, cx))
            .into_any_element()
    }

    fn render_activity(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let button = |id: &'static str, name: &'static str, active: bool| {
            div()
                .id(id)
                .flex()
                .w_full()
                .h(px(46.))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .border_l_2()
                .border_color(if active { ui.accent } else { ui.activitybar })
                .hover(|style| style.bg(ui.surface_hover))
                .child(icon(name, 22., if active { ui.fg } else { ui.fg_muted }))
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.activitybar)
            .border_r_1()
            .border_color(ui.line_subtle)
            .child(
                button("explorer", "files", self.sidebar_open).on_click(cx.listener(
                    |this, _, _, cx| {
                        this.sidebar_open = !this.sidebar_open;
                        cx.notify();
                    },
                )),
            )
            .child(
                button("source-control", "git-branch", self.git.is_some())
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_git(window, cx))),
            )
            .child(div().flex_1())
            .child(button("themes", "palette", false).on_click(
                cx.listener(|this, _, window, cx| this.show_modal(Modal::Themes, window, cx)),
            ))
            .into_any_element()
    }

    fn render_tab(&self, ix: usize, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let tab = self.spaces[&self.current].tabs[ix].read(cx);
        let status = tab.agent.status;
        let dot = status_style(status).map_or(rgb(theme::EMERALD).into(), |(_, color, _)| color);
        let top = status_style(status).map(|(_, color, _)| color);
        let background = if active {
            rgb(theme::term().background)
        } else {
            ui.tab_inactive
        };
        let title = tab.title.clone();
        div()
            .id(ix)
            .group("tab")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(6.))
            .h_full()
            .min_w(px(110.))
            .max_w(px(240.))
            .px_3()
            .border_r_1()
            .border_color(ui.line_subtle)
            .cursor_pointer()
            .bg(background)
            .text_color(if active { ui.fg } else { ui.fg_muted })
            .when(!active, |tab| tab.hover(|style| style.bg(ui.tab_hover)))
            .relative()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .bg(match (top, active) {
                        (Some(color), _) => color,
                        (None, true) => ui.accent.into(),
                        (None, false) => background.into(),
                    }),
            )
            .child(div().size(px(6.)).flex_none().rounded_full().bg(dot))
            .child(icon("terminal", 14., ui.fg_muted))
            .child(div().min_w_0().truncate().child(title))
            .children(status_badge(status, 1))
            .child(
                div()
                    .id("close")
                    .ml_auto()
                    .p(px(2.))
                    .rounded(px(3.))
                    .when(!active, |close| {
                        close
                            .invisible()
                            .group_hover("tab", |style| style.visible())
                    })
                    .hover(|style| style.bg(ui.surface_hover))
                    .child(icon("x", 12., ui.fg_muted))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.close_tab(ix, window, cx);
                    })),
            )
            .on_click(cx.listener(move |this, _, window, cx| this.activate(ix, window, cx)))
    }

    fn render_tabs(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let (count, active) = self
            .spaces
            .get(&self.current)
            .map_or((0, 0), |space| (space.tabs.len(), space.active));
        let git_open = self.git.is_some();
        let tabs: Vec<_> = (0..count)
            .map(|ix| self.render_tab(ix, ix == active && !git_open, cx))
            .collect();
        div()
            .size_full()
            .flex()
            .bg(ui.tab_inactive)
            .border_b_1()
            .border_color(ui.line_subtle)
            .text_size(px(12.))
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .children(tabs)
                    .child(
                        div()
                            .id("new-tab")
                            .flex()
                            .flex_none()
                            .w(px(32.))
                            .items_center()
                            .justify_center()
                            .cursor_pointer()
                            .hover(|style| style.bg(ui.surface_hover))
                            .child(icon("plus", 14., ui.fg_muted))
                            .on_click(cx.listener(|this, _, window, cx| this.open_tab(window, cx))),
                    ),
            )
            .children(self.current_branch().map(|branch| {
                div().flex().flex_none().items_center().px_2().child(
                    div()
                        .id("branch")
                        .flex()
                        .h(px(26.))
                        .max_w(px(260.))
                        .items_center()
                        .gap(px(6.))
                        .px_2()
                        .rounded(px(3.))
                        .cursor_pointer()
                        .text_size(px(11.5))
                        .font_family(self.family.clone())
                        .map(|button| {
                            if git_open {
                                button.bg(ui.accent_soft).text_color(ui.accent_text)
                            } else {
                                button
                                    .text_color(ui.fg_secondary)
                                    .hover(|style| style.bg(ui.surface_hover))
                            }
                        })
                        .child(icon("git-branch", 14., ui.accent_icon))
                        .child(div().min_w_0().truncate().child(branch))
                        .child(div().flex_none().text_color(ui.fg_muted).child(GIT_HINT))
                        .on_click(cx.listener(|this, _, window, cx| this.toggle_git(window, cx))),
                )
            }))
            .into_any_element()
    }

    fn render_status(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let item = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .h_full()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .cursor_pointer()
                .hover(|style| style.bg(ui.surface_hover).text_color(ui.fg))
        };
        let agents = self.agent_summary(self.spaces.keys().map(String::as_str), cx);
        let tabs: usize = self.spaces.values().map(|space| space.tabs.len()).sum();
        div()
            .size_full()
            .flex()
            .items_center()
            .bg(ui.statusbar)
            .border_t_1()
            .border_color(ui.line_subtle)
            .text_size(px(12.))
            .text_color(ui.statusbar_fg)
            .children(self.current_branch().map(|branch| {
                item("status-branch")
                    .child(icon("git-branch", 13., ui.fg_muted))
                    .child(branch)
                    .on_click(cx.listener(|this, _, window, cx| this.toggle_git(window, cx)))
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .px(px(10.))
                    .child(icon("terminal", 13., ui.fg_muted))
                    .child(format!("{tabs} open")),
            )
            .child(div().flex_1())
            .children(agents.and_then(|(status, count)| {
                let (_, color, _) = status_style(status)?;
                let label = match status {
                    AgentStatus::Waiting => "waiting",
                    AgentStatus::Working => "working",
                    _ => "done",
                };
                Some(
                    div()
                        .px_2()
                        .text_color(color)
                        .child(format!("{count} {label}")),
                )
            }))
            .child(
                item("zoom")
                    .child(format!("{}px", self.font_size))
                    .on_click(cx.listener(|this, _, _, cx| this.zoom(DEFAULT_FONT_SIZE, cx))),
            )
            .child(
                item("status-theme")
                    .child(icon("palette", 14., ui.fg_muted))
                    .child(theme::active().name)
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.show_modal(Modal::Themes, window, cx)
                    })),
            )
            .into_any_element()
    }

    fn render_branches(&self, cx: &mut Context<Self>) -> AnyElement {
        let Some(Modal::Create { branches, .. }) = &self.modal else {
            return div().into_any_element();
        };
        let rows = cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            let ui = theme::ui();
            let Some(Modal::Create { branches, base, .. }) = &this.modal else {
                return Vec::new();
            };
            range
                .map(|ix| {
                    let branch = &branches[ix];
                    let name = branch.name.clone();
                    let selected = match base {
                        Some(base) => *base == name,
                        None => branch.is_current,
                    };
                    div()
                        .id(ix)
                        .flex()
                        .w_full()
                        .h(px(24.))
                        .items_center()
                        .gap_2()
                        .px_2()
                        .cursor_pointer()
                        .when(selected, |row| {
                            row.bg(ui.list_active).text_color(ui.list_active_fg)
                        })
                        .when(!selected, |row| {
                            row.hover(|style| style.bg(ui.surface_hover))
                        })
                        .child(icon("git-branch", 12., ui.fg_muted))
                        .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                        .children(branch.is_current.then_some("current"))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            if let Some(Modal::Create { base, .. }) = &mut this.modal {
                                *base = Some(name.clone());
                                cx.notify();
                            }
                        }))
                })
                .collect()
        });
        uniform_list("branches", branches.len(), rows)
            .h(px(168.))
            .font_family(self.family.clone())
            .text_size(px(11.5))
            .into_any_element()
    }

    fn render_modal(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let ui = theme::ui();
        let label =
            |text: &'static str| div().text_size(px(11.)).text_color(ui.fg_muted).child(text);
        let checkbox = |id: &'static str, text: String, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(
                    div()
                        .flex()
                        .size(px(14.))
                        .items_center()
                        .justify_center()
                        .rounded(px(2.))
                        .border_1()
                        .border_color(ui.line)
                        .when(on, |tick| {
                            tick.bg(ui.accent).child(icon("check", 12., ui.accent_fg))
                        }),
                )
                .child(text)
        };
        let (title, body, confirm, busy, error): (&str, Div, _, _, _) = match self.modal.as_ref()? {
            Modal::Create {
                field, busy, error, ..
            } => (
                "New Git worktree",
                div()
                    .child(label("Branch (created if it does not exist)"))
                    .child(field.clone())
                    .child(label("Based on"))
                    .child(
                        div()
                            .border_1()
                            .border_color(ui.line)
                            .rounded(px(3.))
                            .child(self.render_branches(cx)),
                    ),
                Some("Create worktree"),
                *busy,
                error.clone(),
            ),
            Modal::Remove {
                worktree,
                force,
                delete_branch,
                busy,
                error,
                ..
            } => (
                "Remove worktree",
                div()
                    .child(
                        div()
                            .text_color(ui.fg)
                            .child(crate::sidebar::worktree_label(worktree)),
                    )
                    .child(label("This deletes the folder and closes its terminals:"))
                    .child(
                        div()
                            .font_family(self.family.clone())
                            .text_size(px(11.))
                            .child(worktree.path.clone()),
                    )
                    .child(
                        checkbox("force", "Discard uncommitted changes".into(), *force).on_click(
                            cx.listener(|this, _, _, cx| {
                                if let Some(Modal::Remove { force, .. }) = &mut this.modal {
                                    *force = !*force;
                                    cx.notify();
                                }
                            }),
                        ),
                    )
                    .children(worktree.branch.as_ref().map(|branch| {
                        let text = format!("Also delete branch {branch}");
                        checkbox("branch", text, *delete_branch).on_click(cx.listener(
                            |this, _, _, cx| {
                                if let Some(Modal::Remove { delete_branch, .. }) = &mut this.modal {
                                    *delete_branch = !*delete_branch;
                                    cx.notify();
                                }
                            },
                        ))
                    })),
                Some("Remove"),
                *busy,
                error.clone(),
            ),
            Modal::Themes => (
                "Color theme",
                div()
                    .gap_0()
                    .children(theme::THEMES.iter().enumerate().map(|(ix, choice)| {
                        let swatch = |color| div().size(px(12.)).rounded_full().bg(color);
                        div()
                            .id(choice.id)
                            .flex()
                            .h(px(30.))
                            .items_center()
                            .gap_2()
                            .px_2()
                            .rounded(px(3.))
                            .cursor_pointer()
                            .when(choice.id == theme::active().id, |row| {
                                row.bg(ui.list_active).text_color(ui.list_active_fg)
                            })
                            .hover(|style| style.bg(ui.surface_hover))
                            .child(swatch(choice.ui.app))
                            .child(swatch(choice.ui.accent))
                            .child(choice.name)
                            .on_click(cx.listener(move |this, _, window, cx| {
                                theme::set(ix);
                                // Cached panes hold the old colors.
                                window.refresh();
                                this.close_modal(window, cx);
                            }))
                    })),
                None,
                false,
                None,
            ),
        };
        let button = |id: &'static str, text: &str, primary: bool| {
            div()
                .id(id)
                .flex()
                .h(px(28.))
                .px_3()
                .items_center()
                .rounded(px(3.))
                .cursor_pointer()
                .map(|button| {
                    if primary {
                        button
                            .bg(ui.accent)
                            .text_color(ui.accent_fg)
                            .hover(|style| style.bg(ui.accent_hover))
                    } else {
                        button.hover(|style| style.bg(ui.surface_hover))
                    }
                })
                .child(text.to_string())
        };
        let dialog = div()
            .occlude()
            .flex()
            .flex_col()
            .gap_3()
            .w(px(440.))
            .p_4()
            .rounded(px(6.))
            .bg(ui.surface)
            .border_1()
            .border_color(ui.line)
            .shadow_lg()
            .child(
                div()
                    .text_size(px(13.))
                    .text_color(ui.fg)
                    .child(title.to_string()),
            )
            .child(
                body.flex()
                    .flex_col()
                    .when(confirm.is_some(), |body| body.gap_2()),
            )
            .children(error.map(|error| div().text_color(ui.danger_text).child(error)))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        button("cancel", "Cancel", false).on_click(
                            cx.listener(|this, _, window, cx| this.close_modal(window, cx)),
                        ),
                    )
                    .children(confirm.map(|text| {
                        button("confirm", if busy { "Working..." } else { text }, true).on_click(
                            cx.listener(|this, _, window, cx| this.submit_modal(window, cx)),
                        )
                    })),
            );
        Some(
            deferred(
                div()
                    .id("backdrop")
                    .occlude()
                    .absolute()
                    .size_full()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(theme::tint(0x000000, 0x80))
                    .text_size(px(12.))
                    .text_color(ui.fg_secondary)
                    .child(dialog),
            )
            .into_any_element(),
        )
    }
}

fn new_project(path: String) -> Project {
    Project {
        id: path.clone(),
        name: store::base_name(&path).to_string(),
        path,
        emoji: None,
    }
}

fn cycle(at: usize, delta: isize, count: usize) -> Option<usize> {
    (count > 0).then(|| (at as isize + delta).rem_euclid(count as isize) as usize)
}

impl Render for Workspace {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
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
            (None, Some(tab)) => tab.clone().into_any_element(),
            (None, None) => {
                let (text, action) = if self.current.is_empty() {
                    ("You have not yet opened a project folder.", "Open Folder")
                } else {
                    ("No terminal tabs open in this workspace.", "New terminal")
                };
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap_3()
                    .text_size(px(12.))
                    .text_color(ui.fg_muted)
                    .child(icon("terminal", 32., ui.fg_muted))
                    .child(text)
                    .child(
                        div()
                            .id("empty-action")
                            .px_3()
                            .py(px(6.))
                            .rounded(px(3.))
                            .cursor_pointer()
                            .bg(ui.accent)
                            .text_color(ui.accent_fg)
                            .child(action)
                            .on_click(cx.listener(|this, _, window, cx| {
                                if this.current.is_empty() {
                                    this.add_project(window, cx);
                                } else {
                                    this.open_tab(window, cx);
                                }
                            })),
                    )
                    .into_any_element()
            }
        };
        let panes = &self.panes;
        self.with_commands(div().id("workspace"), cx)
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.app)
            .text_color(ui.fg)
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key_down))
            .on_drag_move(
                cx.listener(|this, drag: &DragMoveEvent<SidebarEdge>, _, cx| {
                    let width = f32::from(drag.event.position.x) - ACTIVITY_BAR;
                    let max = f32::from(drag.bounds.size.width) * 0.48;
                    this.sidebar_width = width.clamp(180., max.max(180.));
                    cx.notify();
                }),
            )
            .child(panes.title.clone().cached(row(35.)))
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_h_0()
                    .child(panes.activity.clone().cached(column(ACTIVITY_BAR)))
                    .when(self.sidebar_open, |body| {
                        body.child(panes.sidebar.clone().cached(column(self.sidebar_width)))
                    })
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(panes.tabs.clone().cached(row(35.)))
                            .child(div().flex_1().min_h_0().child(content))
                            .children(self.toast.as_ref().map(|(text, _)| {
                                div()
                                    .absolute()
                                    .bottom_4()
                                    .right_4()
                                    .max_w(px(420.))
                                    .px_3()
                                    .py_2()
                                    .rounded(px(4.))
                                    .bg(ui.surface)
                                    .border_1()
                                    .border_color(ui.line)
                                    .text_size(px(12.))
                                    .child(text.clone())
                            })),
                    ),
            )
            .child(panes.status.clone().cached(row(30.)))
            .children(self.render_modal(cx))
    }
}

/// Scripted run matching the one injected into the Tauri app by `bench/`:
/// open `tabs` tabs, two per second, then scroll the last one at a fixed 60 Hz.
pub fn run_bench(tabs: usize, workspace: Entity<Workspace>, window: &mut Window, cx: &mut App) {
    window
        .spawn(cx, async move |cx| loop {
            cx.background_executor().timer(Duration::from_secs(1)).await;
            eprintln!("frames {}", element::FRAMES.load(Ordering::Relaxed));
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
