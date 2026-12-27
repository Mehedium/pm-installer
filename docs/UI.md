# How the UI is made

Everything needed to change a screen or add one that looks like it was always there. What each screen has to do is in [REQUIREMENTS.md](REQUIREMENTS.md), and how the code hangs together is in [CODE.md](CODE.md).

1. [Rules](#rules)
2. [Which control for what](#which-control-for-what)
3. [Colours, sizes and fonts](#colours-sizes-and-fonts)
4. [Layout](#layout)
5. [Buttons](#buttons)
6. [Other controls](#other-controls)
7. [Lists and tiles](#lists-and-tiles)
8. [Cards in Maintenance](#cards-in-maintenance)
9. [Progress and waiting](#progress-and-waiting)
10. [Errors](#errors)
11. [Questions](#questions)
12. [Toasts](#toasts)
13. [A new page](#a-new-page)
14. [A page to edit something](#a-page-to-edit-something)
15. [Something that takes long](#something-that-takes-long)
16. [Movement](#movement)
17. [Icons](#icons)
18. [Words](#words)
19. [What goes wrong easily](#what-goes-wrong-easily)
20. [Before it's done](#before-its-done)

The names in brackets, such as (`25-error-dialog`), are pictures of the thing. [Make them](CODE.md#pictures-of-every-screen) with one command and look before you build something like it.

## Rules

The user decided these. They count more than taste.

**Look**

- One dark theme on every screen. There's no light one, and no white panels.
- The still halftone artwork lies behind the whole window and never moves.
- Content uses the full width of the window. Nothing leans to the left with empty space beside it.
- Cards are plain surfaces: no coloured edge, no tinted corner or header.
- Every colour, size and font comes from `src/ui/kit.rs`. Use a control that's there. Only add one to `kit.rs` when none fits, never inside a page.

**Buttons**

- In one row they all have the same width, spread from edge to edge.
- The affirmative one is always on the right. Cancel is directly left of it. Delete is at the far left.
- A page that isn't in the menu has the round arrow at its top left, and Escape does the same. There's no Back button.

**What's on a screen**

- Nothing is said twice on one screen. A heading and a chip below it, a title and a status line, two blocks with the same number: one of them goes.
- A title stands alone. No line below it explains the page, and an empty list only says that it's empty.
- Text has to tell something: a date, a size, a reason, a warning. If the layout already makes it obvious, drop it.
- No giant numbers, no small capitals above headings, no decorative tags, no footers.
- Labels are muted and in sentence case.
- Filters and choices fit in one slim row.
- Statistics don't belong on a page where someone does something.
- No invented percentages. A share is only shown when it's known.

## Which control for what

| You need | Use | Section |
|---|---|---|
| The buttons at the bottom of a page | `kit::spread` | [Buttons](#buttons) |
| A button in a card or a row of a run | `Part::button`, `pages::small` | [Buttons](#buttons) |
| A small action in a tile, such as Edit or Details | `kit::link` | [Buttons](#buttons) |
| To take a row away | `shop::remove` | [Buttons](#buttons) |
| On or off, right away | `kit::switch` | [Other controls](#other-controls) |
| To tick several of a list | `kit::checkbox` in a tile | [Lists and tiles](#lists-and-tiles) |
| One of two or three | `kit::choice` | [Other controls](#other-controls) |
| Any of a few short names | `kit::chip` | [Other controls](#other-controls) |
| One line of typing | `kit::field` | [Other controls](#other-controls) |
| A script, or long text to read | `kit::text_box` | [Other controls](#other-controls) |
| A list of things | `pages::scroll` with `pages::grid` | [Lists and tiles](#lists-and-tiles) |
| A setting with its state | `Part`, a card in Maintenance | [Cards](#cards-in-maintenance) |
| To say something worked, or what to wait for | `self.say` | [Toasts](#toasts) |
| To say something failed | `self.complain` with a `Trouble` | [Errors](#errors) |
| To ask before something can't be undone | a `Dialog` | [Questions](#questions) |
| Something goes on that has the bottom of the page | `kit::bar` | [Progress](#progress-and-waiting) |
| Busy, in a row or a tile | `kit::wave`, or `kit::dots` when the share is known | [Progress](#progress-and-waiting) |
| Something waits for the user on another page | `kit::notice` | [Progress](#progress-and-waiting) |

## Colours, sizes and fonts

All from `kit.rs`:

| Colour | Value | For |
|---|---|---|
| `TEXT` | `#E8F6FC` | names, titles, what someone has to read |
| `DIM` | `#8CA2B2` | second lines, labels, empty lists, body of a question |
| `FAINT` | `#687A88` | hints in fields, what's disabled or not its turn yet |
| `ACCENT` | `#47C6FF` | switched on, ticked, focus, progress |
| `ON_ACCENT` | `#08090C` | ink on top of `ACCENT` |
| `DANGER` | `#FF867C` | what went wrong. Text and marks, not surfaces |
| `CAUTION` | `#FFCB70` | the middle zone of the health bars, and a test that ended with Caution |

- `glass(a)` is white at the opacity `a`. A quiet fill under a glyph is `glass(0.10)`, a hovered row `glass(0.07 * h)`.
- `mix(a, b, t)` blends two colours. Use it for hovers: `mix(DIM, TEXT, h)`.
- `SURFACE` and `GROUND` are private. You get them through `tile`, `floating`, the fields and the buttons.

| Size | Points | What |
|---|---|---|
| `kit::PILL_H` | 40 | buttons at the bottom of a page or a question |
| `kit::SMALL_H` | 32 | buttons in a card or a row |
| `kit::CHIP_H` | 32 | chips |
| `kit::FIELD_H` | 40 | fields |
| `kit::TABS_H` | 44 | the menu |
| `kit::ICON` | 32 | icons |
| `kit::GAP` | 10 | between tiles and between buttons |

Corners: tile 12, field and text box 10, icon 8, checkbox 6, question 26, toast 20. Buttons and chips are half their height.

| Font | For |
|---|---|
| `kit::title()`, semi 24 | the title of a page |
| `semi(18.0)` | the title of a question |
| `semi(15.0)` | the title of a card |
| `semi(14.0)` | buttons, and headings between tiles, which are `DIM` |
| `semi(13.0)` | small buttons, chips, links |
| `body(15.0)` | names in tiles and rows, typed text, empty lists |
| `body(14.0)` | text on a page, in a question or a card |
| `body(13.0)` | the second line of a tile or row, labels |
| `mono(13.0)` | scripts, output, paths, the details of an error, license numbers |

`semi` and `body` are Inter with Segoe UI for letters it lacks, `mono` is Consolas. Nothing is smaller than 12.

**Writing text on the screen.** There are no egui labels in here. Text goes to a place:

```rust
// One line, cut with "…" when it's wider than the last number. Returns where it landed.
let name = line(ui, pos2(x, mid), Align2::LEFT_CENTER, "7-Zip", body(15.0), TEXT, width);
// At most two lines.
kit::lines(ui, at, Align2::LEFT_CENTER, text, body(13.0), DIM, width, 2);
// As many as it needs. Returns its height. `kit::height` tells it beforehand.
let tall = kit::words(ui, at, text, body(13.0), DIM, width);
// The muted name above a field.
kit::label(ui, pos2(left, top), "Name");
```

Always pass the real width that's free. That's what keeps a long name from running into a button.

## Layout

Everything is counted in points. The window opens with 1000 x 680. Every page needs 760 x 560, and a smaller window shows all of it smaller by itself (`src/screen.rs`), so no page has to care about less than that.

A page gets an `Area`:

```
┌ full ───────────────────────────────────────────┐
│  (←)            Title or menu                   │  HEAD = 50, its middle
│                                                 │
│  left = 28                    right = full - 28 │  TOP = 92, content starts
│  ┌ scroll(TOP .. foot - 12) ─────────────────┐  │
│  │ tiles, cards, fields                      │  │
│  └───────────────────────────────────────────┘  │
│  [ Delete ]        [ Cancel ]        [ Save ]   │  foot, top of the buttons
└─────────────────────────────────────────────────┘
```

- `area.foot` moves up by itself while the line for background work is shown below the buttons. Always count from it, never from the bottom of the window.
- Without buttons at the bottom, scroll down to `area.foot + kit::PILL_H`.
- The middle of the row at the bottom is `area.foot + kit::PILL_H / 2.0`. A short text can go there, `Align2::CENTER_CENTER`, `DIM`, no wider than `area.right - area.left - 440.0`.

From `src/ui/pages.rs`:

| | |
|---|---|
| `scroll(ui, area, "name", top, bottom, \|ui\| …)` | A scrolling area with the bar in the margin. Page Up, Page Down, Home and End work. The name keeps the place, so it has to be unique |
| `row(ui, area, height)` | The next strip inside a scrolling area, as wide as the page |
| `grid(ui, area, count, tall, opened, \|ui, i, rect\| …)` | Tiles in as many columns as fit: three usually, two in a small window |
| `heading(ui, area, "Title")` | The title in the middle and the round arrow. True when the arrow was pressed |
| `PAD` 16 | Inside a tile |
| `BLOCK` 80 | A label (22), its field (40) and the space to the next |
| `LAST` 18 | That space, to take off after the last field |

**Forms have two columns:**

```rust
let (l, r) = (area.left, area.right);
let half = (r - l - 20.0) / 2.0;
kit::label(ui, pos2(l, TOP), "Name");
kit::field(ui, Rect::from_min_size(pos2(l, TOP + 22.0), vec2(half, kit::FIELD_H)), "thing-name", &mut name, "", body(15.0));
kit::label(ui, pos2(r - half, TOP), "Address");
kit::field(ui, Rect::from_min_size(pos2(r - half, TOP + 22.0), vec2(half, kit::FIELD_H)), "thing-address", &mut address, "", body(15.0));
let next_row = TOP + BLOCK;
```

**A choice between two views** goes at the top right of the page (`44-specs`):

```rust
let rect = Rect::from_min_size(pos2(area.right - 184.0, HEAD - 18.0), vec2(184.0, 36.0));
if let Some(i) = kit::choice(ui, rect, "view", &["Simple", "Detailed"], detailed as usize) {
    detailed = i == 1;
}
```

**A heading between groups of tiles** (`E5-sync-first`):

```rust
let head = row(ui, area, if first { 28.0 } else { 42.0 });
line(ui, pos2(area.left, head.bottom() - 18.0), Align2::LEFT_CENTER, "To this PC", semi(14.0), DIM, area.right - area.left);
```

From three tiles on that ask for the same two answers, the heading has a link for each answer at its right end, such as "Keep for all" (`sync_tiles` in `src/ui/sync.rs`). In a narrow window they go under it.

Two answers are only worth asking for if the user can tell which one is right. So each has a few words under it: what it is there, or how it changed.

## Buttons

A button is a tuple: its text, its look, and whether it can be pressed.

| `Look` | For |
|---|---|
| `Primary` | The one that goes ahead. Blue glass, at most one in a row, always the last |
| `Glass` | Everything else |
| `Danger` | It deletes, removes or stops something. Red glass |

**The row at the bottom of a page.** Returns which ones were clicked, in the same order:

```rust
let clicked = kit::spread(ui, area.left, area.right, area.foot, &[
    ("Delete", Look::Danger, true),
    ("Cancel", Look::Glass, true),
    ("Save", Look::Primary, changed),
]);
if clicked[2] {
    // …
}
```

`spread` makes them equally wide, at least 160, and puts them from edge to edge. A single `Primary` goes to the right, any other single one to the left. So only give it the order, never a place.

**Side by side in a box:** `kit::share(ui, rect, &[…])` splits `rect` equally. Questions use it.

**In a card or a row:** all of them are 108 x 32.

```rust
// `right` is the middle of its right edge. Two rows with the same text need their own id.
let r = ui.push_id(("row", i), |ui| small(ui, pos2(right, mid), "Details", Look::Glass, true)).inner;
```

**A link,** for a small action in a tile. The last number fades it in: `1.0` always shows it, or the hover of the tile, as with Edit in the app list. It returns its response and its left edge, where the text beside it has to end:

```rust
let (r, edge) = kit::link(ui, pos2(rect.right() - PAD + 8.0, mid), Id::unique(("details", id)), "Details", 1.0);
two_lines(ui, rect, rect.left() + 62.0, edge - 4.0, name, about, DIM);
```

The `+ 8.0` makes its text line up with the padding, since a link has 8 points of space around it.

**A round cross** that takes a row away: `remove(ui, centre, ("remove thing", i))` from `shop.rs`, 14 points in from the right edge.

**The round arrow** comes with `heading`. Don't draw it yourself.

How they behave:

- While something is going on, a button is disabled and says what it does: Check turns into Checking, Save into Saving, Exclude into Working. It keeps its place and size.
- A button that can't do anything yet is disabled, not hidden. Save is, until something changed.
- When something else has to be over first, the button stays enabled and a toast says what to wait for. That's `self.wait()`, see [Something that takes long](#something-that-takes-long).
- Text is a verb, or a verb and what it's about: Install 3 apps, Copy report. Not OK or Yes, apart from the OK of an error.

## Other controls

**Switch** (`27-maintenance-update`). `right` is the middle of its right edge. It takes effect at once, so it returns a response and you change the value:

```rust
if kit::switch(ui, pos2(right, mid), "Pin to the taskbar", app.pin).clicked() {
    app.pin ^= true;
}
```

Its name is what a screen reader says and its id, so it's the text beside it.

**Choice.** One pill with equal slots, 32 or 36 tall. Returns the slot that was just clicked. If none is picked yet, pass `usize::MAX`.

**Chips** (`01-apps`). `kit::chip(ui, at, text, on)` returns a response. `kit::wrap` places many of them on as many lines as they need, and `kit::chip_of` keeps the width when the text changes.

**Field.** The string is the id, unique on the page. The hint is only an example or a format, never a repeat of the label:

```rust
let r = kit::field(ui, rect, "app-link", &mut link, "github.com/name/project", body(15.0));
if r.lost_focus() { /* they're done typing */ }
```

`kit::secret` is the same with dots. `r.request_focus()` puts the cursor in it.

**Text box.** `kit::text_box(ui, rect, id, &mut text, true)` for a script. With `false` it can only be selected and copied. `kit::text_box_height` says how tall one has to be, so a few lines don't lie in a box as large as the page. `kit::live_box` is for output that's still growing: it stays at the end unless someone scrolls up.

**Anything else that can be clicked** goes through `kit::touch`. It gives the hand, the hover from 0 to 1, and the name for screen readers:

```rust
let (r, h) = kit::touch(ui, Id::unique(("thing", id)), rect, name, true);
```

**Marks:** `kit::tick` (worked, `ACCENT`), `kit::dash` (neither, `DIM`), `kit::cross` (failed, `DANGER`).

**How a test ended:** `parts::verdict` in `src/ui/parts.rs` draws the whole card (`L0-disk`). The first line says how good it is and what was found, in the colour for it. The second says what that means and what to do, in full sentences. What was measured is in the box under it, and isn't said again above.

**Health:** `kit::zones` with a marker in one of three zones (`44-specs`).

**Blocks of a license number:** `kit::piece`, laid out by `src/ui/license.rs` (`H1-blocks-run`).

## Lists and tiles

A tile is `kit::tile(ui, rect, light)`. `light` is the hover if the whole tile can be clicked, otherwise `0.0`.

- 60 tall with two lines, 48 with one.
- The icon is 32 wide with its middle at `rect.left() + PAD + 16.0`. Text starts at `rect.left() + 62.0`, or at `rect.left() + PAD` without an icon.
- `two_lines(ui, rect, left, right, name, about, ink)` from `links.rs` writes the name and what there is to say about it. It wraps and shrinks long ones on its own. `named` does only the name.
- What went wrong goes in the second line in `DANGER`, with a Details link that opens the whole error.
- An empty list is one line in the middle of the page: "No apps yet".

```rust
if self.book.apps.is_empty() {
    line(ui, area.full.center(), Align2::CENTER_CENTER, "No apps yet", body(15.0), DIM, 400.0);
}
let (opened, mut picked) = (self.opened, None);
scroll(ui, area, "things", TOP, area.foot - 12.0, |ui| {
    grid(ui, area, self.book.apps.len(), 60.0, opened, |ui, i, rect| {
        let app = &self.book.apps[i];
        let (r, h) = kit::touch(ui, Id::unique(("thing", &app.id)), rect, &app.name, true);
        kit::tile(ui, rect, h);
        kit::icon(ui, pos2(rect.left() + PAD + 16.0, rect.center().y), self.icons.get(&app.id), &app.name);
        two_lines(ui, rect, rect.left() + 62.0, rect.right() - PAD, &app.name, &size_text(app.size()), DIM);
        if r.clicked() {
            picked = Some(app.id.clone());
        }
    });
});
// Act on it out here, where `self` is free again.
```

**Tiles to tick:** the tile's own `touch` handles the click. `kit::checkbox(ui, id, pos2(rect.right() - PAD - 10.0, mid), on)` only draws the box. See `apps_page`.

**Rows to type in** (`87-bookmarks`): see `bookmarks_page`. The fields go by their index, so before a row is removed call `ui.memory_mut(|m| m.stop_text_input())`, or the cursor jumps to another row. A new row is remembered in `fresh`, scrolled to and gets the cursor.

**Rows of a run** (`09-installing`, `10-finished`) are all drawn by `run_row` in `pages.rs` from an `Entry`. Apps, commands and the steps after them only differ in what they put in it.

## Cards in Maintenance

`Part` in `pages.rs`: a title, how it's going, buttons on the right, and lines with switches below (`27-maintenance-update`).

```rust
pub(super) fn thing_part(&mut self, ui: &mut Ui, area: Area, drop: f32) {
    let text = if self.book.settings.scan { "Off" } else { "On" };
    // The last two: room for one line below the head, and one button.
    let mut part = Part::new(ui, area, drop, "Thing", text, None, Part::room(1), 1);
    if part.button(ui, "Open", Look::Glass, true) {
        self.go(View::Logs);
    }
    if part.switch(ui, "Do it on each PC", !self.book.settings.scan) {
        self.book.settings.scan ^= true;
        self.save();
    }
}
```

- The second line says how it is now, not what it's for: "3 bookmarks", "Turned off", "Not filled in".
- `Part::button` goes from right to left, so call the affirmative one first.
- `Part::new` needs to know the number of buttons, or the text runs under them.
- With a `&Trouble` instead of `None` the text turns `DANGER`, the reason is shown below it, and there's a Details link. When `part.why_clicked`, open `Dialog::Trouble` with it. See `antivirus_part`.
- Call the new card in the `match` of `maintenance_page` and raise the count of its loop.

## Progress and waiting

| | |
|---|---|
| `kit::bar(ui, rect, share, said, hover, room)` | The solid bar at the bottom of a page. It fills up in blue, and without a share a piece of it wanders. `room` is what stays free on the right |
| `links::progress_row(ui, area, said, share, stopping)` | The whole row at the bottom while a page works: Cancel and the bar. True when Cancel was pressed |
| `kit::wave(ui, left, width, seed)` | Busy, in a row or a tile, or on a page that waits for its content |
| `kit::dots(ui, left, width, share)` | The same with a share from 0 to 1 that's really known |
| `kit::notice(ui, rect, said, act, hover)` | A bright blue line over the whole width, for something that waits for the user (`EE-apps-notice`) |

A page that still waits for its content (`47-specs-reading`):

```rust
line(ui, centre - vec2(0.0, 14.0), Align2::CENTER_CENTER, "Comparing", body(15.0), DIM, 440.0);
kit::wave(ui, centre + vec2(-99.0, 16.0), 198.0, 0);
```

There are no spinners. What goes on at the bottom has to be seen from a step away, so it's solid, 40 or 44 tall and has `TEXT` in it. The user found the dots there too faint on 27-12-2026. They stay in rows and tiles.

The line on the other pages (`strip` in `src/ui/work.rs`) shows one thing: what's going on, or else what ended or isn't saved, or else that a sync is needed. Only the first is a bar and only the last is a notice. Nothing else may use the notice, or it stops being noticed.

While a page works, `progress_row` takes the place of its buttons. Its text is never empty. Cancel is disabled once it's pressed, until the work has stopped.

## Errors

An error is always a `Trouble` (`src/trouble.rs`). It has four parts:

| | | Example |
|---|---|---|
| `what` | What happened. The title | Couldn't save the app list |
| `why` | The reason, in words anyone knows | The drive is full. |
| `fix` | What to do now | Free up some space and try again. |
| `detail` | Codes, paths, output | File: E:\apps.toml |

**Making one:**

```rust
// Windows refused something. The reason and what helps come from its code.
Trouble::io("Couldn't save the app list", &e).path("File", &file)

// Something this app found out itself.
Trouble::new(
    "There are no bookmarks in that file",
    "No website is in it.",
    "Export the bookmarks from a browser and pick that file.",
).path("File", &file)

// An installer that ended with a code.
exit_code(kind, code)
```

`.fact("Name", value)` adds a line to the details, and leaves out an empty one.

**Showing one** (`25-error-dialog`):

- **It just happened:** `self.complain(trouble)`. It opens as a question-sized box with the reason, what to do, the details in a box to copy, "Copy details" on the left and "OK" on the right. Several come one after another. That's all it takes: don't build a box of your own.
- **In a thread:** hand it back in its message, as `Msg::Thing(Err(trouble))`, and call `complain` where the message is taken in. `Msg::Wrong(Box::new(trouble))` does it for something without a message of its own.
- **It belongs to one row of a list:** the row says `what` in `DANGER` with a Details link. The link sets `self.dialog = Some(Dialog::Trouble(trouble.clone()))`. Nothing pops up by itself.
- **It belongs to a setting:** the card shows it, see [Cards](#cards-in-maintenance).
- **Several things failed at once:** `sync::together(list, title, rest, fix)` in `src/ui/sync.rs` makes one error of them.
- **Something typed can't be right:** `complain` on Save, and stay on the page with everything still there. If it can be seen while typing, keep Save disabled instead.

Rules:

- Every error has a reason and something to do. Tests check this for all codes in `trouble.rs`.
- A code without words goes into the `match` in `reason` (Windows) or `exit_code` (installers), so everyone gets it.
- Never "Error", "failed to", "invalid", or a number in the title. "Couldn't read that file" is right.
- When someone pressed Cancel, that's no error. Say "Cancelled" in a toast, or nothing.
- What fails in the background, and nobody asked for, stays quiet. The search for an update at the start is one.
- Never throw away what someone typed because of an error.

## Questions

Only ask when something can't be undone or cuts work short. Everything else just happens.

One place draws all of them, `show_dialog` in `src/ui/mod.rs` (`13-delete-dialog-toast`, `24-restart-dialog`). A new one takes three steps:

1. A variant of `Dialog`, with what it's about: `DeleteThing(String)`.
2. A line in the first `match` of `show_dialog`: title, text, left button, right button, look.

   ```rust
   Dialog::DeleteThing(id) => (format!("Delete {}?", name(id)), "Its files are deleted from the drive too.".into(), "Cancel", "Delete", Look::Danger),
   ```

3. A line in the last `match`, for the right button. The left one usually needs nothing:

   ```rust
   (Dialog::DeleteThing(id), true) => self.delete_thing(&id),
   ```

Then open it with `self.dialog = Some(Dialog::DeleteThing(id));`.

- The title is the question and names the thing: "Delete 7-Zip?". Never "Are you sure?".
- The text only says what gets lost, or what stays. If there's nothing to add it's empty: `String::new()`.
- The left button is always the harmless answer. Escape and a click outside mean the same.
- The right one is the verb from the title. It's `Danger` if something gets lost, otherwise `Primary`.
- Where "Cancel" could mean two things, the left one is "Keep going".
- It's 420 wide, or 540 with details. Its height follows the text.

## Toasts

`self.say("Copied")` shows one line above the buttons for four seconds (`14-toast`). A newer one replaces it.

- For something that worked and can't be seen otherwise: "Copied", "3 bookmarks imported".
- For what to wait for: "Wait until the installs are over".
- Not for errors, and not for what the page already shows. Saving goes back to the list, which is enough.
- No full stop at the end.

## A new page

1. Add a variant to `View` in `src/ui/mod.rs`, and its line in the `match` of `App::ui`.
2. Write the page as `impl App` in the module it belongs to, or in a new one with a `mod` line in `mod.rs`.
3. Open it with `self.go(View::Thing)`.
4. Add pictures of it to `src/ui/shots.rs`, see [CODE.md](CODE.md#pictures-of-every-screen).

```rust
pub(super) fn thing_page(&mut self, ui: &mut Ui, area: Area) {
    let back = heading(ui, area, "Things") || (self.dialog.is_none() && ui.input(|i| i.key_pressed(Key::Escape)));
    scroll(ui, area, "things", TOP, area.foot - 12.0, |ui| {
        // Tiles, as above.
    });
    let clicked = kit::spread(ui, area.left, area.right, area.foot, &[("Check", Look::Primary, true)]);
    if clicked[0] && !self.wait() {
        self.check_things();
    } else if back {
        self.back(View::Maintenance);
    }
}
```

Always ask `self.dialog.is_none()` before Escape counts, or it closes the question and the page at once.

Ways to another page:

| | |
|---|---|
| `self.go(view)` | To a page that belongs below this one |
| `self.over(view)` | On top of this one, from anywhere. The arrow comes back here |
| `self.turn(view)` | Takes the place of this one, such as the next step of the same thing |
| `self.back(usual)` | Back, to where it was opened from or to `usual` |

The four pages of the menu call `self.tabs(ui, area)` instead of `heading`, and have no arrow.

A page the shop's password protects is opened with `self.enter(Behind::…)` from `shop.rs`, which asks for it first.

## A page to edit something

`edit_command_page` in `pages.rs` is the smallest complete one, and `bookmarks_page` the one with rows. The pattern:

- A struct in `App`, such as `edit_command: Option<EditCommand>`, holds a **copy** of the thing. The list only changes on Save.
- Buttons are Delete, Cancel, Save. A new thing has no Delete.
- Save is disabled until something differs from what's saved, and until what's needed is filled in.
- Cancel, the arrow and Escape drop the copy without asking. The user didn't want a "Save changes?" question.
- Someone can go to another page in between, for example to look at a run. The copy stays, and the line at the bottom says "The bookmarks aren't saved yet". That's `unsaved_…` and `typed` in `src/ui/work.rs`. Opening the page again takes the copy if there's one that isn't saved.
- `self.save()` writes `apps.toml`. It returns false and has shown the error already if it couldn't. Then put the old values back and stay on the page.
- Delete opens a question.

**Picking a file:** the window has to do it. Add a variant to `Ask`, push it with `self.asks.push(Ask::Thing)`, open the right dialog in `Host::answer` in `src/main.rs`, and take the path in `App::picked`.

## Something that takes long

Never on the thread of the window. Reading a file from the drive already counts, because it can be a slow stick.

```rust
// In `enum Msg`:      Counted(Result<usize, Trouble>),
// In `App::receive`:  Msg::Counted(Ok(n)) => self.things = n,
//                     Msg::Counted(Err(why)) => self.complain(why),
fn count_things(&mut self) {
    let folders = self.folders.clone();
    self.spawn(move |send| {
        let all = std::fs::read_dir(folders.apps()).map_err(|e| Trouble::io("Couldn't count them", &e));
        send(Msg::Counted(all.map(|list| list.count())));
    });
}
```

`send` also draws the window again. If it goes on for more than a moment and someone might want to leave the page:

1. Keep its state in `App`, with a `stop: Arc<AtomicBool>` that the thread looks at.
2. Send how far it is at most ten times a second. See `teller` in `links.rs`.
3. Write a `thing_work` in `src/ui/work.rs` that returns a `Work`, and add it to `works`. That gives you the line at the bottom of all other pages, and makes everything else wait with a toast (`B0-apps-during-run`).
4. Begin with `if self.wait() { return }`. Only one thing goes on at a time. An install uses `wait_to_install`, since the file check may go on beside it.
5. Add it to `fetching` and `wind_down` in `links.rs`, so closing the window asks first and then ends it. If something is lost by closing, it gets its own line for `Dialog::CloseWhileBusy`.
6. Around the work call `win::stay_awake(true)` and `win::stay_awake(false)`.

## Movement

- **A page opens:** tiles and cards rise 10 points and fade in, one after another. `grid` does it. For your own parts:

  ```rust
  ui.scope(|ui| {
      let drop = kit::arrive(ui, opened, order);
      // Draw it `drop` lower.
  });
  ```

  It sets the opacity of `ui`, so it needs a `scope` of its own. `opened` is `self.opened`, copied before the closure.
- **Hover:** 0.1 seconds, comes with `touch`. Switch and checkbox take 0.12, the pill of the menu 0.16.
- **Nothing else moves.** The window is only drawn again when something changed, because the PCs are weak and often on battery. If you animate something, ask for the next frame with `ctx.request_repaint_after(…)`, and only while it's really going on.
- Every pixel is drawn by the processor. No blur, no video, no shadows apart from `kit::floating`, which is for questions and toasts only.

## Icons

- **Of an app:** `kit::icon(ui, centre, self.icons.get(&app.id), &app.name)`. It shows a quiet square until it's read, and the first letter if there's none. They're read in the background by `read_icons`.
- **Of anything else:** `kit::part_icon(ui, centre, Glyph::Folder)`. Look through `enum Glyph` in `src/specs.rs` first. A new one is a few lines in the `match` of `part_icon`, drawn with `frame`, `path` and `dot` within 20 x 20 points around the middle, in the pen that's there.
- **Pictures** are textures in `self.icons`. Keys that aren't an app's id start with `?`, such as `?logo`.
- **Of the program:** from `branding\`. The user made that set, so never draw or generate a new one. `build.rs` puts three into the exe: 1 usual, 2 done, 3 failed.

## Words

The user and the customers aren't programmers. Write the way you'd say it to someone beside you.

- Short, everyday words. Sentence case everywhere. "Couldn't", "isn't", "it's".
- No full stop after labels, buttons, toasts and single lines. Full sentences in questions and errors have one.
- "This PC", "the drive", "app", "command". Not "device", "target", "package", "execute".
- Counts through `plural(n, "app")`: 1 app, 2 apps.
- Dates day first, `27-12-2026`, and twelve hours, `2:05 PM`. Both from `src/when.rs`. Sizes from `files::size_text`.
- What's going on has no dots after it: "Checking", not "Checking…".
- An empty state says so and stops: "No logs", "None yet", "Not filled in".
- Comments in the code are the same: short sentences that say why.

## What goes wrong easily

- **Two buttons with the same text.** A button's id is its text, so two in the same place both react or egui shows a red warning. Wrap each in `ui.push_id(key, …)`.
- **`self` inside `scroll` or `grid`.** Collect what was clicked in a local and act after the closure.
- **Ids by index** in a list that changes. Use the thing's own id: `Id::unique(("app", &app.id))`.
- **Text without a real width.** It runs into the button at 760 wide, and nobody sees it at 1000.
- **Drawing what can't be seen.** `grid` skips it. In your own rows ask `ui.is_rect_visible(rect)`, since a list can have hundreds.
- **Reading files or the registry while drawing.** The page stutters on a slow drive. Use `spawn`.
- **egui's own widgets.** `ui.button`, `ui.label` and `egui::Window` look foreign here and aren't styled.
- **A place counted from the bottom of the window.** It lies under the line for background work. Count from `area.foot`.

## Before it's done

1. Make pictures of every screen you changed, at 1000 x 680, 760 x 560 and 456 x 900. How: [CODE.md](CODE.md#pictures-of-every-screen).
2. Look at them, and read every word. Take out what's said twice and what tells nothing.
3. Check: is the affirmative button on the right? Does the arrow work, and Escape? What does it look like empty, with one, with a hundred, with a very long name, while it works, and when it failed?
4. Write down what's new, as with [every change](../AGENTS.md#the-last-step-of-every-change).
