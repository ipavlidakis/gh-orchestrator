//! The dashboard wire codecs. They only copy fields between the frontend JSON and the bridge
//! bytes. The bridge and `RustGitHubCore` own every rule about them.

mod decode;
mod details;
mod encode;

pub(crate) use decode::{Context, Listing, date, decode, parse as parse_instant};
pub(crate) use details::{checks, checks_failure, checks_reply};
pub(crate) use encode::{Configuration, configuration, configure, refresh};
