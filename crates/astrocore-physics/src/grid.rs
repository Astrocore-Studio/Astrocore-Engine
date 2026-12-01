//! Грид как физическое тело (ADR-0023): масса, момент инерции и центр масс — по тайлам,
//! форма для столкновений с другими гридами — сами тайлы. Образец — фикстуры гридов
//! `GridFixtureSystem` Robust и плотность `SharedShuttleSystem.TileDensityMultiplier` SS14.
//!
//! Отличие: вместо фикстур по чанкам — проверка тайлов в общей рамке двух гридов.
//!
//! Двигавшийся грид проверяет сущности космоса в своей рамке: стоящие над его тайлами
//! переходят на него и будятся (`SharedBroadphaseSystem.FindGridContacts` Robust @ 1afd692:
//! они кладутся в буфер движения и проходят `CheckTraverse`).

use astrocore_map::{CHUNK_SIZE, MapGrid, TileCoord, Transform, TransformWorldExt};
use astrocore_math::{Box2, Vec2};
use bevy_ecs::component::Component;
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;

use crate::body::Physics;
use crate::shapes::{Manifold, Pose, WorldShape, collide};

/// Плотность тайлов грида: масса одного тайла 1×1. Без компонента — 1.
#[derive(Component, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct GridPhysics {
    pub density: f32,
}

impl Default for GridPhysics {
    fn default() -> Self {
        Self { density: 1.0 }
    }
}

/// Тело грида: грид с `Physics`, стоящий прямо на карте.
pub(crate) fn is_grid_body(world: &World, entity: Entity) -> bool {
    world.get::<MapGrid>(entity).is_some() && world.get::<Physics>(entity).is_some()
}

/// Масса, момент инерции у центра масс и центр масс грида по тайлам всех этажей.
pub(crate) fn grid_mass(world: &World, grid: Entity) -> (f32, f32, Vec2) {
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return (0.0, 0.0, Vec2::ZERO);
    };
    let density = world
        .get::<GridPhysics>(grid)
        .copied()
        .unwrap_or_default()
        .density;
    let mut count = 0.0f64;
    let mut sum = (0.0f64, 0.0f64);
    let mut sum_sq = 0.0f64;
    for (position, chunk) in map_grid.chunks() {
        if chunk.filled() == 0 {
            continue;
        }
        for (index, tile) in chunk.tiles().iter().enumerate() {
            if tile.is_empty() {
                continue;
            }
            let center = position.tile(index).center();
            let (x, y) = (f64::from(center.x), f64::from(center.y));
            count += 1.0;
            sum.0 += x;
            sum.1 += y;
            sum_sq += x * x + y * y;
        }
    }
    if count == 0.0 {
        return (0.0, 0.0, Vec2::ZERO);
    }
    let density = f64::from(density);
    let center = (sum.0 / count, sum.1 / count);
    // Квадрат 1×1 у своего центра: m/6; перенос к центру масс — по Штейнеру.
    let own = count / 6.0;
    let spread = sum_sq - count * (center.0 * center.0 + center.1 * center.1);
    (
        (count * density) as f32,
        ((own + spread) * density) as f32,
        Vec2::new(center.0 as f32, center.1 as f32),
    )
}

/// Рамка тайлов грида (по чанкам) в координатах корня и этажи с тайлами.
pub(crate) fn grid_bounds(world: &World, grid: Entity, pose: &Pose) -> Option<(Box2, i16, i16)> {
    let map_grid = world.get::<MapGrid>(grid)?;
    let level = world.get::<Transform>(grid).map_or(0, Transform::level);
    let mut local: Option<(Vec2, Vec2)> = None;
    let mut levels: Option<(i16, i16)> = None;
    for (position, chunk) in map_grid.chunks() {
        if chunk.filled() == 0 {
            continue;
        }
        let min = Vec2::new(
            (position.x * CHUNK_SIZE) as f32,
            (position.y * CHUNK_SIZE) as f32,
        );
        let max = min + Vec2::new(CHUNK_SIZE as f32, CHUNK_SIZE as f32);
        local = Some(match local {
            Some((a, b)) => (a.min(min), b.max(max)),
            None => (min, max),
        });
        let z = level + position.z;
        levels = Some(match levels {
            Some((lo, hi)) => (lo.min(z), hi.max(z)),
            None => (z, z),
        });
    }
    let (min, max) = local?;
    let (lo, hi) = levels?;
    Some((transformed_bounds(min, max, pose), lo, hi))
}

/// Рамка прямоугольника `[min, max]` после позы.
fn transformed_bounds(min: Vec2, max: Vec2, pose: &Pose) -> Box2 {
    let corners = [
        pose.point(min),
        pose.point(Vec2::new(max.x, min.y)),
        pose.point(max),
        pose.point(Vec2::new(min.x, max.y)),
    ];
    let mut lo = corners[0];
    let mut hi = corners[0];
    for corner in &corners[1..] {
        lo = lo.min(*corner);
        hi = hi.max(*corner);
    }
    Box2::new(lo.x, lo.y, hi.x, hi.y)
}

/// Точка корня в координатах грида.
fn to_local(pose: &Pose, point: Vec2) -> Vec2 {
    (-pose.rotation).rotate(point - pose.position)
}

/// Квадрат тайла в координатах корня.
fn tile_shape(coord: TileCoord, pose: &Pose) -> WorldShape {
    let (x, y) = (coord.x as f32, coord.y as f32);
    WorldShape::Polygon(SmallVec::from_slice(&[
        pose.point(Vec2::new(x, y)),
        pose.point(Vec2::new(x + 1.0, y)),
        pose.point(Vec2::new(x + 1.0, y + 1.0)),
        pose.point(Vec2::new(x, y + 1.0)),
    ]))
}

/// Клетки грида, задетые рамкой корня, включительно.
fn cells_in(pose: &Pose, bounds: &Box2) -> (i32, i32, i32, i32) {
    let corners = [
        to_local(pose, Vec2::new(bounds.0, bounds.1)),
        to_local(pose, Vec2::new(bounds.2, bounds.1)),
        to_local(pose, Vec2::new(bounds.2, bounds.3)),
        to_local(pose, Vec2::new(bounds.0, bounds.3)),
    ];
    let mut lo = corners[0];
    let mut hi = corners[0];
    for corner in &corners[1..] {
        lo = lo.min(*corner);
        hi = hi.max(*corner);
    }
    (
        lo.x.floor() as i32,
        lo.y.floor() as i32,
        hi.x.floor() as i32,
        hi.y.floor() as i32,
    )
}

/// Касания тайлов двух гридов на этаже корня `z`: нормаль — от первого грида ко второму.
pub(crate) fn collide_grids(
    world: &World,
    a: (Entity, &Pose),
    b: (Entity, &Pose),
    z: i16,
) -> Vec<Manifold> {
    let (Some(grid_a), Some(grid_b)) = (world.get::<MapGrid>(a.0), world.get::<MapGrid>(b.0))
    else {
        return Vec::new();
    };
    let level_a = z - world.get::<Transform>(a.0).map_or(0, Transform::level);
    let level_b = z - world.get::<Transform>(b.0).map_or(0, Transform::level);
    let (Some((bounds_a, ..)), Some((bounds_b, ..))) =
        (grid_bounds(world, a.0, a.1), grid_bounds(world, b.0, b.1))
    else {
        return Vec::new();
    };
    let Some(common) = intersection(&bounds_a, &bounds_b) else {
        return Vec::new();
    };
    let mut hits = Vec::new();
    let (ax0, ay0, ax1, ay1) = cells_in(a.1, &common);
    for x in ax0..=ax1 {
        for y in ay0..=ay1 {
            let coord_a = TileCoord { x, y, z: level_a };
            if grid_a.tile(coord_a).is_empty() {
                continue;
            }
            let shape_a = tile_shape(coord_a, a.1);
            let own = transformed_bounds(
                Vec2::new(x as f32, y as f32),
                Vec2::new(x as f32 + 1.0, y as f32 + 1.0),
                a.1,
            );
            let (bx0, by0, bx1, by1) = cells_in(b.1, &own);
            for bx in bx0..=bx1 {
                for by in by0..=by1 {
                    let coord_b = TileCoord {
                        x: bx,
                        y: by,
                        z: level_b,
                    };
                    if grid_b.tile(coord_b).is_empty() {
                        continue;
                    }
                    if let Some(manifold) = collide(&shape_a, &tile_shape(coord_b, b.1)) {
                        hits.push(manifold);
                    }
                }
            }
        }
    }
    hits
}

fn intersection(a: &Box2, b: &Box2) -> Option<Box2> {
    let result = Box2::new(a.0.max(b.0), a.1.max(b.1), a.2.min(b.2), a.3.min(b.3));
    (result.0 < result.2 && result.1 < result.3).then_some(result)
}

/// Гриды, которые сейчас движутся: после шага физики они проверяют сущности под собой.
pub(crate) fn moving_grids(world: &mut World) -> Vec<Entity> {
    let mut grids: Vec<Entity> = world
        .query::<(Entity, &MapGrid, &Physics)>()
        .iter(world)
        .filter(|(_, _, body)| {
            body.awake && (body.linear_velocity != Vec2::ZERO || body.angular_velocity != 0.0)
        })
        .map(|(entity, _, _)| entity)
        .collect();
    grids.sort();
    grids
}

/// Сущности космоса в рамке грида (`FindGridContacts`): над тайлами — на грид, все — будятся.
pub(crate) fn traverse_under(world: &mut World, grids: &[Entity]) {
    use crate::PhysicsWorldExt;
    for &grid in grids {
        let Some((map, _, pose)) = grid_placement(world, grid) else {
            continue;
        };
        let Some((bounds, lo, hi)) = grid_bounds(world, grid, &pose) else {
            continue;
        };
        let mut found: Vec<Entity> = (lo..=hi)
            .flat_map(|z| world.entities_intersecting(map, z, bounds))
            .filter(|entity| *entity != grid && world.parent(*entity) == Some(map))
            .collect();
        found.sort();
        found.dedup();
        for entity in found {
            world.wake_body(entity);
            astrocore_map::check_traverse(world, entity);
        }
    }
}

/// Корень и поза тела грида: карта, на которой он стоит.
pub(crate) fn grid_placement(world: &World, grid: Entity) -> Option<(Entity, i16, Pose)> {
    let transform = world.get::<Transform>(grid)?;
    let map = transform.map()?;
    (world.parent(grid) == Some(map)).then_some((
        map,
        transform.level(),
        Pose {
            position: transform.local_position(),
            rotation: transform.local_rotation(),
        },
    ))
}
