mod common;

use std::io::Write;
use std::num::NonZeroU32;
use std::process::ExitCode;

use llama_cpp_2::{
    DecodeError,
    context::params::LlamaContextParams,
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
};
use mayoli_host::{Error, MAX_TEXT, Model};
use zeroize::Zeroize;

const LUTH: Model = Model {
    size: 1274397920,
    sha256: [
        0xc2, 0x20, 0x9d, 0xf7, 0x2b, 0x47, 0xfe, 0x4c, 0x5d, 0xe4, 0xe5, 0x6e, 0xed, 0xa8, 0x92,
        0x81, 0x4b, 0x1f, 0xe3, 0x1a, 0xa4, 0xde, 0x6b, 0x5f, 0x8a, 0x17, 0xb3, 0x59, 0x0b, 0x0b,
        0x62, 0x7d,
    ],
};

fn main() -> ExitCode {
    common::finish(classify())
}

fn classify() -> Result<(), Error> {
    let weights = common::model("Luth-2-2B-Q4_K_M.gguf", LUTH)?;
    let mut backend = LlamaBackend::init().map_err(|_| Error::Engine)?;
    backend.void_logs();

    let model = LlamaModel::load_from_file(
        &backend,
        &weights.path,
        &LlamaModelParams::default()
            .with_n_gpu_layers(0)
            .with_devices(&[])
            .map_err(|_| Error::Engine)?,
    )
    .map_err(|_| Error::OutOfMemory)?;
    let params = LlamaContextParams::default()
        .with_op_offload(false)
        .with_offload_kqv(false)
        .with_n_ctx(NonZeroU32::new(2048))
        .with_n_batch(2048)
        .with_n_threads(6)
        .with_n_threads_batch(6);
    let mut ctx = model
        .new_context(&backend, params)
        .map_err(|_| Error::OutOfMemory)?;
    let input = common::input(3 + 16_384 + MAX_TEXT)?;
    let [choices @ 1..=26, lo, hi, data @ ..] = input.as_slice() else {
        return Err(Error::InvalidInput);
    };
    let (system, words) = data
        .split_at_checked(u16::from_le_bytes([*lo, *hi]) as usize)
        .ok_or(Error::InvalidInput)?;
    let vocab = model.vocab();
    let mut tokens = Vec::new();
    tokens
        .try_reserve_exact(input.len() + 128)
        .map_err(|_| Error::OutOfMemory)?;
    vocab.tokenize_into(b"<|im_start|>system\n", &mut tokens, false, true);
    vocab.tokenize_into(system, &mut tokens, false, false);
    vocab.tokenize_into(b"<|im_end|>\n<|im_start|>user\n", &mut tokens, false, true);
    let mut quoted = zeroize::Zeroizing::new(Vec::new());
    quoted
        .try_reserve_exact(words.len() + 64)
        .map_err(|_| Error::OutOfMemory)?;
    quoted.extend_from_slice("Réponse de l’enfant : « ".as_bytes());
    quoted.extend_from_slice(words);
    quoted.extend_from_slice(" »".as_bytes());
    vocab.tokenize_into(&quoted, &mut tokens, false, false);
    vocab.tokenize_into(
        b"<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n",
        &mut tokens,
        false,
        true,
    );
    let result = if tokens.len() >= 2048 {
        Err(Error::InvalidInput)
    } else {
        LlamaBatch::get_one(&tokens)
            .map_err(|_| Error::InvalidInput)
            .and_then(|mut batch| {
                ctx.decode(&mut batch).map_err(|error| match error {
                    DecodeError::Unknown(-2) => Error::OutOfMemory,
                    _ => Error::Engine,
                })
            })
    };
    for token in &mut tokens {
        token.0.zeroize();
    }
    let choice = result.and_then(|_| {
        let logits = ctx.get_logits();
        let mut best = None;
        let mut high = f32::NEG_INFINITY;
        for index in 0..*choices {
            let code = vocab.tokenize(&[b'A' + index], false, false);
            let [token] = code.as_slice() else {
                return Err(Error::Engine);
            };
            let score = *logits.get(token.0 as usize).ok_or(Error::Engine)?;
            if score > high {
                high = score;
                best = Some(index);
            }
        }
        best.ok_or(Error::Engine)
    });
    ctx.clear_kv_cache();
    std::io::stdout()
        .write_all(&[choice?])
        .map_err(|_| Error::Engine)
}
