//! The browser half of the NIP-34 (git) app UI (#283, #285).
//!
//! A tree or blob page from `ui-nip34` carries a [`Layout`]: the resolved
//! commit and, per object, the candidate URLs to fetch it from. This module
//! fetches each object over `https`, checks its sha1 and renders the tree or
//! file into the page. The relay never fetches an object (ADR 0001); a
//! missing, oversized or mismatched one shows "this object is no longer held"
//! in its place and the rest of the page still renders. On a git tag's page
//! that is also the [`notice`] that the tag's objects are no longer on
//! Blossom, with the link to its release (#386).
//!
//! On the Releases tab (#385) it also downloads a release's file when its
//! button is clicked, checks its sha256 against the one the page carries
//! from the maintainer's signed event, and saves it only if they match
//! ([`download`]).
//!
//! Everything but [`browser`], [`dom`] and [`saving`] is plain Rust over the
//! [`Fetch`] and [`Stream`] traits, so `cargo test` covers it natively.

mod browser;
mod dom;
mod download;
mod history;
mod layout;
mod notice;
mod object;
mod saving;
#[cfg(test)]
mod testing;
mod view;

pub use download::{
    MAX_FILE, MISMATCH, NOT_SERVED, ReleaseFile, Stream, UNREACHABLE, VERIFIED, download,
};
pub use history::{
    Body, CommitLink, CommitView, FileView, Files, HISTORY_ENDS, Log, LogRow, PAGE_SIZE,
};
pub use layout::{Layout, PageKind, Tag};
pub use notice::{Notice, ReleaseLink, notice};
pub use object::{Error, Fetch, MAX_OBJECT, NO_LONGER_HELD, load};
pub use view::{Content, Document, Head, Listing, Markdown, Readme, Row, build};

use wasm_bindgen::prelude::wasm_bindgen;

/// Runs when the module is instantiated: makes the page's release Download
/// buttons work, and renders its `#git` element from its `data-git` layout.
/// It does nothing on a page with neither.
#[wasm_bindgen(start)]
pub fn start() {
    let Some(document) = web_sys::window().and_then(|window| window.document()) else {
        return;
    };
    saving::wire(&document);
    let Some(root) = document.get_element_by_id("git") else {
        return;
    };
    let Some(layout) = root
        .get_attribute("data-git")
        .and_then(|text| serde_json::from_str::<Layout>(&text).ok())
    else {
        root.set_text_content(Some("This page's layout is unreadable."));
        return;
    };
    wasm_bindgen_futures::spawn_local(async move {
        let content = build(&browser::Browser, &layout).await;
        dom::render(
            &document,
            &root,
            &content,
            notice(&layout, &content).as_ref(),
        );
    });
}
