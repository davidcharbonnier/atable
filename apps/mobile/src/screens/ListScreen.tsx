import { useState } from 'react';
import { FlatList, Pressable, Text, TextInput, View } from 'react-native';
import { t } from '../i18n.ts';
import { db, newId } from '../lib/device.ts';
import { formatQuantity, parseItem } from '../lib/parse.ts';
import { type Action, type Item, type Notice, type Seen, view } from '../lib/store.ts';
import { useTheme } from '../theme.ts';
import { NoticeCard } from './Notices.tsx';

type Props = {
  items: Item[];
  notices: Notice[];
  act: (actions: Action[], seen?: Seen) => void;
};

export function ListScreen({ items, notices, act }: Props) {
  const { styles, colors } = useTheme();
  const [text, setText] = useState('');
  // The item as it was tapped. Its form sits above the list, whose rows stay live: the form
  // hides nothing and survives its line being merged or deleted.
  const [editing, setEditing] = useState<Item | null>(null);

  // Deleting from a notice also closes that line's form: a later save would be ignored.
  function answer(actions: Action[]) {
    if (actions.some((a) => a.type === 'delete' && a.item_id === editing?.id)) setEditing(null);
    act(actions);
  }

  function add() {
    const { name, quantity } = parseItem(text);
    if (!name) return;
    act([{ type: 'add', item_id: newId(), name, quantity }]);
    setText('');
  }

  // Still to buy first; the order otherwise never jumps around.
  const sorted = [...items].sort((a, b) => Number(a.checked) - Number(b.checked));

  return (
    <View style={styles.grow}>
      <View style={styles.row}>
        <TextInput
          style={[styles.input, styles.grow]}
          value={text}
          onChangeText={setText}
          onSubmitEditing={add}
          submitBehavior="submit"
          placeholder={t.addPlaceholder}
          placeholderTextColor={colors.dim}
        />
        <Pressable style={styles.button} accessibilityRole="button" onPress={add}>
          <Text style={styles.buttonText}>{t.add}</Text>
        </Pressable>
      </View>
      {editing && (
        <Editor key={editing.id} item={editing} act={act} close={() => setEditing(null)} />
      )}
      <FlatList
        data={sorted}
        keyExtractor={(item) => item.id}
        keyboardShouldPersistTaps="handled"
        ListHeaderComponent={
          <>
            {notices.map((notice) => {
              // A notice can be about a line this phone no longer shows.
              const item = items.find((i) => i.id === notice.itemId);
              return item && <NoticeCard key={notice.id} notice={notice} item={item} act={answer} />;
            })}
          </>
        }
        ListEmptyComponent={<Text style={[styles.dim, styles.form]}>{t.empty}</Text>}
        renderItem={({ item }) => (
          <View style={styles.row}>
            <Pressable
              accessibilityRole="checkbox"
              accessibilityState={{ checked: item.checked }}
              accessibilityLabel={item.name}
              hitSlop={12}
              style={[styles.box, item.checked && styles.boxOn]}
              onPress={() =>
                act([{ type: 'set', item_id: item.id, field: 'checked', value: !item.checked }])
              }
            >
              {item.checked && <Text style={styles.tick}>✓</Text>}
            </Pressable>
            <Pressable style={styles.grow} onPress={() => setEditing(item)}>
              <Text style={[styles.text, item.checked && styles.done]}>{item.name}</Text>
            </Pressable>
            <Text style={styles.dim}>{formatQuantity(item.quantity)}</Text>
          </View>
        )}
      />
    </View>
  );
}

type EditorProps = { item: Item; act: Props['act']; close: () => void };

function Editor({ item, act, close }: EditorProps) {
  const { styles, colors } = useTheme();
  // As the form opened: a sync meanwhile must not turn an untouched field into a change, nor
  // let a change overwrite a value the user never saw.
  const [before] = useState(() => ({
    seen: view(db, item.id),
    name: item.name,
    amount: String(item.quantity?.amount ?? ''),
    unit: item.quantity?.unit ?? '',
  }));
  const [name, setName] = useState(before.name);
  const [amount, setAmount] = useState(before.amount);
  const [unit, setUnit] = useState(before.unit);
  const [invalid, setInvalid] = useState(false);

  // Only what the user touched is sent: an untouched field must not conflict.
  function save() {
    const changes: Action[] = [];
    const changed = amount !== before.amount || unit !== before.unit;
    const number = Number(amount.replace(',', '.'));
    const unitAlone = !amount.trim() && !!unit.trim();
    if (changed && (unitAlone || !(Number.isFinite(number) && number >= 0))) {
      return setInvalid(true);
    }
    if (name.trim() && name.trim() !== before.name) {
      changes.push({ type: 'set', item_id: item.id, field: 'name', value: name.trim() });
    }
    if (changed) {
      const value = amount.trim() ? { amount: number, unit: unit.trim() || null } : null;
      changes.push({ type: 'set', item_id: item.id, field: 'quantity', value });
    }
    act(changes, before.seen);
    close();
  }

  return (
    <View style={styles.form}>
      <TextInput style={styles.input} value={name} onChangeText={setName} accessibilityLabel={t.name} />
      <View style={styles.actions}>
        <TextInput
          style={[styles.input, styles.grow]}
          value={amount}
          onChangeText={(text) => (setAmount(text), setInvalid(false))}
          keyboardType="decimal-pad"
          placeholder={t.quantity}
          placeholderTextColor={colors.dim}
        />
        <TextInput
          style={[styles.input, styles.grow]}
          value={unit}
          onChangeText={(text) => (setUnit(text), setInvalid(false))}
          autoCapitalize="none"
          placeholder={t.unit}
          placeholderTextColor={colors.dim}
        />
      </View>
      {invalid && <Text style={styles.text}>{t.badQuantity}</Text>}
      <View style={styles.actions}>
        <Pressable accessibilityRole="button" onPress={save}>
          <Text style={styles.link}>{t.save}</Text>
        </Pressable>
        <Pressable accessibilityRole="button" onPress={close}>
          <Text style={styles.link}>{t.cancel}</Text>
        </Pressable>
        <Pressable
          accessibilityRole="button"
          onPress={() => (act([{ type: 'delete', item_id: item.id }], before.seen), close())}
        >
          <Text style={styles.link}>{t.delete}</Text>
        </Pressable>
      </View>
    </View>
  );
}
