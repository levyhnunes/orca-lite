//! Lists, records, disables and resets the keyboard shortcuts.

use super::{closer, on_workspace};
use crate::{
    commands::MAC,
    icons::icon,
    shortcuts::{self, Chord, Keybindings, Shortcut, CATEGORIES, SHORTCUTS, TAB_KEYS},
    text_field::{FieldEvent, TextField},
    theme,
    ui::{self, Kind, Tip},
    workspace::Workspace,
};
use gpui::{
    div, prelude::*, px, rgb, AnyElement, App, Context, Div, Entity, FocusHandle, Focusable,
    FontWeight, Keystroke, SharedString, Stateful, Subscription, WeakEntity, Window,
};

/// A chord that needs a second thought before it is used.
pub struct Pending {
    shortcut: &'static Shortcut,
    chord: Chord,
    conflict: Option<&'static Shortcut>,
    warning: Option<String>,
}

pub struct Shortcuts {
    workspace: WeakEntity<Workspace>,
    query: Entity<TextField>,
    /// The shortcut waiting for keys; every key press goes to it meanwhile.
    pub recording: Option<(&'static Shortcut, Subscription)>,
    error: Option<&'static str>,
    pub pending: Option<Pending>,
}

impl Focusable for Shortcuts {
    fn focus_handle(&self, cx: &App) -> FocusHandle {
        self.query.focus_handle(cx)
    }
}

impl Shortcuts {
    pub fn new(
        workspace: WeakEntity<Workspace>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let query = cx.new(|cx| TextField::new("Search shortcuts by action or key...", cx));
        cx.subscribe_in(&query, window, |_, _, _: &FieldEvent, _, cx| cx.notify())
            .detach();
        Self {
            workspace,
            query,
            recording: None,
            error: None,
            pending: None,
        }
    }

    fn keybindings(&self, cx: &App) -> Keybindings {
        let workspace = self.workspace.upgrade();
        workspace.map_or(Keybindings::new(), |w| w.read(cx).keybindings.clone())
    }

    /// Stops recording and asking, and changes the shortcuts.
    fn change(&mut self, cx: &mut Context<Self>, edit: impl FnOnce(&mut Keybindings)) {
        self.recording = None;
        self.error = None;
        self.pending = None;
        let mut keybindings = self.keybindings(cx);
        edit(&mut keybindings);
        on_workspace(&self.workspace, cx, |workspace, cx| {
            workspace.set_keybindings(keybindings, cx)
        });
    }

    pub fn record(&mut self, shortcut: &'static Shortcut, cx: &mut Context<Self>) {
        self.pending = None;
        self.error = None;
        let again = matches!(&self.recording, Some((current, _)) if current.id == shortcut.id);
        self.recording = (!again).then(|| {
            let this = cx.weak_entity();
            // Ahead of the bindings, so the keys of another shortcut can be taken.
            let keys = cx.intercept_keystrokes(move |event, _, cx| {
                let _ = this.update(cx, |this, cx| this.recorded(&event.keystroke, cx));
                cx.stop_propagation();
            });
            (shortcut, keys)
        });
        cx.notify();
    }

    fn recorded(&mut self, keystroke: &Keystroke, cx: &mut Context<Self>) {
        let Some((shortcut, _)) = &self.recording else {
            return;
        };
        let shortcut = *shortcut;
        cx.notify();
        if keystroke.key == "escape" {
            self.recording = None;
            self.error = None;
            return;
        }
        let Some(chord) = Chord::from_keystroke(keystroke) else {
            return;
        };
        if !chord.has_modifier() {
            self.error = Some(if MAC {
                "Include a modifier key (⌘, ⌃, or ⌥) so normal terminal typing is not intercepted."
            } else {
                "Include a modifier key (Ctrl, Alt, or Super) so normal terminal typing is not intercepted."
            });
            return;
        }
        let conflict = shortcuts::conflict(&self.keybindings(cx), shortcut.id, &chord);
        let warning = chord.warning();
        if conflict.is_none() && warning.is_none() {
            return self.change(cx, |keys| shortcuts::assign(keys, shortcut.id, &chord));
        }
        self.recording = None;
        self.error = None;
        self.pending = Some(Pending {
            shortcut,
            chord,
            conflict,
            warning,
        });
    }

    pub fn confirm(&mut self, cx: &mut Context<Self>) {
        if let Some(pending) = self.pending.take() {
            self.change(cx, |keys| {
                shortcuts::assign(keys, pending.shortcut.id, &pending.chord)
            });
        }
    }

    fn question(&self, mono: &SharedString, cx: &mut Context<Self>) -> Option<Div> {
        let ui = theme::ui();
        let pending = self.pending.as_ref()?;
        let conflict = pending.conflict.map(|other| {
            let keys = pending.chord.labels().join(if MAC { "" } else { "+" });
            div()
                .child(
                    div()
                        .font_family(mono.clone())
                        .font_weight(FontWeight::MEDIUM)
                        .child(keys),
                )
                .child(format!(
                    "is already assigned to {0}. Replacing it will unassign {0}.",
                    other.label
                ))
        });
        let confirm = match pending.conflict {
            Some(_) => format!("Replace for {}", pending.shortcut.label),
            None => "Use Anyway".into(),
        };
        Some(
            div()
                .flex()
                .flex_col()
                .gap_2()
                .px_3()
                .py(px(10.))
                .rounded(px(4.))
                .border_1()
                .border_color(theme::tint(theme::AMBER, 0x66))
                .bg(theme::tint(theme::AMBER, 0x1a))
                .text_size(px(11.5))
                .text_color(ui.fg)
                .child(
                    div()
                        .flex()
                        .gap_2()
                        .child(icon("triangle-alert", 14., rgb(theme::AMBER)))
                        .child(
                            div()
                                .flex()
                                .flex_col()
                                .flex_1()
                                .min_w_0()
                                .gap_1()
                                .children(conflict)
                                .children(pending.warning.clone().map(|warning| {
                                    div().text_color(ui.fg_secondary).child(warning)
                                })),
                        ),
                )
                .child(
                    div()
                        .flex()
                        .justify_end()
                        .gap_2()
                        .child(
                            ui::button("keep", "Cancel", Kind::Plain, true)
                                .h(px(24.))
                                .text_size(px(11.))
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.pending = None;
                                    cx.notify();
                                })),
                        )
                        .child(
                            ui::button("replace", confirm, Kind::Primary, true)
                                .h(px(24.))
                                .text_size(px(11.))
                                .on_click(cx.listener(|this, _, _, cx| this.confirm(cx))),
                        ),
                ),
        )
    }

    fn row(
        &self,
        shortcut: &'static Shortcut,
        keys: &Keybindings,
        mono: &SharedString,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let ui = theme::ui();
        let id = shortcut.id;
        let labels = shortcuts::labels(keys, id);
        let (assigned, customized) = (!labels.is_empty(), keys.contains_key(id));
        let recording = matches!(&self.recording, Some((current, _)) if current.id == id);
        let action = |kind: &'static str, name: &'static str, enabled: bool| {
            let button = ui::icon_button(kind, name, 26., false);
            ui::enable(button, enabled).when(!enabled, |button| button.opacity(0.25))
        };
        row_frame()
            .id(id)
            .child(
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .items_center()
                    .gap(px(6.))
                    .text_color(ui.fg)
                    .child(shortcut.label)
                    .when(customized, |name| {
                        name.child(
                            div()
                                .id("customized")
                                .size(px(6.))
                                .rounded_full()
                                .bg(ui.accent)
                                .tip("Customized"),
                        )
                    }),
            )
            .child(
                keys_box(mono)
                    .id("record")
                    .cursor_pointer()
                    .map(|button| match (recording, assigned) {
                        (true, _) => button
                            .border_color(ui.accent)
                            .bg(ui.accent_soft)
                            .text_color(ui.accent_text)
                            .child("Press keys..."),
                        (_, true) => button.children(labels),
                        _ => button
                            .italic()
                            .text_size(px(11.5))
                            .text_color(ui.fg_muted)
                            .child("Unassigned"),
                    })
                    .when(!recording, |button| {
                        button.hover(|style| style.border_color(ui.accent).bg(ui.surface_hover))
                    })
                    .tip(if recording {
                        "Press new shortcut keys (Esc to cancel)"
                    } else {
                        "Click to change shortcut"
                    })
                    .on_click(cx.listener(move |this, _, _, cx| this.record(shortcut, cx))),
            )
            .child(
                action("disable", "ban", assigned)
                    .tip("Disable shortcut")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if assigned {
                            this.change(cx, |keys| drop(keys.insert(id.into(), None)));
                        }
                    })),
            )
            .child(
                action("reset", "rotate-ccw", customized)
                    .tip("Reset to default")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if customized {
                            this.change(cx, |keys| drop(keys.remove(id)));
                        }
                    })),
            )
    }

    fn list(&self, keys: &Keybindings, mono: &SharedString, cx: &mut Context<Self>) -> Vec<Div> {
        let ui = theme::ui();
        let typed = self.query.read(cx).text().trim().to_string();
        let query = typed.to_lowercase();
        let matches = |category: &str, shortcut: &Shortcut| {
            let keys = shortcuts::format(keys, shortcut.id).unwrap_or("unassigned".into());
            [shortcut.label, category, &keys]
                .iter()
                .any(|text| text.to_lowercase().contains(&query))
        };
        let mut sections = Vec::new();
        for category in CATEGORIES {
            let mut rows: Vec<Stateful<Div>> = SHORTCUTS
                .iter()
                .filter(|s| s.category == category && matches(category, s))
                .map(|shortcut| self.row(shortcut, keys, mono, cx))
                .collect();
            let tabs = ["switch to tab 1–9", "switch to tab 1-9", "tabs"];
            let tab_keys = TAB_KEYS.join(" ").to_lowercase();
            if category == "Tabs"
                && (tabs.iter().any(|text| text.contains(&query)) || tab_keys.contains(&query))
            {
                rows.push(
                    row_frame()
                        .id("tab-keys")
                        .child(div().flex_1().text_color(ui.fg).child("Switch to Tab 1–9"))
                        .child(keys_box(mono).border_color(ui.line).children(TAB_KEYS))
                        // Where the other rows have their two buttons.
                        .child(div().w(px(58.))),
                );
            }
            if rows.is_empty() {
                continue;
            }
            let last = rows.len() - 1;
            let rows = rows.into_iter().enumerate().map(|(ix, row)| {
                row.when(ix < last, |row| {
                    row.border_b_1().border_color(ui.line_subtle)
                })
            });
            sections.push(
                div()
                    .child(
                        div()
                            .mb_1()
                            .px_1()
                            .text_size(px(10.5))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(ui.fg_muted)
                            .child(category.to_uppercase()),
                    )
                    .child(
                        div()
                            .rounded(px(4.))
                            .border_1()
                            .border_color(ui.line_subtle)
                            .bg(ui.input.opacity(0.45))
                            .children(rows),
                    ),
            );
        }
        if sections.is_empty() {
            sections.push(
                div()
                    .flex()
                    .justify_center()
                    .py_8()
                    .text_color(ui.fg_muted)
                    .child(format!("No shortcuts match “{typed}”.")),
            );
        }
        sections
    }
}

fn row_frame() -> Div {
    div()
        .flex()
        .items_center()
        .gap(px(6.))
        .px_3()
        .py(px(6.))
        .text_size(px(12.5))
}

/// The frame around the keys of a shortcut.
fn keys_box(mono: &SharedString) -> Div {
    let ui = theme::ui();
    div()
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .min_w(px(116.))
        .h(px(28.))
        .px(px(10.))
        .rounded(px(4.))
        .border_1()
        .border_color(ui.line_strong)
        .bg(ui.surface)
        .font_family(mono.clone())
        .text_color(ui.fg)
}

impl Render for Shortcuts {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let ui = theme::ui();
        let close = closer(&self.workspace);
        let Some(workspace) = self.workspace.upgrade() else {
            return div().into_any_element();
        };
        let workspace = workspace.read(cx);
        let (keys, hints) = (workspace.keybindings.clone(), workspace.shortcut_hints);
        let mono = workspace.family.clone();
        let query = self.query.read(cx);
        let (searching, focused) = (!query.text().is_empty(), query.focus.is_focused(window));
        let customized = !keys.is_empty();
        let sections = self.list(&keys, &mono, cx);
        let error = self.error.map(|error| -> AnyElement {
            ui::error_box(error).text_size(px(11.5)).into_any_element()
        });
        let body = div()
            .flex()
            .flex_col()
            .gap_3()
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child(
                        ui::field_box(focused)
                            .flex_1()
                            .min_w_0()
                            .rounded(px(4.))
                            .child(icon("search", 14., ui.fg_muted))
                            .child(self.query.clone())
                            .when(searching, |field| {
                                field.child(
                                    ui::icon_button("clear-search", "x", 18., false)
                                        .tip("Clear search")
                                        .on_click(cx.listener(|this, _, _, cx| {
                                            this.query.update(cx, |q, cx| q.set_text("", cx));
                                            cx.notify();
                                        })),
                                )
                            }),
                    )
                    .child(
                        ui::icon_text_button("reset-all", Some(icon("rotate-ccw", 12., ui.fg)), "Reset All", Kind::Plain, customized)
                            .tip("Restore all shortcuts to platform defaults")
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if customized {
                                    this.change(cx, Keybindings::clear);
                                }
                            })),
                    ),
            )
            .children(error)
            .children(self.question(&mono, cx))
            .child(
                div()
                    .id("shortcut-list")
                    .flex()
                    .flex_col()
                    .gap_3()
                    .max_h(px(340.))
                    .overflow_y_scroll()
                    .children(sections),
            )
            .child(
                ui::card()
                    .id("hints")
                    .flex()
                    .gap(px(10.))
                    .cursor_pointer()
                    .hover(|style| style.border_color(ui.line))
                    .child(ui::checkbox(hints))
                    .child(ui::setting(
                        "Show shortcut hints when clicking UI actions",
                        "Briefly displays the keyboard shortcut in the Status Bar when you click a button or switch workspaces with the mouse.",
                    ))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        on_workspace(&this.workspace, cx, |workspace, cx| {
                            workspace.set_shortcut_hints(!hints, cx)
                        });
                    })),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_size(px(11.))
                            .text_color(ui.fg_muted)
                            .child("Click a shortcut to rebind · Press Esc to cancel recording"),
                    )
                    .child({
                        let close = close.clone();
                        ui::button("close", "Close", Kind::Plain, true)
                            .on_click(move |_, window, cx| close(window, cx))
                    }),
            );
        ui::dialog(
            "Keyboard Shortcuts",
            icon("keyboard", 16., ui.accent_icon),
            576.,
            body,
            close,
        )
    }
}
