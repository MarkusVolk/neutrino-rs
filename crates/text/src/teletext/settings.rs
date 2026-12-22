//! tuxtxt2.conf and the lists of favourites, as the old program has them: docs/contracts/files.md, 1.10.

use super::{Charset, PageNumber, Split};
use std::io::{ErrorKind, Result};
use std::path::Path;

const FILE: &str = "tuxtxt2.conf";
const LEVELS: std::ops::RangeInclusive<i64> = 1..=24;
const FAVOURITES_MAX: usize = 10;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The page fills a wide screen, otherwise it is 4:3.
    pub wide: bool,
    /// 1 to 24.
    pub brightness: u8,
    /// 1 to 24, how much of the picture shows through.
    pub transparency: u8,
    /// The letters go by the language that the channel gives.
    pub auto_charset: bool,
    pub charset: Charset,
    /// Up goes to the page before.
    pub swap: bool,
    pub split: Split,
    /// Line 25 with the links of the page.
    pub links: bool,
    /// An empty first column is left out.
    pub hide_first: bool,
    pub level_2_5: bool,
    /// The file as it was, for what the old program has besides.
    lines: Vec<Vec<u8>>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            wide: false,
            brightness: 20,
            transparency: 6,
            auto_charset: true,
            charset: Charset::Latin,
            swap: false,
            split: Split::None,
            links: true,
            hide_first: true,
            level_2_5: true,
            lines: Vec::new(),
        }
    }
}

impl Settings {
    /// `dir` is the directory `tuxtxt` of the configuration. Without a file these are the defaults.
    pub fn load(dir: &Path) -> Result<Self> {
        Ok(read(&dir.join(FILE))?.map_or_else(Self::default, |bytes| Self::parse(&bytes)))
    }

    fn parse(bytes: &[u8]) -> Self {
        let lines = bytes.split(|&byte| byte == b'\n').filter(|line| !line.is_empty()).map(<[u8]>::to_vec).collect();
        let mut settings = Self { lines, ..Self::default() };
        for line in settings.lines.clone() {
            if let Some((name, value)) = entry(&line) {
                settings.set(name, value);
            }
        }
        settings
    }

    fn set(&mut self, name: &str, value: i64) {
        let on = value & 1 != 0;
        let level = value.clamp(*LEVELS.start(), *LEVELS.end()) as u8;
        match name {
            "ScreenMode16x9Normal" => self.wide = on,
            "Brightness" => self.brightness = level,
            "AutoNational" => self.auto_charset = on,
            "NationalSubset" => {
                if let Some(&charset) = usize::try_from(value).ok().and_then(|value| Charset::ALL.get(value)) {
                    self.charset = charset;
                }
            }
            "SwapUpDown" => self.swap = on,
            "Transparency" => self.transparency = level,
            "Screenmode" => {
                self.split = match value {
                    1 => Split::Overview,
                    2 => Split::Half,
                    _ => Split::None,
                }
            }
            "ShowFLOF" => self.links = on,
            "Show39" => self.hide_first = on,
            "ShowLevel2p5" => self.level_2_5 = on,
            _ => {}
        }
    }

    fn values(&self) -> [(&'static str, i64); 10] {
        [
            ("ScreenMode16x9Normal", self.wide.into()),
            ("Brightness", self.brightness.into()),
            ("AutoNational", self.auto_charset.into()),
            ("NationalSubset", self.charset as i64),
            ("SwapUpDown", self.swap.into()),
            ("Transparency", self.transparency.into()),
            ("Screenmode", self.split as i64),
            ("ShowFLOF", self.links.into()),
            ("Show39", self.hide_first.into()),
            ("ShowLevel2p5", self.level_2_5.into()),
        ]
    }

    /// Writes only if something changed; the lines nobody here knows stay.
    pub fn save(&mut self, dir: &Path) -> Result<()> {
        let mut old = Self::parse(&self.lines.join(&b'\n'));
        let mut changed = false;
        for ((name, value), (_, old_value)) in self.values().into_iter().zip(old.values()) {
            if value == old_value {
                continue;
            }
            changed = true;
            let new = if name == "Transparency" { format!("{name} 0x{value:X}") } else { format!("{name} {value}") };
            old.lines.retain(|line| entry(line).is_none_or(|(known, _)| known != name));
            old.lines.push(new.into_bytes());
        }
        if changed {
            save(dir, FILE, &[&old.lines.join(&b'\n')[..], b"\n"].concat())?;
            self.lines = old.lines;
        }
        Ok(())
    }
}

/// Pages that somebody comes back to, for one PID of teletext.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Favourites {
    pages: Vec<PageNumber>,
    saved: Vec<PageNumber>,
}

impl Default for Favourites {
    fn default() -> Self {
        let pages: Vec<_> = [0x100, 0x303].into_iter().filter_map(PageNumber::new).collect();
        Self { saved: pages.clone(), pages }
    }
}

impl Favourites {
    pub fn load(dir: &Path, pid: u16) -> Result<Self> {
        Ok(read(&dir.join(file(pid)))?.map_or_else(Self::default, |bytes| Self::parse(&bytes)))
    }

    fn parse(bytes: &[u8]) -> Self {
        let number = |line: &[u8]| {
            let line = String::from_utf8_lossy(line);
            let line = line.trim_start();
            let line = line.strip_prefix("0x").or(line.strip_prefix("0X")).unwrap_or(line);
            let digits = line.split(|c: char| !c.is_ascii_hexdigit()).next()?;
            PageNumber::new(u16::from_str_radix(digits, 16).ok()?).filter(|page| *page <= PageNumber::LAST)
        };
        let pages: Vec<_> = bytes.split(|&byte| byte == b'\n').filter_map(number).take(FAVOURITES_MAX).collect();
        if pages.is_empty() { Self::default() } else { Self { saved: pages.clone(), pages } }
    }

    /// Writes only if something changed. The defaults are no file at all.
    pub fn save(&mut self, dir: &Path, pid: u16) -> Result<()> {
        if self.pages == self.saved {
            return Ok(());
        }
        if self.pages == Self::default().pages {
            match std::fs::remove_file(dir.join(file(pid))) {
                Err(e) if e.kind() != ErrorKind::NotFound => return Err(e),
                _ => {}
            }
        } else {
            let lines: String = self.pages.iter().map(|page| format!("{:03x}\n", page.number())).collect();
            save(dir, &file(pid), lines.as_bytes())?;
        }
        self.saved = self.pages.clone();
        Ok(())
    }

    pub fn pages(&self) -> &[PageNumber] {
        &self.pages
    }

    pub fn has_room(&self) -> bool {
        self.pages.len() < FAVOURITES_MAX
    }

    /// Adds the page or takes it out; the last one stays.
    pub fn toggle(&mut self, page: PageNumber) {
        match self.pages.iter().position(|known| *known == page) {
            Some(at) if self.pages.len() > 1 => drop(self.pages.remove(at)),
            None if self.has_room() => self.pages.push(page),
            _ => {}
        }
    }

    /// The one behind this page, the first one from any other page.
    pub fn after(&self, page: PageNumber) -> PageNumber {
        let next = self.pages.iter().position(|known| *known == page).map_or(0, |at| (at + 1) % self.pages.len());
        // the old program can keep pages of data here
        let mut from = self.pages.iter().cycle().skip(next).take(self.pages.len());
        from.find(|page| page.is_decimal()).copied().unwrap_or(PageNumber::FIRST)
    }
}

fn file(pid: u16) -> String {
    format!("hotlist{pid}.conf")
}

fn read(path: &Path) -> Result<Option<Vec<u8>>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(Some(bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

fn save(dir: &Path, file: &str, bytes: &[u8]) -> Result<()> {
    std::fs::create_dir_all(dir)?;
    nn_config::write(&dir.join(file), bytes, 0o644)
}

/// `Name value`, the number as scanf reads it with %i.
fn entry(line: &[u8]) -> Option<(&str, i64)> {
    let line = std::str::from_utf8(line).ok()?;
    let (name, value) = line.split_at(line.find(|c: char| c.is_ascii_whitespace())?);
    let value = value.trim_start();
    let (sign, value) = match value.strip_prefix('-') {
        Some(rest) => (-1, rest),
        None => (1, value.strip_prefix('+').unwrap_or(value)),
    };
    let (radix, value) = match value.strip_prefix("0x").or(value.strip_prefix("0X")) {
        Some(rest) => (16, rest),
        None if value.starts_with('0') => (8, value),
        None => (10, value),
    };
    let digits = value.split(|c: char| !c.is_digit(radix)).next()?;
    Some((name, sign * i64::from_str_radix(digits, radix).ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn directory(name: &str) -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!("nn-text-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    #[test]
    fn the_file_of_the_old_program() {
        let text = b"Brightness 24\nTransparency 0x11\nNationalSubset 99\nUseTTF 1\nSwapUpDown 011\nSomething new\n\
            Screenmode 2\nScreenmodeBoxed 1\nShow39 x\n\xff 3\n";
        let settings = Settings::parse(text);
        let known = (settings.brightness, settings.transparency, settings.charset, settings.swap, settings.split);
        assert_eq!(known, (24, 17, Charset::Latin, true, Split::Half));
        assert!(settings.hide_first && settings.links && !settings.wide);
        assert_eq!(Settings::parse(b"Transparency 99\nBrightness -3").transparency, 24);
        assert_eq!(
            ["A 010", "A 0x1fz", "A -7 ", "A z", "A"].map(|line| entry(line.as_bytes()).map(|e| e.1)),
            [Some(8), Some(31), Some(-7), None, None]
        );
    }

    #[test]
    fn unknown_lines_stay() {
        let dir = directory("settings");
        let mut settings = Settings::load(&dir).unwrap();
        settings.save(&dir).unwrap();
        assert!(!dir.exists());
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(FILE), "UseTTF 1\nTransparency 99\nBrightness 20\nMenuLanguage 1\n").unwrap();
        let mut settings = Settings::load(&dir).unwrap();
        settings.brightness = 21;
        settings.save(&dir).unwrap();
        let now = || std::fs::read_to_string(dir.join(FILE)).unwrap();
        assert_eq!(now(), "UseTTF 1\nTransparency 99\nMenuLanguage 1\nBrightness 21\n");
        settings.transparency = 10;
        settings.save(&dir).unwrap();
        assert_eq!(now(), "UseTTF 1\nMenuLanguage 1\nBrightness 21\nTransparency 0xA\n");
        assert_eq!(Settings::load(&dir).unwrap(), settings);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn favourites() {
        let pages = |list: &Favourites| list.pages().iter().map(|page| page.number()).collect::<Vec<_>>();
        let list = Favourites::parse(b"100\n8FF\n2ab\n 0x333 \nrubbish\n12\n899");
        assert_eq!(pages(&list), [0x100, 0x2ab, 0x333, 0x899]);
        assert_eq!(pages(&Favourites::parse(b"8ff\n")), [0x100, 0x303]);
        assert_eq!(pages(&Favourites::parse(&b"111\n".repeat(12))).len(), 10);
        let page = |number| PageNumber::new(number).unwrap();
        // pages of data are passed over
        let next = [0x100, 0x333, 0x899, 0x500].map(|number| list.after(page(number)).number());
        assert_eq!(next, [0x333, 0x899, 0x100, 0x100]);

        let dir = directory("favourites");
        let mut list = Favourites::load(&dir, 33).unwrap();
        list.toggle(page(0x112));
        list.save(&dir, 33).unwrap();
        assert_eq!(std::fs::read_to_string(dir.join("hotlist33.conf")).unwrap(), "100\n303\n112\n");
        assert_eq!(pages(&Favourites::load(&dir, 33).unwrap()), [0x100, 0x303, 0x112]);
        // back to the defaults
        list.toggle(page(0x112));
        list.save(&dir, 33).unwrap();
        assert!(!dir.join("hotlist33.conf").exists());
        for number in [0x100, 0x303] {
            list.toggle(page(number));
        }
        assert_eq!(pages(&list), [0x303]);
        std::fs::remove_dir_all(dir).unwrap();
    }
}
