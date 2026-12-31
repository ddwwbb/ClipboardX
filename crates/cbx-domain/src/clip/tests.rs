use super::*;

#[test]
fn clip_kind_roundtrip() {
    for kind in [
        ClipKind::Text,
        ClipKind::RichText,
        ClipKind::Image,
        ClipKind::Files,
    ] {
        assert_eq!(ClipKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(ClipKind::parse("unknown"), None);
}

#[test]
fn filter_tabs_define_unified_eight_tab_track() {
    assert_eq!(FilterTab::ALL_FULL.len(), 8);
    assert_eq!(FilterTab::ALL_FULL[1], FilterTab::Favorites);
}

#[test]
fn lite_filter_tabs_skip_accounts_and_color_in_both_directions() {
    use FilterTab::{Accounts, All, Code, Color};
    let lite = crate::ProductPolicy::LITE;
    let full = crate::ProductPolicy::FULL;
    let visible = FilterTab::visible_tabs(lite);
    assert_eq!(
        visible.iter().map(|tab| tab.i18n_key()).collect::<Vec<_>>(),
        [
            "filter.all",
            "filter.favorites",
            "filter.text",
            "filter.image",
            "filter.code",
            "filter.files",
            "filter.tokens"
        ]
    );
    for hidden in [Accounts, Color] {
        assert!(!hidden.is_enabled(lite));
        assert_eq!(hidden.normalize_for_policy(lite), All);
        assert!(hidden.is_enabled(full));
    }
    for (index, &tab) in visible.iter().enumerate() {
        let next = visible[(index + 1) % visible.len()];
        assert_eq!(tab.display_index(lite), index);
        assert_eq!(tab.next_for_policy(lite), next);
        assert_eq!(next.prev_for_policy(lite), tab);
    }
    assert_eq!(Code.next_for_policy(full), Color);
}

#[test]
fn counterexample_unknown_code_language_does_not_label_as_rust() {
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, Some("rust")),
        ("RS", BadgeTone::Purple)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, None),
        ("CODE", BadgeTone::Purple)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, Some("kotlin")),
        ("CODE", BadgeTone::Purple)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, Some("cpp")),
        ("CODE", BadgeTone::Purple)
    );
}

#[test]
fn property_resolve_clip_badge_never_emits_rust_label_for_non_rust_languages() {
    for lang in [
        None,
        Some(""),
        Some("c"),
        Some("cpp"),
        Some("java"),
        Some("kotlin"),
        Some("swift"),
        Some("ruby"),
        Some("php"),
        Some("zig"),
        Some("unknown"),
    ] {
        let (label, _) = resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, lang);
        assert_ne!(label, "RS", "non-Rust language {lang:?} must not label RS");
        assert_eq!(label, "CODE");
    }
}

#[test]
fn counterexample_classic_badges_assign_vibrant_category_tones_without_grey_slate() {
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Plain, None),
        ("TXT", BadgeTone::Blue)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::RichText, SmartSubtype::Plain, None),
        ("RTF", BadgeTone::Blue)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Files, SmartSubtype::Plain, None),
        ("FIL", BadgeTone::Amber)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Image, SmartSubtype::Plain, None),
        ("IMG", BadgeTone::Green)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Color, None),
        ("HEX", BadgeTone::Red)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Base64, None),
        ("B64", BadgeTone::Purple)
    );
    assert_eq!(
        resolve_clip_badge(ClipKind::Text, SmartSubtype::Code, Some("bash")),
        ("SH", BadgeTone::Ink)
    );
    assert_eq!(FilterTab::Text.semantic_tone(), Some(BadgeTone::Blue));
    assert_eq!(FilterTab::Image.semantic_tone(), Some(BadgeTone::Green));
    assert_eq!(FilterTab::Files.semantic_tone(), Some(BadgeTone::Amber));
    assert_eq!(FilterTab::Code.semantic_tone(), Some(BadgeTone::Purple));
    assert_eq!(FilterTab::Color.semantic_tone(), Some(BadgeTone::Red));
    assert_eq!(FilterTab::Accounts.semantic_tone(), Some(BadgeTone::Purple));
    assert_eq!(FilterTab::All.semantic_tone(), None);
}

#[test]
fn property_resolve_clip_badge_never_falls_back_to_grey_slate_across_all_types() {
    let kinds = [
        ClipKind::Text,
        ClipKind::RichText,
        ClipKind::Image,
        ClipKind::Files,
    ];
    let subtypes = [
        SmartSubtype::Plain,
        SmartSubtype::Color,
        SmartSubtype::Url,
        SmartSubtype::Json,
        SmartSubtype::Code,
        SmartSubtype::Timestamp,
        SmartSubtype::Base64,
        SmartSubtype::Jwt,
    ];
    let langs = [
        None,
        Some("rust"),
        Some("sql"),
        Some("postgres"),
        Some("sh"),
        Some("powershell"),
        Some("python"),
        Some("ts"),
        Some("js"),
        Some("go"),
        Some("html"),
        Some("yaml"),
        Some("unknown"),
    ];

    for kind in kinds {
        for subtype in subtypes {
            for lang in langs {
                let (label, tone) = resolve_clip_badge(kind, subtype, lang);
                assert!(!label.is_empty());
                assert_ne!(
                    tone,
                    BadgeTone::Slate,
                    "classic badge for ({kind:?}, {subtype:?}, {lang:?}) must not degrade to grey Slate"
                );
            }
        }
    }
    for (idx, tone) in BadgeTone::ALL.iter().enumerate() {
        assert_eq!(tone.index(), idx);
    }
}

#[test]
fn vault_entry_projects_password_and_totp_free_row_meta() {
    let entry = VaultEntry {
        id: VaultEntryId(7),
        title: "GitHub".to_owned(),
        username: "dev@example.com".to_owned(),
        password: "super-secret-password".to_owned(),
        login_url: "https://github.com/login".to_owned(),
        category: VaultCategory::Work,
        totp_secret: "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ".to_owned(),
        note: "work".to_owned(),
        auto_submit: true,
        pinyin_index: "github".to_owned(),
        updated_at_ms: 1234,
    };
    let meta = entry.to_row_meta();
    assert_eq!(meta.id, VaultEntryId(7));
    assert_eq!(meta.title, "GitHub");
    assert_eq!(meta.username, "dev@example.com");
    assert_eq!(meta.login_url, "https://github.com/login");
    assert_eq!(meta.category, VaultCategory::Work);
    assert!(meta.has_totp);
    assert!(VaultFilterTab::All.matches(meta.category));
    assert!(VaultFilterTab::Work.matches(meta.category));
    assert!(!VaultFilterTab::Server.matches(meta.category));

    let secret = entry.to_secret_detail();
    assert_eq!(secret.password, "super-secret-password");
    assert_eq!(secret.totp_secret, "GEZDGNBVGY3TQOJQGEZDGNBVGY3TQOJQ");
}

#[test]
fn normalize_source_window_title_strips_app_suffixes_dedups_and_truncates_utf8() {
    assert_eq!(
        normalize_source_window_title(
            Some("Issue #12 · GXSZone/ClipboardX - Google Chrome"),
            Some("chrome.exe"),
        )
        .as_deref(),
        Some("Issue #12 · GXSZone/ClipboardX")
    );
    assert_eq!(
        normalize_source_window_title(
            Some("README.md - ClipboardX - Visual Studio Code"),
            Some("Code"),
        )
        .as_deref(),
        Some("README.md - ClipboardX")
    );
    assert_eq!(
        normalize_source_window_title(
            Some("设计评审文档 - 个人 - Microsoft\u{200B} Edge"),
            Some("msedge.exe"),
        )
        .as_deref(),
        Some("设计评审文档")
    );
    // Redundant pure-app titles collapse to `None`.
    assert_eq!(
        normalize_source_window_title(Some("Visual Studio Code"), Some("Code")),
        None
    );
    assert_eq!(
        normalize_source_window_title(Some("Google Chrome"), Some("Google Chrome")),
        None
    );
    assert_eq!(
        normalize_source_window_title(Some("Terminal"), Some("terminal.exe")),
        None
    );
    assert_eq!(
        normalize_source_window_title(Some("  \u{200B}\r\n  "), Some("App")),
        None
    );

    // Long CJK + ASCII titles truncate safely within `MAX_SOURCE_WINDOW_TITLE_CHARS`.
    let long = "超长标题测试".repeat(30);
    let cleaned = normalize_source_window_title(Some(&long), Some("Browser"));
    assert!(cleaned.is_some());
    if let Some(title) = cleaned {
        assert!(title.chars().count() <= MAX_SOURCE_WINDOW_TITLE_CHARS);
        assert!(title.ends_with('…'));
    }
}

#[test]
fn property_clip_summary_same_persisted_state_detects_every_field_mutation_except_match_snippet() {
    let base = ClipSummary {
        id: ClipItemId(7),
        content_hash: "hash-a".to_owned(),
        kind: ClipKind::Text,
        subtype: SmartSubtype::Plain,
        detected_lang: Some("rust".to_owned()),
        preview_text: "hello".to_owned(),
        alias: "note".to_owned(),
        ocr_text: String::new(),
        thumb_ref: None,
        source_app_name: Some("Editor".to_owned()),
        is_favorite: false,
        pin_order: None,
        group_id: None,
        use_count: 1,
        byte_size: 5,
        meta_json: "{}".to_owned(),
        created_at_ms: 100,
        updated_at_ms: 100,
        sync_uuid: "uuid-1".to_owned(),
        derived_text: None,
        has_native_formats: false,
        tags: vec!["work".to_owned()],
        match_snippet: None,
    };
    let mut snippet_only = base.clone();
    snippet_only.match_snippet = Some("…hello…".to_owned());
    assert!(base.same_persisted_state(&snippet_only));

    type FieldMutator = fn(&mut ClipSummary);
    let mutations: &[(&str, FieldMutator)] = &[
        ("id", |s| s.id = ClipItemId(8)),
        ("content_hash", |s| s.content_hash = "hash-b".to_owned()),
        ("kind", |s| s.kind = ClipKind::Image),
        ("subtype", |s| s.subtype = SmartSubtype::Code),
        ("detected_lang", |s| s.detected_lang = None),
        ("preview_text", |s| s.preview_text = "world".to_owned()),
        ("alias", |s| s.alias = "renamed".to_owned()),
        ("ocr_text", |s| s.ocr_text = "ocr".to_owned()),
        ("thumb_ref", |s| s.thumb_ref = Some("t".to_owned())),
        ("source_app_name", |s| s.source_app_name = None),
        ("is_favorite", |s| s.is_favorite = true),
        ("pin_order", |s| s.pin_order = Some(1)),
        ("group_id", |s| s.group_id = Some(GroupId(2))),
        ("use_count", |s| s.use_count = 2),
        ("byte_size", |s| s.byte_size = 6),
        ("meta_json", |s| s.meta_json = "{\"k\":1}".to_owned()),
        ("created_at_ms", |s| s.created_at_ms = 101),
        ("updated_at_ms", |s| s.updated_at_ms = 101),
        ("sync_uuid", |s| s.sync_uuid = "uuid-2".to_owned()),
        ("derived_text", |s| s.derived_text = Some("d".to_owned())),
        ("has_native_formats", |s| s.has_native_formats = true),
        ("tags", |s| s.tags.push("pin".to_owned())),
    ];
    for &(field, mutate) in mutations {
        let mut mutated = base.clone();
        mutate(&mut mutated);
        assert!(
            !base.same_persisted_state(&mutated),
            "mutating persisted field `{field}` must invalidate cached summary"
        );
    }
}
