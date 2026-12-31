# Contract: web server, /api/v1 and /control

Written from the C++ source of Neutrino at commit af3507d76. It describes what a client can observe; a new implementation has to keep it, except where a line is marked **defect**: there the old behaviour is a fault and no known client depends on it. The MCP server has its own contract (mcp.md), the file formats too (files.md).

Fixed in the old program on 2026-12-22, after this was written, and so the behaviour to keep: `sendalltimers` with an unknown name answers an error and keeps the timers; `timer?action=new` refuses a type it cannot make; an unknown `videoformat` is refused; `Range: bytes=-n` gives the last n bytes; `volume` takes 0 to 100 only; `epg` with `bouquetnr` answers `epglist` as an array in JSON (for `all` each bouquet has its `channels`), and `epgsearch` has no comma at the end; names and titles are escaped in the XML of the timer list.

References are `file:line`, relative to `src/nhttpd` of Neutrino, with these short names:

| short | file |
|---|---|
| api | api/apiserver.cpp |
| pairing | api/pairing.cpp |
| ctl | tuxboxapi/controlapi.cpp |
| napi | tuxboxapi/neutrinoapi.cpp |
| web | yhttpd_core/ywebserver.cpp |
| hook | yhttpd_core/yhook.cpp |
| helper | yhttpd_core/helper.cpp |
| sendfile | yhttpd_mods/mod_sendfile.cpp |

Clients, as named in the "used by" columns:

| short | client |
|---|---|
| W | the web interface, `data/web/js` of Neutrino |
| R | neutrino-remote, GTK and Qt (`~/git/neutrino-remote`, src/remote.py and qt/neutrino-remote.qml) |
| CLI | neutrino-cli of the same repository |
| N | another Neutrino, or Neutrino's own code |
| LT | neutrino-livetest (meta-neutrino-image) |
| WF | neutrino-webtv-fast (meta-neutrino) |
| ML | neutrino-moonlight (meta-neutrino) |
| SU | slot-update (meta-neutrino-image) |
| RA | neutrino-remote-access, the Tailscale plugin (meta-neutrino) |
| - | no known client |

R speaks /api/v1, and falls back to /control only where a box answers no /api/v1 (remote.py:226-231). Those /control calls are marked "R (old boxes)": this server is never asked for them by R, but a client written for old boxes may.

## 1. Server

- HTTP on port 80 (`WebsiteMain.port`); when that is the standard port and it is taken, 8080 (web:652-670). HTTPS on 443, else 8443, with a certificate of the box's own CA (web:627-650).
- At most 50 connections, 25 per address, 60 s timeout, one thread per connection (web:595-600).
- Body: 262144 bytes; more only for a piece of an upload, 4194304 bytes (web:476, 498). Too much is 413, without a body outside /api (web:519-522), a problem document inside (api:3885).
- An unknown method outside /api is 501 (web:481-485).
- A request that came through a proxy or tunnel (its headers show it, list at api:596-605) gets 403 for everything except /mcp and its sign-in (web:468-474).
- `/` and `*.html` over HTTP from outside the home network: 302 to HTTPS; never for /api and /control (web:422-446).
- Static files come from the override directory, the web directory and `/hosted/` only (sendfile:326-352), with Range (206, 416) and ETag. `/remote-layout.json` is read that way by the web interface (W remote.js:50).

## 2. Access

### Levels

`public` < `read` < `write` < `system` (apiserver.h:62). How a request gets one (api:701-721), the first that fits:

1. `Authorization: Bearer <token>`: a token of `api.tokens` in nhttpd.conf, `level:token,...`, at least 32 characters (api:3639-3667), or the token of this start, written to `/run/neutrino/api-token` (root) or `$XDG_RUNTIME_DIR/neutrino/api-token`, next to `api-url`; directory 0700, files 0600, level system (api:3672-3700). The script `neutrino-api <path> [curl arguments]` uses those two files (data/scripts/neutrino-api:5-14).
2. Cookie `ni-web-session` of a sign-in: system, 30 days (api:160, 163).
3. The network (api:685-696): through a proxy or from a public address: public. From a private address: system while `mod_auth.authenticate` is off, read while it is on. An address in `mod_auth.no_auth_client`: system.
4. A paired device's cookie `neutrino-device`, over HTTPS only: at least write (api:701-721).

/control counts a bearer token, HTTP Basic (only while authentication is on and a password is set) and the network, never the cookies (api:3736-3748).

### Changes by cookie need the CSRF token

A request other than GET, HEAD, OPTIONS that is allowed by cookie must carry `X-CSRF-Token` with the `csrf` value of the session (api:3905-3915), else 403 `not-permitted`.

### Pages of other sites

Without a bearer token, a request a browser sends for a page of another origin is 403, as is one with a `Host` that is not the box's own name (api:3827-3846). Own names: IP addresses, names without a dot, the usual home suffixes, `server.host_names`, the search domains of resolv.conf (api:3782-3811). /control at write level also refuses a browser request that does not say for which page it is (ctl:346, api:3848). A new server must keep this: GET is enough to change things in /control.

## 3. /api/v1

### Common rules

- Answers are `application/json`, UTF-8, no indentation (api:168-181). Always `Cache-Control: no-store`, `X-Content-Type-Options: nosniff`, `Vary: Cookie, Authorization` (api:3871-3873).
- Errors are `application/problem+json`: `{"type": "/errors/<code>", "title", "status": <int>, "detail"}` and, for some, more members (api:211-222). Clients test `status` and `type`.
- Every route can answer: 404 `no-such-route`, 405 `method-not-allowed`, 413 `body-too-large`, 503 `not-ready`, 403 `not-permitted` (api:3878-3914). These are not repeated below.
- HEAD is answered as GET without the body. A route with a literal segment wins over one with a parameter.
- A body is one flat JSON object of strings, numbers and booleans. An unknown member is 400 `no-such-parameter`; a nested value, a duplicate key or no object is 400 `bad-string` (api:321-355). A missing member is 400 `missing-parameter`, a wrong type 400 `bad-bool`, `bad-int`, `bad-string` (api:357-430).
- Query booleans: `true`, `1`, empty; `false`, `0` (api:301-317).
- Channel and event ids are hexadecimal strings, lower case, without leading zeros; read with or without `0x`, up to 16 digits (api:224-249). **Numbers are JSON numbers, ids are strings.**
- Lists are `{"items": [...]}`; a longer one has `next_cursor`, passed back as `cursor`. Exception: `GET tools` is a bare array.
- Times are Unix seconds.

### Objects

**channel** (api:738-755): `id`, `epg_id`, `number` int, `name`, `url` (web channels only, else ""), `service_id`, `transport_stream_id`, `original_network_id`, `satellite_position` int, `freq_id`, `kind` (`webradio`, `webtv`, `radio`, `tv`, `unknown`), `scrambled` bool, `locked` bool.

**event** (api:1598-1604): `id`, `channel_id`, `title`, `description` (the short text), `start`, `duration` (seconds).

**recording** (api:3324-3361): `id` (hex of the path below the recording directory, src/system/recordings.cpp:46-55, 107-115), `file`, `title`, `info`, `channel`, `length` (minutes), `time`, `size`, `cover` bool, `busy` bool; only when known: `serie`, `episode` true, `series`, `episode_name`, `genre_class` int, `genre`, `genre_detail`, `documentary` true, `cover_time`, `cover_wide`. `busy`: the file was written in the last 30 s (src/system/recordings.cpp:123-127). The list covers the recording directory and one level below, no hidden names, `*.ts` (src/system/recordings.cpp:82-105).

**share** (api:2751-2774): `nr`, `type` (`smb`, `nfs`, `ftp`), `host`, `share`, `local_dir`, `automount`, `username`, `has_password`, `options`, `mounted`, `managed` true, `writable`, and while mounted `size`, `free`. A mount made outside Neutrino has `nr` -1, `managed` false and no automount, username, password, options (api:2889-2913). The password is never sent.

**session** (api:1971-1986): `authenticated` bool, `level`, `user`, `device`, `secure`, `https_port`, `http_port`, `language` (ISO 639-1), `csrf`, `csrf_header`, `expires_in`.

### Routes

The table is api:3504-3571. "Answer" is 200 unless said otherwise.

#### System

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET system/info | read | | `vendor`, `model`, `chipset`, `image_version`, `kernel`, `hostname` strings; `uptime`, `memory_total`, `memory_free`, `root_total`, `root_free` numbers (bytes, seconds); `api_doc` false; `mcp` bool; `api` {`major` 1, `minor` 0} | api:1285-1321 | W app.js:657, R remote.py:230, N src/system/boxdiscovery.cpp:299 |
| GET system/standby | read | | `on` bool | api:1176 | W app.js:657, R remote.py:253 |
| POST system/standby | system | body `on` bool, `cec` bool = true | 202 | api:1183 | W app.js:702 |
| POST system/message | write | body `text` up to 1024, `popup` = false, `timeout` 0-3600 | 202; 400 `out-of-range` | api:1210 | W app.js:679 |
| POST system/power | system | body `action`: `restart`, `reboot`, `shutdown` | 202; 400 `not-a-listed-value` | api:1234 | W app.js:695 |
| GET system/ca | public | | the CA certificate as PEM, attachment; 404 `no-certificate` | api:2702 | W app.js:737 |
| GET theme | public | | `accent`, `accent_text` as `#rrggbb`, `rounded` bool, `language` | api:2691-2700 | W api.js:260 |
| GET texts | public | | `language`, `texts` {name: text}: the locale entries `web.*` without that prefix, English where one is missing | api:2680-2689 | W api.js:14 |

#### Channels, zapping, screen

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET channels | read | `mode` tv (default) or radio; `bouquet` number, `webtv`, `webradio`; `limit` 1-500 = 100; `cursor` | `items` of channel, `next_cursor`. By number. A web bouquet asked without limit and cursor has the channels with a programme first (api:883-895). 400 `not-a-listed-value`, `bad-int`, `no-such-channel`; 404 `no-such-bouquet` | api:867-931 | W app.js:288, R remote.py:279 |
| GET channels/current | read | | channel plus `video` {`codec`: none, mpeg2, h264, hevc, cavs, unknown; `pid`}, `audio` [{`pid`, `codec`: mp2, ac3, eac3, aac, aacplus, dts, dtshd, lpcm, unknown; `description`, `selected`, `audio_description` true}], `streams_known`, `hbbtv` [{`app_id`, `org_id`, `name`, `url`, `autostart`}] when the channel has any; 404 `no-running-channel` in standby and while a file plays | api:961-1004 | W app.js:290, R remote.py:294 |
| GET channels/{id} | read | | channel; 404 `no-such-channel` | api:1006 | W app.js:104 |
| GET channels/{id}/logo | read | | the image; 404 `no-such-logo` | api:1048 | W app.js:300, N ctl:3670 (tvg-logo of xmltv.m3u) |
| GET bouquets | read | `holds` channel id | `items` [{`id` from 1, `kind` dvb, webtv, webradio; `name`, `hidden`, `locked`, `user_bouquet`, `tv_count`, `radio_count`}]. The web bouquets have the numbers after the others | api:1064-1114 | W app.js:95, R remote.py:263 |
| POST zap | write | body `channel_id`, `wake` = false, `stop_playback` = false | 202; 404 `no-such-channel`; 409 `recording-running`, `playback-running`, `box-in-standby`; 503 `busy` | api:1116-1171 | W app.js:177, R remote.py:363 |
| GET osd/remote/keys | read | | `items` [names] | api:1341 | **-** |
| GET osd/remote/layout | read | | the file remote-layout.json; 404 `no-layout` | api:1328 | **-** (W reads the file itself, remote.js:50) |
| POST osd/remote/key | write | body `name` up to 32, as `KEY_OK` | 202; 400 `no-such-key`; 403 `screen-for-the-viewer`; 501 `no-remote-input` | api:1369 | W api.js:209, R remote.py:248 |
| GET osd/screenshot | read | `osd` = true, `video` = true, `crop` = false (to the OSD), `format` png or jpeg | the image, with the header `X-Application: open` while the browser shows a page (neutrino-rs only). Taken in the main loop, up to 30 s, one at a time. 403 `screen-for-the-viewer` while a question for the viewer or a secret is shown; 409 `screen-not-captured` while another runs; 501 `screen-not-captured` | api:1416-1455 | W api.js:213, app.js:1484, R remote.py:236 |
| GET stream/{id} | read | | `url`, `name`, `port`. A web channel has its own source as url, else `http://<host asked>:<port>/id=<id>`; 400 `no-authority`; 404 | api:1926-1958 | W app.js:185, R remote.py:385 |

Unknown query parameters are ignored, W and R append `at=` to defeat caches (W api.js:213).

#### Programme guide

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET epg/current | read | `channel` | event of now; 404 `no-current-event` | api:1488 | **-** |
| GET epg/grid | read | `from`, `to` required; `bouquet` or `channels` (ids with commas, up to 200); `limit` 1-100 = 20 channels; `cursor` | `items` [{`channel_id`, `events`, `truncated` false, `since`, `until`}], `next_cursor`; 400 `bad-int`, `missing-parameter`, `too-many-channels` | api:1519-1614 | W app.js:289, 463, R remote.py:285 |
| GET epg/events/{id} | read | `start` | `id`, `title`, `info1`, `info2`, `start`, `duration`; 404 `no-such-event` | api:1461 | W app.js:342, 601 |
| GET epg/library | read | `channel`, `start` | `sure` {`title`, `channel`, `start`, `duration`, `url`} or null, `items` of the same; 404 `no-such-event`, 502 `library-unavailable` | new | W app.js |
| POST epg/library/record | write | body `channel`, `start`, `url` of an offer | 202; 404 `no-such-event`, `not-found`, 409 `busy` if it is on its way, 502 `library-unavailable` | new | W app.js |
| POST epg/library/play | write | body `url`, `title` | 202; 400 `bad-string`, 409 `busy` | new | W app.js |

#### Timers

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET timers | read | | `items` by start: `id` **number**, `kind`, `channel_id`, `start`, `stop`, `title`, `repeat`, `repeat_count`, `state` 0-4, `announce`, `epg_id`, `epg_start`, `standby_on`, `recording_dir`; 503 `timer-list-unavailable` | api:1650-1682 | W app.js:464, 610 |
| POST timers | write | body `kind`, `start` required; `channel_id`, `stop`, `title`, `repeat`, `repeat_count`, `announce`, `epg_id`, `epg_start`, `standby_on`, `recording_dir`, `recording_safety`, `auto_adjust`, `force` | 201 {`id`: **string**}, `Location`. 400 `timer-without-channel`, `recording-without-duration`, `timer-in-the-past`, `no-such-parameter` (stop for something else than a recording), `not-a-listed-value`; 404 `no-such-channel`; 409 `timer-conflict` with `conflicts` [{`title`, `start`, `stop`}], overridden by `force`; 500 `timer-not-created` | api:1685-1828 | W app.js:137, 145, R remote.py:378 |
| DELETE timers/{number} | write | | 204; 404 `no-such-timer`; 503 `timer-not-removed` | api:1830-1852 | W app.js:369, 633 |
| GET timers/series | read | | `items` [{`id`, `title`, `channel_id`, `channel`, `created`, `timers`, `conflicts`}], the last two are counts | api:1857-1879 | W app.js:164 |
| POST timers/series | write | body `title`, `channel_id` | 201 the rule plus `added`; 409 `series-rule-exists` with `id`; 500 `series-rule-not-created` | api:1881 | W app.js:167 |
| DELETE timers/series/{id} | write | | 204; 404 `no-such-series-rule` | api:1914 | W app.js:391, 579, 598 |

- `kind`: shutdown, zapto, standby, record, remind, sleeptimer, exec-plugin, immediate-record (api:1620-1629). An immediate recording is listed as `record` (api:1633). exec-plugin is listed, but cannot be created here (api:1709).
- `repeat`: 0 once, 1 daily, 2 weekly, 3 biweekly, 4 four-weekly, 5 monthly, 6 by description, 0x100 weekdays with Monday to Sunday in the bits 9 to 15 (lib/timerdclient/timerdtypes.h:49-59). It is passed on unchecked (api:1786).
- `state`: scheduled, preannounce, running, finished, terminated (lib/timerdclient/timerdtypes.h:75-82).
- A programme that runs already is recorded from now (api:1736-1742). `title` is kept up to 50 bytes, a reminder's text up to 30 (lib/timerdclient/timerdtypes.h:35, 38). **Defect**: the cut can split a UTF-8 character, the list is then no valid JSON for a strict reader.

#### Recordings

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET recordings | read | | `items` of recording, unsorted; `dir` | api:3371-3381 | W app.js:1087 |
| GET recordings/{id}/file | read | `Range: bytes=a-b` | `video/mp2t`, `Accept-Ranges`; 206 with `Content-Range`, 416 `out-of-range`. **Defect**: `bytes=-n` is 416 instead of the last n bytes (api:3393-3395) | api:3384-3408 | W app.js:958 |
| GET recordings/{id}/cover | read | `v` ignored | `image/jpeg`, `Cache-Control: private, max-age=2592000, immutable`; 404 `no-such-cover` | api:3410 | W app.js:909 |
| POST recordings/covers | system | | `queued` count: looks for missing covers in the background | api:3428-3445 | W app.js:1106 |
| POST recordings/{id}/play | write | | 202; 409 `busy` while something plays; 503 `busy` (src/system/recordings.cpp:459-473) | api:3447-3458 | W app.js:962 |
| POST recordings/{id}/rename | system | body `title` up to 200 | the recording, **with a new id**; 409 `busy`, `exists`; 500 `not-renamed`, `not-saved`; 400 `bad-string` (src/system/recordings.cpp:406-457) | api:3479-3491 | W app.js:970 |
| DELETE recordings/{id} | system | | 204; removes .ts, .xml, .jpg; 409 `busy`; 500 `not-deleted` | api:3460-3477 | W app.js:974 |

All routes with an id: 404 `no-such-recording` (api:3363-3369).

#### Drives and shares

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET mounts | read | | `drives` [{`name`, `label`, `fs`, `mounted`, `mount_point`, `writable`, `size`, `free`}], `shares`, `can_mount`, `record_dir`, `timeshift_dir`, `can_list_shares` | api:2915-2958 | W app.js:1370 |
| POST mounts/shares | system | body `type`, `host`, `share`, `local_dir` required; `automount` = true, `username`, `password`, `options` | 201 share; 409 `no-free-entry` | api:3060, 2974 | W app.js:1279 |
| POST mounts/shares/{nr} | system | the same; without `password` the old one stays | 200 share; 409 `mounted`, `in-use` | api:3067, 2974 | W app.js:1348 |
| DELETE mounts/shares/{nr} | system | | 204 | api:3076 | W app.js:1284, 1353 |
| POST mounts/shares/{nr}/mount, /umount | write | | 204, or 200 {`record_dir`} when the recordings had to move to another drive | api:3115, 3143 | W app.js:1281, 1338, 1340 |
| POST mounts/drives/{name}/mount, /umount | write | | the same | api:3180, 3194 | W app.js:1302, 1304 |
| POST mounts/record | system | body `path` | `record_dir` | api:3223 | W app.js:1262 |
| POST mounts/scan | system | | `items` [{`ip`, `name`, `smb`, `nfs`}]; 503 `no-network` | api:3264 | W app.js:1421 |
| POST mounts/browse | system | body `host`, `type`, `username`, `password` | `items` [{`name`, `comment`}]; 409 `login-needed`; 501, 503 `no-share-list` | api:3287 | W app.js:1384 |

`nr` is one digit; an unused one is 404 `no-such-share` (api:2960-2971). Mounting needs root, else 403 `not-permitted` (api:2869-2875). Further errors: 404 `no-such-drive`, 409 `busy` (a recording writes there, api:2784), `no-other-drive` (api:2830), `mount-failed`, 501 `not-supported`, 503 `busy`.

#### Sign-in and pairing

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| POST login | public | body `user`, `password` | session and cookie `ni-web-session` (HttpOnly, SameSite=Lax, Secure over HTTPS); 401 `authentication-off`, `no-password`, `not-permitted`; 429 `too-many-attempts` with `Retry-After`, from the third failure on, up to 60 s (api:474-484); 500 | api:1988-2040 | W app.js:868, R remote.py:96, CLI neutrino-cli:183 |
| GET session | public | | session; with a device cookie it renews the cookie and may store the time of use (at most hourly) | api:2042-2052 | W api.js:121, RA neutrino-remote-access:13 |
| POST logout | write | | 204 | api:2715 | W app.js:722 |
| POST pair | public | body `code`, `name`, up to 64 each | session and cookie `neutrino-device`; 403 `needs-https`, `bad-code`; 500 `not-stored` | api:2077 | W api.js:170 |
| POST pair/request | public | body `name` | 202 {`id`, `digits`}: the TV asks the viewer and shows the same digits; 403 `needs-https`; 429 `busy`, `Retry-After: 30` | api:2100 | W api.js:177 |
| GET pair/wait/{id} | public | | 202 {`state`: pending}; 200 session and cookie; 403 `refused`; 404 `no-such-request`. **Not free of effects**: the answer is handed out once | api:2119 | W api.js:188 |
| POST pair/forget | public | | 204; 403 `not-paired` | api:2143 | W app.js:729 |
| GET pair/devices | system | | `items` [{`id`, `name`, `created`, `last_used`}] | api:2155 | W app.js:811 |
| DELETE pair/devices/{id} | system | | 204; 404 | api:2171 | W app.js:823 |

The code has 10 characters, lives 300 s and bears 10 tries; the question waits 120 s; at most 32 devices. The device cookie: `Max-Age=34560000`, HttpOnly, Secure, SameSite=Strict (api:569-574). Sessions live in memory only, devices in web-devices.json (hashes).

#### Extensions, MCP, tools

| route | level | parameters | answer and errors | source | used by |
|---|---|---|---|---|---|
| GET ext | read | | `items` [{`id`, `title`, `icon`, `level`}] | api:2223-2248 | W app.js:1547 |
| POST ext/{id}/run | write, and the level of the extension | body {`args`: up to 32 strings of 4096}, the one body that is not flat | `status` (exit status, -1 killed), `output` (stdout and stderr, about 256 KiB); 120 s; 404 `no-such-extension`, `no-command`; 400 `bad-body`; 500 `not-started` | api:2305 | W app.js:1537 |
| PUT ext/{id}/upload | write, and the level of the extension | query `name`, `offset`, `size`, `modified` (ms); body the bytes | `received`, `complete`; 409 `other-offset` with `received`, `no-upload-directory`; 507 `no-space`; 400 `bad-query`; 500 `not-written` | api:2377 | W api.js:87 |
| GET mcp | system | | `available`; in a build with the assistant also `enabled`, `token` (shortened: first and last 4), `address`, `public_url`, `clients` [{`id`, `name`, `host`, `created`, `signed_in_until`}] | api:2501-2534 | W app.js:743 |
| POST mcp | system | body `enabled`, `public_url` (empty or https://), `new_token` | the same, plus `new_token` once when one was made; 400, 500 `no-token`, 503 `busy` | api:2536-2578 | W app.js:798, RA neutrino-remote-access:9 |
| DELETE mcp/clients, mcp/clients/{id} | system | | 204; 404 `no-such-client` | api:2580-2593 | W app.js:783, 791 |
| GET tools | read | | **array** [{`name`, `description`, `schema`, `level`}] | api:2613-2627 | CLI neutrino-cli:31 |
| POST tools/{name} | read, and the level of the tool | body: the arguments, may be nested | `ok` bool, `text`; 400 `bad-body`; 404 `no-such-tool`; 504 `no-answer` after 20 s | api:2630-2668 | CLI neutrino-cli:233 |

POST mcp, DELETE mcp/clients and both tools routes exist only in a build with the assistant (api:3562-3568). The tools are those of mcp.md; their levels are at api:2599-2611: read for status, channels, epg, epg_search, timers, series_timers, plugins, screen, screenshot, recordings, media; system for recording_rename; write for the rest.

An extension is `ext/<id>/ext.json` (`title`, `icon`, `command`, `level` write or system = system, `upload`) and `ext/<id>/page.js` below the web directory; the id has 1 to 32 of `a-z0-9_-` (api:2183-2221). Known: cloud and the game installer (meta-neutrino, neutrino-plugin-cloud_1.0.bb:41, neutrino-plugins-games_1.0.bb:390). `page.js` is loaded from `/ext/<id>/page.js` (W app.js:1534).

## 4. /control

### Common rules

- `/control/<name>` and `/cgi-bin/<name>`, GET or POST, name without regard to case; unknown name 501 with no body (ctl:314-340). HEAD gets the headers only and never runs the call (ctl:368).
- Parameters: query and form body. Each is also stored under its position "1", "2", ..., as its **name**, so `/control/rcem?KEY_OK` has "1" = `KEY_OK`. Values are decoded (`+` is a space) and trimmed; the same name twice is joined with a comma (web:90-113, 529-531).
- Levels as in section 2. "read / write" below: read while there are no parameters except the output format, else write (ctl:200-214, 341-343). Too low: 401 without an `Authorization` header, else 403; a foreign page: 403 (ctl:346-353).
- **Failure is HTTP 200.** Plain: `ok` or `error` or `error=<text>`; XML `<success>true</success>`, `<success>false<error>..</error></success>`; JSON `{"success": "true"}`, `{"success": "false", "error":{"msg": ".."}}` (hook:606-647).
- Format: `format=json`, `format=xml`, or `json=`, `xml=` not empty; json wins (hook:435-446). It is honoured only where the table says "formats".
- JSON is `{"success": "true", "data":{...}}` (helper:299); **every value is a string**, numbers and booleans too. It is sent as `text/plain; charset=UTF-8`, XML as `text/xml` (hook:448-460).
- Plain output in the formats: `key=value` lines, or bare values in the calls that start in "old mode" (marked "old").
- In XML, texts are CDATA. **Defect**: some are written without it, see the notes.

### Calls

The table is ctl:216-304.

#### Channels and bouquets

| call | level | parameters | answer | source | used by |
|---|---|---|---|---|---|
| getservicesxml, getbouquetsxml, getubouquetsxml | read | | the file services.xml, bouquets.xml, ubouquets.xml, no content type | ctl:730-747 | - |
| channellist | read | | `id name` per line, TV or radio as the box is | ctl:1262, 2619-2647 | - |
| currenttpchannels | read | | the same, of the running transponder | ctl:888 | - |
| logolist | read | `files`; formats | `logolist` [{`name`, `id` {`id`, `short_id`}, with files `logo` {`used`, `real`}}]; plain `id;name;short_id[;used[;real]]` | ctl:1267-1357 | - |
| getbouquet | read | `bouquet` number, none = all; `mode` tv, radio, all; `epg` not empty; `epginfo=false`; `actual`; formats | `channels` [{`number`, `id`, `short_id`, `epg_id`, `short_epg_id`, `name`, `logo`, `bouquetnr`, with epg `isActiveChannel`, `firstEPG`, `secondEPG`}]; plain `number id name[ (title)]`; `actual`: the number | ctl:1361-1468, 1581-1665 | R remote.py:290 (old boxes) |
| getchannel | read | `id`, none = current; `epg`, `epginfo`; formats | `channel` [one item as above without number and bouquetnr]; error `<id> seems wrong` | ctl:1701-1736 | N src/gui/timerlist.cpp:850, 1465 (reads `success`) |
| getbouquets | read | `showhidden=false`, `encode=true`, `fav=true`, `mode`; formats | `bouquets` [{`number`, `name`}]; plain `number name`. Bouquets without a channel of the mode are left out | ctl:1741-1877 | R remote.py:263 (old boxes) |
| getmode | read | `channelsmode`; formats | tv, radio, avinput, standby, audio, pic, ts, webtv, upnp, webradio, unknown; json `getmode` {`mode`} | ctl:527-582 | - |
| setmode | read / write | `tv`, `radio`; `record=start`, `record=stop`; `status` answers on or off, whether a recording runs | ok; without parameters error. tv and radio wait 1 s | ctl:457-524 | LT neutrino-livetest:235 |
| getonidsid | read | | the short id (48 bit) of the current channel | ctl:785-789 | - |
| getchannelid | read | formats | `id` {`id`, `short_id`} | ctl:791-796 | - |
| getepgid | read | formats | `epg_id` {`epg_id`, `short_epg_id`} | ctl:868-885 | - |
| getchannelinfo | read | formats, old | `name`, `epg_now`, `duration` as "elapsed/total" minutes, `epg_next` | ctl:800-843 | - |
| zapto | read / write | none: the current id; an id (hex): zap; `name=`; `subchannel=`; `getpids`, `getallpids`, `getallsubchannels`; `statusplayback`, `stopplayback`, `startplayback`; `statussectionsd`, `stopsectionsd`, `startsectionsd` | the id, ok, lines, or 0 / 1. A wrong id answers ok too | ctl:2463-2573, 2693-2778 | LT neutrino-livetest:136, 143, R remote.py:294, 364 (old boxes) |
| setbouquet | write | `selected`, `action` hide, show, lock, unlock | ok, error without selected | ctl:3343-3359 | - |
| movebouquet | write | `selected`, `action` up, down | ok, error | ctl:3369-3387 | - |
| addbouquet | write | `name` | ok, error when there is one; empty without name | ctl:3400-3413 | - |
| renamebouquet | write | `selected`, `nameto` | ok, error | ctl:3415-3430 | - |
| deletebouquet | write | `selected` | ok, error | ctl:3389-3398 | - |
| changebouquet | write | `selected`, `bchannels` ids with commas; `redirect` | ok, or a redirect. **Defect**: reads past the end of `bchannels` | ctl:3432-3467 | - |
| updatebouquet, savebouquet | write | | ok, also when saving failed | ctl:3361-3367, 3469-3473 | - |
| reloadchannels | system | `hardreload` | ok when done | ctl:2396-2405 | WF neutrino-webtv-fast:103 |

`selected` counts from 1. In the old program the edits are kept by `savebouquet` only; here each one is written at once.

#### Programme guide

| call | level | parameters | answer | source | used by |
|---|---|---|---|---|---|
| epg | read | none: `channel id, event id, title` of now per channel; `ext` adds start and duration; an id (hex) or `id=` the events of a channel; `eventid=` (decimal) title, info1, info2 lines; `eventid2fsk=` with `starttime=`; `search=` as epgsearch | plain lines | ctl:2281-2373, 2608-2616 | - |
| epg with a format or `detaillist` | read | `channelid`, `channelname`, `bouquetnr` number or all; `max`, `stoptime`, `details`; old | `epglist` {`channelData` {`channel_name`, `channel_id`, `channel_short_id`, `epg_id`, `short_epg_id`}, `progData` [{`bouquetnr`, `channel_id`, `epg_id`, `eventid`, `eventid_hex`, `start_sec`, `start_t`, `date`, `stop_sec`, `stop_t`, `duration_min`, with details `info1`, `info2`; `description`}]}. **Defect**: with `bouquetnr` the JSON is invalid | ctl:1881-2060 | - |
| epgsearch | read | `search=` or the first parameter; `epginfo` false (title only), search; formats, old | `epgsearch` [{`channelname`, `epgtitle`, `info1`, `info2`, `fsk`, `genre`, `date` YYYY-MM-DD, `time`, `duration` min, `channel_id`, `epg_id`, `eventid`}] by time, no ended ones; plain a block of lines per hit, closed by dashes. Only channels of the current mode | ctl:2091-2260 | - |
| epgsearchxml | read | the same | always XML | ctl:2068-2071 | - |
| xmltv.xml, xmltv.data | read | `mode` tv, radio, none = both; `dvb=1` | XMLTV of the user bouquets (dvb: of the channels the box can stream), channel id = short id, at most 50 programmes per channel, times in UTC `+0000` | ctl:3477-3581 | N as a source of the guide (ctl:3607 names it in the playlist; src/gui/xmltv_setup.cpp:120) |
| xmltv.m3u | read | `mode`, `dvb=1`, `host` | an M3U with `tvg-url`, and per channel `tvg-id`, `tvg-name`, `tvg-logo`, `radio`, `group-prefix` (the host name), `group-title`, name, stream address | ctl:3583-3684 | N src/zapit/bouquets.cpp:1282 (the channels of other boxes), src/gui/webchannels_setup.cpp:170 |

#### Timers

| call | level | parameters | answer | source | used by |
|---|---|---|---|---|---|
| timer | read / write | none, or `format` | the list, below | ctl:411-416 | N src/gui/timerlist.cpp:910 (json) |
| timer?action=new | write | below | ok, whatever timerd said | ctl:3085-3341 | N src/gui/timerlist.cpp:469, 499, 574, napi:655, R remote.py:381 (old boxes) |
| timer?action=modify | write | as new, with `id` | ok | ctl:3079-3083 | - |
| timer?action=remove | write | `id` | ok, also for an unknown id | ctl:393-398 | N src/gui/timerlist.cpp:549, 562 |
| timer?get=pre, post | write | | the safety time in seconds | ctl:399-409 | - |
| sendalltimers | write | `ip` or `name` of a box in the settings, `force` | ok, error. Sends the record timers there and removes the sent ones here; with force all of them. **Defect**: an unknown `name` with `force=1` removes all without sending | ctl:422-454, napi:638-669 | - |

**The list as JSON or XML** (ctl:2871-3076): `timer` [ {`config` {`pre_delay`, `post_delay`}, `timer_list` [...]} ]. An item: `type` (a locale placeholder `{=L:..=}`), `id`, `state`, `type_number`; `alarm`, `announce`, `stop` (when set) as arrays of two, normal and with the safety time, `start` an array of one; each time {`text`, `date` DD.MM.YYYY, `time` HH:MM, `digits` Unix seconds, `day`, `month`, `year`, `hour`, `min`}; `repeat` {`count` "-", "&#x221E;" or "3x", `number`, `text`, `weekdays`}. Then by type: zapto `channel_id`, `channel_name`, `title`; record those and `audio` {`apids_conf`, `apids_std`, `apids_alt`, `apids_ac3`}, `recording_dir`, `epg_id`; standby `status` on, off; remind `message` (20 bytes); plugin `plugin`. Neutrino reads of it `config`, `type_number` 5, `id`, `state`, `repeat`, `alarm[0].digits`, `announce[0].digits`, `stop[0].digits`, `start[0].digits`, `epg_id`, `channel_id`, `title`, `audio.apids_conf` (src/gui/timerlist.cpp:935-975): **these have to stay**.

**The list as text** (ctl:2780-2846): `id type repeat repeatcount announce alarm stop data`; data is the channel name, the message or `Standby: ON`, cut at 22 bytes, or with `format=id` the channel id.

**New timer**: the time as `alarm`, `stop`, `announce` in Unix seconds (ctl:3095-3104); or `alDate`, `stDate` as DD.MM.YYYY and `alTime`, `stTime` as `HH.MM`, **with a dot** (ctl:3105-3141); or in pieces `ad amo ay ah ami`, `sd smo sy sh smi` (ctl:3142-3177). One minute is taken off the announcement, for a recording two more (ctl:3179, 3257). `type` = 5: 1 shutdown, 3 zapto, 4 standby, 5 record, 6 remind, 7 sleeptimer, 8 plugin, 9 immediate record (lib/timerdclient/timerdtypes.h:61-73). `rep`, `repcount`, `wd` (weekdays); `apcf`, `apst`, `apal`, `apac` = on for the sound tracks; `rs`, `aj` = 1 or on for the safety time and following the guide; `start` the start of the programme; `channel_id` or `channel_name`; `rec_dir`; `sbon` = 1; `msg` (30 bytes); `PluginName`, system level only, else an empty answer (ctl:3289-3297). `update=1` changes the timer `id`; without id it replaces the first timer with the same start time, whatever that is for (ctl:3299-3335). **Defect**: `type=9` ends Neutrino (no data for it, ctl:3253, 3338, lib/timerdclient/timerdclient.cpp:399).

#### Box

| call | level | parameters | answer | source | used by |
|---|---|---|---|---|---|
| standby | read / write | `on`, `off`, `cec=off` | on or off without parameters; ok | ctl:610-661 | LT neutrino-livetest:244, 251, 257, R remote.py:253 (old boxes) |
| shutdown, reboot, restart | system | none allowed | ok | ctl:1027-1060 | - |
| message | write | `popup` or `nmsg`, `timeout`, `nobutton=1` | ok, error | ctl:894-932 | SU slot-update:30, LT neutrino-livetest:196, 300, 311 |
| rc | write | `lock`, `unlock`, `status` | ok; status: on = the remote control works | ctl:664-694 | - |
| rcem | write | a key name, as `KEY_OK` | ok, error for an unknown key or while keys of clients are refused | ctl:1099-1169 | R remote.py:249 (old boxes) |
| volume | read / write | none; `mute`, `unmute`, `status`; a number | the number, 1 / 0, ok | ctl:1220-1249 | - |
| startplugin | system | `name` | ok | ctl:2576-2597 | - |
| reloadsetup | system | | ok | ctl:2381-2385 | WF neutrino-webtv-fast:103 |
| reloadplugins | system | | ok | ctl:2387-2394 | ML neutrino-moonlight:22 |
| info | read | none: name and version; `streaminfo` 4 lines, `version` the version file, `httpdversion` "3", `nhttpd_version`, `hwinfo` (with the **MAC address**) | text | ctl:935-954, 988-1003 | R remote.py:231 (old boxes) |
| version | read | | the version file, `key=value` | ctl:2376-2379 | LT neutrino-livetest:171 |
| boxinfo | read | | `vendor=`, `boxname=`, `boxarch=` lines | ctl:956-986 | - |
| osinfo | read | | /etc/os-release | ctl:1006-1024 | - |
| getdate, gettime | read | gettime `rawtime` | DD.MM.YYYY; HH:MM:SS, Unix seconds | ctl:699-727 | - |
| signal | read | `sig`, `snr`, `ber` | `SIG: `, `SNR: ` in percent, `BER: `, or one number | ctl:2650-2681 | - |
| aspectratio, videoformat | read / write | videoformat: a name of automatic, 4:3, 14:9, 16:9, 20:9 (napi:124) | the name; ok, error. **Defect**: an unknown name reads past the table (napi:502) | ctl:1171-1186 | - |
| audio, crypt | read / write | `info` | codec and rate; `System:caid` lines | ctl:1210, 1252, napi:558-593 | - |
| videooutput, vcroutput, avinputmode, lcd, system | read / write; system: system | | always ok, does nothing (`system` without parameters: error) | ctl:598, 1189-1207, 2600 | - |
| screenshot | read | `name` (letters, digits, `-_`, up to 64), `osd=0`, `video=0`, `format=jpg` | ok; writes /tmp/name.png, which this server does not hand out | ctl:2419-2444 | R remote.py:237 (old boxes) |
| glcdscreenshot | read | `name` | ok; writes a file in /tmp; only with graphlcd | ctl:2448-2459 | - |
| wol | system | a MAC address, or `mac=` | ok, error | ctl:586-595 | - |

#### Streams, files, shares

| call | level | parameters | answer | source | used by |
|---|---|---|---|---|---|
| streamurl | read | `id`, none = current | the address, no line end; error | ctl:3725-3740 | R remote.py:385 (old boxes) |
| build_playlist | read | `id` | writes /tmp/channel.m3u and redirects there. **Defect**: that address is not served, 404 | ctl:3871-3906 | - |
| build_live_url | read | `vlc_link` not empty | the same with /tmp/vlc.m3u and all channels | ctl:3832-3868 | - |
| get_logo | read | an id | the path of the logo file, or nothing | ctl:3908-3915 | - |
| statfs | read | `path` = /; formats | `statfs` {`path`, `f_type`, `f_bsize`, `f_blocks`, `f_bfree`, `f_bavail`, `f_files`, `f_ffree`, `f_fsid`, `f_namelen`, `f_frsize`} | ctl:3954-3986 | - |
| getdir | read | `dir` moviedir, recordingdir, allmoviedirs; `subdirs=true`; formats, old | `dirs` [{`dir`}] | ctl:4014-4096 | - |
| getmovies | read | `dir` as above or a path below /media, /mnt or the recording directory; `subdirs=false`; formats | `movies` [{`title`, `path`, `size`}], all files | ctl:4127-4226 | - |
| netmount | system | none: a line per entry, tab-separated: nr, type cifs, nfs, ftpfs, server, share, local directory, automount, mounted, user, options 1, options 2, MAC. `action=set&nr=` with `type ip dir local_dir automount username password options1 options2 mac`; `action=mount`, `umount` with `nr` | lines; `ok` or a sentence | ctl:3742-3830 | - |
| xmltvlist | system | `webtv`, `webradio`, `xmltv`, each a list with line ends | ok; sets the lists until the settings are saved elsewhere | ctl:3686-3721 | - |

### Notes on /control

- JSON strings are escaped where a value goes through outValue/outPair; in XML these are not protected and break the document with `&` or `<` in them: `channel_name`, `title`, `message`, `plugin`, `recording_dir` of the timer list (ctl:2992-3052), `channelname` of epgsearch (ctl:2189).
- epgsearch as JSON gets a trailing comma when the last hits have ended already (ctl:2170-2174, 2217).
- `eventid2fsk` reads its id from the parameter `fskid` (ctl:2339), so it works only with both.
- `getbouquets?encode=true` and the bouquet names of `epg` are written with `&#n;` entities, not percent-encoded (ctl:1864, 2037).

## 5. Without a known client

- /api/v1: `GET osd/remote/keys`, `GET osd/remote/layout`, `GET epg/current`.
- /control, used only by Neutrino and its scripts: getchannel, timer (new, remove, list), xmltv.xml, xmltv.m3u, setmode, zapto, standby, message, version, reloadsetup, reloadplugins, reloadchannels. Used only for old boxes: getbouquet, getbouquets, rcem, info, screenshot, streamurl. **All others have no known client**; they are documented by `doc/nhttpd/nhttpd_controlapi.html`, so unknown ones (scripts of users, old apps) may exist.
- The documentation there still names `config`, `file`, `scartmode`, `settings` and `yweb`; the server has none of them and answers 501.
