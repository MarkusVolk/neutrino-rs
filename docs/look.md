# Look: sizes, area, screensaver, pictures of the screen

- `state/style.rs` reads the settings into `Chosen`; `Skin` carries it: `Fonts` the sizes and the zoom, `Style` the
  windows and menus. Screens take it when they are made. A change makes the list and the open pages anew.
- The OSD has 1920x1080 everywhere; the display scales it to the window or the screen.
- A size belongs to a kind of text (`nn_ui::Text`), counted in lines of a picture with 720. Kinds the old program had and
  this one has no use for are not on the pages: titles of single windows, EPG Plus, file browser, film browser (it uses
  the sizes of the channel list), radiotext, text subtitles.
- A new font for the teletext and the terminal counts from the next start.
- The area: `margin_left`, `margin_top`, `margin_right`, `margin_bottom` in points of 1280x720, taken once from the
  corners of the old preset that was in use. The page shows the border while it is open. The two presets are gone.
- `video_dim`: the picture is darker, by 40 percent unless set otherwise, behind menus, dialogs and the guide, not behind the channel list and the bars.
  libstb-hal does it with the blit that shows the menu, and leaves a picture inside a menu as it is.
- `Effect::Clear` tells the state that nothing is on the screen any more, so that the next drawing is a whole one.
- Screensaver (`state/saver.rs`): in radio, with music, over a film that stands and over live TV that is held. The first
  key only ends it; volume, mute and power keys work at once. A message ends it, too. The clock has no seconds; the text
  below it is the title that is on. It covers the whole screen, not only the area.
- Pictures of the screen: the command `screenshot`, on `KEY_GAMES` or `KEY_SYSRQ`. They have the size the box gives;
  `screenshot_mode` and `screenshot_scale` are not used. Several in a row only with nothing open.
- The time zone is offered where the program runs as root and `/etc/timezone.xml` names zones the box has.
- Not there: fading of windows.
