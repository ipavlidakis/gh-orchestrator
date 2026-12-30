//! Public pictures, read without a credential.

use std::collections::{HashMap, VecDeque};

/// Loads the pictures of accounts. The calls block, so run them off the UI thread.
pub trait PictureSource: Send + Sync {
    /// A small PNG of a profile picture. `None` leaves the initial in its place:
    /// an address of another host, no answer, or no picture in the answer.
    fn avatar(&self, address: &str) -> Option<Vec<u8>>;

    /// A picture in a body. Ask only for an address that `shows` accepts.
    fn image(&self, address: &str) -> Result<Picture, NoPicture>;
}

/// A decoded picture, ready for the screen.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Picture {
    pub png: Vec<u8>,
    /// The size to draw it at, if the column is wide enough. A drawing has more
    /// pixels than this, for a dense screen.
    pub width: u32,
    pub height: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoPicture {
    /// The host refused the address. A signed address of a private picture
    /// expires, so the body that holds it can be read again.
    Refused,
    /// No answer, another host, or nothing that decodes within the limits.
    Failed,
}

/// The hosts that serve the pictures of GitHub's own `bodyHTML`. A picture of
/// any other host is not asked for, so a comment cannot learn who reads it.
/// GitHub rewrites the pictures of other hosts to `camo`, and attachments to
/// `private-user-images`.
const IMAGE_HOSTS: [&str; 6] = [
    "https://camo.githubusercontent.com/",
    "https://private-user-images.githubusercontent.com/",
    "https://user-images.githubusercontent.com/",
    "https://raw.githubusercontent.com/",
    "https://gist.githubusercontent.com/",
    "https://avatars.githubusercontent.com/",
];

/// The host part and the rest of an address that may be asked for.
pub fn shows(address: &str) -> Option<(&'static str, &str)> {
    // Each prefix ends with the slash after the host, so no address passes with
    // another host, a port or a user name.
    IMAGE_HOSTS
        .iter()
        .find_map(|host| Some((*host, address.strip_prefix(host)?)))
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
    fn only_the_hosts_of_github_show_pictures() {
        assert_eq!(
            shows("https://camo.githubusercontent.com/a/b?x=1").map(|(_, rest)| rest),
            Some("a/b?x=1")
        );
        assert!(shows("https://gist.githubusercontent.com/a/b/raw/c.png").is_some());
        for address in [
            "http://camo.githubusercontent.com/a",
            "https://camo.githubusercontent.com.e.test/a",
            "https://user@camo.githubusercontent.com/a",
            "https://camo.githubusercontent.com:444/a",
            "https://github.com/user-attachments/assets/a",
            "https://e.test/a.png",
            "data:image/png;base64,AAAA",
        ] {
            assert_eq!(shows(address), None, "{address}");
        }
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
