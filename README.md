> This project is fully AI written, I've done a grand total of zero coding, just iterated through the releases many times to get it into a very usable and functional state. The name, ideas, and app icon is mine, the rest is AI doing the coding.

# CLIPATRON9000

**Single-binary, zero-dependency video clipper, meme/caption editor, multi-track timeline, batch converter, and GIF/WebP/AVIF/APNG combiner.**

![CLIPATRON9000 Main Editor](docs/screenshots/main_editor.png)

## Highlights

- **Single zero-dependency binary**: Shipped binaries bundle FFmpeg, FFprobe, yt-dlp (`bundled-ffmpeg` feature), multilingual fallback fonts, 27 built-in display fonts, and 5 real emoji packs — no runtime installs required.
- **Garfield Orange & Black Theme**: Clean high-contrast dark obsidian & vivid orange workspace with crisp orange highlights, subtle viewfinder framing, and distraction-free controls.
- **Direct downloads**: Releases ship as direct executables / DMGs / AppImage (`CLIPATRON9000-windows-x86_64.exe`, `.dmg`, Linux ELF / AppImage) — never wrapped in `.zip` files.

---

## Modes

Switch modes from the top navigation bar:

1. **Clip Editor (default)** — Multi-clip video/GIF/image/audio editing, timeline cutting, freeze frames, effects, text/captions, per-overlay effects, audio mixing, and MP4/MKV/WebM/AV1/GIF/WebP/AVIF/APNG export.
2. **Batch Editor** — Crawl nested directories for videos, animated GIFs/WebPs, and self-contained image sequences (`001.png`–`050.png`). Preview frames, click into sequences to exclude individual frames, **Shift+Click** to toggle items on/off en masse, trim transparency, customize output filenames, apply per-item text/images, and target a file size.
3. **Combine** — Merge multiple GIFs/images/videos into one animated output in **Side-by-Side**, **Stacked**, **Grid**, or **Freeform** canvas layouts with flip/mirror, rotation, scaling, drag-positioning, and automatic loop-sync speed matching.

---

## Clip Editor Features

### Timeline & Multi-Clip Editing
- **Load paused**: Videos open paused on frame 0 (no autoplay). You can also launch directly with a file path (`clipatron9000 path/to/video.mp4`).
- **Smart Overlay Length**: Newly added video/GIF overlays default to their own natural clip duration (clamped to clip end) instead of stretching across the entire main clip.
- **Split, Cut Out & Insert**: Split the main clip at the playhead (`Split`), remove the `[Start..Finish]` selection as a jump cut (`Cut Out`), or insert another video/GIF/image directly between split halves (`Insert Clip`).
- **Freeze Frames**: Enter a hold duration (up to `3600s`) and click `Freeze` to pause on the current frame and extend it seamlessly.
- **Still Images as Clips**: Load PNG/JPG/WebP/BMP files as timeline clips with an editable `Duration (s)` input.
- **Bake Speed Zones into Segments**: Click **Bake into Segment** on any Speed Zone (in the FX/Spd tab) to split the main clip at `[start, end]`, create a separate sped-up/slowed-down clip segment, and remove the speed zone from the timeline.
- **Snap Markers & Magnetic Snapping**: Press `M` or click `+ Marker` to place snap markers along the timeline, and **right-click directly on a marker** to remove it. Dragging or resizing timeline bars magnetically snaps both left and right edges to the playhead, markers, trim bounds, and segment cuts (hold `Ctrl` to bypass).
- **Direct Selection, Deselect & Context Menus**:
  - Click any timeline bar directly (overlays, audio, mute regions, text, effects, speed zones, timed audio FX) to select it, or click **VIDEO** in the top-left of the timeline to deselect everything.
  - `Alt+Click` jumps the playhead to an item's **start** frame; `Shift+Alt+Click` jumps to its **end** frame.
  - Right-click video, overlay, or audio bars for quick Timeline Start/End/Length (`Now` buttons), Internal Source Start/End cropping, Speed, Duplicate, Delete, and **Open Item Timeline (Effects)...** for editing per-overlay effects directly.
  - Press `Backspace` / `Delete` to remove hovered or selected overlays, clips, effects, audio, or text items directly.
- **`Now` Buttons Everywhere**: Every time-based field supports instant playhead capture via `Now`.
- **Full Undo / Redo & Copy / Paste**: `Ctrl+Z` / `Ctrl+Y` tracks the entire editor state (segments, markers, speed zones, effects, overlay effects, audio FX, text, and export settings); `Ctrl+C` / `Ctrl+V` duplicates overlays, audio, effects, and text **with all applied transforms, keyframes, item effects, styles, and audio FX intact**.
- **Per-Overlay Effects & Item Timelines**: Apply visual effects individually to any overlaid video, GIF, or image (with alpha transparency preserved on PNG/GIF overlays) and adjust them on their own dedicated **Item Timeline**.

### Drag-and-Drop Safety
- Dragging media onto an empty viewport loads it as the initial source clip.
- Dragging videos, GIFs, or images onto the viewport when a source clip is **already loaded** always adds them as overlays — never replacing your source clip.

---

## Visual Effects & Live Preview

Every effect previews live in the viewport (including audio effects!) and matches FFmpeg export:

- **Unified Zoom**: Choose **Instant Zoom** or set independent **Zoom In** / **Zoom Out** ramp durations, with **Focus X / Y** and a one-click **Pick on Video** cursor tool.
- **Interactive Select Zone (Targeted Area)**: Enable **Targeted Area** on pixel effects (`Grayscale`, `Invert`, `Blur`, `RGB Split`, `Color Shift`, `Pixelate`, `Film Grain`) and click **Select Zone** to draw the target rectangle directly on the video viewport.
- **Special & Stylized FX**:
  - **Color Shift**: Full-frame post-composite temperature (`cool ↔ warm`), Hue rotation (`-180°..+180°`), and color tint mix applied across the main video and overlays (or restricted to a Targeted Area when toggled on).
  - **Pixelate**: Adjustable mosaic block size (full screen or targeted region).
  - **Film Grain**: Animated analog film noise.
  - **Bounce**: Smooth vertical bounce motion (global or per-item).
  - **Nightmare Mode**: Extreme post-composite cursed visuals applied over video, overlays, and text, paired with intensity-scaled cursed distorted audio (pitch drop, bitcrush, overdrive, bass slam, vibrato, echo) in both live preview and export.
  - **Heaven Mode**: Radiant golden-white bloom scaling smoothly all the way past 300% into blinding divine overexposure, paired with intensity-scaled cathedral reverb/chorus/shimmer audio in both live preview and export.
  - **Lost Media**: Authentic degraded VHS/CRT archival broadcast look (color-under chroma bleed, faded tint, lifted blacks) with individual toggles for **Scanlines**, **Video Artifacts** (bottom head-switching skew band, top flagging, timebase wobble, tracking tears, and random horizontal tape oxide dropouts), and **Random Noise** (luminance + multicolored chroma snow), paired with intensity-scaled muffled warbled VHS tape audio in both live preview and export.
- **Fade In / Fade Out**: Optional `Black out before/after fade` toggle (defaults OFF so pre/post frames remain normal video).
- **Main Clip Only Toggle on All Effects**: Every visual & audio effect can be toggled between **All Layers** (default, affecting main clip + overlays + text) and **Main Clip Only** (leaving overlays/sub-clips and text untouched).
- **All FX on Text & Overlays**: Apply visual effects and timed transforms directly to text layers and individual video/GIF/image overlays.

---

## Audio Mixing FX (Paintable Timeline Sections + Whole-Track Racks)

- **Paintable Timed Audio FX on Timeline**: Create timed Audio FX sections (`Bass`, `Distort`, `Bitcrush`, `Echo`, `Radio`, `Pitch`, `Reverse`, `Flanger`, `Tremolo`, `Treble`) and drag/paint them directly on the timeline targeting **Main Clip Only**, **All Audio**, or any specific **Sub-Clip** (external audio track or video overlay) — working in both live preview and export.
- **Whole-Track Audio Mixing FX**: Also available in collapsible **Audio Mixing FX** racks on **Source Audio**, **External Audio**, and **Video Overlay Audio**:
- Volume boost (beyond 200%) & pitch shift (`-48` to `+48` semitones)
- Bass / Treble EQ (`-24 dB` to `+36 dB`)
- Echo (mix + delay ms)
- Distortion & Bitcrush
- Radio bandpass filter, Flanger, Tremolo (`Hz`), and Reverse

---

## Text, Captions, Fonts & Emojis

- **Banner Positions**: Place banner captions **Above** (default), **Below**, **Left**, or **Right** of the video (live preview + FFmpeg `vstack`/`hstack`).
- **Unified Per-Block Font & Style Controls**: Each text block (Banner, Top/Bottom, Primary Freeform, and Extra Freeform items) has one clean collapsible **Font & Style** menu with independent font, Emoji pack dropdown, Bold/Italic/Underline/Strikethrough, CAPS toggle, alignment (`Left`/`Center`/`Right`), and per-block color/outline.
- **Freeform Background Box & Glyph Outline Toggle**: Add a tinted padded background box behind freeform text, and toggle **Outline Emojis** OFF to keep emojis clean without heavy outlines around them.
- **Text Animations**: `Slam Top`, `Slam Bottom`, `Slide Left`, `Slide Right`, `Pop In`, `Typewriter`, and `Bounce` with adjustable duration — working live in preview and exported at full FPS.
- **Full-FPS Animated Text Export**: Animated/shaking/transforming text renders via a raw RGBA pipe directly into a lossless FFV1 `.mkv` at your exact target/output FPS (no 24fps or 360-frame cap, no APNG millisecond rounding drift).
- **27 Built-in Fonts + System Font Scanner**:
  - Core: Condensed Bold, Impact Black, Modern Sans Bold, Classic Serif Bold
  - Wild Display (OFL / Apache 2.0): **Bangers**, **Creepster**, **Rubik Glitch**, **Nosifer**, **Butcherman**, **Metal Mania**, **Press Start 2P**, **Permanent Marker**, **Unifraktur Maguntia**, **Bungee Shade**
  - Novelty / Personal-Use Display (from `1001fonts.com`): **Hells Kittchen Devil God**, **Earwig Factory**, **Beachday** (Bubble), **Cowboy Outlaw** (Western), **Aesthetic Bingo** (Retro Groovy), **Crayon Libre** (Crayon), **Hero King** (Comic Hero), **Glitch Goblin**, **Frightmare**, **Cyberwave 2000**, **Kramerized**, **Mango Scribble**, **Facon** *(personal-use fonts credited to their respective authors)*
  - Plus complete multilingual, symbol, and math fallback fonts embedded directly in the binary.
- **5 Real Bundled Emoji Packs**: **Noto 3D Color**, **Noto Color 2D**, **Twemoji**, **OpenMoji Sketch**, and **Noto Monochrome**.

---

## Output & Lossless Export

- **Codecs**: H.264, H.265/HEVC, VP9, AV1 (`libsvtav1` / `libaom-av1`), FFV1, plus Audio-Only (`MP3`, `WAV`, `FLAC`, `OGG`, `M4A`).
- **Animated Image Formats**: GIF (via `gifski`), Animated WebP (with smooth live export progress), AVIF, and APNG.
- **True Lossless Verification**: Lossless WebP forces `-pix_fmt bgra -lossless 1 -quality 100` (avoiding lossy 4:2:0 chroma conversion), and lossless video modes preserve `yuv444p`/`gbrp`/`bgra` pixel formats.
- **Output FPS Control**: Select `Auto` (matches source / highest overlay FPS up to 240 FPS), `24`, `30`, `48`, `60`, or type any custom FPS (`1..=240`).
- **Target Filesize**: Built-in presets (including 15 MB) with an optional `Allow resolution resize` toggle (unchecked = keep resolution and target bitrate directly).
- **Session Autosave & Recovery**: When an unsaved autosave exists on launch, CLIPATRON9000 prompts with a modal dialog (**Yes — Restore Session** / **No — Start Fresh (Wipe)**). Clicking **New** wipes everything across Clip Editor, Batch Editor, Combine Mode, markers, and autosaves.

---

## Keyboard Shortcuts

| Shortcut | Action |
|---|---|
| `Space` | Play / Pause |
| `,` / `.` | Step backward / forward 1 frame |
| `Left` / `Right` | Seek ±5 seconds |
| `I` / `O` | Set Start / Finish at playhead |
| `M` | Toggle timeline snap marker at playhead |
| `Shift+M` | Mute / unmute preview audio |
| `Alt+Click` | Jump playhead to timeline item **start** |
| `Shift+Alt+Click` | Jump playhead to timeline item **end** |
| `Ctrl+Z` / `Ctrl+Y` | Undo / Redo |
| `Ctrl+C` / `Ctrl+V` | Copy / Paste selected or hovered item (keeps all FX & transforms) |
| `Backspace` / `Delete` | Remove hovered or selected overlay/clip/audio/FX/text |

---

## Building from Source

```bash
cargo test
cargo build --release
# Output binary:
./target/release/clipatron9000
```

For a self-contained binary with bundled FFmpeg/FFprobe/yt-dlp, build with `--features bundled-ffmpeg` (requires the release platform's prepared binary bundle).
