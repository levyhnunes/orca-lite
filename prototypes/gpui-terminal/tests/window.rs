//! Title bar, window shortcuts and menu bar in a real window, driven by native macOS events.
//! The window opens behind the others and never takes the keyboard.

#[cfg(not(target_os = "macos"))]
fn main() {}

#[cfg(target_os = "macos")]
fn main() {
    use gpui::{prelude::*, px, size, App, Bounds, TitlebarOptions, WindowBounds, WindowOptions};
    use objc2::{class, msg_send, rc::Retained, runtime::AnyObject};
    use objc2_app_kit::{NSEvent, NSEventModifierFlags, NSEventType};
    use objc2_foundation::{NSPoint, NSRect, NSString};
    use orca_lite_gpui_proto::{
        commands,
        host::Services,
        store::PersistedState,
        workspace::{TabSpec, Workspace},
    };
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};
    use std::time::Duration;

    // A failed check ends the test instead of leaving the window open.
    let report = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        report(info);
        std::process::exit(1);
    }));
    gpui_platform::application().run(|cx: &mut App| {
        commands::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(900.), px(560.)),
                cx,
            ))),
            focus: false,
            app_owns_titlebar_drag: true,
            titlebar: Some(TitlebarOptions {
                appears_transparent: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let tab = TabSpec {
            cwd: std::env::temp_dir(),
            prefill: None,
        };
        let opened = cx.open_window(options, |window, cx| {
            let home = std::env::temp_dir().join(format!("orca-window-{}", std::process::id()));
            let services = Services::start(&home.join("data"), &home);
            cx.new(|cx| Workspace::new(services, PersistedState::default(), vec![tab], window, cx))
        });
        cx.spawn(async move |cx| {
            let window = opened.await.expect("window");
            let executor = cx.background_executor().clone();
            let pause = |ms| executor.timer(Duration::from_millis(ms));
            pause(700).await;
            let view = window
                .update(cx, |_, window, _| {
                    match HasWindowHandle::window_handle(window).unwrap().as_raw() {
                        RawWindowHandle::AppKit(handle) => handle.ns_view.cast::<AnyObject>(),
                        other => panic!("not AppKit: {other:?}"),
                    }
                })
                .unwrap();
            // SAFETY: main thread, and the view and its window outlive this task.
            let native: &AnyObject = unsafe { msg_send![view.as_ref(), window] };
            let frame = || -> NSRect { unsafe { msg_send![native, frame] } };
            let width = || frame().size.width;
            let number: isize = unsafe { msg_send![native, windowNumber] };
            let click = |count| {
                for kind in [NSEventType::LeftMouseDown, NSEventType::LeftMouseUp] {
                    // Empty title bar, right of the workspace pill.
                    let at = NSPoint::new(frame().size.width * 0.6, frame().size.height - 17.);
                    let event = NSEvent::mouseEventWithType_location_modifierFlags_timestamp_windowNumber_context_eventNumber_clickCount_pressure(
                        kind, at, NSEventModifierFlags::empty(), 0., number, None, 0, count, 1.,
                    )
                    .unwrap();
                    let _: () = unsafe { msg_send![native, sendEvent: &*event] };
                }
            };

            let before = width();
            click(1);
            click(2);
            pause(900).await;
            let zoomed = width();
            assert!(zoomed > before, "double click: {before} -> {zoomed}");
            println!("ok   double-clicking the title bar enlarges the window");
            click(1);
            click(2);
            pause(900).await;
            assert_eq!(width(), before);
            println!("ok   again restores it");
            click(1);
            pause(400).await;
            assert_eq!(width(), before);
            println!("ok   a single click does nothing");

            let app: &AnyObject = unsafe { msg_send![class!(NSApplication), sharedApplication] };
            let mut missing = Vec::new();
            unsafe {
                let menu: &AnyObject = msg_send![app, mainMenu];
                let menus: isize = msg_send![menu, numberOfItems];
                let mut found = Vec::new();
                for m in 0..menus {
                    let top: &AnyObject = msg_send![menu, itemAtIndex: m];
                    let sub: Option<&AnyObject> = msg_send![top, submenu];
                    let Some(sub) = sub else { continue };
                    let items: isize = msg_send![sub, numberOfItems];
                    for i in 0..items {
                        let item: &AnyObject = msg_send![sub, itemAtIndex: i];
                        let title: Retained<NSString> = msg_send![item, title];
                        let key: Retained<NSString> = msg_send![item, keyEquivalent];
                        let flags: NSEventModifierFlags =
                            msg_send![item, keyEquivalentModifierMask];
                        found.push((title.to_string(), key.to_string(), flags));
                    }
                }
                let command = NSEventModifierFlags::Command;
                let shift = NSEventModifierFlags::Shift;
                for (title, key, flags) in [
                    ("Quit Orca Lite", "q", command),
                    ("Hide Orca Lite", "h", command),
                    ("New Terminal Tab", "t", command),
                    ("Close Window", "w", command | shift),
                    ("Copy", "c", command),
                    ("Paste", "v", command),
                    ("Minimize", "m", command),
                    ("Toggle Full Screen", "f", command | NSEventModifierFlags::Control),
                ] {
                    if !found.contains(&(title.into(), key.into(), flags)) {
                        missing.push(title);
                    }
                }
                assert!(missing.is_empty(), "{missing:?} not in {found:?}");
            }
            println!("ok   the menu bar lists the commands with their shortcuts");

            let key = |code, text: &str| {
                let text = NSString::from_str(text);
                let event = NSEvent::keyEventWithType_location_modifierFlags_timestamp_windowNumber_context_characters_charactersIgnoringModifiers_isARepeat_keyCode(
                    NSEventType::KeyDown, NSPoint::new(0., 0.), NSEventModifierFlags::Command, 0., number, None, &text, &text, false, code,
                )
                .unwrap();
                let _: bool = unsafe { msg_send![view.as_ref(), performKeyEquivalent: &*event] };
            };
            key(46, "m");
            pause(900).await;
            let minimized: bool = unsafe { msg_send![native, isMiniaturized] };
            assert!(minimized);
            println!("ok   cmd-m minimizes");
            std::process::exit(0);
        })
        .detach();
    });
}
