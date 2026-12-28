//! What the output of a document leaves out, in the shape every parser of this family reports it.

use serde::{Deserialize, Serialize};

use super::Document;

/// Something the document holds and its output does not.
///
/// Counts in different units do not add up. An empty list means that nothing is known to be missing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[non_exhaustive]
pub struct Omission {
    /// Why it is left out.
    pub reason: OmissionReason,
    /// What `count` counts.
    pub unit: OmissionUnit,
    /// How much of it; never 0.
    pub count: usize,
    /// Whether the document shows it and it could not be read, so that the output is incomplete.
    /// `false` for what is left out on purpose.
    pub lost: bool,
    /// The option that decides whether it is left out, when there is one.
    pub option: Option<String>,
}

/// Why something is left out. Serialized as a stable `snake_case` string; treat a value you do not
/// know as a generic "left out".
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OmissionReason {
    /// The file is damaged there.
    Damaged,
    /// The document is protected: its text is encrypted, and what is read in its place is a notice.
    Protected,
}

/// What an [`Omission`] counts. Serialized as a stable `snake_case` string.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[non_exhaustive]
pub enum OmissionUnit {
    /// Sections of the body.
    Sections,
}

impl Document {
    /// What the output leaves out: see [`Omission`].
    ///
    /// The sections of a document made for distribution
    /// ([`Metadata::is_distribution`](super::Metadata::is_distribution)), and those
    /// [`Document::skipped_sections`] lists.
    pub fn omissions(&self) -> Vec<Omission> {
        let protected = if self.metadata.is_distribution {
            self.sections.len().max(1)
        } else {
            0
        };
        [
            (OmissionReason::Damaged, self.skipped_sections.len()),
            (OmissionReason::Protected, protected),
        ]
        .into_iter()
        .filter(|&(_, count)| count > 0)
        .map(|(reason, count)| Omission {
            reason,
            unit: OmissionUnit::Sections,
            count,
            lost: true,
            option: None,
        })
        .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::super::Section;
    use super::*;

    #[test]
    fn sections_that_were_not_read_have_a_line() {
        let mut doc = Document::new();
        doc.sections = vec![Section::new(0), Section::new(1)];
        assert_eq!(doc.omissions(), []);
        doc.skipped_sections = vec![2];
        doc.metadata.is_distribution = true;
        assert_eq!(
            serde_json::to_value(doc.omissions()).unwrap(),
            serde_json::json!([
                {"reason": "damaged", "unit": "sections", "count": 1, "lost": true, "option": null},
                {"reason": "protected", "unit": "sections", "count": 2, "lost": true, "option": null},
            ])
        );
    }
}
