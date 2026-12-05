//! Key block layout for key method 2.
//!
//! The TLS handshake yields key material; OpenVPN splits it into four keys —
//! client cipher, server cipher, client MAC, server MAC — and rotates the
//! block on every key id. This module does the splitting and the rotation, and
//! refuses short material rather than silently deriving a truncated key.

/// Bytes reserved per key id in the expanded block.
pub const KEY_ID_STRIDE: usize = 256;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyPair {
    pub send_cipher: Vec<u8>,
    pub send_mac: Vec<u8>,
    pub recv_cipher: Vec<u8>,
    pub recv_mac: Vec<u8>,
}

/// Split material into the four keys, from the client's point of view.
///
/// Layout: client cipher, server cipher, client MAC, server MAC. The client
/// sends with the client keys and receives with the server keys.
pub fn split(material: &[u8], cipher_len: usize, mac_len: usize) -> Option<KeyPair> {
    if cipher_len == 0 || mac_len == 0 {
        return None;
    }
    let needed = 2 * cipher_len + 2 * mac_len;
    if material.len() < needed {
        return None;
    }
    let mut cursor = 0;
    let mut take = |len: usize| {
        let slice = material[cursor..cursor + len].to_vec();
        cursor += len;
        slice
    };
    let client_cipher = take(cipher_len);
    let server_cipher = take(cipher_len);
    let client_mac = take(mac_len);
    let server_mac = take(mac_len);
    Some(KeyPair {
        send_cipher: client_cipher,
        send_mac: client_mac,
        recv_cipher: server_cipher,
        recv_mac: server_mac,
    })
}

/// The block belonging to `key_id`, from a material buffer laid out in
/// `KEY_ID_STRIDE`-sized slots.
pub fn for_key_id(material: &[u8], key_id: u8, cipher_len: usize, mac_len: usize) -> Option<KeyPair> {
    let start = (key_id as usize).checked_mul(KEY_ID_STRIDE)?;
    let end = start.checked_add(KEY_ID_STRIDE)?;
    split(material.get(start..end)?, cipher_len, mac_len)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn material(len: usize) -> Vec<u8> {
        (0..len).map(|i| i as u8).collect()
    }

    #[test]
    fn the_four_keys_come_out_in_order_and_sized() {
        let m = material(2 * 16 + 2 * 32);
        let k = split(&m, 16, 32).expect("split");
        assert_eq!(k.send_cipher, m[..16]);
        assert_eq!(k.recv_cipher, m[16..32]);
        assert_eq!(k.send_mac, m[32..64]);
        assert_eq!(k.recv_mac, m[64..96]);
    }

    #[test]
    fn no_two_keys_are_equal() {
        let m = material(96);
        let k = split(&m, 16, 32).expect("split");
        assert_ne!(k.send_cipher, k.recv_cipher);
        assert_ne!(k.send_mac, k.recv_mac);
        assert_ne!(k.send_cipher, k.send_mac);
    }

    #[test]
    fn short_material_is_refused() {
        assert!(split(&material(95), 16, 32).is_none());
        assert!(split(&material(200), 64, 64).is_none(), "needs 256 bytes for four 64-byte keys");
        assert!(split(&material(96), 0, 32).is_none());
        assert!(split(&material(96), 16, 0).is_none());
    }

    /// One distinct byte value per slot, so a slot boundary is visible.
    fn slots(count: usize) -> Vec<u8> {
        let mut out = Vec::with_capacity(KEY_ID_STRIDE * count);
        for slot in 0..count {
            out.extend(std::iter::repeat((slot as u8) + 1).take(KEY_ID_STRIDE));
        }
        out
    }

    #[test]
    fn each_key_id_reads_its_own_slot() {
        let m = slots(3);
        let zero = for_key_id(&m, 0, 16, 32).expect("id 0");
        let one = for_key_id(&m, 1, 16, 32).expect("id 1");
        assert_ne!(zero.send_cipher, one.send_cipher);
        assert_eq!(one.send_cipher, m[KEY_ID_STRIDE..KEY_ID_STRIDE + 16]);
    }

    #[test]
    fn a_key_id_past_the_material_is_refused() {
        let m = material(KEY_ID_STRIDE);
        assert!(for_key_id(&m, 1, 16, 32).is_none());
        assert!(for_key_id(&m, 255, 16, 32).is_none());
    }
}

/// Keys currently usable, so a renegotiation can overlap.
///
/// A soft reset installs a new key id while the old one may still be in
/// flight. Both stay valid until the old id is explicitly retired; dropping
/// the old key the moment the new one arrives would break every packet the
/// peer sent before it saw the reset.
#[derive(Debug, Default)]
pub struct KeyRing {
    slots: Vec<(u8, KeyPair)>,
}

impl KeyRing {
    pub fn new() -> Self {
        Self::default()
    }

    /// Install a key id. Replaces any existing entry with the same id.
    pub fn install(&mut self, key_id: u8, pair: KeyPair) {
        self.slots.retain(|(id, _)| *id != key_id);
        self.slots.push((key_id, pair));
    }

    pub fn get(&self, key_id: u8) -> Option<&KeyPair> {
        self.slots.iter().find(|(id, _)| *id == key_id).map(|(_, k)| k)
    }

    /// Retire an old id once its packets can no longer arrive.
    pub fn retire(&mut self, key_id: u8) -> bool {
        let before = self.slots.len();
        self.slots.retain(|(id, _)| *id != key_id);
        self.slots.len() != before
    }

    pub fn ids(&self) -> Vec<u8> {
        self.slots.iter().map(|(id, _)| *id).collect()
    }
}

#[cfg(test)]
mod ring_tests {
    use super::*;

    fn pair(fill: u8) -> KeyPair {
        KeyPair {
            send_cipher: vec![fill; 16],
            send_mac: vec![fill; 32],
            recv_cipher: vec![fill; 16],
            recv_mac: vec![fill; 32],
        }
    }

    #[test]
    fn an_installed_key_is_readable() {
        let mut ring = KeyRing::new();
        ring.install(1, pair(7));
        assert_eq!(ring.get(1), Some(&pair(7)));
        assert_eq!(ring.get(0), None);
    }

    #[test]
    fn renegotiation_overlaps_both_ids() {
        let mut ring = KeyRing::new();
        ring.install(0, pair(1));
        ring.install(1, pair(2));
        assert!(ring.get(0).is_some(), "the old id must still decrypt");
        assert!(ring.get(1).is_some());
    }

    #[test]
    fn retiring_drops_only_that_id() {
        let mut ring = KeyRing::new();
        ring.install(0, pair(1));
        ring.install(1, pair(2));
        assert!(ring.retire(0));
        assert_eq!(ring.get(0), None);
        assert!(ring.get(1).is_some());
        assert!(!ring.retire(0), "retiring twice reports nothing to do");
    }

    #[test]
    fn reinstalling_an_id_replaces_it() {
        let mut ring = KeyRing::new();
        ring.install(1, pair(1));
        ring.install(1, pair(9));
        assert_eq!(ring.get(1), Some(&pair(9)));
        assert_eq!(ring.ids(), vec![1]);
    }
}
