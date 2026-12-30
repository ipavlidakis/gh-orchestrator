//! Profile pictures and the pictures of bodies, read without a credential. This
//! client is apart from the GitHub transport, as the release client is: it takes
//! no header from a caller, so no token can reach it. It asks only hosts of
//! GitHub and follows no redirect.

use crate::Endpoint;
use gh_backend::public_pictures::{NoPicture, Picture, PictureSource, shows};
use image::{ImageFormat, ImageReader, Limits};
use std::{io::Cursor, time::Duration};

mod drawing;

const AVATARS: &str = "https://avatars.githubusercontent.com/";
/// The macOS loader has the same limit.
const BYTE_LIMIT: u64 = 1 << 20;
/// The largest side that is decoded. GitHub answers with the size that is asked.
const SIDE_LIMIT: u32 = 1024;
/// Twice the largest avatar on the screen.
const SIDE: u32 = 64;
/// The limits of a picture in a body: bytes, pixels a side, and the pixels that
/// are kept, which are twice the widest column.
const IMAGE_BYTE_LIMIT: u64 = 10 << 20;
const IMAGE_SIDE_LIMIT: u32 = 8192;
const IMAGE_KEPT: (u32, u32) = (1600, 4096);

pub struct PublicPictures {
    agent: ureq::Agent,
    avatars: String,
    /// In place of every host, for the app check.
    loopback: Option<String>,
}

impl PublicPictures {
    pub fn new(endpoint: Endpoint) -> Self {
        let loopback = match endpoint {
            Endpoint::GitHub => None,
            Endpoint::Loopback(port) => Some(format!("http://127.0.0.1:{port}/images/")),
        };
        let avatars = match endpoint {
            Endpoint::GitHub => AVATARS.to_owned(),
            Endpoint::Loopback(port) => format!("http://127.0.0.1:{port}/avatars/"),
        };
        let config = ureq::Agent::config_builder()
            .http_status_as_error(false)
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
            loopback,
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
        small_png(&self.read(&url, BYTE_LIMIT).ok()?)
    }

    fn image(&self, address: &str) -> Result<Picture, NoPicture> {
        let (_, rest) = shows(address).ok_or(NoPicture::Failed)?;
        let url = match &self.loopback {
            Some(origin) => format!("{origin}{rest}"),
            None => address.to_owned(),
        };
        let bytes = self.read(&url, IMAGE_BYTE_LIMIT)?;
        let start = bytes.iter().position(|byte| !byte.is_ascii_whitespace());
        let picture = match start.map(|start| bytes[start]) {
            Some(b'<') => drawing::png(&bytes),
            _ => body_png(&bytes),
        };
        picture.ok_or(NoPicture::Failed)
    }
}

impl PublicPictures {
    fn read(&self, url: &str, limit: u64) -> Result<Vec<u8>, NoPicture> {
        let mut reply = self.agent.get(url).call().map_err(|_| NoPicture::Failed)?;
        match reply.status().as_u16() {
            200 => {}
            401 | 403 => return Err(NoPicture::Refused),
            _ => return Err(NoPicture::Failed),
        }
        let body = reply.body_mut().with_config().limit(limit);
        body.read_to_vec().map_err(|_| NoPicture::Failed)
    }
}

fn decode(bytes: &[u8], side: u32, memory: u64) -> Option<image::DynamicImage> {
    let mut reader = ImageReader::new(Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = Limits::default();
    limits.max_image_width = Some(side);
    limits.max_image_height = Some(side);
    limits.max_alloc = Some(memory);
    reader.limits(limits);
    reader.decode().ok()
}

fn encode(image: &image::DynamicImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// The first frame of a picture, made smaller if it is larger than a screen needs.
fn body_png(bytes: &[u8]) -> Option<Picture> {
    let image = decode(bytes, IMAGE_SIDE_LIMIT, 256 << 20)?;
    let (width, height) = (image.width(), image.height());
    let (wide, tall) = IMAGE_KEPT;
    let image = if width > wide || height > tall {
        image.thumbnail(wide, tall)
    } else {
        image
    };
    Some(Picture {
        png: encode(&image)?,
        width,
        height,
    })
}

/// Decodes with a limit on pixels and memory, so only a picture that decodes
/// reaches the screen.
fn small_png(bytes: &[u8]) -> Option<Vec<u8>> {
    encode(&decode(bytes, SIDE_LIMIT, 16 << 20)?.thumbnail(SIDE, SIDE))
}

#[cfg(test)]
mod tests;
