# HbbTV

The browser is the program `neutrino-hbbtv` of the old Neutrino, unchanged. Without it in PATH there are no applications.

- `nn_dvb::ait` reads the applications of the running channel, on the PID the PMT names, for as long as it is on.
- `app/src/state/hbbtv.rs` has all that is decided: which application starts, what the browser says, its video, and what clients in the network do with it.
- `app/src/browser.rs` starts the program and carries the lines both ways. It ends when its socket is closed, after two seconds by force.
- `nn_hal::Hal::show_source` shows its pictures in place of the OSD, which has 1280x720 meanwhile.

On a box the browser takes the remote for itself, in a window the keys go through the program. Videos play in the player for films, without its bar; live TV returns when they end.

Missing: pages opened by plugins, with their resolver and the parts to skip; the title of the page on external displays.
