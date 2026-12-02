//! Обработчики тегов разметки (`IMarkupTagHandler`, `MarkupTagManager`) и встроенные теги
//! движка: `color`, `bold`, `italic`, `bolditalic`, `font`, `head`, `bullet`.

use std::collections::HashMap;
use std::sync::Arc;

use astrocore_loc::{MarkupNode, MarkupParameter};
use astrocore_math::Color;
use bevy::prelude::Resource;

/// Размер обычного текста в пунктах (`FontTag.DefaultSize`).
pub const DEFAULT_FONT_SIZE: i64 = 12;
/// Основной шрифт (`FontTag.DefaultFont`).
pub const DEFAULT_FONT: &str = "Default";
const BOLD_FONT: &str = "DefaultBold";
const ITALIC_FONT: &str = "DefaultItalic";
const BOLD_ITALIC_FONT: &str = "DefaultBoldItalic";
/// Цвет `[color]` без цвета (`ColorTag.DefaultColor`).
const DEFAULT_TAG_COLOR: Color = Color::rgba(200.0 / 255.0, 200.0 / 255.0, 200.0 / 255.0, 1.0);

/// Шрифт куска текста: идентификатор шрифта и размер в пунктах.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FontSpec {
    pub id: String,
    pub size: i64,
}

/// Состояние рисования разметки (`MarkupDrawingContext`): стеки цвета и шрифта.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkupContext {
    pub colors: Vec<Color>,
    pub fonts: Vec<FontSpec>,
}

impl MarkupContext {
    /// Начальное состояние: основной шрифт обычного размера и цвет узла.
    pub fn new(color: Color) -> Self {
        Self {
            colors: vec![color],
            fonts: vec![FontSpec {
                id: DEFAULT_FONT.to_owned(),
                size: DEFAULT_FONT_SIZE,
            }],
        }
    }

    pub fn color(&self) -> Color {
        self.colors.last().copied().unwrap_or(Color::WHITE)
    }

    pub fn font(&self) -> &FontSpec {
        &self.fonts[self.fonts.len() - 1]
    }

    /// Снять цвет; нижний не снимается.
    pub fn pop_color(&mut self) {
        if self.colors.len() > 1 {
            self.colors.pop();
        }
    }

    /// Снять шрифт; нижний не снимается.
    pub fn pop_font(&mut self) {
        if self.fonts.len() > 1 {
            self.fonts.pop();
        }
    }

    /// Шрифт тега (`FontTag.CreateFont`): размер — прежний или из атрибута `size`.
    pub fn create_font(&self, node: &MarkupNode, id: &str) -> FontSpec {
        let mut size = self.font().size;
        if let Some(MarkupParameter::Long(value)) = node.attributes.get("size") {
            size = *value;
        }
        FontSpec {
            id: id.to_owned(),
            size,
        }
    }
}

/// Обработчик тега разметки (`IMarkupTagHandler`).
pub trait MarkupTagHandler: Send + Sync {
    /// Открывающий тег: изменить состояние.
    fn push(&self, _node: &MarkupNode, _context: &mut MarkupContext) {}
    /// Закрывающий тег: вернуть состояние.
    fn pop(&self, _node: &MarkupNode, _context: &mut MarkupContext) {}
    /// Текст перед содержимым тега.
    fn text_before(&self, _node: &MarkupNode) -> String {
        String::new()
    }
    /// Текст после содержимого тега.
    fn text_after(&self, _node: &MarkupNode) -> String {
        String::new()
    }
}

/// Обработчики тегов по имени (`MarkupTagManager`). Игра добавляет свои теги.
#[derive(Resource, Clone)]
pub struct MarkupTags(HashMap<String, Arc<dyn MarkupTagHandler>>);

impl MarkupTags {
    pub fn register(&mut self, name: &str, handler: impl MarkupTagHandler + 'static) {
        self.0.insert(name.to_owned(), Arc::new(handler));
    }

    pub fn get(&self, name: &str) -> Option<&dyn MarkupTagHandler> {
        self.0.get(name).map(|handler| &**handler)
    }
}

impl Default for MarkupTags {
    fn default() -> Self {
        let mut tags = Self(HashMap::new());
        tags.register("color", ColorTag);
        // Как в Robust: список открытых тегов в состоянии не ведётся, поэтому `bold` внутри
        // `italic` и наоборот дают свой шрифт, а не жирный курсив.
        tags.register("bold", FontTag(Some(BOLD_FONT)));
        tags.register("italic", FontTag(Some(ITALIC_FONT)));
        tags.register("bolditalic", FontTag(Some(BOLD_ITALIC_FONT)));
        tags.register("font", FontTag(None));
        tags.register("head", HeadingTag);
        tags.register("bullet", BulletTag);
        tags
    }
}

/// `[color=...]` (`ColorTag`).
struct ColorTag;

impl MarkupTagHandler for ColorTag {
    fn push(&self, node: &MarkupNode, context: &mut MarkupContext) {
        let color = match node.value {
            MarkupParameter::Color(color) => color,
            _ => DEFAULT_TAG_COLOR,
        };
        context.colors.push(color);
    }

    fn pop(&self, _node: &MarkupNode, context: &mut MarkupContext) {
        context.pop_color();
    }
}

/// Тег шрифта: заданного (`BoldTag`, `ItalicTag`, `BoldItalicTag`) или из параметра
/// (`FontTag`, без параметра — основной).
pub struct FontTag(pub Option<&'static str>);

impl MarkupTagHandler for FontTag {
    fn push(&self, node: &MarkupNode, context: &mut MarkupContext) {
        let id = match (self.0, &node.value) {
            (Some(id), _) => id,
            (None, MarkupParameter::String(id)) => id.as_str(),
            (None, _) => DEFAULT_FONT,
        };
        let font = context.create_font(node, id);
        context.fonts.push(font);
    }

    fn pop(&self, _node: &MarkupNode, context: &mut MarkupContext) {
        context.pop_font();
    }
}

/// `[head=1..3]` (`HeadingTag`): жирный, размер `ceil(12·2/√уровня)`.
struct HeadingTag;

impl MarkupTagHandler for HeadingTag {
    fn push(&self, node: &MarkupNode, context: &mut MarkupContext) {
        let MarkupParameter::Long(level) = node.value else {
            return;
        };
        let level = level.clamp(1, 3) as f64;
        let size = (DEFAULT_FONT_SIZE as f64 * 2.0 / level.sqrt()).ceil() as i64;
        context.fonts.push(FontSpec {
            id: BOLD_FONT.to_owned(),
            size,
        });
    }

    fn pop(&self, _node: &MarkupNode, context: &mut MarkupContext) {
        context.pop_font();
    }
}

/// `[bullet/]` (`BulletTag`): точка перед содержимым.
struct BulletTag;

impl MarkupTagHandler for BulletTag {
    fn text_before(&self, _node: &MarkupNode) -> String {
        " · ".to_owned()
    }
}
