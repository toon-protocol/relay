//! A repo's Releases tab (`/repo/<npub>/<d>/releases`, #385) and the social
//! repo page's "Latest release" card, over events written through
//! `POST /write` and read through the router with no socket. The event
//! formats are `docs/nips/nip-releases.md`.
#![cfg(feature = "ui-repo")]

mod common;

use axum::body::Body;
use axum::http::{Request, StatusCode};
use common::{delivery, running, running_with, write};
use http_body_util::BodyExt;
use nostr::event::{Event, EventBuilder, FinalizeEvent, Kind, Tag};
use nostr::key::Keys;
use nostr::nips::nip19::ToBech32;
use nostr::types::Timestamp;
use tower::ServiceExt;

async fn get(relay: &relay::Relay, path: &str) -> (StatusCode, String) {
    let response = relay
        .read_router()
        .oneshot(Request::get(path).body(Body::empty()).expect("a request"))
        .await
        .expect("infallible");
    let status = response.status();
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    (status, String::from_utf8_lossy(&bytes).into_owned())
}

fn event(keys: &Keys, kind: u16, at: u64, content: &str, tags: &[&[&str]]) -> Event {
    EventBuilder::new(Kind::from(kind), content)
        .tags(
            tags.iter()
                .map(|tag| Tag::parse(tag.iter().copied()).expect("a tag")),
        )
        .custom_created_at(Timestamp::from(at))
        .finalize(keys)
        .expect("signs")
}

async fn store(relay: &relay::Relay, event: &Event) {
    assert_eq!(write(relay, delivery(event)).await.0, 200);
}

fn npub(keys: &Keys) -> String {
    keys.public_key().to_bech32().expect("encodes")
}

/// Announces the repo `d` as `owner` and returns its address.
async fn announce(relay: &relay::Relay, owner: &Keys, d: &str, at: u64) -> String {
    store(
        relay,
        &event(owner, 30_617, at, "", &[&["d", d], &["name", d]]),
    )
    .await;
    format!("30617:{}:{d}", owner.public_key().to_hex())
}

/// A release (kind 30063) of the repo at `address`, signed by `keys`, as the
/// NIP lays it out, with `more` tags after the required ones.
fn release(
    keys: &Keys,
    address: &str,
    tag_name: &str,
    commit: &str,
    at: u64,
    notes: &str,
    more: &[&[&str]],
) -> Event {
    let repo_d = address.rsplit(':').next().expect("an address has a d");
    let d = format!("{repo_d}@{tag_name}");
    let mut tags: Vec<&[&str]> = Vec::new();
    let (d_tag, a_tag, version, commit_tag) = (
        ["d", d.as_str()],
        ["a", address],
        ["version", tag_name],
        ["commit", commit],
    );
    tags.extend([&d_tag[..], &a_tag[..], &version[..], &commit_tag[..]]);
    tags.extend(more);
    event(keys, 30_063, at, notes, &tags)
}

/// Where `needle` starts in `page`, which must hold it.
fn position(page: &str, needle: &str) -> usize {
    page.find(needle)
        .unwrap_or_else(|| panic!("the page lacks {needle}: {page}"))
}

#[tokio::test]
async fn the_releases_tab_lists_the_maintainers_releases_newest_first() {
    let running = running().await;
    let relay = &running.relay;
    let (maintainer, stranger) = (Keys::generate(), Keys::generate());
    let address = announce(relay, &maintainer, "proj", 10).await;
    let other_repo = announce(relay, &maintainer, "other", 11).await;
    let (old, new) = ("1a".repeat(20), "2b".repeat(20));
    store(
        relay,
        &release(&maintainer, &address, "v1.0.0", &old, 100, "First.", &[]),
    )
    .await;
    store(
        relay,
        &release(&maintainer, &address, "v1.1.0", &new, 200, "Second.", &[]),
    )
    .await;
    // Not this repo's, and not the maintainer's: neither is listed.
    store(
        relay,
        &release(&maintainer, &other_repo, "v9.0.0", &old, 300, "Other.", &[]),
    )
    .await;
    store(
        relay,
        &release(&stranger, &address, "v6.6.6", &old, 400, "Forged.", &[]),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    let (status, page) = get(relay, &format!("{base}/releases")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(
        page.contains(&format!("href=\"{base}/releases\" aria-current=\"page\"")),
        "the Releases tab is current: {page}"
    );
    assert!(
        position(&page, "data-release=\"v1.1.0\"") < position(&page, "data-release=\"v1.0.0\""),
        "newest first"
    );
    assert!(!page.contains("v9.0.0"), "{page}");
    assert!(!page.contains("v6.6.6"), "{page}");
    assert!(!page.contains("Forged."), "{page}");

    // Every page of the repo offers the tab.
    let (_, home) = get(relay, &base).await;
    assert!(
        home.contains(&format!("href=\"{base}/releases\"")),
        "{home}"
    );
}

#[tokio::test]
async fn a_release_the_nip_calls_invalid_is_not_listed() {
    let running = running().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let commit = "1a".repeat(20);
    let a = ["a", address.as_str()];
    let commit_tag = ["commit", commit.as_str()];
    let malformed: [(&str, &[&[&str]]); 6] = [
        // No `version`: the tag name is never read out of `d`.
        ("No version.", &[&["d", "proj@v0.1.0"], &a, &commit_tag]),
        ("No version, no at.", &[&["d", "proj"], &a, &commit_tag]),
        (
            "A blank version.",
            &[&["d", "proj@"], &a, &["version", ""], &commit_tag],
        ),
        // No `commit`.
        (
            "No commit.",
            &[&["d", "proj@v0.2.0"], &a, &["version", "v0.2.0"]],
        ),
        // A `d` that is not `<repo d>@<version>`: a second address for a
        // version, or another version's address.
        (
            "Another repo's d.",
            &[
                &["d", "fork@v1.0.0"],
                &a,
                &["version", "v1.0.0"],
                &commit_tag,
            ],
        ),
        (
            "Another version's d.",
            &[
                &["d", "proj@v0.3.0"],
                &a,
                &["version", "v0.4.0"],
                &commit_tag,
            ],
        ),
    ];
    for (at, (notes, tags)) in malformed.iter().enumerate() {
        store(
            relay,
            &event(&maintainer, 30_063, 100 + at as u64, notes, tags),
        )
        .await;
    }
    store(
        relay,
        &release(&maintainer, &address, "v1.0.0", &commit, 50, "Valid.", &[]),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    let (status, page) = get(relay, &format!("{base}/releases")).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("Valid."), "{page}");
    for (notes, _) in malformed {
        assert!(!page.contains(notes), "{notes}: {page}");
    }
    assert_eq!(page.matches("data-release=").count(), 1, "{page}");
    assert_eq!(page.matches("id=\"release-").count(), 1, "{page}");
    assert!(!page.contains("id=\"release-\""), "{page}");
}

/// A file (kind 3063) as the NIP lays it out: on Arweave as `tx`, fetched
/// from `gateways`.
#[allow(clippy::too_many_arguments)]
fn file(
    keys: &Keys,
    at: u64,
    name: &str,
    mime: &str,
    sha256: &str,
    size: &str,
    tx: &str,
    gateways: &[&str],
    tag_name: &str,
) -> Event {
    let mut arweave = vec!["arweave", tx];
    arweave.extend(gateways);
    let urls: Vec<String> = gateways.iter().map(|g| format!("{g}/{tx}")).collect();
    let mut tags: Vec<Vec<&str>> = vec![
        vec!["x", sha256],
        vec!["m", mime],
        vec!["size", size],
        arweave,
    ];
    tags.extend(urls.iter().map(|url| vec!["url", url.as_str()]));
    tags.push(vec!["version", tag_name]);
    tags.push(vec!["name", name]);
    let tags: Vec<&[&str]> = tags.iter().map(Vec::as_slice).collect();
    event(keys, 3_063, at, "", &tags)
}

const BUNDLE_TX: &str = "Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR";
const SUMS_TX: &str = "Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9";
const BUNDLE_SHA: &str = "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9";
const SUMS_SHA: &str = "2cf8d83d9ee29543b34a87727421fdecb7e3f3a183d337639025de576db9ebb4";

#[tokio::test]
async fn a_release_shows_its_tag_commit_date_notes_files_and_clone_command() {
    let running = running().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let commit = "9f3a1c6e0d2b4a7c8e5f1b3d6a9c0e2f4b7d8a1c";
    let bundle = file(
        &maintainer,
        1_790_000_000,
        "proj-v1.2.0.bundle",
        "application/x-git-bundle",
        BUNDLE_SHA,
        "482113",
        BUNDLE_TX,
        &["https://arweave.test"],
        "v1.2.0",
    );
    let sums = file(
        &maintainer,
        1_790_000_001,
        "SHA256SUMS",
        "text/plain",
        SUMS_SHA,
        "212",
        SUMS_TX,
        &["https://arweave.test"],
        "v1.2.0",
    );
    store(relay, &bundle).await;
    store(relay, &sums).await;
    store(
        relay,
        &release(
            &maintainer,
            &address,
            "v1.2.0",
            commit,
            1_790_000_010,
            "## Changes\n\n- Faster clones. <script>x</script>",
            &[&["e", &bundle.id.to_hex()], &["e", &sums.id.to_hex()]],
        ),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    let (_, page) = get(relay, &format!("{base}/releases")).await;
    // The tag, linking to the release's own anchor; the commit; the date.
    assert!(page.contains("id=\"release-v1.2.0\""), "{page}");
    assert!(
        page.contains(&format!(
            "<a href=\"{base}/releases#release-v1.2.0\">v1.2.0</a>"
        )),
        "{page}"
    );
    assert!(
        page.contains(&format!(
            "commit <a class=\"mono\" href=\"{base}/commit/{commit}\" title=\"{commit}\">9f3a1c6</a>"
        )),
        "{page}"
    );
    assert!(page.contains("<time title=\"Sep 21, 2026\">"), "{page}");
    // The notes, as Markdown, with no markup of the writer's own.
    assert!(page.contains("Faster clones."), "{page}");
    assert!(page.contains(">Changes</h2>"), "{page}");
    assert!(!page.contains("<script>x"), "{page}");
    // Each file: its name, size and whole sha256, the bundle first as the
    // release lists them.
    let bundle_row = position(&page, &format!("data-asset=\"{}\"", bundle.id.to_hex()));
    let sums_row = position(&page, &format!("data-asset=\"{}\"", sums.id.to_hex()));
    assert!(bundle_row < sums_row);
    assert!(page.contains("proj-v1.2.0.bundle"), "{page}");
    assert!(page.contains("482.1 kB"), "{page}");
    assert!(page.contains(BUNDLE_SHA), "{page}");
    assert!(page.contains("SHA256SUMS"), "{page}");
    assert!(page.contains("212 B"), "{page}");
    assert!(page.contains(SUMS_SHA), "{page}");
    // A link to the file on its gateway.
    assert!(
        page.contains(&format!("href=\"https://arweave.test/{BUNDLE_TX}\"")),
        "{page}"
    );
    // The command that clones from the bundle.
    assert!(
        page.contains("<code class=\"copy-field\">git clone -b v1.2.0 proj-v1.2.0.bundle</code>"),
        "{page}"
    );
    // Nothing is fetched by the relay, and a page with files may fetch them.
    assert!(page.contains("This relay holds no files and fetches none"));
}

#[tokio::test]
async fn a_release_of_a_tag_released_before_says_which_commit_it_replaced() {
    let running = running().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let (first, moved) = ("4d1c0e7b".repeat(5), "9f3a1c6e".repeat(5));
    store(
        relay,
        &release(&maintainer, &address, "v1.0.0", &first, 100, "", &[]),
    )
    .await;
    let base = format!("/repo/{}/proj", npub(&maintainer));
    let (_, page) = get(relay, &format!("{base}/releases")).await;
    assert!(!page.contains("re-released"), "a first release: {page}");

    // The same git tag, released again after it moved.
    store(
        relay,
        &release(
            &maintainer,
            &address,
            "v1.0.0",
            &moved,
            200,
            "",
            &[&["previous", &first]],
        ),
    )
    .await;
    let (_, page) = get(relay, &format!("{base}/releases")).await;
    assert_eq!(page.matches("data-release=\"v1.0.0\"").count(), 1, "{page}");
    assert!(
        page.contains(&format!(
            "re-released: previously commit <a class=\"mono\" href=\"{base}/commit/{first}\" title=\"{first}\">4d1c0e7</a>"
        )),
        "{page}"
    );
    assert!(page.contains(&format!("{base}/commit/{moved}")), "{page}");
}

/// The value of the first `name="…"` attribute in `html`, unescaped.
fn attribute(html: &str, name: &str) -> String {
    html.split(&format!("{name}=\""))
        .nth(1)
        .and_then(|rest| rest.split('"').next())
        .unwrap_or_else(|| panic!("the page has no {name}: {html}"))
        .replace("&quot;", "\"")
        .replace("&amp;", "&")
}

#[tokio::test]
async fn a_file_is_offered_from_its_own_gateways_then_the_operators() {
    let assets = tempfile::tempdir().expect("a temp dir");
    std::fs::write(
        assets.path().join("manifest.json"),
        r#"{"ui-nip34-web.js":"boot.abc.js"}"#,
    )
    .expect("manifest");
    std::fs::write(assets.path().join("boot.abc.js"), "//").expect("js");
    let assets_dir = assets.path().to_string_lossy().into_owned();
    let running = running_with(|name| match name {
        "TOON_UI_ASSETS_DIR" => Some(assets_dir.clone()),
        "TOON_UI_ARWEAVE_GATEWAYS" => {
            Some("https://operator-gateway.test,https://second.test".to_owned())
        }
        _ => None,
    })
    .await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let bundle = file(
        &maintainer,
        100,
        "proj-v1.bundle",
        "application/x-git-bundle",
        BUNDLE_SHA,
        "482113",
        BUNDLE_TX,
        // The operator's second gateway is also the file's own: once, first.
        // A gateway is an origin: one with a path, a query or a user name
        // is not offered.
        &[
            "https://second.test",
            "https://own-gateway.test/",
            "http://insecure.test",
            "https://arweave.net@evil.test",
            "https://pathy.test/raw",
            "https://query.test?x=1",
        ],
        "v1",
    );
    store(relay, &bundle).await;
    store(
        relay,
        &release(
            &maintainer,
            &address,
            "v1",
            &"a".repeat(40),
            110,
            "",
            &[&["e", &bundle.id.to_hex()]],
        ),
    )
    .await;

    let response = relay
        .read_router()
        .oneshot(
            Request::get(format!("/repo/{}/proj/releases", npub(&maintainer)))
                .body(Body::empty())
                .expect("a request"),
        )
        .await
        .expect("infallible");
    // The browser fetches the files, so the page may connect to `https`
    // anywhere, and that is all it adds to an event page's policy (ADR 0013).
    assert_eq!(
        response.headers()["content-security-policy"],
        "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:"
    );
    let bytes = response
        .into_body()
        .collect()
        .await
        .expect("body")
        .to_bytes();
    let page = String::from_utf8_lossy(&bytes).into_owned();
    assert!(
        page.contains("<script type=\"module\" src=\"/repo/assets/boot.abc.js\">"),
        "{page}"
    );
    let expected = [
        format!("https://second.test/{BUNDLE_TX}"),
        format!("https://own-gateway.test/{BUNDLE_TX}"),
        format!("https://operator-gateway.test/{BUNDLE_TX}"),
    ];
    // What the browser downloads and what it must hash to.
    let download: serde_json::Value =
        serde_json::from_str(&attribute(&page, "data-download")).expect("json");
    assert_eq!(download["urls"], serde_json::json!(expected));
    assert_eq!(download["sha256"], BUNDLE_SHA);
    assert_eq!(download["size"], 482_113);
    assert_eq!(download["name"], "proj-v1.bundle");
    // The same places as links, in the same order.
    let links: Vec<usize> = expected
        .iter()
        .map(|url| position(&page, &format!("<a href=\"{url}\"")))
        .collect();
    assert!(links.is_sorted(), "{page}");
    for refused in ["insecure.test", "evil.test", "pathy.test", "query.test"] {
        assert!(!page.contains(refused), "{refused}: {page}");
    }
    // A link is labelled with the host it goes to.
    assert!(
        page.contains(&format!(
            "<a href=\"https://second.test/{BUNDLE_TX}\" rel=\"nofollow noopener noreferrer\">second.test</a>"
        )),
        "{page}"
    );
    assert!(page.contains("checks its SHA-256"), "{page}");
}

#[tokio::test]
async fn a_release_without_built_assets_only_links_to_its_gateways() {
    let running = running().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    // A file name and a tag name a shell would read: the command quotes them.
    let bundle = file(
        &maintainer,
        100,
        "../my bundle; rm -rf ~.bundle",
        "application/x-git-bundle",
        BUNDLE_SHA,
        "1",
        BUNDLE_TX,
        &["https://arweave.test"],
        "v1$(id)",
    );
    store(relay, &bundle).await;
    store(
        relay,
        &release(
            &maintainer,
            &address,
            "v1$(id)",
            &"a".repeat(40),
            110,
            "",
            // The second file was never written: the release shows without it.
            &[&["e", &bundle.id.to_hex()], &["e", &"0".repeat(64)]],
        ),
    )
    .await;
    let (status, page) = get(relay, &format!("/repo/{}/proj/releases", npub(&maintainer))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(!page.contains("data-download="), "{page}");
    assert!(!page.contains("<script"), "{page}");
    assert!(
        page.contains(&format!("href=\"https://arweave.test/{BUNDLE_TX}\"")),
        "{page}"
    );
    assert!(
        page.contains(
            "<code class=\"copy-field\">git clone -b &#39;v1$(id)&#39; &#39;my bundle; rm -rf ~.bundle&#39;</code>"
        ),
        "{page}"
    );
    assert_eq!(page.matches("data-asset=").count(), 1, "{page}");
}

/// The "Latest release" card of the repo's `/social` page.
#[cfg(feature = "ui-social")]
fn latest_release_card(page: &str) -> &str {
    let from = position(page, "data-latest-release");
    let card = &page[from..];
    &card[..card.find("<div class=\"side-card\"").unwrap_or(card.len())]
}

#[cfg(feature = "ui-social")]
#[tokio::test]
async fn the_latest_release_card_finds_a_release_linked_straight_to_the_repo() {
    let running = running().await;
    let relay = &running.relay;
    let (maintainer, stranger) = (Keys::generate(), Keys::generate());
    let now = Timestamp::now().as_secs();
    let address = announce(relay, &maintainer, "proj", now - 500).await;
    let commit = "a".repeat(40);
    let social = format!("/social/r/{}/proj", npub(&maintainer));
    assert!(
        !get(relay, &social).await.1.contains("data-latest-release"),
        "no release, no card"
    );
    for (keys, tag_name, at) in [
        (&maintainer, "v1.0.0", now - 400),
        // The newest by date is the latest, as the Releases tab orders them.
        (&maintainer, "v0.9.1", now - 300),
        (&stranger, "v6.6.6", now - 200),
    ] {
        store(
            relay,
            &release(keys, &address, tag_name, &commit, at, "", &[]),
        )
        .await;
    }
    let (status, page) = get(relay, &social).await;
    assert_eq!(status, StatusCode::OK);
    let card = latest_release_card(&page);
    assert!(card.contains("<h2>Latest release</h2>"), "{card}");
    assert!(
        card.contains(&format!(
            "href=\"/repo/{}/proj/releases#release-v0.9.1\">v0.9.1</a>",
            npub(&maintainer)
        )),
        "{card}"
    );
    assert!(!card.contains("v1.0.0"), "{card}");
    assert!(!card.contains("v6.6.6"), "{card}");
}

#[cfg(feature = "ui-social")]
#[tokio::test]
async fn the_latest_release_card_still_shows_a_release_reached_through_an_app() {
    let running = running().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let now = Timestamp::now().as_secs();
    let address = announce(relay, &maintainer, "proj", now - 500).await;
    store(
        relay,
        &event(
            &maintainer,
            32_267,
            now - 400,
            "",
            &[
                &["d", "dev.proj.app"],
                &["name", "Proj App"],
                &["a", &address],
            ],
        ),
    )
    .await;
    // NIP-82's own link: `i` names the app, and nothing names the repo.
    store(
        relay,
        &event(
            &maintainer,
            30_063,
            now - 300,
            "",
            &[
                &["d", "dev.proj.app@2.0.0"],
                &["i", "dev.proj.app"],
                &["version", "2.0.0"],
            ],
        ),
    )
    .await;
    let social = format!("/social/r/{}/proj", npub(&maintainer));
    let (_, page) = get(relay, &social).await;
    let card = latest_release_card(&page).to_owned();
    let app_row = format!(
        "href=\"/social/app/{}/dev.proj.app\">Proj App</a> <span class=\"mono\">2.0.0</span>",
        npub(&maintainer)
    );
    assert!(card.contains(&app_row), "{card}");
    assert!(!card.contains("/releases"), "{card}");

    // A release linked straight to the repo joins it; the app's stays.
    store(
        relay,
        &release(
            &maintainer,
            &address,
            "v2.1.0",
            &"a".repeat(40),
            now - 200,
            "",
            &[],
        ),
    )
    .await;
    let (_, page) = get(relay, &social).await;
    let card = latest_release_card(&page);
    assert!(card.contains("#release-v2.1.0\">v2.1.0</a>"), "{card}");
    assert!(card.contains(&app_row), "{card}");
}

#[tokio::test]
async fn a_repo_with_no_release_says_so_and_an_unknown_repo_has_no_tab() {
    let running = running().await;
    let relay = &running.relay;
    let (maintainer, stranger) = (Keys::generate(), Keys::generate());
    let address = announce(relay, &maintainer, "proj", 10).await;
    // Only a stranger "released" it.
    store(
        relay,
        &release(&stranger, &address, "v1", &"a".repeat(40), 20, "", &[]),
    )
    .await;
    let (status, page) = get(relay, &format!("/repo/{}/proj/releases", npub(&maintainer))).await;
    assert_eq!(status, StatusCode::OK);
    assert!(page.contains("No releases yet"), "{page}");
    assert!(!page.contains("data-release="), "{page}");
    let (status, _) = get(relay, &format!("/repo/{}/nope/releases", npub(&maintainer))).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A relay with built UI assets, so a git page carries its layout.
async fn running_with_assets() -> (common::Running, tempfile::TempDir) {
    let assets = tempfile::tempdir().expect("a temp dir");
    std::fs::write(
        assets.path().join("manifest.json"),
        r#"{"ui-nip34-web.js":"boot.abc.js"}"#,
    )
    .expect("manifest");
    std::fs::write(assets.path().join("boot.abc.js"), "//").expect("js");
    let dir = assets.path().to_string_lossy().into_owned();
    let running = running_with(move |name| (name == "TOON_UI_ASSETS_DIR").then(|| dir.clone()));
    (running.await, assets)
}

/// The layout a git page hands the browser.
async fn layout(relay: &relay::Relay, path: &str) -> serde_json::Value {
    let (status, page) = get(relay, path).await;
    assert_eq!(status, StatusCode::OK, "{path}");
    serde_json::from_str(&attribute(&page, "data-git")).expect("json")
}

#[tokio::test]
async fn a_tags_tree_and_commit_pages_carry_the_link_to_its_release() {
    let (running, _assets) = running_with_assets().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let (tagged, tip) = ("1a".repeat(20), "2b".repeat(20));
    store(
        relay,
        &event(
            &maintainer,
            30_618,
            20,
            "",
            &[
                &["d", "proj"],
                &["refs/heads/main", &tip],
                &["refs/tags/v1.0.0", &tagged],
            ],
        ),
    )
    .await;
    store(
        relay,
        &release(&maintainer, &address, "v1.0.0", &tagged, 100, "First.", &[]),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    let expected = serde_json::json!({
        "name": "v1.0.0",
        "release": format!("{base}/releases#release-v1.0.0"),
    });
    for page in [
        format!("{base}/tree/v1.0.0"),
        format!("{base}/blob/v1.0.0/src/main.rs"),
        format!("{base}/commits/v1.0.0"),
        format!("{base}/commit/{tagged}"),
    ] {
        assert_eq!(layout(relay, &page).await["tag"], expected, "{page}");
    }
}

#[tokio::test]
async fn a_tag_with_no_release_says_so_and_a_branchs_page_names_no_tag() {
    let (running, _assets) = running_with_assets().await;
    let relay = &running.relay;
    let (maintainer, stranger) = (Keys::generate(), Keys::generate());
    let address = announce(relay, &maintainer, "proj", 10).await;
    let (tagged, tip) = ("1a".repeat(20), "2b".repeat(20));
    store(
        relay,
        &event(
            &maintainer,
            30_618,
            20,
            "",
            &[
                &["d", "proj"],
                &["refs/heads/main", &tip],
                &["refs/tags/v0.9.0", &tagged],
            ],
        ),
    )
    .await;
    // Only the maintainer's release is the tag's.
    store(
        relay,
        &release(&stranger, &address, "v0.9.0", &tagged, 100, "Forged.", &[]),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    let unreleased = serde_json::json!({ "name": "v0.9.0", "release": null });
    for page in [
        format!("{base}/tree/v0.9.0"),
        format!("{base}/commit/{tagged}"),
    ] {
        assert_eq!(layout(relay, &page).await["tag"], unreleased, "{page}");
    }
    for page in [
        format!("{base}/tree/main"),
        format!("{base}/commits"),
        format!("{base}/commit/{tip}"),
    ] {
        let layout = layout(relay, &page).await;
        assert!(layout.get("tag").is_none(), "{page}: {layout}");
    }
}

#[tokio::test]
async fn a_commit_page_names_the_tag_that_points_at_it_and_prefers_a_released_one() {
    let (running, _assets) = running_with_assets().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let (commit, tag_object, other) = ("1a".repeat(20), "3c".repeat(20), "4d".repeat(20));
    store(
        relay,
        &event(
            &maintainer,
            30_618,
            20,
            "",
            &[
                &["d", "proj"],
                &["refs/heads/main", &commit],
                // Two tags on one commit: a plain one, and an annotated one
                // whose own id is a tag object and whose `^{}` is the commit.
                &["refs/tags/nightly", &commit],
                &["refs/tags/v2.0.0", &tag_object],
                &["refs/tags/v2.0.0^{}", &commit],
                &["refs/tags/elsewhere", &other],
            ],
        ),
    )
    .await;
    let base = format!("/repo/{}/proj", npub(&maintainer));
    let page = format!("{base}/commit/{commit}");
    assert_eq!(
        layout(relay, &page).await["tag"],
        serde_json::json!({ "name": "nightly", "release": null }),
        "with no release, the first tag by name"
    );

    store(
        relay,
        &release(&maintainer, &address, "v2.0.0", &commit, 100, "Two.", &[]),
    )
    .await;
    assert_eq!(
        layout(relay, &page).await["tag"],
        serde_json::json!({
            "name": "v2.0.0",
            "release": format!("{base}/releases#release-v2.0.0"),
        })
    );
}

#[tokio::test]
async fn a_tag_that_moved_after_its_release_says_which_commit_was_released() {
    let (running, _assets) = running_with_assets().await;
    let relay = &running.relay;
    let maintainer = Keys::generate();
    let address = announce(relay, &maintainer, "proj", 10).await;
    let (released, moved, tag_object) = ("1a".repeat(20), "2b".repeat(20), "3c".repeat(20));
    store(
        relay,
        &event(
            &maintainer,
            30_618,
            200,
            "",
            &[
                &["d", "proj"],
                &["refs/heads/main", &moved],
                // Released at `released`, and since moved.
                &["refs/tags/v1.0.0", &moved],
                // An annotated tag: its release names the commit it peels to.
                &["refs/tags/v2.0.0", &tag_object],
                &["refs/tags/v2.0.0^{}", &released],
            ],
        ),
    )
    .await;
    store(
        relay,
        &release(&maintainer, &address, "v1.0.0", &released, 100, "", &[]),
    )
    .await;
    store(
        relay,
        &release(&maintainer, &address, "v2.0.0", &released, 110, "", &[]),
    )
    .await;

    let base = format!("/repo/{}/proj", npub(&maintainer));
    // The page shows the commit the tag points at now, which is not the one
    // its release is a copy of.
    let stale = serde_json::json!({
        "name": "v1.0.0",
        "release": format!("{base}/releases#release-v1.0.0"),
        "released_commit": released,
    });
    for page in [
        format!("{base}/tree/v1.0.0"),
        format!("{base}/commit/{moved}"),
    ] {
        assert_eq!(layout(relay, &page).await["tag"], stale, "{page}");
    }
    // A tag still where it was released has nothing to add.
    let current = serde_json::json!({
        "name": "v2.0.0",
        "release": format!("{base}/releases#release-v2.0.0"),
    });
    for page in [
        format!("{base}/tree/v2.0.0"),
        format!("{base}/commit/{released}"),
    ] {
        assert_eq!(layout(relay, &page).await["tag"], current, "{page}");
    }
}
