use super::*;

#[test]
fn another_host_is_not_read_and_the_status_says_why() {
    let never = |_: &str| -> Result<(u16, Vec<u8>), NoPicture> { panic!("asked") };
    assert_eq!(read("https://e.test/a.png", never), Err(NoPicture::Failed));
    let address = "https://camo.githubusercontent.com/a";
    for (status, why) in [(302, NoPicture::Failed), (403, NoPicture::Refused)] {
        assert_eq!(read(address, |_| Ok((status, Vec::new()))), Err(why));
    }
    let long = vec![0; IMAGE_BYTE_LIMIT as usize + 1];
    assert_eq!(read(address, |_| Ok((200, long))), Err(NoPicture::Failed));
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
