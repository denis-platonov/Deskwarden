# Changelog

Notable changes to Deskwarden. Releases before 0.8.2 are described on the
[releases page](https://github.com/denis-platonov/deskwarden/releases); this
file starts here because 0.8.2 is the first release large enough to need one.

Dates are the release date. This project follows [semantic
versioning](https://semver.org/) loosely: the leading zero means the shape of
things can still change between minor versions.

## Unreleased

Builds from this section report their version with a `-dev` suffix -- see
`Cargo.toml`. If the About line in Preferences reads a version ending in
`-dev`, the build is from the working tree and not from a
[GitHub release](https://github.com/denis-platonov/deskwarden/releases).

## 1.1.8 - 2026-12-29

> Two small fixes to how the list and one-time codes look, and a security
> update to a library.

### Fixed

- The seconds left on a one-time code sat slightly up and to the left in their
  ring. They are now in the middle of it.
- The letters on an item's tile skip brackets and other symbols: "Windows (OMF)"
  shows "WO", not "W(".

### Security

- `tiny_http`, the library behind the web server Deskwarden runs for its own parts
  on this computer, is now 0.12.2. It fixes two weaknesses in how requests and
  headers are read (RUSTSEC-2026-0729 and RUSTSEC-2026-0730).

## 1.1.7 - 2026-12-27

> The sign-in and lock screens no longer keep the computer busy, and a server
> refused for weak protection is told apart from one with a problem.

### Fixed

- The sign-in and lock screens were drawn again and again for as long as they were
  open. On a Mac that could use a whole processor core for hours, even with the
  window hidden. They are now drawn only when something changes.

### Changed

- When Deskwarden refuses a server because it protects your master password too
  weakly, it now gives that as the reason and says what to change on the server.

## 1.1.6 - 2026-12-27

> A security fix for signing in: your master password is safer from a server that
> has been taken over.

### Security

- Deskwarden refuses to sign in to a server that asks for unusually weak protection
  of your master password (fewer than 5,000 PBKDF2 rounds, or Argon2id with fewer
  than 2 passes or 16 MiB). Until now a hostile or hacked server could ask for that,
  and then guess the master password from what it was sent. Servers with normal
  settings notice nothing. If yours is refused, raise the key derivation settings
  in its web vault first.

## 1.1.5 - 2026-12-27

> Deskwarden comes to the Mac and to Linux, links can go out by email, and a
> security key works as the second step of signing in.

### Added

- A Mac app, for Macs with an Apple chip. It is not signed by Apple yet, so macOS
  asks before it opens it the first time.
- A Linux app, as a `.deb` for Ubuntu, Mint and Debian and as a Flatpak for the
  rest, for Intel, AMD and ARM processors. On Wayland, filling is off until you
  switch it on in Settings > Shortcuts; it needs GNOME or KDE.
- A security key (FIDO2) or passkey as the second step of signing in. Windows
  asks for it itself; on a Mac and on Linux your server's page does.
- **Send by email** on a finished link: your own mail app opens with the letter
  written. The server isn't told who it goes to.
- **Shared by me** and **Shared with me** are folders in the sidebar: each lists
  its items, with the people's names under them. Pasting an invite link moved to
  **Invitations**.

### Changed

- Much of the app is now shared between Windows, the Mac and Linux. What Windows
  offers, types and imports is unchanged.

### Fixed

- The edit form can take an item out of its folder on accounts that connect to
  the server directly. It used to say this was impossible, which is only true
  through the Bitwarden CLI.

## 1.1.4 - 2026-12-16

> A window you can drag from anywhere along the top, a scroll bar you can see,
> and a smaller app.

### Changed

- The app is about 4 MB smaller on disk: its translations are kept compressed
  and only the language in use is unpacked.

### Fixed

- The window can be dragged by the logo and by the whole top bar, including
  its buttons, not just by the gaps beside the search box. A double-click on
  the logo or the bar maximises it.
- A click anywhere in the search box puts the cursor in it, not only a click on
  the text line.
- The left panel's scroll bar can be seen when the panel is navy.

## 1.1.3 - 2026-12-16

> One Deskwarden at a time, card colours that always suit the logo, and
> custom fields you can put in order.

### Added

- Custom fields can be dragged into order on the edit form by the handle
  beside their name, or moved with the arrow keys.

### Changed

- A payment card's colour comes from its network alone, so its logo and text
  are always easy to read. It no longer depends on the bank.
- Every network's logo shows clearly on the card and they are all about the
  same size. American Express is its white lettering on its own blue.
- The small captions on a card are brighter.
- The date and time a passkey was created are written the way your Windows
  region writes them, with the month spelled out.

### Fixed

- Starting Deskwarden while it is already running closes the old copy's vault
  window too, so only the newest copy is left open.
- A linked custom field in a typing sequence types the value it is linked to.
  It used to count as empty, and the fill was refused.
- An item's title, type and folder stay in the same place from item to item,
  whatever tags it has.

## 1.1.2 - 2026-12-14

> Passkeys on the login they belong to, banks with their own icons, and a
> tidier edit form.

### Added

- A login's passkeys are listed on the detail pane with the date and time
  each was created, and a login with one wears a Passkey tag in the list and
  in its header.

### Changed

- The edit form is one column. About shows Created, Last changed and Filled
  in the same three columns as Folder, Owner and Type, and Move to trash is a
  regular button under it.
- Row labels, custom field names and the notes on the edit form are larger.
- Matched app offers Pick a window and Enter a path as buttons.
- A bank shows its website's icon everywhere. The built-in logo is only used
  when the website has none or it has not loaded yet.
- On a card's face, Mastercard and other compact network logos are as big as
  Visa, without the small word under the symbol.

### Fixed

- The taskbar button no longer sometimes shows a blank window picture
  instead of the Deskwarden shield.
- The bank list opens up to eight banks tall instead of two, and its search
  box is as wide as the list.
- Pointing at a value on a card no longer covers the Card holder, Expires
  and Code captions.
- An item's type, folder and tags stand on one line under its title.

## 1.1.1 - 2026-12-14

> A security update for serde_json, a cleaner window frame, and cards that
> keep out of the way of the field they belong to.

### Changed

- The sign-in steps card on the edit form matches the design: its help marks
  are the app's round ? badges, the "Only type into" switch is drawn in its
  normal colours, Edit sequence sits at the end of its row, and Test's play
  triangle is filled.

### Fixed

- serde_json 1.0.157 fixes RUSTSEC-2026-0649, -0650 and -0659, including a
  stack overflow on hostile JSON from a server.
- The start-up splash no longer shows a classic white title bar and window
  buttons, and the vault window no longer has a thin white line along its
  top edge.
- A card for a field near the bottom of the screen, such as the recall card
  in a chat box, opens above the field instead of covering it.
- In the picker card and tray pop-up, the text caret blinks left of the
  Search placeholder instead of on top of its first letter.

## 1.1.0 - 2026-12-14

> Custom fields cover all four Bitwarden types, a click anywhere on a value
> copies it, and the small cards are drawn smooth.

### Added

- Custom fields can be Checkbox and Linked fields as well as Text and Hidden,
  the same four types Bitwarden offers. A checkbox is a switch; a linked
  field picks which of the item's own fields it stands for. One Add field
  button opens the type menu.
- The bank list on a card's edit form shows each bank's icon beside its name.
- The no-login card shows its N (save new login) and S (search vault) keys
  on its buttons and in its ? tip.

### Changed

- A click anywhere on a value row on the detail pane -- username, password,
  2FA code, card, identity, SSH key and custom field rows -- copies the
  value. Hold Alt and drag to select and copy part of a value.
- "Click to copy" is the app's own dark hint, with the row's shortcut keys.
- Identity, SSH key, custom field and previous-password rows look like the
  login rows, with the eye and copy buttons in the same columns. Hidden
  values show a fixed number of dots, so the mask no longer gives away
  their length.
- On the edit form, custom fields are label-and-value rows in the main
  column, above Notes, and the bank list opens as a dropdown under its box.
- Notes text is larger, and every text box's placeholder is the same size as
  the text typed into it.
- The small cards (the picker, save-login, unlock, generator, notice and
  tray pop-up) draw every shape smooth: rounded corners, rings, the close
  mark, check marks, arrows and icons no longer have jagged edges. Every
  card's close X is the same button.

### Fixed

- Auto-type types 15 ms apart instead of 3 ms, so sign-in forms in Electron
  apps no longer drop letters.
- The TOTP secret's eye lines up with the other rows' eyes.
- A hovered row at the bottom of a card has rounded corners.
- Tooltips no longer cast a large shadow with diagonal edges below them.
- Hovering the item's title on the edit form no longer hides it under a
  grey box.

## 1.0.3 - 2026-11-27

> Detail values can be selected and copied in part, the picker's search
> looks like the rest of the app, and the About page is tidier.

### Changed

- Every value on an item's detail pane -- usernames, passwords once shown,
  URIs, notes, custom fields -- can be selected with the mouse and copied in
  part, not only whole with the copy button. Copied text is cleared from the
  clipboard like any other copied secret.
- The picker card's search is its own rounded field, with the matches as
  ordinary rows below it.
- The release notes on the About page use the same type and colours as the
  rest of Settings.
- The update card says only which version is ready, next to its Restart to
  install button.
- The About page shows the version once, in its Version tile.

## 1.0.2 - 2026-11-27

> The rest of the old design is gone, dark mode reaches every window and
> card, and the vault password is called that.

### Changed

- Every screen of the vault window -- the list, sidebar, top bar, item
  detail, the item editor, the sequence builder, sharing, Sends, import,
  password health and every small dialog -- is drawn with the new design's
  widgets and colours.
- Light, Dark or System (Settings > General > Look) now applies to the whole
  app: the vault window on every screen, its startup screen, the sign-in and
  Preferences windows, both pickers, and the floating cards (unlock, save
  login, new password, the picker card, confirmations and the tray pop-up).
  The cards share the app's palette rather than keeping colours of their own.
- The pickers are borderless windows with the same title bar as the rest of
  the app.
- Confirmations and notices are Deskwarden's own card instead of the stock
  Windows message box.
- "Master password" is called "Vault password" wherever the app shows it, in
  every language. It is the same password; Bitwarden's own apps still say
  master password.
- Autofill cards open only on `Ctrl Alt B`. A window coming to the front no
  longer opens one on its own, which could fire without reason and open the
  same card repeatedly.
- A locked vault answers `Ctrl Alt B` with the unlock card itself, password
  box included.

### Fixed

- Site icons are asked for again once they are more than 30 days old, so a
  site whose icon changed (GitLab's showed as a dark square) picks up the new
  one. The old icon stays on screen until the new one arrives.
- The tray pop-up's Generate tile draws its whole arrow, not only the head.
- A fill keeps typing when its own app's pop-up takes the foreground, and a
  stopped fill names both windows.

## 1.0.1 - 2026-11-25

> A security release: nothing in the app changed, only a library it is
> built from.

### Security

- url moves to 2.5.9 (RUSTSEC-2026-0592): `Url::origin()` could overflow the
  stack on a URL with many nested `blob:` prefixes. Deskwarden never calls
  it, but the old version no longer gets fixes.

## 1.0.0 - 2026-11-25

> Deskwarden 1.0 is the v2 design, built end to end. Every screen is new;
> nothing 0.15 did was dropped, and it stays fully compatible with official
> Bitwarden servers and clients.

### A new look, everywhere

- One window: a navy (or light) sidebar with Vault, Favorites, the item
  kinds and your folders; a top bar with search (`Ctrl K`), the sync state
  and your account; Tools and Settings under the gear beside the avatar.
- Rounded corners with a soft shadow on every window, and light, dark or
  system theme with a text-size setting.
- The item list and the detail pane are redesigned: field cards with reveal
  and copy, a ring round one-time codes, a card face that shows the bank and
  network and copies its number, name, expiry or code on click.
- The edit view, the new-item chooser, Share and Send, adding a two-factor
  code and every small dialog are rebuilt in the same style.

### New

- **Settings as a screen**, twelve pages, with a `?` tip on every row that
  needs explaining. New: open at sign-in, start in the tray, keep running on
  close, lock on sleep or screen lock, hide passwords while the screen is
  shared, autofill panel options, notifications, devices (sign one or all
  others out), account and language.
- **Password health**: weak, reused, old and breached passwords in one place.
- **Import** from Bitwarden JSON or CSV, 1Password, Keeper, LastPass,
  Chrome/Edge or any CSV, with duplicate detection.
- **The generator** is its own screen, with a PIN mode and remembered defaults.
- **The autofill panel** opens under the focused field, with key hints, and
  the tray popup has search, recent items and quick copy.
- **Bank and card-network logos**, with the bank named from the login it is
  linked to.
- **35 languages**, following your Windows display language on first start.
- The lock screen says why the vault locked, and after how long.

### Sign-in

The sign-in, unlock, two-factor and signed-out screens share one split-screen
shell with the server choice, and keep every error state 0.15 had.

## 0.15.30 - 2026-11-16

> A security release: nothing in the app changed, only the libraries it is
> built from.

### Security

- rustls moves to 0.23.46 (RUSTSEC-2026-0346, -0347, -0348, -0349),
  rustls-webpki to 0.103.17 (RUSTSEC-2026-0382) and webpki-roots to 1.0.12
  (RUSTSEC-2026-0381). Every connection Deskwarden makes goes through these.
- zip moves from 2 to 9 (RUSTSEC-2026-0367, -0368, -0369, -0429). The flaws
  are in archive extraction, which Deskwarden never calls -- it reads one file
  out of Bitwarden's own `bw` download -- but the old version no longer gets
  fixes.
- clipboard-win 5.4.1 was withdrawn by its author; 5.4.3 replaces it.

## 0.15.29 - 2026-11-16

> 0.15.28 was tagged but never released: its build stopped on a test the
> newest Rust toolchain broke, not on anything in the app. This is that
> release, with the test fixed.

### Share a record with a person

A record can now be shared with someone, not only sent. `Share` on the read
pane opens design 6a's dialog: invite a person by email, check their
fingerprint phrase -- Bitwarden's own, from the EFF long list -- and the record
moves into an organisation the two of you hold, with nothing left under your
key alone. The `SHARING` card lists who can see a record; stopping the last
share brings it home. A person can be re-invited or forgotten, and forgetting
someone first stops everything shared with them.

On the other side, `Shared with me` lists records people share with you,
read-only where they are, and an invitation is accepted by pasting its link.
A sharer is named only when the server attests who owns what is shared;
otherwise the name is marked unverified. Invitations, files and moves go over
Bitwarden's own routes, so sharing works against any Bitwarden-compatible
server, and Deskwarden uses an organisation it did not create only after you
say yes. `Share anyway` and a re-invite ask for the master password first.

### Sends remember what went to whom

`Send a record` asks who it is for and remembers them. The Sent screen is the
list of what went to whom -- in the records list's shape, with each record's
icon -- and says `Opened` once somebody has opened a Send. A Send can be
extended by a week from there, and a record's own `Revoke` deletes its Send
after asking. A record is sent whole unless advanced sharing is on.

### The right login for the page in the browser

In a browser the fill hotkey reads the address bar and matches it against each
login's saved websites by Bitwarden's own rules, including `localhost` and IP
addresses on any port. The login saved most exactly for the page is offered
first, and a login whose saved website refuses the page is never brought back
by the window title. The read is the browser's own address field: a page
cannot plant a look-alike one, and an address the browser only half shows does
not refuse a login.

### The daemon owns the vault

The background process holds the vault, and the window reads it from there, as
Bitwarden's `bw serve` is read. A window opens without reading the vault a
second time, live updates live in one place, and a window whose background
process has gone says so and closes.

### The account picker and fills

- `Up` and `Down` move between rows on the fill cards, and `Enter` fills the
  highlighted one.
- A record picked in the account picker is typed into the window you are in,
  and a password or one-time code goes into the rule's window whichever box
  has focus.
- A refused fill is told on Deskwarden's own notice card, not a system message
  box.

### Screens

- The details screen shows an item's custom fields, and a card's bank (by
  name) and billing ZIP. The edit form's card details are three rows with
  their buttons inline, plus a PIN.
- Card logos fill one Visa-shaped box with the same padding each, and can also
  be read from `%APPDATA%\Deskwarden\brand-marks`.
- An item's icon is the first of its websites that has one, and follows edits.
- A long note stays inside its box, which grows to hold it.
- Menu entries stay on one line. Drop-downs share one chevron, and an open one
  no longer jumps under the pointer or shows a scroll bar.
- Framed `Add` buttons with room between them, bold modal titles, and settings
  descriptions with room between their lines.
- Password health: the header is the item list's height, and each reused row
  names the other items on its password.
- The update line sits level with its button, and the Sends notices lose the
  stray bar beside them.
- Messages use a dash where they used `--`.
- The taskbar shows the same full shield for every Deskwarden window, sharp at
  any scaling.

### Fixes

- A setup QR code that drew unevenly on screen, or carried a logo address, now
  reads.
- An empty field's caret is as tall as a filled one's.
- A record with a saved sequence still offers its username, password and
  one-time code.
- Nothing is wrapped to an RSA key shorter than 2048 bits, and the log never
  carries a URL's query string.
- A test copy can run beside your own under `DESKWARDEN_PROFILE` without
  touching it.

## 0.15.27 - 2026-09-26

### Changes made in other Bitwarden apps show up on their own

An open vault window used to learn about a change made elsewhere only when it
was opened or when Sync was pressed. It now keeps itself current.

On the built-in client it holds a connection to the server's notifications
hub, as Bitwarden's own apps do, and the server says when something changed.
A change to one item costs one read of that item -- a deletion costs nothing
at all -- rather than a download of the whole vault, and the item moves to the
top of the list, where the server lists what changed most recently. A burst of
changes (an import in another app) settles for two seconds and is answered
once. Folder changes, bulk moves and anything else no single item describes
still refresh the whole vault, as does a reconnect after the connection
dropped.

Where there is no such connection -- the `bw` CLI backend, or a server
without a hub -- the window asks instead: when you switch back to it, and on
a timer.

Both are on a new **Sync** page in Preferences: `Live updates from the
server` (on by default) and `Update via polling` with `Check every` (on, five
minutes, one to 120). While live updates are connected, polling pauses.

### SVG icons

A site whose only icon is an SVG gets that icon rather than a monogram. SVG is
drawn with nothing that can fetch, read a file or run a script; text inside an
SVG icon is not drawn. A self-hosted server is asked for a `404` rather than
its placeholder picture when it has no icon, so an item without one keeps its
monogram.

### Smaller

- The read pane lists every website an item has, not only the first.
- The number in the minutes steppers (Lock, Sync) sits in the middle of its
  box.
- When an icon cannot be fetched, the log names the site it was fetched from.

## 0.15.26 - 2026-09-20

### Design 4a: the fill rule has a builder

`Edit sequence`, on the edit form's `Fill rule` card, opens the sequence
builder as a card over the form: the item and the app it types into across the
top, the sequence as a list of steps, and one row per act -- a drag handle, its
number, what kind of step it is, and the step itself as keycaps and field
pills. A step is moved by dragging its handle or with `Alt`+the arrow keys, and
removed with `Delete`; the rows carry no controls of their own, which is what
lets a row be read at a glance.

Under the list are three dashed buttons -- `+ Text`, `+ Key`, `+ Wait` -- each
opening the palette that adds that kind of step. The value palette offers the
item's own fields, drawn as the very pills the step will be; a custom field
stored as hidden, or named like a secret, is not offered, because a recovery
code or an authenticator seed is not something an app is waiting to be typed.

`Show what it types` now shows everything it types, passwords and one-time
codes included. It is a deliberate press in an unlocked window, and a preview
that masked the one value worth checking before saving a rule was answering a
question nobody asked.

### Design 4c: the template view

The same sequence as one editable line, with every `{TOKEN}` on a rounded
ground in the colour of what it is -- a value blue, a credential red, a wait
grey, a key plain -- and an `INSERT` row of the tokens worth one click. The
line is the string: what is typed there is what is stored, byte for byte, so a
sequence written by another password manager survives a look at this screen.

### Escape, everywhere it is a way out

The edit form closes on `Escape` exactly as its `Cancel` does: an untouched
form closes, an edited one asks first. The builder does the same, and so does
an edited rule. Every card that can be dismissed now says `ESC` on the button
that dismisses it, and every card puts its answer on the LEFT and its way out
on the right, which is the order this form has used since 8a.

### The autofill targets card is 8a's

A target's program file and command line fold away under it, behind the
settings mark on its row, and the way to add another target sits at the foot of
the card. Measured against the design and tightened: the card is 186 points
where it was 292, and the caption beside a target lines up with the target.

### Fixes

- The item list's divider no longer stays bright when a card is open over it.
- A field's value sits on the middle of its box, and a pill's word on the
  middle of its pill. Both were about a point high.
- A wait box holds only a number.
- `rustls` moves to 0.23.45 (GHSA-2mjx-qc3c-rqvc).

## 0.15.25 - 2026-09-17

### The edit form is design 8a's card grid

0.15.24 drew this form at 8a's numbers. This one draws it in 8a's SHAPE: a
column of titled cards -- `Item`, `Login credentials`, `One-time code`,
`Autofill targets`, `Fill rule`, `Custom fields`, `Notes`, `History` -- each a
band of rows, each row a caption in a 130-point column beside its control, with
a full-bleed hairline between every two of them. It was one long stack of
labels and boxes.

The band at the top is the read pane's own strip, so Edit and read no longer
look like two applications: the item's picture, its name in a box beside it,
and a pencil badge overlapping the corner of the picture. Every icon action --
refresh, choose, clear -- lives on that badge and nowhere else; they used to be
spread across the result row's menu and the read pane's kebab, which is three
places to look for one thing.

### Login credentials are 8a's rows

A field takes the line and its buttons sit at the end of it, flush with the
card, with the field taking exactly what is left -- `Copy` on the username row,
`Generate` and `Copy` on the password's. The password is always shown, because
this is the edit form and a Show/Hide toggle on a box you are typing into is a
control with nothing to protect. The strength meter and the `Password history`
link share one line, which is where 8a puts them, and the history reveals and
copies the way the read pane's does.

**The generator moved into a card of its own** -- design 3d, with a length
slider, character tiles, a minimum-digits stepper and a look-alikes toggle.
Saving replaces the password; Cancel leaves what was there. It used to be a row
of generator settings living under the password box, which is a rule about
future passwords sitting where the current one is.

### The one-time code and the autofill targets are their own cards

The code is no longer half of the password row. It is `One-time code`, with
8a's `2FA` chip in its title, and its own `Add` / `Replace by scanning` /
`Remove` -- and the read pane grew the matching tile.

`Autofill targets` holds the websites and the native app together, because
that is the one sentence that covers both. A website row is a box, a
match-type chooser and a `✕`; the app row is 8a's: a 30-point tile with the
program's real icon, its name and its executable in a grey pill inside one
box, the rule it will be matched by, and a `✕`.

**Design 8b's window picker** opens from it -- a list of what is open right
now, each row with the app's real icon, a staged selection, and a
`Match this window by` band saying which rule the pick will really be matched
by. It floats over the window like every other card in this app that asks a
question: centred, on a scrim, dismissable with `Escape` or its `✕`.

### Fixes

* **A one-time code added from the card reached the form, and the next Save
  kept it.** The card writes the seed to the ITEM, and the form's draft -- made
  when Edit was pressed -- knew nothing of it: the row went on drawing its empty
  state, and Save read that empty draft as "the user cleared it". A code added
  and saved in one sitting was lost.
* **The card stopped offering to replace a code that was not there.** It asked
  whether the `totp` key existed; Bitwarden leaves it behind, empty, when a code
  is removed. So the one warning in this app that guards an unrecoverable secret
  was being shown when there was nothing to lose.
* **A secure note is no longer offered autofill.** A note carries a body and
  custom fields and nothing else, so there is no credential to put into a
  window. Nor is any non-login offered websites: `uris` live under the `login`
  object, so a website typed onto a card or an identity was accepted by the box
  and discarded by the Save.
* **Opening the window picker and closing it leaves nothing behind.** It used
  to leave the app block standing over a binding nothing had been chosen for.

## 0.15.24 - 2026-09-13

### The edit form is drawn at design 8a's own numbers

Audited element by element against the design's own declarations rather than
against a render of them. The card indents 16 where the design says 16 (it
indented 12), its cards sit 14 apart and its rows put 16 between a label and
its control; the boxes in those rows are 34 points tall with 13-point text,
which is what 8a draws and what this form was drawing at 38 and 14; the footer's
buttons are 34 high, 8 round, 14 padded and 10 apart; the strength bars sit 3
apart rather than 8, and the meter 8 under the box rather than 16.

**One measurement explained several of those at once.** egui adds its own
spacing after every widget it lays out, so a constant that declared a 12-point
gap drew 20. Every gap touched here is now spent net of that, which means the
number in the source is the number on the screen -- and that is the thing that
had made this form hard to compare against a design in the first place.

Left alone, deliberately: controls this app draws one way everywhere, because
a form that used its own button height would be a second design system. And
the parts of 8a this app cannot honestly draw -- a live code readout on a form
that fetches no code, a match-mode dropdown for a binding that has no modes --
are still absent, with the reason now written where each would have gone.

### The build's own preview compiles again

`examples/ui_preview.rs`, which draws every surface for the screenshot suite,
had fallen behind two functions that gained an argument in 0.15.23. Nothing a
user of the app could see, and it is in these notes because of what it says
about the checks that let it through: three commands were being treated as the
whole suite and none of them compiles the examples. `cargo check --all-targets`
does, in about a minute.

## 0.15.23 - 2026-09-12

### Reading a code off your screen stopped freezing for two seconds, and the reason was not in this app

> fix slowliness when capturing and make sure spinner is spinning fine while
> background capturing happens without blocking the system/app

The capture and the decode already ran on a worker. What did not was the
second and a half after them: the waiting card's bar stopped dead, and the
overlay arrived when it arrived.

The app's own log measured it -- **the overlay's window existed 1816 ms after
it was asked for, with one frame painted in that whole time.** A blocked
event loop, not a slow one. Two things were inside that number and neither was
the culprit. The 29 MB picture of the desktop was ruled out by skipping it
entirely: 1790 ms. Building a full-screen window and its OpenGL surface was
measured directly in a standalone probe: **9 to 19 milliseconds**, and not one
attribute of the window made any difference.

It was reading a window's title.

Deskwarden looks up its own windows by name, and reading a caption with
`GetWindowTextW` is, for a window this process owns, a message the owning
thread has to answer. **The graphics driver keeps two hidden windows in every
program that draws with OpenGL**, on a thread that services messages about ten
times a second -- so each read waited about 108 milliseconds, four reads made
one lookup 430, and the scan made ten lookups.

The caption is now read out of the window itself with
`InternalGetWindowText`, which asks nobody anything. The lookup went from 415
milliseconds to nought, and the probe's window from a second to **64
milliseconds**. Nothing else was touched: the picture is still taken while
Deskwarden is masked and before the overlay exists, the window still opens
cloaked and is still raised before it is shown.

The probe is kept as an example, because a test process never holds an OpenGL
context and is the one place this was reproducible.

### The sequence builder is a screen you can find

> Don't see sequebce builder as per design anywhere on UI

It was one block inside the edit form's Fill rule card -- shut by default,
inside a card only drawn for an item bound to an app, inside a form reached by
pressing Edit. Four doors, all closed, in a column 298 points wide.

It is its own screen now, reached from a record's menu: what the rule belongs
to on the left, the steps in the middle with the template view behind its own
toggle, and the measurements on the right. **Timing** draws a bar per step
with every duration taken from the plan that would really run. **Checks** are
four statements this app can stand behind -- a field change before the secret,
the masked-control gate, an Enter with something after it and no pause behind
it (with the pause offered), and that no empty step is ever sent. **Budget** is
measured against the real limits rather than the design's illustrative ones.

Not built, and not pretended: the design's *Send for real*. A fill happens
against a window you have focused, through a gate that refuses the window this
screen would be. Rehearsing with fake data is the honest form of the same
want, and it is on the screen.

### A record with a live Send says so, and can stop it

A filled **shared** pill on the row, beside the outlined `app` and `2FA`: those
two say what a record is, this one says what is happening to it right now. And
a **Sharing** card on the record itself, with **Revoke** -- which turns the
link off rather than deleting it, so it stays in Sends and can be switched back
on -- and **Send again**.

The pill means *someone can open this right now*, never "was shared once", so
it disappears on its own the moment the Send expires, is used up or is revoked.

**Two lines the design draws are missing, both for the same reason.** A
Bitwarden Send has no recipient -- it is a link, and whoever holds it can open
it -- so the card says `Anyone with the link` rather than naming a person. And
which fields travelled is knowable only where and when the Send was made, so
saying it here and not on your other machine would read as two different Sends
rather than as a missing line.

**A Send is matched to a record by name**, which is how record Sends are
already named. That needs nothing stored anywhere and works from any machine
you are signed in on -- and it means two records with the same name share a
pill, and renaming a record loses the pill on a link that is still live. The
exact alternative was a file on this machine recording what you have shared,
and it was refused for the same reason this app refuses to keep a timeline of
which accounts you have filled.

### Every field on the add-a-code card copies

> make 6 digit code clickable and copiable - most of the MFA require
> copy-paste it first before applying

The six-digit code copies on a click anywhere in its blue strip, and so do the
issuer, the account and the secret on their own rows. Parameters does not and
does not react: it is a row of chips with no single value a click could mean.
Reveal still reveals without copying.

Each copy confirms itself in the same box, in the same corner, with the same
words as every other copy in the app.

### Send a record is the width it was designed at

The card was 360 points wide under a note calling the design "a narrow
column". It is 690, which is what the design is, and the missing third of it
was most of what made the card look unlike the picture: there was no room for
the value beside each field, so the addresses and the masked password crowded
their own labels instead of lining up.

Form cards also take the design's own 18 points of side padding at the width
the design draws them, and keep the tighter 12 in the Sends screen's narrow
column, where 18 comes out of the one row that cannot spare it.

### Text that sits where its letters are, in the last places it did not

Rows on the add-a-code card are level with each other now -- the caption, the
value, the Reveal beside it, and the parameter chips, which sat two points low
because they were optically centred by a different rule than everything around
them. One rule for the whole table, and a test that measures every row's runs
against each other so this stops being reported one row at a time.

### Two hairlines where a card has one border

> two lines next to each other like last time on the right edge

Two cards in this app paint their border twice, because a band that reaches the
edge would otherwise cover it. That is only harmless while both strokes land on
the same pixels, and they did not: one was drawn inside the card's edge and the
other centred on it, half a stroke apart. Visible on the add-a-code card in
grey, and on the delete confirmation in red.

### "Loading your vault" is the size the design says

17 points over the 13-point line beneath it. It had been 22 -- an overshoot
correcting an earlier report that it was too small.

## 0.15.22 - 2026-09-12

### Scanning a code shows your own desktop, dimmed, with the box you drag cut out of it

> Drag a box completely black and user cannot find where to put the box

The overlay spent four rounds asking Windows to make it see-through -- DWM
blur, winit's transparent attribute, per-pixel alpha, and a layered window's
uniform alpha. Every one of them was accepted by the API and wrong on the
glass, the last one silently: the log recorded the bit set and the alpha
accepted while the screen stayed black, because an OpenGL window presents its
content directly and a layered window's alpha stops applying once it does.

So it asks for nothing. The overlay is an ordinary opaque window that **takes
a picture of your display and paints it**, with the dim laid over the picture
in its own framebuffer. No compositor, no driver, no swap chain in the way.

That also buys the thing no amount of window alpha could: **the rectangle you
drag is not dimmed.** The picture is at full strength inside it and washed
outside, which is what makes it possible to see what you are pointing at --
the report this screen first got, and one a uniformly faded window could never
have answered.

The picture is taken before the overlay exists and with Deskwarden already
excluded from screen capture, so it is exactly what a drag captures on
release. It is released with the window. If the capture is refused -- a
protected window somewhere on screen -- the overlay falls back to a plain dark
ground and says so in the log.

### The scan no longer flashes, minimises your window, or shows a card first

Four things were happening between pressing *Scan the code* and being able to
drag.

**A white flash.** A hidden window has no surface to draw into, so the frame
painted before showing it was never presented; the show created an empty
surface and the compositor drew *that* once. Windows' own cloaking fixes it: a
cloaked window is shown, painted and composited, and simply not drawn to the
screen, so the first real frame is finished before anything is visible.

**A blink a second in.** The overlay asked for the foreground after it was
already on screen, and activation is a focus and z-order change the compositor
re-orders around. The tell was the owner's: the drag only started working
after the blink -- the blink and the window becoming usable were the same
event. The foreground is asked for while the window is still cloaked now,
where that happens off the glass by construction.

**Your window being minimised.** Deskwarden used to duck out of the way so it
was not in the shot. It does not need to: the picture is taken with it already
excluded from capture. The minimise was also visible -- a window flying to the
taskbar over a full-screen overlay -- and is gone.

**And the card reading "Scanning your screen -- drag a box".** On the path
where the scan finds a code there is never an overlay and never a box to drag,
so the card asked for something that would not exist. There is no card now:
the scan stage paints nothing at all, and the overlay says what to do in its
own strip, where there is something to say.

### A click outside a dialog no longer freezes the app

> if open Send popup and then click outside of the parent app - it gets dimmed
> and not responsive, so only restart app

Every dimmed backdrop in the app sat on the same layer as the card it dimmed.
egui moves an area to the top of its layer when the pointer is pressed on it
-- or when it was not visible on the previous frame -- so the first click
outside a card, or simply coming back from another application, put the
backdrop **in front of** the card. From then on a full-screen click-catcher
swallowed everything, and the two record dialogs bind no Escape by design.
Killing the app was the only way out.

Backdrops are on a lower layer than their cards now, and two different layers
cannot interleave however the pointer is used. Six of the seven were
hand-written near-copies of one another, which is how they all came to be
wrong together; they are one function now.

### Text sits where its letters are, not where its box is

> text cursor is huge and text is not that big, text in field not centered

One defect, reported on four screens. The faces this app bundles reserve a
generous descender, so a line's box is meaningfully taller than the ink in it
-- and everything that centred a line centred the box. Every field, chip, pill
and code strip sat about two and a half points high. The same measurement made
the text caret, which is drawn at the box's height, tower over the letters
beside it.

Making the line box the ascent fixes both at once: centring the box is then
centring the ink, and the caret covers the band a caret is meant to cover.

Two things came out with it. **A field now takes a click anywhere in its box**
-- the top and bottom thirds of every field in the app used to do nothing. And
a masked field with a custom layout no longer risks drawing the password in
the clear, which is a trap egui sets and this app had walked up to.

### Edit is the item you were reading, with the fields switched on

> Edit UI is wrong - it is more like same as it is but with editable fields,
> but your is completely off

The form opened with a 19-point *Edit login* heading and put the record's own
name in a box in the middle of the first card. Clicking Edit on `Ledgerline`
took you to a screen titled *Edit login* on which `Ledgerline` was a setting.

It is the read pane's own strip now -- the same tile, the same name in the
same place, the same kind and folder under it -- with the name in a box and a
pencil on the corner of the tile. Card titles match the read pane's. The
sections rail is gone at the owner's request: this form sits in a window whose
sidebar and item list are already down the left-hand side.

Two new cards at the foot of it, **Sharing** and **History**, say what a
record is rather than what it will become: when it was made and last changed,
how many previous passwords it has, how many times it has been filled, and who
else can see it. Where a fact is not kept, no row claims it -- the fill count
is real, and "last filled two hours ago in chrome.exe" is not, so it is not
drawn.

### Send a record, and the link is actually on your clipboard

The button read *Create link*, because nothing copied anything. That was
honest about a gap that should not have existed: until now the only copy of a
new Send's link was a sentence in a notice, unselectable and gone when
dismissed -- the app could publish a link and then fail to hand it to you.

It reads *Create & copy link* and does that, under the same clipboard timer a
password gets, because the link carries the Send's decryption key.

The composer is design 5a's card besides: every row carries the value that
would travel, the password row is tinted with a plain warning that it is
visible to anyone holding the link, there is a caution strip above the
buttons, and *Open with* has a **Generate** beside it -- which is what makes a
link password a realistic answer rather than an aspiration.

**Not built, and not pretended:** the design's *Recipient* field and its two
toggles. A Bitwarden Send has no recipient and no open-notification; it is a
link, and anyone holding it can open it. Three controls that cannot act would
be three lies on the card that is specifically about who can see what.

### The add-a-code card

The blue strip is one row -- the code, a bar, the seconds -- on both the
scanned and the typed card. The footer is *Save code* and *Cancel*, with no
Escape hint that no other dialog in this app prints. The secret is shown as
plain text, masked at its real length and with no separators in either form,
so revealing it changes what the row says and not how long it is.

The code is drawn in a bold monospace, which is what both designs asked for
and what this app could not previously do -- the monospace family had one
weight, and a comment recorded that as settled fact.

A heading reading *What was extracted* is gone. It was lifted from the design
document's own caption for the figure -- the words beside the `6c` badge that
name the picture for a reader -- and shipped as if it were part of the card.

### Search results in the account picker are numbered too

> Also within search show 1,2,3 shortcuts for found items, so user can
> continue using those instead of arrow down+Enter

The card's own rows have taken bare digits for a while; search could not,
because it has a focused text box and a bare `3` would fire instead of being
typed by somebody searching for `1Password`. The digit is held with **CTRL**
there, and only there.

Not `CTRL+ALT`: that is `AltGr` on German, Polish and Portuguese layouts,
where `CTRL+ALT+2` is the character `@` -- untypable while searching for an
account by email.

### Windows no longer flash white when they open, or when they come back

The white box at startup was the same defect as the scan overlay's, in the
code every window shares: painted while hidden, shown into an empty surface,
composited once before the real frame landed. All seven windows this app opens
hidden now cloak while they paint.

So does the vault window when it comes back from the tray, which had been
showing an empty surface on every restore.

### A browser is no longer something an item can be bound to

> But I still see that popup for Edge everytime
>
> Microsoft (tivity) fils msedge

The item was bound to the process `msedge.exe`, and **a browser runs one
process for every site you visit**. So the binding did not mean "fill this at
Microsoft 365"; it meant "fill this at every page I ever open", and that is
what it did. The prompt was not too eager, it was wrong by construction -- the
item it offered was correct only on the one tab out of hundreds where it
happened to be.

This is `ApplicationFrameHost.exe` again in a second costume. That process owns
the top-level window for every Microsoft Store app, and a match saved against
it fired on all of them; the fix then was that a name which identifies a
*category* of window rather than an *application* is not a name autofill may
act on. A browser's image name is the same kind of name. So a binding whose
process is a browser now matches nothing, and the list of what counts as a
browser is the one Deskwarden already keeps -- Chrome, Edge, Firefox, Brave,
Vivaldi, Opera, and the Chromium and Gecko forks beside them.

**Nothing in your vault is changed.** The field stays exactly as you saved it,
down to the byte. What changes is that autofill stops acting on it, the same
way it already stopped acting on a match saved against the frame host.

**The item is still reachable in the browser, and by the route this app already
prefers there.** Press the fill shortcut (`CTRL+ALT+B` by default) in the
browser window: the account picker opens, you choose the item, and it is
filled. Deskwarden then remembers that choice for that window for five minutes,
so the second and third pages of a sign-in -- the password, then the one-time
code -- are one keypress each rather than another search. That is the flow the
recall feature was built for, and it is the browser answer, because the thing
that tells two browser windows apart is the **site**, and no executable name
carries one.

A browser Deskwarden does not recognise by name keeps working exactly as it did
today. The list is finite and honest rather than clever, and being wrong in
that direction leaves a prompt you can see and report, instead of a match that
went quiet for a reason nothing explains.

### Every card on the Edit form is the same card, and it shows your password history

The pass that rebuilt this form to design 8a left it half-converted and said
so. `Item` and `Login credentials` were drawn in 8a's label column -- a
130-point caption on the left, the field beside it -- and the per-kind bodies
below them, Identity, Card, SSH and the one-time code, still stacked their
captions above their boxes in the older shape. Each card was internally
consistent; the form was not consistent between its cards, and on an identity
that meant a column of eighteen rows in one layout sitting directly under three
rows in another.

The reason they could not be converted was the *Remove* chip. Every optional
row carries one beside its caption, and a caption with a button after it does
not fit a 130-point label column. There is now a row that holds one: the chip
goes in the label cell, under the caption, in the space a 12-point caption
leaves beside a 38-point field -- so it costs the row about ten points rather
than a line of its own, and on a narrow pane, where there is no label column at
all, it stays beside the caption exactly as it did. Identity, Card, SSH, the
one-time code and the website list are all on it now. So is the website row a
create form withholds, which used to be the one greyed row in a different
shape from the eight live ones above it.

`cargo run --example ui_preview -- --edit` renders three more states for it:
the card kind -- which has more removable rows than any other and had no
picture at all -- at the shipped pane's width and at the smallest window the
app allows, and the login form with its password history open.

**And the history is the other half.** `passwordHistory` has been decrypted on
every sync for as long as the sync code has existed, and the read pane has
drawn it as a *Previous passwords* card for nearly as long. The Edit form
showed none of it -- while its own footer promised, in those words, that saving
would add the current password to a history it would not then show. The
credentials card now carries 8a's own `Password history (3)`: shut by default,
and opening it lists each previous password by when it stopped being the
current one.

It lists *when*, not *what*. The values are masked with no reveal and no copy,
and the list says where the reveal is. This is the one screen whose whole
purpose is to change the password, and an old password in the clear on a form
you leave open while you work buys nothing the read pane -- one *Cancel* away,
with a per-row reveal already on it -- does not buy more safely. The form is
never handed the passwords at all, only the dates.

One thing underneath, for anyone reading the source. Design 4e's rule is that
red means one thing in this product -- *this is a secret* -- and the three
colours that say it had been written out privately in four separate files,
where one of them had already drifted to a different border. There is a
`theme::secret_band()` now, with the rule attached to it, and the keystroke
builder's password step asks for it by name.

### The record you just filled is offered back at the same window

A modern sign-in is three pages -- the address, then the password, then the
one-time code -- and each page was a separate `CTRL+ALT+B` that opened the
account picker at a list you had to search again for the record you used
ninety seconds ago. The owner asked for the obvious fix: "save the previous
entry for tray app and offer it next time if within 5 minutes and same
window ... this way I don't need to search for the same record 3 times."

Deskwarden now remembers which record the last fill used, at which window.
Press the fill hotkey again at that same window inside five minutes and the
card comes up already on that record, with its ways of being typed numbered
underneath -- *Username + Tab + Password*, *Username*, *Password*, *One-time
code* -- so the second and third pages are a digit and Enter. The five minutes
run from the **last** fill rather than the first, so a slow identity provider
between the pages cannot expire the memory at exactly the step it was written
for.

The last row is always *Pick a different record*, and taking it opens the
ordinary account picker and forgets the record, so the offer is never
something you have to get past. Pressing Escape dismisses the card and keeps
the record, because "not now" and "not that one" are different answers.

"Same window" deliberately does not mean the same window *title*. A sign-in
page retitles itself at every step -- "Sign in" becomes "Enter your password"
becomes "Verify it's you" -- so a title-sensitive memory would expire at
precisely the moments this exists for. It is the window handle together with
the process that owns it: a handle Windows has recycled since the fill belongs
to a different window, and offering a record there would be a password typed
into an application it has nothing to do with.

Nothing about this is written to disk. It is one record, in memory, gone when
the vault locks, when you ask for a different record, and when the app exits --
a file naming which record was filled into which window at what time would be
a log of your day, and no five-minute convenience is worth one.

### Search results in the account picker are numbered

The picker's candidate rows have taken a bare `1`-`9` since the shortcuts were
added; its search results did not, because the search box has the keyboard and
"1Password", "Office 365" and "Windows 11" are things people type into it.
They are numbered now, and the binding on that one surface is `CTRL` plus the
digit -- drawn on the row as `CTRL 2`, so what you see is what fires. `CTRL`
and a digit works on the cards without a text box too, so there is one thing to
learn rather than two.

Not `CTRL+ALT`: on German, Polish and Portuguese layouts that combination *is*
`AltGr`, and `AltGr+2` is `@` -- which would make an email address untypable in
the box while you were searching for an account by it. Arrow keys and Enter are
untouched.

### Filling no longer asks you to confirm it

Pressing the fill hotkey on a password, or picking *Password* or *One-time
code* off the match card, used to open one more window first: design 4b's send
preflight. It named the window in front, listed the steps it was about to
type, and asked you to hold the space bar for 800 ms before a single keystroke
left the app. That card is gone.

The owner's reasoning, and it is the right one: a fill is something you
deliberately asked for. You put the caret in the field, then you pressed the
hotkey or picked the field by name -- two acts, both yours, before anything was
typed. Being asked to confirm your own deliberate action is the app
second-guessing a decision it has just watched you make. And the question was
worth less than it looked: anyone who fills fifty times a day answers it on
reflex, which is how a confirmation stops being a check and turns into another
keystroke on the way to the thing you wanted.

**Nothing about where a password may be typed has changed.** The confirmation
was a screen, not a safeguard, and the three safeguards on that path are
untouched:

- Deskwarden still refuses to type a password into a window that is not the
  one the item's rule names, and still refuses to type one into a control that
  is not a masked field. That decision was never the card's -- the card
  rendered it and could not overrule it -- and with no human in the loop there
  is now nothing that *can* wave a refusal through.
- A refused fill still tells you so. It used to say "Nothing sent" on the card
  itself; it now reaches you the way every other autofill refusal already did,
  and it still leads with those two words and still names which fact was
  wrong -- the wrong window, the wrong kind of control, or a foreground
  Deskwarden could not identify at all.
- Typing still stops the moment focus leaves the target window. The card's
  footnote *described* that behaviour; it never implemented it. The sentence
  went with the card and the behaviour did not move.
- The master-password re-prompt, where you have asked for one, is unaffected
  and still runs ahead of everything.

What is genuinely gone, besides the asking, is the *Copy instead* button the
refused card offered. It was an affordance of that screen and needed it; every
other copy in the app -- the vault window's rows, the `CTRL+SHIFT+` chords,
the match card -- is where it always was.

### The sidebar knows which items you share, and with whom

Deskwarden could already *open* an organisation's items -- the key hierarchy
for them has been in place and tested since the direct-REST backend was
written -- but nothing above that knew an item was shared, who else could see
it, or what any of it was called. The vault listed a shared password beside a
personal one with no way to tell them apart.

* **An ORGANISATIONS section in the rail**, between the folders and Password
  health: one row per organisation, its collections indented underneath, each
  with a live count. Clicking one lists exactly that organisation's items, or
  exactly that collection's, with the search box and its count following as
  they do for any other row.
* **Nothing at all if you have no organisations.** No heading, no divider, not
  a pixel -- so an account that has never touched them has the rail it had
  before. That is the same answer for an account on `bw serve`, for a server
  that has never heard of these routes, and for a vault that has not synced
  yet.
* **A server that does not implement any of this behaves exactly as it did.**
  Every refusal -- a route that is not there, a roster you are not allowed to
  read, a connection that fails -- is read as "this app does not know" rather
  than as an error. There is no failure screen in this feature to reach.
* **It costs no extra request for most accounts, and one per organisation for
  the rest.** The organisations and their collections were already in the sync
  Deskwarden makes to load the vault, and were being thrown away; only the
  member list needs a request of its own, and an account with no organisations
  makes none.
* **An organisation key stored under NodeWarden's own field name is now
  found.** Bitwarden puts your wrapped organisation key in
  `profile.organizations[].key`; NodeWarden puts the organisation's *public*
  key there and the real one beside it. Deskwarden reads the standard field
  first and falls back to the other, so the first organisation created on that
  server opens rather than failing every field of every shared item.

**Read-only, deliberately.** Creating collections, inviting people and editing
policies belong in the web vault. Moving an item *into* a collection is not
here either, and it is the sharp edge rather than an oversight: it re-encrypts
the item from your key to the organisation's, it cannot bring attachments with
it, and there is no route back out.

### The add-a-code card has one right edge again

The card that takes a one-time code was drawing two vertical rules down its
right-hand side where the design has one.

The second rule was the scroll bar. The card's body scrolls on purpose -- the
fused 6c/6d card is taller than the window it opens in, and a card whose
dismiss sits below the fold was once reported as a hang -- and egui pins a
floating scroll bar flush to the right edge of the area it scrolls, which on
this card is the inside of the card's own 1pt border. Measured on a short
window, the bar painted across x = 468.5-469.0 with the border at 469.5: two
rules a point apart.

* **The bar moved into the padding the body already had, and nothing else
  moved.** It is now the design system's 6pt wide, centred in the body's 16pt
  inset, so there is clear space on both sides of it and it crowds neither the
  border nor the body's own right edge. No lane is reserved for it, because the
  padding it floats in was already empty -- which means the body's content
  width is identical whether the bar is showing or not.
* **The scroll is untouched.** A card that fits its window shows no bar at all
  and never did; a card that does not still scrolls, and its dismiss is still
  reachable. Both states are pinned by a test that measures where the bar's
  pixels actually landed rather than reading a constant back.

### A shortcut another program owns no longer floods the log

`deskwarden.log` could carry thousands of copies of one line -- `the global
shortcut CTRL+ALT+S (Type the saved sequence) could not be registered (HotKey
already registerd)` -- at roughly 2,880 a day, which is enough to bury the
problems somebody opens that file to find.

The retry behind it is right and is unchanged: the conflict is usually another
*program* rather than another *machine*, it goes away when that program does,
and the same log records the chord being claimed later on precisely because
something kept trying every thirty seconds. What was wrong is that each attempt
wrote a line whether or not anything had changed.

* **The line is written when the state changes, not when an attempt is made.**
  The first failure is logged as before, word for word. After that the chord
  stays quiet while the situation holds, and speaks again on a failure for a
  different reason, on the recovery (*"registered after all; whatever was
  holding it has let go"*, which was already there), and on one reminder an
  hour -- 24 lines a day instead of 2,880, still at warning level so it is
  visible to anyone grepping for warnings.
* **The quiet is earned per outage.** A shortcut that starts working clears its
  own silence, so if the conflicting program comes back an hour later the log
  says so immediately rather than swallowing it.

### Cyrillic on the tray's cards is the app's own typeface

A vault item called "Сбербанк" drew in a visibly different typeface from
"Netflix" sitting a row above it, on the cards the tray opens.

The cause is not subtle once it is stated: all four bundled Archivo cuts carry
zero codepoints in U+0400-04FF. GDI does not draw blanks -- it font-links an
uncovered run to whatever the system offers for that script, which on a stock
Windows 11 is Segoe UI -- so a card drew Latin in Archivo and Cyrillic in Segoe
UI, in the same line. The egui windows have not had this problem since the four
Noto Sans Cyrillic-subset faces were bundled, because `theme` puts each one
directly behind its Archivo cut in that weight's family stack. The GDI-drawn
cards were the only surfaces left in the app with a second answer, and they now
give the same one.

* **The pairing lives in the one place a run and its font are both in hand.**
  Every card's text already goes through `win32_draw::draw_text`, the crate's
  single `DrawTextW`. That function now looks at the run it is about to paint
  and, when the run is one the bundled subset can draw whole, swaps the device
  context's font for the Noto cut paired with the Archivo cut the card asked
  for -- same weight, same size, same ClearType -- then puts the card's own
  font back before it returns. Every card is fixed at once, including the one
  nobody has written yet.
* **`lfCharSet` was a red herring and is deliberately left where it was.**
  Every `LOGFONTW` on these cards leaves it at 0, which is `ANSI_CHARSET`
  rather than `DEFAULT_CHARSET`, and that reads like a smoking gun until the
  files are read: all four Archivo cuts and all four Noto cuts declare cp1252
  in their OS/2 code page ranges, so the charset costs nothing and the exact
  face-name match wins outright either way. The missing glyphs were the whole
  defect.
* **A mixed-script name keeps Archivo, on purpose.** `DrawTextW` takes one font
  per call, and the bundled subset is 104 usable codepoints with no Latin
  letter, no digit and no ASCII punctuation among them. Choosing it for
  "Netflix RU — Иван" would send seventeen characters into the fallback to
  rescue four, and "Почта 2" would lose the digit that tells it from "Почта".
  So the swap fires only on a run the subset covers whole -- which is most
  single- and multi-word Cyrillic item names, usernames and folder names -- and
  no string is drawn worse than it was before.
* **The faces are registered with GDI once for the process, not once per
  card.** `AddFontMemResourceEx` copies the font data into the process font
  table rather than refcounting a shared buffer, and every card carried its own
  copy of the registration loop -- so opening the picker and then the unlock
  prompt paid for two private copies of all four Archivo cuts. Doubling the
  table to eight faces would have doubled that; the registration moved to
  `win32_draw` behind a single `OnceLock` instead.

Two things this does **not** change, and both are worth saying plainly. The
tray menu itself is a native Win32 popup built by `muda` and drawn in the
system menu font: it never had this defect and nothing here touches it. And
the picker's search box and the unlock prompt's password box are real `EDIT`
controls that paint their own text, so Cyrillic typed into those still falls
back the way it always has.

### The Edit login form is design 8a's card grid

The owner screenshotted the Edit login form and said "not as per design". They
were right: it was a single stacked column -- Name, Username, Password, a
generator row, Website, Remove website, Add a website, a match note, Note,
Add..., Custom fields, Matched app, Folder -- running flat down the pane inside
one white box, with nothing on screen saying where one subject ended and the
next began.

It had never been looked at, either. `examples/ui_preview.rs` can render and
self-screenshot the vault, the item list, the rail, the health screen, the
Sends screen and the add-a-code card; it had two shots of individual *blocks*
of this form, each drawn at a height chosen so its own block cleared the fold,
and no picture of the form. There is a flag now: `cargo run --example
ui_preview -- --edit` writes five states into `target/ui_preview_edit/` --
the form as it opens, the same form with edits in it, the form at the width
the detail pane has at the smallest window the app allows, and the two block
shots.

What the picture showed, and what changed:

* **The form is a grid of titled cards.** Design 8a draws nine; this draws the
  seven there is data for -- `Item`, `Login credentials` (or the kind's own
  name), `One-time code`, `Autofill targets`, `Fill rule`, `Custom fields`,
  `Notes` -- each a white card edged in the design's hairline with its name in
  a title band. A user looking for where a login is *offered* now has a word
  to look for.
* **There is a section rail.** 8a's left column, at the vault window's own
  sidebar width, listing the cards with a count beside the ones that have one
  and a dot beside the ones that have unsaved changes. Clicking an entry
  scrolls that card into view; it does not filter, because Save commits the
  whole draft and a form that hid a card would be a button that writes what
  the user cannot see. The rail stands down on a narrow pane, where 212 points
  of it would leave 86 points of card.
* **The form knows which field changed, not just that something did.** The
  draft's dirtiness was one digest over the whole form answering yes or no.
  It is now a digest per field, folded back into that one number so the two
  cannot disagree -- so the title bar can carry 8a's `Unsaved changes` pill,
  each card can carry a `Changed` mark, the rail can list the fields by name,
  and the footer can say `2 changes - password will be added to history`.
  That last clause appears only when the password really moved and there is an
  old value to file.
* **Saving has a footer instead of two loose buttons.** `Save changes` and
  `Cancel` now sit in a white band opened by a hairline, with the change
  summary beside them and `Syncs to Bitwarden on save` pushed to the right --
  8a's sticky footer. The band keeps one height whether or not anything has
  been edited, because it is a bottom panel and a footer that grew as you
  typed would move the form above it.
* **The password box says how strong the password is.** Four bars and a word,
  as 8a draws them. The read pane has rated passwords for a long time; the one
  screen where a user can do something about a weak one was the screen that
  would not say it was weak -- with a generator sitting directly under the
  silence.
* **A website costs one row instead of three.** Its Remove is a chip beside
  the caption rather than a button on a line of its own, which is the idiom
  every other optional row on this form already used.

Deliberately not built, for want of data rather than layout: 8a's `Sharing`
card (nothing links a vault item to a Send), its `History` card's
`Filled 41 times - last 2 h ago in ledgerline.exe` (only the count is
recorded), its second and third native-app targets (one binding per record is
modelled), and its `On field focus`, `Require Windows Hello` and `Show
preflight` controls, which would write settings nothing reads. 8a's `Ctrl+S`,
`Ctrl+G` and `Esc` hints are not drawn either: none of the three is bound, and
`Ctrl+S` belongs to Send-a-record.

### The Sends screen wears the design system

Design 5b's caption for this screen is *SAME LIST + DETAIL AS THE VAULT*, and
the two columns did not look like the same application. Every box on the
screen had been measured correctly; nobody had ever put it next to the design,
because `examples/ui_preview.rs` -- which can render and self-screenshot the
vault, the item list, the rail, the health screen and several modals -- had no
flag for Sends. It has one now: `cargo run --example ui_preview -- --sends`
writes six states of the screen into `target/ui_preview_sends/`, including the
whole thing at the smallest window the app allows.

What the picture showed, and what changed:

* **The list rows were typeset a weight lighter than the vault rows beside
  them.** A Send's name was drawn in the plain proportional face where an item's
  name is Archivo SemiBold, its second line one grey fainter, and its selected
  row had none of the shadow the item row lifts with. All three now come from
  the same place -- the selected-row shadow has moved into `theme`, where "what
  does a picked row look like" is answered once for both columns.
* **Nothing in the list receded.** Design 5b draws a Send whose link has ended
  at 72% opacity, so the live ones come forward; every row was at full
  strength, and a revoked link had exactly the weight of one somebody was about
  to open.
* **Seventy points of grey prose sat above the first row.** Two standing
  sentences -- what this app can and cannot do with a Send, and what the `FILE`
  tag means -- were the first thing the eye met on the screen. Both are true
  and both are worth saying; they are a footnote under the column now, where
  the rail already keeps its own standing line.
* **The strip had two equal grey buttons where the vault has one blue one.**
  New Send is the primary now and Refresh is a secondary, so the column has one
  emphasis rather than two.
* **The detail header was a band, then a toolbar.** 5b puts the controls on the
  title's own line, right-aligned, with a clear hierarchy; this pane had three
  interchangeable grey boxes on a row of their own underneath. They sit on the
  title's line whenever the window is wide enough to hold them there, and
  Copy link -- what the screen is *for* -- is the primary.
* **The line that answers the screen's question was the smallest thing on it.**
  Design 5c argues that whether a Send was used is the first line and not a log
  entry; it was drawn at caption size and weight under a header that outweighed
  it.
* **A long name in the detail header was cut off with nothing to say so.** At
  the minimum window size the 21px title ran to the pane edge and stopped. It
  is elided with the design's own ellipsis now, like every other run on the
  screen.
* **A Send somebody has opened now says so.** Design 5c ends its history with
  an amber band -- *this has been seen, act on it* -- and that band, unlike the
  per-access timeline above it, is a reading of one number this client already
  holds. 5c's timeline is still deliberately not built: nothing records it.
* `Shared with me` counted its rows as "3 sends". They are records somebody
  shared *with* you; saying you published three was the opposite of the truth.
* With no Sends at all, the detail column said *"Pick a Send to see its
  link"* beside a column that had just said there were none. An instruction is
  only drawn when it can be followed.

Two defects in the design system itself came out of this. A button placed into
a measured rectangle could silently grow past it -- egui adds its own padding
and will wrap a label -- which made the Cancel that stands in Delete's exact
rectangle two points wider and eight points taller than the Delete it replaces,
and that equality is the whole mis-click defence. And placing a control inside
a band that has already been allocated winds the layout cursor *backwards*, so
the detail pane's body opened flush against the header's hairline with its own
top margin applied from the wrong place.

### Both Send composers are the same card, and the card is design 5a's

Opening **New Send** on the Sends screen drew a heading, two thin outlined
boxes, an `ACCESS` block, and two buttons with a grey sentence trailing after
them -- all of it flat white on a screen that is also nearly white. Design 5a
draws that form as a card: a border, a 12-point radius, a real drop shadow, a
title band closed off by a hairline, and a tinted footer strip carrying the
answers with a standing note at its right-hand end. None of those six things
was on screen.

The same was true of the **Send this record** card, which is the form design 5a
was actually drawn for. The two composers had each written out their own
four-line card frame in their own file, so they agreed with each other only by
coincidence -- and the coincidence was that neither of them was 5a. They are
now built by one set of functions in the design system, and a test on each card
holds it there.

What the pictures showed, and what changed:

* **The form sat flat on the pane.** It is a card now, with 5a's border, radius
  and shadow, and its three bands: the title over a hairline, the questions,
  and a tinted footer.
* **The inputs were drawn by egui and not by this app.** The name box, the body
  box, the view-cap box, the share-password box and the record card's
  passphrase box were all bare text editors wearing a default frame -- five
  boxes in one family of forms, none of which matched the boxes on the item
  form next door. They are the design system's field now, including a new
  multi-line box for a Send's text, which the design system did not have.
* **`Create link` was a pale blue when it could not be pressed.** A washed-out
  version of the live colour reads as the button rendered oddly, not as an
  action that is unavailable -- so people press it. A switched-off button now
  looks the way a switched-off field on the same card already looked: grey
  fill, grey outline, grey words. Every primary button in the app that can be
  greyed moved with it.
* **The hint saying why the button was grey was loose prose beside it.**
  *"Give the Send a name."* sat after `Discard` like a caption nobody had found
  a home for. 5a has a defined place for a note about the card -- the right-hand
  end of the footer -- and that slot now carries the refusal while there is one
  and *"Appears in Sends"* once there is not.
* **5a's `ACCESS` block was three questions whose answers did not line up.**
  The block reserves a fixed label column precisely so that `Expires`, `Views`
  and `Open with` start their controls on one vertical line; the reservation
  never worked, and the three controls stepped rightwards down the card. In
  every screenshot ever taken of either composer. They line up now, at both
  window sizes -- at the smallest window the design's own 96-point column does
  not fit, so the column narrows to the widest of the three labels rather than
  the three coming apart.
* **The card had one section heading and three sections.** 5a's composer is
  three blocks under three eyebrows; this one labelled only the last, which
  made the top half read as preamble to the part that had been designed. The
  name and the text are this form's equivalents of 5a's first two blocks -- what
  the Send is called, and what travels -- and they are labelled as such.

`cargo run --example ui_preview -- --sends` renders a seventh state: the
composer at the smallest window the app allows, which is the only width its
card has ever been in danger at. The record composer's own shot is taller, so
the footer this pass added is in the picture rather than below it.

### A three-character secret is no longer accepted as a one-time code

Typing `asd` into **Secret key or otpauth:// URI** was answered with a green
check and *"Valid base32 · 3 characters · spaces ignored"*. It is not. Base32
packs five bits into every character, so three of them are fifteen bits -- one
byte and seven bits of a byte that was never typed. There is no seed in there
to decode, and a code saved from it would never have matched anything.

Deskwarden now checks that the length of a secret is one that can decode at
all, and when it cannot, the line under the field says so in one line: how
many characters there are, and that a length like that is always exactly one
character away from one that works -- a character dropped, or a character
copied twice, which is what happens when a seed is read off a card by eye.

Nothing has become stricter about secrets that are merely *short*. A
four-character seed is still accepted, because how much seed is enough is the
site's decision and not Deskwarden's.

### The add-a-code card can be looked at, and the line under its field behaves

The refusal above was correct and it arrived on screen as three wrapped lines
of red prose lying across the box it was about. It shipped that way because
**the add-a-code card was the one surface in this app nobody could render**:
`examples/ui_preview.rs` can draw and self-screenshot the vault, the item
list, the rail, the health screen, the Sends screen and several modals, and it
could not draw this one at all. The only way to see the card was to open a
vault, open an item, press Add code and type into the field.

`cargo run --example ui_preview -- --totp` now writes seven states of it into
`target/ui_preview_totp/`: design 6a's route picker, 6d with a seed accepted,
6d refused, 6d carrying the longest refusal the parser can produce, 6c's
scanned confirmation, the fused confirmation, and the whole card at the
smallest window the app allows. `--all` walks them too. The worst-case shot
picks its own fixture -- whichever refusal renders longest -- so a sentence
reworded longer than today's moves the picture with it.

What the pictures showed, and what changed:

* **The refusals were written for a paragraph and drawn in a caption.** Design
  6d draws one short line under the field. The length refusal was two hundred
  and twenty characters and taught the reader base32's bit packing on the way
  past; the unknown-parameter refusal was longer still. Both now name the
  reason, point at the fix and stop -- *"3 characters cannot decode -- one is
  missing, or one has been copied twice."* -- and a test renders every refusal
  on the real card and fails any that takes more than two lines.
* **The line under the field was painted ten points too high**, so it lay over
  the box above it. This is the same design-system defect the Sends screen
  turned up in the same week, reached by a different road: the field's text
  editor is placed into an already-allocated band, and placing a control that
  way winds the layout cursor *backwards*. With a one-line sentence it put the
  green check on the box's bottom border; with a refusal long enough to wrap it
  put red prose through it. The card says where the cursor belongs now, and a
  test drives the field with a refusal deliberately longer than anything the
  app ships so the next long sentence cannot bring it back.
* **The card had no ✕.** Every dialog in this app closes from its corner, and
  the pass that made that true reached the route picker and stopped: press the
  corner on *Add a one-time code* and it closes, walk one step on to *Enter the
  secret* and there was nothing there. The mark is in that corner now and does
  exactly what Escape already did. The card that is up while a screen scan runs
  still has none, deliberately: the capture window in front of it owns both the
  keyboard and the screen, which is the same reason that card does not answer
  Escape either.

### Typing a code by hand no longer reads your own typing back to you

Once a typed secret parsed, the card grew a **What was extracted** block:
Secret, Issuer, Account and Parameters, one row each. Those rows belong to a
code that was *scanned*, where nobody read the QR -- a decoder did -- and the
issuer and the account are the only view anyone has of what it said. For a
secret typed by hand they were your own keystrokes restated a few pixels under
the box you were still typing in, which checks nothing.

The by-hand card now ends where its design ends: the field, the line beneath
it, the digits and period controls, and the live code with its countdown. The
live code stays because it is the one thing on that card with a second source
to be compared against -- the code the site is showing at that moment -- and
comparing those two is the check that tells you the seed is right. Adding a
code by scanning it is unchanged.

### The scan overlay no longer blurs the screen you are trying to point at

Choosing **Scan the code on my screen** dimmed the desktop, as it was meant to,
and also blurred it -- so the QR code you were being asked to drag a box around
was a soft smear with no edges. The bar at the bottom stayed sharp, which made
it look like the screen behind it had simply gone dark.

The cause was the call that asks Windows to let a window's transparency through,
and two separate ways of making that request turned out to be wrong on this
build of Windows 11. The twenty-year-old one asks for a blur behind the window
and hands Windows an empty list of places to blur; the empty list is being read
as "everywhere". The newer one asks Windows to treat the whole window as a sheet
of glass; Windows accepted it and drew a material of its own behind the glass,
which is also a blur.

So the overlay no longer asks the compositor for anything clever. It is now a
**layered window** -- the oldest and plainest transparency Windows has, a single
opacity applied to the finished window, with no blur anywhere in the idea. The
dim is painted solid and that one opacity does all of the work.

There is a visible trade, and it is the reason this is described rather than
just fixed. The opacity is the same everywhere on the window, so the rectangle
you drag is no longer a clear hole in the dim. What marks it out instead is
everything around it -- the blue ring and its glow, the four corner brackets,
the *Code found* badge and the pixel readout -- plus the area outside it
dropping a step darker while you drag. The bottom bar is affected the same way:
it used to sit on a nearly solid plate and now it is as see-through as the rest
of the surface, so its two lines of small print are fainter than they were
against a busy desktop.

While the overlay was opening, a small white window used to appear and then
jump to its final size and position. It is created off-screen and placed before
anything shows it now, so there is nothing to see until the dim arrives.

### Sends has a list and a detail pane, like the vault

The Sends screen was a single column of rows with every control crammed onto
each one: a state pill, an expiry, Copy link, Delete, and a confirmation that
widened the row to three buttons. Design 5b draws it as the vault window's own
shape -- a rail, a list, and a detail pane beside it -- and it is that now.

The **list** is one row per Send: an initials tile, the name, what the link
needs and how many views are left, and the state pill at the row's right edge
where the design puts it. Nothing on a row destroys anything. The row you pick
opens in the **detail pane**, which shows the link itself (struck through, and
marked *dead*, once the link has stopped working), whether opening it needs the
share password, the views against their cap with the design's meter, and
**both** dates -- when the link stops answering and when the record is deleted,
which Bitwarden allows to be different days. Copy link, the switch that turns
the link off and on, and Delete all live there.

Above the card, one sentence answers the question the design says people
actually have -- was it used: *"Opened 3 times. 7 views left before the link
stops working."* There is deliberately no activity log. A Bitwarden Send
records how many times it was opened and nothing else -- no times, no browser,
no place -- so a panel promising a timeline would be an empty box that reads as
a bug.

### The sidebar has a SHARING section

Under the folders, a labelled **SHARING** section holds **Sends** with three
sub-rows beneath it: **Waiting**, **Used** and **Ended**. Every Send is on
exactly one of them and the three add up to the number beside Sends.

*Ended* covers both expired and revoked links, and the pill in the list still
says which. That is deliberate: a rail row is a place to look, and at that
altitude the useful question is only whether the link is still live -- which of
the two ended it is a fact you want beside the link, not in a list of places to
go. The list's own strip says which cut you are in and spells out what *Ended*
covers, so the two words never read as a contradiction.

### Shared with me

A new row lists the Sends other people sent **you** -- the ones you read with
**Import a record**. Nothing used to remember that happened: the record became
an ordinary vault item and the event left no trace.

It is a local list, in `receive_history.json` beside your settings, and it
holds three things per import: when it arrived, what it was called, and which
vault item it became. **It never holds the link.** A Send's address carries the
key that decrypts it, so a file of those sitting in `%APPDATA%` would be a list
of live secrets readable by anything running as you. The last twenty imports
are kept.

Each row says whether the item it created is still in your vault, because the
list outlives the item and a row pointing at nothing should say so.

### Scanning a code dims the screen you are on, not all of them

Choosing **Scan the code on my screen** used to dim every monitor you own. The
overlay was sized to the bounding box of the whole desktop, so a two-screen
setup went dark on both to select a region on one -- and on an L-shaped
arrangement the window covered pixels no monitor even owns.

It now covers one display: the one holding the Deskwarden window you pressed
the button in, resolved at the moment you press it and carried from there. Not
the mouse cursor, which is the other obvious answer: the pointer can be parked
on a second screen for hours when the button is reached by keyboard, and it can
move between the press and the window appearing, while a window does not move
on its own.

The scan itself is unchanged and still reads **every** monitor. It is the part
that opens no window and the part that usually finds your code without you
dragging anything, so narrowing it would have made the feature worse at its
main job. The chip at the bottom of the overlay that re-runs it says **All
screens** now, where it used to say *Whole screen* -- it is named for the scan
it runs rather than for the surface it sits on, and on a surface that covers
one screen that is the word that tells you there is still a control here
reaching the monitor the dim does not.

### Your Sends now say what became of them

The Sends screen listed a name, a link and an expiry, and left the question
people actually have unanswered: *has anyone opened it?* Every Send now
carries a state, read from what the server was already telling Deskwarden and
what it used to throw away:

- **Waiting** -- the link works.
- **Used** -- every view you allowed has been spent, so the link is dead.
- **Expired** -- it ran out of time.
- **Revoked** -- you switched it off, and you can switch it back on.

Exactly one of these is shown, even when several are true at once: a Send you
switched off reads **Revoked** rather than whatever it would have become on its
own, and one that hit its view limit before it expired reads **Used**.

The line under each name now says what it can: whether the link needs a
password, how many of its views are left, and when it ends -- and it stops
promising an expiry once the link is already gone.

### Sends can be switched off without being deleted

**Delete** was the only way to take a link down, and it cannot be undone. Each
row now also has **Switch off**, which stops the link working and leaves the
Send where it is -- so you can put it back with **Switch on** when the person
you sent it to comes back and asks. It takes one click in each direction; the
two-step confirmation stays where it belongs, on the delete that is permanent.

This one needs Deskwarden's built-in client. Bitwarden's command-line tool has
no way to switch a Send's link off, so on an account using it the button says
so and changes nothing rather than pretending.

### Every dialog now closes from its corner

Some cards in Deskwarden carried a **✕** in the corner and some did not, so the
same reach for the same corner worked on one and did nothing on the next. The
Preferences card had one; the delete confirmation, the icon picker, the folder
editor, the discard-changes question and both of the record cards did not.

They all have one now, and it is the same mark everywhere -- the same size, the
same target, the same distance in from the corner, and the same darkening under
the pointer. It answers exactly what **Esc** answers on that card and nothing
else: on the *Discard your changes?* question it means **keep editing**, the
safe answer, and on the delete confirmation it means cancel. Neither of them can
be answered destructively by a reflex.

One of these is a fix rather than a tidy-up. The **Import from a Send...** card
had no way out at all: no Cancel button, no Esc, nothing -- once it was open,
the only way past it was to finish the import. Its corner mark closes it.

While a card is busy -- a Send being published, a link being fetched -- its mark
greys out along with its Cancel button, rather than offering a way out of
something already under way.

### The screen-scan overlay stops flashing a solid screen at you

Choosing **Scan the code on my screen** put a solid rectangle over every monitor
for well over a second before the dimmed desktop appeared -- black and then
white, on the machine it was reported from. If the scan found your code you saw
that as a blink. If it did not, and Deskwarden asked you to drag a box around
the code yourself, you spent that second looking at a blank screen with nothing
on it to point at: *"if no QR the screen is pitch black - no way I can guess
where the QR code is"*.

The dimming was never the problem. Measured against a fixed backdrop, the
overlay has been letting the desktop through correctly all along, minimised
window and all. What was wrong is that the window went **on screen** before
anything had been painted into it and before the compositor had been told to
honour its transparency. That gap was 1315 milliseconds.

Deskwarden now creates that window hidden, makes it see-through and takes it out
of screen captures while nobody can see it, and only then puts it on screen. The
same measurement of the same route, before and after: eighty consecutive samples
of a solid white screen, then none.

### Deskwarden gets out of the way while it scans your screen

Choosing **Scan the code on my screen** used to leave the Deskwarden window
sitting exactly where it was -- on top of the screen it was about to read. The
scan itself coped, because the window is taken out of the picture before the
capture, but you did not: if the scan could not find a code and asked you to
drag a box around it, it was asking you to point at something Deskwarden was
covering. And when the scan *did* find a code and drew a ring around it, the
ring could be behind the window too.

Deskwarden now minimises itself for the length of the scan and comes back to
the front the moment it is over -- however it ends: a code found, no code
found, several found, Escape, the close button, or the window going away under
it. It minimises rather than hides, so even in the worst case it is one taskbar
click away, and its taskbar button, its place in Alt-Tab and everything else
about a minimised window are exactly what they are when you minimise it
yourself.

Two smaller things follow from it. The keyboard stays with the scan overlay
while Deskwarden is down, so **Esc** still cancels. And the ring around a code
that was found waits for the window to finish getting out of the way before its
half-second starts, so you get the whole of it rather than whatever is left.

### The screen-scan overlay is lighter, so you can see your own screen through it

The dimming that falls over the desktop while you pick a region was too heavy:
*"don't do hard overlay - needs to be transparent enough"*. It let 32% of your
screen through, which is what the design specifies -- but the design draws its
example over a bright white desktop, and over a real one the same wash reads as
nearly black. It now lets 55% through, so the window you are pointing at is a
window you can still read.

### A Send can last three months, a year, until a date you pick, or forever

The expiry choice on both Send forms offered four answers -- one hour, one day,
seven days, thirty days -- and stopped there, because the server behind them
refused any deletion date more than thirty-one days out. That ceiling was never
a rule about sharing; it was a cloud quota copied into a self-hosted server that
has no quota, and it made "keep this for the quarter" impossible to say.

There are now nine answers: **1 hour, 1 day, 7 days, 30 days, 3 months, 6
months, 12 months, a date you pick, and Never.** Months are real calendar months
-- three months from the 31st of January is the 28th of February, not ninety
days later.

**Never means never.** A link with no end date keeps working until you delete
the Send. It is a choice like any other on the list, in the same control, one
press away: a password shared with someone in your own house is wanted again
next month, and re-making the link every thirty days is not the safer answer,
just the more tedious one. The line under the picker says plainly that the link
has no end date and what ends it.

**A date you pick opens a calendar.** It shows one month at a time, with the
days outside the next twelve months drawn but not offered, so there is no way to
name a date that does not exist or a date that will be refused. A picked day
lasts until the **end** of that day, in your own timezone -- so picking today
gives you the rest of today rather than a link that was already dead when you
copied it.

**The control itself changed shape.** Nine answers will not fit in a row of
cells inside the export window, so the expiry row is now a dropdown: one box
that states the answer in force, the same width whatever that answer is. It is
part of the design system rather than a one-off on this screen, so the next
screen that needs a list of answers has one to use.

### "Browse" matches the button beside it

In the **Matched app** section of the item editor, the two buttons under the
program-file box -- "Choose a running app..." and "Browse..." -- were not the
same control. Browse was drawn with a plain button rather than the app's own,
so it came out in a lighter weight and a few points shorter than its
neighbour, its bottom edge stopping above the line. Three of the four things
you could see about it already matched by accident, which is why it read as
emphasis rather than as a mistake. It is the app's button now, at the app's
height, and the pair sits on one line.

### The keystroke builder and the send confirmation wear the design system

Three things on the two screens that stand between a keystroke sequence and a
real password had been drawn by hand instead of with the controls the rest of
the app uses.

**Steps / Template is one switch now.** The pair of buttons at the top of the
keystroke builder had become two separate boxes with the current one shaded
faintly. It is the same control the backend picker and the record windows use:
one pill with two positions, and the view you are looking at filled in solid.

**Hold Space to send is the button it should always have been.** On the card
that appears before a sequence types a real password, the hold bar was drawn in
the palest blue in the palette -- lighter than the two grey answers beneath it,
so the one control on that card that actually sends was the quietest thing on
it. It is now the solid blue this app gives to the action a window is for, in
white, taller than the two answers under it, and it fills in a darker blue as
you hold.

**The password step is in red.** That same card listed the step that types your
password in exactly the same grey as the Tab above it. It now sits in its own
tinted box in the one red this app uses for nothing else, so the step you need
to notice is the step you notice.

### A Send can now carry a password, a view limit, and an hour-long life

The window that shares a record -- and the one that shares a scrap of text --
now has an **Access** block under the list of fields, with three controls that
were part of the design from the start and had never been built.

**A password on the link.** Type one and the link asks for it before it shows
anything; leave the box empty and it does not. There is no switch to turn on
first: an empty box is off. The password is never sent anywhere in the clear --
your PC turns it into a proof that you knew it, and only the proof travels.

**A view limit.** Type a number and the link stops working after that many
opens. Leave it empty and it works until it expires. The count is enforced by
the server rather than by this app, so the limit holds against anyone who has
the link, not only against people opening it in Deskwarden.

**Shorter lifetimes.** The link could last one, seven or thirty days. It can
now last **one hour** as well, and the line under the picker tells you the time
of day a short link dies rather than only the date. Nothing about the existing
three choices moved: a link set to seven days still dies at the same moment it
always did.

Three more things the design drew are deliberately not here, and each is a
decision rather than an oversight. A **recipient address** and an **only this
address can open it** switch are one feature on the wire -- a Send that mails
a one-time code before it opens -- and no server this app talks to implements
it; a switch that said the link was locked to one person while anybody holding
it could open it would be worse than no switch at all. **Tell me when it is
opened** is not something a Send can do; the only way to build it would be this
app checking on a timer while it happens to be running, which is not what the
switch would appear to promise.

### The two record windows look like each other again

The window that imports a record from a link had been left behind when the one
that sends a record was tidied up: its two buttons were the same plain grey as
each other, so nothing on the card said which of them was the one it was for,
and its **Create a second item / Replace the existing one** question was drawn
as two identical boxes with the chosen one shaded very slightly.

Both are now the same controls the rest of the app uses. **Import into my
vault** is the filled blue button and **Fetch** the outlined one beside it, and
the replace question is one control with two positions, with the answer you
picked filled in solid. That last one matters more than it looks: replacing is
the only press in this feature that destroys something you already had, and it
is now impossible to miss which way it is set.

### "Scan a region" dims the desktop instead of covering it

Choosing **Scan a region** when adding a one-time code opened a solid black
screen. The dim that was supposed to let your desktop show through was there
all along; the window was simply never told to let anything through.

Two things had to happen on the frame that window first appears -- one that
makes it see-through, and one that keeps the overlay's own dim out of the
picture it takes. Both were being done a couple of frames too early, before
the window existed, so both quietly did nothing and were never tried again.
They now wait for the window.

The second of those is why a box dragged around a code could come back with
"No code in that region" for a code that was plainly on screen: the picture
was taken through the dim.

Deskwarden's log now records whether each of those two went through, so a
future report of this does not have to be guessed at.

### Dialogs can be moved out of the way

Every card that opens over the vault window -- the delete confirmation, the
folder editor, the icon picker, Preferences, the Send and import forms, the
"Add a one-time code" card, the export and revoke reports, and the launch
confirmation -- was pinned to the middle of the window, which is awkward when
the thing you need to read is behind it.

**Drag one by its header** and it moves. The pointer turns into a hand over
the strip that can be grabbed, so you can see where that is. Everything else
about these cards is unchanged: the rest of the window stays dimmed and still
ignores clicks, Escape still closes the ones that took it, and every button
and field inside the card works exactly as before.

A card cannot be pushed off the edge of the window, so it can always be
dragged back and its close button is always reachable -- and if you make the
window smaller, a card parked near the edge comes back in with it. A card
always opens in the middle again: where you dragged it last time is not
remembered, so a dialog is never somewhere you have to go looking for it.

The one notice that does **not** move is the short confirmation that appears
along the bottom of the window after a Send is created. That is a passing
message rather than a card you work in, and it leaves on its own.

### The keys the "Add a one-time code" picker draws now work

The picker for adding a one-time code shows a key on the right of every
route: a return symbol on the first, and a number on the rest. Only the
return key did anything, and it could overrule a row you had just clicked on
the same moment.

Pressing **Enter** or **1** now takes the first route, **2** the second,
**3** the third and **4** the fourth, and a row you press with the mouse
always wins over a key pressed at the same time. The keys act only on this
picker -- never while you are typing a secret into the form, and never while
the screen scan overlay is up -- and only on their own, so Ctrl+Shift+2, the
chord that opens this card, still does just that.

### The webcam route can read a code again

Adding a one-time code by **webcam** did not work. The camera switched on,
its light came on, and after eight seconds the card said *"That camera sent
no picture"* -- from a camera that had by then sent seventy of them.

Windows reports a camera's picture size as a single number with the width
packed into one half of it and the height into the other. Deskwarden was
unpacking the height without discarding the width's half, so a 1280x720
camera was recorded as being 1280 wide and about five and a half trillion
tall. Every picture that arrived was then measured against that and thrown
away as the wrong size, and a route that drops every picture is
indistinguishable, from the outside, from one that never gets any. Fixed,
and pinned by a test carrying the real number the camera produced.

Verified against the camera that reported it: 742 pictures over 75 seconds,
steady, with no drop-outs.

### A camera that fails now says which way it failed

Every call Deskwarden makes to open a camera used to throw away the reason
it failed, so a camera that refused the picture format, a camera another app
was holding and a camera with a cap on the lens all produced the same
sentence and left nothing behind to tell them apart -- which is why the
fault above went unexplained for a release. All of them are now written to
`deskwarden.log`: the camera's name, what was asked of it, and what Windows
answered. No picture from a camera is ever logged.

A camera **another program is already using** now says so, instead of
claiming it sent no picture. Three more things the route got wrong are also
fixed: a camera that changes its picture format mid-stream is followed
rather than read at the old measurements; a read that reports an error is
noticed instead of being retried forever; and a camera that ends its stream
without ever having sent a picture says it sent no picture, rather than
saying it stopped, which is advice about a different problem.

Pictures that arrive but cannot be read are now counted and complained about
in the log, so the next fault of this shape names itself in one line instead
of looking like silence.

## 0.15.21 - 2026-09-10

### The Send screens use the app's own buttons again

The two screens that publish a Send -- **Send a record**, and the **New
Send** composer on the Sends screen -- each ended in two buttons that looked
identical: same fill, same outline, same size, differing only in the colour
of their words. The button that publishes a public link and the button that
throws the draft away read as a matched pair. Both footers now carry the
same pair every other form in Deskwarden does: a filled blue button for the
thing the form is for, an outlined one for the way out.

**How long the link lasts** was three separate buttons side by side. It is
now the one joined control the rest of the app uses for a multiple choice,
with the chosen span filled in. While a Send is being published the control
stays readable rather than greying out the answer you picked.

**Send a record** also says more about what it is about to send: the record
is named properly, with its own tile, under a heading that says it is the
record; and the tick list is one boxed list with a running count beside it
-- "2 of 5 fields" -- instead of five loose tick-boxes.

## 0.15.20 - 2026-09-10

### Windows appear finished, and the screen scan shows your desktop again

**"When loading there is some white box first and it blinks a few times."**
That was Windows showing each new window painted with its own background
while Deskwarden was still building it -- and because signing in opens the
card, then the spinner, then the vault, it happened three times in a row.
Every window now stays out of sight until it has actually drawn itself, so
it appears finished rather than assembling.

**Scan a code on my screen** showed a solid black screen instead of your
dimmed desktop, with no way to see where to drag the box. The overlay was
being handed an opaque window and filling it in before it ever got to the
dimming. It is see-through now, the way it was meant to be: your desktop,
dimmed, with the region you drag shown at full brightness.

### The one-time-code picker reads any ordinary picture

**Open an image file** used to read PNG and nothing else, and said so; a
screenshot saved as a JPEG or a photo off a phone had to be converted before
Deskwarden would look at it. It now reads **PNG, JPG, GIF, BMP, WebP and
ICO**, the file dialog offers all six, and the decoding still happens on this
machine with the picture's pixels wiped as soon as the code is read.

### Scan a one-time code with a webcam

**Use a webcam** was drawn on the *Add a one-time code* picker and did
nothing, with a line under it saying so. It works now: point a camera at
the QR code on a phone or on paper, watch the live preview, and the code is
read the moment it can be. It lands on the same confirmation card every
other route lands on -- what was extracted, with a live code and its
countdown -- and **nothing is saved until you press Save**.

The camera is off unless you open that screen, it is switched off again the
instant you leave it, and if you have more than one you are asked which --
none of them switched on until you pick. Every picture is read on this
machine and thrown away; nothing is recorded and nothing is sent anywhere.
`PRIVACY.md` has the long version, under **The camera**.

### The screen scan finds the code by itself

**Scan the code on my screen** -- the row that used to read *Scan a region of
my screen* -- no longer begins by asking you to drag a box. Choosing it looks
at every monitor you have and reads the QR code sitting on it. If there is
exactly one, Deskwarden **shows you the one it found**: the screen dims for a
moment, a blue box and a tick appear around the code where it is sitting, and
then you land on the confirmation card with what was extracted, a live code and
its countdown. **Nothing is saved until you press Save**, exactly as before.

The box is still there for when the scan cannot answer. If no code was found
-- it is very small, or low-contrast, or half-covered -- the dimmed overlay
opens as it always did. So does it if there is more than one code on your
screen, because two codes are two different secrets and Deskwarden will not
guess which you meant. Either way the overlay's bottom bar now says which of
those happened, so a full-screen dim never arrives without a reason. Its
**Whole screen** button can be clicked as well as pressed with `A`, so you can
ask for another look after closing a window or moving one out of the way.

Deskwarden's own window is taken out of the picture for the length of the scan
and put straight back afterwards, so the vault window cannot hide the code
from the very scan you asked for, and your own screenshots and screen sharing
are left exactly as they were. What the scan captures is read on this machine
and thrown away: it is never shown on screen, never written to disk and never
sent anywhere.

## 0.15.19 - 2026-09-09

### Shortcuts, on a page of their own

Preferences has a **Shortcuts** page, and the fill shortcut has moved onto
it from General. It can be changed now -- click the chord and press what
you want, Backspace to clear it, Esc to leave it alone.

Four new shortcuts sit beside it, each acting on the window in front of
you without asking anything first: **type the username**, **type the
password**, **type the one-time code**, and **run the item's saved
sequence**. They default to CTRL+ALT+U, P, T and S. With nothing matched
they do nothing at all -- CTRL+ALT+B is still the one that asks about the
window.

A shortcut another program already holds shows as unavailable on its own
row, with the reason, and starts working by itself if that program lets
it go. Nothing is silently rebound.

### "Fetch site icons from the sites themselves" now falls back

With that setting on, Deskwarden asked each site for its own icon and
stopped there -- so a site that does not keep one at the usual address
showed no icon at all, and nothing said why. It now asks the icon service
about the ones the site itself did not answer.

Addresses on your own network are unchanged: they are always fetched
directly, whatever the setting says, because an icon service on the
internet has no route to them.

### Deleting an item asks first, in a window that says what will happen

Delete used to confirm itself inside the menu: the entry changed to
"Delete? Click to confirm" for three seconds and you clicked it again.
It now opens a small window naming the item and saying where it goes --
to the Trash, where you can restore it, or, for **Delete forever**,
nowhere at all. Cancel or Esc backs out.

If the backend refuses the delete, that window stays open and says so.
Before, it simply disarmed itself, which looked exactly like a click
that had not registered.

The item you deleted was open in the detail pane, so the pane closes and
nothing opens in its place. It used to jump you to whichever item took
the deleted one's spot.

### Site icons from a server of your own with its own certificate

Preferences → View → **Trust any certificate on your own network**, under
"Fetch site icons from the sites themselves". Off by default, and it does
nothing until that row above it is on.

A self-hosted box on your LAN usually serves a certificate this PC has no
reason to trust, and until now that fetch simply failed and the row kept its
monogram with nothing saying why. With this on it goes ahead.

It applies to addresses on your own network only — 192.168.x.x, 10.x.x.x,
localhost and the rest — and only to icons. Certificates are still checked
for sites out on the internet, and for everything else Deskwarden does.

### An item's icon can be one you choose

Right-click an item and choose **Select icon...**. Point it at a picture
on disk or at an address to fetch one from, and that is the icon the item
wears from then on -- ahead of the one its site offers and ahead of
anything already cached. It is offered on every item, not only on logins:
a secure note has no site, which is why giving it a picture is worth
something.

A picked picture is resized to the size the list draws and re-encoded, so
what is stored is the picture and nothing else -- no camera data, no
colour profile, none of what a file off your disk might otherwise carry
into a field that syncs. Files above 2 MB are refused, and so is anything
that does not decode as an image; nothing is written when a pick is
refused.

**Use the automatic icon** appears under it once an item has a chosen
one, and puts the item back the way it was. **Refresh icon** stays
available for an icon you gave an address for and disappears for one you
gave a file -- there is nothing to re-fetch.

### An icon you don't like can be asked for again

Right-click an item and choose **Refresh icon**. Deskwarden forgets the
picture it has -- on disk, on screen, and on the server that fetched it --
and goes and gets another one.

Site icons could get stuck. A server that failed to find one once could
keep saying so for a week, and Deskwarden's own copy never expired at
all, so an item that came up with a monogram tended to stay that way. A
site that changes its logo had the same problem in reverse.

### Editing one item no longer downloads the whole vault

Renaming an item, starring one, or dragging one into a folder made
Deskwarden fetch **every item in the account** first, and so did reading a
single item the window did not already have. On a self-hosted server
billed by rows read, one such gesture cost about as much as opening the
vault -- roughly 3,400 rows -- and a day of ordinary editing was enough to
exhaust the account's daily allowance, after which the server answered
every request with an error.

Deskwarden now asks for the one record it is about to change, which is one
row, and asks for it from an address it was already writing to. Loading a
vault, a folder list, the trash and the archive are still whole-vault
questions and still cost one fetch each; nothing else does.

Saving is also slightly safer than it was: the copy an edit is checked
against is now read immediately before the write instead of coming out of
a whole-vault snapshot, so "the client copy of this item is out of date"
has one less way to happen.

### One-time codes no longer wear the server out to say what they already knew

"Unavailable right now -- couldn't reach the vault to get the current
code", a few minutes after opening a window whose vault had loaded
perfectly well. Selecting an item with a one-time code made Deskwarden
fetch **the entire vault** once a second, for as long as that item stayed
selected -- around a megabyte each time on a large account -- until the
server started answering 503 and the code row gave up.

None of that traffic carried a code. Deskwarden computed the code itself
at the end of it, from a seed already on screen. It now computes it from
the copy it is already showing, with no request at all. Seeds it cannot
read on its own -- Steam's, and anything using a setting this app does not
understand -- are still asked for, so nothing that showed a code before
stops showing one.

Those remaining seeds are now asked for **once per code**, at the moment
the code actually changes, instead of once a second: an hour of one on
screen is 120 requests where it used to be 3,600. Deskwarden also stops
asking entirely while its window is minimised or completely covered by
another window -- but not merely because you clicked into your browser to
type the code, which is the whole point of having one. And when the server
does start failing, it is asked progressively less often, down to once
every four minutes, rather than being hammered at full speed for as long
as it stays down; the first answer that works puts it straight back to
normal.

Cards set to a sixty-second code no longer count down from thirty twice.
The countdown, the bar beside it, and the refresh behind both now follow
the card's own period: the bar on a sixty-second card used to empty
halfway through the code's life and then sit at nothing while the code was
still perfectly good.

### Site icons that were being thrown away

An icon file can hold several sizes, and Deskwarden took the largest --
usually 256 pixels square -- then threw away nine tenths of it to fit the
row. It now takes the smallest one that is still big enough, so the
picture you see is the one the site drew at about that size.

Icons that are simply blank are treated as missing rather than as icons.
Some servers answer "no icon" with a fully transparent image, and
Deskwarden was accepting it, remembering it, and showing you a monogram
without ever saying why -- including on later launches, from the copy it
had kept.

### Smaller things

* "Setting up your vault..." and every other sentence on a loading screen
  are set in the ordinary text weight. They were all in the heavier one
  meant for buttons and headings.
* "Fetching..." in the one-time code row sits on the same line as the
  code that replaces it, instead of a few pixels above it.
* A masked password sits beside its label with an ellipsis when the pane
  is narrow, instead of wrapping to a line of its own while the username
  above it elided. Cutting a row of bullets short loses nothing; a
  password you have revealed still gets the second line.
* The sentence explaining that an item is in the Trash sits on a white
  tile, like everything else the detail pane says. It was drawn straight
  onto the pane, against the window edge.

## 0.15.18 - 2026-09-08

### Saving an item works again, and so does starring one

"Couldn't save your changes ... the vault backend refused the write", from
a server saying your copy was out of date. It was not. Deskwarden was
sending back a stale claim about which version of the item it was editing
-- a field the server had handed it, which it repeated without ever
updating. It now sends the version it read a moment earlier, from the
sync it makes immediately before every write.

Two earlier releases aimed at the wrong field, because the server's
message names none. A refused write now records which fields the request
carried, by name, so this cannot be guessed at a fourth time.

### Signing in through the window unlocks the tray at the same moment

The vault window would come up with all your items while the tray behind
it still believed the vault was locked -- CTRL+ALT+B answering "the vault
is locked" over a vault open on the same screen -- until you closed the
window. On accounts served directly over REST the window never told the
daemon it had signed in, because it needed nothing from it. It does now,
and the two come back together.

The same gap after locking and unlocking is closed with it: a window that
signs in restores the tray's own copy of the vault, not just the record of
which account you are on.

### Deskwarden no longer disappears when the fill shortcut has nothing to offer

Pressing CTRL+ALT+B on an app with no matching item could take the whole
of Deskwarden with it -- tray, vault window and unlocked session -- with
nothing left behind to say why. A card that had no text to draw asked
Windows to draw it anyway, from inside a window procedure, which ends the
process outright.

Every card in the app now goes through one place that will not do that,
and a test refuses to let a new one be written any other way.

### A server that could not be reached no longer reads as one that refused

When your vault server was briefly unavailable, Deskwarden said your
change had been "refused" -- which reads as "there is something wrong with
what you typed" rather than "try again in a minute". It now says the
backend couldn't be reached, and keeps saying that nothing was written and
your edits are still in the form.

### Previous passwords sit beside their date instead of below it

A long entry in PREVIOUS PASSWORDS dropped its value onto a line of its
own rather than ending in an ellipsis beside the date, as every other row
in the details panel does. It now does the same as the rest, except on a
pane too narrow to show a readable amount of it.

### The sidebar's scroll bar sits beside its rows

It was drawn on top of the rows' right edge, and stopped short of the
panel's own edge -- where the item list's sits neatly outside its tiles.
The rail keeps the same row width and the bar has a lane of its own now.

### Smaller things

* A release carries the installer and nothing else. The bare
  `Deskwarden.exe` beside it had no Start Menu entry, no autostart, no
  uninstaller and no version the updater could move forward.
* A crash now writes what happened to the log. Deskwarden has no console,
  so until this one a failure could end the app leaving nothing at all
  behind -- which is exactly what the fill-shortcut crash above did.

## 0.15.17 - 2026-09-06

### Locking the vault leaves Deskwarden in the tray

Locking -- the Lock button, the idle timer, or Windows reporting that you
had walked away -- used to be answered with a sign-in window drawn by the
tray itself. Nothing appears now. Deskwarden stays in the tray with the
vault shut, CTRL+ALT+B keeps working for the things that do not need it,
and the sign-in card is waiting the next time you open the vault.

The stored master key is deleted along with the session, which is what
makes that next window ask for your master password rather than opening
straight onto your items.

### The vault window always opens in a window process of its own

One route was left by which the tray could draw the vault itself: an
account whose stored master key was missing was judged unable to open in a
separate process. It can, so it does. Nothing in the tray process draws any
more, which is where its memory goes when it does -- the graphics driver it
maps is only given back when the process exits.

### Choosing the built-in client sticks

Signing in on the built-in client and then reopening the app could spend
the whole of startup probing a port nothing was listening on, and end with
"your vault could not be loaded". Preferences was writing a guess back onto
the account: it carried the choice as a plain yes-or-no with no way to say
"this window was never told", so a launch with no account list filled it in
with the wrong answer. It can say so now, and a window that never touched
the setting leaves the account alone.

### Saving an item works again, and so does starring one

"Couldn't save your changes to ... -- the vault backend refused the write",
with the server saying your copy was out of date. It was not: Deskwarden
re-reads the item from the server immediately before every write, and was
then quoting a version stamp from whenever the window happened to open
rather than the one it had just fetched. It quotes the fresh one now.

The previous release answered the same refusal on the star by not quoting
a stamp at all. That was the wrong half of the fix -- the server wants
one, it just has to be current -- and it is what made saving fail.

A refused write now records which fields the request carried, by name, so
this class of refusal does not have to be diagnosed from the message
alone a third time.

### Masked values are cut short too

The previous release cut long website addresses with an ellipsis before
they ran under their shortcut. Passwords and anything else on a stacked row
were still painted straight through theirs. They are cut now as well.

### Smaller things

* 184 messages across the app had lost their line breaks in an earlier
  edit and were being shown with runs of spaces in the middle of a
  sentence -- including both explanations on the Sends screen.

## 0.15.16 - 2026-09-06

### Signing in on a fresh install works, whichever client you choose

Choosing "use the built-in client" on a new install still tried to run the
official Bitwarden CLI, and said it was missing. Four separate things had to
line up for that choice to reach the sign-in, and none of them did on a
machine with no account on it yet. They do now: picking either client signs
you in, and the vault loads afterwards instead of reporting that it could not
be read.

### Adding to favourites no longer fails on a self-hosted server

Starring an item could be refused with "the vault backend refused the write",
and the server's reason was that the client's copy was out of date -- when it
was not. Deskwarden was quoting the server's own change timestamp back at it,
which a server can only read as "I have seen this version". It no longer
sends it, and the server keeps the authority it always had.

### Long values are cut with an ellipsis instead of running under their shortcut

A website address longer than the row it sits in was painted straight through
the CTRL+SHIFT+U beside it. Values are now cut short with an ellipsis before
they reach the shortcut, on every row of the details panel.

### General has become General, View and Lock

The General page had grown to cover three separate subjects. It keeps
autofill prompts and the fill shortcut; what the vault window draws (item
icons, brand marks, TOTP secrets) is now **View**, and when Deskwarden locks
itself is **Lock**, with the switch and the timeout finally on the same page.

### Smaller things

* The server picker on the sign-in card is a proper dropdown: the list is the
  width of the field, the selected row is highlighted edge to edge, and the
  rows have room to breathe.
* "Sign in with an API key" sits on the same line as the server picker, and
  responds to a click again.
* Preferences draws its in-card section headings the way the rest of the app
  does -- Local API was the page where that was most obvious.
* Deskwarden appears as `Deskwarden` in Task Manager from the moment it
  starts, rather than switching from lowercase a second later.

## 0.15.15 - 2026-09-05

### Signing in really does keep the tray small this time

0.15.14 said the first sign-in after installing had moved out of the
background process. It had, but only for a machine with no account on it at
all -- which is almost never the case by the time you sign in again. If your
account was already known and the official Bitwarden CLI was not installed,
the background process still drew the window, and still held on to about
40 MB of graphics memory for the rest of the session.

The window that asks for your master password now always opens in a process
of its own. Double-clicking Deskwarden starts the tray, the tray sees that
nobody is signed in, and the tray opens the window: measured here, 19 MB for
the tray and everything else in the window's own process, which gives it all
back when you close it.

A missing CLI is no longer a reason to refuse the window either. It never
needed to be -- that window is where Deskwarden offers to install the CLI for
you, or to switch the account to the built-in client.

### Item-type icons are slightly smaller than website icons

The drawn icons for notes, cards, identities and SSH keys are 20px against a
website icon's 24px. They are outlines rather than filled artwork, so at a
matching size they took up the same room while looking heavier than the real
icons beside them.

## 0.15.14 - 2026-09-04

### The first launch after installing no longer costs the tray 40 MB

Signing in for the first time drew the sign-in window inside the background
process instead of in a window process of its own. Once a process has drawn
anything, Windows does not give the graphics memory back until it exits -- so
the tray stayed at around 59 MB for the rest of the session, and closing the
window to the tray reclaimed none of it.

The first-run sign-in now opens in its own process like every other window,
and the tray goes back to the roughly 19 MB it is meant to sit at once you
close it.

### Item icons are larger, and sit on nothing

The tile behind an icon was filled with grey, so every icon and every pair of
initials sat on a small square inside its own tile. The grey is gone: a tile
is now just a thin outline, in the list and in the details panel alike.

The tile itself is larger, at 40px, with website icons and item-type icons
both drawn at 24px inside it, and initials at 16px. Website icons and drawn
icons are the same size for the first time -- a secure note and a website now
read at the same weight in a column of results.

### The details panel fills its side of the window

There was a grey band around the whole details panel, most obvious on a small
window, where it took a noticeable share of the space the panel had. The
panel now reaches the edges of its half of the window.

### The version tells you whether it came from a release

Builds made between releases now carry a `-dev` suffix -- `0.15.15-dev`, say.
If the About line in Preferences shows one, that build is not a published
release, and there may be a released version with the same number.

## 0.15.13 - 2026-09-04

### Notes, cards, identities and SSH keys have icons of their own

A vault is not all logins. Everything without a website used to wear the same
grey square with two letters in it, so a page of notes, cards and identities
all looked alike at a glance.

Each kind now has its own drawn mark: a written page for a secure note, a card
with its stripe, a head and shoulders for an identity, a key for an SSH key.
Logins keep their letters, because a login's name is a brand and its initials
say something. A site's real favicon still wins wherever there is one.

### Website icons are one size, centred, and no longer blurry

Favicons were drawn at whatever size the site happened to serve, so a list of
them was ragged — some filling the tile edge to edge, some lost in the middle
of it — and small ones were stretched to fit and came out soft.

Every icon is now drawn at the same size in the middle of its tile, with the
same space around it on every row. Icons that ship with empty space baked into
them are trimmed first, so what gets centred is the artwork you can actually
see rather than the file it arrived in.

### The details panel slides in instead of appearing

Opening an item from an empty panel now slides the details in from the right
edge, and closing it slides them back out. Clicking between items while the
panel is already open changes the contents in place, with no animation — the
movement marks the panel opening or closing, not every click.

### Searching your vault from the autofill card no longer costs the tray 40 MB

When autofill found nothing for an app, its card offered *Search vault* — and
that one button opened the vault window inside the background process instead
of in a process of its own. It was the last ordinary door that did.

The reason was the search term. Everything the background process tells a
window it starts goes on a command line, and command lines are readable by
every program on your PC; the name of an app you are signed into does not
belong there. The term now travels in a file in Deskwarden's own settings
folder, which nothing else can read, so that door opens a window the same way
every other door does.

The tray keeps the roughly 19 MB it is meant to sit at, and stays clickable
while the window is up — searching from the card used to freeze the tray icon
for as long as the vault stayed open.

### A window that fails to open now says so

If Deskwarden could not start the process that draws the vault window, it drew
one in the background process instead. That was a poor trade: it spent the
graphics driver, permanently, on a failure that is usually momentary — and it
froze the tray for as long as the window stayed up.

Deskwarden now tells you it could not open the window and leaves the tray
working, so *Open Vault* can simply be tried again.

### The vault window says why it did not open

Opening the vault could do nothing at all — no window, no error, no dialog.
The window runs in its own process, and when that process could not read the
vault it exited quietly; the only trace was a line in the log file. Five
different failures shared one exit code, so even the log could not always say
which.

Each cause now carries its own code home, and Deskwarden puts it on the screen
with the one thing you can do about it: a missing vault key, a missing server
address, a missing sign-in, a missing Bitwarden CLI, or an unreadable settings
folder.

### Signing in to your own server no longer costs the tray 40 MB

On an account served by the built-in client, the sign-in card now opens in the
same short-lived process as the vault window rather than in the background one.

This matters because of how graphics drivers work: the first window a process
draws maps the OpenGL driver into it, and closing the window does not give that
memory back — only ending the process does. Deskwarden's background process is
meant to sit in the tray at about 19 MB, and it did, right up until the launch
where it had to ask for your master password. From then on it held roughly
59 MB for as long as it ran, whether or not a window was open.

The window that asks now exits when you close it, and takes the driver with it.
The background process stays a tray icon, on every launch, signed in or not.

**Accounts on the official Bitwarden CLI are unchanged for now.** That sign-in
produces a session token the background process itself has to start `bw serve`
with, so it still happens there; moving it needs a different mechanism and is
being done separately.

### Switching to the built-in client no longer strands the account

The built-in client reads your vault with a master key kept on this PC, and
that key is written only by a sign-in taken through Deskwarden. An account that
switched to the built-in client — or whose sign-in did not leave a key behind —
had nothing for the vault window's process to read, and that process could not
ask for a master password.

It can now: the window opens on a sign-in card, stores the key, and carries on
into your vault, which finishes the switch without the background process ever
drawing anything.

### The tray icon no longer disappears while you sign in

On a launch that needed your master password, the tray icon was missing until
you closed the vault — the background process was busy being the window. It
builds the tray first now, so the icon, the fill hotkey and autofill are all
there while the sign-in card is still on screen.

## 0.15.12 - 2026-09-03

### "Restart to update" installs the update

Pressing it did nothing at all: no new version, no error, nothing in the
log. Deskwarden asked Windows to run the installer and Windows did — but
setup found Deskwarden still running, and because a silent install has
nobody to ask, it gave up without a word.

The window you press the button in is not the part of Deskwarden that setup
objects to. Deskwarden now stands the rest of itself down and waits until it
is really gone before starting the installer, and says so if it cannot.

**Every way this can fail now says why**, on the page and in the log. Before,
three of the paths through that button ended in silence.

### A downloaded update is not deleted while you are about to install it

Deskwarden clears abandoned downloads when it starts. It decided what was
abandoned from the file's name alone — so a restart while the Updates page
sat ready would delete the very installer that page was about to run.

The process that downloads one now holds a claim on it, and the clean-up
skips anything still claimed. Genuinely abandoned downloads are still
removed, at the same moment as before.

### The Updates page names the release once

It stacked the release's name three times above the notes. Now there is one
heading: the release's own.

## 0.15.11 - 2026-09-03

### Unlocking a self-hosted vault actually unlocks it

On a vault served by Deskwarden's built-in client, the **Unlock** button on
the locked screen ran Bitwarden's command-line program — against a profile
that was never signed in, on a machine that need not even have that program.
It could not succeed, and it never gave up: it showed an error and asked
again.

Unlocking now uses whichever client actually holds your vault.

### Sync, Sends and exporting no longer decide for themselves

Six things — Sync, exporting, and the four Send actions — each chose
between the two clients on their own, and each of those choices was a place
the choice could be forgotten. Every bug fixed in the last two releases was
one of them forgetting.

They now go through one place that makes that decision once. The other
nineteen vault operations already worked this way and have never had a bug
of this kind.

### A leftover from an old sign-in no longer wakes the CLI

An account moved to the built-in client, but still carrying a session token
from when it used the command-line program, asked that program a question at
every startup. It no longer does.

## 0.15.10 - 2026-09-03

### Opening your vault is about three times faster

On your own server, opening the vault window fetched and decrypted your
whole vault three times over — once for a readiness check that is only
meaningful for the Bitwarden CLI, once for the items, once more for the
folders. It now takes all of it from a single request.

If you turn on **Keep an encrypted copy of your vault on this PC**, the
window paints from that copy on its first frame and fetches nothing at all.

### Closing to the tray can be undone

With **Open the vault instantly** on, closing the window hid it correctly but
nothing could bring it back: the window was waiting to be raised only from a
frame that a hidden window never runs. Deskwarden thought it had reopened it.
The window stayed in memory, invisible and unreachable.

### Icons for machines on your own network

Deskwarden asked `/favicon.ico` and two other fixed paths. qBittorrent's web
interface serves none of them — it names its icon in its page instead, as
many self-hosted tools do. Deskwarden now reads that, for addresses on your
own network only, following only what the page declares and only on the same
address.

The icon code also had no logging at all, so a missing icon was silent. It
now records which address it asked and what came back.

### Smaller things

- The item type and folder can be selected and copied, like the title.
- **Open the vault instantly** no longer blames a settings change for closing
  the window; it says what actually does.
- A vault on your own server no longer retries a backend start every 30
  seconds for a backend it never had.

## 0.15.9 - 2026-09-03

### Unlocking your vault no longer asks which client to use

Unlocking a vault you are already signed in to put the "Which client should
open this vault?" question in the way — and worse, the unlock never
completed: the vault stayed locked and autofill stopped matching apps until
you used Sync.

That question belongs to a new sign-in and now only appears there.

### Sync works on your own server

The Sync button ran Bitwarden's command-line program even on an account that
does not use it, so it failed on every press. It now re-fetches your vault
from your own server, and only says it synced if that worked.

### Your Sends list opens

Listing Sends on a self-hosted account always failed with a lock message.
The credential it loads from disk has to refresh before its first request,
and this one call did not — so it asked your server with nothing and was
turned away. Creating and revoking were unaffected.

### Site icons for machines on your own network

An address like `192.168.1.5:8080` never showed an icon: icons are fetched
by your Bitwarden server, which has no route into your network. Deskwarden
now fetches those itself — and keeps the port, which it used to drop.

A new setting under **Show site icons** lets it fetch every icon that way
instead of asking an icon service. **Off by default**, because it means each
site you hold an entry for receives a request from your PC. `PRIVACY.md`
describes exactly what that discloses.

### Small things

- An item's title can be selected and copied like ordinary text.
- The two buttons in the client question are the same size.

## 0.15.8 - 2026-09-02

### The tray stays a tray

Signing in used to happen in the tray process itself, and the window it drew
held on to about 40 MB of graphics memory for as long as Deskwarden kept
running — long after you closed it. Worse, while that window was up the tray
menu, the fill shortcut and the app-matching all stopped: the tray was busy
drawing.

Signing in now happens in the window's own process, for both kinds of
account. The tray keeps its own memory, the menu keeps working while the
vault is open, and the shortcut keeps firing.

**Searching your vault from the fill overlay** did the same thing and no
longer does.

If opening the vault window ever fails, Deskwarden now tells you instead of
quietly drawing the window itself and keeping the cost forever.

One screen is still drawn by the tray on purpose: the one that appears when
the vault cannot be reached at all, which needs what it finds to stay where
the fill shortcut can use it.

## 0.15.7 - 2026-09-02

### Your own server needs no Bitwarden CLI, in every window

Three things still reached for that program on a self-hosted account using
the built-in client, and all three are fixed:

- **The vault window refused to open at all** without it, and told you to
  reinstall Deskwarden to get it back — which would not have worked, since
  setup stopped installing it in 0.15.1.
- **Exporting your vault and anything to do with Sends** reached for it from
  inside that window, and failed.
- The window and the background service each decided which client to use
  before being told which one you had chosen, so both assumed the CLI.

Deskwarden now settles that question once in every process it starts. There
are tests that count what actually runs and require zero.

### The memory figures are ones you can check

Every memory number shown in the app is now measured on the counter Windows
Task Manager shows in its **Memory** column, and says which state it applies
to. The tray is about **19 MB**; the vault window about **76 MB** while it is
open. A figure of "100 MB in a second process" appeared nowhere in any
measurement and is gone.

## 0.15.6 - 2026-09-01

### Your first sign-in is remembered straight away

After signing in for the first time, Deskwarden kept showing you as signed
in to nothing: **Settings** claimed you were using the Bitwarden CLI when you
had chosen the built-in client, and the account menu showed a long code
instead of your address. The vault itself was fine — only the record of it
was missing, and it was not written until you closed the vault window.

It is written the moment you sign in now.

### The Vault settings page follows the client you chose

**Which client opens this vault** is now a pair of named choices rather than
a switch for one of them, and the settings that only apply to the Bitwarden
CLI disappear when you are not using it.

Changing it takes effect the next time you sign in to that account — not
after a restart, as the old wording said.

### The sign-in question is shorter, and two of its warnings were wrong

It said the built-in client could not put a file in a Send, or ask for an
e-mail address before one is opened. Neither is a reason to choose one
client over the other: the Bitwarden CLI does not do those things here
either. Both claims are gone.

What remains is the honest comparison: about 21 MB of memory and no wait
after a restart, against about 118 MB and roughly 8 seconds — and the one
real cost, that the key unlocking your vault is then kept on this PC.

## 0.15.5 - 2026-09-01

### Signing in asks which client should open your vault

On a **self-hosted** server, signing in now asks whether to use Deskwarden's
built-in client or Bitwarden's official CLI, and says what each one costs
you. It asks every time, with your last answer already selected, so changing
your mind is one click rather than a hunt through Preferences. Either answer
takes effect on that sign-in.

On **bitwarden.com or bitwarden.eu** there is no choice to make — those
servers need the CLI — so it tells you what it is about to install
instead of asking.

### A window that cannot open now says why

Switching to the built-in client could leave the vault window silently
failing to open: no window, no error, nothing in front of you. The tray and
autofill kept working, which made it stranger.

The window now opens anyway — and where it genuinely cannot, it says which
of the five reasons stopped it instead of exiting quietly.

## 0.15.4 - 2026-09-01

### Signing in to your own server really does not need the Bitwarden CLI

0.15.3 stopped one call to that program on this path. There was a second,
and it was the one that mattered: the sign-in itself. Typing a self-hosted
address on a machine without the program failed with **The system cannot
find the file specified**, because the sign-in was deciding how to
authenticate from what Deskwarden knew when it started — before you had
typed anything — rather than from the address you just entered.

It now decides from the address you typed. On a self-hosted server with the
built-in client, signing in runs no part of the Bitwarden CLI, and there is
a test that counts and requires zero.

## 0.15.3 - 2026-09-01

### Signing in to your own server no longer asks for the Bitwarden CLI

Typing a self-hosted address and pressing Continue failed with an error
about `bw config server` if you did not have Bitwarden's command-line
program installed — on the one path that is not supposed to need it. The
sign-in now only configures that program when it is the one serving your
vault.

Your server address is still recorded either way, so the account knows where
it lives.

### The "Bitwarden CLI is required" box shows its text

Signing in to bitwarden.com opened a box that was empty apart from **Cancel**
and **OK** — no heading, no explanation of what you were agreeing to. The
words were being drawn off the top of the window. They are on screen now.

### The fill shortcut is in the tray menu

The keyboard shortcut for filling is shown next to **Add app...**, so it is
there when you need it rather than remembered from Preferences. It is a
label, not a button: filling goes to whichever window is in front, and
opening the tray menu would make the tray that window.

## 0.15.2 - 2026-09-01

### Settings for one account no longer change another

If you have more than one account — say one on bitwarden.com and one on
your own server — opening **Settings** from the vault window could quietly
move the account you were using onto the other one's backend. It did not
need you to change anything: opening the panel and closing it was enough.

The panel was reading that one setting from a file shared by the whole
computer, left over from before the setting became per-account. It now reads
it from the account you are actually using, which is what the tray menu
already did.

If this happened to you, the fix is to set the option the way you want once,
under **Settings—Vault**. It will stay put now.

## 0.15.1 - 2026-08-31

### Deskwarden starts even when the Bitwarden CLI has gone missing

If you use bitwarden.com or bitwarden.eu and the CLI disappeared — your
antivirus quarantined it, a cleanup removed it, or an update went wrong —
Deskwarden refused to start at all. A message box said it could not start
its backend, and that was the end of it: no window, no way to sign out, no
way in.

It now offers to reinstall the CLI, in the same way it does when you first
choose a Bitwarden server — downloading it from Bitwarden and checking
Bitwarden signed it. If you decline, or it cannot be fetched, **the app
still opens** and says what is unavailable, instead of closing.

Autofill keeps working from your encrypted local copy while the backend is
unavailable, if you have that copy switched on.

### Uninstalling can take your data with it, if you want

The uninstaller now offers a checkbox: **Also delete all data and
settings**. It is off unless you tick it, so uninstalling for a reinstall or
a version change leaves your vault alone.

Leave it clear and your settings, signed-in accounts, the encrypted copy of
your vault and the key that unlocks it stay on this computer under
`%APPDATA%\Deskwarden`. The uninstaller says so on screen rather than
leaving you to wonder. Tick it and that folder goes, key included.

Either way, uninstalling now removes the rest of what Deskwarden put on your
PC: the Bitwarden CLI it installed for you, the folder it installed it in,
the entry it added to your PATH, the start-with-Windows entry, and its
cached site icons. A `bw` you installed somewhere else yourself is left
alone.

## 0.15.0 - 2026-08-31

The short version: if your vault lives on your own server, Deskwarden no
longer needs Bitwarden's command-line program to do anything. It is faster to
start, and there is one less thing installed on your PC.

### Setup no longer installs the Bitwarden CLI -- Deskwarden asks, then does it

Installing Deskwarden used to spend a wizard page, a minute of your time and
about 37 MB of your connection downloading the Bitwarden CLI, before you had
chosen a server that needs it. It does not any more. Setup copies the app and
finishes.

Instead, the first time you sign in to a Bitwarden server (bitwarden.com or
bitwarden.eu), Deskwarden tells you plainly that the official Bitwarden CLI is
required and asks whether to install it:

- **OK** downloads it from Bitwarden, checks that Bitwarden signed it, and
  installs it -- with a progress bar that names each step, not a spinner. It
  then tells you the version and size of what landed, and continues the
  sign-in you were already doing. You press Continue once.
- **Cancel** goes back to the server choice. Nothing is downloaded, because
  the question comes before the first byte.

It happens once, ever. A self-hosted server with the built-in client never
asks and never downloads anything, and a machine that already has a
Bitwarden-signed `bw.exe` is not asked either.

**What is checked, and what that is worth.** Bitwarden publishes no signature
file and no checksum file for the CLI; what their documentation calls a
checksum is GitHub's own per-asset digest, which arrives over the same
connection as the download. Deskwarden checks it, and it catches a corrupted
or truncated transfer -- but it proves integrity, not origin. The check that
proves origin is the Authenticode signature on `bw.exe` itself, issued by a
certificate authority that had to validate the name *Bitwarden Inc.* That is
verified before the file is installed, and the file is never executed --
not even to read its version. A download Deskwarden cannot prove came from
Bitwarden is deleted, and it is not retried.

If anything goes wrong, the message says which thing was required, that
bitwarden.com cannot be used without it, and that a self-hosted server can.

This also removes the second copy of a security check the app already had.
The installer verified signatures with PowerShell and kept its own
hand-maintained certificate-name parser "in sync by hand" with the app's.
Both are gone: Deskwarden now verifies Authenticode in one way, in one place.

Uninstalling still deliberately leaves `bw` and its `PATH` entry behind --
you may be using it independently of Deskwarden.

### Your own server is now the built-in client's, by default

A new self-hosted account uses Deskwarden's built-in client without you
turning anything on. Nothing is downloaded and no command-line program is
involved.

**Accounts you already have are not touched.** An account that exists before
this update keeps the backend it has today, whatever your settings said, and
keeps working exactly as it does now. There is no migration and nothing to
redo.

**The choice is now per account, not per machine.** You can keep a
bitwarden.com account served by the official CLI and a self-hosted account
served by the built-in client on the same PC, and switching between them
does not disturb either. Preferences shows the setting for whichever account
is active.

### Your own server needs nothing but Deskwarden

Deskwarden used to run Bitwarden's command-line program, `bw`, behind the
scenes — for your passwords, your Sends, your name in the window, signing in
and exporting. On a self-hosted server it does all of that itself now.

You will notice it as a window that opens straight away instead of pausing
for a couple of seconds, and as an app that no longer needs a 126 MB
companion program on disk.

**Using bitwarden.com or bitwarden.eu still needs that program.** Deskwarden
now offers to install it when you pick one of those servers, instead of
installing it for everybody at setup time whether they need it or not.

### Share a link, and open one

Creating and revoking a Send works without the companion program. So does
**opening** one — which matters more than it sounds: Bitwarden changed how
their servers hand out shared links, and the older program cannot open them
on an up-to-date server. Deskwarden can.

Sends that hold a file, or that ask the recipient for an emailed code, are
still not offered. They never were — but now Deskwarden says so plainly
instead of failing in a way that looked like the link was broken.

### Export your vault

**Export vault...** no longer needs the companion program either. The file is
the same file: a Bitwarden `encrypted_json` export, locked with your own
account key, which imports back into Bitwarden.

A plaintext export could previously be reported as an encrypted one. It
cannot now.

### The window comes back instantly

With **Keep the interface loaded** turned on, closing the vault window now
hides it rather than shutting it down, so the next click brings it straight
back. Settings you changed before closing still take effect — including the
case where a setting could not be switched on, which is still reported to you
rather than quietly recorded as on.

Minimising behaves exactly as it did.

### Settings show what applies to you

Settings that describe the companion program are no longer shown to people
who are not using it.

### The sign-in screen knows who you are

On a self-hosted account the sign-in screen used to say you were signed out
while your vault was open, and offer an email box it then ignored. It reads
your account now, and the server box opens on your own server's address
instead of Bitwarden's.

## 0.14.0 - 2026-08-30

### Keeping an encrypted copy on this PC no longer asks for anything

Turning that setting on used to stop Deskwarden starting at all: it wanted
Windows Hello every launch, and when the prompt did not appear it waited for
it forever, with no window and nothing in the log.

The copy is now protected the same way the key that unlocks your vault
already is — kept on this PC, protected by Windows. **No prompt, ever.** A PC
without Windows Hello can use the setting now, which it could not before.

**What that means, plainly:** anyone who can run programs as you on this PC
can read the copy, and so can someone who takes this disk and knows your
Windows password. That is the same protection your vault key already had, and
the same trade other password managers make when you tell them not to lock.
When it locks is still yours to choose, under **Lock the vault when you step
away**.

The setting's description said it was protected by a TPM chip. That stopped
being true and now says what actually gates the file.

**Your existing copy is rebuilt once** on first launch after updating, because
the old one cannot be opened with the new key. Nothing is lost — it is a cache.

## 0.13.2 - 2026-08-30

### Fixed

- **The whole app could vanish when you pressed CTRL+ALT+B on a window with
  no saved login** -- taking the tray, the vault window and an unlocked
  session with it, and leaving nothing in the log. Drawing a card with an
  empty piece of text read an invalid address and Windows killed the process
  outright. Not new in 0.13, but easy to meet.
- **The Updates page said it could not check for updates.** It was right:
  the window that draws Preferences had not been told how. Same for the
  Breaches page, which would have accepted a click and done nothing.

## 0.13.1 - 2026-08-29

### Fixed

- **The vault window could not load on a self-hosted account that talks to
  the server directly.** It showed "Your vault could not be loaded" after a
  long wait, over a vault that was perfectly reachable. The window had moved
  into its own process in 0.13.0 and kept asking for the vault through the
  Bitwarden CLI's local server -- which, on that kind of account, Deskwarden
  correctly never starts. It now reads through the same backend the rest of
  the app uses.

## 0.13.0 - 2026-08-29

### Two-step login works, and the Bitwarden CLI is no longer in the way

If your account uses two-step login, Deskwarden can now ask for the code
itself. Before this it could not, and said so: it told you to run
`bw login` in a terminal and come back.

It handles the three factors the Bitwarden CLI handles -- **authenticator
app, emailed code, and YubiKey** -- and for accounts using Duo or a
passkey, which the CLI cannot do either, there is now a **personal API
key** sign-in instead. That is the same escape hatch `bw login --apikey`
gives those accounts.

A wrong code no longer costs you your master password: the code box
clears and the password is not asked for again.

**On a server Deskwarden talks to directly, signing in no longer runs the
CLI at all.** It used to run `bw` first and only then do its own sign-in,
which is why a two-step account could never get in -- `bw` cannot answer a
second factor on its own, so it failed, and everything after it was
skipped.

### Locking Windows now closes the vault window

Since the vault window moved into its own process, locking your PC left
that window running with your vault decrypted behind the lock screen.
It now closes, on the same setting that governs locking (**Preferences →
Vault → Lock the vault when you step away**). With that setting off,
nothing changes -- the window stays, as it does today.

### The vault window opens in its own process

It used to be drawn by the same process that holds the tray icon, which
made that process load the graphics driver and keep it for the rest of
the session: **98.6 MB against 33 MB**. It also meant no tray icon at all
while the window was open. Both are fixed.

### Open the vault instantly (optional)

A new switch under **Preferences → Vault**. With it on, closing the vault
window hides it instead of ending it, so the next open is immediate. It
holds about 100 MB while the vault is unlocked, and it is **off by
default**. Locking, switching account or changing settings still close it
fully.

### Fixed

- An install created before the `--autostart` flag existed kept starting
  Deskwarden as if you had double-clicked it, which drew a window and
  loaded the graphics driver into the tray process on every sign-in.
  Existing installs now repair their own logon entry.
- The tray icon no longer disappears while the vault window is open.
- Five Preferences pages that had nothing on them are gone.

### For contributors

- The test suite is trustworthy again. It had been failing 27 to 54 tests
  a run out of 4160, with a different set failing each time, which meant
  a real failure was indistinguishable from noise -- a permanently red
  test hid in it for days. The mock HTTP server used by 209 test call
  sites is now hand-rolled rather than `mockito`, and the library suite
  runs green.
  **Known remainder:** twelve sites in `main.rs` cannot reach that seam,
  because it is `cfg(test)`-gated in the library and the binary is a
  separate crate. Those still produce 3-4 intermittent failures out of
  333 in the binary suite. Fixing it means a feature gate, not a rename.
- CI no longer runs the full matrix for documentation-only pushes, and
  pushes to `main` no longer evict each other's pending runs -- which had
  been silently skipping commits from the `compiles` job's range checks.

## 0.12.0 - 2026-08-28

### Your own scripts can read the vault, over a local API

Deskwarden can now answer HTTP on `127.0.0.1` so a program you write can
read your vault — a backup script, a deploy step, anything that needs a
password without a human typing it.

It speaks the **same API `bw serve` does**, so anything already written
against that keeps working with one change: it must send a key.
`bw serve` asks for no credential at all, and this does.

**It is off by default**, and while it is on it serves decrypted vault
items to any program on this PC holding a key. Turn it on under
**Preferences → Local API**, where you also mint keys.

Each key has a name, an optional expiry, and a scope: everything, one
category, or a single item — read, write, or both. A key is shown **once**
when you make it and never stored: the file keeps only a hash, so a copy
of it grants nobody anything. An empty scope grants nothing at all.

Start it with `deskwarden.exe --service`, or `--service installed` for a
service that stays up whether or not the app is open.

**Not built yet, and answered honestly rather than silently:** writes are
refused with `501` — the scope model accepts write grants, but no write is
performed. Signing in with a master password over the API is also `501`;
the service uses the credential the app already stores when you sign in,
and never asks for a master password itself.

### Settings about the vault are on one page, and the API has its own

**Preferences → Vault** now carries everything that decides how Deskwarden
reaches your vault: whether the `bw` CLI or Deskwarden's own client does
the decryption, whether the backend stays running, and the encrypted copy
on this PC. Those were spread over two pages.

Switching between `bw` and the built-in client now **asks first**, and says
what it costs: a restart and a fresh sign-in, plus — when switching back to
`bw` — that the stored vault key is deleted from this PC.

### Fixed: save-memory mode could stop the vault window loading

With **Keep the backend running** turned off, opening the vault could sit
for a minute and then show *Your vault could not be loaded* with nothing in
it. The backend was stopped whenever nothing needed it, and opening a
window did not count as needing it.

It does now, in both directions: opening the vault starts the backend, and
it is no longer stopped while a window is open.

This was worth fixing quickly because it was self-trapping — the switch for
that setting lives inside the window that would not load, so there was no
way back through the app.


## 0.11.1 - 2026-08-26

0.11.0 was tagged and never released: its build failed on three tests, so no
installer was ever published under that number. Everything below was meant for
it and ships here instead.


### Self-hosted vaults can skip the Bitwarden CLI entirely

If your vault is on your own server, Deskwarden can now talk to it directly
instead of running the official Bitwarden CLI in the background. Turn off **Use
official bw for crypto** on the Sync & account page and restart.

What that changes, on a 1,666-item vault:

- The background `bw` process is gone. It was holding about 118 MB.
- Opening the vault window settles in about 20 milliseconds instead of about
  200.
- Deskwarden does the decryption itself, which means the key that unlocks your
  vault is kept on this PC, protected by Windows. Unlike the session it
  replaces, that key does not expire. The setting says so before you turn it
  on, and this is the trade: less memory and more speed, against a stronger
  secret at rest.

The setting is only offered on a self-hosted server. On bitwarden.com and
bitwarden.eu the vault always goes through the official CLI.

**Signing in still uses the Bitwarden CLI**, including on this path, so the CLI
is still installed. Accounts with two-factor authentication are refused by name
rather than left to fail as a wrong password.

### Two settings about the same thing became one card

**Keep the Bitwarden backend running** used to live on the General page, two
pages away from the switch that decides whether there is a backend at all --
and with the direct connection selected it did nothing, while still looking
like a live switch. It now sits directly under that switch on Sync & account,
and goes quiet when there is no background process to keep running, with a
sentence saying why.

### Deskwarden generates its own passwords

Password and passphrase generation used to be one more thing asked of the
Bitwarden CLI. It is now done in Deskwarden, which is what lets the direct
connection offer it at all. Passphrases come from a 4,096-word list, which is
exactly 12 bits of entropy per word -- so the strength shown is a number that
can be justified rather than estimated.

### Fixed: an edit could quietly delete a field Deskwarden could not read

On the direct connection, a field Deskwarden failed to decrypt -- a card
number, a one-time-code seed, an SSH private key -- was dropped when the item
was next saved, and an unreadable name was replaced with an empty one. Saving
an app match during an ordinary autofill was enough to trigger it. Anything
that cannot be decrypted is now carried through an edit byte for byte.

### Fixed: archiving and un-archiving, and a delete that only trashed

Both went to routes this app had guessed at. Archive reported that it might not
have worked when it had, and **Delete forever** on an item that was not already
in the trash moved it to the trash instead and reported success. Both are
verified against a real server now.

## 0.10.0 - 2026-08-26

### Pressing the hotkey on an app you have never bound now offers your accounts

Until now, `CTRL+ALT+B` on an app you had not configured said Deskwarden had
nothing for you -- even when your vault held the login. It only ever looked for
apps you had explicitly bound.

It now looks for accounts that plausibly belong to the window in front of you,
by web address, by name, and by the words in the window's title, and lists what
it finds. Pick one, then pick what to type: username, password, one-time code, a
custom field, all of it, or the item's own saved sequence. Nothing is ever typed
without you choosing it, which is what lets the search be generous.

Press `S` to search the whole vault from the same card, `N` to start a new
login, and `1` to `9` to pick straight off the list.

### The vault window now gives its memory back when you close it

Deskwarden's window is an accelerated graphics window, and the graphics driver
never returns what it takes -- so once you had opened the window, this app held
about 50 MB for the rest of the session, whether or not you ever opened it
again.

The window is now its own process, and closing it ends that process. Sitting in
the tray, Deskwarden is back to roughly 10 MB and stays there. Closing the
window also no longer freezes the tray icon or the hotkey while it is open, and
a crash in the window no longer takes the rest of the app down with it.

### Every small card is drawn by hand instead of by the graphics stack

The cards that appear during a fill -- the offer to type a saved login, the
"vault is locked" card, the offer to save a new login, the generator, the unlock
prompt and the send confirmation -- no longer start a graphics context. They are
drawn directly by Windows, cost under 2 MB each, and look the same. This is what
keeps the tray at 10 MB even after you have used it.


### Filling a password is faster

Every autofill used to make a private copy of your entire vault just to look up
the one item it was about to type -- several megabytes of copying, on a large
vault, sitting between the moment you pressed the key and the moment the
password appeared. Deskwarden now asks for the one item it needs. On a
1,663-item vault that removes about 3.7 milliseconds and roughly 34,000 memory
allocations from every fill; the bigger your vault, the more it was costing
you. Nothing about what gets filled has changed, and a fill still works with
the connection to Bitwarden fully stopped.

### A locked vault can be unlocked from the card that says it is locked

Focus a password box while Deskwarden is locked and a small card appears
saying so. Until now that was all it did: to unlock, you had to open
Deskwarden's window, type your master password, close it again, and go back to
what you were doing. The card told you what was wrong and gave you no way to
fix it.

The card now has an **Unlock** button. Pressing it opens a small
master-password prompt -- not the app's window -- and a correct password
unlocks the vault, brings the connection to Bitwarden back up, and then looks
at the window you were in front of again. If it has a saved login, you get the
same offer to fill it that you would have had if the vault had been open all
along.

The prompt is deliberately small. Deskwarden's own window is an accelerated
graphics window: showing one costs about 95 MB that Windows does not give back
when it closes, and about 4 MB more every time it is opened and closed again.
The unlock prompt costs about 1 MB while it is on screen and nothing after it,
because it is a plain Windows dialog with no graphics stack behind it. It is
excluded from screen capture and screen sharing, as the app's own
master-password box is.

A few details worth knowing:

* **A wrong password keeps the prompt open**, with Bitwarden's own reason
  underneath the box. Nothing is lost and nothing is locked out -- a refused
  password is refused by the Bitwarden CLI, not by Deskwarden, and there is no
  attempt counter here. Try again, or press Cancel.
* **Cancel leaves everything exactly as it was.** The vault stays locked,
  nothing is armed, and no fill is waiting. The card is not put back: you
  pressed a button on it, and it appears again by itself the next time you
  focus a password box.
* **If you moved to another window while typing your password**, nothing is
  typed into it. Deskwarden never types into a window that is not the one it
  was asked about; the offer is still armed for the original window, so
  clicking back into it and pressing `CTRL+ALT+B` fills it.
* **The card's wording changed** with the button: it used to tell you to go and
  unlock somewhere else, and now the button is the instruction. It still does
  not claim to know whether the vault has a login for the app -- while locked,
  it cannot.

If Deskwarden's overlay is switched off in Preferences, this card does not
appear, exactly as before.

### Editing an item shows what it has, and an Add control for the rest

The edit form used to draw every box the item type has, filled in or not. An
identity is eighteen of them, and a real one uses three or four -- so the
fields with something in them were scattered through fourteen that were empty,
and finding the one you came to change meant reading past the rest.

Editing an item now opens showing the fields it actually has. Everything else
is behind an **Add...** control that lists the missing fields by name; pick
one and its row appears, ready to type into. Each optional row has a **Remove**
beside its label that takes it away and clears it.

Some rows are always there, because an edit form without them would be a form
for something else: a login's username and password, a card's number and
brand, an identity's first and last name, a note's body. A card's brand is
always shown for a second reason -- the form fills it in from the number, and
a value the form sets should not be one the user cannot see.

A field you add and then leave empty is not saved. It disappears again, which
is the same thing that happens to a field you clear -- an empty box has always
meant "this item does not have this", and it still does. The Add menu says so
where you pick.

Creating an item is unchanged: everything is empty on a new item by
definition, so there is nothing to hide and no list worth putting behind a
control.

### Websites can be edited, and a login can have more than one

The edit form had no box for an item's website. The item could have one --
the item's page showed it, and its icon came from it -- but there was nowhere
to change it, add one, or take one away. Editing anything else left it exactly
as it was, which is why the gap was easy to miss.

The form now shows every website the login carries, one box each, with a
Remove beside it and an Add under them. Bitwarden lets one login list several
addresses for the same account -- the app, the single-sign-on host it
redirects to, the mobile package -- and all of them are shown and editable.
When there is more than one, a line says which is the first: that is the one
the item's page displays and the one its icon is fetched from.

The per-website match-detection setting that Bitwarden's other apps offer is
not shown here, because nothing in Deskwarden behaves differently according to
it. Whatever those apps have set is kept exactly as it is through every save
this form makes, and the block says so.

A website can be added once an item exists; the "new item" form says so rather
than offering a box whose contents it would have to throw away.

### "What is new" uses the whole page instead of a small box

The release notes on **Preferences -> Updates** were shown in a box of a fixed
height with everything past it scrolled out of sight, whatever the release
actually said. Short notes sat in that box; long ones were cut off a few lines
in. The area now takes whatever room the page has left and only scrolls once
the notes run past the bottom of the window, so most releases are readable
without scrolling at all and a one-line note takes one line.

Nothing below the notes can be pushed out of reach by a long release body,
which is what the fixed height was protecting against: the area grows into the
space that is left rather than to the length of the text, and there is nothing
underneath it to displace.

### "Full changelog" and other links in the notes can be clicked

Links in the release notes were painted to look like links and did nothing.
They can now be followed, and they open in your normal browser.

Only `https` links are followable. Anything else -- an `http` address, a
`file:` path, a `ms-settings:` link -- is shown as ordinary text rather than
as something to click, so nothing on the page looks like a link that will not
behave as one. Every link still shows its destination beside its words,
followable or not, so you can see where one goes before deciding to go there.

### Release notes lead with what the release does

A published release used to open with the note about the build being unsigned,
which meant the app's "What is new" panel did too. A release now starts with a
short list of what changed -- taken from this file's entry for that version, so
it is written once -- followed by a link to the full changelog as it stood at
that release, and then the unsigned-build and digest-verification notes.

## 0.9.0 - 2026-08-21

> The manual pre-release checklist was not run for this version either. The
> vault can now be kept on this PC, encrypted under a key Windows Hello holds
> in the TPM -- it is **off by default**, and with the setting off no file is
> ever written. A login that has a copy now reaches the tray without waiting
> for the Bitwarden CLI. None of that, nor the first window's states, has run
> outside a test. If a launch, an update or the local copy misbehaves, please
> open an issue.

### Fixed: Delete in an item's ⋮ menu did nothing and did not light up

The first click on **Delete** arms a confirmation -- the entry changes to
"Delete? Click to confirm" and a second click does the deed. But the menu shut
itself the instant that first click landed, so the armed entry was never on
screen to be clicked and the item was never deleted. Reopening the menu did
not help: every fresh first click simply re-armed. The only sign that anything
had happened was the ⋮ itself turning red.

The same entry also never lit up under the pointer, while Edit, Clone and
"Move to folder" above it all did -- which made its row read as a label rather
than as something you could click.

Both are fixed. A click inside this menu now closes it only when the entry it
landed on asks to close, and Delete highlights across the full width of the
menu exactly like its neighbours. Deleting is still two clicks, still a short
moment apart, and still leaves the item recoverable from bitwarden.com.

### Keep an encrypted copy of your vault on this PC (off by default)

Deskwarden starts unlocked from a cached session token, but the vault itself
is rebuilt on every launch by asking the Bitwarden backend for it -- and that
backend is a bundled Node process whose cold start is about eight seconds.
Autofill is dead for those eight seconds; so is the vault window's content.

A new setting, **Preferences -> General -> "Keep an encrypted copy of your
vault on this PC"**, keeps that snapshot in a file so the next launch reads it
in milliseconds instead. It is **off by default**, and with it off no file is
written at all.

What gates the file, because that is the part worth reading before turning it
on. The copy holds your usernames, passwords, notes and two-factor secrets. A
random key encrypts it; that key is sealed under a key only a Windows Hello
verification can produce, whose private half lives in this PC's TPM chip; and
the whole thing is wrapped for your Windows account exactly as the cached
session token already is. So a copied or stolen disk cannot be read on another
machine even with your Windows password -- which is the one thing the wrapping
alone could not promise, and the whole reason the setting exists in this shape.
Anything running as you on this PC that can pass Windows Hello can read it.

It is **not** deleted when your vault locks: surviving a restart is what it is
for. It is deleted when you log out, whenever you are asked for your master
password again, and when you turn the setting off; and it is refused and
deleted if it is more than seven days old, belongs to a different account, was
written by a different version, or cannot be opened. Each of those is decided
before Windows Hello is asked for anything, so a file Deskwarden is about to
throw away never costs you a fingerprint.

Without Windows Hello the setting is unavailable and says why. Deskwarden does
not offer a weaker file under the same description.

The vault window's sync pill knows the difference between a snapshot and a
sync: a vault restored from the file reads "Loaded from cache - 3 h old" until
a sync actually succeeds in that session, and a failed sync keeps the age in
view rather than collapsing to a bare failure.

This also finishes the job the save-memory setting started. With both on,
turning the backend off no longer means the first operation after a restart
pays that eight-second cold start.

### The waiting screens can now open that copy

When the backend is slow to answer, the "Still syncing with Bitwarden" screen
offers **Open the local copy**; when it does not answer at all, the
"Couldn't reach Bitwarden" screen offers **Continue offline**. Both say how
old the copy is, in the same words the vault window's own pill uses -- "Your
copy on this machine - 3 h old" -- so you are told what you are opening before
you open it. Retry is still there and still comes first while it has attempts
left; once they are spent, continuing offline is what is left.

If you dismissed the Windows Hello prompt earlier in the session, the copy is
still offered: the file has not been touched, and the button asks for the
prompt again rather than pretending the copy is gone. That is the only place a
dismissed prompt is re-asked, and only because you pressed the button.
Opening the copy this way does not rewrite it, so its age stays honest.

Where there is genuinely nothing to open -- the setting is off, no copy has
been written yet, or one was refused and deleted -- **no button is drawn at
all**. Not a greyed one, and not a "coming soon".

### A login start with a copy on disk reaches the tray immediately

With the encrypted copy turned on, a sign-in start had the whole vault in
memory within milliseconds -- and then sat there for about eight seconds
anyway, waiting for the Bitwarden backend to finish starting before it put its
icon in the tray. For that stretch there was no tray icon to click, the
Ctrl+Alt+B shortcut was not claimed, and autofill matched nothing, on a launch
that had everything it needed to do all three.

It no longer waits. When a login start restores a usable copy, the tray icon,
the global shortcut and autofill come up straight away, filling from that
copy. The backend starts behind them, and when it answers, its vault replaces
the restored one: an item you edited on your phone shows its new name, an item
you deleted elsewhere disappears, and a vault you emptied empties here too.
The sync pill stops saying "Loaded from cache" at the same moment, because by
then it is not.

**Until the backend answers, Deskwarden can read but not write.** Editing,
deleting, favouriting and moving an item all need the backend, and they say so
rather than appearing to work -- there is no state in which a change looks
saved and quietly is not. If the backend never comes up at all, the tray's
**Sync** entry says so and offers a retry; everything that only reads keeps
working from the copy for as long as you leave the app running.

Restoring the copy this way does not rewrite it or reset its age, so a launch
that fetched nothing does not come up claiming a fresh vault.

This changes nothing for a launch with no copy to restore, and nothing for a
double-click, which still shows its window.

### A login start goes to the tray; a double-click shows the window

Deskwarden could not tell the two apart. The installer's autostart entry ran
`deskwarden.exe` with no arguments, so a start at sign-in and a double-click
arrived identically -- and both opened a full-size window, on every boot.

The autostart entry now passes `--autostart`, and a launch that carries it
stays in the tray: the vault loads in the background, autofill, the tray icon,
the global shortcut and background sync all come up as usual, and no window is
ever shown. You may not open one until your next reboot, which is the point.

If that background load fails, the window appears and says so -- the same
"Couldn't reach Bitwarden" screen a visible launch would have shown, with the
same Retry. A silent launch is silent only while it is working.

Installs made before this release keep their existing autostart entry until
they are reinstalled, and go on showing the window at sign-in exactly as they
do today. Nothing about them changes.

### Waiting is a sliding bar, not a spinning disc

Every screen shown before the vault list -- the launch's loading and slow
bodies, the standalone setup wait, the sign-in card while your password is with
the server, and the vault window's own first load -- drew a rotating disc.
Design turn 7 draws the same wait as a short bar sliding inside a track, and
that is what all of them draw now: one widget in the shared theme rather than
five hand-drawn copies, at the design's own proportions (a 32% knob, 3px tall,
one 1.4s eased cycle).
### The breach warning gets its own line

An item's detail pane ends in a strip of facts: when it was updated, how old
its password is, how many times it has been filled, how strong it is. When the
breach check is on and the password turns up on a public list, the warning —
"Found in a known data breach (1,644,583 times). Change this password." — was
appended to that same run and wrapped wherever the pane happened to run out of
width. In a reported screenshot it broke after "Found in a", so the most urgent
sentence on the pane was positioned by an accident of the column's width.

It is now painted on its own line beneath the strip, still in the palette's
red, while the facts above it stay grey. The neutral strip ends cleanly on
"Strength: …" — no separator left hanging at the end of the line.

Only the warning moved. "Breach check: checking…", "Not in any known breach"
and "Breach check unavailable" are reports on the check rather than warnings
about the password, and they still flow in the strip as another
`·`-separated segment; a pane with nothing to warn about is unchanged, down to
the pixel. The Password Health pane already gave the same sentence a line of
its own under each item's name, and was left alone.

## 0.8.5 - 2026-08-21

> The manual pre-release checklist was not run for this version either.
> This is the first release whose own updater can install the next one, so
> a failure in Preferences > Updates now costs every future release rather
> than one. The first window's three states and the forced single-instance
> takeover have also never run outside a test. If an update, a launch or a
> takeover misbehaves, please open an issue.

### The recovery no longer opens small windows of its own

When Deskwarden's Bitwarden backend would not come up, the launch fell back to a
recovery that put a 360×220 dialog on screen captioned "Setting up your
vault...", then a second small one captioned "Signed in — starting your
vault...", and then a modal error box whose OK button ended the app. Every
ordinary launch had already been merged into one full-size window; the recovery
was the one path left behind.

The recovery now runs in that same window: the vault window's own size and
position, from its first frame, with only the middle of it changing. It shows
what it is doing ("Loading your vault"), admits after three seconds that it is
slow and says how many seconds it has been, and — when the backend really
cannot be reached — says so in the window itself, with a **Retry** that runs a
real readiness probe. Three attempts in all; when they are spent the button is
removed rather than greyed out, and the window says what closing it means.
Close and minimise work throughout.

There is no "Open the local copy" and no "Continue offline", because there is no
offline copy to open yet. The window says what it can actually do.

The footer names the account being opened and says what the autofill shortcut
is really doing — including "Autofill starts when your vault opens · Ctrl+Alt+B"
before anything has tried to claim the shortcut, rather than claiming it is
already listening.

The free retry that closing the window buys now shows nothing at all, instead of
reopening a differently worded copy of the window you just closed.

### A card's network mark moved to the right-hand edge of its list row

`VISA`, `MASTERCARD` and the rest used to sit between the item's icon and its
name, which put a piece of secondary information in the middle of the run a
reader scans a list by. The mark is now at the trailing edge of the row, where
the `app` and `2FA` chips already sit, so every row's leading run is just the
icon and the name, and the marks line up in one column down the right-hand
side.

The mark is drawn exactly as it was — same size, same treatment, same support
for a supplied logo. Only its place on the row changed.

The room the item's name is truncated into is derived again from where the mark
now sits, rather than adjusted: it is measured from inside the row's trailing
run, after anything else there has taken its width. The old calculation
described a mark with the icon on one side and the name on the other, reserved
one gap too many, and could not see the trailing chips at all. A long card name
on a narrow pane still loses its tail and keeps its `(*1234)`.

### Preferences no longer says the fill shortcut works before anything has tried it

Preferences ▸ Shortcuts read a process-wide status whose starting value was
"registered". Deskwarden claims `CTRL+ALT+B` only after the startup vault
window closes — that window blocks for its whole life and hosts Preferences as
a modal drawn in its own loop — so anyone who opened Shortcuts from that first
window was shown a working shortcut before a single `RegisterHotKey` call had
been made. If the attempt then failed, which is the case the shortcut's
degrade-instead-of-crash handling exists for, the page had already said the
opposite.

The page now says so plainly on that route: the chord is greyed and the line
under it reads *"Deskwarden has not tried to claim CTRL+ALT+B yet…"*, followed
by the real answer as soon as the attempt is made. Nothing moved: registration
still happens where it has to, and an unavailable shortcut is still re-tried
every thirty seconds with the page updating when it succeeds.

The starting value was the whole defect — a default is not a fact — so the
status now begins as *nothing published at all*, which is how every other
published value in the app already worked. A new source-walking guard requires
that of all of them: no shared status may start life holding a fully formed
answer, so the next one written cannot repeat this.

### A vault snapshot can be restored without asking the backend for it

`VaultCache` gained `populate_with_vault`: a caller that already holds the
whole vault — items *and* folders — can write it into the cache with no HTTP
round-trip at all. Until now the closest door, `populate_with`, still fetched
the folders itself, so "seed this cache with what I already have" was
impossible to say. The encrypted disk cache needs exactly this to restore a
snapshot from disk at startup, and the test suite needed it sooner: every
fixture that wanted a populated cache was standing up a local HTTP server for
one folder request whose answer it already knew.

Nothing about the cache's rules changed. There is still exactly one place a
snapshot is written back, the era guard and the replay of newer local writes
still run there, and `clear` is still the only thing that begins an era — the
fetching entry points are now thin wrappers over that one place rather than
being it.

The visible effect is a test suite that no longer flakes on the network in
places that never had anything to do with the network. Several fixtures now
point the cache at an address that is dead for the life of the process, which
turns "this code path reads the in-memory snapshot and does not call the
backend" from a comment into something that fails loudly when it stops being
true.

### Updates has a Preferences page of its own, and About is simple again

Everything about updating was split across two pages: the switch that decides
whether Deskwarden looks for a release by itself sat at the foot of
**General**, while the *Check for updates* button, the release notes, the
download, the progress bar and *Restart to install* were all a card at the
bottom of **About**. Neither page told you the whole story, and About — the
page that says which build you are running — had grown into the page that
installs a different one.

- **A new Updates page** carries both halves: the automatic-check switch, and
  directly below it the check, the notes, the download and the restart. This
  is the arrangement the Breaches page already uses for the same reason. The
  button deliberately works whether or not the switch is on, because pressing
  it is you asking; that sentence only reads as honest with the switch in the
  same glance, which it now is.
- **The switch is called "Check for updates automatically"**, not "Check for
  updates". The button one card below says exactly that, and two identical
  labels — one a switch, one a control the switch does not govern — would have
  erased the distinction the page exists to make.
- **About is two facts and nothing that acts**: which build this is, and which
  Bitwarden account the vault comes from. The version stays there, because
  that is what an About page is for; nothing that *does* something about the
  version does.
- Nothing about how updating works changed. A download you start keeps running
  if you click to another section, and reports where it actually got to when
  you come back.

### Fixed: Preferences said this build could not scan or check for updates

Opening **Preferences** from inside the vault window showed *"This build
cannot scan: nothing set the scan up when Deskwarden started"* on the Breaches
page and *"This build cannot check for updates. Please report it — it is a
defect, not a setting"* on Updates (the About page, before the entry above
moved it). Both buttons did nothing.

**Your build was fine.** Both messages were honest reports of a real missing
piece, and the missing piece was ordering: two things Deskwarden sets up at
startup were being set up *after* the first vault window opened, and that
window blocks until you close it. Preferences reached from the tray icon —
the same pages, a different route in — worked normally throughout, which is
why this went unnoticed.

Both are now set up before any window opens, so both routes behave the same.
The messages themselves stay: an app that genuinely cannot do something should
say so plainly, and these two are the reason this was diagnosable at all. If
you reported this — thank you, and sorry for the alarm.

### Starting Deskwarden while an older copy is running now works

Launching a new build while an older one was running showed *"Deskwarden is
already running on this PC"* and quit. The older copy predates the handover
mechanism, so there was nobody to ask it to close — and rather than run two
copies at once, the new one refused. From your side you double-clicked
Deskwarden and got nothing.

The new copy now takes over regardless.

- **Asking still comes first, and is still the normal path.** A running
  Deskwarden that can be asked to stand down is asked, and closes through its
  own door: vault cache wiped, copied password taken back off the clipboard,
  backend shut down. Nothing about an ordinary relaunch changes.
- **Only when there is nobody to ask, or no answer within five seconds**, is
  the running copy ended outright — and only a process running the same
  program, signed in as you, in your own session. Another signed-in user's
  Deskwarden is never touched, and neither is an installer applying an update.
- **What ending it costs, stated plainly.** The backend still shuts down with
  it, so nothing is left holding your unlocked vault. But a password that copy
  had copied can stay on the clipboard until its own clipboard timer clears it
  — the new copy cannot clear a clipboard it cannot prove is Deskwarden's, and
  quietly emptying yours would be a bug of its own.
- **If it still cannot be closed**, you get the same message and the same
  advice as before — quit it from its tray icon — rather than two Deskwardens
  running at once. Everything the new copy did, and why, is in the log.

### Card network marks can be the networks' own logos

**Preferences → General → Show card network logos**, off unless you turn it
on. With it on, a card's network mark is drawn as that network's own logo
instead of its printed name.

- **You supply the images.** Nothing is downloaded and no logo ships with
  Deskwarden. Put PNGs named after the network — `visa.png`, `mastercard.png`,
  `amex.png`, `discover.png`, `diners.png`, `jcb.png`, `maestro.png`,
  `unionpay.png`, `rupay.png` — in `%APPDATA%\Deskwarden\brand-marks`. A
  `brand-marks` folder beside the program is read too, and yours wins, so a
  mark you supply always replaces one that was installed for you.
- **A brand with no image keeps its word.** So does one whose file cannot be
  read, is not a PNG, or is too large. Six logos and three words is a normal
  state, not a broken one — nothing is ever left blank.
- **Both shapes of asset work.** An isolated mark on transparency and a
  reversed mark full-bleed on the brand's own colour are fitted the same way:
  each is scaled until its lettering stands as tall as the word it replaced
  and centred on the same line, so a folder filled from two brand centres
  still reads as one set. A logo can never take more room from the item's name
  than the longest wordmark already did.
- **Files are re-read while Deskwarden runs**, so dropping one into the folder
  and reopening the vault window shows it — no reinstall, and no rebuild.

### The "no saved login" card can search the vault

The card that appears when you focus a password field Deskwarden has nothing
for offered one button, *New login*. It was designed with two; the second one
is here now.

- ***Search vault*** opens the vault window **with that app's name already in
  the search box**, so a login saved under a name the matcher did not
  recognise is one click away instead of one click and some typing. The name
  goes in without its `.exe` — searching for `Ledgerline.exe` would find
  nothing, which is the one answer this card must not give twice.
- **The query is a starting point, not a filter you are stuck with.** Clear it
  or edit it like any other search. Opening the vault any other way — the tray
  menu, a tray click, startup — still opens it on the whole list, and if that
  window locks or you switch account while it is up, the one that comes back
  is unfiltered.
- **The locked card does not offer it**, for the same reason it offers no
  *New login*: while the vault is locked there is nothing to search, and a
  window opened onto an empty list would read as "you have nothing" rather
  than "it is locked".
- The card's second line no longer says "Open Deskwarden to search the vault"
  — the button does that now. It says what would otherwise be a mystery
  instead: matching is by process name and window title.

### Card rows name the network beside the icon, not over it

A card row drew its network badge inside the bank icon's tile, overlapping
the artwork in the lower-right corner. It now sits **beside** the tile: icon,
then the network in its pill, then the name and its `(*9988)` suffix.

- **The networks are spelled out.** `MC`, `DC`, `DISC` and `UP` were never an
  abbreviation style -- they were the 32pt tile the badge had to fit inside.
  They are now `MASTERCARD`, `DINERS`, `DISCOVER` and `UNIONPAY`. `AMEX`
  stays as it is: `AMERICAN EXPRESS` measures a third of the row.
- **The pill is set well below the name**, at 9pt against its 13. The card's
  name is the thing being identified and its network is a qualifier on it,
  and that is what the type sizes now say. The size was chosen off a rendered
  ladder of four candidates read unmagnified, not by argument.
- **The icon, the pill and the name sit on one line** -- their ink, not the
  boxes their ink sits in, which is what "the same mid line" means to a
  reader and what the row was missing.
- **A long name still truncates properly.** The pill is taken out of the
  row's width before the name is laid into what is left, so a name that has
  to be cut is cut a little sooner rather than running underneath the pill.
- A card with no bank icon now shows the same monogram tile every other row
  without an icon shows, instead of the network filling the tile.

### The card brand list matches Bitwarden's, one for one

- **American Express interoperates again.** This app stored the brand as
  `American Express`; Bitwarden's value is `Amex`. Cards created here showed
  no card art in the web vault, and Amex cards created anywhere else showed
  no network mark in the item list here. Cards already carrying the old
  spelling keep working.
- **Maestro and RuPay are recognised**, both as a stored brand and, where the
  digits are unambiguous, from the number. RuPay numbers in the `6521`/`6522`
  block are left to Discover rather than guessed at -- picking either way
  would mis-read real cards of the other network.
- **`Other` is offered**, as Bitwarden offers it, and shows an `OTHER` mark.
  It is a brand and not a network: a card marked `Other` is masked and
  grouped exactly as a card with no brand at all is.

### Smaller things

- The card pane's **"Cardholder name" row is now just "Cardholder"**, and the
  copy shortcut's description says the same.
### "What's new" reads like release notes

The update panel showed a GitHub release body as literal characters, so `**`
and `#` and `[..](..)` were on screen as themselves, and only the newest
release's notes were ever fetched.

- **Markdown is rendered**, in a deliberately small subset: headings, bullet
  lists, bold, italic, inline code, and a link's words with its destination
  beside them. Nothing on the page is clickable and no image is fetched --
  release notes arrive over the network onto the page that says what is about
  to be installed, and that is the one place where a link would turn
  misleading styling into somewhere the reader can be sent. Anything outside
  the subset -- raw HTML, tables, an unclosed `**` -- is painted as the
  characters it is.
- **Blank lines are space again.** The paragraph breaks between a release's
  sections no longer collapse into a wall of text.
- **Every release you skipped is shown**, newest first, each under its own
  version heading. Updating from 0.8.1 to 0.8.4 now tells you what changed in
  0.8.2 and 0.8.3 as well. Drafts and prereleases are excluded, and a release
  that published no notes is named rather than dropped out of the range.
- **The installer still comes from exactly one release**, the newest, with its
  download URL and its SHA-256 read from the same asset in the same response.
  The notes may be a union of several releases; the file being verified and
  installed is not.
- **The notes' scrollbar appears only when there is more to read.** It used to
  be pinned open beside three lines of text. The card is the same width either
  way.

### The About page says which account is signed in

The "Bitwarden account" row told you to open the vault window to find out,
while the app already knew. It now shows the signed-in address and the server
the vault lives on -- and says "Checking..." while it is asking, which is not
the same claim as saying nobody is signed in.

### The preferences window's nav rail meets the titlebar

There was an eight-point strip of window background between the bottom of the
titlebar and the top of the left-hand navigation column.

### Check every password in the vault against known breaches

A new **Breaches** page in Preferences, with a **Scan all passwords now**
button on it. The switch that used to sit on General moved here, so the
setting, the button and the sentence explaining the difference between them
are readable in one glance.

- **The button always scans, whatever the setting says.** Pressing it is you
  asking for the check, in the same breath as consenting to it. What the
  setting governs is what Deskwarden does *on its own* -- the breach badge on
  an item you open -- and the page says exactly that, under the button.
- **Nothing scans by itself.** Not on opening the app, not on unlocking, not
  on a timer, and not when you open the health report. A scan happens because
  you pressed the button, and there is no other way to start one.
- **One request per distinct password, not per item.** A vault where the same
  password is on six logins asks about it once, so a large vault is far fewer
  requests than it has entries. Four requests at a time, never more: Have I
  Been Pwned is free and run at somebody else's expense.
- **A check that fails is counted and shown**, while the scan runs and after
  it finishes. A run that says "checked 60, found 3" while 40 lookups failed
  is a lie you would go on trusting, so the failures are the last thing every
  sentence says. Each lookup is retried twice before it is given up on.

### Password health shows what the scan found

The report gains a **Found in breaches** section, grouped by how many times
each password was seen, worst first, with the advice on every row.

- **Filters: All, Reused, Weak, Breached.** Only findings are ever listed,
  under every filter -- a list of two hundred healthy logins buries the six
  that matter -- and a filter with nothing in it says so instead of leaving a
  blank pane.
- **A password that could not be checked is shown as unknown**, never left
  out. "Not on the list" must never come to mean "fine".
- **A group of items under one breach count says whether they really are one
  password.** The report already knows: the reuse grouping is exact, so it is
  stated as a fact rather than left as an inference.
- **The screen still checks nothing itself.** It displays what a scan you ran
  produced, and the footer says so in both states of the setting.

### Breach scans are recorded, as counts and nothing else

The last twenty scans are kept in `scan_history.json`, beside `settings.json`
in `%APPDATA%\Deskwarden` -- a separate file, because a record is not a
preference.

Each entry is five numbers: when it finished, how many distinct passwords were
checked, how many items those covered, how many were found, and how many could
not be checked. **No password, no item name, no item id, no hash, and nothing
derived from a password ever goes in it.** A per-item history would be a
genuinely useful feature and it is refused: it would be an unencrypted list of
which of your entries are compromised, sitting next to your settings, readable
by anything running as you and surviving every lock.

An older file, a missing one, an empty one and an unreadable one all read as
"no scans yet", and none of them stops the next scan being recorded.

### A Send's expiry date is the day on your own calendar

The line under the lifetime picker read "The link stops working after 7 days --
on 18 Aug 2026 (UTC)." It was computed from the UTC instant, and a Send that
dies at 00:30 UTC dies the **previous evening** anywhere in the Americas. So
the one place in this app where being wrong about a lifetime is the harm was
naming a day the link would already be dead on, and offering "(UTC)" as the
explanation.

- The date is now converted to this machine's local time, and no label says
  "UTC" to you. Daylight saving is resolved for the instant in question rather
  than once at startup, so a date the far side of a clock change is still the
  right one.
- **What is stored has not moved.** The `deletionDate` handed to `bw` is UTC
  and stays UTC: the change is to how the moment is described, never to when
  the link actually dies.

### The TOTP-secret setting names a row that exists

The description under "Show TOTP secrets on the details screen" said the
secret appears "under its one-time code". That row is labelled **TOTP** on the
details screen and has been since it was renamed, so the copy sent you looking
for something the app does not paint -- which reads as the setting not having
worked.

## 0.8.4 - 2026-08-20

> The manual pre-release checklist was not run for this version either.
> This release changes what happens when Deskwarden starts and when a
> second copy is launched, and adds a self-update that can now actually
> install. None of those three has been exercised outside the test suite.
> If an update, a launch, or a takeover misbehaves, please open an issue.

### Cyrillic names render in the app's own typeface, at the right weight

Item names, usernames, folder names and notes written in Cyrillic came out in
a different, lighter typeface than the Latin beside them -- and in the *same*
typeface at the same weight wherever they appeared, whether the design asked
for 400, 600, 700 or 800. All four bundled Archivo faces cover no Cyrillic at
all, so every such string fell through to the one fallback face the UI toolkit
ships.

- **Four Cyrillic faces are now bundled**, one per weight (Noto Sans' Cyrillic
  subset, SIL OFL 1.1 -- `deskwarden/assets/fonts/OFL-NotoSans.txt`), each
  sitting behind its matching Archivo cut and ahead of the toolkit's own
  fallbacks. 64 KB in total.
- **Latin is untouched.** The subsets carry no Latin letters whatsoever, so
  they cannot be reached for Latin text however the fonts are ordered; every
  existing measurement in the app is unchanged, and that is asserted rather
  than assumed.
- Greek, Hebrew, Arabic and CJK still come from the toolkit's fallback; this
  release fixes Cyrillic only.

### Deskwarden no longer dies because something else has CTRL+ALT+B

A real session ended with exit code 101, an hour and three quarters in, with a
vault window open. Nothing was shown; the app simply vanished. The cause was
the global shortcut: `RegisterHotKey` is first-come-first-served across the
whole logon session, another program held CTRL+ALT+B, and the failure was an
`expect`.

- **No registration failure ends the app now.** Not the conflict that was
  reported, not a keyboard hook Windows refuses to give, not anything else
  `global-hotkey` can return. Deskwarden runs on without the shortcut;
  everything else -- the tray, the overlay, the vault window, the clipboard,
  filling from the overlay -- is untouched.
- **Preferences > Shortcuts says so**, names the shortcut, and says what to do
  about it. Not a dialog at startup: a shortcut somebody else claimed is a
  missing convenience, not a failure to start.
- **It is retried every 30 seconds** while it is unavailable, so closing the
  program that took the keys gets the shortcut back without restarting
  Deskwarden. A shortcut that is working never re-attempts anything.

### One Deskwarden per session, and starting it again takes over

Launching Deskwarden while it was already running used to leave two copies
running, the second of which was the one that died on the shortcut above.

- **The newly launched copy takes over.** It asks the running one to stand
  down and takes its place -- which is what launching an app you already have
  running should do.
- **The outgoing copy leaves through its own door**, not a kill: it zeroizes
  the decrypted item cache and takes a copied password back off the clipboard
  before it exits, and `bw serve` goes with it. A forced kill would have left
  the password pasteable.
- **If the running copy will not go within five seconds**, the new one says so
  and stops, rather than starting a second copy or hanging with no window.

### Password health rows line up with the item list again

The two panes take turns in the same column of the same window, and their rows
did not start and stop at the same place.

- **The same 10pt inset on both sides**, and the same scrollbar handling: the
  bar is drawn inside that padding rather than in a lane of its own, so no row
  changes width when a report starts or stops scrolling, or when the pointer
  enters the pane. The rows used to shift by 10pt with the pointer.
- **A report short enough to fit paints no scrollbar**, exactly as a short
  item list does.
- **A finding whose item has no name at all now says `[No name]`** instead of
  showing its grey detail line over blank space. A finding that does not say
  which item it is about cannot be acted on.

### Password health: long item names no longer run off their row

A finding whose item name was wider than the pane -- a saved page title such
as *"Visual Studio App Center | iOS, Android, Xamarin & React Native App
Development"* -- had its name painted straight past the right edge of its
white tile and over the background behind it.

- **The name is now truncated with an ellipsis** at the same 12pt inset from
  the right edge that it starts at from the left, at every pane width.
- **A name that fits is untouched** -- nothing gains an ellipsis it does not
  need.
- **The weak-password detail line** ("9 characters, lowercase letters and
  digits") is bounded by the same tile, for the same reason.

### Preferences is now a mixer mark

Reported as "also settings glyph I prefer to have vertical with just cross
bars like a DJ mixer, maybe".

- **Three vertical faders**, each a full-height track with a filled block
  riding it, replacing the two horizontal slider rows.
- **The blocks sit at three clearly different heights**, which is what makes
  it read as a mixing desk rather than as a fence.
- **It is more legible than what it replaces**, not just different: the old
  ring knobs were small enough at this size to blur into their own lines,
  and a solid cap does not.

### The favourite star is lighter, rounder and no longer the loudest mark

Reported as "Star (fav) glyph looks too bold now compared to the other
glyphs, and maybe there is some with more rounded (wider) edges so it looks
bit more modern".

- **It was the only mark on the detail header not drawn at the family's line
  weight** -- 2.2 against everything else's 1.3, because the fat line was
  what blunted the star's points. The rounding moved into the shape itself,
  so the weight could go back to the family's. The outlined star's ink drops
  by 44% on the rendered strip.
- **Every corner is a proper fillet now**, in the path, so the filled star is
  rounded too -- which a stroke-side trick could never do.
- **A little smaller, with the valleys kept deep**, so the five points still
  read as points: 17.01 x 16.24 against the old 18.29 x 17.50, and 12% less
  ink when it is filled.
- **The filled star no longer shows seams through itself.** It was drawn as a
  fan of separately anti-aliased triangles; it is one mesh.

### The reveal eye is taller and rounder

Reported as "same for eye glyphs - bit taller\more rounded".

- **17.0 x 10.0 becomes 17.0 x 12.8** -- a 1.7:1 letterbox becomes a 1.33:1
  almond. The width is untouched, because a masked row budgets its controls
  against it.
- **The lids are fuller across their whole length**, not just at the centre,
  so the eye has a body rather than a thin crescent at each end.
- **The pupil grows with the eye**, from 2.4 to 2.9, so the middle of the
  mark is neither cramped nor rattling around.

### Browsers no longer get the "no saved login" card

In a browser that card could never be right. Every sign-in page has a password
field, so it appeared on all of them; and Deskwarden matches apps by their
**executable** while a browser's logins belong to **sites**, so saving one
would not have made it stop.

- **The unmatched cards are switched off in browsers** -- Firefox, Chrome,
  Edge, Brave, Opera, Vivaldi, and the other Chromium and Gecko builds
  Deskwarden knows by name.
- **A browser Deskwarden does not recognise behaves as it always has**: one
  card, with *Never for this app* on it, which silences it for good.
- **A browser you matched to a vault item on purpose still prompts to fill
  it.** That rule is one you wrote by hand, and it is still obeyed.

### The autofill prompt setting now silences every pop-up, not half of them

Turning **Prompt on match** off in Preferences stopped the overlay for apps
you had saved a login for, and left the "No saved login for <app>" card
appearing for the apps you had not -- which is the wrong half. The setting is
now the one switch for every card the overlay raises on its own.

- **Off means nothing opens by itself**: no fill prompt, no "no saved login"
  card, no "Deskwarden is locked" card. `CTRL+ALT+B` still fills a matched
  window, exactly as before -- this was never an autofill switch and still is
  not.
- **The toggle is called "Show autofill prompts"** now, because "on match" was
  no longer true of what it governs. Nothing on disk changed: your existing
  choice is read and written under the same key, so an upgrade keeps it.

### Starting up is one window now, not two

Launching Deskwarden while it still had a good session showed a small
"Setting up your vault..." window on its own, for however long the Bitwarden
backend took to answer — eight seconds is normal on a cold start — and then
closed it. The vault, when it arrived, was a different window at a different
size somewhere else on the screen.

- **There is one window from the first frame.** It opens at the vault
  window's own size and position, shows the spinner while the backend starts,
  and becomes your item list in place. Nothing moves, resizes or re-centres
  when the list arrives, because it is the same window throughout.
- **It can still be closed while the spinner is up**, and closing it means
  what it always meant: Deskwarden carries on starting in the background and
  lands in the tray. The one difference is that it no longer pops a second
  spinner window back at you to say it is trying again — it just tries again,
  quietly.
- **If the backend never becomes usable**, the window closes and the same
  recovery as before runs: Deskwarden restarts the backend and asks for your
  master password.
- **Signing in is unchanged.** That launch has been one window since 0.8.0;
  this is the other launch catching up with it.

### Check for updates actually installs the update now

**The in-app updater has never once applied an update.** It refused every
release it was ever offered, including all the genuine ones, and the reason
was a placeholder: it required the downloaded installer to carry an
Authenticode signature matching a certificate thumbprint that did not exist
yet, so the check could not pass. If you have been updating Deskwarden, you
have been downloading the installer from the releases page and running it
yourself.

It now verifies the installer against a **SHA-256 digest** instead, and that
check can pass.

- **The digest comes from GitHub, on the same connection as the download
  link.** The releases API publishes a SHA-256 for each asset alongside its
  URL; Deskwarden reads both out of the one response it was already making,
  so there is no second request to fail and no checksum file to fall out of
  step with the build.
- **The file is hashed twice**: once when the download finishes, and again
  immediately before the installer is started. The second one is the one that
  matters — it closes the gap between "this file was checked" and "this file
  is running".
- **Every way of not knowing is a refusal.** A release that publishes no
  digest is not offered as an update at all. A digest that is malformed, a
  file whose hash does not match, or a file that cannot be read to hash it
  stops the update and **deletes the downloaded installer**, so a rejected
  file is not left in the cache folder where a later run — or you — could
  run it by hand.

#### What this does and does not protect you from

Being straight about it, because the previous behaviour was not: **this is
not the same as a signed build, and Deskwarden's releases are still
unsigned.** What the digest proves is that the bytes that run are the bytes
GitHub's API described — which catches a corrupted, truncated, or swapped
download. What it cannot prove is *who built them*: the digest comes from the
same GitHub account the file does, so anyone who could replace the installer
could generally replace the digest beside it.

That is the same trust root you were relying on downloading the file by hand.
The difference is that something now checks it. Code signing is still the
goal, and is still waiting on a certificate; when it arrives the signature
check comes back **in addition to** this one, not instead of it. See
[docs/code-signing-policy.md](docs/code-signing-policy.md).
### A card's Expires / Code line

- **Clicking anywhere on the line copies its half.** The Expires and Code
  halves only responded to a strip through the middle of the row — the row's
  own padding, above and below them and at either end, copied nothing and lit
  nothing ("Expires\Code - only part in the middle gets it copied and
  highlighted"). Both halves are now the full band, exactly as the Number row
  above them has always been.
- **The Code label is inset inside its half** by the same padding the Expires
  label has inside the line, so the two read as a matched pair. The hit area
  still starts at the seam: the padding moved the ink, not the tile.

### The vault window's list and rail

- **A card's network badge says the network's name.** It used to be a
  geometric placeholder — a play triangle for Visa, a diamond for Mastercard,
  two bars for American Express, all on the same blue square — which named
  nothing ("VISA icon supposed to be visa and not some Play sign") and did not
  tell the seven networks apart either. The badge is now the network set in
  type: **VISA**, **MC**, **AMEX**, **DISC**, **JCB**, **DC**, **UP**, in the
  list and on the card's detail pane.
  - Words rather than logos deliberately: the network marks are registered
    trademarks whose guidelines restrict them to licensed issuers and
    merchants, and this is an MIT-licensed community project. Naming the
    network your own card is on is a statement of fact.
  - Diners Club and UnionPay get two-letter forms because the badge is drawn
    inside the row's 32pt tile and a longer word there is an unreadable smear.
- **A favicon now fills its tile.** It was inset 4pt a side inside a 32pt tile
  — a 24pt icon in a bordered box, which read as an icon adrift in a frame
  ("icon is not fully taking the rounded rectangle"). The icon takes the whole
  32pt tile now, clipped to the tile's own rounded corners so no corner
  overhangs the curve, with the tile's 1px border drawn back over the top so a
  pale icon still has the same edge every monogram beside it has.
- **Sends and Password health are their own group at the foot of the rail**,
  below the folders and behind a second separator of the same kind as the one
  above FOLDERS. They used to sit in the middle of the VAULT rows, which are
  cuts of the item list — something neither of them is.
- **The rail scrolls.** It never did: a vault with more folders than the window
  is tall simply had the last ones off the bottom with no way to reach them,
  and the two rows above would have joined them there. The auto-lock countdown
  stays pinned to the floor.

### The item detail pane

- **"One-time code" is called TOTP now**, because it is shorter and it is what
  the field is called everywhere else. The live code's row, its copy
  confirmation and the CTRL+T chord all read **TOTP**; the seed rows read
  **TOTP secret**, **TOTP seed** and **TOTP seed (sealed)**; and the form that
  adds one is **Add a TOTP**. The qualifiers stay on purpose — the pane can
  show a live code and its seed one above the other, and two rows with the
  same label are two rows you cannot tell apart.
- **The live TOTP code sits on the row's line.** It was painted 1.5pt high —
  the code, its countdown bar and the seconds beside it are three type sizes
  on one line, and each was centred in its own box rather than on a shared
  baseline, which reads as the digits floating above everything next to them
  ("TOTP code itself not in the center vertically"). The seconds were 0.5pt
  high for the same reason and have moved with it. Both now use the same
  measurement the card-number rows have used since they were reported for
  exactly this, so the three digit rows and the code cannot drift apart.
- **The close ✕ is as legible as the controls beside it.** It rested at the
  faintest ink the palette has for something still meant to be clicked, which
  read as disabled next to the ✉ and the ⋮ ("close button feels too
  gray/thin compared to the rest on details screen"). It now rests where they
  rest. It is still never red — that is the point of the rule, because a
  Delete that arms on its first click is one control away — and a neutral
  grey was never at risk of being mistaken for it.
- **The five header icons read as one set.** They always shared a hit target —
  all five sit in the same 34pt square — but the marks drawn inside them did
  not match ("also those icons are not same size feels like"). Measured, the
  close ✕ covered 12.3pt against 15.4 to 19.3 for everything else, and the
  favourite ★ was the largest thing on the strip despite being the only one
  that fills in. The ✕ is now drawn at the ⋮'s size and the ★ at the ⏱'s. The
  ✉ and the ⋮ are untouched.
- **Masked values show one bullet per character.** Every secret used to draw
  the same ten dots however long it really was, which also meant a card number
  — which has always masked to its real length — was the odd one out. Now a
  password, a TOTP secret and a previous password all match the length of what
  they hide, and if the window is too narrow to show the whole run it is cut
  to the row rather than wrapped into a block of dots. Nothing is ever pushed
  off the row: the reveal eye and the copy chord stay where they are at every
  width.
  - This does publish a secret's length to anyone looking at your screen,
    which is why it did not before. It is a deliberate trade, and it is what
    Bitwarden itself does.
  - **The SSH private key keeps a fixed ten.** A private key runs to well over
    a thousand characters, so a true-length run would be cut at every window
    size there is — a value column filled edge to edge, indistinguishable from
    a truncated sixty-character password, telling you only "longer than the
    line". Ten dots at least read honestly as "this is hidden".

## 0.8.3 - 2026-08-19

> The manual pre-release checklist was not run for this version either. In
> addition to 0.8.2's overlay probe, the update flow on Preferences > About
> is new and every part of it is stubbed in the tests: the request to
> GitHub, the installer download, and the signature check. It has not been
> run end to end against the real service. If Check for updates does not
> behave, please open an issue rather than assuming it is your network.

### The overlay can generate the password it is about to save

The save-a-login card — the one that appears when you focus a password field
nothing in the vault matches — made you type a password in. Now it can make
you one.

- **A *Generate* link on the Password row** opens a new card: a fresh
  password, a **Words / Characters / PIN** selector, and a size stepper with a
  live readout that says what it is counting — "4 words" or "20 characters",
  not one fixed number that means different things in different modes.
  - **Words** is a passphrase; **Characters** is Deskwarden's usual
    twenty-character, four-class password; **PIN** is digits only. There are
    no character-class switches here — those stay in the vault window's edit
    form, because this card floats over whatever you are doing and every
    control on it is one more thing to fit on a window that cannot scroll.
  - The sizes you can pick are the ones the vault will honour without quietly
    changing them, which is why the shortest PIN offered is five digits rather
    than four.
- **Ctrl+R**, the *New* link, and any change of kind or size ask for another
  one. Only one request is ever outstanding.
- **The password comes from `bw serve`**, not from Deskwarden. Nothing in this
  app generates randomness for a password.
- **If it cannot reach the vault it says so on the card and stays open**, with
  *New* still live — a failed generate is not a dead card.
- ***Copy*** puts the password on the clipboard, under your usual clipboard
  clearing setting. ***Save to vault*** hands it back to the save-a-login
  card, with the username you had already typed still in it, where *Save*
  writes the item.
  - It says *Save to vault* and not *Fill*: this path cannot type into the
    window behind it, and a button claiming otherwise would be worse than no
    button.

### The tray stops claiming an update that is not there

The tray menu had an "Update available" item. It was created with those words
already on it and disabled, and the daily check's only effect was to *enable*
it. So on every session where no update existed — nearly all of them — the
menu asserted that one did, and then refused the click it was inviting.

- **The update item is gone from the tray.** So is the tooltip that announced
  updates: a tooltip is visible only while the pointer rests on a 16px icon,
  which is no way to report something you asked for and are waiting on. The
  tray tooltip still reports a sync, which is started from that menu.
- **The whole flow now lives on Preferences → About**, where it can say the
  thing the tray never could: that you are on the latest release.
  - A **Check for updates** button, so you can ask now instead of waiting out
    the 24 hours between automatic checks.
  - When there is one: the version, **the release notes**, and a Download
    button. Notes come from the GitHub release and are shown as plain text —
    nothing in them is treated as markup and nothing in them is clickable —
    inside a region that scrolls, so a long release note cannot push the
    buttons off a window that does not resize.
  - **Progress while it downloads**, on the page you started it from, then a
    *Restart to install* prompt. A failure says why, on the page, with a
    retry beside it.
- **The button works even when automatic checks are switched off.** That
  setting is about Deskwarden contacting GitHub on its own; pressing the
  button is you asking it to. The page says so where the button is, and
  `PRIVACY.md` now describes both checks rather than only the automatic one.

Nothing about what is downloaded or how it is trusted has changed: a check
reads a version and some notes, the installer is fetched only when you ask,
and it is verified against the signing certificate before anything launches
it.

### The vault can say which of its passwords are bad

A new **Password health** entry in the vault window's sidebar, under *Sends*.

- **Reused passwords**, grouped: the same password on more than one item, with
  every item in the group listed. This is exact rather than a guess, and it is
  the finding worth acting on first.
- **Weak passwords**, with the reason stated rather than scored — "9
  characters, lowercase letters and digits" instead of a number out of a
  hundred. It is the same rule the detail pane already uses for its
  *Strength* line, so the two cannot disagree about the same password.
- **Clicking a finding opens that item** beside the report, which stays where
  it is. Twelve reused logins is twelve clicks, not twelve trips through the
  sidebar.
- A long single-class passphrase is deliberately **not** called weak. Twenty
  lowercase characters is a wider space than eight mixed ones, and flagging it
  would be crying wolf at passwords this app's own generator produces.
- **Nothing here is sent anywhere.** The whole report is computed on your
  machine from the vault already in memory, and it makes no breach lookup in
  either state of that setting — opening a report over a large vault is not
  consent to a request per password. Breach status stays where you asked for
  it, on the item.
- Items with no password — cards, notes, SSH keys — are excluded rather than
  counted, and two items with empty passwords are not a reused pair.

### Internal

- The four preflight mutations that this project treats as a merge gate now
  live in `mutations/` as a harness that applies each one and reports which
  tests kill it. They had been recorded as prose, and the figure quoted in
  three places turned out not to be reproducible from it: three separate
  attempts produced three different numbers. The gate itself was never weaker
  than it looked — only the record of it was.

## 0.8.2 - 2026-08-19

> The manual pre-release checklist was not run for this version. The
> overlay's password-field probe is a cross-process call measured at a
> median of 27ms and a p90 of 133ms, whose cost falls on the application
> you switch to rather than on Deskwarden, and it has not been exercised
> outside the test suite. If focusing an application that asks for a
> password feels slower than it did, that is the likely cause; please open
> an issue.

### The overlay says something when nothing matches

Until now the autofill overlay could only appear when Deskwarden recognised
the application you were in. Anything else got silence — which looks exactly
like the app being broken.

- **The overlay now opens when a window asks for a password and nothing in
  the vault matches it**, and says so. It knows to ask because it checks
  whether the focused window contains a masked password box, through Windows'
  accessibility interface. It reads whether the box is masked, never what is
  in it. See [PRIVACY.md](PRIVACY.md).
- **A locked vault says it is locked**, rather than saying there is no saved
  login. Locking clears the match table, so before this the overlay would
  assert "no saved login" about applications that have one — a false
  statement about your own vault, from the surface whose whole job is to be
  trusted about that.
- An ordinary window with no password box is still silent, in both cases.

### One-time codes

- **A one-time code can be added by dragging a box around the QR code already
  on your screen.** The desktop dims, the dragged box stays lit, and the
  confirmation shows a live code before anything is written to the vault.
- **Or from a PNG file**, through the same picker.
- **Or by typing the key by hand.**
- An `otpauth://` URI is parsed strictly, and a bad one is refused by a name
  you can act on rather than being silently accepted.
- A window that is protected from screen capture produces a named refusal
  rather than a blank rectangle.

### The item detail pane

- **A close mark (✕)** on the detail header hides the pane and leaves the
  results, and it stays closed across a sync.
- **Send a record moved off the title bar** into the item's own header, next
  to the star, where the rest of the per-item controls are.
- **A one-time code control** joined that header.
- **The kebab menu can move an item between folders and clone it.** Cloning
  opens the create form pre-filled rather than copying in silence. It will
  not change an item's type — `bw` has no route for that, and the refusal is
  pinned by a test rather than remembered.
- **The folder name in the subtitle gets a drawn folder mark**, so two words
  side by side are no longer ambiguous.
- **The metadata strip says how old the password is**, and says nothing at
  all when it cannot know, rather than guessing from a zero date.
- Keyboard chords moved out of the printed labels and into hover tooltips,
  which gave the security code's reveal control its column back.

### Elsewhere

- **The vault locks when you lock Windows** (`Win+L`) or switch away from the
  session, through the same path every other lock takes.
- **The item list can be walked from the keyboard.**
- **A Send's link is copied the way a password is** — kept out of `Win+V`
  history and off your other devices, and taken back off the clipboard. The
  link carries the Send's decryption key after the `#`, so it *is* the
  credential, even though it does not look like one.

### Internal

- The tray menu's intermittent test failures were a use-after-free in
  `muda`'s `MenuItem::text()`, not flakiness: the `Vec` it hands Win32 is
  freed before Win32 fills it. Reproduced 9 times in 230 runs; 0 in 400 after.
- Four test path literals had been corrupted by escape interpretation across
  two generations that concealed each other, and are repaired.
