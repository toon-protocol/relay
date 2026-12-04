//! The tree and blob pages (#285): a page layout the browser fills.
//!
//! The relay never fetches a git object (ADR 0001). A page carries the
//! resolved commit and, for each object the repo's events name, the ordered
//! candidate URLs the visitor's browser tries; `ui-nip34-web` fetches,
//! verifies and renders. The layout is JSON in a `data-` attribute, so the
//! page carries no inline script.
//!
//! A page of a git tag also carries where that tag's release is, or that it
//! has none (#386), and which commit was released when the tag has moved
//! since. The relay cannot know whether the objects are still on Blossom, so
//! the browser shows the release only when it could not get one.

use std::collections::BTreeMap;

use axum::extract::{Path, RawQuery, State};
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::Response;
use nostr::event::{Event, Kind};
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::nips::nip19::FromBech32;
use serde_json::json;

use relay_ui::Assets;
use relay_ui::reading::{d_tag, first_tag_values, newest};

use crate::markup::{Tab, ref_menu, repo_header};
use crate::release::{self, Release};
use crate::repo::RepoAddress;
use crate::{
    ANNOUNCEMENT, HIGHLIGHT_SCRIPT, PREFIX, Pages, SCRIPT, STATE, UNAVAILABLE, authorized_authors,
    escape, head_branch, honoured_state, html_with, names, not_found, percent_encode, refs,
    repo_name, repo_path, repo_preview,
};

/// What a git page may load: its own origin, its own WebAssembly, and `https`
/// anywhere to fetch objects from. `connect-src` replaces `default-src` for
/// `fetch`, so it names `'self'` again: the loader fetches the module from the
/// relay, which may be plain `http`. Images come from `https` anywhere (a
/// README's badges) or a `blob:` URL over a repo image's verified bytes
/// (ADR 0009). Still no inline script.
pub const CONTENT_SECURITY_POLICY_VALUE: &str = "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:; img-src 'self' https: blob:";

/// The operator's default places for objects (`TOON_UI_ARWEAVE_GATEWAYS`,
/// `TOON_UI_BLOB_SERVERS`), tried after those the repo's events name, and
/// the host visitors' clients reach this relay at (`TOON_UI_RELAY_URL`),
/// the relay hint in a `nostr://` clone URL.
#[derive(Clone, Debug, Default)]
pub struct Defaults {
    pub arweave_gateways: Vec<String>,
    pub blob_servers: Vec<String>,
    pub relay_host: Option<String>,
}

/// Which page: a directory listing, a file, a commit log or one commit.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum PageKind {
    Tree,
    Blob,
    Commits,
    Commit,
}

impl PageKind {
    fn name(self) -> &'static str {
        match self {
            Self::Tree => "tree",
            Self::Blob => "blob",
            Self::Commits => "commits",
            Self::Commit => "commit",
        }
    }
}

/// An `https` URL a browser may fetch: no whitespace or control characters,
/// and something after the scheme.
fn https_url(url: &str) -> Option<&str> {
    let rest = url.strip_prefix("https://")?;
    (!rest.is_empty()
        && !rest.starts_with('/')
        && !url.chars().any(|c| c.is_whitespace() || c.is_control()))
    .then_some(url)
}

/// `base` and `leaf` joined by exactly one slash.
fn join(base: &str, leaf: &str) -> String {
    format!("{}/{leaf}", base.trim_end_matches('/'))
}

fn is_object_id(text: &str) -> bool {
    text.len() == 40 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// An Arweave transaction id: base64url characters.
fn is_transaction_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

fn is_blob_id(text: &str) -> bool {
    text.len() == 64 && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

/// The ordered candidate URLs for each object the repo's events name. A pure
/// function.
///
/// Per object, in order:
/// 1. the 30618's `["blossom", <sha1>, <blob id>]` tag, against the
///    announcement's `blossoms` servers;
/// 2. the same blob against the operator's Blossom servers;
/// 3. its `["arweave", <sha1>, <txId>, <gateway>…]` tag, against the
///    gateways that tag names;
/// 4. the same Arweave transaction against the operator's gateways.
///
/// Blossom comes first and Arweave is the durable fallback, because a Blossom
/// blob expires (`docs/nips/nip-34-blossom.md`, "Coexistence with Arweave
/// tags").
///
/// Only `https` URLs are listed, and each once.
pub(crate) fn candidates(
    announcement: &Event,
    state: &Event,
    defaults: &Defaults,
) -> BTreeMap<String, Vec<String>> {
    #[derive(Default)]
    struct Held<'a> {
        arweave: Option<(&'a str, Vec<&'a str>)>,
        blossom: Option<&'a str>,
    }
    let mut held: BTreeMap<&str, Held<'_>> = BTreeMap::new();
    for tag in state.tags.iter().map(|tag| tag.as_slice()) {
        match tag {
            [name, object, tx, gateways @ ..]
                if name == "arweave" && is_object_id(object) && is_transaction_id(tx) =>
            {
                held.entry(object)
                    .or_default()
                    .arweave
                    .get_or_insert((tx, gateways.iter().filter_map(|g| https_url(g)).collect()));
            }
            [name, object, blob, ..]
                if name == "blossom" && is_object_id(object) && is_blob_id(blob) =>
            {
                held.entry(object).or_default().blossom.get_or_insert(blob);
            }
            _ => {}
        }
    }
    let servers: Vec<&str> = first_tag_values(announcement, "blossoms")
        .iter()
        .filter_map(|server| https_url(server))
        .collect();
    let operator_gateways = defaults
        .arweave_gateways
        .iter()
        .filter_map(|g| https_url(g));
    let operator_servers = defaults.blob_servers.iter().filter_map(|s| https_url(s));
    let operator_gateways: Vec<&str> = operator_gateways.collect();
    let operator_servers: Vec<&str> = operator_servers.collect();

    let mut out = BTreeMap::new();
    for (object, held) in held {
        let mut urls: Vec<String> = Vec::new();
        let mut add = |url: String| {
            if !urls.contains(&url) {
                urls.push(url);
            }
        };
        if let Some(blob) = held.blossom {
            servers.iter().for_each(|server| add(join(server, blob)));
            operator_servers
                .iter()
                .for_each(|server| add(join(server, blob)));
        }
        if let Some((tx, gateways)) = &held.arweave {
            gateways.iter().for_each(|gateway| add(join(gateway, tx)));
            operator_gateways
                .iter()
                .for_each(|gateway| add(join(gateway, tx)));
        }
        out.insert(object.to_owned(), urls);
    }
    out
}

/// A ref, its commit and the path below it, from the segments after
/// `/tree/` or `/blob/`. Ref names hold slashes, so the longest name the
/// state holds wins; a 40-hex commit id is a ref too, but a ref of that name
/// takes precedence. A pure function.
pub(crate) fn resolve<'a>(
    state: &Event,
    segments: &'a [String],
) -> Option<(String, String, &'a [String])> {
    let held = refs(state);
    let commit_of = |name: &str| {
        ["refs/heads/", "refs/tags/"].iter().find_map(|prefix| {
            let wanted = format!("{prefix}{name}");
            held.iter()
                .find(|(ref_name, commit)| *ref_name == wanted && is_object_id(commit))
                .map(|(_, commit)| (*commit).to_owned())
        })
    };
    (1..=segments.len()).rev().find_map(|count| {
        let name = segments[..count].join("/");
        let commit = commit_of(&name).or_else(|| {
            (count == 1 && is_object_id(&name.to_ascii_lowercase()))
                .then(|| name.to_ascii_lowercase())
        })?;
        Some((name, commit, &segments[count..]))
    })
}

/// The git tags a page shows: each one's name and the commit it points at
/// now, through the tag's peeled `^{}` entry when the state has one. A page
/// reached by a tag's name shows that tag; a branch of the same name wins,
/// as it does in [`resolve`]. A page reached by a commit id (every commit
/// page is) shows each tag that points at that commit, by name. A branch's
/// page shows none. A pure function.
pub(crate) fn tags_shown<'a>(
    state: &'a Event,
    ref_name: &str,
    commit: &str,
) -> Vec<(&'a str, &'a str)> {
    let held = refs(state);
    if held
        .iter()
        .any(|(name, _)| name.strip_prefix("refs/heads/") == Some(ref_name))
    {
        return Vec::new();
    }
    let peeled = |tag: &str| {
        let wanted = format!("refs/tags/{tag}^{{}}");
        state.tags.iter().find_map(|entry| match entry.as_slice() {
            [name, id, ..] if *name == wanted => Some(id.as_str()),
            [marker, name, id, ..] if marker == "r" && *name == wanted => Some(id.as_str()),
            _ => None,
        })
    };
    let tags = || {
        held.iter().filter_map(|(name, id)| {
            let name = name.strip_prefix("refs/tags/")?;
            Some((name, peeled(name).unwrap_or(id)))
        })
    };
    if let Some(tag) = tags().find(|(name, _)| *name == ref_name) {
        return vec![tag];
    }
    if ref_name != commit {
        return Vec::new();
    }
    let mut shown: Vec<(&str, &str)> = tags().filter(|(_, at)| *at == commit).collect();
    shown.sort_unstable();
    shown
}

/// The git tag a page shows and where its release is.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct ShownTag {
    name: String,
    /// The release's place on the Releases tab; `None` when the tag has no
    /// release.
    release: Option<String>,
    /// The commit the release is a copy of, when that is not the commit the
    /// tag points at now: the tag moved after it was released.
    released_commit: Option<String>,
}

impl ShownTag {
    /// Of the `tags` a page shows (name and commit), the one with the newest
    /// release (`releases` is newest first), else the first; `None` when the
    /// page shows no tag. A release is its tag's when its `version` is the
    /// tag's name (`docs/nips/nip-releases.md`), and it is a copy of what the
    /// page shows only when its `commit` is also the tag's: a tag released
    /// where it still points is preferred, and one that has moved since is
    /// named with the commit that was released. A pure function.
    fn among(tags: &[(&str, &str)], releases: &[Release], base: &str) -> Option<Self> {
        let of = |release: &Release| {
            tags.iter()
                .find(|(name, _)| *name == release.version())
                .map(|(_, at)| release.commit() == Some(*at))
        };
        let released = releases
            .iter()
            .find(|release| of(release) == Some(true))
            .or_else(|| releases.iter().find(|release| of(release).is_some()));
        match released {
            Some(release) => Some(Self {
                name: release.version().to_owned(),
                release: Some(release.path(base)),
                released_commit: release
                    .commit()
                    .filter(|_| of(release) == Some(false))
                    .map(str::to_owned),
            }),
            None => tags.first().map(|(name, _)| Self {
                name: (*name).to_owned(),
                release: None,
                released_commit: None,
            }),
        }
    }
}

pub(crate) async fn tree(
    State(pages): State<Pages>,
    Path((owner, d, rest)): Path<(String, String, String)>,
) -> Response {
    page(pages, PageKind::Tree, &owner, &d, &rest, 0).await
}

pub(crate) async fn blob(
    State(pages): State<Pages>,
    Path((owner, d, rest)): Path<(String, String, String)>,
) -> Response {
    page(pages, PageKind::Blob, &owner, &d, &rest, 0).await
}

/// The commit log of the default branch.
pub(crate) async fn commits_default(
    State(pages): State<Pages>,
    Path((owner, d)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    page(
        pages,
        PageKind::Commits,
        &owner,
        &d,
        "",
        page_number(query.as_deref()),
    )
    .await
}

/// The commit log from a ref (or a commit id).
pub(crate) async fn commits(
    State(pages): State<Pages>,
    Path((owner, d, rest)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    page(
        pages,
        PageKind::Commits,
        &owner,
        &d,
        &rest,
        page_number(query.as_deref()),
    )
    .await
}

pub(crate) async fn commit(
    State(pages): State<Pages>,
    Path((owner, d, id)): Path<(String, String, String)>,
) -> Response {
    page(pages, PageKind::Commit, &owner, &d, &id, 0).await
}

/// `?page=N`, counting from 0; anything unreadable is the first page, and a
/// page past a thousand is no page anyone walks to.
fn page_number(query: Option<&str>) -> usize {
    query
        .into_iter()
        .flat_map(|query| query.split('&'))
        .find_map(|pair| pair.strip_prefix("page="))
        .and_then(|page| page.parse::<usize>().ok())
        .map_or(0, |page| page.min(1000))
}

/// The branch the state's `HEAD` names, as the segments of its ref name.
fn default_segments(state: &Event) -> Vec<String> {
    head_branch(state)
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect()
}

fn link(href: &str, text: &str) -> String {
    format!("<a href=\"{}\">{}</a>", escape(href), escape(text))
}

async fn page(
    pages: Pages,
    kind: PageKind,
    owner: &str,
    d: &str,
    rest: &str,
    page_no: usize,
) -> Response {
    let Pages {
        store,
        assets,
        defaults,
        apps,
        ..
    } = pages;
    let Ok(owner) = PublicKey::from_bech32(owner) else {
        return not_found(&apps);
    };
    let announcements = relay_ui::stored!(
        store
            .query(
                Filter::new()
                    .kind(Kind::from(ANNOUNCEMENT))
                    .author(owner)
                    .identifier(d.to_owned()),
            )
            .await
    );
    let Some(announcement) = newest(
        announcements
            .iter()
            .filter(|event| event.pubkey == owner && d_tag(event) == d),
    ) else {
        return not_found(&apps);
    };
    let states = relay_ui::stored!(
        store
            .query(
                Filter::new()
                    .kind(Kind::from(STATE))
                    .authors(authorized_authors(announcement))
                    .identifier(d.to_owned()),
            )
            .await
    );
    let Some(state) = honoured_state(announcement, &states) else {
        return not_found(&apps);
    };
    let segments: Vec<String> = rest
        .split('/')
        .filter(|segment| !segment.is_empty())
        .map(str::to_owned)
        .collect();
    let default;
    let (ref_name, commit, path): (String, String, &[String]) = if kind == PageKind::Commit {
        // `/commit/<sha>` names its commit; no ref is involved.
        let id = rest.to_ascii_lowercase();
        if !is_object_id(&id) {
            return not_found(&apps);
        }
        (id.clone(), id, &[])
    } else {
        if kind == PageKind::Commits && segments.is_empty() {
            default = default_segments(state);
            let Some(found) = resolve(state, &default) else {
                return not_found(&apps);
            };
            found
        } else {
            let Some(found) = resolve(state, &segments) else {
                return not_found(&apps);
            };
            found
        }
    };
    // A blob page with no file is not a page.
    if kind == PageKind::Blob && path.is_empty() {
        return not_found(&apps);
    }

    let base = repo_path(&owner, d);
    // Only a tag's page asks for the releases.
    let tags = tags_shown(state, &ref_name, &commit);
    let releases = match RepoAddress::new(owner, d) {
        Some(address) if !tags.is_empty() => {
            relay_ui::stored!(release::of_repo(&store, &address).await)
        }
        _ => Vec::new(),
    };
    let tag = ShownTag::among(&tags, &releases, &base);
    let names = relay_ui::stored!(names(&store, &crate::lineage::named_keys(announcement)).await);
    let tab = match kind {
        PageKind::Tree | PageKind::Blob => Tab::Code,
        PageKind::Commits | PageKind::Commit => Tab::Commits,
    };
    let mut body = repo_header(&apps, &owner, d, announcement, &names, tab);
    match kind {
        PageKind::Tree | PageKind::Blob => {
            body.push_str("<div class=\"toolbar\"><div class=\"breadcrumb\">");
            body.push_str(&ref_menu(&base, "tree", &ref_name, state));
            body.push_str(&breadcrumb(&base, &ref_name, path, repo_name(announcement)));
            body.push_str("</div></div>");
        }
        PageKind::Commits => {
            body.push_str("<div class=\"toolbar\">");
            body.push_str(&ref_menu(&base, "commits", &ref_name, state));
            body.push_str("</div>");
        }
        PageKind::Commit => {}
    }
    body.push_str(&mount(
        assets.as_ref(),
        kind,
        &base,
        &ref_name,
        &commit,
        path,
        page_no,
        &candidates(announcement, state, &defaults),
        tag.as_ref(),
    ));
    let title = match kind {
        PageKind::Commit => format!("{} · commit {}", repo_name(announcement), &commit[..7]),
        PageKind::Commits => format!("Commits · {}", repo_name(announcement)),
        PageKind::Tree | PageKind::Blob if path.is_empty() => repo_name(announcement).to_owned(),
        PageKind::Tree | PageKind::Blob => {
            format!("{} · {}", path.join("/"), repo_name(announcement))
        }
    };
    let encoded = |rest: &str| {
        rest.split('/')
            .map(percent_encode)
            .collect::<Vec<_>>()
            .join("/")
    };
    let (shared_as, at) = match kind {
        PageKind::Commit => (
            Some(format!("Commit {}", &commit[..7])),
            format!("{base}/commit/{commit}"),
        ),
        PageKind::Commits => (
            Some("Commits".to_owned()),
            if segments.is_empty() {
                format!("{base}/commits")
            } else {
                format!("{base}/commits/{}", encoded(rest))
            },
        ),
        PageKind::Tree => (
            (!path.is_empty()).then(|| path.join("/")),
            format!("{base}/tree/{}", encoded(rest)),
        ),
        PageKind::Blob => (
            Some(path.join("/")),
            format!("{base}/blob/{}", encoded(rest)),
        ),
    };
    let preview = repo_preview(
        &apps,
        defaults.relay_host.clone(),
        announcement,
        &names,
        shared_as.as_deref(),
        at,
    );
    let mut response = html_with(&apps, StatusCode::OK, &title, &body, &preview);
    response.headers_mut().insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY_VALUE),
    );
    response
}

/// `name / dir / file`, every part but a file linking to its listing.
fn breadcrumb(base: &str, ref_name: &str, path: &[String], repo: &str) -> String {
    let location = |count: usize| {
        let mut href = format!(
            "{base}/tree/{}",
            ref_name
                .split('/')
                .map(percent_encode)
                .collect::<Vec<_>>()
                .join("/")
        );
        for segment in &path[..count] {
            href.push('/');
            href.push_str(&percent_encode(segment));
        }
        href
    };
    let mut out = if path.is_empty() {
        format!("<span class=\"here\">{}</span>", escape(repo))
    } else {
        link(&location(0), repo)
    };
    for (index, segment) in path.iter().enumerate() {
        out.push_str("<span class=\"sep\">/</span>");
        if index + 1 == path.len() {
            out.push_str(&format!("<span class=\"here\">{}</span>", escape(segment)));
        } else {
            out.push_str(&link(&location(index + 1), segment));
        }
    }
    out
}

/// The element the browser half fills, with the layout it reads, and the
/// modules that fill it; or, with no built assets, a box saying git browsing
/// is unavailable.
#[allow(clippy::too_many_arguments)]
pub(crate) fn mount(
    assets: Option<&Assets>,
    kind: PageKind,
    base: &str,
    ref_name: &str,
    commit: &str,
    path: &[String],
    page_no: usize,
    objects: &BTreeMap<String, Vec<String>>,
    tag: Option<&ShownTag>,
) -> String {
    let Some(script) = assets.and_then(|assets| assets.url(PREFIX, SCRIPT)) else {
        return format!("<div class=\"box\"><div class=\"empty\">{UNAVAILABLE}</div></div>");
    };
    let mut layout = json!({
        "kind": kind.name(),
        "base": base,
        "ref": ref_name,
        "commit": commit,
        "path": path,
        "page": page_no,
        "objects": objects,
    });
    if let Some(tag) = tag {
        layout["tag"] = json!({ "name": tag.name, "release": tag.release });
        if let Some(commit) = &tag.released_commit {
            layout["tag"]["released_commit"] = json!(commit);
        }
    }
    let mut out = format!(
        "<div id=\"git\" data-git=\"{}\"><div class=\"box\"><div class=\"empty\">Loading&hellip;</div></div></div>\
         <noscript><p class=\"muted\">This page needs JavaScript to fetch the repository's files.</p></noscript>\
         <script type=\"module\" src=\"{}\"></script>",
        escape(&layout.to_string()),
        escape(&script)
    );
    // The highlighter is its own module and only a file page loads it: a tree
    // page never names it. Without it (or if it fails to load) the file shows
    // as plain text.
    if kind == PageKind::Blob
        && let Some(highlight) = assets.and_then(|assets| assets.url(PREFIX, HIGHLIGHT_SCRIPT))
    {
        out.push_str(&format!(
            "<script type=\"module\" src=\"{}\"></script>",
            escape(&highlight)
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use nostr::key::Keys;

    use super::*;

    const A: &str = "aaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaaa";
    const B: &str = "bbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbbb";
    const BLOB: &str = "cccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccccc";

    fn sign(kind: u16, tags: &[&[&str]]) -> Event {
        let tags: Vec<Tag> = tags
            .iter()
            .map(|parts| Tag::parse(parts.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>()))
            .collect::<Result<_, _>>()
            .unwrap();
        EventBuilder::new(Kind::from(kind), "")
            .tags(tags)
            .finalize(&Keys::generate())
            .unwrap()
    }

    #[test]
    fn candidates_run_from_the_events_to_the_operators_defaults() {
        let announcement = sign(
            ANNOUNCEMENT,
            &[
                &["d", "r"],
                &["blossoms", "https://blossom.test/", "http://insecure.test"],
            ],
        );
        let state = sign(
            STATE,
            &[
                &["d", "r"],
                &["arweave", A, "tx1", "https://own-gateway.test", "ftp://x"],
                &["blossom", A, BLOB],
                &["arweave", B, "tx2"],
                &["arweave", "short", "tx3"],
            ],
        );
        let defaults = Defaults {
            arweave_gateways: vec![
                "https://arweave.test".into(),
                "https://own-gateway.test".into(),
                "http://insecure.test".into(),
            ],
            blob_servers: vec!["https://default-blossom.test".into()],
            relay_host: None,
        };
        let found = candidates(&announcement, &state, &defaults);
        assert_eq!(
            found[A],
            [
                format!("https://blossom.test/{BLOB}"),
                format!("https://default-blossom.test/{BLOB}"),
                "https://own-gateway.test/tx1".to_owned(),
                "https://arweave.test/tx1".to_owned(),
            ]
        );
        assert_eq!(
            found[B],
            ["https://arweave.test/tx2", "https://own-gateway.test/tx2"]
        );
        assert_eq!(found.len(), 2, "a malformed tag names no object");
    }

    #[test]
    fn the_page_number_is_forgiving_and_bounded() {
        assert_eq!(page_number(None), 0);
        assert_eq!(page_number(Some("page=3")), 3);
        assert_eq!(page_number(Some("x=1&page=2")), 2);
        assert_eq!(page_number(Some("page=-1")), 0);
        assert_eq!(page_number(Some("page=99999999999999999999")), 0);
        assert_eq!(page_number(Some("page=5000")), 1000);
    }

    #[test]
    fn a_ref_may_hold_slashes_and_a_commit_id_is_a_ref() {
        let state = sign(
            STATE,
            &[
                &["d", "r"],
                &["refs/heads/main", A],
                &["refs/heads/feature/x", B],
            ],
        );
        let path = |parts: &[&str]| parts.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        let segments = path(&["feature", "x", "src", "lib.rs"]);
        let (name, commit, rest) = resolve(&state, &segments).unwrap();
        assert_eq!(
            (name.as_str(), commit.as_str(), rest),
            ("feature/x", B, &segments[2..])
        );
        let segments = path(&["main"]);
        assert_eq!(resolve(&state, &segments).unwrap().1, A);
        let segments = path(&[B, "a"]);
        let (name, commit, rest) = resolve(&state, &segments).unwrap();
        assert_eq!((name.as_str(), commit.as_str(), rest.len()), (B, B, 1));
        assert!(resolve(&state, &path(&["nope", "a"])).is_none());
    }

    #[test]
    fn rigs_legacy_ref_tags_are_read_and_the_nip_shape_wins() {
        let state = sign(
            STATE,
            &[
                &["d", "r"],
                &["r", "refs/heads/main", A],
                &["r", "refs/heads/dev", A],
                &["refs/heads/dev", B],
                &["r", "HEAD", "refs/heads/dev"],
                &["refs/tags/v1^{}", A],
            ],
        );
        let path = |parts: &[&str]| parts.iter().map(|p| (*p).to_owned()).collect::<Vec<_>>();
        assert_eq!(resolve(&state, &path(&["main"])).unwrap().1, A);
        assert_eq!(resolve(&state, &path(&["dev"])).unwrap().1, B);
        assert_eq!(default_segments(&state), ["dev"]);
        assert_eq!(
            refs(&state),
            [("refs/heads/dev", B), ("refs/heads/main", A)]
        );
        let bare = sign(STATE, &[&["d", "r"]]);
        assert_eq!(default_segments(&bare), ["main"]);
    }
}
