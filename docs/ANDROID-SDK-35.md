# Android SDK 35, 16 KB page sizes, and what still needs a device

This document records the compliance upgrade from `targetSdk 34` to `targetSdk 35`
and the 16 KB page-size work that the new target level makes mandatory. It
describes the build configuration and the automated checks; it does not certify
a phone, a Play submission, or a performance result.

## Why this is required

| Requirement | Deadline and source |
| --- | --- |
| New apps and app updates must target Android 15 (API 35) or newer | 31 August 2025 — [Google Play target API level requirements](https://support.google.com/googleplay/android-developer/answer/11926878) |
| Apps with native code that target Android 15+ must support 16 KB page sizes | 1 November 2025 — [Prepare your apps for Google Play's 16 KB page size requirement](https://android-developers.googleblog.com/2025/05/prepare-play-apps-for-devices-with-16kb-page-size.html) |

Android 15 introduced 16 KB memory pages as an option; some devices ship that
way. The change is a platform setting, not an app setting, so the same APK can
run on both 4 KB and 16 KB devices — but only if its native libraries can be
mapped at 16 KB.

## Why a misaligned library is a hard failure

A shared library declares alignment per `PT_LOAD` segment in its ELF program
headers. On a 16 KB device the dynamic linker rejects a library still aligned to
4 KB. The result is a load failure at startup (or a crash for libraries loaded
on demand), **not** a slower frame rate. That failure is invisible on 4 KB
devices and on the CI emulator, which is why the build now fails instead of
relying on a device test.

## What changed

| Item | Before | After |
| --- | --- | --- |
| `compileSdk` / `targetSdk` | 34 | 35 |
| Android Gradle Plugin | 8.4.0 | 8.7.3 (accepts API 35; requires Gradle 8.9) |
| Gradle wrapper | 8.6 | 8.9 |
| Android NDK | runner default (`ANDROID_NDK_LATEST_HOME`, unpinned) | r28c (`28.2.13676358`), installed with `sdkmanager` and exported over the image's own `ANDROID_NDK_HOME` |
| Linker alignment | none | `-Wl,-z,max-page-size=16384` for `aarch64-linux-android` and `x86_64-linux-android` in [`.cargo/config.toml`](../.cargo/config.toml) |
| Verification | none | [`scripts/verify-so-16kb.py`](../scripts/verify-so-16kb.py), run on the cargo/NDK output and on the `.so` payload inside both APKs |

The flag lives in `.cargo/config.toml` rather than only in the workflow so a
local `cargo ndk` build is aligned exactly like CI. An `RUSTFLAGS` environment
variable overrides Cargo configuration rustflags, so a local build that sets it
must include the same `link-arg`.

## Packaged-library path: `useLegacyPackaging true`

The app still packages the ~100 MB Rust library with
`android.packaging.jniLibs.useLegacyPackaging = true`. That sets
`android:extractNativeLibs="true"`: the library is stored compressed and
extracted to the app's private directory at install time, then mapped from the
filesystem.

This path is compatible with 16 KB devices, and the verification deliberately
inspects the library **after** reading it out of the APK, because decompression
preserves the ELF bytes that the loader actually maps. What is required is the
ELF segment alignment, which the linker flag provides. ZIP-level 16 KB
alignment (`zipalign -P 16`) is a separate requirement that only applies to
uncompressed libraries mapped directly out of the APK; it does not apply here
and the packaging mode is therefore unchanged.

Every `.so` packaged for the checked ABI is inspected, not only the Rust
library, so a dependency that still ships a 4 KB-only library also fails the
build.

## `targetSdk 35` runtime behaviour to re-check

API 35 enforces edge-to-edge drawing and enables predictive back by default.
The game already hides the system bars with immersive-sticky flags, so it
already draws full-screen; the enforced behaviour is not expected to move
anything visible. Two things still need eyes on a device:

- The HUD uses `safe_insets()` in [`game/src/input/layout.rs`](../game/src/input/layout.rs),
  which is a proportional stand-in for `env(safe-area-inset-*)` (fixed
  landscape 36/14/16, portrait 16/44/32, capped at 12%/10% of the viewport),
  not the platform's real `WindowInsets`. Display cutouts and gesture insets
  larger than the stand-in can therefore place HUD corners under them. This is
  pre-existing and unchanged by the target-level bump, but enforced edge-to-edge
  makes a real-inset follow-up worth scheduling.
- A back gesture can now reach the activity through the predictive-back path.

Re-run these existing gates on this revision and keep the screenshots:

| Gate | What it already covers |
| --- | --- |
| World QA (`scripts/verify-world-qa.py`) | 320×568 prologue (`prologue-small`), 320×640 home/briefing/saved-title, 640×320 |
| Emulator gameplay smoke (`scripts/emulator-gameplay-smoke.sh`) | 390×844 portrait, rotation to landscape and back, HUD, pause/settings overlays |
| Emulator audio smoke (`scripts/emulator-audio-smoke.py`) | rotation cycling with the live session |

The emulator jobs still run on an **API 34** AVD. That means the target-35
runtime changes above are not exercised in CI; CI proves the build, packaging
and the unchanged 4 KB behaviour. A real Android 15 device (or an API 35 AVD) is
still required before claiming target-35 runtime compatibility.

## Reproducing locally

```sh
rustup target add aarch64-linux-android
export ANDROID_NDK_HOME=/path/to/android-ndk-r28c
export ANDROID_HOME=/path/to/android-sdk          # platform 35 installed
cargo ndk -t arm64-v8a -P 31 -o android/app/src/main/jniLibs \
  build --locked --release -p defend_taipei_zombie_android
python3 scripts/verify-so-16kb.py \
  android/app/src/main/jniLibs/arm64-v8a/libdefend_taipei_zombie_android.so
cd android && ./gradlew assembleDebug
python3 ../scripts/verify-so-16kb.py --apk app/build/outputs/apk/debug/app-debug.apk --abi arm64-v8a
```

The script prints the `PT_LOAD` alignment it read, so a failure names the
segments instead of only saying "not aligned". It uses `llvm-readelf -lW` when
the NDK provides it and falls back to reading the ELF program headers directly.

## Remaining risks

- CI cannot prove how the platform behaves on a 16 KB device; it proves the
  bytes are aligned. A 16 KB AVD or real device run is the remaining evidence.
- The pinned NDK is installed per job (about 720 MB of download). If that
  install ever fails the job stops instead of quietly building with the image's
  revision; `android-ndk-version.txt` in the artifact records the revision that
  actually linked the shipped library.
- `targetSdk 35` was not exercised end-to-end by the API 34 emulator; see the
  table above.
