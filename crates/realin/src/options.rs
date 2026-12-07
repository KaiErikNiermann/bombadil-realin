//! Values a user gives the harness, checked where they are given.

use std::fmt;
use std::str::FromStr;
use std::time::Duration;

/// A Bombadil `--time-limit`: a positive whole number with a unit, such as `90s` or `5m`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TimeLimit {
    amount: u64,
    unit: char,
}

/// Below this, a run explores too little for its result to mean much.
pub const SHORT_TIME_LIMIT: Duration = Duration::from_secs(5);

impl TimeLimit {
    #[must_use]
    pub fn duration(self) -> Duration {
        let unit_secs = match self.unit {
            's' => 1,
            'm' => 60,
            'h' => 3600,
            _ => 86_400,
        };
        Duration::from_secs(self.amount.saturating_mul(unit_secs))
    }
}

impl FromStr for TimeLimit {
    type Err = String;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        let unit = s
            .chars()
            .last()
            .filter(|c| matches!(c, 's' | 'm' | 'h' | 'd'))
            .ok_or_else(|| format!("{s:?} needs a unit: s, m, h or d (such as 90s or 5m)"))?;
        let amount: u64 = s[..s.len() - 1]
            .parse()
            .map_err(|_| format!("{s:?} is not a whole number followed by s, m, h or d"))?;
        if amount == 0 {
            return Err(format!("{s:?} would end the run before it starts"));
        }
        Ok(Self { amount, unit })
    }
}

impl fmt::Display for TimeLimit {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}{}", self.amount, self.unit)
    }
}

/// The smallest and largest viewport side the harness accepts, in pixels.
pub const VIEWPORT_RANGE: std::ops::RangeInclusive<u16> = 100..=4096;

/// Check one viewport side.
///
/// # Errors
///
/// The side is outside [`VIEWPORT_RANGE`].
pub fn parse_viewport_side(s: &str) -> Result<u16, String> {
    let v: u16 = s
        .parse()
        .map_err(|_| format!("{s:?} is not a pixel count"))?;
    if VIEWPORT_RANGE.contains(&v) {
        Ok(v)
    } else {
        Err(format!(
            "{v} px is outside {}..={} px",
            VIEWPORT_RANGE.start(),
            VIEWPORT_RANGE.end()
        ))
    }
}

/// Check an X display name such as `:3` or `:3.0`.
///
/// # Errors
///
/// It is not of the form `:N` or `:N.S`.
pub fn parse_display(s: &str) -> Result<String, String> {
    let ok = s.strip_prefix(':').is_some_and(|rest| {
        let mut parts = rest.splitn(2, '.');
        let num = |p: Option<&str>| {
            p.is_some_and(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
        };
        num(parts.next()) && parts.next().is_none_or(|p| num(Some(p)))
    });
    if ok {
        Ok(s.to_owned())
    } else {
        Err(format!("{s:?} is not a local X display such as :3"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn time_limits_parse_with_units() {
        assert_eq!(
            "90s".parse::<TimeLimit>().unwrap().duration(),
            Duration::from_secs(90)
        );
        assert_eq!(
            "5m".parse::<TimeLimit>().unwrap().duration(),
            Duration::from_secs(300)
        );
        assert_eq!("2h".parse::<TimeLimit>().unwrap().to_string(), "2h");
    }

    #[test]
    fn time_limits_without_unit_or_zero_are_refused() {
        for bad in ["90", "0s", "-5s", "1.5m", "m", "", "5 m", "5x"] {
            assert!(bad.parse::<TimeLimit>().is_err(), "{bad:?}");
        }
    }

    #[test]
    fn viewport_sides_are_range_checked() {
        assert_eq!(parse_viewport_side("1024"), Ok(1024));
        assert!(parse_viewport_side("99").is_err());
        assert!(parse_viewport_side("5000").is_err());
        assert!(parse_viewport_side("wide").is_err());
    }

    #[test]
    fn displays_must_be_local() {
        assert!(parse_display(":3").is_ok());
        assert!(parse_display(":3.0").is_ok());
        for bad in ["3", "host:3", ":", ":a", ":3.", ""] {
            assert!(parse_display(bad).is_err(), "{bad:?}");
        }
    }
}
