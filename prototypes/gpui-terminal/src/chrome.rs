//! Everything around the terminal except the explorer: title bar and its project filter,
//! the workspace header with its tabs, welcome screen and toast.

use crate::{
    agent::AgentStatus,
    commands::MAC,
    icons::icon,
    shortcuts,
    sidebar::{badge, status_color, Place},
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Tip},
    workspace::{Workspace, CARD_MARGIN},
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
            .pt(px(crate::workspace::TITLE_BAR + 4.))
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

    /// Back and forward through the workspaces shown, in one rounded pill.
    fn navigation(&self, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let button = |id: &'static str, name: &'static str, forward: bool| {
            let enabled = self.can_navigate(forward);
            let color = if enabled {
                ui.fg_secondary
            } else {
                ui.fg_muted
            };
            div()
                .id(id)
                .occlude()
                .flex()
                .size(px(24.))
                .items_center()
                .justify_center()
                .rounded_full()
                .when(enabled, |button| {
                    button
                        .cursor_pointer()
                        .hover(|style| style.bg(ui.fg.opacity(0.08)))
                })
                .when(!enabled, |button| button.opacity(0.45))
                .child(icon(name, 15., color))
                .tip(if forward { "Forward" } else { "Back" })
                .on_click(
                    cx.listener(move |this, _, window, cx| this.navigate(forward, window, cx)),
                )
        };
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .p(px(2.))
            .rounded_full()
            .border_1()
            .border_color(ui.line)
            .child(button("back", "chevron-left", false))
            .child(div().w(px(1.)).h(px(14.)).bg(ui.line))
            .child(button("forward", "chevron-right", true))
    }

    /// Color of the dot beside the workspace's name: what its visible tab is doing.
    fn presence(&self, cx: &App) -> (gpui::Hsla, &'static str) {
        let ui = theme::ui();
        let Some(tab) = self.active_tab() else {
            return (ui.fg_muted.into(), "No terminal");
        };
        let tab = tab.read(cx);
        match (tab.agent.status(), tab.exit) {
            (AgentStatus::Waiting, _) => (rgb(theme::AMBER).into(), "Waiting for your reply"),
            (AgentStatus::Working, _) => (ui.accent_text.into(), "Agent working"),
            (AgentStatus::Done, _) => (rgb(theme::EMERALD).into(), "Agent done"),
            (_, Some(_)) => (ui.fg_muted.into(), "Exited"),
            _ => (rgb(theme::EMERALD).into(), "Running"),
        }
    }

    /// The pill in the title bar that names the workspace and opens the project filter.
    fn command_center(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let open = self.project_filter.is_some();
        let emoji = self.current_project().and_then(|p| p.emoji.clone());
        let name = self.current_name();
        let named = name.is_some();
        let (dot, _) = self.presence(cx);
        div()
            .id("command-center")
            .occlude()
            .flex()
            .flex_none()
            .max_w(px(360.))
            .h(px(30.))
            .items_center()
            .gap(px(7.))
            .pl(px(10.))
            .pr(px(12.))
            .rounded_full()
            .border_1()
            .cursor_pointer()
            .map(|pill| {
                if open {
                    pill.border_color(ui.accent).bg(ui.fg.opacity(0.06))
                } else {
                    pill.border_color(ui.line)
                        .hover(|style| style.bg(ui.fg.opacity(0.06)))
                }
            })
            .child(match emoji {
                Some(emoji) => div().text_size(px(14.)).child(emoji).into_any_element(),
                None => icon("terminal", 15., ui.accent_icon).into_any_element(),
            })
            .when(named, |pill| {
                pill.child(div().size(px(8.)).flex_none().rounded_full().bg(dot))
            })
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(if named { ui.fg } else { ui.fg_muted })
                    .child(name.unwrap_or("Orca Lite".into())),
            )
            .tip(self.tooltip("Filter projects in Explorer", "openProjectFilter"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.hint("openProjectFilter", cx);
                this.show_filter(window, cx);
            }))
    }

    /// What the agents are doing everywhere, as a link to their hooks.
    fn agents_link(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
        let summary = self.overall(cx)?;
        let (count, color) = (summary.count, status_color(summary.state.status));
        let (mark, label, tip) = match summary.state.status {
            AgentStatus::Waiting => (
                div()
                    .size(px(7.))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
                "waiting",
                "Agents waiting for your reply — click to configure hooks",
            ),
            AgentStatus::Working => (
                ui::spinner(13., color).into_any_element(),
                "working",
                "Agents currently working — click to configure hooks",
            ),
            _ => (
                icon("check", 13., color).into_any_element(),
                "done",
                "Agents finished — click to configure hooks",
            ),
        };
        Some(
            div()
                .id("title-agents")
                .occlude()
                .flex()
                .items_center()
                .gap(px(6.))
                .px_2()
                .h(px(26.))
                .rounded(px(5.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(color)
                .hover(|style| style.bg(theme::ui().fg.opacity(0.06)))
                .child(mark)
                .child(format!("{count} {label}"))
                .tip(tip)
                .on_click(cx.listener(|this, _, window, cx| this.show_hooks(window, cx))),
        )
    }

    pub fn render_title(&mut self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let explorer = if self.sidebar_open { "Hide" } else { "Show" };
        let explorer = format!("{explorer} Primary Side Bar");
        let hint = self.shortcut_hint.as_ref().map(|(label, keys, _)| {
            div()
                .flex()
                .flex_none()
                .items_center()
                .gap_2()
                .text_size(px(12.))
                .text_color(ui.fg_secondary)
                .child(icon("keyboard", 14., ui.accent_icon))
                .child(*label)
                .child(ui::kbd(keys.clone(), &self.family).text_color(ui.fg))
        });
        let right = match hint {
            Some(hint) => Some(hint.into_any_element()),
            None => self.agents_link(cx).map(IntoElement::into_any_element),
        };
        let area = div()
            .id("title")
            .flex()
            .flex_1()
            .min_w_0()
            .h_full()
            .items_center()
            .gap_2()
            // Room for the traffic lights.
            .pl(px(if MAC { 80. } else { 10. }))
            .pr_3()
            .child(
                ui::icon_button("toggle-sidebar", "panel-left", 26., self.sidebar_open)
                    .occlude()
                    .tip(self.tooltip(&explorer, "toggleSidebar"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.hint("toggleSidebar", cx);
                        this.toggle_sidebar(cx);
                    })),
            )
            .child(self.navigation(cx))
            .child(self.command_center(cx))
            .child(div().flex_1())
            .children(right);
        div()
            .size_full()
            .flex()
            .bg(ui.titlebar)
            .border_b_1()
            .border_color(ui.line_subtle)
            .text_color(ui.fg_secondary)
            .child(self.title_area(area, cx))
            .children(self.window_buttons(window, cx))
            .into_any_element()
    }

    fn click_git(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_git() {
            self.hint("toggleGitPanel", cx);
            self.toggle_git(window, cx);
        }
    }

    pub fn click_add(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hint("addProject", cx);
        self.pick_project(window, cx);
    }

    pub fn click_shortcuts(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hint("openShortcuts", cx);
        self.show_shortcuts(window, cx);
    }

    fn render_tab(&self, ix: usize, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let tab = self.spaces[&self.current].tabs[ix].read(cx);
        let status = tab.agent.status();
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
            .gap(px(7.))
            .h_full()
            .max_w(px(240.))
            .cursor_pointer()
            .text_color(if active { ui.fg } else { ui.fg_muted })
            .when(active, |tab| tab.font_weight(FontWeight::MEDIUM))
            .when(!active, |tab| {
                tab.hover(|style| style.text_color(ui.fg_secondary))
            })
            .child(
                div()
                    .absolute()
                    .bottom_0()
                    .left_0()
                    .right_0()
                    .h(px(2.))
                    .rounded_full()
                    .when(active, |line| line.bg(ui.accent)),
            )
            .child(div().size(px(6.)).flex_none().rounded_full().bg(dot))
            .child(match rename {
                Some(rename) => div()
                    .id("rename")
                    .flex()
                    .w(px(110.))
                    .px_1()
                    .py(px(1.))
                    .rounded(px(3.))
                    .border_1()
                    .border_color(ui.accent)
                    .bg(ui.input)
                    .font_weight(FontWeight::NORMAL)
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
                    .p(px(2.))
                    .rounded(px(3.))
                    .invisible()
                    .group_hover("tab", |style| style.visible())
                    .hover(|style| style.bg(ui.fg.opacity(0.08)))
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

    /// The workspace's name, where it is and what it is doing, its actions and its tabs.
    pub fn render_header(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let (count, active) = self
            .spaces
            .get(&self.current)
            .map_or((0, 0), |space| (space.tabs.len(), space.active));
        let git_open = self.git.is_some();
        let tabs: Vec<_> = (0..count)
            .map(|ix| self.render_tab(ix, ix == active && !git_open, cx))
            .collect();
        let git = self.is_git();
        let emoji = self.current_project().and_then(|p| p.emoji.clone());
        let name = self.current_name().unwrap_or_default();
        let home = std::env::var("HOME").unwrap_or_default();
        let place = match self.current.strip_prefix(&home) {
            Some(rest) if !home.is_empty() => format!("~{rest}"),
            _ => self.current.clone(),
        };
        let (color, status) = self.presence(cx);
        let terminals = match count {
            1 => "1 terminal".to_string(),
            n => format!("{n} terminals"),
        };
        let dot = || div().flex_none().child("·");
        let subtitle = div()
            .flex()
            .min_w_0()
            .items_center()
            .gap(px(6.))
            .h(px(18.))
            .text_size(px(12.5))
            .line_height(px(18.))
            .text_color(ui.fg_muted)
            .children(self.current_branch().filter(|_| git).map(|branch| {
                div()
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap_1()
                    .child(icon("git-branch", 12., ui.fg_muted))
                    .child(branch)
            }))
            .when(git, |row| row.child(dot()))
            .child(div().min_w_0().truncate().child(place))
            .child(dot())
            .child(div().flex_none().child(terminals))
            .child(dot())
            .child(div().flex_none().text_color(color).child(status));
        let link = |id: &'static str, label: &'static str, framed: bool, on: bool| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .h(px(26.))
                .px(px(8.))
                .rounded(px(5.))
                .border_1()
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(ui.accent_text)
                .map(|link| match (on, framed) {
                    (true, _) => link.border_color(ui.accent_ring).bg(ui.accent_soft),
                    (_, true) => link
                        .border_color(ui.line)
                        .hover(|style| style.bg(ui.fg.opacity(0.06))),
                    _ => link
                        .border_color(gpui::transparent_black())
                        .hover(|style| style.bg(ui.fg.opacity(0.06))),
                })
                .child(label)
        };
        let actions = div()
            .flex()
            .flex_none()
            .items_center()
            .gap_2()
            .child(
                link("header-new-tab", "New Terminal", true, false)
                    .tip(self.tooltip("New terminal tab", "newTab"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hint("newTab", cx);
                        this.open_tab(window, cx);
                    })),
            )
            .when(git, |actions| {
                let label = if git_open { "Changes: On" } else { "Changes" };
                let tip = if git_open {
                    "Back to terminal"
                } else {
                    "Open Source Control & Diff view"
                };
                actions.child(
                    link("header-git", label, true, git_open)
                        .tip(self.tooltip(tip, "toggleGitPanel"))
                        .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx))),
                )
            })
            .when_some(
                self.current_project().map(|p| p.id.clone()),
                |actions, id| {
                    actions.child(
                        link("header-options", "Options", false, false)
                            .tip("Project options")
                            .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                                let at = event.position() + gpui::point(px(8.), px(14.));
                                this.project_menu = Some((id.clone(), at));
                                cx.notify();
                            })),
                    )
                },
            );
        let title = div()
            .flex()
            .items_center()
            .gap_2()
            .h(px(26.))
            .text_size(px(19.))
            .line_height(px(26.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_color(ui.fg)
            .children(emoji)
            .child(div().min_w_0().truncate().child(name));
        div()
            .size_full()
            .flex()
            .flex_col()
            .px(px(CARD_MARGIN + 6.))
            .pt(px(16.))
            .child(
                div()
                    .flex()
                    .items_start()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(title)
                            .child(subtitle),
                    )
                    .child(actions),
            )
            .child(
                div()
                    .flex()
                    .flex_none()
                    .h(px(32.))
                    .mt(px(8.))
                    .items_center()
                    .gap(px(8.))
                    .text_size(px(13.))
                    .child(
                        div()
                            .id("tabs")
                            .flex()
                            .min_w_0()
                            .h_full()
                            .gap(px(18.))
                            .overflow_x_scroll()
                            .track_scroll(&self.tabs_scroll)
                            .children(tabs),
                    )
                    .child(
                        ui::icon_button("new-tab", "plus", 24., false)
                            .tip(self.tooltip("New terminal tab", "newTab"))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.hint("newTab", cx);
                                this.open_tab(window, cx);
                            })),
                    ),
            )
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
                .bottom_3()
                .right_3()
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
