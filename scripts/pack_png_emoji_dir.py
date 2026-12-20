#!/usr/bin/env python3
"""
Build an N3DE v1 WebP emoji atlas (.pack) from a directory of PNG emoji files.
Supports both Twemoji naming (`1f525.png`, `1f468-200d-1f4bb.png`) and
Google Noto Color 2D naming (`emoji_u1f525.png`, `emoji_u1f468_200d_1f4bb.png`).

Usage:
    python3 scripts/pack_png_emoji_dir.py <png_dir> <out.pack> [max_px] [webp_quality]
"""

import io
import os
import struct
import sys
from concurrent.futures import ProcessPoolExecutor
from PIL import Image

MAGIC = b"N3DE"
VERSION = 1
TEXT_DEFAULT_CODEPOINTS = {0x00A9, 0x00AE, 0x2122}


def parse_filename_cps(filename: str) -> tuple[int, ...] | None:
    stem, ext = os.path.splitext(filename)
    if ext.lower() != ".png":
        return None
    if stem.startswith("emoji_u"):
        parts = stem[len("emoji_u") :].split("_")
    else:
        parts = stem.split("-")
    cps: list[int] = []
    for p in parts:
        if not p:
            continue
        try:
            cp = int(p, 16)
        except ValueError:
            return None
        if cp == 0xFE0F:
            continue
        if cp > 0x10FFFF:
            return None
        cps.append(cp)
    if not cps or len(cps) > 16:
        return None
    # Skip bare ASCII digits/punctuation without keycap combiner (avoid replacing plain '0'-'9', '#', '*')
    if len(cps) == 1 and cps[0] <= 0x7F:
        return None
    return tuple(cps)


def encode_one(item: tuple[int, str, int, int]) -> tuple[int, bytes]:
    idx, path, max_px, quality = item
    im = Image.open(path).convert("RGBA")
    if max_px > 0 and (im.width > max_px or im.height > max_px):
        im.thumbnail((max_px, max_px), Image.Resampling.LANCZOS)
    buf = io.BytesIO()
    im.save(buf, format="WEBP", quality=quality, method=5)
    return idx, buf.getvalue()


def build_pack(png_dir: str, out_path: str, max_px: int = 72, quality: int = 82) -> None:
    seq_to_path: dict[tuple[int, ...], str] = {}
    for fname in sorted(os.listdir(png_dir)):
        cps = parse_filename_cps(fname)
        if cps is None:
            continue
        seq_to_path[cps] = os.path.join(png_dir, fname)

    if not seq_to_path:
        raise RuntimeError(f"No valid emoji PNGs found in {png_dir}")

    # Deterministic ordering: longest sequences first (matching Noto3dEmojiAtlas expectations)
    seq_entries = sorted(seq_to_path.items(), key=lambda kv: (-len(kv[0]), kv[0]))
    unique_paths = sorted(set(seq_to_path.values()))
    path_to_idx = {p: idx for idx, p in enumerate(unique_paths)}

    items = [(idx, p, max_px, quality) for idx, p in enumerate(unique_paths)]
    webp_by_idx: dict[int, bytes] = {}
    with ProcessPoolExecutor() as pool:
        for idx, wb in pool.map(encode_one, items, chunksize=32):
            webp_by_idx[idx] = wb

    emoji_px = max_px if max_px > 0 else 72
    seq_blob = bytearray()
    for cps, path in seq_entries:
        idx = path_to_idx[path]
        req_fe0f = len(cps) == 1 and cps[0] in TEXT_DEFAULT_CODEPOINTS
        flags = 1 if req_fe0f else 0
        seq_blob.extend(struct.pack("<HBB", idx, len(cps), flags))
        seq_blob.extend(struct.pack(f"<{len(cps)}I", *cps))

    header_len = 20
    offset_table_len = len(unique_paths) * 8
    data_start = header_len + len(seq_blob) + offset_table_len

    offset_table = bytearray()
    glyph_blob = bytearray()
    cur_off = data_start
    for idx in range(len(unique_paths)):
        wb = webp_by_idx[idx]
        offset_table.extend(struct.pack("<II", cur_off, len(wb)))
        glyph_blob.extend(wb)
        cur_off += len(wb)

    header = struct.pack(
        "<4sIIII", MAGIC, VERSION, len(unique_paths), len(seq_entries), emoji_px
    )
    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with open(out_path, "wb") as out:
        out.write(header)
        out.write(seq_blob)
        out.write(offset_table)
        out.write(glyph_blob)

    total_mb = os.path.getsize(out_path) / (1024 * 1024)
    print(
        f"Wrote {out_path}: {total_mb:.2f} MB ({len(unique_paths)} glyphs, {len(seq_entries)} sequences, {emoji_px}px)"
    )


if __name__ == "__main__":
    if len(sys.argv) < 3:
        print(
            "Usage: pack_png_emoji_dir.py <png_dir> <out.pack> [max_px=72] [quality=82]",
            file=sys.stderr,
        )
        sys.exit(1)
    max_px = int(sys.argv[3]) if len(sys.argv) >= 4 else 72
    quality = int(sys.argv[4]) if len(sys.argv) >= 5 else 82
    build_pack(sys.argv[1], sys.argv[2], max_px, quality)
