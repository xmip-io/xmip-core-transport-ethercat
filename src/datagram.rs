//! The `EtherCAT` datagram, IEC 61158-4-12: a command, an index the master
//! matches the answer by, an address, the data, and the working counter
//! every slave that acted on it increments. Several ride in one Ethernet
//! frame under the two-byte `EtherCAT` header.
//!
//! The address is two things: for a position or a fixed command it is a
//! sixteen-bit station — a position every slave increments as the frame
//! passes, or the address a slave was configured with — and a sixteen-bit
//! offset into that slave's memory; for a logical command it is thirty-two
//! bits into the memory the fieldbus memory management units map.

use codec::cursor::Cursor;
use codec::writer::ByteWriter;
use net::ceiling;
use transport::TransportError;
use transport::error::{Result, protocol_error};

/// The `EtherType` every `EtherCAT` frame carries.
pub const ETHERTYPE: u16 = 0x88a4;

/// What one standard frame carries after the `EtherCAT` header.
const FRAME_DATA_MAX: usize = ethernet::MTU - 2;

/// The command, index, address, length and interrupt bytes before the data,
/// and the working counter after it.
const DATAGRAM_OVERHEAD: usize = 12;

/// The data one datagram carries when it is alone in a standard frame.
const DATAGRAM_DATA_MAX: usize = FRAME_DATA_MAX - DATAGRAM_OVERHEAD;

/// The eleven bits a length field has.
const LENGTH_MASK: u16 = 0x07ff;
/// The bit of a datagram's length field that says another follows it.
const MORE_FOLLOW: u16 = 0x8000;

/// What a datagram asks of the slaves it reaches.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    Nop = 0,
    /// Auto increment physical read: the slave at position 0 answers.
    Aprd = 1,
    Apwr = 2,
    Aprw = 3,
    /// Configured address physical read: the slave with that station answers.
    Fprd = 4,
    Fpwr = 5,
    Fprw = 6,
    /// Broadcast: every slave answers, and the working counter counts them.
    Brd = 7,
    Bwr = 8,
    Brw = 9,
    /// Logical: the memory the FMMUs map.
    Lrd = 10,
    Lwr = 11,
    Lrw = 12,
    Armw = 13,
    Frmw = 14,
}

/// The command a code names.
impl TryFrom<u8> for Command {
    type Error = TransportError;

    /// # Errors
    /// A code outside the fifteen.
    fn try_from(code: u8) -> Result<Self> {
        Ok(match code {
            0 => Self::Nop,
            1 => Self::Aprd,
            2 => Self::Apwr,
            3 => Self::Aprw,
            4 => Self::Fprd,
            5 => Self::Fpwr,
            6 => Self::Fprw,
            7 => Self::Brd,
            8 => Self::Bwr,
            9 => Self::Brw,
            10 => Self::Lrd,
            11 => Self::Lwr,
            12 => Self::Lrw,
            13 => Self::Armw,
            14 => Self::Frmw,
            other => {
                return Err(protocol_error(format!(
                    "no EtherCAT command has code {other}"
                )));
            }
        })
    }
}

impl Command {
    /// True where the slave fills the data in.
    #[must_use]
    pub const fn reads(self) -> bool {
        matches!(
            self,
            Self::Aprd
                | Self::Aprw
                | Self::Fprd
                | Self::Fprw
                | Self::Brd
                | Self::Brw
                | Self::Lrd
                | Self::Lrw
                | Self::Armw
                | Self::Frmw
        )
    }

    /// True where the slave takes the data.
    #[must_use]
    pub const fn writes(self) -> bool {
        matches!(
            self,
            Self::Apwr
                | Self::Aprw
                | Self::Fpwr
                | Self::Fprw
                | Self::Bwr
                | Self::Brw
                | Self::Lwr
                | Self::Lrw
        )
    }
}

/// One datagram.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Datagram {
    pub command: Command,
    /// The master's mark, echoed so an answer is matched to its question.
    pub index: u8,
    pub address: u32,
    pub interrupt: u16,
    pub data: Vec<u8>,
    /// How many slaves acted on it: zero on the way out.
    pub working_counter: u16,
}

impl Datagram {
    /// A datagram carrying `data`, refusing data over [`DATAGRAM_DATA_MAX`].
    ///
    /// # Errors
    /// Data that no frame carries.
    pub fn new(command: Command, address: u32, data: impl Into<Vec<u8>>) -> Result<Self> {
        let data = data.into();
        ceiling::within(data.len(), DATAGRAM_DATA_MAX, "one datagram carries")?;
        Ok(Self {
            command,
            index: 0,
            address,
            interrupt: 0,
            data,
            working_counter: 0,
        })
    }

    /// A position or fixed command at `station`, `offset` into its memory.
    ///
    /// # Errors
    /// As [`Datagram::new`].
    pub fn at(
        command: Command,
        station: u16,
        offset: u16,
        data: impl Into<Vec<u8>>,
    ) -> Result<Self> {
        Self::new(
            command,
            u32::from(station) | (u32::from(offset) << 16),
            data,
        )
    }

    /// The station half of a physical address.
    #[must_use]
    pub const fn station(&self) -> u16 {
        (self.address & 0xffff) as u16
    }

    /// The offset half of a physical address.
    #[must_use]
    pub const fn offset(&self) -> u16 {
        (self.address >> 16) as u16
    }

    /// The station half replaced, as a slave passing a position command
    /// increments it.
    pub const fn set_station(&mut self, station: u16) {
        self.address = (self.address & 0xffff_0000) | station as u32;
    }
}

/// `datagrams` as the payload of one frame, under the `EtherCAT` header.
///
/// # Errors
/// No datagrams, or more than one frame carries.
pub fn encode(datagrams: &[Datagram]) -> Result<Vec<u8>> {
    if datagrams.is_empty() {
        return Err(protocol_error("a frame with no datagram"));
    }
    // A length past what a usize holds is past the ceiling as well.
    let length = datagrams
        .iter()
        .map(|datagram| datagram.data.len().saturating_add(DATAGRAM_OVERHEAD))
        .fold(0, usize::saturating_add);
    ceiling::within(length, FRAME_DATA_MAX, "one frame's datagrams carry")?;
    let mut out = Vec::with_capacity(length.saturating_add(2));
    out.u16_le(eleven_bits(length)? | 0x1000);
    let mut remaining = datagrams.iter().peekable();
    while let Some(datagram) = remaining.next() {
        let mut len = eleven_bits(datagram.data.len())?;
        if remaining.peek().is_some() {
            len |= MORE_FOLLOW;
        }
        out.byte(datagram.command as u8)
            .byte(datagram.index)
            .u32_le(datagram.address)
            .u16_le(len)
            .u16_le(datagram.interrupt)
            .bytes(&datagram.data)
            .u16_le(datagram.working_counter);
    }
    Ok(out)
}

/// `length` as the eleven bits a length field has: a slave's ring encodes
/// again what it decoded, so a length here may have come off the wire.
fn eleven_bits(length: usize) -> Result<u16> {
    u16::try_from(length)
        .ok()
        .filter(|bits| *bits <= LENGTH_MASK)
        .ok_or_else(|| {
            protocol_error(format!(
                "{length} bytes is more than an EtherCAT length says"
            ))
        })
}

/// The datagrams one frame's payload carries.
///
/// # Errors
/// A header that is not type 1, a length past the end, a command no slave
/// knows, or a last datagram that says more follow.
pub fn decode(payload: &[u8]) -> Result<Vec<Datagram>> {
    let mut cursor = Cursor::new(payload);
    let header = cursor
        .u16_le()
        .map_err(|short| protocol_error(format!("shorter than an EtherCAT header: {short}")))?;
    if header >> 12 != 1 {
        return Err(protocol_error("an EtherCAT header that is not type 1"));
    }
    let mut body = Cursor::new(cursor.take(usize::from(header & LENGTH_MASK)).map_err(
        |short| {
            protocol_error(format!(
                "an EtherCAT length past the end of the frame: {short}"
            ))
        },
    )?);
    let mut datagrams = Vec::new();
    loop {
        let mut fixed = Cursor::new(body.take(10).map_err(|short| {
            protocol_error(format!("a datagram shorter than its header: {short}"))
        })?);
        let command = Command::try_from(fixed.byte()?)?;
        let index = fixed.byte()?;
        let address = fixed.u32_le()?;
        let len = fixed.u16_le()?;
        let interrupt = fixed.u16_le()?;
        let data = body
            .take(usize::from(len & LENGTH_MASK))
            .map_err(|short| protocol_error(format!("a datagram length past the end: {short}")))?;
        let working_counter = body.u16_le().map_err(|short| {
            protocol_error(format!("a datagram without its working counter: {short}"))
        })?;
        datagrams.push(Datagram {
            command,
            index,
            address,
            interrupt,
            data: data.to_vec(),
            working_counter,
        });
        if len & MORE_FOLLOW == 0 {
            break;
        }
    }
    if !body.is_empty() {
        return Err(protocol_error("bytes after the last datagram"));
    }
    Ok(datagrams)
}

#[cfg(test)]
#[expect(
    clippy::indexing_slicing,
    reason = "a test reads and breaks the frames it built at known places"
)]
mod tests {
    use super::*;

    #[test]
    fn two_datagrams_ride_one_frame_and_decode_back() {
        let mut first = Datagram::at(Command::Fpwr, 0x1001, 0x1000, [1, 2, 3]).expect("fpwr");
        first.index = 7;
        let second = Datagram::at(Command::Fprd, 0x1001, 0x0130, [0, 0]).expect("fprd");
        let payload = encode(&[first.clone(), second.clone()]).expect("encode");
        assert_eq!(&payload[..2], &[0x1d, 0x10], "29 bytes, type 1");
        assert_eq!(&payload[2..8], &[5, 7, 0x01, 0x10, 0x00, 0x10]);
        assert_eq!(&payload[8..10], &[0x03, 0x80], "three bytes, more follow");
        let back = decode(&payload).expect("decode");
        assert_eq!(back, vec![first, second]);
        assert_eq!(back[1].station(), 0x1001);
        assert_eq!(back[1].offset(), 0x0130);
    }

    #[test]
    fn a_position_is_incremented_as_a_slave_passes_it() {
        let mut datagram = Datagram::at(Command::Aprd, 0, 0x0010, [0; 2]).expect("aprd");
        datagram.set_station(datagram.station().wrapping_add(1));
        assert_eq!(datagram.station(), 1);
        assert_eq!(datagram.offset(), 0x0010);
        assert!(Command::Aprd.reads());
        assert!(!Command::Aprd.writes());
        assert!(Command::Lrw.reads() && Command::Lrw.writes());
        assert!(!Command::Nop.reads() && !Command::Nop.writes());
        assert_eq!(Command::try_from(14).expect("frmw"), Command::Frmw);
    }

    #[test]
    fn what_is_not_an_ethercat_frame_is_refused() {
        assert!(decode(&[0x02]).is_err(), "short");
        assert!(
            decode(&[0x0c, 0x20, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]).is_err(),
            "type 2"
        );
        assert!(decode(&[0x0c, 0x10, 0, 0]).is_err(), "length past the end");
        let mut bad = encode(&[Datagram::new(Command::Nop, 0, []).expect("nop")]).expect("ok");
        bad[2] = 15;
        assert!(decode(&bad).is_err(), "command 15");
        let mut more = encode(&[Datagram::new(Command::Nop, 0, []).expect("nop")]).expect("ok");
        more[9] = 0x80;
        assert!(decode(&more).is_err(), "the last says more follow");
        assert!(encode(&[]).is_err(), "no datagram");
        assert!(Datagram::new(Command::Lwr, 0, [0; DATAGRAM_DATA_MAX + 1]).is_err());
        let one = Datagram::new(Command::Lwr, 0, [0; DATAGRAM_DATA_MAX]).expect("brim");
        assert!(encode(&[one.clone(), one]).is_err(), "two at the brim");
        assert!(Command::try_from(15).is_err());
    }
}
