//! The page behind "Add command": ready-made commands to tick, which then go on the list.

use super::{
    App, Area, View,
    kit::{self, DIM, Look},
    links::two_lines,
    pages::{PAD, TOP, grid, heading, plural, scroll},
};
use crate::{
    book::{self, Runs},
    starter::ReadyMade,
};
use egui::{Id, Key, Ui, pos2};

impl App {
    pub(super) fn open_more_commands(&mut self) {
        self.wanted.clear();
        if self.more_commands().is_empty() {
            return self.open_command(book::Command::default(), true);
        }
        self.go(View::MoreCommands);
    }

    /// What to know before running a ready-made one, if there's anything.
    fn about<'a>(&self, one: &'a ReadyMade) -> &'a str {
        if one.runs == Runs::Clock && !self.book.settings.no_time_zone { "Sets the Dhaka time zone too" } else { &one.about }
    }

    /// The same for a command on the list. Nothing, once someone has rewritten it.
    pub(super) fn about_command(&self, command: &book::Command) -> &str {
        self.made.iter().find(|r| r.does(command)).map_or("", |r| self.about(r))
    }

    /// The ones that aren't on the list yet.
    fn more_commands(&self) -> Vec<ReadyMade> {
        self.made.iter().filter(|r| !self.book.commands.iter().any(|c| r.is(c))).cloned().collect()
    }

    pub(super) fn more_commands_page(&mut self, ui: &mut Ui, area: Area) {
        let left = self.more_commands();
        let opened = self.opened;
        let back = heading(ui, area, "Add command") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
        let mut turned = None;
        scroll(ui, area, "more commands", TOP, area.foot - 12.0, |ui| {
            grid(ui, area, left.len(), 60.0, opened, |ui, i, rect| {
                let name = &left[i].name;
                let id = Id::unique(("ready-made", name));
                let (r, h) = kit::touch(ui, id, rect, name, true);
                kit::tile(ui, rect, h);
                let right = rect.right() - PAD;
                kit::checkbox(ui, id, pos2(right - 10.0, rect.center().y), self.wanted.contains(name));
                two_lines(ui, rect, rect.left() + PAD, right - 32.0, name, self.about(&left[i]), DIM);
                if r.clicked() {
                    turned = Some(name.clone());
                }
            });
        });
        let picked = left.iter().filter(|r| self.wanted.contains(&r.name)).count();
        let add = if picked == 0 { "Add".to_owned() } else { format!("Add {}", plural(picked, "command")) };
        let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Add by hand", Look::Glass, true), (&add, Look::Primary, picked > 0)]);
        if let Some(name) = turned {
            if !self.wanted.remove(&name) {
                self.wanted.insert(name);
            }
        } else if clicked[1] {
            self.add_commands(left);
        } else if clicked[0] {
            self.open_command(book::Command::default(), true);
        } else if back {
            self.go(View::Commands);
        }
    }

    /// Puts what's ticked on the list.
    fn add_commands(&mut self, from: Vec<ReadyMade>) {
        let mut names = Vec::new();
        for one in from.into_iter().filter(|r| self.wanted.contains(&r.name)) {
            let id = book::new_id(&one.name, self.book.commands.iter().map(|c| c.id.as_str()));
            names.push(one.name.clone());
            self.book.commands.push(one.command(id));
        }
        self.wanted.clear();
        if self.save() {
            self.say(if let [one] = &names[..] { format!("{one} added") } else { format!("{} added", plural(names.len(), "command")) });
        }
        self.go(View::Commands);
    }
}
