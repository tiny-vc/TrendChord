use std::{
    fs,
    io::Read,
    path::PathBuf,
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};

use serde::{Serialize, de::DeserializeOwned};

use super::{
    instruments::{Instrument, MarketKind},
    preferences,
};

const BYTE_LIMIT: u64 = 4 * 1024 * 1024;
const FILE_LIMIT: usize = 24;
static WRITE: Mutex<()> = Mutex::new(());

pub fn now_ms() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |time| time.as_millis() as u64)
}

fn path(kind: &str, instrument: Instrument) -> Option<PathBuf> {
    let symbol = instrument.pair.symbol();
    if !symbol
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return None;
    }
    let market = match instrument.kind {
        MarketKind::Spot => "spot",
        MarketKind::Perpetual => "perpetual",
    };
    preferences::config_file("market-cache-v1")
        .map(|directory| directory.join(format!("{market}-{symbol}-{kind}.json")))
}

pub fn load<T: DeserializeOwned>(kind: &str, instrument: Instrument) -> Option<T> {
    let file = fs::File::open(path(kind, instrument)?).ok()?;
    let mut bytes = Vec::new();
    file.take(BYTE_LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > BYTE_LIMIT {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub fn save(kind: &str, instrument: Instrument, data: &impl Serialize) {
    let Some(path) = path(kind, instrument) else {
        return;
    };
    let Ok(bytes) = serde_json::to_vec(data) else {
        return;
    };
    if bytes.len() as u64 > BYTE_LIMIT {
        return;
    }
    let Ok(_guard) = WRITE.lock() else { return };
    if preferences::write_config(&path, &bytes).is_err() {
        return;
    }
    let Some(directory) = path.parent() else {
        return;
    };
    let Ok(entries) = fs::read_dir(directory) else {
        return;
    };
    let mut saved: Vec<_> = entries
        .flatten()
        .filter_map(|entry| {
            let entry_path = entry.path();
            if entry_path.extension().and_then(|ext| ext.to_str()) != Some("json") {
                return None;
            }
            Some((entry.metadata().ok()?.modified().ok()?, entry_path))
        })
        .collect();
    saved.sort_unstable_by(|a, b| b.cmp(a));
    for (_, old) in saved.into_iter().skip(FILE_LIMIT) {
        let _ = fs::remove_file(old);
    }
}
