use parking_lot::RwLock;
use std::{
    collections::HashMap,
    io,
    net::{IpAddr, SocketAddr},
    sync::Arc,
    time::{Duration, Instant},
};

#[derive(Clone, Default)]
pub struct DnsCache {
    entries: Arc<RwLock<HashMap<String, DnsEntry>>>,
    ttl: Duration,
}

#[derive(Clone)]
struct DnsEntry {
    addresses: Vec<IpAddr>,
    expires_at: Instant,
}

impl DnsCache {
    pub fn new(ttl: Duration) -> Self {
        Self {
            entries: Arc::new(RwLock::new(HashMap::new())),
            ttl,
        }
    }

    pub fn get(&self, host: &str) -> Option<Vec<IpAddr>> {
        let entry = self.entries.read().get(host).cloned()?;
        (entry.expires_at > Instant::now()).then_some(entry.addresses)
    }

    pub fn insert(&self, host: impl Into<String>, addresses: Vec<IpAddr>) {
        self.entries.write().insert(
            host.into(),
            DnsEntry {
                addresses,
                expires_at: Instant::now() + self.ttl,
            },
        );
    }

    pub async fn resolve_host(&self, host: &str, port: u16) -> io::Result<Vec<SocketAddr>> {
        if let Some(addresses) = self.get(host) {
            return Ok(addresses
                .into_iter()
                .map(|address| SocketAddr::new(address, port))
                .collect());
        }
        let addresses: Vec<_> = tokio::net::lookup_host((host, port)).await?.collect();
        self.insert(host, addresses.iter().map(SocketAddr::ip).collect());
        Ok(addresses)
    }

    pub fn purge_expired(&self) {
        let now = Instant::now();
        self.entries
            .write()
            .retain(|_, entry| entry.expires_at > now);
    }

    pub fn len(&self) -> usize {
        self.entries.read().len()
    }
}

impl std::fmt::Debug for DnsCache {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("DnsCache")
            .field("entries", &self.len())
            .finish()
    }
}
