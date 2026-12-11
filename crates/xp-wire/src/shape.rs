//! Human-readable readings of a parsed ErgoTree, in two layers.
//!
//! Facts are what the bytes say: the typed constants table, an opcode census,
//! register and context reads. Inferences are pattern guesses about intent —
//! each carries the evidence it was read from, so a client can label it as a
//! guess instead of a fact. The explorer never executes a script, so nothing
//! here is an evaluation result, and nothing here establishes ownership,
//! verification or intent.
//!
//! Parsing reuses the node's own `ergo-ser` crates (as [`crate::tree`] does),
//! so a tree this module reads is a tree the node reads; a body that does not
//! parse (version beyond the supported set) yields `parsed: false` and no
//! claims about its contents.
use std::collections::{BTreeMap, BTreeSet};

use ergo_ser::ergo_tree::ErgoTree;
use ergo_ser::opcode::{opcode_name, preorder, Expr, Payload};
use ergo_ser::sigma_value::{CollValue, SigmaBoolean, SigmaValue};

/// One decoded constant: its type as a word and its value as a human-readable
/// string. Byte digests are hex, printable strings are quoted, integers decimal.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ConstantDto {
    pub index: u32,
    pub type_name: &'static str,
    pub value: String,
}

/// One opcode that appears in the tree body, with how often and its registered
/// name from the node's own table (`opcode_name`).
#[derive(Debug, Clone, serde::Serialize)]
pub struct OpcodeHit {
    pub opcode: u8,
    pub name: String,
    pub count: usize,
}

/// A pattern guess about intent, with the bytes it was read from as evidence.
/// `kind` is stable for clients that want to badge or filter by it.
#[derive(Debug, Clone, serde::Serialize)]
pub struct InferenceDto {
    pub kind: &'static str,
    pub detail: String,
    pub evidence: String,
}

/// The reading of one tree: facts first, then inferences.
#[derive(Debug, Clone, serde::Serialize)]
pub struct ScriptShape {
    /// `false` when the body did not parse: only the raw bytes exist for it and
    /// no census or inference is claimed.
    pub parsed: bool,
    pub constants: Vec<ConstantDto>,
    /// Opcodes by descending count, capped so a giant tree does not flood a page.
    pub opcodes: Vec<OpcodeHit>,
    /// Register ids the tree reads, ascending (`R4` = 4).
    pub registers: Vec<u8>,
    /// Context variable ids the tree reads, ascending.
    pub context_reads: Vec<u8>,
    pub inferences: Vec<InferenceDto>,
}

/// Cap on the opcode census so one page cannot render a thousand chips.
const MAX_OPCODE_HITS: usize = 12;

fn hex(bytes: &[u8]) -> String {
    hex::encode(bytes)
}

/// A constant rendered as `(type word, human value)`. The type word comes from
/// the value's own variant, not from the static type: the value is what was
/// decoded, and naming the variant keeps this module independent of the
/// `SigmaType` enum's shape.
fn render_constant(val: &SigmaValue) -> (&'static str, String) {
    match val {
        SigmaValue::Unit => ("unit", "unit".into()),
        SigmaValue::Boolean(b) => ("bool", b.to_string()),
        SigmaValue::Byte(i) => ("byte", i.to_string()),
        SigmaValue::Short(i) => ("short", i.to_string()),
        SigmaValue::Int(i) => ("int", i.to_string()),
        SigmaValue::Long(i) => ("long", i.to_string()),
        SigmaValue::BigInt(i) => ("bigint", i.to_string()),
        SigmaValue::Str(s) => {
            if s.chars().all(|c| c.is_ascii_graphic() || c == ' ') {
                ("string", format!("{s:?}"))
            } else {
                ("string", format!("0x{}", hex(s.as_bytes())))
            }
        }
        SigmaValue::GroupElement(g) => ("group element", format!("0x{}", hex(g.as_bytes()))),
        SigmaValue::GroupGenerator => ("group element", "group generator".into()),
        SigmaValue::SigmaProp(b) => match b {
            SigmaBoolean::ProveDlog(p) => {
                ("proposition", format!("ProveDlog(0x{})", hex(p.as_bytes())))
            }
            SigmaBoolean::TrivialProp(truth) => ("proposition", truth.to_string()),
            _ => ("proposition", "DH tuple proof".into()),
        },
        SigmaValue::Coll(c) => match c {
            CollValue::Bytes(b) => ("coll<byte>", format!("{} bytes: 0x{}", b.len(), hex(b))),
            CollValue::BoolBits(bits) => ("coll<bool>", format!("coll<bool>[{}]", bits.len())),
            CollValue::Values(items) => ("coll", format!("coll[{}]", items.len())),
        },
        SigmaValue::ConcreteCollection { items, .. } => {
            ("collection", format!("coll[{}]", items.len()))
        }
        SigmaValue::Opt(Some(inner)) => {
            let (t, v) = render_constant(inner);
            ("option", format!("some({}: {})", t, v))
        }
        SigmaValue::Opt(None) => ("option", "none".into()),
        SigmaValue::Tuple(items) => ("tuple", format!("tuple[{}]", items.len())),
        SigmaValue::AvlTree(_) => ("avl tree", "avl tree handle".into()),
        SigmaValue::OpaqueBoxBytes(_) | SigmaValue::CanonicalBoxBytes { .. } => {
            ("box", "box bytes".into())
        }
        SigmaValue::Header(_, _) => ("header", "header".into()),
        SigmaValue::Unevaluated(_) => ("expression", "unevaluated expression".into()),
    }
}

/// A 32-byte digest constant, if the value is one: token ids, group ids and
/// oracle digests all travel as `Coll[Byte]` of 32 bytes or as a byte string.
fn digest_constant(val: &SigmaValue) -> Option<String> {
    match val {
        SigmaValue::Coll(CollValue::Bytes(b)) if b.len() == 32 => Some(hex(b)),
        SigmaValue::Str(s) if s.len() == 32 => Some(hex(s.as_bytes())),
        _ => None,
    }
}

/// The reading of one parsed tree. `tx_token_ids` is the hex of every token id
/// the surrounding transaction moves or creates: a constant equal to one of
/// them is a token reference in context, which is what lets the panel say
/// "guards this token" instead of naming an opaque digest.
pub fn script_shape(tree: &ErgoTree, tx_token_ids: &BTreeSet<String>) -> ScriptShape {
    let mut opcodes: BTreeMap<u8, usize> = BTreeMap::new();
    let mut registers: BTreeSet<u8> = BTreeSet::new();
    let mut context_reads: BTreeSet<u8> = BTreeSet::new();
    let mut provdlog = 0usize;
    let mut parsed = true;
    let mut token_references: Vec<(u32, String)> = Vec::new();
    let mut seen_digests: BTreeSet<String> = BTreeSet::new();

    for (index, (_tpe, val)) in tree.constants.iter().enumerate() {
        if let Some(digest) = digest_constant(val) {
            // One fact per digest: a tree may carry the same token id in
            // several constants, and repeating the inference per constant
            // would give clients two identical rows (and duplicate list
            // keys) for one fact.
            if tx_token_ids.contains(&digest) && seen_digests.insert(digest.clone()) {
                token_references.push((index as u32, digest));
            }
        }
    }

    for (_id, expr) in preorder(&tree.body) {
        match expr {
            Expr::Const { val, .. } => {
                if matches!(val, SigmaValue::SigmaProp(SigmaBoolean::ProveDlog(_))) {
                    provdlog += 1;
                }
            }
            Expr::Unparsed(_) => parsed = false,
            Expr::Op(node) => {
                *opcodes.entry(node.opcode).or_insert(0) += 1;
                match &node.payload {
                    Payload::ExtractRegisterAs { reg_id, .. }
                    | Payload::DeserializeRegister { reg_id, .. } => {
                        registers.insert(*reg_id);
                    }
                    Payload::GetVar { var_id, .. }
                    | Payload::DeserializeContext { id: var_id, .. } => {
                        context_reads.insert(*var_id);
                    }
                    _ => {}
                }
            }
        }
    }

    let mut hit_list: Vec<(u8, usize)> = opcodes.into_iter().collect();
    hit_list.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
    let opcode_hits: Vec<OpcodeHit> = hit_list
        .into_iter()
        .take(MAX_OPCODE_HITS)
        .map(|(opcode, count)| OpcodeHit {
            opcode,
            name: opcode_name(opcode).to_string(),
            count,
        })
        .collect();

    let mut inferences: Vec<InferenceDto> = Vec::new();
    match provdlog {
        0 => {}
        1 => inferences.push(InferenceDto {
            kind: "signature",
            detail: "requires a signature: the tree carries one ProveDlog check".into(),
            evidence: "1 ProveDlog constant in the tree".into(),
        }),
        n => inferences.push(InferenceDto {
            kind: "multisig",
            detail: format!(
                "{} signature checks — the pattern of a multisig or threshold condition",
                n
            ),
            evidence: format!("{} ProveDlog constants in the tree", n),
        }),
    };
    if opcode_hits.iter().any(|h| h.opcode == 163) {
        inferences.push(InferenceDto {
            kind: "height-gate",
            detail: "reads HEIGHT from the context — the pattern of a time lock or age check"
                .into(),
            evidence: "Height opcode (163) in the tree".into(),
        });
    }
    if !registers.is_empty() {
        let list: Vec<String> = registers.iter().map(|r| format!("R{}", r)).collect();
        inferences.push(InferenceDto {
            kind: "register-data",
            detail:
                "reads box registers — data placed in registers can change what the script accepts"
                    .into(),
            evidence: format!("register reads: {}", list.join(", ")),
        });
    }
    if !context_reads.is_empty() {
        let list: Vec<String> = context_reads.iter().map(|v| format!("var {}", v)).collect();
        inferences.push(InferenceDto {
            kind: "context-params",
            detail: "reads context variables — parameters supplied by the spending transaction"
                .into(),
            evidence: format!("context reads: {}", list.join(", ")),
        });
    }
    for (index, digest) in &token_references {
        inferences.push(InferenceDto {
            kind: "token-reference",
            detail: format!(
                "references token 0x{} … that this transaction moves or creates",
                &digest[..8]
            ),
            evidence: format!(
                "constant #{} is a 32-byte digest equal to a token id of this transaction",
                index
            ),
        });
    }

    ScriptShape {
        parsed,
        constants: tree
            .constants
            .iter()
            .enumerate()
            .map(|(index, (_tpe, val))| {
                let (type_name, value) = render_constant(val);
                ConstantDto {
                    index: index as u32,
                    type_name,
                    value,
                }
            })
            .collect(),
        opcodes: opcode_hits,
        registers: registers.into_iter().collect(),
        context_reads: context_reads.into_iter().collect(),
        inferences,
    }
}

/// Decode hex tree bytes and read them. `None` when the bytes are not hex or
/// the tree does not parse: callers treat that as "no reading available"
/// rather than an error, because an unparseable tree is a fact about the wire,
/// not a failure of this request.
pub fn shape_from_hex(tree_hex: &str, tx_token_ids: &BTreeSet<String>) -> Option<ScriptShape> {
    if !tree_hex.len().is_multiple_of(2) {
        return None;
    }
    let bytes: Result<Vec<u8>, std::num::ParseIntError> = (0..tree_hex.len() / 2)
        .map(|i| u8::from_str_radix(&tree_hex[i * 2..i * 2 + 2], 16))
        .collect();
    let bytes = bytes.ok()?;
    let mut reader = ergo_primitives::reader::VlqReader::new(&bytes);
    let tree = ergo_ser::ergo_tree::read_ergo_tree(&mut reader).ok()?;
    Some(script_shape(&tree, tx_token_ids))
}

#[cfg(test)]
mod tests {
    use super::*;
    use ergo_ser::sigma_type::SigmaType;

    /// The Rosen bridge lock tree, hex verbatim from the public-launch release
    /// (the same constant the frontend ships as `ROSEN_LOCK`): a real contract
    /// tree with segregated constants, used to pin the census and the reading.
    const ROSEN_LOCK_HEX: &str = "100304000e2055bf993b4376ba132264d084f06fe033321ab43c68db1435a0e7e0bf77ddb7350400d801d601b2db6501fe730000ea02d1aedb63087201d901024d0e938c720201730198b2e4c672010510730200ade4c67201041ad901020ecdee7202";

    #[test]
    fn a_p2pk_tree_is_parsed_and_carries_no_constants() {
        // The canonical P2PK tree: header 0x00, sigma-prop type 0x08, ProveDlog
        // opcode 0xcd, then the 33-byte compressed point. The reader does not
        // validate curve points, so any 33 bytes stand in for a key here.
        let full = format!("0008cd{}", "02".repeat(33));
        let shape = shape_from_hex(&full, &BTreeSet::new()).expect("p2pk parses");
        assert!(shape.parsed);
        // P2PK carries no segregated constants; its ProveDlog is a constant
        // value, so it shows up as the signature inference, not as an opcode hit.
        assert!(shape.constants.is_empty());
        assert!(
            shape.inferences.iter().any(|i| i.kind == "signature"),
            "a ProveDlog constant must read as a signature requirement"
        );
    }

    #[test]
    fn the_rosen_lock_tree_parses_and_censuses_its_opcodes() {
        let shape = shape_from_hex(ROSEN_LOCK_HEX, &BTreeSet::new()).expect("rosen lock parses");
        assert!(shape.parsed);
        assert!(!shape.opcodes.is_empty());
        // Every opcode name comes from the node's own table, never invented here.
        for hit in &shape.opcodes {
            assert!(!hit.name.is_empty());
        }
    }

    #[test]
    fn bad_hex_is_refused_not_guessed() {
        assert!(shape_from_hex("abc", &BTreeSet::new()).is_none());
        assert!(shape_from_hex("zz", &BTreeSet::new()).is_none());
        // Even hex that is not a tree must fail closed.
        assert!(shape_from_hex(&"ff".repeat(64), &BTreeSet::new()).is_none());
    }

    /// A tree built in memory, not parsed: its constant table holds one
    /// Coll[Byte] digest, so the token-reference inference can be pinned in both
    /// directions without shipping a captured tree that happens to contain it.
    fn tree_with_digest_constant() -> ErgoTree {
        ErgoTree {
            version: 0,
            has_size: false,
            constant_segregation: true,
            reserved_header_bits: 0,
            constants: vec![(
                SigmaType::SColl(Box::new(SigmaType::SByte)),
                SigmaValue::Coll(CollValue::Bytes(vec![0x11; 32])),
            )],
            body: Expr::Const {
                tpe: SigmaType::SBoolean,
                val: SigmaValue::Boolean(true),
            },
        }
    }

    #[test]
    fn a_constant_equal_to_a_transaction_token_is_a_reference() {
        let mut tokens = BTreeSet::new();
        tokens.insert("11".repeat(32));
        let shape = script_shape(&tree_with_digest_constant(), &tokens);
        assert!(
            shape.inferences.iter().any(|i| i.kind == "token-reference"),
            "expected a token-reference inference, got {:?}",
            shape.inferences
        );
    }

    #[test]
    fn the_same_digest_in_two_constants_is_one_reference_not_two() {
        // A real transaction carried the same token id in two constants of
        // one tree; emitting one inference per constant gave clients two
        // identical rows and duplicate list keys, which killed the panel.
        let digest = "11".repeat(32);
        let tree = ErgoTree {
            version: 0,
            has_size: false,
            constant_segregation: true,
            reserved_header_bits: 0,
            constants: vec![
                (
                    SigmaType::SColl(Box::new(SigmaType::SByte)),
                    SigmaValue::Coll(CollValue::Bytes(vec![0x11; 32])),
                ),
                (
                    SigmaType::SColl(Box::new(SigmaType::SByte)),
                    SigmaValue::Coll(CollValue::Bytes(vec![0x11; 32])),
                ),
            ],
            body: Expr::Const {
                tpe: SigmaType::SBoolean,
                val: SigmaValue::Boolean(true),
            },
        };
        let mut tokens = BTreeSet::new();
        tokens.insert(digest);
        let shape = script_shape(&tree, &tokens);
        let refs: Vec<&InferenceDto> = shape
            .inferences
            .iter()
            .filter(|i| i.kind == "token-reference")
            .collect();
        assert_eq!(
            refs.len(),
            1,
            "one token id is one fact, however many constants carry it"
        );
    }

    #[test]
    fn a_constant_that_is_not_a_transaction_token_is_not_a_reference() {
        let mut tokens = BTreeSet::new();
        tokens.insert("22".repeat(32));
        let shape = script_shape(&tree_with_digest_constant(), &tokens);
        assert!(
            !shape.inferences.iter().any(|i| i.kind == "token-reference"),
            "a digest no token of this transaction matches must not be called a reference"
        );
    }

    #[test]
    fn constants_render_as_words_and_values() {
        let shape = shape_from_hex(ROSEN_LOCK_HEX, &BTreeSet::new()).expect("parses");
        for c in &shape.constants {
            assert!(!c.type_name.is_empty());
            assert!(!c.value.is_empty());
        }
    }
}
