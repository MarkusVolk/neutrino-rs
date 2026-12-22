# Plugins

`nn_script` runs Lua plugins, `crates/app/src/plugins.rs` everything that is started as one, `programs.rs` what has the
whole display, `state/away.rs` what happens meanwhile. The descriptions are those of the old program
(contracts/files.md, 6.1).

- Folders, the first with a name wins: `/etc/neutrino/plugins`, the setting `plugin_hdd_dir`, `/mnt/plugins`,
  `/usr/share/tuxbox/neutrino/plugins`. `--plugins DIR` has only this one. They are read at the start, with another
  language, and when the viewer or a client asks for it.
- Shared objects (`.so`) are not run and not shown.
- A plugin that wants to be in the main, multimedia, settings, service, information or power menu is there; for the
  software and network menu, which are not here yet, it is in the list.
- The menus come back after a plugin unless its description says otherwise.
- A script runs behind a hint, Back ends it; what it said is shown at its end.
- A program with `fullscreen` gets the display and the input devices. What needs the screen meanwhile (standby, a zap
  timer, switching off, a client that zaps) ends it and is done afterwards; recordings go on in the background.
- A plugin with `terminal` gets a terminal (`nn_terminal`), one with `shellwindow` shows there what it says. Menu or OK
  held opens the menu with the on-screen keyboard, Ctrl+C, Tab, scrolling back and the end; Back is Escape, held for a
  second it ends the terminal. Letters come from the setting `font_file_monospace` or `shell.ttf` in
  `/var/tuxbox/fonts` or `/usr/share/tuxbox/fonts`. Pictures are Sixel.
- Whole keyboards (letters, space and Shift) are taken while text is wanted, in a terminal and in every text input,
  with the layout of `/etc/vconsole.conf`. A desktop keeps its own; the keys come through the window there.
- Clients see that a terminal is there, but neither read nor type in it: it may be a shell. The output of a
  `shellwindow` they can read.

# Games

`nn_games` finds the systems of `/usr/share/tuxbox/neutrino/games`, their games and the covers (contracts/files.md, 6.4),
`crates/app/src/games.rs` has the threads for that, `state/games.rs` the wall, `nn_ui::WallScreen` draws it.

- The wall has the games of the emulators and the plugins of the kind game that have their files. Without any of these
  it is a list of the game plugins, which offer the installer.
- It shows at once what was found the last time, and searches again each time it opens or something started from it ends.
- `nn_pictures` reads JPEG, PNG and SVG (nanosvg, as in the old program) in a thread at the size they are shown in. The
  screen names what is missing (`nn_ui::Pictures`), one at a time, so that nobody waits for what has left it.
- Covers are fetched with `curl` and made small with `ffmpeg`; a picture that is there is never replaced.
