# À table for Android

```sh
pnpm install
cargo build                             # the tests run against this server
pnpm --filter @atable/mobile test
pnpm --filter @atable/mobile typecheck
pnpm --filter @atable/mobile api-types  # after changing the server's API
```

Each pull request builds an APK (the `Android` workflow, artifact `atable-debug-apk`). Test and
release builds both answer the server's `atable://` login link: if both are installed, pick the
one you are logging in from.

## Release signing

Merging the mobile release PR builds the APK and attaches it to the GitHub release. It is signed
with the household's keystore, kept in the repository secrets `ANDROID_KEYSTORE_BASE64`,
`ANDROID_KEYSTORE_PASSWORD` and `ANDROID_KEY_ALIAS`. Keep a backup of the keystore and its
password: without them, installed apps cannot be updated.

If the APK build fails because of a secret, fix it and choose **Re-run failed jobs**: re-running
all jobs skips the APK, because the release already exists.

## First run on a phone

1. Open **Settings**, enter the home address (`http://<Home Assistant IP>:8080`: the À table server, not Home Assistant), the external
   address (`https://…`) and the home Wi-Fi names, one per line.
2. Allow reading the Wi-Fi name.
3. Log in with Home Assistant.

Update the server before the app. Stores, categories and products are edited under **Manage**,
which needs the server; the list itself works offline.

## Where things are

| File | What |
|---|---|
| `src/lib/store.ts` | The local list, the queue of changes, merging the server's answer |
| `src/lib/list.ts` | What a store's view shows, category order, order deadlines, suggestions |
| `src/lib/client.ts` | One exchange with the server |
| `src/lib/live.ts` | Hearing from the server that something changed |
| `src/lib/useSync.ts`, `serial.ts` | When to sync, never two at once |
| `src/lib/device.ts` | Database, token, Wi-Fi name, login |
