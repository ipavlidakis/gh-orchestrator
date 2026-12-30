//! The dashboard wire codecs, between the frontend JSON and the bridge bytes. They port the rules
//! of the Swift host's codecs, such as the value limits that choose a failure name. The bridge and
//! `RustGitHubCore` own the GitHub rules.

mod decode;
mod details;
mod encode;

pub(crate) use decode::{Context, Listing, date, decode, notices, parse as parse_instant};
pub(crate) use details::{checks, checks_failure, checks_reply, issued};
pub(crate) use encode::{Configuration, configuration, configure, refresh};
