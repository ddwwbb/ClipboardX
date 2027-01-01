//! Wide token browser: left card matches history list geometry while displaying live codes,
//! paired with a symmetrical 36px-header detail card on the right.
use super::*;
use crate::shared_ui::{
    card_header_hairline, filter_tab_colors, format_totp_digits, history_pane_surface,
    split_token_label, token_monogram, token_row_colors,
};
use gpui_kit::relative;

impl HistoryPanel {
    pub(super) fn render_split_tokens(
        &self,
        chrome: &PanelChromeCtx<'_>,
        btn: &TokenButtonCtx<'_>,
        rows: &[TokenRow],
        filter: &str,
        cx: &mut Context<'_, Self>,
    ) -> (AnyElement, AnyElement) {
        let p = chrome.palette;
        let s = chrome.ui_scale;
        let ok_colors = filter_tab_colors(FilterTab::Image, p);
        let warn_colors = filter_tab_colors(FilterTab::Tokens, p);
        let visible = rows
            .iter()
            .filter(|row| filter.is_empty() || row.label.to_lowercase().contains(filter));
        let current = visible
            .clone()
            .find(|row| Some(row.index) == self.tokens.selected_account)
            .or_else(|| visible.clone().next());
        let mut list = div()
            .id("token-list")
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap(px(spx(s, LayoutSpec::LIST_ROW_GAP)));
        for row in visible {
            let i = row.index;
            let active = current.is_some_and(|item| item.index == i);
            let identity = btn.identity.clone();
            let urgent = row.seconds <= 5;
            let (issuer, account) = split_token_label(&row.label);
            let colors = token_row_colors(issuer, p);
            let monogram = token_monogram(issuer);
            let formatted_code = format_totp_digits(&row.digits);
            let ttl_color = if urgent {
                warn_colors.ink
            } else {
                ok_colors.ink
            };
            let item = div()
                .id(("token-row", i))
                .debug_selector(move || format!("token-row-{i}"))
                .flex()
                .items_center()
                .flex_shrink_0()
                .w_full()
                .relative()
                .h(px(
                    spx(s, LayoutSpec::LIST_ROW_HEIGHT).max(spx(s, 28.) * chrome.font_scale)
                ))
                .pl(px(spx(s, 11.)))
                .pr(px(spx(s, 9.)))
                .gap(px(spx(s, 9.)))
                .rounded(px(spx(s, LayoutSpec::LIST_ROW_RADIUS)))
                .cursor_pointer()
                .when(active, |el| el.bg(colors.soft))
                .when(!active, |el| el.hover(move |style| style.bg(colors.hover)))
                .when(active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left(px(spx(s, 3.)))
                            .top(px(spx(s, 8.)))
                            .bottom(px(spx(s, 8.)))
                            .w(px(spx(s, 3.)))
                            .rounded_full()
                            .bg(colors.main),
                    )
                })
                .child(
                    div()
                        .size(px(spx(s, 28.)))
                        .rounded(px(spx(s, 8.)))
                        .flex_shrink_0()
                        .bg(colors.soft)
                        .flex()
                        .items_center()
                        .justify_center()
                        .font_family(inter_font_family())
                        .text_size(px(spx(s, 11.)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(colors.ink)
                        .child(monogram),
                )
                .child(
                    div()
                        .debug_selector(move || format!("token-account-{i}"))
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .justify_center()
                        .gap(px(spx(s.min(1.0), 1.5)))
                        .child(
                            div()
                                .w_full()
                                .flex()
                                .items_center()
                                .gap(px(spx(s, 4.)))
                                .when(row.pinned, |el| {
                                    el.child(kit_icon(KitIcon::Pin, spx(s, 11.), colors.ink))
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .truncate()
                                        .text_size(px(spx(s, 13.) * chrome.font_scale))
                                        .line_height(px(spx(s, 16.) * chrome.font_scale))
                                        .font_weight(if active {
                                            FontWeight::SEMIBOLD
                                        } else {
                                            FontWeight::MEDIUM
                                        })
                                        .text_color(p.text_primary)
                                        .child(issuer.to_owned()),
                                ),
                        )
                        .child(
                            div()
                                .w_full()
                                .truncate()
                                .text_size(px(spx(s, 11.5)))
                                .line_height(px(spx(s, 14.)))
                                .text_color(if active {
                                    p.text_secondary
                                } else {
                                    p.text_muted
                                })
                                .child(
                                    account
                                        .map(str::to_owned)
                                        .unwrap_or_else(|| caption("tokens.device")),
                                ),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .flex_col()
                        .items_end()
                        .justify_center()
                        .gap(px(spx(s.min(1.0), 1.5)))
                        .child(
                            div()
                                .debug_selector(move || format!("token-row-code-{i}"))
                                .whitespace_nowrap()
                                .font_family(mono_font_family())
                                .text_size(px(spx(s, 13.5)))
                                .line_height(px(spx(s, 16.)))
                                .font_weight(FontWeight::BOLD)
                                .text_color(if urgent {
                                    warn_colors.ink
                                } else {
                                    p.text_primary
                                })
                                .child(formatted_code),
                        )
                        .child(
                            div()
                                .debug_selector(move || format!("token-seconds-{i}"))
                                .whitespace_nowrap()
                                .font_family(mono_font_family())
                                .text_size(px(spx(s, 10.5)))
                                .line_height(px(spx(s, 12.)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(ttl_color)
                                .child(
                                    cbx_config::t!("tokens.seconds", count = row.seconds)
                                        .into_owned(),
                                ),
                        ),
                )
                .on_click(cx.listener(move |this, _: &gpui_kit::ClickEvent, _, cx| {
                    if this.tokens.page == Page::List
                        && Rc::ptr_eq(&identity, &this.tokens.identity)
                    {
                        this.token_action(Action::Select(i), cx);
                    }
                }));
            list = list.child(item);
        }

        let mut detail = history_pane_surface(p, chrome.vibrancy, s)
            .id("token-detail")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .text_color(p.text_secondary)
            .text_size(px(spx(s, DsType::BODY_PX)));

        if let Some(row) = current {
            let i = row.index;
            let copied = self.tokens.copied_account == Some(i)
                && self.tokens.message == Some("tokens.copied");
            let urgent = row.seconds <= 5;
            let progress = (row.seconds as f32 / row.period.max(1) as f32).clamp(0., 1.);
            let identity = btn.identity.clone();
            let (issuer, account) = split_token_label(&row.label);
            let colors = token_row_colors(issuer, p);
            let monogram = token_monogram(issuer);
            let formatted_code = format_totp_digits(&row.digits);

            let header = div()
                .w_full()
                .h(px(spx(s, crate::FILTER_HEIGHT)))
                .flex_shrink_0()
                .px(px(spx(s, 12.)))
                .border_b_1()
                .border_color(card_header_hairline(p))
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(s, 8.)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(s, 6.)))
                        .child(
                            div()
                                .flex_shrink_0()
                                .px(px(spx(s, 7.)))
                                .py(px(spx(s, 2.)))
                                .rounded_full()
                                .bg(colors.soft)
                                .font_family(inter_font_family())
                                .text_size(px(spx(s, 10.5)))
                                .font_weight(FontWeight::BOLD)
                                .text_color(colors.ink)
                                .child("TOTP"),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .text_size(px(spx(s, 12.5)))
                                .font_weight(FontWeight::SEMIBOLD)
                                .text_color(p.text_primary)
                                .child(issuer.to_owned()),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .font_family(mono_font_family())
                        .text_size(px(spx(s, 11.5)))
                        .text_color(p.text_muted)
                        .child(format!("{}s", row.period.max(1))),
                );

            let badge = div()
                .size(px(spx(s, 38.)))
                .rounded(px(spx(s, 11.)))
                .bg(colors.soft)
                .flex()
                .items_center()
                .justify_center()
                .font_family(inter_font_family())
                .text_size(px(spx(s, 15.)))
                .font_weight(FontWeight::BOLD)
                .text_color(colors.ink)
                .child(monogram);

            let heading = div()
                .debug_selector(|| "token-detail-account".into())
                .w_full()
                .min_w_0()
                .truncate()
                .text_center()
                .text_size(px(spx(s, DsType::TITLE_PX)))
                .line_height(px(spx(s, DsType::TITLE_LH)))
                .text_color(p.text_primary)
                .font_weight(FontWeight::SEMIBOLD)
                .child(issuer.to_owned());

            let mut controls = div()
                .flex()
                .flex_shrink_0()
                .items_center()
                .justify_center()
                .gap(px(spx(s, 6.)))
                .child(self.make_token_button(
                    btn,
                    "token-paste",
                    i,
                    caption("tokens.paste"),
                    Action::Paste(i),
                    cx,
                ))
                .child(self.make_token_button(
                    btn,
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
                    btn,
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
                        controls = controls.child(self.make_token_button(
                            btn,
                            id,
                            i,
                            caption(key),
                            Action::Move(i, j),
                            cx,
                        ));
                    }
                }
            }
            let code = div()
                .id(("token-value", i))
                .debug_selector(move || format!("token-code-{i}"))
                .cursor_pointer()
                .font_family(mono_font_family())
                .whitespace_nowrap()
                .text_size(px(spx(s, (36. * chrome.font_scale).min(39.))))
                .line_height(px(spx(s, 48.)))
                .font_weight(FontWeight::SEMIBOLD)
                .text_color(if copied {
                    ok_colors.ink
                } else {
                    p.text_primary
                })
                .hover(move |style| style.text_color(colors.ink))
                .child(formatted_code)
                .on_click(cx.listener(move |this, _: &gpui_kit::ClickEvent, _, cx| {
                    if this.tokens.page == Page::List
                        && Rc::ptr_eq(&identity, &this.tokens.identity)
                    {
                        this.token_action(Action::Copy(i), cx);
                    }
                }));
            let main =
                div()
                    .flex_1()
                    .min_h(px(spx(s, 194.)))
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(spx(s, 8.)))
                    .child(badge)
                    .child(heading.flex_shrink_0())
                    .when_some(account, |el, acc| {
                        el.child(
                            div()
                                .w_full()
                                .truncate()
                                .text_center()
                                .text_size(px(spx(s, 12.)))
                                .text_color(p.text_muted)
                                .child(acc.to_owned()),
                        )
                    })
                    .child(
                        div()
                            .mt(px(spx(s, 2.)))
                            .flex()
                            .items_center()
                            .gap(px(spx(s, 8.)))
                            .child(caption("tokens.current_code"))
                            .child(
                                div()
                                    .font_family(mono_font_family())
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(if urgent {
                                        warn_colors.ink
                                    } else {
                                        ok_colors.ink
                                    })
                                    .child(
                                        cbx_config::t!("tokens.seconds", count = row.seconds)
                                            .into_owned(),
                                    ),
                            ),
                    )
                    .child(code)
                    .child(
                        div()
                            .debug_selector(|| "token-progress".into())
                            .w(relative(0.68))
                            .max_w(px(spx(s, 256.)))
                            .h(px(spx(s, 4.)))
                            .rounded_full()
                            .bg(p.bg_recessed)
                            .child(div().w(relative(progress)).h_full().rounded_full().bg(
                                if urgent {
                                    warn_colors.main
                                } else {
                                    ok_colors.main
                                },
                            )),
                    )
                    .child(
                        div()
                            .mt(px(spx(s, 6.)))
                            .flex()
                            .items_center()
                            .gap(px(spx(s, 8.)))
                            .child(self.make_token_button(
                                btn,
                                "token-copy",
                                i,
                                caption(if copied {
                                    "tokens.copied"
                                } else {
                                    "tokens.copy_code"
                                }),
                                Action::Copy(i),
                                cx,
                            )),
                    );
            let mut body = div()
                .id("token-detail-body")
                .flex_1()
                .min_h_0()
                .w_full()
                .overflow_y_scroll()
                .p(px(spx(s, 16.)))
                .flex()
                .flex_col()
                .gap(px(spx(s, 12.)))
                .child(main)
                .child(controls);
            if let Some(key) = self.tokens.message.filter(|k| *k != "tokens.copied") {
                body =
                    body.child(div().text_center().text_color(warn_colors.ink).child(
                        cbx_config::t!(key, number = self.tokens.message_number).into_owned(),
                    ));
            }
            detail = detail.child(header).child(body);
        } else {
            let mut body = div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(spx(s, 16.)))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap(px(spx(s, 10.)))
                .child(crate::shared_ui::empty_artwork(
                    KitIcon::Search,
                    warn_colors.soft,
                    warn_colors.ink,
                    s,
                    p,
                ))
                .child(caption("tokens.no_match"));
            if let Some(key) = self.tokens.message.filter(|k| *k != "tokens.copied") {
                body =
                    body.child(div().text_center().text_color(warn_colors.ink).child(
                        cbx_config::t!(key, number = self.tokens.message_number).into_owned(),
                    ));
            }
            detail = detail.child(body);
        }
        (list.into_any_element(), detail.into_any_element())
    }
}
