import type { Quantity } from './store.ts';

/** "2 L milk" → 2 L of milk. A name alone has no quantity. */
export function parseItem(text: string): { name: string; quantity: Quantity | null } {
  const match = /^\s*(\d+(?:[.,]\d+)?)\s*(?:(ml|cl|l|g|kg|lb|oz|tasses?|cups?)(?=\s)|x(?=\s))?\s+(\S.*)$/i.exec(text);
  // Too many digits to be a quantity: an infinite one would be refused by the server for ever.
  if (!match || !Number.isFinite(Number(match[1]?.replace(',', '.')))) return { name: text.trim(), quantity: null };
  const [, amount = '', typed, rest = ''] = match;
  const unit = typed?.toLowerCase().replace(/^(tasse|cup)s$/, '$1');
  // "2 L de lait" is lait, "1 cup of rice" is rice.
  const name = unit ? rest.replace(/^(de\s+|d['’]|of\s+)(?=\S)/i, '') : rest;
  return {
    name: name.trim(),
    quantity: {
      amount: Number(amount.replace(',', '.')),
      unit: unit ? (unit === 'l' ? 'L' : unit) : null,
    },
  };
}

export function formatQuantity(quantity: Quantity | null | undefined): string {
  if (!quantity) return '';
  return quantity.unit ? `${quantity.amount} ${quantity.unit}` : `${quantity.amount}`;
}
