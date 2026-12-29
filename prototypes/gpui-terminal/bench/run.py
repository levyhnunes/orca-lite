"""Runs one app through the same ~1 min script and reports CPU seconds and footprint.

usage: run.py <label> <binary> <work dir>

Cycles are the fair CPU metric: CPU time also depends on which core ran at what clock.
Counts the app process plus every WebKit helper that appears after launch, using the
kernel's own per-process counters (the numbers Activity Monitor shows).
"""
import ctypes, json, os, pathlib, shutil, signal, subprocess, sys, time

label, binary, work = sys.argv[1], sys.argv[2], pathlib.Path(sys.argv[3]).resolve()
here = pathlib.Path(__file__).resolve().parent

libproc = ctypes.CDLL("/usr/lib/libproc.dylib")
libsystem = ctypes.CDLL("/usr/lib/libSystem.dylib")
timebase = (ctypes.c_uint32 * 2)()
libsystem.mach_timebase_info(timebase)
TICK = timebase[0] / timebase[1] / 1e9


def usage(pid):
    """(cpu seconds, phys_footprint bytes, lifetime max footprint bytes, cpu cycles)"""
    buf = (ctypes.c_uint64 * 64)()
    if libproc.proc_pid_rusage(pid, 4, ctypes.byref(buf)) != 0:
        return None
    v = buf[2:]  # skip the 16-byte uuid
    return ((v[0] + v[1]) * TICK, v[7], v[28], v[30])


def webkit_pids():
    out = subprocess.run(["pgrep", "-f", "com.apple.WebKit"], capture_output=True, text=True).stdout
    return {int(p) for p in out.split()}


def window_server():
    out = subprocess.run(["ps", "-axo", "time=,comm="], capture_output=True, text=True).stdout
    for line in out.splitlines():
        t, comm = line.split(None, 1)
        if comm.endswith("WindowServer"):
            m, s = t.rsplit(":", 1)
            return sum(int(x) * 60 ** (i + 1) for i, x in enumerate(reversed(m.split(":")))) + float(s)
    return 0.0


home = work / f"home-{label}"
shutil.rmtree(home, ignore_errors=True)
home.mkdir(parents=True)
project = home / "project"
project.mkdir()

fill = work / "fill.ansi"
if not fill.exists():
    with open(fill, "w") as f:
        for i in range(12_000):
            f.write(f"\x1b[38;5;{16 + i % 216}m{i:06d}\x1b[0m \x1b[1mbuild\x1b[0m src/components/Sidebar.tsx:{i} "
                    f"\x1b[32m+{i % 90}\x1b[0m \x1b[31m-{i % 40}\x1b[0m compilação concluída ✓ {'=' * (i % 50)}\n")
big = work / "big.ansi"
if not big.exists():
    data = fill.read_bytes()
    with open(big, "wb") as f:
        for _ in range(60):
            f.write(data)

(home / ".zshrc").write_text(f'''
PS1='%~ $ '
cat {fill}
for n in 1 2 3 4 5; do mkdir "$ORCA_BENCH_DIR/tab.$n" 2>/dev/null && break; done
if [[ $n == 5 ]]; then
  while [[ ! -e $ORCA_BENCH_DIR/go-tui ]]; do sleep 0.2; done
  /usr/bin/python3 {here}/tui.py 10
  while [[ ! -e $ORCA_BENCH_DIR/go-cat ]]; do sleep 0.2; done
  cat {big}
  touch $ORCA_BENCH_DIR/cat-done
fi
''')
state = home / "Library/Application Support/dev.arcadesunlabs.orca-lite/state.json"
state.parent.mkdir(parents=True)
state.write_text(json.dumps({"projects": [{"id": "bench", "name": "bench", "path": str(project)}],
                             "lastWorkspacePath": str(project)}))

# Both apps get the same throwaway home, so the user's real data is never touched.
env = {k: v for k, v in os.environ.items() if not k.startswith(("CLAUDE", "ORCA"))}
env |= {"HOME": str(home), "CFFIXED_USER_HOME": str(home), "ZDOTDIR": str(home), "SHELL": "/bin/zsh",
        "ORCA_BENCH_DIR": str(home), "ORCA_BENCH_TABS": "5"}

before = webkit_pids()
start = time.monotonic()
app = subprocess.Popen([binary, str(project)], env=env, cwd=project,
                       stdout=open(home / "app.log", "w"), stderr=subprocess.STDOUT)


def until(t):
    time.sleep(max(0, start + t - time.monotonic()))


def sample():
    pids = [app.pid, *sorted(webkit_pids() - before)]
    stats = {p: u for p in pids if (u := usage(p))}
    return {"cpu": sum(u[0] for u in stats.values()), "mem": sum(u[1] for u in stats.values()),
            "peak": sum(u[2] for u in stats.values()), "cycles": sum(u[3] for u in stats.values()), "procs": len(stats), "ws": window_server(),
            "t": time.monotonic(), "frames": frames()}


def frames():
    lines = [l for l in (home / "app.log").read_text().splitlines() if l.startswith("frames")]
    return int(lines[-1].split()[1]) if lines else 0


def phase(name, a, b):
    secs = b["t"] - a["t"]
    result[name] = {"cpu_pct": round(100 * (b["cpu"] - a["cpu"]) / secs, 1), "cpu_s": round(b["cpu"] - a["cpu"], 2),
                    "gcycles_per_s": round((b["cycles"] - a["cycles"]) / secs / 1e9, 3),
                    "secs": round(secs, 1), "fps": round((b["frames"] - a["frames"]) / secs, 1), "windowserver_pct": round(100 * (b["ws"] - a["ws"]) / secs, 1)}


result = {"label": label}
try:
    until(8); boot = sample()
    tabs = len(list(home.glob("tab.*")))
    until(9); idle0 = sample()
    until(19); idle1 = sample()
    result |= {"tabs": tabs, "processes": idle1["procs"], "mem_5tabs_mb": round(idle1["mem"] / 2**20, 1),
               "cpu_startup_and_fill_s": round(boot["cpu"], 2)}
    phase("idle", idle0, idle1)
    until(20.5); s0 = sample(); until(29.5); s1 = sample()
    phase("scroll_60hz", s0, s1)
    if result["scroll_60hz"]["fps"] < 30:
        sys.exit(f"{label}: window covered, run discarded")
    until(32); (home / "go-tui").touch(); until(33); t0 = sample(); until(41); t1 = sample()
    phase("tui_60fps", t0, t1)
    until(44); c0 = sample(); (home / "go-cat").touch()
    last, quiet = c0["cpu"], 0
    while quiet < 4 and time.monotonic() - c0["t"] < 60:  # settled = 1 s at idle-level CPU
        time.sleep(0.25)
        now = sample()
        quiet = quiet + 1 if now["cpu"] - last < 0.03 and (home / "cat-done").exists() else 0
        last = now["cpu"]
    phase("cat_big", c0, now)
    result["cat_big"]["mb"] = round(big.stat().st_size / 1e6, 1)
    result["mem_after_mb"] = round(now["mem"] / 2**20, 1)
    result["mem_peak_mb"] = round(now["peak"] / 2**20, 1)
    result["tui_frames"] = (home / "tui-frames").read_text() if (home / "tui-frames").exists() else None
    drew = result["tui_60fps"]["fps"] > 30 and result["scroll_60hz"]["fps"] > 30
    result["valid"] = drew and tabs == 5  # covered windows do not draw: discard the run
    # Last: inspecting the processes can disturb them.
    for pid in [app.pid, *(webkit_pids() - before)]:
        with open(home / f"footprint-{pid}.txt", "w") as f:
            subprocess.run(["footprint", str(pid)], stdout=f, stderr=f, check=False)
    result["alive"] = app.poll() is None
finally:
    app.send_signal(signal.SIGTERM)
    try:
        app.wait(5)
    except subprocess.TimeoutExpired:
        app.kill()
print(json.dumps(result, ensure_ascii=False))
