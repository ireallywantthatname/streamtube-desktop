use crate::api::http;
use crate::i18n::tf;
use crate::store;
use anyhow::{Result, anyhow};
use parking_lot::Mutex;
use serde_json::Value;
use std::sync::atomic::{AtomicBool, Ordering};

const REPO: &str = "Avaneesh-Inamdar/Stream-Tube-Desktop";
pub const RELEASES_PAGE: &str = "https://github.com/Avaneesh-Inamdar/Stream-Tube-Desktop/releases";

#[derive(Clone, Debug)]
pub struct Release {
    pub tag: String,
    pub name: String,
    pub notes: String,
    pub page: String,
}

#[derive(Clone, Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    UpToDate,
    Available(Release),
    Error(String),
}

static STATUS: Mutex<Status> = Mutex::new(Status::Idle);
static BUSY: AtomicBool = AtomicBool::new(false);

pub fn current_version() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

pub fn status() -> Status {
    STATUS.lock().clone()
}

fn set_status(st: Status) {
    *STATUS.lock() = st;
    crate::events::refresh();
}

fn parse_version(v: &str) -> (u64, u64, u64, u32, u64) {
    let v = v.trim().trim_start_matches(['v', 'V']);
    let (core, pre) = v.split_once('-').unwrap_or((v, ""));
    let mut n = core.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
    let (a, b, c) = (n.next().unwrap_or(0), n.next().unwrap_or(0), n.next().unwrap_or(0));
    let pre = pre.to_ascii_lowercase();
    let stage = if pre.is_empty() {
        9
    } else if pre.starts_with("rc") {
        3
    } else if pre.starts_with("beta") {
        2
    } else if pre.starts_with("alpha") {
        1
    } else {
        0
    };
    let num = pre
        .chars()
        .filter(|c| c.is_ascii_digit())
        .collect::<String>()
        .parse()
        .unwrap_or(0);
    (a, b, c, stage, num)
}

pub fn is_newer(tag: &str, current: &str) -> bool {
    parse_version(tag) > parse_version(current)
}

pub fn check() -> Result<Option<Release>> {
    let v = http::get_json(&format!("https://api.github.com/repos/{REPO}/releases?per_page=15"))?;
    let list = v.as_array().ok_or_else(|| anyhow!("unexpected reply from GitHub"))?;
    let newest = list
        .iter()
        .filter(|r| !r.get("draft").and_then(Value::as_bool).unwrap_or(false))
        .filter_map(|r| Some((r.get("tag_name")?.as_str()?.to_string(), r)))
        .max_by(|a, b| parse_version(&a.0).cmp(&parse_version(&b.0)));
    let Some((tag, r)) = newest else { return Ok(None) };
    if !is_newer(&tag, current_version()) {
        return Ok(None);
    }
    let s = |k: &str| r.get(k).and_then(Value::as_str).unwrap_or_default().to_string();
    Ok(Some(Release {
        name: Some(s("name")).filter(|n| !n.is_empty()).unwrap_or_else(|| tag.clone()),
        tag,
        notes: s("body"),
        page: s("html_url"),
    }))
}

pub fn check_now(manual: bool) {
    if BUSY.swap(true, Ordering::SeqCst) {
        return;
    }
    set_status(Status::Checking);
    std::thread::spawn(move || {
        let res = check();
        BUSY.store(false, Ordering::SeqCst);
        match res {
            Ok(Some(rel)) => {
                let skipped = store::kv_get("update_skip").as_deref() == Some(rel.tag.as_str());
                set_status(Status::Available(rel));
                if manual || !skipped {
                    crate::events::dispatch(move |state, _| {
                        state.open_update_modal(manual);
                    });
                }
            }
            Ok(None) => {
                set_status(Status::UpToDate);
                if manual {
                    crate::events::toast(tf!("Stream Tube {0} is the latest version", current_version()));
                }
            }
            Err(e) => {
                set_status(if manual { Status::Error(e.to_string()) } else { Status::Idle });
                if manual {
                    crate::events::toast(tf!("Could not check for updates: {0}", e));
                }
            }
        }
    });
}

pub fn check_on_startup() {
    if !store::settings_snapshot().check_updates {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(std::time::Duration::from_secs(6));
        check_now(false);
    });
}

pub fn skip() {
    if let Status::Available(r) = status() {
        store::kv_set("update_skip", &r.tag);
    }
}

pub fn open_release() {
    let url = if let Status::Available(r) = status() {
        if r.page.is_empty() {
            RELEASES_PAGE.to_string()
        } else {
            r.page
        }
    } else {
        RELEASES_PAGE.to_string()
    };
    std::thread::spawn(move || {
        let _ = open::that(&url);
    });
}

#[cfg(test)]
mod tests {
    use super::is_newer;

    #[test]
    fn versions() {
        assert!(is_newer("v0.1.0", "0.1.0-alpha"));
        assert!(is_newer("v0.1.0-beta", "0.1.0-alpha"));
        assert!(is_newer("v0.1.0-alpha.2", "0.1.0-alpha"));
        assert!(is_newer("v0.2.0-alpha", "0.1.0"));
        assert!(!is_newer("v0.1.0-alpha", "0.1.0-alpha"));
        assert!(!is_newer("v0.1.0-alpha", "0.1.0"));
    }
}
