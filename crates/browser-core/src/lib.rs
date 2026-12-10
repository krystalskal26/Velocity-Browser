use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::time::{SystemTime, UNIX_EPOCH};
use url::Url;

pub const NEW_TAB: &str = "about:blank";

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Tab {
    pub id: u64,
    pub title: String,
    pub url: String,
    pub pinned: bool,
    #[serde(default)]
    pub group: String,
    pub muted: bool,
    pub active: bool,
}

impl Tab {
    pub fn new(id: u64, url: impl Into<String>) -> Self {
        Self {
            id,
            title: "New tab".into(),
            url: url.into(),
            pinned: false,
            group: String::new(),
            muted: false,
            active: true,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct HistoryEntry {
    pub url: String,
    pub title: String,
    pub visited_at: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Bookmark {
    pub title: String,
    pub url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Session {
    pub tabs: Vec<Tab>,
    pub active_tab: Option<u64>,
    pub history: VecDeque<HistoryEntry>,
    pub bookmarks: Vec<Bookmark>,
    pub next_tab_id: u64,
}

impl Default for Session {
    fn default() -> Self {
        let tab = Tab::new(1, NEW_TAB);
        Self {
            tabs: vec![tab],
            active_tab: Some(1),
            history: VecDeque::new(),
            bookmarks: Vec::new(),
            next_tab_id: 2,
        }
    }
}

impl Session {
    pub fn open_tab(&mut self, url: impl Into<String>) -> u64 {
        for tab in &mut self.tabs {
            tab.active = false;
        }
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(Tab::new(id, url));
        self.active_tab = Some(id);
        id
    }

    pub fn close_tab(&mut self, id: u64) -> bool {
        if self.tabs.len() == 1 {
            return false;
        }
        let was_active = self.active_tab == Some(id);
        let Some(index) = self.tabs.iter().position(|tab| tab.id == id) else {
            return false;
        };
        self.tabs.remove(index);
        if was_active {
            self.activate(self.tabs[index.min(self.tabs.len() - 1)].id);
        }
        true
    }

    pub fn navigate_active(
        &mut self,
        url: impl Into<String>,
        title: impl Into<String>,
    ) -> Option<&Tab> {
        let active = self.active_tab?;
        self.record_navigation(active, url, title)
    }

    pub fn record_navigation(
        &mut self,
        id: u64,
        url: impl Into<String>,
        title: impl Into<String>,
    ) -> Option<&Tab> {
        let url = url.into();
        let title = title.into();
        let tab = self.tabs.iter_mut().find(|tab| tab.id == id)?;
        tab.url = url.clone();
        tab.title = title.clone();
        if url == NEW_TAB || self.history.front().is_some_and(|entry| entry.url == url) {
            return Some(tab);
        }
        self.history.push_front(HistoryEntry {
            url,
            title,
            visited_at: now_unix_seconds(),
        });
        self.history.truncate(5000);
        Some(tab)
    }

    pub fn update_active_title(&mut self, title: impl Into<String>) -> Option<&Tab> {
        let active = self.active_tab?;
        let tab = self.tabs.iter_mut().find(|tab| tab.id == active)?;
        tab.title = title.into();
        Some(tab)
    }

    pub fn activate(&mut self, id: u64) -> bool {
        if !self.tabs.iter().any(|tab| tab.id == id) {
            return false;
        }
        for tab in &mut self.tabs {
            tab.active = tab.id == id;
        }
        self.active_tab = Some(id);
        true
    }

    pub fn add_bookmark(&mut self, title: impl Into<String>, url: impl Into<String>) {
        let bookmark = Bookmark {
            title: title.into(),
            url: url.into(),
        };
        if !self.bookmarks.iter().any(|item| item.url == bookmark.url) {
            self.bookmarks.push(bookmark);
        }
    }

    pub fn validate_url(raw: &str) -> Result<String, BrowserError> {
        let trimmed = raw.trim();
        if trimmed.is_empty() || trimmed == NEW_TAB {
            return Ok(NEW_TAB.to_string());
        }
        if trimmed.contains("://") {
            if let Ok(url) = Url::parse(trimmed) {
                return match url.scheme() {
                    "http" | "https"
                        if url.host().is_some()
                            && url.username().is_empty()
                            && url.password().is_none() =>
                    {
                        Ok(url.into())
                    }
                    _ => Err(BrowserError::UnsupportedScheme(url.scheme().to_string())),
                };
            }
        }
        let authority = trimmed.split(['/', '?', '#']).next().unwrap_or_default();
        if !trimmed.chars().any(char::is_whitespace) && !authority.contains('@') {
            if let Ok(url) = Url::parse(&format!("https://{trimmed}")) {
                if url.host_str().is_some_and(|host| {
                    host.contains('.') || host.contains(':') || host == "localhost"
                }) {
                    return Ok(url.into());
                }
            }
        }
        let query = url::form_urlencoded::byte_serialize(trimmed.as_bytes()).collect::<String>();
        Ok(format!("https://www.google.com/search?q={query}"))
    }
}

fn now_unix_seconds() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}

#[derive(Debug, thiserror::Error)]
pub enum BrowserError {
    #[error("invalid URL: {0}")]
    InvalidUrl(String),
    #[error("unsupported URL scheme: {0}")]
    UnsupportedScheme(String),
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn session_tracks_navigation_and_tabs() {
        let mut session = Session::default();
        assert_eq!(session.open_tab("https://example.com"), 2);
        session.navigate_active("https://example.com/docs", "Docs");
        assert_eq!(
            session.history.front().map(|entry| entry.title.as_str()),
            Some("Docs")
        );
        assert!(session.close_tab(2));
        assert_eq!(session.active_tab, Some(1));
    }

    #[test]
    fn urls_get_a_safe_default_scheme() {
        assert_eq!(
            Session::validate_url("example.com").unwrap(),
            "https://example.com/"
        );
        assert_eq!(
            Session::validate_url("rust browser").unwrap(),
            "https://www.google.com/search?q=rust+browser"
        );
        assert!(Session::validate_url("file:///etc/passwd").is_err());
    }
}
