# Smaller parts, and where they differ from the old program

- **First start** (`state/wizard.rs`): works without any channel list. Its pages show the settings that came with the
  package; it comes again until it was gone through or left with the menu key.
- **Speech** (`crates/speech`, `state/speech.rs`): eSpeak NG and ALSA, both loaded when the first text comes. Holding the
  help key switches it on and off.
- **AdZap** (`state/ad_zap.rs`): once, or each time the channel is left until its programme ends; said 15 seconds before.
- **Guide of other transponders** (`state/guide_scan.rs`): read by a free tuner. What a recording needs is never taken.
- **Service table**: compared with the lists while a channel is on; what changed counts at once, not only in standby.
- **Streaming**: a channel goes out over HTTP with a PAT and a PMT of its own. Boxes at home find each other by SSDP.
- **Covers**: from the guide, the pictures of the stations and, with a key given to the build (`TMDB_API_KEY`), TMDB.
  A cover chosen by hand stays.
- **Marks at advertisements**: found after a recording by the logo of the channel that is missing meanwhile.
- **Radio text**: of MPEG and AAC stations, in a box above the infobar.
- **Search** (`state/finder.rs`; `state/timeline.rs` is the view side by side): a programme that several channels share is
  there once.
- **Lock of the remote control**: menu, then OK, ends it. Clients of the web interface are not locked out.
- **Hidden menu entries and own menus** (`state/own_menus.rs`): there is no PIN; the parental lock is gone altogether.
- **Films** (`state/film_tools.rs`): a cut film gets new times from its beginning, so that every player can jump in it.
  What is changed of a film is saved at once, for all that are marked if some are.
- **Pictures of places** (`stills.rs`): while a jump is being made, ffmpeg reads the nearest whole picture beside the
  player, one at a time. The jump waits a little longer for it. Not for streams.
- **Timers of other boxes** (`state/other_boxes.rs`): the name of the box stands in front. They can be fetched, sent and
  deleted, but not edited in place. If fetching one leads to a question about a conflict, it stays on the other box, too.
- **From the phone to the TV** (`nn_web::renderer`, `nn_web::ssdp`, `state/cast.rs`): the box is a UPnP media renderer
  (DLNA). It takes addresses of `http` and `https`, only from the home network, and not where the web interface wants a
  password, as a phone cannot sign in. It does not take the screen from a film or a plugin of the viewer. After a title
  or a picture live TV stays away for 8 s, as another one may follow. There is no list of what comes next, the phone
  sends it.
- **Volume by the arrows**: in the quick menu, for a remote control without keys for it.
- **Web channels**: if one does not play because the name of its address is unknown or blocked, a message says so.
- **Recording radio of the internet** (`state/radio_tape.rs`, `nn_record::radio`): the record key takes the marked station of
  the internet radio, or the web channel that is on in radio mode, and stops it again. Each song becomes a file with
  its names, in a directory for the station below the music in `radio`, cut where the station says that another one
  plays; the sound stays as it is sent. What is short or has no title falls away, a song that is there already, too, and
  one without its beginning or its end says so in its name. A station of HLS names no songs and becomes a single file.
  It goes on for at most the hours of a recording without a programme. It goes on in standby.
- **Picture in picture** (`state/pip.rs`, `Pip` in `main.rs`): where the display has a plane for it (`Hal::can_pip`).
  Yellow keeps the running channel as a small picture and closes it, Next swaps the two, Play in the channel list takes
  the marked channel. It has a tuner of its own unless the transponder is the same. It ends for a film, a page, a
  plugin or a program, as they need the memory, and in radio mode.

Left out: subchannels with the director mode, fading of windows, the dots behind the encryption bar,
weather, OMDb, YouTube and Shoutcast (each needs a key of its own), plugins as `.so`.
