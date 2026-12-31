//! Token forms share the filter track but never bind the history search input.
use super::*;
use cbx_ui_primitives::{input_shield, mono_font_family};
use gpui_kit::component::progress::ProgressCircle;
use gpui_kit::{AnyElement, FontWeight, component::input::Input};

fn caption(key: &str) -> String {
    cbx_config::i18n::translate_in_locale(cbx_config::i18n::current_locale(), key).into_owned()
}

fn field(id: &'static str, input: &Entity<InputState>, palette: &ThemePalette) -> AnyElement {
    div()
        .debug_selector(move || id.to_owned())
        .w_full()
        .flex_shrink_0()
        .bg(palette.bg_recessed)
        .rounded(px(9.))
        .px(px(10.))
        .py(px(5.))
        .child(input_shield(
            id,
            Input::new(input)
                .appearance(false)
                .bordered(false)
                .focus_bordered(false)
                .text_size(px(14.))
                .into_any_element(),
        ))
        .into_any_element()
}

#[derive(Clone, Copy)]
enum Action {
    Lock,
    Device,
    Protected,
    Back,
    Add,
    Scan,
    Images,
    Submit,
    Account(usize),
    Copy(usize),
    Paste(usize),
    Edit(usize),
    Delete(usize),
    Remove(usize),
    Move(usize, usize),
    Pin(usize),
}

impl HistoryPanel {
    fn token_action(&mut self, action: Action, cx: &mut Context<'_, Self>) {
        if self.active_tab != FilterTab::Tokens || self.tokens.busy {
            return;
        }
        match action {
            Action::Lock => self.begin_tokens(cx),
            Action::Device | Action::Protected => {
                self.passphrase_tokens_selected = matches!(action, Action::Protected);
                self.begin_tokens(cx);
            }
            Action::Back => {
                self.escape_tokens(cx);
            }
            Action::Add => self.tokens.change(Page::Add),
            Action::Scan => self.scan_token(cx),
            Action::Images => self.pick_token_images(cx),
            Action::Submit => self.submit_token(cx),
            Action::Account(i) | Action::Copy(i) => self.copy_token(i, false, cx),
            Action::Paste(i) => self.copy_token(i, true, cx),
            Action::Edit(i) => self.tokens.change(Page::Edit(i)),
            Action::Delete(i) => self.tokens.change(Page::Delete(i)),
            Action::Remove(i) => self.run_token(TokenCommand::Remove(i), cx),
            Action::Move(i, j) => self.run_token(TokenCommand::Move(i, j), cx),
            Action::Pin(i) => self.run_token(TokenCommand::Pin(i), cx),
        }
        cx.notify();
    }

    fn render_token_content(
        &self,
        chrome: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let p = chrome.palette;
        let page = self.tokens.page;
        let guard = self.tokens.identity.clone();
        let button = |id: &'static str, index: usize, text: String, action: Action| {
            let identity = guard.clone();
            let primary = matches!(action, Action::Submit | Action::Add | Action::Scan);
            let danger = matches!(action, Action::Remove(_) | Action::Delete(_));
            div()
                .id((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .when(id == "token-account", |el| el.truncate().w_full())
                .cursor_pointer()
                .flex_shrink_0()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(8.))
                .bg(if id == "token-account" {
                    p.bg_subcard
                } else if primary {
                    p.accent_blue_soft
                } else {
                    p.bg_control_secondary
                })
                .text_color(if danger {
                    p.accent_amber_ink
                } else if primary {
                    p.accent_blue_ink
                } else {
                    p.text_primary
                })
                .hover(|s| s.bg(p.bg_hover))
                .child(text)
                .on_click(
                    cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                        if this.tokens.page == page && Rc::ptr_eq(&identity, &this.tokens.identity)
                        {
                            let previous = this.tokens.copied_account.take();
                            if let Action::Account(i) = action {
                                let paste = event.click_count() == 2 && previous == Some(i);
                                this.copy_token(i, paste, cx);
                                if !paste && this.tokens.message == Some("tokens.copied") {
                                    this.tokens.copied_account = Some(i);
                                }
                            } else {
                                this.token_action(action, cx);
                            }
                        }
                    }),
                )
                .into_any_element()
        };
        let bar = || {
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(7.))
                .w_full()
                .flex_shrink_0()
        };
        let hint = |text: String| div().text_color(p.text_secondary).child(text);
        let mut body = div()
            .id("token-contents")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(11.))
            .p(px(14.))
            .rounded(px(14.))
            .bg(p.bg_surface);
        if self.tokens.busy {
            return body.child(caption("tokens.busy")).into_any_element();
        }
        if self.tokens.scanning() {
            return body
                .child(hint(caption("tokens.scanning")))
                .child(bar().child(button(
                    "token-stop",
                    0,
                    caption("tokens.cancel"),
                    Action::Back,
                )))
                .into_any_element();
        }
        if let Some(key) = self.tokens.message.filter(|k| *k != "tokens.copied") {
            body = body.child(
                div()
                    .debug_selector(move || key.to_owned())
                    .text_color(p.accent_blue_ink)
                    .child(cbx_config::t!(key, number = self.tokens.message_number).into_owned()),
            );
        }
        let Some(fields) = &self.tokens.fields else {
            return body.into_any_element();
        };
        let submit = |key| button("token-submit", 0, caption(key), Action::Submit);
        let back = || button("token-back", 0, caption("tokens.cancel"), Action::Back);
        let methods = || {
            bar()
                .child(button(
                    "token-camera",
                    0,
                    caption("tokens.camera"),
                    Action::Scan,
                ))
                .child(button(
                    "token-image",
                    0,
                    caption("tokens.image"),
                    Action::Images,
                ))
        };
        let Some(store) = &self.tokens.store else {
            return body.into_any_element();
        };
        match page {
            Page::Locked if !self.passphrase_tokens_selected => {
                body = body.child(
                    bar()
                        .child(button(
                            "token-reload",
                            0,
                            caption("tokens.reload"),
                            Action::Device,
                        ))
                        .child(button(
                            "token-protected",
                            0,
                            caption("tokens.protected"),
                            Action::Protected,
                        )),
                );
            }
            Page::Locked => {
                let exists = self.tokens.initialized;
                body = body
                    .child(hint(caption(if exists {
                        "tokens.unlock_hint"
                    } else {
                        "tokens.create_hint"
                    })))
                    .child(field("token-pass", &fields.first, p))
                    .when(!exists, |b| {
                        b.child(field("token-repeat", &fields.second, p))
                    })
                    .child(
                        bar()
                            .child(submit(if exists {
                                "tokens.unlock"
                            } else {
                                "tokens.create"
                            }))
                            .child(button(
                                "token-device",
                                0,
                                caption("tokens.device"),
                                Action::Device,
                            )),
                    );
            }
            Page::Add => {
                body = body
                    .child(methods())
                    .child(hint(caption("tokens.import_hint")))
                    .child(field("token-label", &fields.first, p))
                    .child(field("token-secret", &fields.second, p))
                    .child(bar().child(submit("tokens.preview")).child(back()));
            }
            Page::Review => {
                let preview = store.preview();
                body = body.child(hint(
                    cbx_config::t!(
                        "tokens.review",
                        count = preview.labels.len(),
                        duplicates = preview.duplicates
                    )
                    .into_owned(),
                ));
                if preview.remaining > 0 {
                    body = body
                        .child(
                            cbx_config::t!("tokens.remaining", count = preview.remaining)
                                .into_owned(),
                        )
                        .child(methods())
                        .child(field("token-secret", &fields.second, p))
                        .child(bar().child(submit("tokens.next")).child(back()));
                } else {
                    body = body.child(bar().child(submit("tokens.confirm")).child(back()));
                }
                for label in preview.labels {
                    body = body.child(div().flex_shrink_0().truncate().child(label));
                }
            }
            Page::Edit(i) => {
                body = body
                    .child(field("token-rename", &fields.first, p))
                    .child(bar().child(submit("tokens.save")).child(back()))
                    .child(bar().child(button(
                        "token-delete",
                        i,
                        caption("tokens.delete"),
                        Action::Delete(i),
                    )));
            }
            Page::Delete(i) => {
                if let Some(row) = store.rows(now().unwrap_or_default()).get(i) {
                    body = body
                        .child(row.label.clone())
                        .child(hint(caption("tokens.delete_hint")))
                        .child(
                            bar()
                                .child(button(
                                    "token-remove",
                                    i,
                                    caption("tokens.remove"),
                                    Action::Remove(i),
                                ))
                                .child(back()),
                        );
                }
            }
            Page::List => {
                let Some(time) = now() else {
                    return body.child(caption("tokens.clock")).into_any_element();
                };
                let rows = store.rows(time);
                let filter = fields.first.read(cx).value().trim().to_lowercase();
                body = body.child(
                    bar()
                        .justify_between()
                        .child(if self.passphrase_tokens_selected {
                            button("token-lock", 0, caption("tokens.lock"), Action::Lock)
                        } else {
                            button(
                                "token-protected",
                                0,
                                caption("tokens.protected"),
                                Action::Protected,
                            )
                        })
                        .when(self.tokens.message == Some("tokens.copied"), |el| {
                            el.child(
                                div()
                                    .debug_selector(|| "tokens.copied".into())
                                    .text_color(p.accent_green_ink)
                                    .child(caption("tokens.copied")),
                            )
                        })
                        .child(button("token-add", 0, caption("tokens.add"), Action::Add)),
                );
                if rows.is_empty() {
                    body = body.child(hint(caption("tokens.empty")));
                } else {
                    body = body.child(field("token-find", &fields.first, p));
                }
                let mut shown = 0;
                for row in &rows {
                    if !row.label.to_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    let i = row.index;
                    let mut controls = bar()
                        .child(button(
                            "token-copy",
                            i,
                            caption("tokens.copy"),
                            Action::Copy(i),
                        ))
                        .child(button(
                            "token-paste",
                            i,
                            caption("tokens.paste"),
                            Action::Paste(i),
                        ))
                        .child(button(
                            "token-pin",
                            i,
                            caption(if row.pinned {
                                "tokens.unpin"
                            } else {
                                "tokens.pin"
                            }),
                            Action::Pin(i),
                        ))
                        .child(button(
                            "token-edit",
                            i,
                            caption("tokens.edit"),
                            Action::Edit(i),
                        ));
                    if filter.is_empty() {
                        for (j, id, key) in [
                            (i.checked_sub(1), "token-up", "tokens.up"),
                            (Some(i + 1), "token-down", "tokens.down"),
                        ] {
                            if let Some(j) = j
                                && rows.get(j).is_some_and(|other| row.pinned == other.pinned)
                            {
                                controls =
                                    controls.child(button(id, i, caption(key), Action::Move(i, j)));
                            }
                        }
                    }
                    let code = div()
                        .font_family(mono_font_family())
                        .text_size(px(spx(chrome.ui_scale, 23.) * chrome.font_scale))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(button(
                            "token-code",
                            i,
                            row.digits.to_string(),
                            Action::Account(i),
                        ));
                    let ring_color = if row.seconds <= 5 {
                        p.accent_amber
                    } else {
                        p.accent_blue
                    };
                    let remaining = div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(
                            ProgressCircle::new(("token-countdown", i))
                                .color(ring_color)
                                .value(100. * row.seconds as f32 / row.period as f32),
                        )
                        .text_color(if row.seconds <= 5 {
                            p.accent_amber_ink
                        } else {
                            p.accent_blue_ink
                        })
                        .child(cbx_config::t!("tokens.seconds", count = row.seconds).into_owned());
                    body = body.child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .flex_col()
                            .gap(px(9.))
                            .p(px(12.))
                            .rounded(px(11.))
                            .bg(p.bg_subcard)
                            .child(div().truncate().font_weight(FontWeight::SEMIBOLD).child(
                                button("token-account", i, row.label.clone(), Action::Account(i)),
                            ))
                            .child(bar().justify_between().child(code).child(remaining))
                            .child(controls),
                    );
                }
                if shown == 0 && !rows.is_empty() {
                    body = body.child(hint(caption("tokens.no_match")));
                }
            }
        }
        body.into_any_element()
    }

    pub(crate) fn render_tokens(
        &mut self,
        chrome: &PanelChromeCtx<'_>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        if self.tokens.store.is_none() && !self.tokens.busy && self.tokens.message.is_none() {
            self.begin_tokens(cx);
        }
        if !self.tokens.scanning() {
            self.prepare_token_fields(window, cx);
        }
        let p = chrome.palette;
        let content = self.render_token_content(chrome, cx);
        div()
            .id("token-root")
            .track_focus(&self.focus_handle)
            .when(!self.is_subform_focused(window, cx), |el| {
                el.key_context(actions::HISTORY_PANEL_KEY_CONTEXT)
            })
            .on_action(cx.listener(Self::handle_cycle_next_filter_tab))
            .on_action(cx.listener(Self::handle_cycle_prev_filter_tab))
            .capture_key_down(
                cx.listener(|this, ev: &gpui_kit::KeyDownEvent, window, cx| {
                    if ev.keystroke.key == "escape" && !this.tokens.composing(cx) {
                        this.handle_escape_cascade(window, cx);
                        cx.stop_propagation();
                    }
                }),
            )
            .size_full()
            .flex()
            .flex_col()
            .gap(px(10.))
            .p(px(12.))
            .overflow_hidden()
            .rounded(px(cbx_domain::LayoutSpec::WINDOW_RADIUS))
            .bg(p.bg_window)
            .font_family(ui_font_family())
            .text_size(px(spx(chrome.ui_scale, 13.)))
            .text_color(p.text_primary)
            .child(self.render_filter_strip(chrome, cx))
            .child(
                div()
                    .text_size(px(spx(chrome.ui_scale, 17.)))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(caption("tokens.title")),
            )
            .when(!self.passphrase_tokens_selected, |root| {
                root.child(
                    div()
                        .debug_selector(|| "token-device-notice".into())
                        .flex_shrink_0()
                        .text_color(p.accent_amber_ink)
                        .child(caption("tokens.device_notice")),
                )
            })
            .child(content)
            .into_any_element()
    }
}
