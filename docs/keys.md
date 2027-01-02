# Keys

A profile (`crates/ui/profiles`) says which key of a device means what. What the viewer changes is in `keys.conf` beside
the settings, in the words of the profiles, and only the differences: `KEY_HELP = command screenshot`,
`KEY_EPG = none`, `hold KEY_BLUE = stop`. A file saved on the page looks the same and can be loaded again.

- One key has one function on all screens. The old program has a list for each screen; here the function of a key is what
  the screen makes of it. A function may have several keys. A key chosen for a function loses the one it had.
- Up, down, left, right, OK and back keep their keys.
- As long as there is no `keys.conf`, keys that somebody had changed in the old settings are taken over where the key is
  free here (`state/bindings.rs`).
- `key_hold_duration`: 0 is off, and then every key acts when it is pressed. Otherwise a key that means something else
  when held acts when it is let go, which an infrared receiver tells late. The old `longkeypress_duration` is taken over
  once; there 499 was off.
- `remote_colours` off is for a small remote: the keys are those of the profile `dpad`, no screen shows colours, and what
  they do is in the options menu, on live TV in the quick menu. The first start asks for it.
- Without holding, the menu key opens the options of a list; on live TV they are in the main menu.
- `repeat_blocker` and `repeat_genericblocker` count for all keys that repeat.
- Holding the help key switches the speech on and off, on all screens, also with holding off.
- Which formats the format keys step through cannot be chosen: they go through all of them. The key for the next
  resolution takes only what the display can show, and asks whether it is seen.
- Blue opens the quick menu, on live TV and during a film. Where no key is for blue it is in the main menu; holding OK
  opens it, too. `usermenu_tv_blue` of the old program is not read; one of the own menus can be put on blue.
- Yellow is for picture in picture where there is one. Once `command pip` has a key of its own, yellow opens its menu
  again; what is in it by itself is in the quick menu, too.
- Not there: keys for the bookmarks and for cutting recordings.
