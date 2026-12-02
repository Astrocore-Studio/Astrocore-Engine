//! Разметка текста (ADR-0027): разбор строки вида `обычный [color=red]красный[/color] текст`
//! в узлы — текст и теги с параметром и атрибутами. Образец — `FormattedMessage.MarkupParser`,
//! `MarkupNode`, `MarkupParameter`, `FormattedMessage.ToString` Robust @ 1afd692.
//!
//! Как в Robust: строгий разбор останавливается на первом месте, которое не текст и не тег
//! (одиночная обратная косая черта), и молча отбрасывает остаток; незакрытый тег — ошибка.
//! Терпимый разбор при ошибке строгого читает неразобранные знаки как текст. Параметр тега —
//! строка в кавычках, цвет (имя или `#шестнадцатеричный`; неизвестный — чёрный) или целое.

use std::collections::BTreeMap;

use astrocore_math::Color;

/// Параметр тега (`MarkupParameter`).
#[derive(Debug, Clone, PartialEq, Default)]
pub enum MarkupParameter {
    #[default]
    None,
    String(String),
    Long(i64),
    Color(Color),
}

/// Узел разметки (`MarkupNode`): текст (без имени) или тег.
#[derive(Debug, Clone, PartialEq)]
pub struct MarkupNode {
    /// Имя тега; у текста — `None`.
    pub name: Option<String>,
    /// У текста — сам текст строкой.
    pub value: MarkupParameter,
    pub attributes: BTreeMap<String, MarkupParameter>,
    /// Закрывающий тег.
    pub closing: bool,
}

impl MarkupNode {
    /// Узел текста.
    pub fn text(text: &str) -> Self {
        Self {
            name: None,
            value: MarkupParameter::String(text.to_owned()),
            attributes: BTreeMap::new(),
            closing: false,
        }
    }

    fn tag(
        name: &str,
        value: MarkupParameter,
        attributes: BTreeMap<String, MarkupParameter>,
    ) -> Self {
        Self {
            name: Some(name.to_owned()),
            value,
            attributes,
            closing: false,
        }
    }

    fn closing(name: &str) -> Self {
        Self {
            name: Some(name.to_owned()),
            value: MarkupParameter::None,
            attributes: BTreeMap::new(),
            closing: true,
        }
    }

    /// Текст узла-текста.
    pub fn text_value(&self) -> Option<&str> {
        match (&self.name, &self.value) {
            (None, MarkupParameter::String(text)) => Some(text),
            _ => None,
        }
    }
}

/// Ошибка строгого разбора: место (в знаках) и что ожидалось.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkupError {
    pub position: usize,
    pub expected: &'static str,
}

struct Cursor<'a> {
    chars: &'a [char],
    pos: usize,
}

fn reserved(c: char) -> bool {
    matches!(c, '\\' | '[' | ']' | '/')
}

impl Cursor<'_> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn skip_whitespace(&mut self) {
        while self.peek().is_some_and(char::is_whitespace) {
            self.pos += 1;
        }
    }

    fn error<T>(&self, expected: &'static str) -> Result<T, MarkupError> {
        Err(MarkupError {
            position: self.pos,
            expected,
        })
    }

    /// Текст: экранированные `\\ \[ \] \/` и любые знаки, кроме `[` и `\`. `None` — ни
    /// одного знака.
    fn text(&mut self) -> Option<String> {
        let mut out = String::new();
        loop {
            match self.peek() {
                Some('\\') if self.peek_at(1).is_some_and(reserved) => {
                    out.push(self.peek_at(1).unwrap_or('\\'));
                    self.pos += 2;
                }
                Some(c) if c != '[' && c != '\\' => {
                    out.push(c);
                    self.pos += 1;
                }
                _ => break,
            }
        }
        (!out.is_empty()).then_some(out)
    }

    /// Имя: буква, затем буквы и цифры.
    fn identifier(&mut self) -> Option<String> {
        let first = self.peek().filter(|c| c.is_alphabetic())?;
        let mut out = String::from(first);
        self.pos += 1;
        while let Some(c) = self.peek().filter(|c| c.is_alphanumeric()) {
            out.push(c);
            self.pos += 1;
        }
        Some(out)
    }

    /// Значение после `=`: строка в кавычках, цвет или целое.
    fn parameter(&mut self) -> Result<MarkupParameter, MarkupError> {
        self.skip_whitespace();
        match self.peek() {
            Some('"') => {
                self.pos += 1;
                let mut out = String::new();
                loop {
                    match self.peek() {
                        Some('\\')
                            if self
                                .peek_at(1)
                                .is_some_and(|c| matches!(c, '\\' | '[' | ']' | '"' | '/')) =>
                        {
                            out.push(self.peek_at(1).unwrap_or('\\'));
                            self.pos += 2;
                        }
                        Some('"') => {
                            self.pos += 1;
                            return Ok(MarkupParameter::String(out));
                        }
                        Some(c) => {
                            out.push(c);
                            self.pos += 1;
                        }
                        None => return self.error("\""),
                    }
                }
            }
            Some(c) if c == '#' || c.is_alphabetic() => {
                let mut out = String::from(c);
                self.pos += 1;
                while let Some(c) = self
                    .peek()
                    .filter(|c| c.is_ascii_alphanumeric() || *c == '#')
                {
                    out.push(c);
                    self.pos += 1;
                }
                Ok(MarkupParameter::Color(create_color(&out)))
            }
            Some(c) if c.is_ascii_digit() || c == '-' || c == '+' => {
                let start = self.pos;
                self.pos += 1;
                while self.peek().is_some_and(|c| c.is_ascii_digit()) {
                    self.pos += 1;
                }
                let text: String = self.chars[start..self.pos].iter().collect();
                match text.parse::<i64>() {
                    Ok(value) => Ok(MarkupParameter::Long(value)),
                    Err(_) => {
                        self.pos = start;
                        self.error("число")
                    }
                }
            }
            _ => self.error("значение"),
        }
    }

    /// Пара «имя[=значение]» с пробелами вокруг. `Ok(None)` — имени нет, ничего не съедено.
    fn key_value(&mut self) -> Result<Option<(String, MarkupParameter)>, MarkupError> {
        let start = self.pos;
        self.skip_whitespace();
        let Some(name) = self.identifier() else {
            if self.pos == start {
                return Ok(None);
            }
            return self.error("имя");
        };
        self.skip_whitespace();
        let value = if self.peek() == Some('=') {
            self.pos += 1;
            self.parameter()?
        } else {
            MarkupParameter::None
        };
        self.skip_whitespace();
        Ok(Some((name, value)))
    }

    /// Тег после `[`: закрывающий или открывающий (сам закрывающийся — ещё и закрытие).
    fn tag(&mut self) -> Result<Vec<MarkupNode>, MarkupError> {
        if self.peek() == Some('/') {
            self.pos += 1;
            self.skip_whitespace();
            let Some(name) = self.identifier() else {
                return self.error("имя");
            };
            self.skip_whitespace();
            if self.peek() != Some(']') {
                return self.error("]");
            }
            self.pos += 1;
            return Ok(vec![MarkupNode::closing(&name)]);
        }
        let Some((name, value)) = self.key_value()? else {
            return self.error("имя");
        };
        let mut attributes = BTreeMap::new();
        while let Some((key, value)) = self.key_value()? {
            attributes.entry(key).or_insert(value);
        }
        let closing = match self.peek() {
            Some('/') => {
                self.pos += 1;
                self.skip_whitespace();
                if self.peek() != Some(']') {
                    return self.error("]");
                }
                self.pos += 1;
                true
            }
            Some(']') => {
                self.pos += 1;
                false
            }
            _ => return self.error("]"),
        };
        let mut nodes = vec![MarkupNode::tag(&name, value, attributes)];
        if closing {
            nodes.push(MarkupNode::closing(&name));
        }
        Ok(nodes)
    }
}

/// Цвет параметра (`CreateColor`): имя, затем шестнадцатеричный, иначе чёрный.
fn create_color(text: &str) -> Color {
    Color::from_name(text)
        .or_else(|| Color::from_hex(text))
        .unwrap_or(Color::BLACK)
}

/// Строгий разбор (`TryParse`).
pub fn parse_markup(input: &str) -> Result<Vec<MarkupNode>, MarkupError> {
    let chars: Vec<char> = input.chars().collect();
    let mut cursor = Cursor {
        chars: &chars,
        pos: 0,
    };
    let mut nodes = Vec::new();
    loop {
        if let Some(text) = cursor.text() {
            nodes.push(MarkupNode::text(&text));
        } else if cursor.peek() == Some('[') {
            cursor.pos += 1;
            nodes.extend(cursor.tag()?);
        } else {
            // Как в Robust: остаток после неразбираемого места отбрасывается.
            return Ok(nodes);
        }
    }
}

/// Терпимый разбор (`ParsePermissive`): при ошибке строгого — неразобранные знаки текстом.
pub fn parse_markup_permissive(input: &str) -> Vec<MarkupNode> {
    if let Ok(nodes) = parse_markup(input) {
        return nodes;
    }
    let chars: Vec<char> = input.chars().collect();
    let mut cursor = Cursor {
        chars: &chars,
        pos: 0,
    };
    let mut nodes = Vec::new();
    while cursor.peek().is_some() {
        if let Some(text) = cursor.text() {
            nodes.push(MarkupNode::text(&text));
            continue;
        }
        if cursor.peek() == Some('[') {
            let start = cursor.pos;
            cursor.pos += 1;
            match cursor.tag() {
                Ok(tag) => {
                    nodes.extend(tag);
                    continue;
                }
                Err(_) => cursor.pos = start,
            }
        }
        if let Some(c) = cursor.peek() {
            nodes.push(MarkupNode::text(&c.to_string()));
            cursor.pos += 1;
        }
    }
    nodes
}

/// Текст без тегов (`FormattedMessage.ToString`).
pub fn plain_text(nodes: &[MarkupNode]) -> String {
    nodes.iter().filter_map(MarkupNode::text_value).collect()
}

/// Убрать разметку терпимо (`RemoveMarkupPermissive`).
pub fn remove_markup(input: &str) -> String {
    plain_text(&parse_markup_permissive(input))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tags_parameters_and_escapes() {
        let nodes =
            parse_markup(r#"a [color=#ff0000]b\[c[/color] [font="Noto" size=12/]"#).unwrap();
        assert_eq!(nodes[0], MarkupNode::text("a "));
        assert_eq!(nodes[1].name.as_deref(), Some("color"));
        assert_eq!(
            nodes[1].value,
            MarkupParameter::Color(Color::from_hex("#ff0000").unwrap())
        );
        assert_eq!(nodes[2], MarkupNode::text("b[c"));
        assert!(nodes[3].closing);
        let font = &nodes[5];
        assert_eq!(font.value, MarkupParameter::String("Noto".into()));
        assert_eq!(font.attributes["size"], MarkupParameter::Long(12));
        assert!(nodes[6].closing, "сам закрывающийся тег даёт и закрытие");
        assert_eq!(
            remove_markup("[bold]Жирный[/bold] и [color=red]красный[/color]"),
            "Жирный и красный"
        );
    }

    #[test]
    fn strict_drops_after_a_lone_backslash_and_permissive_keeps_broken_tags() {
        assert_eq!(plain_text(&parse_markup(r"ab\x").unwrap()), "ab");
        assert!(parse_markup("a [b").is_err());
        assert_eq!(remove_markup("a [b"), "a [b");
        assert_eq!(
            parse_markup("[color=nosuchcolor]x[/color]").unwrap()[0].value,
            MarkupParameter::Color(Color::BLACK)
        );
    }
}
