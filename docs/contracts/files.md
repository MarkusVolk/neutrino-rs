# File contract

What Neutrino reads and writes, as the existing C++ code does it. A replacement has to read all of it and write
what the old program, the plugins and the scripts can still read.

- Source state: `~/git/neutrino` at commit `af3507d76` (not the working tree, which has been changing
  since: line numbers there may be off, and the points marked **(fixed since)** differ). `path:line` is relative to it; a bare `:line` belongs
  to the last path named before it. `MN/` is `~/bitbake-builds/master/layers/meta-neutrino/`, `NR/` is
  `~/git/neutrino-remote/`.
- Samples and what a reader must get from them: `tests/data/files/` and its `expected.md`.
- The HTTP interface, the web UI and MCP are not here (`web.md`, `mcp.md`), only the formats of their files.
- **(quirk)** marks behaviour that looks like an accident. Files in the field rely on what is *read*; whether the
  quirk is kept is a decision, not a given.

## 0. Common rules

### 0.1 Directories

Compile-time macros, upstream defaults meson.build:28-62, values of the images
MN/recipes-neutrino/neutrino/neutrino-common-vars.inc.

| Macro | Images |
|---|---|
| CONFIGDIR | /etc/neutrino/config |
| ZAPITDIR | /etc/neutrino/config/zapit |
| DATADIR / DATADIR_VAR | /usr/share/tuxbox / /var/tuxbox |
| CONTROLDIR / _VAR | /usr/share/tuxbox/neutrino/control / /var/tuxbox/control |
| FLAGDIR | /var/etc |
| GAMESDIR | /etc/neutrino/plugins |
| GAMESYSTEMDIR | /usr/share/tuxbox/neutrino/games |
| PLUGINDIR / _VAR / _MNT | /usr/share/tuxbox/neutrino/plugins / /etc/neutrino/plugins / /mnt/plugins |
| WEBTVDIR / _VAR | /usr/share/tuxbox/neutrino/webtv / /etc/neutrino/webtv |
| WEBRADIODIR / _VAR | /usr/share/tuxbox/neutrino/plugins/webradio / /etc/neutrino/plugins/webradio |
| LOCALEDIR / _VAR | /usr/share/tuxbox/neutrino/locale / /var/tuxbox/locale |
| THEMESDIR / _VAR | /usr/share/tuxbox/neutrino/themes / /var/tuxbox/themes |
| ICONSDIR / _VAR, LOGODIR / _VAR | /usr/share/tuxbox/neutrino/icons[/logo] / /var/tuxbox/icons[/logo] |
| PRIVATE_/PUBLIC_/HOSTED_HTTPDDIR | /usr/share/tuxbox/neutrino/httpd / /var/tuxbox/httpd / /mnt/hosted |

On a desktop `/etc/neutrino` and `/var` are bind mounts of `${XDG_DATA_HOME}/neutrino/{etc,var}`
(MN/recipes-neutrino/neutrino-desktop/files/neutrino-desktop), so the same absolute paths hold.

### 0.2 CConfigFile, the `key=value` format

Used by every `.conf` of section 1 marked CConfigFile, by bookmarks, themes and Lua plugins.

Reading (lib/libconfigfile/configfile.cpp):
- The file cannot be opened: false, the values in memory stay (:59, :83-86). Opened: the map is emptied first (:62).
- Line by line at `\n`; the last line counts without a newline (:67-69).
- Key: everything before the first `=`, **not trimmed** (:71, :77). Lines without `=` are ignored (:72).
- Value: after the first `=` up to the end of the line, not trimmed. Further `=` and `#` belong to the value
  (**fixed since**: at af3507d76 the value ended at the first `#`, :74-77, though saving wrote it whole). A line
  `#key=value` is not a comment but the key `#key`; it survives the next save.
- The last of several equal keys wins (:77). `\r` stays part of the value (nothing strips it).
- There is no escaping, no quoting, no section, no encoding rule: bytes, UTF-8 by convention.

Types: bool is true unless exactly `false` or `0` (:230), so an empty value and `false\r` are true. int32 is `atoi`
with `false`→0 and `true`→1 (:255-259), int64 `atoll` likewise (:284-288): leading blanks and trailing text are
tolerated, garbage is 0. Lists are split at the delimiter given to the constructor (`,` or tab), empty inner elements
are kept as 0 or "", an empty last element is dropped (:316-344, :347-375).

A missing key yields the caller's default, is stored with it, and raises "unknown key" (:216-222); most owners then
rewrite the file. `saveDefaults=false` (lib/libconfigfile/configfile.h) turns that off.

Writing: `<file>.tmp`, keys in byte order, `key=value\n`, fdatasync, chmod 0644, rename, fsync of the directory
(lib/libconfigfile/configfile.cpp:97-152). Atomic; a symlink at the place of the file is replaced by a file. `\n` and `\r` in a value become a blank
(:193-200). Unknown keys are kept, lines without `=` and the order are not.

### 0.3 XML

parseXmlFile, lib/xmltree/xmlinterface.cpp:234-363 (pugixml):
- Any parse error gives no document at all (:349-352): the whole file is ignored.
- Encoding: when the first line, upper-cased, contains `ISO-8859-1` the file is Latin-1 (also `ISO-8859-15`,
  a substring test; :269-271), otherwise detected from a BOM, UTF-8 without one. Values are UTF-8 afterwards.
- A name ending in `.gz` (only that spelling) is unpacked; its size is taken from the gzip trailer (:240, :292-321).
- Numeric attributes: `strtoul`/`strtol`, missing or garbage is 0 (:53-71). Base as listed per attribute; base 0
  takes `0x` and leading-zero octal.
- Unknown elements and attributes are ignored unless noted.
- Written text escapes `<` `>` `&` `"` `'` and drops bytes below 32 (:122-157).

### 0.4 Atomic writer

CAtomicFileWriter, src/system/helpers.cpp:145-343: side file `<target>.new`, created 0600 with O_NOFOLLOW (:233),
fflush, fchmod to the file mode, fsync, rename, fsync of the directory (:305-342). It follows a symlink at the
target (up to 16 links) and replaces the file behind it (:169-212).

### 0.5 Channel id

64 bit, src/zapit/types.h:71-79:
`(satellitePosition + freq*4) << 48 | tsid << 32 | onid << 16 | sid`, freq in MHz (cable: units of 100 kHz, src/zapit/types.h:121; terrestrial MHz, src/zapit/getservices.cpp:503-505); the lower 48 bits identify a service without its
place. URL channels: the first 8 bytes of md5(url), little endian, `| 0xFFFFFFFF00000000` (src/zapit/types.h:74-77, :85).
Written in hex without `0x` in most files, as **signed decimal** in timerd.conf, zapit.conf and neutrino.conf, as
unsigned decimal in the recording XML. satellitePosition is tenths of a degree, west negative, so upper bits wrap.

## 1. Settings

### 1.1 neutrino.conf

`CONFIGDIR/neutrino.conf` (src/include/global.h:35), CConfigFile with tab as delimiter (src/neutrino.cpp:299); lists
inside values are still comma separated and split by their owner.

- Load src/neutrino.cpp:491-1538. A missing file is a first start (:504-505): defaults plus the start wizard. A
  missing key makes loadSetup return 2 and the file is written again (:1531-1536).
- Save :1674-2414, only when a value changed (:2410-2412). A save under another name is an export and always
  written (:2411-2414). scan.conf is saved with it (:1686).
- Who reads it besides Neutrino, literally and line by line:

| Key | Reader |
|---|---|
| `language=deutsch` / `language=nederlands`, whole line | game scripts and the game installer, MN/recipes-neutrino/neutrino-plugins-games/files/installer/neutrino-game-installer:697 |
| `network_nfs_recordingdir` | MN/recipes-neutrino/neutrino-plugins-games/files/moonlight/neutrino-moonlight:14, MN/recipes-neutrino/neutrino-plugin-mediathekviewweb/files/mediathekviewweb.lua:323 |
| `network_nfs_streamripperdir` | MN/recipes-neutrino/neutrino/files/streamripper.sh (awk, `=` as separator: the value ends at a second `=`) |
| any key | Lua plugins through `configfile` (src/gui/lua/lua_configfile.cpp:55-119) and `DIR["CONFIGDIR"]` (src/gui/lua/luainstance.cpp:491-524) |

  So: one `key=value` per line, no blanks around `=`, no quotes, and `language` keeps the *file name* of the locale.
- Written before the first start by the image (MN/recipes-neutrino/neutrino/): `video_Mode`, `osd_resolution`,
  `xmltv_xml_count`, `xmltv_xml_0`, `epg_save`, `startchanneltv_id` and a few more. A file of a dozen keys is a
  normal input. `video_Mode` is read once more before everything else (src/neutrino.cpp:315-319).

Key groups. N counts from 0.

| Group | Rule |
|---|---|
| theme colours | all keys of 5.2 live in this file as well (:516, :1692). `theme_name` missing but `menu_Head_red` present: the colours are kept as a migrated theme; neither: default theme (:515) |
| `mode_icons_flagN` | paths; defaults /tmp/tuxmail.new, /var/etc/.call, .srv, .card, .update (:551-566) |
| `timer_remotebox_ip_count`, then `timer_remotebox_{ip,rbname,user,pass,port,enabled}_N` | empty ip: entry skipped; empty rbname: the ip; port 80; enabled true (:757-782) |
| `epg_search_history_max` 10, `_size`, `epg_search_history_N` | size capped to max, empty ones dropped (:907-918) |
| `network_nfs_{ip,mac,local_dir,dir,automount,mount_options1,mount_options2,type,username,password}_N` | N 0..7 (src/system/settings.h:666); mac `11:22:33:44:55:66`; empty local_dir → `/mnt/mntN`; password see below (src/neutrino.cpp:929-943) |
| `network_nfs_{recording,movie,audioplayer,picture,streamripper}dir` | directories (:957) |
| `timeshiftdir` | empty or equal to the recording directory → `<recordingdir>/.timeshift` (:993-1010) |
| `recordingmenu.filename_template` | default `%C_%T_%d_%t` (:971), see 3.3 |
| `webtv_xml_count`, `webtv_xml_N`; same with `webradio_` | count 0: the old single key `webtv_xml` / `webradio_xml` (:1052-1069, :1084-1101). Entries: absolute path or URL. Files found by themselves (4.4) are not saved here |
| `webtv_xml_auto`, `webradio_xml_auto` | 1 = also scan the list directories (:1043, :1076) |
| `xmltv_xml_count`, `xmltv_xml_N` | guides, path or URL (:1108-1118) |
| `plugins_{disabled,game,lua,script,tool}` | comma lists of plugin file names without `.cfg` (:1129; src/gui/plugins.cpp:194-208, :354-358) |
| `timing.*`, info bar handling keys | the key is the *locale key name* of the setting (src/neutrino.cpp:1463-1468) |
| `usermenu_key_X`, `usermenu_tv_X`, `usermenu_tv_X_text` | X = red, green, yellow, blue, then 4, 5, …; any colour key empty → all four and the rest from the defaults; the numbered ones end at the first missing (:1471-1518). Items: comma list of numbers or plugin names |
| `key_*` | remote key codes as ints (:6939 ff.); the same keys in a file of their own via export/import, delimiter `,` (:6945) |
| `startchanneltv(_id)`, `startchannelradio(_id)` | name and signed decimal id (:1316-1318) |
| `language`, `timezone` | locale file name without extension, "" = ask (:873); `timezone` is the *name* attribute of 6.6 (:875) |
| `parentallock_pincode` | text, default `0000`, leading zeros matter (:1252) |
| `epg_dir`, `logo_hdd_dir`, `plugin_hdd_dir`, `downloadcache_dir`, `softupdate_url_file` | /media/record/epg (without root under the cache directory), /media/record/logos, /media/record/plugins, the recording directory, /var/etc/update.urls (:880-885, :961, :1128, :960, :1179) |

Migration, on every load (:7669-7708): keys of the table :7644-7665 are renamed, an existing new key wins, the old one
is deleted (casystem_* → infobar_casystem_*, screen_*_lcd → screen_*_a_0, screen_*_crt → screen_*_b_0,
timing.infobar_movieplayer → timing.infobar_media_video, ci_* → ci_*_0). `screen_*_{a,b}_1` go away; with
`osd_resolution=1` their values replace the `_0` ones scaled by 2/3 — start `(v*2+1)/3`, end `((v+1)*2+1)/3-1` (:7694-7705).
`osd_resolution` is then deleted (:7707).

Upgrade by `version_pseudo`, a `YYYYMMDDhhmmss` text compared as text, default `19700101000000` (:1522, :1528, :1580-1668).
Steps that touch the file: before 20210331 screen_preset is inverted and the `_lcd_`/`_crt_` keys go; 20210428 recording_type = file; 20211209 bouquetlist_mode = channel list; 20210702
infobar_cn goes; 20220114 weather_country goes; 20220130 ttx_font_file → font_file_monospace; 20220506
channellist_epgtext_align_right → channellist_epgtext_alignment; 20221129 two glcd_weather keys go; 20240405
youtube_dev_id → youtube_api_key; 20240922 weather_api_version 3.0; 20260704 power_off_selected from shutdown_real.

`DATADIR/neutrino/.plocked` readable = parental lock forced on (:509; src/include/global.h:37).

### 1.2 Secrets

Keys `network_nfs_password_N`, `assistant_claude_key`, `assistant_openai_key`, `assistant_mcp_token_N`,
`assistant_stt_key`, `assistant_box_server_token` are not kept in neutrino.conf (src/neutrino.cpp:943, :1194-1213).
A value still found there is stored in the best store and the key deleted; only if no store takes it does it stay
(:468-487). The same names are used in every store. Order of the stores (src/system/secrets.cpp:59, :446-468):

1. Secret service: schema `org.tuxbox.Neutrino.Secret`, attribute `name` (:134-143), label `Neutrino: <name>` (:184).
2. systemd-creds: `CONFIGDIR/credentials/<name>.cred`, encrypted with `--name=neutrino-<name>`, `--user` when not
   root (:210-223); directory 0700, file 0600, `.tmp` + rename (:245-258).
3. `CONFIGDIR/secrets.conf`, CConfigFile with `,`: `<name>=enc1:<base64>`, base64 of iv(12) + ciphertext + tag(16),
   AES-256-GCM, no additional data (:54, :295-316). Key: 32 raw bytes in `DATADIR_VAR/secrets.key`, 0600, made on
   demand, never part of a settings backup (:53, :271-292). A value without `enc1:` is taken as it is and sealed
   (:322-325, :370-371). A value that cannot be opened is treated as missing, not deleted (:365-367).
   base64 has `=` at its end but never `#`, so 0.2 holds.

A value found in a worse store than the best usable one moves there (:486-487).
**Still in clear text in neutrino.conf**: softupdate_proxypassword (src/neutrino.cpp:1189), timer_remotebox_pass_N (:778),
the PINs, the API keys of third-party services.

### 1.3 scan.conf

`CONFIGDIR/scan.conf`, CConfigFile, tab (src/system/settings.cpp:125; src/include/global.h:36). Read src/system/settings.cpp:133-190, written
:192-254. Ints: bouquetMode, scanType, scan_fta_flag 0, scan_nit 1, scan_nit_manual 0, scan_bat 0,
scan_reset_numbers 0, scan_logical_numbers 0, scan_logical_hd 1, fast_type 2, fast_op 0, fst_version 0, fst_update 0,
cable_nid 0. Names: satName, cableName `none`, terrestrialName. `sat_TP_*`: freq and rate as text in kHz and
symbols/s (`10700000`, `27500000`), fec 1, pol 0, mod, delsys, pilot, pli/plc text `0`, plm 0.
`sat_TP_fec=4` is read as 5 (:180). Without a stream id (pli 0) plc and plm are written as 0 (:218-222).
`cable_TP_*`: mod, fec, freq `369000`, rate `6875000`, delsys. `terrestrial_TP_*`: constel, bw, coderate_HP/LP, freq,
guard, hierarchy, transmit_mode, delsys, pli.

### 1.4 zapit.conf

`ZAPITDIR/zapit.conf`, CConfigFile, written src/zapit/zapit.cpp:203-280, read :493-551. Values out of range fall back to the
default (:463-490).

| Key | Type, default, range |
|---|---|
| saveLastChannel | bool, true; false: the next five are not written |
| lastChannelMode | 1 radio, 0 TV |
| lastChannelRadio, lastChannelTV, lastChannel, lastOTAChannel | channel id, signed decimal, 0 |
| writeChannelsNames | 0 never, 1 user bouquets, 2 provider bouquets, 3 both; default 3 (src/zapit/bouquets.h:246-249) |
| feTimeout | 40, 1..36000 (tenths of a second); feRetries 1, 0..1000 |
| rezapTimeout | 1 s, 0..3600 |
| scanPids | bool; scanSDT 0..2, 0; cam_ci 0..2, 2; noSameFE 0/1 |
| highVoltage | bool |
| gotoXXLatitude, gotoXXLongitude | text `%3.6f` with a point, absolute value ≤ 180 |
| gotoXXLaDirection 1, gotoXXLoDirection 0, repeatUsals 0 (0..100) | int |
| lastSatellitePosition, diseqcRepeats, diseqcType, motorRotationSpeed 18 (tenths of a degree/s) | int |

### 1.5 frontend.conf

`ZAPITDIR/frontend.conf` (src/zapit/femanager.h:46), CConfigFile. Every value is written twice: as
`fe<adapter>_<number>_<name>` and as the old `fe<number>_<name>`; the reader prefers the first
(src/zapit/femanager.cpp:347-367).
- Names and defaults :442-464: diseqcType, diseqcRepeats 0, motorRotationSpeed 18, highVoltage 0, uni_scr 0, uni_freq 0, uni_pin 0,
  diseqc_order, use_usals 0, rotor_swap 0, force_mode 0, powered 0, lastSatellitePosition 0, mode, master 0.
- `..._position_<pos>`: 12 ints `position,diseqc,commited,uncommited,motor_position,diseqc_order,lnbOffsetLow,
  lnbOffsetHigh,lnbSwitch,use_in_scan,use_usals,configured` (:374-385). Fewer than 12: the entry is ignored and the
  defaults hold, −1,−1,−1,0,0,9750,10600,11700,0,0,0 (:411, :479-492). MHz. More are tolerated.
- `..._satellites`: list of the configured positions (:586-603).
- Not overwritten when a frontend of the file is missing now or when no satellite is configured any more (:644-657).

### 1.6 timerd.conf

`CONFIGDIR/timerd.conf` (src/timerd/timermanager.h:39), CConfigFile, `,`. Read once the clock is set
(src/timerd/timermanager.cpp:239-245); the ids are given anew and the file is written again right after (:407-408, :890).

- `EXTRA_TIME_START`, `EXTRA_TIME_END`: seconds before and after a recording. No file: 300/300 in memory and an
  empty file is saved (:897-903); a file without the keys: 300 too (**fixed since**: it was 0, :907-908).
- `IDS`: comma list. Per id `<n>`, all times epoch seconds as int32 (:1110-1130, written :1286-1319):

| Key | Meaning |
|---|---|
| EVENT_TYPE_n | 1 shutdown, 2 obsolete, 3 zap, 4 standby, 5 record, 6 reminder, 7 sleep timer, 8 plugin, 9 immediate record, 10 remote box (lib/timerdclient/timerdtypes.h:61-73). Unknown and 2: dropped (src/timerd/timermanager.cpp:885) |
| EVENT_STATE_n, PREVIOUS_STATE_n | 0 scheduled, 1 announced, 2 running, 3 finished, 4 terminated |
| EVENT_REPEAT_n | 0 once, 1 daily, 2 weekly, 3 biweekly, 4 four-weekly, 5 monthly, 6 by description; 0x100 weekdays with bits 9 Mon … 15 Sun. A repeat without a step becomes once (:409-412) |
| ANNOUNCE_TIME_n, ALARM_TIME_n, STOP_TIME_n | 0 = none |
| REPEAT_COUNT_n | 0 = for ever |
| STANDBY_ON_n | bool, type 4 (:1372) |
| EVENT_INFO_EPG_ID_n, EVENT_INFO_EPG_STARTTIME_n, EVENT_INFO_CHANNEL_ID_n | types 3 and 5; int64, signed decimal (:1437-1443) |
| EVENT_INFO_APIDS_n | bits 1 standard, 2 alternative, 4 AC3; 0 as configured, 255 all (:1446) |
| REC_DIR_n, EPG_TITLE_n | text; "" (:1449-1452) |
| EPG_TITLE_GIVEN_n | bool: the title was typed, not taken from the guide (:1457) |
| RECORDING_SAFETY_n, EPG_AUTO_ADJUST_n | int as bool, default 1 (:1460-1463) |
| MESSAGE_n | type 6, 30 bytes (:1829-1830) |
| NAME_n | type 8, plugin name, 255 bytes (:1873-1874) |

- What is kept at load: alarm ≥ now or stop > now; otherwise a repeating one is entered as finished, to be moved to
  its next date, and a single one is dropped (:698-712, the same for all types). A recording saved as running: a
  planned single one with its end to come starts again, others do not (:793-816).
- `CONFIGDIR/.adjust`: when absent, recordings are not adjusted to the guide (:1641).

### 1.7 nhttpd.conf

`CONFIGDIR/nhttpd.conf`, CConfigFile, `,`; read src/nhttpd/yhttpd.cpp:289-420, template src/nhttpd/nhttpd.conf.in. No file or an empty host:
written with the defaults (src/nhttpd/yhttpd.cpp:350-353, :417-418).

`configfile.version` 7. Version 0 = the ancient keys LogLevel, Port, PrivatDocRoot, PublicDocRoot, AuthUser,
AuthPassword, NoAuthClient, Authenticate, mapped to the new ones and the rest dropped (:298-317). Later steps
:321-347: mime types renewed, `mod_sendfile.sendAll`, `Language.selected`, `Language.directory` deleted **(quirk:
the first step that applies sets 7 at once, versions 2 to 4 skip the last one)**.

Keys: `WebsiteMain.{port 80,https true,https_port 443,host 0.0.0.0,directory,override_directory,hosted_directory}`
(:361-387), `webserver.websites`, `server.{log.loglevel,no_keep-alive_ips (list),host_names,user_name,group_name,chroot}`,
`Tuxbox.{DisplayLogos,LogosURL}`, `mod_auth.{username,password,no_auth_client,authenticate}`,
`mod_sendfile.mime_types` = `ext:mime,ext:mime,…`, `mod_cache.cache_directory`, `mod_weblog.{log_format,logfile}`.
`api.tokens` = `level:secret,level:secret`, level `read`, `write` or `system`, secret of at least 32 characters; other
entries are ignored without a word (src/nhttpd/api/apiserver.cpp:3639-3659). NR/src/remote.py prints such a line for the
user to paste. A token cannot contain `,`.

### 1.8 moviebrowser.conf

`CONFIGDIR/moviebrowser.conf` (src/gui/moviebrowser/mb.h:69), CConfigFile; read src/gui/moviebrowser/mb_settings.cpp:144-208, written :211-260. Also read by the web
API (src/nhttpd/tuxboxapi/controlapi.cpp:4024-4033). Defaults differ between "no file" (src/gui/moviebrowser/mb_settings.cpp:66-120) and "key missing" (:152-206).

mb_gui 0 (2 and 3 → info; :154), mb_browser_serie_mode, mb_serie_auto_create, mb_ts_only 1, mb_sorting_item 13,
mb_sorting_direction, mb_filter_item 24 = none, mb_filter_optionString, mb_filter_optionVar (a path filter whose
directory is gone is reset, :169-177), mb_parentalLockAge 18, mb_parentalLock, mb_storageDir_rec 1,
mb_storageDir_movie 1, mb_reload, mb_remount, `mb_dir_N` + `mb_dir_usedN` for N 0..7 (:190-193),
mb_browserFrameHeight{,General 65,Additional 75} in percent, mb_browserCutLongRowText, mb_browserRowNr (≤ 10),
`mb_browserRowItem_N`, `mb_browserRowWidth_N`, mb_browserAdditional. Item numbers src/gui/moviebrowser/mb_types.h:48-72 are part of the format.

### 1.9 bookmarks

`CONFIGDIR/bookmarks` (src/gui/bookmarkmanager.h:45), CConfigFile, tab: `bookmarkcount`, `bookmarkN.name`, `.url`, `.time`
(text, seconds). At most 10; read from the highest N down to 0, so the order turns with every load and save **(quirk)**
(src/gui/bookmarkmanager.cpp:126-164).

### 1.10 tuxtxt

`CONFIGDIR/tuxtxt/tuxtxt2.conf` and `hotlist<pid>.conf` (lib/libtuxtxt/tuxtxt.h:68). Lines `Name value`, value `%i` (decimal, 0x hex, 0
octal), unknown lines ignored (lib/libtuxtxt/tuxtxt.cpp:2017-2030); names and order :2326-2344. The hot list is one page per line, hex
`100`…`899` (as hex, so `8FF` is refused and `2AB` is not), others ignored, at most 10; no usable line = 100 and 303, and that default is stored as "no file"
(:150-181, :196-212). Both written in place.

### 1.11 Small ones

| File | Format |
|---|---|
| `ZAPITDIR/audio.conf` | `<channel id hex> <apid> <mode> <volume> <subpid> <ttxpid> <ttxpage>` decimal, per line; short lines leave the values of the line before **(quirk)** (src/zapit/zapit.cpp:284-319). In place |
| `ZAPITDIR/volume.conf` | `<channel id hex> <apid> <volume percent>`; several lines per channel; lines with fewer than 3 fields ignored (:325-354). In place |
| `CONFIGDIR/encoding.conf` | `#` comments; `deu ISO8859-9`, `<tsid> <onid> ISO8859-9`, `<tsid> <onid> ISO6937`, `<tsid> <onid>` (two-byte mapping); ids decimal or 0x hex (src/eitd/edvbstring.cpp:19-49). Read only |
| `CONFIGDIR/epglanguages.conf` | words separated by white space: mode `FIRST_FIRST` `FIRST_ALL` `ALL_FIRST` `ALL_ALL` `OFF`, then language codes in order of preference; unknown mode = FIRST_ALL; no word at all = language OFF (src/eitd/SIlanguage.cpp:142-178). `ALL` is written but read as FIRST_ALL (:185-187; **fixed since**). In place |
| `CONFIGDIR/games.recent` | `<system>/<id>` per line, newest first, at most 24; `.tmp` + rename (src/system/games.cpp:41-42, :225-250) |
| `CONFIGDIR/boxdiscovery.state` | `reception 0|1`, `box <usn> <host[:port]>`; a line with another first word is skipped (src/system/boxdiscovery.cpp:493-524). `.tmp` + rename |
| `CONFIGDIR/ard-posters` | cache: `<url>\t<title>\t<title>…`, valid 24 h by its mtime, CRLF accepted, lines without a title skipped (src/system/recording_cover.cpp:496-520, :479-492) |
| `CONFIGDIR/tobackup.conf`, `settingsupdate.conf` | paths, see 7.3 |
| `CONFIGDIR/initial/*` | start values, copied to ZAPITDIR by the start wizard (src/gui/start_wizard.cpp:144-151) |
| `CONFIGDIR/devtable.txt` | only looked for by the update (src/gui/update.cpp:1000) |

### 1.12 series-timers.json

`CONFIGDIR/series-timers.json` (src/system/series_timers.cpp:54), UTF-8 JSON:
`{"rules":[{"id":text,"title":text,"channel_id":"<hex>","created":epoch,"set":[epoch…],"made":[epoch…],"generic":[text…]}]}`.
Anything of the wrong type counts as empty (:125-165); a rule without id, title or channel is dropped (:166); a file that
does not parse = no rules (:142). Written with tabs, `.new` 0644, fsync, rename (:172-209).

### 1.13 Tokens and keys of the web server (format only)

| File | Format |
|---|---|
| `CONFIGDIR/mcp-oauth.json` | `{"clients":{id:{"name","created","redirect_uris":[]}},"refresh_tokens":{h:{"client","expires"}},"access_tokens":{h:{…}}}`; h = base64url SHA-256 of the token, times epoch seconds; expired entries and those of unknown clients are dropped at load (src/nhttpd/tuxboxapi/mcpoauth.cpp:212-253, :263-293). `.tmp` 0600 + rename (:303-312) |
| `CONFIGDIR/web-devices.json` | `{"devices":[{"id","name","created","last_used","hash"}]}`, hash = 64 hex digits, else dropped (src/nhttpd/api/pairing.cpp:117-139). `.new` 0600, fsync, rename (:161-172) |
| `CONFIGDIR/https/{ca.key,ca.crt,server.key,server.crt,server.names}` | PEM, P-256; CA 3650 days, server 397 days, renewed 30 days before the end or when the names change (src/nhttpd/yhttpd_core/ycert.cpp:47-56, :275-301). Paired phones trust ca.crt: it must survive |
| `/run/neutrino/api-url`, `api-token` | section 8 |

## 2. Channels

### 2.1 services.xml

`ZAPITDIR/services.xml`, written src/zapit/getservices.cpp:1103-1191 as /tmp/services.tmp and then **copied** over the old
file, not atomic (:1068-1080, :1179; **fixed since**: `.tmp` + rename). Read :417-662, :1000-1025.
```
<zapit api="4">
  <sat name="…" position="192" diseqc="-1" uncommited="-1">      tenths of a degree, west negative, decimal
  <cable name="…" position="…">  <terrestrial name="…" position="…">
    <TS id="hex4" on="hex4" frq= inv= sr= fec= pol= mod= sys= [pli= plc= plm=]>
      <S i="hex4" n="…" v= a= p= pmt= tx= (hex) t="hex" vt= s="0|1" num="dec" f="dec"/>
```
- Attributes per delivery system src/zapit/transponder.cpp:125-172; `S` src/zapit/channel.cpp:405-423. frq kHz (terrestrial Hz), sr symbols/s.
- `sat` is identified by position; `cable` and `terrestrial` by **name**, their position attribute is written but not
  used (src/zapit/getservices.cpp:634-647): they get the position of the entry of that name in cables.xml or terrestrial.xml, else the next
  free one from 0xF01 or 0xE11 on (:955-956, :1009-1018). The name must be there; it is written unescaped (:1082-1100).
- `sys` present: number of src/zapit/frontend.cpp:1370-1411 (0 DVB-S, 1 S2, 2 C, 4 T, 5 T2, 6 DTMB, 7 DSS, 8 Turbo, 9 ISDB-S, 10 ISDB-C, 11 ISDB-T).
  Absent (old files): the `fec` number also says DVB-S or S2 and QPSK or 8PSK (src/zapit/getservices.cpp:430-447; src/zapit/frontend.cpp:967-1098).
- Old units: satellite sr < 50000 is ksym/s, frq < 20000 MHz, else rounded to MHz (src/zapit/getservices.cpp:454-460); cable frq > 1000000 is Hz
  (:499-500); terrestrial frq < 1000000 is kHz (:491-492).
- pli 0 = no stream id; plm 0 = Gold, plc 0 = default Gold code; DVB-S2 with pli is S2X (:464-477).
- S: all hex except num and f. f bits: 1 new, 2 removed, 4 updated, 8 not found; 0 or missing = 4 (:550-553). num is only used
  when "keep numbers" is on (:583-595); a number used twice loses. PIDs count only with pmt and a (and v for TV; :609-617).
  Duplicate channel ids: the first one stays (:598-603). **(quirk)** vt is written decimal and read hex
  (src/zapit/channel.cpp:413; src/zapit/getservices.cpp:547).
- `services_changed` and removed channels: f=2 entries stay in the file until a scan drops them (:1154).

`ZAPITDIR/myservices.xml`: same structure, read last and never written; `<S action="add|remove|replace">`, no action = add; replace of a missing
channel does nothing (:556-567, :1054-1059).
`/tmp/currentservices.xml`: same with action, written by the SDT monitor; reading is compiled out (:1040-1053).
MN's settingsupdater plugin writes services.xml, bouquets.xml and satellites.xml and calls the reload.

### 2.2 bouquets.xml, ubouquets.xml

`ZAPITDIR/`, provider bouquets and the user's. Atomic with 0.4 (src/zapit/bouquets.cpp:424-463).
```
<zapit api="4">
  <Bouquet name="…" [bqID="hex4"] [hidden="1"] [locked="1"] [epg="1"] [ci="1"]>
    <S i="hex" t="hex" on="hex" s="dec" frq="dec" [n="…"] [un="…"] [l="1"]/>
    <S u="url" [r="1"] [n="…"] [un="…"] [l="1"]/>
```
- Optional attributes are only written when not the default (:373-383; src/zapit/channel.cpp:425-458). `frq` MHz, signed. `n` depends on
  writeChannelsNames, `un` = the user's own name, `r` radio, only ubouquets carry `u`.
- Reading src/zapit/bouquets.cpp:566-724. Flags are set by exactly `"1"` (:614-622). No name = `Unknown` (:594-596). `Favorites` in any case
  is the favourites bouquet and shown translated (:616-618). frq > 20000 is divided by 1000 (:646-647), but it is read as 16 bit first (`%hd`, :644), so a value in kHz comes out wrong **(quirk)**; use MHz (cable: 100 kHz).
- `l` differs: any number except 0 locks (:645).
- User bouquets and cable-only boxes also match a channel whose frq is off by a little (:653-654;
  src/zapit/getservices.cpp:289-307). A channel that is not there: kept as "not found" in user bouquets, dropped in provider bouquets (src/zapit/bouquets.cpp:684-705).
- A second entry of a channel in the same bouquet is dropped (:629, :680-683).
- Provider bouquets are sorted by name after loading, users' keep their order (:733-735, :718-719).
- The missing file is an empty list. Order of the lists :727-756: bouquets, web TV, web radio, ubouquets, web numbers.

### 2.3 webchannels.xml

`ZAPITDIR/webchannels.xml`, only with "keep numbers": `<webchannels><S id="hex64" num="dec"/>`; entries that are not
web channels, unknown, or whose number is taken are ignored (src/zapit/getservices.cpp:1463-1512). `.tmp` + rename.

### 2.4 satellites.xml, cables.xml, terrestrial.xml

`CONFIGDIR/` (src/zapit/settings.h:47-49), read only for Neutrino, replaced by users and settingsupdater. The shipped cable and terrestrial
files are Latin-1. One file per delivery system: the transponders are read by the system of the *file*, not of the element (src/zapit/getservices.cpp:916).
Root arbitrary; children `sat` (name, position dec), `cable` (name, nid), `terrestrial` (name), others skipped (:891-917). Cables and terrestrial
entries have no position of their own, they are numbered from 0xF01 and 0xE11 in file order (:907-911), so **their order is part of the channel ids**. `<transponder>` :664-862, numbers base 0:
- all: `frequency` or else `centre_frequency`.
- sat: symbol_rate, polarization (0 H, 1 V, 2 L, 3 R; masked with 7), system 0 S, 1 S2, 2 DSS, 3 Turbo, 4 ISDB-S (missing: S), modulation 0 auto, 1 QPSK, 2 8PSK, 4 16APSK,
  5 32APSK, fec_inner, rolloff (only S2; missing 0.25), is_id, pls_mode, pls_code. frequency in kHz, rounded to MHz.
- cable: symbol_rate, fec_inner, modulation, system 0 C, 1 ISDB-C; frequency > 1000000 is Hz.
- terrestrial: bandwidth, constellation, transmission_mode, code_rate_HP, code_rate_LP, guard_interval, hierarchy, plp_id, system 0 T, 1 T2, 2 DTMB, 3 ISDB-T, missing: **T2** (:823-825);
  frequency < 1000000 is kHz.
- No reader of the `flags` attribute was found.

### 2.5 Web TV and web radio lists

Sources in this order (src/zapit/bouquets.cpp:1247-1324): configured entries outside the list directories; the lists of other boxes
(`http://<box>/control/xmltv.m3u?mode=tv|radio&dvb=1`); then `*_VAR`, then the shipped directory, names ending in
`xml`, `m3u` or `tv` (three letters, case matters, no dot needed; :1228-1238), sorted, empty files skipped, a base
name already listed skipped, so a user's file hides the shipped one of the same name.
Type by extension in any case: `xml`, `m3u`, `m3u8`, `tv` (:1427-1438). URLs are fetched; the last good copy is used when that fails (:1369-1405).

**XML** (:1440-1577): `<webtvs name="…">` / `<webradios name="…">` with `<webtv …/>` / `<webradio …/>`. Attributes: `title` and `url` (both
needed), `description`, `genre` (own bouquet `<name> <genre>`), `epgid` (hex id or `auto` = look the title up),
`xmltv` (URL of a guide, added to the guides), `epgmap` (channel id in that guide), `logo` (used when there is no local one), `script` (Lua resolver, a name; a path with `/` only from local lists, :1328-1333).
No name: `WebTV` / `WebRadio`. Two sources with the same name get ` (tag)`. `urlkey` in the shipped template is not read.
Writers: the user, MN/recipes-neutrino/neutrino-webtv-fast/files/neutrino-webtv-fast (title, url, xmltv, epgmap, logo, genre, description; `.new` + rename).

**M3U** (src/zapit/bouquets.cpp:1579-1738, markers :60-74), lines up to 1023 bytes, a longer one ends the list (:1597), CR stripped:
- `#EXTM3U` line: guide URLs from `tvg-url=`, `x-tvg-url=`, `url-tvg=`, `x-url-tvg=`, comma separated.
- `#EXTINF`: title = after the first comma that follows the last `"` of the line, not trimmed; without such a
  comma the title and all attributes are empty. `tvg-id`, `tvg-name` (used as description, default `m3u stream`),
  `tvg-logo`, `tvg-script`, `group-title`, `group-prefix`. A value is what stands between the next two `"`.
- Bouquet: `WebTV: <group>`; with a prefix `<prefix> <group>`; prefix `none`: `<group>`; no group: `WebTV`.
- Other lines not starting with `#`: the channel, from the first `http://`, `https://`, `rtmp://`, `rtsp://`, `rtp://` or `mmsh://` on;
  lines without one are ignored. Title and group stay for the next address **(quirk)**. An address before the first `#EXTINF` lands in no bouquet.

**Enigma2 `.tv`** (:1739-1851): `#NAME x` group; `#SERVICE <type>:0:<n>:<sid>:<tsid>:<onid>:<pos>:0:0:0:<url>` hex, the url with
`%3a` and everything after it (also a trailing `:name`); known service ids give the EPG id; `#DESCRIPTION[:] text` closes the entry. After
`#DESCRIPTION:` one more character is skipped (:1798). Lines need a newline at the end of the file **(quirk**, :1765).

### 2.6 Maps

| File | Format |
|---|---|
| `CONFIGDIR/providermap.xml` | `<TS id="hex" on="hex" frq="" name="" newname=""/>`: with id and on: that transponder's provider becomes newname (if its name equals name) or name; without: renamed by name, or its spelling (case) set to name; first match wins (src/zapit/getservices.cpp:1376-1444). frq unused |
| `epgmap.xml`, `*.epgmap*` in ZAPITDIR, WEBTVDIR, WEBTVDIR_VAR | `<any channel_id="hex64" new_epg_id="hex64">guide channel</any>`; either or both; later files win (src/zapit/bouquets.cpp:2041-2099) |

## 3. Recordings

`<base>.ts` with `<base>.xml`, `<base>.jpg` or `.png` cover. The other names are found by replacing what follows the
**last dot** (src/driver/movieinfo.cpp:55-63).

### 3.1 `<base>.xml`

Written src/driver/movieinfo.cpp:99-169 as UTF-8, in place with O_TRUNC, not atomic (:627-638; src/driver/record.cpp:187-198): while a
recording runs, on every bookmark, title or play position change. Tag names src/driver/movieinfo.h:38-74.
```
<neutrino commandversion="1"><record command="record">
channelname epgtitle id info1 info2 epgid mode videopid videotype
audiopids{ audio pid= audiotype= selected= name= }  vtxtpid genremajor genreminor seriename length productioncountry
productiondate rating quality parentallockage dateoflastplay
bookmark{ bookmarkstart bookmarkend bookmarklast bookmarkuser bookmarkuserpos= bookmarkusertype= bookmarkusername= }
```
- id, epgid: uint64 decimal. length: minutes. dateoflastplay: epoch seconds. productiondate: year; 51..199 read as 1900+x (src/driver/movieinfo.cpp:229-230).
  genremajor: DVB content byte. rating 0..100 (75 = 7.5), quality 0..3 stars, parentallockage 0, 6, 12, 16, 18, 99 (src/driver/movieinfo.h:81-88, :129-132). videotype 0 MPEG-2, 1 H.264, others as in the HAL. audiotype as in zapit.
- bookmarkstart, bookmarkend, bookmarklast, bookmarkuserpos: seconds from the start; bookmarkusertype: 0 plain, > 0 seconds to jump ahead
  (a break), < 0 jump back (a loop). At most 20 (src/driver/movieinfo.h:77); entries with pos 0 are not written, except the first (src/driver/movieinfo.cpp:153-162).
- Escaped: `<` `>` `&` `"` `'` as named entities, LF as `&#x0a;`, CR as `&#x0d;` (src/zapit/client/zapittools.cpp:73-109); both come back as LF.

The reader is a scanner, not an XML parser (src/driver/movieinfo.cpp:278-456), and accepts what an XML parser refuses:
- At each `<` the tag is recognised by its **beginning** (`<idx>` is `<id>`). Text goes up to the next `<`; numbers by atoi / strtoull.
- `qualitiy` is accepted (:312). `<name>` = channelname (:302). A self-closing `<info1/>` yields `>` and the white space after it **(quirk)**.
- Entities are replaced one kind after the other in the order of src/system/helpers.cpp:1212-1230, `&amp;` before `&lt;`, so
  `&amp;lt;` becomes `<` **(quirk)**; unknown entities stay.
- audio: attributes in any order, looked up in the rest of the *file*, so a missing one takes that of the next element **(quirk**, src/driver/movieinfo.cpp:327-389).
  A name containing `/` is lost (:380-382). A repeated pid is dropped (:390-393).
- bookmarkuser: the order pos, type, name is required (:404-445); a name with `/` is lost (:431-433).
- info2 empty: info1 is copied into it (:451-452).
- Missing file, empty file: no info; the browser shows the file name as title (src/gui/moviebrowser/mb_storage.cpp:227-229). A broken file: whatever was found.
  Unknown tags are ignored **and lost** at the next save.

### 3.2 Files around a recording

| File | Rule |
|---|---|
| `<base>.jpg`, then `.png` | cover (src/driver/movieinfo.cpp:493-502); the API only knows `.jpg` (src/system/recordings.cpp:376) |
| `*_temp.ts`, `*_temp.xml` | timeshift, removed at start (src/driver/record.cpp:1114-1118) |
| `<timeshift base>.keep` | one line, the name (without extension) the timeshift file is to get; carried out after a crash (:1052-1055, :1096-1112) |
| `CONFIGDIR/logos/<channel id hex>.pgm` | mask of a channel's logo: `P5\n# corner C frame WxH\nw h\n255\n` + w*h bytes, > 127 = set, C 0..3, w*h < 2^20; fewer than 30 set pixels = none (src/driver/logo_marks.cpp:44, :268-301). `.part` + rename |
| `/media/record/games` etc. | section 6.4 |

### 3.3 Names

`<recordingdir>[/<channel>]/<template>`; %C channel, %T title, %I info1, %d `YYYYMMDD`, %t `HHMMSS`, missing ones `no_channel`, `no_title`, `no_info`
(src/driver/record.cpp:1249-1294); empty template = `%C_%T_%d_%t`. In %C, %T and %I each of ``/ "%&-<tab>`'~<>!,:;?^$\=*#@|`` and blank becomes `_`, bytes otherwise unchanged (src/zapit/client/zapittools.cpp:139-147). If the name is taken: `_002` … `_999` (src/driver/record.cpp:1219-1228).
A rename keeps `_YYYYMMDD_HHMMSS` at the end (src/system/recordings.cpp:425-438): programs may rely on the last 16 characters.
The browser takes `ts` (lower case) and, if allowed, avi mkv mp4 flv mov mpg mpeg m2ts iso, down to 10 levels (src/gui/moviebrowser/mb_storage.cpp:192-212, :245).

## 4. Programme guide

### 4.1 Store

`epg_dir` (1.1): `index.xml` and one file per service `%04x%04x%04x.xml` = **tsid, onid, sid** (src/eitd/xmlutil.cpp:990). Written with `.tmp` + rename, index last,
files no longer listed are deleted (:948-1017); no fsync.
```
<dvbepgfiles><eventfile name="…"/></dvbepgfiles>
<dvbepg><service original_network_id="hex" transport_stream_id="hex" service_id="hex">
  <event id="hex4" tid="hex2">
    <name lang="deu" string="…"/> <text …/> <extended_text …/>
    <time start_time="epoch" duration="seconds"/>
    <content class="hex2" user="hex2"/>
    <component tag="hex2" type="hex2" stream_content="hex2" text="…"/>
    <parental_rating country="DEU" rating="dec"/>
    <linkage type="hex2" linkage_descriptor="…" transport_stream_id= original_network_id= service_id= (hex)/>
```
Writer src/eitd/SIevents.cpp:675-734, src/eitd/SIevents.hpp:138-140, :216, :316. Reader src/eitd/xmlutil.cpp:295-451: a service with a 0 id is skipped (:315); tid gets bit 0x80 so that what comes
over the air wins (:327); several `content` are allowed, only the first kept in the usual build. `item` and `item_description` are read past.
No index: every `*xml` file of the directory is read (:646-650, :689-690). After loading `CONFIGDIR/epgdone.sh` may run (src/eitd/sectionsd.cpp:2238).

### 4.2 XMLTV

URL or absolute path; `.gz` and `.xz` by extension (src/eitd/xmlutil.cpp:772-792). Used: `programme` channel, start, stop (all needed), `title`, `sub-title`, `desc` (several are joined with
a newline) (:493-572). Time `YYYYMMDDhhmmss [+-]hhmm`, without an offset UTC, without seconds = 0 (:455-466); programmes that are over are skipped (:512-515). Everything
is stored as language `deu` (:547). The channel is matched against `#<epgmap>=` of 2.5 and 2.6 as a **prefix**, not as a whole (:619; **fixed since**: whole id).
Kept copies: `/var/cache/neutrino/<fnv1a-64 of the URL, 16 hex>.<ext>`, only if that directory exists and is writable (src/system/helpers.cpp:2336-2349); ext else `data`. `.new` + rename.

### 4.3 Filters

| File | Format |
|---|---|
| `ZAPITDIR/epgfilter.xml` (src/eitd/xmlutil.cpp:65) | root `is_whitelist="1"`, `except_current_next="1"`; any children `onid tsid serviceID` hex, `blacklist="1"` (:217-236); 0 = any |
| `ZAPITDIR/dvbtimefilter.xml` (:66) | children `onid tsid serviceID` hex whose clock is not trusted; no file: DVB time is used from the start; with one only after a change to a channel that is not listed (:243-272; src/eitd/sectionsd.cpp:1087) |

## 5. Appearance

### 5.1 Locale files

`<name>.locale` in LOCALEDIR_VAR, then LOCALEDIR (src/system/localize.cpp:141, :161-172). UTF-8. `key text`: key up to the first blank, the rest is the text, ending at LF or CR (:204-212). `\n` (two characters)
is a newline (:219-227). No blank: line ignored (:214); unknown keys ignored; **the first of two equal keys wins** (:235-242); missing ones are taken from
english (:268-273). No comments. `language` in 1.1 is `<name>`; the menu shows it with a capital (src/gui/osdlang_setup.cpp:223-252).
`DATADIR/iso-codes/iso-639.tab`: leading `#` lines, then `code2B code2T code1 Name` (src/system/localize.cpp:61-76).

### 5.2 Themes

`<name>.theme` in THEMESDIR and THEMESDIR_VAR, CConfigFile. Every value an int; colours are four keys `X_alpha`, `X_red`, `X_green`, `X_blue`: alpha 0 opaque … 100, colours 0..100 percent
(keys src/gui/themes.cpp:329-440, defaults up to :624). A missing key takes its default, partly **computed from others** (menu_Foot_* from infobar_*: `x*0.4+14`, text `x*0.6`; clock_Digit_* from menu_Content_Text_*; :558-596).
So old themes with fewer keys must go through the same rules. Saved names: `/` and control characters removed, blanks trimmed, `.theme` cut, only dots = refused (:185-218).
glcd themes: `.otheme` in THEMESDIR/oled, keys `glcd_*`, same rules (src/gui/glcdthemes.cpp:54, :240-272).

### 5.3 Logos

Order (src/driver/pictureviewer/pictureviewer.cpp:863-1090): type svg, png, jpg, gif first; within it the name; within that the directory (:1015-1059). Names: channel name as it is (not with `/`),
its *special name*, the lower 48 bits of the id in hex without zeros, the Enigma2 form `1_0_<type>_<sid>_<tsid>_<onid>_<pos>0000_0_0_0` in upper-case hex, once with the service type and once with 1 (:983-1013).
Directories: the display's own (lcd4l_logodir, glcd_logodir), logo_hdd_dir, LOGODIR_VAR, LOGODIR.
Events: `<dir>/events/<special name of the title>`, shortened from the end until one fits (:924-938).
Special name (src/system/helpers.cpp:2805-2837): ASCII lower case; blank + & ! , ; : * ' ? | / \ → `-`; ä ae, ö oe, ü ue, ß ss, ø o; **capital umlauts stay**.
Logos from lists: `/tmp/.logo/<id hex>.<ext>` (:2425-2462).

## 6. Plugins, games, media

### 6.1 Plugin `<name>.cfg`

Directories in order, the first of a name wins: GAMESDIR, `plugin_hdd_dir`, PLUGINDIR_MNT, PLUGINDIR_VAR, PLUGINDIR (src/gui/plugins.cpp:178-184, :153).
**Only the first 20 lines** (:214, :224); `key=value`, value up to a second `=` (:246-247); no comments, CR stays. Unknown keys ignored.

| Key | |
|---|---|
| name, name.\<language\> | the localized one wins regardless of order; none = file name (:257-265, :338-339) |
| desc, desc.\<language\> | likewise |
| type | 0 disabled, 1 game, 2 tool, 3 script, 4 Lua; missing, unknown = disabled (:236, :295-297; src/include/plugin.h:8-12) |
| integration | menu it appears in: 0 its type's list, 1 main, 2 multimedia, 3 settings, 4 service, 5 information, 6 software, 7 power, 8 network; missing, unknown = 0 (src/include/plugin.h:18-26; src/gui/plugins.cpp:904-918) |
| index | sorting; default 100 and up in reading order (:177, :227) |
| key | red green yellow blue, anything else = auto (:922-933) |
| depend | program or file it needs |
| hinticon | icon name, or a file `<plugin dir>/<hinticon>.svg|.png` or `<name>_hint.svg|.png`; svg over png (:341-350) |
| covers, cover, data | cover collection, title to look up, game data file (src/system/game_cover.cpp) |
| shellwindow, terminal, fullscreen, hide | 0/1 |
| menu_return | none, exit, exit_all, else repaint (src/gui/plugins.cpp:319-328) |
| needenigma | 1 = not shown (:330-332) |

What is run: `<name>.sh` for scripts and with terminal or fullscreen, `<name>.lua`, `<name>.so` (:140-145). `needfb` and others in MN's files are not read. Lua plugins get `DIR[…]` and `configfile` (0.2).

### 6.2 Lua and plugin files that live beside ours

`CONFIGDIR/youtube-channels.json`, `youtube-live.json`, `youtube-browser/` (MN/dynamic-recipes/meta-wayland/recipes-neutrino/neutrino-plugin-youtube/files/youtube.lua:125-126), `/var/tuxbox/config/mediathekviewweb.conf`
(one line, the quality), `CONFIGDIR/hbbtv/` = XDG_DATA_HOME of the HbbTV browser with cookies.sqlite (src/gui/hbbtv.cpp:924). Not ours, but they live under our directory: a reset or a backup touches them.

### 6.3 Playlists

- Audio player, `.m3u` (src/gui/audioplayer.cpp:1461-1545): `#EXTINF:<seconds>,<text>`; other `#` lines ignored; `http://`, `icy://`, `scast:://` as streams; everything else a file **relative to the list, even if absolute**, `\` → `/`,
  skipped when it does not open or is no audio type; `.url` files are streams. Lines up to 254 bytes; a longer one ends the list (:1470). An address keeps the last `#EXTINF` name, with its CR. Written :2947-2956:
  `#EXTM3U`, `#EXTINF:<s>,<artist> - <title>`, path relative to the list; in place.
- Internet radio: `CONFIGDIR/radio-stations.xml`, `radio-favorites.xml` (:98-99): any children with `url`, `name`, `logo` (:1258-1363); a url containing `.m3u` or `.pls` is fetched and unfolded.
- `.url`, `.imu`: first line = address (src/driver/netfile.cpp:838-860). `.pls`, `.m3u` from the network: `http://` lines, at most 25.
- Movie player `.m3u`, `.m3u8` (src/gui/movieplayer.cpp:5322-5369): as above with the schemes of 2.5; the last EXTINF text names all following entries **(quirk)**; `\ / : ? " < > |` in names of local entries become blanks; no check that a file exists.
- `/var/etc/.netfile` or `./.netfile`: `debug=1`, `cachesize=`, `retries=`, `logfile=` anywhere in it (src/driver/netfile.cpp:220-262).

### 6.4 Games wall

`GAMESYSTEMDIR/*.cfg` (src/system/games.cpp:73-111): `key=value`, `#` comments, no line limit, `=` allowed in values; name, dir, ext (comma list), run needed, else ignored; names, prefix, covers, unlisted, index 100.
Games directory: `<recordingdir>/games`, else `<parent of recordingdir>/games` (:114-125). `names` = path of a Markdown table: columns 1 id, 2 status, 3 title, 5 year, 6 maker, 7 hardware, 8 remark, fewer than 8 = ignored; hidden with `NW` in the status, or the remark `BIOS only` or `System -…` (:138-178). With such a table a game it does not list, or lists only as hidden, is dropped; `unlisted=1` keeps the ones it does not list (:180-185).
Pictures `<rom>.jpg`, `.png` (:253-259). Cover lists `<games>/.<collection>.<kind>`: one `<title>.png` per line, 30 days (src/system/game_cover.cpp:134-150). The installer has its own state in /run/neutrino-game-installer
(MN/recipes-neutrino/neutrino-plugins-games/files/installer/neutrino-game-installer:2321).

### 6.5 Weather

`CONFIGDIR/weather-favorites.xml`, `DATADIR/neutrino/weather/weather-locations.xml`: `<location country="" city="" latitude="" longitude=""/>`, all four needed (src/gui/weather_setup.cpp:225-251).

### 6.6 Time zones

`/etc/timezone.xml` (from MN, Latin-1): `<zone name="(GMT+01:00) …" zone="Europe/…"/>`; `timezone` in 1.1 is matched with name (src/system/setting_helpers.cpp:620-648). As root: symlink /etc/localtime, `/etc/timezone` (:655-664).

## 7. System

### 7.1 Network

`/etc/network/interfaces` (Debian syntax, other stanzas and comments kept, attributes with a tab; `.tmp` + rename; lib/libnet/network_interfaces.cpp:54-108), `/etc/resolv.conf` (written through a link;
lib/libnet/libnet.cpp:249-266), `/etc/hostname` (:233), `/etc/wpa_supplicant.conf` (adds `ctrl_interface`, sets `update_config=1`, rest kept, 0600; src/system/configure_network_ifupdown.cpp:37-74),
`/etc/systemd/network/50-neutrino-<if>.network` and iwd profiles in /var/lib/iwd (src/system/configure_network_networkd.cpp:44-53), `/etc/chrony/sources.d/neutrino.sources` (`server|pool <name> iburst prefer`; src/eitd/sectionsd.cpp:1743-1752).

### 7.2 Flag files

| File | |
|---|---|
| `/var/etc/.{vsftpd,telnetd,djmount,ushare,xupnpd,dropbear}` | service on; read by init scripts (src/gui/network_service.cpp:40-104) |
| `FLAGDIR/.<name>` | generic switch, empty file (src/system/setting_helpers.cpp:144-155) |
| `FLAGDIR/.lcd-weather`, `.lcd-clock_a` | src/gui/lcd4l_setup.cpp:214-223 |
| `FLAGDIR/.update` | an update is there (src/gui/update_check.cpp:41) |
| `FLAGDIR/.power_standby` | src/neutrino.cpp:3752 |
| `/tmp/.restart_neutrino` (asks), `/tmp/.force_restart_neutrino`, `/tmp/.reboot` | left by packages for the package manager (src/gui/opkg_manager.cpp:854-869) |
| `/tmp/.timer_wakeup` or `/proc/stb/fp/was_timer_wakeup` | woken by a timer (src/neutrino.cpp:3181-3198); the first is removed |
| `/tmp/.standby` | in standby (:6082) |
| `/tmp/vfd.locked`, `/tmp/lcd.locked` | another program owns the display (src/driver/vfd.cpp:178) |

### 7.3 Updates and packages

- `softupdate_url_file`: URLs separated by white space, the check only takes the first (src/gui/update.cpp:384-385). The list behind it: `<url> <version> <md5> <name to the end of the line>` (:412-415).
- `/etc/image-version`, else `/.version`: `key=value`, `version` = `SBBBYYYYMMDDHHMM` or `SYYYYMMYYYYMMDDHHMM`: type digit, release, date, time (:375-381; src/system/flashtool.cpp:519-540; src/include/global.h:32-33).
- `CONFIGDIR/{bad,good}_package_pattern.list`: one pattern per line; `x$` = ends with, `^x` = contains **(quirk**, not "begins with"), else contains; CR stays (src/gui/opkg_manager.cpp:458-531).
- `CONFIGDIR/tobackup.conf`: paths, `#` comments (data/scripts/backup.sh.in). `CONFIGDIR/settingsupdate.conf`: `#:Log=`, `#:LogFile=`, `-` leave out one existing file, `~` delete, `+` or nothing copy; / /dev /proc /sys /mnt /tmp refused; made if missing, then with `Log=` and `LogFile=` without the `#:`, which are read as paths **(quirk)** (src/gui/update_ext.cpp:600-690).
  Backups are tar.gz of absolute paths, old ones start with `config/` and are unpacked in /var/tuxbox (data/scripts/restore.sh.in). A backup of the old program must stay restorable.
- Reset: settings → neutrino.conf unlinked; channels → `ZAPITDIR/*.xml`; everything → `ZAPITDIR/*.conf` (src/system/setting_helpers.cpp:706-737).
- `/tmp/infobar.txt`: text shown in the info bar, by any program (src/gui/infoviewer.h:141). The package check writes and removes its own (src/gui/opkg_manager.cpp:561-592); `/tmp/.has_pkg_updates` = count.

## 8. Interfaces to other programs

### 8.1 Control scripts

CONTROLDIR_VAR/`x` when executable, else CONTROLDIR/`x` (src/system/helpers.cpp:902-909); called with one empty argument, waited for.
deepstandby.off (start, not when woken by a timer), neutrino.start (runs `neutrino.start.d/*`), recording.timer, deepstandby.on, standby.on, standby.off, inactivity.on, recording.start, recording.end, scan.start, scan.stop,
audioplayer.start/.end, pictureviewer.start/.end, movieplayer.start/.end, flash.start (src/neutrino.cpp:3203, :3267, :5180, :5712, :6209, :6278, :6759; src/driver/shutdown_count.cpp:129; src/driver/record.cpp:2409, :2418; src/gui/scan.cpp:307, :374; src/gui/audioplayer.cpp:325, :335; src/gui/pictureviewer.cpp:216, :247; src/gui/movieplayer.cpp:1191, :1292).
`CONFIGDIR/volume.sh up|down`: called for each step; exit 0 = the script did the volume (src/driver/volume.cpp:51, :139-141).

### 8.2 Leaving

Exit code 0 end, 1 power off, 2 reboot, 3 restart; `NEUTRINO_EXIT_CODES=posix` = 0 for all of them, provided the action file could be written (src/neutrino.cpp:5610-5621, :5810). The same as a word `none|poweroff|reboot|restart` in `/tmp/neutrino.exit-action` or `$NEUTRINO_EXIT_ACTION_FILE`
(:5552-5602), removed at start (:3263). MN/recipes-neutrino/neutrino/files/neutrino-start acts on the codes.
`/tmp/.timer`: three lines, seconds to the next wake-up (0 none), LED, brightness (src/neutrino.cpp:5776-5782); also /proc/stb/fp/{rtc,rtc_offset,wakeup_time}.

### 8.3 Runtime directory

`/run/neutrino`, without root `$XDG_RUNTIME_DIR/neutrino`, 0700: `api-url` (`http://127.0.0.1:<port>`) and `api-token`, one line each, 0600, new at each start (src/nhttpd/api/apiserver.cpp:3672-3700). Readers: data/scripts/neutrino-api, NR/src/remote.py:43-49.
Not removed at the end. NR keeps its own `~/.config/neutrino-remote/{host,token,token-<box>}`.

### 8.4 Status files

| File | |
|---|---|
| `/tmp/lcd/*` | one value per file with newline, for lcd4linux; names src/driver/lcd4l.cpp:76-132, texts lose umlauts when `lcd4l_convert` is 1. `layout`, `brightness` and the rest are read by MN/recipes-support/lcd4linux/files/lcd4linux.conf. Logos alternate logo-0.png / logo-1.png (src/driver/lcd4l.cpp:1207) |
| `/tmp/.lcd4linux` | values are there, lcd4linux may start (:134, :688) |
| `/tmp/adzap.data` | id hex, name, seconds, m:ss, seconds left, m:ss; one per line (src/gui/adzap.cpp:225-249) |
| `/tmp/ecm.info` | written by softcams; first line with the CA id as `0x….` (src/gui/streaminfo2.cpp:1350-1359) |
| `/tmp/neutrino.input` | FIFO of the HAL for keys; excluded from clean-up by MN's tmpfiles rule |
| `/tmp/neutrino.launch` | written by MN's Kodi script on webOS, not by us |
| `/tmp/{zapit,sectionsd,timerd,neutrino,luaclient}.sock` | sockets of pzapit, sectionsdcontrol, luaclient and the like (src/zapit/client/msgtypes.h:30, lib/sectionsdclient/sectionsdMsg.h:34, lib/timerdclient/timerdmsg.h:33, src/driver/neutrino_msg_t.h:18, lib/luaclient/luaclient.h:23) |

## 9. Not atomic today

services.xml (copied over, **fixed since**), recording XML, audio.conf, volume.conf, epglanguages.conf, tuxtxt2.conf, hot lists, saved
playlists, settingsupdate.conf. A replacement can write them with 0.4 without touching the format.
