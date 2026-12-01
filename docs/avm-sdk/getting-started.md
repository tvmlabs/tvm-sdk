# Build and Call Your First AVM Contract

For an introduction to the execution model, see [Rust contracts with AVM](https://docs.ackinacki.com/for-developers/smart-contracts#rust-contracts-with-avm).

Install the [latest AVM SDK release](https://github.com/gosh-sh/avm-sdk/releases/latest) to build and run your first Core-WASM V2 contract. The commands below use the examples, contract builder, local stand and profile from the same release. You can find the matching guides in the `docs/` directory of your checkout, including instructions for installing a prepared local bundle in `docs/releases.md`.

## Prerequisites

* Linux on an x86-64-v3 CPU with **glibc 2.39 or later**. Check your version with `getconf GNU_LIBC_VERSION`.
* Git, Bash, Python 3.11+ (available as `python3`), `jq`, and GitHub CLI (`gh`) with access to public releases.
* Rustup to install the release’s guest Rust/Cargo toolchain, including the `rust-lld` linker, and the `wasm32-unknown-unknown` target.

## Install the SDK

Start in a writable directory. Run the following commands in the same Bash session. They select the latest published SDK and install the Rust toolchain specified by that release.

```bash
RELEASE_TAG="$(gh release view --repo gosh-sh/avm-sdk --json tagName --jq .tagName)" &&
  git clone --depth 1 --branch "${RELEASE_TAG:?GitHub returned no release tag}" https://github.com/gosh-sh/avm-sdk.git
```

The installer places the selected release under `${AVM_SDK_HOME:-$HOME/.local/share/avm-sdk}` and links its commands into `${AVM_SDK_BIN_DIR:-$HOME/.local/bin}`.

```bash
cd avm-sdk
GUEST_TOOLCHAIN="$(python3 -c 'import tomllib; print(tomllib.loads(open("rust-toolchain.toml").read())["toolchain"]["channel"])')"
rustup toolchain install "${GUEST_TOOLCHAIN:?Missing guest toolchain}" --profile minimal --target wasm32-unknown-unknown
./scripts/install.sh "${RELEASE_TAG:?Select the release first}"
export PATH="${AVM_SDK_BIN_DIR:-$HOME/.local/bin}:$PATH"
```

## Initialize The Stand

The local stand commands below use the same state file and Wasmtime profile. They write JSON to standard output. `init` generates fresh random developer, package-owner, and user identities for this state. Each deploy below is an external deploy: it creates the first contract of a new DApp, whose DApp id is the account id of the contract.

For a new stand, use the release-specific state path below. To resume an existing stand after upgrading, check the Compatibility section in your checkout’s `docs/release-notes.md` for state compatibility. If your state is compatible, set `AVM_STATE` in the block below to its existing path. For example, SDK 0.6.7 can use a 0.6.6 state with its keys and deployed contracts. Moving from 0.6.5 to 0.6.7 requires a fresh state.

```bash
export AVM_SDK_HOME="${AVM_SDK_HOME:-$HOME/.local/share/avm-sdk}"
export AVM_STATE="${PWD}/developer-${RELEASE_TAG:?Select the release first}.state"
export AVM_PROFILE="${AVM_SDK_HOME}/current/profiles/wasmtime-release-profile.v1"

# Use the same state and profile for every local stand command.
stand() {
  local command="$1"
  shift
  avm-local-stand "$command" --state "$AVM_STATE" --wasmtime-profile "$AVM_PROFILE" "$@"
}

if [[ ! -e "$AVM_STATE" ]]; then
  stand init
fi
```

A fresh stand generates new identities. Build contract A with the package-owner public key from `stand inspect` for that state. When you resume an existing stand, `stand inspect` shows its existing public identities. Keep the state file private because it also contains the signing keys.

## Build A Contract

Contract A records its version in account state when you call `causal.a.version`. Copy the [contract A v1 example](https://github.com/gosh-sh/avm-sdk/tree/main/examples/contract-a-v1) inside this checkout before modifying it so its relative SDK dependency remains valid. The build command compiles the contract twice, verifies reproducibility, validates its AVM metadata, and writes three artifacts under `target/avm`.

```bash
if [[ ! -d examples/my-avm-contract ]]; then
  cp -R examples/contract-a-v1 examples/my-avm-contract
fi
# Keep the supplied lock, or explicitly resolve/review dependencies after edits:
# cargo "+$GUEST_TOOLCHAIN" generate-lockfile --manifest-path examples/my-avm-contract/Cargo.toml

# Arguments: contract directory and the public key authorized to upgrade it.
build_contract() {
  env RUSTUP_TOOLCHAIN="$GUEST_TOOLCHAIN" \
    CARGO="$(rustup which --toolchain "$GUEST_TOOLCHAIN" cargo)" \
    RUSTC="$(rustup which --toolchain "$GUEST_TOOLCHAIN" rustc)" \
    AVM_EXAMPLE_PACKAGE_OWNER_PUBKEY="$2" \
    avm-contract-build build --manifest-path "$1/Cargo.toml"
}

PACKAGE_OWNER="$(stand inspect | jq -ern 'input.identities.package_owner')" && build_contract examples/my-avm-contract "$PACKAGE_OWNER"
```

The build command uses the guest compiler and Cargo version selected by the release’s `rust-toolchain.toml`. The builder checks the toolchain before compiling the contract.

Artifacts:

* `contract.wasm`: executable WASM;
* `contract.acab`: canonical ABI bytes;
* `contract.descriptor`: canonical code descriptor.

## Deploy

Use explicit logical timestamps. The stand does not read wall-clock time. The stand derives the account ID from the UI name, package ID, owner ID, salt and initialization data. For this external deploy, the DApp ID equals the account ID. The commands below deploy contract A with the package owner as its owner, so that the same key signs its calls and its upgrade. Use `--quote-address` to derive the address, then fund it and submit the deploy with the same options.

```bash
ARTIFACTS=examples/my-avm-contract/target/avm

deploy_options=(
  --wasm "$ARTIFACTS/contract.wasm"
  --acab "$ARTIFACTS/contract.acab"
  --descriptor "$ARTIFACTS/contract.descriptor"
  --salt-hex 646576656c6f706572 --init-json null --owner-id "$PACKAGE_OWNER"
  --block-time 1800000000 --created-at 1800000000 --expire-at 1800003600
  --fuel-fee-shells 1000
)

stand deploy "${deploy_options[@]}" --quote-address > quote.json
CONTRACT_ADDRESS="$(jq -er .address quote.json)"
stand fund-user --address "$CONTRACT_ADDRESS" --shells 100000
stand deploy "${deploy_options[@]}" > deploy.json
```

Check the deploy receipt before calling the contract. If its status is `ok`, the command prints the deployed account’s `selected_code_id`, a 64-digit hexadecimal identifier.

```bash
jq -e '.status == "ok"' deploy.json > /dev/null &&
  stand inspect --account "$CONTRACT_ADDRESS" | jq -ern 'input.selected_code_id'
```

If `deploy.json` reports `funding_required`, check its `address` against the address you funded. Run `stand fund-user` for the address in the error, then repeat the deploy with the same options.

## Call And Inspect

```bash
stand call \
  --address "$CONTRACT_ADDRESS" \
  --method causal.a.version \
  --args-json null \
  --identity package-owner \
  --extra-currencies '' \
  --block-time 1800000010 \
  --created-at 1800000009 \
  --expire-at 1800003609 \
  --fuel-fee-shells 1000 > call.json

jq -r '.status' call.json

stand inspect --account "$CONTRACT_ADDRESS" > account.json

jq -r '.raw_state[32:34]' account.json
```

The first check prints `ok` when the call succeeds. The second check prints `01`, the version that contract A v1 wrote to its state.

To trace that result in your copy, find `causal.a.version` in `examples/my-avm-contract/avm-contract.toml`, which declares the method in the ABI. In `examples/my-avm-contract/src/lib.rs`, its Rust handler `process_version_probe` writes `next_state[16] = VERSION_MARKER`. In v1 the constant is `1`. Each byte occupies two hex digits in `raw_state`, so the slice `[32:34]` reads back byte 16 as `01`.

You have built, deployed and called your first AVM contract. Choose either next step.

* [Upgrade and replay](#upgrade-and-replay) to run contract A v2 at the same local address and verify the resulting state.
* [Try Shellnet](#try-shellnet) to deploy a wallet on the test network and read its callback event.

<details>

<summary>Memory, keys and fees for contract A</summary>

Each example records its tested stack, ABI arena and peak memory in `avm-memory.json`. Deployment builds use those resources unless explicitly overridden in `avm-contract.toml` or, for the arena, in the export macro. Read [contract memory](https://github.com/gosh-sh/avm-sdk/blob/main/docs/contract-memory.md) before repeating or extending tests.

Contract A keeps its owner key after its 72 contract bytes (`owner_key_offset = 72`) and writes the deploy's `owner_id` there in `init`; only that key signs its external calls. See [owner key and external calls](https://github.com/gosh-sh/avm-sdk/blob/main/docs/owner-key-and-external-calls.md).

Contract A accepts `AVM_EXAMPLE_PACKAGE_OWNER_PUBKEY` only as 64 lowercase hex digits at compile time. This public key becomes part of the WASM and determines who may request its upgrade. Omitting it retains the fixed source-test owner, which differs from a freshly initialized public stand. Changing the key changes the built code identity; it does not change the ABI/state schema or upgrade an already deployed contract.

Method names and JSON arguments must match the selected contract ABI. See each example's `avm-contract.toml`. A call under another identity is rejected with `AccountKeyNotAllowed` and changes nothing.

The `--fuel-fee-shells` value is a reserve of ordinary SHELL for chargeable execution, not a separate currency or account balance. An internal message executes without a SHELL charge for delivery and compute when both accounts belong to the same DApp and active routing partition, the destination executes in `MessageIsolated` mode, and the message is not a callback. See [FUEL And SHELL](https://github.com/gosh-sh/avm-sdk/blob/main/docs/fuel-and-fees.md) before choosing reserves for internal messages.

</details>

## Upgrade And Replay

Build contract A v2 with the same package-owner key. Use the v1 package ID from `quote.json` to publish v2 in the same package. The v2 publication has its own address to fund.

```bash
build_contract examples/contract-a-v2 "$PACKAGE_OWNER"
V2_ARTIFACTS=examples/contract-a-v2/target/avm
PACKAGE_ID="$(jq -er .package_id quote.json)"
v2_options=(
  --package-id "$PACKAGE_ID"
  --wasm "$V2_ARTIFACTS/contract.wasm"
  --acab "$V2_ARTIFACTS/contract.acab"
  --descriptor "$V2_ARTIFACTS/contract.descriptor"
  --salt-hex 7632 --init-json null --owner-id "$PACKAGE_OWNER"
  --block-time 1800000020 --created-at 1800000020 --expire-at 1800003620
  --fuel-fee-shells 1000
)

stand deploy "${v2_options[@]}" --quote-address > v2-quote.json
V2_ADDRESS="$(jq -er .address v2-quote.json)"
stand fund-user --address "$V2_ADDRESS" --shells 100000
stand publish-version "${v2_options[@]}" > publish.json
```

Inspect the newly published account to read its `selected_code_id`. Apply that selection to the **original contract address**. The hex migration payload below encodes the exact bytes `avm-a-v2-migrate-state!!` required by this example.

```bash
stand inspect --account "$V2_ADDRESS" > v2-account.json
SELECTED_CODE_ID="$(jq -er .selected_code_id v2-account.json)"
stand upgrade --address "$CONTRACT_ADDRESS" --selected-code-id "$SELECTED_CODE_ID" \
  --identity package-owner --migration-payload-hex 61766d2d612d76322d6d6967726174652d73746174652121 \
  --block-time 1800000030 --created-at 1800000030 --expire-at 1800003630 \
  --fuel-fee-shells 1000 > upgrade.json

stand call --address "$CONTRACT_ADDRESS" --method causal.a.version --args-json null \
  --identity package-owner --extra-currencies '' \
  --block-time 1800000040 --created-at 1800000040 --expire-at 1800003640 \
  --fuel-fee-shells 1000 > v2-call.json
jq -r '.raw_state[32:34]' v2-call.json
```

The version marker at the original address now reads `02`.

To verify replay, take a snapshot of the live stand and replay its accepted input journal. The comparison prints `true` when both roots and the cumulative fee match.

```bash
stand inspect > live.json
stand replay > replay.json
jq -es '
  map([.registry_root, .account_state_root, .cumulative_fee_shells])
  | length == 2 and (.[0] | all(. != null)) and .[0] == .[1]
' live.json replay.json
```

## Use A Network

### Try Shellnet

Run the wallet example from the SDK checkout. Set `AVM_SHELLNET_WORK` to a new directory for each new wallet. The script gets test SHELL, deploys and funds the wallet, calls it and checks its callback event. The work directory holds the signing keys and JSON results.

```bash
export AVM_SHELLNET_WORK="$HOME/avm-shellnet-run-1"
bash examples/wallet/shellnet-quickstart.sh
```

On success, the script prints `shellnet quickstart passed` followed by the path to its results.

By default the script sends directly to the node and reads from the Block Manager (BM). Set `AVM_SHELLNET_BM` to the BM’s HTTP URL to request attribution and deploy confirmation. Set `AVM_SHELLNET_PUBLISH=1` when the exact wallet build has yet to be published on the target network. [Wallet quickstart](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#quickstart-mint-deploy-call-read)

### Shellnet endpoints and deploy confirmation

On Shellnet, send `network-deploy` and `network-call` directly to the node with `--endpoint http://94.156.178.12:8602`. Use the node that queued the message to check its status. The bundle supplies the Shellnet network ID. The CLI requires plain HTTP and an explicit port for both `--endpoint` and `--bm-endpoint`. [Shellnet endpoints](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#shellnet)

To fund a quoted address before deployment, call the Shellnet SHELL minter’s `shellnet.mint` with any signing key. It can send test SHELL to an address before a contract exists there. The SDK includes the ABI at `examples/wallet/shellnet-shell-minter.acab`. On the local stand, continue to use `fund-user`. [Get test SHELL](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#get-test-shell)

Optionally pass `--bm-endpoint http://shellnet.ackinacki.org:80` to attribute messages to a Block Manager. The CLI obtains its token from `GET /v2/avm/bm_token`. If the BM cannot supply a token, the command stops before sending. Shellnet accepts direct sends without attribution. [Block Manager attribution](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#block-manager-attribution)

With `--bm-endpoint`, `network-deploy` checks the account before sending and reports `already_active` if it is already active. After the node reports `consumed`, the command polls the BM for up to 600 seconds. For a submitted deploy with BM confirmation, exit code 0 requires `consumed` and `confirmation.status = desired_state_active`, meaning the account is active with the expected code hash. Another deployment of the same code can produce that state. A successful `--quote-address` also exits 0 and sends no message. If confirmation ends with `not_confirmed` or `read_failed`, read the account again before retrying. With a direct send alone, check the active account and code hash yourself after `consumed`. [Deploy confirmation and status values](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#step-4-deploy)

For off-chain reads, the Shellnet BM serves finalized account data at `https://shellnet.ackinacki.org/v2/account` and finalized AVM events through the GraphQL query `blockchain { avm_events }` at `https://shellnet.ackinacki.org/graphql`. The wallet example’s `shellnet_read.py` can decode an account or page through events for a given address and event name. [Read accounts and events](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#read-accounts-and-events)

### Deploy contract A on a network

Contract A embeds its upgrade authority in the WASM at build time. If the network package owner uses a different key, rebuild the contract with `build_contract examples/my-avm-contract "$NETWORK_PACKAGE_OWNER"`, where `NETWORK_PACKAGE_OWNER` is that owner's 64-digit lowercase hex public key.

Use `avm-local-stand network-deploy` with `--key <deployer-key-file>` to sign the deploy. To publish a new build, also pass `--package-owner-key <package-owner-key-file>`. If you have verified that this exact build is already published on the target network, use `--committed` to deploy another account with that code.

For contract A, pass `--owner-id "$NETWORK_PACKAGE_OWNER"` both when quoting the address and when submitting the deploy. This makes the package owner the account owner, so the same key can sign external calls and upgrade requests. Use `network-call --key <package-owner-key-file>` to call the contract. See [contract deploy](https://github.com/gosh-sh/avm-sdk/blob/main/docs/contract-deploy.md#deploy-on-a-network) and [owner key and external calls](https://github.com/gosh-sh/avm-sdk/blob/main/docs/owner-key-and-external-calls.md#call-a-contract-on-a-network). [From the local stand to a network](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md) walks through the steps and says what you can read back from a network.

## Useful Links

* [CLI Reference](https://github.com/gosh-sh/avm-sdk/blob/main/docs/cli-reference.md) — Reference for the contract builder and local stand commands. Covers parameters, output formats, and network commands.
* [Concepts](https://github.com/gosh-sh/avm-sdk/blob/main/docs/concepts.md) — Introduction to core AVM concepts: contracts, accounts, addresses, messages, owner keys, and code packages.
* [Contract Deploy](https://github.com/gosh-sh/avm-sdk/blob/main/docs/contract-deploy.md) — Deploying contracts with new or previously published code. Explains network deployment phases, address funding, and fees.
* [Contract Memory](https://github.com/gosh-sh/avm-sdk/blob/main/docs/contract-memory.md) — Measuring and configuring contract stack, ABI arena, and linear memory. Explains how to generate `avm-memory.json` from tests and validate resources before deployment.
* [Crypto](https://github.com/gosh-sh/avm-sdk/blob/main/docs/crypto.md) — Using BLAKE3, SHA-256, and Ed25519 signature verification in Rust contracts. Covers runtime requirements and operation costs in FUEL.
* [Events](https://github.com/gosh-sh/avm-sdk/blob/main/docs/events.md) — Enable the guest crate’s `event-rings` feature to emit internal events or request another account’s internal events in an outgoing internal message. External events work with the default features. Off-chain applications can query finalized Shellnet events through the Block Manager’s GraphQL API.
* [FUEL and Fees](https://github.com/gosh-sh/avm-sdk/blob/main/docs/fuel-and-fees.md) — Explains the difference between the FUEL execution budget and the SHELL currency. Covers paid and free routes, reserves, and charges for computation, memory, and code publication.
* [Getting Started](https://github.com/gosh-sh/avm-sdk/blob/main/docs/getting-started.md) — A walkthrough of installing the SDK and building, deploying, and calling your first contract. Also demonstrates contract upgrades and replay verification.
* [Known Limitations](https://github.com/gosh-sh/avm-sdk/blob/main/docs/known-limitations.md) — Known limitations of the current release and available alternatives. Covers network reads, events, execution, and differences between the local stand and a network.
* [Network](https://github.com/gosh-sh/avm-sdk/blob/main/docs/network.md#shellnet) — Get test SHELL, deploy and call a contract on Shellnet, check the deployed code hash, and read account balances and finalized events. Includes the wallet quickstart and optional Block Manager attribution.
* [Owner Key and External Calls](https://github.com/gosh-sh/avm-sdk/blob/main/docs/owner-key-and-external-calls.md) — Storing, initializing, and rotating an account’s owner key. Explains external-call authorization and how other users interact with a contract.
* [Release Notes](https://github.com/gosh-sh/avm-sdk/blob/main/docs/release-notes.md) — SDK changes by version. Includes compatibility information, behavior changes, and upgrade requirements.
* [Releases](https://github.com/gosh-sh/avm-sdk/blob/main/docs/releases.md) — Release bundle contents, tool provenance, and artifact integrity checks. Describes how to verify and install a prepared local bundle.
* [Runtime Limits](https://github.com/gosh-sh/avm-sdk/blob/main/docs/runtime-limits.md) — Execution limits, data and message sizes, storage rent, and address derivation rules. Shows how to inspect the local stand’s configuration and understand resource constraints.
* [Statuses and Errors](https://github.com/gosh-sh/avm-sdk/blob/main/docs/statuses-and-errors.md) — Reference for message statuses and common local stand and network errors. Provides causes and remedies for common failures.
* [Tooling Preview](https://github.com/gosh-sh/avm-sdk/blob/main/docs/tooling-preview.md) — SDK tooling features, including Core-WASM V2 builds, constructor data, generated identifiers, and typed dispatch. Also covers ABI and account inspection and reproducible builds.
* [Unsafe](https://github.com/gosh-sh/avm-sdk/blob/main/docs/unsafe.md) — Rationale for the SDK’s internal `unsafe` code. Documents safety invariants and tests for the input buffer and runtime cryptographic calls.
