//! Confirms the removal of a worktree.

use super::{closer, named};
use crate::{
    git::WorktreeInfo,
    icons::icon,
    store::Project,
    theme,
    ui::{self, Kind},
    workspace::Workspace,
};
use gpui::{
    div, prelude::*, px, rgb, App, Context, FocusHandle, Focusable, KeyDownEvent, SharedString,
    WeakEntity, Window,
};

pub struct RemoveWorktree {
    workspace: WeakEntity<Workspace>,
    project: Project,
    pub worktree: WorktreeInfo,
    mono: SharedString,
    pub force: bool,
    delete_branch: bool,
    busy: bool,
    pub error: Option<SharedString>,
    focus: FocusHandle,
}

impl Focusable for RemoveWorktree {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl RemoveWorktree {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        project: Project,
        worktree: WorktreeInfo,
        mono: SharedString,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            workspace,
            project,
            worktree,
            mono,
            force: false,
            delete_branch: false,
            busy: false,
            error: None,
            focus: cx.focus_handle(),
        }
    }

    pub fn failed(&mut self, error: String, cx: &mut Context<Self>) {
        self.busy = false;
        self.error = Some(error.into());
        cx.notify();
    }

    pub fn confirm(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        self.busy = true;
        self.error = None;
        let (project, worktree) = (self.project.clone(), &self.worktree);
        let (force, delete_branch) = (self.force, self.delete_branch);
        let _ = self.workspace.update(cx, |workspace, cx| {
            workspace.remove_worktree(project, worktree, force, delete_branch, window, cx)
        });
        ui::animate(|this: &Self| this.busy, cx);
        cx.notify();
    }
}

impl Render for RemoveWorktree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let option = |id: &'static str, on: bool| {
            div()
                .id(id)
                .flex()
                .items_center()
                .gap_2()
                .cursor_pointer()
                .child(ui::checkbox(on))
        };
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .text_color(ui.fg_muted)
                    .child(
                        "This will close open terminals in this worktree and remove the directory:",
                    )
                    .child(
                        div()
                            .truncate()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(ui.line_subtle)
                            .bg(ui.input)
                            .px(px(10.))
                            .py(px(6.))
                            .font_family(self.mono.clone())
                            .text_size(px(11.))
                            .text_color(ui.fg_secondary)
                            .child(self.worktree.path.clone()),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(
                        option("force", self.force)
                            .child("Force removal (--force) if there are uncommitted changes")
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.force = !this.force;
                                cx.notify();
                            })),
                    )
                    .children(self.worktree.branch.clone().map(|branch| {
                        option("branch", self.delete_branch)
                            .child("Also delete local branch")
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .px_1()
                                    .rounded(px(3.))
                                    .bg(ui.badge)
                                    .font_family(self.mono.clone())
                                    .text_size(px(11.))
                                    .text_color(ui.accent_text)
                                    .child(branch),
                            )
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.delete_branch = !this.delete_branch;
                                cx.notify();
                            }))
                    })),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        ui::button("cancel", "Cancel", Kind::Plain, !self.busy).on_click({
                            let close = close.clone();
                            move |_, window, cx| close(window, cx)
                        }),
                    )
                    .child(
                        ui::icon_text_button(
                            "remove",
                            self.busy.then(|| ui::spinner(14., rgb(0xffffff))),
                            "Remove",
                            Kind::Danger,
                            !self.busy,
                        )
                        .on_click(cx.listener(|this, _, window, cx| this.confirm(window, cx))),
                    ),
            )
            .children(self.error.clone().map(ui::error_box));
        div()
            .size_full()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(|this, event: &KeyDownEvent, window, cx| {
                if event.keystroke.key == "enter" {
                    this.confirm(window, cx);
                }
            }))
            .child(ui::dialog(
                named("Remove Worktree", &self.project),
                icon("triangle-alert", 16., rgb(theme::AMBER)),
                448.,
                body,
                close,
            ))
    }
}
