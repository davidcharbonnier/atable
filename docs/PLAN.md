# À table: plan

Status: **step 2 built, not yet used by the household.**

- Step 1: the server runs on the Green and the Android app has logged in. The sync tests pass. The two-phone offline test and the French voice phrase tests were **skipped, not passed**, so it is still unknown which voice phrase works.
- Step 2: items, quantities, stores, schedules, categories and product cleanup are in the server and the app. Its screens were built without KitchenOwl notes. They have not been tried on a phone.

What À la carte contributes is in [REUSE.md](REUSE.md).

| Where | Name |
|---|---|
| Android app and Home Assistant (HA) | **À table** |
| HA integration ID | `atable` |
| Repositories | `atable` (server and Android app), `atable-ha` (HA integration) |
| Grocery list in HA | **Épicerie**, because it is easier to say in voice phrases |
| Possible tagline | "On mange quoi?" |

## 1. Goal

A shared grocery list that works without signal, plus a weekly menu that feeds it, for one household.
It has three parts: an Android app for everyday use, a server running on a Home Assistant Green, and an HA integration for voice, dashboards and automations. HA also provides login.

**Not in v1:** pantry inventory, iPhone app, website, multiple households, store maps, Play Store, recipe import, automated Lufa ordering.

## 2. How it behaves

### Grocery list
- One household list. Everyone sees and edits everything.
- An item needs only a name. "2 L milk" is split into quantity, unit and name.
- Each item is for **a specific store** or **anywhere**. "Anywhere" can exclude a store, for example "anywhere but Lufa".
- The app remembers each product's usual store and category.
- In a store, you see that store's items plus the matching "anywhere" ones, grouped by category. Category order can differ per store.
- Frequent purchases are suggested, never added automatically. A product counts once a day, and is suggested from its second purchase.
- Stores, categories and products are changed online only; the list, including where each item is bought, works offline.

### Needs from meals
- A meal adds a *need* to an item: "Milk (at least 2 cups for crêpes)".
- Compatible units are added together. Incompatible ones are shown as separate needs.
- Removing a meal removes its needs. The item goes too if nothing else needed it.
- Items added by hand or already checked are never removed automatically.

### Stores with a schedule
- Any store can have an order deadline and delivery day. Lufa: deadline Sunday, delivery Monday.
- Both can be changed permanently or for one week.
- Lufa items have an "in basket" mark, separate from "bought".
- Items added after the deadline wait for the next order and are marked. "Need it sooner" moves them to "anywhere".
  - In practice: from the day after the deadline until the delivery day, anything not marked "in basket" is marked. A deadline lasts until the end of its day.
  - "Need it sooner" means "anywhere but this store", for that purchase only. Adding the item again brings back its usual store. Unticking it does not, so a mistaken tick does not move the item. It does clear the "in basket" mark.
- Cancelling Lufa means archiving that store. Nothing in the app depends on Lufa existing.

### Menu
- One dinner per day by default, plus optional extra meals. The week starts on Monday; this is a setting.
- A meal is a name plus an optional, reusable ingredient list.
- "Add ingredients" shows the list so you can uncheck what you already have.
- A **"to use this week"** tray holds specials and leftovers, which you drag onto a day. It is filled by hand at first.

### Language
- French first, with an English interface available. Product aliases let "milk" find "lait". Metric and cups are both supported.

## 3. Architecture

```
        Android app (Expo)
        own SQLite + change queue
                     |
                     | home address or Tailscale address
                     v
        Rust server + SQLite  (HA app on the Green)
                     ^
                     | live updates
                     v
        Python integration inside HA
        list, calendar, next meal, week card
```

The server is the only owner of the data. HA shows it and sends changes back.

| Part | Choice | Why |
|---|---|---|
| Server | Rust, Axum, SQLx | Small footprint on the Green |
| Server database | SQLite in WAL mode | Many small writes, one file, no extra service. Turso was considered: not yet 1.0, and little gain for one household. |
| Sync | Our own | The conflict rules compare individual fields. Turso Sync reportedly overwrites whole rows by default. |
| Android | Expo / React Native | As requested |
| Android database | `expo-sqlite` with Drizzle | Typed queries over a real local database |
| Android queue | An `outbox` table in that database | A change and its queue entry are saved together |
| API types | OpenAPI file generated from Rust, then a TypeScript client | Server and app cannot drift apart. À la carte also has an OpenAPI client package. |
| HA | Thin Python integration + TypeScript card | HA loads integrations as Python |

### Sync
1. The app writes the change and an outbox row in one SQLite transaction. The screen updates immediately.
2. When the server is reachable, the outbox is sent in order. Every change has a unique ID, so resending is harmless.
3. Each change says which revision it was based on. The server uses that to detect conflicts, applies the rules below, and tells connected clients that something changed.
4. Clients fetch everything after their last known revision.

**Adding an item that is already on the list** never creates a second line. A new quantity replaces the old one. Adding a bought item puts it back on the list.

**Conflict rules**

The first change to *reach the server* stays, and the person whose change conflicts gets a choice:

> **Milk:** Alex set 4 L, you set 2 L. **[Keep 4 L]** **[Use 2 L]**

| Situation | Result |
|---|---|
| Different fields changed | Keep both, no notice |
| Same field, same value | No notice |
| Same field, different values, including a meal moved to two days | Keep the first, ask the second person |
| One person edits, another deletes | Keep the item, ask the person who deleted it, whichever synced first |
| Same item added twice offline | Combine into one line, ask only if the quantities differ |
| Quantity changed on an item someone else already checked off | Keep it as bought, tell the buyer the new quantity |

- A conflict never blocks the list. If ignored, the first value stays, and the notice disappears once the item is bought.
- One exception: a delete that was refused stays reported until dismissed, even once the item is bought. The person who deleted is told whichever synced first.
- Adding an item that someone bought without the adder knowing leaves it bought, and tells the adder.
- After a restore from backup, phones take the server's list as it is. Changes still queued on them are treated as made without having seen anything.
- Phone clocks are never used to decide anything.
- Several offline edits by one phone to the same field form a chain, so they never conflict with each other. If the chain conflicts with someone else's change, there is one notice, showing the phone's final value.
- When two added items are combined, later queued edits to either one apply to the combined line.
- The server stores a small conflict record for each open choice. The Android app shows the notice.
- A notice belongs to a person, on any of their phones.
- HA normally edits live data, so conflicts there should be rare. It cannot show the choice, so the first value simply stays.

**When it syncs:** on every change, when the app opens, when the network returns, and occasionally in the background. Android controls background timing (15 minutes at best), so opening the app is the reliable trigger. "Last synced" is always visible.

### Addresses
Same model as the HA companion app:
- **Home address:** used only on the home Wi-Fi networks you name. Plain HTTP.
- **External address:** used everywhere else. Tailscale HTTPS now, any HTTPS address later.

Checking the Wi-Fi name requires Android's location permission. It is worth it: otherwise the app could send its login token to a stranger's device that has the same local address on another network.

### Login
- "Log in with Home Assistant". The server runs the login, links the HA user and issues its own token per device.
- Phones stay logged in, so the list works while HA is down.
- The server keeps no Home Assistant token: it reads who the user is, then gives the token back. So a user removed from HA keeps their logged-in phones until an admin signs them out.
- There is no separate admin account. While HA is down, new logins wait until it is back.
- HA admins can sign out a lost phone from the Android app.

### No website in v1
Every maintenance task has another home:

| Task | Where |
|---|---|
| Server settings, such as the HA address | The app's Configuration tab in HA |
| Stores, schedules, category order | Android app |
| Merging products, aliases | Android app |
| Installing the app on a new phone | APK download from GitHub releases |
| Seeing the week on a large screen | Week card in HA |

The server's API would allow a website later. Decide after the v1 trial, and only if someone missed it.

### Home Assistant
- **To-do entity "Épicerie":** the whole list, two-way. Quantity and needs appear in the description.
- **Calendar entity:** the menu.
- **Next meal sensor.**
- **Week card:** drag meals between days. Bundled with the integration.
- **À table dashboard:** a sidebar entry with the week card, next meal and grocery list.
- **Sunday reminder:** an HA automation sends what is not yet in the Lufa basket to the phones, through HA's own Android app.
- HA's built-in shopping list is deleted, after copying its items.

Two pieces are installed in HA. An "HA app" is what HA used to call an add-on:

| Piece | Contains | Installed from |
|---|---|---|
| HA app | Server and database | HA's app store, after adding the `atable` repository |
| HA integration | List, calendar, next meal, week card, voice | HA's Marketplace, by adding the `atable-ha` link |

The HA app announces itself so HA can offer to connect the integration.

The Marketplace replaced HACS in HA 2026.11, so that is the minimum HA version. Adding a repository by link requires connecting a GitHub account to HA once.

### Backups
The database is part of HA backups. The app must produce a consistent copy before each backup, and restoring is part of the v1 test.

## 4. Repositories

Two public GitHub repositories under `davidcharbonnier`, MIT licence, no household data or addresses.
Tools and layout follow [À la carte](https://github.com/davidcharbonnier/alacarte), an existing project by the same author.

**`atable`**, with separate releases for the server and the Android app:

```
apps/server/     Rust server
apps/server/ha/  tells HA how to install and run the server (no server code)
apps/mobile/     Expo app (Android)
repository.yaml  marks this repository as a source of HA apps
docs/            this plan and other documentation
```

**`atable-ha`**, with its own releases, created in step 4:

```
custom_components/atable/   integration (the Marketplace requires this location)
card/                       week card source
```

The integration has its own repository because the Marketplace uses a repository's latest GitHub release as the integration's version. In a shared one, an Android release would look like an integration update.

**Same as À la carte**
- pnpm, Conventional Commits checked by commitlint and lefthook, default branch `master`.
- GitHub Actions publishes the server image to GHCR and attaches the signed APK to releases. Pull requests get test builds.
- release-please prepares a separate release for the server and the Android app. It only counts commits that touch the app's folder, so a dependency fix that changes only a root lock file must also change a file in that folder (raise the required version or, for an indirect dependency, add a comment in `apps/server/Cargo.toml` or a line in `apps/mobile/README.md`) in a `fix` or `feat` commit.

**Different from À la carte**
- SQLite instead of Postgres, and the HA Green instead of Google Cloud Run. The image must support `aarch64`.
- No web or admin apps, so no shared web components. turbo is added only if it proves useful.
- Offline sync and the HA integration are new work, judging by À la carte's README.

**Rules**
- **Compatibility:** the server, Android app and integration are updated at different times. The server must accept offline changes from older app versions, and clearly tell an app or integration when it is too old.
- The Android app says when an update is available.
- The version in the HA app packaging must match a published server image.
- Code from À la carte may be copied here and published under MIT. Its owner confirmed this, and that the "All Rights Reserved" line in its README is wrong.
- The Android signing key must be backed up. Without it, installed apps cannot be updated.
- KitchenOwl is a source of ideas, not code, unless its licence is followed.

## 5. Build order

Steps 1 to 4 are v1. The KitchenOwl trial runs alongside step 1.

Step 1 starts by reading À la carte's code, before any project setup: server structure, login, API client, Android app, build and release files. The result is a short list of what to reuse, what to change and what to leave.

| Step | Build | Finished when |
|---|---|---|
| **1. Risky parts** | Server on the Green, HA login, two-address switching, minimal synced list, conflict notice | Two phones edit offline, reconnect and agree, and every grocery-list case in the conflict table passes its test. A quick test tells us which French voice phrase works. *Both phone tests were skipped.* |
| **2. Grocery list** | Items, quantities, stores, schedules, categories, product cleanup | The household can stop using its current list |
| **3. Menu** | Meals, ingredients, needs, week view, "to use" tray | A planned week produces a correct list |
| **4. Home Assistant** | To-do, calendar, next meal, voice, week card, dashboard, Sunday reminder | A meal moved on the kitchen dashboard moves in the app |
| **5. Recipes** | Import one shared URL, review ingredients, ongoing-recipe screen | A Ricardo recipe goes from Share to the menu |
| **6. Lufa** | Search link per item in the order view; basket automation only as an experiment | The Sunday order is faster than today |

Step 2 did not wait for the KitchenOwl notes. A design pass follows v1.

### v1 is done when
- The household has used only this app for two Lufa cycles.
- No item was lost or came back by mistake, and no edit was dropped without a notice.
- Someone shopped a whole trip in airplane mode and synced correctly afterward.
- The data was restored from an HA backup.

Automated tests focus on sync conflicts, meal needs and unit merging, where mistakes are quiet and costly. Sync tests start in step 1 and cover:
- Every grocery-list case in the conflict table, with the two phones syncing in either order.
- Chains of offline edits from one phone, and the same change sent twice.
- Ignored notices, and notices that disappear after purchase.
- Random sequences of offline edits, after which every device must show the same list.

The meal case is tested when meals arrive in step 3.

## 6. Risks

| Risk | Response |
|---|---|
| Sync loses or revives items | Built first and tested as described above. If it proves unreliable in step 1, reconsider Automerge, a library for merging offline edits. |
| Too many conflict notices become annoying | Ask only in the cases listed. Count notices during the v1 trial and adjust. |
| Phones without Tailscale miss changes while out | Accepted at first. "Last synced" is always visible. |
| Tailscale needs a tag on the HA device, which can change existing access | Review access rules before adding it |
| An older app or integration stops working after a server update | Follow the compatibility rule in section 4 and test it with changes queued by an older app. |
| HA updates break the integration | Keep it thin. The app works without it. |
| French voice phrase does not reach our list | Not tested in step 1: test it in step 4. Fallback: a custom phrase. |
| Ricardo's terms or page format | One recipe at a time, private copy, source link. Check the terms and a French page before step 5. |
| Lufa has no official API | Ask Lufa first. Never store the password or place orders automatically. |

## 7. Still open

- **Android app ID:** proposed `io.github.davidcharbonnier.atable`. Must be final before the app goes on everyone's phones in step 2, because changing it means reinstalling.
- **Visual design:** pass planned after v1.
- **Website:** decide after the v1 trial.
- **KitchenOwl notes:** may still change the list screens.
- **Lufa's answer** about personal access.
