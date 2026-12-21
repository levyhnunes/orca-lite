//! The explorer: projects, their worktrees, and what the agents in each are doing.

use crate::{
    agent::{AgentState, AgentStatus, AgentStatusReason},
    git::WorktreeInfo,
    icons::icon,
    shortcuts,
    store::Project,
    theme,
    ui::{self, Tip},
    workspace::{Workspace, DEFAULT_SIDEBAR},
};
use gpui::{
    div, point, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, EmptyView, FontWeight,
    Hsla, SharedString, Stateful, Window,
};

/// Dragged while resizing the sidebar.
pub struct SidebarEdge;

/// Where a status badge goes; the names differ.
#[derive(Clone, Copy, PartialEq)]
pub enum Place {
    Tab,
    Sidebar,
}

pub fn status_color(status: AgentStatus) -> Hsla {
    match status {
        AgentStatus::Waiting => rgb(theme::AMBER).into(),
        AgentStatus::Working => theme::ui().accent_text.into(),
        _ => rgb(theme::EMERALD).into(),
    }
}

fn describe(state: &AgentState, count: usize) -> String {
    let agent = state.agent.as_ref().map(|agent| format!("{agent}: "));
    let detail = match (&state.message, state.reason, state.status) {
        (Some(message), ..) => message,
        (_, Some(AgentStatusReason::Permission), _) => "Waiting for permission",
        (_, Some(AgentStatusReason::Question), _) => "Waiting for your reply",
        (_, Some(AgentStatusReason::Error), _) => "Execution stopped with an error",
        (_, _, AgentStatus::Waiting) => "Waiting for your reply",
        (_, _, AgentStatus::Working) => "Agent working",
        _ => "Work completed",
    };
    let tabs = (count > 1).then(|| format!(" ({count} tabs)"));
    [agent.as_deref(), Some(detail), tabs.as_deref()]
        .into_iter()
        .flatten()
        .collect()
}

pub fn badge(state: &AgentState, count: usize, place: Place) -> Stateful<Div> {
    let (ui, color) = (theme::ui(), status_color(state.status));
    let tint = |hex: u32, alpha| theme::tint(hex, alpha);
    let (label, background, ring) = match state.status {
        AgentStatus::Waiting => ("Reply", tint(theme::AMBER, 0x26), tint(theme::AMBER, 0x66)),
        AgentStatus::Working if place == Place::Tab => ("Working", ui.accent_soft, ui.accent_ring),
        AgentStatus::Working => ("Active", ui.accent_soft, ui.accent_ring),
        _ => (
            "Done",
            tint(theme::EMERALD, 0x26),
            tint(theme::EMERALD, 0x59),
        ),
    };
    div()
        .id("agent")
        .flex()
        .flex_none()
        .items_center()
        .gap_1()
        .px(px(5.))
        .h(px(16.))
        .rounded(px(3.))
        .border_1()
        .border_color(ring)
        .bg(background)
        .text_color(color)
        .text_size(px(10.))
        .font_weight(FontWeight::MEDIUM)
        .child(match state.status {
            AgentStatus::Done => icon("check", 10., color).into_any_element(),
            AgentStatus::Working => ui::spinner(10., ui.accent_icon).into_any_element(),
            _ => div()
                .size(px(6.))
                .rounded_full()
                .bg(color)
                .into_any_element(),
        })
        .child(label)
        .when(count > 1, |badge| badge.child(count.to_string()))
        .tip(describe(state, count))
}

pub fn worktree_label(worktree: &WorktreeInfo) -> String {
    match &worktree.branch {
        Some(branch) => branch.clone(),
        None if worktree.is_detached => format!("detached @ {}", worktree.head),
        None => worktree.path.clone(),
    }
}

impl Workspace {
    /// Agent badge, or the number of open tabs, for one or more workspaces.
    fn status_slot(&self, paths: &[&str], cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(summary) = self.summary(paths.iter().copied(), cx) {
            let badge = badge(&summary.state, summary.count, Place::Sidebar);
            return Some(badge.into_any_element());
        }
        let spaces = paths.iter().filter_map(|path| self.spaces.get(*path));
        let tabs: usize = spaces.map(|space| space.tabs.len()).sum();
        let ui = theme::ui();
        (tabs > 0).then(|| {
            div()
                .id("tab-count")
                .flex_none()
                .text_color(ui.fg_muted)
                .text_size(px(11.5))
                .child(tabs.to_string())
                .tip(match tabs {
                    1 => "1 terminal open".to_string(),
                    _ => format!("{tabs} terminals open"),
                })
                .into_any_element()
        })
    }

    /// A rounded row inset from the edges; the current one is filled.
    fn tree_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
        let ui = theme::ui();
        div()
            .id(id.clone())
            .group(id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(9.))
            .mx_2()
            .h(px(if self.comfortable { 32. } else { 28. }))
            .px(px(9.))
            .rounded(px(6.))
            .text_size(px(13.))
            .cursor_pointer()
            .map(|row| {
                if active {
                    row.bg(ui.fg.opacity(0.12)).text_color(ui.fg)
                } else {
                    row.text_color(ui.fg_secondary)
                        .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg))
                }
            })
    }

    /// A row below a project, its icon under the project's name.
    fn nested_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
        self.tree_row(id, active).pl(px(34.))
    }

    /// The row of a worktree, or of the project's own folder when `extra` is `None`.
    fn worktree_row(
        &self,
        project: &Project,
        extra: Option<&WorktreeInfo>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = theme::ui();
        let path = extra.map_or(&project.path, |w| &w.path).clone();
        let active = self.current == path;
        let group = SharedString::from(format!("wt:{path}"));
        let (name, label) = match extra {
            Some(worktree) => ("git-fork", worktree_label(worktree)),
            None => {
                let repo = self.repos.get(&project.id);
                let main = repo.and_then(|repo| {
                    let mut all = repo.worktrees.iter();
                    let own = all.clone().find(|w| w.path == project.path);
                    own.or_else(|| all.find(|w| w.is_main))
                });
                let branch = main.and_then(|w| w.branch.clone());
                let label = branch
                    .or_else(|| repo.and_then(|repo| repo.current_branch.clone()))
                    .or_else(|| main.filter(|w| w.is_detached).map(worktree_label));
                ("git-branch", label.unwrap_or("HEAD".into()))
            }
        };
        let color = if active { ui.fg } else { ui.fg_muted };
        self.nested_row(group.clone(), active)
            .when(active, |row| row.font_weight(FontWeight::MEDIUM))
            .child(icon(name, 14., color))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(self.status_slot(&[&path], cx).map(|slot| {
                // The trash icon takes its place under the pointer.
                div().child(slot).when(extra.is_some(), |slot| {
                    slot.group_hover(group.clone(), |style| style.invisible())
                })
            }))
            .when_some(extra.cloned(), |row, worktree| {
                let project = project.clone();
                row.child(
                    div()
                        .id("remove")
                        .absolute()
                        .right(px(6.))
                        .p(px(2.))
                        .rounded(px(3.))
                        .invisible()
                        .group_hover(group, |style| style.visible())
                        .hover(|style| style.bg(ui.danger_soft))
                        .child(icon("trash-2", 13., ui.fg_muted))
                        .tip("Remove worktree")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.confirm_removal(project.clone(), worktree.clone(), window, cx);
                        })),
                )
            })
            .tip(match extra {
                Some(_) => path.clone(),
                None => format!("Root worktree — {path}"),
            })
            .on_click(
                cx.listener(move |this, _, window, cx| this.select_by_click(&path, window, cx)),
            )
    }

    fn project_header(
        &self,
        project: &Project,
        is_git: bool,
        expanded: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = theme::ui();
        let extra = self.extra_worktrees(project);
        let own = std::iter::once(project.path.as_str());
        let paths: Vec<&str> = own.chain(extra.iter().map(|w| w.path.as_str())).collect();
        let active = !expanded && paths.contains(&self.current.as_str());
        let group = SharedString::from(format!("project:{}", project.id));
        let menu_open = matches!(&self.project_menu, Some((id, _)) if *id == project.id);
        let action = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .group(id)
                .flex_none()
                .p(px(2.))
                .rounded(px(3.))
                .hover(|style| style.bg(ui.fg.opacity(0.1)))
                .child(ui::lit_icon(name, 14., id, false))
        };
        let toggle = |this: &mut Self, id: &str, cx: &mut Context<Self>| {
            if !this.collapsed.remove(id) {
                this.collapsed.insert(id.to_string());
            }
            cx.notify();
        };
        let (id, path) = (project.id.clone(), project.path.clone());
        let folder = if expanded { "folder-open" } else { "folder" };
        self.tree_row(group.clone(), active)
            .when(!active, |row| row.text_color(ui.fg))
            .when(!active && menu_open, |row| row.bg(ui.fg.opacity(0.06)))
            .child(
                div()
                    .id("emoji")
                    .flex()
                    .flex_none()
                    .size(px(18.))
                    .items_center()
                    .justify_center()
                    .rounded(px(3.))
                    .hover(|style| style.bg(ui.fg.opacity(0.1)))
                    .text_size(px(14.))
                    .child(match &project.emoji {
                        Some(emoji) => emoji.clone().into_any_element(),
                        None => icon(folder, 16., ui.fg_secondary).into_any_element(),
                    })
                    .tip(match project.emoji {
                        Some(_) => "Change project emoji",
                        None => "Pick project emoji",
                    })
                    .on_click(cx.listener({
                        let id = id.clone();
                        move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.show_emoji(&id, window, cx);
                        }
                    })),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(project.name.clone()),
            )
            .when(!expanded && !menu_open, |row| {
                row.children(self.status_slot(&paths, cx).map(|slot| {
                    div()
                        .child(slot)
                        .group_hover(group.clone(), |style| style.invisible())
                }))
            })
            .child(
                div()
                    .absolute()
                    .right(px(6.))
                    .flex()
                    .gap(px(2.))
                    .when(is_git, |actions| {
                        let chevron = if expanded {
                            "chevron-down"
                        } else {
                            "chevron-right"
                        };
                        actions.child(div().p(px(2.)).child(icon(chevron, 14., ui.fg_muted)))
                    })
                    .when(!menu_open, |actions| {
                        actions
                            .invisible()
                            .group_hover(group, |style| style.visible())
                    })
                    .when(is_git, |actions| {
                        let id = id.clone();
                        actions.child(
                            action("add-worktree", "git-branch-plus")
                                .tip("New Git Worktree")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.new_worktree(&id, window, cx);
                                })),
                        )
                    })
                    .child(
                        action("options", "ellipsis")
                            .tip("Project options")
                            .on_click(cx.listener({
                                let id = id.clone();
                                move |this, event: &ClickEvent, _, cx| {
                                    cx.stop_propagation();
                                    let at = event.position() + point(px(8.), px(12.));
                                    this.project_menu = Some((id.clone(), at));
                                    cx.notify();
                                }
                            })),
                    ),
            )
            .tip(path.clone())
            .on_click(cx.listener(move |this, _, window, cx| {
                if is_git {
                    toggle(this, &id, cx);
                } else {
                    this.select_by_click(&path, window, cx);
                }
            }))
    }

    /// Every row of the tree in order, and the index of the current workspace's.
    fn tree(&self, cx: &mut Context<Self>) -> (Vec<Stateful<Div>>, Option<usize>) {
        let ui = theme::ui();
        let (mut rows, mut current) = (Vec::new(), None);
        for project in self.visible_projects() {
            let is_git = self.repos.get(&project.id).is_some_and(|r| r.is_git_repo);
            let expanded = is_git && !self.collapsed.contains(&project.id);
            let extra = self.extra_worktrees(project);
            let first = rows.is_empty();
            let header = self.project_header(project, is_git, expanded, cx);
            rows.push(header.when(!first, |row| {
                row.mt(px(if self.comfortable { 8. } else { 4. }))
            }));
            let at = std::iter::once(&project.path)
                .chain(extra.iter().map(|w| &w.path))
                .position(|path| *path == self.current);
            if let Some(at) = at {
                current = Some(rows.len() - 1 + if expanded { at + 1 } else { 0 });
            }
            if !expanded {
                continue;
            }
            rows.push(self.worktree_row(project, None, cx));
            rows.extend(
                extra
                    .into_iter()
                    .map(|worktree| self.worktree_row(project, Some(worktree), cx)),
            );
            let id = project.id.clone();
            rows.push(
                self.nested_row(format!("new:{id}").into(), false)
                    .text_color(ui.fg_muted)
                    .child(icon("plus", 14., ui.fg_muted))
                    .child("New worktree...")
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.new_worktree(&id, window, cx)),
                    ),
            );
        }
        (rows, current)
    }

    pub fn render_sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let filtered = self.filter.len();
        let total = self.projects.len();
        let keys = |id| shortcuts::format(&self.keybindings, id);
        let action = |id: &'static str, name: &'static str, label: &'static str| {
            div()
                .id(id)
                .group(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(9.))
                .mx_2()
                .h(px(30.))
                .px(px(9.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(13.))
                .text_color(ui.fg_secondary)
                .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg))
                .child(ui::lit_icon(name, 16., id, false))
                .child(div().flex_1().child(label))
        };
        let shortcut = |id: &'static str, keys: Option<String>| {
            keys.map(|keys| {
                div()
                    .invisible()
                    .group_hover(id, |style| style.visible())
                    .text_size(px(11.))
                    .text_color(ui.fg_muted)
                    .child(keys)
            })
        };
        let top = div()
            .flex()
            .flex_col()
            .flex_none()
            .pt(px(8.))
            .pb(px(10.))
            .when(!self.current.is_empty(), |top| {
                top.child(
                    action("sidebar-new-tab", "plus", "New Terminal")
                        .children(shortcut("sidebar-new-tab", keys("newTab")))
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.hint("newTab", cx);
                            this.open_tab(window, cx);
                        })),
                )
            })
            .child(
                action("filter-projects", "search", "Search")
                    .map(|row| match filtered {
                        0 => row.children(shortcut("filter-projects", keys("openProjectFilter"))),
                        _ => row.child(
                            div()
                                .text_size(px(11.5))
                                .text_color(ui.accent_text)
                                .child(format!("{}/{total}", self.visible_projects().len())),
                        ),
                    })
                    .tip(self.tooltip("Filter projects", "openProjectFilter"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hint("openProjectFilter", cx);
                        this.show_filter(window, cx);
                    })),
            );
        let content = if total == 0 {
            div()
                .flex()
                .flex_col()
                .flex_1()
                .gap_3()
                .px_4()
                .py_2()
                .text_size(px(12.5))
                .text_color(ui.fg_muted)
                .child("You have not yet opened a project folder.")
                .child(
                    ui::button("sidebar-open", "Open Folder", ui::Kind::Primary, true)
                        .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
                )
                .into_any_element()
        } else {
            let (rows, current) = self.tree(cx);
            if std::mem::take(&mut self.reveal) {
                if let Some(current) = current {
                    self.sidebar_scroll.scroll_to_item(current);
                }
            }
            div()
                .id("projects")
                .flex_1()
                .min_h_0()
                .flex()
                .flex_col()
                .pb_2()
                .overflow_y_scroll()
                .track_scroll(&self.sidebar_scroll)
                .children(rows)
                .into_any_element()
        };
        let agents = self.overall(cx).map(|summary| {
            div()
                .absolute()
                .top(px(3.))
                .right(px(3.))
                .size(px(7.))
                .rounded_full()
                .bg(status_color(summary.state.status))
        });
        let (density, spacing) = if self.comfortable {
            (
                "rows-2",
                "Explorer spacing: Comfortable (switch to Compact)",
            )
        } else {
            (
                "rows-3",
                "Explorer spacing: Compact (switch to Comfortable)",
            )
        };
        let footer = div()
            .flex()
            .flex_none()
            .h(px(44.))
            .items_center()
            .gap_1()
            .px_3()
            .border_t_1()
            .border_color(ui.line_subtle)
            .child(
                ui::icon_button("add-project", "folder-plus", 28., false)
                    .tip(self.tooltip("Open Project Folder", "addProject"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
            )
            .child(
                ui::icon_button("density", density, 28., false)
                    .tip(spacing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfortable = !this.comfortable;
                        cx.notify();
                    })),
            )
            .child(div().flex_1())
            .child(
                ui::icon_button("agents", "bot", 28., false)
                    .relative()
                    .children(agents)
                    .tip("Agent Status & Hooks")
                    .on_click(cx.listener(|this, _, window, cx| this.show_hooks(window, cx))),
            )
            .child(
                ui::icon_button("shortcuts", "keyboard", 28., false)
                    .tip(self.tooltip("Keyboard Shortcuts", "openShortcuts"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_shortcuts(window, cx))),
            )
            .child(
                ui::icon_button("themes", "palette", 28., false)
                    .tip("Color Theme & Appearance")
                    .on_click(cx.listener(|this, _, window, cx| this.show_themes(window, cx))),
            );
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.sidebar)
            .border_r_1()
            .border_color(ui.line_subtle)
            .child(top)
            .child(content)
            .child(footer)
            .child(
                div()
                    .id("edge")
                    .absolute()
                    .top_0()
                    .bottom_0()
                    .right_0()
                    .w(px(4.))
                    .cursor_col_resize()
                    .hover(|style| style.bg(ui.accent))
                    .tip("Drag to resize sidebar (double-click to reset)")
                    .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| EmptyView))
                    .on_click(cx.listener(|this, event: &ClickEvent, _, cx| {
                        if event.click_count() == 2 {
                            this.set_sidebar_width(DEFAULT_SIDEBAR, cx);
                        }
                    })),
            )
            .into_any_element()
    }
}
