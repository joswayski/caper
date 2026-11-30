//! How dates read, as each person chooses on this device: the per-device
//! preference `caper.dateFormat.v1` (`auto`, `mdy`, `dmy` or `ymd`), with
//! `auto` following the system's date order. Numeric dates follow the order
//! ("11/28/26", "28/11/26", "2026-11-28"); written dates put the day first
//! only for day/month/year ("30 Nov 2026"), else the month ("Nov 30, 2026").
//! Clock times are unaffected.
//!
//! Apps call [`set`] at startup and whenever the choice changes; formatters
//! read [`current`], so views pick up a change on their next rebuild.

use chrono::{Datelike, NaiveDate};
use std::sync::atomic::{AtomicU8, Ordering};

/// The preference's key, the same on every client.
pub const KEY: &str = "caper.dateFormat.v1";

/// The stored choice.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateFormat {
    #[default]
    Auto,
    Mdy,
    Dmy,
    Ymd,
}

/// The order dates actually read in, once `auto` is resolved.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum DateOrder {
    #[default]
    Mdy,
    Dmy,
    Ymd,
}

impl DateFormat {
    /// Settings' order.
    pub const ALL: [Self; 4] = [Self::Auto, Self::Mdy, Self::Dmy, Self::Ymd];

    /// A stored value; anything unknown (or nothing) is `auto`.
    pub fn from_value(value: &str) -> Self {
        match value {
            "mdy" => Self::Mdy,
            "dmy" => Self::Dmy,
            "ymd" => Self::Ymd,
            _ => Self::Auto,
        }
    }

    pub fn value(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Mdy => "mdy",
            Self::Dmy => "dmy",
            Self::Ymd => "ymd",
        }
    }

    /// Settings' name for it.
    pub fn label(self) -> &'static str {
        match self {
            Self::Auto => "Automatic",
            Self::Mdy => "Month/Day/Year",
            Self::Dmy => "Day/Month/Year",
            Self::Ymd => "Year-Month-Day",
        }
    }

    /// The order it reads in: `auto` asks the system.
    pub fn order(self) -> DateOrder {
        match self {
            Self::Auto => system_order(),
            Self::Mdy => DateOrder::Mdy,
            Self::Dmy => DateOrder::Dmy,
            Self::Ymd => DateOrder::Ymd,
        }
    }

    /// Settings' example: December 31 of `today`'s year as numeric dates show
    /// it, "31/12/26", so day and month can't be mistaken for each other.
    pub fn example(self, today: NaiveDate) -> String {
        let sample = NaiveDate::from_ymd_opt(today.year(), 12, 31).unwrap_or(today);
        numeric(sample, self.order())
    }
}

impl DateOrder {
    /// Settings' name for it, as under Automatic: "Using Day/Month/Year".
    pub fn label(self) -> &'static str {
        match self {
            Self::Mdy => "Month/Day/Year",
            Self::Dmy => "Day/Month/Year",
            Self::Ymd => "Year-Month-Day",
        }
    }
}

/// The order formatters use until an app calls [`set`]: today's US format.
static CURRENT: AtomicU8 = AtomicU8::new(0);

/// Makes `format` the one dates read in, returning its resolved order.
pub fn set(format: DateFormat) -> DateOrder {
    let order = format.order();
    CURRENT.store(order as u8, Ordering::Relaxed);
    order
}

/// The order dates read in now.
pub fn current() -> DateOrder {
    match CURRENT.load(Ordering::Relaxed) {
        1 => DateOrder::Dmy,
        2 => DateOrder::Ymd,
        _ => DateOrder::Mdy,
    }
}

/// "11/28/26", "28/11/26" or "2026-11-28".
pub fn numeric(date: NaiveDate, order: DateOrder) -> String {
    date.format(match order {
        DateOrder::Mdy => "%-m/%-d/%y",
        DateOrder::Dmy => "%-d/%-m/%y",
        DateOrder::Ymd => "%Y-%m-%d",
    })
    .to_string()
}

/// A date divider: "Saturday, November 28, 2026" or "Saturday, 28 November 2026".
pub fn long(date: NaiveDate, order: DateOrder) -> String {
    date.format(match order {
        DateOrder::Dmy => "%A, %-d %B %Y",
        DateOrder::Mdy | DateOrder::Ymd => "%A, %B %-d, %Y",
    })
    .to_string()
}

/// "Nov 28, 2026" or "28 Nov 2026".
pub fn medium(date: NaiveDate, order: DateOrder) -> String {
    date.format(match order {
        DateOrder::Dmy => "%-d %b %Y",
        DateOrder::Mdy | DateOrder::Ymd => "%b %-d, %Y",
    })
    .to_string()
}

/// "Nov 28" or "28 Nov", for dates in this year.
pub fn short(date: NaiveDate, order: DateOrder) -> String {
    date.format(match order {
        DateOrder::Dmy => "%-d %b",
        DateOrder::Mdy | DateOrder::Ymd => "%b %-d",
    })
    .to_string()
}

/// The system's date order, or month/day/year when it can't be read.
pub fn system_order() -> DateOrder {
    #[cfg(target_os = "windows")]
    {
        let international = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
            .open_subkey("Control Panel\\International")
            .ok();
        let read = |name: &str| {
            international
                .as_ref()
                .and_then(|key| key.get_value::<String, _>(name).ok())
        };
        if let Some(order) = read("sShortDate").and_then(|pattern| pattern_order(&pattern)) {
            return order;
        }
        // The legacy order: 0 month first, 1 day first, 2 year first.
        match read("iDate").as_deref() {
            Some("1") => return DateOrder::Dmy,
            Some("2") => return DateOrder::Ymd,
            Some("0") => return DateOrder::Mdy,
            _ => {}
        }
    }
    ["LC_ALL", "LC_TIME", "LANG"]
        .into_iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .map_or(DateOrder::Mdy, |locale| locale_order(&locale))
}

/// The order of a Windows short date pattern ("dd/MM/yyyy", "M/d/yyyy",
/// "yyyy-MM-dd"), by which of day, month and year comes first.
pub fn pattern_order(pattern: &str) -> Option<DateOrder> {
    let mut quoted = false;
    for c in pattern.chars() {
        match c {
            '\'' => quoted = !quoted,
            _ if quoted => {}
            'd' => return Some(DateOrder::Dmy),
            'M' => return Some(DateOrder::Mdy),
            'y' => return Some(DateOrder::Ymd),
            _ => {}
        }
    }
    None
}

/// The order a POSIX locale's region writes dates in ("en_US.UTF-8" →
/// month first, "sv_SE" → year first, "en_GB" → day first). `C`, `POSIX`
/// and locales without a region keep month/day/year.
pub fn locale_order(locale: &str) -> DateOrder {
    let name = locale.split(['.', '@']).next().unwrap_or_default();
    let Some(region) = name.split(['_', '-']).nth(1) else {
        return DateOrder::Mdy;
    };
    match region.to_ascii_uppercase().as_str() {
        "US" | "PH" | "PR" | "FM" | "MH" | "PW" => DateOrder::Mdy,
        "CA" | "CN" | "HU" | "IR" | "JP" | "KP" | "KR" | "LT" | "MN" | "SE" | "TW" => {
            DateOrder::Ymd
        }
        _ => DateOrder::Dmy,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn nov_28() -> NaiveDate {
        NaiveDate::from_ymd_opt(2026, 11, 28).unwrap()
    }

    #[test]
    fn numeric_dates_follow_the_order() {
        assert_eq!(numeric(nov_28(), DateOrder::Mdy), "11/28/26");
        assert_eq!(numeric(nov_28(), DateOrder::Dmy), "28/11/26");
        assert_eq!(numeric(nov_28(), DateOrder::Ymd), "2026-11-28");
        let march_5 = NaiveDate::from_ymd_opt(2027, 3, 5).unwrap();
        assert_eq!(numeric(march_5, DateOrder::Dmy), "5/3/27");
        assert_eq!(numeric(march_5, DateOrder::Ymd), "2027-03-05");
    }

    #[test]
    fn written_dates_put_the_day_first_only_for_day_month_year() {
        let date = nov_28();
        assert_eq!(long(date, DateOrder::Mdy), "Saturday, November 28, 2026");
        assert_eq!(long(date, DateOrder::Ymd), "Saturday, November 28, 2026");
        assert_eq!(long(date, DateOrder::Dmy), "Saturday, 28 November 2026");
        assert_eq!(medium(date, DateOrder::Mdy), "Nov 28, 2026");
        assert_eq!(medium(date, DateOrder::Ymd), "Nov 28, 2026");
        assert_eq!(medium(date, DateOrder::Dmy), "28 Nov 2026");
        assert_eq!(short(date, DateOrder::Mdy), "Nov 28");
        assert_eq!(short(date, DateOrder::Ymd), "Nov 28");
        assert_eq!(short(date, DateOrder::Dmy), "28 Nov");
    }

    #[test]
    fn stored_values_round_trip_and_unknown_ones_are_automatic() {
        for format in DateFormat::ALL {
            assert_eq!(DateFormat::from_value(format.value()), format);
        }
        assert_eq!(DateFormat::from_value(""), DateFormat::Auto);
        assert_eq!(DateFormat::from_value("MDY"), DateFormat::Auto);
        assert_eq!(DateFormat::Dmy.example(nov_28()), "31/12/26");
        assert_eq!(DateFormat::Mdy.example(nov_28()), "12/31/26");
        assert_eq!(DateOrder::Dmy.label(), DateFormat::Dmy.label());
        assert_eq!(DateFormat::Ymd.label(), "Year-Month-Day");
    }

    #[test]
    fn locales_and_patterns_give_their_order() {
        for (locale, order) in [
            ("en_US.UTF-8", DateOrder::Mdy),
            ("en_PH", DateOrder::Mdy),
            ("C", DateOrder::Mdy),
            ("POSIX", DateOrder::Mdy),
            ("C.UTF-8", DateOrder::Mdy),
            ("en_GB.UTF-8", DateOrder::Dmy),
            ("de_DE@euro", DateOrder::Dmy),
            ("fr_CA.UTF-8", DateOrder::Ymd),
            ("sv_SE.UTF-8", DateOrder::Ymd),
            ("ja_JP.eucJP", DateOrder::Ymd),
            ("zh-CN", DateOrder::Ymd),
        ] {
            assert_eq!(locale_order(locale), order, "{locale}");
        }
        assert_eq!(pattern_order("M/d/yyyy"), Some(DateOrder::Mdy));
        assert_eq!(pattern_order("dd/MM/yyyy"), Some(DateOrder::Dmy));
        assert_eq!(pattern_order("yyyy-MM-dd"), Some(DateOrder::Ymd));
        assert_eq!(pattern_order("'Day' d.M.yyyy"), Some(DateOrder::Dmy));
        assert_eq!(pattern_order(""), None);
    }
}
