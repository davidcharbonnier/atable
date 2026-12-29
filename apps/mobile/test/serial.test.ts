import assert from 'node:assert/strict';
import { test } from 'node:test';
import { serial } from '../src/lib/serial.ts';

test('a call made during a run that fails still gets its own', async () => {
  const runs: ((more: boolean) => void)[] = [];
  const run = serial(() => new Promise((done) => runs.push(done)));
  const first = run();
  void run(); // the network changed while the first one hangs
  void run();
  assert.equal(runs.length, 1, 'never two at once');
  runs[0]!(false);
  await new Promise(setImmediate);
  assert.equal(runs.length, 2);
  runs[1]!(false);
  await first;
  assert.equal(runs.length, 2);
});
