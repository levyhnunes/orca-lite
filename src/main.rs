// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    point, prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowKind,
    WindowOptions,
};
use orca_lite::{
    commands,
    host::Services,
    persist,
    pty_host::PtyHost,
    workspace::{bench_tabs, run_bench, TabSpec, Workspace},
};
use std::path::PathBuf;

fn main() {
    #[cfg(unix)]
    {
        use orca_lite::pty_host::{server, HOST_FLAG};
        let mut args = std::env::args_os().skip(1);
        if args.next().is_some_and(|arg| arg == HOST_FLAG) {
            let Some(dir) = args.next() else {
                eprintln!("{HOST_FLAG} needs a folder");
                std::process::exit(2);
            };
            std::process::exit(server::run(dir.as_ref()));
        }
    }
    // usage: [[--claude] <folder>]...
    let mut tabs = Vec::new();
    let mut claude = false;
    for arg in std::env::args_os().skip(1) {
        if arg == "--claude" {
            claude = true;
            continue;
        }
        tabs.push(TabSpec {
            cwd: PathBuf::from(arg),
            // A fork: a conversation still open elsewhere is left alone.
            prefill: std::mem::take(&mut claude)
                .then(|| "claude --continue --fork-session".to_string()),
        });
    }
    let bench = bench_tabs();
    let (data, home) = (persist::data_dir(), persist::home_dir());
    let state = persist::load(&data).unwrap_or_else(|error| {
        eprintln!("{error}");
        Default::default()
    });
    // A measured run must not leave shells behind.
    let pty_host = match bench {
        Some(_) => PtyHost::default(),
        None => PtyHost::detached(&data),
    };
    let services = Services::start(&data, &home, pty_host);

    gpui_platform::application().run(move |cx: &mut App| {
        commands::init(cx);
        cx.set_app_identity("dev.arcadesunlabs.orca-lite", "Orca Lite");
        let options = WindowOptions {
            window_min_size: Some(size(px(820.), px(520.))),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1320.), px(840.)),
                cx,
            ))),
            // On top while measuring (macOS stops drawing covered windows) without taking focus.
            kind: if bench.is_some() {
                WindowKind::PopUp
            } else {
                WindowKind::Normal
            },
            focus: bench.is_none(),
            inactive_frame_interval: if bench.is_some() {
                None
            } else {
                WindowOptions::default().inactive_frame_interval
            },
            // Otherwise AppKit keeps the title bar's clicks: no double click to zoom.
            app_owns_titlebar_drag: true,
            titlebar: Some(TitlebarOptions {
                title: Some("Orca Lite".into()),
                appears_transparent: true,
                traffic_light_position: Some(point(px(12.), px(11.))),
            }),
            ..Default::default()
        };
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let opened = cx.open_window(options, move |window, cx| {
            let workspace = cx.new(|cx| Workspace::new(services, state, tabs, window, cx));
            if let Some(tabs) = bench {
                run_bench(tabs, workspace.clone(), window, cx);
            }
            workspace
        });
        cx.spawn(async move |cx| {
            if let Err(error) = opened.await {
                eprintln!("Failed to open window: {error:#}");
                cx.update(|cx| cx.quit());
            }
        })
        .detach();
        if bench.is_none() {
            cx.activate(true);
        }
    });
}
