//! Root `Render` implementation for [`HistoryPanel`]: assembles the list, right pane, footer,
//! toast banner and modal/popover overlays into the single panel element tree.
//!
//! Moved verbatim from `history/mod.rs`; behavior is unchanged.

use super::*;
use cbx_domain::AppConfig;
use gpui_kit::AnyElement;

/// Per-frame state computed before building the panel element tree.
struct HistoryPreRenderState {
    copied_badge: Option<String>,
    is_paused: bool,
    vault_unlocked: bool,
}

/// Drawer transition and responsive width inputs derived from the current panel state.
struct HistoryDrawerLayout {
    drawer_open: f32,
    is_accounts: bool,
    left_list_width: f32,
    drawer_layout: Option<DrawerLayoutMetrics>,
    slim_visual: bool,
}

/// Paddings, gaps, and computed pane widths for the current render frame.
struct HistoryLayoutMetrics {
    show_right: bool,
    show_slim_locked_vault: bool,
    pad_top: f32,
    pad_bottom: f32,
    body_px: f32,
    outer_gap: f32,
    body_gap: f32,
    effective_win_w: f32,
    right_pane_width: f32,
}

/// Top-level strip and banner elements rendered around the history list.
struct HistoryStrips {
    top_bar: AnyElement,
    filter_strip: AnyElement,
    quick_tag_strip: Option<AnyElement>,
    batch_header_strip: Option<AnyElement>,
    paste_queue_banner: Option<AnyElement>,
    update_banner: Option<AnyElement>,
    list_body: AnyElement,
    footer_bar: AnyElement,
    toast_banner: Option<AnyElement>,
}

/// Modal and popover overlays rendered above the history panel content.
struct HistoryOverlays {
    batch_group_modal: Option<AnyElement>,
    note_group_modal: Option<AnyElement>,
    confirm_clear_modal: Option<AnyElement>,
    color_picker_modal: Option<AnyElement>,
    lan_drop_modal: Option<AnyElement>,
    group_popover_overlay: Option<AnyElement>,
    toolbox_popover_overlay: Option<AnyElement>,
    text_clean_popover_overlay: Option<AnyElement>,
}

/// Elements and layout inputs needed to assemble the left list column.
struct LeftColumnContent<'a> {
    palette: &'a ThemePalette,
    vibrancy: bool,
    ui_scale: f32,
    drawer_layout: Option<DrawerLayoutMetrics>,
    show_right: bool,
    left_list_width: f32,
    filter_strip: AnyElement,
    quick_tag_strip: Option<AnyElement>,
    batch_header_strip: Option<AnyElement>,
    paste_queue_banner: Option<AnyElement>,
    update_banner: Option<AnyElement>,
    list_body: AnyElement,
}

impl Render for HistoryPanel {
    fn render(&mut self, window: &mut Window, cx: &mut Context<'_, Self>) -> impl IntoElement {
        let display_scale = window.scale_factor().max(0.5);
        self.last_display_scale = display_scale;
        self.hover_deadzone.set_display_scale(display_scale);
        let cfg = self.ports.config().snapshot_config();
        let palette = self.palette.clone();
        let ui_scale = cfg.ui_scale_factor();
        if self.active_tab == FilterTab::Tokens && !cfg.portable.tokens_enabled {
            self.switch_filter_tab(FilterTab::All, cx);
        }
        let drawer = self.compute_history_drawer_layout(&cfg, ui_scale);
        if let Some(id) = self.preview_actions_id
            && (self.is_slim
                || drawer.is_accounts
                || self.active_tab == FilterTab::Tokens
                || self.is_dual_batch_mode()
                || !self.is_query_settled_for_activation()
                || self
                    .selected_item
                    .as_ref()
                    .is_none_or(|item| item.summary.id != id))
        {
            self.preview_actions_id = None;
            self.sync_focus_stack();
        }
        if drawer.is_accounts {
            self.ensure_vault_inputs(window, cx);
        } else {
            self.vault_ui.retire_inactive_inputs(window, cx);
        }
        let mut pre =
            self.prepare_history_render(&cfg, drawer.slim_visual, drawer.is_accounts, window, cx);
        let layout = self.compute_history_layout_metrics(
            &cfg,
            ui_scale,
            window,
            &drawer,
            pre.vault_unlocked,
        );

        self.sync_preview_cache_load(layout.show_right, window, cx);
        self.sync_fit_preview(layout.show_right, cx);
        let cached_image = self.selected_item.as_ref().and_then(|item| {
            self.cached_image
                .as_ref()
                .filter(|(cached_id, _)| *cached_id == item.summary.id)
                .map(|(_, img)| img.clone())
        });

        let has_update_badge = self.product_policy.in_app_updater_enabled
            && self.ports.updates().update_status().has_actionable_update();

        let mut right_pane = if layout.show_right || layout.show_slim_locked_vault {
            Some(self.build_right_pane(
                pre.vault_unlocked,
                &cfg,
                layout.right_pane_width,
                cached_image,
                pre.copied_badge.as_deref(),
                &palette,
                cx,
            ))
        } else {
            None
        };

        if pre.vault_unlocked {
            let (dataset, vault, _) = self.ports.query().live_epochs();
            if self.vault_view_epoch != (dataset, vault) {
                self.sync_vault_view_epoch(window, cx);
                pre.vault_unlocked = false;
                right_pane = None;
            }
        }

        let count_text = if drawer.is_accounts {
            cbx_config::t!("vault.count_entries", count = self.total_count).to_string()
        } else {
            cbx_config::t!("search.count_items", count = self.total_count).to_string()
        };

        let chrome = PanelChromeCtx {
            palette: &palette,
            drawer_open: drawer.drawer_open,
            in_drawer_transition: drawer.drawer_layout.is_some(),
            extra_chrome_opacity: drawer
                .drawer_layout
                .map_or(if drawer.slim_visual { 0.0 } else { 1.0 }, |l| {
                    l.extra_chrome_opacity
                }),
            slim_visual: drawer.slim_visual,
            is_accounts: drawer.is_accounts,
            vault_unlocked: pre.vault_unlocked,
            vault_policy: cfg.local.vault_unlock_policy,
            vault_timeout_minutes: cfg.local.vault_timeout_minutes,
            is_paused: pre.is_paused,
            search_focused: self.is_search_focused(window, cx),
            animate: cfg.portable.smooth_collapse_animation && !cx.reduce_motion(),
            mask_sensitive: cfg.portable.mask_sensitive_preview,
            is_compact_single_line: cfg.portable.list_item_style
                == ListItemStyle::CompactSingleLine,
            has_update_badge,
            ui_scale,
            font_scale: cfg.font_scale_factor(),
            left_list_width: drawer
                .drawer_layout
                .map_or(drawer.left_list_width, |l| l.left_w),
            body_gap: layout.body_gap,
            right_width: layout.right_pane_width,
            pad_top: layout.pad_top,
            pad_bottom: layout.pad_bottom,
            body_px: layout.body_px,
            outer_gap: layout.outer_gap,
            vibrancy: cfg.portable.window_vibrancy,
        };

        if self.active_tab == FilterTab::Tokens {
            return self.render_tokens(&chrome, window, cx);
        }
        self.tokens = Default::default();
        let strips =
            self.render_history_strips(&chrome, &layout, count_text, &mut right_pane, window, cx);
        let overlays = self.render_history_overlays(&chrome, &layout, drawer.left_list_width, cx);

        let subform_focused = self.is_subform_focused(window, cx);
        div()
            .id("clipboardx-history-root")
            .track_focus(&self.focus_handle)
            .when(!subform_focused, |el| {
                el.key_context(actions::HISTORY_PANEL_KEY_CONTEXT)
            })
            .on_action(cx.listener(Self::handle_cycle_next_filter_tab))
            .on_action(cx.listener(Self::handle_cycle_prev_filter_tab))
            .capture_key_down(cx.listener(Self::handle_capture_key_down))
            .capture_key_up(cx.listener(|this, _, _, _| this.focused_search_first_key = None))
            .relative()
            .size_full()
            .rounded(px(cbx_domain::LayoutSpec::WINDOW_RADIUS))
            .bg(crate::shared_ui::panel_background(
                &palette,
                chrome.vibrancy,
            ))
            .border_1()
            .border_color(crate::shared_ui::window_inner_hairline(&palette))
            .pt(px(layout.pad_top))
            .pb(px(layout.pad_bottom))
            .px(px(layout.body_px - 1.0))
            .font_family(ui_font_family())
            .text_color(palette.text_primary)
            .flex()
            .flex_col()
            .gap(px(layout.outer_gap))
            .overflow_hidden()
            .child(row_icon_drag_listener(cx))
            .child(strips.top_bar)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .gap(px(layout.body_gap))
                    .child(render_left_list_column(LeftColumnContent {
                        palette: &palette,
                        vibrancy: chrome.vibrancy,
                        ui_scale,
                        drawer_layout: drawer.drawer_layout,
                        show_right: layout.show_right,
                        left_list_width: drawer.left_list_width,
                        filter_strip: strips.filter_strip,
                        quick_tag_strip: strips.quick_tag_strip,
                        batch_header_strip: strips.batch_header_strip,
                        paste_queue_banner: strips.paste_queue_banner,
                        update_banner: strips.update_banner,
                        list_body: strips.list_body,
                    }))
                    .when(layout.show_right, |el| {
                        el.child(render_right_pane_column(drawer.drawer_layout, right_pane))
                    }),
            )
            .child(strips.footer_bar)
            .when_some(strips.toast_banner, |el, banner| el.child(banner))
            .when_some(overlays.batch_group_modal, |el, modal| el.child(modal))
            .when_some(overlays.note_group_modal, |el, modal| el.child(modal))
            .when_some(overlays.confirm_clear_modal, |el, modal| el.child(modal))
            .when_some(overlays.color_picker_modal, |el, modal| el.child(modal))
            .when_some(overlays.lan_drop_modal, |el, modal| el.child(modal))
            .when_some(overlays.group_popover_overlay, |el, overlay| {
                el.child(overlay)
            })
            .when_some(overlays.toolbox_popover_overlay, |el, overlay| {
                el.child(overlay)
            })
            .when_some(self.preview_actions_id, |el, id| {
                el.child(self.render_preview_actions(id, &chrome, cx))
            })
            .when_some(overlays.text_clean_popover_overlay, |el, overlay| {
                el.child(overlay)
            })
            .into_any_element()
    }
}

impl HistoryPanel {
    fn render_preview_actions(
        &self,
        id: ClipItemId,
        chrome: &PanelChromeCtx<'_>,
        cx: &mut Context<'_, Self>,
    ) -> AnyElement {
        use cbx_ui_primitives::{
            AppIcon, KitIcon, app_icon, kit_icon, reset_blind_drag_click_guard,
            was_blind_drag_consumed,
        };
        let palette = chrome.palette;
        let scale = chrome.ui_scale;
        let ink = palette.text_secondary;
        let icon = spx(scale, 15.0);
        let editable = self.selected_item.as_ref().is_some_and(|item| {
            matches!(item.summary.kind, ClipKind::Text | ClipKind::RichText)
                && item.summary.subtype != SmartSubtype::Color
        });
        let mut card = div()
            .id("preview-actions-card")
            .debug_selector(|| "preview-actions-card".to_owned())
            .occlude()
            .absolute()
            .right(px(spx(scale, 24.0)))
            .bottom(px(spx(
                scale,
                DOCK_BOTTOM
                    + crate::preview::estimate_text_action_dock_height_unscaled(
                        chrome.right_width,
                        scale,
                    )
                    + 10.0,
            )))
            .w(px(spx(scale, 184.0)))
            .rounded(px(spx(scale, 11.0)))
            .bg(palette.bg_surface)
            .shadow(palette.popover_shadows())
            .p(px(spx(scale, 5.0)))
            .flex()
            .flex_col()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_down(MouseButton::Right, |_, _, cx| cx.stop_propagation());

        type Action =
            fn(&mut HistoryPanel, ClipItemId, &mut Window, &mut Context<'_, HistoryPanel>);
        let entries: [(_, _, _, _, Action); 4] = [
            (
                "preview-act-pin-screen",
                cbx_config::t!("context_menu.pin_to_screen"),
                app_icon(AppIcon::PinScreen, icon, ink),
                ink,
                |panel, id, _, _| (panel.on_request)(PanelRequest::PinToScreen(id)),
            ),
            (
                "preview-act-alias",
                cbx_config::t!("context_menu.organize_item"),
                kit_icon(KitIcon::Folder, icon, ink),
                ink,
                |panel, _, window, cx| panel.begin_alias_edit(window, cx),
            ),
            (
                "preview-act-edit",
                cbx_config::t!("context_menu.edit_content"),
                app_icon(AppIcon::Edit, icon, ink),
                ink,
                |panel, _, window, cx| panel.begin_content_edit(window, cx),
            ),
            (
                "preview-act-del",
                cbx_config::t!("context_menu.delete"),
                kit_icon(KitIcon::Trash, icon, palette.accent_red_ink),
                palette.accent_red_ink,
                |panel, id, _, cx| panel.delete_clip_with_undo(id, cx),
            ),
        ];
        for (selector, label, glyph, color, action) in entries {
            if selector == "preview-act-edit" && !editable {
                continue;
            }
            card = card.child(
                div()
                    .id(selector)
                    .debug_selector(move || selector.to_owned())
                    .cursor_pointer()
                    .rounded(px(spx(scale, 7.0)))
                    .h(px(spx(scale, 30.0)))
                    .flex()
                    .items_center()
                    .gap(px(spx(scale, 9.0)))
                    .px(px(spx(scale, 9.0)))
                    .text_size(px(spx(scale, 12.0)))
                    .text_color(color)
                    .hover(|s| s.bg(palette.bg_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, _| reset_blind_drag_click_guard())
                    .on_click(cx.listener(move |panel, _, window, cx| {
                        if was_blind_drag_consumed() || panel.preview_actions_id != Some(id) {
                            return;
                        }
                        panel.preview_actions_id = None;
                        panel.sync_focus_stack();
                        if panel.is_query_settled_for_activation()
                            && panel
                                .selected_item
                                .as_ref()
                                .is_some_and(|item| item.summary.id == id)
                        {
                            action(panel, id, window, cx);
                        }
                        cx.notify();
                    }))
                    .child(glyph)
                    .child(label.into_owned()),
            );
        }
        let dismiss = |panel: &mut Self,
                       _: &gpui_kit::MouseDownEvent,
                       _: &mut Window,
                       cx: &mut Context<'_, Self>| {
            panel.preview_actions_id = None;
            panel.sync_focus_stack();
            cx.notify();
        };
        crate::shared_ui::dismissible_popover_backdrop(
            "preview-actions-backdrop",
            card,
            cx.listener(dismiss),
            cx.listener(dismiss),
        )
    }

    /// Runs per-frame GPU, spring, preview textarea, toast, and locked-vault synchronization.
    fn prepare_history_render(
        &mut self,
        cfg: &AppConfig,
        slim_visual: bool,
        is_accounts: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) -> HistoryPreRenderState {
        self.images.flush_evicted_gpu_images(Some(window), cx);
        self.step_tab_spring_frame(
            cfg.portable.smooth_collapse_animation && !cx.reduce_motion(),
            window,
            cx,
        );
        self.sync_search_placeholder_for_tab(false, window, cx);

        if !slim_visual
            && !is_accounts
            && self.content_editing_id.is_none()
            && let (Some(item), Some(prep)) = (&self.selected_item, &self.prepared_preview)
            && matches!(item.summary.kind, ClipKind::Text | ClipKind::RichText)
        {
            let text_opt = if cfg.portable.mask_sensitive_preview
                && self.revealed_sensitive_id != Some(item.summary.id)
                && let Some(sens) = prep.semantic.sensitive.as_ref()
            {
                Some(sens.masked_preview.as_str())
            } else {
                match item.summary.subtype {
                    SmartSubtype::Plain => Some(prep.plain_truncated.as_str()),
                    SmartSubtype::Code | SmartSubtype::Json => Some(prep.code_visible.as_str()),
                    _ => None,
                }
            };
            if let Some(text) = text_opt {
                let sig = (item.summary.id, preview_text_fingerprint(text), text.len());
                if self.last_synced_preview_sig != Some(sig) {
                    self.last_synced_preview_sig = Some(sig);
                    let bounded = clamp_textarea_preview_text(text);
                    sync_readonly_textarea(&self.preview_textarea, &bounded, window, cx);
                }
            }
        }

        if self
            .lan_drop
            .as_ref()
            .is_some_and(LanDropModalState::has_pending_received)
        {
            let weak = cx.weak_entity();
            cx.defer(move |cx| {
                let _ = weak.update(cx, |this, cx| {
                    let _ = this.sync_lan_drop_received(cx);
                });
            });
        }
        self.sync_cached_highlight_matcher();
        self.sync_pending_toast(cx);
        let copied_badge = self.current_copied_label();
        let is_paused = self.ports.capture().is_paused();
        self.sync_vault_view_epoch(window, cx);
        let vault_unlocked = self.ports.query().render_snapshot().vault_unlocked;
        if !vault_unlocked
            && (self.vault_ui.editor_open
                || self.selected_vault.is_some()
                || self.revealed_vault_secret.is_some()
                || self.has_vault_rows)
        {
            self.selected_vault = None;
            self.revealed_vault_secret = None;
            self.vault_ui.clear_sensitive_editor(window, cx);
            if is_accounts {
                self.clear_rows();
                self.total_count = 0;
                self.active_index = None;
            } else {
                let filtered: Vec<RowEntry> = self
                    .rows
                    .iter()
                    .filter(|r| !matches!(r, RowEntry::Vault(_)))
                    .cloned()
                    .collect();
                self.replace_rows(filtered);
                if let Some(idx) = self.active_index
                    && idx >= self.rows.len()
                {
                    self.active_index = self.rows.len().checked_sub(1);
                }
            }
            let stride = self.current_list_row_stride(cfg);
            self.list_state
                .reset_with_uniform_height(self.rows.len(), px(stride));
            if self.is_slim {
                (self.on_request)(PanelRequest::HoverPreview(None));
            }
        }
        HistoryPreRenderState {
            copied_badge,
            is_paused,
            vault_unlocked,
        }
    }

    /// Computes drawer transition geometry and the responsive left/right column split.
    fn compute_history_drawer_layout(&self, cfg: &AppConfig, ui_scale: f32) -> HistoryDrawerLayout {
        let drawer_open = self
            .drawer_transition
            .map_or(if self.is_slim { 0.0 } else { 1.0 }, |dt| {
                dt.open.clamp(0.0, 1.0)
            });
        let is_accounts = self.active_tab == FilterTab::Accounts;
        let left_list_width = if is_accounts {
            cfg.scaled_vault_left_list_width()
        } else {
            cfg.scaled_left_list_width()
        };
        let drawer_layout = self
            .drawer_transition
            .map(|dt| compute_drawer_layout(dt, left_list_width, ui_scale));
        let slim_visual = if self.drawer_transition.is_some() {
            drawer_open < 0.5
        } else {
            self.is_slim
        };
        HistoryDrawerLayout {
            drawer_open,
            is_accounts,
            left_list_width,
            drawer_layout,
            slim_visual,
        }
    }

    /// Resolves paddings, gaps, pane visibility, and right pane width for this frame.
    fn compute_history_layout_metrics(
        &mut self,
        cfg: &AppConfig,
        ui_scale: f32,
        window: &Window,
        drawer: &HistoryDrawerLayout,
        vault_unlocked: bool,
    ) -> HistoryLayoutMetrics {
        let show_right = drawer
            .drawer_layout
            .map_or(!self.is_slim, |l| l.show_right_drawer);
        let show_slim_locked_vault =
            !show_right && drawer.slim_visual && drawer.is_accounts && !vault_unlocked;

        let pad_top = drawer
            .drawer_layout
            .map_or(spx(ui_scale, PANEL_TOP), |l| l.pad_top);
        let pad_bottom = drawer
            .drawer_layout
            .map_or(spx(ui_scale, 9.0), |l| l.pad_bottom);
        let body_px = drawer
            .drawer_layout
            .map_or(spx(ui_scale, 10.0), |l| l.body_px);
        let outer_gap = drawer
            .drawer_layout
            .map_or(spx(ui_scale, PANEL_GAP), |l| l.outer_gap);
        let body_gap = drawer.drawer_layout.map_or(
            if show_right {
                spx(ui_scale, cbx_domain::LayoutSpec::DUAL_COLUMN_GAP)
            } else {
                0.0
            },
            |l| l.body_gap,
        );

        let raw_win_w =
            (f32::from(window.viewport_size().width) - window_shadow_margin() * 2.0).round();
        let raw_win_h =
            (f32::from(window.viewport_size().height) - window_shadow_margin() * 2.0).round();
        let effective_win_w = if raw_win_w >= 200.0 {
            raw_win_w
        } else if drawer.slim_visual {
            cfg.effective_slim_width()
        } else {
            cfg.effective_dual_width()
        };
        let effective_win_h = if raw_win_h >= 200.0 {
            raw_win_h
        } else {
            cfg.effective_window_height()
        };
        let right_pane_width = if let Some(layout) = drawer.drawer_layout {
            layout.target_right_w
        } else if show_right {
            (effective_win_w - body_px * 2.0 - drawer.left_list_width - body_gap).max(160.0)
        } else {
            (effective_win_w - body_px * 2.0).max(160.0)
        };
        self.last_panel_height = effective_win_h;
        HistoryLayoutMetrics {
            show_right,
            show_slim_locked_vault,
            pad_top,
            pad_bottom,
            body_px,
            outer_gap,
            body_gap,
            effective_win_w,
            right_pane_width,
        }
    }

    /// Loads or refreshes the cached image preview for the selected clip when needed.
    fn sync_preview_cache_load(
        &mut self,
        show_right: bool,
        window: &mut Window,
        cx: &mut Context<'_, Self>,
    ) {
        let want_tier =
            resolve_image_preview_load_tier(self.is_slim, self.image_viewport.actual_size);
        let want_full_image = want_tier == ImagePreviewLoadTier::FullResolutionOnDemand;
        if show_right
            && self.preview_load_task.is_none()
            && self.preview_load_error.is_none()
            && (self.selected_item.is_none()
                || !self.selected_item_hydrated
                || self.selected_item.as_ref().is_some_and(|item| {
                    self.image_load_attempted != Some((item.summary.id, want_tier))
                        && self.clip_shows_image_canvas(item.summary.id, item.summary.kind)
                        && (self
                            .cached_image
                            .as_ref()
                            .is_none_or(|(cid, _)| *cid != item.summary.id)
                            || self.cached_image_full_res != want_full_image)
                }))
        {
            self.load_preview_entry(cx);
        }
        self.images.flush_evicted_gpu_images(Some(window), cx);
        self.schedule_deferred_allocator_trim_if_needed(cx);
    }

    /// Renders the top bar, filter strips, banners, history list, footer, and toast.
    fn render_history_strips(
        &mut self,
        chrome: &PanelChromeCtx<'_>,
        layout: &HistoryLayoutMetrics,
        count_text: String,
        right_pane: &mut Option<AnyElement>,
        window: &Window,
        cx: &mut Context<'_, Self>,
    ) -> HistoryStrips {
        let palette = chrome.palette;
        let ui_scale = chrome.ui_scale;
        let slim_visual = chrome.slim_visual;
        let is_accounts = chrome.is_accounts;
        let top_bar = self.render_top_bar(chrome, cx);
        let filter_strip = self.render_filter_strip(chrome, cx);
        let quick_tag_strip =
            self.render_quick_tag_filter_strip(slim_visual, is_accounts, ui_scale, palette, cx);
        let batch_header_strip =
            self.render_batch_manage_header_strip(slim_visual, is_accounts, ui_scale, palette, cx);
        let paste_queue_banner = self.render_paste_queue_banner(slim_visual, ui_scale, palette, cx);
        let update_banner = self.render_update_banner(slim_visual, ui_scale, palette, cx);
        let list_body = if layout.show_slim_locked_vault {
            right_pane
                .take()
                .unwrap_or_else(|| div().into_any_element())
        } else {
            self.render_history_list(chrome, cx)
        };
        let footer_bar = self.render_footer_bar(chrome, count_text, cx);
        let toast_banner = self.render_toast_banner(chrome, layout.body_px, window, cx);
        HistoryStrips {
            top_bar,
            filter_strip,
            quick_tag_strip,
            batch_header_strip,
            paste_queue_banner,
            update_banner,
            list_body,
            footer_bar,
            toast_banner,
        }
    }

    /// Renders modal dialogs and popover overlays shown above the panel content.
    fn render_history_overlays(
        &mut self,
        chrome: &PanelChromeCtx<'_>,
        layout: &HistoryLayoutMetrics,
        left_list_width: f32,
        cx: &mut Context<'_, Self>,
    ) -> HistoryOverlays {
        let palette = chrome.palette;
        let ui_scale = chrome.ui_scale;
        let slim_visual = chrome.slim_visual;
        HistoryOverlays {
            batch_group_modal: self.render_batch_group_modal(ui_scale, palette, cx),
            note_group_modal: self.render_note_and_group_modal(ui_scale, palette, cx),
            confirm_clear_modal: self.render_confirm_clear_modal(ui_scale, palette, cx),
            color_picker_modal: self.render_color_picker_modal(ui_scale, palette, cx),
            lan_drop_modal: self.render_lan_drop_modal(ui_scale, palette, cx),
            group_popover_overlay: self.render_group_popover_overlay(
                slim_visual,
                ui_scale,
                palette,
                cx,
            ),
            toolbox_popover_overlay: self.render_toolbox_popover_overlay(
                slim_visual,
                ui_scale,
                palette,
                cx,
            ),
            text_clean_popover_overlay: self.render_text_clean_popover_overlay(
                slim_visual,
                layout.effective_win_w,
                left_list_width,
                layout.body_px,
                layout.body_gap,
                layout.right_pane_width,
                ui_scale,
                palette,
                cx,
            ),
        }
    }
}

fn row_icon_drag_listener(cx: &mut Context<'_, HistoryPanel>) -> impl IntoElement {
    let weak_move = cx.weak_entity();
    let weak_up = cx.weak_entity();
    canvas(
        |_, _, _| (),
        move |_, _, window, _| {
            let weak_move = weak_move.clone();
            window.on_mouse_event(move |ev: &MouseMoveEvent, phase, window, cx| {
                if !phase.capture() {
                    return;
                }
                let scale = window.scale_factor().max(0.5);
                let _ = weak_move.update(cx, |this, cx| {
                    this.observe_window_pointer_move(ev.position, scale);
                    if this.row_icon_drag.is_some() {
                        this.handle_row_icon_drag_move(ev, window, cx);
                    }
                });
            });
            let weak_up = weak_up.clone();
            window.on_mouse_event(move |ev: &MouseUpEvent, phase, window, cx| {
                if !phase.capture() || ev.button != MouseButton::Left {
                    return;
                }
                let _ = weak_up.update(cx, |this, cx| {
                    if this.row_icon_drag.is_some() {
                        this.handle_row_icon_drag_end(ev, window, cx);
                    }
                });
            });
        },
    )
    .absolute()
    .size(px(0.0))
}

fn render_left_list_column(content: LeftColumnContent<'_>) -> AnyElement {
    let LeftColumnContent {
        palette,
        vibrancy,
        ui_scale,
        drawer_layout,
        show_right,
        left_list_width,
        filter_strip,
        quick_tag_strip,
        batch_header_strip,
        paste_queue_banner,
        update_banner,
        list_body,
    } = content;
    let card = crate::shared_ui::history_pane_surface(palette, vibrancy, ui_scale)
        .debug_selector(|| "history-list-surface".to_owned())
        .flex()
        .flex_col()
        .child(filter_strip)
        .when_some(quick_tag_strip, |el, strip| {
            el.child(
                div()
                    .px(px(spx(ui_scale, 4.0)))
                    .pt(px(spx(ui_scale, 4.0)))
                    .child(strip),
            )
        })
        .when_some(batch_header_strip, |el, strip| {
            el.child(
                div()
                    .px(px(spx(ui_scale, 4.0)))
                    .pt(px(spx(ui_scale, 4.0)))
                    .child(strip),
            )
        })
        .when_some(paste_queue_banner, |el, banner| {
            el.child(
                div()
                    .px(px(spx(ui_scale, 4.0)))
                    .pt(px(spx(ui_scale, 4.0)))
                    .child(banner),
            )
        })
        .when_some(update_banner, |el, banner| {
            el.child(
                div()
                    .px(px(spx(ui_scale, 4.0)))
                    .pt(px(spx(ui_scale, 4.0)))
                    .child(banner),
            )
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .w_full()
                .p(px(spx(ui_scale, 4.0)))
                .overflow_hidden()
                .child(list_body),
        );
    div()
        .when_some(drawer_layout, |el, layout| {
            el.w(px(layout.left_w)).flex_shrink_0()
        })
        .when(drawer_layout.is_none() && show_right, |el| {
            el.w(px(left_list_width)).flex_shrink_0()
        })
        .when(drawer_layout.is_none() && !show_right, |el| {
            el.flex_1().min_w_0()
        })
        .h_full()
        .overflow_hidden()
        .child(card)
        .into_any_element()
}

fn render_right_pane_column(
    drawer_layout: Option<DrawerLayoutMetrics>,
    right_pane: Option<AnyElement>,
) -> AnyElement {
    if let Some(layout) = drawer_layout {
        div()
            .w(px(layout.right_viewport_w))
            .flex_shrink_0()
            .h_full()
            .overflow_hidden()
            .when_some(right_pane, |d, pane| {
                d.child(
                    div()
                        .relative()
                        .left(px(layout.right_slide_x))
                        .w(px(layout.target_right_w))
                        .h_full()
                        .flex_shrink_0()
                        .opacity(layout.right_opacity)
                        .child(pane),
                )
            })
            .into_any_element()
    } else {
        div()
            .flex_1()
            .min_w_0()
            .h_full()
            .overflow_hidden()
            .when_some(right_pane, |d, pane| d.child(pane))
            .into_any_element()
    }
}
