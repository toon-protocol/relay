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
//! This module lives in the repo UI's crate because a release is a release
//! of a repo, and the social UI already depends on this crate, so both read
//! it from here and neither depends on the other's pages.

mod version;

use std::collections::HashMap;

use nostr::event::{Event, EventId, Kind};
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::types::Timestamp;
use relay_ui::chrome::{escape, https};
use relay_ui::reading::{d_tag, every_tag_value, first_tag_value, supersedes};
use relay_ui::{ReadOnlyStore, StoreError};

/// NIP-82 software release (NIP-51's release artifact set kind).
pub const RELEASE: u16 = 30_063;
/// NIP-82 software asset: one file of a release.
pub const ASSET: u16 = 3_063;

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

    /// The `version` tag, else what follows the `@` in the `d` tag.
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

    /// The release as markup: its notes (Markdown, when it has any), then
    /// the table of its files among `files`. A commit a file says it was
    /// built from links to `<repo_path>/commit/<id>` when the page knows the
    /// repo's page. A pure function.
    pub fn render(&self, files: &Files, repo_path: Option<&str>) -> String {
        let mut out = String::new();
        if !self.event.content.trim().is_empty() {
            out.push_str(&format!(
                "<div class=\"markdown\" data-notes>{}</div>",
                ui_markdown::to_html(&ui_markdown::parse(
                    &self.event.content,
                    ui_markdown::absolute_only
                ))
            ));
        }
        out.push_str(&files_table(&files.of(self), repo_path));
        out
    }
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
        return "<p class=\"muted small\">This release names no file this relay holds.</p>"
            .to_owned();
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
        let size = first_tag_value(asset, "size")
            .and_then(|size| size.trim().parse::<u64>().ok())
            .map(human_size)
            .unwrap_or_else(|| "—".to_owned());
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
    use super::*;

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
}
