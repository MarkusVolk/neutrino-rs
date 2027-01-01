# Settings

`crates/config` owns them. The file stays `key=value` in the format of the old program (docs/contracts/files.md, 0.2),
because scripts and plugins read it.

- `table.rs` is the one place that knows a setting: key, type, default, range or choices, text. Menu, web interface and
  MCP are made from it. A new setting is one line there.
- `Settings::get` and `set` are typed. What the box decides (CEC, video mode) comes in by `set_default` at the start.
- Out of range is brought into range, an unknown choice is the default; the file is not changed by that.
- Unknown keys stay. Everything known is written with its value, since scripts look into the file.
- `migrate.rs` takes files of all versions of the old program.
- `lists.rs` has what comes in numbers: shares, other boxes, channel lists, guides, searches. A slot keeps its number,
  the password of a share or box is stored under it.
- `look.rs` has what the theme files have. All of it stands in the settings from the first start on, as plugins read it
  there; choosing a theme copies its file into them, with what the file leaves open.
- Not here yet: key bindings, user menus.
- The program has a directory of its own (`--config`). At the first start `import` copies there what the old program has;
  the old directory is only read, so both programs can be used in turn without disturbing each other.
- `cargo run -p nn-config --example check -- FILE` lists the values of a file that are not taken as they stand.

## Menus

- `state/pages.rs` in the app has the main menu and the pages of the settings as data; a page lists only settings that
  do something. A setting that starts to work gets its line there.
- A change works at once: `State::settings_changed` takes over what the state goes by, `Program::setting_changed` does
  the rest (CEC, guide, language). The file is written when the last page closes, and at the end.
- Themes (`state/manage.rs`): all screens draw with `Skin::theme`, which can change while they are open. A theme is seen
  at once and stays; the old program asked on leaving whether to keep it. Colours have a page of their own, in percent.
  Those of the old program that nothing here is painted with are missing: subtitle, hint box, CA display, frames.
- The infobar (`nn_ui::InfoBar`, `state/reception.rs`): the main loop asks for size, signal and used space every second,
  only while something shows them. Logos are looked for once by the name or the id of the channel (`logos.rs`) and read
  by the thread for pictures. The dots behind the encryption systems and the line from /tmp/infobar.txt are left out.
- The coloured keys open menus of the viewer (`state/own_menus.rs`), with the numbers the old program writes. Entries of
  it that are not built here are kept and marked on the page. Only the menus of the four colours are there. An application
  for the red key goes first. A function is in the menu only while it makes sense.
- Copies (`state/manage.rs`, `copies.rs`): loaded or reset settings make the program start again, as much is only read
  then. A copy of the whole directory is made by `tar`; `tobackup.conf` names what else belongs to it. Only a copy of this
  program is taken back, not one of the old program, whose directory is another one.
- A directory or a file is chosen from a list (`state/browse.rs`); it can still be typed there.
- The network (`network.rs`, `state/network.rs`, `crates/net`): one thread does what is asked for and answers with
  `News`. Addresses go to a file of networkd or into the profile of iwd, whichever gives the interface its addresses;
  what neither of them cares for is only shown. They are taken up on leaving the page, after a question. WLAN is by iwd,
  Bluetooth by BlueZ. The proxy goes into the environment at the start, so a change counts from the next one.
  There are no settings for the time: the clock comes from timesyncd or from the channels.
- Network volumes (`state/volumes.rs`, `nn_net::{mount,hosts}`): the kernel mounts them itself, without helper programs.
  Those that are to be there from the start wait for the network, up to a minute; at the end all are unmounted, as the
  system knows nothing of them. Still missing: listing the shares of a server.
- The web server (`webserver.rs`, `state/web.rs`): its settings stay in nhttpd.conf. After a change the servers end on a
  thread of their own, as a client may still wait for the main loop, and start anew; so do they with a new certificate.
  The code for pairing is for the viewer alone. The log level of the old program had nothing to do here.
- The service page reads the channel lists (`Program::reload_lists`) and the plugins again; whoever keeps a copy of the
  lists gets the new ones there. The running channel stays on, also on another frequency; if it is gone, the first one
  comes. Information (`state/about.rs`, `sysinfo.rs`) shows the image and the box; the program asks for the numbers of
  the box again every five seconds. Bouquets are edited in `state/bouquets.rs`.
  The page about the running channel is in `state/reception.rs`; its numbers are asked for every second.
- The update (`update.rs`, `state/update.rs`) writes an image from the net or from a directory into a slot. The
  parameters the old program sent to an `update.php` are gone; the check every six hours only marks the entry.
- Settings that are not in neutrino.conf are on forms (`state/setup.rs`): lines made anew after each change, a `Place`
  says where a value is kept. The channel search (docs/scan.md) and the setup of
  the tuners (`state/tuners.rs`) use them and share `scan::Setup`; `Program::set_up_tuners` takes over what they changed.
  A text of a form is a `Words`; passwords are shown as stars and nobody can read them from outside.
  Still missing: the satellite finder and driving the motor by hand.

## Secrets

`crates/secrets`: `Secrets` asks a list of stores, the best first; `SystemdCreds` and `SealedFile` read what the old
program wrote. `adopt` takes the secrets out of a neutrino.conf, among them those the old one keeps there in clear text:
the passwords of other boxes and of the proxy. `is_secret` says which keys must not be shown.
The secret service of a desktop is still missing; it becomes a third `Store`.

## Texts

They are in `po`, see [translations.md](translations.md). The build script of `crates/locale` makes one list per language of
them. Files of the viewer in `/var/tuxbox/locale` go before them: `<language>.locale`, one `key text` per line. Tests see
that every language has every text and that every key named in the code has one.

A value stands in a text as `{name}`, filled by `Texts::with`. What counts something has a text for each form of the
language, `key.one`, `key.few`, `key.other`, with the number as `{n}`; `Texts::count` takes the right one, `trn` in the web
interface.
