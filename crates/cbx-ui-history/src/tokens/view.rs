//! Token forms share the filter track but never bind the history search input.
use super::*;
use cbx_ui_primitives::{
    AppIcon, KitIcon, app_icon, build_compact_tooltip, input_shield, kit_icon, mono_font_family,
};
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
    More(usize),
    Search,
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
        if !FilterTab::Tokens.is_enabled(self.filter_policy()) {
            self.switch_filter_tab(FilterTab::All, cx);
            return;
        }
        let previous = self.tokens.more.take();
        self.tokens.copied_account = None;
        self.tokens.message = None;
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
            Action::More(i) => self.tokens.more = (previous != Some(i)).then_some(i),
            Action::Search if self.tokens.finding => self.tokens.change(Page::List),
            Action::Search => self.tokens.finding = true,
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
        let scale = chrome.ui_scale;
        let button = |id: &'static str, index: usize, text: String, action: Action| {
            let identity = guard.clone();
            let primary = matches!(action, Action::Submit | Action::Add | Action::Scan);
            let danger = matches!(action, Action::Remove(_) | Action::Delete(_));
            let icon = match action {
                Action::Search if self.tokens.finding => Some(KitIcon::Close),
                Action::Search => Some(KitIcon::Search),
                Action::More(i) if self.tokens.more == Some(i) => Some(KitIcon::Close),
                Action::More(_) => Some(KitIcon::Ellipsis),
                Action::Add => Some(KitIcon::Plus),
                Action::Protected if page == Page::List => Some(KitIcon::KeyRound),
                Action::Lock => Some(KitIcon::KeyRound),
                Action::Paste(_) => Some(KitIcon::CornerDownLeft),
                Action::Pin(_) => Some(KitIcon::Pin),
                Action::Edit(_) => Some(KitIcon::Pencil),
                Action::Move(i, j) => Some(if i > j {
                    KitIcon::ArrowUp
                } else {
                    KitIcon::ArrowDown
                }),
                _ => None,
            };
            let base = div()
                .id((id, index))
                .debug_selector(move || format!("{id}-{index}"))
                .cursor_pointer()
                .flex_shrink_0()
                .rounded(px(7.))
                .hover(|s| s.bg(p.bg_hover))
                .on_click(
                    cx.listener(move |this, _: &gpui_kit::ClickEvent, window, cx| {
                        if this.tokens.page == page && Rc::ptr_eq(&identity, &this.tokens.identity)
                        {
                            this.token_action(action, cx);
                            if matches!(action, Action::Search) {
                                if let Some(f) = &this.tokens.fields {
                                    focus_text_input(&f.first, None, window, cx);
                                } else {
                                    this.focus_panel_host(window, cx);
                                }
                            }
                        }
                    }),
                );
            if let Some(icon) = icon {
                let palette = p.clone();
                base.flex()
                    .items_center()
                    .justify_center()
                    .size(px(spx(scale, 28.)))
                    .when(primary, |el| el.bg(p.accent_blue_soft))
                    .tooltip(move |_, cx| {
                        build_compact_tooltip(text.clone(), None, scale, palette.clone(), cx)
                    })
                    .child(kit_icon(
                        icon,
                        spx(scale, 16.),
                        if primary {
                            p.accent_blue_ink
                        } else {
                            p.text_secondary
                        },
                    ))
                    .into_any_element()
            } else {
                base.px(px(10.))
                    .py(px(6.))
                    .bg(if primary {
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
                    .child(text)
                    .into_any_element()
            }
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
        if page == Page::List {
            body = body.p(px(0.)).gap(px(0.)).bg(p.bg_window).overflow_hidden();
        }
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
                let mut header = div()
                    .flex()
                    .w_full()
                    .flex_shrink_0()
                    .items_center()
                    .gap(px(5.))
                    .pb(px(6.));
                if self.tokens.finding {
                    header = header.child(div().flex_1().min_w_0().child(field(
                        "token-find",
                        &fields.first,
                        p,
                    )));
                } else {
                    let palette = p.clone();
                    let title = div()
                        .id("token-heading")
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .when(!self.passphrase_tokens_selected, |el| {
                            el.debug_selector(|| "token-device-notice".into()).tooltip(
                                move |_, cx| {
                                    build_compact_tooltip(
                                        caption("tokens.device_notice"),
                                        None,
                                        scale,
                                        palette.clone(),
                                        cx,
                                    )
                                },
                            )
                        })
                        .child(app_icon(
                            if self.passphrase_tokens_selected {
                                AppIcon::Lock
                            } else {
                                AppIcon::Key
                            },
                            spx(scale, 16.),
                            p.accent_blue_ink,
                        ))
                        .child(
                            div()
                                .truncate()
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_size(px(spx(scale, 15.)))
                                .child(caption("tokens.title")),
                        )
                        .child(div().flex_shrink_0().text_color(p.text_muted).child(
                            if rows.len() == 1 {
                                caption("tokens.single")
                            } else {
                                cbx_config::t!("tokens.count", count = rows.len()).into_owned()
                            },
                        ));
                    header = header.child(title);
                }
                if !rows.is_empty() {
                    header = header.child(button(
                        "token-search",
                        0,
                        caption(if self.tokens.finding {
                            "tokens.cancel"
                        } else {
                            "tokens.find"
                        }),
                        Action::Search,
                    ));
                }
                header = header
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
                    .child(button("token-add", 0, caption("tokens.add"), Action::Add));
                body = body.child(header);
                if rows.is_empty() {
                    return body.child(hint(caption("tokens.empty"))).into_any_element();
                }
                let mut list = div()
                    .id("token-list")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .rounded(px(9.))
                    .bg(p.bg_surface);
                let mut shown = 0;
                for row in &rows {
                    if !row.label.to_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    let i = row.index;
                    let expanded = self.tokens.more == Some(i);
                    let copied = self.tokens.copied_account == Some(i)
                        && self.tokens.message == Some("tokens.copied");
                    let mut line = div()
                        .id(("token-row", i))
                        .debug_selector(move || format!("token-row-{i}"))
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .w_full()
                        .pl(px(10.))
                        .pr(px(3.))
                        .h(px(spx(scale, 39.).max(spx(scale, 26.) * chrome.font_scale)))
                        .border_b_1()
                        .border_color(p.divider_subtle)
                        .when(expanded, |el| el.bg(p.bg_recessed))
                        .when(copied, |el| el.bg(p.accent_blue_soft))
                        .hover(|el| el.bg(p.bg_hover));
                    let identity = guard.clone();
                    let name = div()
                        .debug_selector(move || format!("token-account-{i}"))
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(spx(scale, 13.) * chrome.font_scale))
                        .child(row.label.clone());
                    let mut target = div()
                        .id(("token-target", i))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .cursor_pointer()
                        .on_click(
                            cx.listener(move |this, event: &gpui_kit::ClickEvent, _, cx| {
                                if this.tokens.page != Page::List
                                    || !Rc::ptr_eq(&identity, &this.tokens.identity)
                                {
                                    return;
                                }
                                this.tokens.more = None;
                                let previous = this.tokens.copied_account.take();
                                let paste = event.click_count() == 2 && previous == Some(i);
                                this.copy_token(i, paste, cx);
                            }),
                        )
                        .when(row.pinned, |el| {
                            el.child(kit_icon(KitIcon::Pin, spx(scale, 12.), p.accent_blue_ink))
                        })
                        .child(name);
                    if expanded {
                        line = line
                            .child(target)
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
                                    line =
                                        line.child(button(id, i, caption(key), Action::Move(i, j)));
                                }
                            }
                        }
                    } else {
                        if copied {
                            target = target.child(
                                div()
                                    .debug_selector(|| "tokens.copied".into())
                                    .child(kit_icon(
                                        KitIcon::Check,
                                        spx(scale, 15.),
                                        p.accent_green_ink,
                                    )),
                            );
                        }
                        let code = div()
                            .debug_selector(move || format!("token-code-{i}"))
                            .flex_shrink_0()
                            .font_family(mono_font_family())
                            .text_size(px(spx(scale, 16.) * chrome.font_scale))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(if copied {
                                p.accent_green_ink
                            } else {
                                p.text_primary
                            })
                            .child(row.digits.to_string());
                        let remaining = div()
                            .debug_selector(move || format!("token-seconds-{i}"))
                            .flex_shrink_0()
                            .w(px(spx(scale, if row.seconds >= 100 { 46. } else { 30. })))
                            .text_right()
                            .text_size(px(spx(scale, 12.)))
                            .text_color(if row.seconds <= 5 {
                                p.accent_amber_ink
                            } else {
                                p.text_muted
                            })
                            .child(
                                cbx_config::t!("tokens.seconds", count = row.seconds).into_owned(),
                            );
                        line = line.child(target.child(code).child(remaining));
                    }
                    list = list.child(line.child(button(
                        "token-more",
                        i,
                        caption(if expanded {
                            "tokens.cancel"
                        } else {
                            "tokens.more"
                        }),
                        Action::More(i),
                    )));
                }
                body = body.child(if shown == 0 {
                    hint(caption("tokens.no_match")).into_any_element()
                } else {
                    list.into_any_element()
                });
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
            .when(self.tokens.page != Page::List, |root| {
                root.child(
                    div()
                        .text_size(px(spx(chrome.ui_scale, 17.)))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(caption("tokens.title")),
                )
                .when(!self.passphrase_tokens_selected, |el| {
                    el.child(
                        div()
                            .debug_selector(|| "token-device-notice".into())
                            .flex_shrink_0()
                            .text_color(p.text_secondary)
                            .child(caption("tokens.device_notice")),
                    )
                })
            })
            .child(content)
            .into_any_element()
    }
}
