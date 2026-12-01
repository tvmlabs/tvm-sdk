// Copyright (C) 2019-2021 TON Labs. All Rights Reserved.
//
// Licensed under the SOFTWARE EVALUATION License (the "License"); you may not
// use this file except in compliance with the License.
//
// Unless required by applicable law or agreed to in writing, software
// distributed under the License is distributed on an "AS IS" BASIS,
// WITHOUT WARRANTIES OR CONDITIONS OF ANY KIND, either express or implied.
// See the License for the specific TON DEV software governing permissions and
// limitations under the License.

#![cfg_attr(feature = "ci_run", deny(warnings))]

pub mod engine_version;
pub use engine_version::PRE_STATE_V2_ENGINE_VERSION;
pub use engine_version::STATE_V2_ENGINE_VERSION;
pub use engine_version::uses_state_v2_rules;

pub mod transaction_executor;
pub use transaction_executor::*;

pub mod ordinary_transaction;
pub use ordinary_transaction::OrdinaryTransactionExecutor;

#[macro_use]
pub mod error;
pub use error::*;

pub mod vmsetup;
pub use vmsetup::*;

pub mod blockchain_config;
pub use blockchain_config::*;

#[cfg(test)]
pub(crate) mod test_utils;

pub fn build_commit() -> Option<&'static str> {
    std::option_env!("BUILD_GIT_COMMIT")
}
