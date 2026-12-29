//! The dialogs. Each is its own view, so typing in one redraws nothing else.

mod create;
mod emoji;
mod hooks;
mod remove;
mod shortcuts;
mod themes;

pub use create::CreateWorktree;
pub use emoji::EmojiPicker;
pub use hooks::AgentHooks;
pub use remove::RemoveWorktree;
pub use shortcuts::Shortcuts;
pub use themes::Themes;

use crate::{store::Project, workspace::Workspace};
use gpui::{AnyView, App, Context, Entity, FocusHandle, WeakEntity, Window};

pub enum Modal {
    Create(Entity<CreateWorktree>),
    Remove(Entity<RemoveWorktree>),
    Themes(Entity<Themes>),
    Hooks(Entity<AgentHooks>),
    Shortcuts(Entity<Shortcuts>),
    Emoji(Entity<EmojiPicker>),
}

macro_rules! each {
    ($modal:expr, $dialog:ident => $run:expr) => {
        match $modal {
            Modal::Create($dialog) => $run,
            Modal::Remove($dialog) => $run,
            Modal::Themes($dialog) => $run,
            Modal::Hooks($dialog) => $run,
            Modal::Shortcuts($dialog) => $run,
            Modal::Emoji($dialog) => $run,
        }
    };
}

impl Modal {
    pub fn view(&self) -> AnyView {
        each!(self, dialog => dialog.clone().into())
    }

    /// Where the keyboard goes when the dialog opens.
    pub fn focus(&self, cx: &App) -> FocusHandle {
        each!(self, dialog => gpui::Focusable::focus_handle(dialog.read(cx), cx))
    }
}

/// What the X, Escape, Close and clicks outside do.
fn closer(workspace: &WeakEntity<Workspace>) -> impl Fn(&mut Window, &mut App) + Clone + 'static {
    let workspace = workspace.clone();
    move |window, cx| {
        let _ = workspace.update(cx, |workspace, cx| workspace.close_modal(window, cx));
    }
}

fn named(title: &str, project: &Project) -> String {
    let emoji = project.emoji.as_ref().map(|emoji| format!("{emoji} "));
    format!("{title} — {}{}", emoji.unwrap_or_default(), project.name)
}

/// Runs something on the workspace, then redraws the dialog that shows it.
fn on_workspace<T: 'static>(
    workspace: &WeakEntity<Workspace>,
    cx: &mut Context<T>,
    run: impl FnOnce(&mut Workspace, &mut Context<Workspace>),
) {
    let _ = workspace.update(cx, |workspace, cx| {
        run(workspace, cx);
        cx.notify();
    });
    cx.notify();
}
