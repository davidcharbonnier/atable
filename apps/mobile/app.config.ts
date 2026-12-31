import type { ExpoConfig } from 'expo/config';
import pkg from './package.json';

// release-please bumps package.json. Android only installs an update whose versionCode is higher.
const [major, minor, patch] = pkg.version.split('.').map(Number);

// APP_VARIANT=debug installs beside the release app: test builds must not replace it.
const debug = process.env.APP_VARIANT === 'debug';

const config: ExpoConfig = {
  name: debug ? 'À table (Debug)' : 'À table',
  slug: 'atable',
  version: pkg.version,
  // The server sends the login code to atable://auth.
  scheme: 'atable',
  orientation: 'portrait',
  userInterfaceStyle: 'automatic',
  android: {
    // Cannot change once the app is on everyone's phones.
    package: `io.github.davidcharbonnier.atable${debug ? '.debug' : ''}`,
    versionCode: major * 10_000 + minor * 100 + patch,
    // Reading the Wi-Fi name, which picks the home or external address, needs location.
    permissions: ['INTERNET', 'ACCESS_NETWORK_STATE', 'ACCESS_WIFI_STATE', 'ACCESS_FINE_LOCATION'],
    blockedPermissions: [
      'android.permission.READ_EXTERNAL_STORAGE',
      'android.permission.WRITE_EXTERNAL_STORAGE',
      'android.permission.SYSTEM_ALERT_WINDOW',
      'android.permission.VIBRATE',
    ],
    // A database restored from a Google backup would bring back an old queue.
    allowBackup: false,
  },
  plugins: [
    'expo-secure-store',
    'expo-sqlite',
    './plugins/with-release-signing.cjs',
    // The home address is plain HTTP. The app itself requires HTTPS for the external one.
    ['expo-build-properties', { android: { usesCleartextTraffic: true } }],
  ],
};

export default config;
