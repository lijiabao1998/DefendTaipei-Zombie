# First native migration wave — V77

## Scope recovered from V76

The requested first wave establishes an Android-first native project with a shared desktop verification entry point and corrects procedural models against the Web game. V76 selected native commit `6dbfd691cd5c82ffd375da20711533596cd52102` and Web commit `b9b0a2736642b37dd45925a4719dfef08b8f36b4`.

The new repository initially contained only its bootstrap README at `46cdd91cc637c864ff65e247a7f60032fe10dde8`. V76's described unpublished implementation was not present in accessible worktrees, stashes or Git objects. V77 reconstructs that work from the pinned sources; it does not claim to have recovered those missing edits.

## Implementation

### Shared workspace and independent installation

`game/` contains the shared `defend_taipei_zombie` crate; `mobile/` exports `defend_taipei_zombie_android`. The desktop executable is `defend-taipei-zombie`. Android's namespace, application ID, Java packages, manifest library and all six JNI callbacks consistently use the new identity.

The report provider authority derives from the installed package. Its existing report-only URI/path restrictions remain in force. Emulators and the update helper now address only `tw.lijiabao.defendtaipei.zombie`; normal testing must never clear or uninstall the original game.

### Separate storage

The Zombie save filename is `defendtaipei-zombie-v1.json`. Desktop defaults use the `DefendTaipeiZombie` app directory; Android defaults use the package-private files directory. Preferences and diagnostics use the new app's settings directory. All environment overrides are under `DEFEND_TAIPEI_ZOMBIE_`.

The new Linux integration test runs in child processes with temporary XDG paths and explicit override paths. It leaves the original app's save/preferences in place, writes and reloads the Zombie save/preferences, deletes the Zombie save, and verifies the original bytes are unchanged. It deliberately sets legacy overrides to ensure they cannot redirect the new app into old data. Existing save validation and atomic replacement remain intact.

### Source-based models

Vehicle corrections are render-only: source transforms, component sizes, missing details and sloped-front vertices. Existing fleet identities, gameplay collision dimensions, placement and saved state remain unchanged. The reference generator executes original Web code with real three.js geometry and records source file hashes. Canvas text drawing is stubbed only for geometry extraction; the fixture makes no texture/pixel claim.

Character corrections include the four original melee shapes, grip rest rotations through animation, cloth family/roughness separation, firearm material values, the original linear-colour decision for shoe detail, and source-compatible lathe/capsule surfaces. See [MODEL-PARITY-WAVE1.md](MODEL-PARITY-WAVE1.md) for exact mappings and remaining gaps.

The separate model gallery renders production model builders for inspection. It does not spawn normal gameplay and must not be reported as an in-game encounter or performance measurement. The inherited native capture suite (101 since the walk-in landmarks and 華西街) still tests actual gameplay scenes and the continuous save/Continue flow.

### Build and delivery checks

CI uses Rust 1.97.1 and the committed lockfile. The inherited required checks are retained, including desktop compilation/Clippy/tests, native graphics shards, actual audio output and the Android emulator workflow. The APK checker additionally inspects the compiled manifest, ELF ABI, new library name, embedded Git revision, ZIP integrity and each packaged asset.

Build outputs use the Zombie name to prevent confusing the new testing APK with the original game. The existing AOSP public development key remains a test fixture; production signing is not configured by this migration.

## Acceptance evidence

Each exact source revision must be paired with its CI result and artifact reports. A checked-in workflow, passing helper tests or generated source fixtures alone do not establish Android runtime success. The V77 completion record is appended after verification, with any unresolved gates called out explicitly.

## Boundaries for the next wave

The inherited campaign remains the executable foundation. Zombie AI/infection, reworked factions/story, multilingual narrative expansion, downloadable content, automatic content updating and store release have not been implemented in this wave. Initial model alignment also leaves differences in texture synthesis, renderer lighting and some native mesh batching.

The original Android upstream had advanced to `3e36ffbf18cc052bb0a70d8091d0f3be57c64d8c` (PR #29, Web-like lighting) when V77 resumed. That later rendering change is not part of V76's pinned import and should be evaluated as a follow-up with its lighting/pixel gates. The original Android repository is untouched by this migration.

The inherited `npu.rs` computes the tactical field on CPU. Labels inferred from a phone's SoC are not evidence of an NPU backend. Phone FPS, thermal response, power consumption and visual parity must be measured separately on hardware.
