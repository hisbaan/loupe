//! The guide schema: what the model produces to help a person review a pull
//! request, stored in the cache. Bump [`SCHEMA_VERSION`] on any breaking change;
//! cache keys include it.

use std::collections::{BTreeMap, HashSet};

use serde::{Deserialize, Serialize};

pub const SCHEMA_VERSION: u32 = 3;

/// Deterministic classification from the pre-pass, which collapses some
/// hunks before any guide is written. A guide can fold more ([`Guide::minor`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HunkKind {
    Code,
    ImportOnly,
    Lockfile,
    Generated,
    Vendored,
    Rename,
    WhitespaceOnly,
    Docs,
    Test,
    Config,
}

impl HunkKind {
    /// Kinds that may be collapsed without the model's input. Whether a given
    /// hunk actually is collapsed also depends on the pre-pass's safety checks.
    pub fn collapsible(self) -> bool {
        matches!(
            self,
            Self::ImportOnly | Self::Lockfile | Self::Generated | Self::Vendored | Self::Rename | Self::WhitespaceOnly
        )
    }
}

/// How carefully a section deserves reading.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Attention {
    ReadClosely,
    Read,
    Skim,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Diagram {
    /// Always `"mermaid"`.
    pub kind: String,
    pub source: String,
    pub caption: Option<String>,
}

/// Hunks that belong together by what they do, not by file, with prose that
/// is shown above their code.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub attention: Attention,
    /// Markdown.
    pub overview: String,
    /// In reading order. Every hunk not collapsed by the pre-pass is in exactly
    /// one section, or in [`Guide::minor`].
    pub hunk_ids: Vec<String>,
    pub diagram: Option<Diagram>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    /// Must be fixed before merging: a bug, data loss, a security hole.
    Blocker,
    Major,
    Minor,
    Nit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Bug,
    Security,
    Performance,
    Design,
    /// Doesn't follow the patterns the surrounding code uses.
    Convention,
    Test,
    Question,
    /// The pull request's content seems to be trying to steer the guide.
    Suspicious,
}

/// Which version of the file a line number refers to.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LineSide {
    /// The pull request's head commit (added and context lines).
    New,
    /// The base commit (removed lines).
    Old,
}

/// A specific problem or question, pinned to lines inside one hunk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Finding {
    /// Stable within one guide, e.g. `f3`.
    pub id: String,
    pub hunk_id: String,
    pub path: String,
    pub side: LineSide,
    /// Inclusive, 1-based, within the hunk.
    pub start_line: u32,
    pub end_line: u32,
    pub severity: Severity,
    pub category: Category,
    pub title: String,
    /// Markdown.
    pub body: String,
    pub suggestion: Option<String>,
}

/// A hunk not worth reading closely (an import, a line of wiring), shown
/// folded with the rest of the minor changes instead of in a section.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MinorHunk {
    pub hunk_id: String,
    /// What it does, in a few words.
    pub note: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Guide {
    pub schema_version: u32,
    /// Markdown overview of the whole pull request.
    pub summary: String,
    /// Most important first.
    pub sections: Vec<Section>,
    /// Hunks that need no more than a glance. Never one with a finding.
    #[serde(default)]
    pub minor: Vec<MinorHunk>,
    pub findings: Vec<Finding>,
    /// Short notes on particular hunks, only where they add something.
    pub hunk_notes: BTreeMap<String, String>,
    pub questions: Vec<String>,
}

impl Guide {
    /// Hunk ids from the diff that neither a section nor [`Self::minor`]
    /// places. A guide with missing hunks must be rejected rather than silently
    /// rendered.
    pub fn missing_hunks<'a>(&self, diff_hunk_ids: impl IntoIterator<Item = &'a str>) -> Vec<&'a str> {
        let placed: HashSet<&str> = self
            .sections
            .iter()
            .flat_map(|s| s.hunk_ids.iter().map(String::as_str))
            .chain(self.minor.iter().map(|m| m.hunk_id.as_str()))
            .collect();
        diff_hunk_ids.into_iter().filter(|id| !placed.contains(id)).collect()
    }
}
