import { createHash } from 'node:crypto';
import type { Event } from 'nostr-tools';
import { finalizeEvent } from 'nostr-tools/pure';
import type { SocialFixture } from './social-fixture.js';

/** One file of a release: what a gateway serves and where. */
export interface ReleaseFile {
  /** The name it is saved under (the 3063's `name`). */
  name: string;
  /** The bytes the maintainer uploaded. */
  bytes: Buffer;
  /** Their sha256 (the 3063's `x`). */
  sha256: string;
  /** The Arweave transaction that holds them. */
  tx: string;
  /** Its kind 3063 event. */
  event: Event;
}

/**
 * What a repo's Releases tab reads (`docs/nips/nip-releases.md`), on top of
 * the social fixture's community: three releases of Maya's tidepool, linked
 * straight to the repo by `a`.
 *
 * - `v1.3.0`, the newest: a bundle and a checksum list, with notes.
 * - `v1.2.1`, released again after its git tag moved, so it carries
 *   `previous`.
 * - `v1.2.0`, the oldest.
 * - a release of tidepool signed by Kofi, who is not its maintainer, which
 *   no page shows.
 *
 * It also writes tidepool's repo state again, now with its git tags: one per
 * release, and `v1.1.0`, which has no release. Each tagged commit names an
 * Arweave transaction at `gateways` that no gateway holds, so a tag's tree
 * and commit pages find its objects gone.
 *
 * `seed/social.ts` loads these after the social fixture's events, and
 * `ui-repo-releases.test.ts` seeds the same. The keys are fixed and the data
 * is made up: the bundles are not git bundles, only bytes with a known hash.
 */
export interface ReleasesFixture {
  /** Tidepool's `/repo` page, its Releases tab and its `/social` page. */
  repoPath: string;
  releasesPath: string;
  socialRepoPath: string;
  /** The commit each release names. */
  commits: { latest: string; moved: string; beforeItMoved: string };
  /** A git tag with no release, and the commit it points at. */
  unreleased: { tagName: string; commit: string };
  files: {
    /** v1.3.0's bundle and checksum list. */
    bundle: ReleaseFile;
    sums: ReleaseFile;
    /** v1.2.1's bundle. */
    movedBundle: ReleaseFile;
  };
  named: {
    latest: Event;
    rereleased: Event;
    oldest: Event;
    forged: Event;
  };
  /** Every event, in the order to write them. */
  events: Event[];
}

const sha1 = (label: string): string =>
  createHash('sha1').update(label).digest('hex');

/** A base64url id the length of an Arweave transaction id. */
const txOf = (label: string): string =>
  createHash('sha256').update(label).digest('base64url');

/**
 * The fixture, its events created in the five minutes before `now`. Each
 * file's `arweave` tag names `gateways`, in order.
 */
export function releasesFixture(
  base: SocialFixture,
  now: number,
  gateways: string[] = ['https://arweave.net', 'https://ar-io.net']
): ReleasesFixture {
  const { keys, pubkeys, npubs } = base;
  let at = now - 300;
  const events: Event[] = [];
  const sign = (
    key: Uint8Array,
    kind: number,
    content: string,
    tags: string[][]
  ): Event => {
    at += 5;
    const event = finalizeEvent({ kind, created_at: at, tags, content }, key);
    events.push(event);
    return event;
  };
  const commits = {
    latest: sha1('tidepool-v1.3.0'),
    moved: sha1('tidepool-v1.2.1-moved'),
    beforeItMoved: sha1('tidepool-v1.2.1'),
  };

  /** A kind 3063 for `bytes`, as the NIP lays it out. */
  const file = (
    name: string,
    mime: string,
    bytes: Buffer,
    tagName: string,
    commit?: string
  ): ReleaseFile => {
    const sha256 = createHash('sha256').update(bytes).digest('hex');
    const tx = txOf(`tidepool:${name}:${sha256}`);
    const event = sign(keys.maya, 3063, '', [
      ['x', sha256],
      ['m', mime],
      ['size', String(bytes.length)],
      ['arweave', tx, ...gateways],
      ...gateways.map((gateway) => ['url', `${gateway}/${tx}`]),
      ['version', tagName],
      ['name', name],
      ...(commit ? [['commit', commit]] : []),
    ]);
    return { name, bytes, sha256, tx, event };
  };
  /** Bytes that stand in for the bundle of `commit` at `tagName`. */
  const bundleBytes = (tagName: string, commit: string): Buffer =>
    Buffer.concat([
      Buffer.from(`# v2 git bundle\n${commit} refs/tags/${tagName}\n\n`),
      createHash('sha512').update(`pack:${commit}`).digest(),
    ]);
  /** A kind 30063 for `tagName` at `commit`, naming `files`. */
  const release = (
    key: Uint8Array,
    signer: string,
    tagName: string,
    commit: string,
    notes: string,
    files: ReleaseFile[],
    more: string[][] = []
  ): Event =>
    sign(key, 30063, notes, [
      ['d', `tidepool@${tagName}`],
      ['a', `30617:${signer}:tidepool`],
      ['version', tagName],
      ['commit', commit],
      ...files.map((each) => ['e', each.event.id]),
      ...more,
    ]);

  const oldBundle = file(
    'tidepool-v1.2.0.bundle',
    'application/x-git-bundle',
    bundleBytes('v1.2.0', sha1('tidepool-v1.2.0')),
    'v1.2.0',
    sha1('tidepool-v1.2.0')
  );
  const oldest = release(
    keys.maya,
    pubkeys.maya,
    'v1.2.0',
    sha1('tidepool-v1.2.0'),
    'Offline tide charts.',
    [oldBundle]
  );
  const movedBundle = file(
    'tidepool-v1.2.1.bundle',
    'application/x-git-bundle',
    bundleBytes('v1.2.1', commits.moved),
    'v1.2.1',
    commits.moved
  );
  const rereleased = release(
    keys.maya,
    pubkeys.maya,
    'v1.2.1',
    commits.moved,
    'Fixes the datum offset. Tagged again: the first tag missed a commit.',
    [movedBundle],
    [['previous', commits.beforeItMoved]]
  );
  const bundle = file(
    'tidepool-v1.3.0.bundle',
    'application/x-git-bundle',
    bundleBytes('v1.3.0', commits.latest),
    'v1.3.0',
    commits.latest
  );
  const sums = file(
    'SHA256SUMS',
    'text/plain',
    Buffer.from(`${bundle.sha256}  ${bundle.name}\n`),
    'v1.3.0'
  );
  const latest = release(
    keys.maya,
    pubkeys.maya,
    'v1.3.0',
    commits.latest,
    '## Southern Hemisphere\n\n- Tide stations south of the equator.\n- **Faster** first load.',
    [bundle, sums]
  );
  // Kofi is not tidepool's maintainer: a reader ignores this one.
  const forged = release(
    keys.kofi,
    pubkeys.maya,
    'v9.9.9',
    sha1('tidepool-forged'),
    'Not from the maintainer.',
    []
  );

  // The repo's state, with its git tags. Nobody holds the tagged commits.
  const unreleased = { tagName: 'v1.1.0', commit: sha1('tidepool-v1.1.0') };
  const tagged: [string, string][] = [
    [unreleased.tagName, unreleased.commit],
    ['v1.2.0', sha1('tidepool-v1.2.0')],
    ['v1.2.1', commits.moved],
    ['v1.3.0', commits.latest],
  ];
  sign(keys.maya, 30618, '', [
    ['d', 'tidepool'],
    ['HEAD', 'ref: refs/heads/main'],
    ['refs/heads/main', sha1('tidepool-main')],
    ...tagged.map(([tagName, commit]) => [`refs/tags/${tagName}`, commit]),
    ...tagged.map(([tagName, commit]) => [
      'arweave',
      commit,
      txOf(`tidepool:commit:${tagName}`),
      ...gateways,
    ]),
  ]);

  const repoPath = `/repo/${npubs.maya}/tidepool`;
  return {
    repoPath,
    releasesPath: `${repoPath}/releases`,
    socialRepoPath: `/social/r/${npubs.maya}/tidepool`,
    commits,
    unreleased,
    files: { bundle, sums, movedBundle },
    named: { latest, rereleased, oldest, forged },
    events,
  };
}
