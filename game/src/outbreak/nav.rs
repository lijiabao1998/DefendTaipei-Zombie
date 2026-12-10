//! Navigation for the infected: a flow field over a local grid around a
//! target, so a hunting infected follows streets and goes through open
//! doorways instead of pressing into a wall. Closed doors are collision
//! segments, so the field routes around them, which is what makes a closed
//! shelter door the thing they have to break.
//!
//! The field is a Dijkstra distance map (orthogonal 10, diagonal 14, no
//! corner cutting) on [`CELL`] cells. A cell is free when an infected's body
//! ([`BODY`], its collision radius) fits at its centre, clear of every wall and
//! door. The cells are the Web's (0.25 m, `src/systems/nav.ts`), small enough
//! that two neighbouring free centres can never have a wall between them: a
//! wall crossing the step between them would pass within half a diagonal
//! (0.18 m) of one of them, inside the body. So cells link without a line
//! test, and a gap always holds a row of free centres once it is wider than
//! the body plus a cell's diagonal (1.03 m at any angle, 0.93 m square to the
//! grid). The game's doors are 1.6 m and the landmarks' narrowest 1.4 m. The
//! Web searches for one soldier at a time; this field serves a whole horde.
//!
//! Vehicles and other moving hulls are left to collision and steering at
//! movement time. The game builds a new field a share of the work a frame
//! ([`FieldBuild`]: marking, linking, then the search) behind the one in use,
//! so a rebuild about once a second during a chase never stalls a frame.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use bevy::math::Vec2;

use crate::map::Obstacles;

/// Cell size (m), the Web's `NAV_CELL`.
pub const CELL: f32 = 0.25;
/// Body radius a free cell must hold (m): the infected's collision radius.
pub const BODY: f32 = 0.34;
/// How many cells (2 m) down the field a walker looks for a straight line to
/// aim at.
const LOOKAHEAD: usize = 8;
/// Cells a side of the blocks first asked whole when marking free cells (a
/// power of three: blocks split in nine down to single cells). The widest
/// test, a body plus the block's half-diagonal (4.9 m), must stay under the
/// collision grid's 8 m cell, the widest the free test is proven for.
const BLOCK: i32 = 27;
const _: () = assert!(
    BODY + (BLOCK - 1) as f32 * 0.5 * CELL * std::f32::consts::SQRT_2 < crate::map::data::CELL
);

// Links between free centres need no line test only while a step, diagonal
// included, is shorter than the body is wide.
const _: () = assert!(CELL * std::f32::consts::SQRT_2 < 2.0 * BODY);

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

fn opposite(k: usize) -> usize {
    let (dx, dy, _) = STEPS[k];
    STEPS
        .iter()
        .position(|&(bx, by, _)| bx == -dx && by == -dy)
        .expect("opposite step")
}

pub struct FlowField {
    pub target: Vec2,
    origin: Vec2,
    w: i32,
    h: i32,
    free: Vec<bool>,
    /// One bit per step in [`STEPS`]: the walkable links out of each cell.
    links: Vec<u8>,
    dist: Vec<u32>,
}

/// How much of a field is built in one step: blocks of cells marked, rows of
/// cells linked, and cells taken off the search's queue. Counted in work, not
/// milliseconds, so a run plays out the same on every machine.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Budget {
    pub blocks: u32,
    pub rows: u32,
    pub settled: u32,
}

impl Budget {
    /// Everything in one step.
    pub const ALL: Self = Self {
        blocks: u32::MAX,
        rows: u32::MAX,
        settled: u32::MAX,
    };
}

/// Where a field being built has got to.
enum Phase {
    /// Marking free cells; the next block (row-major).
    Mark(u32),
    /// Linking neighbouring free cells; the next row.
    Link(i32),
    /// The search out from the target.
    Flood(BinaryHeap<Reverse<(u32, usize)>>),
}

/// A field being built a step at a time, behind the one in use, so a rebuild
/// never stalls a frame. Each step does one phase's share of the work; an
/// unlimited budget runs them all in one step.
pub struct FieldBuild {
    field: FlowField,
    /// Blocks a side.
    blocks: u32,
    phase: Phase,
}

impl FieldBuild {
    /// Starts a field within `half` metres of `target`.
    pub fn new(target: Vec2, half: f32) -> Self {
        let w = ((half * 2.0) / CELL).ceil().max(1.0) as i32;
        let h = w;
        let origin = target - Vec2::splat(w as f32 * CELL * 0.5);
        let n = (w * h) as usize;
        Self {
            field: FlowField {
                target,
                origin,
                w,
                h,
                free: vec![false; n],
                links: vec![0; n],
                dist: vec![UNREACHED; n],
            },
            blocks: (w as u32).div_ceil(BLOCK as u32),
            phase: Phase::Mark(0),
        }
    }

    pub fn target(&self) -> Vec2 {
        self.field.target
    }

    /// Does the next share of the work, and hands back the field once the
    /// search is done.
    pub fn step(&mut self, obstacles: &Obstacles, budget: Budget) -> Option<FlowField> {
        let all = budget == Budget::ALL;
        loop {
            match &mut self.phase {
                Phase::Mark(next) => {
                    let total = self.blocks * self.blocks;
                    let end = next.saturating_add(budget.blocks).min(total);
                    for b in *next..end {
                        let x = (b % self.blocks) as i32 * BLOCK;
                        let y = (b / self.blocks) as i32 * BLOCK;
                        self.field.mark_free(obstacles, x, y, BLOCK);
                    }
                    *next = end;
                    if end == total {
                        self.phase = Phase::Link(0);
                    }
                }
                Phase::Link(row) => {
                    let end = row
                        .saturating_add(budget.rows.min(i32::MAX as u32) as i32)
                        .min(self.field.h);
                    for y in *row..end {
                        self.field.link_row(y);
                    }
                    *row = end;
                    if end == self.field.h {
                        self.phase = Phase::Flood(self.field.seed(obstacles));
                    }
                }
                Phase::Flood(heap) => {
                    if self.field.settle(heap, budget.settled) {
                        return Some(std::mem::replace(&mut self.field, FlowField::empty()));
                    }
                }
            }
            if !all {
                return None;
            }
        }
    }
}

impl FlowField {
    /// Builds the field within `half` metres of `target`, all at once.
    pub fn build(obstacles: &Obstacles, target: Vec2, half: f32) -> Self {
        FieldBuild::new(target, half)
            .step(obstacles, Budget::ALL)
            .expect("an unlimited step finishes the field")
    }

    fn empty() -> Self {
        Self {
            target: Vec2::ZERO,
            origin: Vec2::ZERO,
            w: 0,
            h: 0,
            free: Vec::new(),
            links: Vec::new(),
            dist: Vec::new(),
        }
    }

    /// Links the free cells of row `y` to their free neighbours, once per
    /// unordered pair: +x, +y and the two diagonals with +x.
    fn link_row(&mut self, y: i32) {
        for x in 0..self.w {
            let i = (y * self.w + x) as usize;
            if !self.free[i] {
                continue;
            }
            for (k, &(dx, dy, _)) in STEPS.iter().enumerate() {
                if !(dx > 0 || (dx == 0 && dy > 0)) {
                    continue;
                }
                let Some(j) = self.index(x + dx, y + dy) else {
                    continue;
                };
                if !self.free[j] {
                    continue;
                }
                if dx != 0 && dy != 0 {
                    // No corner cutting past a blocked orthogonal neighbour.
                    let a = self.index(x + dx, y).is_some_and(|a| self.free[a]);
                    let b = self.index(x, y + dy).is_some_and(|b| self.free[b]);
                    if !(a && b) {
                        continue;
                    }
                }
                self.links[i] |= 1 << k;
                self.links[j] |= 1 << opposite(k);
            }
        }
    }

    /// Starts the search (Dijkstra) at the target's cell.
    fn seed(&mut self, obstacles: &Obstacles) -> BinaryHeap<Reverse<(u32, usize)>> {
        let mut heap = BinaryHeap::new();
        let target = self.target;
        let Some(start) = self.index_of(target) else {
            return heap;
        };
        // The target may hug a wall (a doorstep, a survivor against a wall),
        // closer than a body: link its cell to any free neighbour the target
        // itself can see, and to nothing else.
        if !self.free[start] {
            let (sx, sy) = self.coords(start);
            for (k, &(dx, dy, _)) in STEPS.iter().enumerate() {
                if let Some(j) = self.index(sx + dx, sy + dy)
                    && self.free[j]
                    && obstacles.los_static(target, self.centre(sx + dx, sy + dy))
                {
                    self.links[start] |= 1 << k;
                    self.links[j] |= 1 << opposite(k);
                }
            }
        }
        self.dist[start] = 0;
        heap.push(Reverse((0u32, start)));
        heap
    }

    /// Takes up to `budget` cells off the search's queue; true once it is empty.
    fn settle(&mut self, heap: &mut BinaryHeap<Reverse<(u32, usize)>>, budget: u32) -> bool {
        for _ in 0..budget {
            let Some(Reverse((d, i))) = heap.pop() else {
                return true;
            };
            if d > self.dist[i] {
                continue;
            }
            let (x, y) = self.coords(i);
            for (k, &(dx, dy, cost)) in STEPS.iter().enumerate() {
                if self.links[i] & (1 << k) == 0 {
                    continue;
                }
                let Some(j) = self.index(x + dx, y + dy) else {
                    continue;
                };
                let nd = d + cost;
                if nd < self.dist[j] {
                    self.dist[j] = nd;
                    heap.push(Reverse((nd, j)));
                }
            }
        }
        heap.is_empty()
    }

    /// Marks which cells of the `size` × `size` block at (x0, y0) are free.
    /// Most of the field is open street, so a whole block is asked at once: if
    /// nothing comes within a body of any of its cell centres (one test round
    /// the block's middle, wider by the farthest centre's distance), every
    /// cell is free; otherwise the block is split in nine.
    fn mark_free(&mut self, obstacles: &Obstacles, x0: i32, y0: i32, size: i32) {
        let x1 = (x0 + size).min(self.w);
        let y1 = (y0 + size).min(self.h);
        if size == 1 {
            let i = (y0 * self.w + x0) as usize;
            self.free[i] = obstacles.static_clear(self.centre(x0, y0), BODY);
            return;
        }
        let a = self.centre(x0, y0);
        let b = self.centre(x1 - 1, y1 - 1);
        let mid = (a + b) * 0.5;
        if obstacles.static_clear(mid, BODY + a.distance(mid)) {
            for y in y0..y1 {
                for x in x0..x1 {
                    self.free[(y * self.w + x) as usize] = true;
                }
            }
            return;
        }
        let part = size / 3;
        for y in (y0..y1).step_by(part as usize) {
            for x in (x0..x1).step_by(part as usize) {
                self.mark_free(obstacles, x, y, part);
            }
        }
    }

    fn centre(&self, x: i32, y: i32) -> Vec2 {
        self.origin + Vec2::new((x as f32 + 0.5) * CELL, (y as f32 + 0.5) * CELL)
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        (x >= 0 && y >= 0 && x < self.w && y < self.h).then(|| (y * self.w + x) as usize)
    }

    fn coords(&self, i: usize) -> (i32, i32) {
        (i as i32 % self.w, i as i32 / self.w)
    }

    fn index_of(&self, p: Vec2) -> Option<usize> {
        let q = (p - self.origin) / CELL;
        self.index(q.x.floor() as i32, q.y.floor() as i32)
    }

    /// The point a walker aims at for cell `i`: its centre, or the target itself
    /// for the target's cell.
    fn aim(&self, i: usize) -> Vec2 {
        if self.dist[i] == 0 {
            return self.target;
        }
        let (x, y) = self.coords(i);
        self.centre(x, y)
    }

    /// The linked neighbour of `i` nearest the target, if any is nearer than `i`.
    fn downhill(&self, i: usize) -> Option<usize> {
        let (x, y) = self.coords(i);
        let mut best: Option<usize> = None;
        for (k, &(dx, dy, _)) in STEPS.iter().enumerate() {
            if self.links[i] & (1 << k) == 0 {
                continue;
            }
            let Some(j) = self.index(x + dx, y + dy) else {
                continue;
            };
            if self.dist[j] < self.dist[i] && best.is_none_or(|b| self.dist[j] < self.dist[b]) {
                best = Some(j);
            }
        }
        best
    }

    /// Whether `p` lies in this field and can reach the target.
    pub fn reaches(&self, p: Vec2) -> bool {
        self.index_of(p).is_some_and(|i| self.dist[i] != UNREACHED)
    }

    /// Path distance (m) from `p` to the target, if reachable.
    pub fn distance(&self, p: Vec2) -> Option<f32> {
        let i = self.index_of(p)?;
        (self.dist[i] != UNREACHED).then(|| self.dist[i] as f32 / 10.0 * CELL)
    }

    /// The direction to walk from `p`. Down the field a few cells, aiming at the
    /// farthest one in a straight line (so a walker cuts a corner the way a
    /// person would rather than turning 45° each cell); failing that, at the
    /// neighbouring cell nearest the target that `p` can step to, which is what
    /// takes a body off-centre in a doorway, or pressed to a wall, back onto
    /// the field.
    pub fn direction(&self, p: Vec2, obstacles: &Obstacles) -> Option<Vec2> {
        let i = self.index_of(p)?;
        if self.dist[i] == 0 {
            return (self.target - p).try_normalize();
        }
        if self.dist[i] != UNREACHED {
            let mut chain = [i; LOOKAHEAD];
            let mut n = 0;
            let mut c = i;
            while n < LOOKAHEAD
                && let Some(next) = self.downhill(c)
            {
                chain[n] = next;
                n += 1;
                c = next;
            }
            let mut tried = [usize::MAX; 3];
            for (t, k) in [n.wrapping_sub(1), n / 2, 0].into_iter().enumerate() {
                if k >= n || tried.contains(&k) {
                    continue;
                }
                tried[t] = k;
                let at = self.aim(chain[k]);
                if obstacles.los_static(p, at) {
                    return (at - p).try_normalize();
                }
            }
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
            let c = self.aim(j);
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

    /// Walks the field from `from` with the infected's own body; true when it
    /// gets within `near` of the target.
    fn walk(
        field: &FlowField,
        obstacles: &Obstacles,
        from: Vec2,
        near: f32,
        steps: usize,
    ) -> (bool, Vec2) {
        let mut p = from;
        for _ in 0..steps {
            if p.distance(field.target) < near {
                return (true, p);
            }
            let Some(dir) = field.direction(p, obstacles) else {
                break;
            };
            p = obstacles.move_circle(p, p + dir * 0.3, BODY);
        }
        (p.distance(field.target) < near, p)
    }

    #[test]
    fn the_field_leads_around_buildings_to_a_street_target() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        // A street point beside the shelter, and a start on the far side of a block.
        let (_, door) = super::super::siege::home_door().unwrap();
        let target = super::super::siege::door_outside(door);
        let started = std::time::Instant::now();
        let field = FlowField::build(&obstacles, target, 40.0);
        let built = started.elapsed();
        assert!(field.reaches(target));
        // Walk the field from reachable cells 25–40 m away that have no
        // straight line to the target: each walk must arrive.
        let mut walks = 0;
        'grid: for y in (0..field.h).step_by(3) {
            for x in (0..field.w).step_by(3) {
                let i = (y * field.w + x) as usize;
                let start = field.centre(x, y);
                let d = start.distance(target);
                if field.dist[i] == UNREACHED
                    || !(25.0..40.0).contains(&d)
                    || obstacles.los_static(start, target)
                {
                    continue;
                }
                let (arrived, p) = walk(&field, &obstacles, start, 1.5, 1200);
                assert!(arrived, "stuck walking from {start:?}, reached {p:?}");
                walks += 1;
                if walks >= 12 {
                    break 'grid;
                }
            }
        }
        assert!(walks >= 6, "only {walks} hidden starts");
        // A 178 × 178 field takes a few milliseconds in an optimized build;
        // the bound leaves a wide margin for the unoptimized test build and
        // slow runners.
        assert!(built.as_secs_f32() < 1.0, "built in {built:?}");
    }

    #[test]
    fn a_closed_door_cuts_the_path_into_its_building() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (id, door) = super::super::siege::home_door().unwrap();
        let inside = door.p - door.n * 1.6;
        obstacles.doors().set_open(id, true);
        let open = FlowField::build(&obstacles, inside, 30.0);
        let outside = super::super::siege::door_outside(door) + door.n * 3.0;
        assert!(open.reaches(outside), "open doorway connects the street");
        let (arrived, p) = walk(&open, &obstacles, outside, 0.8, 400);
        assert!(arrived, "walked in through the open door: reached {p:?}");
        obstacles.doors().set_open(id, false);
        let shut = FlowField::build(&obstacles, inside, 30.0);
        assert!(!shut.reaches(outside), "closed door seals the shelter");
    }

    /// The game builds its fields a share a frame, phase by phase; the result
    /// is the field built at once.
    #[test]
    fn a_field_built_in_steps_is_the_field_built_at_once() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (_, door) = super::super::siege::home_door().unwrap();
        let target = super::super::siege::door_outside(door) + Vec2::new(0.7, -0.2);
        let whole = FlowField::build(&obstacles, target, 20.0);
        let mut build = FieldBuild::new(target, 20.0);
        assert_eq!(build.target(), target);
        let blocks = ((whole.w as u32).div_ceil(BLOCK as u32)).pow(2);
        let small = Budget {
            blocks: 7,
            rows: 11,
            settled: 997,
        };
        let mut frames = 0;
        let stepped = loop {
            frames += 1;
            if let Some(field) = build.step(&obstacles, small) {
                break field;
            }
        };
        // Marking, then linking, then the search, each a share at a time.
        let reached = whole.dist.iter().filter(|&&d| d != UNREACHED).count() as u32;
        let least = blocks.div_ceil(7) + (whole.h as u32).div_ceil(11) + reached.div_ceil(997);
        assert!(frames >= least, "{frames} frames, at least {least}");
        assert_eq!(
            (stepped.w, stepped.h, stepped.origin),
            (whole.w, whole.h, whole.origin)
        );
        assert!(stepped.free == whole.free && stepped.links == whole.links);
        assert!(stepped.dist == whole.dist);
    }

    /// How often a body standing anywhere near the survivor gets to them by
    /// the field, for comparing grids: `cargo test -p defend_taipei_zombie
    /// --lib nav::tests::reach_from_anywhere -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn reach_from_anywhere() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (_, door) = super::super::siege::home_door().unwrap();
        let landmarks = crate::map::landmarks::SITES;
        let mut sites = vec![
            super::super::siege::door_outside(door),
            crate::map::temple::ORIGIN + Vec2::new(1.5, 20.0),
            landmarks[0].origin,
            landmarks[1].origin,
            Vec2::new(-700.0, 300.0),
        ];
        if let Some(h) = crate::map::huaxi::plan() {
            sites.push(h.frames[h.frames.len() / 2].p);
        }
        let (mut all, mut arrived_all) = (0, 0);
        for at in sites {
            let Some(target) = (0..40)
                .map(|k| at + Vec2::from_angle(k as f32 * 0.7) * (k as f32 * 0.25))
                .find(|&p| obstacles.static_clear(p, BODY))
            else {
                continue;
            };
            let field = FlowField::build(&obstacles, target, 40.0);
            let (mut tried, mut arrived, mut lost) = (0, 0, Vec::new());
            let mut rng = 0x2545_f491_u32;
            while tried < 250 {
                rng ^= rng << 13;
                rng ^= rng >> 17;
                rng ^= rng << 5;
                let u = (rng & 0xffff) as f32 / 65535.0 - 0.5;
                let v = (rng >> 16) as f32 / 65535.0 - 0.5;
                let p = target + Vec2::new(u, v) * 60.0;
                if !obstacles.static_clear(p, BODY) {
                    continue;
                }
                tried += 1;
                let (ok, end) = walk(&field, &obstacles, p, 1.0, 1200);
                arrived += usize::from(ok);
                if !ok && field.reaches(p) {
                    lost.push((p, end));
                }
            }
            eprintln!(
                "  {at:?}: {arrived} of {tried}; {} lost on the way from a reached cell, e.g. {:?}",
                lost.len(),
                &lost[..lost.len().min(3)]
            );
            all += tried;
            arrived_all += arrived;
        }
        eprintln!("cell {CELL} m: {arrived_all} of {all} bodies got to the target");
    }

    /// Build and query times, for comparing grids: `cargo test -p
    /// defend_taipei_zombie --lib nav::tests::timing -- --ignored --nocapture`.
    #[test]
    #[ignore]
    fn timing() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (_, door) = super::super::siege::home_door().unwrap();
        let target = super::super::siege::door_outside(door);
        for half in [40.0, 55.0] {
            let mut best = f32::MAX;
            let mut field = FlowField::build(&obstacles, target, half);
            for _ in 0..5 {
                let t = std::time::Instant::now();
                field = FlowField::build(&obstacles, target, half);
                best = best.min(t.elapsed().as_secs_f32() * 1000.0);
            }
            let free = field.free.iter().filter(|f| **f).count();
            let reached = field.dist.iter().filter(|d| **d != UNREACHED).count();
            eprintln!(
                "half {half} m: {}×{} cells, {free} free, {reached} reached, built in {best:.1} ms",
                field.w, field.h
            );
            // A frame's share when built a step a frame, as the game does:
            // the worst step of each phase.
            let mut build = FieldBuild::new(target, half);
            let (mut frames, mut worst) = (0, [0.0f32; 3]);
            loop {
                let phase = match build.phase {
                    Phase::Mark(_) => 0,
                    Phase::Link(_) => 1,
                    Phase::Flood(_) => 2,
                };
                let t = std::time::Instant::now();
                let done = build
                    .step(&obstacles, super::super::NAV_PER_FRAME)
                    .is_some();
                worst[phase] = worst[phase].max(t.elapsed().as_secs_f32() * 1000.0);
                frames += 1;
                if done {
                    break;
                }
            }
            eprintln!(
                "  in steps: {frames} frames; worst step marking {:.1} ms, linking {:.1} ms, searching {:.1} ms",
                worst[0], worst[1], worst[2]
            );
            let mut queries = 0;
            let t = std::time::Instant::now();
            for y in (0..field.h).step_by(4) {
                for x in (0..field.w).step_by(4) {
                    let p = field.centre(x, y) + Vec2::new(0.1, -0.07);
                    if field.reaches(p) {
                        std::hint::black_box(field.direction(p, &obstacles));
                        queries += 1;
                    }
                }
            }
            eprintln!(
                "  direction: {queries} queries, {:.1} µs each",
                t.elapsed().as_secs_f32() * 1e6 / queries.max(1) as f32
            );
        }
    }

    /// The doorways a body can walk straight through, sampled across the city.
    fn walkable_doorways(obstacles: &Obstacles) -> Vec<(u32, crate::map::data::Door)> {
        let world = obstacles.world();
        // Doors start open on a bare map.
        world
            .blds
            .iter()
            .filter(|b| !world.is_replaced(b.id))
            .filter_map(|b| b.door.map(|d| (b.id, d)))
            .step_by(7)
            .filter(|(_, d)| {
                let (inside, outside) = (d.p - d.n * 1.2, d.p + d.n * 1.2);
                obstacles.static_clear(inside, BODY)
                    && obstacles.static_clear(outside, BODY)
                    && obstacles.static_clear(d.p, BODY)
                    && obstacles.los_static(inside, outside)
            })
            .collect()
    }

    /// Where the field's grid falls against a door, as offsets of the target
    /// from just inside it (along the door, then inwards).
    const JITTER: [(f32, f32); 4] = [(0.0, 0.0), (0.3, 0.2), (-0.35, 0.45), (0.15, -0.3)];

    /// The reason for the fine grid: a horde finds every open city doorway a
    /// body can walk through, wherever the grid happens to fall against it.
    /// (Some doorways in the map data are blocked by what stands in or right
    /// behind them; no field can lead a body through those, so they are left
    /// out.)
    #[test]
    fn every_open_doorway_is_a_way_in() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let doors = walkable_doorways(&obstacles);
        let mut missed = Vec::new();
        for &(id, door) in &doors {
            for (along, inward) in JITTER {
                let target = door.p - door.n * (1.2 + inward) + door.tangent() * along;
                if !obstacles.static_clear(target, BODY) {
                    continue;
                }
                let field = FlowField::build(&obstacles, target, 4.0);
                let (arrived, p) = walk(&field, &obstacles, door.p + door.n * 1.2, 0.5, 60);
                if !arrived {
                    missed.push((id, door.p, target, p));
                }
            }
        }
        assert!(doors.len() >= 300, "only {} doorways", doors.len());
        assert!(
            missed.is_empty(),
            "{} missed of {} doorways: {missed:?}",
            missed.len(),
            doors.len()
        );
    }

    /// Asking a block of cells at once marks exactly the cells asking each
    /// would: on streets, in the temple, the walk-in landmarks, the night
    /// market and an outer district.
    #[test]
    fn blocks_mark_the_same_cells_as_asking_each() {
        let world = crate::map::world();
        let obstacles = Obstacles::new(world.clone());
        let (_, door) = super::super::siege::home_door().unwrap();
        let landmarks = crate::map::landmarks::SITES;
        let mut sites = vec![
            super::super::siege::door_outside(door),
            crate::map::temple::ORIGIN + Vec2::new(1.5, 20.0),
            landmarks[0].origin,
            landmarks[1].origin,
            Vec2::new(-700.0, 300.0),
        ];
        if let Some(h) = crate::map::huaxi::plan() {
            sites.push(h.frames[h.frames.len() / 2].p);
        }
        for at in sites {
            let field = FlowField::build(&obstacles, at, 18.0);
            let mut free = 0;
            for y in 0..field.h {
                for x in 0..field.w {
                    let i = (y * field.w + x) as usize;
                    let asked = obstacles.static_clear(field.centre(x, y), BODY);
                    assert_eq!(
                        field.free[i], asked,
                        "cell ({x}, {y}) of the field round {at:?}"
                    );
                    free += usize::from(asked);
                }
            }
            assert!(
                free > 0 && free < field.free.len(),
                "{at:?}: {free} free cells"
            );
        }
    }
}
