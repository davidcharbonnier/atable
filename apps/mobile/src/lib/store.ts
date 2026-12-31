// The phone's copy of the list and its queue of changes. It shows its own changes at once and
// merges what the server returns. Each change and its queue entry are saved together.
import { asc, eq, lte, sql } from 'drizzle-orm';
import type { BaseSQLiteDatabase } from 'drizzle-orm/sqlite-core';
import type { components } from './api-types.ts';
import { findProduct, normal, samePlace } from './list.ts';
import {
  aliases, categories, items, meta, notices, outbox, products, stores,
} from './schema.ts';

type Schemas = components['schemas'];
export type Action = Schemas['Action'];
export type Change = Schemas['Change'];
export type Quantity = Schemas['Quantity'];
export type Place = Schemas['Place'];
export type CatalogChange = Schemas['CatalogChange'];
export type SyncRequest = Schemas['Request'];
export type SyncResponse = Schemas['Response'];
export type Item = typeof items.$inferSelect;
export type Notice = typeof notices.$inferSelect;
export type Store = typeof stores.$inferSelect;
export type Category = typeof categories.$inferSelect;
export type Product = typeof products.$inferSelect;

/** expo-sqlite in the app, better-sqlite3 in tests. */
export type Db = BaseSQLiteDatabase<'sync', unknown>;

export function getMeta(db: Db, key: string): string | undefined {
  return db.select().from(meta).where(eq(meta.key, key)).get()?.value;
}

export function setMeta(db: Db, key: string, value: string) {
  db.insert(meta).values({ key, value })
    .onConflictDoUpdate({ target: meta.key, set: { value } }).run();
}

/** The list as the screen shows it, in the order lines were received. */
export function list(db: Db): Item[] {
  return db.select().from(items).orderBy(sql`rowid`).all();
}

export function openNotices(db: Db): Notice[] {
  return db.select().from(notices).orderBy(asc(notices.id)).all();
}

export function listStores(db: Db): Store[] {
  return db.select().from(stores).orderBy(sql`rowid`).all();
}

export function listCategories(db: Db): Category[] {
  return db.select().from(categories).orderBy(asc(categories.position)).all();
}

export function listProducts(db: Db): Product[] {
  return db.select().from(products).orderBy(asc(products.name)).all();
}

export function queued(db: Db) {
  return db.select().from(outbox).orderBy(asc(outbox.seq)).all()
    .map((row) => ({ ...row, action: row.action as Action }));
}

/** The line an ID stands for. */
function line(db: Db, id: string): string {
  return db.select().from(aliases).where(eq(aliases.alias, id)).get()?.itemId ?? id;
}

/**
 * The revision a new change claims to have seen: the contract is on `Op::base_rev` in the
 * server. A queued change hides what was received since, so a newer one must not vouch for it.
 */
function baseRev(db: Db, action: Action): number {
  let base = revision(db);
  if (action.type === 'dismiss') return base;
  for (const op of queued(db)) {
    const before = op.action;
    if (before.type === 'dismiss') continue;
    // An add covers every queued change: any line may have its name by the time it arrives.
    // A delete covers every field of its line, as does anything after an add or a delete.
    // Checking off also vouches for the quantity bought.
    const covers = action.type === 'add' ||
      (line(db, action.item_id) === line(db, before.item_id) && (
        action.type === 'delete' || before.type !== 'set' || action.field === before.field ||
        (action.field === 'checked' && action.value && before.field === 'quantity')));
    if (covers) base = Math.min(base, op.baseRev);
  }
  return base;
}

function show(db: Db, action: Action) {
  if (action.type === 'dismiss') {
    db.delete(notices).where(eq(notices.id, action.conflict_id)).run();
  } else if (action.type === 'add') {
    // What the server will fill in: the product's name, usual store and category.
    const product = findProduct(listProducts(db), action.name);
    const alias = product && normal(product.name) !== normal(action.name);
    upsert(db, {
      id: action.item_id,
      name: alias ? product.name : action.name,
      quantity: action.quantity ?? null,
      checked: false,
      place: action.place ?? product?.place ?? null,
      category: action.category ?? product?.category ?? null,
      inBasket: false,
    });
  } else {
    const where = eq(items.id, line(db, action.item_id));
    if (action.type === 'delete') {
      db.delete(items).where(where).run();
    } else {
      const item = db.select().from(items).where(where).get();
      if (!item) return;
      // As on the server: another store, or back on the list, means not ordered yet.
      const change = action.field === 'name' ? { name: action.value }
        : action.field === 'checked'
          ? { checked: action.value, ...(!action.value && { inBasket: false }) }
        : action.field === 'place'
          ? { place: action.value, ...(!samePlace(item.place, action.value) && { inBasket: false }) }
        : action.field === 'category' ? { category: action.value ?? null }
        : action.field === 'in_basket' ? { inBasket: action.value }
        : { quantity: action.value ?? null };
      db.update(items).set(change).where(where).run();
    }
  }
}

function upsert(db: Db, item: Item) {
  db.insert(items).values(item).onConflictDoUpdate({ target: items.id, set: item }).run();
}

function revision(db: Db): number {
  return Number(getMeta(db, 'since') ?? 0);
}

/** How much of the server's list an open form shows. */
export type Seen = { rev: number; history: string };

/** Changes each time the server's list replaces the phone's: revisions are not comparable across. */
function history(db: Db): string {
  return getMeta(db, 'history') ?? '0';
}

/** What a form opened on this item shows, to pass to `act` when it is saved. */
export function view(db: Db, itemId: string): Seen {
  // A queued change may hide a received value: as a delete, which covers every field.
  return { rev: baseRev(db, { type: 'delete', item_id: itemId }), history: history(db) };
}

/**
 * A change the user just made. `opId` must be unique, so it can be resent. `seen` is what an
 * open form showed, which may be older than the list now.
 */
export function act(db: Db, opId: string, action: Action, seen?: Seen) {
  db.transaction((tx) => {
    let base = baseRev(tx, action);
    if (seen) base = seen.history === history(tx) ? Math.min(base, seen.rev) : 0;
    tx.insert(outbox).values({ id: opId, baseRev: base, action }).run();
    show(tx, action);
  });
}

/** What to send now: every queued change (or the oldest `limit`), and the last one's `seq`. */
export function request(db: Db, limit?: number): { body: SyncRequest; sent: number } {
  const ops = queued(db).slice(0, limit);
  return {
    sent: ops.at(-1)?.seq ?? 0,
    body: {
      since: revision(db),
      cursor: getMeta(db, 'cursor') ?? '',
      ops: ops.map((op) => ({ ...op.action, id: op.id, base_rev: op.baseRev })),
      resync: getMeta(db, 'resync') === '1',
    },
  };
}

function receiveCatalog(db: Db, response: SyncResponse) {
  if (response.full) {
    db.delete(stores).run();
    db.delete(categories).run();
    db.delete(products).run();
  }
  for (const { category_order, schedule = null, once = null, ...rest } of response.stores) {
    const store = { ...rest, categoryOrder: category_order, schedule, once };
    db.insert(stores).values(store).onConflictDoUpdate({ target: stores.id, set: store }).run();
  }
  for (const { deleted, id, name = null, position } of response.categories) {
    const category = { id, name, position };
    if (deleted) db.delete(categories).where(eq(categories.id, id)).run();
    else {
      db.insert(categories).values(category)
        .onConflictDoUpdate({ target: categories.id, set: category }).run();
    }
  }
  for (const { deleted, category = null, ...rest } of response.products) {
    const product = { ...rest, category };
    if (deleted) db.delete(products).where(eq(products.id, rest.id)).run();
    else {
      db.insert(products).values(product)
        .onConflictDoUpdate({ target: products.id, set: product }).run();
    }
  }
}

/** Merges the answer to a `request` whose last change was `sent`. */
export function receive(db: Db, response: SyncResponse, sent: number) {
  db.transaction((tx) => {
    tx.delete(outbox).where(lte(outbox.seq, sent)).run();
    if (response.full) {
      // The server may have lost history: queued changes have seen nothing of its list, and
      // queued dismissals could close another notice.
      setMeta(tx, 'history', String(Number(history(tx)) + 1));
      tx.delete(items).run();
      tx.delete(aliases).run();
      tx.update(outbox).set({ baseRev: 0 }).run();
      for (const op of queued(tx)) {
        if (op.action.type === 'dismiss') tx.delete(outbox).where(eq(outbox.seq, op.seq)).run();
      }
    }
    for (const { alias, item_id } of response.aliases) {
      tx.delete(items).where(eq(items.id, alias)).run();
      tx.insert(aliases).values({ alias, itemId: item_id })
        .onConflictDoUpdate({ target: aliases.alias, set: { itemId: item_id } }).run();
    }
    for (const item of response.items) {
      if (item.deleted) tx.delete(items).where(eq(items.id, item.id)).run();
      else {
        upsert(tx, {
          id: item.id,
          name: item.name,
          quantity: item.quantity ?? null,
          checked: item.checked,
          place: item.place ?? null,
          category: item.category ?? null,
          inBasket: item.in_basket ?? false,
        });
      }
    }
    // A server not yet updated sends no catalog: ask for everything again once it is.
    if (response.stores) {
      receiveCatalog(tx, response);
      setMeta(tx, 'resync', '');
    }
    tx.delete(notices).run();
    for (const n of response.conflicts) {
      tx.insert(notices).values({
        id: n.id, itemId: n.item_id, kind: n.kind, theirs: n.theirs, by: n.by ?? null,
      }).run();
    }
    setMeta(tx, 'since', String(response.revision));
    setMeta(tx, 'cursor', response.cursor);
    // What is still queued stays on screen.
    for (const op of queued(tx)) show(tx, op.action);
  });
}
