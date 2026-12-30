use super::*;
use std::{
    path::Path,
    sync::{
        atomic::{AtomicU64, Ordering},
        RwLock,
    },
};
const KEYS: [&str; 7] = [
    "avatar", "photo", "video", "camp", "fps", "graphics", "falcon",
];
#[derive(Clone, Default, Debug, PartialEq)]
struct Rules {
    blocked: Vec<String>,
    reason: String,
    build: String,
}
static RULES: RwLock<Option<(u64, Rules)>> = RwLock::new(None);
static CHANGE: AtomicU64 = AtomicU64::new(0);
fn parse(f: &V) -> Option<Rules> {
    let p = &f["featurePolicy"];
    if p.is_null() {
        return Some(Rules::default());
    }
    if p["schema"] != 1 {
        return None;
    }
    let build = p["gameVersion"].as_str().unwrap_or_default();
    if (!p["gameVersion"].is_null() && !p["gameVersion"].is_string())
        || build.len() > 48
        || (!build.is_empty()
            && !build
                .split('.')
                .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())))
    {
        return None;
    }
    let reason = p["reason"].as_str().unwrap_or("").trim();
    if reason.chars().count() > 72 || reason.chars().any(char::is_control) {
        return None;
    }
    let mut blocked = vec![];
    for id in p["disabled"].as_array()? {
        let key = id.as_str()?;
        if KEYS.contains(&key) && !blocked.contains(&key.to_string()) {
            blocked.push(key.to_owned());
        }
    }
    Some(Rules {
        blocked,
        build: build.to_owned(),
        reason: if reason.is_empty() {
            "游戏更新适配中，请稍后再试。".into()
        } else {
            reason.into()
        },
    })
}
// Called only after Ed25519 verification and monotonic feed checks.
pub fn accept(f: &V) {
    let Some(n) = f["sequence"].as_u64() else {
        return;
    };
    let Some(r) = parse(f) else { return };
    let mut current = RULES.write().unwrap();
    if current.as_ref().is_some_and(|(s, _)| *s >= n) {
        return;
    }
    *current = Some((n, r));
    CHANGE.fetch_add(1, Ordering::Release);
}
fn version(root: &Path) -> String {
    if root.as_os_str().is_empty() {
        return String::new();
    }
    let p = root.join("Documents/update.ini");
    if !p.metadata().is_ok_and(|m| m.len() <= 1048576) {
        return String::new();
    }
    std::fs::read_to_string(p)
        .unwrap_or_default()
        .lines()
        .filter_map(|l| l.trim_start_matches('\u{feff}').split_once('='))
        .find(|(k, _)| k.trim() == "version")
        .map(|(_, v)| v.trim().to_owned())
        .unwrap_or_default()
}
fn active(r: &Rules, key: &str, ver: &str) -> bool {
    (r.build.is_empty() || r.build == ver)
        && r.blocked
            .iter()
            .any(|s| s == key || key == "capture" && matches!(s.as_str(), "camp" | "photo"))
}
pub fn reason(key: &str, root: &Path) -> Option<String> {
    let lock = RULES.read().unwrap();
    let (_, r) = lock.as_ref()?;
    if !active(r, key, &r.build) {
        return None;
    }
    if !r.build.is_empty() && r.build != version(root) {
        return None;
    }
    Some(r.reason.clone())
}
pub fn check(key: &str, root: &Path) -> Result<(), String> {
    if let Some(s) = reason(key, root) {
        Err(format!("功能维护中。{s}"))
    } else {
        Ok(())
    }
}
thread_local! {
 static VIEW:std::cell::RefCell<(u64,String,String,Option<std::time::Instant>)>=Default::default();
}
impl App {
    pub fn maintenance(&self, key: &str) -> Option<String> {
        let lock = RULES.read().unwrap();
        let (_, r) = lock.as_ref()?;
        if !active(r, key, &r.build) {
            return None;
        }
        if r.build.is_empty() {
            return Some(r.reason.clone());
        }
        VIEW.with(|v| {
            let mut d = v.borrow_mut();
            let root = self.core.root();
            if d.1 != root || d.3.is_none_or(|t| t.elapsed().as_secs() >= 2) {
                d.2 = version(Path::new(&root));
                d.1 = root;
                d.3 = Some(std::time::Instant::now());
            }
            (r.build == d.2).then(|| r.reason.clone())
        })
    }
    pub fn maintenance_tick(&mut self) -> bool {
        let n = CHANGE.load(Ordering::Acquire);
        if n == 0 {
            return false;
        }
        let changed = VIEW.with(|v| {
            let mut d = v.borrow_mut();
            let changed = d.0 != n;
            d.0 = n;
            if changed {
                d.3 = None;
            }
            changed
        });
        let scoped = RULES
            .read()
            .unwrap()
            .as_ref()
            .is_some_and(|(_, r)| !r.build.is_empty() && !r.blocked.is_empty());
        let refresh = changed
            || scoped && VIEW.with(|v| v.borrow().3.is_none_or(|t| t.elapsed().as_secs() >= 2));
        if !refresh {
            return false;
        }
        if scoped {
            VIEW.with(|v| {
                let mut d = v.borrow_mut();
                let root = self.core.root();
                d.2 = version(Path::new(&root));
                d.1 = root;
                d.3 = Some(std::time::Instant::now());
            });
        }
        if self.maintenance("falcon").is_some() {
            self.falcon_pause();
        }
        if self.tab == 4 {
            if self.maintenance(backend::KINDS[self.media]).is_some() {
                self.playback = None;
                self.status = "正在维护 · 可恢复原版".into();
            } else if self.status == "正在维护 · 可恢复原版" {
                self.status = "维护已结束".into();
            }
        }
        true
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn policy_targets_only_new_actions() {
        let r=parse(&json!({"featurePolicy":{"schema":1,"disabled":["photo","video","fps"],"gameVersion":"0.123.1","reason":"正在适配"}})).unwrap();
        for k in ["capture", "photo", "video", "fps"] {
            assert!(active(&r, k, "0.123.1"));
            assert!(!active(&r, k, "0.123.2"))
        }
        for k in ["avatar", "camp", "restore", "graphics", "falcon"] {
            assert!(!active(&r, k, "0.123.1"))
        }
        assert!(parse(
            &json!({"featurePolicy":{"schema":1,"disabled":["photo"],"gameVersion":"*"}})
        )
        .is_none());
        assert!(parse(&json!({})).unwrap().blocked.is_empty());
    }
}

#[cfg(test)]
mod lifecycle {
    use super::*;
    #[test]
    fn pause_resume_and_reject_stale() {
        let f = |n: u64, keys: Vec<&str>| json!({"sequence":n,"featurePolicy":{"schema":1,"disabled":keys,"reason":"维护中"}});
        let root = Path::new("");
        accept(&f(
            1,
            vec![
                "avatar", "photo", "video", "camp", "graphics", "fps", "falcon",
            ],
        ));
        for k in KEYS {
            assert!(check(k, root).is_err());
        }
        assert!(check("restore", root).is_ok());
        accept(&f(2, vec!["photo"]));
        assert!(check("camp", root).is_ok());
        assert!(check("capture", root).is_err());
        accept(&f(1, vec![]));
        assert!(check("photo", root).is_err());
        accept(&json!({"sequence":3}));
        for k in KEYS {
            assert!(check(k, root).is_ok());
        }
        *RULES.write().unwrap() = None;
    }
}
