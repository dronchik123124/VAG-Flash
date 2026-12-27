//! Error codes as people type them, for the exact lookup in the catalog.

/// Lower-case, with runs of anything but letters and digits as one `_`,
/// so `Speech-Check`, `speech_check` and ` SPEECH CHECK ` compare equal.
pub fn normalize_code(code: &str) -> String {
    let mut out = String::new();
    let mut gap = false;
    for c in code.trim().chars() {
        if c.is_alphanumeric() {
            if gap && !out.is_empty() {
                out.push('_');
            }
            gap = false;
            out.extend(c.to_lowercase());
        } else {
            gap = true;
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_compare_loosely() {
        assert_eq!(normalize_code(" Speech_Check "), "speech_check");
        assert_eq!(normalize_code("SPEECH-check"), "speech_check");
        assert_eq!(normalize_code("Fehler 0x1F"), "fehler_0x1f");
        assert_eq!(normalize_code("  "), "");
    }
}
