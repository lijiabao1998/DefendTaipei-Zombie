# 走進廟裡: the walk-in Longshan Temple

References: [Web `src/map/temple.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/temple.ts) and the landmark placement in [Web `src/map/district.ts`](https://github.com/lijiabao1998/defendtaipei/blob/b9b0a2736642b37dd45925a4719dfef08b8f36b4/src/map/district.ts) (v24.15). Native implementation: [`map/temple.rs`](../game/src/map/temple.rs).

## Player-facing behavior

- The solid block at 艋舺龍山寺 (−316, 413) is replaced by a walled complex. A granite temple square (廟埕) runs out to the street with stone lions at the door, three old banyans and an arch (牌樓) at the road.
- The front hall (三川殿) has three open red doors with gold nails and dark granite dragon pillars; side corridors (護龍) run round the courtyard; the free-standing main hall (正殿) sits under a double roof; the rear hall (後殿) closes the back. Bell and drum towers stand at the courtyard's front corners, a bronze incense burner in the middle under strings of red lanterns.
- Roofs are curved terracotta barrel tile with swallowtail ridges, porcelain ridge bands, green eave trim, and on the main roofs two dragons and a pagoda finial with its pearl. Walking inside the walls lifts the roofs and ceilings off, as in every other building.
- Four offering tables and two donation boxes can be searched; their offerings are fixed (mantou, canned fruit, pineapple cakes, rice, peanuts, water, cigarettes, a battery…) and keep their leftovers in the save.
- The halls keep the rain off, and drones and air strikes treat them as cover; the courtyard and the square are open sky.

## In the Zombie city

This build imports the temple from [DefendTaipei-Android #30](https://github.com/lijiabao1998/DefendTaipei-Android/pull/30) and then follows the Web more closely and fits it to the outbreak.

- **The cut, as on the Web.** On the Web, `setBuildingCut(landmarkCut(...))` discards every temple fragment above 1.5 m inside the walls' box (±16.6 × ±20 m). Furniture is not cut. Android only hid the roofs and kept the 5.4 m walls and pillars standing between you and the camera. Here [`cut_mesh`](../game/src/map/temple.rs) clips the tiles, trim, body and lanterns to y ≤ 1.5 m inside that box when the temple is built. The arch and its roof on the square stay whole.
  - The cut version is drawn while you are inside the walls, or while the temple stands between the iso camera and you (`hides_player`). That second case is the native stand-in for the Web's occlusion cylinder.
  - While cut, the whole meshes move to render layer 1. The sun renders that layer but no camera does. The Web cuts only the colour pass, so its roofs keep shading the halls; this does the same.
- **Infected navigation.** The temple's walls are overlay colliders (group 5), but the infected's flow field and straight-line test (`static_clear`, `los_static`) only read planned walls. Without the overlay, a hunter would see a straight line through the front hall's wall and press into it. Both queries now include group 5, skipped beyond `REACH` (42 m) from the temple. The director and horde spawns skip the walled area (`no_spawn`), as they skip every building. Hordes still follow you in through the doors.
- **A refuge in the first days.** The side corridors have sleeping mats, rolled blankets, bags and water jugs. A board of missing-person notes stands in the front hall, and candles on the altars glow with the lanterns. Only the board blocks movement.
- **The barter stall.** `TRADE_SPOTS[0]` (龍山寺廟埕・以物易物) is at the stall on the square, `ORIGIN + STALL`. The Web keeps that trading spot 55 m away at (−260, 392), with nothing to see. The stall is a table under a blue-and-white tarp, with goods, crates, a jerrycan and a work lamp. Its table blocks movement, and the way from the arch to the front door stays clear.
- **Captures.** The scenery shard has three new stages (`04d33`–`04d35`). They use the Web check's own spots and times: the square at 11:00, the courtyard at 11:00 and the square at 21:00, all at 1280 × 800. `DEFEND_TAIPEI_ZOMBIE_QA_TEMPLE_ONLY=1` runs only those.

## How it fits the audited world

The four planned core buildings whose centres lie on the temple or its square (ids 1–4, including the OSM footprint named 艋舺龍山寺) stay in `WorldData` exactly as planned. Their footprints, doors, walls, furniture, stairwells and signs are unchanged, so the world identity checked by `exterior_workload` and `lighting_workload`, every other building id, every container id and every Android fixture stay the same.

The temple is an overlay at runtime. `WorldData::replaced` lists the four ids after all planning has finished, so nothing planned (props, light catalogue, storefronts, exteriors) can depend on it. Runtime systems skip those buildings:

- **Map and survivor map:** no chunk meshes, near detail or paper-map footprint.
- **Collision:** `Obstacles` drops their walls (by owner) and their ownerless furniture colliders (by footprint). The temple brings its own walls and banyan trunks as dynamic colliders (group 5, ids from `0x4_0000_0000`).
- **Building lookups:** `live_bld_at` / `live_blds_in` serve indoor checks, cutaway, doors, stairs, rain, sky cover, audio, helicopter and tactical-field queries.
- **Interactions:** no doors, furnished rooms, containers, stairwells, rescue calls, sniper posts, liaison spots, reclaim banners or sign and arcade spotlights on those buildings.

## Persistence and compatibility

Saves need no migration. A closed or barricaded door saved for one of the four buildings still validates; the door runtime only accepts doors it knows, so restoring drops it and the next save no longer lists it. Searched or stocked containers of those buildings remain in the save data but are no longer offered.

## Boundaries

The temple is four merged meshes plus their cut versions, and three banyans drawn like the street trees. Parts of the old footprints outside the temple walls become open ground. Two neighbouring buildings whose footprints edge into the square (their centres are outside it) stay standing.

## Checks

Unit tests cover:

- the replaced set and the live lookups;
- that the planned buildings stay intact;
- that temple walls stop movement and sight;
- open ground where an old block stood outside the walls;
- a clear line through the main door, and reachable altars;
- fixed offerings with real item ids;
- roof and wall areas;
- the collider id range.

`exterior_workload` reports the same world fingerprint as `main`, with every feature, commercial, street and budget gate passing.
