//! Live player counts for the launcher's server panel.
//!
//! The design's six servers, asked of api.mcsrvstat.us in the background once every
//! `SERVER_REFRESH_SECS` seconds. Until an answer arrives, the design's last-known counts stay,
//! so the panel never shows a made-up zero.

use super::browser::installed::{Entry, Installed};
use super::rimefell_design as d;
use super::rimefell_ui::ServerRow;
use serde_json::Value;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

struct Cache {
    rows: Vec<ServerRow>,
    asked: Option<Instant>,
    in_flight: bool,
}

fn cache() -> &'static Mutex<Cache> {
    static CACHE: OnceLock<Mutex<Cache>> = OnceLock::new();
    CACHE.get_or_init(|| {
        Mutex::new(Cache {
            rows: design_rows(),
            asked: None,
            in_flight: false,
        })
    })
}

/// The design's six servers with the counts it was drawn with.
fn design_rows() -> Vec<ServerRow> {
    d::SERVERS
        .iter()
        .map(|&(name, ip, logo, online, max, up)| ServerRow {
            name: name.to_owned(),
            ip: ip.to_owned(),
            logo,
            online,
            max,
            up,
        })
        .collect()
}

/// The rows to draw: the last live counts, or the design's when nothing has answered yet.
pub fn rows() -> Vec<ServerRow> {
    let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
    guard.rows.clone()
}

/// What the client has installed in a game folder, re-read at most once a second: the shell asks on
/// every frame, and a phone should not re-parse the manifest sixty times a second. The read itself
/// is the client's own [`Installed::load`]; nothing here changes what it finds.
pub fn installed(home: &std::path::Path) -> Vec<Entry> {
    fn cache() -> &'static Mutex<(String, Option<Instant>, Vec<Entry>)> {
        static CACHE: OnceLock<Mutex<(String, Option<Instant>, Vec<Entry>)>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new((String::new(), None, Vec::new())))
    }
    let key = home.display().to_string();
    let now = Instant::now();
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.0 == key && guard.1.is_some_and(|at| now.duration_since(at) < Duration::from_secs(1)) {
            return guard.2.clone();
        }
    }
    let entries = Installed::load(home).entries;
    {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        *guard = (key, Some(now), entries.clone());
    }
    entries
}

/// The screenshots the player has taken, newest first, re-read at most once a second. The folder is
/// the game's own `screenshots/`, the one it writes into; nothing here invents a picture.
pub fn screenshots(home: &std::path::Path) -> Vec<String> {
    fn cache() -> &'static Mutex<(String, Option<Instant>, Vec<String>)> {
        static CACHE: OnceLock<Mutex<(String, Option<Instant>, Vec<String>)>> = OnceLock::new();
        CACHE.get_or_init(|| Mutex::new((String::new(), None, Vec::new())))
    }
    let dir = home.join("screenshots");
    let key = dir.display().to_string();
    let now = Instant::now();
    {
        let guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if guard.0 == key && guard.1.is_some_and(|at| now.duration_since(at) < Duration::from_secs(1)) {
            return guard.2.clone();
        }
    }
    let mut found: Vec<(std::time::SystemTime, String)> = std::fs::read_dir(&dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let name = e.file_name().to_str()?.to_owned();
            let lower = name.to_ascii_lowercase();
            if !(lower.ends_with(".png") || lower.ends_with(".jpg") || lower.ends_with(".jpeg")) {
                return None;
            }
            let at = e.metadata().and_then(|m| m.modified()).unwrap_or(std::time::UNIX_EPOCH);
            Some((at, name))
        })
        .collect();
    found.sort_by(|a, b| b.0.cmp(&a.0));
    let names: Vec<String> = found.into_iter().map(|(_, name)| name).collect();
    {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        *guard = (key, Some(now), names.clone());
    }
    names
}

/// Called once a frame: asks for fresh counts when the last ask is older than the interval.
pub fn tick() {
    refresh(false);
}

/// Asks for fresh counts now, or when the interval has passed since the last ask.
pub fn refresh(force: bool) {
    let now = Instant::now();
    {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        if !force
            && let Some(asked) = guard.asked
            && now.duration_since(asked) < Duration::from_secs(d::SERVER_REFRESH_SECS)
        {
            return;
        }
        if guard.in_flight {
            return;
        }
        guard.asked = Some(now);
        guard.in_flight = true;
    }
    let spawned = std::thread::Builder::new()
        .name("rimefell-servers".into())
        .spawn(|| {
            let mut fresh: Vec<Option<(u32, u32, bool)>> = vec![None; d::SERVERS.len()];
            for (i, &(_, ip, _, _, _, _)) in d::SERVERS.iter().enumerate() {
                fresh[i] = ask(ip);
            }
            let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
            for (i, answer) in fresh.into_iter().enumerate() {
                if let Some((online, max, up)) = answer
                    && let Some(row) = guard.rows.get_mut(i)
                {
                    row.online = online;
                    row.max = max;
                    row.up = up;
                }
            }
            guard.in_flight = false;
        });
    if spawned.is_err() {
        let mut guard = cache().lock().unwrap_or_else(|e| e.into_inner());
        guard.in_flight = false;
    }
}

/// One server's answer: online players, the cap, and whether it answered at all.
fn ask(ip: &str) -> Option<(u32, u32, bool)> {
    use std::io::Read;
    let url = format!("https://api.mcsrvstat.us/3/{ip}");
    let agent = super::proxy::agent(
        ureq::AgentBuilder::new()
            .timeout(Duration::from_secs(10))
            .redirects(0),
        &url,
    )
    .build();
    let response = agent.get(&url).call().ok()?;
    if response.status() != 200 {
        return None;
    }
    let mut text = String::new();
    response
        .into_reader()
        .take(64 * 1024)
        .read_to_string(&mut text)
        .ok()?;
    let v: Value = serde_json::from_str(&text).ok()?;
    let up = v["online"].as_bool().unwrap_or(false);
    let online = v["players"]["online"].as_u64().unwrap_or(0) as u32;
    let max = v["players"]["max"].as_u64().unwrap_or(0) as u32;
    Some((online, max, up))
}
