//! Conversión mínima entre fechas civiles y segundos epoch (UTC), sin dependencias.

/// Días desde 1970-01-01 para una fecha del calendario gregoriano proléptico.
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inversa de [`days_from_civil`].
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// `YYYY-MM-DDTHH:MM:SSZ`
pub fn format_iso(epoch: i64) -> String {
    let (y, m, d) = civil_from_days(epoch.div_euclid(86_400));
    let s = epoch.rem_euclid(86_400);
    format!(
        "{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z",
        s / 3600,
        s / 60 % 60,
        s % 60
    )
}

/// `YYYY-MM-DD`
pub fn format_date(epoch: i64) -> String {
    let (y, m, d) = civil_from_days(epoch.div_euclid(86_400));
    format!("{y:04}-{m:02}-{d:02}")
}

fn digits(s: &str, max: usize) -> Option<i64> {
    (!s.is_empty() && s.len() <= max && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

fn days_in_month(y: i64, m: u32) -> u32 {
    match m {
        2 if y % 4 == 0 && (y % 100 != 0 || y % 400 == 0) => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// Interpreta `YYYY-MM-DD`, `YYYY/MM/DD`, `DD/MM/YYYY` o `DD-MM-YYYY`, con hora
/// opcional (`HH:MM[:SS[.fff]]`) y zona opcional (`Z`, `±HH:MM`). Devuelve epoch UTC.
pub fn parse_timestamp(s: &str) -> Option<i64> {
    let s = s.trim();
    if s.len() < 8 || !s.is_ascii() {
        return None;
    }
    let cut = s.find(['T', ' ']).unwrap_or(s.len());
    let (date, time) = (&s[..cut], s[cut..].trim_start_matches(['T', ' ']));
    let sep = if date.contains('-') { '-' } else { '/' };
    let mut it = date.split(sep);
    let (a, b, c) = (it.next()?, it.next()?, it.next()?);
    if it.next().is_some() {
        return None;
    }
    let (y, m, d) = if a.len() == 4 {
        (digits(a, 4)?, digits(b, 2)?, digits(c, 2)?)
    } else if c.len() == 4 {
        (digits(c, 4)?, digits(b, 2)?, digits(a, 2)?)
    } else {
        return None;
    };
    if !(1..=12).contains(&m) || d < 1 || d > i64::from(days_in_month(y, m as u32)) {
        return None;
    }
    let mut epoch = days_from_civil(y, m as u32, d as u32) * 86_400;
    if time.is_empty() {
        return Some(epoch);
    }
    let zone = time.find(['Z', 'z', '+', '-']).unwrap_or(time.len());
    let (clock, tz) = (time[..zone].trim(), &time[zone..]);
    let mut it = clock.split(':');
    let h = digits(it.next()?, 2)?;
    let mi = digits(it.next()?, 2)?;
    let sec = match it.next() {
        Some(x) => digits(x.split('.').next()?, 2)?,
        None => 0,
    };
    if h > 23 || mi > 59 || sec > 60 {
        return None;
    }
    epoch += h * 3600 + mi * 60 + sec;
    if tz.len() > 1 {
        let t = tz[1..].replace(':', "");
        let hh = digits(t.get(..2)?, 2)?;
        let mm = t.get(2..4).map_or(Some(0), |x| digits(x, 2))?;
        let off = hh * 3600 + mm * 60;
        epoch += if tz.starts_with('-') { off } else { -off };
    }
    Some(epoch)
}

/// Normaliza un entero epoch expresado en s, ms, µs o ns a segundos.
pub fn normalize_epoch(v: i64) -> i64 {
    match v.unsigned_abs() {
        0..=99_999_999_999 => v,
        100_000_000_000..=99_999_999_999_999 => v.div_euclid(1_000),
        100_000_000_000_000..=99_999_999_999_999_999 => v.div_euclid(1_000_000),
        _ => v.div_euclid(1_000_000_000),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_common_formats() {
        assert_eq!(parse_timestamp("1970-01-01"), Some(0));
        assert_eq!(parse_timestamp("2024-02-29T12:30:15Z"), Some(1_709_209_815));
        assert_eq!(
            parse_timestamp("2024-02-29 14:30:15+02:00"),
            Some(1_709_209_815)
        );
        assert_eq!(parse_timestamp("29/02/2024"), parse_timestamp("2024-02-29"));
        assert_eq!(parse_timestamp("2023-02-29"), None);
        assert_eq!(parse_timestamp("1234-5678"), None);
        assert_eq!(parse_timestamp("12345678"), None);
    }

    #[test]
    fn iso_round_trip() {
        for t in [-86_401, 0, 951_782_400, 1_709_209_815, 4_102_444_799] {
            assert_eq!(parse_timestamp(&format_iso(t)), Some(t));
        }
    }

    #[test]
    fn epoch_units() {
        assert_eq!(normalize_epoch(1_700_000_000), 1_700_000_000);
        assert_eq!(normalize_epoch(1_700_000_000_000), 1_700_000_000);
    }
}
