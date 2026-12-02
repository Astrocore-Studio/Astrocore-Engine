//! Разбивка разметки на куски (`RichTextEntry.ProcessNode`) и построение узлов текста.

use astrocore_loc::{MarkupNode, parse_markup_permissive};
use bevy::prelude::*;

use super::tags::{DEFAULT_FONT_SIZE, FontSpec, MarkupContext, MarkupTags};
use crate::windows::{TEXT, UiStyle};

/// Узел размеченного текста: строка разметки, размер обычного текста в пикселях, цвет.
/// Куски текста строятся заново, когда компонент меняется.
#[derive(Component, Debug, Clone, PartialEq)]
#[require(Text)]
pub struct RichText {
    pub markup: String,
    pub size: f32,
    pub color: Color,
}

impl RichText {
    pub fn new(markup: impl Into<String>, size: f32) -> Self {
        Self {
            markup: markup.into(),
            size,
            color: TEXT,
        }
    }

    pub fn with_color(mut self, color: Color) -> Self {
        self.color = color;
        self
    }
}

/// Кусок текста со своим шрифтом и цветом.
#[derive(Debug, Clone, PartialEq)]
pub struct TextPiece {
    pub text: String,
    pub font: FontSpec,
    pub color: astrocore_math::Color,
}

/// Куски текста разметки в порядке показа. Текст тегов (`TextBefore`/`TextAfter`)
/// получает состояние после своего тега.
pub fn markup_pieces(
    nodes: &[MarkupNode],
    tags: &MarkupTags,
    mut context: MarkupContext,
) -> Vec<TextPiece> {
    let mut pieces = Vec::new();
    for node in nodes {
        let text = match &node.name {
            None => node.text_value().unwrap_or_default().to_owned(),
            Some(name) => {
                let Some(handler) = tags.get(name) else {
                    continue;
                };
                if node.closing {
                    handler.pop(node, &mut context);
                    handler.text_after(node)
                } else {
                    handler.push(node, &mut context);
                    handler.text_before(node)
                }
            }
        };
        if text.is_empty() {
            continue;
        }
        pieces.push(TextPiece {
            text,
            font: context.font().clone(),
            color: context.color(),
        });
    }
    pieces
}

fn math_color(color: Color) -> astrocore_math::Color {
    let c = color.to_srgba();
    astrocore_math::Color::rgba(c.red, c.green, c.blue, c.alpha)
}

/// Куски текста строятся под узлом заново при изменении [`RichText`].
pub(crate) fn build_rich_text(
    mut commands: Commands,
    style: Res<UiStyle>,
    tags: Res<MarkupTags>,
    changed: Query<(Entity, &RichText), Changed<RichText>>,
) {
    for (entity, rich) in &changed {
        let nodes = parse_markup_permissive(&rich.markup);
        let pieces = markup_pieces(&nodes, &tags, MarkupContext::new(math_color(rich.color)));
        let scale = rich.size / DEFAULT_FONT_SIZE as f32;
        commands
            .entity(entity)
            .despawn_related::<Children>()
            .insert((
                Text::new(""),
                TextFont {
                    font: style.font.clone().into(),
                    font_size: rich.size.into(),
                    ..default()
                },
                TextColor(rich.color),
            ));
        for piece in pieces {
            let c = piece.color;
            commands.spawn((
                ChildOf(entity),
                TextSpan(piece.text),
                TextFont {
                    font: style.font_by_id(&piece.font.id).into(),
                    font_size: (piece.font.size as f32 * scale).into(),
                    ..default()
                },
                TextColor(Color::srgba(c.r, c.g, c.b, c.a)),
            ));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use astrocore_loc::parse_markup_permissive;

    fn pieces(markup: &str) -> Vec<TextPiece> {
        markup_pieces(
            &parse_markup_permissive(markup),
            &MarkupTags::default(),
            MarkupContext::new(astrocore_math::Color::WHITE),
        )
    }

    #[test]
    fn tags_change_font_and_color_until_closed() {
        let list = pieces("a[color=red][bold]b[/bold][/color][head=2]c[/head][bullet/]d[x]e[/x]");
        let texts: Vec<&str> = list.iter().map(|p| p.text.as_str()).collect();
        assert_eq!(texts, ["a", "b", "c", " · ", "d", "e"]);
        assert_eq!(list[1].font.id, "DefaultBold");
        assert_eq!(
            list[1].color,
            astrocore_math::Color::from_name("red").unwrap()
        );
        assert_eq!(
            list[2].font,
            FontSpec {
                id: "DefaultBold".into(),
                size: 17
            }
        );
        assert_eq!(list[2].color, astrocore_math::Color::WHITE);
        assert_eq!(list[4].font.id, "Default");
    }

    #[test]
    fn closing_pops_whatever_is_on_top_and_size_is_inherited() {
        // `[head]` без числа ничего не кладёт, а закрытие снимает шрифт `font`.
        let list = pieces("[font=\"X\" size=20][head]a[/head]b[bold]c[/bold][/font]");
        assert_eq!(
            list[0].font,
            FontSpec {
                id: "X".into(),
                size: 20
            }
        );
        assert_eq!(list[1].font.id, "Default");
        assert_eq!(list[2].font.size, 12);
    }
}
