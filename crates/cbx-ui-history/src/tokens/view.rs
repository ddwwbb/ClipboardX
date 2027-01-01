//! Token management view sharing the History panel shell, pill command top bar,
//! filter strip position, frosted card surface, row geometry, and footer rhythm.
//! Never binds the history search input.

#[path = "chrome.rs"]
mod chrome;
#[path = "split.rs"]
mod split;
use cbx_domain::authenticator::TokenRow;

use self::chrome::{
    Action, TokenButtonCtx, caption, card_heading, frosted_token_card, neutral_hairline,
    token_field,
};
use super::*;
use cbx_domain::{DsType, LayoutSpec};
use cbx_ui_primitives::{KitIcon, inter_font_family, kit_icon, mono_font_family};
use gpui_kit::{AnyElement, FontWeight};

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
            Action::Reload => self.begin_tokens(cx),
            Action::Back => {
                self.escape_tokens(cx);
            }
            Action::Add | Action::QuickAdd => self.tokens.change(Page::Add),
            Action::Scan => self.scan_token(cx),
            Action::Images => self.pick_token_images(cx),
            Action::Submit => self.submit_token(cx),
            Action::More(i) => self.tokens.more = (previous != Some(i)).then_some(i),
            Action::Search if self.tokens.finding => {
                self.tokens.finding = false;
                self.tokens.fields = None;
            }
            Action::Search => self.tokens.finding = true,
            Action::Select(i) => self.tokens.selected_account = Some(i),
            Action::Copy(i) => self.copy_token(i, false, cx),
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
        chrome_ctx: &PanelChromeCtx<'_>,
        btn_ctx: &TokenButtonCtx<'_>,
        list_rows: Option<&[TokenRow]>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let p = chrome_ctx.palette;
        let page = self.tokens.page;
        let guard = self.tokens.identity.clone();
        let scale = chrome_ctx.ui_scale;
        let bar = || {
            div()
                .flex()
                .items_center()
                .flex_wrap()
                .gap(px(spx(scale, 7.0)))
                .w_full()
                .flex_shrink_0()
        };
        let hint = |text: String| {
            div()
                .text_size(px(spx(scale, DsType::SUB_PX)))
                .line_height(px(spx(scale, DsType::SUB_LH)))
                .text_color(p.text_secondary)
                .child(text)
        };
        let notice_banner = self
            .tokens
            .message
            .filter(|k| *k != "tokens.copied")
            .map(|key| {
                let text = cbx_config::t!(key, number = self.tokens.message_number).into_owned();
                div()
                    .debug_selector(move || key.to_owned())
                    .w_full()
                    .flex_shrink_0()
                    .px(px(spx(scale, 10.0)))
                    .py(px(spx(scale, 6.0)))
                    .rounded(px(spx(scale, 9.0)))
                    .bg(p.accent_blue_soft)
                    .border_1()
                    .border_color(p.accent_blue.opacity(0.26))
                    .text_size(px(spx(scale, DsType::SUB_PX)))
                    .line_height(px(spx(scale, DsType::SUB_LH)))
                    .text_color(p.accent_blue_ink)
                    .child(text)
            });
        let center_shell = |card: gpui_kit::Div| {
            div()
                .id("token-contents")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .flex()
                .flex_col()
                .items_center()
                .py(px(spx(scale, 6.0)))
                .child(card.flex_shrink_0().my_auto())
                .into_any_element()
        };
        let kit_lead =
            |icon: KitIcon| kit_icon(icon, spx(scale, 15.0), p.accent_blue_ink).into_any_element();
        if self.tokens.busy {
            return center_shell(frosted_token_card(scale, p, chrome_ctx.vibrancy).child(
                card_heading(
                    kit_lead(KitIcon::KeyRound),
                    caption("tokens.title"),
                    Some(caption("tokens.busy")),
                    scale,
                    p,
                ),
            ));
        }
        if self.tokens.scanning() {
            return center_shell(
                frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .child(card_heading(
                        kit_lead(KitIcon::Search),
                        caption("tokens.title"),
                        Some(caption("tokens.scanning")),
                        scale,
                        p,
                    ))
                    .child(bar().child(self.make_token_button(
                        btn_ctx,
                        "token-stop",
                        0,
                        caption("tokens.cancel"),
                        Action::Back,
                        cx,
                    ))),
            );
        }
        let Some(fields) = &self.tokens.fields else {
            return center_shell(
                frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .when_some(notice_banner, |el, b| el.child(b)),
            );
        };
        let Some(store) = &self.tokens.store else {
            return center_shell(
                frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .when_some(notice_banner, |el, b| el.child(b)),
            );
        };
        let submit = |key, cx: &mut Context<'_, Self>| {
            self.make_token_button(btn_ctx, "token-submit", 0, caption(key), Action::Submit, cx)
        };
        let back = |cx: &mut Context<'_, Self>| {
            self.make_token_button(
                btn_ctx,
                "token-back",
                0,
                caption("tokens.cancel"),
                Action::Back,
                cx,
            )
        };
        let scan_methods = |cx: &mut Context<'_, Self>| {
            bar()
                .child(self.make_token_button(
                    btn_ctx,
                    "token-camera",
                    0,
                    caption("tokens.camera"),
                    Action::Scan,
                    cx,
                ))
                .child(self.make_token_button(
                    btn_ctx,
                    "token-image",
                    0,
                    caption("tokens.image"),
                    Action::Images,
                    cx,
                ))
        };

        match page {
            Page::Unavailable => {
                let card = frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .child(card_heading(
                        kit_lead(KitIcon::KeyRound),
                        caption("tokens.title"),
                        Some(caption("tokens.device_notice")),
                        scale,
                        p,
                    ))
                    .when_some(notice_banner, |el, b| el.child(b))
                    .child(bar().child(self.make_token_button(
                        btn_ctx,
                        "token-reload",
                        0,
                        caption("tokens.reload"),
                        Action::Reload,
                        cx,
                    )));
                center_shell(card)
            }
            Page::Add => {
                let card = frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .child(card_heading(
                        kit_lead(KitIcon::Plus),
                        caption("tokens.add"),
                        Some(caption("tokens.import_hint")),
                        scale,
                        p,
                    ))
                    .when_some(notice_banner, |el, b| el.child(b))
                    .child(scan_methods(cx))
                    .child(token_field("token-label", &fields.first, scale, p))
                    .child(token_field("token-secret", &fields.second, scale, p))
                    .child(bar().child(submit("tokens.preview", cx)).child(back(cx)));
                center_shell(card)
            }
            Page::Review => {
                let preview = store.preview();
                let mut card = frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .child(card_heading(
                        kit_lead(KitIcon::Check),
                        caption("tokens.title"),
                        Some(
                            cbx_config::t!(
                                "tokens.review",
                                count = preview.labels.len(),
                                duplicates = preview.duplicates
                            )
                            .into_owned(),
                        ),
                        scale,
                        p,
                    ))
                    .when_some(notice_banner, |el, b| el.child(b));
                if preview.remaining > 0 {
                    card = card
                        .child(hint(
                            cbx_config::t!("tokens.remaining", count = preview.remaining)
                                .into_owned(),
                        ))
                        .child(scan_methods(cx))
                        .child(token_field("token-secret", &fields.second, scale, p))
                        .child(bar().child(submit("tokens.next", cx)).child(back(cx)));
                } else {
                    card = card.child(bar().child(submit("tokens.confirm", cx)).child(back(cx)));
                }
                for label in preview.labels {
                    card = card.child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .px(px(spx(scale, 10.0)))
                            .py(px(spx(scale, 6.0)))
                            .rounded(px(spx(scale, 8.0)))
                            .bg(p.bg_subcard)
                            .border_1()
                            .border_color(neutral_hairline(p))
                            .truncate()
                            .text_size(px(spx(scale, DsType::BODY_PX)))
                            .text_color(p.text_primary)
                            .child(label),
                    );
                }
                center_shell(card)
            }
            Page::Edit(i) => {
                let card = frosted_token_card(scale, p, chrome_ctx.vibrancy)
                    .child(card_heading(
                        kit_lead(KitIcon::Pencil),
                        caption("tokens.edit"),
                        None,
                        scale,
                        p,
                    ))
                    .when_some(notice_banner, |el, b| el.child(b))
                    .child(token_field("token-rename", &fields.first, scale, p))
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(spx(scale, 8.0)))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(spx(scale, 7.0)))
                                    .child(submit("tokens.save", cx))
                                    .child(back(cx)),
                            )
                            .child(self.make_token_button(
                                btn_ctx,
                                "token-delete",
                                i,
                                caption("tokens.delete"),
                                Action::Delete(i),
                                cx,
                            )),
                    );
                center_shell(card)
            }
            Page::Delete(i) => {
                let mut card = frosted_token_card(scale, p, chrome_ctx.vibrancy);
                if let Some(row) = store.rows(now().unwrap_or_default()).get(i) {
                    card = card
                        .child(card_heading(
                            kit_lead(KitIcon::Trash),
                            row.label.clone(),
                            Some(caption("tokens.delete_hint")),
                            scale,
                            p,
                        ))
                        .when_some(notice_banner, |el, b| el.child(b))
                        .child(
                            bar()
                                .child(self.make_token_button(
                                    btn_ctx,
                                    "token-remove",
                                    i,
                                    caption("tokens.remove"),
                                    Action::Remove(i),
                                    cx,
                                ))
                                .child(back(cx)),
                        );
                }
                center_shell(card)
            }
            Page::List => {
                let Some(rows) = list_rows else {
                    return center_shell(frosted_token_card(scale, p, chrome_ctx.vibrancy).child(
                        card_heading(
                            kit_lead(KitIcon::KeyRound),
                            caption("tokens.title"),
                            Some(caption("tokens.clock")),
                            scale,
                            p,
                        ),
                    ));
                };
                let filter = fields.first.read(cx).value().trim().to_lowercase();
                let body = div()
                    .id("token-contents")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap(px(spx(scale, 6.0)))
                    .when_some(notice_banner, |el, b| el.child(b));

                if rows.is_empty() {
                    let empty = div()
                        .flex_1()
                        .w_full()
                        .rounded(px(spx(scale, LayoutSpec::RIGHT_SURFACE_RADIUS)))
                        .bg(crate::shared_ui::content_surface(p, chrome_ctx.vibrancy))
                        .border_1()
                        .border_color(neutral_hairline(p))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(spx(scale, 10.0)))
                        .px(px(spx(scale, 24.0)))
                        .child(crate::shared_ui::empty_artwork(
                            KitIcon::Plus,
                            p.accent_blue_soft,
                            p.accent_blue_ink,
                            scale,
                            p,
                        ))
                        .child(div().text_center().child(hint(caption("tokens.empty"))))
                        .child(self.make_token_button(
                            btn_ctx,
                            "token-empty-add",
                            0,
                            caption("tokens.add"),
                            Action::Add,
                            cx,
                        ));
                    return body.child(empty).into_any_element();
                }

                let mut list = div()
                    .id("token-list")
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(spx(scale, 4.0)));
                let mut shown = 0;
                for row in rows {
                    if !row.label.to_lowercase().contains(&filter) {
                        continue;
                    }
                    shown += 1;
                    let i = row.index;
                    let expanded = self.tokens.more == Some(i);
                    let copied = self.tokens.copied_account == Some(i)
                        && self.tokens.message == Some("tokens.copied");
                    let row_h = spx(scale, 41.0).max(spx(scale, 28.0) * chrome_ctx.font_scale);
                    let urgent = row.seconds <= 5;
                    let mut line = div()
                        .id(("token-row", i))
                        .debug_selector(move || format!("token-row-{i}"))
                        .relative()
                        .flex()
                        .items_center()
                        .flex_shrink_0()
                        .w_full()
                        .h(px(row_h))
                        .rounded(px(spx(scale, 10.0)))
                        .pl(px(spx(scale, 12.0)))
                        .pr(px(spx(scale, 6.0)))
                        .gap(px(spx(scale, 6.0)))
                        .bg(if copied {
                            p.accent_green_soft
                        } else if expanded {
                            p.bg_selected
                        } else {
                            p.bg_subcard
                        })
                        .border_1()
                        .border_color(if copied {
                            p.accent_green.opacity(0.38)
                        } else if expanded {
                            p.accent_blue.opacity(if p.is_dark { 0.42 } else { 0.30 })
                        } else {
                            neutral_hairline(p)
                        })
                        .when(!copied && !expanded, |el| el.hover(|s| s.bg(p.bg_hover)))
                        .when(copied || expanded, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .left(px(spx(scale, 3.0)))
                                    .top(px(spx(scale, 9.0)))
                                    .bottom(px(spx(scale, 9.0)))
                                    .w(px(spx(scale, 3.0)))
                                    .rounded_full()
                                    .bg(if copied {
                                        p.accent_green
                                    } else {
                                        p.accent_blue
                                    }),
                            )
                        });
                    let identity = guard.clone();
                    let name = div()
                        .debug_selector(move || format!("token-account-{i}"))
                        .min_w_0()
                        .flex_1()
                        .truncate()
                        .text_size(px(spx(scale, DsType::BODY_PX) * chrome_ctx.font_scale))
                        .font_weight(if expanded || copied {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(p.text_primary)
                        .child(row.label.clone());
                    let mut target = div()
                        .id(("token-target", i))
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .items_center()
                        .gap(px(spx(scale, 7.0)))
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
                            el.child(kit_icon(KitIcon::Pin, spx(scale, 11.5), p.accent_blue_ink))
                        })
                        .child(name);

                    if expanded {
                        line = line
                            .child(target)
                            .child(self.make_token_button(
                                btn_ctx,
                                "token-paste",
                                i,
                                caption("tokens.paste"),
                                Action::Paste(i),
                                cx,
                            ))
                            .child(self.make_token_button(
                                btn_ctx,
                                "token-pin",
                                i,
                                caption(if row.pinned {
                                    "tokens.unpin"
                                } else {
                                    "tokens.pin"
                                }),
                                Action::Pin(i),
                                cx,
                            ))
                            .child(self.make_token_button(
                                btn_ctx,
                                "token-edit",
                                i,
                                caption("tokens.edit"),
                                Action::Edit(i),
                                cx,
                            ));
                        if filter.is_empty() {
                            for (j, id, key) in [
                                (i.checked_sub(1), "token-up", "tokens.up"),
                                (Some(i + 1), "token-down", "tokens.down"),
                            ] {
                                if let Some(j) = j
                                    && rows.get(j).is_some_and(|other| row.pinned == other.pinned)
                                {
                                    line = line.child(self.make_token_button(
                                        btn_ctx,
                                        id,
                                        i,
                                        caption(key),
                                        Action::Move(i, j),
                                        cx,
                                    ));
                                }
                            }
                        }
                    } else {
                        if copied {
                            target = target.child(
                                div()
                                    .debug_selector(|| "tokens.copied".into())
                                    .flex_shrink_0()
                                    .size(px(spx(scale, 18.0)))
                                    .rounded_full()
                                    .bg(p.accent_green.opacity(0.16))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(kit_icon(
                                        KitIcon::Check,
                                        spx(scale, 11.5),
                                        p.accent_green_ink,
                                    )),
                            );
                        }
                        let code = div()
                            .debug_selector(move || format!("token-code-{i}"))
                            .flex_shrink_0()
                            .font_family(mono_font_family())
                            .text_size(px(spx(scale, 15.0) * chrome_ctx.font_scale))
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
                            .min_w(px(spx(scale, if row.seconds >= 100 { 44.0 } else { 32.0 })))
                            .px(px(spx(scale, 6.0)))
                            .py(px(spx(scale, 2.0)))
                            .rounded_full()
                            .bg(if urgent {
                                p.accent_amber_soft
                            } else {
                                p.accent_green_soft
                            })
                            .text_center()
                            .font_family(inter_font_family())
                            .text_size(px(spx(scale, DsType::CAPTION_PX)))
                            .line_height(px(spx(scale, DsType::CAPTION_LH)))
                            .font_weight(if urgent {
                                FontWeight::SEMIBOLD
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if urgent {
                                p.accent_amber_ink
                            } else {
                                p.accent_green_ink
                            })
                            .child(
                                cbx_config::t!("tokens.seconds", count = row.seconds).into_owned(),
                            );
                        line = line.child(target.child(code).child(remaining));
                    }
                    list = list.child(line.child(self.make_token_button(
                        btn_ctx,
                        "token-more",
                        i,
                        caption(if expanded {
                            "tokens.cancel"
                        } else {
                            "tokens.more"
                        }),
                        Action::More(i),
                        cx,
                    )));
                }
                if shown == 0 {
                    let no_match = div()
                        .flex_1()
                        .w_full()
                        .rounded(px(spx(scale, LayoutSpec::RIGHT_SURFACE_RADIUS)))
                        .bg(crate::shared_ui::content_surface(p, chrome_ctx.vibrancy))
                        .border_1()
                        .border_color(neutral_hairline(p))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(spx(scale, 8.0)))
                        .child(crate::shared_ui::empty_artwork(
                            KitIcon::Search,
                            p.accent_blue_soft,
                            p.accent_blue_ink,
                            scale,
                            p,
                        ))
                        .child(hint(caption("tokens.no_match")));
                    body.child(no_match).into_any_element()
                } else {
                    body.child(list).into_any_element()
                }
            }
        }
    }

    pub(crate) fn render_tokens(
        &mut self,
        chrome_ctx: &PanelChromeCtx<'_>,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        if self.tokens.store.is_none() && !self.tokens.busy && self.tokens.message.is_none() {
            self.begin_tokens(cx);
        }
        if !self.tokens.scanning() {
            self.prepare_token_fields(window, cx);
        }
        let p = chrome_ctx.palette;
        let rows = (self.tokens.page == Page::List && !self.tokens.busy && !self.tokens.scanning())
            .then(|| {
                let time = now()?;
                self.tokens.store.as_ref().map(|s| s.rows(time))
            })
            .flatten();
        let row_count = rows.as_ref().map(Vec::len);
        let btn_ctx = TokenButtonCtx {
            page: self.tokens.page,
            identity: &self.tokens.identity,
            ui_scale: chrome_ctx.ui_scale,
            palette: p,
            finding: self.tokens.finding,
            expanded_index: self.tokens.more,
        };
        let available = f32::from(window.viewport_size().width) - 2.0 * chrome_ctx.body_px;
        let split = !chrome_ctx.slim_visual
            && !chrome_ctx.in_drawer_transition
            && available
                >= chrome_ctx.left_list_width
                    + chrome_ctx.body_gap
                    + spx(chrome_ctx.ui_scale, 244.0);
        let top_bar = self.render_token_top_bar(chrome_ctx, &btn_ctx, split, window, cx);
        let filter_strip = self.render_filter_strip(chrome_ctx, cx);
        let scale = chrome_ctx.ui_scale;
        let wrap_left_card = |body: AnyElement| {
            let card = crate::shared_ui::history_pane_surface(p, chrome_ctx.vibrancy, scale)
                .debug_selector(|| "history-list-surface".to_owned())
                .flex()
                .flex_col()
                .child(filter_strip)
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .w_full()
                        .p(px(spx(scale, 4.0)))
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .child(body),
                );
            div()
                .h_full()
                .min_h_0()
                .overflow_hidden()
                .when(split, |el| {
                    el.w(px(chrome_ctx.left_list_width)).flex_shrink_0()
                })
                .when(!split, |el| el.flex_1().min_w_0())
                .child(card)
        };
        let content = if split {
            let (list, detail) = if let Some(rows) = rows.as_deref()
                && let Some(fields) = self.tokens.fields.as_ref()
                && !rows.is_empty()
            {
                let filter = fields.first.read(cx).value().trim().to_lowercase();
                self.render_split_tokens(chrome_ctx, &btn_ctx, rows, &filter, cx)
            } else {
                // Keep the navigation anchored while editing or adding a first account.
                let info = div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(spx(scale, 10.)))
                    .px(px(spx(scale, 16.)))
                    .child(crate::shared_ui::empty_artwork(
                        KitIcon::KeyRound,
                        crate::shared_ui::filter_tab_colors(FilterTab::Tokens, p).soft,
                        crate::shared_ui::filter_tab_colors(FilterTab::Tokens, p).ink,
                        scale,
                        p,
                    ))
                    .child(
                        div()
                            .text_center()
                            .text_size(px(spx(scale, DsType::SUB_PX)))
                            .line_height(px(spx(scale, DsType::SUB_LH)))
                            .text_color(p.text_secondary)
                            .child(caption("tokens.local_hint")),
                    );
                (
                    info.into_any_element(),
                    self.render_token_content(chrome_ctx, &btn_ctx, rows.as_deref(), cx),
                )
            };
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .flex()
                .gap(px(chrome_ctx.body_gap))
                .child(wrap_left_card(list))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .h_full()
                        .flex()
                        .flex_col()
                        .debug_selector(|| "token-detail-pane".into())
                        .child(detail),
                )
                .into_any_element()
        } else {
            wrap_left_card(self.render_token_content(chrome_ctx, &btn_ctx, rows.as_deref(), cx))
                .into_any_element()
        };
        let footer = self.render_token_footer(chrome_ctx, row_count, split);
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
            .relative()
            .size_full()
            .rounded(px(cbx_domain::LayoutSpec::WINDOW_RADIUS))
            .bg(crate::shared_ui::panel_background(p, chrome_ctx.vibrancy))
            .border_1()
            .border_color(crate::shared_ui::window_inner_hairline(p))
            .pt(px(chrome_ctx.pad_top))
            .pb(px(chrome_ctx.pad_bottom))
            .px(px(chrome_ctx.body_px - 1.0))
            .font_family(ui_font_family())
            .text_color(p.text_primary)
            .flex()
            .flex_col()
            .gap(px(chrome_ctx.outer_gap))
            .overflow_hidden()
            .child(top_bar)
            .child(content)
            .child(footer)
            .into_any_element()
    }
}
