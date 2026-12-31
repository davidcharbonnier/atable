import { t } from '../i18n.ts';
import { categoryOrder, storeOf, toDate } from '../lib/list.ts';
import type { Category, Place, Store } from '../lib/store.ts';

/** A starting category has no name of its own: it follows the phone's language. */
export function categoryName(category: Category | null | undefined): string {
  if (!category) return t.noCategory;
  return category.name ?? t.seeded[category.id] ?? category.id;
}

/** Empty for "anywhere". */
export function placeName(place: Place | null | undefined, stores: Store[]): string {
  const own = storeOf(place, stores);
  if (own) return own.name;
  const except = storeOf({ store: place?.except }, stores);
  return except ? `${t.anywhereBut} ${except.name}` : '';
}

/** Every place a line can have. */
export function placeChoices(stores: Store[]): { label: string; place: Place }[] {
  const active = stores.filter((s) => !s.archived);
  return [
    { label: t.anywhere, place: {} },
    ...active.map((s) => ({ label: s.name, place: { store: s.id } })),
    ...active.map((s) => ({ label: `${t.anywhereBut} ${s.name}`, place: { except: s.id } })),
  ];
}

export function categoryChoices(categories: Category[]) {
  return [null, ...categoryOrder(categories)].map((c) => ({
    id: c?.id ?? null,
    label: categoryName(c),
  }));
}

export function dayName(day: number): string {
  return toDate(day).toLocaleDateString([], { weekday: 'short', day: 'numeric', month: 'short' });
}
