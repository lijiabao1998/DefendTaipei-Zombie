# Wave 4 — holding the shelter

Wave 3 put the infected on the streets. Wave 4 brings them to the door. The
Defend Taipei flow is unchanged; what changes is that the shelter, until now a
safe room, has to be defended every night, and the people inside it can be
lost to the infection.

The design and every number below are implementation choices for this game.
The rules for the door, keeping watch, isolation and every other door in the
city date from 2026-12-18. Before that a broken shelter door was the safest
one (every wave after the break was skipped until it was mended), any other
shut door was perfect safety, isolation cost nothing, and from the fifth night
on no door could be made to hold.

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
  sleeping survivor and stop fast time, and a second warning comes when a
  third of the door is left. If the survivor opens the door, the crowd comes
  in.
- **Wave while away** (or one missed by more than 90 game minutes, e.g. asleep
  far from home or loading late): resolved at once. The door takes 7 per
  infected, softened as below; a log line says whether it held.
- **Dawn** (06:00) lifts the siege: the crowd forgets the door and wanders.

### The door

| | Integrity | Share of each blow that reaches it |
| --- | --- | --- |
| The door itself | 90 | |
| **Board up the windows** (upgrade: 3 planks) | +60 | |
| **Steel plates** (upgrade: 4 scrap, 2 planks) | +80 | ×0.65 |
| **Barricade** (hammer + 1 plank) | +50 | ×0.6 |

Each plank in the shelter panel's **repair** row restores 30, from the pack or
else from the stores at home. Planks can be left at home in the same panel.

A door battered to zero breaks open, its barricade with it. Everyone besieging
it is let in, heading for the room behind the door. A broken door cannot be
closed until at least one plank has gone into it, and until then **every wave
that comes while the survivor is away walks straight in**: each exposed
companion takes their chance of a bite and 1–4 of the food and drink at home
are trampled. The same goes for a door left standing open with nobody at home
to shut it.

### Keeping watch

One companion can be asked to **keep watch** (shelter panel). In each wave,
live or not, they nail up to two planks from the stores at home over the
damage (Adi, who builds, three), which costs them 2 mood. If the infected get
in all the same they are the first to be reached (90 % while away), and
everyone else's chance is halved. Nobody isolated, in despair (mood under 15),
or 60 or more infected, ill or hurt can do it.

### How long it holds

The night on which the door first gives way, with the survivor away every
night and the door whole again every evening (9: it never does in the eight
days). Each cell is with power / without. The unit test
`work_on_the_door_holds_the_week_and_neglect_does_not` prints this table.

| Outbreak numbers | ×0.6 | ×1.0 | ×1.4 | ×1.8 |
| --- | --- | --- | --- | --- |
| Shut | 2 / 3 | 2 / 2 | 1 / 2 | 1 / 1 |
| Barricade | 6 / 7 | 4 / 4 | 3 / 3 | 2 / 3 |
| Windows + barricade | 7 / 9 | 5 / 6 | 3 / 4 | 3 / 3 |
| Windows + barricade, watch | 9 / 9 | 9 / 9 | 6 / 8 | 5 / 6 |
| Windows + steel + barricade | 9 / 9 | 9 / 9 | 7 / 9 | 6 / 7 |
| Windows + steel + barricade, watch | 9 / 9 | 9 / 9 | 9 / 9 | 9 / 9 |

So shutting the door and leaving holds for a night, the barricade half the
week, and the last nights need either steel or somebody awake; at the highest
numbers, both.

## Every other door

A shut door anywhere in the city hides the survivor and buys time; it no longer
ends a hunt. An infected that last saw or heard the survivor in a building, or
within 2.5 m of its door, goes to the street door and beats on it with the
same strength as at the shelter. One that knows of nobody in there (it was only
drawn by a shot down the street, or is following someone else) leaves it alone,
so a door nobody saw the survivor go through is as good as ever.

| | Integrity | Holds, for as long as they keep looking |
| --- | --- | --- |
| Shop (glass) | 45 | one walker |
| Flat (steel gate) | 70 | two |
| Either, boarded (hammer + plank) | +50, blows ×0.6 | four |

- They keep at it as long as they would search anywhere: about 21 s after the
  last sign of the survivor (9 s of chase, 12 s of search). Crouching is
  silent; walking inside is heard through the door at 5 m, running at 13 m and
  nailing boards up at 18 m, each times the hearing of their kind (1.2–1.8). A
  horde remembers for 60 s and gets in whatever is in the way.
- The first blow after a lull wakes a sleeper, stops fast time and says how the
  door stands; another line comes when a third is left. The leaf or the boards
  shudder with every blow.
- **When it gives way** it falls flat inside and stays there: the door of that
  building never shuts again. Boards hold the bare doorway (50 again) until
  they are broken too. The last 64 battered doors are saved with the run.
- **Upstairs** the survivor is still out of reach: they cannot climb. Those that
  know someone went up go to the foot of the stairs, through the door if it is
  shut, and wait there for 45 s and for at least 20 s after the last steps they
  hear overhead. Then they walk back out of the door. The survivor is told that
  they are waiting below, and when it has gone quiet.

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
  stockpile: −40 and held for ten game hours. Cured outright, they come out of
  isolation.
- **Isolate / Release** — an isolated companion cannot be bitten again and, if
  they turn, takes no one with them. Being shut away costs them 12 mood at
  once and 1.5 an hour, and everyone else 3 for doing it. Letting them out
  gives none of it back. Below 30 mood an infection grows a quarter faster, so
  a companion left shut away for days turns sooner.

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
them) and one around the siege doorstep. While the survivor is behind a shut
door the first is centred on the spot outside it, and while they are upstairs
on the foot of the stairs. It is a Dijkstra flow field within
40–55 m. A cell is free when nothing pushes an infected's body (its 0.34 m
collision radius) at its centre, so open doorways are passages and **closed
doors seal a building** — which is exactly why the siege has to break the
door. The field uses walls, cover and doors only; vehicles and other moving
hulls are left to collision and steering at movement time. Wall-turning
steering from Wave 3 remains the fallback outside the field.

Since 2026-12-10 the cells are the Web's 0.25 m (`NAV_CELL` in
`src/systems/nav.ts`); they were 1.5 m, then briefly 0.45 m. A 1.6 m city door
leaves 0.92 m of clear band for a body, and a 1.5 m grid finds it only when a
cell centre happens to fall in that band; 剝皮寮's 1.4 m back door and the night
market's side lanes were the same. At 0.25 m a gap always holds a row of free
centres once it is 1.03 m wide (at any angle; 0.93 m square to the grid), and
two neighbouring free centres can never have a wall between them (a wall
across the step would pass within 0.18 m of one of them), so cells link
without a line test. A walker looks eight cells (2 m) down the field and aims
at the farthest one in a straight line, so a horde rounds a corner instead of
turning 45° a cell. The Web runs A* for one soldier at a time; a flow field
serves the whole horde with one search.

The finer grid has 36 times the old cells (320 × 320 round the survivor,
440 × 440 round the doorstep). Two things keep it cheap:

- The free test reads only the walls within a body of the point. It used to
  gather and sort the walls of a 24 m square for every question, which was
  most of the cost.
- Free cells are asked a 27 × 27 block at a time. One wider question answers
  a block that is all open ground; only blocks with a wall in them are split
  down to single cells, which mark exactly what asking each cell would.

A new field is built behind the one in use a share a frame (12 blocks, 160
rows of links, 20,000 cells of the search) and replaces it when done, so no
frame stalls. In the unit-test build on this laptop (the game crate at
opt-level 1):

| | 1.5 m field, at once | 0.45 m field (PR #24), worst frame | 0.25 m field, all | 0.25 m field, worst frame |
|---|---|---|---|---|
| survivor, 40 m | 22 ms | 6 ms | 22 ms over 19 frames | 3 ms |
| doorstep, 55 m | 40 ms | 7 ms | 41 ms over 37 frames | 3 ms |

The 0.25 m figures are medians of three runs.

A walker's question costs about 3 µs.

- **Doorways.** Walking a body in through a sample of 359 city doorways it can
  walk straight through, from four grid alignments each, the 1.5 m field
  missed 91 of 1,436 walks. The 0.45 m and 0.25 m fields miss none.
- **Anywhere.** From 1,500 random standing spots round six places (the home
  street, the temple, both walk-in landmarks, the night market and an outer
  district), a body following the field reached the survivor 1,246 times on
  0.45 m cells and 1,251 times on 0.25 m. The five more all stand round
  西門紅樓. On both grids every miss started somewhere the field cannot reach
  at all, mostly the closed rooms behind the night market's shopfronts.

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
minutes), `breaches`, `companions` (id, infection, antiviral hold, isolation),
`watch` (who keeps watch) and `doors` (building and damage of every other
battered door, at most 64). All are optional on load and validated. The world
identity and save schema are unchanged.

## Verification

- Unit tests: the wave schedule and staleness, wave sizes, door caps and
  repair, held doors and breaches, a broken or open door letting every wave in,
  the watch, the table above, isolation and what it costs, companion treatment
  from pack or stockpile and turning, the home door matching the new-run
  shelter, a besieging infected holding the doorstep, hunters battering the
  door shut in their face and nobody else doing so, waiting at the stairs and
  leaving by the doorway, one walker giving up on a shop door and three coming
  through it on the real map, a crowd following the survivor into three houses,
  waiting below and walking out again, every usable door in the city (2,567)
  having room to be got at, battered doors surviving a save, a broken leaf and
  a struck one, the navigation field walking hidden
  starts around buildings to the doorstep, a closed door sealing the shelter,
  a body walking in through every sampled open city doorway, block-marked cells
  matching cells asked one by one (street, temple, both walk-in landmarks, the
  night market, an outer district), a field built a share a frame matching one
  built at once, the free test finding the walls collision finds, and
  difficulty persistence.
- Outbreak GPU evidence adds five real captures: infected that saw the
  survivor go into a house beating on its door, and the same door down with
  them inside; infected battering the barricaded shelter door after the
  production schedule's 22:30 wave; the breach with a companion bitten; and
  the shelter panel showing the broken door and the companion's treat/isolate
  actions.

## Not in this wave

Infected following the survivor upstairs (upper floors are their own space and
remain a refuge), infected shut inside a building beating their way out, blows
on a door drawing others, shooting through doors or windows, and companions as
visible characters in the shelter.
