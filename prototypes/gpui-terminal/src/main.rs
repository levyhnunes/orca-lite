// Without this, Windows opens a console next to the window.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use gpui::{
    point, prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowKind,
    WindowOptions,
};
use orca_lite_gpui_proto::{
    commands,
    host::Services,
    persist,
    workspace::{bench_tabs, run_bench, TabSpec, Workspace},
};
use std::path::PathBuf;

fn main() {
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
            // A fork: the conversation still open in the other app is left alone.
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
    let services = Services::start(&data, &home);

    gpui_platform::application().run(move |cx: &mut App| {
        commands::init(cx);
        cx.set_app_identity("dev.arcadesunlabs.orca-lite.gpui", "Orca Lite");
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
                title: Some("Orca Lite · GPUI".into()),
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
