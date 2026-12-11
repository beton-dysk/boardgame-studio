# ESP32 device API

Remote control of an ESP-WROOM-32 DevKit (30-pin) with a 16x2 HD44780 LCD on a
PCF8574 I2C backpack (SDA=GPIO21, SCL=GPIO22, address `0x27` or `0x3F`). The
ESP sits behind NAT on home Wi-Fi, so it talks to the server by HTTPS
long-polling (no inbound connections). State is in memory only (lost on
restart, at most 16 devices).

## Auth

- **Device endpoints** (`poll`, `report`): header `Authorization: Bearer <token>`,
  token from env `DEVICE_TOKEN` (constant-time compare). `DEVICE_TOKEN`
  empty/unset: every `/api/devices*` route answers `404`. Wrong token: `401`.
- **Panel endpoints** (`GET /api/devices`, `PUT .../state`, `POST .../action`):
  the lab session (cookie from `POST /api/lab/login`, or the
  `x-lab-password` header), see `docs/lab-api.md`. `LAB_PASSWORD` unset: `404`.

Device id: `[a-z0-9-]{1,32}`, created on first contact. Errors are
`{"error":{"code","message"}}` (`400` validation, `409` device limit).

## Desired state

```json
{"rev":7,
 "lcd":{"lines":["Hello","World"],"backlight":true,"brightness":255},
 "pins":[{"pin":2,"mode":"output","value":1},{"pin":25,"mode":"pwm","value":128},{"pin":34,"mode":"input"}],
 "action":{"seq":3,"kind":"none"}}
```

- `rev` is server-owned and increments on every change.
- `lcd.lines`: exactly 2 strings; the server truncates each to 16 characters.
  Non-ASCII is allowed; the firmware maps Polish letters to ASCII.
- `lcd.brightness` 0-255 (0 = backlight off); `lcd.backlight` bool.
- `pins[].mode`: `off` | `output` (value 0/1) | `pwm` (value 0-255) | `input` |
  `input_pullup`. Output/pwm/input/input_pullup on GPIO 2, 4, 5, 12, 13, 14,
  15, 16, 17, 18, 19, 23, 25, 26, 27, 32, 33; input/input_pullup only on 34,
  35, 36 (VP), 39 (VN). Everything else (0, 1, 3, 6-11, 21, 22, ...) is
  rejected with `400`. At most one entry per pin.
- `action.kind`: `none` | `reboot` | `i2c_scan` | `blink` (backlight blinks 3x
  plus onboard LED GPIO2). The firmware runs an action once per new `seq`.

## Device report

```json
{"fw":"0.1.0","ip":"192.168.1.50","rssi":-60,"uptime_s":123,"applied_rev":7,
 "lcd_addr":"0x27","i2c":["0x27"],"inputs":[{"pin":34,"value":0}],
 "msg":"free text, max 200 chars"}
```

Any JSON object is stored as is (`msg` is truncated to 200 characters).

## Endpoints

### `GET /api/devices/{id}/poll?rev=N` (device)

Long-poll. `200` + state immediately if the state's `rev` differs from `N` (or
`rev` is missing); otherwise waits up to 25 s (`DEVICE_POLL_TIMEOUT_MS`) for a
change and returns `200` + state, or `204` on timeout. Updates `last_seen`.

```sh
curl -H "Authorization: Bearer $DEVICE_TOKEN" \
  "https://boardgame-studio.osabosa.pl/api/devices/esp1/poll?rev=7"
```

### `POST /api/devices/{id}/report` (device)

Body: the report above. Stores it, updates `last_seen`, answers `204`.

```sh
curl -X POST -H "Authorization: Bearer $DEVICE_TOKEN" -H 'content-type: application/json' \
  -d '{"fw":"0.1.0","applied_rev":7}' https://boardgame-studio.osabosa.pl/api/devices/esp1/report
```

Firmware loop: after each poll response apply the state and POST a report;
also POST a report every 2 s while input pins are configured, and at boot.

### `GET /api/devices` (panel)

```json
{"devices":[{"id":"esp1","online":true,"last_seen_ms_ago":900,
 "report":{},"report_ms_ago":1200,"state":{}}]}
```

`online` = last contact less than 40 s ago; `report`/`*_ms_ago` may be `null`.

### `PUT /api/devices/{id}/state` (panel)

Body `{"lcd"?: {partial lcd}, "pins"?: [full list]}`. Validates, `rev++`, wakes
pollers, returns the state. Creates the device if missing.

```sh
curl -X PUT -H "x-lab-password: $STUDIO_PASSWORD" -H 'content-type: application/json' \
  -d '{"lcd":{"lines":["Hello","World"]},"pins":[{"pin":2,"mode":"output","value":1}]}' \
  https://boardgame-studio.osabosa.pl/api/devices/esp1/state
```

### `POST /api/devices/{id}/action` (panel)

Body `{"kind":"reboot"|"i2c_scan"|"blink"}`. `action.seq++`, `rev++`, wakes
pollers, returns the state.

```sh
curl -X POST -H "x-lab-password: $STUDIO_PASSWORD" -H 'content-type: application/json' \
  -d '{"kind":"blink"}' https://boardgame-studio.osabosa.pl/api/devices/esp1/action
```
