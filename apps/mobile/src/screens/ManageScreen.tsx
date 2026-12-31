// Stores, categories and products. Changed online only, so nothing here needs a queue.
import { useRef, useState } from 'react';
import { Alert, Pressable, ScrollView, Text, TextInput, View } from 'react-native';
import { t } from '../i18n.ts';
import { newId } from '../lib/device.ts';
import type { CatalogResult } from '../lib/client.ts';
import { categoryOrder, normal, orders, samePlace } from '../lib/list.ts';
import type { CatalogChange, Category, Product, Store } from '../lib/store.ts';
import { useTheme } from '../theme.ts';
import { Chip } from './Chips.tsx';
import { categoryChoices, categoryName, dayName, placeChoices } from './labels.ts';

type Save = (change: CatalogChange) => Promise<boolean>;

type Props = {
  stores: Store[];
  categories: Category[];
  products: Product[];
  change: (change: CatalogChange) => Promise<CatalogResult>;
};

/** How many products are listed at once: the search finds the others. */
const SHOWN = 40;

export function ManageScreen({ stores, categories, products, change }: Props) {
  const { styles } = useTheme();
  const [tab, setTab] = useState<'stores' | 'categories' | 'products'>('stores');
  const [open, setOpen] = useState('');
  const [message, setMessage] = useState('');

  const save: Save = async (body) => {
    setMessage('');
    const result = await change(body).catch(() => 'error' as const);
    if (result === 'ok') return true;
    setMessage(result === 'taken' ? t.nameTaken : t[result]);
    return false;
  };

  const store = stores.find((s) => s.id === open);
  const product = products.find((p) => p.id === open);
  const close = () => (setOpen(''), setMessage(''));

  return (
    <View style={styles.grow}>
      <View style={styles.chipBar}>
        <View style={styles.chips}>
          {(['stores', 'categories', 'products'] as const).map((name) => (
            <Chip key={name} label={t[name]} selected={tab === name}
              onPress={() => (setTab(name), close())} />
          ))}
        </View>
        <Text style={styles.dim}>{t.onlineOnly}</Text>
        {!!message && <Text style={styles.text}>{message}</Text>}
      </View>
      <ScrollView contentContainerStyle={styles.form} keyboardShouldPersistTaps="handled">
        {tab === 'stores' && (store ? (
          <StoreForm key={store.id} store={store} categories={categories} save={save}
            close={close} />
        ) : (
          <>
            {stores.map((s) => (
              <Pressable key={s.id} accessibilityRole="button" onPress={() => setOpen(s.id)}>
                <Text style={styles.link}>
                  {s.archived ? `${s.name} (${t.archived})` : s.name}
                </Text>
              </Pressable>
            ))}
            <NewEntry placeholder={t.newStore}
              add={(name, id) => save({ type: 'store', id, name, archived: false })} />
          </>
        ))}
        {tab === 'categories' && <Categories categories={categories} save={save} />}
        {tab === 'products' && (product ? (
          <ProductForm key={product.id} product={product} products={products} stores={stores}
            categories={categories} save={save} close={close} />
        ) : (
          <Products products={products} open={setOpen} />
        ))}
      </ScrollView>
    </View>
  );
}

function Link({ label, onPress, hint }: { label: string; onPress: () => void; hint?: string }) {
  const { styles } = useTheme();
  return (
    <Pressable accessibilityRole="button" accessibilityLabel={hint} hitSlop={8} onPress={onPress}>
      <Text style={styles.link}>{label}</Text>
    </Pressable>
  );
}

function Field({ value, onChange, label, multiline, onDone }: {
  value: string;
  onChange: (value: string) => void;
  label: string;
  multiline?: boolean;
  onDone?: () => void;
}) {
  const { styles, colors } = useTheme();
  return (
    <TextInput
      style={[styles.input, styles.grow]}
      value={value}
      onChangeText={onChange}
      onEndEditing={onDone}
      multiline={multiline}
      placeholder={label}
      accessibilityLabel={label}
      placeholderTextColor={colors.dim}
    />
  );
}

/** A name and "Add". The text stays if the server did not take it. */
function NewEntry({ placeholder, add }: {
  placeholder: string;
  add: (name: string, id: string) => Promise<boolean>;
}) {
  const { styles } = useTheme();
  const [name, setName] = useState('');
  const typed = useRef('');
  // The same for a retry of the same name, so a lost reply does not create a second one. Another
  // name is another entry: sent with the old ID it would rename the first.
  const [id, setId] = useState(newId);
  const change = (text: string) => {
    typed.current = text;
    setName(text);
    setId(newId());
  };
  return (
    <View style={styles.actions}>
      <Field value={name} onChange={change} label={placeholder} />
      <Link label={t.add} onPress={() => {
        if (!name.trim()) return;
        void add(name.trim(), id).then((done) => {
          // Another name typed while waiting stays.
          if (done && typed.current === name) change('');
        });
      }} />
    </View>
  );
}

/** Rows with "up" and "down". Shows the new order at once, before the server confirms it. */
function useOrder(categories: Category[], store: Store | undefined, send: (ids: string[]) => Promise<boolean>) {
  const [local, setLocal] = useState<string[] | null>(null);
  const received = categoryOrder(categories, store);
  // One added since the last move goes last.
  const rank = (c: Category) => {
    const at = local?.indexOf(c.id) ?? -1;
    return at < 0 ? Number.MAX_SAFE_INTEGER : at;
  };
  const sorted = local ? [...received].sort((a, b) => rank(a) - rank(b)) : received;
  const move = (from: number, by: number) => {
    const ids = sorted.map((c) => c.id);
    const [id] = ids.splice(from, 1);
    ids.splice(from + by, 0, id!);
    setLocal(ids);
    void send(ids).then((done) => done || setLocal(null));
  };
  return { sorted, move };
}

function Arrows({ at, count, move, name }: {
  at: number;
  count: number;
  move: (from: number, by: number) => void;
  name: string;
}) {
  return (
    <>
      {at > 0 && <Link label="↑" hint={`${t.moveUp} ${name}`} onPress={() => move(at, -1)} />}
      {at < count - 1 && (
        <Link label="↓" hint={`${t.moveDown} ${name}`} onPress={() => move(at, 1)} />
      )}
    </>
  );
}

function StoreForm({ store, categories, save, close }: {
  store: Store;
  categories: Category[];
  save: Save;
  close: () => void;
}) {
  const { styles } = useTheme();
  const [name, setName] = useState(store.name);
  const [deadline, setDeadline] = useState(store.schedule?.deadline ?? 6);
  const [delivery, setDelivery] = useState(store.schedule?.delivery ?? 0);
  const { sorted, move } = useOrder(categories, store, (category_order) =>
    save({ type: 'store_order', id: store.id, category_order }));

  // The order a one-off change is about: the one awaited, else the next.
  const { pending, next } = orders(store);
  const target = pending ?? next;
  const changed = [pending, next].find((o) => o && o.week === store.once?.week);
  const schedule = (usual: Store['schedule'], once: Store['once']) =>
    save({ type: 'store_schedule', id: store.id, schedule: usual, once });

  const days = (label: string, value: number, choose: (day: number) => void) => (
    <>
      <Text style={styles.dim}>{label}</Text>
      <View style={styles.chips}>
        {t.days.map((day, i) => (
          <Chip key={day} label={day} selected={i === value} onPress={() => choose(i)} />
        ))}
      </View>
    </>
  );

  return (
    <>
      <Link label={`← ${t.stores}`} onPress={close} />
      <View style={styles.actions}>
        <Field value={name} onChange={setName} label={t.name} />
        <Link label={t.save} onPress={() =>
          void save({ type: 'store', id: store.id, name, archived: store.archived })} />
      </View>
      <Link label={store.archived ? t.restore : t.archive} onPress={() =>
        void save({ type: 'store', id: store.id, name: store.name, archived: !store.archived })} />

      <Text style={styles.sectionTitle}>{t.schedule}</Text>
      {days(t.deadlineDay, deadline, setDeadline)}
      {days(t.deliveryDay, delivery, setDelivery)}
      <View style={styles.actions}>
        <Link label={t.everyWeek} onPress={() =>
          void schedule({ deadline, delivery }, store.once ?? null)} />
        {target && (
          <Link label={t.thisOrder} onPress={() =>
            void schedule(store.schedule ?? null, { week: target.week, deadline, delivery })} />
        )}
        {store.schedule && (
          <Link label={t.noSchedule} onPress={() => void schedule(null, null)} />
        )}
      </View>
      {changed && (
        <>
          <Text style={styles.text}>
            {`${t.changedOnce} : ${dayName(changed.deadline)} · ${t.delivery} ${dayName(changed.delivery)}`}
          </Text>
          <Link label={t.undoChange} onPress={() => void schedule(store.schedule ?? null, null)} />
        </>
      )}

      <Text style={styles.sectionTitle}>{t.aisles}</Text>
      {sorted.map((c, i) => (
        <View key={c.id} style={styles.actions}>
          <Text style={[styles.text, styles.grow]}>{categoryName(c)}</Text>
          <Arrows at={i} count={sorted.length} move={move} name={categoryName(c)} />
        </View>
      ))}
    </>
  );
}

function Categories({ categories, save }: { categories: Category[]; save: Save }) {
  const { sorted, move } = useOrder(categories, undefined, (ids) =>
    save({ type: 'category_order', ids }));
  return (
    <>
      {sorted.map((c, i) => (
        // A new name from another phone starts the field afresh.
        <CategoryRow key={`${c.id}:${c.name}`} category={c} save={save}>
          <Arrows at={i} count={sorted.length} move={move} name={categoryName(c)} />
        </CategoryRow>
      ))}
      <NewEntry placeholder={t.newCategory}
        add={(name, id) => save({ type: 'category', id, name })} />
    </>
  );
}

function CategoryRow({ category, save, children }: {
  category: Category;
  save: Save;
  children: React.ReactNode;
}) {
  const { styles } = useTheme();
  const [name, setName] = useState(categoryName(category));
  const rename = () => {
    if (name.trim() && name.trim() !== categoryName(category)) {
      void save({ type: 'category', id: category.id, name: name.trim() });
    }
  };
  return (
    <View style={styles.actions}>
      <Field value={name} onChange={setName} onDone={rename} label={t.name} />
      {children}
      <Link label="✕" hint={`${t.delete} ${categoryName(category)}`} onPress={() =>
        Alert.alert(`${t.delete} ${categoryName(category)} ?`, t.deleteCategoryHint, [
          { text: t.cancel, style: 'cancel' },
          { text: t.delete, onPress: () => void save({ type: 'category_delete', id: category.id }) },
        ])} />
    </View>
  );
}

function matching(products: Product[], search: string) {
  const wanted = normal(search);
  return products.filter((p) => [p.name, ...p.aliases].some((n) => normal(n).includes(wanted)));
}

function Products({ products, open }: { products: Product[]; open: (id: string) => void }) {
  const { styles } = useTheme();
  const [search, setSearch] = useState('');
  return (
    <>
      <View style={styles.actions}>
        <Field value={search} onChange={setSearch} label={t.search} />
      </View>
      {matching(products, search).slice(0, SHOWN).map((p) => (
        <Pressable key={p.id} accessibilityRole="button" onPress={() => open(p.id)}>
          <Text style={styles.link}>{p.name}</Text>
          {p.aliases.length > 0 && <Text style={styles.dim}>{p.aliases.join(', ')}</Text>}
        </Pressable>
      ))}
    </>
  );
}

function ProductForm({ product, products, stores, categories, save, close }: {
  product: Product;
  products: Product[];
  stores: Store[];
  categories: Category[];
  save: Save;
  close: () => void;
}) {
  const { styles } = useTheme();
  const [name, setName] = useState(product.name);
  const [aliases, setAliases] = useState(product.aliases.join('\n'));
  const [place, setPlace] = useState(product.place ?? {});
  const [category, setCategory] = useState(product.category);
  const [search, setSearch] = useState('');
  const done = (ok: boolean) => ok && close();

  const confirm = (title: string, message: string, label: string, body: CatalogChange) =>
    Alert.alert(title, message, [
      { text: t.cancel, style: 'cancel' },
      { text: label, onPress: () => void save(body).then(done) },
    ]);

  return (
    <>
      <Link label={`← ${t.products}`} onPress={close} />
      <View style={styles.actions}>
        <Field value={name} onChange={setName} label={t.name} />
      </View>
      <Text style={styles.dim}>{t.aliases}</Text>
      <View style={styles.actions}>
        <Field value={aliases} onChange={setAliases} label={t.aliases} multiline />
      </View>
      <Text style={styles.dim}>{t.where}</Text>
      <View style={styles.chips}>
        {placeChoices(stores).map((choice) => (
          <Chip key={JSON.stringify(choice.place)} label={choice.label} selected={samePlace(choice.place, place)}
            onPress={() => setPlace(choice.place)} />
        ))}
      </View>
      <Text style={styles.dim}>{t.category}</Text>
      <View style={styles.chips}>
        {categoryChoices(categories).map((choice) => (
          <Chip key={choice.id ?? ''} label={choice.label}
            selected={choice.id === (category ?? null)} onPress={() => setCategory(choice.id)} />
        ))}
      </View>
      <View style={styles.actions}>
        <Link label={t.save} onPress={() => void save({
          type: 'product', id: product.id, name, aliases: aliases.split('\n'), place, category,
        }).then(done)} />
        <Link label={t.forget} onPress={() =>
          confirm(`${t.forget} ${product.name} ?`, t.forgetHint, t.forget,
            { type: 'product_delete', id: product.id })} />
      </View>

      <Text style={styles.sectionTitle}>{t.mergeInto}</Text>
      <View style={styles.actions}>
        <Field value={search} onChange={setSearch} label={t.search} />
      </View>
      {!!search.trim() && (
        <View style={styles.chips}>
          {matching(products, search).filter((p) => p.id !== product.id).slice(0, 8).map((p) => (
            <Chip key={p.id} label={p.name} onPress={() =>
              confirm(t.merge, `${product.name} → ${p.name}`, t.merge,
                { type: 'product_merge', from: product.id, into: p.id })} />
          ))}
        </View>
      )}
    </>
  );
}
