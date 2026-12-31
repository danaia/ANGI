//! Find the GGUF models on this device and describe them for the model menu.
use std::{
    fs,
    path::{Path, PathBuf},
};

/// Context, compute buffers and the CUDA runtime on top of the weights, measured on the Orin Nano.
const OVERHEAD: u64 = 700 << 20;

#[derive(Clone, Debug, PartialEq)]
pub(super) struct Model {
    pub path: PathBuf,
    pub name: String,
    pub size: u64,
    /// The file carries a multi-token prediction head, which llama.cpp uses to draft tokens.
    pub mtp: bool,
}

impl Model {
    fn read(path: PathBuf) -> Option<Self> {
        if path.extension()? != "gguf" {
            return None;
        }
        let stem = path.file_stem()?.to_str()?;
        // Vision projectors sit beside models but cannot chat on their own.
        if stem.starts_with("mmproj") {
            return None;
        }
        let size = fs::metadata(&path).ok()?.len();
        let (stem, mtp) = match stem.strip_prefix("mtp-") {
            Some(rest) => (rest, true),
            None => (stem, false),
        };
        let mut name = display_name(stem);
        if mtp {
            name.push_str(" MTP");
        }
        Some(Self { name, size, mtp, path })
    }

    pub fn memory_needed(&self) -> u64 {
        self.size + OVERHEAD
    }
}

/// `Qwen3.5-4B-Q4_K_M` reads as `Qwen3.5 4B`: the quantization suffix is not a choice people make here.
fn display_name(stem: &str) -> String {
    let words: Vec<_> = stem.split('-').collect();
    let end = words
        .iter()
        .position(|word| {
            let digits = word.trim_start_matches("IQ").trim_start_matches('Q');
            digits.len() < word.len() && digits.starts_with(|c: char| c.is_ascii_digit())
        })
        .filter(|&end| end > 0)
        .unwrap_or(words.len());
    words[..end].join(" ")
}

/// Models in `root` and its immediate folders, smallest first.
pub(super) fn discover(root: &Path) -> Vec<Model> {
    let files = |folder: &Path| -> Vec<PathBuf> {
        fs::read_dir(folder)
            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
            .unwrap_or_default()
    };
    let mut models: Vec<_> = files(root)
        .into_iter()
        .flat_map(|path| if path.is_dir() { files(&path) } else { vec![path] })
        .filter_map(Model::read)
        .collect();
    models.sort_by(|a, b| (a.size, &a.name).cmp(&(b.size, &b.name)));
    models
}

/// The largest model that fits in `available` bytes, else the smallest one.
pub(super) fn preferred(models: &[Model], available: u64) -> usize {
    models
        .iter()
        .rposition(|model| model.memory_needed() <= available)
        .unwrap_or(0)
}

pub(super) fn available_memory() -> u64 {
    fs::read_to_string("/proc/meminfo")
        .ok()
        .and_then(|text| {
            let line = text.lines().find_map(|line| line.strip_prefix("MemAvailable:"))?;
            line.split_whitespace().next()?.parse::<u64>().ok()
        })
        .map_or(u64::MAX, |kib| kib << 10)
}

pub(super) fn gigabytes(bytes: u64) -> String {
    format!("{:.1} GB", bytes as f64 / 1e9)
}
