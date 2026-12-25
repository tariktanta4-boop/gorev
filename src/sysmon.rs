use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::PathBuf;
use std::time::Instant;

pub const HISTORY_LEN: usize = 60;

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum SortCol {
    Name,
    Pid,
    Cpu,
    Mem,
    State,
}

#[derive(Clone)]
pub struct ProcInfo {
    pub pid: i32,
    pub ppid: i32,
    pub uid: u32,
    pub name: String,
    pub state: char,
    pub cpu_pct: f32,
    pub rss_bytes: u64,
    pub total_ticks: u64,
    pub cgroup: String,
}

impl ProcInfo {
    pub fn state_label(&self) -> &'static str {
        match self.state {
            'R' => "Çalışıyor",
            'S' => "Aktif",
            'D' => "Disk I/O",
            'Z' => "Zombi",
            'T' | 't' => "Durduruldu",
            'I' => "Boşta",
            _ => "Diğer",
        }
    }
}

#[derive(Clone)]
pub struct AppGroup {
    pub key: String,
    pub name: String,
    pub monogram: String,
    pub color: u32,
    pub pids: Vec<i32>,
    pub main_pid: i32,
    pub cpu_pct: f32,
    pub rss_bytes: u64,
    pub running: bool,
    pub subtitle: String,
}

pub struct History {
    pub data: [f32; HISTORY_LEN],
    pub len: usize,
    pub head: usize,
}

impl History {
    pub fn new() -> Self {
        Self {
            data: [0.0; HISTORY_LEN],
            len: 0,
            head: 0,
        }
    }

    pub fn push(&mut self, val: f32) {
        self.data[self.head] = val;
        self.head = (self.head + 1) % HISTORY_LEN;
        if self.len < HISTORY_LEN {
            self.len += 1;
        }
    }

    pub fn get(&self, idx: usize) -> f32 {
        if self.len < HISTORY_LEN {
            self.data[idx]
        } else {
            self.data[(self.head + idx) % HISTORY_LEN]
        }
    }

    pub fn max_val(&self, min_floor: f32) -> f32 {
        let mut m = min_floor;
        for i in 0..self.len {
            let v = self.get(i);
            if v > m {
                m = v;
            }
        }
        m
    }
}

pub struct SysMon {
    pub cpu_model: String,
    pub cpu_cores: usize,
    pub cpu_pct: f32,
    pub cpu_temp_c: Option<f32>,
    pub cpu_freq_ghz: f32,

    pub mem_total: u64,
    pub mem_used: u64,
    pub mem_avail: u64,
    pub swap_total: u64,
    pub swap_used: u64,

    pub gpu_available: bool,
    pub gpu_pct: f32,
    pub gpu_vram_used: u64,
    pub gpu_vram_total: u64,
    pub gpu_temp_c: Option<f32>,

    pub net_iface: String,
    pub net_rx_bps: f64,
    pub net_tx_bps: f64,
    pub disk_read_bps: f64,
    pub disk_write_bps: f64,

    pub procs: Vec<ProcInfo>,
    pub apps: Vec<AppGroup>,

    pub hist_cpu: History,
    pub hist_mem: History,
    pub hist_gpu: History,
    pub hist_net_rx: History,
    pub hist_net_tx: History,

    my_uid: u32,
    my_pid: i32,
    page_size: u64,
    prev_cpu_total: u64,
    prev_cpu_idle: u64,
    prev_proc_ticks: HashMap<i32, u64>,
    prev_net_rx: u64,
    prev_net_tx: u64,
    prev_disk_read_sec: u64,
    prev_disk_write_sec: u64,
    prev_time: Instant,

    cpu_temp_path: Option<PathBuf>,
    gpu_busy_path: Option<PathBuf>,
    gpu_vram_used_path: Option<PathBuf>,
    gpu_vram_total_path: Option<PathBuf>,
    gpu_temp_path: Option<PathBuf>,
}

// Background daemons / desktop shell plumbing hidden from "Uygulamalar"
const IGNORED_CGROUP_PREFIXES: &[&str] = &[
    "dbus-",
    "plasma-",
    "at-spi",
    "pipewire",
    "wireplumber",
    "xdg-",
    "dconf",
    "obex",
    "gvfs",
    "radicle-",
    "warp-taskbar",
    "acestream-engine",
    "kactivity",
    "kwallet",
    "kscreen",
    "kglobalaccel",
    "kded",
    "ksmserver",
    "kwin",
    "plasmashell",
    "polkit",
    "powerdevil",
    "gmenudbus",
    "xembedsniproxy",
    "kaccess",
    "baloo",
    "flameshot@autostart",
];

const IGNORED_COMMS: &[&str] = &[
    "systemd",
    "(sd-pam)",
    "dbus-broker",
    "dbus-broker-lau",
    "startplasma-way",
    "kwin_wayland",
    "kwin_wayland_wr",
    "ksmserver",
    "kded6",
    "plasmashell",
    "kactivitymanage",
    "gmenudbusmenupr",
    "kaccess",
    "polkit-kde-auth",
    "org_kde_powerde",
    "xembedsniproxy",
    "Xwayland",
    "at-spi-bus-laun",
    "at-spi2-registr",
    "pipewire",
    "pipewire-pulse",
    "wireplumber",
    "xdg-desktop-por",
    "xdg-permission-",
    "xdg-document-po",
    "fusermount3",
    "dconf-service",
    "ksecretd",
    "kwalletd6",
    "xsettingsd",
    "obexd",
    "kioworker",
    "rad",
    "radicle-node",
    "bash",
    "sh",
    "zsh",
    "fish",
    "sudo",
    "sleep",
    "gorev",
];

const BADGE_PALETTE: &[u32] = &[
    0x0A84FF, // Blue
    0x30D158, // Green
    0xBF5AF2, // Purple
    0xFF9F0A, // Orange
    0x5AC8FA, // Cyan
    0xFF375F, // Pink/Rose
    0x64D2FF, // Sky
    0xFFD60A, // Yellow
    0x5E5CE6, // Indigo
];

impl SysMon {
    pub fn new() -> Self {
        let my_uid = unsafe { libc::getuid() };
        let my_pid = unsafe { libc::getpid() };
        let page_size = unsafe { libc::sysconf(libc::_SC_PAGESIZE) }.max(4096) as u64;
        let (cpu_model, cpu_cores) = read_cpu_info();
        let cpu_temp_path = find_hwmon_temp(&["k10temp", "coretemp", "zenpower"]);
        let (gpu_busy_path, gpu_vram_used_path, gpu_vram_total_path, gpu_temp_path) =
            find_gpu_paths();
        let gpu_available = gpu_busy_path.is_some();

        let mut s = Self {
            cpu_model,
            cpu_cores,
            cpu_pct: 0.0,
            cpu_temp_c: None,
            cpu_freq_ghz: 0.0,

            mem_total: 1,
            mem_used: 0,
            mem_avail: 0,
            swap_total: 0,
            swap_used: 0,

            gpu_available,
            gpu_pct: 0.0,
            gpu_vram_used: 0,
            gpu_vram_total: 0,
            gpu_temp_c: None,

            net_iface: String::new(),
            net_rx_bps: 0.0,
            net_tx_bps: 0.0,
            disk_read_bps: 0.0,
            disk_write_bps: 0.0,

            procs: Vec::with_capacity(512),
            apps: Vec::with_capacity(64),

            hist_cpu: History::new(),
            hist_mem: History::new(),
            hist_gpu: History::new(),
            hist_net_rx: History::new(),
            hist_net_tx: History::new(),

            my_uid,
            my_pid,
            page_size,
            prev_cpu_total: 0,
            prev_cpu_idle: 0,
            prev_proc_ticks: HashMap::with_capacity(512),
            prev_net_rx: 0,
            prev_net_tx: 0,
            prev_disk_read_sec: 0,
            prev_disk_write_sec: 0,
            prev_time: Instant::now(),

            cpu_temp_path,
            gpu_busy_path,
            gpu_vram_used_path,
            gpu_vram_total_path,
            gpu_temp_path,
        };
        s.refresh();
        s
    }

    pub fn refresh(&mut self) {
        let now = Instant::now();
        let dt = now.duration_since(self.prev_time).as_secs_f64().max(0.05);
        self.prev_time = now;

        // 1. CPU
        let (cpu_total, cpu_idle) = read_proc_stat();
        let delta_total = cpu_total.saturating_sub(self.prev_cpu_total);
        let delta_idle = cpu_idle.saturating_sub(self.prev_cpu_idle);
        if self.prev_cpu_total > 0 && delta_total > 0 {
            self.cpu_pct = (((delta_total.saturating_sub(delta_idle)) as f64 / delta_total as f64)
                * 100.0)
                .clamp(0.0, 100.0) as f32;
        }
        self.prev_cpu_total = cpu_total;
        self.prev_cpu_idle = cpu_idle;
        self.cpu_temp_c = self.cpu_temp_path.as_ref().and_then(read_temp_c);
        self.cpu_freq_ghz = read_cpu_freq_ghz();

        // 2. Memory
        let (mt, ma, st, sf) = read_meminfo();
        self.mem_total = mt.max(1);
        self.mem_avail = ma;
        self.mem_used = mt.saturating_sub(ma);
        self.swap_total = st;
        self.swap_used = st.saturating_sub(sf);
        let mem_pct = (self.mem_used as f64 / self.mem_total as f64 * 100.0) as f32;

        // 3. GPU
        if let Some(p) = &self.gpu_busy_path {
            self.gpu_pct = read_u64(p).unwrap_or(0).min(100) as f32;
        }
        if let Some(p) = &self.gpu_vram_used_path {
            self.gpu_vram_used = read_u64(p).unwrap_or(0);
        }
        if let Some(p) = &self.gpu_vram_total_path {
            self.gpu_vram_total = read_u64(p).unwrap_or(0);
        }
        self.gpu_temp_c = self.gpu_temp_path.as_ref().and_then(read_temp_c);

        // 4. Network
        let (iface, rx, tx) = read_net_dev();
        if !iface.is_empty() {
            self.net_iface = iface;
        }
        if self.prev_net_rx > 0 || self.prev_net_tx > 0 {
            self.net_rx_bps = rx.saturating_sub(self.prev_net_rx) as f64 / dt;
            self.net_tx_bps = tx.saturating_sub(self.prev_net_tx) as f64 / dt;
        }
        self.prev_net_rx = rx;
        self.prev_net_tx = tx;

        // 5. Disk
        let (rsec, wsec) = read_diskstats();
        if self.prev_disk_read_sec > 0 || self.prev_disk_write_sec > 0 {
            self.disk_read_bps = rsec.saturating_sub(self.prev_disk_read_sec) as f64 * 512.0 / dt;
            self.disk_write_bps = wsec.saturating_sub(self.prev_disk_write_sec) as f64 * 512.0 / dt;
        }
        self.prev_disk_read_sec = rsec;
        self.prev_disk_write_sec = wsec;

        // 6. Processes
        let mut next_ticks = HashMap::with_capacity(self.prev_proc_ticks.len().max(256));
        let mut procs = Vec::with_capacity(self.procs.capacity().max(256));
        if let Ok(entries) = fs::read_dir("/proc") {
            for entry in entries.flatten() {
                let fname = entry.file_name();
                let Some(s) = fname.to_str() else { continue };
                let Ok(pid) = s.parse::<i32>() else { continue };
                if let Some(mut info) = read_proc(pid, self.page_size) {
                    if delta_total > 0
                        && let Some(&prev) = self.prev_proc_ticks.get(&pid)
                    {
                        let dproc = info.total_ticks.saturating_sub(prev);
                        info.cpu_pct =
                            ((dproc as f64 / delta_total as f64) * self.cpu_cores as f64 * 100.0)
                                .clamp(0.0, self.cpu_cores as f64 * 100.0)
                                as f32;
                    }
                    next_ticks.insert(pid, info.total_ticks);
                    procs.push(info);
                }
            }
        }
        self.prev_proc_ticks = next_ticks;

        // 7. Build clean grouped main applications list
        self.apps = build_app_groups(&procs, self.my_uid, self.my_pid);
        self.procs = procs;

        // 8. Histories
        self.hist_cpu.push(self.cpu_pct);
        self.hist_mem.push(mem_pct);
        self.hist_gpu.push(self.gpu_pct);
        self.hist_net_rx.push((self.net_rx_bps / 1024.0) as f32);
        self.hist_net_tx.push((self.net_tx_bps / 1024.0) as f32);
    }

    /// Force-kills (SIGKILL) all PIDs belonging to an app or process immediately.
    pub fn kill_pids(&self, pids: &[i32]) -> Result<usize, String> {
        let mut killed = 0usize;
        let mut last_err = None;
        for &pid in pids {
            if pid <= 1 || pid == self.my_pid {
                continue;
            }
            let rc = unsafe { libc::kill(pid, libc::SIGKILL) };
            if rc == 0 {
                killed += 1;
            } else {
                let err = std::io::Error::last_os_error();
                if err.raw_os_error() != Some(libc::ESRCH) {
                    last_err = Some(match err.raw_os_error() {
                        Some(libc::EPERM) => "Yetki yok (root gerekli)".to_string(),
                        _ => err.to_string(),
                    });
                }
            }
        }
        if killed > 0 {
            Ok(killed)
        } else if let Some(e) = last_err {
            Err(e)
        } else {
            Err("Süreç zaten kapanmış".to_string())
        }
    }
}

fn unescape_systemd_name(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let bytes = s.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\\'
            && i + 3 < bytes.len()
            && bytes[i + 1] == b'x'
            && let Ok(hex) = std::str::from_utf8(&bytes[i + 2..i + 4])
            && let Ok(val) = u8::from_str_radix(hex, 16)
        {
            out.push(val as char);
            i += 4;
            continue;
        }
        out.push(bytes[i] as char);
        i += 1;
    }
    out
}

fn extract_app_key_from_cgroup(cg: &str) -> Option<String> {
    let idx = cg.find("/app.slice/")?;
    let rest = &cg[idx + "/app.slice/".len()..];
    // Must start with app-
    let part = rest.split('/').next()?;
    let stripped = part.strip_prefix("app-")?;
    let unesc = unescape_systemd_name(stripped);
    // Strip .slice / .service / .scope suffix and trailing -<pid> or @<uuid>
    let lower = unesc.to_lowercase();
    for ign in IGNORED_CGROUP_PREFIXES {
        if lower.starts_with(ign) {
            return None;
        }
    }
    let base = unesc
        .strip_suffix(".slice")
        .or_else(|| unesc.strip_suffix(".service"))
        .or_else(|| unesc.strip_suffix(".scope"))
        .unwrap_or(&unesc);
    let base = base.split('@').next().unwrap_or(base);
    // Strip trailing -12345 (instance pid)
    let base = if let Some((head, tail)) = base.rsplit_once('-') {
        if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) {
            head
        } else {
            base
        }
    } else {
        base
    };
    if base.is_empty() {
        return None;
    }
    Some(canonical_app_key(base))
}

fn canonical_app_key(raw: &str) -> String {
    let l = raw.to_lowercase();
    if l.contains("chrome") {
        "google-chrome".into()
    } else if l.contains("antigravity") {
        "antigravity".into()
    } else if l.contains("opencode") {
        "opencode".into()
    } else if l.contains("steam") {
        "steam".into()
    } else if l.contains("rustcord") {
        "rustcord".into()
    } else if l.contains("zapfast") {
        "zapfast".into()
    } else if l.contains("vlc") || l.contains("ace-vlc") {
        "vlc".into()
    } else if l.contains("wezterm") {
        "wezterm".into()
    } else if l.contains("dolphin") {
        "dolphin".into()
    } else if l.contains("pengvin") {
        "pengvin".into()
    } else if l.contains("firefox") {
        "firefox".into()
    } else if l.contains("brave") {
        "brave".into()
    } else if l.contains("discord") {
        "discord".into()
    } else if l.contains("spotify") {
        "spotify".into()
    } else if l.contains("obs") {
        "obs".into()
    } else if l.contains("missioncenter") {
        "missioncenter".into()
    } else if l.contains("systemsettings") {
        "systemsettings".into()
    } else if l.contains("code") && (l == "code" || l.contains("vscode")) {
        "vscode".into()
    } else if l.contains("gimp") {
        "gimp".into()
    } else if l.contains("blender") {
        "blender".into()
    } else if l.contains("telegram") {
        "telegram".into()
    } else if l.contains("flameshot") {
        "flameshot".into()
    } else {
        // Strip reverse-DNS prefixes like org.kde.xxx -> xxx
        let cleaned = l
            .strip_prefix("org.kde.")
            .or_else(|| l.strip_prefix("com.google."))
            .or_else(|| l.strip_prefix("org."))
            .or_else(|| l.strip_prefix("com."))
            .or_else(|| l.strip_prefix("io."))
            .unwrap_or(&l);
        cleaned.to_string()
    }
}

fn friendly_app_name(key: &str, fallback_comm: &str) -> (String, u32) {
    let (name, color) = match key {
        "google-chrome" => ("Google Chrome", 0x0A84FF),
        "antigravity" => ("Antigravity", 0x5E5CE6),
        "opencode" => ("OpenCode", 0x64D2FF),
        "steam" => ("Steam", 0x2B7DE9),
        "rustcord" => ("RustCord", 0xFF7A2F),
        "zapfast" => ("ZapFast", 0x30D158),
        "vlc" => ("Ace Stream / VLC", 0xFF9F0A),
        "wezterm" => ("WezTerm", 0x5AC8FA),
        "dolphin" => ("Dosyalar (Dolphin)", 0x3DAEE9),
        "pengvin" => ("PengVIn", 0xBF5AF2),
        "firefox" => ("Firefox", 0xFF6B2B),
        "brave" => ("Brave", 0xFF5722),
        "discord" => ("Discord", 0x5865F2),
        "spotify" => ("Spotify", 0x1DB954),
        "obs" => ("OBS Studio", 0x5E5CE6),
        "vscode" => ("VS Code", 0x0A84FF),
        "missioncenter" => ("Görev Merkezi", 0xFF9F0A),
        "systemsettings" => ("Sistem Ayarları", 0x8E99AD),
        "telegram" => ("Telegram", 0x2AABEE),
        "flameshot" => ("Flameshot", 0xFF375F),
        "gimp" => ("GIMP", 0x9B846B),
        "blender" => ("Blender", 0xF5792A),
        _ => {
            let mut chars = fallback_comm.chars();
            let pretty = match chars.next() {
                Some(first) => first.to_uppercase().collect::<String>() + chars.as_str(),
                None => key.to_string(),
            };
            let h = key.bytes().fold(0usize, |acc, b| {
                acc.wrapping_mul(31).wrapping_add(b as usize)
            });
            return (pretty, BADGE_PALETTE[h % BADGE_PALETTE.len()]);
        }
    };
    (name.to_string(), color)
}

fn make_monogram(name: &str) -> String {
    let words: Vec<&str> = name.split_whitespace().filter(|w| !w.is_empty()).collect();
    if words.len() >= 2 {
        let a = words[0].chars().next().unwrap_or('A');
        let b = words[1].chars().next().unwrap_or(' ');
        format!("{}{}", a.to_uppercase(), b.to_uppercase())
    } else {
        let mut it = name.chars();
        let a = it.next().unwrap_or('A');
        let b = it.next().unwrap_or(' ');
        format!("{}{}", a.to_uppercase(), b).trim().to_string()
    }
}

fn is_ignored_comm(comm: &str) -> bool {
    IGNORED_COMMS.contains(&comm)
        || comm.starts_with("kworker")
        || comm.starts_with("srt-")
        || comm.starts_with("pv-adverb")
}

fn build_app_groups(procs: &[ProcInfo], my_uid: u32, my_pid: i32) -> Vec<AppGroup> {
    struct Acc {
        name_hint: String,
        pids: Vec<i32>,
        main_pid: i32,
        main_rss: u64,
        cpu_pct: f32,
        rss_bytes: u64,
        running: bool,
    }

    let mut groups: HashMap<String, Acc> = HashMap::new();
    let mut seen_pids: HashSet<i32> = HashSet::new();

    for p in procs {
        // Only user processes, skip kernel threads & self & background daemons
        if p.uid != my_uid || p.pid == my_pid || p.ppid == 2 || p.pid <= 2 {
            continue;
        }
        if is_ignored_comm(&p.name) {
            continue;
        }
        // Must have a meaningful app cgroup scope OR be a recognizable user GUI app
        let key_opt = extract_app_key_from_cgroup(&p.cgroup).or_else(|| {
            // Check well-known app names even if launched directly from terminal
            let l = p.name.to_lowercase();
            let known = [
                "chrome",
                "firefox",
                "brave",
                "steam",
                "rustcord",
                "zapfast",
                "vlc",
                "wezterm",
                "dolphin",
                "opencode",
                "antigravity",
                "pengvin",
                "spotify",
                "discord",
                "obs",
                "telegram",
                "gimp",
                "blender",
                "missioncenter",
                "systemsettings",
            ];
            if known.iter().any(|k| l.contains(k)) && p.rss_bytes >= 5 * 1024 * 1024 {
                Some(canonical_app_key(&p.name))
            } else {
                None
            }
        });

        let Some(key) = key_opt else { continue };
        // Extra safety: ignore internal helper-only entries with tiny memory
        if key == "flameshot" || key == "gorev" {
            continue;
        }
        if !seen_pids.insert(p.pid) {
            continue;
        }

        let acc = groups.entry(key).or_insert_with(|| Acc {
            name_hint: p.name.clone(),
            pids: Vec::new(),
            main_pid: p.pid,
            main_rss: 0,
            cpu_pct: 0.0,
            rss_bytes: 0,
            running: false,
        });
        acc.pids.push(p.pid);
        acc.cpu_pct += p.cpu_pct;
        acc.rss_bytes = acc.rss_bytes.saturating_add(p.rss_bytes);
        if p.state == 'R' {
            acc.running = true;
        }
        if p.rss_bytes > acc.main_rss {
            acc.main_rss = p.rss_bytes;
            acc.main_pid = p.pid;
            acc.name_hint = p.name.clone();
        }
    }

    groups
        .into_iter()
        .filter(|(_, acc)| acc.rss_bytes >= 4 * 1024 * 1024)
        .map(|(key, acc)| {
            let (name, color) = friendly_app_name(&key, &acc.name_hint);
            let monogram = make_monogram(&name);
            let count = acc.pids.len();
            let subtitle = if count > 1 {
                format!("{count} işlem  •  PID {}", acc.main_pid)
            } else {
                format!(
                    "PID {}  •  {}",
                    acc.main_pid,
                    if acc.running {
                        "Çalışıyor"
                    } else {
                        "Aktif"
                    }
                )
            };
            AppGroup {
                key,
                name,
                monogram,
                color,
                pids: acc.pids,
                main_pid: acc.main_pid,
                cpu_pct: acc.cpu_pct,
                rss_bytes: acc.rss_bytes,
                running: acc.running,
                subtitle,
            }
        })
        .collect()
}

fn read_u64(path: &PathBuf) -> Option<u64> {
    fs::read_to_string(path).ok()?.trim().parse::<u64>().ok()
}

fn read_temp_c(path: &PathBuf) -> Option<f32> {
    let raw = fs::read_to_string(path).ok()?.trim().parse::<f32>().ok()?;
    Some(raw / 1000.0)
}

fn read_cpu_info() -> (String, usize) {
    let mut model = String::from("CPU");
    let mut cores = 0usize;
    if let Ok(text) = fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if line.starts_with("processor") {
                cores += 1;
            } else if model == "CPU"
                && let Some(v) = line.strip_prefix("model name")
                && let Some((_, val)) = v.split_once(':')
            {
                model = val.trim().to_string();
            }
        }
    }
    (model, cores.max(1))
}

fn read_cpu_freq_ghz() -> f32 {
    let mut sum_mhz = 0.0f64;
    let mut count = 0u64;
    if let Ok(text) = fs::read_to_string("/proc/cpuinfo") {
        for line in text.lines() {
            if let Some(rest) = line.strip_prefix("cpu MHz")
                && let Some((_, v)) = rest.split_once(':')
                && let Ok(mhz) = v.trim().parse::<f64>()
            {
                sum_mhz += mhz;
                count += 1;
            }
        }
    }
    if count > 0 {
        (sum_mhz / count as f64 / 1000.0) as f32
    } else {
        0.0
    }
}

fn read_proc_stat() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/stat") else {
        return (0, 0);
    };
    let Some(first) = text.lines().next() else {
        return (0, 0);
    };
    let mut nums = first
        .split_whitespace()
        .skip(1)
        .filter_map(|t| t.parse::<u64>().ok());
    let user = nums.next().unwrap_or(0);
    let nice = nums.next().unwrap_or(0);
    let system = nums.next().unwrap_or(0);
    let idle = nums.next().unwrap_or(0);
    let iowait = nums.next().unwrap_or(0);
    let irq = nums.next().unwrap_or(0);
    let softirq = nums.next().unwrap_or(0);
    let steal = nums.next().unwrap_or(0);
    let total = user + nice + system + idle + iowait + irq + softirq + steal;
    (total, idle + iowait)
}

fn read_meminfo() -> (u64, u64, u64, u64) {
    let (mut total, mut avail, mut swap_t, mut swap_f) = (0u64, 0u64, 0u64, 0u64);
    if let Ok(text) = fs::read_to_string("/proc/meminfo") {
        for line in text.lines() {
            let mut it = line.split_whitespace();
            let key = it.next().unwrap_or("");
            let val = it.next().and_then(|v| v.parse::<u64>().ok()).unwrap_or(0) * 1024;
            match key {
                "MemTotal:" => total = val,
                "MemAvailable:" => avail = val,
                "SwapTotal:" => swap_t = val,
                "SwapFree:" => swap_f = val,
                _ => {}
            }
        }
    }
    (total, avail, swap_t, swap_f)
}

fn find_hwmon_temp(names: &[&str]) -> Option<PathBuf> {
    let entries = fs::read_dir("/sys/class/hwmon").ok()?;
    for entry in entries.flatten() {
        let p = entry.path();
        let Ok(name) = fs::read_to_string(p.join("name")) else {
            continue;
        };
        let n = name.trim();
        if names.iter().any(|cand| n.eq_ignore_ascii_case(cand)) {
            let t1 = p.join("temp1_input");
            if t1.exists() {
                return Some(t1);
            }
        }
    }
    None
}

fn find_gpu_paths() -> (
    Option<PathBuf>,
    Option<PathBuf>,
    Option<PathBuf>,
    Option<PathBuf>,
) {
    let Ok(entries) = fs::read_dir("/sys/class/drm") else {
        return (None, None, None, None);
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(ns) = name.to_str() else { continue };
        if !ns.starts_with("card") || ns.contains('-') {
            continue;
        }
        let dev = entry.path().join("device");
        let busy = dev.join("gpu_busy_percent");
        if busy.exists() {
            let vram_used = dev.join("mem_info_vram_used");
            let vram_total = dev.join("mem_info_vram_total");
            let mut temp = None;
            if let Ok(hw) = fs::read_dir(dev.join("hwmon")) {
                for h in hw.flatten() {
                    let t1 = h.path().join("temp1_input");
                    if t1.exists() {
                        temp = Some(t1);
                        break;
                    }
                }
            }
            return (
                Some(busy),
                vram_used.exists().then_some(vram_used),
                vram_total.exists().then_some(vram_total),
                temp,
            );
        }
    }
    (None, None, None, None)
}

fn read_net_dev() -> (String, u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/net/dev") else {
        return (String::new(), 0, 0);
    };
    let mut best_iface = String::new();
    let mut best_total = 0u64;
    let mut total_rx = 0u64;
    let mut total_tx = 0u64;
    for line in text.lines().skip(2) {
        let Some((iface, rest)) = line.split_once(':') else {
            continue;
        };
        let iface = iface.trim();
        if iface == "lo" || iface.starts_with("docker") || iface.starts_with("veth") {
            continue;
        }
        let cols: Vec<u64> = rest
            .split_whitespace()
            .filter_map(|t| t.parse().ok())
            .collect();
        if cols.len() >= 9 {
            let rx = cols[0];
            let tx = cols[8];
            total_rx += rx;
            total_tx += tx;
            if rx + tx > best_total {
                best_total = rx + tx;
                best_iface = iface.to_string();
            }
        }
    }
    (best_iface, total_rx, total_tx)
}

fn read_diskstats() -> (u64, u64) {
    let Ok(text) = fs::read_to_string("/proc/diskstats") else {
        return (0, 0);
    };
    let mut r = 0u64;
    let mut w = 0u64;
    for line in text.lines() {
        let cols: Vec<&str> = line.split_whitespace().collect();
        if cols.len() < 10 {
            continue;
        }
        let name = cols[2];
        let is_nvme_disk = name.starts_with("nvme") && !name.contains('p');
        let is_sd_disk =
            name.starts_with("sd") && name.len() == 3 && name.as_bytes()[2].is_ascii_lowercase();
        if is_nvme_disk || is_sd_disk {
            r += cols[5].parse::<u64>().unwrap_or(0);
            w += cols[9].parse::<u64>().unwrap_or(0);
        }
    }
    (r, w)
}

fn read_proc(pid: i32, page_size: u64) -> Option<ProcInfo> {
    let dir = format!("/proc/{pid}");
    // Fast uid check via stat() metadata — avoids opening status & cgroup for root/kernel procs!
    let uid = std::os::unix::fs::MetadataExt::uid(&fs::metadata(&dir).ok()?);
    let stat = fs::read_to_string(format!("{dir}/stat")).ok()?;
    let open = stat.find('(')?;
    let close = stat.rfind(')')?;
    if close <= open {
        return None;
    }
    let name = stat[open + 1..close].to_string();
    let rest = &stat[close + 2..];
    let mut fields = rest.split_whitespace();
    let state = fields.next()?.chars().next().unwrap_or('?');
    let mut ppid = 0i32;
    let mut utime = 0u64;
    let mut stime = 0u64;
    let mut rss_pages = 0u64;
    for (i, f) in fields.enumerate() {
        match i + 1 {
            1 => ppid = f.parse().unwrap_or(0),
            11 => utime = f.parse().unwrap_or(0),
            12 => stime = f.parse().unwrap_or(0),
            21 => {
                rss_pages = f.parse().unwrap_or(0);
                break;
            }
            _ => {}
        }
    }
    let cgroup = if uid != 0 && ppid != 2 && !is_ignored_comm(&name) {
        fs::read_to_string(format!("{dir}/cgroup"))
            .unwrap_or_default()
            .lines()
            .next()
            .unwrap_or("")
            .to_string()
    } else {
        String::new()
    };

    Some(ProcInfo {
        pid,
        ppid,
        uid,
        name,
        state,
        cpu_pct: 0.0,
        rss_bytes: rss_pages.saturating_mul(page_size),
        total_ticks: utime.saturating_add(stime),
        cgroup,
    })
}

pub fn fmt_bytes(bytes: u64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    const GIB: f64 = MIB * 1024.0;
    let b = bytes as f64;
    if b >= GIB {
        format!("{:.1} GiB", b / GIB)
    } else if b >= MIB {
        format!("{:.0} MiB", b / MIB)
    } else if b >= KIB {
        format!("{:.0} KiB", b / KIB)
    } else {
        format!("{bytes} B")
    }
}

pub fn fmt_rate(bps: f64) -> String {
    const KIB: f64 = 1024.0;
    const MIB: f64 = KIB * 1024.0;
    if bps >= MIB {
        format!("{:.2} MB/s", bps / MIB)
    } else if bps >= KIB {
        format!("{:.1} KB/s", bps / KIB)
    } else {
        format!("{:.0} B/s", bps)
    }
}
