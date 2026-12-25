use std::collections::HashMap;
use std::fs;

use ab_glyph::{Font, FontArc, PxScale, ScaleFont};
use tiny_skia::{FillRule, LineCap, LineJoin, Paint, PathBuilder, PixmapMut, Stroke, Transform};

use crate::sysmon::{
    AppGroup, HISTORY_LEN, History, ProcInfo, SortCol, SysMon, fmt_bytes, fmt_rate,
};

// macOS-inspired dark palette (crisp contrast, layered elevation)
const BG: u32 = 0x0C0E14;
const CHROME: u32 = 0x131620;
const CARD: u32 = 0x171B26;
const CARD_ALT: u32 = 0x131722;
const CARD_HOVER: u32 = 0x202636;
const CARD_SEL: u32 = 0x172A45;
const SEG_TRACK: u32 = 0x0D1017;
const SEG_PILL: u32 = 0x262C3D;
const BORDER: u32 = 0x252B3B;
const BORDER_BRIGHT: u32 = 0x343D54;

const ACCENT: u32 = 0x0A84FF;
const ACCENT_RAM: u32 = 0xBF5AF2;
const ACCENT_GPU: u32 = 0x30D158;
const ACCENT_NET: u32 = 0xFF9F0A;
const DANGER: u32 = 0xFF453A;
const DANGER_HOVER: u32 = 0xFF6259;

const TEXT: u32 = 0xF5F7FA;
const TEXT_DIM: u32 = 0x99A3B8;
const TEXT_MUTED: u32 = 0x5D667A;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Tab {
    Apps,
    Performance,
    AllProcs,
}

impl Tab {
    pub fn index(self) -> f32 {
        match self {
            Tab::Apps => 0.0,
            Tab::Performance => 1.0,
            Tab::AllProcs => 2.0,
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub enum Selection {
    None,
    App(String),
    Pid(i32),
}

#[derive(Clone, Copy)]
pub struct HitRect {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl HitRect {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px <= self.x + self.w && py >= self.y && py <= self.y + self.h
    }
}

pub struct LayoutHits {
    pub tab_apps: HitRect,
    pub tab_perf: HitRect,
    pub tab_all: HitRect,
    pub search_box: HitRect,
    pub search_clear: HitRect,
    pub btn_stop: HitRect,
    pub col_name: HitRect,
    pub col_cpu: HitRect,
    pub col_mem: HitRect,
    pub col_pid: HitRect,
    pub col_state: HitRect,
    pub list_area: HitRect,
    pub row_height: f32,
    pub visible_apps: Vec<(HitRect, String)>,
    pub visible_pids: Vec<(HitRect, i32)>,
}

impl Default for LayoutHits {
    fn default() -> Self {
        let z = HitRect {
            x: 0.0,
            y: 0.0,
            w: 0.0,
            h: 0.0,
        };
        Self {
            tab_apps: z,
            tab_perf: z,
            tab_all: z,
            search_box: z,
            search_clear: z,
            btn_stop: z,
            col_name: z,
            col_cpu: z,
            col_mem: z,
            col_pid: z,
            col_state: z,
            list_area: z,
            row_height: 54.0,
            visible_apps: Vec::new(),
            visible_pids: Vec::new(),
        }
    }
}

struct CachedGlyph {
    w: u32,
    h: u32,
    off_x: f32,
    off_y: f32,
    advance: f32,
    alpha: Vec<u8>,
}

pub struct FontAtlas {
    regular: FontArc,
    bold: FontArc,
    cache: HashMap<(bool, u32, char), CachedGlyph>,
}

impl FontAtlas {
    pub fn load() -> Self {
        let reg_candidates = [
            "/usr/share/fonts/noto/NotoSans-Regular.ttf",
            "/usr/share/fonts/TTF/DejaVuSans.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Regular.ttf",
        ];
        let bold_candidates = [
            "/usr/share/fonts/noto/NotoSans-Bold.ttf",
            "/usr/share/fonts/TTF/DejaVuSans-Bold.ttf",
            "/usr/share/fonts/liberation/LiberationSans-Bold.ttf",
        ];
        let reg_bytes = reg_candidates
            .iter()
            .find_map(|p| fs::read(p).ok())
            .expect("No system sans-serif font found");
        let bold_bytes = bold_candidates
            .iter()
            .find_map(|p| fs::read(p).ok())
            .unwrap_or_else(|| reg_bytes.clone());
        Self {
            regular: FontArc::try_from_vec(reg_bytes).expect("Invalid font"),
            bold: FontArc::try_from_vec(bold_bytes).expect("Invalid bold font"),
            cache: HashMap::with_capacity(512),
        }
    }

    fn glyph(&mut self, bold: bool, size_px: u32, ch: char) -> &CachedGlyph {
        let key = (bold, size_px, ch);
        if !self.cache.contains_key(&key) {
            let font = if bold { &self.bold } else { &self.regular };
            let scale = PxScale::from(size_px as f32);
            let scaled = font.as_scaled(scale);
            let id = font.glyph_id(ch);
            let advance = scaled.h_advance(id);
            let g = id.with_scale_and_position(scale, ab_glyph::point(0.0, 0.0));
            let cg = if let Some(out) = font.outline_glyph(g) {
                let bb = out.px_bounds();
                let w = bb.width().ceil().max(1.0) as u32;
                let h = bb.height().ceil().max(1.0) as u32;
                let mut alpha = vec![0u8; (w * h) as usize];
                out.draw(|x, y, c| {
                    if x < w && y < h {
                        alpha[(y * w + x) as usize] = (c * 255.0).round() as u8;
                    }
                });
                CachedGlyph {
                    w,
                    h,
                    off_x: bb.min.x,
                    off_y: bb.min.y,
                    advance,
                    alpha,
                }
            } else {
                CachedGlyph {
                    w: 0,
                    h: 0,
                    off_x: 0.0,
                    off_y: 0.0,
                    advance,
                    alpha: Vec::new(),
                }
            };
            self.cache.insert(key, cg);
        }
        self.cache.get(&key).unwrap()
    }

    pub fn measure_text(&mut self, text: &str, size_px: f32, bold: bool) -> f32 {
        let sz = size_px.round().max(8.0) as u32;
        text.chars()
            .map(|ch| self.glyph(bold, sz, ch).advance)
            .sum()
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text(
        &mut self,
        buf: &mut [u32],
        bw: i32,
        bh: i32,
        text: &str,
        x: f32,
        y_top: f32,
        size_px: f32,
        color: u32,
        bold: bool,
        max_w: Option<f32>,
    ) -> f32 {
        self.draw_text_alpha(
            buf, bw, bh, text, x, y_top, size_px, color, 255, bold, max_w,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub fn draw_text_alpha(
        &mut self,
        buf: &mut [u32],
        bw: i32,
        bh: i32,
        text: &str,
        x: f32,
        y_top: f32,
        size_px: f32,
        color: u32,
        opacity: u8,
        bold: bool,
        max_w: Option<f32>,
    ) -> f32 {
        if opacity == 0 {
            return 0.0;
        }
        let sz = size_px.round().max(8.0) as u32;
        let font = if bold { &self.bold } else { &self.regular };
        let ascent = font.as_scaled(PxScale::from(sz as f32)).ascent();
        let baseline = y_top + ascent;
        let cr = (color >> 16) & 0xff;
        let cg = (color >> 8) & 0xff;
        let cb = color & 0xff;
        let op = opacity as u32;

        let mut pen_x = x;
        let limit_x = max_w.map(|mw| x + mw);

        for ch in text.chars() {
            let g = self.glyph(bold, sz, ch);
            if let Some(lx) = limit_x
                && pen_x + g.advance > lx
            {
                break;
            }
            let gx = (pen_x + g.off_x).round() as i32;
            let gy = (baseline + g.off_y).round() as i32;
            if g.w > 0 && g.h > 0 {
                for row in 0..g.h as i32 {
                    let py = gy + row;
                    if py < 0 || py >= bh {
                        continue;
                    }
                    let row_off = (py * bw) as usize;
                    let g_off = (row * g.w as i32) as usize;
                    for col in 0..g.w as i32 {
                        let px = gx + col;
                        if px < 0 || px >= bw {
                            continue;
                        }
                        let a_raw = g.alpha[g_off + col as usize] as u32;
                        if a_raw == 0 {
                            continue;
                        }
                        let a = (a_raw * op) / 255;
                        if a == 0 {
                            continue;
                        }
                        let idx = row_off + px as usize;
                        if a >= 252 {
                            buf[idx] = color;
                        } else {
                            let dst = buf[idx];
                            let inv = 255 - a;
                            let r = (cr * a + ((dst >> 16) & 0xff) * inv) / 255;
                            let gr = (cg * a + ((dst >> 8) & 0xff) * inv) / 255;
                            let b = (cb * a + (dst & 0xff) * inv) / 255;
                            buf[idx] = (r << 16) | (gr << 8) | b;
                        }
                    }
                }
            }
            pen_x += g.advance;
        }
        pen_x - x
    }
}

pub struct UiState {
    pub tab: Tab,
    pub sort_col: SortCol,
    pub sort_desc: bool,
    pub search: String,
    pub search_focused: bool,
    pub selection: Selection,
    pub scroll_px: f32,
    pub target_scroll_px: f32,
    pub hover_x: f32,
    pub hover_y: f32,

    // Smooth animation state
    pub tab_anim: f32,
    pub stop_hover: f32,
    pub row_hover_alpha: HashMap<String, f32>,
    pub toast: Option<(String, bool)>,
    pub toast_alpha: f32,
    pub content_fade: f32,

    // Reusable sparkline scratch buffer (zero per-frame alloc)
    spark_buf: Vec<u8>,

    pub hits: LayoutHits,
}

impl UiState {
    pub fn new() -> Self {
        Self {
            tab: Tab::Apps,
            sort_col: SortCol::Mem,
            sort_desc: true,
            search: String::new(),
            search_focused: false,
            selection: Selection::None,
            scroll_px: 0.0,
            target_scroll_px: 0.0,
            hover_x: -1.0,
            hover_y: -1.0,
            tab_anim: 0.0,
            stop_hover: 0.0,
            row_hover_alpha: HashMap::with_capacity(64),
            toast: None,
            toast_alpha: 0.0,
            content_fade: 1.0,
            spark_buf: Vec::new(),
            hits: LayoutHits::default(),
        }
    }

    /// Advances smooth ease-out animations. Returns true if another frame is needed.
    pub fn step_animations(&mut self, dt: f32, toast_active: bool) -> bool {
        let mut animating = false;
        let k_fast = (1.0 - (-18.0 * dt).exp()).clamp(0.0, 1.0);
        let k_med = (1.0 - (-14.0 * dt).exp()).clamp(0.0, 1.0);

        // Tab sliding pill
        let target_tab = self.tab.index();
        let diff_tab = target_tab - self.tab_anim;
        if diff_tab.abs() > 0.002 {
            self.tab_anim += diff_tab * k_fast;
            animating = true;
        } else {
            self.tab_anim = target_tab;
        }

        // Content crossfade
        if self.content_fade < 0.995 {
            self.content_fade += (1.0 - self.content_fade) * k_med;
            animating = true;
        } else {
            self.content_fade = 1.0;
        }

        // Smooth scroll
        let dscroll = self.target_scroll_px - self.scroll_px;
        if dscroll.abs() > 0.4 {
            self.scroll_px += dscroll * k_fast;
            animating = true;
        } else {
            self.scroll_px = self.target_scroll_px;
        }

        // Stop button hover fade
        let sh_target = if self.hits.btn_stop.contains(self.hover_x, self.hover_y) {
            1.0
        } else {
            0.0
        };
        let dsh = sh_target - self.stop_hover;
        if dsh.abs() > 0.01 {
            self.stop_hover += dsh * k_fast;
            animating = true;
        } else {
            self.stop_hover = sh_target;
        }

        // Toast fade in/out
        let t_target = if toast_active { 1.0 } else { 0.0 };
        let dt_a = t_target - self.toast_alpha;
        if dt_a.abs() > 0.01 {
            self.toast_alpha += dt_a * k_med;
            animating = true;
        } else {
            self.toast_alpha = t_target;
            if !toast_active {
                self.toast = None;
            }
        }

        // Decay row hovers cleanly
        let mut active_key = None;
        for (r, k) in &self.hits.visible_apps {
            if r.contains(self.hover_x, self.hover_y) {
                active_key = Some(k.clone());
                break;
            }
        }
        if active_key.is_none() {
            for (r, pid) in &self.hits.visible_pids {
                if r.contains(self.hover_x, self.hover_y) {
                    active_key = Some(format!("p:{pid}"));
                    break;
                }
            }
        }
        if let Some(ref k) = active_key {
            self.row_hover_alpha.entry(k.clone()).or_insert(0.0);
        }
        let mut to_remove = Vec::new();
        for (k, v) in &mut self.row_hover_alpha {
            let target = if active_key.as_deref() == Some(k.as_str()) {
                1.0
            } else {
                0.0
            };
            let dv = target - *v;
            if dv.abs() > 0.015 {
                *v += dv * k_fast;
                animating = true;
            } else {
                *v = target;
                if target == 0.0 {
                    to_remove.push(k.clone());
                }
            }
        }
        for k in to_remove {
            self.row_hover_alpha.remove(&k);
        }

        animating
    }
}

#[inline]
fn lerp_color(a: u32, b: u32, t: f32) -> u32 {
    let t = t.clamp(0.0, 1.0);
    let inv = 1.0 - t;
    let r = (((a >> 16) & 0xff) as f32 * inv + ((b >> 16) & 0xff) as f32 * t).round() as u32;
    let g = (((a >> 8) & 0xff) as f32 * inv + ((b >> 8) & 0xff) as f32 * t).round() as u32;
    let bl = ((a & 0xff) as f32 * inv + (b & 0xff) as f32 * t).round() as u32;
    (r << 16) | (g << 8) | bl
}

#[inline]
fn blend_px(dst: u32, src: u32, alpha: f32) -> u32 {
    let a = (alpha.clamp(0.0, 1.0) * 255.0) as u32;
    if a == 0 {
        return dst;
    }
    if a >= 254 {
        return src;
    }
    let inv = 255 - a;
    let r = (((src >> 16) & 0xff) * a + ((dst >> 16) & 0xff) * inv) / 255;
    let g = (((src >> 8) & 0xff) * a + ((dst >> 8) & 0xff) * inv) / 255;
    let b = ((src & 0xff) * a + (dst & 0xff) * inv) / 255;
    (r << 16) | (g << 8) | b
}

/// Ultra-fast anti-aliased rounded rectangle: flat interior uses slice::fill,
/// only the 4 small corner squares evaluate distance/coverage.
#[allow(clippy::too_many_arguments)]
fn fill_round_rect(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    color: u32,
    opacity: f32,
) {
    if w <= 0.0 || h <= 0.0 || opacity <= 0.004 {
        return;
    }
    let rad = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let x0 = x.floor().max(0.0) as i32;
    let y0 = y.floor().max(0.0) as i32;
    let x1 = (x + w).ceil().min(bw as f32) as i32;
    let y1 = (y + h).ceil().min(bh as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let opaque = opacity >= 0.996;
    let top_flat = (y + rad).ceil() as i32;
    let bot_flat = (y + h - rad).floor() as i32;
    let left_flat = (x + rad).ceil() as i32;
    let right_flat = (x + w - rad).floor() as i32;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5 - rad;
    let hy = h * 0.5 - rad;

    for py in y0..y1 {
        let row_off = (py * bw) as usize;
        if py >= top_flat && py < bot_flat {
            // Middle band: zero sqrt!
            let ix0 = (x + 0.5).floor().max(0.0) as i32;
            let ix1 = (x + w - 0.5).ceil().min(bw as f32) as i32;
            if ix1 > ix0 {
                if opaque {
                    buf[row_off + ix0 as usize..row_off + ix1 as usize].fill(color);
                } else {
                    for px in ix0..ix1 {
                        let idx = row_off + px as usize;
                        buf[idx] = blend_px(buf[idx], color, opacity);
                    }
                }
            }
            continue;
        }
        // Top/bottom rounded bands: left corner, flat middle, right corner
        let dy = (py as f32 + 0.5 - cy).abs() - hy;
        let lx_end = left_flat.min(x1);
        for px in x0..lx_end {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let d = if dx > 0.0 && dy > 0.0 {
                (dx * dx + dy * dy).sqrt() - rad
            } else {
                dx.max(dy) - rad
            };
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.004 {
                let idx = row_off + px as usize;
                buf[idx] = blend_px(buf[idx], color, cov * opacity);
            }
        }
        let mid_start = left_flat.max(x0);
        let mid_end = right_flat.min(x1);
        if mid_end > mid_start {
            let cov = (0.5 - (dy - rad)).clamp(0.0, 1.0);
            if cov > 0.004 {
                let a = cov * opacity;
                if a >= 0.996 {
                    buf[row_off + mid_start as usize..row_off + mid_end as usize].fill(color);
                } else {
                    for px in mid_start..mid_end {
                        let idx = row_off + px as usize;
                        buf[idx] = blend_px(buf[idx], color, a);
                    }
                }
            }
        }
        let rx_start = right_flat.max(x0);
        for px in rx_start..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let d = if dx > 0.0 && dy > 0.0 {
                (dx * dx + dy * dy).sqrt() - rad
            } else {
                dx.max(dy) - rad
            };
            let cov = (0.5 - d).clamp(0.0, 1.0);
            if cov > 0.004 {
                let idx = row_off + px as usize;
                buf[idx] = blend_px(buf[idx], color, cov * opacity);
            }
        }
    }
}

/// Ultra-fast anti-aliased rounded rectangle border: skips the interior entirely!
#[allow(clippy::too_many_arguments)]
fn stroke_round_rect(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    thickness: f32,
    color: u32,
    opacity: f32,
) {
    if w <= 0.0 || h <= 0.0 || opacity <= 0.004 {
        return;
    }
    let rad = r.min(w * 0.5).min(h * 0.5).max(0.0);
    let x0 = (x - 1.0).floor().max(0.0) as i32;
    let y0 = (y - 1.0).floor().max(0.0) as i32;
    let x1 = (x + w + 1.0).ceil().min(bw as f32) as i32;
    let y1 = (y + h + 1.0).ceil().min(bh as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    let top_flat = (y + rad + 1.0).ceil() as i32;
    let bot_flat = (y + h - rad - 1.0).floor() as i32;
    let left_flat = (x + rad + 1.0).ceil() as i32;
    let right_flat = (x + w - rad - 1.0).floor() as i32;
    let cx = x + w * 0.5;
    let cy = y + h * 0.5;
    let hx = w * 0.5 - rad;
    let hy = h * 0.5 - rad;
    let half_t = thickness * 0.5;

    for py in y0..y1 {
        let row_off = (py * bw) as usize;
        if py >= top_flat && py < bot_flat {
            // Left and right 2-pixel vertical edge strips only — skip interior completely!
            let lx_end = (x + thickness + 1.5).ceil().min(bw as f32) as i32;
            for px in x0..lx_end {
                let dx = (px as f32 + 0.5 - cx).abs() - hx - rad;
                let edge = (dx + half_t).abs() - half_t;
                let cov = (0.5 - edge).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let idx = row_off + px as usize;
                    buf[idx] = blend_px(buf[idx], color, cov * opacity);
                }
            }
            let rx_start = (x + w - thickness - 1.5).floor().max(0.0) as i32;
            for px in rx_start..x1 {
                let dx = (px as f32 + 0.5 - cx).abs() - hx - rad;
                let edge = (dx + half_t).abs() - half_t;
                let cov = (0.5 - edge).clamp(0.0, 1.0);
                if cov > 0.004 {
                    let idx = row_off + px as usize;
                    buf[idx] = blend_px(buf[idx], color, cov * opacity);
                }
            }
            continue;
        }
        let dy = (py as f32 + 0.5 - cy).abs() - hy;
        // Left corner
        for px in x0..left_flat.min(x1) {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let d = if dx > 0.0 && dy > 0.0 {
                (dx * dx + dy * dy).sqrt() - rad
            } else {
                dx.max(dy) - rad
            };
            let edge = (d + half_t).abs() - half_t;
            let cov = (0.5 - edge).clamp(0.0, 1.0);
            if cov > 0.004 {
                let idx = row_off + px as usize;
                buf[idx] = blend_px(buf[idx], color, cov * opacity);
            }
        }
        // Flat top/bottom span
        let mid_start = left_flat.max(x0);
        let mid_end = right_flat.min(x1);
        if mid_end > mid_start {
            let edge = (dy - rad + half_t).abs() - half_t;
            let cov = (0.5 - edge).clamp(0.0, 1.0);
            if cov > 0.004 {
                let a = cov * opacity;
                if a >= 0.996 {
                    buf[row_off + mid_start as usize..row_off + mid_end as usize].fill(color);
                } else {
                    for px in mid_start..mid_end {
                        let idx = row_off + px as usize;
                        buf[idx] = blend_px(buf[idx], color, a);
                    }
                }
            }
        }
        // Right corner
        for px in right_flat.max(x0)..x1 {
            let dx = (px as f32 + 0.5 - cx).abs() - hx;
            let d = if dx > 0.0 && dy > 0.0 {
                (dx * dx + dy * dy).sqrt() - rad
            } else {
                dx.max(dy) - rad
            };
            let edge = (d + half_t).abs() - half_t;
            let cov = (0.5 - edge).clamp(0.0, 1.0);
            if cov > 0.004 {
                let idx = row_off + px as usize;
                buf[idx] = blend_px(buf[idx], color, cov * opacity);
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn fill_rect(buf: &mut [u32], bw: i32, bh: i32, x: f32, y: f32, w: f32, h: f32, color: u32) {
    let x0 = x.round().max(0.0) as i32;
    let y0 = y.round().max(0.0) as i32;
    let x1 = (x + w).round().min(bw as f32) as i32;
    let y1 = (y + h).round().min(bh as f32) as i32;
    if x1 <= x0 || y1 <= y0 {
        return;
    }
    for py in y0..y1 {
        let off = (py * bw) as usize;
        buf[off + x0 as usize..off + x1 as usize].fill(color);
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_sparkline(
    pixmap: &mut PixmapMut<'_>,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    hist: &History,
    max_val: f32,
    color: u32,
) {
    if hist.len < 2 || w < 8.0 || h < 8.0 {
        return;
    }
    let cr = ((color >> 16) & 0xff) as u8;
    let cg = ((color >> 8) & 0xff) as u8;
    let cb = (color & 0xff) as u8;

    let mut gpaint = Paint::default();
    gpaint.set_color_rgba8(0x28, 0x30, 0x42, 0xff);
    let gstroke = Stroke {
        width: 1.0,
        ..Stroke::default()
    };
    for frac in [0.25f32, 0.5, 0.75] {
        let gy = y + h * frac;
        let mut pb = PathBuilder::new();
        pb.move_to(x, gy);
        pb.line_to(x + w, gy);
        if let Some(p) = pb.finish() {
            pixmap.stroke_path(&p, &gpaint, &gstroke, Transform::identity(), None);
        }
    }

    let step = w / (HISTORY_LEN - 1) as f32;
    let start_offset = (HISTORY_LEN - hist.len) as f32 * step;

    let mut line_pb = PathBuilder::new();
    let mut fill_pb = PathBuilder::new();
    for i in 0..hist.len {
        let v = (hist.get(i) / max_val.max(0.001)).clamp(0.0, 1.0);
        let px = x + start_offset + i as f32 * step;
        let py = y + h - v * (h - 4.0) - 2.0;
        if i == 0 {
            line_pb.move_to(px, py);
            fill_pb.move_to(px, y + h);
            fill_pb.line_to(px, py);
        } else {
            line_pb.line_to(px, py);
            fill_pb.line_to(px, py);
        }
        if i + 1 == hist.len {
            fill_pb.line_to(px, y + h);
            fill_pb.close();
        }
    }

    if let Some(fp) = fill_pb.finish() {
        let mut fpaint = Paint::default();
        fpaint.set_color_rgba8(cr, cg, cb, 56);
        fpaint.anti_alias = true;
        pixmap.fill_path(&fp, &fpaint, FillRule::Winding, Transform::identity(), None);
    }
    if let Some(lp) = line_pb.finish() {
        let mut lpaint = Paint::default();
        lpaint.set_color_rgba8(cr, cg, cb, 255);
        lpaint.anti_alias = true;
        let stroke = Stroke {
            width: 2.2,
            line_cap: LineCap::Round,
            line_join: LineJoin::Round,
            ..Stroke::default()
        };
        pixmap.stroke_path(&lp, &lpaint, &stroke, Transform::identity(), None);
    }
}

pub fn filtered_sorted_apps(mon: &SysMon, ui: &UiState) -> Vec<AppGroup> {
    let q = ui.search.trim().to_lowercase();
    let mut list: Vec<AppGroup> = mon
        .apps
        .iter()
        .filter(|a| {
            if q.is_empty() {
                true
            } else {
                a.name.to_lowercase().contains(&q)
                    || a.key.to_lowercase().contains(&q)
                    || a.main_pid.to_string().contains(&q)
            }
        })
        .cloned()
        .collect();

    list.sort_by(|a, b| {
        let ord = match ui.sort_col {
            SortCol::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortCol::Pid => a.main_pid.cmp(&b.main_pid),
            SortCol::Cpu => a
                .cpu_pct
                .partial_cmp(&b.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortCol::Mem => a.rss_bytes.cmp(&b.rss_bytes),
            SortCol::State => a.running.cmp(&b.running),
        };
        if ui.sort_desc { ord.reverse() } else { ord }
    });
    list
}

pub fn filtered_sorted_procs(mon: &SysMon, ui: &UiState) -> Vec<ProcInfo> {
    let q = ui.search.trim().to_lowercase();
    let mut list: Vec<ProcInfo> = mon
        .procs
        .iter()
        .filter(|p| {
            if q.is_empty() {
                true
            } else {
                p.name.to_lowercase().contains(&q) || p.pid.to_string().contains(&q)
            }
        })
        .cloned()
        .collect();

    list.sort_by(|a, b| {
        let ord = match ui.sort_col {
            SortCol::Name => a.name.to_lowercase().cmp(&b.name.to_lowercase()),
            SortCol::Pid => a.pid.cmp(&b.pid),
            SortCol::Cpu => a
                .cpu_pct
                .partial_cmp(&b.cpu_pct)
                .unwrap_or(std::cmp::Ordering::Equal),
            SortCol::Mem => a.rss_bytes.cmp(&b.rss_bytes),
            SortCol::State => a.state.cmp(&b.state),
        };
        if ui.sort_desc { ord.reverse() } else { ord }
    });
    list
}

pub fn render(
    buf: &mut [u32],
    width: u32,
    height: u32,
    scale: f32,
    mon: &SysMon,
    ui: &mut UiState,
    fonts: &mut FontAtlas,
) {
    let bw = width as i32;
    let bh = height as i32;
    let s = scale.max(1.0);
    let wf = width as f32;
    let hf = height as f32;
    buf.fill(BG);

    let header_h = 58.0 * s;
    let footer_h = 38.0 * s;
    let pad = 16.0 * s;

    let mut hits = LayoutHits::default();

    // Top macOS toolbar
    fill_rect(buf, bw, bh, 0.0, 0.0, wf, header_h, CHROME);
    fill_rect(buf, bw, bh, 0.0, header_h - 1.0, wf, 1.0, BORDER);

    // Segmented control (left)
    let seg_x = pad;
    let seg_y = 12.0 * s;
    let seg_h = 34.0 * s;
    let seg_w_each = 108.0 * s;
    let seg_total_w = seg_w_each * 3.0 + 6.0 * s;
    fill_round_rect(
        buf,
        bw,
        bh,
        seg_x,
        seg_y,
        seg_total_w,
        seg_h,
        9.0 * s,
        SEG_TRACK,
        1.0,
    );
    stroke_round_rect(
        buf,
        bw,
        bh,
        seg_x,
        seg_y,
        seg_total_w,
        seg_h,
        9.0 * s,
        1.0,
        BORDER,
        0.9,
    );

    hits.tab_apps = HitRect {
        x: seg_x + 3.0 * s,
        y: seg_y + 3.0 * s,
        w: seg_w_each,
        h: seg_h - 6.0 * s,
    };
    hits.tab_perf = HitRect {
        x: seg_x + 3.0 * s + seg_w_each,
        y: seg_y + 3.0 * s,
        w: seg_w_each,
        h: seg_h - 6.0 * s,
    };
    hits.tab_all = HitRect {
        x: seg_x + 3.0 * s + seg_w_each * 2.0,
        y: seg_y + 3.0 * s,
        w: seg_w_each,
        h: seg_h - 6.0 * s,
    };

    // Animated sliding pill!
    let pill_x = seg_x + 3.0 * s + ui.tab_anim * seg_w_each;
    fill_round_rect(
        buf,
        bw,
        bh,
        pill_x,
        seg_y + 3.0 * s,
        seg_w_each,
        seg_h - 6.0 * s,
        7.0 * s,
        SEG_PILL,
        1.0,
    );
    stroke_round_rect(
        buf,
        bw,
        bh,
        pill_x,
        seg_y + 3.0 * s,
        seg_w_each,
        seg_h - 6.0 * s,
        7.0 * s,
        1.0,
        BORDER_BRIGHT,
        0.8,
    );

    for (rect, label, active) in [
        (hits.tab_apps, "Uygulamalar", ui.tab == Tab::Apps),
        (hits.tab_perf, "Performans", ui.tab == Tab::Performance),
        (hits.tab_all, "Tüm Süreçler", ui.tab == Tab::AllProcs),
    ] {
        let fsz = 12.5 * s;
        let tw = fonts.measure_text(label, fsz, active);
        fonts.draw_text(
            buf,
            bw,
            bh,
            label,
            rect.x + (rect.w - tw) * 0.5,
            rect.y + (rect.h - fsz) * 0.5 - 1.0 * s,
            fsz,
            if active { TEXT } else { TEXT_DIM },
            active,
            None,
        );
    }

    // Prominent red "Durdur" button at top right!
    let stop_w = 104.0 * s;
    let stop_h = 34.0 * s;
    let stop_x = wf - pad - stop_w;
    let stop_y = 12.0 * s;
    let has_sel = !matches!(ui.selection, Selection::None);
    hits.btn_stop = HitRect {
        x: stop_x,
        y: stop_y,
        w: stop_w,
        h: stop_h,
    };

    let stop_bg = if has_sel {
        lerp_color(DANGER, DANGER_HOVER, ui.stop_hover)
    } else {
        0x222633
    };
    fill_round_rect(
        buf,
        bw,
        bh,
        stop_x,
        stop_y,
        stop_w,
        stop_h,
        9.0 * s,
        stop_bg,
        1.0,
    );
    if !has_sel {
        stroke_round_rect(
            buf,
            bw,
            bh,
            stop_x,
            stop_y,
            stop_w,
            stop_h,
            9.0 * s,
            1.0,
            BORDER,
            0.8,
        );
    }
    let stop_label = "⏹  Durdur";
    let stop_fsz = 13.0 * s;
    let stw = fonts.measure_text(stop_label, stop_fsz, true);
    fonts.draw_text(
        buf,
        bw,
        bh,
        stop_label,
        stop_x + (stop_w - stw) * 0.5,
        stop_y + (stop_h - stop_fsz) * 0.5 - 1.0 * s,
        stop_fsz,
        if has_sel { 0xFFFFFF } else { TEXT_MUTED },
        true,
        None,
    );

    // Search pill (left of Durdur)
    let avail_search = (stop_x - (seg_x + seg_total_w) - 24.0 * s).max(110.0 * s);
    let search_w = (230.0 * s).min(avail_search);
    let search_rect = HitRect {
        x: stop_x - 10.0 * s - search_w,
        y: 12.0 * s,
        w: search_w,
        h: 34.0 * s,
    };
    if search_rect.x > seg_x + seg_total_w + 8.0 * s {
        hits.search_box = search_rect;
        fill_round_rect(
            buf,
            bw,
            bh,
            search_rect.x,
            search_rect.y,
            search_rect.w,
            search_rect.h,
            9.0 * s,
            SEG_TRACK,
            1.0,
        );
        stroke_round_rect(
            buf,
            bw,
            bh,
            search_rect.x,
            search_rect.y,
            search_rect.w,
            search_rect.h,
            9.0 * s,
            if ui.search_focused { 1.5 } else { 1.0 },
            if ui.search_focused { ACCENT } else { BORDER },
            1.0,
        );
        let sfsz = 12.5 * s;
        let stext = if ui.search.is_empty() {
            "Ara..."
        } else {
            ui.search.as_str()
        };
        fonts.draw_text(
            buf,
            bw,
            bh,
            stext,
            search_rect.x + 12.0 * s,
            search_rect.y + (search_rect.h - sfsz) * 0.5 - 1.0 * s,
            sfsz,
            if ui.search.is_empty() {
                TEXT_MUTED
            } else {
                TEXT
            },
            false,
            Some(search_rect.w - 34.0 * s),
        );
        if !ui.search.is_empty() {
            let clr = HitRect {
                x: search_rect.x + search_rect.w - 26.0 * s,
                y: search_rect.y,
                w: 26.0 * s,
                h: search_rect.h,
            };
            hits.search_clear = clr;
            fonts.draw_text(
                buf,
                bw,
                bh,
                "×",
                clr.x + 8.0 * s,
                clr.y + (clr.h - 15.0 * s) * 0.5 - 1.0 * s,
                15.0 * s,
                if clr.contains(ui.hover_x, ui.hover_y) {
                    TEXT
                } else {
                    TEXT_DIM
                },
                true,
                None,
            );
        }
    }

    // Main content
    let body_y = header_h;
    let body_h = (hf - header_h - footer_h).max(60.0);
    let fade_u8 = (ui.content_fade.clamp(0.0, 1.0) * 255.0) as u8;

    match ui.tab {
        Tab::Apps => render_apps(
            buf, bw, bh, wf, body_y, body_h, s, fade_u8, mon, ui, fonts, &mut hits,
        ),
        Tab::Performance => render_performance(buf, bw, bh, wf, body_y, body_h, s, mon, ui, fonts),
        Tab::AllProcs => render_all_procs(
            buf, bw, bh, wf, body_y, body_h, s, fade_u8, mon, ui, fonts, &mut hits,
        ),
    }

    // Slim macOS status footer
    let fy = hf - footer_h;
    fill_rect(buf, bw, bh, 0.0, fy, wf, footer_h, CHROME);
    fill_rect(buf, bw, bh, 0.0, fy, wf, 1.0, BORDER);

    let cpu_t = mon
        .cpu_temp_c
        .map(|t| format!(" {t:.0}°C"))
        .unwrap_or_default();
    let gpu_s = if mon.gpu_available {
        let gt = mon
            .gpu_temp_c
            .map(|t| format!(" {t:.0}°C"))
            .unwrap_or_default();
        format!("   •   GPU {:.0}%{}", mon.gpu_pct, gt)
    } else {
        String::new()
    };
    let mem_pct = (mon.mem_used as f64 / mon.mem_total as f64 * 100.0) as u32;
    let left_info = format!(
        "CPU {:>4.1}%{}   •   RAM {} / {} ({}%){}",
        mon.cpu_pct,
        cpu_t,
        fmt_bytes(mon.mem_used),
        fmt_bytes(mon.mem_total),
        mem_pct,
        gpu_s
    );
    let ffsz = 11.5 * s;
    fonts.draw_text(
        buf,
        bw,
        bh,
        &left_info,
        pad,
        fy + (footer_h - ffsz) * 0.5 - 1.0 * s,
        ffsz,
        TEXT_DIM,
        false,
        Some(wf * 0.65),
    );

    let hint = "Delete / Durdur → Kökten kapat   •   Esc → Çık";
    let hw = fonts.measure_text(hint, ffsz, false);
    if wf - pad - hw > wf * 0.55 {
        fonts.draw_text(
            buf,
            bw,
            bh,
            hint,
            wf - pad - hw,
            fy + (footer_h - ffsz) * 0.5 - 1.0 * s,
            ffsz,
            TEXT_MUTED,
            false,
            None,
        );
    }

    // Floating macOS toast pill (fade in/out + slight slide up)
    if let Some((ref msg, is_err)) = ui.toast
        && ui.toast_alpha > 0.02
    {
        let tfsz = 12.5 * s;
        let tw = fonts.measure_text(msg, tfsz, true);
        let pw = (tw + 32.0 * s).min(wf - 40.0 * s);
        let ph = 34.0 * s;
        let px = (wf - pw) * 0.5;
        let slide = (1.0 - ui.toast_alpha) * 10.0 * s;
        let py = fy - ph - 14.0 * s + slide;
        let tbg = if is_err { 0x3A1618 } else { 0x132B22 };
        let tborder = if is_err { DANGER } else { ACCENT_GPU };
        let tcol = if is_err { 0xFF8A83 } else { 0x7AE59A };
        fill_round_rect(
            buf,
            bw,
            bh,
            px,
            py,
            pw,
            ph,
            ph * 0.5,
            tbg,
            0.96 * ui.toast_alpha,
        );
        stroke_round_rect(
            buf,
            bw,
            bh,
            px,
            py,
            pw,
            ph,
            ph * 0.5,
            1.0,
            tborder,
            0.85 * ui.toast_alpha,
        );
        fonts.draw_text_alpha(
            buf,
            bw,
            bh,
            msg,
            px + 16.0 * s,
            py + (ph - tfsz) * 0.5 - 1.0 * s,
            tfsz,
            tcol,
            (ui.toast_alpha * 255.0) as u8,
            true,
            Some(pw - 32.0 * s),
        );
    }

    ui.hits = hits;
}

#[allow(clippy::too_many_arguments)]
fn render_apps(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    width: f32,
    body_y: f32,
    body_h: f32,
    s: f32,
    fade_u8: u8,
    mon: &SysMon,
    ui: &mut UiState,
    fonts: &mut FontAtlas,
    hits: &mut LayoutHits,
) {
    let pad = 16.0 * s;
    let col_h = 30.0 * s;
    let row_h = 54.0 * s;
    let row_gap = 6.0 * s;
    let row_stride = row_h + row_gap;
    hits.row_height = row_stride;

    let sb_w = 6.0 * s;
    let inner_x = pad;
    let inner_w = width - pad * 2.0 - sb_w - 6.0 * s;
    let w_cpu = 112.0 * s;
    let w_mem = 148.0 * s;
    let w_name = (inner_w - w_cpu - w_mem).max(160.0 * s);

    let x_name = inner_x;
    let x_cpu = x_name + w_name;
    let x_mem = x_cpu + w_cpu;

    hits.col_name = HitRect {
        x: x_name,
        y: body_y,
        w: w_name,
        h: col_h,
    };
    hits.col_cpu = HitRect {
        x: x_cpu,
        y: body_y,
        w: w_cpu,
        h: col_h,
    };
    hits.col_mem = HitRect {
        x: x_mem,
        y: body_y,
        w: w_mem,
        h: col_h,
    };

    // Minimalist column headers
    let hfsz = 11.5 * s;
    for (col, rect, title, align_right) in [
        (SortCol::Name, hits.col_name, "Uygulama", false),
        (SortCol::Cpu, hits.col_cpu, "CPU", true),
        (SortCol::Mem, hits.col_mem, "Bellek (RAM)", true),
    ] {
        let arrow = if ui.sort_col == col {
            if ui.sort_desc { " ↓" } else { " ↑" }
        } else {
            ""
        };
        let label = format!("{title}{arrow}");
        let tw = fonts.measure_text(&label, hfsz, ui.sort_col == col);
        let lx = if align_right {
            rect.x + rect.w - tw - 14.0 * s
        } else {
            rect.x + 14.0 * s
        };
        fonts.draw_text(
            buf,
            bw,
            bh,
            &label,
            lx,
            rect.y + (rect.h - hfsz) * 0.5,
            hfsz,
            if ui.sort_col == col {
                ACCENT
            } else {
                TEXT_MUTED
            },
            ui.sort_col == col,
            None,
        );
    }

    let list_y = body_y + col_h + 2.0 * s;
    let list_h = (body_h - col_h - 6.0 * s).max(10.0);
    hits.list_area = HitRect {
        x: 0.0,
        y: list_y,
        w: width,
        h: list_h,
    };

    let list = filtered_sorted_apps(mon, ui);
    if list.is_empty() {
        let msg = if ui.search.is_empty() {
            "Açık ana uygulama bulunamadı"
        } else {
            "Aramayla eşleşen uygulama yok"
        };
        let mfsz = 14.0 * s;
        let tw = fonts.measure_text(msg, mfsz, false);
        fonts.draw_text(
            buf,
            bw,
            bh,
            msg,
            (width - tw) * 0.5,
            list_y + 60.0 * s,
            mfsz,
            TEXT_MUTED,
            false,
            None,
        );
        return;
    }

    let total_h = list.len() as f32 * row_stride;
    let max_scroll = (total_h - list_h).max(0.0);
    ui.target_scroll_px = ui.target_scroll_px.clamp(0.0, max_scroll);
    ui.scroll_px = ui.scroll_px.clamp(0.0, max_scroll);

    let first_idx = (ui.scroll_px / row_stride).floor() as usize;
    let visible_count = (list_h / row_stride).ceil() as usize + 2;
    let fade_f = ui.content_fade.clamp(0.0, 1.0);

    for i in 0..visible_count {
        let idx = first_idx + i;
        if idx >= list.len() {
            break;
        }
        let app = &list[idx];
        let ry = list_y + idx as f32 * row_stride - ui.scroll_px;
        if ry + row_h < list_y || ry > list_y + list_h {
            continue;
        }
        let selected = matches!(&ui.selection, Selection::App(k) if k == &app.key);
        let h_alpha = ui.row_hover_alpha.get(&app.key).copied().unwrap_or(0.0);

        let bg = if selected {
            lerp_color(CARD_SEL, 0x1E3659, h_alpha * 0.6)
        } else {
            lerp_color(CARD, CARD_HOVER, h_alpha)
        };
        let border_col = if selected {
            ACCENT
        } else {
            lerp_color(BORDER, BORDER_BRIGHT, h_alpha)
        };

        let row_rect = HitRect {
            x: inner_x,
            y: ry.max(list_y),
            w: inner_w,
            h: (ry + row_h).min(list_y + list_h) - ry.max(list_y),
        };
        if ry >= list_y - 1.0 && ry + row_h <= list_y + list_h + 1.0 {
            fill_round_rect(
                buf,
                bw,
                bh,
                inner_x,
                ry,
                inner_w,
                row_h,
                11.0 * s,
                bg,
                fade_f,
            );
            stroke_round_rect(
                buf,
                bw,
                bh,
                inner_x,
                ry,
                inner_w,
                row_h,
                11.0 * s,
                if selected { 1.4 } else { 1.0 },
                border_col,
                if selected {
                    0.9 * fade_f
                } else {
                    0.75 * fade_f
                },
            );

            // Left colored app badge
            let badge_sz = 34.0 * s;
            let bx = inner_x + 12.0 * s;
            let by = ry + (row_h - badge_sz) * 0.5;
            fill_round_rect(
                buf,
                bw,
                bh,
                bx,
                by,
                badge_sz,
                badge_sz,
                9.0 * s,
                app.color,
                0.20 * fade_f,
            );
            stroke_round_rect(
                buf,
                bw,
                bh,
                bx,
                by,
                badge_sz,
                badge_sz,
                9.0 * s,
                1.0,
                app.color,
                0.55 * fade_f,
            );
            let mfsz = 12.5 * s;
            let mw = fonts.measure_text(&app.monogram, mfsz, true);
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &app.monogram,
                bx + (badge_sz - mw) * 0.5,
                by + (badge_sz - mfsz) * 0.5 - 1.0 * s,
                mfsz,
                app.color,
                fade_u8,
                true,
                None,
            );

            // Name & subtitle
            let tx = bx + badge_sz + 12.0 * s;
            let name_fsz = 14.5 * s;
            let sub_fsz = 11.0 * s;
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &app.name,
                tx,
                ry + 10.0 * s,
                name_fsz,
                TEXT,
                fade_u8,
                true,
                Some((w_name - 70.0 * s).max(60.0)),
            );
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &app.subtitle,
                tx,
                ry + 30.0 * s,
                sub_fsz,
                TEXT_DIM,
                fade_u8,
                false,
                Some((w_name - 70.0 * s).max(60.0)),
            );

            // CPU pill + bar
            let cpu_text = format!("{:.1}%", app.cpu_pct);
            let cpu_fsz = 13.0 * s;
            let ctw = fonts.measure_text(&cpu_text, cpu_fsz, app.cpu_pct >= 15.0);
            let cpu_col = if app.cpu_pct >= 25.0 {
                ACCENT
            } else if app.cpu_pct >= 1.0 {
                TEXT
            } else {
                TEXT_DIM
            };
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &cpu_text,
                x_cpu + w_cpu - ctw - 14.0 * s,
                ry + 12.0 * s,
                cpu_fsz,
                cpu_col,
                fade_u8,
                app.cpu_pct >= 15.0,
                None,
            );
            let bar_w = w_cpu - 28.0 * s;
            let bar_x = x_cpu + 14.0 * s;
            let bar_y = ry + 34.0 * s;
            fill_round_rect(
                buf,
                bw,
                bh,
                bar_x,
                bar_y,
                bar_w,
                4.0 * s,
                2.0 * s,
                0x252B3B,
                0.9 * fade_f,
            );
            let cpu_frac = (app.cpu_pct / 100.0).clamp(0.0, 1.0);
            if cpu_frac > 0.01 {
                fill_round_rect(
                    buf,
                    bw,
                    bh,
                    bar_x,
                    bar_y,
                    (bar_w * cpu_frac).max(4.0 * s),
                    4.0 * s,
                    2.0 * s,
                    ACCENT,
                    fade_f,
                );
            }

            // RAM value + bar
            let mem_text = fmt_bytes(app.rss_bytes);
            let mtw = fonts.measure_text(&mem_text, 13.5 * s, true);
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &mem_text,
                x_mem + w_mem - mtw - 14.0 * s,
                ry + 12.0 * s,
                13.5 * s,
                TEXT,
                fade_u8,
                true,
                None,
            );
            let mbar_w = w_mem - 28.0 * s;
            let mbar_x = x_mem + 14.0 * s;
            fill_round_rect(
                buf,
                bw,
                bh,
                mbar_x,
                bar_y,
                mbar_w,
                4.0 * s,
                2.0 * s,
                0x252B3B,
                0.9 * fade_f,
            );
            let mem_frac =
                (app.rss_bytes as f64 / mon.mem_total as f64 * 3.0).clamp(0.0, 1.0) as f32;
            if mem_frac > 0.01 {
                fill_round_rect(
                    buf,
                    bw,
                    bh,
                    mbar_x,
                    bar_y,
                    (mbar_w * mem_frac).max(4.0 * s),
                    4.0 * s,
                    2.0 * s,
                    ACCENT_RAM,
                    fade_f,
                );
            }

            hits.visible_apps.push((row_rect, app.key.clone()));
        }
    }

    // Sleek rounded scrollbar
    if max_scroll > 0.0 {
        let sx = width - pad * 0.5 - sb_w * 0.5;
        let thumb_h = ((list_h / total_h) * list_h).max(32.0 * s);
        let thumb_y = list_y + (ui.scroll_px / max_scroll) * (list_h - thumb_h);
        fill_round_rect(
            buf,
            bw,
            bh,
            sx,
            thumb_y,
            sb_w,
            thumb_h,
            sb_w * 0.5,
            0x3A4359,
            0.85,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_all_procs(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    width: f32,
    body_y: f32,
    body_h: f32,
    s: f32,
    fade_u8: u8,
    mon: &SysMon,
    ui: &mut UiState,
    fonts: &mut FontAtlas,
    hits: &mut LayoutHits,
) {
    let pad = 16.0 * s;
    let col_h = 30.0 * s;
    let row_h = 32.0 * s;
    hits.row_height = row_h;

    let sb_w = 6.0 * s;
    let table_x = pad;
    let table_w = width - pad * 2.0 - sb_w - 6.0 * s;
    let w_pid = 78.0 * s;
    let w_cpu = 92.0 * s;
    let w_mem = 112.0 * s;
    let w_state = 96.0 * s;
    let w_name = (table_w - w_pid - w_cpu - w_mem - w_state).max(140.0 * s);

    let x_name = table_x;
    let x_pid = x_name + w_name;
    let x_cpu = x_pid + w_pid;
    let x_mem = x_cpu + w_cpu;
    let x_state = x_mem + w_mem;

    hits.col_name = HitRect {
        x: x_name,
        y: body_y,
        w: w_name,
        h: col_h,
    };
    hits.col_pid = HitRect {
        x: x_pid,
        y: body_y,
        w: w_pid,
        h: col_h,
    };
    hits.col_cpu = HitRect {
        x: x_cpu,
        y: body_y,
        w: w_cpu,
        h: col_h,
    };
    hits.col_mem = HitRect {
        x: x_mem,
        y: body_y,
        w: w_mem,
        h: col_h,
    };
    hits.col_state = HitRect {
        x: x_state,
        y: body_y,
        w: w_state,
        h: col_h,
    };

    let hfsz = 11.5 * s;
    for (col, rect, title) in [
        (SortCol::Name, hits.col_name, "Süreç"),
        (SortCol::Pid, hits.col_pid, "PID"),
        (SortCol::Cpu, hits.col_cpu, "CPU %"),
        (SortCol::Mem, hits.col_mem, "RAM"),
        (SortCol::State, hits.col_state, "Durum"),
    ] {
        let arrow = if ui.sort_col == col {
            if ui.sort_desc { " ↓" } else { " ↑" }
        } else {
            ""
        };
        let label = format!("{title}{arrow}");
        fonts.draw_text(
            buf,
            bw,
            bh,
            &label,
            rect.x + 10.0 * s,
            rect.y + (rect.h - hfsz) * 0.5,
            hfsz,
            if ui.sort_col == col {
                ACCENT
            } else {
                TEXT_MUTED
            },
            ui.sort_col == col,
            Some(rect.w - 12.0 * s),
        );
    }

    let list_y = body_y + col_h + 2.0 * s;
    let list_h = (body_h - col_h - 6.0 * s).max(10.0);
    hits.list_area = HitRect {
        x: 0.0,
        y: list_y,
        w: width,
        h: list_h,
    };

    let list = filtered_sorted_procs(mon, ui);
    let total_h = list.len() as f32 * row_h;
    let max_scroll = (total_h - list_h).max(0.0);
    ui.target_scroll_px = ui.target_scroll_px.clamp(0.0, max_scroll);
    ui.scroll_px = ui.scroll_px.clamp(0.0, max_scroll);

    let first_idx = (ui.scroll_px / row_h).floor() as usize;
    let visible_count = (list_h / row_h).ceil() as usize + 2;
    let rfsz = 12.5 * s;
    let fade_f = ui.content_fade.clamp(0.0, 1.0);

    for i in 0..visible_count {
        let idx = first_idx + i;
        if idx >= list.len() {
            break;
        }
        let p = &list[idx];
        let ry = list_y + idx as f32 * row_h - ui.scroll_px;
        if ry + row_h < list_y || ry > list_y + list_h {
            continue;
        }
        let selected = matches!(ui.selection, Selection::Pid(pid) if pid == p.pid);
        let h_alpha = ui
            .row_hover_alpha
            .get(&format!("p:{}", p.pid))
            .copied()
            .unwrap_or(0.0);

        let base_bg = if idx % 2 == 1 { CARD_ALT } else { BG };
        let rbg = if selected {
            CARD_SEL
        } else {
            lerp_color(base_bg, CARD_HOVER, h_alpha)
        };
        let row_rect = HitRect {
            x: table_x,
            y: ry.max(list_y),
            w: table_w,
            h: (ry + row_h).min(list_y + list_h) - ry.max(list_y),
        };

        if ry >= list_y - 1.0 && ry + row_h <= list_y + list_h + 1.0 {
            fill_round_rect(
                buf,
                bw,
                bh,
                table_x,
                ry + 1.0,
                table_w,
                row_h - 2.0,
                7.0 * s,
                rbg,
                fade_f,
            );
            if selected {
                fill_round_rect(
                    buf,
                    bw,
                    bh,
                    table_x,
                    ry + 4.0 * s,
                    3.0 * s,
                    row_h - 8.0 * s,
                    1.5 * s,
                    ACCENT,
                    fade_f,
                );
            }
            let ty = ry + (row_h - rfsz) * 0.5 - 1.0 * s;
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &p.name,
                x_name + 10.0 * s,
                ty,
                rfsz,
                TEXT,
                fade_u8,
                selected,
                Some(w_name - 16.0 * s),
            );
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &p.pid.to_string(),
                x_pid + 10.0 * s,
                ty,
                rfsz,
                TEXT_DIM,
                fade_u8,
                false,
                Some(w_pid - 14.0 * s),
            );
            let cpu_col = if p.cpu_pct >= 20.0 {
                ACCENT
            } else if p.cpu_pct >= 1.0 {
                TEXT
            } else {
                TEXT_DIM
            };
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &format!("{:.1}%", p.cpu_pct),
                x_cpu + 10.0 * s,
                ty,
                rfsz,
                cpu_col,
                fade_u8,
                p.cpu_pct >= 20.0,
                Some(w_cpu - 14.0 * s),
            );
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                &fmt_bytes(p.rss_bytes),
                x_mem + 10.0 * s,
                ty,
                rfsz,
                TEXT,
                fade_u8,
                false,
                Some(w_mem - 14.0 * s),
            );
            let st_col = match p.state {
                'R' => ACCENT_GPU,
                'Z' => DANGER_HOVER,
                _ => TEXT_MUTED,
            };
            fonts.draw_text_alpha(
                buf,
                bw,
                bh,
                p.state_label(),
                x_state + 10.0 * s,
                ty,
                rfsz,
                st_col,
                fade_u8,
                false,
                Some(w_state - 14.0 * s),
            );
            hits.visible_pids.push((row_rect, p.pid));
        }
    }

    if max_scroll > 0.0 {
        let sx = width - pad * 0.5 - sb_w * 0.5;
        let thumb_h = ((list_h / total_h) * list_h).max(28.0 * s);
        let thumb_y = list_y + (ui.scroll_px / max_scroll) * (list_h - thumb_h);
        fill_round_rect(
            buf,
            bw,
            bh,
            sx,
            thumb_y,
            sb_w,
            thumb_h,
            sb_w * 0.5,
            0x3A4359,
            0.85,
        );
    }
}

#[allow(clippy::too_many_arguments)]
fn render_performance(
    buf: &mut [u32],
    bw: i32,
    bh: i32,
    width: f32,
    body_y: f32,
    body_h: f32,
    s: f32,
    mon: &SysMon,
    ui: &mut UiState,
    fonts: &mut FontAtlas,
) {
    let pad = 16.0 * s;
    let gap = 14.0 * s;
    let cw = ((width - pad * 2.0 - gap) * 0.5).max(160.0);
    let ch = ((body_h - pad * 2.0 - gap) * 0.5).max(120.0);

    let cards = [
        (pad, body_y + pad),
        (pad + cw + gap, body_y + pad),
        (pad, body_y + pad + ch + gap),
        (pad + cw + gap, body_y + pad + ch + gap),
    ];

    for &(cx, cy) in &cards {
        fill_round_rect(buf, bw, bh, cx, cy, cw, ch, 14.0 * s, CARD, 1.0);
        stroke_round_rect(buf, bw, bh, cx, cy, cw, ch, 14.0 * s, 1.0, BORDER, 0.9);
    }

    // Reuse scratch buffer for anti-aliased sparklines (zero per-frame alloc)
    let needed = (bw * bh * 4) as usize;
    if ui.spark_buf.len() != needed {
        ui.spark_buf.resize(needed, 0);
    }
    for (i, &px) in buf.iter().enumerate() {
        let o = i * 4;
        ui.spark_buf[o] = ((px >> 16) & 0xff) as u8;
        ui.spark_buf[o + 1] = ((px >> 8) & 0xff) as u8;
        ui.spark_buf[o + 2] = (px & 0xff) as u8;
        ui.spark_buf[o + 3] = 255;
    }
    if let Some(mut pm) = PixmapMut::from_bytes(&mut ui.spark_buf, bw as u32, bh as u32) {
        let gx_off = 16.0 * s;
        let gy_off = 68.0 * s;
        let gw = (cw - gx_off * 2.0).max(40.0);
        let gh = (ch - gy_off - 36.0 * s).max(40.0);

        draw_sparkline(
            &mut pm,
            cards[0].0 + gx_off,
            cards[0].1 + gy_off,
            gw,
            gh,
            &mon.hist_cpu,
            100.0,
            ACCENT,
        );
        draw_sparkline(
            &mut pm,
            cards[1].0 + gx_off,
            cards[1].1 + gy_off,
            gw,
            gh,
            &mon.hist_mem,
            100.0,
            ACCENT_RAM,
        );
        draw_sparkline(
            &mut pm,
            cards[2].0 + gx_off,
            cards[2].1 + gy_off,
            gw,
            gh,
            &mon.hist_gpu,
            100.0,
            ACCENT_GPU,
        );
        let net_max = mon.hist_net_rx.max_val(mon.hist_net_tx.max_val(100.0)) * 1.15;
        draw_sparkline(
            &mut pm,
            cards[3].0 + gx_off,
            cards[3].1 + gy_off,
            gw,
            gh,
            &mon.hist_net_rx,
            net_max,
            ACCENT_NET,
        );
        draw_sparkline(
            &mut pm,
            cards[3].0 + gx_off,
            cards[3].1 + gy_off,
            gw,
            gh,
            &mon.hist_net_tx,
            net_max,
            ACCENT,
        );
    }
    for (i, px) in buf.iter_mut().enumerate() {
        let o = i * 4;
        *px = ((ui.spark_buf[o] as u32) << 16)
            | ((ui.spark_buf[o + 1] as u32) << 8)
            | (ui.spark_buf[o + 2] as u32);
    }

    let draw_card = |buf: &mut [u32],
                     fonts: &mut FontAtlas,
                     cx: f32,
                     cy: f32,
                     title: &str,
                     big: &str,
                     col: u32,
                     sub: &str,
                     foot: &str| {
        fonts.draw_text(
            buf,
            bw,
            bh,
            title,
            cx + 16.0 * s,
            cy + 14.0 * s,
            13.5 * s,
            TEXT_DIM,
            true,
            Some(cw - 140.0 * s),
        );
        let bw_txt = fonts.measure_text(big, 26.0 * s, true);
        fonts.draw_text(
            buf,
            bw,
            bh,
            big,
            cx + cw - 16.0 * s - bw_txt,
            cy + 11.0 * s,
            26.0 * s,
            col,
            true,
            None,
        );
        fonts.draw_text(
            buf,
            bw,
            bh,
            sub,
            cx + 16.0 * s,
            cy + 40.0 * s,
            11.5 * s,
            TEXT_MUTED,
            false,
            Some(cw - 32.0 * s),
        );
        fonts.draw_text(
            buf,
            bw,
            bh,
            foot,
            cx + 16.0 * s,
            cy + ch - 25.0 * s,
            11.5 * s,
            TEXT_DIM,
            false,
            Some(cw - 32.0 * s),
        );
    };

    let cpu_temp = mon
        .cpu_temp_c
        .map(|t| format!("Sıcaklık: {t:.0}°C"))
        .unwrap_or_else(|| "Sıcaklık: —".into());
    draw_card(
        buf,
        fonts,
        cards[0].0,
        cards[0].1,
        "CPU",
        &format!("{:.1}%", mon.cpu_pct),
        ACCENT,
        &mon.cpu_model,
        &format!(
            "{} çekirdek/thread   •   {:.2} GHz   •   {}",
            mon.cpu_cores, mon.cpu_freq_ghz, cpu_temp
        ),
    );

    let mem_pct = mon.mem_used as f64 / mon.mem_total as f64 * 100.0;
    draw_card(
        buf,
        fonts,
        cards[1].0,
        cards[1].1,
        "Bellek (RAM)",
        &format!("{mem_pct:.0}%"),
        ACCENT_RAM,
        &format!("{} / {}", fmt_bytes(mon.mem_used), fmt_bytes(mon.mem_total)),
        &format!(
            "Kullanılabilir: {}   •   ZRAM: {} / {}",
            fmt_bytes(mon.mem_avail),
            fmt_bytes(mon.swap_used),
            fmt_bytes(mon.swap_total)
        ),
    );

    let gpu_sub = if mon.gpu_available {
        format!(
            "VRAM: {} / {}",
            fmt_bytes(mon.gpu_vram_used),
            fmt_bytes(mon.gpu_vram_total)
        )
    } else {
        "GPU sensörü bulunamadı".into()
    };
    let gpu_foot = if mon.gpu_available {
        mon.gpu_temp_c
            .map(|t| format!("Sıcaklık: {t:.0}°C"))
            .unwrap_or_else(|| "Aktif".into())
    } else {
        "—".into()
    };
    draw_card(
        buf,
        fonts,
        cards[2].0,
        cards[2].1,
        "GPU",
        &format!("{:.0}%", mon.gpu_pct),
        ACCENT_GPU,
        &gpu_sub,
        &gpu_foot,
    );

    let net_name = if mon.net_iface.is_empty() {
        "Ağ".into()
    } else {
        format!("Ağ ({})", mon.net_iface)
    };
    draw_card(
        buf,
        fonts,
        cards[3].0,
        cards[3].1,
        &net_name,
        &fmt_rate(mon.net_rx_bps),
        ACCENT_NET,
        &format!(
            "İndirme: {}   •   Yükleme: {}",
            fmt_rate(mon.net_rx_bps),
            fmt_rate(mon.net_tx_bps)
        ),
        &format!(
            "Disk O/Y: {} / {}",
            fmt_rate(mon.disk_read_bps),
            fmt_rate(mon.disk_write_bps)
        ),
    );
}
