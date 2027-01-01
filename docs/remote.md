# Clients and the program

`crates/app/src/remote.rs` and `remote/` are what the web server (docs/web.md) asks: `Remote` has all traits of
`nn_web::tv` and `Viewer`.

- The state belongs to the main loop. `Remote::ask` sends it a `Job` and waits 5 s. What it did not begin by then is
  not done later either; what it began is waited for.
- `Host` is the program as a job sees it, so that tests need no box.
- The guide, the lists, the texts and copies of a few settings are read in the thread of the client. So is all that is
  slow: files, secrets, the encoding of pictures.
- `state/remote.rs` puts the screen into words, chooses and presses. `state/over.rs` has what lies over all layers:
  notes and the question for the viewer.
- While a question for the viewer is on the screen, or one whether a film is to be deleted, clients get neither the
  text nor a picture, and tools do nothing. Keys are refused only while a question gives access.
- Clients press the keys of a classic remote, also where the viewer has a smaller one.
- The tools (`remote/tools.rs`, `remote/library.rs`, described in `crates/web/src/mcp/tools.json`) are one table for MCP,
  `/api/v1/tools`, neutrino-cli and the assistant. Each request of a model carries all of it, so a new function becomes an
  argument of a tool there is before it becomes a tool. Lists say how much they leave out.
- `--no-web` leaves the servers off. If they cannot start, that is a line in the log.

## What the program cannot do yet

Answers are honest: `false`, nothing, or a text that says so. `/api/v1` then says 501 `not-possible`, `/control` its
error.

| What | Answer |
|---|---|
| streaming to clients | 501; the playlists of `/control` name port 0 |
| mounting, search for hosts and shares | not supported; the settings of shares can be read and written |
| list of drives | empty |
| covers | none are fetched |
| media folders | the tool says so |
| screenshot of the video without the OSD | not possible, the box gives both in one |
| signal, CA systems, sub channels, PID of the PMT | nothing or 0 |
| rate and format of the picture, rate and channels of the sound | unknown |
| choice of the picture format, stopping the decoder or the guide | refused |
| parental lock | off, cannot be switched on |
| bouquets | edits are written at once; a lock is refused |
| loading the settings again | refused |
| sending timers to another box | refused |
| logos under the names Enigma2 uses | not found |

Channel lists are read at the start, so clients see changes after the next one.
