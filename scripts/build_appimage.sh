#!/usr/bin/env bash
set -euo pipefail

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
BINARY_PATH="${1:-${ROOT_DIR}/target/release/clipatron9000}"
OUTPUT_PATH="${2:-${ROOT_DIR}/CLIPATRON9000-linux-x86_64.AppImage}"

if [[ ! -f "${BINARY_PATH}" ]]; then
  echo "error: binary not found at ${BINARY_PATH}" >&2
  exit 1
fi

WORK_DIR="$(mktemp -d)"
cleanup() {
  rm -rf "${WORK_DIR}"
}
trap cleanup EXIT

APPDIR="${WORK_DIR}/CLIPATRON9000.AppDir"
mkdir -p \
  "${APPDIR}/usr/bin" \
  "${APPDIR}/usr/share/applications" \
  "${APPDIR}/usr/share/icons/hicolor/512x512/apps" \
  "${APPDIR}/usr/share/icons/hicolor/scalable/apps"

cp "${BINARY_PATH}" "${APPDIR}/usr/bin/clipatron9000"
chmod +x "${APPDIR}/usr/bin/clipatron9000"

cat > "${APPDIR}/AppRun" <<'EOF'
#!/usr/bin/env bash
set -euo pipefail
HERE="$(dirname "$(readlink -f "${0}")")"
exec "${HERE}/usr/bin/clipatron9000" "$@"
EOF
chmod +x "${APPDIR}/AppRun"

cat > "${APPDIR}/clipatron9000.desktop" <<'EOF'
[Desktop Entry]
Type=Application
Name=CLIPATRON9000
Comment=Single-binary video and GIF clipper, editor, and animated exporter
Exec=clipatron9000 %F
Icon=clipatron9000
Terminal=false
Categories=AudioVideo;Video;AudioVideoEditing;
MimeType=video/mp4;video/x-matroska;video/webm;video/quicktime;image/gif;image/webp;image/png;
StartupWMClass=CLIPATRON9000
EOF
cp "${APPDIR}/clipatron9000.desktop" "${APPDIR}/usr/share/applications/clipatron9000.desktop"

cp "${ROOT_DIR}/assets/icon.png" "${APPDIR}/clipatron9000.png"
cp "${ROOT_DIR}/assets/icon.png" "${APPDIR}/.DirIcon"
cp "${ROOT_DIR}/assets/icon.png" "${APPDIR}/usr/share/icons/hicolor/512x512/apps/clipatron9000.png"
cp "${ROOT_DIR}/assets/icon.svg" "${APPDIR}/usr/share/icons/hicolor/scalable/apps/clipatron9000.svg"

if command -v appimagetool >/dev/null 2>&1; then
  APPIMAGETOOL="$(command -v appimagetool)"
else
  APPIMAGETOOL="${WORK_DIR}/appimagetool-x86_64.AppImage"
  curl -fsSL -o "${APPIMAGETOOL}" \
    "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
  chmod +x "${APPIMAGETOOL}"
fi

mkdir -p "$(dirname "${OUTPUT_PATH}")"
ARCH=x86_64 APPIMAGE_EXTRACT_AND_RUN=1 "${APPIMAGETOOL}" --no-appstream "${APPDIR}" "${OUTPUT_PATH}"
chmod +x "${OUTPUT_PATH}"
ls -lh "${OUTPUT_PATH}"
