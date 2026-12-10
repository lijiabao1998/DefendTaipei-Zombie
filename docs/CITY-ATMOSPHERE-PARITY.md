# Wanhua frontage, rain and powered night lighting

The lighting sections below document the original atmosphere baseline. The
subsequent [lighting wave 4](WANHUA-LIGHTING-WAVE4.md) replaces its shared
window/lamp glow and six point-light selection with separate glow roles and a
bounded directional street/sign/arcade pool. The weather, power and gameplay
boundaries described here remain in force.

This wave extends the previous street-wear work with everyday frontage details and a
visible response to the existing clock, weather and electrical supply. The reference
remains Web **v24.42.0**, commit
[`b9b0a2736642b37dd45925a4719dfef08b8f36b4`](https://github.com/lijiabao1998/defendtaipei/tree/b9b0a2736642b37dd45925a4719dfef08b8f36b4).

## Reference map

| Web source | Native implementation |
| --- | --- |
| [alley.ts](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/alley.ts): shallow shop awnings, service cables, domestic plants and bounded pools of nearby lights | `map/detail.rs`: frontage-life geometry; `map/atmosphere.rs`: local light pool |
| [litwin.ts](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/litwin.ts): night/power dependent occupied windows | Existing native window panes and lamp material now follow the gameplay clock and power supply |
| [rain.ts](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/systems/rain.ts): local visible rain and wet ground | `map/atmosphere.rs`: one reusable rain mesh and shared surface wetness |
| [lamps.ts](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/core/lamps.ts): bounded street-lamp rendering | Existing streamed native lamp meshes plus four nearby shadowless spill lights |

## Frontage life

At the existing near-detail distance, a building can receive at most two decorated
solid frontage spans. Short sagging service cables attach to the same building; they
do not jump between independently streamed chunks. Exposed shop houses can carry
shallow worn green, red-brown or grey corrugated awnings, with a drip edge and diagonal
brackets. Buildings with an existing arcade ceiling do not receive a second ceiling.

Small terracotta or grey-green pots with long leaves sit against the wall only when
there is a clear walking strip outside them. Placement rejects the carriageway,
another building's footprint, nearby walls and the enlarged doorway corridor used by
the moving doors. Pots are intentionally distinct from the brown searchable containers
and blue water fixture; these are passive visual details, not new loot interactions.

The layer uses the existing vertex-colour material and, for awnings, the existing tin
material. Leaves join the vertex-colour batch rather than introducing a foliage draw
for every building. Geometry is bounded by two spans and tested below 2,200 vertices
per building. Existing near-detail unloading and building cutaway also remove these
details. No new global collision segments are introduced by frontage dressing.

## Time, power and rain

`map::atmosphere::AtmospherePlugin` owns scene lighting after the gameplay `WorldSet`.
`worldplay::update_environment` continues to update the combat and audio environment;
it no longer writes the sun or global ambient light. This avoids competing lighting
systems.

- Dawn blends from 05:30 to 07:00 and dusk from 17:30 to 19:30. These are rendering
  transitions; patrol and survival rules retain their existing gameplay night times.
- The existing shared window/lamp and horizontal/vertical sign materials become
  emissive with darkness while electricity is available. Cutting power immediately
  disables that emission and all pooled spill lights. Occupied-room panes retain
  their curtains, frames and iron cages; opaque reflective glazing no longer covers
  the emissive pane and hides the room light. Parked vehicles' headlamp
  housings use passive vertex-colour geometry, so municipal power does not switch
  every parked car's headlights on.
- A fixed pool of **four street lights and two sign lights** is repositioned to nearby
  actual lamp/sign locations every half-second. Selection is deterministic, limited
  to 32 metres, and adds no entities as the player travels. Both shadow maps and
  contact shadows are disabled. The lamps add local illumination, not new gameplay
  sight or stealth rules.
- The existing saved weather amount controls visible rain. One reusable mesh draws
  at most **240 short streaks**, refreshed at up to 30 Hz. Positions under a building
  footprint, including an arcade, are excluded. The mesh is hidden when there is no
  rain or no active run. Pausing freezes its fall animation.
- The existing saved wetness darkens asphalt, paving and curbs and lowers their
  roughness. Rain reduces daylight intensity. There are no screen-space reflections,
  volumetric fog, per-drop entities, rain shadows or additional GPU feature requirements.

Rain is a local presentation effect, not an exact reproduction of the Web particle
stream. The six spill lights are deliberately shadowless and do not establish correct
light occlusion through every wall. This work also does not add the Web alley's entire
market/cart/temple scene, point-light pool sizes or puddle simulations. Existing geometry and shared materials keep this bounded on mobile;
measured physical-phone performance remains a separate check.

## Night glow after the Web (2026-12-09)

Side by side with the Web at the same hour, the first port's night was about twice
as bright on average and a flat blue-grey: the sky light (260 with power, 95 without)
lit everything, while the city's own lights were dim and a single orange. Changes:

- **Emitters carry three.js' ACES input scale** (`atmosphere::ACES_INPUT`, 1/0.6).
  Camera exposure only applies it to lit surfaces, so the Web's emissive numbers
  land lower on Bevy's curve without it. All levels live in `atmosphere::glow`.
- **Occupied panes are unlit**, like the Web's `MeshBasicMaterial`: each pane keeps
  its own colour (bulb, warm, cold white), at `0.42 + 0.58 min(1, 1.3 night)` with
  power and `0.18 (1 − night) + 0.04` without. The 16 % the Web draws as
  `paneCandle` are `Mat::CandleGlow`: lit like the others with power, and after the
  blackout an unsteady candle or camping lamp, the only light left in the street.
- **Lit windows in the walls** (`litwin.ts`, v24.32): a fifth of the painted
  windows in the wall textures light up at night while there is power, in a bulb's
  yellow, a tube's white or a television's blue, some behind a curtain or a blind.
  The cutaway shader decides per window tile with an integer hash of the tile and
  the wall's plane, so there is no texture, geometry or draw call added.
- **Street lamps** are the Web's 0xffc070: the heads at `2.5 night`, the pools
  stronger (400 000 lm) and a little wider (16 m, 0.95 rad), so they stand clear of
  the sky. Arcade tubes are the Web's warm white. Signs follow the Web's night
  values (0.4 for shop signs, 0.97 for projecting ones) but stay dark by day: the
  sun already lights them, and the temple's plaques share their atlas.
- **The sky at night** is 150 with power and 60 without (still well above the Web,
  whose street sinks on a phone), and a soft 0xb8c8df light follows the survivor at
  night, the Web's `nightAdapt`.

Measured on the lighting fixture at 22:00 (mean luma, Web / native before / after):
powered night 0.057 / 0.109 / 0.079, blackout 0.035 / — / 0.030. The difference
between power and blackout is now larger than the Web's.

## Day and dusk after the Web (2026-12-10)

The first port lit the day with a 12 000 lux sun, five times the Web's in Bevy's
units. Sunlit ground was about four times as bright before the tone map, and the
grey fog on top washed the street out: on the shophouse capture (04d14) the noon
mean luma was 0.58, against about 0.30 now and the Web's 0.32 on the lighting
fixture. Changes, all in `map/atmosphere.rs`:

- **One unit of a three.js light is `WEB_LUX`, 996 lux.** Bevy shades
  `albedo × E / π × exposure`, three.js `albedo × I / π / 0.6`; at the day
  exposure (EV100 8.96) the two meet at `E = I × 2 × 2^8.96`.
- **The sun is the Web's** `0.15 + 2.2 day` in those units, 2 341 lux at noon,
  handing over to the native moonlight (220 lux) at night.
- **The sky is the Web's hemisphere light** (sky `HSL(0.6, 0.5, 0.35 + 0.45 day)`,
  ground 0x4a4030, intensity `0.25 + 0.75 day`), split in two. The ambient gives
  every face the mean of sky and ground, what a wall gets, divided by Bevy's
  ambient factor 0.4524 (EnvBRDFApprox at roughness 1; the DFG table is off).
  A shadowless `SkyFill` straight down adds the other half of the sky to roofs
  and the street. The night sky stays as the night pass set it; dusk blends the
  two. The old ground fill from below is gone: the ambient carries the ground.
- **The fog is mixed like the Web's.** three.js mixes its fog into the finished,
  tone-mapped pixel with `smoothstep(60, 160, depth)`; Bevy mixes it in before
  the tone map. By day the native fog colour is the one Bevy's ACES turns into
  the Web's on-screen fog (`atmosphere::untonemap`), and the linear ramp runs
  70–260 m, the best fit of the Web's pixels over the 52–102 m the camera sees at
  any zoom. The night keeps the Web's colour and 60–160 m as the night pass
  matched them; dusk is in between (`atmosphere::street_fog`).

Measured on the lighting fixture, dry (mean luma, Web / native): noon 0.320 /
0.285, 18:33 0.127 / 0.106, 22:00 unchanged at 0.059 / 0.079. The two scenes are
not the same buildings (generation and the cutaway differ), so the means only
say the same range. With one renderer's own scene at two hours, the light before
the tone map at 18:33 is 0.28 of noon's in the Web and 0.35 natively (the native
exposure already opens 0.67 EV towards the night), with the same shift to blue.

## Verification

Unit checks cover smooth day/dusk/night transitions, the Web's daylight sun, sky
and on-screen fog, immediate power-off behavior,
rain/wet daylight reduction, deterministic and range-limited light selection, bounded
rain geometry, roof exclusion and occupied panes remaining visible through their
window frames. The frontage check builds real nearby world geometry
and checks mesh budgets, carriageway separation and the entire moving-door corridor.

Native QA can inspect `AtmosphereState` for actual submitted `active_lights` and
`rain_streaks`, along with `night`, `power` and `wetness`. Dedicated day, rain, powered
night and blackout captures validate presentation with the actual renderer. See the
CI run for the revision being installed for final pass/fail results.
