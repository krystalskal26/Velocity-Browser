use lru::LruCache;
use parking_lot::Mutex;
use std::{
    num::NonZeroUsize,
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Debug)]
pub struct CachedResponse {
    pub status: u16,
    pub content_type: String,
    pub body: Arc<[u8]>,
    pub expires_at: Instant,
}

#[derive(Debug)]
pub struct HttpCache {
    entries: Mutex<LruCache<String, CachedResponse>>,
}

impl HttpCache {
    pub fn new(capacity: usize) -> Self {
        let capacity = NonZeroUsize::new(capacity.max(1)).expect("capacity is clamped above zero");
        Self {
            entries: Mutex::new(LruCache::new(capacity)),
        }
    }

    pub fn insert(
        &self,
        url: impl Into<String>,
        status: u16,
        content_type: impl Into<String>,
        body: Vec<u8>,
        max_age: Duration,
    ) {
        self.entries.lock().put(
            url.into(),
            CachedResponse {
                status,
                content_type: content_type.into(),
                body: Arc::from(body),
                expires_at: Instant::now() + max_age,
            },
        );
    }

    pub fn get_fresh(&self, url: &str) -> Option<CachedResponse> {
        let item = self.entries.lock().get(url).cloned()?;
        (item.expires_at > Instant::now()).then_some(item)
    }

    pub fn remove(&self, url: &str) {
        self.entries.lock().pop(url);
    }
    pub fn len(&self) -> usize {
        self.entries.lock().len()
    }
}
