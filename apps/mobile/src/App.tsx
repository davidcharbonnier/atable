import { StatusBar } from 'expo-status-bar';
import { useCallback, useEffect, useReducer, useState } from 'react';
import { BackHandler, KeyboardAvoidingView, Pressable, Text, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { t } from './i18n.ts';
import { changeCatalog } from './lib/client.ts';
import { db, getToken, newId, serverAddress } from './lib/device.ts';
import {
  type Action, act, type CatalogChange, list, listCategories, listProducts, listStores,
  openNotices, queued, type Seen,
} from './lib/store.ts';
import { useSync } from './lib/useSync.ts';
import { ListScreen } from './screens/ListScreen.tsx';
import { ManageScreen } from './screens/ManageScreen.tsx';
import { SettingsScreen } from './screens/SettingsScreen.tsx';
import { useTheme } from './theme.ts';

export default function App() {
  const { styles } = useTheme();
  const [screen, setScreen] = useState<'list' | 'manage' | 'settings'>('list');
  // The database is the state: draw it again when it changes.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const { status, sync, syncedAt } = useSync(redraw);

  useEffect(() => {
    if (screen === 'list') return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      setScreen('list');
      return true;
    });
    return () => back.remove();
  }, [screen]);

  const perform = useCallback(
    (actions: Action[], seen?: Seen) => {
      for (const action of actions) act(db, newId(), action, seen);
      redraw();
      void sync();
    },
    [sync],
  );

  // Stores, categories and products are changed on the server, then fetched back.
  const change = useCallback(
    async (body: CatalogChange) => {
      const [url, token] = await Promise.all([serverAddress(), getToken()]);
      if (!token) return 'login';
      const result = url ? await changeCatalog(url, token, body) : 'unreachable';
      if (result === 'ok') await sync();
      return result;
    },
    [sync],
  );

  const pending = queued(db).length;
  const stores = listStores(db);
  const categories = listCategories(db);
  const products = listProducts(db);
  const last = syncedAt
    ? `${t.synced} ${new Date(syncedAt).toLocaleString([], { dateStyle: 'short', timeStyle: 'short' })}`
    : t.never;
  const state = status === 'syncing' ? t.syncing : status && status !== 'ok' ? t[status] : null;

  return (
    <SafeAreaProvider>
      <SafeAreaView style={styles.screen}>
        <StatusBar style="auto" />
        <KeyboardAvoidingView style={styles.grow} behavior="padding">
          <View style={styles.header}>
            <Text style={styles.title}>
              {screen === 'settings' ? t.settings : screen === 'manage' ? t.manage : t.title}
            </Text>
            <View style={styles.links}>
              {screen === 'list' ? (
                <>
                  <Pressable accessibilityRole="button" onPress={() => setScreen('manage')}>
                    <Text style={styles.link}>{t.manage}</Text>
                  </Pressable>
                  <Pressable accessibilityRole="button" onPress={() => setScreen('settings')}>
                    <Text style={styles.link}>{t.settings}</Text>
                  </Pressable>
                </>
              ) : (
                <Pressable accessibilityRole="button" onPress={() => setScreen('list')}>
                  <Text style={styles.link}>{t.back}</Text>
                </Pressable>
              )}
            </View>
          </View>
          <Pressable style={styles.header} onPress={() => void sync()}>
            <Text style={styles.dim}>
              {[state, last, pending ? `${pending} ${t.pending}` : null].filter(Boolean).join(' · ')}
            </Text>
          </Pressable>
          {screen === 'settings' ? (
            <SettingsScreen sync={() => void sync()} />
          ) : screen === 'manage' ? (
            <ManageScreen
              stores={stores}
              categories={categories}
              products={products}
              change={change}
            />
          ) : (
            <ListScreen
              items={list(db)}
              stores={stores}
              categories={categories}
              products={products}
              notices={openNotices(db)}
              act={perform}
            />
          )}
        </KeyboardAvoidingView>
      </SafeAreaView>
    </SafeAreaProvider>
  );
}
