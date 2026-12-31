// What the list screen shows: which lines belong to a store, in which order, and when a store's
// next order closes. Nothing here touches the database.
import type { Category, Item, Place, Product, Store } from './store.ts';

/** Names that differ only by case or spacing are the same, as on the server. */
export function normal(name: string): string {
  return name.trim().split(/\s+/).join(' ').toLowerCase();
}

export function findProduct(products: Product[], name: string): Product | undefined {
  const wanted = normal(name);
  return products.find((p) => [p.name, ...p.aliases].some((n) => normal(n) === wanted));
}

/** The same stores, whether for this time only or not. */
export function samePlace(a: Place | null | undefined, b: Place | null | undefined): boolean {
  return (a?.store ?? null) === (b?.store ?? null) && (a?.except ?? null) === (b?.except ?? null);
}

/** The store a line is for. An archived or unknown store no longer counts. */
export function storeOf(place: Place | null | undefined, stores: Store[]): Store | undefined {
  return stores.find((s) => s.id === place?.store && !s.archived);
}

/** In a store, its own lines and the "anywhere" ones that do not exclude it. */
export function visibleIn(place: Place | null | undefined, store: Store, stores: Store[]): boolean {
  const own = storeOf(place, stores);
  return own ? own.id === store.id : place?.except !== store.id;
}

/** The categories in the order they are met, in one store or in general. */
export function categoryOrder(categories: Category[], store?: Store): Category[] {
  const rank = (c: Category) => {
    const at = store?.categoryOrder.indexOf(c.id) ?? -1;
    return at < 0 ? Number.MAX_SAFE_INTEGER : at;
  };
  return [...categories].sort((a, b) => rank(a) - rank(b) || a.position - b.position);
}

export type Section = { category: Category | null; data: Item[] };

/** Lines to buy, grouped by category. Those without one come last. */
export function sections(items: Item[], categories: Category[], store?: Store): Section[] {
  const known = new Set(categories.map((c) => c.id));
  return [...categoryOrder(categories, store), null]
    .map((category) => ({
      category,
      data: items.filter((i) => !i.checked &&
        (category ? i.category === category.id : !i.category || !known.has(i.category))),
    }))
    .filter((section) => section.data.length > 0);
}

/** What to offer under the input: frequent purchases, or names matching what is typed. */
export function suggestions(products: Product[], items: Item[], typed: string, limit = 8) {
  const wanted = normal(typed);
  const listed = new Set(items.filter((i) => !i.checked).map((i) => normal(i.name)));
  return products
    .filter((p) => !listed.has(normal(p.name)) && (wanted
      ? [p.name, ...p.aliases].some((n) => normal(n).includes(wanted))
      : p.purchases >= 2))
    .sort((a, b) => b.purchases - a.purchases || a.name.localeCompare(b.name))
    .slice(0, limit);
}

// Dates are whole days since 1970, so that no clock change moves them.
const DAY_MS = 86_400_000;

export function today(now = new Date()): number {
  return Date.UTC(now.getFullYear(), now.getMonth(), now.getDate()) / DAY_MS;
}

/** 0 for Monday. 1970 started on a Thursday. */
function weekday(day: number): number {
  return (day + 3) % 7;
}

export function toDate(day: number): Date {
  const utc = new Date(day * DAY_MS);
  return new Date(utc.getUTCFullYear(), utc.getUTCMonth(), utc.getUTCDate());
}

export type Order = { week: string; deadline: number; delivery: number };

/** The order of the week starting on `monday`. */
function orderOf(store: Store, monday: number): Order | undefined {
  if (!store.schedule) return undefined;
  const week = new Date(monday * DAY_MS).toISOString().slice(0, 10);
  const usual = store.schedule.deadline;
  const days = store.once?.week === week ? store.once : store.schedule;
  // A changed deadline is the chosen weekday closest to the usual one, so Sunday moved to
  // Monday is the day after, not six days before.
  const deadline = monday + usual + ((days.deadline - usual + 10) % 7) - 3;
  return { week, deadline, delivery: deadline + ((days.delivery - days.deadline + 7) % 7) };
}

/**
 * `pending`: the order whose deadline has passed and which is not delivered yet. `next`: the one
 * that can still be added to, until the end of its deadline day.
 */
export function orders(store: Store, day = today()): { pending?: Order; next?: Order } {
  const monday = day - weekday(day);
  const near = [-14, -7, 0, 7, 14].flatMap((offset) => orderOf(store, monday + offset) ?? []);
  return {
    pending: near.find((o) => o.deadline < day && day <= o.delivery),
    next: near.find((o) => o.deadline >= day),
  };
}

/** Not ordered in time for the coming delivery. */
export function waits(item: Item, store: Store | undefined, day = today()): boolean {
  return !!store && !item.checked && !item.inBasket && !!orders(store, day).pending;
}
