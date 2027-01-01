use alloc::string::String;
use mayoli_core::{PhaseKind, TargetCapabilities, TurnContext};
use wasmi::{
    Config, EnforcedLimits, Engine, ExternType, Instance, Linker, Module, StackLimits, Store,
    StoreLimits, StoreLimitsBuilder,
    core::{
        TrapCode,
        ValType::{I32, I64},
    },
};
use wasmparser::{BinaryReaderError, DataKind, Operator, Parser, Payload};

use crate::{Error, manifest::text};

pub const MAX_WASM_BYTES: usize = 8 * 1024;
pub const MAX_COMPUTED_BYTES: usize = 1024;
pub const FUEL: u64 = 0;
pub const LONGEST_CALL_US: u64 = 5_000;
const FIRST_FUEL: u64 = 1_000_000;
const CALIBRATION_ROUNDS: usize = 20;
const SLOWEST: &[u8] = include_bytes!("slowest.wasm");
const SLOWEST_LOOPS: u8 = 5;
const PAGE_BYTES: usize = 64 * 1024;
const MAX_TABLE_ELEMENTS: usize = 1024;
const MAX_EXPORTS: usize = 16;
const STACK: StackLimits = StackLimits {
    initial_value_stack_height: 128,
    maximum_value_stack_height: 4096,
    maximum_recursion_depth: 64,
};

type State = (i32, i32, i32, i32, i32, i32, i32, i32, i32);

pub(crate) struct Compute(Module);

impl From<wasmi::Error> for Error {
    fn from(_: wasmi::Error) -> Self {
        Self::Compute
    }
}

impl From<BinaryReaderError> for Error {
    fn from(_: BinaryReaderError) -> Self {
        Self::Compute
    }
}

impl Compute {
    pub fn parse(wasm: &[u8]) -> Result<Self, Error> {
        if !loads_without_panic(wasm)? {
            return Err(Error::Compute);
        }
        let mut config = Config::default();
        config
            .consume_fuel(true)
            .floats(false)
            .wasm_extended_const(false)
            .wasm_memory64(false)
            .wasm_multi_value(false)
            .ignore_custom_sections(true)
            .set_cached_stacks(0)
            .set_stack_limits(STACK)
            .enforced_limits(EnforcedLimits::strict());
        let module = Module::new(&Engine::new(&config), wasm)?;
        let entry = matches!(module.get_export("compute"), Some(ExternType::Func(entry))
            if entry.params() == [I32; 9] && entry.results() == [I64]);
        let memory = matches!(module.get_export("memory"), Some(ExternType::Memory(memory))
            if memory.minimum() <= 1);
        if module.imports().len() > 0 || module.exports().count() > MAX_EXPORTS || !entry || !memory
        {
            return Err(Error::Compute);
        }
        Ok(Self(module))
    }

    fn call(
        &self,
        context: &TurnContext,
        fuel: u64,
    ) -> Result<(Store<StoreLimits>, Instance, u64), wasmi::Error> {
        let engine = self.0.engine();
        let limits = StoreLimitsBuilder::new()
            .memory_size(PAGE_BYTES)
            .table_elements(MAX_TABLE_ELEMENTS)
            .tables(1)
            .memories(1)
            .instances(1)
            .build();
        let mut store = Store::new(engine, limits);
        store.limiter(|limits| limits);
        store.set_fuel(fuel)?;
        let instance = Linker::new(engine)
            .instantiate(&mut store, &self.0)?
            .start(&mut store)?;
        let state: State = (
            context.dialogue_turn.unwrap_or(0).into(),
            context.current_question.map_or(0, |id| id.raw()).into(),
            context.question_index.into(),
            context.total_questions.into(),
            context.attempts_used.into(),
            context.attempts_remaining.into(),
            context.hints_used.into(),
            context.hints_remaining.into(),
            context.score.into(),
        );
        let output = instance
            .get_typed_func::<State, i64>(&store, "compute")?
            .call(&mut store, state)?;
        Ok((store, instance, output as u64))
    }

    pub fn run(&self, context: &TurnContext, fuel: u64) -> Result<String, Error> {
        let (store, instance, output) = self.call(context, fuel)?;
        let (start, len) = ((output >> 32) as usize, output as u32 as usize);
        let memory = instance
            .get_memory(&store, "memory")
            .ok_or(Error::Compute)?;
        let bytes = memory
            .data(&store)
            .get(start..)
            .and_then(|bytes| bytes.get(..len))
            .filter(|bytes| bytes.len() <= MAX_COMPUTED_BYTES)
            .ok_or(Error::Compute)?;
        core::str::from_utf8(bytes)
            .ok()
            .filter(|value| text(value))
            .map(String::from)
            .ok_or(Error::Compute)
    }
}

pub fn calibrate(now_us: impl Fn() -> u64) -> Result<u64, Error> {
    let slowest = Compute::parse(SLOWEST)?;
    let duration = |question_index, fuel| {
        let context = TurnContext {
            phase: PhaseKind::Dialogue,
            dialogue_turn: None,
            current_question: None,
            question_index,
            total_questions: 0,
            attempts_used: 0,
            attempts_remaining: 0,
            hints_used: 0,
            hints_remaining: 0,
            score: 0,
            max_points_this_question: 0,
            awaiting_confirmation: false,
            capabilities: TargetCapabilities::full_robot(),
        };
        let started = now_us();
        let ended = slowest.call(&context, fuel);
        let elapsed = now_us().saturating_sub(started);
        match ended {
            Err(error) if error.as_trap_code() == Some(TrapCode::OutOfFuel) => Ok(elapsed),
            _ => Err(Error::Compute),
        }
    };
    let mut fuel = FIRST_FUEL;
    for _ in 0..CALIBRATION_ROUNDS {
        let mut durations = (0..SLOWEST_LOOPS).map(|index| duration(index, fuel));
        let longest = durations.try_fold(0, |longest, next| next.map(|next| longest.max(next)))?;
        if longest <= LONGEST_CALL_US {
            return Ok(fuel);
        }
        fuel = fuel * LONGEST_CALL_US / longest * 9 / 10;
    }
    Err(Error::Compute)
}

fn loads_without_panic(wasm: &[u8]) -> Result<bool, Error> {
    for payload in Parser::new(0).parse_all(wasm) {
        let Payload::DataSection(segments) = payload? else {
            continue;
        };
        for segment in segments {
            let segment = segment?;
            let DataKind::Active { offset_expr, .. } = segment.kind else {
                continue;
            };
            let Operator::I32Const { value } = offset_expr.get_operators_reader().read()? else {
                return Ok(false);
            };
            if value as u32 as usize > PAGE_BYTES.saturating_sub(segment.data.len()) {
                return Ok(false);
            }
        }
    }
    Ok(true)
}
