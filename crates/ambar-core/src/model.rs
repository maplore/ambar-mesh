use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindSample {
    pub speed_kt: f64,
    pub dir_from_deg: f64,
    pub heading_to_deg: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    pub pressure_hpa: f64,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelComparison {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf: Option<WindSample>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs: Option<WindSample>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_vec_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_spd_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_gfs_vec_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_gfs_spd_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_gfs_deg: Option<f64>,
}

/// Ground station currently receiving a balloon or radiosonde.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploaderHit {
    pub callsign: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub freq_mhz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub dist_km: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPoint {
    pub ts: i64,
    pub iso: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub err_gfs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rx_count: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ForecastPoint {
    pub ts: i64,
    pub iso: String,
    pub lat: f64,
    pub lon: f64,
    pub wind_kt: f64,
    pub heading_deg: f64,
}

/// Compact vertical sounding level for a weather radiosonde (0 -> 35 km).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SoundingLevel {
    pub alt_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_hpa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_deg: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalloonSummary {
    pub id: String,
    pub slug: String,
    pub callsign: String,
    pub source: String, // "sondehub" | "wspr_live"
    pub modulation: String,
    pub alt_source: String, // "telemetry" | "estimated_float"
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hardware_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub software_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub locator: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub pressure_hpa: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batt_v: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sats: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub power_dbm: Option<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub days_aloft: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub est_laps: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub launch_date: Option<String>,
    pub dist_24h_km: f64,
    pub fix_count: usize,
    pub rx_count: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_rx_km: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency_mhz: Option<f64>,
    pub uploaders: Vec<UploaderHit>,
    pub last_seen_ts: i64,
    pub last_seen_iso: String,
    pub age_min: i64,
    pub zone: String,
    pub sparse_corridor: bool,
    pub missions: Vec<String>, // "circumnavigator", "jet_core", "model_divergence", "data_sparse"
    pub models: ModelComparison,
    pub track_file: String,
    pub trail: Vec<[f64; 2]>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BalloonTrackFile {
    pub id: String,
    pub callsign: String,
    pub source: String,
    pub modulation: String,
    pub alt_source: String,
    pub generated_utc: String,
    pub points: Vec<TrackPoint>,
    pub forecast_48h: Vec<ForecastPoint>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SondeSummary {
    pub id: String,
    pub serial: String,
    pub manufacturer: String,
    pub sonde_type: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub board_hw: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub fw_version: Option<String>,
    pub phase: String, // "ascending" | "burst_float" | "descending" | "landed"
    pub locator: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub max_alt_m: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub vel_v_ms: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub humidity_pct: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pressure_hpa: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_alt_m: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wind_ts: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sats: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub batt_v: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub frequency_mhz: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    pub datetime: String,
    pub ts: i64,
    pub age_min: i64,
    pub uploader: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uploader_antenna: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub software_name: Option<String>,
    pub uploaders: Vec<UploaderHit>,
    pub zone: String,
    pub sparse_corridor: bool,
    pub models: ModelComparison,
    pub fix_count: usize,
    pub profile: Vec<SoundingLevel>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RxStation {
    pub id: String,
    pub callsign: String,
    pub loc: String,
    pub lat: f64,
    pub lon: f64,
    pub spots_24h: u64,
    pub uniq_tx_24h: u32,
    pub max_dist_km: u32,
    pub bands: Vec<i16>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub receiver_sw: Option<String>,
    pub last_seen_iso: String,
    pub zone: String,
    pub sparse_corridor: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JetGrid {
    pub generated_utc: String,
    pub valid_utc: String,
    pub model: String,
    pub level_hpa: u16,
    pub lat0: f64,
    pub lon0: f64,
    pub dlat: f64,
    pub dlon: f64,
    pub ny: usize,
    pub nx: usize,
    pub speed_kt_max: f32,
    pub u: Vec<f32>,
    pub v: Vec<f32>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ModelScoreboard {
    pub samples: usize,
    pub ecmwf_mae_kt: Option<f64>,
    pub ecmwf_rmse_kt: Option<f64>,
    pub gfs_mae_kt: Option<f64>,
    pub gfs_rmse_kt: Option<f64>,
    pub high_error_gt15kt: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MissionCounts {
    pub all_nodes: usize,
    pub circumnavigators: usize,
    pub model_divergence: usize,
    pub data_sparse: usize,
    pub active_soundings: usize,
    pub rx_mesh: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetStats {
    pub active_balloons: usize,
    pub sondehub_balloons: usize,
    pub wspr_only_balloons: usize,
    pub global_sondes_24h: usize,
    pub global_wspr_rx_24h: usize,
    pub wspr_spots_24h: u64,
    pub missions: MissionCounts,
    pub scoreboard: ModelScoreboard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetSnapshot {
    pub schema_version: u8,
    pub generated_utc: String,
    pub stats: FleetStats,
    pub balloons: Vec<BalloonSummary>,
    pub sondes: Vec<SondeSummary>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusReport {
    pub generated_utc: String,
    pub ingest_ms: u64,
    pub rss_kb: Option<u64>,
    pub wspr_latest_utc: Option<String>,
    pub wspr_spots_24h: u64,
    pub sondehub_amateur_raw: usize,
    pub sondehub_sondes_raw: usize,
    pub openmeteo_cache_hits: usize,
    pub openmeteo_requests: usize,
    pub jet_grid_valid_utc: Option<String>,
    pub scoreboard: ModelScoreboard,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub archive: Option<ArchiveStats>,
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ArchiveStats {
    pub db_bytes: u64,
    pub total_obs: u64,
    pub float_obs: u64,
    pub sonde_obs: u64,
    pub verified_err_obs: u64,
    pub unique_crafts: u64,
    pub benchmark_ticks: u64,
    pub jet_snapshots: u64,
    pub daily_files: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub first_obs_iso: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub latest_obs_iso: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HourlyErrorBucket {
    pub ts: i64,
    pub iso: String,
    pub n_obs: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_bias_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_bias_kt: Option<f64>,
    pub high_err_pct: f64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BenchmarkTickPoint {
    pub ts: i64,
    pub iso: String,
    pub active_balloons: usize,
    pub global_sondes_24h: usize,
    pub global_rx_24h: usize,
    pub samples: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    pub high_error_gt15kt: usize,
    pub ingest_ms: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CorridorErrorSummary {
    pub zone: String,
    pub sparse: bool,
    pub n_obs: usize,
    pub crafts: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub max_err_kt: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSeriesSnapshot {
    pub schema_version: u8,
    pub generated_utc: String,
    pub archive: ArchiveStats,
    pub hourly_7d: Vec<HourlyErrorBucket>,
    pub ticks_24h: Vec<BenchmarkTickPoint>,
    pub corridors_7d: Vec<CorridorErrorSummary>,
}
