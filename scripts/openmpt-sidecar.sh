#!/usr/bin/env bash
# Build the static openmpt123 sidecar that the installer ships (D-091).
#
# Tauri bundles `bundle.externalBin` files. The release workflow runs this
# script for each target, before `tauri build`, and writes the binary to
# `src-tauri/binaries/openmpt123-<target-triple>`.
#
# Pinned sources (verified by SHA-256):
#   libopenmpt 0.8.9  and libsndfile 1.2.2.
#
# Usage:
#   scripts/openmpt-sidecar.sh [--target <triple>] [--out <path>] [--cache <dir>]
#
# Linux: run on the target machine or in the release container.
# Windows: run in an MSYS2 MINGW64 shell. The release job installs the
#          mingw-w64-x86_64 toolchain plus autotools with pacman first.
# macOS is not a v1 target and this script refuses it.
set -euo pipefail
cd "$(dirname "$0")/.."

OPENMPT_VERSION="0.8.9"
OPENMPT_SHA256="d7ce84fd05d686c4bcf66af40eae857afa371442db60eeda3f874bd6cf6fc318"
SNDFILE_VERSION="1.2.2"
SNDFILE_SHA256="3799ca9924d3125038880367bf1468e53a1b7e3686a934f098b7e1d286cdb80e"

die() {
  echo "openmpt-sidecar: $*" >&2
  exit 1
}

TARGET=""
OUT=""
CACHE=""
while [ $# -gt 0 ]; do
  case "$1" in
    --target) TARGET="${2:?}"; shift 2 ;;
    --out) OUT="${2:?}"; shift 2 ;;
    --cache) CACHE="${2:?}"; shift 2 ;;
    -h|--help) sed -n '2,22p' "$0"; exit 0 ;;
    *) die "unknown argument: $1" ;;
  esac
done

if [ -z "$TARGET" ]; then
  TARGET="$(rustc -vV | awk '/^host:/ {print $2}')"
  [ -n "$TARGET" ] || die "cannot read the host target from rustc"
fi

CACHE="${CACHE:-$PWD/target/openmpt-sidecar/cache}"
BUILD="${BUILD:-$PWD/target/openmpt-sidecar/build}"
PREFIX="$BUILD/$TARGET/prefix"
mkdir -p "$CACHE" "$BUILD/$TARGET"

case "$TARGET" in
  x86_64-unknown-linux-gnu) PLATFORM=linux ;;
  x86_64-pc-windows-msvc) PLATFORM=windows ;;
  *) die "unsupported target: $TARGET (v1 ships Linux x64 and Windows x64)" ;;
esac

case "$PLATFORM" in
  linux) [ "$(uname -s)" = Linux ] || die "build $TARGET on Linux" ;;
  windows)
    case "$(uname -s)" in
      MINGW*|MSYS*) ;;
      *) die "build $TARGET in an MSYS2 MINGW64 shell" ;;
    esac
    [ "${MSYSTEM:-}" = MINGW64 ] || die "start the MINGW64 shell (MSYSTEM=MINGW64)"
    ;;
esac

fetch() {
  local url="$1" name="$2" sha="$3"
  local file="$CACHE/$name"
  if [ ! -f "$file" ]; then
    echo "openmpt-sidecar: download $name" >&2
    curl -fL --retry 3 --max-time 300 -o "$file.tmp" "$url"
    mv "$file.tmp" "$file"
  fi
  echo "$sha  $file" | sha256sum --check --status \
    || die "$name does not match the pinned SHA-256"
  printf '%s\n' "$file"
}

JOBS="$(getconf _NPROCESSORS_ONLN 2>/dev/null || echo 4)"
export PKG_CONFIG_PATH="$PREFIX/lib/pkgconfig:$PREFIX/lib64/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"

if [ ! -f "$PREFIX/lib/libsndfile.a" ] && [ ! -f "$PREFIX/lib64/libsndfile.a" ]; then
  SNDFILE_TAR="$(fetch "https://github.com/libsndfile/libsndfile/releases/download/$SNDFILE_VERSION/libsndfile-$SNDFILE_VERSION.tar.xz" "libsndfile-$SNDFILE_VERSION.tar.xz" "$SNDFILE_SHA256")"
  rm -rf "$BUILD/libsndfile-$SNDFILE_VERSION"
  tar -xJf "$SNDFILE_TAR" -C "$BUILD"
  (
    cd "$BUILD/libsndfile-$SNDFILE_VERSION"
    # Dependency tracking writes makefile fragments during configure; it is
    # not needed for a one-shot static build and it is the step that failed on
    # the Windows runner.
    ./configure --prefix="$PREFIX" --disable-shared --enable-static \
      --disable-dependency-tracking \
      --disable-external-libs --disable-mpeg --disable-sqlite --disable-full-suite \
      CFLAGS="-O2 -std=gnu17"
    make -j"$JOBS"
    make install
  )
fi

OPENMPT_TAR="$(fetch "https://lib.openmpt.org/files/libopenmpt/src/libopenmpt-$OPENMPT_VERSION+release.autotools.tar.gz" "libopenmpt-$OPENMPT_VERSION+release.autotools.tar.gz" "$OPENMPT_SHA256")"
rm -rf "$BUILD/libopenmpt-$OPENMPT_VERSION+release.autotools"
tar -xzf "$OPENMPT_TAR" -C "$BUILD"
(
  cd "$BUILD/libopenmpt-$OPENMPT_VERSION+release.autotools"
  # Only WAV output is needed. The pinned static libsndfile above supplies it.
  ./configure --prefix="$PREFIX" --disable-shared --enable-static \
    --disable-dependency-tracking \
    --without-portaudio --without-portaudiocpp --without-pulseaudio \
    --without-sdl2 --without-flac --without-mpg123 \
    --without-ogg --without-vorbis --without-vorbisfile --without-zlib \
    CFLAGS="-O2" CXXFLAGS="-O2"
  # libtool needs -all-static, not -static, for a fully static link. Pass it
  # to make only: configure would give it to the C compiler.
  make -j"$JOBS" LDFLAGS="-all-static"
  make install
)

BINARY="$PREFIX/bin/openmpt123"
if [ "$PLATFORM" = windows ]; then
  BINARY="$PREFIX/bin/openmpt123.exe"
fi
[ -x "$BINARY" ] || die "the build did not produce $BINARY"

case "$PLATFORM" in
  linux)
    LDD="$(ldd "$BINARY" 2>&1 || true)"
    case "$LDD" in
      *"not a dynamic executable"*) ;;
      *) die "$BINARY is not static; check the pinned dependencies" ;;
    esac
    strip "$BINARY"
    ;;
  windows)
    strip "$BINARY" || true
    ;;
esac

EXT=""
if [ "$PLATFORM" = windows ]; then
  EXT=".exe"
fi
OUT="${OUT:-src-tauri/binaries/openmpt123-$TARGET$EXT}"
mkdir -p "$(dirname "$OUT")"
cp "$BINARY" "$OUT"
chmod 755 "$OUT"
echo "openmpt-sidecar: wrote $OUT"
"$OUT" --version | head -1
