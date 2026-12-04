//! The NIP-34 (git) app UI, mounted at `/repo` (#276), in rig-web's look
//! (`markup`, and `relay_ui`'s stylesheet).
//!
//! Server-rendered pages over this relay's repository events, with no
//! JavaScript: the list of repositories, the redirects from an `naddr` or an
//! event id to the canonical `/repo/<npub>/<d-tag>`, and a repository's
//! issues and patches/PRs with their threads and honoured status
//! ([`threads`]). The list also loads the browser half (`ui-nip34-web`, built
//! by `cargo xtask ui-assets`) from `/repo/assets/` when the relay has its
//! assets. A repository's home, like rig-web's, lists its files and README
//! beside its About sidebar, so it is a git page too: the home, tree, blob
//! and commit pages (`git`) are layouts the browser half fills in, and the
//! relay never fetches a git object. A blob page also loads the highlighter
//! (`ui-highlight-web`, #287), its own module, which no other page names.
//! A repository's Releases tab ([`releases`], #385) lists the permanent
//! copies its maintainer made; the browser half downloads their files.
//! While `/compute` is on, a repository also has an Environments tab, whose
//! body `ui-compute` draws ([`Environments`], #337).

pub mod card;
pub mod engagement;
mod git;
pub mod lineage;
mod markup;
mod og;
pub mod release;
mod releases;
pub mod repo;
mod search;
mod threads;

pub use git::{CONTENT_SECURITY_POLICY_VALUE as GIT_CONTENT_SECURITY_POLICY_VALUE, Defaults};
pub use threads::{STATUS_KINDS, is_applied};

use std::collections::HashMap;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

use axum::Router;
use axum::extract::{Path, RawQuery, State};
use axum::http::{StatusCode, header};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::get;
use nostr::event::{Event, EventId, Kind};
use nostr::filter::Filter;
use nostr::key::PublicKey;
use nostr::nips::nip19::{FromBech32, Nip19Coordinate};
use relay_ui::chrome::{
    App, Apps, Profiles, escape, names, npub, param, percent_encode, person, person_avatar,
    shown_name,
};
use relay_ui::meta::Preview;
use relay_ui::{AppUi, Assets, ReadOnlyStore, StoreError};
use ui_preview::Previews;

use search::Sort;

use markup::{Tab, ago, icon, ref_menu, repo_header, svg};
use relay_ui::reading::{d_tag, first_tag_value, first_tag_values, newest, supersedes};
use repo::{
    ANNOUNCEMENT, RepoAddress, STATE, authorized_authors, head_branch, honoured_state,
    owner_announcement, refs, repo_name,
};

/// The mount prefix.
pub const PREFIX: &str = "/repo";

/// The most announcements the list reads.
const LIST_LIMIT: usize = 500;

/// The most topics the search offers as filters.
const TOPIC_LIMIT: usize = 12;
/// The most topics one result shows.
const ROW_TOPIC_LIMIT: usize = 5;

/// The manifest's name for the list page's script.
const SCRIPT: &str = "ui-nip34-web.js";
/// The manifest's name for the blob page's highlighter (#287).
const HIGHLIGHT_SCRIPT: &str = "ui-highlight-web.js";

/// What the list says when there are no assets to browse with.
pub const UNAVAILABLE: &str = "git browsing unavailable";

/// What draws the Environments tab's body: given the repository and the keys
/// its announcement authorizes (ADR 0002), the HTML of the environments they
/// signed. `ui-compute` supplies it, since it owns the Deployment.
pub type Environments = Arc<
    dyn Fn(
            RepoAddress,
            Vec<PublicKey>,
        ) -> Pin<Box<dyn Future<Output = Result<String, StoreError>> + Send>>
        + Send
        + Sync,
>;

/// What the pages read: the store, and the built assets if the relay has them.
#[derive(Clone)]
struct Pages {
    store: ReadOnlyStore,
    assets: Option<Assets>,
    defaults: Defaults,
    apps: Apps,
    environments: Option<Environments>,
    /// Link preview cards drawn so far ([`og`]).
    previews: Previews,
}

/// The app UI over `store`, with the built `assets` if the relay has them,
/// the operator's `defaults` for where a browser looks for git objects, and
/// the `apps` the relay serves (for the site bar and the links to `/social`),
/// and the `environments` tab's body when `/compute` is on.
pub fn app(
    store: ReadOnlyStore,
    assets: Option<Assets>,
    defaults: Defaults,
    apps: Apps,
    environments: Option<Environments>,
) -> AppUi {
    let router = Router::new()
        .route(PREFIX, get(list))
        .route(&format!("{PREFIX}/assets/{{name}}"), get(asset))
        .route("/repo/og/site.png", get(og::site))
        .route("/repo/og/{npub}/{file}", get(og::repo))
        .route("/repo/{target}", get(redirect))
        .route("/repo/{npub}/{d}", get(home))
        .route("/repo/{npub}/{d}/tree/{*rest}", get(git::tree))
        .route("/repo/{npub}/{d}/blob/{*rest}", get(git::blob))
        .route("/repo/{npub}/{d}/commits", get(git::commits_default))
        .route("/repo/{npub}/{d}/commits/{*rest}", get(git::commits))
        .route("/repo/{npub}/{d}/commit/{id}", get(git::commit))
        .route("/repo/{npub}/{d}/issues", get(threads::issues))
        .route("/repo/{npub}/{d}/issues/{id}", get(threads::issue))
        .route("/repo/{npub}/{d}/pulls", get(threads::pulls))
        .route("/repo/{npub}/{d}/pulls/{id}", get(threads::pull))
        .route("/repo/{npub}/{d}/releases", get(releases::page))
        .route("/repo/{npub}/{d}/environments", get(environments_page))
        .fallback(fallback)
        .with_state(Pages {
            store,
            assets,
            defaults,
            apps,
            environments,
            previews: Previews::new(),
        });
    AppUi::new(PREFIX, router)
}

/// `/repo/<npub>/<d>/environments`: where the repository runs, according to
/// its owner and maintainers. Present only while `/compute` is on.
async fn environments_page(
    State(pages): State<Pages>,
    Path((npub, d)): Path<(String, String)>,
) -> Response {
    let (Some(draw), true) = (&pages.environments, pages.apps.serves(App::Compute)) else {
        return not_found(&pages.apps);
    };
    let Some((owner, announcement)) =
        relay_ui::stored!(resolve_repo(&pages.store, &npub, &d).await)
    else {
        return not_found(&pages.apps);
    };
    let Some(address) = RepoAddress::new(owner, &d) else {
        return not_found(&pages.apps);
    };
    let names = relay_ui::stored!(names(&pages.store, &lineage::named_keys(&announcement)).await);
    let mut body = repo_header(
        &pages.apps,
        &owner,
        &d,
        &announcement,
        &names,
        Tab::Environments,
    );
    body.push_str(&relay_ui::stored!(
        draw(address, authorized_authors(&announcement)).await
    ));
    let preview = repo_preview(
        &pages.apps,
        pages.defaults.relay_host.clone(),
        &announcement,
        &names,
        Some("Environments"),
        format!("{}/environments", repo_path(&owner, &d)),
    );
    html_with(&pages.apps, StatusCode::OK, "Environments", &body, &preview)
}

async fn asset(State(pages): State<Pages>, Path(name): Path<String>) -> Response {
    if name == relay_ui::stylesheet_name() {
        return relay_ui::stylesheet_response();
    }
    match pages.assets {
        Some(assets) => assets.respond(&name),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// A link target is only followed if it is `http(s)`.
fn link(url: &str) -> String {
    if url.starts_with("https://") || url.starts_with("http://") {
        format!(
            "<a class=\"truncate\" href=\"{0}\" rel=\"nofollow\">{0}</a>",
            escape(url)
        )
    } else {
        format!("<code>{}</code>", escape(url))
    }
}

fn repo_path(owner: &PublicKey, d: &str) -> String {
    format!("{PREFIX}/{}/{}", npub(owner), percent_encode(d))
}

fn html(apps: &Apps, status: StatusCode, title: &str, body: &str) -> Response {
    (status, Html(markup::page(apps, title, body))).into_response()
}

/// [`html`], with what the page tells a link unfurler.
fn html_with(
    apps: &Apps,
    status: StatusCode,
    title: &str,
    body: &str,
    preview: &Preview,
) -> Response {
    (status, Html(markup::page_with(apps, title, body, preview))).into_response()
}

/// What a page of a repo tells a link unfurler: `owner / name`, after what
/// `page` adds when it is a page within the repo, the repo's description,
/// and the repo's preview image.
fn repo_preview(
    apps: &Apps,
    relay_host: Option<String>,
    announcement: &Event,
    names: &HashMap<PublicKey, String>,
    page: Option<&str>,
    path: String,
) -> Preview {
    let owner = announcement.pubkey;
    let Some(address) = RepoAddress::new(owner, d_tag(announcement)) else {
        return Preview::default();
    };
    let repo = format!(
        "{} / {}",
        shown_name(names, &owner),
        repo_name(announcement)
    );
    let description = first_tag_value(announcement, "description")
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| format!("{repo}: a repository on TOON."));
    let title = match page {
        Some(page) => format!("{page} · {repo}"),
        None => repo,
    };
    Preview::new(title.clone(), description).at(path).image(
        card::Links::new(apps.clone(), relay_host).preview_image(&address),
        title,
    )
}

async fn fallback(State(pages): State<Pages>) -> Response {
    not_found(&pages.apps)
}

fn not_found(apps: &Apps) -> Response {
    html(
        apps,
        StatusCode::NOT_FOUND,
        "Not found",
        "<div class=\"box\"><div class=\"empty\"><h2>Not found</h2>\
         <p>Nothing on this relay lives at this address.</p>\
         <p><a href=\"/repo\">All repositories</a></p></div></div>",
    )
}

/// The newest announcement for each `(pubkey, d)`.
fn latest_announcements(events: &[Event]) -> Vec<&Event> {
    let mut by_address: HashMap<(PublicKey, &str), &Event> = HashMap::new();
    for event in events.iter().filter(|e| e.kind == Kind::from(ANNOUNCEMENT)) {
        let held = by_address
            .entry((event.pubkey, d_tag(event)))
            .or_insert(event);
        if supersedes(event, held) {
            *held = event;
        }
    }
    let mut latest: Vec<&Event> = by_address.into_values().collect();
    latest.sort_by(|a, b| (d_tag(a), a.pubkey.to_hex()).cmp(&(d_tag(b), b.pubkey.to_hex())));
    latest
}

/// What a visitor asked the list for.
struct Asked {
    query: String,
    topic: Option<String>,
    sort: Sort,
    sort_named: bool,
}

impl Asked {
    /// The list's address with this query and topic, and `sort` if named.
    fn path(&self, topic: Option<&str>, sort: Option<&str>) -> String {
        let query = self.query.trim();
        let pairs: Vec<String> = [("q", Some(query)), ("topic", topic), ("sort", sort)]
            .into_iter()
            .filter_map(|(name, value)| {
                let value = value.filter(|value| !value.is_empty())?;
                Some(format!("{name}={}", percent_encode(value)))
            })
            .collect();
        if pairs.is_empty() {
            PREFIX.to_owned()
        } else {
            format!("{PREFIX}?{}", pairs.join("&"))
        }
    }
}

/// The search form and the most used topics, the asked one marked.
fn search_hero(asked: &Asked, repos: &[&Event]) -> String {
    let sort = asked.sort_named.then_some(match asked.sort {
        Sort::Updated => "updated",
        Sort::Name => "name",
        Sort::Best => "best",
    });
    let mut topics = String::new();
    for (topic, count) in search::top_topics(repos, TOPIC_LIMIT) {
        let on = asked.topic.as_deref() == Some(topic.as_str());
        topics.push_str(&format!(
            "<a class=\"chip chip-topic{}\" href=\"{}\"{}>{} <span class=\"count\">{count}</span></a>",
            if on { " on" } else { "" },
            escape(&asked.path((!on).then_some(topic.as_str()), sort)),
            if on { " aria-current=\"true\"" } else { "" },
            escape(&topic),
        ));
    }
    if !topics.is_empty() {
        topics = format!(
            "<div class=\"chips search-topics\" aria-label=\"Filter by topic\">{topics}</div>"
        );
    }
    let hidden = asked
        .topic
        .as_deref()
        .map(|topic| {
            format!(
                "<input type=\"hidden\" name=\"topic\" value=\"{}\">",
                escape(topic)
            )
        })
        .unwrap_or_default();
    format!(
        "<section class=\"search-hero\"><h1>Repositories</h1>\
         <p>Git repositories published to this relay as Nostr events.</p>\
         <form class=\"search-box\" role=\"search\" method=\"get\" action=\"{PREFIX}\">\
         <div class=\"search-field\">{}<input class=\"input\" type=\"search\" name=\"q\" value=\"{}\" \
         placeholder=\"Search by name, topic, owner or npub\" aria-label=\"Search repositories\" \
         autocomplete=\"off\"></div>{hidden}<button class=\"btn\" type=\"submit\">Search</button></form>{topics}</section>",
        svg(icon::SEARCH, ""),
        escape(&asked.query),
    )
}

/// The order links over the results; best match only when there is a query.
fn sort_links(asked: &Asked, searching: bool) -> String {
    let mut out = String::from("<nav class=\"seg-group\" aria-label=\"Sort\">");
    for (sort, slug, label) in [
        (Sort::Best, "best", "Best match"),
        (Sort::Updated, "updated", "Recently updated"),
        (Sort::Name, "name", "Name"),
    ] {
        if sort == Sort::Best && !searching {
            continue;
        }
        let here = sort == asked.sort;
        out.push_str(&format!(
            "<a class=\"seg{}\" href=\"{}\"{}>{label}</a>",
            if here { " on" } else { "" },
            escape(&asked.path(asked.topic.as_deref(), Some(slug))),
            if here { " aria-current=\"true\"" } else { "" },
        ));
    }
    out.push_str("</nav>");
    out
}

/// One repository in the results, its matches marked.
fn result_row(
    repo: &Event,
    asked: &Asked,
    words: &[String],
    apps: &Apps,
    names: &HashMap<PublicKey, String>,
) -> String {
    let mut out = format!(
        "<li class=\"repo-row\">{}<div class=\"repo-row-main\"><div class=\"title\"><a href=\"{}\">{}</a>\
         <span class=\"pill\">Public</span></div>",
        person_avatar(apps, &repo.pubkey, false),
        escape(&repo_path(&repo.pubkey, d_tag(repo))),
        search::highlight(repo_name(repo), words),
    );
    if let Some(description) = first_tag_value(repo, "description")
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        out.push_str(&format!("<p>{}</p>", search::highlight(description, words)));
    }
    let topics = search::topics(repo);
    if !topics.is_empty() {
        out.push_str("<div class=\"chips\">");
        for topic in topics.iter().take(ROW_TOPIC_LIMIT) {
            out.push_str(&format!(
                "<a class=\"chip chip-topic\" href=\"{}\">{}</a>",
                escape(&asked.path(Some(topic), None)),
                escape(topic),
            ));
        }
        out.push_str("</div>");
    }
    out.push_str(&format!(
        "<div class=\"meta\">{}<span>Updated {}</span></div></div></li>",
        person(apps, names, &repo.pubkey),
        ago(repo.created_at),
    ));
    out
}

async fn list(
    State(Pages {
        store,
        assets,
        apps,
        ..
    }): State<Pages>,
    RawQuery(raw): RawQuery,
) -> Response {
    let query = param(raw.as_deref(), "q").unwrap_or_default();
    // A pasted repo address goes straight to the repo.
    let pasted = query.trim();
    let pasted = pasted.strip_prefix("nostr:").unwrap_or(pasted);
    if let Ok(address) = Nip19Coordinate::from_bech32(pasted)
        && address.kind == Kind::from(ANNOUNCEMENT)
    {
        return moved(&repo_path(&address.public_key, &address.identifier));
    }
    let words = search::words(&query);
    let searching = !words.is_empty();
    let sort_name = param(raw.as_deref(), "sort");
    let asked = Asked {
        topic: param(raw.as_deref(), "topic")
            .map(|topic| topic.trim().to_lowercase())
            .filter(|topic| !topic.is_empty()),
        sort: Sort::asked(sort_name.as_deref(), searching),
        sort_named: sort_name.is_some(),
        query,
    };
    let events = relay_ui::stored!(
        store
            .query(
                Filter::new()
                    .kind(Kind::from(ANNOUNCEMENT))
                    .limit(LIST_LIMIT),
            )
            .await
    );
    let repos = latest_announcements(&events);
    let owners: Vec<PublicKey> = repos.iter().map(|repo| repo.pubkey).collect();
    let names = relay_ui::stored!(names(&store, &owners).await);
    let found = search::find(&repos, &names, &words, asked.topic.as_deref(), asked.sort);
    let mut body = search_hero(&asked, &repos);
    if repos.is_empty() {
        body.push_str(
            "<div class=\"box\"><div class=\"empty\">No repositories on this relay.</div></div>",
        );
    } else if found.is_empty() {
        body.push_str(&format!(
            "<div class=\"box\"><div class=\"empty search-empty\"><h2>No repositories match “{}”</h2>\
             <p>Try fewer words, a topic, or the owner's npub. Search covers repositories on this \
             relay only.</p><p><a href=\"{PREFIX}\">See all {} repositories</a></p></div></div>",
            escape(asked.query.trim()),
            repos.len(),
        ));
    } else {
        let noun = if found.len() == 1 {
            "repository"
        } else {
            "repositories"
        };
        let mut heading = format!("{} {noun}", found.len());
        if searching {
            heading.push_str(&format!(" for “{}”", escape(asked.query.trim())));
        }
        if let Some(topic) = &asked.topic {
            heading.push_str(&format!(" in {}", escape(topic)));
        }
        if searching || asked.topic.is_some() {
            heading.push_str(&format!(" <a class=\"small\" href=\"{PREFIX}\">Clear</a>"));
        }
        body.push_str(&format!(
            "<div class=\"box\"><div class=\"box-header results-head\">\
             <div class=\"strong\">{heading}</div>{}</div><ul class=\"rows\">",
            sort_links(&asked, searching),
        ));
        for repo in found {
            body.push_str(&result_row(repo, &asked, &words, &apps, &names));
        }
        body.push_str("</ul></div>");
    }
    match assets.and_then(|assets| assets.url(PREFIX, SCRIPT)) {
        Some(script) => body.push_str(&format!(
            "<script type=\"module\" src=\"{}\"></script>",
            escape(&script)
        )),
        None => body.push_str(&format!("<p class=\"muted small\">{UNAVAILABLE}</p>")),
    }
    html(&apps, StatusCode::OK, "Repositories", &body)
}

/// The repo at `/repo/<npub>/<d>`: its owner and the owner's latest
/// announcement, or none.
async fn resolve_repo(
    store: &ReadOnlyStore,
    npub: &str,
    d: &str,
) -> Result<Option<(PublicKey, Event)>, StoreError> {
    let Ok(owner) = PublicKey::from_bech32(npub) else {
        return Ok(None);
    };
    let announcements = store
        .query(
            Filter::new()
                .kind(Kind::from(ANNOUNCEMENT))
                .author(owner)
                .identifier(d),
        )
        .await?;
    Ok(owner_announcement(&owner, d, &announcements)
        .map(|announcement| (owner, announcement.clone())))
}

async fn home(
    State(Pages {
        store,
        assets,
        defaults,
        apps,
        ..
    }): State<Pages>,
    Path((owner, d)): Path<(String, String)>,
) -> Response {
    let Some((owner, announcement)) = relay_ui::stored!(resolve_repo(&store, &owner, &d).await)
    else {
        return not_found(&apps);
    };
    let announcement = &announcement;
    let authors = authorized_authors(announcement);
    let states = relay_ui::stored!(
        store
            .query(
                Filter::new()
                    .kind(Kind::from(STATE))
                    .authors(authors.clone())
                    .identifier(d.clone()),
            )
            .await
    );
    let state = honoured_state(announcement, &states);
    let names = relay_ui::stored!(names(&store, &lineage::named_keys(announcement)).await);
    let base = repo_path(&owner, &d);

    let mut body = repo_header(&apps, &owner, &d, announcement, &names, Tab::Code);
    body.push_str("<div class=\"split\"><div class=\"main\"><div class=\"toolbar\">");
    let default_branch = state.map(head_branch);
    match (state, &default_branch) {
        (Some(state), Some(branch)) => body.push_str(&ref_menu(&base, "tree", branch, state)),
        _ => body.push_str("<span></span>"),
    }
    let nip05 = relay_ui::stored!(Profiles::load(&store, &[owner]).await);
    let nostr_urls = RepoAddress::new(owner, &d)
        .map(|address| {
            card::clone_urls(
                &address,
                defaults.relay_host.as_deref(),
                nip05.nip05(&owner),
            )
        })
        .unwrap_or_default();
    body.push_str(&clone_menu(announcement, &nostr_urls));
    body.push_str("</div>");
    let mut csp = false;
    match (state, &default_branch) {
        (Some(state), Some(branch)) => {
            let segments: Vec<String> = branch.split('/').map(str::to_owned).collect();
            match git::resolve(state, &segments) {
                Some((ref_name, commit, _)) => {
                    body.push_str(&git::mount(
                        assets.as_ref(),
                        git::PageKind::Tree,
                        &base,
                        &ref_name,
                        &commit,
                        &[],
                        0,
                        &git::candidates(announcement, state, &defaults),
                        // The home page is the default branch's, never a tag's.
                        None,
                    ));
                    csp = true;
                }
                None => body.push_str(
                    "<div class=\"box\"><div class=\"empty\">The default branch names no commit.</div></div>",
                ),
            }
        }
        _ => body
            .push_str("<div class=\"box\"><div class=\"empty\">No refs published yet.</div></div>"),
    }
    body.push_str("</div>");
    body.push_str(&about(&apps, &owner, announcement, state, &authors, &names));
    body.push_str("</div>");
    let preview = repo_preview(
        &apps,
        defaults.relay_host.clone(),
        announcement,
        &names,
        None,
        base.clone(),
    );
    let mut response = html_with(
        &apps,
        StatusCode::OK,
        repo_name(announcement),
        &body,
        &preview,
    );
    if csp {
        response.headers_mut().insert(
            header::CONTENT_SECURITY_POLICY,
            axum::http::HeaderValue::from_static(git::CONTENT_SECURITY_POLICY_VALUE),
        );
    }
    response
}

/// The green Code button: the repo's clone URLs, in a panel. A repo that
/// names none is cloned over Nostr, by `nostr_urls` ([`card::clone_urls`]),
/// as `/social` shows it.
fn clone_menu(announcement: &Event, nostr_urls: &[(String, bool)]) -> String {
    let urls = first_tag_values(announcement, "clone");
    let mut out = format!(
        "<details class=\"menu\"><summary class=\"btn btn-success\">{}Code{}</summary>\
         <div class=\"menu-panel right\"><div class=\"menu-title\">Clone</div><div class=\"menu-body\">",
        svg(icon::CODE, "icon-sm"),
        svg(icon::CHEVRON, "icon-sm caret"),
    );
    if urls.is_empty() {
        for (url, claimed) in nostr_urls {
            out.push_str(&format!(
                "<code class=\"copy-field\">git clone {}</code>",
                escape(url)
            ));
            if *claimed {
                out.push_str(
                    "<p class=\"muted small\">The NIP-05 name is the owner's claim; \
                     this relay has not checked it.</p>",
                );
            }
        }
        if nostr_urls.is_empty() {
            out.push_str("<p class=\"muted small\">This repository names no clone URL.</p>");
        }
    }
    for url in urls {
        out.push_str(&format!(
            "<code class=\"copy-field\">git clone {}</code>",
            escape(url)
        ));
    }
    out.push_str(
        "<p class=\"muted small\">Pushing, issues and pull requests are paid writes, \
         sent with a TOON client.</p></div></div></details>",
    );
    out
}

/// The sidebar: what the repo is, its refs, its links and who keeps it.
fn about(
    apps: &Apps,
    owner: &PublicKey,
    announcement: &Event,
    state: Option<&Event>,
    authors: &[PublicKey],
    names: &HashMap<PublicKey, String>,
) -> String {
    let mut out = String::from("<aside class=\"sidebar\"><div><h2>About</h2>");
    match first_tag_value(announcement, "description")
        .map(str::trim)
        .filter(|text| !text.is_empty())
    {
        Some(description) => out.push_str(&format!("<p>{}</p>", escape(description))),
        None => out.push_str("<p class=\"muted\"><em>No description provided.</em></p>"),
    }
    let web = first_tag_values(announcement, "web");
    if !web.is_empty() {
        out.push_str("<ul class=\"facts\">");
        for url in web {
            out.push_str(&format!("<li>{}{}</li>", svg(icon::LINK, ""), link(url)));
        }
        out.push_str("</ul>");
    }
    out.push_str("</div>");
    if let Some(state) = state {
        let held = refs(state);
        let count = |prefix: &str| {
            held.iter()
                .filter(|(name, _)| name.starts_with(prefix))
                .count()
        };
        let (branches, tags) = (count("refs/heads/"), count("refs/tags/"));
        out.push_str(&format!(
            "<ul class=\"facts\"><li>{}<span>{branches} branch{}</span></li>\
             <li>{}<span>{tags} tag{}</span></li></ul>",
            svg(icon::BRANCH, ""),
            if branches == 1 { "" } else { "es" },
            svg(icon::TAG, ""),
            if tags == 1 { "" } else { "s" },
        ));
    }
    out.push_str(&format!(
        "<div><h3>{}</h3><ul>",
        if authors.len() > 1 {
            "Maintainers"
        } else {
            "Owner"
        }
    ));
    for key in std::iter::once(owner).chain(authors.iter().filter(|key| *key != owner)) {
        out.push_str(&format!(
            "<li>{} {}</li>",
            person_avatar(apps, key, true),
            person(apps, names, key)
        ));
    }
    out.push_str("</ul></div></aside>");
    out
}

fn moved(path: &str) -> Response {
    (StatusCode::MOVED_PERMANENTLY, [(header::LOCATION, path)]).into_response()
}

/// `/repo/<naddr>` and `/repo/<event-id>`: a redirect to the repo's canonical
/// path.
async fn redirect(
    State(Pages { store, apps, .. }): State<Pages>,
    Path(target): Path<String>,
) -> Response {
    if let Ok(address) = Nip19Coordinate::from_bech32(&target) {
        if address.kind == Kind::from(ANNOUNCEMENT) {
            return moved(&repo_path(&address.public_key, &address.identifier));
        }
        return not_found(&apps);
    }
    let id = EventId::from_hex(&target).ok().or_else(|| {
        // `nevent` and `note` carry an id too.
        match nostr::nips::nip19::Nip19::from_bech32(&target).ok()? {
            nostr::nips::nip19::Nip19::EventId(id) => Some(id),
            nostr::nips::nip19::Nip19::Event(event) => Some(event.event_id),
            _ => None,
        }
    });
    let Some(id) = id else {
        return not_found(&apps);
    };
    let events = relay_ui::stored!(store.query(Filter::new().id(id)).await);
    let Some(event) = events.iter().find(|event| event.id == id) else {
        return not_found(&apps);
    };
    if event.kind == Kind::from(ANNOUNCEMENT) {
        return moved(&repo_path(&event.pubkey, d_tag(event)));
    }
    // A repo-scoped event names its repo in an `a` tag.
    for tag in event.tags.iter().map(|tag| tag.as_slice()) {
        let [name, address, ..] = tag else { continue };
        if name != "a" {
            continue;
        }
        if let Some(address) = relay_ui::reading::Address::parse(address)
            && address.kind == ANNOUNCEMENT
        {
            return moved(&repo_path(&address.pubkey, &address.d));
        }
    }
    not_found(&apps)
}

#[cfg(test)]
mod tests {
    use nostr::event::{EventBuilder, FinalizeEvent, Tag};
    use nostr::key::Keys;
    use nostr::types::Timestamp;

    use super::*;

    fn tag(parts: &[&str]) -> Tag {
        Tag::parse(
            parts
                .iter()
                .map(|part| (*part).to_owned())
                .collect::<Vec<_>>(),
        )
        .unwrap()
    }

    fn sign(keys: &Keys, kind: u16, at: u64, tags: &[Tag]) -> Event {
        EventBuilder::new(Kind::from(kind), "")
            .tags(tags.to_vec())
            .custom_created_at(Timestamp::from(at))
            .finalize(keys)
            .unwrap()
    }

    #[test]
    fn only_authorized_authors_set_the_refs() {
        let owner = Keys::generate();
        let maintainer = Keys::generate();
        let stranger = Keys::generate();
        let announcement = sign(
            &owner,
            ANNOUNCEMENT,
            1,
            &[
                tag(&["d", "r"]),
                tag(&["maintainers", &maintainer.public_key().to_hex()]),
            ],
        );
        let state = |keys: &Keys, at| sign(keys, STATE, at, &[tag(&["d", "r"])]);
        let owners = state(&owner, 10);
        let maintainers = state(&maintainer, 20);
        let strangers = state(&stranger, 30);
        let states = [owners.clone(), maintainers.clone(), strangers];
        assert_eq!(
            honoured_state(&announcement, &states).unwrap().id,
            maintainers.id
        );
        assert_eq!(
            honoured_state(&announcement, &states[..1]).unwrap().id,
            owners.id
        );
        assert!(honoured_state(&announcement, &states[2..]).is_none());
    }

    #[test]
    fn a_tie_goes_to_the_lowest_event_id() {
        let owner = Keys::generate();
        let announcement = sign(&owner, ANNOUNCEMENT, 1, &[tag(&["d", "r"])]);
        let a = sign(&owner, STATE, 5, &[tag(&["d", "r"]), tag(&["x", "1"])]);
        let b = sign(&owner, STATE, 5, &[tag(&["d", "r"]), tag(&["x", "2"])]);
        let lowest = if a.id < b.id { a.id } else { b.id };
        for states in [[a.clone(), b.clone()], [b, a]] {
            assert_eq!(honoured_state(&announcement, &states).unwrap().id, lowest);
        }
    }

    #[test]
    fn markup_in_a_tag_is_escaped() {
        assert_eq!(escape("<script>\"&'"), "&lt;script&gt;&quot;&amp;&#39;");
    }
}
