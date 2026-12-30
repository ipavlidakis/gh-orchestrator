use super::*;
use std::{
    io::{BufRead, BufReader, Write},
    net::TcpListener,
    thread::JoinHandle,
};

fn picture(side: u32, format: ImageFormat) -> Vec<u8> {
    let image = image::DynamicImage::ImageRgb8(image::RgbImage::new(side, side));
    let mut bytes = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut bytes), format)
        .unwrap();
    bytes
}

/// Answers one request, and returns what it asked for.
fn serve(status: &str, body: Vec<u8>) -> (PublicPictures, JoinHandle<Vec<String>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    let head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nLocation: https://e.test/x\r\nConnection: close\r\n\r\n",
        body.len()
    );
    let server = std::thread::spawn(move || {
        let (stream, _) = listener.accept().unwrap();
        let mut reader = BufReader::new(stream);
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            reader.read_line(&mut line).unwrap();
            if line.trim().is_empty() {
                break;
            }
            lines.push(line.trim().to_ascii_lowercase());
        }
        // The client may close before it reads a body that is too long.
        let stream = reader.get_mut();
        let _ = stream.write_all(head.as_bytes());
        let _ = stream.write_all(&body);
        lines
    });
    (PublicPictures::new(Endpoint::Loopback(port)), server)
}

const ADDRESS: &str = "https://avatars.githubusercontent.com/u/1?v=4";

#[test]
fn the_request_is_anonymous_and_the_answer_becomes_a_small_png() {
    for format in [
        ImageFormat::Png,
        ImageFormat::Jpeg,
        ImageFormat::Gif,
        ImageFormat::WebP,
    ] {
        let (pictures, server) = serve("200 OK", picture(200, format));
        let png = pictures.avatar(ADDRESS).unwrap();
        let lines = server.join().unwrap();
        assert_eq!(lines[0], "get /avatars/u/1?v=4&s=64 http/1.1");
        for name in ["authorization:", "cookie:"] {
            assert!(
                !lines.iter().any(|line| line.starts_with(name)),
                "{lines:?}"
            );
        }
        let image = image::load_from_memory_with_format(&png, ImageFormat::Png).unwrap();
        assert_eq!((image.width(), image.height()), (64, 64));
    }
}

#[test]
fn a_bad_answer_is_no_picture() {
    let good = picture(8, ImageFormat::Png);
    let mut long = good.clone();
    long.resize(BYTE_LIMIT as usize + 1, 0);
    for (status, body) in [
        ("302 Found", good.clone()),
        ("404 Not Found", good.clone()),
        ("200 OK", good[..good.len() / 2].to_vec()),
        ("200 OK", b"<svg/>".to_vec()),
        ("200 OK", picture(SIDE_LIMIT + 1, ImageFormat::Png)),
        ("200 OK", long),
    ] {
        let (pictures, server) = serve(status, body);
        assert_eq!(pictures.avatar(ADDRESS), None, "{status}");
        server.join().unwrap();
    }
}

#[test]
fn another_address_is_not_asked() {
    // Nothing listens here, and nothing is sent.
    let pictures = PublicPictures::new(Endpoint::GitHub);
    for address in [
        "http://avatars.githubusercontent.com/u/1",
        "https://avatars.githubusercontent.com.e.test/u/1",
        "https://user@avatars.githubusercontent.com/u/1",
        "https://avatars.githubusercontent.com:444/u/1",
        "https://github.com/octocat.png",
        "file:///etc/hosts",
    ] {
        assert!(address.strip_prefix(AVATARS).is_none(), "{address}");
        assert_eq!(pictures.avatar(address), None);
    }
}
