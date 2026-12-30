//! Public pictures, read without a credential.

use std::collections::{HashMap, VecDeque};

/// Loads the pictures of accounts. The calls block, so run them off the UI thread.
pub trait PictureSource: Send + Sync {
    /// A small PNG of a profile picture. `None` leaves the initial in its place:
    /// an address of another host, no answer, or no picture in the answer.
    fn avatar(&self, address: &str) -> Option<Vec<u8>>;
}

/// Which pictures to read, for which windows, and what was read before. It keeps
/// no failure, so a window that opens later asks again.
#[derive(Default)]
pub struct PictureCache {
    loading: HashMap<String, Vec<u64>>,
    loaded: HashMap<String, Vec<u8>>,
    queue: VecDeque<String>,
    running: usize,
}

/// The requests that run at one time.
const PARALLEL: usize = 4;
/// ponytail: all pictures are dropped when the cache is full. One is a few
/// kilobytes, so use a least recently used order only if the limit is met.
const KEPT: usize = 512;

impl PictureCache {
    /// A window wants a picture. It is here, or `start` hands out its request.
    pub fn want(&mut self, window: u64, address: &str) -> Option<Vec<u8>> {
        if let Some(png) = self.loaded.get(address) {
            return Some(png.clone());
        }
        let waiting = self.loading.entry(address.to_owned()).or_default();
        if waiting.is_empty() {
            self.queue.push_back(address.to_owned());
        }
        waiting.push(window);
        None
    }

    /// The next address to read now. Each one is answered with `finish`.
    pub fn start(&mut self) -> Option<String> {
        if self.running >= PARALLEL {
            return None;
        }
        let address = self.queue.pop_front()?;
        self.running += 1;
        Some(address)
    }

    /// The windows that wait for the picture.
    pub fn finish(&mut self, address: &str, png: Option<&[u8]>) -> Vec<u64> {
        self.running = self.running.saturating_sub(1);
        let waiting = self.loading.remove(address).unwrap_or_default();
        let Some(png) = png else {
            return Vec::new();
        };
        if self.loaded.len() >= KEPT {
            self.loaded.clear();
        }
        self.loaded.insert(address.to_owned(), png.to_vec());
        waiting
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_asked_again_and_a_picture_is_not() {
        let mut cache = PictureCache::default();
        assert_eq!(cache.want(1, "a"), None);
        assert_eq!(cache.want(2, "a"), None);
        assert_eq!(cache.start().as_deref(), Some("a"));
        assert_eq!(cache.start(), None, "one request for both windows");
        assert!(cache.finish("a", None).is_empty());

        assert_eq!(cache.want(3, "a"), None);
        assert_eq!(cache.start().as_deref(), Some("a"));
        assert_eq!(cache.finish("a", Some(b"png")), [3]);
        assert_eq!(cache.want(4, "a").as_deref(), Some(&b"png"[..]));
        assert_eq!(cache.start(), None);
    }

    #[test]
    fn four_requests_run_at_one_time() {
        let mut cache = PictureCache::default();
        for address in ["a", "b", "c", "d", "e"] {
            cache.want(1, address);
        }
        let running: Vec<_> = std::iter::from_fn(|| cache.start()).collect();
        assert_eq!(running, ["a", "b", "c", "d"]);
        cache.finish("a", None);
        assert_eq!(cache.start().as_deref(), Some("e"));
    }
}
