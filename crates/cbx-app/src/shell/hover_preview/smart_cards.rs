//! Structured hover cards for clipboard text.

use std::rc::Rc;
use std::sync::Arc;

use cbx_model::SmartSubtype;
use cbx_ui_primitives::{
    SelectableTextSpec, mono_font_family, render_selectable_text_box, spx, ui_font_family,
};
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, Context, FontWeight, ImageSource, ObjectFit, SharedString, StyledText, div, img, px,
};

use crate::history::preview::{
    format_unix_timestamp_with_offset, parse_url_parts, tokens_to_highlights,
};
use crate::i18n::current_locale;
use crate::platform_bridge::primary_modifier_is_command;
use crate::shell::hover_preview::HoverPreviewPopupView;
use crate::shell::hover_preview::view::HoverPreviewRenderParams;
use crate::t;

impl HoverPreviewPopupView {
    pub(super) fn render_text_subtype_body(
        &self,
        params: HoverPreviewRenderParams<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let HoverPreviewRenderParams {
            item,
            prep,
            image,
            copied_key,
            palette,
            ..
        } = params;
        let use_cmd = primary_modifier_is_command();
        let is_zh = current_locale().to_ascii_lowercase().starts_with("zh");
        let ui_s = self.effective_hover_ui_scale();

        match item.summary.subtype {
            SmartSubtype::Url => {
                let raw_url = item.full_text.trim();
                let parsed = prep
                    .url_parts
                    .clone()
                    .unwrap_or_else(|| parse_url_parts(raw_url));
                let is_https = parsed.scheme.eq_ignore_ascii_case("https");
                let cleaned_tracking = prep.url_clean != raw_url;

                let mut param_rows = div().w_full().flex().flex_col().gap(px(3.5));
                for (idx, (k, v)) in parsed.params.iter().enumerate() {
                    let key_id = SharedString::from(format!("hov-url-p-{idx}"));
                    let key_click = key_id.clone();
                    let is_copied = copied_key == Some(key_id.as_ref());
                    let v_copy = v.clone();
                    let is_tracking = k.starts_with("utm_")
                        || matches!(
                            k.to_ascii_lowercase().as_str(),
                            "fbclid" | "gclid" | "spm" | "ref" | "igshid"
                        );
                    param_rows = param_rows.child(
                        div()
                            .id(key_id)
                            .cursor_pointer()
                            .w_full()
                            .flex_shrink_0()
                            .rounded(px(7.0))
                            .bg(if is_copied {
                                palette.accent_green_soft
                            } else {
                                palette.bg_surface
                            })
                            .hover(|s| {
                                if is_copied {
                                    s
                                } else {
                                    s.bg(palette.bg_control_secondary)
                                }
                            })
                            .px(px(8.0))
                            .py(px(4.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_text_with_feedback(key_click.clone(), v_copy.clone(), cx);
                            }))
                            .child(
                                div()
                                    .font_family(mono_font_family())
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(if is_tracking {
                                        palette.accent_amber
                                    } else {
                                        palette.accent_blue
                                    })
                                    .child(k.clone()),
                            )
                            .child(
                                div()
                                    .flex_1()
                                    .min_w_0()
                                    .font_family(mono_font_family())
                                    .text_size(px(10.0))
                                    .text_color(if is_copied {
                                        palette.accent_green
                                    } else {
                                        palette.text_primary
                                    })
                                    .truncate()
                                    .text_right()
                                    .child(if is_copied {
                                        format!("{} ✓", t!("preview.copied"))
                                    } else {
                                        v.clone()
                                    }),
                            ),
                    );
                }

                let scheme_badge = if is_https {
                    (
                        if is_zh { "协议 HTTPS" } else { "HTTPS" }.to_owned(),
                        palette.accent_green_soft,
                        palette.accent_green_ink,
                    )
                } else {
                    (
                        format!(
                            "{} {}",
                            if is_zh { "协议" } else { "Scheme" },
                            parsed.scheme.to_uppercase()
                        ),
                        palette.accent_amber_soft,
                        palette.accent_amber_ink,
                    )
                };

                div()
                    .id("hover-url-scroll")
                    .size_full()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap(px(7.0))
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .rounded(px(9.0))
                            .bg(palette.bg_control_secondary)
                            .px(px(10.0))
                            .py(px(8.0))
                            .flex()
                            .flex_col()
                            .gap(px(4.0))
                            .child(
                                div()
                                    .font_family(mono_font_family())
                                    .text_size(px(11.0))
                                    .line_height(px(15.0))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(palette.accent_blue)
                                    .truncate()
                                    .child(parsed.host),
                            )
                            .child(
                                div()
                                    .font_family(mono_font_family())
                                    .text_size(px(9.5))
                                    .line_height(px(13.5))
                                    .text_color(palette.text_tertiary)
                                    .truncate()
                                    .child(prep.url_truncated.clone()),
                            ),
                    )
                    .child(
                        div()
                            .w_full()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(6.0))
                            .child(
                                div()
                                    .px(px(7.0))
                                    .py(px(2.5))
                                    .rounded(px(5.0))
                                    .bg(scheme_badge.1)
                                    .text_size(px(9.0))
                                    .line_height(px(13.0))
                                    .font_weight(FontWeight::MEDIUM)
                                    .text_color(scheme_badge.2)
                                    .child(scheme_badge.0),
                            )
                            .when(cleaned_tracking, |el| {
                                el.child(
                                    div()
                                        .px(px(7.0))
                                        .py(px(2.5))
                                        .rounded(px(5.0))
                                        .bg(palette.accent_blue_soft)
                                        .text_size(px(9.0))
                                        .line_height(px(13.0))
                                        .font_weight(FontWeight::MEDIUM)
                                        .text_color(palette.accent_blue)
                                        .child(if is_zh {
                                            "参数已净化"
                                        } else {
                                            "Tracking stripped"
                                        }),
                                )
                            }),
                    )
                    .when(!parsed.params.is_empty(), |el| el.child(param_rows))
                    .into_any_element()
            }
            SmartSubtype::Jwt => {
                let Some(decoded) = prep.jwt_parts.as_ref() else {
                    return div().into_any_element();
                };
                let _ = decoded;
                let payload_vis = prep.jwt_payload_vis.clone();
                let payload_hl = tokens_to_highlights(&prep.jwt_payload_tokens, palette);

                div()
                    .id("hover-jwt-scroll")
                    .size_full()
                    .rounded(px(9.0))
                    .bg(palette.bg_control_secondary)
                    .px(px(10.0))
                    .py(px(8.0))
                    .overflow_y_scroll()
                    .font_family(mono_font_family())
                    .text_size(px(10.0))
                    .line_height(px(15.0))
                    .text_color(palette.text_primary)
                    .child(StyledText::new(payload_vis).with_highlights(payload_hl))
                    .into_any_element()
            }
            SmartSubtype::Timestamp => {
                let info = prep.timestamp_formats.clone().unwrap_or_else(|| {
                    format_unix_timestamp_with_offset(
                        item.full_text.trim(),
                        self.runtime.platform.system.local_utc_offset_seconds(),
                    )
                });
                let rows = [
                    (t!("preview.local_time").into_owned(), info.iso_local),
                    ("UTC".to_owned(), info.iso_utc),
                    ("Sec".to_owned(), info.seconds),
                    ("Ms".to_owned(), info.millis),
                ];
                let mut list = div().size_full().flex().flex_col().gap(px(4.0));
                for (idx, (k, v)) in rows.into_iter().enumerate() {
                    let key_id = SharedString::from(format!("hov-ts-{idx}"));
                    let key_click = key_id.clone();
                    let is_copied = copied_key == Some(key_id.as_ref());
                    let v_copy = v.clone();
                    list = list.child(
                        div()
                            .id(key_id)
                            .cursor_pointer()
                            .w_full()
                            .h(px(29.0))
                            .rounded(px(7.0))
                            .bg(if is_copied {
                                palette.accent_green_soft
                            } else {
                                palette.bg_surface
                            })
                            .hover(|s| {
                                if is_copied {
                                    s
                                } else {
                                    s.bg(palette.bg_control_secondary)
                                }
                            })
                            .px(px(9.0))
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(6.0))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.copy_text_with_feedback(key_click.clone(), v_copy.clone(), cx);
                            }))
                            .child(
                                div()
                                    .text_size(px(9.5))
                                    .font_weight(FontWeight::BOLD)
                                    .text_color(palette.text_muted)
                                    .child(k),
                            )
                            .child(
                                div()
                                    .font_family(mono_font_family())
                                    .text_size(px(10.5))
                                    .text_color(if is_copied {
                                        palette.accent_green
                                    } else {
                                        palette.text_primary
                                    })
                                    .child(if is_copied {
                                        format!("{} ✓", t!("preview.copied"))
                                    } else {
                                        v
                                    }),
                            ),
                    );
                }
                list.into_any_element()
            }
            SmartSubtype::Base64 => {
                if let Some(decoded_img) = image {
                    return div()
                        .size_full()
                        .rounded(px(9.0))
                        .bg(palette.bg_surface)
                        .p(px(8.0))
                        .flex()
                        .items_center()
                        .justify_center()
                        .child(
                            img(ImageSource::Image(Arc::clone(&decoded_img)))
                                .max_w_full()
                                .max_h(px(148.0))
                                .rounded(px(7.0))
                                .object_fit(ObjectFit::Contain),
                        )
                        .into_any_element();
                }
                div()
                    .id("hover-b64-scroll")
                    .size_full()
                    .rounded(px(9.0))
                    .bg(palette.bg_surface)
                    .px(px(9.0))
                    .py(px(7.0))
                    .overflow_y_scroll()
                    .font_family(mono_font_family())
                    .text_size(px(10.5))
                    .line_height(px(15.0))
                    .text_color(palette.text_primary)
                    .child(prep.base64_decoded_truncated.clone())
                    .into_any_element()
            }
            SmartSubtype::Json | SmartSubtype::Code | SmartSubtype::Plain | SmartSubtype::Color => {
                let is_code = matches!(
                    item.summary.subtype,
                    SmartSubtype::Json | SmartSubtype::Code
                );
                let (scroll_id, box_id, pad_x, pad_y, font_px, line_px, font_family, feedback_key) =
                    if is_code {
                        (
                            "hover-code-scroll",
                            "hover-code-selectable",
                            spx(ui_s, 10.0),
                            spx(ui_s, 8.0),
                            spx(ui_s, 10.5),
                            spx(ui_s, 15.5),
                            mono_font_family(),
                            "hov-copy-code",
                        )
                    } else {
                        (
                            "hover-plain-scroll",
                            "hover-plain-selectable",
                            spx(ui_s, 10.0),
                            spx(ui_s, 8.0),
                            spx(ui_s, 11.5),
                            spx(ui_s, 18.0),
                            ui_font_family(),
                            "hov-copy-plain",
                        )
                    };
                let weak_copy = cx.weak_entity();
                div()
                    .id(scroll_id)
                    .size_full()
                    .rounded(px(9.0))
                    .bg(palette.bg_surface)
                    .px(px(pad_x))
                    .py(px(pad_y))
                    .overflow_hidden()
                    .child(render_selectable_text_box(
                        box_id,
                        &self.selectable_text,
                        SelectableTextSpec {
                            font_px,
                            line_px,
                            font_family: font_family.into(),
                            text_color: palette.text_primary,
                            primary_modifier_is_command: use_cmd,
                        },
                        Rc::new(move |sel, cx| {
                            let _ = weak_copy.update(cx, |this, cx| {
                                this.copy_text_with_feedback(feedback_key, sel, cx);
                            });
                        }),
                    ))
                    .into_any_element()
            }
        }
    }
}
