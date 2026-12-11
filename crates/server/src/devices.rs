//! ESP32 remote-control API (`/api/devices`, contract: `docs/devices-api.md`).
//!
//! The device long-polls for its desired state and posts reports; the panel
//! (lab session) edits the state. Everything lives in memory.

use crate::lab::{authorize, ct_eq};
use crate::{lock, AppState};
use axum::extract::{Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant};
use tokio::sync::watch;

const MAX_DEVICES: usize = 16;
const ONLINE_WITHIN: Duration = Duration::from_secs(40);
const LCD_COLS: usize = 16;
const MAX_MSG: usize = 200;
const GPIO_FULL: &[u8] = &[
    2, 4, 5, 12, 13, 14, 15, 16, 17, 18, 19, 23, 25, 26, 27, 32, 33,
];
const GPIO_INPUT_ONLY: &[u8] = &[34, 35, 36, 39];

#[derive(Clone, Debug, PartialEq)]
struct Lcd {
    lines: [String; 2],
    backlight: bool,
    brightness: u8,
}

impl Default for Lcd {
    fn default() -> Self {
        Lcd {
            lines: [String::new(), String::new()],
            backlight: true,
            brightness: 255,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
struct Pin {
    pin: u8,
    mode: String,
    value: Option<u8>,
}

struct Device {
    lcd: Lcd,
    pins: Vec<Pin>,
    action_seq: u64,
    action_kind: String,
    last_seen: Option<Instant>,
    report: Option<(Value, Instant)>,
    /// Carries the current `rev`; pollers wait on it.
    rev: watch::Sender<u64>,
}

impl Device {
    fn new() -> Self {
        Device {
            lcd: Lcd::default(),
            pins: Vec::new(),
            action_seq: 0,
            action_kind: "none".into(),
            last_seen: None,
            report: None,
            rev: watch::channel(0).0,
        }
    }

    fn state(&self) -> Value {
        let pins: Vec<Value> = self
            .pins
            .iter()
            .map(|p| match p.value {
                Some(v) => json!({"pin": p.pin, "mode": p.mode, "value": v}),
                None => json!({"pin": p.pin, "mode": p.mode}),
            })
            .collect();
        json!({
            "rev": *self.rev.borrow(),
            "lcd": {
                "lines": self.lcd.lines,
                "backlight": self.lcd.backlight,
                "brightness": self.lcd.brightness,
            },
            "pins": pins,
            "action": {"seq": self.action_seq, "kind": self.action_kind},
        })
    }

    fn bump(&self) {
        self.rev.send_modify(|r| *r += 1);
    }
}

/// In-memory registry of devices, keyed by id.
#[derive(Default)]
pub struct Devices(Mutex<BTreeMap<String, Device>>);

fn err(status: StatusCode, code: &str, message: &str) -> Response {
    (
        status,
        Json(json!({"error": {"code": code, "message": message}})),
    )
        .into_response()
}

fn bad(message: &str) -> Response {
    err(StatusCode::BAD_REQUEST, "bad_request", message)
}

fn not_found() -> Response {
    err(StatusCode::NOT_FOUND, "not_found", "unknown API path")
}

fn valid_id(id: &str) -> bool {
    (1..=32).contains(&id.len())
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// Device auth: 404 without a configured token, 401 on a wrong one.
fn device_auth(state: &AppState, headers: &HeaderMap, id: &str) -> Result<(), Response> {
    let Some(token) = state.settings().device_token.as_deref() else {
        return Err(not_found());
    };
    let given = headers
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Bearer "))
        .unwrap_or("");
    if !ct_eq(given.as_bytes(), token.as_bytes()) {
        return Err(err(
            StatusCode::UNAUTHORIZED,
            "unauthorized",
            "device token required",
        ));
    }
    check_id(id)
}

/// Panel auth: 404 unless the device API is on, then the lab session.
fn panel_auth(state: &AppState, headers: &HeaderMap, id: &str) -> Result<(), Response> {
    if state.settings().device_token.is_none() {
        return Err(not_found());
    }
    authorize(state, headers)?;
    check_id(id)
}

fn check_id(id: &str) -> Result<(), Response> {
    if valid_id(id) {
        Ok(())
    } else {
        Err(bad("device id must match [a-z0-9-]{1,32}"))
    }
}

fn get_or_create<'a>(
    map: &'a mut BTreeMap<String, Device>,
    id: &str,
) -> Result<&'a mut Device, Response> {
    if !map.contains_key(id) {
        if map.len() >= MAX_DEVICES {
            return Err(err(
                StatusCode::CONFLICT,
                "too_many_devices",
                "device limit reached",
            ));
        }
        map.insert(id.to_string(), Device::new());
    }
    Ok(map.get_mut(id).expect("just inserted"))
}

fn parse_lcd_patch(cur: &Lcd, v: &Value) -> Result<Lcd, String> {
    let o = v.as_object().ok_or("lcd must be an object")?;
    let mut lcd = cur.clone();
    if let Some(lines) = o.get("lines") {
        let a = lines
            .as_array()
            .filter(|a| a.len() == 2)
            .ok_or("lcd.lines must be an array of exactly 2 strings")?;
        for (i, l) in a.iter().enumerate() {
            let s = l.as_str().ok_or("lcd.lines must be an array of strings")?;
            lcd.lines[i] = s.chars().take(LCD_COLS).collect();
        }
    }
    if let Some(b) = o.get("backlight") {
        lcd.backlight = b.as_bool().ok_or("lcd.backlight must be a boolean")?;
    }
    if let Some(b) = o.get("brightness") {
        let n = b
            .as_i64()
            .filter(|n| (0..=255).contains(n))
            .ok_or("lcd.brightness must be an integer 0-255")?;
        lcd.brightness = n as u8;
    }
    Ok(lcd)
}

fn parse_pins(v: &Value) -> Result<Vec<Pin>, String> {
    let a = v.as_array().ok_or("pins must be an array")?;
    let mut out: Vec<Pin> = Vec::new();
    for e in a {
        let o = e.as_object().ok_or("pins entries must be objects")?;
        let pin = o
            .get("pin")
            .and_then(Value::as_u64)
            .filter(|p| *p <= 255)
            .ok_or("pin must be a GPIO number")? as u8;
        let input_only = GPIO_INPUT_ONLY.contains(&pin);
        if !input_only && !GPIO_FULL.contains(&pin) {
            return Err(format!("GPIO {pin} is not allowed"));
        }
        if out.iter().any(|p| p.pin == pin) {
            return Err(format!("GPIO {pin} listed twice"));
        }
        let mode = o
            .get("mode")
            .and_then(Value::as_str)
            .ok_or("pin mode is required")?;
        let value = match mode {
            "off" | "input" | "input_pullup" => None,
            "output" | "pwm" => {
                let max = if mode == "output" { 1 } else { 255 };
                let n = o
                    .get("value")
                    .and_then(Value::as_i64)
                    .filter(|n| (0..=max).contains(n))
                    .ok_or_else(|| format!("GPIO {pin}: value must be an integer 0-{max}"))?;
                Some(n as u8)
            }
            _ => return Err(format!("GPIO {pin}: unknown mode {mode:?}")),
        };
        if input_only && matches!(mode, "output" | "pwm") {
            return Err(format!("GPIO {pin} is input-only"));
        }
        out.push(Pin {
            pin,
            mode: mode.to_string(),
            value,
        });
    }
    Ok(out)
}

#[derive(Deserialize)]
struct PollQuery {
    rev: Option<u64>,
}

async fn poll(
    State(state): State<AppState>,
    Path(id): Path<String>,
    Query(q): Query<PollQuery>,
    headers: HeaderMap,
) -> Response {
    if let Err(r) = device_auth(&state, &headers, &id) {
        return r;
    }
    let (mut rx, snapshot) = {
        let mut map = lock(&state.devices().0);
        let dev = match get_or_create(&mut map, &id) {
            Ok(d) => d,
            Err(r) => return r,
        };
        dev.last_seen = Some(Instant::now());
        (dev.rev.subscribe(), dev.state())
    };
    // A missing `rev` (first contact) never matches a state.
    if q.rev != Some(*rx.borrow()) {
        return Json(snapshot).into_response();
    }
    let wait = tokio::time::timeout(state.settings().device_poll_timeout, rx.changed()).await;
    let map = lock(&state.devices().0);
    let Some(dev) = map.get(&id) else {
        return StatusCode::NO_CONTENT.into_response();
    };
    match wait {
        Ok(Ok(())) => Json(dev.state()).into_response(),
        _ => StatusCode::NO_CONTENT.into_response(),
    }
}

async fn report(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = device_auth(&state, &headers, &id) {
        return r;
    }
    let Value::Object(mut o) = body else {
        return bad("report must be a JSON object");
    };
    if let Some(Value::String(m)) = o.get_mut("msg") {
        *m = m.chars().take(MAX_MSG).collect();
    }
    let mut map = lock(&state.devices().0);
    let dev = match get_or_create(&mut map, &id) {
        Ok(d) => d,
        Err(r) => return r,
    };
    let now = Instant::now();
    dev.last_seen = Some(now);
    dev.report = Some((Value::Object(o), now));
    StatusCode::NO_CONTENT.into_response()
}

fn ms_ago(t: Instant) -> u64 {
    t.elapsed().as_millis() as u64
}

async fn list(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Err(r) = panel_auth(&state, &headers, "x") {
        return r;
    }
    let map = lock(&state.devices().0);
    let devices: Vec<Value> = map
        .iter()
        .map(|(id, d)| {
            json!({
                "id": id,
                "online": d.last_seen.is_some_and(|t| t.elapsed() < ONLINE_WITHIN),
                "last_seen_ms_ago": d.last_seen.map(ms_ago),
                "report": d.report.as_ref().map(|(r, _)| r),
                "report_ms_ago": d.report.as_ref().map(|(_, t)| ms_ago(*t)),
                "state": d.state(),
            })
        })
        .collect();
    Json(json!({ "devices": devices })).into_response()
}

async fn put_state(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<Value>,
) -> Response {
    if let Err(r) = panel_auth(&state, &headers, &id) {
        return r;
    }
    let Some(o) = body.as_object() else {
        return bad("body must be a JSON object");
    };
    let mut map = lock(&state.devices().0);
    // Validate against the current state before creating anything.
    let cur = map.get(&id).map(|d| d.lcd.clone()).unwrap_or_default();
    let lcd = match o.get("lcd").map(|v| parse_lcd_patch(&cur, v)).transpose() {
        Ok(l) => l,
        Err(e) => return bad(&e),
    };
    let pins = match o.get("pins").map(parse_pins).transpose() {
        Ok(p) => p,
        Err(e) => return bad(&e),
    };
    let dev = match get_or_create(&mut map, &id) {
        Ok(d) => d,
        Err(r) => return r,
    };
    if let Some(l) = lcd {
        dev.lcd = l;
    }
    if let Some(p) = pins {
        dev.pins = p;
    }
    dev.bump();
    Json(dev.state()).into_response()
}

#[derive(Deserialize)]
struct ActionBody {
    kind: String,
}

async fn action(
    State(state): State<AppState>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(body): Json<ActionBody>,
) -> Response {
    if let Err(r) = panel_auth(&state, &headers, &id) {
        return r;
    }
    if !matches!(body.kind.as_str(), "reboot" | "i2c_scan" | "blink") {
        return bad("kind must be reboot, i2c_scan or blink");
    }
    let mut map = lock(&state.devices().0);
    let dev = match get_or_create(&mut map, &id) {
        Ok(d) => d,
        Err(r) => return r,
    };
    dev.action_seq += 1;
    dev.action_kind = body.kind;
    dev.bump();
    Json(dev.state()).into_response()
}

pub fn router() -> Router<AppState> {
    Router::new()
        .route("/", get(list))
        .route("/{id}/poll", get(poll))
        .route("/{id}/report", post(report))
        .route("/{id}/state", put(put_state))
        .route("/{id}/action", post(action))
}
