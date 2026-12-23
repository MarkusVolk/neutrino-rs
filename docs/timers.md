# Timers

`crates/timer` has the timers and the rules of the series timers without clock, threads or files of others;
`crates/app/src/state/timers.rs` runs them, `timer_page.rs` has the pages, `series.rs` the rules and the choice of a
broadcast.

- A series timer needs to know what is recorded only when it would set a timer. Then the state asks for it
  (`Effect::FindRecorded`), a thread of its own reads the recordings, and the look is repeated with them. A drive that
  sleeps is not woken each hour, and a slow one does not hold up the remote control.
- Looks: 3 minutes after the start, 2 minutes after the guide of a transponder was read, then each hour.

Other than in the old program:

- The date and the times of a timer are values of their own: the day comes from a list, a time is typed (`20:15` or
  `2015`), left and right move it by five minutes. An end before the start is on the next day.
- Weekdays are seven switches.
- OK in the list opens a menu with editing, the programme and deleting.
- A new timer in the past is refused with a message, unless it repeats.
- The message at the start of a recording is the infobar, if nothing else is open; there is none at the end.
- A list of broadcasts names those no tuner is free for.

Not there yet: timers of other boxes, moving a timer to one of them.
