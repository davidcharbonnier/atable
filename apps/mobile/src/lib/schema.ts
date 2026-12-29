import { integer, sqliteTable, text } from 'drizzle-orm/sqlite-core';

export const items = sqliteTable('items', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  quantity: text('quantity', { mode: 'json' }).$type<{ amount: number; unit?: string | null }>(),
  checked: integer('checked', { mode: 'boolean' }).notNull(),
});

/** IDs the server merged into another line. */
export const aliases = sqliteTable('aliases', {
  alias: text('alias').primaryKey(),
  itemId: text('item_id').notNull(),
});

/** Changes the server has not confirmed, oldest first. */
export const outbox = sqliteTable('outbox', {
  seq: integer('seq').primaryKey({ autoIncrement: true }),
  id: text('id').notNull(),
  baseRev: integer('base_rev').notNull(),
  action: text('action', { mode: 'json' }).notNull(),
});

export const notices = sqliteTable('notices', {
  id: integer('id').primaryKey(),
  itemId: text('item_id').notNull(),
  kind: text('kind').notNull(),
  theirs: text('theirs', { mode: 'json' }),
  by: text('by'),
});

export const meta = sqliteTable('meta', {
  key: text('key').primaryKey(),
  value: text('value').notNull(),
});

/** One entry per schema version. Never edit a released one: add another. */
export const migrations = [
  `CREATE TABLE items (id TEXT PRIMARY KEY, name TEXT NOT NULL, quantity TEXT,
     checked INTEGER NOT NULL);
   CREATE TABLE aliases (alias TEXT PRIMARY KEY, item_id TEXT NOT NULL);
   CREATE TABLE outbox (seq INTEGER PRIMARY KEY AUTOINCREMENT, id TEXT NOT NULL,
     base_rev INTEGER NOT NULL, action TEXT NOT NULL);
   CREATE TABLE notices (id INTEGER PRIMARY KEY, item_id TEXT NOT NULL, kind TEXT NOT NULL,
     theirs TEXT, "by" TEXT);
   CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL);`,
];
