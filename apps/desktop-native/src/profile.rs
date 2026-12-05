//! Local state for the native client.
//!
//! The profile holds the recovery phrase because this process is the one that
//! signs receipts; it never leaves the machine. The file is written with mode
//! 0600 on Unix.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Profile {
    pub onboarded: bool,
    pub wants_crypto: bool,
    pub display_name: String,
    /// Only ever populated in memory. On disk the phrase lives in
    /// `phrase_sealed`, encrypted with the device key.
    #[serde(default, skip_serializing)]
    pub phrase: String,
    /// `salt(32) || nonce(12) || ciphertext`, hex encoded.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub phrase_sealed: Option<String>,
    pub node_url: String,
    pub connect_on_launch: bool,
    pub relay_when_idle: bool,
    pub relay_port: u16,
    pub price_per_mb: u64,
    pub dark: bool,
    /// Comma separated hosts that skip the relay.
    pub bypass: String,
    /// Refuse IPv6 destinations instead of leaking them.
    pub block_ipv6: bool,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            onboarded: false,
            wants_crypto: false,
            display_name: String::new(),
            phrase: String::new(),
            phrase_sealed: None,
            node_url: "http://127.0.0.1:8545".into(),
            connect_on_launch: false,
            relay_when_idle: false,
            relay_port: 9000,
            price_per_mb: 1_000,
            dark: true,
            bypass: String::new(),
            block_ipv6: true,
        }
    }
}

pub fn path() -> PathBuf {
    let base = dirs::config_dir().unwrap_or_else(|| PathBuf::from("."));
    base.join("nocturne").join("profile.json")
}

impl Profile {
    pub fn load() -> Self {
        let mut profile: Profile = std::fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default();
        if let Some(sealed) = profile.phrase_sealed.clone() {
            if profile.phrase.is_empty() {
                if let Ok(key) = device_key() {
                    if let Ok(phrase) = open_phrase(&key, &sealed) {
                        profile.phrase = phrase;
                    }
                }
            }
        }
        // A profile written before encryption existed still holds plaintext;
        // saving it once moves the phrase into `phrase_sealed`.
        if !profile.phrase.is_empty() && profile.phrase_sealed.is_none() {
            let _ = profile.save();
        }
        profile
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut copy = self.clone();
        if !copy.phrase.is_empty() {
            let key = device_key()?;
            copy.phrase_sealed = Some(seal_phrase(&key, &copy.phrase)?);
            copy.phrase.clear();
        }
        std::fs::write(&path, serde_json::to_vec_pretty(&copy).unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
}

/// Thirty-two bytes from the kernel, kept next to the profile with mode 0600.
fn device_key() -> std::io::Result<[u8; 32]> {
    let path = path().with_file_name("device.key");
    if let Ok(bytes) = std::fs::read(&path) {
        if bytes.len() == 32 {
            let mut key = [0u8; 32];
            key.copy_from_slice(&bytes);
            return Ok(key);
        }
    }
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut key = [0u8; 32];
    random_bytes(&mut key)?;
    std::fs::write(&path, key)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
    }
    Ok(key)
}

fn random_nonce() -> std::io::Result<[u8; 12]> {
    let mut nonce = [0u8; 12];
    random_bytes(&mut nonce)?;
    Ok(nonce)
}

fn random_bytes(buf: &mut [u8]) -> std::io::Result<()> {
    getrandom::getrandom(buf).map_err(|e| std::io::Error::other(e.to_string()))
}

/// Encrypt the phrase under a key derived from the device key and a fresh
/// salt, so two machines never share a key even with the same phrase.
fn seal_phrase(device: &[u8; 32], phrase: &str) -> std::io::Result<String> {
    let mut salt = [0u8; 32];
    random_bytes(&mut salt)?;
    let key = derive(device, &salt);
    let nonce = random_nonce()?;
    let sealed = nocturne_crypto::aead::seal(&key, &nonce, b"nocturne-profile", phrase.as_bytes())
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    let mut out = Vec::with_capacity(44 + sealed.len());
    out.extend_from_slice(&salt);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&sealed);
    Ok(hex::encode(out))
}

fn open_phrase(device: &[u8; 32], sealed_hex: &str) -> std::io::Result<String> {
    let raw = hex::decode(sealed_hex).map_err(|e| std::io::Error::other(e.to_string()))?;
    if raw.len() < 44 {
        return Err(std::io::Error::other("sealed phrase is too short"));
    }
    let mut salt = [0u8; 32];
    salt.copy_from_slice(&raw[..32]);
    let mut nonce = [0u8; 12];
    nonce.copy_from_slice(&raw[32..44]);
    let key = derive(device, &salt);
    let plain = nocturne_crypto::aead::open(&key, &nonce, b"nocturne-profile", &raw[44..])
        .map_err(|e| std::io::Error::other(e.to_string()))?;
    String::from_utf8(plain).map_err(|e| std::io::Error::other(e.to_string()))
}

fn derive(device: &[u8; 32], salt: &[u8]) -> [u8; 32] {
    let mut key = [0u8; 32];
    key.copy_from_slice(&nocturne_crypto::kdf::hkdf(salt, device, b"nocturne-profile-key", 32));
    key
}

/// Twelve words from the same list the browser uses, so a phrase written on
/// one platform restores on another.
const WORDS: &[&str] = &[
    "amber", "anchor", "aspen", "atlas", "aurora", "basalt", "beacon", "birch", "bramble",
    "breeze", "canyon", "cedar", "cinder", "citrus", "clover", "cobalt", "comet", "copper",
    "coral", "cove", "crimson", "crystal", "cypress", "dawn", "delta", "drift", "dune", "dusk",
    "ember", "estuary", "falcon", "fern", "flint", "fog", "forest", "frost", "garnet", "glacier",
    "granite", "grove", "harbor", "hazel", "hollow", "indigo", "island", "ivory", "jasper",
    "juniper", "kelp", "lagoon", "lantern", "larch", "lumen", "maple", "marble", "meadow", "mesa",
    "mist", "monsoon", "moss", "nebula", "night", "north", "oak", "obsidian", "ocean", "olive",
    "onyx", "orbit", "otter", "pebble", "pine", "plum", "prairie", "quartz", "quill", "rain",
    "raven", "reef", "ridge", "river", "rowan", "ruby", "saffron", "sage", "sand", "shadow",
    "silk", "silver", "slate", "snow", "solar", "sparrow", "spruce", "star", "stone", "storm",
    "summit", "surf", "tide", "timber", "topaz", "trail", "tundra", "umber", "valley", "velvet",
    "violet", "willow", "wind", "winter", "wolf", "zenith", "zephyr", "acorn", "alder", "arrow",
    "bay", "bloom", "cloud", "elm", "field", "haze", "iris", "jade", "kite", "lake",
];

pub fn new_phrase() -> String {
    use rand::Rng;
    let mut rng = rand::thread_rng();
    (0..12)
        .map(|_| WORDS[rng.gen_range(0..WORDS.len())])
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    const PHRASE: &str = "amber anchor aspen atlas aurora basalt beacon birch bramble breeze canyon cedar";

    #[test]
    fn sealed_phrase_round_trips() {
        let device = [7u8; 32];
        let sealed = seal_phrase(&device, PHRASE).unwrap();
        assert!(!sealed.contains("amber"));
        assert_eq!(open_phrase(&device, &sealed).unwrap(), PHRASE);
    }

    #[test]
    fn another_device_key_cannot_open_it() {
        let sealed = seal_phrase(&[7u8; 32], PHRASE).unwrap();
        assert!(open_phrase(&[8u8; 32], &sealed).is_err());
    }

    #[test]
    fn plaintext_never_reaches_the_json() {
        let mut profile = Profile { phrase: PHRASE.into(), ..Profile::default() };
        let json = serde_json::to_string(&profile).unwrap();
        assert!(!json.contains("amber"), "plaintext in json: {json}");
        profile.phrase_sealed = Some(seal_phrase(&[7u8; 32], PHRASE).unwrap());
        profile.phrase.clear();
        let json = serde_json::to_string(&profile).unwrap();
        assert!(!json.contains("amber"), "plaintext in sealed json: {json}");
        assert!(json.contains("phrase_sealed"));
    }
}
