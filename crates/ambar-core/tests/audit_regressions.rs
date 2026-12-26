//! Regression tests verifying every confirmed finding from the 26 Dec 2026 audit.
use ambar_core::archive::{compare_models_significance, compute_sample_stats, format_span_label};
use ambar_core::geo::{latlon_to_maidenhead, maidenhead_to_latlon, planetary_zone, MS_TO_KT};
use ambar_core::model::TrackPoint;
use ambar_core::sondehub::{enrich_track_drift, split_kinematic_tracks};

fn mk_pt(ts: i64, lat: f64, lon: f64) -> TrackPoint {
    TrackPoint {
        ts,
        iso: format!("t{ts}"),
        lat,
        lon,
        alt_m: 13_400.0,
        temp_c: None,
        obs_kt: None,
        obs_deg: None,
        obs_uncertainty_kt: None,
        obs_baseline_min: None,
        obs_from_ts: None,
        obs_from_lat: None,
        obs_from_lon: None,
        pos_precision_km: None,
        ecmwf_kt: None,
        ecmwf_deg: None,
        gfs_kt: None,
        gfs_deg: None,
        err_ecmwf_kt: None,
        err_gfs_kt: None,
        rx_count: Some(10),
        snr: Some(-10.0),
    }
}

#[test]
fn part4_regions_must_classify_global_cities_and_india_accurately() {
    let cases = [
        ("Ahmedabad", 23.02, 72.57, "India"),
        ("Kolkata", 22.57, 88.36, "India"),
        ("Delhi", 28.61, 77.21, "India"),
        ("Mumbai", 19.08, 72.88, "India"),
        ("Edmonton", 53.54, -113.49, "North America"),
        ("Anchorage", 61.22, -149.90, "North America"),
        ("Mexico City", 19.43, -99.13, "North America"),
        ("Cape Town", -33.92, 18.42, "Southern Africa"),
        (
            "Jakarta",
            -6.21,
            106.85,
            "Southeast Asia / Maritime Continent",
        ),
    ];
    for (city, lat, lon, expected) in cases {
        let (zone, _sparse) = planetary_zone(lat, lon);
        assert_eq!(
            zone, expected,
            "City {} ({}, {}) misclassified as {} instead of {}",
            city, lat, lon, zone, expected
        );
    }
}

#[test]
fn part1_4_ols_90_to_180min_baseline_eliminates_maidenhead_jitter_and_reports_uncertainty() {
    let mut pts = Vec::new();
    let lat0: f64 = 35.0;
    let lon0 = 135.0;
    let true_ms = 64.8; // 126.0 kt eastward
    let deg_lon_per_m = 1.0 / (111_320.0 * lat0.to_radians().cos());
    for i in 0..20 {
        let ts = 1_700_000_000 + i * 600; // every 10 min for 190 min
        let lon = lon0 + (i as f64 * 600.0) * true_ms * deg_lon_per_m;
        let loc = latlon_to_maidenhead(lat0, lon);
        let (qlat, qlon) = maidenhead_to_latlon(&loc).unwrap();
        pts.push(mk_pt(ts, qlat, qlon));
    }
    enrich_track_drift(&mut pts);

    let steady: Vec<&TrackPoint> = pts.iter().skip(9).collect();
    assert!(!steady.is_empty());
    for p in &steady {
        let obs_kt = p.obs_kt.expect("obs_kt populated");
        let base_min = p.obs_baseline_min.expect("obs_baseline_min populated");
        let unc = p.obs_uncertainty_kt.expect("obs_uncertainty_kt populated");
        assert!(
            (90.0..=180.0).contains(&base_min),
            "got baseline {base_min} min"
        );
        assert!(unc > 0.2 && unc < 4.0, "got uncertainty {unc} kt");
        assert!(p.obs_from_ts.is_some() && p.obs_from_lat.is_some() && p.obs_from_lon.is_some());
        let err = (obs_kt - true_ms * MS_TO_KT).abs();
        assert!(
            err < 4.5,
            "got err={err:.1} kt (obs={obs_kt:.1} vs 126.0 kt)"
        );
    }
}

#[test]
fn part4_shared_callsign_kinematic_split_separates_simultaneous_balloons() {
    // Reproduces KJ6MEL: two simultaneous balloons separated by >3000 km interleaved in time
    let mut pts = Vec::new();
    for i in 0..8 {
        let t = 1_700_000_000 + i * 1200;
        // Balloon A drifting east across North Pacific (~80 kt)
        pts.push(mk_pt(t, 36.0, 140.0 + (i as f64) * 0.5));
        // Balloon B drifting east across North America (~70 kt), 10 min offset
        pts.push(mk_pt(t + 600, 41.0, -100.0 + (i as f64) * 0.45));
    }
    let split = split_kinematic_tracks(pts, 140.0);
    assert_eq!(
        split.len(),
        2,
        "must cleanly separate 2 simultaneous balloons"
    );
    assert_eq!(split[0].len(), 8);
    assert_eq!(split[1].len(), 8);
}

#[test]
fn part2_scoring_significance_and_honest_span_labels() {
    // Close models within CI must be called "tie_within_uncertainty", never arbitrarily picking one!
    let e = compute_sample_stats(&[6.0, 7.0, 8.0, 9.0, 10.0]);
    let g = compute_sample_stats(&[6.5, 7.5, 8.2, 9.4, 10.1]);
    assert_eq!(
        compare_models_significance(e.mae, e.ci95, g.mae, g.ci95, 5),
        "tie_within_uncertainty"
    );

    // Clearly better model outside combined CI
    let e_good = compute_sample_stats(&[4.0, 4.5, 5.0, 4.2, 4.8]);
    let g_bad = compute_sample_stats(&[11.0, 12.0, 13.0, 11.5, 12.5]);
    assert_eq!(
        compare_models_significance(e_good.mae, e_good.ci95, g_bad.mae, g_bad.ci95, 5),
        "ecmwf"
    );

    // Honest archive span labels until full 7 days exist
    assert_eq!(format_span_label(0.4), "< 1h archive");
    assert_eq!(format_span_label(18.5), "18.5h archive");
    assert!(format_span_label(120.0).contains("5.0d archive"));
    assert_eq!(format_span_label(168.0), "7d rolling archive");
}
