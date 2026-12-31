# Web server

`crates/web` owns it. Contracts: docs/contracts/web.md, docs/contracts/mcp.md, docs/contracts/files.md 1.2, 1.7, 1.13.

- `http/` is the server: a thread for each connection, limits in `Limits`, files in `Files`. It knows no routes.
- `tls.rs` gives rustls its cryptography: TLS 1.3, P-256, ChaCha20-Poly1305 and AES-128-GCM, all in Rust.
  `cert.rs` is the authority of the box.
- `site.rs` leads a request to `api/` (`/api/v1`), `control/` (`/control`), `mcp/` or a file. Through a tunnel only
  `mcp/` can be reached.
- `access.rs` decides who may do what, `pairing.rs` keeps the devices, `mcp/clients.rs` the assistants. A new route
  goes into a table with its level; a test asks each one from below it.
- What the box does comes in through the traits of `tv.rs`. They are called from many threads at a time. `fake.rs` has
  the box of the tests.
  A method that returns `bool` says false if the box cannot do it; `/api/v1` answers 501 `not-possible` then.
  docs/remote.md has how the program does it, and what is missing.
- `Viewer::ask` puts a `Question` on the TV. Only the viewer may see and answer it, No is preselected, and it goes
  away after `ASK_TIME`.
- `renderer.rs` lets phones play something (`/dlna/`), `ssdp.rs` makes that known. What it does is in the trait `Casts`.
- `mcp/tools.json` has the tools; `Assistant::run_tool` does their work.
- `start.rs` opens the ports and leaves address and token for the programs of the box.
