//! An installer's own icon. Exe files carry one, and MSI packages keep theirs in a table.

use crate::{pictures, win::wide};
use egui::{Color32, ColorImage};
use std::{fs, mem, path::Path, ptr};
use windows_sys::{
    Win32::{
        Graphics::Gdi::{BI_RGB, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS, DeleteObject, GetDC, GetDIBits, HBITMAP, HDC, ReleaseDC},
        System::ApplicationInstallationAndServicing::{
            MSIDBOPEN_READONLY, MSIHANDLE, MsiCloseHandle, MsiDatabaseOpenViewW, MsiOpenDatabaseW, MsiRecordDataSize, MsiRecordReadStream, MsiViewExecute, MsiViewFetch,
        },
        UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO, PrivateExtractIconsW},
    },
    core::PCWSTR,
};

/// The icon of `file`, `side` pixels wide and high. `scratch` is a folder for temporary files.
pub fn read(file: &Path, side: usize, scratch: &Path) -> Option<ColorImage> {
    if !file.extension().is_some_and(|e| e.eq_ignore_ascii_case("msi")) {
        return from_program(file, side);
    }
    let data = from_msi(file)?;
    // Windows only reads icons from files. The table holds .ico files and small programs.
    let kind = if data.starts_with(&[0, 0, 1, 0]) { "ico" } else { "exe" };
    let copy = scratch.join(format!("icon-{}.{kind}", crate::files::hash_text(&file.to_string_lossy()).get(..12)?));
    fs::create_dir_all(scratch).ok()?;
    fs::write(&copy, data).ok()?;
    let icon = from_program(&copy, side);
    let _ = fs::remove_file(&copy);
    icon
}

/// The icon of `file` as an .ico of its own, in the sizes Windows uses.
pub fn ico(file: &Path, scratch: &Path) -> Option<Vec<u8>> {
    made_of(|side| read(file, side, scratch))
}

/// The same made from any picture Windows can open.
pub fn from_picture(file: &Path) -> Option<Vec<u8>> {
    made_of(|side| pictures::read(file, [side, side], pictures::Fit::Inside))
}

fn made_of(picture: impl Fn(usize) -> Option<ColorImage>) -> Option<Vec<u8>> {
    const SIDES: [u32; 4] = [256, 48, 32, 16];
    let pictures = SIDES.iter().map(|side| picture(*side as usize).map(|p| plain(&p))).collect::<Option<Vec<_>>>()?;
    Some(crate::shop::ico(&SIDES, &pictures))
}

/// A picture the way icon files hold them: a header, rows from the bottom up, and an empty mask.
fn plain(picture: &ColorImage) -> Vec<u8> {
    let [w, h] = picture.resolution();
    let mut out = Vec::new();
    for n in [40, w as u32, 2 * h as u32, 1 | 32 << 16, 0, 0, 0, 0, 0, 0] {
        out.extend(n.to_le_bytes());
    }
    for row in picture.pixels().rchunks_exact(w) {
        out.extend(row.iter().flat_map(|p| {
            let [r, g, b, a] = p.to_srgba_unmultiplied();
            [b, g, r, a]
        }));
    }
    out.resize(out.len() + w.div_ceil(32) * 4 * h, 0);
    out
}

fn from_program(file: &Path, side: usize) -> Option<ColorImage> {
    // Sizes nearly every icon is drawn in come straight from the file. Others are made from the
    // largest one, since Windows is bad at resizing.
    let size = if [16, 24, 32, 48, 256].contains(&side) { side } else { 256 };
    let mut icon: HICON = ptr::null_mut();
    unsafe {
        let mut id = 0;
        let found = PrivateExtractIconsW(wide(file).as_ptr(), 0, size as i32, size as i32, &mut icon, &mut id, 1, 0);
        if found == 0 || found == u32::MAX || icon.is_null() {
            return None;
        }
        let pixels = pixels(icon, size);
        DestroyIcon(icon);
        Some(shrink(&pixels?, size, side))
    }
}

/// Red, green, blue and opacity of every pixel, with the opacity already multiplied in.
unsafe fn pixels(icon: HICON, size: usize) -> Option<Vec<[f32; 4]>> {
    unsafe {
        let mut info: ICONINFO = mem::zeroed();
        if GetIconInfo(icon, &mut info) == 0 {
            return None;
        }
        let screen = GetDC(ptr::null_mut());
        let colour = bitmap(screen, info.hbmColor, size);
        let mask = bitmap(screen, info.hbmMask, size);
        ReleaseDC(ptr::null_mut(), screen);
        for b in [info.hbmColor, info.hbmMask] {
            if !b.is_null() {
                DeleteObject(b);
            }
        }
        let (colour, mask) = (colour?, mask?);
        // Old icons have no opacity of their own, only a mask.
        let old = colour.iter().all(|p| p[3] == 0);
        Some(
            colour
                .iter()
                .zip(&mask)
                .map(|(c, m)| {
                    let a = if old { if m[0] == 0 { 1.0 } else { 0.0 } } else { c[3] as f32 / 255.0 };
                    [c[2] as f32 * a, c[1] as f32 * a, c[0] as f32 * a, a * 255.0]
                })
                .collect(),
        )
    }
}

unsafe fn bitmap(screen: HDC, from: HBITMAP, size: usize) -> Option<Vec<[u8; 4]>> {
    unsafe {
        if from.is_null() {
            return None;
        }
        let mut info: BITMAPINFO = mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: size as i32, biHeight: -(size as i32), biPlanes: 1, biBitCount: 32, biCompression: BI_RGB, ..mem::zeroed() };
        let mut out = vec![[0u8; 4]; size * size];
        let lines = GetDIBits(screen, from, 0, size as u32, out.as_mut_ptr().cast(), &mut info, DIB_RGB_COLORS);
        (lines == size as i32).then_some(out)
    }
}

/// Each new pixel is the average of the ones it covers.
fn shrink(from: &[[f32; 4]], size: usize, side: usize) -> ColorImage {
    let step = size as f32 / side as f32;
    let mut out = Vec::with_capacity(side * side);
    let cover = |i: usize| {
        let (a, b) = (i as f32 * step, (i + 1) as f32 * step);
        (a as usize..(b.ceil() as usize).min(size)).map(move |k| (k, (b.min(k as f32 + 1.0) - a.max(k as f32)).max(0.0)))
    };
    for y in 0..side {
        for x in 0..side {
            let mut sum = [0f32; 4];
            for (j, down) in cover(y) {
                for (i, across) in cover(x) {
                    let p = from[j * size + i];
                    sum = std::array::from_fn(|k| sum[k] + p[k] * down * across);
                }
            }
            let [r, g, b, a] = sum.map(|v| (v / (step * step) + 0.5) as u8);
            out.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage::new([side, side], out)
}

/// Closes itself, in any order.
struct Handle(MSIHANDLE);

impl Drop for Handle {
    fn drop(&mut self) {
        unsafe { MsiCloseHandle(self.0) };
    }
}

/// The picture Windows shows for this package in its list of apps, or any other it carries.
fn from_msi(file: &Path) -> Option<Vec<u8>> {
    unsafe {
        let mut db = 0;
        if MsiOpenDatabaseW(wide(file).as_ptr(), MSIDBOPEN_READONLY as PCWSTR, &mut db) != 0 {
            return None;
        }
        let db = Handle(db);
        let first = |query: &str| -> Option<Vec<u8>> {
            let mut view = 0;
            if MsiDatabaseOpenViewW(db.0, wide(query).as_ptr(), &mut view) != 0 {
                return None;
            }
            let view = Handle(view);
            let mut record = 0;
            if MsiViewExecute(view.0, 0) != 0 || MsiViewFetch(view.0, &mut record) != 0 {
                return None;
            }
            let record = Handle(record);
            let mut size = MsiRecordDataSize(record.0, 1);
            if size == 0 || size > 16 << 20 {
                return None;
            }
            let mut data = vec![0u8; size as usize];
            (MsiRecordReadStream(record.0, 1, data.as_mut_ptr(), &mut size) == 0).then(|| {
                data.truncate(size as usize);
                data
            })
        };
        first("SELECT `Icon`.`Data` FROM `Icon`, `Property` WHERE `Property`.`Property` = 'ARPPRODUCTICON' AND `Icon`.`Name` = `Property`.`Value`").or_else(|| first("SELECT `Data` FROM `Icon`"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_a_program_at_any_size() {
        let explorer = Path::new("C:\\Windows\\explorer.exe");
        for side in [32, 40, 48, 64] {
            let icon = read(explorer, side, &std::env::temp_dir()).unwrap();
            assert_eq!(icon.resolution(), [side, side]);
            let solid = icon.pixels().iter().filter(|p| p.a() > 200).count();
            assert!(solid > side * side / 4, "{side}: {solid} solid pixels");
            assert!(icon.pixels().iter().all(|p| p.r() <= p.a() && p.g() <= p.a() && p.b() <= p.a()));
        }
        assert!(read(Path::new("C:\\Windows\\win.ini"), 32, &std::env::temp_dir()).is_none());
    }
}
