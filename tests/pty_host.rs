//! Exercises the PTY host as a real separate process, through the app's own client.
#![cfg(unix)]

use orca_lite::pty_host::client::{HostClient, HostError, HostStream};
use orca_lite::pty_host::protocol::{self as wire, SpawnRequest};
use orca_lite::pty_host::PtyHost;
use orca_lite::session::{GridSize, Launch, Session, SessionEvent};
use portable_pty::PtySize;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

struct TestHost {
    client: HostClient,
    dir: PathBuf,
}

impl TestHost {
    fn new() -> Self {
        static NEXT: AtomicU32 = AtomicU32::new(0);
        let dir = std::env::temp_dir().join(format!(
            "olph-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        ));
        Self {
            client: Self::connect(&dir),
            dir,
        }
    }

    fn connect(dir: &std::path::Path) -> HostClient {
        HostClient::new(dir.to_path_buf(), env!("CARGO_BIN_EXE_orca-lite").into())
    }

    fn spawn(&self, id: &str, script: &str) -> HostStream {
        self.client.spawn(request(id, script)).expect("spawn")
    }
}

impl Drop for TestHost {
    fn drop(&mut self) {
        for session in self.client.list().unwrap_or_default() {
            let _ = self.client.kill(&session.id);
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

fn request(id: &str, script: &str) -> SpawnRequest {
    SpawnRequest {
        id: id.into(),
        tab_id: format!("tab-{id}"),
        workspace_path: "/tmp".into(),
        argv: vec!["/bin/sh".into(), "-c".into(), script.into()],
        env: vec![
            ("PATH".into(), "/usr/bin:/bin".into()),
            ("ONLY_FROM_APP".into(), "yes".into()),
        ],
        cwd: Some("/tmp".into()),
        cols: SIZE.cols,
        rows: SIZE.rows,
        pixel_width: SIZE.pixel_width,
        pixel_height: SIZE.pixel_height,
    }
}

const SIZE: PtySize = PtySize {
    cols: 80,
    rows: 24,
    pixel_width: 640,
    pixel_height: 408,
};

#[derive(Debug, PartialEq)]
enum End {
    Exit(Option<u32>),
    Detached,
    Closed,
}

/// Collects output until it contains `needle`, or the stream ends.
fn read_until(stream: &mut HostStream, needle: &str) -> (String, Option<End>) {
    // Fails on macOS when the host already closed its end; reads cannot block then.
    let _ = stream
        .writer
        .set_read_timeout(Some(Duration::from_secs(10)));
    let (mut text, mut buf) = (String::new(), Vec::new());
    loop {
        match wire::read_frame(&mut stream.reader, &mut buf).expect("read frame in time") {
            Some(wire::DATA) => text.push_str(&String::from_utf8_lossy(&buf)),
            Some(wire::REPLAY) => {
                assert_eq!(wire::decode_size(&buf), Some(SIZE));
                text.push_str(&String::from_utf8_lossy(&buf[wire::SIZE_LEN..]));
            }
            Some(wire::EXIT) => {
                let code = buf.as_slice().try_into().ok().map(u32::from_be_bytes);
                return (text, Some(End::Exit(code)));
            }
            Some(wire::DETACHED) => return (text, Some(End::Detached)),
            Some(other) => panic!("unexpected frame {other}"),
            None => return (text, Some(End::Closed)),
        }
        if !needle.is_empty() && text.contains(needle) {
            return (text, None);
        }
    }
}

fn wait_for(what: &str, mut check: impl FnMut() -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check() {
        assert!(Instant::now() < deadline, "timed out waiting for {what}");
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn is_alive(pid: u32) -> bool {
    std::process::Command::new("/bin/kill")
        .args(["-0", &pid.to_string()])
        .stderr(std::process::Stdio::null())
        .status()
        .is_ok_and(|s| s.success())
}

#[test]
fn terminal_keeps_running_while_detached_and_replays_on_attach() {
    let host = TestHost::new();
    let mut first = host.spawn(
        "a",
        "echo before-$ONLY_FROM_APP; read x; echo while-away-$x; read y; echo after-$y; exit 7",
    );
    read_until(&mut first, "before-yes");
    wire::write_frame(&mut first.writer, wire::WRITE, &[b"1\n"]).unwrap();
    drop(first);

    // A new client, as after an app restart.
    let restarted = TestHost::connect(&host.dir);
    let sessions = restarted.list().unwrap();
    assert_eq!(sessions.len(), 1);
    assert_eq!(sessions[0].tab_id, "tab-a");
    assert!(is_alive(sessions[0].pid.unwrap()));

    let mut second = restarted.attach("a").expect("attach");
    let (text, end) = read_until(&mut second, "while-away-1");
    assert!(text.contains("before-yes"), "history missing: {text:?}");
    assert_eq!(end, None);

    wire::write_frame(&mut second.writer, wire::WRITE, &[b"2\n"]).unwrap();
    let (text, end) = read_until(&mut second, "");
    assert!(text.contains("after-2"), "{text:?}");
    assert_eq!(end, Some(End::Exit(Some(7))));
    wait_for("session removal", || restarted.list().unwrap().is_empty());
}

#[test]
fn exit_while_detached_is_kept_until_someone_attaches() {
    let host = TestHost::new();
    let mut first = host.spawn("a", "echo ready; read x; echo final words; exit 3");
    read_until(&mut first, "ready");
    let pid = host.client.list().unwrap()[0].pid.unwrap();
    wire::write_frame(&mut first.writer, wire::WRITE, &[b"\n"]).unwrap();
    drop(first);
    wait_for("shell exit", || !is_alive(pid));

    let (text, end) = read_until(&mut host.client.attach("a").unwrap(), "");
    assert!(text.contains("final words"), "{text:?}");
    assert_eq!(end, Some(End::Exit(Some(3))));
    wait_for("session removal", || host.client.list().unwrap().is_empty());
    assert!(matches!(
        host.client.attach("a"),
        Err(HostError::Rejected(_))
    ));
}

#[test]
fn newer_client_takes_over_and_the_older_one_is_told() {
    let host = TestHost::new();
    let mut first = host.spawn("a", "echo ready; cat");
    read_until(&mut first, "ready");
    let mut second = host.client.attach("a").unwrap();
    assert_eq!(read_until(&mut first, "").1, Some(End::Detached));

    // The old connection closing must not detach the new one.
    drop(first);
    wire::write_frame(&mut second.writer, wire::WRITE, &[b"still here\n"]).unwrap();
    assert_eq!(read_until(&mut second, "still here").1, None);
}

#[test]
fn kill_ends_the_process_with_or_without_a_connection() {
    let host = TestHost::new();
    let mut attached = host.spawn("a", "echo ready; exec sleep 600");
    let mut detached = host.spawn("b", "echo ready; exec sleep 600");
    read_until(&mut attached, "ready");
    read_until(&mut detached, "ready");
    let pids: Vec<u32> = host
        .client
        .list()
        .unwrap()
        .iter()
        .map(|s| s.pid.unwrap())
        .collect();
    assert_eq!(pids.len(), 2);

    drop(detached);
    wire::write_frame(&mut attached.writer, wire::KILL, &[]).unwrap();
    host.client.kill("b").unwrap();
    wait_for("processes to end", || {
        pids.iter().all(|pid| !is_alive(*pid))
    });
    assert!(host.client.list().unwrap().is_empty());
}

#[test]
fn partial_replay_restores_modes_and_asks_for_a_repaint() {
    let host = TestHost::new();
    let script = "trap 'echo redrawn' WINCH; printf '\\033[?2004h'; \
        head -c 1200000 /dev/zero | tr '\\0' 'x'; echo; echo ready; \
        while :; do sleep 0.02; done";
    let mut first = host.spawn("a", script);
    read_until(&mut first, "ready");
    drop(first);

    let mut second = host.client.attach("a").unwrap();
    let (text, _) = read_until(&mut second, "ready");
    assert!(
        text.starts_with("\x1b[?2004h"),
        "modes lost: {:?}",
        &text[..20]
    );
    assert!(text.len() <= 1024 * 1024 + 64);
    wire::write_frame(
        &mut second.writer,
        wire::RESIZE,
        &[&wire::encode_size(SIZE)],
    )
    .unwrap();
    assert_eq!(read_until(&mut second, "redrawn").1, None);
}

#[test]
fn concurrent_first_launches_share_one_host() {
    let host = TestHost::new();
    std::thread::scope(|scope| {
        for i in 0..4 {
            let dir = host.dir.clone();
            scope.spawn(move || {
                let mut stream = TestHost::connect(&dir)
                    .spawn(request(&format!("s{i}"), "echo ready; cat"))
                    .expect("spawn");
                read_until(&mut stream, "ready");
            });
        }
    });
    assert_eq!(host.client.list().unwrap().len(), 4);
}

#[test]
fn a_terminal_in_use_is_listed_as_attached() {
    let host = TestHost::new();
    let mut stream = host.spawn("a", "echo ready; cat");
    read_until(&mut stream, "ready");
    assert!(host.client.list().unwrap()[0].attached);
    drop(stream);
    wait_for("the detach", || !host.client.list().unwrap()[0].attached);
}

#[test]
fn a_message_reaches_an_agent_but_never_the_shell() {
    let host = TestHost::new();
    let refused = |result| match result {
        Err(HostError::Rejected(error)) => error,
        other => panic!("not refused: {other:?}"),
    };
    // Monitor mode gives `cat` its own process group in the foreground, as a login shell does.
    let mut stream = host.spawn(
        "a",
        "echo ready; read x; set -m; echo agent; cat; echo back; read y",
    );
    read_until(&mut stream, "ready");
    let error = refused(host.client.write_to_agent("a", b"rm -rf\n"));
    assert!(error.contains("the shell"), "{error}");

    wire::write_frame(&mut stream.writer, wire::WRITE, &[b"\n"]).unwrap();
    read_until(&mut stream, "agent");
    wait_for("the message to be accepted", || {
        host.client.write_to_agent("a", b"hello agent\n").is_ok()
    });
    assert_eq!(read_until(&mut stream, "hello agent").1, None);
    let error = refused(host.client.write_to_agent("gone", b"x"));
    assert!(error.contains("closed"), "{error}");
}

const GRID: GridSize = GridSize {
    cols: 90,
    rows: 20,
    cell_width: 8,
    cell_height: 17,
};

fn launch(pty: &str) -> Launch {
    Launch {
        pty: pty.into(),
        tab: "tab".into(),
        cwd: std::env::temp_dir(),
        env: vec![("PS1", "$ ".into())],
    }
}

/// What the app does with a tab: starts it, quits, comes back, and closes it.
#[test]
fn a_session_survives_being_dropped_and_ends_when_closed() {
    let test = TestHost::new();
    let host = PtyHost::with_client(TestHost::connect(&test.dir));
    let (session, _events) = Session::spawn(launch("pty"), GRID, &host).unwrap();
    // Asks for the cursor position and rings: neither may happen again on replay.
    session.write("printf 'kept-%s \\033[6n\\a\\033]0;the title\\007' text; sleep 600\r");
    wait_for("the output", || session.screen_text().contains("kept-text"));
    drop(session);
    wait_for("the detach", || {
        host.running()
            .unwrap()
            .iter()
            .any(|terminal| !terminal.attached)
    });

    let (session, mut events) = Session::attach("pty".into(), &host).unwrap();
    wait_for("the history", || {
        session.screen_text().contains("kept-text")
    });
    assert_eq!((session.size().cols, session.size().rows), (90, 20));
    session.resize(GridSize { cols: 70, ..GRID });
    std::thread::sleep(Duration::from_millis(300));
    let (mut titles, mut bells) = (Vec::new(), 0);
    while let Ok(event) = events.try_recv() {
        match event {
            SessionEvent::Title(title) => titles.push(title),
            SessionEvent::Bell => bells += 1,
            _ => {}
        }
    }
    assert_eq!(
        (titles.last().map(String::as_str), bells),
        (Some("the title"), 0)
    );
    // The terminal echoes what it is sent, so a repeated answer would show.
    let answers = |text: &str| text.matches("^[[").count();
    let before = answers(&session.screen_text());
    assert!(before <= 1, "{}", session.screen_text());

    let pid = test.client.list().unwrap()[0].pid.unwrap();
    session.close();
    drop(session);
    wait_for("the shell to end", || !is_alive(pid));
    assert!(host.running().unwrap().is_empty());
}

/// The program the system names is `claude`, in the host as in the app.
#[cfg(target_os = "macos")]
#[test]
fn the_agent_in_the_foreground_is_known_without_hooks() {
    use orca_lite::foreground::Foreground;
    use std::os::unix::fs::PermissionsExt;
    let test = TestHost::new();
    let bin = std::env::temp_dir().join(format!("olph-bin-{}", std::process::id()));
    std::fs::create_dir_all(&bin).unwrap();
    let claude = bin.join("claude");
    std::fs::write(&claude, "#!/bin/sh\necho up-$((40 + 2))\nsleep 600\n").unwrap();
    std::fs::set_permissions(&claude, std::fs::Permissions::from_mode(0o755)).unwrap();

    let hosted = PtyHost::with_client(TestHost::connect(&test.dir));
    for (pty, host) in [("hosted", hosted), ("local", PtyHost::default())] {
        let (session, _events) = Session::spawn(launch(pty), GRID, &host).unwrap();
        let port = session.agent_port();
        session.write("echo in-$((40 + 2))\r");
        wait_for("the shell", || session.screen_text().contains("in-42"));
        wait_for("the prompt", || {
            port.foreground() == Some(Foreground::Shell)
        });
        session.write(format!("{}\r", claude.display()));
        wait_for("the agent", || session.screen_text().contains("up-42"));
        assert_eq!(port.foreground(), Some(Foreground::Agent("Claude Code")));
        session.write("\u{3}");
        wait_for("its end", || port.foreground() == Some(Foreground::Shell));
        session.write("sleep 600\r");
        wait_for("another program", || {
            port.foreground() == Some(Foreground::Other)
        });
        session.close();
    }
    let _ = std::fs::remove_dir_all(bin);
}

#[test]
fn a_tab_closed_while_it_opens_leaves_nothing_running() {
    let test = TestHost::new();
    let host = PtyHost::with_client(TestHost::connect(&test.dir));
    let (session, _events) = Session::spawn(launch("pty"), GRID, &host).unwrap();
    session.close();
    drop(session);
    std::thread::sleep(Duration::from_millis(500));
    wait_for("the terminal to end", || host.running().unwrap().is_empty());
}

#[test]
fn without_a_host_the_terminal_runs_inside_the_app() {
    let dir = std::env::temp_dir().join(format!("olph-broken-{}", std::process::id()));
    // Ends at once with an error, as a blocked executable would.
    let host = PtyHost::with_client(HostClient::new(dir.clone(), "/usr/bin/false".into()));
    let started = Instant::now();
    let (session, _events) = Session::spawn(launch("pty"), GRID, &host).unwrap();
    session.write("echo in-$((40 + 2))-app\r");
    wait_for("the shell", || session.screen_text().contains("in-42-app"));
    assert!(
        started.elapsed() < Duration::from_secs(5),
        "waited for a dead host"
    );
    let _ = std::fs::remove_dir_all(dir);
}

/// `cargo test --release --test pty_host -- --ignored --nocapture`
#[test]
#[ignore = "benchmark"]
fn latency_and_throughput_against_a_direct_pty() {
    use portable_pty::{native_pty_system, CommandBuilder};
    use std::io::{Read, Write};

    const ROUND_TRIPS: usize = 3000;
    const BULK: usize = 200_000_000;
    let echo = "stty raw -echo; printf R; exec cat";
    let bulk = format!("stty raw; exec head -c {BULK} /dev/zero");
    let report = |name: &str, mut us: Vec<f64>, bulk_secs: f64| {
        us.sort_by(f64::total_cmp);
        println!(
            "{name}: echo p50 {:.1}us p95 {:.1}us p99 {:.1}us, bulk {:.0} MB/s",
            us[us.len() / 2],
            us[us.len() * 95 / 100],
            us[us.len() * 99 / 100],
            BULK as f64 / 1e6 / bulk_secs
        );
    };

    let direct = |script: &str| {
        let size = PtySize {
            rows: 24,
            cols: 80,
            pixel_width: 0,
            pixel_height: 0,
        };
        let pair = native_pty_system().openpty(size).unwrap();
        let mut cmd = CommandBuilder::new("/bin/sh");
        cmd.args(["-c", script]);
        let child = pair.slave.spawn_command(cmd).unwrap();
        let reader = pair.master.try_clone_reader().unwrap();
        let writer = pair.master.take_writer().unwrap();
        (pair.master, child, reader, writer)
    };

    for _ in 0..2 {
        let mut chunk = vec![0u8; 65_536];
        let (_master, mut child, mut reader, mut writer) = direct(echo);
        assert!(reader.read(&mut chunk).unwrap() > 0);
        let mut us = Vec::new();
        for _ in 0..ROUND_TRIPS {
            let t = Instant::now();
            writer.write_all(b"a").unwrap();
            assert_eq!(reader.read(&mut chunk).unwrap(), 1);
            us.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let _ = child.kill();
        let (_master, _child, mut reader, _writer) = direct(&bulk);
        let (t, mut total) = (Instant::now(), 0);
        while total < BULK {
            total += reader.read(&mut chunk).unwrap();
        }
        report("direct", us, t.elapsed().as_secs_f64());

        let host = TestHost::new();
        let mut stream = host.spawn("echo", echo);
        let mut buf = Vec::new();
        wire::read_frame(&mut stream.reader, &mut buf).unwrap();
        let mut us = Vec::new();
        for _ in 0..ROUND_TRIPS {
            let t = Instant::now();
            wire::write_frame(&mut stream.writer, wire::WRITE, &[b"a"]).unwrap();
            assert_eq!(
                wire::read_frame(&mut stream.reader, &mut buf).unwrap(),
                Some(wire::DATA)
            );
            us.push(t.elapsed().as_secs_f64() * 1e6);
        }
        let mut stream = host.spawn("bulk", &bulk);
        let (t, mut total) = (Instant::now(), 0);
        while total < BULK {
            assert_eq!(
                wire::read_frame(&mut stream.reader, &mut buf).unwrap(),
                Some(wire::DATA)
            );
            total += buf.len();
        }
        report("hosted", us, t.elapsed().as_secs_f64());
    }
}
