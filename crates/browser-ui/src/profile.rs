use browser_core::{Session, NEW_TAB};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet,
    fs::{self, File, OpenOptions},
    io::{self, Write},
    os::windows::fs::OpenOptionsExt,
    path::{Path, PathBuf},
};

#[derive(Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub session: Session,
    pub light: bool,
    pub bypass: BTreeSet<String>,
    pub maximized: bool,
    pub downloads: Vec<Download>,
}

#[derive(Serialize, Deserialize)]
pub struct Download {
    pub url: String,
    pub file: Option<String>,
    pub success: bool,
}

pub fn open() -> io::Result<(PathBuf, File, Profile)> {
    let portable = std::env::current_exe()?.with_file_name("portable.flag");
    let dir = if let Some(path) = std::env::var_os("VELOCITY_PROFILE") {
        PathBuf::from(path)
    } else if portable.is_file() {
        portable.with_file_name("VelocityData")
    } else {
        let local = std::env::var_os("LOCALAPPDATA")
            .ok_or_else(|| io::Error::other("LOCALAPPDATA is unavailable"))?;
        PathBuf::from(local).join("Velocity")
    };
    fs::create_dir_all(&dir)?;
    let lock = OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .share_mode(0)
        .open(dir.join("profile.lock"))
        .map_err(|error| {
            io::Error::other(format!("Could not lock the Velocity profile: {error}"))
        })?;
    let saved = dir.join("session.json");
    let mut profile: Profile = match fs::read(&saved) {
        Ok(bytes) => match serde_json::from_slice(&bytes) {
            Ok(profile) => profile,
            Err(_) => {
                let timestamp = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap_or_default()
                    .as_millis();
                fs::rename(
                    &saved,
                    dir.join(format!("session-invalid-{timestamp}.json")),
                )?;
                Profile::default()
            }
        },
        Err(error) if error.kind() == io::ErrorKind::NotFound => Profile::default(),
        Err(error) => return Err(error),
    };
    let session = &mut profile.session;
    let mut ids = BTreeSet::new();
    session.tabs.retain(|tab| {
        ids.insert(tab.id)
            && (tab.url == NEW_TAB
                || url::Url::parse(&tab.url)
                    .is_ok_and(|url| matches!(url.scheme(), "http" | "https")))
    });
    if session.tabs.is_empty() || ids.last().is_some_and(|id| *id > u64::MAX - 100_000) {
        let default = Session::default();
        session.tabs = default.tabs;
        session.next_tab_id = default.next_tab_id;
    } else {
        session.next_tab_id = session.tabs.iter().map(|tab| tab.id).max().unwrap_or(0) + 1;
    }
    if !session.active_tab.is_some_and(|id| session.activate(id)) {
        session.activate(session.tabs[0].id);
    }
    Ok((dir, lock, profile))
}

pub fn save(dir: &Path, profile: &Profile) -> io::Result<()> {
    let temp = dir.join("session.tmp");
    let mut file = File::create(&temp)?;
    serde_json::to_writer(&mut file, profile)?;
    file.flush()?;
    drop(file);
    fs::rename(temp, dir.join("session.json"))
}
