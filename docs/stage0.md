# Stage 0: the trial

Question: is Rust on libstb-hal good enough on the SF8008? Measured against the old Neutrino on the same box:
zap time, RSS, binary size, build time. One window, one channel list, real zapping, one Lua plugin.

## Rules
- `crates/hal` is the only crate that knows libstb-hal; the only one with `unsafe` besides the ioctls in `crates/dvb`.
- `dvb`, `ui`, `script` do not depend on each other nor on `hal`. `app` joins them.
- Screens receive actions, never keys. Nothing blocks the main loop; threads own their data and send messages.
- Crates: MIT, BSD, Zlib, ISC or dual MIT/Apache only (the program is GPL-2.0-only; no Apache-2.0-only). Few and small.
- No hacks for one box. Text in English. Comments short, saying why.
- Every parser has unit tests; `cargo test`, `cargo clippy` and `cargo fmt --check` are clean.

## Interfaces
`nn_dvb`: `ChannelId(u64)` as in the old src/zapit/types.h; `lists::load(dir) -> Result<Lists>` (services.xml,
bouquets.xml, ubouquets.xml, myservices.xml of an existing ZAPITDIR, read only); `Frontend::open/tune/lost_lock`
(frontend.conf, single LNB; DiSEqC only as a type for later); `psi::{Pat, Pmt}` with a section reader on
/dev/dvb/adapter0/demux*; `zap::resolve(..) -> Pids { pcr, video: Option<(pid, VideoCodec)>, audio: Vec<Audio>, pmt }`.

`nn_ui`: `Canvas<'a> { pixels: &'a mut [u32], width, height, stride }`, ARGB as the HAL wants it, with a damage
rectangle returned after drawing; `Theme` read from the old `.theme` files; fonts; `Action`; `Profile` (key code to
action, from a text file); `trait Screen { fn on_action(&mut self, Action) -> Reply; fn draw(&mut self, &mut Canvas) }`;
`ListScreen` looking like the old channel list.

`nn_script`: runs an existing Lua plugin on LuaJIT. The host side is a trait `Host` (show menu, message box, hint,
progress, language ...), so that `app` decides how it looks and tests can fake it.

`nn_hal`: safe wrapper: init/exit, OSD buffer + blit(rect), key events, live start/stop with PIDs, volume, screenshot.

## Result (2026-12-22, SF8008)
Both programs, two rounds each over the same nine free HD channels, from the request until the player reports
"playing". The old one was asked by `/control/zapto`, the new one by a key.

| | old | new |
|---|---|---|
| zap, median of 18 | 2337 ms | 1968 ms |
| zap, mean of 18 | 2127 ms | 2056 ms |
| RSS after the round | 199-206 MB | 113-118 MB |
| anonymous memory | 136-143 MB | 71-75 MB |
| threads | 54-56 | 25 |
| binary, stripped | 8.1 MB | 1.5 MB |
| build | 136 s (do_compile) | 5.5 s |

- The zap times are the same within the scatter: single channels differ by up to 1.1 s between two rounds. Both use
  the player of libstb-hal, and most of the time is spent there; tuning, lock, PAT and PMT take 0.2 to 1.1 s.
- Memory, size and build time are no fair comparison: the new program has no EPG, timers, web server or HbbTV yet.
- moonlight.lua runs with its menu, hints and keys. cloud.lua stops at `neutrino()`, which is not there yet; five of
  the seven plugins of meta-neutrino use it, besides cwindow, ctext, cpicture, cprogresswindow, video and curl.

Known limits: a PMT that changes after the zap is not noticed; the audio track is the first one, the old program
prefers AC3 as set by the user.
