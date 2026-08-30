use std::path::{Path, PathBuf};

const IMAGE_EXTENSIONS: &[&str] = &["png", "jpg", "jpeg", "webp", "avif"];

pub struct AssetScanner;

impl AssetScanner {
    pub fn discover_local_assets(dir: &Path) -> Vec<PathBuf> {
        // A missing test-assets directory is a normal state for an installed
        // application, so discovery returns an empty list instead of failing
        // application startup.
        let mut assets = Vec::new();
        collect_assets(dir, &mut assets);
        assets.sort_by_key(|path| path.to_string_lossy().to_ascii_lowercase());
        assets
    }
}

fn collect_assets(dir: &Path, assets: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.filter_map(Result::ok) {
        let path = entry.path();
        if path.is_dir() {
            collect_assets(&path, assets);
        } else if path.is_file() && is_supported_image(&path) {
            assets.push(path);
        }
    }
}

fn is_supported_image(path: &Path) -> bool {
    path.extension()
        .and_then(|extension| extension.to_str())
        .map(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|supported| extension.eq_ignore_ascii_case(supported))
        })
        .unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn discovers_supported_extensions_case_insensitively() {
        assert!(is_supported_image(Path::new("sample.PNG")));
        assert!(is_supported_image(Path::new("sample.jpeg")));
        assert!(is_supported_image(Path::new("sample.avif")));
        assert!(!is_supported_image(Path::new("sample.txt")));
    }
}
