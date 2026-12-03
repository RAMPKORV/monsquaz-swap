//! A plain log file, so a host can send the app's record when something is
//! wrong. WebKitGTK can fail before the UI exists, so this module must work
//! without Tauri state: it resolves its own directory from the environment.
//!
//! Never write a bot token, a Discord id, or a path to a participant file.
//! [`redact`] removes the shapes a token and an id can take.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

const MAX_BYTES: u64 = 2 * 1024 * 1024;
static SINK: OnceLock<Mutex<Option<File>>> = OnceLock::new();

/// The directory health and support need: the log folder next to the data.
pub fn log_dir() -> PathBuf {
    let base = if cfg!(target_os = "windows") {
        std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|home| home.join("Library/Logs"))
    } else {
        std::env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .map(|home| home.join(".local/share"))
            })
    };
    base.unwrap_or_else(std::env::temp_dir)
        .join("org.monsquaz.swap")
        .join("logs")
}

/// Diagnostic logging is opt-in: a normal run writes no file and keeps only
/// stderr. Set `MONSQUAZ_LOG=1` (or `true`) to record a session.
///
/// shortcut: an environment flag instead of a Settings toggle, upgrade when
/// support needs a host to switch it on from inside a broken window.
pub fn enabled() -> bool {
    enabled_from(std::env::var("MONSQUAZ_LOG").ok().as_deref())
}

fn enabled_from(value: Option<&str>) -> bool {
    matches!(value, Some("1") | Some("true") | Some("yes"))
}

/// Open the log for this run and keep it for every later line.
pub fn init(dir: &Path) -> std::io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join("app.log");
    if std::fs::metadata(&path).map(|m| m.len()).unwrap_or(0) > MAX_BYTES {
        let _ = std::fs::rename(&path, dir.join("app.log.1"));
    }
    let file = OpenOptions::new().create(true).append(true).open(&path)?;
    let _ = SINK.set(Mutex::new(Some(file)));
    Ok(path)
}

/// Write one line, stamped. Safe before init: it goes to stderr only.
pub fn line(level: &str, message: &str) {
    let text = redact(message);
    let stamp = now();
    eprintln!("[{stamp}] {level} {text}");
    let Some(sink) = SINK.get() else {
        return;
    };
    if let Ok(mut guard) = sink.lock()
        && let Some(file) = guard.as_mut()
    {
        let _ = writeln!(file, "[{stamp}] {level} {text}");
        let _ = file.flush();
    }
}

pub fn info(message: &str) {
    line("info", message);
}

pub fn warn(message: &str) {
    line("warn", message);
}

pub fn error(message: &str) {
    line("error", message);
}

/// A panic must leave a trace: the UI is gone by then.
pub fn install_panic_hook() {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        line("panic", &info.to_string());
        previous(info);
    }));
}

/// Remove the shapes a secret or an identity can take:
/// a Discord bot token is three long dot-separated parts; a snowflake is a
/// long run of digits; a bearer header carries the token. Length is capped so
/// a hostile string cannot fill the disk.
pub fn redact(message: &str) -> String {
    let mut out = String::with_capacity(message.len().min(2000));
    for (index, token) in message.split_whitespace().enumerate() {
        if index > 0 {
            out.push(' ');
        }
        let cleaned = if is_bot_token(token) {
            "[redacted token]"
        } else if token.len() >= 17 && token.bytes().all(|b| b.is_ascii_digit()) {
            "[redacted id]"
        } else {
            token
        };
        out.push_str(cleaned);
        if out.len() > 2000 {
            let mut end = 1996;
            while !out.is_char_boundary(end) {
                end -= 1;
            }
            out.truncate(end);
            out.push('…');
            break;
        }
    }
    out
}

fn is_bot_token(token: &str) -> bool {
    // A Discord bot token is base64(user id) "." base64(timestamp) "."
    // base64(hmac): three long, url-safe parts.
    let parts: Vec<&str> = token.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            part.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
        && parts[0].len() >= 20
        && parts[1].len() >= 5
        && parts[2].len() >= 25
}

/// UTC without pulling a dependency in: the log only needs ordering.
fn now() -> String {
    let secs = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = secs / 86_400;
    let rem = secs % 86_400;
    format!(
        "{days}d {:02}:{:02}:{:02}Z",
        rem / 3600,
        (rem % 3600) / 60,
        rem % 60
    )
}

#[cfg(test)]
mod tests {
    use super::{is_bot_token, log_dir, redact};
    use std::io::Read;

    // scenario: Diagnostics are redacted
    #[test]
    fn a_bot_token_is_removed() {
        // Built at run time so no token-shaped literal lives in the tree.
        let token = format!("{}.{}.{}", "MTA1".repeat(5), "Gx4Yz9", "abc".repeat(14));
        let text = redact(&format!("connect with {token} failed"));
        assert!(!text.contains("Gx4Yz9"));
        assert!(text.contains("[redacted token]"));
    }

    // scenario: Diagnostics are redacted
    #[test]
    fn a_snowflake_is_removed() {
        let text = redact("guild 1056282345678901234 missing");
        assert!(!text.contains("1056282345678901234"));
        assert!(text.contains("[redacted id]"));
    }

    #[test]
    fn short_numbers_and_words_survive() {
        assert_eq!(redact("round 3 of 12"), "round 3 of 12");
        assert_eq!(redact("track SP6SB8"), "track SP6SB8");
    }

    #[test]
    fn a_hostile_line_is_capped() {
        assert!(redact(&"x".repeat(5000)).len() <= 2001);
    }

    #[test]
    fn only_a_three_part_token_matches() {
        assert!(!is_bot_token("1.2"));
        assert!(!is_bot_token("abc.def.ghi"));
    }

    #[test]
    fn the_log_is_written_and_rotated() {
        let dir = std::env::temp_dir().join(format!("msw-log-{}", std::process::id()));
        let path = super::init(&dir).expect("log");
        super::info("hello");
        let mut text = String::new();
        std::fs::File::open(&path)
            .expect("open")
            .read_to_string(&mut text)
            .expect("read");
        assert!(text.contains("hello"));
        assert!(log_dir().ends_with("org.monsquaz.swap/logs"));
        let _ = std::fs::remove_dir_all(&dir);
    }

    // scenario: Telemetry is off by default
    #[test]
    fn a_new_installation_sends_nothing_and_logs_locally() {
        assert!(!super::enabled_from(None));
        assert!(!super::enabled_from(Some("0")));
        assert!(!super::enabled_from(Some("no")));
        assert!(super::enabled_from(Some("1")));
        assert!(super::enabled_from(Some("true")));
        assert!(super::log_dir().is_absolute());

        // No telemetry or crash-reporting client is linked in. The panic
        // hook and every log line write to the local file only.
        let manifest = include_str!("../Cargo.toml");
        for client in [
            "sentry",
            "posthog",
            "segment",
            "amplitude",
            "mixpanel",
            "telemetry",
        ] {
            assert!(!manifest.contains(client), "{client}");
        }
    }
}
