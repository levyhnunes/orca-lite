//! The explorer: projects, their worktrees, and what the agents in each are doing.

use crate::{
    agent::{AgentState, AgentStatus, AgentStatusReason},
    git::WorktreeInfo,
    icons::icon,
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

pub fn describe(state: &AgentState, count: usize) -> String {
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

/// The same news as `badge` in the minimal layout: only its color, or a spinner.
pub fn agent_dot(state: &AgentState, count: usize) -> Stateful<Div> {
    div()
        .id("agent")
        .flex()
        .flex_none()
        .items_center()
        .gap(px(4.))
        .child(
            div()
                .flex()
                .size(px(14.))
                .items_center()
                .justify_center()
                .child(match state.status {
                    AgentStatus::Working => {
                        ui::spinner(13., theme::ui().accent_icon).into_any_element()
                    }
                    status => div()
                        .size(px(7.))
                        .rounded_full()
                        .bg(status_color(status))
                        .into_any_element(),
                }),
        )
        .when(count > 1, |dot| dot.child(count.to_string()))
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
                .flex_none()
                .px_1()
                .rounded(px(2.))
                .bg(ui.badge)
                .text_color(ui.fg_muted)
                .font_family(self.family.clone())
                .text_size(px(10.))
                .child(tabs.to_string())
                .into_any_element()
        })
    }

    fn tree_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
        let ui = theme::ui();
        div()
            .id(id.clone())
            .group(id)
            .relative()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(if self.comfortable { 8. } else { 6. }))
            .h(px(if self.comfortable { 28. } else { 24. }))
            .pr_2()
            .text_size(px(12.))
            .cursor_pointer()
            .map(|row| {
                if active {
                    row.bg(ui.list_active).text_color(ui.list_active_fg)
                } else {
                    row.text_color(ui.fg_secondary)
                        .hover(|style| style.bg(ui.surface_hover).text_color(ui.fg))
                }
            })
    }

    /// A row below a project, with the tree's vertical guide.
    fn nested_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
        self.tree_row(id, active).pl(px(28.)).child(
            div()
                .absolute()
                .top_0()
                .bottom_0()
                .left(px(15.))
                .w(px(1.))
                .bg(theme::ui().line_subtle),
        )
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
        let (name, color, label) = match extra {
            Some(worktree) => ("git-fork", ui.worktree_icon, worktree_label(worktree)),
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
                ("git-branch", ui.accent_icon, label.unwrap_or("HEAD".into()))
            }
        };
        let color = if active { ui.list_active_fg } else { color };
        self.nested_row(group.clone(), active)
            .child(icon(name, 12., color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(self.family.clone())
                    .text_size(px(if self.comfortable { 12. } else { 11.5 }))
                    .child(label),
            )
            .when(extra.is_none(), |row| {
                let (background, color) = if active {
                    (theme::tint(0xffffff, 0x26), ui.list_active_fg)
                } else {
                    (ui.badge, ui.fg_muted)
                };
                row.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded(px(2.))
                        .bg(background)
                        .text_color(color)
                        .text_size(px(9.))
                        .font_weight(FontWeight::MEDIUM)
                        .child("root"),
                )
            })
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
                        .right_2()
                        .p(px(2.))
                        .rounded(px(3.))
                        .invisible()
                        .group_hover(group, |style| style.visible())
                        .hover(|style| style.bg(ui.danger_soft))
                        .child(icon("trash-2", 12., color))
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
                .hover(|style| style.bg(ui.badge))
                .child(ui::lit_icon(name, 14., id, false))
        };
        let toggle = |this: &mut Self, id: &str, cx: &mut Context<Self>| {
            if !this.collapsed.remove(id) {
                this.collapsed.insert(id.to_string());
            }
            cx.notify();
        };
        let (id, path) = (project.id.clone(), project.path.clone());
        self.tree_row(group.clone(), active)
            .pl_2()
            .when(self.comfortable, |row| row.h(px(30.)).text_size(px(12.5)))
            .when(!active, |row| row.text_color(ui.fg))
            .when(!active && menu_open, |row| row.bg(ui.surface_hover))
            .child(div().size(px(16.)).flex_none().when(is_git, |slot| {
                let chevron = if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                slot.pt(px(1.)).child(icon(chevron, 14., ui.fg_muted))
            }))
            .child(
                div()
                    .id("emoji")
                    .flex()
                    .flex_none()
                    .size(px(17.))
                    .items_center()
                    .justify_center()
                    .rounded(px(2.))
                    .hover(|style| style.bg(ui.badge))
                    .text_size(px(13.))
                    .child(match &project.emoji {
                        Some(emoji) => emoji.clone().into_any_element(),
                        None if is_git => {
                            icon("folder-git-2", 14., ui.accent_icon).into_any_element()
                        }
                        None => icon("folder-open", 14., ui.fg_muted).into_any_element(),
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
            rows.push(header.when(self.comfortable && !first, |row| row.mt(px(6.))));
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
                    .h(px(if self.comfortable { 26. } else { 22. }))
                    .text_size(px(if self.comfortable { 11.5 } else { 11. }))
                    .text_color(ui.fg_muted)
                    .child(icon("git-branch-plus", 12., ui.fg_muted))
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
        let filtered = self.filter.len();
        let filter_color = if filtered > 0 {
            ui.accent_text
        } else {
            ui.fg_muted
        };
        let total = self.projects.len();
        let count = match (total, filtered) {
            (0, _) => None,
            (_, 0) => Some(total.to_string()),
            _ => Some(format!("{}/{total}", self.visible_projects().len())),
        };
        let header = div()
            .flex()
            .flex_none()
            .h(px(38.))
            .items_center()
            .gap_1()
            .pl_4()
            .pr_2()
            .text_size(px(11.))
            .text_color(ui.fg_secondary)
            .child(div().flex_1().child("EXPLORER"))
            .child(
                ui::icon_button("density", density, 28., self.comfortable)
                    .tip(spacing)
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.comfortable = !this.comfortable;
                        cx.notify();
                    })),
            )
            .child(
                div()
                    .id("filter-projects")
                    .flex()
                    .flex_none()
                    .h(px(28.))
                    .items_center()
                    .gap_1()
                    .px(px(6.))
                    .rounded(px(4.))
                    .cursor_pointer()
                    .hover(|style| style.bg(ui.surface_hover))
                    .text_color(filter_color)
                    .child(icon("list-filter", 17., filter_color))
                    .when(filtered > 0, |button| button.child(filtered.to_string()))
                    .tip(self.tooltip("Filter projects", "openProjectFilter"))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.hint("openProjectFilter", cx);
                        this.show_filter(window, cx);
                    })),
            )
            .child(
                ui::icon_button("add-project", "folder-plus", 28., false)
                    .tip(self.tooltip("Open Project Folder", "addProject"))
                    .on_click(cx.listener(|this, _, window, cx| this.click_add(window, cx))),
            );
        let chevron = if self.section_open {
            "chevron-down"
        } else {
            "chevron-right"
        };
        let section = div()
            .id("section")
            .flex()
            .flex_none()
            .h(px(22.))
            .items_center()
            .gap(px(2.))
            .pl_1()
            .pr_2()
            .border_t_1()
            .border_color(ui.line_subtle)
            .cursor_pointer()
            .text_size(px(11.))
            .font_weight(FontWeight::BOLD)
            .text_color(ui.fg)
            .child(icon(chevron, 14., ui.fg))
            .child("WORKSPACES")
            .children(count.map(|count| {
                div()
                    .ml(px(6.))
                    .font_family(self.family.clone())
                    .font_weight(FontWeight::NORMAL)
                    .text_size(px(10.))
                    .text_color(ui.fg_muted)
                    .child(count)
            }))
            .on_click(cx.listener(|this, _, _, cx| {
                this.section_open = !this.section_open;
                this.reveal = true;
                cx.notify();
            }));
        let content = if total == 0 {
            div()
                .flex()
                .flex_col()
                .gap_3()
                .p_4()
                .text_size(px(12.))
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
                .py(px(if self.comfortable { 6. } else { 2. }))
                .overflow_y_scroll()
                .track_scroll(&self.sidebar_scroll)
                .children(rows)
                .into_any_element()
        };
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.sidebar)
            .border_r_1()
            .border_color(ui.line_subtle)
            .child(header)
            .child(section)
            .when(self.section_open, |sidebar| sidebar.child(content))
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
