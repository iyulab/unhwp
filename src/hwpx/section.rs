//! Section parsing for HWPX documents.

use super::xml::{decode_text, resolve_general_ref};
use crate::error::Result;
use crate::model::{
    Block, Comment, Equation, ImageRef, InlineContent, MemoOrder, NumberingState, ParaHead,
    Paragraph, ParagraphStyle, RunningHeads, RunningPlace, Section, StyleRegistry, Table,
    TableCell, TableRow, TextRun, TextStyle, MAX_TABLE_NESTING,
};
use quick_xml::events::Event;
use quick_xml::Reader;
use unparser_shared::grid::{MAX_COL_SPAN, MAX_ROW_SPAN};

/// Parses a section XML file.
pub fn parse_section(xml: &str, section_index: usize, styles: &StyleRegistry) -> Result<Section> {
    let mut section = Section::new(section_index);
    let mut parser = SectionParser::new(xml, styles);
    parser.parse(&mut section)?;
    Ok(section)
}

/// Extracted paragraph attributes from XML.
#[derive(Default)]
struct ParaAttrs {
    para_pr_id: Option<u32>,
}

/// Extracted run attributes from XML.
#[derive(Default)]
struct RunAttrs {
    char_pr_id: Option<u32>,
}

/// Section parser state machine.
struct SectionParser<'a> {
    reader: Reader<&'a [u8]>,
    styles: &'a StyleRegistry,
    /// How many tables deep the parser is (0 outside any table).
    table_depth: usize,
    /// How many paragraph lists of objects (text boxes, captions) deep the parser is.
    paragraph_list_depth: usize,
    /// Counts the section's numbered paragraphs.
    numbering: NumberingState,
    /// The head of the paragraph being read, until the section's outline numbering is found.
    open_head: Option<ParaHead>,
    /// The label that numbering gives the paragraph it is anchored in.
    late_label: Option<String>,
    /// The section's running heads and feet, in document order.
    running: RunningHeads,
    /// The memos whose text range has begun and not ended, in the order they begin.
    open_memos: Vec<OpenMemo>,
    /// How many memos have begun.
    memos_begun: usize,
    memo_order: MemoOrder,
}

/// A memo whose text range has begun.
struct OpenMemo {
    /// The ID of its field, which the range's end refers to.
    id: String,
    begun: usize,
    comment: Comment,
}

impl<'a> SectionParser<'a> {
    fn new(xml: &'a str, styles: &'a StyleRegistry) -> Self {
        let mut reader = Reader::from_str(xml);
        // Keep text verbatim. `<hp:t>` content (the body text) is only captured
        // inside the element's Start/End (the `in_text_element` guard in
        // `parse_run`), so inter-element indentation whitespace is naturally
        // ignored, while meaningful leading/trailing spaces inside `<hp:t>`
        // (e.g. a TOC entry "1. ") are preserved. Trimming here would drop them
        // and glue adjacent runs together (`**1.**바코드`). The two capture sites
        // that are NOT `<hp:t>`-scoped (equation script, footnote text) trim
        // explicitly below.
        reader.config_mut().trim_text(false);

        Self {
            reader,
            styles,
            table_depth: 0,
            paragraph_list_depth: 0,
            numbering: NumberingState::new(),
            open_head: None,
            late_label: None,
            running: RunningHeads::default(),
            open_memos: Vec::new(),
            memos_begun: 0,
            memo_order: MemoOrder::default(),
        }
    }

    fn parse(&mut self, section: &mut Section) -> Result<()> {
        let mut buf = Vec::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    match name.as_str() {
                        "p" => {
                            let attrs = ParaAttrs {
                                para_pr_id: get_attr_u32(&e, "paraPrIDRef"),
                            };
                            buf.clear();
                            let (para, anchored) = self.parse_paragraph(attrs)?;
                            // Don't filter empty paragraphs here — let the renderer
                            // decide based on include_empty_paragraphs option.
                            // This matches HWP5 behavior for consistency.
                            section.content.push(Block::Paragraph(para));
                            // A table or text box anchored in the paragraph follows it.
                            section.content.extend(anchored);
                        }
                        "tbl" => {
                            buf.clear();
                            self.parse_table(&mut section.content)?;
                        }
                        _ => {}
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        // A comment whose range the section does not end is kept, after everything.
        if !self.open_memos.is_empty() {
            let mut paragraph = Paragraph::new();
            let left = self.open_memos.drain(..);
            paragraph
                .content
                .extend(left.map(|memo| InlineContent::Comment(memo.comment)));
            section.content.push(Block::Paragraph(paragraph));
        }
        std::mem::take(&mut self.running).store(section);
        Ok(())
    }

    /// Reads a `<hp:header>` or `<hp:footer>` control: text of the page, not of the body.
    ///
    /// The paragraph anchoring it is still open, so what the parser holds for that paragraph
    /// is set aside, and the control's own paragraphs are counted apart from the body's.
    fn parse_running_head(&mut self, place: RunningPlace, element: &str) -> Result<()> {
        let numbering = std::mem::take(&mut self.numbering);
        let open_head = self.open_head.take();
        let late_label = self.late_label.take();
        let mut blocks = Vec::new();
        let result = self.parse_paragraph_list(element, &mut blocks);
        self.numbering = numbering;
        self.open_head = open_head;
        self.late_label = late_label;
        self.running.add(place, blocks);
        result
    }

    /// Parses a <hp:p> paragraph element, returning it with the blocks anchored in it: its
    /// tables, and the paragraphs of its text boxes.
    fn parse_paragraph(&mut self, attrs: ParaAttrs) -> Result<(Paragraph, Vec<Block>)> {
        // Build paragraph style from references
        let mut para_style = ParagraphStyle::default();

        if let Some(id) = attrs.para_pr_id {
            if let Some(style) = self.styles.get_para_style(id) {
                para_style = style.clone();
            }
        }

        // Counted when the paragraph starts, so a table anchored in it is counted after it.
        let mut label = para_style
            .head
            .as_ref()
            .and_then(|head| self.numbering.label(head, self.styles));
        self.open_head = para_style.head;
        let mut paragraph = Paragraph::with_style(para_style);
        let mut buf = Vec::new();

        // Tables and text boxes found in runs and controls; the caller places them
        let mut anchored: Vec<Block> = Vec::new();

        // Parse paragraph content
        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    match name.as_str() {
                        "run" => {
                            let run_attrs = RunAttrs {
                                char_pr_id: get_attr_u32(&e, "charPrIDRef"),
                            };
                            buf.clear();
                            let run = self.parse_run(run_attrs, &mut paragraph, &mut anchored)?;
                            label = self.late_label.take().or(label);
                            if !run.text.is_empty() {
                                paragraph.content.push(InlineContent::Text(run));
                            }
                        }
                        "linesegarray" | "lineSeg" => {
                            // Line segment info - skip
                            buf.clear();
                            skip_element(&mut self.reader)?;
                        }
                        "ctrl" => {
                            // Control element (table, image, etc.)
                            buf.clear();
                            self.parse_control(&mut paragraph, &mut anchored)?;
                        }
                        _ => {}
                    }
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    if name == "p" {
                        break;
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        // The number is not in the paragraph's text; it is written in front of text that has
        // some (an empty numbered paragraph is counted but says nothing).
        if let Some(label) = label {
            let has_text = paragraph.content.iter().any(
                |item| matches!(item, InlineContent::Text(run) if !run.text.trim().is_empty()),
            );
            if has_text {
                paragraph
                    .content
                    .insert(0, InlineContent::Text(TextRun::new(format!("{label} "))));
            }
        }

        Ok((paragraph, anchored))
    }

    /// Parses a <hp:run> text run element, returning the text run and any images found.
    fn parse_run(
        &mut self,
        attrs: RunAttrs,
        paragraph: &mut Paragraph,
        anchored: &mut Vec<Block>,
    ) -> Result<TextRun> {
        let text_style = attrs
            .char_pr_id
            .and_then(|id| self.styles.get_char_style(id))
            .cloned()
            .unwrap_or_default();

        let mut text = String::new();
        let mut buf = Vec::new();
        let mut in_pic = false;
        let mut pic_floating = false; // Whether the current <hp:pic> floats over text
                                      // How many controls deep the reader is: their content (fields, notes, headers and
                                      // footers, hidden comments) is not this run's text.
        let mut ctrl_depth = 0usize;
        // How many runs deep: an object in this run may hold a paragraph list whose runs are its
        // own (a note, a header), and only this run's own `</hp:run>` ends it.
        let mut run_depth = 0usize;
        let mut in_text_element = false; // Track if we're inside <hp:t> element
                                         // A footnote or endnote (`hp:footNote` / `hp:endNote`) in this run's control: its text,
                                         // read from its paragraph list, goes in where the note is referenced.
        let mut in_note = false;
        let mut note_text = String::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    if name == "t" {
                        // Text content element - mark we're inside <hp:t>
                        in_text_element = true;
                    } else if name == "ctrl" {
                        // Control element (fieldBegin, fieldEnd, etc.) - skip its content
                        ctrl_depth += 1;
                    } else if name == "run" {
                        run_depth += 1;
                    } else if is_note(&name) && ctrl_depth == 1 && run_depth == 0 {
                        in_note = true;
                    } else if let (Some(place), 1, 0) =
                        (running_place(&name), ctrl_depth, run_depth)
                    {
                        buf.clear();
                        self.parse_running_head(place, &name)?;
                    } else if is_memo(&e) && ctrl_depth == 1 && run_depth == 0 {
                        let id = get_attr_string(&e, "id").unwrap_or_default();
                        buf.clear();
                        self.parse_memo(id)?;
                    } else if name == "fieldEnd" && ctrl_depth == 1 && run_depth == 0 {
                        // Only a memo's end divides the run; a hyperlink's leaves it whole.
                        if let Some(memo) = self.end_memo(&e) {
                            flush_text(&mut text, &text_style, paragraph);
                            self.place_memo(memo, paragraph);
                        }
                    } else if name == "subList" && in_note {
                        buf.clear();
                        note_text = self.parse_note_text()?;
                    } else if name == "pic" {
                        // Start of picture element
                        in_pic = true;
                        pic_floating = is_floating_pic(&e);
                    } else if in_pic && ctrl_depth == 0 && name == "img" {
                        // Look for binaryItemIDRef in <hc:img> element
                        if let Some(id) = get_attr_string(&e, "binaryItemIDRef") {
                            flush_text(&mut text, &text_style, paragraph);
                            paragraph.content.push(InlineContent::Image(
                                ImageRef::new(id).floating(pic_floating),
                            ));
                        }
                    } else if name == "secPr" {
                        self.note_section_properties(&e);
                    } else if name == "tbl" && ctrl_depth == 0 {
                        // Table inside run - parse and collect. A table inside a control (a
                        // header or footer, a note) belongs to that control, not to the body;
                        // the depth counters step over its runs like any other content there.
                        buf.clear();
                        self.parse_table(anchored)?;
                    } else if (name == "drawText" || name == "caption") && ctrl_depth == 0 {
                        // The text of a drawing object (a text box) or the caption of a
                        // drawing or picture. Its paragraphs have runs of their own: read
                        // here, the first `</hp:run>` among them would end this run, and text
                        // after the object in this run would be lost.
                        buf.clear();
                        self.parse_paragraph_list(&name, anchored)?;
                    }
                }
                Ok(Event::Empty(e)) => {
                    let name = get_local_name(&e);

                    if name == "t" {
                        // Empty text element - skip
                    } else if name == "fieldEnd" && ctrl_depth == 1 && run_depth == 0 {
                        // Only a memo's end divides the run; a hyperlink's leaves it whole.
                        if let Some(memo) = self.end_memo(&e) {
                            flush_text(&mut text, &text_style, paragraph);
                            self.place_memo(memo, paragraph);
                        }
                    } else if name == "secPr" {
                        self.note_section_properties(&e);
                    } else if (name == "nbSpace" || name == "fwSpace")
                        && in_text_element
                        && ctrl_depth == 0
                        && run_depth == 0
                    {
                        // A non-breaking space and a fixed-width space: the binary format's
                        // 0x1E and 0x1F, written as a space there too.
                        text.push(' ');
                    } else if name == "lineBreak" && ctrl_depth == 0 && run_depth == 0 {
                        // A line break inside `<hp:t>`: the binary format's 0x0A.
                        flush_text(&mut text, &text_style, paragraph);
                        paragraph.content.push(InlineContent::LineBreak);
                    } else if name == "tab" && ctrl_depth == 0 && run_depth == 0 {
                        // <hp:tab/> is a layout tab (often a TOC leader between a title
                        // and its page number). Markdown has no tab concept, so emit a
                        // single space to preserve the word boundary instead of letting
                        // the surrounding text collapse together (e.g. `재고관리1`).
                        text.push(' ');
                    } else if in_pic && ctrl_depth == 0 && name == "img" {
                        // Look for binaryItemIDRef in <hc:img/> element
                        if let Some(id) = get_attr_string(&e, "binaryItemIDRef") {
                            flush_text(&mut text, &text_style, paragraph);
                            paragraph.content.push(InlineContent::Image(
                                ImageRef::new(id).floating(pic_floating),
                            ));
                        }
                    }
                }
                Ok(Event::Text(t)) if in_text_element && ctrl_depth == 0 && run_depth == 0 => {
                    // Only capture text inside <hp:t> elements, not inside control elements
                    text.push_str(&decode_text(&t));
                }
                // Entity references (`&amp;`, `&#NN;`) are separate events in
                // quick-xml 0.40+; resolve them into the same text buffer.
                Ok(Event::GeneralRef(r))
                    if in_text_element && ctrl_depth == 0 && run_depth == 0 =>
                {
                    text.push_str(&resolve_general_ref(&r));
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    if name == "t" {
                        in_text_element = false;
                    } else if name == "ctrl" {
                        ctrl_depth = ctrl_depth.saturating_sub(1);
                    } else if is_note(&name) && in_note {
                        in_note = false;
                        if !note_text.is_empty() {
                            flush_text(&mut text, &text_style, paragraph);
                            paragraph
                                .content
                                .push(note_content(&name, std::mem::take(&mut note_text)));
                        }
                    } else if name == "pic" {
                        in_pic = false;
                        pic_floating = false;
                    } else if name == "run" {
                        if run_depth == 0 {
                            break;
                        }
                        run_depth -= 1;
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(TextRun::with_style(text, text_style))
    }

    /// Reads the section properties (`hp:secPr`): the numbering its outline paragraphs are
    /// counted by.
    fn note_section_properties(&mut self, e: &quick_xml::events::BytesStart) {
        if let Some(id) = get_attr_u32(e, "outlineShapeIDRef") {
            let open = self.open_head.take();
            self.late_label = self.numbering.name_outline(id, open.as_ref(), self.styles);
        }
    }

    /// Reads a memo: a `<hp:fieldBegin type="MEMO">` holding the author among its parameters
    /// and what it says in a paragraph list. It is about the text up to its `<hp:fieldEnd>`,
    /// and is placed there.
    fn parse_memo(&mut self, id: String) -> Result<()> {
        let mut comment = Comment::default();
        let mut author = String::new();
        let mut in_author = false;
        let mut buf = Vec::new();
        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => match get_local_name(&e).as_str() {
                    "stringParam" => {
                        in_author = get_attr_string(&e, "name").as_deref() == Some("Author");
                    }
                    "subList" => {
                        buf.clear();
                        comment.text = self.parse_note_text()?;
                    }
                    _ => {}
                },
                Ok(Event::Text(t)) if in_author => author.push_str(&decode_text(&t)),
                Ok(Event::GeneralRef(r)) if in_author => {
                    author.push_str(&resolve_general_ref(&r));
                }
                Ok(Event::End(e)) => match get_local_name_end(&e).as_str() {
                    "stringParam" => in_author = false,
                    "fieldBegin" => break,
                    _ => {}
                },
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }
        let author = author.trim();
        comment.author = (!author.is_empty()).then(|| author.to_string());
        if !comment.text.is_empty() {
            let begun = self.memos_begun;
            self.memos_begun += 1;
            self.open_memos.push(OpenMemo { id, begun, comment });
        }
        Ok(())
    }

    /// Takes the memo whose field ends here, if the field is a memo's.
    fn end_memo(&mut self, end: &quick_xml::events::BytesStart) -> Option<OpenMemo> {
        let id = get_attr_string(end, "beginIDRef")?;
        let at = self.open_memos.iter().position(|memo| memo.id == id)?;
        Some(self.open_memos.remove(at))
    }

    fn place_memo(&mut self, memo: OpenMemo, paragraph: &mut Paragraph) {
        self.memo_order
            .place(&mut paragraph.content, memo.begun, memo.comment);
    }

    /// Parses a <hp:ctrl> control element.
    ///
    /// Handles various control types:
    /// - pic: Pictures/images
    /// - eqEdit: Equations (mathematical formulas)
    /// - fn: Footnotes
    /// - en: Endnotes
    /// - tbl: Tables
    fn parse_control(
        &mut self,
        paragraph: &mut Paragraph,
        anchored: &mut Vec<Block>,
    ) -> Result<()> {
        let mut buf = Vec::new();
        let mut in_pic = false;
        let mut pic_floating = false;
        let mut in_equation = false;
        let mut in_footnote = false;
        let mut equation_script = String::new();
        let mut footnote_text = String::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    match name.as_str() {
                        "pic" => {
                            in_pic = true;
                            pic_floating = is_floating_pic(&e);
                        }
                        "eqEdit" | "equation" => in_equation = true,
                        name if is_note(name) => in_footnote = true,
                        "fieldBegin" if is_memo(&e) => {
                            let id = get_attr_string(&e, "id").unwrap_or_default();
                            buf.clear();
                            self.parse_memo(id)?;
                        }
                        "fieldEnd" => {
                            if let Some(memo) = self.end_memo(&e) {
                                self.place_memo(memo, paragraph);
                            }
                        }
                        "header" | "footer" => {
                            if let Some(place) = running_place(&name) {
                                buf.clear();
                                self.parse_running_head(place, &name)?;
                            }
                        }
                        "tbl" => {
                            // Table inside control - parse and collect
                            buf.clear();
                            self.parse_table(anchored)?;
                        }
                        "img" if in_pic => {
                            // Look for binaryItemIDRef attribute in <hc:img> element
                            if let Some(id) = get_attr_string(&e, "binaryItemIDRef") {
                                paragraph.content.push(InlineContent::Image(
                                    ImageRef::new(id).floating(pic_floating),
                                ));
                            }
                        }
                        "script" if in_equation => {
                            // Equation script content will be in text node
                        }
                        "subList" if in_footnote => {
                            // Footnote content is in subList > p elements
                            buf.clear();
                            footnote_text = self.parse_note_text()?;
                        }
                        _ => {}
                    }
                }
                Ok(Event::Empty(e)) => {
                    let name = get_local_name(&e);

                    if name == "fieldEnd" {
                        if let Some(memo) = self.end_memo(&e) {
                            self.place_memo(memo, paragraph);
                        }
                    } else if in_pic && name == "img" {
                        // Look for binaryItemIDRef attribute in <hc:img/> element
                        if let Some(id) = get_attr_string(&e, "binaryItemIDRef") {
                            paragraph.content.push(InlineContent::Image(
                                ImageRef::new(id).floating(pic_floating),
                            ));
                        }
                    }
                }
                Ok(Event::Text(t)) if in_equation => {
                    // Collect equation script text
                    equation_script.push_str(&decode_text(&t));
                }
                Ok(Event::GeneralRef(r)) if in_equation => {
                    equation_script.push_str(&resolve_general_ref(&r));
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    match name.as_str() {
                        "pic" => {
                            in_pic = false;
                            pic_floating = false;
                        }
                        "eqEdit" | "equation" => {
                            // Equation text is captured for the whole `in_equation`
                            // span, so with trim_text(false) it can pick up
                            // inter-element indentation; trim the assembled script.
                            let script = std::mem::take(&mut equation_script);
                            let script = script.trim();
                            if !script.is_empty() {
                                let eq = Equation::new(script.to_string());
                                paragraph.content.push(InlineContent::Equation(eq));
                            }
                            in_equation = false;
                        }
                        name if is_note(name) => {
                            if !footnote_text.is_empty() {
                                paragraph
                                    .content
                                    .push(note_content(name, std::mem::take(&mut footnote_text)));
                            }
                            in_footnote = false;
                        }
                        "ctrl" => break,
                        _ => {}
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(())
    }

    /// The text of a note's or memo's `<hp:subList>` on one line, up to the `</hp:subList>`
    /// that ends it (one inside it, a table cell's, does not): what its text elements and its
    /// equations' scripts hold, its paragraphs separated by a space.
    fn parse_note_text(&mut self) -> Result<String> {
        let mut text = String::new();
        let mut buf = Vec::new();
        let mut depth = 1usize;
        let mut in_text = false;

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => match get_local_name(&e).as_str() {
                    "subList" => depth += 1,
                    "t" => in_text = true,
                    "script" => {
                        in_text = true;
                        text.push(' ');
                    }
                    _ => {}
                },
                Ok(Event::Empty(e)) => {
                    let name = get_local_name(&e);
                    if matches!(name.as_str(), "lineBreak" | "tab" | "nbSpace" | "fwSpace") {
                        text.push(' ');
                    }
                }
                Ok(Event::Text(t)) if in_text => text.push_str(&decode_text(&t)),
                Ok(Event::GeneralRef(r)) if in_text => text.push_str(&resolve_general_ref(&r)),
                Ok(Event::End(e)) => match get_local_name_end(&e).as_str() {
                    "subList" => {
                        depth -= 1;
                        if depth == 0 {
                            break;
                        }
                    }
                    "t" => in_text = false,
                    "script" => {
                        in_text = false;
                        text.push(' ');
                    }
                    "p" => text.push(' '),
                    _ => {}
                },
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(text.split_whitespace().collect::<Vec<_>>().join(" "))
    }

    /// Parses the paragraphs of an element that holds a paragraph list -- a `<hp:drawText>`
    /// (a text box), a drawing's `<hp:caption>`, a header or a footer -- into `anchored`, each followed by what
    /// it anchors.
    fn parse_paragraph_list(&mut self, element: &str, anchored: &mut Vec<Block>) -> Result<()> {
        // A paragraph list nested past the bound is skipped, as a table is.
        if self.paragraph_list_depth >= MAX_TABLE_NESTING {
            return skip_element(&mut self.reader);
        }
        self.paragraph_list_depth += 1;
        let result = self.parse_paragraph_list_inner(element, anchored);
        self.paragraph_list_depth -= 1;
        result
    }

    fn parse_paragraph_list_inner(
        &mut self,
        element: &str,
        anchored: &mut Vec<Block>,
    ) -> Result<()> {
        let mut buf = Vec::new();
        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) if get_local_name(&e) == "p" => {
                    let attrs = ParaAttrs {
                        para_pr_id: get_attr_u32(&e, "paraPrIDRef"),
                    };
                    buf.clear();
                    let (para, inner) = self.parse_paragraph(attrs)?;
                    anchored.push(Block::Paragraph(para));
                    anchored.extend(inner);
                }
                Ok(Event::End(e)) if get_local_name_end(&e) == element => break,
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }
        Ok(())
    }

    /// Parses a <hp:tbl> table element into `out`: the table, and the paragraphs of its caption
    /// before it when the caption is set above or to its left, after it otherwise.
    fn parse_table(&mut self, out: &mut Vec<Block>) -> Result<()> {
        // A table nested past the bound is skipped, not read: the recursion over a hostile
        // document's element nesting stays finite.
        if self.table_depth >= MAX_TABLE_NESTING {
            return skip_element(&mut self.reader);
        }
        self.table_depth += 1;
        let parsed = self.parse_table_inner();
        self.table_depth -= 1;
        let (table, caption, caption_first) = parsed?;
        if caption_first {
            out.extend(caption);
            out.push(Block::Table(table));
        } else {
            out.push(Block::Table(table));
            out.extend(caption);
        }
        Ok(())
    }

    /// The table, its caption's blocks, and whether the caption comes first.
    fn parse_table_inner(&mut self) -> Result<(Table, Vec<Block>, bool)> {
        let mut table = Table::new();
        let mut caption = Vec::new();
        let mut caption_first = false;
        let mut buf = Vec::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    if name == "tr" {
                        buf.clear();
                        let row = self.parse_table_row()?;
                        table.rows.push(row);
                    } else if name == "caption" {
                        // The caption is a paragraph list of its own, outside the rows, and
                        // may hold tables (a colour key drawn as small inline boxes). Read
                        // as rows, their rows would join this table and their closing
                        // `</hp:tbl>` would end it early. It is read as paragraphs, as the
                        // caption of a picture is, set where its `side` puts it.
                        caption_first = matches!(
                            get_attr_string(&e, "side").as_deref(),
                            Some("TOP") | Some("LEFT")
                        );
                        buf.clear();
                        self.parse_paragraph_list("caption", &mut caption)?;
                    }
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    if name == "tbl" {
                        break;
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        // Mark first row as header if it exists
        if !table.rows.is_empty() {
            table.has_header = true;
        }

        Ok((table, caption, caption_first))
    }

    /// Parses a <hp:tr> table row element.
    fn parse_table_row(&mut self) -> Result<TableRow> {
        let mut row = TableRow::new();
        let mut buf = Vec::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    if name == "tc" {
                        let border_fill = get_attr_u32(&e, "borderFillIDRef");
                        buf.clear();
                        let cell = self.parse_table_cell(border_fill)?;
                        row.cells.push(cell);
                    }
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    if name == "tr" {
                        break;
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        Ok(row)
    }

    /// Parses a <hp:tc> table cell element.
    fn parse_table_cell(&mut self, border_fill: Option<u32>) -> Result<TableCell> {
        let mut rowspan: u32 = 1;
        let mut colspan: u32 = 1;
        let mut paragraphs: Vec<Paragraph> = Vec::new();
        let mut nested_tables: Vec<Table> = Vec::new();
        let mut buf = Vec::new();

        loop {
            match self.reader.read_event_into(&mut buf) {
                Ok(Event::Start(e)) => {
                    let name = get_local_name(&e);

                    // Cell content is in subList > p
                    if name == "p" {
                        let para_attrs = ParaAttrs {
                            para_pr_id: get_attr_u32(&e, "paraPrIDRef"),
                        };
                        buf.clear();
                        let (para, anchored) = self.parse_paragraph(para_attrs)?;
                        // Don't filter empty paragraphs here — renderer handles it.
                        // This matches HWP5 cell parsing behavior.
                        paragraphs.push(para);
                        // A table anchored in a cell's paragraph is nested in the cell; a text
                        // box's paragraphs follow the paragraph that anchors them.
                        for block in anchored {
                            match block {
                                Block::Paragraph(p) => paragraphs.push(p),
                                Block::Table(t) => nested_tables.push(t),
                            }
                        }
                    }
                }
                Ok(Event::Empty(e)) => {
                    let name = get_local_name(&e);

                    // cellSpan element contains colspan/rowspan as attributes
                    if name == "cellSpan" {
                        // A declared span is read the way HTML reads one: past the bound,
                        // as the bound (`unparser_shared::grid`).
                        if let Some(cs) = get_attr_u32(&e, "colSpan") {
                            colspan = cs.min(MAX_COL_SPAN);
                        }
                        if let Some(rs) = get_attr_u32(&e, "rowSpan") {
                            rowspan = rs.min(MAX_ROW_SPAN);
                        }
                    }
                }
                Ok(Event::End(e)) => {
                    let name = get_local_name_end(&e);
                    if name == "tc" {
                        break;
                    }
                }
                Ok(Event::Eof) => break,
                Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
                _ => {}
            }
            buf.clear();
        }

        let mut cell = TableCell::merged(rowspan, colspan);
        cell.content = paragraphs;
        cell.nested_tables = nested_tables;
        if let Some(fill) = border_fill.and_then(|id| self.styles.border_fill(id)) {
            cell.background_color = fill.color.clone();
            cell.has_diagonal = fill.has_diagonal;
        }
        Ok(cell)
    }
}

/// Gets the local name of an element (without namespace prefix).
fn get_local_name(e: &quick_xml::events::BytesStart) -> String {
    e.local_name().as_ref().to_string()
}

fn get_local_name_end(e: &quick_xml::events::BytesEnd) -> String {
    e.local_name().as_ref().to_string()
}

/// Gets a u32 attribute value.
fn get_attr_u32(e: &quick_xml::events::BytesStart, name: &str) -> Option<u32> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            return attr.value.parse().ok();
        }
    }
    None
}

/// Gets a string attribute value.
fn get_attr_string(e: &quick_xml::events::BytesStart, name: &str) -> Option<String> {
    for attr in e.attributes().flatten() {
        if attr.key.as_ref() == name {
            return Some(attr.value.to_string());
        }
    }
    None
}

/// Returns true if a `<hp:pic>` `textWrap` value denotes a floating object that
/// is layered over/under the text rather than embedded in the text flow.
///
/// `IN_FRONT_OF_TEXT`/`BEHIND_TEXT` are stamps, signatures, and watermarks that
/// must not glue to adjacent text. Other wraps (e.g. `SQUARE`, default) keep the
/// existing inline behaviour to avoid regressing embedded illustrations.
fn is_floating_pic(e: &quick_xml::events::BytesStart) -> bool {
    matches!(
        get_attr_string(e, "textWrap").as_deref(),
        Some("IN_FRONT_OF_TEXT") | Some("BEHIND_TEXT")
    )
}

/// Whether an element is a footnote, an endnote or a hidden comment: `hp:footNote`,
/// `hp:endNote` and `hp:hiddenComment` in OWPML, and the short names older writers use.
fn is_note(name: &str) -> bool {
    matches!(
        name,
        "footNote" | "endNote" | "fn" | "footnote" | "en" | "endnote" | HIDDEN_COMMENT
    )
}

/// A remark on the text that is not printed.
const HIDDEN_COMMENT: &str = "hiddenComment";

/// What the text of an element [`is_note`] accepts is, by the element's name.
fn note_content(name: &str, text: String) -> InlineContent {
    if name == HIDDEN_COMMENT {
        InlineContent::Comment(Comment { text, author: None })
    } else {
        InlineContent::Footnote(text)
    }
}

/// Whether a field is a memo (a comment on the text).
fn is_memo(e: &quick_xml::events::BytesStart) -> bool {
    get_local_name(e) == "fieldBegin" && get_attr_string(e, "type").as_deref() == Some("MEMO")
}

/// Which running head a control is, if it is one.
fn running_place(name: &str) -> Option<RunningPlace> {
    match name {
        "header" => Some(RunningPlace::Header),
        "footer" => Some(RunningPlace::Footer),
        _ => None,
    }
}

/// Skips an element and all its children.
fn skip_element(reader: &mut Reader<&[u8]>) -> Result<()> {
    let mut depth = 1;
    let mut buf = Vec::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(_)) => depth += 1,
            Ok(Event::End(_)) => {
                depth -= 1;
                if depth == 0 {
                    break;
                }
            }
            Ok(Event::Eof) => break,
            Err(e) => return Err(crate::error::Error::XmlParse(e.to_string())),
            _ => {}
        }
        buf.clear();
    }

    Ok(())
}

/// Moves the text gathered so far in a run into `paragraph` as a run of its own, so that what
/// comes next in the run -- a line break, a picture -- keeps its place after it.
fn flush_text(text: &mut String, style: &TextStyle, paragraph: &mut Paragraph) {
    if !text.is_empty() {
        paragraph
            .content
            .push(InlineContent::Text(TextRun::with_style(
                std::mem::take(text),
                style.clone(),
            )));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::InlineContent;

    #[test]
    fn a_picture_caption_keeps_the_following_run_and_paragraph() {
        let xml = r#"<hs:sec xmlns:hs="http://www.hancom.co.kr/hwpml/2011/section"
            xmlns:hp="http://www.hancom.co.kr/hwpml/2011/paragraph"
            xmlns:hc="http://www.hancom.co.kr/hwpml/2011/core"><hp:p>
          <hp:run><hp:t>도서관은 겨울에도 </hp:t></hp:run>
          <hp:run><hp:pic textWrap="SQUARE"><hc:img binaryItemIDRef="BIN0001"/>
            <hp:pos treatAsChar="0"/><hp:caption side="BOTTOM"><hp:subList>
              <hp:p><hp:run><hp:t>그림 1. 야간 개관 안내</hp:t></hp:run></hp:p>
            </hp:subList></hp:caption></hp:pic></hp:run>
          <hp:run><hp:t>저녁까지 문을 연다.</hp:t></hp:run></hp:p>
          <hp:p><hp:run><hp:t>안내문은 입구에 있다.</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        let [Block::Paragraph(host), Block::Paragraph(caption), Block::Paragraph(next)] =
            section.content.as_slice()
        else {
            panic!("expected the host, caption and next paragraph");
        };
        assert_eq!(host.plain_text(), "도서관은 겨울에도 저녁까지 문을 연다.");
        assert!(matches!(
            host.content.as_slice(),
            [InlineContent::Text(_), InlineContent::Image(image), InlineContent::Text(_)]
                if image.id == "BIN0001"
        ));
        assert_eq!(caption.plain_text(), "그림 1. 야간 개관 안내");
        assert_eq!(next.plain_text(), "안내문은 입구에 있다.");
    }

    /// Collects the text of every `InlineContent::Text` run in the first
    /// paragraph of a parsed section, preserving order.
    fn run_texts(xml: &str) -> Vec<String> {
        let styles = StyleRegistry::new();
        let section = parse_section(xml, 0, &styles).expect("section must parse");
        let para = section
            .content
            .iter()
            .find_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .expect("a paragraph");
        para.content
            .iter()
            .filter_map(|c| match c {
                InlineContent::Text(run) => Some(run.text.clone()),
                _ => None,
            })
            .collect()
    }

    /// A line break inside `<hp:t>` and a picture between two pieces of a run's text stay where
    /// they are among the run's text, as the binary format's reader keeps them.
    #[test]
    fn a_line_break_and_a_picture_keep_their_place_in_a_run() {
        let xml = r#"<hs:sec xmlns:hp="x" xmlns:hc="y"><hp:p><hp:run><hp:t>first<hp:lineBreak/>second </hp:t><hp:pic><hc:img binaryItemIDRef="B1"/></hp:pic><hp:t>third</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        let [Block::Paragraph(p)] = section.content.as_slice() else {
            panic!("expected one paragraph");
        };
        let shape: Vec<String> = p
            .content
            .iter()
            .map(|c| match c {
                InlineContent::Text(t) => t.text.clone(),
                InlineContent::LineBreak => "<br>".to_string(),
                InlineContent::Image(i) => format!("<img {}>", i.id),
                other => format!("{other:?}"),
            })
            .collect();
        assert_eq!(shape, ["first", "<br>", "second ", "<img B1>", "third"]);
    }

    /// A non-breaking space and a fixed-width space are spaces between words, as the binary
    /// format's reader writes its 0x1E and 0x1F.
    #[test]
    fn a_non_breaking_and_a_fixed_width_space_are_spaces() {
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:t>【<hp:fwSpace/>선거범죄<hp:nbSpace/>유형별】</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        assert_eq!(paragraph_texts(&section.content), ["【 선거범죄 유형별】"]);
    }

    /// A header's or footer's picture is part of the page, not of the paragraph that anchors the
    /// control: it stays out of the body, as the control's text does.
    #[test]
    fn a_picture_in_a_footer_is_not_in_the_body() {
        let xml = r#"<hs:sec xmlns:hp="x" xmlns:hc="y"><hp:p><hp:run><hp:ctrl><hp:footer><hp:subList><hp:p><hp:run><hp:pic><hc:img binaryItemIDRef="LOGO"/></hp:pic><hp:t>page</hp:t></hp:run></hp:p></hp:subList></hp:footer></hp:ctrl><hp:t>body</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        let [Block::Paragraph(p)] = section.content.as_slice() else {
            panic!("expected one paragraph");
        };
        assert!(
            !p.content
                .iter()
                .any(|c| matches!(c, InlineContent::Image(_))),
            "{:?}",
            p.content
        );
        assert_eq!(p.plain_text(), "body");
    }

    /// A table, a text box and a picture's caption inside a footer belong to the footer:
    /// none of their text or pictures reaches the body, and the run goes on after it.
    #[test]
    fn a_table_and_a_text_box_in_a_footer_are_not_in_the_body() {
        let xml = r#"<hs:sec xmlns:hp="x" xmlns:hc="y"><hp:p><hp:run><hp:ctrl><hp:footer><hp:subList><hp:p><hp:run><hp:tbl rowCnt="1" colCnt="1"><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:pic><hc:img binaryItemIDRef="LOGO"/></hp:pic><hp:t>cell</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl><hp:rect><hp:drawText><hp:subList><hp:p><hp:run><hp:t>box</hp:t></hp:run></hp:p></hp:subList></hp:drawText></hp:rect><hp:pic><hc:img binaryItemIDRef="MARK"/><hp:caption side="BOTTOM"><hp:subList><hp:p><hp:run><hp:t>caption</hp:t></hp:run></hp:p></hp:subList></hp:caption></hp:pic></hp:run></hp:p></hp:subList></hp:footer></hp:ctrl><hp:t>body</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        let [Block::Paragraph(p)] = section.content.as_slice() else {
            panic!(
                "expected only the body paragraph, got {:?}",
                section.content
            );
        };
        assert!(
            !p.content
                .iter()
                .any(|c| matches!(c, InlineContent::Image(_))),
            "{:?}",
            p.content
        );
        assert_eq!(p.plain_text(), "body");
    }

    /// A run that anchors an object holding a paragraph list -- a note, a header or footer, a
    /// hidden comment -- goes on after it: the list's own runs do not end it.
    #[test]
    fn a_run_goes_on_after_a_control_that_holds_paragraphs() {
        for (open, close) in [
            (
                "<hp:ctrl><hp:footNote number=\"1\">",
                "</hp:footNote></hp:ctrl>",
            ),
            (
                "<hp:ctrl><hp:endNote number=\"1\">",
                "</hp:endNote></hp:ctrl>",
            ),
            (
                "<hp:ctrl><hp:header applyPageType=\"BOTH\">",
                "</hp:header></hp:ctrl>",
            ),
            (
                "<hp:ctrl><hp:footer applyPageType=\"BOTH\">",
                "</hp:footer></hp:ctrl>",
            ),
            (
                "<hp:ctrl><hp:hiddenComment>",
                "</hp:hiddenComment></hp:ctrl>",
            ),
        ] {
            let xml = format!(
                "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:t>before </hp:t>{open}<hp:subList><hp:p>                 <hp:run><hp:t>inside</hp:t></hp:run></hp:p></hp:subList>{close}<hp:t>after</hp:t>                 </hp:run></hp:p><hp:p><hp:run><hp:t>next</hp:t></hp:run></hp:p></hs:sec>"
            );
            let section =
                parse_section(&xml, 0, &StyleRegistry::new()).expect("section must parse");
            assert_eq!(
                paragraph_texts(&section.content),
                ["before after", "next"],
                "{open}"
            );
        }
    }

    /// A rectangle holding a text box with `text`, as Hancom writes one (abridged).
    fn text_box(text: &str) -> String {
        format!(
            "<hp:rect><hp:drawText><hp:subList><hp:p><hp:run><hp:t>{text}</hp:t></hp:run></hp:p>\
             </hp:subList></hp:drawText><hp:shapeComment>box</hp:shapeComment></hp:rect>"
        )
    }

    fn paragraph_texts(blocks: &[Block]) -> Vec<String> {
        blocks
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.plain_text()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn text_after_a_text_box_in_the_same_run_is_kept() {
        // A label box anchored in the middle of a word, as in a government press release.
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:t>특성 고</hp:t>{}<hp:t>려 실무 연계</hp:t></hp:run></hp:p>\
             <hp:p><hp:run><hp:t>next</hp:t></hp:run></hp:p></hs:sec>",
            text_box("붙임 1")
        );
        let section = parse_section(&xml, 0, &StyleRegistry::new()).expect("section must parse");
        assert_eq!(
            paragraph_texts(&section.content),
            ["특성 고려 실무 연계", "붙임 1", "next"]
        );
    }

    #[test]
    fn text_after_a_captioned_drawing_in_the_same_run_is_kept() {
        let xml = "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:t>before </hp:t><hp:rect>\
            <hp:drawText><hp:subList><hp:p><hp:run><hp:t>label</hp:t></hp:run></hp:p></hp:subList></hp:drawText>\
            <hp:caption side=\"RIGHT\"><hp:subList><hp:p><hp:run><hp:t>caption</hp:t></hp:run></hp:p></hp:subList></hp:caption>\
            </hp:rect><hp:t>after</hp:t></hp:run></hp:p></hs:sec>";
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        assert_eq!(
            paragraph_texts(&section.content),
            ["before after", "label", "caption"]
        );
    }

    #[test]
    fn a_text_box_in_a_cell_adds_paragraphs_to_the_cell() {
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:tbl><hp:tr><hp:tc><hp:subList>\
             <hp:p><hp:run><hp:t>a</hp:t>{}<hp:t>b</hp:t></hp:run></hp:p>\
             </hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p></hs:sec>",
            text_box("box")
        );
        let section = parse_section(&xml, 0, &StyleRegistry::new()).expect("section must parse");
        let cell = &table_of(&section).rows[0].cells[0];
        let texts: Vec<String> = cell.content.iter().map(|p| p.plain_text()).collect();
        assert_eq!(texts, ["ab", "box"]);
    }

    #[test]
    fn a_table_in_the_caption_does_not_end_the_table() {
        // Government press releases draw a colour key in the caption as 1x1 inline tables.
        let key = "<hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run/></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl>";
        let section = parse_section(&captioned_table("", key), 0, &StyleRegistry::new())
            .expect("section must parse");
        // The key's boxes are tables of the caption; the table itself keeps its rows.
        let tables: Vec<Vec<Vec<String>>> = section
            .content
            .iter()
            .filter_map(|b| match b {
                Block::Table(t) => Some(
                    t.rows
                        .iter()
                        .map(|r| r.cells.iter().map(|c| c.plain_text()).collect())
                        .collect(),
                ),
                _ => None,
            })
            .collect();
        assert!(
            tables.contains(&vec![
                vec!["type".to_string(), "count".to_string()],
                vec!["total".to_string(), "8,192".to_string()]
            ]),
            "{tables:?}"
        );
        assert!(
            tables.iter().all(|t| t.len() != 1 || t[0] == [""]),
            "{tables:?}"
        );
    }

    /// A table whose caption, with a `side` of `side`, reads `key {inline} totals`, over the
    /// rows `type | count` and `total | 8,192`.
    fn captioned_table(side: &str, inline: &str) -> String {
        let row = |a: &str, b: &str| {
            format!(
                "<hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>{a}</hp:t></hp:run></hp:p></hp:subList></hp:tc>                 <hp:tc><hp:subList><hp:p><hp:run><hp:t>{b}</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr>"
            )
        };
        format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:tbl>             <hp:caption {side}><hp:subList><hp:p><hp:run><hp:t>key </hp:t>{inline}<hp:t> totals</hp:t></hp:run></hp:p></hp:subList></hp:caption>             {}{}</hp:tbl></hp:run></hp:p></hs:sec>",
            row("type", "count"),
            row("total", "8,192"),
        )
    }

    /// The caption of a table is text of the document: it is read as a paragraph, before the
    /// table when set above it, after it when set below.
    #[test]
    fn a_table_caption_is_a_paragraph_where_its_side_puts_it() {
        let order = |side: &str| -> Vec<String> {
            let section = parse_section(&captioned_table(side, ""), 0, &StyleRegistry::new())
                .expect("section must parse");
            section
                .content
                .iter()
                .map(|b| match b {
                    Block::Paragraph(p) => p.plain_text(),
                    Block::Table(_) => "<table>".to_string(),
                })
                .filter(|t| !t.is_empty())
                .collect()
        };
        assert_eq!(order(r#"side="TOP""#), ["key  totals", "<table>"]);
        assert_eq!(order(r#"side="LEFT""#), ["key  totals", "<table>"]);
        assert_eq!(order(r#"side="BOTTOM""#), ["<table>", "key  totals"]);
        assert_eq!(order(""), ["<table>", "key  totals"]);
    }

    #[test]
    fn a_declared_cell_span_past_the_bound_is_read_as_the_bound() {
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:tbl><hp:tr><hp:tc><hp:cellSpan colSpan="4294967295" rowSpan="4294967295"/><hp:subList><hp:p><hp:run><hp:t>a</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).expect("section must parse");
        let cell = section
            .content
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => t.rows.first().and_then(|r| r.cells.first()),
                _ => None,
            })
            .expect("a table cell");
        assert_eq!((cell.colspan, cell.rowspan), (MAX_COL_SPAN, MAX_ROW_SPAN));
    }

    /// A cell `text` with, after it, a paragraph anchoring `inner` (a `<hp:tbl>` as XML).
    fn cell_xml(text: &str, inner: &str) -> String {
        format!(
            "<hp:tc><hp:subList><hp:p><hp:run><hp:t>{text}</hp:t></hp:run></hp:p>\
             <hp:p><hp:run>{inner}</hp:run></hp:p></hp:subList></hp:tc>"
        )
    }

    fn table_of(section: &Section) -> &Table {
        section
            .content
            .iter()
            .find_map(|b| match b {
                Block::Table(t) => Some(t),
                _ => None,
            })
            .expect("a table")
    }

    #[test]
    fn a_table_nested_in_a_cell_is_kept_as_a_table_of_the_cell() {
        let inner = "<hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>inner</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl>";
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:tbl><hp:tr>{}<hp:tc><hp:subList><hp:p><hp:run><hp:t>beside</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p></hs:sec>",
            cell_xml("outer", inner)
        );
        let section = parse_section(&xml, 0, &StyleRegistry::new()).expect("section must parse");
        let table = table_of(&section);
        // Only the outer table is a block of the section: the nested one belongs to its cell.
        let tables = section
            .content
            .iter()
            .filter(|b| matches!(b, Block::Table(_)))
            .count();
        assert_eq!(tables, 1);
        assert_eq!(table.rows[0].cells.len(), 2);
        assert_eq!(table.rows[0].cells[0].plain_text().trim(), "outer");
        let nested = &table.rows[0].cells[0].nested_tables;
        assert_eq!(nested.len(), 1, "the nested table must not be dropped");
        assert_eq!(nested[0].rows[0].cells[0].plain_text(), "inner");
    }

    #[test]
    fn tables_nested_past_the_bound_are_skipped_not_overflowed() {
        // MAX_TABLE_NESTING + 3 tables, each in the cell of the one above.
        let levels = MAX_TABLE_NESTING + 3;
        let mut xml = String::from("<hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>leaf</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl>");
        for n in 0..levels {
            xml = format!(
                "<hp:tbl><hp:tr>{}</hp:tr></hp:tbl>",
                cell_xml(&format!("level {n}"), &xml)
            );
        }
        let xml = format!("<hs:sec xmlns:hp=\"x\"><hp:p><hp:run>{xml}</hp:run></hp:p></hs:sec>");
        let section = parse_section(&xml, 0, &StyleRegistry::new()).expect("section must parse");
        let mut depth = 0;
        let mut table = table_of(&section);
        while let Some(next) = table.rows[0].cells[0].nested_tables.first() {
            table = next;
            depth += 1;
        }
        // The outermost table is at depth 0; the bound is how many tables deep the parser goes.
        assert_eq!(depth + 1, MAX_TABLE_NESTING);
    }

    // === Paragraph numbers ===

    /// A header holding one numbering (`1.` `가.`), one bullet, and paragraph shapes 0 to 4:
    /// plain, first and second level of the numbering, the bullet, and an outline.
    const HEADER: &str = r#"<hh:head xmlns:hh="x"><hh:refList>
        <hh:numberings itemCnt="1"><hh:numbering id="1" start="0">
          <hh:paraHead start="1" level="1" align="LEFT" numFormat="DIGIT" charPrIDRef="4294967295" checkable="0">^1.</hh:paraHead>
          <hh:paraHead start="1" level="2" align="LEFT" numFormat="HANGUL_SYLLABLE" charPrIDRef="4294967295" checkable="0">^2.</hh:paraHead>
        </hh:numbering></hh:numberings>
        <hh:bullets itemCnt="1"><hh:bullet id="1" char="●" useImage="0">
          <hh:paraHead level="0" align="LEFT" charPrIDRef="4294967295"/>
        </hh:bullet></hh:bullets>
        <hh:paraProperties itemCnt="5">
          <hh:paraPr id="0"><hh:heading type="NONE" idRef="0" level="0"/></hh:paraPr>
          <hh:paraPr id="1"><hh:heading type="NUMBER" idRef="1" level="0"/></hh:paraPr>
          <hh:paraPr id="2"><hh:heading type="NUMBER" idRef="1" level="1"/></hh:paraPr>
          <hh:paraPr id="3"><hh:heading type="BULLET" idRef="1" level="0"/></hh:paraPr>
          <hh:paraPr id="4"><hh:heading type="OUTLINE" idRef="0" level="0"/></hh:paraPr>
        </hh:paraProperties></hh:refList></hh:head>"#;

    fn styles_of(header: &str) -> StyleRegistry {
        let mut registry = StyleRegistry::new();
        crate::hwpx::styles::parse_styles(header, &mut registry).expect("header parses");
        registry
    }

    fn paragraph_xml(shape: u32, text: &str) -> String {
        format!("<hp:p paraPrIDRef=\"{shape}\"><hp:run><hp:t>{text}</hp:t></hp:run></hp:p>")
    }

    fn section_texts(xml: &str, styles: &StyleRegistry) -> Vec<String> {
        let section = parse_section(xml, 0, styles).expect("section parses");
        section
            .content
            .iter()
            .filter_map(|b| match b {
                Block::Paragraph(p) => Some(p.plain_text()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_cell_has_the_background_and_the_diagonal_of_the_header() {
        let fill = |id: u32, slash: &str, line: &str, color: &str| {
            format!(
                r##"<hh:borderFill id="{id}"><hh:slash type="{slash}" Crooked="0"/><hh:backSlash type="NONE"/><hh:diagonal type="{line}" width="0.1 mm" color="#000000"/><hc:fillBrush><hc:winBrush faceColor="{color}" hatchColor="#999999" alpha="0"/></hc:fillBrush></hh:borderFill>"##
            )
        };
        let styles = styles_of(&format!(
            "<hh:head xmlns:hh=\"x\" xmlns:hc=\"y\"><hh:borderFills>{}{}{}</hh:borderFills></hh:head>",
            fill(1, "CENTER", "SOLID", "#d6d6d6"),
            fill(2, "NONE", "SOLID", "none"),
            fill(3, "CENTER", "NONE", "#FFFFFF"),
        ));
        let cell = |id: u32| {
            format!(
                "<hp:tc borderFillIDRef=\"{id}\"><hp:subList>{}</hp:subList></hp:tc>",
                paragraph_xml(0, "a")
            )
        };
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:tbl><hp:tr>{}{}{}</hp:tr></hp:tbl></hp:run></hp:p></hs:sec>",
            cell(1),
            cell(2),
            cell(3)
        );
        let section = parse_section(&xml, 0, &styles).unwrap();
        let Some(Block::Table(table)) = section
            .content
            .iter()
            .find(|b| matches!(b, Block::Table(_)))
        else {
            panic!("expected a table");
        };
        let read: Vec<_> = table.rows[0]
            .cells
            .iter()
            .map(|c| (c.background_color.as_deref(), c.has_diagonal))
            .collect();
        assert_eq!(
            read,
            [
                (Some("#D6D6D6"), true),
                (None, false),
                (Some("#FFFFFF"), false)
            ]
        );
    }

    #[test]
    fn a_header_gives_the_numbering_and_the_bullet_and_the_heads() {
        let styles = styles_of(HEADER);
        let numbering = styles.numbering(1).expect("numbering 1");
        assert_eq!(numbering.levels.len(), 2);
        assert_eq!(numbering.levels[0].format, "^1.");
        assert_eq!(
            numbering.levels[1].shape,
            crate::model::NumberShape::HangulSyllable
        );
        assert_eq!(styles.bullet(1), Some('●'));
        let head = |id| styles.get_para_style(id).unwrap().head;
        assert_eq!(head(0), None);
        assert_eq!(head(2).map(|h| (h.level, h.id)), Some((1, 1)));
        // A numbered paragraph is not a heading; an outline of the first level is one.
        assert_eq!(styles.get_para_style(2).unwrap().heading_level, 0);
        assert_eq!(styles.get_para_style(4).unwrap().heading_level, 1);
    }

    #[test]
    fn numbered_paragraphs_are_written_with_their_numbers() {
        let styles = styles_of(HEADER);
        let body: String = [
            (1, "first"),
            (2, "under"),
            (1, "second"),
            (0, "plain"),
            (3, "bullet"),
        ]
        .iter()
        .map(|(shape, text)| paragraph_xml(*shape, text))
        .collect();
        let xml = format!("<hs:sec xmlns:hp=\"x\">{body}</hs:sec>");
        assert_eq!(
            section_texts(&xml, &styles),
            ["1. first", "가. under", "2. second", "plain", "● bullet"]
        );
    }

    #[test]
    fn outline_paragraphs_are_counted_by_the_sections_outline_numbering() {
        let styles = styles_of(HEADER);
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p paraPrIDRef=\"0\"><hp:run><hp:secPr outlineShapeIDRef=\"1\"/><hp:t>title</hp:t></hp:run></hp:p>{}{}</hs:sec>",
            paragraph_xml(4, "chapter"),
            paragraph_xml(4, "next")
        );
        assert_eq!(
            section_texts(&xml, &styles),
            ["title", "1. chapter", "2. next"]
        );
    }

    /// The definition is anchored in the section's first paragraph, which is counted by it too.
    #[test]
    fn the_paragraph_that_holds_the_outline_numbering_is_counted_by_it() {
        let styles = styles_of(HEADER);
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\"><hp:p paraPrIDRef=\"4\"><hp:run><hp:secPr outlineShapeIDRef=\"1\"/><hp:t>first</hp:t></hp:run></hp:p>{}</hs:sec>",
            paragraph_xml(4, "second")
        );
        assert_eq!(section_texts(&xml, &styles), ["1. first", "2. second"]);
    }

    /// The shape a paragraph names is the whole of it: its style only says where it came from.
    #[test]
    fn a_paragraph_taken_out_of_the_outline_is_no_heading() {
        let styles = styles_of(HEADER);
        let xml = "<hs:sec xmlns:hp=\"x\"><hp:p paraPrIDRef=\"0\" styleIDRef=\"4\"><hp:run><hp:t>plain</hp:t></hp:run></hp:p></hs:sec>";
        let section = parse_section(xml, 0, &styles).expect("section parses");
        let Block::Paragraph(p) = &section.content[0] else {
            panic!("a paragraph")
        };
        assert!(!p.style.is_heading());
    }

    #[test]
    fn the_count_runs_on_through_a_table_cell() {
        let styles = styles_of(HEADER);
        let cell = format!(
            "<hp:tbl><hp:tr><hp:tc><hp:subList>{}</hp:subList></hp:tc></hp:tr></hp:tbl>",
            paragraph_xml(1, "in the cell")
        );
        let xml = format!(
            "<hs:sec xmlns:hp=\"x\">{}<hp:p><hp:run>{cell}</hp:run></hp:p>{}</hs:sec>",
            paragraph_xml(1, "body"),
            paragraph_xml(1, "after")
        );
        let section = parse_section(&xml, 0, &styles).expect("section parses");
        let mut seen: Vec<String> = Vec::new();
        for block in &section.content {
            match block {
                Block::Paragraph(p) => seen.push(p.plain_text()),
                Block::Table(t) => seen.push(t.rows[0].cells[0].plain_text()),
            }
        }
        seen.retain(|t| !t.is_empty());
        assert_eq!(seen, ["1. body", "2. in the cell", "3. after"]);
    }

    #[test]
    fn test_entity_references_resolved_in_hp_t() {
        // quick-xml 0.40+ splits `&amp;` / `&lt;` / `&#NN;` out of the text node
        // into separate `GeneralRef` events. The `<hp:t>` loop must fold them
        // back in, or extracted text silently loses every entity. A single run
        // interleaves literal text with predefined, decimal, and hex refs.
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:t>R&amp;D &lt;a&gt; &#48;&#x31;</hp:t></hp:run></hp:p></hs:sec>"#;
        assert_eq!(run_texts(xml), vec!["R&D <a> 01".to_string()]);
    }

    #[test]
    fn test_hp_t_trailing_space_preserved() {
        // `<hp:t>1. </hp:t>` followed by a plain run must keep the separating
        // space so the renderer emits `**1.** 바코드`, not `**1.**바코드`.
        // Regression for D8: trim_text(true) used to strip it.
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:t>1. </hp:t></hp:run><hp:run><hp:t>바코드</hp:t></hp:run></hp:p></hs:sec>"#;
        assert_eq!(
            run_texts(xml),
            vec!["1. ".to_string(), "바코드".to_string()]
        );
    }

    #[test]
    fn test_hp_t_leading_space_preserved() {
        // Leading whitespace inside <hp:t> is meaningful content and must
        // survive parsing.
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:t>가</hp:t></hp:run><hp:run><hp:t> 나</hp:t></hp:run></hp:p></hs:sec>"#;
        assert_eq!(run_texts(xml), vec!["가".to_string(), " 나".to_string()]);
    }

    #[test]
    fn test_interelement_indentation_not_captured() {
        // Pretty-printed XML with newline+indent whitespace between elements
        // must NOT leak into run text — only `<hp:t>` content is captured.
        let xml = "<hs:sec xmlns:hp=\"x\">\n  <hp:p>\n    <hp:run>\n      <hp:t>foo</hp:t>\n    </hp:run>\n  </hp:p>\n</hs:sec>";
        assert_eq!(run_texts(xml), vec!["foo".to_string()]);
    }

    /// Collects equation scripts from the first paragraph of a parsed section.
    fn equation_scripts(xml: &str) -> Vec<String> {
        let styles = StyleRegistry::new();
        let section = parse_section(xml, 0, &styles).expect("section must parse");
        let para = section
            .content
            .iter()
            .find_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .expect("a paragraph");
        para.content
            .iter()
            .filter_map(|c| match c {
                InlineContent::Equation(e) => Some(e.script.clone()),
                _ => None,
            })
            .collect()
    }

    /// Collects footnote texts from the first paragraph of a parsed section.
    fn footnote_texts(xml: &str) -> Vec<String> {
        let styles = StyleRegistry::new();
        let section = parse_section(xml, 0, &styles).expect("section must parse");
        let para = section
            .content
            .iter()
            .find_map(|b| match b {
                Block::Paragraph(p) => Some(p),
                _ => None,
            })
            .expect("a paragraph");
        para.content
            .iter()
            .filter_map(|c| match c {
                InlineContent::Footnote(t) => Some(t.clone()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_header_and_a_footer_are_the_sections_and_not_body_text() {
        // As written by Hancom's editor: the controls follow the section properties in the
        // first run. One laid out as a table gives its cells' text, and a header holding only
        // an empty paragraph adds nothing.
        let xml = r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p>
          <hp:run><hp:secPr outlineShapeIDRef="1"/><hp:ctrl><hp:header applyPageType="BOTH"><hp:subList>
            <hp:p><hp:run><hp:t>머리말 &amp; 제목</hp:t></hp:run></hp:p>
            <hp:p><hp:run><hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>칸</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p>
          </hp:subList></hp:header></hp:ctrl><hp:ctrl><hp:header><hp:subList><hp:p><hp:run/></hp:p></hp:subList></hp:header></hp:ctrl><hp:t>본문</hp:t></hp:run>
          <hp:ctrl><hp:footer><hp:subList><hp:p><hp:run><hp:t>꼬리말</hp:t></hp:run></hp:p></hp:subList></hp:footer></hp:ctrl>
          <hp:run><hp:t> 이어서</hp:t></hp:run>
        </hp:p><hp:p><hp:run><hp:t>다음</hp:t></hp:run></hp:p></hs:sec>"#;
        let section = parse_section(xml, 0, &StyleRegistry::new()).unwrap();
        let texts = |paragraphs: &[Paragraph]| -> Vec<String> {
            paragraphs.iter().map(Paragraph::plain_text).collect()
        };
        let body: Vec<String> = section
            .content
            .iter()
            .map(|block| match block {
                Block::Paragraph(p) => p.plain_text(),
                Block::Table(_) => "table".to_string(),
            })
            .collect();
        assert_eq!(body, ["본문 이어서", "다음"]);
        assert_eq!(
            texts(section.header.as_deref().unwrap()),
            ["머리말 & 제목", "칸"]
        );
        assert_eq!(texts(section.footer.as_deref().unwrap()), ["꼬리말"]);
    }

    /// A numbered header anchored in the paragraph that defines the section: the body is
    /// counted as if the header were not there, and the paragraph keeps its own number.
    #[test]
    fn a_header_is_counted_apart_from_the_body() {
        use crate::model::{HeadKind, NumberLevel, NumberShape, Numbering};
        let mut styles = StyleRegistry::new();
        styles.register_numbering(
            1,
            Numbering {
                levels: vec![NumberLevel {
                    shape: NumberShape::Digit,
                    format: "^1.".to_string(),
                    start: 1,
                }],
            },
        );
        for (id, kind) in [(1, HeadKind::Outline), (2, HeadKind::Number)] {
            styles.register_para_style(
                id,
                ParagraphStyle {
                    head: Some(ParaHead {
                        kind,
                        level: 0,
                        id: 1,
                    }),
                    ..Default::default()
                },
            );
        }
        let header = r#"<hp:ctrl><hp:header><hp:subList><hp:p paraPrIDRef="2"><hp:run><hp:t>head</hp:t></hp:run></hp:p></hp:subList></hp:header></hp:ctrl>"#;
        let xml = format!(
            r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p paraPrIDRef="1"><hp:run>{header}<hp:secPr outlineShapeIDRef="1"/>{header}<hp:t>one</hp:t></hp:run></hp:p><hp:p paraPrIDRef="1"><hp:run><hp:t>two</hp:t></hp:run></hp:p></hs:sec>"#
        );
        let section = parse_section(&xml, 0, &styles).unwrap();
        let body: Vec<String> = section
            .content
            .iter()
            .filter_map(|block| match block {
                Block::Paragraph(p) => Some(p.plain_text()),
                _ => None,
            })
            .collect();
        assert_eq!(body, ["1. one", "2. two"]);
        let head: Vec<String> = section
            .header
            .iter()
            .flatten()
            .map(Paragraph::plain_text)
            .collect();
        assert_eq!(head, ["1. head", "1. head"]);
    }

    #[test]
    fn a_memo_is_a_comment_after_the_text_it_is_about() {
        // The memo's paragraphs have runs that divide a word, and its field ends in a later
        // run. A hyperlink's field in between leaves the text around it one run.
        let memo = |id: u8, said: &str| {
            format!(
                r#"<hp:ctrl><hp:fieldBegin id="{id}" type="MEMO"><hp:parameters><hp:stringParam name="ID">memo{id}</hp:stringParam><hp:stringParam name="Author"> 김 &amp; 이 </hp:stringParam></hp:parameters>
                <hp:subList><hp:p><hp:run><hp:t>확</hp:t></hp:run><hp:run><hp:t>인 {said}</hp:t></hp:run></hp:p> <hp:p><hp:run><hp:t>둘째</hp:t></hp:run></hp:p></hp:subList></hp:fieldBegin></hp:ctrl>"#
            )
        };
        let (one, open) = (memo(1, "바람"), memo(2, "안 끝남"));
        let xml = format!(
            r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:run><hp:t>앞 </hp:t>{one}<hp:t>본</hp:t><hp:ctrl><hp:fieldBegin id="9" type="HYPERLINK"/></hp:ctrl><hp:ctrl><hp:fieldEnd beginIDRef="9"/></hp:ctrl><hp:t>문</hp:t></hp:run>
            <hp:run><hp:ctrl><hp:fieldEnd beginIDRef="1"/></hp:ctrl><hp:t> 뒤</hp:t></hp:run></hp:p><hp:p><hp:run><hp:t>끝</hp:t>{open}</hp:run></hp:p></hs:sec>"#
        );
        let section = parse_section(&xml, 0, &StyleRegistry::new()).unwrap();
        let items: Vec<Vec<String>> = section
            .content
            .iter()
            .map(|block| {
                let Block::Paragraph(p) = block else {
                    panic!("a paragraph")
                };
                let show = |item: &InlineContent| match item {
                    InlineContent::Text(run) => run.text.clone(),
                    other => format!("[{}]", other.note().unwrap()),
                };
                p.content.iter().map(show).collect()
            })
            .collect();
        assert_eq!(
            items,
            [
                vec!["앞 본문", "[Comment by 김 & 이: 확인 바람 둘째]", " 뒤"],
                vec!["끝"],
                vec!["[Comment by 김 & 이: 확인 안 끝남 둘째]"],
            ]
        );
        assert_eq!(
            section.plain_text(),
            "앞 본문[^1-1] 뒤\n끝\n[^1-2]\n\
             [^1-1]: Comment by 김 & 이: 확인 바람 둘째\n\
             [^1-2]: Comment by 김 & 이: 확인 안 끝남 둘째"
        );
    }

    /// A reply is a memo on the same text, inside the one it answers.
    #[test]
    fn a_memos_replies_come_after_it() {
        let memo = |id: u32, said: &str| {
            format!(
                r#"<hp:ctrl><hp:fieldBegin id="{id}" type="MEMO"><hp:subList><hp:p><hp:run><hp:t>{said}</hp:t></hp:run></hp:p></hp:subList></hp:fieldBegin></hp:ctrl>"#
            )
        };
        let end = |id: u32| format!(r#"<hp:ctrl><hp:fieldEnd beginIDRef="{id}"/></hp:ctrl>"#);
        let xml = format!(
            r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:run>{}{}{}<hp:t>text</hp:t>{}{}{}{}{}</hp:run></hp:p></hs:sec>"#,
            memo(1, "why?"),
            memo(2, "because"),
            memo(3, "I see"),
            end(2),
            end(3),
            end(1),
            memo(4, "next"),
            end(4),
        );
        let styles = StyleRegistry::new();
        let section = parse_section(&xml, 0, &styles).unwrap();
        let Some(Block::Paragraph(paragraph)) = section.content.first() else {
            panic!("a paragraph: {:?}", section.content);
        };
        let said: Vec<_> = paragraph
            .content
            .iter()
            .filter_map(|item| match item {
                InlineContent::Comment(comment) => Some(comment.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(said, ["why?", "because", "I see", "next"]);
    }

    #[test]
    fn a_hidden_comment_is_a_comment_where_it_was_left() {
        let xml = "<hs:sec xmlns:hp=\"x\"><hp:p><hp:run><hp:t>a</hp:t><hp:ctrl><hp:hiddenComment>\
             <hp:subList><hp:p><hp:run><hp:t>check</hp:t></hp:run></hp:p><hp:p><hp:run>\
             <hp:t>this</hp:t></hp:run></hp:p></hp:subList></hp:hiddenComment></hp:ctrl>\
             <hp:t>b</hp:t></hp:run></hp:p></hs:sec>";
        let section = parse_section(xml, 0, &StyleRegistry::new()).unwrap();
        let [Block::Paragraph(paragraph)] = &section.content[..] else {
            panic!("one paragraph: {:?}", section.content);
        };
        let comments: Vec<_> = paragraph
            .content
            .iter()
            .filter_map(|item| match item {
                InlineContent::Comment(comment) => Some(comment.text.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(comments, ["check this"]);
        assert_eq!(paragraph.plain_text(), "ab");
    }

    #[test]
    fn a_footnote_and_an_endnote_in_a_run_are_read_where_they_are_referenced() {
        // OWPML: the note is a control inside a run, its paragraphs in a paragraph list; the
        // number is an `autoNum` control there. Two paragraphs, the second after a table cell's
        // own list, are both the note's.
        let xml = r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p>
          <hp:run><hp:t>본문 앞</hp:t><hp:ctrl><hp:footNote number="1"><hp:subList>
            <hp:p><hp:run><hp:ctrl><hp:autoNum num="1" numType="FOOTNOTE"/></hp:ctrl><hp:t>첫 문단</hp:t></hp:run></hp:p>
            <hp:p><hp:run><hp:t>둘째 문단</hp:t></hp:run></hp:p>
          </hp:subList></hp:footNote></hp:ctrl><hp:t> 본문 뒤</hp:t></hp:run>
          <hp:run><hp:ctrl><hp:endNote number="1"><hp:subList><hp:p><hp:run><hp:t>미주</hp:t></hp:run></hp:p></hp:subList></hp:endNote></hp:ctrl></hp:run>
        </hp:p></hs:sec>"#;
        assert_eq!(
            footnote_texts(xml),
            vec!["첫 문단 둘째 문단".to_string(), "미주".to_string()]
        );
        let styles = StyleRegistry::new();
        let section = parse_section(xml, 0, &styles).unwrap();
        let Some(Block::Paragraph(para)) = section.content.first() else {
            panic!("a paragraph");
        };
        let order: Vec<String> = para
            .content
            .iter()
            .map(|c| match c {
                InlineContent::Text(run) => run.text.clone(),
                InlineContent::Footnote(t) => format!("[{t}]"),
                _ => String::new(),
            })
            .collect();
        assert_eq!(
            order,
            vec!["본문 앞", "[첫 문단 둘째 문단]", " 본문 뒤", "[미주]"]
        );
    }

    #[test]
    fn a_footnote_with_a_table_keeps_the_paragraphs_after_it() {
        let xml = r#"<hs:sec xmlns:hs="s" xmlns:hp="p"><hp:p><hp:ctrl><hp:footNote><hp:subList>
          <hp:p><hp:run><hp:tbl><hp:tr><hp:tc><hp:subList><hp:p><hp:run><hp:t>셀</hp:t></hp:run></hp:p></hp:subList></hp:tc></hp:tr></hp:tbl></hp:run></hp:p>
          <hp:p><hp:run><hp:t>표 뒤</hp:t></hp:run></hp:p>
        </hp:subList></hp:footNote></hp:ctrl></hp:p></hs:sec>"#;
        assert_eq!(footnote_texts(xml), vec!["셀 표 뒤".to_string()]);
    }

    #[test]
    fn test_equation_script_trimmed_under_no_trim_reader() {
        // With trim_text(false) the equation capture spans the whole eqEdit and
        // would otherwise swallow inter-element indentation ("\n  x + y\n").
        // The explicit trim must strip the surrounding whitespace while keeping
        // internal spacing.
        let xml = "<hs:sec xmlns:hp=\"x\"><hp:p><hp:ctrl><hp:equation>\n      <hp:script>x + y</hp:script>\n    </hp:equation></hp:ctrl></hp:p></hs:sec>";
        assert_eq!(equation_scripts(xml), vec!["x + y".to_string()]);
    }

    #[test]
    fn test_footnote_text_clean_under_no_trim_reader() {
        // Pretty-printed footnote subList: with trim_text(false) every newline+
        // indent is now a Text event, and none of it is the note's text. Runs
        // join as they do in the body: a run may end in the middle of a word.
        let xml = "<hs:sec xmlns:hp=\"x\"><hp:p><hp:ctrl><hp:fn>\n  <hp:subList>\n    <hp:p>\n      <hp:run><hp:t>각주 내</hp:t></hp:run>\n      <hp:run><hp:t>용</hp:t></hp:run>\n    </hp:p>\n  </hp:subList>\n</hp:fn></hp:ctrl></hp:p></hs:sec>";
        assert_eq!(footnote_texts(xml), vec!["각주 내용".to_string()]);
    }

    #[test]
    fn test_whitespace_only_run_preserved_between_words() {
        // A run whose only content is a space (`<hp:t> </hp:t>`) is a real
        // inter-word space; it must not be dropped.
        let xml = r#"<hs:sec xmlns:hp="x"><hp:p><hp:run><hp:t>가</hp:t></hp:run><hp:run><hp:t> </hp:t></hp:run><hp:run><hp:t>나</hp:t></hp:run></hp:p></hs:sec>"#;
        assert_eq!(
            run_texts(xml),
            vec!["가".to_string(), " ".to_string(), "나".to_string()]
        );
    }
}
