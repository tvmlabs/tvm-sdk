use tvm_types::BuilderData;
use tvm_types::Cell;
use tvm_types::ExceptionCode;
use tvm_types::SliceData;
use tvm_types::bls::BlsKeyPair;
use tvm_types::bls::pop_sign;

use crate::error::tvm_exception_code;
use crate::executor::bls_pop::BLS_POP_VERIFY_GAS_PRICE;
use crate::executor::bls_pop::execute_bls_pop_verify;
use crate::executor::engine::Engine;
use crate::executor::test_helper::*;
use crate::stack::Stack;
use crate::stack::StackItem;

// Produced by acki-nacki `node-helper bls --wallet 0:11..11`, which signs with
// the gosh_blst fork: checks that the VM accepts what the node tooling makes.
const NODE_HELPER_PK: &str = "9830b75344af82b9eaf5dd6186be692e6abda624243a06b927d381bcb58f58ad4853a77c35c28a3964cb3692d591983f";
const NODE_HELPER_POP: &str = "a49940ecc4e8b762901e1b28e650a0ec36d32cc26acdd3c1f1c501c37d5a86502483e39c6d31d812268c13acf349acab043ff12fe6cc82af0504e6426a2bff386ac6e14953445a332d8e14f8b17ef9e539447222e781523d50f81522a229d88b";
const NODE_HELPER_WALLET: [u8; 32] = [0x11; 32];
// Same tool without `--wallet`: the message is the public key alone.
const NODE_HELPER_UNBOUND_PK: &str = "a76f4b2712339823b697122f34c91aa4a313e8c9fd8a2294c794ea6be2bd54f6f504765f7a2fc39b1d2f0c9c0939743d";
const NODE_HELPER_UNBOUND_POP: &str = "adf4acc61fbc2c6c0ccd07535070fdca72708270b01911143f0080825d50a21185d75b53a315bd2de811d7c92d8960e10f2eaaa3f546a358f3c606c57f0a072245101bd4b25085ae33ef7e7c240864ca2cae9eeb707825f2fc714d6206ee5b60";

fn setup_engine() -> Engine {
    let code = SliceData::new_empty();
    Engine::with_capabilities(DEFAULT_CAPABILITIES).setup_with_libraries(
        code,
        None,
        Some(Stack::new()),
        None,
        vec![],
    )
}

fn hex(s: &str) -> Vec<u8> {
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

fn slice(bytes: &[u8]) -> StackItem {
    StackItem::Slice(SliceData::from_raw(bytes.to_vec(), bytes.len() * 8))
}

fn run(pk: StackItem, ctx: StackItem, sig: StackItem) -> bool {
    let mut engine = setup_engine();
    engine.cc.stack.push(pk);
    engine.cc.stack.push(ctx);
    engine.cc.stack.push(sig);
    execute_bls_pop_verify(&mut engine).unwrap();
    engine.cc.stack.get(0).as_bool().unwrap()
}

fn pop_for(ctx: &[u8]) -> (Vec<u8>, Vec<u8>) {
    let kp = BlsKeyPair::gen_bls_key_pair().unwrap();
    let mut msg = kp.pk_bytes.to_vec();
    msg.extend_from_slice(ctx);
    let sig = pop_sign(&kp.sk_bytes, &msg).unwrap();
    (kp.pk_bytes.to_vec(), sig.to_vec())
}

#[test]
fn accepts_pop_bound_to_its_context() {
    let wallet = [0xAB; 32];
    let (pk, sig) = pop_for(&wallet);
    assert!(run(slice(&pk), slice(&wallet), slice(&sig)));
}

#[test]
fn accepts_pop_with_empty_context() {
    let (pk, sig) = pop_for(&[]);
    assert!(run(slice(&pk), slice(&[]), slice(&sig)));
}

#[test]
fn rejects_other_context() {
    let (pk, sig) = pop_for(&[0xAB; 32]);
    assert!(!run(slice(&pk), slice(&[0xCD; 32]), slice(&sig)));
    assert!(!run(slice(&pk), slice(&[]), slice(&sig)));
}

#[test]
fn rejects_other_key() {
    let (_, sig) = pop_for(&[]);
    let (other_pk, _) = pop_for(&[]);
    assert!(!run(slice(&other_pk), slice(&[]), slice(&sig)));
}

#[test]
fn rejects_ordinary_signature_over_the_key() {
    // A signature under the ordinary (NUL) tag must not pass as a PoP.
    let kp = BlsKeyPair::gen_bls_key_pair().unwrap();
    let sig = tvm_types::bls::sign(&kp.sk_bytes, &kp.pk_bytes).unwrap();
    assert!(!run(slice(&kp.pk_bytes), slice(&[]), slice(&sig)));
}

#[test]
fn malformed_operands_push_false() {
    let (pk, sig) = pop_for(&[]);
    // Short key / signature.
    assert!(!run(slice(&pk[..47]), slice(&[]), slice(&sig)));
    assert!(!run(slice(&pk), slice(&[]), slice(&sig[..95])));
    // Garbage points.
    assert!(!run(slice(&[0u8; 48]), slice(&[]), slice(&sig)));
    assert!(!run(slice(&pk), slice(&[]), slice(&[0u8; 96])));
    // Context that is not whole bytes.
    let odd = StackItem::Slice(SliceData::from_raw(vec![0x80], 1));
    assert!(!run(slice(&pk), odd, slice(&sig)));
}

#[test]
fn accepts_node_helper_fixtures() {
    assert!(run(
        slice(&hex(NODE_HELPER_PK)),
        slice(&NODE_HELPER_WALLET),
        slice(&hex(NODE_HELPER_POP))
    ));
    assert!(!run(slice(&hex(NODE_HELPER_PK)), slice(&[]), slice(&hex(NODE_HELPER_POP))));
    assert!(run(
        slice(&hex(NODE_HELPER_UNBOUND_PK)),
        slice(&[]),
        slice(&hex(NODE_HELPER_UNBOUND_POP))
    ));
}

#[test]
fn charges_its_gas() {
    let (pk, sig) = pop_for(&[]);
    let mut engine = setup_engine();
    engine.cc.stack.push(slice(&pk));
    engine.cc.stack.push(slice(&[]));
    engine.cc.stack.push(slice(&sig));
    let before = engine.gas_used();
    execute_bls_pop_verify(&mut engine).unwrap();
    assert!(engine.gas_used() - before >= BLS_POP_VERIFY_GAS_PRICE);
}

#[test]
fn refuses_short_stack_and_non_slices() {
    let mut engine = setup_engine();
    engine.cc.stack.push(slice(&[]));
    assert!(execute_bls_pop_verify(&mut engine).is_err());

    let (pk, sig) = pop_for(&[]);
    let mut engine = setup_engine();
    engine.cc.stack.push(slice(&pk));
    engine.cc.stack.push(StackItem::int(0));
    engine.cc.stack.push(slice(&sig));
    assert!(execute_bls_pop_verify(&mut engine).is_err());
}

#[test]
fn rejects_references_in_each_operand() {
    fn with_reference(bytes: &[u8]) -> StackItem {
        let mut builder = BuilderData::with_raw(bytes.to_vec(), bytes.len() * 8).unwrap();
        builder.checked_append_reference(Cell::default()).unwrap();
        StackItem::Slice(SliceData::load_cell(builder.into_cell().unwrap()).unwrap())
    }

    let ctx = [0xAB; 32];
    let (pk, sig) = pop_for(&ctx);
    assert!(run(slice(&pk), slice(&ctx), slice(&sig)));
    assert!(!run(with_reference(&pk), slice(&ctx), slice(&sig)));
    assert!(!run(slice(&pk), with_reference(&ctx), slice(&sig)));
    assert!(!run(slice(&pk), slice(&ctx), with_reference(&sig)));
}

#[test]
fn opcode_activation_matches_node_probe() {
    fn probe(opcode: u8, version: semver::Version) -> (Option<ExceptionCode>, i64) {
        let code = SliceData::from_raw(vec![0xC7, opcode], 16);
        let mut engine =
            Engine::with_capabilities(0).setup_with_libraries(code, None, None, None, vec![]);
        engine.set_version(version);
        let before = engine.gas_used();
        let error = engine.execute().unwrap_err();
        (tvm_exception_code(&error), engine.gas_used() - before)
    }

    let retired = semver::Version::new(1, 0, 8);
    let disabled = probe(0x4C, retired.clone());
    assert_eq!(disabled.0, Some(ExceptionCode::InvalidOpcode));
    assert_eq!(disabled, probe(0x4D, retired));

    let enabled = probe(0x4C, semver::Version::new(1, 0, 9));
    assert_eq!(enabled.0, Some(ExceptionCode::StackUnderflow));
    assert!(enabled.1 >= BLS_POP_VERIFY_GAS_PRICE);
}
