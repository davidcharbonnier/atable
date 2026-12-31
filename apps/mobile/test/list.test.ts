import assert from 'node:assert/strict';
import { test } from 'node:test';
import {
  orders, sections, suggestions, today, visibleIn, waits,
} from '../src/lib/list.ts';
import { parseItem } from '../src/lib/parse.ts';
import type { Item, Product, Store } from '../src/lib/store.ts';

const store = (id: string, more: Partial<Store> = {}): Store => ({
  id, name: id, categoryOrder: [], schedule: null, once: null, archived: false, ...more,
});
const item = (id: string, more: Partial<Item> = {}): Item => ({
  id, name: id, quantity: null, checked: false, place: null, category: null, inBasket: false,
  ...more,
});
// Deadline Sunday, delivery Monday. 2027-01-03 is a Sunday.
const lufa = store('lufa', { schedule: { deadline: 6, delivery: 0 } });
const on = (date: string) => today(new Date(`${date}T12:00:00`));

test('a store shows its lines and the anywhere ones that do not exclude it', () => {
  const stores = [lufa, store('iga'), store('gone', { archived: true })];
  const shows = (place: Item['place']) => visibleIn(place, lufa, stores);
  assert.equal(shows(null), true);
  assert.equal(shows({ store: 'lufa' }), true);
  assert.equal(shows({ store: 'iga' }), false);
  assert.equal(shows({ except: 'lufa' }), false);
  assert.equal(shows({ except: 'iga' }), true);
  // An archived store's lines can be bought anywhere.
  assert.equal(shows({ store: 'gone' }), true);
});

test('categories follow the store’s order, then the household’s', () => {
  const categories = ['produce', 'dairy', 'frozen'].map((id, position) =>
    ({ id, name: null, position }));
  const items = [
    item('peas', { category: 'frozen' }), item('milk', { category: 'dairy' }),
    item('kale', { category: 'produce' }), item('odd', { category: 'removed' }),
    item('done', { checked: true }),
  ];
  const ids = (s?: Store) => sections(items, categories, s).map((x) => x.data.map((i) => i.id));
  assert.deepEqual(ids(), [['kale'], ['milk'], ['peas'], ['odd']]);
  assert.deepEqual(ids(store('iga', { categoryOrder: ['frozen'] })),
    [['peas'], ['kale'], ['milk'], ['odd']]);
});

test('between the deadline and the delivery, what is not in the basket waits', () => {
  const line = item('milk', { place: { store: 'lufa' } });
  assert.equal(waits(line, lufa, on('2027-01-03')), false, 'the deadline day still counts');
  assert.equal(waits(line, lufa, on('2027-01-04')), true);
  assert.equal(waits({ ...line, inBasket: true }, lufa, on('2027-01-04')), false);
  assert.equal(waits(line, lufa, on('2027-01-05')), false, 'delivered: it is in the next order');
  assert.equal(waits(line, store('iga'), on('2027-01-04')), false);
  const next = orders(lufa, on('2027-01-04')).next!;
  assert.deepEqual([next.deadline, next.delivery], [on('2027-01-10'), on('2027-01-11')]);
});

test('a change for one week leaves the others alone', () => {
  // The week of 28 December: order by Saturday, delivery Tuesday.
  const changed = { ...lufa, once: { week: '2026-12-28', deadline: 5, delivery: 1 } };
  const next = orders(changed, on('2026-12-31')).next!;
  assert.deepEqual([next.deadline, next.delivery], [on('2027-01-02'), on('2027-01-05')]);
  assert.equal(orders(changed, on('2027-01-05')).pending?.delivery, on('2027-01-05'));
  assert.equal(orders(changed, on('2027-01-06')).next?.deadline, on('2027-01-10'));
});

test('a deadline moved across the week’s edge stays next to the usual one', () => {
  // Sunday 20 December moved to Monday the 21st, delivery Tuesday.
  const changed = { ...lufa, once: { week: '2026-12-14', deadline: 0, delivery: 1 } };
  const next = orders(changed, on('2026-12-17')).next!;
  assert.deepEqual([next.deadline, next.delivery], [on('2026-12-21'), on('2026-12-22')]);
  assert.equal(orders(changed, on('2026-12-22')).pending?.deadline, on('2026-12-21'));
  // Monday moved back to the Sunday before.
  const early = store('x', {
    schedule: { deadline: 0, delivery: 2 },
    once: { week: '2026-12-21', deadline: 6, delivery: 2 },
  });
  assert.equal(orders(early, on('2026-12-17')).next?.deadline, on('2026-12-20'));
});

test('frequent purchases are suggested when they are not on the list', () => {
  const product = (name: string, purchases: number, aliases: string[] = []): Product =>
    ({ id: name, name, aliases, place: null, category: null, purchases });
  const products = [product('Lait', 5, ['milk']), product('Pain', 9), product('Sel', 1)];
  const names = (typed: string, items: Item[] = []) =>
    suggestions(products, items, typed).map((p) => p.name);
  assert.deepEqual(names(''), ['Pain', 'Lait']);
  assert.deepEqual(names('', [item('Pain')]), ['Lait']);
  assert.deepEqual(names('mil'), ['Lait']);
  assert.deepEqual(names('s'), ['Sel']);
});

test('quantities are read from what is typed', () => {
  const read = (text: string) => {
    const { name, quantity } = parseItem(text);
    return [quantity?.amount, quantity?.unit, name];
  };
  assert.deepEqual(read('2 L milk'), [2, 'L', 'milk']);
  assert.deepEqual(read('2 L de lait'), [2, 'L', 'lait']);
  assert.deepEqual(read('1,5 tasses de farine'), [1.5, 'tasse', 'farine']);
  assert.deepEqual(read('2 cups of rice'), [2, 'cup', 'rice']);
  assert.deepEqual(read("500 g d'olives"), [500, 'g', 'olives']);
  assert.deepEqual(read('3 lb boeuf'), [3, 'lb', 'boeuf']);
  assert.deepEqual(read('2 lait de soya'), [2, null, 'lait de soya']);
  assert.deepEqual(read('pain'), [undefined, undefined, 'pain']);
});
