NIP-XX
======

Git releases on Arweave
-----------------------

`draft` `optional`

This draft extends [NIP-82](https://github.com/nostr-protocol/nips/blob/master/82.md)
and [NIP-34](https://github.com/nostr-protocol/nips/blob/master/34.md) with
**releases**: a permanent, maintainer-signed copy of one tagged version of a
repository. It defines two event kinds, `3063` (one file of a release) and
`30063` (the release itself), and links a release straight to the repository's
`30617` announcement. NIP-82 links a release only through a `32267` app's `i`
tag; this draft adds the link to the repository.

It changes no NIP-34 or NIP-82 event.

## Terms

- **release**: a copy of one tagged version of a repository, kept on Arweave
  so that it outlives every Blossom server. It is made of one **bundle**,
  optional **assets**, and **release notes**.
- **bundle**: one full-history `git bundle` of the tagged commit. A reader can
  `git clone` from the bundle alone, with no other server. Its mime type is
  `application/x-git-bundle`.
- **asset**: any other file the maintainer attaches (a binary, a checksum
  list, a manual).
- **file**: the bundle or an asset. Each file is announced by one `3063` event.
- **release tag**: the git tag the release is of, for example `v1.2.0`.
- **peeled commit id**: the 40-hex id of the commit the release tag points at,
  after following annotated tags to the commit.
- **maintainer**: the pubkey that signed the repository's `30617`
  announcement.
- **repo d**: the `d` tag of that `30617` announcement.

Blossom keeps a blob for 30 days per payment and a release is meant to last
forever, so a release is stored on Arweave. The maintainer uploads through the
TOON `store` app (kind `5094`) and pays for it from their own payment channel.
This draft does not describe that upload beyond what a reader can observe on
the events below.

## Kind 3063: release file

A regular event, one per file. The maintainer signs it.

| Tag | Value | Required |
| --- | --- | --- |
| `x` | `<sha256>`: 64 lowercase hex, the hash of the file's bytes | yes |
| `m` | `<mime type>`; for the bundle, `application/x-git-bundle` | yes |
| `size` | the decimal byte length of the file | yes |
| `arweave` | `["arweave", <txId>, <gateway url>, <gateway url>, ...]` | yes |
| `url` | `["url", <gateway url>/<txId>]`, one per gateway named in `arweave` | yes |
| `name` | the file name, for display (for example `my-repo-v1.2.0.bundle`) | no |

- `arweave` names the Arweave transaction that holds the bytes and the
  gateways the maintainer found them on when releasing. There is exactly one
  `arweave` tag per `3063`.
- Each `url` is a gateway URL a client can `GET` for the bytes. They are the
  same gateways the `arweave` tag lists, written as URLs so that clients that
  know only NIP-94-style `url` tags still find the file.
- `content` is empty.

## Kind 30063: release

An addressable event. The maintainer signs it.

- **`d`**: `<repo d>@<release tag>`, for example `my-repo@v1.2.0`. Because the
  event is addressable, a second release of the same tag **replaces** the
  first.

| Tag | Value | Required |
| --- | --- | --- |
| `a` | `["a", "30617:<maintainer pubkey>:<repo d>"]`, the repository | yes |
| `tag` | `["tag", <release tag>]`, the git tag name | yes |
| `commit` | `["commit", <peeled commit id>]` | yes |
| `e` | `["e", <3063 event id>]`, one per file, the bundle included | yes |
| `previous` | `["previous", <commit id>]` | when it replaces |
| `i` | `["i", <32267 app d>]`, a NIP-82 app | no |

- `a` is the extension. It is how a reader finds the repository's releases
  (see [Reading](#reading)). It names the maintainer's `30617`, so the
  pubkey in it MUST be the signer of the `30063`.
- `tag` repeats the tag name from `d` so that a reader can filter on it with
  `#tag`. It MUST equal the part of `d` after the last `@`. (A repo d may not
  contain `@`; the release tag may, so read `d` up to the first `@`.)
- `commit` is the peeled commit id. A reader that has the repository
  compares it with the commit the tag points at, and compares it with the
  bundle's tip when it clones from the bundle.
- `e` tags point at the `3063` events of the release. The release MUST have
  at least one `3063` whose `m` is `application/x-git-bundle`, and it has at
  most one.
- `previous` is the peeled commit id that the replaced release of the same
  tag named. A writer sets it only when replacing; the first release of a tag
  has none. A reader MAY show it to tell a re-release that moved the tag from
  one that did not (the same id).
- `i` is optional. When it is present, NIP-82 readers that look a release up
  through its `32267` app keep working. Nothing in this draft depends on it.
- `content` is the release notes, in Markdown.

## Rules

### Trust

Only two things count:

1. the maintainer's signature on the `30063` (and on each `3063` it names),
   and
2. the `x` sha256 values.

A release signed by anyone but the repository's maintainer is **not a
release** of that repository and a reader MUST ignore it, even if its `a` tag
names the repository. A reader finds the maintainer through the `30617`
named by `a`.

Who owns the Arweave transaction is **ignored**: `store` uploads with its own
key, so the owner of a transaction says nothing about who released it.

### Order

The maintainer publishes the `3063` events **before** the `30063`. A release
therefore never points at files that are not there. A reader that cannot find
a `3063` named by an `e` tag treats the release as not yet complete and
SHOULD retry later.

### Check

Before signing a `3063`, the writer MUST fetch its txId from a gateway and
compare the sha256 of the bytes it gets with the sha256 of the bytes it
sent. It signs only if they are equal. Likewise a reader that downloads a
file MUST check the sha256 of the bytes against the `x` tag and discard the
bytes if they differ, then try the next gateway.

### Permanence

A release **cannot be deleted**: its bytes are on Arweave, and a NIP-09
deletion request of the events does not remove them. Releasing a tag again
publishes a new `30063` with the same `d`, which replaces the earlier one for
readers. The earlier release's bundle stays on Arweave, and its `3063` events
stay valid.

### Reading

- All of a repository's releases: filter on `kinds: [30063]` and
  `#a: ["30617:<maintainer pubkey>:<repo d>"]`.
- One tag's release: the same filter and `#tag: ["<release tag>"]`, or
  `#d: ["<repo d>@<release tag>"]`.
- The files: filter on `kinds: [3063]` and `ids` taken from the `e` tags.

A reader keeps only events signed by the maintainer (see
[Trust](#trust)).

A client that cannot find the git objects of a tag on Blossom (the 30 days
have passed, see the
[NIP-34 Blossom extension](nip-34-blossom.md#expiry-and-retention)) SHOULD
fall back to the bundle of that tag's release.

### Gateways

A reader tries, in order:

1. the gateways named in the `3063`'s own `arweave` tag (and `url` tags);
2. the gateways it has configured itself.

It stops at the first body whose sha256 matches `x`.

### Cap

A release is at most **100 MiB**, the bundle and all assets together. A
writer MUST NOT publish a release over the cap, and a reader MAY refuse to
download one. The cap is for now and may be raised by a later draft.

## Example

The repository announcement, for context:

```json
{
  "kind": 30617,
  "pubkey": "<maintainer pubkey>",
  "created_at": 1789999000,
  "tags": [
    ["d", "my-repo"],
    ["name", "my-repo"],
    ["clone", "https://example.com/my-repo.git"]
  ],
  "content": "",
  "id": "<event id>",
  "sig": "<signature>"
}
```

The bundle, as a `3063`:

```json
{
  "kind": 3063,
  "pubkey": "<maintainer pubkey>",
  "created_at": 1790000000,
  "tags": [
    ["x", "b94d27b9934d3e08a52e52d7da7dabfac484efe37a5380ee9088f7ace2efcde9"],
    ["m", "application/x-git-bundle"],
    ["size", "482113"],
    ["name", "my-repo-v1.2.0.bundle"],
    ["arweave", "Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR",
      "https://arweave.net", "https://ar-io.net"],
    ["url", "https://arweave.net/Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR"],
    ["url", "https://ar-io.net/Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR"]
  ],
  "content": "",
  "id": "<bundle 3063 event id>",
  "sig": "<signature>"
}
```

An asset, as a `3063`:

```json
{
  "kind": 3063,
  "pubkey": "<maintainer pubkey>",
  "created_at": 1790000001,
  "tags": [
    ["x", "2cf8d83d9ee29543b34a87727421fdecb7e3f3a183d337639025de576db9ebb4"],
    ["m", "text/plain"],
    ["size", "212"],
    ["name", "SHA256SUMS"],
    ["arweave", "Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9",
      "https://arweave.net", "https://ar-io.net"],
    ["url", "https://arweave.net/Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9"],
    ["url", "https://ar-io.net/Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9"]
  ],
  "content": "",
  "id": "<asset 3063 event id>",
  "sig": "<signature>"
}
```

The release, published after both:

```json
{
  "kind": 30063,
  "pubkey": "<maintainer pubkey>",
  "created_at": 1790000010,
  "tags": [
    ["d", "my-repo@v1.2.0"],
    ["a", "30617:<maintainer pubkey>:my-repo"],
    ["tag", "v1.2.0"],
    ["commit", "9f3a1c6e0d2b4a7c8e5f1b3d6a9c0e2f4b7d8a1c"],
    ["e", "<bundle 3063 event id>"],
    ["e", "<asset 3063 event id>"],
    ["previous", "4d1c0e7b2a95f3c86e1b7a0d9c4f2e8b5a3d6c19"],
    ["i", "my-app"]
  ],
  "content": "## v1.2.0\n\n- Faster clones.\n- Fixes a crash on empty repos.",
  "id": "<event id>",
  "sig": "<signature>"
}
```

This one carries `previous` because it replaces an earlier release of
`v1.2.0`, and `i` because the repository also has a NIP-82 app `my-app`. A
first release of a tag with no app has neither. Hashes, txIds and ids are
placeholders.
