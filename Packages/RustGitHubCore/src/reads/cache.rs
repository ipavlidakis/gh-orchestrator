use super::{CacheHeaders, Partition, ReadPolicy, ReadRequest, Validator};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

#[derive(Clone, Eq, Hash, PartialEq)]
pub(super) struct Key {
    pub partition: Partition,
    pub request: Arc<ReadRequest>,
}

#[derive(Clone)]
pub(super) struct Entry {
    pub body: Arc<[u8]>,
    pub validator: Validator,
    etag: Option<String>,
    last_modified: Option<String>,
    validated_at: Duration,
}

pub(super) struct Cache {
    policy: ReadPolicy,
    entries: HashMap<Key, Entry>,
    least_recent_first: VecDeque<Key>,
    bytes: usize,
}

impl Cache {
    pub fn new(policy: ReadPolicy) -> Self {
        Self {
            policy,
            entries: HashMap::new(),
            least_recent_first: VecDeque::new(),
            bytes: 0,
        }
    }

    pub fn get(&mut self, key: &Key, now: Duration) -> Option<Entry> {
        let entry = self.entries.get(key)?;
        if now.saturating_sub(entry.validated_at) >= self.policy.cache_lifetime {
            self.remove(key);
            return None;
        }
        self.least_recent_first.retain(|stored| stored != key);
        self.least_recent_first.push_back(key.clone());
        Some(entry.clone())
    }

    pub fn store(
        &mut self,
        key: &Key,
        body: Arc<[u8]>,
        headers: CacheHeaders,
        previous: Option<&Entry>,
        now: Duration,
    ) {
        self.remove(key);
        let policy = self.policy;
        if policy.maximum_cached_responses == 0
            || policy.cache_lifetime.is_zero()
            || body.is_empty()
            || body.len() > policy.maximum_cached_bytes
            || headers
                .cache_control
                .is_some_and(|value| value.to_ascii_lowercase().contains("no-store"))
            || headers.vary.is_some_and(|value| value.trim() == "*")
        {
            return;
        }

        let etag = non_empty(headers.etag).or_else(|| previous?.etag.clone());
        let last_modified =
            non_empty(headers.last_modified).or_else(|| previous?.last_modified.clone());
        let Some(validator) = etag
            .clone()
            .map(Validator::Etag)
            .or_else(|| last_modified.clone().map(Validator::LastModified))
        else {
            return;
        };

        while self.entries.len() >= policy.maximum_cached_responses
            || self.bytes > policy.maximum_cached_bytes - body.len()
        {
            let oldest = self.least_recent_first.pop_front().unwrap();
            self.bytes -= self.entries.remove(&oldest).unwrap().body.len();
        }
        self.bytes += body.len();
        self.entries.insert(
            key.clone(),
            Entry {
                body,
                validator,
                etag,
                last_modified,
                validated_at: now,
            },
        );
        self.least_recent_first.push_back(key.clone());
    }

    pub fn remove(&mut self, key: &Key) {
        if let Some(entry) = self.entries.remove(key) {
            self.bytes -= entry.body.len();
            self.least_recent_first.retain(|stored| stored != key);
        }
    }

    pub fn invalidate(&mut self, matches: impl Fn(&Key) -> bool) {
        self.least_recent_first.retain(|key| {
            if matches(key) {
                self.bytes -= self.entries.remove(key).unwrap().body.len();
                return false;
            }
            true
        });
    }
}

fn non_empty(header: Option<String>) -> Option<String> {
    let header = header?;
    let value = header.trim();
    (!value.is_empty()).then(|| value.to_owned())
}
