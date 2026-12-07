// Copyright (C) 2019-2022 TON Labs. All Rights Reserved.
//
// Licensed under the SOFTWARE EVALUATION License (the "License"); you may not
// use this file except in compliance with the License.
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific TON DEV software governing permissions and
// limitations under the License.

#[macro_use]
mod microcode;
#[cfg(all(feature = "gosh", not(target_arch = "wasm32")))]
mod bls_pop;
#[cfg(feature = "gosh")]
mod keccak256;
#[macro_use]
mod engine;
mod blockchain;
mod config;
mod continuation;
mod crypto;
mod currency;
mod deserialization;
mod dictionary;
#[cfg(feature = "gosh")]
mod diff;
mod dump;
mod exceptions;
pub mod gas;
mod globals;
mod math;
mod null;
mod rand;
mod serialization;
mod slice_comparison;
mod stack;
pub mod token;
mod tuple;
mod types;
#[cfg(feature = "wasmtime")]
pub mod wasm;
#[cfg(feature = "gosh")]
pub mod zk_halo2_with_vk;

#[cfg(feature = "gosh")]
pub mod zk_halo2_with_vk_bundle;
#[cfg(feature = "gosh")]
pub mod zk_stuff;

pub use engine::*;
use tvm_types::BuilderData;
use tvm_types::Cell;
use tvm_types::IBitstring;
use tvm_types::Result;

#[cfg(all(test, feature = "wasmtime"))]
#[path = "../tests/test_multifactor_tls_wasm_execution.rs"]
mod test_multifactor_tls_wasm_execution;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_halo2.rs"]
mod test_halo2;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_halo2_with_vk.rs"]
mod test_halo2_with_vk;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_vergrth_poseidon_execution.rs"]
mod test_vergrth_poseidon_execution;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_vergrth_bad_args.rs"]
mod test_vergrth_bad_args;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_poseidon_bad_args.rs"]
mod test_poseidon_bad_args;

#[cfg(test)]
#[path = "../tests/test_chk_hist_proof.rs"]
mod test_chk_hist_proof;

#[cfg(all(test, feature = "gosh"))]
#[path = "../tests/test_keccak256.rs"]
mod test_keccak256;

#[cfg(all(test, feature = "gosh", not(target_arch = "wasm32")))]
#[path = "../tests/test_bls_pop.rs"]
mod test_bls_pop;

#[cfg(test)]
#[path = "../tests/test_executor.rs"]
mod tests;

#[path = "../tests/test_data.rs"]
mod test_data;

#[cfg(feature = "gosh")]
#[path = "../tests/test_helper.rs"]
mod test_helper;

#[cfg(feature = "gosh")]
pub mod chk_hist_proof;

#[cfg(feature = "gosh")]
pub mod zk;
#[cfg(feature = "gosh")]
pub mod zk_halo2_utils;

#[cfg(feature = "gosh")]
pub mod zk_halo2;

pub trait Mask {
    fn bit(&self, bits: Self) -> bool;
    fn mask(&self, mask: Self) -> Self;
    fn any(&self, bits: Self) -> bool;
    fn non(&self, bits: Self) -> bool;
}
impl Mask for u8 {
    fn bit(&self, bits: Self) -> bool {
        (self & bits) == bits
    }

    fn mask(&self, mask: Self) -> u8 {
        self & mask
    }

    fn any(&self, bits: Self) -> bool {
        (self & bits) != 0
    }

    fn non(&self, bits: Self) -> bool {
        (self & bits) == 0
    }
}

fn serialize_grams(grams: u128) -> Result<BuilderData> {
    let bytes = 16 - grams.leading_zeros() as usize / 8;
    let mut builder = BuilderData::with_raw(vec![(bytes as u8) << 4], 4)?;
    builder.append_raw(&grams.to_be_bytes()[16 - bytes..], bytes * 8)?;
    Ok(builder)
}

pub fn serialize_currency_collection(grams: u128, other: Option<Cell>) -> Result<BuilderData> {
    let mut builder = serialize_grams(grams)?;
    if let Some(cell) = other {
        builder.append_bit_one()?;
        builder.checked_append_reference(cell)?;
    } else {
        builder.append_bit_zero()?;
    }
    Ok(builder)
}
