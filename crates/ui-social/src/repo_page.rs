//! A repo's social page, `/social/r/<npub>/<d>` (proposal 2 of
//! `docs/social-for-builders-ux.md`): the repo as a profile. One route per
//! tab, so the page needs no script:
//!
//! | Tab       | Path        | What it lists                                                  |
//! | --------- | ----------- | -------------------------------------------------------------- |
//! | Maker     | (none)      | posts about the repo by its owner and maintainers (ADR 0002)  |
//! | Talk      | `/talk`     | everyone else's notes, threads, comments (`A`) and highlights |
//! | Writing   | `/writing`  | articles (kind 30023) that `a`-tag it, by anyone               |
//! | Stars     | `/stars`    | each key that starred it (kind 7 `+`, `a`, `k=30617`)          |
//! | Followers | `/followers`| each key whose kind 10018 names it                             |
//! | Forks     | `/forks`    | forks (NIP-34 `u`), site remixes (NIP-5A `a`/`A`) ([`lineage`]) |
//! | Media     | `/media`    | pictures and videos (kinds 20, 21, 22) that `a`-tag it         |
//! | Snippets  | `/snippets` | code snippets (kind 1337) that `a`-tag it or name it in `repo` |
//!
//! Counts are of people where people are what is counted (stars, followers,
//! talk); forks are the distinct fork repos, from `ui_nip34::engagement`. The
//! store has already applied every NIP-09 deletion.
//!
//! `?as=<npub>` names a viewer, whose follows rank the "Open in…" apps
//! ([`crate::handlers`]); the tab links carry it.
//!
//! [`lineage`]: crate::lineage

use std::collections::HashSet;

use axum::extract::{Path, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use nostr::event::{Event, Kind};
use nostr::filter::{Filter, SingleLetterTag};
use nostr::key::PublicKey;
use nostr::types::Timestamp;
use relay_ui::chrome::{self, Profiles, ago, escape, icon, name, svg};
use relay_ui::reading::{first_tag_value, first_tag_values};
use ui_nip34::card::{self, RepoCard, clone_urls, plural};
use ui_nip34::engagement::{self, Act};
use ui_nip34::repo::{RepoAddress, topics};

use crate::demo::{self, Demo};
use crate::kinds::{
    APP_HANDLER, ARTICLE, COMMENT, GENERIC_REPOST, HIGHLIGHT, NOTE, PICTURE, SHORT_VIDEO, SNIPPET,
    THREAD, VIDEO,
};
use crate::lineage::{self, Lineage};
use crate::media;
use crate::post::{self, View};
use crate::{PREFIX, Pages, html_with, not_found, parse_pubkey};
use crate::{handlers, ship};

/// The kinds that name a repo in an `a` tag and appear on its page.
const TAGGED_KINDS: [u16; 11] = [
    NOTE,
    THREAD,
    GENERIC_REPOST,
    PICTURE,
    VIDEO,
    SHORT_VIDEO,
    SNIPPET,
    HIGHLIGHT,
    ARTICLE,
    APP_HANDLER,
    COMMENT,
];
/// The most events one of the page's queries reads.
const LIMIT: usize = 1_000;
/// The most recent snippets scanned for a `repo` tag naming the repo.
const SNIPPET_SCAN: usize = 500;

/// A tab of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Tab {
    Maker,
    Talk,
    Writing,
    Stars,
    Followers,
    Forks,
    Media,
    Snippets,
}

impl Tab {
    const ALL: [Tab; 8] = [
        Tab::Maker,
        Tab::Talk,
        Tab::Writing,
        Tab::Stars,
        Tab::Followers,
        Tab::Forks,
        Tab::Media,
        Tab::Snippets,
    ];

    /// The tab a path segment names; the Maker tab has none.
    fn from_slug(slug: &str) -> Option<Self> {
        Self::ALL
            .into_iter()
            .find(|tab| *tab != Tab::Maker && tab.slug() == slug)
    }

    fn slug(self) -> &'static str {
        match self {
            Self::Maker => "",
            Self::Talk => "talk",
            Self::Writing => "writing",
            Self::Stars => "stars",
            Self::Followers => "followers",
            Self::Forks => "forks",
            Self::Media => "media",
            Self::Snippets => "snippets",
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Maker => "Maker",
            Self::Talk => "Talk",
            Self::Writing => "Writing",
            Self::Stars => "Stars",
            Self::Followers => "Followers",
            Self::Forks => "Forks",
            Self::Media => "Media",
            Self::Snippets => "Snippets",
        }
    }

    fn icon(self) -> &'static str {
        match self {
            Self::Maker => icon::SHIP,
            Self::Talk => icon::COMMENT,
            Self::Writing => icon::BOOK,
            Self::Stars => icon::STAR,
            Self::Followers => icon::EYE,
            Self::Forks => icon::FORK,
            Self::Media => icon::IMAGE,
            Self::Snippets => icon::CODE,
        }
    }
}

/// What the page lists, split by tab.
#[derive(Debug, Default)]
pub(crate) struct Sections {
    maker: Vec<Event>,
    talk: Vec<Event>,
    writing: Vec<Event>,
    media: Vec<Event>,
    snippets: Vec<Event>,
}

impl Sections {
    /// The distinct authors of the Talk tab.
    fn talkers(&self) -> usize {
        self.talk
            .iter()
            .map(|event| event.pubkey)
            .collect::<HashSet<_>>()
            .len()
    }
}

/// `events` about a repo, split: pictures and videos to Media, snippets to
/// Snippets, the maker's notes, threads, comments, highlights, articles and
/// app events to Maker, everyone else's notes, threads, comments and
/// highlights to Talk, and every article (the maker's too) to Writing.
/// Boosts are counted nowhere. Each list is newest
/// first, each event once. A pure function.
pub(crate) fn sections(events: Vec<Event>, is_maker: impl Fn(&PublicKey) -> bool) -> Sections {
    let mut events = events;
    events.sort_by(|a, b| (b.created_at, a.id).cmp(&(a.created_at, b.id)));
    events.dedup_by_key(|event| event.id);
    let mut sections = Sections::default();
    for event in events {
        if event.kind.as_u16() == ARTICLE {
            sections.writing.push(event.clone());
        }
        match event.kind.as_u16() {
            PICTURE | VIDEO | SHORT_VIDEO => sections.media.push(event),
            SNIPPET => sections.snippets.push(event),
            NOTE | THREAD | COMMENT | HIGHLIGHT | ARTICLE | APP_HANDLER
                if is_maker(&event.pubkey) =>
            {
                sections.maker.push(event);
            }
            NOTE | THREAD | COMMENT | HIGHLIGHT => sections.talk.push(event),
            _ => {}
        }
    }
    sections
}

/// Whether a snippet's `repo` tag names `repo`: its address, an `naddr` of
/// it, or its `nostr://` URL. A pure function.
fn snippet_names(snippet: &Event, repo: &RepoAddress, nip05: Option<&str>) -> bool {
    first_tag_values(snippet, "repo")
        .first()
        .is_some_and(|value| {
            RepoAddress::parse(value).as_ref() == Some(repo)
                || RepoAddress::from_naddr(value).as_ref() == Some(repo)
                || ship::source_names(value, repo, nip05)
        })
}

/// `/social/r/<naddr>`: a redirect to the repo's page.
pub(crate) async fn redirect(State(pages): State<Pages>, Path(target): Path<String>) -> Response {
    match RepoAddress::from_naddr(&target) {
        Some(repo) => (
            StatusCode::MOVED_PERMANENTLY,
            [(
                header::LOCATION,
                format!("{PREFIX}/r/{}", repo.path_segments()),
            )],
        )
            .into_response(),
        None => not_found(&pages),
    }
}

pub(crate) async fn maker(
    State(pages): State<Pages>,
    Path((owner, d)): Path<(String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    page(&pages, &owner, &d, Tab::Maker, query.as_deref()).await
}

pub(crate) async fn tab(
    State(pages): State<Pages>,
    Path((owner, d, tab)): Path<(String, String, String)>,
    RawQuery(query): RawQuery,
) -> Response {
    match Tab::from_slug(&tab) {
        Some(tab) => page(&pages, &owner, &d, tab, query.as_deref()).await,
        None => not_found(&pages),
    }
}

async fn page(pages: &Pages, owner: &str, d: &str, tab: Tab, query: Option<&str>) -> Response {
    let viewer = crate::viewer::as_key(query);
    let Some(repo) = parse_pubkey(owner).and_then(|owner| RepoAddress::new(owner, d)) else {
        return not_found(pages);
    };
    let store = &pages.store;
    let Some(card) = relay_ui::stored!(RepoCard::load(store, &repo).await) else {
        return not_found(pages);
    };
    let coordinate = repo.coordinate();
    let mut events: Vec<Event> = relay_ui::stored!(
        store
            .query(
                Filter::new()
                    .kinds(TAGGED_KINDS.map(Kind::from))
                    .custom_tag(SingleLetterTag::LOWERCASE_A, coordinate.clone())
                    .limit(LIMIT),
            )
            .await
    )
    .into_iter()
    .filter(|event| RepoAddress::tagged(event, "a").contains(&repo))
    .collect();
    events.extend(
        relay_ui::stored!(
            store
                .query(
                    Filter::new()
                        .kind(Kind::from(COMMENT))
                        .custom_tag(SingleLetterTag::UPPERCASE_A, coordinate.clone())
                        .limit(LIMIT),
                )
                .await
        )
        .into_iter()
        .filter(|event| RepoAddress::tagged(event, "A").contains(&repo)),
    );
    let nip05 = card.profiles().nip05(repo.owner());
    events.extend(
        relay_ui::stored!(
            store
                .query(Filter::new().kind(Kind::from(SNIPPET)).limit(SNIPPET_SCAN))
                .await
        )
        .into_iter()
        .filter(|event| snippet_names(event, &repo, nip05)),
    );
    let sections = sections(events, |key| card.is_maker(key));
    let engaged = relay_ui::stored!(
        engagement::load_one(store, &repo, &[Act::Star, Act::Follow, Act::Fork]).await
    );
    let (stars, followers) = (engaged.stars().to_vec(), engaged.followers().to_vec());
    let forks = engaged.fork_count();

    let lineage = relay_ui::stored!(Lineage::load(store, &card).await);
    let (choices, handler_profiles) =
        relay_ui::stored!(handlers::load(store, viewer.as_ref()).await);

    let mut keys: Vec<PublicKey> = card.authorized().to_vec();
    if let Some(parent) = card.fork_of() {
        keys.push(*parent.address().owner());
    }
    if tab == Tab::Forks {
        keys.extend(lineage.keys());
    }
    let listed: Vec<&Event> = match tab {
        Tab::Maker => sections.maker.iter().collect(),
        Tab::Talk => sections.talk.iter().collect(),
        Tab::Writing => sections.writing.iter().collect(),
        Tab::Media => sections.media.iter().collect(),
        Tab::Snippets => sections.snippets.iter().collect(),
        Tab::Stars | Tab::Followers | Tab::Forks => Vec::new(),
    };
    let people = match tab {
        Tab::Stars => stars.as_slice(),
        Tab::Followers => followers.as_slice(),
        _ => &[],
    };
    // Trust and safety, releases, bounties and tips.
    let follows: Option<HashSet<PublicKey>> = match &viewer {
        Some(viewer) => Some(
            relay_ui::stored!(crate::viewer::follows(store, viewer).await)
                .into_iter()
                .collect(),
        ),
        None => None,
    };
    let report_targets = relay_ui::stored!(crate::reports::repo_targets(store, &card).await);
    let found_reports = relay_ui::stored!(crate::reports::load(store, &report_targets).await);
    let mut extras =
        relay_ui::stored!(crate::apps::repo_sidebar(store, &card, &pages.links()).await);
    extras.push_str(&relay_ui::stored!(
        crate::bounties::repo_sidebar(store, &repo).await
    ));
    for key in listed
        .iter()
        .map(|event| event.pubkey)
        .chain(people.iter().map(|(key, _)| *key))
        .chain(crate::tips::split_keys(card.announcement()))
        .chain(viewer)
    {
        if !keys.contains(&key) {
            keys.push(key);
        }
    }
    let profiles = relay_ui::stored!(Profiles::load(store, &keys).await);
    let demo = relay_ui::stored!(demo::load(store, &card, pages.gateway()).await);
    let links = pages.links();
    let cards = std::collections::HashMap::from([(repo.clone(), card.clone())]);
    let demos: std::collections::HashMap<RepoAddress, Demo> = demo
        .iter()
        .map(|demo| (repo.clone(), demo.clone()))
        .collect();
    let view = View {
        links: &links,
        names: profiles.names(),
        bots: profiles.bots(),
        cards: &cards,
        demos: &demos,
        gateway: pages.gateway(),
    };

    let counts = |tab: Tab| match tab {
        Tab::Maker => sections.maker.len(),
        Tab::Talk => sections.talkers(),
        Tab::Writing => sections.writing.len(),
        Tab::Stars => stars.len(),
        Tab::Followers => followers.len(),
        Tab::Forks => forks,
        Tab::Media => sections.media.len(),
        Tab::Snippets => sections.snippets.len(),
    };
    let base = links
        .social_path(&repo)
        .unwrap_or_else(|| format!("{PREFIX}/r/{}", repo.path_segments()));
    let mut body = crate::reports::banner(
        &found_reports,
        &report_targets,
        viewer.as_ref().zip(follows.as_ref()),
        profiles.names(),
        Some(&format!(
            "{base}/reports{}",
            crate::viewer::as_query(viewer.as_ref(), true)
        )),
    );
    body.push_str(&header(&view, &card, stars.len(), followers.len(), forks));
    let mut tabs: Vec<chrome::Tab> = Vec::new();
    if let Some(code) = links.repo_path(&repo) {
        tabs.push(chrome::Tab::new("Code", icon::CODE, code.clone()));
        tabs.push(chrome::Tab::new(
            "Issues",
            icon::ISSUE,
            format!("{code}/issues"),
        ));
        tabs.push(chrome::Tab::new(
            "Pull requests",
            icon::PULL,
            format!("{code}/pulls"),
        ));
    }
    let as_viewer = viewer
        .as_ref()
        .map(|viewer| format!("?as={}", chrome::npub(viewer)))
        .unwrap_or_default();
    for each in Tab::ALL {
        let href = if each == Tab::Maker {
            format!("{base}{as_viewer}")
        } else {
            format!("{base}/{}{as_viewer}", each.slug())
        };
        tabs.push(
            chrome::Tab::new(each.label(), each.icon(), href)
                .current(each == tab)
                .count(counts(each)),
        );
    }
    body.push_str(&chrome::tabs("Repository", &tabs));
    body.push_str("<div class=\"split\"><div class=\"main\">");
    match tab {
        Tab::Maker => body.push_str(&posts(
            &view,
            &listed,
            true,
            "Only the owner and the maintainers the owner named: launches, devlogs and notes.",
            "The makers have not posted about this repo yet.",
        )),
        Tab::Talk => body.push_str(&posts(
            &view,
            &listed,
            false,
            &format!(
                "Everyone else: notes that tag this repo, comments on it (NIP-22), threads and \
                 highlights. {} {}, {} {}.",
                sections.talkers(),
                plural(sections.talkers(), "person", "people"),
                listed.len(),
                plural(listed.len(), "post", "posts"),
            ),
            "Nobody has talked about this repo yet.",
        )),
        Tab::Stars => body.push_str(&people_grid(
            &view,
            people,
            &format!(
                "{} {} starred this repo: a <code>+</code> reaction on its address, each a paid write.",
                people.len(),
                plural(people.len(), "person", "people")
            ),
            "starred",
            "No one has starred this repo yet.",
        )),
        Tab::Followers => body.push_str(&people_grid(
            &view,
            people,
            &format!(
                "{} {} this repo: it is in their git repositories list (kind 10018).",
                people.len(),
                plural(people.len(), "person follows", "people follow")
            ),
            "listed it",
            "No one follows this repo yet.",
        )),
        Tab::Forks => body.push_str(&lineage::tab(
            &lineage,
            &card,
            view.demo_url(&repo).as_deref(),
            &lineage::Draw {
                links: &links,
                names: profiles.names(),
                gateway: pages.gateway(),
            },
        )),
        Tab::Writing => body.push_str(&writing(&view, &repo, &listed)),
        Tab::Media => body.push_str(&media_grid(&view, &listed)),
        Tab::Snippets => body.push_str(&snippets(&view, &listed)),
    }
    body.push_str("</div>");
    let mut before = String::new();
    if tab == Tab::Forks {
        before.push_str(&lineage::remix_card(
            &lineage,
            &card,
            &choices,
            &handler_profiles,
            &links,
        ));
        before.push_str(&lineage::glance(&lineage, forks));
    }
    before.push_str(&handlers::open_in_card(
        &choices,
        &handler_profiles,
        &repo,
        links.relay_host(),
        viewer.is_some(),
    ));
    let mut after = relay_ui::stored!(crate::rooms::repo_room_box(pages, &card).await);
    after.push_str(&extras);
    after.push_str(&crate::tips::received_card(&relay_ui::stored!(
        crate::tips::totals(
            store,
            repo.owner(),
            &crate::tips::Subject::Address(repo.coordinate()),
        )
        .await
    )));
    after.push_str(&crate::tips::split_card(
        card.announcement(),
        profiles.names(),
        "the owner",
    ));
    body.push_str(&sidebar(&view, &card, &before, &after));
    body.push_str("</div>");
    let here = if tab == Tab::Maker {
        base.clone()
    } else {
        format!("{base}/{}", tab.slug())
    };
    html_with(
        pages,
        (crate::Nav::Repos, StatusCode::OK),
        &format!("{} · {}", card.name(), tab.label()),
        viewer.as_ref(),
        &body,
        &card.meta(&links, here),
    )
}

/// The repo's header: owner / name, the star, follow and fork counts, the
/// live demo, what it was forked from, its description and topics.
fn header(
    view: &View<'_>,
    card: &RepoCard,
    stars: usize,
    followers: usize,
    forks: usize,
) -> String {
    let repo = card.address();
    let base = view
        .links
        .social_path(repo)
        .unwrap_or_else(|| format!("{PREFIX}/r/{}", repo.path_segments()));
    let mut actions = format!(
        "<span class=\"actions\"><a class=\"btn\" href=\"{0}/stars\">{1}Stars<span class=\"count\">{stars}</span></a>\
         <a class=\"btn\" href=\"{0}/followers\">{2}Followers<span class=\"count\">{followers}</span></a>\
         <a class=\"btn\" href=\"{0}/forks\">{3}Forks<span class=\"count\">{forks}</span></a>",
        escape(&base),
        svg(icon::STAR, "icon-sm"),
        svg(icon::EYE, "icon-sm"),
        svg(icon::FORK, "icon-sm"),
    );
    if let Some(url) = view.demo_url(repo) {
        actions.push_str(&card::demo_button(&url, "btn-success"));
    }
    if let Some(url) = view.website_url(repo) {
        actions.push_str(&card::website_button(&url, ""));
    }
    actions.push_str("</span>");
    let mut out = chrome::repo_title(
        &chrome::person(view.links.apps(), card.profiles().names(), repo.owner()),
        card.name(),
        &base,
        &actions,
    );
    if let Some(title) = card.fork_title() {
        out.push_str(&format!(
            "<p class=\"forked-from\">{}Forked from <a href=\"{}/forks\">{}</a></p>",
            svg(icon::FORK, "icon-sm"),
            escape(&base),
            escape(&title)
        ));
    }
    if let Some(description) = card.description() {
        out.push_str(&format!(
            "<p class=\"repo-desc\">{}</p>",
            escape(description)
        ));
    }
    let topics = topics(card.announcement());
    if !topics.is_empty() {
        out.push_str("<div class=\"chips\">");
        for topic in topics {
            out.push_str(&view.links.topic_chip(topic));
        }
        out.push_str("</div>");
    }
    out
}

/// A tab's posts, under a line that says what the tab holds.
fn posts(view: &View<'_>, events: &[&Event], maker: bool, note: &str, empty: &str) -> String {
    let mut out = format!("<p class=\"muted small\">{note}</p>");
    if events.is_empty() {
        out.push_str(&format!(
            "<div class=\"box\"><div class=\"empty\">{empty}</div></div>"
        ));
        return out;
    }
    out.push_str("<div class=\"feed\">");
    for event in events {
        out.push_str(&post::repo_post(view, event, maker));
    }
    out.push_str("</div>");
    out
}

/// People, each linking to their profile.
fn people_grid(
    view: &View<'_>,
    people: &[(PublicKey, Timestamp)],
    note: &str,
    verb: &str,
    empty: &str,
) -> String {
    let mut out = format!("<p class=\"muted small\">{note}</p>");
    if people.is_empty() {
        out.push_str(&format!(
            "<div class=\"box\"><div class=\"empty\">{empty}</div></div>"
        ));
        return out;
    }
    out.push_str("<div class=\"people\">");
    for (key, at) in people {
        out.push_str(&format!(
            "<a class=\"person\" href=\"{}\">{}<span class=\"who\">{}\
             <span class=\"muted small\">{verb} {}</span></span></a>",
            chrome::profile_path(key),
            relay_ui::chrome::picture_avatar(key, false),
            name(view.names, key),
            ago(*at),
        ));
    }
    out.push_str("</div>");
    out
}

/// Pictures and videos, each with who posted it.
fn media_grid(view: &View<'_>, events: &[&Event]) -> String {
    let mut figures = String::new();
    for event in events {
        for item in media::imeta(event) {
            figures.push_str(&format!(
                "<figure>{}<figcaption>{} &middot; <a class=\"muted\" href=\"{}\">{}</a></figcaption></figure>",
                item.html(""),
                chrome::person(view.links.apps(), view.names, &event.pubkey),
                escape(&post::event_path(event)),
                first_tag_value(event, "title")
                    .map(escape)
                    .unwrap_or_else(|| crate::kinds::label(event.kind.as_u16()).to_owned()),
            ));
        }
    }
    let mut out = String::from(
        "<p class=\"muted small\">Pictures and videos (kinds 20, 21 and 22) that tag this repo. \
         Your browser loads them from where their posts say; this relay does not.</p>",
    );
    if figures.is_empty() {
        out.push_str("<div class=\"box\"><div class=\"empty\">No media yet.</div></div>");
    } else {
        out.push_str(&format!("<div class=\"media-grid\">{figures}</div>"));
    }
    out
}

/// Code snippets (NIP-C0), as text.
fn snippets(view: &View<'_>, events: &[&Event]) -> String {
    let mut out = String::from(
        "<p class=\"muted small\">Code snippets (kind 1337) that tag this repo or name it in their \
         <code>repo</code> tag.</p>",
    );
    if events.is_empty() {
        out.push_str("<div class=\"box\"><div class=\"empty\">No snippets yet.</div></div>");
        return out;
    }
    for event in events {
        out.push_str(&crate::snippet::card(view, event));
    }
    out
}

/// Articles (NIP-23) that tag this repo, by anyone, the maker's marked:
/// each links to the article reader.
fn writing(view: &View<'_>, repo: &RepoAddress, events: &[&Event]) -> String {
    let mut out = String::from(
        "<p class=\"muted small\">Articles (kind 30023) that tag this repo: the makers' devlogs \
         and everyone else's write-ups.</p>",
    );
    if events.is_empty() {
        out.push_str(
            "<div class=\"box\"><div class=\"empty\">No one has written about this repo yet.</div></div>",
        );
        return out;
    }
    out.push_str("<div class=\"feed\">");
    for event in events {
        out.push_str(&post::repo_post(
            view,
            event,
            view.is_maker(repo, &event.pubkey),
        ));
    }
    out.push_str("</div>");
    out
}

/// The sidebar: what the repo is and its live demo, where to clone it, the
/// tab's own cards and the apps to open it in (`before`), who keeps it, then
/// its room, releases, bounties and tips (`after`), and how to star or follow
/// it from a client.
fn sidebar(view: &View<'_>, card: &RepoCard, before: &str, after: &str) -> String {
    let repo = card.address();
    let mut out = String::from("<aside class=\"sidebar\"><div><h2>About</h2>");
    match card.description() {
        Some(description) => out.push_str(&format!("<p>{}</p>", escape(description))),
        None => out.push_str("<p class=\"muted\"><em>No description provided.</em></p>"),
    }
    if let Some(url) = view.demo_url(repo) {
        out.push_str(&format!(
            "<p class=\"demo-link\">{}<a class=\"truncate\" href=\"{1}\" rel=\"noopener noreferrer\" data-demo>{1}</a></p>",
            svg(icon::PLAY, "icon-sm"),
            escape(&url)
        ));
    }
    if let Some(url) = view.website_url(repo) {
        out.push_str(&format!(
            "<p class=\"demo-link\">{}<a class=\"truncate\" href=\"{1}\" rel=\"nofollow noopener noreferrer\" data-website>{1}</a></p>",
            svg(icon::LINK, "icon-sm"),
            escape(&url)
        ));
    }
    let web: Vec<&String> = first_tag_values(card.announcement(), "web")
        .iter()
        .filter(|url| url.starts_with("https://") || url.starts_with("http://"))
        .collect();
    if !web.is_empty() {
        out.push_str("<ul class=\"facts\">");
        for url in web {
            out.push_str(&format!(
                "<li>{}<a class=\"truncate\" href=\"{1}\" rel=\"nofollow noopener noreferrer\">{1}</a></li>",
                svg(icon::LINK, ""),
                escape(url)
            ));
        }
        out.push_str("</ul>");
    }
    if let Some((at, branch)) = card.last_move() {
        out.push_str(&format!(
            "<p class=\"muted small\">{}{} moved {}</p>",
            svg(icon::BRANCH, "icon-sm"),
            escape(branch),
            ago(at)
        ));
    }
    out.push_str("</div><div class=\"side-card\"><h2>Clone</h2>");
    for (url, claimed) in clone_urls(
        repo,
        view.links.relay_host(),
        card.profiles().nip05(repo.owner()),
    ) {
        out.push_str(&format!(
            "<code class=\"copy-field\">git clone {}</code>",
            escape(&url)
        ));
        if claimed {
            out.push_str("<p class=\"muted small\">The NIP-05 name is the owner's claim; this relay has not checked it.</p>");
        }
    }
    out.push_str("</div>");
    out.push_str(before);
    out.push_str("<div><h3>Maintainers</h3><ul>");
    for key in card.authorized() {
        out.push_str(&format!(
            "<li>{} {}</li>",
            relay_ui::chrome::person_picture_avatar(key, true),
            chrome::person(view.links.apps(), card.profiles().names(), key)
        ));
    }
    out.push_str("</ul></div>");
    out.push_str(after);
    out.push_str(&format!(
        "<div class=\"side-card\"><h2>Star or follow</h2><p class=\"muted small\">\
         This page writes nothing. From a Nostr client, a star is a kind 7 with content <code>+</code> \
         and the tags <code>a</code> <code>{0}</code> and <code>k</code> <code>30617</code>; a follow \
         adds <code>a</code> <code>{0}</code> to your kind 10018 list. Each is one paid write.</p></div></aside>",
        escape(&repo.coordinate())
    ));
    out
}

#[cfg(test)]
mod tests {
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use nostr::key::Keys;

    use super::*;

    fn signed(keys: &Keys, kind: u16, at: u64, tags: &[&[&str]]) -> Event {
        EventBuilder::new(Kind::from(kind), "")
            .tags(tags.iter().map(|parts| Tag::parse(parts.to_vec()).unwrap()))
            .custom_created_at(Timestamp::from(at))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn the_maker_is_kept_apart_from_the_crowd() {
        let maker = Keys::generate();
        let fan = Keys::generate();
        let events = vec![
            signed(&maker, NOTE, 1, &[]),
            signed(&fan, NOTE, 2, &[]),
            signed(&fan, COMMENT, 3, &[]),
            signed(&fan, NOTE, 4, &[]),
            signed(&maker, ARTICLE, 5, &[]),
            signed(&fan, ARTICLE, 6, &[]),
            signed(&fan, PICTURE, 7, &[]),
            signed(&maker, SNIPPET, 8, &[]),
            signed(&fan, GENERIC_REPOST, 9, &[]),
        ];
        let split = sections(events, |key| *key == maker.public_key());
        assert_eq!(split.maker.len(), 2);
        assert_eq!(split.maker[0].kind, Kind::from(ARTICLE), "newest first");
        assert_eq!(split.talk.len(), 3);
        assert_eq!(split.talkers(), 1, "one person, three posts");
        assert_eq!(
            split.writing.len(),
            2,
            "every article, the maker's and a fan's"
        );
        assert_eq!(split.media.len(), 1);
        assert_eq!(split.snippets.len(), 1);
    }

    #[test]
    fn a_snippet_names_its_repo_in_any_spelling() {
        let owner = Keys::generate();
        let repo = RepoAddress::new(owner.public_key(), "r").unwrap();
        let tagged = |value: &str| signed(&owner, SNIPPET, 1, &[&["repo", value]]);
        assert!(snippet_names(&tagged(&repo.coordinate()), &repo, None));
        assert!(snippet_names(
            &tagged(&format!(
                "nostr://{}/relay.test/r",
                chrome::npub(&owner.public_key())
            )),
            &repo,
            None
        ));
        assert!(!snippet_names(
            &tagged("https://github.com/x/r"),
            &repo,
            None
        ));
    }

    #[test]
    fn a_tab_is_its_path_segment() {
        for tab in Tab::ALL {
            if tab != Tab::Maker {
                assert_eq!(Tab::from_slug(tab.slug()), Some(tab));
            }
        }
        assert_eq!(Tab::from_slug(""), None);
        assert_eq!(Tab::from_slug("forks"), Some(Tab::Forks));
        assert_eq!(Tab::from_slug("lineage"), None);
    }
}
