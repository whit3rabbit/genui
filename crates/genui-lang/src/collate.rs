//! `@Sort` compares strings with JavaScript `localeCompare` (section 3.4), which is ICU
//! collation in practice. This is a dependency-free approximation of the root collation for
//! Latin text: base letters first, then accents, then case (lowercase before uppercase).
//! Punctuation sorts before digits, and digits before letters. Scripts other than Latin fall
//! back to code point order at the primary level.

use std::cmp::Ordering;

pub fn compare(a: &str, b: &str) -> Ordering {
    let ka: Vec<Key> = a.chars().map(key).collect();
    let kb: Vec<Key> = b.chars().map(key).collect();
    let primary = |k: &[Key]| k.iter().map(|k| (k.class, k.base)).collect::<Vec<_>>();
    primary(&ka)
        .cmp(&primary(&kb))
        .then_with(|| {
            let acc = |k: &[Key]| k.iter().map(|k| k.accent).collect::<Vec<_>>();
            acc(&ka).cmp(&acc(&kb))
        })
        .then_with(|| {
            let case = |k: &[Key]| k.iter().map(|k| k.upper).collect::<Vec<_>>();
            case(&ka).cmp(&case(&kb))
        })
        .then_with(|| a.cmp(b))
}

#[derive(Clone, Copy)]
struct Key {
    class: u8,
    base: char,
    accent: u8,
    upper: bool,
}

fn key(c: char) -> Key {
    let (base, accent) = fold(c);
    let lower = base.to_lowercase().next().unwrap_or(base);
    let upper = base != lower || c.is_uppercase();
    let class = if c.is_whitespace() {
        0
    } else if c.is_alphabetic() {
        3
    } else if c.is_numeric() {
        2
    } else {
        1
    };
    Key {
        class,
        base: lower,
        accent,
        upper,
    }
}

/// Strip a Latin-1 or Latin Extended-A accent: the base letter and an accent rank.
fn fold(c: char) -> (char, u8) {
    const TABLE: &[(&str, char)] = &[
        ("àáâãäåāăą", 'a'),
        ("ÀÁÂÃÄÅĀĂĄ", 'A'),
        ("çćĉċč", 'c'),
        ("ÇĆĈĊČ", 'C'),
        ("ďđ", 'd'),
        ("ĎĐ", 'D'),
        ("èéêëēĕėęě", 'e'),
        ("ÈÉÊËĒĔĖĘĚ", 'E'),
        ("ĝğġģ", 'g'),
        ("ĜĞĠĢ", 'G'),
        ("ĥħ", 'h'),
        ("ĤĦ", 'H'),
        ("ìíîïĩīĭįı", 'i'),
        ("ÌÍÎÏĨĪĬĮİ", 'I'),
        ("ĵ", 'j'),
        ("Ĵ", 'J'),
        ("ķ", 'k'),
        ("Ķ", 'K'),
        ("ĺļľŀł", 'l'),
        ("ĹĻĽĿŁ", 'L'),
        ("ñńņňŉ", 'n'),
        ("ÑŃŅŇ", 'N'),
        ("òóôõöøōŏő", 'o'),
        ("ÒÓÔÕÖØŌŎŐ", 'O'),
        ("ŕŗř", 'r'),
        ("ŔŖŘ", 'R'),
        ("śŝşš", 's'),
        ("ŚŜŞŠ", 'S'),
        ("ţťŧ", 't'),
        ("ŢŤŦ", 'T'),
        ("ùúûüũūŭůűų", 'u'),
        ("ÙÚÛÜŨŪŬŮŰŲ", 'U'),
        ("ŵ", 'w'),
        ("Ŵ", 'W'),
        ("ýÿŷ", 'y'),
        ("ÝŸŶ", 'Y'),
        ("źżž", 'z'),
        ("ŹŻŽ", 'Z'),
    ];
    for (accented, base) in TABLE {
        if let Some(pos) = accented.chars().position(|x| x == c) {
            return (*base, pos as u8 + 1);
        }
    }
    (c, 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_the_spec_fixture() {
        let mut v = vec!["b", "B", "a", "é", "Z"];
        v.sort_by(|a, b| compare(a, b));
        assert_eq!(v, vec!["a", "b", "B", "é", "Z"]);
    }

    #[test]
    fn accents_after_base_letter() {
        assert_eq!(compare("e", "é"), Ordering::Less);
        assert_eq!(compare("é", "f"), Ordering::Less);
    }
}
