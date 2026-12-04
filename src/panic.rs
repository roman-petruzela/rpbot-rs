//! Panic hook: every panic is written synchronously to `<log dir>/crash-<timestamp>.log`
//! (so it survives even if the process dies right after) and to the tracing log.
//!
//! The hook runs for all panics, including ones poise later catches inside a command,
//! so a crash log means "there is a bug", not necessarily "the process died".
//!
//! Whether the process died is tracked by a run marker (`rpbot.running` in the log dir):
//! created on start, removed on a clean shutdown. If it still exists on the next start,
//! the previous run crashed, was killed (OOM, SIGKILL) or lost power.

use std::backtrace::Backtrace;
use std::fs::OpenOptions;
use std::io::Write;
use std::panic::PanicHookInfo;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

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

const RUN_MARKER: &str = "rpbot.running";

/// Creates the run marker. Returns `Some` when the previous run did not shut down cleanly,
/// with the names of crash logs written since that run started.
pub fn start_run(log_dir: &Path) -> std::io::Result<Option<Vec<String>>> {
    let marker = log_dir.join(RUN_MARKER);
    let unclean = match std::fs::metadata(&marker) {
        Ok(metadata) => Some(crash_logs_since(log_dir, metadata.modified()?)?),
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => None,
        Err(err) => return Err(err),
    };
    std::fs::create_dir_all(log_dir)?;
    // Rewriting sets a new modification time, the start of this run.
    std::fs::write(&marker, format!("{}\n", Utc::now().to_rfc3339()))?;
    Ok(unclean)
}

/// Removes the run marker after a clean shutdown.
pub fn end_run(log_dir: &Path) -> std::io::Result<()> {
    match std::fs::remove_file(log_dir.join(RUN_MARKER)) {
        Err(err) if err.kind() != std::io::ErrorKind::NotFound => Err(err),
        _ => Ok(()),
    }
}

/// Names of `crash-*.log` files modified at or after `since`, oldest first.
fn crash_logs_since(dir: &Path, since: SystemTime) -> std::io::Result<Vec<String>> {
    let mut names = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with("crash-")
            && name.ends_with(".log")
            && entry.metadata()?.modified()? >= since
        {
            names.push(name);
        }
    }
    // The timestamp in the name sorts chronologically.
    names.sort();
    Ok(names)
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
    fn run_marker_detects_unclean_exit() {
        let dir = std::env::temp_dir().join(format!("rpbot-marker-test-{}", std::process::id()));
        // First start ever, then a clean shutdown.
        assert_eq!(start_run(&dir).unwrap(), None);
        end_run(&dir).unwrap();
        end_run(&dir).unwrap();
        assert_eq!(start_run(&dir).unwrap(), None);

        // The run "crashes": no end_run, one crash log from this run and one older.
        let old = write_crash_log(&dir, Utc::now(), "old").unwrap();
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(SystemTime::UNIX_EPOCH)
            .unwrap();
        std::thread::sleep(std::time::Duration::from_millis(20));
        let new = write_crash_log(&dir, Utc::now(), "new").unwrap();
        let new = new.file_name().unwrap().to_string_lossy().into_owned();
        // File times only change once per kernel clock tick; real restarts take seconds.
        std::thread::sleep(std::time::Duration::from_millis(20));
        assert_eq!(start_run(&dir).unwrap(), Some(vec![new]));

        // Crash logs from before the newest start are not reported again.
        assert_eq!(start_run(&dir).unwrap(), Some(Vec::new()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn crash_log_is_written() {
        let dir = std::env::temp_dir().join(format!("rpbot-panic-test-{}", std::process::id()));
        let path = write_crash_log(&dir, Utc::now(), "boom").unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "boom\n");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
