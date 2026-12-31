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

## Media libraries

`online.rs` looks for a programme in the public index of MediathekViewWeb, only when the viewer asks for it (green in
the details of a programme). `pick` decides whether a hit is beyond doubt: the same broadcast, the same
episode, or the only film of this name. Otherwise the viewer gets the list. What ORF and SRF offer is often shown in
their own country only, so it comes last and never plays by itself, but for programmes of their own channels.
