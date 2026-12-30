//! Decodes a public picture within limits. The host of a system reads the bytes;
//! what it may ask and what may reach the screen is the same for all of them.

#![forbid(unsafe_code)]

use gh_backend::public_pictures::{NoPicture, Picture, shows};
use image::{DynamicImage, ImageFormat, ImageReader, Limits};
use std::io::Cursor;

mod drawing;
#[cfg(test)]
mod tests;

/// The limits of a picture in a body: bytes, pixels a side, and the pixels that
/// are kept, which are twice the widest column.
pub const IMAGE_BYTE_LIMIT: u64 = 10 << 20;
pub const IMAGE_SIDE_LIMIT: u32 = 8192;
const IMAGE_KEPT: (u32, u32) = (1600, 4096);

/// Reads a picture of a body. `get` answers with the status and the bytes of one
/// request, without a credential and without following a redirect. It is not
/// called for a host that may not be asked.
pub fn read(
    address: &str,
    get: impl FnOnce(&str) -> Result<(u16, Vec<u8>), NoPicture>,
) -> Result<Picture, NoPicture> {
    shows(address).ok_or(NoPicture::Failed)?;
    let (status, bytes) = get(address)?;
    match status {
        200 if bytes.len() as u64 <= IMAGE_BYTE_LIMIT => {}
        401 | 403 => return Err(NoPicture::Refused),
        _ => return Err(NoPicture::Failed),
    }
    let start = bytes.iter().position(|byte| !byte.is_ascii_whitespace());
    let picture = match start.map(|start| bytes[start]) {
        Some(b'<') => drawing::png(&bytes),
        _ => body_png(&bytes),
    };
    picture.ok_or(NoPicture::Failed)
}

/// A square picture of at most `side` pixels, from one of at most `limit`.
pub fn thumbnail(bytes: &[u8], limit: u32, side: u32) -> Option<Vec<u8>> {
    encode(&decode(bytes, limit, 16 << 20)?.thumbnail(side, side))
}

fn decode(bytes: &[u8], side: u32, memory: u64) -> Option<DynamicImage> {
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

fn encode(image: &DynamicImage) -> Option<Vec<u8>> {
    let mut png = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut png), ImageFormat::Png)
        .ok()?;
    Some(png)
}

/// The first frame of a picture, made smaller if it is larger than a screen needs.
fn body_png(bytes: &[u8]) -> Option<Picture> {
    let image = decode(bytes, IMAGE_SIDE_LIMIT, 128 << 20)?;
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
