//! What a git tag's page says when its objects could not be had (#386).
//!
//! A Blossom blob expires, so the objects of an old tag go missing from every
//! place the page lists. The tag's release is the copy that stays: the server
//! puts its place on the Releases tab into the [`Layout`], and this module
//! decides whether the page shows it. The browser only links to the release;
//! it does not download or unpack it.

use crate::history::{Body, Files};
use crate::layout::Layout;
use crate::view::{Content, Document};

/// A link to a tag's release on the Releases tab.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ReleaseLink {
    pub href: String,
    pub text: String,
}

/// The notice on a tag's page whose objects are gone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notice {
    pub message: String,
    /// `None` when the tag has no release.
    pub release: Option<ReleaseLink>,
}

/// Whether anything the page shows could not be had.
fn anything_unheld(content: &Content) -> bool {
    match content {
        Content::Unheld => true,
        Content::Tree(listing) => listing
            .readme
            .as_ref()
            .is_some_and(|readme| readme.body == Document::Unheld),
        Content::Log(log) => log.ended,
        Content::Commit(view) => match &view.files {
            Files::Unheld => true,
            Files::TooMany => false,
            Files::Changed(files) => files.iter().any(|file| file.body == Body::Unheld),
        },
        Content::Text { .. } | Content::Binary(_) | Content::NoSuchPath => false,
    }
}

/// The notice for `content` on the page `layout` describes: on a tag's page
/// with an object that could not be had, that the tag's objects are no longer
/// on Blossom, with the link to its release or that it has none. `None` on a
/// page of no tag, and on one that got every object it shows. A pure
/// function.
pub fn notice(layout: &Layout, content: &Content) -> Option<Notice> {
    let tag = layout.tag.as_ref()?;
    if !anything_unheld(content) {
        return None;
    }
    let gone = format!(
        "The git objects of tag {} are no longer on Blossom",
        tag.name
    );
    Some(match &tag.release {
        Some(href) => Notice {
            message: format!("{gone}. Its release is a permanent copy of this version."),
            release: Some(ReleaseLink {
                href: href.clone(),
                text: format!("Go to release {}", tag.name),
            }),
        },
        None => Notice {
            message: format!("{gone}, and this tag has no release."),
            release: None,
        },
    })
}
