# MD Reader

A fast, native Markdown reader with **natively rendered Mermaid charts**, built in Rust with [`GPUI`](https://crates.io/crates/gpui) 0.2. No WebView, no JavaScript.

## Features

- 🦀 **Native GPU rendering** — no browser engine or `mermaid.min.js`
- ⚡ **Virtualized document** — only visible blocks are rebuilt each frame
- 📊 **Native charts** — flowchart, state, sequence, pie, XY (bar/line)
- 🔍 **Chart zoom & pan** — buttons, `Ctrl`+scroll, drag, full-window viewer
- ✨ **Animations** — smooth scroll and TOC jumps, sliding sidebar and TOC highlight, fade-in on open, zoom transitions
- 🌙 **Dark theme** — sidebar TOC that follows your reading position, scroll progress bar
- 📂 **Open dialog** — `Ctrl/Cmd+O`
- 🔌 **Install/uninstall** — file associations and shortcuts

## Prerequisites

**Windows:** WebView2 Runtime (pre-installed on Win10/11).

**Linux:**
```bash
sudo apt install pkg-config libssl-dev libgtk-3-dev libxkbcommon-x11-dev libwayland-dev libfontconfig-dev libvulkan-dev
```

**macOS:** Xcode Command Line Tools.

## Build from source

```bash
git clone <repo-url>
cd md-reader
cargo build --release
```

Binary: `target/release/md-reader` (or `md-reader.exe` on Windows).

### Source layout

```
src/
├── icon/favicon.ico   ← App icon (Windows)
├── main.rs            # Window, layout, animation, block renderers
├── markdown.rs        # Markdown → block tree
├── chart.rs           # Mermaid parser + layout (no GPUI, unit-tested)
├── mermaid.rs         # Chart painting, zoom and pan
└── install.rs         # Install/uninstall
```

Run tests with `cargo test`.

## Usage

```bash
# Open file dialog
md-reader

# Open specific file
md-reader document.md

# Install (register file associations + Start Menu)
md-reader install

# Uninstall (remove all registrations)
md-reader uninstall
```

## Supported Mermaid syntax

| Type | Supported |
|------|-----------|
| `flowchart` / `graph` | TD, TB, BT, LR, RL; common node shapes; solid, dotted and thick links; link labels; cycles |
| `stateDiagram(-v2)` | transitions, labels, `[*]`, state aliases, `direction` |
| `sequenceDiagram` | participants/actors, messages, self-calls, notes |
| `pie` | title, values, percentages |
| `xychart-beta` | title, categories, y range, multiple `bar` and `line` series |

Not supported: `subgraph` grouping (nodes are shown flat), `A & B` links, `style`/`classDef`, and `loop`/`alt` frames (their messages are still shown). Other diagram types (gantt, class, ER, etc.) are shown as source code.

## Install details

### Windows

- Copies binary to `%LOCALAPPDATA%\MDReader\`
- Registers `.md` / `.markdown` file associations (HKCU)
- Adds Control Panel uninstall entry (HKCU\...\Uninstall\MDReader)
- Creates Start Menu shortcut
- Embeds `src/icon/favicon.ico` into `.exe` via `build.rs` + `app.rc`

### Linux

- Writes `~/.local/share/applications/md-reader.desktop`
- Updates `~/.config/mimeapps.list` for `text/markdown`
- Calls `xdg-mime default` if available

### macOS

- Creates `~/Applications/MD Reader.app` bundle with `Info.plist`
- Registers for `net.daringfireball.markdown` via LaunchServices

## Controls

| Input | Action |
|-----|--------|
| `[` | Toggle sidebar |
| `f` | Toggle fullscreen |
| `Ctrl/Cmd+O` | Open file |
| `↑` `↓` `PgUp` `PgDn` `Space` `Home` `End` | Smooth scroll |
| `Ctrl`+scroll on a chart | Zoom chart |
| Drag on a chart | Pan |
| **Perbesar** button | Full-window chart viewer |
| Scroll / `+` `-` `0` in viewer | Zoom in / out / reset |
| `Esc` | Close viewer, then exit fullscreen |

## CI/CD

GitHub Actions automatically:

| Trigger | Action |
|---------|--------|
| PR / push to `main` | Lint (fmt + clippy) + `cargo check` on Win/Linux/macOS |
| Push tag `v*.*.*` | Full release build → GitHub Release with 3 binaries |

To release:

```bash
git tag v0.0.64
git push origin v0.0.64
```

Artifacts:
- `md-reader-windows-x86_64.zip`
- `md-reader-linux-x86_64.tar.gz`
- `md-reader-macos-universal.tar.gz`

## Performance notes

- Charts are parsed and laid out once per file; each is painted on a single canvas.
- Animation frames are requested only while something is moving.
- On Windows, GPUI 0.2.2 runs its own VSync thread that wakes the window every refresh, even when idle. Application code cannot turn it off, so idle CPU will not reach zero.
- When comparing memory with a WebView build, add up the `msedgewebview2.exe` child processes, not just the host process.
- After a width change (resize or sidebar toggle) all block heights are measured again, which can take noticeable time on very large files.

## License

MIT
