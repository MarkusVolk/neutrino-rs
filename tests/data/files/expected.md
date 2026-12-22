# What a reader has to get out of the samples

Everything here is invented. Source lines: `~/git/neutrino` at `af3507d76`; formats: `docs/contracts/files.md`.
"Today": later than the dates of 2020 in the files, earlier than May 2033. `␍` = a carriage return in the value.
Where the old program does something odd, the odd result is given and marked (quirk).

## CConfigFile (lib/libconfigfile/configfile.cpp:55-88)

`neutrino.conf` (no newline at the end)

| Key | Value |
|---|---|
| `language` | `deutsch`: the last one wins (:77) |
| ` language` | another key, with its blank (:77) |
| `#saved` | `old # tail stays`: a key; `#` before `=` (:74-77); written back |
| first line, `no equals sign here` | dropped (:72) |
| epg_dir | `/media/record/epg # beside the recordings`: `#` belongs to the value |
| network_nfs_dir_0 | `/export/a=b` |
| network_nfs_local_dir_0 | empty → `/mnt/mnt0` (src/neutrino.cpp:934-936) |
| parentallock_pincode | text `0042` |
| video_Mode | int 13 (`atoi`) |
| epg_save | bool **true**, empty is not `false` (lib/libconfigfile/configfile.cpp:213-230); as an int 0 |
| epg_save_standby | false |
| some_unknown_key, last_line_without_newline | kept, written back |

Built from it (src/neutrino.cpp): remote boxes `192.0.2.20` (name = ip, port 80, on) and `192.0.2.21` (`Küche`, 8080);
entry 1 has no ip and is skipped (src/neutrino.cpp:757-782). Search history `Tatort` only: size cut to 2, the empty one dropped, `News`
is number 2 and lost (:907-918). webtv: `/etc/neutrino/webtv/a.xml`, `http://example.org/list.m3u` (:1052-1062).
Usermenu: the defaults, no colour key is set (:1472-1475).

`neutrino-old.conf`: after migration (:7669-7708) infobar_casystem_display=1, infobar_casystem_frame=1 (the new key was
there), ci_pincode_0=`0815`, screen_StartX_a_0=40 ((60*2+1)/3), screen_EndX_a_0=1239 (((1859+1)*2+1)/3-1), and no
casystem_*, ci_pincode, screen_*_1, osd_resolution. After the upgrade (:1580-1668): youtube_api_key=`made-up-key`, font_file_monospace =
the default (the file does not exist), channellist_epgtext_alignment right, middle; ttx_font_file, youtube_dev_id, infobar_cn,
channellist_epgtext_align_right gone; version_pseudo current. `menu_Head_red` without `theme_name`: the colours are kept as a migrated theme (:515).

`crlf.conf`: language=`deutsch␍`, flag_a and flag_b both **true** (`false␍` is not `false`), number=12, list 1,2,3.

`bookmarks` (src/gui/bookmarkmanager.cpp:133-145): in the order of the file: `First`, `Ampersand & #hash` (`http://example.org/a?b=c`, `0`), `Third` (url and time empty).

`secrets.conf` (src/system/secrets.cpp:320-372): network_nfs_password_0 = `plain-example`, then sealed; assistant_stt_key cannot be opened (shorter
than 28 bytes) = not there, the line stays; assistant_claude_key empty = not there.

`scan.conf` (src/system/settings.cpp:180, :218-222): fec 5; at the next save plc 0 and plm 0.

`zapit.conf` (src/zapit/zapit.cpp:463-490): feTimeout 0 → 40, gotoXXLongitude 500 → 0, scanSDT 7 → 0; latitude 51.5; lastChannelTV
-3999999999999999 = 0xfff1ca056ce60001.

`frontend.conf`, adapter 0, frontend 0 (src/zapit/femanager.cpp:347-425): diseqcType 3 (new key wins), uni_freq 1210 (old key only); satellite 192: diseqc 0;
130: diseqc 1 (old key only); 282: only 3 numbers → defaults, diseqc -1, not configured.

`moviebrowser.conf` (src/gui/moviebrowser/mb_settings.cpp:152-206): gui = movie info, ts_only 0, filter reset to none (path does not exist), 2 rows: title 60, length 50
(width missing); dir 0 `/media/a` used, dir 3 `/media/b` not used; age 18.

`old.theme` (src/gui/themes.cpp:558-567): menu_Foot alpha 20, red 16, green 16, blue 17 (`int(x*0.4)+14`); menu_Foot_Text red 54, green 60, blue 60; the rest defaults.

## timerd.conf (src/timerd/timermanager.cpp:692-887, :1103-1130, :1431-1463)

Safety 120 s before, 600 s after. IDS: 9 numbers, the empty last one is dropped. Kept, with new ids:

| New | Old | |
|---|---|---|
| 1 | 3 | record 2000000060-2000003660, standard + AC3, title `Title #1 of 2`, given by hand; safety and adjust 1 (missing) |
| 2 | 7 | record, over but repeating Mon, Thu, Fri (0x3200): entered as finished, then moved to its next date; safety 0, adjust 0 |
| 3 | 20 | reminder, message `123456789012345678901234567890` (30 bytes) |
| 4 | 21 | plugin `some_plugin`, repeat 99 → once (:409-412) |
| 5 | 23 | standby, on |

Dropped: 12 (over, once), 22 (type 2), 24 (type 42), 25 (no fields, type 0).

## nhttpd (src/nhttpd/yhttpd.cpp:289-420)

- `nhttpd.conf`: port 8080, no https; password `pass#word`; tokens: read and system; ` write:short` is too short, `admin` unknown (src/nhttpd/api/apiserver.cpp:3639-3659).
- `nhttpd-v0.conf`: version 7, port 8081, directory `/srv/web`, user `box`, password `example`, authenticate true; `Testing` dropped; host set to 0.0.0.0.
- `nhttpd-v3.conf`: version 7 and hosted_directory added; mime types, sendAll and Language.selected stay as they are (quirk, src/nhttpd/yhttpd.cpp:327-347).

## Small files

- `audio.conf` (src/zapit/zapit.cpp:297-304): …0aaa: 257, mode 1, 100 %. …0bbb: 300, 75 %, sub 1, ttx 33 page 100. …0ccc: 400 and the rest of …0bbb: mode 0, 75, 1, 33, 100 (quirk). `not a line` changes nothing.
- `volume.conf` (:338-340): …0aaa: 257→75, 258→100; …0ccc: 400→50 (no newline); `…0bbb 300` ignored.
- `encoding.conf` (src/eitd/edvbstring.cpp:29-47): country `xyz` → 9; 0x0101/0x22bf → 2; 1078/1 → 64 (= ISO 6937); 0x0c82/0x0003 two-byte; the rest ignored.
- `epglanguages.conf` (src/eitd/SIlanguage.cpp:150-173): languages deu, ger, eng; mode FIRST_ALL (quirk; fixed since: ALL).
- `games.recent`: the two lines, the empty one skipped.
- `boxdiscovery.state` (src/system/boxdiscovery.cpp:498-508): reception on, two boxes; the unknown line skipped.
- `ard-posters` (src/system/recording_cover.cpp:507-520): a.jpg with `First film`, `First`; c.jpg with `Third`. Only while the file is younger than a day.
- `tuxtxt/tuxtxt2.conf` (lib/libtuxtxt/tuxtxt.cpp:2025-2046): ScreenMode16x9Normal 1 (3 & 1), Brightness 8, Transparency 1; others default.
- `tuxtxt/hotlist33.conf` (:152-171): 100, 200, 899, 303.
- `bad_package_pattern.list` (src/gui/opkg_manager.cpp:496-519): `kernel-module-x` yes; `neutrino-plugin` yes and `lib-neutrino` **yes** (quirk); `foo-dbg` yes, `foo-dbg-x` no.
- `tobackup.conf`: two paths, comments cut.
- `settingsupdate.conf` (src/gui/update_ext.cpp:637-687): log on, `/tmp/example.log`; copy `/etc/neutrino/config`, `/etc/hosts`; leave out example.conf only if it exists; delete `/etc/old-example`; `/proc` refused.
- `list-of-updates` (src/gui/update.cpp:413-415): one entry, name `A name with blanks`; the second lacks fields and ends the list.
- `image-version`: version `0301202612011230`: type 0, release 301, 2026-12-01 12:30.
- `runtime/timer`: 3600 s, LED 1, brightness 50. `runtime/exit-action`: reboot. `runtime/adzap.data`: src/gui/adzap.cpp:233-239.

## Channels

`services.xml` (src/zapit/getservices.cpp:417-662, :1000-1025), "keep numbers" on, nothing in cables.xml and terrestrial.xml:

| Id | |
|---|---|
| b45403f00001283d | `Example "One" <HD>`, position 192, 11493 MHz, DVB-S2, number 5, flags 4, PIDs v 13ed a 13ee pmt 13ec, video type 1 |
| b45403f00001283e | `Second`: scrambled, number 5 taken → 0, flags 0 → 4; the second entry is ignored (:598-603) |
| b45403f00001283f | no name, radio, number 1, flags 2 (removed): read all the same |
| bb84040400016d66 | `Old units`: 11953000 kHz, 27500000 sym/s, `sys` missing: DVB-S, QPSK, 3/4 (src/zapit/frontend.cpp:967-1000); PIDs not taken, no pmt |
| (none) | West, -8: 12565000 kHz (rounded), pli 5 → DVB-S2X, no channel |
| 45110011f0010001 | `Cable`: position 0xF01, 346000 kHz; the position attribute -255 is not used |
| 15b9001221140002 | `Aerial`: position 0xE11, 490000 kHz → 490 MHz, type 0x1f |

`<unknown>` is skipped. `services-cut-off.xml`: nothing at all, not the entries before the break (lib/xmltree/xmlinterface.cpp:349-352).
`services-cable-without-name.xml`: the old program crashes (src/zapit/getservices.cpp:1015, std::string from NULL); a reader has to survive it.

`myservices.xml` after it (:556-617): `Added` (0aaa) and `No action` (0ccc) added, 283e removed, 283d replaced by `Replaced` without PIDs; 0bbb not added.

`bouquets.xml` (src/zapit/bouquets.cpp:566-740), sorted: `Alpha` (hidden, ci, empty), `Unknown` (empty), `Zeta & Sons` (id 0x00ff, epg, not hidden, **not locked**: `true` is not `1`)
with 283d (locked, `l="2"`) and 283e sorted by name; 283d once; ffff dropped.
`ubouquets.xml`: the favourites bouquet, locked, in this order: 283d (found although frq is 1 MHz off, shown as `My own name`), `Gone` (not found, locked, id 012003f00001ffff
because `11493000` is read as 16 bit, quirk), `Web` (TV, id ffffffffe26200f2), `Radio` (radio, id ffffffffd11ce57c, not locked).

`webchannels.xml` (src/zapit/getservices.cpp:1472-1489): only ffffffff01234567 = 900, if that channel exists; others: no web id, no id, number 0.

`satellites.xml` (Latin-1; :664-862): `Wöst`, position -8, three transponders: 11493000 H S2 8PSK; 12000000 V (9 & 7), DVB-S, modulation auto; 12564000 V
S2X, QPSK, stream 5, mode 1, code 8. `other` skipped.
`cables.xml`: `K`, nid 0xF001, position 0xF01: 346000 and 354000 kHz, DVB-C. `terrestrial.xml`: `T`, position 0xE11: 490000000 Hz DVB-T2 (no system), 506000000 Hz DVB-T.

`providermap.xml` (:1410-1446): 03F0/0001 → `First Provider` whatever it was called; 0404/0001 → `New` only if called `OLD`; elsewhere `ARD` → `ard`; `ZDFvision` → `ZDF`.

`epgmap.xml` (src/zapit/bouquets.cpp:2084-2099): …4567 → id c0040003f0283d; …4568 → guide `one.example`; …4569 → id 2 and `two.example`; third line nothing.

### Web TV

`webtv/list.xml` (:1440-1577), ids = first 8 bytes of md5(url) (files.md 0.5):
`A & B` (ffffffff952a9e38) in `Example News`, guide http://example.org/guide.xml.gz, channel `a.example`, logo; `By id` in `Example`, EPG id c004000100010aaa, no logo; `No address` ignored;
`Resolver` with example.lua; `Path` in `Example ` (empty genre leaves the blank, quirk) with /tmp/x.lua, as the list is a local file: from a URL the script is refused (:1328-1333).
`webtv/no-name.xml`: `X` in `WebTV`; no XML declaration, no newline at the end.

`webtv/list.m3u` (:1579-1737)

| Address | Title | Bouquet | |
|---|---|---|---|
| http://example.org/before-any-title | empty | none | |
| http://example.org/1.m3u8 | `One, the first` | `WebTV: News, World` | description `One`, tvg-id one.example, logo; id ffffffff71a356e4 |
| http://example.org/1b.m3u8 | same | same | keeps the last #EXTINF |
| https://example.org/2.m3u8 | ` Leading blank` | `Own` | text before the address cut |
| rtsp://192.0.2.40/3 | **empty** | `WebTV` | the `"` in the title: title and attributes lost (quirk) |
| http://example.org/4 | `Four` | `WebTV` | tvg-id `tvg-id=unquoted` (quirk); `udp://` before it ignored |

Guides: http://example.org/g1.xml, http://example.org/g2.xml.gz. Description where none is given: `m3u stream`.

`webtv/bouquet.tv` (:1739-1851), bouquet `WebTV: Example group`, with services.xml loaded:
`One` → http://example.org/one.m3u8:One, EPG id b45403f00001283d; `Two`, `hree` (no blank after the colon, quirk) and `Fou` (no newline at the end, quirk) → their
addresses, with the **same EPG id** as One (quirk: it is not reset, :1748, :1790-1792); `No address` is not a channel.

## recording/ (src/driver/movieinfo.cpp:278-456)

`full.xml`: channelname `Example <HD>`, epgtitle `Tom & Jerry's "Show"`, id 13835902053662265917, info1 `Line one⏎Line two – dash`, info2 = info1 (empty, :451), epgid 3476778913792, mode 1,
video 5101 type 1, audio 5102 type 0 `deutsch` and 5106 type 1 selected with an **empty name** (`/`, quirk; the second 5102 is dropped), teletext 5104, genre 21/0, `Series`, 95 min, `DEU`, 1987, rating 75, quality 2, age 12,
last played 1700000000; start 120, end 5600, last 1800; bookmarks (0, 0, ``), (1500, 420, `Break & so`), (3000, -30, empty name because of `/`).

`odd.xml` (not well-formed): channelname `Old tag`; epgtitle `A <b> &unknown; & bare` (decoded twice, quirk); id 0 (`<idx>` is taken for `<id>`, the number is then read at `>77`, quirk);
info1 `>⏎`: the text of `<info1/>` runs to the next `<`, and the tag after it, `<info2>`, is skipped with it, so info2 is empty and becomes a copy (quirk); quality 3; length 0; mode 12; productiondate 1999; audio 1 (type 1, selected: taken from the next element, quirk) `first`, audio 2 `second`;
bookmark pos 5, length 10 (values by position, not by name, quirk).

`crlf.xml`: `Title`, info1 `a␍⏎b`, 42 min. `empty.xml`: no info (:609-612); the title is the file name.
`kept_temp.keep` (src/driver/record.cpp:1096-1112): kept_temp.ts becomes /media/record/movies/Example_Title_20260101_200000.ts.
`logo.pgm` (src/driver/logo_marks.cpp:283-301): corner 1, frame 1280x720, 8x8, set where > 127: columns 0, 2, 4, 6, 32 pixels.

## epg/

`index.xml`: the event file is read, the missing one skipped. `03f00001283d.xml` (src/eitd/xmlutil.cpp:295-451): event 0x00a1, table 0xd0 (0x50 | 0x80), `Titel & mehr` / `Title`, text `Kurz`, extended `Erster Teil. Zweiter Teil.` (without
lang dropped), 2000000000 + 3600, content 0x15 user 0 (the second only with full classification), component 5/3/1 `HD`, DEU 9, linkage b0 `Option` to 03f0/0001/283e. Event 0x00a2 without texts. The service with
network 0000 is skipped (:315).

`xmltv.xml`, `xmltv.xml.gz` (same content; :455-642), for a channel with guide id `one.example`: 2033-05-18 01:33:20 UTC, 1 h, `Titel`, `Unter`, `Eins⏎Zwei`; 2033-05-18 03:33:20 UTC (= 2000000000, no offset is UTC) `UTC`. `xmltv-two-streams.xz`: one programme `A & B`, 2033-05-18 03:33:20 UTC, 1 h, packed in two xz streams in a row.
Not: `Past`; `No end`; `No seconds`. `Prefix` (channel `one`) is given to `one.example` (quirk, :619; fixed since: no channel).

`epgfilter.xml` (:207-241): whitelist, now/next exempt; 0001/03f0/283d; blacklist 0085/0/0 (0 = any). `dvbtimefilter.xml` (:243-272): 0001/03f0/0, `0x` accepted.

## Appearance, plugins, games

`test.locale` (src/system/localize.cpp:197-252): menu.back `Zurück`; menu.next ` two blanks` (first wins, second blank stays); linebreak.key `one⏎two`; crlf.key `text`; empty.key empty; hash.key `#1`; last.key `no newline`;
`key-without-text` ignored. (Only known keys count.) `iso-639.tab` (:61-80): ger, deu → German; eng → English; roh → `Romansh; Rumantsch`.

Plugins (src/gui/plugins.cpp:211-360, src/include/plugin.h:8-26):
- `example.cfg`: script, multimedia menu, key auto, back to the menu repainted, terminal. Name `Beispiel` with language deutsch, else `Example`. Description `a` (up to the second `=`), with deutsch **empty**. Not hidden: `#hide` is another key.
- `too-long.cfg`: Lua, `Long`, not hidden, no integration: only 20 lines are read.
- `crlf.cfg`: Lua, name `Carriage␍`, menu_return repaint (`exit␍` is unknown).
- `reject.cfg`: not listed.

Games (src/system/games.cpp:73-187): `snes.cfg` run `emulator --opt=1 %s`, index 20; `broken.cfg` not listed. `names.md`: exone `Example One`, 1991, `Maker A`, `Board`; exbad, exbios, exsys, short and every game not in the table are dropped unless `unlisted=1`, which keeps the last kind only.

## playlists/

- `audio.m3u` (src/gui/audioplayer.cpp:1461-1545): `<dir>/music/song.mp3` and `<dir>//abs/other.mp3`, each only if it is there; http://example.org/stream `Radio, the station`, -1 s; `https://` is looked for as a file and dropped (quirk); icy://example.org/icy.
- `movie.m3u` (src/gui/movieplayer.cpp:5322-5369): `<dir>movies/one.mkv` as `Film   One ` (`:` and `"` → blank); an entry with only the directory (quirk: the line with just a CR); `<dir>two.mkv` with the same name; https://example.org/s.m3u8 as `Stream: x`.
- `radio-favorites.xml` (src/gui/audioplayer.cpp:1296-1365): r1 `One` with logo; list.pls fetched and unfolded; r3 without a name; the one without an address skipped.
- `link.url` (src/driver/netfile.cpp:839-860): http://example.org/link. `list.pls`: http://example.org/p1, http://example.org/p2. `netfile`: debug, cache 16, log to a file.

## XML and JSON of the system

- `weather-favorites.xml` (src/gui/weather_setup.cpp:240-251): `Ä-Town`, Example, `51.5,-0.1`.
- `timezone.xml`: `(GMT+01:00) Example, Test` → `Berlin`; `other` skipped.
- `series-timers.json` (src/system/series_timers.cpp:144-167): a1 `Example Ä`, set [2000000000], generic [`Folge`]; a4 `Minimal`, created 0. Not: a2 (no title), a3 (channel is not text), `"text"`.
- `mcp-oauth.json` (src/nhttpd/tuxboxapi/mcpoauth.cpp:226-253): client-one; one refresh token (the other is expired); no access token (unknown client).
- `web-devices.json` (src/nhttpd/api/pairing.cpp:130-139): d1 only.
