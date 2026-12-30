import createClient from 'openapi-fetch';
import type { paths } from './api-types.ts';
import { type Db, receive, request } from './store.ts';

/** Sent with each sync, so the server can say when this app is too old. */
export const PROTOCOL = 1;
const TIMEOUT_MS = 10_000;

export function api(baseUrl: string, token?: string, timeoutMs = TIMEOUT_MS) {
  return createClient<paths>({
    baseUrl,
    headers: token ? { Authorization: `Bearer ${token}` } : {},
    // Looked up at each call, and never left hanging on a half-open connection.
    fetch: async (r) => {
      const abort = new AbortController();
      const timer = setTimeout(() => abort.abort(), timeoutMs);
      try {
        const response = await fetch(r, { signal: abort.signal });
        // The body is read within the time limit too: a reply can stall after its headers.
        const text = await response.text();
        const { status, headers } = response;
        return new Response(text || null, { status, headers });
      } finally {
        clearTimeout(timer);
      }
    },
  });
}

/** Whether the À table server answers there, to say so before a browser shows its own error. */
export async function isServer(baseUrl: string): Promise<boolean> {
  const abort = new AbortController();
  const timer = setTimeout(() => abort.abort(), TIMEOUT_MS);
  try {
    return (await fetch(`${baseUrl}/health`, { signal: abort.signal })).ok;
  } catch {
    return false;
  } finally {
    clearTimeout(timer);
  }
}

export type SyncResult = 'ok' | 'unreachable' | 'login' | 'outdated' | 'error';

/** One exchange with the server. A failure changes nothing: the queue is sent again next time. */
export async function syncOnce(
  db: Db,
  baseUrl: string,
  token: string,
  timeoutMs?: number,
): Promise<SyncResult> {
  const { body, sent } = request(db);
  let answer;
  try {
    answer = await api(baseUrl, token, timeoutMs).POST('/sync', {
      params: { header: { 'x-atable-protocol': PROTOCOL } },
      body,
    });
  } catch {
    return 'unreachable';
  }
  const { data, response } = answer;
  if (data) {
    receive(db, data, sent);
    return 'ok';
  }
  if (response.status === 401) return 'login';
  return response.status === 426 ? 'outdated' : 'error';
}
