use super::{
    ADULT, Result, listen, manifest, settle, signed, slot,
    support::{capture, computing},
    voice::LAN,
};
use ed25519_dalek::SigningKey;
use mayoli_core::{MicState, QuestionId, RequestAttempt, TurnContext};
use mayoli_modules::{Answer, Error, MAX_COMPUTED_BYTES, Package, calibrate, pack};
use serde_json::json;
use std::cell::Cell;

const TOUR: &str = include_str!("../../examples/tour.wat");
const SLOWEST: &str = include_str!("../../src/slowest.wat");

fn program(data: &str, other: &str, body: &str) -> String {
    format!(
        r#"(module (memory (export "memory") 1) (data (i32.const 0) "{data}") {other}
        (func (export "compute") (param i32 i32 i32 i32 i32 i32 i32 i32 i32) (result i64) {body}))"#
    )
}

#[test]
fn a_signed_calculation_supplies_data_without_memory_or_effect() -> Result {
    let mut slot = slot()?;
    slot.install(ADULT, computing(&manifest(), TOUR)?, |_, _| Ok(()))?;
    listen(&mut slot)?;
    let request = capture(&mut slot)?;
    let before = slot.snapshot();
    for _ in 0..2 {
        assert_eq!(slot.compute(&request.context)?, "tour 01");
        assert_eq!(slot.snapshot(), before);
    }
    let mut later = request.context;
    later.dialogue_turn = Some(63);
    assert_eq!(slot.compute(&later)?, "tour 64");
    slot.install(ADULT, signed(2, 1, 800)?, |_, _| Ok(()))?;
    assert_eq!(slot.compute(&request.context)?, "");
    Ok(())
}

#[test]
fn the_program_receives_the_documented_state_in_order() -> Result {
    let store: String = (0..9)
        .map(|index| {
            format!("(i32.store8 (i32.const {index}) (i32.add (local.get {index}) (i32.const 48)))")
        })
        .collect();
    let wat = program("", "", &format!("{store} (i64.const 9)"));
    let package = Package::verify(computing(&manifest(), &wat)?)?;
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    listen(&mut slot)?;
    let context = TurnContext {
        dialogue_turn: Some(1),
        current_question: Some(QuestionId(2)),
        question_index: 3,
        total_questions: 4,
        attempts_used: 5,
        attempts_remaining: 6,
        hints_used: 7,
        hints_remaining: 8,
        score: 9,
        ..capture(&mut slot)?.context
    };
    assert_eq!(package.compute(&context, 10_000)?, "123456789");
    Ok(())
}

#[test]
fn a_failed_calculation_leaves_the_turn_playable() -> Result {
    let too_long = format!(
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 2048)) (i64.const {})",
        MAX_COMPUTED_BYTES + 1
    );
    for (data, other, body) in [
        ("", "", "(loop (br 0)) (i64.const 1)"),
        (
            "ok",
            "(func $spin (loop (br 0))) (start $spin)",
            "(i64.const 2)",
        ),
        (
            "ok",
            "",
            "(if (i32.eq (memory.grow (i32.const 1)) (i32.const -1)) (then unreachable)) (i64.const 2)",
        ),
        (
            "ok",
            "(func $deep (param i32) (result i64)
                (if (result i64) (local.get 0)
                    (then (call $deep (i32.sub (local.get 0) (i32.const 1))))
                    (else (i64.const 2))))",
            "(call $deep (i32.const 100))",
        ),
        ("ok", "(table 100000 funcref)", "(i64.const 2)"),
        ("ok", "(table 1 funcref) (table 1 funcref)", "(i64.const 2)"),
        ("", "", "unreachable"),
        ("", "", &too_long),
        ("", "", "(i64.const 0xffff00000002)"),
        ("", "", "(i64.const -1)"),
        ("", "", "(i64.const 0)"),
        ("\\ff", "", "(i64.const 1)"),
        (" ", "", "(i64.const 1)"),
        ("a\\nb", "", "(i64.const 3)"),
    ] {
        let mut slot = slot()?;
        slot.install(
            ADULT,
            computing(&manifest(), &program(data, other, body))?,
            |_, _| Ok(()),
        )?;
        listen(&mut slot)?;
        let request = capture(&mut slot)?;
        let before = slot.snapshot();
        assert_eq!(
            slot.compute(&request.context),
            Err(Error::Compute),
            "{body}"
        );
        assert_eq!(slot.snapshot(), before);
        let step = slot
            .answer(
                LAN,
                request.listen_id,
                RequestAttempt::Initial,
                Answer::Word(0),
            )
            .ok_or(Error::Launch)?;
        settle(&mut slot, step)?;
        assert_eq!(slot.snapshot().games_completed, 1);
        assert_eq!(slot.snapshot().mic, MicState::Off);
    }
    Ok(())
}

#[test]
fn fuel_and_output_stop_exactly_at_their_ceilings() -> Result {
    let body = format!(
        "(memory.fill (i32.const 0) (i32.const 97) (i32.const 2048)) (i64.const {MAX_COMPUTED_BYTES})"
    );
    let package = Package::verify(computing(&manifest(), &program("", "", &body))?)?;
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    listen(&mut slot)?;
    let context = capture(&mut slot)?.context;
    let enough = (0..1000)
        .find(|&fuel| package.compute(&context, fuel).is_ok())
        .ok_or(Error::Compute)?;
    assert!(enough > 0);
    assert_eq!(package.compute(&context, enough)?.len(), MAX_COMPUTED_BYTES);
    assert_eq!(package.compute(&context, enough - 1), Err(Error::Compute));
    Ok(())
}

#[test]
fn calibration_finds_the_fuel_of_the_longest_call_from_loops_that_never_trap() -> Result {
    assert_eq!(
        wat::parse_str(SLOWEST)?,
        include_bytes!("../../src/slowest.wasm")
    );
    let once = SLOWEST
        .replace("(br $again)", "(return (i64.const 1))")
        .replace(" 1)\n", " 1) (data (i32.const 0) \"a\")\n");
    let package = Package::verify(computing(&manifest(), &once)?)?;
    let mut slot = slot()?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    listen(&mut slot)?;
    let mut context = capture(&mut slot)?.context;
    for question_index in 0..5 {
        context.question_index = question_index;
        assert!(
            package.compute(&context, 10_000).is_ok(),
            "{question_index}"
        );
    }
    let (clock, readings) = (Cell::new(0), Cell::new(0));
    let fuel = calibrate(|| {
        let slow = readings.replace(readings.get() + 1) < 10;
        clock.replace(clock.get() + if slow { 20_000 } else { 4_000 })
    })?;
    assert_eq!((fuel, readings.get()), (225_000, 20));
    Ok(())
}

#[test]
fn a_program_with_access_or_oversized_needs_never_reaches_the_target() -> Result {
    let compute = |params: &str, result: &str, body: &str| {
        format!(
            r#"(module (memory (export "memory") 1)
            (func (export "compute") (param {params}) (result {result}) {body}))"#
        )
    };
    let nine = "i32 i32 i32 i32 i32 i32 i32 i32 i32";
    let exports: String = (0..15)
        .map(|index| format!(r#"(export "{index}" (memory 0))"#))
        .collect();
    for wat in [
        r#"(module (import "env" "open_mic" (func)) (memory (export "memory") 1))"#.to_owned(),
        TOUR.replace(
            "(memory (export",
            "(import \"env\" \"memory\" (memory 1)) (memory (export",
        ),
        TOUR.replace("\"compute\"", "\"other\""),
        TOUR.replace("\"memory\"", "\"other\""),
        TOUR.replace("\"memory\") 1", "\"memory\") 2"),
        compute("i32", "i64", "(i64.const 1)"),
        compute(nine, "i32", "(i32.const 1)"),
        compute(nine, "i64", "(i64.trunc_f64_u (f64.const 1))"),
        program("", r#"(data (i32.const -1) "a")"#, "(i64.const 1)"),
        program("", r#"(data (i32.const 65535) "ab")"#, "(i64.const 1)"),
        program(
            "",
            "(global i32 (i32.add (i32.const 1) (i32.const 1)))",
            "(i64.const 1)",
        ),
        r#"(module binary "\00asm\01\00\00\00\0a\06\01\ff\ff\ff\ff\0f")"#.to_owned(),
        r#"(module binary "\00asm\01\00\00\00\05\03\01\00\01\0b\0a\01\00\41\00\0b\ff\ff\ff\ff\0f")"#
            .to_owned(),
        program(
            "",
            "(func (result i32 i32) (i32.const 1) (i32.const 1))",
            "(i64.const 1)",
        ),
        program("", &"(func)".repeat(400), "(i64.const 1)"),
        program("", &exports, "(i64.const 1)"),
        format!(
            r#"(module binary "\00asm\01\00\00\00\0a\e9\07\00{}")"#,
            "a".repeat(1000)
        ),
    ] {
        assert_eq!(
            Package::verify(computing(&manifest(), &wat)?).err(),
            Some(Error::Compute),
            "{wat}"
        );
    }
    Ok(())
}

#[test]
fn a_target_without_a_calculation_budget_keeps_its_game() -> Result {
    let mut slot = super::support::connected_slot(
        "echo",
        mayoli_modules::Limits {
            file: 30_000,
            storage: 30_000,
            fuel: 0,
        },
    )?;
    slot.install(ADULT, signed(1, 1, 800)?, |_, _| Ok(()))?;
    let listening = listen(&mut slot)?;
    let mut input = manifest();
    input["version"] = json!(2);
    assert_eq!(
        slot.install(ADULT, computing(&input, TOUR)?, |_, _| Err(Error::Launch)),
        Err(Error::Resources)
    );
    assert_eq!(slot.snapshot().active_listen_id, Some(listening));
    let unchecked = computing(&input, "(module)")?;
    assert_eq!(slot.prepare(unchecked).err(), Some(Error::Resources));
    Ok(())
}

#[test]
fn the_turn_budget_reserves_the_largest_calculated_output() -> Result {
    let mut input = manifest();
    input["rules"] = json!("a".repeat(14_500));
    pack(
        &SigningKey::from_bytes(&[1; 32]),
        &input.to_string(),
        |_| Ok(vec![1]),
    )?;
    assert_eq!(computing(&input, TOUR), Err(Error::Resources));
    Ok(())
}
