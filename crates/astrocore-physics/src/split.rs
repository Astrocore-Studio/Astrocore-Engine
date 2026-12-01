//! Раскол гридов (ADR-0024): грид, тайлы которого перестали быть связаны, раскалывается —
//! самая большая часть остаётся им, каждая меньшая становится новым гридом на той же карте с
//! тем же поворотом и скоростью, начало — у середины её тайлов; закреплённые сущности
//! перезакрепляются, незакреплённые, стоящие прямо на гриде в клетках части, переходят на
//! новый грид. Образец — `GridFixtureSystem` (`CheckSplits`, `GetSplitTileOffset`,
//! `CanHaveSplitNodes`, `PostGridSplitEvent`, `GridSplitEvent`), `CVars.GridSplitting`,
//! `MapGridComponent.CanSplit` Robust @ 1afd692.
//!
//! Как в Robust: карта-грид не раскалывается; пока идёт раскол, новые проверки не начинаются.
//! Отличия (ADR-0024): связность — заливкой от соседей опустевших клеток, а не узлами чанков;
//! тайлы над и под друг другом на соседних этажах связаны; проверка — раз в такт до шага
//! физики; несвязный грид из файла сам по себе не раскалывается.

use std::collections::{BTreeMap, HashSet, VecDeque};

use astrocore_console::{CVarDef, CVarFlags, ConfigWorldExt};
use astrocore_ecs::EventWorldExt;
use astrocore_map::{
    EntityCoordinates, GridTraversal, Map, MapGrid, MapWorldExt, Placement, Tile, TileChanged,
    TileCoord, Transform, TransformWorldExt,
};
use astrocore_math::{IVec2, Vec2};
use bevy_ecs::entity::Entity;
use bevy_ecs::hierarchy::Children;
use bevy_ecs::resource::Resource;
use bevy_ecs::world::World;

use crate::{Physics, PhysicsWorldExt};

/// Раскалываются ли гриды (`physics.grid_splitting`).
pub const GRID_SPLITTING: CVarDef<bool> = CVarDef::new(
    "physics.grid_splitting",
    true,
    CVarFlags::ARCHIVE
        .union(CVarFlags::REPLICATED)
        .union(CVarFlags::SERVER),
    "Раскалываются ли гриды, тайлы которых перестали быть связаны.",
);

/// Часть отделилась в новый грид, старый ещё не опустел (`PostGridSplitEvent`). На старом
/// гриде и широковещательно.
#[derive(Debug, Clone, Copy)]
pub struct PostGridSplit {
    pub old_grid: Entity,
    pub grid: Entity,
}

/// Грид расколот (`GridSplitEvent`). На старом гриде и широковещательно.
#[derive(Debug, Clone)]
pub struct GridSplit {
    pub new_grids: Vec<Entity>,
    pub grid: Entity,
}

/// Опустевшие за такт клетки гридов и признак идущего раскола.
#[derive(Resource, Debug, Default)]
pub(crate) struct SplitQueue {
    emptied: BTreeMap<Entity, Vec<TileCoord>>,
    splitting: bool,
}

/// Запомнить опустевшие клетки грида.
pub(crate) fn on_tile_changed(world: &mut World, grid: Entity, event: &TileChanged) {
    let mut queue = world.get_resource_or_insert_with(SplitQueue::default);
    if queue.splitting {
        return;
    }
    let emptied: Vec<TileCoord> = event
        .changes
        .iter()
        .filter(|change| change.new.is_empty() && !change.old.is_empty())
        .map(|change| change.coord)
        .collect();
    if !emptied.is_empty() {
        queue.emptied.entry(grid).or_default().extend(emptied);
    }
}

/// Проверить гриды с опустевшими клетками (`CheckSplits`). Этап `PostUpdate`.
pub(crate) fn split_system(world: &mut World) {
    let Some(mut queue) = world.get_resource_mut::<SplitQueue>() else {
        return;
    };
    let pending = std::mem::take(&mut queue.emptied);
    for (grid, emptied) in pending {
        check_splits(world, grid, &emptied);
    }
}

/// Соседи клетки: по сторонам света на её этаже и над и под ней.
fn neighbors(tile: TileCoord) -> [TileCoord; 6] {
    let TileCoord { x, y, z } = tile;
    [
        TileCoord::new(x, y - 1, z),
        TileCoord::new(x + 1, y, z),
        TileCoord::new(x, y + 1, z),
        TileCoord::new(x - 1, y, z),
        TileCoord::new(x, y, z.saturating_add(1)),
        TileCoord::new(x, y, z.saturating_sub(1)),
    ]
}

/// Можно ли грид расколоть (`CanHaveSplitNodes`, `CanSplit`).
fn can_split(world: &World, grid: Entity) -> bool {
    world.cvar(&GRID_SPLITTING)
        && world.get::<Map>(grid).is_none()
        && world.get::<MapGrid>(grid).is_some_and(|g| g.can_split)
}

/// Части грида после опустения клеток: найденные заливкой целиком и, если есть, остаток —
/// `None` (его тайлы не перебирались).
fn find_parts(map_grid: &MapGrid, emptied: &[TileCoord]) -> Vec<Option<HashSet<TileCoord>>> {
    let filled = |tile: &TileCoord| !map_grid.tile(*tile).is_empty();
    let mut seeds: Vec<TileCoord> = emptied
        .iter()
        .flat_map(|tile| neighbors(*tile))
        .filter(filled)
        .collect();
    seeds.sort_by_key(|t| (t.z, t.y, t.x));
    seeds.dedup();
    let mut remaining: HashSet<TileCoord> = seeds.iter().copied().collect();
    let mut parts = Vec::new();
    for seed in seeds {
        if !remaining.contains(&seed) {
            continue;
        }
        let mut found = HashSet::from([seed]);
        let mut frontier = VecDeque::from([seed]);
        let mut seeds_left = remaining.len() - 1;
        let mut connected_to_all = seeds_left == 0;
        while !connected_to_all && let Some(tile) = frontier.pop_front() {
            for neighbor in neighbors(tile) {
                if !filled(&neighbor) || !found.insert(neighbor) {
                    continue;
                }
                if remaining.contains(&neighbor) {
                    seeds_left -= 1;
                    if seeds_left == 0 {
                        connected_to_all = true;
                        break;
                    }
                }
                frontier.push_back(neighbor);
            }
        }
        if connected_to_all {
            // Все оставшиеся соседи — одна часть: её тайлы не нужны целиком.
            parts.push(None);
            return parts;
        }
        remaining.retain(|tile| !found.contains(tile));
        parts.push(Some(found));
    }
    // Все части найдены целиком; остальные тайлы грида (если есть) — ещё одна.
    let counted: usize = parts.iter().flatten().map(HashSet::len).sum();
    if (map_grid.tile_count() as usize) > counted {
        parts.push(None);
    }
    parts
}

/// Сдвиг начала нового грида к середине его тайлов (`GetSplitTileOffset`).
fn split_tile_offset(tiles: &HashSet<TileCoord>) -> IVec2 {
    let mut min = IVec2::new(i32::MAX, i32::MAX);
    let mut max = IVec2::new(i32::MIN, i32::MIN);
    for tile in tiles {
        min = min.min(IVec2::new(tile.x, tile.y));
        max = max.max(IVec2::new(tile.x, tile.y));
    }
    IVec2::new(
        (min.x + max.x + 1).div_euclid(2),
        (min.y + max.y + 1).div_euclid(2),
    )
}

fn shifted(tile: TileCoord, offset: IVec2) -> TileCoord {
    TileCoord::new(tile.x - offset.x, tile.y - offset.y, tile.z)
}

/// Проверить связность после опустения клеток и расколоть (`CheckSplits`).
pub fn check_splits(world: &mut World, grid: Entity, emptied: &[TileCoord]) {
    if !can_split(world, grid) {
        return;
    }
    let Some(map_grid) = world.get::<MapGrid>(grid) else {
        return;
    };
    let parts = find_parts(map_grid, emptied);
    if parts.len() < 2 {
        return;
    }
    // Остаток (`None`) перебирается: его тайлы — все, кроме найденных частей.
    let total = map_grid.tile_count() as usize;
    let mut groups: Vec<HashSet<TileCoord>> = Vec::with_capacity(parts.len());
    let mut rest = false;
    for part in parts {
        match part {
            Some(tiles) => groups.push(tiles),
            None => rest = true,
        }
    }
    if rest {
        let taken: HashSet<TileCoord> = groups.iter().flatten().copied().collect();
        let levels: Vec<i16> = map_grid.levels().collect();
        let remainder: HashSet<TileCoord> = levels
            .into_iter()
            .flat_map(|z| map_grid.tiles_on_level(z))
            .map(|(tile, _)| tile)
            .filter(|tile| !taken.contains(tile))
            .collect();
        debug_assert_eq!(
            remainder.len() + taken.len(),
            total,
            "части грида не совпали с его тайлами"
        );
        groups.push(remainder);
    }
    // Самая большая часть остаётся старым гридом; равные — по первой клетке.
    groups.sort_by_key(|tiles| {
        let first = tiles.iter().map(|t| (t.z, t.y, t.x)).min();
        (tiles.len(), std::cmp::Reverse(first))
    });
    groups.pop();
    // Переход между гридами ждёт конца раскола: тайлы старого грида ещё на месте (в Robust
    // переход отложен до конца такта).
    world.resource_mut::<SplitQueue>().splitting = true;
    world.resource_mut::<GridTraversal>().suspended += 1;
    let new_grids: Vec<Entity> = groups
        .iter()
        .filter_map(|tiles| split_off(world, grid, tiles))
        .collect();
    world.resource_mut::<GridTraversal>().suspended -= 1;
    world.resource_mut::<SplitQueue>().splitting = false;
    let mut event = GridSplit { new_grids, grid };
    world.raise(grid, &mut event);
    world.raise_broadcast(&mut event);
}

/// Отделить часть в новый грид.
fn split_off(world: &mut World, grid: Entity, tiles: &HashSet<TileCoord>) -> Option<Entity> {
    let map = world.get::<Transform>(grid)?.map()?;
    let placement = world.world_transform(grid)?;
    let (velocity, angular) = world
        .get::<Physics>(grid)
        .map_or((Vec2::ZERO, 0.0), |body| {
            (body.linear_velocity, body.angular_velocity)
        });
    let offset = split_tile_offset(tiles);
    let new_grid = world.create_grid(map);
    // Тайлы остаются на своих местах в мире, начало грида — рядом с ними.
    let world_offset = placement.rotation.rotate(offset.as_vec2());
    let _ = world.set_coordinates(
        new_grid,
        EntityCoordinates::new(map, placement.position + world_offset),
        Some(placement.rotation),
    );
    world.set_linear_velocity(new_grid, velocity);
    world.set_angular_velocity(new_grid, angular);
    let mut sorted: Vec<TileCoord> = tiles.iter().copied().collect();
    sorted.sort_by_key(|t| (t.z, t.y, t.x));
    let old_tiles: Vec<(TileCoord, Tile)> = {
        let map_grid = world.get::<MapGrid>(grid)?;
        sorted
            .iter()
            .map(|tile| (*tile, map_grid.tile(*tile)))
            .collect()
    };
    world.set_tiles(
        new_grid,
        old_tiles
            .iter()
            .map(|(tile, value)| (shifted(*tile, offset), *value)),
    );
    // Закреплённые — на те же клетки нового грида.
    for tile in &sorted {
        let anchored: Vec<Entity> = world
            .get::<MapGrid>(grid)
            .map(|g| g.anchored_at(*tile).to_vec())
            .unwrap_or_default();
        for entity in anchored.into_iter().rev() {
            let Some(transform) = world.get::<Transform>(entity) else {
                continue;
            };
            let (rotation, no_rot) = (transform.local_rotation(), transform.no_rot());
            let target = shifted(*tile, offset);
            let _ = world.set_placement(
                entity,
                Placement {
                    parent: Some(new_grid),
                    position: target.center(),
                    rotation,
                    level: target.z,
                    anchored: true,
                    no_rot,
                },
            );
        }
    }
    // Незакреплённые прямо на гриде в клетках части.
    let loose: Vec<(Entity, Vec2, i16)> = world
        .get::<Children>(grid)
        .map(|children| children.iter().copied().collect::<Vec<Entity>>())
        .unwrap_or_default()
        .into_iter()
        .filter_map(|child| {
            let transform = world.get::<Transform>(child)?;
            let (position, level) = (transform.local_position(), transform.level());
            tiles
                .contains(&TileCoord::containing(position, level))
                .then_some((child, position, level))
        })
        .collect();
    for (entity, position, level) in loose {
        let _ = world.set_coordinates(
            entity,
            EntityCoordinates::on_level(new_grid, position - offset.as_vec2(), level),
            None,
        );
    }
    let mut event = PostGridSplit {
        old_grid: grid,
        grid: new_grid,
    };
    world.raise(grid, &mut event);
    world.raise_broadcast(&mut event);
    world.set_tiles(grid, sorted.into_iter().map(|tile| (tile, Tile::EMPTY)));
    Some(new_grid)
}

/// Убрать из очереди удалённый грид.
pub(crate) fn forget(world: &mut World, grid: Entity) {
    if let Some(mut queue) = world.get_resource_mut::<SplitQueue>() {
        queue.emptied.remove(&grid);
    }
}
