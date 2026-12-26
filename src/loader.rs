use std::fs::{self, File};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use eframe::egui;
use url::Url;

use crate::media::{probe_media, MediaInfo};

#[derive(Debug)]
pub enum LoadEvent {
    Status(String),
    Progress(Option<f32>), // None = indeterminate, Some(0.0..=1.0)
    Loaded(MediaInfo),
    Failed(String),
    Cancelled,
}

pub struct LoadHandle {
    cancel_flag: Arc<AtomicBool>,
    receiver: mpsc::Receiver<LoadEvent>,
}

impl LoadHandle {
    pub fn cancel(&self) {
        self.cancel_flag.store(true, Ordering::Relaxed);
    }

    pub fn try_recv(&self) -> Result<LoadEvent, mpsc::TryRecvError> {
        self.receiver.try_recv()
    }
}

pub fn is_remote_url(source: &str) -> bool {
    let trimmed = source.trim();
    Url::parse(trimmed)
        .map(|u| matches!(u.scheme(), "http" | "https") && u.has_host())
        .unwrap_or(false)
}

pub fn normalize_local_path(source: &str) -> PathBuf {
    let mut cleaned = source.trim();
    if cleaned.len() >= 2 {
        let bytes = cleaned.as_bytes();
        if (bytes[0] == b'"' && bytes[cleaned.len() - 1] == b'"')
            || (bytes[0] == b'\'' && bytes[cleaned.len() - 1] == b'\'')
        {
            cleaned = cleaned[1..cleaned.len() - 1].trim();
        }
    }

    if let Ok(parsed) = Url::parse(cleaned) {
        if parsed.scheme() == "file" {
            if let Ok(path) = parsed.to_file_path() {
                return path;
            }
        }
    }

    if let Some(rest) = cleaned.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            return PathBuf::from(home).join(rest);
        }
    }

    PathBuf::from(cleaned)
}

pub fn start_load(
    source: String,
    job_dir: PathBuf,
    ctx: egui::Context,
) -> LoadHandle {
    let (tx, rx) = mpsc::channel();
    let cancel_flag = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel_flag);

    thread::spawn(move || {
        let send = |event: LoadEvent| {
            let _ = tx.send(event);
            ctx.request_repaint();
        };

        let trimmed = source.trim().to_string();
        if trimmed.is_empty() {
            send(LoadEvent::Failed(
                "Enter a local file path or video URL first.".to_string(),
            ));
            return;
        }

        if is_remote_url(&trimmed) {
            if let Err(err) = fs::create_dir_all(&job_dir) {
                send(LoadEvent::Failed(format!(
                    "Could not create temp download directory: {err}"
                )));
                return;
            }

            match download_remote(&trimmed, &job_dir, &worker_cancel, &send) {
                Ok((downloaded_path, title)) => {
                    if worker_cancel.load(Ordering::Relaxed) {
                        send(LoadEvent::Cancelled);
                        return;
                    }
                    send(LoadEvent::Status("Inspecting video metadata...".to_string()));
                    send(LoadEvent::Progress(None));
                    match probe_media(&downloaded_path, Some(trimmed), title, true) {
                        Ok(info) => send(LoadEvent::Loaded(info)),
                        Err(err) => send(LoadEvent::Failed(err)),
                    }
                }
                Err(DownloadError::Cancelled) => send(LoadEvent::Cancelled),
                Err(DownloadError::Message(msg)) => send(LoadEvent::Failed(msg)),
            }
        } else {
            let local_path = normalize_local_path(&trimmed);
            send(LoadEvent::Status("Inspecting local video...".to_string()));
            send(LoadEvent::Progress(None));
            if worker_cancel.load(Ordering::Relaxed) {
                send(LoadEvent::Cancelled);
                return;
            }
            match probe_media(&local_path, Some(local_path.display().to_string()), None, false) {
                Ok(info) => send(LoadEvent::Loaded(info)),
                Err(err) => send(LoadEvent::Failed(err)),
            }
        }
    });

    LoadHandle {
        cancel_flag,
        receiver: rx,
    }
}

enum DownloadError {
    Cancelled,
    Message(String),
}

static YT_DLP_VERIFIED: AtomicBool = AtomicBool::new(false);

fn has_yt_dlp() -> bool {
    if YT_DLP_VERIFIED.load(Ordering::Relaxed) {
        return true;
    }
    let ok = crate::platform::tool_command("yt-dlp")
        .arg("--version")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if ok {
        YT_DLP_VERIFIED.store(true, Ordering::Relaxed);
    }
    ok
}

fn sanitize_url_filename(raw: &str, fallback_ext: &str) -> String {
    let cleaned: String = raw
        .chars()
        .map(|c| match c {
            '/' | '\\' | '<' | '>' | ':' | '"' | '|' | '?' | '*' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    let trimmed = cleaned.trim().trim_matches('.');
    if trimmed.is_empty() || trimmed == ".." || !trimmed.contains('.') {
        return format!("downloaded_media.{fallback_ext}");
    }
    if trimmed.len() <= 160 {
        return trimmed.to_string();
    }
    // Preserve extension while capping total length safely below OS 255-byte limits
    if let Some((stem, ext)) = trimmed.rsplit_once('.') {
        let ext_clean: String = ext.chars().take(16).collect();
        let stem_clean: String = stem.chars().take(120).collect();
        if !stem_clean.is_empty() && !ext_clean.is_empty() {
            return format!("{stem_clean}.{ext_clean}");
        }
    }
    format!("downloaded_media.{fallback_ext}")
}

fn standalone_yt_dlp_download_url() -> &'static str {
    if cfg!(target_os = "windows") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp.exe"
    } else if cfg!(target_os = "macos") {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_macos"
    } else {
        "https://github.com/yt-dlp/yt-dlp/releases/latest/download/yt-dlp_linux"
    }
}

/// Download the official standalone `yt-dlp` binary into CLIPATRON9000's helper cache
/// when the system neither has `yt-dlp` on PATH nor bundled inside the executable.
fn ensure_yt_dlp_available(
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(LoadEvent) + Sync),
) -> Result<(), DownloadError> {
    if has_yt_dlp() {
        return Ok(());
    }
    let dest = crate::platform::cached_yt_dlp_path();
    if let Some(parent) = dest.parent() {
        fs::create_dir_all(parent).map_err(|e| {
            DownloadError::Message(format!("Could not create helper cache directory: {e}"))
        })?;
    }

    send(LoadEvent::Status(
        "Downloading standalone yt-dlp helper (one-time setup)...".to_string(),
    ));
    send(LoadEvent::Progress(None));

    let client = reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (CLIPATRON9000)")
        .timeout(Duration::from_secs(120))
        .build()
        .map_err(|e| DownloadError::Message(format!("HTTP client error fetching yt-dlp: {e}")))?;

    let mut resp = client
        .get(standalone_yt_dlp_download_url())
        .send()
        .map_err(|e| {
            DownloadError::Message(format!(
                "yt-dlp is not installed and automatic download failed: {e}"
            ))
        })?;
    if !resp.status().is_success() {
        return Err(DownloadError::Message(format!(
            "Could not auto-download standalone yt-dlp (HTTP {}).",
            resp.status()
        )));
    }

    let tmp_path = dest.with_extension(format!("tmp.{}", std::process::id()));
    let mut file = File::create(&tmp_path).map_err(|e| {
        DownloadError::Message(format!("Failed creating temp yt-dlp binary: {e}"))
    })?;
    let total = resp.content_length().unwrap_or(0);
    let mut got: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let mut last_ui_report = Instant::now() - Duration::from_secs(1);
    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&tmp_path);
            return Err(DownloadError::Cancelled);
        }
        let n = resp
            .read(&mut buf)
            .map_err(|e| DownloadError::Message(format!("yt-dlp download interrupted: {e}")))?;
        if n == 0 {
            break;
        }
        file.write_all(&buf[..n])
            .map_err(|e| DownloadError::Message(format!("Failed writing yt-dlp binary: {e}")))?;
        got += n as u64;
        if total > 0 && last_ui_report.elapsed() >= Duration::from_millis(60) {
            last_ui_report = Instant::now();
            let ratio = (got as f32 / total as f32).clamp(0.0, 1.0);
            send(LoadEvent::Progress(Some(ratio)));
            send(LoadEvent::Status(format!(
                "Downloading standalone yt-dlp... {:.0}%",
                ratio * 100.0
            )));
        }
    }
    drop(file);

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&tmp_path, fs::Permissions::from_mode(0o755));
    }

    if let Err(err) = fs::rename(&tmp_path, &dest) {
        let _ = fs::remove_file(&tmp_path);
        return Err(DownloadError::Message(format!(
            "Failed installing cached yt-dlp helper: {err}"
        )));
    }

    if has_yt_dlp() {
        Ok(())
    } else {
        let _ = fs::remove_file(&dest);
        Err(DownloadError::Message(
            "Downloaded standalone yt-dlp helper could not execute on this system.".to_string(),
        ))
    }
}

pub fn payload_looks_like_html(bytes: &[u8]) -> bool {
    let trimmed = bytes
        .iter()
        .skip_while(|b| b.is_ascii_whitespace())
        .take(64)
        .copied()
        .collect::<Vec<u8>>();
    let lower = String::from_utf8_lossy(&trimmed).to_ascii_lowercase();
    lower.starts_with("<!doctype html")
        || lower.starts_with("<html")
        || lower.starts_with("<head")
        || lower.starts_with("<!--")
        || (lower.starts_with("<!doctype") && lower.contains("html"))
}

fn looks_like_direct_media_url(url: &str) -> bool {
    let Ok(parsed) = Url::parse(url) else {
        return false;
    };
    let path_lower = parsed.path().to_ascii_lowercase();
    [
        ".mp4", ".mkv", ".webm", ".mov", ".avi", ".m4v", ".flv", ".wmv", ".ts", ".gif", ".webp",
        ".apng", ".avif",
    ]
    .iter()
    .any(|ext| path_lower.ends_with(ext))
}

fn extension_for_content_type(content_type: &str) -> Option<&'static str> {
    let ct = content_type
        .split(';')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_lowercase();
    match ct.as_str() {
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        "image/apng" => Some("apng"),
        "image/avif" => Some("avif"),
        "video/mp4" => Some("mp4"),
        "video/webm" => Some("webm"),
        "video/x-matroska" => Some("mkv"),
        "video/quicktime" => Some("mov"),
        _ => None,
    }
}

fn download_remote(
    url: &str,
    job_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(LoadEvent) + Sync),
) -> Result<(PathBuf, Option<String>), DownloadError> {
    let tried_direct_first = looks_like_direct_media_url(url);
    if tried_direct_first {
        if let Ok(result) = download_direct_http(url, job_dir, cancel_flag, send) {
            return Ok(result);
        }
        if cancel_flag.load(Ordering::Relaxed) {
            return Err(DownloadError::Cancelled);
        }
    }

    // Ensure yt-dlp is available (uses bundled binary, cached helper, PATH, or auto-downloads standalone yt-dlp)
    let yt_ready = if has_yt_dlp() {
        Ok(())
    } else {
        ensure_yt_dlp_available(cancel_flag, send)
    };

    match yt_ready {
        Ok(()) => match download_with_yt_dlp(url, job_dir, cancel_flag, send) {
            Ok(res) => Ok(res),
            Err(DownloadError::Cancelled) => Err(DownloadError::Cancelled),
            Err(yt_err) => {
                // Fallback to direct HTTP download for extensionless CDN/GIF links (skip if already tried)
                if !tried_direct_first {
                    if let Ok(res) = download_direct_http(url, job_dir, cancel_flag, send) {
                        return Ok(res);
                    }
                    if cancel_flag.load(Ordering::Relaxed) {
                        return Err(DownloadError::Cancelled);
                    }
                }
                Err(yt_err)
            }
        },
        Err(DownloadError::Cancelled) => Err(DownloadError::Cancelled),
        Err(setup_err) => {
            if !tried_direct_first {
                match download_direct_http(url, job_dir, cancel_flag, send) {
                    Ok(res) => return Ok(res),
                    Err(DownloadError::Cancelled) => return Err(DownloadError::Cancelled),
                    Err(_) => {}
                }
            }
            Err(setup_err)
        }
    }
}

fn download_direct_http(
    url: &str,
    job_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &impl Fn(LoadEvent),
) -> Result<(PathBuf, Option<String>), DownloadError> {
    send(LoadEvent::Status("Downloading direct video URL...".to_string()));
    send(LoadEvent::Progress(None));

    let client = reqwest::blocking::Client::builder()
        .user_agent("Mozilla/5.0 (CLIPATRON9000)")
        .connect_timeout(Duration::from_secs(20))
        .build()
        .map_err(|err| DownloadError::Message(format!("HTTP client error: {err}")))?;

    let mut response = client
        .get(url)
        .send()
        .map_err(|err| DownloadError::Message(format!("Failed to connect to URL: {err}")))?;

    if !response.status().is_success() {
        return Err(DownloadError::Message(format!(
            "HTTP request returned status {}",
            response.status()
        )));
    }

    let content_type_ext = response
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|ct| {
            if ct.to_ascii_lowercase().starts_with("text/html") {
                Err(DownloadError::Message(
                    "URL points to an HTML page, not a direct video or GIF file.".to_string(),
                ))
            } else {
                Ok(extension_for_content_type(ct))
            }
        })
        .transpose()?
        .flatten();

    let fallback_ext = content_type_ext.unwrap_or("mp4");
    let filename = Url::parse(url)
        .ok()
        .and_then(|u| {
            u.path_segments()
                .and_then(|mut s| s.next_back())
                .map(|s| sanitize_url_filename(s, fallback_ext))
        })
        .unwrap_or_else(|| format!("downloaded_media.{fallback_ext}"));

    let dest = job_dir.join(&filename);
    let mut file = File::create(&dest)
        .map_err(|err| DownloadError::Message(format!("Could not create temp file: {err}")))?;

    let total_bytes = response.content_length().unwrap_or(0);
    let mut downloaded: u64 = 0;
    let mut buf = [0u8; 64 * 1024];
    let mut checked_header = false;
    let mut last_ui_report = Instant::now() - Duration::from_secs(1);

    loop {
        if cancel_flag.load(Ordering::Relaxed) {
            drop(file);
            let _ = fs::remove_file(&dest);
            return Err(DownloadError::Cancelled);
        }

        let n = response
            .read(&mut buf)
            .map_err(|err| DownloadError::Message(format!("Download interrupted: {err}")))?;
        if n == 0 {
            break;
        }
        if !checked_header {
            checked_header = true;
            if payload_looks_like_html(&buf[..n]) {
                drop(file);
                let _ = fs::remove_file(&dest);
                return Err(DownloadError::Message(
                    "URL returned an HTML webpage instead of a direct video or image file."
                        .to_string(),
                ));
            }
        }
        file.write_all(&buf[..n])
            .map_err(|err| DownloadError::Message(format!("Disk write error: {err}")))?;

        downloaded += n as u64;
        if total_bytes > 0 && last_ui_report.elapsed() >= Duration::from_millis(60) {
            last_ui_report = Instant::now();
            let ratio = (downloaded as f32 / total_bytes as f32).clamp(0.0, 1.0);
            send(LoadEvent::Progress(Some(ratio)));
            send(LoadEvent::Status(format!(
                "Downloading... {:.0}%",
                ratio * 100.0
            )));
        }
    }

    Ok((dest, Some(filename)))
}

fn download_with_yt_dlp(
    url: &str,
    job_dir: &Path,
    cancel_flag: &Arc<AtomicBool>,
    send: &(impl Fn(LoadEvent) + Sync),
) -> Result<(PathBuf, Option<String>), DownloadError> {
    send(LoadEvent::Status("Fetching video info via yt-dlp...".to_string()));
    send(LoadEvent::Progress(None));

    let out_template = job_dir.join("clip_%(id)s.%(ext)s");
    let mut cmd = crate::platform::tool_command("yt-dlp");
    if let Some(ff_dir) = crate::platform::ffmpeg_dir() {
        cmd.arg("--ffmpeg-location").arg(ff_dir);
    }
    let mut child = cmd
        .args([
            "--no-playlist",
            "--no-simulate",
            "--newline",
            "--restrict-filenames",
            "--format",
            "bv*+ba/b",
            "--progress-template",
            "download:CLIPATRON_PROG:%(progress._percent_str)s|%(progress._speed_str)s|%(progress._eta_str)s",
            "--print",
            "before_dl:CLIPATRON_TITLE:%(title)s",
            "--print",
            "after_move:CLIPATRON_FILE:%(filepath)s",
            "-o",
        ])
        .arg(&out_template)
        .arg(url)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|err| DownloadError::Message(format!("Failed to launch yt-dlp: {err}")))?;

    let stdout = child.stdout.take();
    let stderr = child.stderr.take();

    let captured_title: Arc<Mutex<Option<String>>> = Arc::new(Mutex::new(None));
    let captured_file: Arc<Mutex<Option<PathBuf>>> = Arc::new(Mutex::new(None));
    let captured_stderr: Arc<Mutex<String>> = Arc::new(Mutex::new(String::new()));

    let stderr_handle = {
        let captured_stderr = Arc::clone(&captured_stderr);
        thread::spawn(move || {
            if let Some(err_stream) = stderr {
                let mut reader = BufReader::new(err_stream);
                let mut buf = String::new();
                let _ = reader.read_to_string(&mut buf);
                if let Ok(mut guard) = captured_stderr.lock() {
                    *guard = buf;
                }
            }
        })
    };

    let (line_tx, line_rx) = mpsc::channel::<String>();
    let stdout_handle = thread::spawn(move || {
        if let Some(out_stream) = stdout {
            let reader = BufReader::new(out_stream);
            for line in reader.lines().map_while(Result::ok) {
                if line_tx.send(line).is_err() {
                    break;
                }
            }
        }
    });

    let exit_status = loop {
        while let Ok(line) = line_rx.try_recv() {
            handle_yt_dlp_line(&line, &captured_title, &captured_file, send);
        }

        if cancel_flag.load(Ordering::Relaxed) {
            let _ = child.kill();
            let _ = child.wait();
            let _ = stdout_handle.join();
            let _ = stderr_handle.join();
            return Err(DownloadError::Cancelled);
        }

        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) => thread::sleep(Duration::from_millis(40)),
            Err(err) => {
                let _ = child.kill();
                let _ = stdout_handle.join();
                let _ = stderr_handle.join();
                return Err(DownloadError::Message(format!(
                    "Error monitoring yt-dlp: {err}"
                )));
            }
        }
    };

    let _ = stdout_handle.join();
    let _ = stderr_handle.join();

    while let Ok(line) = line_rx.try_recv() {
        handle_yt_dlp_line(&line, &captured_title, &captured_file, send);
    }

    if cancel_flag.load(Ordering::Relaxed) {
        return Err(DownloadError::Cancelled);
    }

    if !exit_status.success() {
        let stderr_text = captured_stderr
            .lock()
            .map(|s| s.trim().to_string())
            .unwrap_or_default();
        let last_line = stderr_text
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("yt-dlp failed to download this URL.");
        return Err(DownloadError::Message(last_line.to_string()));
    }

    let title = captured_title.lock().ok().and_then(|g| g.clone());
    if let Some(path) = captured_file.lock().ok().and_then(|g| g.clone()) {
        if path.is_file() {
            return Ok((path, title));
        }
    }

    // Fallback: pick largest completed file in job_dir
    let mut candidates: Vec<PathBuf> = fs::read_dir(job_dir)
        .map_err(|err| DownloadError::Message(format!("Failed reading temp dir: {err}")))?
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| {
            p.is_file()
                && p.extension()
                    .map(|ext| ext != "part" && ext != "ytdl")
                    .unwrap_or(true)
        })
        .collect();

    candidates.sort_by_key(|p| {
        fs::metadata(p)
            .map(|m| std::cmp::Reverse(m.len()))
            .unwrap_or(std::cmp::Reverse(0))
    });

    candidates
        .into_iter()
        .next()
        .map(|p| (p, title))
        .ok_or_else(|| {
            DownloadError::Message("Download finished, but no media file was produced.".to_string())
        })
}

fn handle_yt_dlp_line(
    line: &str,
    captured_title: &Arc<Mutex<Option<String>>>,
    captured_file: &Arc<Mutex<Option<PathBuf>>>,
    send: &impl Fn(LoadEvent),
) {
    let trimmed = line.trim();
    if let Some(title) = trimmed.strip_prefix("CLIPATRON_TITLE:") {
        let title = title.trim();
        if !title.is_empty() && title != "NA" {
            if let Ok(mut guard) = captured_title.lock() {
                *guard = Some(title.to_string());
            }
        }
    } else if let Some(filepath) = trimmed.strip_prefix("CLIPATRON_FILE:") {
        let filepath = filepath.trim();
        if !filepath.is_empty() && filepath != "NA" {
            if let Ok(mut guard) = captured_file.lock() {
                *guard = Some(PathBuf::from(filepath));
            }
        }
    } else if let Some(prog) = trimmed.strip_prefix("CLIPATRON_PROG:") {
        let mut parts = prog.split('|');
        let pct_raw = parts.next().unwrap_or("").trim();
        let speed_raw = parts.next().unwrap_or("").trim();
        let eta_raw = parts.next().unwrap_or("").trim();

        let pct_num = pct_raw.trim_end_matches('%').trim().parse::<f32>().ok();
        if let Some(pct) = pct_num {
            send(LoadEvent::Progress(Some((pct / 100.0).clamp(0.0, 0.99))));
            let mut status = format!("Downloading... {pct:.0}%");
            if !speed_raw.is_empty() && speed_raw != "Unknown B/s" && speed_raw != "NA" {
                status.push_str(&format!("  •  {speed_raw}"));
            }
            if !eta_raw.is_empty() && eta_raw != "Unknown" && eta_raw != "NA" {
                status.push_str(&format!("  •  ETA {eta_raw}"));
            }
            send(LoadEvent::Status(status));
        } else {
            send(LoadEvent::Progress(None));
            send(LoadEvent::Status("Downloading...".to_string()));
        }
    } else if trimmed.starts_with("[Merger]") {
        send(LoadEvent::Progress(None));
        send(LoadEvent::Status("Merging audio and video streams...".to_string()));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn detects_remote_urls() {
        assert!(is_remote_url("https://www.youtube.com/watch?v=dQw4w9WgXcQ"));
        assert!(is_remote_url("http://127.0.0.1:8080/clip.mp4"));
        assert!(!is_remote_url("/home/smith/video.mp4"));
        assert!(!is_remote_url("relative/video.mp4"));
    }

    #[test]
    fn normalizes_local_paths() {
        assert_eq!(
            normalize_local_path("\"/tmp/my video.mp4\""),
            PathBuf::from("/tmp/my video.mp4")
        );
        assert_eq!(
            normalize_local_path("'/tmp/test.mkv'"),
            PathBuf::from("/tmp/test.mkv")
        );
        assert_eq!(
            normalize_local_path("file:///tmp/hello%20world.mp4"),
            PathBuf::from("/tmp/hello world.mp4")
        );
    }

    #[test]
    fn detects_html_payloads_vs_binary_media() {
        assert!(payload_looks_like_html(
            b"<!DOCTYPE html><html><body>hi</body></html>"
        ));
        assert!(payload_looks_like_html(b"  \n<html lang=\"en\">"));
        assert!(!payload_looks_like_html(b"\x00\x00\x00\x18ftypmp42"));
        assert!(!payload_looks_like_html(b"GIF89a\x20\x00"));
    }
}
