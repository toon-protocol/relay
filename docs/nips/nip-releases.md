NIP-XX
======

Git releases on Arweave
-----------------------

`draft` `optional`

This draft extends the NIP-82 draft
([nostr-protocol/nips#1336](https://github.com/nostr-protocol/nips/pull/1336), an
open pull request) and [NIP-34](https://github.com/nostr-protocol/nips/blob/master/34.md)
with **releases** of a git repository. A release is a permanent copy of one
tagged version of a repository, signed by its maintainer and kept on Arweave.

It uses NIP-82's two kinds, `3063` (one file) and `30063` (the release), and
adds one thing to them: an `a` tag on the `30063` that links the release
straight to the repository's `30617` announcement. NIP-82 links a release only
to a `32267` app, through `i`, which would make every library publish an app.

It changes no NIP-34 event. Every NIP-82 tag it uses keeps its NIP-82 name and
meaning, so one reader can show both kinds of release.

## Terms

- **release**: the permanent copy of one tagged version of a repository. It
  is one **bundle**, optional **assets**, and **release notes**.
- **bundle**: one git bundle holding the tagged commit and its full history.
  Anyone can clone from it alone, with no other server.
- **asset**: any other file the maintainer attaches, such as a binary or a
  checksum list.
- **file**: the bundle or an asset. Each file has one `3063` event.
- **tag name**: the short name of the git tag that was released, for example
  `v1.2.0` (not `refs/tags/v1.2.0`).
- **peeled commit id**: the 40-hex id of the commit the git tag points at. For
  an annotated tag it is the commit, not the tag object.
- **maintainer**: the pubkey that signed the repository's `30617`
  announcement.
- **repo d**: the `d` tag of that `30617`.
- **repository address**: `30617:<maintainer pubkey>:<repo d>`, with the
  pubkey in lowercase hex.

## Why Arweave

The [NIP-34 Blossom extension](nip-34-blossom.md) keeps a repository's git
objects on Blossom servers, which hold a blob for 30 days per payment. The
objects behind an old git tag therefore disappear unless someone keeps paying.
A release is the version the maintainer chooses to keep for good.

The maintainer uploads each file through the TOON `store` app (a kind `5094`
job), which puts it on Arweave and returns the transaction id (txId). The
maintainer pays `store` from their own payment channel. This draft covers the
events published afterwards, not the upload.

## The bundle

The bundle is made from the git tag alone, for example
`git bundle create my-repo-v1.2.0.bundle v1.2.0`. So it:

- holds exactly one ref, `refs/tags/<tag name>`;
- has no prerequisite commits: it carries the full history of the tagged
  commit;
- has the mime type `application/x-git-bundle`.

`git clone -b <tag name> <bundle file>` gives a working copy at the tagged
commit.

## Kind 3063: one file

A regular event, one per file, signed by the maintainer. `content` is empty.

| Tag | Layout | Required |
| --- | --- | --- |
| `x` | `["x", <sha256>]`: the sha256 of the file's bytes, 64 lowercase hex | yes |
| `m` | `["m", <mime type>]`; `application/x-git-bundle` for the bundle | yes |
| `size` | `["size", <bytes>]`: the file's length in bytes, decimal | yes |
| `arweave` | `["arweave", <txId>, <gateway>, <gateway>, ...]`, exactly one | yes |
| `url` | `["url", "<gateway>/<txId>"]`, one per gateway in `arweave`, in the same order | yes |
| `version` | `["version", <tag name>]` | yes |
| `name` | `["name", <file name>]`, for example `my-repo-v1.2.0.bundle` | no |
| `commit` | `["commit", <peeled commit id>]`: the commit the file was built from | no |
| `i` | `["i", <app d>]`, only when the release has an `i` | no |

- `arweave` names the Arweave transaction that holds the file's bytes, then
  at least one gateway the maintainer fetched them from when releasing. A
  gateway is an `https` origin with no trailing slash, such as
  `https://arweave.net`. The file is at `<gateway>/<txId>`. A reader skips a
  gateway that is anything but an origin: one with a user name, a path, a
  query or a fragment.
- `url` repeats each gateway as a full URL, so a NIP-82 reader that knows
  only `url` can download the file. The first `url` is the one such a reader
  uses.
- This `arweave` tag is not the `["arweave", <object id>, <txId>]` tag of a
  `30618` event. They are on different kinds and have different layouts.
- `version`, `commit` and `i` are NIP-82's tags. `name` is new: NIP-82 has no
  tag for a file name, and an Arweave URL does not carry one. For a file with
  no `name`, a reader uses `<repo d>-<tag name>.bundle` when it is the bundle
  and the first 16 hex digits of `x` when it is an asset.
- Other NIP-82 asset tags (`f`, `variant` and the rest) MAY be present on an
  asset and keep their NIP-82 meaning.

## Kind 30063: the release

An addressable event, signed by the maintainer. `content` is the release
notes, in Markdown.

| Tag | Layout | Required |
| --- | --- | --- |
| `d` | `["d", "<repo d>@<tag name>"]` | yes |
| `a` | `["a", "30617:<maintainer pubkey>:<repo d>"]`, exactly one for kind `30617` | yes |
| `version` | `["version", <tag name>]` | yes |
| `commit` | `["commit", <peeled commit id>]` | yes |
| `e` | `["e", <3063 event id>]`, one per file | yes, one or more |
| `previous` | `["previous", <peeled commit id>]` | only on a re-release |
| `i` | `["i", <app d>]`: the `d` of a `32267` app | no |
| `c` | `["c", <channel>]`: NIP-82's channel, `main` when absent | no |

- `d` is the repo d, an `@`, and the tag name, for example `my-repo@v1.2.0`.
  The event is addressable, so a second release of the same git tag replaces
  the first. A reader takes the tag name from `version` and never parses `d`.
- `a` is the extension: the repository address. Its pubkey MUST be the
  pubkey that signed the `30063`. An `a` tag MAY carry a relay hint as a third
  value.
- `version` is NIP-82's tag for the version, and here it holds the tag name.
  `d` MUST end with `@` followed by the same value.
- `commit` is the commit the git tag pointed at when it was released. It is
  the commit of the bundle's one ref.
- `e` tags name the release's `3063` events and are the only list of its
  files. Exactly one of them has `m` = `application/x-git-bundle`: the bundle.
  An `e` tag MAY carry a relay hint as a third value.
- `previous` is the `commit` value of the `30063` this one replaces. The first
  release of a git tag has none. Every later one has it, even when the commit
  is the same, so a reader can tell a re-release from a first release and can
  see whether the git tag moved.
- `i` is for NIP-82 readers, which find a release through its `32267` app.
  When it is present, the same `i` goes on each of the release's `3063`s.
  `d` is still `<repo d>@<tag name>`, even when the app's `d` is different.
  Nothing in this draft depends on `i`.

## Rules

### Trust

Two things count: the maintainer's signature on the `30063`, and the sha256
values.

- A `30063` is a release of a repository only when its pubkey is the
  maintainer's: the pubkey inside its own `a` tag. A reader MUST ignore any
  other `30063`, whatever its `a` tag says.
- The `30063` names each `3063` by event id, so the maintainer's signature
  covers every `x`. A reader MUST check the sha256 of the bytes it downloads
  against `x` and discard them if they differ.
- Who owns the Arweave transaction is ignored. `store` uploads with its own
  key, so the owner says nothing about who made the release.

### Order

A writer publishes every `3063` before the `30063`, so a release never points
at files that do not exist. A reader that cannot find a `3063` named by an
`e` tag shows the release without that file.

### Check

Before signing a `3063`, the writer MUST fetch its txId from a gateway and
compare the sha256 of the bytes it gets with the sha256 of the bytes it sent.
If they differ, it does not sign. The gateways it lists in `arweave` are ones
that passed this check.

### Permanence

A release cannot be deleted. Its files are public on Arweave for good, and a
NIP-09 deletion request for the events removes nothing from Arweave. A writer
SHOULD warn the maintainer of this before uploading.

Releasing a git tag again publishes a new `30063` with the same `d` and a
`previous` tag. It replaces the earlier `30063`. The earlier bundle stays on
Arweave and its `3063` stays valid, so anyone who kept its txId or event id
can still fetch it.

### Reading

Relays index single-letter tags only, so the filters use `a`, `d` and `e`
values, never `version`.

- **A repository's releases:**
  `{"kinds": [30063], "authors": [<maintainer pubkey>], "#a": ["30617:<maintainer pubkey>:<repo d>"]}`.
- **One git tag's release:** the same filter with
  `"#d": ["<repo d>@<tag name>"]` added. It returns at most one event.
- **A release's files:** `{"kinds": [3063], "ids": [<the e values>]}`.

A reader lists releases newest first by `created_at`, which is the release
date. It ignores a `30063` that has no `version`, no `commit`, or a `d` that
is not `<repo d>@<version>`, so every release it lists has a tag name and a
commit and no two share a tag name.

A release is a copy of its `commit`. A reader that shows a release beside a
git tag that now points at another commit SHOULD say which commit was
released, not present the release as the tag's current version.

A client that fetches or clones a git tag and finds that Blossom no longer has
its objects (see [Expiry and retention](nip-34-blossom.md#expiry-and-retention))
SHOULD look up that tag's release and clone from its bundle instead.

### Gateways

To download a file, a reader tries in order:

1. the gateways in the `3063`'s own `arweave` tag, in the order given;
2. the gateways it has configured itself.

It requests `<gateway>/<txId>` and stops at the first response whose sha256
equals `x`.

### Cap

A release is at most 100 MiB (104,857,600 bytes): the sum of the `size` values
of its `3063`s, the bundle and every asset together. A writer MUST NOT publish
a release over the cap and checks before paying for any upload. A reader MAY
refuse a release over it. The cap is a starting value and a later draft may
raise it.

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
    ["blossoms", "https://blossom.example.com"]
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
    ["arweave", "Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR",
      "https://arweave.net", "https://ar-io.net"],
    ["url", "https://arweave.net/Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR"],
    ["url", "https://ar-io.net/Zk3q8vWm0N1xY5tA7rB9cD2eF4gH6iJ8kL0mN2oP4qR"],
    ["version", "v1.2.0"],
    ["name", "my-repo-v1.2.0.bundle"],
    ["commit", "9f3a1c6e0d2b4a7c8e5f1b3d6a9c0e2f4b7d8a1c"],
    ["i", "com.example.my-app"]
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
    ["arweave", "Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9",
      "https://arweave.net", "https://ar-io.net"],
    ["url", "https://arweave.net/Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9"],
    ["url", "https://ar-io.net/Ab9c1D3e5F7g9H1i3J5k7L9m1N3o5P7q9R1s3T5u7V9"],
    ["version", "v1.2.0"],
    ["name", "SHA256SUMS"],
    ["i", "com.example.my-app"]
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
    ["version", "v1.2.0"],
    ["commit", "9f3a1c6e0d2b4a7c8e5f1b3d6a9c0e2f4b7d8a1c"],
    ["e", "<bundle 3063 event id>"],
    ["e", "<asset 3063 event id>"],
    ["previous", "4d1c0e7b2a95f3c86e1b7a0d9c4f2e8b5a3d6c19"],
    ["i", "com.example.my-app"]
  ],
  "content": "## v1.2.0\n\n- Faster clones.\n- Fixes a crash on empty repos.",
  "id": "<event id>",
  "sig": "<signature>"
}
```

This release has `previous` because it replaces an earlier release of
`v1.2.0`, made when the git tag pointed at commit `4d1c0e7…`. It has `i`
because the maintainer also publishes a NIP-82 app, `com.example.my-app`, for
the repository. A first release with no app has neither tag, and its `3063`s
have no `i`. Hashes, txIds and event ids are placeholders.

To find it:

```json
{"kinds": [30063], "authors": ["<maintainer pubkey>"],
 "#a": ["30617:<maintainer pubkey>:my-repo"], "#d": ["my-repo@v1.2.0"]}
```
