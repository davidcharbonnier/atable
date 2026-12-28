# What À table takes from À la carte

Read at [`b12f79a`](https://github.com/davidcharbonnier/alacarte/commit/b12f79a).

## Reuse

| From À la carte | Here |
|---|---|
| Cargo workspace; `lib.rs` with `router(state)`, thin `main.rs`, graceful shutdown on SIGTERM | Done in `apps/api` |
| `ApiError` and the `{"error": "..."}` body | With the first route that needs a custom error |
| Session JWT as a pure module (clock passed in), bearer guard that loads the user on each request | HA login |
| `openapi` binary writing `openapi.json`, `openapi-typescript` + `openapi-fetch` client, CI check that both are current | With the Android app |
| Request timeout middleware, the probe in `connectivity.ts` (`/health`, 3 s) | With the Android app: it picks home or external address |
| Release signing Expo plugin, `versionCode` formula, `APP_VARIANT=debug` | With the Android app |
| `cargo-chef` + distroless Dockerfile (check it builds for `aarch64`) | HA app packaging |
| release-please config, APK attached to the release, PR snapshot builds | First release |
| commitlint, lefthook, conventional scopes | Done, with our own scopes |

## Change

| À la carte | À table |
|---|---|
| Google sign-in, 24 h tokens | HA login, long-lived per-device tokens that an HA admin can revoke |
| Postgres, `query!` macros with offline data | SQLite, plain queries |
| API address fixed at build time (`EXPO_PUBLIC_API_BASE_URL`) | Home and external addresses, set on the phone |
| Persisted TanStack Query cache in MMKV | `expo-sqlite` and an outbox are the source of what the screen shows |

## Leave

- The connectivity gate that blocks the app when the server is unreachable. À table must work offline.
- Web, admin, Storybook and shared UI packages, turbo, Cloud Run and Cloudflare deploys.
- Images, object storage, the schema engine, CORS.
