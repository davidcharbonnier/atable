// Everything that needs the phone: database, secrets, network and the login browser.
import NetInfo from '@react-native-community/netinfo';
import { drizzle } from 'drizzle-orm/expo-sqlite';
import * as Crypto from 'expo-crypto';
import * as Location from 'expo-location';
import * as SecureStore from 'expo-secure-store';
import { openDatabaseSync, type SQLiteDatabase, type SQLiteStatement } from 'expo-sqlite';
import * as WebBrowser from 'expo-web-browser';
import { type Addresses, chooseAddress } from './address.ts';
import { api } from './client.ts';
import { migrations } from './schema.ts';
import { type Db, getMeta, setMeta } from './store.ts';

const sqlite = openDatabaseSync('atable.db');
const version = sqlite.getFirstSync<{ user_version: number }>('PRAGMA user_version')!.user_version;
for (let i = version; i < migrations.length; i++) {
  sqlite.withTransactionSync(() => {
    sqlite.execSync(`${migrations[i]}; PRAGMA user_version = ${i + 1};`);
  });
}

// Drizzle prepares a native statement for each query and never releases it: reuse them. It only
// calls `prepareSync`, and the app has few distinct queries.
const statements = new Map<string, SQLiteStatement>();
export const db: Db = drizzle({
  prepareSync(source: string) {
    let statement = statements.get(source);
    if (!statement) statements.set(source, (statement = sqlite.prepareSync(source)));
    return statement;
  },
} as SQLiteDatabase);

export const newId = () => Crypto.randomUUID();

export function loadAddresses(): Addresses {
  const saved = getMeta(db, 'addresses');
  return saved ? JSON.parse(saved) : { home: '', external: '', networks: [] };
}

export function saveAddresses(addresses: Addresses) {
  setMeta(db, 'addresses', JSON.stringify(addresses));
}

NetInfo.configure({ shouldFetchWiFiSSID: true });

/** The Wi-Fi name, or `null` off Wi-Fi or without the location permission. */
export async function currentSsid(): Promise<string | null> {
  const state = await NetInfo.fetch('wifi');
  return state.type === 'wifi' && state.isConnected ? (state.details?.ssid ?? null) : null;
}

export async function askForWifiName(): Promise<boolean> {
  return (await Location.requestForegroundPermissionsAsync()).granted;
}

export async function serverAddress(): Promise<string | null> {
  return chooseAddress(loadAddresses(), await currentSsid());
}

export function onNetworkChange(listener: () => void) {
  return NetInfo.addEventListener(listener);
}

export const getToken = () => SecureStore.getItemAsync('token');
export const forgetToken = () => SecureStore.deleteItemAsync('token');

/** "Log in with Home Assistant". `false` if the user closed the browser. */
export async function login(baseUrl: string, deviceName: string): Promise<boolean> {
  const bytes = await Crypto.getRandomBytesAsync(32);
  const verifier = Array.from(bytes, (b) => b.toString(16).padStart(2, '0')).join('');
  const challenge = await Crypto.digestStringAsync(Crypto.CryptoDigestAlgorithm.SHA256, verifier);
  const result = await WebBrowser.openAuthSessionAsync(
    `${baseUrl}/auth/login?challenge=${challenge}`,
    'atable://auth',
  );
  if (result.type !== 'success') return false;
  const code = /[?&]code=([0-9a-f]+)/.exec(result.url)?.[1];
  if (!code) throw new Error('no code');
  const { data } = await api(baseUrl).POST('/auth/token', {
    body: { code, verifier, device_name: deviceName },
  });
  if (!data) throw new Error('refused');
  await SecureStore.setItemAsync('token', data.token);
  return true;
}
