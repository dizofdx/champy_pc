use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::Read;
use std::path::Path;

pub fn sha256_file_hex(path: &Path) -> Result<String, String> {
    let mut file = File::open(path).map_err(|e| format!("open {}: {e}", path.display()))?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf).map_err(|e| format!("read {}: {e}", path.display()))?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

#[derive(Debug, Clone, serde::Deserialize)]
pub struct AssetHashManifest {
    pub xray_exe_sha256: String,
    pub wintun_dll_sha256: String,
}

/// Verifies `xray.exe` and `wintun.dll` in `asset_dir` against `asset-hashes.json` if present.
/// Returns `Ok(true)` if manifest existed and verified, `Ok(false)` if manifest missing (dev mode).
pub fn verify_runtime_assets(asset_dir: &Path) -> Result<bool, String> {
    let manifest_path = asset_dir.join("asset-hashes.json");
    if !manifest_path.exists() {
        return Ok(false);
    }
    let raw = std::fs::read_to_string(&manifest_path)
        .map_err(|e| format!("read asset-hashes.json: {e}"))?;
    let manifest = parse_asset_manifest(&raw)?;

    let xray_actual = sha256_file_hex(&asset_dir.join("xray.exe"))?;
    if !xray_actual.eq_ignore_ascii_case(&manifest.xray_exe_sha256) {
        return Err(format!(
            "xray.exe SHA-256 mismatch (expected {}, got {xray_actual})",
            manifest.xray_exe_sha256
        ));
    }
    let wintun_actual = sha256_file_hex(&asset_dir.join("wintun.dll"))?;
    if !wintun_actual.eq_ignore_ascii_case(&manifest.wintun_dll_sha256) {
        return Err(format!(
            "wintun.dll SHA-256 mismatch (expected {}, got {wintun_actual})",
            manifest.wintun_dll_sha256
        ));
    }
    Ok(true)
}

/// Parses `asset-hashes.json` safely, stripping a leading UTF-8 BOM (`\u{FEFF}`)
/// that Windows PowerShell 5.1 writes with `Set-Content -Encoding UTF8`.
pub fn parse_asset_manifest(raw: &str) -> Result<AssetHashManifest, String> {
    let clean = raw.trim_start_matches('\u{FEFF}').trim();
    serde_json::from_str(clean).map_err(|e| format!("parse asset-hashes.json: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_manifest_with_utf8_bom() {
        let with_bom = "\u{FEFF}{\"xray_exe_sha256\":\"aaaa\",\"wintun_dll_sha256\":\"bbbb\"}";
        let m = parse_asset_manifest(with_bom).expect("BOM manifest must parse");
        assert_eq!(m.xray_exe_sha256, "aaaa");
        assert_eq!(m.wintun_dll_sha256, "bbbb");
    }

    #[test]
    fn verifies_local_runtime_assets_if_present() {
        let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../runtime");
        if dir.join("asset-hashes.json").exists() {
            assert_eq!(verify_runtime_assets(&dir), Ok(true));
        }
    }
}
