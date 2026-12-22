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
