// Copyright (C) 2019-2026 EverX. All Rights Reserved.
//
// Licensed under the SOFTWARE EVALUATION License (the "License"); you may not
// use this file except in compliance with the License.
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific TON DEV software governing permissions and
// limitations under the License.

//! BLSPOPVERIFY — BLS12-381 (min-pk) proof-of-possession check.
//! Available from TVM engine version 1.0.9.
//!
//! Stack: `pk ctx sig - ?`, all three are slices.
//! - `pk`: the 48-byte compressed G1 public key;
//! - `ctx`: a whole number of bytes appended to the public key before
//!   verification (empty, or for example the 32-byte account id of the wallet
//!   the key is registered from);
//! - `sig`: the 96-byte compressed G2 signature.
//!
//! The signed message is `pk ‖ ctx`, the domain separation tag is
//! `BLS_POP_BLS12381G2_XMD:SHA-256_SSWU_RO_POP_`. Pushes `true` only when the
//! signature verifies. Slices with references, wrong lengths, a `ctx` that is
//! not whole bytes, invalid points, and the identity key push `false`.
//! Non-slice operands and stack underflow throw.

use tvm_types::bls::BLS_PUBLIC_KEY_LEN;
use tvm_types::bls::BLS_SIG_LEN;
use tvm_types::bls::pop_verify;

use crate::executor::engine::Engine;
use crate::executor::engine::storage::fetch_stack;
use crate::executor::gas::gas_state::Gas;
use crate::executor::types::Instruction;
use crate::stack::StackItem;
use crate::types::Status;

/// Two pairings plus a hash to G2, the same order of cost as TON's
/// `BLS_VERIFY` (61000).
pub const BLS_POP_VERIFY_GAS_PRICE: i64 = 61_000;

pub(crate) fn execute_bls_pop_verify(engine: &mut Engine) -> Status {
    engine.load_instruction(Instruction::new("BLSPOPVERIFY"))?;
    engine.try_use_gas(Gas::bls_pop_verify_price())?;
    fetch_stack(engine, 3)?;

    let sig = engine.cmd.var(0).as_slice()?.clone();
    let ctx = engine.cmd.var(1).as_slice()?.clone();
    let pk = engine.cmd.var(2).as_slice()?.clone();

    let ok = pk.remaining_bits() == BLS_PUBLIC_KEY_LEN * 8
        && sig.remaining_bits() == BLS_SIG_LEN * 8
        && ctx.remaining_bits() % 8 == 0
        && pk.remaining_references() == 0
        && ctx.remaining_references() == 0
        && sig.remaining_references() == 0
        && {
            let pk = pk.get_bytestring(0);
            let mut msg = pk.clone();
            msg.extend_from_slice(&ctx.get_bytestring(0));
            pop_verify(&sig.get_bytestring(0), &msg, &pk)
        };

    engine.cc.stack.push(StackItem::boolean(ok));
    Ok(())
}
