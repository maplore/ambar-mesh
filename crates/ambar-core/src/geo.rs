use std::f64::consts::PI;

pub const EARTH_RADIUS_KM: f64 = 6371.0088;
pub const MS_TO_KT: f64 = 1.9438444924406;
pub const MAX_PHYSICAL_SPEED_KT: f64 = 250.0;
pub const MAX_PHYSICAL_SPEED_MS: f64 = MAX_PHYSICAL_SPEED_KT / MS_TO_KT;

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

/// Returns true iff transitioning from `(lat1, lon1, t1)` to `(lat2, lon2, t2)` is
/// physically reachable within `MAX_PHYSICAL_SPEED_KT` (250 kt) plus a grid-quantization tolerance.
pub fn is_physically_reachable(
    lat1: f64,
    lon1: f64,
    t1_secs: i64,
    lat2: f64,
    lon2: f64,
    t2_secs: i64,
    grid_grace_km: f64,
) -> bool {
    let dt = (t2_secs - t1_secs).abs() as f64;
    let dist_km = haversine_km(lat1, lon1, lat2, lon2);
    if dt < 1.0 {
        return dist_km <= grid_grace_km;
    }
    let max_km = (MAX_PHYSICAL_SPEED_MS * dt / 1000.0) + grid_grace_km;
    dist_km <= max_km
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
    if !speed_ms.is_finite() || speed_ms > MAX_PHYSICAL_SPEED_MS || dist_m < 250.0 {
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

/// Ray-casting point-in-polygon check for `(lat, lon)` against `(lat, lon)` ring vertices.
fn point_in_poly(lat: f64, lon: f64, poly: &[(f64, f64)]) -> bool {
    let n = poly.len();
    if n < 3 {
        return false;
    }
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (yi, xi) = poly[i];
        let (yj, xj) = poly[j];
        let intersect =
            ((yi > lat) != (yj > lat)) && (lon < (xj - xi) * (lat - yi) / (yj - yi + 1e-12) + xi);
        if intersect {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// India mainland + Andaman/Nicobar + Lakshadweep polygon (dedicated region).
const INDIA_POLY: &[(f64, f64)] = &[
    (35.6, 74.0),
    (35.5, 78.2),
    (32.5, 79.0),
    (30.4, 80.9),
    (28.0, 81.0),
    (26.8, 88.2),
    (28.3, 89.0),
    (29.4, 96.5),
    (27.5, 97.4),
    (23.5, 94.4),
    (21.8, 92.8),
    (21.5, 88.8),
    (20.5, 86.9),
    (16.0, 81.2),
    (13.0, 80.5),
    (8.0, 77.6),
    (8.2, 76.5),
    (12.8, 74.6),
    (16.0, 73.3),
    (20.0, 72.5),
    (22.2, 68.8),
    (24.0, 68.2),
    (27.0, 69.5),
    (30.2, 73.8),
    (32.8, 74.5),
];

/// North America polygon (Alaska, Canada, US, Mexico).
const NORTH_AMERICA_POLY: &[(f64, f64)] = &[
    (71.5, -168.0),
    (71.5, -52.0),
    (47.0, -52.0),
    (24.5, -79.5),
    (21.5, -86.5),
    (14.5, -92.3),
    (16.0, -100.0),
    (22.8, -110.2),
    (32.5, -117.5),
    (48.5, -125.5),
    (58.0, -138.0),
    (54.5, -166.0),
    (60.0, -168.5),
];

/// Central America & Caribbean polygon.
const CENTRAL_AMERICA_POLY: &[(f64, f64)] = &[
    (24.5, -86.5),
    (24.5, -60.0),
    (10.0, -60.0),
    (7.2, -77.5),
    (8.0, -83.5),
    (14.5, -92.3),
];

/// South America polygon.
const SOUTH_AMERICA_POLY: &[(f64, f64)] = &[
    (12.6, -72.0),
    (10.5, -60.5),
    (5.0, -51.5),
    (-5.5, -34.5),
    (-23.5, -41.0),
    (-35.0, -53.0),
    (-55.5, -66.5),
    (-55.5, -75.0),
    (-40.0, -74.5),
    (-18.5, -71.5),
    (-4.5, -81.6),
    (8.5, -78.5),
];

/// Europe & Mediterranean polygon.
const EUROPE_POLY: &[(f64, f64)] = &[
    (71.2, -11.0),
    (71.2, 42.0),
    (45.0, 42.0),
    (41.5, 41.5),
    (35.0, 36.0),
    (34.5, 10.0),
    (35.8, -6.0),
    (37.0, -10.0),
    (44.0, -10.0),
    (59.5, -11.0),
    (66.5, -24.5),
];

/// Southern Africa polygon (south of -10°, covering South Africa / Cape Town, Namibia, Botswana, Zimbabwe, Mozambique, Madagascar).
const SOUTHERN_AFRICA_POLY: &[(f64, f64)] =
    &[(-10.0, 11.0), (-10.0, 51.0), (-35.5, 51.0), (-35.5, 14.0)];

/// Southeast Asia & Maritime Continent polygon (Indonesia / Jakarta, Malaysia, Philippines, Thailand, Vietnam, PNG).
const SOUTHEAST_ASIA_POLY: &[(f64, f64)] = &[
    (22.0, 92.5),
    (22.0, 128.0),
    (0.0, 142.0),
    (-11.2, 142.0),
    (-11.2, 95.0),
    (6.0, 92.5),
];

/// East Asia polygon (China, Japan, Korea, Taiwan, Mongolia).
const EAST_ASIA_POLY: &[(f64, f64)] = &[(53.5, 100.0), (53.5, 149.0), (22.0, 149.0), (22.0, 100.0)];

/// Himalaya / Tibetan Plateau polygon (north of India & Nepal/Bhutan/Tibet).
const HIMALAYA_POLY: &[(f64, f64)] = &[
    (40.0, 68.0),
    (40.0, 102.0),
    (27.0, 102.0),
    (27.0, 88.2),
    (30.4, 80.9),
    (35.6, 74.0),
    (36.0, 68.0),
];

/// Middle East polygon (Arabian Peninsula, Iran, Iraq, Levant, Turkey south).
const MIDDLE_EAST_POLY: &[(f64, f64)] = &[
    (40.0, 34.5),
    (40.0, 64.0),
    (24.0, 64.0),
    (12.0, 54.0),
    (12.0, 34.5),
];

/// Australia & New Zealand polygon.
const AUSTRALIA_NZ_POLY: &[(f64, f64)] = &[
    (-10.0, 112.0),
    (-10.0, 180.0),
    (-48.0, 180.0),
    (-48.0, 112.0),
];

/// Proper polygon-backed region classifier with dedicated India region and honest "Other" fallback.
/// Returns `(region_name, is_data_sparse_corridor)`.
pub fn planetary_zone(lat: f64, lon: f64) -> (&'static str, bool) {
    let lon = wrap_lon(lon);

    // 1. Polar caps
    if lat <= -60.0 {
        return ("Antarctica / Southern Ocean", true);
    }
    if lat >= 66.5 {
        return ("Arctic", true);
    }

    // 2. Named continental & regional polygons (tested before open oceans!)
    if point_in_poly(lat, lon, INDIA_POLY)
        || ((6.5..=14.0).contains(&lat) && (92.0..=94.2).contains(&lon))
        || ((8.0..=12.5).contains(&lat) && (71.5..=74.0).contains(&lon))
    {
        return ("India", true);
    }
    if point_in_poly(lat, lon, HIMALAYA_POLY) {
        return ("Himalaya / Tibetan Plateau", true);
    }
    if point_in_poly(lat, lon, NORTH_AMERICA_POLY) {
        return ("North America", false);
    }
    if point_in_poly(lat, lon, CENTRAL_AMERICA_POLY) {
        return ("Central America & Caribbean", true);
    }
    if point_in_poly(lat, lon, SOUTH_AMERICA_POLY) {
        return ("South America", true);
    }
    if point_in_poly(lat, lon, EUROPE_POLY) {
        return ("Europe / Mediterranean", false);
    }
    if point_in_poly(lat, lon, MIDDLE_EAST_POLY) {
        return ("Middle East", true);
    }
    if point_in_poly(lat, lon, SOUTHEAST_ASIA_POLY) {
        return ("Southeast Asia / Maritime Continent", true);
    }
    if point_in_poly(lat, lon, EAST_ASIA_POLY) {
        return ("East Asia", false);
    }
    if point_in_poly(lat, lon, SOUTHERN_AFRICA_POLY) {
        return ("Southern Africa", true);
    }
    if (-10.0..=34.5).contains(&lat) && (-18.0..=52.0).contains(&lon) {
        return ("Africa / Sahara & Sahel", true);
    }
    if point_in_poly(lat, lon, AUSTRALIA_NZ_POLY) {
        return ("Australia / New Zealand", false);
    }
    if (40.0..=66.5).contains(&lat) && (42.0..=150.0).contains(&lon) {
        return ("Northern Eurasia / Siberia", true);
    }
    if (23.5..=37.0).contains(&lat) && (60.5..=74.0).contains(&lon) {
        return ("South / Central Asia", true);
    }

    // 3. Open Ocean Basins
    if (-60.0..=25.0).contains(&lat) && (20.0..=112.0).contains(&lon) {
        return ("Indian Ocean", true);
    }
    if (-60.0..=66.5).contains(&lat) && (-70.0..=-6.0).contains(&lon) {
        return ("Atlantic Ocean", true);
    }
    if (-60.0..=66.5).contains(&lat) && (lon <= -110.0 || lon >= 142.0) {
        return ("Pacific Ocean", true);
    }
    if (-60.0..=-35.0).contains(&lat) {
        return ("Southern Ocean", true);
    }

    ("Other", true)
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
        assert!((lon - 77.625).abs() < 0.05);
        assert_eq!(latlon_to_maidenhead(lat, lon), "MK82tx");
    }

    #[test]
    fn test_wind_vector_signs() {
        let (u, v) = met_wind_to_uv(20.0, 270.0);
        assert!((u - 20.0).abs() < 1e-6);
        assert!(v.abs() < 1e-6);
        let m = wind_error_metrics(20.0, 90.0, 20.0, 270.0);
        assert!(m.err_vec_kt < 1e-6);
        assert!(m.err_deg.abs() < 1e-6);
    }

    #[test]
    fn test_planetary_zones() {
        assert_eq!(planetary_zone(23.02, 72.57).0, "India"); // Ahmedabad
        assert_eq!(planetary_zone(22.57, 88.36).0, "India"); // Kolkata
        assert_eq!(planetary_zone(28.61, 77.21).0, "India"); // Delhi
        assert_eq!(planetary_zone(19.08, 72.88).0, "India"); // Mumbai
        assert_eq!(planetary_zone(53.54, -113.49).0, "North America"); // Edmonton
        assert_eq!(planetary_zone(61.22, -149.90).0, "North America"); // Anchorage
        assert_eq!(planetary_zone(19.43, -99.13).0, "North America"); // Mexico City
        assert_eq!(planetary_zone(-33.92, 18.42).0, "Southern Africa"); // Cape Town
        assert_eq!(
            planetary_zone(-6.21, 106.85).0,
            "Southeast Asia / Maritime Continent"
        ); // Jakarta
        assert_eq!(planetary_zone(35.68, 139.65).0, "East Asia"); // Tokyo
        assert_eq!(planetary_zone(51.51, -0.13).0, "Europe / Mediterranean"); // London
        assert_eq!(planetary_zone(-33.87, 151.21).0, "Australia / New Zealand");
        // Sydney
    }

    #[test]
    fn test_physical_speed_limit() {
        // 489 kt (KJ6MEL merged teleport) must be rejected!
        assert!(!is_physically_reachable(
            35.0, 135.0, 0, 35.0, 145.0, 3600, 25.0
        ));
        // 120 kt (~222 km/h) must be accepted!
        assert!(is_physically_reachable(
            35.0, 135.0, 0, 35.0, 137.4, 3600, 25.0
        ));
    }
}
