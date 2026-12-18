# Defend Taipei: Zombie · 保衛台北：屍城

An **Android-first Rust + Bevy** survival game with a shared desktop development and verification build.

## Wave 4: holding the shelter

The shelter is no longer a safe room. **Every night three waves of infected (22:30, 01:30, 04:00) come for the shelter door** and batter it; the door's integrity comes from the door, the board-up and steel-plate upgrades and the barricade, and planks repair it. Break it and they pour in — and the companions inside can be bitten. Until it is mended every wave after it walks straight in. A companion can keep watch and nail planks up during the night. A bitten companion carries the same infection as the survivor: give them an antiviral from your pack or the stockpile, or isolate them so that if they turn they take no one with them. Away from home, the night's waves are resolved without you, and you come back to whatever is left.

Every other door buys time, not safety: infected that saw or heard you go in beat on it, and one that has given way never shuts again. Upstairs they cannot reach you, but they wait at the foot of the stairs for a while.

Infected now navigate streets and open doorways (closed doors seal a building), and Settings → Game → **Outbreak** sets how many infected roam and besiege you and how fast infection grows. See [the Wave 4 design](docs/SHELTER-WAVE4.md).

## Synced engine upgrades (async loading, paving, doors & 24 weapons)

- **Async cold boot & real loading progress:** city planning runs on a background thread (`dt-world`) while [`BootPlugin`](game/src/boot.rs) steps startup work stage-by-stage behind a live loading bar (`LoadingScreen`) backed by six real HUD-free Zombie Wanhua captures and 14 outbreak survival tips. Preferences load in `BootStartup` before the loading screen reads language, and `Continue`/departure wait for the streets round the survivor (past the hand-built map, the outer tiles) without freezing. A street that will be seen also waits until the render world has compiled its pipelines (`loading::Compiling`; 25 real seconds at most, the bar's last stretch says 「準備畫面」): on screen is not yet drawn, and a quick Continue used to open on an almost empty city for two to three seconds while the run moved. The title and the opening hide the city, so the compiling goes on behind them, and an opening skipped before its street is drawn brings the screen back over the run's first frame. The run under the screen stands still until it has faded away (`loading::hold_world`): no clock, no bites, and Esc, Back or leaving the app meanwhile opens it on the pause menu.
- **Single-leaf Taiwanese doors & 騎樓 cutaway:** replaced double saloon doors with full-width single hinged doors, kept 騎樓 walkways outdoors for both building cutaway and shelter cover, and sealed the starting home door on a fresh run while keeping Zombie's landmark map markers and cold-continue safeguards.
- **Taipei street paving, terrazzo floors & 24 Web firearms:** batched alley green sidewalks, red/yellow curbs, yellow tactile paving, and open-lot micro-scenes alongside seamless terrazzo interiors, backlit fade, all 24 Web firearms (`GunFam::Launcher` included), sculpted 3D weapon models, and pooled casing/swing FX.

## The walk-in Longshan Temple

The solid block at 艋舺龍山寺 is now the temple of the [Web game](https://github.com/lijiabao1998/defendtaipei) (v24.15), by way of [DefendTaipei-Android #30](https://github.com/lijiabao1998/DefendTaipei-Android/pull/30). It has a granite square with stone lions, banyans and an arch, and a front hall with dragon pillars. Side corridors run round a courtyard with bell and drum towers, an incense burner and lanterns. The main and rear halls stand under curved swallowtail roofs. You can search four offering tables and two donation boxes.

Compared with that version:
- **Walking in looks like the Web.** Inside the walls everything above 1.5 m is cut away: walls, pillars, roofs, ceilings, lanterns and the eaves between the camera and the courtyard. Furniture stays. The roofs still cast their shadows on the halls. The same cut is used when the temple stands between the camera and you. Android only hid the roofs and kept 5 m walls between you and the camera.
- **The Web's old banyans.** The three banyans on the square have the Web's size and shape: wide dark crowns, aerial roots and buttressed trunks. A crown that hides you turns see-through. Android drew small street trees.
- **The infected know the walls.** Their pathing counts the temple's walls, so a horde chasing you comes in through the doors instead of pressing into the brick. No infected appears inside the walls.
- **It was a refuge.** Sleeping mats, bags and water jugs line the side corridors. A board of missing-person notes stands in the front hall, and candles burn on the altars.
- **Barter at the temple.** 龍山寺廟埕・以物易物 is now a real stall on the square, with a striped tarp, goods, crates and a work lamp. The Web keeps that trading spot 55 m away on the street, with nothing there.

See [the temple](docs/TEMPLE-PARITY.md).

## 西門紅樓 and 剝皮寮

Two more solid blocks are now landmarks you can walk into, from the Web game (v24.17) by way of [DefendTaipei-Android #31](https://github.com/lijiabao1998/DefendTaipei-Android/pull/31):
- **西門紅樓:** a red-brick octagon banded with white stone, under a slate cap with dormers. It opens onto a cross-shaped hall of eight craft stalls, and a tea room stands under the octagon.
- **剝皮寮:** nine old shop-houses behind a brick arcade. Each one is a room with a counter, shelves, a sign and a back door to the lane.

You can search all 18 stalls and shops.

Compared with Android:
- **Walking in looks like the Web.** The temple's cut works here too. Inside a landmark, or behind it, everything above 1.5 m is cut away: its walls, roofs and signs, and the gables and arcade fronts between the camera and you. Furniture stays, and the roofs still cast their shadows. Android shrank the walls to 30% and hid the roofs.
- **The infected know the walls.** Their pathing counts these walls too, so they come in by the doors. None appears inside.
- **The Red House is a supply point.** A 萬華互助網・物資站 banner hangs under the porch. Rice sacks, a pallet of water jugs and boxes are stacked in the octagon, and a 每戶一份 notice stands on the tea-room counter. Camp lanterns burn on the counter and the tables.
- **剝皮寮 a few days in.** Three shops have their windows boarded up, and one house is nailed shut upstairs too. Cardboard reading 有人住 勿入 hangs between two upper windows. A plywood board on the end pier points the way: ← 往龍山寺. At night two upper rooms are lit.

See [西門紅樓 and 剝皮寮](docs/LANDMARK-PARITY.md).

## 華西街觀光夜市

The pedestrian stretch of 華西街 is now the Web game's covered night market (v24.16), by way of [DefendTaipei-Android #32](https://github.com/lijiabao1998/DefendTaipei-Android/pull/32). A steel-truss arcade with a glazed barrel roof runs 184 m from 桂林路 to 廣州街, with shopfronts, boards and blade signs on both sides, red lanterns down the middle and a red and gold gate at each end. A stall stands out front on every other bay, and you can search each one for food.

Compared with Android:
- **Walking in looks like the Web.** On the covered street, both shopfront rows, the roof, the tubes and the lanterns are cut away above 1.5 m, as the Web cuts them. The boards and the floor stay. From behind the arcade only the part between the camera and you is cut. Android shrank the near row and hid the roof.
- **The infected know the arcade.** Columns, shopfronts, counters and gate pillars are walls to them, so a horde comes in through the gates and side lanes.
- **The market shut in the middle of an evening.** Stools are knocked over and lanterns are down. Cardboard on some counters says 小聲！牠們聽得到, and notes on others say 每攤留一份給後來的人. Shops with no stall are sprayed 已搜 ╳. At the 廣州街 gate, carts, a table and stools close both sides, leaving the middle open, under a 夜市暫停營業 banner.

See [華西街觀光夜市](docs/HUAXI-PARITY.md).

## Menus and screens

The menus follow the [Web game](https://github.com/lijiabao1998/defendtaipei)'s:
- **Title:** the Web's centred title, with a shield, a spaced gold 保衛台北：屍城 and a story that ends 死亡即永久結束. The menu is 繼續遊戲 (only with a save), 新遊戲, 設定, then 操作說明, 結局 and 製作名單. A big desktop window adds the Web's key hint.
- **結局:** the endings you have reached, with the day and how many times. Locked ones show ？？？ and a hint. The record is kept in `endings.json` beside the settings, so dying or starting a new run does not clear it, as on the Web.
- **Pause (Esc):** 繼續 and 儲存並返回主選單 as before, then the Web's 存檔, 地圖, 背包, 避難所, 日誌 and 操作說明, which shows the controls pages inside the menu. Tapping outside the menu resumes.
- **Panels:** long lists scroll. Drag them, use the wheel or PageUp/PageDown, or tap ↑ ↓. Shelter and journal rows have section headings, and every button label is centred. On a small phone on its side the panel packs its buttons into one row.
- **Copy:** the build notes, test wording and invented role traits are gone. The survivor page shows the Web's blurb and only the perks this build plays.
- **Phones:** the toolbar shows words without key letters. A large desktop window hides the stick until a finger touches the screen.

## Light, fog and shadows

The city is lit like [DefendTaipei-Android](https://github.com/lijiabao1998/DefendTaipei-Android) after its lighting pass ([#29](https://github.com/lijiabao1998/DefendTaipei-Android/pull/29), with the shadow fixes from [#30](https://github.com/lijiabao1998/DefendTaipei-Android/pull/30), [#31](https://github.com/lijiabao1998/DefendTaipei-Android/pull/31), [#51](https://github.com/lijiabao1998/DefendTaipei-Android/pull/51) and [#52](https://github.com/lijiabao1998/DefendTaipei-Android/pull/52)):
- **Tone and daylight:** ACES tone mapping and the Web's Taipei daylight curve, with a quick dawn, a flat humid day, a golden hour and a blue hour.
- **Sun and sky:** the sun's colour and direction move with the hour. Distance fog and the sky colour follow the time of day and rain.
- **Night:** a warm fill rises from the street, and the exposure opens by up to 1.3 EV, so lamp pools and lit windows still read on a phone screen.
- **On phones:** two-cascade 2048 px sun shadows and FXAA. MSAA stays off on phones because it can panic on some GPUs (bevy#8229); desktop uses 4× MSAA. Auto now starts the scene at 100%.
- **Keeping phone shadows steady:** shadows drop with the constrained 70%/60% performance tier. If sustained slow frames caused that drop, they stay off until the performance settings change. The sun turns in six-game-minute steps, so shadow edges do not crawl, and glides to each step over 1.5 seconds, so they do not jump either. GPU-counted draws made building shadows flicker on Adreno (Snapdragon) phones, so those phones draw without them.
- **The cutaway keeps its shadows:** a building that opens for the camera, or because you are inside it, is hidden from the camera only. Its roof and its walls keep their full shadow, on the street and in the rooms.

Only the picture changes. Gameplay night, curfew, the infected's night behaviour and the siege times are unchanged. See [Android performance](docs/ANDROID-PERFORMANCE.md).

## Wave 3: the infected

The streets of Wanhua now hold **a living population of infected**. Walkers shamble in crowds, runners sprint once they have a target, brutes shrug off gunfire and screamers call every infected within 75 m. They wander, follow sound, chase, claw and bite. Gunfire carries much farther for them than for the militia, sprinting is heard through walls and sustained shooting pulls a horde onto the shooter; sneaking, melee and closed doors keep you alive. The crowd grows every day, swells at night and thins in reclaimed districts.

A bite can pass the infection. It grows by the in-game hour through latent, fever, worsening and terminal stages; at 100 % the survivor turns. The broad-spectrum antiviral (pharmacies, medical shelves, militia kits, River Relief airdrops and barter markets) pushes it back and holds it for ten hours, but nothing cures it. The Defend Taipei flow is unchanged: survive eight days, scavenge, keep your shelter, break the Cordon Militia's hold on fifteen districts, and reach the helicopter on days 7–8. See [the Wave 3 design](docs/OUTBREAK-WAVE3.md).

## Wave 2: the Wanhua outbreak

The playable campaign now follows a **fictional infection disaster of unknown cause and calendar date**. Residents share supplies through Wanhua Mutual Aid, Neighbourhood Watch holds local routes, and River Relief provides radio contact, air support and helicopter evacuation. The opposing Cordon Militia are human breakaway cordon units controlling stores and junctions.

The opening, broadcasts, journal, conversations, equipment descriptions and endings use this setting in Traditional Chinese and English. Physical street notices retain Chinese text and now describe the fictional Cordon Militia's controls. Connecting all fifteen districts restores a relief corridor; it does not end the infection disaster. The inherited city layout, roles, items, vehicles, combat and survival timing remain in place.

Wave 2 reconstructed the world; Wave 3 (above) adds the infected, infection and hordes. Home and About state the current scope. The existing helicopter extraction is playable; the reserved boat ending is not an available route. See [the world contract](docs/WORLD-WAVE2.md).

### First-wave foundation

This repository contains the native foundation imported from [DefendTaipei-Android](https://github.com/lijiabao1998/DefendTaipei-Android/tree/6dbfd691cd5c82ffd375da20711533596cd52102), with its own Android application, desktop executable, preferences and saved games. Procedural vehicle and character models are corrected against the pinned [Web v24.42.0 source](https://github.com/lijiabao1998/defendtaipei/tree/b9b0a2736642b37dd45925a4719dfef08b8f36b4).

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
| Current world | `wanhua-outbreak-v1`, revision `1` |
| Current save | `defendtaipei-zombie-outbreak-v2.json`, schema `2` |
| Preserved first-wave save | `defendtaipei-zombie-v1.json` |
| Diagnostic share authority | `tw.lijiabao.defendtaipei.zombie.performance_reports` |

The app can be installed alongside the original Android game. It does not automatically import or replace the original game's saved data. Development overrides use `DEFEND_TAIPEI_ZOMBIE_SAVE_DIR` and `DEFEND_TAIPEI_ZOMBIE_SETTINGS_DIR`; old `DEFEND_TAIPEI_*` overrides are ignored. Android uses its own private application directory.

Only a valid current-world save enables Continue. First-wave saves remain untouched and receive a title-screen notice, but cannot be continued as the new story. Required schema/world identity is checked before loading; a corrupt or incompatible current file never falls back to the older one. The original fixture is retained for rejection and byte-preservation checks. A separately documented Outbreak QA fixture supplies mechanical reference scenarios and is not a production migration.

Same-signer APK updates preserve application data normally. The test updater can also preserve **both known progress files** when a deliberate cross-signer uninstall/reinstall is necessary, validating each backup before uninstalling and restoring it to its own slot. Cross-signer migration does not preserve preferences; settings reset. It is not a general backup of all private application data.

### Model corrections

- Scooter front shields, bicycle frames/forks, motorcycle geometry, van glazing, garbage-truck cab/windows and sloped armored-vehicle fronts follow the original Web builders.
- Bat, pipe, hammer and knife meshes and grip angles use the original shapes. Character fabric groups, footwear colour decisions and firearm material values follow the source; lathe/capsule surfaces follow the original geometry conventions.
- `tools/generate_model_reference.cjs` executes the pinned Web builders using three.js r170. The resulting fixture checks **27 corrected components across 12 vehicle kinds** independently of the Rust generator.
- `--model-qa` renders the real production models in an isolated inspection gallery. The inherited native QA separately renders the actual city, menus, interactions and save/Continue flow.

Model geometry alignment does not imply identical Web pixels. Textures, renderer lighting and some native batching remain different. See [the model audit](docs/MODEL-PARITY-WAVE1.md) and [the migration record](docs/MIGRATION-WAVE1.md).

## Install the Android test build

**Latest build, direct APK (no zip):** [DefendTaipeiZombie-arm64.apk](https://github.com/lijiabao1998/DefendTaipei-Zombie/releases/latest/download/DefendTaipeiZombie-arm64.apk)

Every push to `main` that passes all CI checks is published as a [GitHub Release](https://github.com/lijiabao1998/DefendTaipei-Zombie/releases) named after its commit, with the tested APKs attached as plain files, their SHA-256 sums and the identity/signature reports. The 15 newest builds are kept. Older revisions remain available from a successful [CI run](https://github.com/lijiabao1998/DefendTaipei-Zombie/actions/workflows/ci.yml): download **DefendTaipeiZombie-arm64-debug-apk** and unzip it.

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

Prerequisites: Android SDK platform 35, Android NDK r28c or newer (r27 works because the alignment flag is set explicitly), JDK 17, `cargo-ndk` and the Rust target. The build targets API 35 and ships 16 KB page-size aligned native libraries; see [ANDROID-SDK-35.md](docs/ANDROID-SDK-35.md).

```sh
rustup target add aarch64-linux-android
cargo install cargo-ndk
# Set ANDROID_HOME and ANDROID_NDK_HOME for your installations.
cargo ndk -t arm64-v8a -P 31 -o android/app/src/main/jniLibs \
  build --locked --release -p defend_taipei_zombie_android
# The 16 KB page-size gate: every PT_LOAD segment must be aligned to 0x4000.
python3 scripts/verify-so-16kb.py \
  android/app/src/main/jniLibs/arm64-v8a/libdefend_taipei_zombie_android.so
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

The full workflow retains all 101 native gameplay/visual captures, the four model galleries, audio and Android emulator gates. A separate world gate renders 22 actual game views: eleven stages in both languages, including the outbreak alert in portrait, short landscape and the smallest supported 320×568 layout, About at 800×360 and the title/briefing at 320×640. It drives the production story dispatcher, saves and reloads the campaign, records rendered glyphs and inherited clipping, and preserves the original save bytes. The final-ending view uses an explicit fourteen-district setup plus the real last-district event; separate combat checks still exercise fourteen-to-fifteen completion.

Storage tests perform real save and preference writes in isolated subprocesses and verify rejection before live-state mutation. Android update evidence checks both progress files across signer transitions. Package/JNI/linkage checks and built-APK identity verification remain required.

Use the exact [Actions result](https://github.com/lijiabao1998/DefendTaipei-Zombie/actions) to establish which gates passed for a particular build. Software-rendered captures do not measure phone frame rate, heat, battery drain or felt vibration. The inherited tactical-field implementation runs CPU work through `AsyncComputeTaskPool`; its hardware-name labels do not establish NPU execution.

## Source and asset provenance

| Source | Pinned revision |
| --- | --- |
| Native foundation | `lijiabao1998/DefendTaipei-Android@6dbfd691cd5c82ffd375da20711533596cd52102` |
| Lighting import | `lijiabao1998/DefendTaipei-Android@3e36ffbf18cc052bb0a70d8091d0f3be57c64d8c` (#29), plus the shadow parts of `322c190` (#30) and `f4bf145` (#31), and the shadow fixes `2a623cc`, `bdb4a3a`, `252cf5b` (#51) and `074b453` (#52) |
| Temple import | `lijiabao1998/DefendTaipei-Android@322c1903f46eeaa114c5840398442b876f8d2bb4` (#30), a port of Web `src/map/temple.ts` (v24.15) |
| Red House and 剝皮寮 import | `lijiabao1998/DefendTaipei-Android@f4bf1452b94076b8bb527f1682cb3f3bedaf028b` (#31), a port of Web `src/map/landmarks.ts` (v24.17) |
| 華西街 import | `lijiabao1998/DefendTaipei-Android@8c51b3113a38f24072dd30fe428238bac68a1e9a` (#32), a port of Web `src/map/huaxi.ts` (v24.16) |
| Web geometry/game reference | `lijiabao1998/defendtaipei@b9b0a2736642b37dd45925a4719dfef08b8f36b4` · v24.42.0 |
| Vehicle fixture geometry runtime | three.js `0.170.0` |

The native baseline is the one selected in V76. Later upstream changes are not automatically imported; the lighting, temple, landmark and 華西街 imports above are the only ones so far. Historical parity documents and [the original Android README](docs/UPSTREAM-ANDROID-README.md) describe that upstream work and may contain old identifiers or earlier milestone limits; this README and the current [world contract](docs/WORLD-WAVE2.md) define the playable Zombie build.

Map data: © OpenStreetMap contributors, ODbL. Font notices remain in [assets/LICENSES.md](assets/LICENSES.md) and [assets/fonts/OFL.txt](assets/fonts/OFL.txt). Original audio attribution/checksums remain in [assets/audio/CREDITS.md](assets/audio/CREDITS.md). No original provenance or asset notices were removed.
