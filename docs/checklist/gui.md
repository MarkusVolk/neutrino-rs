# Checklist: user interface (src/gui)

What the old Neutrino does today, as seen by the viewer. Paths are relative to ~/git/neutrino; line numbers are those of commit af3507d76.
Everything was read from the source, nothing was tried on a device.

- An entry is `**id** sentence, path:line`; each sentence can be tested alone. The text above the entries says how the screen is reached.
- Areas of the ids: LIVE CHAN BOUQ INFO USER AUDIO SUB RADIO PIP HBBTV ADZAP EPG TIMER POWER IDLE STREAM (part 1), PLAY MOVIE MEDIA MUSIC PIC UPNP FILE GAME PLUG ASSIST WIDGET DIALOG (part 2), MENU PERS SET VIDEO SOUND OSD KEYS LOCK NET REC DRIVE DISP MSET SCAN BEDIT WIZ INFO2 UPD (part 3).
- Keys are named as on the remote. "Held" works only with `longkeypress_duration` on (default off).
- Only the generic devices count: PC, Pi 4, Rock Pi 4B+, SF8008, HD60.
- Entries describe today's behaviour, faults included; a fault is not a demand on the new program.
- The settings themselves (default, range, visibility) are in docs/settings.tsv.
- After the parts: special keys and their way in the plan, functions without a way, what was left out.

# Part 1: watching television, EPG, timers

Keys in quotes of settings are the defaults of `loadKeys()` (src/neutrino.cpp:6954); a key called "configurable" can be changed in the key settings.
"Held" exists only when `longkeypress_duration` is on (default off), and then only for keys that are bound as held, for power and for play/pause.

## Live picture (TV, web TV, radio, web radio)
Reached after start, after leaving any menu.

- **GUI-LIVE-01** After start the box shows the last channel; with `power_standby` on, or after a start from deep standby for a timer, it stays in standby instead. `src/neutrino.cpp:3752`
- **GUI-LIVE-02** Up, down, page up, page down and the volume keys repeat while held; left and right repeat only when they are set to volume and the channel has no subchannels; every other key acts once per press. `src/driver/rcinput.cpp:616`
- **GUI-LIVE-03** Up and down (quick zap keys, `key_quickzap_up`, `key_quickzap_down`) switch to the next and previous channel. `src/neutrino.cpp:3864`
- **GUI-LIVE-04** With `zap_cycle` on, quick zap wraps inside the current bouquet; with it off, it goes on into the next or previous bouquet that has channels. `src/gui/channellist.cpp:1600`
- **GUI-LIVE-05** When quick zap hits a channel the tuners cannot receive because of a recording, the list of recently watched channels opens instead of an error. `src/neutrino.cpp:3665`
- **GUI-LIVE-06** Page up and page down also switch the channel. `src/neutrino.cpp:4086`
- **GUI-LIVE-07** Left and right switch to the previous and next subchannel when the channel has some (`key_subchannel_down`, `key_subchannel_up`), and show a small box with its name for about 2 s. `src/neutrino.cpp:3871`
- **GUI-LIVE-08** Without subchannels left and right follow `mode_left_right_key_tv`: open the infobar (also for the default "virtual zap"), change the volume, or zap. `src/neutrino.cpp:3883`
- **GUI-LIVE-09** 0 (`key_lastchannel`) returns to the channel watched before. `src/neutrino.cpp:3899`
- **GUI-LIVE-10** 1-9 open the number entry with that digit. `src/neutrino.cpp:4078`
- **GUI-LIVE-11** Back (`key_zaphistory`) opens the list of recently watched channels. `src/neutrino.cpp:3902`
- **GUI-LIVE-12** The current transponder key (`key_current_transponder`, default none) opens the list of the channels on the same transponder. `src/neutrino.cpp:3902`
- **GUI-LIVE-13** OK opens the channel list or the bouquet list, depending on `bouquetlist_mode`. `src/neutrino.cpp:4203`
- **GUI-LIVE-14** The sat key opens the bouquet list of the satellites from anywhere in live TV. `src/neutrino.cpp:4225`
- **GUI-LIVE-15** The www key opens the list of web channels, or the providers when there are none. `src/neutrino.cpp:4228`
- **GUI-LIVE-16** The favourites key (`key_favorites`) opens the favourite bouquets, or the providers when there are none. `src/neutrino.cpp:4233`
- **GUI-LIVE-17** Menu opens the main menu; with `minimode` on it does nothing. `src/neutrino.cpp:3855`
- **GUI-LIVE-18** Closing the main menu saves the settings. `src/neutrino.cpp:3725`
- **GUI-LIVE-19** Info and help show the infobar. `src/neutrino.cpp:4118`
- **GUI-LIVE-20** The epg key opens the event list of the current channel. `src/neutrino.cpp:4068`
- **GUI-LIVE-21** The request "programme details" (EPG item of a user menu, info pressed twice) opens the EPG view of the current channel. `src/neutrino.cpp:3843`
- **GUI-LIVE-22** Tv and radio switch to that mode on remotes that have both keys; the key of the mode that is already on shows the infobar. On other remotes either key toggles. `src/neutrino.cpp:4032`
- **GUI-LIVE-23** A configurable key (`key_tvradio_mode`) toggles between TV and radio. `src/neutrino.cpp:3868`
- **GUI-LIVE-24** The screenshot key (default games) saves `screenshot_count` pictures. `src/neutrino.cpp:3912`
- **GUI-LIVE-25** In other windows the screenshot key saves one picture that includes the window. `src/neutrino.cpp:4977`
- **GUI-LIVE-26** Timer or program opens the timer list. `src/neutrino.cpp:4136`
- **GUI-LIVE-27** Video, or play without a play menu, or play/pause held, opens the movie browser; not when recording is switched off. `src/neutrino.cpp:4110`
- **GUI-LIVE-28** Record starts a recording of the current channel; nothing happens when recording is switched off. `src/neutrino.cpp:3998`
- **GUI-LIVE-29** Stop opens the recording menu; with no recording running it shows "no recording is running" for 2 s. `src/neutrino.cpp:4098`
- **GUI-LIVE-30** Pause (`key_timeshift`) holds the live picture at once and records on from there; it works in TV and web TV with `timeshift_pause` on. `src/neutrino.cpp:3935`
- **GUI-LIVE-31** When the timeshift cannot be prepared, the held picture runs on again. `src/neutrino.cpp:3944`
- **GUI-LIVE-32** With `timeshift_pause` off the timeshift key starts the timeshift and opens the player. `src/neutrino.cpp:3947`
- **GUI-LIVE-33** Pause, play/pause or play while the picture is held lets it run on; when the buffer does not reach that far, it runs on from the timeshift file. `src/neutrino.cpp:3927`
- **GUI-LIVE-34** Stop or forward while live TV is behind returns to the live moment and shows the infobar. `src/neutrino.cpp:3922`
- **GUI-LIVE-35** Rewind (or `key_timeshift_back`, default previous) jumps one minute back into the running timeshift or recording of the channel, further with each press; not while a PiP is open. `src/neutrino.cpp:3920`
- **GUI-LIVE-36** Rewind without a timeshift or recording of the channel does nothing. `src/neutrino.cpp:4089`
- **GUI-LIVE-37** The keys for next 4:3 mode, picture format and next video mode change the picture directly while their switches (`key_pic_size_active`, `key_pic_mode_active`, `key_format_mode_active`) are on. `src/neutrino.cpp:4958`
- **GUI-LIVE-38** Aux switches to the AV input where the device has one; aux or back returns to TV. `src/neutrino.cpp:4141`
- **GUI-LIVE-39** Tv or radio pressed inside a menu closes all windows. `src/neutrino.cpp:4834`
- **GUI-LIVE-40** On the PC, resizing the window adapts all windows to the new size after a short moment, but not while a menu is open. `src/neutrino.cpp:4501`
- **GUI-LIVE-41** Help held for the long-press time toggles spoken output everywhere, also when long presses are otherwise off. `src/driver/rcinput.cpp:1483`

## Messages while watching
They appear by themselves.

- **GUI-LIVE-42** A channel that shows no picture 10 s after the zap because it is encrypted gives the hint "scrambled channel" for 5 s, when `scrambled_message` is on; web channels never do. `src/neutrino.cpp:4738`
- **GUI-LIVE-43** The automatic timeshift of such an encrypted channel ends. `src/neutrino.cpp:4740`
- **GUI-LIVE-44** When a web channel fails to start, the box returns to the TV or radio channel watched before. `src/neutrino.cpp:4666`
- **GUI-LIVE-45** When a channel cannot be shown, a message names the reason: stream did not start, no active tuner, no tuner for this kind of reception, no source set up, no free tuner, tuning failed. `src/gui/zap_failure_message.cpp:142`
- **GUI-LIVE-46** When the reason is that a tuner is switched off, the message names that tuner. `src/gui/zap_failure_message.cpp:109`
- **GUI-LIVE-47** When no suitable tuner is active, the message is a box in which OK opens the tuner setup and back closes; it closes by itself after `TIMING_STATIC_MESSAGES` or 60 s. `src/gui/infoviewer.cpp:1428`
- **GUI-LIVE-48** While the dish motor turns, a hint counts the seconds. `src/gui/infoviewer.cpp:1462`
- **GUI-LIVE-49** The start of a recording shows the infobar. `src/neutrino.cpp:5032`
- **GUI-LIVE-50** Before a recording, with `recording_zap_on_announce` on, the box zaps to its channel; with `recording_startstop_msg` on it shows a hint. Neither happens in standby or on the AV input. `src/neutrino.cpp:5179`
- **GUI-LIVE-51** A zap timer zaps to its channel, leaves standby and changes between TV and radio when needed; a recording that needs the tuner prevents it. `src/neutrino.cpp:5138`
- **GUI-LIVE-52** Shortly before, the hint "zap in ..." names channel and programme and wakes the box from standby. `src/neutrino.cpp:5166`
- **GUI-LIVE-53** A reminder timer shows its text in a window that back closes; "/" in the text starts a new line. `src/neutrino.cpp:5384`
- **GUI-LIVE-54** A message sent through the web interface appears as hint or window with the timeout it gives; a newer one replaces it; in standby and on the AV input it does not appear. `src/neutrino.cpp:5339`
- **GUI-LIVE-55** A plugin started by a timer or the web interface is ignored while another plugin runs. `src/neutrino.cpp:5477`
- **GUI-LIVE-56** When the channel provider changes the channel data, the infobar shows, and the channel lists are reloaded at the next standby or exit. `src/neutrino.cpp:5491`
- **GUI-LIVE-57** On first start, or when the settings are missing, a hint says so and the setup wizard runs. `src/neutrino.cpp:3549`

## Number entry
Digit in live TV, in the channel list and in the infobar.

- **GUI-CHAN-01** A box shows the digits with "-" for the missing places; the infobar previews the channel with that number. `src/gui/channellist.cpp:1505`
- **GUI-CHAN-02** The box zaps after `TIMING_NUMERICZAP` without a key, or at once with OK. `src/gui/channellist.cpp:1522`
- **GUI-CHAN-03** A digit after the last place starts the number anew. `src/gui/channellist.cpp:1530`
- **GUI-CHAN-04** Up and down change the number by one. `src/gui/channellist.cpp:1539`
- **GUI-CHAN-05** Left deletes the last digit; right does nothing. `src/gui/channellist.cpp:1546`
- **GUI-CHAN-06** Back closes the box without a zap. `src/gui/channellist.cpp:1554`
- **GUI-CHAN-07** Red opens the event list of the entered channel. `src/gui/channellist.cpp:1558`
- **GUI-CHAN-08** An unknown number closes box and infobar and leaves the channel as it is. `src/gui/channellist.cpp:1585`
- **GUI-CHAN-09** 0 as first digit zaps to the last channel at once; when that cannot be received, nothing happens. `src/gui/channellist.cpp:1467`
- **GUI-CHAN-10** With `channellist_numeric_adjust` on, the kind of bouquets shown (favourites, providers ...) changes to the one the number was found in. `src/neutrino.cpp:3697`

## Channel list
OK in live TV; OK on a bouquet.

- **GUI-CHAN-11** The list opens on the current channel and always with the running programmes, whatever was shown last time. `src/neutrino.cpp:4200`
- **GUI-CHAN-12** It closes after `TIMING_CHANLIST` without a key; each key starts the time anew. `src/gui/channellist.cpp:685`
- **GUI-CHAN-13** Up and down move by one, page up and page down by one page, both with wrap-around at the ends. `src/gui/channellist.cpp:859`
- **GUI-CHAN-14** The keys for list start and list end (`key_list_start`, `key_list_end`, default none) jump to the first and last entry. `src/gui/channellist.cpp:853`
- **GUI-CHAN-15** Right and left (`key_bouquet_up`, `key_bouquet_down`) show the next and previous bouquet; empty ones are skipped, and it wraps at the ends. `src/gui/channellist.cpp:867`
- **GUI-CHAN-16** OK zaps and closes the list; a channel that cannot be received during a recording does nothing. `src/gui/channellist.cpp:881`
- **GUI-CHAN-17** Back (`key_channelList_cancel`) closes the list without a zap and restores bouquet, list kind and marked channel. `src/gui/channellist.cpp:744`
- **GUI-CHAN-18** With `channellist_new_zap_mode` on, mute switches the list to a mode in which every move of the marker zaps at once. `src/gui/channellist.cpp:896`
- **GUI-CHAN-19** In that mode back keeps the channel that was zapped to last. `src/gui/channellist.cpp:754`
- **GUI-CHAN-20** A digit closes the list and starts the number entry with it. `src/gui/channellist.cpp:954`
- **GUI-CHAN-21** With `sms_channel` on, digits instead jump to a channel by its first letter, as on a phone; the search wraps at the end. `src/gui/channellist.cpp:918`
- **GUI-CHAN-22** Yellow opens the bouquet list. `src/gui/channellist.cpp:814`
- **GUI-CHAN-23** Red or epg opens the event list of the marked channel; closing it returns to the channel list. `src/gui/channellist.cpp:797`
- **GUI-CHAN-24** Info or help opens the EPG view of the programme shown for the marked channel. `src/gui/channellist.cpp:1035`
- **GUI-CHAN-25** Blue changes the programme shown for all channels in turn: now, next, prime time, now. `src/gui/channellist.cpp:968`
- **GUI-CHAN-26** Prime time is 20:00 of today, after 20:30 that of tomorrow; the side panel shows the description then. `src/gui/channellist.cpp:197`
- **GUI-CHAN-27** Green changes the order in turn: by name, frequency, satellite, number; the order stays for the next time. `src/gui/channellist.cpp:990`
- **GUI-CHAN-28** In the favourites, with `channellist_additional` on, green changes the side panel between event list and description. `src/gui/channellist.cpp:999`
- **GUI-CHAN-29** Record starts a recording of the marked channel, when it can be received, and closes the list. `src/gui/channellist.cpp:765`
- **GUI-CHAN-30** Stop asks whether to end the recording of the marked channel. `src/gui/channellist.cpp:777`
- **GUI-CHAN-31** Play, play/pause or the PiP key shows the marked channel as PiP; on the channel already shown there it closes the PiP. `src/gui/channellist.cpp:1017`
- **GUI-CHAN-32** The sat, www and favourites keys show the satellites, the web channels and the favourites. `src/gui/channellist.cpp:823`
- **GUI-CHAN-33** When the channels are reloaded, the list closes. `src/gui/channellist.cpp:1050`
- **GUI-CHAN-34** An empty list shows no entries; the keys for a channel do nothing, changing the bouquet, menu and back act. `src/gui/channellist.cpp:867`
- **GUI-CHAN-35** A row shows number, progress bar (or start time for next and prime time), channel name and programme. `src/gui/channellist.cpp:2137`
- **GUI-CHAN-36** Symbols in the row mark recording, PiP, web stream, encrypted, locked and, with `channellist_show_res_icon`, the picture resolution. `src/gui/channellist.cpp:2160`
- **GUI-CHAN-37** During a recording the channels that cannot be received are grey. `src/gui/channellist.cpp:2616`
- **GUI-CHAN-38** With `channellist_additional` on, the list has a side panel with event list or description, or with a small live picture. `src/gui/channellist.cpp:546`
- **GUI-CHAN-39** The box below shows, by `channellist_foot`, frequency and satellite (or the address of a web channel), or the next programme. `src/gui/channellist.cpp:1833`
- **GUI-CHAN-40** The title shows a lock for a locked bouquet, a symbol in edit mode, and "next" or "prime time" when these are shown. `src/gui/channellist.cpp:2453`
- **GUI-CHAN-41** A zap from the list while a file plays shows the hint to stop the playback first; while the timeshift plays, it ends that and zaps. `src/gui/channellist.cpp:1345`
- **GUI-CHAN-42** Choosing the running channel closes the list and does not start the channel again. `src/gui/channellist.cpp:1361`

## Channel list, context menu
Menu in the channel list; not with `minimode`.

- **GUI-CHAN-43** Items in order: edit bouquet (red; not in automatic "other" bouquets), add to bouquet (green), add to favourites (yellow), reset the "new" mark (0; only on a new channel), reset all "new" marks (1; only in the bouquet of new channels), clear history (2; only with more than one channel in it), settings (3). `src/gui/channellist.cpp:364`
- **GUI-CHAN-44** The item used last is marked when the menu opens again. `src/gui/channellist.cpp:391`
- **GUI-CHAN-45** After "add to bouquet" and "add to favourites" the marker moves to the next channel. `src/gui/channellist.cpp:840`
- **GUI-CHAN-46** "Clear history" empties the list of recently watched channels and closes the channel list. `src/gui/channellist.cpp:491`
- **GUI-CHAN-47** "Edit" asks for the PIN when the parental lock asks at locked channels and either the bouquet editor is protected by PIN or a channel here is locked and was not unlocked recently. `src/gui/channellist.cpp:400`
- **GUI-CHAN-48** Editing a web bouquet makes a copy of the same name in the favourites and edits that. `src/gui/channellist.cpp:424`

## Channel list, edit mode
"Edit" in the context menu.

- **GUI-CHAN-49** Red deletes the marked channel after a question. `src/gui/channellist.cpp:798`
- **GUI-CHAN-50** Yellow picks the channel up, up and down move it, OK puts it down, back returns it to its place. `src/gui/channellist.cpp:815`
- **GUI-CHAN-51** Blue renames the channel; an empty name brings the original name back. `src/gui/channellist.cpp:964`
- **GUI-CHAN-52** Green adds a channel. `src/gui/channellist.cpp:986`
- **GUI-CHAN-53** Stop locks or unlocks the channel and moves to the next. `src/gui/channellist.cpp:1008`
- **GUI-CHAN-54** Forward moves the channel to another bouquet. `src/gui/channellist.cpp:1012`
- **GUI-CHAN-55** OK zaps to the channel and the list stays open. `src/gui/channellist.cpp:885`
- **GUI-CHAN-56** Back leaves the edit mode; the changes are saved then. `src/gui/channellist.cpp:2984`
- **GUI-CHAN-57** Leaving the list after changes shows a hint while bouquets and channels are saved and reloaded. `src/neutrino.cpp:4261`

## Recently watched channels, channels of the transponder
Back in live TV; the current transponder key.

- **GUI-CHAN-58** The recently watched channels start with the last one; OK zaps. `src/gui/channellist.cpp:1398`
- **GUI-CHAN-59** Digits 0-9 zap to the entry with that place in the list. `src/gui/channellist.cpp:914`
- **GUI-CHAN-60** With one channel or none in the history, the hint "history empty" shows. `src/gui/channellist.cpp:1416`
- **GUI-CHAN-61** The transponder list is headed "recordable channels" while a recording runs. `src/gui/channellist.cpp:1424`

## Locked channels
Zap to a locked channel or into a locked bouquet.

- **GUI-CHAN-62** By `parentallock_prompt` the PIN is asked never, when the programme signals an age limit, or for every locked channel. `src/gui/channellist.cpp:1144`
- **GUI-CHAN-63** After the right PIN the channel stays unlocked for `parentallock_zaptime` minutes, for a locked bouquet all its channels. `src/gui/channellist.cpp:1200`
- **GUI-CHAN-64** After a wrong PIN or back the picture stays dark, and the next zap to the channel asks again. `src/gui/channellist.cpp:1213`
- **GUI-CHAN-65** A locked channel asks for the PIN for the PiP, too. `src/gui/channellist.cpp:1176`

## Virtual zap
Left or right in the infobar, when `mode_left_right_key_tv` is "virtual zap".

- **GUI-CHAN-66** Left and right show other channels in the infobar while the picture stays; their number has another colour. `src/gui/channellist.cpp:1676`
- **GUI-CHAN-67** Up and down show the previous and next programme of the shown channel. `src/gui/channellist.cpp:1684`
- **GUI-CHAN-68** OK zaps to the shown channel; back, or 15 s without a key (fixed), returns to the running one. `src/gui/channellist.cpp:1669`
- **GUI-CHAN-69** Red opens the event list of the shown channel. `src/gui/channellist.cpp:1693`

## Bouquet list
Yellow in the channel list; OK in live TV with `bouquetlist_mode` set to it.

- **GUI-BOUQ-01** It opens on the current bouquet and closes after `TIMING_CHANLIST` without a key. `src/gui/bouquetlist.cpp:502`
- **GUI-BOUQ-02** Up, down, page up and page down move with wrap-around. `src/gui/bouquetlist.cpp:611`
- **GUI-BOUQ-03** Right and left change the kind of list in turn: favourites, providers, satellites, all channels, web; it wraps. `src/gui/bouquetlist.cpp:617`
- **GUI-BOUQ-04** Red shows the favourites, green the providers, yellow or sat the satellites, blue all channels, www the web channels. `src/gui/bouquetlist.cpp:539`
- **GUI-BOUQ-05** The favourites key closes the list when it shows the favourites already. `src/gui/bouquetlist.cpp:528`
- **GUI-BOUQ-06** OK opens the channel list of the bouquet. `src/gui/bouquetlist.cpp:632`
- **GUI-BOUQ-07** Digits jump to the bouquet with that number; 0, or a number beyond the last, returns to the one marked at first. `src/gui/bouquetlist.cpp:640`
- **GUI-BOUQ-08** The keys for list start and end jump to the first and last bouquet. `src/gui/bouquetlist.cpp:601`
- **GUI-BOUQ-09** Bouquets without channels are grey. `src/gui/bouquetlist.cpp:768`
- **GUI-BOUQ-10** Symbols mark bouquets whose EPG is scanned and those with encrypted channels. `src/gui/bouquetlist.cpp:784`
- **GUI-BOUQ-11** Opened to choose a bouquet for a channel, the list has no colour buttons, and the colour keys and menu do nothing. `src/gui/bouquetlist.cpp:842`

## Bouquet list, context menu
Menu in the bouquet list; not on an empty list, not with `minimode`.

- **GUI-BOUQ-12** For a provider: copy to the favourites (blue), EPG scan on or off (only when the scan covers selected bouquets). `src/gui/bouquetlist.cpp:290`
- **GUI-BOUQ-13** For a favourite or a satellite: delete (red) with a question that answers no by default, and the same EPG switch. `src/gui/bouquetlist.cpp:347`
- **GUI-BOUQ-14** Deleting a satellite entry deletes all its channels. `src/gui/bouquetlist.cpp:402`

## Infobar
Info, help, a zap, a programme change.

- **GUI-INFO-01** It hides after its own time for TV, radio, audio files and video files (`handling_infobar`); 0 means it does not come by itself. `src/gui/infoviewer.cpp:912`
- **GUI-INFO-02** The keys info and help show it even when its time is 0. `src/neutrino.cpp:4121`
- **GUI-INFO-03** OK or back hides it at once. `src/gui/infoviewer.cpp:1137`
- **GUI-INFO-04** Info or help while it shows opens the EPG view. `src/gui/infoviewer.cpp:1130`
- **GUI-INFO-05** Up, down, 0 and the other zap keys act through the infobar; the bar stays up and changes to the new channel, except during a recording or with radiotext. `src/gui/infoviewer.cpp:1196`
- **GUI-INFO-06** Any other key hides it and does what it does in live TV. `src/gui/infoviewer.cpp:1216`
- **GUI-INFO-07** It shows channel number, name or logo, and the running and next programme with time and remaining minutes. `src/gui/infoviewer.cpp:2027`
- **GUI-INFO-08** A programme that runs over its end shows its length and "+n" minutes. `src/gui/infoviewer.cpp:2042`
- **GUI-INFO-09** Without EPG it says whether EPG is awaited, not loaded, or the clock is not set. `src/gui/infoviewer.cpp:502`
- **GUI-INFO-10** A web channel shows the title its stream sends, and its stream data. `src/gui/infoviewer.cpp:1049`
- **GUI-INFO-11** The satellite or provider name shows when the setting for it is on. `src/gui/infoviewer.cpp:639`
- **GUI-INFO-12** Clock, signal quality, radiotext and resolution refresh every second. `src/gui/infoviewer.cpp:1165`
- **GUI-INFO-13** A red symbol blinks while a recording runs. `src/gui/infoviewer.cpp:320`
- **GUI-INFO-14** With `infobar_show` on, it appears when a new programme starts. `src/gui/infoviewer.cpp:2384`
- **GUI-INFO-15** The content of /tmp/infobar.txt, if there is such a file, shows as an extra line. `src/gui/infoviewer.cpp:2132`
- **GUI-INFO-16** A standby or shutdown hides it. `src/gui/infoviewer.cpp:1190`
- **GUI-INFO-17** The box for subchannels stands in the place set by `infobar_subchan_disp_pos`, or the full infobar shows instead. `src/gui/infoviewer.cpp:1288`
- **GUI-INFO-18** The colour buttons below name the user menu of the key, or its item when the menu has just one; a menu that is hidden for the user has no name. `src/gui/infoviewer_bb.cpp:250`
- **GUI-INFO-19** With an HbbTV application on the channel the red button reads HbbTV. `src/gui/infoviewer_bb.cpp:245`
- **GUI-INFO-20** The colour key set for PiP reads PiP. `src/gui/infoviewer_bb.cpp:308`
- **GUI-INFO-21** Symbols show subtitles, teletext, radiotext (radio), 16:9, encryption, and by setting Dolby (`infobar_show_dd_available`), resolution (`infobar_show_res`) and the tuner (`infobar_show_tuner`, only with several). `src/gui/infoviewer_bb.cpp:541`
- **GUI-INFO-22** With `infobar_show_sysfs_hdd` on, bars show how full the system storage and the hard disk are. `src/gui/infoviewer_bb.cpp:218`

## User menus of the colour keys
Red, green, yellow, blue, play and audio in live TV.

- **GUI-USER-01** Red opens its menu, by default: event list, EPG plus, event info, stream information. `src/neutrino.cpp:408`
- **GUI-USER-02** Green opens the audio selection directly by default. `src/neutrino.cpp:408`
- **GUI-USER-03** Yellow opens its menu, by default subchannels and AdZap, in web TV, web radio and on devices without PiP; elsewhere the PiP key, yellow by default, comes first. `src/neutrino.cpp:3951`
- **GUI-USER-04** Blue opens its menu, by default: add to favourites, teletext, games, scripts, clock, remote lock, hard disk, plugins, resolution of the web channel. `src/neutrino.cpp:408`
- **GUI-USER-05** Play (or play/pause, if that is the only such key) opens the movie browser by default. `src/neutrino.cpp:408`
- **GUI-USER-06** Audio opens the audio selection. `src/neutrino.cpp:4103`
- **GUI-USER-07** A menu with one usable item starts that item without showing the menu. `src/gui/user_menue.cpp:598`
- **GUI-USER-08** A menu that is hidden for the user gives the hint "menu disabled" for 10 s. `src/gui/user_menue.cpp:149`
- **GUI-USER-09** The four colour menus remember the marked item until the next start. `src/gui/user_menue.cpp:188`
- **GUI-USER-10** Items that make no sense now are missing: subchannels without any, web resolution outside web TV, recording items when recording is off. `src/gui/user_menue.cpp:278`
- **GUI-USER-11** Audio selection, movie browser, file playback and timeshift are grey while a file plays. `src/gui/user_menue.cpp:272`
- **GUI-USER-12** The item clock reads "on" or "off", the opposite of the present state. `src/gui/user_menue.cpp:380`
- **GUI-USER-13** The item AdZap shows "off" while AdZap is active. `src/gui/user_menue.cpp:486`
- **GUI-USER-14** The EPG item stands for three: read the EPG now, pause the EPG scan, clear the EPG. `src/gui/user_menue.cpp:251`
- **GUI-USER-15** With the setting for it, a cancel item is at the top. `src/gui/user_menue.cpp:192`
- **GUI-USER-16** Settings are saved after each user menu. `src/gui/user_menue.cpp:606`
- **GUI-USER-17** "Add to favourites" puts the current channel into the favourites, makes that bouquet when there is none, and says whether the channel was added or was there already; it is saved at once. `src/gui/favorites.cpp:73`

## Audio selection
Audio or green in live TV; user menu.

- **GUI-AUDIO-01** It lists the audio tracks with digits 1-9 and marks the running one; OK switches. `src/gui/audio_select.cpp:117`
- **GUI-AUDIO-02** Red changes the analogue mode: stereo, mono left, mono right; green the analogue output where the device has one. `src/gui/audio_select.cpp:131`
- **GUI-AUDIO-03** The subtitles of the channel follow, DVB and teletext; the running one is grey. `src/gui/audio_select.cpp:148`
- **GUI-AUDIO-04** "Stop subtitles" (stop key) is there while subtitles run. `src/gui/audio_select.cpp:188`
- **GUI-AUDIO-05** Each audio track has its own volume adjustment in percent; only that of the running track can be changed. `src/gui/audio_select.cpp:195`
- **GUI-AUDIO-06** A web channel has its own selection of the tracks of the stream. `src/gui/audio_select.cpp:98`

## Volume bar and mute
Volume and mute, almost everywhere.

- **GUI-AUDIO-07** Volume up and down change the volume by `current_volume_step` between 0 and 100 and show the bar. `src/driver/volume.cpp:176`
- **GUI-AUDIO-08** The bar hides after `TIMING_VOLUMEBAR`; back hides it at once; any other key hides it and acts. `src/driver/volume.cpp:197`
- **GUI-AUDIO-09** With left and right set to volume, they go on changing the volume while the bar shows. `src/driver/volume.cpp:133`
- **GUI-AUDIO-10** Volume up ends mute; volume down ends it unless the volume is 0. `src/driver/volume.cpp:161`
- **GUI-AUDIO-11** At volume 0 the mute symbol shows, when `show_mute_icon` is on. `src/driver/volume.cpp:179`
- **GUI-AUDIO-12** With `hdmi_cec_volume` on, the volume keys change the volume of the TV set and no bar shows. `src/driver/volume.cpp:150`
- **GUI-AUDIO-13** In standby the volume keys do nothing. `src/driver/volume.cpp:102`
- **GUI-AUDIO-14** The bar stands in the place set by `volume_pos` and avoids clock, mute symbol and the title of the channel list; `volume_digits` adds the number. `src/gui/volumebar.cpp:129`
- **GUI-AUDIO-15** Mute switches the sound off and on; a symbol shows while it is off. `src/neutrino.cpp:4936`
- **GUI-AUDIO-16** The mute symbol hides in standby and in the screen saver. `src/gui/audiomute.cpp:131`
- **GUI-AUDIO-17** With `hdmi_cec_volume` on, mute acts on the TV set. `src/gui/audiomute.cpp:80`
- **GUI-AUDIO-18** In standby mute switches the front display off and on. `src/neutrino.cpp:4925`
- **GUI-AUDIO-19** After standby the mute state is as before. `src/neutrino.cpp:6327`

## Subchannels
User menu item; left and right in live TV.

- **GUI-SUB-01** The menu lists the subchannels with digits and marks the running one; while a recording needs the tuner only those on the same transponder can be chosen. `src/gui/subchannel_select.cpp:72`
- **GUI-SUB-02** For a channel with staggered starts it lists the start times with "starts in n min" or how much has run. `src/gui/subchannel_select.cpp:88`
- **GUI-SUB-03** The last item (yellow) switches the director mode. `src/gui/subchannel_select.cpp:114`

## Teletext
Text in live TV; blue menu.

- **GUI-SUB-04** Text opens the teletext of the channel; the live picture returns when it is closed. `src/neutrino.cpp:4015`
- **GUI-SUB-05** In web TV and web radio a hint says that there is no teletext. `src/neutrino.cpp:4012`
- **GUI-SUB-06** Subtitles and clock are off while the teletext shows, and return after it. `src/neutrino.cpp:4015`

## Subtitles
Audio selection; by themselves after a zap.

- **GUI-SUB-07** With `auto_subs` on, a zap starts the subtitles in the first language that fits `pref_subs` 1 to 3, DVB before teletext. `src/neutrino.cpp:7195`
- **GUI-SUB-08** Subtitles pause while a window or the infobar is open. `src/neutrino.cpp:7152`
- **GUI-SUB-09** In web TV the sub key (`mpkey_subtitle`) opens the choice of subtitles; in normal TV it does nothing. `src/neutrino.cpp:4002`

## Radio
Radio key; main menu.

- **GUI-RADIO-01** Radio shows a background picture and starts the last radio channel, or the first one when there is none. `src/neutrino.cpp:6405`
- **GUI-RADIO-02** The change to radio ends a timeshift. `src/neutrino.cpp:6363`
- **GUI-RADIO-03** The channel lists of radio have their own list kind (`channel_mode_radio`). `src/neutrino.cpp:6377`
- **GUI-RADIO-04** The infobar of radio has its own time. `src/gui/infoviewer.cpp:912`

## Radiotext window
By itself in radio with `radiotext_enable` on.

- **GUI-RADIO-05** A window shows the text the station sends, titled with the kind of programme. `src/gui/radiotext_window.cpp:164`
- **GUI-RADIO-06** It shows together with the infobar and hides with it. `src/gui/radiotext_window.cpp:113`
- **GUI-RADIO-07** A zap empties it. `src/gui/radiotext_window.cpp:137`
- **GUI-RADIO-08** The clock hides while the window shows. `src/gui/radiotext_window.cpp:361`
- **GUI-RADIO-09** In the screen saver, with `screensaver_mode_text` on, it shows at changing places. `src/gui/screensaver.cpp:494`
- **GUI-RADIO-10** No window shows while a recording runs. `src/gui/infoviewer.cpp:771`

## Picture in picture
Yellow (`key_pip_close`) in live TV; play in the channel list.

- **GUI-PIP-01** The PiP key opens the current channel as small picture; pressed again, it closes it. It does nothing in web TV and web radio. `src/neutrino.cpp:3951`
- **GUI-PIP-02** The swap key (`key_pip_swap`, default next) exchanges live picture and PiP, when they show different channels. `src/neutrino.cpp:3985`
- **GUI-PIP-03** Two keys (default none) move the PiP clockwise and anticlockwise through the corners; the corner is kept. `src/neutrino.cpp:3994`
- **GUI-PIP-04** The setup key (default none) opens the adjustment of place and size. `src/neutrino.cpp:3981`
- **GUI-PIP-05** Web channels cannot be a PiP. `src/neutrino.cpp:7289`
- **GUI-PIP-06** When the PiP cannot start, a message says so. `src/neutrino.cpp:7300`
- **GUI-PIP-07** Place and size are kept separately for TV and radio. `src/neutrino.cpp:6359`
- **GUI-PIP-08** Standby closes the PiP. `src/neutrino.cpp:6111`
- **GUI-PIP-09** The screen saver closes the PiP and opens it again afterwards. `src/gui/screensaver.cpp:151`
- **GUI-PIP-10** HbbTV closes the PiP; it does not come back. `src/gui/hbbtv.cpp:1046`
- **GUI-PIP-11** On devices with an AV input a key (default none) shows that input as PiP. `src/neutrino.cpp:3966`

## Adjusting the PiP
PiP setup key; settings menu.

- **GUI-PIP-12** Up, down, left and right move the picture by 5 pixels; it stops at the edge of the screen. `src/gui/pipsetup.cpp:191`
- **GUI-PIP-13** Volume up and down change its size by 5 % of the screen; the smallest width is an eighth of the screen, and it does not grow over the edge. `src/gui/pipsetup.cpp:203`
- **GUI-PIP-14** Mute restores place and size from the start of the adjustment and stays there. `src/gui/pipsetup.cpp:182`
- **GUI-PIP-15** Back restores them and closes; OK, the setup key or `TIMING_MENU` without a key keep the changes and close. `src/gui/pipsetup.cpp:177`
- **GUI-PIP-16** The rotate keys move it to the next corner. `src/gui/pipsetup.cpp:210`
- **GUI-PIP-17** A box shows x, y, width, height and corner in numbers. `src/gui/pipsetup.cpp:256`

## HbbTV application
Red in live TV on a channel that has one.

- **GUI-HBBTV-01** Red starts the application the channel wants to start by itself, when `hbbtv_red_key` is on; without one red opens its user menu. `src/neutrino.cpp:4006`
- **GUI-HBBTV-02** The application gets the red key as its first key, so its start page opens. `src/gui/hbbtv.cpp:203`
- **GUI-HBBTV-03** Applications start only in TV mode, not in radio, web TV or while a file plays. `src/gui/hbbtv.cpp:158`
- **GUI-HBBTV-04** The start ends the automatic timeshift; live TV runs on behind the application. `src/gui/hbbtv.cpp:1043`
- **GUI-HBBTV-05** Arrows, OK, back, the colour keys, digits, play, pause, stop, forward, rewind, next, previous, info and text go to the application. `src/hbbtv/browser.c:68`
- **GUI-HBBTV-06** Volume and mute change the sound of the box, without a volume bar. `src/hbbtv/browser.c:298`
- **GUI-HBBTV-07** Home and power end the application at any time, exit does on its first page. Power does not lead to standby then. `src/hbbtv/browser.c:320`
- **GUI-HBBTV-08** After the application has gone to another page, exit goes one page back; at its start it ends the application. `src/hbbtv/browser.c:313`
- **GUI-HBBTV-09** Exit held always ends the application. `src/hbbtv/browser.c:312`
- **GUI-HBBTV-10** A page opened by a plugin starts in every mode; exit is its back key. `src/hbbtv/browser.c:94`
- **GUI-HBBTV-11** A video of the application plays in the player of the box; pause and jumps act on it, and live TV returns when it ends. `src/gui/hbbtv.cpp:849`
- **GUI-HBBTV-12** A standby, shutdown, or a change of channel or mode, for example by a timer, ends the application. `src/gui/hbbtv.cpp:1147`
- **GUI-HBBTV-13** A protected video with Widevine switched off does not play; after the application a message says where to switch it on. `src/gui/hbbtv.cpp:1218`
- **GUI-HBBTV-14** Logins and consents stay after a restart and an update. `src/gui/hbbtv.cpp:924`
- **GUI-HBBTV-15** Pages open in the language of the menus, else English. `src/gui/hbbtv.cpp:939`
- **GUI-HBBTV-16** Keys in the application count as activity for the sleep timer after inactivity. `src/gui/hbbtv.cpp:616`

## AdZap
User menu item (yellow by default); yellow in the EPG view.

- **GUI-ADZAP-01** It remembers the current channel; after the set time the box returns to it from another channel. `src/gui/adzap.cpp:211`
- **GUI-ADZAP-02** 15 s before, a hint names the channel it will return to; no hint shows when that channel is on already. `src/gui/adzap.cpp:199`
- **GUI-ADZAP-03** The menu item, while AdZap is active, ends it and shows "timer was cancelled" for 1 s. `src/gui/adzap.cpp:292`
- **GUI-ADZAP-04** Menu items in order: write status data, zap at the start, 1 to 9 minutes (digits 1-9), 10 to 120 minutes (0). `src/gui/adzap.cpp:343`
- **GUI-ADZAP-05** Choosing the minutes that are marked already starts AdZap once with them; other minutes are only marked. `src/gui/adzap.cpp:256`
- **GUI-ADZAP-06** Green starts it once. `src/gui/adzap.cpp:339`
- **GUI-ADZAP-07** Blue starts it lasting: until the end of the present programme, each time somebody leaves the channel, the time starts anew. `src/gui/adzap.cpp:277`
- **GUI-ADZAP-08** The blue button is there only when the channel has EPG; the lasting mode ends with the programme. `src/gui/adzap.cpp:334`
- **GUI-ADZAP-09** "Zap at the start" goes at once to the last channel or to the start channel (`adzap_zapOnActivation`). `src/gui/adzap.cpp:394`
- **GUI-ADZAP-10** In the lasting mode a return to the channel by hand stops the count. `src/gui/adzap.cpp:159`
- **GUI-ADZAP-11** The minutes are kept for the next time (`adzap_zapBackPeriod`, default 3). `src/neutrino.cpp:1323`

## Event list
Epg in live TV; red menu; red in the channel list.

- **GUI-EPG-01** It opens on the running programme. `src/gui/eventlist.cpp:243`
- **GUI-EPG-02** A channel without EPG shows one row "no events". `src/gui/eventlist.cpp:252`
- **GUI-EPG-03** It closes after `TIMING_EPG` without a key. `src/gui/eventlist.cpp:396`
- **GUI-EPG-04** Up, down, page up and page down move with wrap-around. `src/gui/eventlist.cpp:436`
- **GUI-EPG-05** Left and right (also rewind and forward) show the previous and next channel of the bouquet, with wrap-around; their names stand in the bar below. `src/gui/eventlist.cpp:596`
- **GUI-EPG-06** OK, info or help opens the EPG view of the programme. `src/gui/eventlist.cpp:635`
- **GUI-EPG-07** The sort key (default blue, `key_channelList_sort`) changes between order by time and by title; not in the list of repeats. `src/gui/eventlist.cpp:442`
- **GUI-EPG-08** The record key (default red, `key_channelList_addrecord`) sets a recording timer and shows the red symbol in the row; on a programme with one it removes the timer. `src/gui/eventlist.cpp:491`
- **GUI-EPG-09** The record key does nothing with `minimode` on or recording off. `src/gui/eventlist.cpp:485`
- **GUI-EPG-10** With `recording_choose_direct_rec_dir` set, the folder for the recording is asked first; back sets no timer. `src/gui/eventlist.cpp:500`
- **GUI-EPG-11** With `recording_already_found_check` on, a programme that is recorded already gives a question first. `src/gui/eventlist.cpp:522`
- **GUI-EPG-12** The reminder key (default yellow, `key_channelList_addremind`) sets a zap timer `zapto_pre_time` minutes before the start, or removes it. `src/gui/eventlist.cpp:554`
- **GUI-EPG-13** 0, timer or program opens the timer list. `src/gui/eventlist.cpp:608`
- **GUI-EPG-14** Epg opens EPG plus when `eventlist_epgplus` is on, else it does nothing. `src/gui/eventlist.cpp:627`
- **GUI-EPG-15** Green opens the search. `src/gui/eventlist.cpp:669`
- **GUI-EPG-16** Back in a search result returns to the list of the channel; there it closes. `src/gui/eventlist.cpp:575`
- **GUI-EPG-17** The sat, www and favourites keys close the list and open the bouquets. `src/gui/eventlist.cpp:677`
- **GUI-EPG-18** A row shows weekday, time, date and length, and "in n min" for what starts within 100 minutes. `src/gui/eventlist.cpp:806`
- **GUI-EPG-19** Symbols mark a zap timer, a recording timer, and in grey a recording timer of another box. `src/gui/eventlist.cpp:823`
- **GUI-EPG-20** A programme that would clash with a timer has a warning symbol. `src/gui/eventlist.cpp:845`
- **GUI-EPG-21** The bar below shows the progress of the running programme. `src/gui/eventlist.cpp:949`
- **GUI-EPG-22** With `eventlist_additional` on, a panel shows the description. `src/gui/eventlist.cpp:858`

## EPG search
Green in the event list.

- **GUI-EPG-23** Items in order: keyword (red), start (green), where to search (1: channel, bouquet, all channels), which channel or bouquet (2; not for all channels), which text (3: title, short text, long text, all), genre (4), age limit (5), history (yellow), length of the history (0-50). `src/gui/eventlist.cpp:1499`
- **GUI-EPG-24** The keyword is the title of the marked programme, until somebody enters another one. `src/gui/eventlist.cpp:1140`
- **GUI-EPG-25** The result is ordered by time and shows the channel in each row; without a hit it shows "not found". `src/gui/eventlist.cpp:1232`
- **GUI-EPG-26** The title of the result list names the keyword. `src/gui/eventlist.cpp:1240`
- **GUI-EPG-27** The history lists former keywords with digits; choosing one puts it into the keyword. `src/gui/eventlist.cpp:1443`
- **GUI-EPG-28** Mute in the history deletes all of it. `src/gui/eventlist.cpp:1421`

## Repeats of a programme when setting a timer
Red in the event list, the EPG view or EPG plus.

- **GUI-EPG-29** By `timer_followscreenings` the timer is set at once (off), a list of repeats on this channel opens when there are some, or it opens always. `src/gui/followscreenings.cpp:170`
- **GUI-EPG-30** The list shows weekday, date and time; the first has red, the others digits. `src/gui/followscreenings.cpp:183`
- **GUI-EPG-31** OK on an entry sets its timer and marks it with the recording symbol; OK again removes it. The list stays open. `src/gui/followscreenings.cpp:96`
- **GUI-EPG-32** Entries that clash with a recording on another transponder have a warning symbol. `src/gui/followscreenings.cpp:154`
- **GUI-EPG-33** A timer that clashes gives a question that lists the other timers; no is the default. `src/gui/timerlist.cpp:2196`
- **GUI-EPG-34** A single timer that was set gives a message. `src/gui/followscreenings.cpp:130`

## EPG view
Info twice in live TV; info in the lists; red menu.

- **GUI-EPG-35** It shows title, texts, age limit, length, audio, genre and the dates of repeats, the time and the progress in the bar below. `src/gui/epgview.cpp:835`
- **GUI-EPG-36** Without EPG a hint says that nothing was found. `src/gui/epgview.cpp:758`
- **GUI-EPG-37** Up and down scroll by a page of text; at the ends nothing happens. `src/gui/epgview.cpp:1047`
- **GUI-EPG-38** Left and right show the previous and next programme of the channel; not when it was opened from the list of repeats. `src/gui/epgview.cpp:1031`
- **GUI-EPG-39** OK, info, back or `TIMING_EPG` without a key close it. `src/gui/epgview.cpp:1414`
- **GUI-EPG-40** Tv and radio close it on remotes that have both keys. `src/gui/epgview.cpp:986`
- **GUI-EPG-41** Red sets a recording timer, with the same questions about folder, former recording, clash and repeats as the event list; not with `minimode` on or recording off. `src/gui/epgview.cpp:1087`
- **GUI-EPG-42** Yellow sets a zap timer for a programme to come and says so. `src/gui/epgview.cpp:1342`
- **GUI-EPG-43** On the running programme yellow starts AdZap instead and closes the view; the button shows the minutes. `src/gui/epgview.cpp:1326`
- **GUI-EPG-44** Page up and page down change these minutes, 1 to 120, on the running programme. `src/gui/epgview.cpp:1065`
- **GUI-EPG-45** Green shows the film data from OMDb or TMDb in place of the text, and the text again; with both on, a question asks which. `src/gui/epgview.cpp:1199`
- **GUI-EPG-46** Without a hit there a message says so. Green does nothing when both services are off. `src/gui/epgview.cpp:1237`
- **GUI-EPG-47** While film data shows, the cover key (`mbkey_cover`, default favourites) saves the poster as cover of the programme. `src/gui/epgview.cpp:1431`
- **GUI-EPG-48** Blue opens the list of repeats when there are some. `src/gui/epgview.cpp:1357`
- **GUI-EPG-49** Help changes between normal and large text; this is kept (`bigFonts`). `src/gui/epgview.cpp:1388`
- **GUI-EPG-50** When the programme changes while the view of the running one is open, it changes to the new one. `src/gui/epgview.cpp:1024`

## EPG plus
Red menu; epg in the event list with `eventlist_epgplus`.

- **GUI-EPG-51** It shows the channels of the bouquet with their programmes side by side on a time line of 2 hours, from the last full quarter of an hour. `src/gui/epgplus.cpp:924`
- **GUI-EPG-52** Up and down change the channel, with wrap-around. `src/gui/epgplus.cpp:1124`
- **GUI-EPG-53** Left and right move between programmes; past the edge the time line moves by its length, to the left not before the present. `src/gui/epgplus.cpp:1222`
- **GUI-EPG-54** Page up and page down move by a page of channels. `src/gui/epgplus.cpp:991`
- **GUI-EPG-55** OK zaps to the channel; the window stays open. `src/gui/epgplus.cpp:1094`
- **GUI-EPG-56** A digit starts the number entry; the window then shows the bouquet of that channel. `src/gui/epgplus.cpp:1102`
- **GUI-EPG-57** Yellow shows the next bouquet, green the previous one; bouquets without channels are skipped. `src/gui/epgplus.cpp:1030`
- **GUI-EPG-58** Red opens a menu for the programme: record (red; not with `minimode`), refresh (green), schedule a zap (yellow). `src/gui/epgplus.cpp:1175`
- **GUI-EPG-59** Blue opens a menu with the view mode. In the second mode left and right shorten and lengthen the time line instead of moving in it. `src/gui/epgplus.cpp:1191`
- **GUI-EPG-60** The view mode is not kept after closing. `src/gui/epgplus.cpp:890`
- **GUI-EPG-61** Info opens the EPG view of the programme; on a gap it does nothing. `src/gui/epgplus.cpp:1307`
- **GUI-EPG-62** Help changes between normal and large text until the window is closed; the choice is kept until the next start. `src/gui/epgplus.cpp:981`
- **GUI-EPG-63** Epg, back, or `TIMING_CHANLIST` without a key close it; the bouquet zapped to last stays active. `src/gui/epgplus.cpp:967`

## Timer list
Main menu; timer key; user menu; 0 in the event list.

- **GUI-TIMER-01** A row shows start and end, kind, repeat and count, and channel with programme, message, plugin or on/off of standby. `src/gui/timerlist.cpp:1357`
- **GUI-TIMER-02** A running recording has the recording symbol. `src/gui/timerlist.cpp:1389`
- **GUI-TIMER-03** Up, down, page up and page down move with wrap-around. `src/gui/timerlist.cpp:1042`
- **GUI-TIMER-04** OK, right or blue opens the settings of the timer. `src/gui/timerlist.cpp:1084`
- **GUI-TIMER-05** Red deletes the timer without a question; when it is recording now, a question comes first, with no as the default. `src/gui/timerlist.cpp:1123`
- **GUI-TIMER-06** Green makes a new timer. `src/gui/timerlist.cpp:1165`
- **GUI-TIMER-07** Yellow reads the list anew. `src/gui/timerlist.cpp:1179`
- **GUI-TIMER-08** Info or help shows the EPG view of a recording or zap timer; without EPG a hint says so. `src/gui/timerlist.cpp:1191`
- **GUI-TIMER-09** Menu opens the list of other boxes. `src/gui/timerlist.cpp:1175`
- **GUI-TIMER-10** Back, left, timer, program, or `TIMING_MENU` without a key close the list; so does OK when it is empty. `src/gui/timerlist.cpp:1024`
- **GUI-TIMER-11** An empty list has only the buttons new and reload. `src/gui/timerlist.cpp:1595`
- **GUI-TIMER-12** Digits do nothing here. `src/gui/timerlist.cpp:1011`
- **GUI-TIMER-13** With other boxes set up, play moves a recording timer to one of them, or a timer of another box to this one. `src/gui/timerlist.cpp:1099`
- **GUI-TIMER-14** Timers of the other boxes are in the list in another colour with the name of the box. `src/gui/timerlist.cpp:1341`
- **GUI-TIMER-15** A channel the other box does not have gives a message, and the timer stays. `src/gui/timerlist.cpp:865`
- **GUI-TIMER-16** A series timer reads "all episodes"; between two episodes it stays in the list as a waiting entry without a time. `src/gui/timerlist.cpp:1366`
- **GUI-TIMER-17** A waiting entry cannot be edited; OK or red asks whether to delete the series. `src/gui/timerlist.cpp:1079`

## Timer settings
OK in the timer list.

- **GUI-TIMER-18** Items in order: kind (fixed), start, end (only for timers with an end), repeat, weekdays (only for repeat by weekday), number of repeats (not for once); for a recording also folder (green) and audio tracks. `src/gui/timerlist.cpp:1784`
- **GUI-TIMER-19** Audio tracks: default, or a choice of standard, alternative and AC3 that is grey while default is on. `src/gui/timerlist.cpp:1852`
- **GUI-TIMER-20** A recording has the additional repeat "all episodes", which makes a series timer; another choice deletes the series and its other timers. `src/gui/timerlist.cpp:1871`
- **GUI-TIMER-21** After a change a question asks whether to save it; yes is the default, no leaves the timer as it was. `src/gui/timerlist.cpp:1902`

## New timer
Green in the timer list.

- **GUI-TIMER-22** Items in order: save (red), kind, start, end, repeat, weekdays, number of repeats, channel, folder (green), standby on or off, message, plugin. `src/gui/timerlist.cpp:1928`
- **GUI-TIMER-23** Which of the last items can be used depends on the kind: end and folder for a recording, channel for recording and zap, standby, message and plugin for their own kinds. `src/gui/timerlist.cpp:124`
- **GUI-TIMER-24** The kind is recording at first, or zap when recording is off, and recording is then missing in the choice. `src/gui/timerlist.cpp:1914`
- **GUI-TIMER-25** The channel is chosen in steps: TV or radio, bouquet, channel; the choice returns to the timer menu. `src/gui/timerlist.cpp:1983`
- **GUI-TIMER-26** Save does nothing while the channel, message or plugin that the kind needs is missing. `src/gui/timerlist.cpp:615`
- **GUI-TIMER-27** A clash with other timers gives a question; yes sets the timer all the same. `src/gui/timerlist.cpp:651`
- **GUI-TIMER-28** Leaving with back makes no timer. `src/gui/timerlist.cpp:2023`

## Other boxes
Menu in the timer list.

- **GUI-TIMER-29** Red deletes the marked box, green adds one, yellow switches it on or off; OK changes it. `src/gui/timerlist.cpp:1252`
- **GUI-TIMER-30** A box has name, address, port (80 at first), user and password; without a name it gets the address as name, without an address it is not added. `src/gui/timerlist.cpp:350`
- **GUI-TIMER-31** With several boxes, play in the timer list asks which one; boxes that are off or not reachable are grey. `src/gui/timerlist.cpp:816`

## Recording menu
Stop in live TV during a recording; user menu.

- **GUI-LIVE-58** Items in order: record the current channel (red), each running recording with its time (digits, or stop when there is one), stop all (only with several; stop key). `src/driver/record.cpp:2284`
- **GUI-LIVE-59** One running recording is marked at first, with several "stop all". `src/driver/record.cpp:2320`
- **GUI-LIVE-60** OK on a recording ends it without a further question; "stop all" asks. `src/driver/record.cpp:2350`
- **GUI-LIVE-61** Record while the timeshift of the channel runs asks whether the recording begins with what the timeshift has; cancel does nothing. `src/driver/record.cpp:2215`
- **GUI-LIVE-62** Record while the channel is being recorded asks whether to start a second recording. `src/driver/record.cpp:2232`

## Power key and power menu
Power; main menu.

- **GUI-POWER-01** Power opens the power menu, or, when that menu is hidden for the user, puts the box into standby. `src/neutrino.cpp:4846`
- **GUI-POWER-02** With `shutdown_real_rcdelay` on, power held for a second shuts the box down. `src/neutrino.cpp:4853`
- **GUI-POWER-03** In standby power wakes the box; so does OK (`key_standby_off_add`). `src/neutrino.cpp:4850`
- **GUI-POWER-04** Items in order: sleep timer (blue), reboot (yellow; not on the PC), standby (green; not in standby), shut down (red; "quit" on the PC), power plugins, settings (0). `src/gui/poweroff_menu.cpp:115`
- **GUI-POWER-05** Power in this menu does what was used last here. `src/gui/poweroff_menu.cpp:167`
- **GUI-POWER-06** The entry used last has the power symbol and is marked at first; moving to another and leaving with back makes that one the last. `src/gui/poweroff_menu.cpp:187`
- **GUI-POWER-07** With `shutdown_block_while_recording` on, the entry shut down says that recordings are protected. `src/gui/poweroff_menu.cpp:42`
- **GUI-POWER-08** Shut down or restart while a recording runs asks "really?"; no is the default. `src/neutrino.cpp:5627`
- **GUI-POWER-09** Restart is refused while a recording runs. `src/neutrino.cpp:6625`
- **GUI-POWER-10** With `shutdown_block_while_recording` on, a shutdown during or shortly before a recording becomes standby; the box shuts down when no recording is left. `src/neutrino.cpp:5307`
- **GUI-POWER-11** Waking the box by hand cancels that later shutdown. `src/neutrino.cpp:5293`
- **GUI-POWER-12** While a client watches a stream from the box, it does not shut down. `src/neutrino.cpp:5302`
- **GUI-POWER-13** The first key after a timer has woken the box cancels the shutdown that would follow the recording. `src/driver/rcinput.cpp:1434`
- **GUI-POWER-14** A shutdown timer asks 30 s before whether to skip it; without an answer the box shuts down. `src/neutrino.cpp:5297`

## Standby
Power, menus, timer.

- **GUI-POWER-15** Standby switches picture and sound off, ends a timeshift, and saves the settings. `src/neutrino.cpp:6104`
- **GUI-POWER-16** A recording goes on in standby. `src/neutrino.cpp:6157`
- **GUI-POWER-17** The EPG is saved with `epg_save_standby` on, unless a recording runs or it was saved within 15 minutes. `src/neutrino.cpp:5872`
- **GUI-POWER-18** After standby the last channel starts again, with the PIN question when it is locked; when a recording needs the tuner, the box stays on its channel. `src/neutrino.cpp:6306`
- **GUI-POWER-19** A recording in standby starts without waking the picture. `src/neutrino.cpp:5039`
- **GUI-POWER-20** After it the box goes back to the channel from before. `src/neutrino.cpp:4390`

## Sleep timer
Sleep key; power menu; main menu.

- **GUI-POWER-21** Sleep opens the entry of minutes, three digits. `src/neutrino.cpp:4970`
- **GUI-POWER-22** It begins with `sleeptimer_min`, or, when that is 0, with what is left of the running programme. `src/gui/sleeptimer.cpp:72`
- **GUI-POWER-23** 000 ends a running sleep timer; back changes nothing. `src/gui/sleeptimer.cpp:110`
- **GUI-POWER-24** One minute before the end a question asks for 30 s whether to skip it; without an answer the box goes to standby, or shuts down with `shutdown_real` on. `src/neutrino.cpp:5209`
- **GUI-POWER-25** After `shutdown_min` minutes without a key a box counts 60 s; any answer cancels, else the box goes to standby, or shuts down with `shutdown_real` on. `src/neutrino.cpp:5212`
- **GUI-POWER-26** Every key starts that time anew; in standby it does not run. `src/driver/rcinput.cpp:1431`

## Clock
Blue menu; settings.

- **GUI-IDLE-01** The clock shows in a corner while `mode_clock` is on, with seconds by `infoClockSeconds`; it hides while a window or the infobar is open. `src/gui/infoclock.cpp:129`

## Screen saver
By itself in radio.

- **GUI-IDLE-02** In radio it starts after `screensaver_delay` minutes without a key; 0 switches it off. `src/gui/screensaver.cpp:545`
- **GUI-IDLE-03** By `screensaver_mode` it shows a clock, a clock in changing colours, or the pictures of a folder. `src/gui/screensaver.cpp:387`
- **GUI-IDLE-04** Clock or picture change every `screensaver_timeout` seconds; the clock moves to another place. `src/gui/screensaver.cpp:245`
- **GUI-IDLE-05** Pictures come in order, or by chance with `screensaver_random` on; without pictures the clock shows. `src/gui/screensaver.cpp:402`
- **GUI-IDLE-06** The first key only ends it and does nothing else. `src/neutrino.cpp:3814`
- **GUI-IDLE-07** New EPG data does not end it. `src/gui/screensaver.cpp:557`

## Remote lock
Blue menu; web interface.

- **GUI-IDLE-08** The menu item asks first and names the keys that unlock: red, then `key_unlock` (default menu). `src/gui/rc_lock.cpp:77`
- **GUI-IDLE-09** While locked, a key only shows a lock for 2 s. `src/gui/rc_lock.cpp:135`
- **GUI-IDLE-10** Red and then the unlock key within 5 s unlock; a message says so. `src/gui/rc_lock.cpp:110`
- **GUI-IDLE-11** Timers and messages go on while it is locked. `src/gui/rc_lock.cpp:122`
- **GUI-IDLE-12** Locked through the web interface, the question closes after 5 s and the lock is on. `src/gui/rc_lock.cpp:79`

## Stream information
Red menu; main menu, information.

- **GUI-STREAM-01** It shows channel, provider, satellite, frequency, resolution, picture format, frame rate, audio and the ids, and the bit rate as it changes. `src/gui/streaminfo2.cpp:893`
- **GUI-STREAM-02** A curve shows signal, quality and errors with highest and lowest value; for web channels and files only the bit rate. `src/gui/streaminfo2.cpp:637`
- **GUI-STREAM-03** Each colour key changes between data with small picture and the signal alone; the choice is kept for the next opening in the same menu. `src/gui/streaminfo2.cpp:575`
- **GUI-STREAM-04** Info or help changes between audio/video data and encryption systems when both do not fit the screen; else it closes. `src/gui/streaminfo2.cpp:599`
- **GUI-STREAM-05** Any other key closes it; back and menu close the menu below, too. `src/gui/streaminfo2.cpp:583`
- **GUI-STREAM-06** There is no timeout. `src/gui/streaminfo2.cpp:551`
- **GUI-STREAM-07** The screenshot key works without closing it. `src/gui/streaminfo2.cpp:594`

# Part 2: media, plugins, general widgets

## Movie player: opening a file

Reached: Multimedia > Media player > Video files / Audio files, movie browser, UPnP browser, web TV, a plugin, or timeshift.

- **GUI-PLAY-01** "Video files" opens the file browser with the filter for video files, "Audio files" the one with the filter for audio files; several marked files play one after the other. `src/gui/movieplayer.cpp:1210`
- **GUI-PLAY-02** When a file has ended or was stopped, the file browser or movie browser it was started from is shown again; only Back or the timeout there leaves. `src/gui/movieplayer.cpp:1271`
- **GUI-PLAY-03** The folder of the last chosen video becomes the start folder of the next video selection (setting `network_nfs_moviedir`). `src/gui/movieplayer.cpp:1702`
- **GUI-PLAY-04** A chosen playlist file is expanded into its entries, which then play as a list. `src/gui/movieplayer.cpp:1689`
- **GUI-PLAY-05** A chosen ISO image is mounted and its content is played. `src/gui/movieplayer.cpp:1595`
- **GUI-PLAY-06** While a file or stream opens, a box shows its title; Back or stop aborts the opening. `src/gui/movieplayer.cpp:1728`
- **GUI-PLAY-07** While a web TV channel opens, the quick zap keys (default up/down) abort the opening and zap to the next channel. `src/gui/movieplayer.cpp:1746`
- **GUI-PLAY-08** Audio files play in front of a still picture (mp3.jpg). `src/gui/movieplayer.cpp:3176`
- **GUI-PLAY-09** Playback starts at the position chosen before (see "Start position"), else at the beginning. `src/gui/movieplayer.cpp:3273`
- **GUI-PLAY-10** Repeat mode at the start of every playback is the setting `movieplayer_repeat_on` (off, track, all); after a failed opening repeat is switched off. `src/gui/movieplayer.cpp:3225`
- **GUI-PLAY-11** The playback info (infobar or player bar) appears by itself when playback starts. `src/gui/movieplayer.cpp:3596`

## Movie player: playing

Reached: any playback.

- **GUI-PLAY-12** Stop key (default stop, `mpkey.stop`) ends playback; Back ends it as well when no infobar is visible, else Back only hides the infobar. `src/gui/movieplayer.cpp:3794`
- **GUI-PLAY-13** Pause key (default pause, `mpkey.pause`) pauses and pressed again goes on; a single play/pause key pauses while playing and plays otherwise. `src/gui/movieplayer.cpp:3892`
- **GUI-PLAY-14** Play key (default play, `mpkey.play`) returns from pause, rewind, fast forward or slow motion to normal speed. `src/gui/movieplayer.cpp:3864`
- **GUI-PLAY-15** Play pressed while already playing at normal speed opens the playlist window when a list of files plays; the entry chosen there is played. `src/gui/movieplayer.cpp:3867`
- **GUI-PLAY-16** Rewind and forward (default rewind/forward, `mpkey.rewind`, `mpkey.forward`) start at 2x and double with every press up to 64x; the time display is shown meanwhile. `src/gui/movieplayer.cpp:3918`
- **GUI-PLAY-17** Forward while paused plays in slow motion. `src/gui/movieplayer.cpp:3918`
- **GUI-PLAY-18** 1 and 3 jump one minute back and forward, 4 and 6 five minutes, 7 and 9 ten minutes. `src/gui/movieplayer.cpp:3944`
- **GUI-PLAY-19** 2 jumps to the start, 5 to the middle, 8 to one minute before the end. `src/gui/movieplayer.cpp:3956`
- **GUI-PLAY-20** Page up jumps 10 seconds forward, page down 10 seconds back (not in timeshift). `src/gui/movieplayer.cpp:3965`
- **GUI-PLAY-21** Any jump while paused resumes playback. `src/gui/movieplayer.cpp:3307`
- **GUI-PLAY-22** Go-to key (default none, `mpkey.goto`) opens an h:mm:ss input preset with the current position; OK jumps there. `src/gui/movieplayer.cpp:3990`
- **GUI-PLAY-23** Repeat key (default none, `mpkey.next_repeat_mode`) steps through off, track, all and saves the mode; it does nothing in timeshift and web TV. `src/gui/movieplayer.cpp:3852`
- **GUI-PLAY-24** The quick zap keys (default up/down) play the next/previous file of the list; after the last one the first follows only with repeat "all", before the first one nothing happens. `src/gui/movieplayer.cpp:3341`
- **GUI-PLAY-25** Left/right in files that do not use the player bar follow the live TV setting for left/right: show the infobar, zap to the neighbour file, change the volume, or pick another title in the infobar that OK then plays. `src/gui/movieplayer.cpp:3819`
- **GUI-PLAY-26** At the end of a file the next one of the list starts; repeat "track" plays the same again, "all" starts over, otherwise playback ends. `src/gui/movieplayer.cpp:4106`
- **GUI-PLAY-27** Time key (default the timeshift key, `mpkey.time`) steps through: elapsed time, remaining time, progress bar, off. `src/gui/timeosd.cpp:162`
- **GUI-PLAY-28** The time display is not drawn over the screensaver. `src/gui/timeosd.cpp:110`
- **GUI-PLAY-29** Info shows the infobar (for a recording from the movie browser and timeshift the programme details, see player bar) with title and, from the file's own data, artist and album; on Enigma2 remotes tv and radio do the same. `src/gui/movieplayer.cpp:4009`
- **GUI-PLAY-30** Audio key (default green, `mpkey.audio`) opens the audio track menu. `src/gui/movieplayer.cpp:3902`
- **GUI-PLAY-31** Subtitle key (default sub, `mpkey.subtitle`) opens the subtitle menu. `src/gui/movieplayer.cpp:3906`
- **GUI-PLAY-32** Bookmark key (default yellow, `mpkey.bookmark`) opens the titles and chapters menu when the file has any, otherwise the bookmark menu. `src/gui/movieplayer.cpp:3895`
- **GUI-PLAY-33** Cover key (default favorites, `mbkey.cover`) saves the current picture as the film's cover (JPG beside the file, at most 300 pixels wide). `src/gui/movieplayer.cpp:3914`
- **GUI-PLAY-34** Screenshot key (default games) saves the current picture to the screenshot folder with the position in the name. `src/gui/movieplayer.cpp:3916`
- **GUI-PLAY-35** With `auto_cover` on, a cover is made once after 5 minutes (files under 5 minutes: at the half), or at the end; an existing cover is not overwritten. `src/gui/movieplayer.cpp:3784`
- **GUI-PLAY-36** Plugin key (default none, `mpkey.plugin`) starts the plugin set for the movie player. `src/gui/movieplayer.cpp:3792`
- **GUI-PLAY-37** The 4:3 mode key and the picture format key (both default none) act during playback as in live TV. `src/gui/movieplayer.cpp:3858`
- **GUI-PLAY-38** Help shows a box with the player's keys; OK closes it. `src/gui/movieplayer.cpp:4005`
- **GUI-PLAY-39** Menu opens the main menu over the running film. `src/gui/movieplayer.cpp:4070`
- **GUI-PLAY-40** A colour key not used by the player opens the user menu of that colour. `src/gui/movieplayer.cpp:4073`
- **GUI-PLAY-41** In a long pause the screensaver starts; the first key only ends it and shows the infobar, it does nothing else. `src/gui/movieplayer.cpp:3749`
- **GUI-PLAY-42** A zap timer, standby, shutdown or an expired sleep timer ends playback and is then carried out. `src/gui/movieplayer.cpp:4053`
- **GUI-PLAY-43** A recording that starts is announced and begins while the film goes on. `src/gui/movieplayer.cpp:4050`
- **GUI-PLAY-44** The first audio track follows the preferred languages when `auto_lang` is on, and audio description is preferred when that is set; subtitles are switched on by themselves only for web TV. `src/gui/movieplayer.cpp:5256`
- **GUI-PLAY-45** With `movieplayer_display_playtime` on, the box display shows the elapsed time. `src/gui/movieplayer.cpp:3591`
- **GUI-PLAY-46** Ranges a plugin names (advertising) are skipped without a key press. `src/gui/movieplayer.cpp:3643`

## Player bar (recordings and timeshift)

Reached: by itself at the start of a single recording from the movie browser or of timeshift, and with any of its keys.

- **GUI-PLAY-47** The bar shows an icon for play, pause, forward or rewind, the title, the speed ("4x") or the jump being collected ("+3:00"), elapsed time, progress and total time, and a line with key hints. `src/gui/playerbar.cpp:46`
- **GUI-PLAY-48** It hides after the video seconds of the infobar times (`handling_infobar`; 0 = it stays) and always stays while paused. `src/gui/playerbar.cpp:79`
- **GUI-PLAY-49** OK pauses and plays; while a jump is being collected OK carries it out at once; during rewind or forward OK returns to normal speed. `src/gui/movieplayer.cpp:3420`
- **GUI-PLAY-50** Left/right collect a jump: the presses add up to 10 s, 30 s, 1, 3, 5, 10 minutes and then 10 minutes more each; the other direction takes steps back; the jump happens 0.75 s after the last press. `src/gui/playerbar.cpp:123`
- **GUI-PLAY-51** In a recording a jump stops 10 seconds before the end; in timeshift a jump to within 5 seconds of the end returns to live TV. `src/gui/movieplayer.cpp:3432`
- **GUI-PLAY-52** Down opens the audio track menu, up and info show the programme details; in timeshift those of the programme at the moment being watched. `src/gui/movieplayer.cpp:3434`
- **GUI-PLAY-53** Back hides a visible bar; the next Back ends playback. `src/gui/movieplayer.cpp:3403`
- **GUI-PLAY-54** Volume and mute leave the bar on the screen, any other key hides it and does its own job; keys assigned to the player keep their function. `src/gui/movieplayer.cpp:3445`

## Timeshift playback

Reached: timeshift, rewind or pause in live TV.

- **GUI-PLAY-55** Entered with rewind, it starts running backwards at 2x with the time shown; entered with pause, or with `timeshift_pause` on, it starts paused. `src/gui/movieplayer.cpp:3278`
- **GUI-PLAY-56** Rewind/forward and the timeshift jump keys (default previous song/next song) jump 1 minute; pressed again within 2 seconds in the same direction 2, then 7, then 10 minutes each. `src/gui/movieplayer.cpp:3070`
- **GUI-PLAY-57** A jump past the end returns to live TV, a jump before the beginning goes to the beginning. `src/gui/movieplayer.cpp:3812`
- **GUI-PLAY-58** Quick zap keys and page up/down zap to the neighbour channel, which ends the timeshift. `src/gui/movieplayer.cpp:3964`
- **GUI-PLAY-59** Record key (default record) keeps what was shifted as a real recording, unless recording is switched off. `src/gui/movieplayer.cpp:4014`
- **GUI-PLAY-60** Epg opens the programme list of the channel, text the teletext. `src/gui/movieplayer.cpp:4018`
- **GUI-PLAY-61** After Back or stop live TV is on again while the shifting goes on in the background; it ends at the next zap. `src/gui/movieplayer.cpp:3791`
- **GUI-PLAY-62** With `timeshift_deletion` on, the temporary file is deleted when timeshift ends. `src/gui/movieplayer.cpp:4155`

## Playlist window

Reached: play while a list of files plays.

- **GUI-PLAY-63** It lists the files of the running list with the marked one playing; OK plays the marked file, Back keeps the running one, no key for the file browser time (`TIMING_FILEBROWSER`) closes it. `src/gui/filebrowser.cpp:1080`
- **GUI-PLAY-64** Red removes the marked file (the last one stays), green adds files or folders from the file browser, yellow steps to the next sort order, blue shuffles. `src/gui/filebrowser.cpp:1039`

## Audio track menu of the player

Reached: audio key, or down in the player bar.

- **GUI-PLAY-65** It lists the tracks with digits 1, 2 ... as direct keys, then a volume correction (0-999 %) for each track of a recording (only the running one can be changed), "Subtitles" (yellow, greyed out without any) and the analogue output (green); a file without audio tracks opens no menu. `src/gui/movieplayer.cpp:4435`

## Subtitle menu of the player

Reached: subtitle key, or "Subtitles" in the audio track menu.

- **GUI-PLAY-66** It lists the character set (red, only while subtitles are off), the tracks (the running one and unsupported ones greyed out) and "stop subtitles" (stop key). `src/gui/movieplayer.cpp:4967`

## Titles and chapters

Reached: bookmark key in a file with titles or chapters.

- **GUI-PLAY-67** It lists titles and chapters with the current title greyed out; OK jumps there, Back returns to the film; the bookmark menu cannot be opened for such a file. `src/gui/movieplayer.cpp:4895`

## Bookmark menu of the player

Reached: bookmark key in a recording.

- **GUI-MOVIE-01** It lists the last stop position and the bookmarks (OK jumps there), "new bookmark", jump forward (red), jump backward (green), film start (yellow) and film end (blue); outside the movie browser every entry is greyed out. `src/gui/movieplayer.cpp:4717`
- **GUI-MOVIE-02** "Jump forward/backward" sets the first point and shows a hint; the next press of the bookmark key sets the second one; both must be at least 15 seconds apart. `src/gui/movieplayer.cpp:4692`
- **GUI-MOVIE-03** Every bookmark is saved to the film's xml file at once. `src/gui/movieplayer.cpp:4777`
- **GUI-MOVIE-04** During playback a hint appears 5 seconds before a jump mark, then the player jumps by itself. `src/gui/movieplayer.cpp:4628`
- **GUI-MOVIE-05** A hint appears 5 seconds before the film end mark and playback stops at the mark. `src/gui/movieplayer.cpp:4599`
- **GUI-MOVIE-06** 0 cancels the jump that is about to happen and switches jumping off for 10 seconds. `src/gui/movieplayer.cpp:3988`
- **GUI-MOVIE-07** At the end of every playback the stop position and the date are saved to the film. `src/gui/movieplayer.cpp:4576`

## Movie browser: list view

Reached: Multimedia > Movie browser, or the key set for it.

- **GUI-MOVIE-08** At the start the films of the recording folder and all folders in use are listed (ts and, unless "ts only", avi, mkv, mp4, flv, mov, mpg, m2ts, iso); a Blu-ray folder is one entry; hidden files are left out; a progress window shows during the search. `src/gui/moviebrowser/mb_storage.cpp:192`
- **GUI-MOVIE-09** With "remount at start" the network drives are mounted again first. `src/gui/moviebrowser/mb_exec_loop.cpp:80`
- **GUI-MOVIE-10** The list is kept for the next opening; with "reload at start" it is read again unless a film is playing. `src/gui/moviebrowser/mb_exec_loop.cpp:216`
- **GUI-MOVIE-11** A film without an xml file is listed under its file name with "Movieplayer" as channel. `src/gui/moviebrowser/mb_storage.cpp:227`
- **GUI-MOVIE-12** Up/down move by one and wrap; page up/down (keys `key_channelList_pageup`/`_pagedown`) move by a page. `src/gui/moviebrowser/mb_input.cpp:340`
- **GUI-MOVIE-13** Play marks the film and moves one down; marks are lost when the focus goes to the other pane. `src/gui/moviebrowser/mb_input.cpp:348`
- **GUI-MOVIE-14** OK plays the film; with marked films it plays all of them in turn. `src/gui/moviebrowser/mb_exec_loop.cpp:151`
- **GUI-MOVIE-15** A film with a last stop position first asks for the start position. `src/gui/moviebrowser/mb_exec_loop.cpp:167`
- **GUI-MOVIE-16** Left/right move the focus between list and description; there up/down scroll the text by pages (keys `mbkey.toggle_view_ccw`/`_cw`). `src/gui/moviebrowser/mb_input.cpp:160`
- **GUI-MOVIE-17** Red opens the sort menu: last played (red), record date (green), and with digits the other columns shown; dates sort newest first, size, length and rating highest first, texts by the alphabet; the order is saved. `src/gui/moviebrowser/mb_input.cpp:189`
- **GUI-MOVIE-18** Green opens the filter pane instead of the description: genre, short info, folder, series; the first line switches the filter off, OK chooses a value, Back or green closes the pane; the filter stays for the next time. `src/gui/moviebrowser/mb_input.cpp:177`
- **GUI-MOVIE-19** A folder filter whose folder is gone is dropped when the browser opens. `src/gui/moviebrowser/mb_settings.cpp:169`
- **GUI-MOVIE-20** Yellow changes between list and cover wall; the marked film stays marked and the view is remembered. `src/gui/moviebrowser/mb_input.cpp:462`
- **GUI-MOVIE-21** Blue reads the folders again. `src/gui/moviebrowser/mb_input.cpp:184`
- **GUI-MOVIE-22** Mute deletes the marked films or the current one (see "Deleting a film"). `src/gui/moviebrowser/mb_input.cpp:235`
- **GUI-MOVIE-23** Info shows the full programme details of the film. `src/gui/moviebrowser/mb_input.cpp:244`
- **GUI-MOVIE-24** Help shows a box with the keys of the movie browser. `src/gui/moviebrowser/mb_input.cpp:240`
- **GUI-MOVIE-25** Cover key (default favorites) asks to delete an existing cover (default "no"); without a cover it fetches the poster from TMDB when TMDB is on. `src/gui/moviebrowser/mb_input.cpp:113`
- **GUI-MOVIE-26** Keys for "copy one file", "copy several files", "cut" and "truncate" (all default none) start these actions from the list. `src/gui/moviebrowser/mb_input.cpp:91`
- **GUI-MOVIE-27** 1-9 jump to the next film whose title starts with the letter typed as on a phone (setting `sms_movie`), after 0.8 s without a key; the search wraps. `src/gui/moviebrowser/mb_input.cpp:264`
- **GUI-MOVIE-28** A film watched to its end (less the recording's follow-up time, at least 2 minutes) has a "seen" sign, a film watched in part a progress bar, a running recording the record icon. `src/gui/moviebrowser/mb_ui.cpp:656`
- **GUI-MOVIE-29** The header shows the used space of the drive of the marked film and the clock, the footer the sort order and the active filter. `src/gui/moviebrowser/mb_ui.cpp:746`
- **GUI-MOVIE-30** Films rated at or above the set age are hidden while the parental lock of the movie browser is on. `src/gui/moviebrowser/mb_selection.cpp:189`
- **GUI-MOVIE-31** Back closes the movie browser; so does no key for the file browser time (`TIMING_FILEBROWSER`); the settings are saved on leaving. `src/gui/moviebrowser/mb_exec_loop.cpp:182`
- **GUI-MOVIE-32** Standby, shutdown and an expired sleep timer close the movie browser and are then carried out. `src/gui/moviebrowser/mb_exec_loop.cpp:189`

## Movie browser: cover wall

Reached: yellow in the movie browser.

- **GUI-MOVIE-33** Shelves in this order: continue watching (at most 12), newest (at most 12), movies, series, documentaries, one per other genre (largest first), other; empty shelves are left out. `src/gui/moviebrowser/mb_wall.cpp:162`
- **GUI-MOVIE-34** Films of the same title and the episodes of a series share one tile; OK opens it, Back leaves it. `src/gui/moviebrowser/mb_input.cpp:443`
- **GUI-MOVIE-35** A film without a cover shows its title on the tile; a tile with a running recording has the record icon. `src/gui/coverwall.cpp:282`
- **GUI-MOVIE-36** The bottom line shows name, episode, date and minutes of the marked tile. `src/gui/moviebrowser/mb_wall.cpp:231`
- **GUI-MOVIE-37** Red, green and play do nothing on the wall; yellow, blue, mute, info, help and menu work as in the list. `src/gui/moviebrowser/mb_input.cpp:454`
- **GUI-MOVIE-38** Without films the wall shows a text that says so. `src/gui/moviebrowser/mb_wall.cpp:216`

## Start position

Reached: OK on a film that was not watched to its end.

- **GUI-MOVIE-39** Entries: film start, last stop, record start, the user's bookmarks; the later of film start and last stop is marked; Back returns to the browser without playing. `src/gui/moviebrowser/mb_menu.cpp:503`

## Deleting a film

Reached: mute, or "delete" in the movie browser menu.

- **GUI-MOVIE-40** One film asks once with "yes" marked; the cover and the xml file are deleted with it. `src/gui/moviebrowser/mb_delete.cpp:116`
- **GUI-MOVIE-41** Several marked films first ask "delete all" with "no" marked; "no" asks for each film. `src/gui/moviebrowser/mb_delete.cpp:238`
- **GUI-MOVIE-42** A film still being recorded asks separately for 30 seconds with "no" marked; only "yes" stops the recording, removes its timer and deletes it. `src/gui/moviebrowser/mb_delete.cpp:214`

## Movie browser menu

Reached: menu in the movie browser.

- **GUI-MOVIE-43** Entries: film info (red), copy and cut (green), delete (yellow), search for films (blue), settings (1), folders (2); the first three are greyed out without a marked film. `src/gui/moviebrowser/mb_menu.cpp:402`
- **GUI-MOVIE-44** A changed folder list or "ts only" makes the browser read the films again when the menu closes. `src/gui/moviebrowser/mb_menu.cpp:439`

## Film info menu

Reached: movie browser menu > film info.

- **GUI-MOVIE-45** Entries: save (red), save to all (green), online data (yellow), bookmarks (blue), title, series, short info, genre, age, year, country, length, channel, rating (0-10.0), quality (0-3); path, dates and size can only be read; short info over 40 characters cannot be edited. `src/gui/moviebrowser/mb_menu.cpp:188`
- **GUI-MOVIE-46** Changes reach the film's file only with "save". `src/gui/moviebrowser/mb_exec.cpp:168`
- **GUI-MOVIE-47** "Save to all" offers a yes/no for each field and "only where empty" (default yes) ; series, genre, country, rating and quality are then written into all films of the list, while title, short info, age, year and length are offered but not written. `src/gui/moviebrowser/mb_menu.cpp:116`
- **GUI-MOVIE-48** "Series" offers a name to type and the names known so far. `src/gui/moviebrowser/mb_menu.cpp:113`
- **GUI-MOVIE-49** "Bookmarks" offers delete all (red), film start, film end, last stop and five own marks, each with name, position and type. `src/gui/moviebrowser/mb_menu.cpp:97`

## Copy and cut menu

Reached: movie browser menu > copy and cut.

- **GUI-MOVIE-50** Entries: copy to one file (red), copy to several files (green), cut (yellow), truncate (blue); each asks first with "no" marked and reports a failure. `src/gui/moviebrowser/mb_menu.cpp:232`
- **GUI-MOVIE-51** Truncate needs a film end mark and is refused for the film that is playing. `src/gui/moviebrowser/mb_exec.cpp:314`

## Movie browser settings

Reached: movie browser menu > settings, or the settings menu.

- **GUI-MOVIE-52** Entries: load defaults (red, asks whether to keep the folders), view options (green: extra pane, heights 10-80 %, cut long texts, 1-10 columns with content and width), folders (yellow), parental lock (blue), reload at start, remount at start, hide series, create series automatically, ts only. `src/gui/moviebrowser/mb_menu.cpp:368`
- **GUI-MOVIE-53** With the lock active its menu asks for the PIN; the lock is off, on, or off until the next restart, with an age limit. `src/gui/moviebrowser/mb_menu.cpp:417`
- **GUI-MOVIE-54** The folder menu shows for each folder its free space, "offline", "not mounted" or "inactive"; OK wakes an offline server, mounts an unmounted share, and otherwise switches the folder's use on or off. `src/gui/moviebrowser/mb_menu.cpp:686`

## Multimedia menu

Reached: main menu > Multimedia.

- **GUI-MEDIA-01** Entries: audio player (red), internet radio (green), media player (yellow), movie browser (blue), picture viewer, UPnP browser, assistant (only when switched on), then the plugins for this menu. `src/gui/mediaplayer.cpp:164`
- **GUI-MEDIA-02** While a film plays all entries but picture viewer and assistant are greyed out. `src/gui/mediaplayer.cpp:161`
- **GUI-MEDIA-03** The media player submenu has "video files" (red) and "audio files" (green). `src/gui/mediaplayer.cpp:179`
- **GUI-MEDIA-04** Entries can be hidden or put behind the PIN by the personalisation settings; the assistant cannot. `src/gui/mediaplayer.cpp:166`
- **GUI-MEDIA-05** Opening the menu wakes the drives of the recording and video folders. `src/gui/mediaplayer.cpp:135`

## Audio player

Reached: Multimedia > Audio player.

- **GUI-MUSIC-01** Opening it stops live TV and shows a still picture; leaving it stops the music, returns to the channel with its infobar, and keeps the playlist until Neutrino restarts. `src/gui/audioplayer.cpp:463`
- **GUI-MUSIC-02** The list starts empty; with a list, the first title is marked. `src/gui/audioplayer.cpp:267`
- **GUI-MUSIC-03** Up/down move and wrap; left/right move by a page and wrap (while a title was just started they play the previous/next title, see key pages). `src/gui/audioplayer.cpp:544`
- **GUI-MUSIC-04** Page up/down move by a page; page up near the top goes to the last title. `src/gui/audioplayer.cpp:549`
- **GUI-MUSIC-05** OK or play starts the marked title; play while paused goes on. `src/gui/audioplayer.cpp:598`
- **GUI-MUSIC-06** Stop ends the title, pause pauses and goes on. `src/gui/audioplayer.cpp:466`
- **GUI-MUSIC-07** The colour keys have three meanings, shown in the footer; help steps through them, starting a title chooses the second, stopping the first. `src/gui/audioplayer.cpp:825`
- **GUI-MUSIC-08** First key page: red removes the marked title, green (and rewind) adds files, yellow empties the list, blue (and forward) shuffles; the running title moves to the top and goes on. `src/gui/audioplayer.cpp:619`
- **GUI-MUSIC-09** Second key page (a title plays): red stops, green (and rewind) runs backwards, yellow pauses, blue (and forward) runs fast forward, left/right play the previous/next title; pressing the same key again returns to normal speed. `src/gui/audioplayer.cpp:632`
- **GUI-MUSIC-10** Third key page while playing: green jumps back and blue jumps forward by the seconds typed into a box. `src/gui/audioplayer.cpp:669`
- **GUI-MUSIC-11** Third key page while stopped: green saves the list as an m3u file (choose a folder, type a name; an existing file asks before it is overwritten), yellow changes the digit search between number and name. `src/gui/audioplayer.cpp:657`
- **GUI-MUSIC-12** Digits mark the title with that number (the next key, or 10 seconds, ends the input) or, in name mode, the next title that starts with the letter typed as on a phone. `src/gui/audioplayer.cpp:881`
- **GUI-MUSIC-13** 0 marks the running title. `src/gui/audioplayer.cpp:847`
- **GUI-MUSIC-14** Previous song/next song act like left/right. `src/gui/audioplayer.cpp:487`
- **GUI-MUSIC-15** Menu opens the network drives menu (remount, mount, unmount, list of mounts). `src/gui/audioplayer.cpp:929`
- **GUI-MUSIC-16** Added files can be mp3, ogg, wav, flac, aac, cda, playlists (m3u, pls) and xml station lists; more than a few show a progress window; play in the file browser starts the first added title at once. `src/gui/audioplayer.cpp:1423`
- **GUI-MUSIC-17** After the last title playback stops, or starts over with `audioplayer_repeat_on`. `src/gui/audioplayer.cpp:2250`
- **GUI-MUSIC-18** With `audioplayer_follow` the mark follows the running title. `src/gui/audioplayer.cpp:2185`
- **GUI-MUSIC-19** With the playlist display off (`audioplayer_show_playlist`) only the title box shows, adding files starts playback at once and left/right choose the title that OK plays. `src/gui/audioplayer.cpp:495`
- **GUI-MUSIC-20** The title box shows number, artist and title in the order of `audioplayer_display`, cover, bit rate and times. `src/gui/audioplayer.cpp:1946`
- **GUI-MUSIC-21** The screensaver starts after its delay; the first key only ends it; with `audioplayer_cover_as_screensaver` it shows the cover. `src/gui/audioplayer.cpp:436`
- **GUI-MUSIC-22** A recording timer, zap timer, standby, shutdown or sleep timer closes the player and is then carried out. `src/gui/audioplayer.cpp:946`

## Internet radio

Reached: Multimedia > Internet radio.

- **GUI-MUSIC-23** It is the audio player with stations: an empty list is filled with the favourites when it opens, and with `inetradio_autostart` the first station plays at once. `src/gui/audioplayer.cpp:261`
- **GUI-MUSIC-24** Blue (first key page) opens a menu: favourites, local list, Icecast, Shoutcast (greyed out without its key); the choice replaces the list; leaving the menu with Back empties the list as well. `src/gui/audioplayer.cpp:712`
- **GUI-MUSIC-25** The marked entry of that menu is the last choice. `src/gui/audioplayer.cpp:747`
- **GUI-MUSIC-26** The favourites key (first key page) loads the favourites again. `src/gui/audioplayer.cpp:472`
- **GUI-MUSIC-27** Shoutcast opens as folders of genres in the file browser; Back stops the reading of chosen stations. `src/gui/audioplayer.cpp:1584`
- **GUI-MUSIC-28** Record key (default record) starts and stops recording the running station when the streamripper program is installed; stopping the station ends the recording. `src/gui/audioplayer.cpp:855`
- **GUI-MUSIC-29** Fast forward, rewind and the third key page do not exist for a running station; menu does nothing. `src/gui/audioplayer.cpp:835`

## Picture viewer: list

Reached: Multimedia > Picture viewer.

- **GUI-PIC-01** The list shows name, type and date; it is empty at first and is kept until Neutrino restarts; an empty list shows only the green key. `src/gui/pictureviewer.cpp:791`
- **GUI-PIC-02** Up/down move and wrap, left/right move by a page and wrap, OK shows the picture, Back leaves. `src/gui/pictureviewer.cpp:337`
- **GUI-PIC-03** Green adds pictures or whole folders from the file browser (png, bmp, jpg, gif, crw and, where built in, webp, heic, avif, jxl); play there starts the slide show with the first added picture. `src/gui/pictureviewer.cpp:458`
- **GUI-PIC-04** Red removes the marked picture from the list, yellow empties the list; no file is deleted. `src/gui/pictureviewer.cpp:444`
- **GUI-PIC-05** Blue starts the slide show at the marked picture; the time per picture is `picviewer_slide_time`; it wraps at the end. `src/gui/pictureviewer.cpp:521`
- **GUI-PIC-06** 5 changes the sort order between file name and date. `src/gui/pictureviewer.cpp:576`
- **GUI-PIC-07** Mute deletes the file of the marked picture after a question with "no" marked; it works in the picture view too. `src/gui/pictureviewer.cpp:424`
- **GUI-PIC-08** Help shows the keys, menu the network drives menu. `src/gui/pictureviewer.cpp:538`
- **GUI-PIC-09** 0 shows the marked picture unscaled. `src/gui/pictureviewer.cpp:610`
- **GUI-PIC-10** Live TV stops while the viewer is open; mute icon and clock are hidden. `src/gui/pictureviewer.cpp:223`

## Picture viewer: picture

Reached: OK, 0 or blue in the list.

- **GUI-PIC-11** Left/right show the previous/next picture and wrap; Back returns to the list with the shown picture marked. `src/gui/pictureviewer.cpp:352`
- **GUI-PIC-12** 1 makes the picture smaller, 3 larger; 2, 4, 6, 8 move the cut-out up, left, right, down. `src/gui/pictureviewer.cpp:546`
- **GUI-PIC-13** Blue pauses the slide show and goes on with it. `src/gui/pictureviewer.cpp:531`
- **GUI-PIC-14** A recording or zap timer, standby, shutdown or sleep timer closes the viewer. `src/gui/pictureviewer.cpp:677`

## UPnP browser: servers

Reached: Multimedia > UPnP browser.

- **GUI-UPNP-01** A hint shows while the network is searched; without a server a message says so and the browser closes. `src/gui/upnpbrowser.cpp:266`
- **GUI-UPNP-02** The list shows number and name, the box above maker and model of the marked server; up/down, page up/down and the list start/end keys move the mark. `src/gui/upnpbrowser.cpp:565`
- **GUI-UPNP-03** OK or right opens the server, Back leaves; the servers found are kept for the next opening. `src/gui/upnpbrowser.cpp:579`
- **GUI-UPNP-04** Blue searches again. `src/gui/upnpbrowser.cpp:586`

## UPnP browser: contents

Reached: OK on a server.

- **GUI-UPNP-05** Folders and items show with name and duration; the boxes show details, artist, album, cover and the elapsed time of the music. `src/gui/upnpbrowser.cpp:1130`
- **GUI-UPNP-06** OK or right opens a folder or plays the item; left goes one folder up; Back leaves all folders at once to the server list. `src/gui/upnpbrowser.cpp:823`
- **GUI-UPNP-07** Up/down and page up/down wrap at the ends. `src/gui/upnpbrowser.cpp:840`
- **GUI-UPNP-08** Music plays while one goes on browsing; a film opens the movie player and returns to the same place; a picture fills the screen, there left/up and right/down change the picture and OK or Back closes it. `src/gui/upnpbrowser.cpp:886`
- **GUI-UPNP-09** Play plays everything in the marked folder one after the other (pictures for the slide show time each). `src/gui/upnpbrowser.cpp:934`
- **GUI-UPNP-10** Yellow stops the music. `src/gui/upnpbrowser.cpp:944`
- **GUI-UPNP-11** While a folder plays: stop ends it, the keys prev and next change the item. `src/gui/upnpbrowser.cpp:949`
- **GUI-UPNP-12** Red and green are named "next page/previous page" in the footer but do nothing here. `src/gui/upnpbrowser.cpp:988`
- **GUI-UPNP-13** Leaving the browser stops the music and returns to live TV with the infobar; a recording or zap timer, standby, shutdown or sleep timer closes it too. `src/gui/upnpbrowser.cpp:208`

## File browser

Reached: every choice of a file or folder (media, settings, timers, plugins).

- **GUI-FILE-01** The header shows the path; a row shows icon, name and size, a folder its date; `filebrowser_showrights` adds the access rights. `src/gui/filebrowser.cpp:1293`
- **GUI-FILE-02** OK opens a folder or chooses the file; on ".." it goes one folder up; right opens a folder. `src/gui/filebrowser.cpp:844`
- **GUI-FILE-03** When a folder is wanted only folders are listed, OK chooses the marked folder and right opens it. `src/gui/filebrowser.cpp:880`
- **GUI-FILE-04** Left goes one folder up and marks the folder one came from; Back closes without a choice. `src/gui/filebrowser.cpp:694`
- **GUI-FILE-05** Up/down wrap; the page keys (default page up/down) stop at the first or last entry and wrap with the next press. `src/gui/filebrowser.cpp:773`
- **GUI-FILE-06** A folder that cannot be read is replaced by the drives folder (/media, on a PC the user's drives or home). `src/gui/filebrowser.cpp:566`
- **GUI-FILE-07** Red or help steps through the sort orders (saved, for all file browsers). `src/gui/filebrowser.cpp:898`
- **GUI-FILE-08** Blue switches the file type filter off and on. `src/gui/filebrowser.cpp:682`
- **GUI-FILE-09** Yellow marks the entry and moves one down, where several can be chosen; OK then takes all marked ones, folders with everything in them. `src/gui/filebrowser.cpp:741`
- **GUI-FILE-10** Play takes the entry (or all marked ones) at once and the caller starts playing, where several can be chosen. `src/gui/filebrowser.cpp:755`
- **GUI-FILE-11** Mute deletes the marked file or whole folder after a question with "yes" marked; the xml file of a recording goes with it. `src/gui/filebrowser.cpp:815`
- **GUI-FILE-12** Digits jump to the next entry that starts with the letter typed as on a phone; the letter shows in the footer. `src/gui/filebrowser.cpp:908`
- **GUI-FILE-13** No key for the file browser time (`TIMING_FILEBROWSER`) closes it without a choice; standby, shutdown and the sleep timer close it too. `src/gui/filebrowser.cpp:726`
- **GUI-FILE-14** Reading marked folders shows a progress window; Back stops the reading. `src/gui/filebrowser.cpp:1111`
- **GUI-FILE-15** Films that belong to the movie browser (ts with an xml file) are left out in the media player's selection. `src/gui/filebrowser.cpp:331`

## Cover wall (films and games)

Reached: movie browser wall, games.

- **GUI-GAME-01** Two shelves show at a time with title; the marked shelf shows "3/40" when it is wider than the screen. `src/gui/coverwall.cpp:321`
- **GUI-GAME-02** Left/right move in the shelf, up/down between shelves, without wrapping; each shelf keeps its own mark. `src/gui/coverwall.cpp:186`
- **GUI-GAME-03** Page up/down move by one screen width in the shelf. `src/gui/coverwall.cpp:198`

## Games

Reached: main menu > Games.

- **GUI-GAME-04** Shelves by system: recently played (at most 12), one per system (split by hardware where it has several kinds with enough games), programs; games whose data is not installed are left out. `src/gui/gamewall.cpp:118`
- **GUI-GAME-05** OK starts the game; afterwards the wall is back with the game marked and the game is first under "recently played"; a failed start shows an error box. `src/gui/gamewall.cpp:366`
- **GUI-GAME-06** Yellow changes between "by system" and "by title" (one shelf per first letter, "0-9" for the rest); the choice lasts until Neutrino restarts. `src/gui/gamewall.cpp:383`
- **GUI-GAME-07** Green fetches missing covers; the title counts them, the wall fills in as they come, also after leaving; green again stops; with nothing missing a message says so. `src/gui/gamewall.cpp:387`
- **GUI-GAME-08** Info shows title, year, maker, hardware and file. `src/gui/gamewall.cpp:405`
- **GUI-GAME-09** Back closes the wall, no key for the file browser time (`TIMING_FILEBROWSER`) too. `src/gui/gamewall.cpp:364`
- **GUI-GAME-10** Without any game system and game a plain list of the game plugins opens instead. `src/gui/gamewall.cpp:265`
- **GUI-GAME-11** An empty wall shows a text that says so. `src/gui/gamewall.cpp:211`

## Running game or program

Reached: OK on a game, Kodi or another program that takes the whole display.

- **GUI-GAME-12** Live TV stops, the program gets display and remote control; at its end the same channel is on again. `src/gui/plugins.cpp:601`
- **GUI-GAME-13** Exit ends a game of the list; when the game asks first or does not listen, exit twice within 2 seconds ends it by force. `src/gui/plugins.cpp:538`
- **GUI-GAME-14** Recordings start in the background; a zap timer, standby, shutdown, reboot or sleep timer ends the program (by force after 15 seconds) and is then carried out. `src/gui/plugins.cpp:574`
- **GUI-GAME-15** A program without its data asks whether to start the game installer ("yes" marked), or says that the data is missing when there is no installer. `src/gui/plugins.cpp:673`

## Plugin lists

Reached: main menu > games, tools, scripts, Lua; user menus; plugin keys.

- **GUI-PLUG-01** Each list shows its plugins with name, picture and description; hidden ones and those shown in another menu are left out; the mark is remembered while the menu exists. `src/gui/pluginlist.cpp:104`
- **GUI-PLUG-02** A plugin can ask for a place in the main, multimedia, settings, service, information, software, power or network menu, and for a colour key. `src/gui/plugins.cpp:916`
- **GUI-PLUG-03** A script runs while the menu waits; what it prints is shown afterwards in a message box with a Back button. `src/gui/pluginlist.cpp:66`
- **GUI-PLUG-04** A script with "shellwindow" shows its output line by line over the whole screen; at the end OK, Back or the menu time closes it. `src/gui/plugins.cpp:422`
- **GUI-PLUG-05** After a plugin the menu is shown again, closed or all menus closed, as the plugin's description file says. `src/gui/plugins.cpp:319`
- **GUI-PLUG-06** A plugin started from the web interface is refused while another one runs. `src/gui/plugins.cpp:758`

## Windows of Lua plugins

Reached: a Lua plugin.

- **GUI-PLUG-07** A plugin can open a menu with the usual entries (also file choice, text, number and on-screen keyboard input) and its own keys and footer; it behaves as every menu. `src/gui/lua/lua_menue.cpp:382`
- **GUI-PLUG-08** It can open message boxes, hint boxes, hints, progress windows, an hourglass, a text input, and free windows with header, footer, text, pictures and signal bars. `src/gui/lua/lua_messagebox.cpp:67`
- **GUI-PLUG-09** It can play a file or stream in the movie player and learns whether the viewer stopped it or asked for the next or previous one; OK then shows the infobar. `src/gui/lua/lua_video.cpp:211`
- **GUI-PLUG-10** It can show a still picture, take a screenshot and open a web page in the HbbTV browser. `src/gui/lua/lua_browser.cpp:59`
- **GUI-PLUG-11** An error in the script is shown in an error box. `src/gui/lua/lua_menue.cpp:251`

## Terminal

Reached: a plugin that runs in the terminal (shell, file manager, system monitor).

- **GUI-PLUG-12** The program fills the screen; arrows, page up/down, OK (Enter) and digits go to it. `src/gui/terminal.cpp:419`
- **GUI-PLUG-13** Back pressed is Escape for the program, held for one second it ends the terminal. `src/gui/terminal.cpp:980`
- **GUI-PLUG-14** Menu ends the terminal at once. `src/gui/terminal.cpp:400`
- **GUI-PLUG-15** Red opens the on-screen keyboard; the text is sent to the program without Enter. `src/gui/terminal.cpp:406`
- **GUI-PLUG-16** Green is Ctrl+C, yellow is Tab. `src/gui/terminal.cpp:410`
- **GUI-PLUG-17** Rewind/forward page through the lines that have scrolled away (2000 are kept); any other key returns to the end. `src/gui/terminal.cpp:402`
- **GUI-PLUG-18** A USB or Bluetooth keyboard types directly; Alt+Shift changes the layout and shows its name for 1.5 seconds. `src/gui/terminal.cpp:339`
- **GUI-PLUG-19** A program that ends with an error leaves its last output with the exit code until a key is pressed or 30 seconds have passed. `src/gui/terminal.cpp:1024`
- **GUI-PLUG-20** A message that Neutrino shows meanwhile is painted over again. `src/gui/terminal.cpp:1013`

## Weather

Reached: not from any menu; only the external display shows it.

- **GUI-PLUG-21** With weather switched on, temperature, wind and forecast of the set place go to the lcd4linux display and are fetched again after 15 minutes. `src/gui/weather.cpp:102`

## Assistant

Reached: Multimedia > Assistant (only when switched on).

- **GUI-ASSIST-01** The window shows the conversation, scrolled to its end; before the first question it shows a hint, without a language model also the list of commands. `src/gui/assistant.cpp:427`
- **GUI-ASSIST-02** OK (or red) opens a text input with on-screen keyboard; the question shows as "> ..." and the answer below it. `src/gui/assistant.cpp:497`
- **GUI-ASSIST-03** Green records a spoken question with a level display until the speaker pauses or green or OK is pressed; exit discards it; missing set-up, silence and errors are shown in brackets. `src/gui/assistant.cpp:378`
- **GUI-ASSIST-04** Yellow starts a new conversation. `src/gui/assistant.cpp:501`
- **GUI-ASSIST-05** Blue opens the assistant's settings; changed settings start a new conversation. `src/gui/assistant.cpp:507`
- **GUI-ASSIST-06** Up/down and page up/down scroll by a page. `src/gui/assistant.cpp:515`
- **GUI-ASSIST-07** While the model works the status line shows what it waits for; exit or stop cancels and the text says so. `src/gui/assistant.cpp:228`
- **GUI-ASSIST-08** Each action of the model on the box is listed as a line of its own. `src/gui/assistant.cpp:296`
- **GUI-ASSIST-09** Without a model, or when it cannot be reached, simple German and English sentences still work: help, status, zap, programme now and tonight, search, record, remind, timers, delete a timer, volume, mute, standby, channel list; anything else is "not understood". `src/gui/assistant_commands.cpp:377`
- **GUI-ASSIST-10** The name of a channel alone zaps to it. `src/gui/assistant_commands.cpp:443`
- **GUI-ASSIST-11** The conversation is kept when the window closes; the window has no timeout; exit closes it. `src/gui/assistant.cpp:495`

## Every menu

Reached: any menu page.

- **GUI-WIDGET-01** Up/down move to the next entry that can be chosen and wrap at the ends; headings and lines are skipped. `src/gui/widget/menue.cpp:1236`
- **GUI-WIDGET-02** Page up/down move by a page and stop at the ends. `src/gui/widget/menue.cpp:1222`
- **GUI-WIDGET-03** OK or right opens the entry; left does the same, or closes the menu when `menu_left_exit` is on. `src/gui/widget/menue.cpp:1298`
- **GUI-WIDGET-04** Back closes one menu, menu closes all menus. `src/gui/widget/menue.cpp:1343`
- **GUI-WIDGET-05** The first entry of most pages is "Back"; OK on it closes the page. `src/gui/widget/menue.cpp:1892`
- **GUI-WIDGET-06** A colour key or digit shown at an entry marks and opens it at once; on a number entry it only marks it. `src/gui/widget/menue.cpp:1168`
- **GUI-WIDGET-07** Entries without a key of their own get the digits 1-9 and 0 in order (setting `menu_numbers`); greyed-out entries keep their number, so numbers do not move. `src/gui/widget/menue.cpp:1528`
- **GUI-WIDGET-08** A key of a greyed-out entry does nothing. `src/gui/widget/menue.cpp:1179`
- **GUI-WIDGET-09** No key for the menu time (`TIMING_MENU`) closes the menu; every key starts the time again. `src/gui/widget/menue.cpp:1081`
- **GUI-WIDGET-10** Help switches the hint line of all menus off and on (saved in `show_menu_hints`); while it is off the head shows a help icon. `src/gui/widget/menue.cpp:1359`
- **GUI-WIDGET-11** The hint line shows picture and text of the marked entry, joined to it by a line. `src/gui/widget/menue.cpp:2016`
- **GUI-WIDGET-12** A menu opened again has the entry marked that was used last. `src/gui/widget/menue.cpp:1430`
- **GUI-WIDGET-13** More entries than fit give pages with a scroll bar. `src/gui/widget/menue.cpp:1847`
- **GUI-WIDGET-14** Power, tv and radio close all menus and are carried out; volume and mute work without closing the menu. `src/gui/widget/menue.cpp:1370`
- **GUI-WIDGET-15** Menus appear at the place set in `menu_pos` and fade in and out when fading is on. `src/gui/widget/menue.cpp:1797`
- **GUI-WIDGET-16** A greyed-out entry has grey text and a pale key icon. `src/gui/widget/menue.cpp:412`
- **GUI-WIDGET-17** An entry for a held key shows a sign on its key icon. `src/gui/widget/menue.cpp:425`
- **GUI-WIDGET-18** Standby closes all menus, and no menu opens in standby. `src/gui/widget/menue.cpp:1040`

## Menu entries that hold a value

Reached: settings pages.

- **GUI-WIDGET-19** On a choice, left/right step back and forth, wrap and repeat while held; OK opens the list of values with the current one marked, or steps on when the entry has no list. `src/gui/widget/menue.cpp:2567`
- **GUI-WIDGET-20** On a number, left/right count by one, wrap and repeat while held. `src/gui/widget/menue.cpp:2203`
- **GUI-WIDGET-21** OK on a number opens a number input where the entry has one; a value outside the range is set to the nearest limit. `src/gui/widget/menue.cpp:2208`
- **GUI-WIDGET-22** The keys prev/next change a number by 10 and stop at the limits. `src/gui/widget/menue.cpp:2225`
- **GUI-WIDGET-23** On/off and yes/no show as a switch. `src/gui/widget/menue.cpp:613`
- **GUI-WIDGET-24** A changed value acts and is kept at once; Back does not undo it. `src/gui/widget/menue.cpp:2609`

## Lists with frames

Reached: movie browser panes and other framed lists.

- **GUI-WIDGET-25** Up/down wrap; page down goes to the last line first and wraps with the next press, page up likewise. `src/gui/widget/listframe.cpp:595`

## Edit lists

Reached: lists built on the common list box.

- **GUI-WIDGET-26** Up/down, page keys and list start/end keys move the mark; OK and the colour keys do what the footer says; Back closes the list, it has no timeout. `src/gui/widget/listbox.cpp:169`

## Locked menu entry

Reached: an entry put behind the PIN.

- **GUI-WIDGET-27** The PIN input opens; a wrong PIN asks again with "wrong code" until it is right or the input is left empty. `src/gui/widget/menue.cpp:3079`

## Message box

Reached: questions, errors and information.

- **GUI-DIALOG-01** Left/right move between the buttons, OK presses the marked one. `src/gui/widget/msgbox.cpp:505`
- **GUI-DIALOG-02** Green or OK is "yes", red or Back "no", Back or menu "cancel"; in boxes with "no" first the colours are swapped (red "yes", green "no"). `src/gui/widget/msgbox.cpp:164`
- **GUI-DIALOG-03** Up/down scroll a text that does not fit. `src/gui/widget/msgbox.cpp:496`
- **GUI-DIALOG-04** Where a box has a time limit a bar shows it; at its end the box closes with the preset answer or as "timeout", which counts as no answer. `src/gui/widget/msgbox.cpp:361`
- **GUI-DIALOG-05** Power closes the box as Back does and is then carried out; standby from elsewhere closes it too; other keys do nothing. `src/gui/widget/msgbox.cpp:567`
- **GUI-DIALOG-06** Error boxes have a red frame and stay until a key is pressed; information boxes close after `TIMING_STATIC_MESSAGES`. `src/gui/widget/msgbox.cpp:807`

## Hint box

Reached: short messages.

- **GUI-DIALOG-07** It closes with OK, Back or after the time for hints (`TIMING_POPUP_MESSAGES`). `src/gui/widget/hintbox.cpp:278`
- **GUI-DIALOG-08** Up/down scroll a long text; any other key closes it and is carried out, unless Neutrino handles it without closing (volume). `src/gui/widget/hintbox.cpp:286`
- **GUI-DIALOG-09** Hints about work in progress have no button and close when the work is done. `src/gui/widget/hintbox.cpp:305`

## Help box

Reached: help in player, movie browser and picture viewer.

- **GUI-DIALOG-10** It shows icons with texts on one or more pages with a scroll bar; Back, menu or OK closes it, so does the menu time. `src/gui/widget/helpbox.cpp:49`
- **GUI-DIALOG-11** Page up/down change the page. `src/gui/components/cc_frm.cpp:198`

## Progress window

Reached: scans, updates, reading of folders.

- **GUI-DIALOG-12** It shows a text, a bar for the current step and a bar for the whole; it takes no key of its own and closes when the work is done. `src/gui/widget/progresswindow.cpp:169`

## Text and number input with a fixed set of characters

Reached: addresses, numbers and short names in settings and plugins.

- **GUI-DIALOG-13** Up/down change the character at the cursor, left/right move and wrap, digits type directly and move on. `src/gui/widget/stringinput.cpp:273`
- **GUI-DIALOG-14** OK accepts; a number outside the allowed range is set to the limit. `src/gui/widget/stringinput.cpp:178`
- **GUI-DIALOG-15** Back, or no key for the menu time, leaves; after a change a box asks whether to discard it ("yes" marked; "cancel" returns to the input). `src/gui/widget/stringinput.cpp:556`
- **GUI-DIALOG-16** Red types a blank, green a dot, blue changes between capital and small letters, yellow clears the field. `src/gui/widget/stringinput.cpp:227`
- **GUI-DIALOG-17** Volume up inserts a blank, volume down deletes a character. `src/gui/widget/stringinput.cpp:537`
- **GUI-DIALOG-18** In the phone-pad variant 0-9 type letters by repeated presses; the cursor moves on after 2 seconds; red changes capitals, yellow clears, up goes to the start, down behind the text. `src/gui/widget/stringinput.cpp:841`

## PIN input

Reached: locked channels, locked menus, parental lock.

- **GUI-DIALOG-19** Only digits are taken and shown as stars; the fourth digit closes the box by itself. `src/gui/widget/stringinput.cpp:985`
- **GUI-DIALOG-20** Left/right move, OK, Back or 300 seconds without a key end the input; up/down close it and zap on. `src/gui/widget/stringinput.cpp:975`
- **GUI-DIALOG-21** On a channel the hint says whether the channel is locked or the programme has an age limit; the box closes by itself when the programme's lock changes. `src/gui/widget/stringinput.cpp:1054`
- **GUI-DIALOG-22** After three wrong PINs from a remote client (web, app) such clients are refused for 10 minutes. `src/gui/widget/stringinput.cpp:670`

## IP address, date, time and MAC input

Reached: network and timer settings.

- **GUI-DIALOG-23** The cursor skips the fixed dots and colons and wraps; up/down change the digit, digits type and move on, OK accepts. `src/gui/widget/stringinput_ext.cpp:264`
- **GUI-DIALOG-24** Back or the menu time after a change asks: discard (marked), keep, or cancel. `src/gui/widget/stringinput_ext.cpp:335`
- **GUI-DIALOG-25** An impossible date or time is corrected to a valid one; 0.0.0.0 and an all-zero MAC address are stored as empty. `src/gui/widget/stringinput_ext.cpp:565`

## On-screen keyboard

Reached: names, addresses, passwords and searches.

- **GUI-DIALOG-26** The cursor starts in the text; up/down go between text and keys and wrap over the four rows; left/right wrap in the row or the text. `src/gui/widget/keyboard_input.cpp:395`
- **GUI-DIALOG-27** OK on a key types it; OK in the text saves and closes. `src/gui/widget/keyboard_input.cpp:798`
- **GUI-DIALOG-28** Red saves and closes from anywhere. `src/gui/widget/keyboard_input.cpp:778`
- **GUI-DIALOG-29** Green inserts a blank, yellow clears the text, rewind deletes the character before the cursor. `src/gui/widget/keyboard_input.cpp:782`
- **GUI-DIALOG-30** Blue changes between the two character sets, small and capital letters with their signs. `src/gui/widget/keyboard_input.cpp:790`
- **GUI-DIALOG-31** Menu changes the language layout; the choice is saved and used by every later keyboard; before that the menu language decides. `src/gui/widget/keyboard_input.cpp:354`
- **GUI-DIALOG-32** A digit types the key with that digit in the top row. `src/gui/widget/keyboard_input.cpp:508`
- **GUI-DIALOG-33** Back or the menu time leaves; after a change a box asks whether to discard it. `src/gui/widget/keyboard_input.cpp:817`
- **GUI-DIALOG-34** A password shows as stars, on the box display too. `src/gui/widget/keyboard_input.cpp:947`
- **GUI-DIALOG-35** A real keyboard types at the cursor; Enter saves, Escape leaves, F1-F4 are the colour keys, Home and End jump to the ends. `src/gui/widget/keyboard_input.cpp:587`

## Text input dialog (newer form)

Reached: assistant question and proxy settings.

- **GUI-DIALOG-36** An empty field starts on the keys, a filled one in the text; OK in the text or red anywhere saves; up from the top row returns to the text. `src/gui/components/cc_input_dialog.cpp:542`
- **GUI-DIALOG-37** Green or rewind deletes the character before the cursor, yellow clears, blue changes capitals, menu the layout, page up/down jump to the start and end of the text, digits type digits. `src/gui/components/cc_input_dialog.cpp:1039`
- **GUI-DIALOG-38** A character that is not allowed, a full field, a forbidden empty text or a refused value shows in red in the dialog and nothing is saved. `src/gui/components/cc_input_dialog.cpp:623`
- **GUI-DIALOG-39** Back or the menu time after a change asks whether to discard it. `src/gui/components/cc_input_dialog.cpp:1066`

## Colour chooser

Reached: colour settings.

- **GUI-DIALOG-40** Up/down choose red, green, blue or transparency and wrap; left/right change it by 2 from 0 to 100; preview and colour code change at once. `src/gui/widget/colorchooser.cpp:196`
- **GUI-DIALOG-41** OK or the menu time keeps the colour; Back after a change asks whether to discard it. `src/gui/widget/colorchooser.cpp:259`

## Key chooser

Reached: every entry of the key settings.

- **GUI-DIALOG-42** Entries: set new key, no key, and the current key (greyed out). `src/gui/widget/keychooser.cpp:38`
- **GUI-DIALOG-43** "Set new key" takes the next key pressed, also held, as the new one; Back is taken as a key as well; after 10 seconds with a time bar the old key stays. `src/gui/widget/keychooser.cpp:72`
- **GUI-DIALOG-44** A key already used elsewhere is taken without a warning. `src/gui/widget/keychooser.cpp:91`

# Part 3: menus, settings pages, service

Item names are the English ones in meaning; the exact text is in data/locale/english.locale.

## Main menu
Menu in live TV (TV or radio mode).

- **GUI-MENU-01** The main menu lists, in this order: TV/Radio switch (red), Timer (yellow), Media (blue), Games (only if a game is installed), Lua plugins, line, System settings, Installation (service), line, Power off (power key), line, Information (info key). `src/neutrino_menue.cpp:151`
- **GUI-MENU-02** TV/Radio switch changes between TV and radio mode; it is greyed out while a timeshift or a recording is played. `src/neutrino_menue.cpp:151`
- **GUI-MENU-03** If the personalization hides TV/Radio switch, two items stand there instead: TV mode (red, greyed out in TV mode and in timeshift) and Radio mode (green, greyed out in radio mode and in timeshift). `src/neutrino_menue.cpp:156`
- **GUI-MENU-04** If the personalization hides the Power off submenu, its actions stand in the main menu itself: Sleep timer, Reboot (only where the device can switch off), Standby and Shutdown with the power key; on a desktop window the last one is "Quit". `src/neutrino_menue.cpp:258`
- **GUI-MENU-05** Lua plugins is greyed out when no Lua plugin is installed. `src/neutrino_menue.cpp:222`
- **GUI-MENU-06** Plugins that ask for it appear at the end of the main menu, of the settings menu or of the service menu and get the next free digit. `src/neutrino_menue.cpp:121`
- **GUI-MENU-07** Active items without a colour key are numbered 1 to 9 and 0 from the top, and the digit starts the item; hidden or greyed out items take no digit. `src/gui/personalize.cpp:1047`
- **GUI-MENU-08** Opening the main menu removes subtitles and the clock from the picture; both come back when it is closed. `src/neutrino.cpp:3713`
- **GUI-MENU-09** Closing the main menu writes all settings to the settings file; before that a changed setting works but is not yet saved. `src/neutrino.cpp:3725`
- **GUI-MENU-10** A changed EPG scan mode or scan range starts or stops the background EPG scan only when the main menu is closed, and so does a changed "Cache teletext". `src/neutrino.cpp:3729`
- **GUI-MENU-11** Every item that the personalization marks with "PIN" shows a lock and asks for the personalization PIN before it opens. `src/gui/personalize.cpp:965`

## Settings menu
Main menu → System settings.

- **GUI-MENU-12** The page lists: Manage settings (green), Personalization (yellow), Extended settings (blue), then with digits Video, Audio, Parental lock, Network, Recording, Language and timezone, OSD, Front panel, Data storage, Key setup, Multimedia. `src/neutrino_menue.cpp:334`
- **GUI-MENU-13** Recording is missing when recording is switched off in the program, and Data storage is only there when Neutrino runs as root and can record. `src/neutrino_menue.cpp:374`
- **GUI-MENU-14** Personalization shows a lock when it is protected by the PIN. `src/neutrino_menue.cpp:339`

## Service menu
Main menu → Installation (service).

- **GUI-MENU-15** The page lists: Setup tuner (red), Service scan (green), Reload channel lists (yellow), Bouquet editor (blue), Delete all channels, Delete removed channels, Soft restart (power key), Reload plugins, Information (info key), Software update. `src/neutrino_menue.cpp:442`
- **GUI-MENU-16** Setup tuner is only there with a satellite tuner or with more than one tuner. `src/neutrino_menue.cpp:442`
- **GUI-MENU-17** Service scan and Software update are greyed out while a timeshift or a recording is played. `src/neutrino_menue.cpp:450`
- **GUI-MENU-18** Reload channel lists saves changed channels, reads all channel and web channel lists again with a hint box on the screen, and drops the list of changes found by the background channel update. `src/gui/scan_setup.cpp:428`
- **GUI-MENU-19** Bouquet editor asks for the parental PIN first if the parental lock is set to "On locked bouquets"; a change of that setting affects this item only after a restart of Neutrino. `src/neutrino_menue.cpp:462`
- **GUI-MENU-20** Delete all channels asks "Are you sure?" with No preselected; Yes deletes the channel lists and reloads. `src/system/setting_helpers.cpp:701`
- **GUI-MENU-21** Delete removed channels runs without a question, shows a hint box, saves the lists and reloads them. `src/system/setting_helpers.cpp:739`
- **GUI-MENU-22** Soft restart ends Neutrino and starts it again. `src/neutrino_menue.cpp:485`
- **GUI-MENU-23** Reload plugins reads the plugin directories again with a hint box, so a plugin copied there appears without a restart. `src/neutrino_menue.cpp:495`

## Personalization
Main menu → System settings → Personalization (yellow).

- **GUI-PERS-01** If the PIN is in use or any menu item is marked with "PIN", the page asks for the personalization PIN before it opens (default 0000). `src/gui/personalize.cpp:317`
- **GUI-PERS-02** The page lists: PIN access for this page on/off, Personalization PIN (red, active only while PIN access is on), the pages Main menu (1), Settings (2) and Installation (3), User menus (green), Help (help key). `src/gui/personalize.cpp:352`
- **GUI-PERS-03** Help opens a text window that explains the page. `src/gui/personalize.cpp:384`
- **GUI-PERS-04** On the pages Main menu, Settings and Installation, each menu item can be set to "Not visible", "Visible" or "PIN". `src/gui/personalize.cpp:605`
- **GUI-PERS-05** The items that lead to the settings, the service menu and the settings manager cannot be hidden, only protected: they offer yes/no for "PIN". `src/gui/personalize.cpp:631`
- **GUI-PERS-06** If TV/Radio switch or Power off is made visible, the single items it replaces are set to "Not visible" and greyed out; if it is hidden, they become visible. `src/gui/personalize.cpp:718`
- **GUI-PERS-07** As soon as one menu item is protected by the PIN, Personalization and Manage settings ask for the PIN too. `src/gui/personalize.cpp:965`
- **GUI-PERS-08** Leaving the page with changes asks "Apply changes?" with Yes preselected; Yes shows a hint box, saves and applies the new menu at once. `src/gui/personalize.cpp:771`
- **GUI-PERS-09** No asks "Discard changes?" with No preselected; Yes there opens the personalization page once more. `src/gui/personalize.cpp:780`

## User menus
Main menu → System settings → Personalization → User menus (green).

- **GUI-PERS-10** The page lists: Show "Cancel" button, on/off for each of the red, green, yellow and blue button, one entry for the menu on each of these buttons, "Choose plugin types to show" (1), and below it the own menus on other keys. `src/gui/personalize.cpp:469`
- **GUI-PERS-11** Switching a colour button off greys out its menu entry below at once. `src/gui/personalize.cpp:1110`
- **GUI-PERS-12** "Choose plugin types to show" has on/off for games, tools, scripts and Lua plugins; types switched off are not offered in the user menus. `src/gui/personalize.cpp:499`
- **GUI-PERS-13** Green adds a new own menu without a key at the end of the list and marks it. `src/gui/personalize.cpp:280`
- **GUI-PERS-14** Red deletes the marked own menu without a question; on the four standard menus red does nothing. `src/gui/personalize.cpp:237`
- **GUI-PERS-15** An own menu that has no key when the page is left is not listed the next time. `src/gui/personalize.cpp:522`

## Editor of one user menu
… → User menus → a menu.

- **GUI-PERS-16** The page has the name (on-screen keyboard), for own menus the key that opens it, and the list "Menu items". `src/gui/user_menue_setup.cpp:220`
- **GUI-PERS-17** Every row of the list chooses its function from one alphabetical list of all functions and plugins. `src/gui/user_menue_setup.cpp:132`
- **GUI-PERS-18** Green inserts a row "(empty)" before the marked row, or at the end if no row is marked. `src/gui/user_menue_setup.cpp:176`
- **GUI-PERS-19** Red removes the marked row without a question. `src/gui/user_menue_setup.cpp:160`
- **GUI-PERS-20** Rows left at "(empty)" are dropped when the page is left. `src/gui/user_menue_setup.cpp:259`
- **GUI-PERS-21** A menu on a colour button that has items but no name gets its default name again, and a message says so; a menu without items loses its name without a message. `src/gui/user_menue_setup.cpp:303`

## Manage settings
Main menu → System settings → Manage settings (green).

- **GUI-SET-01** The page lists: Reset settings to defaults, Save settings (red), Load settings (green), Save system settings (yellow), Restore system settings (blue), Factory reset (power key). `src/gui/settings_manager.cpp:219`
- **GUI-SET-02** Reset settings to defaults asks "Are you sure?" with No preselected; Yes deletes the settings file and loads the defaults, colours and fonts at once, without a restart. `src/system/setting_helpers.cpp:722`
- **GUI-SET-03** Factory reset asks the same question; Yes deletes the settings, the tuner setup and the channel lists and restarts the box. `src/system/setting_helpers.cpp:706`
- **GUI-SET-04** Save settings asks "Save to <directory>?" with Yes, No and Cancel; No opens a file browser for another directory, which is remembered for the next time. `src/gui/settings_manager.cpp:99`
- **GUI-SET-05** After that the file name can be edited; it starts as neutrino_<date and time>.conf. `src/gui/settings_manager.cpp:111`
- **GUI-SET-06** Load settings opens a file browser that shows only .conf files; the chosen file takes effect at once, with its colours, fonts and front display. `src/gui/settings_manager.cpp:73`
- **GUI-SET-07** Save system settings asks for the directory in the same way and writes an archive of the system settings; "Backup failed!" appears if the directory cannot be used. `src/gui/settings_manager.cpp:156`
- **GUI-SET-08** Restore system settings lets the user choose a .tar or .gz file and warns that all settings are replaced and the box restarts, with No preselected. `src/gui/settings_manager.cpp:168`

## Extended settings
Main menu → System settings → Extended settings (blue).

- **GUI-SET-09** The page lists: General (red), Energy (green), EPG (yellow), File browser (blue), then with digits HDMI-CEC, Inactivity shutdown timer, Channel list, Start channel settings, Online services, Streaming. `src/gui/miscsettings_menu.cpp:278`
- **GUI-SET-10** Energy is only there where Neutrino can switch the device off; on a desktop window Inactivity shutdown timer stands on this page instead. `src/gui/miscsettings_menu.cpp:285`
- **GUI-SET-11** HDMI-CEC is only there if the device has a CEC adapter (/dev/cec0). `src/gui/miscsettings_menu.cpp:310`

## Extended settings: General
… → Extended settings → General (red).

- **GUI-SET-12** The page lists: Startup to standby, Cache teletext, External plugin directory, Movie player plugin, Debug level. `src/gui/miscsettings_menu.cpp:388`
- **GUI-SET-13** Choosing another plugin directory reads the plugins again at once. `src/gui/miscsettings_menu.cpp:106`
- **GUI-SET-14** Movie player plugin opens a list with "No plugin" (red) and all plugins (digits); a choice closes the list. `src/gui/miscsettings_menu.cpp:115`

## Extended settings: Energy
… → Extended settings → Energy (green); also from the power-off menu.

- **GUI-SET-15** The page lists: Enable standby, Delayed shutdown, Switch off after (minutes), Protect recordings from deep standby (only with recording), Inactivity shutdown timer, Sleep timer default (EPG or 30 to 150 minutes). `src/gui/miscsettings_menu.cpp:429`
- **GUI-SET-16** Delayed shutdown and Switch off after are greyed out while standby is disabled. `src/gui/miscsettings_menu.cpp:436`

## Extended settings: EPG
… → Extended settings → EPG (yellow).

- **GUI-SET-17** The page lists: save the EPG on shutdown, save on standby, save frequently, restore on boot, restore frequently, restore now, directory, cache days, days with long description, hours to keep past events, maximum of events, scan range, scan mode, save favourites only. `src/gui/miscsettings_menu.cpp:482`
- **GUI-SET-18** The save options are greyed out while saving is off, the restore options while restoring is off, and the directory while both are off. `src/gui/miscsettings_menu.cpp:828`
- **GUI-SET-19** Switching saving on also switches restoring on. `src/gui/miscsettings_menu.cpp:826`
- **GUI-SET-20** Info or help shows a message with the number of EPG events in memory. `src/gui/miscsettings_menu.cpp:480`
- **GUI-SET-21** "Restore EPG now" reads the stored EPG and the XMLTV files at once with a hint box and stays on the page. `src/gui/miscsettings_menu.cpp:164`
- **GUI-SET-22** Scan mode offers "Live" and "Always" only with more than one tuner, otherwise only Off and Standby. `src/gui/miscsettings_menu.cpp:534`

## Extended settings: File browser, Channel list, Streaming
… → Extended settings → File browser (blue), Channel list or Streaming.

- **GUI-SET-23** File browser lists: character set of the file system, show file rights, start directory is the top (no way above it). `src/gui/miscsettings_menu.cpp:568`
- **GUI-SET-24** Channel list lists: make an HD list, a web TV list, a web radio list, a list of new channels and a list of removed channels, keep channel numbers, zap in a cycle inside the bouquet, zap mode inside the channel list, adjust the bouquet after digit zapping, show empty favourites, channel update from the broadcast. `src/gui/miscsettings_menu.cpp:592`
- **GUI-SET-25** If one of the HD, web TV, web radio or empty-favourites options was changed, the channel lists are built again when the page is left. `src/gui/miscsettings_menu.cpp:638`
- **GUI-SET-26** The channel update from the broadcast is switched as soon as its value changes. `src/gui/miscsettings_menu.cpp:819`
- **GUI-SET-27** Streaming has one entry, the port for the streams to other devices; a new port works at once. `src/gui/miscsettings_menu.cpp:768`

## Extended settings: Online services
… → Extended settings → Online services.

- **GUI-SET-28** The page lists: Weather support, TMDb, OMDb, SHOUTcast, YouTube, Assistant. `src/gui/miscsettings_menu.cpp:655`
- **GUI-SET-29** TMDb, OMDb, SHOUTcast and YouTube are greyed out when the image has no key for the service. `src/gui/miscsettings_menu.cpp:662`
- **GUI-SET-30** Weather support lists on/off, Location and Postal code; with weather off when the page is opened, both location entries are greyed out. `src/gui/weather_setup.cpp:116`
- **GUI-SET-31** Location shows a list of favourites and cities; a choice there clears the postal code. `src/gui/weather_setup.cpp:174`
- **GUI-SET-32** Postal code takes five digits and looks up the place. `src/gui/weather_setup.cpp:120`
- **GUI-SET-33** If the list of places is missing, a warning is shown for ten seconds and the default place is set. `src/gui/weather_setup.cpp:138`

## Start channel settings
… → Extended settings → Start channel settings.

- **GUI-SET-34** The page lists: Start with the last channel (red), TV channel (green), Radio channel (yellow), Initial TV list, Initial radio list. `src/gui/zapit_setup.cpp:72`
- **GUI-SET-35** The TV and the radio channel are greyed out while "last channel" is on. `src/gui/zapit_setup.cpp:78`
- **GUI-SET-36** Choosing a start channel goes through a list of bouquets to a list of channels; hidden bouquets and bouquets without channels are left out, and after the choice the page is shown again with the new channel. `src/gui/zapit_setup.cpp:199`
- **GUI-SET-37** The initial list is one of: last used, favourites, providers, satellites, all channels. `src/gui/zapit_setup.cpp:94`

## HDMI-CEC
… → Extended settings → HDMI-CEC.

- **GUI-SET-38** The page lists: CEC mode (off, set-top box, recorder), switch the TV on, switch the TV off with the box, wake the box when the TV chooses its input, standby when the TV leaves the input, volume control (off, audio system, TV). `src/gui/cec_setup.cpp:105`
- **GUI-SET-39** With CEC mode off all other entries are greyed out; every change works at once. `src/gui/cec_setup.cpp:154`
- **GUI-SET-40** Choosing a device for the CEC volume sets the volume of the box to 100. `src/gui/cec_setup.cpp:174`

## Video settings
Main menu → System settings → Video.

- **GUI-VIDEO-01** The page lists: 4:3 content (pan and scan, letterbox, full screen), Picture format of the TV (4:3, 16:9, 16:10, 21:9), Video mode, PiP setup. `src/gui/videosettings.cpp:350`
- **GUI-VIDEO-02** Video mode offers NTSC, PAL, 720p 50 Hz, 720p 60 Hz, 1080i 50 Hz, 1080p 50 Hz and 1080p 60 Hz. `src/gui/videosettings.cpp:359`
- **GUI-VIDEO-03** PiP setup is greyed out when the device cannot show a second picture. `src/gui/videosettings.cpp:449`
- **GUI-VIDEO-04** A new video mode is switched at once and the question "Is this video mode working ok?" appears with No preselected; No, Back or no answer returns to the old mode. `src/gui/videosettings.cpp:581`
- **GUI-VIDEO-05** The marked entry is remembered until Neutrino ends. `src/gui/videosettings.cpp:516`
- **GUI-VIDEO-06** The key for the 4:3 content mode steps through the modes, starts again after the last one, and shows the new mode for two seconds. `src/gui/videosettings.cpp:708`
- **GUI-VIDEO-07** The key for the picture format does the same with the formats that are switched on for it in the key setup. `src/gui/videosettings.cpp:737`
- **GUI-VIDEO-08** The 4:3 content mode and the picture format apply to the PiP picture as well. `src/gui/videosettings.cpp:706`

## Audio settings
Main menu → System settings → Audio.

- **GUI-SOUND-01** The page lists: Output (automatic, HDMI, S/PDIF, analog, USB, Bluetooth), Analog mode (stereo, left, right), Dolby Digital over HDMI (off, automatic, force), Dolby Digital over S/PDIF, Prefer Dolby Digital, A/V sync, Volume step (1 to 25), Start volume, AC3 volume, PCM volume, Clear saved volumes. `src/gui/audio_setup.cpp:150`
- **GUI-SOUND-02** Without root rights Output is greyed out and shows "automatic". `src/gui/audio_setup.cpp:244`
- **GUI-SOUND-03** Start volume goes from 0 to 100; the step below 0 is "last used". `src/gui/audio_setup.cpp:195`
- **GUI-SOUND-04** AC3 volume and PCM volume are percentages for all channels of that sound type; they are applied when the page is left. `src/gui/audio_setup.cpp:290`
- **GUI-SOUND-05** Clear saved volumes deletes the volumes stored for single channels at once, without a question and without a message. `src/gui/audio_setup.cpp:72`
- **GUI-SOUND-06** The other audio settings are heard at once, and the marked entry is remembered until Neutrino ends. `src/gui/audio_setup.cpp:187`

## OSD settings
Main menu → System settings → OSD.

- **GUI-OSD-01** The page lists: Themes (red), Fonts (green), Timeouts (yellow), Screen (blue), then with digits Menus, Progress bar, Channel logos, Infobar, Channel list, Event list, Volume, Clock, Screenshot, Screensaver, and below Radiotext, Message for scrambled channels, Fade windows, Window size, Display of subchannels. `src/gui/osd_setup.cpp:609`
- **GUI-OSD-02** Radiotext starts or stops at once if a radio channel is running. `src/gui/osd_setup.cpp:1618`

## Themes
… → OSD → Themes (red).

- **GUI-OSD-03** The page starts with Select theme (red); below stand the colours of title, subtitle, contents, inactive entry, marked entry, footer, hint and infobar, their gradients, the CA display, the channel description, the coloured events, the progress bar, the shadow, the frames of messages, angular or rounded corners and "Dim the picture behind menus" (0 to 80 %). `src/gui/osd_setup.cpp:778`
- **GUI-OSD-04** The colour of the CA display is greyed out unless that display is switched on. `src/gui/osd_setup.cpp:963`
- **GUI-OSD-05** Changing a gradient repaints the menu with it at once. `src/gui/osd_setup.cpp:834`

## Select theme
… → OSD → Themes → Select theme (red).

- **GUI-OSD-06** The page lists: Standard theme (red), the delivered themes, the user's themes, Save current theme (green); the current theme has a check mark. `src/gui/themes.cpp:235`
- **GUI-OSD-07** OK on a theme shows it at once and stays on the page. `src/gui/themes.cpp:290`
- **GUI-OSD-08** Leaving after a choice asks "Use selected theme?" with Yes preselected; No brings back the theme from before. `src/gui/themes.cpp:264`
- **GUI-OSD-09** Save current theme asks for a name; the file is written when the page is left, and the theme is in the list the next time. `src/gui/themes.cpp:260`
- **GUI-OSD-10** Slashes, control characters, spaces at the ends and an ending ".theme" are removed from the typed name; a name of dots only is not saved. `src/gui/themes.cpp:189`

## Fonts
… → OSD → Fonts (green).

- **GUI-OSD-11** The page lists: font of the menus (red), font of the teletext (green), Zoom (blue), and eight groups of sizes with the digits 1 to 8. `src/gui/osd_setup.cpp:1102`
- **GUI-OSD-12** A font is chosen in a file browser that shows only .ttf files; the font of the menus changes at once. `src/gui/osd_setup.cpp:262`
- **GUI-OSD-13** Zoom has a horizontal and a vertical value from 50 to 200 %; the digits type a value, and it is applied when the page is left. `src/gui/osd_setup.cpp:295`
- **GUI-OSD-14** A size is typed with three digits and is applied at once with a hint box; "Reset to defaults" in each group resets only that group. `src/gui/osd_setup.cpp:424`

## Timeouts
… → OSD → Timeouts (yellow).

- **GUI-OSD-15** Every timeout goes from 0 to 240 seconds; 0 reads as "off" and the window then stays until a key closes it. `src/gui/osd_setup.cpp:1155`
- **GUI-OSD-16** The infobar has its own time for each kind of channel and for the player; -1 means automatic. `src/gui/osd_setup.cpp:1166`
- **GUI-OSD-17** Reset to defaults (red) resets all timeouts without a question. `src/gui/osd_setup.cpp:398`

## Screen setup
… → OSD → Screen (blue) → Screen setup (red).

- **GUI-OSD-18** The page Screen has Screen setup (red) and the choice between two stored screens (green); choosing the other one moves the OSD at once. `src/gui/osd_setup.cpp:1702`
- **GUI-OSD-19** Screen setup shows two corners of the visible area; red chooses the upper left one, green the lower right one. `src/gui/screensetup.cpp:146`
- **GUI-OSD-20** The arrow keys move the chosen corner by one pixel and the numbers in the middle follow; the upper left corner stays within 0 to 200, the lower right one starts at 400. `src/gui/screensetup.cpp:165`
- **GUI-OSD-21** OK saves the corners and moves infobar and channel list to them. `src/gui/screensetup.cpp:114`
- **GUI-OSD-22** Back after a change asks "Discard changes?" with Yes preselected; Cancel stays on the screen. `src/gui/screensetup.cpp:135`
- **GUI-OSD-23** Without a key for the menu timeout (`timing.menu`) the screen closes and saves nothing. `src/gui/screensetup.cpp:139`

## Window size
… → OSD → Window size.

- **GUI-OSD-24** A frame shows the size of the big windows in percent; left and right change the width, up and down the height, page up and page down both. `src/gui/osd_setup.cpp:355`
- **GUI-OSD-25** OK keeps the size; Back or the menu timeout (`timing.menu`) brings back the old one. `src/gui/osd_setup.cpp:339`

## Pages for menus, progress bar, logos, infobar and lists
… → OSD → Menus, Progress bar, Channel logos, Infobar, Channel list, Event list, Volume or Clock.

- **GUI-OSD-26** Menus lists: position of the menus, hints, line to the hint, numbers in menus, speech output, speech rate (1 to 10); "numbers in menus" changes the page on the screen at once. `src/gui/osd_setup.cpp:1206`
- **GUI-OSD-27** Progress bar shows a live preview below the values: design, 3D effect, red, yellow and green part of the time scale (0 to 100 %), direction of the colours, design in the channel list. `src/gui/osd_progressbar_setup.cpp:107`
- **GUI-OSD-28** Reset to defaults (red) on this page resets only the time scale, not the design. `src/gui/osd_progressbar_setup.cpp:86`
- **GUI-OSD-29** Channel logos lists: logo directory, position of the channel logo in the lists (off, right, left, centre), event logos; event logos are greyed out while channel logos are off. `src/gui/osd_setup.cpp:1254`
- **GUI-OSD-30** Infobar lists: show on a programme change, titles of the user menus on the colour buttons, kind of logo, logo directory, satellite, CA display with its dots and frame, fill level of the drives and how it is read, tuner, resolution, Dolby symbol, position of the progress bar. `src/gui/osd_setup.cpp:1283`
- **GUI-OSD-31** The frame of the CA display is greyed out when the CA display is off, the fill level query when the fill level is off. `src/gui/osd_setup.cpp:1327`
- **GUI-OSD-32** The tuner number is greyed out and off with a single tuner; the stored setting is kept. `src/gui/osd_setup.cpp:1357`
- **GUI-OSD-33** Channel list lists: additional box (EPG, small picture), alignment of the programme text, resolution symbol, progress bar design, info box, contents of the footer, channel numbers. `src/gui/osd_setup.cpp:1390`
- **GUI-OSD-34** Event list lists: additional box and the entry for the EPG grid (EPG Plus). `src/gui/osd_setup.cpp:1434`
- **GUI-OSD-35** Volume lists: position (seven places), height of the bar, digits, symbol at volume 0. `src/gui/osd_setup.cpp:1452`
- **GUI-OSD-36** Clock lists: clock on/off (red), height (30 to 120), seconds, background, colour of the digits; the colour is greyed out while the background is on. `src/gui/osd_setup.cpp:1479`

## Channel list options as context menu
Menu in the channel list → display options.

- **GUI-OSD-37** The same options as on the OSD page Channel list, plus the font sizes of the channel list (red); the marked entry is remembered. `src/gui/osd_setup.cpp:1683`

## Screenshot settings
… → OSD → Screenshot.

- **GUI-OSD-38** The page lists: directory, number of pictures (1 to 5), format (PNG, JPEG, BMP), size, with the TV picture, scale it, with the OSD. `src/gui/osd_setup.cpp:1735`
- **GUI-OSD-39** A warning line stands at the top if no key is set for the screenshot. `src/gui/osd_setup.cpp:1733`

## Screensaver settings
… → OSD → Screensaver.

- **GUI-OSD-40** The page lists: delay (0 is off, up to 999 minutes), mode (pictures, clock, coloured clock), seconds per picture (0 to 60), directory, random order, text with title information. `src/gui/osd_setup.cpp:1782`
- **GUI-OSD-41** With delay 0 all other entries are greyed out; directory and random order are active only in picture mode. `src/gui/osd_setup.cpp:1801`

## Language and timezone
Main menu → System settings → Language and timezone.

- **GUI-OSD-42** The page lists: language of the OSD (red), Timezone (green), Preferred languages (yellow). `src/gui/osdlang_setup.cpp:126`
- **GUI-OSD-43** The languages are shown with their flags; OK changes the language at once and closes the list, and the plugins are read again for their translated names. `src/gui/osdlang_setup.cpp:100`
- **GUI-OSD-44** Without root rights Timezone is greyed out and shows the time zone of the system. `src/gui/osdlang_setup.cpp:140`
- **GUI-OSD-45** Preferred languages lists: choose the sound automatically, prefer audio description, three languages for sound and EPG (1 to 3), choose subtitles automatically, three languages for subtitles (4 to 6). `src/gui/osdlang_setup.cpp:276`
- **GUI-OSD-46** Audio description is applied to the running programme at once. `src/gui/osdlang_setup.cpp:262`

## Key setup
Main menu → System settings → Key setup.

- **GUI-KEYS-01** The page lists: Edit key bindings (red), Save key bindings (green), Load key bindings (yellow), Long key press (1), Generic delay (2), Repeat delay (3). `src/gui/keybind_setup.cpp:293`
- **GUI-KEYS-02** Save asks for the directory (Yes, No for another one, Cancel) and then for a file name that starts as keys_<date and time>.conf. `src/gui/keybind_setup.cpp:120`
- **GUI-KEYS-03** Load shows only .conf files, and the keys work at once. `src/gui/keybind_setup.cpp:301`
- **GUI-KEYS-04** Long key press is the hold time in milliseconds (`longkeypress_duration`), from off to 9999; the digits type a value. `src/gui/keybind_setup.cpp:314`
- **GUI-KEYS-05** The two delays go from 0 to 999 ms and work as soon as they are changed. `src/gui/keybind_setup.cpp:623`

## Edit key bindings
… → Key setup → Edit key bindings (red).

- **GUI-KEYS-06** The page has the groups Mode change (red), Channel list (green), Quick zap (yellow), Movie player (blue) and My recordings, then single entries, and Special keys active (1). `src/gui/keybind_setup.cpp:382`
- **GUI-KEYS-07** Mode change lists: TV/radio, power, additional key that ends standby. `src/gui/keybind_setup.cpp:525`
- **GUI-KEYS-08** Channel list lists: what the OK key opens, first and last entry, close, sort, record timer, zap timer, next and previous bouquet, channels of the current transponder, search by name with the digits. `src/gui/keybind_setup.cpp:542`
- **GUI-KEYS-09** Quick zap lists: channel up and down, subchannel up and down, zap history, last channel. `src/gui/keybind_setup.cpp:563`
- **GUI-KEYS-10** Movie player lists all player keys and the first step of the jump by halves; My recordings lists copy, copy and split, cut, truncate, turn the view, cover, and search by name with the digits. `src/gui/keybind_setup.cpp:575`
- **GUI-KEYS-11** The single entries are: next picture format, next resolution, page up, page down, "Left leaves a menu", volume up, volume down, "Red starts HbbTV", favourites, timeshift, rewind, forward, unlock, screenshot, sleep timer, six PiP keys, help, record, and what left and right do in live TV (zap, virtual zap, volume, infobar). `src/gui/keybind_setup.cpp:418`
- **GUI-KEYS-12** "Red starts HbbTV" is only there where HbbTV is built in and usable. `src/gui/keybind_setup.cpp:442`
- **GUI-KEYS-13** Special keys active chooses which picture formats and 4:3 modes the keys for them step through. `src/gui/keybind_setup.cpp:617`

## Choose a key
… → Edit key bindings → an entry.

- **GUI-KEYS-14** The page shows the current key and offers "Set up new key" and "No key". `src/gui/widget/keychooser.cpp:108`
- **GUI-KEYS-15** Set up new key waits ten seconds for a key and shows the remaining time; without a key the old one stays. `src/gui/widget/keychooser.cpp:73`
- **GUI-KEYS-16** A key that is held at this moment is stored as a held key and shown as such. `src/gui/widget/keychooser.cpp:80`
- **GUI-KEYS-17** Every key is accepted, also Back and OK; there is no warning when another function already uses it. `src/gui/widget/keychooser.cpp:91`

## Parental lock
Main menu → System settings → Parental lock.

- **GUI-LOCK-01** The page asks for the parental PIN before it opens. `src/gui/parentallock_setup.cpp:61`
- **GUI-LOCK-02** The page lists: ask for the PIN (never, on locked bouquets, on the age rating of the broadcast), lock from age 12, 16 or 18, bouquets locked or open by default, time until a locked bouquet asks again (0 to 10000 minutes), Change PIN. `src/gui/parentallock_setup.cpp:111`
- **GUI-LOCK-03** Change PIN shows the current PIN in the entry and takes four digits. `src/gui/parentallock_setup.cpp:124`

## Network settings
Main menu → System settings → Network.

- **GUI-NET-01** The page lists: Web server (green), Time synchronisation (yellow), Interface, WLAN, MAC address, DHCP, Host name, IP address, Netmask, Broadcast, Gateway, Name server, Proxy server (0), Bluetooth (1). `src/gui/network_setup.cpp:383`
- **GUI-NET-02** Interface is active only with more than one interface; its list shows the address of each one, or "no cable", "no address", "not connected". `src/gui/network_setup.cpp:590`
- **GUI-NET-03** WLAN is active only with a WLAN adapter and shows the name of the connected network. `src/gui/network_setup.cpp:415`
- **GUI-NET-04** IP address, netmask, gateway and name server are greyed out while DHCP is on; the broadcast address is always computed and never editable. `src/gui/network_setup.cpp:352`
- **GUI-NET-05** Where the system manages the network, or without root rights, only Web server, Proxy server and Bluetooth (if allowed) are active; the interface and its address are shown as managed by the system. `src/gui/network_setup.cpp:500`
- **GUI-NET-06** Help tests the network: after a hint the results for the box, the gateway, the name server, the time server and hosts on the internet are listed until the user closes the window. `src/gui/network_setup.cpp:457`
- **GUI-NET-07** Info shows the active network settings. `src/gui/network_setup.cpp:458`
- **GUI-NET-08** Leaving with changes asks "Apply settings now?" with Yes preselected; Yes stops and starts the network with the new values and shows the page again. `src/gui/network_setup.cpp:808`
- **GUI-NET-09** No asks whether to restore the previous values, with No preselected, and the page is shown again. `src/gui/network_setup.cpp:158`
- **GUI-NET-10** An invalid host name or a missing address gives a message and leads back to the page; nothing is saved. `src/gui/network_setup.cpp:741`
- **GUI-NET-11** If the stored interface is missing, a usable one is taken without a question; if there is none, "No interface" is shown. `src/gui/network_setup.cpp:557`

## Time synchronisation
… → Network → Time synchronisation (yellow).

- **GUI-NET-12** The page lists: source of the time (DVB or time server), address of the time server, minutes between two queries; changes work at once. `src/gui/network_setup.cpp:614`

## WLAN
… → Network → WLAN.

- **GUI-NET-13** Opening the page searches for networks and shows a hint; keys pressed meanwhile are dropped. `src/gui/wlan_setup.cpp:135`
- **GUI-NET-14** The page has Search (red), Disconnect with the name of the network (green, active only when connected) and Hidden network (blue); below stand the networks with strength in percent, "connected" or "saved", and a lock for protected ones. `src/gui/wlan_setup.cpp:155`
- **GUI-NET-15** OK on a network connects: a saved or open one at once, a new protected one after the passphrase (hidden while typing, 8 to 63 characters). `src/gui/wlan_setup.cpp:211`
- **GUI-NET-16** OK on the connected network does nothing. `src/gui/wlan_setup.cpp:234`
- **GUI-NET-17** Yellow forgets the marked saved network after a question with No preselected; on an unknown network it does nothing. `src/gui/wlan_setup.cpp:296`
- **GUI-NET-18** Hidden network asks for the name and then for the passphrase; an empty passphrase means an open network. `src/gui/wlan_setup.cpp:269`
- **GUI-NET-19** If the search finds no network at all, an error is shown and the page closes. `src/gui/wlan_setup.cpp:143`

## Bluetooth
… → Network → Bluetooth (1).

- **GUI-NET-20** The page has Power on/off (green) and Search (red, greyed out while power is off); below stand the devices with their state, or "No devices found". `src/gui/bluetooth_setup.cpp:182`
- **GUI-NET-21** Opening the page with the power on starts a search; the marked device stays marked when the list changes. `src/gui/bluetooth_setup.cpp:178`
- **GUI-NET-22** OK on a device disconnects a connected one, connects a paired one and pairs a new one. `src/gui/bluetooth_setup.cpp:291`
- **GUI-NET-23** Pairing shows a code to type on the device, or asks whether both codes are equal with No preselected, or asks for a PIN that starts as 0000. `src/gui/bluetooth_setup.cpp:348`
- **GUI-NET-24** Yellow removes the marked paired device after a question with No preselected. `src/gui/bluetooth_setup.cpp:324`

## Proxy server
… → Network → Proxy server (0).

- **GUI-NET-25** The page has the address (red), user name (green) and password (yellow, hidden); the values work when the page is left. `src/gui/proxyserver_setup.cpp:173`

## Web server
… → Network → Web server (green).

- **GUI-NET-26** The page lists: Port, Address to listen on, HTTPS, HTTPS port, Pair a device (red), Paired devices (green), New certificate (yellow), Authentication, User name, Password, Clients without password, Log level. `src/gui/nhttpd_setup.cpp:184`
- **GUI-NET-27** The HTTPS port is greyed out while HTTPS is off; user name, password and clients without password while authentication is off. `src/gui/nhttpd_setup.cpp:200`
- **GUI-NET-28** New certificate asks first with No preselected. `src/gui/nhttpd_setup.cpp:94`
- **GUI-NET-29** Leaving with changes asks whether to apply them, with Yes preselected; an invalid port gives an error and nothing is saved. `src/gui/nhttpd_setup.cpp:271`

## Pair a device
… → Web server → Pair a device (red).

- **GUI-NET-30** The screen shows a QR code, the address and the fingerprint of the certificate; it closes after 300 seconds or with OK or Back (`RC_home`). `src/gui/nhttpd_setup.cpp:396`
- **GUI-NET-31** As soon as a device has used the code the screen closes, and "The device is paired" is shown for five seconds. `src/gui/nhttpd_setup.cpp:404`
- **GUI-NET-32** Without a running HTTPS server an error is shown instead. `src/gui/nhttpd_setup.cpp:324`

## Paired devices
… → Web server → Paired devices (green).

- **GUI-NET-33** The list shows each device with the time of its last use; OK removes it after a question with No preselected. `src/gui/nhttpd_setup.cpp:415`
- **GUI-NET-34** "Remove all devices" (red) removes them without a question; an empty list says so and has no such entry. `src/gui/nhttpd_setup.cpp:438`

## Network volumes
Menu in the audio player, picture viewer or movie browser → network volumes.

- **GUI-NET-35** The menu has: mount the directories again, Mount network volume, Unmount network volume, and below the mounted shares with their type and origin. `src/gui/nfs.cpp:465`
- **GUI-NET-36** Mount network volume shows eight places; a mounted one has a mark, an unused one is empty. `src/gui/nfs.cpp:273`
- **GUI-NET-37** Mute clears the marked place without a question. `src/gui/nfs.cpp:186`
- **GUI-NET-38** A place has: type (NFS or CIFS), server address, directory or share, local directory, mount on startup, options 1 and 2, user name and password (greyed out with NFS), MAC address, Look up the MAC address (yellow), Mount now (red, greyed out when mounted). `src/gui/nfs.cpp:352`
- **GUI-NET-39** A successful mount or unmount closes these menus and returns to the player or viewer; a failure shows the reason and stays. `src/gui/nfs.cpp:242`
- **GUI-NET-40** Unmount network volume lists the mounted volumes and OK unmounts one; with nothing mounted the list does not open. `src/gui/nfs.cpp:421`

## Recording settings
Main menu → System settings → Recording.

- **GUI-REC-01** The page lists: Recording directory, Save in a directory per channel, Maximum duration (1 to 24 h), End of a recording without timer (maximum duration or EPG), Check for programmes already recorded, Warn about a slow drive, Message at start and stop, Find commercials by the channel logo, Template of the file name (1), Preview picture, Timeshift (green), Timer (yellow), Audio streams (blue), Data streams (2). `src/gui/record_setup.cpp:202`
- **GUI-REC-02** The recording directory and the timeshift directory are greyed out while a recording runs. `src/gui/record_setup.cpp:202`
- **GUI-REC-03** If no own timeshift directory is set, it follows a new recording directory as its subdirectory .timeshift. `src/gui/record_setup.cpp:100`
- **GUI-REC-04** A timeshift directory that cannot be written to is not taken, without a message. `src/gui/record_setup.cpp:120`

## Timeshift settings
… → Recording → Timeshift (green).

- **GUI-REC-05** The page lists: timeshift directory, Pause starts paused, Automatic timeshift (0 is off, up to 300 seconds after zapping), Maximum duration (1 to 24 h). `src/gui/record_setup.cpp:400`

## Timer settings
… → Recording → Timer (yellow).

- **GUI-REC-06** The page lists: start earlier and end later (0 to 99 minutes each), zap when the recording is announced, zap earlier (0 to 10 minutes), choose another screening on a conflict (off, on, always), Series timers. `src/gui/record_setup.cpp:313`
- **GUI-REC-07** New values of the correction times are used for the next timer that is set. `src/gui/record_setup.cpp:320`
- **GUI-REC-08** Series timers lists the rules with title and channel; OK asks with No preselected and deletes the rule and its timers; without rules the list says "No series timers". `src/gui/record_setup.cpp:442`

## Streams in a recording
… → Recording → Audio streams (blue) or Data streams (2).

- **GUI-REC-09** Audio streams chooses whether the standard, the alternative and the AC3 sound are recorded; Data streams whether teletext and subtitles are. `src/gui/record_setup.cpp:364`

## Data storage
Main menu → System settings → Data storage.

- **GUI-DRIVE-01** The page lists: Apply settings (red), Switch off after (off, 5 to 60 minutes), Noise level (only where hdparm supports it), the drives, and the partitions to mount or unmount. `src/gui/hdd_menu.cpp:627`
- **GUI-DRIVE-02** Switch off after and Noise level reach the drives only with Apply settings. `src/gui/hdd_menu.cpp:627`
- **GUI-DRIVE-03** The drive that holds the system is not listed; without a drive the page says "No device found"; the drives are greyed out while a recording runs. `src/gui/hdd_menu.cpp:651`
- **GUI-DRIVE-04** A partition shows its label and file system, and the one for recordings has a mark; OK mounts or unmounts it. `src/gui/hdd_menu.cpp:682`
- **GUI-DRIVE-05** A partition is greyed out if a recording runs on it, if it belongs to the system, if the file system is not supported or without root rights. `src/gui/hdd_menu.cpp:682`
- **GUI-DRIVE-06** Mounting and unmounting stop a running timeshift. `src/gui/hdd_menu.cpp:514`
- **GUI-DRIVE-07** The open page is updated when a drive is plugged in or removed. `src/gui/hdd_menu.cpp:488`

## One drive
… → Data storage → a drive.

- **GUI-DRIVE-08** The page lists: check of each partition, file system for formatting, label (default "records"), Format. `src/gui/hdd_menu.cpp:582`
- **GUI-DRIVE-09** Format asks with No preselected; this question can only be answered at the device, not over the web interface. `src/gui/hdd_menu.cpp:721`
- **GUI-DRIVE-10** Formatting shows its progress; with the default label it creates directories for films, pictures, EPG, music, logos, plugins and games, and then asks whether to use the drive for recordings. `src/gui/hdd_menu.cpp:749`
- **GUI-DRIVE-11** The check unmounts the partition, shows its progress, keeps the result until OK, Back or the menu timeout (`timing.menu`), and mounts it again. `src/gui/hdd_menu.cpp:765`

## A drive is plugged in or removed
Plug a drive in or out at any time.

- **GUI-DRIVE-12** A new drive is mounted and "Device ready to use" is shown for three seconds; a removed drive gives a hint too. `src/gui/hdd_menu.cpp:348`
- **GUI-DRIVE-13** If the drive is writable, has at least 1 GB and no recording runs, "Use device for recording?" follows with No preselected; Yes sets the directory "movies" on it as recording directory and saves. `src/gui/hdd_menu.cpp:383`
- **GUI-DRIVE-14** The first suitable drive becomes the recording drive without a question, an internal one before a USB one. `src/gui/hdd_menu.cpp:286`
- **GUI-DRIVE-15** A drive that cannot be mounted gives one hint only. `src/gui/hdd_menu.cpp:344`
- **GUI-DRIVE-16** Events of drives wait while a drive is formatted or checked. `src/gui/hdd_menu.cpp:472`
- **GUI-DRIVE-17** Unmounting a DVD opens the tray. `src/gui/hdd_menu.cpp:240`

## Front panel
Main menu → System settings → Front panel.

- **GUI-DISP-01** With a text display the page lists: contents of the info line, scroll long text, show when the remote is locked, LCD4Linux support (blue). `src/gui/vfd_setup.cpp:195`
- **GUI-DISP-02** With a display of up to four digits it lists only the info line (channel number or clock) and LCD4Linux support. `src/gui/vfd_setup.cpp:227`
- **GUI-DISP-03** LCD4Linux support is greyed out when the program lcd4linux is not installed. `src/gui/vfd_setup.cpp:245`

## LCD4Linux support
… → Front panel → LCD4Linux support (blue).

- **GUI-DISP-04** The page lists: support off, automatic or on (red), Type of the display (green), Setup of the type (yellow), Directory of the channel logos (1), Weather (2), Analog clock in standby (3), Convert umlauts (4). `src/gui/lcd4l_setup.cpp:186`
- **GUI-DISP-05** Switching the support starts or stops the display at once with a short hint; type, style and brightness work when the page is left. `src/gui/lcd4l_setup.cpp:250`
- **GUI-DISP-06** Weather is greyed out while weather is off in the online services, the analog clock when its pictures are missing. `src/gui/lcd4l_setup.cpp:217`
- **GUI-DISP-07** Setup of the type lists: style, own style for radio, brightness, brightness in standby (greyed out when standby is disabled). `src/gui/lcd4l_setup.cpp:307`

## Multimedia settings
Main menu → System settings → Multimedia.

- **GUI-MSET-01** The page lists: Web TV (red), Web radio (green), XMLTV (yellow), Audio player and internet radio (1), Picture viewer (2), My recordings (3), Widevine CDM (4), playing time in the front display (only with at least eight characters), number of repeats at the end of a file (1 to 10). `src/gui/mediaplayer_setup.cpp:94`
- **GUI-MSET-02** The marked entry is remembered until Neutrino ends. `src/gui/mediaplayer_setup.cpp:85`
- **GUI-MSET-03** Audio player lists: order of artist and title, follow the running title, search by name with the digits, repeat all, show the playlist, cover as screensaver, high priority, start directory; for internet radio: start automatically, read SHOUTcast titles, directory of the stream ripper. `src/gui/audioplayer_setup.cpp:117`
- **GUI-MSET-04** Picture viewer lists: scaling, seconds per picture in the slide show (0 to 999), start directory. `src/gui/pictureviewer_setup.cpp:103`

## Web TV and web radio
… → Multimedia → Web TV (red) or Web radio (green).

- **GUI-MSET-05** Web TV lists: Resolution (1), Restarts after an interruption (0 to 3) (2), DNS diagnostics (3), Share tuners with other boxes (4), Load files automatically (5), then the lists; Web radio has only Load files automatically (1) and the lists. `src/gui/webchannels_setup.cpp:249`
- **GUI-MSET-06** Files loaded automatically are listed greyed out, the user's own files and addresses below them. `src/gui/webchannels_setup.cpp:284`
- **GUI-MSET-07** A new resolution restarts a running web channel at once. `src/gui/webchannels_setup.cpp:360`
- **GUI-MSET-08** OK on an own entry changes it: an address in the on-screen keyboard, a file in the file browser. `src/gui/webchannels_setup.cpp:108`
- **GUI-MSET-09** Green adds a file (xml, tv, m3u, m3u8) from the file browser. `src/gui/webchannels_setup.cpp:223`
- **GUI-MSET-10** Yellow adds an address typed in the on-screen keyboard, which starts with a template. `src/gui/webchannels_setup.cpp:224`
- **GUI-MSET-11** Red removes the marked own entry without a question. `src/gui/webchannels_setup.cpp:222`
- **GUI-MSET-12** Blue closes all menus and loads the web channels again. `src/gui/webchannels_setup.cpp:225`
- **GUI-MSET-13** Leaving the page after a change shows a hint and loads the channel lists again. `src/gui/webchannels_setup.cpp:302`

## XMLTV
… → Multimedia → XMLTV (yellow).

- **GUI-MSET-14** The page lists the user's XMLTV files and addresses; green adds an .xml file, yellow an address, red removes the marked entry without a question, blue closes all menus and reads them again. `src/gui/xmltv_setup.cpp:153`
- **GUI-MSET-15** OK changes the marked entry; changes are read when the page is left. `src/gui/xmltv_setup.cpp:164`

## Widevine CDM
… → Multimedia → Widevine CDM (4).

- **GUI-MSET-16** The page has Widevine on/off, a line with the installed version, Install or update from Google (red) and Remove (green); the actions are greyed out while Widevine is off. `src/gui/widevine_setup.cpp:165`
- **GUI-MSET-17** Switching it on without a CDM asks whether to install it, and with an older one whether to update it; Yes is preselected. `src/gui/widevine_setup.cpp:111`
- **GUI-MSET-18** Remove asks with No preselected and also switches Widevine off. `src/gui/widevine_setup.cpp:151`

## Assistant settings
In the window of the assistant, not from the settings menu.

- **GUI-MSET-19** The page lists: language model (Claude or compatible with OpenAI), its API key, model and effort, or address, API key and model, then MCP servers (red), Voice input (green), This box as MCP server (yellow). `src/gui/assistant_setup.cpp:140`
- **GUI-MSET-20** API keys and tokens are shown as stars. `src/gui/assistant_setup.cpp:98`
- **GUI-MSET-21** MCP servers lists the servers with digits; each has a name, an address and a token. `src/gui/assistant_setup.cpp:284`
- **GUI-MSET-22** Voice input has the address, the API key, the model, the language and the microphone. `src/gui/assistant_setup.cpp:168`
- **GUI-MSET-23** This box as MCP server has on/off, the address, the access token, the public address and "Sign out all clients" (red); switching it on for the first time creates the token. `src/gui/assistant_setup.cpp:249`
- **GUI-MSET-24** "Sign out all clients" works without a question and shows a hint for two seconds. `src/gui/assistant_setup.cpp:127`

## Setup tuner
Main menu → Installation (service) → Setup tuner (red).

- **GUI-SCAN-01** The page lists one entry per tuner with its mode (red, green, yellow, blue for the first four), tuners used by another program as "Busy", then Tune timeout, Tune retries, Different tuners for the same transponder, and with satellite Motor settings. `src/gui/scan_setup.cpp:829`
- **GUI-SCAN-02** The tuners are greyed out while a recording runs. `src/gui/scan_setup.cpp:827`
- **GUI-SCAN-03** OK on a busy tuner shows a message with its name and an explanation. `src/gui/scan_setup.cpp:471`
- **GUI-SCAN-04** Motor settings has: direction and value of the latitude and of the longitude, number of repeats of the USALS command (0 is off). `src/gui/scan_setup.cpp:880`
- **GUI-SCAN-05** Leaving the page saves the tuner setup; if a mode, a master or a DiSEqC type was changed, the tuners are set up again and the current channel is tuned again. `src/gui/scan_setup.cpp:922`

## One tuner
… → Setup tuner → a tuner.

- **GUI-SCAN-06** Every tuner has a mode (red): unused or independent; a satellite tuner also master, and loop or twin when another tuner of the same kind is a master. `src/gui/scan_setup.cpp:1038`
- **GUI-SCAN-07** The mode is greyed out with a single tuner and on a tuner that others are linked to. `src/gui/scan_setup.cpp:1032`
- **GUI-SCAN-08** A hybrid tuner also has Operation mode (hybrid, cable, terrestrial, satellite, as far as it supports them), and a terrestrial one 5 V supply for the antenna. `src/gui/scan_setup.cpp:1051`
- **GUI-SCAN-09** A satellite tuner lists: Master (green), DiSEqC or Unicable (1), DiSEqC repeats (0 to 2), Order of the DiSEqC commands (2), Select satellites (3), Setup of satellite inputs and LNB (4), Unicable settings (5), Motor settings (blue). `src/gui/scan_setup.cpp:1069`
- **GUI-SCAN-10** On a linked tuner only Master stays active, on a twin also the DiSEqC type; an unused tuner has only its mode. `src/gui/scan_setup.cpp:1977`
- **GUI-SCAN-11** Repeats are active only from Mini-DiSEqC to Advanced, the order only with DiSEqC 1.1 and Advanced, Unicable settings only with Unicable. `src/gui/scan_setup.cpp:1956`
- **GUI-SCAN-12** Select satellites shows on/off for each satellite, and the entry shows "chosen/all" as soon as the list is left. `src/gui/scan_setup.cpp:1116`
- **GUI-SCAN-13** Setup of satellite inputs and LNB lists the chosen satellites with input and motor position; without a chosen satellite it does not open. `src/gui/scan_setup.cpp:1258`
- **GUI-SCAN-14** A satellite has: DiSEqC input, committed and uncommitted input (only Advanced), motor position (0 to 64), use USALS, and the three LNB frequencies; with Unicable it has the Unicable input and the LNB frequencies. `src/gui/scan_setup.cpp:1453`
- **GUI-SCAN-15** Unicable settings has: channel number (0 to 7, with Unicable 2 0 to 31), frequency, PIN (0 to 255 or off). `src/gui/scan_setup.cpp:1192`
- **GUI-SCAN-16** Motor settings of the tuner has: speed of the motor, 18 V while it moves, USALS for all, swap east and west, Satellite finder (blue). `src/gui/scan_setup.cpp:1129`

## Satellite finder menu
… → a tuner → Motor settings (blue) → Satellite finder (blue).

- **GUI-SCAN-17** The page has: satellite (red), Select transponder (green), the values of the transponder, Satellite finder (yellow, greyed out while a recording runs). `src/gui/scan_setup.cpp:1396`

## Satellite finder
… → Satellite finder menu → Satellite finder (yellow).

- **GUI-SCAN-18** The screen tunes to the chosen transponder, stops the TV picture and shows signal strength and quality all the time. `src/gui/motorcontrol.cpp:143`
- **GUI-SCAN-19** Left or 1 drives the motor west, right or 3 drives it east. `src/gui/motorcontrol.cpp:187`
- **GUI-SCAN-20** Up or volume up raises the number of the motor position, down or volume down lowers it to 1 at least. `src/gui/motorcontrol.cpp:285`
- **GUI-SCAN-21** Red or 2 stops the motor. `src/gui/motorcontrol.cpp:195`
- **GUI-SCAN-22** Green or 5 stores the current direction under the position number; if the number was changed and another satellite uses it, a question with No preselected comes first. `src/gui/motorcontrol.cpp:239`
- **GUI-SCAN-23** Yellow or 7 drives to the position number. `src/gui/motorcontrol.cpp:263`
- **GUI-SCAN-24** 6 makes the step bigger (up to 127), 9 makes it smaller (1 at least). `src/gui/motorcontrol.cpp:250`
- **GUI-SCAN-25** Blue changes the kind of movement: by steps, until the signal is best, without end, by time. `src/gui/motorcontrol.cpp:297`
- **GUI-SCAN-26** In the mode "until the signal is best" the motor stops when the signal gets weaker again after it has grown. `src/gui/motorcontrol.cpp:161`
- **GUI-SCAN-27** Info or help reads the name and the position of the satellite from the broadcast and shows them. `src/gui/motorcontrol.cpp:305`
- **GUI-SCAN-28** OK or 0 changes between the user menu and the installer menu of this screen. `src/gui/motorcontrol.cpp:180`
- **GUI-SCAN-29** In the installer menu 4 sets the west limit, 6 the east limit, green or 5 switches the limits off, 8 switches them on, yellow or 7 drives to the reference position, 9 computes the positions again. `src/gui/motorcontrol.cpp:207`
- **GUI-SCAN-30** Back leaves the screen, Menu closes all menus; the screen has no timeout. `src/gui/motorcontrol.cpp:150`

## Service scan
Main menu → Installation (service) → Service scan (green).

- **GUI-SCAN-31** The page has one part for each kind of tuner: satellite with Automatic scan (red), Automatic scan of several satellites (green), Manual scan (yellow); cable with Automatic scan, Manual scan, Cable scan; terrestrial with Automatic scan and Manual scan. `src/gui/scan_setup.cpp:614`
- **GUI-SCAN-32** Below stand: which services to look for (TV and radio, TV, radio, all), what happens to the bouquets (erase, leave, update), write names into the bouquets (never, favourites, providers, both). `src/gui/scan_setup.cpp:724`
- **GUI-SCAN-33** With a single tuner that is not for satellite the page also has the tuner options, because Setup tuner is missing then. `src/gui/scan_setup.cpp:713`
- **GUI-SCAN-34** Automatic scan has: satellite or provider (red), Network ID (cable only), use the NIT, only free channels, use the PIDs from the scan, reset the channel numbers, Start scan (green). `src/gui/scan_setup.cpp:1663`
- **GUI-SCAN-35** Automatic scan of several satellites has a page with on/off for each satellite that a tuner is set up for (red), and all are scanned one after the other. `src/gui/scan_setup.cpp:1560`
- **GUI-SCAN-36** Manual scan has: satellite or provider (red), Select transponder (blue), all values of the transponder, the same options, Test signal (yellow), Start scan (green). `src/gui/scan_setup.cpp:1543`
- **GUI-SCAN-37** The manual values start with those of the channel that was running when the menu was opened. `src/gui/scan_setup.cpp:2064`
- **GUI-SCAN-38** Select transponder lists the known transponders with the current one marked; OK takes its values over; without a transponder an error is shown for two seconds. `src/gui/scan_setup.cpp:2166`
- **GUI-SCAN-39** Cable scan has: provider (red), Network ID, Select transponder (blue), delivery system, frequency, symbol rate, modulation, use logical numbers, prefer HD channels, Start scan (green). `src/gui/scan_setup.cpp:1715`
- **GUI-SCAN-40** Choosing a cable provider with a known Network ID fills it in. `src/gui/scan_setup.cpp:2008`
- **GUI-SCAN-41** "Use logical numbers" is active only with "keep channel numbers", and "prefer HD channels" only with logical numbers. `src/gui/scan_setup.cpp:1750`
- **GUI-SCAN-42** Start scan and Test signal are greyed out while a recording runs. `src/gui/scan_setup.cpp:1548`

## Running scan
… → Start scan.

- **GUI-SCAN-43** The scan ends an automatic timeshift, the TV picture and PiP, and shows satellite, transponders, frequency, provider, channel, the numbers of TV, radio and data services, and the signal. `src/gui/scan.cpp:216`
- **GUI-SCAN-44** Back asks whether to abort with No preselected; the scan goes on while the question is open. `src/gui/scan.cpp:359`
- **GUI-SCAN-45** In a manual scan without the NIT Back does nothing. `src/gui/scan.cpp:356`
- **GUI-SCAN-46** Volume keys work during the scan, and left and right too if they are set to volume in live TV. `src/gui/scan.cpp:527`
- **GUI-SCAN-47** At the end the title says finished, canceled or failed, and the window stays until any key is pressed; then the last channel is tuned again. `src/gui/scan.cpp:377`
- **GUI-SCAN-48** The front display shows "scan: done/all". `src/gui/scan.cpp:429`

## Test signal
… → Manual scan → Test signal (yellow).

- **GUI-SCAN-49** The window tunes to the transponder and shows the signal until a key is pressed. `src/gui/scan.cpp:350`
- **GUI-SCAN-50** Up or right tunes to the known transponder with the next higher frequency, down or left to the next lower one; at the ends nothing happens. `src/gui/scan.cpp:342`

## Bouquet editor: bouquets
Main menu → Installation (service) → Bouquet editor (blue).

- **GUI-BEDIT-01** The list shows all bouquets, with symbols for hidden, locked, has radio channels, has TV channels; bouquets without channels are grey. `src/gui/bedit/bouqueteditor_bouquets.cpp:114`
- **GUI-BEDIT-02** Up and down wrap around at the ends; the page keys (`key_pageup`, `key_pagedown`) stop at the first and last entry before they wrap. `src/gui/widget/listhelpers.cpp:47`
- **GUI-BEDIT-03** The keys for first and last entry (`key_list_start`, `key_list_end`, default none) jump there. `src/gui/bedit/bouqueteditor_bouquets.cpp:290`
- **GUI-BEDIT-04** OK opens the channels of the marked bouquet. `src/gui/bedit/bouqueteditor_bouquets.cpp:361`
- **GUI-BEDIT-05** Red deletes the marked bouquet after a question with No preselected. `src/gui/bedit/bouqueteditor_bouquets.cpp:412`
- **GUI-BEDIT-06** Green asks for a name and adds the new bouquet at the end; an empty name adds nothing. `src/gui/bedit/bouqueteditor_bouquets.cpp:426`
- **GUI-BEDIT-07** Yellow picks the marked bouquet up, up and down and the page keys move it, yellow or OK puts it down. `src/gui/bedit/bouqueteditor_bouquets.cpp:310`
- **GUI-BEDIT-08** While a bouquet is moved, Back, a digit or the timeout puts it back to its old place, and the other colour keys do nothing. `src/gui/bedit/bouqueteditor_bouquets.cpp:277`
- **GUI-BEDIT-09** Blue renames the marked bouquet; on the favourites bouquet it does nothing. `src/gui/bedit/bouqueteditor_bouquets.cpp:481`
- **GUI-BEDIT-10** Pause (or play/pause) hides the marked bouquet or shows it again. `src/gui/bedit/bouqueteditor_bouquets.cpp:329`
- **GUI-BEDIT-11** Stop locks the marked bouquet or unlocks it. `src/gui/bedit/bouqueteditor_bouquets.cpp:337`
- **GUI-BEDIT-12** The close key (`key_channelList_cancel`, default Back) or the menu timeout (`timing.menu`) leaves; after changes it asks whether to save, with Yes, No and Cancel and Yes preselected. `src/gui/bedit/bouqueteditor_bouquets.cpp:244`
- **GUI-BEDIT-13** Yes saves the bouquets, No reads the old ones again, both with a hint box; Cancel returns to the list. `src/gui/bedit/bouqueteditor_bouquets.cpp:251`
- **GUI-BEDIT-14** Without any channel list the message "No channels available" appears and the editor closes. `src/gui/bedit/bouqueteditor_bouquets.cpp:223`

## Bouquet editor: channels of a bouquet
… → Bouquet editor → OK on a bouquet.

- **GUI-BEDIT-15** The list shows the TV channels, or the radio channels if the bouquet has no TV channels; symbols mark scrambled, web and locked channels, channels that no longer exist are grey, and a box below shows satellite, transponder and provider. `src/gui/bedit/bouqueteditor_channels.cpp:236`
- **GUI-BEDIT-16** OK tunes to the marked channel and stays in the editor. `src/gui/bedit/bouqueteditor_channels.cpp:395`
- **GUI-BEDIT-17** Left and right open the previous or next bouquet and go around at the ends. `src/gui/bedit/bouqueteditor_channels.cpp:366`
- **GUI-BEDIT-18** TV and radio show the TV or the radio channels of the bouquet; the key for TV/radio (`key_tvradio_mode`) changes between them. `src/gui/bedit/bouqueteditor_channels.cpp:339`
- **GUI-BEDIT-19** Red removes the marked channel from the bouquet after a question with No preselected. `src/gui/bedit/bouqueteditor_channels.cpp:435`
- **GUI-BEDIT-20** Green opens the list of all channels to add some. `src/gui/bedit/bouqueteditor_channels.cpp:294`
- **GUI-BEDIT-21** Yellow picks the marked channel up and yellow or OK puts it down; Back, a digit or the timeout puts it back; left, right and TV/radio do nothing meanwhile. `src/gui/bedit/bouqueteditor_channels.cpp:302`
- **GUI-BEDIT-22** Blue renames the marked channel; an empty name brings back the name from the broadcast. `src/gui/bedit/bouqueteditor_channels.cpp:455`
- **GUI-BEDIT-23** Stop locks or unlocks the marked channel and moves on to the next one. `src/gui/bedit/bouqueteditor_channels.cpp:472`
- **GUI-BEDIT-24** The close key or the menu timeout returns to the bouquets without a question; the changes are saved or discarded there. `src/gui/bedit/bouqueteditor_channels.cpp:265`

## Bouquet editor: add channels
… → channels of a bouquet → green.

- **GUI-BEDIT-25** The list shows all TV or all radio channels in alphabetical order; those in the bouquet have a check mark. `src/gui/bedit/bouqueteditor_chanselect.cpp:101`
- **GUI-BEDIT-26** OK or green adds the marked channel to the bouquet or removes it, and moves on to the next one. `src/gui/bedit/bouqueteditor_chanselect.cpp:340`
- **GUI-BEDIT-27** Red changes the order: by name, frequency, satellite, channel number; the footer shows the current one. `src/gui/bedit/bouqueteditor_chanselect.cpp:305`
- **GUI-BEDIT-28** Back or the menu timeout returns to the bouquet. `src/gui/bedit/bouqueteditor_chanselect.cpp:261`

## Start wizard
The first start, when no language is stored yet or its file is missing.

- **GUI-WIZ-01** The wizard goes through: language, load or restore settings, video, OSD, network, question about the delivered channels, tuner setup, service scan. `src/gui/start_wizard.cpp:90`
- **GUI-WIZ-02** No menu closes by timeout during the wizard; afterwards the timeout from before is used again. `src/gui/start_wizard.cpp:76`
- **GUI-WIZ-03** Menu closes the page and skips all steps after it. `src/gui/start_wizard.cpp:103`
- **GUI-WIZ-04** The step with the settings offers only Load settings (red) and Restore system settings (green). `src/gui/settings_manager.cpp:196`
- **GUI-WIZ-05** With a satellite tuner and delivered channel lists it asks "Do you want to install channels for Astra 19.2°E?" with Yes preselected and 30 seconds to answer. `src/gui/start_wizard.cpp:148`
- **GUI-WIZ-06** A start picture is shown behind the pages. `src/gui/start_wizard.cpp:181`

## Information
Main menu → Information (info key), or Installation (service) → Information (info key).

- **GUI-INFO2-01** The page lists: Image info (red), Box info (green), Technical information about the channel (yellow, greyed out without a channel list), and plugins for this page. `src/gui/info_menue.cpp:106`
- **GUI-INFO2-02** Info or help opens Image info as well. `src/gui/info_menue.cpp:97`

## Image info
… → Information → Image info (red).

- **GUI-INFO2-03** The window shows image and version, system, kernel, date, Git version, version of libstb-hal, interfaces and home page, a small TV picture on the right, and the licence below. `src/gui/imageinfo.cpp:475`
- **GUI-INFO2-04** Red changes the text below between the licence and the build information. `src/gui/imageinfo.cpp:161`
- **GUI-INFO2-05** Green shows the privacy policy; without one the key has no label. `src/gui/imageinfo.cpp:179`
- **GUI-INFO2-06** Up, down, page up and page down scroll the text by a page. `src/gui/imageinfo.cpp:191`
- **GUI-INFO2-07** Texts are shown in the language of the OSD, in English if there is no translation. `src/gui/imageinfo.cpp:524`
- **GUI-INFO2-08** Any other key closes the window; Menu closes all menus; the favourites key closes them and opens the favourites; there is no timeout. `src/gui/imageinfo.cpp:197`

## Box info
… → Information → Box info (green).

- **GUI-INFO2-09** The window shows the model, the tuners, boot time, time, uptime, processor load with a curve, memory and swap, and each local file system with total, used, free and percent. `src/gui/dboxinfo.cpp:596`
- **GUI-INFO2-10** The file system for recordings has the record symbol, which is red while a recording runs. `src/gui/dboxinfo.cpp:778`
- **GUI-INFO2-11** The values are read again every five seconds. `src/gui/dboxinfo.cpp:138`
- **GUI-INFO2-12** Info or help changes boot time and uptime between the device and Neutrino. `src/gui/dboxinfo.cpp:180`
- **GUI-INFO2-13** Up, down, page up and page down scroll the tuner list, which shows six at a time. `src/gui/dboxinfo.cpp:159`
- **GUI-INFO2-14** File systems that do not fit on the screen are not shown and cannot be reached. `src/gui/dboxinfo.cpp:790`
- **GUI-INFO2-15** OK, Back or the menu timeout (`timing.menu`) closes the window; Menu closes all menus. `src/gui/dboxinfo.cpp:141`

## Software update
Main menu → Installation (service) → Software update.

- **GUI-UPD-01** On a device with boot slots the page lists: Online update (red), Local update (green), Boot slot (blue), Update settings (yellow), and plugins for this page. `src/gui/update_menue.cpp:105`
- **GUI-UPD-02** Both updates are greyed out while a recording runs; the online update also when its address file is missing. `src/gui/update_menue.cpp:99`

## Update settings
… → Software update → Update settings (yellow).

- **GUI-UPD-03** The page lists: directory for updates (red), file with the addresses (green, .conf or .urls), look for updates automatically. `src/gui/update_settings.cpp:176`
- **GUI-UPD-04** With the automatic search on, Neutrino looks at the start and then every six hours; no message appears on the screen. `src/gui/update_check.cpp:116`

## Online update
… → Software update → Online update (red).

- **GUI-UPD-05** The list shows the running version greyed out at the top and the images of each source below; the first image is marked. `src/gui/update.cpp:470`
- **GUI-UPD-06** If no source can be read, "Can't get update versioninfo!" is shown. `src/gui/update.cpp:551`
- **GUI-UPD-07** OK on an image shows its version and date and asks whether to download it, with Yes preselected. `src/gui/update.cpp:698`
- **GUI-UPD-08** After the download the checksum is compared; a wrong one gives "image has errors". `src/gui/update.cpp:768`
- **GUI-UPD-09** On a device with boot slots the download stops with a message if the directory for updates lies in memory. `src/gui/update.cpp:748`
- **GUI-UPD-10** Before writing it asks "Flash downloaded image?" with Yes preselected. `src/gui/update.cpp:776`

## Local update
… → Software update → Local update (green).

- **GUI-UPD-11** A file browser opens in the directory for updates; on a device with boot slots it shows only .zip files. `src/gui/update.cpp:646`
- **GUI-UPD-12** Before it goes on it warns that the version is not checked, with Yes preselected. `src/gui/update.cpp:696`

## Write an image into a slot
After the choice of an image, on a device with boot slots.

- **GUI-UPD-13** If a recording has started meanwhile, a message says so and nothing is written. `src/gui/update.cpp:250`
- **GUI-UPD-14** The list of slots shows for each slot the date of its image or "empty", "running" and "starts next"; the digits choose a slot, and empty slots can be chosen. `src/gui/update.cpp:172`
- **GUI-UPD-15** It asks before a slot is written, with No preselected; for a slot that is not running it then asks whether to start it afterwards, with No preselected. `src/gui/update.cpp:267`
- **GUI-UPD-16** These questions can only be answered at the device, not over the web interface. `src/gui/update.cpp:264`
- **GUI-UPD-17** Writing ends a running automatic timeshift and shows the step and the percentage. `src/gui/update.cpp:277`
- **GUI-UPD-18** Writing the running slot, or a slot that shall start, restarts the box; the TV is not switched off by CEC for this. `src/gui/update.cpp:287`
- **GUI-UPD-19** At the end a message says "Slot n is written", that there is no room, or why it failed; a downloaded file is deleted after success. `src/gui/update.cpp:298`

## Boot slot
… → Software update → Boot slot (blue).

- **GUI-UPD-20** The list shows the slots as above; empty ones are greyed out. `src/gui/update.cpp:203`
- **GUI-UPD-21** OK on another slot asks whether to restart the box with it, with No preselected; the question can only be answered at the device. `src/gui/update.cpp:214`
- **GUI-UPD-22** OK on the running slot does nothing, or asks whether to make it the boot slot again if another one is set to start next. `src/gui/update.cpp:205`

# Special keys and their way in the plan

Ways: (a) arrows, OK or Back on the same screen, (b) context menu with Menu, (c) quick menu or main menu, (d) on-screen keys, (e) only binds a key.
Items of a menu that also have a colour or a digit are not listed: the arrows reach them.

## Part 1: watching television, EPG, timers

| function | today (key, screen) | way with arrows, OK, Back, Menu | id(s) |
|---|---|---|---|
| Zap history | back, live TV | (c) quick menu, if Markus puts it there; still open | GUI-LIVE-11 |
| Last channel | 0, live TV | first entry of the zap history, as above; (d) on-screen digits | GUI-LIVE-09 |
| Channels of the transponder | configurable key, live TV | NO WAY IN THE PLAN: the quick menu does not name it | GUI-LIVE-12 |
| Number entry, digits in lists | 0-9, live TV, channel list, EPG plus | (d) on-screen digits; the lists reach the channel by arrows | GUI-LIVE-10, GUI-CHAN-20, GUI-EPG-56 |
| Letter jump, bouquet number, history place | 0-9, lists | (a) arrows reach the entry; (d) | GUI-CHAN-21, GUI-BOUQ-07, GUI-CHAN-59 |
| Delete a digit of the number | left | (a) is an arrow | GUI-CHAN-05 |
| Event list of the entered or shown channel | red, number entry, virtual zap | (b) channel list, Menu | GUI-CHAN-07, GUI-CHAN-69 |
| Page up/down, list start/end | page and list keys, lists | (a) arrows with wrap-around, slower | GUI-LIVE-06, GUI-CHAN-14 |
| Satellites, web, favourites, providers, all | sat, www, favourites, colour keys | (a) left and right in the bouquet list | GUI-LIVE-14, GUI-LIVE-15, GUI-LIVE-16, GUI-CHAN-32, GUI-BOUQ-04 |
| Event list | epg, live TV; red, channel list | (c) quick menu EPG; (b) channel list | GUI-LIVE-20, GUI-CHAN-23, GUI-USER-01 |
| EPG view | info twice; info, lists | (c) quick menu EPG; (a) OK in the event list; (b) in the other lists | GUI-INFO-04, GUI-CHAN-24, GUI-EPG-61, GUI-TIMER-08 |
| TV and radio | tv, radio | (c) main menu, item exists | GUI-LIVE-22 |
| Screenshot | games key | NO WAY IN THE PLAN: it must catch the open window, so no menu fits; (e) only binds a key | GUI-LIVE-24 |
| Timer list | timer, program; 0 in the event list | (c) main menu, item exists | GUI-LIVE-26, GUI-EPG-13 |
| Movie browser | video, play | (c) main menu, multimedia, item exists | GUI-LIVE-27, GUI-USER-05 |
| Record, stop recording | record, stop, live TV | (c) quick menu recording | GUI-LIVE-28, GUI-LIVE-29 |
| Record, stop, PiP of the marked channel | record, stop, play, channel list | (b) | GUI-CHAN-29, GUI-CHAN-30, GUI-CHAN-31 |
| Hold live TV, run on | pause, play | NO WAY IN THE PLAN: the quick menu names recording, not pause; OK is taken by the channel list | GUI-LIVE-30 |
| Back into the timeshift, return to live | rewind; stop, forward | NO WAY IN THE PLAN: (b) covers the player, not live TV that runs behind | GUI-LIVE-35, GUI-LIVE-34 |
| Picture format, 4:3 mode, video mode | configurable keys | settings, picture, item exists for the choice; the quick change has NO WAY IN THE PLAN: not named in the quick menu | GUI-LIVE-37 |
| AV input | aux | (c) main menu, item exists | GUI-LIVE-38, GUI-PIP-11 |
| Spoken output | help held | NO WAY IN THE PLAN for somebody who cannot see the menu: holding may only be a second way; the settings have an item | GUI-LIVE-41 |
| Zapping while moving | mute, channel list | (b) | GUI-CHAN-18 |
| Bouquet list | yellow, channel list | (b); (a) back, if the plan makes it a level above | GUI-CHAN-22 |
| Now, next, prime time; order; side panel | blue, green, channel list | (b) | GUI-CHAN-25, GUI-CHAN-27, GUI-CHAN-28 |
| Edit mode: delete, move, rename, add, lock, other bouquet | red, yellow, blue, green, stop, forward | (b) | GUI-CHAN-49, GUI-CHAN-50, GUI-CHAN-51, GUI-CHAN-52, GUI-CHAN-53, GUI-CHAN-54 |
| User menus of the colour keys | colour keys, play, audio | (c) for EPG, audio, teletext, PiP | GUI-USER-01, GUI-USER-02, GUI-USER-03, GUI-USER-04, GUI-USER-05, GUI-USER-06 |
| - AdZap | yellow menu; yellow, EPG view | NO WAY IN THE PLAN from live TV: only in user menus today, the quick menu does not name it | GUI-USER-03, GUI-EPG-43 |
| - Subchannels as a list, with director mode | yellow menu | left and right zap through them (a); the list with the director mode: NO WAY IN THE PLAN, the quick menu does not name it | GUI-USER-03, GUI-SUB-03 |
| - Remote lock, web resolution, add current channel to favourites | blue menu | favourites: (b) channel list; remote lock and web resolution: NO WAY IN THE PLAN, only in user menus today | GUI-USER-04 |
| - Clock on and off, plugins, games | blue menu | settings and main menu, items exist | GUI-USER-04 |
| AdZap: start once, start lasting | green, blue, its menu | (a) once: OK on the marked minutes; lasting: (b) | GUI-ADZAP-06, GUI-ADZAP-07 |
| Teletext | text | (c) quick menu | GUI-SUB-04 |
| Subtitles | sub, web TV | (c) quick menu | GUI-SUB-09 |
| Volume | volume | NO WAY IN THE PLAN: named nowhere; left and right only with `mode_left_right_key_tv` set to it | GUI-AUDIO-07, GUI-HBBTV-06 |
| Mute | mute | NO WAY IN THE PLAN: named nowhere | GUI-AUDIO-15, GUI-HBBTV-06 |
| Front display off in standby | mute, standby | NO WAY IN THE PLAN: no screen and no menu in standby | GUI-AUDIO-18 |
| Power menu, standby, shut down | power | (c) main menu, items exist; waking: OK | GUI-POWER-01, GUI-POWER-02, GUI-POWER-05 |
| Sleep timer | sleep | (c) main menu, item exists | GUI-POWER-21 |
| PiP on, off | yellow | (c) quick menu | GUI-PIP-01 |
| PiP swap, corners, adjust | next, configurable keys | (c) quick menu PiP, if it has these entries; adjusting has an item in the settings | GUI-PIP-02, GUI-PIP-03, GUI-PIP-04 |
| PiP size, undo while adjusting | volume, mute | size: (b), as the arrows move the picture here; undo: (a) back, which also closes | GUI-PIP-13, GUI-PIP-14 |
| HbbTV | red | (c) quick menu | GUI-HBBTV-01 |
| Colours, digits, media keys in HbbTV | these keys | (d) colours and digits; play, pause, stop, jumps: NO WAY IN THE PLAN, no on-screen media keys named | GUI-HBBTV-05 |
| Leave HbbTV | exit, home, power | (a) back at the start of an application; NO WAY IN THE PLAN where the application takes back for itself | GUI-HBBTV-07 |
| Event list: record, remind, sort, search | red, yellow, blue, green | (b) | GUI-EPG-08, GUI-EPG-12, GUI-EPG-07, GUI-EPG-15 |
| Event list: EPG plus | epg | (b); (c) quick menu EPG | GUI-EPG-14 |
| Event list: other channel | left, right | (a) | GUI-EPG-05 |
| Clear search history | mute | (b) | GUI-EPG-28 |
| EPG view: record, zap timer, film data, repeats, large text, poster, AdZap minutes | red, yellow, green, blue, help, cover key, page keys | (b), if the view gets a context menu; the plan names it for lists and the player only | GUI-EPG-41, GUI-EPG-42, GUI-EPG-45, GUI-EPG-48, GUI-EPG-49, GUI-EPG-47, GUI-EPG-44 |
| EPG plus: bouquet, actions, view mode, large text | green, yellow, red, blue, help | (b) | GUI-EPG-57, GUI-EPG-58, GUI-EPG-59, GUI-EPG-62 |
| Timer list: delete, new, reload, move to another box | red, green, yellow, play | (b); Menu opens the other boxes today, so that becomes an entry there | GUI-TIMER-05, GUI-TIMER-06, GUI-TIMER-07, GUI-TIMER-13 |
| Other boxes: delete, add, on/off | red, green, yellow | (b) | GUI-TIMER-29 |
| Unlock the remote | red, then menu | NO WAY IN THE PLAN: red comes first; needs another sequence, such as Menu and OK | GUI-IDLE-10 |
| Stream information: other view, encryption | colour keys, info | (a) left and right, or (b) | GUI-STREAM-03, GUI-STREAM-04 |

## Part 2: media, plugins, general widgets

| function | today (key, screen) | way with arrows, OK, Back, Menu | id(s) |
|---|---|---|---|
| Stop | stop, player | (a) Back ends playback | GUI-PLAY-12 |
| Pause, play | pause, play; OK only for recordings | (a) OK, if it is taken for all files; (b) context menu of the player | GUI-PLAY-13, GUI-PLAY-14 |
| Rewind, fast forward, slow motion | rewind, forward, player | (b) context menu of the player; (a) left/right jump instead | GUI-PLAY-16, GUI-PLAY-17 |
| Jumps by minutes, to start, middle, end | 1-9, player | (a) left/right with growing steps; (b) context menu of the player | GUI-PLAY-18, GUI-PLAY-19 |
| 10 second jumps | page up/down, player | (a) left/right | GUI-PLAY-20 |
| Go to a time | configurable key, player | (b) context menu of the player, then (d) digits | GUI-PLAY-22 |
| Repeat mode | configurable key, player | (b) context menu of the player | GUI-PLAY-23 |
| Next, previous file; playlist | quick zap keys, play, player | (b) context menu of the player | GUI-PLAY-24, GUI-PLAY-15, GUI-PLAY-64 |
| Time display | time key, player | (b) context menu of the player | GUI-PLAY-27 |
| Infobar, programme details | info, player | (a) up for recordings; (b) context menu of the player | GUI-PLAY-29 |
| Audio tracks, subtitles | green, sub, player | (a) down for recordings; (b) context menu of the player | GUI-PLAY-30, GUI-PLAY-31 |
| Bookmarks, titles, chapters | yellow, player | (b) context menu of the player | GUI-PLAY-32 |
| Cancel the coming jump | 0, player | (b) context menu of the player, but only 5 seconds are left to open it | GUI-MOVIE-06 |
| Save as cover | favourites key, player | (b) context menu of the player | GUI-PLAY-33 |
| Screenshot | games key, player | (b) context menu of the player for the film picture; a menu that is open cannot be taken this way | GUI-PLAY-34 |
| Plugin of the player | configurable key | (b) context menu of the player | GUI-PLAY-36 |
| Picture format, 4:3 mode | configurable keys | (b) context menu of the player | GUI-PLAY-37 |
| Key help of the player | help | (b) the context menu names the functions itself | GUI-PLAY-38 |
| User menus over a film | colour keys | (b) context menu of the player | GUI-PLAY-40 |
| Main menu over a film | menu | NO WAY IN THE PLAN: menu opens the context menu there; the main menu needs an entry in it | GUI-PLAY-39 |
| Timeshift: jump by minutes | rewind, forward, song keys | (a) left/right | GUI-PLAY-56 |
| Timeshift: keep as recording | record | (b) context menu of the player | GUI-PLAY-59 |
| Timeshift: programme list, teletext | epg, text | (b) context menu of the player | GUI-PLAY-60 |
| Mark films | play, movie browser | (b) context menu of the list | GUI-MOVIE-13 |
| Sort, filter, wall or list | red, green, yellow, movie browser | (b) context menu of the list | GUI-MOVIE-17, GUI-MOVIE-18, GUI-MOVIE-20 |
| Search for films, delete, film details | blue, mute, info, movie browser | item exists in the movie browser menu, so (b); the programme details of info are a text of their own | GUI-MOVIE-21, GUI-MOVIE-22, GUI-MOVIE-23 |
| Fetch or delete the cover | favourites key, movie browser | (b) context menu of the list | GUI-MOVIE-25 |
| Copy, cut, truncate | configurable keys, movie browser | item exists in the movie browser menu, so (b) | GUI-MOVIE-26 |
| Letter search | 1-9, movie browser; 0-9, file browser | (a) arrows reach the entry; (d) on-screen digits | GUI-MOVIE-27, GUI-FILE-12 |
| Key help of the lists | help, movie browser, picture viewer | (b) the context menu names the functions itself | GUI-MOVIE-24, GUI-PIC-08 |
| Stop, pause, wind, previous and next title | stop, pause, media and colour keys, left/right, audio player | (b) list entry or player; the three key pages are then not needed | GUI-MUSIC-06, GUI-MUSIC-07, GUI-MUSIC-09, GUI-MUSIC-14 |
| Remove, add, empty, shuffle, save the list | colour keys, audio player | (b) context menu of the list | GUI-MUSIC-08, GUI-MUSIC-11 |
| Jump by typed seconds | green, blue, audio player | (b), then (d) digits | GUI-MUSIC-10 |
| Go to title number or name; to the running title | 0-9, audio player | (a) arrows; (d); running title: (b) | GUI-MUSIC-12, GUI-MUSIC-13 |
| Network drives | menu, audio player and picture viewer | (b) an entry in the context menu; settings, network has the item | GUI-MUSIC-15 |
| Station lists, favourites, record a station | blue, favourites key, record, internet radio | (b) context menu of the list | GUI-MUSIC-24, GUI-MUSIC-26, GUI-MUSIC-28 |
| Add, remove, empty, slide show, sort, delete, unscaled | colour keys, 5, mute, 0, picture viewer | (b) context menu of the list | GUI-PIC-03, GUI-PIC-04, GUI-PIC-05, GUI-PIC-06, GUI-PIC-07, GUI-PIC-09 |
| Pause the slide show | blue, picture | (a) OK is free there; (b) | GUI-PIC-13 |
| Zoom and move the picture | 1-9, picture | NO WAY IN THE PLAN: arrows change the picture, and a context menu is closed after each step; needs a zoom mode in which the arrows move | GUI-PIC-12 |
| Search for servers again; play a folder; stop, skip | blue, play, yellow, stop, prev, next, UPnP browser | (b) context menu of the list | GUI-UPNP-04, GUI-UPNP-09, GUI-UPNP-10, GUI-UPNP-11 |
| Sort, filter, mark, play at once, delete | red, blue, yellow, play, mute, file browser | (b) context menu of the list | GUI-FILE-07, GUI-FILE-08, GUI-FILE-09, GUI-FILE-10, GUI-FILE-11 |
| Covers, order, details | green, yellow, info, games | (b) context menu of the list | GUI-GAME-07, GUI-GAME-06, GUI-GAME-08 |
| End a game | exit, running game | NO WAY IN THE PLAN: the program owns the remote and Back may belong to the game; it needs a key that Neutrino keeps | GUI-GAME-13 |
| On-screen keyboard in the terminal | red, terminal | NO WAY IN THE PLAN: the terminal is neither list nor player, Menu ends it and OK is Enter; a context menu would need a rule for it | GUI-PLUG-15 |
| Ctrl+C, Tab | green, yellow, terminal | NO WAY IN THE PLAN: as above; an attached keyboard has both | GUI-PLUG-16 |
| Scroll back | rewind, forward, terminal | NO WAY IN THE PLAN: as above; the arrows belong to the program | GUI-PLUG-17 |
| Speak, new conversation, settings | green, yellow, blue, assistant | (b) if the assistant's window counts as a list; settings: item exists in the settings | GUI-ASSIST-03, GUI-ASSIST-04, GUI-ASSIST-05 |
| Direct choice of an entry | colour keys, digits, every menu | (a) | GUI-WIDGET-06 |
| Hint line on and off | help, every menu | (a) item exists in the settings (user interface, menus) | GUI-WIDGET-10 |
| Numbers in steps of 10 | prev, next, menus | (a) left/right held; OK, then (d) digits | GUI-WIDGET-22 |
| Volume and mute | volume, mute, everywhere | NO WAY IN THE PLAN: no screen of the plan offers them; (e) only assigns a key that must exist | GUI-WIDGET-14 |
| Power, tv, radio | everywhere | (c) main menu, items exist (from a menu only after closing it) | GUI-WIDGET-14 |
| Yes, no, cancel | green, red, menu, message box | (a) left/right and OK | GUI-DIALOG-02 |
| Blank, dot, capitals, clear, insert, delete | colour keys, volume, text input with fixed characters | (a) up/down reach every character; clear and delete: (d) | GUI-DIALOG-16, GUI-DIALOG-17 |
| Letters by digits | 0-9, phone-pad input | (d) | GUI-DIALOG-18 |
| PIN | 0-9, PIN input | (d); up/down do not change a digit there today | GUI-DIALOG-19 |
| Save, blank, delete, clear, digits on the keyboard | red, green, rewind, yellow, digits | (a) save: OK in the text, blank and digits: keys on the screen; delete and clear: (d) | GUI-DIALOG-28, GUI-DIALOG-29, GUI-DIALOG-32, GUI-DIALOG-37 |
| Capitals, language layout of the keyboard | blue, menu | (d) if they become keys on the screen; menu can keep the layout as (b) | GUI-DIALOG-30, GUI-DIALOG-31, GUI-DIALOG-37 |

## Part 3: menus, settings pages, service

| function | today (key, screen) | way with arrows, OK, Back, Menu | id(s) |
|---|---|---|---|
| Add an own user menu | green, User menus | (b) context menu of the list | GUI-PERS-13 |
| Delete an own user menu | red, User menus | (b) context menu of the entry | GUI-PERS-14 |
| Insert a row in a user menu | green, editor of a user menu | (b) context menu of the list | GUI-PERS-18 |
| Remove a row in a user menu | red, editor of a user menu | (b) context menu of the entry | GUI-PERS-19 |
| Number of EPG events | info or help, EPG settings | NO WAY IN THE PLAN: a settings page has no context menu; an item on the page would do | GUI-SET-20 |
| Test the network | help, Network | NO WAY IN THE PLAN: a settings page has no context menu; an item on the page would do | GUI-NET-06 |
| Show the active network settings | info, Network | NO WAY IN THE PLAN: a settings page has no context menu; an item on the page would do | GUI-NET-07 |
| Forget a WLAN | yellow, WLAN | (b) context menu of the entry | GUI-NET-17 |
| Remove a Bluetooth device | yellow, Bluetooth | (b) context menu of the entry | GUI-NET-24 |
| Clear a network volume | mute, Mount network volume | (b) context menu of the entry | GUI-NET-37 |
| Add a web channel file | green, Web TV and Web radio | (b) context menu of the list | GUI-MSET-09 |
| Add a web channel address | yellow, Web TV and Web radio | (b) context menu of the list | GUI-MSET-10 |
| Remove a web channel list | red, Web TV and Web radio | (b) context menu of the entry | GUI-MSET-11 |
| Load the web channels again | blue, Web TV and Web radio | (b) context menu of the list | GUI-MSET-12 |
| Add, remove, read again XMLTV sources | green, yellow, red, blue, XMLTV | (b) context menu of the list | GUI-MSET-14 |
| Choose the corner to move | red and green, Screen setup | NO WAY IN THE PLAN: the arrows move the corner and OK saves; OK could go on to the second corner first | GUI-OSD-19 |
| Delete a bouquet | red, bouquet editor | (b) context menu of the entry | GUI-BEDIT-05 |
| Add a bouquet | green, bouquet editor | (b) context menu of the list | GUI-BEDIT-06 |
| Move a bouquet | yellow, bouquet editor | (b) context menu of the entry, then arrows and OK | GUI-BEDIT-07 |
| Rename a bouquet | blue, bouquet editor | (b) context menu of the entry | GUI-BEDIT-09 |
| Hide a bouquet | pause, bouquet editor | (b) context menu of the entry | GUI-BEDIT-10 |
| Lock a bouquet | stop, bouquet editor | (b) context menu of the entry | GUI-BEDIT-11 |
| Remove a channel from a bouquet | red, channels of a bouquet | (b) context menu of the entry | GUI-BEDIT-19 |
| Add channels to a bouquet | green, channels of a bouquet | (b) context menu of the list | GUI-BEDIT-20 |
| Move a channel | yellow, channels of a bouquet | (b) context menu of the entry, then arrows and OK | GUI-BEDIT-21 |
| Rename a channel | blue, channels of a bouquet | (b) context menu of the entry | GUI-BEDIT-22 |
| Lock a channel | stop, channels of a bouquet | (b) context menu of the entry | GUI-BEDIT-23 |
| TV or radio channels of a bouquet | tv, radio, TV/radio key, channels of a bouquet | (b) context menu of the list | GUI-BEDIT-18 |
| Order of the channels to add | red, add channels | (b) context menu of the list | GUI-BEDIT-27 |
| Stop the motor | red or 2, satellite finder | NO WAY IN THE PLAN: the arrows and OK are taken, and the screen is no list | GUI-SCAN-21 |
| Store the motor position | green or 5, satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-22 |
| Drive to a motor position | yellow or 7, satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-23 |
| Size of a step | 6 and 9, satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-24 |
| Kind of movement | blue, satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-25 |
| Name of the satellite | info or help, satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-27 |
| Limits, reference position, compute positions | 4 to 9, green, yellow, installer menu of the satellite finder | NO WAY IN THE PLAN: as above | GUI-SCAN-29 |
| Licence or build information | red, Image info | NO WAY IN THE PLAN: a text window has no context menu; OK closes it today | GUI-INFO2-04 |
| Privacy policy | green, Image info | NO WAY IN THE PLAN: as above | GUI-INFO2-05 |
| Uptime of the device or of Neutrino | info or help, Box info | NO WAY IN THE PLAN: an information window has no context menu; both values could be shown | GUI-INFO2-12 |

# Functions without a way in the plan

The plan needs a decision for each of these.

- Channels of the transponder (today: configurable key, live TV): the quick menu does not name it. GUI-LIVE-12
- Screenshot (today: games key): it must catch the open window, so no menu fits; (e) only binds a key. GUI-LIVE-24
- Hold live TV, run on (today: pause, play): the quick menu names recording, not pause; OK is taken by the channel list. GUI-LIVE-30
- Back into the timeshift, return to live (today: rewind; stop, forward): (b) covers the player, not live TV that runs behind. GUI-LIVE-35, GUI-LIVE-34
- Picture format, 4:3 mode, video mode (today: configurable keys): settings, picture, an item exists for the choice, but no quick change. GUI-LIVE-37
- Spoken output (today: help held): holding may only be a second way; the settings have an item. GUI-LIVE-41
- AdZap (today: yellow menu; yellow, EPG view): only in user menus today, the quick menu does not name it. GUI-USER-03, GUI-EPG-43
- Subchannels as a list, with director mode (today: yellow menu): left and right zap through them (a); the list with the director mode: the quick menu does not name it. GUI-USER-03, GUI-SUB-03
- Remote lock, web resolution, add current channel to favourites (today: blue menu): favourites: (b) channel list; remote lock and web resolution: only in user menus today. GUI-USER-04
- Volume (today: volume): named nowhere; left and right only with `mode_left_right_key_tv` set to it. GUI-AUDIO-07, GUI-HBBTV-06
- Mute (today: mute): named nowhere. GUI-AUDIO-15, GUI-HBBTV-06
- Front display off in standby (today: mute, standby): no screen and no menu in standby. GUI-AUDIO-18
- Colours, digits, media keys in HbbTV (today: these keys): (d) colours and digits; play, pause, stop, jumps: no on-screen media keys named. GUI-HBBTV-05
- Leave HbbTV (today: exit, home, power): (a) back at the start of an application; no way where the application takes Back for itself. GUI-HBBTV-07
- Unlock the remote (today: red, then menu): red comes first; needs another sequence, such as Menu and OK. GUI-IDLE-10
- Main menu over a film (today: menu): menu opens the context menu there; the main menu needs an entry in it. GUI-PLAY-39
- Zoom and move the picture (today: 1-9, picture): arrows change the picture, and a context menu is closed after each step; needs a zoom mode in which the arrows move. GUI-PIC-12
- End a game (today: exit, running game): the program owns the remote and Back may belong to the game; it needs a key that Neutrino keeps. GUI-GAME-13
- On-screen keyboard in the terminal (today: red, terminal): the terminal is neither list nor player, Menu ends it and OK is Enter; a context menu would need a rule for it. GUI-PLUG-15
- Ctrl+C, Tab (today: green, yellow, terminal): as above; an attached keyboard has both. GUI-PLUG-16
- Scroll back (today: rewind, forward, terminal): as above; the arrows belong to the program. GUI-PLUG-17
- Volume and mute (today: volume, mute, everywhere): no screen of the plan offers them; (e) only assigns a key that must exist. GUI-WIDGET-14
- Number of EPG events (today: info or help, EPG settings): a settings page has no context menu; an item on the page would do. GUI-SET-20
- Test the network (today: help, Network): a settings page has no context menu; an item on the page would do. GUI-NET-06
- Show the active network settings (today: info, Network): a settings page has no context menu; an item on the page would do. GUI-NET-07
- Choose the corner to move (today: red and green, Screen setup): the arrows move the corner and OK saves; OK could go on to the second corner first. GUI-OSD-19
- Stop the motor (today: red or 2, satellite finder): the arrows and OK are taken, and the screen is no list. GUI-SCAN-21
- Store the motor position (today: green or 5, satellite finder): as above. GUI-SCAN-22
- Drive to a motor position (today: yellow or 7, satellite finder): as above. GUI-SCAN-23
- Size of a step (today: 6 and 9, satellite finder): as above. GUI-SCAN-24
- Kind of movement (today: blue, satellite finder): as above. GUI-SCAN-25
- Name of the satellite (today: info or help, satellite finder): as above. GUI-SCAN-27
- Limits, reference position, compute positions (today: 4 to 9, green, yellow, installer menu of the satellite finder): as above. GUI-SCAN-29
- Licence or build information (today: red, Image info): a text window has no context menu; OK closes it today. GUI-INFO2-04
- Privacy policy (today: green, Image info): as above. GUI-INFO2-05
- Uptime of the device or of Neutrino (today: info or help, Box info): an information window has no context menu; both values could be shown. GUI-INFO2-12
- Open decision of the plan: zap history and last channel in the quick menu. GUI-LIVE-11, GUI-LIVE-09

# Decided against

No parental lock in the new program (2026-12-22). The age rating is still shown in the programme info and for recordings.

- Not taken over: GUI-CHAN-62 to 65, GUI-MOVIE-30, GUI-MOVIE-53, GUI-MENU-19, GUI-LOCK-01 to 03, GUI-BEDIT-11.
- Taken over without the lock and its PIN: GUI-CHAN-40, GUI-CHAN-47, GUI-POWER-18, GUI-MOVIE-52, GUI-BEDIT-01, GUI-BEDIT-15.
- Core: BOU-10 is not taken over, PWR-29 without the PIN. BOU-09 and REC-37 stay: the files keep the lock of a bouquet and the age.
- The PIN for menu entries (GUI-PERS) is a question of its own, still open.

# Left out

- Coolstream (HAVE_CST_HARDWARE) and code for armbox and mipsbox only.
- Quad PiP.
- CI modules: the CI items in user menus, bouquet menu and main menu.
- Test menu and GraphLCD.
- `src/gui/streaminfo1.cpp`: not built, `streaminfo2.cpp` takes its place.
- The keys inside the teletext (lib/libtuxtxt): only its start is in this part.
- Code for Coolstream, armbox and mipsbox only models, GraphLCD, opkg menus and their shell window, test menu
- Bookmark list of its own (bookmarkmanager.cpp): the code is switched off
- Weather window on the screen: nothing opens it
- Search for advertising by halving steps and stream info on red in the player, pictures from the audio player: switched off
- Mount chooser, record icon box and the bar with previous/next: no window of their own here
- Start and end scripts of the players (movieplayer.start and others): not visible
- Items for HDMI input, SCART, analog video output, colour sliders, SD OSD, zapping mode, HDMI colorimetry, automatic video modes (hardware of other boxes).
- Conditional access menu, CI modules and the CA items of the streaming page.
- Fan, processor frequency, display brightness, LED and backlight menus (hardware of other boxes).
- Coolstream info and other items for Coolstream only.
- MTD flashing: expert functions, reading and writing partitions, flashing of .img files; extended update with a settings backup (update_ext.cpp).
- opkg menus, test menu, GraphLCD, quad PiP, fast scan.
- Entry of API keys for weather, TMDb, OMDb, SHOUTcast and YouTube (not built in).
- Network mounts and network services inside the network menu (not built in or not reachable).
- Plugin page of the personalization and the own window with build information (not reachable).
- Helpers without a screen of their own: src/gui/components, the Lua bindings, osd_helpers, sixel, remote_*.
