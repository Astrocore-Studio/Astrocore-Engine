//! Физика Astrocore по образцу `Robust.Shared/Physics`: тела, фикстуры, слои столкновений,
//! события касаний и шаг симуляции для вида сверху.
//!
//! Что перенесено упрощённо: столкновения решаются расталкиванием и гашением сближающей
//! скорости; из сочленений — дистанционное (без вращения тел) и сварное (точка крепления —
//! без учёта вращения в эффективной массе, угол — жёстко или мягкой пружиной), одна
//! итерация за подшаг без накопления импульса. Тела сталкиваются внутри одного грида или
//! космоса карты и одного этажа.

mod body;
mod grid;
mod joint;
mod ray;
mod shapes;
mod split;
mod world;

use astrocore_console::ConfigWorldExt;
use astrocore_ecs::{
    ComponentShutdown, ComponentStartup, EntityTerminating, EventWorldExt, GamePlugin,
    GameWorldExt, PostUpdate, RegistryWorldExt,
};
use astrocore_map::{AnchorStateChanged, MapGrid, MoveEvent, TileChanged};
use astrocore_math::Vec2;
use astrocore_net::NetRegistryWorldExt;
use bevy_ecs::change_detection::DetectChangesMut;
use bevy_ecs::schedule::IntoScheduleConfigs;
use bevy_ecs::world::World;

pub use body::{
    BodyStatus, BodyType, CollisionGroups, Fixture, Fixtures, Physics, group_bits,
    register_collision_group,
};
pub use grid::GridPhysics;
pub use joint::{
    DistanceJoint, Joint, JointAdded, JointKind, JointRemoved, JointWorldExt, Joints, WeldJoint,
    linear_stiffness,
};
pub use ray::{DistanceWorldExt, Ray, RayHit, RayWorldExt, shape_distance};
pub use shapes::{Manifold, Pose, Shape, WorldShape, collide};
pub use split::{GRID_SPLITTING, GridSplit, PostGridSplit, check_splits};
pub use world::{
    Broadphase, EndCollide, GRID_FIXTURE, LINEAR_SLOP, PhysicsSleep, PhysicsWorldExt,
    PreventCollide, SLEEP_SPEED, StartCollide, TIME_TO_SLEEP, step_physics,
};

/// Подключает физику: компоненты `Physics` и `Fixtures`, сетку поиска столкновений и шаг
/// симуляции на этапе `PostUpdate`. Подключается после сетевого плагина.
pub struct PhysicsPlugin {
    /// Считать ли шаг симуляции каждый такт. Клиент не считает: положения тел приходят
    /// с сервера, а своё тело клиент предсказывает отдельно.
    pub simulate: bool,
}

impl PhysicsPlugin {
    /// Физика сервера: шаг симуляции каждый такт.
    pub const SERVER: PhysicsPlugin = PhysicsPlugin { simulate: true };
    /// Физика клиента: только компоненты и сетка поиска.
    pub const CLIENT: PhysicsPlugin = PhysicsPlugin { simulate: false };
}

impl GamePlugin for PhysicsPlugin {
    fn build(&self, world: &mut World) {
        world.register_data_component::<Physics>();
        world.register_data_component::<Fixtures>();
        world.register_net_serde::<Physics>();
        world.register_net_serde::<Fixtures>();
        world.init_resource::<Broadphase>();

        world.subscribe::<Fixtures, ComponentStartup>(|world, entity, _| {
            update_mass(world, entity);
            world::update_proxy(world, entity);
        });
        world.subscribe::<Physics, ComponentStartup>(|world, entity, _| {
            update_mass(world, entity);
            world::update_proxy(world, entity);
        });
        world.subscribe::<Fixtures, MoveEvent>(|world, entity, _| {
            world::update_proxy(world, entity);
        });
        // Тело грида (ADR-0023): масса и рамка — по тайлам.
        world.register_data_component::<GridPhysics>();
        world.subscribe::<MapGrid, MoveEvent>(|world, entity, _| {
            world::update_proxy(world, entity);
        });
        world.subscribe::<MapGrid, EntityTerminating>(|world, entity, _| {
            remove_from_broadphase(world, entity);
        });
        world.subscribe::<MapGrid, TileChanged>(|world, entity, _| {
            if world.get::<Physics>(entity).is_some() {
                update_mass(world, entity);
                world::update_proxy(world, entity);
            }
        });
        world.subscribe::<Fixtures, ComponentShutdown>(|world, entity, _| {
            remove_from_broadphase(world, entity);
        });
        world.subscribe::<Fixtures, EntityTerminating>(|world, entity, _| {
            remove_from_broadphase(world, entity);
        });
        // Удаляемое тело отпускает сочленения: второе тело узнаёт об этом.
        world.subscribe::<Joints, EntityTerminating>(|world, entity, _| {
            world.clear_joints(entity);
        });
        // Привязанное к клетке тело неподвижно; отвязанное снова подчиняется столкновениям.
        world.subscribe::<Physics, AnchorStateChanged>(
            |world, entity, event: &mut AnchorStateChanged| {
                if event.detaching {
                    return;
                }
                let body_type = if event.anchored {
                    BodyType::Static
                } else {
                    BodyType::Dynamic
                };
                world.set_body_type(entity, body_type);
            },
        );
        if self.simulate {
            // Раскол гридов (ADR-0024) — на сервере, до шага физики.
            world.register_cvar(&split::GRID_SPLITTING);
            world.init_resource::<split::SplitQueue>();
            world.subscribe::<MapGrid, TileChanged>(|world, entity, event| {
                let event = event.clone();
                split::on_tile_changed(world, entity, &event);
            });
            world.subscribe::<MapGrid, EntityTerminating>(|world, entity, _| {
                split::forget(world, entity);
            });
            world.add_game_systems(
                PostUpdate,
                (split::split_system, world::physics_system).chain(),
            );
        }
    }
}

/// Масса и момент инерции тела по его фикстурам.
pub(crate) fn update_mass(world: &mut World, entity: Entity) {
    let (mass, inertia, center) = if world.get::<astrocore_map::MapGrid>(entity).is_some() {
        grid::grid_mass(world, entity)
    } else {
        world
            .get::<Fixtures>(entity)
            .map_or((0.0, 0.0, Vec2::ZERO), |fixtures| {
                (fixtures.mass(), fixtures.inertia(), Vec2::ZERO)
            })
    };
    if let Some(mut body) = world.get_mut::<Physics>(entity) {
        let body = body.bypass_change_detection();
        body.mass = mass;
        body.inertia = inertia;
        body.local_center = center;
    }
}

/// Убирает тело из сетки поиска: его касания заканчиваются.
fn remove_from_broadphase(world: &mut World, entity: Entity) {
    let Some(mut body) = world.get_mut::<Physics>(entity) else {
        return;
    };
    let collided = std::mem::replace(&mut body.bypass_change_detection().can_collide, false);
    world::update_proxy(world, entity);
    if let Some(mut body) = world.get_mut::<Physics>(entity) {
        body.bypass_change_detection().can_collide = collided;
    }
}

use bevy_ecs::entity::Entity;

#[cfg(test)]
mod tests;
