//! License numbers that are copied one block at a time, and the small bar the window turns into
//! meanwhile, so that the installer behind it can be seen.

use super::{
    App,
    kit::{self, Look},
};
use crate::book;
use egui::{Id, Key, Painter, Pos2, Rect, Sense, Ui, Vec2, pos2, vec2};
use std::collections::BTreeSet;

/// Between two blocks.
const GAP: f32 = 8.0;
/// The bar's margin.
const PAD: f32 = 12.0;
const BUTTON: Vec2 = vec2(108.0, kit::SMALL_H);

/// The parts of a license number, without what's between them.
pub(super) fn blocks(number: &str) -> Vec<&str> {
    number.split(|c: char| !c.is_alphanumeric()).filter(|b| !b.is_empty()).collect()
}

/// Whether there's more than one, and someone wants them like that.
pub(super) fn in_blocks(app: &book::App) -> bool {
    app.license_blocks && blocks(&app.license).len() > 1
}

/// Which blocks of a number were copied.
#[derive(Clone, Debug, Default, PartialEq)]
pub(super) struct Taken {
    copied: BTreeSet<usize>,
    /// Whose turn it is.
    next: usize,
}

impl Taken {
    #[cfg(test)]
    pub(super) fn state(&self) -> (Vec<usize>, usize) {
        (self.copied.iter().copied().collect(), self.next)
    }

    /// Copies the next one, or the one that was `clicked`. After the last it starts over.
    fn take(&mut self, all: usize, clicked: Option<usize>) -> usize {
        if self.copied.len() >= all {
            self.copied.clear();
        }
        let which = clicked.unwrap_or(self.next).min(all - 1);
        self.copied.insert(which);
        self.next = (which + 1) % all;
        which
    }
}

/// Where the blocks go, in lines no wider than `wide`. The last place is for what follows them, and
/// `extra` wide.
pub(super) fn places(p: &Painter, number: &str, wide: f32, extra: f32) -> Vec<Rect> {
    let widths = blocks(number).into_iter().map(|b| kit::galley(p, b, kit::mono(13.0), kit::TEXT).size().x.ceil() + 24.0);
    let mut at = Pos2::ZERO;
    widths.chain((extra > 0.0).then_some(extra)).map(|w| {
        if at.x > 0.0 && at.x + w > wide {
            at = pos2(0.0, at.y + kit::CHIP_H + GAP);
        }
        let rect = Rect::from_min_size(at, vec2(w, kit::CHIP_H));
        at.x += w + GAP;
        rect
    }).collect()
}

/// Draws them, and says which one was clicked.
pub(super) fn show(ui: &Ui, id: Id, at: Pos2, places: &[Rect], number: &str, taken: &Taken) -> Option<usize> {
    let mut clicked = None;
    for (i, (block, place)) in blocks(number).into_iter().zip(places).enumerate() {
        if kit::piece(ui, id.with(i), place.translate(at.to_vec2()), block, taken.copied.contains(&i), taken.next == i).clicked() {
            clicked = Some(i);
        }
    }
    clicked
}

/// Whose license number the window shows while it's a bar.
pub(super) struct Bar {
    app: book::App,
}

impl App {
    /// Copies an app's license number, or one block of it. Then the window makes room.
    pub(super) fn copy_license(&mut self, app: &book::App, clicked: Option<usize>) {
        if !in_blocks(app) {
            self.ctx.copy_text(app.license.trim().to_owned());
            return self.say("Copied");
        }
        let all = blocks(&app.license);
        let which = self.taken.entry(app.license.clone()).or_default().take(all.len(), clicked);
        self.ctx.copy_text(all[which].to_owned());
        self.bar = Some(Bar { app: app.clone() });
        self.ctx.request_repaint();
    }

    pub fn is_bar(&self) -> bool {
        self.bar.is_some()
    }

    /// How large the bar is, in points, where there's room for one this wide.
    pub fn bar_size(&self, most: f32) -> [f32; 2] {
        let Some(bar) = &self.bar else { return [0.0; 2] };
        // Icon, blocks and two buttons.
        let around = PAD + kit::ICON + PAD + 2.0 * (PAD + BUTTON.x) + PAD;
        let places = places(&self.ctx.debug_painter(), &bar.app.license, (most - around).max(120.0), 0.0);
        let all = places.iter().fold(Rect::ZERO, |all, p| all.union(*p));
        // A bit more for each block, since text can come out wider in the bar than in the page.
        [around + all.width() + places.len() as f32, all.height() + 2.0 * PAD]
    }

    pub(super) fn bar_page(&mut self, ui: &mut Ui) {
        let Some(bar) = &self.bar else { return };
        let app = bar.app.clone();
        let full = ui.ctx().viewport_rect();
        ui.painter().rect_stroke(full, 0.0, egui::Stroke::new(1.0, kit::glass(0.28)), egui::StrokeKind::Inside);
        // It can be moved out of the way by whatever isn't a button.
        self.drag |= ui.interact(full, Id::unique("bar"), Sense::drag()).drag_started();
        let mid = full.center().y;
        kit::icon(ui, pos2(full.left() + PAD + kit::ICON / 2.0, mid), self.icons.get(&app.id), &app.name);

        let next = Rect::from_min_size(pos2(full.right() - PAD - BUTTON.x, mid - BUTTON.y / 2.0), BUTTON);
        let copy = kit::button(ui, next, ("Copy next", Look::Primary, true)).clicked();
        let back = kit::button(ui, next.translate(vec2(-PAD - BUTTON.x, 0.0)), ("Full window", Look::Glass, true)).clicked();

        let left = full.left() + PAD + kit::ICON + PAD;
        let places = places(ui.painter(), &app.license, next.left() - PAD - BUTTON.x - PAD - left, 0.0);
        let taken = self.taken.get(&app.license).cloned().unwrap_or_default();
        let clicked = show(ui, Id::unique("bar blocks"), pos2(left, full.top() + PAD), &places, &app.license, &taken);
        if back || ui.input(|i| i.key_pressed(Key::Escape)) {
            self.bar = None;
            ui.ctx().request_repaint();
        } else if copy || clicked.is_some() {
            self.copy_license(&app, clicked);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn splits_numbers_into_blocks() {
        assert_eq!(blocks("3627-73387-38383"), ["3627", "73387", "38383"]);
        assert_eq!(blocks(" AB12 CD34.EF56 -- 7 "), ["AB12", "CD34", "EF56", "7"]);
        assert_eq!((blocks("ABCD1234"), blocks("-")), (vec!["ABCD1234"], vec![]));
        let app = |license: &str, license_blocks: bool| book::App { license: license.into(), license_blocks, ..book::App::default() };
        assert!(in_blocks(&app("1-2", true)) && !in_blocks(&app("1-2", false)) && !in_blocks(&app("12", true)));
    }

    #[test]
    fn takes_one_after_another_and_starts_over() {
        let mut taken = Taken::default();
        assert_eq!([0; 3].map(|_| taken.take(3, None)), [0, 1, 2]);
        assert!(taken.copied.len() == 3 && taken.next == 0, "all of them, until the next copy");
        assert_eq!((taken.take(3, None), taken.copied.len(), taken.next), (0, 1, 1));
        // One that's clicked goes on from there.
        assert_eq!((taken.take(3, Some(2)), taken.next), (2, 0));
        assert_eq!((taken.take(3, None), taken.copied.len()), (0, 2));
        assert_eq!((taken.take(3, None), taken.copied.len()), (1, 3));
        assert_eq!((taken.take(3, Some(1)), taken.copied.len(), taken.next), (1, 1, 2));
    }
}
