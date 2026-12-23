use std::f64::consts::PI;

pub const EARTH_RADIUS_KM: f64 = 6371.0088;
pub const MS_TO_KT: f64 = 1.9438444924406;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindErrorMetrics {
    pub err_vec_kt: f64,
    pub err_spd_kt: f64,
    pub err_deg: f64,
}

/// Decode a 4-char or 6-char Maidenhead locator to cell center (lat, lon).
pub fn maidenhead_to_latlon(grid: &str) -> Option<(f64, f64)> {
    let b = grid.trim().as_bytes();
    if b.len() < 4 {
        return None;
    }
    let f0 = b[0].to_ascii_uppercase();
    let f1 = b[1].to_ascii_uppercase();
    let f2 = b[2];
    let f3 = b[3];
    if !(b'A'..=b'R').contains(&f0)
        || !(b'A'..=b'R').contains(&f1)
        || !f2.is_ascii_digit()
        || !f3.is_ascii_digit()
    {
        return None;
    }
    let mut lon = (f0 - b'A') as f64 * 20.0 - 180.0 + (f2 - b'0') as f64 * 2.0;
    let mut lat = (f1 - b'A') as f64 * 10.0 - 90.0 + (f3 - b'0') as f64 * 1.0;

    if b.len() >= 6 {
        let f4 = b[4].to_ascii_lowercase();
        let f5 = b[5].to_ascii_lowercase();
        if (b'a'..=b'x').contains(&f4) && (b'a'..=b'x').contains(&f5) {
            lon += (f4 - b'a') as f64 * (2.0 / 24.0) + (1.0 / 24.0);
            lat += (f5 - b'a') as f64 * (1.0 / 24.0) + (0.5 / 24.0);
            return Some((lat, lon));
        }
    }
    Some((lat + 0.5, lon + 1.0))
}

/// Encode (lat, lon) into a 6-character Maidenhead grid locator.
pub fn latlon_to_maidenhead(lat: f64, lon: f64) -> String {
    let lon_adj = (wrap_lon(lon) + 180.0).clamp(0.0, 359.9999);
    let lat_adj = (lat + 90.0).clamp(0.0, 179.9999);
    let f0 = (b'A' + (lon_adj / 20.0).floor() as u8) as char;
    let f1 = (b'A' + (lat_adj / 10.0).floor() as u8) as char;
    let rem_lon = lon_adj % 20.0;
    let rem_lat = lat_adj % 10.0;
    let f2 = (b'0' + (rem_lon / 2.0).floor() as u8) as char;
    let f3 = (b'0' + rem_lat.floor() as u8) as char;
    let f4 = (b'a' + ((rem_lon % 2.0) * 12.0).floor().min(23.0) as u8) as char;
    let f5 = (b'a' + ((rem_lat % 1.0) * 24.0).floor().min(23.0) as u8) as char;
    format!("{}{}{}{}{}{}", f0, f1, f2, f3, f4, f5)
}

pub fn haversine_km(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let dlat = (lat2 - lat1).to_radians();
    let dlon = (lon2 - lon1).to_radians();
    let a = (dlat * 0.5).sin().powi(2)
        + lat1.to_radians().cos() * lat2.to_radians().cos() * (dlon * 0.5).sin().powi(2);
    2.0 * EARTH_RADIUS_KM * a.sqrt().min(1.0).asin()
}

pub fn initial_bearing_deg(lat1: f64, lon1: f64, lat2: f64, lon2: f64) -> f64 {
    let phi1 = lat1.to_radians();
    let phi2 = lat2.to_radians();
    let dlam = (lon2 - lon1).to_radians();
    let y = dlam.sin() * phi2.cos();
    let x = phi1.cos() * phi2.sin() - phi1.sin() * phi2.cos() * dlam.cos();
    (y.atan2(x).to_degrees() + 360.0) % 360.0
}

pub fn drift_wind(
    lat1: f64,
    lon1: f64,
    t1_secs: i64,
    lat2: f64,
    lon2: f64,
    t2_secs: i64,
) -> Option<(f64, f64)> {
    let dt = (t2_secs - t1_secs) as f64;
    if !(120.0..=28_800.0).contains(&dt) {
        return None;
    }
    let dist_m = haversine_km(lat1, lon1, lat2, lon2) * 1000.0;
    let speed_ms = dist_m / dt;
    if !speed_ms.is_finite() || speed_ms > 115.0 || dist_m < 250.0 {
        return None;
    }
    let heading = initial_bearing_deg(lat1, lon1, lat2, lon2);
    Some((speed_ms, heading))
}

pub fn isa_pressure_hpa(alt_m: f64) -> f64 {
    let h = alt_m.clamp(0.0, 35_000.0);
    let p = if h <= 11_000.0 {
        1013.25 * (1.0 - 2.25577e-5 * h).powf(5.25588)
    } else {
        226.321 * (-0.000157688 * (h - 11_000.0)).exp()
    };
    p.clamp(5.0, 1050.0)
}

pub fn met_wind_to_uv(speed_ms: f64, dir_from_deg: f64) -> (f64, f64) {
    let r = dir_from_deg.to_radians();
    (-speed_ms * r.sin(), -speed_ms * r.cos())
}

pub fn track_to_uv(speed_ms: f64, heading_to_deg: f64) -> (f64, f64) {
    let r = heading_to_deg.to_radians();
    (speed_ms * r.sin(), speed_ms * r.cos())
}

pub fn uv_to_wind(u: f64, v: f64) -> (f64, f64, f64) {
    let speed = (u * u + v * v).sqrt();
    let heading_to = (u.atan2(v).to_degrees() + 360.0) % 360.0;
    let dir_from = (heading_to + 180.0) % 360.0;
    (speed, heading_to, dir_from)
}

pub fn angle_diff_deg(a: f64, b: f64) -> f64 {
    let mut d = (a - b) % 360.0;
    if d > 180.0 {
        d -= 360.0;
    } else if d <= -180.0 {
        d += 360.0;
    }
    d
}

pub fn wind_error_metrics(
    obs_ms: f64,
    obs_heading_deg: f64,
    mod_ms: f64,
    mod_from_deg: f64,
) -> WindErrorMetrics {
    let (uo, vo) = track_to_uv(obs_ms, obs_heading_deg);
    let (um, vm) = met_wind_to_uv(mod_ms, mod_from_deg);
    let du = uo - um;
    let dv = vo - vm;
    let err_vec_kt = (du * du + dv * dv).sqrt() * MS_TO_KT;
    let err_spd_kt = (obs_ms - mod_ms) * MS_TO_KT;
    let mod_heading_to = (mod_from_deg + 180.0) % 360.0;
    let err_deg = angle_diff_deg(obs_heading_deg, mod_heading_to);
    WindErrorMetrics {
        err_vec_kt,
        err_spd_kt,
        err_deg,
    }
}

pub fn round1(x: f64) -> f64 {
    (x * 10.0).round() / 10.0
}

pub fn round2(x: f64) -> f64 {
    (x * 100.0).round() / 100.0
}

pub fn round4(x: f64) -> f64 {
    (x * 10_000.0).round() / 10_000.0
}

pub fn wrap_lon(lon: f64) -> f64 {
    let mut x = (lon + 180.0) % 360.0;
    if x < 0.0 {
        x += 360.0;
    }
    x - 180.0
}

/// Human-readable planetary corridor / theater label (global, non-parochial).
pub fn planetary_zone(lat: f64, lon: f64) -> (&'static str, bool) {
    // Returns (zone_label, is_data_sparse_corridor)
    if lat <= -58.0 {
        return ("Antarctica / Southern Ocean", true);
    }
    if lat >= 66.5 {
        return ("Arctic Polar Circle", true);
    }
    if (-58.0..=55.0).contains(&lat) && (lon <= -128.0 || lon >= 152.0) {
        return ("Pacific Ocean Corridor", true);
    }
    if (-45.0..=55.0).contains(&lat) && (-62.0..=-14.0).contains(&lon) {
        return ("Atlantic Ocean Corridor", true);
    }
    if (-55.0..=22.0).contains(&lat) && (42.0..=105.0).contains(&lon) {
        return ("Indian Ocean / Monsoon Basin", true);
    }
    if (5.0..=30.0).contains(&lat) && (-15.0..=42.0).contains(&lon) {
        return ("Sahara / Sahel / East Africa", true);
    }
    if (25.0..=44.0).contains(&lat) && (64.0..=102.0).contains(&lon) {
        return ("Himalaya / Hindu Kush / Tibetan Plateau", true);
    }
    if (24.0..=50.0).contains(&lat) && (-126.0..=-65.0).contains(&lon) {
        return ("North America", false);
    }
    if (35.0..=66.5).contains(&lat) && (-12.0..=42.0).contains(&lon) {
        return ("Europe / Mediterranean", false);
    }
    if (20.0..=52.0).contains(&lat) && (102.0..=152.0).contains(&lon) {
        return ("East Asia / West Pacific", false);
    }
    if (-55.0..=12.0).contains(&lat) && (-82.0..=-34.0).contains(&lon) {
        return ("South America", true);
    }
    if (-46.0..=-10.0).contains(&lat) && (110.0..=155.0).contains(&lon) {
        return ("Australia / Tasman", false);
    }
    ("Eurasia / Mid-Latitudes", false)
}

pub fn sanitize_id(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        if c.is_ascii_alphanumeric() || c == '-' || c == '_' {
            out.push(c);
        } else {
            out.push('_');
        }
    }
    if out.is_empty() {
        "unknown".to_string()
    } else {
        out
    }
}

pub fn parallel_circumference_km(lat_deg: f64) -> f64 {
    2.0 * PI * EARTH_RADIUS_KM * lat_deg.to_radians().cos().abs().max(0.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_maidenhead_roundtrip() {
        let (lat, lon) = maidenhead_to_latlon("MK82tx").unwrap();
        assert!((lat - 12.979).abs() < 0.02);
        assert!((lon - 77.625).abs() < 0.02);
        assert_eq!(latlon_to_maidenhead(lat, lon), "MK82tx");
    }

    #[test]
    fn test_wind_vector_signs() {
        let (u, v) = met_wind_to_uv(10.0, 270.0);
        assert!((u - 10.0).abs() < 1e-9);
        assert!(v.abs() < 1e-9);
        let err = wind_error_metrics(10.0, 90.0, 10.0, 270.0);
        assert!(err.err_vec_kt.abs() < 1e-6);
        assert!((angle_diff_deg(5.0, 355.0) - 10.0).abs() < 1e-9);
    }

    #[test]
    fn test_planetary_zones() {
        let (z1, s1) = planetary_zone(-69.7, -93.0);
        assert_eq!(z1, "Antarctica / Southern Ocean");
        assert!(s1);
        let (z2, s2) = planetary_zone(48.0, 11.0);
        assert_eq!(z2, "Europe / Mediterranean");
        assert!(!s2);
    }
}
