# Plugins

`nn_script` runs Lua plugins, `crates/app/src/plugins.rs` everything that is started as one, `programs.rs` what has the
whole display, `state/away.rs` what happens meanwhile. The descriptions are those of the old program
(contracts/files.md, 6.1).

- Folders, the first with a name wins: `/etc/neutrino/plugins`, the setting `plugin_hdd_dir`, `/mnt/plugins`,
  `/usr/share/tuxbox/neutrino/plugins`. `--plugins DIR` has only this one. They are read at the start, with another
  language, and when a client asks for it.
- Shared objects (`.so`) are not run and not shown.
- A plugin that wants to be in the main, multimedia, settings or power menu is there; for the service, information,
  software and network menu, which are not here yet, it is in the list.
- The list of games shows those that have their files. The menus come back after a plugin unless its description says
  otherwise.
- A script runs behind a hint, Back ends it; what it said is shown at its end.
- A program with `fullscreen` gets the display and the input devices. What needs the screen meanwhile (standby, a zap
  timer, switching off, a client that zaps) ends it and is done afterwards; recordings go on in the background.
