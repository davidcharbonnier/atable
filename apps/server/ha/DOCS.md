# À table

The server behind the À table Android app. It keeps the household's grocery list, stores,
categories and products, syncs them between phones, including changes made offline, and logs phones
in with Home Assistant.

Update this app before updating the Android app: an older Android app keeps working with a newer
server, not the other way round.

## Which address goes where

| Where | Field | What to enter |
|---|---|---|
| Android app | Home address | This app: `http://<Home Assistant IP>:8080`. Not the address of Home Assistant itself. |
| Android app | External address | This app from outside, over HTTPS, for example `https://….ts.net:8443`. Empty if you only use it at home. |
| Android app | Home Wi-Fi names | Your Wi-Fi names. The home address is used only on these. |
| This app | `ha_url` | Usually empty. See below. |
| This app | `ha_internal_url` | Usually empty. See below. |

## Configuration

The server asks Home Assistant for its port and whether it uses SSL, so both addresses can usually
stay empty. Restart this app after changing that port or SSL setting. Values saved by an earlier version still apply: clear them to use the automatic ones.

To see the two address options, turn on **Show unused optional configuration options** in the
Configuration tab.

| Option | Meaning |
|---|---|
| `ha_url` | Home Assistant as your phones reach it: login opens this address in the browser. If empty, Home Assistant's port on the address the phone used for this app, only over plain HTTP. |
| `ha_internal_url` | Home Assistant as this app reaches it. If empty, `http://homeassistant:<port>`, or `ha_url` when Home Assistant uses SSL. |
| `log_level` | `info` by default. `debug` adds one line per request. |

Set `ha_url` if Home Assistant uses HTTPS, or if phones must log in away from home: it then has to
work from there too, for example your Tailscale name (`https://….ts.net`). Avoid `.local` names
such as `homeassistant.local`: many Android browsers cannot resolve them.

If login ends with "Home Assistant login failed", the Log tab says why. When this app cannot reach
Home Assistant, set `ha_internal_url` to `http://<Home Assistant IP>:<port>`. If Home Assistant uses
SSL, use the `https://` name on its certificate instead.

Do not expose port 8080 to the internet.
