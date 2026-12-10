# Wave 4 — holding the shelter

Wave 3 put the infected on the streets. Wave 4 brings them to the door. The
Defend Taipei flow is unchanged; what changes is that the shelter, until now a
safe room, has to be defended every night, and the people inside it can be
lost to the infection.

The design and every number below are implementation choices for this game.

## Night sieges

Every night brings three waves for the shelter: **22:30, 01:30 and 04:00**.

| Day | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Infected per wave | 3 | 6 | 9 | 12 | 15 | 18 | 21 | 24 |

Lights draw them: while the district still has power a wave is 25 % larger.
The outbreak difficulty's *numbers* setting multiplies it too.

- **Live wave** (the survivor is within 75 m of the shelter door): real infected
  appear 28–48 m away, out of sight of the doorstep, and walk to it using the
  navigation field. At the door they batter it — walkers 1.6 integrity per
  second, runners 1.0, screamers 0.6, brutes 7. The first blows wake a
  sleeping survivor and stop fast time. If the survivor opens the door, the
  crowd comes in.
- **Wave while away** (or one missed by more than 90 game minutes, e.g. asleep
  far from home or loading late): resolved at once. The door takes 7 per
  infected (×0.6 if barricaded); a log line says whether it held.
- **Dawn** (06:00) lifts the siege: the crowd forgets the door and wanders.

### The door

The shelter door's integrity cap is the door itself (60), plus 60 for the
existing **board up the windows** upgrade, plus 50 while the doorway is
**barricaded** (hammer + plank). Each plank in the shelter panel's **repair**
row restores 30.

A door battered to zero breaks open, its barricade with it. Everyone besieging
it is let in, heading for the room behind the door. A broken door cannot be
closed until at least one plank has gone into it.

## Companions and the infection

Infected inside the shelter building bite the companions there: every 2.5 s,
a chance of 12 % per infected inside (up to 60 %) that one exposed companion is
bitten (20–35 infection). A breach while the survivor is away bites each
exposed companion with a chance of 30 % + 2 % per infected in the wave (up to
80 %).

A bitten companion's infection grows exactly like the survivor's (same curve,
same difficulty speed) on the campaign clock. The shelter panel lists the door
and then each infected companion right after the daily deposit and prayer rows,
ahead of the upgrades:

- **Treat** — one broad-spectrum antiviral from the pack, or else the shared
  stockpile: −40 and held for ten game hours.
- **Isolate / Release** — an isolated companion cannot be bitten again and, if
  they turn, takes no one with them.

At 100 % a companion turns. Isolated: they die alone, the others' morale drops.
Not isolated: one other exposed companion may be bitten, and if the survivor is
home a walker stands up inside the shelter.

Companion infection is stored beside the shelter record (in the outbreak save
section), so the shelter's verified day simulation and its reference fixture are
untouched. The shelter's own day simulation still decides food, water, illness
and morale.

## Navigation

Infected now follow a navigation field when there is no straight line to their
goal: one around the survivor (rebuilt when they move and someone is hunting
them) and one around the siege doorstep. It is a Dijkstra flow field within
40–55 m. A cell is free when nothing pushes an infected's body (its 0.34 m
collision radius) at its centre, so open doorways are passages and **closed
doors seal a building** — which is exactly why the siege has to break the
door. The field uses walls, cover and doors only; vehicles and other moving
hulls are left to collision and steering at movement time. Wall-turning
steering from Wave 3 remains the fallback outside the field.

Since 2026-12-10 the cells are 0.45 m (they were 1.5 m). A 1.6 m city door
leaves 0.92 m of clear band for a body, and a 1.5 m grid finds it only when a
cell centre happens to fall in that band; 剝皮寮's 1.4 m back door and the night
market's side lanes were the same. At 0.45 m a doorway always holds a row of
free centres once it is 1.32 m wide (at any angle; 1.13 m square to the grid),
and two neighbouring free centres can never have a wall between them (a wall
across the step would pass within 0.32 m of one of them), so cells link
without a line test. A walker looks up to four cells down the field and aims
at the farthest one in a straight line, so a horde rounds a corner instead of
turning 45° a cell. The Web's grid is finer still (0.25 m,
`src/systems/nav.ts`), but it runs A* for one soldier at a time; a flow field
serves the whole horde with one search.

The finer grid has eleven times the cells (178 × 178 round the survivor, 245 ×
245 round the doorstep). Free cells are asked a 9 × 9 block at a time: one
wider question answers a block that is all open ground, and only blocks with a
wall in them are split down to single cells, which mark exactly what asking
each cell would. A new field is then built 24 blocks a frame behind the one in
use and replaces it when done, so no frame stalls. In the unit-test build on
this laptop (the game crate at opt-level 1):

| | old 1.5 m field, at once | 0.45 m field, all | 0.45 m field, worst frame |
|---|---|---|---|
| survivor, 40 m | 22 ms | 44 ms over 18 frames | 6 ms |
| doorstep, 55 m | 40 ms | 70 ms over 34 frames | 7 ms |

A walker's question costs about 2 µs. Walking a body in through a sample of
359 city doorways it can walk straight through, from four grid alignments
each, the old field missed 91 of 1,436 walks; the new one misses none.

## Difficulty

Settings → Game → **感染者難度 / Outbreak** offers:

- **Numbers**: few 0.6, standard 1.0, many 1.4, swarming 1.8 — the street
  population and siege waves.
- **Infection speed**: slow 0.6, standard 1.0, fast 1.5 — the survivor's and
  companions' infection growth.

They apply immediately and save with the device preferences (older preference
files load the standard values).

## Saves

The outbreak save section gains `door_damage`, `siege_waves` (handled wave
minutes), `breaches` and `companions` (id, infection, antiviral hold,
isolation). All are optional on load and validated. The world identity and save
schema are unchanged.

## Verification

- Unit tests: the wave schedule and staleness, wave sizes, door caps and
  repair, held doors and breaches, isolation, companion treatment from pack or
  stockpile and turning, the home door matching the new-run shelter, a
  besieging infected holding the doorstep, the navigation field walking hidden
  starts around buildings to the doorstep, a closed door sealing the shelter,
  a body walking in through every sampled open city doorway, block-marked cells
  matching cells asked one by one (street, temple, both walk-in landmarks, the
  night market, an outer district), a field built a few blocks a frame matching
  one built at once, and difficulty persistence.
- Outbreak GPU evidence adds three real captures: infected battering the
  barricaded door after the production schedule's 22:30 wave; the breach with a
  companion bitten; and the shelter panel showing the broken door and the
  companion's treat/isolate actions.

## Not in this wave

Infected following the survivor upstairs (upper floors are their own space and
remain a refuge), shooting through doors or windows, and companions as visible
characters in the shelter.
