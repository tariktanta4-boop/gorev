<p align="center">
  <img src="assets/gorev.svg" width="76" height="76" alt="Gorev icon" />
</p>

<h1 align="center">Görev</h1>

<p align="center">
  Ultra-lightweight Linux task manager &amp; system monitor written in pure Rust.<br />
  No Electron. No GTK4. No OpenGL. Just direct Wayland/X11 rendering and <code>/proc</code>.
</p>

<p align="center">
  <img alt="Language" src="https://img.shields.io/badge/rust-2024%20edition-orange?logo=rust" />
  <img alt="Platform" src="https://img.shields.io/badge/platform-Linux%20(Wayland%20%2F%20X11)-blue?logo=linux" />
  <img alt="License" src="https://img.shields.io/badge/license-MIT-green" />
  <img alt="RAM" src="https://img.shields.io/badge/RAM-~12.7%20MB%20RSS-blueviolet" />
  <img alt="Binary" src="https://img.shields.io/badge/binary-2.9%20MB-informational" />
</p>

---

## Why Görev?

Modern Linux task managers often pull in GTK4, WebKit, or OpenGL contexts and idle at 100–250 MB of RAM with helper daemons. **Görev** takes the opposite approach: a single-threaded, zero-daemon native Rust binary that starts instantly and stays completely out of the way during gaming or heavy workloads.

### Measured Footprint (Arch / CachyOS, KDE Plasma 6 Wayland)

| Metric | Görev (`v0.2.0`) |
| --- | --- |
| Resident Memory (`VmRSS`) | **12.7 MB** (`12,724 kB`) |
| Virtual Memory (`VmSize`) | **19.9 MB** (`19,904 kB`) |
| Idle CPU (steady state) | **< 1%** of one core |
| Threads / Processes | **1 thread**, single process |
| Stripped Release Binary | **2.9 MB** |

*Measured directly via `/proc/<pid>/status` and `ps` on Linux 7.4 (Ryzen 7 7800X3D, RX 6700 XT, 2560×1440 Wayland).*

---

## Features

- **Smart Application Grouping (`Uygulamalar`):**
  - Uses systemd cgroup v2 scopes (`/app.slice/app-*`) to group multi-process desktop apps (e.g. Chrome, Steam, editors) into single clean rows with combined CPU & RAM.
  - Automatically hides kernel threads, desktop shell plumbing, and background daemons by default.
- **One-Click Force Stop (`Durdur` / `Delete`):**
  - Prominent top-bar **Durdur** button or `Delete` key immediately terminates (`SIGKILL`) all processes belonging to the selected application group.
- **Full Process Explorer (`Tüm Süreçler`):**
  - Raw view of every process with sortable columns (`Süreç`, `PID`, `CPU %`, `RAM`, `Durum`).
- **Live Performance Graphs (`Performans`):**
  - 60-second anti-aliased sparklines for **CPU** (model, frequency, `k10temp`/`coretemp` temperature), **RAM & ZRAM/Swap**, **GPU** (AMD sysfs utilization, VRAM, temperature), and **Network / Disk I/O**.
- **Smooth, Fast Custom UI:**
  - Corner-only SDF anti-aliased rounded rectangles blended directly into the `softbuffer` framebuffer (no per-frame heap allocation, zero GPU context overhead).
  - Sliding segmented control, smooth hover/selection fades, inertial scrolling, and floating toast feedback — animating at 60 FPS only while transitioning and sleeping when idle.

---

## Keyboard Shortcuts

| Key | Action |
| --- | --- |
| Type anywhere | Filter apps / processes by name or PID |
| `Tab` | Switch between `Uygulamalar`, `Performans`, and `Tüm Süreçler` |
| `↑` / `↓` / `PgUp` / `PgDn` | Navigate selection |
| `Delete` | Force-stop selected application / process (`SIGKILL`) |
| `F5` | Refresh immediately |
| `Ctrl+F` | Focus search box |
| `Esc` | Clear search, or quit Görev |
| `Ctrl+Q` | Quit |

---

## Build & Install

### Prerequisites

- Rust toolchain (`1.85+` / Rust 2024 edition)
- Linux with `/proc` and Wayland or X11
- System sans-serif font (`Noto Sans`, `DejaVu Sans`, or `Liberation Sans`)

### Build from source

```bash
git clone https://github.com/tariktanta4-boop/gorev.git
cd gorev
cargo build --release
```

Install binary, icon, and desktop entry for your user:

```bash
install -Dm755 target/release/gorev ~/.local/bin/gorev
install -Dm644 assets/gorev.svg ~/.local/share/icons/hicolor/scalable/apps/gorev.svg
install -Dm644 packaging/gorev.desktop ~/.local/share/applications/gorev.desktop
update-desktop-database ~/.local/share/applications 2>/dev/null || true
```

### Binding `Ctrl+Shift+Esc` on KDE Plasma 6

```bash
install -Dm744 packaging/gorev-shortcut.desktop ~/.local/share/kglobalaccel/gorev-shortcut.desktop
```

Log out and back in (or restart KWin) to activate the global shortcut.

---

## Architecture

```text
src/
├── main.rs      # winit event loop, input handling, 60 FPS on-demand animation scheduler
├── sysmon.rs    # /proc & /sys telemetry, systemd cgroup v2 app grouping, SIGKILL control
└── ui.rs        # Custom SDF rounded-rect renderer, glyph atlas, tiny-skia sparklines
```

---

## Contributing

Contributions, bug reports, and pull requests are welcome! Please read [CONTRIBUTING.md](CONTRIBUTING.md) first.

## Security

See [SECURITY.md](SECURITY.md) for reporting security issues.

## License

Licensed under the [MIT License](LICENSE).
