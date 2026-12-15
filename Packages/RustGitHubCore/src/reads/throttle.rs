use super::cache::Key;
use super::{LimitKind, Origin, Partition, RateLimit, ReadKind};
use std::collections::HashMap;
use std::time::Duration;

#[derive(Eq, Hash, PartialEq)]
struct Bucket {
    origin: Origin,
    partition: Partition,
    kind: Option<ReadKind>,
}

impl Bucket {
    fn new(key: &Key, kind: Option<ReadKind>) -> Self {
        Self {
            origin: key.request.origin.clone(),
            partition: key.partition,
            kind,
        }
    }
}

#[derive(Default)]
pub(super) struct Throttles {
    limits: HashMap<Bucket, RateLimit>,
}

impl Throttles {
    pub fn active(&mut self, key: &Key, now: Duration) -> Option<&RateLimit> {
        self.limits.retain(|_, limit| limit.retry_at > now);
        // Prefer the primary limit when both deadlines match.
        [None, Some(key.request.kind)]
            .into_iter()
            .filter_map(|kind| self.limits.get(&Bucket::new(key, kind)))
            .max_by_key(|limit| limit.retry_at)
    }

    pub fn record(&mut self, key: &Key, limit: &RateLimit) {
        let kind = (limit.kind == LimitKind::Primary).then_some(key.request.kind);
        let bucket = Bucket::new(key, kind);
        if self
            .limits
            .get(&bucket)
            .is_none_or(|current| limit.retry_at >= current.retry_at)
        {
            self.limits.insert(bucket, limit.clone());
        }
    }

    pub fn retire_credentials(&mut self) {
        self.limits
            .retain(|key, _| key.partition != Partition::Authenticated);
    }
}
