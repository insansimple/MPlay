use super::*;

#[test]
fn clamps_speed_seek_and_adjustments() {
    assert_eq!(clamp_speed(0.1), MIN_SPEED);
    assert_eq!(clamp_speed(9.0), MAX_SPEED);
    assert_eq!(clamp_speed(f64::NAN), DEFAULT_SPEED);
    assert_eq!(clamp_seek_secs(-5.0, 120.0), 0.0);
    assert_eq!(clamp_seek_secs(200.0, 120.0), 120.0);
    assert_eq!(clamp_seek_secs(30.0, 0.0), 30.0);

    let adj = VideoAdjustments {
        brightness: -200,
        contrast: 150,
        saturation: 25,
        gamma: 0,
    }
    .clamped();
    assert_eq!(adj.brightness, MIN_ADJUST);
    assert_eq!(adj.contrast, MAX_ADJUST);
    assert_eq!(adj.saturation, 25);
}

#[test]
fn validates_ab_repeat_and_formats_time() {
    assert!(AbRepeat::new(10.0, 10.0, 100.0).is_err());
    assert!(AbRepeat::new(20.0, 5.0, 100.0).is_err());
    let valid = AbRepeat::new(-2.0, 150.0, 100.0).unwrap();
    assert_eq!(valid.start_secs, 0.0);
    assert_eq!(valid.end_secs, 100.0);

    assert_eq!(format_time_hms(-1.0), "00:00:00");
    assert_eq!(format_time_hms(0.0), "00:00:00");
    assert_eq!(format_time_hms(125.9), "00:02:05");
    assert_eq!(format_time_hms(3_723.0), "01:02:03");
    assert_eq!(format_speed(1.0), "1.0x");
    assert_eq!(format_speed(1.25), "1.25x");
    assert_eq!(format_speed(1.5), "1.5x");
    assert_eq!(format_speed(0.25), "0.25x");
    assert_eq!(format_speed(9.0), "4.0x");
}

#[test]
fn computes_viewport_margins_safely() {
    let (l, t, r, b) = compute_viewport_margins(1000.0, 500.0, 50.0, 45.0, 950.0, 390.0);
    assert!((l - 0.05).abs() < 1e-6);
    assert!((t - 0.09).abs() < 1e-6);
    assert!((r - 0.0).abs() < 1e-6);
    assert!((b - 0.13).abs() < 1e-6);

    assert_eq!(
        compute_viewport_margins(0.0, 500.0, 0.0, 0.0, 0.0, 0.0),
        (0.0, 0.0, 0.0, 0.0)
    );
    let (bl, bt, br, bb) =
        compute_viewport_margins_bounded(1000.0, 600.0, 500.0, 60.0, 480.0, 210.0, 0.85);
    assert!((bl - 0.50).abs() < 1e-6);
    assert!((bt - 0.10).abs() < 1e-6);
    assert!((br - 0.02).abs() < 1e-6);
    assert!((bb - 0.55).abs() < 1e-6);
}

#[test]
fn cycles_rotation_and_formats_seek_preview() {
    assert_eq!(next_rotation_deg(0), 90);
    assert_eq!(next_rotation_deg(90), 180);
    assert_eq!(next_rotation_deg(180), 270);
    assert_eq!(next_rotation_deg(270), 0);
    assert_eq!(seek_preview_time(0.5, 120.0), "00:01:00");
    assert_eq!(seek_preview_time(-0.2, 120.0), "00:00:00");
    assert_eq!(seek_preview_time(1.5, 120.0), "00:02:00");
    assert_eq!(seek_preview_time(0.5, 0.0), "00:00:00");
}

#[test]
fn detects_high_drop_rate_and_resume_eligibility() {
    assert!(is_high_drop_rate(50, 2.0, 60.0));
    assert!(!is_high_drop_rate(2, 2.0, 60.0));
    assert!(!is_high_drop_rate(20, 0.5, 60.0));

    let p = Some(PathBuf::from("film.mkv"));
    assert!(should_save_resume(&p, 60.0, 3_600.0));
    assert!(!should_save_resume(&p, 1.0, 3_600.0));
    assert!(!should_save_resume(&p, 3_598.0, 3_600.0));
    assert!(!should_save_resume(&p, 10.0, 20.0));
    assert!(!should_save_resume(&None, 60.0, 3_600.0));
}
