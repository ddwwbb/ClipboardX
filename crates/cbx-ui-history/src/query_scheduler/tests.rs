use super::*;
use cbx_domain::{ClipKind, ClipSummary, DataRevision, GroupId, SmartSubtype};

fn make_filter(
    tab: FilterTab,
    group: Option<GroupId>,
    query: &str,
    app: Option<&str>,
    limit: usize,
) -> ViewFilterState {
    ViewFilterState {
        active_tab: tab,
        active_group_id: group,
        search_query: query.to_owned(),
        active_app: app.map(str::to_owned),
        limit,
    }
}

fn make_snapshot(
    filter: &ViewFilterState,
    dataset: u64,
    vault: u64,
    privacy: u64,
    proj_rev: u64,
    label: &str,
) -> Arc<HistoryProjection> {
    let mut snap = HistoryProjection::empty();
    snap.confirmed = true;
    snap.dataset_epoch = DatasetEpoch(dataset);
    snap.vault_epoch = VaultEpoch(vault);
    snap.privacy_epoch = PrivacyEpoch(privacy);
    snap.data_revision = DataRevision(proj_rev);
    snap.projection_revision = ProjectionRevision(proj_rev);
    snap.active_tab = filter.active_tab;
    snap.active_group_id = filter.active_group_id;
    snap.search_query = Arc::from(filter.search_query.as_str());
    snap.active_app = filter.active_app.as_deref().map(Arc::from);
    snap.query_limit = filter.limit;
    snap.clips = Arc::from([ClipSummary {
        id: ClipItemId(proj_rev as i64 + 1),
        content_hash: format!("h-{label}"),
        kind: ClipKind::Text,
        subtype: SmartSubtype::Plain,
        detected_lang: None,
        preview_text: label.to_owned(),
        alias: String::new(),
        ocr_text: String::new(),
        thumb_ref: None,
        source_app_name: filter.active_app.clone(),
        is_favorite: false,
        pin_order: None,
        group_id: filter.active_group_id,
        use_count: 1,
        byte_size: label.len() as u64,
        meta_json: "{}".to_owned(),
        created_at_ms: 1_700_000_000_000,
        updated_at_ms: 1_700_000_000_000,
        sync_uuid: format!("u-{label}"),
        derived_text: None,
        has_native_formats: false,
        tags: Vec::new(),
        match_snippet: None,
    }]);
    snap.total_clip_count = 1;
    Arc::new(snap)
}

#[test]
fn counterexample_out_of_order_c_b_a_delivery_across_group_app_and_limit_keeps_only_current_result()
{
    let epochs = (DatasetEpoch(1), VaultEpoch(1), PrivacyEpoch(1));
    let mut coord = SingleFlightQueryCoordinator::new(ViewInstanceId(7));

    let filter_a = make_filter(FilterTab::All, Some(GroupId(1)), "alpha", Some("Code"), 20);
    let filter_b = make_filter(
        FilterTab::Text,
        Some(GroupId(2)),
        "beta",
        Some("Browser"),
        60,
    );
    let filter_c = make_filter(FilterTab::All, None, "gamma", Some("Terminal"), 120);

    // Submit A (in flight), then B (queued in latest_pending), then C (overwrites B in pending).
    let disp_a = coord.submit(filter_a.clone(), epochs, true, None, false);
    assert!(disp_a.is_some());
    let Some(disp_a) = disp_a else { return };
    assert!(
        coord
            .submit(filter_b.clone(), epochs, true, None, false)
            .is_none()
    );
    assert!(
        coord
            .submit(filter_c.clone(), epochs, true, None, false)
            .is_none()
    );

    // B was superseded by C before dispatch; completing A must ignore A's stale snapshot and
    // immediately launch C.
    let snap_a = make_snapshot(&filter_a, 1, 1, 1, 10, "row-A");
    let (dec_a, next_after_a) = coord.complete(
        disp_a.request.query_gen,
        QueryOutcome::Applied(snap_a),
        &filter_c,
        epochs,
    );
    assert_eq!(dec_a, QueryApplyDecision::IgnoreStale);
    let Some(disp_c) = next_after_a else {
        panic!("expected coalesced latest request C to launch next");
    };
    assert_eq!(disp_c.request.filter, filter_c);

    // Complete C cleanly: C is accepted.
    let snap_c = make_snapshot(&filter_c, 1, 1, 1, 12, "row-C");
    let (dec_c, next_after_c) = coord.complete(
        disp_c.request.query_gen,
        QueryOutcome::Applied(Arc::clone(&snap_c)),
        &filter_c,
        epochs,
    );
    assert_eq!(dec_c, QueryApplyDecision::AcceptSnapshot(snap_c));
    assert!(next_after_c.is_none());

    // Replaying late B or late A after C has already applied must be discarded.
    let snap_b = make_snapshot(&filter_b, 1, 1, 1, 11, "row-B");
    let (dec_late_b, _) = coord.complete(
        QueryGeneration(disp_a.request.query_gen.0 + 1),
        QueryOutcome::Applied(snap_b),
        &filter_c,
        epochs,
    );
    assert_eq!(dec_late_b, QueryApplyDecision::IgnoreStale);

    let snap_a_late = make_snapshot(&filter_a, 1, 1, 1, 13, "row-A-late");
    let (dec_late_a, _) = coord.complete(
        disp_a.request.query_gen,
        QueryOutcome::Applied(snap_a_late),
        &filter_c,
        epochs,
    );
    assert_eq!(dec_late_a, QueryApplyDecision::IgnoreStale);

    // Changing only pagination limit, source app, or group makes a mismatched snapshot invalid.
    let filter_d = make_filter(FilterTab::All, None, "gamma", Some("Terminal"), 240);
    let Some(disp_d) = coord.submit(filter_d.clone(), epochs, false, None, false) else {
        panic!("expected D to launch immediately");
    };
    let wrong_limit_snap = make_snapshot(&filter_c, 1, 1, 1, 14, "wrong-limit");
    let (dec_d, _) = coord.complete(
        disp_d.request.query_gen,
        QueryOutcome::Applied(wrong_limit_snap),
        &filter_d,
        epochs,
    );
    assert_eq!(dec_d, QueryApplyDecision::IgnoreStale);
}

#[test]
fn counterexample_rejected_and_compute_failed_outcomes_surface_distinct_errors_without_coalescing()
{
    let epochs = (DatasetEpoch(1), VaultEpoch(1), PrivacyEpoch(1));
    let mut coord = SingleFlightQueryCoordinator::new(ViewInstanceId(9));

    // 1. Enqueue rejection must surface ShowRejected rather than masquerading as compute error.
    let f1 = make_filter(FilterTab::All, None, "q1", None, 120);
    let Some(d1) = coord.submit(f1.clone(), epochs, true, None, false) else {
        return;
    };
    let (dec1, _) = coord.complete(
        d1.request.query_gen,
        QueryOutcome::RejectedNotEnqueued {
            reason: QueryRejectReason::QueueFull,
        },
        &f1,
        epochs,
    );
    assert_eq!(
        dec1,
        QueryApplyDecision::ShowRejected {
            reason: QueryRejectReason::QueueFull,
        }
    );

    // 2. Compute failure must surface ShowComputeFailed with exact message.
    let f2 = make_filter(FilterTab::All, None, "q2", None, 120);
    let Some(d2) = coord.submit(f2.clone(), epochs, true, None, false) else {
        return;
    };
    let (dec2, _) = coord.complete(
        d2.request.query_gen,
        QueryOutcome::ComputeFailed {
            message: "sqlite disk I/O error".to_owned(),
        },
        &f2,
        epochs,
    );
    assert_eq!(
        dec2,
        QueryApplyDecision::ShowComputeFailed {
            message: "sqlite disk I/O error".to_owned(),
        }
    );

    // 3. Epoch revocation during flight must clear rows instead of accepting stale data.
    let f3 = make_filter(FilterTab::All, None, "q3", None, 120);
    let Some(d3) = coord.submit(f3.clone(), epochs, true, None, false) else {
        return;
    };
    let snap3 = make_snapshot(&f3, 1, 1, 1, 20, "row-3");
    let revoked_epochs = (DatasetEpoch(1), VaultEpoch(1), PrivacyEpoch(2));
    let (dec3, _) = coord.complete(
        d3.request.query_gen,
        QueryOutcome::Applied(snap3),
        &f3,
        revoked_epochs,
    );
    assert_eq!(dec3, QueryApplyDecision::ClearRevoked);
}

#[test]
fn property_single_flight_coordinator_bounds_inflight_and_pending_to_one_each_and_stays_monotonic()
{
    let epochs = (DatasetEpoch(1), VaultEpoch(1), PrivacyEpoch(1));
    let mut coord = SingleFlightQueryCoordinator::new(ViewInstanceId(11));

    let first = coord.submit(
        make_filter(FilterTab::All, None, "q0", None, 40),
        epochs,
        true,
        None,
        false,
    );
    assert!(first.is_some());
    let Some(first) = first else { return };

    // Flood 50 rapid filter mutations while the first query is still running.
    let mut last_filter = first.request.filter.clone();
    for i in 1..=50 {
        let f = make_filter(
            FilterTab::All,
            if i % 3 == 0 {
                Some(GroupId(i as i64))
            } else {
                None
            },
            &format!("q{i}"),
            Some("Editor"),
            40 + i,
        );
        last_filter = f.clone();
        assert!(
            coord.submit(f, epochs, true, None, false).is_none(),
            "must never spawn a second concurrent in-flight query"
        );
    }

    // Finishing the first query must ignore its stale result and dispatch only q50.
    let snap0 = make_snapshot(&first.request.filter, 1, 1, 1, 1, "q0");
    let (dec0, next) = coord.complete(
        first.request.query_gen,
        QueryOutcome::Applied(snap0),
        &last_filter,
        epochs,
    );
    assert_eq!(dec0, QueryApplyDecision::IgnoreStale);
    let Some(last) = next else {
        panic!("expected coalesced q50 dispatch");
    };
    assert_eq!(last.request.filter.search_query, "q50");
    assert_eq!(last.request.filter.limit, 90);

    let snap50 = make_snapshot(&last.request.filter, 1, 1, 1, 50, "q50");
    let (dec50, after_last) = coord.complete(
        last.request.query_gen,
        QueryOutcome::Applied(Arc::clone(&snap50)),
        &last_filter,
        epochs,
    );
    assert_eq!(dec50, QueryApplyDecision::AcceptSnapshot(snap50));
    assert!(after_last.is_none());

    // Regression check: a lower projection_revision within the same dataset epoch is rejected.
    let f_next = make_filter(FilterTab::All, None, "q51", None, 90);
    let Some(d_next) = coord.submit(f_next.clone(), epochs, true, None, false) else {
        return;
    };
    let regressed_snap = make_snapshot(&f_next, 1, 1, 1, 49, "regressed");
    let (dec_reg, _) = coord.complete(
        d_next.request.query_gen,
        QueryOutcome::Applied(regressed_snap),
        &f_next,
        epochs,
    );
    assert_eq!(dec_reg, QueryApplyDecision::IgnoreStale);
}

#[test]
fn counterexample_vault_epoch_only_revocation_never_restamps_or_backfills_old_vault_rows() {
    let unlocked_epochs = (DatasetEpoch(1), VaultEpoch(1), PrivacyEpoch(1));
    let locked_epochs = (DatasetEpoch(1), VaultEpoch(2), PrivacyEpoch(1));
    let reunlocked_epochs = (DatasetEpoch(1), VaultEpoch(3), PrivacyEpoch(1));

    // 1. Accounts tab: stale unlocked snapshot arriving after lock OR after lock+re-unlock
    //    must clear vault rows and request refresh, never re-stamping applied_vault_epoch.
    for live in [locked_epochs, reunlocked_epochs] {
        let mut coord = SingleFlightQueryCoordinator::new(ViewInstanceId(31));
        let acc_filter = make_filter(FilterTab::Accounts, None, "Canary", None, 120);
        let Some(disp) = coord.submit(acc_filter.clone(), unlocked_epochs, true, None, false)
        else {
            panic!("expected accounts query dispatch");
        };
        let mut stale = (*make_snapshot(&acc_filter, 1, 1, 1, 10, "unused")).clone();
        stale.vault_unlocked = true;
        let (decision, _) = coord.complete(
            disp.request.query_gen,
            QueryOutcome::Applied(Arc::new(stale)),
            &acc_filter,
            live,
        );
        assert_eq!(decision, QueryApplyDecision::ClearVaultRevokedAndRefresh);
        assert_ne!(
            coord.applied_epochs().1,
            live.1,
            "stale accounts snapshot must never stamp applied_vault_epoch to live epoch"
        );
    }

    // 2. All tab with search query: stale unlocked snapshot strips old vault rows and keeps
    //    valid non-vault clip rows while requesting vault refresh, never re-stamping epoch.
    for live in [locked_epochs, reunlocked_epochs] {
        let mut coord = SingleFlightQueryCoordinator::new(ViewInstanceId(32));
        let all_filter = make_filter(FilterTab::All, None, "Canary", None, 120);
        let Some(disp) = coord.submit(all_filter.clone(), unlocked_epochs, true, None, false)
        else {
            panic!("expected all-tab query dispatch");
        };
        let mut stale = (*make_snapshot(&all_filter, 1, 1, 1, 11, "public-clip")).clone();
        stale.vault_unlocked = true;
        let (decision, _) = coord.complete(
            disp.request.query_gen,
            QueryOutcome::Applied(Arc::new(stale)),
            &all_filter,
            live,
        );
        match decision {
            QueryApplyDecision::AcceptSanitizedNonVault {
                snap,
                refresh_vault,
            } => {
                assert!(refresh_vault);
                assert!(!snap.vault_unlocked);
                assert_eq!(snap.clips.len(), 1);
                assert_eq!(snap.clips[0].preview_text, "public-clip");
            }
            other => panic!("expected AcceptSanitizedNonVault, got {other:?}"),
        }
        assert_ne!(
            coord.applied_epochs().1,
            live.1,
            "stale all-tab snapshot must not claim live vault authorization"
        );
    }
}
