//! Tree identity moved from ergo-lib (sigma-rust) to the Rust node's `ergo-ser`. Rows the store
//! already holds were written by the ergo-lib version, so for every tree in the block fixtures
//! the new template hash, address and kind must equal the old ones — except for a tree whose
//! bytes are encoded non-canonically. ergo-lib re-serialised such a tree before hashing its
//! template and embedding it in a P2S address, so both values described a different tree.
//! The node's values for that box are pinned below.
use ergo_lib::ergotree_ir::chain::address::{Address, AddressEncoder, NetworkPrefix};
use ergo_lib::ergotree_ir::ergo_tree::ErgoTree;
use ergo_lib::ergotree_ir::serialization::SigmaSerializable;
use xp_types::Network;
use xp_wire::tree::{address_tree_hash, blake2b256, tree_hash};
use xp_wire::{decode_block, tree_info, TreeKind};

const BLOCKS: [u32; 5] = [453051, 1702686, 1866000, 1866001, 1866002];

/// The output of block 1702686 whose ErgoTree is encoded non-canonically (see boxser.rs).
const NON_CANONICAL_BOX: &str = "e75700ef081f64e6c5df7084840078b31d13eeb427fb3e30cef629d7cbb31394";
/// What the Rust node returns for that box (2026-11-28): `address` from
/// `/blockchain/box/byId/{id}`; the template is the hash whose
/// `/blockchain/box/byTemplateHash/{hash}` lists it. ergo-lib gave the 12-character address
/// `3Exx4nCcyHmF` and template `c7a49b39…`, under which the node lists no box.
const NODE_ADDRESS: &str =
    "FCQaVM8G3uKWZR8TPU7JRKvDAF1178ihJt1ivKMHa3b6TPPvsp4HEUogp5ejGSykFdGsjHm59";
const NODE_TEMPLATE: &str = "c7f899c5518eddc86a5052a932551fd54706cd8d12641150b160c25cdbd4befd";

/// The ergo-lib implementation this crate used before, kept verbatim as the reference.
fn old_tree_info(bytes: &[u8]) -> Result<([u8; 32], String, TreeKind), String> {
    let tree = ErgoTree::sigma_parse_bytes(bytes).map_err(|e| e.to_string())?;
    let tmpl = tree.template_bytes().map_err(|e| e.to_string())?;
    let addr = Address::recreate_from_ergo_tree(&tree).map_err(|e| e.to_string())?;
    let kind = match &addr {
        Address::P2Pk(_) => TreeKind::P2pk,
        Address::P2S(_) => TreeKind::P2s,
        _ => TreeKind::Other,
    };
    let address = AddressEncoder::new(NetworkPrefix::Mainnet).address_to_str(&addr);
    Ok((blake2b256(&tmpl), address, kind))
}

fn old_address_tree_hash(address: &str) -> Result<[u8; 32], String> {
    let addr = AddressEncoder::new(NetworkPrefix::Mainnet)
        .parse_address_from_str(address)
        .map_err(|e| e.to_string())?;
    let tree = addr.script().map_err(|e| e.to_string())?;
    Ok(tree_hash(&tree.sigma_serialize_bytes().map_err(|e| e.to_string())?).0)
}

/// Every distinct output tree in the fixtures, with one box id that carries it.
fn fixture_trees() -> Vec<(String, Vec<u8>)> {
    let mut trees = Vec::new();
    for h in BLOCKS {
        let json = std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/blocks/{h}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap();
        for tx in decode_block(&json).unwrap().txs {
            for o in tx.outputs {
                trees.push((hex::encode(o.id.0), o.tree_bytes));
            }
        }
    }
    trees.sort_by(|a, b| a.1.cmp(&b.1));
    trees.dedup_by(|a, b| a.1 == b.1);
    trees
}

#[test]
fn node_crates_reproduce_the_stored_tree_identity() {
    let trees = fixture_trees();
    let (mut p2pk, mut p2s, mut non_canonical) = (0, 0, 0);
    for (box_id, bytes) in &trees {
        let new = tree_info(Network::Mainnet, bytes).unwrap_or_else(|e| panic!("{box_id}: {e}"));
        let (old_template, old_address, old_kind) =
            old_tree_info(bytes).unwrap_or_else(|e| panic!("{box_id}: old: {e}"));
        assert_eq!(new.kind, old_kind, "kind of {box_id}");
        match new.kind {
            TreeKind::P2pk => p2pk += 1,
            TreeKind::P2s => p2s += 1,
            TreeKind::Other => unreachable!(),
        }
        // A P2S address now embeds the received bytes, so it always leads back to its tree.
        let back = address_tree_hash(Network::Mainnet, &new.address).unwrap().0;
        if new.kind == TreeKind::P2s {
            assert_eq!(back, tree_hash(bytes).0, "P2S round trip of {box_id}");
        }
        if box_id == NON_CANONICAL_BOX {
            non_canonical += 1;
            assert_eq!(new.address, NODE_ADDRESS);
            assert_eq!(hex::encode(new.template_hash), NODE_TEMPLATE);
            assert_ne!(old_address, NODE_ADDRESS);
            assert_ne!(hex::encode(old_template), NODE_TEMPLATE);
            assert_ne!(
                old_address_tree_hash(&old_address).unwrap(),
                tree_hash(bytes).0
            );
        } else {
            assert_eq!(new.template_hash, old_template, "template hash of {box_id}");
            assert_eq!(new.address, old_address, "address of {box_id}");
            assert_eq!(back, old_address_tree_hash(&old_address).unwrap());
        }
    }
    assert!(
        p2pk > 0 && p2s > 0,
        "fixtures cover both kinds: {p2pk} P2PK, {p2s} P2S"
    );
    assert_eq!(
        non_canonical, 1,
        "the non-canonical fixture tree is present"
    );
}

#[test]
fn kind_matches_the_encoded_address_type() {
    for (box_id, bytes) in fixture_trees() {
        let info = tree_info(Network::Mainnet, &bytes).unwrap();
        let decoded =
            AddressEncoder::new(NetworkPrefix::Mainnet).parse_address_from_str(&info.address);
        let p2pk = matches!(decoded, Ok(Address::P2Pk(_)));
        assert_eq!(info.kind == TreeKind::P2pk, p2pk, "{box_id}");
    }
}

#[test]
fn a_tree_at_the_nesting_cap_parses() {
    // Header 0x00, then 109 SizeOf around a Height leaf: Scala's deepest accepted body.
    let mut bytes = vec![0x00];
    bytes.extend(std::iter::repeat_n(0xB1u8, 109));
    bytes.push(0xA3);
    assert_eq!(
        tree_info(Network::Mainnet, &bytes).unwrap().kind,
        TreeKind::P2s
    );
    bytes.insert(1, 0xB1);
    assert!(
        tree_info(Network::Mainnet, &bytes).is_err(),
        "110 levels exceed the cap"
    );
}

#[test]
fn address_decoding_refuses_what_it_cannot_index() {
    let mainnet = AddressEncoder::new(NetworkPrefix::Mainnet);
    // P2SH names a script hash, not a tree that can be indexed.
    let p2sh = mainnet.address_to_str(&Address::P2SH([7; 24]));
    assert!(matches!(
        mainnet.parse_address_from_str(&p2sh),
        Ok(Address::P2SH(_))
    ));
    assert!(address_tree_hash(Network::Mainnet, &p2sh).is_err());
    // Each network's decoder accepts only its own addresses: the other network's prefix
    // byte fails the check, so a mainnet store can never index a testnet address.
    let testnet = AddressEncoder::new(NetworkPrefix::Testnet)
        .address_to_str(&Address::P2S(vec![0x00, 0x08, 0xd3]));
    assert!(address_tree_hash(Network::Mainnet, &testnet).is_err());
    let mainnet = AddressEncoder::new(NetworkPrefix::Mainnet)
        .address_to_str(&Address::P2S(vec![0x00, 0x08, 0xd3]));
    assert!(address_tree_hash(Network::Testnet, &mainnet).is_err());
    // And the testnet encoder round-trips under the testnet network.
    assert_eq!(
        address_tree_hash(Network::Testnet, &testnet).unwrap().0,
        xp_wire::tree_hash(&[0x00, 0x08, 0xd3]).0
    );
    assert!(address_tree_hash(Network::Mainnet, "not an address").is_err());
}

/// An ErgoTree v3 output (header 0x1b) included at height 1926708, as the node returned it
/// (2026-11-28). ergo-lib 0.x reads trees up to v2, so the explorer stored the fallback row
/// (zero template hash, hex address, kind Other) for every v3 tree it met; the node's crates
/// parse it and give the node's own address.
const V3_BOX: &str = "a0be8c3f284aa97eeadeabb4673c7155a447f465c2504e2a2e031fa2c547fcad";

#[test]
fn an_ergotree_v3_parses_and_gets_the_nodes_address() {
    let json: serde_json::Value = serde_json::from_str(
        &std::fs::read_to_string(format!(
            "{}/../../tests/fixtures/boxes/{V3_BOX}.json",
            env!("CARGO_MANIFEST_DIR")
        ))
        .unwrap(),
    )
    .unwrap();
    let bytes = hex::decode(json["ergoTree"].as_str().unwrap()).unwrap();
    assert_eq!(bytes[0] & 0x07, 3, "header version");
    assert!(old_tree_info(&bytes).is_err(), "ergo-lib cannot read it");
    let info = tree_info(Network::Mainnet, &bytes).unwrap();
    assert_eq!(info.kind, TreeKind::P2s);
    assert_eq!(info.address, json["address"].as_str().unwrap());
    assert_eq!(
        address_tree_hash(Network::Mainnet, &info.address)
            .unwrap()
            .0,
        tree_hash(&bytes).0
    );
}
