//! Paragraph and text run definitions.

use super::{ParagraphStyle, TextStyle};
use serde::Serialize;

/// A text run with uniform formatting.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct TextRun {
    /// The text content
    pub text: String,
    /// Text style applied to this run
    pub style: TextStyle,
}

impl TextRun {
    /// Creates a new text run with default style.
    pub fn new(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            style: TextStyle::default(),
        }
    }

    /// Creates a new text run with the specified style.
    pub fn with_style(text: impl Into<String>, style: TextStyle) -> Self {
        Self {
            text: text.into(),
            style,
        }
    }

    /// Returns true if this run is empty.
    pub fn is_empty(&self) -> bool {
        self.text.is_empty()
    }
}

/// Content that can appear within a paragraph.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub enum InlineContent {
    /// Plain or formatted text
    Text(TextRun),
    /// Line break within paragraph
    LineBreak,
    /// Inline image reference
    Image(ImageRef),
    /// Inline equation
    Equation(Equation),
    /// Footnote reference
    Footnote(String),
    /// A comment (memo) someone left on the text before it
    Comment(Comment),
    /// Hyperlink
    Link { text: String, url: String },
}

/// A comment (memo) on a document's text: not part of the text it is about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
pub struct Comment {
    /// What it says, on one line
    pub text: String,
    /// Who wrote it, where the document says
    pub author: Option<String>,
}

/// Places a section's memos in its paragraphs.
///
/// A memo is written where the text it is about ends. A reply is a memo of its own on the same
/// text, inside the one it answers, so it ends first; memos that end together are written in the
/// order they begin, the question before its answers.
#[derive(Debug, Default)]
pub(crate) struct MemoOrder {
    /// When each memo placed so far began.
    begun: Vec<usize>,
}

impl MemoOrder {
    pub(crate) fn place(
        &mut self,
        content: &mut Vec<InlineContent>,
        begun: usize,
        comment: Comment,
    ) {
        let together = content
            .iter()
            .rev()
            .take_while(|item| matches!(item, InlineContent::Comment(_)))
            .count()
            .min(self.begun.len());
        let later = self.begun[self.begun.len() - together..]
            .iter()
            .rev()
            .take_while(|&&other| other > begun)
            .count();
        content.insert(content.len() - later, InlineContent::Comment(comment));
        self.begun.insert(self.begun.len() - later, begun);
    }
}

impl InlineContent {
    /// The text of a footnote or comment, which is written apart from the text it is anchored
    /// in; a comment's says that it is one. `None` for anything else.
    pub fn note(&self) -> Option<String> {
        match self {
            InlineContent::Footnote(text) => Some(text.clone()),
            InlineContent::Comment(Comment { text, author }) => Some(match author {
                Some(author) => format!("Comment by {author}: {text}"),
                None => format!("Comment: {text}"),
            }),
            _ => None,
        }
    }
}

/// A paragraph containing inline content.
#[derive(Debug, Clone, Default, Serialize)]
pub struct Paragraph {
    /// Paragraph style
    pub style: ParagraphStyle,
    /// Content elements within this paragraph
    pub content: Vec<InlineContent>,
}

impl Paragraph {
    /// Creates a new empty paragraph.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a paragraph with the specified style.
    pub fn with_style(style: ParagraphStyle) -> Self {
        Self {
            style,
            content: Vec::new(),
        }
    }

    /// Creates a simple paragraph with plain text.
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            style: ParagraphStyle::default(),
            content: vec![InlineContent::Text(TextRun::new(text))],
        }
    }

    /// Adds a text run to this paragraph.
    pub fn push_text(&mut self, run: TextRun) {
        self.content.push(InlineContent::Text(run));
    }

    /// Adds a line break to this paragraph.
    pub fn push_line_break(&mut self) {
        self.content.push(InlineContent::LineBreak);
    }

    /// Returns the plain text content of this paragraph, without its footnotes and comments.
    pub fn plain_text(&self) -> String {
        self.text_with_notes(&mut |_| String::new())
    }

    /// The plain text, with what `reference` gives for each footnote and comment in its place.
    pub(crate) fn text_with_notes(
        &self,
        reference: &mut dyn FnMut(&InlineContent) -> String,
    ) -> String {
        let mut result = String::new();
        for item in &self.content {
            match item {
                InlineContent::Text(run) => result.push_str(&run.text),
                InlineContent::LineBreak => result.push('\n'),
                InlineContent::Link { text, .. } => result.push_str(text),
                // The script is the equation's textual content — dropping it
                // would silently lose data on the plain-text surface.
                InlineContent::Equation(eq) => result.push_str(&eq.script),
                InlineContent::Footnote(_) | InlineContent::Comment(_) => {
                    result.push_str(&reference(item));
                }
                InlineContent::Image(_) => {}
            }
        }
        result
    }

    /// Returns true if this paragraph is empty.
    pub fn is_empty(&self) -> bool {
        self.content.is_empty()
            || self.content.iter().all(|c| match c {
                InlineContent::Text(run) => run.is_empty(),
                _ => false,
            })
    }

    /// Returns true if this paragraph has meaningful text content.
    ///
    /// Returns false if the paragraph is empty or contains only:
    /// - Images
    /// - Line breaks
    /// - Empty text runs
    /// - Equations without text
    ///
    /// This is useful for determining whether heading markers should be applied.
    pub fn has_text_content(&self) -> bool {
        self.content.iter().any(|c| match c {
            InlineContent::Text(run) => !run.text.trim().is_empty(),
            InlineContent::Link { text, .. } => !text.trim().is_empty(),
            InlineContent::Footnote(text) => !text.trim().is_empty(),
            _ => false,
        })
    }

    /// Returns true if this paragraph contains only images (and possibly line breaks).
    ///
    /// This is used to determine if a paragraph should not have heading markers.
    pub fn is_image_only(&self) -> bool {
        if self.content.is_empty() {
            return false;
        }

        let has_images = self
            .content
            .iter()
            .any(|c| matches!(c, InlineContent::Image(_)));
        let has_non_empty_text = self.content.iter().any(|c| match c {
            InlineContent::Text(run) => !run.text.trim().is_empty(),
            InlineContent::Link { text, .. } => !text.trim().is_empty(),
            InlineContent::Footnote(text) => !text.trim().is_empty(),
            InlineContent::Equation(_) | InlineContent::Comment(_) => true,
            _ => false,
        });

        has_images && !has_non_empty_text
    }

    /// Returns the dominant (most common) font size in this paragraph.
    ///
    /// Calculates weighted by text length - longer runs contribute more.
    /// Returns None if no text runs have font size information.
    pub fn dominant_font_size(&self) -> Option<f32> {
        // Sizes in the order they first appear: when two sizes weigh the same, the one the
        // paragraph uses first is its dominant size, whatever the run.
        let mut size_weights: Vec<(u32, usize)> = Vec::new();

        for item in &self.content {
            if let InlineContent::Text(run) = item {
                if let Some(size) = run.style.font_size {
                    // Convert to integer key (tenths of a point for precision)
                    let key = (size * 10.0) as u32;
                    let text_len = run.text.chars().count();
                    match size_weights.iter_mut().find(|(k, _)| *k == key) {
                        Some((_, weight)) => *weight += text_len,
                        None => size_weights.push((key, text_len)),
                    }
                }
            }
        }

        // `max_by_key` keeps the last of equal maxima; the first one is wanted.
        size_weights
            .into_iter()
            .rev()
            .max_by_key(|(_, weight)| *weight)
            .map(|(key, _)| key as f32 / 10.0)
    }

    /// Returns true if all non-empty text runs in this paragraph are bold.
    pub fn is_all_bold(&self) -> bool {
        let text_runs: Vec<_> = self
            .content
            .iter()
            .filter_map(|c| {
                if let InlineContent::Text(run) = c {
                    if !run.text.trim().is_empty() {
                        return Some(run);
                    }
                }
                None
            })
            .collect();

        // Must have at least one text run
        !text_runs.is_empty() && text_runs.iter().all(|r| r.style.bold)
    }
}

/// Reference to an embedded image.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct ImageRef {
    /// Resource identifier (key in Document.resources)
    pub id: String,
    /// Alternative text for accessibility
    pub alt_text: Option<String>,
    /// Width in pixels (optional)
    pub width: Option<u32>,
    /// Height in pixels (optional)
    pub height: Option<u32>,
    /// Whether the image floats over the text (not part of the text flow).
    /// Floating images (e.g. stamps, signatures, watermarks anchored with
    /// `IN_FRONT_OF_TEXT`/`BEHIND_TEXT` wrapping) are rendered as standalone
    /// blocks instead of inline, so they do not glue to adjacent text.
    pub floating: bool,
}

impl ImageRef {
    /// Creates a new inline image reference.
    pub fn new(id: impl Into<String>) -> Self {
        Self {
            id: id.into(),
            alt_text: None,
            width: None,
            height: None,
            floating: false,
        }
    }

    /// Marks this image as floating (rendered as a standalone block).
    pub fn floating(mut self, floating: bool) -> Self {
        self.floating = floating;
        self
    }
}

/// An equation/formula.
#[derive(Debug, Clone, PartialEq, Serialize)]
pub struct Equation {
    /// Original equation script (EQEdit format for HWP)
    pub script: String,
    /// LaTeX representation (if converted)
    pub latex: Option<String>,
}

impl Equation {
    /// Creates a new equation from script.
    pub fn new(script: impl Into<String>) -> Self {
        Self {
            script: script.into(),
            latex: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_plain_text_includes_equation_script() {
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Equation(Equation::new("a DIVIDE b")));
        para.content
            .push(InlineContent::Text(TextRun::new("를 계산하라")));

        assert_eq!(para.plain_text(), "a DIVIDE b를 계산하라");
    }

    #[test]
    fn test_dominant_font_size() {
        let mut para = Paragraph::new();

        // Add runs with different sizes
        para.content.push(InlineContent::Text(TextRun::with_style(
            "Short",
            TextStyle {
                font_size: Some(14.0),
                ..Default::default()
            },
        )));
        para.content.push(InlineContent::Text(TextRun::with_style(
            "This is a much longer text that should dominate",
            TextStyle {
                font_size: Some(12.0),
                ..Default::default()
            },
        )));

        // 12.0 should win because of longer text
        assert_eq!(para.dominant_font_size(), Some(12.0));
    }

    /// Two sizes that weigh the same: the dominant one is the one the paragraph uses first,
    /// on every call — a map handing its entries out in a different order must not decide.
    #[test]
    fn test_dominant_font_size_tie_is_the_first_used() {
        let run = |text: &str, size: f32| {
            InlineContent::Text(TextRun::with_style(
                text,
                TextStyle {
                    font_size: Some(size),
                    ..Default::default()
                },
            ))
        };
        for _ in 0..64 {
            let mut para = Paragraph::new();
            para.content.push(run("aaaaaaaaaa", 12.0));
            para.content.push(run("bbbbbbbbbb", 10.0));
            para.content.push(run("cccccccccc", 14.0));
            assert_eq!(para.dominant_font_size(), Some(12.0));

            let mut reversed = Paragraph::new();
            reversed.content.push(run("cccccccccc", 14.0));
            reversed.content.push(run("bbbbbbbbbb", 10.0));
            reversed.content.push(run("aaaaaaaaaa", 12.0));
            assert_eq!(reversed.dominant_font_size(), Some(14.0));
        }
    }

    #[test]
    fn test_dominant_font_size_empty() {
        let para = Paragraph::new();
        assert_eq!(para.dominant_font_size(), None);
    }

    #[test]
    fn test_dominant_font_size_no_size_info() {
        let mut para = Paragraph::new();
        para.content
            .push(InlineContent::Text(TextRun::new("No size info")));
        assert_eq!(para.dominant_font_size(), None);
    }

    #[test]
    fn test_is_all_bold() {
        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "Bold text",
            TextStyle {
                bold: true,
                ..Default::default()
            },
        )));
        para.content.push(InlineContent::Text(TextRun::with_style(
            "Also bold",
            TextStyle {
                bold: true,
                ..Default::default()
            },
        )));

        assert!(para.is_all_bold());
    }

    #[test]
    fn test_is_all_bold_mixed() {
        let mut para = Paragraph::new();
        para.content.push(InlineContent::Text(TextRun::with_style(
            "Bold text",
            TextStyle {
                bold: true,
                ..Default::default()
            },
        )));
        para.content
            .push(InlineContent::Text(TextRun::new("Not bold")));

        assert!(!para.is_all_bold());
    }

    #[test]
    fn test_is_all_bold_empty() {
        let para = Paragraph::new();
        assert!(!para.is_all_bold());
    }
}
