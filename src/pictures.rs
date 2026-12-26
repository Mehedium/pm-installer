//! Pictures in the usual formats, read with the GDI+ that's part of Windows.

use crate::win::wide;
use egui::{Color32, ColorImage};
use std::{path::Path, ptr, sync::OnceLock};
use windows_sys::Win32::Graphics::GdiPlus::*;

/// What Windows takes as a wallpaper, on 10 and 11 alike.
pub const KINDS: [&str; 4] = ["jpg", "jpeg", "png", "bmp"];

#[derive(Clone, Copy, PartialEq)]
pub enum Fit {
    /// All of it, with clear space around it.
    Inside,
    /// Without any space. What's too much is cut off at both ends.
    Cover,
}

/// Lets go of the picture and its file.
struct Image(*mut GpImage);

impl Drop for Image {
    fn drop(&mut self) {
        unsafe { GdipDisposeImage(self.0) };
    }
}

fn ready() -> bool {
    static READY: OnceLock<bool> = OnceLock::new();
    *READY.get_or_init(|| unsafe {
        let mut token = 0;
        GdiplusStartup(&mut token, &GdiplusStartupInput { GdiplusVersion: 1, ..Default::default() }, ptr::null_mut()) == 0
    })
}

/// The picture in `file`, this wide and high. None if Windows can't open it.
pub fn read(file: &Path, [w, h]: [usize; 2], fit: Fit) -> Option<ColorImage> {
    const PREMULTIPLIED: i32 = 0x000E_200B;
    if !ready() {
        return None;
    }
    // They have to outlast the picture that's drawn on them.
    let mut pixels = vec![0u32; w * h];
    unsafe {
        let mut from = ptr::null_mut();
        if GdipCreateBitmapFromFile(wide(file).as_ptr(), &mut from) != 0 || from.is_null() {
            return None;
        }
        let from = Image(from.cast());
        let (mut wide, mut high) = (0, 0);
        GdipGetImageWidth(from.0, &mut wide);
        GdipGetImageHeight(from.0, &mut high);
        if wide == 0 || high == 0 {
            return None;
        }
        let (shares, whole) = ([w as f32 / wide as f32, h as f32 / high as f32], [wide as f32, high as f32]);
        let part = |all: f32, part: f32| (((all - part) / 2.0).round() as i32, (part.round() as i32).max(1));
        let (seen, place) = match fit {
            Fit::Inside => {
                let scale = shares[0].min(shares[1]);
                ([(0, wide as i32), (0, high as i32)], [part(w as f32, whole[0] * scale), part(h as f32, whole[1] * scale)])
            }
            Fit::Cover => {
                let scale = shares[0].max(shares[1]);
                ([part(whole[0], w as f32 / scale), part(whole[1], h as f32 / scale)], [(0, w as i32), (0, h as i32)])
            }
        };

        let mut to = ptr::null_mut();
        if GdipCreateBitmapFromScan0(w as i32, h as i32, w as i32 * 4, PREMULTIPLIED, pixels.as_mut_ptr().cast(), &mut to) != 0 {
            return None;
        }
        let to = Image(to.cast());
        let mut pen = ptr::null_mut();
        if GdipGetImageGraphicsContext(to.0, &mut pen) != 0 {
            return None;
        }
        GdipSetInterpolationMode(pen, InterpolationModeHighQualityBicubic);
        GdipSetPixelOffsetMode(pen, PixelOffsetModeHighQuality);
        // Without this, the edges mix with the nothing beside the picture.
        let mut edges = ptr::null_mut();
        GdipCreateImageAttributes(&mut edges);
        GdipSetImageAttributesWrapMode(edges, WrapModeTileFlipXY, 0, 0);
        let ([x, y], [left, top]) = (place, seen);
        let drawn = GdipDrawImageRectRectI(pen, from.0, x.0, y.0, x.1, y.1, left.0, top.0, left.1, top.1, UnitPixel, edges, 0, ptr::null_mut());
        GdipDisposeImageAttributes(edges);
        GdipDeleteGraphics(pen);
        drop(to);
        if drawn != 0 {
            return None;
        }
    }
    let colours = pixels.iter().map(|p| {
        let [b, g, r, a] = p.to_le_bytes();
        Color32::from_rgba_premultiplied(r, g, b, a)
    });
    Some(ColorImage::new([w, h], colours.collect()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_picture_at_any_size() {
        let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("branding\\png\\pm-installer-app-1024.png");
        let small = read(&file, [48, 48], Fit::Inside).unwrap();
        assert!(small.pixels().iter().filter(|p| p.a() > 200).count() > 48 * 48 / 2);
        assert!(small.pixels().iter().all(|p| p.r() <= p.a() && p.g() <= p.a() && p.b() <= p.a()));
        // A square in the middle of a wide space, and one that fills it.
        let clear = |image: &ColorImage, x: usize| image.pixels()[45 * 160 + x].a() == 0;
        let (inside, cover) = (read(&file, [160, 90], Fit::Inside).unwrap(), read(&file, [160, 90], Fit::Cover).unwrap());
        assert!(clear(&inside, 10) && !clear(&inside, 80) && !clear(&cover, 10));
        assert!(read(&Path::new(env!("CARGO_MANIFEST_DIR")).join("Cargo.toml"), [48, 48], Fit::Inside).is_none());
        assert!(read(Path::new("C:\\no such picture.png"), [48, 48], Fit::Inside).is_none());
    }
}
