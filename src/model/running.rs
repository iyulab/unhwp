//! Running heads: the text a section shows at the top and bottom of its pages.

use super::{Block, InlineContent, Paragraph, Section, Table};

/// Where on the page a running head is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RunningPlace {
    /// The top of the page.
    Header,
    /// The bottom of the page.
    Footer,
}

/// The running heads found while a section is read, in document order.
#[derive(Debug, Default)]
pub(crate) struct RunningHeads {
    header: Vec<Paragraph>,
    footer: Vec<Paragraph>,
}

impl RunningHeads {
    /// Adds what one control holds. A table laid out in it gives its cells' paragraphs, and
    /// paragraphs that hold nothing are left out.
    pub(crate) fn add(&mut self, place: RunningPlace, blocks: Vec<Block>) {
        let out = match place {
            RunningPlace::Header => &mut self.header,
            RunningPlace::Footer => &mut self.footer,
        };
        for block in blocks {
            match block {
                Block::Paragraph(paragraph) => push(paragraph, out),
                Block::Table(table) => push_table(table, out),
            }
        }
    }

    /// Gives the section its running heads; one that says nothing stays `None`.
    pub(crate) fn store(self, section: &mut Section) {
        section.header = Some(self.header).filter(|p| !p.is_empty());
        section.footer = Some(self.footer).filter(|p| !p.is_empty());
    }
}

fn push(paragraph: Paragraph, out: &mut Vec<Paragraph>) {
    let holds_something = paragraph.content.iter().any(|item| match item {
        InlineContent::Text(run) => !run.text.trim().is_empty(),
        InlineContent::LineBreak => false,
        _ => true,
    });
    if holds_something {
        out.push(paragraph);
    }
}

fn push_table(table: Table, out: &mut Vec<Paragraph>) {
    for cell in table.rows.into_iter().flat_map(|row| row.cells) {
        for paragraph in cell.content {
            push(paragraph, out);
        }
        for nested in cell.nested_tables {
            push_table(nested, out);
        }
    }
}
