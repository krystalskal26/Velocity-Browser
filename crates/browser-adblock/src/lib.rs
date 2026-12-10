use adblock::{
    lists::{FilterSet, ParseOptions, RuleTypes},
    request::Request,
    Engine,
};
use std::sync::Arc;

const BUILTIN: &str = "
||doubleclick.net^$third-party
||googlesyndication.com^$third-party
||google-analytics.com^$third-party
||adnxs.com^$third-party
";

#[derive(Clone)]
pub struct FilterList(Arc<Engine>);

impl FilterList {
    pub fn from_lists(lists: impl IntoIterator<Item = String>) -> Self {
        let options = ParseOptions {
            rule_types: RuleTypes::NetworkOnly,
            ..Default::default()
        };
        let mut filters = FilterSet::new(false);
        filters.add_filter_list(BUILTIN.to_owned(), options.clone());
        for list in lists {
            filters.add_filter_list(list, options.clone());
        }
        Self(Arc::new(Engine::new_with_filter_set(filters)))
    }

    pub fn is_blocked(&self, url: &str, page: &str, resource_type: &str, method: &str) -> bool {
        Request::new(url, page, resource_type, method)
            .is_ok_and(|request| self.0.check_network_request(&request).should_block())
    }
}

impl Default for FilterList {
    fn default() -> Self {
        Self::from_lists([])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn honors_network_exceptions() {
        let filters = FilterList::from_lists([String::from(
            "||tracker.example^$script\n@@||tracker.example/required.js$script",
        )]);
        let blocked = |url| filters.is_blocked(url, "https://example.com/", "script", "GET");
        assert!(blocked("https://stats.google-analytics.com/collect"));
        assert!(blocked("https://tracker.example/ads.js"));
        assert!(!blocked("https://tracker.example/required.js"));
    }
}
