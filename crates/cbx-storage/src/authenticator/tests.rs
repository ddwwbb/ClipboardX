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
