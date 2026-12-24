//! Everything around the terminal except the explorer: title bar and its project filter,
//! activity bar, tabs, status bar, welcome screen and toast.

use crate::{
    agent::AgentStatus,
    commands::MAC,
    icons::icon,
    shortcuts,
    sidebar::{badge, status_color, Place},
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Tip},
    workspace::{Layout, Workspace, BAR, CARD_MARGIN, DEFAULT_FONT_SIZE},
};
use gpui::{
    anchored, deferred, div, prelude::*, px, rgb, Anchor, AnyElement, App, Context, Div, Entity,
    FocusHandle, Focusable, FontWeight, MouseButton, MouseUpEvent, SharedString, Stateful,
    WeakEntity, Window, WindowControlArea,
};

/// The quick pick under the title bar: which projects the explorer shows.
pub struct ProjectFilter {
    workspace: WeakEntity<Workspace>,
    query: Entity<TextField>,
}

impl Focusable for ProjectFilter {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl ProjectFilter {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| TextField::new("Filter Explorer projects by name or path...", cx));
        cx.subscribe_in(&query, window, |_, _, _: &FieldEvent, _, cx| cx.notify())
            .detach();
        Self { workspace, query }
    }

    fn close(&self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self
            .workspace
            .update(cx, |workspace, cx| workspace.close_filter(window, cx));
    }
}

impl Render for ProjectFilter {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let workspace = workspace.read(cx);
        let query = self.query.read(cx).text().trim().to_lowercase();
        let selected = workspace.filter.len();
        let below = match workspace.layout {
            Layout::Classic => 38.,
            Layout::Minimal => crate::workspace::TITLE_BAR + 4.,
        };
        let matches: Vec<_> = workspace
            .projects
            .iter()
            .filter(|p| {
                query.is_empty()
                    || p.name.to_lowercase().contains(&query)
                    || p.path.to_lowercase().contains(&query)
            })
            .map(|p| (p.clone(), workspace.filter.contains(&p.id)))
            .collect();
        let nothing = match (workspace.projects.is_empty(), matches.is_empty()) {
            (true, _) => Some("No projects added yet."),
            (_, true) => Some("No matching projects."),
            _ => None,
        };
        let mono = workspace.family.clone();

        let rows = matches.into_iter().map(|(project, on)| {
            let id = project.id.clone();
            div()
                .id(SharedString::from(project.id))
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(28.))
                .cursor_pointer()
                .hover(|style| style.bg(ui.list_active).text_color(ui.list_active_fg))
                .child(ui::checkbox(on))
                .child(match project.emoji {
                    Some(emoji) => div().w(px(16.)).child(emoji).into_any_element(),
                    None => icon("folder-open", 14., ui.accent_icon).into_any_element(),
                })
                .child(
                    div()
                        .flex_none()
                        .font_weight(FontWeight::MEDIUM)
                        .child(project.name),
                )
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .font_family(mono.clone())
                        .text_size(px(10.5))
                        .opacity(0.65)
                        .child(project.path.clone()),
                )
                .tip(project.path)
                .on_click(cx.listener(move |this, _, _, cx| {
                    let _ = this.workspace.update(cx, |workspace, cx| {
                        let filter = &mut workspace.filter;
                        match filter.iter().position(|project| *project == id) {
                            Some(at) => drop(filter.remove(at)),
                            None => filter.push(id.clone()),
                        }
                        cx.notify();
                    });
                    cx.notify();
                }))
        });
        let rows: Vec<_> = rows.collect();

        let footer = div()
            .flex()
            .justify_between()
            .px_3()
            .py(px(6.))
            .border_t_1()
            .border_color(ui.line_subtle)
            .bg(ui.header)
            .text_size(px(11.))
            .text_color(ui.fg_muted)
            .child(if selected > 0 {
                div()
                    .id("clear-filter")
                    .cursor_pointer()
                    .text_color(ui.accent_text)
                    .hover(|style| style.underline())
                    .child(format!("Clear filter ({selected} selected)"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        let _ = this.workspace.update(cx, |workspace, cx| {
                            workspace.filter.clear();
                            cx.notify();
                        });
                        cx.notify();
                    }))
                    .into_any_element()
            } else {
                "Unchecked = show all projects in Explorer".into_any_element()
            })
            .child(
                div()
                    .id("filter-open-folder")
                    .flex()
                    .items_center()
                    .gap_1()
                    .cursor_pointer()
                    .text_color(ui.fg_secondary)
                    .hover(|style| style.text_color(ui.fg))
                    .child(icon("folder-plus", 12., ui.fg_secondary))
                    .child("Open Folder")
                    .on_click(cx.listener(|this, _, window, cx| {
                        let _ = this.workspace.update(cx, |workspace, cx| {
                            workspace.close_filter(window, cx);
                            workspace.hint("addProject", cx);
                            workspace.pick_project(window, cx);
                        });
                    })),
            );

        div()
            .id("filter-backdrop")
            .occlude()
            .size_full()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(below))
            .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    this.close(window, cx);
                }
            }))
            .on_click(cx.listener(|this, _, window, cx| this.close(window, cx)))
            .child(
                div()
                    .id("filter")
                    .occlude()
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .flex()
                    .flex_col()
                    .w(px(460.))
                    .rounded(px(6.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(ui.line)
                    .bg(ui.surface)
                    .shadow_2xl()
                    .text_size(px(12.))
                    .text_color(ui.fg)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .px(px(10.))
                            .h(px(34.))
                            .border_b_1()
                            .border_color(ui.line_subtle)
                            .child(icon("search", 14., ui.fg_muted))
                            .child(self.query.clone())
                            .when(!query.is_empty(), |row| {
                                row.child(ui::icon_button("clear-query", "x", 18., false).on_click(
                                    cx.listener(|this, _, _, cx| {
                                        this.query.update(cx, |q, cx| q.set_text("", cx));
                                        cx.notify();
                                    }),
                                ))
                            }),
                    )
                    .child(
                        div()
                            .id("filter-projects")
                            .max_h(px(288.))
                            .py_1()
                            .overflow_y_scroll()
                            .children(rows)
                            .children(nothing.map(|text| {
                                div()
                                    .py_4()
                                    .flex()
                                    .justify_center()
                                    .text_color(ui.fg_muted)
                                    .child(text)
                            })),
                    )
                    .child(footer),
            )
            .into_any_element()
    }
}

impl Workspace {
    /// Drag and double click, as on any title bar. Windows does both by itself.
    pub(crate) fn title_area(&self, area: Stateful<Div>, cx: &mut Context<Self>) -> Stateful<Div> {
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
    pub(crate) fn window_buttons(&self, window: &Window, cx: &App) -> Option<Div> {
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

    /// The pill in the title bar that names the workspace and opens the project filter.
    fn command_center(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let open = self.project_filter.is_some();
        let keys = shortcuts::format(&self.keybindings, "openProjectFilter");
        let emoji = self.current_project().and_then(|p| p.emoji.clone());
        let name = self.current_name();
        let named = name.is_some();
        div()
            .id("command-center")
            .occlude()
            .flex()
            .w_full()
            .max_w(px(440.))
            .h(px(24.))
            .items_center()
            .justify_center()
            .gap(px(6.))
            .px(px(10.))
            .rounded(px(5.))
            .border_1()
            .cursor_pointer()
            .map(|pill| {
                if open {
                    pill.border_color(ui.accent).bg(ui.surface)
                } else {
                    pill.border_color(ui.line)
                        .bg(ui.input.opacity(0.7))
                        .hover(|style| style.border_color(ui.line_strong).bg(ui.surface_hover))
                }
            })
            .child(icon("search", 12., ui.fg_muted))
            .children(emoji)
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(if named { ui.fg } else { ui.fg_muted })
                    .child(name.unwrap_or("Orca Lite".into())),
            )
            .children(self.current_branch().map(|branch| {
                div()
                    .min_w_0()
                    .truncate()
                    .font_family(self.family.clone())
                    .text_size(px(11.))
                    .text_color(ui.fg_muted)
                    .child(format!("— {branch}"))
            }))
            .map(|pill| match (self.filter.len(), keys) {
                (0, Some(keys)) => pill.child(ui::kbd(keys, &self.family).ml_1()),
                (0, None) => pill,
                (count, _) => pill.child(
                    div()
                        .flex_none()
                        .ml_1()
                        .px(px(6.))
                        .rounded(px(3.))
                        .bg(ui.accent)
                        .text_color(ui.accent_fg)
                        .font_family(self.family.clone())
                        .text_size(px(10.5))
                        .child(count.to_string()),
                ),
            })
            .tip(self.tooltip("Filter projects in Explorer", "openProjectFilter"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.hint("openProjectFilter", cx);
                this.show_filter(window, cx);
            }))
    }

    pub fn render_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let (git, git_open) = (self.is_git(), self.git.is_some());
        let explorer = if self.sidebar_open { "Hide" } else { "Show" };
        let explorer = format!("{explorer} Primary Side Bar");
        let source_control = match (git, git_open) {
            (false, _) => "Source Control available for Git repositories".into(),
            (_, true) => self.tooltip("Hide Source Control Panel", "toggleGitPanel"),
            _ => self.tooltip("Show Source Control Panel", "toggleGitPanel"),
        };
        let controls = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .child(
                ui::icon_button("toggle-sidebar", "panel-left", 24., self.sidebar_open)
                    .occlude()
                    .tip(self.tooltip(&explorer, "toggleSidebar"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hint("toggleSidebar", cx);
                        this.toggle_sidebar(cx);
                    })),
            )
            .child(
                ui::enable(
                    ui::icon_button("toggle-git", "panel-right", 24., git_open),
                    git,
                )
                .occlude()
                .tip(source_control)
                .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx))),
            )
            .child(
                ui::icon_button("title-add", "folder-plus", 24., false)
                    .occlude()
                    .tip(self.tooltip("Open Project Folder", "addProject"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
            );
        let area = div()
            .id("title")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap_2()
            // Room for the traffic lights.
            .pl(px(if MAC { 78. } else { 8. }))
            .pr_2()
            .child(
                div()
                    .flex()
                    .flex_none()
                    .w(px(80.))
                    .child(self.navigation(cx)),
            )
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .justify_center()
                    .child(self.command_center(cx)),
            )
            .child(controls);
        div()
            .size_full()
            .flex()
            .bg(ui.titlebar)
            .border_b_1()
            .border_color(ui.line_subtle)
            .text_size(px(12.))
            .text_color(ui.fg_secondary)
            .child(self.title_area(area, cx))
            .children(self.window_buttons(window, cx))
            .into_any_element()
    }

    /// Back and forward through the workspaces shown, as in an editor.
    fn navigation(&self, cx: &mut Context<Self>) -> Div {
        let button = |id: &'static str, name: &'static str, forward: bool| {
            let enabled = self.can_navigate(forward);
            ui::enable(ui::icon_button(id, name, 24., false), enabled)
                .occlude()
                .tip(if forward { "Go Forward" } else { "Go Back" })
                .on_click(cx.listener(move |this, _, window, cx| {
                    if this.can_navigate(forward) {
                        this.navigate(forward, window, cx);
                    }
                }))
        };
        div()
            .flex()
            .items_center()
            .gap(px(2.))
            .child(button("back", "chevron-left", false))
            .child(button("forward", "chevron-right", true))
    }

    pub(crate) fn click_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_git() {
            self.hint("toggleGitPanel", cx);
            self.toggle_git(window, cx);
        }
    }

    pub fn click_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hint("addProject", cx);
        self.pick_project(window, cx);
    }

    pub(crate) fn click_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hint("openShortcuts", cx);
        self.show_shortcuts(window, cx);
    }

    pub fn render_activity(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let button = |id: &'static str, name: &'static str, active: bool| {
            div()
                .id(id)
                .group(id)
                .relative()
                .flex()
                .w_full()
                .h(px(48.))
                .items_center()
                .justify_center()
                .cursor_pointer()
                .when(active, |button| {
                    button.child(
                        div()
                            .absolute()
                            .top_0()
                            .bottom_0()
                            .left_0()
                            .w(px(2.))
                            .bg(ui.accent),
                    )
                })
                .child(ui::lit_icon(name, 21., id, active))
        };
        let git = self.is_git();
        let source_control = if git {
            self.tooltip("Source Control — Changes & History", "toggleGitPanel")
        } else {
            "Source Control (open a Git repository)".into()
        };
        let agents = self.overall(cx).map(|summary| {
            let (background, color) = match summary.state.status {
                AgentStatus::Waiting => (rgb(theme::AMBER), rgb(0)),
                AgentStatus::Working => (ui.accent, ui.accent_fg),
                _ => (rgb(theme::EMERALD), rgb(0)),
            };
            div()
                .absolute()
                .right(px(8.))
                .bottom(px(8.))
                .flex()
                .h(px(15.))
                .min_w(px(15.))
                .px(px(4.))
                .items_center()
                .justify_center()
                .rounded_full()
                .bg(background)
                .text_color(color)
                .font_family(self.family.clone())
                .font_weight(FontWeight::BOLD)
                .text_size(px(9.))
                .child(summary.count.to_string())
        });
        div()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.activitybar)
            .border_r_1()
            .border_color(ui.line_subtle)
            .child(
                button("explorer", "files", self.sidebar_open)
                    .tip(self.tooltip("Workspaces Explorer", "toggleSidebar"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hint("toggleSidebar", cx);
                        this.toggle_sidebar(cx);
                    })),
            )
            .child(
                ui::enable(
                    button("source-control", "git-branch", self.git.is_some()),
                    git,
                )
                .tip(source_control)
                .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx))),
            )
            .child(
                button("activity-add", "folder-plus", false)
                    .tip(self.tooltip("Open Project Folder", "addProject"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
            )
            .child(div().flex_1())
            .child(
                button("agents", "bot", false)
                    .children(agents)
                    .tip("Agent Status & Hooks")
                    .on_click(cx.listener(|this, _, window, cx| this.show_hooks(window, cx))),
            )
            .child(
                button("shortcuts", "keyboard", false)
                    .tip(self.tooltip("Keyboard Shortcuts", "openShortcuts"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_shortcuts(window, cx))),
            )
            .child(
                button("themes", "palette", false)
                    .mb_1()
                    .tip("Color Theme & Appearance")
                    .on_click(cx.listener(|this, _, window, cx| this.show_themes(window, cx))),
            )
            .into_any_element()
    }

    fn render_tab(&self, ix: usize, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let tab = self.spaces[&self.current].tabs[ix].read(cx);
        let status = tab.agent.status();
        let background = if active {
            rgb(theme::term().background)
        } else {
            ui.tab_inactive
        };
        let top = match status {
            AgentStatus::Waiting => rgb(theme::AMBER),
            AgentStatus::Done => rgb(theme::EMERALD),
            AgentStatus::Working => ui.accent,
            AgentStatus::Idle if active => ui.accent,
            AgentStatus::Idle => background,
        };
        let dot = match status {
            AgentStatus::Waiting => rgb(theme::AMBER),
            AgentStatus::Working => ui.accent_icon,
            _ if tab.exit.is_some() => ui.fg_muted,
            _ => rgb(theme::EMERALD),
        };
        let title = tab.title.clone();
        let badge = tab.agent.state().map(|state| badge(state, 1, Place::Tab));
        let rename = self.rename.as_ref().filter(|rename| rename.tab == ix);
        div()
            .id(ix)
            .group("tab")
            .relative()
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
            .when(!active, |tab| {
                tab.hover(|style| style.bg(ui.tab_hover).text_color(ui.fg_secondary))
                    .child(line_below())
            })
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .bg(top.opacity(if active { 1. } else { 0.75 })),
            )
            .child(div().size(px(6.)).flex_none().rounded_full().bg(dot))
            .child(icon("terminal", 14., ui.fg_muted))
            .child(match rename {
                Some(rename) => div()
                    .id("rename")
                    .flex()
                    .w(px(96.))
                    .px_1()
                    .py(px(1.))
                    .rounded(px(2.))
                    .border_1()
                    .border_color(ui.accent)
                    .bg(ui.input)
                    .on_click(|_, _, cx| cx.stop_propagation())
                    .on_key_down(cx.listener(|this, event: &gpui::KeyDownEvent, window, cx| {
                        if event.keystroke.key == "escape" {
                            cx.stop_propagation();
                            this.finish_rename(false, window, cx);
                        }
                    }))
                    .child(rename.field.clone()),
                None => div()
                    .id("tab-title")
                    .min_w_0()
                    .truncate()
                    .child(title)
                    .tip("Double-click to rename"),
            })
            .children(badge)
            .child(
                div()
                    .id("close")
                    .group("close")
                    .ml_auto()
                    .p(px(2.))
                    .rounded(px(3.))
                    .when(!active, |close| {
                        close
                            .invisible()
                            .group_hover("tab", |style| style.visible())
                    })
                    .hover(|style| style.bg(ui.surface_hover))
                    .child(ui::lit_icon("x", 12., "close", false))
                    .tip(self.tooltip("Close tab", "closeTab"))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.hint("closeTab", cx);
                        this.close_tab(ix, window, cx);
                    })),
            )
            .on_click(
                cx.listener(move |this, event: &gpui::ClickEvent, window, cx| {
                    if event.click_count() == 2 {
                        this.start_rename(ix, window, cx);
                    } else if this.rename.as_ref().is_none_or(|rename| rename.tab != ix) {
                        this.activate(ix, window, cx);
                    }
                }),
            )
    }

    pub fn render_tabs(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let (count, active) = self
            .spaces
            .get(&self.current)
            .map_or((0, 0), |space| (space.tabs.len(), space.active));
        let git_open = self.git.is_some();
        let tabs: Vec<_> = (0..count)
            .map(|ix| self.render_tab(ix, ix == active && !git_open, cx))
            .collect();
        let branch = self.current_branch().filter(|_| self.is_git());
        let keys = shortcuts::format(&self.keybindings, "toggleGitPanel");
        let action = if git_open {
            "Back to terminal"
        } else {
            "Open Source Control & Diff view"
        };
        div()
            .size_full()
            .flex()
            .bg(ui.tab_inactive)
            .text_size(px(12.))
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&self.tabs_scroll)
                    .children(tabs),
            )
            .child(
                div()
                    .id("new-tab")
                    .group("new-tab")
                    .relative()
                    .flex()
                    .flex_none()
                    .w(px(32.))
                    .items_center()
                    .justify_center()
                    .cursor_pointer()
                    .hover(|style| style.bg(ui.surface_hover))
                    .child(line_below())
                    .child(ui::lit_icon("plus", 14., "new-tab", false))
                    .tip(self.tooltip("New terminal tab", "newTab"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hint("newTab", cx);
                        this.open_tab(window, cx);
                    })),
            )
            .child(div().relative().flex_1().h_full().child(line_below()))
            .child({
                let folder = self.current.clone();
                let finder = if cfg!(target_os = "macos") {
                    "Reveal in Finder"
                } else {
                    "Reveal in File Manager"
                };
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .pl_1()
                    .child(line_below())
                    .child(
                        ui::icon_button("reveal-folder", "folder-open", 26., false)
                            .tip(finder)
                            .on_click(move |_, _, cx| {
                                cx.reveal_path(std::path::Path::new(&folder))
                            }),
                    )
            })
            .children(branch.map(|branch| {
                div()
                    .relative()
                    .flex()
                    .flex_none()
                    .items_center()
                    .px_2()
                    .child(line_below())
                    .child(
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
                                        .hover(|style| style.bg(ui.surface_hover).text_color(ui.fg))
                                }
                            })
                            .child(icon("git-branch", 14., ui.accent_icon))
                            .child(div().min_w_0().truncate().child(branch))
                            .children(keys.map(|keys| ui::kbd(keys, &self.family)))
                            .tip(self.tooltip(action, "toggleGitPanel"))
                            .on_click(
                                cx.listener(|this, _, window, cx| this.click_git(window, cx)),
                            ),
                    )
            }))
            .into_any_element()
    }

    /// What the agents are doing everywhere, or a way to set their hooks up.
    fn status_agents(&self, item: Stateful<Div>, cx: &App) -> Stateful<Div> {
        let ui = theme::ui();
        let Some(summary) = self.overall(cx) else {
            return item
                .gap_1()
                .text_color(ui.fg_muted)
                .child(icon("bot", 12., ui.fg_muted))
                .child("Hooks")
                .tip("Configure Agent Status Hooks");
        };
        let (count, color) = (summary.count, status_color(summary.state.status));
        let (mark, label, tip) = match summary.state.status {
            AgentStatus::Waiting => (
                div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
                "waiting",
                "Agents waiting for your reply — click to configure hooks",
            ),
            AgentStatus::Working => (
                ui::spinner(12., color).into_any_element(),
                "working",
                "Agents currently working — click to configure hooks",
            ),
            _ => (
                icon("check", 12., color).into_any_element(),
                "done",
                "Agents finished — click to configure hooks",
            ),
        };
        item.text_color(color)
            .child(mark)
            .child(format!("{count} {label}"))
            .tip(tip)
    }

    pub fn render_status(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let item = |id: &'static str| {
            let lit = match id {
                "status-workspace" => ui.badge_hover,
                _ => ui.surface_hover,
            };
            div()
                .id(id)
                .flex()
                .flex_none()
                .h_full()
                .items_center()
                .gap(px(6.))
                .px(px(10.))
                .cursor_pointer()
                .hover(|style| style.bg(lit))
        };
        let name = self.current_name();
        let workspace_tip = match &name {
            Some(name) => format!("Active workspace: {name} — click to open another folder"),
            None => "Open Project Folder".into(),
        };
        let pair = shortcuts::format_pair(&self.keybindings, "zoomIn", "zoomOut");
        let reset = shortcuts::format(&self.keybindings, "zoomReset");
        let zoom_tip = [
            pair.map(|keys| format!("{keys} to zoom")),
            Some(match reset {
                Some(keys) => format!("click or {keys} to reset"),
                None => "click to reset".into(),
            }),
        ];
        let zoom_tip: Vec<_> = zoom_tip.into_iter().flatten().collect();
        let tabs = self.spaces.get(&self.current).map_or(0, |s| s.tabs.len());
        let exit = self.active_tab().and_then(|tab| tab.read(cx).exit);
        let hint = self.shortcut_hint.as_ref().map(|(label, keys, _)| {
            div()
                .flex()
                .min_w_0()
                .items_center()
                .gap_2()
                .px(px(10.))
                .text_color(ui.fg_secondary)
                .child(icon("keyboard", 14., ui.accent_icon))
                .child(*label)
                .child(
                    ui::kbd(keys.clone(), &self.family)
                        .border_color(ui.line_strong)
                        .text_color(ui.fg),
                )
        });
        let branch = self.current_branch().filter(|_| self.is_git());
        let left = div()
            .flex()
            .h_full()
            .min_w_0()
            .items_center()
            .child(
                item("status-workspace")
                    .px_3()
                    .bg(ui.badge_bg)
                    .text_color(ui.badge_fg)
                    .font_weight(FontWeight::MEDIUM)
                    .child(icon("terminal", 14., ui.badge_fg))
                    .child(
                        div()
                            .max_w(px(140.))
                            .truncate()
                            .child(name.unwrap_or("Orca Lite".into())),
                    )
                    .tip(self.tooltip(&workspace_tip, "addProject"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
            )
            .children(branch.map(|branch| {
                let tip = "Toggle Source Control — Changes & History";
                item("status-branch")
                    .max_w(px(200.))
                    .child(icon("git-branch", 14., ui.statusbar_fg))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .font_family(self.family.clone())
                            .text_size(px(11.))
                            .child(branch),
                    )
                    .tip(self.tooltip(tip, "toggleGitPanel"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx)))
            }))
            .child(
                self.status_agents(item("status-agents"), cx)
                    .on_click(cx.listener(|this, _, window, cx| this.show_hooks(window, cx))),
            );
        let right = div()
            .flex()
            .flex_none()
            .h_full()
            .items_center()
            .map(|right| match exit {
                Some(code) => right.child(
                    item("restart")
                        .text_color(rgb(theme::AMBER))
                        .child(icon("rotate-cw", 12., rgb(theme::AMBER)))
                        .child(code.map_or("Exited".into(), |code| format!("Exited ({code})")))
                        .tip("Shell exited — click to restart terminal")
                        .on_click(cx.listener(|this, _, _, cx| {
                            if let Some(tab) = this.active_tab().cloned() {
                                tab.update(cx, |tab, cx| tab.restart(cx));
                                cx.notify();
                            }
                        })),
                ),
                None if tabs > 0 => {
                    let text = match tabs {
                        1 => "1 Terminal".into(),
                        _ => format!("{tabs} Terminals"),
                    };
                    right.child(div().px_2().text_color(ui.fg_muted).child(text))
                }
                None => right,
            })
            .child(
                item("zoom")
                    .font_family(self.family.clone())
                    .text_size(px(11.))
                    .child(format!("{}px", self.font_size))
                    .tip(format!("Terminal font size ({})", zoom_tip.join(", ")))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hint("zoomReset", cx);
                        this.zoom(DEFAULT_FONT_SIZE, cx);
                    })),
            )
            .child(
                item("status-theme")
                    .child(icon("palette", 14., ui.statusbar_fg))
                    .child(theme::active().name)
                    .tip("Change Color Theme")
                    .on_click(cx.listener(|this, _, window, cx| this.show_themes(window, cx))),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .justify_between()
            .bg(ui.statusbar)
            .border_t_1()
            .border_color(ui.line_subtle)
            .text_size(px(12.))
            .text_color(ui.statusbar_fg)
            .child(left)
            .children(hint)
            .child(right)
            .into_any_element()
    }

    /// The welcome screen, or a workspace whose last tab was closed.
    pub fn render_empty(&self, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        if !self.current.is_empty() {
            return div()
                .size_full()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .bg(rgb(theme::term().background))
                .text_size(px(12.))
                .text_color(ui.fg_muted)
                .child(icon("terminal", 32., ui.fg_muted))
                .child("No terminal tabs open in this workspace.")
                .child(
                    ui::button(
                        "empty-new-tab",
                        self.tooltip("New Terminal", "newTab"),
                        ui::Kind::Primary,
                        true,
                    )
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hint("newTab", cx);
                        this.open_tab(window, cx);
                    })),
                )
                .into_any_element();
        }
        let start = |id: &'static str, name: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .px(px(6.))
                .py_1()
                .rounded(px(3.))
                .cursor_pointer()
                .text_color(ui.accent_text)
                .hover(|style| style.bg(ui.surface_hover))
                .child(icon(name, 16., ui.accent_text))
                .child(label)
        };
        let keys = &self.keybindings;
        let single = [
            ("Open Project Folder", "addProject"),
            ("Filter Explorer Projects", "openProjectFilter"),
            ("Toggle Primary Side Bar", "toggleSidebar"),
            ("Toggle Source Control", "toggleGitPanel"),
            ("New Terminal Tab", "newTab"),
            ("Close Active Tab", "closeTab"),
        ];
        let pairs = [
            ("Switch Worktree", "prevWorktree", "nextWorktree"),
            ("Switch Project", "prevProject", "nextProject"),
            ("Zoom Terminal In / Out", "zoomIn", "zoomOut"),
        ];
        let rows = single
            .map(|(label, id)| (label, shortcuts::labels(keys, id)))
            .into_iter()
            .chain(pairs.map(|(label, a, b)| {
                let pair = shortcuts::format_pair(keys, a, b);
                (label, pair.into_iter().collect())
            }));
        let heading = |text: &'static str| {
            div()
                .mb_3()
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .text_color(ui.fg)
                .child(text)
        };
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .px_8()
            .text_size(px(12.))
            .child(
                div()
                    .w_full()
                    .max_w(px(600.))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_3()
                            .mb_8()
                            .child(
                                div()
                                    .flex()
                                    .size(px(40.))
                                    .items_center()
                                    .justify_center()
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(ui.line)
                                    .bg(ui.surface)
                                    .child(icon("terminal", 20., ui.accent_icon)),
                            )
                            .child(
                                div()
                                    .child(
                                        div()
                                            .text_size(px(22.))
                                            .font_weight(FontWeight::LIGHT)
                                            .text_color(ui.fg)
                                            .child("Orca Lite"),
                                    )
                                    .child(div().text_color(ui.fg_muted).child(
                                        "Fast Native Workspaces, Terminals & Git Worktrees",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .gap_8()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .gap(px(6.))
                                    .child(heading("Start"))
                                    .child(
                                        start("start-open", "folder-plus", "Open Folder...")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.click_add(window, cx)
                                            })),
                                    )
                                    .child(
                                        start("start-theme", "palette", "Color Theme...").on_click(
                                            cx.listener(|this, _, window, cx| {
                                                this.show_themes(window, cx)
                                            }),
                                        ),
                                    )
                                    .child(
                                        start("start-hooks", "bot", "Configure Agent Hooks...")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.show_hooks(window, cx)
                                            })),
                                    )
                                    .child(
                                        start("start-keys", "keyboard", "Keyboard Shortcuts...")
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.click_shortcuts(window, cx)
                                            })),
                                    ),
                            )
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .flex_1()
                                    .gap(px(10.))
                                    .text_color(ui.fg_muted)
                                    .child(heading("Keyboard Shortcuts").mb_0())
                                    .children(rows.map(|(label, keys)| {
                                        let caps =
                                            keys.into_iter().map(|key| ui::kbd(key, &self.family));
                                        div()
                                            .flex()
                                            .justify_between()
                                            .child(label)
                                            .child(div().flex().gap_1().children(caps))
                                    })),
                            ),
                    ),
            )
            .into_any_element()
    }

    pub fn render_toast(&self) -> Option<Div> {
        let ui = theme::ui();
        let (text, _) = self.toast.as_ref()?;
        Some(
            div()
                .absolute()
                .map(|toast| match self.layout {
                    // Above the bar under the terminal, which it would hide.
                    Layout::Minimal => toast.bottom(px(CARD_MARGIN + BAR + 12.)).right(px(28.)),
                    Layout::Classic => toast.bottom_3().right_3(),
                })
                .flex()
                .items_center()
                .gap_2()
                .max_w(px(384.))
                .px_3()
                .py_2()
                .rounded(px(4.))
                .border_1()
                .border_color(ui.line)
                .bg(ui.surface)
                .shadow_2xl()
                .text_size(px(12.))
                .text_color(ui.fg)
                .child(icon("info", 14., ui.accent_icon))
                .child(div().min_w_0().child(text.clone())),
        )
    }

    /// The project filter and the "..." menu of a project, over everything but dialogs.
    pub fn render_popups(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let layer = div().absolute().top_0().left_0().size_full();
        if let Some(filter) = &self.project_filter {
            let popup = deferred(layer.child(filter.clone())).with_priority(1);
            return Some(popup.into_any_element());
        }
        let ui = theme::ui();
        let (id, at) = self.project_menu.clone()?;
        let entry = |key: &'static str, name: &'static str, label: &'static str, color| {
            div()
                .id(key)
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(26.))
                .cursor_pointer()
                .child(icon(name, 14., color))
                .child(label)
        };
        let act = |run: fn(&mut Self, &str, &mut Window, &mut Context<Self>)| {
            let id = id.clone();
            cx.listener(move |this: &mut Self, _: &gpui::ClickEvent, window, cx| {
                cx.stop_propagation();
                this.project_menu = None;
                run(this, &id, window, cx);
                cx.notify();
            })
        };
        let lit = |entry: Stateful<Div>| {
            entry.hover(|style| style.bg(ui.list_active).text_color(ui.list_active_fg))
        };
        let menu = div()
            .id("project-menu")
            .occlude()
            .w(px(176.))
            .py_1()
            .rounded(px(4.))
            .border_1()
            .border_color(ui.line)
            .bg(ui.surface)
            .shadow_xl()
            .text_size(px(12.))
            .text_color(ui.fg)
            .child(
                lit(entry(
                    "menu-refresh",
                    "refresh-cw",
                    "Refresh Git Status",
                    ui.fg_secondary,
                ))
                .on_click(act(|this, id, window, cx| {
                    this.refresh_project(id, window, cx)
                })),
            )
            .child(
                lit(entry(
                    "menu-icon",
                    "smile-plus",
                    "Change Icon...",
                    rgb(theme::AMBER),
                ))
                .on_click(act(|this, id, window, cx| this.show_emoji(id, window, cx))),
            )
            .child(div().my_1().h(px(1.)).bg(ui.line_subtle))
            .child(
                entry("menu-remove", "trash-2", "Remove Folder", ui.danger_text)
                    .text_color(ui.danger_text)
                    .hover(|style| style.bg(ui.danger_soft))
                    .on_click(act(|this, id, window, cx| {
                        this.remove_project(id, window, cx)
                    })),
            );
        let close = cx.listener(|this, _: &gpui::MouseDownEvent, _, cx| {
            this.project_menu = None;
            cx.notify();
        });
        let popup = layer
            .occlude()
            .on_mouse_down(MouseButton::Left, close)
            .child(
                anchored()
                    .anchor(Anchor::TopRight)
                    .position(at)
                    .snap_to_window_with_margin(px(8.))
                    .child(menu.on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())),
            );
        Some(deferred(popup).with_priority(1).into_any_element())
    }
}

/// The edge of the tab strip, which the active tab interrupts.
fn line_below() -> Div {
    div()
        .absolute()
        .bottom_0()
        .left_0()
        .right_0()
        .h(px(1.))
        .bg(theme::ui().line_subtle)
}
