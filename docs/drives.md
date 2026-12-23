# Drives

`crates/drives` reads the disks with lsblk, listens to the kernel for what is plugged in and pulled out, and calls the
tools that mount, format and check. `drives.rs` in the app is the thread that does it, `state/drives.rs` the pages.

- What is plugged in is mounted at `/media/<label>`; the drive for the recordings always at `/media/record`. Until the
  viewer chooses one, that is the first drive inside, or without one the first at the USB.
- systemd mounts where it runs, so that all programs see it. If the unit of a drive that was pulled out is stuck,
  because a swap file on it was in use, the drive is mounted without that unit.
- Before a drive is unmounted, the swap files on it are given back.
- Formatting asks at the television only; clients can neither read nor answer it.
- The question whether a drive is to hold the recordings also comes when it is mounted by hand.
- The time until a disk rests and its noise count at once, there is no entry to apply them. Only hdparm is used, not
  hd-idle.
- Partitions of the disk the system runs from are not listed.
- `NN_LOOP_DRIVES=1` also takes files that act as disks (`losetup -P`), to try all this without a real one;
  `cargo run -p nn-drives --example drives /dev/loop0` does it without the program.
