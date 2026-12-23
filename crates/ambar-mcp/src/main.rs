//! Ambar Mesh — Keyless Streamable HTTP MCP Server (JSON-RPC 2.0)
//!
//! Serves live global upper-air telemetry (solar pico balloons, operational radiosondes,
//! volunteer wideband HF SDR listeners, 250 hPa ECMWF jet stream, and embedded SQLite WAL
//! wind-verification history) over Streamable HTTP at `/mcp` and `/mcp/server-card`.

use axum::{
    extract::State,
    http::{header, HeaderMap, Method, StatusCode},
    response::{IntoResponse, Redirect, Response},
    routing::{get, post},
    Json, Router,
};
use chrono::Utc;
use clap::Parser;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::{json, Map, Value};
use std::{
    collections::HashSet,
    fs::{self, OpenOptions},
    io::Write,
    net::SocketAddr,
    path::{Path, PathBuf},
    sync::{Arc, RwLock},
    time::{Instant, SystemTime},
};
use tower_http::cors::{Any, CorsLayer};
use tracing::{info, warn};

const SERVER_NAME: &str = "com.ambarmesh/upper-air";
const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");
const PROTOCOL_DEFAULT: &str = "2025-03-26";
const CANONICAL_BASE: &str = "https://ambarmesh.com";

#[derive(Parser, Debug, Clone)]
#[command(
    name = "ambar-mcp",
    version,
    about = "Ambar Mesh Streamable HTTP MCP server"
)]
struct Args {
    /// Listen address (e.g. 127.0.0.1:8964)
    #[arg(long, env = "AMBAR_MCP_BIND", default_value = "127.0.0.1:8964")]
    bind: SocketAddr,

    /// Directory containing atomic JSON snapshots (fleet.json, status.json, etc.)
    #[arg(long, env = "AMBAR_DATA_DIR", default_value = "./web/data")]
    data_dir: PathBuf,

    /// Directory containing ambar_ts.sqlite3 archive
    #[arg(long, env = "AMBAR_ARCHIVE_DIR", default_value = "./archive")]
    archive_dir: PathBuf,

    /// Optional zero-PII structured MCP call log (JSONL; stores only tool, latency, status, UA)
    #[arg(long, env = "AMBAR_MCP_LOG")]
    log_file: Option<PathBuf>,
}

#[derive(Default, Clone)]
struct SnapshotCache {
    status_mtime: Option<SystemTime>,
    status: Value,
    fleet: Value,
    rx_stations: Value,
    jet_250: Value,
    timeseries: Value,
}

struct AppState {
    data_dir: PathBuf,
    archive_dir: PathBuf,
    log_file: Option<PathBuf>,
    cache: RwLock<SnapshotCache>,
}

impl AppState {
    fn new(data_dir: PathBuf, archive_dir: PathBuf, log_file: Option<PathBuf>) -> Self {
        let st = Self {
            data_dir,
            archive_dir,
            log_file,
            cache: RwLock::new(SnapshotCache::default()),
        };
        st.refresh_if_needed();
        st
    }

    fn refresh_if_needed(&self) {
        let status_path = self.data_dir.join("status.json");
        let Ok(mtime) = fs::metadata(&status_path).and_then(|m| m.modified()) else {
            return;
        };
        {
            if let Ok(guard) = self.cache.read() {
                if guard.status_mtime == Some(mtime) {
                    return;
                }
            }
        }
        let read_json = |name: &str| -> Value {
            let p = self.data_dir.join(name);
            fs::read_to_string(&p)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok())
                .unwrap_or(Value::Null)
        };
        let fresh = SnapshotCache {
            status_mtime: Some(mtime),
            status: read_json("status.json"),
            fleet: read_json("fleet.json"),
            rx_stations: read_json("rx_stations.json"),
            jet_250: read_json("jet_250.json"),
            timeseries: read_json("timeseries.json"),
        };
        if let Ok(mut guard) = self.cache.write() {
            *guard = fresh;
        }
    }

    fn snapshot(&self) -> SnapshotCache {
        self.refresh_if_needed();
        self.cache.read().map(|g| g.clone()).unwrap_or_default()
    }

    fn log_call(&self, method: &str, tool: Option<&str>, ok: bool, ms: u128, ua: &str) {
        let Some(ref path) = self.log_file else {
            return;
        };
        let entry = json!({
            "ts": Utc::now().to_rfc3339(),
            "method": method,
            "tool": tool,
            "ok": ok,
            "ms": ms,
            "ua": ua.chars().take(120).collect::<String>(),
        });
        if let Some(parent) = path.parent() {
            let _ = fs::create_dir_all(parent);
        }
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
            let _ = writeln!(f, "{}", entry);
        }
    }
}

#[derive(Deserialize)]
struct RpcReq {
    #[serde(default)]
    jsonrpc: String,
    id: Option<Value>,
    method: String,
    #[serde(default)]
    params: Value,
}

#[derive(Serialize)]
struct ServerCard {
    #[serde(rename = "$schema")]
    schema: &'static str,
    name: &'static str,
    title: &'static str,
    version: &'static str,
    description: &'static str,
    #[serde(rename = "websiteUrl")]
    website_url: &'static str,
    authentication: Value,
    remotes: Vec<Value>,
}

fn server_card_payload() -> ServerCard {
    ServerCard {
        schema: "https://static.modelcontextprotocol.io/schemas/v1/server-card.schema.json",
        name: SERVER_NAME,
        title: "Ambar Mesh: Live Global Upper-Air & Wind Verification",
        version: SERVER_VERSION,
        description: "Live global solar pico balloons, operational weather radiosondes, volunteer HF SDR listeners, 250 hPa ECMWF jet stream, and embedded SQLite ECMWF IFS vs. NOAA GFS wind forecast-error history (10 to 35 km). Read-only, keyless Streamable HTTP.",
        website_url: "https://ambarmesh.com/mcp/",
        authentication: json!({ "type": "none" }),
        remotes: vec![json!({
            "type": "streamable-http",
            "url": "https://ambarmesh.com/mcp"
        })],
    }
}

fn tool_definitions() -> Value {
    let ro = json!({
        "readOnlyHint": true,
        "destructiveHint": false,
        "idempotentHint": true,
        "openWorldHint": false
    });
    json!([
        {
            "name": "get_observatory_status",
            "description": "Return live Ambar Mesh global upper-air observatory status: active solar pico balloon count, 24h radiosonde count, volunteer HF SDR listener count, global ECMWF IFS 0.25° vs. NOAA GFS wind vector MAE/RMSE scoreboard, 250 hPa peak jet speed, SQLite time-series archive totals, and data freshness.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "search_balloons",
            "description": "Search and filter active global solar pico balloons riding 10 to 15 km jet streams via WSPR and SondeHub Amateur. Calling with empty {} returns the top 10 highest-signal live flights.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Substring match on callsign, ID, hardware type, or comment (e.g. 'SP2ROC', 'U4B', 'Traquito')" },
                    "mission": { "type": "string", "enum": ["all", "circumnavigators", "model_divergence", "data_sparse"], "description": "Filter by active mission lens" },
                    "zone": { "type": "string", "description": "Substring match on planetary zone or corridor (e.g. 'India', 'Pacific', 'Europe', 'Atlantic')" },
                    "min_alt_m": { "type": "number", "description": "Minimum cruise altitude in meters (e.g. 11000)" },
                    "min_err_kt": { "type": "number", "description": "Minimum ECMWF 2D vector wind forecast error in knots (e.g. 15)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Maximum flights to return (default 10, max 50)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_balloon_detail",
            "description": "Return detailed live telemetry, barometric pressure (hPa), observed wind drift vs. ECMWF IFS and NOAA GFS vectors, active HF receivers, 48-hour RK2 forward trajectory summary, and recent archived SQLite observations for a specific solar pico balloon callsign or ID.",
            "inputSchema": {
                "type": "object",
                "required": ["callsign"],
                "properties": {
                    "callsign": { "type": "string", "description": "Balloon callsign or craft ID (e.g. 'SP2ROC-41', 'K9YO-15')" },
                    "history_limit": { "type": "integer", "minimum": 1, "maximum": 100, "description": "Number of recent archived observations from SQLite (default 20, max 100)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "search_radiosondes",
            "description": "Search active 24-hour operational weather radiosondes (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang) climbing from the surface to 35 km. Calling with empty {} returns the top 10 highest-altitude active soundings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Substring match on serial, sonde type, manufacturer, or uploader" },
                    "zone": { "type": "string", "description": "Substring match on planetary zone (e.g. 'South Asia', 'Europe', 'North America')" },
                    "manufacturer": { "type": "string", "description": "Filter by manufacturer (e.g. 'Vaisala', 'Meteomodem', 'iMet')" },
                    "phase": { "type": "string", "enum": ["ascending", "descending", "burst", "floating"], "description": "Flight phase filter" },
                    "min_alt_m": { "type": "number", "description": "Minimum reported altitude in meters" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Maximum soundings to return (default 10, max 50)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_wind_verification_history",
            "description": "Query Ambar's embedded SQLite WAL verification archive for hourly ECMWF IFS 0.25° vs. NOAA GFS upper-air wind error curves (MAE, bias, high-error share) and 7-day regional corridor error rankings.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hours": { "type": "integer", "minimum": 1, "maximum": 168, "description": "Number of recent hourly bins to return (default 48, max 168)" },
                    "zone": { "type": "string", "description": "Optional substring filter on 7-day regional corridor leaderboard" },
                    "sparse_only": { "type": "boolean", "description": "If true, return only data-sparse remote corridors" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_hf_listeners",
            "description": "Query the global volunteer wideband HF SDR listening mesh (Web-888, KiwiSDR, wsprdaemon) decoding stratospheric WSPR transmissions up to 19,000+ km away. Calling with empty {} returns the top 10 longest-range listeners.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Substring match on receiver callsign, Maidenhead locator, or software" },
                    "zone": { "type": "string", "description": "Substring match on geographic zone" },
                    "band": { "type": "string", "enum": ["40m", "30m", "20m", "17m", "15m", "10m"], "description": "Filter by active amateur HF band" },
                    "min_dist_km": { "type": "number", "description": "Minimum maximum-decoded skywave distance in km" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Maximum stations to return (default 10, max 50)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_jet_stream_point",
            "description": "Bilinearly interpolate the live global 250 hPa (~10.4 km) ECMWF IFS jet-stream wind vector (u/v m/s, speed in knots and km/h, meteorological wind-from bearing and flow-to bearing) at any latitude and longitude on Earth.",
            "inputSchema": {
                "type": "object",
                "required": ["lat", "lon"],
                "properties": {
                    "lat": { "type": "number", "minimum": -90.0, "maximum": 90.0, "description": "Latitude in decimal degrees (-90 to 90)" },
                    "lon": { "type": "number", "minimum": -180.0, "maximum": 180.0, "description": "Longitude in decimal degrees (-180 to 180)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        }
    ])
}

fn band_to_mhz(band: &str) -> Option<i64> {
    match band {
        "40m" => Some(7),
        "30m" => Some(10),
        "20m" => Some(14),
        "17m" => Some(18),
        "15m" => Some(21),
        "10m" => Some(28),
        _ => None,
    }
}

fn mhz_to_band_label(mhz: i64) -> String {
    match mhz {
        7 => "40m".into(),
        10 => "30m".into(),
        14 => "20m".into(),
        18 => "17m".into(),
        21 => "15m".into(),
        28 => "10m".into(),
        other => format!("{other}MHz"),
    }
}

fn prompt_definitions() -> Value {
    json!([
        {
            "name": "welcome_briefing",
            "title": "Welcome to Ambar Mesh — Live Sky Briefing",
            "description": "Start here: get a concise live briefing of Earth's 10–35 km sky (active solar pico balloons, weather radiosondes, HF SDR listeners, ECMWF vs. GFS error) plus 5 suggested starter questions.",
            "arguments": []
        },
        {
            "name": "wind_forecast_audit",
            "title": "Audit Upper-Air Wind Forecast Errors",
            "description": "Find where live stratospheric solar balloons are diverging most sharply from ECMWF IFS and NOAA GFS wind forecasts right now.",
            "arguments": [
                {
                    "name": "min_err_kt",
                    "description": "Minimum 2D vector forecast error in knots (default: 15)",
                    "required": false
                }
            ]
        },
        {
            "name": "track_solar_floats",
            "title": "Track Active Solar Pico Balloons",
            "description": "Explore battery-free sub-20 g solar pico balloons currently riding planetary jet streams between 10 and 15 km.",
            "arguments": [
                {
                    "name": "zone",
                    "description": "Optional region or ocean corridor (e.g. 'India', 'Pacific', 'Europe', 'Atlantic')",
                    "required": false
                }
            ]
        },
        {
            "name": "jet_stream_check",
            "title": "Check Live 250 hPa Jet Stream",
            "description": "Interpolate live 250 hPa (~10.4 km) ECMWF IFS jet-stream wind speed and direction over any city or coordinate.",
            "arguments": [
                {
                    "name": "location",
                    "description": "City, region, or lat/lon (e.g. 'New Delhi', 'Tokyo', 'London')",
                    "required": true
                }
            ]
        },
        {
            "name": "remote_corridor_blindspots",
            "title": "Compare 7-Day Remote Corridor Errors",
            "description": "Inspect Ambar's embedded SQLite verification archive to compare 7-day ECMWF IFS vs. NOAA GFS wind errors across data-sparse oceans and tropical corridors.",
            "arguments": []
        }
    ])
}

fn render_prompt(name: &str, args: &Value) -> Result<Value, (i32, String)> {
    let get_arg = |k: &str| -> Option<String> {
        args.get(k)
            .and_then(|v| v.as_str())
            .map(|s| s.trim().to_string())
            .filter(|s| !s.is_empty())
    };
    match name {
        "welcome_briefing" => Ok(json!({
            "description": "Live Ambar Mesh onboarding briefing and 5 starter questions",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Welcome me to Ambar Mesh! Call get_observatory_status({}) to summarize what is flying 10 to 35 km above Earth right now (active solar pico balloons, 24h weather radiosondes, volunteer HF SDR listeners, live ECMWF IFS vs. NOAA GFS wind MAE, peak 250 hPa jet speed, and total archived SQLite observations). Then offer 5 crisp, clickable follow-up questions I can ask next: (1) high-divergence wind forecast errors, (2) longest-endurance solar pico balloons, (3) 250 hPa jet stream over my city, (4) 7-day forecast errors across remote corridors, and (5) longest-range 20m HF SDR listeners."
                }
            }]
        })),
        "wind_forecast_audit" => {
            let threshold = get_arg("min_err_kt").unwrap_or_else(|| "15".into());
            Ok(json!({
                "description": "Audit active upper-air forecast divergence",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("Call search_balloons with min_err_kt={threshold} and get_observatory_status to report where observed stratospheric winds are diverging most sharply from ECMWF IFS 0.25° and NOAA GFS right now. Include callsigns, altitudes (km / hPa), observed vs. model wind speeds, zones, and canonical ambarmesh.com links.")
                    }
                }]
            }))
        }
        "track_solar_floats" => {
            let zone_clause = get_arg("zone")
                .map(|z| format!(" filtered to zone '{z}'"))
                .unwrap_or_default();
            Ok(json!({
                "description": "Track active solar pico balloons",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("Call search_balloons{zone_clause} and inspect the top active solar pico balloon with get_balloon_detail. Summarize its hardware, cruise altitude/pressure, 24-hour distance, active HF listeners, and 48-hour RK2 forward trajectory endpoint.")
                    }
                }]
            }))
        }
        "jet_stream_check" => {
            let loc = get_arg("location").unwrap_or_else(|| "New Delhi (28.61, 77.21)".into());
            Ok(json!({
                "description": "Interpolate live 250 hPa jet stream over a location",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("Determine the latitude and longitude for {loc}, call get_jet_stream_point(lat, lon), and report the live 250 hPa (~10.4 km) ECMWF IFS jet-stream wind speed (knots and km/h), meteorological wind-from direction, flow-to bearing, and how it compares to today's global jet peak.")
                    }
                }]
            }))
        }
        "remote_corridor_blindspots" => Ok(json!({
            "description": "7-day ECMWF vs. GFS verification across remote corridors",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Call get_wind_verification_history with hours=72 and sparse_only=true. Summarize which data-sparse remote corridors show the highest 7-day ECMWF IFS and NOAA GFS upper-air wind errors, how many verified observations back each corridor, and highlight notable trends."
                }
            }]
        })),
        _ => Err((-32602, format!("Unknown prompt '{name}'"))),
    }
}

fn validate_allowed_keys(args: &Map<String, Value>, allowed: &[&str]) -> Result<(), String> {
    let set: HashSet<&str> = allowed.iter().copied().collect();
    for k in args.keys() {
        if !set.contains(k.as_str()) {
            return Err(format!(
                "Unknown argument '{k}'. Allowed: {}",
                allowed.join(", ")
            ));
        }
    }
    Ok(())
}

fn opt_str<'a>(args: &'a Map<String, Value>, key: &str) -> Result<Option<&'a str>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(s)) => {
            let t = s.trim();
            Ok(if t.is_empty() { None } else { Some(t) })
        }
        Some(_) => Err(format!("Argument '{key}' must be a string")),
    }
}

fn opt_f64(args: &Map<String, Value>, key: &str) -> Result<Option<f64>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v
            .as_f64()
            .filter(|x| x.is_finite())
            .map(Some)
            .ok_or_else(|| format!("Argument '{key}' must be a finite number")),
    }
}

fn opt_usize(
    args: &Map<String, Value>,
    key: &str,
    default: usize,
    min: usize,
    max: usize,
) -> Result<usize, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(default),
        Some(v) => {
            let n = v.as_u64().ok_or_else(|| {
                format!("Argument '{key}' must be an integer between {min} and {max}")
            })? as usize;
            if n < min || n > max {
                return Err(format!("Argument '{key}' must be between {min} and {max}"));
            }
            Ok(n)
        }
    }
}

fn opt_bool(args: &Map<String, Value>, key: &str) -> Result<bool, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(false),
        Some(Value::Bool(b)) => Ok(*b),
        Some(_) => Err(format!("Argument '{key}' must be a boolean")),
    }
}

fn balloon_err_kt(b: &Value) -> Option<f64> {
    b.get("models")
        .and_then(|m| m.get("ecmwf"))
        .and_then(|e| e.get("err_kt"))
        .and_then(|v| v.as_f64())
}

fn balloon_summary(b: &Value) -> Value {
    let callsign = b.get("callsign").and_then(|v| v.as_str()).unwrap_or("");
    json!({
        "id": b.get("id"),
        "callsign": callsign,
        "source": b.get("source"),
        "alt_source": b.get("alt_source"),
        "hardware_type": b.get("hardware_type"),
        "lat": b.get("lat"),
        "lon": b.get("lon"),
        "locator": b.get("locator"),
        "alt_m": b.get("alt_m"),
        "pressure_hpa": b.get("pressure_hpa"),
        "obs_kt": b.get("obs_kt"),
        "obs_deg": b.get("obs_deg"),
        "ecmwf": b.pointer("/models/ecmwf"),
        "gfs": b.pointer("/models/gfs"),
        "dist_24h_km": b.get("dist_24h_km"),
        "rx_count": b.get("rx_count"),
        "max_rx_km": b.get("max_rx_km"),
        "zone": b.get("zone"),
        "sparse_corridor": b.get("sparse_corridor"),
        "missions": b.get("missions"),
        "last_seen_iso": b.get("last_seen_iso"),
        "age_min": b.get("age_min"),
        "url": format!("{CANONICAL_BASE}/#sky"),
    })
}

fn sonde_summary(s: &Value) -> Value {
    json!({
        "id": s.get("id"),
        "serial": s.get("serial"),
        "manufacturer": s.get("manufacturer"),
        "sonde_type": s.get("sonde_type"),
        "phase": s.get("phase"),
        "lat": s.get("lat"),
        "lon": s.get("lon"),
        "alt_m": s.get("alt_m"),
        "max_alt_m": s.get("max_alt_m"),
        "vel_v_ms": s.get("vel_v_ms"),
        "temp_c": s.get("temp_c"),
        "humidity_pct": s.get("humidity_pct"),
        "pressure_hpa": s.get("pressure_hpa"),
        "obs_kt": s.get("obs_kt"),
        "obs_deg": s.get("obs_deg"),
        "ecmwf": s.pointer("/models/ecmwf"),
        "gfs": s.pointer("/models/gfs"),
        "frequency_mhz": s.get("frequency_mhz"),
        "uploader": s.get("uploader"),
        "zone": s.get("zone"),
        "sparse_corridor": s.get("sparse_corridor"),
        "datetime": s.get("datetime"),
        "age_min": s.get("age_min"),
        "url": format!("{CANONICAL_BASE}/#atmosphere"),
    })
}

fn query_sqlite_history(
    archive_dir: &Path,
    craft_id_or_callsign: &str,
    limit: usize,
) -> Vec<Value> {
    let db_path = archive_dir.join("ambar_ts.sqlite3");
    let Ok(conn) = Connection::open_with_flags(&db_path, OpenFlags::SQLITE_OPEN_READ_ONLY) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    let sql = "SELECT iso, lat, lon, alt_m, pressure_hpa, obs_kt, obs_deg, ecmwf_kt, err_ecmwf_kt, gfs_kt, err_gfs_kt, alt_source, zone \
               FROM obs_verified WHERE LOWER(craft_id) = LOWER(?1) OR LOWER(callsign) = LOWER(?1) \
               ORDER BY ts DESC LIMIT ?2";
    if let Ok(mut stmt) = conn.prepare(sql) {
        if let Ok(rows) =
            stmt.query_map(rusqlite::params![craft_id_or_callsign, limit as i64], |r| {
                Ok(json!({
                    "iso": r.get::<_, String>(0)?,
                    "lat": r.get::<_, f64>(1)?,
                    "lon": r.get::<_, f64>(2)?,
                    "alt_m": r.get::<_, f64>(3)?,
                    "pressure_hpa": r.get::<_, f64>(4)?,
                    "obs_kt": r.get::<_, Option<f64>>(5)?,
                    "obs_deg": r.get::<_, Option<f64>>(6)?,
                    "ecmwf_kt": r.get::<_, Option<f64>>(7)?,
                    "err_ecmwf_kt": r.get::<_, Option<f64>>(8)?,
                    "gfs_kt": r.get::<_, Option<f64>>(9)?,
                    "err_gfs_kt": r.get::<_, Option<f64>>(10)?,
                    "alt_source": r.get::<_, String>(11)?,
                    "zone": r.get::<_, String>(12)?,
                }))
            })
        {
            for row in rows.flatten() {
                out.push(row);
            }
        }
    }
    out
}

fn interpolate_jet_250(jet: &Value, lat: f64, lon: f64) -> Result<Value, String> {
    let lat0 = jet
        .get("lat0")
        .and_then(|v| v.as_f64())
        .ok_or("Jet grid unavailable")?;
    let lon0 = jet
        .get("lon0")
        .and_then(|v| v.as_f64())
        .ok_or("Jet grid unavailable")?;
    let dlat = jet
        .get("dlat")
        .and_then(|v| v.as_f64())
        .ok_or("Jet grid unavailable")?;
    let dlon = jet
        .get("dlon")
        .and_then(|v| v.as_f64())
        .ok_or("Jet grid unavailable")?;
    let ny = jet
        .get("ny")
        .and_then(|v| v.as_u64())
        .ok_or("Jet grid unavailable")? as usize;
    let nx = jet
        .get("nx")
        .and_then(|v| v.as_u64())
        .ok_or("Jet grid unavailable")? as usize;
    let u_arr = jet
        .get("u")
        .and_then(|v| v.as_array())
        .ok_or("Jet grid u missing")?;
    let v_arr = jet
        .get("v")
        .and_then(|v| v.as_array())
        .ok_or("Jet grid v missing")?;
    if ny < 2 || nx < 2 || u_arr.len() < ny * nx || v_arr.len() < ny * nx {
        return Err("Jet grid malformed".into());
    }

    let fy = ((lat - lat0) / dlat).clamp(0.0, (ny - 1) as f64);
    let y0 = (fy.floor() as usize).min(ny - 2);
    let wy = fy - y0 as f64;

    let mut fx = (lon - lon0) / dlon;
    let span = nx as f64;
    fx = ((fx % span) + span) % span;
    let x0 = (fx.floor() as usize) % nx;
    let x1 = (x0 + 1) % nx;
    let wx = fx - fx.floor();

    let at = |arr: &[Value], r: usize, c: usize| -> f64 {
        arr.get(r * nx + c).and_then(|v| v.as_f64()).unwrap_or(0.0)
    };
    let bilerp = |arr: &[Value]| -> f64 {
        let v00 = at(arr, y0, x0);
        let v10 = at(arr, y0, x1);
        let v01 = at(arr, y0 + 1, x0);
        let v11 = at(arr, y0 + 1, x1);
        (1.0 - wy) * ((1.0 - wx) * v00 + wx * v10) + wy * ((1.0 - wx) * v01 + wx * v11)
    };

    let u_ms = bilerp(u_arr);
    let v_ms = bilerp(v_arr);
    let spd_ms = u_ms.hypot(v_ms);
    let spd_kt = spd_ms * 1.94384449;
    let spd_kmh = spd_ms * 3.6;
    let to_deg = (u_ms.atan2(v_ms).to_degrees() + 360.0) % 360.0;
    let from_deg = (to_deg + 180.0) % 360.0;

    Ok(json!({
        "lat": (lat * 1000.0).round() / 1000.0,
        "lon": (lon * 1000.0).round() / 1000.0,
        "level_hpa": jet.get("level_hpa").and_then(|v| v.as_i64()).unwrap_or(250),
        "approx_altitude_km": 10.4,
        "model": jet.get("model"),
        "valid_utc": jet.get("valid_utc"),
        "u_ms": (u_ms * 100.0).round() / 100.0,
        "v_ms": (v_ms * 100.0).round() / 100.0,
        "speed_ms": (spd_ms * 100.0).round() / 100.0,
        "speed_kt": (spd_kt * 10.0).round() / 10.0,
        "speed_kmh": (spd_kmh * 10.0).round() / 10.0,
        "wind_from_deg": (from_deg * 10.0).round() / 10.0,
        "wind_to_deg": (to_deg * 10.0).round() / 10.0,
        "global_peak_kt": jet.get("speed_kt_max"),
        "source_url": format!("{CANONICAL_BASE}/data/jet_250.json"),
    }))
}

fn call_tool(state: &AppState, name: &str, args_val: &Value) -> Result<Value, (i32, String)> {
    let args = match args_val {
        Value::Null => Map::new(),
        Value::Object(m) => m.clone(),
        _ => return Err((-32602, "Tool arguments must be a JSON object".into())),
    };
    let snap = state.snapshot();

    match name {
        "get_observatory_status" => {
            validate_allowed_keys(&args, &[]).map_err(|e| (-32602, e))?;
            let gen = snap.status.get("generated_utc").and_then(|v| v.as_str());
            let age_min = gen
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| ((Utc::now().timestamp() - dt.timestamp()).max(0) as f64) / 60.0)
                .map(|m| (m * 10.0).round() / 10.0);
            Ok(json!({
                "observatory": "Ambar Mesh",
                "generated_utc": gen,
                "data_age_min": age_min,
                "fleet_stats": snap.fleet.get("stats"),
                "scoreboard": snap.status.get("scoreboard"),
                "jet_250_peak_kt": snap.jet_250.get("speed_kt_max"),
                "jet_250_valid_utc": snap.jet_250.get("valid_utc"),
                "archive": snap.status.get("archive"),
                "ingest_ms": snap.status.get("ingest_ms"),
                "warnings": snap.status.get("warnings"),
                "citation_url": format!("{CANONICAL_BASE}/"),
                "methodology_note": "Headline wind-error metrics strictly filter to verified telemetry floats and 8.0–15.5 km radiosondes (alt_source IN ('telemetry','sonde_wind')); coarse 4-character WSPR tracks are excluded."
            }))
        }

        "search_balloons" => {
            validate_allowed_keys(
                &args,
                &[
                    "query",
                    "mission",
                    "zone",
                    "min_alt_m",
                    "min_err_kt",
                    "limit",
                ],
            )
            .map_err(|e| (-32602, e))?;
            let query = opt_str(&args, "query")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let mission = opt_str(&args, "mission").map_err(|e| (-32602, e))?;
            if let Some(m) = mission {
                if !matches!(
                    m,
                    "all" | "circumnavigators" | "model_divergence" | "data_sparse"
                ) {
                    return Err((-32602, format!("Invalid mission '{m}'")));
                }
            }
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let min_alt = opt_f64(&args, "min_alt_m").map_err(|e| (-32602, e))?;
            let min_err = opt_f64(&args, "min_err_kt").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 50).map_err(|e| (-32602, e))?;

            let arr = snap
                .fleet
                .get("balloons")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut matched: Vec<&Value> = arr
                .iter()
                .filter(|b| {
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {} {}",
                            b.get("callsign").and_then(|v| v.as_str()).unwrap_or(""),
                            b.get("id").and_then(|v| v.as_str()).unwrap_or(""),
                            b.get("hardware_type")
                                .and_then(|v| v.as_str())
                                .unwrap_or(""),
                            b.get("comment").and_then(|v| v.as_str()).unwrap_or(""),
                            b.get("locator").and_then(|v| v.as_str()).unwrap_or("")
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(m) = mission {
                        if m != "all" {
                            let has_m = b
                                .get("missions")
                                .and_then(|v| v.as_array())
                                .map(|ms| ms.iter().any(|x| x.as_str() == Some(m)))
                                .unwrap_or(false);
                            if !has_m {
                                return false;
                            }
                        }
                    }
                    if let Some(ref z) = zone {
                        let bz = b
                            .get("zone")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase();
                        if !bz.contains(z) {
                            return false;
                        }
                    }
                    if let Some(ma) = min_alt {
                        if b.get("alt_m").and_then(|v| v.as_f64()).unwrap_or(0.0) < ma {
                            return false;
                        }
                    }
                    if let Some(me) = min_err {
                        if balloon_err_kt(b).unwrap_or(-1.0) < me {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            // Rank highest-signal verified floats first (verified telemetry -> higher error / distance)
            matched.sort_by(|a, b| {
                let va = a.get("alt_source").and_then(|v| v.as_str()) == Some("telemetry");
                let vb = b.get("alt_source").and_then(|v| v.as_str()) == Some("telemetry");
                vb.cmp(&va)
                    .then_with(|| {
                        balloon_err_kt(b)
                            .unwrap_or(0.0)
                            .partial_cmp(&balloon_err_kt(a).unwrap_or(0.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| {
                        b.get("dist_24h_km")
                            .and_then(|v| v.as_f64())
                            .unwrap_or(0.0)
                            .partial_cmp(
                                &a.get("dist_24h_km").and_then(|v| v.as_f64()).unwrap_or(0.0),
                            )
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
            });

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched
                .into_iter()
                .take(limit)
                .map(balloon_summary)
                .collect();
            Ok(json!({
                "generated_utc": snap.fleet.get("generated_utc"),
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "balloons": items,
                "citation_url": format!("{CANONICAL_BASE}/#sky"),
            }))
        }

        "get_balloon_detail" => {
            validate_allowed_keys(&args, &["callsign", "history_limit"])
                .map_err(|e| (-32602, e))?;
            let cs = opt_str(&args, "callsign")
                .map_err(|e| (-32602, e))?
                .ok_or((-32602, "Missing required argument 'callsign'".into()))?;
            let history_limit =
                opt_usize(&args, "history_limit", 20, 1, 100).map_err(|e| (-32602, e))?;

            let arr = snap
                .fleet
                .get("balloons")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let needle = cs.to_lowercase();
            let found = arr
                .iter()
                .find(|b| {
                    b.get("callsign")
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_lowercase() == needle)
                        .unwrap_or(false)
                        || b.get("id")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_lowercase() == needle)
                            .unwrap_or(false)
                })
                .or_else(|| {
                    arr.iter().find(|b| {
                        b.get("callsign")
                            .and_then(|v| v.as_str())
                            .map(|s| s.to_lowercase().contains(&needle))
                            .unwrap_or(false)
                    })
                });

            let history = query_sqlite_history(&state.archive_dir, cs, history_limit);

            if let Some(b) = found {
                let track = b
                    .get("track_file")
                    .and_then(|v| v.as_str())
                    .and_then(|rel| fs::read_to_string(state.data_dir.join(rel)).ok())
                    .and_then(|s| serde_json::from_str::<Value>(&s).ok());
                let advect_end = track
                    .as_ref()
                    .and_then(|t| t.get("advect_48h"))
                    .and_then(|v| v.as_array())
                    .and_then(|pts| pts.last().cloned());
                let rx_links = track
                    .as_ref()
                    .and_then(|t| t.get("rx_links"))
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().take(12).cloned().collect::<Vec<_>>());
                let craft_id = b.get("id").and_then(|v| v.as_str()).unwrap_or(cs);
                let hist = if history.is_empty() {
                    query_sqlite_history(&state.archive_dir, craft_id, history_limit)
                } else {
                    history
                };
                Ok(json!({
                    "found_live": true,
                    "generated_utc": snap.fleet.get("generated_utc"),
                    "balloon": balloon_summary(b),
                    "temp_c": b.get("temp_c"),
                    "batt_v": b.get("batt_v"),
                    "comment": b.get("comment"),
                    "uploaders": b.get("uploaders"),
                    "advect_48h_endpoint": advect_end,
                    "top_rx_links": rx_links,
                    "sqlite_history_count": hist.len(),
                    "sqlite_history": hist,
                    "caveat": "Solar pico tracker temperatures reflect unshielded solar-heated PCB temperature rather than aspirated ambient air.",
                    "citation_url": format!("{CANONICAL_BASE}/#sky"),
                }))
            } else if !history.is_empty() {
                Ok(json!({
                    "found_live": false,
                    "found_in_archive": true,
                    "callsign_query": cs,
                    "sqlite_history_count": history.len(),
                    "sqlite_history": history,
                    "citation_url": format!("{CANONICAL_BASE}/#atmosphere"),
                }))
            } else {
                Ok(json!({
                    "found_live": false,
                    "found_in_archive": false,
                    "callsign_query": cs,
                    "message": "No active or archived pico balloon matched that callsign. Try search_balloons({}) to list currently active flights.",
                    "citation_url": format!("{CANONICAL_BASE}/#sky"),
                }))
            }
        }

        "search_radiosondes" => {
            validate_allowed_keys(
                &args,
                &[
                    "query",
                    "zone",
                    "manufacturer",
                    "phase",
                    "min_alt_m",
                    "limit",
                ],
            )
            .map_err(|e| (-32602, e))?;
            let query = opt_str(&args, "query")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let mfr = opt_str(&args, "manufacturer")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let phase = opt_str(&args, "phase").map_err(|e| (-32602, e))?;
            if let Some(ph) = phase {
                if !matches!(ph, "ascending" | "descending" | "burst" | "floating") {
                    return Err((-32602, format!("Invalid phase '{ph}'")));
                }
            }
            let min_alt = opt_f64(&args, "min_alt_m").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 50).map_err(|e| (-32602, e))?;

            let arr = snap
                .fleet
                .get("sondes")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let mut matched: Vec<&Value> = arr
                .iter()
                .filter(|s| {
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {} {}",
                            s.get("serial").and_then(|v| v.as_str()).unwrap_or(""),
                            s.get("sonde_type").and_then(|v| v.as_str()).unwrap_or(""),
                            s.get("manufacturer").and_then(|v| v.as_str()).unwrap_or(""),
                            s.get("uploader").and_then(|v| v.as_str()).unwrap_or(""),
                            s.get("zone").and_then(|v| v.as_str()).unwrap_or("")
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(ref z) = zone {
                        if !s
                            .get("zone")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(z)
                        {
                            return false;
                        }
                    }
                    if let Some(ref mf) = mfr {
                        if !s
                            .get("manufacturer")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(mf)
                        {
                            return false;
                        }
                    }
                    if let Some(ph) = phase {
                        if s.get("phase").and_then(|v| v.as_str()).unwrap_or("") != ph {
                            return false;
                        }
                    }
                    if let Some(ma) = min_alt {
                        if s.get("alt_m").and_then(|v| v.as_f64()).unwrap_or(0.0) < ma {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            matched.sort_by(|a, b| {
                b.get("max_alt_m")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
                    .partial_cmp(&a.get("max_alt_m").and_then(|v| v.as_f64()).unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched.into_iter().take(limit).map(sonde_summary).collect();
            Ok(json!({
                "generated_utc": snap.fleet.get("generated_utc"),
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "sondes": items,
                "caveat": "SondeHub reflects open volunteer SDR reception rather than every private WMO GTS sounding.",
                "citation_url": format!("{CANONICAL_BASE}/#atmosphere"),
            }))
        }

        "get_wind_verification_history" => {
            validate_allowed_keys(&args, &["hours", "zone", "sparse_only"])
                .map_err(|e| (-32602, e))?;
            let hours = opt_usize(&args, "hours", 48, 1, 168).map_err(|e| (-32602, e))?;
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let sparse_only = opt_bool(&args, "sparse_only").map_err(|e| (-32602, e))?;

            let hourly_all = snap
                .timeseries
                .get("hourly_7d")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let skip = hourly_all.len().saturating_sub(hours);
            let hourly: Vec<Value> = hourly_all.into_iter().skip(skip).collect();

            let cor_all = snap
                .timeseries
                .get("corridors_7d")
                .and_then(|v| v.as_array())
                .cloned()
                .unwrap_or_default();
            let corridors: Vec<Value> = cor_all
                .into_iter()
                .filter(|c| {
                    if sparse_only && !c.get("sparse").and_then(|v| v.as_bool()).unwrap_or(false) {
                        return false;
                    }
                    if let Some(ref z) = zone {
                        let cz = c
                            .get("zone")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase();
                        if !cz.contains(z) {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            Ok(json!({
                "generated_utc": snap.timeseries.get("generated_utc"),
                "archive": snap.timeseries.get("archive"),
                "hourly_returned": hourly.len(),
                "hourly_series": hourly,
                "corridors_7d": corridors,
                "citation_url": format!("{CANONICAL_BASE}/#atmosphere"),
                "data_url": format!("{CANONICAL_BASE}/data/timeseries.json"),
            }))
        }

        "get_hf_listeners" => {
            validate_allowed_keys(&args, &["query", "zone", "band", "min_dist_km", "limit"])
                .map_err(|e| (-32602, e))?;
            let query = opt_str(&args, "query")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let band = opt_str(&args, "band").map_err(|e| (-32602, e))?;
            if let Some(bd) = band {
                if !matches!(bd, "40m" | "30m" | "20m" | "17m" | "15m" | "10m") {
                    return Err((-32602, format!("Invalid HF band '{bd}'")));
                }
            }
            let min_dist = opt_f64(&args, "min_dist_km").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 50).map_err(|e| (-32602, e))?;

            let arr = snap.rx_stations.as_array().cloned().unwrap_or_default();
            let mut matched: Vec<&Value> = arr
                .iter()
                .filter(|r| {
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {}",
                            r.get("callsign").and_then(|v| v.as_str()).unwrap_or(""),
                            r.get("loc").and_then(|v| v.as_str()).unwrap_or(""),
                            r.get("receiver_sw").and_then(|v| v.as_str()).unwrap_or(""),
                            r.get("zone").and_then(|v| v.as_str()).unwrap_or("")
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(ref z) = zone {
                        if !r
                            .get("zone")
                            .and_then(|v| v.as_str())
                            .unwrap_or("")
                            .to_lowercase()
                            .contains(z)
                        {
                            return false;
                        }
                    }
                    if let Some(bd) = band {
                        let target_mhz = band_to_mhz(bd);
                        let has_band = r
                            .get("bands")
                            .and_then(|v| v.as_array())
                            .map(|bs| {
                                bs.iter().any(|x| {
                                    x.as_str() == Some(bd)
                                        || (target_mhz.is_some() && x.as_i64() == target_mhz)
                                })
                            })
                            .unwrap_or(false);
                        if !has_band {
                            return false;
                        }
                    }
                    if let Some(md) = min_dist {
                        if r.get("max_dist_km").and_then(|v| v.as_f64()).unwrap_or(0.0) < md {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            matched.sort_by(|a, b| {
                b.get("max_dist_km")
                    .and_then(|v| v.as_f64())
                    .unwrap_or(0.0)
                    .partial_cmp(&a.get("max_dist_km").and_then(|v| v.as_f64()).unwrap_or(0.0))
                    .unwrap_or(std::cmp::Ordering::Equal)
            });

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched
                .into_iter()
                .take(limit)
                .map(|r| {
                    let mut obj = r.clone();
                    if let Some(map) = obj.as_object_mut() {
                        if let Some(bs) = map.get("bands").and_then(|v| v.as_array()) {
                            let labels: Vec<Value> = bs
                                .iter()
                                .filter_map(|x| {
                                    x.as_str()
                                        .map(|s| Value::String(s.to_string()))
                                        .or_else(|| {
                                            x.as_i64().map(|m| Value::String(mhz_to_band_label(m)))
                                        })
                                })
                                .collect();
                            map.insert("bands_labels".into(), Value::Array(labels));
                        }
                    }
                    obj
                })
                .collect();
            Ok(json!({
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "listeners": items,
                "citation_url": format!("{CANONICAL_BASE}/#sky"),
            }))
        }

        "get_jet_stream_point" => {
            validate_allowed_keys(&args, &["lat", "lon"]).map_err(|e| (-32602, e))?;
            let lat = opt_f64(&args, "lat")
                .map_err(|e| (-32602, e))?
                .ok_or((-32602, "Missing required argument 'lat'".into()))?;
            let lon = opt_f64(&args, "lon")
                .map_err(|e| (-32602, e))?
                .ok_or((-32602, "Missing required argument 'lon'".into()))?;
            if !(-90.0..=90.0).contains(&lat) || !(-180.0..=180.0).contains(&lon) {
                return Err((
                    -32602,
                    "lat must be in [-90, 90] and lon in [-180, 180]".into(),
                ));
            }
            interpolate_jet_250(&snap.jet_250, lat, lon).map_err(|e| (-32603, e))
        }

        _ => Err((-32601, format!("Unknown tool '{name}'"))),
    }
}

fn rpc_ok(id: Value, result: Value) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "result": result
        })),
    )
        .into_response()
}

fn rpc_err(id: Value, code: i32, message: String) -> Response {
    (
        StatusCode::OK,
        [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
        Json(json!({
            "jsonrpc": "2.0",
            "id": id,
            "error": { "code": code, "message": message }
        })),
    )
        .into_response()
}

async fn handle_mcp_post(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    body: String,
) -> Response {
    let t0 = Instant::now();
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");

    let req: RpcReq = match serde_json::from_str(&body) {
        Ok(r) => r,
        Err(e) => {
            state.log_call("parse_error", None, false, t0.elapsed().as_millis(), ua);
            return rpc_err(Value::Null, -32700, format!("Parse error: {e}"));
        }
    };
    let _ = &req.jsonrpc;

    // JSON-RPC notifications (no id) -> 202 Accepted
    if req.id.is_none() || req.method.starts_with("notifications/") {
        state.log_call(&req.method, None, true, t0.elapsed().as_millis(), ua);
        return StatusCode::ACCEPTED.into_response();
    }
    let id = req.id.unwrap_or(Value::Null);

    match req.method.as_str() {
        "initialize" => {
            let requested = req
                .params
                .get("protocolVersion")
                .and_then(|v| v.as_str())
                .unwrap_or(PROTOCOL_DEFAULT);
            let proto = match requested {
                "2025-06-18" | "2025-03-26" | "2024-11-05" => requested,
                _ => PROTOCOL_DEFAULT,
            };
            state.log_call("initialize", None, true, t0.elapsed().as_millis(), ua);
            rpc_ok(
                id,
                json!({
                    "protocolVersion": proto,
                    "capabilities": {
                        "tools": { "listChanged": false },
                        "prompts": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "title": "Ambar Mesh",
                        "version": SERVER_VERSION
                    },
                    "instructions": "Welcome to Ambar Mesh — a live global upper-air observatory (10 to 35 km) tracking solar pico balloons, operational weather radiosondes, volunteer HF SDR listeners, the 250 hPa ECMWF jet stream, and embedded SQLite ECMWF IFS vs. NOAA GFS wind verification history. ONBOARDING: When a user first connects, greets you, or asks what Ambar Mesh can do, call get_observatory_status({}) to share a brief live sky snapshot and offer 4–5 concrete starter questions they can ask next (e.g. high-divergence wind errors >15 kt, active solar pico balloons over a region, live 250 hPa jet stream over any city, 7-day remote corridor error rankings, or longest-range 20m HF listeners). Always cite generated_utc and ambarmesh.com URLs."
                }),
            )
        }
        "ping" => {
            state.log_call("ping", None, true, t0.elapsed().as_millis(), ua);
            rpc_ok(id, json!({}))
        }
        "tools/list" => {
            state.log_call("tools/list", None, true, t0.elapsed().as_millis(), ua);
            rpc_ok(id, json!({ "tools": tool_definitions() }))
        }
        "prompts/list" => {
            state.log_call("prompts/list", None, true, t0.elapsed().as_millis(), ua);
            rpc_ok(id, json!({ "prompts": prompt_definitions() }))
        }
        "prompts/get" => {
            let Some(name) = req.params.get("name").and_then(|v| v.as_str()) else {
                state.log_call("prompts/get", None, false, t0.elapsed().as_millis(), ua);
                return rpc_err(id, -32602, "Missing required params.name".into());
            };
            let args = req.params.get("arguments").unwrap_or(&Value::Null);
            match render_prompt(name, args) {
                Ok(payload) => {
                    state.log_call(
                        "prompts/get",
                        Some(name),
                        true,
                        t0.elapsed().as_millis(),
                        ua,
                    );
                    rpc_ok(id, payload)
                }
                Err((code, msg)) => {
                    state.log_call(
                        "prompts/get",
                        Some(name),
                        false,
                        t0.elapsed().as_millis(),
                        ua,
                    );
                    rpc_err(id, code, msg)
                }
            }
        }
        "tools/call" => {
            let Some(name) = req.params.get("name").and_then(|v| v.as_str()) else {
                state.log_call("tools/call", None, false, t0.elapsed().as_millis(), ua);
                return rpc_err(id, -32602, "Missing required params.name".into());
            };
            let args = req.params.get("arguments").unwrap_or(&Value::Null);
            match call_tool(&state, name, args) {
                Ok(payload) => {
                    state.log_call("tools/call", Some(name), true, t0.elapsed().as_millis(), ua);
                    let text = serde_json::to_string_pretty(&payload)
                        .unwrap_or_else(|_| payload.to_string());
                    rpc_ok(
                        id,
                        json!({
                            "content": [{ "type": "text", "text": text }],
                            "structuredContent": payload,
                            "isError": false
                        }),
                    )
                }
                Err((code, msg)) => {
                    state.log_call(
                        "tools/call",
                        Some(name),
                        false,
                        t0.elapsed().as_millis(),
                        ua,
                    );
                    rpc_err(id, code, msg)
                }
            }
        }
        other => {
            state.log_call(other, None, false, t0.elapsed().as_millis(), ua);
            rpc_err(id, -32601, format!("Method not found: {other}"))
        }
    }
}

async fn handle_mcp_get(headers: HeaderMap) -> Response {
    let accept = headers
        .get(header::ACCEPT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    if accept.contains("text/html") {
        return Redirect::temporary("/mcp/").into_response();
    }
    Json(json!({
        "name": SERVER_NAME,
        "version": SERVER_VERSION,
        "transport": "streamable-http",
        "endpoint": "https://ambarmesh.com/mcp",
        "server_card": "https://ambarmesh.com/mcp/server-card",
        "docs": "https://ambarmesh.com/mcp/",
        "message": "Send JSON-RPC 2.0 POST requests to /mcp"
    }))
    .into_response()
}

async fn handle_mcp_delete() -> StatusCode {
    StatusCode::NO_CONTENT
}

async fn handle_server_card() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "public, max-age=300")],
        Json(server_card_payload()),
    )
}

async fn handle_health(State(state): State<Arc<AppState>>) -> impl IntoResponse {
    let snap = state.snapshot();
    Json(json!({
        "status": "ok",
        "server": SERVER_NAME,
        "version": SERVER_VERSION,
        "generated_utc": snap.status.get("generated_utc"),
        "active_balloons": snap.fleet.pointer("/stats/active_balloons"),
        "global_sondes_24h": snap.fleet.pointer("/stats/global_sondes_24h"),
        "global_wspr_rx_24h": snap.fleet.pointer("/stats/global_wspr_rx_24h"),
        "archive_obs": snap.status.pointer("/archive/total_obs"),
    }))
}

fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers(Any);

    Router::new()
        .route(
            "/mcp",
            post(handle_mcp_post)
                .get(handle_mcp_get)
                .delete(handle_mcp_delete),
        )
        .route("/mcp/", post(handle_mcp_post).delete(handle_mcp_delete))
        .route("/mcp/server-card", get(handle_server_card))
        .route("/health", get(handle_health))
        .layer(cors)
        .with_state(state)
}

#[tokio::main]
async fn main() {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .init();

    let args = Args::parse();
    let state = Arc::new(AppState::new(
        args.data_dir,
        args.archive_dir,
        args.log_file,
    ));
    let app = build_router(state);

    let listener = tokio::net::TcpListener::bind(args.bind)
        .await
        .expect("Failed to bind ambar-mcp listener");
    info!(
        "ambar-mcp {} listening on http://{}",
        SERVER_VERSION, args.bind
    );
    if let Err(e) = axum::serve(listener, app).await {
        warn!("ambar-mcp exited: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[allow(clippy::field_reassign_with_default)]
    fn sample_state() -> AppState {
        let mut cache = SnapshotCache::default();
        cache.status_mtime = Some(SystemTime::now());
        cache.status = json!({
            "generated_utc": "2026-12-23T03:00:00Z",
            "ingest_ms": 7500,
            "scoreboard": { "samples": 40, "ecmwf_mae_kt": 11.2, "gfs_mae_kt": 12.1 },
            "archive": { "total_obs": 80000, "verified_err_obs": 46000 },
            "warnings": []
        });
        cache.fleet = json!({
            "generated_utc": "2026-12-23T03:00:00Z",
            "stats": { "active_balloons": 1, "global_sondes_24h": 1, "global_wspr_rx_24h": 1 },
            "balloons": [{
                "id": "wspr:SP2ROC-41",
                "callsign": "SP2ROC-41",
                "source": "sondehub",
                "alt_source": "telemetry",
                "hardware_type": "ZachTek",
                "locator": "ML88",
                "lat": 22.5,
                "lon": 78.2,
                "alt_m": 12400.0,
                "pressure_hpa": 182.0,
                "obs_kt": 64.0,
                "obs_deg": 270.0,
                "dist_24h_km": 1820.0,
                "rx_count": 32,
                "max_rx_km": 11400.0,
                "zone": "South Asia & India",
                "sparse_corridor": true,
                "missions": ["circumnavigators", "model_divergence", "data_sparse"],
                "models": { "ecmwf": { "err_kt": 18.4, "spd_kt": 50.0 }, "gfs": { "err_kt": 20.1, "spd_kt": 48.0 } },
                "last_seen_iso": "2026-12-23T02:55:00Z",
                "age_min": 5.0
            }],
            "sondes": [{
                "id": "sonde:V1234567",
                "serial": "V1234567",
                "manufacturer": "Vaisala",
                "sonde_type": "RS41-SG",
                "phase": "ascending",
                "lat": 28.6,
                "lon": 77.2,
                "alt_m": 24100.0,
                "max_alt_m": 24100.0,
                "zone": "South Asia & India",
                "sparse_corridor": true,
                "datetime": "2026-12-23T02:40:00Z",
                "age_min": 20.0
            }]
        });
        cache.rx_stations = json!([{
            "id": "rx:OE9GHV",
            "callsign": "OE9GHV",
            "loc": "JN47",
            "lat": 47.4,
            "lon": 9.7,
            "spots_24h": 4200,
            "max_dist_km": 18400.0,
            "bands": [14, 21, 28],
            "receiver_sw": "wsprdaemon",
            "zone": "Europe",
            "sparse_corridor": false
        }]);
        cache.jet_250 = json!({
            "valid_utc": "2026-12-23T03:00:00Z",
            "model": "ecmwf_ifs025",
            "level_hpa": 250,
            "lat0": -90.0,
            "lon0": -180.0,
            "dlat": 90.0,
            "dlon": 180.0,
            "ny": 3,
            "nx": 2,
            "speed_kt_max": 120.0,
            "u": [10.0, 10.0, 20.0, 20.0, 10.0, 10.0],
            "v": [0.0, 0.0, 0.0, 0.0, 0.0, 0.0]
        });
        cache.timeseries = json!({
            "generated_utc": "2026-12-23T03:00:00Z",
            "archive": { "total_obs": 80000 },
            "hourly_7d": [{ "iso": "2026-12-23T02:00:00Z", "n_obs": 150, "ecmwf_mae_kt": 11.2, "gfs_mae_kt": 12.1 }],
            "corridors_7d": [{ "zone": "South Asia & India", "sparse": true, "n_obs": 400, "ecmwf_mae_kt": 13.4 }]
        });
        AppState {
            data_dir: PathBuf::from("/nonexistent"),
            archive_dir: PathBuf::from("/nonexistent"),
            log_file: None,
            cache: RwLock::new(cache),
        }
    }

    #[test]
    fn all_tools_are_read_only_and_listed() {
        let tools = tool_definitions();
        let arr = tools.as_array().unwrap();
        assert_eq!(arr.len(), 7);
        for t in arr {
            assert_eq!(
                t.pointer("/annotations/readOnlyHint"),
                Some(&Value::Bool(true))
            );
            assert_eq!(
                t.pointer("/annotations/destructiveHint"),
                Some(&Value::Bool(false))
            );
        }
    }

    #[test]
    fn empty_search_defaults_and_rejects_unknown_args() {
        let st = sample_state();
        let res = call_tool(&st, "search_balloons", &json!({})).unwrap();
        assert_eq!(res["total_matches"], 1);
        assert_eq!(res["truncated"], false);

        let err = call_tool(&st, "search_balloons", &json!({"bogus": 1})).unwrap_err();
        assert_eq!(err.0, -32602);
    }

    #[test]
    fn jet_interpolation_computes_exact_westerly_wind() {
        let st = sample_state();
        let res = call_tool(
            &st,
            "get_jet_stream_point",
            &json!({"lat": 0.0, "lon": 0.0}),
        )
        .unwrap();
        assert_eq!(res["u_ms"], 20.0);
        assert_eq!(res["v_ms"], 0.0);
        assert_eq!(res["wind_from_deg"], 270.0);
        assert_eq!(res["wind_to_deg"], 90.0);
    }

    #[test]
    fn server_card_matches_mcp_schema() {
        let card = serde_json::to_value(server_card_payload()).unwrap();
        assert_eq!(card["name"], "com.ambarmesh/upper-air");
        assert_eq!(card["remotes"][0]["type"], "streamable-http");
        assert_eq!(card["remotes"][0]["url"], "https://ambarmesh.com/mcp");
    }

    #[test]
    fn hf_listeners_matches_band_label_against_mhz_integers() {
        let st = sample_state();
        let res = call_tool(&st, "get_hf_listeners", &json!({"band": "20m"})).unwrap();
        assert_eq!(res["total_matches"], 1);
        assert_eq!(
            res["listeners"][0]["bands_labels"],
            json!(["20m", "15m", "10m"])
        );
    }

    #[test]
    fn onboarding_prompts_are_listed_and_rendered() {
        let prompts = prompt_definitions();
        assert_eq!(prompts.as_array().unwrap().len(), 5);
        let welcome = render_prompt("welcome_briefing", &json!({})).unwrap();
        assert!(welcome["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("get_observatory_status"));
        let jet = render_prompt("jet_stream_check", &json!({"location": "Tokyo"})).unwrap();
        assert!(jet["messages"][0]["content"]["text"]
            .as_str()
            .unwrap()
            .contains("Tokyo"));
    }
}
