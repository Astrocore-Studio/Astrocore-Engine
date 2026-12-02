//! Картинки в окнах (ADR-0025): узел окна с [`UiTexture`] получает картинку состояния
//! набора RSI (нужное направление, первый кадр), отдельной текстуры или значок прототипа
//! сущности (`TextureRect` с `SpriteSpecifier` Robust; значок прототипа —
//! `SpriteSystem.GetPrototypeIcon` @ 1afd692: компонент `Icon`, иначе первый слой спрайта
//! прототипа); узел с [`UiSpriteView`] показывает спрайт сущности мира
//! игры слоями друг на друге с их цветами (`SpriteView` Robust) и перестраивается, когда
//! слои спрайта меняются.
//!
//! Вид спрайта с масштабом ([`UiSpriteView::pixels_per_tile`], `SpriteView.Scale` при
//! `StretchMode.None`) ставит слои их размером и сдвигом от середины узла; без масштаба слои
//! растянуты на весь узел.
//!
//! Отличия от Robust: поворот слоёв не учитывается; анимация не идёт (первый кадр).

use bevy::prelude::*;

use astrocore_prototypes::Prototypes;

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
    /// Значок прототипа сущности (`SpriteSpecifier.EntityPrototype`).
    Prototype(String),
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

    /// Значок прототипа сущности.
    pub fn prototype(id: &str) -> Self {
        Self::Prototype(id.to_owned())
    }
}

/// Значок прототипа сущности (`GetPrototypeIcon`): состояние из компонента `Icon`, иначе
/// первый видимый слой спрайта прототипа и его направление.
pub fn prototype_icon(prototypes: &Prototypes, id: &str) -> Option<(LayerSource, u8)> {
    let proto = prototypes.entity(id)?;
    if let Some(icon) = proto.component("Icon") {
        let rsi = icon.node.get("sprite")?.as_str()?;
        let state = icon.node.get("state")?.as_str()?;
        return Some((
            LayerSource::Rsi {
                rsi: texture_path(rsi),
                state: state.to_owned(),
            },
            0,
        ));
    }
    let sprite: GameSprite = astrocore_data::from_node(&proto.component("Sprite")?.node).ok()?;
    let layer = sprite.resolved_layers().into_iter().next()?;
    Some((layer.source, layer.direction.unwrap_or(0)))
}

/// Вид спрайта сущности мира игры в узле окна (`SpriteView`).
#[derive(Component, Debug, Clone, PartialEq)]
pub struct UiSpriteView {
    pub entity: bevy_ecs::entity::Entity,
    /// Направление набора RSI: юг 0, север 1, восток 2, запад 3.
    pub direction: u8,
    /// Пикселей узла на тайл: слои своего размера и со сдвигом от середины; `None` — слои
    /// растянуты на весь узел.
    pub pixels_per_tile: Option<f32>,
}

impl UiSpriteView {
    /// Вид, растянутый на узел, направление «юг».
    pub fn new(entity: bevy_ecs::entity::Entity) -> Self {
        Self {
            entity,
            direction: 0,
            pixels_per_tile: None,
        }
    }
}

/// Слои, по которым построен вид спрайта.
#[derive(Component, Debug, Clone, PartialEq)]
pub(crate) struct SpriteViewBuilt(Vec<ResolvedLayer>);

/// Слой вида спрайта.
#[derive(Component)]
pub(crate) struct SpriteViewLayer;

/// Картинка источника слоя или текстуры: изображение и, у набора RSI, кадр в сетке
/// (первый кадр нужного направления).
pub fn image_node(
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
    game: Res<Game>,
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
            UiTexture::Prototype(id) => {
                let Some(icon) = game
                    .0
                    .get_resource::<Prototypes>()
                    .and_then(|prototypes| prototype_icon(prototypes, id))
                else {
                    continue;
                };
                icon
            }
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

/// Место слоя в узле с масштабом: размер в пикселях и левый верхний угол от середины узла.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct LayerPlace {
    pub size: Vec2,
    pub corner: Vec2,
}

/// Слой размером `size` тайлов с масштабом и сдвигом (ось Y мира — вверх, узла — вниз).
pub(crate) fn layer_place(
    size: Vec2,
    scale: astrocore_math::Vec2,
    offset: astrocore_math::Vec2,
    pixels_per_tile: f32,
) -> LayerPlace {
    let size = Vec2::new(size.x * scale.x, size.y * scale.y) * pixels_per_tile;
    let center = Vec2::new(offset.x, -offset.y) * pixels_per_tile;
    LayerPlace {
        size,
        corner: center - size / 2.0,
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
            let place = match view.pixels_per_tile {
                None => Node {
                    position_type: PositionType::Absolute,
                    width: Val::Percent(100.0),
                    height: Val::Percent(100.0),
                    ..default()
                },
                Some(ppt) => {
                    let Some(size) = crate::world_icons::source_size(
                        &resources,
                        &mut textures,
                        &mut images,
                        &mut layouts,
                        &layer.source,
                    ) else {
                        continue;
                    };
                    let place = layer_place(size, layer.scale, layer.offset, ppt);
                    Node {
                        position_type: PositionType::Absolute,
                        left: Val::Percent(50.0),
                        top: Val::Percent(50.0),
                        width: Val::Px(place.size.x),
                        height: Val::Px(place.size.y),
                        margin: UiRect {
                            left: Val::Px(place.corner.x),
                            top: Val::Px(place.corner.y),
                            ..default()
                        },
                        ..default()
                    }
                }
            };
            commands.spawn((ChildOf(entity), SpriteViewLayer, place, node));
        }
        commands.entity(entity).insert(SpriteViewBuilt(wanted));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const PROTOTYPES: &str = r#"
- type: entity
  id: WithIcon
  components:
  - type: Icon
    sprite: Objects/Misc/a.rsi
    state: icon
  - type: Sprite
    sprite: Objects/Misc/b.rsi
    state: base
- type: entity
  id: Layered
  components:
  - type: Sprite
    sprite: Objects/Misc/c.rsi
    layers:
    - state: hidden
      visible: false
    - texture: /Textures/Misc/d.png
    - state: top
- type: entity
  id: Bare
"#;

    #[test]
    fn prototype_icon_prefers_icon_then_first_visible_layer() {
        use astrocore_data::DataFormat;
        use astrocore_ecs::ComponentRegistry;
        use astrocore_prototypes::LoadReport;
        let mut prototypes = Prototypes::default();
        let mut report = LoadReport::default();
        prototypes.load_str("test.yml", DataFormat::Yaml, PROTOTYPES, &mut report);
        prototypes.resolve(&ComponentRegistry::default(), &mut report);
        assert_eq!(report.errors, []);
        assert_eq!(
            prototype_icon(&prototypes, "WithIcon"),
            Some((
                LayerSource::Rsi {
                    rsi: "Textures/Objects/Misc/a.rsi".into(),
                    state: "icon".into(),
                },
                0
            ))
        );
        assert_eq!(
            prototype_icon(&prototypes, "Layered"),
            Some((LayerSource::Texture("Textures/Misc/d.png".into()), 0))
        );
        assert_eq!(prototype_icon(&prototypes, "Bare"), None);
        assert_eq!(prototype_icon(&prototypes, "Missing"), None);
    }

    #[test]
    fn scaled_layers_keep_their_size_and_offset() {
        // Цифра 8×8 пикселей (¼ тайла) со сдвигом (0,25; 0) в узле 64 пикселя на тайл.
        let place = layer_place(
            Vec2::splat(0.25),
            astrocore_math::Vec2::ONE,
            astrocore_math::Vec2::new(0.25, 0.125),
            64.0,
        );
        assert_eq!(place.size, Vec2::splat(16.0));
        assert_eq!(place.corner, Vec2::new(8.0, -16.0));
    }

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
