import { integer, sqliteTable, text } from 'drizzle-orm/sqlite-core';
import type { components } from './api-types.ts';

type Schemas = components['schemas'];

export const items = sqliteTable('items', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  quantity: text('quantity', { mode: 'json' }).$type<{ amount: number; unit?: string | null }>(),
  checked: integer('checked', { mode: 'boolean' }).notNull(),
  place: text('place', { mode: 'json' }).$type<Schemas['Place']>(),
  category: text('category'),
  inBasket: integer('in_basket', { mode: 'boolean' }).notNull().default(false),
});

export const stores = sqliteTable('stores', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  categoryOrder: text('category_order', { mode: 'json' }).$type<string[]>().notNull(),
  schedule: text('schedule', { mode: 'json' }).$type<Schemas['Schedule']>(),
  once: text('once', { mode: 'json' }).$type<Schemas['WeekSchedule']>(),
  archived: integer('archived', { mode: 'boolean' }).notNull(),
});

export const categories = sqliteTable('categories', {
  id: text('id').primaryKey(),
  name: text('name'),
  position: integer('position').notNull(),
});

export const products = sqliteTable('products', {
  id: text('id').primaryKey(),
  name: text('name').notNull(),
  aliases: text('aliases', { mode: 'json' }).$type<string[]>().notNull(),
  place: text('place', { mode: 'json' }).$type<Schemas['Place']>(),
  category: text('category'),
  purchases: integer('purchases').notNull(),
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
  // The list is asked for again: it may hold stores and categories this phone ignored.
  `ALTER TABLE items ADD COLUMN place TEXT;
   ALTER TABLE items ADD COLUMN category TEXT;
   ALTER TABLE items ADD COLUMN in_basket INTEGER NOT NULL DEFAULT 0;
   CREATE TABLE stores (id TEXT PRIMARY KEY, name TEXT NOT NULL, category_order TEXT NOT NULL,
     schedule TEXT, once TEXT, archived INTEGER NOT NULL);
   CREATE TABLE categories (id TEXT PRIMARY KEY, name TEXT, position INTEGER NOT NULL);
   CREATE TABLE products (id TEXT PRIMARY KEY, name TEXT NOT NULL, aliases TEXT NOT NULL,
     place TEXT, category TEXT, purchases INTEGER NOT NULL);
   INSERT INTO meta (key, value) VALUES ('resync', '1');`,
];
