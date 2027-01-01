//! Markdown renderer implementation.

use super::heading_analyzer::{HeadingAnalyzer, HeadingDecision};
use super::{RenderOptions, TableFallback};
use crate::error::Result;
use crate::model::{
    Alignment, Block, Document, ImageRef, InlineContent, ListStyle, Paragraph, Section,
    StyleRegistry, Table, TableCell, TableRow, TextRun,
};

use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use unparser_shared::markdown::{self, emphasis_span};

/// Maximum character length for a heading.
/// Text longer than this is unlikely to be a semantic heading.
const MAX_HEADING_TEXT_LENGTH: usize = 80;

/// Common list/bullet markers including Korean characters.
/// Used to detect paragraphs that should not be rendered as headings.
const LIST_MARKERS: &[char] = &[
    // ASCII markers
    '-', '*', '>', // Korean/Asian bullet markers (for list items)
    '•', '◦', '▪', '▫', '☐', '☑', '☒', '✓', '✗', 'ㅇ', // Korean jamo (circle)
    'ㆍ', // Korean middle dot (U+318D)
    '·',  // Middle dot (U+00B7)
    '∙',  // Bullet operator (U+2219)
    // Filled/hollow shape bullets
    '●', '○', '■', '□', '◆', '◇', '★', '☆', '◼', '◾',
    // Arrows (commonly used as list markers in Korean documents)
    '→', '←', '↔', '⇒', '⇐', '⇔', '►', '▶', '▷', '◀', '◁', '▻',
];

// NOTE: Symbol-based section marker detection has been removed.
// Heading detection now uses font-size-based statistical inference via HeadingAnalyzer.
// Symbols like ※, ◎, etc. are NOT reliable heading indicators without font context.

/// Markdown renderer.
#[derive(Debug)]
pub struct MarkdownRenderer {
    options: RenderOptions,
    /// Maps binaryItemIDRef (e.g., "image1") to actual filename (e.g., "image1.bmp")
    image_id_to_filename: HashMap<String, String>,
    /// The footnotes referenced in the section being rendered.
    notes: SectionNotes,
    /// The list items open at the point rendering has reached.
    open_items: RefCell<OpenItems>,
}

/// The list items still open at the point the renderer has reached, as (level, the column
/// their content starts at).
///
/// A nested item belongs to the item above it only if it is indented to that item's
/// content column -- the parent's indentation plus the width of its marker, `1. ` three,
/// `- ` two (CommonMark 0.31, 5.2). A fixed indentation per level is right under one marker
/// width and wrong under the others.
#[derive(Debug, Default)]
struct OpenItems(Vec<(u8, usize)>);

impl OpenItems {
    /// Open an item at `level` whose marker is `marker_width` columns wide; returns the
    /// indentation to write it at. An item nests under the nearest open item of a lower
    /// level; with none, it is written at the margin.
    fn open(&mut self, level: u8, marker_width: usize) -> usize {
        while self.0.last().is_some_and(|&(open, _)| open >= level) {
            self.0.pop();
        }
        let indent = self.0.last().map_or(0, |&(_, column)| column);
        self.0.push((level, indent + marker_width));
        indent
    }

    /// Something other than a list item was written: the list has ended.
    fn close_all(&mut self) {
        self.0.clear();
    }
}

/// The footnotes of one section: each reference is numbered as it is met, and the bodies are
/// written as definitions once the section is done. A label carries its section's number
/// (`[^2-1]`), so a document rendered one section at a time gets the same labels as one
/// rendered whole, and no two sections define the same label.
#[derive(Debug, Default)]
struct SectionNotes {
    /// 1-based number of the section being rendered.
    section: Cell<usize>,
    bodies: RefCell<Vec<String>>,
}

impl MarkdownRenderer {
    /// Creates a new renderer with the given options.
    pub fn new(options: RenderOptions) -> Self {
        Self {
            options,
            image_id_to_filename: HashMap::new(),
            notes: SectionNotes::default(),
            open_items: RefCell::default(),
        }
    }

    /// Returns a reference to the render options.
    pub fn options(&self) -> &RenderOptions {
        &self.options
    }

    /// Renders a document to Markdown string.
    pub fn render(&self, document: &Document) -> Result<String> {
        // Build image ID to filename mapping from resources
        let renderer = Self {
            options: self.options.clone(),
            image_id_to_filename: Self::build_image_mapping(document),
            notes: SectionNotes::default(),
            open_items: RefCell::default(),
        };

        // If heading analysis is enabled, use the analyzer
        let mut output = if let Some(ref config) = renderer.options.heading_config {
            renderer.render_with_analyzer(document, config)?
        } else {
            // Standard rendering without sophisticated heading analysis
            renderer.render_standard(document)?
        };

        // Shape-refinement runs last, after cleanup: it never deletes visible
        // text, so it composes safely with cleanup's noise removal in either
        // order, but normalizing the shape of what cleanup left standing
        // reads more naturally than the reverse. This is the whole-document
        // batch path; the streaming path applies refine as a separate
        // file-level post-flush pass instead (see the CLI writer) because
        // refine's passes (table shape, section anchors, frontmatter) need
        // whole-document scope that a single streamed section doesn't have.
        if let Some(ref refine_options) = renderer.options.refine {
            output = unparser_shared::refine::refine(&output, refine_options);
        }

        Ok(output)
    }

    /// Starts counting the footnotes of the section with 0-based `index`.
    fn begin_section(&self, index: usize) {
        self.notes.section.set(index + 1);
        self.notes.bodies.borrow_mut().clear();
        self.open_items.borrow_mut().close_all();
    }

    /// The reference of a footnote or comment, `[^section-n]`; its text is kept for the
    /// definition written after the section. Nothing for a comment the options leave out.
    fn note_reference(&self, item: &InlineContent) -> String {
        if matches!(item, InlineContent::Comment(_)) && !self.options.include_comments {
            return String::new();
        }
        let Some(text) = item.note() else {
            return String::new();
        };
        let mut bodies = self.notes.bodies.borrow_mut();
        bodies.push(text);
        format!("[^{}-{}]", self.notes.section.get(), bodies.len())
    }

    /// Writes a section's page header or footer as one quoted line, if the options ask for it.
    fn write_running_head(&self, name: &str, head: Option<&[Paragraph]>, output: &mut String) {
        if !self.options.include_headers_footers {
            return;
        }
        let texts: Vec<String> = head
            .unwrap_or_default()
            .iter()
            .map(|p| {
                p.plain_text()
                    .split_whitespace()
                    .collect::<Vec<_>>()
                    .join(" ")
            })
            .filter(|text| !text.is_empty())
            .map(|text| {
                if self.options.escape_special_chars {
                    escape_markdown(&text)
                } else {
                    text
                }
            })
            .collect();
        if texts.is_empty() {
            return;
        }
        // A list item or paragraph before this must not take the quote in.
        if !output.is_empty() && !output.ends_with("\n\n") {
            output.push('\n');
        }
        output.push_str(&format!("> *{name}: {}*\n\n", texts.join(" | ")));
    }

    /// Writes the definitions of the footnotes the section just rendered referenced, one
    /// `[^section-n]: text` each, the text on one line.
    fn write_section_notes(&self, output: &mut String) {
        let bodies = std::mem::take(&mut *self.notes.bodies.borrow_mut());
        if bodies.is_empty() {
            return;
        }
        ensure_blank_line(output);
        let section = self.notes.section.get();
        for (i, body) in bodies.iter().enumerate() {
            let text = body.split_whitespace().collect::<Vec<_>>().join(" ");
            let text = if self.options.escape_special_chars {
                escape_markdown(&text)
            } else {
                text
            };
            output.push_str(&format!("[^{section}-{}]: {text}\n\n", i + 1));
        }
    }

    /// Renders a single section to a Markdown string.
    ///
    /// This is the streaming-compatible rendering path. Unlike [`render`](Self::render),
    /// it does not require a complete [`Document`] — only the section and the
    /// style registry are needed.
    ///
    /// **Note:** The `HeadingAnalyzer` (configured via `RenderOptions::heading_config`) is
    /// not used in this path. Statistical font-size heading detection requires a full
    /// multi-section corpus; per-section rendering uses the `ParagraphStyle.heading_level`
    /// embedded during parsing instead.
    ///
    /// Image references in the output will use the `image_path_prefix` from
    /// [`RenderOptions`] but will not resolve to actual filenames (resources are
    /// emitted separately via [`ParseEvent::ResourceExtracted`] after all sections).
    pub fn render_section(&self, section: &Section, styles: &StyleRegistry) -> Result<String> {
        Self::render_section_standalone(section, styles, &self.options)
    }

    /// Renders a single section to Markdown without requiring a full Document.
    /// Used by the streaming API to process sections one at a time.
    ///
    /// `styles` is accepted for API forward-compatibility (heading level information
    /// is already embedded in [`ParagraphStyle`]).
    ///
    /// **Note:** The `HeadingAnalyzer` (configured via `RenderOptions::heading_config`) is
    /// not used in this path. Statistical font-size heading detection requires a full
    /// multi-section corpus; per-section rendering uses the `ParagraphStyle.heading_level`
    /// embedded during parsing instead.
    ///
    /// Frontmatter is also skipped (only meaningful for full documents).
    /// Cleanup is applied if configured in `opts`.
    pub fn render_section_standalone(
        section: &Section,
        _styles: &StyleRegistry,
        opts: &RenderOptions,
    ) -> Result<String> {
        // Build a renderer without heading_config (forces standard path).
        // Use image_id_map from opts so streaming callers that populated it
        // from the manifest get correct image filenames (with extension).
        let renderer = Self {
            image_id_to_filename: opts.image_id_map.clone(),
            options: RenderOptions {
                heading_config: None,
                ..opts.clone()
            },
            notes: SectionNotes::default(),
            open_items: RefCell::default(),
        };

        let mut output = String::new();

        if renderer.options.section_markers == super::SectionMarkerStyle::Comment {
            output.push_str(&format!("<!-- section {} -->\n\n", section.index));
        }

        renderer.begin_section(section.index);
        renderer.write_running_head("Header", section.header.as_deref(), &mut output);
        for block in &section.content {
            match block {
                Block::Paragraph(para) => {
                    renderer.render_paragraph(para, &mut output, None);
                }
                Block::Table(table) => {
                    renderer.render_table(table, &mut output);
                }
            }
        }
        renderer.write_running_head("Footer", section.footer.as_deref(), &mut output);
        renderer.write_section_notes(&mut output);

        // Apply cleanup pipeline if enabled
        if let Some(ref cleanup_options) = renderer.options.cleanup {
            output = crate::cleanup::cleanup(&output, cleanup_options);
        }

        Ok(output)
    }

    /// Standard rendering (legacy behavior without heading analyzer).
    fn render_standard(&self, document: &Document) -> Result<String> {
        let mut output = String::new();

        // Render frontmatter if enabled
        if self.options.include_frontmatter {
            self.render_frontmatter(document, &mut output);
        }

        // Render each section
        for section in &document.sections {
            if self.options.section_markers == super::SectionMarkerStyle::Comment {
                output.push_str(&format!("<!-- section {} -->\n\n", section.index));
            }
            self.begin_section(section.index);
            self.write_running_head("Header", section.header.as_deref(), &mut output);
            for block in &section.content {
                match block {
                    Block::Paragraph(para) => {
                        self.render_paragraph(para, &mut output, None);
                    }
                    Block::Table(table) => {
                        self.render_table(table, &mut output);
                    }
                }
            }
            self.write_running_head("Footer", section.footer.as_deref(), &mut output);
            self.write_section_notes(&mut output);
        }

        // Apply cleanup pipeline if enabled
        if let Some(ref cleanup_options) = self.options.cleanup {
            output = crate::cleanup::cleanup(&output, cleanup_options);
        }

        Ok(output)
    }

    /// Rendering with sophisticated heading analysis.
    fn render_with_analyzer(
        &self,
        document: &Document,
        config: &super::heading_analyzer::HeadingConfig,
    ) -> Result<String> {
        // Run heading analysis. The cap is the render option, not part of the detection
        // config: it bounds the output whichever way headings are found.
        let mut analyzer =
            HeadingAnalyzer::new(config.clone()).with_max_level(self.options.max_heading_level);
        let decisions = analyzer.analyze(document);

        let mut output = String::new();

        // Render frontmatter if enabled
        if self.options.include_frontmatter {
            self.render_frontmatter(document, &mut output);
        }

        // Track paragraph index across all sections
        let mut para_idx = 0;

        // Render each section with pre-computed heading decisions
        for section in &document.sections {
            if self.options.section_markers == super::SectionMarkerStyle::Comment {
                output.push_str(&format!("<!-- section {} -->\n\n", section.index));
            }
            self.begin_section(section.index);
            self.write_running_head("Header", section.header.as_deref(), &mut output);
            for block in &section.content {
                match block {
                    Block::Paragraph(para) => {
                        let decision = decisions.get(para_idx).copied();
                        self.render_paragraph(para, &mut output, decision);
                        para_idx += 1;
                    }
                    Block::Table(table) => {
                        self.render_table(table, &mut output);
                    }
                }
            }
            self.write_running_head("Footer", section.footer.as_deref(), &mut output);
            self.write_section_notes(&mut output);
        }

        // Apply cleanup pipeline if enabled
        if let Some(ref cleanup_options) = self.options.cleanup {
            output = crate::cleanup::cleanup(&output, cleanup_options);
        }

        Ok(output)
    }

    /// Builds a mapping from binaryItemIDRef to actual filename.
    fn build_image_mapping(document: &Document) -> HashMap<String, String> {
        let mut mapping = HashMap::with_capacity(document.resources.len());

        for filename in document.resources.keys() {
            // Extract base name without extension (e.g., "image1.bmp" -> "image1")
            if let Some(dot_pos) = filename.rfind('.') {
                let base_name = &filename[..dot_pos];
                mapping.insert(base_name.to_string(), filename.clone());
            } else {
                // No extension - use filename as both key and value
                let filename_owned = filename.clone();
                mapping.insert(filename_owned.clone(), filename_owned);
            }
        }

        mapping
    }

    /// Renders YAML frontmatter.
    /// Only outputs if there's meaningful metadata to include.
    fn render_frontmatter(&self, document: &Document, output: &mut String) {
        let mut content = String::new();

        if let Some(ref title) = document.metadata.title {
            content.push_str(&format!("title: \"{}\"\n", escape_yaml(title)));
        }
        if let Some(ref author) = document.metadata.author {
            content.push_str(&format!("author: \"{}\"\n", escape_yaml(author)));
        }
        if let Some(ref subject) = document.metadata.subject {
            content.push_str(&format!("description: \"{}\"\n", escape_yaml(subject)));
        }
        if let Some(ref created) = document.metadata.created {
            content.push_str(&format!("date: \"{}\"\n", created));
        }
        if let Some(ref modified) = document.metadata.modified {
            content.push_str(&format!("lastmod: \"{}\"\n", modified));
        }
        if !document.metadata.keywords.is_empty() {
            content.push_str("tags:\n");
            for keyword in &document.metadata.keywords {
                content.push_str(&format!("  - \"{}\"\n", escape_yaml(keyword)));
            }
        }
        if let Some(ref app) = document.metadata.creator_app {
            content.push_str(&format!("generator: \"{}\"\n", escape_yaml(app)));
        }
        // Note: format_version (e.g., "5.0.3.0") is HWP internal version, not useful for end users
        // Omitted from frontmatter for cleaner output

        // Only output frontmatter if there's content
        if !content.is_empty() {
            output.push_str("---\n");
            output.push_str(&content);
            output.push_str("---\n\n");
        }
    }

    /// Renders a paragraph.
    ///
    /// If `heading_decision` is provided (from HeadingAnalyzer), it takes precedence
    /// over the legacy inline heading detection logic.
    fn render_paragraph(
        &self,
        para: &Paragraph,
        output: &mut String,
        heading_decision: Option<HeadingDecision>,
    ) {
        if para.is_empty() && !self.options.include_empty_paragraphs {
            return;
        }

        let style = &para.style;
        let plain_text = para.plain_text();
        let trimmed_text = plain_text.trim();
        let first_char = trimmed_text.chars().next();

        // Determine heading behavior based on whether we have a pre-computed decision
        let (should_apply_heading, heading_level) = if let Some(decision) = heading_decision {
            // Use pre-computed decision from HeadingAnalyzer
            match decision {
                HeadingDecision::Explicit(level) | HeadingDecision::Inferred(level) => {
                    // Check additional conditions that analyzer doesn't know about
                    let valid = para.has_text_content()
                        && !para.is_image_only()
                        && style.list_style.is_none();
                    (valid, level)
                }
                HeadingDecision::Demoted | HeadingDecision::None => (false, 0),
            }
        } else {
            // Legacy inline heading detection
            self.compute_heading_inline(para, trimmed_text, first_char)
        };

        // Skip empty headings entirely - don't output anything
        if style.heading_level > 0 && !para.has_text_content() && !para.is_image_only() {
            return;
        }

        // Heading prefix (only for valid headings)
        if should_apply_heading {
            output.push_str(&"#".repeat(heading_level as usize));
            output.push(' ');
        }

        // List prefix
        let mut is_list_item = style.list_style.is_some();
        if let Some(ref list_style) = style.list_style {
            let marker = match list_style {
                ListStyle::Ordered => "1. ".to_string(),
                ListStyle::Unordered => format!("{} ", self.options.list_marker),
                ListStyle::CustomBullet(c) => format!("{c} "),
            };
            let indent = self
                .open_items
                .borrow_mut()
                .open(style.indent_level, marker.chars().count());
            output.push_str(&" ".repeat(indent));
            output.push_str(&marker);
        } else if para.has_text_content() || para.is_image_only() {
            // A paragraph of text ends the list; an empty one is spacing and does not.
            self.open_items.borrow_mut().close_all();
        }

        // Bullet/blockquote mapping: convert leading bullet characters to
        // markdown list markers or blockquote prefixes.
        // Applied at render time regardless of cleanup settings.
        let mut strip_bullet = false;
        let mut is_blockquote = false;
        if !should_apply_heading && !is_list_item {
            if let Some((prefix, strip)) = detect_bullet_prefix(trimmed_text) {
                output.push_str(prefix);
                strip_bullet = strip;
                if prefix.starts_with('>') {
                    is_blockquote = true;
                } else {
                    is_list_item = true; // treat as list item for spacing
                }
            }
        }

        // Render inline content. Floating images (stamps/signatures/watermarks
        // layered over the text) are deferred and emitted as standalone blocks
        // after the paragraph, so they neither glue to adjacent text nor corrupt
        // heading lines — while still being preserved (zero data loss).
        let mut floating_images: Vec<&ImageRef> = Vec::new();
        let mut need_strip = strip_bullet;
        let body_start = output.len();
        for (i, item) in para.content.iter().enumerate() {
            let after = para.content.get(i + 1).and_then(leading_char);
            if let InlineContent::Image(img) = item {
                if img.floating {
                    floating_images.push(img);
                    continue;
                }
            }
            if need_strip {
                if let InlineContent::Text(run) = item {
                    let stripped = strip_leading_bullet_char(&run.text);
                    need_strip = false;
                    if !stripped.is_empty() {
                        let modified = TextRun::with_style(stripped, run.style.clone());
                        self.render_text_run(&modified, output, after);
                    }
                    continue;
                }
            }
            self.render_inline(item, output, after);
        }
        // The paragraph's own markers -- a heading's `#`, a list item's, the prefix a bullet
        // character maps to -- are written above; text that merely starts like one (`1. `,
        // `* `, `# ` in a paragraph the document does not number or style) is the document's
        // and stays text. A heading's text opens no block.
        if self.options.escape_special_chars && !should_apply_heading {
            let body = markdown::escape_block_starts(&output[body_start..]);
            output.replace_range(body_start.., &body);
        }

        // End paragraph
        output.push('\n');

        // Add blank line for proper Markdown separation:
        // - After headings: ALWAYS add blank line (Markdown convention)
        // - After list items: NO blank line (consecutive items should be adjacent)
        // - After regular paragraphs: add blank line for readability
        let is_heading = should_apply_heading || style.heading_level > 0;
        if is_heading {
            // Headings always followed by blank line (Markdown convention)
            output.push('\n');
        } else if is_blockquote {
            // Blockquotes followed by blank line
            output.push('\n');
        } else if self.options.paragraph_spacing && !is_list_item {
            output.push('\n');
        }

        // Emit deferred floating images as standalone blocks.
        for img in floating_images {
            if !output.ends_with("\n\n") {
                output.push('\n');
            }
            output.push_str(&self.image_markdown(img, false));
            output.push_str("\n\n");
        }
    }

    /// Legacy inline heading detection (used when heading_config is None).
    ///
    /// NOTE: This is a fallback path. The recommended approach is to use
    /// `heading_config` which enables statistical font-size-based heading detection.
    fn compute_heading_inline(
        &self,
        para: &Paragraph,
        trimmed_text: &str,
        first_char: Option<char>,
    ) -> (bool, u8) {
        let style = &para.style;

        // Check if paragraph content looks like a list item (starts with list-like markers)
        let looks_like_list_item = first_char
            .map(|c| LIST_MARKERS.contains(&c))
            .unwrap_or(false);

        // Check if text is too long to be a meaningful heading
        let text_length = trimmed_text.chars().count();
        let text_too_long = text_length > MAX_HEADING_TEXT_LENGTH;

        // Only use explicit heading_level from document styles
        // Do NOT auto-detect headings based on symbols (※, ◎, etc.)
        // Symbol-based detection is unreliable without font size context
        let should_apply_heading = style.heading_level > 0
            && para.has_text_content()
            && !para.is_image_only()
            && style.list_style.is_none()
            && !looks_like_list_item
            && !text_too_long;

        // Calculate heading level
        let level = if should_apply_heading {
            style.heading_level.min(self.options.max_heading_level)
        } else {
            0
        };

        (should_apply_heading, level)
    }

    /// Renders inline content in paragraph context.
    ///
    /// Differs from `render_inline_to_string` only in LineBreak handling:
    /// paragraphs respect `preserve_line_breaks` option.
    fn render_inline(&self, item: &InlineContent, output: &mut String, after: Option<char>) {
        if let InlineContent::LineBreak = item {
            if self.options.preserve_line_breaks {
                output.push_str("  \n"); // Two spaces + newline for Markdown line break
            } else {
                output.push(' ');
            }
        } else {
            self.render_inline_to_string(item, output, after, false);
        }
    }

    /// Renders a text run with formatting, after what `output` already holds and before
    /// `after` — the characters its emphasis delimiters land between.
    fn render_text_run(&self, run: &TextRun, output: &mut String, after: Option<char>) {
        let style = &run.style;
        let text = if self.options.escape_special_chars {
            escape_markdown(&run.text)
        } else {
            run.text.clone()
        };

        // Apply formatting markers. Tags go outside the delimiters, so `*` and `~~` touch
        // `>`/`<` rather than the neighbouring text.
        let mut prefix = String::new();
        let mut suffix = String::new();

        if style.superscript {
            prefix.push_str("<sup>");
            suffix.insert_str(0, "</sup>");
        }
        if style.subscript {
            prefix.push_str("<sub>");
            suffix.insert_str(0, "</sub>");
        }
        if style.bold {
            prefix.push_str("**");
            suffix.insert_str(0, "**");
        }
        if style.italic {
            prefix.push('*');
            suffix.insert(0, '*');
        }
        // Note: Markdown doesn't support underline natively.
        // We skip underline formatting as <u> tags are not standard markdown.
        if style.strikethrough {
            prefix.push_str("~~");
            suffix.insert_str(0, "~~");
        }

        // CommonMark requires emphasis markers to hug non-whitespace: `**  x  **`
        // is NOT parsed as emphasis. When a run carries leading/trailing whitespace
        // (e.g. text following a tab), keep that whitespace outside the markers — and
        // punctuation that touches a neighbouring word too, when a delimiter is
        // outermost (`32*, s*` is not emphasis either).
        if prefix.is_empty() {
            output.push_str(&text);
            return;
        }
        let span = if prefix.starts_with('<') {
            emphasis_span(&text, None, None)
        } else {
            emphasis_span(&text, output.chars().next_back(), after)
        };
        let Some(span) = span else {
            // Nothing to emphasize: whitespace, or punctuation between words.
            output.push_str(&text);
            return;
        };
        let lead = &text[..span.start];
        let trail = &text[span.end..];
        output.push_str(lead);
        output.push_str(&prefix);
        output.push_str(&text[span]);
        output.push_str(&suffix);
        output.push_str(trail);
    }

    /// Builds the `![alt](path)` markdown for an image reference: the alt text on one line with
    /// link-text syntax escaped, the path as a destination that reads back as written.
    fn image_markdown(&self, img: &ImageRef, in_table_cell: bool) -> String {
        let alt = img.alt_text.as_deref().unwrap_or("image");
        let filename = self
            .image_id_to_filename
            .get(&img.id)
            .cloned()
            .unwrap_or_else(|| img.id.clone());
        let path = format!("{}{}", self.options.image_path_prefix, filename);
        markdown::image(alt, &path, in_table_cell)
    }

    /// Renders a table, then each table nested in its cells as a block of its own.
    ///
    /// Markdown has no table inside a table cell, so the cell holds its own text and a nested
    /// table follows the one that holds it -- depth first, the order
    /// [`Table::with_nested_tables`] lists them in. A nested table that is written as text
    /// ([`is_text`](Self::is_text)) is part of the cell instead, unless the holder is text itself.
    fn render_table(&self, table: &Table, output: &mut String) {
        self.open_items.borrow_mut().close_all();
        self.render_table_body(table, output);
        self.render_nested_tables(table, !self.is_text(table), output);
    }

    /// Renders the tables nested in the cells of `table`, those its cells hold as text
    /// (`in_cells`) aside.
    fn render_nested_tables(&self, table: &Table, in_cells: bool, output: &mut String) {
        for nested in table.nested_tables() {
            if in_cells && self.is_text(nested) {
                self.render_nested_tables(nested, in_cells, output);
            } else {
                self.render_table(nested, output);
            }
        }
    }

    /// Whether `table` is written as text: a single row, which is a decorative box as a rule, or
    /// a stack of cells over the whole width, which holds no columns.
    fn is_text(&self, table: &Table) -> bool {
        let as_html =
            table.has_merged_cells() && self.options.table_fallback == TableFallback::Html;
        !as_html && (table.rows.len() == 1 || is_stack(table))
    }

    /// Renders a table without the tables nested in its cells.
    fn render_table_body(&self, table: &Table, output: &mut String) {
        if table.rows.is_empty() {
            return;
        }

        // What to do with a table Markdown cannot express. Tables without merges are
        // unaffected: there is nothing to fall back from.
        if table.has_merged_cells() && self.options.table_fallback == TableFallback::Html {
            ensure_blank_line(output);
            output.push_str(&render_table_html(
                table,
                &|nested| self.is_text(nested),
                &mut |item| self.note_reference(item),
            ));
            output.push_str("\n\n");
            return;
        }

        ensure_blank_line(output);

        // Single-row tables are typically used as decorative boxes, not actual tables.
        // Render them as plain text instead.
        if table.rows.len() == 1 {
            let row = &table.rows[0];
            let texts: Vec<String> = row
                .cells
                .iter()
                .map(|cell| self.render_cell_content(cell))
                .filter(|s| !s.is_empty())
                .collect();
            if !texts.is_empty() {
                output.push_str(&texts.join(" "));
                output.push_str("\n\n");
            }
            return;
        }

        // A table whose every row is one cell spanning the whole width holds no columns: it
        // is a stack of text blocks (a boxed title, a run of notes), written as such.
        if is_stack(table) {
            for row in &table.rows {
                let text = self.render_cell_content(&row.cells[0]);
                let trimmed = text.trim();
                if !trimmed.is_empty() {
                    output.push_str(trimmed);
                    output.push_str("\n\n");
                }
            }
            return;
        }

        // Render all tables as markdown, including those with rowspan
        // Rowspan cells are expanded: content appears in first row, subsequent rows get empty
        // cells (or repeat it, with `TableFallback::Repeat`)
        self.render_table_markdown_with_rowspan(table, output);
    }

    /// Renders a table as Markdown, handling both rowspan and colspan.
    ///
    /// Each cell is placed at its grid column ([`Table::cell_columns`]); the columns a merge
    /// covers — the tail of a horizontal span, and the columns a vertical span occupies in the
    /// rows below — are empty, so every row is as wide as the table and no value shifts out
    /// from under its heading. With [`TableFallback::Repeat`] those positions repeat the
    /// merged cell's text instead.
    fn render_table_markdown_with_rowspan(&self, table: &Table, output: &mut String) {
        let total_cols = table.column_count();
        if total_cols == 0 {
            return;
        }

        // The alignments come from where the cells start, whichever positions they are written in.
        let starts = lay_out(table, total_cols, false);
        let written = lay_out(
            table,
            total_cols,
            self.options.table_fallback == TableFallback::Repeat,
        );

        // Each cell is rendered once, where it is first written: a merged cell written into
        // several positions is one cell, and rendering it registers its footnotes.
        let mut rendered: HashMap<*const TableCell, String> = HashMap::new();
        for (row_idx, (slots, written)) in starts.iter().zip(&written).enumerate() {
            let mut row_output = String::from("|");
            for slot in written {
                match slot {
                    Some(cell) => {
                        let text = rendered
                            .entry(std::ptr::from_ref(*cell))
                            .or_insert_with(|| self.render_cell(cell).trim().to_string());
                        row_output.push_str(&format!(" {text} |"));
                    }
                    None => row_output.push_str(" |"),
                }
            }
            output.push_str(&row_output);
            output.push('\n');

            // The separator takes each column's alignment from the header cell over it.
            if row_idx == 0 {
                let mut alignments = vec![Alignment::Left; total_cols];
                for (col, cell) in slots.iter().enumerate() {
                    if let Some(cell) = cell {
                        let end = (col + cell.colspan.max(1) as usize).min(total_cols);
                        alignments[col..end].fill(cell.alignment);
                    }
                }
                output.push('|');
                for align in &alignments {
                    let sep = match align {
                        Alignment::Left => " :--- |",
                        Alignment::Center => " :---: |",
                        Alignment::Right => " ---: |",
                        Alignment::Justify => " --- |",
                    };
                    output.push_str(sep);
                }
                output.push('\n');
            }
        }

        output.push('\n');
    }

    /// Renders a cell with the tables nested in it that are written as text, a line for each row.
    fn render_cell(&self, cell: &TableCell) -> String {
        let mut lines = vec![self.render_cell_content(cell)];
        for nested in cell.nested_tables.iter().filter(|t| self.is_text(t)) {
            for row in &nested.rows {
                let cells = row.cells.iter().map(|cell| self.render_cell(cell));
                let cells: Vec<String> = cells.filter(|text| !text.is_empty()).collect();
                lines.push(cells.join(" "));
            }
        }
        lines.retain(|line| !line.is_empty());
        lines.join("<br>")
    }

    /// Renders the content of a table cell, including all inline content types
    /// with formatting (bold, italic, etc.).
    ///
    /// When a cell contains multiple non-empty paragraphs, uses `<br>` to
    /// preserve the multi-line structure (HTML-compatible Markdown).
    fn render_cell_content(&self, cell: &TableCell) -> String {
        // Collect paragraph contents, filtering out empty paragraphs
        let para_texts: Vec<String> = cell
            .content
            .iter()
            .map(|para| {
                let mut para_content = String::new();
                for (i, item) in para.content.iter().enumerate() {
                    let after = para.content.get(i + 1).and_then(leading_char);
                    self.render_inline_to_string(item, &mut para_content, after, true);
                }
                para_content.replace('\n', " ").trim().to_string()
            })
            .filter(|s| !s.is_empty())
            .collect();

        if para_texts.len() <= 1 {
            // Single paragraph or empty: simple join
            para_texts.into_iter().next().unwrap_or_default()
        } else {
            // Multiple paragraphs: use <br> for line separation
            para_texts.join("<br>")
        }
    }

    /// Renders a single inline content item to a string buffer.
    /// Reusable for both paragraph rendering and table cell rendering; inside a table cell a
    /// `|` in an image or link target is escaped, since it would end the cell.
    fn render_inline_to_string(
        &self,
        item: &InlineContent,
        output: &mut String,
        after: Option<char>,
        in_table_cell: bool,
    ) {
        match item {
            InlineContent::Text(run) => {
                self.render_text_run(run, output, after);
            }
            InlineContent::LineBreak => {
                output.push(' ');
            }
            InlineContent::Image(img) => {
                output.push_str(&self.image_markdown(img, in_table_cell));
            }
            InlineContent::Equation(eq) => {
                if let Some(ref latex) = eq.latex {
                    output.push_str(&math_span(latex, in_table_cell));
                } else if !eq.script.is_empty() {
                    let latex = crate::equation::to_latex(&eq.script);
                    if latex.is_empty() {
                        output.push_str(&markdown::code_span(&eq.script, in_table_cell));
                    } else {
                        output.push_str(&math_span(&latex, in_table_cell));
                    }
                } else {
                    // Equation object whose script could not be extracted.
                    // Emit a visible placeholder — silent data loss is worse
                    // than a marker the reader can act on.
                    output.push_str("[unhwp:equation-unsupported]");
                }
            }
            InlineContent::Footnote(_) | InlineContent::Comment(_) => {
                output.push_str(&self.note_reference(item));
            }
            InlineContent::Link { text, url } => {
                let label = if self.options.escape_special_chars {
                    escape_markdown(text)
                } else {
                    text.clone()
                };
                output.push_str(&markdown::link(&label, url, None, in_table_cell));
            }
        }
    }
}

/// Detects if text starts with a bullet or blockquote marker character.
///
/// Returns `(markdown_prefix, should_strip_char)`:
/// - For bullets: ("- ", true) — add list marker, strip the bullet char
/// - For sub-item bullets: ("  - ", true) — indented list marker
/// - For blockquote markers: ("> ", false) — add blockquote prefix, keep the char
/// - For checkmarks: ("- [x] ", true) / ("- [ ] ", true)
fn detect_bullet_prefix(text: &str) -> Option<(&'static str, bool)> {
    let first_char = text.chars().next()?;

    match first_char {
        // Filled bullets → list marker
        '●' | '■' | '◆' | '▶' | '►' | '•' | '◼' | '◾' => Some(("- ", true)),
        // Middle dot variants
        '·' | '∙' | 'ㆍ' => Some(("- ", true)),
        // Hollow bullets → list marker
        '○' | '□' | '◇' | '▷' => Some(("- ", true)),
        // White bullet → indented sub-item
        '◦' => Some(("  - ", true)),
        // Arrows
        '→' | '⇒' | '➔' | '➢' | '➤' => Some(("- ", true)),
        // Stars
        '★' | '☆' => Some(("- ", true)),
        // Checkmarks
        '✓' | '✔' => Some(("- [x] ", true)),
        '✗' | '✘' => Some(("- [ ] ", true)),
        // Note marker → blockquote (keep the ※ in text)
        '※' => Some(("> ", false)),
        // HWP PUA (Private Use Area) bullet characters
        '\u{F0A3}' | '\u{F09E}' | '\u{F020}' | '\u{F076}' | '\u{F0A8}' => Some(("- ", true)),
        '\u{F09F}' => Some(("  - ", true)), // HWP hollow bullet (indented sub-item)
        _ => None,
    }
}

/// Strips the leading bullet character and any following whitespace from text.
///
/// Given "□ (지원목적)", returns "(지원목적)".
/// Given "●항목", returns "항목".
fn strip_leading_bullet_char(text: &str) -> String {
    let mut chars = text.chars();
    chars.next(); // skip the bullet character
    let remaining: String = chars.collect();
    // Trim leading whitespace after the bullet
    remaining.trim_start().to_string()
}

/// The first character `item` writes — what a styled run just before it lands against.
fn leading_char(item: &InlineContent) -> Option<char> {
    match item {
        InlineContent::Text(run) => run.text.chars().next(),
        InlineContent::LineBreak => Some('\n'),
        InlineContent::Image(_) => Some('!'),
        InlineContent::Equation(_)
        | InlineContent::Footnote(_)
        | InlineContent::Comment(_)
        | InlineContent::Link { .. } => Some('['),
    }
}

/// Escape Markdown special characters.
///
/// Only escapes characters that are **always** special in Markdown regardless of position:
/// - `\` - escape character
/// - `` ` `` - inline code
/// - `*` and `_` - emphasis/bold
/// - `|` - table delimiter
/// - `[`, `]` - text written `[x](y)` would be a link, and a line opening `[x]: y` a link
///   reference definition, which is not printed at all
/// - `<` where it can open inline HTML or an autolink, and `&` where it starts a character
///   reference -- through `unparser_shared::markdown::escape_html_syntax`.
///
/// Characters that are NOT escaped (only special in specific contexts):
/// - `()`, `{}` - only special after a link's `]`, which is always escaped
/// - `#` - only special at start of line (headings)
/// - `+`, `-` - only special at start of line (lists) or `---` (rules)
/// - `!` - only special before `[` (images)
/// - `.` - only special in ordered lists at line start (e.g., "1.")
fn escape_markdown(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            // Only escape characters that are ALWAYS special regardless of position
            '\\' | '`' | '*' | '_' | '|' | '[' | ']' => {
                result.push('\\');
                result.push(c);
            }
            _ => result.push(c),
        }
    }
    markdown::escape_html_syntax(&result)
}

/// An inline math span, `$latex$`. Inside a table cell `|` is escaped: a GFM table splits its
/// cells before it reads any inline span, so the bars of `\left| x \right|` would end the cell.
fn math_span(latex: &str, in_table_cell: bool) -> String {
    if in_table_cell {
        format!("${}$", latex.replace('|', "\\|"))
    } else {
        format!("${latex}$")
    }
}

/// Escapes special characters for YAML strings.
fn escape_yaml(text: &str) -> String {
    text.replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
}

/// A merged table as HTML, keeping the `colspan`/`rowspan` Markdown cannot express.
///
/// Cell text is the plain text of the cell, not its Markdown: emphasis markers inside an
/// HTML block are not rendered by most Markdown processors, so emitting them would read as
/// literal asterisks. This matches what the sibling OOXML renderer does for the same case.
///
/// A cell holds the nested tables that `is_text` says are written as text, a line for each row.
fn render_table_html(
    table: &Table,
    is_text: &dyn Fn(&Table) -> bool,
    note: &mut dyn FnMut(&InlineContent) -> String,
) -> String {
    let mut html = String::from("<table>\n");
    for row in &table.rows {
        html.push_str("  <tr>\n");
        for cell in &row.cells {
            let tag = if row.is_header { "th" } else { "td" };
            let mut attrs = String::new();
            if cell.colspan > 1 {
                attrs.push_str(&format!(" colspan=\"{}\"", cell.colspan));
            }
            if cell.rowspan > 1 {
                attrs.push_str(&format!(" rowspan=\"{}\"", cell.rowspan));
            }
            let text = escape_html(&without_blank_lines(&cell_text(cell, is_text, note)));
            html.push_str(&format!("    <{tag}{attrs}>{text}</{tag}>\n"));
        }
        html.push_str("  </tr>\n");
    }
    html.push_str("</table>");
    html
}

/// The plain text of a cell and of the nested tables in it that `is_text` says are text.
fn cell_text(
    cell: &TableCell,
    is_text: &dyn Fn(&Table) -> bool,
    note: &mut dyn FnMut(&InlineContent) -> String,
) -> String {
    let mut text = cell.text_with_notes(note);
    for nested in cell.nested_tables.iter().filter(|t| is_text(t)) {
        for row in &nested.rows {
            let cells = row.cells.iter().map(|cell| cell_text(cell, is_text, note));
            let cells: Vec<String> = cells.filter(|text| !text.trim().is_empty()).collect();
            if !cells.is_empty() {
                if !text.trim().is_empty() {
                    text.push('\n');
                }
                text.push_str(&cells.join(" "));
            }
        }
    }
    text
}

/// Whether every row of `table` is one cell over the whole width.
fn is_stack(table: &Table) -> bool {
    let columns = table.column_count();
    let is_full_span =
        |row: &TableRow| row.cells.len() == 1 && row.cells[0].colspan as usize >= columns;
    columns > 0 && table.rows.iter().all(is_full_span)
}

/// The blank line Markdown needs before a block. Shared by the table paths so the HTML
/// fallback spaces itself exactly as the Markdown one does.
fn ensure_blank_line(output: &mut String) {
    if output.is_empty() || output.ends_with("\n\n") {
        return;
    }
    if output.ends_with('\n') {
        output.push('\n');
    } else {
        output.push_str("\n\n");
    }
}

/// `text` without its blank lines, which would end the HTML of a table in Markdown: the rest of
/// it would be read as Markdown again.
fn without_blank_lines(text: &str) -> String {
    let lines: Vec<&str> = text.lines().filter(|l| !l.trim().is_empty()).collect();
    lines.join("\n")
}

fn escape_html(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// A table's cells on a flat grid, one entry per position: each cell at the position it starts
/// at ([`Table::cell_columns`]). With `fill`, every position a merge covers holds the cell that
/// owns it too -- clipped to the table, and a position already holding a cell keeps it.
fn lay_out(table: &Table, width: usize, fill: bool) -> Vec<Vec<Option<&TableCell>>> {
    let starts = table.cell_columns();
    let mut grid: Vec<Vec<Option<&TableCell>>> = vec![vec![None; width]; table.rows.len()];
    for ((row, starts), slots) in table.rows.iter().zip(&starts).zip(&mut grid) {
        for (cell, &col) in row.cells.iter().zip(starts) {
            if let Some(slot) = slots.get_mut(col) {
                *slot = Some(cell);
            }
        }
    }
    if fill {
        let height = grid.len();
        for (row_idx, (row, starts)) in table.rows.iter().zip(&starts).enumerate() {
            for (cell, &col) in row.cells.iter().zip(starts) {
                let row_end = (row_idx + cell.rowspan.max(1) as usize).min(height);
                let col_end = (col + cell.colspan.max(1) as usize).min(width);
                for slots in &mut grid[row_idx..row_end] {
                    for slot in slots[col.min(col_end)..col_end]
                        .iter_mut()
                        .filter(|slot| slot.is_none())
                    {
                        *slot = Some(cell);
                    }
                }
            }
        }
    }
    grid
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Block, ImageRef, Section, Table, TableCell, TableRow, TextStyle};

    /// A merged table falls back to HTML; its cells' notes and comments still have their text.
    #[test]
    fn a_note_in_an_html_table_keeps_its_text() {
        let mut cell = TableCell::text("total");
        cell.colspan = 2;
        let content = &mut cell.content[0].content;
        content.push(InlineContent::Footnote("estimated".to_string()));
        content.push(InlineContent::Comment(crate::model::Comment {
            text: "by whom?".to_string(),
            author: None,
        }));
        let mut table = Table::new();
        for cells in [vec![cell], vec![TableCell::text("a"), TableCell::text("b")]] {
            let mut row = TableRow::new();
            row.cells = cells;
            table.rows.push(row);
        }
        let mut document = Document::new();
        let mut section = Section::new(0);
        section.push_table(table);
        document.sections.push(section);
        let options = RenderOptions::default().with_table_fallback(TableFallback::Html);
        let render =
            |options: &RenderOptions| crate::render::render_markdown(&document, options).unwrap();
        let markdown = render(&options);
        assert!(markdown.contains("total[^1-1][^1-2]</"), "{markdown}");
        assert!(markdown.contains("[^1-1]: estimated\n\n[^1-2]: Comment: by whom?"));
        let without = render(&options.with_include_comments(false));
        assert!(without.contains("total[^1-1]</"), "{without}");
        assert!(!without.contains("by whom?"));
    }

    /// The three ways a document is rendered write the page header and footer alike, and
    /// only when asked.
    #[test]
    fn page_headers_and_footers_are_written_when_asked_for() {
        let mut section = Section::new(0);
        section.header = Some(vec![
            Paragraph::text("Annual  report"),
            Paragraph::text("a*b"),
        ]);
        section.footer = Some(vec![Paragraph::text("Confidential")]);
        section.push_paragraph(Paragraph::text("body"));
        let mut document = Document::new();
        document.sections.push(section);

        let written = "> *Header: Annual report | a\\*b*\n\nbody\n\n> *Footer: Confidential*";
        for heading_config in [RenderOptions::default().heading_config, None] {
            let options = RenderOptions {
                heading_config,
                ..Default::default()
            };
            let render = |options: &RenderOptions| {
                let whole = crate::render::render_markdown(&document, options).unwrap();
                let section = &document.sections[0];
                let alone =
                    MarkdownRenderer::render_section_standalone(section, &document.styles, options)
                        .unwrap();
                assert_eq!(whole.trim(), alone.trim());
                whole.trim().to_string()
            };
            assert_eq!(render(&options), "body");
            assert_eq!(render(&options.with_include_headers_footers(true)), written);
        }
    }

    #[test]
    fn test_streaming_image_path_includes_extension() {
        // render_section_standalone must use opts.image_id_map to resolve
        // binaryItemIDRef ("image5") → filename with extension ("image5.bmp").
        // Without the map it falls back to the bare ID, omitting the extension.
        let opts = RenderOptions {
            image_id_map: [("image5".to_string(), "image5.bmp".to_string())]
                .into_iter()
                .collect(),
            image_path_prefix: "images/".to_string(),
            ..Default::default()
        };

        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Image(ImageRef::new("image5")));
        section.push_paragraph(para);

        let styles = crate::model::StyleRegistry::new();
        let result = MarkdownRenderer::render_section_standalone(&section, &styles, &opts).unwrap();

        assert!(
            result.contains("images/image5.bmp"),
            "streaming path must resolve image ID to filename with extension; got: {result}"
        );
        assert!(
            !result.contains("images/image5)"),
            "bare ID without extension must not appear in output; got: {result}"
        );
    }

    #[test]
    fn test_streaming_image_path_fallback_when_no_map() {
        // When image_id_map is empty (e.g. HWP5 streaming), the ID is used as-is.
        let opts = RenderOptions {
            image_path_prefix: "images/".to_string(),
            ..Default::default()
        };

        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Image(ImageRef::new("BIN0001.png")));
        section.push_paragraph(para);

        let styles = crate::model::StyleRegistry::new();
        let result = MarkdownRenderer::render_section_standalone(&section, &styles, &opts).unwrap();

        assert!(
            result.contains("images/BIN0001.png"),
            "fallback should pass the ID through unchanged; got: {result}"
        );
    }

    #[test]
    fn test_render_simple_paragraph() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        section.push_paragraph(Paragraph::text("Hello, world!"));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("Hello, world!"));
    }

    fn list_item(text: &str, list_style: ListStyle, level: u8) -> Paragraph {
        let mut para = Paragraph::text(text);
        para.style.list_style = Some(list_style);
        para.style.indent_level = level;
        para
    }

    /// A nested item is indented to the content column of the item it belongs to: the width
    /// of that item's marker (CommonMark 0.31, 5.2) -- three spaces under `1. `, two under
    /// `- `. Fewer than that under `1. ` and the sub-items end the parent list.
    #[test]
    fn test_nested_items_are_indented_to_the_parent_items_content() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        for para in [
            list_item("Water levels", ListStyle::Ordered, 0),
            list_item("North basin", ListStyle::Unordered, 1),
            list_item("Gauge 7", ListStyle::Ordered, 2),
            list_item("South basin", ListStyle::Unordered, 1),
            list_item("Equipment", ListStyle::Ordered, 0),
        ] {
            section.push_paragraph(para);
        }
        doc.sections.push(section);

        let md = MarkdownRenderer::new(RenderOptions::default())
            .render(&doc)
            .unwrap();

        assert!(
            md.contains(
                "1. Water levels\n   - North basin\n     1. Gauge 7\n   - South basin\n1. Equipment"
            ),
            "got {md:?}"
        );
    }

    /// An item with no parent item before it is written at the margin: four spaces after a
    /// paragraph would make it part of that paragraph, after a blank line a code block.
    #[test]
    fn test_an_item_without_a_parent_item_is_not_indented() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        section.push_paragraph(Paragraph::text("Before."));
        section.push_paragraph(list_item("Orphan", ListStyle::Unordered, 2));
        doc.sections.push(section);

        let md = MarkdownRenderer::new(RenderOptions::default())
            .render(&doc)
            .unwrap();

        assert!(md.contains("Before.\n\n- Orphan"), "got {md:?}");
    }

    /// Two sections, each with a footnote whose body holds brackets.
    fn footnoted_document() -> Document {
        let mut doc = Document::new();
        for (index, note) in [(0, "See [1] above."), (1, "Second note.")] {
            let mut section = Section::new(index);
            let mut para = Paragraph::text("Claim");
            para.content.push(InlineContent::Footnote(note.to_string()));
            para.content
                .push(InlineContent::Text(TextRun::new(" holds [x](y).")));
            section.push_paragraph(para);
            doc.sections.push(section);
        }
        doc
    }

    #[test]
    fn a_footnote_is_a_numbered_reference_and_a_definition() {
        let md = MarkdownRenderer::new(RenderOptions::default())
            .render(&footnoted_document())
            .unwrap();
        // The body used to be the label itself — `[^See [1] above.]`, a reference with no
        // definition, which GFM prints as it stands and a `]` in the note cut short.
        assert_eq!(
            md,
            "Claim[^1-1] holds \\[x\\](y).\n\n[^1-1]: See \\[1\\] above.\n\n\
             Claim[^2-1] holds \\[x\\](y).\n\n[^2-1]: Second note.\n\n"
        );
    }

    #[test]
    fn a_section_rendered_alone_labels_its_footnotes_the_same() {
        let doc = footnoted_document();
        let whole = MarkdownRenderer::new(RenderOptions::default())
            .render(&doc)
            .unwrap();
        let styles = crate::model::StyleRegistry::default();
        let alone: String = doc
            .sections
            .iter()
            .map(|section| {
                MarkdownRenderer::render_section_standalone(
                    section,
                    &styles,
                    &RenderOptions::default(),
                )
                .unwrap()
            })
            .collect();
        assert_eq!(alone, whole);
    }

    #[test]
    fn test_render_heading() {
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(2));
        para.content
            .push(InlineContent::Text(TextRun::new("Section Title")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("## Section Title"));
    }

    /// `RenderOptions::default()` leaves `refine` off — the last line of
    /// defense protecting deployed consumers (design doc's "기본 경로 불변
    /// 회귀 테스트"). A Windows-style `image_path_prefix` is exactly the
    /// kind of value `unparser_shared::refine`'s link/image path pass would normalize, so
    /// its survival here proves refine did not run.
    #[test]
    fn test_refine_off_by_default_leaves_backslash_image_paths_untouched() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Image(ImageRef::new("image1.png")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let options = RenderOptions {
            image_path_prefix: "assets\\sub\\".to_string(),
            ..Default::default()
        };
        assert!(options.refine.is_none());

        let renderer = MarkdownRenderer::new(options);
        let result = renderer.render(&doc).unwrap();

        assert!(
            result.contains("assets\\sub\\image1.png"),
            "refine must not run when RenderOptions::default() leaves it off: {result:?}"
        );
    }

    /// The batch path wires `RenderOptions.refine` into `unparser_shared::refine::refine`
    /// after rendering (`render()`'s outer wrapper) — this exercises the
    /// wiring end to end, not the refine pass's own logic (that's
    /// `unparser-shared`'s test suite).
    #[test]
    fn test_refine_on_normalizes_backslash_image_paths() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Image(ImageRef::new("image1.png")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let options = RenderOptions {
            image_path_prefix: "assets\\sub\\".to_string(),
            ..Default::default()
        }
        .with_refine();

        let renderer = MarkdownRenderer::new(options);
        let result = renderer.render(&doc).unwrap();

        assert!(
            result.contains("assets/sub/image1.png"),
            "refine should normalize backslashes to forward slashes: {result:?}"
        );
        assert!(
            !result.contains('\\'),
            "no backslash should remain: {result:?}"
        );
    }

    #[test]
    fn test_render_bold_text() {
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "bold text",
            TextStyle::bold(),
        )));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("**bold text**"));
    }

    #[test]
    fn test_bold_whitespace_outside_markers() {
        // Leading/trailing whitespace must sit OUTSIDE the ** markers,
        // otherwise CommonMark does not treat it as emphasis (`**  1  **` fails).
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "title", // non-bold lead run
            TextStyle::default(),
        )));
        para.content.push(InlineContent::Text(TextRun::with_style(
            "  1", // bold run that begins with whitespace (e.g. after a tab)
            TextStyle::bold(),
        )));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Whitespace is preserved but lives outside the markers.
        assert!(result.contains("title  **1**"), "got: {result:?}");
        assert!(!result.contains("**  1**"), "broken emphasis: {result:?}");
    }

    /// Render one paragraph of `(text, style)` runs.
    fn render_runs(runs: &[(&str, TextStyle)]) -> String {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        for (text, style) in runs {
            para.content.push(InlineContent::Text(TextRun::with_style(
                *text,
                style.clone(),
            )));
        }
        section.push_paragraph(para);
        doc.sections.push(section);
        MarkdownRenderer::new(RenderOptions::default())
            .render(&doc)
            .unwrap()
    }

    #[test]
    fn test_punctuation_against_a_word_stays_outside_the_markers() {
        // `32*, s*` is not emphasis in CommonMark: a delimiter whose inside is punctuation
        // must have whitespace or punctuation outside it.
        let italic = TextStyle {
            italic: true,
            ..TextStyle::default()
        };
        let result = render_runs(&[
            ("n = 32", TextStyle::default()),
            (", s", italic.clone()),
            (" = 48", TextStyle::default()),
            (",", italic),
            (" and", TextStyle::default()),
        ]);
        assert!(result.contains("n = 32, *s* = 48, and"), "got: {result:?}");
    }

    #[test]
    fn test_emphasis_goes_inside_a_superscript_tag() {
        // `x**<sup>2</sup>**` is not emphasis: the opener touches `x` outside and `<` inside.
        let mut bold_sup = TextStyle::bold();
        bold_sup.superscript = true;
        let result = render_runs(&[("x", TextStyle::default()), ("2", bold_sup)]);
        assert!(result.contains("x<sup>**2**</sup>"), "got: {result:?}");
    }

    /// The same document renders the same every time: two resources whose names differ only in
    /// the extension resolve one image reference the same way, and sizes used equally often
    /// make the same body size — neither is left to the order a map hands its entries out in.
    /// (Each render builds its maps anew, with new seeds, even inside one process.)
    #[test]
    fn test_the_same_document_renders_the_same_every_time() {
        use crate::model::{Resource, ResourceType};

        let build = || {
            let mut doc = Document::new();
            for name in ["image2.jpg", "image1.png", "image1.bmp", "image3.gif"] {
                doc.resources.insert(
                    name.to_string(),
                    Resource::new(ResourceType::Image, vec![1, 2, 3]),
                );
            }
            let styled = |text: &str, size: f32| {
                InlineContent::Text(TextRun::with_style(
                    text,
                    TextStyle {
                        font_size: Some(size),
                        ..Default::default()
                    },
                ))
            };
            let mut section = Section::new(0);
            for (small, large) in [(10.0, 14.0), (12.0, 16.0), (10.0, 14.0)] {
                let mut para = Paragraph::new();
                para.content.push(styled("tie tie tie", small));
                para.content.push(styled("tie tie tie", large));
                section.push_paragraph(para);
            }
            let mut para = Paragraph::new();
            para.content
                .push(InlineContent::Image(ImageRef::new("image1")));
            section.push_paragraph(para);
            doc.sections.push(section);
            doc
        };
        let render = |doc: &Document| {
            (
                MarkdownRenderer::new(RenderOptions::default())
                    .render(doc)
                    .unwrap(),
                serde_json::to_string(doc).unwrap(),
            )
        };
        let first = render(&build());
        // `image1.bmp` sorts before `image1.png`: the later name is the one the reference names.
        assert!(first.0.contains("image1.png"), "{}", first.0);
        for run in 1..24 {
            assert_eq!(render(&build()), first, "run {run} differs from the first");
        }
    }

    #[test]
    fn test_floating_image_standalone_block() {
        // A floating image (stamp/signature) following heading text must not
        // glue to the text — it sits on its own line and is still preserved.
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "heading text",
            TextStyle::bold(),
        )));
        para.content
            .push(InlineContent::Image(ImageRef::new("stamp").floating(true)));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("**heading text**"), "got: {result:?}");
        // Image not fused onto the text line.
        assert!(
            !result.contains("**heading text**!["),
            "image glued to text: {result:?}"
        );
        // Image preserved on its own line.
        assert!(result.contains("\n![image]"), "not standalone: {result:?}");
    }

    #[test]
    fn test_bold_trailing_space_preserved_before_next_run() {
        // Diagnostic: "1. "(bold) followed by "바코드"(plain) must keep the
        // separating space: "**1.** 바코드", not "**1.**바코드".
        let mut doc = Document::new();
        let mut section = Section::new(0);
        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "1. ",
            TextStyle::bold(),
        )));
        para.content
            .push(InlineContent::Text(TextRun::new("바코드")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();
        assert!(
            result.contains("**1.** 바코드"),
            "space dropped: {result:?}"
        );
    }

    #[test]
    fn test_inline_image_stays_inline() {
        // Non-floating (default) images keep inline rendering.
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::new("see ")));
        para.content
            .push(InlineContent::Image(ImageRef::new("img")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("see ![image]"), "not inline: {result:?}");
    }

    #[test]
    fn test_escape_markdown() {
        assert_eq!(escape_markdown("*bold*"), "\\*bold\\*");
        // Brackets are text: `[x](y)` would be a link, a line `[x]: y` a definition.
        assert_eq!(escape_markdown("[link]"), r"\[link\]");
        assert_eq!(escape_markdown("a|b|c"), "a\\|b\\|c");
    }

    /// A paragraph the document does not number or style whose text starts like a list item,
    /// a heading or a quote stays a paragraph: the marker is escaped. With escaping off the
    /// text is written as it is.
    #[test]
    fn text_that_starts_like_a_block_marker_stays_text() {
        let render = |text: &str, escape: bool| {
            let mut doc = Document::new();
            let mut section = Section::new(0);
            section.push_paragraph(Paragraph::text(text));
            doc.sections.push(section);
            let options = RenderOptions {
                escape_special_chars: escape,
                ..RenderOptions::default()
            };
            MarkdownRenderer::new(options).render(&doc).unwrap()
        };
        for (text, md) in [
            ("1. 목적", "1\\. 목적"),
            ("# 해시로 시작", "\\# 해시로 시작"),
            ("> 인용처럼", "\\> 인용처럼"),
            ("- 대시로 시작", "\\- 대시로 시작"),
        ] {
            let out = render(text, true);
            assert!(out.contains(md), "{text}: {out:?}");
        }
        assert!(render("1. 목적", false).contains("1. 목적"));
        // A bullet character the renderer maps to a list marker is still the item's marker.
        assert!(render("● 항목", true).contains("- 항목"));
    }

    #[test]
    fn test_empty_heading_skipped() {
        // Empty headings should not be output
        let mut doc = Document::new();
        let mut section = Section::new(0);

        // Create an empty heading (heading_level > 0 but no content)
        let para = Paragraph::with_style(crate::model::ParagraphStyle::heading(3));
        section.push_paragraph(para);

        // Also add a normal paragraph for output
        section.push_paragraph(Paragraph::text("Normal content"));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should NOT contain empty heading markers
        assert!(
            !result.contains("###"),
            "Empty heading should be skipped: {}",
            result
        );
        // Should still contain normal content
        assert!(result.contains("Normal content"));
    }

    #[test]
    fn test_image_only_heading_no_markers() {
        // Image-only paragraphs should not have heading markers
        let mut doc = Document::new();
        let mut section = Section::new(0);

        // Create a paragraph with heading style but only an image
        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(2));
        para.content
            .push(InlineContent::Image(ImageRef::new("test_image")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should contain the image but NOT heading markers
        assert!(
            result.contains("![image]"),
            "Image should be rendered: {}",
            result
        );
        assert!(
            !result.contains("##"),
            "Image-only paragraph should not have heading markers: {}",
            result
        );
    }

    #[test]
    fn test_heading_with_text_works() {
        // Normal headings with text should still work
        // Note: With normalize_levels=true (default), H4 is normalized to H2
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(4));
        para.content
            .push(InlineContent::Text(TextRun::new("Real Heading")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // H4 is normalized to H2 (normalize_min_level=2)
        assert!(
            result.contains("## Real Heading"),
            "Normal heading should work (normalized to H2): {}",
            result
        );
    }

    #[test]
    fn test_korean_bullet_marker_not_heading() {
        // Paragraphs starting with Korean bullet markers should not be headings
        let mut doc = Document::new();
        let mut section = Section::new(0);

        // Korean jamo 'ㅇ' as bullet marker
        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(2));
        para.content
            .push(InlineContent::Text(TextRun::new("ㅇ항목 내용입니다")));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            !result.contains("##"),
            "Korean bullet marker should not be heading: {}",
            result
        );
        assert!(
            result.contains("ㅇ항목"),
            "Content should still be present: {}",
            result
        );
    }

    #[test]
    fn test_long_text_not_heading() {
        // Very long text (>80 chars) should not be treated as a heading
        let mut doc = Document::new();
        let mut section = Section::new(0);

        // This text is exactly 100+ characters to ensure it exceeds MAX_HEADING_TEXT_LENGTH (80)
        let long_text = "이것은 매우 긴 문장입니다. 제목으로 사용하기에는 너무 길어서 본문으로 처리되어야 합니다. 일반적인 제목은 짧고 간결해야 하며, 본문과 구분되어야 합니다.";
        assert!(
            long_text.chars().count() > 80,
            "Test text should be longer than 80 chars"
        );

        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(3));
        para.content
            .push(InlineContent::Text(TextRun::new(long_text)));
        section.push_paragraph(para);
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            !result.contains("###"),
            "Long text should not have heading markers: {}",
            result
        );
        assert!(
            result.contains("이것은 매우"),
            "Content should still be present: {}",
            result
        );
    }

    #[test]
    fn test_max_heading_level_capped() {
        // Heading levels beyond max should be capped
        // With normalize_levels=true: H6 → H4 (capped) → H2 (normalized)
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(6));
        para.content
            .push(InlineContent::Text(TextRun::new("Deep Heading")));
        section.push_paragraph(para);
        doc.sections.push(section);

        // Default max_heading_level is 4, normalize_min_level is 2
        // H6 → capped to H4 → normalized to H2
        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            result.contains("## Deep Heading"),
            "Heading level 6 should be capped and normalized to 2: {}",
            result
        );
        assert!(
            !result.contains("######"),
            "Should not have 6 hash marks: {}",
            result
        );
    }

    /// `max_heading_level` bounds the output on the default path, where the heading analyzer
    /// decides — it used to reach only the path without the analyzer, so setting it changed
    /// nothing unless heading analysis had been switched off.
    #[test]
    fn max_heading_level_bounds_headings_found_by_the_analyzer() {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        for (level, text) in [(2, "Top"), (3, "Middle"), (4, "Bottom")] {
            let mut para = Paragraph::with_style(crate::model::ParagraphStyle::heading(level));
            para.content.push(InlineContent::Text(TextRun::new(text)));
            section.push_paragraph(para);
        }
        doc.sections.push(section);

        let render = |options: RenderOptions| {
            assert!(
                options.heading_config.is_some(),
                "the default path runs the analyzer"
            );
            MarkdownRenderer::new(options).render(&doc).unwrap()
        };
        let default = render(RenderOptions::default());
        assert!(default.contains("#### Bottom"), "{default}");

        let capped = render(RenderOptions::default().with_max_heading_level(2));
        assert!(capped.contains("## Top"), "{capped}");
        assert!(capped.contains("## Middle"), "{capped}");
        assert!(capped.contains("## Bottom"), "{capped}");
        assert!(!capped.contains("###"), "{capped}");
    }

    #[test]
    fn test_single_row_table_as_plain_text() {
        // Single-row tables (used as decorative boxes) should render as plain text
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let table = Table {
            rows: vec![TableRow {
                cells: vec![TableCell::text("박스 안의"), TableCell::text("텍스트")],
                is_header: false,
            }],
            column_widths: vec![],
            has_header: false,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should NOT contain table markers
        assert!(
            !result.contains("|"),
            "Single-row table should not use pipe syntax: {}",
            result
        );
        assert!(
            !result.contains(":---"),
            "Single-row table should not have separator: {}",
            result
        );

        // Should contain the text
        assert!(
            result.contains("박스 안의"),
            "Text content should be present: {}",
            result
        );
        assert!(
            result.contains("텍스트"),
            "Text content should be present: {}",
            result
        );
    }

    #[test]
    fn test_multi_row_table_renders_as_table() {
        // Multi-row tables should render as proper markdown tables
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![TableCell::text("Header 1"), TableCell::text("Header 2")],
                    is_header: true,
                },
                TableRow {
                    cells: vec![TableCell::text("Data 1"), TableCell::text("Data 2")],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: true,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should contain table markers
        assert!(
            result.contains("|"),
            "Multi-row table should use pipe syntax: {}",
            result
        );
        assert!(
            result.contains(":---"),
            "Multi-row table should have separator: {}",
            result
        );
    }
}

#[cfg(test)]
mod font_size_heading_tests {
    use super::*;

    #[test]
    fn test_symbol_without_large_font_is_not_heading() {
        use crate::model::{
            Block, Document, InlineContent, Paragraph, ParagraphStyle, Section, TextRun, TextStyle,
        };

        // Symbol markers like ◎, ※ should NOT be headings without larger font size
        let doc = Document {
            sections: vec![Section {
                content: vec![Block::Paragraph(Paragraph {
                    style: ParagraphStyle {
                        heading_level: 0,
                        ..Default::default()
                    },
                    content: vec![InlineContent::Text(TextRun {
                        text: "※ This is a note, not a heading".to_string(),
                        style: TextStyle {
                            font_size: Some(12.0), // Same as body text
                            ..Default::default()
                        },
                    })],
                })],
                ..Default::default()
            }],
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should NOT be a heading (no ## prefix)
        assert!(
            !result.contains("## ※"),
            "Symbol with normal font size should not be heading, got: {}",
            result
        );
    }

    #[test]
    fn test_large_font_becomes_heading() {
        use crate::model::{
            Block, Document, InlineContent, Paragraph, ParagraphStyle, Section, TextRun, TextStyle,
        };

        // Create document with body text (12pt) and a larger title (16pt)
        let doc = Document {
            sections: vec![Section {
                content: vec![
                    // Body text to establish baseline
                    Block::Paragraph(Paragraph {
                        style: ParagraphStyle::default(),
                        content: vec![InlineContent::Text(TextRun {
                            text: "This is body text with normal font size.".to_string(),
                            style: TextStyle {
                                font_size: Some(12.0),
                                ..Default::default()
                            },
                        })],
                    }),
                    // Larger font text should become heading
                    Block::Paragraph(Paragraph {
                        style: ParagraphStyle::default(),
                        content: vec![InlineContent::Text(TextRun {
                            text: "Section Title".to_string(),
                            style: TextStyle {
                                font_size: Some(16.0), // 133% of 12pt
                                ..Default::default()
                            },
                        })],
                    }),
                ],
                ..Default::default()
            }],
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should be a heading (has ## or ### prefix)
        assert!(
            result.contains("# Section Title")
                || result.contains("## Section Title")
                || result.contains("### Section Title"),
            "Large font text should become heading, got: {}",
            result
        );
    }

    #[test]
    fn test_list_markers_not_heading() {
        // List markers should never be headings regardless of font size
        let marker = '•';
        assert!(
            LIST_MARKERS.contains(&marker),
            "• should be in LIST_MARKERS"
        );
    }
}

#[cfg(test)]
mod bullet_blockquote_tests {
    use super::*;
    use crate::model::{
        Block, Document, InlineContent, Paragraph, ParagraphStyle, Section, TextRun,
    };

    fn render_single_paragraph(text: &str) -> String {
        let doc = Document {
            sections: vec![Section {
                content: vec![Block::Paragraph(Paragraph {
                    style: ParagraphStyle::default(),
                    content: vec![InlineContent::Text(TextRun::new(text.to_string()))],
                })],
                ..Default::default()
            }],
            ..Default::default()
        };
        let renderer = MarkdownRenderer::new(RenderOptions::default());
        renderer.render(&doc).unwrap()
    }

    #[test]
    fn test_detect_bullet_prefix_filled() {
        assert_eq!(detect_bullet_prefix("● 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("■ 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("◆ 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("◼ 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("◾ 항목"), Some(("- ", true)));
    }

    #[test]
    fn test_detect_bullet_prefix_hollow() {
        assert_eq!(detect_bullet_prefix("○ 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("□ 항목"), Some(("- ", true)));
        assert_eq!(detect_bullet_prefix("◇ 항목"), Some(("- ", true)));
    }

    #[test]
    fn test_detect_bullet_prefix_sub_item() {
        // ◦ should produce indented sub-item
        assert_eq!(detect_bullet_prefix("◦ 하위항목"), Some(("  - ", true)));
    }

    #[test]
    fn test_detect_bullet_prefix_blockquote() {
        // ※ should produce blockquote, NOT strip the char
        assert_eq!(detect_bullet_prefix("※ 참고사항"), Some(("> ", false)));
    }

    #[test]
    fn test_detect_bullet_prefix_checkmarks() {
        assert_eq!(detect_bullet_prefix("✓ 완료"), Some(("- [x] ", true)));
        assert_eq!(detect_bullet_prefix("✗ 미완료"), Some(("- [ ] ", true)));
    }

    #[test]
    fn test_detect_bullet_prefix_none() {
        assert_eq!(detect_bullet_prefix("일반 텍스트"), None);
        assert_eq!(detect_bullet_prefix("Hello world"), None);
    }

    #[test]
    fn test_strip_leading_bullet_char() {
        assert_eq!(strip_leading_bullet_char("● 항목"), "항목");
        assert_eq!(strip_leading_bullet_char("●항목"), "항목");
        assert_eq!(strip_leading_bullet_char("□ (지원목적)"), "(지원목적)");
    }

    #[test]
    fn test_bullet_renders_as_list() {
        let result = render_single_paragraph("● 첫 번째 항목");
        assert!(
            result.contains("- 첫 번째 항목"),
            "Bullet should render as list item, got: {}",
            result
        );
        assert!(
            !result.contains('●'),
            "Bullet char should be stripped, got: {}",
            result
        );
    }

    #[test]
    fn test_sub_bullet_renders_indented() {
        let result = render_single_paragraph("◦ 하위 항목");
        assert!(
            result.contains("  - 하위 항목"),
            "Sub-bullet should render as indented list item, got: {}",
            result
        );
    }

    #[test]
    fn test_blockquote_renders_with_note_char() {
        let result = render_single_paragraph("※ 참고사항입니다");
        assert!(
            result.contains("> ※ 참고사항입니다"),
            "※ should render as blockquote keeping the char, got: {}",
            result
        );
    }

    #[test]
    fn test_new_bullet_chars_in_list_markers() {
        // Ensure newly added bullet chars are in LIST_MARKERS
        assert!(LIST_MARKERS.contains(&'◼'));
        assert!(LIST_MARKERS.contains(&'◾'));
        assert!(LIST_MARKERS.contains(&'◦'));
    }
}

#[cfg(test)]
mod table_cell_content_tests {
    use super::*;
    use crate::model::{Block, Document, Paragraph, Section, Table, TableCell, TableRow};

    #[test]
    fn test_single_paragraph_cell_no_br() {
        // Cell with single paragraph should not have <br>
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![TableCell::text("Header")],
                    is_header: true,
                },
                TableRow {
                    cells: vec![TableCell::text("Simple text")],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: true,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            !result.contains("<br>"),
            "Single paragraph cell should not have <br>, got: {}",
            result
        );
    }

    #[test]
    fn test_multi_paragraph_cell_uses_br() {
        // Cell with multiple paragraphs should use <br>
        let cell = TableCell {
            content: vec![
                Paragraph::text("첫 번째 항목"),
                Paragraph::text("두 번째 항목"),
                Paragraph::text("세 번째 항목"),
            ],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let mut doc = Document::new();
        let mut section = Section::new(0);

        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![TableCell::text("내용")],
                    is_header: true,
                },
                TableRow {
                    cells: vec![cell],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: true,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            result.contains("<br>"),
            "Multi-paragraph cell should use <br>, got: {}",
            result
        );
        assert!(
            result.contains("첫 번째 항목<br>두 번째 항목<br>세 번째 항목"),
            "Paragraphs should be joined with <br>, got: {}",
            result
        );
    }

    #[test]
    fn test_empty_paragraphs_filtered() {
        // Empty paragraphs in cell should be filtered out
        let cell = TableCell {
            content: vec![
                Paragraph::text("유효한 텍스트"),
                Paragraph::new(), // empty
                Paragraph::text("또 다른 텍스트"),
            ],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert_eq!(result, "유효한 텍스트<br>또 다른 텍스트");
    }

    #[test]
    fn a_form_table_mostly_empty_keeps_its_columns() {
        // A form-style table holds mostly empty cells (the blanks to fill in). It stays a
        // table: reading it as lines of text loses which value sits under which column.
        let mut doc = Document::new();
        let mut section = Section::new(0);

        // 4-column table where most cells are empty (form-style)
        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![
                        TableCell::text("이름"),
                        TableCell::text("홍길동"),
                        TableCell::new(), // empty
                        TableCell::new(), // empty
                    ],
                    is_header: false,
                },
                TableRow {
                    cells: vec![
                        TableCell::text("연락처"),
                        TableCell::new(), // empty
                        TableCell::new(), // empty
                        TableCell::new(), // empty
                    ],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: false,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(
            result.contains(":---"),
            "a sparse table is still a Markdown table, got: {result}"
        );
        // The value sits in its own column, the blanks after it keep theirs.
        assert!(result.contains("| 이름 | 홍길동 |  |  |"), "got: {result}");
        assert!(result.contains("| 연락처 |  |  |  |"), "got: {result}");
    }

    /// A one-cell table holding `text`, its cell holding `nested`.
    fn holder(text: &str, nested: Vec<Table>) -> Table {
        let mut cell = TableCell::text(text);
        cell.nested_tables = nested;
        let mut row = TableRow::new();
        row.cells = vec![cell, TableCell::text("side")];
        let mut other = TableRow::new();
        other.cells = vec![TableCell::text("below"), TableCell::text("value")];
        Table {
            rows: vec![row, other],
            column_widths: vec![],
            has_header: true,
        }
    }

    fn render_table_alone(table: Table) -> String {
        render_table_with(RenderOptions::default(), table)
    }

    fn render_table_with(options: RenderOptions, table: Table) -> String {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        section.content.push(Block::Table(table));
        doc.sections.push(section);
        MarkdownRenderer::new(options).render(&doc).unwrap()
    }

    #[test]
    fn a_nested_table_is_a_table_after_the_one_that_holds_it() {
        let mut inner = Table::new();
        for (a, b) in [("col A", "col B"), ("a1", "b1")] {
            let mut row = TableRow::new();
            row.cells = vec![TableCell::text(a), TableCell::text(b)];
            inner.rows.push(row);
        }
        let result = render_table_alone(holder("outer", vec![inner]));

        // The holder's cell keeps its own text only; the nested table is not folded into it.
        assert!(result.contains("| outer |"), "got: {result}");
        assert!(!result.contains("outer<br>"), "got: {result}");
        let holder_at = result.find("| outer |").unwrap();
        let nested_at = result
            .find("| col A | col B |")
            .expect("nested table header");
        assert!(
            holder_at < nested_at,
            "nested table follows its holder: {result}"
        );
        assert!(result.contains("| a1 | b1 |"), "got: {result}");
    }

    fn one_row(cells: &[&str]) -> Table {
        let mut row = TableRow::new();
        row.cells = cells.iter().map(|text| TableCell::text(*text)).collect();
        Table {
            rows: vec![row],
            column_widths: vec![],
            has_header: false,
        }
    }

    #[test]
    fn a_nested_table_of_one_row_is_text_of_its_cell() {
        let result = render_table_alone(holder("", vec![one_row(&["from", "to"])]));
        assert!(result.contains("| from to | side |"), "got: {result}");
        let result = render_table_alone(holder("outer", vec![one_row(&["boxed"])]));
        assert!(
            result.contains("| outer<br>boxed | side |"),
            "got: {result}"
        );
        assert_eq!(result.matches("boxed").count(), 1, "got: {result}");
    }

    #[test]
    fn a_nested_table_of_one_row_is_text_of_its_cell_in_html() {
        let mut table = holder("outer", vec![one_row(&["from", "to"])]);
        table.rows[1].cells[0].colspan = 2;
        table.rows[1].cells.pop();
        let options = RenderOptions::default().with_table_fallback(TableFallback::Html);
        let result = render_table_with(options, table);
        assert!(result.contains("<td>outer\nfrom to</td>"), "got: {result}");
        assert_eq!(result.matches("from").count(), 1, "got: {result}");
    }

    #[test]
    fn an_empty_paragraph_does_not_end_an_html_table() {
        let mut cell = TableCell::text("first");
        cell.content.push(Paragraph::new());
        cell.content.push(Paragraph::text("second"));
        cell.colspan = 2;
        let mut row = TableRow::new();
        row.cells = vec![cell];
        let mut table = holder("outer", vec![]);
        table.rows.push(row);
        let options = RenderOptions::default().with_table_fallback(TableFallback::Html);
        let result = render_table_with(options, table);
        assert!(result.contains(">first\nsecond</td>"), "got: {result}");
    }

    #[test]
    fn what_a_box_holds_follows_it() {
        let mut inner = one_row(&["a", "b"]);
        inner.rows.push(one_row(&["c", "d"]).rows.remove(0));
        let mut boxed = one_row(&["caption"]);
        boxed.rows[0].cells[0].nested_tables = vec![inner];
        // In a table the box is its cell's text, and the table in the box comes after both.
        let result = render_table_alone(holder("", vec![boxed.clone()]));
        assert!(result.contains("| caption | side |"), "got: {result}");
        assert!(result.contains("| c | d |"), "got: {result}");
        // A box that frames others keeps each of them a paragraph.
        let mut frame = one_row(&["title"]);
        frame.rows[0].cells[0].nested_tables = vec![boxed];
        let result = render_table_alone(frame);
        assert!(
            result.contains("title\n\ncaption\n\n| a | b |"),
            "got: {result}"
        );
    }

    #[test]
    fn nested_tables_render_depth_first_in_reading_order() {
        let leaf = |text: &str| {
            let mut row = TableRow::new();
            row.cells = vec![TableCell::text(text), TableCell::text("x")];
            let mut row2 = TableRow::new();
            row2.cells = vec![TableCell::text("y"), TableCell::text("z")];
            Table {
                rows: vec![row, row2],
                column_widths: vec![],
                has_header: true,
            }
        };
        let middle = holder("middle", vec![leaf("leaf")]);
        let second = leaf("second");
        let result = render_table_alone(holder("top", vec![middle, second]));
        let order: Vec<usize> = ["| top |", "| middle |", "| leaf |", "| second |"]
            .iter()
            .map(|needle| {
                result
                    .find(needle)
                    .unwrap_or_else(|| panic!("{needle} in {result}"))
            })
            .collect();
        assert!(
            order.windows(2).all(|w| w[0] < w[1]),
            "order {order:?} in {result}"
        );
    }

    fn render_rows(rows: Vec<Vec<TableCell>>) -> String {
        render_rows_with(RenderOptions::default(), rows)
    }

    fn render_rows_with(options: RenderOptions, rows: Vec<Vec<TableCell>>) -> String {
        let mut doc = Document::new();
        let mut section = Section::new(0);
        let table = Table {
            rows: rows
                .into_iter()
                .enumerate()
                .map(|(i, cells)| TableRow {
                    cells,
                    is_header: i == 0,
                })
                .collect(),
            column_widths: vec![],
            has_header: true,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);
        MarkdownRenderer::new(options).render(&doc).unwrap()
    }

    fn spanned(text: &str, rowspan: u32, colspan: u32) -> TableCell {
        TableCell {
            content: vec![Paragraph::text(text)],
            rowspan,
            colspan,
            ..Default::default()
        }
    }

    #[test]
    fn a_cell_pushed_right_by_a_vertical_merge_keeps_its_column() {
        // Row 2 has two cells, but column 0 is still the merge from row 1, so its cells sit in
        // columns 1 and 2: the table is three columns wide, not the two its rows' spans sum to.
        let md = render_rows(vec![
            vec![
                spanned("A", 2, 1),
                TableCell::text("b"),
                TableCell::text("x"),
            ],
            vec![TableCell::text("c"), TableCell::text("d")],
            vec![
                TableCell::text("e"),
                TableCell::text("f"),
                TableCell::text("g"),
            ],
        ]);
        let rows: Vec<&str> = md.lines().filter(|l| l.starts_with('|')).collect();
        assert_eq!(rows[2], "| | c | d |", "{md}");
        assert_eq!(rows[3], "| e | f | g |", "{md}");
    }

    fn table_rows(md: &str) -> Vec<&str> {
        md.lines().filter(|l| l.starts_with('|')).collect()
    }

    fn repeat() -> RenderOptions {
        RenderOptions::default().with_table_fallback(TableFallback::Repeat)
    }

    #[test]
    fn repeat_writes_a_vertical_merge_into_every_row_it_spans() {
        let rows = || {
            vec![
                vec![TableCell::text("분야"), TableCell::text("사업명")],
                vec![spanned("교육", 3, 1), TableCell::text("디지털 교과서")],
                vec![TableCell::text("AI 튜터")],
                vec![TableCell::text("교원 연수")],
                vec![TableCell::text("복지"), TableCell::text("돌봄 지원")],
            ]
        };
        let md = render_rows_with(repeat(), rows());
        assert_eq!(
            table_rows(&md),
            [
                "| 분야 | 사업명 |",
                "| :--- | :--- |",
                "| 교육 | 디지털 교과서 |",
                "| 교육 | AI 튜터 |",
                "| 교육 | 교원 연수 |",
                "| 복지 | 돌봄 지원 |",
            ],
            "{md}"
        );
        // The default still leaves the covered positions empty.
        assert!(render_rows(rows()).contains("| | AI 튜터 |"));
    }

    /// Two merges that claim the same position -- a table the format should not hold -- leave
    /// it to the cell that reached it first, row by row, as the other two renderers do.
    #[test]
    fn repeat_leaves_a_position_two_merges_claim_to_the_first() {
        let md = render_rows_with(
            repeat(),
            vec![
                vec![TableCell::text("h1"), TableCell::text("h2")],
                vec![TableCell::text("P"), spanned("Q", 2, 1)],
                // R starts in column 0 and spans into column 1, which Q's merge already holds.
                vec![spanned("R", 1, 2)],
            ],
        );
        let rows = table_rows(&md);
        assert_eq!(rows[3], "| R | Q |", "{md}");
    }

    /// A merged cell is rendered once and its text written into every position it covers:
    /// a footnote in it is one note, referenced from each row, not one note per row.
    #[test]
    fn repeat_keeps_one_footnote_for_a_merged_cell() {
        let mut noted = spanned("교육", 2, 1);
        noted.content[0]
            .content
            .push(InlineContent::Footnote("2026 기준".to_string()));
        let md = render_rows_with(
            repeat(),
            vec![
                vec![TableCell::text("분야"), TableCell::text("사업명")],
                vec![noted, TableCell::text("디지털 교과서")],
                vec![TableCell::text("AI 튜터")],
            ],
        );
        let rows = table_rows(&md);
        assert_eq!(rows[2], "| 교육[^1-1] | 디지털 교과서 |", "{md}");
        assert_eq!(rows[3], "| 교육[^1-1] | AI 튜터 |", "{md}");
        assert_eq!(md.matches("]: 2026 기준").count(), 1, "{md}");
    }

    #[test]
    fn repeat_writes_a_horizontal_merge_into_every_column_it_spans() {
        let md = render_rows_with(
            repeat(),
            vec![
                vec![TableCell::text("구분"), spanned("2027년", 1, 2)],
                vec![
                    TableCell::text(""),
                    TableCell::text("상반기"),
                    TableCell::text("하반기"),
                ],
                vec![
                    TableCell::text("예산"),
                    TableCell::text("10"),
                    TableCell::text("12"),
                ],
            ],
        );
        let rows = table_rows(&md);
        assert_eq!(rows[0], "| 구분 | 2027년 | 2027년 |", "{md}");
        assert_eq!(rows[3], "| 예산 | 10 | 12 |", "{md}");
    }

    #[test]
    fn repeat_fills_a_block_merge_and_keeps_later_cells_in_their_columns() {
        let md = render_rows_with(
            repeat(),
            vec![
                vec![spanned("A", 2, 2), TableCell::text("b")],
                vec![TableCell::text("c")],
                vec![
                    TableCell::text("d"),
                    TableCell::text("e"),
                    TableCell::text("f"),
                ],
            ],
        );
        let rows = table_rows(&md);
        assert_eq!(rows[0], "| A | A | b |", "{md}");
        assert_eq!(rows[2], "| A | A | c |", "{md}");
        assert_eq!(rows[3], "| d | e | f |", "{md}");
    }

    #[test]
    fn repeat_clips_a_span_that_runs_past_the_table() {
        let md = render_rows_with(
            repeat(),
            vec![
                vec![spanned("A", 5, 1), TableCell::text("b")],
                vec![TableCell::text("c")],
            ],
        );
        assert_eq!(table_rows(&md).len(), 3, "{md}");
        assert!(md.contains("| A | c |"), "{md}");
    }

    #[test]
    fn repeat_leaves_tables_without_merges_unchanged() {
        let rows = || {
            vec![
                vec![TableCell::text("a"), TableCell::text("b")],
                vec![TableCell::text("c"), TableCell::text("d")],
            ]
        };
        assert_eq!(render_rows_with(repeat(), rows()), render_rows(rows()));
    }

    #[test]
    fn a_row_wider_than_the_spans_of_another_keeps_every_cell() {
        let md = render_rows(vec![
            vec![spanned("A", 2, 1), TableCell::text("b")],
            vec![TableCell::text("c"), TableCell::text("d")],
        ]);
        assert!(md.contains("| c | d |"), "{md}");
    }

    #[test]
    fn test_full_span_rows_as_text() {
        // Table where all rows have full-width colspan should render as text
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let full_span_cell = |text: &str| -> TableCell {
            TableCell {
                content: vec![Paragraph::text(text)],
                rowspan: 1,
                colspan: 3, // full span (total_cols = 3)
                ..Default::default()
            }
        };

        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![full_span_cell("첫째 행 전체 텍스트")],
                    is_header: false,
                },
                TableRow {
                    cells: vec![full_span_cell("둘째 행 전체 텍스트")],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: false,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Full-span table should be rendered as plain text, not table
        assert!(
            !result.contains("|"),
            "Full-span table should be plain text, got: {}",
            result
        );
        assert!(result.contains("첫째 행 전체 텍스트"));
        assert!(result.contains("둘째 행 전체 텍스트"));
    }

    #[test]
    fn test_normal_table_still_uses_markdown() {
        // Table with low empty cell ratio should still use markdown format
        let mut doc = Document::new();
        let mut section = Section::new(0);

        let table = Table {
            rows: vec![
                TableRow {
                    cells: vec![TableCell::text("항목"), TableCell::text("내용")],
                    is_header: true,
                },
                TableRow {
                    cells: vec![TableCell::text("A"), TableCell::text("설명 A")],
                    is_header: false,
                },
                TableRow {
                    cells: vec![TableCell::text("B"), TableCell::text("설명 B")],
                    is_header: false,
                },
            ],
            column_widths: vec![],
            has_header: true,
        };
        section.content.push(Block::Table(table));
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        // Should use pipe-style table (not sparse)
        assert!(
            result.contains("|"),
            "Normal table should use markdown format, got: {}",
            result
        );
        assert!(
            result.contains(":---"),
            "Normal table should have separator, got: {}",
            result
        );
    }

    #[test]
    fn test_cell_with_bold_text() {
        use crate::model::{InlineContent, TextRun, TextStyle};

        // Cell with bold text should render with ** markers
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Text(TextRun::with_style(
                    "강조 텍스트",
                    TextStyle {
                        bold: true,
                        ..Default::default()
                    },
                ))],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("**강조 텍스트**"),
            "Bold text in cell should have ** markers, got: {}",
            result
        );
    }

    #[test]
    fn test_cell_with_equation() {
        use crate::model::{Equation, InlineContent};

        // Cell with equation should render as LaTeX or code
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Equation(Equation {
                    script: "x^2".to_string(),
                    latex: Some("x^2".to_string()),
                })],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("$x^2$"),
            "Equation in cell should render as LaTeX, got: {}",
            result
        );
    }

    #[test]
    fn an_equation_with_bars_keeps_its_table_cell() {
        use crate::model::{Equation, InlineContent};

        // `|x|` inside `$…$` would split the cell: a GFM table reads `|` before math.
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Equation(Equation {
                    script: "abs x".to_string(),
                    latex: Some(r"\left| x \right|".to_string()),
                })],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };
        let renderer = MarkdownRenderer::new(RenderOptions::default());
        assert_eq!(renderer.render_cell_content(&cell), r"$\left\| x \right\|$");
    }

    #[test]
    fn test_empty_equation_renders_placeholder() {
        use crate::model::{Equation, InlineContent};

        // An equation whose script could not be extracted must leave a
        // visible marker — never disappear silently.
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Equation(Equation::new(""))],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("[unhwp:equation-unsupported]"),
            "Empty equation should render a visible placeholder, got: {}",
            result
        );
    }

    #[test]
    fn test_cell_with_link() {
        use crate::model::InlineContent;

        // Cell with hyperlink should render as markdown link
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Link {
                    text: "홈페이지".to_string(),
                    url: "https://example.com".to_string(),
                }],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("[홈페이지](https://example.com)"),
            "Link in cell should render as markdown link, got: {}",
            result
        );
    }

    #[test]
    fn test_image_alt_and_link_targets_stay_inside_their_syntax_in_a_cell() {
        use crate::model::{ImageRef, InlineContent};

        // A multi-line description would end the paragraph inside `![...]`; a `|` in a
        // target would end the table cell; an unbalanced `)` would end a bare destination.
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![
                    InlineContent::Image(ImageRef {
                        alt_text: Some("첫 줄\n\n둘째 [줄]".to_string()),
                        ..ImageRef::new("a|b.png")
                    }),
                    InlineContent::Link {
                        text: "메모".to_string(),
                        url: "notes).txt".to_string(),
                    },
                ],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };
        let result = MarkdownRenderer::new(RenderOptions::default()).render_cell_content(&cell);
        assert!(
            result.contains(r"![첫 줄 둘째 \[줄\]](assets/a\|b.png)"),
            "image: {result:?}"
        );
        assert!(result.contains("[메모](<notes).txt>)"), "link: {result:?}");
    }

    #[test]
    fn test_link_destination_with_a_space_is_angle_wrapped() {
        use crate::model::InlineContent;

        // A bare `(dest with space)` is not valid CommonMark syntax at all --
        // pulldown-cmark never produces a Link event for it, so a consumer sees the
        // brackets as literal text instead of a link.
        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Link {
                    text: "문서".to_string(),
                    url: "my folder/file.hwp".to_string(),
                }],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("[문서](<my folder/file.hwp>)"),
            "destination not angle-wrapped: {result:?}"
        );
    }

    #[test]
    fn test_link_destination_with_angle_brackets_is_backslash_escaped() {
        use crate::model::InlineContent;

        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Link {
                    text: "문서".to_string(),
                    url: "a<b>c d".to_string(),
                }],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render_cell_content(&cell);

        assert!(
            result.contains("[문서](<a\\<b\\>c d>)"),
            "angle brackets not backslash-escaped: {result:?}"
        );
    }

    /// A `]` in the link text ends the link early unless it is escaped, and an unescaped `|`
    /// in a cell ends the cell — both whatever `escape_special_chars` says.
    #[test]
    fn test_link_text_with_brackets_and_pipes_stays_inside_the_link_in_a_cell() {
        use crate::model::InlineContent;

        let cell = TableCell {
            content: vec![Paragraph {
                style: Default::default(),
                content: vec![InlineContent::Link {
                    text: "참고 [3] | 부록".to_string(),
                    url: "https://example.com".to_string(),
                }],
            }],
            rowspan: 1,
            colspan: 1,
            ..Default::default()
        };
        for escape_special_chars in [true, false] {
            let options = RenderOptions {
                escape_special_chars,
                ..RenderOptions::default()
            };
            let result = MarkdownRenderer::new(options).render_cell_content(&cell);
            assert!(
                result.contains(r"[참고 \[3\] \| 부록](https://example.com)"),
                "escape_special_chars={escape_special_chars}: {result:?}"
            );
        }
    }

    #[test]
    fn test_empty_paragraph_included_when_option_set() {
        // When include_empty_paragraphs is true, empty paragraphs should render
        let mut doc = Document::new();
        let mut section = Section::new(0);
        section.push_paragraph(Paragraph::text("첫 단락"));
        section.push_paragraph(Paragraph::new()); // empty
        section.push_paragraph(Paragraph::text("셋째 단락"));
        doc.sections.push(section);

        let opts = RenderOptions {
            include_empty_paragraphs: true,
            ..Default::default()
        };
        let renderer = MarkdownRenderer::new(opts);
        let result = renderer.render(&doc).unwrap();

        // Should contain both paragraphs (empty paragraph renders as blank line)
        assert!(result.contains("첫 단락"));
        assert!(result.contains("셋째 단락"));
    }

    #[test]
    fn test_empty_paragraph_filtered_by_default() {
        // Default: empty paragraphs are filtered out
        let mut doc = Document::new();
        let mut section = Section::new(0);
        section.push_paragraph(Paragraph::text("유일한 단락"));
        section.push_paragraph(Paragraph::new()); // empty — should be filtered
        doc.sections.push(section);

        let renderer = MarkdownRenderer::new(RenderOptions::default());
        let result = renderer.render(&doc).unwrap();

        assert!(result.contains("유일한 단락"));
        // Result should not have excessive blank lines from empty paragraph
        let trimmed = result.trim();
        assert!(
            !trimmed.ends_with("\n\n\n"),
            "Empty paragraph should not create extra blank lines"
        );
    }
}
