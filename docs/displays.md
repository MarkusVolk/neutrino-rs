# Displays beside the TV set

`state/display.rs` says once what is on: channel, film, music, page or standby, with programme, progress and the entry
that is chosen in a menu. `display.rs` makes of it what the two kinds of displays show, four times a second at most, and
writes only what has changed.

## The front of the box

It is a line of characters the kernel drives (`linedisp`, found below `/sys/bus`).

- Up to four characters: the number of the channel, or the clock if the info line is set to it. Films, music and pages
  show the clock, as titles cannot be read there.
- More characters: the name of the channel, the title of a film or of music, or the entry of the menu that is chosen.
  The driver scrolls what is too long, unless that is switched off.
- The volume stands there for four seconds when it changes, the clock in standby.

## A picture frame (lcd4linux)

A thread writes the same files to `/tmp/lcd` as the old Neutrino, so configurations made for it go on working, and
starts, restarts or stops the systemd unit `lcd4linux.service`.

- The kind of frame, its look and its brightness are on one page with the rest, and count at once.
- A menu that is open is shown as a picture, 150 ms after the last key and every 300 ms at most, only while lcd4linux
  runs.
- What only the viewer may read, as a pairing code, is not written as text.
- `radiotext`, `mode_cam` and `tuner_ber` always say no or 0. The weather files are not written yet, and there is no
  switch for the analog clock, as no image has its pictures.
