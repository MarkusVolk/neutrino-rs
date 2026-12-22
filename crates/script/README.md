# nn-script

Runs the Lua plugins of the old Neutrino, unchanged, on the LuaJIT of the system.

Question of the trial: how much of the old API (1.103) do the existing plugins need, and does it bring the old widget
classes back? Answer: 36 of about 158 functions, and no. One screen of one plugin places things on the screen itself;
everything else is a menu, a dialog or a call without a picture.

## What the plugins use

Calls in the source of the six plugins of meta-neutrino, 2026-12-22 (comments and strings left out, globals compared
with the bytecode listing of `luajit -bl`). "provided" is what this crate has.

| Function | cloud | mediathek | moonlight | installer | remote | youtube | provided |
|---|---|---|---|---|---|---|---|
| `misc.new` | 2 | 1 | 2 | 1 | 1 | 1 | yes |
| `misc:getLanguage` | 1 | 1 | 1 | 1 | 1 | 1 | yes |
| `misc:startPlugin` | 1 | | 1 | | | | yes |
| `menu.new` | 4 | 1 | 2 | 1 | 1 | 4 | yes |
| `menu:addItem` | 22 | 13 | 13 | 14 | 7 | 24 | yes |
| `menu:exec` | 4 | 1 | 2 | 3 | 1 | 1 | yes |
| `menu:hide` | | 2 | | | | 1 | |
| `menu:addKey` | | 6 | | | | | |
| `menu:getSelected` | | 1 | | | | | |
| `menu:setFooter` | | 1 | | | | | |
| `messagebox.exec` | 2 | 6 | 2 | 4 | 2 | 1 | yes |
| `hintbox.new` | 2 | 1 | 4 | | 1 | 1 | yes |
| `hintbox:paint` | 2 | 1 | 4 | | 1 | 1 | yes |
| `hintbox:hide` | 2 | 1 | 4 | | 1 | 3 | yes |
| `neutrino()` | 1 | 1 | | 1 | 1 | 1 | |
| `neutrino:GetInput` | | | | 1 | 1 | | |
| `neutrino:remoteView` | | | | 1 | 1 | | |
| `neutrino:remoteClear` | | | | 2 | 1 | | |
| `neutrino:PaintBox` | | 1 | | | | | |
| `cprogresswindow.new` | | | | 1 | | | |
| `cprogresswindow:paint` | | | | 2 | | | |
| `cprogresswindow:hide` | | | | 2 | | | |
| `cprogresswindow:showStatus` | | | | 1 | | | |
| `cwindow.new`, `:paint`, `:hide` | | | | | 1 each | | |
| `cpicture.new`, `ctext.new` | | | | | 1 each | | |
| `curl.new`, `:download` | | 2 each | | | | | |
| `video.new`, `:PlayFile` | | 1 each | | | | 1 each | |
| `video:setSinglePlay`, `:setSkipRanges` | | | | | | 1 each | |
| `browser.available`, `.open` | | | | | | 1 each | |

| Menu item | cloud | mediathek | moonlight | installer | remote | youtube | provided |
|---|---|---|---|---|---|---|---|
| `back` | 4 | 1 | 2 | 1 | 1 | 4 | yes |
| `separatorline` | 6 | 3 | 3 | 4 | 2 | 6 | yes |
| `forwarder` | 9 | 6 | 7 | 9 | 4 | 12 | yes |
| `keyboardinput` | 2 | 2 | 1 | | | 2 | yes |
| `chooser` | 1 | 1 | | | | | |

| Constant | cloud | mediathek | moonlight | installer | remote | youtube | provided |
|---|---|---|---|---|---|---|---|
| `MENU_RETURN` | EXIT, REPAINT | EXIT, REPAINT, NONE | EXIT, REPAINT | EXIT | EXIT | EXIT, EXIT_ALL, REPAINT | yes |
| `RC` colours | red green yellow | all | all | red | red green | red green yellow | yes |
| `RC` digits | 1-9 | | 1-9 | 1-9 | | 1-3 | yes |
| `RC` others | | home record next | | home setup | home ok | | |
| `SCREEN` | | | | | OFF_X OFF_Y END_X END_Y | | |
| `DIR` | | CONFIGDIR | | | | CONFIGDIR | |
| `COL` | | BACKGROUND | | | | | |
| `CURL` | | OK | | | | | |
| `PLAYSTATE` | | | | | | LEAVE_ALL | |

| Lua itself | cloud | mediathek | moonlight | installer | remote | youtube |
|---|---|---|---|---|---|---|
| `require "json"` | | | | 1 | | 1 |
| `io` | popen | open | popen | popen | popen | open, popen |
| `os` | getenv | date, execute | | time | remove | date, execute, remove, time, tmpname |
| `debug` | | | | | | getinfo |

All use `string` methods; `math` and `table` where needed.

**Union:** 36 functions in 12 classes, 5 of the menu item types, 30 constants in 7 tables, one Lua module (`json`, pure
Lua, already a package of its own). The old API registers about 158 functions in 19 classes, and threads. Not used by
any of the six: `header`, `signalbox`, `configfile`, `filehelpers`, `hint`, `hourglass`, `stringinput`, threads, fonts,
`RenderString`, icons, saved screens.

## The runtime

`moonlight` was chosen. It uses menu, messagebox, hintbox and `getLanguage` with the fewest other things: 10 functions
in 4 classes, two constant tables, no window object, no `neutrino()`, no file access. `cloud` is next, with `chooser`
and `neutrino()` more; the others need a window, a player or the network.

- `Description::load` reads the `.cfg`, `Plugin::start` runs the `.lua` on a thread of its own.
- `Plugin::pump`, called by the main loop when `notify` rings, hands plain data (`Menu`, `MessageBox`, `Input`, `Hint`)
  to the app's `Host` and never waits. The app keeps the `Reply` and sends it when the viewer has answered. A dropped
  reply is a cancelled dialog, so a plugin cannot hang on a forgotten one.
- `Plugin::abort`, and dropping the `Plugin`, ends the script in a wait, in a loop, in a `pcall` and while a
  program runs (its process group is killed). LuaJIT runs no hooks in compiled code, so the compiler is off for plugins.
- Programs started with `io.popen` go through the trait `Commands`; `Shell` is the real one. The plugin gets the output
  when the program has ended.
- What is not provided raises an error in the script that names it. The old API ignored unknown fields.
- `close()` of a program returns true whatever its exit code was, as the LuaJIT of the images does without its 5.2 mode.
  `cloud` and `remote-access` take that value for success, so they never see a failure, in the old Neutrino either.

`tests/moonlight.rs` runs the plugin from meta-neutrino, or from `NN_MOONLIGHT_DIR`, and is skipped where it is not
found. Stubbed there: `neutrino-moonlight` with all its subcommands, and the start of a game. The other tests write
small scripts into cargo's target directory; two of them start `/bin/sh` with nothing but builtins.

## Work for all six

Lines of Rust in this crate, estimated against the 850 it has now; what the app has to draw or play is named, not
counted.

| Plugin | To add | Lines | The app needs |
|---|---|---|---|
| moonlight | nothing | 0 | menu, message box, hint, keyboard |
| cloud | item `chooser`, `neutrino()`, `read("*l")` | 50 | a choice in a menu item |
| installer | `cprogresswindow`, `GetInput`, `remoteView`, `remoteClear`, keys home and setup, `json` tried | 130 | progress dialog, keys to the plugin |
| remote-access | `cwindow`, `cpicture`, `ctext`, `SCREEN`, key ok | 100 | a window with a picture and a text |
| youtube | `video`, `browser`, `PLAYSTATE`, `DIR`, `menu:hide`, `os.execute`, `debug.getinfo` (mlua keeps `debug` out, a small replacement does), icon and timeout | 180 | player, browser |
| mediathek | `addKey`, `getSelected`, `setFooter`, `curl`, `COL`, `PaintBox`, keys record and next, item `chooser` with a list | 200 | footer, player |

Together about 650 lines, so the crate would end near 1500; the old binding has 7900.

Functions that need real drawing:

- `cwindow.new`, `:paint`, `:hide`, `cpicture.new`, `ctext.new`: used once, for the QR code of remote-access. One dialog
  "picture beside a text" in `Host` covers it; positions and sizes can be ignored.
- `cprogresswindow.*`: a standard dialog that the app needs anyway.
- `neutrino:PaintBox`: only clears the whole screen in mediathek. With menus as data there is nothing to clear.
- `video:PlayFile` and `browser.open` are the player and the browser, not drawing.

Not covered: plugins of others, which may use the window classes much more (`data/luaplugins` of the old tree, the
tuxbox plugin collection such as settingsupdater).

## Libraries

`mlua` (MIT) with `luajit` through pkg-config, `rustix` (MIT, or Apache-2.0) to end a process group. All that they bring
along is MIT or offers it.
