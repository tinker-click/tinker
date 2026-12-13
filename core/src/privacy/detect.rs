//! Personal data recognised by its shape: emails, IBANs, card numbers,
//! international phone numbers and Portuguese tax numbers (NIF). Every
//! detector with a check digit verifies it, so ordinary numbers rarely match.

use super::classify::Category;
use regex::Regex;
use std::sync::LazyLock;

struct Detector {
    category: Category,
    pattern: Regex,
    /// A further check on a match (a checksum).
    valid: fn(&str) -> bool,
}

fn always(_: &str) -> bool {
    true
}

static DETECTORS: LazyLock<Vec<Detector>> = LazyLock::new(|| {
    let d = |category, pattern: &str, valid| Detector {
        category,
        pattern: Regex::new(pattern).expect("a valid detector pattern"),
        valid,
    };
    vec![
        d(
            Category::Email,
            r"[A-Za-z0-9._%+\-]+@[A-Za-z0-9\-]+(?:\.[A-Za-z0-9\-]+)*\.[A-Za-z]{2,}",
            always,
        ),
        d(
            Category::Iban,
            r"\b[A-Z]{2}\d{2}(?: ?[A-Z0-9]{4}){2,7}(?: ?[A-Z0-9]{1,3})?\b",
            iban_ok,
        ),
        d(Category::Card, r"\b\d(?:[ \-]?\d){12,18}\b", card_ok),
        d(
            Category::Phone,
            r"\+\d{1,3}(?:[ .\-]?\(?\d{1,4}\)?)(?:[ .\-]?\d{2,4}){2,4}\b",
            phone_ok,
        ),
        d(Category::Id, r"\b\d{9}\b", nif_ok),
    ]
});

/// The personal data in `text`: (start, end, category), in order, without overlaps.
pub fn find(text: &str) -> Vec<(usize, usize, Category)> {
    let mut hits: Vec<(usize, usize, Category)> = Vec::new();
    for d in DETECTORS.iter() {
        let numeric = matches!(d.category, Category::Card | Category::Id);
        for m in d.pattern.find_iter(text) {
            if numeric && part_of_number(text, m.start(), m.end()) {
                continue;
            }
            if (d.valid)(m.as_str()) {
                hits.push((m.start(), m.end(), d.category));
            }
        }
    }
    // Earliest first, then longest; drop what overlaps a hit already kept.
    hits.sort_by(|a, b| a.0.cmp(&b.0).then(b.1.cmp(&a.1)));
    let mut out: Vec<(usize, usize, Category)> = Vec::new();
    for h in hits {
        if out.last().map_or(true, |last| h.0 >= last.1) {
            out.push(h);
        }
    }
    out
}

/// Whether the digits at `start..end` are only part of a larger number: a decimal point or comma joins them to
/// more digits (`103906991.19`, `0.123456789`, `1,123456789`). `\b` stops at the point, so the pattern alone
/// would take the whole-number part of a total for a tax or card number.
fn part_of_number(text: &str, start: usize, end: usize) -> bool {
    let b = text.as_bytes();
    let sep = |c: u8| c == b'.' || c == b',';
    let digit = |i: usize| b.get(i).is_some_and(|c| c.is_ascii_digit());
    let before = start >= 2 && sep(b[start - 1]) && digit(start - 2);
    let after = b.get(end).is_some_and(|&c| sep(c)) && digit(end + 1);
    before || after
}

/// What the whole of `value` is, when a detector matches all of it.
pub fn whole(value: &str) -> Option<Category> {
    let v = value.trim();
    if v.is_empty() {
        return None;
    }
    DETECTORS.iter().find_map(|d| {
        d.pattern
            .find(v)
            .filter(|m| m.start() == 0 && m.end() == v.len() && (d.valid)(v))
            .map(|_| d.category)
    })
}

fn digits(s: &str) -> Vec<u32> {
    s.chars().filter_map(|c| c.to_digit(10)).collect()
}

/// Mod-97 check of an IBAN (ISO 13616).
fn iban_ok(s: &str) -> bool {
    let compact: String = s.chars().filter(|c| !c.is_whitespace()).collect();
    if !(15..=34).contains(&compact.len()) {
        return false;
    }
    let (head, tail) = compact.split_at(4);
    let mut rem: u64 = 0;
    for c in tail.chars().chain(head.chars()) {
        let n = match c {
            '0'..='9' => c as u64 - '0' as u64,
            'A'..='Z' => c as u64 - 'A' as u64 + 10,
            _ => return false,
        };
        rem = if n >= 10 {
            (rem * 100 + n) % 97
        } else {
            (rem * 10 + n) % 97
        };
    }
    rem == 1
}

/// Luhn check of a 13 to 19 digit card number.
fn card_ok(s: &str) -> bool {
    let d = digits(s);
    if !(13..=19).contains(&d.len()) {
        return false;
    }
    let sum: u32 = d
        .iter()
        .rev()
        .enumerate()
        .map(|(i, &n)| {
            if i % 2 == 1 {
                let x = n * 2;
                if x > 9 {
                    x - 9
                } else {
                    x
                }
            } else {
                n
            }
        })
        .sum();
    sum % 10 == 0
}

fn phone_ok(s: &str) -> bool {
    (8..=15).contains(&digits(s).len())
}

/// The check digit of a Portuguese NIF/NIPC (mod 11).
fn nif_ok(s: &str) -> bool {
    let d = digits(s);
    if d.len() != 9 || !matches!(d[0], 1 | 2 | 3 | 5 | 6 | 8 | 9) {
        return false;
    }
    let sum: u32 = d[..8]
        .iter()
        .enumerate()
        .map(|(i, n)| n * (9 - i as u32))
        .sum();
    let check = match sum % 11 {
        0 | 1 => 0,
        r => 11 - r,
    };
    check == d[8]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_personal_data_and_checks_digits() {
        let text = "Write to ana.silva@example.pt or call +351 912 345 678. IBAN PT50 0002 0123 1234 5678 9015 4, NIF 123456789, card 4111 1111 1111 1111.";
        let found: Vec<(&str, Category)> = find(text)
            .into_iter()
            .map(|(s, e, c)| (&text[s..e], c))
            .collect();
        assert_eq!(
            found,
            vec![
                ("ana.silva@example.pt", Category::Email),
                ("+351 912 345 678", Category::Phone),
                ("PT50 0002 0123 1234 5678 9015 4", Category::Iban),
                ("123456789", Category::Id),
                ("4111 1111 1111 1111", Category::Card),
            ]
        );
    }

    #[test]
    fn ordinary_numbers_are_left_alone() {
        // Wrong check digits, totals and dates.
        assert!(find("Order 123456780 came to 1234.56 on 2024-05-01.").is_empty());
        assert!(find("card 4111 1111 1111 1112").is_empty());
        assert!(find("PT50 0002 0123 1234 5678 9015 5").is_empty());
    }

    #[test]
    fn digits_inside_a_decimal_number_are_not_an_id() {
        // 103906991 and 123456789 pass the NIF check digit, 4111111111111111 the card one.
        assert!(find(r#"{"total":103906991.19459291}"#).is_empty());
        assert!(find("0.123456789 and 7,123456789 and 4111111111111111.5").is_empty());
        // On its own, at the end of a sentence or in a list, it still is.
        assert_eq!(find("NIF 123456789.").len(), 1);
        assert_eq!(find("123456789, 103906991").len(), 2);
    }

    #[test]
    fn whole_values() {
        assert_eq!(whole(" joao@x.pt "), Some(Category::Email));
        assert_eq!(whole("123456789"), Some(Category::Id));
        assert_eq!(whole("mail joao@x.pt"), None);
        assert_eq!(whole("Lisboa"), None);
    }
}
