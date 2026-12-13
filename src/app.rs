use std::path::PathBuf;
use std::sync::mpsc;
use std::thread;

use eframe::egui::{
    self, Align, Align2, Color32, CornerRadius, Frame, Id, Key, Layout, Margin, Modifiers,
    ProgressBar, RichText, Sense, Stroke, Vec2,
};
use tempfile::TempDir;

use crate::loader::{start_load, LoadEvent, LoadHandle};
use crate::media::format_timestamp;
use crate::player::VideoPlayer;

const VIDEO_EXTENSIONS: &[&str] = &[
    "mp4", "mkv", "webm", "mov", "avi", "m4v", "flv", "wmv", "ts", "gif",
];

enum BannerState {
    Hidden,
    Loading { message: String, progress: Option<f32> },
    Error(String),
}

pub struct ClipatronApp {
    source_input: String,
    focus_source_next_frame: bool,

    temp_dir: Option<TempDir>,
    job_counter: u32,

    active_load: Option<LoadHandle>,
    banner: BannerState,

    file_dialog_rx: Option<mpsc::Receiver<Option<PathBuf>>>,
    last_browse_dir: Option<PathBuf>,

    player: VideoPlayer,
    scrubbing: bool,
    scrub_value: f64,
}

impl ClipatronApp {
    pub fn new(cc: &eframe::CreationContext<'_>) -> Self {
        apply_dark_theme(&cc.egui_ctx);

        let temp_dir = tempfile::Builder::new()
            .prefix("clipatron9000_")
            .tempdir()
            .ok();

        Self {
            source_input: String::new(),
            focus_source_next_frame: false,
            temp_dir,
            job_counter: 0,
            active_load: None,
            banner: BannerState::Hidden,
            file_dialog_rx: None,
            last_browse_dir: std::env::var_os("HOME")
                .or_else(|| std::env::var_os("USERPROFILE"))
                .map(PathBuf::from),
            player: VideoPlayer::new(),
            scrubbing: false,
            scrub_value: 0.0,
        }
    }

    fn is_loading(&self) -> bool {
        self.active_load.is_some()
    }

    fn next_job_dir(&mut self) -> PathBuf {
        self.job_counter += 1;
        if let Some(root) = &self.temp_dir {
            root.path().join(format!("source_{:03}", self.job_counter))
        } else {
            std::env::temp_dir().join(format!("clipatron9000_source_{:03}", self.job_counter))
        }
    }

    fn trigger_load(&mut self, source: String, ctx: &egui::Context) {
        if self.is_loading() {
            return;
        }
        let cleaned = source.trim().to_string();
        if cleaned.is_empty() {
            self.banner = BannerState::Error(
                "Enter a local file path or video URL first.".to_string(),
            );
            return;
        }

        let job_dir = self.next_job_dir();
        self.banner = BannerState::Loading {
            message: "Preparing video...".to_string(),
            progress: None,
        };
        self.active_load = Some(start_load(cleaned, job_dir, ctx.clone()));
    }

    fn cancel_load(&mut self) {
        if let Some(handle) = &self.active_load {
            handle.cancel();
            self.banner = BannerState::Loading {
                message: "Cancelling...".to_string(),
                progress: None,
            };
        }
    }

    fn open_file_picker(&mut self, ctx: &egui::Context) {
        if self.is_loading() || self.file_dialog_rx.is_some() {
            return;
        }

        let (tx, rx) = mpsc::channel();
        let initial_dir = self.last_browse_dir.clone();
        let ctx_clone = ctx.clone();

        thread::spawn(move || {
            let mut dialog = rfd::FileDialog::new()
                .set_title("Select Video File")
                .add_filter("Video Files", VIDEO_EXTENSIONS)
                .add_filter("All Files", &["*"]);
            if let Some(dir) = initial_dir {
                if dir.is_dir() {
                    dialog = dialog.set_directory(dir);
                }
            }
            let picked = dialog.pick_file();
            let _ = tx.send(picked);
            ctx_clone.request_repaint();
        });

        self.file_dialog_rx = Some(rx);
    }

    fn poll_background_tasks(&mut self, ctx: &egui::Context) {
        // Poll native file picker result
        if let Some(rx) = &self.file_dialog_rx {
            match rx.try_recv() {
                Ok(Some(path)) => {
                    self.file_dialog_rx = None;
                    if let Some(parent) = path.parent() {
                        self.last_browse_dir = Some(parent.to_path_buf());
                    }
                    let path_str = path.display().to_string();
                    self.source_input = path_str.clone();
                    self.trigger_load(path_str, ctx);
                }
                Ok(None) | Err(mpsc::TryRecvError::Disconnected) => {
                    self.file_dialog_rx = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }

        // Poll active video load/download worker
        let mut finish_load = false;
        let mut loaded_media = None;
        let mut failed_msg = None;
        let mut was_cancelled = false;

        if let Some(handle) = &self.active_load {
            loop {
                match handle.try_recv() {
                    Ok(LoadEvent::Status(msg)) => {
                        let current_prog = match &self.banner {
                            BannerState::Loading { progress, .. } => *progress,
                            _ => None,
                        };
                        self.banner = BannerState::Loading {
                            message: msg,
                            progress: current_prog,
                        };
                    }
                    Ok(LoadEvent::Progress(prog)) => {
                        let current_msg = match &self.banner {
                            BannerState::Loading { message, .. } => message.clone(),
                            _ => "Loading...".to_string(),
                        };
                        self.banner = BannerState::Loading {
                            message: current_msg,
                            progress: prog,
                        };
                    }
                    Ok(LoadEvent::Loaded(info)) => {
                        loaded_media = Some(info);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Failed(err)) => {
                        failed_msg = Some(err);
                        finish_load = true;
                        break;
                    }
                    Ok(LoadEvent::Cancelled) => {
                        was_cancelled = true;
                        finish_load = true;
                        break;
                    }
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => {
                        finish_load = true;
                        break;
                    }
                }
            }
        }

        if finish_load {
            self.active_load = None;
        }

        if let Some(info) = loaded_media {
            self.banner = BannerState::Hidden;
            ctx.send_viewport_cmd(egui::ViewportCommand::Title(format!(
                "CLIPATRON9000 — {}",
                info.title
            )));
            self.scrubbing = false;
            self.scrub_value = 0.0;
            self.player.load(info, ctx);
        } else if let Some(err) = failed_msg {
            self.banner = BannerState::Error(err);
        } else if was_cancelled {
            self.banner = BannerState::Hidden;
        }

        if let Some(err) = self.player.take_error() {
            self.banner = BannerState::Error(err);
        }
    }

    fn handle_shortcuts_and_drops(&mut self, ctx: &egui::Context) {
        // Drag-and-drop local files onto window
        let dropped = ctx.input(|i| i.raw.dropped_files.clone());
        if let Some(file) = dropped.first() {
            if let Some(path) = &file.path {
                let path_str = path.display().to_string();
                self.source_input = path_str.clone();
                self.trigger_load(path_str, ctx);
            }
        }

        // Global shortcuts
        let open_pressed = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::O));
        if open_pressed {
            self.open_file_picker(ctx);
        }

        let focus_bar = ctx.input_mut(|i| i.consume_key(Modifiers::COMMAND, Key::L));
        if focus_bar {
            self.focus_source_next_frame = true;
        }

        // Playback shortcuts (disabled while typing inside text input)
        if !ctx.wants_keyboard_input() && self.player.has_media() {
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Space)) {
                self.player.toggle_play_pause(ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Comma)) {
                self.player.step_frames(-1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Period)) {
                self.player.step_frames(1, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowLeft)) {
                self.player.seek_relative(-5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::ArrowRight)) {
                self.player.seek_relative(5.0, ctx);
            }
            if ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::M)) {
                self.player.toggle_mute();
            }
        }
    }

    fn render_top_panel(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::top("source_panel")
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(20, 22, 26))
                    .inner_margin(Margin::symmetric(14, 12)),
            )
            .show(ctx, |ui| {
                // Source bar card
                Frame::new()
                    .fill(Color32::from_rgb(28, 31, 38))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 47, 58)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(
                                RichText::new("Source")
                                    .strong()
                                    .color(Color32::from_rgb(154, 163, 178)),
                            );

                            let loading = self.is_loading();
                            let browse_width = 96.0;
                            let action_width = 84.0;
                            let input_width =
                                (ui.available_width() - browse_width - action_width - 20.0)
                                    .max(180.0);

                            let input_id = Id::new("source_url_or_path_input");
                            let response = ui.add_enabled(
                                !loading,
                                egui::TextEdit::singleline(&mut self.source_input)
                                    .id(input_id)
                                    .desired_width(input_width)
                                    .hint_text("Paste a video URL (YouTube, direct link, etc.) or enter a local file path..."),
                            );

                            if self.focus_source_next_frame {
                                response.request_focus();
                                self.focus_source_next_frame = false;
                            }

                            if response.lost_focus()
                                && ui.input(|i| i.key_pressed(Key::Enter))
                            {
                                let src = self.source_input.clone();
                                self.trigger_load(src, ctx);
                            }

                            let browse_btn = ui.add_enabled(
                                !loading && self.file_dialog_rx.is_none(),
                                egui::Button::new("Browse...")
                                    .min_size(Vec2::new(browse_width, 28.0)),
                            );
                            if browse_btn.on_hover_text("Choose a local video file (Ctrl+O)").clicked() {
                                self.open_file_picker(ctx);
                            }

                            if loading {
                                let cancel_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Cancel").strong().color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(185, 56, 56))
                                    .min_size(Vec2::new(action_width, 28.0)),
                                );
                                if cancel_btn.clicked() {
                                    self.cancel_load();
                                }
                            } else {
                                let load_btn = ui.add(
                                    egui::Button::new(
                                        RichText::new("Load").strong().color(Color32::WHITE),
                                    )
                                    .fill(Color32::from_rgb(47, 111, 235))
                                    .min_size(Vec2::new(action_width, 28.0)),
                                );
                                if load_btn.clicked() {
                                    let src = self.source_input.clone();
                                    self.trigger_load(src, ctx);
                                }
                            }
                        });
                    });

                // Inline loading / error banner
                match &self.banner {
                    BannerState::Hidden => {}
                    BannerState::Loading { message, progress } => {
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(Color32::from_rgb(25, 34, 51))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(43, 69, 112)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.spinner();
                                    ui.label(message);
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if let Some(p) = progress {
                                            ui.add(
                                                ProgressBar::new(*p)
                                                    .desired_width(200.0)
                                                    .desired_height(12.0),
                                            );
                                        }
                                    });
                                });
                            });
                    }
                    BannerState::Error(err) => {
                        let err_text = err.clone();
                        let mut dismiss = false;
                        ui.add_space(8.0);
                        Frame::new()
                            .fill(Color32::from_rgb(46, 25, 28))
                            .stroke(Stroke::new(1.0_f32, Color32::from_rgb(110, 45, 53)))
                            .corner_radius(CornerRadius::same(8))
                            .inner_margin(Margin::symmetric(12, 8))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(
                                        RichText::new(err_text)
                                            .color(Color32::from_rgb(248, 190, 195)),
                                    );
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if ui.small_button("Dismiss").clicked() {
                                            dismiss = true;
                                        }
                                    });
                                });
                            });
                        if dismiss {
                            self.banner = BannerState::Hidden;
                        }
                    }
                }
            });
    }

    fn render_bottom_panel(&mut self, ctx: &egui::Context) {
        egui::TopBottomPanel::bottom("controls_and_meta_panel")
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(20, 22, 26))
                    .inner_margin(Margin::symmetric(14, 10)),
            )
            .show(ctx, |ui| {
                // Playback controls card
                Frame::new()
                    .fill(Color32::from_rgb(28, 31, 38))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 47, 58)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 10))
                    .show(ui, |ui| {
                        let has_media = self.player.has_media();
                        let duration = self.player.duration_secs().max(0.0);

                        // Timeline seek row
                        ui.horizontal(|ui| {
                            let displayed_pos = if self.scrubbing {
                                self.scrub_value
                            } else {
                                self.player.position_secs()
                            };
                            let displayed_frame = if self.scrubbing {
                                (self.scrub_value * self.player.fps()).round().max(0.0) as u64
                            } else {
                                self.player.current_frame()
                            };

                            ui.monospace(format!(
                                "{}  f{}",
                                format_timestamp(displayed_pos, true),
                                displayed_frame
                            ));

                            let mut slider_val = displayed_pos;
                            let slider_width = (ui.available_width() - 96.0).max(120.0);
                            ui.spacing_mut().slider_width = slider_width;

                            let slider_resp = ui.add_enabled(
                                has_media && duration > 0.0,
                                egui::Slider::new(&mut slider_val, 0.0..=duration.max(0.001))
                                    .show_value(false),
                            );

                            if slider_resp.drag_started() {
                                self.scrubbing = true;
                                self.scrub_value = slider_val;
                            } else if slider_resp.dragged() {
                                self.scrubbing = true;
                                self.scrub_value = slider_val;
                            } else if slider_resp.drag_stopped() {
                                self.scrubbing = false;
                                self.player.seek_to(slider_val, ctx);
                            } else if slider_resp.changed() {
                                self.player.seek_to(slider_val, ctx);
                            }

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                ui.monospace(format_timestamp(duration, true));
                            });
                        });

                        ui.add_space(6.0);

                        // Buttons + track selectors + volume row
                        let audio_tracks = self
                            .player
                            .media_info()
                            .map(|m| m.audio_tracks.clone())
                            .unwrap_or_default();
                        let subtitle_tracks = self
                            .player
                            .media_info()
                            .map(|m| m.subtitle_tracks.clone())
                            .unwrap_or_default();

                        let mut next_audio = self.player.selected_audio_track();
                        let mut next_subtitle = self.player.selected_subtitle_track();

                        ui.horizontal(|ui| {
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek backward 5s (Left Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(-5.0, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("-1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Previous frame (,)")
                                .clicked()
                            {
                                self.player.step_frames(-1, ctx);
                            }

                            let play_label = if self.player.is_playing() {
                                "Pause"
                            } else {
                                "Play"
                            };
                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new(RichText::new(play_label).strong())
                                        .min_size(Vec2::new(62.0, 28.0)),
                                )
                                .on_hover_text("Play / Pause (Space)")
                                .clicked()
                            {
                                self.player.toggle_play_pause(ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+1f").min_size(Vec2::new(40.0, 28.0)),
                                )
                                .on_hover_text("Next frame (.)")
                                .clicked()
                            {
                                self.player.step_frames(1, ctx);
                            }

                            if ui
                                .add_enabled(
                                    has_media,
                                    egui::Button::new("+5s").min_size(Vec2::new(42.0, 28.0)),
                                )
                                .on_hover_text("Seek forward 5s (Right Arrow)")
                                .clicked()
                            {
                                self.player.seek_relative(5.0, ctx);
                            }

                            ui.separator();

                            // Audio track selector
                            ui.label(
                                RichText::new("Audio")
                                    .size(12.0)
                                    .color(Color32::from_rgb(154, 163, 178)),
                            );
                            let audio_selected_label = match next_audio {
                                Some(idx) => audio_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "None".to_string()),
                                None => "None".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !audio_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("audio_track_combo")
                                    .width(120.0)
                                    .selected_text(audio_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_audio, None, "None");
                                        for track in &audio_tracks {
                                            ui.selectable_value(
                                                &mut next_audio,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            ui.add_space(4.0);

                            // Subtitle track selector
                            ui.label(
                                RichText::new("Subs")
                                    .size(12.0)
                                    .color(Color32::from_rgb(154, 163, 178)),
                            );
                            let sub_selected_label = match next_subtitle {
                                Some(idx) => subtitle_tracks
                                    .get(idx)
                                    .map(|t| t.label())
                                    .unwrap_or_else(|| "Off".to_string()),
                                None => "Off".to_string(),
                            };
                            ui.add_enabled_ui(has_media && !subtitle_tracks.is_empty(), |ui| {
                                egui::ComboBox::from_id_salt("subtitle_track_combo")
                                    .width(120.0)
                                    .selected_text(sub_selected_label)
                                    .show_ui(ui, |ui| {
                                        ui.selectable_value(&mut next_subtitle, None, "Off");
                                        for track in &subtitle_tracks {
                                            ui.selectable_value(
                                                &mut next_subtitle,
                                                Some(track.track_index),
                                                track.label(),
                                            );
                                        }
                                    });
                            });

                            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                let mut vol = self.player.volume() * 100.0;
                                ui.spacing_mut().slider_width = 90.0;
                                if ui
                                    .add(
                                        egui::Slider::new(&mut vol, 0.0..=100.0)
                                            .show_value(false),
                                    )
                                    .on_hover_text(format!("Volume: {:.0}%", vol))
                                    .changed()
                                {
                                    self.player.set_volume(vol / 100.0);
                                }

                                let mute_label =
                                    if self.player.is_muted() || self.player.volume() == 0.0 {
                                        "Unmute"
                                    } else {
                                        "Mute"
                                    };
                                if ui
                                    .add(
                                        egui::Button::new(mute_label)
                                            .min_size(Vec2::new(58.0, 28.0)),
                                    )
                                    .on_hover_text("Mute / Unmute (M)")
                                    .clicked()
                                {
                                    self.player.toggle_mute();
                                }
                            });
                        });

                        if next_audio != self.player.selected_audio_track() {
                            self.player.set_audio_track(next_audio, ctx);
                        }
                        if next_subtitle != self.player.selected_subtitle_track() {
                            self.player.set_subtitle_track(next_subtitle, ctx);
                        }
                    });

                ui.add_space(8.0);

                // Metadata strip
                Frame::new()
                    .fill(Color32::from_rgb(28, 31, 38))
                    .stroke(Stroke::new(1.0_f32, Color32::from_rgb(42, 47, 58)))
                    .corner_radius(CornerRadius::same(8))
                    .inner_margin(Margin::symmetric(12, 7))
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            if let Some(info) = self.player.media_info() {
                                ui.label(RichText::new(&info.title).strong())
                                    .on_hover_text(info.path.display().to_string());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(info.summary())
                                            .monospace()
                                            .size(12.0)
                                            .color(Color32::from_rgb(154, 163, 178)),
                                    );
                                });
                            } else {
                                ui.label(RichText::new("Ready").strong());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(
                                        RichText::new(
                                            "Space: Play/Pause  •  , / .: ±1 Frame  •  Left/Right: ±5s  •  Ctrl+O: Open",
                                        )
                                        .size(12.0)
                                        .color(Color32::from_rgb(130, 138, 154)),
                                    );
                                });
                            }
                        });
                    });
            });
    }

    fn render_viewport(&mut self, ctx: &egui::Context) {
        egui::CentralPanel::default()
            .frame(
                Frame::new()
                    .fill(Color32::from_rgb(20, 22, 26))
                    .inner_margin(Margin::symmetric(14, 0)),
            )
            .show(ctx, |ui| {
                let outer_rect = ui.available_rect_before_wrap();
                let painter = ui.painter();
                painter.rect(
                    outer_rect,
                    CornerRadius::same(8),
                    Color32::from_rgb(11, 12, 15),
                    Stroke::new(1.0_f32, Color32::from_rgb(42, 47, 58)),
                    egui::StrokeKind::Inside,
                );

                let inner_rect = outer_rect.shrink(6.0);

                if let Some(texture) = self.player.texture() {
                    let tex_size = texture.size_vec2();
                    let scale = (inner_rect.width() / tex_size.x)
                        .min(inner_rect.height() / tex_size.y);
                    let display_size = tex_size * scale;
                    let image_rect = egui::Rect::from_center_size(inner_rect.center(), display_size);

                    painter.image(
                        texture.id(),
                        image_rect,
                        egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0)),
                        Color32::WHITE,
                    );

                    // Click video surface to toggle play/pause
                    let click_resp = ui.interact(
                        outer_rect,
                        Id::new("video_viewport_click"),
                        Sense::click(),
                    );
                    if click_resp.clicked() {
                        self.player.toggle_play_pause(ctx);
                    }
                } else if self.player.has_media() {
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        "Decoding first frame...",
                        egui::FontId::proportional(15.0),
                        Color32::from_rgb(154, 163, 178),
                    );
                } else {
                    painter.text(
                        inner_rect.center() - Vec2::new(0.0, 16.0),
                        Align2::CENTER_CENTER,
                        "No Video Loaded",
                        egui::FontId::proportional(20.0),
                        Color32::from_rgb(207, 213, 224),
                    );
                    painter.text(
                        inner_rect.center() + Vec2::new(0.0, 14.0),
                        Align2::CENTER_CENTER,
                        "Paste a video URL or local path above, click Browse, or drop a video file here.",
                        egui::FontId::proportional(13.0),
                        Color32::from_rgb(125, 133, 151),
                    );
                }

                // Drag-over visual highlight
                let hovering_files = ctx.input(|i| !i.raw.hovered_files.is_empty());
                if hovering_files {
                    painter.rect(
                        outer_rect,
                        CornerRadius::same(8),
                        Color32::from_rgba_unmultiplied(47, 111, 235, 45),
                        Stroke::new(2.0_f32, Color32::from_rgb(79, 140, 255)),
                        egui::StrokeKind::Inside,
                    );
                    painter.text(
                        inner_rect.center(),
                        Align2::CENTER_CENTER,
                        "Drop video file to load",
                        egui::FontId::proportional(22.0),
                        Color32::WHITE,
                    );
                }
            });
    }
}

impl eframe::App for ClipatronApp {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll_background_tasks(ctx);
        self.handle_shortcuts_and_drops(ctx);
        self.player.tick(ctx);

        self.render_top_panel(ctx);
        self.render_bottom_panel(ctx);
        self.render_viewport(ctx);
    }

    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if let Some(handle) = &self.active_load {
            handle.cancel();
        }
        self.player.unload();
        self.temp_dir.take();
    }
}

fn apply_dark_theme(ctx: &egui::Context) {
    let mut visuals = egui::Visuals::dark();
    visuals.window_fill = Color32::from_rgb(20, 22, 26);
    visuals.panel_fill = Color32::from_rgb(20, 22, 26);
    visuals.extreme_bg_color = Color32::from_rgb(18, 20, 26);
    visuals.selection.bg_fill = Color32::from_rgb(47, 111, 235);
    visuals.widgets.inactive.bg_fill = Color32::from_rgb(38, 43, 54);
    visuals.widgets.hovered.bg_fill = Color32::from_rgb(48, 54, 69);
    visuals.widgets.active.bg_fill = Color32::from_rgb(33, 38, 48);
    ctx.set_visuals(visuals);
}
