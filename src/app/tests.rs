    use super::*;

    #[test]
    fn snaps_timeline_jump_to_exact_video_frame_boundary() {
        let fps = 30.0;
        let snapped = snap_to_exact_frame(1.01, fps);
        assert!((snapped - (30.0 / 30.0)).abs() < 1e-9);
        let snapped2 = snap_to_exact_frame(1.03, fps);
        assert!((snapped2 - (31.0 / 30.0)).abs() < 1e-9);
    }

    #[test]
    fn rotated_rect_hit_test_and_angle_normalization_work() {
        let r = egui::Rect::from_center_size(egui::pos2(100.0, 100.0), Vec2::new(80.0, 20.0));
        // Unrotated: (130, 100) is inside, (100, 130) is outside
        assert!(point_in_rotated_rect(egui::pos2(130.0, 100.0), r, 0.0));
        assert!(!point_in_rotated_rect(egui::pos2(100.0, 130.0), r, 0.0));
        // Rotated 90 degrees: (100, 130) is inside, (130, 100) is outside
        assert!(point_in_rotated_rect(egui::pos2(100.0, 130.0), r, 90.0));
        assert!(!point_in_rotated_rect(egui::pos2(130.0, 100.0), r, 90.0));

        assert!((normalize_deg_signed(270.0) - (-90.0)).abs() < 1e-4);
        assert!((normalize_deg_signed(-270.0) - 90.0).abs() < 1e-4);
        assert!((normalize_deg_signed(180.0) - 180.0).abs() < 1e-4);
    }

    #[test]
    fn drag_drop_never_replaces_loaded_source_clip() {
        let vid = PathBuf::from("/tmp/overlay_clip.mp4");
        let gif = PathBuf::from("/tmp/reaction.gif");
        let png = PathBuf::from("/tmp/sticker.png");
        let mp3 = PathBuf::from("/tmp/sfx.mp3");

        // Empty viewport -> loads initial source
        assert_eq!(
            classify_single_clip_drop(false, std::slice::from_ref(&vid)),
            SingleClipDropAction::LoadInitialSource(vid.clone())
        );

        // Source already loaded -> dropping a video, GIF, image, or audio NEVER replaces source!
        assert_eq!(
            classify_single_clip_drop(true, std::slice::from_ref(&vid)),
            SingleClipDropAction::AddMedia {
                overlays: vec![vid.clone()],
                audios: vec![],
            }
        );
        assert_eq!(
            classify_single_clip_drop(true, std::slice::from_ref(&gif)),
            SingleClipDropAction::AddMedia {
                overlays: vec![gif.clone()],
                audios: vec![],
            }
        );
        assert_eq!(
            classify_single_clip_drop(true, &[vid.clone(), gif.clone(), png.clone(), mp3.clone()]),
            SingleClipDropAction::AddMedia {
                overlays: vec![vid.clone(), gif.clone(), png.clone()],
                audios: vec![mp3.clone()],
            }
        );

        // Dropping onto "+ Add Clip" or Kdenlive Project Bin routes videos/GIFs/images as sequence clips
        let (clips, audios) = classify_add_clip_drop(&[vid.clone(), gif.clone(), png.clone(), mp3.clone()]);
        assert_eq!(clips, vec![vid, gif, png]);
        assert_eq!(audios, vec![mp3]);
    }

    #[test]
    fn decouple_audio_extracts_playable_wav_from_video_source() {
        let dir = tempfile::tempdir().expect("tempdir");
        let vid_path = dir.path().join("sample_with_audio.mp4");
        let wav_path = dir.path().join("decoupled.wav");

        let sample_out = crate::platform::tool_command("ffmpeg")
            .args([
                "-v", "error", "-y",
                "-f", "lavfi", "-i", "color=c=blue:s=160x120:d=2:r=24",
                "-f", "lavfi", "-i", "sine=frequency=440:duration=2",
                "-c:v", "mpeg4", "-q:v", "4",
                "-c:a", "aac", "-b:a", "96k",
                "-shortest",
            ])
            .arg(&vid_path)
            .output()
            .expect("generate fixture video");
        assert!(
            sample_out.status.success(),
            "ffmpeg fixture failed: {}",
            String::from_utf8_lossy(&sample_out.stderr)
        );

        extract_segment_audio_to_wav(&vid_path, 0, &wav_path)
            .expect("extract_segment_audio_to_wav must succeed");
        let dur = probe_audio_duration(&wav_path).expect("decoupled wav must have valid duration");
        assert!(
            (dur - 2.0).abs() < 0.25,
            "expected ~2.0s decoupled WAV duration, got {dur:.3}s"
        );
    }

    #[test]
    fn kdenlive_ui_layout_and_app_settings_roundtrip() {
        let mut s = AppSettings::default();
        s.ui_layout = theme::UiLayoutMode::Kdenlive;
        s.theme_colors = theme::ThemeColors::kdenlive_breeze_dark();
        let json = serde_json::to_string(&s).expect("serialize settings");
        let decoded: AppSettings = serde_json::from_str(&json).expect("deserialize settings");
        assert_eq!(decoded.ui_layout, theme::UiLayoutMode::Kdenlive);
        assert_eq!(decoded.theme_colors, theme::ThemeColors::kdenlive_breeze_dark());
    }

    #[test]
    fn splits_external_audio_and_animated_overlay_with_exact_source_offsets() {
        // 1) Non-looping audio at 1.5x speed spanning [1.0, 5.0], split at 3.0 -> right starts at offset + 2.0*1.5 = 3.5
        let mut aud = ExternalAudioConfig {
            id: 1,
            path: PathBuf::from("/tmp/track.wav"),
            name: "track.wav".to_string(),
            enabled: true,
            mode: ExternalAudioMode::Mix,
            volume: 1.0,
            offset_secs: 0.5,
            source_end_secs: Some(10.0),
            play_at_secs: Some(1.0),
            end_at_secs: Some(5.0),
            audio_duration_secs: Some(10.0),
            playback_speed: 1.5,
            pitch_semitones: 0.0,
            audio_fx: AudioFxSettings::default(),
            loop_audio: false,
        };
        let right_aud = split_external_audio_config(&mut aud, 2, 1.0, 5.0, 3.0)
            .expect("audio split inside span must succeed");
        assert!((aud.play_at_secs.unwrap() - 1.0).abs() < 1e-6);
        assert!((aud.end_at_secs.unwrap() - 3.0).abs() < 1e-6);
        assert!((right_aud.play_at_secs.unwrap() - 3.0).abs() < 1e-6);
        assert!((right_aud.end_at_secs.unwrap() - 5.0).abs() < 1e-6);
        assert!((right_aud.offset_secs - 3.5).abs() < 1e-6);

        // 2) Animated GIF overlay spanning [0.0, 6.0] with 2.0s loop, split at 2.5 -> right wraps to 0.5s
        let frame = image::RgbaImage::from_pixel(4, 4, image::Rgba([255, 0, 0, 255]));
        let mut ov = ImageOverlay::from_rgba_image(
            10,
            "anim.gif".to_string(),
            PathBuf::from("/tmp/anim.gif"),
            frame.clone(),
        );
        let arc_frame = std::sync::Arc::new(frame);
        ov.anim_frames = std::sync::Arc::new(vec![
            crate::overlay::AnimatedOverlayFrame {
                image: arc_frame.clone(),
                start_secs: 0.0,
                duration_secs: 1.0,
            },
            crate::overlay::AnimatedOverlayFrame {
                image: arc_frame,
                start_secs: 1.0,
                duration_secs: 1.0,
            },
        ]);
        ov.anim_duration_secs = 2.0;
        ov.start_secs = Some(0.0);
        ov.end_secs = Some(6.0);
        ov.fade_in_secs = 0.2;
        ov.fade_out_secs = 0.3;
        ov.loop_playback = true;
        ov.entrance_anim = crate::caption::TextAnimationKind::SlideLeft;

        let right_ov = split_image_overlay_item(&mut ov, 11, 0.0, 6.0, 2.5)
            .expect("overlay split inside span must succeed");
        assert!((ov.end_secs.unwrap() - 2.5).abs() < 1e-6);
        assert!((ov.fade_out_secs - 0.0).abs() < 1e-6);
        assert!((right_ov.start_secs.unwrap() - 2.5).abs() < 1e-6);
        assert!((right_ov.end_secs.unwrap() - 6.0).abs() < 1e-6);
        assert!((right_ov.source_start_secs - 0.5).abs() < 1e-6);
        assert_eq!(right_ov.entrance_anim, crate::caption::TextAnimationKind::None);
        assert!((right_ov.fade_in_secs - 0.0).abs() < 1e-6);
    }

    #[test]
    fn overlay_to_saved_roundtrip_and_hash_detects_audio_fx_changes() {
        let mk_shape = || crate::overlay::OverlayShapeConfig {
            kind: crate::overlay::ShapeKind::Rectangle,
            fill_color: [255, 255, 255],
            fill_alpha: 1.0,
            border_color: [0, 0, 0],
            border_width: 0.08,
            length_ratio: 1.0,
            corner_radius: 0.15,
            star_points: 5,
        };
        let mut ov = ImageOverlay::from_shape(1, mk_shape());
        ov.playback_speed = 1.75;
        ov.source_start_secs = 0.5;
        ov.source_end_secs = Some(4.25);
        ov.audio_fx.bass_db = 9.0;
        ov.audio_fx.echo_mix = 0.4;

        let hash_of = |o: &ImageOverlay| -> u64 {
            let mut h = std::collections::hash_map::DefaultHasher::new();
            o.hash_into(&mut h);
            h.finish()
        };

        let h1 = hash_of(&ov);
        let saved = ov.to_saved();

        let mut restored = ImageOverlay::from_shape(1, mk_shape());
        restored.apply_saved(saved);
        assert!((restored.playback_speed - 1.75).abs() < 1e-6);
        assert!((restored.source_start_secs - 0.5).abs() < 1e-6);
        assert_eq!(restored.source_end_secs, Some(4.25));
        assert!((restored.audio_fx.bass_db - 9.0).abs() < 1e-6);
        assert_eq!(hash_of(&restored), h1);

        // Mutating audio_fx or shape must change the fingerprint hash for undo/autosave dirty tracking
        restored.audio_fx.bass_db = 12.0;
        let h2 = hash_of(&restored);
        assert_ne!(h1, h2, "hash_into must detect audio_fx changes");

        if let Some(shape) = restored.shape.as_mut() {
            shape.fill_color = [10, 200, 30];
        }
        let h3 = hash_of(&restored);
        assert_ne!(h2, h3, "hash_into must detect vector shape edits");
    }


