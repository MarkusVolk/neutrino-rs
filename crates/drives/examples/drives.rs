//! Formats, mounts, checks and unmounts a disk made of a file, as root: `drives /dev/loop0 [ext4]`.
//! Without an argument it lists the drives. Nothing but a loop device is ever formatted.

use nn_drives::{Drives, FileSystem, Record, Rules, check, format, mount, unmount};
use std::path::Path;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rules = Rules { own_flash: true, loops: true, ..Rules::default() };
    let mut args = std::env::args().skip(1);
    let Some(device) = args.next() else {
        for device in Drives::read(rules)?.0 {
            println!("{} | {} | {:?} {:?}", device.describe(), device.title(), device.transport, device.points);
        }
        return Ok(());
    };
    let disk = device.strip_prefix("/dev/").filter(|name| name.starts_with("loop")).ok_or("only a loop device")?;
    let name = args.next().unwrap_or_else(|| "ext4".into());
    let fs = FileSystem::of(&name).ok_or("no such file system")?;
    nn_drives::watch(|| {
        println!("news of drives");
        true
    })?;
    let part = format(disk, fs, "test of nn", rules, |progress| println!("{progress:?}"))?;
    let drives = Drives::read(rules)?;
    let part = drives.find(&part).ok_or("it is gone")?;
    let place = Drives::place(part, &Record::default(), nn_drives::is_used);
    println!("{} to {}", part.describe(), place.display());
    mount(&part.path, &place)?;
    std::fs::write(place.join("file"), "x")?;
    println!("mounted: {:?}", Drives::read(rules)?.find(&part.name).map(|part| part.points.clone()));
    unmount(&part.name, false)?;
    println!("left: {}", Path::new(&place).exists());
    println!("errors: {}", check(&part.path, fs, |progress| println!("{progress:?}"))?);
    Ok(())
}
