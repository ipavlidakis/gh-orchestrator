use gh_design_system::IconSource;
use gpui::RenderImage;
use std::ffi::{CString, c_char};

unsafe extern "C" {
    fn gh_design_symbol(
        name: *const c_char,
        tint: u32,
        points: f64,
        pixels: isize,
        buffer: *mut u8,
    ) -> bool;
}

pub struct Symbols;

impl IconSource for Symbols {
    fn symbol(&self, name: &str, tint: u32, points: u16, pixels: u16) -> Option<RenderImage> {
        if points == 0 || !(1..=256).contains(&pixels) {
            return None;
        }
        if name.starts_with(gh_design_system::octicons::ALWAYS) {
            return gh_design_system::octicons::Octicons.symbol(name, tint, points, pixels);
        }
        let name = CString::new(name).ok()?;
        let side = usize::from(pixels);
        let mut buffer = vec![0; side * side * 4];
        // AppKit writes the requested square in the same BGRA order GPUI expects.
        if !unsafe {
            gh_design_symbol(
                name.as_ptr(),
                tint,
                f64::from(points),
                side as isize,
                buffer.as_mut_ptr(),
            )
        } {
            return None;
        }
        let side = u32::from(pixels);
        let buffer = image::RgbaImage::from_raw(side, side, buffer)?;
        Some(RenderImage::new([image::Frame::new(buffer)]))
    }
}
