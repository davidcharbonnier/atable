import { useState } from 'react';
import { Pressable, ScrollView, SectionList, Text, TextInput, View } from 'react-native';
import { t } from '../i18n.ts';
import { db, newId } from '../lib/device.ts';
import {
  findProduct, normal, orders, sections, storeOf, suggestions, today, visibleIn, waits,
} from '../lib/list.ts';
import { formatQuantity, parseItem } from '../lib/parse.ts';
import {
  type Action, type Category, getMeta, type Item, type Notice, type Product, type Quantity,
  type Seen, setMeta, type Store,
} from '../lib/store.ts';
import { useTheme } from '../theme.ts';
import { Chip } from './Chips.tsx';
import { ItemEditor } from './ItemEditor.tsx';
import { categoryName, dayName, placeName } from './labels.ts';
import { NoticeCard } from './Notices.tsx';

type Props = {
  items: Item[];
  stores: Store[];
  categories: Category[];
  products: Product[];
  notices: Notice[];
  act: (actions: Action[], seen?: Seen) => void;
};

export function ListScreen({ items, stores, categories, products, notices, act }: Props) {
  const { styles, colors } = useTheme();
  const [text, setText] = useState('');
  const [storeId, setStoreId] = useState(() => getMeta(db, 'store') ?? '');
  // The item as it was tapped. Its form sits above the list, whose rows stay live: the form
  // hides nothing and survives its line being merged or deleted.
  const [editing, setEditing] = useState<Item | null>(null);

  const active = stores.filter((s) => !s.archived);
  // The store being shopped, if any.
  const here = active.find((s) => s.id === storeId);
  const shown = here ? items.filter((i) => visibleIn(i.place, here, stores)) : items;
  const bought = shown.filter((i) => i.checked);
  const day = today();
  const order = here && orders(here, day);
  const parsed = parseItem(text);

  function choose(id: string) {
    setStoreId(id);
    setMeta(db, 'store', id);
  }

  // Deleting from a notice also closes that line's form: a later save would be ignored.
  function answer(actions: Action[]) {
    if (actions.some((a) => a.type === 'delete' && a.item_id === editing?.id)) setEditing(null);
    act(actions);
  }

  function add(name: string, quantity: Quantity | null) {
    if (!name) return;
    // Added while shopping a store its line would not show in: here, this time.
    const product = findProduct(products, name);
    const listed = items.find((i) => !i.checked && (product
      ? findProduct(products, i.name) === product
      : normal(i.name) === normal(name)));
    const place = here && !visibleIn(listed ? listed.place : product?.place, here, stores)
      ? { store: here.id, once: true }
      : undefined;
    act([{ type: 'add', item_id: newId(), name, quantity, place }]);
    setText('');
  }

  const set = (item: Item, change: Extract<Action, { type: 'set' }>) => act([change]);

  const row = (item: Item) => {
    const store = storeOf(item.place, stores);
    const waiting = waits(item, store, day);
    const detail = [
      here ? null : placeName(item.place, stores),
      waiting ? t.nextOrder : null,
    ].filter(Boolean).join(' · ');
    return (
      <View style={styles.row}>
        <Pressable
          accessibilityRole="checkbox"
          accessibilityState={{ checked: item.checked }}
          accessibilityLabel={item.name}
          hitSlop={12}
          style={[styles.box, item.checked && styles.boxOn]}
          onPress={() =>
            set(item, { type: 'set', item_id: item.id, field: 'checked', value: !item.checked })
          }
        >
          {item.checked && <Text style={styles.tick}>✓</Text>}
        </Pressable>
        <Pressable style={styles.grow} onPress={() => setEditing(item)}>
          <Text style={[styles.text, item.checked && styles.done]}>{item.name}</Text>
          {!!detail && <Text style={styles.dim}>{detail}</Text>}
          {waiting && (
            <Pressable
              accessibilityRole="button"
              onPress={() => set(item, {
                type: 'set', item_id: item.id, field: 'place',
                value: { except: store!.id, once: true },
              })}
            >
              <Text style={styles.link}>{t.sooner}</Text>
            </Pressable>
          )}
        </Pressable>
        <Text style={styles.dim}>{formatQuantity(item.quantity)}</Text>
        {store?.schedule && !item.checked && (
          <Chip
            label={t.basket}
            selected={item.inBasket}
            onPress={() => set(item, {
              type: 'set', item_id: item.id, field: 'in_basket', value: !item.inBasket,
            })}
          />
        )}
      </View>
    );
  };

  const data = [
    ...sections(shown, categories, here).map((s) => ({
      key: s.category?.id ?? '', title: categoryName(s.category), data: s.data,
    })),
    ...(bought.length ? [{ key: 'bought', title: t.boughtSection, data: bought }] : []),
  ];
  const offered = suggestions(products, items, parsed.name);

  return (
    <View style={styles.grow}>
      <View style={styles.row}>
        <TextInput
          style={[styles.input, styles.grow]}
          value={text}
          onChangeText={setText}
          onSubmitEditing={() => add(parsed.name, parsed.quantity)}
          submitBehavior="submit"
          placeholder={t.addPlaceholder}
          placeholderTextColor={colors.dim}
        />
        <Pressable
          style={styles.button}
          accessibilityRole="button"
          onPress={() => add(parsed.name, parsed.quantity)}
        >
          <Text style={styles.buttonText}>{t.add}</Text>
        </Pressable>
      </View>
      {offered.length > 0 && (
        <View>
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            contentContainerStyle={styles.chipBar}
          >
            {offered.map((p) => (
              <Chip key={p.id} label={`+ ${p.name}`} onPress={() => add(p.name, parsed.quantity)} />
            ))}
          </ScrollView>
        </View>
      )}
      {active.length > 0 && (
        <View>
          <ScrollView
            horizontal
            showsHorizontalScrollIndicator={false}
            keyboardShouldPersistTaps="handled"
            contentContainerStyle={styles.chipBar}
          >
            <Chip label={t.all} selected={!here} onPress={() => choose('')} />
            {active.map((s) => (
              <Chip key={s.id} label={s.name} selected={s === here} onPress={() => choose(s.id)} />
            ))}
          </ScrollView>
        </View>
      )}
      {order?.pending && (
        <Text style={[styles.dim, styles.section]}>
          {`${t.awaiting} : ${dayName(order.pending.delivery)}`}
        </Text>
      )}
      {order?.next && (
        <Text style={[styles.dim, styles.section]}>
          {`${t.orderBy} ${dayName(order.next.deadline)} · ${t.delivery} ${dayName(order.next.delivery)}`}
        </Text>
      )}
      {editing && (
        <ItemEditor
          key={editing.id}
          item={editing}
          stores={stores}
          categories={categories}
          act={act}
          close={() => setEditing(null)}
        />
      )}
      <SectionList
        sections={data}
        keyExtractor={(item) => item.id}
        keyboardShouldPersistTaps="handled"
        ListHeaderComponent={
          <>
            {notices.map((notice) => {
              // A notice can be about a line this phone no longer shows.
              const item = items.find((i) => i.id === notice.itemId);
              return item && (
                <NoticeCard
                  key={notice.id}
                  notice={notice}
                  item={item}
                  stores={stores}
                  categories={categories}
                  act={answer}
                />
              );
            })}
          </>
        }
        ListEmptyComponent={<Text style={[styles.dim, styles.form]}>{t.empty}</Text>}
        renderSectionHeader={({ section }) => (
          <View style={styles.section}>
            <Text style={styles.sectionTitle}>{section.title}</Text>
            {section.key === 'bought' && (
              <Pressable
                accessibilityRole="button"
                onPress={() => act(bought.map((i) => ({ type: 'delete', item_id: i.id })))}
              >
                <Text style={styles.link}>{t.removeBought}</Text>
              </Pressable>
            )}
          </View>
        )}
        renderItem={({ item }) => row(item)}
      />
    </View>
  );
}
