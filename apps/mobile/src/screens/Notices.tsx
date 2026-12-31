import { Pressable, Text, View } from 'react-native';
import { t } from '../i18n.ts';
import { formatQuantity } from '../lib/parse.ts';
import type { Action, Category, Item, Notice, Place, Quantity, Store } from '../lib/store.ts';
import { useTheme } from '../theme.ts';
import { categoryName, placeName } from './labels.ts';

type Choice = { label: string; change?: Action };

/** What the notice says, and the choices besides leaving things as they are. */
function describe(
  notice: Notice,
  item: Item,
  stores: Store[],
  categories: Category[],
): { text: string; choices: Choice[] } {
  const who = notice.by ?? t.someone;
  const id = item.id;
  const show = (value: unknown) => {
    switch (notice.kind) {
      case 'quantity':
      case 'bought_quantity':
        return formatQuantity(value as Quantity | null) || t.empty_value;
      case 'checked': return value ? t.bought : t.toBuy;
      case 'in_basket': return value ? t.inBasket : t.notInBasket;
      case 'place': return placeName(value as Place | null, stores) || t.anywhere;
      case 'category': return categoryName(categories.find((c) => c.id === value));
      default: return String(value);
    }
  };

  if (notice.kind === 'delete') {
    return {
      text: `${item.name} ${t.deleteRefused}`,
      choices: [{ label: t.keep }, { label: t.deleteAnyway, change: { type: 'delete', item_id: id } }],
    };
  }
  if (notice.kind === 'bought_quantity') {
    return { text: `${item.name}: ${t.newQuantity} ${show(notice.theirs)}.`, choices: [{ label: t.ok }] };
  }
  if (notice.kind === 'checked' && notice.theirs === false) {
    return {
      text: `${item.name} ${t.addedAgain}`,
      choices: [
        { label: t.leaveBought },
        { label: t.putBack, change: { type: 'set', item_id: id, field: 'checked', value: false } },
      ],
    };
  }
  const current = notice.kind === 'in_basket'
    ? item.inBasket
    : item[notice.kind as 'name' | 'quantity' | 'checked' | 'place' | 'category'];
  const change = { type: 'set', item_id: id, field: notice.kind, value: notice.theirs } as Action;
  return {
    text: `${item.name}: ${who} ${t.set} ${show(current)}, ${t.youSet} ${show(notice.theirs)}.`,
    choices: [
      { label: `${t.keep} ${show(current)}` },
      { label: `${t.use} ${show(notice.theirs)}`, change },
    ],
  };
}

type Props = {
  notice: Notice;
  item: Item;
  stores: Store[];
  categories: Category[];
  act: (actions: Action[]) => void;
};

export function NoticeCard({ notice, item, stores, categories, act }: Props) {
  const { styles } = useTheme();
  const { text, choices } = describe(notice, item, stores, categories);
  const dismiss: Action = { type: 'dismiss', conflict_id: notice.id };
  return (
    <View style={styles.notice}>
      <Text style={styles.text}>{text}</Text>
      <View style={styles.actions}>
        {choices.map(({ label, change }) => (
          <Pressable
            key={label}
            accessibilityRole="button"
            onPress={() => act(change ? [change, dismiss] : [dismiss])}
          >
            <Text style={styles.link}>{label}</Text>
          </Pressable>
        ))}
      </View>
    </View>
  );
}
