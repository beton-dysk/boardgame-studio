# esp32-lcd firmware

Remote-control test firmware for an **ESP-WROOM-32 DevKit (30-pin)** with a
**16x2 HD44780 LCD** on a **PCF8574 I2C backpack**. The ESP sits on home Wi-Fi
behind NAT and talks to the boardgame-studio server by HTTPS long-polling (no
inbound connections). The web panel on the server controls the LCD text,
brightness, ESP pins and a few one-shot actions. The contract is in
`docs/devices-api.md`.

What it does:

- connects to Wi-Fi (LCD shows `WiFi...`, then the IP on line 2),
- finds the LCD by scanning the I2C bus (0x27, 0x3F, else the first device),
- long-polls `GET /api/devices/<id>/poll?rev=N` (HTTP timeout 30 s), applies the
  state and `POST`s a report; with input pins configured it also reports every 2 s,
- maps Polish letters to ASCII on the LCD (the HD44780 has no such glyphs),
- runs each action (`reboot`, `i2c_scan`, `blink`) once per new `seq`
  (the first state after boot never triggers an action),
- retries with backoff on server errors and reconnects on Wi-Fi loss,
- logs to Serial at 115200 baud.

## Wiring

| LCD backpack | ESP32 DevKit |
|--------------|--------------|
| GND          | GND          |
| VCC          | VIN (5 V from USB) |
| SDA          | D21 (GPIO21) |
| SCL          | D22 (GPIO22) |

Notes:

- The LCD needs 5 V, so use **VIN**, not 3V3.
- The backpack pulls SDA/SCL up to 5 V. That usually works with the ESP32
  (the pins tolerate it in practice, although they are officially 3.3 V), but a
  bidirectional I2C level shifter is the safe option.
- The blue potentiometer on the backpack sets the **contrast**. If you see
  only blocks or nothing, turn it slowly.
- Real brightness dimming needs a rewiring: the backpack's backlight is only
  switched on/off through the PCF8574. To dim it, remove the `LED` jumper and
  feed the LED anode through an NPN transistor (e.g. 2N2222: base via ~1 kΩ to
  a free GPIO, emitter to GND, collector to the LED pin of the backpack, the
  anode side stays on 5 V) and set `BACKLIGHT_PWM_PIN` in `config.h` to that GPIO.
  Without it, brightness `0` means off and anything else means on.

## Configuration

```sh
cd firmware/esp32-lcd
cp include/config.example.h include/config.h
```

Edit `include/config.h`: `WIFI_SSID`, `WIFI_PASS`, `SERVER_URL`, `DEVICE_ID`,
`DEVICE_TOKEN` (must equal the server's `DEVICE_TOKEN`), `BACKLIGHT_PWM_PIN`.
`config.h` is gitignored; never commit real secrets.

TLS: the firmware uses `setInsecure()` (no certificate check) because this is a
test device. The bearer token still protects the API. Pinning the Cloudflare
root CA via `setCACert()` is a later option.

## Flash with PlatformIO

VS Code: install the PlatformIO IDE extension, open this folder and use
*Upload* and *Monitor* in the status bar. CLI:

```sh
pio run -t upload
pio device monitor      # 115200 baud
```

If the upload hangs at `Connecting...`, hold the **BOOT** button on the board
until it starts writing. If the board is not seen as a serial port, install the
USB-UART driver for your board: **CP2102** (Silicon Labs) or **CH340**.

## Arduino IDE alternative

1. Install the *esp32 by Espressif Systems* board package (Boards Manager).
2. Select board **ESP32 Dev Module**.
3. Install libraries *LiquidCrystal_I2C* (Marco Schwartz) and *ArduinoJson* (v7).
4. Copy `src/main.cpp` to `esp32-lcd/esp32-lcd.ino` and `include/config.h`
   next to it, then upload (hold BOOT if needed) and open the Serial Monitor at 115200.

## Troubleshooting

- The panel shows `Adres LCD –` while the I2C scan lists `0x27`: the LCD was
  not found at boot and was detected late. Fixed in 0.1.1 (the firmware rescans
  every 5 s and after every `i2c_scan`, then re-applies the last LCD state);
  on older firmware press EN (reset).
