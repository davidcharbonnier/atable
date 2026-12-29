/**
 * Runs `once` one at a time. A call made during a run gets a run of its own afterwards, even if
 * that one fails: the network may have changed meanwhile. `once` resolves to whether there is
 * more to do, and must not reject.
 */
export function serial(once: () => Promise<boolean>): () => Promise<void> {
  let running = false;
  let again = false;
  return async () => {
    if (running) {
      again = true;
      return;
    }
    running = true;
    try {
      let more;
      do {
        again = false;
        more = await once();
      } while (more || again);
    } finally {
      running = false;
    }
  };
}
