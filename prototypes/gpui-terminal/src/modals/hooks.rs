//! Installs the hooks that let agents report their status, and turns notifications on or off.

use super::{closer, on_workspace};
use crate::{
    agent_hooks::{
        get_agent_integrations, install_agent_hook, uninstall_agent_hook, AgentIntegrationInfo,
    },
    host::{async_runtime, Services, State},
    icons::icon,
    theme,
    ui::{self, Kind, Tip},
    workspace::Workspace,
};
use gpui::{
    div, prelude::*, px, rgb, App, Context, Div, FocusHandle, Focusable, FontWeight,
    HighlightStyle, SharedString, StyledText, WeakEntity, Window,
};
use std::{ops::Range, sync::Arc};

pub struct AgentHooks {
    workspace: WeakEntity<Workspace>,
    services: Arc<Services>,
    pub integrations: Vec<AgentIntegrationInfo>,
    loading: bool,
    /// The agent being installed or removed.
    busy: Option<String>,
    error: Option<SharedString>,
    focus: FocusHandle,
}

impl Focusable for AgentHooks {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl AgentHooks {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        services: Arc<Services>,
        cx: &mut Context<Self>,
    ) -> Self {
        let server = Arc::clone(&services);
        let found =
            async_runtime::spawn(
                async move { get_agent_integrations(State(&*server.hooks)).await },
            );
        cx.spawn(async move |this, cx| {
            let found = found.await.unwrap_or_else(|e| Err(e.to_string()));
            let _ = this.update(cx, |this, cx| this.loaded(found, cx));
        })
        .detach();
        ui::animate(|this: &Self| this.loading, cx);
        Self {
            workspace,
            services,
            integrations: Vec::new(),
            loading: true,
            busy: None,
            error: None,
            focus: cx.focus_handle(),
        }
    }

    fn loaded(
        &mut self,
        found: Result<Vec<AgentIntegrationInfo>, String>,
        cx: &mut Context<Self>,
    ) -> bool {
        self.loading = false;
        self.busy = None;
        cx.notify();
        match found {
            Ok(found) => self.integrations = found,
            Err(error) => {
                self.error = Some(error.into());
                return false;
            }
        }
        true
    }

    pub fn toggle(&mut self, agent: &AgentIntegrationInfo, cx: &mut Context<Self>) {
        if self.busy.is_some() {
            return;
        }
        self.busy = Some(agent.id.clone());
        self.error = None;
        let (server, id, installed) = (
            Arc::clone(&self.services),
            agent.id.clone(),
            agent.installed,
        );
        let work = async_runtime::spawn(async move {
            let server = State(&*server.hooks);
            if installed {
                uninstall_agent_hook(id, server).await
            } else {
                install_agent_hook(id, server).await
            }
        });
        let action = if installed { "removed" } else { "installed" };
        let toast = format!("{} hooks {action}.", agent.name);
        let workspace = self.workspace.clone();
        cx.spawn(async move |this, cx| {
            let found = work.await.unwrap_or_else(|e| Err(e.to_string()));
            let failed = found.as_ref().err().cloned();
            let shown = this.update(cx, |this, cx| this.loaded(found, cx));
            // Dismissed meanwhile: still say what happened.
            let toast = match failed {
                None => Some(toast),
                Some(error) => shown.is_err().then_some(error),
            };
            if let Some(toast) = toast {
                let _ = workspace.update(cx, |workspace, cx| workspace.show_toast(toast, cx));
            }
        })
        .detach();
        ui::animate(|this: &Self| this.busy.is_some(), cx);
        cx.notify();
    }

    fn row(
        &self,
        ix: usize,
        agent: &AgentIntegrationInfo,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> Div {
        let ui = theme::ui();
        let emerald = rgb(theme::EMERALD);
        let state = div()
            .flex()
            .items_center()
            .gap_1()
            .px(px(6.))
            .rounded_full()
            .text_size(px(10.));
        let state = match (agent.installed, agent.detected) {
            (true, _) => Some(
                state
                    .bg(theme::tint(theme::EMERALD, 0x26))
                    .text_color(emerald)
                    .font_weight(FontWeight::MEDIUM)
                    .child(icon("check", 10., emerald))
                    .child("Installed"),
            ),
            (_, true) => Some(state.bg(ui.badge).text_color(ui.fg_muted).child("Detected")),
            _ => None,
        };
        let (label, kind, name, color) = if agent.installed {
            ("Remove", Kind::Plain, "trash-2", ui.fg_secondary)
        } else {
            ("Install", Kind::Primary, "plug", ui.accent_fg)
        };
        let busy = self.busy.as_ref() == Some(&agent.id);
        let clicked = agent.clone();
        ui::card()
            .flex()
            .items_center()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui.fg)
                            .child(agent.name.clone())
                            .children(state),
                    )
                    .child(
                        div()
                            .id(("config", ix))
                            .truncate()
                            .font_family(mono.clone())
                            .text_size(px(10.))
                            .text_color(ui.fg_muted)
                            .child(agent.config_path.clone())
                            .tip(agent.config_path.clone()),
                    ),
            )
            .child(
                ui::icon_text_button(
                    ("toggle", ix),
                    Some(if busy {
                        ui::spinner(12., color)
                    } else {
                        icon(name, 12., color)
                    }),
                    label,
                    kind,
                    self.busy.is_none(),
                )
                .h(px(25.))
                .on_click(cx.listener(move |this, _, _, cx| this.toggle(&clicked, cx))),
            )
    }
}

/// The introduction, with each status in its color.
fn introduction() -> StyledText {
    let ui = theme::ui();
    let text = "Install official hooks to accurately detect when an agent is working, waiting for input, or done. Outside Orca Lite, the hooks are a no-op.";
    let words = [
        ("working", ui.accent_text),
        ("waiting for input", rgb(theme::AMBER)),
        ("done", rgb(theme::EMERALD)),
    ];
    let styles = words.map(|(word, color)| -> (Range<usize>, HighlightStyle) {
        let at = text.find(word).expect("in the text");
        (at..at + word.len(), HighlightStyle::color(color.into()))
    });
    StyledText::new(text).with_highlights(styles)
}

impl Render for AgentHooks {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let Some(workspace) = self.workspace.upgrade() else {
            return div();
        };
        let workspace = workspace.read(cx);
        let (mono, notify) = (workspace.family.clone(), workspace.notifications);
        let list = if self.loading {
            div()
                .flex()
                .justify_center()
                .items_center()
                .gap_2()
                .py_6()
                .text_color(ui.fg_muted)
                .child(ui::spinner(16., ui.fg_muted))
                .child("Checking integrations...")
        } else {
            let rows: Vec<_> = self
                .integrations
                .iter()
                .enumerate()
                .map(|(ix, agent)| self.row(ix, agent, &mono, cx))
                .collect();
            div().flex().flex_col().gap_2().children(rows)
        };
        let (bell, bell_color) = if notify {
            ("bell", ui.accent_icon)
        } else {
            ("bell-off", ui.fg_muted)
        };
        let switch = div()
            .id("notifications")
            .flex()
            .flex_none()
            .items_center()
            .w(px(36.))
            .h(px(20.))
            .px(px(3.))
            .rounded_full()
            .cursor_pointer()
            .bg(if notify { ui.accent } else { ui.line })
            .when(notify, |switch| switch.justify_end())
            .child(div().size(px(14.)).rounded_full().bg(rgb(0xffffff)))
            .on_click(cx.listener(|this, _, _, cx| {
                on_workspace(&this.workspace, cx, |workspace, _| {
                    workspace.notifications = !workspace.notifications
                });
            }));
        let body = div()
            .flex()
            .flex_col()
            .gap_4()
            .child(
                div()
                    .line_height(px(19.))
                    .text_color(ui.fg_muted)
                    .child(introduction()),
            )
            .child(list)
            .child(
                ui::card()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .child(icon(bell, 14., bell_color))
                    .child(ui::setting(
                        "Desktop notifications",
                        "Alert when an agent finishes or waits for input in a background tab or unfocused window.",
                    ))
                    .child(switch),
            )
            .child(ui::card().bg(ui.header).flex().child(ui::setting(
                "Automatic fallback enabled",
                "Other agents without configured hooks still work automatically via native terminal signals (OSC 9/777 notifications, OSC 9;4 progress, title spinner, and bell).",
            )))
            .child(div().flex().justify_end().child({
                let close = close.clone();
                ui::button("close", "Close", Kind::Plain, true)
                    .on_click(move |_, window, cx| close(window, cx))
            }))
            .children(self.error.clone().map(ui::error_box));
        div().size_full().track_focus(&self.focus).child(ui::dialog(
            "Agent Status (Hooks)",
            icon("bot", 16., ui.accent_icon),
            448.,
            body,
            close,
        ))
    }
}
