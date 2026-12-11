//! `/v1/txs/{id}/script-shape`: a human-readable reading of every distinct
//! contract tree a transaction touches — decoded constants, an opcode census
//! and pattern inferences, each labelled by kind so a client can show guesses
//! as guesses. See [`xp_wire::shape`] for what is and is not claimed.
use std::collections::BTreeSet;

use axum::extract::{Path, State};
use axum::response::Response;
use serde::Serialize;

use crate::budget::Budget;
use crate::dto::parse_id;
use crate::{blocking, ApiError, AppState};
use xp_wire::shape::{self, ScriptShape};

/// One distinct tree of the transaction, with the identity the store already
/// knows for it (hashes, address, box kind) and its reading.
#[derive(Serialize)]
struct TreeShapeDto {
    tree_hash: String,
    template_hash: Option<String>,
    address: Option<String>,
    kind: &'static str,
    shape: ScriptShape,
}

#[derive(Serialize)]
struct ScriptShapesDto {
    trees: Vec<TreeShapeDto>,
}

/// The reading of a tree that did not parse: no census, no inferences, only
/// the fact that there is nothing to read.
fn unparsed_shape() -> ScriptShape {
    ScriptShape {
        parsed: false,
        constants: Vec::new(),
        opcodes: Vec::new(),
        registers: Vec::new(),
        context_reads: Vec::new(),
        inferences: Vec::new(),
    }
}

pub async fn get_one(
    State(state): State<AppState>,
    Path(raw): Path<String>,
) -> Result<Response, ApiError> {
    blocking(&state, move |rd| {
        let mut budget = Budget::new();
        let emission = rd.emission_tree_hash()?;
        let id = parse_id(&raw)?;
        let row = rd
            .tx_by_id_admitted(&id, |bytes| budget.admit_tx_row(bytes))?
            .ok_or(ApiError::NotFound)?;
        let tip = rd.indexed_height()?;
        let dto = budget.tx(rd, &id, &row, tip, emission.as_ref())?;

        // Token ids of the whole transaction: a constant equal to one of them is
        // a reference in context, which is what makes "guards this token" a fact
        // about this transaction rather than a guess about the digest.
        let mut token_ids: BTreeSet<String> = BTreeSet::new();
        let boxes: Vec<&crate::dto::BoxDto> = dto
            .outputs
            .iter()
            .chain(dto.inputs.iter().filter_map(|i| i.box_.as_ref()))
            .collect();
        for b in &boxes {
            for t in &b.tokens {
                token_ids.insert(t.id.clone());
            }
        }

        let mut seen: BTreeSet<String> = BTreeSet::new();
        let mut trees: Vec<TreeShapeDto> = Vec::new();
        for b in boxes {
            let Some(tree_hex) = &b.ergo_tree else {
                continue;
            };
            if !seen.insert(b.tree_hash.clone()) {
                continue;
            }
            trees.push(TreeShapeDto {
                tree_hash: b.tree_hash.clone(),
                template_hash: b.template_hash.clone(),
                address: b.address.clone(),
                kind: b.kind,
                shape: shape::shape_from_hex(tree_hex, &token_ids).unwrap_or_else(unparsed_shape),
            });
        }
        budget.json(&ScriptShapesDto { trees })
    })
    .await
}
