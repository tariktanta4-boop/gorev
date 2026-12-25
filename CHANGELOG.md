# Changelog

All notable changes to this project will be documented in this file.

## [0.2.0] - 2026-12-26

### Added
- Grouped **Uygulamalar** view using systemd cgroup v2 scopes (`/app.slice/app-*`).
- Prominent top-bar **Durdur** button and `Delete` shortcut for immediate force-stop (`SIGKILL`) of all child processes in an app group.
- Smooth macOS-inspired dark UI with rounded cards, colored app badges, sliding segmented control, hover/selection fades, inertial scrolling, and floating toast notifications.
- Separate **Tüm Süreçler** view for inspecting individual processes.
- `WindowAttributesExtWayland::with_name("gorev", "gorev")` for proper taskbar icon matching.

### Changed
- Replaced full-box SDF border/fill loops with corner-only SDF spans, cutting steady-state CPU usage by ~50× (< 1% CPU at idle).
- Used `fs::metadata()` `uid` check in `/proc` scanning to skip opening `cgroup` files for root and kernel processes.
- Reused a single scratch buffer for sparkline rendering (zero per-frame heap allocations).

## [0.1.0] - 2026-12-26

### Added
- Initial release with process list, live search, sorting, CPU/RAM/GPU/Network sparklines, and pure Rust Wayland/X11 rendering (~12.7 MB RSS).
