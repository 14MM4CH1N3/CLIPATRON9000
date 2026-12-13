#!/usr/bin/env python3
"""Pack ffmpeg + ffprobe into one zstd-compressed stream with long-distance deduplication.

Wire format (uncompressed):
    [u64 LE: ffmpeg_len][ffmpeg bytes][u64 LE: ffprobe_len][ffprobe bytes]
"""
import os
import shutil
import struct
import subprocess
import sys


def main() -> int:
    if len(sys.argv) != 4:
        print(f"Usage: {sys.argv[0]} <ffmpeg_bin> <ffprobe_bin> <out_tools.zst>", file=sys.stderr)
        return 2

    ffmpeg_path, ffprobe_path, out_path = sys.argv[1], sys.argv[2], sys.argv[3]
    for p in (ffmpeg_path, ffprobe_path):
        if not os.path.isfile(p):
            print(f"Missing binary: {p}", file=sys.stderr)
            return 1

    zstd_bin = shutil.which("zstd")
    if not zstd_bin and os.name == "nt":
        for candidate in (
            r"C:\ProgramData\chocolatey\bin\zstd.exe",
            r"C:\Program Files\Git\usr\bin\zstd.exe",
            r"C:\msys64\usr\bin\zstd.exe",
        ):
            if os.path.isfile(candidate):
                zstd_bin = candidate
                break
    if not zstd_bin:
        print("zstd CLI not found on PATH", file=sys.stderr)
        return 1

    ffmpeg_size = os.path.getsize(ffmpeg_path)
    ffprobe_size = os.path.getsize(ffprobe_path)
    raw_total = ffmpeg_size + ffprobe_size + 16
    print(
        f"Packing ffmpeg ({ffmpeg_size / 1e6:.1f} MB) + ffprobe ({ffprobe_size / 1e6:.1f} MB) "
        f"-> {out_path} with zstd -15 --long=28..."
    )

    proc = subprocess.Popen(
        [zstd_bin, "-15", "--long=28", "-T0", "-f", "-o", out_path],
        stdin=subprocess.PIPE,
    )
    assert proc.stdin is not None
    try:
        proc.stdin.write(struct.pack("<Q", ffmpeg_size))
        with open(ffmpeg_path, "rb") as f:
            shutil.copyfileobj(f, proc.stdin, length=1024 * 1024)
        proc.stdin.write(struct.pack("<Q", ffprobe_size))
        with open(ffprobe_path, "rb") as f:
            shutil.copyfileobj(f, proc.stdin, length=1024 * 1024)
    finally:
        proc.stdin.close()

    rc = proc.wait()
    if rc != 0:
        print(f"zstd exited with {rc}", file=sys.stderr)
        return rc

    out_size = os.path.getsize(out_path)
    ratio = (out_size / raw_total) * 100.0 if raw_total else 0.0
    print(f"Packed {out_path}: {out_size / 1e6:.1f} MB ({ratio:.1f}% of {raw_total / 1e6:.1f} MB raw)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
