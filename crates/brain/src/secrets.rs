//! The API key lives in the OS keychain (Windows Credential Manager / macOS Keychain).
//! `RUSTPAW_API_KEY` or `NVIDIA_API_KEY` in the environment take precedence, for development.

const SERVICE: &str = "Rustpaw";
const USER: &str = "nvidia_api_key";

pub fn api_key() -> Option<String> {
    for var in ["RUSTPAW_API_KEY", "NVIDIA_API_KEY"] {
        if let Ok(v) = std::env::var(var) {
            if !v.trim().is_empty() {
                return Some(v.trim().to_string());
            }
        }
    }
    keyring::Entry::new(SERVICE, USER).ok()?.get_password().ok().filter(|k| !k.is_empty())
}

pub fn set_api_key(key: &str) -> anyhow::Result<()> {
    let e = keyring::Entry::new(SERVICE, USER)?;
    if key.trim().is_empty() {
        let _ = e.delete_credential();
    } else {
        e.set_password(key.trim())?;
    }
    Ok(())
}
