//! Panic hook: every panic is written synchronously to `<log dir>/crash-<timestamp>.log`
//! (so it survives even if the process dies right after) and to the tracing log.
//!
//! The hook runs for all panics, including ones poise later catches inside a command,
//! so a crash log means "there is a bug", not necessarily "the process died".

use std::backtrace::Backtrace;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};

use chrono::{DateTime, Utc};

pub fn install(log_dir: PathBuf) {
    std::panic::set_hook(Box::new(move |info| {
        let now = Utc::now();
        let report = format_report(info, now);
        match write_crash_log(&log_dir, now, &report) {
            Ok(path) => tracing::error!(crash_log = %path.display(), "{report}"),
            Err(err) => tracing::error!(%err, "cannot write crash log\n{report}"),
        }
    }));
}

fn format_report(info: &PanicHookInfo<'_>, now: DateTime<Utc>) -> String {
    let message = info
        .payload()
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| info.payload().downcast_ref::<String>().map(String::as_str))
        .unwrap_or("<non-string panic payload>");
    let location = info
        .location()
        .map_or_else(|| "<unknown>".to_owned(), ToString::to_string);
    let thread = std::thread::current();
    let thread = thread.name().unwrap_or("<unnamed>");

    format!(
        "rpbot {version} panicked at {now}\nthread: {thread}\nlocation: {location}\nmessage: {message}\n\nbacktrace:\n{backtrace}",
        version = env!("CARGO_PKG_VERSION"),
        now = now.to_rfc3339(),
        backtrace = Backtrace::force_capture(),
    )
}

fn crash_log_path(dir: &Path, now: DateTime<Utc>) -> PathBuf {
    dir.join(format!(
        "crash-{}.log",
        now.format("%Y-%m-%dT%H-%M-%S%.3fZ")
    ))
}

/// Unbuffered write + fsync, so the report is on disk before the hook returns.
fn write_crash_log(dir: &Path, now: DateTime<Utc>, report: &str) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = crash_log_path(dir, now);
    let mut file = OpenOptions::new().create(true).append(true).open(&path)?;
    file.write_all(report.as_bytes())?;
    file.write_all(b"\n")?;
    file.sync_all()?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_log_name_is_sortable_and_filesystem_safe() {
        let now = DateTime::parse_from_rfc3339("2026-12-04T17:43:08.447Z")
            .unwrap()
            .with_timezone(&Utc);
        assert_eq!(
            crash_log_path(Path::new("logs"), now),
            PathBuf::from("logs/crash-2026-12-04T17-43-08.447Z.log")
        );
    }

    #[test]
    fn crash_log_is_written() {
        let dir = std::env::temp_dir().join(format!("rpbot-panic-test-{}", std::process::id()));
        let path = write_crash_log(&dir, Utc::now(), "boom").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "boom\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
