//! Ambar Mesh — Unified Client-Neutral MCP Server (JSON-RPC 2.0) + Versioned REST API (`/api/v1/*`)
//!
//! Strongly typed against `ambar-core::model` and `ambar-core::analysis` so schema mismatches
//! fail at compile time, and every AI assistant or developer gets identical data from one Rust core.

use ambar_core::analysis::{
    compute_vertical_column, is_india_storm_corridor, ModelDisagreementReport,
    ReceptionBlindspotReport, NOT_FOR_NAVIGATION_DISCLAIMER,
};
use ambar_core::geo::{haversine_km, planetary_zone, round1};
use ambar_core::model::{
    BalloonSummary, BalloonTrackFile, FleetSnapshot, JetGrid, RxStation, SondeSummary,
    StatusReport, TimeSeriesSnapshot,
};
use ambar_core::native_grib::{NativeJet250Grid, NativeStepGrid};
use axum::{
    extract::{Path as AxumPath, Query, State},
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
    collections::{HashMap, HashSet},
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
    about = "Ambar Mesh Streamable HTTP MCP + Versioned REST v1 OpenAPI server"
)]
struct Args {
    /// Listen address (e.g. 127.0.0.1:8964)
    #[arg(long, env = "AMBAR_MCP_BIND", default_value = "127.0.0.1:8964")]
    bind: SocketAddr,

    /// Directory containing atomic JSON snapshots & native GRIB2 binary slices
    #[arg(long, env = "AMBAR_DATA_DIR", default_value = "./web/data")]
    data_dir: PathBuf,

    /// Directory containing ambar_ts.sqlite3 archive
    #[arg(long, env = "AMBAR_ARCHIVE_DIR", default_value = "./archive")]
    archive_dir: PathBuf,

    /// Optional zero-PII structured MCP/API call log (JSONL; stores only tool, latency, status, UA)
    #[arg(long, env = "AMBAR_MCP_LOG")]
    log_file: Option<PathBuf>,
}

#[derive(Default)]
struct SnapshotCache {
    status_mtime: Option<SystemTime>,
    status: Option<StatusReport>,
    fleet: Option<FleetSnapshot>,
    rx_stations: Vec<RxStation>,
    jet_250_native: Option<NativeJet250Grid>,
    ecmwf_latest: Option<NativeStepGrid>,
    gfs_latest: Option<NativeStepGrid>,
    jet_250_visual: Option<JetGrid>,
    timeseries: Option<TimeSeriesSnapshot>,
    disagreement: Option<ModelDisagreementReport>,
    blindspots: Option<ReceptionBlindspotReport>,
}

struct AppState {
    data_dir: PathBuf,
    archive_dir: PathBuf,
    log_file: Option<PathBuf>,
    cache: RwLock<Arc<SnapshotCache>>,
}

impl AppState {
    fn new(data_dir: PathBuf, archive_dir: PathBuf, log_file: Option<PathBuf>) -> Self {
        let st = Self {
            data_dir,
            archive_dir,
            log_file,
            cache: RwLock::new(Arc::new(SnapshotCache::default())),
        };
        st.refresh_if_needed();
        st
    }

    fn refresh_if_needed(&self) {
        let status_path = self.data_dir.join("status.json");
        let Ok(mtime) = fs::metadata(&status_path).and_then(|m| m.modified()) else {
            return;
        };
        if let Ok(guard) = self.cache.read() {
            if guard.status_mtime == Some(mtime) {
                return;
            }
        }

        let read_str =
            |name: &str| -> Option<String> { fs::read_to_string(self.data_dir.join(name)).ok() };

        let status = read_str("status.json").and_then(|s| match serde_json::from_str(&s) {
            Ok(v) => Some(v),
            Err(e) => {
                warn!("status.json deserialize failed: {e}");
                None
            }
        });
        let fleet = read_str("fleet.json").and_then(|s| match serde_json::from_str(&s) {
            Ok(v) => Some(v),
            Err(e) => {
                warn!("fleet.json deserialize failed: {e}");
                None
            }
        });
        let rx_stations = read_str("rx_stations.json")
            .and_then(|s| serde_json::from_str::<Vec<RxStation>>(&s).ok())
            .unwrap_or_default();
        let jet_250_native = NativeJet250Grid::load(&self.data_dir.join("jet_250_native.bin")).ok();
        let ecmwf_latest =
            NativeStepGrid::load(&self.data_dir.join("ecmwf_latest_native.bin")).ok();
        let gfs_latest = NativeStepGrid::load(&self.data_dir.join("gfs_latest_native.bin")).ok();
        let jet_250_visual =
            read_str("jet_250.json").and_then(|s| serde_json::from_str::<JetGrid>(&s).ok());
        let timeseries = read_str("timeseries.json").and_then(|s| match serde_json::from_str(&s) {
            Ok(v) => Some(v),
            Err(e) => {
                warn!("timeseries.json deserialize failed: {e}");
                None
            }
        });
        let disagreement =
            read_str("disagreement.json").and_then(|s| serde_json::from_str(&s).ok());
        let blindspots = read_str("blindspots.json").and_then(|s| serde_json::from_str(&s).ok());

        let fresh = Arc::new(SnapshotCache {
            status_mtime: Some(mtime),
            status,
            fleet,
            rx_stations,
            jet_250_native,
            ecmwf_latest,
            gfs_latest,
            jet_250_visual,
            timeseries,
            disagreement,
            blindspots,
        });
        if let Ok(mut guard) = self.cache.write() {
            *guard = fresh;
        }
    }

    fn snapshot(&self) -> Arc<SnapshotCache> {
        self.refresh_if_needed();
        self.cache
            .read()
            .map(|g| Arc::clone(&g))
            .unwrap_or_else(|_| Arc::new(SnapshotCache::default()))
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
        description: "Live global solar pico balloons, operational weather radiosondes, volunteer HF SDR listeners, native 0.25° ECMWF IFS & NOAA GFS 300–100 hPa vertical profiles, shear/CAT indicators, global model disagreement tie-breakers, and India/global open reception blind spots (10 to 35 km). Read-only, keyless Streamable HTTP + OpenAPI 3.1 REST v1.",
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
            "description": "Return live Ambar Mesh global upper-air observatory status: recent/24h solar pico balloon counts, airborne vs finished radiosonde counts, volunteer HF SDR listener count, native 0.25° ECMWF IFS vs. NOAA GFS wind scoreboard (with sample/craft counts, 95% CI, outliers excluded, and Vaisala RS41 validation), 250 hPa peak jet speed, global model disagreement peak, archive span, and data freshness.",
            "inputSchema": {
                "type": "object",
                "properties": {},
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_sky_above",
            "description": "Answer 'What is above me right now?' for any coordinate on Earth: live native 0.25° 5-level (300–100 hPa / FL300–FL530) ECMWF IFS & NOAA GFS vertical wind/temperature/height profile, vertical wind shear & clear-air turbulence (CAT) proxy (NOT FOR NAVIGATION), nearest solar pico balloons, nearest airborne & 24h radiosondes, nearest HF SDR listeners, and open reception coverage diagnosis.",
            "inputSchema": {
                "type": "object",
                "required": ["lat", "lon"],
                "properties": {
                    "lat": { "type": "number", "minimum": -90.0, "maximum": 90.0, "description": "Latitude in decimal degrees (-90 to 90)" },
                    "lon": { "type": "number", "minimum": -180.0, "maximum": 180.0, "description": "Longitude in decimal degrees (-180 to 180)" },
                    "radius_km": { "type": "number", "minimum": 100.0, "maximum": 5000.0, "description": "Search radius in km for nearby balloons, sondes, and HF listeners (default 1500)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_model_disagreement",
            "description": "Return the global native 0.25° |ECMWF IFS - NOAA GFS| 250 hPa wind disagreement hotspots (>18 kt) AND live physical tie-breaker events where airborne solar pico balloons or Vaisala RS41 radiosondes settled an active ECMWF vs. GFS disagreement.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "zone": { "type": "string", "description": "Optional substring filter on region (e.g. 'India', 'Pacific', 'Atlantic', 'North America')" },
                    "min_diff_kt": { "type": "number", "description": "Minimum |ECMWF - GFS| vector disagreement in knots (e.g. 12)" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 30, "description": "Maximum hotspots and tie-breakers to return (default 10, max 30)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_reception_blindspots",
            "description": "Map where open volunteer upper-air radio reception (HF WSPR SDR & SondeHub radiosonde stations) is missing across 7 India & Monsoon sub-corridors and global planetary regions, with nearest-receiver distances and RTL-SDR/Web-888 recruitment notes.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "region": { "type": "string", "description": "Optional filter: 'india' (India & Monsoon 7 sectors), 'global', or substring match on sector name" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "search_balloons",
            "description": "Search and filter global solar pico balloons riding 10 to 15 km jet streams via WSPR and SondeHub Amateur. Defaults to recent flights (last 6 hours); pass window='24h' for all 24-hour tracks or window='1h' for last hour.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Substring match on callsign, ID, hardware type, locator, or comment (e.g. 'SP2ROC', 'U4B', 'Traquito')" },
                    "mission": { "type": "string", "enum": ["all", "circumnavigator", "circumnavigators", "stratospheric_float", "stratospheric_floats", "model_divergence", "data_sparse", "jet_core"], "description": "Filter by active mission tag" },
                    "zone": { "type": "string", "description": "Substring match on region or corridor (e.g. 'India', 'North America', 'Pacific', 'Europe')" },
                    "window": { "type": "string", "enum": ["1h", "recent", "6h", "24h"], "description": "Recency filter: 'recent'/'6h' (default, <=6h), '1h' (<=1h), or '24h' (all last 24 hours)" },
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
            "description": "Return detailed live telemetry, barometric pressure (hPa), observed drift wind (with baseline & uncertainty) vs. native 0.25° path-averaged ECMWF IFS and NOAA GFS vectors, top HF receiver links, 48-hour native 0.25° RK2 forward trajectory endpoint, and recent archived SQLite observations for a specific solar pico balloon.",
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
            "description": "Search operational weather radiosondes (Vaisala RS41, Meteomodem M20, iMet-4, Meisei, Changwang). Defaults to currently airborne soundings sorted by current altitude descending; pass include_finished=true to include landed/finished 24h flights.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "query": { "type": "string", "description": "Substring match on serial, sonde type, manufacturer, uploader, or region" },
                    "zone": { "type": "string", "description": "Substring match on region (e.g. 'India', 'Europe', 'North America')" },
                    "manufacturer": { "type": "string", "description": "Filter by manufacturer (e.g. 'Vaisala', 'Meteomodem', 'iMet')" },
                    "phase": { "type": "string", "enum": ["ascending", "descending", "burst", "floating", "burst_float", "airborne", "landed", "surface"], "description": "Flight phase filter ('burst' and 'floating' map to 'burst_float')" },
                    "include_finished": { "type": "boolean", "description": "If true, include landed/finished soundings from the last 24h (default false: airborne only)" },
                    "min_alt_m": { "type": "number", "description": "Minimum current reported altitude in meters" },
                    "limit": { "type": "integer", "minimum": 1, "maximum": 50, "description": "Maximum soundings to return (default 10, max 50)" }
                },
                "additionalProperties": false
            },
            "annotations": ro
        },
        {
            "name": "get_wind_verification_history",
            "description": "Query Ambar's embedded SQLite WAL verification archive for independent per-craft hourly ECMWF IFS 0.25° vs. NOAA GFS upper-air wind errors (with 95% CIs, unique craft counts, and excluded outliers) and regional corridor rankings over the real archive span.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "hours": { "type": "integer", "minimum": 1, "maximum": 168, "description": "Number of recent hourly bins to return (default 48, max 168)" },
                    "zone": { "type": "string", "description": "Optional substring filter on regional corridor leaderboard" },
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
                    "zone": { "type": "string", "description": "Substring match on geographic region" },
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
            "description": "Bilinearly interpolate the live native 0.25° ECMWF IFS Open Data 250 hPa (~10.4 km) jet-stream wind vector (u/v m/s, knots, km/h, wind-from and flow-to bearings, cycle UTC, GFS comparison when available, and grid spacing provenance) at any latitude and longitude on Earth.",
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

fn band_to_mhz(band: &str) -> Option<i16> {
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

fn mhz_to_band_label(mhz: i16) -> String {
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
            "description": "Start here: get a concise live briefing of Earth's 10–35 km sky plus 5 suggested starter questions.",
            "arguments": []
        },
        {
            "name": "sky_above_me",
            "title": "What Is Flying Above Me Right Now?",
            "description": "Inspect live 300–100 hPa ECMWF/GFS jet profile, wind shear / CAT proxy, nearby solar balloons, radiosondes, and HF SDR reception over any city.",
            "arguments": [
                { "name": "location", "description": "City, region, or lat/lon (e.g. 'Bengaluru', 'New Delhi', 'Tokyo')", "required": true }
            ]
        },
        {
            "name": "model_tie_breakers",
            "title": "ECMWF vs. GFS Disagreement & Live Tie-Breakers",
            "description": "See where ECMWF IFS 0.25° and NOAA GFS 0.25° disagree most right now and which live balloons or RS41 radiosondes settled the forecast.",
            "arguments": []
        },
        {
            "name": "wind_forecast_audit",
            "title": "Audit Upper-Air Wind Forecast Errors",
            "description": "Find where live stratospheric solar balloons are diverging most sharply from native 0.25° ECMWF IFS and NOAA GFS wind forecasts right now.",
            "arguments": [
                { "name": "min_err_kt", "description": "Minimum 2D vector forecast error in knots (default: 15)", "required": false }
            ]
        },
        {
            "name": "track_solar_floats",
            "title": "Track Active Solar Pico Balloons",
            "description": "Explore battery-free sub-20 g solar pico balloons currently riding planetary jet streams between 10 and 15 km.",
            "arguments": [
                { "name": "zone", "description": "Optional region or ocean corridor (e.g. 'India', 'Pacific', 'Europe', 'North America')", "required": false }
            ]
        },
        {
            "name": "jet_stream_check",
            "title": "Check Live 250 hPa Jet Stream",
            "description": "Interpolate live native 0.25° 250 hPa (~10.4 km) ECMWF IFS jet-stream wind speed and direction over any city or coordinate.",
            "arguments": [
                { "name": "location", "description": "City, region, or lat/lon (e.g. 'New Delhi', 'Tokyo', 'London')", "required": true }
            ]
        },
        {
            "name": "remote_corridor_blindspots",
            "title": "Compare Remote Corridor Errors & Blind Spots",
            "description": "Inspect Ambar's embedded SQLite verification archive and India/global open upper-air reception gaps.",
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
            "description": "Live Ambar Mesh onboarding briefing and starter questions",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Welcome me to Ambar Mesh! Call get_observatory_status({}) to summarize what is flying 10 to 35 km above Earth right now (recent vs 24h solar pico balloons, airborne vs finished radiosondes, volunteer HF SDR listeners, live native 0.25° ECMWF IFS vs. NOAA GFS wind MAE with sample counts and 95% CIs, Vaisala RS41 validation, peak 250 hPa jet speed, and real archive span). Then offer 5 crisp follow-up questions including 'What is above my city right now?' and 'Where do ECMWF and GFS disagree most today?'."
                }
            }]
        })),
        "sky_above_me" => {
            let loc = get_arg("location").unwrap_or_else(|| "New Delhi (28.61, 77.21)".into());
            Ok(json!({
                "description": "Unified live sky briefing above a location",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("Determine the latitude and longitude for {loc} and call get_sky_above(lat, lon). Summarize the live native 0.25° 300–100 hPa ECMWF vs GFS wind profile, vertical wind shear / clear-air turbulence proxy (clearly noting it is not for navigation), nearest solar pico balloons and airborne/recent radiosondes, nearest open HF SDR listener, and any open reception blind-spot notes.")
                    }
                }]
            }))
        }
        "model_tie_breakers" => Ok(json!({
            "description": "Global ECMWF vs GFS disagreement hotspots and physical tie-breakers",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Call get_model_disagreement({}) and report today's largest global 250 hPa |ECMWF - GFS| disagreement hotspots plus the top live balloon and Vaisala RS41 radiosonde tie-breaker verifications (stating clearly which model won outside measurement uncertainty, or when the result is unresolved)."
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
                        "text": format!("Call search_balloons with min_err_kt={threshold}, window='24h' and get_observatory_status to report where observed stratospheric winds are diverging most sharply from native 0.25° ECMWF IFS and NOAA GFS right now.")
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
                        "text": format!("Call search_balloons{zone_clause} and inspect the top active solar pico balloon with get_balloon_detail. Summarize its hardware, cruise altitude/pressure, 24-hour distance, top HF receiver links, and 48-hour native 0.25° RK2 forward trajectory endpoint.")
                    }
                }]
            }))
        }
        "jet_stream_check" => {
            let loc = get_arg("location").unwrap_or_else(|| "New Delhi (28.61, 77.21)".into());
            Ok(json!({
                "description": "Interpolate live native 0.25° 250 hPa jet stream over a location",
                "messages": [{
                    "role": "user",
                    "content": {
                        "type": "text",
                        "text": format!("Determine the latitude and longitude for {loc}, call get_jet_stream_point(lat, lon), and report the live native 0.25° 250 hPa (~10.4 km) ECMWF IFS jet-stream wind speed (knots and km/h), wind-from direction, flow-to bearing, cycle UTC, and GFS comparison.")
                    }
                }]
            }))
        }
        "remote_corridor_blindspots" => Ok(json!({
            "description": "ECMWF vs. GFS verification across remote corridors and India/global blind spots",
            "messages": [{
                "role": "user",
                "content": {
                    "type": "text",
                    "text": "Call get_wind_verification_history(hours=72, sparse_only=true) and get_reception_blindspots(region='india'). Summarize per-craft ECMWF vs GFS errors over the real archive span and highlight India/monsoon upper-air reception gaps where new volunteer SDR receivers would have the highest impact."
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

fn opt_bool(args: &Map<String, Value>, key: &str) -> Result<Option<bool>, String> {
    match args.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(Value::Bool(b)) => Ok(Some(*b)),
        Some(_) => Err(format!("Argument '{key}' must be a boolean")),
    }
}

fn normalize_mission(m: &str) -> Option<&'static str> {
    match m.to_ascii_lowercase().as_str() {
        "all" => Some("all"),
        "circumnavigator" | "circumnavigators" => Some("circumnavigator"),
        "stratospheric_float" | "stratospheric_floats" => Some("stratospheric_float"),
        "model_divergence" => Some("model_divergence"),
        "data_sparse" => Some("data_sparse"),
        "jet_core" => Some("jet_core"),
        _ => None,
    }
}

fn normalize_sonde_phase(p: &str) -> Option<&'static str> {
    match p.to_ascii_lowercase().as_str() {
        "ascending" => Some("ascending"),
        "descending" => Some("descending"),
        "burst" | "floating" | "burst_float" => Some("burst_float"),
        "airborne" => Some("airborne"),
        "landed" => Some("landed"),
        "surface" => Some("surface"),
        _ => None,
    }
}

fn balloon_err_kt(b: &BalloonSummary) -> Option<f64> {
    b.models.err_ecmwf_vec_kt
}

fn balloon_summary_json(b: &BalloonSummary) -> Value {
    json!({
        "id": b.id,
        "callsign": b.callsign,
        "source": b.source,
        "alt_source": b.alt_source,
        "hardware_type": b.hardware_type,
        "lat": b.lat,
        "lon": b.lon,
        "locator": b.locator,
        "alt_m": b.alt_m,
        "pressure_hpa": b.pressure_hpa,
        "obs_kt": b.obs_kt,
        "obs_deg": b.obs_deg,
        "obs_uncertainty_kt": b.obs_uncertainty_kt,
        "obs_baseline_min": b.obs_baseline_min,
        "err_ecmwf_vec_kt": b.models.err_ecmwf_vec_kt,
        "err_gfs_vec_kt": b.models.err_gfs_vec_kt,
        "ecmwf": b.models.ecmwf,
        "gfs": b.models.gfs,
        "days_aloft": b.days_aloft,
        "est_laps": b.est_laps,
        "dist_24h_km": b.dist_24h_km,
        "rx_count": b.rx_count,
        "max_rx_km": b.max_rx_km,
        "zone": b.zone,
        "sparse_corridor": b.sparse_corridor,
        "missions": b.missions,
        "activity_status": b.activity_status,
        "last_seen_iso": b.last_seen_iso,
        "age_min": b.age_min,
        "url": format!("{CANONICAL_BASE}/"),
    })
}

fn sonde_summary_json(s: &SondeSummary) -> Value {
    json!({
        "id": s.id,
        "serial": s.serial,
        "manufacturer": s.manufacturer,
        "sonde_type": s.sonde_type,
        "phase": s.phase,
        "airborne": s.airborne,
        "lat": s.lat,
        "lon": s.lon,
        "alt_m": s.alt_m,
        "max_alt_m": s.max_alt_m,
        "vel_v_ms": s.vel_v_ms,
        "temp_c": s.temp_c,
        "humidity_pct": s.humidity_pct,
        "pressure_hpa": s.pressure_hpa,
        "obs_kt": s.obs_kt,
        "obs_deg": s.obs_deg,
        "wind_lat": s.wind_lat,
        "wind_lon": s.wind_lon,
        "wind_alt_m": s.wind_alt_m,
        "wind_pressure_hpa": s.wind_pressure_hpa,
        "wind_zone": s.wind_zone,
        "err_ecmwf_vec_kt": s.models.err_ecmwf_vec_kt,
        "err_gfs_vec_kt": s.models.err_gfs_vec_kt,
        "ecmwf": s.models.ecmwf,
        "gfs": s.models.gfs,
        "frequency_mhz": s.frequency_mhz,
        "uploader": s.uploader,
        "zone": s.zone,
        "sparse_corridor": s.sparse_corridor,
        "datetime": s.datetime,
        "age_min": s.age_min,
        "url": format!("{CANONICAL_BASE}/"),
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

fn load_track_file(data_dir: &Path, track_file_rel: &str) -> Option<BalloonTrackFile> {
    let stripped = track_file_rel
        .strip_prefix("data/")
        .unwrap_or(track_file_rel);
    let candidate = data_dir.join(stripped);
    let text = fs::read_to_string(&candidate)
        .or_else(|_| fs::read_to_string(data_dir.join(track_file_rel)))
        .ok()?;
    serde_json::from_str::<BalloonTrackFile>(&text).ok()
}

fn interpolate_native_jet_250(
    jet_opt: Option<&NativeJet250Grid>,
    gfs_opt: Option<&NativeStepGrid>,
    lat: f64,
    lon: f64,
) -> Result<Value, String> {
    let grid = jet_opt.ok_or_else(|| {
        "Native 0.25° ECMWF 250 hPa grid (jet_250_native.bin) unavailable; refusing silent fallback to 12° visual grid".to_string()
    })?;
    let (u_ms, v_ms) = grid
        .sample_uv(lat, lon)
        .ok_or_else(|| "Coordinate outside valid native jet grid cells".to_string())?;

    let spd_ms = u_ms.hypot(v_ms);
    let spd_kt = spd_ms * 1.9438444924406;
    let spd_kmh = spd_ms * 3.6;
    let to_deg = (u_ms.atan2(v_ms).to_degrees() + 360.0) % 360.0;
    let from_deg = (to_deg + 180.0) % 360.0;

    let (gfs_kt, gfs_from_deg, diff_kt) = if let Some(gg) = gfs_opt {
        if let Some((ug, vg, _)) = gg.sample_uv_temp(lat, lon, 250.0) {
            let sg = ug.hypot(vg) * 1.9438444924406;
            let tg = (ug.atan2(vg).to_degrees() + 360.0) % 360.0;
            let fg = (tg + 180.0) % 360.0;
            let diff = (u_ms - ug).hypot(v_ms - vg) * 1.9438444924406;
            (Some(round1(sg)), Some(round1(fg)), Some(round1(diff)))
        } else {
            (None, None, None)
        }
    } else {
        (None, None, None)
    };

    Ok(json!({
        "lat": (lat * 1000.0).round() / 1000.0,
        "lon": (lon * 1000.0).round() / 1000.0,
        "level_hpa": 250,
        "approx_altitude_km": 10.4,
        "model": grid.header.model,
        "source": "ECMWF IFS Open Data 0.25° GRIB2 (CC BY 4.0)",
        "grid_spacing_deg": grid.header.grid_spacing_deg,
        "cycle_utc": grid.header.cycle_utc,
        "valid_utc": grid.header.valid_utc,
        "u_ms": (u_ms * 100.0).round() / 100.0,
        "v_ms": (v_ms * 100.0).round() / 100.0,
        "speed_ms": (spd_ms * 100.0).round() / 100.0,
        "speed_kt": (spd_kt * 10.0).round() / 10.0,
        "speed_kmh": (spd_kmh * 10.0).round() / 10.0,
        "wind_from_deg": (from_deg * 10.0).round() / 10.0,
        "wind_to_deg": (to_deg * 10.0).round() / 10.0,
        "gfs_speed_kt": gfs_kt,
        "gfs_wind_from_deg": gfs_from_deg,
        "ecmwf_gfs_diff_kt": diff_kt,
        "global_peak_kt": grid.speed_kt_max,
        "disclaimer": NOT_FOR_NAVIGATION_DISCLAIMER,
        "citation_url": format!("{CANONICAL_BASE}/"),
    }))
}

fn build_scorecard_payload(snap: &SnapshotCache) -> Value {
    let ts = snap.timeseries.as_ref();
    let status = snap.status.as_ref();
    let dis = snap.disagreement.as_ref();
    let span_days = ts.map(|t| t.actual_span_days).unwrap_or(0.0);
    let publication_status = if span_days >= 28.0 {
        "monthly_validated"
    } else {
        "preliminary_building_to_30d"
    };
    let gen = status
        .map(|s| s.generated_utc.as_str())
        .unwrap_or("unknown");

    json!({
        "scorecard_version": SERVER_VERSION,
        "publication_status": publication_status,
        "generated_utc": gen,
        "archive_span_hours": ts.map(|t| t.actual_span_hours),
        "archive_span_days": span_days,
        "span_label": ts.map(|t| t.span_label.as_str()),
        "models": {
            "ecmwf": {
                "source": "ECMWF IFS Open Data 0.25° GRIB2 (CC BY 4.0)",
                "cycle_utc": status.and_then(|s| s.ecmwf_cycle_utc.as_deref()),
                "grid_spacing_deg": 0.25
            },
            "gfs": {
                "source": "NOAA GFS Open Data 0.25° GRIB2 (Public Domain)",
                "cycle_utc": status.and_then(|s| s.gfs_cycle_utc.as_deref()),
                "grid_spacing_deg": 0.25
            }
        },
        "balloon_headline_scoreboard": status.map(|s| &s.scoreboard),
        "rs41_control_validation": status.and_then(|s| s.scoreboard.rs41_validation.as_ref()),
        "regional_corridors": ts.map(|t| &t.corridors_7d),
        "outliers_excluded_total": ts.map(|t| t.outliers_excluded_total),
        "global_disagreement_250hpa": dis.map(|d| json!({
            "global_mean_kt": d.global_mean_kt,
            "global_p95_kt": d.global_p95_kt,
            "global_max_kt": d.global_max_kt,
            "pct_area_gt15kt": d.pct_area_gt15kt,
            "tie_breaker_counts": d.tie_breaker_counts,
        })),
        "methodology_revision_note": ts.and_then(|t| t.methodology_revision_note.as_deref()),
        "citation": format!(
            "Maplore / Ambar Mesh Upper-Air Observatory (v{}). Live 0.25° ECMWF IFS vs. NOAA GFS Upper-Air Verification Scorecard, generated {}. https://ambarmesh.com/api/v1/scorecard (Apache-2.0; ECMWF Open Data CC BY 4.0; NOAA GFS Public Domain).",
            SERVER_VERSION, gen
        ),
        "caveats": [
            "Balloon drift uses 90–180 min OLS segments compared against Simpson path-averaged 0.25° model winds; coarse 4-char WSPR tracks are excluded.",
            "Radiosonde validation reflects volunteer open SondeHub SDR reception rather than every private WMO GTS ascent.",
            "Regional averages are computed per independent craft before averaging across crafts, with 95% confidence intervals."
        ]
    })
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
            let status = snap.status.as_ref();
            let fleet = snap.fleet.as_ref();
            let gen = status.map(|s| s.generated_utc.as_str());
            let age_min = gen
                .and_then(|s| chrono::DateTime::parse_from_rfc3339(s).ok())
                .map(|dt| ((Utc::now().timestamp() - dt.timestamp()).max(0) as f64) / 60.0)
                .map(|m| (m * 10.0).round() / 10.0);

            let jet_peak = snap
                .jet_250_native
                .as_ref()
                .map(|j| j.speed_kt_max)
                .or_else(|| {
                    snap.jet_250_visual
                        .as_ref()
                        .map(|j| f64::from(j.speed_kt_max))
                });
            let jet_valid = snap
                .jet_250_native
                .as_ref()
                .map(|j| j.header.valid_utc.as_str())
                .or_else(|| snap.jet_250_visual.as_ref().map(|j| j.valid_utc.as_str()));
            let jet_grid_deg = snap
                .jet_250_native
                .as_ref()
                .map(|j| j.header.grid_spacing_deg);

            Ok(json!({
                "observatory": "Ambar Mesh",
                "version": SERVER_VERSION,
                "generated_utc": gen,
                "data_age_min": age_min,
                "wind_model_grid_spacing_deg": status.and_then(|s| s.wind_grid_spacing_deg).or(jet_grid_deg),
                "ecmwf_cycle_utc": status.and_then(|s| s.ecmwf_cycle_utc.as_deref()),
                "gfs_cycle_utc": status.and_then(|s| s.gfs_cycle_utc.as_deref()),
                "fleet_stats": fleet.map(|f| &f.stats),
                "scoreboard": status.map(|s| &s.scoreboard),
                "disagreement_summary": snap.disagreement.as_ref().map(|d| json!({
                    "global_mean_kt": d.global_mean_kt,
                    "global_p95_kt": d.global_p95_kt,
                    "global_max_kt": d.global_max_kt,
                    "pct_area_gt15kt": d.pct_area_gt15kt,
                    "tie_breaker_counts": d.tie_breaker_counts,
                })),
                "jet_250_peak_kt": jet_peak,
                "jet_250_valid_utc": jet_valid,
                "archive": status.and_then(|s| s.archive.as_ref()),
                "ingest_ms": status.map(|s| s.ingest_ms),
                "warnings": status.map(|s| &s.warnings),
                "rest_api_openapi_url": format!("{CANONICAL_BASE}/api/v1/openapi.json"),
                "citation_url": format!("{CANONICAL_BASE}/"),
                "methodology_note": "All scoring uses native 0.25° ECMWF IFS & NOAA GFS GRIB2 grids with geopotential height (gh/HGT) vertical interpolation. Balloon drift uses 90–180 min OLS fitted segments compared against path-averaged model winds; radiosondes are evaluated strictly at their 8–15.5 km wind-fix coordinates & measured pressure; coarse 4-char WSPR tracks are excluded from headline MAE."
            }))
        }

        "get_sky_above" => {
            validate_allowed_keys(&args, &["lat", "lon", "radius_km"]).map_err(|e| (-32602, e))?;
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
            let radius_km = opt_f64(&args, "radius_km")
                .map_err(|e| (-32602, e))?
                .unwrap_or(1500.0)
                .clamp(100.0, 5000.0);

            let (zone, sparse) = planetary_zone(lat, lon);
            let vertical_profile = snap
                .ecmwf_latest
                .as_ref()
                .and_then(|ec| compute_vertical_column(lat, lon, ec, snap.gfs_latest.as_ref()));
            let jet_250 = interpolate_native_jet_250(
                snap.jet_250_native.as_ref(),
                snap.gfs_latest.as_ref(),
                lat,
                lon,
            )
            .ok();

            let fleet = snap.fleet.as_ref();
            let all_balloons: &[BalloonSummary] =
                fleet.map(|f| f.balloons.as_slice()).unwrap_or(&[]);
            let mut near_balloons: Vec<(f64, &BalloonSummary)> = all_balloons
                .iter()
                .map(|b| (haversine_km(lat, lon, b.lat, b.lon), b))
                .filter(|(d, _)| *d <= radius_km)
                .collect();
            near_balloons
                .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let balloons_out: Vec<Value> = near_balloons
                .into_iter()
                .take(8)
                .map(|(d, b)| {
                    json!({
                        "distance_km": round1(d),
                        "balloon": balloon_summary_json(b),
                    })
                })
                .collect();

            let all_sondes: &[SondeSummary] = fleet.map(|f| f.sondes.as_slice()).unwrap_or(&[]);
            let mut near_sondes: Vec<(f64, &SondeSummary)> = all_sondes
                .iter()
                .map(|s| (haversine_km(lat, lon, s.lat, s.lon), s))
                .filter(|(d, _)| *d <= radius_km)
                .collect();
            near_sondes.sort_by(|a, b| {
                b.1.airborne
                    .cmp(&a.1.airborne)
                    .then_with(|| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal))
            });
            let sondes_out: Vec<Value> = near_sondes
                .into_iter()
                .take(8)
                .map(|(d, s)| {
                    json!({
                        "distance_km": round1(d),
                        "sonde": sonde_summary_json(s),
                    })
                })
                .collect();

            let mut near_rx: Vec<(f64, &RxStation)> = snap
                .rx_stations
                .iter()
                .map(|r| (haversine_km(lat, lon, r.lat, r.lon), r))
                .collect();
            near_rx.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
            let nearest_rx_km = near_rx.first().map(|(d, _)| round1(*d));
            let listeners_out: Vec<Value> = near_rx
                .into_iter()
                .filter(|(d, _)| *d <= radius_km)
                .take(5)
                .map(|(d, r)| {
                    json!({
                        "distance_km": round1(d),
                        "callsign": r.callsign,
                        "loc": r.loc,
                        "spots_24h": r.spots_24h,
                        "max_dist_km": r.max_dist_km,
                        "receiver_sw": r.receiver_sw,
                    })
                })
                .collect();

            let reception_gap_note = match nearest_rx_km {
                Some(d) if d > 500.0 => format!(
                    "Open reception blind spot: nearest active volunteer WSPR HF SDR is {:.0} km away. Hosting an RTL-SDR or Web-888 here directly fills a high-value gap (see {CANONICAL_BASE}/guide/).",
                    d
                ),
                Some(d) => format!("Nearest volunteer WSPR HF SDR listener is {:.0} km away.", d),
                None => "No volunteer HF SDR listeners loaded.".to_string(),
            };

            let high_cat = vertical_profile
                .as_ref()
                .map(|v| v.cat_risk_overall == "elevated")
                .unwrap_or(false);
            let cross_layer = if is_india_storm_corridor(lat, lon) || high_cat {
                Some(json!({
                    "stack": "Maplore 3-Layer Stack (Ground · Sky · Space)",
                    "ground_layer": "https://maplore.in/",
                    "sky_layer": format!("{CANONICAL_BASE}/"),
                    "space_sar_layer": "https://opennisar.org/",
                    "note": "Pair Ambar's 10–35 km upper-air jet/shear view with OpenNISAR (747 km L/S-band SAR) to inspect storm winds aloft alongside surface flood or deformation change below."
                }))
            } else {
                None
            };

            Ok(json!({
                "generated_utc": fleet.map(|f| f.generated_utc.as_str()),
                "query": { "lat": lat, "lon": lon, "radius_km": radius_km },
                "region": zone,
                "sparse_corridor": sparse,
                "jet_250_hpa": jet_250,
                "vertical_profile_300_to_100_hpa": vertical_profile,
                "nearby_balloons_count": balloons_out.len(),
                "nearby_balloons": balloons_out,
                "nearby_sondes_count": sondes_out.len(),
                "nearby_sondes": sondes_out,
                "nearest_hf_rx_km": nearest_rx_km,
                "nearby_hf_listeners": listeners_out,
                "reception_note": reception_gap_note,
                "cross_layer_links": cross_layer,
                "disclaimer": NOT_FOR_NAVIGATION_DISCLAIMER,
                "citation_url": format!("{CANONICAL_BASE}/"),
            }))
        }

        "get_model_disagreement" => {
            validate_allowed_keys(&args, &["zone", "min_diff_kt", "limit"])
                .map_err(|e| (-32602, e))?;
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let min_diff = opt_f64(&args, "min_diff_kt").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 30).map_err(|e| (-32602, e))?;

            let Some(ref dis) = snap.disagreement else {
                return Err((
                    -32603,
                    "Global |ECMWF - GFS| disagreement snapshot unavailable; waiting for next ingest tick".into(),
                ));
            };

            let hotspots: Vec<_> = dis
                .hotspots
                .iter()
                .filter(|h| {
                    if let Some(ref z) = zone {
                        if !h.zone.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    if let Some(md) = min_diff {
                        if h.diff_vec_kt < md {
                            return false;
                        }
                    }
                    true
                })
                .take(limit)
                .collect();

            let tie_breakers: Vec<_> = dis
                .tie_breakers
                .iter()
                .filter(|t| {
                    if let Some(ref z) = zone {
                        if !t.zone.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    if let Some(md) = min_diff {
                        if t.model_diff_kt < md {
                            return false;
                        }
                    }
                    true
                })
                .take(limit)
                .collect();

            Ok(json!({
                "generated_utc": dis.generated_utc,
                "level_hpa": dis.level_hpa,
                "grid_spacing_deg": dis.grid_spacing_deg,
                "ecmwf_cycle_utc": dis.ecmwf_cycle_utc,
                "ecmwf_valid_utc": dis.ecmwf_valid_utc,
                "gfs_cycle_utc": dis.gfs_cycle_utc,
                "gfs_valid_utc": dis.gfs_valid_utc,
                "global_summary": {
                    "mean_diff_kt": dis.global_mean_kt,
                    "p95_diff_kt": dis.global_p95_kt,
                    "max_diff_kt": dis.global_max_kt,
                    "pct_area_gt15kt": dis.pct_area_gt15kt,
                    "pct_area_gt25kt": dis.pct_area_gt25kt,
                },
                "tie_breaker_counts": dis.tie_breaker_counts,
                "hotspots": hotspots,
                "tie_breakers": tie_breakers,
                "citation_url": format!("{CANONICAL_BASE}/"),
                "data_url": format!("{CANONICAL_BASE}/data/disagreement.json"),
            }))
        }

        "get_reception_blindspots" => {
            validate_allowed_keys(&args, &["region"]).map_err(|e| (-32602, e))?;
            let region = opt_str(&args, "region")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let Some(ref bs) = snap.blindspots else {
                return Err((
                    -32603,
                    "Reception blind-spot snapshot unavailable; waiting for next ingest tick"
                        .into(),
                ));
            };

            let (india_out, global_out) = match region.as_deref() {
                None => (bs.india_monsoon_sectors.clone(), bs.global_regions.clone()),
                Some("india") | Some("india_monsoon") | Some("monsoon") => {
                    (bs.india_monsoon_sectors.clone(), Vec::new())
                }
                Some("global") => (Vec::new(), bs.global_regions.clone()),
                Some(q) => (
                    bs.india_monsoon_sectors
                        .iter()
                        .filter(|s| s.name.to_lowercase().contains(q) || s.id.contains(q))
                        .cloned()
                        .collect(),
                    bs.global_regions
                        .iter()
                        .filter(|s| s.name.to_lowercase().contains(q) || s.id.contains(q))
                        .cloned()
                        .collect(),
                ),
            };

            Ok(json!({
                "generated_utc": bs.generated_utc,
                "india_monsoon_rx_total": bs.india_monsoon_rx_total,
                "india_monsoon_sondes_24h": bs.india_monsoon_sondes_24h,
                "global_rx_total": bs.global_rx_total,
                "global_sondes_24h": bs.global_sondes_24h,
                "india_monsoon_sectors": india_out,
                "global_regions": global_out,
                "guide_url": bs.guide_url,
                "citation_url": format!("{CANONICAL_BASE}/guide/"),
            }))
        }

        "search_balloons" => {
            validate_allowed_keys(
                &args,
                &[
                    "query",
                    "mission",
                    "zone",
                    "window",
                    "min_alt_m",
                    "min_err_kt",
                    "limit",
                ],
            )
            .map_err(|e| (-32602, e))?;
            let query = opt_str(&args, "query")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let mission = match opt_str(&args, "mission").map_err(|e| (-32602, e))? {
                None => None,
                Some(raw) => Some(
                    normalize_mission(raw)
                        .ok_or_else(|| (-32602, format!("Invalid mission '{raw}'")))?,
                ),
            };
            let window = match opt_str(&args, "window").map_err(|e| (-32602, e))? {
                None => {
                    if query.is_some() {
                        "24h"
                    } else {
                        "recent"
                    }
                }
                Some(w @ ("1h" | "recent" | "6h" | "24h")) => w,
                Some(other) => {
                    return Err((
                        -32602,
                        format!("Invalid window '{other}'. Use '1h', 'recent'/'6h', or '24h'"),
                    ));
                }
            };
            let max_age_min: i64 = match window {
                "1h" => 60,
                "recent" | "6h" => 360,
                _ => i64::MAX,
            };

            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let min_alt = opt_f64(&args, "min_alt_m").map_err(|e| (-32602, e))?;
            let min_err = opt_f64(&args, "min_err_kt").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 50).map_err(|e| (-32602, e))?;

            let fleet = snap.fleet.as_ref();
            let all_balloons: &[BalloonSummary] =
                fleet.map(|f| f.balloons.as_slice()).unwrap_or(&[]);

            let mut matched: Vec<&BalloonSummary> = all_balloons
                .iter()
                .filter(|b| {
                    if b.age_min > max_age_min {
                        return false;
                    }
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {} {}",
                            b.callsign,
                            b.id,
                            b.hardware_type.as_deref().unwrap_or(""),
                            b.comment.as_deref().unwrap_or(""),
                            b.locator
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(m) = mission {
                        if m != "all" && !b.missions.iter().any(|x| x == m) {
                            return false;
                        }
                    }
                    if let Some(ref z) = zone {
                        if !b.zone.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    if let Some(ma) = min_alt {
                        if b.alt_m < ma {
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

            matched.sort_by(|a, b| {
                (b.alt_source == "telemetry")
                    .cmp(&(a.alt_source == "telemetry"))
                    .then_with(|| {
                        balloon_err_kt(b)
                            .unwrap_or(-1.0)
                            .partial_cmp(&balloon_err_kt(a).unwrap_or(-1.0))
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| a.age_min.cmp(&b.age_min))
            });

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched
                .into_iter()
                .take(limit)
                .map(balloon_summary_json)
                .collect();

            let active_1h_count = all_balloons.iter().filter(|b| b.age_min <= 60).count();
            let active_6h_count = all_balloons.iter().filter(|b| b.age_min <= 360).count();

            Ok(json!({
                "generated_utc": fleet.map(|f| f.generated_utc.as_str()),
                "window_applied": window,
                "active_1h_count": active_1h_count,
                "active_6h_count": active_6h_count,
                "total_24h_count": all_balloons.len(),
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "balloons": items,
                "note": "Defaults to recent flights (<=6h). Pass window='24h' for all last-24h balloons or window='1h' for flights heard in the last hour.",
                "citation_url": format!("{CANONICAL_BASE}/"),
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

            let fleet = snap.fleet.as_ref();
            let all_balloons: &[BalloonSummary] =
                fleet.map(|f| f.balloons.as_slice()).unwrap_or(&[]);
            let needle = cs.to_lowercase();
            let found = all_balloons
                .iter()
                .find(|b| b.callsign.to_lowercase() == needle || b.id.to_lowercase() == needle)
                .or_else(|| {
                    all_balloons
                        .iter()
                        .find(|b| b.callsign.to_lowercase().contains(&needle))
                });

            let history = query_sqlite_history(&state.archive_dir, cs, history_limit);

            if let Some(b) = found {
                let track = load_track_file(&state.data_dir, &b.track_file);
                let advect_end = track.as_ref().and_then(|t| t.forecast_48h.last().cloned());
                let forecast_source = track.as_ref().and_then(|t| t.forecast_source.clone());
                let forecast_grid_spacing_deg =
                    track.as_ref().and_then(|t| t.forecast_grid_spacing_deg);
                let top_rx_links = track
                    .as_ref()
                    .filter(|t| !t.top_rx_links.is_empty())
                    .map(|t| t.top_rx_links.clone())
                    .unwrap_or_else(|| {
                        if !b.top_rx_links.is_empty() {
                            b.top_rx_links.clone()
                        } else {
                            b.uploaders.clone()
                        }
                    });
                let hist = if history.is_empty() {
                    query_sqlite_history(&state.archive_dir, &b.id, history_limit)
                } else {
                    history
                };
                Ok(json!({
                    "found_live": true,
                    "generated_utc": fleet.map(|f| f.generated_utc.as_str()),
                    "balloon": balloon_summary_json(b),
                    "temp_c": b.temp_c,
                    "batt_v": b.batt_v,
                    "comment": b.comment,
                    "uploaders": b.uploaders,
                    "advect_48h_endpoint": advect_end,
                    "forecast_source": forecast_source,
                    "forecast_grid_spacing_deg": forecast_grid_spacing_deg,
                    "top_rx_links": top_rx_links,
                    "sqlite_history_count": hist.len(),
                    "sqlite_history": hist,
                    "caveat": "Solar pico tracker temperatures reflect unshielded solar-heated PCB temperature rather than aspirated ambient air.",
                    "citation_url": format!("{CANONICAL_BASE}/"),
                }))
            } else if !history.is_empty() {
                Ok(json!({
                    "found_live": false,
                    "callsign": cs,
                    "sqlite_history_count": history.len(),
                    "sqlite_history": history,
                    "note": "Balloon is not in the active 24h snapshot (may be in solar night or completed) but historical verified observations exist in SQLite.",
                    "citation_url": format!("{CANONICAL_BASE}/"),
                }))
            } else {
                Err((
                    -32602,
                    format!(
                        "No live or archived balloon found matching '{cs}'. Call search_balloons({{}}) to inspect active callsigns."
                    ),
                ))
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
                    "include_finished",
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
            let phase = match opt_str(&args, "phase").map_err(|e| (-32602, e))? {
                None => None,
                Some(raw) => Some(
                    normalize_sonde_phase(raw)
                        .ok_or_else(|| (-32602, format!("Invalid radiosonde phase '{raw}'")))?,
                ),
            };
            let include_finished = opt_bool(&args, "include_finished")
                .map_err(|e| (-32602, e))?
                .unwrap_or(matches!(phase, Some("landed" | "surface")));
            let min_alt = opt_f64(&args, "min_alt_m").map_err(|e| (-32602, e))?;
            let limit = opt_usize(&args, "limit", 10, 1, 50).map_err(|e| (-32602, e))?;

            let fleet = snap.fleet.as_ref();
            let all_sondes: &[SondeSummary] = fleet.map(|f| f.sondes.as_slice()).unwrap_or(&[]);
            let airborne_count = all_sondes.iter().filter(|s| s.airborne).count();
            let finished_count = all_sondes.len().saturating_sub(airborne_count);

            let mut matched: Vec<&SondeSummary> = all_sondes
                .iter()
                .filter(|s| {
                    if !include_finished && !s.airborne {
                        return false;
                    }
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {} {}",
                            s.serial, s.sonde_type, s.manufacturer, s.uploader, s.zone
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(ref z) = zone {
                        let wz = s.wind_zone.as_deref().unwrap_or("");
                        if !s.zone.to_lowercase().contains(z) && !wz.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    if let Some(ref mf) = mfr {
                        if !s.manufacturer.to_lowercase().contains(mf) {
                            return false;
                        }
                    }
                    if let Some(ph) = phase {
                        if s.phase != ph {
                            return false;
                        }
                    }
                    if let Some(ma) = min_alt {
                        if s.alt_m < ma {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            matched.sort_by(|a, b| {
                b.airborne
                    .cmp(&a.airborne)
                    .then_with(|| {
                        b.alt_m
                            .partial_cmp(&a.alt_m)
                            .unwrap_or(std::cmp::Ordering::Equal)
                    })
                    .then_with(|| b.ts.cmp(&a.ts))
            });

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched
                .into_iter()
                .take(limit)
                .map(sonde_summary_json)
                .collect();
            Ok(json!({
                "generated_utc": fleet.map(|f| f.generated_utc.as_str()),
                "include_finished": include_finished,
                "airborne_count": airborne_count,
                "finished_count": finished_count,
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "sondes": items,
                "caveat": "SondeHub reflects open volunteer SDR reception rather than every private WMO GTS sounding. Defaults to currently airborne flights (pass include_finished=true for landed 24h flights).",
                "citation_url": format!("{CANONICAL_BASE}/"),
            }))
        }

        "get_wind_verification_history" => {
            validate_allowed_keys(&args, &["hours", "zone", "sparse_only"])
                .map_err(|e| (-32602, e))?;
            let hours = opt_usize(&args, "hours", 48, 1, 168).map_err(|e| (-32602, e))?;
            let zone = opt_str(&args, "zone")
                .map_err(|e| (-32602, e))?
                .map(|s| s.to_lowercase());
            let sparse_only = opt_bool(&args, "sparse_only")
                .map_err(|e| (-32602, e))?
                .unwrap_or(false);

            let ts = snap.timeseries.as_ref();
            let hourly_all = ts.map(|t| t.hourly_7d.as_slice()).unwrap_or(&[]);
            let skip = hourly_all.len().saturating_sub(hours);
            let hourly: Vec<_> = hourly_all.iter().skip(skip).collect();

            let cor_all = ts.map(|t| t.corridors_7d.as_slice()).unwrap_or(&[]);
            let corridors: Vec<_> = cor_all
                .iter()
                .filter(|c| {
                    if sparse_only && !c.sparse {
                        return false;
                    }
                    if let Some(ref z) = zone {
                        if !c.zone.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            Ok(json!({
                "generated_utc": ts.map(|t| t.generated_utc.as_str()),
                "actual_span_hours": ts.map(|t| t.actual_span_hours),
                "actual_span_days": ts.map(|t| t.actual_span_days),
                "span_label": ts.map(|t| t.span_label.as_str()),
                "outliers_excluded_total": ts.map(|t| t.outliers_excluded_total),
                "methodology_revision_note": ts.and_then(|t| t.methodology_revision_note.as_deref()),
                "archive": ts.map(|t| &t.archive),
                "hourly_returned": hourly.len(),
                "hourly_series": hourly,
                "corridors_7d": corridors,
                "citation_url": format!("{CANONICAL_BASE}/"),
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

            let mut matched: Vec<&RxStation> = snap
                .rx_stations
                .iter()
                .filter(|r| {
                    if let Some(ref q) = query {
                        let hay = format!(
                            "{} {} {} {}",
                            r.callsign,
                            r.loc,
                            r.receiver_sw.as_deref().unwrap_or(""),
                            r.zone
                        )
                        .to_lowercase();
                        if !hay.contains(q) {
                            return false;
                        }
                    }
                    if let Some(ref z) = zone {
                        if !r.zone.to_lowercase().contains(z) {
                            return false;
                        }
                    }
                    if let Some(bd) = band {
                        if let Some(target_mhz) = band_to_mhz(bd) {
                            if !r.bands.contains(&target_mhz) {
                                return false;
                            }
                        }
                    }
                    if let Some(md) = min_dist {
                        if (r.max_dist_km as f64) < md {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            matched.sort_by_key(|r| std::cmp::Reverse(r.max_dist_km));

            let total_matches = matched.len();
            let shown = total_matches.min(limit);
            let items: Vec<Value> = matched
                .into_iter()
                .take(limit)
                .map(|r| {
                    let labels: Vec<String> =
                        r.bands.iter().map(|&m| mhz_to_band_label(m)).collect();
                    json!({
                        "id": r.id,
                        "callsign": r.callsign,
                        "loc": r.loc,
                        "lat": r.lat,
                        "lon": r.lon,
                        "spots_24h": r.spots_24h,
                        "uniq_tx_24h": r.uniq_tx_24h,
                        "max_dist_km": r.max_dist_km,
                        "bands": r.bands,
                        "bands_labels": labels,
                        "receiver_sw": r.receiver_sw,
                        "last_seen_iso": r.last_seen_iso,
                        "zone": r.zone,
                        "sparse_corridor": r.sparse_corridor,
                    })
                })
                .collect();
            Ok(json!({
                "total_matches": total_matches,
                "shown": shown,
                "truncated": total_matches > shown,
                "listeners": items,
                "citation_url": format!("{CANONICAL_BASE}/"),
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
            interpolate_native_jet_250(
                snap.jet_250_native.as_ref(),
                snap.gfs_latest.as_ref(),
                lat,
                lon,
            )
            .map_err(|e| (-32603, e))
        }

        _ => Err((-32601, format!("Unknown tool '{name}'"))),
    }
}

// =========================================================================
// Versioned OpenAPI 3.1 REST API (/api/v1/*) sharing the exact same core!
// =========================================================================

fn openapi_v1_spec() -> Value {
    json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Ambar Mesh Upper-Air Observatory API",
            "version": SERVER_VERSION,
            "description": "Keyless, read-only, client-neutral REST API sharing one Rust core with Ambar Mesh MCP (https://ambarmesh.com/mcp). Serves live solar pico balloons, operational weather radiosondes, volunteer HF SDR listeners, native 0.25° ECMWF IFS & NOAA GFS 300–100 hPa vertical profiles, shear/CAT indicators (NOT FOR NAVIGATION), global model disagreement & live tie-breakers, and India/global open reception blind spots.",
            "license": { "name": "Apache-2.0", "url": "https://www.apache.org/licenses/LICENSE-2.0" },
            "contact": { "name": "Maplore", "url": "https://ambarmesh.com", "email": "hello@maplore.in" }
        },
        "servers": [{ "url": "https://ambarmesh.com", "description": "Production Observatory" }],
        "paths": {
            "/api/v1/status": {
                "get": {
                    "operationId": "getStatus",
                    "summary": "Live global observatory status, scoreboard, and RS41 validation",
                    "responses": { "200": { "description": "JSON observatory status snapshot" } }
                }
            },
            "/api/v1/sky-above": {
                "get": {
                    "operationId": "getSkyAbove",
                    "summary": "What is above a coordinate right now? (5-level winds, shear/CAT proxy, nearby balloons, sondes, & HF RX)",
                    "parameters": [
                        { "name": "lat", "in": "query", "required": true, "schema": { "type": "number", "minimum": -90, "maximum": 90 } },
                        { "name": "lon", "in": "query", "required": true, "schema": { "type": "number", "minimum": -180, "maximum": 180 } },
                        { "name": "radius_km", "in": "query", "required": false, "schema": { "type": "number", "default": 1500, "minimum": 100, "maximum": 5000 } }
                    ],
                    "responses": { "200": { "description": "Unified vertical profile + nearby crafts + reception diagnosis" } }
                }
            },
            "/api/v1/disagreement": {
                "get": {
                    "operationId": "getModelDisagreement",
                    "summary": "Global native 0.25° |ECMWF - GFS| 250 hPa disagreement hotspots & live physical tie-breakers",
                    "parameters": [
                        { "name": "zone", "in": "query", "schema": { "type": "string" } },
                        { "name": "min_diff_kt", "in": "query", "schema": { "type": "number" } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 10, "minimum": 1, "maximum": 30 } }
                    ],
                    "responses": { "200": { "description": "Global disagreement stats, hotspots, and live tie-breakers" } }
                }
            },
            "/api/v1/blindspots": {
                "get": {
                    "operationId": "getReceptionBlindspots",
                    "summary": "India & Monsoon + Global open upper-air SDR reception blind-spot index",
                    "parameters": [
                        { "name": "region", "in": "query", "schema": { "type": "string", "description": "'india', 'global', or sector substring" } }
                    ],
                    "responses": { "200": { "description": "Open reception coverage & listener recruitment targets" } }
                }
            },
            "/api/v1/balloons": {
                "get": {
                    "operationId": "searchBalloons",
                    "summary": "Search live solar pico balloons (defaults to recent <=6h; pass window=24h for full day)",
                    "parameters": [
                        { "name": "query", "in": "query", "schema": { "type": "string" } },
                        { "name": "mission", "in": "query", "schema": { "type": "string" } },
                        { "name": "zone", "in": "query", "schema": { "type": "string" } },
                        { "name": "window", "in": "query", "schema": { "type": "string", "enum": ["1h", "recent", "6h", "24h"] } },
                        { "name": "min_alt_m", "in": "query", "schema": { "type": "number" } },
                        { "name": "min_err_kt", "in": "query", "schema": { "type": "number" } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 10, "minimum": 1, "maximum": 50 } }
                    ],
                    "responses": { "200": { "description": "Filtered balloon list" } }
                }
            },
            "/api/v1/balloons/{callsign}": {
                "get": {
                    "operationId": "getBalloonDetail",
                    "summary": "Detailed telemetry, 48h native 0.25° trajectory endpoint, top RX links, and SQLite history",
                    "parameters": [
                        { "name": "callsign", "in": "path", "required": true, "schema": { "type": "string" } },
                        { "name": "history_limit", "in": "query", "schema": { "type": "integer", "default": 20, "minimum": 1, "maximum": 100 } }
                    ],
                    "responses": { "200": { "description": "Balloon detail + history" } }
                }
            },
            "/api/v1/sondes": {
                "get": {
                    "operationId": "searchRadiosondes",
                    "summary": "Search operational weather radiosondes (defaults to airborne sorted by current altitude)",
                    "parameters": [
                        { "name": "query", "in": "query", "schema": { "type": "string" } },
                        { "name": "zone", "in": "query", "schema": { "type": "string" } },
                        { "name": "manufacturer", "in": "query", "schema": { "type": "string" } },
                        { "name": "phase", "in": "query", "schema": { "type": "string" } },
                        { "name": "include_finished", "in": "query", "schema": { "type": "boolean" } },
                        { "name": "min_alt_m", "in": "query", "schema": { "type": "number" } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 10, "minimum": 1, "maximum": 50 } }
                    ],
                    "responses": { "200": { "description": "Filtered radiosonde list" } }
                }
            },
            "/api/v1/jet": {
                "get": {
                    "operationId": "getJetStreamPoint",
                    "summary": "Native 0.25° ECMWF IFS 250 hPa jet-stream wind vector at any coordinate",
                    "parameters": [
                        { "name": "lat", "in": "query", "required": true, "schema": { "type": "number", "minimum": -90, "maximum": 90 } },
                        { "name": "lon", "in": "query", "required": true, "schema": { "type": "number", "minimum": -180, "maximum": 180 } }
                    ],
                    "responses": { "200": { "description": "Interpolated 250 hPa wind vector with provenance" } }
                }
            },
            "/api/v1/verification": {
                "get": {
                    "operationId": "getWindVerificationHistory",
                    "summary": "Per-craft hourly & regional ECMWF vs. GFS upper-air wind verification history",
                    "parameters": [
                        { "name": "hours", "in": "query", "schema": { "type": "integer", "default": 48, "minimum": 1, "maximum": 168 } },
                        { "name": "zone", "in": "query", "schema": { "type": "string" } },
                        { "name": "sparse_only", "in": "query", "schema": { "type": "boolean" } }
                    ],
                    "responses": { "200": { "description": "Hourly series & regional per-craft corridor verification" } }
                }
            },
            "/api/v1/listeners": {
                "get": {
                    "operationId": "getHfListeners",
                    "summary": "Volunteer wideband HF SDR listening stations decoding stratospheric WSPR signals",
                    "parameters": [
                        { "name": "query", "in": "query", "schema": { "type": "string" } },
                        { "name": "zone", "in": "query", "schema": { "type": "string" } },
                        { "name": "band", "in": "query", "schema": { "type": "string", "enum": ["40m", "30m", "20m", "17m", "15m", "10m"] } },
                        { "name": "min_dist_km", "in": "query", "schema": { "type": "number" } },
                        { "name": "limit", "in": "query", "schema": { "type": "integer", "default": 10, "minimum": 1, "maximum": 50 } }
                    ],
                    "responses": { "200": { "description": "Filtered HF SDR listener stations" } }
                }
            },
            "/api/v1/scorecard": {
                "get": {
                    "operationId": "getCitableScorecard",
                    "summary": "Citable structured ECMWF vs. GFS verification scorecard with RS41 control and caveats",
                    "responses": { "200": { "description": "Citable verification scorecard JSON" } }
                }
            }
        }
    })
}

fn rest_response(
    state: &AppState,
    endpoint: &str,
    headers: &HeaderMap,
    t0: Instant,
    res: Result<Value, (i32, String)>,
) -> Response {
    let ua = headers
        .get(header::USER_AGENT)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("");
    match res {
        Ok(payload) => {
            state.log_call(
                "rest_v1",
                Some(endpoint),
                true,
                t0.elapsed().as_millis(),
                ua,
            );
            (
                StatusCode::OK,
                [
                    (header::CONTENT_TYPE, "application/json; charset=utf-8"),
                    (header::CACHE_CONTROL, "public, max-age=60"),
                ],
                Json(payload),
            )
                .into_response()
        }
        Err((code, msg)) => {
            state.log_call(
                "rest_v1",
                Some(endpoint),
                false,
                t0.elapsed().as_millis(),
                ua,
            );
            let status = if code == -32602 {
                StatusCode::BAD_REQUEST
            } else {
                StatusCode::SERVICE_UNAVAILABLE
            };
            (
                status,
                [(header::CONTENT_TYPE, "application/json; charset=utf-8")],
                Json(json!({ "error": msg, "code": code })),
            )
                .into_response()
        }
    }
}

fn query_to_json(
    params: HashMap<String, String>,
    f64_keys: &[&str],
    u64_keys: &[&str],
    bool_keys: &[&str],
) -> Result<Value, (i32, String)> {
    let mut map = Map::new();
    for (k, v) in params {
        if v.trim().is_empty() {
            continue;
        }
        if f64_keys.contains(&k.as_str()) {
            let n = v
                .parse::<f64>()
                .map_err(|_| (-32602, format!("Query param '{k}' must be a number")))?;
            map.insert(k, json!(n));
        } else if u64_keys.contains(&k.as_str()) {
            let n = v
                .parse::<u64>()
                .map_err(|_| (-32602, format!("Query param '{k}' must be an integer")))?;
            map.insert(k, json!(n));
        } else if bool_keys.contains(&k.as_str()) {
            let b = match v.to_ascii_lowercase().as_str() {
                "true" | "1" | "yes" => true,
                "false" | "0" | "no" => false,
                _ => {
                    return Err((-32602, format!("Query param '{k}' must be true or false")));
                }
            };
            map.insert(k, json!(b));
        } else {
            map.insert(k, Value::String(v));
        }
    }
    Ok(Value::Object(map))
}

async fn api_v1_openapi() -> impl IntoResponse {
    (
        StatusCode::OK,
        [(header::CACHE_CONTROL, "public, max-age=300")],
        Json(openapi_v1_spec()),
    )
}

async fn api_v1_status(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let t0 = Instant::now();
    let res = call_tool(&state, "get_observatory_status", &json!({}));
    rest_response(&state, "status", &headers, t0, res)
}

async fn api_v1_sky_above(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["lat", "lon", "radius_km"], &[], &[])
        .and_then(|args| call_tool(&state, "get_sky_above", &args));
    rest_response(&state, "sky-above", &headers, t0, res)
}

async fn api_v1_disagreement(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["min_diff_kt"], &["limit"], &[])
        .and_then(|args| call_tool(&state, "get_model_disagreement", &args));
    rest_response(&state, "disagreement", &headers, t0, res)
}

async fn api_v1_blindspots(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &[], &[], &[])
        .and_then(|args| call_tool(&state, "get_reception_blindspots", &args));
    rest_response(&state, "blindspots", &headers, t0, res)
}

async fn api_v1_balloons(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["min_alt_m", "min_err_kt"], &["limit"], &[])
        .and_then(|args| call_tool(&state, "search_balloons", &args));
    rest_response(&state, "balloons", &headers, t0, res)
}

async fn api_v1_balloon_detail(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    AxumPath(callsign): AxumPath<String>,
    Query(mut q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    q.insert("callsign".to_string(), callsign);
    let res = query_to_json(q, &[], &["history_limit"], &[])
        .and_then(|args| call_tool(&state, "get_balloon_detail", &args));
    rest_response(&state, "balloon-detail", &headers, t0, res)
}

async fn api_v1_sondes(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["min_alt_m"], &["limit"], &["include_finished"])
        .and_then(|args| call_tool(&state, "search_radiosondes", &args));
    rest_response(&state, "sondes", &headers, t0, res)
}

async fn api_v1_jet(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["lat", "lon"], &[], &[])
        .and_then(|args| call_tool(&state, "get_jet_stream_point", &args));
    rest_response(&state, "jet", &headers, t0, res)
}

async fn api_v1_verification(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &[], &["hours"], &["sparse_only"])
        .and_then(|args| call_tool(&state, "get_wind_verification_history", &args));
    rest_response(&state, "verification", &headers, t0, res)
}

async fn api_v1_listeners(
    State(state): State<Arc<AppState>>,
    headers: HeaderMap,
    Query(q): Query<HashMap<String, String>>,
) -> Response {
    let t0 = Instant::now();
    let res = query_to_json(q, &["min_dist_km"], &["limit"], &[])
        .and_then(|args| call_tool(&state, "get_hf_listeners", &args));
    rest_response(&state, "listeners", &headers, t0, res)
}

async fn api_v1_scorecard(State(state): State<Arc<AppState>>, headers: HeaderMap) -> Response {
    let t0 = Instant::now();
    let snap = state.snapshot();
    let payload = build_scorecard_payload(&snap);
    rest_response(&state, "scorecard", &headers, t0, Ok(payload))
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
                    "instructions": "Welcome to Ambar Mesh — a live global upper-air observatory (10 to 35 km) tracking solar pico balloons, operational weather radiosondes, volunteer HF SDR listeners, native 0.25° ECMWF IFS & NOAA GFS 300–100 hPa vertical profiles, shear/CAT proxies (NOT FOR NAVIGATION), global |ECMWF - GFS| disagreement tie-breakers, and India/global open reception blind spots. ONBOARDING: Call get_observatory_status({}) on greeting, or get_sky_above(lat, lon) when asked what is flying above any place. Always cite generated_utc and ambarmesh.com URLs."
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
        "rest_api_openapi": "https://ambarmesh.com/api/v1/openapi.json",
        "docs": "https://ambarmesh.com/mcp/",
        "message": "Send JSON-RPC 2.0 POST requests to /mcp or GET versioned REST endpoints under /api/v1/"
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
        "generated_utc": snap.status.as_ref().map(|s| s.generated_utc.as_str()),
        "active_balloons": snap.fleet.as_ref().map(|f| f.stats.active_balloons),
        "balloons_24h": snap.fleet.as_ref().map(|f| f.stats.balloons_24h),
        "airborne_soundings": snap.fleet.as_ref().map(|f| f.stats.airborne_soundings),
        "global_sondes_24h": snap.fleet.as_ref().map(|f| f.stats.global_sondes_24h),
        "global_wspr_rx_24h": snap.fleet.as_ref().map(|f| f.stats.global_wspr_rx_24h),
        "native_jet_ready": snap.jet_250_native.is_some(),
        "native_profile_ready": snap.ecmwf_latest.is_some() && snap.gfs_latest.is_some(),
        "disagreement_ready": snap.disagreement.is_some(),
        "blindspots_ready": snap.blindspots.is_some(),
        "archive_obs": snap.status.as_ref().and_then(|s| s.archive.as_ref()).map(|a| a.total_obs),
    }))
}

fn build_router(state: Arc<AppState>) -> Router {
    let cors = CorsLayer::new()
        .allow_origin(Any)
        .allow_methods([Method::GET, Method::POST, Method::DELETE, Method::OPTIONS])
        .allow_headers(Any);

    Router::new()
        // MCP Streamable HTTP endpoints
        .route(
            "/mcp",
            post(handle_mcp_post)
                .get(handle_mcp_get)
                .delete(handle_mcp_delete),
        )
        .route("/mcp/", post(handle_mcp_post).delete(handle_mcp_delete))
        .route("/mcp/server-card", get(handle_server_card))
        // Versioned OpenAPI 3.1 REST API (/api/v1/*) sharing the exact same core
        .route("/api/v1/openapi.json", get(api_v1_openapi))
        .route("/api/v1/status", get(api_v1_status))
        .route("/api/v1/sky-above", get(api_v1_sky_above))
        .route("/api/v1/disagreement", get(api_v1_disagreement))
        .route("/api/v1/blindspots", get(api_v1_blindspots))
        .route("/api/v1/balloons", get(api_v1_balloons))
        .route("/api/v1/balloons/{callsign}", get(api_v1_balloon_detail))
        .route("/api/v1/sondes", get(api_v1_sondes))
        .route("/api/v1/jet", get(api_v1_jet))
        .route("/api/v1/verification", get(api_v1_verification))
        .route("/api/v1/listeners", get(api_v1_listeners))
        .route("/api/v1/scorecard", get(api_v1_scorecard))
        // Health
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
        "ambar-mcp {} listening on http://{} (MCP + OpenAPI REST /api/v1)",
        SERVER_VERSION, args.bind
    );
    if let Err(e) = axum::serve(listener, app).await {
        warn!("ambar-mcp exited: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ambar_core::analysis::{compute_disagreement_report, compute_reception_blindspots};
    use ambar_core::model::{
        ArchiveStats, CorridorErrorSummary, FleetStats, ForecastPoint, HourlyErrorBucket,
        MissionCounts, ModelComparison, ModelScoreboard, UploaderHit, WindSample,
    };
    use ambar_core::native_grib::NativeGridHeader;

    fn mk_step_grid(model: &str, u_by_lvl: [f32; 5]) -> NativeStepGrid {
        let (ny, nx) = (3, 4);
        let cells = ny * nx;
        let t_by_lvl = [-42.0f32, -52.0, -56.0, -58.0, -60.0];
        let gh_by_lvl = [9150u16, 10350, 11800, 13600, 16200];
        let mut u_cm = Vec::with_capacity(5 * cells);
        let mut v_cm = Vec::with_capacity(5 * cells);
        let mut t_c100 = Vec::with_capacity(5 * cells);
        let mut gh_m = Vec::with_capacity(5 * cells);
        for li in 0..5 {
            for _ in 0..cells {
                u_cm.push((u_by_lvl[li] * 100.0) as i16);
                v_cm.push(0);
                t_c100.push((t_by_lvl[li] * 100.0) as i16);
                gh_m.push(gh_by_lvl[li]);
            }
        }
        NativeStepGrid {
            header: NativeGridHeader {
                model: model.into(),
                cycle_utc: "2026-12-26T00:00:00Z".into(),
                valid_ts: 1_798_120_800,
                valid_utc: "2026-12-26T06:00:00Z".into(),
                grid_spacing_deg: 0.25,
                lat0: 90.0,
                dlat: -90.0,
                lon0: -180.0,
                dlon: 90.0,
                ny,
                nx,
                levels_hpa: vec![300, 250, 200, 150, 100],
            },
            u_cm,
            v_cm,
            t_c100,
            gh_m,
        }
    }

    fn sample_state_with_tracks(dir: &Path) -> AppState {
        let _ = fs::create_dir_all(dir.join("tracks"));
        let track = BalloonTrackFile {
            id: "SP2ROC-41".into(),
            callsign: "SP2ROC-41".into(),
            source: "sondehub".into(),
            modulation: "WSPR".into(),
            alt_source: "telemetry".into(),
            generated_utc: "2026-12-26T06:00:00Z".into(),
            points: vec![],
            forecast_48h: vec![ForecastPoint {
                ts: 1_798_300_000,
                iso: "2026-12-28T06:00:00Z".into(),
                lat: 24.1,
                lon: 95.4,
                wind_kt: 72.0,
                heading_deg: 88.0,
            }],
            forecast_source: Some("ecmwf_ifs_0p25_grib2".into()),
            forecast_grid_spacing_deg: Some(0.25),
            top_rx_links: vec![UploaderHit {
                callsign: "OE9GHV".into(),
                lat: Some(47.4),
                lon: Some(9.7),
                snr: Some(-18.0),
                freq_mhz: Some(14.097),
                dist_km: Some(6120.0),
            }],
        };
        fs::write(
            dir.join("tracks/SP2ROC-41.json"),
            serde_json::to_vec(&track).unwrap(),
        )
        .unwrap();

        let balloon_recent = BalloonSummary {
            id: "SP2ROC-41".into(),
            slug: "SP2ROC-41".into(),
            callsign: "SP2ROC-41".into(),
            source: "sondehub".into(),
            modulation: "WSPR".into(),
            alt_source: "telemetry".into(),
            hardware_type: Some("ZachTek".into()),
            software_name: None,
            detail: None,
            comment: None,
            locator: "ML88".into(),
            lat: 22.5,
            lon: 78.2,
            alt_m: 12_400.0,
            pressure_hpa: 182.0,
            temp_c: Some(-35.0),
            batt_v: Some(3.8),
            sats: Some(8),
            power_dbm: Some(10),
            obs_kt: Some(64.0),
            obs_deg: Some(90.0),
            obs_uncertainty_kt: Some(1.3),
            obs_baseline_min: Some(150.0),
            days_aloft: Some(32),
            est_laps: Some(1.4),
            launch_date: None,
            dist_24h_km: 1820.0,
            fix_count: 40,
            rx_count: 12,
            max_rx_km: Some(6120.0),
            snr: Some(-18.0),
            frequency_mhz: Some(14.097),
            uploaders: track.top_rx_links.clone(),
            top_rx_links: track.top_rx_links.clone(),
            last_seen_ts: 1_798_120_000,
            last_seen_iso: "2026-12-26T05:55:00Z".into(),
            age_min: 5,
            activity_status: "live_1h".into(),
            zone: "India".into(),
            sparse_corridor: true,
            missions: vec![
                "circumnavigator".into(),
                "stratospheric_float".into(),
                "model_divergence".into(),
                "data_sparse".into(),
            ],
            models: ModelComparison {
                ecmwf: Some(WindSample {
                    speed_kt: 62.0,
                    dir_from_deg: 270.0,
                    heading_to_deg: 90.0,
                    temp_c: Some(-52.0),
                    pressure_hpa: 182.0,
                    source: Some("ecmwf_ifs_0p25_grib2".into()),
                    grid_spacing_deg: Some(0.25),
                    cycle_utc: Some("2026-12-26T00:00:00Z".into()),
                    path_averaged: Some(true),
                }),
                gfs: Some(WindSample {
                    speed_kt: 44.0,
                    dir_from_deg: 270.0,
                    heading_to_deg: 90.0,
                    temp_c: Some(-52.0),
                    pressure_hpa: 182.0,
                    source: Some("noaa_gfs_0p25_grib2".into()),
                    grid_spacing_deg: Some(0.25),
                    cycle_utc: Some("2026-12-26T00:00:00Z".into()),
                    path_averaged: Some(true),
                }),
                err_ecmwf_vec_kt: Some(18.4),
                err_ecmwf_spd_kt: Some(2.0),
                err_ecmwf_deg: Some(2.0),
                err_gfs_vec_kt: Some(26.1),
                err_gfs_spd_kt: Some(20.0),
                err_gfs_deg: Some(3.0),
            },
            track_file: "data/tracks/SP2ROC-41.json".into(),
            trail: vec![[77.0, 22.0], [78.2, 22.5]],
        };

        let mut balloon_stale = balloon_recent.clone();
        balloon_stale.id = "OLD-12".into();
        balloon_stale.callsign = "OLD-12".into();
        balloon_stale.age_min = 600;
        balloon_stale.activity_status = "last_24h".into();
        balloon_stale.models.err_ecmwf_vec_kt = Some(6.0);

        let sonde_air = SondeSummary {
            id: "SONDE-V1234567".into(),
            serial: "V1234567".into(),
            manufacturer: "Vaisala".into(),
            sonde_type: "RS41-SG".into(),
            board_hw: None,
            fw_version: None,
            phase: "burst_float".into(),
            airborne: true,
            locator: "ML88".into(),
            lat: 28.6,
            lon: 77.2,
            alt_m: 14_200.0,
            max_alt_m: 14_200.0,
            vel_v_ms: Some(0.2),
            temp_c: Some(-55.0),
            humidity_pct: Some(12.0),
            pressure_hpa: Some(140.0),
            obs_kt: Some(68.0),
            obs_deg: Some(85.0),
            wind_lat: Some(28.5),
            wind_lon: Some(77.1),
            wind_alt_m: Some(11_500.0),
            wind_pressure_hpa: Some(210.0),
            wind_ts: Some(1_798_119_000),
            wind_zone: Some("India".into()),
            wind_sparse_corridor: Some(true),
            sats: Some(10),
            batt_v: Some(2.9),
            frequency_mhz: Some(403.0),
            snr: Some(15.0),
            datetime: "2026-12-26T05:50:00Z".into(),
            ts: 1_798_120_000,
            age_min: 10,
            uploader: "VU2TEST".into(),
            uploader_antenna: None,
            software_name: None,
            uploaders: vec![],
            zone: "India".into(),
            sparse_corridor: true,
            models: ModelComparison::default(),
            fix_count: 15,
            profile: vec![],
        };

        let mut sonde_landed = sonde_air.clone();
        sonde_landed.id = "SONDE-V9999999".into();
        sonde_landed.serial = "V9999999".into();
        sonde_landed.phase = "landed".into();
        sonde_landed.airborne = false;
        sonde_landed.alt_m = 300.0;
        sonde_landed.max_alt_m = 33_000.0;

        let native_jet = NativeJet250Grid {
            header: NativeGridHeader {
                model: "ecmwf_ifs_0p25_grib2".into(),
                cycle_utc: "2026-12-26T00:00:00Z".into(),
                valid_ts: 1_798_120_800,
                valid_utc: "2026-12-26T06:00:00Z".into(),
                grid_spacing_deg: 0.25,
                lat0: 90.0,
                dlat: -90.0,
                lon0: -180.0,
                dlon: 180.0,
                ny: 3,
                nx: 2,
                levels_hpa: vec![250],
            },
            speed_kt_max: 140.0,
            u_cm: vec![1000, 1000, 2000, 2000, 1000, 1000],
            v_cm: vec![0, 0, 0, 0, 0, 0],
        };

        let ec_step = mk_step_grid("ecmwf_ifs_0p25_grib2", [20.0, 48.0, 45.0, 35.0, 20.0]);
        let gfs_step = mk_step_grid("noaa_gfs_0p25_grib2", [20.0, 36.0, 44.0, 34.0, 20.0]);
        let balloons_vec = vec![balloon_recent, balloon_stale];
        let sondes_vec = vec![sonde_air, sonde_landed];
        let rx_vec = vec![RxStation {
            id: "RX-OE9GHV".into(),
            callsign: "OE9GHV".into(),
            loc: "JN47".into(),
            lat: 47.4,
            lon: 9.7,
            spots_24h: 4200,
            uniq_tx_24h: 85,
            max_dist_km: 18_400,
            bands: vec![14, 21, 28],
            receiver_sw: Some("wsprdaemon".into()),
            last_seen_iso: "2026-12-26T05:59:00Z".into(),
            zone: "Europe / Mediterranean".into(),
            sparse_corridor: false,
        }];
        let dis = compute_disagreement_report(
            "2026-12-26T06:00:00Z",
            &ec_step,
            &gfs_step,
            &balloons_vec,
            &sondes_vec,
        );
        let bs = compute_reception_blindspots(
            "2026-12-26T06:00:00Z",
            &rx_vec,
            &sondes_vec,
            &balloons_vec,
        );

        let cache = SnapshotCache {
            status_mtime: Some(SystemTime::now()),
            status: Some(StatusReport {
                generated_utc: "2026-12-26T06:00:00Z".into(),
                ingest_ms: 4200,
                rss_kb: Some(120_000),
                wspr_latest_utc: Some("2026-12-26T05:58:00Z".into()),
                wspr_spots_24h: 6_000_000,
                sondehub_amateur_raw: 60,
                sondehub_sondes_raw: 400,
                openmeteo_cache_hits: 20,
                openmeteo_requests: 0,
                ecmwf_cycle_utc: Some("2026-12-26T00:00:00Z".into()),
                gfs_cycle_utc: Some("2026-12-26T00:00:00Z".into()),
                wind_grid_spacing_deg: Some(0.25),
                jet_grid_valid_utc: Some("2026-12-26T06:00:00Z".into()),
                scoreboard: ModelScoreboard {
                    samples: 25,
                    unique_crafts: 25,
                    outliers_excluded: 0,
                    ecmwf_mae_kt: Some(6.2),
                    ecmwf_rmse_kt: Some(8.4),
                    ecmwf_ci95_kt: Some(1.4),
                    gfs_mae_kt: Some(6.8),
                    gfs_rmse_kt: Some(9.1),
                    gfs_ci95_kt: Some(1.6),
                    better_model: "tie_within_uncertainty".into(),
                    high_error_gt15kt: 2,
                    ..Default::default()
                },
                archive: Some(ArchiveStats {
                    total_obs: 1200,
                    actual_span_hours: 12.5,
                    span_label: "12.5h archive".into(),
                    ..Default::default()
                }),
                warnings: vec![],
            }),
            fleet: Some(FleetSnapshot {
                schema_version: 3,
                generated_utc: "2026-12-26T06:00:00Z".into(),
                stats: FleetStats {
                    active_balloons: 1,
                    active_1h_balloons: 1,
                    active_6h_balloons: 1,
                    balloons_24h: 2,
                    sondehub_balloons: 2,
                    wspr_only_balloons: 0,
                    global_sondes_24h: 2,
                    airborne_soundings: 1,
                    finished_soundings: 1,
                    global_wspr_rx_24h: 1,
                    wspr_spots_24h: 6_000_000,
                    missions: MissionCounts::default(),
                    scoreboard: ModelScoreboard::default(),
                },
                balloons: balloons_vec,
                sondes: sondes_vec,
            }),
            rx_stations: rx_vec,
            jet_250_native: Some(native_jet),
            ecmwf_latest: Some(ec_step),
            gfs_latest: Some(gfs_step),
            jet_250_visual: None,
            timeseries: Some(TimeSeriesSnapshot {
                schema_version: 2,
                generated_utc: "2026-12-26T06:00:00Z".into(),
                actual_span_hours: 12.5,
                actual_span_days: 0.52,
                span_label: "12.5h archive".into(),
                outliers_excluded_total: 1,
                methodology_revision_note: Some("v0.4".into()),
                archive: ArchiveStats::default(),
                hourly_7d: vec![HourlyErrorBucket {
                    ts: 1_798_120_800,
                    iso: "2026-12-26T06:00:00Z".into(),
                    n_obs: 30,
                    unique_crafts: 15,
                    outliers_excluded: 0,
                    ecmwf_mae_kt: Some(6.2),
                    ecmwf_rmse_kt: Some(8.1),
                    ecmwf_ci95_kt: Some(1.4),
                    gfs_mae_kt: Some(6.8),
                    gfs_rmse_kt: Some(8.9),
                    gfs_ci95_kt: Some(1.5),
                    ecmwf_bias_kt: Some(-0.4),
                    gfs_bias_kt: Some(0.3),
                    high_err_pct: 6.7,
                }],
                ticks_24h: vec![],
                corridors_7d: vec![CorridorErrorSummary {
                    zone: "India".into(),
                    sparse: true,
                    n_obs: 12,
                    crafts: 5,
                    outliers_excluded: 0,
                    ecmwf_mae_kt: Some(5.4),
                    ecmwf_ci95_kt: Some(1.2),
                    gfs_mae_kt: Some(6.1),
                    gfs_ci95_kt: Some(1.4),
                    better_model: "tie_within_uncertainty".into(),
                    max_err_kt: Some(10.2),
                }],
            }),
            disagreement: dis,
            blindspots: Some(bs),
        };

        AppState {
            data_dir: dir.to_path_buf(),
            archive_dir: PathBuf::from("/nonexistent"),
            log_file: None,
            cache: RwLock::new(Arc::new(cache)),
        }
    }

    #[test]
    fn part3_all_five_broken_mcp_bugs_are_fixed() {
        let dir = std::env::temp_dir().join(format!("ambar_mcp_test_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = sample_state_with_tracks(&dir);

        let r1 = call_tool(&st, "search_balloons", &json!({"min_err_kt": 15})).unwrap();
        assert_eq!(r1["total_matches"], 1);
        assert_eq!(r1["balloons"][0]["err_ecmwf_vec_kt"], 18.4);

        let r2 = call_tool(
            &st,
            "search_balloons",
            &json!({"mission": "circumnavigators"}),
        )
        .unwrap();
        assert_eq!(r2["total_matches"], 1);

        let r3a = call_tool(&st, "search_radiosondes", &json!({"phase": "burst"})).unwrap();
        let r3b = call_tool(&st, "search_radiosondes", &json!({"phase": "floating"})).unwrap();
        assert_eq!(r3a["total_matches"], 1);
        assert_eq!(r3b["total_matches"], 1);

        let r4 = call_tool(&st, "get_balloon_detail", &json!({"callsign": "SP2ROC-41"})).unwrap();
        assert!(r4["advect_48h_endpoint"].is_object());
        assert_eq!(r4["advect_48h_endpoint"]["lat"], 24.1);
        assert_eq!(r4["forecast_grid_spacing_deg"], 0.25);
        assert_eq!(r4["top_rx_links"].as_array().unwrap().len(), 1);
        assert_eq!(r4["top_rx_links"][0]["callsign"], "OE9GHV");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn part5_sky_above_disagreement_blindspots_and_openapi_work() {
        let dir = std::env::temp_dir().join(format!("ambar_mcp_p5_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = sample_state_with_tracks(&dir);

        // 1. get_sky_above(New Delhi) -> India region + 5-level vertical profile + CAT disclaimer + OpenNISAR cross-link
        let sky = call_tool(&st, "get_sky_above", &json!({"lat": 28.61, "lon": 77.21})).unwrap();
        assert_eq!(sky["region"], "India");
        assert_eq!(
            sky["vertical_profile_300_to_100_hpa"]["levels"]
                .as_array()
                .unwrap()
                .len(),
            5
        );
        assert!(sky["disclaimer"]
            .as_str()
            .unwrap()
            .contains("NOT FOR NAVIGATION"));
        assert!(sky["cross_layer_links"]["space_sar_layer"]
            .as_str()
            .unwrap()
            .contains("opennisar.org"));
        assert!(sky["nearby_balloons_count"].as_u64().unwrap() >= 1);

        // 2. get_model_disagreement -> global stats + tie-breaker settled for ECMWF
        let dis = call_tool(&st, "get_model_disagreement", &json!({})).unwrap();
        assert!(dis["global_summary"]["max_diff_kt"].as_f64().unwrap() > 20.0);
        assert_eq!(dis["tie_breaker_counts"]["ecmwf_wins"], 2);

        // 3. get_reception_blindspots(region="india") -> 7 monsoon sectors
        let bs = call_tool(&st, "get_reception_blindspots", &json!({"region": "india"})).unwrap();
        assert_eq!(bs["india_monsoon_sectors"].as_array().unwrap().len(), 7);

        // 4. OpenAPI 3.1 spec + citable scorecard
        let spec = openapi_v1_spec();
        assert_eq!(spec["openapi"], "3.1.0");
        assert!(spec["paths"].get("/api/v1/sky-above").is_some());
        assert!(spec["paths"].get("/api/v1/disagreement").is_some());
        assert!(spec["paths"].get("/api/v1/blindspots").is_some());
        assert!(spec["paths"].get("/api/v1/scorecard").is_some());
        let sc = build_scorecard_payload(&st.snapshot());
        assert_eq!(sc["publication_status"], "preliminary_building_to_30d");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn part4_mcp_defaults_to_recent_balloons_and_airborne_sondes() {
        let dir = std::env::temp_dir().join(format!("ambar_mcp_p4_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = sample_state_with_tracks(&dir);

        let recent = call_tool(&st, "search_balloons", &json!({})).unwrap();
        assert_eq!(recent["total_matches"], 1);
        assert_eq!(recent["total_24h_count"], 2);
        let full24 = call_tool(&st, "search_balloons", &json!({"window": "24h"})).unwrap();
        assert_eq!(full24["total_matches"], 2);

        let air = call_tool(&st, "search_radiosondes", &json!({})).unwrap();
        assert_eq!(air["total_matches"], 1);
        assert_eq!(air["airborne_count"], 1);
        assert_eq!(air["finished_count"], 1);
        assert_eq!(air["sondes"][0]["serial"], "V1234567");

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn part1_2_native_jet_returns_provenance_and_refuses_silent_fallback() {
        let dir = std::env::temp_dir().join(format!("ambar_mcp_jet_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = sample_state_with_tracks(&dir);

        let res = call_tool(
            &st,
            "get_jet_stream_point",
            &json!({"lat": 0.0, "lon": 0.0}),
        )
        .unwrap();
        assert_eq!(res["u_ms"], 20.0);
        assert_eq!(res["v_ms"], 0.0);
        assert_eq!(res["grid_spacing_deg"], 0.25);

        let empty = SnapshotCache {
            status_mtime: Some(SystemTime::now()),
            ..Default::default()
        };
        *st.cache.write().unwrap() = Arc::new(empty);
        let err = call_tool(
            &st,
            "get_jet_stream_point",
            &json!({"lat": 0.0, "lon": 0.0}),
        )
        .unwrap_err();
        assert_eq!(err.0, -32603);
        assert!(err.1.contains("refusing silent fallback"));

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_tools_are_read_only_and_listed() {
        let tools = tool_definitions();
        let arr = tools.as_array().unwrap();
        assert_eq!(arr.len(), 10);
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
    fn hf_listeners_matches_band_label_against_mhz_integers() {
        let dir = std::env::temp_dir().join(format!("ambar_mcp_hf_{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        let st = sample_state_with_tracks(&dir);
        let res = call_tool(&st, "get_hf_listeners", &json!({"band": "20m"})).unwrap();
        assert_eq!(res["total_matches"], 1);
        assert_eq!(
            res["listeners"][0]["bands_labels"],
            json!(["20m", "15m", "10m"])
        );
        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn integration_all_advertised_starter_prompts_on_real_ingest_output() {
        let Ok(data_dir_str) = std::env::var("AMBAR_TEST_DATA_DIR") else {
            return;
        };
        let archive_dir_str =
            std::env::var("AMBAR_TEST_ARCHIVE_DIR").unwrap_or_else(|_| data_dir_str.clone());
        let st = AppState::new(
            PathBuf::from(data_dir_str),
            PathBuf::from(archive_dir_str),
            None,
        );

        let p1 = call_tool(&st, "get_observatory_status", &json!({})).unwrap();
        assert_eq!(p1["wind_model_grid_spacing_deg"], 0.25);

        let p2 = call_tool(
            &st,
            "search_balloons",
            &json!({"min_err_kt": 5, "window": "24h"}),
        )
        .unwrap();
        assert!(p2["total_matches"].as_u64().unwrap() > 0);

        let p3 = call_tool(
            &st,
            "get_jet_stream_point",
            &json!({"lat": 28.61, "lon": 77.21}),
        )
        .unwrap();
        assert_eq!(p3["grid_spacing_deg"], 0.25);

        let p4 = call_tool(
            &st,
            "get_wind_verification_history",
            &json!({"hours": 72, "sparse_only": true}),
        )
        .unwrap();
        assert!(!p4["corridors_7d"].as_array().unwrap().is_empty());

        let p5 = call_tool(&st, "get_hf_listeners", &json!({"band": "20m"})).unwrap();
        assert!(p5["total_matches"].as_u64().unwrap() > 0);

        // Part 5 live checks: get_sky_above, get_model_disagreement, get_reception_blindspots
        let p6 = call_tool(&st, "get_sky_above", &json!({"lat": 28.61, "lon": 77.21})).unwrap();
        assert_eq!(p6["region"], "India");
        assert_eq!(
            p6["vertical_profile_300_to_100_hpa"]["levels"]
                .as_array()
                .unwrap()
                .len(),
            5
        );

        let p7 = call_tool(&st, "get_model_disagreement", &json!({})).unwrap();
        assert!(!p7["hotspots"].as_array().unwrap().is_empty());

        let p8 = call_tool(&st, "get_reception_blindspots", &json!({"region": "india"})).unwrap();
        assert_eq!(p8["india_monsoon_sectors"].as_array().unwrap().len(), 7);
    }
}
