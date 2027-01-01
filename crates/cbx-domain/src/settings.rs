//! Persistent application configuration schema, retention policies, and proportional UI scaling.

use serde::{Deserialize, Serialize};

use crate::{
    AppPasteRule, LayoutSpec, MouseTriggerButton, OsKind, PlatformCapabilities,
    QuickPasteHotkeyPrefix, ThemeId, ThemeMode,
};

/// Supported UI locales.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
pub enum Locale {
    #[default]
    #[serde(rename = "zh-CN")]
    ZhCn,
    #[serde(rename = "en-US")]
    EnUs,
}

impl Locale {
    pub const fn code(self) -> &'static str {
        match self {
            Self::ZhCn => "zh-CN",
            Self::EnUs => "en-US",
        }
    }
}

/// Global hotkey activation mode (Toggle / Hold-to-Peek / Smart Hybrid).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum HotkeyTriggerMode {
    #[default]
    SmartHybrid,
    HoldToPeek,
    Toggle,
}

/// Default action when pressing Enter on a selected item.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum PasteActionMode {
    #[default]
    AutoPaste,
    CopyOnly,
}

/// Discrete acoustic feedback cues emitted on clipboard capture or paste dispatch when opted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SoundCue {
    CopyCaptured,
    PasteDispatched,
}

/// Compile-time product capability policy distinguishing the full edition from Lite.
///
/// Lite turns off floating edge capsule docking, built-in password vault UI/navigation, screen
/// color picker entry points, the Color tab, and in-app updater UI / checks / downloads while keeping
/// all 24 workspace crates, stored user data (`vault.db`, WebDAV credentials), color text
/// recognition (`SmartSubtype::Color`), `RememberLast` window geometry, and startup recovery.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductPolicy {
    pub(crate) history_tabs: &'static [crate::FilterTab],
    pub floating_capsule_enabled: bool,
    pub password_vault_enabled: bool,
    pub screen_color_picker_enabled: bool,
    pub in_app_updater_enabled: bool,
}

impl ProductPolicy {
    pub const FULL: Self = Self {
        history_tabs: crate::FilterTab::ALL_FULL,
        floating_capsule_enabled: true,
        password_vault_enabled: true,
        screen_color_picker_enabled: true,
        in_app_updater_enabled: true,
    };

    pub const LITE: Self = Self {
        history_tabs: crate::FilterTab::ALL_LITE,
        floating_capsule_enabled: false,
        password_vault_enabled: false,
        screen_color_picker_enabled: false,
        in_app_updater_enabled: false,
    };

    /// A preference may hide the trailing authenticator, never add a product capability.
    pub fn with_token_preference(mut self, enabled: bool) -> Self {
        if !enabled && let [history @ .., crate::FilterTab::Tokens] = self.history_tabs {
            self.history_tabs = history;
        }
        self
    }

    /// Active product policy for this ClipboardX Lite build.
    pub const ACTIVE: Self = Self::LITE;
}

/// Behavior when the floating panel loses focus to another desktop window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowBlurBehavior {
    #[default]
    DockRightCapsule,
    AutoHide,
}

/// Positioning strategy when the main floating panel is invoked via hotkey or tray.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum WindowPopupPosition {
    AutoEdge,
    ScreenCenter,
    #[default]
    FollowCursor,
    FollowCaret,
    RememberLast,
}

impl WindowPopupPosition {
    pub const ALL: &'static [Self] = &[
        Self::AutoEdge,
        Self::ScreenCenter,
        Self::FollowCursor,
        Self::FollowCaret,
        Self::RememberLast,
    ];

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::AutoEdge => "settings.general.popup_pos_edge",
            Self::ScreenCenter => "settings.general.popup_pos_center",
            Self::FollowCursor => "settings.general.popup_pos_cursor",
            Self::FollowCaret => "settings.general.popup_pos_caret",
            Self::RememberLast => "settings.general.popup_pos_remember",
        }
    }

    pub const fn desc_i18n_key(self) -> &'static str {
        match self {
            Self::AutoEdge => "settings.general.popup_pos_edge_sub",
            Self::ScreenCenter => "settings.general.popup_pos_center_sub",
            Self::FollowCursor => "settings.general.popup_pos_cursor_sub",
            Self::FollowCaret => "settings.general.popup_pos_caret_sub",
            Self::RememberLast => "settings.general.popup_pos_remember_sub",
        }
    }
}

/// Gesture that expands the docked `38x58` mini-capsule into the full floating panel.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum CapsuleExpandTrigger {
    #[default]
    Hover,
    Click,
}

/// Unlock policy for the separate encrypted account vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum VaultUnlockPolicy {
    TrustedDeviceNoPrompt,
    #[default]
    PromptWithTimeout,
    OncePerSession,
}

/// Outcome of authorizing and persisting an explicit vault policy change.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VaultPolicyChangeOutcome {
    Applied {
        dataset_epoch: crate::render_snapshot::DatasetEpoch,
        vault_epoch: crate::render_snapshot::VaultEpoch,
    },
    CredentialUnavailable,
    Superseded,
}

/// Authoritative reason explaining why the account vault is currently locked.
///
/// Governs whether passive UI refreshes or notifications may trigger a silent trusted-device
/// unlock attempt without explicit user authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
#[repr(u8)]
pub enum VaultLockReason {
    /// Fresh session startup prior to any explicit lock action.
    #[default]
    InitialEntry = 0,
    /// User explicitly locked the vault from account detail, settings, or a shortcut.
    ManualUserLock = 1,
    /// Idle timeout expired under `PromptWithTimeout`.
    IdleTimeout = 2,
    /// System sleep or OS screen lock triggered a protective vault lock.
    SystemSleep = 3,
    /// Active storage dataset was switched or reloaded.
    DatasetSwitched = 4,
    /// Vault database was reset.
    VaultReset = 5,
}

impl VaultLockReason {
    /// Encodes the lock reason as a compact discriminant for atomic storage.
    pub const fn to_u8(self) -> u8 {
        self as u8
    }

    /// Decodes a stored atomic discriminant, failing closed to [`Self::ManualUserLock`] on
    /// unknown values.
    pub const fn from_u8(raw: u8) -> Self {
        match raw {
            0 => Self::InitialEntry,
            1 => Self::ManualUserLock,
            2 => Self::IdleTimeout,
            3 => Self::SystemSleep,
            4 => Self::DatasetSwitched,
            5 => Self::VaultReset,
            _ => Self::ManualUserLock,
        }
    }

    /// Returns `true` only when passive background/UI refreshes may attempt silent trusted-device
    /// unlock without an explicit user gesture.
    pub const fn allows_auto_trusted_unlock(self) -> bool {
        matches!(self, Self::InitialEntry | Self::DatasetSwitched)
    }
}

/// Distinguishes silent refresh-driven trusted unlock probes from explicit user authorization.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VaultTrustedUnlockOrigin {
    /// Triggered passively by UI refresh, tab switch, or background history updates.
    AutoRefresh,
    /// Triggered explicitly by a direct user gesture (unlock button or policy transition).
    ExplicitUser,
}

/// Authoritative origin of a vault authentication or passphrase attachment request captured at
/// UI acceptance time.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum VaultAuthOrigin {
    /// Passive background/UI refresh trusted-device unlock probe.
    AutoTrustedRefresh,
    /// Explicit user-initiated trusted-device unlock or policy transition.
    ExplicitTrusted,
    /// Explicit user passphrase unlock or fresh vault initialization.
    ExplicitPassphrase,
    /// Explicit user passphrase attachment on an already-unlocked trusted vault.
    AttachPassphrase,
}

impl VaultAuthOrigin {
    /// Maps trusted-unlock origins to [`VaultTrustedUnlockOrigin`], returning `None` for
    /// passphrase operations.
    pub const fn trusted_origin(self) -> Option<VaultTrustedUnlockOrigin> {
        match self {
            Self::AutoTrustedRefresh => Some(VaultTrustedUnlockOrigin::AutoRefresh),
            Self::ExplicitTrusted => Some(VaultTrustedUnlockOrigin::ExplicitUser),
            Self::ExplicitPassphrase | Self::AttachPassphrase => None,
        }
    }
}

/// Immutable authorization ticket minted by the authoritative session state at the exact moment
/// a user gesture or passive refresh is accepted.
///
/// The same ticket travels unchanged across UI, background worker, host service, and engine
/// queue boundaries so a background thread can never mint a fresher ticket to override an
/// intervening lock, reset, or dataset switch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct VaultAuthTicket {
    pub origin: VaultAuthOrigin,
    pub accepted_lock_gen: u64,
    pub accepted_dataset_epoch: crate::render_snapshot::DatasetEpoch,
    pub accepted_vault_epoch: crate::render_snapshot::VaultEpoch,
}

/// Release channel for background auto-update checks.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum UpdateChannel {
    #[default]
    Stable,
    Beta,
}

/// Preferred offline OCR recognition language strategy.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum OcrLanguageStrategy {
    #[default]
    MixedZhEn,
    ZhHans,
    EnUs,
    Auto,
}

impl OcrLanguageStrategy {
    pub const ALL: &'static [Self] = &[Self::MixedZhEn, Self::ZhHans, Self::EnUs, Self::Auto];

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::MixedZhEn => "settings.ocr.lang_mixed",
            Self::ZhHans => "settings.ocr.lang_zh",
            Self::EnUs => "settings.ocr.lang_en",
            Self::Auto => "settings.ocr.lang_auto",
        }
    }

    /// Maps the user-selected language strategy into a canonical provider language hint string.
    pub const fn ocr_lang_hint(self) -> Option<&'static str> {
        match self {
            Self::MixedZhEn => Some("zh,en"),
            Self::ZhHans => Some("zh-Hans"),
            Self::EnUs => Some("en-US"),
            Self::Auto => None,
        }
    }
}

/// List row visual density mode across slim and dual-pane views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, Default)]
#[serde(rename_all = "snake_case")]
pub enum ListItemStyle {
    DefaultTwoLine,
    #[default]
    ClassicBadgeTwoLine,
    CompactSingleLine,
}

impl ListItemStyle {
    pub const ALL: &'static [Self] = &[
        Self::ClassicBadgeTwoLine,
        Self::DefaultTwoLine,
        Self::CompactSingleLine,
    ];

    pub const fn is_compact_single_line(self) -> bool {
        matches!(self, Self::CompactSingleLine)
    }

    pub const fn shows_leading_type_badge(self) -> bool {
        matches!(self, Self::ClassicBadgeTwoLine)
    }

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::DefaultTwoLine => "settings.appearance.row_style_two_line",
            Self::ClassicBadgeTwoLine => "settings.appearance.row_style_classic_badge",
            Self::CompactSingleLine => "settings.appearance.row_style_compact_single",
        }
    }
}

/// Nine-page borderless settings center navigation sections organized into three semantic groups.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SettingsTab {
    #[default]
    GeneralPaste,
    WindowSticker,
    Hotkeys,
    AppearanceTheme,
    AccountVault,
    PrivacyFilter,
    StorageBackup,
    OcrPlugins,
    AboutUpdates,
}

impl SettingsTab {
    pub const GROUP_EXPERIENCE: &'static [Self] = &[
        Self::GeneralPaste,
        Self::WindowSticker,
        Self::Hotkeys,
        Self::AppearanceTheme,
    ];
    pub const GROUP_SECURITY: &'static [Self] = &[Self::AccountVault, Self::PrivacyFilter];
    pub const GROUP_SYSTEM: &'static [Self] =
        &[Self::StorageBackup, Self::OcrPlugins, Self::AboutUpdates];

    pub const GROUPS: &'static [&'static [Self]] = &[
        Self::GROUP_EXPERIENCE,
        Self::GROUP_SECURITY,
        Self::GROUP_SYSTEM,
    ];

    pub const ALL: &'static [Self] = &[
        Self::GeneralPaste,
        Self::WindowSticker,
        Self::Hotkeys,
        Self::AppearanceTheme,
        Self::AccountVault,
        Self::PrivacyFilter,
        Self::StorageBackup,
        Self::OcrPlugins,
        Self::AboutUpdates,
    ];

    pub const fn i18n_key(self) -> &'static str {
        match self {
            Self::GeneralPaste => "settings.nav.general_paste",
            Self::WindowSticker => "settings.nav.window_sticker",
            Self::Hotkeys => "settings.nav.hotkeys",
            Self::AppearanceTheme => "settings.nav.appearance",
            Self::AccountVault => "settings.nav.account_vault",
            Self::PrivacyFilter => "settings.nav.privacy_filter",
            Self::StorageBackup => "settings.nav.storage_backup",
            Self::OcrPlugins => "settings.nav.ocr_plugins",
            Self::AboutUpdates => "settings.nav.about_updates",
        }
    }

    pub const fn subtitle_i18n_key(self) -> &'static str {
        match self {
            Self::GeneralPaste => "settings.nav.general_paste_sub",
            Self::WindowSticker => "settings.nav.window_sticker_sub",
            Self::Hotkeys => "settings.nav.hotkeys_sub",
            Self::AppearanceTheme => "settings.nav.appearance_sub",
            Self::AccountVault => "settings.nav.account_vault_sub",
            Self::PrivacyFilter => "settings.nav.privacy_filter_sub",
            Self::StorageBackup => "settings.nav.storage_backup_sub",
            Self::OcrPlugins => "settings.nav.ocr_plugins_sub",
            Self::AboutUpdates => "settings.nav.about_updates_sub",
        }
    }

    /// Returns `true` when this settings page is exposed under `policy`.
    pub const fn is_enabled(self, policy: ProductPolicy) -> bool {
        !matches!(self, Self::AccountVault) || policy.password_vault_enabled
    }

    /// Falls back to [`Self::GeneralPaste`] when this settings page is disabled under `policy`.
    pub const fn normalize_for_policy(self, policy: ProductPolicy) -> Self {
        if self.is_enabled(policy) {
            self
        } else {
            Self::GeneralPaste
        }
    }

    /// Returns the localized nav/page title key adjusted for `policy`.
    pub const fn i18n_key_for_policy(self, policy: ProductPolicy) -> &'static str {
        if matches!(self, Self::AboutUpdates) && !policy.in_app_updater_enabled {
            "settings.nav.about"
        } else {
            self.i18n_key()
        }
    }

    /// Returns the localized page subtitle key adjusted for `policy`.
    pub const fn subtitle_i18n_key_for_policy(self, policy: ProductPolicy) -> &'static str {
        if matches!(self, Self::AboutUpdates) && !policy.in_app_updater_enabled {
            "settings.nav.about_sub"
        } else if matches!(self, Self::WindowSticker) && !policy.floating_capsule_enabled {
            "settings.nav.window_sticker_sub_lite"
        } else {
            self.subtitle_i18n_key()
        }
    }
}

/// Retention and size bounds for clipboard history pruning.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct RetentionPolicy {
    pub max_days: u32,
    pub max_items: u32,
    pub max_item_bytes: u64,
    /// Optional per-kind day limit applied exclusively to image items (`None` follows `max_days`;
    /// `Some(0)` keeps images indefinitely by age).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_max_days: Option<u32>,
    /// Optional per-kind item-count cap applied exclusively to image items (`None` follows
    /// `max_items`; `Some(0)` keeps unlimited image items).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub image_max_items: Option<u32>,
}

impl RetentionPolicy {
    /// Recommended default day limit when separate image retention is enabled.
    pub const DEFAULT_IMAGE_MAX_DAYS: u32 = 30;
    /// Recommended default item-count cap when separate image retention is enabled.
    pub const DEFAULT_IMAGE_MAX_ITEMS: u32 = 500;

    /// Returns `true` when at least one image-specific retention override is configured.
    pub const fn has_separate_image_policy(&self) -> bool {
        self.image_max_days.is_some() || self.image_max_items.is_some()
    }

    /// Any bounded count requires burst pruning, even when ordinary history is unlimited.
    pub const fn has_item_limit(&self) -> bool {
        self.max_items > 0 || self.effective_image_max_items() > 0
    }

    /// Effective day limit for image items, falling back to the global `max_days`.
    pub const fn effective_image_max_days(&self) -> u32 {
        match self.image_max_days {
            Some(days) => days,
            None => self.max_days,
        }
    }

    /// Effective item-count cap for image items, falling back to the global `max_items`.
    pub const fn effective_image_max_items(&self) -> u32 {
        match self.image_max_items {
            Some(items) => items,
            None => self.max_items,
        }
    }

    /// Enables separate image retention with default bounds for any unset override field.
    pub fn enable_separate_image_policy(&mut self) {
        if self.image_max_days.is_none() {
            self.image_max_days = Some(Self::DEFAULT_IMAGE_MAX_DAYS);
        }
        if self.image_max_items.is_none() {
            self.image_max_items = Some(Self::DEFAULT_IMAGE_MAX_ITEMS);
        }
    }

    /// Disables separate image retention so all content kinds share global `max_days` and
    /// `max_items`.
    pub fn disable_separate_image_policy(&mut self) {
        self.image_max_days = None;
        self.image_max_items = None;
    }
}

impl Default for RetentionPolicy {
    fn default() -> Self {
        Self {
            max_days: 30,
            max_items: 2000,
            max_item_bytes: 20 * 1024 * 1024,
            image_max_days: None,
            image_max_items: None,
        }
    }
}

fn default_true() -> bool {
    true
}

fn default_ui_scale_percent() -> u16 {
    AppConfig::UI_SCALE_DEFAULT
}

fn default_pin_opacity_percent() -> u8 {
    100
}

fn default_capsule_collapse_delay_ms() -> u64 {
    0
}

fn default_queue_paste_hotkey() -> String {
    "Ctrl+Shift+G".to_owned()
}

fn default_mouse_hold_threshold_ms() -> u64 {
    320
}

fn default_vault_timeout_minutes() -> u32 {
    10
}

fn default_hold_threshold_ms() -> u64 {
    AppConfig::DEFAULT_HOLD_THRESHOLD_MS
}

fn default_toggle_hotkey() -> String {
    "Ctrl+`".to_owned()
}

fn default_compact_hotkey() -> String {
    "Ctrl+\\".to_owned()
}

fn default_pause_hotkey() -> String {
    "Ctrl+Alt+P".to_owned()
}

fn default_dark_theme() -> ThemeId {
    ThemeId::ZedOneDark
}

fn default_light_theme() -> ThemeId {
    ThemeId::MinimalLight
}

/// Automatic background E2EE WebDAV synchronization cadence preset balancing cross-device
/// latency against battery usage and WebDAV provider rate limits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WebDavSyncCadence {
    /// Zero background timer: syncs only on explicit manual clicks or panel summon (when enabled).
    #[serde(alias = "balanced")]
    OnDemand,
    /// Smart low-power default: 5s PushOnly after copy, 5s summon pull cooldown, 10m 1-RTT fallback pull.
    #[default]
    PowerSaver,
    /// Realtime collaboration: 2s PushOnly after copy, 3s summon pull cooldown, 30s 1-RTT fallback pull.
    Realtime,
}

impl WebDavSyncCadence {
    pub const ALL: &'static [Self] = &[Self::OnDemand, Self::PowerSaver, Self::Realtime];

    /// Delay after a local clipboard mutation before executing a lightweight `PushOnly` upload.
    /// Returns `None` in [`Self::OnDemand`] mode so no background push timer is armed.
    pub const fn mutation_debounce_secs(self) -> Option<u64> {
        match self {
            Self::OnDemand => None,
            Self::PowerSaver => Some(5),
            Self::Realtime => Some(2),
        }
    }

    /// Periodic background 1-RTT pull interval when no local mutation occurred.
    /// Returns `None` in [`Self::OnDemand`] mode so the background worker sleeps with zero wakeups.
    pub const fn periodic_interval_secs(self) -> Option<u64> {
        match self {
            Self::OnDemand => None,
            Self::PowerSaver => Some(10 * 60),
            Self::Realtime => Some(30),
        }
    }

    /// Backoff delay after a failed background sync attempt (unless server supplies `Retry-After`).
    pub const fn retry_delay_secs(self) -> u64 {
        match self {
            Self::OnDemand => 60,
            Self::PowerSaver => 3 * 60,
            Self::Realtime => 30,
        }
    }

    /// Minimum cooldown between panel-summon triggered background pulls.
    pub const fn summon_pull_cooldown_secs(self) -> u64 {
        match self {
            Self::OnDemand => 5,
            Self::PowerSaver => 5,
            Self::Realtime => 3,
        }
    }

    /// Initial startup delay before the first background pull check, or `None` in [`Self::OnDemand`].
    pub const fn initial_delay_secs(self) -> Option<u64> {
        match self {
            Self::OnDemand => None,
            Self::PowerSaver => Some(15),
            Self::Realtime => Some(5),
        }
    }
}

fn default_webdav_remote_dir() -> String {
    "ClipboardX-Sync".to_owned()
}

/// Graphics preference scoped to this machine and applied at application startup.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RenderPreference {
    #[default]
    Auto,
    Cpu,
    Gpu,
}

/// Machine-local settings that are never exported into portable `.cbx` archives and never
/// overwritten by imported archives (local executable hooks, vault unlock policy, OCR plugin
/// selection, update channel state, and remote WebDAV sync endpoints).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct LocalMachineConfig {
    pub render_preference: RenderPreference,
    pub external_editor_command: String,
    pub launch_at_startup: bool,
    /// True only after this installation added Explorer's V entry.
    pub win_v_managed: bool,
    pub vault_unlock_policy: VaultUnlockPolicy,
    #[serde(default = "default_vault_timeout_minutes")]
    pub vault_timeout_minutes: u32,
    pub active_ocr_plugin: Option<String>,
    #[serde(default = "default_true")]
    pub background_auto_update: bool,
    pub update_channel: UpdateChannel,
    pub ignored_update_version: Option<String>,
    pub webdav_sync_enabled: bool,
    pub webdav_sync_cadence: WebDavSyncCadence,
    #[serde(default = "default_true")]
    pub webdav_pull_on_summon: bool,
    pub webdav_endpoint_url: String,
    pub webdav_username: String,
    #[serde(default = "default_webdav_remote_dir")]
    pub webdav_remote_dir: String,
    pub sync_device_name: String,
}

impl Default for LocalMachineConfig {
    fn default() -> Self {
        Self {
            render_preference: RenderPreference::Auto,
            external_editor_command: String::new(),
            launch_at_startup: false,
            win_v_managed: false,
            vault_unlock_policy: VaultUnlockPolicy::PromptWithTimeout,
            vault_timeout_minutes: default_vault_timeout_minutes(),
            active_ocr_plugin: None,
            background_auto_update: true,
            update_channel: UpdateChannel::Stable,
            ignored_update_version: None,
            webdav_sync_enabled: false,
            webdav_sync_cadence: WebDavSyncCadence::PowerSaver,
            webdav_pull_on_summon: true,
            webdav_endpoint_url: String::new(),
            webdav_username: String::new(),
            webdav_remote_dir: default_webdav_remote_dir(),
            sync_device_name: String::new(),
        }
    }
}

/// User-selected capsule anchor in physical work-area coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SavedCapsuleAnchor {
    Left(i32),
    Right(i32),
    Top(i32),
    Free,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedCapsule {
    pub anchor: SavedCapsuleAnchor,
    pub work: (i32, i32, i32, i32),
    pub origin: (i32, i32),
}

/// Transient per-machine window coordinates, resized dimensions, and compact-mode state
/// persisted independently in `window-state.toml` so dragging or resizing never rewrites
/// `config.toml` or leaks into portable `.cbx` archives.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct WindowGeometryState {
    pub remembered_window_origin: Option<(i32, i32)>,
    pub remembered_capsule_origin: Option<(i32, i32)>,
    pub capsule_anchor: Option<SavedCapsuleAnchor>,
    pub capsule_work_area: Option<(i32, i32, i32, i32)>,
    pub remembered_window_height: Option<f32>,
    pub remembered_slim_width: Option<f32>,
    pub remembered_dual_width: Option<f32>,
    pub hover_image_zoom_steps: i32,
    pub hover_text_zoom_steps: i32,
    pub is_compact_mode: bool,
}

impl WindowGeometryState {
    /// Returns `true` when every remembered coordinate, dimension, and compact toggle is at its
    /// fresh-install default.
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    /// Normalizes invalid or obsolete pre-drawer dual-pane widths and clamps remembered hover
    /// preview zoom steps without overriding valid custom values.
    pub fn normalize_legacy_fields(&mut self) {
        if let Some(w) = self.remembered_dual_width
            && (!w.is_finite() || (w - 700.0).abs() <= 0.5)
        {
            self.remembered_dual_width = None;
        }
        self.hover_image_zoom_steps =
            AppConfig::clamp_hover_zoom_steps(self.hover_image_zoom_steps);
        self.hover_text_zoom_steps = AppConfig::clamp_hover_zoom_steps(self.hover_text_zoom_steps);
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayIconStyle {
    #[default]
    Native,
    #[serde(alias = "official")]
    Color,
    Theme,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TrayFeedback {
    #[default]
    Light,
    Bounce,
    Off,
}

/// Cross-machine portable user preferences safely bundled inside `.cbx` archives.
///
/// Table-serialized fields (`retention` and `app_paste_rules`) are placed at the end of the struct
/// so flat TOML serialization always emits all scalar keys before any `[table]` headers.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct PortablePreferences {
    pub locale: Locale,
    #[serde(default = "default_toggle_hotkey")]
    pub toggle_hotkey: String,
    #[serde(default = "default_compact_hotkey")]
    pub compact_hotkey: String,
    #[serde(default = "default_pause_hotkey")]
    pub pause_hotkey: String,
    #[serde(default = "default_queue_paste_hotkey")]
    pub queue_paste_hotkey: String,
    #[serde(default)]
    pub quick_paste_hotkey_prefix: QuickPasteHotkeyPrefix,
    pub hotkey_trigger_mode: HotkeyTriggerMode,
    #[serde(default = "default_hold_threshold_ms")]
    pub hold_threshold_ms: u64,
    pub mouse_trigger_button: MouseTriggerButton,
    #[serde(default = "default_mouse_hold_threshold_ms")]
    pub mouse_hold_threshold_ms: u64,
    pub paste_mode: PasteActionMode,
    pub paste_plain_text_by_default: bool,
    pub sound_on_copy: bool,
    pub sound_on_paste: bool,
    #[serde(default = "default_true")]
    pub dual_channel_image_paste: bool,
    #[serde(default = "default_true")]
    pub show_tray_icon: bool,
    pub tray_icon_style: TrayIconStyle,
    pub tray_feedback: TrayFeedback,
    #[serde(default = "default_true")]
    pub hide_capsule_in_fullscreen: bool,
    #[serde(default = "default_true")]
    pub move_to_top_on_use: bool,
    pub blur_behavior: WindowBlurBehavior,
    pub popup_position: WindowPopupPosition,
    #[serde(default = "default_true")]
    pub follow_cursor_monitor: bool,
    #[serde(default = "default_true")]
    pub pin_double_click_close: bool,
    #[serde(default = "default_true")]
    pub pin_hide_panel_after_pin: bool,
    #[serde(default = "default_pin_opacity_percent")]
    pub pin_default_opacity_percent: u8,
    pub capsule_expand_trigger: CapsuleExpandTrigger,
    #[serde(default = "default_capsule_collapse_delay_ms")]
    pub capsule_collapse_delay_ms: u64,
    #[serde(default = "default_true")]
    pub auto_edge_snap: bool,
    #[serde(default = "default_true")]
    pub remember_compact_mode: bool,
    #[serde(default = "default_true")]
    pub smooth_collapse_animation: bool,
    #[serde(default = "default_true")]
    pub hide_favorites_in_all: bool,
    pub theme_mode: ThemeMode,
    #[serde(default = "default_dark_theme")]
    pub dark_theme: ThemeId,
    #[serde(default = "default_light_theme")]
    pub light_theme: ThemeId,
    pub custom_surface_hex: Option<String>,
    pub custom_accent_hex: Option<String>,
    pub list_item_style: ListItemStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub font_scale_percent: Option<u16>,
    #[serde(default = "default_ui_scale_percent")]
    pub ui_scale_percent: u16,
    pub window_vibrancy: bool,
    #[serde(default = "default_true")]
    pub ignore_confidential_clipboard: bool,
    pub hide_from_screen_capture: bool,
    #[serde(default = "default_true")]
    pub filter_sensitive_secrets: bool,
    #[serde(default = "default_true")]
    pub ignore_private_browsing: bool,
    pub ignored_window_titles: Vec<String>,
    pub ignore_regex_rules: Vec<String>,
    #[serde(default = "default_true")]
    pub restore_clipboard_after_autofill: bool,
    pub auto_expire_otp_seconds: u32,
    #[serde(default = "default_true")]
    pub mask_sensitive_preview: bool,
    #[serde(default = "default_true")]
    pub capture_file_manager_files: bool,
    pub app_blacklist: Vec<String>,
    #[serde(default = "default_true")]
    pub auto_ocr_native: bool,
    #[serde(default = "default_true")]
    pub ocr_enabled: bool,
    #[serde(default = "default_true")]
    pub tokens_enabled: bool,
    #[serde(default = "default_true")]
    pub dual_click_previews: bool,
    pub ocr_language_strategy: OcrLanguageStrategy,
    pub retention: RetentionPolicy,
    pub app_paste_rules: Vec<AppPasteRule>,
}

impl Default for PortablePreferences {
    fn default() -> Self {
        Self::default_for_os(OsKind::Windows)
    }
}

impl PortablePreferences {
    /// Returns the default portable preferences tailored to `os`.
    pub fn default_for_os(os: OsKind) -> Self {
        let toggle_hotkey = if os.is_macos() {
            "Control+`".to_owned()
        } else {
            default_toggle_hotkey()
        };
        let queue_paste_hotkey = if os.is_macos() {
            "Cmd+Shift+G".to_owned()
        } else {
            default_queue_paste_hotkey()
        };

        Self {
            locale: Locale::ZhCn,
            toggle_hotkey,
            compact_hotkey: default_compact_hotkey(),
            pause_hotkey: default_pause_hotkey(),
            queue_paste_hotkey,
            quick_paste_hotkey_prefix: QuickPasteHotkeyPrefix::Disabled,
            hotkey_trigger_mode: HotkeyTriggerMode::SmartHybrid,
            hold_threshold_ms: AppConfig::DEFAULT_HOLD_THRESHOLD_MS,
            mouse_trigger_button: MouseTriggerButton::Disabled,
            mouse_hold_threshold_ms: default_mouse_hold_threshold_ms(),
            paste_mode: PasteActionMode::AutoPaste,
            paste_plain_text_by_default: false,
            sound_on_copy: false,
            sound_on_paste: false,
            dual_channel_image_paste: true,
            show_tray_icon: true,
            tray_icon_style: TrayIconStyle::default(),
            tray_feedback: TrayFeedback::default(),
            hide_capsule_in_fullscreen: true,
            move_to_top_on_use: true,
            blur_behavior: if ProductPolicy::ACTIVE.floating_capsule_enabled {
                WindowBlurBehavior::DockRightCapsule
            } else {
                WindowBlurBehavior::AutoHide
            },
            popup_position: WindowPopupPosition::default(),
            follow_cursor_monitor: true,
            pin_double_click_close: true,
            pin_hide_panel_after_pin: true,
            pin_default_opacity_percent: 100,
            capsule_expand_trigger: CapsuleExpandTrigger::Hover,
            capsule_collapse_delay_ms: default_capsule_collapse_delay_ms(),
            auto_edge_snap: true,
            remember_compact_mode: true,
            smooth_collapse_animation: true,
            hide_favorites_in_all: true,
            theme_mode: ThemeMode::System,
            dark_theme: ThemeId::ZedOneDark,
            light_theme: ThemeId::MinimalLight,
            custom_surface_hex: None,
            custom_accent_hex: None,
            list_item_style: ListItemStyle::default(),
            font_scale_percent: None,
            ui_scale_percent: AppConfig::UI_SCALE_DEFAULT,
            window_vibrancy: true,
            ignore_confidential_clipboard: true,
            hide_from_screen_capture: false,
            filter_sensitive_secrets: true,
            ignore_private_browsing: true,
            ignored_window_titles: Vec::new(),
            ignore_regex_rules: Vec::new(),
            restore_clipboard_after_autofill: true,
            auto_expire_otp_seconds: 0,
            mask_sensitive_preview: true,
            capture_file_manager_files: true,
            app_blacklist: Vec::new(),
            auto_ocr_native: true,
            ocr_enabled: true,
            tokens_enabled: true,
            dual_click_previews: true,
            ocr_language_strategy: OcrLanguageStrategy::MixedZhEn,
            retention: RetentionPolicy::default(),
            app_paste_rules: Vec::new(),
        }
    }

    /// Normalizes obsolete default thresholds loaded from legacy config files without overriding
    /// custom user settings.
    pub fn normalize_legacy_fields(&mut self) {
        if self.capsule_collapse_delay_ms == 300 {
            self.capsule_collapse_delay_ms = 0;
        }
        if self.hold_threshold_ms == AppConfig::LEGACY_HOLD_THRESHOLD_MS {
            self.hold_threshold_ms = AppConfig::DEFAULT_HOLD_THRESHOLD_MS;
        }
    }
}

/// Composite application configuration partitioned into machine-local settings, portable user
/// preferences, and transient window geometry state.
///
/// Uses flat serde layout for backward-compatible reading of existing `config.toml` files while
/// omitting `window` from `config.toml` serialization (persisted separately in `window-state.toml`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    #[serde(flatten)]
    pub local: LocalMachineConfig,
    #[serde(flatten)]
    pub portable: PortablePreferences,
    #[serde(flatten, skip_serializing)]
    pub window: WindowGeometryState,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self::default_for_os(OsKind::Windows)
    }
}

impl AppConfig {
    pub const UI_SCALE_MIN: u16 = 90;
    pub const UI_SCALE_DEFAULT: u16 = 100;
    pub const UI_SCALE_MAX: u16 = 150;
    pub const UI_SCALE_STEP: u16 = 5;
    pub const CAPSULE_COLLAPSE_DELAY_PRESETS_MS: &'static [u64] = &[0, 650, 1000, 2000];
    pub const PIN_OPACITY_PRESETS: &'static [u8] = &[70, 85, 95, 100];
    pub const OTP_EXPIRE_PRESETS_SECS: &'static [u32] = &[0, 60, 180, 300];
    pub const WINDOW_HEIGHT_MIN: f32 = 340.0;
    pub const WINDOW_HEIGHT_MAX: f32 = 1400.0;
    pub const SLIM_WIDTH_MIN: f32 = LayoutSpec::WINDOW_SLIM_MIN_WIDTH;
    pub const SLIM_WIDTH_MAX: f32 = 640.0;
    pub const DUAL_WIDTH_MIN: f32 = LayoutSpec::WINDOW_DUAL_MIN_WIDTH;
    pub const DUAL_WIDTH_MAX: f32 = 1280.0;
    pub const HOVER_ZOOM_STEP_MIN: i32 = -2;
    pub const HOVER_ZOOM_STEP_MAX: i32 = 5;
    pub const DEFAULT_HOLD_THRESHOLD_MS: u64 = 500;
    pub const MAX_CAPTURED_FILE_LIST_ENTRIES: usize = 256;
    const LEGACY_HOLD_THRESHOLD_MS: u64 = 260;

    /// Returns the default configuration tailored to `os` without `target_os` conditional compilation.
    pub fn default_for_os(os: OsKind) -> Self {
        Self {
            local: LocalMachineConfig::default(),
            portable: PortablePreferences::default_for_os(os),
            window: WindowGeometryState::default(),
        }
    }

    /// Curated password-manager preset names available via the manual preset button in Settings.
    pub fn preset_password_manager_blacklist() -> Vec<String> {
        [
            "1Password",
            "Bitwarden",
            "KeePassXC",
            "KeePass",
            "Enpass",
            "Keychain Access",
            "Passwords",
            "LastPass",
            "Proton Pass",
            "Dashlane",
            "NordPass",
        ]
        .into_iter()
        .map(str::to_owned)
        .collect()
    }

    /// Returns the default configuration matching the detected [`PlatformCapabilities`].
    pub fn default_for_capabilities(caps: &PlatformCapabilities) -> Self {
        let mut cfg = Self::default_for_os(caps.os_kind());
        if caps.primary_modifier_is_command {
            cfg.portable.queue_paste_hotkey = "Cmd+Shift+G".to_owned();
        }
        cfg
    }

    /// Resolves the effective focus-loss behavior for `caps` under an explicit [`ProductPolicy`],
    /// degrading `DockRightCapsule` to `AutoHide` whenever floating capsule docking is disabled by
    /// product policy or unsupported by the desktop session without mutating
    /// `self.portable.blur_behavior`.
    pub const fn effective_blur_behavior_with_policy(
        &self,
        caps: &PlatformCapabilities,
        policy: ProductPolicy,
    ) -> WindowBlurBehavior {
        if policy.floating_capsule_enabled && caps.edge_capsule_docking {
            self.portable.blur_behavior
        } else {
            WindowBlurBehavior::AutoHide
        }
    }

    /// Resolves the effective focus-loss behavior for `caps` under [`ProductPolicy::ACTIVE`],
    /// degrading `DockRightCapsule` to `AutoHide` without mutating `self.portable.blur_behavior`.
    pub const fn effective_blur_behavior(&self, caps: &PlatformCapabilities) -> WindowBlurBehavior {
        self.effective_blur_behavior_with_policy(caps, ProductPolicy::ACTIVE)
    }

    /// Normalizes legacy configuration fields loaded from disk without overriding custom values.
    pub fn normalize_legacy_fields(&mut self) {
        self.portable.normalize_legacy_fields();
        self.window.normalize_legacy_fields();
    }
}

mod geometry;

#[cfg(test)]
mod tests;
