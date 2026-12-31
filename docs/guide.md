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
the details of a programme, OK in the timeline on one that is over or still to come) or records. `pick` decides whether
a hit is beyond doubt: the same broadcast, the same episode, or the only one of this name. Several of a name and length
count as copies only from an hour on, as the news of each day are alike. Otherwise the viewer gets the list. What ORF and SRF offer is often shown in
their own country only, so it comes last and never plays by itself, but for programmes of their own channels.

The timeline goes back as far as `epg_old_events` says, a week unless it is changed. What is still to come is often there
already; if it is not beyond doubt, OK goes to the channel as it does for what is on. Rewind and forward go
by whole days, as do the options.

Record on a programme that is over brings it from the library to the recordings (`loads.rs`, `nn_record::fetch`): `ffmpeg`
copies the streams of a file or an HLS list into a `.ts`, one film at a time, as `.ts.part` until it is whole. The same
key again stops it. With `recording_library` one that is still to come is loaded at once if it is there, else it gets a
timer. One that is on is recorded by the tuner and looked for beside it; what the tuner has goes once the whole
programme is there. That goes for all timers, those of a series, too:
the box looks once a day while they wait, when the recording begins and again when the programme is over. As nobody
watches, `is_certain` has to hold: a film of the same name will do, but of a show the texts have to agree, or last
week's edition would take the place of the next one. The file from the library holds the programme alone, so it has no
marks for its start, end or breaks.

The guide key opens the timeline, and pressed again the list of the marked channel, and so on. With `eventlist_epgplus`
off it only opens the list. In the channel list it opens the list of the marked channel first.
