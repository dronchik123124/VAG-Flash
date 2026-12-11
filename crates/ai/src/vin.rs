//! VINs are never sent (PLAN §5.9). Any text the user typed passes through
//! [`redact`] before it goes into a request.

pub const PLACEHOLDER: &str = "[VIN removed]";

/// ISO 3779 leaves out I, O and Q.
fn vin_char(c: char) -> bool {
    c.is_ascii_digit() || (c.is_ascii_uppercase() && !matches!(c, 'I' | 'O' | 'Q'))
}

fn looks_like_vin(word: &str) -> bool {
    word.len() == 17
        && word.chars().all(|c| vin_char(c.to_ascii_uppercase()))
        && word.chars().any(|c| c.is_ascii_digit())
        && word.chars().any(|c| c.is_ascii_alphabetic())
}

/// Replaces every 17-character run of VIN characters that has both letters
/// and digits. Train names contain `_`, so they are separate shorter words.
pub fn redact(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut word = String::new();
    let flush = |word: &mut String, out: &mut String| {
        if looks_like_vin(word) {
            out.push_str(PLACEHOLDER);
        } else {
            out.push_str(word);
        }
        word.clear();
    };
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            word.push(c);
        } else {
            flush(&mut word, &mut out);
            out.push(c);
        }
    }
    flush(&mut word, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn removes_vins_and_keeps_trains() {
        assert_eq!(
            redact("My VIN is SAMPLEVN000000001, train MHI2_ER_VWG11_K3342."),
            "My VIN is [VIN removed], train MHI2_ER_VWG11_K3342."
        );
        assert_eq!(redact("wvwzzz3czwe123456"), PLACEHOLDER);
        // 17 digits is a number, not a VIN; I is not a VIN letter.
        assert_eq!(redact("12345678901234567"), "12345678901234567");
        assert_eq!(redact("SAMPLEVNI00000001"), "SAMPLEVNI00000001");
        assert_eq!(
            redact("Магнітола SAMPLEVN000000001"),
            "Магнітола [VIN removed]"
        );
    }
}
