//! The explorer: projects, their worktrees, and what the agents in each are doing.

use crate::{
    agent::AgentStatus,
    git::WorktreeInfo,
    icons::icon,
    store::Project,
    theme,
    workspace::{Modal, Workspace},
};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, Context, Div, EmptyView, SharedString, Stateful, Window,
};

/// Dragged while resizing the sidebar.
pub struct SidebarEdge;

/// Label, text color and background of an agent status, `None` when idle.
pub fn status_style(status: AgentStatus) -> Option<(&'static str, gpui::Hsla, gpui::Hsla)> {
    let ui = theme::ui();
    let solid = |hex: u32| (rgb(hex).into(), theme::tint(hex, 0x26).into());
    let (label, (color, background)) = match status {
        AgentStatus::Idle => return None,
        AgentStatus::Waiting => ("Reply", solid(theme::AMBER)),
        AgentStatus::Working => ("Active", (ui.accent_text.into(), ui.accent_soft.into())),
        AgentStatus::Done => ("Done", solid(theme::EMERALD)),
    };
    Some((label, color, background))
}

pub fn status_badge(status: AgentStatus, count: usize) -> Option<Div> {
    let (label, color, background) = status_style(status)?;
    Some(
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap_1()
            .px(px(6.))
            .h(px(16.))
            .rounded(px(3.))
            .bg(background)
            .text_color(color)
            .text_size(px(10.))
            .child(match status {
                AgentStatus::Done => icon("check", 10., color).into_any_element(),
                AgentStatus::Working => icon("loader-circle", 10., color).into_any_element(),
                _ => div()
                    .size(px(6.))
                    .rounded_full()
                    .bg(color)
                    .into_any_element(),
            })
            .child(label)
            .when(count > 1, |badge| badge.child(count.to_string())),
    )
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
        if let Some((status, count)) = self.agent_summary(paths.iter().copied(), cx) {
            return status_badge(status, count).map(IntoElement::into_any_element);
        }
        let tabs: usize = paths
            .iter()
            .filter_map(|path| self.spaces.get(*path))
            .map(|space| space.tabs.len())
            .sum();
        let ui = theme::ui();
        (tabs > 0).then(|| {
            div()
                .flex_none()
                .px_1()
                .rounded(px(2.))
                .bg(ui.badge)
                .text_color(ui.fg_muted)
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

    fn worktree_row(
        &self,
        project: &Project,
        worktree: Option<&WorktreeInfo>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = theme::ui();
        let root = worktree.is_none_or(|w| w.is_main || w.path == project.path);
        let path = match worktree {
            Some(worktree) if !root => worktree.path.clone(),
            _ => project.path.clone(),
        };
        let active = self.current == path;
        let group = SharedString::from(format!("wt:{path}"));
        let (name, color) = if root {
            ("git-branch", ui.accent_icon)
        } else {
            ("git-fork", ui.worktree_icon)
        };
        let color = if active { ui.list_active_fg } else { color };
        self.tree_row(group.clone(), active)
            .pl(px(28.))
            .child(icon(name, 12., color))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .font_family(self.family.clone())
                    .text_size(px(11.5))
                    .child(worktree.map_or("HEAD".into(), worktree_label)),
            )
            .when(root, |row| {
                row.child(
                    div()
                        .flex_none()
                        .px_1()
                        .rounded(px(2.))
                        .bg(ui.badge)
                        .text_color(ui.fg_muted)
                        .text_size(px(9.))
                        .child("root"),
                )
            })
            .children(self.status_slot(&[&path], cx).map(|slot| {
                // The trash icon takes its place under the pointer.
                div().child(slot).when(!root, |slot| {
                    slot.group_hover(group.clone(), |style| style.invisible())
                })
            }))
            .when_some(worktree.filter(|_| !root).cloned(), |row, worktree| {
                let project = project.path.clone();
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
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            let modal = Modal::remove(project.clone(), worktree.clone());
                            this.show_modal(modal, window, cx);
                        })),
                )
            })
            .on_click(cx.listener(move |this, _, window, cx| this.select(&path, window, cx)))
    }

    fn project_rows(&self, project: &Project, cx: &mut Context<Self>) -> Div {
        let ui = theme::ui();
        let repo = self.repos.get(&project.path);
        let is_git = repo.is_some_and(|repo| repo.is_git_repo);
        let expanded = is_git && !self.collapsed.contains(&project.path);
        let worktrees = repo.map_or(&[][..], |repo| &repo.worktrees);
        let extra = || {
            worktrees
                .iter()
                .filter(|w| !w.is_main && w.path != project.path)
        };
        let paths: Vec<&str> = std::iter::once(project.path.as_str())
            .chain(extra().map(|w| w.path.as_str()))
            .collect();
        let active = !expanded && paths.contains(&self.current.as_str());
        let group = SharedString::from(format!("project:{}", project.path));
        let path = project.path.clone();

        let header = self
            .tree_row(group.clone(), active)
            .pl_2()
            .when(self.comfortable, |row| row.h(px(30.)))
            .when(!active, |row| row.text_color(ui.fg))
            .child(div().size(px(16.)).flex_none().when(is_git, |slot| {
                let chevron = if expanded {
                    "chevron-down"
                } else {
                    "chevron-right"
                };
                slot.pt(px(1.)).child(icon(chevron, 14., ui.fg_muted))
            }))
            .child(match &project.emoji {
                Some(emoji) => div()
                    .text_size(px(13.))
                    .child(emoji.clone())
                    .into_any_element(),
                None if is_git => icon("folder-git-2", 14., ui.accent_icon).into_any_element(),
                None => icon("folder-open", 14., ui.fg_muted).into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .truncate()
                    .child(project.name.clone()),
            )
            .when(!expanded, |row| row.children(self.status_slot(&paths, cx)))
            .when(is_git, |row| {
                let path = path.clone();
                row.child(
                    div()
                        .id("new-worktree-hover")
                        .p(px(2.))
                        .rounded(px(3.))
                        .invisible()
                        .group_hover(group, |style| style.visible())
                        .hover(|style| style.bg(ui.badge))
                        .child(icon("git-branch-plus", 14., ui.fg_muted))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.new_worktree(&path, window, cx);
                        })),
                )
            })
            .on_click(cx.listener({
                let path = path.clone();
                move |this, _, window, cx| {
                    if !is_git {
                        this.select(&path, window, cx);
                    } else if !this.collapsed.remove(&path) {
                        this.collapsed.insert(path.clone());
                    }
                    cx.notify();
                }
            }));

        let main = worktrees
            .iter()
            .find(|w| w.path == project.path)
            .or(worktrees.iter().find(|w| w.is_main));
        div()
            .flex()
            .flex_col()
            .child(header)
            .when(expanded, |rows| {
                rows.child(
                    div()
                        .relative()
                        .flex()
                        .flex_col()
                        .child(self.worktree_row(project, main, cx))
                        .children(
                            extra()
                                .map(|worktree| self.worktree_row(project, Some(worktree), cx))
                                .collect::<Vec<_>>(),
                        )
                        .child(
                            self.tree_row(format!("new:{path}").into(), false)
                                .pl(px(28.))
                                .text_size(px(11.))
                                .text_color(ui.fg_muted)
                                .child(icon("git-branch-plus", 12., ui.fg_muted))
                                .child("New worktree...")
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    this.new_worktree(&path, window, cx)
                                })),
                        )
                        .child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(px(15.))
                                .w(px(1.))
                                .bg(ui.line_subtle),
                        ),
                )
            })
    }

    pub fn render_sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let action = |id: &'static str, name: &'static str| {
            div()
                .id(id)
                .flex()
                .size(px(28.))
                .items_center()
                .justify_center()
                .rounded(px(4.))
                .cursor_pointer()
                .hover(|style| style.bg(ui.surface_hover))
                .child(icon(name, 17., ui.fg_muted))
        };
        let visible: Vec<Project> = self.visible_projects().cloned().collect();
        let projects: Vec<Div> = visible.iter().map(|p| self.project_rows(p, cx)).collect();
        div()
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(ui.sidebar)
            .border_r_1()
            .border_color(ui.line_subtle)
            .child(
                div()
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
                        action(
                            "density",
                            if self.comfortable { "rows-2" } else { "rows-3" },
                        )
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.comfortable = !this.comfortable;
                            cx.notify();
                        })),
                    )
                    .child(
                        action("add-project", "folder-plus").on_click(
                            cx.listener(|this, _, window, cx| this.add_project(window, cx)),
                        ),
                    ),
            )
            .child(
                div()
                    .id("projects")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .py(px(if self.comfortable { 6. } else { 2. }))
                    .when(self.comfortable, |list| list.gap(px(6.)))
                    .overflow_y_scroll()
                    .children(projects),
            )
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
                    .on_drag(SidebarEdge, |_, _, _, cx| cx.new(|_| EmptyView)),
            )
            .into_any_element()
    }
}
