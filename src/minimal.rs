//! The minimal layout: a title bar with back, forward and the workspace's pill, an explorer
//! of rounded rows, and a header over the terminal with its tabs. The classic layout is in
//! `chrome.rs` and `sidebar.rs`; the welcome screen, toast and popups are shared.

use crate::{
    agent::AgentStatus,
    commands::MAC,
    git::WorktreeInfo,
    icons::icon,
    shortcuts,
    sidebar::{agent_dot, describe, status_color, worktree_label, SidebarEdge},
    store::Project,
    theme,
    ui::{self, Tip},
    workspace::{Workspace, DEFAULT_SIDEBAR},
};
use gpui::{
    div, point, prelude::*, px, rgb, AnyElement, ClickEvent, Context, Div, EmptyView, FontWeight,
    SharedString, Stateful, Window,
};

/// The mark of who runs in a tab, and its brand color if it has one.
fn agent_mark(name: Option<&str>) -> (&'static str, Option<u32>) {
    match name {
        Some("Claude Code") => ("agent-claude", Some(0xd97757)),
        Some("Codex CLI") => ("agent-codex", None),
        Some("Grok CLI") => ("agent-grok", None),
        Some("Antigravity CLI") => ("agent-antigravity", None),
        Some(_) => ("bot", None),
        None => ("terminal", None),
    }
}

impl Workspace {
    fn minimal_navigation(&self, cx: &mut Context<Self>) -> Div {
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

    /// The pill in the title bar that names the workspace and opens the project filter.
    fn minimal_command_center(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let open = self.project_filter.is_some();
        let emoji = self.current_project().and_then(|p| p.emoji.clone());
        let name = self.current_name();
        let named = name.is_some();
        // Like on the tabs, a sign only when there is news: green says an agent is done.
        let summary = self.summary(std::iter::once(self.current.as_str()), cx);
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
            .child(
                div()
                    .min_w_0()
                    .truncate()
                    .text_size(px(13.))
                    .text_color(if named { ui.fg } else { ui.fg_muted })
                    .child(name.unwrap_or("Orca Lite".into())),
            )
            .children(summary.map(|news| agent_dot(&news.state, news.count)))
            .tip(self.tooltip("Filter projects in Explorer", "openProjectFilter"))
            .on_click(cx.listener(|this, _, window, cx| {
                this.hint("openProjectFilter", cx);
                this.show_filter(window, cx);
            }))
    }

    /// What the agents are doing everywhere, as a link to their hooks.
    fn minimal_agents_link(&self, cx: &mut Context<Self>) -> Option<Stateful<Div>> {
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

    pub fn render_minimal_title(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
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
            None => self
                .minimal_agents_link(cx)
                .map(IntoElement::into_any_element),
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
            .child(self.minimal_navigation(cx))
            .child(self.minimal_command_center(cx))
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

    /// Who runs in it, its title, and one sign of what is new there. Under the pointer the
    /// close button takes that sign's place, so the tab keeps its width.
    fn minimal_tab(&self, ix: usize, active: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let ui = theme::ui();
        let tab = self.spaces[&self.current].tabs[ix].read(cx);
        let title = tab.label();
        let (mark, color) = agent_mark(tab.agent.name());
        let color = color.map_or(gpui::Hsla::from(ui.fg_secondary), |hex| rgb(hex).into());
        let tip = match tab.agent.state() {
            Some(state) => describe(state, 1),
            None => "Double-click to rename".into(),
        };
        let sign = match tab.agent.state() {
            Some(state) => Some(agent_dot(state, 1)),
            None => tab.exit.is_some().then(|| {
                div()
                    .id("exited")
                    .flex()
                    .size(px(14.))
                    .items_center()
                    .justify_center()
                    .child(
                        div()
                            .size(px(7.))
                            .rounded_full()
                            .border_1()
                            .border_color(ui.fg_muted),
                    )
                    .tip("Exited")
            }),
        };
        let close = div()
            .id("close")
            .group("close")
            .flex()
            .flex_none()
            .size(px(16.))
            .items_center()
            .justify_center()
            .rounded(px(4.))
            .hover(|style| style.bg(ui.fg.opacity(0.08)))
            .child(ui::lit_icon("x", 12., "close", false))
            .tip(self.tooltip("Close tab", "closeTab"))
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                this.hint("closeTab", cx);
                this.close_tab(ix, window, cx);
            }));
        let rename = self.rename.as_ref().filter(|rename| rename.tab == ix);
        div()
            .id(ix)
            .group("tab")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(7.))
            .h(px(30.))
            .max_w(px(240.))
            .pl(px(10.))
            .pr(px(7.))
            .rounded(px(7.))
            .border_1()
            .cursor_pointer()
            .map(|tab| {
                if active {
                    tab.bg(ui.fg.opacity(0.08))
                        .border_color(ui.line)
                        .text_color(ui.fg)
                } else {
                    tab.border_color(gpui::transparent_black())
                        .text_color(ui.fg_muted)
                        .hover(|style| style.bg(ui.fg.opacity(0.05)).text_color(ui.fg_secondary))
                }
            })
            .child(icon(mark, 14., color).when(!active, |mark| mark.opacity(0.75)))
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
                    .tip(tip),
            })
            .map(|tab| {
                if active {
                    return tab.children(sign).child(close);
                }
                tab.child(
                    div()
                        .relative()
                        .flex()
                        .flex_none()
                        .size(px(16.))
                        .items_center()
                        .justify_center()
                        .children(
                            sign.map(|sign| sign.group_hover("tab", |style| style.invisible())),
                        )
                        .child(
                            close
                                .absolute()
                                .inset_0()
                                .invisible()
                                .group_hover("tab", |style| style.visible()),
                        ),
                )
            })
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

    /// The tabs over the terminal, with the worktree's actions on the right. Where the
    /// worktree is and what it changed sit in the bar under the terminal.
    pub fn render_minimal_header(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let (count, active) = self
            .spaces
            .get(&self.current)
            .map_or((0, 0), |space| (space.tabs.len(), space.active));
        let git_open = self.git.is_some();
        let tabs: Vec<_> = (0..count)
            .map(|ix| self.minimal_tab(ix, ix == active && !git_open, cx))
            .collect();
        let git = self.is_git();
        // Quiet actions, on what is open: the project's own are in the explorer.
        let action = |id: &'static str, mark: &'static str, label: &'static str| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap(px(7.))
                .h(px(26.))
                .px(px(10.))
                .rounded(px(6.))
                .cursor_pointer()
                .text_size(px(12.5))
                .text_color(ui.fg_secondary)
                .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg))
                .child(icon(mark, 14., ui.fg_muted))
                .child(label)
        };
        let review_keys = shortcuts::format(&self.keybindings, "toggleGitPanel");
        let finder = if cfg!(target_os = "macos") {
            "Finder"
        } else {
            "Files"
        };
        let folder = self.current.clone();
        let actions = div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .when(git, |actions| {
                actions.child(
                    action("header-review", "maximize-2", "Review")
                        .children(review_keys.map(|keys| {
                            div().text_size(px(11.)).text_color(ui.fg_muted).child(keys)
                        }))
                        .tip("Review the changes, full screen")
                        .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx))),
                )
            })
            .child(
                action("header-folder", "folder", finder)
                    .tip("Show this folder")
                    .on_click(move |_, _, cx| cx.reveal_path(std::path::Path::new(&folder))),
            );
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(8.))
            .pl(px(crate::workspace::CARD_MARGIN))
            .pr(px(crate::workspace::CARD_MARGIN))
            .text_size(px(13.))
            .child(
                div()
                    .id("tabs")
                    .flex()
                    .min_w_0()
                    .h_full()
                    .items_center()
                    .gap(px(4.))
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
            )
            .child(div().flex_1())
            .child(actions)
            .into_any_element()
    }

    /// The bar under the terminal: branch, how far it is from its upstream, the folder
    /// (a click copies it) and what it changed (a click opens the review).
    pub fn render_minimal_bar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let ui = theme::ui();
        let git = self.is_git();
        let branch = self.current_branch().filter(|_| git);
        let changes = self
            .changes
            .as_ref()
            .filter(|(path, _)| git && *path == self.current)
            .map(|(_, changes)| changes.clone());
        let home = std::env::var("HOME").unwrap_or_default();
        let place = match self.current.strip_prefix(&home) {
            Some(rest) if !home.is_empty() => format!("~{rest}"),
            _ => self.current.clone(),
        };
        let item = |id: &'static str| {
            div()
                .id(id)
                .flex()
                .flex_none()
                .items_center()
                .gap(px(6.))
                .h(px(24.))
                .px(px(8.))
                .rounded(px(5.))
        };
        let clickable = |item: Stateful<Div>| {
            item.cursor_pointer()
                .hover(|style| style.bg(ui.fg.opacity(0.06)).text_color(ui.fg))
        };
        let sep = || {
            div()
                .flex_none()
                .w(px(1.))
                .h(px(14.))
                .mx(px(2.))
                .bg(ui.line_subtle)
        };
        let sync = changes.as_ref().and_then(|c| c.sync);
        let folder = self.current.clone();
        let path = clickable(item("bar-path").flex_shrink(1.).min_w_0())
            .child(div().min_w_0().truncate().child(place))
            .child(icon("copy", 12., ui.fg_muted))
            .tip("Copy the path")
            .on_click(cx.listener(move |this, _, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(folder.clone()));
                this.show_toast("Path copied", cx);
            }));
        let changed = changes.filter(|c| c.files > 0).map(|c| {
            let files = match c.files {
                1 => "1 file".to_string(),
                n => format!("{n} files"),
            };
            // Lines count tracked files only: a new file alone shows just the count.
            let added = format!("+{}", c.additions);
            let removed = format!("−{}", c.deletions);
            clickable(item("bar-changes"))
                .when(c.additions + c.deletions > 0, |item| {
                    item.child(div().text_color(ui.diff_add_text).child(added))
                        .child(div().text_color(ui.diff_del_text).child(removed))
                        .child("·")
                })
                .child(files)
                .tip("Review the changes")
                .on_click(cx.listener(|this, _, window, cx| this.click_git(window, cx)))
        });
        div()
            .size_full()
            .flex()
            .items_center()
            .gap(px(2.))
            .px(px(6.))
            .border_t_1()
            .border_color(ui.line_subtle)
            .bg(ui.sidebar)
            .text_size(px(12.))
            .text_color(ui.fg_muted)
            .children(branch.map(|branch| {
                item("bar-branch")
                    .text_color(ui.fg_secondary)
                    .child(icon("git-branch", 13., ui.fg_muted))
                    .child(branch)
            }))
            .children(sync.map(|(ahead, behind)| {
                item("bar-sync")
                    .child(format!("↑{ahead} ↓{behind}"))
                    .tip("Commits ahead of and behind the upstream")
            }))
            .when(git, |bar| bar.child(sep()))
            .child(path)
            .child(div().flex_1())
            .children(changed)
            .into_any_element()
    }

    fn minimal_status_slot(&self, paths: &[&str], cx: &Context<Self>) -> Option<AnyElement> {
        if let Some(summary) = self.summary(paths.iter().copied(), cx) {
            let dot = agent_dot(&summary.state, summary.count);
            return Some(dot.into_any_element());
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
    fn minimal_tree_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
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
    fn minimal_nested_row(&self, id: SharedString, active: bool) -> Stateful<Div> {
        self.minimal_tree_row(id, active).pl(px(34.))
    }

    /// The row of a worktree, or of the project's own folder when `extra` is `None`.
    fn minimal_worktree_row(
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
        self.minimal_nested_row(group.clone(), active)
            .when(active, |row| row.font_weight(FontWeight::MEDIUM))
            .child(icon(name, 14., color))
            .child(div().flex_1().min_w_0().truncate().child(label))
            .children(self.minimal_status_slot(&[&path], cx).map(|slot| {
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

    fn minimal_project_header(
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
        self.minimal_tree_row(group.clone(), active)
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
                row.children(self.minimal_status_slot(&paths, cx).map(|slot| {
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
    fn minimal_tree(&self, cx: &mut Context<Self>) -> (Vec<Stateful<Div>>, Option<usize>) {
        let ui = theme::ui();
        let (mut rows, mut current) = (Vec::new(), None);
        for project in self.visible_projects() {
            let is_git = self.repos.get(&project.id).is_some_and(|r| r.is_git_repo);
            let expanded = is_git && !self.collapsed.contains(&project.id);
            let extra = self.extra_worktrees(project);
            let first = rows.is_empty();
            let header = self.minimal_project_header(project, is_git, expanded, cx);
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
            rows.push(self.minimal_worktree_row(project, None, cx));
            rows.extend(
                extra
                    .into_iter()
                    .map(|worktree| self.minimal_worktree_row(project, Some(worktree), cx)),
            );
            let id = project.id.clone();
            rows.push(
                self.minimal_nested_row(format!("new:{id}").into(), false)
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

    pub fn render_minimal_sidebar(&mut self, _: &mut Window, cx: &mut Context<Self>) -> AnyElement {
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
            let (rows, current) = self.minimal_tree(cx);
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
