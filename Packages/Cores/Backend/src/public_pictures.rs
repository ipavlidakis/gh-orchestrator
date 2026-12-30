//! Public pictures, read without a credential.

/// Loads the pictures of accounts. The calls block, so run them off the UI thread.
pub trait PictureSource: Send + Sync {
    /// A small PNG of a profile picture. `None` leaves the initial in its place:
    /// an address of another host, no answer, or no picture in the answer.
    fn avatar(&self, address: &str) -> Option<Vec<u8>>;
}
