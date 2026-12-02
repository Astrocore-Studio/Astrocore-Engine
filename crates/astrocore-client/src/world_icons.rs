//! Значки над сущностями (ADR-0026): сущность мира клиента с [`WorldIcons`] получает поверх
//! своего изображения картинки, стоящие ровно на экране при любом повороте камеры. Так
//! клиент SS14 рисует оверлеем значки статуса (`StatusIconOverlay`, пространство
//! `WorldSpaceBelowFOV`): где и какие значки — решает игра, движок только рисует.
//!
//! Светящийся значок (шейдер `unshaded`) получает двойника в маске светящегося (ADR-0016) и
//! не темнеет без света. Отличие от Robust: анимированные значки показывают первый кадр.

use bevy::camera::visibility::RenderLayers;
use bevy::prelude::*;
use bevy_ecs::change_detection::Tick;

use crate::Game;
use crate::sprite::{LayerSource, Sprite as GameSprite};
use crate::textures::Textures;
use crate::unshaded::UNSHADED_LAYER;
use crate::view::{Eye, GameResources, Views};

/// Глубина значков над изображением сущности: выше любых спрайтов.
const ICON_DEPTH: f32 = 400.0;

/// Значок над сущностью.
#[derive(Debug, Clone, PartialEq)]
pub struct WorldIcon {
    /// Картинка (у набора RSI — первый кадр направления «юг»).
    pub source: LayerSource,
    /// Левый нижний угол картинки относительно середины сущности, в тайлах, по осям экрана
    /// (`DrawTexture(texture, position)` в повёрнутом против глаза пространстве).
    pub position: Vec2,
    /// Светится сам (`unshaded`).
    pub unshaded: bool,
}

/// Значки над сущностью мира клиента. Компонент мира игры, по сети не ходит: его ставит
/// игра на клиенте.
#[derive(bevy_ecs::component::Component, Debug, Clone, Default, PartialEq)]
pub struct WorldIcons(pub Vec<WorldIcon>);

/// Узел значков под изображением сущности.
#[derive(Component)]
pub(crate) struct IconsRoot {
    /// Отметка изменения [`WorldIcons`], по которой построены значки.
    built: Tick,
}

/// Размер картинки в тайлах.
pub fn source_size(
    resources: &GameResources,
    textures: &mut Textures,
    images: &mut Assets<Image>,
    layouts: &mut Assets<TextureAtlasLayout>,
    source: &LayerSource,
) -> Option<Vec2> {
    match source {
        LayerSource::Rsi { rsi, state } => textures
            .state(&resources.0, images, layouts, rsi, state)
            .map(|texture| texture.size),
        LayerSource::Texture(path) => textures
            .single(&resources.0, images, path)
            .map(|(_, size)| size),
    }
}

/// Границы слоёв спрайта в тайлах вокруг его середины без сдвига самого спрайта
/// (`SpriteSystem.GetLocalBounds`): объединение прямоугольников слоёв с их сдвигом и
/// масштабом. Поворот слоёв не учитывается.
pub fn sprite_local_bounds(
    sprite: &GameSprite,
    mut size_of: impl FnMut(&LayerSource) -> Option<Vec2>,
) -> Option<astrocore_math::Box2> {
    let mut bounds: Option<astrocore_math::Box2> = None;
    for layer in sprite.resolved_layers() {
        let Some(size) = size_of(&layer.source) else {
            continue;
        };
        let size = astrocore_math::Vec2::new(size.x * layer.scale.x, size.y * layer.scale.y);
        let center = layer.offset - sprite.offset;
        let rect = astrocore_math::Box2::centered(center, size);
        bounds = Some(match bounds {
            Some(old) => old.union(&rect),
            None => rect,
        });
    }
    bounds
}

/// Значки строятся под изображениями сущностей и стоят ровно на экране.
#[allow(clippy::too_many_arguments)]
pub(crate) fn sync_world_icons(
    mut commands: Commands,
    game: Res<Game>,
    eye: Res<Eye>,
    views: Res<Views>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    shown: Query<(&Transform, Option<&Children>), Without<IconsRoot>>,
    mut roots: Query<(&mut IconsRoot, &mut Transform)>,
) {
    let Some(resources) = resources else {
        return;
    };
    let world = &game.0;
    let camera = Quat::from_rotation_z(eye.camera_rotation().0);
    for (entity, view) in views.iter() {
        let Ok((view_transform, children)) = shown.get(view) else {
            continue;
        };
        let icons = world.get::<WorldIcons>(entity);
        let root = children
            .into_iter()
            .flatten()
            .copied()
            .find(|child| roots.contains(*child));
        let Some(icons) = icons.filter(|icons| !icons.0.is_empty()) else {
            if let Some(root) = root {
                commands.entity(root).despawn();
            }
            continue;
        };
        let changed = world
            .get_entity(entity)
            .ok()
            .and_then(|e| e.get_change_ticks::<WorldIcons>())
            .map_or(Tick::new(0), |t| t.changed);
        // Узел стоит ровно на экране: поворот изображения снимается, камеры — добавляется.
        let upright = Transform::from_xyz(0.0, 0.0, ICON_DEPTH)
            .with_rotation(view_transform.rotation.inverse() * camera);
        let root = match root {
            Some(root) => {
                let Ok((mut state, mut place)) = roots.get_mut(root) else {
                    continue;
                };
                if *place != upright {
                    *place = upright;
                }
                if state.built == changed {
                    continue;
                }
                state.built = changed;
                commands.entity(root).despawn_related::<Children>();
                root
            }
            None => commands
                .spawn((
                    ChildOf(view),
                    IconsRoot { built: changed },
                    upright,
                    Visibility::Inherited,
                ))
                .id(),
        };
        for (order, icon) in icons.0.iter().enumerate() {
            let (image, atlas, size) = match &icon.source {
                LayerSource::Rsi { rsi, state } => {
                    let Some(texture) =
                        textures.state(&resources.0, &mut images, &mut layouts, rsi, state)
                    else {
                        continue;
                    };
                    let index = texture.state.sheet_index(0, 0);
                    (
                        texture.image.clone(),
                        Some(TextureAtlas {
                            layout: texture.layout.clone(),
                            index,
                        }),
                        texture.size,
                    )
                }
                LayerSource::Texture(path) => {
                    let Some((image, size)) = textures.single(&resources.0, &mut images, path)
                    else {
                        continue;
                    };
                    (image, None, size)
                }
            };
            let sprite = Sprite {
                image,
                texture_atlas: atlas,
                custom_size: Some(size),
                ..default()
            };
            let center = icon.position + size / 2.0;
            let place = Transform::from_xyz(center.x, center.y, order as f32 * 1e-3);
            if icon.unshaded {
                commands.spawn((
                    ChildOf(root),
                    sprite.clone(),
                    place,
                    RenderLayers::layer(UNSHADED_LAYER),
                ));
            }
            commands.spawn((ChildOf(root), sprite, place));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sprite::SpriteLayer;

    #[test]
    fn local_bounds_join_layers_without_the_sprite_offset() {
        let sprite = GameSprite {
            sprite: Some("Mobs/a.rsi".into()),
            offset: astrocore_math::Vec2::new(0.0, 0.5),
            layers: vec![
                SpriteLayer {
                    state: Some("body".into()),
                    ..SpriteLayer::default()
                },
                SpriteLayer {
                    state: Some("hat".into()),
                    offset: astrocore_math::Vec2::new(0.0, 0.5),
                    ..SpriteLayer::default()
                },
            ],
            ..GameSprite::default()
        };
        let bounds = sprite_local_bounds(&sprite, |_| Some(Vec2::ONE)).unwrap();
        assert_eq!(bounds, astrocore_math::Box2(-0.5, -0.5, 0.5, 1.0));
        assert_eq!(sprite_local_bounds(&sprite, |_| None), None);
    }
}
