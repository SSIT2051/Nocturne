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
