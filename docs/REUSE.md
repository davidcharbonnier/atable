# What À table takes from À la carte

Read at [`b12f79a`](https://github.com/davidcharbonnier/alacarte/commit/b12f79a).

## Reuse

| From À la carte | Here |
|---|---|
| Cargo workspace; `lib.rs` with `router(state)`, thin `main.rs`, graceful shutdown on SIGTERM | Done in `apps/server` |
| `ApiError` and the `{"error": "..."}` body | With the first route that needs a custom error |
| Bearer guard that loads the user on each request | Done, in `auth.rs` |
| `openapi` binary writing `openapi.json`, `openapi-typescript` + `openapi-fetch` client, CI check that both are current | Done |
| Request timeout middleware, the probe in `connectivity.ts` (`/health`, 3 s) | Timeout done. No probe: the phone picks home or external from the Wi-Fi name |
| Release signing Expo plugin, `versionCode` formula, `APP_VARIANT=debug` | `APP_VARIANT=debug` and formula done. Signing with the first signed APK |
| Distroless Dockerfile, without `cargo-chef` | Done, built for `amd64` and `aarch64` |
| release-please config, APK attached to the release, PR snapshot builds | release-please and PR test APK done. Attaching the APK waits for signing |
| commitlint, lefthook, conventional scopes | Done, with our own scopes |

## Change

| À la carte | À table |
|---|---|
| Google sign-in, 24 h session JWT | HA login, then a random token per phone, stored hashed, that an HA admin can revoke |
| Postgres, `query!` macros with offline data | SQLite, plain queries |
| API address fixed at build time (`EXPO_PUBLIC_API_BASE_URL`) | Home and external addresses, set on the phone |
| Persisted TanStack Query cache in MMKV | `expo-sqlite` and an outbox are the source of what the screen shows |

## Leave

- The connectivity gate that blocks the app when the server is unreachable. À table must work offline.
- Web, admin, Storybook and shared UI packages, turbo, Cloud Run and Cloudflare deploys.
- Images, object storage, the schema engine, CORS.
