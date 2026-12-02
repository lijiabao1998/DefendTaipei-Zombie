//! Navigation for the infected: a flow field over a local grid around a
//! target, so a hunting infected follows streets and goes through open
//! doorways instead of pressing into a wall. Closed doors are collision
//! segments, so the field routes around them, which is what makes a closed
//! shelter door the thing they have to break.
//!
//! The field is a Dijkstra distance map (orthogonal 10, diagonal 14, no
//! corner cutting). A cell is free when a 0.3 m circle at its centre clears
//! every wall and door; neighbouring cells connect only when no wall, cover or
//! door crosses the segment between their centres. Vehicles and other moving
//! hulls are left to collision and steering at movement time, which keeps a
//! rebuild cheap enough to run about once a second during a chase.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bevy::math::Vec2;

use crate::map::Obstacles;

const UNREACHED: u32 = u32::MAX;
/// (dx, dy, cost); the first four are orthogonal.
const STEPS: [(i32, i32, u32); 8] = [
    (1, 0, 10),
    (-1, 0, 10),
    (0, 1, 10),
    (0, -1, 10),
    (1, 1, 14),
    (1, -1, 14),
    (-1, 1, 14),
    (-1, -1, 14),
];

pub struct FlowField {
    pub target: Vec2,
    origin: Vec2,
    cell: f32,
    w: i32,
    h: i32,
    free: Vec<bool>,
    dist: Vec<u32>,
}

impl FlowField {
    /// Builds the field within `half` metres of `target`.
    pub fn build(obstacles: &Obstacles, target: Vec2, half: f32, cell: f32) -> Self {
        let w = ((half * 2.0) / cell).ceil().max(1.0) as i32;
        let h = w;
        let origin = target - Vec2::splat(w as f32 * cell * 0.5);
        let n = (w * h) as usize;
        let mut field = Self {
            target,
            origin,
            cell,
            w,
            h,
            free: vec![false; n],
            dist: vec![UNREACHED; n],
        };
        for y in 0..h {
            for x in 0..w {
                let c = field.centre(x, y);
                field.free[(y * w + x) as usize] = obstacles.static_clear(c, 0.3);
            }
        }
        // Edges: only between free cells with nothing crossing their centres.
        // Computed once per unordered pair (right, down and the two lower diagonals).
        let mut links = vec![0u8; n];
        for y in 0..h {
            for x in 0..w {
                let i = (y * w + x) as usize;
                if !field.free[i] {
                    continue;
                }
                for (k, &(dx, dy, _)) in STEPS.iter().enumerate() {
                    if !(dx > 0 || (dx == 0 && dy > 0) || (dx < 0 && dy > 0)) {
                        continue;
                    }
                    let (nx, ny) = (x + dx, y + dy);
                    let Some(j) = field.index(nx, ny) else {
                        continue;
                    };
                    if !field.free[j] {
                        continue;
                    }
                    if dx != 0 && dy != 0 {
                        // No corner cutting past a blocked orthogonal neighbour.
                        let a = field.index(x + dx, y).is_some_and(|a| field.free[a]);
                        let b = field.index(x, y + dy).is_some_and(|b| field.free[b]);
                        if !(a && b) {
                            continue;
                        }
                    }
                    if obstacles.los_static(field.centre(x, y), field.centre(nx, ny)) {
                        links[i] |= 1 << k;
                        let back = STEPS
                            .iter()
                            .position(|&(bx, by, _)| bx == -dx && by == -dy)
                            .expect("opposite step");
                        links[j] |= 1 << back;
                    }
                }
            }
        }
        let Some(start) = field.index_of(target) else {
            return field;
        };
        field.free[start] = true;
        field.dist[start] = 0;
        // The target cell may hug a wall (a doorstep); link it to any free
        // neighbour it can see so the field still reaches it.
        let (sx, sy) = field.coords(start);
        for (k, &(dx, dy, _)) in STEPS.iter().enumerate() {
            if let Some(j) = field.index(sx + dx, sy + dy)
                && field.free[j]
                && obstacles.los_static(target, field.centre(sx + dx, sy + dy))
            {
                links[start] |= 1 << k;
                let back = STEPS
                    .iter()
                    .position(|&(bx, by, _)| bx == -dx && by == -dy)
                    .expect("opposite step");
                links[j] |= 1 << back;
            }
        }
        let mut heap = BinaryHeap::new();
        heap.push(Reverse((0u32, start)));
        while let Some(Reverse((d, i))) = heap.pop() {
            if d > field.dist[i] {
                continue;
            }
            let (x, y) = field.coords(i);
            for (k, &(dx, dy, cost)) in STEPS.iter().enumerate() {
                if links[i] & (1 << k) == 0 {
                    continue;
                }
                let Some(j) = field.index(x + dx, y + dy) else {
                    continue;
                };
                let nd = d + cost;
                if nd < field.dist[j] {
                    field.dist[j] = nd;
                    heap.push(Reverse((nd, j)));
                }
            }
        }
        field
    }

    fn centre(&self, x: i32, y: i32) -> Vec2 {
        self.origin + Vec2::new((x as f32 + 0.5) * self.cell, (y as f32 + 0.5) * self.cell)
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }

    fn coords(&self, i: usize) -> (i32, i32) {
        (i as i32 % self.w, i as i32 / self.w)
    }

    fn index_of(&self, p: Vec2) -> Option<usize> {
        let q = (p - self.origin) / self.cell;
        self.index(q.x.floor() as i32, q.y.floor() as i32)
    }

    /// Whether `p` lies in this field and can reach the target.
    pub fn reaches(&self, p: Vec2) -> bool {
        self.index_of(p).is_some_and(|i| self.dist[i] != UNREACHED)
    }

    /// Path distance (m) from `p` to the target, if reachable.
    pub fn distance(&self, p: Vec2) -> Option<f32> {
        let i = self.index_of(p)?;
        (self.dist[i] != UNREACHED).then(|| self.dist[i] as f32 / 10.0 * self.cell)
    }

    /// The direction to walk from `p`: towards the neighbouring cell nearest
    /// the target that `p` can actually step to.
    pub fn direction(&self, p: Vec2, obstacles: &Obstacles) -> Option<Vec2> {
        let i = self.index_of(p)?;
        if self.dist[i] == 0 {
            return (self.target - p).try_normalize();
        }
        let (x, y) = self.coords(i);
        let mut best: Option<(u32, Vec2)> = None;
        for &(dx, dy, _) in &STEPS {
            let Some(j) = self.index(x + dx, y + dy) else {
                continue;
            };
            let d = self.dist[j];
            if d == UNREACHED || (self.dist[i] != UNREACHED && d >= self.dist[i]) {
                continue;
            }
            let c = self.centre(x + dx, y + dy);
            if best.is_some_and(|(b, _)| d >= b) || !obstacles.los_static(p, c) {
                continue;
            }
            best = Some((d, c));
        }
        best.and_then(|(_, c)| (c - p).try_normalize())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_field_leads_around_buildings_to_a_street_target() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        // A street point beside the shelter, and a start on the far side of a block.
        let (_, door) = super::super::siege::home_door().unwrap();
        let target = super::super::siege::door_outside(door);
        let started = std::time::Instant::now();
        let field = FlowField::build(&obstacles, target, 45.0, 1.5);
        let built = started.elapsed();
        assert!(field.reaches(target));
        // Walk the field from every reachable cell 25–40 m away that has no
        // straight line to the target: each walk must arrive.
        let mut walks = 0;
        for y in 0..field.h {
            for x in 0..field.w {
                let i = (y * field.w + x) as usize;
                let start = field.centre(x, y);
                let d = start.distance(target);
                if field.dist[i] == UNREACHED
                    || !(25.0..40.0).contains(&d)
                    || obstacles.los_static(start, target)
                {
                    continue;
                }
                let mut p = start;
                let mut arrived = false;
                for _ in 0..600 {
                    if p.distance(target) < 1.5 {
                        arrived = true;
                        break;
                    }
                    let Some(dir) = field.direction(p, &obstacles) else {
                        break;
                    };
                    p = obstacles.move_circle(p, p + dir * 0.5, 0.3);
                }
                assert!(arrived, "stuck walking from {start:?}, reached {p:?}");
                walks += 1;
                if walks >= 12 {
                    break;
                }
            }
            if walks >= 12 {
                break;
            }
        }
        assert!(walks >= 6, "only {walks} hidden starts");
        // Static-only queries build a 60 × 60 field in ~16 ms even in the
        // unoptimized test build; the bound leaves a wide margin for slow runners.
        assert!(built.as_secs_f32() < 0.5, "built in {built:?}");
    }

    #[test]
    fn a_closed_door_cuts_the_path_into_its_building() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (id, door) = super::super::siege::home_door().unwrap();
        let inside = door.p - door.n * 1.6;
        obstacles.doors().set_open(id, true);
        let open = FlowField::build(&obstacles, inside, 30.0, 1.0);
        let outside = super::super::siege::door_outside(door) + door.n * 3.0;
        assert!(open.reaches(outside), "open doorway connects the street");
        obstacles.doors().set_open(id, false);
        let shut = FlowField::build(&obstacles, inside, 30.0, 1.0);
        assert!(!shut.reaches(outside), "closed door seals the shelter");
    }
}
