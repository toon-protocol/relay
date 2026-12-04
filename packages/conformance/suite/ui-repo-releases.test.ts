import { readFile } from 'node:fs/promises';
import { chromium, type Browser } from 'playwright';
import { afterAll, beforeAll, describe, expect } from 'vitest';
import { publishOk } from './harness/wire.js';
import { startRelay, type RunningRelay } from './harness/relay-container.js';
import { conformanceTest, imageUnderTest } from './implementation.js';
import { socialFixture, type SocialFixture } from './harness/social-fixture.js';
import {
  releasesFixture,
  type ReleasesFixture,
} from './harness/releases-fixture.js';
import {
  ALIAS,
  stubGateway,
  type StubGateway,
} from './harness/stub-gateway.js';

/** The policy of a page whose files the browser fetches. */
const GIT_POLICY =
  "default-src 'self'; script-src 'self' 'wasm-unsafe-eval'; " +
  "connect-src 'self' https:; img-src 'self' https: blob:";

const VERIFIED = "Saved. Its SHA-256 matches the maintainer's signed release.";
const MISMATCH =
  'SHA-256 mismatch: no gateway served the file the maintainer signed. Nothing was saved.';

let relay: RunningRelay;
/** The gateway the files' own `arweave` tags name. */
let named: StubGateway;
/** The operator's gateway (`TOON_UI_ARWEAVE_GATEWAYS`). */
let operator: StubGateway;
let browser: Browser;
let base: SocialFixture;
let fixture: ReleasesFixture;

beforeAll(async () => {
  const now = Math.floor(Date.now() / 1000);
  base = socialFixture(now, 'relay.example');
  // The files name this gateway, so it is up before they are signed. It
  // holds the checksum list and lies about both bundles; the operator's
  // gateway holds only v1.3.0's bundle.
  const held = new Map<string, Buffer>();
  named = await stubGateway(held);
  fixture = releasesFixture(base, now, [named.url]);
  const { bundle, sums, movedBundle } = fixture.files;
  held.set(sums.tx, sums.bytes);
  held.set(bundle.tx, Buffer.from('not the bundle the maintainer signed'));
  held.set(movedBundle.tx, Buffer.from('nor this one'));
  operator = await stubGateway(new Map([[bundle.tx, bundle.bytes]]));
  relay = await startRelay(imageUnderTest(), {
    env: {
      TOON_UI_RELAY_URL: 'wss://relay.example',
      TOON_UI_ARWEAVE_GATEWAYS: operator.url,
    },
  });
  for (const event of [...base.events, ...fixture.events]) {
    await publishOk(relay, event);
  }
  browser = await chromium.launch({
    args: [`--host-resolver-rules=MAP ${ALIAS} 127.0.0.1`],
  });
});

afterAll(async () => {
  await browser?.close();
  await relay?.stop();
  await named?.stop();
  await operator?.stop();
});

/** Where `needle` starts in `text`, which must hold it. */
function position(text: string, needle: string): number {
  const at = text.indexOf(needle);
  expect(at, `the page lacks ${needle}`).toBeGreaterThanOrEqual(0);
  return at;
}

describe('relay image conformance: /repo releases', () => {
  conformanceTest(
    "the Releases tab lists the maintainer's releases, newest first, with their files, gateways and clone command",
    async () => {
      const { files, commits } = fixture;
      const response = await fetch(`${relay.readUrl}${fixture.releasesPath}`);
      expect(response.status).toBe(200);
      expect(response.headers.get('content-security-policy')).toBe(GIT_POLICY);
      const text = await response.text();
      // The tab is on the repo's pages, and current here.
      expect(text).toContain(
        `href="${fixture.releasesPath}" aria-current="page"`
      );
      expect(
        await (await fetch(`${relay.readUrl}${fixture.repoPath}`)).text()
      ).toContain(`href="${fixture.releasesPath}"`);

      // Newest first; Kofi's release of Maya's repo is not there.
      const order = ['v1.3.0', 'v1.2.1', 'v1.2.0'].map((tagName) =>
        position(text, `id="release-${tagName}" data-release="${tagName}"`)
      );
      expect(order).toEqual([...order].sort((a, b) => a - b));
      expect(text).not.toContain('v9.9.9');
      expect(text).not.toContain('Not from the maintainer.');

      // The tag, its commit and its notes.
      expect(text).toContain(
        `<a href="${fixture.releasesPath}#release-v1.3.0">v1.3.0</a>`
      );
      expect(text).toContain(
        `commit <a class="mono" href="${fixture.repoPath}/commit/${commits.latest}" title="${commits.latest}">${commits.latest.slice(0, 7)}</a>`
      );
      expect(text).toContain('<strong>Faster</strong> first load.');

      // Each file: name, size, the whole sha256.
      for (const file of [files.bundle, files.sums, files.movedBundle]) {
        expect(text).toContain(`data-asset="${file.event.id}"`);
        expect(text).toContain(`<strong>${file.name}</strong>`);
        expect(text).toContain(file.sha256);
      }
      expect(text).toContain(`${files.bundle.bytes.length} B`);

      // The file's own gateway, then the operator's, as links and as what
      // the browser is told to try.
      const links = [named.url, operator.url].map((gateway) =>
        position(text, `<a href="${gateway}/${files.bundle.tx}"`)
      );
      expect(links[0]).toBeLessThan(links[1] ?? -1);
      const told = /data-download="([^"]*)"/.exec(
        text.slice(position(text, `data-asset="${files.bundle.event.id}"`))
      )?.[1];
      expect(JSON.parse((told ?? '').replaceAll('&quot;', '"'))).toEqual({
        name: files.bundle.name,
        sha256: files.bundle.sha256,
        size: files.bundle.bytes.length,
        urls: [
          `${named.url}/${files.bundle.tx}`,
          `${operator.url}/${files.bundle.tx}`,
        ],
      });

      // The command that clones from the bundle.
      expect(text).toContain(
        '<code class="copy-field">git clone -b v1.3.0 tidepool-v1.3.0.bundle</code>'
      );

      // A git tag released again says what it pointed at before.
      expect(text).toContain(
        `re-released: previously commit <a class="mono" href="${fixture.repoPath}/commit/${commits.beforeItMoved}" title="${commits.beforeItMoved}">${commits.beforeItMoved.slice(0, 7)}</a>`
      );
      expect(text.match(/re-released:/g)).toHaveLength(1);

      // The relay asked no gateway for anything.
      expect(named.connectedFrom).toEqual([]);
      expect(operator.connectedFrom).toEqual([]);
    }
  );

  conformanceTest(
    "the repo's Latest release card names the newest release and links to it on the tab",
    async () => {
      const text = await (
        await fetch(`${relay.readUrl}${fixture.socialRepoPath}`)
      ).text();
      const card = text.slice(position(text, 'data-latest-release'));
      expect(card).toContain(
        `href="${fixture.releasesPath}#release-v1.3.0">v1.3.0</a>`
      );
      expect(card).toContain(`href="${fixture.releasesPath}">All releases</a>`);
    }
  );

  conformanceTest(
    'the browser saves a file only when its sha256 matches the signed one, and says so when no gateway serves it',
    async () => {
      const { files } = fixture;
      const context = await browser.newContext({ ignoreHTTPSErrors: true });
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
        await page.goto(`${relay.readUrl}${fixture.releasesPath}`);
        const row = (file: { event: { id: string } }) =>
          page.locator(`tr[data-asset="${file.event.id}"]`);

        // v1.3.0's bundle: the named gateway lies, the operator's is honest.
        const [download] = await Promise.all([
          page.waitForEvent('download'),
          row(files.bundle).locator('button[data-download]').click(),
        ]);
        await row(files.bundle)
          .locator('[data-download-status="verified"]')
          .waitFor();
        expect(
          await row(files.bundle)
            .locator('[data-download-status]')
            .textContent()
        ).toBe(VERIFIED);
        expect(download.suggestedFilename()).toBe(files.bundle.name);
        expect(
          (await readFile(await download.path())).equals(files.bundle.bytes)
        ).toBe(true);
        // Each gateway was asked once: the named one, then the operator's.
        expect(named.received.map((r) => r.path)).toEqual([
          `/${files.bundle.tx}`,
        ]);
        expect(operator.received.map((r) => r.path)).toEqual([
          `/${files.bundle.tx}`,
        ]);

        // v1.2.1's bundle: one gateway lies and the other has nothing.
        let saved = 0;
        page.on('download', () => (saved += 1));
        await row(files.movedBundle).locator('button[data-download]').click();
        await row(files.movedBundle)
          .locator('[data-download-status="mismatch"]')
          .waitFor();
        expect(
          await row(files.movedBundle)
            .locator('[data-download-status]')
            .textContent()
        ).toBe(MISMATCH);
        expect(saved).toBe(0);

        // Only the browser asked: every connection came from loopback.
        for (const stub of [named, operator]) {
          expect(new Set(stub.connectedFrom)).toEqual(new Set(['127.0.0.1']));
          for (const request of stub.received) {
            expect(request.origin).toBe(relay.readUrl);
          }
        }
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
