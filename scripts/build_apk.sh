#!/usr/bin/env bash
set -euo pipefail

# Ultra-lightweight Pure-Rust APK builder (zero Gradle, zero Kotlin, zero AndroidX).
# Packages libpicoplay.so + tiny (~5 KB) ForegroundService classes.dex via cargo-ndk + javac + d8 + aapt2 + zipalign + apksigner.

ROOT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
ABI="${ABI:-arm64-v8a}"
API_LEVEL="${API_LEVEL:-28}"
BUILD_TOOLS="${BUILD_TOOLS:-}"

if [[ -z "$ANDROID_HOME" ]]; then
  echo "ANDROID_HOME is not set" >&2
  exit 1
fi

if [[ -z "$BUILD_TOOLS" ]]; then
  BUILD_TOOLS="$(ls -1 "$ANDROID_HOME/build-tools" | sort -V | tail -n 1)"
fi
BT_DIR="$ANDROID_HOME/build-tools/$BUILD_TOOLS"

PLATFORM_JAR="$(ls -1 "$ANDROID_HOME/platforms"/android-*/android.jar | sort -V | tail -n 1)"
if [[ ! -f "$PLATFORM_JAR" ]]; then
  echo "No android.jar found under $ANDROID_HOME/platforms" >&2
  exit 1
fi

OUT_DIR="$ROOT_DIR/target/apk/$ABI"
rm -rf "$OUT_DIR"
mkdir -p "$OUT_DIR/res_compiled" "$OUT_DIR/stage/lib/$ABI" "$OUT_DIR/java_classes"

if [[ -n "${ANDROID_NDK_HOME:-}" ]]; then
  export ANDROID_NDK_ROOT="$ANDROID_NDK_HOME"
  export ANDROID_NDK="$ANDROID_NDK_HOME"
fi

echo "==> Building Rust cdylib ($ABI, API $API_LEVEL)..."
cargo ndk -t "$ABI" --platform "$API_LEVEL" build --release --lib

case "$ABI" in
  arm64-v8a)   RUST_TARGET="aarch64-linux-android" ;;
  armeabi-v7a) RUST_TARGET="armv7-linux-androideabi" ;;
  x86_64)      RUST_TARGET="x86_64-linux-android" ;;
  *)
    echo "Unsupported ABI: $ABI" >&2
    exit 1
    ;;
esac

SO_PATH="$ROOT_DIR/target/$RUST_TARGET/release/libpicoplay.so"
cp "$SO_PATH" "$OUT_DIR/stage/lib/$ABI/libpicoplay.so"
ls -lh "$OUT_DIR/stage/lib/$ABI/libpicoplay.so"

echo "==> Compiling tiny ForegroundService bridge (PicoMediaService -> classes.dex)..."
javac --release 11 \
  -classpath "$PLATFORM_JAR" \
  -d "$OUT_DIR/java_classes" \
  "$ROOT_DIR/android/java/dev/itszain/picoplay/PicoMediaService.java"

"$BT_DIR/d8" \
  --release \
  --min-api "$API_LEVEL" \
  --lib "$PLATFORM_JAR" \
  --output "$OUT_DIR/stage" \
  "$OUT_DIR/java_classes"/dev/itszain/picoplay/*.class
ls -lh "$OUT_DIR/stage/classes.dex"

echo "==> Compiling Android resources with aapt2..."
"$BT_DIR/aapt2" compile --dir "$ROOT_DIR/android/res" -o "$OUT_DIR/res.zip"
"$BT_DIR/aapt2" link \
  -I "$PLATFORM_JAR" \
  --manifest "$ROOT_DIR/android/AndroidManifest.xml" \
  -R "$OUT_DIR/res.zip" \
  -o "$OUT_DIR/unaligned.apk"

echo "==> Packaging native library and classes.dex into APK..."
(cd "$OUT_DIR/stage" && zip -9 -r "$OUT_DIR/unaligned.apk" lib classes.dex)

echo "==> Aligning APK..."
"$BT_DIR/zipalign" -f 4 "$OUT_DIR/unaligned.apk" "$OUT_DIR/aligned.apk"

KEYSTORE="$OUT_DIR/picoplay-release.keystore"
if [[ ! -f "$KEYSTORE" ]]; then
  keytool -genkeypair -v \
    -keystore "$KEYSTORE" \
    -storepass picoplay \
    -keypass picoplay \
    -alias picoplay \
    -keyalg RSA \
    -keysize 2048 \
    -validity 10000 \
    -dname "CN=PicoPlay, OU=Rust, O=PicoPlay, L=Unknown, S=Unknown, C=US" \
    >/dev/null 2>&1
fi

FINAL_APK="$ROOT_DIR/target/apk/picoplay-$ABI.apk"
echo "==> Signing APK..."
"$BT_DIR/apksigner" sign \
  --ks "$KEYSTORE" \
  --ks-pass pass:picoplay \
  --key-pass pass:picoplay \
  --ks-key-alias picoplay \
  --out "$FINAL_APK" \
  "$OUT_DIR/aligned.apk"

"$BT_DIR/apksigner" verify "$FINAL_APK"
echo "==> Built APK successfully:"
ls -lh "$FINAL_APK"
