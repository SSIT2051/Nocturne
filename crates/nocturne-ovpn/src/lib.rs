//! OpenVPN wire framing.
//!
//! This is the start of a new core built on OpenVPN rather than the previous
//! custom transport. It begins where interop begins: the packet header every
//! OpenVPN peer parses first.
//!
//! ```text
//! byte 0      opcode << 3 | key_id
//! bytes 1..9  session id (control packets)
//! bytes 9..   ack array, packet id, payload (per opcode)
//! ```

#![deny(unsafe_code)]

pub mod data;
pub mod keymethod2;
pub mod keys;
pub mod link;
pub mod prf;
pub mod reliability;
pub mod relay;
pub mod session;
pub mod stream;
pub mod tun;
pub mod tls;

/// The opcodes OpenVPN defines. Values are the spec's, not ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum Opcode {
    ControlHardResetClientV1 = 1,
    ControlHardResetServerV1 = 2,
    ControlSoftResetV1 = 3,
    ControlV1 = 4,
    AckV1 = 5,
    DataV1 = 6,
    ControlHardResetClientV2 = 7,
    ControlHardResetServerV2 = 8,
    DataV2 = 9,
}

impl Opcode {
    pub fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte >> 3 {
            1 => Self::ControlHardResetClientV1,
            2 => Self::ControlHardResetServerV1,
            3 => Self::ControlSoftResetV1,
            4 => Self::ControlV1,
            5 => Self::AckV1,
            6 => Self::DataV1,
            7 => Self::ControlHardResetClientV2,
            8 => Self::ControlHardResetServerV2,
            9 => Self::DataV2,
            _ => return None,
        })
    }

    /// Control packets carry a session id; data packets do not.
    pub fn is_control(self) -> bool {
        !matches!(self, Self::DataV1 | Self::DataV2)
    }
}

/// First byte of every OpenVPN packet.
pub fn header_byte(opcode: Opcode, key_id: u8) -> u8 {
    ((opcode as u8) << 3) | (key_id & 0x07)
}

/// Split the first byte into its two fields.
pub fn parse_header_byte(byte: u8) -> Option<(Opcode, u8)> {
    Some((Opcode::from_byte(byte)?, byte & 0x07))
}

/// An 8-byte session identifier.
pub type SessionId = [u8; 8];

/// OpenVPN's P_DATA_V2 data packet prefix, after the header byte.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DataV2 {
    pub peer_id: u32,
    pub packet_id: u64,
}

impl DataV2 {
    /// peer id (4 bytes, big endian) then packet id (8 bytes, big endian).
    pub const LEN: usize = 12;

    pub fn encode(&self) -> [u8; Self::LEN] {
        let mut out = [0u8; Self::LEN];
        out[..4].copy_from_slice(&self.peer_id.to_be_bytes());
        out[4..].copy_from_slice(&self.packet_id.to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < Self::LEN {
            return None;
        }
        Some(Self {
            peer_id: u32::from_be_bytes(bytes[..4].try_into().ok()?),
            packet_id: u64::from_be_bytes(bytes[4..12].try_into().ok()?),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn opcodes_keep_their_spec_values() {
        assert_eq!(Opcode::ControlV1 as u8, 4);
        assert_eq!(Opcode::AckV1 as u8, 5);
        assert_eq!(Opcode::DataV1 as u8, 6);
        assert_eq!(Opcode::ControlHardResetClientV2 as u8, 7);
        assert_eq!(Opcode::ControlHardResetServerV2 as u8, 8);
        assert_eq!(Opcode::DataV2 as u8, 9);
    }

    #[test]
    fn the_header_byte_packs_opcode_and_key_id() {
        assert_eq!(header_byte(Opcode::ControlHardResetClientV2, 0), 0x38);
        assert_eq!(header_byte(Opcode::ControlHardResetServerV2, 0), 0x40);
        assert_eq!(header_byte(Opcode::ControlV1, 0), 0x20);
        assert_eq!(header_byte(Opcode::AckV1, 0), 0x28);
        assert_eq!(header_byte(Opcode::DataV1, 0), 0x30);
        assert_eq!(header_byte(Opcode::DataV2, 0), 0x48);
        assert_eq!(header_byte(Opcode::DataV2, 3), 0x4b);
    }

    #[test]
    fn every_header_byte_round_trips() {
        for opcode in [
            Opcode::ControlV1,
            Opcode::AckV1,
            Opcode::DataV1,
            Opcode::ControlHardResetClientV2,
            Opcode::ControlHardResetServerV2,
            Opcode::DataV2,
        ] {
            for key_id in 0..8u8 {
                let byte = header_byte(opcode, key_id);
                assert_eq!(parse_header_byte(byte), Some((opcode, key_id)));
            }
        }
    }

    #[test]
    fn reserved_opcodes_are_rejected() {
        for opcode in 0u8..=15 {
            if !(1..=9).contains(&opcode) {
                assert!(Opcode::from_byte(opcode << 3).is_none(), "accepted {opcode}");
            }
        }
    }

    #[test]
    fn data_v2_prefix_round_trips() {
        let packet = DataV2 {
            peer_id: 0xdead_beef,
            packet_id: 0x0102_0304_0506_0708,
        };
        let bytes = packet.encode();
        assert_eq!(&bytes[..4], &[0xde, 0xad, 0xbe, 0xef]);
        assert_eq!(DataV2::decode(&bytes), Some(packet));
        assert_eq!(DataV2::decode(&bytes[..11]), None);
    }

    #[test]
    fn control_packets_are_told_apart_from_data() {
        assert!(Opcode::ControlV1.is_control());
        assert!(Opcode::ControlHardResetClientV2.is_control());
        assert!(!Opcode::DataV1.is_control());
        assert!(!Opcode::DataV2.is_control());
    }
}

/// A control packet, as it appears on the wire.
///
/// ```text
/// header byte | session id (8) | ack count (1) | ack ids (4 each)
///             [| remote session id (8), present when ack count > 0]
///             | packet id (4) | payload
/// ```
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ControlPacket {
    pub opcode: Opcode,
    pub key_id: u8,
    pub session_id: SessionId,
    pub ack_ids: Vec<u32>,
    pub remote_session_id: Option<SessionId>,
    pub packet_id: u32,
    pub payload: Vec<u8>,
}

/// Refuse anything larger: a peer that sends thousands of acks is malformed.
pub const MAX_ACKS: usize = 4;

impl ControlPacket {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(1 + 8 + 1 + 4 * self.ack_ids.len() + 16 + self.payload.len());
        out.push(header_byte(self.opcode, self.key_id));
        out.extend_from_slice(&self.session_id);
        out.push(self.ack_ids.len() as u8);
        for id in &self.ack_ids {
            out.extend_from_slice(&id.to_be_bytes());
        }
        if !self.ack_ids.is_empty() {
            out.extend_from_slice(&self.remote_session_id.unwrap_or([0u8; 8]));
        }
        out.extend_from_slice(&self.packet_id.to_be_bytes());
        out.extend_from_slice(&self.payload);
        out
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        let (opcode, key_id) = parse_header_byte(*bytes.first()?)?;
        if !opcode.is_control() {
            return None;
        }
        let mut cursor = 1;
        let session_id: SessionId = bytes.get(cursor..cursor + 8)?.try_into().ok()?;
        cursor += 8;
        let ack_count = *bytes.get(cursor)? as usize;
        cursor += 1;
        if ack_count > MAX_ACKS {
            return None;
        }
        let mut ack_ids = Vec::with_capacity(ack_count);
        for _ in 0..ack_count {
            let raw = bytes.get(cursor..cursor + 4)?;
            ack_ids.push(u32::from_be_bytes(raw.try_into().ok()?));
            cursor += 4;
        }
        let remote_session_id = if ack_count > 0 {
            let id = bytes.get(cursor..cursor + 8)?.try_into().ok()?;
            cursor += 8;
            Some(id)
        } else {
            None
        };
        let packet_id = u32::from_be_bytes(bytes.get(cursor..cursor + 4)?.try_into().ok()?);
        cursor += 4;
        Some(Self {
            opcode,
            key_id,
            session_id,
            ack_ids,
            remote_session_id,
            packet_id,
            payload: bytes[cursor..].to_vec(),
        })
    }
}

#[cfg(test)]
mod control_tests {
    use super::*;

    fn packet(acks: Vec<u32>) -> ControlPacket {
        ControlPacket {
            opcode: Opcode::ControlV1,
            key_id: 0,
            session_id: [0x11; 8],
            ack_ids: acks.clone(),
            remote_session_id: if acks.is_empty() { None } else { Some([0x22; 8]) },
            packet_id: 7,
            payload: b"tls record".to_vec(),
        }
    }

    #[test]
    fn a_control_packet_round_trips_without_acks() {
        let p = packet(vec![]);
        assert_eq!(ControlPacket::decode(&p.encode()), Some(p));
    }

    #[test]
    fn a_control_packet_round_trips_with_acks() {
        let p = packet(vec![1, 2, 3]);
        let bytes = p.encode();
        assert_eq!(bytes[9], 3, "ack count sits right after the session id");
        assert_eq!(ControlPacket::decode(&bytes), Some(p));
    }

    #[test]
    fn a_data_packet_is_not_parsed_as_control() {
        let mut bytes = packet(vec![]).encode();
        bytes[0] = header_byte(Opcode::DataV2, 0);
        assert!(ControlPacket::decode(&bytes).is_none());
    }

    #[test]
    fn a_truncated_packet_is_refused() {
        let bytes = packet(vec![9]).encode();
        // The payload is variable, so only cuts that remove mandatory fields
        // must be refused; a shorter payload is still a valid packet.
        let header_len = 1 + 8 + 1 + 4 + 8 + 4;
        for cut in 1..header_len {
            assert!(
                ControlPacket::decode(&bytes[..cut]).is_none(),
                "accepted {cut} of {header_len} header bytes"
            );
        }
    }

    #[test]
    fn an_absurd_ack_count_is_refused() {
        let mut bytes = packet(vec![]).encode();
        bytes[9] = 200;
        assert!(ControlPacket::decode(&bytes).is_none());
    }
}
