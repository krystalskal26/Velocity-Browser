use url::Url;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NavigationDecision {
    Allow,
    Block,
}

#[derive(Debug, Clone, Default)]
pub struct SecurityPolicy {
    allow_http: bool,
}

impl SecurityPolicy {
    pub fn strict() -> Self {
        Self { allow_http: true }
    }
    pub fn check_navigation(&self, raw_url: &str) -> NavigationDecision {
        let Ok(url) = Url::parse(raw_url) else {
            return NavigationDecision::Block;
        };
        match url.scheme() {
            "about" if raw_url == "about:blank" => NavigationDecision::Allow,
            "https" if url.host().is_some() => NavigationDecision::Allow,
            "http" if self.allow_http && url.host().is_some() => NavigationDecision::Allow,
            _ => NavigationDecision::Block,
        }
    }
}
