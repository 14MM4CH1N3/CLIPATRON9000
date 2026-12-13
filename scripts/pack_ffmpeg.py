#!/usr/bin/env python3
"""Pack bundled tool binaries (ffmpeg, ffprobe, and optionally yt-dlp) into one zstd stream
with long-distance deduplication (--long=28).

Wire format (uncompressed):
    [u32 LE: entry_count]
    Repeated entry_count times:
      [u16 LE: name_len][utf-8 filename bytes][u64 LE: data_len][raw binary bytes]
"""
import os
import shutil
import struct
import subprocess
import sys


def main() -> int:
    if len(sys.argv) < 3:
        print(
            f"Usage: {sys.argv[0]} <out_tools.zst> <name=path> [<name=path> ...]",
            file=sys.stderr,
        )
        return 2

    out_path = sys.argv[1]
    entries: list[tuple[str, str, int]] = []
    for spec in sys.argv[2:]:
        if "=" not in spec:
            print(f"Expected name=path argument, got: {spec}", file=sys.stderr)
            return 2
        name, path = spec.split("=", 1)
        if not name or "/" in name or "\\" in name:
            print(f"Invalid entry filename: {name}", file=sys.stderr)
            return 2
        if not os.path.isfile(path):
            print(f"Missing binary: {path}", file=sys.stderr)
            return 1
        entries.append((name, path, os.path.getsize(path)))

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

    raw_total = sum(sz for _, _, sz in entries)
    summary = " + ".join(f"{n} ({sz / 1e6:.1f} MB)" for n, _, sz in entries)
    print(f"Packing {summary} -> {out_path} with zstd -15 --long=28...")

    proc = subprocess.Popen(
        [zstd_bin, "-15", "--long=28", "-T0", "-f", "-o", out_path],
        stdin=subprocess.PIPE,
    )
    assert proc.stdin is not None
    try:
        proc.stdin.write(struct.pack("<I", len(entries)))
        for name, path, size in entries:
            name_bytes = name.encode("utf-8")
            proc.stdin.write(struct.pack("<H", len(name_bytes)))
            proc.stdin.write(name_bytes)
            proc.stdin.write(struct.pack("<Q", size))
            with open(path, "rb") as f:
                shutil.copyfileobj(f, proc.stdin, length=1024 * 1024)
    finally:
        proc.stdin.close()

    rc = proc.wait()
    if rc != 0:
        print(f"zstd exited with {rc}", file=sys.stderr)
        return rc

    out_size = os.path.getsize(out_path)
    ratio = (out_size / raw_total) * 100.0 if raw_total else 0.0
    print(
        f"Packed {out_path}: {out_size / 1e6:.1f} MB ({ratio:.1f}% of {raw_total / 1e6:.1f} MB raw)"
    )
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
