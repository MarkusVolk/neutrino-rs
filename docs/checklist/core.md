# Core: rules of the old program

Paths are relative to ~/git/neutrino (commit af3507d76); `hal:` is ~/git/libstb-hal. `unit`: testable with made-up data, `box`: needs hardware, `question`: looks accidental, decide before keeping it.

## Timers: storage, firing, repeats

- **TIM-01** `unit`: When a timer file of the old program is read, then these numbers keep their meaning: types SHUTDOWN 1, ZAPTO 3, STANDBY 4, RECORD 5, REMIND 6, SLEEPTIMER 7, EXEC_PLUGIN 8, IMMEDIATE_RECORD 9, REMOTEBOX 10 (2 is unused); states SCHEDULED 0, PREANNOUNCE 1, ISRUNNING 2, HASFINISHED 3, TERMINATED 4; repeats ONCE 0, DAILY 1, WEEKLY 2, BIWEEKLY 3, FOURWEEKLY 4, MONTHLY 5, BYEVENTDESCRIPTION 6, WEEKDAYS 0x100 with Monday to Sunday as bits 9 to 15. — `lib/timerdclient/timerdtypes.h:49-82`
- **TIM-02** `unit`: When audio tracks of a recording are chosen, then the mask is CONF 0 (take the setting), STD 1, ALT 2, AC3 4, ALL 0xFF. — `lib/timerdclient/timerdtypes.h:40-44`
- **TIM-03** `unit`: When texts are handed to a timer, then reminder text is limited to 31 bytes, plugin name 256, recording directory 1025, title 51, each with the closing zero. — `lib/timerdclient/timerdtypes.h:35-38`
- **TIM-04** `unit`: When a timer is written, then the keys per id are EVENT_TYPE_, EVENT_STATE_, PREVIOUS_STATE_, EVENT_REPEAT_, ANNOUNCE_TIME_, ALARM_TIME_, STOP_TIME_, REPEAT_COUNT_; the list of ids is IDS. — `src/timerd/timermanager.cpp:1286-1321`
- **TIM-05** `unit`: When a record timer is written or read, then it also has EVENT_INFO_EPG_ID_, EVENT_INFO_EPG_STARTTIME_, EVENT_INFO_CHANNEL_ID_, EVENT_INFO_APIDS_, REC_DIR_, EPG_TITLE_, EPG_TITLE_GIVEN_ (missing: false), RECORDING_SAFETY_ (missing: true), EPG_AUTO_ADJUST_ (missing: true). — `src/timerd/timermanager.cpp:1431-1460,1520-1543`
- **TIM-06** `question` `unit`: When times are written, then they are 32 bit integers, which end in January 2038. — `src/timerd/timermanager.cpp:1286-1321`
- **TIM-07** `unit`: When no timer file exists, then lead and lag time are 300 s each and the file is written; when the file exists without EXTRA_TIME_START and EXTRA_TIME_END, then both are 0. — `src/timerd/timermanager.cpp:893-908`
- **TIM-08** `unit`: When the timer loop runs, then its passes are aligned to every 20 s of the clock. — `src/timerd/timermanager.cpp:236,375`
- **TIM-09** `unit`: When an added timer is already due (announce or alarm not after now), then the loop is woken at once instead of at the next 20 s mark; the same on removing or stopping one. — `src/timerd/timermanager.cpp:421-425,429-467`
- **TIM-10** `unit`: When the clock is not valid yet, then no timer is loaded or fired; it is looked at again every 5 s and the timers are loaded once it is valid. — `src/timerd/timermanager.cpp:239-252`
- **TIM-11** `unit`: When several things are due in one pass, then the order is recordings that end (so that their tuner is free), announce, fire, other stops, then reschedule or delete. — `src/timerd/timermanager.cpp:269-353`
- **TIM-12** `unit`: When a timer has no announce time (0), then it is never announced and still fires at its alarm time; a timer is announced only from SCHEDULED and fires from SCHEDULED or PREANNOUNCE. — `src/timerd/timermanager.cpp:269-315`
- **TIM-13** `unit`: When a timer without stop time has fired, then it is finished at once. — `src/timerd/timermanager.cpp:315`
- **TIM-14** `unit`: When a finished timer repeats and its repeat count is not 1, then it is rescheduled; otherwise it is terminated and deleted. — `src/timerd/timermanager.cpp:329-351`
- **TIM-15** `unit`: When the repeat count is 0, then the timer repeats without end; otherwise it goes down by one per reschedule, also when that skips several missed dates. — `src/timerd/timermanager.cpp:1235`
- **TIM-16** `unit`: When a repeat cannot be stepped (by event description, weekdays with no day set), then it becomes ONCE on adding and on changing, and the timer ends at its reschedule. — `src/timerd/timermanager.cpp:409-412,530-533,1141-1147`
- **TIM-17** `unit`: When a timer is rescheduled, then it moves by its step until the alarm is later than now: daily 1 day, weekly 7, biweekly 14, fourweekly 28 days, monthly 1 month, weekdays to the next set day. — `src/timerd/timermanager.cpp:1153-1232`
- **TIM-18** `unit`: When summer time begins or ends between two dates, then the alarm keeps its local wall clock time, and announce and stop time move by the same difference as the alarm. — `src/timerd/timermanager.cpp:1155-1232`
- **TIM-19** `question` `unit`: When a monthly timer is set on the 31st, then a shorter month carries it into the next one (31 January, 3 March) and it stays on the later day from then on. — `src/timerd/timermanager.cpp:1155-1232`
- **TIM-20** `unit`: When timers are loaded, then one whose alarm or stop is still ahead is kept, an old repeating one is rescheduled, an old single one is dropped. — `src/timerd/timermanager.cpp:671-890`
- **TIM-21** `unit`: When a planned single recording was running at the last exit and its stop time is still ahead, then it starts again; an immediate recording or timeshift does not. — `src/timerd/timermanager.cpp:788-815`
- **TIM-22** `unit`: When a timer is deleted by id while it runs, then its stop is sent first. — `src/timerd/timermanager.cpp:429-443`
- **TIM-23** `unit`: When a timer is changed, then a stop time is taken over only for a recording, a timer already announced goes back to SCHEDULED, and the programme is looked up again. — `src/timerd/timermanager.cpp:517-572`
- **TIM-24** `unit`: When a stop time is changed by the running recording, then only a value above 0 is taken. — `src/timerd/timermanager.cpp:624-636`
- **TIM-25** `unit`: When a timer is moved by differences, then only times that are not 0 are moved and the state is SCHEDULED. — `src/timerd/timermanager.cpp:600-621`
- **TIM-26** `unit`: When a record timer is added with safety time, then announce and alarm come earlier by the lead time and stop later by the lag time; the caller passes the times of the programme. — `src/timerd/timerd.cpp:307-314`
- **TIM-27** `unit`: When a zap timer is added without a channel, then it is not added. — `src/timerd/timerd.cpp:353`
- **TIM-28** `unit`: When an immediate recording is added, then it is ISRUNNING at once and is not fired a second time. — `src/timerd/timerd.cpp:346`
- **TIM-29** `unit`: When the first timer is added, then its id is 1; 0 is no timer. — `src/timerd/timermanager.cpp:80,407`
- **TIM-30** `unit`: When a timer equal to an existing one (type, times, channel, tracks, directory) is added, then it is refused with -1. — `lib/timerdclient/timerdclient.cpp:291-364`
- **TIM-31** `unit`: When a record timer overlaps another and is not forced, then it is refused with -1. — `lib/timerdclient/timerdclient.cpp:367-376`
- **TIM-32** `unit`: When two timers both have a stop time, then they overlap if stop + lag > other alarm and start - lead < other stop; a timer without stop time overlaps nothing. — `lib/timerdclient/timerdclient.cpp:502-531`
- **TIM-33** `unit`: When a sleep timer is set while there is one, then that one is moved; there is never a second. — `lib/timerdclient/timerdclient.cpp:83-101`
- **TIM-34** `unit`: When the remaining sleep time is asked, then it is in minutes rounded up, at least 1 while the timer exists. — `lib/timerdclient/timerdclient.cpp:118-131`
- **TIM-35** `unit`: When a recording is planned from the guide, then it is announced 180 s before its start (ANNOUNCETIME 60 s + 120 s), the lead time on top. — `src/gui/epgview.cpp:1173`, `src/gui/followscreenings.cpp:115`, `src/system/series_timers.cpp:398-400`, `src/neutrino.h:48`
- **TIM-36** `unit`: When a zap timer is planned from the guide, then it is announced 60 s before its zap, and the zap comes zapto_pre_time minutes before the start. — `src/gui/epgview.cpp:1346`, `src/gui/eventlist.cpp:567`, `src/neutrino.h:48`
- **TIM-37** `unit`: When two planned recordings touch only within their safety times and cannot be received together, then the earlier one stops and the later one starts at the start of the later programme; this is worked out again in every pass. — `src/timerd/timermanager.cpp:144-184`
- **TIM-38** `unit`: When tuners are counted for planned recordings, then web channels take none. — `src/timerd/timermanager.cpp:186-207`
- **TIM-39** `unit`: When conflicts for a new recording are looked for, then at its start and at the start of each recording within it all channels recorded at that moment must fit on the tuners; timers that only meet in the safety times do not count. — `src/gui/timerlist.cpp:2101-2152`
- **TIM-40** `unit`: When a timer that is no recording overlaps a new recording, then it is a conflict only with exactly one enabled tuner. — `src/gui/timerlist.cpp:2110-2121`
- **TIM-41** `unit`: When the title of a record timer was given by the user, then it stays; otherwise it comes from the guide and is emptied on reschedule, to be looked up for the next date. — `src/timerd/timermanager.cpp:1419-1428,1546-1556,1613-1629`
- **TIM-42** `unit`: When the programme of a timer is looked up, then one with the same start and end within 60 s wins (the event id decides between two), then the one overlapping longest, then without a stop time the one running at the check time. — `src/timerd/timermanager.cpp:1559-1610`
- **TIM-43** `unit`: When the programme of a zap timer is looked up, then it is the one running at the zap, otherwise the one 5 minutes later. — `src/timerd/timermanager.cpp:1714-1723`
- **TIM-44** `question` `unit`: When a file .adjust is in the configuration directory, then a recording takes the times of the programme that runs in its middle, at announce and at start; nothing in the program creates the file or tells of it. — `src/timerd/timermanager.cpp:1639-1686`

## Series timers

- **SER-01** `unit`: When a rule is stored, then it is title + channel in series-timers.json, at most 200 rules, one per title and channel; the title loses "(3/6)", "(199)" and "- Folge 12" at its end. — `src/system/series_timers.cpp:54-55,497-521,547-570`
- **SER-02** `unit`: When the clock is not valid, then no rule is looked at. — `src/system/series_timers.cpp:435-439`
- **SER-03** `unit`: When rules are looked at, then every hour, 120 s after a transponder's guide is complete, and at once for a new rule. — `src/system/series_timers.cpp:56,478-491,574-575`, `src/neutrino.cpp:4577-4578`
- **SER-04** `unit`: When a rule matches a coming broadcast, then no timer is set if one covers more than half of it on that channel or if the rule has set one for that start before (the user deleted it). — `src/system/series_timers.cpp:372-383`
- **SER-05** `unit`: When the same episode is planned on any channel or recorded already, then no timer is set. — `src/system/series_timers.cpp:384-393`
- **SER-06** `unit`: When two broadcasts are compared, then a number in the title decides; else the second title if the broadcasts of the series differ in it; else second title and long text both have to be the same; a broadcast without texts is never a repeat. — `src/system/series_timers.cpp:250-270`
- **SER-07** `unit`: When the same long text stands on 3 or more broadcasts, then it counts as filler and never marks a repeat; at most 50 of them are remembered per rule. — `src/system/series_timers.cpp:57-58,323-338`
- **SER-08** `unit`: When a broadcast conflicts with the tuners, then no timer is set, it is counted as conflict and tried again at the next look. — `src/system/series_timers.cpp:394-397`
- **SER-09** `unit`: When a rule is deleted, then the timers it set itself go too, except running ones and one to be kept. — `src/system/series_timers.cpp:414-431,584-600`
- **SER-10** `unit`: When recordings have to be compared, then their files are read only once per look and only when a timer would be set, so that a sleeping disk is not woken every hour. — `src/system/series_timers.cpp:212-235`

## Timer events in the running program

- **TMSG-01** `unit`: When a zap or record timer fires before the first zap after the start is through, then it is kept and handled afterwards. — `src/neutrino.cpp:4580-4584,3569-3572`
- **TMSG-02** `box`: When a recording is due after the start and its directory is not there, then it waits for the drive up to 90 s after the first zap, tries again on every drive event, and then starts or fails. — `src/neutrino.cpp:257-273,4585-4592,5843-5857`
- **TMSG-03** `unit`: When recording is switched off in the settings, then a record timer records nothing. — `src/neutrino.cpp:5037-5097`, `src/driver/record.cpp:1552`
- **TMSG-04** `unit`: When a record timer comes with timer id 0, then the live channel is recorded directly, unless it is recorded already; a timeshift of it becomes the recording. — `src/neutrino.cpp:5037-5097`
- **TMSG-05** `box`: When a recording is due in standby and its channel is on another transponder than the standby channel, then that channel is zapped to first, but only while nothing else records or the transponder is the same. — `src/neutrino.cpp:5037-5097,4306-4311`
- **TMSG-06** `unit`: When a stop comes with timer id 0, then the recording of the live channel ends. — `src/neutrino.cpp:5099-5112`
- **TMSG-07** `unit`: When a zap timer fires, then the box leaves standby and switches between TV and radio as the channel needs. — `src/neutrino.cpp:5138-5164`
- **TMSG-08** `question` `unit`: When a zap timer fires during a recording on another transponder, then it is dropped without a word. — `src/neutrino.cpp:5138-5164`
- **TMSG-09** `unit`: When a zap timer is announced, then the box leaves standby already then. — `src/neutrino.cpp:5166-5168`
- **TMSG-10** `box`: When a recording is announced, then the start script runs, a matching network drive is woken by Wake-on-LAN and the disk is woken. — `src/neutrino.cpp:5179-5205`
- **TMSG-11** `unit`: When a recording is announced outside standby and "zap on announce" is set (default off), then the box zaps to the channel and ends a timeshift. — `src/neutrino.cpp:5179-5205`
- **TMSG-12** `unit`: When the sleep timer is announced, then a question with 30 s timeout offers to skip it; no answer means it goes on, in standby there is no question. — `src/neutrino.cpp:5207-5210`
- **TMSG-13** `unit`: When the sleep timer fires, then the box shuts down if "real shutdown" is set, otherwise goes to standby. — `src/neutrino.cpp:5212-5237`
- **TMSG-14** `unit`: When the inactivity timer fires, then a box with 60 s time to cancel is shown; in standby it is ignored. — `src/neutrino.cpp:5212-5237`
- **TMSG-15** `question` `unit`: When a shutdown timer is announced, then a 30 s question is shown, also in standby where nobody sees it. — `src/neutrino.cpp:5297-5299`
- **TMSG-16** `unit`: When a reminder fires, then "/" in its text is a new line; it is shown in standby too. — `src/neutrino.cpp:5384-5394`

## Shutdown, standby, wake-up

- **PWR-01** `unit`: When the power settings are missing, then: shutdown_count 0, shutdown_min 180 (0 if the box cannot shut down), shutdown_real off, shutdown_real_rcdelay off, shutdown_block_while_recording off, power_standby 0. — `src/neutrino.cpp:809-825`
- **PWR-02** `unit`: When the wake-up time is worked out, then it is the earliest announce time of all record, zap and "standby off" timers that do not run yet, minus 180 s, in whole minutes; without such a timer 0. — `src/timerd/timermanager.cpp:941-996`
- **PWR-03** `unit`: When only reminder, sleep, plugin or shutdown timers are planned, then the box is not woken. — `src/timerd/timermanager.cpp:941-996`
- **PWR-04** `unit`: When the next timer is a recording or leaves standby, then the wake is remembered as "for a recording", for a zap timer not. — `src/timerd/timermanager.cpp:941-996`
- **PWR-05** `question` `unit`: When the box was woken for a zap timer, then it is never shut down again by itself. — `src/timerd/timermanager.h:171`, `src/timerd/timermanager.cpp:1002-1038`
- **PWR-06** `unit`: When a recording ends on a box woken by a timer and no other recording or zap is due within 600 s, then a shutdown is planned: announce in 120 s, alarm in 180 s. — `src/timerd/timermanager.cpp:1002-1038`
- **PWR-07** `unit`: When the first key is pressed after such a wake, then the planned shutdown is cancelled for good. — `src/timerd/timermanager.cpp:1040-1052`, `src/driver/rcinput.cpp:1435-1438`
- **PWR-08** `unit`: When the box has been in standby without a recording for shutdown_count minutes (0 = never), then it shuts down; a recording or leaving standby starts the count again. — `src/driver/shutdown_count.cpp:95-118`
- **PWR-09** `unit`: When no key came for shutdown_min minutes, then the inactivity sleep timer fires once until the next key; during a recording it waits. — `src/driver/shutdown_count.cpp:122-139`
- **PWR-10** `unit`: When somebody streams from the box, then a shutdown does not happen and nothing is shown. — `src/neutrino.cpp:5301-5320`
- **PWR-11** `question` `unit`: When the power key is to shut down and a stream runs, then the key does nothing visible either. — `src/neutrino.cpp:5301-5320`
- **PWR-12** `unit`: When shutdown_block_while_recording is set and a recording runs or any record timer still has its end ahead, then the box goes to standby instead and looks again every 60 s; it shuts down once no recording, guide scan, stream or such timer is left. — `src/neutrino.cpp:5301-5315,4337-4372`
- **PWR-13** `unit`: When the box leaves standby, then a waiting shutdown is cancelled. — `src/neutrino.cpp:4376-4381`
- **PWR-14** `unit`: When the user exits during a recording, then a question comes with No as default; when the service is stopped from outside, then no question. — `src/neutrino.cpp:5623-5660`
- **PWR-15** `unit`: When the program ends, then in this order: timeshift ended, CEC events off, playback stopped, recordings ended, guide scan stopped, guide saved if set, television to standby (real shutdown only), services stopped, wake-up time written. — `src/neutrino.cpp:5623-5740`
- **PWR-16** `unit`: When the program ends during a planned recording, then its timer is kept so that it goes on after the start. — `src/driver/record.cpp:1345-1378`
- **PWR-17** `box`: When the box shuts down for good (not on reboot) and a wake-up time exists, then /proc/stb/fp/wakeup_time and rtc get seconds since 1970, rtc_offset the zone offset in seconds. — `src/neutrino.cpp:5747-5773`
- **PWR-18** `box`: When the box ends other than by reboot, then /tmp/.timer has three lines: wake-up time in seconds or 0, LED setting, brightness. — `src/neutrino.cpp:5776-5782`
- **PWR-19** `box`: When the program ends, then the wanted action (none, poweroff, reboot, restart) is written to /tmp/neutrino.exit-action or the file named in NEUTRINO_EXIT_ACTION_FILE, never through a symbolic link; it is removed at the start. — `src/neutrino.cpp:5552-5620,3263`
- **PWR-20** `box`: When the program starts, then it was woken by a timer if /proc/stb/fp/was_timer_wakeup is above 0 or /tmp/.timer_wakeup exists (removed after reading). — `src/neutrino.cpp:3155-3205`
- **PWR-21** `unit`: When the box was woken by a timer, then this counts as wake for a recording only with the flag kept at the last shutdown, which is cleared then. — `src/neutrino.cpp:3417-3418`
- **PWR-22** `box`: When the box was woken for a recording, then CEC stays off until it leaves standby, so that the television stays off. — `src/neutrino.cpp:3425,6260`
- **PWR-23** `box`: When power_standby is set, the box was woken for a recording, or the flag file .power_standby exists, then it starts into standby. — `src/neutrino.cpp:3752-3755`
- **PWR-24** `unit`: When the box goes to standby, then timeshift, player and picture in picture end and the settings are saved. — `src/neutrino.cpp:6070-6124`
- **PWR-25** `unit`: When the box goes to standby, then the tuner sleeps only if no guide scan, recording or stream needs it; otherwise only playback is locked. — `src/neutrino.cpp:6119-6124`
- **PWR-26** `unit`: When the box goes to standby, then the standby channel is remembered, the guide of the live channel is paused and the guide scan starts. — `src/neutrino.cpp:6125-6200`
- **PWR-27** `unit`: When the box goes to standby with epg_save and epg_save_standby set and nothing records, then the guide is saved; not if the last save is less than 900 s old. — `src/neutrino.cpp:6181-6200,5860-5963`
- **PWR-28** `unit`: When a key wakes the box while it is still going to standby, then the rest of the way to standby is dropped. — `src/neutrino.cpp:6181-6200`
- **PWR-29** `unit`: When the box leaves standby, then it returns to the mode and the standby channel, during a recording to the channel that is live now; the PIN is asked again where the channel needs it. — `src/neutrino.cpp:6234-6330`
- **PWR-30** `unit`: When in standby the last recording, guide scan or stream ends, then the tuner goes back to the standby channel and sleeps. — `src/neutrino.cpp:4385-4402,5024-5035,5125`
- **PWR-31** `unit`: When something in standby needs the tuner and nothing else is active, then only the tuner is woken, picture and television stay off. — `src/neutrino.cpp:4315-4331`
- **PWR-32** `unit`: When the power key is pressed in standby, then the box always wakes; with shutdown_real_rcdelay a key held for at least 1 s shuts down, a short one goes to standby. — `src/neutrino.cpp:4839-4902`
- **PWR-33** `unit`: When the guide is saved at the exit, then it is waited for at most 120 s, and a wake key ends the wait. — `src/neutrino.cpp:5860-5963`
- **PWR-34** `unit`: When the guide is to be saved before the program is up or while its drive is still missing, then it is not saved, so that the good copy stays. — `src/neutrino.cpp:5860-5963`
- **PWR-35** `unit`: When channel data changed on air, then the lists are loaded again only on standby or exit and only without a recording. — `src/neutrino.cpp:5491-5498,6099,5670`

## Clock

- **CLK-01** `unit`: When the program does not run as root, then the clock counts as valid at once and is not set. — `src/eitd/sectionsd.cpp:1838-1843`
- **CLK-02** `unit`: When the time is fetched, then the order is chrony if it answers, ntpdate, ntpd; if none succeeds the time of the broadcast; if that fails too, a clock the kernel calls synchronised. — `src/eitd/sectionsd.cpp:1782-1825,1876-1967`
- **CLK-03** `unit`: When network time is not configured, then only the broadcast is used; default server 0.de.pool.ntp.org, every 30 minutes. — `src/eitd/sectionsd.cpp:1881-1884`, `src/neutrino.cpp:1028-1031`
- **CLK-04** `box`: When the live channel is in dvbtimefilter.xml, then its time is not used. — `src/eitd/xmlutil.cpp:243-272`
- **CLK-05** `unit`: When a time table has no local time offset, then it is not trusted. — `src/eitd/SIsections.cpp:194-213`
- **CLK-06** `unit`: When the clock is set for the first time, then it is set hard; later a difference below 120 s is adjusted slowly, and one of 120 s and more is taken only after two readings in a row. — `src/eitd/sectionsd.cpp:1659-1703,1938-1945`
- **CLK-07** `unit`: When the time is before the build date of the program, then the clock does not become valid. — `src/eitd/sectionsd.cpp:1951`
- **CLK-08** `unit`: When fetching fails before the clock is valid, then again after 1 s; after the first success after 5 s, then in the set interval. — `src/eitd/sectionsd.cpp:1934-1967`
- **CLK-09** `unit`: When the transponder changes, then the time is read again. — `src/eitd/sectionsd.cpp:1119-1121`
- **CLK-10** `unit`: When a name server name has other characters than those of host names or more than 253, then it is not used. — `src/eitd/sectionsd.cpp:1716-1729`
- **CLK-11** `box`: When the user sets a server and chrony runs, then it is written to /etc/chrony/sources.d/neutrino.sources and loaded only on a change. — `src/eitd/sectionsd.cpp:156,1743-1754,1793-1800`
- **CLK-12** `unit`: When the time zone is set, then before the first time from the broadcast. — `src/neutrino.cpp:3286`
- **CLK-13** `unit`: When the clock is not valid, then no guide is read, no timer is loaded and nothing is recorded by timer. — `src/eitd/sectionsd.cpp:1652-1657`, `src/timerd/timermanager.cpp:239-252`

## Recording

- **REC-01** `unit`: When 8 broadcast recordings run, then another one is refused as busy; web recordings do not count towards it. — `src/driver/record.h:49`, `src/driver/record.cpp:1570-1625`
- **REC-02** `unit`: When recording is switched off in the settings, then nothing is recorded, timeshift included. — `src/driver/record.cpp:1552-1553`
- **REC-03** `box`: When a recording starts on another channel than the live one, then a tuner is looked for with the live tuner locked; only if there is none, the live tuner is taken. — `src/driver/record.cpp:2465-2478`
- **REC-04** `box`: When the recording needs the live tuner on another transponder, then a timeshift ends, the mode changes between TV and radio if needed, and live TV zaps to the recorded channel. — `src/driver/record.cpp:2494-2503`
- **REC-05** `unit`: When the live channel is recorded, then the live tuner is used only while it is really tuned to that transponder; otherwise a tuner is looked for. — `src/driver/record.cpp:2456-2463`
- **REC-06** `box`: When a stream runs on a tuner that has to change its transponder for a recording, then the stream is ended. — `src/driver/record.cpp:2487-2489`
- **REC-07** `box`: When a recording starts, then streams of the same channel end, except for a timeshift; picture in picture of the same channel ends if it uses the same demux. — `src/driver/record.cpp:2511-2539`
- **REC-08** `box`: When a recording starts in standby with nothing else active, then the tuner is woken first; afterwards playback is off and the box stays in standby. — `src/driver/record.cpp:2447-2453,2529-2545`
- **REC-09** `unit`: When a planned recording finds no tuner, then it waits and starts as soon as another recording ends and a tuner can receive it; it is dropped when its timer ends. — `src/driver/record.cpp:1611-1615,1748-1768,1943-1950`
- **REC-10** `question` `unit`: When a planned recording waits, then nothing is shown to the user. — `src/driver/record.cpp:1611-1630`
- **REC-11** `question` `unit`: When a recording without directory finds no tuner, then it neither waits nor reports an error. — `src/driver/record.cpp:1547,1611-1629`
- **REC-12** `unit`: When the start fails with an error, then the message is shown, the stop script runs, and it is not tried again. — `src/driver/record.cpp:1631-1640`
- **REC-13** `box`: When a recording runs beside another one, then the guide scan pauses; it goes on when no recording is left, outside standby. — `src/driver/record.cpp:1557-1558,2525-2529,2552-2560`
- **REC-14** `unit`: When audio is chosen as CONF, then the setting counts (default standard and AC3). — `src/neutrino.cpp:985`, `src/driver/record.cpp:298-333`
- **REC-15** `unit`: When standard audio is chosen, then the lowest track that is not AC3 or E-AC3 is recorded; ALT the other ones of that kind; AC3 all AC3 and E-AC3. — `src/driver/record.cpp:804-878`
- **REC-16** `unit`: When the chosen kind of audio does not exist, then the lowest track that is not AC3 is recorded, and if there is none the first track; a recording is never silent where the channel has sound. — `src/driver/record.cpp:804-878,966-972`
- **REC-17** `unit`: When the streams are collected, then in this order and at most 10 together besides the video: PCR if it is not the video pid, audio, teletext and DVB subtitles by their settings. — `src/driver/record.cpp:298-333`, `src/driver/record.h:47`
- **REC-18** `unit`: When a recording starts, then its own PAT and PMT stand at the start of the file, the xml is written at once and again at every change of the streams and at the end. — `src/driver/record.cpp:436-506`
- **REC-19** `box`: When the audio of a recorded channel gets a new pid, then it is added to the running file with a new PMT; a pid that goes is ignored. — `src/driver/record.cpp:595-674`
- **REC-20** `box`: When the video pid of a recorded channel changes, then the file is closed and a new one started; if that fails the recording ends. — `src/driver/record.cpp:595-674,1980-2017`
- **REC-21** `question` `box`: When the PMT of a recorded channel changes that is not the live one, then nobody notices. — `src/zapit/zapit.cpp:3236-3267`
- **REC-22** `box`: When a recording stays scrambled, checked every 5 s from 20 s on and 3 times in a row, then one message per recording is shown, in standby only after waking; not for timeshift and web. — `src/driver/record.cpp:235-245,2019-2045`
- **REC-23** `box`: When the lock is lost during a recording, then nothing is done and the recording goes on. — `src/zapit/zapit.cpp:3268-3294`
- **REC-24** `unit`: When a manual recording starts, then it ends after record_hours (default 4), or at the end of the running programme + lag time if recording_epg_for_end is set (default on). — `src/driver/record.cpp:987-999`, `src/neutrino.cpp:969`
- **REC-25** `unit`: When the recording ends, then its length is minutes rounded (seconds + 30) / 60. — `src/driver/record.cpp:508-574`
- **REC-26** `unit`: When the viewer set bookmarks during the recording, then they are read again before the xml is written at its end. — `src/driver/record.cpp:508-574`
- **REC-27** `unit`: When the running status of the guide was measured during the recording, then start and end of the programme become bookmarks; only if the planned time was not on a whole minute or was more than 15 s off. — `src/driver/record_eit.cpp:102-162`
- **REC-28** `unit`: When the programme pauses (running status 3) and goes on, then the pause becomes a bookmark to jump over; if it does not go on, that is its end. — `src/driver/record_eit.cpp:102-162`
- **REC-29** `box`: When the guide gave no marks and recording_mark_ads is set, then advertising is looked for by the channel logo. — `src/driver/record.cpp:508-574`
- **REC-30** `unit`: When a file name is made, then from the template with %C channel, %T title, %I second title, %d date as YYYYMMDD, %t time as HHMMSS; default "%C_%T_%d_%t". — `src/driver/record.cpp:1140-1296`
- **REC-31** `unit`: When channel, title or second title are missing, then the name has no_channel, no_title, no_info. — `src/driver/record.cpp:1140-1296`
- **REC-32** `unit`: When the channel name is longer than 100 bytes, then it is cut on a character border of UTF-8. — `src/driver/record.cpp:1140-1296`
- **REC-33** `unit`: When the file exists, then _002 to _999 is added; after that the recording fails. — `src/driver/record.cpp:1140-1296`
- **REC-34** `unit`: When recording_save_in_channeldir is set, then the file is in a directory per channel, except timeshift. — `src/driver/record.cpp:1140-1296`
- **REC-35** `box`: When the directory does not exist, then it is made if its drive is there; else the general recording directory is used; else the recording fails with a message. — `src/driver/record.cpp:1140-1296`
- **REC-36** `unit`: When data is missing for the xml, then the channel is "unknown" and the title "not available". — `src/driver/record.cpp:893-975`
- **REC-37** `unit`: When the xml is written, then it has these tags: channelname, epgtitle, id, info1, info2, epgid, mode, videopid, videotype, audiopids with pid, type, selected and name, vtxtpid, genre, series name, length, country, year, rating, quality, parental lock age, last play, bookmarks. — `src/driver/movieinfo.cpp:100-165`
- **REC-38** `unit`: When the guide has a genre, age, length or production year for the programme, then they go into the xml. — `src/driver/record.cpp:881-890,905-945`
- **REC-39** `unit`: When the first recording starts and the last one ends, then the start and stop scripts run; not for timeshift. — `src/driver/record.cpp:2397-2419`
- **REC-40** `unit`: When a recording runs, then its state is looked at every 5 s: an overflow is told once, a slow drive if recording_slow_warning is set, nothing in standby. — `src/driver/record.cpp:2096-2131`
- **REC-41** `unit`: When auto_cover is set, then a cover picture is queued at the start and at the end. — `src/driver/record.cpp:1522-1539`
- **REC-42** `unit`: When the recording buffer settings are missing, then recording_bufsize is 4 and recording_bufsize_dmx 2 (MB). — `src/neutrino.cpp:960-985`
- **REC-43** `box`: When the program ends, then all recordings are closed cleanly before the services stop. — `src/driver/record.cpp:1345-1378`

## Recording of web channels

- **WREC-01** `unit`: When a web channel is recorded, then only HLS, MPEG-TS, Matroska, AVI and MP4 sources are taken, and they are written as TS. — `src/driver/record.cpp:2985`
- **WREC-02** `unit`: When an HLS list has several qualities, then the one with the highest bit rate is recorded. — `src/driver/record.cpp:3030-3050`
- **WREC-03** `box`: When sound comes from a second address, then both are written to one file; stream ids start at 0x200 and the file header is written again after more than 1 s each. — `src/driver/record.cpp:3056,3225-3347`
- **WREC-04** `question` `box`: When the source ends or breaks, then writing stops without a word and the recording is still shown as running. — `src/driver/record.cpp:3164,3250-3275,3344-3348`

## Timeshift

- **TSH-01** `unit`: When a timeshift runs, then there is exactly one; it is no timer, does not count as a recording and does not lock a tuner. — `src/driver/record.cpp:1553-1555,1682-1728`
- **TSH-02** `unit`: When timeshift_auto is above 0 (default 0), then it starts that many seconds after a zap; only live, not while an HbbTV application runs. — `src/driver/record.cpp:1682-1700,2054-2080`
- **TSH-03** `unit`: When the live channel is recorded already, then no timeshift is started, the recording serves. — `src/driver/record.cpp:1657-1669`
- **TSH-04** `unit`: When the channel changes, then the timeshift ends and its files are deleted. — `src/driver/record.cpp:1706-1728`
- **TSH-05** `unit`: When a timeshift gets older than timeshift_hours (default 4), then a new one is started. — `src/driver/record.cpp:2082-2094`
- **TSH-06** `box`: When a timeshift breaks after more than 60 s, then it is started again; when it breaks sooner, it ends. — `src/driver/record.cpp:2109-2119`
- **TSH-07** `unit`: When the channel of the timeshift is recorded, then the recording takes its place, unless the timeshift is being watched. — `src/driver/record.cpp:1672-1680`
- **TSH-08** `unit`: When the user keeps a timeshift, then it becomes a recording without copying where possible; until it is safe a note .keep protects it from deletion. — `src/driver/record.cpp:1002-1082`
- **TSH-09** `unit`: When the program starts, then timeshift files left over from the last run are deleted, those with a note get the name they were to have. — `src/driver/record.cpp:1084-1120`
- **TSH-10** `unit`: When no timeshift directory is set or it is the recording directory, then .timeshift below the recording directory is used. — `src/neutrino.cpp:996-1012`
- **TSH-11** `unit`: When a timeshift file is named, then its name ends in _temp. — `src/driver/record.cpp:1140-1296`

## Streaming to others

- **STR-01** `unit`: When a client asks for a channel, then on port 31339 by default; a channel already streamed serves further clients from the same tuner. — `src/driver/streamts.cpp:697-701`, `src/neutrino.cpp:990`
- **STR-02** `box`: When the channel is being recorded, then the tuner of the recording is used without a zap. — `src/driver/streamts.cpp:387-472`
- **STR-03** `box`: When a stream needs a tuner outside standby, then the live tuner is given only for its own transponder; live TV is never zapped away by a stream. — `src/driver/streamts.cpp:387-472`
- **STR-04** `box`: When no tuner is free, then the connection is refused. — `src/driver/streamts.cpp:387-472`
- **STR-05** `unit`: When a client is slow, then data is dropped for it instead of holding up the others. — `src/driver/streamts.cpp:131-184`
- **STR-06** `unit`: When a client says nothing, then it is dropped after 5 s. — `src/driver/streamts.cpp:798-803`
- **STR-07** `box`: When the last client goes, then the stream ends and a box in standby goes back to sleep. — `src/driver/streamts.cpp:816-824`, `src/neutrino.cpp:5125`
- **STR-08** `unit`: When a stream is being set up, then it counts as a stream, so that standby does not take its tuner. — `src/driver/streamts.cpp:677-683,900-908`

## Tuners

- **TUN-01** `box`: When tuners are looked for, then up to 4 adapters with 4 frontends each, in the order of adapter and number; the first one is the live tuner. — `src/zapit/femanager.h:39,42`, `src/zapit/femanager.cpp:285-300`
- **TUN-02** `unit`: When a tuner is needed for a channel, then in this order: the live tuner if on the transponder, any used tuner on the transponder, the first free one that can receive it. — `src/zapit/femanager.cpp:992-1079`
- **TUN-03** `unit`: When two tuners share a cable (loop), then the second one can only receive the same satellite, polarisation and band as the first while that is in use. — `src/zapit/femanager.cpp:859-883,992-1079`
- **TUN-04** `unit`: When a tuner in use on a rotor points at another satellite, then none of the tuners behind that rotor is given. — `src/zapit/femanager.cpp:992-1079`
- **TUN-05** `unit`: When a set of channels is checked for planned recordings, then the same rules count without touching a tuner. — `src/zapit/femanager.cpp:944-990`
- **TUN-06** `unit`: When a tuner is locked, then by a count: every lock needs its own unlock. — `src/zapit/frontend.cpp:452-461`
- **TUN-07** `unit`: When a tuner is locked, then the tuners are not closed. — `src/zapit/femanager.cpp:787-799`
- **TUN-08** `unit`: When a tuner that has settings is missing at the start, or saving would remove all satellites, then frontend.conf is not written. — `src/zapit/femanager.cpp:509-660`
- **TUN-09** `unit`: When settings of a satellite are missing, then LNB 9750/10600/11700 MHz, motor speed 18, tuner independent. — `src/zapit/femanager.cpp:446-497`
- **TUN-10** `box`: When a channel is on the transponder already tuned, then the tuner is not tuned again. — `src/zapit/frontend.cpp:1901-1940`
- **TUN-11** `box`: When a motor turns, then it is waited for 2 s + tenths of a degree / motorRotationSpeed (18 = 1.8 degrees per second; 0 = no wait); the wait can be broken off by another zap. — `src/zapit/frontend.cpp:2371-2421`, `src/zapit/zapit.cpp:645-673`
- **TUN-12** `box`: When a tuner gets no lock, then it gives up after feTimeout (40 x 100 ms). — `src/zapit/zapit.cpp:429-491`
- **TUN-13** `box`: When a tuner is closed, then it goes to standby and its voltage is off. — `src/zapit/frontend.cpp:407-427`
- **TUN-14** `unit`: When a frontend records, then its demux is its number + 1 for libstb-hal, which opens the device with the number of the frontend. — `src/zapit/femanager.cpp:1149`

## Zapping and playback

- **ZAP-01** `unit`: When a channel is unknown, then the zap fails and the old one stays. — `src/zapit/zapit.cpp:696-720`
- **ZAP-02** `box`: When a zap to a broadcast channel fails, for want of a lock or its PAT and PMT, then it is tried again feRetries times (default 1, unicable at least 2) with a random pause of up to 1 s. — `src/zapit/zapit.cpp:696-882`
- **ZAP-03** `box`: When a channel has neither video nor audio, then the zap has failed. — `src/zapit/zapit.cpp:696-882`
- **ZAP-04** `box`: When a web channel is zapped to, then broadcast playback stops and the live tuner stays reserved. — `src/zapit/zapit.cpp:696-882`
- **ZAP-05** `box`: When picture in picture runs and the zap finds no tuner besides it, then picture in picture ends. — `src/zapit/zapit.cpp:696-882`
- **ZAP-06** `box`: When a recording zaps, then its tuner is tuned only if nobody else has locked it. — `src/zapit/zapit.cpp:1107-1159`
- **ZAP-07** `box`: When the guide scan zaps, then outside standby the live and picture in picture tuners are locked for it; in standby it may take any and does not try twice. — `src/zapit/zapit.cpp:1161-1220`
- **ZAP-08** `box`: When the PMT of the live channel changes and the chosen audio is gone or the video changed, then the channel is started again; otherwise only the descrambler is told. — `src/zapit/zapit.cpp:3236-3267`
- **ZAP-09** `box`: When the lock is lost on the live channel, then nothing is done. — `src/zapit/zapit.cpp:3268-3294`
- **ZAP-10** `box`: When 10 s after a zap there is still no picture, then a timeshift ends and "scrambled" is told if scrambled_message is set. — `src/neutrino.cpp:4709-4747`
- **ZAP-11** `unit`: When a channel is left, then audio track, subtitle, teletext page, stereo mode and volume are kept for it and used at the next zap. — `src/zapit/zapit.cpp:584-634`
- **ZAP-12** `unit`: When a volume in percent is kept, then per channel and audio track; without one 100. — `src/zapit/zapit.cpp:1223-1301,2881`
- **ZAP-13** `unit`: When a channel names 0x1FFF as PCR, then the video pid is taken. — `src/zapit/zapit.cpp:2781`
- **ZAP-14** `unit`: When playback is locked or the box is in standby, then no zap starts playback. — `src/zapit/zapit.cpp:2752-2763`
- **ZAP-15** `unit`: When playback is unlocked during a recording or timeshift, then the channel is not zapped to again. — `src/zapit/zapit.cpp:1587-1596`
- **ZAP-16** `unit`: When recording starts or ends, then exactly one event tells of it, at the first and the last. — `src/zapit/zapit.cpp:1466-1482`
- **ZAP-17** `unit`: When the last channel is looked up at the start and its transponder moved, then the lower 48 bits of its id are enough. — `src/zapit/zapit.cpp:3002-3009,3117-3124`
- **ZAP-18** `box`: When the box has no tuner, then zapit does not start and never saves its settings. — `src/zapit/zapit.cpp:203-217,3092`
- **ZAP-19** `unit`: When the program starts, then the start channel if one is set, otherwise the last channel of the mode. — `src/zapit/zapit.cpp:3117-3124`
- **ZAP-20** `box`: When the SDT of a transponder is watched, then more than 2 s after the zap, not while scanning or recording, at most once an hour per transponder. — `src/zapit/zapit.cpp:3432-3523`
- **ZAP-21** `unit`: When a channel is called HD or UHD, then by its video type and service type, else by its name. — `src/zapit/channel.cpp:237-283`

## Guide scan in the background

- **SCE-01** `unit`: When the guide scan is allowed is decided, then by mode: off, in standby, live, both; default standby, favourites, again after 24 hours. — `src/neutrino.cpp:896-904`, `src/driver/scanepg.cpp:251-260`
- **SCE-02** `unit`: When live TV is on a broadcast channel and only one tuner is enabled, then there is no scan. — `src/driver/scanepg.cpp:251-260`
- **SCE-03** `unit`: When a recording or stream runs, then there is no scan. — `src/driver/scanepg.cpp:420-423`
- **SCE-04** `box`: When a scan runs outside standby, then the live and picture in picture tuners are never used. — `src/driver/scanepg.cpp:450-463`
- **SCE-05** `unit`: When the scan has a list, then one channel per transponder and no web channels. — `src/driver/scanepg.cpp:135-140`
- **SCE-06** `unit`: When a transponder has been read to its end, then it is not scanned again before the rescan time. — `src/driver/scanepg.cpp:392-395,286-300`
- **SCE-07** `box`: When the rescan time comes in standby, then the tuner is woken for it. — `src/driver/scanepg.cpp:286-300`
- **SCE-08** `unit`: When the set is chosen, then current bouquet, all TV favourites, or bouquets marked for the scan. — `src/driver/scanepg.cpp:144-249`
- **SCE-09** `box`: When the scan in standby is through, then the live channel is the standby channel again, the tuner sleeps and the guide is saved if set. — `src/driver/scanepg.cpp:400-410`
- **SCE-10** `unit`: When epg_save_mode is not 0, then only the guide of favourites is kept, except current and next; an own epgfilter.xml goes before that. — `src/driver/scanepg.cpp:71-107`, `src/eitd/sectionsd.cpp:3466-3483`

## Guide data

- **EPG-01** `unit`: When the guide settings are missing, then 7 days ahead, long texts for 168 hours, 1 hour back, 60000 programmes. — `src/neutrino.cpp:886-889`
- **EPG-02** `unit`: When a programme is received, then it is kept if it starts before now + days, ended after now - hours back and lasts more than 1 s. — `src/eitd/sectionsd.cpp:2114-2116`
- **EPG-03** `unit`: When a programme has no start or no duration, then it is not kept. — `src/eitd/SIevents.cpp:214`
- **EPG-04** `unit`: When a programme starts later than the limit for long texts, then only its title and short text are kept. — `src/eitd/SIevents.cpp:244`, `src/eitd/sectionsd.cpp:476`
- **EPG-05** `unit`: When the same event id comes again for a channel, then a lower table number replaces it, a higher one is ignored; tables 0x4E, 0x50 and 0x51 replace themselves with a new version, and changed times, ratings, components or links replace too. — `src/eitd/sectionsd.cpp:329-675`
- **EPG-06** `unit`: When two programmes of a channel overlap, then the better source wins and removes all it overlaps; with equal sources the newer one wins. — `src/eitd/sectionsd.cpp:329-675`
- **EPG-07** `unit`: When a programme overlaps a better one, then it is not stored where it starts within it; one starting later is kept beside it. — `src/eitd/sectionsd.cpp:329-675`
- **EPG-08** `unit`: When a programme comes from the saved guide, then everything received later goes before it. — `src/eitd/xmlutil.cpp:327`, `src/eitd/sectionsd.cpp:329-675`
- **EPG-09** `unit`: When current/next of another transponder overlaps anything else, then it gives way. — `src/eitd/sectionsd.cpp:329-675`
- **EPG-10** `unit`: When two programmes of the current/next table start at the same time, then both are kept (short inserts of some channels). — `src/eitd/sectionsd.cpp:537-543`
- **EPG-11** `unit`: When the number of programmes reaches the limit, then the oldest ended one goes, else the one farthest ahead, never one of the live channel; a new one farther ahead than all is not taken. — `src/eitd/sectionsd.cpp:586-629`
- **EPG-12** `unit`: When current/next of the live channel comes, then a running status above 2 is current, otherwise it is next. — `src/eitd/sectionsd.cpp:356-411`
- **EPG-13** `unit`: When no current/next was received, then it is taken from the stored guide by the clock. — `src/eitd/sectionsd.cpp:2950-3140`
- **EPG-14** `box`: When a channel sends no guide, then the user interface is told so instead of waiting on. — `src/eitd/sectionsd.cpp:2319-2324`
- **EPG-15** `box`: When the guide is read, then own transponder schedule first, then current/next of others, then the schedule of others. — `src/eitd/sectionsd.cpp:2205-2224`
- **EPG-16** `box`: When all sections of a table were seen, more than 10, or the first one comes again, then the table is complete. — `src/eitd/dmx.cpp:236-252,418-436`
- **EPG-17** `unit`: When a channel is asked for by id, then only the lower 48 bits count. — `src/eitd/sectionsd.cpp:2843,2960,3226`
- **EPG-18** `unit`: When a channel is on the black list of epgfilter.xml, then its guide is not read. — `src/eitd/sectionsd.cpp:1090,2144,2173`
- **EPG-19** `unit`: When old programmes are removed, then every 5 minutes; the list of seen sections is dropped every 24 hours. — `src/eitd/sectionsd.cpp:106-113,2537-2621`
- **EPG-20** `question` `unit`: When the guide is to be saved every hour, then in standby it happens only every 12 hours, as the housekeeping runs at every twelfth pass there. — `src/eitd/sectionsd.cpp:2574-2607`
- **EPG-21** `unit`: When the guide is saved, then one xml per channel and index.xml, each written aside and renamed; files of channels no longer in it are removed. — `src/eitd/xmlutil.cpp:948-1021`
- **EPG-22** `unit`: When there is no guide or the saved one is still being read, then nothing is saved. — `src/eitd/sectionsd.cpp:1513`
- **EPG-23** `unit`: When languages are set, then texts in the first of them that exists; without a match all texts. — `src/eitd/SIlanguage.cpp:142-179`
- **EPG-24** `unit`: When an XMLTV guide is read, then only programmes that end in the future, with time zone offsets applied, as language deu and with ids of its own from 0x8000 on. — `src/eitd/xmlutil.cpp:455-538`
- **EPG-25** `unit`: When XMLTV guides are read again, then at the earliest after 60 minutes, also in standby. — `src/eitd/sectionsd.cpp:2567-2572`
- **EPG-26** `unit`: When an XMLTV guide comes from the network, then the kept copy is read first, and the new one only if it changed. — `src/eitd/xmlutil.cpp:873-899`
- **EPG-27** `box`: When the network is not up yet at the start, then the guide is waited for up to 60 s. — `src/eitd/xmlutil.cpp:799-852`
- **EPG-28** `unit`: When several channels have the same XMLTV id, then they all show the guide of the first one. — `src/eitd/xmlutil.cpp:594-641`

## Bouquets and channel numbers

- **BOU-01** `unit`: When bouquets are loaded, then the user's own come before those of the provider and the web. — `src/zapit/bouquets.cpp:727-765,872-896`
- **BOU-02** `unit`: When a channel gets its number, then a number kept in the services counts; the others go on after the highest one, in the order of the bouquets, TV and radio each for itself. — `src/zapit/bouquets.cpp:767-845`
- **BOU-03** `unit`: When a channel is in several bouquets, then it has one number, from the first. — `src/zapit/bouquets.cpp:767-845`
- **BOU-04** `unit`: When channels are in no bouquet, then they are shown in one bouquet of their own ("Other", or "All" without other bouquets), sorted by name, which is never saved. — `src/zapit/bouquets.cpp:435,828-844`
- **BOU-05** `unit`: When a channel is twice in a bouquet file, then it is taken once. — `src/zapit/bouquets.cpp:625-629,680`
- **BOU-06** `unit`: When a bouquet of the user names a channel that does not exist, then the entry stays in it with its name, marked as not found; in bouquets of the provider it is left out. — `src/zapit/bouquets.cpp:684-705`
- **BOU-07** `unit`: When a channel is not found by its id, then one with the same ids near its frequency is taken. — `src/zapit/bouquets.cpp:646-653`, `src/zapit/getservices.cpp:289-307`
- **BOU-08** `unit`: When a bouquet file is saved, then it is replaced in one step; bouquets of the user and of web lists are not in the file of the provider. — `src/zapit/bouquets.cpp:417-463`
- **BOU-09** `unit`: When a bouquet is written, then with name, hidden, locked, guide scan and the attributes of each channel. — `src/zapit/bouquets.cpp:373-383`, `src/zapit/channel.cpp:405-458`
- **BOU-10** `unit`: When a bouquet is locked, then its channels are locked, also where they are in other bouquets, until the last locked one lets go. — `src/zapit/bouquets.cpp:249,275,943-981`
- **BOU-11** `unit`: When a bouquet is hidden or, unless it is one of the user, empty for the mode, then a client does not get it, except when it asks for all. — `src/zapit/zapit.cpp:2653-2690`
- **BOU-12** `question` `unit`: When a client removes a channel from its last bouquet, then the channel itself is removed. — `src/zapit/zapit.cpp:2150-2168`
- **BOU-13** `unit`: When a scan brings new bouquets, then by the setting: delete those of the satellite (cable only: all) first, leave the list alone, one bouquet per satellite, or update, which adds missing channels and removes none. — `src/zapit/bouquets.cpp:478-556`
- **BOU-14** `unit`: When a number is entered, then the channel of the current mode with that number is found. — `src/zapit/bouquets.cpp:1943-1989`

## Channels stored

- **SVC-01** `unit`: When the same channel id is loaded twice, then the first one stays. — `src/zapit/getservices.cpp:95-104,598-602`
- **SVC-02** `unit`: When a number is taken twice, then the second channel loses it and the file is saved again. — `src/zapit/getservices.cpp:586-595`
- **SVC-03** `unit`: When a file has old units, then satellite below 20000 is MHz x 1000, symbol rate below 50000 x 1000, cable above 1000000 / 1000, terrestrial below 1000000 x 1000. — `src/zapit/getservices.cpp:445-500`
- **SVC-04** `unit`: When stored pids are used before the first PMT, then only if the PMT pid, audio and, for TV, video are all there. — `src/zapit/getservices.cpp:609-618`
- **SVC-05** `unit`: When myservices.xml exists, then its add, remove and replace come on top; a replace of a missing channel does nothing. — `src/zapit/getservices.cpp:556-571,1055-1059`
- **SVC-06** `unit`: When a channel is looked for near a frequency, then within 2 MHz, for satellite also the same position. — `src/zapit/getservices.cpp:289-307`
- **SVC-07** `unit`: When a satellite is removed, then its channels go, except the live one. — `src/zapit/getservices.cpp:184-197`
- **SVC-08** `unit`: When channels are saved, then not those marked as not found, and those marked as removed by setting. — `src/zapit/getservices.cpp:1103-1191`
- **SVC-09** `unit`: When the SDT of the running transponder differs from the stored one, then new channels are marked new, renamed ones updated, missing ones removed, and one that returns updated. — `src/zapit/getservices.cpp:1194-1251`
- **SVC-10** `unit`: When web channels have numbers, then they are kept in webchannels.xml and used again only if still free. — `src/zapit/getservices.cpp:1463-1512`
- **SVC-11** `unit`: When cable or terrestrial channels have no satellite position, then 0xF01 and up stand for cable, 0xE11 and up for terrestrial. — `src/zapit/getservices.cpp:954-956`

## Web channel lists

- **WEB-01** `unit`: When a list is loaded, then as xml, m3u, m3u8 or tv (Enigma2) by its ending; scripts only from the box itself, never from the network. — `src/zapit/bouquets.cpp:1326-1333,1422-1438`
- **WEB-02** `unit`: When a list of the user has the name of one of the system, then only the user's is loaded; the same path only once. — `src/zapit/bouquets.cpp:1247-1324`
- **WEB-03** `unit`: When the network is missing, then the last downloaded copy of a list is used. — `src/zapit/bouquets.cpp:1373-1400`
- **WEB-04** `unit`: When a channel id is made, then from the address, so that it stays the same between starts; a collision gets a suffix. — `src/zapit/bouquets.cpp:102-175,1459-1472`
- **WEB-05** `unit`: When an xml entry has no title or address, then it is skipped; "auto" as guide id takes the first broadcast channel whose name begins the same. — `src/zapit/bouquets.cpp:1482-1574`
- **WEB-06** `unit`: When an m3u is read, then only http, https, rtmp, rtsp, rtp and mmsh; lines up to 1024 bytes; group-title makes bouquets, tvg-id the guide, tvg-logo the picture, tvg-url an XMLTV guide. — `src/zapit/bouquets.cpp:1579-1737`
- **WEB-07** `unit`: When an Enigma2 list is read, then the address is decoded and the guide comes from the channel of the service reference. — `src/zapit/bouquets.cpp:1739-1851`
- **WEB-08** `unit`: When epgmap.xml or *.epgmap exist, then they give channels the guide of others. — `src/zapit/bouquets.cpp:2041-2102`

## Service scan

- **SCN-01** `unit`: When a scan runs, then a second one is refused. — `src/zapit/scan.cpp:75-86`
- **SCN-02** `box`: When a scan starts, then playback stops. — `src/zapit/zapit.cpp:1519-1524`
- **SCN-03** `unit`: When two transponders are compared, then they are the same at one position within 3000 kHz (satellite also: polarisation, stream id, PLS mode and code; terrestrial: within 100 and the same PLP). — `src/zapit/transponder.cpp:51-80`
- **SCN-04** `box`: When the network table names further transponders, then they are scanned too, until none is new; a failed one is not tried twice. — `src/zapit/scan.cpp:209-242,357`
- **SCN-05** `box`: When a transponder does not lock or has no SDT, then it is skipped and the scan goes on. — `src/zapit/scan.cpp:282-333`
- **SCN-06** `box`: When a scan is broken off or finds nothing, then nothing is saved and the old list stays. — `src/zapit/scan.cpp:598-618,677-688`
- **SCN-07** `box`: When a scan finds channels, then user and provider bouquets are saved, the lists loaded again and numbered, and the channels saved with their numbers. — `src/zapit/scan.cpp:545-575`
- **SCN-08** `unit`: When a transponder is read, then its known channels are marked removed first and come back with the SDT. — `src/zapit/scansdt.cpp:259-267`
- **SCN-09** `unit`: When a channel has no name, then "unknown (0xTSID_0xSID)", or "UNK (...)" when known only from the PAT. — `src/zapit/scansdt.cpp:394-410`
- **SCN-10** `unit`: When a channel has no provider, then the last one read, or "Unknown Provider". — `src/zapit/scansdt.cpp:444-453`
- **SCN-11** `unit`: When a provider bouquet is made, then its name begins with the position, "[E019.2] name", or the cable or terrestrial system. — `src/zapit/scansdt.cpp:551-580`
- **SCN-12** `unit`: When only free channels are wanted, then those with the scrambled flag are skipped; TV, radio and data by their flags. — `src/zapit/scansdt.cpp:392,532-547`
- **SCN-13** `unit`: When a channel is found for the first time, then it is marked new only if its satellite had channels before. — `src/zapit/scansdt.cpp:457-478`
- **SCN-14** `box`: When a network gives logical channel numbers, then they become a bouquet with the name of the network, the HD numbers first, only visible ones and not 0. — `src/zapit/scan.cpp:360-402`, `src/zapit/scannit.cpp:282-288,521`
- **SCN-15** `box`: When the network table of a satellite is read, then only transponders within 0.4 degrees of its position count. — `src/zapit/scannit.cpp:315-335`
- **SCN-16** `question` `unit`: When known wrong service types are corrected after a scan, then the ids are made without position and frequency, so on satellite none is found. — `src/zapit/scan.cpp:449-468`

## HDMI CEC

- **CEC-01** `unit`: When the CEC settings are missing, then for a box with CEC: on as tuner, television on with the box, television off with the box; the television's own switching does nothing. — `src/neutrino.cpp:596-601`
- **CEC-02** `unit`: When the box goes to standby, then the television goes with it only if set and no other source is known to be shown. — `hal:common/cec_source.cpp:13-21`
- **CEC-03** `unit`: When the box announced itself, then it counts as shown until another source is. — `hal:common/cec_source.cpp:29-35`
- **CEC-04** `unit`: When the television switches to the box in standby, then a wake is asked for; when it switches away from the box, a standby. — `hal:common/cec_source.cpp:64-81`
- **CEC-05** `unit`: When a route names a device on the way to the box, a receiver, then nothing follows from it. — `hal:common/cec_source.cpp:51-69`
- **CEC-06** `unit`: When the active source is asked for, then the box answers only if awake and shown; it wakes only if the television itself asks after it was in standby and showed the box last. — `hal:common/cec_source.cpp:37-49`
- **CEC-07** `unit`: When a request reaches the program late, then it counts only if it still holds: wake while the box is shown and the television on, standby while another source is shown or the television off; the power key always. — `hal:common/cec_source.cpp:90-102`, `src/neutrino.cpp:3214-3256`
- **CEC-08** `unit`: When the television goes to standby, then the box follows only with hdmi_cec_sleep set (default off), and only a message of the television itself counts. — `src/neutrino.cpp:3214-3256,5277-5286`, `hal:libgeneric-pc/hdmi_cec.cpp:858-864`
- **CEC-09** `unit`: When the power key of the television's remote comes, then it wakes the box; an awake box ignores it. — `hal:libgeneric-pc/hdmi_cec.cpp:876-880`
- **CEC-10** `box`: When the box wakes with "television on", then it sends image view on, active source and its name, and asks for the volume state. — `hal:libgeneric-pc/hdmi_cec.cpp:411-468`
- **CEC-11** `box`: When the HDMI address comes late, then the box becomes the active source only if the adapter is ready and the box is awake. — `hal:libgeneric-pc/hdmi_cec.cpp:689-706`
- **CEC-12** `unit`: When a message is shorter than its kind needs, then it is dropped. — `hal:libgeneric-pc/hdmi_cec.cpp:710-774`
- **CEC-13** `unit`: When an unknown key comes, then it is the menu key. — `hal:libgeneric-pc/hdmi_cec.cpp:588`
- **CEC-14** `unit`: When the volume state is read, then 0 to 127 are taken as percent. — `hal:libgeneric-pc/hdmi_cec.cpp:815-822`
- **CEC-15** `unit`: When volume goes over CEC, then to the audio system (1) or the television (2), and the own volume is 100. — `hal:libgeneric-pc/hdmi_cec.cpp:996-1005`, `src/gui/cec_setup.cpp:171-179`, `src/neutrino.cpp:609-611`
- **CEC-16** `unit`: When the program starts with a wake for a recording, then CEC is set up when the box leaves standby, not before. — `src/neutrino.cpp:3425,6260`

## Recording and demux in the driver layer

- **DRV-01** `box`: When a recording is written, then when half of the buffer is full or after 250 ms. — `hal:libgeneric-pc/record.cpp:198,284-287`
- **DRV-02** `box`: When the drive takes only a part, then the rest is written next; at the stop everything left is written. — `hal:libgeneric-pc/record.cpp:330-389`
- **DRV-03** `box`: When the demux overflows after the buffer was full, then the recording goes on and is told as slow. — `hal:libgeneric-pc/record.cpp:263-281`
- **DRV-04** `box`: When reading fails otherwise or the drive is full or gone, then the recording stops and the program is told. — `hal:libgeneric-pc/record.cpp:263-281,319-323,413-428`
- **DRV-05** `box`: When a section filter has no timeout, then by table: PAT 2 s, PMT 1.5 s, NIT 10 s, other NIT 15 s, SDT 10 s, BAT 11 s, current/next 2 s, others 10 s, time 30 s; a filter that waits for a change of version has none. — `hal:libgeneric-pc/dmx.cpp:412-494`
- **DRV-06** `box`: When nothing comes from a table for 60 s, then the read ends, so that a scan cannot hang after a lost lock. — `hal:libgeneric-pc/dmx.cpp:337-351`
- **DRV-07** `unit`: When a pid is 0x0002 to 0x000F or 0x1FFF and above, then it is refused. — `hal:libgeneric-pc/dmx.cpp:538-545`
