//! 轻量级 Unix 时间戳格式化工具（无外部时区依赖，兼容 WASM）。

use std::time::{SystemTime, UNIX_EPOCH};

/// 获取当前系统 Unix 秒级时间戳；在时间异常时回落到 0。
pub fn now_unix_secs() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// 将 Unix 秒数转换为 UTC 的 `(year, month, day, hour, minute, second)`。
///
/// 采用 Howard Hinnant 的 Civil-from-days 算法，避免引入大型日期库增加 WASM 体积。
pub fn unix_to_utc_parts(unix_secs: i64) -> (i64, u32, u32, u32, u32, u32) {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400) as u32;
    let hour = secs_of_day / 3600;
    let minute = (secs_of_day % 3600) / 60;
    let second = secs_of_day % 60;

    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let y = (yoe as i64) + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    (year, m as u32, d as u32, hour, minute, second)
}

/// 格式化为 `YYYY-MM-DD`（UTC）。
pub fn format_iso_date(unix_secs: i64) -> String {
    let (y, m, d, _, _, _) = unix_to_utc_parts(unix_secs);
    format!("{y:04}-{m:02}-{d:02}")
}

/// 格式化为 `YYYY-MM-DD HH:MM UTC`。
pub fn format_datetime(unix_secs: i64) -> String {
    let (y, m, d, hh, mm, _) = unix_to_utc_parts(unix_secs);
    format!("{y:04}-{m:02}-{d:02} {hh:02}:{mm:02} UTC")
}

/// 格式化相对时间（如 `3 days ago` 或 `3 天前`）。
pub fn format_relative(unix_secs: i64, now_secs: i64, zh: bool) -> String {
    let diff = now_secs.saturating_sub(unix_secs);
    if diff < 60 {
        return if zh { "刚刚".into() } else { "just now".into() };
    }
    let mins = diff / 60;
    if mins < 60 {
        return if zh {
            format!("{mins} 分钟前")
        } else if mins == 1 {
            "1 minute ago".into()
        } else {
            format!("{mins} minutes ago")
        };
    }
    let hours = diff / 3600;
    if hours < 24 {
        return if zh {
            format!("{hours} 小时前")
        } else if hours == 1 {
            "1 hour ago".into()
        } else {
            format!("{hours} hours ago")
        };
    }
    let days = diff / 86_400;
    if days < 30 {
        return if zh {
            format!("{days} 天前")
        } else if days == 1 {
            "yesterday".into()
        } else {
            format!("{days} days ago")
        };
    }
    let months = days / 30;
    if months < 12 {
        return if zh {
            format!("{months} 个月前")
        } else if months == 1 {
            "1 month ago".into()
        } else {
            format!("{months} months ago")
        };
    }
    let years = days / 365;
    if zh {
        format!("{years} 年前")
    } else if years == 1 {
        "1 year ago".into()
    } else {
        format!("{years} years ago")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn converts_unix_epoch_and_known_dates() {
        assert_eq!(format_iso_date(0), "1970-01-01");
        assert_eq!(format_datetime(0), "1970-01-01 00:00 UTC");
        // 2024-02-29 12:34:00 UTC = 1709210040
        assert_eq!(format_datetime(1_709_210_040), "2024-02-29 12:34 UTC");
    }

    #[test]
    fn formats_relative_time_in_both_languages() {
        let now = 1_700_000_000;
        assert_eq!(format_relative(now - 10, now, false), "just now");
        assert_eq!(format_relative(now - 10, now, true), "刚刚");
        assert_eq!(format_relative(now - 86_400, now, false), "yesterday");
        assert_eq!(format_relative(now - 86_400 * 3, now, true), "3 天前");
        assert_eq!(format_relative(now - 86_400 * 400, now, false), "1 year ago");
    }
}
