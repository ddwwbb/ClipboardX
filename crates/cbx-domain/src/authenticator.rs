//! A local authenticator session owns the secrets. Only labels and short-lived codes reach views.
use std::path::PathBuf;
use zeroize::Zeroizing;

#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum TokenError {
    Locked,
    Invalid,
    MigrationEncoding,
    MigrationVersion(i32),
    MigrationBatch,
    MigrationLabel(usize),
    MigrationSecret(usize),
    Unsupported,
    TooLarge,
    Storage,
    Duplicate,
    Incomplete,
    NoQr,
    Camera,
    Changed,
}

pub type SecretInput = Zeroizing<String>;

pub enum TokenCommand {
    Inspect,
    Create(SecretInput),
    Unlock(SecretInput),
    Preview { label: String, input: SecretInput },
    Images(Vec<PathBuf>),
    Confirm,
    Rename(usize, String),
    Remove(usize),
    Move(usize, usize),
    Pin(usize),
}

#[derive(Default)]
pub struct TokenPreview {
    pub labels: Vec<String>,
    pub duplicates: usize,
    pub remaining: usize,
}

pub struct TokenRow {
    pub index: usize,
    pub label: String,
    pub digits: SecretInput,
    pub seconds: u64,
    pub period: u64,
    pub pinned: bool,
}

pub trait TokenScanner: Send {
    fn url(&self) -> String;
    fn scan(
        self: Box<Self>,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<SecretInput, TokenError>;
}

pub trait TokenStore: Send {
    /// Performs all key derivation, file operations and image decoding off the UI thread.
    fn execute(&mut self, action: TokenCommand) -> Result<(), TokenError>;
    fn initialized(&self) -> bool;
    fn unlocked(&self) -> bool;
    fn rows(&self, now: u64) -> Vec<TokenRow>;
    fn preview(&self) -> TokenPreview;
    fn discard_preview(&mut self);
}
