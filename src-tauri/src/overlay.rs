//! On-demand control of Hilt's single native overlay window manager.
use serde::{Deserialize, Serialize};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    sync::Mutex,
    time::Duration,
};
use tauri::{AppHandle, Manager};

static ACTION: Mutex<()> = Mutex::new(());
type Result<T> = std::result::Result<T, String>;
fn error(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn data(app: &AppHandle) -> Result<PathBuf> {
    Ok(app
        .path()
        .app_local_data_dir()
        .map_err(error)?
        .join("overlay"))
}

#[cfg(windows)]
fn window(title: &str) -> windows_sys::Win32::Foundation::HWND {
    let name: Vec<u16> = title.encode_utf16().chain([0]).collect();
    unsafe {
        windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW(std::ptr::null(), name.as_ptr())
    }
}
#[cfg(windows)]
fn running() -> bool {
    !window("Hilt overlay controller").is_null()
}
#[cfg(not(windows))]
fn running() -> bool {
    false
}
#[cfg(windows)]
fn signal(id: u32) -> Result<()> {
    let hwnd = window("Hilt overlay controller");
    if hwnd.is_null() {
        return Err("Hilt overlay is stopped.".into());
    }
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::PostMessageW(hwnd, 0x8000 + id, 0, 0) }
        == 0
    {
        return Err(error(io::Error::last_os_error()));
    }
    Ok(())
}
#[cfg(not(windows))]
fn signal(_: u32) -> Result<()> {
    Err("Hilt's overlay requires Windows.".into())
}
fn atomic(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let folder = path.parent().unwrap();
    fs::create_dir_all(folder)?;
    let mut file = tempfile::NamedTempFile::new_in(folder)?;
    file.write_all(bytes)?;
    file.persist(path)?;
    Ok(())
}
#[cfg(windows)]
fn helper(dir: &Path) -> Result<PathBuf> {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let native = include_bytes!(concat!(env!("OUT_DIR"), "/HiltOverlay.exe"));
    let desktop = include_bytes!(concat!(env!("OUT_DIR"), "/HiltDesktop.exe"));
    let mut hash = DefaultHasher::new();
    native.hash(&mut hash);
    desktop.hash(&mut hash);
    let folder = dir.join(format!("runtime-{:016x}", hash.finish()));
    for (name, bytes) in [
        ("HiltOverlay.exe", native.as_slice()),
        ("HiltDesktop.exe", desktop.as_slice()),
    ] {
        let target = folder.join(name);
        if fs::read(&target).ok().as_deref() != Some(bytes) {
            atomic(&target, bytes).map_err(error)?;
        }
    }
    let path = folder.join("HiltOverlay.exe");
    Ok(path)
}
#[cfg(not(windows))]
fn helper(_: &Path) -> Result<PathBuf> {
    Err("This overlay requires Windows.".into())
}

// Every build used to leave its own runtime-* folder behind. Remove the ones that are not in use.
fn prune(dir: &Path, current: &Path) {
    let keep = current.parent();
    let Ok(entries) = fs::read_dir(dir) else { return };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let path = entry.path();
        if name.to_string_lossy().starts_with("runtime-") && path.is_dir() && Some(path.as_path()) != keep {
            let _ = fs::remove_dir_all(path);
        }
    }
}
fn start(path: &Path) -> Result<()> {
    // The extracted runtime is named after a hash of the two helper programs. The running overlay
    // records which one it was started from, so an update is noticed instead of keeping the old one.
    let host = helper(path)?;
    #[cfg(windows)]
    if running() {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};
        let mut version = 0;
        let hwnd = window("Hilt overlay controller");
        if unsafe { SendMessageTimeoutW(hwnd, 0x800a, 0, 0, SMTO_ABORTIFHUNG, 1000, &mut version) } == 0 {
            return Err("The running overlay did not respond.".into());
        }
        let current = fs::read_to_string(path.join("running-runtime")).unwrap_or_default();
        if version >= 4 && current.trim().eq_ignore_ascii_case(&host.to_string_lossy()) { return Ok(()); }
        signal(1)?;
        for _ in 0..100 {
            if !running() && window("Hilt desktop controller").is_null() { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
        if running() || !window("Hilt desktop controller").is_null() {
            return Err("The previous overlay is still closing.".into());
        }
    }
    prune(path, &host);
    let config = path.join("game-mode.txt");
    if !config.is_file() {
        atomic(&config, include_bytes!("../overlay/game-mode.txt")).map_err(error)?;
    }
    let font = path.join("GeistMono-Medium.ttf");
    if !font.is_file() {
        atomic(&font, include_bytes!("../overlay/GeistMono-Medium.ttf")).map_err(error)?;
    }
    let desktop = host.with_file_name("HiltDesktop.exe");
    let mut cmd = std::process::Command::new(host);
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let mut child = cmd.arg(path).arg(desktop).arg("0").spawn().map_err(error)?;
    for _ in 0..100 {
        if running() {
            return Ok(());
        }
        if let Some(status) = child.try_wait().map_err(error)? {
            return Err(format!("Overlay exited during startup ({status})."));
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    Err("Hilt's native overlay did not become ready.".into())
}

/// One desktop-bar widget: shown or hidden, and an optional colour (empty = automatic).
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
#[serde(rename_all = "PascalCase", default)]
pub struct WidgetStyle {
    pub id: String,
    pub show: bool,
    pub color: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "PascalCase", default)]
pub struct WidgetPrefs {
    pub background: String,
    pub font_family: String,
    pub font_size: i32,
    pub height: i32,
    pub corner_radius: i32,
    pub horizontal_margin: i32,
    pub desktop_position: String,
    pub horizontal_padding: i32,
    pub accent_color: String,
    pub warning_color: String,
    pub critical_color: String,
    pub follow_windows_theme: bool,
    pub pinned_tray_icons: Vec<String>,
    pub clock_format: String,
    pub clock_locale: String,
    pub cpu: bool,
    pub memory: bool,
    pub gpu: bool,
    pub battery: bool,
    pub tray: bool,
    pub workspaces: bool,
    pub workspace_names: String,
    pub media: bool,
    pub media_width: i32,
    pub inline_stats: bool,
    pub warning_percent: i32,
    pub critical_percent: i32,
    pub sample_seconds: i32,
    pub weather: bool,
    pub weather_city: String,
    #[serde(rename = "EstimateWeatherByIP")]
    pub estimate_weather_by_ip: bool,
    pub fahrenheit: bool,
    pub widgets: Vec<WidgetStyle>,
    pub bar_corner_radius: i32,
    pub edge_gap: i32,
    pub sync_taskbar: bool,
    pub solid_bar: bool,
    pub keep_windows_taskbar: bool,
    pub float_over_windows: bool,
    pub extra_apps: Vec<String>,
    pub hidden_apps: Vec<String>,
}

impl Default for WidgetPrefs {
    fn default() -> Self {
        Self {
            background: "#20252b".into(),
            font_family: "Consolas".into(),
            font_size: 10,
            height: 36,
            corner_radius: 7,
            horizontal_margin: 0,
            desktop_position: "top".into(),
            horizontal_padding: 5,
            accent_color: "#91c290".into(),
            warning_color: "#F0AD4E".into(),
            critical_color: "#DE676A".into(),
            follow_windows_theme: false,
            pinned_tray_icons: Vec::new(),
            clock_format: "ddd dd MMM h:mm tt".into(),
            clock_locale: "en-GB".into(),
            cpu: true,
            memory: true,
            gpu: true,
            battery: true,
            tray: true,
            workspaces: true,
            workspace_names: "1,2,3,4,5,6,7,8,9".into(),
            media: true,
            media_width: 240,
            inline_stats: false,
            warning_percent: 75,
            critical_percent: 90,
            sample_seconds: 3,
            weather: true,
            weather_city: String::new(),
            estimate_weather_by_ip: true,
            fahrenheit: false,
            widgets: Vec::new(),
            bar_corner_radius: 0,
            edge_gap: 0,
            sync_taskbar: true,
            solid_bar: false,
            keep_windows_taskbar: false,
            float_over_windows: false,
            extra_apps: Vec::new(),
            hidden_apps: Vec::new(),
        }
    }
}

impl WidgetPrefs {
    fn validate(&mut self) {
        if self.font_family.trim().is_empty() {
            self.font_family = "Consolas".into();
        }
        if self.workspace_names.trim().is_empty() {
            self.workspace_names = "1".into();
        }
        if !matches!(self.desktop_position.as_str(), "top" | "bottom" | "left" | "right") { self.desktop_position = "top".into(); }
        self.height = self.height.clamp(16, 60);
        self.font_size = self.font_size.clamp(8, 16);
        self.media_width = self.media_width.clamp(50, 600);
        self.corner_radius = self.corner_radius.clamp(1, 25);
        self.horizontal_padding = self.horizontal_padding.clamp(1, 40);
        self.horizontal_margin = self.horizontal_margin.clamp(0, 80);
        self.sample_seconds = self.sample_seconds.clamp(2, 30);
        self.warning_percent = self.warning_percent.clamp(10, 99);
        self.critical_percent = self.critical_percent.clamp(self.warning_percent.max(10), 100);
        self.bar_corner_radius = self.bar_corner_radius.clamp(0, 30);
        self.edge_gap = self.edge_gap.clamp(0, 30);
        // The older on/off switches (also used by this window) win when they disagree with the
        // per-widget list, so a switch flipped here still takes effect on the bar.
        let legacy = [
            ("cpu", self.cpu),
            ("ram", self.memory),
            ("gpu-temp", self.gpu),
            ("battery", self.battery),
            ("tray", self.tray),
            ("workspaces", self.workspaces),
            ("media", self.media),
            ("weather", self.weather),
        ];
        for (id, on) in legacy {
            if let Some(w) = self.widgets.iter_mut().find(|w| w.id == id) {
                w.show = on;
            }
        }
    }
}

#[derive(Serialize)]
pub struct Status {
    running: bool,
    gaming: bool,
    hud: bool,
    hidden_metrics: Vec<String>,
    memory_card: bool,
    desktop: bool,
    layout: String,
    style: String,
    temperatures: bool,
    position: String,
    startup: bool,
    widgets: WidgetPrefs,
}
fn setting<'a>(line: &'a str, key: &str) -> Option<&'a str> {
    let (k, v) = line.split('#').next()?.split_once(':')?;
    k.trim().eq_ignore_ascii_case(key).then_some(v.trim())
}
#[tauri::command]
pub async fn desktop_preview(app: AppHandle) -> Result<Option<String>> {
    #[cfg(windows)]
    {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SendMessageTimeoutW, SMTO_ABORTIFHUNG};
        let dir = data(&app)?;
        return tauri::async_runtime::spawn_blocking(move || {
            use base64::Engine;
            static CAPTURE: Mutex<()> = Mutex::new(());
            let _guard = CAPTURE.lock().map_err(error)?;
            let hwnd = window("Hilt desktop controller");
            let mut result = 0;
            if hwnd.is_null() || unsafe { SendMessageTimeoutW(hwnd, 0x8009, 0, 0, SMTO_ABORTIFHUNG, 900, &mut result) } == 0 || result != 1 {
                return Ok(None);
            }
            let path = dir.join("desktop-preview.png");
            let bytes = fs::read(&path);
            let _ = fs::remove_file(path);
            Ok(Some(format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes.map_err(error)?))))
        }).await.map_err(error)?;
    }
    #[cfg(not(windows))]
    Ok(None)
}

#[tauri::command]
pub fn overlay_status(app: AppHandle) -> Result<Status> {
    let dir = data(&app)?;
    let config = fs::read_to_string(dir.join("game-mode.txt")).unwrap_or_default();
    let get = |key| config.lines().filter_map(|l| setting(l, key)).last();
    let mut widgets = fs::read_to_string(dir.join("widgets.json"))
        .ok()
        .and_then(|raw| serde_json::from_str::<WidgetPrefs>(&raw).ok())
        .unwrap_or_default();
    widgets.validate();
    Ok(Status {
        running: running(),
        gaming: running() && dir.join("gaming").exists(),
        hud: !get("hud").unwrap_or("on").eq_ignore_ascii_case("off"),
        hidden_metrics: get("hidden-metrics").unwrap_or("").split(',').filter(|s| !s.is_empty()).map(str::to_owned).collect(),
        memory_card: !get("memory-card").unwrap_or("on").eq_ignore_ascii_case("off"),
        desktop: !get("desktop").unwrap_or("on").eq_ignore_ascii_case("off"),
        temperatures: !get("temperatures").unwrap_or("on").eq_ignore_ascii_case("off"),
        layout: get("hud-layout").unwrap_or("strip").into(),
        style: match get("hud-style") {
            Some(v) if v.eq_ignore_ascii_case("card") => "card",
            Some(v) if v.eq_ignore_ascii_case("rings") => "rings",
            _ => "pill",
        }
        .into(),
        position: get("hud-position").unwrap_or("top-right").into(),
        startup: !dir.join("no-startup").exists(),
        widgets,
    })
}
#[tauri::command]
pub async fn overlay_action(app: AppHandle, action: String) -> Result<()> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = ACTION.lock().map_err(error)?;
        if action == "stop" {
            if running() {
                signal(1)?;
                for _ in 0..40 {
                    if !running() {
                        break;
                    }
                    std::thread::sleep(Duration::from_millis(50));
                }
            }
            return Ok(());
        }
        let id = match action.as_str() {
            "start" => 0,
            "system-stats" => 2,
            "script-launcher" => 3,
            "config-widget" => 4,
            "preview" => 5,
            "toggle-visibility" => 7,
            _ => return Err("Unknown overlay action.".into()),
        };
        start(&data(&app)?)?;
        if id != 0 {
            signal(id)?;
        }
        Ok(())
    })
    .await
    .map_err(error)?
}
#[tauri::command]
pub fn overlay_save(
    app: AppHandle,
    hud: bool,
    position: String,
    startup: bool,
    hidden_metrics: Option<Vec<String>>,
    memory_card: Option<bool>,
    desktop: Option<bool>,
    layout: Option<String>,
    style: Option<String>,
    temperatures: Option<bool>,
    widgets: Option<WidgetPrefs>,
) -> Result<()> {
    let _guard = ACTION.lock().map_err(error)?;
    if !matches!(position.as_str(), "top-left" | "top-center" | "top-right" | "bottom-left" | "bottom-center" | "bottom-right") {
        return Err("Invalid HUD position.".into());
    }
    let dir = data(&app)?;
    let file = dir.join("game-mode.txt");
    let config = match fs::read_to_string(&file) {
        Ok(s) => s,
        Err(e) if e.kind() == io::ErrorKind::NotFound => {
            include_str!("../overlay/game-mode.txt").to_owned()
        }
        Err(e) => return Err(error(e)),
    };
    let get = |key| config.lines().filter_map(|l| setting(l, key)).last();
    let thermal = temperatures.unwrap_or_else(|| !get("temperatures").unwrap_or("on").eq_ignore_ascii_case("off"));
    let thermal = format!("temperatures: {}", if thermal { "on" } else { "off" });
    let layout = layout.as_deref().unwrap_or_else(|| get("hud-layout").unwrap_or("strip"));
    if !matches!(layout, "strip" | "grid") { return Err("Unknown HUD layout.".into()); }
    let layout = format!("hud-layout: {layout}");
    let style = style.as_deref().unwrap_or_else(|| get("hud-style").unwrap_or("pill"));
    if !matches!(style, "pill" | "rings" | "card") { return Err("Unknown HUD style.".into()); }
    let style = format!("hud-style: {style}");
    let desktop = desktop.unwrap_or_else(|| !get("desktop").unwrap_or("on").eq_ignore_ascii_case("off"));
    let desktop = format!("desktop: {}", if desktop { "on" } else { "off" });
    let card = memory_card.unwrap_or_else(|| !config.lines().filter_map(|l| setting(l, "memory-card")).any(|v| v.eq_ignore_ascii_case("off")));
    let card = format!("memory-card: {}", if card { "on" } else { "off" });
    let hidden = hidden_metrics.unwrap_or_else(|| get("hidden-metrics").unwrap_or("").split(',').map(str::to_owned).collect());
    let hidden = ["fps", "cpu", "gpu", "vram", "ram", "battery", "clock"].into_iter().filter(|key| hidden.iter().any(|s| s == key)).collect::<Vec<_>>().join(",");
    let hidden = format!("hidden-metrics: {hidden}");
    let mut lines: Vec<_> = config
        .lines()
        .filter(|l| setting(l, "hidden-metrics").is_none() && setting(l, "hud").is_none() && setting(l, "hud-position").is_none() && setting(l, "memory-card").is_none() && setting(l, "desktop").is_none() && setting(l, "hud-layout").is_none() && setting(l, "hud-style").is_none() && setting(l, "temperatures").is_none())
        .collect();
    let enabled = format!("hud: {}", if hud { "on" } else { "off" });
    let pos = format!("hud-position: {position}");
    lines.extend([&enabled, &pos, &card, &desktop, &style, &layout, &thermal, &hidden, ""]);
    atomic(&file, lines.join("\r\n").as_bytes()).map_err(error)?;
    if let Some(mut w) = widgets {
        w.validate();
        let json = serde_json::to_string_pretty(&w).map_err(error)?;
        atomic(&dir.join("widgets.json"), json.as_bytes()).map_err(error)?;
    }
    let marker = dir.join("no-startup");
    if !startup {
        atomic(&marker, b"").map_err(error)?;
    } else if marker.exists() {
        fs::remove_file(marker).map_err(error)?;
    }
    if running() {
        signal(6)?;
    }
    Ok(())
}
pub fn standalone() -> Result<()> {
    let dir = PathBuf::from(
        std::env::var_os("LOCALAPPDATA").ok_or("Windows local app data unavailable")?,
    )
    .join("dev.nilansh.hilt/overlay");
    start(&dir)
}
pub fn resume(app: AppHandle) {
    if cfg!(windows) && data(&app).is_ok_and(|d| !d.join("no-startup").exists()) {
        tauri::async_runtime::spawn(async move {
            if let Err(e) = overlay_action(app, "start".into()).await {
                log::warn!("Overlay startup failed: {e}");
            }
        });
    }
}
