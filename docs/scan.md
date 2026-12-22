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
