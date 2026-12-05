# PicoPlay — Ultra-Lightweight Pure-Rust Android Music Player

**PicoPlay** is a 100% pure-Rust Android music player APK engineered for minimal APK size, minimal RAM usage, and minimal battery drain.

- **Zero Kotlin / Zero Java source files** (`android.app.NativeActivity` with `android:hasCode="false"`).
- **Zero Gradle bloat** — packaged directly via `cargo-ndk` + `aapt2` + `zipalign` + `apksigner`.
- **Zero C/C++ audio codec libraries** — pure-Rust decoding via [`symphonia`](https://crates.io/crates/symphonia) (`MP3`, `FLAC`, `OGG/Vorbis`, `WAV`, `PCM`, `AAC/M4A`).
- **Direct Android AAudio** — pure-Rust `ndk::audio` bindings (`PowerSaving` mode + lock-free SPSC ring buffer).
- **Reactive Hardware-Accelerated UI** — [`eframe`](https://crates.io/crates/eframe) (`egui` + OpenGL ES `glow`) with virtualized song scrolling (`show_rows`), OLED-dark palette, and 0 FPS CPU sleep when paused.
- **Zero Bundled Font Bloat** — loads Android system fonts (`/system/fonts/NotoSansArabic-Regular.ttf`, etc.) dynamically for Arabic & international metadata.

## Features

- Automatic recursive music library scanner (`/storage/emulated/0/Music`, `Download`, `Audio`, `Podcasts`, plus custom folder paths)
- Runtime permission handling via JNI (`READ_MEDIA_AUDIO` on Android 13+ / `READ_EXTERNAL_STORAGE` on Android 9–12)
- `PARTIAL_WAKE_LOCK` during active playback so music keeps playing with screen off
- Live RMS audio level bar, smooth seeking, playback speed (`0.75x`–`1.5x`), volume boost (`0%`–`150%`), shuffle & repeat modes (`Off` / `All` / `1x`)
- Songs, Folders, and Engine Telemetry tabs

## Building Locally

```bash
rustup target add aarch64-linux-android
cargo install cargo-ndk
./scripts/build_apk.sh
```

Output APK: `target/apk/picoplay-arm64-v8a.apk`

## GitHub Actions Builds

Every push to `main` or tag `v*` automatically tests the Rust core, compiles & signs `arm64-v8a` and `armeabi-v7a` APKs, uploads workflow artifacts, and publishes them to **GitHub Releases**.
