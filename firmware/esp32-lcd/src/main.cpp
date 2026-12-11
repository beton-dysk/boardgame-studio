// ESP32 LCD remote-control firmware (device side of docs/devices-api.md).
// Long-polls the server for the desired state, applies it (LCD, backlight,
// pins, one-shot actions) and reports back.
#include <Arduino.h>
#include <ArduinoJson.h>
#include <HTTPClient.h>
#include <LiquidCrystal_I2C.h>
#include <WiFi.h>
#include <WiFiClientSecure.h>
#include <Wire.h>
#include <vector>

#include "config.h"

#define FW_VERSION "0.1.1"
#define ONBOARD_LED 2
#define BL_CHANNEL 0
#define PWM_FREQ 5000
#define PWM_BITS 8
#define POLL_TIMEOUT_MS 30000
#define REPORT_INTERVAL_MS 2000

enum PinMode_ : uint8_t { M_OFF, M_OUTPUT, M_PWM, M_INPUT, M_INPUT_PULLUP };

static LiquidCrystal_I2C *lcd = nullptr;
static uint8_t lcdAddr = 0;
static std::vector<uint8_t> i2cFound;

static SemaphoreHandle_t mtx;  // guards pin state, report building and sending
static uint8_t curMode[40];
static uint8_t curVal[40];
static int8_t pwmChan[40];

static long appliedRev = 0;
static long lastSeq = -1;  // -1 = first state not seen yet (never run an action at boot)
static bool backlightOn = true;
static int brightness = 255;
static String lastMsg = "boot";

// Test device: certificate validation is skipped so it works without
// maintaining a CA bundle. The token still protects the API. To pin the
// Cloudflare root CA later, replace setInsecure() with setCACert(<pem>).
static void configureTls(WiFiClientSecure &c) { c.setInsecure(); }

// ---------- LCD helpers ----------

// Maps UTF-8 text to plain ASCII (Polish letters lose their diacritics).
static String toAscii(const String &s) {
  String out;
  size_t i = 0, n = s.length();
  while (i < n) {
    uint8_t b = s[i];
    uint32_t cp;
    size_t len;
    if (b < 0x80) { cp = b; len = 1; }
    else if ((b & 0xE0) == 0xC0 && i + 1 < n) { cp = ((b & 0x1F) << 6) | (s[i + 1] & 0x3F); len = 2; }
    else if ((b & 0xF0) == 0xE0 && i + 2 < n) { cp = ((b & 0x0F) << 12) | ((s[i + 1] & 0x3F) << 6) | (s[i + 2] & 0x3F); len = 3; }
    else if ((b & 0xF8) == 0xF0 && i + 3 < n) { cp = '?'; len = 4; }
    else { cp = '?'; len = 1; }
    i += len;
    char c = '?';
    switch (cp) {
      case 0x105: c = 'a'; break;
      case 0x104: c = 'A'; break;
      case 0x107: c = 'c'; break;
      case 0x106: c = 'C'; break;
      case 0x119: c = 'e'; break;
      case 0x118: c = 'E'; break;
      case 0x142: c = 'l'; break;
      case 0x141: c = 'L'; break;
      case 0x144: c = 'n'; break;
      case 0x143: c = 'N'; break;
      case 0xF3: c = 'o'; break;
      case 0xD3: c = 'O'; break;
      case 0x15B: c = 's'; break;
      case 0x15A: c = 'S'; break;
      case 0x17A: case 0x17C: c = 'z'; break;
      case 0x179: case 0x17B: c = 'Z'; break;
      default: if (cp >= 32 && cp < 127) c = (char)cp; break;
    }
    out += c;
  }
  return out;
}

static void lcdLine(int row, const String &text) {
  if (!lcd) return;
  String t = toAscii(text);
  if (t.length() > 16) t = t.substring(0, 16);
  while (t.length() < 16) t += ' ';
  lcd->setCursor(0, row);
  lcd->print(t);
}

static void lcdStatus(const String &a, const String &b) {
  lcdLine(0, a);
  lcdLine(1, b);
}

static void applyBacklight() {
  if (!lcd) return;
  int level = backlightOn ? brightness : 0;
  if (BACKLIGHT_PWM_PIN >= 0) {
    lcd->backlight();  // PCF8574 stays on, the PWM pin does the dimming
    ledcWrite(BL_CHANNEL, level);
  } else if (level > 0) {
    lcd->backlight();
  } else {
    lcd->noBacklight();
  }
}

static void scanI2c() {
  std::vector<uint8_t> found;
  for (uint8_t a = 1; a < 127; a++) {
    Wire.beginTransmission(a);
    if (Wire.endTransmission() == 0) found.push_back(a);
  }
  i2cFound = found;
  Serial.printf("I2C scan: %u device(s)\n", (unsigned)found.size());
}

static String hexAddr(uint8_t a) {
  char b[8];
  snprintf(b, sizeof b, "0x%02X", a);
  return String(b);
}

// Last lcd state received from the panel, re-applied after a late LCD init.
static String lastLines[2];
static bool haveLcdState = false;
static bool lcdOnBus = false;  // LCD address present in the latest scan

static void applyLcdState() {
  if (!lcd || !haveLcdState) return;
  lcdLine(0, lastLines[0]);
  lcdLine(1, lastLines[1]);
  applyBacklight();
}

// Picks the LCD address from the latest scan and creates the display object.
// Returns true when the LCD was newly initialized. An existing object is kept
// (never deleted); only lcdOnBus is updated.
static bool detectLcd() {
  uint8_t addr = 0;
  for (uint8_t a : i2cFound)
    if (a == 0x27 || a == 0x3F) { addr = a; break; }
  if (!addr && !i2cFound.empty()) addr = i2cFound[0];
  if (lcd) {
    lcdOnBus = false;
    for (uint8_t a : i2cFound)
      if (a == lcdAddr) lcdOnBus = true;
    if (!lcdOnBus) Serial.printf("LCD %s missing in scan\n", hexAddr(lcdAddr).c_str());
    return false;
  }
  if (!addr) {
    Serial.println("No I2C device found: LCD disabled, check wiring");
    return false;
  }
  lcdAddr = addr;
  lcdOnBus = true;
  Serial.printf("LCD at %s\n", hexAddr(lcdAddr).c_str());
  lcd = new LiquidCrystal_I2C(lcdAddr, 16, 2);
  lcd->init();
  lcd->backlight();
  lcd->clear();
  applyLcdState();
  return true;
}

static void initLcd() {
  Wire.begin(21, 22);
  scanI2c();
  detectLcd();
}

// ---------- pins ----------

static void releasePin(int pin) {
  if (pwmChan[pin] >= 0) {
    ledcDetachPin(pin);
    pwmChan[pin] = -1;
  }
  pinMode(pin, INPUT);
  curMode[pin] = M_OFF;
}

static int allocChannel() {
  bool used[16] = {false};
  used[BL_CHANNEL] = true;
  for (int p = 0; p < 40; p++)
    if (pwmChan[p] >= 0) used[pwmChan[p]] = true;
  for (int c = 1; c < 16; c++)
    if (!used[c]) return c;
  return -1;
}

static void configurePin(int pin, uint8_t mode, int value) {
  if (pin < 0 || pin > 39) return;
  if (pwmChan[pin] >= 0 && mode != M_PWM) releasePin(pin);
  switch (mode) {
    case M_OUTPUT:
      pinMode(pin, OUTPUT);
      digitalWrite(pin, value ? HIGH : LOW);
      break;
    case M_PWM: {
      if (pwmChan[pin] < 0) {
        int ch = allocChannel();
        if (ch < 0) { lastMsg = "no free PWM channel"; return; }
        pwmChan[pin] = ch;
        ledcSetup(ch, PWM_FREQ, PWM_BITS);
        ledcAttachPin(pin, ch);
      }
      ledcWrite(pwmChan[pin], constrain(value, 0, 255));
      break;
    }
    case M_INPUT: pinMode(pin, INPUT); break;
    case M_INPUT_PULLUP: pinMode(pin, INPUT_PULLUP); break;
    default: releasePin(pin); break;
  }
  curMode[pin] = mode;
  curVal[pin] = value;
}

static uint8_t parseMode(const char *m) {
  if (!m) return M_OFF;
  if (!strcmp(m, "output")) return M_OUTPUT;
  if (!strcmp(m, "pwm")) return M_PWM;
  if (!strcmp(m, "input")) return M_INPUT;
  if (!strcmp(m, "input_pullup")) return M_INPUT_PULLUP;
  return M_OFF;
}

static bool hasInputs() {
  for (int p = 0; p < 40; p++)
    if (curMode[p] == M_INPUT || curMode[p] == M_INPUT_PULLUP) return true;
  return false;
}

static void applyPins(JsonArrayConst pins) {
  bool listed[40] = {false};
  for (JsonObjectConst e : pins) {
    int pin = e["pin"] | -1;
    if (pin < 0 || pin > 39) continue;
    listed[pin] = true;
    configurePin(pin, parseMode(e["mode"] | "off"), e["value"] | 0);
  }
  for (int p = 0; p < 40; p++)
    if (!listed[p] && curMode[p] != M_OFF) releasePin(p);  // removed from the list -> INPUT
}

// ---------- report ----------

static bool sendReport(WiFiClientSecure &client, const String &msg) {
  if (WiFi.status() != WL_CONNECTED) return false;
  String body;
  {
    xSemaphoreTake(mtx, portMAX_DELAY);
    JsonDocument doc;
    doc["fw"] = FW_VERSION;
    doc["ip"] = WiFi.localIP().toString();
    doc["rssi"] = WiFi.RSSI();
    doc["uptime_s"] = (uint32_t)(millis() / 1000);
    doc["applied_rev"] = appliedRev;
    if (lcdAddr && lcdOnBus) doc["lcd_addr"] = hexAddr(lcdAddr);
    JsonArray i2c = doc["i2c"].to<JsonArray>();
    for (uint8_t a : i2cFound) i2c.add(hexAddr(a));
    JsonArray inputs = doc["inputs"].to<JsonArray>();
    for (int p = 0; p < 40; p++) {
      if (curMode[p] == M_INPUT || curMode[p] == M_INPUT_PULLUP) {
        JsonObject o = inputs.add<JsonObject>();
        o["pin"] = p;
        o["value"] = digitalRead(p);
      }
    }
    String m = msg.length() ? msg : lastMsg;
    if (m.length() > 200) m = m.substring(0, 200);
    doc["msg"] = m;
    serializeJson(doc, body);
    xSemaphoreGive(mtx);
  }

  HTTPClient http;
  http.setTimeout(10000);
  String url = String(SERVER_URL) + "/api/devices/" + DEVICE_ID + "/report";
  if (!http.begin(client, url)) return false;
  http.addHeader("Authorization", "Bearer " DEVICE_TOKEN);
  http.addHeader("Content-Type", "application/json");
  int code = http.POST(body);
  http.end();
  if (code != 204 && code != 200) {
    Serial.printf("report failed: %d\n", code);
    return false;
  }
  return true;
}

// Background task: periodic input reports while input pins are configured.
// Uses its own TLS client so it can run while the main loop is long-polling.
static void reportTask(void *) {
  WiFiClientSecure client;
  configureTls(client);
  for (;;) {
    vTaskDelay(REPORT_INTERVAL_MS / portTICK_PERIOD_MS);
    if (hasInputs()) sendReport(client, "");
  }
}

// ---------- actions ----------

static void blinkAction() {
  pinMode(ONBOARD_LED, OUTPUT);
  for (int i = 0; i < 3; i++) {
    digitalWrite(ONBOARD_LED, HIGH);
    if (lcd) lcd->noBacklight();
    delay(250);
    digitalWrite(ONBOARD_LED, LOW);
    if (lcd) lcd->backlight();
    delay(250);
  }
  applyBacklight();
  // Restore GPIO2 as configured by the panel.
  uint8_t m = curMode[ONBOARD_LED];
  int v = curVal[ONBOARD_LED];
  if (m == M_OFF) pinMode(ONBOARD_LED, INPUT);
  else configurePin(ONBOARD_LED, m, v);
}

static void runAction(const char *kind) {
  Serial.printf("action: %s\n", kind);
  if (!strcmp(kind, "blink")) {
    blinkAction();
    lastMsg = "blink done";
  } else if (!strcmp(kind, "i2c_scan")) {
    scanI2c();
    bool fresh = detectLcd();
    String s;
    for (uint8_t a : i2cFound) s += hexAddr(a) + " ";
    lastMsg = "i2c: " + (s.length() ? s : String("none"));
    if (fresh) lastMsg += "(LCD initialized)";
    else if (lcd && !lcdOnBus) lastMsg += "(LCD " + hexAddr(lcdAddr) + " missing)";
  } else if (!strcmp(kind, "reboot")) {
    lcdStatus("Rebooting...", "");
    delay(300);
    ESP.restart();
  }
}

// ---------- state ----------

static void applyState(JsonObjectConst st) {
  xSemaphoreTake(mtx, portMAX_DELAY);
  JsonObjectConst l = st["lcd"];
  if (!l.isNull()) {
    JsonArrayConst lines = l["lines"];
    lastLines[0] = String((const char *)(lines[0] | ""));
    lastLines[1] = String((const char *)(lines[1] | ""));
    backlightOn = l["backlight"] | true;
    brightness = constrain((int)(l["brightness"] | 255), 0, 255);
    haveLcdState = true;
    applyLcdState();
  }
  JsonArrayConst pins = st["pins"];
  if (!pins.isNull()) applyPins(pins);
  appliedRev = st["rev"] | appliedRev;

  long seq = st["action"]["seq"] | 0;
  const char *kind = st["action"]["kind"] | "none";
  bool run = lastSeq >= 0 && seq != lastSeq && strcmp(kind, "none") != 0;
  lastSeq = seq;
  if (run) runAction(kind);
  xSemaphoreGive(mtx);
}

// ---------- Wi-Fi ----------

static void connectWifi() {
  lcdStatus("WiFi...", "");
  Serial.printf("Connecting to %s\n", WIFI_SSID);
  WiFi.mode(WIFI_STA);
  WiFi.setAutoReconnect(true);
  WiFi.begin(WIFI_SSID, WIFI_PASS);
  uint32_t t0 = millis();
  while (WiFi.status() != WL_CONNECTED) {
    delay(250);
    if (millis() - t0 > 20000) {  // retry the association
      WiFi.disconnect();
      WiFi.begin(WIFI_SSID, WIFI_PASS);
      t0 = millis();
    }
  }
  Serial.printf("Wi-Fi up, IP %s\n", WiFi.localIP().toString().c_str());
  lcdStatus("WiFi OK", WiFi.localIP().toString());
}

// ---------- main ----------

static WiFiClientSecure pollClient;
static uint32_t backoffMs = 1000;

void setup() {
  Serial.begin(115200);
  delay(200);
  Serial.println("\nesp32-lcd firmware " FW_VERSION);
  mtx = xSemaphoreCreateMutex();
  memset(curMode, 0, sizeof curMode);
  memset(curVal, 0, sizeof curVal);
  memset(pwmChan, -1, sizeof pwmChan);
  if (BACKLIGHT_PWM_PIN >= 0) {
    ledcSetup(BL_CHANNEL, PWM_FREQ, PWM_BITS);
    ledcAttachPin(BACKLIGHT_PWM_PIN, BL_CHANNEL);
    ledcWrite(BL_CHANNEL, 255);
  }
  initLcd();
  connectWifi();
  configureTls(pollClient);
  sendReport(pollClient, "boot");
  xTaskCreatePinnedToCore(reportTask, "report", 12288, nullptr, 1, nullptr, 0);
}

static uint32_t lastLcdScanMs = 0;

void loop() {
  if (!lcd && millis() - lastLcdScanMs >= 5000) {
    lastLcdScanMs = millis();
    xSemaphoreTake(mtx, portMAX_DELAY);
    scanI2c();
    bool fresh = detectLcd();
    if (fresh) lastMsg = "LCD detected at " + hexAddr(lcdAddr);
    xSemaphoreGive(mtx);
    if (fresh) sendReport(pollClient, "");
  }
  if (WiFi.status() != WL_CONNECTED) {
    Serial.println("Wi-Fi lost, reconnecting");
    connectWifi();
  }

  HTTPClient http;
  http.setTimeout(POLL_TIMEOUT_MS);
  http.setReuse(true);
  String url = String(SERVER_URL) + "/api/devices/" + DEVICE_ID + "/poll?rev=" + appliedRev;
  if (!http.begin(pollClient, url)) {
    delay(backoffMs);
    return;
  }
  http.addHeader("Authorization", "Bearer " DEVICE_TOKEN);
  int code = http.GET();
  if (code == 200) {
    JsonDocument doc;
    DeserializationError err = deserializeJson(doc, http.getStream());
    http.end();
    backoffMs = 1000;
    if (err) {
      Serial.printf("bad JSON: %s\n", err.c_str());
      lastMsg = String("bad JSON: ") + err.c_str();
      return;
    }
    applyState(doc.as<JsonObjectConst>());
    Serial.printf("applied rev %ld\n", appliedRev);
    lastMsg = "applied rev " + String(appliedRev);
    sendReport(pollClient, "");
  } else if (code == 204) {
    http.end();
    backoffMs = 1000;
  } else {
    Serial.printf("poll error: %d, retry in %u ms\n", code, (unsigned)backoffMs);
    http.end();
    pollClient.stop();
    delay(backoffMs);
    backoffMs = min<uint32_t>(backoffMs * 2, 30000);
  }
}
