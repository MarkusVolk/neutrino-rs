//! The ioctls of the Linux DVB API, version 5; the only unsafe code of this crate.
#![allow(unsafe_code)]

use rustix::fd::AsFd;
use rustix::io::Result;
use rustix::ioctl::{Getter, IntegerSetter, Setter, Updater, ioctl, opcode};

pub const FE_HAS_LOCK: u32 = 0x10;
pub const FE_CAN_MULTISTREAM: u32 = 0x400_0000;

pub const DTV_TUNE: u32 = 1;
pub const DTV_CLEAR: u32 = 2;
pub const DTV_FREQUENCY: u32 = 3;
pub const DTV_MODULATION: u32 = 4;
pub const DTV_BANDWIDTH_HZ: u32 = 5;
pub const DTV_INVERSION: u32 = 6;
pub const DTV_SYMBOL_RATE: u32 = 8;
pub const DTV_INNER_FEC: u32 = 9;
pub const DTV_PILOT: u32 = 12;
pub const DTV_ROLLOFF: u32 = 13;
pub const DTV_DELIVERY_SYSTEM: u32 = 17;
pub const DTV_CODE_RATE_HP: u32 = 36;
pub const DTV_CODE_RATE_LP: u32 = 37;
pub const DTV_GUARD_INTERVAL: u32 = 38;
pub const DTV_TRANSMISSION_MODE: u32 = 39;
pub const DTV_HIERARCHY: u32 = 40;
pub const DTV_STREAM_ID: u32 = 42;
pub const DTV_ENUM_DELSYS: u32 = 44;
pub const DTV_STAT_SIGNAL_STRENGTH: u32 = 62;
pub const DTV_STAT_CNR: u32 = 63;
pub const DTV_SCRAMBLING_SEQUENCE_INDEX: u32 = 70;

/// Packets of all PIDs of the filter, read from the demux itself.
const DMX_OUT_TSDEMUX_TAP: u32 = 3;
const DMX_PES_OTHER: u32 = 20;

const DMX_CHECK_CRC: u32 = 1;
const DMX_IMMEDIATE_START: u32 = 4;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Voltage {
    V13 = 0,
    V18 = 1,
    Off = 2,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tone {
    On = 0,
    Off = 1,
}

/// The union of struct dtv_property: its largest member ends in a pointer.
pub type PropertyData = [u8; 48 + size_of::<usize>()];

#[repr(C, packed)]
#[derive(Clone, Copy)]
struct Property {
    cmd: u32,
    reserved: [u32; 3],
    data: PropertyData,
    result: i32,
}

#[repr(C)]
struct Properties {
    num: u32,
    props: *mut Property,
}

/// struct dvb_frontend_info up to its last member, which is all that is of interest here.
#[repr(C)]
struct Info {
    name: [u8; 128],
    numbers: [u32; 9],
    caps: u32,
}

/// struct dvb_frontend_event; the old parameters after the status are of no use with S2.
#[repr(C)]
struct Event {
    status: u32,
    parameters: [u32; 9],
}

#[repr(C)]
struct SectionFilter {
    pid: u16,
    filter: [u8; 16],
    mask: [u8; 16],
    mode: [u8; 16],
    timeout: u32,
    flags: u32,
}

/// struct dmx_pes_filter_params; its enums have 32 bits.
#[repr(C)]
struct PesFilter {
    pid: u16,
    input: u32,
    output: u32,
    kind: u32,
    flags: u32,
}

#[cfg(target_pointer_width = "64")]
const _: () = assert!(size_of::<Property>() == 76 && size_of::<Properties>() == 16);
const _: () = assert!(size_of::<Info>() == 168 && size_of::<Event>() == 40 && size_of::<SectionFilter>() == 60);
const _: () = assert!(size_of::<PesFilter>() == 20);

fn property(cmd: u32, value: u32) -> Property {
    let mut data = [0; size_of::<PropertyData>()];
    data[..4].copy_from_slice(&value.to_ne_bytes());
    Property { cmd, reserved: [0; 3], data, result: 0 }
}

pub fn set_properties(fd: impl AsFd, list: &[(u32, u32)]) -> Result<()> {
    let mut props: Vec<Property> = list.iter().map(|&(cmd, value)| property(cmd, value)).collect();
    let arg = Properties { num: props.len() as u32, props: props.as_mut_ptr() };
    // SAFETY: FE_SET_PROPERTY reads a dtv_properties, and `props` outlives the call with `num` entries.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<Properties>(b'o', 82) }, _>::new(arg)) }
}

pub fn get_property(fd: impl AsFd, cmd: u32) -> Result<PropertyData> {
    let mut prop = property(cmd, 0);
    let mut arg = Properties { num: 1, props: &raw mut prop };
    // SAFETY: FE_GET_PROPERTY reads a dtv_properties and fills the one entry it points to, which is `prop`.
    unsafe { ioctl(fd, Updater::<{ opcode::read::<Properties>(b'o', 83) }, _>::new(&mut arg))? };
    Ok(prop.data)
}

pub fn capabilities(fd: impl AsFd) -> Result<u32> {
    // SAFETY: FE_GET_INFO fills a dvb_frontend_info, whose size `Info` has.
    unsafe { ioctl(fd, Getter::<{ opcode::read::<Info>(b'o', 61) }, Info>::new()) }.map(|info| info.caps)
}

/// What the driver calls the tuner.
pub fn name(fd: impl AsFd) -> Result<String> {
    // SAFETY: as above
    let info = unsafe { ioctl(fd, Getter::<{ opcode::read::<Info>(b'o', 61) }, Info>::new()) }?;
    let name = info.name.split(|byte| *byte == 0).next().unwrap_or_default();
    Ok(String::from_utf8_lossy(name).trim().to_owned())
}

pub fn event_status(fd: impl AsFd) -> Result<u32> {
    // SAFETY: FE_GET_EVENT fills a dvb_frontend_event, whose size `Event` has.
    unsafe { ioctl(fd, Getter::<{ opcode::read::<Event>(b'o', 78) }, Event>::new()) }.map(|event| event.status)
}

pub fn read_status(fd: impl AsFd) -> Result<u32> {
    // SAFETY: FE_READ_STATUS fills an enum of 32 bits.
    unsafe { ioctl(fd, Getter::<{ opcode::read::<u32>(b'o', 69) }, u32>::new()) }
}

pub fn read_signal_strength(fd: impl AsFd) -> Result<u16> {
    // SAFETY: FE_READ_SIGNAL_STRENGTH fills a u16.
    unsafe { ioctl(fd, Getter::<{ opcode::read::<u16>(b'o', 71) }, u16>::new()) }
}

pub fn read_snr(fd: impl AsFd) -> Result<u16> {
    // SAFETY: FE_READ_SNR fills a u16.
    unsafe { ioctl(fd, Getter::<{ opcode::read::<u16>(b'o', 72) }, u16>::new()) }
}

pub fn set_tone(fd: impl AsFd, tone: Tone) -> Result<()> {
    // SAFETY: FE_SET_TONE takes the value itself, no pointer.
    unsafe { ioctl(fd, IntegerSetter::<{ opcode::none(b'o', 66) }>::new_usize(tone as usize)) }
}

pub fn set_voltage(fd: impl AsFd, voltage: Voltage) -> Result<()> {
    // SAFETY: FE_SET_VOLTAGE takes the value itself, no pointer.
    unsafe { ioctl(fd, IntegerSetter::<{ opcode::none(b'o', 67) }>::new_usize(voltage as usize)) }
}

/// struct dvb_diseqc_master_cmd
#[repr(C)]
struct DiseqcCommand {
    message: [u8; 6],
    length: u8,
}

/// Up to six bytes; the rest is not sent.
pub fn send_diseqc(fd: impl AsFd, bytes: &[u8]) -> Result<()> {
    let mut arg = DiseqcCommand { message: [0; 6], length: bytes.len().min(6) as u8 };
    arg.message.iter_mut().zip(bytes).for_each(|(to, &from)| *to = from);
    // SAFETY: FE_DISEQC_SEND_MASTER_CMD reads a dvb_diseqc_master_cmd, whose layout `DiseqcCommand` has.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<DiseqcCommand>(b'o', 63) }, _>::new(arg)) }
}

/// The tone burst of a mini switch: its second input or its first.
pub fn send_burst(fd: impl AsFd, second: bool) -> Result<()> {
    // SAFETY: FE_DISEQC_SEND_BURST takes the value itself, no pointer.
    unsafe { ioctl(fd, IntegerSetter::<{ opcode::none(b'o', 65) }>::new_usize(second.into())) }
}

/// Starts a section filter from value, mask and the bits that have to differ. Byte 0 of each is the table id,
/// byte 1 is byte 3 of the section: the length between them cannot be filtered.
pub fn set_section_filter(fd: impl AsFd, pid: u16, [filter, mask, mode]: [[u8; 16]; 3]) -> Result<()> {
    let flags = DMX_CHECK_CRC | DMX_IMMEDIATE_START;
    let arg = SectionFilter { pid, filter, mask, mode, timeout: 0, flags };
    // SAFETY: DMX_SET_FILTER reads a dmx_sct_filter_params, whose layout `SectionFilter` has.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<SectionFilter>(b'o', 43) }, _>::new(arg)) }
}

/// Prepares a filter for whole packets of the frontend; it starts with `start`.
pub fn set_packet_filter(fd: impl AsFd, pid: u16) -> Result<()> {
    let arg = PesFilter { pid, input: 0, output: DMX_OUT_TSDEMUX_TAP, kind: DMX_PES_OTHER, flags: 0 };
    // SAFETY: DMX_SET_PES_FILTER reads a dmx_pes_filter_params, whose layout `PesFilter` has.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<PesFilter>(b'o', 44) }, _>::new(arg)) }
}

/// Another PID for a packet filter, running or not.
pub fn add_pid(fd: impl AsFd, pid: u16) -> Result<()> {
    // SAFETY: DMX_ADD_PID reads a u16.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<u16>(b'o', 51) }, _>::new(pid)) }
}

pub fn remove_pid(fd: impl AsFd, pid: u16) -> Result<()> {
    // SAFETY: DMX_REMOVE_PID reads a u16.
    unsafe { ioctl(fd, Setter::<{ opcode::write::<u16>(b'o', 52) }, _>::new(pid)) }
}

/// Only while the filter does not run.
pub fn set_demux_buffer(fd: impl AsFd, bytes: usize) -> Result<()> {
    // SAFETY: DMX_SET_BUFFER_SIZE takes the value itself, no pointer.
    unsafe { ioctl(fd, IntegerSetter::<{ opcode::none(b'o', 45) }>::new_usize(bytes)) }
}

pub fn start_demux(fd: impl AsFd) -> Result<()> {
    // SAFETY: DMX_START takes nothing.
    unsafe { ioctl(fd, IntegerSetter::<{ opcode::none(b'o', 41) }>::new_usize(0)) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[cfg(target_pointer_width = "64")]
    fn opcodes_match_the_kernel_header() {
        assert_eq!(opcode::write::<Properties>(b'o', 82) as u32, 0x4010_6f52);
        assert_eq!(opcode::read::<Properties>(b'o', 83) as u32, 0x8010_6f53);
        assert_eq!(opcode::read::<Info>(b'o', 61) as u32, 0x80a8_6f3d);
        assert_eq!(opcode::read::<Event>(b'o', 78) as u32, 0x8028_6f4e);
        assert_eq!(opcode::write::<SectionFilter>(b'o', 43) as u32, 0x403c_6f2b);
        assert_eq!(opcode::write::<PesFilter>(b'o', 44) as u32, 0x4014_6f2c);
        assert_eq!(opcode::write::<u16>(b'o', 51) as u32, 0x4002_6f33);
        assert_eq!(opcode::write::<u16>(b'o', 52) as u32, 0x4002_6f34);
        assert_eq!((opcode::none(b'o', 41) as u32, opcode::none(b'o', 45) as u32), (0x6f29, 0x6f2d));
        assert_eq!(std::mem::offset_of!(PesFilter, input), 4);
        assert_eq!(opcode::write::<DiseqcCommand>(b'o', 63) as u32, 0x4007_6f3f);
        assert_eq!(std::mem::offset_of!(SectionFilter, timeout), 0x34);
        assert_eq!(std::mem::offset_of!(Property, data), 0x10);
    }
}
