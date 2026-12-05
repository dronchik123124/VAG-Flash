/// Units of 360 / 2^32 degrees, the scale the MST2 database uses for both axes.
const UNITS_PER_DEGREE: f64 = 4_294_967_296.0 / 360.0;

fn units(degrees: f64) -> u32 {
    // Negative angles wrap, as in a two's complement 32-bit angle.
    (degrees * UNITS_PER_DEGREE).round() as i64 as u32
}

fn spread(v: u32) -> u64 {
    let mut x = u64::from(v);
    x = (x | (x << 16)) & 0x0000_ffff_0000_ffff;
    x = (x | (x << 8)) & 0x00ff_00ff_00ff_00ff;
    x = (x | (x << 4)) & 0x0f0f_0f0f_0f0f_0f0f;
    x = (x | (x << 2)) & 0x3333_3333_3333_3333;
    (x | (x << 1)) & 0x5555_5555_5555_5555
}

/// Longitude in the even bits, latitude in the odd bits. The layout and scale were
/// worked out by comparing a reference database with the same points stored as
/// plain coordinates; they agree to within the float32 rounding of the latter.
pub fn code(lat: f64, lon: f64) -> i64 {
    (spread(units(lon)) | (spread(units(lat)) << 1)) as i64
}

#[cfg(test)]
fn unspread(mut x: u64) -> u32 {
    x &= 0x5555_5555_5555_5555;
    x = (x | (x >> 1)) & 0x3333_3333_3333_3333;
    x = (x | (x >> 2)) & 0x0f0f_0f0f_0f0f_0f0f;
    x = (x | (x >> 4)) & 0x00ff_00ff_00ff_00ff;
    x = (x | (x >> 8)) & 0x0000_ffff_0000_ffff;
    ((x | (x >> 16)) & 0xffff_ffff) as u32
}

#[cfg(test)]
pub fn decode(code: i64) -> (f64, f64) {
    let c = code as u64;
    let angle = |v: u32| f64::from(v as i32) / UNITS_PER_DEGREE;
    (angle(unspread(c >> 1)), angle(unspread(c)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_a_value_from_the_reference_database() {
        // First point of the reference package: stored as 655478983031370250 and, in the
        // High database, as these float32 coordinates.
        let (lat, lon) = (49.210_527_420_043_945, 28.483_370_780_944_824);
        let reference = 655_478_983_031_370_250_i64;
        let ours = code(lat, lon);
        let (a, b) = (decode(ours), decode(reference));
        assert!(
            (a.0 - b.0).abs() < 1e-5 && (a.1 - b.1).abs() < 1e-5,
            "{a:?} {b:?}"
        );
        assert!((a.0 - lat).abs() < 1e-6 && (a.1 - lon).abs() < 1e-6);
    }

    #[test]
    fn round_trips_within_one_unit_including_other_hemispheres() {
        for (lat, lon) in [
            (0.0, 0.0),
            (50.4501, 30.5234),
            (-33.8688, 151.2093),
            (40.7128, -74.006),
            (89.99, 179.99),
            (-89.99, -179.99),
        ] {
            let (la, lo) = decode(code(lat, lon));
            assert!(
                (la - lat).abs() < 1e-7 && (lo - lon).abs() < 1e-7,
                "{lat} {lon} -> {la} {lo}"
            );
        }
    }

    #[test]
    fn axes_sit_in_the_expected_bits() {
        // 90 degrees north on a 2^32 scale is 2^30, which lands on odd bit 61.
        assert_eq!(code(90.0, 0.0), 1_i64 << 61);
        assert_eq!(code(0.0, 90.0), 1_i64 << 60);
        assert_eq!(code(0.0, 0.0), 0);
    }
}
