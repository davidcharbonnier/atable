import { useState } from 'react';
import { Pressable, ScrollView, Text, TextInput, View } from 'react-native';
import { t } from '../i18n.ts';
import { db } from '../lib/device.ts';
import { samePlace } from '../lib/list.ts';
import { type Action, type Category, type Item, type Seen, type Store, view } from '../lib/store.ts';
import { useTheme } from '../theme.ts';
import { Chip } from './Chips.tsx';
import { categoryChoices, placeChoices } from './labels.ts';

type Props = {
  item: Item;
  stores: Store[];
  categories: Category[];
  act: (actions: Action[], seen?: Seen) => void;
  close: () => void;
};

export function ItemEditor({ item, stores, categories, act, close }: Props) {
  const { styles, colors } = useTheme();
  // As the form opened: a sync meanwhile must not turn an untouched field into a change, nor
  // let a change overwrite a value the user never saw.
  const [before] = useState(() => ({
    seen: view(db, item.id),
    name: item.name,
    amount: String(item.quantity?.amount ?? ''),
    unit: item.quantity?.unit ?? '',
    place: { store: item.place?.store, except: item.place?.except },
    category: item.category,
  }));
  const [name, setName] = useState(before.name);
  const [amount, setAmount] = useState(before.amount);
  const [unit, setUnit] = useState(before.unit);
  const [place, setPlace] = useState(before.place);
  const [category, setCategory] = useState(before.category);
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
    const set = (change: Extract<Action, { type: 'set' }>) => changes.push(change);
    if (name.trim() && name.trim() !== before.name) {
      set({ type: 'set', item_id: item.id, field: 'name', value: name.trim() });
    }
    if (changed) {
      const value = amount.trim() ? { amount: number, unit: unit.trim() || null } : null;
      set({ type: 'set', item_id: item.id, field: 'quantity', value });
    }
    if (!samePlace(place, before.place)) {
      set({ type: 'set', item_id: item.id, field: 'place', value: place });
    }
    if (category !== before.category) {
      set({ type: 'set', item_id: item.id, field: 'category', value: category });
    }
    act(changes, before.seen);
    close();
  }

  return (
    <ScrollView
      style={styles.editor}
      contentContainerStyle={styles.form}
      keyboardShouldPersistTaps="handled"
    >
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
      {stores.some((s) => !s.archived) && (
        <>
          <Text style={styles.dim}>{t.where}</Text>
          <View style={styles.chips}>
            {placeChoices(stores).map((choice) => (
              <Chip
                key={JSON.stringify(choice.place)}
                label={choice.label}
                selected={samePlace(choice.place, place)}
                onPress={() => setPlace({ store: choice.place.store, except: choice.place.except })}
              />
            ))}
          </View>
        </>
      )}
      <Text style={styles.dim}>{t.category}</Text>
      <View style={styles.chips}>
        {categoryChoices(categories).map((choice) => (
          <Chip
            key={choice.id ?? ''}
            label={choice.label}
            selected={choice.id === (category ?? null)}
            onPress={() => setCategory(choice.id)}
          />
        ))}
      </View>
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
    </ScrollView>
  );
}
