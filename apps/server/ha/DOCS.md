# À table

The server behind the À table Android app. It keeps the household's grocery list, syncs it between
phones, including changes made offline, and logs phones in with Home Assistant.

## Configuration

| Option | Meaning |
|---|---|
| `ha_url` | Home Assistant as your phones reach it. Login opens this address in the browser. |
| `ha_internal_url` | Home Assistant as this app reaches it. The default suits a standard install. If empty, `ha_url` is used. |

If phones must log in away from home, `ha_url` has to work from there too, for example your
Tailscale name (`https://….ts.net`).

The app's own address is `http://<Home Assistant address>:8080`. Do not expose this port to the
internet.
