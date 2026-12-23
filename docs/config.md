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
- Not here yet: key bindings, theme, user menus.
- The program has a directory of its own (`--config`). At the first start `import` copies there what the old program has;
  the old directory is only read, so both programs can be used in turn without disturbing each other.
- `cargo run -p nn-config --example check -- FILE` lists the values of a file that are not taken as they stand.

## Menus

- `state/pages.rs` in the app has the main menu and the pages of the settings as data; a page lists only settings that
  do something. A setting that starts to work gets its line there.
- A change works at once: `State::settings_changed` takes over what the state goes by, `Program::setting_changed` does
  the rest (CEC, guide, language). The file is written when the last page closes, and at the end.
- Still missing: video, network, front panel, storage, multimedia, themes, fonts, screen, start channel, key bindings,
  personalization, managing the settings; choosing a directory from a list instead of typing it.
- The service page reads the channel lists (`Program::reload_lists`) and the plugins again; whoever keeps a copy of the
  lists gets the new ones there. The running channel stays on, also on another frequency; if it is gone, the first one
  comes. Information (`state/about.rs`, `sysinfo.rs`) shows the image and the box; the program asks for the numbers of
  the box again every five seconds. Still missing there: bouquet editor, deleting channels, update,
  the technical data of the channel.
- Settings that are not in neutrino.conf are on forms (`state/setup.rs`): lines made anew after each change, a `Place`
  says where a value is kept. The channel search (docs/scan.md) and the setup of
  the tuners (`state/tuners.rs`) use them and share `scan::Setup`; `Program::set_up_tuners` takes over what they changed.
  Still missing: the satellite finder and driving the motor by hand.

## Secrets

`crates/secrets`: `Secrets` asks a list of stores, the best first; `SystemdCreds` and `SealedFile` read what the old
program wrote. `adopt` takes the secrets out of a neutrino.conf, among them those the old one keeps there in clear text:
the passwords of other boxes and of the proxy. `is_secret` says which keys must not be shown.
The secret service of a desktop is still missing; it becomes a third `Store`.

## Texts

`crates/locale` reads the locale files of the old program. Texts it does not have are in `crates/locale/texts`, in all four
languages; a test compares their keys.
