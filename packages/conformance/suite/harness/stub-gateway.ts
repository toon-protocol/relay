import { execFile } from 'node:child_process';
import { once } from 'node:events';
import { mkdtemp, readFile, rm } from 'node:fs/promises';
import { createServer, type Server } from 'node:https';
import type { AddressInfo } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { promisify } from 'node:util';

const run = promisify(execFile);

/** One request the stub blob server received. */
export interface Received {
  path: string;
  origin: string | undefined;
  userAgent: string | undefined;
}

/**
 * The host the relay container reaches the host at; the browser is pointed at
 * loopback for the same name, so one URL serves both and a request from the
 * relay could land.
 */
export const ALIAS = 'host.docker.internal';

/** A running stub: where it is, what it was asked, and how to stop it. */
export interface StubGateway {
  url: string;
  received: Received[];
  connectedFrom: string[];
  stop: () => Promise<void>;
}

/**
 * An https server standing in for an Arweave gateway or a Blossom server,
 * serving `objects` by path. It allows any origin (the browser fetches
 * cross-origin) and records every request, and the address of every
 * connection, so a case can tell who asked: the browser connects from
 * loopback, the relay container from the Docker bridge, even when its TLS
 * handshake fails before any request. `objects` is read at each request, so
 * a case may fill it once it knows the stub's URL.
 */
export async function stubGateway(
  objects: Map<string, Buffer>
): Promise<StubGateway> {
  const directory = await mkdtemp(join(tmpdir(), 'stub-gateway-'));
  await run('openssl', [
    'req',
    '-x509',
    '-newkey',
    'rsa:2048',
    '-nodes',
    '-keyout',
    join(directory, 'key.pem'),
    '-out',
    join(directory, 'cert.pem'),
    '-days',
    '1',
    '-subj',
    '/CN=127.0.0.1',
    '-addext',
    `subjectAltName=IP:127.0.0.1,DNS:${ALIAS}`,
  ]);
  const received: Received[] = [];
  const connectedFrom: string[] = [];
  const server: Server = createServer(
    {
      key: await readFile(join(directory, 'key.pem')),
      cert: await readFile(join(directory, 'cert.pem')),
    },
    (request, response) => {
      connectedFrom.push(request.socket.remoteAddress ?? '');
      const path = request.url ?? '';
      received.push({
        path,
        origin: request.headers.origin,
        userAgent: request.headers['user-agent'],
      });
      response.setHeader('access-control-allow-origin', '*');
      const body = objects.get(path.slice(1));
      if (body === undefined) {
        response.statusCode = 404;
        response.end('no such transaction');
        return;
      }
      response.end(body);
    }
  );
  server.listen(0, '0.0.0.0');
  await once(server, 'listening');
  const { port } = server.address() as AddressInfo;
  return {
    url: `https://${ALIAS}:${port}`,
    received,
    connectedFrom,
    stop: async () => {
      server.close();
      await rm(directory, { recursive: true, force: true });
    },
  };
}
