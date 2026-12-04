//! What the server wrote into the page's `data-git` attribute.

use std::collections::BTreeMap;

use serde::Deserialize;

/// Which page: a directory listing, a file, a commit log or one commit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PageKind {
    Tree,
    Blob,
    Commits,
    Commit,
}

/// The git tag a page shows.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Tag {
    pub name: String,
    /// Where the tag's release is on the Releases tab; `None` when it has no
    /// release.
    #[serde(default)]
    pub release: Option<String>,
}

/// The page's layout.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize)]
pub struct Layout {
    pub kind: PageKind,
    /// The repo's path, `/repo/<npub>/<d>`.
    pub base: String,
    /// The ref as the visitor named it.
    #[serde(rename = "ref")]
    pub ref_name: String,
    /// The commit the ref resolved to, 40 hex digits.
    pub commit: String,
    /// The path below the ref, one entry per segment.
    pub path: Vec<String>,
    /// Which page of the commit log, counting from 0.
    #[serde(default)]
    pub page: usize,
    /// The git tag the page shows; `None` on a branch's page and on a commit
    /// no tag points at.
    #[serde(default)]
    pub tag: Option<Tag>,
    /// Object id to its candidate URLs, in the order to try them.
    pub objects: BTreeMap<String, Vec<String>>,
}
