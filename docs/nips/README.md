# NIP drafts

Drafts and specs of Nostr protocol extensions that TOON apps use, kept here until (and
unless) they are proposed upstream. One file per NIP, named for its number or its subject
(for example the NIP-34 git-objects-on-Blossom draft, and NIP-C1).

A NIP here describes **wire shapes**: event kinds, tags and their meaning. How the relay
reads them, or what it serves, is a decision and belongs in [`../adr/`](../adr/README.md).
How to author or read one app's events for people and skills is a guide and belongs in
[`../apps/`](../apps/README.md).

## Drafts

- [`nip-34-blossom.md`](nip-34-blossom.md): git objects on Blossom.
- [`nip-releases.md`](nip-releases.md): git releases on Arweave, with the release file (3063) and the release (30063), linked to a repository by `a`.
- [`nip-c1.md`](nip-c1.md): Nostr CI.
- [`nip-tips.md`](nip-tips.md): tips on TOON, with the tip route (10850), tip receipt (9850) and tip acknowledgement (9851).
- [`nip-deployment.md`](nip-deployment.md): the TOON Compute Deployment (30437), which lease serves a repository's environment.
