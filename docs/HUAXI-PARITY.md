# 華西街觀光夜市: the covered night market

References: [Web `src/map/huaxi.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/huaxi.ts) and its placement in [Web `src/core/main.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/core/main.ts) (v24.16). Native implementation: [`map/huaxi.rs`](../game/src/map/huaxi.rs); sign atlas: [`tools/generate_huaxi_signs.py`](../tools/generate_huaxi_signs.py).

## Player-facing behavior

- The pedestrian stretch of 華西街 from 桂林路 to 廣州街 (about 184 m, 41 bays of 4.5 m) is covered by a steel-truss arcade. Arched rafters, purlins and a glazed barrel roof span 8.8 m between the shopfronts.
- Each bay has shopfronts on both sides: a wall with a lit window and a half-down shutter, a fascia board, sometimes a blade sign over the walkway, and a fluorescent tube under the eave. Where another road or lane meets the street the row stays open.
- The 16 invented boards: 海產, 當歸鴨, 鱔魚麵, 魯肉飯, 米粉湯, 麵線, 肉粥, 蜜餞, 青草茶, 藥燉排骨, 甜不辣, 足底按摩, 腳底按摩, 古早味, 水果, 金飾.
- Red lanterns hang down the middle. A red and gold gate stands at each end, with the lit 華西街觀光夜市 plaque and a tiered roof built like the temple's.
- A stall stands out front on every other bay: a counter with its goods and two stools. Each one can be searched for food (bento, noodles, oden, congee, tofu, tea…). What a stall holds is fixed and its leftovers stay in the save.
- At night, while there is power, the boards, tubes and lanterns light up and the patterned floor glows a little. Power loss puts them out.
- Walking in, or standing within 2.6 m of the shopfronts, cuts the arcade as the Web does (see *In the Zombie city*). Under the roof there is no rain, and it counts as cover from the sky.

## How it fits the audited world

The arcade stands on the street, so no planned building is replaced and the world identity is untouched.

- **Hidden street objects:** street lamps (10) and wrecks (52) planned on the walkway, within the half width plus 0.2 m of the street, are neither drawn nor solid. This goes through `landmarks::hides`, so hidden lamps also drop out of the spotlight selection. Furniture in the shops behind the facades is untouched.
- **Colliders:** columns, shopfront walls, counters and gate pillars are dynamic colliders in `Obstacles` group 7, with ids from `0x6_0000_0000`.
- **Patrols:** planned patrols may still walk down the arcade. Only solid landmarks clip routes.
- **Layout:** it replays the Web's random stream draw for draw (`0x48a51`, the same order of draws), so the same stalls stand in the same bays.
- **Vehicles:** the planned vehicle fleet is unchanged.

## In the Zombie city

The arcade comes from [DefendTaipei-Android #32](https://github.com/lijiabao1998/DefendTaipei-Android/pull/32). The Zombie build changes the following.

- **The Web's cut.** `huaxi.cut` is a box turned along the street. It runs from the first frame to the last, 2.5 m past each end, and `[-HW + 0.8, HW + 0.8]` across, measured along `(-U.z, U.x)` as the shader does. While you are on the covered street, every fragment of the steel, lamps, glass and gate tiles above 1.5 m is dropped if it is inside that box or hides a floor point of it from the camera. That takes both shopfront rows, the roof, tubes and lanterns down to 1.5 m. The boards and the floor stay, as on the Web.
  - Here the region is clipped out of the meshes once, when they are built. [`walkin::TurnedCut`](../game/src/map/walkin.rs) turns the mesh into the box's frame and uses the same clipper as the temple, 西門紅樓 and 剝皮寮.
  - Android scaled the near row down and hid the roof layer instead.
- **Behind the arcade.** The Web's occlusion cylinder cuts round the line from the camera to you. Here the street is cut into sections of four bays. Standing behind the arcade cuts only the sections within 9 m of where that line crosses it, so you see yourself through a notch rather than losing the whole roof.
- **As bright as the Web at night.** three.js scales everything by 1 / 0.6 before its ACES curve. The camera's exposure does that only for lit surfaces, so the boards' glow and the unlit tubes, lanterns and windows take that factor in `light_huaxi`. The tiles glow at 1.0 rather than the Web's 0.42, in the Web's warm 0xfff2d8 converted to linear light. On the Web the tiles also catch sky and street light at night, which this floor does not. Android used the Web's numbers unscaled, and its market at 21:00 was about half as bright.
- **The infected read the arcade.** Columns, shopfront walls, counters and gate pillars (group 7) are walls to navigation near the market. A horde comes in through the gates and the open side lanes instead of pressing into a shopfront.
- **The market shut in the middle of an evening.**
  - Stools are knocked over and red lanterns are down on the walkway.
  - Some stall counters carry a cardboard 小聲！牠們聽得到 ("Quiet! They can hear"); others have a 每攤留一份給後來的人 note taped on the front ("leave one share at each stall for whoever comes next").
  - Shops with no stall in front are sprayed 已搜 ╳ under their windows.
  - At the 廣州街 gate, stall carts, a folding table and stacked stools close both sides, leaving 3.4 m open in the middle. A 夜市暫停營業 banner is draped over the east side.
  - All of it sits below the cut, so it stays in view when you walk in. It is drawn from its own random stream, so the Web's layout keeps every draw.
- **Painted texts.** They are `PAINTED` cells 4–7 in [`landmarks.rs`](../game/src/map/landmarks.rs), baked by `tools/generate_landmark_signs.py outbreak` with the bundled UI font.
- **Captures.** The scenery shard has four new stages at 1280 × 800:
  - `04d41`, `04d42` and `04d43` are the Web check's (`v2416huaxi.mjs`): the middle of the market at 11:00, 4 m past the 廣州街 gate, and the middle at 21:00 with power.
  - `04d44` looks back at the market from 廣州街, 12 m out, where nothing is cut.
  - `DEFEND_TAIPEI_ZOMBIE_QA_WALK_INS_ONLY=1` runs these with the other walk-in landmarks.

## Boundaries

As on the Web, the arcade casts no shadows and has no real lights; it glows through its unlit lamp material and its emissive boards and floor. The infected's flow field uses the Web's 0.25 m cells, so a horde finds any side lane at least 1.03 m wide (see `docs/SHELTER-WAVE4.md`, Navigation).

## Checks

Unit tests cover:

- the walkway being open from gate to gate;
- the near row being on the camera side, and the cut covering the walkway;
- the cut taking everything above 1.5 m in its box and over it, only round you from behind, and nothing from the camera's side;
- the 廣州街 carts closing both sides and navigation leading a horde in through the gap;
- every stall being reachable and searchable, with real food item ids;
- shopfront walls being solid;
- the layout replaying deterministically, and the frame geometry;
- street objects on the walkway being hidden;
- the collider id range.

`exterior_workload` reports the same world fingerprint as `main`, with every feature, commercial, street and budget gate passing, and `vehicle_workload` matches `main`.
