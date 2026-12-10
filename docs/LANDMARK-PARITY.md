# 西門紅樓 and 剝皮寮: two more walk-in landmarks

References: [Web `src/map/landmarks.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/landmarks.ts) and the landmark placement in [Web `src/map/district.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/district.ts) (v24.17). Native implementation: [`map/landmarks.rs`](../game/src/map/landmarks.rs); sign atlas: [`tools/generate_landmark_signs.py`](../tools/generate_landmark_signs.py).

## Player-facing behavior

- **西門紅樓** (Ximending, 353, −121): an octagon of red brick banded with white stone, arched windows on two storeys and a steep slate cap with eight dormers, a drum and a finial. The 紅樓 plaque hangs over the porch.
  - The octagon joins a long hall with a cross of arms (十字樓), each arm with a door at its end, under slate gables.
  - Inside are eight craft stalls (文創小店) along the walls, two tables down the middle, and a round tea-room counter (紅樓茶坊) under the octagon.
- **剝皮寮** (−160, 445): nine old shop-houses in a row behind a brick arcade (亭仔腳) of piers and round arches. The taller units have little pediments.
  - Every unit is a room of its own: a counter and shelves, a sign over the door, and a back door to the lane.
  - The nine shops are a herbal medicine shop, an old inn, savoury congee, a corner store, a rice mill, a barber, an old bookshop, a fabric shop and sundries. Shop names are invented or generic, as on the Web.
- The 18 stalls and shops can be searched. Their stock is fixed per shop (tea, coffee, pineapple cakes, cloth, medicine, rice, noodles, batteries…) and keeps its leftovers in the save.
- Walking in, or standing behind a landmark from the camera's side, cuts away everything of it above 1.5 m, as the Web does (see below). The rooms keep the rain off and count as cover from drones and air strikes.

## In the Zombie city

This build imports both landmarks from [DefendTaipei-Android #31](https://github.com/lijiabao1998/DefendTaipei-Android/pull/31). It then cuts them like the Web and fits them to the outbreak. The temple's changes are described in [TEMPLE-PARITY.md](TEMPLE-PARITY.md).

- **The cut, as on the Web.** The Web cuts a walk-in landmark with the same shader as the temple. While you stand inside its cut box (`walk.ub`), it discards every fragment of its walls, trim, roofs and signs above 1.5 m that lies inside the box or hides a floor point of the box from the camera. Furniture is not cut. The boxes are the Web's:
  - the Red House: x −20…42.5, z −13…13;
  - 剝皮寮: x −27.4…27.4, z −5.5…5.6.
  - Android scaled the walls to 30% and hid roofs and signs. Arched windows and white bands were squashed, and a 2.5 m wall still stood between the camera and you.
  - Here [`walkin.rs`](../game/src/map/walkin.rs) (shared with the temple) clips each mesh once, at build time, against the box and its column leaning toward the camera. What is cut lies exactly where the Web discards it.
  - The cut copy is drawn while you are inside the box, or while the box stands between the iso camera and you, as at the temple. While cut, the whole meshes move to the sun-only render layer, so the roofs still shade the rooms.
- **Infected navigation.** These walls are overlay colliders (group 6). The infected's flow field and straight-line test (`static_clear`, `los_static`) now read them within a circle round each landmark, as they read the temple's group 5. No infected spawns inside either footprint (`no_spawn`).
  - The Red House's doors are 3 m wide, and the game's own field leads a horde through them.
  - 剝皮寮's doors are 1.8 m (front) and 1.4 m (back). On the old 1.5 m field a cell could straddle a door that narrow, so whether a horde found it depended on where the grid fell. Since 2026-12-10 the field uses 0.25 m cells (the Web's), which always hold a row of free centres through a 1.4 m door; the unit test walks a horde in by the back door on the game's own field, with the infected's own 0.34 m body.
- **The Red House is the Mutual Aid network's supply point.** A cloth banner, 萬華互助網・物資站, hangs on a pole between the porch posts. Rice sacks, a pallet of water jugs and cardboard boxes stand along the octagon's north wall, and they are solid. A 每戶一份 notice stands on the tea-room counter facing the door, and battery camp lanterns burn on the counter and both display tables. The Web check's routes through the doors and down the hall stay clear.
- **剝皮寮 a few days in.**
  - Units 2, 5 and 7 (鹹粥, 理髮廳, 布行) have planks nailed across both shop windows. Those sit under the arcade, where the camera never sees them, so what the street shows is upstairs: unit 7, where nobody lights a lamp, has its upper windows nailed shut too, and unit 5 has a cardboard 有人住 勿入 hung between its lit windows.
  - On the street side of the west end pier a plywood board, painted ← 往龍山寺, points to the temple refuge.
  - At night the upper arched windows of units 2 and 5 are lit with the city's shared window glow (and go dark with the power).
- **Painted texts.** The banner, board and notices come from `assets/textures/outbreak_signs.png`. `tools/generate_landmark_signs.py outbreak` draws it from `PAINTED` in `landmarks.rs`, with the game's own bundled Noto Sans CJK TC subset. The shop signs keep the Android atlas.
- **Captures.** The scenery shard has five new stages (`04d36`–`04d40`) at 1280 × 800. Four come from the Web's own check (`v2417walkin.mjs`), all at 11:00: in front of the octagon, in the hall, on the street before the arcade, and in a shop. The fifth is the street before the arcade at 21:00. `DEFEND_TAIPEI_ZOMBIE_QA_WALK_INS_ONLY=1` runs only the temple's and these captures.

## How it fits the audited world

Like the walk-in temple, both landmarks are runtime overlays. The planned core buildings whose centres lie on their footprints or squares stay in `WorldData` unchanged:

- 西門紅樓: 2 buildings, including the OSM 西門紅樓 footprint.
- 剝皮寮: 4 buildings. Its own plot is a road; the buildings are on the street in front and the lane behind.

They join `WorldData::replaced`, which `landmarks::replaced_ids` builds after all planning. Every runtime system already skips that list: meshes, map, collision, doors, rooms, containers, stairs, rescue, snipers, liaison, banners, and sign and arcade lights.

Planned street objects on a landmark footprint stay in the planned data but are not drawn and do not collide (`landmarks::hides`): two street lamps at the Red House, a lamp and a tree at 剝皮寮, and the wrecks there. Hidden lamps are skipped by the spotlight selection. Wreck collider ids keep their numbers.

Walls, counters and pillars are dynamic colliders in `Obstacles` group 6, with ids from `0x5_0000_0000`.

## Boundaries

Each landmark is a few merged meshes plus their cut copies. Brick and slate are small procedural textures. The shop signs come from a pre-rendered atlas (Noto Serif CJK TC Bold), not text drawn at runtime, and so do the outbreak's painted texts (see above). The Web's occlusion cylinder, a dithered 6 m hole round the player outdoors, is not ported; behind a landmark the whole cut copy is drawn instead.

## Checks

Unit tests cover:

- the replaced buildings on footprints and squares, and that they are in the shared list with the temple's;
- walls stopping movement;
- the Red House front and end doors, and every 剝皮寮 unit opening from the arcade;
- all 18 searchables: clear, outside any planned building, fixed stock with real item ids;
- hidden street objects and roof areas;
- the collider id range.

`exterior_workload` reports the same world fingerprint as `main`, with every feature, commercial, street and budget gate passing.
