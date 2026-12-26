//! The shop's own pages: its details with the websites it puts on the desktop, and the wallpapers.
//! A password can keep both closed, and the switches that belong to them.

use super::{
    App, Area, Ask, Dialog, EditShop, EditWalls, LOGO, Msg, View,
    kit::{self, DIM, Look, TEXT, body, line},
    pages::{BLOCK, LAST, PAD, Part, TOP, grid, heading, plural, row, scroll, small},
};
use crate::{
    book::new_id,
    pictures::{self, Fit},
    shop::{self, Card, Places, Shop},
    sites::{self, Site, Website},
    trouble::Trouble,
    walls::{self, Pair},
};
use egui::{Align, Align2, Color32, Id, Key, Rect, Ui, pos2, vec2};
use std::{fs, path::PathBuf};

/// One website with the gap to the next.
const LINE: f32 = kit::FIELD_H + 8.0;
/// The heading above them.
const ABOVE: f32 = kit::SMALL_H + 10.0;

/// What needs the password.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Behind {
    Shop,
    ShopSwitch,
    Walls,
    WallsSwitch,
}

/// A website on the edit page.
#[derive(Default)]
pub(super) struct SiteRow {
    pub site: Website,
    /// An icon that isn't on the drive yet.
    ico: Option<Vec<u8>>,
    /// The address an icon was looked for at. It has one on the drive if that's the saved one.
    asked: String,
}

#[cfg(feature = "dev")]
impl SiteRow {
    /// One whose icon has been looked for.
    pub fn known(site: &Website) -> SiteRow {
        SiteRow { site: site.clone(), ico: None, asked: site.address.clone() }
    }
}

fn site_key(address: &str) -> String {
    format!("?site {address}")
}

/// Nobody gets to see these pages without the password, if there's one.
impl App {
    pub(super) fn locked(&self) -> bool {
        !self.unlocked && !self.book.settings.password.is_empty()
    }

    /// Opens or switches something, or asks for the password first.
    pub(super) fn enter(&mut self, what: Behind) {
        if self.locked() {
            self.dialog = Some(Dialog::Password { typed: String::new(), wrong: false, then: what });
            return;
        }
        match what {
            Behind::Shop => self.open_shop(),
            Behind::Walls => self.open_walls(),
            Behind::ShopSwitch => {
                self.book.shop.paused ^= true;
                self.save();
            }
            Behind::WallsSwitch => {
                self.book.settings.wallpapers ^= true;
                self.save();
            }
        }
    }
}

// ───────────────────────────────────────────────────────────── the shop's details

impl App {
    pub(super) fn shop_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let (shop, sites) = (&self.book.shop, self.book.websites.len());
        let mut known: Vec<String> = [&shop.name, &shop.phone, &shop.website].into_iter().filter(|t| !t.is_empty()).cloned().collect();
        if sites > 0 {
            known.push(plural(sites, "desktop website"));
        }
        let empty = shop.is_empty() && sites == 0;
        let text = if empty { "Not filled in".to_owned() } else { known.join(", ") };
        let mut part = Part::new(ui, area, drop, "Shop details", &text, None, Part::room(!empty as usize), 1);
        if part.button(ui, if empty { "Fill in" } else { "Edit" }, Look::Glass, true) {
            self.enter(Behind::Shop);
        }
        if !empty && part.switch(ui, "Leave them on each PC after an install", !self.book.shop.paused) {
            self.enter(Behind::ShopSwitch);
        }
    }

    pub(super) fn open_shop(&mut self) {
        // One that was left for another page still has what was typed.
        if self.unsaved_shop() {
            return self.go(View::EditShop);
        }
        let logo = shop::logo_file(&self.folders);
        self.icons.remove(LOGO);
        let mut wanted = Vec::new();
        if logo.exists() {
            wanted.push((LOGO.to_owned(), logo));
        } else {
            self.icons.insert(LOGO.into(), None);
        }
        let sites = self.book.websites.iter().map(|site| {
            let ico = site.ico(&self.folders);
            let has = ico.exists();
            if has {
                wanted.push((site_key(&site.address), ico));
            }
            SiteRow { site: site.clone(), ico: None, asked: if has { site.address.clone() } else { String::new() } }
        });
        self.edit_shop = Some(EditShop { shop: self.book.shop.clone(), sites: sites.collect(), password: self.book.settings.password.clone(), here: Places::here().used(), ..EditShop::default() });
        self.read_icons(wanted);
        self.go(View::EditShop);
    }

    pub(super) fn unsaved_shop(&self) -> bool {
        let Some(edit) = &self.edit_shop else { return false };
        // The switch for all of it isn't on that page. A row nobody has typed in yet is nothing to save.
        let shop = Shop { paused: self.book.shop.paused, ..edit.shop.clone() } != self.book.shop;
        let sites = !edit.sites.iter().map(|r| &r.site).filter(|s| !s.blank()).eq(&self.book.websites);
        edit.logo.is_some() || shop || sites || edit.password.trim() != self.book.settings.password
    }

    /// The websites as they were typed, each with its icon if that isn't on the drive yet.
    fn typed_sites(&mut self) -> Option<Vec<(Website, Option<Vec<u8>>)>> {
        let edit = self.edit_shop.as_ref()?;
        let all: Result<Vec<_>, Trouble> = edit.sites.iter().filter_map(|r| r.site.tidy().transpose().map(|site| site.map(|site| (site, r.ico.clone())))).collect();
        match all {
            Ok(mut all) => {
                for i in 0..all.len() {
                    if all[i].0.id.is_empty() {
                        let id = new_id(&all[i].0.name, self.book.websites.iter().chain(all.iter().map(|(s, _)| s)).map(|s| s.id.as_str()));
                        all[i].0.id = id;
                    }
                }
                Some(all)
            }
            Err(why) => {
                self.complain(why);
                None
            }
        }
    }

    /// Saves what was typed. False if the drive refused, or if something has to be corrected.
    pub(super) fn save_shop(&mut self) -> bool {
        let Some(sites) = self.typed_sites() else { return false };
        let Some(edit) = &mut self.edit_shop else { return false };
        if let Some(Err(why)) = edit.logo.as_ref().map(|logo| logo.save(&self.folders)) {
            self.complain(why);
            return false;
        }
        for (site, ico) in &sites {
            let moved = self.book.websites.iter().any(|was| was.id == site.id && was.address != site.address);
            let result = match ico {
                Some(ico) => site.keep(ico, &self.folders),
                // Another site's icon would be worse than none.
                None if moved => fs::remove_file(site.ico(&self.folders)).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) }),
                None => Ok(()),
            };
            if let Err(e) = result {
                self.complain(Trouble::io("Couldn't save the icon of a website", &e).path("File", &site.ico(&self.folders)));
                return false;
            }
        }
        let shop = Shop { paused: self.book.shop.paused, ..edit.shop.clone().trimmed() };
        let password = edit.password.trim().to_owned();
        let was = (self.book.shop.clone(), self.book.websites.clone(), self.book.settings.password.clone());
        (self.book.shop, self.book.websites, self.book.settings.password) = (shop, sites.into_iter().map(|(site, _)| site).collect(), password);
        if !self.save() {
            // It still has to be saved, so the page has to know that.
            (self.book.shop, self.book.websites, self.book.settings.password) = was;
            return false;
        }
        // Whoever sets a password knows it.
        self.unlocked = true;
        sites::tidy(&self.book.websites, &self.folders);
        true
    }

    /// Puts what's typed on this very PC and shows the card, or takes everything away again.
    fn try_shop(&mut self, put: bool) {
        let Some(sites) = self.typed_sites() else { return };
        let Some(edit) = &mut self.edit_shop else { return };
        edit.busy = true;
        let card = (!edit.shop.is_empty()).then(|| Card::new(&edit.shop, &self.folders).with(edit.logo.clone()));
        let sites: Vec<Site> = sites.into_iter().map(|(site, ico)| Site { ico: ico.or_else(|| Site::load(&site, &self.folders).ico), website: site }).collect();
        self.spawn(move |send| {
            let places = Places::here();
            let leave = || {
                card.as_ref().map_or(Ok(()), |card| card.put(&places))?;
                sites::leave(&sites, &places)
            };
            let result = if put { leave() } else { places.clear() };
            if put && card.is_some() && result.is_ok() {
                // Explorer opens it without this app's administrator rights.
                #[cfg(not(test))]
                let _ = std::process::Command::new("explorer.exe").arg(places.card()).spawn();
            }
            send(Msg::Placed(result.map(|()| put)));
        });
    }

    /// Looks for the icons of new addresses, but not while one is still being typed.
    fn fetch_site_icons(&mut self, typing: Option<usize>) {
        let Some(edit) = &mut self.edit_shop else { return };
        let mut wanted = Vec::new();
        for (_, row) in edit.sites.iter_mut().enumerate().filter(|(i, _)| Some(*i) != typing) {
            let Ok(Some(site)) = row.site.tidy() else { continue };
            if site.address != row.asked {
                (row.ico, row.asked) = (None, site.address.clone());
                wanted.push(site.address);
            }
        }
        let (side, work) = (self.icon_side, self.folders.work.clone());
        for address in wanted {
            self.icons.remove(&site_key(&address));
            let work = work.clone();
            self.spawn(move |send| {
                let found = sites::icon(&address, &work).and_then(|ico| Some((sites::picture(&ico, side, &work)?, ico)));
                send(Msg::SiteIcon(address, found));
            });
        }
    }

    /// Keeps an icon for the row it's for, or on the drive if that was saved in the meantime.
    pub(super) fn site_icon(&mut self, address: String, found: Option<(egui::ColorImage, Vec<u8>)>) {
        let (picture, ico) = found.unzip();
        let picture = picture.map(|p| self.ctx.load_texture("site", p, egui::TextureOptions::LINEAR));
        self.icons.insert(site_key(&address), picture);
        let Some(ico) = ico else { return };
        for site in self.book.websites.iter().filter(|s| s.address == address && !s.ico(&self.folders).exists() && !self.syncing()) {
            let _ = site.keep(&ico, &self.folders);
        }
        for row in self.edit_shop.iter_mut().flat_map(|e| &mut e.sites).filter(|r| r.asked == address) {
            row.ico = Some(ico.clone());
        }
    }

    pub(super) fn edit_shop_page(&mut self, ui: &mut Ui, area: Area) {
        let changed = self.unsaved_shop();
        let Some(edit) = &mut self.edit_shop else { return self.go(View::Maintenance) };
        let back = heading(ui, area, "Shop details");
        let opened = self.opened;
        let (l, r) = (area.left, area.right);
        let half = (r - l - 20.0) / 2.0;
        let (icons, picture) = (&self.icons, self.icons.get(LOGO));
        let (mut pick, mut add, mut gone, mut typing) = (false, false, None, None);
        scroll(ui, area, "edit-shop", TOP, area.foot - 12.0, |ui| {
            ui.scope(|ui| {
                let drop = kit::arrive(ui, opened, 0);
                let space = row(ui, area, 84.0 + 3.0 * BLOCK).translate(vec2(0.0, drop));
                kit::tile(ui, Rect::from_min_size(space.min, vec2(space.width(), 64.0)), 0.0);
                let mid = space.top() + 32.0;
                // One that isn't read yet counts too.
                let have = !matches!(picture, Some(None));
                let b = small(ui, pos2(r - PAD, mid), if have { "Replace" } else { "Choose file" }, Look::Glass, !edit.busy);
                pick = b.clicked();
                if have {
                    kit::icon(ui, pos2(l + PAD + 16.0, mid), picture, "");
                }
                let x = l + PAD + if have { 46.0 } else { 0.0 };
                line(ui, pos2(x, mid), Align2::LEFT_CENTER, if have { "Logo" } else { "No logo chosen" }, body(15.0), if have { TEXT } else { DIM }, b.rect.left() - x - 16.0);

                let shop = &mut edit.shop;
                let fields = [("Name", &mut shop.name), ("Phone", &mut shop.phone), ("Website", &mut shop.website), ("Email", &mut shop.email), ("Address", &mut shop.address), ("Opening hours", &mut shop.hours)];
                for (i, (name, value)) in fields.into_iter().enumerate() {
                    let left = if i % 2 == 0 { l } else { r - half };
                    let y = space.top() + 84.0 + BLOCK * (i / 2) as f32;
                    kit::label(ui, pos2(left, y), name);
                    kit::field(ui, Rect::from_min_size(pos2(left, y + 22.0), vec2(half, kit::FIELD_H)), name, value, "", body(15.0));
                }
            });
            ui.scope(|ui| {
                let drop = kit::arrive(ui, opened, 2);
                let top = row(ui, area, ABOVE).translate(vec2(0.0, drop));
                let mid = top.top() + kit::SMALL_H / 2.0;
                line(ui, pos2(l, mid), Align2::LEFT_CENTER, "Websites on the desktop", body(14.0), DIM, r - l - 130.0);
                add = small(ui, pos2(r, mid), "Add", Look::Glass, true).clicked();
                // An icon, two columns, and a cross at the end.
                let from = l + kit::ICON + 10.0;
                let wide = r - from - 36.0 - 8.0;
                let parts = [0.4, 0.6].map(|share: f32| (wide * share).floor());
                for (i, SiteRow { site, asked, .. }) in edit.sites.iter_mut().enumerate() {
                    let space = row(ui, area, LINE).translate(vec2(0.0, drop));
                    let new = edit.fresh == Some(i);
                    if new {
                        ui.scroll_to_rect(space, Some(Align::Center));
                    }
                    let mid = space.top() + kit::FIELD_H / 2.0;
                    let known = if asked.is_empty() { Some(&None) } else { icons.get(&site_key(asked)) };
                    kit::icon(ui, pos2(l + kit::ICON / 2.0, mid), known, &site.name);
                    for (n, (value, name)) in [(&mut site.name, "Name"), (&mut site.address, "Address")].into_iter().enumerate() {
                        let left = from + n as f32 * (parts[0] + 8.0);
                        let field = kit::field(ui, Rect::from_min_size(pos2(left, space.top()), vec2(parts[n], kit::FIELD_H)), &format!("site-{name}-{i}"), value, name, body(14.0));
                        if new && n == 0 {
                            field.request_focus();
                        }
                        if n == 1 && field.has_focus() {
                            typing = Some(i);
                        }
                    }
                    if remove(ui, pos2(r - 14.0, mid), ("remove site", i)) {
                        gone = Some(i);
                    }
                }
                let space = row(ui, area, 10.0 + BLOCK - LAST).translate(vec2(0.0, drop + 10.0));
                kit::label(ui, space.min, "Password to open this page and the wallpapers");
                kit::field(ui, Rect::from_min_size(space.min + vec2(0.0, 22.0), vec2(half, kit::FIELD_H)), "password", &mut edit.password, "None", body(15.0));
            });
        });
        edit.fresh = None;
        if add {
            edit.sites.push(SiteRow::default());
            edit.fresh = Some(edit.sites.len() - 1);
        } else if let Some(i) = gone {
            // The fields go by their place, so nothing may stay marked in the one that moves up.
            ui.memory_mut(|m| m.stop_text_input());
            edit.sites.remove(i);
        }
        let ready = !edit.shop.nameless() && !edit.busy;
        let some = !edit.shop.is_empty() || edit.sites.iter().any(|r| !r.site.blank());
        let here = edit.here;
        let clicked = kit::spread(ui, l, r, area.foot, &[(if here { "Remove from this PC" } else { "Try on this PC" }, Look::Glass, if here { !edit.busy } else { ready && some }), ("Cancel", Look::Glass, true), ("Save", Look::Primary, ready && changed)]);
        if pick {
            self.asks.push(Ask::Logo);
        }
        self.fetch_site_icons(typing);
        if clicked[2] {
            if self.save_shop() {
                self.edit_shop = None;
                self.go(View::Maintenance);
            }
        } else if clicked[0] {
            if !(self.busy() && self.wait()) {
                self.try_shop(!here);
            }
        } else if back || clicked[1] || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            self.edit_shop = None;
            self.go(View::Maintenance);
        }
    }
}

/// A round cross. True when it's clicked.
pub(super) fn remove(ui: &Ui, centre: egui::Pos2, id: (&str, usize)) -> bool {
    let cross = Rect::from_center_size(centre, vec2(28.0, 28.0));
    let (r, h) = kit::touch(ui, Id::unique(id), cross, "Remove", true);
    ui.painter().rect_filled(cross, 14.0, kit::glass(0.10 * h));
    kit::cross(ui.painter(), cross.center(), kit::mix(DIM, TEXT, h));
    r.clicked()
}

// ───────────────────────────────────────────────────────────── what's put right about Windows

impl App {
    pub(super) fn windows_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let mut part = Part::new(ui, area, drop, "Windows setup", "On each PC after an install", None, Part::room(2), 0);
        if part.switch(ui, "Set the time zone to Dhaka and check the clock", !self.book.settings.no_time_zone) {
            self.book.settings.no_time_zone ^= true;
            self.save();
        }
        if part.switch(ui, "Show This PC and Recycle Bin on the desktop", !self.book.settings.no_desktop_icons) {
            self.book.settings.no_desktop_icons ^= true;
            self.save();
        }
    }
}

// ───────────────────────────────────────────────────────────── wallpapers

impl App {
    pub(super) fn walls_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
        let n = self.book.wallpapers.len();
        let mut part = Part::new(ui, area, drop, "Wallpapers", &if n == 0 { "None yet".to_owned() } else { plural(n, "pair") }, None, Part::room((n > 0) as usize), 1);
        if part.button(ui, "Edit", Look::Glass, true) {
            self.enter(Behind::Walls);
        }
        if n > 0 && part.switch(ui, "Give each PC one after an install", self.book.settings.wallpapers) {
            self.enter(Behind::WallsSwitch);
        }
    }

    pub(super) fn open_walls(&mut self) {
        // One that was left for another page still has what was picked.
        if !self.unsaved_walls() && !self.edit_walls.as_ref().is_some_and(|e| e.busy) {
            let pairs: Vec<Pair> = self.book.wallpapers.iter().map(|w| w.pair(&self.folders)).collect();
            let files = pairs.iter().flat_map(|p| p.pictures.iter().flatten().cloned()).collect();
            self.edit_walls = Some(EditWalls { pairs, ..EditWalls::default() });
            self.read_thumbs(files);
        }
        self.go(View::Wallpapers);
    }

    pub(super) fn unsaved_walls(&self) -> bool {
        self.edit_walls.as_ref().is_some_and(|e| !e.pairs.iter().filter(|p| !p.blank()).cloned().eq(self.book.wallpapers.iter().map(|w| w.pair(&self.folders))))
    }

    fn read_thumbs(&self, files: Vec<PathBuf>) {
        // Large enough for the widest tile there is.
        let side = |points: f32| (points * self.ctx.native_pixels_per_point().unwrap_or(1.0)).round() as usize;
        let size = [side(208.0), side(117.0)];
        self.spawn(move |send| {
            for file in files {
                let picture = pictures::read(&file, size, Fit::Cover);
                send(Msg::Thumb(file, picture));
            }
        });
    }

    pub(super) fn wall_picked(&mut self, pair: usize, place: usize, file: PathBuf) {
        let Some(slot) = self.edit_walls.as_mut().and_then(|e| e.pairs.get_mut(pair)).map(|p| &mut p.pictures[place]) else { return };
        *slot = Some(file.clone());
        self.read_thumbs(vec![file]);
    }

    pub(super) fn thumb_read(&mut self, file: PathBuf, picture: Option<egui::ColorImage>) {
        let Some(edit) = &mut self.edit_walls else { return };
        let ours = file.starts_with(&self.folders.root);
        if picture.is_none() && !ours {
            for slot in edit.pairs.iter_mut().flat_map(|p| &mut p.pictures).filter(|p| p.as_ref() == Some(&file)) {
                *slot = None;
            }
            return self.complain(shop::unusable(&file));
        }
        let picture = picture.map(|p| self.ctx.load_texture("wallpaper", p, egui::TextureOptions::LINEAR));
        edit.thumbs.insert(file, picture);
    }

    fn save_walls(&mut self) {
        let Some(edit) = &mut self.edit_walls else { return };
        edit.busy = true;
        let (pairs, had, folders) = (edit.pairs.clone(), self.book.wallpapers.clone(), self.folders.clone());
        self.spawn(move |send| send(Msg::Walls(walls::keep(&pairs, &had, &folders))));
    }

    /// The pictures are on the drive, so the list can follow.
    pub(super) fn walls_kept(&mut self, result: Result<Vec<walls::Wallpaper>, Trouble>) {
        if let Some(edit) = &mut self.edit_walls {
            edit.busy = false;
        }
        match result {
            Err(why) => self.complain(why),
            Ok(new) => {
                let was = std::mem::replace(&mut self.book.wallpapers, new);
                if self.save() {
                    self.edit_walls = None;
                    if self.view == View::Wallpapers {
                        self.go(View::Maintenance);
                    }
                } else {
                    self.book.wallpapers = was;
                }
            }
        }
        let (list, folders) = (self.book.wallpapers.clone(), self.folders.clone());
        self.spawn(move |_| walls::tidy(&list, &folders));
    }

    pub(super) fn walls_page(&mut self, ui: &mut Ui, area: Area) {
        const IN: f32 = 12.0;
        const FOOT: f32 = 34.0;
        let changed = self.unsaved_walls();
        let Some(edit) = &mut self.edit_walls else { return self.go(View::Maintenance) };
        let back = heading(ui, area, "Wallpapers");
        let (mut pick, mut gone) = (None, None);
        if edit.pairs.is_empty() {
            line(ui, area.full.center(), Align2::CENTER_CENTER, "No wallpapers yet", body(15.0), DIM, 400.0);
        }
        // The pictures are as high as the width of a tile makes them.
        let whole = area.right - area.left;
        let columns = (((whole + 10.0) / 310.0) as usize).max(1) as f32;
        let wide = (((whole - 10.0 * (columns - 1.0)) / columns - 2.0 * IN - 8.0) / 2.0).floor();
        let high = (wide * 9.0 / 16.0).floor();
        let (pairs, thumbs, busy) = (&edit.pairs, &edit.thumbs, edit.busy);
        let opened = self.opened;
        scroll(ui, area, "wallpapers", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, pairs.len(), IN + high + FOOT, opened, |ui, i, rect| {
                kit::tile(ui, rect, 0.0);
                for (place, file) in pairs[i].pictures.iter().enumerate() {
                    let at = Rect::from_min_size(rect.min + vec2(IN + place as f32 * (wide + 8.0), IN), vec2(wide, high));
                    let name = walls::PLACES[place];
                    let (r, h) = kit::touch(ui, Id::unique(("picture", i, place)), at, name, !busy);
                    ui.painter().rect_filled(at, 8.0, kit::glass(0.06 + 0.06 * h));
                    let thumb = file.as_ref().and_then(|f| thumbs.get(f));
                    if let Some(Some(t)) = thumb {
                        ui.painter().add(egui::epaint::RectShape::filled(at, 8.0, Color32::WHITE).with_texture(t.id(), Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0))));
                        ui.painter().rect_filled(at, 8.0, Color32::from_black_alpha((130.0 * h) as u8));
                    }
                    let (said, show) = match (file, thumb) {
                        (None, _) => ("Choose", 1.0),
                        (_, None) => ("", 0.0),
                        (_, Some(None)) => ("Missing", 1.0),
                        _ => ("Replace", h),
                    };
                    line(ui, at.center(), Align2::CENTER_CENTER, said, body(13.0), TEXT.gamma_multiply(show), wide - 8.0);
                    line(ui, pos2(at.left(), at.bottom() + FOOT / 2.0), Align2::LEFT_CENTER, name, body(13.0), DIM, wide - if place == 1 { 30.0 } else { 0.0 });
                    if r.clicked() {
                        pick = Some((i, place));
                    }
                }
                if !busy && remove(ui, pos2(rect.right() - IN - 6.0, rect.bottom() - FOOT / 2.0), ("remove pair", i)) {
                    gone = Some(i);
                }
            });
        });
        if let Some(i) = gone {
            edit.pairs.remove(i);
        }
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Add", Look::Glass, !busy), ("Cancel", Look::Glass, !busy), (if busy { "Saving" } else { "Save" }, Look::Primary, changed && !busy)]);
        if clicked[0] {
            edit.pairs.push(Pair::default());
        }
        if let Some((i, place)) = pick {
            self.asks.push(Ask::Wallpaper(i, place));
        }
        if clicked[2] {
            self.save_walls();
        } else if back || clicked[1] || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape))) {
            // What's being copied goes on, and closes the page itself.
            if !busy {
                self.edit_walls = None;
            }
            self.go(View::Maintenance);
        }
    }
}
