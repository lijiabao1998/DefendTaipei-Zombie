# 萬華第一夜 / Wanhua: the first night

Use a new disposable run on the test branch, not an existing player's save. The
four landmarks marked on paper are public knowledge; unexplored blocks remain
under fog. None is a mandatory checkpoint, and the campaign and endings are
unchanged.

## Play-through

1. Start from the title, run the opening, and check the map on both a small
   portrait and landscape viewport. Compare the four pins to actual entrances.
   Walk from West Gate's Red House supply point through Bopiliao and Longshan
   Temple to the covered Huaxi market, using actual movement and interaction.
   Check that cutaways do not hide the player, entrance, or search prompt.
2. Look at the shelter panel before returning. It should show the next assault
   (22:30 on day one), the bag's plank count and the actual door integrity.
   Check whether the player can work out when to stop searching and head home.
3. Use two disposable runs, one with a repaired or reinforced door, the other
   leaving the door vulnerable. Observe the real 22:30, 01:30 and 04:00 waves
   across midnight. If a companion is infected, compare treatment when a dose
   is available and isolation when saving a dose. Do not force a bite.
4. At dawn use Save and Return, close the app and Continue. Check the door,
   bag and stockpile, companion infection/isolation and already handled waves.
   A completed first-night wave must not run again on resume.

Play at normal or player-selected time speed; do not teleport, alter needs, or
move the clock in debug tools. Existing synthetic siege fixtures and the new
cold-Continue regression test complement this play-through, not replace it.

Record four evidence frames: daylight navigation, the illuminated night market,
the shelter panel during an assault, and the resumed state. Record Git SHA,
viewport, platform, route and result. Desktop and Android emulator evidence
does not establish phone touch comfort, heat, or frame pacing.


## Shelter exposure regression

Home services have a reach radius; being within it is not proof of being inside
the shelter. A new run also starts with the shelter exit open. The shelter panel
now distinguishes outside from inside with an open entrance. At night near home
the in-game speed control will return to 1× if the survivor is exposed. Enter and
close the actual door before using accelerated time. A closed door is cover, not
immunity.

The 04:18 run established that the player was badly injured with zero door
damage and no bite or breach. It did not identify the attacker. For a rerun use
the opt-in desktop log `DEFEND_TAIPEI_ZOMBIE_DAMAGE_QA=1`: each hit records its
type, the current location and shelter-cover classification. No balance changes
or immunity were added.
