// Source: Wave 6 Android emulator, run 46157521669, emulator-gameplay-smoke/after-continue.json.
const WAVE6_ANDROID: &[u8] = include_bytes!("../../tests/fixtures/wave6-android-save.json");

fn wave7_app(path: PathBuf, combat_enabled: bool) -> App {
    use crate::{combat, map, sectors, ui, worldplay};
    let mut app = save_app(path);
    let obstacles = map::Obstacles::new(map::world().clone());
    app.init_resource::<ui::PauseOpen>()
        .init_resource::<ui::UiModal>()
        .init_resource::<worldplay::WorldNotice>()
        .add_message::<combat::EnemyDied>()
        .add_message::<crate::audio::SfxEvent>()
        .insert_resource(obstacles.clone())
        .add_systems(Startup, worldplay::plan_world)
        .add_plugins(sectors::SectorPlugin)
        .configure_sets(Update, worldplay::WorldSet.after(combat::CombatSet))
        .add_systems(
            Update,
            (
                worldplay::remember_deaths,
                worldplay::stream_district_guards,
            )
                .chain()
                .in_set(worldplay::WorldSet),
        );
    if combat_enabled {
        app.init_resource::<Assets<Mesh>>()
            .init_resource::<Assets<StandardMaterial>>()
            .init_resource::<crate::input::PlayerInput>()
            .init_resource::<crate::input::TouchControl>()
            .init_resource::<ButtonInput<MouseButton>>()
            .init_resource::<ButtonInput<KeyCode>>()
            .add_plugins(combat::CombatPlugin);
        app.world_mut()
            .resource_mut::<combat::world::CombatWorldRes>()
            .set(obstacles);
    }
    app.update();
    app.world_mut().write_message(ContinueGame);
    for _ in 0..3 {
        app.update();
    }
    assert_eq!(
        app.world().resource::<State<GameFlow>>().get(),
        &GameFlow::Playing
    );
    app
}

#[test]
fn wave6_android_continue_then_cold_resume_14_of_15_and_finish_in_combat() {
    use crate::{
        combat::{Enemy, EnemyDied, EnemyKind},
        map::districts,
        sectors::{PatrolRoster, SECTORS, SectorStatus},
        story::ALL_CLEAR_ID,
        vehicles::{VehicleFleet, VehicleKind},
        worldmap::NoteKind,
    };
    let slot = TempSlot::new();
    fs::create_dir_all(&slot.0).unwrap();
    fs::write(slot.path(), WAVE6_ANDROID).unwrap();
    let legacy = decode(WAVE6_ANDROID).unwrap();
    let last = districts::atlas().posts.last().unwrap();
    assert!(
        last.at.distance(Vec2::new(-995.8, 2537.2)) < 0.05,
        "Android endgame scenario must use the actual final post"
    );
    let stand = last.at - Vec2::X * 1.3;
    let market = Vec2::from_array(crate::survival::TRADE_SPOTS[1].pos);
    {
        let mut app = wave7_app(slot.path(), false);
        let w = app.world_mut();
        assert_eq!(w.resource::<ScavengeState>().dead, legacy.world.dead);
        assert_eq!(w.resource::<MapProgress>().revealed, legacy.map.revealed);
        assert!(w.resource::<MapProgress>().explored(Vec2::new(
            legacy.player.position[0],
            legacy.player.position[2]
        )));
        assert_eq!(w.resource::<SectorStatus>().reclaimed, 0);
        let roster = w.resource::<PatrolRoster>().clone();
        let counts = crate::sectors::count_sectors(&roster, &[]);
        assert!(counts[..6].iter().all(|s| s.total > 0));
        assert!(counts[6..].iter().all(|s| s.total == 5));
        assert_eq!(roster.0.len(), 64 + 45);
        // Set up the prior battles through normal death accounting. The final
        // defender is never sent a synthetic death event or a liberation command.
        for (id, at) in roster.0 {
            if id != last.id && !legacy.world.dead.contains(&id) {
                w.write_message(EnemyDied {
                    id,
                    kind: EnemyKind::Garrison,
                    pos: Vec3::new(at.x, 0., at.y),
                });
            }
        }
        let mut bag = w.resource_mut::<Inventory>();
        bag.add("cig", 40);
        bag.add("t75p", 1);
        bag.add("a9", 40);
        bag.equipped = "t75p".into();
        w.resource_scope(|world, shelter: Mut<Shelter>| {
            let mut bag = world.resource_mut::<Inventory>();
            let before = bag.count("cig");
            shelter
                .barter(&mut bag, "seeds", true, market.to_array())
                .unwrap();
            assert!(bag.count("cig") < before);
        });
        let mut map = w.resource_mut::<MapProgress>();
        map.reveal(market, 38.);
        assert!(map.add_note(market, NoteKind::Supplies));
        let mut fleet = w.resource_mut::<VehicleFleet>();
        let bike = fleet
            .vehicles
            .iter_mut()
            .find(|v| v.kind == VehicleKind::Ubike)
            .unwrap();
        bike.pos = market.to_array();
        let mut tf = w
            .query_filtered::<&mut Transform, With<Player>>()
            .single_mut(w)
            .unwrap();
        tf.translation = Vec3::new(stand.x, 0., stand.y);
        for _ in 0..3 {
            app.update();
        }
        assert_eq!(app.world().resource::<SectorStatus>().reclaimed, 14);
        assert!(
            !app.world()
                .resource::<Campaign>()
                .fired
                .iter()
                .any(|id| id == ALL_CLEAR_ID)
        );
        app.world_mut().write_message(SaveGame);
        app.update();
        let saved = read_slot(&slot.path()).unwrap();
        assert_eq!(saved.campaign.reclaimed.len(), 14);
        assert!(!saved.world.dead.contains(&last.id));
        assert_eq!(saved.player.position, [stand.x, 0., stand.y]);
    }
    let mut app = wave7_app(slot.path(), true);
    let w = app.world_mut();
    assert_eq!(w.resource::<SectorStatus>().counts[14].alive, 1);
    assert!(
        !w.resource::<Campaign>()
            .reclaimed
            .iter()
            .any(|n| n == SECTORS[14].zh)
    );
    assert!(w.resource::<MapProgress>().explored(market));
    assert!(
        w.resource::<MapProgress>()
            .notes
            .iter()
            .any(|n| n.position == market.to_array())
    );
    assert!(
        w.resource::<VehicleFleet>()
            .vehicles
            .iter()
            .any(|v| v.kind == VehicleKind::Ubike && v.position() == market)
    );
    assert_eq!(w.resource::<Inventory>().count("seeds"), 1);
    assert!(
        w.query::<&Enemy>()
            .iter(w)
            .any(|e| e.0.id == last.id && e.0.hp > 0.0)
    );
    w.resource_mut::<crate::input::PlayerInput>().fire = true;
    for _ in 0..30 {
        app.update();
        if *app.world().resource::<State<GameFlow>>().get() == GameFlow::GameOver(Ending::Reclaimed)
        {
            break;
        }
    }
    for _ in 0..3 {
        app.update();
    }
    let w = app.world();
    assert_eq!(
        *w.resource::<State<GameFlow>>().get(),
        GameFlow::GameOver(Ending::Reclaimed)
    );
    assert_eq!(w.resource::<Campaign>().reclaimed.len(), 15);
    assert_eq!(
        w.resource::<Campaign>()
            .fired
            .iter()
            .filter(|id| id.as_str() == ALL_CLEAR_ID)
            .count(),
        1
    );
    assert_eq!(
        w.resource::<ScavengeState>()
            .dead
            .iter()
            .filter(|&&id| id == last.id)
            .count(),
        1
    );
    assert_eq!(
        w.resource::<ScavengeState>()
            .drops
            .iter()
            .filter(|(id, _)| id == &format!("body:{}", last.id))
            .count(),
        1
    );
}
