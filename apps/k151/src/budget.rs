#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub struct Heap {
    pub min_free: u32,
    pub largest: u32,
}

impl Heap {
    fn record(&mut self, next: Self) {
        self.min_free = self.min_free.min(next.min_free);
        self.largest = self.largest.min(next.largest);
    }
}

#[derive(Debug, Default, Clone, Copy)]
pub struct Sample {
    pub internal: Heap,
    pub dma: Heap,
    pub psram: Heap,
}

#[derive(Debug, Default)]
pub struct Trial {
    pub low: Sample,
    pub overlap: u32,
    samples: u32,
}

#[derive(Debug)]
pub struct Budget {
    pub package_bytes: u32,
    pub wasm_bytes: u32,
    pub wasm_ms: u32,
    pub output_bytes: u32,
}

impl Trial {
    pub fn record(&mut self, sample: Sample) {
        if self.samples == 0 {
            self.low = sample;
        } else {
            self.low.internal.record(sample.internal);
            self.low.dma.record(sample.dma);
            self.low.psram.record(sample.psram);
        }
        self.samples = self.samples.saturating_add(1);
    }

    pub fn budget(&self, flash_free: u32) -> Budget {
        let ram = self.low;
        let allow_wasm = ram.internal.min_free >= 32 * 1024
            && ram.dma.largest >= 8 * 1024
            && ram.psram.min_free >= 512 * 1024
            && ram.psram.largest >= 256 * 1024;
        Budget {
            package_bytes: (flash_free.saturating_sub(1024 * 1024 + 256 * 1024) / 2)
                .min(1024 * 1024),
            wasm_bytes: if allow_wasm { 64 * 1024 } else { 0 },
            wasm_ms: if allow_wasm { 5 } else { 0 },
            output_bytes: if allow_wasm { 1024 } else { 0 },
        }
    }
}
