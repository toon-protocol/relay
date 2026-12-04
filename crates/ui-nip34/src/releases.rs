//! A repository's Releases tab, `/repo/<npub>/<d>/releases` (#385): every
//! release the maintainer made of the repo, newest first.
//!
//! A release is a permanent copy of one tagged version, kept on Arweave
//! (`docs/nips/nip-releases.md`). Which events are the repo's releases and
//! how one is drawn is [`crate::release`]'s; this module is the page around
//! them. The relay never fetches a file (ADR 0001): the page lists where
//! each one is, and the visitor's browser downloads it and checks its
//! SHA-256, which is the one thing the page's policy allows beyond an event
//! page's (ADR 0013).

use axum::extract::{Path, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;

use crate::markup::{Tab, repo_header};
use crate::release::{self, Downloads, Files, releases_path};
use crate::repo::RepoAddress;
use crate::{
    PREFIX, Pages, SCRIPT, escape, html_with, lineage, names, not_found, repo_path, repo_preview,
    resolve_repo,
};

/// What the Releases tab may load once it carries the browser half
/// (ADR 0013): an event page's policy, and connections to `https` anywhere,
/// which is how the browser asks a gateway for a file. It is narrower than a
/// git page's policy: the tab draws no image from anywhere else.
const CONTENT_SECURITY_POLICY_VALUE: &str =
    "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:";

pub(crate) async fn page(
    State(pages): State<Pages>,
    Path((npub, d)): Path<(String, String)>,
) -> Response {
    let Some((owner, announcement)) =
        relay_ui::stored!(resolve_repo(&pages.store, &npub, &d).await)
    else {
        return not_found(&pages.apps);
    };
    let Some(address) = RepoAddress::new(owner, &d) else {
        return not_found(&pages.apps);
    };
    let releases = relay_ui::stored!(release::of_repo(&pages.store, &address).await);
    let names = relay_ui::stored!(names(&pages.store, &lineage::named_keys(&announcement)).await);
    let base = repo_path(&owner, &d);
    let mut body = repo_header(
        &pages.apps,
        &owner,
        &d,
        &announcement,
        &names,
        Tab::Releases,
    );
    if releases.is_empty() {
        body.push_str(
            "<div class=\"box\"><div class=\"empty\"><h2>No releases yet</h2>\
             <p>A release is a permanent copy of one tagged version of this repository, \
             kept on Arweave by its maintainer.</p></div></div>",
        );
    }
    let files = relay_ui::stored!(Files::load(&pages.store, &releases).await);
    // The browser half downloads and checks the files; without it the page
    // still links to them.
    let script = pages
        .assets
        .as_ref()
        .filter(|_| !releases.is_empty())
        .and_then(|assets| assets.url(PREFIX, SCRIPT));
    let downloads = Downloads {
        gateways: &pages.defaults.arweave_gateways,
        checked: script.is_some(),
    };
    for release in &releases {
        body.push_str(&release.render_in_repo(&files, &base, &downloads));
    }
    if !releases.is_empty() {
        body.push_str(release::downloads_note(&downloads));
    }
    let preview = repo_preview(
        &pages.apps,
        pages.defaults.relay_host.clone(),
        &announcement,
        &names,
        Some("Releases"),
        releases_path(&base),
    );
    let Some(script) = script else {
        return html_with(&pages.apps, StatusCode::OK, "Releases", &body, &preview);
    };
    body.push_str(&format!(
        "<script type=\"module\" src=\"{}\"></script>",
        escape(&script)
    ));
    let mut response = html_with(&pages.apps, StatusCode::OK, "Releases", &body, &preview);
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY_VALUE),
    );
    response
}
