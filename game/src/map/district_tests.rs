use super::districts::*;
use crate::{
    map::{Obstacles, world},
    sectors::{CORE_MAX, SECTORS, sector_of},
    survival::TRADE_SPOTS,
    vehicles::{VehicleKind, VehicleState, drive_step},
};
use bevy::prelude::*;
use std::collections::{HashMap, VecDeque};

#[test]
fn adding_outer_collisions_preserves_every_existing_storefront() {
    let mut core = super::WorldData::load();
    let plans = |w: &super::WorldData| {
        w.blds
            .iter()
            .map(|b| super::commercial::plan(b, w))
            .collect::<Vec<_>>()
    };
    let original = plans(&core);
    core.districts = Some(atlas());
    for (id, (before, after)) in original.into_iter().zip(plans(&core)).enumerate() {
        assert_eq!(before, after, "storefront of original building {id} moved");
    }
}

#[test]
fn each_outer_post_and_supply_site_is_on_accessible_ground_in_its_own_sector() {
    let city = atlas();
    let obstacles = Obstacles::new(world().clone());
    for (i, sector) in SECTORS.iter().enumerate().skip(6) {
        let posts: Vec<_> = city.posts.iter().filter(|p| sector_of(p.at) == i).collect();
        assert_eq!(posts.len(), GUARDS, "{}", sector.zh);
        for p in posts {
            assert!(!obstacles.blocked(p.at, 0.45));
        }
        let at = city.caches.iter().find(|(s, _)| *s == i).unwrap().1;
        assert_eq!(sector_of(at), i);
        assert!(!obstacles.blocked(at, 0.45));
    }
    // The same exterior wall seen on the map stops walking, sight and vehicles.
    let (_, ring) = city
        .tiles
        .values()
        .flat_map(|t| &t.buildings)
        .find(|(_, r)| r[0].distance(r[1]) > 4.)
        .unwrap();
    let mid = (ring[0] + ring[1]) * 0.5;
    let d = (ring[1] - ring[0]).normalize().perp();
    assert!(obstacles.blocked(mid, 0.45));
    assert!(!obstacles.los(mid - d, mid + d));
    assert!(obstacles.footprint_blocked(
        [mid - d, mid + d, mid + d + d.perp(), mid - d + d.perp()],
        None
    ));
}

#[test]
fn walk_and_cycle_from_the_core_to_dongyuan_market_and_back() {
    let obstacles = Obstacles::new(world().clone());
    let market = Vec2::from_array(TRADE_SPOTS[1].pos);
    // Find a continuous bicycle-width approach on the live map. Each edge
    // is short enough to sample at its midpoint, including the former boundary.
    let position = |(x, z): (i32, i32)| market + Vec2::new(x as f32, z as f32) * 2.;
    let mut prev: HashMap<(i32, i32), (i32, i32)> = HashMap::from([((0, 0), (0, 0))]);
    let mut queue = VecDeque::from([(0, 0)]);
    let start = loop {
        let k = queue
            .pop_front()
            .expect("a street must join the market to the old core");
        let from = position(k);
        if from.y < CORE_MAX.y - 18. && world().road_dist(from) < 0. {
            break k;
        }
        for (dx, dz) in [(0, -1), (-1, 0), (1, 0), (0, 1)] {
            let n = (k.0 + dx, k.1 + dz);
            if n.0.abs() > 84 || n.1.abs() > 84 || prev.contains_key(&n) {
                continue;
            }
            let to = position(n);
            if !obstacles.blocked(to, 2.1) && !obstacles.blocked(from.midpoint(to), 2.1) {
                prev.insert(n, k);
                queue.push_back(n);
            }
        }
    };
    let mut k = start;
    let mut route = vec![position(k)];
    while k != (0, 0) {
        k = prev[&k];
        route.push(position(k));
    }
    let mut person = route[0];
    for &to in route.iter().skip(1).chain(route.iter().rev().skip(1)) {
        person = obstacles.move_circle(person, to, 0.4);
        assert!(person.distance(to) < 0.1);
        if to == market {
            assert_eq!(crate::survival::trade_at(person.to_array()), Some(1));
        }
    }
    let mut bike = VehicleState::new(7, VehicleKind::Ubike, route[0], 0., &mut || 0.5);
    let simplified: Vec<Vec2> = route
        .iter()
        .enumerate()
        .filter(|&(i, _)| {
            i == 0 || i + 1 == route.len() || route[i] - route[i - 1] != route[i + 1] - route[i]
        })
        .map(|(_, &p)| p)
        .collect();
    for targets in [simplified.clone(), simplified.into_iter().rev().collect()] {
        // Point the stationary bike along its first street before pedalling.
        let dir = targets[1] - targets[0];
        bike.heading = dir.x.atan2(dir.y);
        bike.speed = 0.;
        for &to in targets.iter().skip(1) {
            for _ in 0..1800 {
                let delta = to - bike.position();
                if delta.length() < 0.9 {
                    break;
                }
                let intent = delta.normalize() * 0.45;
                drive_step(&mut bike, intent, 1. / 30., 1., |h| {
                    obstacles.footprint_blocked(h, None)
                });
            }
            assert!(
                bike.position().distance(to) < 0.9,
                "bike blocked at {:?} going to {:?}",
                bike.position(),
                to
            );
        }
        if targets.last() == Some(&market) {
            assert_eq!(crate::survival::trade_at(bike.pos), Some(1));
        }
    }
}

#[test]
fn every_street_has_something_for_the_loading_screen_to_wait_for() {
    // Continue and a departure keep the loading screen up until the streets
    // near the survivor are on screen. With nothing wanted there it stays up
    // for ever, and past the hand-built map there are no chunks: the outer
    // tiles are what it waits for.
    let (chunks, tiles) = (
        super::Streamer::default(),
        super::district_view::Resident::default(),
    );
    let wanted = |p: Vec2| {
        (
            super::near_counts(&chunks, p).1,
            super::district_view::near_counts(&tiles, p, super::NEAR_R).1,
        )
    };
    for (name, at) in [
        ("南機場", Vec2::new(144.6, 1335.75)),
        ("青年公園", Vec2::new(300.0, 1990.0)),
        ("馬場町", Vec2::new(420.0, 2350.0)),
    ] {
        let (near_chunks, near_tiles) = wanted(at);
        assert_eq!(near_chunks, 0, "{name} is past the hand-built map");
        assert!(near_tiles > 0, "{name}: nothing to wait for");
    }
    // anywhere a save can be made
    let mut p = MIN;
    while p.y <= MAX.y {
        while p.x <= MAX.x {
            let (near_chunks, near_tiles) = wanted(p);
            assert!(near_chunks + near_tiles > 0, "nothing to wait for at {p}");
            p.x += 50.0;
        }
        p = Vec2::new(MIN.x, p.y + 50.0);
    }
}
