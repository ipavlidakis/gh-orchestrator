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

const BODY: &str = "https://camo.githubusercontent.com/a/b?x=1";

#[test]
fn a_body_picture_keeps_its_size_and_is_made_smaller_for_the_screen() {
    let (pictures, server) = serve("200 OK", picture(2000, ImageFormat::Png));
    let image = pictures.image(BODY).unwrap();
    let lines = server.join().unwrap();
    assert_eq!(lines[0], "get /images/a/b?x=1 http/1.1");
    assert!(!lines.iter().any(|line| line.starts_with("authorization:")));
    assert_eq!((image.width, image.height), (2000, 2000));
    let kept = image::load_from_memory_with_format(&image.png, ImageFormat::Png).unwrap();
    assert_eq!((kept.width(), kept.height()), (1600, 1600));
}

#[test]
fn a_body_picture_that_is_refused_or_bad_says_which() {
    let good = picture(8, ImageFormat::Png);
    for (status, body, why) in [
        ("403 Forbidden", good.clone(), NoPicture::Refused),
        ("302 Found", good.clone(), NoPicture::Failed),
        ("200 OK", good[..20].to_vec(), NoPicture::Failed),
        (
            "200 OK",
            picture(IMAGE_SIDE_LIMIT + 1, ImageFormat::Png),
            NoPicture::Failed,
        ),
    ] {
        let (pictures, server) = serve(status, body);
        assert_eq!(pictures.image(BODY), Err(why), "{status}");
        server.join().unwrap();
    }
    let pictures = PublicPictures::new(Endpoint::GitHub);
    assert_eq!(
        pictures.image("https://e.test/a.png"),
        Err(NoPicture::Failed)
    );
}

#[test]
fn a_drawing_reads_nothing_outside_itself() {
    let folder = std::env::temp_dir().join(format!("gh-drawing-{}", std::process::id()));
    std::fs::create_dir_all(&folder).unwrap();
    let file = folder.join("red.png");
    let mut red = image::RgbImage::new(4, 4);
    red.pixels_mut().for_each(|pixel| pixel.0 = [255, 0, 0]);
    red.save(&file).unwrap();
    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"10\" height=\"6\">\
         <image href=\"{}\" width=\"10\" height=\"6\"/></svg>",
        file.display()
    );
    let (pictures, server) = serve("200 OK", svg.into_bytes());
    let drawn = pictures.image(BODY).unwrap();
    server.join().unwrap();
    std::fs::remove_dir_all(folder).unwrap();
    assert_eq!((drawn.width, drawn.height), (10, 6));
    let pixels = image::load_from_memory(&drawn.png).unwrap().to_rgba8();
    assert!(
        pixels.pixels().all(|pixel| pixel.0[3] == 0),
        "nothing was drawn"
    );
}

/// A badge is mostly text, and it names a generic family or fonts that end in one.
#[test]
fn a_drawing_has_its_text() {
    for family in ["sans-serif", "serif", "monospace"] {
        let svg = format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"60\" height=\"20\">\
             <text x=\"2\" y=\"14\" font-family=\"{family}\" font-size=\"11\">passing</text></svg>"
        );
        let (pictures, server) = serve("200 OK", svg.into_bytes());
        let drawn = pictures.image(BODY).unwrap();
        server.join().unwrap();
        let pixels = image::load_from_memory(&drawn.png).unwrap().to_rgba8();
        assert!(
            pixels.pixels().any(|pixel| pixel.0[3] > 0),
            "{family}: no text"
        );
    }
}

#[test]
fn each_generic_family_has_a_face_without_the_fonts_of_windows() {
    use resvg::usvg::fontdb::{Database, Family, Query};
    let mut fonts = Database::new();
    fonts.load_system_fonts();
    let windows = ["Arial", "Times New Roman", "Courier New"];
    let gone: Vec<_> = fonts
        .faces()
        .filter(|face| {
            face.families
                .iter()
                .any(|(name, _)| windows.contains(&name.as_str()))
        })
        .map(|face| face.id)
        .collect();
    for face in gone {
        fonts.remove_face(face);
    }
    super::drawing::set_families(&mut fonts);
    for family in [Family::SansSerif, Family::Serif, Family::Monospace] {
        let query = Query {
            families: &[family],
            ..Query::default()
        };
        assert!(fonts.query(&query).is_some(), "{family:?}");
    }
}
