use super::*;
use cbx_domain::authenticator::TokenCommand::*;

#[test]
fn rfc_vectors_for_all_three_algorithms() {
    for (algorithm, len, expected) in [
        (1, 20, "94287082"),
        (2, 32, "46119246"),
        (3, 64, "90693936"),
    ] {
        let account = Account {
            label: "RFC".into(),
            secret: b"1234567890".iter().copied().cycle().take(len).collect(),
            algorithm,
            digits: 8,
            period: 30,
            pinned: false,
        };
        let row = account.row(0, 59);
        assert_eq!(&*row.digits, expected);
        assert_eq!(row.seconds, 1);
    }
}

#[test]
fn encrypted_roundtrip_duplicate_and_lock() -> Result<(), TokenError> {
    let root = std::env::temp_dir().join(format!("cbx-otp-{}", hex::encode(generate_aead_salt())));
    std::fs::create_dir(&root).map_err(|_| TokenError::Storage)?;
    let mut a = LocalTokens::new(&root);
    let pass = || Zeroizing::new("example-password".to_owned());
    let add = || Preview {
        label: "example-service".to_owned(),
        input: Zeroizing::new("JBSWY3DPEHPK3PXP".to_owned()),
    };
    a.execute(Create(pass()))?;
    a.execute(add())?;
    assert!(a.rows(60).is_empty());
    a.execute(Confirm)?;
    assert_eq!(a.execute(add()), Err(TokenError::Duplicate));
    let original = a.rows(60);
    let stored = std::fs::read(&a.path).map_err(|_| TokenError::Storage)?;
    for needle in ["example-service", "JBSWY3DPEHPK3PXP", "example-password"] {
        assert!(!stored.windows(needle.len()).any(|w| w == needle.as_bytes()));
    }
    let mut b = LocalTokens::new(&root);
    assert_eq!(
        b.execute(Unlock(Zeroizing::new("wrong-password".into()))),
        Err(TokenError::Locked)
    );
    assert!(b.rows(60).is_empty());
    b.execute(Unlock(pass()))?;
    assert_eq!(original[0].digits, b.rows(60)[0].digits);
    b.execute(Rename(0, "renamed".into()))?;
    assert_eq!(a.execute(Remove(0)), Err(TokenError::Changed));
    b.execute(Pin(0))?;
    assert!(b.rows(60)[0].pinned);
    b.execute(Remove(0))?;
    assert!(b.rows(60).is_empty());
    if let Some(s) = &mut a.session {
        s.opened -= LIFETIME;
    }
    assert!(a.rows(60).is_empty());
    assert_eq!(a.execute(add()), Err(TokenError::Locked));
    std::fs::remove_dir_all(&root).map_err(|_| TokenError::Storage)
}

#[test]
fn device_tokens_persist_across_restarts_and_fail_closed_without_the_key() -> Result<(), TokenError>
{
    let root = std::env::temp_dir().join(format!(
        "cbx-local-otp-{}",
        hex::encode(generate_aead_salt())
    ));
    std::fs::create_dir(&root).map_err(|_| TokenError::Storage)?;
    let reopen = || {
        LocalTokens::device(
            &root,
            Arc::new(crate::OsSecretStore::local_file_only(&root)),
        )
    };
    let key_path = root.join(".authenticator.key");
    let mut first = reopen();
    first.execute(Inspect)?;
    let mut stale = reopen();
    stale.execute(Inspect)?;
    let add = || Preview {
        label: "example-local-service".into(),
        input: Zeroizing::new("JBSWY3DPEHPK3PXP".into()),
    };
    first.execute(add())?;
    stale.execute(add())?;
    assert!(!key_path.exists() && !first.path.exists());
    first.execute(Confirm)?;
    assert_eq!(stale.execute(Confirm), Err(TokenError::Changed));
    assert_eq!(first.execute(add()), Err(TokenError::Duplicate));
    first.execute(Pin(0))?;
    let expected = first.rows(60);
    drop(first);
    drop(stale);

    let mut second = reopen();
    second.execute(Inspect)?;
    assert!(second.unlocked());
    let rows = second.rows(60);
    assert_eq!(rows.len(), 1);
    assert!(rows[0].pinned);
    assert_eq!(rows[0].label, "example-local-service");
    assert_eq!(rows[0].digits, expected[0].digits);
    let data = std::fs::read(&second.path).map_err(|_| TokenError::Storage)?;
    for needle in ["example-local-service", "JBSWY3DPEHPK3PXP"] {
        assert!(!data.windows(needle.len()).any(|w| w == needle.as_bytes()));
    }
    assert!(!root.join("authenticator.enc").exists());
    assert!(!root.join(".master.key").exists());
    drop(second);
    std::fs::rename(&key_path, root.join("saved.key")).map_err(|_| TokenError::Storage)?;
    let mut missing = reopen();
    assert_eq!(missing.execute(Inspect), Err(TokenError::Storage));
    assert!(!missing.unlocked() && !key_path.exists());
    std::fs::write(&key_path, [42; 32]).map_err(|_| TokenError::Storage)?;
    assert_eq!(missing.execute(Inspect), Err(TokenError::Locked));
    assert!(!missing.unlocked());
    assert_eq!(
        data,
        std::fs::read(&missing.path).map_err(|_| TokenError::Storage)?
    );
    std::fs::remove_dir_all(&root).map_err(|_| TokenError::Storage)
}
