//! Rendering options for Markdown output.

use super::heading_analyzer::HeadingConfig;
use crate::cleanup::CleanupOptions;
use std::collections::HashMap;
use std::path::PathBuf;

/// Options for Markdown rendering.
#[derive(Debug, Clone)]
pub struct RenderOptions {
    /// Directory to save extracted images.
    /// If None, images are embedded as base64 data URIs.
    pub image_dir: Option<PathBuf>,

    /// Prefix for image paths in Markdown.
    /// Default: "assets/"
    pub image_path_prefix: String,

    /// How to handle tables with merged cells.
    pub table_fallback: TableFallback,

    /// Maximum heading level to use (1-6).
    /// Headings beyond this level will use this level, whether the heading analyzer
    /// ([`heading_config`](Self::heading_config)) or the document's own styles decide them.
    /// Default: 4 (HWP documents often misuse deep heading levels for visual styling)
    pub max_heading_level: u8,

    /// Whether to include metadata as YAML frontmatter.
    pub include_frontmatter: bool,

    /// Whether to preserve line breaks within paragraphs.
    pub preserve_line_breaks: bool,

    /// Whether to include empty paragraphs.
    pub include_empty_paragraphs: bool,

    /// Whether to write each section's page header before it and its page footer after it,
    /// as `> *Header: ...*` and `> *Footer: ...*`. Off by default: they repeat on every page
    /// and are not body text. The model has them either way
    /// ([`Section::header`](crate::model::Section::header)).
    pub include_headers_footers: bool,

    /// Whether to write the comments (memos) people left on the text: a reference where the
    /// comment is and its text after the section, as a footnote's, `Comment by ...: ...`. On
    /// by default; the model has them either way
    /// ([`InlineContent::Comment`](crate::model::InlineContent::Comment)).
    pub include_comments: bool,

    /// Character to use for unordered lists.
    /// Default: '-'
    pub list_marker: char,

    /// Whether to add blank lines between paragraphs.
    pub paragraph_spacing: bool,

    /// Whether to escape special Markdown characters in text.
    pub escape_special_chars: bool,

    /// Cleanup options for purifying output for LLM training.
    /// If None, no cleanup is performed.
    pub cleanup: Option<CleanupOptions>,

    /// Shape-refinement pass ([`unparser_shared::refine::refine`]) applied after cleanup.
    /// Lossless and idempotent — normalizes table shape, ordered-list
    /// numbering, link/image paths, frontmatter, and section anchors without
    /// deleting any visible text. If `None` (the default), no refinement is
    /// performed and output is unchanged from pre-`refine` behavior.
    pub refine: Option<unparser_shared::refine::RefineOptions>,

    /// Heading analysis configuration.
    /// When set, enables sophisticated heading detection with sequence analysis.
    /// If None, uses legacy inline heading detection.
    pub heading_config: Option<HeadingConfig>,

    /// Style for section boundary markers in Markdown output.
    pub section_markers: SectionMarkerStyle,

    /// Maps binary resource IDs (e.g. `"image5"`) to filenames with extensions
    /// (e.g. `"image5.bmp"`). Populated by the streaming path from the document
    /// manifest at `DocumentStart` time so `render_section_standalone` can emit
    /// correct image paths. Not a user-facing configuration option.
    pub image_id_map: HashMap<String, String>,
}

impl Default for RenderOptions {
    fn default() -> Self {
        Self {
            image_dir: None,
            image_path_prefix: "assets/".to_string(),
            table_fallback: TableFallback::default(),
            max_heading_level: 4,
            include_frontmatter: false,
            preserve_line_breaks: true,
            include_empty_paragraphs: false,
            include_headers_footers: false,
            include_comments: true,
            list_marker: '-',
            paragraph_spacing: true,
            escape_special_chars: true,
            cleanup: None,
            refine: None,
            // Enable statistical heading analysis by default (font-size based)
            heading_config: Some(super::heading_analyzer::HeadingConfig::default()),
            section_markers: SectionMarkerStyle::None,
            image_id_map: HashMap::new(),
        }
    }
}

impl RenderOptions {
    /// Creates new options with default settings.
    pub fn new() -> Self {
        Self::default()
    }

    /// Sets the image output directory.
    pub fn with_image_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.image_dir = Some(dir.into());
        self
    }

    /// Sets the image path prefix for Markdown output.
    pub fn with_image_prefix(mut self, prefix: impl Into<String>) -> Self {
        self.image_path_prefix = prefix.into();
        self
    }

    /// Sets the table fallback mode.
    pub fn with_table_fallback(mut self, fallback: TableFallback) -> Self {
        self.table_fallback = fallback;
        self
    }

    /// Enables YAML frontmatter output.
    pub fn with_frontmatter(mut self) -> Self {
        self.include_frontmatter = true;
        self
    }

    /// Sets whether page headers and footers are written.
    pub fn with_include_headers_footers(mut self, include: bool) -> Self {
        self.include_headers_footers = include;
        self
    }

    /// Sets whether the comments (memos) on the text are written.
    pub fn with_include_comments(mut self, include: bool) -> Self {
        self.include_comments = include;
        self
    }

    /// Disables paragraph spacing.
    pub fn without_paragraph_spacing(mut self) -> Self {
        self.paragraph_spacing = false;
        self
    }

    /// Enables cleanup with default options.
    ///
    /// This applies a 4-stage cleanup pipeline to purify markdown output:
    /// 1. String normalization (Unicode, bullets, control chars)
    /// 2. Line-based cleaning (page numbers, headers, TOC)
    /// 3. Structural filtering (empty tags)
    /// 4. Final normalization (newlines, whitespace)
    pub fn with_cleanup(mut self) -> Self {
        self.cleanup = Some(CleanupOptions::default());
        self
    }

    /// Enables cleanup with custom options.
    pub fn with_cleanup_options(mut self, options: CleanupOptions) -> Self {
        self.cleanup = Some(options);
        self
    }

    /// Enables minimal cleanup (only essential normalization).
    pub fn with_minimal_cleanup(mut self) -> Self {
        self.cleanup = Some(CleanupOptions::minimal());
        self
    }

    /// Enables aggressive cleanup (maximum purification).
    pub fn with_aggressive_cleanup(mut self) -> Self {
        self.cleanup = Some(CleanupOptions::aggressive());
        self
    }

    /// Enables the shape-refinement pass with default options.
    pub fn with_refine(mut self) -> Self {
        self.refine = Some(unparser_shared::refine::RefineOptions::default());
        self
    }

    /// Sets the maximum heading level (1-6).
    /// Headings beyond this level will be capped to this level.
    pub fn with_max_heading_level(mut self, level: u8) -> Self {
        self.max_heading_level = level.clamp(1, 6);
        self
    }

    /// Enables sophisticated heading analysis with default config.
    ///
    /// This activates the two-pass heading analyzer that can:
    /// - Detect and demote consecutive numbered sequences to lists
    /// - Better discriminate between standalone headings and list items
    /// - Support Korean sequence patterns (가나다...)
    pub fn with_heading_analysis(mut self) -> Self {
        self.heading_config = Some(HeadingConfig::default());
        self
    }

    /// Enables sophisticated heading analysis with custom config.
    pub fn with_heading_config(mut self, config: HeadingConfig) -> Self {
        self.heading_config = Some(config);
        self
    }

    /// Sets the section marker style.
    pub fn with_section_markers(mut self, style: SectionMarkerStyle) -> Self {
        self.section_markers = style;
        self
    }
}

/// Style for section boundary markers in Markdown output.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SectionMarkerStyle {
    /// No markers (default).
    #[default]
    None,
    /// HTML comment: `<!-- section N -->` inserted before each section's content.
    Comment,
}

/// What becomes of a table with merged cells, which a Markdown table cannot express.
///
/// A table without merged cells is a Markdown table in either mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TableFallback {
    /// A Markdown table: a merged cell's text sits in its first cell and the cells it
    /// spans are left empty (the default).
    #[default]
    Markdown,
    /// An HTML table that keeps `rowspan` and `colspan`.
    Html,
    /// A Markdown table in which a merged cell's text is written into every cell it spans,
    /// so each row reads on its own: a row below a vertical merge still names the group it
    /// belongs to. For text that is split into rows or chunks before it is read, such as
    /// search indexes and retrieval for language models.
    Repeat,
}
