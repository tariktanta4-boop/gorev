mod sysmon;
mod ui;

use std::num::NonZeroU32;
use std::rc::Rc;
use std::time::{Duration, Instant};

use winit::application::ApplicationHandler;
use winit::dpi::LogicalSize;
use winit::event::{ElementState, MouseButton, MouseScrollDelta, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop};
use winit::keyboard::{Key, ModifiersState, NamedKey};
use winit::platform::wayland::WindowAttributesExtWayland;
use winit::window::{Window, WindowId};

use sysmon::{SortCol, SysMon};
use ui::{FontAtlas, Selection, Tab, UiState};

const REFRESH_INTERVAL: Duration = Duration::from_millis(1000);
const FRAME_INTERVAL: Duration = Duration::from_millis(16); // ~60 FPS only while animating

struct App {
    window: Option<Rc<Window>>,
    surface: Option<softbuffer::Surface<Rc<Window>, Rc<Window>>>,
    mon: SysMon,
    ui: UiState,
    fonts: FontAtlas,
    modifiers: ModifiersState,
    next_refresh: Instant,
    last_frame: Instant,
    animating: bool,
    toast_until: Option<Instant>,
}

impl App {
    fn new() -> Self {
        let now = Instant::now();
        Self {
            window: None,
            surface: None,
            mon: SysMon::new(),
            ui: UiState::new(),
            fonts: FontAtlas::load(),
            modifiers: ModifiersState::empty(),
            next_refresh: now + REFRESH_INTERVAL,
            last_frame: now,
            animating: false,
            toast_until: None,
        }
    }

    fn set_toast(&mut self, msg: String, is_err: bool) {
        self.ui.toast = Some((msg, is_err));
        self.toast_until = Some(Instant::now() + Duration::from_millis(2600));
        self.animating = true;
    }

    fn switch_tab(&mut self, tab: Tab) {
        if self.ui.tab != tab {
            self.ui.tab = tab;
            self.ui.content_fade = 0.0;
            self.ui.scroll_px = 0.0;
            self.ui.target_scroll_px = 0.0;
            self.ui.selection = Selection::None;
            self.animating = true;
            self.request_redraw();
        }
    }

    /// Force-kills (SIGKILL) the selected app group (all child processes) or single PID immediately.
    fn stop_selected(&mut self) {
        match self.ui.selection.clone() {
            Selection::None => {}
            Selection::App(key) => {
                let Some(app) = self.mon.apps.iter().find(|a| a.key == key).cloned() else {
                    self.ui.selection = Selection::None;
                    return;
                };
                match self.mon.kill_pids(&app.pids) {
                    Ok(n) => {
                        let msg = if n > 1 {
                            format!("{} kökten kapatıldı ({n} işlem)", app.name)
                        } else {
                            format!("{} kapatıldı", app.name)
                        };
                        self.set_toast(msg, false);
                        self.ui.selection = Selection::None;
                        self.mon.refresh();
                        self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                    }
                    Err(e) => {
                        self.set_toast(format!("{}: {e}", app.name), true);
                    }
                }
            }
            Selection::Pid(pid) => {
                let name = self
                    .mon
                    .procs
                    .iter()
                    .find(|p| p.pid == pid)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Süreç".into());
                match self.mon.kill_pids(&[pid]) {
                    Ok(_) => {
                        self.set_toast(format!("{name} ({pid}) kapatıldı"), false);
                        self.ui.selection = Selection::None;
                        self.mon.refresh();
                        self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                    }
                    Err(e) => {
                        self.set_toast(format!("{name} ({pid}): {e}"), true);
                    }
                }
            }
        }
    }

    fn redraw(&mut self) {
        let (Some(win), Some(surface)) = (self.window.as_ref(), self.surface.as_mut()) else {
            return;
        };
        let size = win.inner_size();
        let (Some(w), Some(h)) = (NonZeroU32::new(size.width), NonZeroU32::new(size.height)) else {
            return;
        };
        if surface.resize(w, h).is_err() {
            return;
        }
        let Ok(mut buf) = surface.buffer_mut() else {
            return;
        };
        let scale = win.scale_factor() as f32;
        ui::render(
            &mut buf,
            size.width,
            size.height,
            scale,
            &self.mon,
            &mut self.ui,
            &mut self.fonts,
        );
        let _ = buf.present();
    }

    fn request_redraw(&self) {
        if let Some(win) = &self.window {
            win.request_redraw();
        }
    }

    fn toggle_sort(&mut self, col: SortCol) {
        if self.ui.sort_col == col {
            self.ui.sort_desc = !self.ui.sort_desc;
        } else {
            self.ui.sort_col = col;
            self.ui.sort_desc = !matches!(col, SortCol::Name | SortCol::State);
        }
        self.ui.target_scroll_px = 0.0;
        self.animating = true;
    }

    fn move_selection(&mut self, delta: isize) {
        match self.ui.tab {
            Tab::Apps => {
                let list = ui::filtered_sorted_apps(&self.mon, &self.ui);
                if list.is_empty() {
                    return;
                }
                let cur = match &self.ui.selection {
                    Selection::App(k) => list.iter().position(|a| &a.key == k),
                    _ => None,
                };
                let next = match cur {
                    Some(i) => (i as isize + delta).clamp(0, list.len() as isize - 1) as usize,
                    None => 0,
                };
                self.ui.selection = Selection::App(list[next].key.clone());
                self.scroll_to_index(next);
            }
            Tab::AllProcs => {
                let list = ui::filtered_sorted_procs(&self.mon, &self.ui);
                if list.is_empty() {
                    return;
                }
                let cur = match self.ui.selection {
                    Selection::Pid(pid) => list.iter().position(|p| p.pid == pid),
                    _ => None,
                };
                let next = match cur {
                    Some(i) => (i as isize + delta).clamp(0, list.len() as isize - 1) as usize,
                    None => 0,
                };
                self.ui.selection = Selection::Pid(list[next].pid);
                self.scroll_to_index(next);
            }
            Tab::Performance => {}
        }
    }

    fn scroll_to_index(&mut self, idx: usize) {
        let rh = self.ui.hits.row_height.max(28.0);
        let lh = self.ui.hits.list_area.h.max(rh);
        let top = idx as f32 * rh;
        if top < self.ui.target_scroll_px {
            self.ui.target_scroll_px = top;
            self.animating = true;
        } else if top + rh > self.ui.target_scroll_px + lh {
            self.ui.target_scroll_px = top + rh - lh;
            self.animating = true;
        }
    }

    fn handle_click(&mut self) {
        let (x, y) = (self.ui.hover_x, self.ui.hover_y);
        let h = &self.ui.hits;

        if h.tab_apps.contains(x, y) {
            self.switch_tab(Tab::Apps);
            return;
        }
        if h.tab_perf.contains(x, y) {
            self.switch_tab(Tab::Performance);
            return;
        }
        if h.tab_all.contains(x, y) {
            self.switch_tab(Tab::AllProcs);
            return;
        }
        if h.btn_stop.contains(x, y) {
            self.stop_selected();
            self.request_redraw();
            return;
        }
        if !self.ui.search.is_empty() && h.search_clear.contains(x, y) {
            self.ui.search.clear();
            self.ui.target_scroll_px = 0.0;
            self.animating = true;
            self.request_redraw();
            return;
        }
        if h.search_box.contains(x, y) {
            self.ui.search_focused = true;
            self.request_redraw();
            return;
        } else {
            self.ui.search_focused = false;
        }

        match self.ui.tab {
            Tab::Apps => {
                if h.col_name.contains(x, y) {
                    self.toggle_sort(SortCol::Name);
                    self.request_redraw();
                    return;
                }
                if h.col_cpu.contains(x, y) {
                    self.toggle_sort(SortCol::Cpu);
                    self.request_redraw();
                    return;
                }
                if h.col_mem.contains(x, y) {
                    self.toggle_sort(SortCol::Mem);
                    self.request_redraw();
                    return;
                }
                if let Some((_, key)) = h.visible_apps.iter().find(|(r, _)| r.contains(x, y)) {
                    self.ui.selection = Selection::App(key.clone());
                    self.request_redraw();
                }
            }
            Tab::AllProcs => {
                if h.col_name.contains(x, y) {
                    self.toggle_sort(SortCol::Name);
                    self.request_redraw();
                    return;
                }
                if h.col_pid.contains(x, y) {
                    self.toggle_sort(SortCol::Pid);
                    self.request_redraw();
                    return;
                }
                if h.col_cpu.contains(x, y) {
                    self.toggle_sort(SortCol::Cpu);
                    self.request_redraw();
                    return;
                }
                if h.col_mem.contains(x, y) {
                    self.toggle_sort(SortCol::Mem);
                    self.request_redraw();
                    return;
                }
                if h.col_state.contains(x, y) {
                    self.toggle_sort(SortCol::State);
                    self.request_redraw();
                    return;
                }
                if let Some((_, pid)) = h.visible_pids.iter().find(|(r, _)| r.contains(x, y)) {
                    self.ui.selection = Selection::Pid(*pid);
                    self.request_redraw();
                }
            }
            Tab::Performance => {}
        }
    }
}

impl ApplicationHandler for App {
    fn resumed(&mut self, event_loop: &ActiveEventLoop) {
        if self.window.is_some() {
            return;
        }
        let attrs = Window::default_attributes()
            .with_title("Görev")
            .with_name("gorev", "gorev")
            .with_inner_size(LogicalSize::new(900.0, 620.0))
            .with_min_inner_size(LogicalSize::new(660.0, 420.0));
        let win = Rc::new(event_loop.create_window(attrs).expect("create window"));
        let ctx = softbuffer::Context::new(win.clone()).expect("softbuffer context");
        let surface = softbuffer::Surface::new(&ctx, win.clone()).expect("softbuffer surface");
        self.window = Some(win);
        self.surface = Some(surface);
        self.request_redraw();
    }

    fn window_event(&mut self, event_loop: &ActiveEventLoop, _id: WindowId, event: WindowEvent) {
        match event {
            WindowEvent::CloseRequested => event_loop.exit(),
            WindowEvent::Resized(_) | WindowEvent::ScaleFactorChanged { .. } => {
                self.request_redraw();
            }
            WindowEvent::ModifiersChanged(m) => {
                self.modifiers = m.state();
            }
            WindowEvent::CursorMoved { position, .. } => {
                let nx = position.x as f32;
                let ny = position.y as f32;
                let old_btn = self
                    .ui
                    .hits
                    .btn_stop
                    .contains(self.ui.hover_x, self.ui.hover_y);
                let new_btn = self.ui.hits.btn_stop.contains(nx, ny);
                let mut changed = old_btn != new_btn;
                if !changed {
                    let old_row = self
                        .ui
                        .hits
                        .visible_apps
                        .iter()
                        .find(|(r, _)| r.contains(self.ui.hover_x, self.ui.hover_y))
                        .map(|(_, k)| k.as_str());
                    let new_row = self
                        .ui
                        .hits
                        .visible_apps
                        .iter()
                        .find(|(r, _)| r.contains(nx, ny))
                        .map(|(_, k)| k.as_str());
                    changed = old_row != new_row;
                }
                if !changed && self.ui.tab == Tab::AllProcs {
                    let old_p = self
                        .ui
                        .hits
                        .visible_pids
                        .iter()
                        .find(|(r, _)| r.contains(self.ui.hover_x, self.ui.hover_y))
                        .map(|(_, p)| *p);
                    let new_p = self
                        .ui
                        .hits
                        .visible_pids
                        .iter()
                        .find(|(r, _)| r.contains(nx, ny))
                        .map(|(_, p)| *p);
                    changed = old_p != new_p;
                }
                self.ui.hover_x = nx;
                self.ui.hover_y = ny;
                if changed {
                    self.animating = true;
                    self.request_redraw();
                }
            }
            WindowEvent::MouseInput {
                state: ElementState::Pressed,
                button: MouseButton::Left,
                ..
            } => {
                self.handle_click();
            }
            WindowEvent::MouseWheel { delta, .. } => {
                if self.ui.tab != Tab::Performance {
                    let dy = match delta {
                        MouseScrollDelta::LineDelta(_, y) => -y * 92.0,
                        MouseScrollDelta::PixelDelta(p) => -p.y as f32 * 1.4,
                    };
                    self.ui.target_scroll_px = (self.ui.target_scroll_px + dy).max(0.0);
                    self.animating = true;
                    self.request_redraw();
                }
            }
            WindowEvent::KeyboardInput { event, .. } if event.state == ElementState::Pressed => {
                let ctrl = self.modifiers.control_key();
                match &event.logical_key {
                    Key::Named(NamedKey::Escape) => {
                        if !self.ui.search.is_empty() {
                            self.ui.search.clear();
                            self.ui.search_focused = false;
                            self.ui.target_scroll_px = 0.0;
                            self.animating = true;
                            self.request_redraw();
                        } else if self.ui.search_focused {
                            self.ui.search_focused = false;
                            self.request_redraw();
                        } else {
                            event_loop.exit();
                        }
                    }
                    Key::Named(NamedKey::Backspace) => {
                        if self.ui.search.pop().is_some() {
                            self.ui.target_scroll_px = 0.0;
                            self.animating = true;
                            self.request_redraw();
                        }
                    }
                    Key::Named(NamedKey::Tab) => {
                        let next = match self.ui.tab {
                            Tab::Apps => Tab::Performance,
                            Tab::Performance => Tab::AllProcs,
                            Tab::AllProcs => Tab::Apps,
                        };
                        self.switch_tab(next);
                    }
                    Key::Named(NamedKey::F5) => {
                        self.mon.refresh();
                        self.next_refresh = Instant::now() + REFRESH_INTERVAL;
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::Delete) => {
                        self.stop_selected();
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::ArrowUp) => {
                        self.move_selection(-1);
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::ArrowDown) => {
                        self.move_selection(1);
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::PageUp) => {
                        self.move_selection(-8);
                        self.request_redraw();
                    }
                    Key::Named(NamedKey::PageDown) => {
                        self.move_selection(8);
                        self.request_redraw();
                    }
                    Key::Character(txt) if ctrl && txt.eq_ignore_ascii_case("q") => {
                        event_loop.exit();
                    }
                    Key::Character(txt) if ctrl && txt.eq_ignore_ascii_case("f") => {
                        self.ui.search_focused = true;
                        if self.ui.tab == Tab::Performance {
                            self.switch_tab(Tab::Apps);
                        }
                        self.request_redraw();
                    }
                    Key::Character(txt) if !ctrl && !self.modifiers.alt_key() => {
                        self.ui.search.push_str(txt.as_str());
                        self.ui.search_focused = true;
                        if self.ui.tab == Tab::Performance {
                            self.switch_tab(Tab::Apps);
                        }
                        self.ui.target_scroll_px = 0.0;
                        self.animating = true;
                        self.request_redraw();
                    }
                    _ => {}
                }
            }
            WindowEvent::RedrawRequested => self.redraw(),
            _ => {}
        }
    }

    fn about_to_wait(&mut self, event_loop: &ActiveEventLoop) {
        let now = Instant::now();
        let dt = now
            .duration_since(self.last_frame)
            .as_secs_f32()
            .clamp(0.001, 0.05);
        self.last_frame = now;

        let toast_active = match self.toast_until {
            Some(u) if now < u => true,
            Some(_) => {
                self.toast_until = None;
                false
            }
            None => false,
        };

        let mut need_redraw = false;
        if now >= self.next_refresh {
            self.mon.refresh();
            self.next_refresh = now + REFRESH_INTERVAL;
            need_redraw = true;
        }

        if self.animating || self.ui.toast_alpha > 0.01 {
            let still = self.ui.step_animations(dt, toast_active);
            self.animating = still;
            need_redraw = true;
        }

        if need_redraw {
            self.request_redraw();
        }

        let wake = if self.animating {
            (now + FRAME_INTERVAL).min(self.next_refresh)
        } else {
            match self.toast_until {
                Some(t) => self.next_refresh.min(t),
                None => self.next_refresh,
            }
        };
        event_loop.set_control_flow(ControlFlow::WaitUntil(wake));
    }
}

fn main() {
    let event_loop = EventLoop::new().expect("event loop");
    let mut app = App::new();
    event_loop.run_app(&mut app).expect("run app");
}
