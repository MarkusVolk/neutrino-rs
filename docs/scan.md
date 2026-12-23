# Channel scan

`crates/scan` goes through the transponders; what it needs of tables and files is in `crates/dvb` (`si`, `sources`,
`edit::scanned`).

- `Settings` is scan.conf. `target` and `marked` say what to scan, `request` makes the order for `Scanner::start`.
- `Scanner` owns the thread; a second start is refused. All news come as `Message`, the last is `Finished`. Only then the
  tuner is free again.
- `Tuner` is all it knows of the hardware: `BoxTuner` on a box, an invented sky in the tests (`fake.rs`).
- Everything is collected first. `save.rs` writes it at the end: channels, then bouquets, then the numbers. After an abort
  or without a channel no file is touched.
- `running::check` compares the transponder that is on with the lists; `Schedule` says when.
- Up to the program: stopping playback, recordings, the guide and streams before the start, the scripts of start and end,
  loading the lists again, and writing `Message::Dish` to frontend.conf.
- Not built: fast scan and bouquets of the network (BAT), as in the old program. Their settings stay in the file.

In the app `state/scan.rs` has the pages and the window, `Program::scan` the tuners:

- `Tuner::lend` closes the frontends and gives the setup to the scan; the next zap opens them again. TV is left before.
- The state counts as busy while a search runs. A zap, standby or the end of the program waits for it (`Later`), a due
  recording ends it. A test of the signal ends at once.
- Settings are written when the pages are left and before a start. The scripts `scan.start` and `scan.stop` run for the
  automatic search only.
