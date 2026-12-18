# Wave 3 — the infected

Wave 2 turned Wanhua into a fictional outbreak with an unexplained cause. Wave 3
adds the outbreak itself: a living population of infected, infection of the
survivor, and the rules that make noise the most dangerous thing you can do.
The Defend Taipei flow is unchanged — the opening, the eight-day clock, power
loss on day 3, water loss on day 5, the shelter, scavenging, trading, the fifteen
districts held by the Cordon Militia, and the helicopter window on days 7–8.

The design and every number below are implementation choices for this game.

## Design goals

1. **Every trip outside is a decision.** Infected are always somewhere on the
   street. Day 1 is a scattering; by day 7 the streets are thick with them and
   every night is worse.
2. **Noise is the core rule.** Guns win fights but announce you. Melee, sneaking
   and a door shut before anyone saw you go in keep you alive. Sustained
   gunfire pulls a horde.
3. **A bite is a clock, not instant death.** Infection grows by the in-game hour.
   The only treatment pushes it back and buys time; nothing cures it.
4. **The old fight still matters.** The Cordon Militia still hold the fifteen
   districts. Reopening a district still requires breaking its cordon — and the
   infected don't care whose side anyone is on.

## The infected

The infected are ordinary `Enemy` entities with four new `EnemyKind`s. Every
existing damage path — the survivor's guns, melee and anti-armour weapons,
grenades, River Relief allies, air support, mounted guns — already hurts them.
They never join militia squads, never answer the militia radio, never count in
the district roster and never leave militia loot or saved body records.

| Kind | HP | Chase (day / night) | Notes |
| --- | --- | --- | --- |
| 遊蕩者 Walker | 80 | 1.7 / 2.3 m/s | The bulk of every crowd. Two rifle rounds, three bat swings, or one silent strike from behind with any melee weapon. |
| 狂奔者 Runner | 60 | 4.9 / 5.6 m/s | From day 2, more at night. Nearly as fast as a sprinting survivor (6 m/s) and leaps the last few metres. |
| 巨屍 Brute | 420 | 2.1 / 2.7 m/s | From day 3. Shrugs off hits (0.12 s stagger), knocks the survivor 1.8 m and slows vehicles that ram it. |
| 尖嘯者 Screamer | 50 | 2.8 / 3.3 m/s | From day 2. When it spots the survivor it screams; every infected within 75 m comes running. |

### Senses

- **Sight** is short and wide: 13–24 m depending on kind and time of day, a
  140° field ahead and anything within 3 m. Sneaking halves it, being indoors
  cuts it to 60 %, rain shortens it, a torch at night makes you stand out.
- **Hearing** carries through walls. A sprinting survivor is heard at 13 m, a
  walking one at 5 m, a sneaking one not at all. Every existing noise (gunshots,
  grenades, doors, barricades, vehicles, militia gunfire) reaches the infected
  at 1.2–1.8× the militia's radius. A rifle shot (55 m) pulls walkers from 74 m.
- **Memory**: after losing sight they keep coming for 9 s, search the last place
  they saw you, then settle there. Crowds drift towards wherever the noise was.

### Attacks

Claws and bites have a readable wind-up (0.32–0.85 s) and only land if the
survivor is still in reach. A landed attack deals damage, briefly holds the
survivor (slows to 25 %), pushes them back, may open a bleeding wound (22 %),
and may pass the infection (15–25 % by kind). Inside a car the body and doors
take it (35 % damage, no infection); on two wheels the survivor is exposed.

Upper floors remain a refuge: the infected, like the militia, cannot follow the
survivor upstairs. Since 2026-12-18 those that saw or heard where the survivor
went beat on that door, and wait for a while at the foot of the stairs; see
[every other door](SHELTER-WAVE4.md#every-other-door).

### The infected and the militia

An infected that is not hunting the survivor attacks any militia soldier within
12 m. Militia gunfire is noise like any other, so a firefight at a checkpoint
draws a crowd onto it. Soldiers killed by the infected fall like any other —
their bodies can be searched, and a district whose last guard falls this way
reopens.

## The population director

The director keeps a target population around the survivor, spawning out of
sight between 42 and 100 m (never within 80 m in line of sight, never within
38 m of the shelter) and quietly removing infected that fall more than 135 m
behind.

| Day | 1 | 2 | 3 | 4 | 5 | 6 | 7 | 8 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Target (day) | 26 | 40 | 54 | 68 | 80 | 92 | 106 | 116 |

Night multiplies the target by 1.35; a reclaimed district by 0.55; rain thins it
by up to 15 %. The hard cap is 160, plus 36 for a horde. Infected beyond 70 m
think every third frame.

**Hordes.** Each survivor gunshot adds one point of heat, which fades at 0.11
per second. At 14 heat (and at most every 150 s, and not in the first 90 s after a
start or Continue) a horde of 12 + 2 × day infected appears 46–70 m away, out of
sight and mostly from one side, and runs at full chase speed for the place the
shots came from, searching there for up to 60 s. Infected have no path
planning but turn along walls that block them; on the real map about 85 % of a
day-one horde reaches a survivor standing in the street within 60 s (unit test).

## Infection

`OutbreakState` is saved with the campaign (`outbreak` in the save file; older
outbreak saves load with no infection).

| Stage | Infection | Per game hour |
| --- | --- | --- |
| 潛伏 Latent | 1–34 | no symptoms |
| 發燒 Fever | 35–64 | thirst −4, fatigue +1.5 |
| 惡化 Worsening | 65–89 | HP −2, thirst −5, fatigue +5 |
| 末期 Terminal | 90–99 | HP −6, thirst −6, fatigue +8 |
| 屍變 Turned | 100 | the run ends: 「你屍變了」 |

Infection grows by `2.4 + 0.03 × infection` per in-game hour, so one bite (≈25)
turns an untreated survivor in roughly 19 game hours. It runs on the campaign
clock, so sleeping and fast-forwarding while infected is a gamble.

**Treatment.** The broad-spectrum antiviral (廣效抗病毒劑, the one native item
added to the Web catalogue) removes 40 points and holds the infection — growth
and symptoms — for ten game hours. A first-aid kit cleans a fresh wound (−8,
latent stage only). Nothing removes the infection for good.

Where to find the antiviral:

- unopened pharmacies (40 %), medical shelves (25 %), police stores (12 %) and
  homes (3 %) — an independent roll, so the verified Web loot streams are unchanged;
- about one militia body in five;
- every River Relief airdrop;
- the two barter markets, at 14 cigarettes before scarcity.

The HUD condition line shows `感染 37%·發燒` once bitten. One-time notices mark
the first sighting, the first scream, the first bite, each new stage and the
first horde.

## Residents and sound

The handful of residents still on the streets near the start run from infected
they can see. One that is caught goes down and gets back up as a walker in the
same clothes.

Three procedural clips (CC0, `tools/generate_audio.py`, rendered on their own by
`tools/generate_outbreak_audio.py` so every older clip stays byte-identical)
give the crowd a voice: two groans, used for the nearest audible infected every
1–3 s and whenever one starts chasing, and the screamer's shriek, heard up to 90 m.

## Endings

Dying while infected at 100 % shows 「你屍變了 / You turned」. The ordinary
death ending also counts the infected the survivor put down; ending statistics
that name the militia now count militia kills only.

## Saves

The world identity (`wanhua-outbreak-v1`, revision 1) and schema 2 are
unchanged. The new `outbreak` section is optional on load and validated
(infection 0–100, finite treatment clock, bounded notice list). The infected
themselves are not saved: the director rebuilds the crowd around the survivor
on Continue, out of sight.

## Verification

- `cargo test -p defend_taipei_zombie --lib outbreak` covers the AI (sight,
  hearing through walls, sneaking, gunshot range, crowds settling where the
  noise was, screams, lost-target search, runner/brute behaviour), infection
  growth and stages, antiviral and first-aid rules, save round-trip and
  validation, the population curve, the kind mix by day and the antiviral
  sources.
- `DEFEND_TAIPEI_ZOMBIE_OUTBREAK_QA=1 … --qa` runs a production campaign with
  the director on and captures six real renders: a close-up group by day, the
  HUD after a real bite (and checks the bite reached the save file), the
  director's own population on the street, a horde drawn by gunfire heat, a
  night group, and the turned ending reached through the production infection
  clock ([Wave 4](SHELTER-WAVE4.md#verification) adds the doors). Soldiers
  holding a position cut down a horde that comes past them, so the run stands
  on the street farthest from anyone with a gun, and draws another horde after
  45 s if the first does not arrive.
  CI checks the report (all four kinds seen, a saved bite, a director
  population at 80 %+ of target, a horde hunting the survivor, the turned
  heading). See `game/src/outbreak_qa.rs` for its fixtures.
- The inherited capture suites (`--qa`, world QA) run with the director off so
  their scenes stay comparable with earlier waves.

Software-rendered captures do not measure phone frame rate. The crowd is sized
on the assumption, from the Android build, that current phones have ample
headroom; the cap and the far-thinking interval are the knobs if a device
struggles.

## Not in this wave

Infected inside buildings' upper floors, door-breaking sieges on the shelter
(added in [Wave 4](SHELTER-WAVE4.md)), animal infection and a cure.
