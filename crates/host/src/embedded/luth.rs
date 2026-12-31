use std::num::NonZeroU32;
use std::path::Path;
use std::sync::OnceLock;
use std::sync::atomic::Ordering;

use llama_cpp_2::{
    DecodeError,
    context::{LlamaContext, params::LlamaContextParams},
    llama_backend::LlamaBackend,
    llama_batch::LlamaBatch,
    model::{LlamaModel, params::LlamaModelParams},
};
use mayoli_host::models::LUTH;
use mayoli_host::{Cancel, Error, Judge};
use zeroize::{Zeroize, Zeroizing};

const WINDOW: u32 = 2048;
const STEP: usize = 32;

static BACKEND: OnceLock<Option<LlamaBackend>> = OnceLock::new();

pub struct Luth {
    model: LlamaModel,
    backend: &'static LlamaBackend,
    threads: i32,
}

pub struct Reader<'a> {
    model: &'a LlamaModel,
    context: LlamaContext<'a>,
}

impl Drop for Reader<'_> {
    fn drop(&mut self) {
        self.context.clear_kv_cache();
    }
}

impl Luth {
    pub fn load(models: &Path, threads: i32, cancel: &Cancel) -> Result<Self, Error> {
        let weights = LUTH.open(models)?;
        let backend = BACKEND.get_or_init(|| {
            let mut backend = LlamaBackend::init().ok()?;
            backend.void_logs();
            Some(backend)
        });
        let backend = backend.as_ref().ok_or(Error::Engine)?;
        let interrupted = cancel.flag();
        let model = LlamaModel::load_from_file(
            backend,
            weights.path()?,
            &LlamaModelParams::default()
                .with_n_gpu_layers(0)
                .with_progress_callback(move |_| !interrupted.load(Ordering::Acquire))
                .with_devices(&[])
                .map_err(|_| Error::Engine)?,
        )
        .map_err(|_| Error::OutOfMemory)?;
        Ok(Self {
            model,
            backend,
            threads,
        })
    }

    pub fn prepare(&self) -> Result<Reader<'_>, Error> {
        let params = LlamaContextParams::default()
            .with_op_offload(false)
            .with_offload_kqv(false)
            .with_n_ctx(NonZeroU32::new(WINDOW))
            .with_n_batch(WINDOW)
            .with_n_threads(self.threads)
            .with_n_threads_batch(self.threads);
        let context = self
            .model
            .new_context(self.backend, params)
            .map_err(|_| Error::OutOfMemory)?;
        Ok(Reader {
            model: &self.model,
            context,
        })
    }
}

impl Judge for Luth {
    fn choose(
        &mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error> {
        self.prepare()?.choose(instructions, words, choices, cancel)
    }
}

impl Reader<'_> {
    pub fn choose(
        mut self,
        instructions: &str,
        words: &str,
        choices: u8,
        cancel: &Cancel,
    ) -> Result<u8, Error> {
        let vocab = self.model.vocab();
        let mut tokens = Vec::new();
        tokens
            .try_reserve_exact(instructions.len() + words.len() + 128)
            .map_err(|_| Error::OutOfMemory)?;
        vocab.tokenize_into(b"<|im_start|>system\n", &mut tokens, false, true);
        vocab.tokenize_into(instructions.as_bytes(), &mut tokens, false, false);
        vocab.tokenize_into(b"<|im_end|>\n<|im_start|>user\n", &mut tokens, false, true);
        let mut quoted = Zeroizing::new(Vec::new());
        quoted
            .try_reserve_exact(words.len() + 64)
            .map_err(|_| Error::OutOfMemory)?;
        quoted.extend_from_slice("Réponse de l’enfant : « ".as_bytes());
        quoted.extend_from_slice(words.as_bytes());
        quoted.extend_from_slice(" »".as_bytes());
        vocab.tokenize_into(&quoted, &mut tokens, false, false);
        vocab.tokenize_into(
            b"<|im_end|>\n<|im_start|>assistant\n<think>\n\n</think>\n\n",
            &mut tokens,
            false,
            true,
        );
        let result = if tokens.len() >= WINDOW as usize {
            Err(Error::InvalidInput)
        } else {
            tokens.chunks(STEP).try_for_each(|step| {
                cancel.check()?;
                let mut batch = LlamaBatch::get_one(step).map_err(|_| Error::InvalidInput)?;
                self.context
                    .decode(&mut batch)
                    .map_err(|error| match error {
                        DecodeError::Unknown(-2) => Error::OutOfMemory,
                        _ => Error::Engine,
                    })
            })
        };
        for token in &mut tokens {
            token.0.zeroize();
        }
        result?;
        cancel.check()?;
        let logits = self.context.get_logits();
        let mut best = None;
        let mut high = f32::NEG_INFINITY;
        for index in 0..choices {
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
    }
}
