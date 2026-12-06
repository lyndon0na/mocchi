use std::sync::{Arc, Mutex, OnceLock};

use librqbit::{dht::Id20, PeerFilter};

const MAX_RULES: usize = 128;
const MAX_RULE_LEN: usize = 128;

/// Common clients that are widely treated as leech-only in public swarms.
///
/// Keep this list conservative: do not add general-purpose clients such as
/// BitComet, Transmission or qBittorrent.
pub const DEFAULT_PEER_BLACKLIST: &str = "\
# 常见吸血客户端：迅雷 / QQ旋风 / 百度网盘 / Xfplay / DLBT / Cacao
peer:-XL
peer:-SD
peer:-XF
peer:-QD
peer:-BN
peer:-DL
client:Xunlei
client:Thunder
client:QQ旋风
client:Baidu
client:Xfplay
client:DLBT
client:Cacao";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Target {
    Any,
    PeerId,
    Client,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Rule {
    target: Target,
    needle: String,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Blacklist {
    rules: Vec<Rule>,
}

impl Blacklist {
    fn parse(text: &str) -> Self {
        let mut rules = Vec::new();
        for raw in text.split(['\n', ',', ';']) {
            let raw = raw.split('#').next().unwrap_or_default().trim();
            if raw.is_empty() || rules.len() >= MAX_RULES {
                continue;
            }
            let (target, value) = if let Some(value) =
                strip_prefix_ci(raw, "peer:").or_else(|| strip_prefix_ci(raw, "peer_id:"))
            {
                (Target::PeerId, value)
            } else if let Some(value) =
                strip_prefix_ci(raw, "client:").or_else(|| strip_prefix_ci(raw, "client_name:"))
            {
                (Target::Client, value)
            } else {
                (Target::Any, raw)
            };
            let needle = value.trim().to_lowercase();
            if needle.is_empty() || needle.chars().count() > MAX_RULE_LEN {
                continue;
            }
            let rule = Rule { target, needle };
            if !rules.contains(&rule) {
                rules.push(rule);
            }
        }
        Self { rules }
    }

    fn matches_peer_id(&self, peer_id: &Id20) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let raw = String::from_utf8_lossy(&peer_id.0).to_lowercase();
        let hex = peer_id.as_string();
        self.rules.iter().any(|rule| {
            rule.target != Target::Client
                && (raw.contains(&rule.needle) || hex.contains(&rule.needle))
        })
    }

    fn matches_client(&self, client_name: Option<&[u8]>) -> bool {
        let Some(client_name) = client_name else {
            return false;
        };
        let client_name = String::from_utf8_lossy(client_name).to_lowercase();
        self.rules
            .iter()
            .any(|rule| rule.target != Target::PeerId && client_name.contains(&rule.needle))
    }
}

fn strip_prefix_ci<'a>(text: &'a str, prefix: &str) -> Option<&'a str> {
    text.get(..prefix.len())
        .filter(|head| head.eq_ignore_ascii_case(prefix))
        .map(|_| &text[prefix.len()..])
}

static PEER_BLACKLIST: OnceLock<Mutex<Blacklist>> = OnceLock::new();
static PEER_FILTER: OnceLock<Arc<dyn PeerFilter>> = OnceLock::new();

fn blacklist() -> &'static Mutex<Blacklist> {
    PEER_BLACKLIST.get_or_init(|| Mutex::new(Blacklist::default()))
}

/// Replace the shared BT peer blacklist.
///
/// Rules are split by newline, comma or semicolon, are case-insensitive and
/// use substring matching. `peer:` restricts a rule to the raw / hex peer ID,
/// `client:` to the BEP-10 client name; without a prefix both are checked.
pub fn set_peer_blacklist(text: &str) {
    let parsed = Blacklist::parse(text);
    *blacklist()
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = parsed;
}

pub(crate) fn peer_filter() -> Arc<dyn PeerFilter> {
    PEER_FILTER
        .get_or_init(|| Arc::new(SharedPeerFilter))
        .clone()
}

struct SharedPeerFilter;

impl PeerFilter for SharedPeerFilter {
    fn check_handshake(&self, peer_id: &Id20, _info_hash: &Id20) -> Result<(), &'static str> {
        if blacklist()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .matches_peer_id(peer_id)
        {
            Err("peer_id matched BT blacklist")
        } else {
            Ok(())
        }
    }

    fn check_extended_handshake(
        &self,
        _peer_id: &Id20,
        _info_hash: &Id20,
        client_name: Option<&[u8]>,
    ) -> Result<(), &'static str> {
        if blacklist()
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .matches_client(client_name)
        {
            Err("client name matched BT blacklist")
        } else {
            Ok(())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn peer_id() -> Id20 {
        Id20::new(*b"-XL0018-123456789012")
    }

    #[test]
    fn parses_targets_comments_and_duplicates() {
        let list =
            Blacklist::parse(" Xunlei , # comment\npeer:-XL0018-\nCLIENT:QBitTorrent\nxunlei\n");
        assert_eq!(
            list.rules,
            [
                Rule {
                    target: Target::Any,
                    needle: "xunlei".into()
                },
                Rule {
                    target: Target::PeerId,
                    needle: "-xl0018-".into()
                },
                Rule {
                    target: Target::Client,
                    needle: "qbittorrent".into()
                },
            ]
        );
    }

    #[test]
    fn matches_raw_and_hex_peer_id_case_insensitively() {
        let list = Blacklist::parse("peer:-xl0018-");
        assert!(list.matches_peer_id(&peer_id()));

        let hex = peer_id().as_string();
        let list = Blacklist::parse(&format!("peer:{}", hex.to_uppercase()));
        assert!(list.matches_peer_id(&peer_id()));
    }

    #[test]
    fn client_rules_do_not_match_peer_id_and_vice_versa() {
        let peer_only = Blacklist::parse("peer:qbit");
        assert!(!peer_only.matches_client(Some(b"qBittorrent 5.0")));

        let client_only = Blacklist::parse("client:-xl0018-");
        assert!(!client_only.matches_peer_id(&peer_id()));
        assert!(client_only.matches_client(Some(b"Xunlei -XL0018-")));
    }

    #[test]
    fn empty_and_overlong_rules_are_ignored() {
        let long = "a".repeat(MAX_RULE_LEN + 1);
        let list = Blacklist::parse(&format!("\n, ;{long}\nclient:"));
        assert!(list.rules.is_empty());
    }

    #[test]
    fn defaults_block_known_leechers_but_not_regular_clients() {
        let list = Blacklist::parse(DEFAULT_PEER_BLACKLIST);
        assert!(list.matches_peer_id(&Id20::new(*b"-XL0018-123456789012")));
        assert!(list.matches_client(Some(b"Xunlei 1.0")));
        assert!(list.matches_client(Some(b"DLBT 1.0")));

        assert!(!list.matches_peer_id(&Id20::new(*b"-qB5000-123456789012")));
        assert!(!list.matches_client(Some(b"qBittorrent 5.0")));
        assert!(!list.matches_client(Some(b"BitComet 2.0")));
    }
}
