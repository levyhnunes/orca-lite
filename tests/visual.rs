//! Drives real shells through the real renderer, off screen: types, composes, selects,
//! scrolls and runs TUIs, asserting on the grid and saving PNGs for inspection.
//!
//! `ORCA_VISUAL_OUT=<dir> cargo test --test visual`

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    mac::run();
}

#[cfg(target_os = "macos")]
mod mac {
    use gpui::{
        point, prelude::*, px, size, AnyWindowHandle, Bounds, Entity, InputHandler, Modifiers,
        MouseButton, Pixels, Point, ScrollDelta, ScrollEvent, VisualTestAppContext,
    };
    use objc2::{msg_send, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSString};
    use orca_lite::{
        agent::{AgentStatus, AgentStatusEvent},
        commands,
        comments::Comment,
        diff::Kind,
        element::FRAMES,
        host::Services,
        modals::Modal,
        persist,
        pty_host::{client::HostClient, PtyHost},
        shortcuts,
        store::{PersistedState, Project},
        view::{TerminalInput, TerminalView},
        workspace::{Layout, TabSpec, Workspace, PANE_RENDERS},
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::{
        path::{Path, PathBuf},
        process::{Command, Stdio},
        sync::atomic::Ordering,
        time::{Duration, Instant},
    };

    struct Harness {
        cx: VisualTestAppContext,
        window: AnyWindowHandle,
        workspace: Entity<Workspace>,
        out: PathBuf,
    }

    impl Harness {
        fn view(&self) -> Entity<TerminalView> {
            self.cx.read(|cx| {
                let workspace = self.workspace.read(cx);
                workspace.active_tab().expect("no tab on screen").clone()
            })
        }

        fn pump(&mut self) {
            std::thread::sleep(Duration::from_millis(15));
            self.cx.run_until_parked();
            let _ = self
                .cx
                .update_window(self.window, |_, window, cx| window.draw(cx).clear(cx));
        }

        fn screen(&self) -> String {
            let view = self.view();
            self.cx.read(|cx| {
                view.read(cx)
                    .session
                    .as_ref()
                    .map_or(String::new(), |s| s.screen_text())
            })
        }

        fn wait(&mut self, what: &str, done: impl Fn(&str) -> bool) -> String {
            let start = Instant::now();
            loop {
                self.pump();
                let screen = self.screen();
                if done(&screen) {
                    println!("ok   {what}");
                    return screen;
                }
                if start.elapsed() > Duration::from_secs(12) {
                    self.shot("failure");
                    panic!("timed out: {what}\n{screen}");
                }
            }
        }

        fn until(&mut self, what: &str, done: impl Fn(&Workspace, &gpui::App) -> bool) {
            let start = Instant::now();
            loop {
                self.pump();
                if self.cx.read(|cx| done(self.workspace.read(cx), cx)) {
                    println!("ok   {what}");
                    return;
                }
                if start.elapsed() > Duration::from_secs(12) {
                    self.shot("failure");
                    panic!("timed out: {what}");
                }
            }
        }

        /// Moves there first: some buttons only exist under the pointer.
        fn click(&mut self, x: f32, y: f32) {
            let (at, none) = (point(px(x), px(y)), Modifiers::default());
            self.cx.simulate_mouse_move(self.window, at, None, none);
            self.pump();
            self.cx.simulate_click(self.window, at, none);
            self.pump();
        }

        /// Delivers a key to the native view, as macOS does. `native` is AppKit's character.
        fn native_key(&mut self, code: u16, native: char, flags: NSEventModifierFlags) {
            let view = self
                .cx
                .update_window(
                    self.window,
                    |_, window, _| match HasWindowHandle::window_handle(window).unwrap().as_raw() {
                        RawWindowHandle::AppKit(handle) => handle.ns_view.cast::<AnyObject>(),
                        other => panic!("not AppKit: {other:?}"),
                    },
                )
                .unwrap();
            let chars = NSString::from_str(&native.to_string());
            let event =
                NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::new(0., 0.), flags, 0., 0, None, &chars, &chars, false, code,
                )
                .unwrap();
            let event: &NSEvent = &event;
            // SAFETY: the view outlives the call and both selectors take one NSEvent.
            unsafe {
                let view = view.as_ref();
                // As in a window in use: the input method sees the key before the app.
                let context: *mut AnyObject = msg_send![view, inputContext];
                let _: () = msg_send![context, activate];
                let handled: bool = msg_send![view, performKeyEquivalent: event];
                if !handled {
                    let _: () = msg_send![view, keyDown: event];
                }
            }
            self.pump();
        }

        fn run_line(&mut self, line: &str) {
            self.cx.simulate_input(self.window, line);
            self.cx.simulate_keystrokes(self.window, "enter");
        }

        fn shot(&mut self, name: &str) {
            self.pump();
            let image = self.cx.capture_screenshot(self.window).unwrap();
            image.save(self.out.join(format!("{name}.png"))).unwrap();
        }

        /// Window position of the first occurrence of `needle`, plus a column offset.
        fn locate(&self, needle: &str, offset: f32) -> Point<Pixels> {
            let screen = self.screen();
            let (row, col) = screen
                .lines()
                .enumerate()
                .filter_map(|(row, line)| {
                    let byte = line.find(needle)?;
                    Some((row, line[..byte].chars().count()))
                })
                .last()
                .unwrap_or_else(|| panic!("{needle:?} not on screen:\n{screen}"));
            let geometry = self.cx.read(|cx| self.view().read(cx).geometry);
            point(
                geometry.bounds.left() + geometry.cell.width * (col as f32 + offset),
                geometry.bounds.top() + geometry.cell.height * (row as f32 + 0.5),
            )
        }

        fn input(&mut self, f: impl FnOnce(&mut TerminalInput, &mut gpui::Window, &mut gpui::App)) {
            let mut input = TerminalInput {
                view: self.view(),
                cursor: Bounds::default(),
            };
            self.cx
                .update_window(self.window, |_, window, cx| f(&mut input, window, cx))
                .unwrap();
        }
    }

    fn git(cwd: &Path, args: &[&str]) {
        let identity = ["-c", "user.name=Test", "-c", "user.email=test@example.com"];
        let run = Command::new("git")
            .args(identity)
            .args(args)
            .current_dir(cwd)
            .output();
        let output = run.unwrap();
        assert!(output.status.success(), "git {args:?}: {output:?}");
    }

    /// AppKit allows one harness per process, so each part runs in its own, side by side.
    pub fn run() {
        let part = match std::env::var("ORCA_VISUAL_PART") {
            Ok(part) => part,
            Err(_) => return run_parts(&["terminal", "worktrees", "dialogs", "restart"]),
        };
        let mut world = setup(&part);
        match part.as_str() {
            "terminal" => terminal(&mut world.h),
            "worktrees" => worktrees(world),
            "dialogs" => dialogs(world),
            "restart" => restart(world),
            _ => panic!("no such part: {part}"),
        }
    }

    fn run_parts(parts: &[&str]) {
        let running: Vec<_> = parts
            .iter()
            .map(|part| {
                let test = std::env::current_exe().unwrap();
                let mut test = Command::new(test);
                let test = test.env("ORCA_VISUAL_PART", part);
                let output = [Stdio::piped(), Stdio::piped()];
                let [stdout, stderr] = output;
                test.stdout(stdout).stderr(stderr).spawn().unwrap()
            })
            .collect();
        let mut failed = Vec::new();
        for (part, child) in parts.iter().zip(running) {
            let output = child.wait_with_output().unwrap();
            println!("--- {part}");
            print!("{}", String::from_utf8_lossy(&output.stdout));
            eprint!("{}", String::from_utf8_lossy(&output.stderr));
            if !output.status.success() {
                failed.push(*part);
            }
        }
        assert!(failed.is_empty(), "failed: {failed:?}");
    }

    /// Terminals outlive the window in the "restart" part only. In the temporary folder
    /// because the path of a socket has to be short.
    fn pty_host(part: &str) -> PtyHost {
        if part != "restart" {
            return PtyHost::default();
        }
        let dir = std::env::temp_dir().join(format!("olv-{}", std::process::id()));
        let app = env!("CARGO_BIN_EXE_orca-lite");
        PtyHost::with_client(HostClient::new(dir, app.into()))
    }

    struct World {
        h: Harness,
        home: PathBuf,
        home_path: String,
        repo_path: String,
        data: PathBuf,
        code: String,
    }

    fn setup(part: &str) -> World {
        let out = PathBuf::from(
            std::env::var("ORCA_VISUAL_OUT").unwrap_or_else(|_| "target/visual".into()),
        );
        let home = out.join(part).join("home");
        std::fs::create_dir_all(&home).unwrap();
        let home = home.canonicalize().unwrap();
        std::fs::write(home.join(".zshrc"), "PS1='$ '\n").unwrap();
        let numbered: String = (1..=300).map(|n| format!("line {n}\n")).collect();
        std::fs::write(home.join("lines.txt"), numbered).unwrap();
        // Single-threaded at this point; every shell below inherits the throwaway home.
        std::env::set_var("HOME", &home);
        // The home may sit inside a real repository: Git must never find it.
        std::env::set_var("GIT_CEILING_DIRECTORIES", home.parent().unwrap());
        std::env::set_var("ZDOTDIR", &home);
        std::env::set_var("SHELL", "/bin/zsh");

        // A project with one extra worktree, as the sidebar would find it.
        let _ = std::fs::remove_dir_all(home.join("demo"));
        let _ = std::fs::remove_dir_all(home.join("demo.worktrees"));
        // What an earlier run installed.
        let _ = std::fs::remove_dir_all(home.join(".claude"));
        let repo = home.join("demo");
        std::fs::create_dir(&repo).unwrap();
        git(&repo, &["init", "-q", "-b", "main"]);
        let code: String = (1..=80).map(|n| format!("let x{n} = {n};\n")).collect();
        std::fs::write(repo.join("app.rs"), &code).unwrap();
        git(&repo, &["add", "."]);
        git(&repo, &["commit", "-qm", "First commit"]);
        git(
            &repo,
            &[
                "worktree",
                "add",
                "-q",
                "-b",
                "feat-a",
                "../demo.worktrees/feat-a",
            ],
        );
        let repo_path = repo.to_str().unwrap().to_string();
        let state = PersistedState {
            projects: vec![Project {
                id: "demo".into(),
                name: "demo".into(),
                path: repo_path.clone(),
                emoji: Some("🐋".into()),
            }],
            theme: Some("vscode-dark".into()),
            ..Default::default()
        };

        let data = home.join("data");
        let _ = std::fs::remove_dir_all(&data);
        let services = Services::start(&data, &home, pty_host(part));
        let mut cx = VisualTestAppContext::new(gpui_platform::current_platform(false));
        cx.update(commands::init);
        let mut workspace = None;
        let window = cx
            .open_offscreen_window(size(px(1200.), px(720.)), |window, cx| {
                let tab = TabSpec {
                    cwd: if part == "dialogs" {
                        repo.clone()
                    } else {
                        home.clone()
                    },
                    prefill: None,
                };
                let entity = cx.new(|cx| Workspace::new(services, state, vec![tab], window, cx));
                workspace = Some(entity.clone());
                entity
            })
            .unwrap();
        let mut h = Harness {
            cx,
            window: window.into(),
            workspace: workspace.unwrap(),
            out,
        };

        h.wait("shell prompt appears", |s| s.contains("$"));
        World {
            h,
            home_path: home.to_str().unwrap().to_string(),
            home,
            repo_path,
            data,
            code,
        }
    }

    fn terminal(h: &mut Harness) {
        // Line editing through real AppKit events. Each case edits the line, then runs it.
        const ARROW: NSEventModifierFlags =
            NSEventModifierFlags::NumericPad.union(NSEventModifierFlags::Function);
        let option = NSEventModifierFlags::Option;
        let command = NSEventModifierFlags::Command;
        let (backspace, delete) = ((51, '\u{7f}'), (117, '\u{f728}'));
        let (left, right) = ((123, '\u{f702}'), (124, '\u{f703}'));
        let cases = [
            (
                "option-backspace",
                "echo a1 b1 c1",
                vec![(backspace, option)],
                "",
                "a1 b1",
            ),
            (
                "option-left",
                "echo a2 b2",
                vec![(left, option | ARROW)],
                "X",
                "a2 Xb2",
            ),
            (
                "option-right",
                "echo a3 b3",
                vec![
                    (left, option | ARROW),
                    (left, option | ARROW),
                    (right, option | ARROW),
                ],
                "X",
                "a3 Xb3",
            ),
            (
                "option-delete",
                "echo a4 b4",
                vec![(left, option | ARROW), (delete, option | ARROW)],
                "c4",
                "a4 c4",
            ),
            (
                "command-backspace",
                "echo a5",
                vec![(backspace, command)],
                "echo b5",
                "b5",
            ),
            (
                "command-left",
                "a6",
                vec![(left, command | ARROW)],
                "echo ",
                "a6",
            ),
            (
                "command-right",
                "echo a7",
                vec![(left, option | ARROW), (right, command | ARROW)],
                "Z",
                "a7Z",
            ),
        ];
        let mut broken = Vec::new();
        for (name, typed, keys, then, expected) in cases {
            h.run_line("clear");
            h.wait("clean screen", |s| s.trim() == "$");
            h.cx.simulate_input(h.window, typed);
            h.pump();
            for ((code, native), flags) in keys {
                h.native_key(code, native, flags);
            }
            h.cx.simulate_input(h.window, then);
            h.cx.simulate_keystrokes(h.window, "enter");
            for _ in 0..20 {
                h.pump();
            }
            let ok = h.screen().lines().any(|line| line.trim_end() == expected);
            println!("{} {name}", if ok { "ok  " } else { "FAIL" });
            if !ok {
                println!("{}", h.screen().trim_end());
                broken.push(name);
            }
        }
        assert!(broken.is_empty(), "broken editing keys: {broken:?}");

        h.run_line("echo 'ação ünï 日本語 👩 ok' | tr a-z a-z");
        h.wait("accents, CJK and emoji round-trip", |s| {
            s.lines().any(|l| l.starts_with("ação ünï 日本語 👩 ok"))
        });

        // Dead key: the composition is shown but not sent until it is committed.
        h.cx.simulate_input(h.window, "echo caf");
        h.input(|input, window, cx| {
            input.replace_and_mark_text_in_range(None, "´", None, window, cx)
        });
        h.shot("ime-composing");
        assert!(
            !h.screen().contains("caf´"),
            "composition leaked to the PTY"
        );
        h.input(|input, window, cx| input.replace_text_in_range(None, "é", window, cx));
        h.cx.simulate_keystrokes(h.window, "enter");
        h.wait("dead-key composition commits once", |s| {
            s.lines().any(|l| l == "café")
        });

        h.run_line("echo select-this-word; echo 'veja https://example.com/a_(b), fim'");
        h.wait("output to select", |s| {
            s.lines().any(|l| l == "select-this-word")
        });
        let (from, to) = (
            h.locate("select-this-word", 0.1),
            h.locate("select-this-word", 11.9),
        );
        let none = Modifiers::default();
        h.cx.simulate_mouse_down(h.window, from, MouseButton::Left, none);
        h.cx.simulate_mouse_move(h.window, to, MouseButton::Left, none);
        h.shot("selection");
        h.cx.simulate_mouse_up(h.window, to, MouseButton::Left, none);
        let view = h.view();
        let selected = h.cx.read(|cx| {
            let view = view.read(cx);
            let term = view.session.as_ref().unwrap().term.lock();
            term.selection_to_string()
        });
        assert_eq!(selected.as_deref(), Some("select-this-"));
        println!("ok   mouse drag selects text");

        let link = h.locate("https://example.com/a_(b), fim", 5.);
        h.cx.simulate_mouse_move(h.window, link, None, none);
        let uri =
            h.cx.read(|cx| view.read(cx).link.as_ref().map(|l| l.uri.clone()));
        assert_eq!(uri.as_deref(), Some("https://example.com/a_(b)"));
        println!("ok   hovering finds the URL");
        h.shot("link");

        h.run_line("cat lines.txt");
        h.wait("long output", |s| s.contains("line 300"));
        assert!(h.cx.read(|cx| view.read(cx).link.is_none()), "stale link");
        println!("ok   new output drops the hovered link");
        let at = h.locate("line 300", 0.);
        let wheel = |lines: f32| ScrollEvent {
            position: at,
            delta: ScrollDelta::Pixels(point(px(0.), px(lines))),
            ..Default::default()
        };
        h.cx.simulate_event(h.window, wheel(2000.));
        h.wait("wheel scrolls back", |s| !s.contains("line 300"));
        h.cx.simulate_input(h.window, " ");
        h.wait("typing returns to the prompt", |s| s.contains("line 300"));

        h.run_line("clear; vim -u NONE -c 'set mouse=a ttymouse=sgr number' lines.txt");
        h.wait("vim opens", |s| s.contains("1 line 1\n"));
        h.shot("vim");
        h.cx.simulate_event(h.window, wheel(-400.));
        h.wait("vim receives wheel reports", |s| {
            !s.contains("  1 line 1\n")
        });
        h.cx.simulate_keystrokes(h.window, "escape : q ! enter");
        h.wait("vim restores the main screen", |s| !s.contains("line 1"));

        h.run_line("printf '\\e]777;notify;Claude;needs your permission\\a'");
        h.wait("prompt after OSC 777", |s| s.contains("permission"));
        for _ in 0..10 {
            h.pump();
        }
        assert_eq!(
            h.cx.read(|cx| view.read(cx).agent.status()),
            AgentStatus::Waiting
        );
        println!("ok   OSC 777 marks the tab as waiting");

        h.run_line("clear; seq 1 200");
        h.wait("more output", |s| s.contains("200"));
        h.cx.simulate_input(h.window, "echo meio");
        h.wait("half a command", |s| s.contains("echo meio"));
        h.cx.simulate_keystrokes(h.window, "cmd-k");
        h.wait("cmd-k keeps only the line being typed", |s| {
            s.trim_end() == "$ echo meio"
        });
        h.cx.simulate_event(h.window, wheel(2000.));
        h.wait("and drops the scrollback", |s| {
            s.trim_end() == "$ echo meio"
        });
        h.cx.simulate_keystrokes(h.window, "enter");
        h.wait("which still runs", |s| s.lines().any(|l| l == "meio"));

        h.run_line("exit 3");
        h.wait("leaving the shell says so", |s| {
            s.contains("[Process exited with code 3]")
        });
        assert_eq!(h.screen().matches("[Process exited").count(), 1);
        h.shot("exited");
        h.click(1200. - 70., 720. - 30. - 18.);
        h.wait("the button starts another one", |s| s.trim() == "$");

        h.run_line(
            "clear; printf '\\e[1mbold\\e[0m \\e[3mitalic\\e[0m \\e[4munder\\e[0m \\e[9mstrike\\e[0m \\e[7minverse\\e[0m \\e[38;2;255;120;0mtruecolor\\e[0m\\n╭──────┬──────╮\\n│ caixa│ ▐▛█▜▌│\\n├──────┼──────┤\\n╰──────┴──────╯\\n░▒▓█ ▁▂▃▄▅▆▇█ ⏺ ✻ ⎿ ➜\\n'",
        );
        h.wait("styles and box drawing", |s| s.contains("caixa│"));
        h.shot("styles");

        if let Ok(claude) = std::env::var("ORCA_VISUAL_CLAUDE") {
            h.run_line(&format!("clear; {claude}"));
            h.wait("Claude Code draws its first screen", |s| {
                s.contains("Claude") && s.lines().filter(|l| !l.trim().is_empty()).count() > 8
            });
            for _ in 0..60 {
                h.pump();
            }
            h.shot("claude");
            h.cx.simulate_keystrokes(h.window, "ctrl-c ctrl-c");
        }
    }

    fn worktrees(world: World) {
        let World {
            mut h,
            home,
            home_path,
            repo_path,
            code,
            ..
        } = world;
        let feat_a = home.join("demo.worktrees/feat-a");
        h.cx.simulate_keystrokes(h.window, "cmd-t");
        h.pump();
        h.until("cmd-t opens a second tab", |w, _| {
            w.spaces[&home_path].tabs.len() == 2
        });
        h.wait("second shell starts", |s| s.contains("$"));
        h.shot("tabs");

        // Sidebar rows, top down: demo, main, feat-a, "New worktree...", then the home folder.
        const ROW: f32 = 24.;
        const TOP: f32 = 35. + 38. + 22. + 2. + ROW / 2.;
        h.until("the sidebar lists the worktrees", |w, _| {
            w.repos.get("demo").is_some_and(|r| r.worktrees.len() == 2) && w.projects.len() == 2
        });
        h.click(150., TOP + 2. * ROW);
        h.until("clicking a worktree shows it", |w, _| {
            Path::new(&w.current) == feat_a && w.current_branch().as_deref() == Some("feat-a")
        });
        h.wait("its shell starts", |s| s.contains("$"));
        h.run_line("basename $PWD");
        h.wait("the shell runs inside the worktree", |s| {
            s.lines().any(|l| l == "feat-a")
        });
        let before = PANE_RENDERS.load(Ordering::Relaxed);
        let frames = FRAMES.load(Ordering::Relaxed);
        h.run_line("for n in {1..40}; do echo saida $n; sleep 0.02; done");
        h.wait("output streams in", |s| s.contains("saida 40"));
        assert!(FRAMES.load(Ordering::Relaxed) > frames + 20);
        assert_eq!(PANE_RENDERS.load(Ordering::Relaxed), before);
        println!("ok   terminal output never repaints the sidebar or the tabs");
        h.shot("sidebar");
        h.cx.simulate_keystrokes(h.window, "cmd-alt-up");
        h.until("cmd-alt-up goes to the root worktree", |w, _| {
            w.current == repo_path
        });
        h.cx.simulate_keystrokes(h.window, "cmd-shift-down");
        h.until("cmd-shift-down goes to the next project", |w, _| {
            w.current == home_path
        });
        // The back button, left of the command center, after the traffic lights.
        h.click(78. + 12., 35. / 2.);
        h.until("back returns to the workspace before", |w, _| {
            w.current == repo_path
        });
        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace
                .update(cx, |w, cx| w.navigate(false, window, cx))
        })
        .unwrap();
        h.until("and further back", |w, _| Path::new(&w.current) == feat_a);
        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| w.navigate(true, window, cx))
        })
        .unwrap();
        h.until("forward undoes it", |w, _| {
            w.current == repo_path && w.can_navigate(true)
        });
        h.cx.simulate_keystrokes(h.window, "cmd-shift-down");
        h.until("going elsewhere drops what was ahead", |w, _| {
            w.current == home_path && !w.can_navigate(true)
        });

        h.click(150., TOP + 3. * ROW);
        h.until(
            "the new worktree dialog lists the branches",
            |w, cx| matches!(&w.modal, Some(Modal::Create(d)) if d.read(cx).branches.len() == 2),
        );
        h.cx.simulate_input(h.window, "feat/novo");
        h.shot("new-worktree");
        h.cx.simulate_keystrokes(h.window, "enter");
        let novo = home.join("demo.worktrees/feat-novo");
        h.until("enter creates the worktree and opens it", |w, _| {
            Path::new(&w.current) == novo && w.modal.is_none()
        });
        h.wait("a shell starts in it", |s| s.contains("$"));

        let edited = code.replace("x40 = 40", "x40 = 41") + "\tfim(\"ação\");\n";
        std::fs::write(novo.join("app.rs"), edited).unwrap();
        let long = format!("olá {}\ncurta\n", "palavra ".repeat(60));
        std::fs::write(novo.join("novo.txt"), long).unwrap();
        h.cx.simulate_keystrokes(h.window, "cmd-shift-g");
        h.until("the Git panel shows the pending diff", |w, cx| {
            w.git.as_ref().is_some_and(|panel| {
                let panel = panel.read(cx);
                let (path, lines) = panel.shown_diff();
                let added = lines.iter().filter(|l| l.kind == Kind::Add).count();
                panel.changed_paths() == ["app.rs", "novo.txt"] && path == "app.rs" && added == 2
            })
        });
        h.shot("git-changes");
        // The same review in the minimal layout takes the whole window.
        h.cx.update_entity(&h.workspace, |w, cx| w.set_layout(Layout::Minimal, cx));
        h.pump();
        h.shot("layout-minimal-review");
        h.cx.update_entity(&h.workspace, |w, cx| w.set_layout(Layout::Classic, cx));
        h.pump();
        let split = |h: &mut Harness, on: bool| {
            h.cx.update_entity(&h.workspace, |w, cx| {
                w.split_diff = on;
                w.git.as_ref().unwrap().update(cx, |_, cx| cx.notify());
            });
        };
        split(&mut h, false);
        h.shot("git-unified");
        split(&mut h, true);
        let panel = h.cx.read(|cx| h.workspace.read(cx).git.clone().unwrap());
        h.cx.update_entity(&panel, |panel, cx| panel.toggle_full_file(cx));
        h.until("the whole file can be shown", |_, cx| {
            panel.read(cx).shown_diff().1.len() == 82
        });
        h.shot("git-full-file");
        h.cx.simulate_keystrokes(h.window, "r");
        h.until(
            "r marks the file reviewed and moves to the next",
            |_, cx| {
                let panel = panel.read(cx);
                panel.shown_diff().0 == "novo.txt" && panel.reviewed_count(cx) == 1
            },
        );
        h.shot("git-long-line");
        std::fs::write(novo.join("app.rs"), code.replace("x40 = 40", "x40 = 42")).unwrap();
        h.cx.simulate_keystrokes(h.window, "up");
        h.until(
            "a file that changed after its review needs another",
            |_, cx| {
                let panel = panel.read(cx);
                let (path, lines) = panel.shown_diff();
                let changed = lines.iter().any(|l| l.text.contains("x40 = 42"));
                path == "app.rs" && changed && panel.reviewed_count(cx) == 0
            },
        );
        h.cx.simulate_keystrokes(h.window, "right");
        h.until("the history tab shows the commit and its diff", |w, cx| {
            let panel = w.git.as_ref().unwrap().read(cx);
            let (path, lines) = panel.shown_diff();
            panel.subjects() == ["First commit"] && path == "app.rs" && lines.len() == 81
        });
        h.shot("git-history");
        h.cx.simulate_keystrokes(h.window, "escape");
        h.until("escape returns to the terminal", |w, _| w.git.is_none());

        // Lines picked in the review become comments that go to the agent's terminal.
        h.cx.simulate_keystrokes(h.window, "cmd-shift-g");
        h.until("the review opens on the changed file", |w, cx| {
            w.git.as_ref().is_some_and(|panel| {
                let (path, lines) = panel.read(cx).shown_diff();
                path == "app.rs" && lines.iter().any(|l| l.text.contains("x40 = 42"))
            })
        });
        let panel = h.cx.read(|cx| h.workspace.read(cx).git.clone().unwrap());
        split(&mut h, false);
        let (del, add) = h.cx.read(|cx| {
            let lines = panel.read(cx).shown_diff().1;
            let at = |kind, text: &str| {
                lines
                    .iter()
                    .position(|l| l.kind == kind && l.text.contains(text))
                    .unwrap()
            };
            (at(Kind::Del, "x40 = 40"), at(Kind::Add, "x40 = 42"))
        });
        // Drags from the "+" of one row to the next, as GitHub does. Rows start under the
        // title bar, the tabs and the bar of the diff; the "+" is at the left of the diff.
        let at = |ix: usize| {
            let x = 48. + 256. + 272. + 12.;
            point(px(x), px(35. + 35. + 52. + 1. + 20. * ix as f32 + 10.))
        };
        let none = Modifiers::default();
        h.cx.simulate_mouse_move(h.window, at(del), None, none);
        h.pump();
        h.cx.simulate_mouse_down(h.window, at(del), MouseButton::Left, none);
        h.pump();
        h.shot("git-comment-drag");
        h.cx.simulate_mouse_move(h.window, at(add), MouseButton::Left, none);
        h.pump();
        h.cx.simulate_mouse_up(h.window, at(add), MouseButton::Left, none);
        h.pump();
        assert_eq!(
            h.cx.read(|cx| panel.read(cx).picked_lines()),
            Some((del, add))
        );
        h.cx.simulate_input(h.window, "keep 40 here");
        h.cx.update_entity(&h.workspace, |w, _| w.toast = None);
        h.shot("git-comment");
        h.cx.simulate_keystrokes(h.window, "enter");
        h.until("enter queues the comment", |w, cx| {
            let comments = &w.comments[&w.current];
            comments.len() == 1
                && comments[0].note == "keep 40 here"
                && comments[0].lines == "line 40"
                && panel.read(cx).picked_lines().is_none()
        });
        split(&mut h, true);
        h.shot("git-comments");
        h.cx.simulate_keystrokes(h.window, "cmd-enter");
        h.until("cmd-enter types them into the terminal", |w, _| {
            w.git.is_none() && !w.comments.contains_key(&w.current)
        });
        h.wait("zsh takes them as one paste, run by nobody", |s| {
            s.contains("Comments from my review")
                && s.contains("+let x40 = 42;")
                && s.contains("keep 40 here")
        });
        h.shot("git-sent");
        h.cx.simulate_keystrokes(h.window, "ctrl-c");
        // `cat` would run each pasted line: it gets nothing.
        h.cx.simulate_input(h.window, "cat");
        h.cx.simulate_keystrokes(h.window, "enter");
        h.wait("cat runs", |s| s.lines().any(|l| l.trim() == "$ cat"));
        h.cx.update_entity(&h.workspace, |w, _| {
            let comment = Comment::new("app.rs", None, &[], "later");
            w.comments.insert(w.current.clone(), vec![comment]);
        });
        h.cx.simulate_keystrokes(h.window, "cmd-shift-g");
        h.until("the review opens", |w, _| w.git.is_some());
        h.cx.simulate_keystrokes(h.window, "cmd-enter");
        h.until("a program without bracketed paste gets nothing", |w, _| {
            w.git.is_some()
                && w.comments[&w.current].len() == 1
                && w.toast
                    .as_ref()
                    .is_some_and(|(text, _)| text.contains("each line"))
        });
        h.cx.simulate_keystrokes(h.window, "escape");
        h.until("back to the terminal", |w, _| w.git.is_none());
        h.cx.simulate_keystrokes(h.window, "ctrl-c");
        h.cx.update_entity(&h.workspace, |w, _| w.comments.clear());

        // Rows are now demo, main, feat-a, feat/novo: its trash icon is at the right edge.
        let trash = 48. + 256. - 1. - 8. - 8.;
        h.click(trash, TOP + 3. * ROW);
        h.until("the trash icon asks before removing", |w, cx| {
            matches!(&w.modal, Some(Modal::Remove(dialog))
                if dialog.read(cx).worktree.branch.as_deref() == Some("feat/novo"))
        });
        h.cx.simulate_keystrokes(h.window, "enter");
        h.until("Git refuses a dirty worktree", |w, cx| {
            matches!(&w.modal, Some(Modal::Remove(dialog)) if dialog.read(cx).error.is_some())
        });
        h.shot("remove-worktree");
        assert!(novo.join("novo.txt").exists());
        assert_eq!(
            h.cx.read(|cx| h.workspace.read(cx).spaces[novo.to_str().unwrap()]
                .tabs
                .len()),
            1
        );
        let dialog = h.cx.read(|cx| match &h.workspace.read(cx).modal {
            Some(Modal::Remove(dialog)) => dialog.clone(),
            _ => unreachable!(),
        });
        h.cx.update_entity(&dialog, |dialog, _| dialog.force = true);
        h.cx.simulate_keystrokes(h.window, "enter");
        h.until("forcing removes it and returns to the project", |w, _| {
            w.modal.is_none() && w.current == repo_path
        });
        assert!(!novo.exists());

        h.click(24., 720. - 30. - 4. - 24.);
        h.until("the theme list opens", |w, _| {
            matches!(w.modal, Some(Modal::Themes(_)))
        });
        h.shot("themes");
        h.cx.simulate_keystrokes(h.window, "escape cmd-b");
        h.until("escape closes the theme list", |w, _| {
            w.modal.is_none() && !w.sidebar_open
        });
        h.shot("sidebar-hidden");

        let paint = |h: &mut Harness, id| {
            orca_lite::theme::set_by_id(id, false);
            h.cx.update_entity(&h.workspace, |_, cx| cx.notify());
        };
        h.cx.simulate_keystrokes(h.window, "cmd-b");
        paint(&mut h, "vscode-light");
        h.shot("vscode-light");
        paint(&mut h, "graphite");
        h.shot("graphite");
        // The bar under the terminal sums up what the worktree changed.
        let app = std::path::Path::new(&repo_path).join("app.rs");
        let before = std::fs::read_to_string(&app).unwrap();
        std::fs::write(
            &app,
            before.replacen("let x1 = 1;\n", "let y = 0;\nlet z = 0;\n", 1),
        )
        .unwrap();
        h.cx.update_entity(&h.workspace, |w, cx| w.set_layout(Layout::Minimal, cx));
        h.until("the bar reads the worktree's changes", |w, _| {
            w.changes.as_ref().is_some_and(|(path, c)| {
                *path == repo_path && (c.files, c.additions, c.deletions, c.sync) == (1, 2, 1, None)
            })
        });
        // A command in the terminal on screen may change files: the bar reads them once it
        // is quiet.
        let notes = std::path::Path::new(&repo_path).join("notes.md");
        std::fs::write(&notes, "a note\n").unwrap();
        h.cx.simulate_input(h.window, "true");
        h.cx.simulate_keystrokes(h.window, "enter");
        // Test time moves only when told to: past the quiet wait, as long as output comes.
        let reread = |h: &Harness| {
            h.cx.read(|cx| {
                let w = h.workspace.read(cx);
                w.changes.as_ref().is_some_and(|(_, c)| c.files == 2)
            })
        };
        for _ in 0..40 {
            if reread(&h) {
                break;
            }
            h.cx.advance_clock(Duration::from_millis(300));
            h.pump();
        }
        assert!(
            reread(&h),
            "the bar reads them again after the terminal prints"
        );
        println!("ok   the bar reads them again after the terminal prints");
        std::fs::remove_file(&notes).unwrap();
        h.shot("layout-minimal-graphite");
        paint(&mut h, "vscode-dark");
        h.shot("layout-minimal");
        std::fs::write(&app, before).unwrap();
        agent_tabs(&mut h, &home, &paint);
        h.cx.update_entity(&h.workspace, |w, cx| w.set_layout(Layout::Classic, cx));
        h.pump();
    }

    /// A program the system takes for Claude Code, with a title as it writes them.
    fn fake_claude(home: &Path) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let claude = home.join("claude");
        let script = "#!/bin/sh\nprintf '\\033]0;\u{2733} Abas do Minimal\\007'\nsleep 600\n";
        std::fs::write(&claude, script).unwrap();
        std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();
        claude
    }

    fn hook(tab: &TerminalView, agent: &str, status: AgentStatus) -> AgentStatusEvent {
        AgentStatusEvent {
            tab_id: tab.id.clone(),
            pty_id: None,
            status,
            reason: None,
            agent_name: Some(agent.into()),
            message: None,
            prompt_submitted: false,
            session_ended: false,
        }
    }

    /// Lets test time pass until an agent is, or is no longer, seen in a tab.
    fn until_agent(h: &mut Harness, tab: &Entity<TerminalView>, what: &str, name: Option<&str>) {
        for _ in 0..100 {
            h.cx.advance_clock(Duration::from_millis(300));
            h.pump();
            if h.cx.read(|cx| tab.read(cx).agent.name() == name) {
                return println!("ok   {what}");
            }
        }
        h.shot("failure");
        panic!("timed out: {what}");
    }

    /// The minimal layout's tabs: who runs in each, and what is new there.
    fn agent_tabs(h: &mut Harness, home: &Path, paint: &dyn Fn(&mut Harness, &'static str)) {
        let claude = fake_claude(home);
        let tab = h.view();
        h.cx.simulate_input(h.window, &claude.display().to_string());
        h.cx.simulate_keystrokes(h.window, "enter");
        until_agent(
            h,
            &tab,
            "the tab knows its agent without hooks",
            Some("Claude Code"),
        );
        h.until("and is named after its work", |_, cx| {
            tab.read(cx).label() == "Abas do Minimal"
        });

        let open = h.cx.read(|cx| {
            let w = h.workspace.read(cx);
            w.spaces[&w.current].tabs.len()
        });
        let news = [
            ("Claude Code", AgentStatus::Working),
            ("Codex CLI", AgentStatus::Waiting),
            ("Grok CLI", AgentStatus::Done),
            ("Antigravity CLI", AgentStatus::Idle),
        ];
        for (agent, status) in news {
            h.cx.simulate_keystrokes(h.window, "cmd-t");
            h.pump();
            let view = h.view();
            h.cx.update_entity(&view, |view, cx| {
                view.on_hook(&hook(view, agent, status), cx);
            });
        }
        h.cx.simulate_keystrokes(h.window, "cmd-t");
        h.until("a tab for each agent", |w, _| {
            w.spaces[&w.current].tabs.len() == open + 5
        });
        h.shot("minimal-tabs");
        let (over, none) = (point(px(350.), px(63.)), Modifiers::default());
        h.cx.simulate_mouse_move(h.window, over, None, none);
        h.pump();
        h.shot("minimal-tabs-hover");
        let panes = PANE_RENDERS.load(Ordering::Relaxed);
        let frames = FRAMES.load(Ordering::Relaxed);
        for _ in 0..40 {
            h.cx.advance_clock(Duration::from_millis(17));
            h.pump();
        }
        let panes = PANE_RENDERS.load(Ordering::Relaxed) - panes;
        let frames = FRAMES.load(Ordering::Relaxed) - frames;
        assert!(panes >= 10, "the spinner turns: {panes}");
        // The cursor may blink meanwhile.
        assert!(frames <= 2, "a spinner repainted the terminal: {frames}");
        println!("ok   a spinner never repaints the terminal");
        paint(h, "vscode-light");
        h.shot("minimal-tabs-light");
        paint(h, "vscode-dark");
        for ix in (open..open + 5).rev() {
            h.cx.update_window(h.window, |_, window, cx| {
                h.workspace.update(cx, |w, cx| w.close_tab(ix, window, cx));
            })
            .unwrap();
        }
        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| {
                let ix = w.spaces[&w.current].tabs.iter().position(|t| *t == tab);
                w.activate(ix.unwrap(), window, cx);
            });
        })
        .unwrap();
        h.pump();
        h.cx.simulate_keystrokes(h.window, "ctrl-c");
        until_agent(h, &tab, "the mark goes away with the agent", None);
        assert_eq!(h.cx.read(|cx| tab.read(cx).label()), "Terminal 1");
    }

    /// Closes the window with shells running, and opens another one on the saved state.
    fn restart(world: World) {
        let World {
            mut h, home, data, ..
        } = world;
        h.run_line("X=alive; echo first-$X");
        h.wait("the first shell runs", |s| s.contains("first-alive"));
        h.cx.simulate_keystrokes(h.window, "cmd-t");
        h.wait("a second tab opens", |s| s.trim_end().ends_with('$'));
        h.run_line("X=second; echo now-$X");
        h.wait("the second shell runs", |s| s.contains("now-second"));
        h.cx.update_entity(&h.view(), |tab, _| tab.rename("servidor".into()));
        let claude = fake_claude(&home);
        h.run_line(&claude.display().to_string());
        let view = h.view();
        until_agent(&mut h, &view, "an agent runs in it", Some("Claude Code"));
        h.cx.update_entity(&view, |tab, cx| {
            tab.on_hook(&hook(tab, "Claude Code", AgentStatus::Working), cx)
        });
        let second = h.cx.read(|cx| view.read(cx).id.clone());
        drop(view);
        h.cx.simulate_keystrokes(h.window, "cmd-1");
        h.until("the first tab is shown", |w, _| {
            w.spaces[&w.current].active == 0
        });
        h.pump();

        let host = pty_host("restart");
        let listed = |host: &PtyHost| host.running().unwrap();
        assert_eq!(listed(&host).len(), 2);
        let Harness {
            mut cx,
            window,
            workspace,
            out,
        } = h;
        drop(workspace);
        cx.update_window(window, |_, window, _| window.remove_window())
            .unwrap();
        let start = Instant::now();
        while listed(&host).iter().any(|terminal| terminal.attached) {
            assert!(start.elapsed() < Duration::from_secs(10), "never let go");
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(20));
        }
        let endpoints = || {
            let dirs = std::fs::read_dir(data.join("hooks")).unwrap().flatten();
            let dirs = dirs.filter(|d| d.file_name().to_string_lossy().starts_with("endpoints"));
            dirs.flat_map(|d| std::fs::read_dir(d.path()).unwrap().flatten())
                .filter(|file| !file.file_name().to_string_lossy().ends_with(".last"))
                .count()
        };
        assert_eq!(endpoints(), 0);
        // With no window open, the agent of the second tab asks something.
        let script = data.join("hooks/orca-hook.sh");
        let second = listed(&host).into_iter().find(|t| t.tab == second).unwrap();
        let dir = std::fs::read_dir(data.join("hooks")).unwrap().flatten();
        let mut dirs = dir.filter(|d| d.file_name().to_string_lossy().starts_with("endpoints"));
        let endpoint = dirs.next().unwrap().path().join(&second.pty);
        let asked = std::process::Command::new(&script)
            .args(["--agent", "claude", "--event", "PermissionRequest", "{}"])
            .env("ORCA_LITE_HOOK_ENDPOINT", endpoint)
            .env("ORCA_LITE_TAB_ID", &second.tab)
            .status();
        assert!(asked.unwrap().success());
        println!("ok   closing the window leaves both shells running");

        let state = persist::load(&data).unwrap();
        let services = Services::start(&data, &home, host.clone());
        let mut workspace = None;
        let window = cx
            .open_offscreen_window(size(px(1200.), px(720.)), |window, cx| {
                let entity = cx.new(|cx| Workspace::new(services, state, vec![], window, cx));
                workspace = Some(entity.clone());
                entity
            })
            .unwrap();
        let mut h = Harness {
            cx,
            window: window.into(),
            workspace: workspace.unwrap(),
            out,
        };
        h.until("both tabs are back, the first one shown", |w, cx| {
            let space = &w.spaces[&w.current];
            space.tabs.len() == 2 && space.active == 0 && space.tabs[1].read(cx).title == "servidor"
        });
        h.wait("with what was on screen", |s| s.contains("first-alive"));
        h.run_line("echo still-$X");
        h.wait("and the same shell", |s| s.contains("still-alive"));
        h.shot("restarted");

        // The shell still has the address of the app that started it, which is gone.
        let script = data.join("hooks/orca-hook.sh");
        let event = r#"{"hook_event_name":"PermissionRequest","message":"Posso editar?"}"#;
        h.run_line(&format!(
            "echo '{event}' | sh '{}' --agent claude",
            script.display()
        ));
        h.until("its agent reports to the new window", |w, cx| {
            w.active_tab().unwrap().read(cx).agent.status() == AgentStatus::Waiting
        });

        h.cx.simulate_keystrokes(h.window, "cmd-2");
        let view = h.view();
        let status = |h: &Harness| h.cx.read(|cx| view.read(cx).agent.status());
        assert_eq!(status(&h), AgentStatus::Waiting);
        for _ in 0..8 {
            h.cx.advance_clock(Duration::from_millis(300));
            h.pump();
        }
        assert_eq!(status(&h), AgentStatus::Waiting);
        println!("ok   what an agent asked while the app was closed is shown");
        h.cx.simulate_keystrokes(h.window, "ctrl-c");
        until_agent(&mut h, &view, "an agent that dies is forgotten", None);
        assert_eq!(status(&h), AgentStatus::Idle);
        h.run_line("echo and-$X");
        h.wait("the other tab works too", |s| s.contains("and-second"));
        for left in [1, 0] {
            h.cx.simulate_keystrokes(h.window, "cmd-w");
            let what = format!("closing a tab ends its shell, {left} left");
            h.until(&what, |_, _| listed(&host).len() == left);
        }
        let dir = std::env::temp_dir().join(format!("olv-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(dir);
    }

    fn dialogs(world: World) {
        let World {
            mut h,
            home,
            repo_path,
            data,
            ..
        } = world;
        h.until("the branch is known", |w, _| w.is_git());

        // Shortcuts: what they are called differs per keyboard, so the test asks the app.
        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| w.show_shortcuts(window, cx))
        })
        .unwrap();
        h.until("the shortcut list opens", |w, _| {
            matches!(w.modal, Some(Modal::Shortcuts(_)))
        });
        h.shot("shortcuts");
        let dialog = h.cx.read(|cx| match &h.workspace.read(cx).modal {
            Some(Modal::Shortcuts(dialog)) => dialog.clone(),
            _ => unreachable!(),
        });
        let new_tab = shortcuts::find("newTab").unwrap();
        h.cx.update_entity(&dialog, |d, cx| d.record(new_tab, cx));
        h.pump();
        h.cx.simulate_keystrokes(h.window, "cmd-shift-g");
        h.until("recording a taken shortcut asks first", |w, cx| {
            w.git.is_none() && dialog.read(cx).pending.is_some()
        });
        h.shot("shortcut-conflict");
        h.cx.update_entity(&dialog, |d, cx| d.confirm(cx));
        h.cx.simulate_keystrokes(h.window, "escape");
        h.until("escape closes the dialog", |w, _| w.modal.is_none());
        let tabs = |w: &Workspace| w.spaces[&w.current].tabs.len();
        let before = h.cx.read(|cx| tabs(h.workspace.read(cx)));
        h.cx.simulate_keystrokes(h.window, "cmd-shift-g");
        h.until("the new shortcut opens a tab", |w, _| {
            tabs(w) == before + 1 && w.git.is_none()
        });
        h.cx.simulate_keystrokes(h.window, "cmd-t");
        h.pump();
        assert_eq!(h.cx.read(|cx| tabs(h.workspace.read(cx))), before + 1);
        println!("ok   the old one no longer does");

        // Renaming: the second tab starts after the first one's minimum width.
        let tab = point(px(48. + 256. + 110. + 50.), px(35. + 17.));
        for count in [1, 2] {
            h.cx.simulate_event(
                h.window,
                gpui::MouseDownEvent {
                    position: tab,
                    button: MouseButton::Left,
                    click_count: count,
                    ..Default::default()
                },
            );
            h.cx.simulate_event(
                h.window,
                gpui::MouseUpEvent {
                    position: tab,
                    button: MouseButton::Left,
                    click_count: count,
                    ..Default::default()
                },
            );
            h.pump();
        }
        h.until("double click renames a tab", |w, _| w.rename.is_some());
        h.cx.simulate_input(h.window, "servidor");
        h.shot("rename");
        h.cx.simulate_keystrokes(h.window, "enter");
        h.until("enter keeps the new name", |w, cx| {
            let tab = w.active_tab().unwrap().read(cx);
            w.rename.is_none() && tab.title == "servidor"
        });

        // The hooks' own script, as an agent would run it from this tab.
        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| w.show_hooks(window, cx))
        })
        .unwrap();
        h.until("the agent list loads", |w, cx| {
            matches!(&w.modal, Some(Modal::Hooks(d)) if !d.read(cx).integrations.is_empty())
        });
        h.shot("hooks");
        let dialog = h.cx.read(|cx| match &h.workspace.read(cx).modal {
            Some(Modal::Hooks(dialog)) => dialog.clone(),
            _ => unreachable!(),
        });
        h.cx.update_entity(&dialog, |d, cx| {
            let claude = d.integrations.iter().find(|i| i.id == "claude").unwrap();
            let claude = claude.clone();
            d.toggle(&claude, cx);
        });
        h.until("the hooks of Claude Code are installed", |w, cx| {
            let dialog = dialog.read(cx);
            w.toast.is_some() && dialog.integrations.iter().any(|i| i.installed)
        });
        assert!(home.join(".claude/settings.json").exists());
        h.shot("hooks-installed");
        h.cx.simulate_keystrokes(h.window, "escape");
        h.wait("the shell of the new tab is ready", |s| s.contains("$"));
        let script = data.join("hooks/orca-hook.sh");
        let event = r#"{"hook_event_name":"PermissionRequest","message":"Posso editar?"}"#;
        h.run_line(&format!(
            "echo '{event}' | sh '{}' --agent claude",
            script.display()
        ));
        h.until("a hook marks its tab as waiting", |w, cx| {
            w.active_tab().unwrap().read(cx).agent.status() == AgentStatus::Waiting
        });
        h.shot("agent-waiting");

        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| w.show_filter(window, cx))
        })
        .unwrap();
        h.cx.simulate_input(h.window, "demo");
        h.pump();
        h.click(600., 38. + 1. + 34. + 4. + 14.);
        h.until("the filter keeps the chosen project", |w, _| {
            w.filter == ["demo"] && w.visible_projects().len() == 1
        });
        h.shot("filter");
        h.cx.simulate_keystrokes(h.window, "escape");
        h.until("escape closes the filter", |w, _| {
            w.project_filter.is_none()
        });

        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace
                .update(cx, |w, cx| w.show_emoji("demo", window, cx))
        })
        .unwrap();
        h.shot("emoji");
        h.cx.simulate_input(h.window, "🚀");
        h.cx.simulate_keystrokes(h.window, "enter");
        h.until("typing an emoji replaces the old one", |w, _| {
            w.modal.is_none() && w.projects[0].emoji.as_deref() == Some("🚀")
        });

        h.cx.update_entity(&h.workspace, |w, cx| {
            w.comfortable = true;
            w.set_layout(Layout::Minimal, cx);
            cx.notify();
        });
        h.shot("comfortable");
        h.cx.advance_clock(Duration::from_millis(200));
        h.pump();
        let saved = persist::load(&data).unwrap();
        assert_eq!(saved.projects[0].emoji.as_deref(), Some("🚀"));
        assert_eq!(saved.sidebar_density.as_deref(), Some("comfortable"));
        assert_eq!(saved.layout.as_deref(), Some("minimal"));
        assert_eq!(saved.project_filter_ids, ["demo"]);
        assert_eq!(saved.last_workspace_path.as_ref(), Some(&repo_path));
        assert!(saved.keybindings.contains_key("newTab"));
        println!("ok   everything above is in the state file");

        h.cx.update_window(h.window, |_, window, cx| {
            h.workspace.update(cx, |w, cx| {
                for project in w.projects.clone() {
                    w.remove_project(&project.id, window, cx);
                }
            })
        })
        .unwrap();
        h.until("without projects there is nothing to show", |w, _| {
            w.current.is_empty() && w.spaces.is_empty()
        });
        h.shot("welcome");
    }
}
