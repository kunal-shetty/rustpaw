//! Self-update from GitHub Releases with cargo-packager-updater.
//!
//! Release builds bake in the updater's public key (`RUSTPAW_UPDATE_PUBKEY`, made with
//! `cargo packager signer generate`); every download is checked against it before the installer
//! runs. Builds without a key never update themselves.

use std::sync::mpsc::Sender;

const REPO: &str = "https://github.com/kunal-shetty/rustpaw/releases";

pub fn pubkey() -> Option<&'static str> {
    option_env!("RUSTPAW_UPDATE_PUBKEY").filter(|k| !k.trim().is_empty())
}

/// Where the release manifest for a channel lives.
pub fn endpoint(channel: &str) -> String {
    if let Some(u) = option_env!("RUSTPAW_UPDATE_URL") {
        return u.to_string();
    }
    match channel {
        "beta" => format!("{REPO}/download/beta/latest.json"),
        _ => format!("{REPO}/latest/download/latest.json"),
    }
}

#[derive(Debug)]
pub enum Found {
    /// A newer version is ready to install.
    Update(Box<cargo_packager_updater::Update>),
    UpToDate,
    /// This build can't update itself (no key), or the check failed.
    Unavailable(String),
}

fn config(channel: &str) -> Result<cargo_packager_updater::Config, String> {
    let key = pubkey().ok_or("this build doesn't update itself (no signing key)")?;
    let url = cargo_packager_updater::url::Url::parse(&endpoint(channel)).map_err(|e| e.to_string())?;
    Ok(cargo_packager_updater::Config {
        endpoints: vec![url],
        pubkey: key.to_string(),
        windows: Some(cargo_packager_updater::WindowsConfig { installer_args: None, install_mode: Some(cargo_packager_updater::WindowsUpdateInstallMode::Passive) }),
    })
}

/// Check for an update (blocking: call off the UI thread).
pub fn check(channel: &str) -> Found {
    let cfg = match config(channel) {
        Ok(c) => c,
        Err(e) => return Found::Unavailable(e),
    };
    let current = match semver::Version::parse(env!("CARGO_PKG_VERSION")) {
        Ok(v) => v,
        Err(e) => return Found::Unavailable(e.to_string()),
    };
    match cargo_packager_updater::check_update(current, cfg) {
        Ok(Some(u)) => Found::Update(Box::new(u)),
        Ok(None) => Found::UpToDate,
        Err(e) => Found::Unavailable(format!("couldn't check for updates ({e})")),
    }
}

/// Check on a background thread; the answer arrives on `tx` and `wake` nudges the UI.
pub fn check_in_background(channel: String, tx: Sender<Found>, wake: impl Fn() + Send + 'static) {
    let _ = std::thread::Builder::new().name("update-check".into()).spawn(move || {
        let r = check(&channel);
        brain::log(&format!("update check ({channel}): {}", match &r {
            Found::Update(u) => format!("{} available", u.version),
            Found::UpToDate => "up to date".into(),
            Found::Unavailable(e) => e.clone(),
        }));
        let _ = tx.send(r);
        wake();
    });
}

/// Download, verify and run the installer. On success the installer takes over and this
/// process exits (the installer starts Rusty again).
pub fn install(update: &cargo_packager_updater::Update) -> Result<(), String> {
    update.download_and_install().map_err(|e| e.to_string())
}
