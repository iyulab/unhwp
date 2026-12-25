//! Document structure and metadata.

use super::{Paragraph, StyleRegistry, Table};
use serde::Serialize;
use std::collections::BTreeMap;

/// A complete document parsed from HWP/HWPX.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Document {
    /// Document metadata
    pub metadata: Metadata,
    /// Document sections
    pub sections: Vec<Section>,
    /// Style registry
    pub styles: StyleRegistry,
    /// Binary resources (images, etc.) keyed by ID. Ordered by ID, so the JSON, the list of
    /// IDs a binding reads and the order resources are extracted in are the same on every run.
    pub resources: BTreeMap<String, Resource>,
    /// Indices of sections that could not be read or parsed and were left out.
    ///
    /// Always empty under the default [`ErrorMode::Strict`], where an unreadable section
    /// fails the whole document. Under [`ErrorMode::Lenient`] the section is skipped and its
    /// index is recorded here, so a caller can tell a document that really has three sections
    /// from one that had five and lost two. Without it `sections.len()` is the same number
    /// either way, and the loss is invisible -- the streaming API has always reported it as
    /// [`ParseEvent::SectionFailed`], and this is the batch API saying the same thing.
    ///
    /// [`ErrorMode::Strict`]: crate::ErrorMode::Strict
    /// [`ErrorMode::Lenient`]: crate::ErrorMode::Lenient
    /// [`ParseEvent::SectionFailed`]: crate::ParseEvent::SectionFailed
    // Serialised even when empty. A consumer reading JSON has to be able to tell "nothing was
    // lost" from "this build does not report losses" -- and an absent key says both.
    #[serde(default)]
    pub skipped_sections: Vec<usize>,
}

impl Document {
    /// Creates a new empty document.
    pub fn new() -> Self {
        Self::default()
    }

    /// Returns the total number of paragraphs in the document.
    pub fn paragraph_count(&self) -> usize {
        self.sections
            .iter()
            .map(|s| {
                s.content
                    .iter()
                    .filter(|b| matches!(b, Block::Paragraph(_)))
                    .count()
            })
            .sum()
    }

    /// Returns an iterator over all paragraphs in the document.
    pub fn paragraphs(&self) -> impl Iterator<Item = &Paragraph> {
        self.sections.iter().flat_map(|s| {
            s.content.iter().filter_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
        })
    }

    /// Every table of the document in reading order, with where it is: the section's number
    /// (from 1) and the table's place among that section's tables (from 1) — the names
    /// `unhwp tables` writes them under (`s<section>-t<n>`). A table nested in a cell is a
    /// table of its own, right after the one that holds it.
    pub fn tables(&self) -> impl Iterator<Item = (usize, usize, &Table)> {
        self.sections.iter().enumerate().flat_map(|(s, section)| {
            section
                .content
                .iter()
                .filter_map(|block| match block {
                    Block::Table(table) => Some(table),
                    _ => None,
                })
                .flat_map(Table::with_nested_tables)
                .enumerate()
                .map(move |(t, table)| (s + 1, t + 1, table))
        })
    }

    /// Returns the plain text content of the entire document.
    pub fn plain_text(&self) -> String {
        let sections: Vec<String> = self.sections.iter().map(Section::plain_text).collect();
        sections.join("\n")
    }

    /// Returns structured content as JSON with full metadata.
    ///
    /// This provides access to the full document structure including:
    /// - Document metadata (title, author, dates)
    /// - Paragraph styles (heading level, alignment, list type)
    /// - Text formatting (bold, italic, underline, font, color, etc.)
    /// - Table structure (rows, cells, colspan, rowspan)
    /// - Equations, images, and links
    ///
    /// The output is valid JSON that can be parsed by any JSON library.
    pub fn raw_content(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_else(|_| "{}".to_string())
    }
}

/// Document metadata.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Metadata {
    /// Document title
    pub title: Option<String>,
    /// Document author
    pub author: Option<String>,
    /// Document subject
    pub subject: Option<String>,
    /// Keywords
    pub keywords: Vec<String>,
    /// Creation date (ISO 8601 format)
    pub created: Option<String>,
    /// Last modified date (ISO 8601 format)
    pub modified: Option<String>,
    /// Application that created the document
    pub creator_app: Option<String>,
    /// HWP/HWPX version
    pub format_version: Option<String>,
    /// Distribution document flag
    #[serde(default)]
    pub is_distribution: bool,
}

/// A section of the document.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Section {
    /// Section index (0-based)
    pub index: usize,
    /// Content blocks in this section
    pub content: Vec<Block>,
    /// The text of the section's page headers, in document order; `None` when it has none
    pub header: Option<Vec<Paragraph>>,
    /// The text of the section's page footers, in document order; `None` when it has none
    pub footer: Option<Vec<Paragraph>>,
}

impl Section {
    /// Creates a new empty section.
    pub fn new(index: usize) -> Self {
        Self {
            index,
            content: Vec::new(),
            header: None,
            footer: None,
        }
    }

    /// The section's text, a line for each paragraph and for each cell that has text. A
    /// footnote or comment is a reference in it, `[^section-n]`, and its text a line at the
    /// end, `[^section-n]: text`, as in the Markdown.
    pub fn plain_text(&self) -> String {
        let mut notes: Vec<String> = Vec::new();
        let mut reference = |item: &super::InlineContent| match item.note() {
            Some(text) => {
                notes.push(text);
                format!("[^{}-{}]", self.index + 1, notes.len())
            }
            None => String::new(),
        };
        let mut lines = Vec::new();
        for block in &self.content {
            match block {
                Block::Paragraph(p) => lines.push(p.text_with_notes(&mut reference)),
                Block::Table(t) => {
                    for table in t.with_nested_tables() {
                        for cell in table.rows.iter().flat_map(|row| &row.cells) {
                            let text = cell.text_with_notes(&mut reference);
                            if !text.is_empty() {
                                lines.push(text);
                            }
                        }
                    }
                }
            }
        }
        for (i, note) in notes.iter().enumerate() {
            lines.push(format!("[^{}-{}]: {note}", self.index + 1, i + 1));
        }
        lines.join("\n")
    }

    /// Adds a paragraph to this section.
    pub fn push_paragraph(&mut self, paragraph: Paragraph) {
        self.content.push(Block::Paragraph(paragraph));
    }

    /// Adds a table to this section.
    pub fn push_table(&mut self, table: Table) {
        self.content.push(Block::Table(table));
    }
}

/// A block-level content element.
#[derive(Debug, Clone, Serialize)]
pub enum Block {
    /// A paragraph
    Paragraph(Paragraph),
    /// A table
    Table(Table),
}

/// A binary resource (image, OLE object, etc.).
#[derive(Debug, Clone, Serialize)]
pub struct Resource {
    /// Resource type
    pub resource_type: ResourceType,
    /// Original filename (if known)
    pub filename: Option<String>,
    /// MIME type (if known)
    pub mime_type: Option<String>,
    /// Binary data (excluded from JSON serialization - extracted to separate files)
    #[serde(skip)]
    pub data: Vec<u8>,
    /// Size of binary data in bytes
    pub size: usize,
}

impl Resource {
    /// Creates a new resource.
    pub fn new(resource_type: ResourceType, data: Vec<u8>) -> Self {
        let size = data.len();
        Self {
            resource_type,
            filename: None,
            mime_type: None,
            data,
            size,
        }
    }

    /// Creates an image resource.
    pub fn image(data: Vec<u8>, mime_type: impl Into<String>) -> Self {
        let size = data.len();
        Self {
            resource_type: ResourceType::Image,
            filename: None,
            mime_type: Some(mime_type.into()),
            data,
            size,
        }
    }

    /// Returns the file extension based on MIME type.
    pub fn extension(&self) -> &str {
        match self.mime_type.as_deref() {
            Some("image/png") => "png",
            Some("image/jpeg") | Some("image/jpg") => "jpg",
            Some("image/gif") => "gif",
            Some("image/bmp") => "bmp",
            Some("image/webp") => "webp",
            Some("image/svg+xml") => "svg",
            _ => match self.resource_type {
                ResourceType::Image => "bin",
                ResourceType::OleObject => "ole",
                ResourceType::Other => "bin",
            },
        }
    }
}

/// Type of binary resource.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
pub enum ResourceType {
    /// Image file (PNG, JPEG, etc.)
    Image,
    /// Embedded OLE object
    OleObject,
    /// Other binary data
    Other,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{TableCell, TableRow};

    /// The same document gives the same JSON on every run: resources are listed by ID, whatever
    /// order they were added in.
    #[test]
    fn test_resources_are_listed_in_id_order() {
        let mut doc = Document::new();
        for id in ["image9", "image10", "image1", "image5.bmp", "image5.png"] {
            let mut resource = Resource::new(ResourceType::Image, vec![1]);
            resource.filename = Some(id.to_string());
            doc.resources.insert(id.to_string(), resource);
        }
        let listed: Vec<&str> = doc.resources.keys().map(String::as_str).collect();
        assert_eq!(
            listed,
            ["image1", "image10", "image5.bmp", "image5.png", "image9"]
        );
        let json = serde_json::to_string(&doc).unwrap();
        let at = |id: &str| json.find(&format!("\"filename\":\"{id}\"")).expect(id);
        assert!(at("image1") < at("image10") && at("image10") < at("image5.bmp"));
        assert!(at("image5.bmp") < at("image5.png") && at("image5.png") < at("image9"));
    }

    /// A one-cell table holding `text`.
    fn table(text: &str) -> Table {
        let mut row = TableRow::new();
        row.cells.push(TableCell::text(text));
        let mut table = Table::new();
        table.rows.push(row);
        table
    }

    #[test]
    fn tables_are_numbered_per_section_in_reading_order() {
        let mut doc = Document::new();
        let mut first = Section::new(0);
        first.push_table(table("a"));
        first.push_paragraph(Paragraph::text("between"));
        first.push_table(table("b"));
        doc.sections.push(first);
        doc.sections.push(Section::new(1));
        let mut third = Section::new(2);
        third.push_table(table("c"));
        doc.sections.push(third);

        let found: Vec<(usize, usize, String)> = doc
            .tables()
            .map(|(s, t, table)| (s, t, table.rows[0].cells[0].plain_text()))
            .collect();
        let expected =
            [(1, 1, "a"), (1, 2, "b"), (3, 1, "c")].map(|(s, t, text)| (s, t, text.to_string()));
        assert_eq!(found, expected);
        assert_eq!(Document::new().tables().count(), 0);
    }

    /// A one-cell table holding `text`, its cell holding `nested`.
    fn holder(text: &str, nested: Vec<Table>) -> Table {
        let mut cell = TableCell::text(text);
        cell.nested_tables = nested;
        let mut row = TableRow::new();
        row.cells.push(cell);
        let mut table = Table::new();
        table.rows.push(row);
        table
    }

    #[test]
    fn a_nested_table_is_numbered_and_read_right_after_the_table_that_holds_it() {
        let mut doc = Document::new();
        let mut first = Section::new(0);
        first.push_table(holder(
            "a",
            vec![
                holder("a.1", vec![holder("a.1.1", vec![])]),
                holder("a.2", vec![]),
            ],
        ));
        first.push_table(holder("b", vec![]));
        doc.sections.push(first);

        let found: Vec<(usize, usize, String)> = doc
            .tables()
            .map(|(s, t, table)| (s, t, table.rows[0].cells[0].plain_text()))
            .collect();
        let expected = [
            (1, 1, "a"),
            (1, 2, "a.1"),
            (1, 3, "a.1.1"),
            (1, 4, "a.2"),
            (1, 5, "b"),
        ]
        .map(|(s, t, text)| (s, t, text.to_string()));
        assert_eq!(found, expected);
        assert_eq!(doc.plain_text(), "a\na.1\na.1.1\na.2\nb");
    }
}
