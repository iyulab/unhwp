//! BodyText section parsing for HWP 5.0.

use super::record::{Record, RecordHeader, RecordIterator, TagId};
use crate::error::Result;
use crate::model::{
    Block, Comment, ImageRef, InlineContent, MemoOrder, NumberingState, Paragraph, ParagraphStyle,
    RunningHeads, RunningPlace, Section, StyleRegistry, Table, TableCell, TableRow, TextRun,
    TextStyle, MAX_TABLE_NESTING,
};
use std::collections::{HashMap, VecDeque};
use unparser_shared::grid::{MAX_COL_SPAN, MAX_ROW_SPAN};

/// Control characters in HWP text.
/// Characters in range 0x0000-0x001F have special meanings.
///
/// According to HWP 5.0 specification (표 6):
/// - Char controls (1 WCHAR): 0x00, 0x0A, 0x0D, 0x1E, 0x1F
/// - Inline controls (8 WCHARs): 0x04, 0x05-0x08, 0x09, 0x0C, 0x13-0x14, 0x19-0x1D
/// - Extended controls (8 WCHARs): 0x01, 0x02, 0x03, 0x0B, 0x0E-0x12, 0x15-0x18
mod control_char {
    // === CHAR controls (size = 1 WCHAR) - just skip the control character ===
    /// Unusable character
    pub const UNUSABLE: u16 = 0x0000;
    /// Line break / soft return
    pub const LINE_BREAK: u16 = 0x000A;
    /// Paragraph break
    pub const PARA_BREAK: u16 = 0x000D;
    /// Non-breaking space
    pub const NBSP: u16 = 0x001E;
    /// Fixed-width space
    pub const FIXED_SPACE: u16 = 0x001F;

    // === INLINE controls (size = 8 WCHARs) - skip 14 more bytes after control ===
    /// Field end (hyperlink end, etc.)
    pub const FIELD_END: u16 = 0x0004;
    /// Reserved inline 1
    pub const INLINE_RESERVED_1: u16 = 0x0005;
    /// Reserved inline 2
    pub const INLINE_RESERVED_2: u16 = 0x0006;
    /// Reserved inline 3
    pub const INLINE_RESERVED_3: u16 = 0x0007;
    /// Title mark inline
    pub const INLINE_TITLE_MARK: u16 = 0x0008;
    /// Tab
    pub const TAB: u16 = 0x0009;
    /// Hyphen / reserved
    pub const HYPHEN: u16 = 0x000C;

    // === EXTENDED controls (size = 8 WCHARs) - skip 14 more bytes after control ===
    /// Reserved extended
    pub const RESERVED: u16 = 0x0001;
    /// Section/column definition
    pub const SECTION_DEF: u16 = 0x0002;
    /// Field start (hyperlink, etc.)
    pub const FIELD_START: u16 = 0x0003;
    /// Drawing object/table (GSO)
    pub const EXTENDED_CONTROL: u16 = 0x000B;
    /// Reserved extended
    pub const EXT_RESERVED_0E: u16 = 0x000E;
    /// Hidden comment
    pub const HIDDEN_COMMENT: u16 = 0x000F;
    /// Reserved
    pub const EXT_RESERVED_10: u16 = 0x0010;
    /// Footnote/endnote
    pub const FOOTNOTE: u16 = 0x0011;
    /// Auto numbering
    pub const AUTO_NUMBERING: u16 = 0x0012;
    /// Page control
    pub const PAGE_CTRL: u16 = 0x0015;
    /// Bookmark
    pub const BOOKMARK: u16 = 0x0016;
    /// OLE overlay / 덧말
    pub const OLE_OVERLAY: u16 = 0x0017;
    /// Title mark extended
    pub const TITLE_MARK: u16 = 0x0018;
}

/// Parses a BodyText section stream into a Section, placing the document's memos that are
/// about its text.
pub fn parse_section(
    data: &[u8],
    section_index: usize,
    styles: &StyleRegistry,
    picture_counter: &mut u32,
    memos: &mut Memos,
) -> Result<Section> {
    // Collect all records into a Vec for indexed access. A malformed record fails the
    // section -- the same contract `docinfo::parse_docinfo` keeps -- so the caller's
    // `ErrorMode` decides what happens to it instead of the damage being dropped here.
    let records: Vec<Record> = RecordIterator::new(data).collect::<Result<Vec<_>>>()?;

    let mut section = Section::new(section_index);
    let mut paragraph_context = ParagraphContext::new();
    let mut numbering = NumberingState::new();
    let mut asides = Asides::new(&records, memos);
    // Track which records to skip (already processed as part of table)
    let mut skip_until_idx: usize = 0;

    let mut idx = 0;
    while idx < records.len() {
        if idx < skip_until_idx {
            idx += 1;
            continue;
        }

        let record = &records[idx];

        match record.tag() {
            TagId::ParaHeader => {
                // Check if this paragraph is at base level (not inside a table)
                let base_level = record.level();

                // Finish previous paragraph if any
                if let Some(para) = paragraph_context.finish(styles) {
                    section.content.push(crate::model::Block::Paragraph(para));
                }

                // Start new paragraph
                let para_shape_id = para_shape_id(record);

                // The shape the paragraph names is the whole of it: a paragraph of an outline
                // style whose own shape has no head was taken out of the outline.
                let style = styles
                    .get_para_style(para_shape_id)
                    .cloned()
                    .unwrap_or_default();

                paragraph_context.start_numbered(style, &mut numbering, styles);
                paragraph_context.notes = asides.notes_of(record);
                paragraph_context.base_level = base_level;
            }

            TagId::ParaText => {
                asides.read_text(record, &mut paragraph_context, picture_counter, styles)?;
            }

            TagId::ParaCharShape => {
                parse_char_shape_positions(record, &mut paragraph_context, styles)?;
            }

            TagId::Table => {
                // Table record - parse the full table including nested cells
                let table_level = record.level();

                // Finish any pending paragraph
                if let Some(para) = paragraph_context.finish(styles) {
                    section.content.push(crate::model::Block::Paragraph(para));
                }

                // Find all records belonging to this table
                let table_end = find_block_end(&records, idx, table_level);

                // Parse table from the collected records
                if let Some(table) = parse_table_records_nested(
                    &records[idx..table_end],
                    styles,
                    picture_counter,
                    &mut numbering,
                    &mut asides,
                    0,
                )? {
                    section.content.push(crate::model::Block::Table(table));
                }

                // Skip all records that were part of the table
                skip_until_idx = table_end;
            }

            TagId::CtrlHeader => {
                // A section definition names the numbering its outline paragraphs are
                // counted by.
                if let Some(id) = outline_numbering_id(record.data()) {
                    let open = paragraph_context
                        .in_paragraph
                        .then_some(paragraph_context.style.head.as_ref())
                        .flatten();
                    if let Some(label) = numbering.name_outline(id, open, styles) {
                        paragraph_context.label = Some(label);
                    }
                }
                if let Some(aside) = Aside::of(record.data()) {
                    skip_until_idx = find_control_end(&records, idx);
                    let block = &records[idx..skip_until_idx];
                    asides.read(aside, block, styles, picture_counter, 0)?;
                }
            }

            TagId::MemoList => {
                skip_until_idx = find_memo_end(&records, idx);
                // The text was read ahead. A memo no text is marked with is kept, here.
                if let Some(memo) = asides.memos.take(memo_number(record.data())) {
                    if !paragraph_context.in_paragraph {
                        paragraph_context.start(ParagraphStyle::default());
                    }
                    paragraph_context.push_memo(memo);
                }
                let block = &records[idx..skip_until_idx];
                asides.read(Aside::Note, block, styles, picture_counter, 0)?;
            }

            TagId::EqEdit => {
                // Equation script record — fills the slot reserved by the
                // inline 0x0B "eqed" control in this paragraph's text.
                if let Some(script) = parse_eqedit_script(record.data()) {
                    if !paragraph_context.in_paragraph {
                        // No open paragraph to anchor to (unusual) — start one
                        // rather than dropping the script.
                        paragraph_context.start(ParagraphStyle::default());
                    }
                    paragraph_context.fill_equation(script);
                }
            }

            _ => {
                // Skip other records (CtrlHeader, ShapeComponent, etc.)
            }
        }

        idx += 1;
    }

    // Don't forget the last paragraph
    if let Some(para) = paragraph_context.finish(styles) {
        section.content.push(crate::model::Block::Paragraph(para));
    }

    asides.running.store(&mut section);
    Ok(section)
}

/// A control whose paragraphs are not body text.
#[derive(Clone, Copy)]
enum Aside {
    /// A page header or footer (`head` / `foot`).
    Running(RunningPlace),
    /// A footnote or endnote (`fn  ` / `en  `).
    Note,
    /// A hidden comment (`tcmt`): a remark on the text that is not printed.
    HiddenComment,
    /// The section definition (`secd`), whose paragraphs are its master pages': what is drawn
    /// behind every page, and says nothing of its own.
    MasterPage,
}

impl Aside {
    /// Reads the control ID (stored byte-reversed) a control header starts with.
    fn of(control: &[u8]) -> Option<Self> {
        match control.get(..4)? {
            b"daeh" => Some(Self::Running(RunningPlace::Header)),
            b"toof" => Some(Self::Running(RunningPlace::Footer)),
            b"  nf" | b"  ne" => Some(Self::Note),
            b"tmct" => Some(Self::HiddenComment),
            b"dces" => Some(Self::MasterPage),
            _ => None,
        }
    }
}

/// The memos of a document, by their numbers.
///
/// A memo on the text is a field around it. The field's control holds the author, the mark that
/// ends the field the memo's number, and what the memo says is a `HWPTAG_MEMO_LIST` record under
/// the last paragraph of the document's last section, whichever section the field is in.
#[derive(Default)]
pub struct Memos(HashMap<u32, Memo>);

struct Memo {
    comment: Comment,
    /// When the memo's field begins, among the section's.
    begun: usize,
}

impl Memos {
    /// Reads what the memos say from the document's last section. Damage in it is reported when
    /// the section is parsed.
    pub fn read(last_section: &[u8]) -> Self {
        let Some(lists) = first_memo_list(last_section) else {
            return Self::default();
        };
        let records: Vec<Record> = RecordIterator::new(lists).map_while(Result::ok).collect();
        let mut memos = HashMap::new();
        for (idx, record) in records.iter().enumerate() {
            let (TagId::MemoList, Some(number)) = (record.tag(), memo_number(record.data())) else {
                continue;
            };
            let text = note_text(&records[idx + 1..find_memo_end(&records, idx)]);
            let comment = Comment { text, author: None };
            let begun = number as usize;
            memos.insert(number, Memo { comment, begun });
        }
        Self(memos)
    }

    /// The memo of this number, if it has not been placed.
    fn take(&mut self, number: Option<u32>) -> Option<Memo> {
        self.0.remove(&number?)
    }

    /// Notes the author a field's control names, if the field is a memo's: its command is
    /// `MEMO/<shape>/<number>/<time>/<time>/<author>/\;;`.
    fn note_field(&mut self, control: &[u8], begun: usize) {
        // The control ID (4 bytes), properties (4 + 1) and the command's length (2).
        const COMMAND_OFFSET: usize = 11;
        let Some(&[_, _, _, b'%', _, _, _, _, _, low, high]) = control.first_chunk() else {
            return;
        };
        let end = COMMAND_OFFSET + 2 * usize::from(u16::from_le_bytes([low, high]));
        let Some(command) = control.get(COMMAND_OFFSET..end) else {
            return;
        };
        let (units, _) = command.as_chunks::<2>();
        let units: Vec<u16> = units.iter().map(|&unit| u16::from_le_bytes(unit)).collect();
        let command = String::from_utf16_lossy(&units);
        let Some(parts) = command.strip_prefix("MEMO/") else {
            return;
        };
        let mut parts = parts.splitn(5, '/').skip(1);
        let number = parts.next().and_then(|number| number.parse().ok());
        let Some(memo) = number.and_then(|number: u32| self.0.get_mut(&number)) else {
            return;
        };
        memo.begun = begun;
        let author = parts.nth(2).unwrap_or_default();
        let author = author.rsplit_once('/').map_or(author, |(author, _)| author);
        memo.comment.author = Some(author.trim().to_string()).filter(|author| !author.is_empty());
    }
}

/// A section's records from its first memo on. They follow the whole body, which is stepped
/// over here without being read.
fn first_memo_list(section: &[u8]) -> Option<&[u8]> {
    let mut rest = section;
    loop {
        let (header, consumed) = RecordHeader::parse(rest).ok()?;
        if header.tag() == TagId::MemoList {
            return Some(rest);
        }
        rest = rest.get(consumed..)?.get(header.size as usize..)?;
    }
}

/// The number a memo's list record starts with.
fn memo_number(list: &[u8]) -> Option<u32> {
    list.first_chunk().map(|&number| u32::from_le_bytes(number))
}

/// The number of the memo whose text ends at a field-end mark, from the 14 bytes after the mark:
/// the field's ID (3 bytes; `%%me` is a memo's), 5 more, then the number.
fn memo_ended(mark: &[u8]) -> Option<u32> {
    mark.strip_prefix(b"em%")?.get(5..).and_then(memo_number)
}

/// The end of a memo's records: its paragraphs are on the level of the list record itself, as
/// the next memo's list is.
fn find_memo_end(records: &[Record], start_idx: usize) -> usize {
    let end = find_block_end(records, start_idx, records[start_idx].level());
    records[start_idx + 1..end]
        .iter()
        .position(|record| record.tag() == TagId::MemoList)
        .map_or(end, |next| start_idx + 1 + next)
}

/// What a section says outside its body: its notes and comments, and its running heads.
///
/// A note's control header follows the text of the paragraph that references it, and a table
/// in that paragraph may come between the two, so the notes are read before the walk.
struct Asides<'a> {
    /// The notes and hidden comments of each paragraph that has any, keyed by its header's
    /// offset in the stream.
    notes: HashMap<u64, VecDeque<InlineContent>>,
    running: RunningHeads,
    memos: &'a mut Memos,
}

impl<'a> Asides<'a> {
    fn new(records: &[Record], memos: &'a mut Memos) -> Self {
        let mut asides = Self {
            notes: HashMap::new(),
            running: RunningHeads::default(),
            memos,
        };
        // The paragraph headers the current record is under, as (level, offset).
        let mut open: Vec<(u16, u64)> = Vec::new();
        let mut idx = 0;
        while let Some(record) = records.get(idx) {
            let level = record.level();
            while open.last().is_some_and(|&(l, _)| l >= level) {
                open.pop();
            }
            idx += 1;
            if record.tag() == TagId::CtrlHeader {
                asides.memos.note_field(record.data(), idx);
            }
            if record.tag() == TagId::ParaHeader {
                open.push((level, record.offset));
            } else if record.tag() == TagId::CtrlHeader {
                let as_content = match Aside::of(record.data()) {
                    Some(Aside::Note) => InlineContent::Footnote,
                    Some(Aside::HiddenComment) => {
                        |text| InlineContent::Comment(Comment { text, author: None })
                    }
                    _ => continue,
                };
                // A note inside a note is part of its text, and is not read again.
                let end = find_control_end(records, idx - 1);
                if let Some(&(_, paragraph)) = open.last() {
                    let note = as_content(note_text(&records[idx..end]));
                    asides.notes.entry(paragraph).or_default().push_back(note);
                }
                idx = end;
            }
        }
        asides
    }

    fn notes_of(&mut self, paragraph: &Record) -> VecDeque<InlineContent> {
        self.notes.remove(&paragraph.offset).unwrap_or_default()
    }

    /// Reads a paragraph's text, placing the memos that are about it.
    fn read_text(
        &mut self,
        record: &Record,
        context: &mut ParagraphContext,
        picture_counter: &mut u32,
        styles: &StyleRegistry,
    ) -> Result<()> {
        // The context holds the memos while it reads; they come back whether or not it fails,
        // for the sections that follow.
        std::mem::swap(&mut context.memos, self.memos);
        let read = parse_para_text(record.data(), context, picture_counter, styles);
        std::mem::swap(&mut context.memos, self.memos);
        read
    }

    /// Reads the records of an aside, its control header first.
    fn read(
        &mut self,
        aside: Aside,
        block: &[Record],
        styles: &StyleRegistry,
        picture_counter: &mut u32,
        depth: usize,
    ) -> Result<()> {
        // Past the nesting bound the control is skipped, as a table is.
        if depth >= MAX_TABLE_NESTING {
            return Ok(());
        }
        // A note's paragraphs were read ahead as text, and a master page's are left out; they
        // are read here for what they report -- damage, and the pictures that later ones are
        // numbered after.
        let mut numbering = NumberingState::new();
        let running = matches!(aside, Aside::Running(_));
        // Nor is a memo placed in paragraphs that are not kept.
        let memos = (!running).then(|| std::mem::take(self.memos));
        let content = parse_cell_content(
            block,
            styles,
            picture_counter,
            &mut numbering,
            self,
            depth + 1,
        );
        if let Some(memos) = memos {
            *self.memos = memos;
        }
        let content = content?;
        if let Aside::Running(place) = aside {
            let tables = content.nested_tables.into_iter().map(Block::Table);
            let paragraphs = content.paragraphs.into_iter().map(Block::Paragraph);
            self.running.add(place, paragraphs.chain(tables).collect());
        }
        Ok(())
    }
}

/// The text of a note's records on one line: its paragraphs', and its equations' scripts.
fn note_text(records: &[Record]) -> String {
    let mut words: Vec<String> = Vec::new();
    for record in records {
        let text = match record.tag() {
            TagId::ParaText => plain_para_text(record.data()),
            TagId::EqEdit => parse_eqedit_script(record.data()).unwrap_or_default(),
            _ => continue,
        };
        words.extend(text.split_whitespace().map(str::to_string));
    }
    words.join(" ")
}

/// The characters of a paragraph's text record, without its controls. Damage in it is
/// reported when the record is parsed.
fn plain_para_text(data: &[u8]) -> String {
    let mut context = ParagraphContext::new();
    if parse_para_text(data, &mut context, &mut 0, &StyleRegistry::new()).is_err() {
        return String::new();
    }
    context.flush_text();
    context
        .content
        .iter()
        .map(|item| match item {
            InlineContent::Text(run) => run.text.as_str(),
            InlineContent::LineBreak => " ",
            _ => "",
        })
        .collect()
}

/// The end of a control's records: the first one that is not below its header.
fn find_control_end(records: &[Record], start_idx: usize) -> usize {
    find_block_end(records, start_idx, records[start_idx].level() + 1)
}

/// Offsets in a paragraph header (`HWPTAG_PARA_HEADER`): the text length (`u32`) and the
/// control mask (`u32`) come first, then the paragraph shape (`u16`) and the style (`u8`).
const PARA_HEADER_SHAPE_OFFSET: usize = 8;

/// The paragraph shape a paragraph header names.
fn para_shape_id(header: &Record) -> u32 {
    u32::from(header.read_u16(PARA_HEADER_SHAPE_OFFSET).unwrap_or(0))
}

/// The numbering definition (from 1; 0 for none) a section definition (`secd` control) counts
/// its outline paragraphs by -- the paragraph-shape ID after the control ID (4 bytes),
/// properties (4), column gap (2), vertical and horizontal grid (2 + 2) and default tab (4).
/// `None` for any other control.
fn outline_numbering_id(control: &[u8]) -> Option<u32> {
    const SECTION_DEFINITION: &[u8; 4] = b"dces";
    const OUTLINE_NUMBERING_OFFSET: usize = 18;
    if control.get(..4)? != SECTION_DEFINITION {
        return None;
    }
    let id = control.get(OUTLINE_NUMBERING_OFFSET..OUTLINE_NUMBERING_OFFSET + 2)?;
    Some(u32::from(u16::from_le_bytes([id[0], id[1]])))
}

/// Extracts the equation script from an EqEdit (HWPTAG_EQ_EDIT) record.
///
/// Record layout (HWP 5.0 spec 표 100, cross-checked against pyhwp and
/// hwp-rs): `UINT32 property`, then a length-prefixed UTF-16LE string
/// (`UINT16` char count + chars) holding the EQEdit script. Trailing fields
/// (font size, color, baseline, version, font) are not needed.
fn parse_eqedit_script(data: &[u8]) -> Option<String> {
    if data.len() < 6 {
        return None;
    }

    let char_count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let script_bytes = data.get(6..6 + char_count * 2)?;

    let units: Vec<u16> = script_bytes
        .as_chunks::<2>()
        .0
        .iter()
        .copied()
        .map(u16::from_le_bytes)
        .collect();

    Some(String::from_utf16_lossy(&units).trim().to_string())
}

/// Finds the end index of a block (table, cell, etc.)
/// Returns the index of the first record that drops BELOW the base level.
/// In HWP, table cells (ListHeader) are at the SAME level as the Table record,
/// so we look for records with level < base_level (not <=).
fn find_block_end(records: &[Record], start_idx: usize, base_level: u16) -> usize {
    for (i, record) in records.iter().enumerate().skip(start_idx + 1) {
        if record.level() < base_level {
            return i;
        }
    }
    records.len()
}

/// Parses table records into a Table structure.
///
/// `Ok(None)` means the records do not describe a table this parser recognises (the
/// structure is tolerated, as before). An error inside a cell's content is returned: a cell
/// is parsed with the same contract as any other paragraph in the section.
#[cfg(test)]
fn parse_table_records(
    records: &[Record],
    styles: &StyleRegistry,
    picture_counter: &mut u32,
) -> Result<Option<Table>> {
    parse_table_records_nested(
        records,
        styles,
        picture_counter,
        &mut NumberingState::new(),
        &mut Asides::new(records, &mut Memos::default()),
        0,
    )
}

/// [`parse_table_records`] for a table `depth` tables deep (0 for one in the section's body).
fn parse_table_records_nested(
    records: &[Record],
    styles: &StyleRegistry,
    picture_counter: &mut u32,
    numbering: &mut NumberingState,
    asides: &mut Asides<'_>,
    depth: usize,
) -> Result<Option<Table>> {
    if records.is_empty() {
        return Ok(None);
    }

    // First record should be Table tag with table properties
    let table_record = &records[0];
    if table_record.tag() != TagId::Table {
        return Ok(None);
    }

    let data = table_record.data();
    if data.len() < 14 {
        return Ok(None);
    }

    // Table record structure:
    // Offset 0-3: CtrlId (should be "tbl ")
    // Offset 4-5: Number of rows
    // Offset 6-7: Number of columns
    // Offset 8-9: Cell spacing
    // Offset 10-13: Table left margin, etc.
    let row_count = u16::from_le_bytes([data[4], data[5]]) as usize;
    let col_count = u16::from_le_bytes([data[6], data[7]]) as usize;

    if row_count == 0 || col_count == 0 {
        return Ok(None);
    }

    // Find all cell ListHeaders and their content
    // In HWP, cells are represented by ListHeader records
    // The structure is: Table -> (ListHeader -> ParaHeader -> ParaText)*
    let mut cells_data: Vec<CellData> = Vec::new();

    // Find all ListHeader records that belong to this table
    let mut i = 1; // Skip the Table record itself

    while i < records.len() {
        let record = &records[i];

        // ListHeader marks the beginning of a cell
        if record.tag() == TagId::ListHeader {
            // Find all records belonging to this cell
            let cell_end = find_cell_end(records, i, record.level());

            let cell_content = parse_cell_content(
                &records[i..cell_end],
                styles,
                picture_counter,
                numbering,
                asides,
                depth,
            )?;
            cells_data.push(cell_content);
            i = cell_end;
        } else {
            i += 1;
        }
    }

    // Read the cells in position order. The declared size bounds the positions but sizes
    // nothing: it is two u16s in the record, and a grid allocated from it would cost up to
    // 65 535 × 65 535 slots for a table holding a handful of cells. Rows run to the last one a
    // cell reaches — its own row or one its row span covers — since a row covered entirely by
    // spans from above is still a row; rows no cell reaches hold nothing.
    let mut placed: Vec<(usize, usize, usize)> = Vec::with_capacity(cells_data.len());
    for (idx, cell) in cells_data.iter().enumerate() {
        let (r, c) = (cell.row as usize, cell.col as usize);
        if r < row_count && c < col_count {
            placed.push((r, c, idx));
        }
    }
    // Stable, so two cells claiming one position stay in record order; the later one wins.
    placed.sort_by_key(|&(r, c, _)| (r, c));
    let mut cells: Vec<(usize, usize)> = Vec::with_capacity(placed.len());
    for (r, c, idx) in placed {
        match cells.last_mut() {
            Some(last)
                if cells_data[last.1].row as usize == r && cells_data[last.1].col as usize == c =>
            {
                last.1 = idx;
            }
            _ => cells.push((r, idx)),
        }
    }
    let rows = cells
        .iter()
        .map(|&(r, idx)| r + cells_data[idx].rowspan.max(1) as usize)
        .max()
        .unwrap_or(0)
        .min(row_count);

    let mut table = Table::new();
    let mut next = cells.into_iter().peekable();
    for row_idx in 0..rows {
        let mut row = TableRow::new();
        row.is_header = row_idx == 0;
        // A position no cell starts at is covered by a span, or missing; the spans of the
        // cells that are there account for it.
        while let Some((_, idx)) = next.next_if(|&(r, _)| r == row_idx) {
            let cell_data = &cells_data[idx];
            let fill = styles.border_fill(cell_data.border_fill);
            row.cells.push(TableCell {
                content: cell_data.paragraphs.clone(),
                nested_tables: cell_data.nested_tables.clone(),
                rowspan: cell_data.rowspan,
                colspan: cell_data.colspan,
                background_color: fill.and_then(|f| f.color.clone()),
                has_diagonal: fill.is_some_and(|f| f.has_diagonal),
                ..Default::default()
            });
        }
        table.rows.push(row);
    }

    // Set header flag if we have at least one row
    table.has_header = !table.rows.is_empty();

    Ok(Some(table))
}

/// Data for a single table cell
struct CellData {
    paragraphs: Vec<Paragraph>,
    nested_tables: Vec<Table>,
    rowspan: u32,
    colspan: u32,
    row: u16,
    col: u16,
    /// The id of its borders and background; 0 for none.
    border_fill: u32,
}

/// Finds the end of a cell (next ListHeader at same level or lower level record)
fn find_cell_end(records: &[Record], start_idx: usize, cell_level: u16) -> usize {
    for (i, record) in records.iter().enumerate().skip(start_idx + 1) {
        // End when we hit another ListHeader at the same level (next cell)
        // or when we drop below the cell level (end of table)
        if record.level() < cell_level {
            return i;
        }
        if record.level() == cell_level && record.tag() == TagId::ListHeader {
            return i;
        }
    }
    records.len()
}

/// Parses cell content from a slice of records starting with ListHeader
fn parse_cell_content(
    records: &[Record],
    styles: &StyleRegistry,
    picture_counter: &mut u32,
    numbering: &mut NumberingState,
    asides: &mut Asides<'_>,
    depth: usize,
) -> Result<CellData> {
    let mut paragraphs = Vec::new();
    let mut nested_tables = Vec::new();
    let mut rowspan = 1u32;
    let mut colspan = 1u32;
    let mut row = 0u16;
    let mut col = 0u16;

    if records.is_empty() {
        return Ok(CellData {
            paragraphs,
            nested_tables,
            rowspan,
            colspan,
            row,
            col,
            border_fill: 0,
        });
    }

    // First record is ListHeader with cell properties
    let list_header = &records[0];
    let data = list_header.data();

    // ListHeader structure for table cells (based on pyhwp reference):
    // Offset 0-1: Number of paragraphs (UINT16)
    // Offset 2-3: unknown1 (UINT16)
    // Offset 4-7: listflags (UINT32)
    // Offset 8-9: col - column address (UINT16)
    // Offset 10-11: row - row address (UINT16)
    // Offset 12-13: colspan (UINT16)
    // Offset 14-15: rowspan (UINT16)
    // Offset 16-23: width, height (HWPUNIT)
    // Offset 24-31: padding (4 x HWPUNIT16)
    // Offset 32-33: border fill id (UINT16), from 1
    if data.len() >= 16 {
        // Parse col and row addresses
        col = u16::from_le_bytes([data[8], data[9]]);
        row = u16::from_le_bytes([data[10], data[11]]);

        // Parse colspan and rowspan
        colspan = u32::from(u16::from_le_bytes([data[12], data[13]]));
        rowspan = u32::from(u16::from_le_bytes([data[14], data[15]]));

        // At least 1, and past the bound read as the bound, the way HTML reads a span
        // (`unparser_shared::grid`): the renderer lays its grid out as wide as the spans reach.
        colspan = colspan.clamp(1, MAX_COL_SPAN);
        rowspan = rowspan.clamp(1, MAX_ROW_SPAN);
    }

    let border_fill = data
        .get(32..34)
        .map_or(0, |b| u32::from(u16::from_le_bytes([b[0], b[1]])));

    // Parse paragraphs within the cell
    // Process all remaining records - they belong to this cell
    let mut para_context = ParagraphContext::new();

    let mut idx = 1;
    while idx < records.len() {
        let record = &records[idx];
        idx += 1;
        match record.tag() {
            // A table nested in the cell is a table of its own: its records -- its cells and
            // their paragraphs -- are not paragraphs of this cell. Past the nesting bound
            // ([`MAX_TABLE_NESTING`]) the records stay with the cell.
            TagId::Table if depth < MAX_TABLE_NESTING => {
                if let Some(para) = para_context.finish(styles) {
                    paragraphs.push(para);
                }
                let end = find_block_end(records, idx - 1, record.level());
                if let Some(table) = parse_table_records_nested(
                    &records[idx - 1..end],
                    styles,
                    picture_counter,
                    numbering,
                    asides,
                    depth + 1,
                )? {
                    nested_tables.push(table);
                }
                idx = end;
            }

            TagId::ParaHeader => {
                if let Some(para) = para_context.finish(styles) {
                    paragraphs.push(para);
                }

                let para_shape_id = para_shape_id(record);
                let style = styles
                    .get_para_style(para_shape_id)
                    .cloned()
                    .unwrap_or_default();
                para_context.start_numbered(style, numbering, styles);
                para_context.notes = asides.notes_of(record);
            }

            TagId::CtrlHeader => {
                if let Some(aside) = Aside::of(record.data()) {
                    let end = find_control_end(records, idx - 1);
                    let block = &records[idx - 1..end];
                    asides.read(aside, block, styles, picture_counter, depth)?;
                    idx = end;
                }
            }

            TagId::ParaText => {
                asides.read_text(record, &mut para_context, picture_counter, styles)?;
            }

            TagId::ParaCharShape => {
                parse_char_shape_positions(record, &mut para_context, styles)?;
            }

            TagId::EqEdit => {
                // Equation inside a table cell — same slot-fill mechanism
                // as in parse_section.
                if let Some(script) = parse_eqedit_script(record.data()) {
                    if !para_context.in_paragraph {
                        para_context.start(ParagraphStyle::default());
                    }
                    para_context.fill_equation(script);
                }
            }

            _ => {}
        }
    }

    // Don't forget the last paragraph
    if let Some(para) = para_context.finish(styles) {
        paragraphs.push(para);
    }

    Ok(CellData {
        paragraphs,
        nested_tables,
        rowspan,
        colspan,
        row,
        col,
        border_fill,
    })
}

/// Context for building a paragraph.
struct ParagraphContext {
    style: ParagraphStyle,
    content: Vec<InlineContent>,
    current_text: String,
    current_style: TextStyle,
    char_shape_positions: Vec<(usize, u32)>,
    in_paragraph: bool,
    base_level: u16,
    /// Current WCHAR position within the paragraph's text data.
    /// Set during parse_para_text() and used by push_char() for position tracking.
    wchar_pos: usize,
    /// WCHAR positions for each character in `current_text`.
    /// Parallel to `current_text` characters.
    current_text_wchar_positions: Vec<usize>,
    /// WCHAR positions for each item in `content`.
    /// Parallel to `content`. TextRun entries have per-character positions;
    /// non-text entries (LineBreak, Image) have empty vecs.
    content_wchar_positions: Vec<Vec<usize>>,
    /// Indices into `content` of equation slots awaiting their script.
    ///
    /// An inline equation control (0x0B "eqed") marks the text position;
    /// the script arrives later in the EqEdit record. Slots are filled FIFO.
    /// Unfilled slots keep an empty script, which the renderer surfaces as a
    /// placeholder — an equation is never silently dropped.
    pending_equations: VecDeque<usize>,
    /// The texts of the paragraph's notes not placed yet, in the order it references them.
    notes: VecDeque<InlineContent>,
    /// The document's memos, while text is read ([`Asides::read_text`]).
    memos: Memos,
    memo_order: MemoOrder,
    /// The number or bullet the paragraph is shown with, written in front of its text when
    /// the paragraph is finished.
    label: Option<String>,
}

impl ParagraphContext {
    fn new() -> Self {
        Self {
            style: ParagraphStyle::default(),
            content: Vec::new(),
            current_text: String::new(),
            current_style: TextStyle::default(),
            char_shape_positions: Vec::new(),
            in_paragraph: false,
            base_level: 0,
            wchar_pos: 0,
            current_text_wchar_positions: Vec::new(),
            content_wchar_positions: Vec::new(),
            pending_equations: VecDeque::new(),
            notes: VecDeque::new(),
            memos: Memos::default(),
            memo_order: MemoOrder::default(),
            label: None,
        }
    }

    /// Starts a paragraph, counting it if its shape numbers it.
    fn start_numbered(
        &mut self,
        style: ParagraphStyle,
        numbering: &mut NumberingState,
        styles: &StyleRegistry,
    ) {
        let label = style
            .head
            .as_ref()
            .and_then(|head| numbering.label(head, styles));
        self.start(style);
        self.label = label;
    }

    fn start(&mut self, style: ParagraphStyle) {
        self.style = style;
        self.content.clear();
        self.current_text.clear();
        self.current_style = TextStyle::default();
        self.char_shape_positions.clear();
        self.in_paragraph = true;
        self.wchar_pos = 0;
        self.current_text_wchar_positions.clear();
        self.content_wchar_positions.clear();
        self.pending_equations.clear();
        self.notes.clear();
        self.label = None;
    }

    fn push_char(&mut self, ch: char) {
        self.current_text.push(ch);
        self.current_text_wchar_positions.push(self.wchar_pos);
    }

    fn push_line_break(&mut self) {
        self.flush_text();
        self.content.push(InlineContent::LineBreak);
        self.content_wchar_positions.push(Vec::new());
    }

    fn push_image(&mut self, filename: &str) {
        self.flush_text();
        self.content
            .push(InlineContent::Image(ImageRef::new(filename)));
        self.content_wchar_positions.push(Vec::new());
    }

    /// Places the paragraph's next note here, where its text references it.
    fn push_note(&mut self) {
        let Some(note) = self.notes.pop_front() else {
            return;
        };
        let (InlineContent::Footnote(text) | InlineContent::Comment(Comment { text, .. })) = &note
        else {
            return;
        };
        if text.is_empty() {
            return;
        }
        self.flush_text();
        self.content.push(note);
        self.content_wchar_positions.push(Vec::new());
    }

    /// Places a memo here, where the text it is about ends.
    fn push_memo(&mut self, memo: Memo) {
        if memo.comment.text.is_empty() {
            return;
        }
        self.flush_text();
        self.memo_order
            .place(&mut self.content, memo.begun, memo.comment);
        // As the memos it may have gone before have none either.
        self.content_wchar_positions.push(Vec::new());
    }

    /// Reserves an equation slot at the current text position.
    ///
    /// The script is not yet known (it arrives in a later EqEdit record);
    /// an empty-script Equation is pushed and its index queued for
    /// [`fill_equation`](Self::fill_equation).
    fn push_equation_slot(&mut self) {
        self.flush_text();
        self.pending_equations.push_back(self.content.len());
        self.content
            .push(InlineContent::Equation(crate::model::Equation::new("")));
        self.content_wchar_positions.push(Vec::new());
    }

    /// Fills the oldest pending equation slot with the extracted script.
    ///
    /// If no slot is pending (e.g. the equation is nested inside a GSO
    /// container whose inline control was consumed elsewhere), the equation
    /// is appended at the current position instead — the script is never
    /// discarded.
    fn fill_equation(&mut self, script: String) {
        if let Some(idx) = self.pending_equations.pop_front() {
            if let Some(InlineContent::Equation(eq)) = self.content.get_mut(idx) {
                eq.script = script;
                return;
            }
        }
        // Orphan script: no reserved slot — append so it is still extracted.
        self.flush_text();
        self.content
            .push(InlineContent::Equation(crate::model::Equation::new(script)));
        self.content_wchar_positions.push(Vec::new());
    }

    fn flush_text(&mut self) {
        if !self.current_text.is_empty() {
            let text = std::mem::take(&mut self.current_text);
            let positions = std::mem::take(&mut self.current_text_wchar_positions);
            let style = self.current_style.clone();
            self.content
                .push(InlineContent::Text(TextRun::with_style(text, style)));
            self.content_wchar_positions.push(positions);
        }
    }

    fn finish(&mut self, styles: &StyleRegistry) -> Option<Paragraph> {
        if !self.in_paragraph {
            return None;
        }

        // A note the text does not reference is kept, at the end.
        while !self.notes.is_empty() {
            self.push_note();
        }
        self.flush_text();
        self.in_paragraph = false;

        if self.content.is_empty() {
            return None;
        }

        // Apply char_shape_positions to split/restyle text runs
        if !self.char_shape_positions.is_empty() {
            self.apply_char_shapes(styles);
        }

        // The number is not in the paragraph's text; it is written in front of text that has
        // some (an empty numbered paragraph is counted but says nothing).
        if let Some(label) = self.label.take() {
            let has_text = self.content.iter().any(
                |item| matches!(item, InlineContent::Text(run) if !run.text.trim().is_empty()),
            );
            if has_text {
                self.content
                    .insert(0, InlineContent::Text(TextRun::new(format!("{label} "))));
            }
        }

        Some(Paragraph {
            style: std::mem::take(&mut self.style),
            content: std::mem::take(&mut self.content),
        })
    }

    /// Splits text runs in `content` based on `char_shape_positions`.
    ///
    /// Each (position, shape_id) pair defines a range of characters that
    /// should use the specified char shape. This method iterates through
    /// existing TextRun items, splits them at shape boundaries, and applies
    /// the correct TextStyle from the StyleRegistry.
    fn apply_char_shapes(&mut self, styles: &StyleRegistry) {
        let old_content = std::mem::take(&mut self.content);
        let old_positions = std::mem::take(&mut self.content_wchar_positions);

        for (i, item) in old_content.into_iter().enumerate() {
            match item {
                InlineContent::Text(run) => {
                    let char_positions = old_positions.get(i).map(|v| v.as_slice()).unwrap_or(&[]);

                    if char_positions.is_empty() {
                        // No position info available, keep as-is
                        self.content.push(InlineContent::Text(run));
                        continue;
                    }

                    // Split this text run according to char_shape_positions
                    let split_runs = split_text_run_by_shapes(
                        &run.text,
                        char_positions,
                        &self.char_shape_positions,
                        styles,
                    );

                    for split_run in split_runs {
                        self.content.push(InlineContent::Text(split_run));
                    }
                }
                other => {
                    self.content.push(other);
                }
            }
        }
    }
}

/// Splits a text run into multiple runs based on char shape positions.
///
/// Each character in `text` has a corresponding WCHAR position in `char_wchar_positions`.
/// The `shape_positions` define style boundaries: each (position, shape_id) means
/// "from this WCHAR position onwards, use this char shape".
fn split_text_run_by_shapes(
    text: &str,
    char_wchar_positions: &[usize],
    shape_positions: &[(usize, u32)],
    styles: &StyleRegistry,
) -> Vec<TextRun> {
    if text.is_empty() || shape_positions.is_empty() {
        return vec![TextRun::new(text)];
    }

    let chars: Vec<char> = text.chars().collect();
    let mut runs = Vec::new();
    let mut current_text = String::new();
    let first_pos = char_wchar_positions.first().copied().unwrap_or(0);
    let mut current_style_id = find_shape_id_at(shape_positions, first_pos);

    for (i, &ch) in chars.iter().enumerate() {
        let wchar_pos = char_wchar_positions.get(i).copied().unwrap_or(0);
        let style_id = find_shape_id_at(shape_positions, wchar_pos);

        if style_id != current_style_id && !current_text.is_empty() {
            let style = styles
                .get_char_style(current_style_id)
                .cloned()
                .unwrap_or_default();
            runs.push(TextRun::with_style(
                std::mem::take(&mut current_text),
                style,
            ));
            current_style_id = style_id;
        }

        current_text.push(ch);
    }

    if !current_text.is_empty() {
        let style = styles
            .get_char_style(current_style_id)
            .cloned()
            .unwrap_or_default();
        runs.push(TextRun::with_style(current_text, style));
    }

    runs
}

/// Finds the char shape ID that applies at a given WCHAR position.
///
/// Shape positions are sorted by position. Each entry defines a range
/// that starts at the given position and extends until the next entry.
fn find_shape_id_at(shape_positions: &[(usize, u32)], wchar_pos: usize) -> u32 {
    let mut result = shape_positions[0].1;
    for &(pos, id) in shape_positions {
        if pos <= wchar_pos {
            result = id;
        } else {
            break;
        }
    }
    result
}

/// Parses PARA_TEXT record content.
///
/// Control character handling per HWP 5.0 specification (표 6):
/// - Char controls (size=1): 0x00, 0x0A, 0x0D, 0x1E, 0x1F
/// - Inline/Extended controls (size=8): All others in 0x01-0x1D range
fn parse_para_text(
    data: &[u8],
    context: &mut ParagraphContext,
    picture_counter: &mut u32,
    styles: &StyleRegistry,
) -> Result<()> {
    if !data.len().is_multiple_of(2) {
        return Err(crate::error::Error::InvalidData(
            "PARA_TEXT data must be even length".into(),
        ));
    }

    let mut i = 0;

    while i + 1 < data.len() {
        // Track WCHAR position for char shape mapping.
        // Position = byte_offset / 2 (each WCHAR is 2 bytes).
        context.wchar_pos = i / 2;

        let ch = u16::from_le_bytes([data[i], data[i + 1]]);
        i += 2;

        match ch {
            // === CHAR controls (size = 1 WCHAR) ===
            control_char::UNUSABLE => {
                // Null/unusable - end of meaningful text
                break;
            }

            control_char::LINE_BREAK => {
                context.push_line_break();
            }

            control_char::PARA_BREAK => {
                // End of paragraph text
                break;
            }

            control_char::NBSP | control_char::FIXED_SPACE => {
                context.push_char(' ');
            }

            // === EXTENDED CONTROL (0x0B) - special handling for GSO ===
            control_char::EXTENDED_CONTROL => {
                // Extended control is followed by 7 more WCHARs (14 bytes) of inline data
                // Structure: [ctrl_type(4)] [instance_id(4)] [reserved(6)]
                if i + 14 > data.len() {
                    break;
                }

                context.flush_text();

                // Check control type at offset 0-3 of the inline data
                // GSO identifier: " osg" = [0x20, 0x6F, 0x73, 0x67] or "gso "
                let ctrl_type = &data[i..i + 4];
                let is_gso = ctrl_type == b" osg" || ctrl_type == b"gso ";
                // Equation identifier: "eqed" (stored byte-reversed as "deqe")
                let is_equation = ctrl_type == b"deqe" || ctrl_type == b"eqed";

                if is_gso {
                    *picture_counter += 1;
                    // Only add image if bindata exists in registry
                    if let Some(filename) = styles.get_bindata_filename(*picture_counter) {
                        context.push_image(filename);
                    }
                    // Skip GSO controls without bindata (OLE, etc.)
                } else if is_equation {
                    // Reserve an inline slot at this text position; the script
                    // arrives later in the EqEdit record following this paragraph.
                    context.push_equation_slot();
                }

                i += 14; // Skip remaining 7 WCHARs
            }

            // === TAB control (0x09) - inline but we render it ===
            control_char::TAB => {
                // Tab is inline control but we just render it as tab character
                // Skip the 14 bytes of inline data after the tab
                if i + 14 <= data.len() {
                    i += 14;
                }
                context.push_char('\t');
            }

            // The end of a field: a hyperlink, a memo, etc.
            control_char::FIELD_END => {
                if let Some(mark) = data.get(i..i + 14) {
                    if let Some(memo) = context.memos.take(memo_ended(mark)) {
                        context.push_memo(memo);
                    }
                    i += 14;
                }
            }

            // === INLINE controls (size = 8 WCHARs) - skip 14 bytes ===
            control_char::INLINE_RESERVED_1 // 0x05
            | control_char::INLINE_RESERVED_2 // 0x06
            | control_char::INLINE_RESERVED_3 // 0x07
            | control_char::INLINE_TITLE_MARK // 0x08
            | control_char::HYPHEN // 0x0C
            | 0x0013 // reserved inline
            | 0x0014 // reserved inline
            | 0x0019..=0x001D // reserved inline range
            => {
                // Inline controls: skip next 7 WCHARs (14 bytes)
                if i + 14 <= data.len() {
                    i += 14;
                }
            }

            // Their records come in the order of these.
            control_char::FOOTNOTE | control_char::HIDDEN_COMMENT => {
                context.push_note();
                if i + 14 <= data.len() {
                    i += 14;
                }
            }

            // === EXTENDED controls (size = 8 WCHARs) - skip 14 bytes ===
            control_char::RESERVED // 0x01
            | control_char::SECTION_DEF // 0x02
            | control_char::FIELD_START // 0x03
            | control_char::EXT_RESERVED_0E // 0x0E
            | control_char::EXT_RESERVED_10 // 0x10
            | control_char::AUTO_NUMBERING // 0x12
            | control_char::PAGE_CTRL // 0x15
            | control_char::BOOKMARK // 0x16
            | control_char::OLE_OVERLAY // 0x17
            | control_char::TITLE_MARK // 0x18
            => {
                // Extended controls: skip next 7 WCHARs (14 bytes)
                if i + 14 <= data.len() {
                    i += 14;
                }
            }

            _ => {
                // Regular character (code >= 0x20). One past U+FFFF is two units, and takes the
                // place of the first; half of a pair alone is no character, and says so.
                let next = data.get(i..i + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
                let c = match char::decode_utf16([ch].into_iter().chain(next)).next() {
                    Some(Ok(c)) => c,
                    _ => char::REPLACEMENT_CHARACTER,
                };
                if c.len_utf16() == 2 {
                    i += 2;
                }
                context.push_char(c);
            }
        }
    }

    Ok(())
}

/// Parses PARA_CHAR_SHAPE record for style positions.
fn parse_char_shape_positions(
    record: &Record,
    context: &mut ParagraphContext,
    styles: &StyleRegistry,
) -> Result<()> {
    let data = record.data();

    // Format: pairs of (position: u32, char_shape_id: u32)
    let mut offset = 0;
    while offset + 8 <= data.len() {
        let position = u32::from_le_bytes([
            data[offset],
            data[offset + 1],
            data[offset + 2],
            data[offset + 3],
        ]) as usize;

        let shape_id = u32::from_le_bytes([
            data[offset + 4],
            data[offset + 5],
            data[offset + 6],
            data[offset + 7],
        ]);

        context.char_shape_positions.push((position, shape_id));

        // Update current style if this is the first position
        if position == 0 {
            if let Some(style) = styles.get_char_style(shape_id) {
                context.current_style = style.clone();
            }
        }

        offset += 8;
    }

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Parses a section that is the whole of its document.
    fn parse_section(
        data: &[u8],
        section_index: usize,
        styles: &StyleRegistry,
        picture_counter: &mut u32,
    ) -> Result<Section> {
        let mut memos = Memos::read(data);
        super::parse_section(data, section_index, styles, picture_counter, &mut memos)
    }
    use crate::model::{InlineContent, StyleRegistry, TextStyle};

    fn record(tag: u16, level: u16, data: Vec<u8>) -> Record {
        Record {
            header: RecordHeader {
                tag_id: tag,
                level,
                size: data.len() as u32,
            },
            data,
            offset: 0,
        }
    }

    /// A table record declaring `rows` × `cols`, then one cell per `(row, col, rowspan)`.
    fn table_records(rows: u16, cols: u16, cells: &[(u16, u16, u16)]) -> Vec<Record> {
        let mut table = vec![0u8; 14];
        table[4..6].copy_from_slice(&rows.to_le_bytes());
        table[6..8].copy_from_slice(&cols.to_le_bytes());
        let mut records = vec![record(77, 1, table)];
        for &(row, col, rowspan) in cells {
            let mut header = vec![0u8; 16];
            header[8..10].copy_from_slice(&col.to_le_bytes());
            header[10..12].copy_from_slice(&row.to_le_bytes());
            header[12..14].copy_from_slice(&1u16.to_le_bytes());
            header[14..16].copy_from_slice(&rowspan.to_le_bytes());
            records.push(record(72, 2, header));
        }
        records
    }

    #[test]
    fn a_declared_cell_span_past_the_bound_is_read_as_the_bound() {
        let mut records = table_records(2, 2, &[(0, 0, u16::MAX)]);
        let mut header = records[1].data.clone();
        header[12..14].copy_from_slice(&u16::MAX.to_le_bytes());
        records[1] = record(72, 2, header);
        let table = parse_table_records(&records, &StyleRegistry::new(), &mut 0)
            .unwrap()
            .unwrap();
        let cell = &table.rows[0].cells[0];
        assert_eq!((cell.colspan, cell.rowspan), (MAX_COL_SPAN, MAX_ROW_SPAN));
    }

    fn row_lengths(table: &Table) -> Vec<usize> {
        table.rows.iter().map(|r| r.cells.len()).collect()
    }

    #[test]
    fn a_table_declaring_the_largest_size_costs_only_its_cells() {
        let records = table_records(u16::MAX, u16::MAX, &[(0, 0, 1), (0, 1, 1)]);
        let table = parse_table_records(&records, &StyleRegistry::new(), &mut 0)
            .unwrap()
            .unwrap();
        assert_eq!(row_lengths(&table), [2]);
    }

    #[test]
    fn cells_are_read_in_position_order_and_a_spanned_row_stays() {
        // Written out of order; the cell at (0, 0) spans rows 0–2, and row 2 has no cell of
        // its own but is still inside that span. Row 4 (declared) is reached by nothing.
        let records = table_records(5, 2, &[(1, 1, 1), (0, 1, 1), (0, 0, 3), (3, 0, 1)]);
        let table = parse_table_records(&records, &StyleRegistry::new(), &mut 0)
            .unwrap()
            .unwrap();
        assert_eq!(row_lengths(&table), [2, 1, 0, 1]);
        assert_eq!(table.rows[0].cells[0].rowspan, 3);
    }

    #[test]
    fn a_cell_outside_the_declared_size_is_dropped_and_a_repeated_position_keeps_the_later() {
        let records = table_records(2, 2, &[(0, 0, 1), (5, 0, 1), (0, 0, 2)]);
        let table = parse_table_records(&records, &StyleRegistry::new(), &mut 0)
            .unwrap()
            .unwrap();
        assert_eq!(row_lengths(&table), [1, 0]);
        assert_eq!(table.rows[0].cells[0].rowspan, 2);
    }

    #[test]
    fn test_split_text_run_single_style() {
        let mut styles = StyleRegistry::new();
        styles.register_char_style(0, TextStyle::default());

        let shape_positions = vec![(0, 0u32)];
        let char_positions = vec![0, 1, 2, 3, 4];
        let runs = split_text_run_by_shapes("Hello", &char_positions, &shape_positions, &styles);

        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "Hello");
        assert!(!runs[0].style.bold);
    }

    #[test]
    fn test_split_text_run_two_styles() {
        let mut styles = StyleRegistry::new();
        styles.register_char_style(0, TextStyle::default());
        styles.register_char_style(
            1,
            TextStyle {
                bold: true,
                ..Default::default()
            },
        );

        // "Hello" where "Hel" is normal and "lo" is bold
        let shape_positions = vec![(0, 0u32), (3, 1u32)];
        let char_positions = vec![0, 1, 2, 3, 4];
        let runs = split_text_run_by_shapes("Hello", &char_positions, &shape_positions, &styles);

        assert_eq!(runs.len(), 2);
        assert_eq!(runs[0].text, "Hel");
        assert!(!runs[0].style.bold);
        assert_eq!(runs[1].text, "lo");
        assert!(runs[1].style.bold);
    }

    #[test]
    fn test_split_text_run_three_styles() {
        let mut styles = StyleRegistry::new();
        styles.register_char_style(
            10,
            TextStyle {
                bold: true,
                ..Default::default()
            },
        );
        styles.register_char_style(20, TextStyle::default());
        styles.register_char_style(
            30,
            TextStyle {
                italic: true,
                ..Default::default()
            },
        );

        // "ABCDEFGH" with bold(0-1), normal(2-4), italic(5-7)
        let shape_positions = vec![(0, 10u32), (2, 20u32), (5, 30u32)];
        let char_positions: Vec<usize> = (0..8).collect();
        let runs = split_text_run_by_shapes("ABCDEFGH", &char_positions, &shape_positions, &styles);

        assert_eq!(runs.len(), 3);
        assert_eq!(runs[0].text, "AB");
        assert!(runs[0].style.bold);
        assert_eq!(runs[1].text, "CDE");
        assert!(!runs[1].style.bold);
        assert!(!runs[1].style.italic);
        assert_eq!(runs[2].text, "FGH");
        assert!(runs[2].style.italic);
    }

    #[test]
    fn test_find_shape_id_at() {
        let positions = vec![(0, 10u32), (5, 20u32), (10, 30u32)];

        assert_eq!(find_shape_id_at(&positions, 0), 10);
        assert_eq!(find_shape_id_at(&positions, 3), 10);
        assert_eq!(find_shape_id_at(&positions, 5), 20);
        assert_eq!(find_shape_id_at(&positions, 7), 20);
        assert_eq!(find_shape_id_at(&positions, 10), 30);
        assert_eq!(find_shape_id_at(&positions, 15), 30);
    }

    #[test]
    fn test_paragraph_context_char_shape_integration() {
        // Simulate the full flow: parse text, parse char shapes, finish
        let mut styles = StyleRegistry::new();
        styles.register_char_style(0, TextStyle::default());
        styles.register_char_style(
            1,
            TextStyle {
                bold: true,
                ..Default::default()
            },
        );

        let mut ctx = ParagraphContext::new();
        ctx.start(ParagraphStyle::default());

        // Simulate parse_para_text: push "AB" then line break then "CD"
        ctx.wchar_pos = 0;
        ctx.push_char('A');
        ctx.wchar_pos = 1;
        ctx.push_char('B');
        ctx.wchar_pos = 2;
        ctx.push_line_break(); // flushes "AB" text run
        ctx.wchar_pos = 3;
        ctx.push_char('C');
        ctx.wchar_pos = 4;
        ctx.push_char('D');

        // Simulate parse_char_shape_positions: style changes at position 1
        ctx.char_shape_positions = vec![(0, 0), (1, 1)];

        // Finish and check
        let para = ctx.finish(&styles).expect("should produce paragraph");
        assert_eq!(para.content.len(), 4); // "A", "B"(bold), LineBreak, "CD"(bold)

        // First run: "A" with default style (position 0 → shape 0)
        if let InlineContent::Text(ref run) = para.content[0] {
            assert_eq!(run.text, "A");
            assert!(!run.style.bold);
        } else {
            panic!("Expected text run at index 0");
        }

        // Second run: "B" with bold style (position 1 → shape 1)
        if let InlineContent::Text(ref run) = para.content[1] {
            assert_eq!(run.text, "B");
            assert!(run.style.bold);
        } else {
            panic!("Expected text run at index 1");
        }

        // Third: LineBreak
        assert!(matches!(para.content[2], InlineContent::LineBreak));

        // Fourth run: "CD" with bold (positions 3,4 → still shape 1)
        if let InlineContent::Text(ref run) = para.content[3] {
            assert_eq!(run.text, "CD");
            assert!(run.style.bold);
        } else {
            panic!("Expected text run at index 3");
        }
    }

    #[test]
    fn test_wchar_positions_after_extended_control() {
        // After an 8-WCHAR extended control at position 0,
        // the next regular char should be at WCHAR position 8
        let shape_positions = vec![(0, 0u32), (8, 1u32)];
        let char_positions = vec![8, 9]; // chars start after 8-WCHAR control
        let mut styles = StyleRegistry::new();
        styles.register_char_style(0, TextStyle::default());
        styles.register_char_style(
            1,
            TextStyle {
                italic: true,
                ..Default::default()
            },
        );

        let runs = split_text_run_by_shapes("AB", &char_positions, &shape_positions, &styles);
        assert_eq!(runs.len(), 1);
        assert_eq!(runs[0].text, "AB");
        assert!(runs[0].style.italic); // position 8+ uses shape 1
    }

    // === Equation extraction (HWP 5.0) ===

    /// Builds a raw record: 4-byte header (tag | level<<10 | size<<20) + data.
    fn make_record(tag: u16, level: u16, data: &[u8]) -> Vec<u8> {
        let header: u32 = (tag as u32) | ((level as u32) << 10) | ((data.len() as u32) << 20);
        let mut bytes = header.to_le_bytes().to_vec();
        bytes.extend_from_slice(data);
        bytes
    }

    /// UTF-16LE encodes a string.
    fn utf16_bytes(s: &str) -> Vec<u8> {
        s.encode_utf16().flat_map(|u| u.to_le_bytes()).collect()
    }

    /// Builds EqEdit record data: u32 property + BSTR script.
    fn eqedit_data(script: &str) -> Vec<u8> {
        let mut data = 0u32.to_le_bytes().to_vec();
        let units: Vec<u16> = script.encode_utf16().collect();
        data.extend_from_slice(&(units.len() as u16).to_le_bytes());
        for u in units {
            data.extend_from_slice(&u.to_le_bytes());
        }
        data
    }

    /// Builds ParaText data with an inline equation control ("eqed",
    /// stored byte-reversed as "deqe") between two text fragments.
    fn para_text_with_equation(before: &str, after: &str) -> Vec<u8> {
        let mut data = utf16_bytes(before);
        data.extend_from_slice(&0x000Bu16.to_le_bytes()); // extended control
        data.extend_from_slice(b"deqe"); // ctrl id (reversed "eqed")
        data.extend_from_slice(&[0u8; 10]); // instance id + reserved
        data.extend_from_slice(&utf16_bytes(after));
        data
    }

    #[test]
    fn test_parse_eqedit_script() {
        let data = eqedit_data("0.3 LEQ x < 0.5");
        assert_eq!(
            parse_eqedit_script(&data).as_deref(),
            Some("0.3 LEQ x < 0.5")
        );

        // Script is trimmed
        let data = eqedit_data("  x over y \n");
        assert_eq!(parse_eqedit_script(&data).as_deref(), Some("x over y"));
    }

    #[test]
    fn test_parse_eqedit_script_truncated() {
        // Too short for header
        assert_eq!(parse_eqedit_script(&[0u8; 5]), None);

        // Length prefix claims more chars than available
        let mut data = 0u32.to_le_bytes().to_vec();
        data.extend_from_slice(&100u16.to_le_bytes());
        data.extend_from_slice(&utf16_bytes("ab"));
        assert_eq!(parse_eqedit_script(&data), None);
    }

    #[test]
    fn test_section_paragraph_equation_extracted_in_position() {
        // Scenario from the field report: "열화깊이 ≤ <equation>" where the
        // equation held the threshold value and was silently dropped.
        let mut stream = Vec::new();
        stream.extend(make_record(TagId::ParaHeader as u16, 0, &[0u8; 8]));
        stream.extend(make_record(
            TagId::ParaText as u16,
            1,
            &para_text_with_equation("열화깊이 ≤ ", ""),
        ));
        stream.extend(make_record(TagId::EqEdit as u16, 2, &eqedit_data("0.3")));

        let styles = StyleRegistry::new();
        let mut picture_counter = 0u32;
        let section = parse_section(&stream, 0, &styles, &mut picture_counter).unwrap();

        let crate::model::Block::Paragraph(para) = &section.content[0] else {
            panic!("expected paragraph, got: {:?}", section.content);
        };

        assert!(
            matches!(&para.content[0], InlineContent::Text(run) if run.text == "열화깊이 ≤ "),
            "text before equation should be preserved, got: {:?}",
            para.content
        );
        assert!(
            matches!(&para.content[1], InlineContent::Equation(eq) if eq.script == "0.3"),
            "equation script should fill the inline slot, got: {:?}",
            para.content
        );
    }

    // === Error contract inside table cells ===

    /// A 1x1 table whose only cell holds one paragraph with `text` as its ParaText data.
    fn one_cell_table(text: &[u8]) -> Vec<u8> {
        let mut table = b" lbt".to_vec(); // ctrl id "tbl ", stored reversed
        table.extend_from_slice(&1u16.to_le_bytes()); // rows
        table.extend_from_slice(&1u16.to_le_bytes()); // cols
        table.extend_from_slice(&[0u8; 6]);

        let mut list_header = vec![0u8; 16]; // col 0, row 0
        list_header[12..14].copy_from_slice(&1u16.to_le_bytes()); // colspan
        list_header[14..16].copy_from_slice(&1u16.to_le_bytes()); // rowspan

        let mut stream = make_record(TagId::Table as u16, 0, &table);
        stream.extend(make_record(TagId::ListHeader as u16, 1, &list_header));
        stream.extend(make_record(TagId::ParaHeader as u16, 1, &[0u8; 8]));
        stream.extend(make_record(TagId::ParaText as u16, 2, text));
        stream
    }

    /// Control: the fixture really is a table, so the tests below are about the cell's
    /// paragraph and not about a table the parser failed to recognise.
    #[test]
    fn test_one_cell_table_fixture_parses_as_a_table() {
        let stream = one_cell_table(&utf16_bytes("cell"));
        let section = parse_section(&stream, 0, &StyleRegistry::new(), &mut 0).unwrap();

        let crate::model::Block::Table(table) = &section.content[0] else {
            panic!("expected a table, got: {:?}", section.content);
        };
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0].cells[0].plain_text(), "cell");
    }

    /// A character past U+FFFF is two units of the text, and the ones after it keep their places;
    /// half of one alone is marked.
    #[test]
    fn a_character_of_two_units_is_one_character() {
        let paragraph = |units: &[u16], shapes: &[(u32, u32)]| {
            let text: Vec<u8> = units.iter().flat_map(|u| u.to_le_bytes()).collect();
            let mut stream = make_record(TagId::ParaHeader as u16, 0, &[0u8; 8]);
            stream.extend(make_record(TagId::ParaText as u16, 1, &text));
            let shapes: Vec<u8> = shapes
                .iter()
                .flat_map(|(at, id)| [at.to_le_bytes(), id.to_le_bytes()].concat())
                .collect();
            stream.extend(make_record(TagId::ParaCharShape as u16, 1, &shapes));
            let mut styles = StyleRegistry::new();
            styles.register_char_style(0, TextStyle::new());
            styles.register_char_style(1, TextStyle::bold());
            let section = parse_section(&stream, 0, &styles, &mut 0).unwrap();
            let crate::model::Block::Paragraph(paragraph) = section.content[0].clone() else {
                panic!("expected a paragraph");
            };
            paragraph
        };
        let units: Vec<u16> = "\u{F02B1}가\u{20000}나".encode_utf16().collect();
        let read = paragraph(&units, &[(0, 0), (5, 1)]);
        assert_eq!(read.plain_text(), "\u{F02B1}가\u{20000}나");
        let bold: String = read
            .content
            .iter()
            .filter_map(|item| match item {
                InlineContent::Text(run) if run.style.bold => Some(run.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(bold, "나");

        let halves = paragraph(&[0xD800, 0xAC00, 0xDC00], &[]);
        assert_eq!(halves.plain_text(), "\u{FFFD}가\u{FFFD}");
    }

    /// A cell names its borders and background by a number after its sizes and margins.
    #[test]
    fn a_cell_has_the_background_and_the_diagonal_it_names() {
        let mut records = table_records(1, 2, &[(0, 0, 1), (0, 1, 1)]);
        records[1].data.resize(47, 0);
        records[1].data[32] = 2;
        let mut styles = StyleRegistry::new();
        styles.register_border_fill(
            2,
            crate::model::BorderFill {
                color: Some("#D6D6D6".into()),
                has_diagonal: true,
            },
        );
        let table = parse_table_records(&records, &styles, &mut 0)
            .unwrap()
            .unwrap();
        let cells = &table.rows[0].cells;
        assert_eq!(cells[0].background_color.as_deref(), Some("#D6D6D6"));
        assert!(cells[0].has_diagonal);
        assert_eq!(cells[1].background_color, None);
        assert!(!cells[1].has_diagonal);
    }

    /// A table record declaring `rows` × `cols`, at `level`.
    fn table_record(level: u16, rows: u16, cols: u16) -> Vec<u8> {
        let mut table = b" lbt".to_vec();
        table.extend_from_slice(&rows.to_le_bytes());
        table.extend_from_slice(&cols.to_le_bytes());
        table.extend_from_slice(&[0u8; 6]);
        make_record(TagId::Table as u16, level, &table)
    }

    /// A cell at (`row`, `col`) holding one paragraph of `text`, its records at `level`.
    fn cell_records(level: u16, row: u16, col: u16, text: &str) -> Vec<u8> {
        let mut list_header = vec![0u8; 16];
        list_header[8..10].copy_from_slice(&col.to_le_bytes());
        list_header[10..12].copy_from_slice(&row.to_le_bytes());
        list_header[12..14].copy_from_slice(&1u16.to_le_bytes());
        list_header[14..16].copy_from_slice(&1u16.to_le_bytes());
        let mut out = make_record(TagId::ListHeader as u16, level, &list_header);
        out.extend(make_record(TagId::ParaHeader as u16, level, &[0u8; 8]));
        out.extend(make_record(
            TagId::ParaText as u16,
            level + 1,
            &utf16_bytes(text),
        ));
        out
    }

    /// The paragraph that anchors a table (its `tbl ` control) in a cell, at `level`.
    fn table_anchor(level: u16) -> Vec<u8> {
        let mut out = make_record(TagId::ParaHeader as u16, level, &[0u8; 8]);
        out.extend(make_record(71, level + 1, b" lbt"));
        out
    }

    #[test]
    fn a_table_nested_in_a_cell_is_a_table_of_its_own() {
        // Outer 1x2: [ "outer" + a nested 2x1 table | "beside" ].
        let mut stream = table_record(0, 1, 2);
        stream.extend(cell_records(1, 0, 0, "outer"));
        stream.extend(table_anchor(1));
        stream.extend(table_record(3, 2, 1));
        stream.extend(cell_records(3, 0, 0, "inner head"));
        stream.extend(cell_records(3, 1, 0, "inner body"));
        stream.extend(cell_records(1, 0, 1, "beside"));

        let section = parse_section(&stream, 0, &StyleRegistry::new(), &mut 0).unwrap();
        let crate::model::Block::Table(table) = &section.content[0] else {
            panic!("expected a table, got: {:?}", section.content);
        };
        // The outer row has its two cells; the nested table's cells are not among them.
        assert_eq!(table.rows.len(), 1);
        assert_eq!(table.rows[0].cells.len(), 2);
        assert_eq!(table.rows[0].cells[0].plain_text().trim(), "outer");
        assert_eq!(table.rows[0].cells[1].plain_text(), "beside");

        let nested = &table.rows[0].cells[0].nested_tables;
        assert_eq!(nested.len(), 1);
        assert_eq!(nested[0].rows.len(), 2);
        assert_eq!(nested[0].rows[0].cells[0].plain_text(), "inner head");
        assert_eq!(nested[0].rows[1].cells[0].plain_text(), "inner body");
    }

    #[test]
    fn tables_nested_past_the_bound_stay_as_paragraphs_of_the_cell() {
        // Each level: a 1x1 table whose cell holds "level n" and the next table.
        let levels = MAX_TABLE_NESTING + 6;
        let mut stream = Vec::new();
        for n in 0..levels {
            let level = (n * 3) as u16;
            stream.extend(table_record(level, 1, 1));
            stream.extend(cell_records(level + 1, 0, 0, &format!("level {n}")));
            stream.extend(table_anchor(level + 1));
        }

        let section = parse_section(&stream, 0, &StyleRegistry::new(), &mut 0).unwrap();
        let crate::model::Block::Table(top) = &section.content[0] else {
            panic!("expected a table, got: {:?}", section.content);
        };
        let mut depth = 0;
        let mut table = top;
        while let Some(next) = table.rows[0].cells[0].nested_tables.first() {
            table = next;
            depth += 1;
        }
        assert_eq!(depth, MAX_TABLE_NESTING);
        // The tables deeper than the bound are not lost: their text is in the last cell.
        let text = table.rows[0].cells[0].plain_text();
        assert!(
            text.contains(&format!("level {}", MAX_TABLE_NESTING)),
            "got: {text:?}"
        );
        assert!(
            text.contains(&format!("level {}", levels - 1)),
            "got: {text:?}"
        );
    }

    // === Paragraph numbers ===

    /// A paragraph header naming paragraph shape `shape` (the `u16` after the text length
    /// and the control mask).
    fn para_header_of(level: u16, shape: u16) -> Vec<u8> {
        let mut data = vec![0u8; 12];
        data[8..10].copy_from_slice(&shape.to_le_bytes());
        make_record(TagId::ParaHeader as u16, level, &data)
    }

    fn numbered_paragraph(level: u16, shape: u16, text: &str) -> Vec<u8> {
        let mut out = para_header_of(level, shape);
        if !text.is_empty() {
            out.extend(make_record(
                TagId::ParaText as u16,
                level + 1,
                &utf16_bytes(text),
            ));
        }
        out
    }

    /// Shapes 1 and 2 are the first and second level of numbering 1 (`1.` / `가.`); shape 3
    /// is a bullet; shape 4 outlines.
    fn numbered_styles() -> StyleRegistry {
        use crate::model::{
            HeadKind, NumberLevel, NumberShape, Numbering, ParaHead, ParagraphStyle,
        };
        let mut styles = StyleRegistry::new();
        let level = |shape, format: &str| NumberLevel {
            shape,
            format: format.to_string(),
            start: 1,
        };
        styles.register_numbering(
            1,
            Numbering {
                levels: vec![
                    level(NumberShape::Digit, "^1."),
                    level(NumberShape::HangulSyllable, "^2."),
                ],
            },
        );
        styles.register_bullet(1, '●');
        let shape = |kind, level, id| ParagraphStyle {
            head: Some(ParaHead { kind, level, id }),
            ..Default::default()
        };
        styles.register_para_style(1, shape(HeadKind::Number, 0, 1));
        styles.register_para_style(2, shape(HeadKind::Number, 1, 1));
        styles.register_para_style(3, shape(HeadKind::Bullet, 0, 1));
        styles.register_para_style(4, shape(HeadKind::Outline, 0, 0));
        styles
    }

    fn texts(section: &crate::model::Section) -> Vec<String> {
        section
            .content
            .iter()
            .filter_map(|block| match block {
                crate::model::Block::Paragraph(p) => Some(p.plain_text()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn numbered_paragraphs_are_written_with_their_numbers() {
        let mut stream = Vec::new();
        for (shape, text) in [
            (1, "first"),
            (2, "under"),
            (2, "under too"),
            (1, "second"),
            (0, "plain"),
            (3, "bullet"),
        ] {
            stream.extend(numbered_paragraph(0, shape, text));
        }
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(
            texts(&section),
            [
                "1. first",
                "가. under",
                "나. under too",
                "2. second",
                "plain",
                "● bullet"
            ]
        );
    }

    #[test]
    fn an_empty_numbered_paragraph_is_counted_but_says_nothing() {
        let mut stream = numbered_paragraph(0, 1, "one");
        stream.extend(numbered_paragraph(0, 1, ""));
        stream.extend(numbered_paragraph(0, 1, "three"));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(texts(&section), ["1. one", "3. three"]);
    }

    #[test]
    fn the_count_runs_on_through_a_table_cell() {
        // Body paragraph, a table whose cell holds a numbered paragraph, a body paragraph.
        let mut stream = numbered_paragraph(0, 1, "body");
        // As in a document, the table sits under the paragraph that holds it.
        stream.extend(table_record(2, 1, 1));
        let mut list_header = vec![0u8; 16];
        list_header[12..14].copy_from_slice(&1u16.to_le_bytes());
        list_header[14..16].copy_from_slice(&1u16.to_le_bytes());
        stream.extend(make_record(TagId::ListHeader as u16, 2, &list_header));
        stream.extend(numbered_paragraph(2, 1, "in the cell"));
        stream.extend(numbered_paragraph(0, 1, "after"));

        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let mut seen = texts(&section);
        let crate::model::Block::Table(table) = section
            .content
            .iter()
            .find(|b| matches!(b, crate::model::Block::Table(_)))
            .unwrap()
        else {
            unreachable!()
        };
        seen.push(table.rows[0].cells[0].plain_text());
        seen.sort();
        assert_eq!(seen, ["1. body", "2. in the cell", "3. after"]);
    }

    #[test]
    fn an_outline_paragraph_is_counted_by_the_sections_outline_numbering() {
        let mut styles = numbered_styles();
        // Numbering 2 is what the section's outline paragraphs are counted by.
        styles.register_numbering(2, styles.numbering(1).unwrap().clone());
        let mut stream = numbered_paragraph(0, 4, "holds the definition");
        // The section definition: control ID, properties, gaps, tab, then the numbering.
        let mut secd = b"dces".to_vec();
        secd.extend_from_slice(&[0u8; 14]);
        secd.extend_from_slice(&2u16.to_le_bytes());
        stream.extend(make_record(TagId::CtrlHeader as u16, 1, &secd));
        stream.extend(numbered_paragraph(0, 4, "chapter"));
        stream.extend(numbered_paragraph(0, 4, "next"));
        let section = parse_section(&stream, 0, &styles, &mut 0).unwrap();
        assert_eq!(
            texts(&section),
            ["1. holds the definition", "2. chapter", "3. next"]
        );
    }

    /// Controls in a paragraph's text: `ch`, the control ID, and the rest of its 8 units.
    fn control(ch: u16, id: &[u8; 4]) -> Vec<u8> {
        let mut out = ch.to_le_bytes().to_vec();
        out.extend_from_slice(id);
        out.extend_from_slice(&[0u8; 8]);
        out.extend(ch.to_le_bytes());
        out
    }

    /// A control's records at `level`: its header, its list header, and `paragraphs`.
    fn control_records(level: u16, id: &[u8; 4], paragraphs: &[Vec<u8>]) -> Vec<u8> {
        let mut out = make_record(TagId::CtrlHeader as u16, level, id);
        out.extend(make_record(TagId::ListHeader as u16, level + 1, &[0u8; 8]));
        out.extend(paragraphs.concat());
        out
    }

    fn text_record(level: u16, parts: &[Vec<u8>]) -> Vec<u8> {
        make_record(TagId::ParaText as u16, level, &parts.concat())
    }

    #[test]
    fn a_header_and_a_footer_are_the_sections_and_not_body_text() {
        let mut stream = para_header_of(0, 1);
        stream.extend(text_record(
            1,
            &[
                control(0x10, b"daeh"),
                control(0x10, b"toof"),
                utf16_bytes("body"),
            ],
        ));
        // Numbered as the body is, and counted apart from it; the empty line says nothing.
        stream.extend(control_records(
            1,
            b"daeh",
            &[
                numbered_paragraph(2, 1, "head"),
                numbered_paragraph(2, 0, ""),
            ],
        ));
        stream.extend(control_records(
            1,
            b"toof",
            &[numbered_paragraph(2, 0, "foot")],
        ));
        stream.extend(numbered_paragraph(0, 1, "next"));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(texts(&section), ["1. body", "2. next"]);
        let running = |head: &Option<Vec<Paragraph>>| -> Vec<String> {
            head.iter().flatten().map(Paragraph::plain_text).collect()
        };
        assert_eq!(running(&section.header), ["1. head"]);
        assert_eq!(running(&section.footer), ["foot"]);
    }

    #[test]
    fn a_header_that_says_nothing_is_none() {
        let mut stream = numbered_paragraph(0, 0, "body");
        stream.extend(control_records(
            1,
            b"daeh",
            &[numbered_paragraph(2, 0, " ")],
        ));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(texts(&section), ["body"]);
        assert!(section.header.is_none());
    }

    /// The items of a paragraph: its text, and a note's text in brackets.
    fn items(paragraph: &Paragraph) -> Vec<String> {
        paragraph
            .content
            .iter()
            .map(|item| match item {
                InlineContent::Text(run) => run.text.clone(),
                InlineContent::Footnote(text) => format!("[{text}]"),
                InlineContent::Comment(comment) => format!("[comment: {}]", comment.text),
                other => panic!("unexpected {other:?}"),
            })
            .collect()
    }

    #[test]
    fn a_note_is_read_where_the_text_references_it() {
        let mut stream = para_header_of(0, 0);
        stream.extend(text_record(
            1,
            &[
                utf16_bytes("a"),
                control(0x11, b"  nf"),
                utf16_bytes("b"),
                control(0x11, b"  ne"),
                utf16_bytes("c"),
                control(0x11, b"  nf"),
            ],
        ));
        // A table anchored in the paragraph comes before its last notes.
        stream.extend(control_records(
            1,
            b"  nf",
            &[
                numbered_paragraph(2, 0, "one"),
                numbered_paragraph(2, 0, "two"),
            ],
        ));
        stream.extend(table_record(2, 1, 1));
        stream.extend(control_records(1, b"  ne", &[numbered_paragraph(2, 0, "")]));
        stream.extend(control_records(
            1,
            b"  nf",
            &[numbered_paragraph(2, 0, "last")],
        ));
        stream.extend(numbered_paragraph(0, 0, "next"));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let paragraphs: Vec<Vec<String>> = section
            .content
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(p) => Some(items(p)),
                Block::Table(_) => None,
            })
            .collect();
        // The second note is empty, so the text around it is one run.
        assert_eq!(
            paragraphs,
            [vec!["a", "[one two]", "bc", "[last]"], vec!["next"]]
        );
    }

    #[test]
    fn a_hidden_comment_is_a_comment_where_it_was_left() {
        let mut stream = para_header_of(0, 0);
        stream.extend(text_record(
            1,
            &[
                utf16_bytes("a"),
                control(0x0F, b"tmct"),
                utf16_bytes("b"),
                control(0x11, b"  nf"),
            ],
        ));
        stream.extend(control_records(
            1,
            b"tmct",
            &[
                numbered_paragraph(2, 0, "check"),
                numbered_paragraph(2, 0, "this"),
            ],
        ));
        stream.extend(control_records(
            1,
            b"  nf",
            &[numbered_paragraph(2, 0, "note")],
        ));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let [Block::Paragraph(paragraph)] = &section.content[..] else {
            panic!("one paragraph: {:?}", section.content);
        };
        assert_eq!(
            items(paragraph),
            ["a", "[comment: check this]", "b", "[note]"]
        );
    }

    /// The end of a memo's field: its ID, five bytes, and the memo's number.
    fn memo_end(number: u8) -> Vec<u8> {
        let mut data = vec![4, 0];
        data.extend_from_slice(b"em%\0\x01\xff\xff\0");
        data.extend_from_slice(&[number, 0, 0, 0, 4, 0]);
        data
    }

    /// The control of a memo's field, as Hangul writes it.
    fn memo_field(level: u16, number: u8, author: &str) -> Vec<u8> {
        let command = format!("MEMO/65535/{number}/1112218336/31288509/{author}/\\;;");
        let mut data = b"knu%\x01\x80\0\0\0".to_vec();
        data.extend_from_slice(&(command.encode_utf16().count() as u16).to_le_bytes());
        data.extend(utf16_bytes(&command));
        data.extend_from_slice(&[0xb7, 0x8b, 0xd5, 0x49, number, 0, 0, 0]);
        make_record(TagId::CtrlHeader as u16, level, &data)
    }

    /// What a memo says: its list, on the level of its paragraphs.
    fn memo_list(number: u8, paragraphs: &[&str]) -> Vec<u8> {
        let mut stream = make_record(TagId::MemoList as u16, 1, &[number, 0, 0, 0]);
        stream.extend(make_record(TagId::ListHeader as u16, 1, &[0u8; 16]));
        for text in paragraphs {
            stream.extend(numbered_paragraph(1, 0, text));
        }
        stream
    }

    fn memo_begin() -> Vec<u8> {
        control(0x03, b"em%%")
    }

    /// The records of a document Hangul saved: a memo on some text and its reply, then a memo
    /// about nothing but its place.
    #[test]
    fn a_memo_is_a_comment_where_the_text_it_is_about_ends() {
        let mut stream = para_header_of(0, 0);
        stream.extend(text_record(
            1,
            &[
                utf16_bytes("a "),
                memo_begin(),
                memo_begin(),
                utf16_bytes("word"),
                memo_end(2),
                memo_end(1),
                utf16_bytes(" after"),
                control(0x03, b"klh%"),
                utf16_bytes(" link"),
                [&[4, 0][..], b"klh\0", &[0; 10]].concat(),
                memo_begin(),
                memo_end(3),
            ],
        ));
        stream.extend(memo_field(1, 1, "Kim/Lee"));
        stream.extend(memo_field(1, 2, "Park"));
        stream.extend(memo_field(1, 3, ""));
        stream.extend(memo_list(1, &["is this", "right?"]));
        stream.extend(memo_list(2, &["yes"]));
        stream.extend(memo_list(3, &["here"]));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let [Block::Paragraph(paragraph)] = &section.content[..] else {
            panic!("one paragraph: {:?}", section.content);
        };
        assert_eq!(
            items(paragraph),
            [
                "a word",
                "[comment: is this right?]",
                "[comment: yes]",
                " after link",
                "[comment: here]"
            ]
        );
        let authors: Vec<_> = paragraph
            .content
            .iter()
            .filter_map(|item| match item {
                InlineContent::Comment(comment) => Some(comment.author.as_deref()),
                _ => None,
            })
            .collect();
        assert_eq!(authors, [Some("Kim/Lee"), Some("Park"), None]);
    }

    /// The memos of every section are in the last one.
    #[test]
    fn a_memo_is_placed_in_the_section_its_text_is_in() {
        let mut first = para_header_of(0, 0);
        first.extend(text_record(
            1,
            &[memo_begin(), utf16_bytes("text"), memo_end(4)],
        ));
        first.extend(memo_field(1, 4, "Kim"));
        let mut last = numbered_paragraph(0, 0, "end");
        last.extend(memo_list(4, &["remark"]));

        let styles = numbered_styles();
        let mut memos = Memos::read(&last);
        let section = super::parse_section(&first, 0, &styles, &mut 0, &mut memos).unwrap();
        let [Block::Paragraph(paragraph)] = &section.content[..] else {
            panic!("one paragraph: {:?}", section.content);
        };
        assert_eq!(items(paragraph), ["text", "[comment: remark]"]);
        let section = super::parse_section(&last, 1, &styles, &mut 0, &mut memos).unwrap();
        assert_eq!(texts(&section), ["end"]);
    }

    /// One whose mark is not found, or is in a note's text, is not lost, and one whose list is
    /// not there leaves the text as it is.
    #[test]
    fn a_memo_no_text_is_marked_with_is_kept_at_the_end() {
        let mut stream = para_header_of(0, 0);
        stream.extend(text_record(
            1,
            &[
                utf16_bytes("a"),
                memo_end(9),
                utf16_bytes("b"),
                control(0x11, b"  nf"),
            ],
        ));
        let mut in_note = para_header_of(2, 0);
        in_note.extend(text_record(3, &[utf16_bytes("note"), memo_end(1)]));
        stream.extend(control_records(1, b"  nf", &[in_note]));
        stream.extend(memo_list(1, &["one"]));
        stream.extend(memo_list(2, &["two"]));
        stream.extend(memo_list(3, &[""]));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let [Block::Paragraph(paragraph)] = &section.content[..] else {
            panic!("one paragraph: {:?}", section.content);
        };
        assert_eq!(
            items(paragraph),
            ["ab", "[note]", "[comment: one]", "[comment: two]"]
        );
    }

    /// Damage in a memo fails the section, as damage in its body does, and a list cut short is
    /// no memo.
    #[test]
    fn a_malformed_memo_fails_the_section() {
        let mut stream = numbered_paragraph(0, 0, "body");
        stream.extend(make_record(TagId::MemoList as u16, 1, &[1, 0]));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(texts(&section), ["body"]);
        stream.extend(memo_list(1, &[]));
        stream.extend(para_header_of(1, 0));
        stream.extend(make_record(TagId::ParaText as u16, 2, &[0x41]));
        assert!(parse_section(&stream, 0, &numbered_styles(), &mut 0).is_err());
    }

    /// What a section's master pages draw behind every page is not the body's text, and is
    /// not counted with it.
    #[test]
    fn a_master_pages_text_is_not_body_text() {
        let mut stream = para_header_of(0, 1);
        stream.extend(text_record(
            1,
            &[control(0x02, b"dces"), utf16_bytes("body")],
        ));
        stream.extend(control_records(
            1,
            b"dces",
            &[numbered_paragraph(2, 1, "behind")],
        ));
        stream.extend(numbered_paragraph(0, 1, "next"));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        assert_eq!(texts(&section), ["1. body", "2. next"]);
    }

    #[test]
    fn a_note_in_a_cell_is_the_cells_and_one_no_text_references_is_kept() {
        let mut stream = numbered_paragraph(0, 0, "body");
        stream.extend(table_record(2, 1, 1));
        let mut list_header = vec![0u8; 16];
        list_header[12..14].copy_from_slice(&1u16.to_le_bytes());
        list_header[14..16].copy_from_slice(&1u16.to_le_bytes());
        stream.extend(make_record(TagId::ListHeader as u16, 2, &list_header));
        stream.extend(numbered_paragraph(2, 0, "cell"));
        stream.extend(control_records(
            3,
            b"  nf",
            &[numbered_paragraph(4, 0, "note")],
        ));
        let section = parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        let Some(Block::Table(table)) = section.content.last() else {
            panic!("a table");
        };
        let cell = &table.rows[0].cells[0];
        assert_eq!(cell.content.len(), 1);
        assert_eq!(items(&cell.content[0]), ["cell", "[note]"]);
    }

    /// Damage in a header fails the section, as damage in its body does.
    #[test]
    fn a_malformed_header_paragraph_fails_the_section() {
        let mut stream = numbered_paragraph(0, 0, "body");
        let mut broken = para_header_of(2, 0);
        broken.extend(make_record(TagId::ParaText as u16, 3, &[0x41]));
        stream.extend(control_records(1, b"daeh", &[broken]));
        assert!(parse_section(&stream, 0, &numbered_styles(), &mut 0).is_err());
    }

    /// Headers inside headers and notes inside notes, past every bound.
    #[test]
    fn deeply_nested_controls_end() {
        for id in [b"daeh", b"  nf"] {
            let mut stream = Vec::new();
            for level in (0..1000u16).step_by(2) {
                stream.extend(para_header_of(level, 0));
                stream.extend(make_record(TagId::CtrlHeader as u16, level + 1, id));
            }
            parse_section(&stream, 0, &numbered_styles(), &mut 0).unwrap();
        }
    }

    #[test]
    fn a_section_definition_names_its_outline_numbering_and_no_other_control_does() {
        let mut secd = b"dces".to_vec();
        secd.extend_from_slice(&[0u8; 14]);
        secd.extend_from_slice(&7u16.to_le_bytes());
        assert_eq!(outline_numbering_id(&secd), Some(7));
        let mut table = b" lbt".to_vec();
        table.extend_from_slice(&[0u8; 16]);
        assert_eq!(outline_numbering_id(&table), None);
        assert_eq!(outline_numbering_id(b"dces"), None);
    }

    /// Control: a malformed ParaText in a body paragraph fails the section.
    #[test]
    fn test_malformed_para_text_in_a_paragraph_fails_the_section() {
        let mut stream = make_record(TagId::ParaHeader as u16, 0, &[0u8; 8]);
        stream.extend(make_record(TagId::ParaText as u16, 1, &[0x41, 0x00, 0x42]));

        assert!(parse_section(&stream, 0, &StyleRegistry::new(), &mut 0).is_err());
    }

    /// The same malformed ParaText inside a table cell must fail the section too. It used
    /// to be discarded there, so a table silently lost that cell's text while the same
    /// damage anywhere else in the section was reported.
    #[test]
    fn test_malformed_para_text_in_a_table_cell_fails_the_section() {
        let stream = one_cell_table(&[0x41, 0x00, 0x42]);

        assert!(parse_section(&stream, 0, &StyleRegistry::new(), &mut 0).is_err());
    }

    #[test]
    fn test_section_orphan_eqedit_still_extracted() {
        // EqEdit record without a reserved inline slot (e.g. nested in a GSO
        // container) — the script must still be appended, never dropped.
        let mut stream = Vec::new();
        stream.extend(make_record(TagId::ParaHeader as u16, 0, &[0u8; 8]));
        stream.extend(make_record(TagId::ParaText as u16, 1, &utf16_bytes("본문")));
        stream.extend(make_record(
            TagId::EqEdit as u16,
            3,
            &eqedit_data("x over y"),
        ));

        let styles = StyleRegistry::new();
        let mut picture_counter = 0u32;
        let section = parse_section(&stream, 0, &styles, &mut picture_counter).unwrap();

        let crate::model::Block::Paragraph(para) = &section.content[0] else {
            panic!("expected paragraph, got: {:?}", section.content);
        };

        assert!(
            para.content
                .iter()
                .any(|c| matches!(c, InlineContent::Equation(eq) if eq.script == "x over y")),
            "orphan equation script must be extracted, got: {:?}",
            para.content
        );
    }

    #[test]
    fn test_table_cell_equation_extracted() {
        // Equation inside a table cell — the exact silent-loss scenario from
        // the field report (threshold values in grading tables).
        let mut table_data = Vec::new();
        table_data.extend_from_slice(b"tbl "); // ctrl id
        table_data.extend_from_slice(&1u16.to_le_bytes()); // rows
        table_data.extend_from_slice(&1u16.to_le_bytes()); // cols
        table_data.extend_from_slice(&[0u8; 6]); // spacing/margins

        let mut list_header = vec![0u8; 16];
        list_header[12] = 1; // colspan = 1
        list_header[14] = 1; // rowspan = 1

        let mut stream = Vec::new();
        stream.extend(make_record(TagId::Table as u16, 0, &table_data));
        stream.extend(make_record(TagId::ListHeader as u16, 0, &list_header));
        stream.extend(make_record(TagId::ParaHeader as u16, 1, &[0u8; 8]));
        stream.extend(make_record(
            TagId::ParaText as u16,
            2,
            &para_text_with_equation("열화깊이 ≤ ", ""),
        ));
        stream.extend(make_record(TagId::EqEdit as u16, 3, &eqedit_data("0.3")));

        let styles = StyleRegistry::new();
        let mut picture_counter = 0u32;
        let section = parse_section(&stream, 0, &styles, &mut picture_counter).unwrap();

        let crate::model::Block::Table(table) = &section.content[0] else {
            panic!("expected table, got: {:?}", section.content);
        };

        let cell_paras = &table.rows[0].cells[0].content;
        assert!(
            cell_paras.iter().any(|p| p
                .content
                .iter()
                .any(|c| matches!(c, InlineContent::Equation(eq) if eq.script == "0.3"))),
            "equation in table cell must be extracted, got: {:?}",
            cell_paras
        );
    }
}
