# The Releases tab lets the browser download from gateways

**Status:** Accepted (2026-12-04, #385). Supersedes rule 6 of [ADR 0005](0005-social-pages-load-https-media.md) for one `/repo` event page, the Releases tab. Built by `crates/ui-nip34/src/releases.rs`.

**Scope:** relay architecture — internal to this codebase. See the [ADR index](README.md).

**Falsifier:** a Releases tab whose `Content-Security-Policy` allows anything beyond `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:`; a Releases tab that sends that policy when it carries no script; another `/repo` event page that sends it; a file saved before its sha256 matched the signed one; or the relay making an outbound request for a release's file.

**The Releases tab (`/repo/<npub>/<d>/releases`) is built only from events, and it still allows the visitor's browser to connect to `https` hosts, so the browser can download a release's file and check it. It allows nothing else.**

## Context

[ADR 0001](0001-app-uis-live-on-the-relay.md) keeps pages built only from events on a strict policy, and ADR 0005 rule 6 repeats it for `/repo`: event pages send `default-src 'self'`, and only git pages add `connect-src 'self' https:`. The Releases tab is an event page: every word on it comes from the maintainer's `30063` and `3063` events ([`docs/nips/nip-releases.md`](../nips/nip-releases.md)).

A release's file is on Arweave, and what makes it trustworthy is the sha256 in the maintainer's signed `3063`. A plain link to a gateway checks nothing: the visitor would have to hash the download by hand. The relay cannot check it either, because it never fetches (ADR 0001). So the page's script downloads the file, hashes it and saves it only when the hash matches, and to do that the page must be allowed to connect to the gateways.

## Decision

1. **The policy.** A Releases tab that carries the script is sent with `default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; connect-src 'self' https:`. That is an event page's policy plus `connect-src`. It is narrower than a git page's: no `img-src https: blob:`, because the tab draws release notes as event text (`ui_markdown::parse`), which draws no image.
2. **Only with the script.** A relay with no built assets serves the tab with no script and the plain event-page policy; the files are then links only.
3. **Only `https` gateways.** The browser asks only the gateways the page lists: the origins a file's own `arweave` tag names, then the operator's `TOON_UI_ARWEAVE_GATEWAYS`. A gateway an event names is listed only if it is an `https` origin.
4. **Nothing is saved unchecked.** The script saves a file only when the bytes hash to the sha256 the page carries from the signed event.
5. **The relay still never fetches.** ADR 0001 stands unchanged on this point.

## Consequences

- Clicking Download tells the gateways a file names the visitor's IP address. Requests carry no referrer and no credentials.
- The script is the relay's own and the policy allows no other, so an event cannot add script to the page. With `connect-src https:`, a flaw in that script could reach any `https` host; escaping in the server-rendered HTML stays the guard against markup injection.
- Every other `/repo` event page (issues, pull requests, the repo list) keeps `default-src 'self'`.
- Drawing images in release notes, or allowing downloads on another event page, is a new decision and needs its own record.
