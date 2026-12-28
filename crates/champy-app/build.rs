fn main() {
    println!("cargo:rerun-if-changed=Cargo.toml");
    // Embed UTC/local build date string without adding external build-deps.
    let date = std::process::Command::new("powershell")
        .args([
            "-NoProfile",
            "-Command",
            "(Get-Date).ToString('dd MMM yyyy, HH:mm', [System.Globalization.CultureInfo]::InvariantCulture)",
        ])
        .output()
        .ok()
        .and_then(|o| String::from_utf8(o.stdout).ok())
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| "unknown".to_string());
    println!("cargo:rustc-env=CHAMPY_BUILD_DATE={date}");
}
