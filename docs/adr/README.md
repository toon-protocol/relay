# Architecture decision records

Decisions about the relay's **Nostr** behaviour live here: what it serves on its read
port, how readers interpret events, and the UIs it hosts. Decisions about ILP, payment,
claims and settlement stay in the connector's
[`docs/adr/`](https://github.com/toon-protocol/connector/tree/main/docs/adr); a ticket
that cites one by number means that one.

| ADR | Decision |
| --- | --- |
| [0001](0001-app-uis-live-on-the-relay.md) | App UIs live on the relay |
| [0002](0002-readers-honour-repo-state-only-from-authorized-authors.md) | Readers honour repo state only from authorized authors |
| [0005](0005-social-pages-load-https-media.md) | /social pages let the browser load https media |
| [0006](0006-the-relay-draws-link-preview-cards.md) | The relay draws link preview cards |
| [0007](0007-readers-count-a-tip-only-when-its-recipient-acknowledged-it.md) | Readers count a tip only when its recipient acknowledged it |
| [0008](0008-avatars-are-pictures-over-identicons.md) | Avatars are pictures over identicons |
| [0009](0009-repo-markdown-renders-as-github-does.md) | /repo draws a repository's Markdown as GitHub does |
| [0010](0010-a-profiles-preview-is-its-own-picture.md) | A profile's link preview is its own picture (superseded by 0011) |
| [0011](0011-profile-cards-draw-the-picture-and-banner.md) | Profile cards draw the picture and banner, fetched under bounds |
| [0012](0012-compute-lists-providers-and-deployments.md) | /compute lists providers and deployments from the directory's own events |
| [0013](0013-the-releases-tab-downloads-from-gateways.md) | The Releases tab lets the browser download from gateways |
