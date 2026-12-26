use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct WindSample {
    pub speed_kt: f64,
    pub dir_from_deg: f64,
    pub heading_to_deg: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    pub pressure_hpa: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_spacing_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub path_averaged: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelComparison {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf: Option<WindSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs: Option<WindSample>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_vec_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_spd_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_gfs_vec_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_gfs_spd_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_gfs_deg: Option<f64>,
}

/// Ground station currently receiving a balloon or radiosonde.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct UploaderHit {
    pub callsign: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub lon: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub freq_mhz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dist_km: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TrackPoint {
    pub ts: i64,
    pub iso: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_uncertainty_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_baseline_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_from_ts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_from_lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_from_lon: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pos_precision_km: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_ecmwf_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err_gfs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rx_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_hpa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hardware_type: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment: Option<String>,
    pub locator: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub pressure_hpa: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batt_v: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub power_dbm: Option<i16>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_uncertainty_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_baseline_min: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub days_aloft: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub est_laps: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub launch_date: Option<String>,
    pub dist_24h_km: f64,
    pub fix_count: usize,
    pub rx_count: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_rx_km: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_mhz: Option<f64>,
    #[serde(default)]
    pub uploaders: Vec<UploaderHit>,
    #[serde(default)]
    pub top_rx_links: Vec<UploaderHit>,
    pub last_seen_ts: i64,
    pub last_seen_iso: String,
    pub age_min: i64,
    #[serde(default = "default_activity_status")]
    pub activity_status: String, // "live_1h" | "recent_6h" | "last_24h"
    pub zone: String,
    pub sparse_corridor: bool,
    pub missions: Vec<String>,
    pub models: ModelComparison,
    pub track_file: String,
    pub trail: Vec<[f64; 2]>,
}

fn default_activity_status() -> String {
    "last_24h".to_string()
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub forecast_grid_spacing_deg: Option<f64>,
    #[serde(default)]
    pub top_rx_links: Vec<UploaderHit>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SondeSummary {
    pub id: String,
    pub serial: String,
    pub manufacturer: String,
    pub sonde_type: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub board_hw: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fw_version: Option<String>,
    pub phase: String, // "ascending" | "descending" | "burst_float" | "airborne" | "landed" | "surface"
    #[serde(default)]
    pub airborne: bool,
    pub locator: String,
    pub lat: f64,
    pub lon: f64,
    pub alt_m: f64,
    pub max_alt_m: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vel_v_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub temp_c: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub humidity_pct: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pressure_hpa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub obs_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_lat: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_lon: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_alt_m: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_pressure_hpa: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_ts: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_zone: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_sparse_corridor: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sats: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub batt_v: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub frequency_mhz: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snr: Option<f64>,
    pub datetime: String,
    pub ts: i64,
    pub age_min: i64,
    pub uploader: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub uploader_antenna: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub software_name: Option<String>,
    #[serde(default)]
    pub uploaders: Vec<UploaderHit>,
    pub zone: String,
    pub sparse_corridor: bool,
    pub models: ModelComparison,
    pub fix_count: usize,
    #[serde(default)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub receiver_sw: Option<String>,
    pub last_seen_iso: String,
    pub zone: String,
    pub sparse_corridor: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JetGrid {
    pub generated_utc: String,
    pub valid_utc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cycle_utc: Option<String>,
    pub model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub grid_spacing_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub purpose: Option<String>,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Rs41ValidationSummary {
    pub n_sondes: usize,
    pub outliers_excluded: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model_diff_mae_kt: Option<f64>,
    pub better_model: String,
    pub published_reference_note: String,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ModelScoreboard {
    pub samples: usize,
    #[serde(default)]
    pub unique_crafts: usize,
    #[serde(default)]
    pub outliers_excluded: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_p50_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_p90_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_p50_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_p90_kt: Option<f64>,
    #[serde(default = "default_better_model")]
    pub better_model: String,
    pub high_error_gt15kt: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rs41_validation: Option<Rs41ValidationSummary>,
}

fn default_better_model() -> String {
    "insufficient_data".to_string()
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct MissionCounts {
    pub all_nodes: usize,
    pub circumnavigators: usize,
    #[serde(default)]
    pub stratospheric_floats: usize,
    pub model_divergence: usize,
    pub data_sparse: usize,
    pub active_soundings: usize,
    #[serde(default)]
    pub airborne_soundings: usize,
    #[serde(default)]
    pub finished_soundings: usize,
    pub rx_mesh: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetStats {
    pub active_balloons: usize,
    #[serde(default)]
    pub active_1h_balloons: usize,
    #[serde(default)]
    pub active_6h_balloons: usize,
    #[serde(default)]
    pub balloons_24h: usize,
    pub sondehub_balloons: usize,
    pub wspr_only_balloons: usize,
    pub global_sondes_24h: usize,
    #[serde(default)]
    pub airborne_soundings: usize,
    #[serde(default)]
    pub finished_soundings: usize,
    pub global_wspr_rx_24h: usize,
    pub wspr_spots_24h: u64,
    pub missions: MissionCounts,
    pub scoreboard: ModelScoreboard,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FleetSnapshot {
    pub schema_version: u32,
    pub generated_utc: String,
    pub stats: FleetStats,
    pub balloons: Vec<BalloonSummary>,
    pub sondes: Vec<SondeSummary>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct ArchiveStats {
    pub db_bytes: u64,
    pub total_obs: u64,
    pub float_obs: u64,
    pub sonde_obs: u64,
    pub verified_err_obs: u64,
    #[serde(default)]
    pub outliers_excluded: u64,
    pub unique_crafts: u64,
    pub benchmark_ticks: u64,
    pub jet_snapshots: u64,
    pub daily_files: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub first_obs_iso: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub latest_obs_iso: Option<String>,
    #[serde(default)]
    pub actual_span_hours: f64,
    #[serde(default)]
    pub span_label: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HourlyErrorBucket {
    pub ts: i64,
    pub iso: String,
    pub n_obs: usize,
    #[serde(default)]
    pub unique_crafts: usize,
    #[serde(default)]
    pub outliers_excluded: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_rmse_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_bias_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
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
    #[serde(default)]
    pub outliers_excluded: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_ci95_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_mae_kt: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_ci95_kt: Option<f64>,
    #[serde(default = "default_better_model")]
    pub better_model: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_err_kt: Option<f64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TimeSeriesSnapshot {
    #[serde(default = "default_ts_schema")]
    pub schema_version: u32,
    pub generated_utc: String,
    #[serde(default)]
    pub actual_span_hours: f64,
    #[serde(default)]
    pub actual_span_days: f64,
    #[serde(default)]
    pub span_label: String,
    #[serde(default)]
    pub outliers_excluded_total: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub methodology_revision_note: Option<String>,
    pub archive: ArchiveStats,
    pub hourly_7d: Vec<HourlyErrorBucket>,
    #[serde(default)]
    pub ticks_24h: Vec<BenchmarkTickPoint>,
    pub corridors_7d: Vec<CorridorErrorSummary>,
}

fn default_ts_schema() -> u32 {
    2
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StatusReport {
    pub generated_utc: String,
    pub ingest_ms: u64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rss_kb: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wspr_latest_utc: Option<String>,
    pub wspr_spots_24h: u64,
    pub sondehub_amateur_raw: usize,
    pub sondehub_sondes_raw: usize,
    pub openmeteo_cache_hits: usize,
    pub openmeteo_requests: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ecmwf_cycle_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gfs_cycle_utc: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wind_grid_spacing_deg: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub jet_grid_valid_utc: Option<String>,
    pub scoreboard: ModelScoreboard,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive: Option<ArchiveStats>,
    pub warnings: Vec<String>,
}
