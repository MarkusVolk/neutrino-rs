# Programme guide

`crates/epg` owns it, from the sections to the questions the program asks. Files as in docs/contracts/files.md, 4.

- `eit.rs` reads sections, `store.rs` keeps programmes packed, sorted by start for each channel. Which of two at the
  same time stays is decided in `overlapped`.
- `Store::now_next` goes by the table of the watched channel, and by the clock where it says nothing.
- `read.rs`: `Reader::present` and `Reader::schedules` run in a `Task` each, one pair for a channel. `Notice` says what
  is new. `Clock::now` is None until the clock is right.
- At another channel drop the tasks before starting the new ones. In standby call `Store::pause_live`.
- `scan.rs` only decides; whoever tunes calls `complete` at `Notice::Complete`.
- `Upkeep::due` says what the housekeeping has to do, asked every `PERIOD`.
- `saved.rs` and `xmltv.rs` work on files; downloads, `epgdone.sh` and setting the clock belong to the program.
