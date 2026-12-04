import { createHash } from 'node:crypto';
import { nip19 } from 'nostr-tools';
import { generateSecretKey } from 'nostr-tools/pure';
import { chromium, type Browser } from 'playwright';
import { afterAll, beforeAll, describe, expect } from 'vitest';
import { commitOf, gitObject, treeOf } from './harness/git-fixture.js';
import { startRelay, type RunningRelay } from './harness/relay-container.js';
import {
  ALIAS,
  stubGateway,
  type StubGateway,
} from './harness/stub-gateway.js';
import { pubkeyOf, publishOk, sign } from './harness/wire.js';
import { conformanceTest, imageUnderTest } from './implementation.js';

const HELD = 'this object is no longer held';

// A repository whose files are on the stub gateway, except one it lost, one
// it answers wrongly, and one held only on the stub Blossom server.
const hello = gitObject('blob', 'hello from the stub gateway\n');
const lost = gitObject('blob', 'this object was never uploaded\n');
const liar = gitObject('blob', 'what the liar should have served\n');
const rust = gitObject('blob', '// hi\nfn main() {\n    let x = "s";\n}\n');
const unknown = gitObject('blob', 'fn main() {}\n');
// Held only on Blossom, under the sha256 of its object bytes (header included).
const pooled = gitObject('blob', 'hello from the stub blossom server\n');
const pooledBlobId = createHash('sha256').update(pooled.headed).digest('hex');
// Entries in git's order, sorted by name.
const root = treeOf([
  ['100644', 'hello.txt', hello],
  ['100644', 'liar.txt', liar],
  ['100644', 'lost.txt', lost],
  ['100644', 'main.rs', rust],
  ['100644', 'notes.zzz', unknown],
  ['100644', 'pooled.txt', pooled],
]);
const commit = commitOf(root, 'a commit');

// A later commit on another ref: hello.txt edited, liar.txt deleted, lost.txt
// renamed (its blob was never uploaded, so only its rename shows), one file
// added, main.rs, notes.zzz and pooled.txt unchanged.
const hello2 = gitObject('blob', 'hello again from the stub gateway\n');
const fresh = gitObject('blob', 'a new file\n');
const nextRoot = treeOf([
  ['100644', 'fresh.txt', fresh],
  ['100644', 'hello.txt', hello2],
  ['100644', 'main.rs', rust],
  ['100644', 'moved.txt', lost],
  ['100644', 'notes.zzz', unknown],
  ['100644', 'pooled.txt', pooled],
]);
const next = commitOf(nextRoot, 'second commit', commit, 1700000100);

let relay: RunningRelay;
let gateway: StubGateway;
let blossom: StubGateway;
let browser: Browser;
let repo: string;

beforeAll(async () => {
  gateway = await stubGateway(
    new Map<string, Buffer>([
      [`tx${commit.id}`, commit.body],
      // Blossom-style: with the header.
      [`tx${root.id}`, root.headed],
      [`tx${hello.id}`, hello.body],
      [`tx${rust.id}`, rust.body],
      [`tx${unknown.id}`, unknown.body],
      [`tx${liar.id}`, Buffer.from('not what the tag says\n')],
      [`tx${next.id}`, next.body],
      [`tx${nextRoot.id}`, nextRoot.body],
      [`tx${hello2.id}`, hello2.body],
      [`tx${fresh.id}`, fresh.body],
    ])
  );
  blossom = await stubGateway(new Map([[pooledBlobId, pooled.headed]]));
  relay = await startRelay(imageUnderTest(), {
    env: {
      TOON_UI_ARWEAVE_GATEWAYS: gateway.url,
      TOON_UI_BLOB_SERVERS: blossom.url,
    },
  });
  const owner = generateSecretKey();
  await publishOk(
    relay,
    sign(owner, { kind: 30617, created_at: 10, tags: [['d', 'smoke']] })
  );
  await publishOk(
    relay,
    sign(owner, {
      kind: 30618,
      created_at: 20,
      tags: [
        ['d', 'smoke'],
        ['HEAD', 'ref: refs/heads/main'],
        ['refs/heads/main', commit.id],
        ['refs/heads/next', next.id],
        ...[
          commit,
          root,
          hello,
          lost,
          liar,
          rust,
          unknown,
          next,
          nextRoot,
          hello2,
          fresh,
        ].map((object) => ['arweave', object.id, `tx${object.id}`]),
        ['blossom', pooled.id, pooledBlobId],
      ],
    })
  );
  repo = `${relay.readUrl}/repo/${nip19.npubEncode(pubkeyOf(owner))}/smoke`;
  browser = await chromium.launch({
    args: [`--host-resolver-rules=MAP ${ALIAS} 127.0.0.1`],
  });
});

afterAll(async () => {
  await browser?.close();
  await relay?.stop();
  await gateway?.stop();
  await blossom?.stop();
});

describe('relay image conformance: /repo git pages in a browser', () => {
  conformanceTest(
    'a blob page renders the file; a lost or wrong object shows "no longer held"; a blob only on Blossom renders; only the browser asks the gateway or Blossom server',
    async () => {
      // Fetching the pages without a browser must not make the relay fetch.
      for (const path of ['tree/main', 'blob/main/hello.txt']) {
        expect((await fetch(`${repo}/${path}`)).status).toBe(200);
      }
      expect(gateway.connectedFrom).toEqual([]);
      expect(blossom.connectedFrom).toEqual([]);

      const context = await browser.newContext({ ignoreHTTPSErrors: true });
      // What the browser saw, reported if the case fails: a page that never
      // renders says why only in its console.
      const seen: string[] = [];
      try {
        const page = await context.newPage();
        page.on('console', (m) =>
          seen.push(`console ${m.type()}: ${m.text()}`)
        );
        page.on('pageerror', (e) => seen.push(`page error: ${e.message}`));
        page.on('requestfailed', (r) =>
          seen.push(`failed: ${r.url()} ${r.failure()?.errorText ?? ''}`)
        );
        page.on('response', (r) => seen.push(`${r.status()} ${r.url()}`));
        const asked: string[] = [];
        page.on('request', (request) => {
          if (
            request.url().startsWith(gateway.url) ||
            request.url().startsWith(blossom.url)
          )
            asked.push(request.url());
        });

        await page.goto(`${repo}/blob/main/hello.txt`);
        await page.locator('#git pre.blob-code').waitFor();
        expect(await page.locator('#git pre.blob-code').textContent()).toBe(
          'hello from the stub gateway\n'
        );

        // A blob only on Blossom, fetched by its sha256, checked by sha1.
        await page.goto(`${repo}/blob/main/pooled.txt`);
        await page.locator('#git pre.blob-code').waitFor();
        expect(await page.locator('#git pre.blob-code').textContent()).toBe(
          'hello from the stub blossom server\n'
        );
        expect(blossom.received.map((r) => r.path)).toContain(
          `/${pooledBlobId}`
        );

        await page.goto(`${repo}/blob/main/lost.txt`);
        await page.locator('#git', { hasText: HELD }).waitFor();
        // The rest of the page still rendered.
        expect(await page.locator('h1').textContent()).toContain('smoke');

        await page.goto(`${repo}/blob/main/liar.txt`);
        await page.locator('#git', { hasText: HELD }).waitFor();
        expect(await page.locator('#git').textContent()).not.toContain(
          'not what the tag says'
        );

        await page.goto(`${repo}/tree/main`);
        await page.locator('#git li.file-row').first().waitFor();
        expect(
          await page.locator('#git li.file-row').allTextContents()
        ).toEqual([
          'hello.txt',
          'liar.txt',
          'lost.txt',
          'main.rs',
          'notes.zzz',
          'pooled.txt',
        ]);

        // Everything the stubs received came from the browser, which the
        // browser itself saw and which carries the page's origin; no
        // connection came from the relay's container.
        for (const stub of [gateway, blossom]) {
          expect(stub.received.length).toBeGreaterThan(0);
          expect(new Set(stub.connectedFrom)).toEqual(new Set(['127.0.0.1']));
          for (const request of stub.received) {
            expect(request.origin).toBe(relay.readUrl);
            expect(request.userAgent).toMatch(/Chrome/);
          }
        }
        expect(
          new Set([
            ...gateway.received.map((r) => `${gateway.url}${r.path}`),
            ...blossom.received.map((r) => `${blossom.url}${r.path}`),
          ])
        ).toEqual(new Set(asked));
      } catch (error) {
        throw new Error(
          `${String(error)}\nthe browser saw:\n${seen.join('\n')}`
        );
      } finally {
        await context.close();
      }
    }
  );

  conformanceTest(
    'a blob page highlights a known language in a separate module and leaves an unknown one plain; a tree page never loads it',
    async () => {
      const context = await browser.newContext({ ignoreHTTPSErrors: true });
      try {
        const page = await context.newPage();
        const loaded: string[] = [];
        page.on('response', (r) => loaded.push(r.url()));
        const highlighter = () =>
          loaded.filter((url) => url.includes('ui_highlight_web'));

        await page.goto(`${repo}/blob/main/main.rs`);
        await page
          .locator('#git pre.blob-code[data-highlighted] span')
          .first()
          .waitFor();
        expect(await page.locator('#git pre.blob-code').textContent()).toBe(
          '// hi\nfn main() {\n    let x = "s";\n}\n'
        );
        // Colour is set through the CSSOM: the page's policy refuses a
        // `style` attribute, and a coloured run proves it was not refused.
        const colours = await page
          .locator('#git pre.blob-code span')
          .evaluateAll((spans) => {
            // Runs in the browser; the suite's tsconfig has no DOM lib.
            const browser = globalThis as unknown as {
              getComputedStyle(el: unknown): { color: string };
            };
            return spans.map((span) => browser.getComputedStyle(span).color);
          });
        expect(new Set(colours).size).toBeGreaterThan(1);
        expect(highlighter().length).toBeGreaterThan(0);

        await page.goto(`${repo}/blob/main/notes.zzz`);
        await page.locator('#git pre.blob-code').waitFor();
        // Give the highlighter time to have acted, were it going to.
        await page.waitForTimeout(500);
        expect(await page.locator('#git pre.blob-code').textContent()).toBe(
          'fn main() {}\n'
        );
        expect(await page.locator('#git pre.blob-code span').count()).toBe(0);
        expect(
          await page.locator('#git pre.blob-code[data-highlighted]').count()
        ).toBe(0);

        loaded.length = 0;
        await page.goto(`${repo}/tree/main`);
        await page.locator('#git li.file-row').first().waitFor();
        expect(highlighter()).toEqual([]);
        expect(await page.content()).not.toContain('ui-highlight-web');
        expect(await page.content()).not.toContain('ui_highlight_web');
      } finally {
        await context.close();
      }
    }
  );

  conformanceTest(
    'a commit page shows the diff against its parent, and the log lists the history',
    async () => {
      const context = await browser.newContext({ ignoreHTTPSErrors: true });
      const seen: string[] = [];
      try {
        const page = await context.newPage();
        page.on('console', (m) =>
          seen.push(`console ${m.type()}: ${m.text()}`)
        );
        page.on('pageerror', (e) => seen.push(`page error: ${e.message}`));

        await page.goto(`${repo}/commit/${next.id}`);
        await page.locator('#git .diff-file').first().waitFor();
        // Runs in the browser; the suite's tsconfig has no DOM lib.
        interface DiffFile {
          dataset: { status: string };
          querySelector(selector: string): { textContent: string };
        }
        expect(
          await page
            .locator('#git .diff-file')
            .evaluateAll((files) =>
              (files as unknown as DiffFile[]).map(
                (file) =>
                  `${file.dataset.status}: ${file.querySelector('.file-name').textContent}`
              )
            )
        ).toEqual([
          'added: fresh.txt',
          'modified: hello.txt',
          'deleted: liar.txt',
          'renamed: lost.txt -> moved.txt',
        ]);
        expect(await page.locator('#git h2').textContent()).toBe(
          'second commit'
        );
        const diffs = await page.locator('#git pre.diff').allTextContents();
        expect(diffs).toContain('+a new file\n');
        expect(diffs).toContain(
          '-hello from the stub gateway\n+hello again from the stub gateway\n'
        );
        // liar.txt's blob is served wrongly, so its diff is not shown.
        expect(await page.locator('#git').textContent()).toContain(HELD);
        expect(await page.locator('#git').textContent()).not.toContain(
          'not what the tag says'
        );
        // The parent links to its own commit page.
        expect(
          await page.locator(`#git a[href$="/commit/${commit.id}"]`).count()
        ).toBe(1);

        await page.goto(`${repo}/commits/next`);
        await page.locator('#git li.commit-row').first().waitFor();
        const rows = await page.locator('#git li.commit-row').allTextContents();
        expect(rows).toHaveLength(2);
        expect(rows[0]).toContain('second commit');
        expect(rows[1]).toContain('a commit');
      } catch (error) {
        throw new Error(
          `${String(error)}\nthe browser saw:\n${seen.join('\n')}`
        );
      } finally {
        await context.close();
      }
    }
  );
});
