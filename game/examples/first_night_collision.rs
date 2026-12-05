use bevy::prelude::Vec2;
use defend_taipei_zombie::map;
use std::io::{self, Write};

fn main() -> io::Result<()> {
    let obstacles = map::Obstacles::new(map::world().clone());
    let mut out = io::BufWriter::new(io::stdout().lock());
    writeln!(out, "P5\n1111 1001\n255")?;
    let mut row = Vec::with_capacity(1111);
    for z in -500..=500 {
        row.clear();
        for x in -555..=555 {
            row.push(if obstacles.blocked(Vec2::new(x as f32, z as f32), 0.67) { 0 } else { 255 });
        }
        out.write_all(&row)?;
    }
    out.flush()
}
