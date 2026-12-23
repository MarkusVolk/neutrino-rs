# Keys

A profile (`crates/ui/profiles`) says which key of a device means what. What the viewer changes is in `keys.conf` beside
the settings, in the words of the profiles, and only the differences: `KEY_HELP = command screenshot`,
`KEY_EPG = none`, `hold KEY_BLUE = stop`. A file saved on the page looks the same and can be loaded again.

- One key has one function on all screens. The old program has a list for each screen; here the function of a key is what
  the screen makes of it. A function may have several keys. A key chosen for a function loses the one it had.
- Up, down, left, right, OK and back keep their keys.
- As long as there is no `keys.conf`, keys that somebody had changed in the old settings are taken over where the key is
  free here (`state/bindings.rs`).
- `longkeypress_duration`, `repeat_blocker` and `repeat_genericblocker` count for all keys that repeat.
- Holding the help key switches the speech on and off, on all screens.
- Which formats the format keys step through cannot be chosen: they go through all of them. The key for the next
  resolution takes only what the display can show, and asks whether it is seen.
- Not there: keys for picture in picture, for the bookmarks and for cutting recordings, unlocking the remote control.
