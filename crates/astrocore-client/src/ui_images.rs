//! Картинки в окнах (ADR-0025): узел окна с [`UiTexture`] получает картинку состояния
//! набора RSI (нужное направление, первый кадр) или отдельной текстуры (`TextureRect` с
//! `SpriteSpecifier` Robust); узел с [`UiSpriteView`] показывает спрайт сущности мира
//! игры слоями друг на друге с их цветами (`SpriteView` Robust) и перестраивается, когда
//! слои спрайта меняются.
//!
//! Отличия от Robust: вид спрайта не учитывает сдвиг, масштаб и поворот слоёв — слои
//! растянуты на весь узел; анимация не идёт (первый кадр).

use bevy::prelude::*;

use crate::sprite::{LayerSource, ResolvedLayer, Sprite as GameSprite, texture_path};
use crate::textures::Textures;
use crate::{Game, GameResources};

/// Картинка в узле окна.
#[derive(Component, Debug, Clone, PartialEq, Eq)]
pub enum UiTexture {
    /// Состояние набора RSI: путь набора от каталога ресурсов, имя состояния, направление
    /// (юг 0, север 1, восток 2, запад 3).
    Rsi {
        rsi: String,
        state: String,
        direction: u8,
    },
    /// Отдельная картинка: путь от каталога ресурсов.
    Path(String),
}

impl UiTexture {
    /// Состояние набора по пути из данных SS14 (`/Textures/...rsi` или путь от `Textures`).
    pub fn rsi(rsi: &str, state: &str) -> Self {
        Self::Rsi {
            rsi: texture_path(rsi),
            state: state.to_owned(),
            direction: 0,
        }
    }

    /// Отдельная картинка по пути из данных SS14.
    pub fn path(path: &str) -> Self {
        Self::Path(texture_path(path))
    }
}

/// Вид спрайта сущности мира игры в узле окна (`SpriteView`).
#[derive(Component, Debug, Clone, PartialEq)]
pub struct UiSpriteView {
    pub entity: bevy_ecs::entity::Entity,
    /// Направление набора RSI: юг 0, север 1, восток 2, запад 3.
    pub direction: u8,
}

/// Слои, по которым построен вид спрайта.
#[derive(Component, Debug, Clone, PartialEq)]
pub(crate) struct SpriteViewBuilt(Vec<ResolvedLayer>);

/// Слой вида спрайта.
#[derive(Component)]
pub(crate) struct SpriteViewLayer;

/// Картинка источника слоя или текстуры: изображение и, у набора RSI, кадр в сетке.
fn image_node(
    resources: &GameResources,
    textures: &mut Textures,
    images: &mut Assets<Image>,
    layouts: &mut Assets<TextureAtlasLayout>,
    source: &LayerSource,
    direction: u8,
) -> Option<ImageNode> {
    match source {
        LayerSource::Rsi { rsi, state } => {
            let texture = textures.state(&resources.0, images, layouts, rsi, state)?;
            let index = texture.state.sheet_index(usize::from(direction), 0);
            Some(ImageNode::from_atlas_image(
                texture.image.clone(),
                TextureAtlas {
                    layout: texture.layout.clone(),
                    index,
                },
            ))
        }
        LayerSource::Texture(path) => {
            let (image, _) = textures.single(&resources.0, images, path)?;
            Some(ImageNode::new(image))
        }
    }
}

/// Узлы с [`UiTexture`] получают картинку.
pub(crate) fn resolve_ui_textures(
    mut commands: Commands,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    nodes: Query<(Entity, &UiTexture), Changed<UiTexture>>,
) {
    let Some(resources) = resources else {
        return;
    };
    for (entity, texture) in &nodes {
        let (source, direction) = match texture {
            UiTexture::Rsi {
                rsi,
                state,
                direction,
            } => (
                LayerSource::Rsi {
                    rsi: rsi.clone(),
                    state: state.clone(),
                },
                *direction,
            ),
            UiTexture::Path(path) => (LayerSource::Texture(path.clone()), 0),
        };
        if let Some(node) = image_node(
            &resources,
            &mut textures,
            &mut images,
            &mut layouts,
            &source,
            direction,
        ) {
            commands.entity(entity).insert(node);
        }
    }
}

/// Узлы с [`UiSpriteView`] показывают слои спрайта сущности; при смене слоёв —
/// перестраиваются.
#[allow(clippy::too_many_arguments)]
pub(crate) fn build_sprite_views(
    mut commands: Commands,
    game: Res<Game>,
    resources: Option<Res<GameResources>>,
    mut textures: ResMut<Textures>,
    mut images: ResMut<Assets<Image>>,
    mut layouts: ResMut<Assets<TextureAtlasLayout>>,
    views: Query<(
        Entity,
        &UiSpriteView,
        Option<&SpriteViewBuilt>,
        Option<&Children>,
    )>,
    layers: Query<(), With<SpriteViewLayer>>,
) {
    let Some(resources) = resources else {
        return;
    };
    for (entity, view, built, children) in &views {
        let wanted = game
            .0
            .get::<GameSprite>(view.entity)
            .map(GameSprite::resolved_layers)
            .unwrap_or_default();
        if built.is_some_and(|b| b.0 == wanted) {
            continue;
        }
        for child in children.into_iter().flatten() {
            if layers.get(*child).is_ok() {
                commands.entity(*child).despawn();
            }
        }
        for layer in &wanted {
            let direction = layer.direction.unwrap_or(view.direction);
            let Some(mut node) = image_node(
                &resources,
                &mut textures,
                &mut images,
                &mut layouts,
                &layer.source,
                direction,
            ) else {
                continue;
            };
            let c = layer.color;
            node.color = Color::srgba(c.r, c.g, c.b, c.a);
            commands.spawn((
                ChildOf(entity),
                SpriteViewLayer,
                Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                node,
            ));
        }
        commands.entity(entity).insert(SpriteViewBuilt(wanted));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn data_paths_lose_the_leading_slash() {
        assert_eq!(
            UiTexture::path("/Textures/Interface/NavMap/beveled_circle.png"),
            UiTexture::Path("Textures/Interface/NavMap/beveled_circle.png".into())
        );
        assert_eq!(
            UiTexture::rsi("Objects/Specific/Chemistry/pills.rsi", "pill1"),
            UiTexture::Rsi {
                rsi: "Textures/Objects/Specific/Chemistry/pills.rsi".into(),
                state: "pill1".into(),
                direction: 0,
            }
        );
    }
}
