// The server's "something changed" signal, so an open app does not wait for its next timer.

/** The server sends a keep-alive every 15 s: silence this long means the connection is dead. */
const SILENCE_MS = 40_000;

/**
 * Calls `changed` for each event until the connection ends, fails, falls silent or `stop` is
 * aborted. `changed` also runs right after connecting.
 */
export async function listen(
  baseUrl: string,
  token: string,
  changed: () => void,
  stop: AbortSignal,
): Promise<void> {
  const abort = new AbortController();
  const end = () => abort.abort();
  stop.addEventListener('abort', end);
  let silence: ReturnType<typeof setTimeout> | undefined;
  const heard = () => {
    clearTimeout(silence);
    silence = setTimeout(end, SILENCE_MS);
  };
  try {
    if (stop.aborted) return;
    heard();
    const response = await fetch(`${baseUrl}/events`, {
      headers: { Authorization: `Bearer ${token}` },
      signal: abort.signal,
    });
    if (!response.ok || !response.body) return;
    const reader = response.body.getReader();
    const decoder = new TextDecoder();
    let line = '';
    for (;;) {
      const { done, value } = await reader.read();
      if (done) return;
      heard();
      const lines = (line + decoder.decode(value, { stream: true })).split('\n');
      line = lines.pop() ?? '';
      if (lines.some((l) => l.startsWith('data:'))) changed();
    }
  } catch {
    // Offline or cut: the caller connects again.
  } finally {
    clearTimeout(silence);
    stop.removeEventListener('abort', end);
    abort.abort();
  }
}
