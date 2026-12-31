//! Separate device-key and passphrase-sealed TOTP collections. No history, archive or sync rows.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use cbx_domain::authenticator::{TokenCommand, TokenError, TokenPreview, TokenRow, TokenStore};
use serde::{Deserialize, Serialize};
use totp_rs::{Algorithm, Builder};
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use crate::aead_envelope::{AEAD_SALT_LEN, AeadEnvelope, AeadEnvelopeKey, generate_aead_salt};

mod import;
pub use import::{scan_image, validate_scanned_uri};
#[cfg(test)]
mod tests;

const MAGIC: &[u8] = b"CBX-TOTP-1";
const LIMIT: usize = 512;
const MAX_FILE: u64 = 4 * 1024 * 1024;
const LIFETIME: Duration = Duration::from_secs(300);

#[derive(Serialize, Deserialize, Clone, Zeroize, ZeroizeOnDrop)]
struct Account {
    label: String,
    secret: Vec<u8>,
    algorithm: u8,
    digits: u8,
    period: u64,
    pinned: bool,
}

fn valid_label(label: &str) -> bool {
    !label.trim().is_empty() && label.len() <= 256 && !label.chars().any(char::is_control)
}

impl Account {
    fn validate(&self) -> Result<(), TokenError> {
        if !valid_label(&self.label) || !(10..=256).contains(&self.secret.len()) {
            return Err(TokenError::Invalid);
        }
        if !matches!(self.algorithm, 1..=3)
            || !matches!(self.digits, 6 | 8)
            || !(1..=3600).contains(&self.period)
        {
            return Err(TokenError::Unsupported);
        }
        Ok(())
    }

    fn same_token(&self, other: &Self) -> bool {
        self.secret == other.secret
            && self.algorithm == other.algorithm
            && self.digits == other.digits
            && self.period == other.period
    }

    fn row(&self, index: usize, now: u64) -> TokenRow {
        // Validated before entering the collection. Support older 80-bit provider keys too.
        let totp = Builder::new()
            .with_secret(self.secret.clone())
            .with_algorithm(match self.algorithm {
                2 => Algorithm::SHA256,
                3 => Algorithm::SHA512,
                _ => Algorithm::SHA1,
            })
            .with_digits(self.digits)
            .with_step_duration(self.period)
            .build_noncompliant();
        TokenRow {
            index,
            label: self.label.clone(),
            pinned: self.pinned,
            digits: Zeroizing::new(totp.generate(now).to_string()),
            period: self.period,
            seconds: self.period - now % self.period,
        }
    }
}

struct Session {
    key: Option<AeadEnvelopeKey>,
    device: bool,
    accounts: Vec<Account>,
    original: Vec<u8>,
    opened: Instant,
    wall: SystemTime,
    pending: import::Pending,
}

impl Session {
    fn live(&self) -> bool {
        self.device
            || (self.opened.elapsed() < LIFETIME
                && self.wall.elapsed().is_ok_and(|age| age < LIFETIME))
    }
}

pub struct LocalTokens {
    path: PathBuf,
    device_keys: Option<Arc<crate::OsSecretStore>>,
    initialized: bool,
    session: Option<Session>,
}

fn read_existing(path: &Path) -> Result<Option<Vec<u8>>, TokenError> {
    let meta = match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        other => other.map_err(|_| TokenError::Storage)?,
    };
    if !meta.is_file() || meta.len() > MAX_FILE {
        return Err(TokenError::Storage);
    }
    let mut data = Vec::new();
    std::fs::File::open(path)
        .and_then(|f| f.take(MAX_FILE + 1).read_to_end(&mut data))
        .map_err(|_| TokenError::Storage)?;
    if data.len() as u64 > MAX_FILE {
        return Err(TokenError::TooLarge);
    }
    Ok(Some(data))
}

fn seal(key: &AeadEnvelopeKey, salt: &[u8], accounts: &[Account]) -> Result<Vec<u8>, TokenError> {
    let plain = Zeroizing::new(serde_json::to_vec(accounts).map_err(|_| TokenError::Storage)?);
    let mut data = salt.to_vec();
    data.extend(
        AeadEnvelope::seal_framed(MAGIC, key, MAGIC, &plain).map_err(|_| TokenError::Storage)?,
    );
    if data.len() as u64 > MAX_FILE {
        return Err(TokenError::TooLarge);
    }
    Ok(data)
}

// Serialize compare-and-replace across resident and retiring panels in the single host.
static COMMIT: std::sync::Mutex<()> = std::sync::Mutex::new(());

impl LocalTokens {
    pub fn new(root: &Path) -> Self {
        Self {
            path: root.join("authenticator.enc"),
            device_keys: None,
            initialized: false,
            session: None,
        }
    }

    pub fn device(root: &Path, keys: Arc<crate::OsSecretStore>) -> Self {
        Self {
            path: root.join("authenticator.local.enc"),
            device_keys: Some(keys),
            initialized: false,
            session: None,
        }
    }

    fn open(&mut self, pass: Option<&[u8]>, create: bool) -> Result<(), TokenError> {
        self.session = None;
        let original = read_existing(&self.path)?;
        self.initialized = original.is_some();
        if pass.is_some() && create == self.initialized {
            return Err(TokenError::Changed);
        }
        // A fresh local list has no on-disk side effects until the first confirmed import.
        if !self.initialized && self.device_keys.is_some() {
            self.session = Some(Session {
                key: None,
                device: true,
                original: Vec::new(),
                accounts: Vec::new(),
                opened: Instant::now(),
                wall: SystemTime::now(),
                pending: import::Pending::default(),
            });
            return Ok(());
        }
        let mut original = original.unwrap_or_else(|| generate_aead_salt().to_vec());
        let salt = original.get(..AEAD_SALT_LEN).ok_or(TokenError::Storage)?;
        let key = match (&self.device_keys, pass) {
            (Some(keys), None) => keys
                .authenticator_key(salt, false)
                .map_err(|_| TokenError::Storage)?,
            (None, Some(pass)) => {
                AeadEnvelopeKey::derive_argon2id(pass, salt).map_err(|_| TokenError::Locked)?
            }
            _ => return Err(TokenError::Invalid),
        };
        let accounts: Vec<Account> = if create {
            original = seal(&key, salt, &[])?;
            let _guard = COMMIT.lock().map_err(|_| TokenError::Storage)?;
            if read_existing(&self.path)?.is_some() {
                return Err(TokenError::Changed);
            }
            cbx_config::write_bytes_atomic_owner_only(&self.path, &original)
                .map_err(|_| TokenError::Storage)?;
            self.initialized = true;
            Vec::new()
        } else {
            let plain = AeadEnvelope::open_framed(MAGIC, &key, MAGIC, &original[AEAD_SALT_LEN..])
                .map_err(|_| TokenError::Locked)?;
            serde_json::from_slice(&plain).map_err(|_| TokenError::Storage)?
        };
        if accounts.len() > LIMIT {
            return Err(TokenError::TooLarge);
        }
        for account in &accounts {
            account.validate()?;
        }
        self.session = Some(Session {
            key: Some(key),
            device: self.device_keys.is_some(),
            accounts,
            original,
            opened: Instant::now(),
            wall: SystemTime::now(),
            pending: import::Pending::default(),
        });
        Ok(())
    }
}

impl TokenStore for LocalTokens {
    fn execute(&mut self, action: TokenCommand) -> Result<(), TokenError> {
        match action {
            TokenCommand::Inspect if self.device_keys.is_some() => return self.open(None, false),
            TokenCommand::Create(_) | TokenCommand::Unlock(_) if self.device_keys.is_some() => {
                return Err(TokenError::Invalid);
            }
            TokenCommand::Inspect => {
                self.initialized = read_existing(&self.path)?.is_some();
                return Ok(());
            }
            TokenCommand::Create(pass) => return self.open(Some(pass.as_bytes()), true),
            TokenCommand::Unlock(pass) => return self.open(Some(pass.as_bytes()), false),
            _ => {}
        }
        let s = self
            .session
            .as_mut()
            .filter(|s| s.live())
            .ok_or(TokenError::Locked)?;
        let mut next = s.accounts.clone();
        match action {
            TokenCommand::Preview { label, input } => {
                return s.pending.parse(&input, &label, &s.accounts);
            }
            TokenCommand::Images(paths) => return s.pending.images(&paths, &s.accounts),
            TokenCommand::Confirm => {
                if !s.pending.ready() {
                    return Err(TokenError::Incomplete);
                }
                next.extend(s.pending.items.iter().cloned());
            }
            TokenCommand::Remove(i) if i < next.len() => {
                next.remove(i);
            }
            TokenCommand::Rename(i, name) if i < next.len() && valid_label(&name) => {
                next[i].label = name.trim().to_owned();
            }
            TokenCommand::Move(i, j)
                if i < next.len() && j < next.len() && next[i].pinned == next[j].pinned =>
            {
                next.swap(i, j);
            }
            TokenCommand::Pin(i) if i < next.len() => {
                let mut selected = next.remove(i);
                selected.pinned = !selected.pinned;
                let pos = if selected.pinned {
                    0
                } else {
                    next.partition_point(|a| a.pinned)
                };
                next.insert(pos, selected);
            }
            _ => return Err(TokenError::Invalid),
        }
        if next.len() > LIMIT {
            return Err(TokenError::TooLarge);
        }
        let _guard = COMMIT.lock().map_err(|_| TokenError::Storage)?;
        let expected = s.key.as_ref().map(|_| s.original.as_slice());
        if read_existing(&self.path)?.as_deref() != expected {
            return Err(TokenError::Changed);
        }
        let (key, encoded) = if let Some(key) = &s.key {
            (key.clone(), seal(key, &s.original[..AEAD_SALT_LEN], &next)?)
        } else {
            let salt = generate_aead_salt();
            let keys = self.device_keys.as_ref().ok_or(TokenError::Locked)?;
            let key = keys
                .authenticator_key(&salt, true)
                .map_err(|_| TokenError::Storage)?;
            let encoded = seal(&key, &salt, &next)?;
            (key, encoded)
        };
        if !s.live() {
            return Err(TokenError::Locked);
        }
        cbx_config::write_bytes_atomic_owner_only(&self.path, &encoded)
            .map_err(|_| TokenError::Storage)?;
        self.initialized = true;
        s.key = Some(key);
        s.original = encoded;
        s.accounts = next;
        s.pending = import::Pending::default();
        Ok(())
    }
    fn initialized(&self) -> bool {
        self.initialized
    }
    fn unlocked(&self) -> bool {
        self.session.as_ref().is_some_and(Session::live)
    }
    fn rows(&self, now: u64) -> Vec<TokenRow> {
        self.session
            .as_ref()
            .filter(|s| s.live())
            .map(|s| {
                s.accounts
                    .iter()
                    .enumerate()
                    .map(|(i, a)| a.row(i, now))
                    .collect()
            })
            .unwrap_or_default()
    }
    fn preview(&self) -> TokenPreview {
        self.session
            .as_ref()
            .filter(|s| s.live())
            .map(|s| s.pending.preview())
            .unwrap_or_default()
    }
    fn discard_preview(&mut self) {
        if let Some(s) = &mut self.session {
            s.pending = import::Pending::default();
        }
    }
}
