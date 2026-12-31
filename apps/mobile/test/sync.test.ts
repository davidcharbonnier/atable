// The app's own queue and merge code against the real server, built with `cargo build`.
import assert from 'node:assert/strict';
import { type ChildProcess, spawn } from 'node:child_process';
import { createHash, randomUUID } from 'node:crypto';
import { mkdtempSync, rmSync } from 'node:fs';
import { createServer as createHttpServer } from 'node:http';
import { type AddressInfo, createServer } from 'node:net';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { after, before, test } from 'node:test';
import Database from 'better-sqlite3';
import { drizzle } from 'drizzle-orm/better-sqlite3';
import { changeCatalog, isServer, syncOnce } from '../src/lib/client.ts';
import { listen } from '../src/lib/live.ts';
import { migrations } from '../src/lib/schema.ts';
import {
  type Action, type Change, type Db, act, list, openNotices, queued, receive, request,
  view, listCategories, listProducts, listStores,
} from '../src/lib/store.ts';

const SERVER = new URL('../../../target/debug/server', import.meta.url).pathname;
const dir = mkdtempSync(join(tmpdir(), 'atable-'));
const servers: ChildProcess[] = [];

type Server = { url: string; path: string; stop: () => Promise<unknown> };

function freePort(): Promise<number> {
  return new Promise((done) => {
    const probe = createServer().listen(0, '127.0.0.1', () => {
      const { port } = probe.address() as AddressInfo;
      probe.close(() => done(port));
    });
  });
}

async function server(path = join(dir, `${randomUUID()}.db`)): Promise<Server> {
  const port = await freePort();
  const child = spawn(SERVER, {
    env: { NODE_ENV: 'test', DATABASE_PATH: path, LISTEN_ADDR: `127.0.0.1:${port}`, RUST_LOG: 'error' },
    stdio: 'inherit',
  });
  servers.push(child);
  const url = `http://127.0.0.1:${port}`;
  for (let i = 0; i < 100; i++) {
    if (child.exitCode !== null) throw new Error('the server stopped');
    if (await fetch(`${url}/health`).then((r) => r.ok, () => false)) {
      const stop = () => new Promise((done) => (child.on('exit', done), child.kill()));
      return { url, path, stop };
    }
    await new Promise((done) => setTimeout(done, 50));
  }
  throw new Error('the server did not start');
}

after(() => {
  for (const child of servers) child.kill();
  rmSync(dir, { recursive: true });
});

class Phone {
  db: Db;
  name: string;
  token: string;
  constructor(name: string) {
    const sqlite = new Database(':memory:');
    for (const migration of migrations) sqlite.exec(migration);
    this.db = drizzle(sqlite);
    this.name = name;
    this.token = `token-${name}`;
  }

  /** What logging in records. */
  register(s: Server) {
    const db = new Database(s.path);
    db.prepare('INSERT OR IGNORE INTO users (id, name, is_admin) VALUES (?, ?, 0)')
      .run(this.name, this.name);
    db.prepare('INSERT OR IGNORE INTO devices (id, user_id, name, token_hash) VALUES (?, ?, ?, ?)')
      .run(this.name, this.name, this.name,
        createHash('sha256').update(this.token).digest('hex'));
    db.close();
  }

  async sync(s: Server) {
    this.register(s);
    assert.equal(await syncOnce(this.db, s.url, this.token), 'ok');
  }

  /** Sends the oldest `count` changes; the answer is lost if `lost`. */
  async syncSome(s: Server, count: number, lost = false) {
    this.register(s);
    const { body, sent } = request(this.db, count);
    const response = await fetch(`${s.url}/sync`, {
      method: 'POST',
      headers: { authorization: `Bearer ${this.token}`, 'content-type': 'application/json' },
      body: JSON.stringify(body),
    });
    assert.equal(response.status, 200);
    if (!lost) receive(this.db, await response.json(), sent);
  }

  act(action: Action) {
    act(this.db, randomUUID(), action);
  }
  add(id: string, name: string, amount?: number) {
    const quantity = amount === undefined ? null : { amount, unit: 'L' };
    this.act({ type: 'add', item_id: id, name, quantity });
  }
  set(id: string, change: Change) {
    this.act({ type: 'set', item_id: id, ...change });
  }
  quantity(id: string, amount: number) {
    this.set(id, { field: 'quantity', value: { amount, unit: 'L' } });
  }
  check(id: string) {
    this.set(id, { field: 'checked', value: true });
  }
  delete(id: string) {
    this.act({ type: 'delete', item_id: id });
  }
  /** Order independent: phones receive lines in different orders. */
  items() {
    return list(this.db).sort((a, b) => a.id.localeCompare(b.id));
  }
  item(id: string) {
    return this.items().find((i) => i.id === id);
  }
  kinds() {
    return openNotices(this.db).map((n) => n.kind).sort();
  }
}

let shared: Server;
before(async () => {
  shared = await server();
});

/** Two phones that both know "milk, 1 L", on their own server. */
async function household() {
  const s = await server();
  const a = new Phone('a');
  const b = new Phone('b');
  a.add('milk', 'Milk', 1);
  await a.sync(s);
  await b.sync(s);
  return { s, a, b };
}

test('two offline phones agree, and the second is asked', async () => {
  for (const aFirst of [true, false]) {
    const { s, a, b } = await household();
    a.quantity('milk', 4);
    b.quantity('milk', 2);
    const [first, second] = aFirst ? [a, b] : [b, a];
    await first.sync(s);
    await second.sync(s);
    await first.sync(s);
    assert.deepEqual(a.items(), b.items());
    assert.equal(a.item('milk')?.quantity?.amount, aFirst ? 4 : 2);
    assert.deepEqual([first.kinds(), second.kinds()], [[], ['quantity']]);
    assert.equal(openNotices(second.db)[0]?.by, first.name);
    await s.stop();
  }
});

test('a value hidden by a queued change is not overwritten', async () => {
  for (const next of ['quantity', 'delete'] as const) {
    const { s, a, b } = await household();
    a.quantity('milk', 4);
    await a.sync(s);
    b.quantity('milk', 2);
    await b.syncSome(s, 0); // 4 L arrives while 2 L is still queued
    if (next === 'delete') b.delete('milk');
    else b.quantity('milk', 3);
    await b.sync(s);
    assert.equal(b.item('milk')?.quantity?.amount, 4);
    assert.deepEqual(b.kinds(), next === 'delete' ? ['delete', 'quantity'] : ['quantity']);
    await s.stop();
  }
});

test('adding again does not overwrite what a queued delete hides', async () => {
  const { s, a, b } = await household();
  a.quantity('milk', 4);
  await a.sync(s);
  b.delete('milk');
  await b.syncSome(s, 0);
  b.add('milk2', '  MILK ', 3);
  await b.sync(s);
  assert.equal(b.item('milk')?.quantity?.amount, 4);
  assert.ok(b.kinds().includes('quantity'));
  await s.stop();
});

test('a restored backup replaces what phones hold, and queued changes overwrite nothing', async () => {
  const { s, a, b } = await household();
  const backup = join(dir, 'backup.db');
  const db = new Database(s.path);
  db.prepare('VACUUM INTO ?').run(backup);
  db.close();
  for (const amount of [2, 3, 4]) {
    a.quantity('milk', amount);
    await a.sync(s);
  }
  await s.stop();

  const restored = await server(backup);
  await b.sync(restored);
  b.quantity('milk', 50);
  await b.sync(restored);
  a.quantity('milk', 99);
  await a.syncSome(restored, 0); // made while the full list was on its way
  await a.sync(restored);
  assert.equal(a.item('milk')?.quantity?.amount, 50);
  assert.deepEqual(a.kinds(), ['quantity']);
  await restored.stop();
});

test('a form opened before a sync does not overwrite what arrived', async () => {
  const { s, a, b } = await household();
  const seen = view(b.db, 'milk');
  a.quantity('milk', 4);
  await a.sync(s);
  await b.sync(s); // while the form is open
  const value = { amount: 2, unit: 'L' };
  act(b.db, randomUUID(), { type: 'set', item_id: 'milk', field: 'quantity', value }, seen);
  await b.sync(s);
  assert.equal(b.item('milk')?.quantity?.amount, 4);
  assert.deepEqual(b.kinds(), ['quantity']);
  await s.stop();
});

test('a listening phone hears of changes, and does not keep the server from stopping', {
  timeout: 10_000,
}, async () => {
  const { s, a, b } = await household();
  let heard = 0;
  let wake = () => {};
  const next = (count: number) =>
    new Promise<void>((done) => (wake = () => heard >= count && done())).then(() => {});
  let event = next(1);
  const listening = listen(s.url, b.token, () => (heard++, wake()), new AbortController().signal);
  await event; // on connecting

  event = next(2);
  a.quantity('milk', 4);
  await a.sync(s);
  await event;
  await b.sync(s); // brings no change: no signal
  assert.equal(b.item('milk')?.quantity?.amount, 4);
  await new Promise((done) => setTimeout(done, 200));
  assert.equal(heard, 2);

  await s.stop();
  await listening;
});

test('a form opened while a queued change hides a value does not overwrite it', async () => {
  const { s, a, b } = await household();
  a.quantity('milk', 4);
  await a.sync(s);
  b.quantity('milk', 2);
  await b.syncSome(s, 0); // 4 L arrives while 2 L is still queued
  const seen = view(b.db, 'milk'); // the form shows 2 L
  await b.sync(s);
  const value = { amount: 3, unit: 'L' };
  act(b.db, randomUUID(), { type: 'set', item_id: 'milk', field: 'quantity', value }, seen);
  await b.sync(s);
  assert.equal(b.item('milk')?.quantity?.amount, 4);
  assert.deepEqual(b.kinds(), ['quantity']);
  await s.stop();
});

test('a form left open across a restore overwrites nothing', async () => {
  const { s, a, b } = await household();
  const backup = join(dir, 'form-backup.db');
  const db = new Database(s.path);
  db.prepare('VACUUM INTO ?').run(backup);
  db.close();
  for (const amount of [2, 3, 4]) {
    a.quantity('milk', amount);
    await a.sync(s);
  }
  await b.sync(s);
  const seen = view(b.db, 'milk');
  await s.stop();

  const restored = await server(backup);
  await a.sync(restored);
  a.quantity('milk', 50);
  await a.sync(restored);
  await b.sync(restored);
  const value = { amount: 99, unit: 'L' };
  act(b.db, randomUUID(), { type: 'set', item_id: 'milk', field: 'quantity', value }, seen);
  await b.sync(restored);
  assert.equal(b.item('milk')?.quantity?.amount, 50);
  await restored.stop();
});

test('a reply that stalls after its headers is given up', { timeout: 10_000 }, async () => {
  const stalling = createHttpServer((_, response) => {
    response.writeHead(200, { 'content-type': 'application/json' });
    response.write('{');
  });
  await new Promise<void>((done) => stalling.listen(0, '127.0.0.1', done));
  const { port } = stalling.address() as AddressInfo;
  const phone = new Phone('stalled');
  phone.add('x', 'Bread');
  assert.equal(await syncOnce(phone.db, `http://127.0.0.1:${port}`, 't', 200), 'unreachable');
  assert.equal(queued(phone.db).length, 1);
  stalling.closeAllConnections();
  stalling.close();
});

test('the catalog reaches phones, and what is remembered shows before syncing', async () => {
  const { s, a, b } = await household();
  const change = (body: Parameters<typeof changeCatalog>[2]) =>
    changeCatalog(s.url, a.token, body);
  assert.equal(await change({ type: 'store', id: 'lufa', name: 'Lufa', archived: false }), 'ok');
  const schedule = { deadline: 6, delivery: 0 };
  assert.equal(await change({ type: 'store_schedule', id: 'lufa', schedule, once: null }), 'ok');
  a.set('milk', { field: 'place', value: { store: 'lufa' } });
  a.set('milk', { field: 'category', value: 'dairy' });
  await a.sync(s);
  const milk = listProducts(a.db).find((p) => p.name === 'Milk')!;
  assert.equal(await change({
    type: 'product', id: milk.id, name: 'Milk', aliases: ['lait'],
    place: milk.place!, category: milk.category,
  }), 'ok');
  a.add('bread', 'Bread');
  await a.sync(s);
  const bread = listProducts(a.db).find((p) => p.name === 'Bread')!;
  assert.equal(await change({
    type: 'product', id: bread.id, name: 'lait', aliases: [], place: {}, category: null,
  }), 'taken');

  a.delete('milk');
  await a.sync(s);
  await b.sync(s);
  assert.deepEqual(listStores(b.db).map((x) => [x.name, x.schedule]), [['Lufa', schedule]]);
  assert.equal(listCategories(b.db).length, 12);
  b.add('again', 'LAIT'); // still offline
  const line = b.item('again')!;
  assert.deepEqual([line.name, line.place?.store, line.category], ['Milk', 'lufa', 'dairy']);
  await b.sync(s);
  assert.equal(b.item('again')?.name, 'Milk');
  await s.stop();
});

test('an updated app fetches what its older version ignored, keeping its queue', async () => {
  const { s, a, b } = await household();
  a.set('milk', { field: 'category', value: 'dairy' });
  await a.sync(s);
  // The phone as the first version left it: synced, with a change still queued.
  const sqlite = new Database(':memory:');
  sqlite.exec(migrations[0]!);
  sqlite.prepare('INSERT INTO items (id, name, quantity, checked) VALUES (?, ?, ?, 0)')
    .run('milk', 'Milk', JSON.stringify({ amount: 1, unit: 'L' }));
  const { body } = request(b.db);
  const full = await (await fetch(`${s.url}/sync`, {
    method: 'POST',
    headers: { authorization: `Bearer ${b.token}`, 'content-type': 'application/json' },
    body: JSON.stringify({ ...body, since: 0, ops: [] }),
  })).json() as { revision: number; cursor: string };
  const meta = sqlite.prepare('INSERT INTO meta (key, value) VALUES (?, ?)');
  meta.run('since', String(full.revision));
  meta.run('cursor', full.cursor);
  sqlite.prepare('INSERT INTO outbox (id, base_rev, action) VALUES (?, ?, ?)').run(
    randomUUID(), full.revision,
    JSON.stringify({ type: 'set', item_id: 'milk', field: 'checked', value: true }));
  for (const migration of migrations.slice(1)) sqlite.exec(migration);
  b.db = drizzle(sqlite);

  await b.sync(s);
  assert.equal(b.item('milk')?.category, 'dairy');
  assert.equal(b.item('milk')?.checked, true);
  assert.equal(listCategories(b.db).length, 12);
  assert.deepEqual(b.kinds(), []);
  assert.equal(request(b.db).body.resync, false);
  await s.stop();
});

test('a failed sync keeps the queue', async () => {
  const phone = new Phone('offline');
  phone.add('x', 'Bread');
  assert.equal(await syncOnce(phone.db, 'http://127.0.0.1:1', phone.token), 'unreachable');
  assert.equal(await syncOnce(phone.db, shared.url, 'wrong'), 'login');
  assert.equal(queued(phone.db).length, 1);
});

test('random offline edits leave every phone with the same list', async () => {
  for (let seed = 1; seed <= 40; seed++) {
    const s = await server();
    const phones = ['a', 'b', 'c'].map((n) => new Phone(n));
    const sent = new Map<Phone, number>();
    let state = BigInt(seed);
    const roll = (n: number) => {
      state = BigInt.asUintN(64, state * 6364136223846793005n + 1n);
      return Number((state >> 33n) % BigInt(n));
    };
    for (let step = 0; step < 60; step++) {
      const phone = phones[roll(3)]!;
      const ids = phone.items().map((i) => i.id);
      const choice = ids.length === 0 ? 0 : roll(11);
      const id = ids[roll(Math.max(ids.length, 1))] ?? '';
      const pending = sent.get(phone) ?? 0;
      const count = () => pending + roll(queued(phone.db).length - pending + 1);
      if (choice === 0) {
        phone.add(`${phone.name}-${step}`, ['Milk', 'Eggs', 'Bread'][roll(3)]!,
          [undefined, 1, 2][roll(3)]);
      } else if (choice === 1) phone.quantity(id, roll(3));
      else if (choice === 2) phone.set(id, { field: 'checked', value: roll(2) === 0 });
      else if (choice === 3) phone.set(id, { field: 'name', value: ['Milk', 'Eggs'][roll(2)]! });
      else if (choice === 4) phone.delete(id);
      else if (choice === 10) {
        phone.set(id, ([
          { field: 'place', value: { store: ['lufa', 'iga'][roll(2)]! } },
          { field: 'place', value: { except: 'lufa', once: true } },
          { field: 'category', value: 'dairy' },
          { field: 'in_basket', value: roll(2) === 0 },
        ] as Change[])[roll(4)]!);
      } else if (choice === 5) {
        const n = count();
        await phone.syncSome(s, n, true);
        sent.set(phone, n);
      } else if (choice === 6) {
        const notice = openNotices(phone.db)[0];
        if (notice) phone.act({ type: 'dismiss', conflict_id: notice.id });
      } else {
        const n = count();
        await phone.syncSome(s, n);
        sent.set(phone, 0);
      }
    }
    for (const phone of phones) await phone.sync(s);
    const fresh = new Phone('fresh');
    await fresh.sync(s);
    for (const phone of phones) {
      await phone.sync(s);
      assert.deepEqual(phone.items(), fresh.items(), `seed ${seed}, phone ${phone.name}`);
    }
    await s.stop();
  }
});

test('login starts only where the server answers', async () => {
  assert.equal(await isServer((await server()).url), true);
  assert.equal(await isServer(`http://127.0.0.1:${await freePort()}`), false);
});
