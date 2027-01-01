# Films, music, internet radio and pictures

Main menu > Multimedia. The checklist is `docs/checklist/gui.md`, GUI-PLAY-01 to 04, GUI-MEDIA, GUI-MUSIC, GUI-PIC,
GUI-UPNP and GUI-FILE.

## Where it is

| File (`crates/app/src`) | What it does |
| --- | --- |
| `media.rs` | reads directories, playlists (M3U, PLS), lists of stations and pictures of the network, each in its own thread |
| `upnp.rs` | finds media servers and reads their folders |
| `state/media.rs` | what the screens share: the end and the return of live TV, the answers of `media.rs` |
| `state/disk.rs` | the file browser, for files and media servers alike |
| `state/jukebox.rs` | music and stations |
| `state/turntable.rs` | the large cover beside the titles, and the turntable that fills the screen |
| `state/gallery.rs` | the list of pictures, the slide show |
| `state/reel.rs` | several films one after the other |

`crates/ui/src/photo.rs` shows a picture on the whole screen, `crates/pictures` reads JPEG (turned the way the camera
says), PNG, GIF (its first picture), WebP, BMP and SVG.

## What is different from the old program

- Live TV goes on, small, until the first title or picture is on. It comes back when the last of these screens is left.
- The cover of a title takes the place of the small TV picture.
- Keys mean the same all the time instead of having three pages: the coloured keys are for the list, left and right play
  the title before and after, play stops and goes on, rewind and forward jump 20 seconds. The rest is in the options.
- Music goes on while the viewer looks for more, at a folder of a media server and at pictures.
- A media server is shown like a directory. OK on a title plays all titles beside it from there on; green plays what is
  in the marked folder.
- Pictures can be enlarged to one and a half and twice the size of the screen; the arrows move them then.
- Only the picture viewer was open to a film that plays; now none of these entries is.
- The directory of stations is radio-browser.info, as that of Icecast is empty. It shows the 1000 most popular ones in the
  language of the menus. The last answer is kept for when there is none. Shoutcast needs a key nobody gets any more and
  is left out.

Not built: mounting ISO images (GUI-PLAY-05), recording a station (GUI-MUSIC-28), RAW, HEIC, AVIF and JPEG XL pictures.
