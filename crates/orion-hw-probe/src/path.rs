use std::path::{Path, PathBuf};
use std::sync::OnceLock;

static CACHED_NVIDIA_SMI: OnceLock<Option<PathBuf>> = OnceLock::new();

/// Cached lookup for `nvidia-smi` executable.
///
/// Searches:
/// 1. `PATH` environment variable directories
/// 2. `C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe`
/// 3. `C:\Windows\System32\DriverStore\FileRepository\nv_dispi*\nvidia-smi.exe`
///
/// The result is cached in a `OnceLock` to prevent slow repeated disk walks.
pub fn find_nvidia_smi() -> Option<PathBuf> {
    CACHED_NVIDIA_SMI
        .get_or_init(find_nvidia_smi_uncached)
        .clone()
}

/// Uncached search across candidate locations for nvidia-smi.
pub fn find_nvidia_smi_uncached() -> Option<PathBuf> {
    // 1. Search PATH
    if let Some(path) = search_path_env() {
        return Some(path);
    }

    // 2. Search standard Program Files NVSMI path
    let standard_nvsmi = Path::new(r"C:\Program Files\NVIDIA Corporation\NVSMI\nvidia-smi.exe");
    if standard_nvsmi.is_file() {
        return Some(standard_nvsmi.to_path_buf());
    }

    // 3. Search Windows DriverStore FileRepository for nv_dispi*
    if let Some(path) = search_driver_store() {
        return Some(path);
    }

    None
}

fn search_path_env() -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let exe = dir.join("nvidia-smi.exe");
        if exe.is_file() {
            return Some(exe);
        }
        #[cfg(not(windows))]
        {
            let bin = dir.join("nvidia-smi");
            if bin.is_file() {
                return Some(bin);
            }
        }
    }
    None
}

fn search_driver_store() -> Option<PathBuf> {
    let file_repo = Path::new(r"C:\Windows\System32\DriverStore\FileRepository");
    if !file_repo.is_dir() {
        return None;
    }

    let entries = match std::fs::read_dir(file_repo) {
        Ok(e) => e,
        Err(_) => return None,
    };

    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let name_str = file_name.to_string_lossy();
        if name_str.to_ascii_lowercase().starts_with("nv_dispi") {
            let candidate = entry.path().join("nvidia-smi.exe");
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}
