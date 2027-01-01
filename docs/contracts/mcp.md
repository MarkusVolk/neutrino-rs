# Contract: the MCP server, /mcp

Written from the C++ source of Neutrino at commit af3507d76. A new implementation keeps what a client can observe; a line marked **defect** is a fault nobody depends on.

References are `file:line`, relative to `src/nhttpd/tuxboxapi` of Neutrino, with these short names: mcp = mcpapi.cpp, oauth = mcpoauth.cpp, tools = src/gui/assistant_tools.cpp. Other files are named from the root of the repository. In section 4 a bare number is a line of tools.

Known clients: any MCP client with streamable HTTP (assistants on a PC, claude.ai through a public address); in the repositories only the web interface touches it, to switch it on, to show its address and token and to remove clients (web.md, routes `mcp`, `mcp/clients`), and the Tailscale plugin, which sets the public address there. The same tools are offered at `/api/v1/tools` (web.md) and used from there by neutrino-cli. The assistant on the box calls them inside the program and does not get tv_menu and tv_screenshot (tools:323-341).

The server exists only in a build with ENABLE_ASSISTANT.

## 1. Transport

- One path, `POST /mcp`, one JSON-RPC 2.0 object per request, one JSON object as the answer. No event stream, no session: no `Mcp-Session-Id` is sent or read, GET and DELETE are 405 (mcp:395-400). No batches (mcp:408-412).
- Off by default. Settings in neutrino.conf: `assistant_box_server` 0/1, `assistant_box_server_token`, `assistant_box_server_url` (src/neutrino.cpp:1212-1214). While it is off, /mcp and all sign-in paths are 404 (mcp:373-377).
- Body limit 262144 bytes, as for every request outside an upload (web.md section 1).
- Order of the checks (mcp:365-418):

| case | answer | source |
|---|---|---|
| server off | 404 | mcp:373-377 |
| `Origin` present and its host:port is not the `Host` asked for | 403 | mcp:114-123, 383-387 |
| no valid bearer token | 401 with `WWW-Authenticate: Bearer resource_metadata="<base>/.well-known/oauth-protected-resource"` | mcp:388-394 |
| not POST | 405 | mcp:396-400 |
| body is not JSON | 400, error -32700, id null | mcp:403-407 |
| not one object with `jsonrpc` "2.0" | 400, error -32600, id null | mcp:408-412 |
| no `id` or no `method` (notification, answer) | 202, no body | mcp:414-418 |
| anything else | 200, or the status of the error below | mcp:420-465 |

- Success: `{"jsonrpc":"2.0","id":...,"result":...}`; error: `{"jsonrpc":"2.0","id":...,"error":{"code","message","data"?}}`; `id` comes back as it was sent (mcp:125-147).

Error codes (mcp:63-72): -32700 not JSON, -32600 no valid request, -32601 unknown method, -32602 wrong parameters or unknown tool, -32603 the tool did not answer in time, -32020 header and body differ, -32022 unsupported protocol version.

## 2. Protocol versions

Two kinds, side by side (mcp:58-61):

| kind | versions |
|---|---|
| with `initialize` | 2025-11-25, 2025-06-18, 2025-03-26 |
| stateless, every request stands for itself | 2026-07-28 |

**With initialize.** The answer names the version the client asked for when it is in the first row, else 2025-06-18 (mcp:49, 177-187). It holds `protocolVersion`, `capabilities.tools.listChanged` false, `serverInfo` {`name` "neutrino", `version`} and `instructions` (text at mcp:157-175). Nothing is remembered: a client may send tools/list without initialize before it. Methods: initialize, ping (empty result), tools/list, tools/call (mcp:434-448). An unknown method is -32601 with status 200 (mcp:449-453).

**Stateless.** A request counts as one when `params._meta` has `io.modelcontextprotocol/protocolVersion`, or when the header `MCP-Protocol-Version` names a version that is not in the first row; `initialize` never does (mcp:423-427). Then (mcp:219-250):

1. `params._meta` needs `io.modelcontextprotocol/protocolVersion` and the object `io.modelcontextprotocol/clientCapabilities`, else 400, -32602.
2. A version other than 2026-07-28: 400, -32022, `data` {`supported`: all four versions, `requested`}.
3. The headers `MCP-Protocol-Version`, `Mcp-Method` and, for tools/call, `Mcp-Name` must equal version, method and tool name of the body, else 400, -32020. A value that is no plain ASCII may come as `=?base64?...?=` (mcp:208-215).

Methods: server/discover (`supportedVersions`, `capabilities`, `instructions`; mcp:199-206), tools/list, tools/call; no ping. An unknown method is -32601 with status 404 (mcp:449-453). Every result has `resultType` "complete" and `_meta["io.modelcontextprotocol/serverInfo"]`; all but tools/call also `ttlMs` 3600000 and `cacheScope` "public" (mcp:454-463).

## 3. Access

A caller needs `Authorization: Bearer <token>`, also in the home network (mcp:102-110). Two kinds of token are valid, and both open every tool; there are no levels on /mcp:

- the token of the settings, made when the server is switched on (src/gui/assistant_setup.cpp:233-235, or POST /api/v1/mcp), compared in constant time;
- an access token from the sign-in below.

Cookies, HTTP Basic, the tokens of `api.tokens` and the address of the caller count for nothing here.

### Through a proxy or tunnel

A request counts as one from outside when it has one of the headers Tailscale-Funnel-Request, Forwarded, X-Forwarded-For, X-Forwarded-Host, X-Forwarded-Proto, X-Real-Ip, Cf-Connecting-Ip, Cf-Ray, or when its `Host` is that of the public address (oauth:348-399). Such a request reaches /mcp and the paths of the sign-in only; everything else is 403 (mcp:84-94).

`<base>` in all addresses (oauth:406-419): from the home network `http://` + Host; from outside the public address of the settings (a missing scheme becomes https, a slash at the end goes, oauth:362-374), without one X-Forwarded-Host or Host, with https unless X-Forwarded-Proto says http. **defect**: from the home network it is `http://` also when the request came over HTTPS (oauth:408-409).

### Sign-in (OAuth 2.1, public clients, PKCE)

Exactly these paths (oauth:421-431), none of which needs a token:

| path | request | answer | source |
|---|---|---|---|
| /.well-known/oauth-protected-resource, also with /mcp at the end | GET | `resource` base/mcp, `authorization_servers` [base], `bearer_methods_supported` [header], `scopes_supported` [mcp] | oauth:521-531 |
| /.well-known/oauth-authorization-server | GET | `issuer`, `authorization_endpoint`, `token_endpoint`, `registration_endpoint`, `response_types_supported` [code], `grant_types_supported` [authorization_code, refresh_token], `code_challenge_methods_supported` [S256], `authorization_response_iss_parameter_supported` true, `token_endpoint_auth_methods_supported` [none], `scopes_supported` [mcp] | oauth:532-546 |
| /oauth/register | POST, JSON `redirect_uris`, `client_name` | 201 `client_id`, `client_id_issued_at`, `client_name`, `redirect_uris`, `token_endpoint_auth_method`, `grant_types`, `response_types`; no secret | oauth:549-628 |
| /oauth/authorize | GET `client_id`, `redirect_uri`, `response_type`=code, `code_challenge`, `code_challenge_method`=S256, `state`? | a page that says to answer on the TV and goes on to /oauth/wait | oauth:656-734 |
| /oauth/wait | GET `id` | the page again, every 2 s, until the viewer has answered; then 302 to `redirect_uri` with `code`, `state`, `iss`, or `error`, `state`, `iss` | oauth:736-771 |
| /oauth/token | POST, form: `grant_type`=authorization_code, `client_id`, `code`, `redirect_uri`, `code_verifier`; or `grant_type`=refresh_token, `client_id`, `refresh_token` | `access_token`, `token_type` Bearer, `expires_in` 3600, `refresh_token`, `scope` mcp | oauth:804-854, 773-802 |

Rules:

- Redirect addresses: 1 to 8, each at most 2048 bytes, https, or http on localhost, 127.0.0.1 or [::1]; no control characters, spaces, backslashes, no `@` in the host (oauth:191-209, 557-573). On authorize the address must be one of them, character for character (oauth:673-680).
- `client_name`: 64 bytes, control characters become spaces, empty becomes the host of the first address (oauth:574-579). **defect**: the cut may fall inside a UTF-8 character.
- 32 clients (oauth:58). When full, the oldest one without a refresh token that is older than 720 s makes room, else 400 `invalid_client_metadata` (oauth:593-612).
- An unknown client or address is a page with 400, never a redirect (oauth:666-680). Other faults of the request redirect with `error=invalid_request` (oauth:682-687).
- **The question on the TV** names the client and the host it returns to; only the viewer answers it, with yes; the default is no, 120 s (oauth:62, 642-654). One question at a time; the same client only every 30 s; 60 s none at all after a no or a timeout; else the page says so with 503 (oauth:63-64, 713-720).
- A code lives 600 s and is good for one attempt, right or wrong (oauth:61, 820-833). An access token lives 3600 s. A refresh token lives 90 days and is used once; each answer brings the next (oauth:59-60, 836-848).
- Errors of register and token: 400 `{"error","error_description"}` with invalid_client_metadata, invalid_redirect_uri, invalid_request, invalid_grant, unsupported_grant_type; 500 server_error (oauth:554-586, 804-851).
- Clients and the hashes of the tokens are kept in `mcp-oauth.json` in the configuration directory (oauth:57, 257-313; format in files.md); codes and open questions are not kept.
- The owner removes one client or all of them (web.md, DELETE mcp/clients); its tokens and codes end at once (oauth:458-519).

Not to be confused with pairing: that gives a browser access to the web interface (web.md, routes `pair`), never to /mcp.

## 4. Tools

### tools/list

`tools`: [{`name`, `description`, `inputSchema`, `annotations`}], 28 tools, all in one answer, no cursor (mcp:281-296). The table is fixed at build time (tools:78-305). New in neutrino-rs: `annotations.readOnlyHint` is true for those of the level read, and tv_library is the 28th tool.

### tools/call

`params.name`, `params.arguments` (an object; anything else counts as empty, mcp:324). An unknown name is -32602 (mcp:318-323).

- Result: `content` with one `text` item and `isError`. A tool that refuses or fails answers with `isError` true and the reason as its text, not with an RPC error (mcp:356-362).
- Arguments are texts, numbers, booleans; only `path` of tv_menu is a list. An object or another list: "an argument is not of the type the schema of the tool names" (tools:307-321). Beyond that a wrong type or an unknown name is mostly ignored, not refused: a tool takes `limit` only when it is an integer, and a number where a text is meant counts as that text.
- Tools run in the main loop, one after the other. A call has 20 s (mcp:50; the wait of tv_screen comes before them). Then -32603: "the box did not get to the tool in time" (with what the box is busy with) or "the box did not answer in time; look with tv_screen"; the action may still happen, except a menu walk, which is ended (tools:2015-2045).
- Tools that **wait** answer once the action is through, with a line of what was done, an empty line and the screen it left, as tv_screen shows it (tools:1705-1732); tv_zap adds the status instead. They are tv_zap, tv_plugin_start, tv_hbbtv, tv_select, tv_input, tv_menu, tv_key, and tv_screen with `wait` (tools:1892-1935). All others answer at once: tv_volume, tv_standby and the two play tools only ask for the action.
- Texts from the box (names, "conflict", "not found") are in the language of the OSD; the rest is English. A client must not parse them.
- Times are local time, `YYYY-MM-DD HH:MM`, also with `T` (tools:352-364).

"Level" below is what `POST /api/v1/tools/{name}` needs (src/nhttpd/api/apiserver.cpp:2599-2611); on /mcp every token has all of them.

### tv_status

What the box is doing: mode, channel, the programme that is on and the next one, volume.

Level read. Answers date and time, mode, channel, now, next, the HbbTV applications of the channel, volume (524-568). Entry: tools:85-89.

```json
{"type": "object", "properties": {}}
```

### tv_channels

List channels with number and name. Without a query the list is cut off, so search for a part of the name.

Level read. At most 100 lines `number  name`, then `... N more` (74, 575-604). `radio` picks the other mode's channels. Entry: tools:90-96.

```json
{"type": "object", "properties": {"query": {"type": "string", "description": "part of the channel name"}, "radio": {"type": "boolean", "description": "radio instead of TV channels"}}}
```

### tv_zap

Switch to a channel. A number is one of the mode that is on, TV or radio, unless radio says which. radio without a channel changes the mode only. pip true shows the channel, by itself the one that is on, as a small picture beside live TV, false closes that.

New in neutrino-rs: `radio` and `pip`, and `channel` may be left out with them. A small picture is watched for 3 s; one that is gone by then is an error.

Level write. **Waits** until zapit has reported the zap; a later zap ends the earlier one with "another zap followed" (1862-1890). A channel is found by number (up to 5 digits), by hex id (8 digits or more), by name, else by the shortest name that contains the text; first in the mode's list, then in all (427-483). Refused in standby, for a channel of the other mode, and when no tuner is free for it (607-639). Stops a playback (632). Entry: tools:97-103.

```json
{"type": "object", "properties": {"channel": {"type": "string", "description": "channel name or number"}, "radio": {"type": "boolean", "description": "radio, or TV if false"}, "pip": {"type": "boolean", "description": "picture in picture"}}}
```

### tv_epg

The programme guide of one channel, from now or from a time on. It goes back up to a week; tv_library has what is over.

Level read. `limit` default 15, 1 to 40 (75, 652-653). `details` adds the short text and up to 600 bytes of the long one (510). A wrong `from` is an error (647-651). Entry: tools:104-112.

```json
{"type": "object", "properties": {"channel": {"type": "string", "description": "channel name or number, default is the channel that is on"}, "from": {"type": "string", "description": "local time, YYYY-MM-DD HH:MM"}, "limit": {"type": "integer"}, "details": {"type": "boolean", "description": "with the description of each programme"}}}
```

### tv_epg_search

Search the programme guide of all channels for a word in title or description; those with it in the title come first. past searches what is over, the last first.

New in neutrino-rs: `past`; titles come before descriptions, and a programme many channels show is one line.

Level read. `limit` default 20, 1 to 40 (681-682). Searches title and description, only channels of the current mode, only programmes that have not ended (673-707). Entry: tools:113-120.

```json
{"type": "object", "properties": {"query": {"type": "string"}, "limit": {"type": "integer"}, "past": {"type": "boolean"}}, "required": ["query"]}
```

### tv_library

Look for a programme of the guide in the media libraries of its broadcaster: what is over, is on, and often what is still to come. Without action it lists what is there. play shows it on the TV, record brings it to the recordings. Without choice that is done only if it is clear which one is meant.

New in neutrino-rs. Level write. Asks the index the web interface asks, which takes a second or two. `play` is refused while something plays and waits for the screen; `record` needs a programme that cannot be taken for another edition, or `choice`. Not for radio.

```json
{"type": "object", "properties": {"channel": {"type": "string", "description": "channel name or number, default is the channel that is on"}, "start": {"type": "string", "description": "a time within the programme, YYYY-MM-DD HH:MM, default is now"}, "action": {"type": "string", "enum": ["play", "record"]}, "choice": {"type": "string", "description": "number or title from the list"}}}
```

### tv_timers

List the timers: recordings and channel switches that are planned. Load is a film on its way from a media library, or a station of the internet that is recorded.

New in neutrino-rs: lines that begin with `Load`, for films from a media library and stations that are recorded.

Level read. All timers, one line each: id, kind, times, channel, title (724-747). Entry: tools:121-125.

```json
{"type": "object", "properties": {}}
```

### tv_timer_add

Plan a recording or a switch to a channel. Give channel and start from the programme guide, or a title to take the next programme with that title, or neither for the programme that is on now. What is over is in tv_library. record with nothing else records the station when internet radio is on, until it is removed.

New in neutrino-rs: a station of the internet is recorded at once. What is over is refused with a hint to tv_library.

Level write. With `title` and without `start` it takes the next programme with that title, one that is called just that first (794-827); with `start` the programme that starts in that minute lends its title and end (847-861); with neither the programme that is on (833-846). Errors: `kind`, times, nothing found, no guide data, conflict with another recording (874-878), a switch in the past (891-895). Entry: tools:126-137.

```json
{"type": "object", "properties": {"kind": {"type": "string", "enum": ["record", "zap"]}, "channel": {"type": "string", "description": "channel name or number, default is the channel that is on"}, "start": {"type": "string", "description": "local time, YYYY-MM-DD HH:MM"}, "stop": {"type": "string", "description": "local time, YYYY-MM-DD HH:MM, default is the end of the programme"}, "title": {"type": "string", "description": "title of a programme, instead of channel and start"}}, "required": ["kind"]}
```

### tv_timer_remove

Remove a timer by its id from tv_timers, or end a Load by its number there.

New in neutrino-rs: `load`.

Level write. An unknown id is an error (990-1005). Entry: tools:138-142.

```json
{"type": "object", "properties": {"id": {"type": "integer"}, "load": {"type": "integer", "description": "number of a Load, instead of id"}}}
```

### tv_series_timers

List the series timers: rules that record every coming broadcast of a title on a channel.

Level read. One line for each rule (921-929). Entry: tools:143-147.

```json
{"type": "object", "properties": {}}
```

### tv_series_timer_add

Record every episode of a series: a rule that sets a record timer for each coming broadcast of the title on one channel, also for those the programme guide gets later, and skips repeats of episodes recorded or planned already. Without a channel it takes the channel of the next programme with that title.

Level write. Without `channel` it takes the channel that shows the title next (946-966). A rule that exists already is an error that names it (969-973). Entry: tools:148-157.

```json
{"type": "object", "properties": {"title": {"type": "string", "description": "the title of the series as the programme guide has it"}, "channel": {"type": "string", "description": "channel name or number"}}, "required": ["title"]}
```

### tv_series_timer_remove

Remove a series timer by its id from tv_series_timers, with the record timers it has set; a recording that runs goes on.

Level write. `id` is the text id from tv_series_timers (978-988). Entry: tools:158-162.

```json
{"type": "object", "properties": {"id": {"type": "string"}}, "required": ["id"]}
```

### tv_volume

Set the volume in percent, mute or unmute.

Level write. `percent` is clamped to 0-100; one of both arguments is needed (1007-1029). Entry: tools:163-169.

```json
{"type": "object", "properties": {"percent": {"type": "integer", "minimum": 0, "maximum": 100}, "mute": {"type": "boolean"}}}
```

### tv_standby

Put the box into standby, or wake it with on false.

New in neutrino-rs: `on`.

Level write. Only into standby, no way back (1647-1652). Entry: tools:170-174.

```json
{"type": "object", "properties": {"on": {"type": "boolean", "description": "default is true"}}}
```

### tv_plugins

List the plugins of the box: media libraries (media), games, tools and scripts, with their description. Games are names only unless query or kind narrows the list.

New in neutrino-rs: `query`, `kind` and the kind `media`; without them the games are one line of names.

Level read. Hidden and disabled plugins are left out (1043-1046, 1335-1350). Entry: tools:175-179.

```json
{"type": "object", "properties": {"query": {"type": "string", "description": "part of name or description"}, "kind": {"type": "string", "enum": ["media", "game", "tool", "script", "lua"]}}}
```

### tv_plugin_start

Start a plugin by its name from tv_plugins. A game takes the screen until it is left. A media library opens as an HbbTV page and answers with its entries.

New in neutrino-rs: where it opens a page, the answer waits for that.

Level write. **Waits** for the screen it left; a page may take 18 s (1715, 1931-1932). By name or file name, else the shortest name that contains the text (1353-1378). Refused in standby (1384-1388). Entry: tools:180-186.

```json
{"type": "object", "properties": {"name": {"type": "string", "description": "name of the plugin"}}, "required": ["name"]}
```

### tv_recordings

The recordings of the box, newest first: title, channel, date, length and size. With recording (its number in this list, a part of its title or its id) the details of that one.

Level read. Numbers count from 1, newest first (1051-1058, 1120-1126). A text of digits only is always a number (1065-1074), then the id, then the title (1075-1087). Entry: tools:187-193.

```json
{"type": "object", "properties": {"recording": {"type": "string", "description": "number, title or id of a recording"}}}
```

### tv_recording_play

Play a recording, as OK in the list of recordings does. Not while something plays already.

Level write. Same search. Refused while something plays; not refused in standby (src/system/recordings.cpp:459-473). Entry: tools:194-200.

```json
{"type": "object", "properties": {"recording": {"type": "string", "description": "number, title or id from tv_recordings"}}, "required": ["recording"]}
```

### tv_recording_rename

Give a recording a new title; its files are renamed to it. Not while it is being recorded.

Level system. Same search. Refused while it is being recorded, and for an empty title (src/system/recordings.cpp:406-457). Entry: tools:201-208.

```json
{"type": "object", "properties": {"recording": {"type": "string", "description": "number, title or id from tv_recordings"}, "title": {"type": "string"}}, "required": ["recording", "title"]}
```

### tv_media

List a media folder of the box: movies, music, pictures or recordings, or a folder below it with path. Shows the folders and the video, audio and picture files in it.

Level read. Only below the folder of the settings: the real path is compared, so `..` and links to the outside are refused (1187-1234). Hidden names, and files that are no video, audio or picture, are left out (1165-1184, 1251-1259). Entry: tools:209-217.

```json
{"type": "object", "properties": {"folder": {"type": "string", "enum": ["movies", "music", "pictures", "recordings"]}, "path": {"type": "string", "description": "a folder below it, as tv_media names it"}}, "required": ["folder"]}
```

### tv_hbbtv

Open the HbbTV application of the running channel: without app the one the red key opens, else the one with that name or number as tv_status lists them. close ends the open one. While one is open, tv_screen reads it and tv_key operates it. A page that lists entries, as some media libraries do, takes tv_select and, where it says so, tv_input as its search.

Level write. **Waits** until the page has settled, up to 18 s (1715, 1736-1757). `app` made of digits is the number, else a part of the name (1455-1461). Without an application within 5 s of a zap the call is repeated every 300 ms (1860, 2025-2031). Refused while a viewer-only or read-only window is on top, except `close` (1424-1436). Entry: tools:218-227.

```json
{"type": "object", "properties": {"app": {"type": "string", "description": "name or number of an application"}, "close": {"type": "boolean"}}}
```

### tv_media_play

Play a video or audio file of a media folder, or show a picture full screen until a key is pressed. Not while something plays already.

Level write. Refused while something plays (1311-1315). Answers when the job is posted, not when the file runs (1316-1332). Entry: tools:228-236.

```json
{"type": "object", "properties": {"folder": {"type": "string", "enum": ["movies", "music", "pictures", "recordings"]}, "path": {"type": "string", "description": "the file below the folder, as tv_media names it"}}, "required": ["folder", "path"]}
```

### tv_screen

What the TV shows on top: the open menu with its numbered entries and their values, a text input, a message box with its answers, or else what plays. Menus of Neutrino and of plugins look alike. The tools that operate the box answer a client in the network with the screen they left. With wait, a client in the network gets the answer once the screen is another one.

Level read. With `wait` it **waits** 1 to 15 s until the screen is another one, looked at every 200 ms (1977-1990, 1995-1996). What it shows: section 6. Entry: tools:237-246.

```json
{"type": "object", "properties": {"wait": {"type": "integer", "minimum": 1, "maximum": 15, "description": "seconds to wait for the screen to change"}}}
```

### tv_screenshot

A picture of what the TV shows, OSD and video, for what tv_screen cannot put into words.

Level read. The picture is an `image` content, JPEG, base64 (mcp 326-345). Not for the assistant on the box (324-327). One at a time (1939-1942). `POST /api/v1/tools/tv_screenshot` answers with a text that names the web route instead (1920-1925). Entry: tools:247-251.

```json
{"type": "object", "properties": {}}
```

### tv_select

Choose an entry of the open menu, or of the open page where tv_screen lists entries, by its number or its name, like moving there and pressing OK, or answer the open message box: yes, no, ok, cancel or back.

New in neutrino-rs: `on`, and one client at a time, as with tv_key.

New in neutrino-rs: in a list the choice `options` opens the menu of the marked entry, as holding OK does; tv_key cannot hold a key.

Level write. **Waits** for the screen it left (1929-1930). A number or a name; the exact name wins, else the only one that contains the text; more than one is an error (src/gui/widget/remote_ui.cpp:86-109). Entry: tools:252-260.

```json
{"type": "object", "properties": {"choice": {"type": "string", "description": "number or name of the entry, or the answer"}, "on": {"type": "string", "description": "a part of the first line tv_screen shows; nothing is done when the screen is another one"}}, "required": ["choice"]}
```

### tv_input

Type a text into the open text input, or into the search of an open page that has one, and confirm it.

New in neutrino-rs: `on`, and one client at a time, as with tv_key.

Level write. **Waits** for the screen it left (1929-1930). Limits: section 6. Entry: tools:261-267.

```json
{"type": "object", "properties": {"text": {"type": "string"}, "on": {"type": "string", "description": "a part of the first line tv_screen shows; nothing is done when the screen is another one"}}, "required": ["text"]}
```

### tv_menu

Walk the menus of the box by the names of their entries, from the main menu down: path ["Settings", "Video"] opens that menu and answers with its entries, their values and the values each chooser takes. With set, the last element of path is an entry that gets this value, as if chosen on the remote; the menus then close, which saves the settings (leave false keeps them open). Use the names tv_screen shows, or the numbers of the entries. The walk stops at a PIN, a question or a text input; answer those with tv_select or tv_input, then go on with here. A walk with set is hidden unless visible is true: the viewer sees nothing, the menus close at the end, and a key the viewer presses stops it.

Level write. **Waits** until the walk is over. Not for the assistant on the box (324-327). `path` may also be one text, `set` also a number (1686-1703). See section 5. Entry: tools:268-290.

```json
{"type": "object", "properties": {"path": {"type": "array", "items": {"type": "string"}, "description": "entries to choose one after the other, starting in the main menu; empty with here for the open menu itself"}, "set": {"type": "string", "description": "the value for the last entry of path"}, "leave": {"type": "boolean", "description": "close the menus at the end; the default is true with set, else false"}, "here": {"type": "boolean", "description": "start in the menu that is open instead of the main menu"}, "visible": {"type": "boolean", "description": "show the walk on the TV; the default is false with set, else true"}}, "required": ["path"]}
```

### tv_key

Press a key of the remote control, for what a menu does not offer: ok, exit, menu, up, down, left, right, red, green, yellow, blue, info, epg, 0 to 9, play, pause, stop, forward, rewind, record, volume_up, volume_down, mute, page_up, page_down, tv, radio, www, text, audio, help, favorites. A key does what the screen makes of it, so name the screen it is meant for with on. Repeated presses stop when another window comes up or the viewer presses a key.

Level write. **Waits** until every press is handled, then up to 5 s for an HbbTV page (1714, 1785-1856). `back` is accepted too and is a key of its own in HbbTV, else the same as exit (1564-1591). `times` outside 1-20 counts as 1 (1593-1597). `on` is compared with the first line of the screen; another screen: "not pressed, the screen is another one" (1829-1834). Repeated presses stop when another window comes up, when the viewer presses a key or when the input queue is full (1797-1812). One client at a time: "another client presses keys" (1835-1839). Entry: tools:291-304.

```json
{"type": "object", "properties": {"key": {"type": "string"}, "times": {"type": "integer", "minimum": 1, "maximum": 20}, "on": {"type": "string", "description": "a part of the first line tv_screen shows; the key is not pressed when the screen is another one"}}, "required": ["key"]}
```

There is no tool to delete a recording, to read a setting's secret or to answer a viewer-only question.

## 5. Walks through the menus (tv_menu)

References in this section: src/gui/widget/remote_path.cpp.

- One walk at a time, at most 64 steps; a walk without a step for 30 s counts as lost (36-39, 386-393). Refused: empty path without `here`, standby, minimode, a video that plays with no dialog open, `here` without an open menu (394-418).
- It closes what is open, opens the main menu and chooses one element of `path` after the other, by number or name (235-349). With `here` it starts in the open menu.
- An entry that is a setting is changed only with `set`; without it the walk stops there (331-340).
- Defaults: `leave` is true with `set`, `visible` is false with `set` and without `here` (tools:1695-1699).
- **Hidden** (with `set`, unless `visible`): drawn where the viewer does not see it. Refused while any menu or dialog is open, and with `here` (419-424). A key of the viewer stops it and is handed on afterwards (106-130, 229-233). Questions a setting asks are answered with back and told in the answer (148-162, 174-175). It always closes the menus (432).
- **Visible**: stops at a dialog, a PIN or a text input with "answer it with tv_select or tv_input" and the text of the dialog (164-165, 280-285). The client goes on with `here`.
- It ends at a viewer-only question (224-228) and leaves a read-only window alone (361-362).

## 6. What a client may see and answer

References in this section: src/gui/widget.

### tv_screen

The dialog on top as text, else what plays, else live TV with the state of the OSD and the status (tools:1504-1530). First lines a client may give to `on` of tv_key: the title of a menu, `Window: <title>`, `Input: <title>`, `PIN input: <title>`, `No menu is open; live TV.`, `The box is in standby.`, HbbTV pages.

### Never seen, never answered

1. **A question for the viewer only.** While one is open anywhere: tv_screen says only "a question for the viewer at the TV is open; remote clients can neither read nor answer it" (tools:1405, 1507-1511); tv_select, tv_input, tv_key and tv_hbbtv are refused with the same text (tools:1407-1417); a walk ends; no screenshot (tools:1947-1948). They are:

| question | source | gives access |
|---|---|---|
| sign-in of an MCP client | oauth:642-654 | yes |
| code of a device that pairs | src/nhttpd/api/pairing.cpp:208 | yes |
| Bluetooth pairing | src/gui/bluetooth_setup.cpp:347 | yes |
| formatting a drive | src/gui/hdd_menu.cpp:720 | no |
| overwriting an image, restart into another one | src/gui/update.cpp:213, 264 | no |
| deleting recordings, covers and files | src/gui/moviebrowser/mb_delete.cpp:115, 237; src/gui/moviebrowser/mb_input.cpp:122; src/gui/filebrowser.cpp:830 | no |
| text for the terminal | src/gui/terminal.cpp:379 | no |
| the pairing code the box shows | src/gui/nhttpd_setup.cpp:381 | no |

   While one that gives access is open, no key of any remote client counts, not of the web remote control either, and keys pressed ahead are dropped (remote_ui.cpp:146-153, 185-206; src/driver/rcinput.cpp:643-648). Such a question ends a hidden walk (remote_ui.cpp:196).

2. **Secrets.** The value of an entry or input that holds a password, key, token or PIN is only ever "(set)" or "(empty)" (remote_secret.cpp:94-97). Known by its title: the list at remote_secret.cpp:32-49, for titles of plugins the words at 52-56 or "pin" as a word of its own (66-92). While such a value is on the screen there is no screenshot (remote_ui.cpp:171-177). A client may type a new one.

3. **PINs.** A client that knows the PIN may type it with tv_input or keys. After 3 wrong ones from remote clients all are refused for 600 s: "too many wrong PINs; try again later or use the remote control"; the remote control of the box still works (stringinput.cpp:662-690, 940-947).

4. **Read-only windows.** Can be read, not operated: "this window is for the viewer; a remote client can only read it" (remote_ui.cpp:111-114, 220-235; tools:1412-1413).

Under a playback, the dialogs it was started from count as closed; keys go to the player (remote_ui.cpp:131-144). A viewer-only question stays in force even then (remote_ui.cpp:71-78).

### tv_input

A text input takes up to its size, only its allowed characters; the text replaces what is there and is confirmed (stringinput.cpp:645-660). A dialog without a text field: "this dialog takes no text" (remote_ui.cpp:60-64). No dialog: "no text input is open" (tools:1551-1555).
