//! Table structures for document model.

use super::{Alignment, Paragraph};
use serde::Serialize;
use unparser_shared::csv;

/// How many tables deep the parsers read tables nested in cells. The bound keeps the
/// recursion over a hostile document's nesting finite (the HWP 5.0 record level alone allows
/// hundreds of levels); the format sets no limit of its own. Past it, an HWP 5.0 nested
/// table is read as paragraphs of the cell that holds it and an HWPX one is skipped.
pub const MAX_TABLE_NESTING: usize = 64;

/// A table in the document.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Table {
    /// Table rows
    pub rows: Vec<TableRow>,
    /// Column widths, for a table built in code. The parsers leave it empty: the formats give a
    /// width to every cell and none to a column.
    pub column_widths: Vec<ColumnWidth>,
    /// Whether the first row is a header
    pub has_header: bool,
}

impl Table {
    /// Creates a new empty table.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a table with the specified dimensions.
    pub fn with_dimensions(rows: usize, cols: usize) -> Self {
        let mut table = Self::new();
        for _ in 0..rows {
            let mut row = TableRow::new();
            for _ in 0..cols {
                row.cells.push(TableCell::new());
            }
            table.rows.push(row);
        }
        table
    }

    /// Returns the number of rows.
    pub fn row_count(&self) -> usize {
        self.rows.len()
    }

    /// The number of grid columns the table occupies: the furthest any cell reaches, merged
    /// cells included ([`unparser_shared::grid::place`]). Not the first row's cell count — a
    /// first row that merges across has fewer cells than the table has columns.
    pub fn column_count(&self) -> usize {
        self.placement().width
    }

    /// The grid column each cell starts in, one `Vec` per row, parallel to `row.cells`.
    ///
    /// A merge is recorded once, on the cell that owns it: the positions it covers have no
    /// cell of their own, so a cell's index in its row is not its column once a vertical span
    /// from a row above sits to its left.
    pub fn cell_columns(&self) -> Vec<Vec<usize>> {
        self.placement().columns
    }

    fn placement(&self) -> unparser_shared::grid::Placement {
        unparser_shared::grid::place(self.rows.iter().map(|row| {
            row.cells
                .iter()
                .map(|cell| unparser_shared::grid::Span::new(cell.rowspan, cell.colspan))
        }))
    }

    /// This table, then every table nested in its cells, depth first -- the order they are
    /// read in.
    pub fn with_nested_tables(&self) -> Vec<&Table> {
        let mut found = Vec::new();
        self.collect_with_nested(&mut found);
        found
    }

    fn collect_with_nested<'a>(&'a self, out: &mut Vec<&'a Table>) {
        out.push(self);
        for row in &self.rows {
            for cell in &row.cells {
                for nested in &cell.nested_tables {
                    nested.collect_with_nested(out);
                }
            }
        }
    }

    /// The tables nested in the cells of this one, without those nested in them in turn.
    pub(crate) fn nested_tables(&self) -> impl Iterator<Item = &Table> {
        let cells = self.rows.iter().flat_map(|row| &row.cells);
        cells.flat_map(|cell| &cell.nested_tables)
    }

    /// Returns true if this table has any merged cells.
    pub fn has_merged_cells(&self) -> bool {
        self.rows.iter().any(|row| {
            row.cells
                .iter()
                .any(|cell| cell.rowspan > 1 || cell.colspan > 1)
        })
    }

    /// Returns true if this table has any cells with rowspan > 1.
    pub fn has_rowspan(&self) -> bool {
        self.rows
            .iter()
            .any(|row| row.cells.iter().any(|cell| cell.rowspan > 1))
    }

    /// Gets a cell at the specified position.
    pub fn get_cell(&self, row: usize, col: usize) -> Option<&TableCell> {
        self.rows.get(row).and_then(|r| r.cells.get(col))
    }

    /// Gets a mutable cell at the specified position.
    pub fn get_cell_mut(&mut self, row: usize, col: usize) -> Option<&mut TableCell> {
        self.rows.get_mut(row).and_then(|r| r.cells.get_mut(col))
    }

    /// The table as CSV ([RFC 4180](https://www.rfc-editor.org/rfc/rfc4180)): one record per
    /// row, in order, records ended by CRLF.
    ///
    /// A merged cell's text is in its top-left position and the positions it covers are
    /// empty, so every record has the same number of fields and a value is never counted
    /// twice. A field holding the delimiter, a quote or a line break is quoted, with quotes
    /// doubled; a cell's paragraphs are kept on their own lines inside it.
    ///
    /// ```
    /// use unhwp::model::{Table, TableCell, TableRow};
    ///
    /// let mut table = Table::new();
    /// let mut row = TableRow::new();
    /// row.cells = vec![TableCell::text("Bolt, M6"), TableCell::text("He said \"no\"")];
    /// table.rows.push(row);
    /// assert_eq!(table.to_csv(), "\"Bolt, M6\",\"He said \"\"no\"\"\"\r\n");
    /// ```
    pub fn to_csv(&self) -> String {
        self.to_delimited(',')
    }

    /// The table as delimited text, like [`Table::to_csv`] with `delimiter` between fields
    /// (`'\t'` for TSV).
    pub fn to_delimited(&self, delimiter: char) -> String {
        let rows = self.rows.iter().map(|row| {
            row.cells
                .iter()
                .map(|cell| csv::Cell::new(cell.plain_text(), cell.rowspan, cell.colspan))
        });
        csv::to_delimited(rows, delimiter)
    }
}

/// A row in a table.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TableRow {
    /// Cells in this row
    pub cells: Vec<TableCell>,
    /// Whether this row is a header row
    pub is_header: bool,
}

impl TableRow {
    /// Creates a new empty row.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a header row.
    pub fn header() -> Self {
        Self {
            cells: Vec::new(),
            is_header: true,
        }
    }
}

/// A cell in a table.
#[derive(Debug, Clone, Default, Serialize)]
pub struct TableCell {
    /// Content paragraphs within this cell
    pub content: Vec<Paragraph>,
    /// Tables nested in this cell, in reading order. They are tables of their own, not
    /// paragraphs of the cell: [`TableCell::plain_text`] and [`Table::to_csv`] leave them out,
    /// [`Document::tables`](crate::model::Document::tables) lists each right after the table
    /// that holds it, and the Markdown renderer writes each as a block after that table.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub nested_tables: Vec<Table>,
    /// Number of rows this cell spans (default: 1)
    pub rowspan: u32,
    /// Number of columns this cell spans (default: 1)
    pub colspan: u32,
    /// Cell alignment
    pub alignment: Alignment,
    /// Vertical alignment
    pub vertical_alignment: VerticalAlignment,
    /// The color the cell is filled with (`#RRGGBB`); `None` when it is not filled with a single
    /// color. A form often shades the cells it is not for the applicant to fill in.
    pub background_color: Option<String>,
    /// Whether a line is drawn through the cell from corner to corner: in a form, a cell that is
    /// to be left empty.
    pub has_diagonal: bool,
}

impl TableCell {
    /// Creates a new empty cell.
    pub fn new() -> Self {
        Self {
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        }
    }

    /// Creates a cell with text content.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content: vec![Paragraph::text(text)],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        }
    }

    /// Creates a cell with merged rows/columns.
    pub fn merged(rowspan: u32, colspan: u32) -> Self {
        Self {
            rowspan,
            colspan,
            ..Default::default()
        }
    }

    /// Returns the plain text content of this cell.
    pub fn plain_text(&self) -> String {
        self.text_with_notes(&mut |_| String::new())
    }

    /// The plain text, with what `reference` gives for each footnote and comment in its place.
    pub(crate) fn text_with_notes(
        &self,
        reference: &mut dyn FnMut(&super::InlineContent) -> String,
    ) -> String {
        self.content
            .iter()
            .map(|p| p.text_with_notes(reference))
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Returns true if this cell is a merged cell placeholder.
    pub fn is_merged(&self) -> bool {
        self.rowspan > 1 || self.colspan > 1
    }
}

/// Vertical alignment options for table cells.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub enum VerticalAlignment {
    #[default]
    Top,
    Middle,
    Bottom,
}

/// Column width specification.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Default)]
pub enum ColumnWidth {
    /// Automatic width
    #[default]
    Auto,
    /// Fixed width in pixels
    Pixels(u32),
    /// Percentage of table width
    Percent(f32),
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Region` (two rows) beside `Sales` (two columns) over `2024 | 2025`: three columns,
    /// though the first row holds two cells.
    #[test]
    fn a_first_row_that_merges_across_counts_every_column() {
        let mut table = Table::new();
        let mut first = TableRow::new();
        first.cells = vec![TableCell::merged(2, 1), TableCell::merged(1, 2)];
        let mut second = TableRow::new();
        second.cells = vec![TableCell::text("2024"), TableCell::text("2025")];
        table.rows = vec![first, second];
        assert_eq!(table.column_count(), 3);
        assert_eq!(table.cell_columns(), vec![vec![0, 1], vec![1, 2]]);
    }
}
