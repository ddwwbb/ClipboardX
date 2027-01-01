//! Session-local authenticator. Input fields and unlock capabilities never enter history queries.
use super::*;
use cbx_domain::authenticator::{TokenCommand, TokenError, TokenStore};
use gpui_kit::{PathPromptOptions, SharedString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

mod view;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
enum Page {
    #[default]
    Locked,
    List,
    Add,
    Review,
    Edit(usize),
    Delete(usize),
}

struct Inputs {
    first: Entity<InputState>,
    second: Entity<InputState>,
    _subscriptions: Vec<Subscription>,
}

#[derive(Default)]
pub(super) struct TokenPanel {
    store: Option<Box<dyn TokenStore>>,
    page: Page,
    fields: Option<Inputs>,
    copied_account: Option<usize>,
    copied_at: Option<Instant>,
    more: Option<usize>,
    finding: bool,
    busy: bool,
    initialized: bool,
    message: Option<&'static str>,
    message_number: i64,
    identity: Rc<()>,
    scanner: Option<Arc<AtomicBool>>,
    tick: Option<Task<()>>,
}

impl Drop for TokenPanel {
    fn drop(&mut self) {
        if let Some(cancel) = self.scanner.take() {
            cancel.store(true, Ordering::Release);
        }
    }
}

fn now() -> Option<u64> {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .map(|t| t.as_secs())
}

impl TokenPanel {
    pub(super) fn focused(&self, window: &Window, cx: &App) -> bool {
        self.fields.as_ref().is_some_and(|f| {
            [&f.first, &f.second]
                .iter()
                .any(|v| v.read(cx).focus_handle(cx).is_focused(window))
        })
    }
    pub(super) fn composing(&self, cx: &App) -> bool {
        self.fields
            .as_ref()
            .is_some_and(|f| f.first.read(cx).is_composing() || f.second.read(cx).is_composing())
    }
    pub(super) fn scanning(&self) -> bool {
        self.scanner.is_some()
    }
    fn change(&mut self, page: Page) {
        self.copied_account = None;
        self.more = None;
        self.finding = false;
        self.copied_at = None;
        self.page = page;
        self.fields = None;
        self.message = None;
    }

    fn error(&mut self, e: TokenError) {
        self.message = Some(match e {
            TokenError::Invalid => "tokens.invalid",
            TokenError::MigrationEncoding => "tokens.migration_encoding",
            TokenError::MigrationBatch => "tokens.migration_batch",
            TokenError::MigrationVersion(version) => {
                self.message_number = i64::from(version);
                "tokens.migration_version"
            }
            TokenError::MigrationLabel(index) => {
                self.message_number = index as i64;
                "tokens.migration_label"
            }
            TokenError::MigrationSecret(index) => {
                self.message_number = index as i64;
                "tokens.migration_secret"
            }
            TokenError::Unsupported => "tokens.unsupported",
            TokenError::Locked => "tokens.locked_error",
            TokenError::Storage => "tokens.storage",
            TokenError::TooLarge => "tokens.large",
            TokenError::Duplicate => "tokens.duplicate",
            TokenError::Incomplete => "tokens.incomplete",
            TokenError::NoQr => "tokens.no_qr",
            TokenError::Camera => "tokens.camera_error",
            TokenError::Changed => "tokens.changed",
        });
    }
}

impl HistoryPanel {
    pub(super) fn filter_policy(&self) -> ProductPolicy {
        self.product_policy.with_token_preference(
            self.ports
                .config()
                .snapshot_config()
                .portable
                .tokens_enabled,
        )
    }

    /// Retire the current session, including any delayed scanner or unlock callback.
    pub fn lock_tokens(&mut self, cx: &mut Context<'_, Self>) {
        if self.active_tab == FilterTab::Tokens {
            self.tokens = TokenPanel::default();
            cx.notify();
        }
    }

    pub(super) fn begin_tokens(&mut self, cx: &mut Context<'_, Self>) {
        self.tokens = TokenPanel::default();
        if !FilterTab::Tokens.is_enabled(self.filter_policy()) {
            self.switch_filter_tab(FilterTab::All, cx);
            return;
        }
        let Some(tools) = &self.ports.tokens else {
            self.tokens.error(TokenError::Storage);
            return;
        };
        self.tokens.store = Some(if self.passphrase_tokens_selected {
            (tools.store)()
        } else {
            (tools.device)()
        });
        self.run_token(TokenCommand::Inspect, cx);
    }

    fn watch_tokens(&mut self, cx: &mut Context<'_, Self>) {
        self.tokens.tick = Some(cx.spawn(async move |weak, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let live = weak
                    .update(cx, |this, cx| {
                        if this.active_tab != FilterTab::Tokens {
                            return false;
                        }
                        if !this.tokens.busy
                            && !this.tokens.store.as_ref().is_some_and(|s| s.unlocked())
                        {
                            this.begin_tokens(cx);
                            return false;
                        }
                        if this
                            .tokens
                            .copied_at
                            .is_some_and(|at| at.elapsed() >= Duration::from_millis(1400))
                        {
                            this.tokens.copied_at = None;
                            this.tokens.copied_account = None;
                            if this.tokens.message == Some("tokens.copied") {
                                this.tokens.message = None;
                            }
                        }
                        cx.notify();
                        true
                    })
                    .unwrap_or(false);
                if !live {
                    break;
                }
            }
        }));
    }

    fn run_token(&mut self, cmd: TokenCommand, cx: &mut Context<'_, Self>) {
        if self.active_tab != FilterTab::Tokens || self.tokens.busy || self.tokens.scanning() {
            return;
        }
        if !FilterTab::Tokens.is_enabled(self.filter_policy()) {
            self.switch_filter_tab(FilterTab::All, cx);
            return;
        }
        let Some(mut store) = self.tokens.store.take() else {
            return;
        };
        let next = match cmd {
            TokenCommand::Inspect if self.passphrase_tokens_selected => Page::Locked,
            TokenCommand::Preview { .. } | TokenCommand::Images(_) => Page::Review,
            _ => Page::List,
        };
        self.tokens.identity = Rc::new(());
        let identity = self.tokens.identity.clone();
        self.tokens.busy = true;
        self.tokens.message = None;
        self.tokens.fields = None;
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let (store, result) = cx
                .background_executor()
                .spawn(async move {
                    let result = store.execute(cmd);
                    (store, result)
                })
                .await;
            let _ = weak.update(cx, move |this, cx| {
                if this.active_tab != FilterTab::Tokens
                    || !Rc::ptr_eq(&identity, &this.tokens.identity)
                {
                    return;
                }
                let live = store.unlocked();
                this.tokens.busy = false;
                this.tokens.initialized = store.initialized();
                this.tokens.store = Some(store);
                match result {
                    Ok(()) => this.tokens.change(if live { next } else { Page::Locked }),
                    Err(error) => {
                        if !live || error == TokenError::Changed {
                            this.tokens.change(Page::Locked);
                            this.tokens.tick = None;
                            if this.passphrase_tokens_selected
                                && let Some(tools) = &this.ports.tokens
                            {
                                this.tokens.store = Some((tools.store)());
                            }
                        }
                        if live
                            && this.tokens.page == Page::Review
                            && error == TokenError::Duplicate
                            && this
                                .tokens
                                .store
                                .as_ref()
                                .is_some_and(|s| s.preview().remaining == 0)
                        {
                            this.tokens.change(Page::Add);
                        }
                        match (this.passphrase_tokens_selected, error) {
                            (false, TokenError::Changed) => {
                                this.tokens.message = Some("tokens.device_changed")
                            }
                            (false, TokenError::Locked | TokenError::Storage) => {
                                this.tokens.message = Some("tokens.device_error")
                            }
                            _ => this.tokens.error(error),
                        }
                    }
                }
                if live && this.tokens.tick.is_none() && this.tokens.page != Page::Locked {
                    this.watch_tokens(cx);
                }
                cx.notify();
            });
        })
        .detach();
    }

    fn submit_token(&mut self, cx: &mut Context<'_, Self>) {
        if self.tokens.composing(cx) {
            return;
        }
        let Some(fields) = &self.tokens.fields else {
            return;
        };
        let first = Zeroizing::new(fields.first.read(cx).value().to_string());
        let second = Zeroizing::new(fields.second.read(cx).value().to_string());
        let cmd = match self.tokens.page {
            Page::Locked if self.tokens.initialized => TokenCommand::Unlock(first),
            Page::Locked => {
                if first.chars().count() < 8 || first != second || first.trim().is_empty() {
                    self.tokens.message = Some("tokens.pass_rule");
                    cx.notify();
                    return;
                }
                TokenCommand::Create(first)
            }
            Page::Add => TokenCommand::Preview {
                label: first.to_string(),
                input: second,
            },
            Page::Edit(i) => TokenCommand::Rename(i, first.to_string()),
            Page::Review
                if self
                    .tokens
                    .store
                    .as_ref()
                    .is_some_and(|s| s.preview().remaining > 0) =>
            {
                TokenCommand::Preview {
                    label: String::new(),
                    input: second,
                }
            }
            Page::Review => TokenCommand::Confirm,
            _ => return,
        };
        self.run_token(cmd, cx);
    }

    fn prepare_token_fields(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) {
        if self.tokens.fields.is_some() || self.tokens.busy {
            return;
        }
        let page = self.tokens.page;
        let placeholder = match page {
            Page::Locked => "tokens.pass",
            Page::List => "tokens.find",
            Page::Add => "tokens.label",
            _ => "tokens.rename",
        };
        let first = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(page == Page::Locked)
                .placeholder(cbx_config::t!(placeholder).into_owned())
        });
        if let Page::Edit(i) = page
            && let Some(store) = &self.tokens.store
            && let Some(row) = store.rows(now().unwrap_or_default()).get(i)
        {
            first.update(cx, |input, cx| {
                input.set_value(row.label.clone(), window, cx)
            });
        }
        let second = cx.new(|cx| {
            InputState::new(window, cx).masked(true).placeholder(
                cbx_config::t!(if page == Page::Locked {
                    "tokens.repeat"
                } else {
                    "tokens.secret"
                })
                .into_owned(),
            )
        });
        let mut subscriptions = Vec::new();
        for field in [&first, &second] {
            subscriptions.push(cx.subscribe_in(field, window, |this, field, event, _, cx| {
                if matches!(event, InputEvent::PressEnter { .. }) && !field.read(cx).is_composing()
                {
                    this.submit_token(cx);
                }
                if this.tokens.page == Page::List {
                    this.tokens.copied_account = None;
                    this.tokens.more = None;
                    this.tokens.message = None;
                    cx.notify();
                }
            }));
        }
        self.tokens.fields = Some(Inputs {
            first,
            second,
            _subscriptions: subscriptions,
        });
    }

    fn pick_token_images(&mut self, cx: &mut Context<'_, Self>) {
        let guard = self.ports.shell().enter_modal_dialog();
        let id = self.tokens.identity.clone();
        let response = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(SharedString::from(
                cbx_config::t!("tokens.image").into_owned(),
            )),
        });
        cx.spawn(async move |weak, cx| {
            let _guard = guard;
            if let Ok(Ok(Some(paths))) = response.await {
                let _ = weak.update(cx, |this, cx| {
                    if Rc::ptr_eq(&id, &this.tokens.identity)
                        && matches!(this.tokens.page, Page::Add | Page::Review)
                    {
                        this.run_token(TokenCommand::Images(paths), cx);
                    }
                });
            }
        })
        .detach();
    }

    fn scan_token(&mut self, cx: &mut Context<'_, Self>) {
        let Some(tools) = &self.ports.tokens else {
            return;
        };
        let Ok(scanner) = (tools.scanner)() else {
            self.tokens.error(TokenError::Camera);
            cx.notify();
            return;
        };
        let guard = self.ports.shell().enter_modal_dialog();
        let cancel = Arc::new(AtomicBool::new(false));
        self.tokens.scanner = Some(Arc::clone(&cancel));
        self.tokens.message = None;
        self.tokens.fields = None;
        let desktop = self.ports.desktop();
        cx.notify();
        cx.spawn(async move |weak, cx| {
            let _guard = guard;
            let stop = Arc::clone(&cancel);
            let result = cx
                .background_executor()
                .spawn(async move {
                    if stop.load(Ordering::Acquire) {
                        return Err(TokenError::Camera);
                    }
                    desktop
                        .open_external_url(&scanner.url())
                        .map_err(|_| TokenError::Camera)?;
                    scanner.scan(&stop)
                })
                .await;
            let _ = weak.update(cx, |this, cx| {
                if !this
                    .tokens
                    .scanner
                    .as_ref()
                    .is_some_and(|t| Arc::ptr_eq(t, &cancel))
                {
                    return;
                }
                this.tokens.scanner = None;
                match result {
                    Ok(input) => this.run_token(
                        TokenCommand::Preview {
                            label: String::new(),
                            input,
                        },
                        cx,
                    ),
                    Err(error) => this.tokens.error(error),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn escape_tokens(&mut self, cx: &mut Context<'_, Self>) -> bool {
        if let Some(stop) = self.tokens.scanner.take() {
            stop.store(true, Ordering::Release);
        } else if self.tokens.more.take().is_some() {
            self.tokens.copied_account = None;
        } else if self.tokens.finding {
            self.tokens.change(Page::List);
        } else if self.tokens.busy
            || self.tokens.page == Page::Locked
            || (self.tokens.page == Page::List && !self.passphrase_tokens_selected)
        {
            self.switch_filter_tab(FilterTab::All, cx);
        } else if self.tokens.page == Page::List {
            self.begin_tokens(cx);
        } else {
            if let Some(store) = &mut self.tokens.store {
                store.discard_preview();
            }
            self.tokens.change(Page::List);
        }
        cx.notify();
        true
    }

    fn copy_token(&mut self, i: usize, paste: bool, cx: &mut Context<'_, Self>) {
        let Some(store) = &self.tokens.store else {
            return;
        };
        let Some(now) = now() else {
            return;
        };
        let rows = store.rows(now);
        let Some(row) = rows.get(i) else {
            self.begin_tokens(cx);
            return;
        };
        if self
            .ports
            .paste()
            .write_token_code(&row.digits, now + row.seconds, paste)
            .is_err()
        {
            self.tokens.message = Some("tokens.copy_error");
        } else if paste {
            self.tokens = Default::default();
            (self.on_request)(PanelRequest::AfterPaste);
        } else {
            self.tokens.copied_account = Some(i);
            self.tokens.copied_at = Some(Instant::now());
            self.tokens.message = Some("tokens.copied");
        }
        cx.notify();
    }
}

#[cfg(test)]
mod tests;
