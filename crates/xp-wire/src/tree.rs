//! ErgoTree identity: tree hash, template hash, address and kind.
//!
//! Trees and addresses are read with the Rust Ergo node's own `ergo-ser`, so the explorer
//! derives what the node (and Scala's extra index) derives: the template hash is taken over
//! the received expression bytes, and a P2S address embeds the tree bytes verbatim.
use blake2::{digest::consts::U32, Blake2b, Digest};
use ergo_primitives::reader::VlqReader;
use ergo_ser::address::{decode_address_to_tree_hash, encode_address, NetworkPrefix};
use ergo_ser::ergo_tree::{read_ergo_tree, template_hash_from_bytes, ErgoTree};
use ergo_ser::opcode::Expr;
use ergo_ser::sigma_type::SigmaType;
use ergo_ser::sigma_value::{SigmaBoolean, SigmaValue};
use xp_types::{Hash32, Network, TreeHash};

use crate::WireError;

/// Maps the explorer's [`Network`] onto the address prefix byte the node's crates use. A
/// function rather than a trait impl: both types are foreign to this crate. One place
/// does the mapping, so every address the store writes or reads goes through the same
/// encoding the node uses for the configured network.
pub fn network_prefix(network: Network) -> NetworkPrefix {
    match network {
        Network::Mainnet => NetworkPrefix::Mainnet,
        Network::Testnet => NetworkPrefix::Testnet,
    }
}

pub fn blake2b256(data: &[u8]) -> Hash32 {
    let mut h = Blake2b::<U32>::new();
    h.update(data);
    h.finalize().into()
}

pub fn tree_hash(tree_bytes: &[u8]) -> TreeHash {
    TreeHash(blake2b256(tree_bytes))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum TreeKind {
    P2pk = 0,
    P2s = 1,
    /// A tree that did not parse (its stored address is the tree's hex). Rows written before
    /// the move to the node's crates may also use it for a P2SH-shaped tree.
    Other = 2,
}

#[derive(Debug, Clone)]
pub struct TreeInfo {
    pub template_hash: Hash32,
    pub address: String,
    pub kind: TreeKind,
}

fn parse(tree_bytes: &[u8]) -> Result<ErgoTree, WireError> {
    let mut reader = VlqReader::new(tree_bytes);
    let tree = read_ergo_tree(&mut reader).map_err(|e| WireError::Tree(format!("{e:?}")))?;
    if !reader.is_empty() {
        return Err(WireError::Tree("trailing bytes after ergoTree".into()));
    }
    Ok(tree)
}

pub fn template_hash_of(tree_bytes: &[u8]) -> Result<Hash32, WireError> {
    template_hash_from_bytes(tree_bytes).map_err(|e| WireError::Tree(format!("{e:?}")))
}

pub fn tree_info(network: Network, tree_bytes: &[u8]) -> Result<TreeInfo, WireError> {
    let template_hash = template_hash_of(tree_bytes)?;
    let tree = parse(tree_bytes)?;
    let kind = if is_p2pk(&tree) {
        TreeKind::P2pk
    } else {
        TreeKind::P2s
    };
    Ok(TreeInfo {
        template_hash,
        address: encode_address(network_prefix(network), &tree, tree_bytes),
        kind,
    })
}

/// The rule `encode_address` uses to choose a P2PK over a P2S address (the node's private
/// `detect_p2pk`, Scala's `SigmaPropConstant(ProveDlog(_))`): no segregated constants and a
/// constant `ProveDlog` body. Tests check it against the header of the encoded address.
fn is_p2pk(tree: &ErgoTree) -> bool {
    tree.constants.is_empty()
        && matches!(
            &tree.body,
            Expr::Const {
                tpe: SigmaType::SSigmaProp,
                val: SigmaValue::SigmaProp(SigmaBoolean::ProveDlog(_)),
            }
        )
}

/// The hash of the tree an address locks to, for the configured network, without requiring
/// that tree to have appeared on chain. P2S embeds its tree verbatim; P2PK stands for the
/// canonical `0008cd ‖ pubkey` tree. P2SH is refused: it names no tree that can be indexed.
/// An address of the other network does not decode: its prefix byte fails the check.
pub fn address_tree_hash(network: Network, address: &str) -> Result<TreeHash, WireError> {
    decode_address_to_tree_hash(address, network_prefix(network))
        .map(TreeHash)
        .map_err(|e| WireError::Tree(format!("{e:?}")))
}
