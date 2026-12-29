import { Pressable, Text, View } from 'react-native';
import { t } from '../i18n.ts';
import { formatQuantity } from '../lib/parse.ts';
import type { Action, Item, Notice, Quantity } from '../lib/store.ts';
import { useTheme } from '../theme.ts';

type Choice = { label: string; change?: Action };

/** What the notice says, and the choices besides leaving things as they are. */
function describe(notice: Notice, item: Item): { text: string; choices: Choice[] } {
  const who = notice.by ?? t.someone;
  const id = item.id;
  const show = (value: unknown) =>
    notice.kind === 'quantity' || notice.kind === 'bought_quantity'
      ? formatQuantity(value as Quantity | null) || t.empty_value
      : notice.kind === 'checked' ? (value ? t.bought : t.toBuy) : String(value);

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
  const current = item[notice.kind as 'name' | 'quantity' | 'checked'];
  const change = { type: 'set', item_id: id, field: notice.kind, value: notice.theirs } as Action;
  return {
    text: `${item.name}: ${who} ${t.set} ${show(current)}, ${t.youSet} ${show(notice.theirs)}.`,
    choices: [
      { label: `${t.keep} ${show(current)}` },
      { label: `${t.use} ${show(notice.theirs)}`, change },
    ],
  };
}

type Props = { notice: Notice; item: Item; act: (actions: Action[]) => void };

export function NoticeCard({ notice, item, act }: Props) {
  const { styles } = useTheme();
  const { text, choices } = describe(notice, item);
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
