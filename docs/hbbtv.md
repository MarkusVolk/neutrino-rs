# HbbTV

The browser is the program `neutrino-hbbtv` in `browser/`, in C on WPE WebKit and built with Meson. Without it in PATH there
are no applications. `hbbtv.js` is in each page and stands in for what HbbTV has and WebKit lacks, `sites` has a script for
some channels, which names their videos and lets a client in the network choose.

- `nn_dvb::ait` reads the applications of the running channel, on the PID the PMT names, for as long as it is on.
- `app/src/state/hbbtv.rs` has all that is decided: which application starts, what the browser says, its video, and what clients in the network do with it.
- `app/src/browser.rs` starts the program and carries the lines both ways. It ends when its socket is closed, after two seconds by force.
- `nn_hal::Hal::show_source` shows its pictures in place of the OSD, which has 1280x720 meanwhile.

On a box the browser takes the remote for itself, in a window the keys go through the program. Videos play in the player for films, without its bar; live TV returns when they end.

With `remote_colours` off the menu or home key opens a row with the four colours and the end over the page: left and right
mark, OK presses, any other key or 8 seconds close it. The browser draws it, as the OSD is not there. Other pages than
applications do not have it.

Scripts of `sites` for clients (`__neutrinoSite`, described in `hbbtv.js`): the menu of an application is the group `Menu`. While a page
names nothing but that, the answer waits a few seconds, so a script says `busy` only for what it alone knows. A script that finds
nothing leaves the page to its text and the keys. Tried on the SF8008 on 2027-01-01: ARD, ZDF, 3sat, arte, ORF ON, Play SRF, Joyn,
TELE 5 and SPORT1; what OK opens there, what plays, and the search where there is one (not in Play SRF and SPORT1). Play RTS and Play RSI are
the same application as Play SRF.

La7 has no names for clients yet. Its script gets the license of a film, starts the live stream, and opens La7 Play when an entry
leads there (`#la7play`). Tried on the SF8008 from Germany on 2027-01-01. Rai and Mediaset have no entry: Rai did not get past its
start page, and Mediaset knows PlayReady and Marlin only.

iVysílání of the Czech ČT needs no script, and has no names for clients either. Tried on the SF8008 from Germany on 2027-01-01,
with skipping. Nova has no entry: its archive is a programme guide that leads to a paid service.

Missing: the title of the page on external displays.
