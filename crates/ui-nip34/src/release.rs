//! Releases and their files (NIP-82, still the open draft
//! nostr-protocol/nips#1336, read at its head `9d959cd`): a release (kind
//! 30063) read from its event, which of several is the newest, and the markup
//! for one release, so every page that shows a release shows it the same way.
//!
//! A release names its files (kind 3063) in `e` tags. [`Files::load`] reads
//! them and [`Release::render`] draws the release: its notes, then each file's
//! platform, type, size, SHA-256, the commit it says it was built from and
//! where to get it. A download link appears only for an `https` URL;
//! otherwise the file is fetched by its hash from Blossom, which this relay
//! does not do. The relay never fetches a file.
//!
//! Which releases a page shows is the page's own rule (an app's are those
//! whose `i` is the app's `d`), so a caller picks the events and
//! [`Release::newest_of_each`] keeps the current one of each address. The
//! newest release on a channel is the highest version (`version`, the
//! draft's Appendix D), not the latest date.
//!
//! A release may also be linked straight to its repo by `a`
//! (`docs/nips/nip-releases.md`): [`of_repo`] finds those, and
//! [`Release::render_in_repo`] draws one for the repo's Releases tab, with
//! its files on Arweave gateways ([`Downloads`]).
//!
//! This module lives in the repo UI's crate because a release is a release
//! of a repo, and the social UI already depends on this crate, so both read
//! it from here and neither depends on the other's pages.

mod version;

use std::collections::HashMap;

use nostr::event::{Event, EventId, Kind};
use nostr::filter::{Filter, SingleLetterTag};
use nostr::key::PublicKey;
use nostr::types::Timestamp;
use relay_ui::chrome::{ago, escape, https, percent_encode};
use relay_ui::reading::{d_tag, every_tag_value, first_tag_value, supersedes};
use relay_ui::{ReadOnlyStore, StoreError};

use crate::repo::RepoAddress;

/// NIP-82 software release (NIP-51's release artifact set kind).
pub const RELEASE: u16 = 30_063;
/// NIP-82 software asset: one file of a release.
pub const ASSET: u16 = 3_063;

/// The most releases of one repo a page reads.
const REPO_LIMIT: usize = 500;

/// The releases of the repo at `repo` (`docs/nips/nip-releases.md`), newest
/// first: the kind 30063s its maintainer signed that name it in their `a`
/// tag. The maintainer is the key that signed the repo's announcement, so a
/// release from any other key is never one of them.
pub async fn of_repo(
    store: &ReadOnlyStore,
    repo: &RepoAddress,
) -> Result<Vec<Release>, StoreError> {
    let events = store
        .query(
            Filter::new()
                .kind(Kind::from(RELEASE))
                .author(*repo.owner())
                .custom_tag(SingleLetterTag::LOWERCASE_A, repo.coordinate())
                .limit(REPO_LIMIT),
        )
        .await?;
    Ok(among(repo, events))
}

/// [`of_repo`] over `events`: the maintainer's releases of `repo` among
/// them, newest first by date as the NIP orders them (a tie by id). A pure
/// function.
///
/// Only the current event of each address counts, so a release that was
/// replaced is never shown again, whatever replaced it. Of those, one the
/// NIP calls invalid is left out ([`Release::is_of`]), so each release shown
/// has a tag name and a commit, and no two share a tag name.
pub fn among(repo: &RepoAddress, events: impl IntoIterator<Item = Event>) -> Vec<Release> {
    let mut releases = Release::newest_of_each(events);
    releases.retain(|release| release.is_of(repo));
    releases
        .sort_by(|a, b| (b.event.created_at, a.event.id).cmp(&(a.event.created_at, b.event.id)));
    releases
}

/// The values of every tag called `name` that are not blank, in order.
fn all_values<'a>(event: &'a Event, name: &str) -> Vec<&'a str> {
    let mut values = every_tag_value(event, name);
    values.retain(|value| !value.trim().is_empty());
    values
}

/// One release (kind 30063).
#[derive(Debug, Clone)]
pub struct Release {
    event: Event,
}

impl Release {
    /// The release `event` is, if it is a kind 30063.
    pub fn of(event: Event) -> Option<Self> {
        (event.kind == Kind::from(RELEASE)).then_some(Self { event })
    }

    /// The releases among `events`: the newest event of each address (author
    /// and `d`), in no order. A pure function.
    pub fn newest_of_each(events: impl IntoIterator<Item = Event>) -> Vec<Self> {
        let mut held: HashMap<(PublicKey, String), Event> = HashMap::new();
        for event in events {
            if event.kind != Kind::from(RELEASE) {
                continue;
            }
            let address = (event.pubkey, d_tag(&event).to_owned());
            match held.get(&address) {
                Some(current) if !supersedes(&event, current) => {}
                _ => {
                    held.insert(address, event);
                }
            }
        }
        held.into_values().map(|event| Self { event }).collect()
    }

    /// The event the release was read from.
    pub fn event(&self) -> &Event {
        &self.event
    }

    /// Whether this is a release of `repo` as `docs/nips/nip-releases.md`
    /// lays one out: signed by the repo's maintainer, naming the repo in
    /// its `a` tag, with a `version` (the tag name), a `commit`, and the `d`
    /// `<repo d>@<version>`. The tag name is read from `version` alone,
    /// never out of `d`.
    fn is_of(&self, repo: &RepoAddress) -> bool {
        let Some(version) = first_tag_value(&self.event, "version") else {
            return false;
        };
        self.event.pubkey == *repo.owner()
            && RepoAddress::tagged(&self.event, "a").first() == Some(repo)
            && !version.is_empty()
            && version == version.trim()
            && self.commit().is_some()
            && d_tag(&self.event) == format!("{}@{version}", repo.d())
    }

    /// The `version` tag, else what follows the `@` in the `d` tag, which is
    /// where NIP-82 puts an app release's version. A release of a repo
    /// ([`among`]) always has the tag.
    pub fn version(&self) -> &str {
        first_tag_value(&self.event, "version")
            .map(str::trim)
            .filter(|version| !version.is_empty())
            .or_else(|| {
                d_tag(&self.event)
                    .rsplit_once('@')
                    .map(|(_, version)| version)
            })
            .unwrap_or("")
    }

    /// The channel `c`, `main` when it is missing (the draft's default).
    pub fn channel(&self) -> &str {
        first_tag_value(&self.event, "c")
            .map(str::trim)
            .filter(|channel| !channel.is_empty())
            .unwrap_or("main")
    }

    /// The release date: the event's `created_at`, as the draft requires.
    pub fn at(&self) -> Timestamp {
        self.event.created_at
    }

    /// The files the release names, in its order.
    fn file_ids(&self) -> Vec<EventId> {
        let mut ids: Vec<EventId> = Vec::new();
        for value in all_values(&self.event, "e") {
            if let Ok(id) = EventId::from_hex(value)
                && !ids.contains(&id)
            {
                ids.push(id);
            }
        }
        ids
    }

    /// The commit the git tag pointed at when it was released (`commit`).
    pub fn commit(&self) -> Option<&str> {
        first_tag_value(&self.event, "commit").and_then(commit_id)
    }

    /// The commit of the release this one replaced (`previous`): present on
    /// a re-release of the same git tag, never on a first release.
    pub fn previous(&self) -> Option<&str> {
        first_tag_value(&self.event, "previous").and_then(commit_id)
    }

    /// The `id` of the release's element on the Releases tab.
    pub fn anchor(&self) -> String {
        format!("release-{}", self.version())
    }

    /// Where the release is on the Releases tab of the repo at `repo_path`
    /// (`/repo/<npub>/<d>`): [`releases_path`], then `#` and [`Self::anchor`].
    pub fn path(&self, repo_path: &str) -> String {
        format!(
            "{}#release-{}",
            releases_path(repo_path),
            percent_encode(self.version())
        )
    }

    /// The notes as markup, or nothing when there are none.
    fn notes(&self) -> String {
        if self.event.content.trim().is_empty() {
            return String::new();
        }
        format!(
            "<div class=\"markdown\" data-notes>{}</div>",
            ui_markdown::to_html(&ui_markdown::parse(
                &self.event.content,
                ui_markdown::absolute_only
            ))
        )
    }

    /// The release as markup: its notes (Markdown, when it has any), then
    /// the table of its files among `files`. A commit a file says it was
    /// built from links to `<repo_path>/commit/<id>` when the page knows the
    /// repo's page. A pure function.
    pub fn render(&self, files: &Files, repo_path: Option<&str>) -> String {
        let mut out = self.notes();
        out.push_str(&files_table(&files.of(self), repo_path));
        out
    }

    /// The release as the Releases tab of the repo at `repo_path` shows it
    /// (`docs/nips/nip-releases.md`): its tag name, commit and date, then
    /// "re-released: previously commit X" when it replaced an earlier release
    /// of the same git tag, and its notes. One `<section>` whose `id` is
    /// [`Self::anchor`]. A pure
    /// function.
    ///
    /// Then come the command that clones from its bundle and its files among
    /// `files`: each one's name, size, whole SHA-256 and where `downloads`
    /// says to get it.
    pub fn render_in_repo(
        &self,
        files: &Files,
        repo_path: &str,
        downloads: &Downloads<'_>,
    ) -> String {
        let version = escape(self.version());
        let mut out = format!(
            "<section class=\"box release\" id=\"{}\" data-release=\"{version}\">\
             <div class=\"box-header\"><h2 class=\"section-title\"><a href=\"{}\">{version}</a></h2>\
             <span class=\"muted small\">",
            escape(&self.anchor()),
            escape(&self.path(repo_path)),
        );
        if let Some(commit) = self.commit() {
            out.push_str(&format!(
                "commit {} &middot; ",
                commit_link(repo_path, commit)
            ));
        }
        out.push_str(&format!(
            "released {}</span></div><div class=\"release-body\">",
            ago(self.at())
        ));
        if let Some(previous) = self.previous() {
            out.push_str(&format!(
                "<p class=\"release-again\" data-rereleased>re-released: previously commit {}</p>",
                commit_link(repo_path, previous)
            ));
        }
        out.push_str(&self.notes());
        let rows: Vec<Download<'_>> = files
            .of(self)
            .into_iter()
            .map(|file| Download::of(file, self, downloads.gateways))
            .collect();
        if let Some(bundle) = rows.iter().find(|row| row.is_bundle()) {
            out.push_str(&clone_command(self.version(), &bundle.name));
        }
        out.push_str(&downloads_table(&rows, downloads.checked));
        out.push_str("</div></section>");
        out
    }

    /// The `d` of the repo the release names in its `a` tag.
    fn repo_d(&self) -> Option<String> {
        RepoAddress::tagged(&self.event, "a")
            .first()
            .map(|repo| repo.d().to_owned())
    }
}

/// The mime type of a release's bundle.
const BUNDLE_MIME: &str = "application/x-git-bundle";

/// Where the Releases tab offers a release's files from.
#[derive(Debug, Clone, Copy, Default)]
pub struct Downloads<'a> {
    /// The reader's own Arweave gateways (`TOON_UI_ARWEAVE_GATEWAYS`), offered
    /// after the ones a file names itself.
    pub gateways: &'a [String],
    /// Whether the page loads the browser half (`ui-nip34-web`), which
    /// downloads a file and checks its SHA-256 before saving it. Without it
    /// the page only links to the gateways.
    pub checked: bool,
}

/// One file of a release, as the Releases tab offers it.
struct Download<'a> {
    file: &'a Event,
    /// The name it is saved under.
    name: String,
    /// Its `x`, if that is a sha256: 64 hex digits, in lowercase.
    sha256: Option<String>,
    size: Option<u64>,
    /// Where it is, in the order to try.
    urls: Vec<String>,
}

impl<'a> Download<'a> {
    /// `file` of `release`, offered from its own gateways and then the
    /// reader's `gateways`. A pure function.
    fn of(file: &'a Event, release: &Release, gateways: &[String]) -> Self {
        let sha256 = first_tag_value(file, "x")
            .map(|hash| hash.trim().to_ascii_lowercase())
            .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()));
        let is_bundle = first_tag_value(file, "m").map(str::trim) == Some(BUNDLE_MIME);
        let name = first_tag_value(file, "name")
            .and_then(file_name)
            .or_else(|| {
                // A bundle with no name is `<repo d>-<tag name>.bundle`.
                let repo_d = release.repo_d().filter(|_| is_bundle)?;
                file_name(&format!("{repo_d}-{}.bundle", release.version()))
            })
            .unwrap_or_else(|| match &sha256 {
                Some(hash) => hash[..16].to_owned(),
                None => file.id.to_hex()[..16].to_owned(),
            });
        Self {
            file,
            name,
            sha256,
            size: stated_size(file),
            urls: sources(file, gateways),
        }
    }

    fn mime(&self) -> &str {
        first_tag_value(self.file, "m").map(str::trim).unwrap_or("")
    }

    fn is_bundle(&self) -> bool {
        self.mime() == BUNDLE_MIME
    }
}

/// `name` as a file is saved: what follows its last slash, without control
/// characters, or nothing when that leaves no name. A pure function.
fn file_name(name: &str) -> Option<String> {
    let leaf: String = name
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or("")
        .chars()
        .filter(|c| !c.is_control())
        .collect();
    let leaf = leaf.trim();
    (!leaf.is_empty() && leaf != "." && leaf != "..").then(|| leaf.to_owned())
}

/// `gateway` if it is what the NIP calls a gateway: an `https` origin, which
/// is a host name and perhaps a port, with no user name, path, query or
/// fragment. One trailing slash is forgiven and dropped. An address in
/// brackets is not read. A pure function.
fn origin(gateway: &str) -> Option<&str> {
    let gateway = https(gateway)?;
    let gateway = gateway.strip_suffix('/').unwrap_or(gateway);
    let authority = gateway.strip_prefix("https://")?;
    let (host, port) = match authority.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (authority, None),
    };
    let named = !host.is_empty()
        && host
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'.' || b == b'-');
    let numbered = port.is_none_or(|port| {
        (1..=5).contains(&port.len()) && port.bytes().all(|b| b.is_ascii_digit())
    });
    (named && numbered).then_some(gateway)
}

/// Where `file` is, in the order a reader tries (the NIP's "Gateways"):
/// its Arweave transaction at each gateway its `arweave` tag names, then at
/// each of the reader's `gateways`. A gateway an event names must be an
/// [`origin`]; the reader's own were checked when the relay started. A file
/// with no `arweave` tag (NIP-82's own) is at its `url`s. Only `https` URLs,
/// each once. A pure function.
fn sources(file: &Event, gateways: &[String]) -> Vec<String> {
    let mut urls: Vec<String> = Vec::new();
    let mut add = |url: String| {
        if !urls.contains(&url) {
            urls.push(url);
        }
    };
    let arweave = file.tags.iter().find_map(|tag| match tag.as_slice() {
        [name, tx, named @ ..] if name == "arweave" && is_transaction_id(tx) => Some((tx, named)),
        _ => None,
    });
    match arweave {
        Some((tx, named)) => {
            let named = named.iter().filter_map(|gateway| origin(gateway));
            let own = gateways.iter().filter_map(|gateway| https(gateway));
            for gateway in named.chain(own) {
                add(format!("{}/{tx}", gateway.trim_end_matches('/')));
            }
        }
        None => {
            for url in all_values(file, "url").into_iter().filter_map(https) {
                add(url.to_owned());
            }
        }
    }
    urls
}

/// An Arweave transaction id: base64url characters.
fn is_transaction_id(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= 64
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// `word` as one word of a shell command: as it is when it holds only
/// characters no shell reads, else in single quotes. A pure function.
fn shell_word(word: &str) -> String {
    let plain = !word.is_empty()
        && word
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "._+@/:,=-".contains(c));
    if plain {
        word.to_owned()
    } else {
        format!("'{}'", word.replace('\'', "'\\''"))
    }
}

/// The command that clones the git tag `tag_name` from the bundle saved as
/// `bundle` (the NIP's `git clone -b <tag name> <bundle file>`), or nothing
/// for a name git would read as an option. A pure function.
fn clone_command(tag_name: &str, bundle: &str) -> String {
    if tag_name.is_empty() || tag_name.starts_with('-') {
        return String::new();
    }
    // A file name that starts with a dash is named by its path instead.
    let file = if bundle.starts_with('-') {
        format!("./{bundle}")
    } else {
        bundle.to_owned()
    };
    format!(
        "<div class=\"release-clone\" data-clone><p class=\"muted small\">To clone this version, \
         download <strong>{}</strong> below, then run:</p>\
         <code class=\"copy-field\">git clone -b {} {}</code></div>",
        escape(bundle),
        escape(&shell_word(tag_name)),
        escape(&shell_word(&file)),
    )
}

/// The host (and port) an `https` URL goes to, as a link to it is labelled:
/// what follows any user name, so `https://a.example@b.example/` reads
/// `b.example`. A pure function.
fn host(url: &str) -> &str {
    let rest = url.strip_prefix("https://").unwrap_or(url);
    let authority = rest.split(['/', '\\', '?', '#']).next().unwrap_or(rest);
    authority
        .rsplit_once('@')
        .map_or(authority, |(_, host)| host)
}

/// A release's files on the Releases tab: name and type, size, the whole
/// SHA-256 and where to get it. With `checked`, a file that has a sha256
/// and a source gets a Download button, which the browser half acts on: its
/// `data-download` is what to fetch and what it must hash to.
fn downloads_table(rows: &[Download<'_>], checked: bool) -> String {
    if rows.is_empty() {
        return NO_FILES.to_owned();
    }
    let mut out = String::from(
        "<div class=\"box table-wrap\"><table class=\"data-table\" data-assets><thead><tr>\
         <th>File</th><th>Size</th><th>SHA-256</th><th>Download</th></tr></thead><tbody>",
    );
    for row in rows {
        let size = size_cell(row.size);
        let hash = match &row.sha256 {
            Some(hash) => format!("<code class=\"mono small hash\">{hash}</code>"),
            None => "<span class=\"muted\">none</span>".to_owned(),
        };
        let mut get = String::new();
        if let (true, Some(sha256), false) = (checked, &row.sha256, row.urls.is_empty()) {
            let what = serde_json::json!({
                "name": row.name,
                "sha256": sha256,
                "size": row.size,
                "urls": row.urls,
            });
            get.push_str(&format!(
                "<button type=\"button\" class=\"btn\" data-download=\"{}\">Download</button> \
                 <span class=\"small\" data-download-status role=\"status\"></span>",
                escape(&what.to_string())
            ));
        }
        if row.urls.is_empty() {
            get.push_str("<span class=\"muted small\">No gateway named</span>");
        } else {
            let links: Vec<String> = row
                .urls
                .iter()
                .map(|url| {
                    format!(
                        "<a href=\"{}\" rel=\"nofollow noopener noreferrer\">{}</a>",
                        escape(url),
                        escape(host(url))
                    )
                })
                .collect();
            get.push_str(&format!(
                "<div class=\"muted small\" data-gateways>Gateways: {}</div>",
                links.join(", ")
            ));
        }
        out.push_str(&format!(
            "<tr data-asset=\"{}\"><td><strong>{}</strong><div class=\"muted small mono\">{}</div></td>\
             <td>{size}</td><td>{hash}</td><td>{get}</td></tr>",
            row.file.id.to_hex(),
            escape(&row.name),
            escape(row.mime()),
        ));
    }
    out.push_str("</tbody></table></div>");
    out
}

/// What the Releases tab says once, under its releases, about getting
/// their files.
pub fn downloads_note(downloads: &Downloads<'_>) -> &'static str {
    if downloads.checked {
        "<p class=\"muted small\" data-downloads-note>Download fetches a file from its gateways in \
         order and checks its SHA-256 against the maintainer's signed event before saving it. A \
         gateway link is the same file with no check: compare its SHA-256 yourself. This relay holds \
         no files and fetches none.</p>"
    } else {
        "<p class=\"muted small\" data-downloads-note>Each file is pinned by the SHA-256 in the \
         maintainer's signed event: compare a download against it. This relay holds no files and \
         fetches none.</p>"
    }
}

/// The Releases tab of the repo at `repo_path` (`/repo/<npub>/<d>`).
pub fn releases_path(repo_path: &str) -> String {
    format!("{repo_path}/releases")
}

/// A commit's first seven digits, linking to its page in the repo at
/// `repo_path`, the whole id in its `title`.
fn commit_link(repo_path: &str, commit: &str) -> String {
    format!(
        "<a class=\"mono\" href=\"{}/commit/{commit}\" title=\"{commit}\">{}</a>",
        escape(repo_path),
        &commit[..7]
    )
}

/// Where a channel sorts: the draft's standard channels in its order, then
/// the rest by name.
fn channel_rank(channel: &str) -> (u8, String) {
    let rank = match channel {
        "main" => 0,
        "beta" => 1,
        "nightly" => 2,
        "dev" => 3,
        _ => 4,
    };
    (rank, channel.to_owned())
}

/// The channels among `releases`, in [`channel_rank`] order. A pure
/// function.
pub fn channels(releases: &[Release]) -> Vec<String> {
    let mut found: Vec<String> = Vec::new();
    for release in releases {
        if !found.iter().any(|held| held == release.channel()) {
            found.push(release.channel().to_owned());
        }
    }
    found.sort_by_key(|channel| channel_rank(channel));
    found
}

/// The releases on `channel`, newest version first (a tie by date, then
/// by id). A pure function.
pub fn on_channel<'a>(releases: &'a [Release], channel: &str) -> Vec<&'a Release> {
    let mut found: Vec<&Release> = releases
        .iter()
        .filter(|release| release.channel() == channel)
        .collect();
    found.sort_by(|a, b| {
        version::compare(b.version(), a.version())
            .then_with(|| b.event.created_at.cmp(&a.event.created_at))
            .then_with(|| a.event.id.cmp(&b.event.id))
    });
    found
}

/// The release a reader means by "latest": the newest on `main`, else on
/// the first channel there is.
pub fn latest(releases: &[Release]) -> Option<&Release> {
    let channel = channels(releases).into_iter().next()?;
    on_channel(releases, &channel).into_iter().next()
}

/// The files (kind 3063) some releases name, as this relay holds them.
#[derive(Debug, Clone, Default)]
pub struct Files {
    by_id: HashMap<EventId, Event>,
}

impl Files {
    /// The files `releases` name, in one query; none when they name none.
    pub async fn load(store: &ReadOnlyStore, releases: &[Release]) -> Result<Self, StoreError> {
        let ids: Vec<EventId> = releases.iter().flat_map(Release::file_ids).collect();
        if ids.is_empty() {
            return Ok(Self::default());
        }
        Ok(Self {
            by_id: store
                .query(Filter::new().kind(Kind::from(ASSET)).ids(ids))
                .await?
                .into_iter()
                .filter(|event| event.kind == Kind::from(ASSET))
                .map(|event| (event.id, event))
                .collect(),
        })
    }

    /// The files of `release` that are held, in the release's order.
    pub fn of(&self, release: &Release) -> Vec<&Event> {
        release
            .file_ids()
            .iter()
            .filter_map(|id| self.by_id.get(id))
            .collect()
    }
}

/// What a release says in place of its files when this relay holds none of
/// them, on every page that shows a release.
const NO_FILES: &str = "<p class=\"muted small\">This release names no file this relay holds.</p>";

/// The length in bytes a file's `size` tag states, if it states one.
fn stated_size(file: &Event) -> Option<u64> {
    first_tag_value(file, "size").and_then(|size| size.trim().parse().ok())
}

/// A file's size as its table cell shows it: a dash when it states none.
fn size_cell(size: Option<u64>) -> String {
    size.map(human_size).unwrap_or_else(|| "—".to_owned())
}

/// A size in bytes as people read it, in decimal units. A pure function.
fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["kB", "MB", "GB", "TB"];
    if bytes < 1_000 {
        return format!("{bytes} B");
    }
    let mut value = bytes as f64;
    let mut unit = "B";
    for next in UNITS {
        if value < 1_000.0 {
            break;
        }
        value /= 1_000.0;
        unit = next;
    }
    format!("{value:.1} {unit}")
}

/// A hash shortened as `3f9a…c21e`, if it is hex. A pure function.
fn short_hash(hash: &str) -> Option<String> {
    (hash.len() >= 12 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .then(|| format!("{}…{}", &hash[..4], &hash[hash.len() - 4..]))
}

/// The platform a MIME type implies (Appendix C of the draft).
fn mime_platform(mime: &str) -> Option<&'static str> {
    Some(match mime {
        "application/vnd.android.package-archive" => "Android",
        "application/vnd.apple.ipa" => "iOS",
        "application/x-apple-diskimage"
        | "application/vnd.apple.installer+xml"
        | "application/x-mach-binary" => "macOS",
        "application/x-msi" | "application/vnd.microsoft.portable-executable" => "Windows",
        "application/vnd.appimage" | "application/x-executable" => "Linux",
        "application/vnd.flatpak" => "Linux (Flatpak)",
        "application/vnd.oci.image.manifest.v1+json" => "OCI container",
        "application/vsix" => "VS Code",
        "application/x-chrome-extension" => "Chrome",
        "application/x-xpinstall" => "Firefox",
        "application/wasm" => "Browser / WASI",
        "application/webbundle" => "Browser (PWA)",
        _ => return None,
    })
}

/// A platform identifier (Appendix A) as `OS architecture`. A pure function.
pub fn platform_label(id: &str) -> String {
    let (os, arch) = id.split_once('-').unwrap_or((id, ""));
    let os = match os {
        "android" => "Android",
        "darwin" => "macOS",
        "linux" => "Linux",
        "windows" => "Windows",
        "ios" => "iOS",
        "freebsd" => "FreeBSD",
        "wasm32" | "wasm64" => return format!("WebAssembly {}", &os[4..]),
        "wasi" => "WASI",
        other => other,
    };
    if arch.is_empty() {
        os.to_owned()
    } else {
        format!("{os} {arch}")
    }
}

/// A commit id a `commit` tag may hold: 40 or 64 hex.
fn commit_id(value: &str) -> Option<&str> {
    let value = value.trim();
    (matches!(value.len(), 40 | 64) && value.bytes().all(|b| b.is_ascii_hexdigit()))
        .then_some(value)
}

/// A release's files: platform, type, size, hash, commit and where to get
/// it.
fn files_table(rows: &[&Event], repo_path: Option<&str>) -> String {
    if rows.is_empty() {
        return NO_FILES.to_owned();
    }
    let mut out = String::from(
        "<div class=\"box table-wrap\"><table class=\"data-table\" data-assets><thead><tr>\
         <th>Platform</th><th>Format</th><th>Size</th><th>SHA-256</th><th>Built from</th><th>Get it</th>\
         </tr></thead><tbody>",
    );
    for asset in rows {
        let mime = first_tag_value(asset, "m").map(str::trim).unwrap_or("");
        let platforms = all_values(asset, "f");
        let mut platform = if platforms.is_empty() {
            format!(
                "<strong>{}</strong>",
                escape(mime_platform(mime).unwrap_or("Any"))
            )
        } else {
            platforms
                .iter()
                .map(|id| {
                    format!(
                        "<strong title=\"{}\">{}</strong>",
                        escape(id),
                        escape(&platform_label(id))
                    )
                })
                .collect::<Vec<_>>()
                .join("<br>")
        };
        if let Some(variant) = first_tag_value(asset, "variant") {
            platform.push_str(&format!(
                " <span class=\"muted small\">{}</span>",
                escape(variant)
            ));
        }
        let size = size_cell(stated_size(asset));
        let hash = first_tag_value(asset, "x").map(str::trim).unwrap_or("");
        let hash_html = match short_hash(hash) {
            Some(short) => format!(
                "<span class=\"mono\" title=\"{}\">{short}</span>",
                escape(hash)
            ),
            None => "<span class=\"muted\">none</span>".to_owned(),
        };
        let commit_html = match first_tag_value(asset, "commit").and_then(commit_id) {
            Some(commit) => match repo_path {
                Some(base) => format!(
                    "<a class=\"mono\" href=\"{}/commit/{commit}\" title=\"{commit}\">{}</a>",
                    escape(base),
                    &commit[..7]
                ),
                None => format!(
                    "<span class=\"mono\" title=\"{commit}\">{}</span>",
                    &commit[..7]
                ),
            },
            None => "<span class=\"muted\">—</span>".to_owned(),
        };
        let get = match first_tag_value(asset, "url").and_then(https) {
            Some(url) => format!(
                "<a href=\"{}\" rel=\"nofollow noopener noreferrer\">Download</a>",
                escape(url)
            ),
            None => "<span class=\"muted small\">Fetch by hash from Blossom</span>".to_owned(),
        };
        out.push_str(&format!(
            "<tr data-asset=\"{}\"><td>{platform}</td><td class=\"mono small\">{}</td><td>{size}</td>\
             <td>{hash_html}</td><td>{commit_html}</td><td>{get}</td></tr>",
            asset.id.to_hex(),
            escape(mime),
        ));
    }
    out.push_str(
        "</tbody></table></div><p class=\"muted small\">Each file is pinned by its SHA-256. A file \
         without an <code>https</code> URL is fetched by that hash from a Blossom server; this relay \
         holds no files and fetches none. \"Built from\" is the commit the asset says it came from.</p>",
    );
    out
}

#[cfg(test)]
mod tests {
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use nostr::key::Keys;

    use super::*;

    fn sign(keys: &Keys, at: u64, tags: &[&[&str]]) -> Event {
        EventBuilder::new(Kind::from(RELEASE), "")
            .tags(
                tags.iter()
                    .map(|tag| Tag::parse(tag.iter().copied()).unwrap()),
            )
            .custom_created_at(Timestamp::from(at))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn a_release_that_was_replaced_is_not_shown_whatever_replaced_it() {
        let maintainer = Keys::generate();
        let repo = RepoAddress::new(maintainer.public_key(), "proj").unwrap();
        let (a, commit) = (repo.coordinate(), "1a".repeat(20));
        let first = sign(
            &maintainer,
            100,
            &[
                &["d", "proj@v1"],
                &["a", &a],
                &["version", "v1"],
                &["commit", &commit],
            ],
        );
        assert_eq!(among(&repo, [first.clone()]).len(), 1);
        // The same address again, no longer a release of this repo: the
        // address's current event decides, so the first does not come back.
        let replaced = sign(&maintainer, 200, &[&["d", "proj@v1"], &["version", "v1"]]);
        assert!(among(&repo, [first.clone(), replaced.clone()]).is_empty());
        assert!(among(&repo, [replaced, first]).is_empty());
    }

    #[test]
    fn sizes_hashes_and_platforms_read_as_people_say_them() {
        assert_eq!(human_size(999), "999 B");
        assert_eq!(human_size(8_100_000), "8.1 MB");
        assert_eq!(human_size(1_300_000), "1.3 MB");
        assert_eq!(human_size(14_600_000_000), "14.6 GB");
        let hash = format!("3f9a{}c21e", "0".repeat(56));
        assert_eq!(short_hash(&hash).as_deref(), Some("3f9a…c21e"));
        assert_eq!(short_hash("not-hex-at-all!"), None);
        assert_eq!(platform_label("linux-x86_64"), "Linux x86_64");
        assert_eq!(platform_label("darwin-arm64"), "macOS arm64");
        assert_eq!(platform_label("wasm32"), "WebAssembly 32");
        assert_eq!(
            mime_platform("application/vnd.android.package-archive"),
            Some("Android")
        );
        assert_eq!(commit_id(&"a".repeat(40)), Some("a".repeat(40).as_str()));
        assert_eq!(commit_id("a1b2c3d"), None);
    }

    #[test]
    fn a_link_is_labelled_with_the_host_it_goes_to() {
        assert_eq!(host("https://arweave.net/tx"), "arweave.net");
        assert_eq!(host("https://arweave.net@evil.example/tx"), "evil.example");
        assert_eq!(host("https://a:b@evil.example:8443?x"), "evil.example:8443");
        assert_eq!(host("https://good.example\\@evil.example/"), "good.example");
    }

    #[test]
    fn a_gateway_is_an_https_origin_and_nothing_more() {
        assert_eq!(origin("https://arweave.net"), Some("https://arweave.net"));
        assert_eq!(origin("https://arweave.net/"), Some("https://arweave.net"));
        assert_eq!(origin("https://gw.test:8443"), Some("https://gw.test:8443"));
        for not_one in [
            "http://arweave.net",
            "https://arweave.net@evil.example",
            "https://arweave.net/raw",
            "https://arweave.net//",
            "https://arweave.net?x=1",
            "https://arweave.net#x",
            "https://arweave.net:",
            "https://arweave.net:port",
            "https://",
        ] {
            assert_eq!(origin(not_one), None, "{not_one}");
        }
    }
}
