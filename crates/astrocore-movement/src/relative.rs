//! Относительный поворот ввода: ввод идёт по осям «своего» грида или карты с добавочным
//! поворотом; после перехода на другой грид «свой» меняется через секунду, а добавочный
//! поворот плавно (разница × 5 в секунду, не меньше 0,01 рад/с) догоняет цель. Глаз клиента
//! повёрнут против итогового угла. Состояние передаётся клиенту. Образец —
//! `SharedMoverController.Input` (`OnInputInit`, `OnInputParentChange`, `TryUpdateRelative`,
//! `GetParentGridAngle`, `InputMoverComponentState`), `SharedMoverController.LerpRotation`,
//! `HandleMobMovement` (начало), `InputMoverComponent` (`RelativeEntity`,
//! `TargetRelativeRotation`, `RelativeRotation`, `LerpTarget`, `LerpTime`) SS14 @ 2f4a2aad.
//!
//! Как в SS14: с грида в космос добавочный поворот сохраняется, с карты или грида на грид —
//! цель округляется до стороны света; смена карты сбрасывает всё; вернулся на прежний грид
//! до срока — ожидание снимается.
//! Отличие: при пересчёте неподтверждённых кадров клиента время не откатывается.
//! Поворот камеры клавишами — [`rotate_camera`] и [`reset_camera`] (`RotateCamera`,
//! `ResetCamera`); блокировку поворота (`CameraRotationLocked`) проверяет вызывающий.
//! Нет пока: передачи ввода другой сущности (`RelayInputMover`).

use std::time::Duration;

use astrocore_ecs::GameTime;
use astrocore_map::{EntParentChanged, Map, MapGrid, Transform, TransformWorldExt};
use astrocore_math::Angle;
use astrocore_net::{NetComponent, NetEntities, NetEntity, NetError, WriteContext};
use bevy_ecs::entity::Entity;
use bevy_ecs::world::World;
use serde::{Deserialize, Serialize};

use crate::InputMover;

/// Через сколько после смены грида ввод переходит на его оси (`LerpTime`).
pub const LERP_TIME: Duration = Duration::from_secs(1);

/// Грид под сущностью, иначе её карта.
fn relative_of(world: &World, entity: Entity) -> Option<Entity> {
    let transform = world.get::<Transform>(entity)?;
    transform.grid().or(transform.map())
}

fn world_rotation(world: &World, entity: Option<Entity>) -> Option<Angle> {
    entity
        .and_then(|e| world.world_transform(e))
        .map(|at| at.rotation)
}

/// Угол осей ввода (`GetParentGridAngle`): поворот «своего» грида и добавочный.
pub fn get_parent_grid_angle(world: &World, mover: &InputMover) -> Angle {
    let rotation = mover.relative_rotation;
    match world_rotation(world, mover.relative_entity) {
        Some(relative) => relative + rotation,
        None => rotation,
    }
}

/// Сущность только что получила ввод (`OnInputInit`): «свой» — грид под ней или карта.
pub(crate) fn on_init(world: &mut World, entity: Entity) {
    if world.parent(entity).is_none() {
        return;
    }
    let relative = relative_of(world, entity);
    if let Some(mut mover) = world.get_mut::<InputMover>(entity) {
        mover.relative_entity = relative;
        mover.target_relative_rotation = Angle::ZERO;
    }
}

/// Сменился родитель (`OnInputParentChange`): другая карта — всё сначала, другой грид —
/// переход через [`LERP_TIME`], прежний — ожидание снимается.
pub(crate) fn on_parent_change(world: &mut World, entity: Entity, event: &EntParentChanged) {
    let relative = relative_of(world, entity);
    let map = world.get::<Transform>(entity).and_then(Transform::map);
    let now = world.resource::<GameTime>().cur_time();
    let Some(mut mover) = world.get_mut::<InputMover>(entity) else {
        return;
    };
    if event.old_map != map {
        mover.relative_entity = relative;
        mover.target_relative_rotation = Angle::ZERO;
        mover.relative_rotation = Angle::ZERO;
        mover.lerp_target = Duration::ZERO;
        return;
    }
    if relative == mover.relative_entity {
        if mover.lerp_target >= now {
            mover.lerp_target = Duration::ZERO;
        }
        return;
    }
    mover.lerp_target = now + LERP_TIME;
}

/// Перейти на оси нового грида или карты (`TryUpdateRelative`), сохранив вид глазами
/// игрока. `false` — «свой» не менялся.
pub fn try_update_relative(world: &mut World, entity: Entity) -> bool {
    let relative = relative_of(world, entity);
    let Some(mover) = world.get::<InputMover>(entity) else {
        return false;
    };
    let old = mover.relative_entity;
    if old == relative {
        return false;
    }
    let old_rotation = world_rotation(world, old).unwrap_or(Angle::ZERO);
    let new_rotation = world_rotation(world, relative).unwrap_or(Angle::ZERO);
    let diff = new_rotation - old_rotation;
    let is_map = |e: Option<Entity>| e.is_some_and(|e| world.get::<Map>(e).is_some());
    let is_grid = |e: Option<Entity>| e.is_some_and(|e| world.get::<MapGrid>(e).is_some());
    let (to_map, to_grid) = (is_map(relative), is_grid(relative));
    let (from_map, from_grid) = (is_map(old), is_grid(old));
    let Some(mut mover) = world.get_mut::<InputMover>(entity) else {
        return false;
    };
    if to_map && from_grid {
        // С грида в космос — поворот сохраняется: туда и обратно без рывка.
        mover.target_relative_rotation = mover.target_relative_rotation - diff;
    } else if to_grid && (from_map || from_grid) {
        // На грид — к ближайшей стороне света.
        let target = mover.target_relative_rotation - diff;
        mover.target_relative_rotation = target.cardinal_direction().angle();
    }
    // Вид глазами игрока не дёргается.
    mover.relative_rotation = mover.relative_rotation - diff;
    mover.relative_entity = relative;
    true
}

/// Повернуть камеру (`RotateCamera`): цель добавочного поворота сдвигается на угол.
pub fn rotate_camera(world: &mut World, entity: Entity, angle: Angle) {
    if let Some(mut mover) = world.get_mut::<InputMover>(entity) {
        mover.target_relative_rotation = mover.target_relative_rotation + angle;
    }
}

/// Вернуть камеру (`ResetCamera`): сначала оси нового грида, если он сменился; цель
/// добавочного поворота — ноль, ожидание смены осей снимается.
pub fn reset_camera(world: &mut World, entity: Entity) {
    if world.get::<InputMover>(entity).is_none() {
        return;
    }
    let updated = try_update_relative(world, entity);
    let Some(mut mover) = world.get_mut::<InputMover>(entity) else {
        return;
    };
    if !updated && mover.target_relative_rotation == Angle::ZERO {
        return;
    }
    mover.lerp_target = Duration::ZERO;
    mover.target_relative_rotation = Angle::ZERO;
}

/// Добавочный поворот догоняет цель (`LerpRotation`).
pub fn lerp_rotation(world: &mut World, entity: Entity, frame_time: f32) {
    let Some(mut mover) = world.get_mut::<InputMover>(entity) else {
        return;
    };
    let diff = Angle::shortest_distance(mover.relative_rotation, mover.target_relative_rotation).0;
    if !Angle(diff).equals_approx(Angle::ZERO, 0.001) {
        let mut adjustment = diff * 5.0 * frame_time;
        let min_adjustment = 0.01 * frame_time;
        if diff < 0.0 {
            adjustment = adjustment.min(-min_adjustment).clamp(diff, -diff);
        } else {
            adjustment = adjustment.max(min_adjustment).clamp(-diff, diff);
        }
        mover.relative_rotation = Angle(mover.relative_rotation.0 + adjustment).flip_positive();
    } else if diff != 0.0 {
        mover.relative_rotation = mover.target_relative_rotation.flip_positive();
    }
}

/// Начало такта движения (`HandleMobMovement`): срок вышел — новые оси, затем поворот.
pub(crate) fn update(world: &mut World, entity: Entity, frame_time: f32) {
    let now = world.resource::<GameTime>().cur_time();
    if world
        .get::<InputMover>(entity)
        .is_some_and(|mover| mover.lerp_target < now)
    {
        try_update_relative(world, entity);
    }
    lerp_rotation(world, entity, frame_time);
}

/// Есть ли незавершённый переход: такт движения нужен и без ввода.
pub(crate) fn pending(world: &World, entity: Entity, mover: &InputMover) -> bool {
    mover.relative_rotation != mover.target_relative_rotation
        || mover.relative_entity != relative_of(world, entity)
}

/// Состояние для клиента (`InputMoverComponentState`, без удерживаемых клавиш).
#[derive(Serialize, Deserialize)]
struct InputMoverState {
    can_move: bool,
    relative_entity: Option<NetEntity>,
    target_relative_rotation: f32,
    relative_rotation: f32,
    lerp_target: Duration,
}

impl NetComponent for InputMover {
    const NAME: &'static str = "InputMover";

    fn write(&self, world: &World, _: Entity, _: &WriteContext, out: &mut Vec<u8>) {
        let state = InputMoverState {
            can_move: self.can_move,
            relative_entity: self
                .relative_entity
                .and_then(|e| world.get::<NetEntity>(e).copied()),
            target_relative_rotation: self.target_relative_rotation.0,
            relative_rotation: self.relative_rotation.0,
            lerp_target: self.lerp_target,
        };
        if let Ok(bytes) = postcard::to_extend(&state, std::mem::take(out)) {
            *out = bytes;
        }
    }

    fn apply(world: &mut World, entity: Entity, bytes: &[u8]) -> Result<(), NetError> {
        let state: InputMoverState = postcard::from_bytes(bytes)?;
        let relative = state
            .relative_entity
            .and_then(|net| world.get_resource::<NetEntities>()?.entity(net));
        if world.get::<InputMover>(entity).is_none() {
            world.entity_mut(entity).insert(InputMover::default());
        }
        if let Some(mut mover) = world.get_mut::<InputMover>(entity) {
            mover.can_move = state.can_move;
            mover.relative_entity = relative;
            mover.target_relative_rotation = Angle(state.target_relative_rotation);
            mover.relative_rotation = Angle(state.relative_rotation);
            mover.lerp_target = state.lerp_target;
        }
        Ok(())
    }
}
