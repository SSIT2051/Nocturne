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
    pub phrase: String,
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
        std::fs::read_to_string(path())
            .ok()
            .and_then(|text| serde_json::from_str(&text).ok())
            .unwrap_or_default()
    }

    pub fn save(&self) -> std::io::Result<()> {
        let path = path();
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&path, serde_json::to_vec_pretty(self).unwrap())?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600));
        }
        Ok(())
    }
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
