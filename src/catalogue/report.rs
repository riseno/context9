//! The daily counts side by side, to compare what two days cost.

use laravel::time::civil::Date;

use crate::catalogue::counters::{self, Counter};

/// For each counter: its name, its count of `day`, its count of `vs`, and `day`'s as a ratio of
/// that (`-` when there is nothing to compare with).
pub async fn rows(day: Date, vs: Option<Date>) -> laravel::Result<Vec<[String; 4]>> {
    let counts = counters::day(day).await?;
    let before = match vs {
        Some(vs) => counters::day(vs).await?,
        None => Default::default(),
    };
    Ok(Counter::ALL
        .iter()
        .map(|counter| {
            let name = counter.name();
            let count = counts.get(name).copied().unwrap_or(0);
            let base = before.get(name).copied().unwrap_or(0);
            let ratio = match base {
                0 => "-".to_owned(),
                _ => format!("{:.2}", count as f64 / base as f64),
            };
            [name.to_owned(), count.to_string(), base.to_string(), ratio]
        })
        .collect())
}
