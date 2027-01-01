//! Wide token browser. Keep unselected codes out of the element tree.
use super::*;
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
                .px(px(spx(s, 12.)))
                .gap(px(spx(s, 7.)))
                .rounded(px(spx(s, LayoutSpec::LIST_ROW_RADIUS)))
                .cursor_pointer()
                .when(active, |el| el.bg(p.bg_selected))
                .when(!active, |el| el.hover(|style| style.bg(p.bg_hover)))
                .when(active, |el| {
                    el.child(
                        div()
                            .absolute()
                            .left_0()
                            .top(px(spx(s, 6.)))
                            .bottom(px(spx(s, 6.)))
                            .w(px(spx(s, 3.)))
                            .rounded_full()
                            .bg(p.accent_blue),
                    )
                })
                .when(row.pinned, |el| {
                    el.child(kit_icon(KitIcon::Pin, spx(s, 12.), p.accent_blue_ink))
                })
                .child(
                    div()
                        .debug_selector(move || format!("token-account-{i}"))
                        .flex_1()
                        .min_w_0()
                        .truncate()
                        .text_size(px(spx(s, DsType::BODY_PX) * chrome.font_scale))
                        .font_weight(if active {
                            FontWeight::SEMIBOLD
                        } else {
                            FontWeight::MEDIUM
                        })
                        .text_color(if active {
                            p.accent_blue_ink
                        } else {
                            p.text_primary
                        })
                        .child(row.label.clone()),
                )
                .child(
                    div()
                        .debug_selector(move || format!("token-seconds-{i}"))
                        .flex_shrink_0()
                        .whitespace_nowrap()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_size(px(spx(s, DsType::BODY_PX)))
                        .font_family(mono_font_family())
                        .text_color(if urgent {
                            p.accent_amber_ink
                        } else {
                            p.accent_green_ink
                        })
                        .child(cbx_config::t!("tokens.seconds", count = row.seconds).into_owned()),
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
        let mut detail = div()
            .id("token-detail")
            .flex_1()
            .min_w_0()
            .min_h_0()
            .overflow_y_scroll()
            .rounded(px(spx(s, LayoutSpec::RIGHT_SURFACE_RADIUS)))
            .bg(crate::shared_ui::content_surface(p, chrome.vibrancy))
            .border_1()
            .border_color(neutral_hairline(p))
            .p(px(spx(s, 16.)))
            .flex()
            .flex_col()
            .gap(px(spx(s, 12.)))
            .text_color(p.text_secondary)
            .text_size(px(spx(s, DsType::BODY_PX)));
        if let Some(row) = current {
            let i = row.index;
            let copied = self.tokens.copied_account == Some(i)
                && self.tokens.message == Some("tokens.copied");
            let urgent = row.seconds <= 5;
            let progress = (row.seconds as f32 / row.period.max(1) as f32).clamp(0., 1.);
            let identity = btn.identity.clone();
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
                .child(row.label.clone());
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
                    p.accent_green_ink
                } else {
                    p.text_primary
                })
                .hover(|style| style.text_color(p.accent_blue_ink))
                .child(row.digits.to_string())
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
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(spx(s, 10.)))
                    .child(heading.flex_shrink_0())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(spx(s, 8.)))
                            .child(caption("tokens.current_code"))
                            .child(
                                div()
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(if urgent {
                                        p.accent_amber_ink
                                    } else {
                                        p.accent_green_ink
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
                                    p.accent_amber
                                } else {
                                    p.accent_green
                                },
                            )),
                    )
                    .child(
                        div()
                            .mt(px(spx(s, 8.)))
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
            detail = detail.child(main).child(controls);
        } else {
            detail = detail
                .items_center()
                .justify_center()
                .child(crate::shared_ui::empty_artwork(
                    KitIcon::Search,
                    p.accent_blue_soft,
                    p.accent_blue_ink,
                    s,
                    p,
                ))
                .child(caption("tokens.no_match"));
        }
        if let Some(key) = self.tokens.message.filter(|k| *k != "tokens.copied") {
            detail = detail.child(
                div()
                    .text_center()
                    .text_color(p.accent_red_ink)
                    .child(cbx_config::t!(key, number = self.tokens.message_number).into_owned()),
            );
        }
        (list.into_any_element(), detail.into_any_element())
    }
}
