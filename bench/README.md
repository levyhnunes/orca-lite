# Performance runs (macOS)

`run.py` opens the app with a throwaway home folder, five tabs and 10k lines of scrollback each, then scrolls at 60 Hz, repaints a full-screen TUI at 60 fps, and prints a 106 MB file. It takes about a minute and prints CPU, memory and frames as JSON.

```bash
cargo build --release
python3 bench/run.py orca-lite target/release/orca-lite /tmp/bench
```

Keep the window uncovered: macOS stops drawing covered windows, and the run is discarded (`"valid": false`). Compare medians of at least three runs.

## Results (2026-12-18, Apple M5, 16 GB, 60 Hz display)

Median of 3 runs of each app, alternated. "Tauri" is the app up to version 0.2; its memory includes the WebKit processes.

| | Tauri | GPUI | Change |
|---|---|---|---|
| Memory, 5 tabs | 560 MB | 225 MB | -60% |
| Memory after the run | 1033 MB | 253 MB | -75% |
| Peak memory | 1243 MB | 293 MB | -76% |
| Scroll at 60 Hz (CPU cycles) | 1.13 G/s | 0.24 G/s | -79% |
| TUI repainting at 60 fps (cycles) | 1.09 G/s | 0.64 G/s | -41% |
| `cat` of 106 MB (total cycles) | 6.4 G | 2.7 G | -58% |

The grids were not equal: 128x34 on GPUI and 130x39 on Tauri, which draws about 17% more cells. The TUI figures vary between runs (0.47 to 0.66 on GPUI, 1.00 to 1.18 on Tauri).
