use gh_design_system::{
    IconSource,
    octicons::{ALWAYS, Octicons},
};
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
        if name.starts_with(ALWAYS) {
            return Octicons.symbol(name, tint, points, pixels);
        }
        let symbol = CString::new(name).ok()?;
        let side = usize::from(pixels);
        let mut buffer = vec![0; side * side * 4];
        // AppKit writes the requested square in the same BGRA order GPUI expects.
        if !unsafe {
            gh_design_symbol(
                symbol.as_ptr(),
                tint,
                f64::from(points),
                side as isize,
                buffer.as_mut_ptr(),
            )
        } {
            // Some shared names, such as `commit`, are not SF Symbols.
            return Octicons.symbol(name, tint, points, pixels);
        }
        let side = u32::from(pixels);
        let buffer = image::RgbaImage::from_raw(side, side, buffer)?;
        Some(RenderImage::new([image::Frame::new(buffer)]))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Stands in for AppKit, which has no symbol of this name.
    #[unsafe(no_mangle)]
    extern "C" fn gh_design_symbol(_: *const c_char, _: u32, _: f64, _: isize, _: *mut u8) -> bool {
        false
    }

    #[test]
    fn a_name_that_is_no_sf_symbol_draws_its_octicon() {
        for name in ["commit", "link.external"] {
            let drawn = Symbols.symbol(name, 0x123456, 16, 32).expect(name);
            let octicon = Octicons.symbol(name, 0x123456, 16, 32).unwrap();
            assert_eq!(drawn.as_bytes(0), octicon.as_bytes(0), "{name}");
        }
        assert!(Symbols.symbol("unknown", 0, 16, 32).is_none());
    }
}
