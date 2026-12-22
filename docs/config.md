# Settings

`crates/config` owns them. The file stays `key=value` in the format of the old program (docs/contracts/files.md, 0.2),
because scripts and plugins read it.

- `table.rs` is the one place that knows a setting: key, type, default, range or choices, text. Menu, web interface and
  MCP are made from it. A new setting is one line there.
- `Settings::get` and `set` are typed. What the box decides (CEC, video mode) comes in by `set_default` at the start.
- Out of range is brought into range, an unknown choice is the default; the file is not changed by that.
- Unknown keys stay. Everything known is written with its value, since scripts look into the file.
- `migrate.rs` takes files of all versions of the old program.
- Not here yet: secrets, key bindings, theme, the numbered lists (shares, remote boxes, web channel lists, user menus).
- `cargo run -p nn-config --example check -- FILE` lists the values of a file that are not taken as they stand.
