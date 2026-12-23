# Channels, bouquets, radio

`crates/app/src/state/shelves.rs`

- `State::channels` has all channels of the mode that is on, television or radio, in the order of the bouquets; those in
  no bouquet and those the last search missed are at the end. Everything goes by the places in it. A channel of the other
  mode brings its mode along (`place_of`), so the history, timers and clients need not care.
- A `Shelf` is the bouquets of a kind and the one that is open. `home` is where the viewer zaps, `shelf` is what the
  channel list shows; only a zap from the list makes it the new home. Left and Right turn to other bouquets, yellow
  shows the list of the bouquets.
- Radio has its picture on the OSD below everything else, as there is no video.

Other than in the old program: a channel can be added to the favourites, and the bouquet editor be opened, from the
options of the list instead of an edit mode of the list itself.

Not built: the box with frequency or next programme below the list, the panel beside it, recording and zapping while
moving in the list, jumping to a bouquet by its number, empty favourites, radio text.
