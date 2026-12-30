import { useCallback, useEffect, useRef, useState } from 'react';
import { Pressable, ScrollView, Text, TextInput, View } from 'react-native';
import { t } from '../i18n.ts';
import { api, isServer } from '../lib/client.ts';
import type { components } from '../lib/api-types.ts';
import {
  askForWifiName, currentSsid, forgetToken, getToken, loadAddresses, login, saveAddresses,
  serverAddress,
} from '../lib/device.ts';
import { useTheme } from '../theme.ts';

type Phone = components['schemas']['Device'];

export function SettingsScreen({ sync }: { sync: () => void }) {
  const { styles, colors } = useTheme();
  const [saved] = useState(loadAddresses);
  const [home, setHome] = useState(saved.home);
  const [external, setExternal] = useState(saved.external);
  const [networks, setNetworks] = useState(saved.networks.join('\n'));
  const [ssid, setSsid] = useState<string | null>(null);
  const [deviceName, setDeviceName] = useState('Android');
  const [signedIn, setSignedIn] = useState(false);
  const [phones, setPhones] = useState<Phone[]>([]);
  const [message, setMessage] = useState('');
  const [connecting, setConnecting] = useState(false);

  const save = () =>
    saveAddresses({
      home: home.trim(),
      external: external.trim(),
      networks: networks.split('\n').map((n) => n.trim()).filter(Boolean),
    });

  // "Back" removes the screen before the focused field reports its value.
  const latest = useRef(save);
  latest.current = save;
  useEffect(() => () => latest.current(), []);

  const refresh = useCallback(async () => {
    setSsid(await currentSsid());
    const [url, token] = await Promise.all([serverAddress(), getToken()]);
    setSignedIn(!!token);
    if (!url || !token) return setPhones([]);
    const { data, response } = await api(url, token).GET('/devices');
    // Signed out from another phone: offer to sign in again.
    if (response.status === 401) setSignedIn(false);
    setPhones(data ?? []);
  }, []);

  useEffect(() => {
    void refresh().catch(() => {});
  }, [refresh]);

  async function signIn() {
    save();
    setMessage(t.connecting);
    setConnecting(true);
    try {
      const url = await serverAddress();
      if (!url) return setMessage(t.noAddress);
      if (!(await isServer(url))) return setMessage(`${t.noServer} ${url}`);
      setMessage('');
      if (await login(url, deviceName.trim() || 'Android')) {
        sync();
        await refresh();
      }
    } catch {
      setMessage(t.signInFailed);
    } finally {
      setConnecting(false);
    }
  }

  async function signOut(phone: Phone) {
    try {
      const [url, token] = await Promise.all([serverAddress(), getToken()]);
      if (!url || !token) return setMessage(t.noAddress);
      const { response } = await api(url, token).DELETE('/devices/{id}', {
        params: { path: { id: phone.id } },
      });
      if (!response.ok) return setMessage(t.error);
      if (phone.current) await forgetToken();
      await refresh();
    } catch {
      setMessage(t.unreachable);
    }
  }

  const field = (
    label: string,
    value: string,
    onChange: (v: string) => void,
    { hint, placeholder, multiline }: { hint?: string; placeholder?: string; multiline?: boolean } = {},
  ) => (
    <View>
      <Text style={styles.dim}>{label}</Text>
      <TextInput
        style={styles.input}
        value={value}
        onChangeText={onChange}
        onEndEditing={save}
        multiline={multiline}
        placeholder={placeholder}
        accessibilityHint={hint}
        autoCapitalize="none"
        autoCorrect={false}
        accessibilityLabel={label}
        placeholderTextColor={colors.dim}
      />
      {!!hint && <Text style={styles.dim}>{hint}</Text>}
    </View>
  );

  return (
    <ScrollView contentContainerStyle={styles.form} keyboardShouldPersistTaps="handled">
      {field(t.homeAddress, home, setHome, {
        hint: t.homeHint,
        placeholder: 'http://192.168.1.10:8080',
      })}
      {field(t.externalAddress, external, setExternal, {
        hint: t.externalHint,
        placeholder: 'https://….ts.net:8443',
      })}
      {field(t.networks, networks, setNetworks, { hint: t.networksHint, multiline: true })}
      <Text style={styles.dim}>{`${t.currentNetwork}: ${ssid ?? t.unknownNetwork}`}</Text>
      <Pressable
        accessibilityRole="button"
        onPress={() => void askForWifiName().then(() => refresh()).catch(() => {})}
      >
        <Text style={styles.link}>{t.allowWifi}</Text>
      </Pressable>
      {signedIn ? (
        <Text style={styles.text}>{t.signedIn}</Text>
      ) : (
        <>
          {field(t.deviceName, deviceName, setDeviceName)}
          <Pressable
            style={styles.button}
            accessibilityRole="button"
            disabled={connecting}
            onPress={() => void signIn()}
          >
            <Text style={styles.buttonText}>{t.signIn}</Text>
          </Pressable>
        </>
      )}
      {!!message && <Text style={styles.text}>{message}</Text>}
      {phones.length > 0 && <Text style={styles.dim}>{t.phones}</Text>}
      {phones.map((phone) => (
        <View key={phone.id} style={styles.actions}>
          <Text style={[styles.text, styles.grow]}>
            {`${phone.name} · ${phone.user_name}${phone.current ? ` (${t.thisPhone})` : ''}`}
          </Text>
          <Pressable accessibilityRole="button" onPress={() => void signOut(phone)}>
            <Text style={styles.link}>{t.signOut}</Text>
          </Pressable>
        </View>
      ))}
    </ScrollView>
  );
}
