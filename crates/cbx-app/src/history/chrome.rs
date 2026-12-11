//! Top search toolbar, unified filter track,
//! status/keycap footer bar, and transient undoable Toast overlay for [`HistoryPanel`].

use std::time::Duration;

use cbx_model::FilterTab;
use cbx_ui_primitives::{
    AppIcon, KeycapTone, KitIcon, ThemePalette, app_icon, brand_app_icon, damped_chrome_font_scale,
    fpx, input_shield, inter_font_family, is_blind_dragging, keycap_pill, kit_icon,
    reset_blind_drag_click_guard, spx, was_blind_drag_consumed,
};
use gpui_kit::component::input::Input;
use gpui_kit::prelude::*;
use gpui_kit::{
    AnyElement, App, AvailableSpace, Bounds, ClickEvent, ContentMask, Context, Element, ElementId,
    FontWeight, GlobalElementId, Hsla, InspectorElementId, LayoutId, MouseButton, Pixels,
    SharedString, Size, Style, Window, div, point, px, relative, size,
};

use crate::platform_bridge::{primary_modifier_is_command, ui_weight_bold};

use super::{HistoryPanel, PanelRequest};

pub(super) struct PanelChromeCtx<'a> {
    pub(super) palette: &'a ThemePalette,
    pub(super) drawer_open: f32,
    pub(super) in_drawer_transition: bool,
    pub(super) extra_chrome_opacity: f32,
    pub(super) slim_visual: bool,
    pub(super) is_paused: bool,
    pub(super) mask_sensitive: bool,
    pub(super) is_compact_single_line: bool,
    pub(super) ui_scale: f32,
    pub(super) font_scale: f32,
}

fn drawer_chrome_slot(child: impl IntoElement, open: f32, opacity: f32) -> AnyElement {
    if open == 1.0 {
        return div().flex_shrink_0().child(child).into_any_element();
    }

    div()
        .flex_shrink_0()
        .opacity(opacity)
        .child(DrawerChromeSlot {
            child: child.into_any_element(),
            open,
        })
        .into_any_element()
}

/// Reserves a fraction of the child's intrinsic width while keeping its controls at full size.
struct DrawerChromeSlot {
    child: AnyElement,
    open: f32,
}

impl Element for DrawerChromeSlot {
    type RequestLayoutState = Size<Pixels>;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let available = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);
        let intrinsic = self.child.layout_as_root(available, window, cx);
        let style = Style {
            size: size(
                (intrinsic.width * self.open).into(),
                intrinsic.height.into(),
            ),
            flex_shrink: 0.0,
            ..Style::default()
        };
        (window.request_layout(style, [], cx), intrinsic)
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        intrinsic: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.prepaint_at(
                point(bounds.right() - intrinsic.width, bounds.origin.y),
                window,
                cx,
            );
        });
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        window.with_content_mask(Some(ContentMask { bounds }), |window| {
            self.child.paint(window, cx);
        });
    }
}

impl HistoryPanel {
    pub(super) fn render_top_bar(
        &self,
        ctx: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = ctx.palette;
        let drawer_open = ctx.drawer_open;
        let extra_opacity = ctx.extra_chrome_opacity;
        let slim_visual = ctx.slim_visual;
        let is_paused = ctx.is_paused;
        let ui_scale = ctx.ui_scale;
        let font_scale = ctx.font_scale;
        let chrome_font = damped_chrome_font_scale(font_scale);

        let bar_h = spx(ui_scale, (26.0 * chrome_font.max(1.0)).round());
        let bar_gap = spx(ui_scale, 5.5);
        let btn_gap = spx(ui_scale, 4.5);
        let brand_sz = bar_h;
        let ctrl_r = spx(ui_scale, 7.0);
        let search_r = ctrl_r;
        let search_pl = spx(ui_scale, 8.5);
        let search_pr = spx(ui_scale, 8.0);
        let search_gap = spx(ui_scale, 5.5);
        let search_icon_sz = spx(ui_scale, 12.0);
        let search_font_sz = fpx(ui_scale, chrome_font, 11.0);
        let search_line_h = fpx(ui_scale, chrome_font, 15.0);

        let has_query = !self.search_query.trim().is_empty();
        let search_icon_fg = if has_query {
            palette.accent_blue
        } else {
            palette.text_placeholder
        };
        let search_keycap = if primary_modifier_is_command() {
            "⌘F"
        } else {
            "^F"
        };

        let group_active = self.active_group.is_some() || self.group_popover_open;
        let ctrl_box_sz = bar_h;
        let show_dual_extras = drawer_open > 0.0;
        let dual_left_tools: Option<AnyElement> = if show_dual_extras {
            let (pill_bg, pill_fg, status_text) = if is_paused {
                (
                    palette.accent_amber_soft,
                    palette.accent_amber_ink,
                    crate::t!("footer.paused").to_string(),
                )
            } else {
                (
                    palette.accent_green_soft,
                    palette.accent_green_ink,
                    crate::t!("topbar.listening_active").to_string(),
                )
            };
            let q_snap = self.runtime.paste_queue_snapshot();
            let recording = q_snap.capture_recording;
            let (q_bg, q_fg) = if recording {
                (palette.accent_amber_soft, palette.accent_amber_ink)
            } else if q_snap.has_pending_items() {
                (palette.accent_blue_soft, palette.accent_blue)
            } else {
                (palette.bg_recessed, palette.text_secondary)
            };
            let icon_node = div()
                .relative()
                .flex()
                .items_center()
                .justify_center()
                .child(app_icon(AppIcon::Paste, spx(ui_scale, 13.0), q_fg))
                .child(
                    div()
                        .absolute()
                        .top(px(spx(ui_scale, -1.5)))
                        .right(px(spx(ui_scale, -2.0)))
                        .size(px(spx(ui_scale, 4.5)))
                        .rounded(px(999.0))
                        .bg(if recording {
                            palette.accent_amber
                        } else if q_snap.has_pending_items() {
                            palette.accent_blue
                        } else {
                            palette.text_placeholder
                        }),
                )
                .into_any_element();
            let (g_bg, g_fg) = if group_active {
                (palette.accent_blue_soft, palette.accent_blue)
            } else {
                (palette.bg_recessed, palette.text_secondary)
            };
            let batch_active = self.is_dual_batch_mode();
            let (b_bg, b_fg) = if batch_active {
                (palette.accent_blue_soft, palette.accent_blue)
            } else {
                (palette.bg_recessed, palette.text_secondary)
            };
            let cluster = div()
                .flex()
                .items_center()
                .gap(px(btn_gap))
                .flex_shrink_0()
                .child(
                    div()
                        .id("topbar-listening-status-pill")
                        .cursor_pointer()
                        .h(px(ctrl_box_sz))
                        .px(px(spx(ui_scale, 8.5)))
                        .rounded(px(ctrl_r))
                        .bg(pill_bg)
                        .hover(|s| s.opacity(0.88))
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 5.0)))
                        .flex_shrink_0()
                        .on_mouse_down(MouseButton::Left, |_, _, _| {
                            reset_blind_drag_click_guard();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            if !was_blind_drag_consumed() {
                                let _ = this.runtime.toggle_pause();
                                cx.notify();
                            }
                        }))
                        .child(
                            div()
                                .size(px(spx(ui_scale, 6.0)))
                                .rounded(px(999.0))
                                .bg(pill_fg),
                        )
                        .child(
                            div()
                                .text_size(px(spx(ui_scale, 10.5)))
                                .line_height(px(spx(ui_scale, 14.0)))
                                .font_weight(FontWeight::MEDIUM)
                                .text_color(pill_fg)
                                .child(status_text),
                        ),
                )
                .child(recessed_topbar_btn(
                    "topbar-queue-record-btn",
                    ctrl_box_sz,
                    ctrl_r,
                    q_bg,
                    palette,
                    icon_node,
                    cx.listener(|this, _, _, cx| {
                        let _ = this.runtime.toggle_sequential_queue_recording();
                        cx.notify();
                    }),
                ))
                .child(self.render_topbar_lan_drop_btn(ctrl_box_sz, false, ui_scale, palette, cx))
                .child(recessed_topbar_btn(
                    "filter-group-dropdown-btn",
                    ctrl_box_sz,
                    ctrl_r,
                    g_bg,
                    palette,
                    kit_icon(KitIcon::Folder, spx(ui_scale, 13.0), g_fg),
                    cx.listener(|this, _, _, cx| {
                        this.context_menu = None;
                        this.group_popover_open = !this.group_popover_open;
                        cx.notify();
                    }),
                ))
                .child(recessed_topbar_btn(
                    "topbar-batch-manage-btn",
                    ctrl_box_sz,
                    ctrl_r,
                    b_bg,
                    palette,
                    kit_icon(KitIcon::CircleCheck, spx(ui_scale, 13.5), b_fg),
                    cx.listener(|this, _, _, cx| {
                        if !was_blind_drag_consumed() {
                            this.toggle_batch_manage_mode(cx);
                        }
                    }),
                ));
            Some(cluster.into_any_element())
        } else {
            None
        };

        let dual_close_slot: Option<AnyElement> = if show_dual_extras {
            let close_btn = recessed_topbar_btn(
                "btn-close",
                ctrl_box_sz,
                ctrl_r,
                palette.bg_recessed,
                palette,
                app_icon(AppIcon::Close, spx(ui_scale, 11.5), palette.text_muted),
                cx.listener(|this, _, _, cx| {
                    this.request_hide_window(cx);
                }),
            );
            Some(close_btn)
        } else {
            None
        };

        let pinned = self.window_pinned;
        let brand_hovered = self.brand_pin_hovered;
        let brand_pin_slot = div()
            .id("topbar-brand-pin-btn")
            .debug_selector(|| "topbar-brand-pin-btn".to_owned())
            .cursor_pointer()
            .size(px(brand_sz))
            .flex_shrink_0()
            .rounded(px(ctrl_r))
            .when(pinned, |el| {
                el.bg(palette.accent_blue).hover(|s| s.opacity(0.88))
            })
            .when(!pinned && brand_hovered, |el| {
                el.bg(palette.bg_recessed)
                    .hover(|s| s.bg(palette.bg_control_secondary))
            })
            .flex()
            .items_center()
            .justify_center()
            .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                if this.brand_pin_hovered != *hovered {
                    this.brand_pin_hovered = *hovered;
                    cx.notify();
                }
            }))
            .on_mouse_down(MouseButton::Left, |_, _, _| {
                reset_blind_drag_click_guard();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                if !was_blind_drag_consumed() {
                    this.toggle_brand_window_pin(cx);
                }
            }))
            .child(if pinned {
                div()
                    .debug_selector(|| "topbar-brand-pin-active-icon".to_owned())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(kit_icon(
                        KitIcon::Pin,
                        spx(ui_scale, 13.5),
                        palette.accent_on_primary,
                    ))
                    .into_any_element()
            } else if brand_hovered {
                div()
                    .debug_selector(|| "topbar-brand-pin-hover-icon".to_owned())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(kit_icon(
                        KitIcon::Pin,
                        spx(ui_scale, 13.5),
                        palette.text_secondary,
                    ))
                    .into_any_element()
            } else {
                div()
                    .debug_selector(|| "topbar-brand-logo-icon".to_owned())
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(brand_app_icon(brand_sz))
                    .into_any_element()
            });

        div()
            .w_full()
            .h(px(bar_h))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(bar_gap))
            .child(brand_pin_slot)
            .child(
                div()
                    .id("topbar-search-box")
                    .debug_selector(|| "topbar-search-box".to_owned())
                    .flex_1()
                    .min_w_0()
                    .h(px(bar_h))
                    .rounded(px(search_r))
                    .bg(palette.bg_recessed)
                    .pl(px(search_pl))
                    .pr(px(search_pr))
                    .flex()
                    .items_center()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            (this.on_request)(PanelRequest::CloseExternalContextMenu);
                            this.focus_for_trigger(
                                cbx_shell_fsm::SearchFocusTrigger::ExplicitPointerClick,
                                window,
                                cx,
                            );
                        }),
                    )
                    .child(div().mr(px(search_gap)).flex_shrink_0().child(app_icon(
                        AppIcon::Search,
                        search_icon_sz,
                        search_icon_fg,
                    )))
                    .child(
                        div()
                            .debug_selector(|| "topbar-search-input-slot".to_owned())
                            .flex_1()
                            .min_w_0()
                            .text_size(px(search_font_sz))
                            .line_height(px(search_line_h))
                            .child(input_shield(
                                "history-search-shield",
                                Input::new(&self.search_input)
                                    .appearance(false)
                                    .bordered(false)
                                    .focus_bordered(false)
                                    .cleanable(true)
                                    .text_size(px(search_font_sz))
                                    .into_any_element(),
                            )),
                    )
                    .when(!has_query && show_dual_extras, |el| {
                        el.child(drawer_chrome_slot(
                            div().pl(px(search_gap)).child(keycap_pill(
                                search_keycap,
                                KeycapTone::Default,
                                9.5,
                                ui_scale,
                                palette,
                            )),
                            drawer_open,
                            extra_opacity,
                        ))
                    }),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .when_some(dual_left_tools, |el, tools| {
                        el.child(drawer_chrome_slot(
                            div().pr(px(btn_gap)).child(tools),
                            drawer_open,
                            extra_opacity,
                        ))
                    })
                    .child(div().mr(px(btn_gap)).child(recessed_topbar_btn(
                        "btn-compact",
                        ctrl_box_sz,
                        ctrl_r,
                        palette.bg_recessed,
                        palette,
                        app_icon(
                            if slim_visual {
                                AppIcon::ExpandSidebar
                            } else {
                                AppIcon::CollapseSidebar
                            },
                            spx(ui_scale, 13.0),
                            palette.text_secondary,
                        ),
                        cx.listener(|this, _, window, cx| {
                            this.toggle_compact(window, cx);
                        }),
                    )))
                    .child(settings_topbar_icon_btn(
                        "btn-settings",
                        ctrl_box_sz,
                        ctrl_r,
                        spx(ui_scale, 13.0),
                        palette,
                        cx.listener(|this, _, _, _| {
                            (this.on_request)(PanelRequest::OpenSettings);
                        }),
                    ))
                    .when_some(dual_close_slot, |el, close_node| {
                        el.child(drawer_chrome_slot(
                            div().pl(px(btn_gap)).child(close_node),
                            drawer_open,
                            extra_opacity,
                        ))
                    }),
            )
            .into_any_element()
    }

    pub(super) fn render_filter_strip(
        &self,
        ctx: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = ctx.palette;
        let ui_scale = ctx.ui_scale;
        let chrome_font = damped_chrome_font_scale(ctx.font_scale);

        let track_h = spx(ui_scale, (26.0 * chrome_font.max(1.0)).round());
        let track_r = spx(ui_scale, 8.0);
        let track_pad = spx(ui_scale, 2.0);
        let item_gap = spx(ui_scale, 1.0);
        let pill_r = spx(ui_scale, 6.0);
        let font_sz = fpx(ui_scale, chrome_font, 10.0);
        let line_h = fpx(ui_scale, chrome_font, 14.0);

        let tab_count = FilterTab::ALL_FULL.len().max(1) as f32;
        let spring_moving = !self.tab_spring.is_settled();
        let spring_left_ratio =
            (self.tab_spring.position / tab_count).clamp(0.0, 1.0 - 1.0 / tab_count);
        let spring_w_ratio = 1.0 / tab_count;

        div()
            .w_full()
            .h(px(track_h))
            .flex_shrink_0()
            .rounded(px(track_r))
            .bg(palette.bg_surface)
            .p(px(track_pad))
            .child(
                div()
                    .relative()
                    .size_full()
                    .flex()
                    .items_center()
                    .gap(px(item_gap))
                    .when(spring_moving, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left(relative(spring_left_ratio))
                                .w(relative(spring_w_ratio))
                                .rounded(px(pill_r))
                                .bg(palette.bg_subcard)
                                .shadow(palette.segmented_pill_shadows()),
                        )
                    })
                    .children(FilterTab::ALL_FULL.iter().copied().map(|tab| {
                        let active = self.active_tab == tab;
                        let label = crate::t!(tab.i18n_key()).to_string();
                        let show_static_pill = active && !spring_moving;
                        let pill_shadows = palette.segmented_pill_shadows();

                        div()
                            .id(SharedString::from(format!("tab-{}", tab.i18n_key())))
                            .debug_selector(move || format!("tab-{}", tab.i18n_key()))
                            .cursor_pointer()
                            .flex_1()
                            .h_full()
                            .rounded(px(pill_r))
                            .bg(if show_static_pill {
                                palette.bg_subcard
                            } else {
                                gpui_kit::transparent_black()
                            })
                            .when(show_static_pill, |el| el.shadow(pill_shadows))
                            .hover(|s| if active { s } else { s.bg(palette.bg_hover) })
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_size(px(font_sz))
                            .line_height(px(line_h))
                            .font_weight(if active {
                                ui_weight_bold()
                            } else {
                                FontWeight::MEDIUM
                            })
                            .text_color(if active {
                                palette.accent_blue
                            } else {
                                palette.text_muted
                            })
                            .on_mouse_down(MouseButton::Left, |_, _, _| {
                                reset_blind_drag_click_guard();
                            })
                            .on_mouse_up(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    if !is_blind_dragging() && !was_blind_drag_consumed() {
                                        this.switch_filter_tab(tab, cx);
                                    }
                                }),
                            )
                            .child(label)
                    })),
            )
            .into_any_element()
    }

    pub(super) fn render_paste_queue_banner(
        &self,
        slim_visual: bool,
        ui_scale: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let snap = self.runtime.paste_queue_snapshot();
        if !snap.is_active() {
            return None;
        }

        let status_label = if snap.has_pending_items() {
            let (cur, total) = snap.badge_fraction();
            if snap.capture_recording && !slim_visual {
                format!(
                    "{} · {}",
                    crate::t!("queue.status_badge", current = cur, total = total),
                    crate::t!("queue.recording_badge", total = total)
                )
            } else {
                crate::t!("queue.status_badge", current = cur, total = total).into_owned()
            }
        } else {
            crate::t!("queue.recording_badge", total = snap.total).into_owned()
        };

        let rec_label = if snap.capture_recording {
            crate::t!("queue.stop_record").into_owned()
        } else {
            crate::t!("queue.start_record").into_owned()
        };
        let (rec_bg, rec_fg) = if snap.capture_recording {
            (palette.accent_amber_soft, palette.accent_amber_ink)
        } else {
            (palette.bg_subcard, palette.text_secondary)
        };
        let has_pending = snap.has_pending_items();

        Some(
            div()
                .id("history-paste-queue-banner")
                .debug_selector(|| "history-paste-queue-banner".to_owned())
                .w_full()
                .h(px(spx(ui_scale, 26.0)))
                .flex_shrink_0()
                .px(px(spx(ui_scale, 9.0)))
                .rounded(px(spx(ui_scale, 8.0)))
                .bg(palette.accent_blue_soft)
                .flex()
                .items_center()
                .justify_between()
                .gap(px(spx(ui_scale, 6.0)))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 5.5)))
                        .child(
                            div()
                                .size(px(spx(ui_scale, 6.0)))
                                .flex_shrink_0()
                                .rounded(px(999.0))
                                .bg(if snap.capture_recording {
                                    palette.accent_amber
                                } else {
                                    palette.accent_blue
                                }),
                        )
                        .child(
                            div()
                                .flex_1()
                                .min_w_0()
                                .truncate()
                                .font_family(inter_font_family())
                                .text_size(px(spx(ui_scale, 10.0)))
                                .line_height(px(spx(ui_scale, 13.5)))
                                .font_weight(ui_weight_bold())
                                .text_color(palette.accent_blue)
                                .child(status_label),
                        ),
                )
                .child(
                    div()
                        .flex_shrink_0()
                        .flex()
                        .items_center()
                        .gap(px(spx(ui_scale, 4.0)))
                        .child(queue_banner_pill_btn(
                            "queue-banner-record-btn",
                            rec_label,
                            rec_bg,
                            rec_fg,
                            FontWeight::MEDIUM,
                            true,
                            ui_scale,
                            cx.listener(|this, _, _, cx| {
                                let _ = this.runtime.toggle_sequential_queue_recording();
                                cx.notify();
                            }),
                        ))
                        .child(queue_banner_pill_btn(
                            "queue-banner-advance-btn",
                            crate::t!("queue.advance_now").into_owned(),
                            palette.accent_blue,
                            palette.accent_on_primary,
                            ui_weight_bold(),
                            has_pending,
                            ui_scale,
                            cx.listener(move |this, _, _, _| {
                                if has_pending {
                                    (this.on_request)(PanelRequest::AdvancePasteQueue);
                                }
                            }),
                        ))
                        .child(queue_banner_pill_btn(
                            "queue-banner-clear-btn",
                            crate::t!("queue.clear_btn").into_owned(),
                            palette.bg_subcard,
                            palette.text_muted,
                            FontWeight::MEDIUM,
                            true,
                            ui_scale,
                            cx.listener(|this, _, _, cx| {
                                this.runtime.clear_sequential_paste_queue();
                                cx.notify();
                            }),
                        )),
                )
                .into_any_element(),
        )
    }

    pub(super) fn render_footer_bar(
        &self,
        ctx: &PanelChromeCtx<'_>,
        count_text: String,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        let palette = ctx.palette;
        let slim_visual = ctx.slim_visual;
        let is_paused = ctx.is_paused;
        let ui_scale = ctx.ui_scale;
        let use_cmd = primary_modifier_is_command();

        let left_status_text = if !slim_visual && self.is_dual_batch_mode() {
            let sel_n = self.multi_selection.len();
            format!(
                "{} · {}",
                crate::t!("multi_select.selected_count", count = sel_n),
                crate::t!("multi_select.footer_hint")
            )
        } else if is_paused {
            format!("{count_text} · {}", crate::t!("footer.paused"))
        } else if let Some(gid) = self.active_group
            && let Some(group) = self.groups.iter().find(|g| g.id == gid)
        {
            format!(
                "{} · {count_text} · {}",
                group.name,
                crate::t!("groups.filter_active_hint")
            )
        } else if self.dual_click_previews() {
            format!("{count_text} · {}", crate::t!("footer.dual_preview_hint"))
        } else if ctx.is_compact_single_line {
            let raw = crate::t!("footer.slim_compact_hint").to_string();
            let hint = if use_cmd {
                raw
            } else {
                raw.replace('⌘', "^")
            };
            format!("{count_text} · {hint}")
        } else {
            format!("{count_text} · {}", crate::t!("footer.slim_hint"))
        };

        let can_activate = !slim_visual
            && !self.is_dual_batch_mode()
            && !self.is_editing_inline()
            && self
                .active_index
                .and_then(|index| self.rows.get(index))
                .is_some_and(|row| matches!(row, super::RowEntry::Clip(_)));
        let cfg = self.runtime.snapshot_config();
        let will_auto_paste = cfg.paste_mode == cbx_model::PasteActionMode::AutoPaste
            && self.runtime.capabilities().auto_paste
            && self.runtime.current_foreground_target().is_some();
        let activation_label = if will_auto_paste {
            crate::t!("footer.key_paste")
        } else {
            crate::t!("settings.general.paste_copy_short")
        };

        let group_keycap = if use_cmd { "⌘K" } else { "^K" };
        let show_dual_footer_keys =
            (!slim_visual || ctx.in_drawer_transition) && ctx.drawer_open > 0.01;

        div()
            .id("history-footer-drag")
            .w_full()
            .h(px(spx(ui_scale, 18.0)))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .gap(px(spx(ui_scale, 6.0)))
            .child(
                div()
                    .id("footer-status-pill")
                    .when(is_paused, |el| el.cursor_pointer())
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(spx(ui_scale, 4.5)))
                    .on_mouse_down(MouseButton::Left, |_, _, _| {
                        reset_blind_drag_click_guard();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if is_paused && !was_blind_drag_consumed() {
                            let _ = this.runtime.toggle_pause();
                            cx.notify();
                        }
                    }))
                    .when(is_paused, |el| {
                        el.child(
                            div()
                                .size(px(spx(ui_scale, 6.0)))
                                .rounded(px(999.0))
                                .bg(palette.accent_amber)
                                .flex_shrink_0(),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_size(px(spx(ui_scale, 9.5)))
                            .line_height(px(spx(ui_scale, 13.5)))
                            .text_color(palette.text_muted)
                            .child(left_status_text),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap(px(spx(
                        ui_scale,
                        if show_dual_footer_keys { 8.0 } else { 0.0 },
                    )))
                    .when(show_dual_footer_keys, |el| {
                        let dual_keys = div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap(px(spx(ui_scale, 8.0)))
                            .when(can_activate, |el| {
                                el.child(
                                    div()
                                        .id("activate-history-selection")
                                        .cursor_pointer()
                                        .px(px(spx(ui_scale, 5.0)))
                                        .rounded(px(spx(ui_scale, 4.0)))
                                        .bg(palette.accent_blue_soft)
                                        .on_click(cx.listener(move |panel, _, _, cx| {
                                            if !was_blind_drag_consumed() {
                                                panel.activate_selected_with_mode(
                                                    false,
                                                    !will_auto_paste,
                                                    cx,
                                                );
                                            }
                                        }))
                                        .child(footer_keycap_hint(
                                            "↵",
                                            &activation_label,
                                            ui_scale,
                                            palette,
                                        )),
                                )
                            })
                            .child(footer_keycap_hint(
                                "Space",
                                &crate::t!("footer.key_original"),
                                ui_scale,
                                palette,
                            ))
                            .child(footer_keycap_hint(
                                group_keycap,
                                &crate::t!("footer.key_group"),
                                ui_scale,
                                palette,
                            ));
                        if ctx.in_drawer_transition {
                            let est_w = spx(ui_scale, 182.0) * ctx.drawer_open;
                            el.child(
                                div()
                                    .w(px(est_w))
                                    .h_full()
                                    .flex_shrink_0()
                                    .overflow_hidden()
                                    .opacity(ctx.extra_chrome_opacity)
                                    .flex()
                                    .items_center()
                                    .justify_end()
                                    .child(dual_keys),
                            )
                        } else {
                            el.child(dual_keys)
                        }
                    })
                    .child(
                        div()
                            .id("slim-footer-esc-pill")
                            .cursor_pointer()
                            .rounded(px(spx(ui_scale, 4.0)))
                            .bg(palette.bg_control_secondary)
                            .px(px(spx(ui_scale, 5.0)))
                            .py(px(spx(ui_scale, 1.5)))
                            .flex_shrink_0()
                            .font_family(inter_font_family())
                            .text_size(px(spx(ui_scale, 8.8)))
                            .line_height(px(spx(ui_scale, 11.5)))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(palette.text_muted)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.request_hide_window(cx);
                            }))
                            .child("Esc"),
                    ),
            )
            .into_any_element()
    }

    pub(super) fn render_toast_banner(
        &self,
        slim_visual: bool,
        ui_scale: f32,
        body_px: f32,
        palette: &ThemePalette,
        cx: &mut Context<'_, Self>,
    ) -> Option<AnyElement> {
        let banner = self.toast_banner.as_ref()?;
        let ttl = if banner.undoable {
            Duration::from_millis(4000)
        } else {
            Duration::from_millis(2800)
        };
        if banner.shown_at.elapsed() >= ttl {
            return None;
        }
        let undoable = banner.undoable;
        let toast_text = banner.message.clone();
        // High-contrast floating capsule centered above the left list column so it never
        // stretches clumsily across the full width or overlaps the bottom footer hint bar.
        let pill_bg = if palette.is_dark {
            gpui_kit::hsla(0.61, 0.22, 0.23, 0.96)
        } else {
            gpui_kit::hsla(0.61, 0.32, 0.16, 0.95)
        };
        let pill_fg = gpui_kit::hsla(0.0, 0.0, 1.0, 0.96);
        let muted_close_fg = gpui_kit::hsla(0.0, 0.0, 1.0, 0.62);
        let pill = div()
            .id("history-toast-banner")
            .occlude()
            .cursor_pointer()
            .max_w(px(spx(ui_scale, 296.0)))
            .rounded(px(999.0))
            .bg(pill_bg)
            .shadow(palette.popover_shadows())
            .pl(px(spx(ui_scale, 11.0)))
            .pr(px(spx(ui_scale, if undoable { 5.5 } else { 9.0 })))
            .py(px(spx(ui_scale, 4.5)))
            .flex()
            .items_center()
            .gap(px(spx(ui_scale, 7.0)))
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .on_click(cx.listener(|this, _, _, cx| {
                this.toast_banner = None;
                cx.notify();
            }))
            .child(
                div()
                    .size(px(spx(ui_scale, 5.5)))
                    .flex_shrink_0()
                    .rounded(px(999.0))
                    .bg(if undoable {
                        palette.accent_blue
                    } else {
                        palette.accent_green
                    }),
            )
            .child(
                div()
                    .min_w_0()
                    .text_size(px(spx(ui_scale, 10.2)))
                    .line_height(px(spx(ui_scale, 14.0)))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(pill_fg)
                    .truncate()
                    .child(toast_text),
            )
            .when(undoable, |el| {
                el.child(
                    div()
                        .id("history-toast-undo-btn")
                        .cursor_pointer()
                        .flex_shrink_0()
                        .px(px(spx(ui_scale, 8.5)))
                        .py(px(spx(ui_scale, 2.5)))
                        .rounded(px(999.0))
                        .bg(palette.accent_blue)
                        .hover(|s| s.opacity(0.9))
                        .text_size(px(spx(ui_scale, 9.8)))
                        .line_height(px(spx(ui_scale, 13.0)))
                        .font_weight(FontWeight::BOLD)
                        .text_color(palette.accent_on_primary)
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.undo_last_delete(cx);
                        }))
                        .child(crate::t!("toast.undo_btn").to_string()),
                )
            })
            .child(
                div()
                    .id("history-toast-close-btn")
                    .cursor_pointer()
                    .flex_shrink_0()
                    .size(px(spx(ui_scale, 16.0)))
                    .rounded(px(999.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .child(app_icon(AppIcon::Close, spx(ui_scale, 9.0), muted_close_fg)),
            );

        let anchor_col = div()
            .absolute()
            .bottom(px(spx(ui_scale, 34.0)))
            .left(px(body_px))
            .when(slim_visual, |d| d.right(px(body_px)))
            .when(!slim_visual, |d| {
                d.w(px(spx(ui_scale, cbx_model::LayoutSpec::LEFT_LIST_WIDTH)))
            })
            .flex()
            .items_center()
            .justify_center()
            .child(pill);

        Some(anchor_col.into_any_element())
    }
}

fn footer_keycap_hint(key: &str, label: &str, ui_scale: f32, palette: &ThemePalette) -> AnyElement {
    div()
        .flex()
        .items_center()
        .gap(px(spx(ui_scale, 4.0)))
        .child(keycap_pill(
            key,
            KeycapTone::Default,
            9.5,
            ui_scale,
            palette,
        ))
        .child(
            div()
                .text_size(px(spx(ui_scale, 9.5)))
                .line_height(px(spx(ui_scale, 13.0)))
                .text_color(palette.text_muted)
                .child(label.to_owned()),
        )
        .into_any_element()
}

fn recessed_topbar_btn(
    id: &'static str,
    box_sz: f32,
    radius_px: f32,
    bg: Hsla,
    palette: &ThemePalette,
    icon_el: AnyElement,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .cursor_pointer()
        .size(px(box_sz))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .bg(bg)
        .hover(|s| s.bg(palette.bg_control_secondary))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            reset_blind_drag_click_guard();
        })
        .on_click(move |ev, win, cx| {
            if !was_blind_drag_consumed() {
                on_click(ev, win, cx);
            }
        })
        .child(icon_el)
        .into_any_element()
}

fn settings_topbar_icon_btn(
    id: &'static str,
    box_sz: f32,
    radius_px: f32,
    ic_sz: f32,
    palette: &ThemePalette,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .relative()
        .cursor_pointer()
        .size(px(box_sz))
        .flex_shrink_0()
        .rounded(px(radius_px))
        .bg(palette.bg_recessed)
        .hover(|s| s.bg(palette.bg_control_secondary))
        .flex()
        .items_center()
        .justify_center()
        .on_mouse_down(MouseButton::Left, |_, _, _| {
            reset_blind_drag_click_guard();
        })
        .on_click(move |ev, win, cx| {
            if !was_blind_drag_consumed() {
                on_click(ev, win, cx);
            }
        })
        .child(app_icon(AppIcon::Settings, ic_sz, palette.text_secondary))
        .into_any_element()
}

#[expect(
    clippy::too_many_arguments,
    reason = "queue banner pill button binds id, label, colors, weight, enabled state, scale, and click handler"
)]
fn queue_banner_pill_btn(
    id: &'static str,
    label: String,
    bg: Hsla,
    fg: Hsla,
    weight: FontWeight,
    enabled: bool,
    ui_scale: f32,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> AnyElement {
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .when(enabled, |el| el.cursor_pointer().hover(|s| s.opacity(0.88)))
        .when(!enabled, |el| el.opacity(0.42))
        .h(px(spx(ui_scale, 18.5)))
        .px(px(spx(ui_scale, 6.5)))
        .rounded(px(spx(ui_scale, 5.0)))
        .bg(bg)
        .flex()
        .items_center()
        .justify_center()
        .text_size(px(spx(ui_scale, 9.0)))
        .line_height(px(spx(ui_scale, 12.0)))
        .font_weight(weight)
        .text_color(fg)
        .on_mouse_down(MouseButton::Left, |_, _, cx| {
            reset_blind_drag_click_guard();
            cx.stop_propagation();
        })
        .on_click(move |ev, win, cx| {
            cx.stop_propagation();
            if enabled && !was_blind_drag_consumed() {
                on_click(ev, win, cx);
            }
        })
        .child(label)
        .into_any_element()
}
