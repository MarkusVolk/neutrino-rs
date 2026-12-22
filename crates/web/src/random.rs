use rustix::rand::{GetRandomFlags, getrandom};
use std::io::Result;

pub fn fill(buf: &mut [u8]) -> Result<()> {
    let mut done = 0;
    while done < buf.len() {
        match getrandom(&mut buf[done..], GetRandomFlags::empty()) {
            Ok(n) => done += n,
            Err(rustix::io::Errno::INTR) => {}
            Err(e) => return Err(e.into()),
        }
    }
    Ok(())
}

pub fn bytes<const N: usize>() -> Result<[u8; N]> {
    let mut buf = [0; N];
    fill(&mut buf).map(|()| buf)
}

pub fn hex<const N: usize>() -> Result<String> {
    bytes::<N>().map(|bytes| crate::text::hex(&bytes))
}
