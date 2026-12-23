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

# Timeshift

`state/shift.rs` in the app carries out what `Timeshift` orders.

- Pause holds the live picture at once, while the player reads on; the file is begun behind it. Pressed again, the picture
  goes on from what was read. If that does not reach far enough, the film player goes on in the file.
- The key that winds back opens the file a minute before now. There the keys that wind jump 1, 3, 10 and 20 minutes, and
  a jump past the end leads to live TV, as Back and Stop do. The file goes on until the next zap.
- A recording of the channel serves as well, so no second file is written.
- It has a use of its own among those of the tuners: everything the viewer or a timer wants takes its tuner.
- Record asks whether to begin with what the timeshift has. Then it gets the number of a timer, and its tuner is one of a
  recording.
- The numbers of timeshifts begin at 2^31, those of the timers are smaller.
- With few keys the quick menu has both, pause and the way back.
- Other than in the old program: play and pause no longer open the films; the quick menu has them. A web channel is only
  held, there is no file of it.

# Films on the screen

- `state/films.rs` in the app has the list, `state/film_wall.rs` the wall of covers; yellow changes from one to the other,
  which `moviebrowser_wall` remembers.
- `nn_record::episodes` has the rules that tell episodes from films. The web interface goes by the same ones.
- A group (a series, or films with the same title) opens as a wall of its own above that with all. After an episode the
  viewer is there again.
- Still missing: sorting by more than date and title, the filter, marking several films, search by letters, editing what is
  known of a film, copying and cutting, covers from TMDB, the menu of the folders.
