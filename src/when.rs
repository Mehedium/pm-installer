//! Dates and times as people read them here: the day first, and twelve hours. What has to sort,
//! such as the names of log files, keeps the year first.

/// `2026-12-23` as `23-12-2026`. Anything else stays as it is.
pub fn day_first(date: &str) -> String {
    let parts: Vec<&str> = date.split('-').collect();
    match parts[..] {
        [y, m, d] if y.len() == 4 && [y, m, d].iter().all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit())) => format!("{d:0>2}-{m:0>2}-{y}"),
        _ => date.to_owned(),
    }
}

/// `14:05` or `14-05-09` as `2:05 PM`. Anything else stays as it is.
pub fn twelve(time: &str) -> String {
    let mut parts = time.split([':', '-']);
    let (Some(hour), Some(minute)) = (parts.next().and_then(|h| h.parse::<u32>().ok()).filter(|h| *h < 24), parts.next().filter(|m| m.len() == 2)) else { return time.to_owned() };
    format!("{}:{minute} {}", (hour + 11) % 12 + 1, if hour < 12 { "AM" } else { "PM" })
}

/// Both, from what [`crate::win::now`] says or from the name of a log.
pub fn both(date: &str, time: &str) -> String {
    format!("{} {}", day_first(date), twelve(time))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_like_a_clock_on_the_wall() {
        assert_eq!(["2026-12-03", "2026-1-9", "today", "", "23-12-2026"].map(day_first), ["03-12-2026", "09-01-2026", "today", "", "23-12-2026"]);
        assert_eq!(["00:05", "09-07-59", "11:59", "12:00", "12-30-00", "13:00", "23:59"].map(twelve), ["12:05 AM", "9:07 AM", "11:59 AM", "12:00 PM", "12:30 PM", "1:00 PM", "11:59 PM"]);
        assert_eq!(["", "24:00", "later"].map(twelve), ["", "24:00", "later"]);
        assert_eq!(both("2026-12-23", "14-05-09"), "23-12-2026 2:05 PM");
    }
}
