#!/usr/bin/env python3
"""Opens the prototype with the same tabs as the running Orca Lite.

Reads the process list only. Live processes and scrollback cannot move between apps:
each tab gets a new shell in the same folder, and tabs running Claude Code get a
resume command typed at the prompt, waiting for Enter. `--print` only lists the tabs.
"""
import os, pathlib, subprocess, sys

run = lambda *a: subprocess.run(a, capture_output=True, text=True).stdout
rows = [line.split(None, 2) for line in run("ps", "-axo", "pid=,ppid=,comm=").splitlines()]
apps = {pid for pid, _, comm in rows if comm.endswith("/Contents/MacOS/orca-lite")}
shells = sorted((pid for pid, ppid, _ in rows if ppid in apps), key=int)
args = []
for shell in shells:
    cwd = next((l[1:] for l in run("lsof", "-a", "-p", shell, "-d", "cwd", "-Fn").splitlines() if l[0] == "n"), None)
    if not cwd:
        continue
    claude = any(ppid == shell and os.path.basename(comm) == "claude" for _, ppid, comm in rows)
    args += ["--claude", cwd] if claude else [cwd]
    print(("claude  " if claude else "shell   ") + cwd)
if not args:
    sys.exit("Nenhum Orca Lite aberto com abas.")
if "--print" in sys.argv:
    sys.exit()
# Newest build. CARGO_TARGET_DIR=target/<name> builds without touching one already in use.
target = pathlib.Path(__file__).resolve().parent / "target"
name = "orca-lite-gpui-proto"
builds = [*target.glob(f"release/{name}"), *target.glob(f"*/release/{name}")]
binary = max(builds, key=lambda b: b.stat().st_mtime)
# Clean environment: each login shell rebuilds its own, as when launched from Finder.
env = {k: os.environ[k] for k in ("HOME", "USER", "LOGNAME", "SHELL", "LANG", "TMPDIR") if k in os.environ}
env["PATH"] = "/usr/bin:/bin:/usr/sbin:/sbin"
app = subprocess.Popen([binary, *args], env=env, start_new_session=True, stdin=subprocess.DEVNULL,
                       stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
print(f"aberto (pid {app.pid})")
