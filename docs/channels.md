# Channels, bouquets, radio

`crates/app/src/state/shelves.rs`

- `State::channels` has all channels of the mode that is on, television or radio, in the order of the bouquets; those in
  no bouquet and those the last search missed are at the end. Everything goes by the places in it. A channel of the other
  mode brings its mode along (`place_of`), so the history, timers and clients need not care.
- A `Shelf` is the bouquets of a kind and the one that is open. `home` is where the viewer zaps, `shelf` is what the
  channel list shows; only a zap from the list makes it the new home. Left and Right turn to other bouquets, yellow
  shows the list of the bouquets.
- Radio has its picture on the OSD below everything else, as there is no video.

# Web channels

`crates/dvb/src/webchannels.rs` reads the lists (xml, m3u, bouquets of Enigma2), `crates/app/src/webchannels.rs` finds
and loads them, `crates/app/src/state/streams.rs` plays them.

- Lists from files and the kept copies of those from the network are there at the start. A thread loads the latter anew
  and tries again after 10, 30 and 300 seconds; only a list with other content loads the channels again.
- The channels are bouquets of the kind `Web` behind all others, so their numbers do not move those of the tuners.
- `State::bring_on` decides whether a channel goes to a tuner, to the player, or first to a script. The script gets the
  address in `arg` and returns the streams as JSON; `best` takes the one for the resolution that is set.
- A stream that ends is opened again after 3 seconds, as often as is set, for the first channel after the start ten
  times. One that never came on leads back to the last channel of a tuner.
- `state/sources.rs` has the pages with the lists and the XMLTV guides. A change is read at once, not when the page is
  left; an entry is changed or removed from a menu of its own.
- `guide.rs` imports the XMLTV guides in a thread: files and kept downloads at once, then those of the network if they
  are other than before, and all of them every hour. A channel finds its programmes by `tvg-id` or the maps of the user.
- An error in a script unwinds through LuaJIT. So the program must not be built with `panic = "abort"`; `main` ends it
  after a panic itself.

Not built: asking the name servers why a stream does not come, tuners shared with other boxes.

Other than in the old program: a channel can be added to the favourites, and the bouquet editor be opened, from the
options of the list instead of an edit mode of the list itself.

`state/marked.rs` has what the list says about the marked channel: the programmes to come or a text beside it, the box
below, the logo in the head, and the keys that act on that channel. The small picture is the video itself, in the part
`State::window` names; the list leaves a hole there.

Not built: jumping to a bouquet by its number, resetting the "new" marks one by one, radio text. After typing a number
the kind of the bouquets only changes if the channel is in none of the kind that is open.
