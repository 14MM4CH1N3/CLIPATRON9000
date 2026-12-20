# CLIPATRON9000

**Single-binary, zero-dependency video clipper, meme/caption editor, multi-track timeline, batch converter, and GIF/WebP/AVIF/APNG combiner.**

![CLIPATRON9000 Main Editor](docs/screenshots/main_editor.png)

## Highlights

- **Single zero-dependency binary**: Shipped binaries bundle FFmpeg, FFprobe, yt-dlp (`bundled-ffmpeg` feature), multilingual fallback fonts, wild display fonts, and multiple emoji sets — no runtime installs required.
- **The Matrix (1999) CRT Operator Terminal Theme**: Deep obsidian phosphor-green terminal aesthetic with subtle CRT scanlines, razor-sharp glowing brackets, and live animated falling Katakana digital rain in the idle viewport.
- **Direct downloads**: Releases ship as direct executables / DMGs / AppImage (`CLIPATRON9000-windows-x86_64.exe`, `.dmg`, Linux ELF / AppImage) — never wrapped in `.zip` files.

---

## Modes

Switch modes from the top navigation bar:

1. **Clip Editor (default)** — Multi-clip video/GIF/image/audio editing, timeline cutting, freeze frames, effects, text/captions, overlays, audio mixing, and MP4/MKV/WebM/AV1/GIF/WebP/AVIF/APNG export.
2. **Batch Editor** — Crawl nested directories for videos, animated GIFs/WebPs, and self-contained image sequences (`001.png`–`050.png`). Preview frames, click into sequences to exclude individual frames, **Shift+Click** to toggle items on/off en masse, trim transparency, customize output filenames, apply per-item text/images, and target a file size.
3. **Combine** — Merge multiple GIFs/images/videos into one animated output in **Side-by-Side**, **Stacked**, **Grid**, or **Freeform** canvas layouts with flip/mirror, rotation, scaling, drag-positioning, and automatic loop-sync speed matching.

---

## Clip Editor Features

### Timeline & Multi-Clip Editing
- **Load paused**: Videos open paused on frame 0 (no autoplay).
- **Split, Cut Out & Insert**: Split the main clip at the playhead (`Split`), remove the `[Start..Finish]` selection as a jump cut (`Cut Out`), or insert another video/GIF/image directly between split halves (`Insert Clip`).
- **Freeze Frames**: Enter a hold duration (up to `3600s`) and click `Freeze` to pause on the current frame and extend it seamlessly.
- **Still Images as Clips**: Load PNG/JPG/WebP/BMP files as timeline clips with an editable `Duration (s)` input.
- **Main-Clip-Only Speed Zones**: Toggle `Main clip only` or click `Apply to Main Clip` on any Speed Zone to split and speed up/slow down just the main clip while keeping overlays, text, and external audio running at 1:1 speed.
- **Snap Markers & Magnetic Snapping**: Press `M` or click `+ Marker` to place gold snap markers along the timeline. Dragging/resizing items magnetically snaps to the playhead and markers (hold `Ctrl` to bypass).
- **Direct Selection & Context Menus**:
  - Click any timeline bar directly to select it.
  - `Alt+Click` jumps the playhead to an item's **start** frame; `Shift+Alt+Click` jumps to its **end** frame.
  - Right-click video, overlay, or audio bars for quick Timeline Start/End/Length (`Now` buttons), Internal Source Start/End cropping, Speed, Duplicate, and Delete.
  - Press `Backspace` / `Delete` to remove hovered or selected overlays, clips, effects, audio, or text items directly.
- **`Now` Buttons Everywhere**: Every time-based field supports instant playhead capture via `Now`.
- **Undo / Redo & Full Copy / Paste**: `Ctrl+Z` / `Ctrl+Y` for undo/redo; `Ctrl+C` / `Ctrl+V` duplicates overlays, audio, effects, and text **with all applied transforms, keyframes, item effects, styles, and audio FX intact**.
- **Per-Item Internal Timelines**: Select any overlay or text block to view and interactively drag/resize its own transforms and per-item visual effects on an embedded mini-timeline.

### Drag-and-Drop Safety
- Dragging media onto an empty viewport loads it as the initial source clip.
- Dragging videos, GIFs, or images onto the viewport when a source clip is **already loaded** always adds them as overlays — never replacing your source clip.

---

## Visual Effects & Live Preview

Every effect previews live in the viewport and matches FFmpeg export:

- **Unified Zoom**: Choose **Instant Zoom** or set independent **Zoom In** / **Zoom Out** ramp durations, with optional focus point or targeted screen area.
- **Targeted Area Masking**: Enable **Targeted Area** (`X / Y / W / H`) on pixel effects (`Grayscale`, `Invert`, `Blur`, `RGB Split`, `Color Shift`, `Pixelate`, `Film Grain`) to restrict the effect to any rectangle on screen.
- **New FX**:
  - **Color Shift**: Temperature (`cool ↔ warm`), Hue rotation (`-180°..+180°`), and color tint mix.
  - **Pixelate**: Adjustable mosaic block size (full screen or targeted region).
  - **Film Grain**: Animated analog film noise.
  - **Bounce**: Smooth vertical bounce motion (global or per-item).
  - **Nightmare Mode**: Post-composite cursed visuals applied **over all video, overlays, and text**, paired with distorted audio (`acrusher`, bass boost, tremolo).
- **Fade In / Fade Out**: Optional `Black out before/after fade` toggle (defaults OFF so pre/post frames remain normal video).
- **All FX on Text**: Apply visual effects and timed transforms directly to text layers.

---

## Audio Mixing FX

Available in collapsible **Audio Mixing FX** racks on **Source Audio**, **External Audio**, and **Video Overlay Audio**:
- Volume boost (beyond 200%) & pitch shift (`-48` to `+48` semitones)
- Bass / Treble EQ (`-24 dB` to `+36 dB`)
- Echo (mix + delay ms)
- Distortion & Bitcrush
- Radio bandpass filter, Flanger, Tremolo (`Hz`), and Reverse

---

## Text, Captions, Wild Fonts & Emojis

- **Banner Positions**: Place banner captions **Above** (default), **Below**, **Left**, or **Right** of the video (live preview + FFmpeg `vstack`/`hstack`).
- **Per-Block Independent Styling**: Each text block (Above/Banner, Top/Bottom, Primary Freeform, and Extra Freeform items) has its own collapsed-by-default **Font & Style** panel with independent font, Bold/Italic/Underline/Strikethrough, CAPS toggle, alignment (`Left`/`Center`/`Right`), and emoji style.
- **Freeform Background Box & Glyph Outline Toggle**: Add a tinted padded background box behind freeform text, and toggle **Outline Emojis** OFF to keep emojis clean without heavy outlines around them.
- **Text Animations**: `Slam Top`, `Slam Bottom`, `Slide Left`, `Slide Right`, `Pop In`, `Typewriter`, and `Bounce` with adjustable duration.
- **Full-FPS Animated Text Export**: Animated/shaking/transforming text renders via a raw RGBA pipe directly into a lossless FFV1 `.mkv` at your exact target/output FPS (no 24fps or 360-frame cap, no APNG millisecond rounding drift).
- **24 Built-in Fonts + System Font Scanner**:
  - Core: Condensed Bold, Impact Black, Modern Sans Bold, Classic Serif Bold
  - Wild Display (OFL / Apache 2.0): **Bangers**, **Creepster**, **Rubik Glitch**, **Nosifer**, **Butcherman**, **Metal Mania**, **Press Start 2P**, **Permanent Marker**, **Unifraktur Maguntia**, **Bungee Shade**
  - Crazy / Personal-Use Display (from `1001fonts.com`): **Hells Kittchen Devil God**, **Earwig Factory**, **Hit Me, Punk!**, **Freakshow**, **Glitch Goblin**, **Frightmare**, **Cyberwave 2000**, **Kramerized**, **Mango Scribble**, **Facon** *(personal-use fonts credited to their respective authors)*
  - Plus complete multilingual, symbol, and math fallback fonts embedded directly in the binary.
- **6 Emoji Styles**: `3D Color` (Google Noto 3D), `Monochrome`, `OpenMoji Sketch` (OpenMoji CC BY-SA 4.0 vector font), `Deep Fried`, `Neon Glitch`, and `Toxic Green`.

---

## Output & Lossless Export

- **Codecs**: H.264, H.265/HEVC, VP9, AV1 (`libsvtav1` / `libaom-av1`), FFV1, plus Audio-Only (`MP3`, `WAV`, `FLAC`, `OGG`, `M4A`).
- **Animated Image Formats**: GIF (via `gifski`), Animated WebP, AVIF, and APNG.
- **True Lossless Verification**: Lossless WebP forces `-pix_fmt bgra -lossless 1 -quality 100` (avoiding lossy 4:2:0 chroma conversion), and lossless video modes preserve `yuv444p`/`gbrp`/`bgra` pixel formats.
- **Output FPS Control**: Select `Auto` (matches source / highest overlay FPS up to 240 FPS), `24`, `30`, `48`, `60`, or type any custom FPS (`1..=240`).
- **Target Filesize**: Built-in presets (including 15 MB) with an optional `Allow resolution resize` toggle (unchecked = keep resolution and target bitrate directly).
- **Session Autosave & Recovery**: After exporting and exiting cleanly, the next launch starts fresh while keeping a top-right **Load Last Autosave** button ready if you want to reopen your previous session.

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
