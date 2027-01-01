# neutrino-rs

The Neutrino of set-top boxes, written anew in Rust: live TV, recordings, guide, HbbTV, films, music and games, by remote
control, by browser and by assistants. It runs on boxes with a mainline kernel (libstb-hal), and on a PC for trying it.

Most of the code was written with Claude, directed and tested by Markus Volk.

    . ./env.sh host        # or sf8008: the SDK and the libraries of a target
    cargo test --workspace
    cargo build --release -p neutrino-rs

Settings are in the format of the old program and are taken over at the first start (`--import`).

- `crates/app` is the program; `state.rs` turns events into effects, `main.rs` carries them out.
- `crates/ui` has the screens, `crates/web` the web server, the others one task each.
- `browser` is the program for HbbTV pages, `data` what is installed beside the programs: icons, texts, themes, the pages of
  the web server and the settings of the first start.
- `docs/*.md` say how the parts work and where they differ from the old program; `docs/more.md` has the small ones.
- `docs/contracts` are the formats and protocols others rely on, `docs/checklist` what the old program does.

Copyright (C) 2026-2027 Markus Volk. Free software under the GNU General Public License, version 2 (`COPYING`); the
texts, icons and themes come from Neutrino and belong to their authors, `docs/logos.md` names those of the logos.
