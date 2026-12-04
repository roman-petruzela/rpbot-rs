//! Basic bot health commands: `/ping`, `/status`.

use std::time::{Duration, Instant};

use poise::CreateReply;

use crate::bot::{Context, Error};

/// Změří odezvu bota.
#[poise::command(slash_command)]
pub async fn ping(ctx: Context<'_>) -> Result<(), Error> {
    let start = Instant::now();
    let reply = ctx.say("Pong!").await?;
    let api = start.elapsed();
    let content = format!(
        "Pong! Gateway: **{}**, API: **{} ms**",
        format_latency(ctx.ping().await),
        api.as_millis()
    );
    reply
        .edit(ctx, CreateReply::default().content(content))
        .await?;
    Ok(())
}

/// Zobrazí stav bota (verze, uptime, paměť, odezva).
#[poise::command(slash_command)]
pub async fn status(ctx: Context<'_>) -> Result<(), Error> {
    // /proc is an in-memory filesystem, so this read does not block the runtime.
    let memory = std::fs::read_to_string("/proc/self/status")
        .ok()
        .as_deref()
        .and_then(parse_vm_rss_kib)
        .map_or_else(
            || "neznámá".to_owned(),
            |kib| format!("{:.1} MiB", kib as f64 / 1024.0),
        );
    let lines = [
        format!("Verze: **{}**", env!("CARGO_PKG_VERSION")),
        format!(
            "Uptime: **{}**",
            format_uptime(ctx.data().started_at.elapsed())
        ),
        format!("Paměť (RSS): **{memory}**"),
        format!("Gateway latence: **{}**", format_latency(ctx.ping().await)),
        format!("Servery: **{}**", ctx.cache().guild_count()),
    ];
    ctx.say(lines.join("\n")).await?;
    Ok(())
}

/// Shard latency is zero until the first heartbeat is acknowledged.
fn format_latency(latency: Duration) -> String {
    if latency.is_zero() {
        "zatím neměřeno".to_owned()
    } else {
        format!("{} ms", latency.as_millis())
    }
}

fn format_uptime(uptime: Duration) -> String {
    let secs = uptime.as_secs();
    let (days, hours, minutes, seconds) =
        (secs / 86_400, secs / 3_600 % 24, secs / 60 % 60, secs % 60);
    if days > 0 {
        format!("{days} d {hours} h {minutes} min")
    } else if hours > 0 {
        format!("{hours} h {minutes} min")
    } else {
        format!("{minutes} min {seconds} s")
    }
}

/// Resident memory in KiB from the `VmRSS:` line of `/proc/self/status`.
fn parse_vm_rss_kib(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uptime_formatting() {
        assert_eq!(format_uptime(Duration::from_secs(5)), "0 min 5 s");
        assert_eq!(format_uptime(Duration::from_secs(3_725)), "1 h 2 min");
        assert_eq!(format_uptime(Duration::from_secs(90_061)), "1 d 1 h 1 min");
    }

    #[test]
    fn latency_formatting() {
        assert_eq!(format_latency(Duration::ZERO), "zatím neměřeno");
        assert_eq!(format_latency(Duration::from_millis(42)), "42 ms");
    }

    #[test]
    fn vm_rss_is_parsed() {
        let status = "Name:\trpbot\nVmPeak:\t  20000 kB\nVmRSS:\t   12345 kB\nThreads:\t4\n";
        assert_eq!(parse_vm_rss_kib(status), Some(12345));
        assert_eq!(parse_vm_rss_kib("Name:\trpbot\n"), None);
    }

    #[test]
    fn real_proc_status_has_vm_rss() {
        let status = std::fs::read_to_string("/proc/self/status").unwrap();
        assert!(parse_vm_rss_kib(&status).unwrap() > 0);
    }
}
