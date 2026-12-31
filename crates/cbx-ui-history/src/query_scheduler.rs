//! Single-flight asynchronous query coordinator for [`HistoryPanel`].
//!
//! Enforces at most one in-flight query and one coalesced latest pending request per view
//! instance, validates full filter coordinates and revocation epochs before applying results,
//! and surfaces enqueue rejections separately from storage/compute failures without any
//! `sync_barrier()` or `Result::or` error coalescing.

mod activation;

use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use cbx_domain::{
    ClipItemId, DatasetEpoch, FilterTab, HistoryProjection, HistoryQueryOutcome as QueryOutcome,
    PrivacyEpoch, ProjectionRevision, QueryGeneration, QueryRejectReason, QueryRequest, VaultEpoch,
    ViewFilterState, ViewInstanceId,
};
use gpui_kit::{Context, px};

use crate::preview_cache::{filter_vault_rows_for_accounts_tab, resolve_anchored_active_index};
use crate::{HistoryPanel, PanelRequest, RowEntry};

static NEXT_VIEW_INSTANCE_ID: AtomicU64 = AtomicU64::new(1);

/// Allocates a process-unique [`ViewInstanceId`] for a history panel instance.
pub(crate) fn allocate_view_instance_id() -> ViewInstanceId {
    ViewInstanceId(NEXT_VIEW_INSTANCE_ID.fetch_add(1, Ordering::Relaxed))
}

fn expected_vault_epoch(filter: &ViewFilterState, epoch: VaultEpoch) -> Option<VaultEpoch> {
    (filter.active_tab == FilterTab::Accounts
        || (filter.search_query.contains("type:")
            && cbx_content::parse_query(&filter.search_query).type_filter
                == Some(FilterTab::Accounts)))
    .then_some(epoch)
}

/// Dispatch envelope paired with UI scroll/anchor preferences for one logical query generation.
#[derive(Debug, Clone)]
pub(crate) struct PendingQueryDispatch {
    pub(crate) request: QueryRequest,
    pub(crate) reset_scroll: bool,
    pub(crate) anchor: Option<ClipItemId>,
    pub(crate) center_on_anchor: bool,
}

/// Deterministic decision produced when a query outcome arrives at the view.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum QueryApplyDecision {
    /// Snapshot matches the latest generation, full filter, all epochs, and monotonic revision.
    AcceptSnapshot(Arc<HistoryProjection>),
    /// Only `VaultEpoch` advanced: non-vault rows remain valid after stripping vault data, and
    /// `refresh_vault` indicates whether a fresh authorized query should be dispatched.
    AcceptSanitizedNonVault {
        snap: Arc<HistoryProjection>,
        refresh_vault: bool,
    },
    /// Vault tab response carried a revoked `VaultEpoch`; clear vault UI and trigger a fresh
    /// authorized query without re-stamping old rows to the new epoch.
    ClearVaultRevokedAndRefresh,
    /// Request was rejected before entering the engine queue.
    ShowRejected { reason: QueryRejectReason },
    /// Engine attempted to evaluate the query and reported a compute or storage error.
    ShowComputeFailed { message: String },
    /// Dataset or privacy epoch advanced; clear rows and caches and require a fresh confirmed query.
    ClearRevoked,
    /// Stale or superseded response; discard without mutating visible UI state.
    IgnoreStale,
}

/// Pure per-view state machine enforcing single-flight execution (`<= 1` in-flight, `<= 1` latest
/// pending) plus strict generation, filter, epoch, and projection-revision monotonicity checks.
#[derive(Debug)]
pub(crate) struct SingleFlightQueryCoordinator {
    view_id: ViewInstanceId,
    latest_gen: u64,
    latest_submitted: Arc<AtomicU64>,
    in_flight: Option<PendingQueryDispatch>,
    latest_pending: Option<PendingQueryDispatch>,
    applied_gen: QueryGeneration,
    applied_filter: Option<ViewFilterState>,
    provisional: bool,
    applied_dataset_epoch: DatasetEpoch,
    applied_vault_epoch: VaultEpoch,
    applied_privacy_epoch: PrivacyEpoch,
    applied_projection_revision: ProjectionRevision,
}

impl SingleFlightQueryCoordinator {
    pub(crate) fn new(view_id: ViewInstanceId) -> Self {
        Self {
            view_id,
            latest_gen: 0,
            latest_submitted: Arc::new(AtomicU64::new(0)),
            in_flight: None,
            latest_pending: None,
            applied_gen: QueryGeneration(0),
            applied_filter: None,
            provisional: false,
            applied_dataset_epoch: DatasetEpoch(0),
            applied_vault_epoch: VaultEpoch(0),
            applied_privacy_epoch: PrivacyEpoch(0),
            applied_projection_revision: ProjectionRevision(0),
        }
    }

    fn advance_generation(&mut self) {
        self.latest_gen = self.latest_gen.saturating_add(1);
        self.latest_submitted
            .store(self.latest_gen, Ordering::Release);
    }

    /// Returns `true` while an asynchronous query is actively running or waiting to run.
    pub(crate) fn has_in_flight(&self) -> bool {
        self.in_flight.is_some() || self.latest_pending.is_some()
    }

    /// Only an initial projection or an identical background refresh may retain a key.
    /// A navigation request can change which row occupies the selected position.
    fn can_confirm_displayed_rows(&self, dispatch: &PendingQueryDispatch) -> bool {
        self.is_provisional()
            || (!dispatch.reset_scroll
                && dispatch.anchor.is_none()
                && !dispatch.center_on_anchor
                && self.applied_filter() == Some(&dispatch.request.filter))
    }

    /// Only an adjacent, identical passive query can confirm a provisional first screen.
    /// Never carry an action through navigation or a chain of superseded generations.
    fn confirmation_dispatch(&self) -> Option<&PendingQueryDispatch> {
        let active = self.in_flight.as_ref()?;
        if !self.can_confirm_displayed_rows(active) {
            return None;
        }
        let Some(next) = &self.latest_pending else {
            return Some(active);
        };
        let a = &active.request;
        let b = &next.request;
        (self.is_provisional()
            && !next.reset_scroll
            && active.anchor.is_none()
            && next.anchor.is_none()
            && !active.center_on_anchor
            && !next.center_on_anchor
            && a.query_gen.0.checked_add(1) == Some(b.query_gen.0)
            && a.filter == b.filter
            && a.expected_dataset_epoch == b.expected_dataset_epoch
            && a.expected_privacy_epoch == b.expected_privacy_epoch
            && a.expected_vault_epoch == b.expected_vault_epoch)
            .then_some(next)
    }

    /// Returns `true` when the currently displayed rows come from a provisional first-screen
    /// fallback that has not yet been confirmed against the full normalized query context.
    pub(crate) const fn is_provisional(&self) -> bool {
        self.provisional
    }

    /// Returns the full normalized filter confirmed by the currently applied snapshot, if any.
    pub(crate) fn applied_filter(&self) -> Option<&ViewFilterState> {
        self.applied_filter.as_ref()
    }

    /// Returns the currently applied monotonic query generation.
    pub(crate) const fn applied_generation(&self) -> QueryGeneration {
        self.applied_gen
    }

    /// Returns the process-unique view instance identifier owning this coordinator.
    pub(crate) const fn view_id(&self) -> ViewInstanceId {
        self.view_id
    }

    /// Returns the `(dataset, vault, privacy)` epochs of the currently rendered snapshot.
    pub(crate) const fn applied_epochs(&self) -> (DatasetEpoch, VaultEpoch, PrivacyEpoch) {
        (
            self.applied_dataset_epoch,
            self.applied_vault_epoch,
            self.applied_privacy_epoch,
        )
    }

    /// Records epochs/revision when a wait-free already-matching snapshot is applied directly.
    pub(crate) fn note_direct_snapshot(
        &mut self,
        snap: &HistoryProjection,
        filter: ViewFilterState,
    ) {
        self.advance_generation();
        self.in_flight = None;
        self.latest_pending = None;
        self.applied_gen = QueryGeneration(self.latest_gen);
        self.applied_filter = Some(filter);
        self.provisional = false;
        self.applied_dataset_epoch = snap.dataset_epoch;
        self.applied_vault_epoch = snap.vault_epoch;
        self.applied_privacy_epoch = snap.privacy_epoch;
        self.applied_projection_revision = snap.projection_revision;
    }

    /// Records epochs when a bounded provisional first-screen projection or safe empty fallback
    /// is applied prior to full-context cold query confirmation.
    pub(crate) fn note_provisional_projection(
        &mut self,
        dataset: DatasetEpoch,
        vault: VaultEpoch,
        privacy: PrivacyEpoch,
        projection_revision: ProjectionRevision,
    ) {
        self.applied_filter = None;
        self.provisional = true;
        self.applied_dataset_epoch = dataset;
        self.applied_vault_epoch = vault;
        self.applied_privacy_epoch = privacy;
        self.applied_projection_revision = projection_revision;
    }

    /// Submits a new normalized filter query for this view.
    ///
    /// Returns `Some(dispatch)` when the caller should spawn the query immediately, or `None` when
    /// an earlier query is already in flight and this request has replaced the single pending slot.
    pub(crate) fn submit(
        &mut self,
        filter: ViewFilterState,
        live_epochs: (DatasetEpoch, VaultEpoch, PrivacyEpoch),
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
    ) -> Option<PendingQueryDispatch> {
        self.advance_generation();
        let expected_vault_epoch = expected_vault_epoch(&filter, live_epochs.1);
        let dispatch = PendingQueryDispatch {
            request: QueryRequest {
                view_id: self.view_id,
                query_gen: QueryGeneration(self.latest_gen),
                filter,
                expected_dataset_epoch: Some(live_epochs.0),
                expected_privacy_epoch: Some(live_epochs.2),
                expected_vault_epoch,
            },
            reset_scroll,
            anchor,
            center_on_anchor,
        };
        if self.in_flight.is_some() {
            self.latest_pending = Some(dispatch);
            None
        } else {
            self.in_flight = Some(dispatch.clone());
            Some(dispatch)
        }
    }

    /// Processes a completed query outcome, validating against both the dispatched filter and
    /// the view's `current_filter` at completion time, returning the UI decision and any
    /// coalesced follow-up dispatch that should launch next.
    pub(crate) fn complete(
        &mut self,
        completed_gen: QueryGeneration,
        outcome: QueryOutcome,
        current_filter: &ViewFilterState,
        live_epochs: (DatasetEpoch, VaultEpoch, PrivacyEpoch),
    ) -> (QueryApplyDecision, Option<PendingQueryDispatch>) {
        let finished_dispatch = if self
            .in_flight
            .as_ref()
            .is_some_and(|d| d.request.query_gen == completed_gen)
        {
            self.in_flight.take()
        } else {
            None
        };

        let next_dispatch = if self.in_flight.is_none() {
            self.latest_pending.take().inspect(|pending| {
                self.in_flight = Some(pending.clone());
            })
        } else {
            None
        };

        // Any response older than the latest submitted generation is strictly stale.
        if completed_gen.0 < self.latest_gen || completed_gen.0 < self.applied_gen.0 {
            return (QueryApplyDecision::IgnoreStale, next_dispatch);
        }

        let Some(dispatch) = finished_dispatch else {
            return (QueryApplyDecision::IgnoreStale, next_dispatch);
        };

        let decision = match outcome {
            QueryOutcome::Stale { .. } => QueryApplyDecision::IgnoreStale,
            QueryOutcome::RejectedNotEnqueued { reason } => {
                self.applied_gen = completed_gen;
                self.applied_filter = None;
                self.provisional = true;
                QueryApplyDecision::ShowRejected { reason }
            }
            QueryOutcome::ComputeFailed { message } => {
                self.applied_gen = completed_gen;
                self.applied_filter = None;
                self.provisional = true;
                QueryApplyDecision::ShowComputeFailed { message }
            }
            QueryOutcome::Revoked {
                dataset_epoch,
                vault_epoch,
                privacy_epoch,
            } => {
                self.applied_gen = completed_gen;
                self.applied_filter = None;
                self.provisional = true;
                self.applied_dataset_epoch = dataset_epoch;
                self.applied_vault_epoch = vault_epoch;
                self.applied_privacy_epoch = privacy_epoch;
                self.applied_projection_revision = ProjectionRevision(0);
                QueryApplyDecision::ClearRevoked
            }
            QueryOutcome::Applied(snap) => {
                if !snap.matches_full_filter(&dispatch.request.filter)
                    || !snap.matches_full_filter(current_filter)
                {
                    QueryApplyDecision::IgnoreStale
                } else if !snap.matches_dataset_and_privacy(live_epochs.0, live_epochs.2) {
                    self.applied_gen = completed_gen;
                    self.applied_filter = None;
                    self.provisional = true;
                    self.applied_dataset_epoch = live_epochs.0;
                    self.applied_vault_epoch = VaultEpoch(0);
                    self.applied_privacy_epoch = live_epochs.2;
                    self.applied_projection_revision = ProjectionRevision(0);
                    QueryApplyDecision::ClearRevoked
                } else if snap.dataset_epoch < self.applied_dataset_epoch
                    || (snap.dataset_epoch == self.applied_dataset_epoch
                        && snap.projection_revision < self.applied_projection_revision)
                {
                    QueryApplyDecision::IgnoreStale
                } else if !snap.matches_vault_epoch(live_epochs.1) {
                    // VaultEpoch advanced (locked, or locked then re-unlocked): never stamp the
                    // stale snapshot with `live_epochs.1` or allow old vault rows into the UI.
                    self.applied_gen = completed_gen;
                    self.applied_dataset_epoch = snap.dataset_epoch;
                    self.applied_vault_epoch = snap.vault_epoch;
                    self.applied_privacy_epoch = snap.privacy_epoch;
                    if dispatch.request.filter.active_tab == FilterTab::Accounts {
                        self.applied_filter = None;
                        self.provisional = true;
                        self.applied_projection_revision = ProjectionRevision(0);
                        QueryApplyDecision::ClearVaultRevokedAndRefresh
                    } else {
                        self.applied_filter = Some(dispatch.request.filter.clone());
                        self.provisional = false;
                        self.applied_projection_revision = snap.projection_revision;
                        let mut stripped = (*snap).clone();
                        stripped.vault_unlocked = false;
                        let refresh_vault = dispatch.request.filter.active_tab == FilterTab::All
                            && !dispatch.request.filter.search_query.trim().is_empty();
                        QueryApplyDecision::AcceptSanitizedNonVault {
                            snap: Arc::new(stripped),
                            refresh_vault,
                        }
                    }
                } else {
                    self.applied_gen = completed_gen;
                    self.applied_filter = Some(dispatch.request.filter.clone());
                    self.provisional = false;
                    self.applied_dataset_epoch = snap.dataset_epoch;
                    self.applied_vault_epoch = snap.vault_epoch;
                    self.applied_privacy_epoch = snap.privacy_epoch;
                    self.applied_projection_revision = snap.projection_revision;
                    QueryApplyDecision::AcceptSnapshot(snap)
                }
            }
        };

        (decision, next_dispatch)
    }
}

impl Drop for SingleFlightQueryCoordinator {
    fn drop(&mut self) {
        self.latest_submitted.store(u64::MAX, Ordering::Release);
    }
}

impl HistoryPanel {
    /// Builds the full normalized [`ViewFilterState`] representing this panel's current query.
    pub(crate) fn current_view_filter(&self) -> ViewFilterState {
        ViewFilterState {
            active_tab: self.active_tab.normalize_for_policy(self.product_policy),
            active_group_id: self.active_group,
            search_query: if self.active_tab == FilterTab::Tokens {
                String::new()
            } else {
                self.search_query.clone()
            },
            active_app: self.ports.capture().last_foreground_app_name(),
            limit: self.fetch_limit,
        }
    }

    /// Returns `true` when the displayed rows are confirmed against the exact current full
    /// normalized filter context (tab, group, search query, source app, and pagination limit)
    /// with no pending search text, in-flight query, provisional projection, or query error.
    pub(crate) fn is_query_settled_for_activation(&self) -> bool {
        self.pending_search_query.is_none()
            && self.list_query_error.is_none()
            && !self.query_coordinator.has_in_flight()
            && !self.query_coordinator.is_provisional()
            && self
                .query_coordinator
                .applied_filter()
                .is_some_and(|applied| *applied == self.current_view_filter())
    }

    pub(super) fn is_waiting_for_confirmed_rows(&self) -> bool {
        !self.first_screen_confirmed && self.query_coordinator.has_in_flight()
    }

    /// Schedules a single-flight asynchronous query for the panel's current filter without ever
    /// blocking the UI thread on `sync_barrier()`.
    pub(crate) fn schedule_single_flight_query(
        &mut self,
        cx: &mut Context<'_, Self>,
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
    ) {
        let filter = self.current_view_filter();
        let live_epochs = self.ports.query().live_epochs();
        let raw_snap = self.ports.query().render_snapshot();
        let snap = self.ports.query().sanitize_stale_snapshot(&raw_snap);

        let first = self.ports.query().first_screen_projection();
        let snap_not_older_than_first = !first.confirmed
            || first.dataset_epoch != live_epochs.0
            || first.privacy_epoch != live_epochs.2
            || snap.projection_revision >= first.projection_revision;
        let snap_not_older_than_applied = !snap.matches_dataset_and_privacy(
            self.query_coordinator.applied_dataset_epoch,
            self.query_coordinator.applied_privacy_epoch,
        ) || snap.projection_revision
            >= self.query_coordinator.applied_projection_revision;

        if !self.query_coordinator.has_in_flight()
            && !self.query_coordinator.is_provisional()
            && snap.confirmed
            && snap.query_error.is_none()
            && snap.matches_full_filter(&filter)
            && snap.matches_dataset_and_privacy(live_epochs.0, live_epochs.2)
            && snap.matches_vault_epoch(live_epochs.1)
            && snap_not_older_than_first
            && snap_not_older_than_applied
        {
            self.query_task = None;
            self.query_coordinator.note_direct_snapshot(&snap, filter);
            self.apply_snapshot_rows(&snap, reset_scroll, anchor, center_on_anchor, cx);
            return;
        }

        self.enqueue_single_flight_query(
            cx,
            filter,
            live_epochs,
            reset_scroll,
            anchor,
            center_on_anchor,
        );
    }

    pub(super) fn enqueue_single_flight_query(
        &mut self,
        cx: &mut Context<'_, Self>,
        filter: ViewFilterState,
        live_epochs: (DatasetEpoch, VaultEpoch, PrivacyEpoch),
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
    ) {
        // Preserve the bound generation when a passive refresh repeats the same request.
        // A new filter, epoch, anchor or explicit scroll reset still supersedes it.
        let q = &self.query_coordinator;
        if let Some(crate::PendingActivation { intent, .. }) = &self.pending_activation
            && let Some(active) = q.confirmation_dispatch()
            && intent.query_gen == active.request.query_gen
            && active.request.filter == filter
            && active.request.expected_dataset_epoch == Some(live_epochs.0)
            && active.request.expected_privacy_epoch == Some(live_epochs.2)
            && active.request.expected_vault_epoch == expected_vault_epoch(&filter, live_epochs.1)
            && active.anchor == anchor
            && active.center_on_anchor == center_on_anchor
            && !reset_scroll
        {
            return;
        }
        self.pending_activation = None;
        if let Some(dispatch) = self.query_coordinator.submit(
            filter,
            live_epochs,
            reset_scroll,
            anchor,
            center_on_anchor,
        ) {
            self.launch_query_dispatch(dispatch, cx);
        }
    }

    /// Executes the current filter query through [`SingleFlightQueryCoordinator`] synchronously
    /// for deterministic headless test hooks without calling `sync_barrier()`.
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn run_single_flight_query_for_test(
        &mut self,
        cx: &mut Context<'_, Self>,
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
    ) {
        let filter = self.current_view_filter();
        let live_epochs = self.ports.query().live_epochs();
        let mut next = self.query_coordinator.submit(
            filter,
            live_epochs,
            reset_scroll,
            anchor,
            center_on_anchor,
        );
        if next.is_none() {
            self.query_task = None;
            let live = self.ports.query().live_epochs();
            let filter = self.current_view_filter();
            let expected_vault_epoch = expected_vault_epoch(&filter, live.1);
            let req = QueryRequest {
                view_id: allocate_view_instance_id(),
                query_gen: QueryGeneration(1),
                filter,
                expected_dataset_epoch: Some(live.0),
                expected_privacy_epoch: Some(live.2),
                expected_vault_epoch,
            };
            let outcome = self.ports.query().execute_query(req);
            if let QueryOutcome::Applied(raw_snap) = outcome {
                let live = self.ports.query().live_epochs();
                let snap = self.ports.query().sanitize_stale_snapshot(&raw_snap);
                if snap.matches_dataset_and_privacy(live.0, live.2)
                    && snap.matches_vault_epoch(live.1)
                    && snap.matches_full_filter(&self.current_view_filter())
                {
                    let cur = self.current_view_filter();
                    self.query_coordinator.note_direct_snapshot(&snap, cur);
                    self.apply_snapshot_rows(&snap, reset_scroll, anchor, center_on_anchor, cx);
                } else {
                    self.clear_revoked_rows(cx);
                }
            }
            return;
        }
        while let Some(dispatch) = next {
            let raw_outcome = self.ports.query().execute_query(dispatch.request.clone());
            let outcome = match raw_outcome {
                QueryOutcome::Applied(snap) => {
                    QueryOutcome::Applied(self.ports.query().sanitize_stale_snapshot(&snap))
                }
                other => other,
            };
            let live = self.ports.query().live_epochs();
            let current_filter = self.current_view_filter();
            let (decision, follow_up) = self.query_coordinator.complete(
                dispatch.request.query_gen,
                outcome,
                &current_filter,
                live,
            );
            self.apply_query_decision(
                decision,
                dispatch.reset_scroll,
                dispatch.anchor,
                dispatch.center_on_anchor,
                cx,
            );
            next = follow_up;
        }
    }

    /// Launches one single-flight background query task and chains any coalesced follow-up on
    /// completion.
    fn launch_query_dispatch(
        &mut self,
        dispatch: PendingQueryDispatch,
        cx: &mut Context<'_, Self>,
    ) {
        let history = self.ports.query();
        let latest_submitted = Arc::clone(&self.query_coordinator.latest_submitted);
        let request = dispatch.request;
        let query_gen = request.query_gen;
        let reset_scroll = dispatch.reset_scroll;
        let anchor = dispatch.anchor;
        let center_on_anchor = dispatch.center_on_anchor;
        self.query_task = Some(cx.spawn(async move |weak, cx| {
            let outcome = cx
                .background_executor()
                .spawn(
                    async move { history.execute_query_while_current(request, latest_submitted) },
                )
                .await;
            let _ = weak.update(cx, |panel, cx| {
                panel.finish_query_dispatch(
                    query_gen,
                    outcome,
                    reset_scroll,
                    anchor,
                    center_on_anchor,
                    cx,
                );
            });
        }));
    }

    /// Applies a completed query outcome through [`SingleFlightQueryCoordinator`], strictly
    /// preserving monotonic generations, full filter matching, and separate error states.
    pub(crate) fn finish_query_dispatch(
        &mut self,
        query_gen: QueryGeneration,
        outcome: QueryOutcome,
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
        cx: &mut Context<'_, Self>,
    ) {
        // Completing the predecessor must not consume an action bound to its queued successor.
        let pending = self.pending_activation.take_if(|pending| pending.intent.query_gen == query_gen).filter(|pending| {
            let intent = &pending.intent;
            pending.target.index(self.active_index).is_some_and(|i| {
                matches!(self.rows.get(i), Some(RowEntry::Clip(row)) if intent.version.matches_summary(row))
            })
        });
        let sanitized_outcome = match outcome {
            QueryOutcome::Applied(snap) => {
                QueryOutcome::Applied(self.ports.query().sanitize_stale_snapshot(&snap))
            }
            other => other,
        };
        let live_epochs = self.ports.query().live_epochs();
        let current_filter = self.current_view_filter();
        let (decision, next_dispatch) = self.query_coordinator.complete(
            query_gen,
            sanitized_outcome,
            &current_filter,
            live_epochs,
        );

        let needs_follow_up_refresh = matches!(
            decision,
            QueryApplyDecision::ClearVaultRevokedAndRefresh
                | QueryApplyDecision::AcceptSanitizedNonVault {
                    refresh_vault: true,
                    ..
                }
        );

        let confirmed = matches!(decision, QueryApplyDecision::AcceptSnapshot(_));
        self.apply_query_decision(decision, reset_scroll, anchor, center_on_anchor, cx);
        if confirmed
            && next_dispatch.is_none()
            && let Some(pending) = pending
        {
            self.confirm_displayed_activation(pending, cx);
        }

        if let Some(next) = next_dispatch {
            self.launch_query_dispatch(next, cx);
        } else if needs_follow_up_refresh {
            let filter = self.current_view_filter();
            let fresh_epochs = self.ports.query().live_epochs();
            if let Some(refresh_dispatch) = self.query_coordinator.submit(
                filter,
                fresh_epochs,
                reset_scroll,
                anchor,
                center_on_anchor,
            ) {
                self.launch_query_dispatch(refresh_dispatch, cx);
            }
        }
    }

    fn apply_query_decision(
        &mut self,
        decision: QueryApplyDecision,
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
        cx: &mut Context<'_, Self>,
    ) {
        match decision {
            QueryApplyDecision::AcceptSnapshot(snap) => {
                self.apply_snapshot_rows(&snap, reset_scroll, anchor, center_on_anchor, cx);
            }
            QueryApplyDecision::AcceptSanitizedNonVault { snap, .. } => {
                self.selected_vault = None;
                self.revealed_vault_secret = None;
                self.vault_ui.reveal_password = false;
                self.vault_ui.confirm_delete_id = None;
                self.apply_snapshot_rows(&snap, reset_scroll, anchor, center_on_anchor, cx);
            }
            QueryApplyDecision::ClearVaultRevokedAndRefresh => {
                self.clear_revoked_rows(cx);
            }
            QueryApplyDecision::ShowRejected { reason } => {
                tracing::warn!(
                    reason = reason.label(),
                    "history query rejected before enqueue"
                );
                self.apply_query_error_state(format!("Query rejected: {}", reason.label()), cx);
            }
            QueryApplyDecision::ShowComputeFailed { message } => {
                tracing::warn!(error = %message, "history query compute failed");
                self.apply_query_error_state(message, cx);
            }
            QueryApplyDecision::ClearRevoked => {
                self.clear_revoked_rows(cx);
            }
            QueryApplyDecision::IgnoreStale => {}
        }
    }

    /// Applies an accepted, revocation-checked [`HistoryProjection`] into visible panel rows while
    /// preserving the anchored [`ClipItemId`] and scroll offset when appropriate.
    pub(crate) fn apply_snapshot_rows(
        &mut self,
        raw_snap: &Arc<HistoryProjection>,
        reset_scroll: bool,
        anchor: Option<ClipItemId>,
        center_on_anchor: bool,
        cx: &mut Context<'_, Self>,
    ) {
        let history = self.ports.query();
        let snap = history.sanitize_stale_snapshot(raw_snap);
        let live_epochs = history.live_epochs();
        let now = std::time::Instant::now();
        self.undo_stack.prune_and_invalidate_at(now, live_epochs);
        if !self.undo_stack.has_valid_at(now, live_epochs)
            && self.toast_banner.as_ref().is_some_and(|b| b.undoable)
        {
            self.toast_banner = None;
        }
        if !snap.matches_dataset_and_privacy(live_epochs.0, live_epochs.2) {
            self.clear_revoked_rows(cx);
            return;
        }
        // Evict any cached preview items whose clip ID or epoch is no longer authorized.
        self.item_cache
            .retain(|id| history.authorize_clip_access(id, live_epochs.0, live_epochs.2));
        self.row_display_cache
            .borrow_mut()
            .retain(|id| history.authorize_clip_access(id, live_epochs.0, live_epochs.2));
        let vault_authorized = snap.vault_unlocked && snap.matches_vault_epoch(live_epochs.1);
        if !vault_authorized {
            self.selected_vault = None;
            self.revealed_vault_secret = None;
            self.vault_ui.reveal_password = false;
            self.vault_ui.confirm_delete_id = None;
        }

        let summon_user_moved = reset_scroll
            && self
                .pending_summon_reset_epoch
                .is_some_and(|ep| ep != self.selection_epoch);
        let effective_reset_scroll = reset_scroll && !summon_user_moved;
        if snap.confirmed {
            self.pending_summon_reset_epoch = None;
        }
        let live_anchor = anchor.or_else(|| {
            (!effective_reset_scroll)
                .then(|| {
                    self.active_index
                        .and_then(|idx| self.rows.get(idx))
                        .and_then(|row| match row {
                            RowEntry::Clip(summary) => Some(summary.id),
                            RowEntry::Vault(_) => None,
                        })
                })
                .flatten()
        });
        let prev_scroll = self.list_state.logical_scroll_top();
        let cfg = self.ports.config().snapshot_config();
        let tab = self.active_tab;
        let query = self.search_query.clone();

        self.pointer_hovered_index = None;
        self.pressed_clip_intent = None;
        self.row_icon_drag = None;
        self.groups = Arc::clone(&snap.groups);
        let vault_unlocked = vault_authorized;
        self.vault_initialized = snap.vault_exists;
        self.vault_has_passphrase = snap.vault_has_passphrase;
        if !vault_unlocked {
            self.revealed_vault_secret = None;
            self.vault_ui.reveal_password = false;
        }

        self.list_invalid_regex = snap.invalid_regex.as_deref().map(str::to_owned);
        self.list_query_error = snap.query_error.as_deref().map(str::to_owned);
        self.first_screen_confirmed = self.list_query_error.is_none() && snap.confirmed;

        let mut combined = Vec::new();
        if self.list_query_error.is_some() {
            self.total_count = 0;
        } else if tab == FilterTab::Accounts {
            if self.product_policy.password_vault_enabled && vault_unlocked {
                let filtered = filter_vault_rows_for_accounts_tab(
                    &self.ports.vault_data().vault_rows_for(&snap),
                    self.vault_ui.active_category_tab,
                    &query,
                    200,
                );
                for entry in filtered {
                    if history.authorize_vault_access(entry.id, live_epochs.0, live_epochs.1) {
                        combined.push(RowEntry::Vault(entry));
                    }
                }
                self.total_count = combined.len() as u64;
            } else {
                self.total_count = 0;
            }
        } else {
            for clip in snap.clips.iter().take(self.fetch_limit) {
                if history.authorize_clip_access(clip.id, live_epochs.0, live_epochs.2) {
                    combined.push(RowEntry::Clip(Box::new(clip.clone())));
                }
            }
            self.total_count = snap.total_clip_count;
        }

        self.replace_rows(combined);
        self.multi_selection.retain_in_rows(&self.rows);
        let row_stride = self.current_list_row_stride(&cfg);
        self.list_state
            .reset_with_uniform_height(self.rows.len(), px(row_stride));
        if !effective_reset_scroll
            && !self.rows.is_empty()
            && (prev_scroll.item_ix > 0 || f32::from(prev_scroll.offset_in_item) > 0.5)
        {
            let mut clamped_scroll = prev_scroll;
            clamped_scroll.item_ix = clamped_scroll.item_ix.min(self.rows.len() - 1);
            self.list_state.scroll_to(clamped_scroll);
        }

        if self.rows.is_empty() {
            self.clear_preview_and_selection_state();
        } else {
            self.active_index =
                resolve_anchored_active_index(&self.rows, self.active_index, live_anchor);
            if center_on_anchor
                && let Some(target_id) = live_anchor
                && let Some(new_idx) = self.active_index.filter(
                    |&ix| matches!(self.rows.get(ix), Some(RowEntry::Clip(s)) if s.id == target_id),
                )
            {
                self.center_timeline_jump_on_index(new_idx, cx);
            }
            let start = if effective_reset_scroll {
                self.active_index.unwrap_or(0)
            } else {
                0
            };
            self.image_load_attempted = None;
            self.image_load_failed = None;
            self.warm_visible_thumbnails(start, cx);
            self.load_preview_entry(cx);
        }
        cx.notify();
    }

    fn apply_query_error_state(&mut self, message: String, cx: &mut Context<'_, Self>) {
        let cfg = self.ports.config().snapshot_config();
        self.list_invalid_regex = None;
        self.list_query_error = Some(message);
        self.first_screen_confirmed = false;
        self.total_count = 0;
        self.clear_rows();
        self.multi_selection.clear();
        let row_stride = self.current_list_row_stride(&cfg);
        self.list_state.reset_with_uniform_height(0, px(row_stride));
        self.clear_preview_and_selection_state();
        cx.notify();
    }

    fn clear_revoked_rows(&mut self, cx: &mut Context<'_, Self>) {
        let cfg = self.ports.config().snapshot_config();
        self.list_invalid_regex = None;
        self.list_query_error = None;
        self.first_screen_confirmed = false;
        self.total_count = 0;
        self.clear_rows();
        self.multi_selection.clear();
        self.item_cache.clear();
        self.row_display_cache.borrow_mut().clear();
        self.undo_stack
            .invalidate_for_epochs(self.ports.query().live_epochs());
        if self.toast_banner.as_ref().is_some_and(|b| b.undoable) {
            self.toast_banner = None;
        }
        self.pressed_clip_intent = None;
        self.row_icon_drag = None;
        self.cancel_all_async_cold_loads();
        let row_stride = self.current_list_row_stride(&cfg);
        self.list_state.reset_with_uniform_height(0, px(row_stride));
        self.clear_preview_and_selection_state();
        cx.notify();
    }

    fn clear_preview_and_selection_state(&mut self) {
        self.active_index = None;
        self.pointer_hovered_index = None;
        self.replace_selected_item(None);
        self.prepared_preview = None;
        self.selected_vault = None;
        self.revealed_vault_secret = None;
        self.vault_ui.reveal_password = false;
        if self.cached_image_full_res {
            for img in self.images.drain_full_image_cache() {
                self.images.enqueue_evicted_gpu_image(img);
            }
        }
        self.replace_cached_image(None, false);
        self.image_load_attempted = None;
        self.image_load_failed = None;
        self.image_viewport.reset();
        if self.is_slim {
            (self.on_request)(PanelRequest::HoverPreview(None));
        }
    }
}

#[cfg(test)]
mod tests;
