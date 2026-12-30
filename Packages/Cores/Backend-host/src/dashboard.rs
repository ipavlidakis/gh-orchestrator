//! The dashboard wire codecs. They only copy fields between the frontend JSON and the bridge
//! bytes. The bridge and `RustGitHubCore` own every rule about them.

mod decode;
mod encode;

pub(crate) use decode::{Context, Listing, decode};
pub(crate) use encode::{Configuration, configuration, configure, refresh};
