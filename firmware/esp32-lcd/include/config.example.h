// Copy to include/config.h (gitignored) and fill in your values.
// Never commit config.h: it holds the Wi-Fi password and the device token.
#pragma once

#define WIFI_SSID "your-wifi-name"
#define WIFI_PASS "your-wifi-password"

// Server base URL, no trailing slash.
#define SERVER_URL "https://boardgame-studio.osabosa.pl"

// Device id: [a-z0-9-]{1,32}. Auto-created on the server at first contact.
#define DEVICE_ID "esp32-lcd"

// Must equal the server env DEVICE_TOKEN.
#define DEVICE_TOKEN "change-me"

// GPIO driving the LCD backlight through a transistor for real dimming
// (LED jumper rewiring, see README). -1 = only on/off through the PCF8574.
#define BACKLIGHT_PWM_PIN -1
