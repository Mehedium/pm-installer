//! The page with the bookmarks every customer gets.

use super::{
    App, Area, Ask, EditBookmarks, View,
    kit::{self, DIM, Look, TEXT, body, line},
    pages::{PAD, Part, TOP, heading, plural, row, scroll},
};
use crate::{
    bookmarks::{self, Bookmark},
    trouble::Trouble,
};
use egui::{Align, Align2, Id, Key, Rect, Ui, pos2, vec2};
use std::{fs, path::Path};

/// One bookmark with the gap to the next.
const LINE: f32 = kit::FIELD_H + 8.0;

impl App {
    pub(super) fn bookmarks_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let names: Vec<&str> = self.book.bookmarks.iter().map(|b| b.name.as_str()).collect();
        let text = match &names[..] {
            [] => "None yet".to_owned(),
            _ if self.book.settings.no_bookmarks => "Turned off".to_owned(),
            [first @ .., last] if first.len() < 3 => first.iter().chain([last]).copied().collect::<Vec<_>>().join(", "),
            [a, b, c, rest @ ..] => format!("{a}, {b}, {c} and {} more", rest.len()),
            _ => unreachable!(),
        };
        if Part::new(ui, area, drop, "Bookmarks", &text, None, 0.0, 1).button(ui, "Edit", Look::Glass, true) {
            self.open_bookmarks();
        }
    }

    pub(super) fn open_bookmarks(&mut self) {
        // One that was left for another page still has what was typed.
        if !self.unsaved_bookmarks() {
            self.edit_bookmarks = Some(EditBookmarks { rows: self.book.bookmarks.clone(), on: !self.book.settings.no_bookmarks, fresh: None });
        }
        self.go(View::Bookmarks);
    }

    /// Adds what's in a file that a browser exported, except for what's there already.
    pub(super) fn import_bookmarks(&mut self, file: &Path) {
        let Some(edit) = &mut self.edit_bookmarks else { return };
        let found = match fs::read(file) {
            Ok(data) => bookmarks::read_file(&data),
            Err(e) => return self.complain(Trouble::io("Couldn't read that file", &e).path("File", file)),
        };
        if found.is_empty() {
            return self.complain(Trouble::new("There are no bookmarks in that file", "It isn't a file that a browser made from its bookmarks, or no website is in it.", "Open the bookmarks in a browser with Ctrl+Shift+O, export them to an HTML file and pick that.").path("File", file));
        }
        let have: Vec<Bookmark> = edit.rows.iter().filter_map(|b| b.tidy().ok().flatten()).collect();
        let fresh: Vec<Bookmark> = found.into_iter().filter(|b| !have.iter().any(|h| h.address == b.address && h.folder == b.folder)).collect();
        let n = fresh.len();
        edit.rows.retain(|b| *b != Bookmark::default());
        edit.rows.extend(fresh);
        self.say(if n == 0 { "They're all here already".to_owned() } else { format!("{} imported", plural(n, "bookmark")) });
    }

    /// Saves the list, and a file of it for browsers that only take it by hand.
    fn save_bookmarks(&mut self) -> bool {
        let Some(edit) = &self.edit_bookmarks else { return false };
        let rows: Result<Vec<Bookmark>, Trouble> = edit.rows.iter().filter_map(|b| b.tidy().transpose()).collect();
        let rows = match rows {
            Ok(rows) => rows,
            Err(why) => {
                self.complain(why);
                return false;
            }
        };
        if let Err(e) = bookmarks::save_file(&self.folders, &rows) {
            self.complain(Trouble::io("Couldn't save the bookmarks", &e).path("File", &self.folders.root.join(bookmarks::FILE)));
            return false;
        }
        let off = std::mem::replace(&mut self.book.settings.no_bookmarks, !edit.on);
        let was = std::mem::replace(&mut self.book.bookmarks, rows);
        let saved = self.save();
        if !saved {
            // They still have to be saved, so the page has to know that.
            (self.book.settings.no_bookmarks, self.book.bookmarks) = (off, was);
        }
        saved
    }

    pub(super) fn bookmarks_page(&mut self, ui: &mut Ui, area: Area) {
        let changed = self.unsaved_bookmarks();
        let Some(edit) = &mut self.edit_bookmarks else { return self.go(View::Maintenance) };
        let back = heading(ui, area, "Bookmarks");
        let (l, r) = (area.left, area.right);
        const ON: &str = "Add them to every browser that has none";
        let bar = Rect::from_min_max(pos2(l, TOP), pos2(r, TOP + 48.0));
        kit::tile(ui, bar, 0.0);
        line(ui, pos2(l + PAD, bar.center().y), Align2::LEFT_CENTER, ON, body(14.0), TEXT, r - l - 2.0 * PAD - 56.0);
        if kit::switch(ui, pos2(r - PAD, bar.center().y), ON, edit.on).clicked() {
            edit.on ^= true;
        }

        // Three columns and a cross at the end.
        let wide = r - l - 36.0 - 2.0 * 8.0;
        let parts = [0.3, 0.44, 0.26].map(|share: f32| (wide * share).floor());
        let lefts = [l, l + parts[0] + 8.0, l + parts[0] + parts[1] + 16.0];
        let top = bar.bottom() + 16.0;
        if edit.rows.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "No bookmarks yet", body(15.0), DIM, 400.0);
        } else {
            for (name, left) in ["Name", "Address", "Folder"].into_iter().zip(lefts) {
                kit::label(ui, pos2(left, top), name);
            }
        }
        let mut gone = None;
        scroll(ui, area, "bookmarks", top + 22.0, area.foot - 12.0, |ui| {
            for (i, bookmark) in edit.rows.iter_mut().enumerate() {
                let space = row(ui, area, LINE);
                let new = edit.fresh == Some(i);
                if new {
                    ui.scroll_to_rect(space, Some(Align::Center));
                } else if !ui.is_rect_visible(space) {
                    continue;
                }
                let fields = [(&mut bookmark.name, "name"), (&mut bookmark.address, "address"), (&mut bookmark.folder, "folder")];
                for (n, (value, id)) in fields.into_iter().enumerate() {
                    let rect = Rect::from_min_size(pos2(lefts[n], space.top()), vec2(parts[n], kit::FIELD_H));
                    let field = kit::field(ui, rect, &format!("bookmark-{id}-{i}"), value, "", body(14.0));
                    if new && n == 0 {
                        field.request_focus();
                    }
                }
                let cross = Rect::from_center_size(pos2(r - 14.0, space.top() + kit::FIELD_H / 2.0), vec2(28.0, 28.0));
                let (remove, h) = kit::touch(ui, Id::unique(("remove bookmark", i)), cross, "Remove", true);
                ui.painter().rect_filled(cross, 14.0, kit::glass(0.10 * h));
                kit::cross(ui.painter(), cross.center(), kit::mix(DIM, TEXT, h));
                if remove.clicked() {
                    gone = Some(i);
                }
            }
        });
        edit.fresh = None;
        if let Some(i) = gone {
            // The fields go by their place, so nothing may stay marked in the one that moves up.
            ui.memory_mut(|m| m.stop_text_input());
            edit.rows.remove(i);
        }
        let clicked = kit::spread(ui, l, r, area.foot, &[("Import", Look::Glass, true), ("Add", Look::Glass, true), ("Cancel", Look::Glass, true), ("Save", Look::Primary, changed)]);
        if clicked[0] {
            self.asks.push(Ask::Bookmarks);
        } else if clicked[1] {
            edit.rows.push(Bookmark::default());
            edit.fresh = Some(edit.rows.len() - 1);
        } else if clicked[3] {
            if self.save_bookmarks() {
                self.edit_bookmarks = None;
                self.go(View::Maintenance);
            }
        } else if back || clicked[2] || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.edit_bookmarks = None;
            self.go(View::Maintenance);
        }
    }
}
