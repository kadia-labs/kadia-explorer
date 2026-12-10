//! Which Ergo chain an explorer indexes: mainnet or testnet.
//!
//! The network decides the address prefix byte, the chain-spec genesis records that are
//! recognized for supply and exact history, and the human-facing labels. It is set once per
//! process (config `network = "mainnet" | "testnet"`, default mainnet) and recorded in the
//! database when the store is first created, so a database of one network can never be opened
//! by a process configured for the other.

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Network {
    #[default]
    Mainnet,
    Testnet,
}

/// Stored in the database meta table as [`Network::tag`]; see `xp_store::tables::META_NETWORK`.
pub const TAG_MAINNET: u8 = 0;
pub const TAG_TESTNET: u8 = 1;

impl Network {
    /// The lowercase name used in configuration files, API messages and UI labels.
    pub fn name(self) -> &'static str {
        match self {
            Network::Mainnet => "mainnet",
            Network::Testnet => "testnet",
        }
    }

    /// The single byte recorded in the database meta table for this network.
    pub fn tag(self) -> u8 {
        match self {
            Network::Mainnet => TAG_MAINNET,
            Network::Testnet => TAG_TESTNET,
        }
    }

    /// The network a stored [`Network::tag`] byte names, or `None` for any other byte.
    pub fn from_tag(tag: u8) -> Option<Network> {
        match tag {
            TAG_MAINNET => Some(Network::Mainnet),
            TAG_TESTNET => Some(Network::Testnet),
            _ => None,
        }
    }
}

impl std::fmt::Display for Network {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name())
    }
}

impl std::str::FromStr for Network {
    type Err = crate::TypesError;
    fn from_str(s: &str) -> Result<Self, Self::Err> {
        match s {
            "mainnet" => Ok(Network::Mainnet),
            "testnet" => Ok(Network::Testnet),
            other => Err(crate::TypesError::BadValue(other.to_owned())),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_is_mainnet() {
        assert_eq!(Network::default(), Network::Mainnet);
        assert_eq!(Network::default().name(), "mainnet");
    }

    #[test]
    fn serde_round_trips_lowercase_names() {
        for (network, text) in [
            (Network::Mainnet, "\"mainnet\""),
            (Network::Testnet, "\"testnet\""),
        ] {
            assert_eq!(serde_json::to_string(&network).unwrap(), text);
            assert_eq!(serde_json::from_str::<Network>(text).unwrap(), network);
        }
        assert!(serde_json::from_str::<Network>("\"main\"").is_err());
        assert!(serde_json::from_str::<Network>("\"TESTNET\"").is_err());
    }

    #[test]
    fn toml_deserialize_accepts_only_the_two_names() {
        #[derive(Deserialize, Debug)]
        struct Cfg {
            #[serde(default)]
            network: Network,
        }
        let cfg: Cfg = toml::from_str("").unwrap();
        assert_eq!(cfg.network, Network::Mainnet);
        let cfg: Cfg = toml::from_str("network = \"testnet\"").unwrap();
        assert_eq!(cfg.network, Network::Testnet);
        let err = toml::from_str::<Cfg>("network = \"stagenet\"").unwrap_err();
        assert!(
            err.to_string().contains("stagenet"),
            "error must name the bad value: {err}"
        );
    }

    #[test]
    fn tags_round_trip_and_reject_other_bytes() {
        for network in [Network::Mainnet, Network::Testnet] {
            assert_eq!(Network::from_tag(network.tag()), Some(network));
        }
        assert_eq!(Network::from_tag(2), None);
        assert_eq!(Network::from_tag(0xFF), None);
    }

    #[test]
    fn from_str_accepts_only_the_two_names() {
        assert_eq!("mainnet".parse::<Network>().unwrap(), Network::Mainnet);
        assert_eq!("testnet".parse::<Network>().unwrap(), Network::Testnet);
        assert!("Mainnet".parse::<Network>().is_err());
    }
}
