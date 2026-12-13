#!/usr/bin/env python3
"""
Build assets/fonts/noto-3d-emoji.pack from Google's official Noto-3D-128.ttf
(https://github.com/googlefonts/noto-emoji/tree/main/3D/fonts).

Extracts the highest-resolution 128x128 sbix strike, converts each RGBA PNG
to compact high-quality WebP, and embeds the full Unicode sequence lookup
table derived from the font's cmap + GSUB ligature tables (single codepoints,
flags, skin-tone modifiers, keycaps, and multi-codepoint ZWJ sequences).

Usage:
    python3 scripts/pack_noto3d_emoji.py /path/to/Noto-3D-128.ttf assets/fonts/noto-3d-emoji.pack
"""

import io
import os
import struct
import sys
from concurrent.futures import ProcessPoolExecutor
from PIL import Image


MAGIC = b"N3DE"
VERSION = 1
WEBP_QUALITY = 84
WEBP_METHOD = 5

# Characters that default to text presentation in Unicode unless followed by U+FE0F.
TEXT_DEFAULT_CODEPOINTS = {0x00A9, 0x00AE, 0x2122}


def parse_tables(data: bytes) -> dict[str, tuple[int, int]]:
    num_tables = struct.unpack(">H", data[4:6])[0]
    tables = {}
    for i in range(num_tables):
        off = 12 + i * 16
        tag, _, toff, tlen = struct.unpack(">4sIII", data[off : off + 16])
        tables[tag.decode("latin1")] = (toff, tlen)
    return tables


def parse_coverage(data: bytes, off: int) -> list[int]:
    fmt, cnt = struct.unpack(">HH", data[off : off + 4])
    if fmt == 1:
        return list(struct.unpack(f">{cnt}H", data[off + 4 : off + 4 + cnt * 2]))
    res = []
    for i in range(cnt):
        s, e, _ = struct.unpack(">HHH", data[off + 4 + i * 6 : off + 10 + i * 6])
        res.extend(range(s, e + 1))
    return res


def encode_one_webp(item: tuple[int, bytes]) -> tuple[int, bytes]:
    gid, png_bytes = item
    im = Image.open(io.BytesIO(png_bytes)).convert("RGBA")
    buf = io.BytesIO()
    im.save(buf, format="WEBP", quality=WEBP_QUALITY, method=WEBP_METHOD)
    return gid, buf.getvalue()


def build_pack(ttf_path: str, out_path: str) -> None:
    with open(ttf_path, "rb") as f:
        data = f.read()

    tables = parse_tables(data)
    num_glyphs = struct.unpack(">H", data[tables["maxp"][0] + 4 : tables["maxp"][0] + 6])[0]

    # Pick the highest-resolution sbix strike (strike 3 = 128x128 in Noto-3D-128.ttf)
    sbix_off, _ = tables["sbix"]
    _, _, num_strikes = struct.unpack(">HHI", data[sbix_off : sbix_off + 8])
    best_strike_off = 0
    best_ppem = 0
    for s in range(num_strikes):
        so = struct.unpack(">I", data[sbix_off + 8 + s * 4 : sbix_off + 12 + s * 4])[0]
        ppem, _ = struct.unpack(">HH", data[sbix_off + so : sbix_off + so + 4])
        if ppem >= best_ppem:
            best_ppem = ppem
            best_strike_off = so

    sbix_pngs: dict[int, bytes] = {}
    emoji_px = 128
    for g in range(num_glyphs):
        o0, o1 = struct.unpack(
            ">II",
            data[sbix_off + best_strike_off + 4 + g * 4 : sbix_off + best_strike_off + 12 + g * 4],
        )
        if o1 > o0 + 8:
            gtype = data[sbix_off + best_strike_off + o0 + 4 : sbix_off + best_strike_off + o0 + 8]
            if gtype == b"png ":
                payload = data[sbix_off + best_strike_off + o0 + 8 : sbix_off + best_strike_off + o1]
                sbix_pngs[g] = payload
                if len(sbix_pngs) == 1 and payload[:8] == b"\x89PNG\r\n\x1a\n":
                    emoji_px = struct.unpack(">I", payload[16:20])[0]

    print(f"Found {len(sbix_pngs)} sbix PNG glyphs at {emoji_px}x{emoji_px} (ppem={best_ppem})")

    # Parse cmap format 12
    cmap_off, _ = tables["cmap"]
    _, nsub = struct.unpack(">HH", data[cmap_off : cmap_off + 4])
    cp_to_gid: dict[int, int] = {}
    for i in range(nsub):
        _, _, soff = struct.unpack(">HHI", data[cmap_off + 4 + i * 8 : cmap_off + 12 + i * 8])
        sub = cmap_off + soff
        fmt = struct.unpack(">H", data[sub : sub + 2])[0]
        if fmt == 12:
            ngroups = struct.unpack(">I", data[sub + 12 : sub + 16])[0]
            for g in range(ngroups):
                sc, ec, sg = struct.unpack(">III", data[sub + 16 + g * 12 : sub + 28 + g * 12])
                for c in range(sc, ec + 1):
                    cp_to_gid[c] = sg + (c - sc)

    gid_to_cp: dict[int, int] = {}
    for c, g in cp_to_gid.items():
        gid_to_cp.setdefault(g, c)

    # Canonical FE0F-stripped Unicode sequence -> (gid, requires_fe0f)
    seq_map: dict[tuple[int, ...], tuple[int, bool]] = {}
    for c, g in cp_to_gid.items():
        if g in sbix_pngs and c > 0x7F:
            seq_map[(c,)] = (g, c in TEXT_DEFAULT_CODEPOINTS)

    # Parse GSUB ligature lookups (type 4 and extension type 7 -> 4)
    gsub_off, _ = tables["GSUB"]
    _, _, _, _, ll_off = struct.unpack(">HHHHH", data[gsub_off : gsub_off + 10])
    ll_abs = gsub_off + ll_off
    nlookups = struct.unpack(">H", data[ll_abs : ll_abs + 2])[0]
    for i in range(nlookups):
        loff = struct.unpack(">H", data[ll_abs + 2 + i * 2 : ll_abs + 4 + i * 2])[0]
        l_abs = ll_abs + loff
        ltype, _, lnsub = struct.unpack(">HHH", data[l_abs : l_abs + 6])
        for s in range(lnsub):
            soff = struct.unpack(">H", data[l_abs + 6 + s * 2 : l_abs + 8 + s * 2])[0]
            s_abs = l_abs + soff
            eff_type = ltype
            if ltype == 7:
                _, eff_type, ext_off = struct.unpack(">HHI", data[s_abs : s_abs + 8])
                s_abs = s_abs + ext_off
            if eff_type == 4:
                _, cov_off, _ = struct.unpack(">HHH", data[s_abs : s_abs + 6])
                cov = parse_coverage(data, s_abs + cov_off)
                for ci, first_gid in enumerate(cov):
                    set_off = struct.unpack(">H", data[s_abs + 6 + ci * 2 : s_abs + 8 + ci * 2])[0]
                    set_abs = s_abs + set_off
                    nlig = struct.unpack(">H", data[set_abs : set_abs + 2])[0]
                    for li in range(nlig):
                        lig_off = struct.unpack(">H", data[set_abs + 2 + li * 2 : set_abs + 4 + li * 2])[0]
                        lig_abs = set_abs + lig_off
                        lig_gid, comp_cnt = struct.unpack(">HH", data[lig_abs : lig_abs + 4])
                        if lig_gid not in sbix_pngs:
                            continue
                        comps = [first_gid] + list(
                            struct.unpack(f">{comp_cnt - 1}H", data[lig_abs + 4 : lig_abs + 4 + (comp_cnt - 1) * 2])
                        )
                        cps = tuple(gid_to_cp.get(g, 0) for g in comps)
                        if all(cps):
                            stripped = tuple(c for c in cps if c != 0xFE0F)
                            if stripped and len(stripped) <= 16:
                                req_fe0f = len(stripped) == 1 and stripped[0] in TEXT_DEFAULT_CODEPOINTS
                                seq_map[stripped] = (lig_gid, req_fe0f)

    used_gids = sorted({gid for gid, _ in seq_map.values()})
    gid_to_idx = {gid: idx for idx, gid in enumerate(used_gids)}
    print(f"Mapped {len(seq_map)} canonical emoji sequences -> {len(used_gids)} unique glyphs")

    # Convert PNGs to WebP in parallel
    items = [(gid, sbix_pngs[gid]) for gid in used_gids]
    webp_by_gid: dict[int, bytes] = {}
    with ProcessPoolExecutor() as pool:
        for gid, webp_bytes in pool.map(encode_one_webp, items, chunksize=32):
            webp_by_gid[gid] = webp_bytes

    # Serialize binary pack
    seq_entries = sorted(seq_map.items(), key=lambda kv: (-len(kv[0]), kv[0]))
    seq_blob = bytearray()
    for cps, (gid, req_fe0f) in seq_entries:
        idx = gid_to_idx[gid]
        flags = 1 if req_fe0f else 0
        seq_blob.extend(struct.pack("<HBB", idx, len(cps), flags))
        seq_blob.extend(struct.pack(f"<{len(cps)}I", *cps))

    header_len = 20  # magic(4) + version(4) + glyph_count(4) + seq_count(4) + emoji_px(4)
    offset_table_len = len(used_gids) * 8
    data_start = header_len + len(seq_blob) + offset_table_len

    offset_table = bytearray()
    glyph_blob = bytearray()
    cur_off = data_start
    for gid in used_gids:
        wb = webp_by_gid[gid]
        offset_table.extend(struct.pack("<II", cur_off, len(wb)))
        glyph_blob.extend(wb)
        cur_off += len(wb)

    header = struct.pack("<4sIIII", MAGIC, VERSION, len(used_gids), len(seq_entries), emoji_px)

    os.makedirs(os.path.dirname(os.path.abspath(out_path)), exist_ok=True)
    with open(out_path, "wb") as out:
        out.write(header)
        out.write(seq_blob)
        out.write(offset_table)
        out.write(glyph_blob)

    total_mb = os.path.getsize(out_path) / (1024 * 1024)
    print(f"Wrote {out_path}: {total_mb:.2f} MB ({len(used_gids)} glyphs, {len(seq_entries)} sequences)")


if __name__ == "__main__":
    if len(sys.argv) != 3:
        print("Usage: pack_noto3d_emoji.py <Noto-3D-128.ttf> <out.pack>", file=sys.stderr)
        sys.exit(1)
    build_pack(sys.argv[1], sys.argv[2])
