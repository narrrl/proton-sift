/// `bytes` for people, in the 1024-based units Proton itself shows.
pub fn human_bytes(bytes: u64) -> String {
    const UNITS: [&str; 6] = ["B", "KB", "MB", "GB", "TB", "PB"];
    let mut value = bytes as f64;
    let mut unit = 0;
    // 1023.95 would print as "1024.0", so it already belongs to the next unit.
    while value >= 1023.95 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    match unit {
        0 => format!("{bytes} B"),
        _ if value >= 99.95 => format!("{value:.0} {}", UNITS[unit]),
        _ => format!("{value:.1} {}", UNITS[unit]),
    }
}

/// `1 file`, `2 files`, `12,345 files`.
pub fn count(number: u64, one: &str, many: &str) -> String {
    let digits = number.to_string();
    let mut grouped = String::with_capacity(digits.len() + digits.len() / 3);
    for (position, digit) in digits.chars().enumerate() {
        if position > 0 && (digits.len() - position).is_multiple_of(3) {
            grouped.push(',');
        }
        grouped.push(digit);
    }
    format!("{grouped} {}", if number == 1 { one } else { many })
}

/// The warning that goes with numbers that leave something out.
pub fn incomplete(unreadable: u32) -> Option<String> {
    (unreadable > 0).then(|| {
        format!(
            "{} could not be read and {} missing here.",
            count(unreadable.into(), "item", "items"),
            if unreadable == 1 { "is" } else { "are" }
        )
    })
}

#[cfg(test)]
mod tests {
    use super::{count, human_bytes, incomplete};

    #[test]
    fn counts_are_grouped_and_agree_with_the_noun() {
        for (number, expected) in [
            (0, "0 files"),
            (1, "1 file"),
            (999, "999 files"),
            (1000, "1,000 files"),
            (1234567, "1,234,567 files"),
        ] {
            assert_eq!(count(number, "file", "files"), expected);
        }
        assert_eq!(incomplete(0), None);
        assert!(
            incomplete(1)
                .unwrap()
                .contains("1 item could not be read and is")
        );
    }

    #[test]
    fn sizes_read_like_protons_own() {
        for (bytes, expected) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (1536, "1.5 KB"),
            (1024 * 1024 - 1, "1.0 MB"),
            (150 * 1024 * 1024, "150 MB"),
            (5 << 30, "5.0 GB"),
        ] {
            assert_eq!(human_bytes(bytes), expected);
        }
    }
}
