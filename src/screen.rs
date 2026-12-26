//! Fitting the window on any screen: any resolution, any scaling, and one that changes while the
//! app is open, as when Windows gets its graphics driver.

/// What the window opens with, in points.
pub const USUAL: [f64; 2] = [1000.0, 680.0];
/// The least space every page has room in, in points. A smaller window gets everything smaller.
const LEAST: [f32; 2] = [760.0, 560.0];
/// As small as someone can make the window, in pixels. Text can still be read then.
pub const SMALLEST: [u32; 2] = [456, 336];

/// Pixels per point for a window of this many pixels, where Windows itself asks for `scale`.
pub fn scale(w: u32, h: u32, scale: f32) -> f32 {
    let room = (w as f32 / LEAST[0]).min(h as f32 / LEAST[1]);
    // In steps, since every new size of text has to be drawn first.
    if room >= scale { scale } else { ((room * 64.0).floor() / 64.0).max(0.25) }
}

/// The size of the window's inside and the place of its outside, all in pixels: as large as
/// `want`, but within `work`, the part of the screen the taskbar leaves free. `at` is where it is
/// now. Without it, it goes in the middle.
pub fn fit(work: [i32; 4], frame: [i32; 2], want: [i32; 2], at: Option<[i32; 2]>) -> ([i32; 2], [i32; 2]) {
    let room = |i: usize| work[i + 2] - work[i];
    let size: [i32; 2] = std::array::from_fn(|i| want[i].min(room(i) - frame[i]).max(1));
    let place = std::array::from_fn(|i| {
        let spare = (room(i) - size[i] - frame[i]).max(0);
        at.map_or(work[i] + spare / 2, |at| at[i].clamp(work[i], work[i] + spare))
    });
    (size, place)
}

/// The same for the small bar with a license number: always in the middle of the top edge, `gap`
/// away from it.
pub fn top(work: [i32; 4], gap: i32, want: [i32; 2]) -> ([i32; 2], [i32; 2]) {
    let within = [work[0] + gap, work[1] + gap, work[2] - gap, work[3] - gap];
    let (size, place) = fit(within, [0, 0], want, None);
    (size, [place[0], within[1]])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_bar_is_in_the_middle_of_the_top_edge() {
        assert_eq!(top([0, 0, 1920, 1040], 12, [560, 56]), ([560, 56], [680, 12]));
        // Below a taskbar at the top, on a second screen to the left.
        assert_eq!(top([-1280, 40, 0, 1024], 12, [560, 56]), ([560, 56], [-920, 52]));
        // One that's wider than the screen fills it.
        assert_eq!(top([0, 0, 640, 440], 12, [900, 90]), ([616, 90], [12, 12]));
    }

    #[test]
    fn fits_every_screen_at_every_scaling() {
        let screens = [(640, 480), (800, 600), (1024, 600), (1024, 768), (1280, 720), (1366, 768), (768, 1366), (1600, 900), (1920, 1080), (1080, 1920), (2160, 1440), (3440, 1440), (3840, 2160), (5120, 1440), (7680, 4320)];
        for (w, h) in screens {
            for percent in [100, 125, 150, 175, 200, 225, 250, 300, 350, 400, 500] {
                let s = percent as f32 / 100.0;
                // Windows itself doesn't offer more scaling than leaves 640 x 480 points or so.
                if (w as f32 / s) < 426.0 || (h as f32 / s) < 320.0 {
                    continue;
                }
                let px = |points: f32| (points * s).round() as i32;
                // A taskbar at the bottom, and a window's title bar and borders.
                let (work, frame) = ([0, 0, w, h - px(40.0)], [px(16.0), px(39.0)]);
                let (size, place) = fit(work, frame, [px(1000.0), px(680.0)], None);
                assert!(place[0] >= 0 && place[1] >= 0 && place[0] + size[0] + frame[0] <= work[2] && place[1] + size[1] + frame[1] <= work[3], "{w}x{h} at {percent}%");
                let ppp = scale(size[0] as u32, size[1] as u32, s);
                let page = [size[0] as f32 / ppp, size[1] as f32 / ppp];
                assert!(ppp <= s && page[0] >= LEAST[0] && page[1] >= LEAST[1], "{w}x{h} at {percent}%: {page:?} points");
                // 13 point text, the smallest there is.
                assert!(ppp * 13.0 > 5.6, "{w}x{h} at {percent}%: text of {} pixels", ppp * 13.0);
                if w >= px(1016.0) && h >= px(759.0) {
                    assert!(ppp == s && size == [px(1000.0), px(680.0)], "{w}x{h} at {percent}% has room for all of it");
                }
            }
        }
        let [w, h] = SMALLEST;
        assert!(scale(w, h, 1.0) * 13.0 >= 7.5);
        assert_eq!(scale(0, 0, 1.0), 0.25);
    }

    #[test]
    fn comes_back_when_the_screen_changes() {
        let frame = [16, 39];
        // At the right edge of a large screen that turns into a small one.
        let (size, place) = fit([0, 0, 1024, 728], frame, [1000, 680], Some([900, 300]));
        assert_eq!((size, place), ([1000, 680], [8, 9]));
        let (size, place) = fit([0, 0, 800, 560], frame, [1000, 680], Some([900, 300]));
        assert_eq!((size, place), ([784, 521], [0, 0]));
        // One that's fine where it is stays there, also on a second screen to the left.
        assert_eq!(fit([-1920, 0, 0, 1040], frame, [1000, 680], Some([-1500, 200])), ([1000, 680], [-1500, 200]));
    }
}
