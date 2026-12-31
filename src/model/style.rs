//! Style definitions for text and paragraphs.

use super::{Numbering, ParaHead};
use serde::Serialize;
use std::collections::BTreeMap;

/// Text formatting style.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct TextStyle {
    /// Bold text
    pub bold: bool,
    /// Italic text
    pub italic: bool,
    /// Underline
    pub underline: bool,
    /// Strikethrough
    pub strikethrough: bool,
    /// Superscript
    pub superscript: bool,
    /// Subscript
    pub subscript: bool,
    /// Font name
    pub font_name: Option<String>,
    /// Font size in points
    pub font_size: Option<f32>,
    /// Text color (RGB hex)
    pub color: Option<String>,
    /// Background/highlight color (RGB hex)
    pub background_color: Option<String>,
}

impl TextStyle {
    /// Creates a new empty text style.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a bold style.
    pub fn bold() -> Self {
        Self {
            bold: true,
            ..Default::default()
        }
    }

    /// Creates an italic style.
    pub fn italic() -> Self {
        Self {
            italic: true,
            ..Default::default()
        }
    }

    /// Returns true if this style has any formatting.
    pub fn has_formatting(&self) -> bool {
        self.bold
            || self.italic
            || self.underline
            || self.strikethrough
            || self.superscript
            || self.subscript
    }
}

/// Paragraph-level style.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
pub struct ParagraphStyle {
    /// Heading level (0 = normal paragraph, 1-6 = heading levels)
    pub heading_level: u8,
    /// Text alignment
    pub alignment: Alignment,
    /// List style
    pub list_style: Option<ListStyle>,
    /// Indentation level (for nested lists)
    pub indent_level: u8,
    /// Line spacing multiplier (1.0 = single, 1.5, 2.0, etc.)
    pub line_spacing: Option<f32>,
    /// Space before paragraph in points
    pub space_before: Option<f32>,
    /// Space after paragraph in points
    pub space_after: Option<f32>,
    /// The number or bullet the paragraph is shown with, when its shape gives it one. The
    /// parsers write it into the paragraph's text as it is shown ("1.", "가)", "●"), so a
    /// consumer reads the head with the paragraph and does not count.
    pub head: Option<ParaHead>,
}

impl ParagraphStyle {
    /// Creates a new default paragraph style.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a heading style with the specified level.
    pub fn heading(level: u8) -> Self {
        Self {
            heading_level: level.min(6),
            ..Default::default()
        }
    }

    /// Returns true if this is a heading.
    pub fn is_heading(&self) -> bool {
        self.heading_level > 0
    }

    /// Returns true if this is a list item.
    pub fn is_list_item(&self) -> bool {
        self.list_style.is_some()
    }
}

/// Text alignment options.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum Alignment {
    #[default]
    Left,
    Center,
    Right,
    Justify,
}

/// List style types.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub enum ListStyle {
    /// Ordered list (1, 2, 3, ...)
    Ordered,
    /// Unordered list with bullet
    Unordered,
    /// Custom bullet character
    CustomBullet(char),
}

/// Named style definition that references CharShape and ParaShape by index.
#[derive(Debug, Clone, Default, Serialize)]
pub struct NamedStyle {
    /// Style name
    pub name: String,
    /// Reference to ParaShape by ID
    pub para_shape_id: u32,
    /// Reference to CharShape by ID
    pub char_shape_id: u32,
}

/// What the borders and the background of a table cell say about it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BorderFill {
    /// The color it is filled with (`#RRGGBB`); `None` when it is not filled with one.
    pub color: Option<String>,
    /// Whether a line is drawn from corner to corner.
    pub has_diagonal: bool,
}

/// Style registry for resolving style references.
///
/// The maps are ordered, so a document serializes to the same JSON every time.
#[derive(Debug, Clone, Default, Serialize)]
pub struct StyleRegistry {
    /// Character (text) styles by ID
    pub char_styles: BTreeMap<u32, TextStyle>,
    /// Paragraph styles by ID
    pub para_styles: BTreeMap<u32, ParagraphStyle>,
    /// Named styles by name (for lookup)
    pub named_styles: BTreeMap<String, u32>,
    /// Named style definitions by ID
    pub named_style_defs: BTreeMap<u32, NamedStyle>,
    /// BinData index to filename mapping (for HWP5 images)
    /// Key: 0-based index in DocInfo BinData records
    /// Value: filename like "BIN0001.bmp"
    #[serde(skip)]
    pub bindata_mapping: BTreeMap<u32, String>,
    /// Numbering definitions by ID (from 1)
    #[serde(skip)]
    pub numberings: BTreeMap<u32, Numbering>,
    /// Bullet characters by ID (from 1)
    #[serde(skip)]
    pub bullets: BTreeMap<u32, char>,
    /// Borders and backgrounds by ID (from 1), for table cells to refer to
    #[serde(skip)]
    pub(crate) border_fills: BTreeMap<u32, BorderFill>,
}

impl StyleRegistry {
    /// Creates a new empty style registry.
    pub fn new() -> Self {
        Self::default()
    }

    /// Registers a character style.
    pub fn register_char_style(&mut self, id: u32, style: TextStyle) {
        self.char_styles.insert(id, style);
    }

    /// Registers a paragraph style.
    pub fn register_para_style(&mut self, id: u32, style: ParagraphStyle) {
        self.para_styles.insert(id, style);
    }

    /// Gets a character style by ID.
    pub fn get_char_style(&self, id: u32) -> Option<&TextStyle> {
        self.char_styles.get(&id)
    }

    /// Gets a paragraph style by ID.
    pub fn get_para_style(&self, id: u32) -> Option<&ParagraphStyle> {
        self.para_styles.get(&id)
    }

    /// Registers a numbering definition.
    pub fn register_numbering(&mut self, id: u32, numbering: Numbering) {
        self.numberings.insert(id, numbering);
    }

    /// Gets a numbering definition by ID.
    pub fn numbering(&self, id: u32) -> Option<&Numbering> {
        self.numberings.get(&id)
    }

    /// Registers a bullet character.
    pub fn register_bullet(&mut self, id: u32, bullet: char) {
        self.bullets.insert(id, bullet);
    }

    /// Gets a bullet character by ID.
    pub fn bullet(&self, id: u32) -> Option<char> {
        self.bullets.get(&id).copied()
    }

    /// Registers what a table cell may be bordered and filled with.
    pub(crate) fn register_border_fill(&mut self, id: u32, fill: BorderFill) {
        self.border_fills.insert(id, fill);
    }

    /// Gets a cell's borders and background by ID.
    pub(crate) fn border_fill(&self, id: u32) -> Option<&BorderFill> {
        self.border_fills.get(&id)
    }

    /// Registers a BinData index to filename mapping.
    pub fn register_bindata(&mut self, index: u32, filename: String) {
        self.bindata_mapping.insert(index, filename);
    }

    /// Gets the filename for a BinData index.
    pub fn get_bindata_filename(&self, index: u32) -> Option<&String> {
        self.bindata_mapping.get(&index)
    }

    /// Registers a named style that references CharShape and ParaShape.
    pub fn register_named_style(
        &mut self,
        id: u32,
        name: String,
        para_shape_id: u32,
        char_shape_id: u32,
    ) {
        // Register by name for lookup
        if !name.is_empty() {
            self.named_styles.insert(name.clone(), id);
        }

        // Store the full definition
        self.named_style_defs.insert(
            id,
            NamedStyle {
                name,
                para_shape_id,
                char_shape_id,
            },
        );
    }

    /// Gets a named style by name.
    pub fn get_named_style_by_name(&self, name: &str) -> Option<&NamedStyle> {
        self.named_styles
            .get(name)
            .and_then(|id| self.named_style_defs.get(id))
    }

    /// Gets a named style by ID.
    pub fn get_named_style(&self, id: u32) -> Option<&NamedStyle> {
        self.named_style_defs.get(&id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_registry_serializes_in_the_order_of_its_ids() {
        let mut styles = StyleRegistry::new();
        for id in [9, 2, 30, 1, 17] {
            styles.register_char_style(id, TextStyle::default());
        }
        let json = serde_json::to_string(&styles).unwrap();
        let at = |id: u32| json.find(&format!("\"{id}\":{{")).unwrap();
        assert!([1, 2, 9, 17, 30].map(at).is_sorted());
    }
}
