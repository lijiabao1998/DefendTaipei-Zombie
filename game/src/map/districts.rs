//! Offline, 200 m Web district tiles outside the historic hand-built core.
//! The same baked footprints drive rendering, collision and the paper map.
use super::data::{Seg, pip, road_w};
use crate::sectors::{SECTORS, sector_of};
use bevy::prelude::*;
use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

pub const MIN: Vec2 = Vec2::new(-1800.0, -600.0);
pub const MAX: Vec2 = Vec2::new(600.0, 2800.0);
pub const TILE: f32 = 200.0;
pub const GUARDS: usize = 5;
pub const FIRST_ID: u32 = 100_000;
pub type Key = (i32, i32);
const CELL: f32 = super::data::CELL;

#[derive(Default)]
pub struct Tile {
    pub buildings: Vec<(u8, Vec<Vec2>)>,
    pub roads: Vec<Road>,
    pub parks: Vec<Vec<Vec2>>,
}
pub struct Road {
    pub a: Vec2,
    pub b: Vec2,
    pub width: f32,
    pub name: String,
}

pub struct StreetSupply {
    pub id: String,
    pub at: Vec2,
    pub kind: &'static str,
    pub zh: &'static str,
    pub en: &'static str,
}
pub struct Post {
    pub id: u32,
    pub at: Vec2,
}
pub struct Atlas {
    pub tiles: BTreeMap<Key, Tile>,
    pub posts: Vec<Post>,
    pub caches: Vec<(usize, Vec2)>,
    pub street_supplies: Vec<StreetSupply>,
    walls: Vec<Seg>,
    edges: HashMap<Key, Vec<u32>>,
    footprints: HashMap<Key, Vec<(Key, usize)>>,
}
pub fn atlas() -> &'static Atlas {
    static DATA: OnceLock<Atlas> = OnceLock::new();
    DATA.get_or_init(Atlas::load)
}
pub fn key(p: Vec2, size: f32) -> Key {
    ((p.x / size).floor() as i32, (p.y / size).floor() as i32)
}
fn cells(lo: Vec2, hi: Vec2) -> impl Iterator<Item = Key> {
    let (a, b) = (key(lo, CELL), key(hi, CELL));
    (a.0..=b.0).flat_map(move |x| (a.1..=b.1).map(move |z| (x, z)))
}
type RawTile = (
    i32,
    i32,
    Vec<(u8, Vec<[f32; 2]>)>,
    Vec<([f32; 2], [f32; 2], String, String)>,
    Vec<Vec<[f32; 2]>>,
);
fn ring(raw: Vec<[f32; 2]>) -> Vec<Vec2> {
    raw.into_iter().map(Vec2::from_array).collect()
}

impl Atlas {
    fn load() -> Self {
        let raw: Vec<RawTile> =
            serde_json::from_slice(include_bytes!("../../../assets/data/wanhua-districts.json"))
                .expect("baked Wanhua district tiles");
        let mut city = Self {
            tiles: BTreeMap::new(),
            posts: vec![],
            caches: vec![],
            street_supplies: vec![],
            walls: vec![],
            edges: HashMap::new(),
            footprints: HashMap::new(),
        };
        for (x, z, buildings, roads, parks) in raw {
            let mut t = Tile::default();
            for (i, (floors, p)) in buildings.into_iter().enumerate() {
                let p = ring(p);
                let mut lo = p[0];
                let mut hi = p[0];
                for (&a, &b) in p.iter().zip(p.iter().cycle().skip(1)) {
                    lo = lo.min(a);
                    hi = hi.max(a);
                    let id = city.walls.len() as u32;
                    city.walls.push(Seg {
                        a,
                        b,
                        h: None,
                        bld: None,
                    });
                    for k in cells(a.min(b), a.max(b)) {
                        city.edges.entry(k).or_default().push(id);
                    }
                }
                for k in cells(lo, hi) {
                    city.footprints.entry(k).or_default().push(((x, z), i));
                }
                t.buildings.push((floors, p));
            }
            for (a, b, kind, name) in roads {
                if let Some(width) = road_w(&kind) {
                    t.roads.push(Road {
                        a: Vec2::from_array(a),
                        b: Vec2::from_array(b),
                        width,
                        name,
                    });
                }
            }
            t.parks = parks.into_iter().map(ring).collect();
            city.tiles.insert((x, z), t);
        }
        for (&(x, z), tile) in &city.tiles {
            let mut placed = Vec::new();
            for r in &tile.roads {
                if r.width < 4.0 || r.a.distance(r.b) < 10.0 {
                    continue;
                }
                let at = r.a.midpoint(r.b) + (r.b - r.a).normalize().perp() * (r.width * 0.5 + 0.7);
                if super::districts::key(at, TILE) != (x, z)
                    || crate::sectors::in_core(at)
                    || !city.clear(at, 1.)
                    || placed.iter().any(|p: &Vec2| p.distance(at) < 40.)
                    || at.distance(Vec2::from_array(crate::survival::TRADE_SPOTS[1].pos)) < 8.
                {
                    continue;
                }
                let slot = placed.len();
                let (kind, zh, en) = match (x + z + slot as i32).rem_euclid(4) {
                    0 => ("pharmacy", "藥局貨箱", "Pharmacy crate"),
                    1 => ("home", "街坊置物箱", "Neighbour's supply box"),
                    _ => ("store", "商店貨箱", "Shop crate"),
                };
                city.street_supplies.push(StreetSupply {
                    id: format!("district:{x}:{z}:{slot}"),
                    at,
                    kind,
                    zh,
                    en,
                });
                placed.push(at);
                if placed.len() == 3 {
                    break;
                }
            }
        }
        for (i, sector) in SECTORS.iter().enumerate().skip(6) {
            let mut tiles: Vec<_> = city
                .tiles
                .iter()
                .filter(|(_, t)| t.buildings.len() >= 4 && t.roads.len() >= 3)
                .collect();
            tiles.sort_by(|(a, _), (b, _)| {
                let dist = |k: &Key| {
                    (Vec2::new(k.0 as f32 + 0.5, k.1 as f32 + 0.5) * TILE)
                        .distance_squared(sector.at)
                };
                dist(a).total_cmp(&dist(b))
            });
            let mut points = Vec::new();
            'tiles: for (_, t) in tiles {
                let mut roads: Vec<_> = t.roads.iter().filter(|r| r.width >= 4.0).collect();
                roads.sort_by(|a, b| {
                    ((a.a + a.b) * 0.5)
                        .distance_squared(sector.at)
                        .total_cmp(&((b.a + b.b) * 0.5).distance_squared(sector.at))
                });
                for road in roads {
                    for f in [0.5, 0.2, 0.8] {
                        let at = road.a.lerp(road.b, f);
                        if sector_of(at) == i
                            && city.clear(at, 1.5)
                            && points.iter().all(|p: &Vec2| p.distance(at) > 8.0)
                        {
                            points.push(at);
                            if points.len() == GUARDS + 1 {
                                break 'tiles;
                            }
                        }
                    }
                }
            }
            assert_eq!(
                points.len(),
                GUARDS + 1,
                "district {i} requires a reachable cache and five posts"
            );
            city.caches.push((i, points[GUARDS]));
            city.posts
                .extend(points[..GUARDS].iter().enumerate().map(|(slot, &at)| Post {
                    id: FIRST_ID + (i as u32 - 6) * GUARDS as u32 + slot as u32,
                    at,
                }));
        }
        city
    }
    pub fn inside_building(&self, p: Vec2) -> bool {
        self.footprints.get(&key(p, CELL)).is_some_and(|v| {
            v.iter()
                .any(|(k, i)| pip(p, &self.tiles[k].buildings[*i].1))
        })
    }
    fn clear(&self, p: Vec2, r: f32) -> bool {
        !self.inside_building(p)
            && self
                .near(p, r)
                .all(|s| super::data::seg_dist(p, s.a, s.b) >= r)
    }
    pub fn near(&self, p: Vec2, r: f32) -> impl Iterator<Item = &Seg> {
        cells(p - r, p + r)
            .filter_map(|k| self.edges.get(&k))
            .flatten()
            .map(|i| &self.walls[*i as usize])
    }
    pub fn walls_at(&self, k: Key) -> impl Iterator<Item = (u32, &Seg)> {
        self.edges
            .get(&k)
            .into_iter()
            .flatten()
            .map(|&i| (i, &self.walls[i as usize]))
    }
    pub fn visible_tiles(&self, lo: Vec2, hi: Vec2) -> impl Iterator<Item = &Tile> {
        let (a, b) = (key(lo, TILE), key(hi, TILE));
        (a.0 - 1..=b.0 + 1)
            .flat_map(move |x| (a.1 - 1..=b.1 + 1).filter_map(move |z| self.tiles.get(&(x, z))))
    }
}
