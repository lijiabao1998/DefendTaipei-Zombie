# Defend Taipei: Zombie · 保衛台北：屍城

An **Android-first Rust + Bevy** survival game with a shared desktop development and verification build.

## First migration wave

This repository contains the native foundation imported from [DefendTaipei-Android](https://github.com/lijiabao1998/DefendTaipei-Android/tree/6dbfd691cd5c82ffd375da20711533596cd52102), with its own Android application, desktop executable, preferences and saved games. Procedural vehicle and character models are corrected against the pinned [Web v24.42.0 source](https://github.com/lijiabao1998/defendtaipei/tree/b9b0a2736642b37dd45925a4719dfef08b8f36b4).

**The first wave is a foundation test build.** It still runs the imported Wanhua survival/combat campaign. Zombie behaviour, infection, a new campaign and new factions are later work. Home and About identify this scope in Traditional Chinese and English.

The inherited foundation includes streamed city geometry, Chunk/LOD, touch controls, six survivor roles, inventory and scavenging, shelter survival, ground vehicles, weather, combat, save/Continue, audio and device settings. The original campaign's systems remain useful integration tests during the migration.

### Independent application and data

| Component | Zombie build |
| --- | --- |
| Android application ID | `tw.lijiabao.defendtaipei.zombie` |
| Android entry point | `tw.lijiabao.defendtaipei.zombie.MainActivity` |
| Native library | `libdefend_taipei_zombie_android.so` |
| Shared game crate | `defend_taipei_zombie` |
| Desktop executable | `defend-taipei-zombie` |
| Desktop application-data directory | `DefendTaipeiZombie` |
| Save file | `defendtaipei-zombie-v1.json` |
| Diagnostic share authority | `tw.lijiabao.defendtaipei.zombie.performance_reports` |

The app can be installed alongside the original Android game. It does not automatically import or replace the original game's saved data. Development overrides use `DEFEND_TAIPEI_ZOMBIE_SAVE_DIR` and `DEFEND_TAIPEI_ZOMBIE_SETTINGS_DIR`; old `DEFEND_TAIPEI_*` overrides are ignored. Android uses its own private application directory. The save schema remains version 1, so imported fixtures can verify compatibility when deliberately supplied to QA.

### Model corrections

- Scooter front shields, bicycle frames/forks, motorcycle geometry, van glazing, garbage-truck cab/windows and sloped armored-vehicle fronts follow the original Web builders.
- Bat, pipe, hammer and knife meshes and grip angles use the original shapes. Character fabric groups, footwear colour decisions and firearm material values follow the source; lathe/capsule surfaces follow the original geometry conventions.
- `tools/generate_model_reference.cjs` executes the pinned Web builders using three.js r170. The resulting fixture checks **27 corrected components across 12 vehicle kinds** independently of the Rust generator.
- `--model-qa` renders the real production models in an isolated inspection gallery. The inherited native QA separately renders the actual city, menus, interactions and save/Continue flow.

Model geometry alignment does not imply identical Web pixels. Textures, renderer lighting and some native batching remain different. See [the model audit](docs/MODEL-PARITY-WAVE1.md) and [the migration record](docs/MIGRATION-WAVE1.md).

## Install the Android test build

Open a successful [CI run](https://github.com/lijiabao1998/DefendTaipei-Zombie/actions/workflows/ci.yml) for the revision you want to install. Download **DefendTaipeiZombie-arm64-debug-apk**, unzip it and install `DefendTaipeiZombie-arm64-debug.apk`.

Requirements: **Android 12/API 31 or newer**, **arm64-v8a**, and **Vulkan**. This is a development APK signed with the inherited, explicitly public AOSP testing key. Production signing and store publication are separate milestones. The x86_64 APK is for emulator verification.

Each APK artifact includes a signature result and an identity report verifying the compiled package/activity, native ABI, embedded source revision and packaged assets. CI also exercises normal Android touches, save/Continue, settings, rotation and save-preserving test updates.

## Build on desktop

Use Rust **1.97.1** and the required Linux development libraries:

```sh
sudo apt-get install libasound2-dev libudev-dev libwayland-dev libxkbcommon-dev pkg-config
cargo run --locked -p defend_taipei_zombie
# Optimized local build:
cargo run --locked -p defend_taipei_zombie --release
```

The same game crate supports Windows and macOS. To launch a compiled desktop binary directly, set `BEVY_ASSET_ROOT` to this checkout's `game` directory.

## Build Android

Prerequisites: Android SDK platform 34, Android NDK, JDK 17, `cargo-ndk` and the Rust target.

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk
# Set ANDROID_HOME and ANDROID_NDK_HOME for your installations.
cargo ndk -t arm64-v8a -P 31 -o android/app/src/main/jniLibs \
  build --locked --release -p defend_taipei_zombie_android
cd android
bash ../scripts/gradle-assemble.sh assembleDebug
```

The resulting APK is `android/app/build/outputs/apk/debug/app-debug.apk`.

## Verification

```sh
cargo fmt --all -- --check
python3 -m unittest discover -s scripts/tests -p 'test_*.py'
bash scripts/test-gradle-assemble.sh
CARGO_PROFILE_DEV_DEBUG=0 cargo clippy --locked --workspace --all-targets -- -D warnings
CARGO_PROFILE_DEV_DEBUG=0 cargo test --locked -p defend_taipei_zombie --lib
cargo run --locked -p defend_taipei_zombie -- --model-qa
```

The full workflow retains the imported native gameplay/visual, audio and Android emulator gates. New storage tests perform real save and preference writes in isolated subprocesses while preserving sentinel files belonging to the original game. This is in addition to package/JNI/linkage checks and verification of the built APK.

Use the exact [Actions result](https://github.com/lijiabao1998/DefendTaipei-Zombie/actions) to establish which gates passed for a particular build. Software-rendered captures do not measure phone frame rate, heat, battery drain or felt vibration. The inherited tactical-field implementation runs CPU work through `AsyncComputeTaskPool`; its hardware-name labels do not establish NPU execution.

## Source and asset provenance

| Source | Pinned revision |
| --- | --- |
| Native foundation | `lijiabao1998/DefendTaipei-Android@6dbfd691cd5c82ffd375da20711533596cd52102` |
| Web geometry/game reference | `lijiabao1998/defendtaipei@b9b0a2736642b37dd45925a4719dfef08b8f36b4` · v24.42.0 |
| Vehicle fixture geometry runtime | three.js `0.170.0` |

The native baseline is the one selected in V76. Later upstream changes are not automatically imported. Historical parity documents and [the original Android README](docs/UPSTREAM-ANDROID-README.md) describe that upstream work and may contain old identifiers or earlier milestone limits; this README and the migration record define the Zombie build.

Map data: © OpenStreetMap contributors, ODbL. Font notices remain in [assets/LICENSES.md](assets/LICENSES.md) and [assets/fonts/OFL.txt](assets/fonts/OFL.txt). Original audio attribution/checksums remain in [assets/audio/CREDITS.md](assets/audio/CREDITS.md). No original provenance or asset notices were removed.
