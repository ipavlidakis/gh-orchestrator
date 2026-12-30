//! Profile pictures, read without a credential. This client is apart from the
//! GitHub transport, as the release client is: it takes no header from a caller,
//! so no token can reach it. It asks only the avatar host of GitHub and follows
//! no redirect.

use crate::Endpoint;
use gh_backend::public_pictures::PictureSource;
use image::{ImageFormat, ImageReader, Limits};
use std::{io::Cursor, time::Duration};

const AVATARS: &str = "https://avatars.githubusercontent.com/";
/// The macOS loader has the same limit.
const BYTE_LIMIT: u64 = 1 << 20;
/// The largest side that is decoded. GitHub answers with the size that is asked.
const SIDE_LIMIT: u32 = 1024;
/// Twice the largest avatar on the screen.
const SIDE: u32 = 64;

pub struct PublicPictures {
    agent: ureq::Agent,
    avatars: String,
}

impl PublicPictures {
    pub fn new(endpoint: Endpoint) -> Self {
        let avatars = match endpoint {
            Endpoint::GitHub => AVATARS.to_owned(),
            Endpoint::Loopback(port) => format!("http://127.0.0.1:{port}/avatars/"),
        };
        let config = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .proxy(None)
            .user_agent("GHOrchestrator")
            .timeout_connect(Some(Duration::from_secs(5)))
            .timeout_global(Some(Duration::from_secs(15)))
            .build();
        Self {
            agent: config.into(),
            avatars,
        }
    }
}

impl PictureSource for PublicPictures {
    fn avatar(&self, address: &str) -> Option<Vec<u8>> {
        // The prefix ends with the slash after the host, so no address passes
        // with another host, a port or a user name.
        let path = address.strip_prefix(AVATARS)?;
        let join = if path.contains('?') { '&' } else { '?' };
        let url = format!("{}{path}{join}s={SIDE}", self.avatars);
        let mut reply = self.agent.get(&url).call().ok()?;
        if reply.status() != 200 {
            return None;
        }
        let body = reply.body_mut().with_config().limit(BYTE_LIMIT);
        small_png(&body.read_to_vec().ok()?)
    }
}

/// Decodes with a limit on pixels and memory, so only a picture that decodes
/// reaches the screen.
fn small_png(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(SIDE_LIMIT);
    limits.max_image_height = Some(SIDE_LIMIT);
    limits.max_alloc = Some(16 << 20);
    reader.limits(limits);
    let image = reader.decode().ok()?.thumbnail(SIDE, SIDE);
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(png)
}

#[cfg(test)]
mod tests;
