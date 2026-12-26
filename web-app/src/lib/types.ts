export type OmMode = "SIG" | "RO" | "OMRO";
export type ViewTab = "SECTOR" | "RF" | "ARCHIVE";

export interface ModelWind {
  speed_kt: number;
  dir_from_deg: number;
  heading_to_deg: number;
  temp_c?: number;
  pressure_hpa: number;
  source?: string;
  grid_spacing_deg?: number;
  cycle_utc?: string;
  path_averaged?: boolean;
}

export interface CraftModels {
  ecmwf?: ModelWind;
  gfs?: ModelWind;
  err_ecmwf_vec_kt?: number;
  err_ecmwf_spd_kt?: number;
  err_ecmwf_deg?: number;
  err_gfs_vec_kt?: number;
  err_gfs_spd_kt?: number;
  err_gfs_deg?: number;
}

export interface Balloon {
  id: string;
  slug: string;
  callsign: string;
  source: string;
  modulation?: string;
  alt_source?: string;
  hardware_type?: string;
  software_name?: string;
  comment?: string;
  locator?: string;
  lat: number;
  lon: number;
  alt_m: number;
  pressure_hpa?: number;
  temp_c?: number;
  batt_v?: number;
  obs_kt?: number;
  obs_deg?: number;
  obs_uncertainty_kt?: number;
  obs_baseline_min?: number;
  activity_status?: string;
  dist_24h_km?: number;
  fix_count?: number;
  rx_count?: number;
  max_rx_km?: number;
  uploaders?: string[];
  last_seen_ts: number;
  last_seen_iso: string;
  age_min: number;
  zone: string;
  sparse_corridor: boolean;
  missions?: string[];
  models?: CraftModels;
  track_file?: string;
  trail?: [number, number][];
}

export interface Sonde {
  id: string;
  serial: string;
  manufacturer?: string;
  sonde_type?: string;
  phase?: string;
  airborne?: boolean;
  locator?: string;
  lat: number;
  lon: number;
  alt_m: number;
  max_alt_m?: number;
  vel_v_ms?: number;
  obs_kt?: number;
  obs_deg?: number;
  sats?: number;
  batt_v?: number;
  frequency_mhz?: number;
  datetime: string;
  ts: number;
  age_min: number;
  uploader?: string;
  zone: string;
  sparse_corridor: boolean;
  models?: CraftModels;
  fix_count?: number;
}

export interface RxStation {
  id: string;
  callsign: string;
  loc?: string;
  lat: number;
  lon: number;
  spots_24h: number;
  uniq_tx_24h: number;
  max_dist_km: number;
  bands: number[];
  receiver_sw?: string;
  last_seen_iso: string;
  zone: string;
  sparse_corridor: boolean;
}

export interface FleetData {
  schema_version: number;
  generated_utc: string;
  stats: {
    active_balloons: number;
    active_1h_balloons?: number;
    active_6h_balloons?: number;
    balloons_24h?: number;
    sondehub_balloons: number;
    wspr_only_balloons: number;
    global_sondes_24h: number;
    airborne_soundings?: number;
    finished_soundings?: number;
    global_wspr_rx_24h: number;
    wspr_spots_24h: number;
    missions: {
      all_nodes: number;
      circumnavigators: number;
      model_divergence: number;
      data_sparse: number;
      active_soundings: number;
      rx_mesh: number;
    };
    scoreboard: {
      samples: number;
      unique_crafts?: number;
      outliers_excluded?: number;
      ecmwf_mae_kt?: number | null;
      ecmwf_rmse_kt?: number | null;
      ecmwf_ci95_kt?: number | null;
      gfs_mae_kt?: number | null;
      gfs_rmse_kt?: number | null;
      gfs_ci95_kt?: number | null;
      better_model?: string;
      high_error_gt15kt: number;
      rs41_validation?: {
        n_sondes: number;
        outliers_excluded: number;
        ecmwf_mae_kt?: number | null;
        ecmwf_rmse_kt?: number | null;
        ecmwf_ci95_kt?: number | null;
        gfs_mae_kt?: number | null;
        gfs_rmse_kt?: number | null;
        gfs_ci95_kt?: number | null;
        model_diff_mae_kt?: number | null;
        better_model: string;
        published_reference_note: string;
      } | null;
    };
  };
  balloons: Balloon[];
  sondes: Sonde[];
}

export interface JetGrid {
  generated_utc: string;
  valid_utc: string;
  cycle_utc?: string;
  model: string;
  source?: string;
  grid_spacing_deg?: number;
  purpose?: string;
  level_hpa: number;
  lat0: number;
  lon0: number;
  dlat: number;
  dlon: number;
  ny: number;
  nx: number;
  speed_kt_max: number;
  u: number[];
  v: number[];
}

export interface TimeseriesData {
  generated_utc: string;
  actual_span_hours?: number;
  actual_span_days?: number;
  span_label?: string;
  outliers_excluded_total?: number;
  methodology_revision_note?: string;
  archive: {
    db_bytes: number;
    total_obs: number;
    float_obs: number;
    sonde_obs: number;
    verified_err_obs: number;
    outliers_excluded?: number;
    unique_crafts: number;
    actual_span_hours?: number;
    span_label?: string;
    benchmark_ticks: number;
    jet_snapshots: number;
    daily_files: number;
    first_obs_iso: string;
  };
  hourly_7d: {
    ts: number;
    iso: string;
    n_obs: number;
    unique_crafts?: number;
    outliers_excluded?: number;
    ecmwf_mae_kt?: number | null;
    ecmwf_ci95_kt?: number | null;
    gfs_mae_kt?: number | null;
    gfs_ci95_kt?: number | null;
    ecmwf_bias_kt?: number | null;
    gfs_bias_kt?: number | null;
    high_err_pct: number;
  }[];
  ticks_24h: {
    ts: number;
    iso: string;
    active_balloons: number;
    global_sondes_24h: number;
    global_rx_24h: number;
    samples: number;
    ecmwf_mae_kt: number;
    gfs_mae_kt: number;
    high_error_gt15kt: number;
    ingest_ms: number;
  }[];
  corridors_7d: {
    zone: string;
    sparse: boolean;
    n_obs: number;
    crafts: number;
    outliers_excluded?: number;
    ecmwf_mae_kt?: number | null;
    ecmwf_ci95_kt?: number | null;
    gfs_mae_kt?: number | null;
    gfs_ci95_kt?: number | null;
    better_model?: string;
    max_err_kt?: number | null;
  }[];
}

export interface TrackPoint {
  ts: number;
  iso: string;
  lat: number;
  lon: number;
  alt_m: number;
  temp_c?: number;
  ecmwf_kt?: number;
  ecmwf_deg?: number;
  gfs_kt?: number;
  gfs_deg?: number;
  rx_count?: number;
}

export interface ForecastPoint {
  ts: number;
  iso: string;
  lat: number;
  lon: number;
  wind_kt: number;
  heading_deg: number;
}

export interface TrackFile {
  id: string;
  callsign: string;
  source: string;
  modulation?: string;
  points: TrackPoint[];
  forecast_48h: ForecastPoint[];
}

export interface SectorPreset {
  id: string;
  code: string;
  label: string;
  lat: number;
  lon: number;
  zoom: number;
  rangeKm: number;
  note: string;
}

export const SECTORS: SectorPreset[] = [
  { id: "INDIA", code: "IND", label: "INDIA / IOR", lat: 21.5, lon: 79.0, zoom: 2.35, rangeKm: 2800, note: "SOUTH ASIA BLIND-SPOT SECTOR (6N-37N / 66E-99E)" },
  { id: "GLOBAL", code: "GLB", label: "GLOBAL", lat: 24.0, lon: 30.0, zoom: 1.55, rangeKm: 11000, note: "PLANETARY 10-35 KM TROPOPAUSE & STRATOSPHERE" },
  { id: "EUROPE", code: "EUR", label: "EUROPE", lat: 50.0, lon: 11.0, zoom: 2.6, rangeKm: 2400, note: "HIGH-DENSITY SONDEHUB & WSPR RX CORRIDOR" },
  { id: "NA", code: "NAM", label: "N AMERICA", lat: 40.0, lon: -96.0, zoom: 2.3, rangeKm: 3200, note: "CONUS JET CORRIDOR & WIDEBAND HF ARRAY" },
  { id: "PAC", code: "PAC", label: "N PACIFIC", lat: 36.0, lon: 168.0, zoom: 2.5, rangeKm: 4200, note: "TRANS-PACIFIC PICO FLOAT JET STREAM TRACK" },
  { id: "AU", code: "AUS", label: "TASMAN / AU", lat: -29.0, lon: 142.0, zoom: 2.35, rangeKm: 3000, note: "SOUTHERN HEMISPHERE HIGH-SHEAR CORRIDOR" },
];

export interface HfBand {
  mhz: number;
  label: string;
  dial: string;
  note: string;
}

export const HF_BANDS: HfBand[] = [
  { mhz: 14, label: "20M", dial: "14.0956 MHz", note: "PRIMARY SOLAR PICO WSPR" },
  { mhz: 10, label: "30M", dial: "10.1387 MHz", note: "GRAYLINE / TWILIGHT SKYWAVE" },
  { mhz: 7, label: "40M", dial: "7.0386 MHz", note: "REGIONAL NVIS / NIGHT" },
  { mhz: 18, label: "17M", dial: "18.1046 MHz", note: "DAYTIME LONG-PATH DX" },
  { mhz: 21, label: "15M", dial: "21.0946 MHz", note: "SOLAR PEAK INTERCONTINENTAL" },
  { mhz: 28, label: "10M", dial: "28.1246 MHz", note: "DAYLIGHT SPORADIC-E / F2" },
  { mhz: 3, label: "80M", dial: "3.5686 MHz", note: "NIGHTTIME CONTINENTAL" },
];

export interface DisagreementHotspot {
  lat: number;
  lon: number;
  zone: string;
  sparse: boolean;
  ecmwf_kt: number;
  ecmwf_from_deg: number;
  gfs_kt: number;
  gfs_from_deg: number;
  diff_vec_kt: number;
}

export interface TieBreakerEvent {
  craft_id: string;
  kind: string;
  zone: string;
  sparse: boolean;
  lat: number;
  lon: number;
  alt_km: number;
  obs_kt: number;
  obs_uncertainty_kt: number;
  ecmwf_kt: number;
  gfs_kt: number;
  model_diff_kt: number;
  err_ecmwf_kt: number;
  err_gfs_kt: number;
  margin_kt: number;
  winner: string;
  summary: string;
  timestamp_utc: string;
}

export interface ModelDisagreementData {
  generated_utc: string;
  level_hpa: number;
  ecmwf_cycle_utc: string;
  gfs_cycle_utc: string;
  global_mean_kt: number;
  global_p95_kt: number;
  global_max_kt: number;
  pct_area_gt15kt: number;
  pct_area_gt25kt: number;
  hotspots: DisagreementHotspot[];
  tie_breakers: TieBreakerEvent[];
  tie_breaker_counts: {
    total_events: number;
    ecmwf_wins: number;
    gfs_wins: number;
    unresolved: number;
  };
}

export interface BlindspotSector {
  id: string;
  name: string;
  group: string;
  center_lat: number;
  center_lon: number;
  rx_stations_24h: number;
  sondes_heard_24h: number;
  balloons_24h: number;
  nearest_rx_km?: number | null;
  nearest_rx_callsign?: string | null;
  severity: string;
  recruitment_note: string;
}

export interface ReceptionBlindspotData {
  generated_utc: string;
  india_monsoon_rx_total: number;
  india_monsoon_sondes_24h: number;
  global_rx_total: number;
  global_sondes_24h: number;
  india_monsoon_sectors: BlindspotSector[];
  global_regions: BlindspotSector[];
  guide_url: string;
}
