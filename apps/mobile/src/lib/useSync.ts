// When to sync: on every change, when the app opens, when the network returns, and when the
// server says something changed. A timer covers a lost signal. Never two at once.
import { useEffect, useMemo, useRef, useState } from 'react';
import { AppState } from 'react-native';
import { type SyncResult, syncOnce } from './client.ts';
import { db, getToken, onNetworkChange, serverAddress } from './device.ts';
import { listen } from './live.ts';
import { serial } from './serial.ts';
import { getMeta, queued, setMeta } from './store.ts';

/** Without the server's signal, and with it. */
const EVERY_MS = 30_000;
const LIVE_EVERY_MS = 5 * 60_000;
const RECONNECT_MS = 5_000;

export function useSync(changed: () => void) {
  const [status, setStatus] = useState<SyncResult | 'syncing' | null>(null);
  const healthy = useRef(false);

  const sync = useMemo(
    () =>
      serial(async () => {
        healthy.current = false;
        try {
          const [url, token] = await Promise.all([serverAddress(), getToken()]);
          if (!token || !url) {
            setStatus(token ? 'unreachable' : 'login');
            return false;
          }
          setStatus('syncing');
          const result = await syncOnce(db, url, token);
          healthy.current = result === 'ok';
          if (healthy.current) setMeta(db, 'synced_at', String(Date.now()));
          setStatus(result);
          changed();
          // Changes made during the exchange go out right away.
          return healthy.current && queued(db).length > 0;
        } catch {
          setStatus('error');
          return false;
        }
      }),
    [changed],
  );

  useEffect(() => {
    let live = false;
    let last = Date.now();
    const now = () => {
      last = Date.now();
      void sync();
    };

    // Stays connected to the server while the app is on screen.
    let connection = new AbortController();
    let retry: ReturnType<typeof setTimeout> | undefined;
    let attempt = 0;
    const connect = async () => {
      const mine = ++attempt;
      clearTimeout(retry);
      connection.abort();
      connection = new AbortController();
      const { signal } = connection;
      live = false;
      if (AppState.currentState !== 'active') return;
      try {
        const [url, token] = await Promise.all([serverAddress(), getToken()]);
        if (mine !== attempt) return;
        if (url && token) {
          await listen(url, token, () => {
            live = true;
            now();
          }, signal);
        }
      } catch {
        // Try again below.
      }
      if (mine !== attempt) return;
      live = false;
      retry = setTimeout(() => void connect(), RECONNECT_MS);
    };

    now();
    void connect();
    const timer = setInterval(() => {
      const due = Date.now() - last >= (live && healthy.current ? LIVE_EVERY_MS : EVERY_MS);
      if (due && AppState.currentState === 'active') now();
    }, EVERY_MS);
    const app = AppState.addEventListener('change', (state) => {
      if (state === 'active') now();
      void connect();
    });
    // Another network may mean the other address.
    const network = onNetworkChange(() => {
      now();
      void connect();
    });
    return () => {
      attempt++;
      clearTimeout(retry);
      clearInterval(timer);
      connection.abort();
      app.remove();
      network();
    };
  }, [sync]);

  return { status, sync, syncedAt: Number(getMeta(db, 'synced_at') ?? 0) };
}
