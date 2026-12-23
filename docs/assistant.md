# Assistant

Main menu > Multimedia > Assistant, once it is switched on (Settings > Assistant). The checklist is GUI-ASSIST and
GUI-MSET-19 to 23.

| File | What it does |
| --- | --- |
| `crates/assistant` | the conversation: `model.rs` (Claude or a server that speaks the protocol of OpenAI), `server.rs` (MCP servers), `sentences.rs` (what works without a model), `hearing.rs` (when somebody stops speaking, and a server that writes it down) |
| `crates/app/src/assistant.rs` | one thread for each question; the box as the web server sees it, for the tools |
| `crates/app/src/state/assistant.rs` | the window and the pages of its settings |

- All requests go through `curl`, with addresses and keys over its standard input, so that no list of processes shows them.
- What was said before is sent back unchanged: a model may refuse a conversation that was edited. Another model, key or
  server begins a new one.
- It gets the tools of `nn_web::mcp` without those of the screen, for its window is the screen. The window makes room for
  what is to be shown and is there again if that fails.
- A conversation says goodbye to its MCP servers when it is dropped; that takes a while, so never on the main loop.
- Keys and tokens are among the secrets. Without an address a server loses its token, too.
- The model is `claude-opus-5-6` unless another one is set. Anthropic keeps what is sent to it for 30 days.

This box as a server for others is on the page `assistant_setup.box_server`. Switching it on makes a token if there is
none. The token is shown on a page only the viewer can read.

Tried against servers of the tests only: no real model, no microphone and no server for speech so far.
