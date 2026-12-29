import assert from 'node:assert/strict';
import { test } from 'node:test';
import { chooseAddress } from '../src/lib/address.ts';
import { parseItem } from '../src/lib/parse.ts';

const addresses = {
  home: 'http://192.168.1.10:8080/',
  external: 'https://ha.example.ts.net:8443',
  networks: ['Maison'],
};

test('the home address is used only on a named network', () => {
  assert.equal(chooseAddress(addresses, 'Maison'), 'http://192.168.1.10:8080');
  for (const ssid of ['Café', null, '<unknown ssid>']) {
    assert.equal(chooseAddress(addresses, ssid), 'https://ha.example.ts.net:8443');
  }
});

test('away from home, nothing is sent in clear', () => {
  assert.equal(chooseAddress({ ...addresses, external: 'http://192.168.1.10:8080' }, 'Café'), null);
  assert.equal(chooseAddress({ ...addresses, external: '' }, null), null);
});

test('a quantity and a unit are split from the name', () => {
  assert.deepEqual(parseItem('2 L milk'), { name: 'milk', quantity: { amount: 2, unit: 'L' } });
  assert.deepEqual(parseItem('1,5kg farine'), { name: 'farine', quantity: { amount: 1.5, unit: 'kg' } });
  assert.deepEqual(parseItem('6 eggs'), { name: 'eggs', quantity: { amount: 6, unit: null } });
  assert.deepEqual(parseItem('3 lemons'), { name: 'lemons', quantity: { amount: 3, unit: null } });
  assert.deepEqual(parseItem(' 7up '), { name: '7up', quantity: null });
  const huge = `${'9'.repeat(400)} eggs`;
  assert.deepEqual(parseItem(huge), { name: huge, quantity: null });
});
