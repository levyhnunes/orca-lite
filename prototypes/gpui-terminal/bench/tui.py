"""Full-screen 60 fps repaint, like a busy agent TUI. Every cell changes each frame."""
import os, sys, time

seconds = float(sys.argv[1])
cols, rows = os.get_terminal_size()
words = "│ ● Update(src/lib/terminalSessions.ts) + added 12 lines, removed 3 — não é ação ╭──╮ "
out = sys.stdout
out.write("\x1b[?1049h\x1b[?25l")
start = time.perf_counter()
frame = 0
while (now := time.perf_counter()) - start < seconds:
    parts = ["\x1b[?2026h\x1b[H"]
    for row in range(rows):
        shift = (frame + row * 7) % len(words)
        line = ((words[shift:] + words) * 4)[:cols]
        third = cols // 3
        for i in range(3):
            color = 16 + (frame + row * 5 + i * 40) % 216
            bold = "1;" if (row + i) % 3 == 0 else ""
            parts.append(f"\x1b[{bold}38;5;{color}m{line[i * third:(i + 1) * third if i < 2 else cols]}\x1b[0m")
        if row < rows - 1:
            parts.append("\r\n")
    parts.append("\x1b[?2026l")
    out.write("".join(parts))
    out.flush()
    frame += 1
    time.sleep(max(0, start + frame / 60 - time.perf_counter()))
out.write("\x1b[?25h\x1b[?1049l")
out.flush()
with open(os.path.join(os.environ["ORCA_BENCH_DIR"], "tui-frames"), "w") as f:
    f.write(f"{frame} {cols}x{rows}")
