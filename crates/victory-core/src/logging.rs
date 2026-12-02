//! One tracing setup for every binary.
//!
//! Filter with `VICTORY_LOG` (falls back to `RUST_LOG`), e.g.
//! `VICTORY_LOG=victory_loader=trace,info`. Debug and trace output exist
//! only in builds with the `diagnostics` feature; a plain release build
//! logs info and above whatever the filter asks for.
//!
//! This fork also gives every `run` a log file of its own, beside the executable, in `logs\`
//! (`victory-<local date>-<local time>.log`, the last eight kept; `VICTORY_OWN_LOG=0` turns it off,
//! `VICTORY_OWN_LOG_DIR` puts it elsewhere). It holds what stderr gets, after a first line with the
//! build and the `VICTORY_*` settings the run started with, so a log tells which build and which
//! switches made it. What the launcher keeps in its own folder is not touched.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use tracing_subscriber::EnvFilter;
use tracing_subscriber::filter::LevelFilter;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;

/// The most verbose level this build can log.
const CAP: LevelFilter = if cfg!(feature = "diagnostics") {
    LevelFilter::TRACE
} else {
    LevelFilter::INFO
};

pub fn init(default_level: &str) {
    let filter = std::env::var("VICTORY_LOG")
        .or_else(|_| std::env::var("RUST_LOG"))
        .ok()
        .and_then(|v| EnvFilter::try_new(v).ok())
        .unwrap_or_else(|| EnvFilter::new(default_level));
    let _ = tracing_subscriber::registry()
        .with(CAP)
        .with(filter)
        .with(
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_writer(std::io::stderr),
        )
        .with(own_log().map(|file| {
            tracing_subscriber::fmt::layer()
                .with_target(true)
                .with_ansi(false)
                .with_writer(Mutex::new(file))
        }))
        .try_init();
}

/// How many of this fork's own logs stay in the folder, the new one included.
const KEPT: usize = 8;

/// The file of this run's own log, if it is a `run` and the log is not turned off. Failing to make
/// it never stops the run: the log on stderr is as it was.
fn own_log() -> Option<File> {
    if std::env::var("VICTORY_OWN_LOG").is_ok_and(|v| v.trim() == "0") {
        return None;
    }
    // `victory shaders`, `get-d3d12` and the like are also started by the launcher: they would push the
    // logs of real runs out of the eight kept.
    if std::env::args_os()
        .nth(1)
        .is_none_or(|command| command != "run")
    {
        return None;
    }
    let dir = match std::env::var_os("VICTORY_OWN_LOG_DIR") {
        Some(dir) if !dir.is_empty() => PathBuf::from(dir),
        _ => std::env::current_exe().ok()?.parent()?.join("logs"),
    };
    std::fs::create_dir_all(&dir).ok()?;
    prune(&dir);
    let path = dir.join(format!("victory-{}.log", stamp()));
    let mut file = OpenOptions::new()
        .create_new(true)
        .write(true)
        .open(path)
        .ok()?;
    let mut settings: Vec<String> = std::env::vars()
        .filter(|(name, _)| name.starts_with("VICTORY_") && name != "VICTORY_GAME_DIR")
        .map(|(name, value)| format!("{name}={value}"))
        .collect();
    settings.sort();
    let _ = writeln!(
        file,
        "# victory {} run, build {}; {}",
        env!("CARGO_PKG_VERSION"),
        option_env!("FOXYCAT_BUILD").unwrap_or("DEV"),
        settings.join(" ")
    );
    Some(file)
}

/// Removes the oldest logs of this kind, leaving room for one more.
fn prune(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut logs: Vec<PathBuf> = entries
        .filter_map(|entry| entry.ok().map(|entry| entry.path()))
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with("victory-") && name.ends_with(".log"))
        })
        .collect();
    // The names carry the date and time, so name order is age order.
    logs.sort();
    for old in logs.iter().take(logs.len().saturating_sub(KEPT - 1)) {
        let _ = std::fs::remove_file(old);
    }
}

/// Local date and time, `yyyymmdd-hhmmss`.
#[cfg(windows)]
fn stamp() -> String {
    #[repr(C)]
    #[derive(Default)]
    struct SystemTime {
        year: u16,
        month: u16,
        weekday: u16,
        day: u16,
        hour: u16,
        minute: u16,
        second: u16,
        millis: u16,
    }
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetLocalTime(time: *mut SystemTime);
    }
    let mut now = SystemTime::default();
    // SAFETY: `SystemTime` is the layout of the Windows SYSTEMTIME, which `GetLocalTime` fills in.
    unsafe { GetLocalTime(&mut now) };
    format!(
        "{:04}{:02}{:02}-{:02}{:02}{:02}",
        now.year, now.month, now.day, now.hour, now.minute, now.second
    )
}

/// Not Windows: seconds since 1970, for the name to sort by (nothing runs a title here).
#[cfg(not(windows))]
fn stamp() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    format!("{seconds:012}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_keeps_the_newest_and_only_its_own_kind() {
        let dir = tempfile::tempdir().unwrap();
        for day in 1..=12 {
            std::fs::write(
                dir.path()
                    .join(format!("victory-202612{day:02}-100000.log")),
                "",
            )
            .unwrap();
        }
        std::fs::write(dir.path().join("foxhound-20261201-100000.log"), "").unwrap();
        std::fs::write(dir.path().join("notes.txt"), "").unwrap();
        prune(dir.path());
        let mut left: Vec<String> = std::fs::read_dir(dir.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .collect();
        left.sort();
        let ours: Vec<&String> = left.iter().filter(|n| n.starts_with("victory-")).collect();
        // Room for the new log: KEPT - 1 stay, and they are the newest.
        assert_eq!(ours.len(), KEPT - 1);
        assert_eq!(ours[0], "victory-20261206-100000.log");
        assert_eq!(ours[KEPT - 2], "victory-20261212-100000.log");
        // What is not ours stays.
        assert!(left.contains(&"foxhound-20261201-100000.log".to_string()));
        assert!(left.contains(&"notes.txt".to_string()));
    }
}
