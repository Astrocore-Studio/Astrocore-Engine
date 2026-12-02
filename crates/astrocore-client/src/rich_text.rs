//! Размеченный текст в интерфейсе (ADR-0027): узел с [`RichText`] показывает строку
//! разметки кусками текста `bevy_ui`, у каждого куска свой шрифт, размер и цвет. Образец —
//! `RichTextLabel`, `RichTextEntry.ProcessNode`, `MarkupTagManager` и теги
//! `Robust.Client/UserInterface/RichText/*` Robust @ 1afd692.
//!
//! - `tags` — обработчики тегов по имени и встроенные теги Robust;
//! - `build` — разбивка разметки на куски и построение узлов.
//!
//! Как в Robust: разметка разбирается терпимо; неизвестный тег не действует, текст внутри
//! показывается; закрывающий тег снимает верх стека своего обработчика, не сверяя, кто его
//! положил; `[head]` без числа ничего не кладёт, но закрытие снимает.
//!
//! Отличие: размеры в разметке — пункты Robust (обычный текст — 12), в пиксели они
//! переводятся в отношении размера узла к 12; нижнее значение стека не снимается (в Robust
//! лишнее закрытие — исключение). Шрифт ищется по идентификатору в [`UiStyle`](crate::UiStyle),
//! неизвестный — основной.
//! Нет пока: ссылки на команды (`cmdlink`), встроенные элементы (`TryCreateControl`).

mod build;
mod tags;

use bevy::prelude::*;

pub use build::{RichText, TextPiece, markup_pieces};
pub use tags::{FontSpec, MarkupContext, MarkupTagHandler, MarkupTags};

pub(crate) fn build(app: &mut App) {
    app.init_resource::<MarkupTags>()
        .add_systems(Update, build::build_rich_text);
}
