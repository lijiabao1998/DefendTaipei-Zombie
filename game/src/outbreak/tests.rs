use super::*;

#[test]
fn one_untreated_bite_turns_a_survivor_within_a_day() {
    let mut s = OutbreakState::default();
    s.infect(25.0);
    assert_eq!(s.bites, 1);
    assert_eq!(s.stage(), Stage::Latent);
    let mut now = 8.0 * 60.0;
    let mut hours = 0;
    while !s.turned && hours < 48 {
        now += 60.0;
        s.advance(60.0, now);
        hours += 1;
    }
    assert!(s.turned);
    assert!((15..=24).contains(&hours), "turned after {hours} h");
    assert_eq!(s.infection, 100.0);
}

#[test]
fn stages_follow_the_infection_and_hurt_more_as_it_grows() {
    assert_eq!(Stage::of(0.0), Stage::Clean);
    assert_eq!(Stage::of(10.0), Stage::Latent);
    assert_eq!(Stage::of(40.0), Stage::Fever);
    assert_eq!(Stage::of(70.0), Stage::Severe);
    assert_eq!(Stage::of(95.0), Stage::Terminal);
    let hp = |stage| stage_effects(stage).0;
    assert_eq!(hp(Stage::Latent), 0.0);
    assert!(hp(Stage::Terminal) < hp(Stage::Severe));
    assert!(hp(Stage::Severe) < hp(Stage::Fever) + 1e-6);
    let mut clean = OutbreakState::default();
    assert_eq!(clean.advance(600.0, 600.0), (0.0, 0.0, 0.0));
    assert_eq!(clean.infection, 0.0);
}

#[test]
fn the_antiviral_pushes_back_and_holds_but_does_not_cure() {
    let mut s = OutbreakState::default();
    s.infect(70.0);
    assert!(s.treat("antiviral", 600.0));
    assert!((s.infection - 30.0).abs() < 1e-4);
    // Held for ten hours: no growth and no symptoms.
    assert_eq!(s.advance(300.0, 900.0), (0.0, 0.0, 0.0));
    assert!((s.infection - 30.0).abs() < 1e-4);
    // The hold ends at 1200; growth resumes for the remaining minutes only.
    s.advance(120.0, 1260.0);
    let one_hour = growth_per_hour(30.0);
    assert!(s.infection > 30.0 && s.infection < 30.0 + one_hour + 0.01);
    // Painkillers do nothing; a first-aid kit only cleans a fresh wound.
    assert!(!s.treat("pill", 1300.0));
    let before = s.infection;
    assert!(s.treat("medkit", 1300.0));
    assert!(s.infection < before);
    s.infection = 50.0;
    assert!(!s.treat("medkit", 1300.0), "too late for wound care");
    let mut clean = OutbreakState::default();
    assert!(!clean.treat("antiviral", 0.0));
}

#[test]
fn saved_state_round_trips_and_rejects_nonsense() {
    let mut s = OutbreakState::default();
    s.infect(33.0);
    s.hordes = 2;
    s.infected_down = 41;
    s.seen.push("bite".into());
    s.last_min = Some(12.0);
    let text = serde_json::to_string(&s).unwrap();
    assert!(!text.contains("last_min"), "the frame clock is not saved");
    let back: OutbreakState = serde_json::from_str(&text).unwrap();
    assert_eq!(back.infection, s.infection);
    assert_eq!(back.last_min, None);
    assert!(back.is_valid());
    let empty: OutbreakState = serde_json::from_str("{}").unwrap();
    assert_eq!(empty, OutbreakState::default());
    assert!(serde_json::from_str::<OutbreakState>(r#"{"unknown":1}"#).is_err());
    let bad = OutbreakState {
        infection: 140.0,
        ..default()
    };
    assert!(!bad.is_valid());
}

#[test]
fn the_crowd_grows_by_day_and_night_and_thins_in_reclaimed_zones() {
    let day1 = target_population(1, false, false, 0.0);
    let day7 = target_population(7, false, false, 0.0);
    assert!(day1 >= 20 && day7 > day1 * 3);
    assert!(target_population(4, true, false, 0.0) > target_population(4, false, false, 0.0));
    assert!(target_population(4, false, true, 0.0) < target_population(4, false, false, 0.0));
    assert!(target_population(99, true, false, 0.0) <= MAX_INFECTED);
}

#[test]
fn types_arrive_over_the_week() {
    let count = |day, night, kind| {
        (0..1000)
            .filter(|i| pick_kind(day, night, *i as f32 / 1000.0) == kind)
            .count()
    };
    assert_eq!(
        count(1, false, EnemyKind::Walker),
        1000,
        "day one: only walkers"
    );
    assert!(count(2, false, EnemyKind::Runner) > 0);
    assert_eq!(count(2, false, EnemyKind::Brute), 0);
    assert!(count(4, false, EnemyKind::Brute) > 0);
    assert!(count(4, true, EnemyKind::Runner) > count(4, false, EnemyKind::Runner));
    assert!(
        count(7, true, EnemyKind::Walker) > 500,
        "walkers stay the bulk"
    );
}

#[test]
fn antiviral_sources_are_stable_and_independent_of_the_web_rolls() {
    let pharmacies = (0..1000)
        .filter(|i| antiviral_in_container(&format!("c{i}"), "pharmacy"))
        .count();
    assert!((300..500).contains(&pharmacies), "{pharmacies}");
    assert!(!antiviral_in_container("c1", "armory"));
    assert_eq!(
        antiviral_in_container("c7", "pharmacy"),
        antiviral_in_container("c7", "pharmacy")
    );
    let bodies = (0..1000).filter(|i| antiviral_on_militia(*i)).count();
    assert!((150..300).contains(&bodies), "{bodies}");
}

#[test]
fn infected_ids_never_meet_the_militia_roster() {
    let roster_max = crate::map::districts::FIRST_ID + 1000;
    assert!(FIRST_INFECTED_ID > roster_max);
    let mut d = OutbreakDirector {
        next_id: u32::MAX,
        ..default()
    };
    assert_eq!(d.take_id(), u32::MAX);
    assert_eq!(
        d.take_id(),
        FIRST_INFECTED_ID,
        "wraps back into the infected range"
    );
}

#[test]
fn a_silent_strike_from_behind_drops_a_walker_with_any_melee_weapon() {
    // `player_fire` multiplies melee damage by 3.2 against an unalerted target.
    for id in ["bat", "knife", "pipe", "hammer"] {
        let weapon = crate::inventory::item(id).unwrap();
        assert!(weapon.damage * 3.2 >= ai::WALKER.hp, "{id}");
        assert!(
            weapon.damage < ai::WALKER.hp,
            "{id} should not one-shot an alert walker"
        );
    }
    // Two rifle rounds at the low end of the 0.8–1.2 spread.
    let rifle = crate::inventory::item("rifle").unwrap();
    assert!(rifle.damage * 0.8 * 2.0 >= ai::WALKER.hp);
}

#[test]
fn a_blocked_infected_turns_along_the_wall_instead_of_stopping() {
    let world = crate::map::world();
    let obstacles = crate::map::Obstacles::new(world.clone());
    // Find a building wall: walk east from open ground until blocked.
    let mut checked = 0;
    for b in world.blds.iter().take(400) {
        let centre = b.c;
        for start_offset in [Vec2::new(-14.0, 0.0), Vec2::new(0.0, -14.0)] {
            let from = centre + start_offset;
            if obstacles.blocked(from, 0.6) {
                continue;
            }
            let ahead = (centre - from).normalize();
            let to = from + ahead * 0.06;
            let mut probe = from;
            // advance until the wall is within a step
            for _ in 0..400 {
                let next = obstacles.move_circle(probe, probe + ahead * 0.06, INFECTED_RADIUS);
                if next.distance(probe) < 0.01 {
                    break;
                }
                probe = next;
            }
            let straight = obstacles.move_circle(probe, probe + ahead * 0.06, INFECTED_RADIUS);
            if straight.distance(probe) > 0.02 {
                continue;
            }
            let (mut side, mut dir) = (0usize, 0.0f32);
            let steered =
                steer_around(&obstacles, probe, probe + ahead * 0.06, &mut side, &mut dir);
            let _ = to;
            // Straight on made no progress; the turned step (itself a collision-
            // resolved move) covers most of the intended distance.
            assert!(
                steered.distance(probe) >= 0.06 * 0.6 - 1e-4,
                "stuck at {probe:?} heading {ahead:?}"
            );
            checked += 1;
        }
        if checked >= 5 {
            break;
        }
    }
    assert!(
        checked >= 5,
        "found {checked} wall cases that steering resolved"
    );
}
