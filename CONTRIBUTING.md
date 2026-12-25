# Contributing to Görev

Thank you for your interest in contributing to **Görev**!

## Development Setup

1. Ensure you have a recent Rust toolchain installed (`rustup update stable`).
2. Clone the repository and check it compiles:
   ```bash
   cargo check
   cargo build --release
   ```
3. Run your changes locally and verify low idle CPU (< 1%) and RAM footprint.

## Guidelines

- **Keep it lightweight:** Avoid adding heavy GUI frameworks, async runtimes, or background helper daemons.
- **No unnecessary allocations:** Reuse buffers in the render path (`ui.rs`) and avoid opening `/proc` files that are not needed (check `uid` via `metadata()` first).
- **Formatting & lints:** Run `cargo fmt --check` and `cargo clippy` before opening a pull request.
- **Clear PR descriptions:** Explain what changed, why, and include before/after measurements if your change affects CPU or memory usage.

## Reporting Bugs

Please open an issue using the bug report template and include:
- Linux distro & desktop environment (Wayland/X11)
- Kernel version (`uname -r`)
- Steps to reproduce
