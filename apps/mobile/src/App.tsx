import { StatusBar } from 'expo-status-bar';
import { useCallback, useEffect, useReducer, useState } from 'react';
import { BackHandler, KeyboardAvoidingView, Pressable, Text, View } from 'react-native';
import { SafeAreaProvider, SafeAreaView } from 'react-native-safe-area-context';
import { t } from './i18n.ts';
import { db, newId } from './lib/device.ts';
import { type Action, act, list, openNotices, queued, type Seen } from './lib/store.ts';
import { useSync } from './lib/useSync.ts';
import { ListScreen } from './screens/ListScreen.tsx';
import { SettingsScreen } from './screens/SettingsScreen.tsx';
import { useTheme } from './theme.ts';

export default function App() {
  const { styles } = useTheme();
  const [settings, setSettings] = useState(false);
  // The database is the state: draw it again when it changes.
  const [, redraw] = useReducer((n: number) => n + 1, 0);
  const { status, sync, syncedAt } = useSync(redraw);

  useEffect(() => {
    if (!settings) return;
    const back = BackHandler.addEventListener('hardwareBackPress', () => {
      setSettings(false);
      return true;
    });
    return () => back.remove();
  }, [settings]);

  const perform = useCallback(
    (actions: Action[], seen?: Seen) => {
      for (const action of actions) act(db, newId(), action, seen);
      redraw();
      void sync();
    },
    [sync],
  );

  const pending = queued(db).length;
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
            <Text style={styles.title}>{settings ? t.settings : t.title}</Text>
            <Pressable accessibilityRole="button" onPress={() => setSettings(!settings)}>
              <Text style={styles.link}>{settings ? t.back : t.settings}</Text>
            </Pressable>
          </View>
          <Pressable style={styles.header} onPress={() => void sync()}>
            <Text style={styles.dim}>
              {[state, last, pending ? `${pending} ${t.pending}` : null].filter(Boolean).join(' · ')}
            </Text>
          </Pressable>
          {settings ? (
            <SettingsScreen sync={() => void sync()} />
          ) : (
            <ListScreen items={list(db)} notices={openNotices(db)} act={perform} />
          )}
        </KeyboardAvoidingView>
      </SafeAreaView>
    </SafeAreaProvider>
  );
}
