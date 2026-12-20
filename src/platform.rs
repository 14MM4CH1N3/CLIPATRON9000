use std::path::PathBuf;
use std::process::Command;
#[cfg(feature = "bundled-ffmpeg")]
use std::sync::OnceLock;

#[cfg(feature = "bundled-ffmpeg")]
static BUNDLED_TOOLS_ZST: &[u8] = include_bytes!(env!("CLIPATRON_TOOLS_ZST_PATH"));

#[cfg(feature = "bundled-ffmpeg")]
static BUNDLED_BIN_DIR: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Extract bundled static tools (`ffmpeg`, `ffprobe`, `yt-dlp`) into a per-build cache directory
/// on first launch. Thread-safe and idempotent; subsequent launches hit the warm cache in ~0ms.
pub fn init_bundled_tools() {
    #[cfg(feature = "bundled-ffmpeg")]
    {
        let _ = bundled_bin_dir();
    }
}

/// Return the directory containing bundled/resolved FFmpeg binaries (used for `yt-dlp --ffmpeg-location`).
pub fn ffmpeg_dir() -> Option<PathBuf> {
    #[cfg(feature = "bundled-ffmpeg")]
    if let Some(dir) = bundled_bin_dir() {
        return Some(dir.clone());
    }
    let resolved = resolve_tool("ffmpeg");
    if resolved.is_file() {
        return resolved.parent().map(PathBuf::from);
    }
    None
}

#[cfg(feature = "bundled-ffmpeg")]
fn bundled_bin_dir() -> Option<&'static PathBuf> {
    BUNDLED_BIN_DIR
        .get_or_init(|| match ensure_bundled_tools_extracted(BUNDLED_TOOLS_ZST) {
            Ok(dir) => Some(dir),
            Err(err) => {
                eprintln!("Warning: could not unpack bundled tools: {err}");
                None
            }
        })
        .as_ref()
}

#[cfg(feature = "bundled-ffmpeg")]
fn fnv1a_64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for &b in bytes {
        hash ^= b as u64;
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

pub fn cache_root_dir() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(local) = std::env::var_os("LOCALAPPDATA") {
            return PathBuf::from(local).join("clipatron9000");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Caches")
                .join("clipatron9000");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg).join("clipatron9000");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(".cache").join("clipatron9000");
        }
    }
    std::env::temp_dir().join("clipatron9000")
}

/// Path where CLIPATRON9000 caches a downloaded standalone `yt-dlp` binary on systems
/// that neither bundle nor pre-install `yt-dlp`.
pub fn cached_yt_dlp_path() -> PathBuf {
    let exe_name = if cfg!(windows) {
        "yt-dlp.exe"
    } else {
        "yt-dlp"
    };
    cache_root_dir().join("helpers").join(exe_name)
}

#[cfg(feature = "bundled-ffmpeg")]
fn extract_one_binary(
    reader: &mut impl std::io::Read,
    dest_dir: &std::path::Path,
) -> Result<(), String> {
    use std::fs::{self, File};
    use std::io::{self, Read, Write};

    let mut name_len_buf = [0u8; 2];
    reader
        .read_exact(&mut name_len_buf)
        .map_err(|e| format!("Failed reading bundled entry name length: {e}"))?;
    let name_len = u16::from_le_bytes(name_len_buf) as usize;
    if name_len == 0 || name_len > 256 {
        return Err(format!("Invalid bundled entry name length: {name_len}"));
    }
    let mut name_bytes = vec![0u8; name_len];
    reader
        .read_exact(&mut name_bytes)
        .map_err(|e| format!("Failed reading bundled entry name: {e}"))?;
    let name = String::from_utf8(name_bytes)
        .map_err(|e| format!("Invalid UTF-8 in bundled entry name: {e}"))?;
    if name.contains('/') || name.contains('\\') || name.contains("..") {
        return Err(format!("Unsafe bundled entry filename: {name}"));
    }

    let mut len_buf = [0u8; 8];
    reader
        .read_exact(&mut len_buf)
        .map_err(|e| format!("Failed reading length header for {name}: {e}"))?;
    let expected_len = u64::from_le_bytes(len_buf);
    if expected_len == 0 {
        return Err(format!("Bundled binary {name} has zero length"));
    }

    let final_path = dest_dir.join(&name);
    let tmp_path = dest_dir.join(format!("{name}.{}.tmp", std::process::id()));

    {
        let mut out = File::create(&tmp_path)
            .map_err(|e| format!("Failed creating {}: {e}", tmp_path.display()))?;
        let mut limited = reader.take(expected_len);
        let copied = io::copy(&mut limited, &mut out)
            .map_err(|e| format!("Failed decompressing {name}: {e}"))?;
        out.flush()
            .map_err(|e| format!("Failed flushing {name}: {e}"))?;
        if copied != expected_len {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!(
                "Truncated bundled {name}: expected {expected_len} bytes, got {copied}"
            ));
        }
    }

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let perms = fs::Permissions::from_mode(0o755);
        fs::set_permissions(&tmp_path, perms)
            .map_err(|e| format!("Failed setting +x on {name}: {e}"))?;
    }

    if let Err(err) = fs::rename(&tmp_path, &final_path) {
        if final_path.is_file() {
            let _ = fs::remove_file(&tmp_path);
        } else {
            let _ = fs::remove_file(&tmp_path);
            return Err(format!("Failed moving {name} into cache: {err}"));
        }
    }

    Ok(())
}

#[cfg(feature = "bundled-ffmpeg")]
fn ensure_bundled_tools_extracted(compressed: &[u8]) -> Result<PathBuf, String> {
    use std::fs;
    use std::io::{Cursor, Read};

    let hash = fnv1a_64(compressed);
    let bin_dir = cache_root_dir().join(format!("tools-{hash:016x}"));
    let ready_marker = bin_dir.join(".ready");

    if ready_marker.is_file() {
        let ff_name = if cfg!(windows) { "ffmpeg.exe" } else { "ffmpeg" };
        if bin_dir.join(ff_name).is_file() {
            return Ok(bin_dir);
        }
    }

    fs::create_dir_all(&bin_dir)
        .map_err(|e| format!("Failed creating cache dir {}: {e}", bin_dir.display()))?;

    let mut decoder = zstd::stream::read::Decoder::new(Cursor::new(compressed))
        .map_err(|e| format!("Failed initializing zstd decoder: {e}"))?;
    // Allow long-distance matching up to 512 MB window (deduplicates shared libs across ffmpeg+ffprobe)
    let _ = decoder.window_log_max(29);

    let mut count_buf = [0u8; 4];
    decoder
        .read_exact(&mut count_buf)
        .map_err(|e| format!("Failed reading bundled entry count: {e}"))?;
    let entry_count = u32::from_le_bytes(count_buf);
    if entry_count == 0 || entry_count > 16 {
        return Err(format!("Invalid bundled entry count: {entry_count}"));
    }

    for _ in 0..entry_count {
        extract_one_binary(&mut decoder, &bin_dir)?;
    }

    let _ = fs::write(&ready_marker, b"ok");
    Ok(bin_dir)
}

/// Resolve an external tool (`ffmpeg`, `ffprobe`, `yt-dlp`) across Linux, macOS, and Windows:
/// 1. Embedded/bundled tools directory (when built with `--features bundled-ffmpeg`).
/// 2. Alongside the running executable (works for manually bundled tools on all OSes).
/// 3. On macOS, check common Homebrew / MacPorts locations since Finder-launched `.app` bundles
///    do not inherit interactive shell `$PATH`.
/// 4. Fall back to normal `PATH` lookup.
pub fn resolve_tool(program: &str) -> PathBuf {
    let exe_name = if cfg!(windows) && !program.ends_with(".exe") {
        format!("{program}.exe")
    } else {
        program.to_string()
    };

    #[cfg(feature = "bundled-ffmpeg")]
    if let Some(dir) = bundled_bin_dir() {
        let bundled = dir.join(&exe_name);
        if bundled.is_file() {
            return bundled;
        }
    }

    if program == "yt-dlp" {
        let cached = cached_yt_dlp_path();
        if cached.is_file() {
            return cached;
        }
    }

    if let Ok(cur_exe) = std::env::current_exe() {
        if let Some(dir) = cur_exe.parent() {
            let sibling = dir.join(&exe_name);
            if sibling.is_file() {
                return sibling;
            }
        }
    }

    #[cfg(target_os = "macos")]
    {
        for dir in ["/opt/homebrew/bin", "/usr/local/bin", "/opt/local/bin"] {
            let candidate = PathBuf::from(dir).join(&exe_name);
            if candidate.is_file() {
                return candidate;
            }
        }
    }

    PathBuf::from(program)
}

/// Build a `Command` for a background media tool (`ffmpeg`, `ffprobe`, `yt-dlp`).
/// On Windows, sets `CREATE_NO_WINDOW` so spawning tools from the GUI never flashes console windows.
pub fn tool_command(program: &str) -> Command {
    #[allow(unused_mut)]
    let mut cmd = Command::new(resolve_tool(program));
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }
    cmd
}

fn default_true() -> bool {
    true
}

fn default_export_kind_str() -> String {
    "video".to_string()
}

fn default_codec_preset() -> crate::export::CodecPreset {
    crate::export::CodecPreset::H264
}

fn default_quality_high() -> crate::export::QualityPreset {
    crate::export::QualityPreset::High
}

fn default_anim_format() -> crate::anim_export::AnimFormat {
    crate::anim_export::AnimFormat::Gif
}

fn default_still_format() -> crate::image_export::StillImageFormat {
    crate::image_export::StillImageFormat::Png
}

fn default_res_original() -> crate::export::ResolutionPreset {
    crate::export::ResolutionPreset::Original
}

fn default_ar_original() -> crate::export::AspectRatioMode {
    crate::export::AspectRatioMode::Original
}

fn default_target_mb_str() -> String {
    "8.0".to_string()
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct AppSettings {
    #[serde(default)]
    pub global_output_dir: Option<PathBuf>,
    #[serde(default)]
    pub quick_save_to_output_dir: bool,

    // Default Export Settings (applied on startup and New Project)
    #[serde(default = "default_export_kind_str")]
    pub default_export_kind: String, // "video" | "anim" | "image"
    #[serde(default = "default_codec_preset")]
    pub default_video_codec: crate::export::CodecPreset,
    #[serde(default = "default_quality_high")]
    pub default_video_quality: crate::export::QualityPreset,
    #[serde(default = "default_anim_format")]
    pub default_anim_format: crate::anim_export::AnimFormat,
    #[serde(default = "default_quality_high")]
    pub default_anim_quality: crate::export::QualityPreset,
    #[serde(default = "default_still_format")]
    pub default_still_format: crate::image_export::StillImageFormat,
    #[serde(default = "default_quality_high")]
    pub default_still_quality: crate::export::QualityPreset,
    #[serde(default = "default_res_original")]
    pub default_resolution: crate::export::ResolutionPreset,
    #[serde(default = "default_ar_original")]
    pub default_aspect_ratio: crate::export::AspectRatioMode,
    #[serde(default)]
    pub default_web_optimize: bool,
    #[serde(default = "default_target_mb_str")]
    pub default_target_mb: String,
    #[serde(default = "default_true")]
    pub default_allow_resize: bool,

    // Customizable UI Theme Colors & Layout Mode
    #[serde(default)]
    pub theme_colors: crate::theme::ThemeColors,
    #[serde(default)]
    pub ui_layout: crate::theme::UiLayoutMode,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            global_output_dir: None,
            quick_save_to_output_dir: false,
            default_export_kind: default_export_kind_str(),
            default_video_codec: default_codec_preset(),
            default_video_quality: default_quality_high(),
            default_anim_format: default_anim_format(),
            default_anim_quality: default_quality_high(),
            default_still_format: default_still_format(),
            default_still_quality: default_quality_high(),
            default_resolution: default_res_original(),
            default_aspect_ratio: default_ar_original(),
            default_web_optimize: false,
            default_target_mb: default_target_mb_str(),
            default_allow_resize: true,
            theme_colors: crate::theme::ThemeColors::default(),
            ui_layout: crate::theme::UiLayoutMode::Standard,
        }
    }
}

fn config_file_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA") {
            return PathBuf::from(appdata)
                .join("clipatron9000")
                .join("settings.json");
        }
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join("Library")
                .join("Application Support")
                .join("clipatron9000")
                .join("settings.json");
        }
    }
    #[cfg(target_os = "linux")]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
            if !xdg.is_empty() {
                return PathBuf::from(xdg)
                    .join("clipatron9000")
                    .join("settings.json");
            }
        }
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home)
                .join(".config")
                .join("clipatron9000")
                .join("settings.json");
        }
    }
    std::env::temp_dir()
        .join("clipatron9000")
        .join("settings.json")
}

pub fn app_config_dir() -> PathBuf {
    config_file_path()
        .parent()
        .map(PathBuf::from)
        .unwrap_or_else(|| std::env::temp_dir().join("clipatron9000"))
}

pub fn load_app_settings() -> AppSettings {
    let path = config_file_path();
    let Ok(text) = std::fs::read_to_string(&path) else {
        return AppSettings::default();
    };
    serde_json::from_str(&text).unwrap_or_default()
}

pub fn save_app_settings(settings: &AppSettings) {
    let path = config_file_path();
    if let Some(parent) = path.parent() {
        let _ = std::fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(settings) {
        let _ = std::fs::write(&path, json);
    }
}

/// Query the live OS cursor position converted into egui window-local logical points.
/// Essential during OS file drag-and-drop (`hovered_files` / `dropped_files`) because
/// winit 0.30 does not emit `CursorMoved` events while an external XDND/OLE drag is active.
pub fn live_os_cursor_in_window(ctx: &eframe::egui::Context) -> Option<eframe::egui::Pos2> {
    let inner_rect = ctx.input(|i| i.viewport().inner_rect);
    let ppp = ctx.pixels_per_point().max(0.25);

    #[cfg(target_os = "linux")]
    {
        if let (Some(rect), Some((root_x, root_y))) = (inner_rect, query_x11_root_cursor_px()) {
            let local_x = (root_x as f32 / ppp) - rect.min.x;
            let local_y = (root_y as f32 / ppp) - rect.min.y;
            return Some(eframe::egui::pos2(local_x, local_y));
        }
    }

    #[cfg(target_os = "windows")]
    {
        if let (Some(rect), Some((root_x, root_y))) = (inner_rect, query_win32_cursor_px()) {
            let local_x = (root_x as f32 / ppp) - rect.min.x;
            let local_y = (root_y as f32 / ppp) - rect.min.y;
            return Some(eframe::egui::pos2(local_x, local_y));
        }
    }

    let _ = (inner_rect, ppp);
    ctx.input(|i| i.pointer.hover_pos().or_else(|| i.pointer.latest_pos()))
}

#[cfg(target_os = "linux")]
fn query_x11_root_cursor_px() -> Option<(i32, i32)> {
    use std::ffi::{c_char, c_int, c_uint, c_ulong, c_void};
    use std::sync::{Mutex, OnceLock};

    type XOpenDisplayFn = unsafe extern "C" fn(*const c_char) -> *mut c_void;
    type XDefaultRootWindowFn = unsafe extern "C" fn(*mut c_void) -> c_ulong;
    type XQueryPointerFn = unsafe extern "C" fn(
        *mut c_void,
        c_ulong,
        *mut c_ulong,
        *mut c_ulong,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_int,
        *mut c_uint,
    ) -> c_int;

    unsafe extern "C" {
        fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }

    struct X11CursorApi {
        display: usize,
        root: c_ulong,
        query_pointer: XQueryPointerFn,
    }

    static X11_API: OnceLock<Option<Mutex<X11CursorApi>>> = OnceLock::new();
    let api_opt = X11_API.get_or_init(|| unsafe {
        const RTLD_LAZY: c_int = 1;
        const RTLD_NOLOAD: c_int = 4;
        let lib_name = c"libX11.so.6";
        let mut handle = dlopen(lib_name.as_ptr(), RTLD_LAZY | RTLD_NOLOAD);
        if handle.is_null() {
            handle = dlopen(lib_name.as_ptr(), RTLD_LAZY);
        }
        if handle.is_null() {
            return None;
        }
        let open_sym = dlsym(handle, c"XOpenDisplay".as_ptr());
        let root_sym = dlsym(handle, c"XDefaultRootWindow".as_ptr());
        let query_sym = dlsym(handle, c"XQueryPointer".as_ptr());
        if open_sym.is_null() || root_sym.is_null() || query_sym.is_null() {
            return None;
        }
        let open_fn: XOpenDisplayFn = std::mem::transmute(open_sym);
        let root_fn: XDefaultRootWindowFn = std::mem::transmute(root_sym);
        let query_fn: XQueryPointerFn = std::mem::transmute(query_sym);
        let dpy = open_fn(std::ptr::null());
        if dpy.is_null() {
            return None;
        }
        let root = root_fn(dpy);
        Some(Mutex::new(X11CursorApi {
            display: dpy as usize,
            root,
            query_pointer: query_fn,
        }))
    });

    let api_mutex = api_opt.as_ref()?;
    let api = api_mutex.lock().ok()?;
    let mut root_ret: c_ulong = 0;
    let mut child_ret: c_ulong = 0;
    let mut root_x: c_int = 0;
    let mut root_y: c_int = 0;
    let mut win_x: c_int = 0;
    let mut win_y: c_int = 0;
    let mut mask: c_uint = 0;
    let ok = unsafe {
        (api.query_pointer)(
            api.display as *mut c_void,
            api.root,
            &mut root_ret,
            &mut child_ret,
            &mut root_x,
            &mut root_y,
            &mut win_x,
            &mut win_y,
            &mut mask,
        )
    };
    if ok != 0 {
        Some((root_x, root_y))
    } else {
        None
    }
}

#[cfg(target_os = "windows")]
fn query_win32_cursor_px() -> Option<(i32, i32)> {
    #[repr(C)]
    struct Point {
        x: i32,
        y: i32,
    }
    #[link(name = "user32")]
    unsafe extern "system" {
        fn GetCursorPos(lp_point: *mut Point) -> i32;
    }
    let mut pt = Point { x: 0, y: 0 };
    let ok = unsafe { GetCursorPos(&mut pt) };
    if ok != 0 {
        Some((pt.x, pt.y))
    } else {
        None
    }
}

#[cfg(all(test, feature = "bundled-ffmpeg"))]
mod tests {
    use super::*;

    #[test]
    fn bundled_tools_unpack_and_run() {
        init_bundled_tools();
        let ffmpeg = resolve_tool("ffmpeg");
        let ffprobe = resolve_tool("ffprobe");
        assert!(ffmpeg.is_file(), "bundled ffmpeg missing: {:?}", ffmpeg);
        assert!(ffprobe.is_file(), "bundled ffprobe missing: {:?}", ffprobe);

        let out = tool_command("ffmpeg")
            .args(["-hide_banner", "-version"])
            .output()
            .expect("run bundled ffmpeg");
        assert!(out.status.success());
        let text = String::from_utf8_lossy(&out.stdout);
        assert!(text.contains("ffmpeg version"), "unexpected output: {text}");
    }
}
