//! Every command of the app: its shortcut on each system and its place in the menu bar.
//! Shortcuts shared with the Tauri app keep the defaults of `src/lib/shortcuts.ts`.

use gpui::{actions, Action, App, KeyBinding, Menu, MenuItem, OsAction, OsMenu, SystemMenuType};

actions!(
    orca,
    [
        NewTab,
        CloseTab,
        PrevTab,
        NextTab,
        PrevWorktree,
        NextWorktree,
        PrevProject,
        NextProject,
        AddProject,
        ToggleGit,
        ToggleSidebar,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        ChooseTheme,
        Copy,
        Paste,
        SelectAll,
        ClearTerminal,
        Minimize,
        Zoom,
        ToggleFullScreen,
        CloseWindow,
        Hide,
        HideOthers,
        ShowAll,
        Quit,
    ]
);

#[derive(Clone, PartialEq, Debug, Action)]
#[action(namespace = orca, no_json)]
pub struct SelectTab(pub usize);

pub const MAC: bool = cfg!(target_os = "macos");
pub const GIT_HINT: &str = if MAC { "⇧⌘G" } else { "Ctrl+Shift+G" };

/// Key context of the window while no dialog is open.
pub const WORKSPACE: &str = "Workspace";

fn bindings() -> Vec<KeyBinding> {
    let mut all = Vec::new();
    // `mac` and `other` may list alternatives, separated by spaces.
    macro_rules! bind {
        ($context:expr; $($action:expr => $mac:literal, $other:literal;)*) => {$(
            for keys in (if MAC { $mac } else { $other }).split_whitespace() {
                all.push(KeyBinding::new(keys, $action, $context));
            }
        )*};
    }
    bind! { Some(WORKSPACE);
        NewTab => "cmd-t", "ctrl-shift-t";
        CloseTab => "cmd-w", "ctrl-shift-w";
        // The bracket keys report the shifted character on some layouts.
        PrevTab => "cmd-shift-[ cmd-{ cmd-[ ctrl-shift-tab", "ctrl-shift-[ ctrl-{ ctrl-shift-tab";
        NextTab => "cmd-shift-] cmd-} cmd-] ctrl-tab", "ctrl-shift-] ctrl-} ctrl-tab";
        PrevWorktree => "cmd-alt-up", "ctrl-alt-up";
        NextWorktree => "cmd-alt-down", "ctrl-alt-down";
        PrevProject => "cmd-shift-up", "ctrl-shift-up";
        NextProject => "cmd-shift-down", "ctrl-shift-down";
        AddProject => "cmd-o", "ctrl-shift-o";
        ToggleGit => "cmd-shift-g", "ctrl-shift-g";
        ToggleSidebar => "cmd-b", "ctrl-shift-b";
        ZoomIn => "cmd-= cmd-+", "ctrl-= ctrl-+";
        ZoomOut => "cmd--", "ctrl--";
        ZoomReset => "cmd-0", "ctrl-0";
    }
    bind! { None;
        Copy => "cmd-c", "ctrl-shift-c ctrl-insert";
        Paste => "cmd-v", "ctrl-shift-v shift-insert";
        SelectAll => "cmd-a", "ctrl-shift-a";
        ClearTerminal => "cmd-k", "ctrl-shift-k";
        Minimize => "cmd-m", "";
        ToggleFullScreen => "ctrl-cmd-f", "f11";
        CloseWindow => "cmd-shift-w", "alt-f4";
        Hide => "cmd-h", "";
        HideOthers => "cmd-alt-h", "";
        Quit => "cmd-q", "";
    }
    const DIGITS: [(&str, &str); 9] = [
        ("cmd-1", "alt-1"),
        ("cmd-2", "alt-2"),
        ("cmd-3", "alt-3"),
        ("cmd-4", "alt-4"),
        ("cmd-5", "alt-5"),
        ("cmd-6", "alt-6"),
        ("cmd-7", "alt-7"),
        ("cmd-8", "alt-8"),
        ("cmd-9", "alt-9"),
    ];
    all.extend(DIGITS.iter().enumerate().map(|(ix, (mac, other))| {
        let keys = if MAC { mac } else { other };
        KeyBinding::new(keys, SelectTab(ix), Some(WORKSPACE))
    }));
    all
}

/// The macOS menu bar. Items gray out by themselves when nothing on screen handles them.
fn menus() -> Vec<Menu> {
    vec![
        Menu::new("Orca Lite").items([
            MenuItem::SystemMenu(OsMenu {
                name: "Services".into(),
                menu_type: SystemMenuType::Services,
            }),
            MenuItem::separator(),
            MenuItem::action("Hide Orca Lite", Hide),
            MenuItem::action("Hide Others", HideOthers),
            MenuItem::action("Show All", ShowAll),
            MenuItem::separator(),
            MenuItem::action("Quit Orca Lite", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Terminal Tab", NewTab),
            MenuItem::action("Open Project Folder...", AddProject),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action("Clear Terminal", ClearTerminal),
        ]),
        Menu::new("View").items([
            MenuItem::action("Toggle Sidebar", ToggleSidebar),
            MenuItem::action("Source Control", ToggleGit),
            MenuItem::action("Color Theme...", ChooseTheme),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Actual Size", ZoomReset),
        ]),
        Menu::new("Go").items([
            MenuItem::action("Next Tab", NextTab),
            MenuItem::action("Previous Tab", PrevTab),
            MenuItem::separator(),
            MenuItem::action("Next Worktree", NextWorktree),
            MenuItem::action("Previous Worktree", PrevWorktree),
            MenuItem::action("Next Project", NextProject),
            MenuItem::action("Previous Project", PrevProject),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::action("Zoom", Zoom),
            MenuItem::action("Toggle Full Screen", ToggleFullScreen),
        ]),
    ]
}

/// Registers shortcuts, app-wide commands and, on macOS, the menu bar.
pub fn init(cx: &mut App) {
    cx.bind_keys(bindings());
    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &HideOthers, cx| cx.hide_other_apps());
    cx.on_action(|_: &ShowAll, cx| cx.unhide_other_apps());
    if MAC {
        cx.set_menus(menus());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_shortcut_runs_one_command() {
        let mut seen = HashSet::new();
        for binding in bindings() {
            let keys: Vec<_> = binding
                .keystrokes()
                .iter()
                .map(|k| format!("{:?} {}", k.modifiers(), k.key()))
                .collect();
            assert!(seen.insert(keys.clone()), "{keys:?} is bound twice");
        }
    }
}
