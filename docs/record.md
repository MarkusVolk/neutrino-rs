# Recordings

`crates/record` makes them, from the packets of the demux to the finished files, and knows what is there.

- `Recording::start` takes a `Job` (what), `Options` (the settings), `Drives` (where) and a `Source` (the packets).
  `PacketReader` in `crates/dvb` is the source on a box. The program asks `status` and `became_scrambled` every 5
  seconds, hands on each new PMT with `update`, and ends it with `finish`.
- One thread reads, one writes. The file grows every 250 ms, as a player may be right behind, and goes to the drive in
  steps of 4 MB. After a lost packet or an overflow it goes on; only a full or missing drive ends it.
- The file starts with a PAT and room for a PMT of the recorded streams, which `update` writes again.
- A web channel: a `Source` that gives a transport stream with its own tables, and `Job::pmt` None.
- `MovieInfo::update` is the way to change the xml of a recording: it changes what is in the file now. Everybody else
  who writes what was read earlier takes away the marks set meanwhile.
- `Timeshift` only decides; what it orders, the program does with a `Recording` of that kind. `timeshift::clean` at the
  start of the program.
- `library::Scan` searches in the background. Give it the entries of the last search, then it reads only what is new.
- `marks::Timeline` makes marks of the running status in the guide, for `finish`.
- Not here: choosing a tuner, waiting for one, timers, scripts, covers, finding breaks by the logo, cutting files.

# Films on the screen

- `state/films.rs` in the app has the list, `state/film_wall.rs` the wall of covers; yellow changes from one to the other,
  which `moviebrowser_wall` remembers.
- `nn_record::episodes` has the rules that tell episodes from films. The web interface goes by the same ones.
- A group (a series, or films with the same title) opens as a wall of its own above that with all. After an episode the
  viewer is there again.
- Still missing: sorting by more than date and title, the filter, marking several films, search by letters, editing what is
  known of a film, copying and cutting, covers from TMDB, the menu of the folders.
