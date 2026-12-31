//! Parse setup URIs and complete Google export sets before committing any account.
use std::collections::BTreeSet;
use std::io::Read;
use std::path::PathBuf;

use cbx_domain::authenticator::{TokenError, TokenPreview};
use percent_encoding::percent_decode_str;
use prost::Message;
use zeroize::{Zeroize, ZeroizeOnDrop, Zeroizing};

use super::{Account, LIMIT};

#[derive(Message)]
#[prost(skip_debug)]
struct Migration {
    #[prost(message, repeated, tag = "1")]
    entries: Vec<Entry>,
    #[prost(int32, tag = "2")]
    version: i32,
    #[prost(int32, tag = "3")]
    size: i32,
    #[prost(int32, tag = "4")]
    index: i32,
    #[prost(int32, tag = "5")]
    id: i32,
}

#[derive(Message, Zeroize, ZeroizeOnDrop)]
#[prost(skip_debug)]
struct Entry {
    #[prost(bytes = "vec", tag = "1")]
    secret: Vec<u8>,
    #[prost(string, tag = "2")]
    name: String,
    #[prost(string, tag = "3")]
    issuer: String,
    #[prost(int32, tag = "4")]
    algorithm: i32,
    #[prost(int32, tag = "5")]
    digits: i32,
    #[prost(int32, tag = "6")]
    kind: i32,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct ExportBatch {
    id: i32,
    size: i32,
    version: i32,
}

#[derive(Default, Clone)]
pub(super) struct Pending {
    pub(super) items: Vec<Account>,
    duplicates: usize,
    batch: Option<ExportBatch>,
    pages: BTreeSet<i32>,
}

fn decode(value: &str) -> Result<String, TokenError> {
    percent_decode_str(value)
        .decode_utf8()
        .map(|s| s.into_owned())
        .map_err(|_| TokenError::Invalid)
}

fn display(issuer: &str, name: &str) -> String {
    let issuer = issuer.trim();
    let name = name.trim();
    if issuer.is_empty() || name.starts_with(&format!("{issuer}:")) {
        name.to_owned()
    } else if name.is_empty() {
        issuer.to_owned()
    } else {
        format!("{issuer}: {name}")
    }
}

fn base32(value: &str) -> Result<Vec<u8>, TokenError> {
    let mut normalized = Zeroizing::new(value.trim().trim_end_matches('=').to_ascii_uppercase());
    normalized.retain(|c| !c.is_ascii_whitespace() && c != '-');
    let secret = totp_rs::Secret::try_from_base32(&*normalized).map_err(|_| TokenError::Invalid)?;
    if *Zeroizing::new(secret.to_base32()) != *normalized {
        return Err(TokenError::Invalid);
    }
    Ok(secret.as_bytes().to_vec())
}

fn standard(input: &str, label: &str) -> Result<Account, TokenError> {
    let mut account = Account {
        label: label.trim().to_owned(),
        secret: Vec::new(),
        algorithm: 1,
        digits: 6,
        period: 30,
        pinned: false,
    };
    if let Some(uri) = input.strip_prefix("otpauth://totp/") {
        let (name, query) = uri.split_once('?').ok_or(TokenError::Invalid)?;
        let mut issuer = String::new();
        let mut keys = BTreeSet::new();
        for pair in query.split('&') {
            let (key, value) = pair.split_once('=').ok_or(TokenError::Invalid)?;
            let key = key.to_ascii_lowercase();
            if !keys.insert(key.clone()) {
                return Err(TokenError::Invalid);
            }
            let value = Zeroizing::new(decode(value)?);
            match key.as_str() {
                "secret" => account.secret = base32(&value)?,
                "issuer" => issuer = value.to_string(),
                "algorithm" => {
                    account.algorithm = match value.to_ascii_uppercase().as_str() {
                        "SHA1" => 1,
                        "SHA256" => 2,
                        "SHA512" => 3,
                        _ => return Err(TokenError::Unsupported),
                    }
                }
                "digits" => account.digits = value.parse().map_err(|_| TokenError::Invalid)?,
                "period" => account.period = value.parse().map_err(|_| TokenError::Invalid)?,
                _ => {}
            }
        }
        if account.label.is_empty() {
            account.label = display(&issuer, &decode(name)?);
        }
    } else if input.contains("://") {
        return Err(TokenError::Unsupported);
    } else {
        account.secret = base32(input)?;
    }
    account.validate()?;
    Ok(account)
}

/// The exported value is binary Base64, not a form field: keep literal '+' intact.
/// Require an unambiguous, canonical payload with either complete padding or none.
fn migration_page(uri: &str) -> Result<Migration, TokenError> {
    let invalid = TokenError::MigrationEncoding;
    let (host, query) = uri.split_once('?').ok_or(invalid)?;
    if !host.eq_ignore_ascii_case("offline") && !host.eq_ignore_ascii_case("offline/") {
        return Err(invalid);
    }
    let mut data = None;
    for pair in query.split('&') {
        let (key, value) = pair.split_once('=').unwrap_or((pair, ""));
        if key == "data" && data.replace(value).is_some() {
            return Err(invalid);
        }
    }
    let mut encoded = Zeroizing::new(decode(data.ok_or(invalid)?).map_err(|_| invalid)?);
    encoded.retain(|ch| !ch.is_ascii_whitespace());
    if !encoded.ends_with('=') {
        match encoded.len() % 4 {
            0 => {}
            2 => encoded.push_str("=="),
            3 => encoded.push('='),
            _ => return Err(invalid),
        }
    }
    let bytes = Zeroizing::new(cbx_domain::decode_base64_strict(&encoded).ok_or(invalid)?);
    let canonical = Zeroizing::new(cbx_domain::encode_base64_standard(&bytes));
    if !encoded
        .bytes()
        .map(|ch| match ch {
            b'-' => b'+',
            b'_' => b'/',
            _ => ch,
        })
        .eq(canonical.bytes())
    {
        return Err(invalid);
    }
    let page = Migration::decode(bytes.as_slice()).map_err(|_| invalid)?;
    // Only accept known envelope versions. All pages still require validated TOTP entries.
    if !matches!(page.version, 0..=2) {
        return Err(TokenError::MigrationVersion(page.version));
    }
    if page.entries.is_empty()
        || !(1..=64).contains(&page.size)
        || !(0..page.size).contains(&page.index)
    {
        return Err(TokenError::MigrationBatch);
    }
    Ok(page)
}

/// Check a single camera frame without consulting the user's accounts or changing a draft.
/// The desktop still checks duplicates, cross-page consistency and explicit confirmation.
pub fn validate_scanned_uri(input: &str) -> Result<(), TokenError> {
    Pending::default().ingest(input, "", &[])
}

impl Pending {
    pub(super) fn preview(&self) -> TokenPreview {
        TokenPreview {
            labels: self.items.iter().map(|a| a.label.clone()).collect(),
            duplicates: self.duplicates,
            remaining: self.batch.map_or(0, |batch| {
                (batch.size as usize).saturating_sub(self.pages.len())
            }),
        }
    }
    pub(super) fn ready(&self) -> bool {
        !self.items.is_empty()
            && self
                .batch
                .is_none_or(|batch| batch.size as usize == self.pages.len())
    }
    fn add(&mut self, account: Account, stored: &[Account]) -> Result<(), TokenError> {
        account.validate()?;
        if stored
            .iter()
            .chain(&self.items)
            .any(|old| old.same_token(&account))
        {
            self.duplicates += 1;
        } else {
            if stored.len() + self.items.len() >= LIMIT {
                return Err(TokenError::TooLarge);
            }
            self.items.push(account);
        }
        Ok(())
    }
    fn ingest(&mut self, input: &str, label: &str, stored: &[Account]) -> Result<(), TokenError> {
        if input.len() > 65536 {
            return Err(TokenError::TooLarge);
        }
        let input = input.trim();
        let Some(uri) = input.strip_prefix("otpauth-migration://") else {
            if self.batch.is_some() {
                return Err(TokenError::Incomplete);
            }
            return self.add(standard(input, label)?, stored);
        };
        let page = migration_page(uri)?;
        if self.batch.is_none() && !self.items.is_empty() {
            return Err(TokenError::Incomplete);
        }
        let batch = ExportBatch {
            id: page.id,
            size: page.size,
            version: page.version,
        };
        if *self.batch.get_or_insert(batch) != batch {
            return Err(TokenError::Incomplete);
        }
        if !self.pages.insert(page.index) {
            return Err(TokenError::Duplicate);
        }
        for (index, mut entry) in page.entries.into_iter().enumerate() {
            if entry.kind != 2 {
                return Err(TokenError::Unsupported);
            }
            let label = display(&entry.issuer, &entry.name);
            if !super::valid_label(&label) {
                return Err(TokenError::MigrationLabel(index + 1));
            }
            // Unspecified algorithm and digit count use the standard TOTP defaults.
            let account = Account {
                secret: std::mem::take(&mut entry.secret),
                label,
                algorithm: match entry.algorithm {
                    0 | 1 => 1,
                    2 => 2,
                    3 => 3,
                    _ => return Err(TokenError::Unsupported),
                },
                digits: match entry.digits {
                    0 | 1 => 6,
                    2 => 8,
                    _ => return Err(TokenError::Unsupported),
                },
                period: 30,
                pinned: false,
            };
            self.add(account, stored).map_err(|err| match err {
                TokenError::Invalid => TokenError::MigrationSecret(index + 1),
                other => other,
            })?;
        }
        Ok(())
    }
    fn finish(&mut self, next: Self) -> Result<(), TokenError> {
        if next.items.is_empty() && next.preview().remaining == 0 {
            *self = Self::default();
            return Err(TokenError::Duplicate);
        }
        *self = next;
        Ok(())
    }
    pub(super) fn parse(
        &mut self,
        input: &str,
        label: &str,
        stored: &[Account],
    ) -> Result<(), TokenError> {
        let mut next = self.clone();
        next.ingest(input, label, stored)?;
        self.finish(next)
    }
    pub(super) fn images(
        &mut self,
        paths: &[PathBuf],
        stored: &[Account],
    ) -> Result<(), TokenError> {
        if paths.is_empty() || paths.len() > 64 {
            return Err(TokenError::TooLarge);
        }
        let mut next = self.clone();
        for path in paths {
            let mut data = Zeroizing::new(Vec::new());
            const MAX: u64 = 16 * 1024 * 1024;
            if !path.is_file() {
                return Err(TokenError::NoQr);
            }
            std::fs::File::open(path)
                .and_then(|f| f.take(MAX + 1).read_to_end(&mut data))
                .map_err(|_| TokenError::Storage)?;
            if data.len() as u64 > MAX {
                return Err(TokenError::TooLarge);
            }
            for text in scan_image(&data)? {
                next.ingest(&text, "", stored)?;
            }
        }
        self.finish(next)
    }
}

/// Decode only locally supplied, bounded QR images. Never stage the image as a history blob.
pub fn scan_image(data: &[u8]) -> Result<Vec<Zeroizing<String>>, TokenError> {
    std::panic::catch_unwind(|| {
        let mut reader = image::ImageReader::new(std::io::Cursor::new(data))
            .with_guessed_format()
            .map_err(|_| TokenError::NoQr)?;
        let mut limits = image::Limits::default();
        limits.max_image_width = Some(8192);
        limits.max_image_height = Some(8192);
        limits.max_alloc = Some(96 * 1024 * 1024);
        reader.limits(limits);
        let image = reader.decode().map_err(|_| TokenError::NoQr)?;
        let gray = if image.width().max(image.height()) > 2500 {
            image.thumbnail(2500, 2500).into_luma8()
        } else {
            image.into_luma8()
        };
        let mut qr = rqrr::PreparedImage::prepare(gray);
        let mut results = Vec::new();
        for grid in qr.detect_grids() {
            if let Ok((_, text)) = grid.decode() {
                let text = Zeroizing::new(text);
                if text.starts_with("otpauth://") || text.starts_with("otpauth-migration://") {
                    results.push(text);
                }
            }
        }
        if results.is_empty() {
            return Err(TokenError::NoQr);
        }
        Ok(results)
    })
    .map_err(|_| TokenError::NoQr)?
}

#[cfg(test)]
mod tests {
    use super::*;

    fn page(id: i32, index: i32, kind: i32) -> String {
        let data = Migration {
            version: 1,
            size: 2,
            id,
            index,
            entries: vec![Entry {
                secret: vec![index as u8; 20],
                issuer: "Example".into(),
                name: format!("key{index}"),
                algorithm: 1,
                digits: 1,
                kind,
            }],
        };
        format!(
            "otpauth-migration://offline?data={}",
            cbx_domain::encode_base64_standard(&data.encode_to_vec()).replace('=', "%3D")
        )
    }

    #[test]
    fn batch_is_atomic_and_requires_every_distinct_page() {
        let mut pending = Pending::default();
        assert!(pending.parse(&page(9, 1, 2), "", &[]).is_ok());
        assert_eq!(pending.preview().remaining, 1);
        assert!(!pending.ready());
        assert_eq!(
            pending.parse(&page(9, 1, 2), "", &[]),
            Err(TokenError::Duplicate)
        );
        assert_eq!(
            pending.parse(&page(8, 0, 2), "", &[]),
            Err(TokenError::Incomplete)
        );
        assert_eq!(
            pending.parse(&page(9, 0, 1), "", &[]),
            Err(TokenError::Unsupported)
        );
        assert_eq!(pending.preview().remaining, 1);
        assert!(pending.parse(&page(9, 0, 2), "", &[]).is_ok());
        assert!(pending.ready());
        assert_eq!(pending.items.len(), 2);
    }
    #[test]
    fn standard_uri_retains_parameters_and_rejects_unsupported_values() {
        let uri = "otpauth://totp/Example%3Aalice?secret=JBSWY3DPEHPK3PXP&issuer=Example&algorithm=SHA256&digits=8&period=60";
        let result = standard(uri, "");
        assert!(result.is_ok_and(|v| v.label == "Example:alice"
            && v.period == 60
            && v.digits == 8
            && v.algorithm == 2));
        for invalid in [
            uri.replace("totp", "hotp"),
            uri.replace("SHA256", "MD5"),
            uri.replace("60", "0"),
            format!("{uri}&secret=OTHER"),
        ] {
            assert!(standard(&invalid, "").is_err());
        }
    }

    fn export_set() -> Migration {
        Migration {
            version: 1,
            size: 1,
            id: -27,
            index: 0,
            entries: (1..=3)
                .map(|i| Entry {
                    secret: vec![0xfa + i; 20],
                    issuer: "Example".into(),
                    name: format!("account {i}"),
                    algorithm: i.into(),
                    digits: 1,
                    kind: 2,
                })
                .collect(),
        }
    }

    #[test]
    fn multi_account_export_accepts_unpadded_base64_and_keeps_plus() {
        let mut data = export_set();
        data.entries[0].name.push('X');
        let encoded = cbx_domain::encode_base64_standard(&data.encode_to_vec());
        assert!(encoded.ends_with('=') && encoded.contains('+'));
        for value in [
            encoded.trim_end_matches('=').to_owned(),
            encoded
                .trim_end_matches('=')
                .replace('+', "-")
                .replace('/', "_"),
            encoded
                .replace('+', "%2B")
                .replace('/', "%2F")
                .replace('=', "%3D"),
        ] {
            let uri = format!("otpauth-migration://offline?data={value}");
            let mut pending = Pending::default();
            assert_eq!(pending.parse(&uri, "", &[]), Ok(()));
            assert!(pending.ready());
            assert_eq!(pending.items.len(), 3);
            for (a, source) in pending.items.iter().zip(&data.entries) {
                assert!(a.secret == source.secret);
                assert_eq!(i32::from(a.algorithm), source.algorithm);
            }
        }
    }

    #[test]
    fn v2_export_keeps_totp_parameters_and_rejects_mixed_version_pages() {
        let encode = |data: &Migration| {
            let payload = cbx_domain::encode_base64_standard(&data.encode_to_vec());
            format!("otpauth-migration://offline?data={payload}")
        };
        let mut data = export_set();
        data.version = 2;
        data.size = 2;
        data.entries[0].digits = 2;
        let mut pending = Pending::default();
        assert_eq!(pending.parse(&encode(&data), "", &[]), Ok(()));
        assert!(!pending.ready());
        assert_eq!(pending.preview().remaining, 1);
        let original = pending.preview().labels;
        for (account, entry) in pending.items.iter().zip(&data.entries) {
            assert_eq!(account.period, 30);
            assert_eq!(i32::from(account.algorithm), entry.algorithm);
            assert_eq!(account.digits, if entry.digits == 2 { 8 } else { 6 });
            assert!(account.secret == entry.secret);
        }
        data.entries.truncate(1);
        data.entries[0].secret = vec![7; 20];
        data.entries[0].name = "last".into();
        data.index = 1;
        data.version = 1;
        assert_eq!(
            pending.parse(&encode(&data), "", &[]),
            Err(TokenError::Incomplete)
        );
        data.version = 2;
        data.entries[0].kind = 1;
        assert_eq!(
            pending.parse(&encode(&data), "", &[]),
            Err(TokenError::Unsupported)
        );
        assert_eq!(pending.preview().labels, original);
        assert!(!pending.ready());
        data.entries[0].kind = 2;
        assert_eq!(pending.parse(&encode(&data), "", &[]), Ok(()));
        assert!(pending.ready());
        assert_eq!(pending.items.len(), 4);
    }

    #[test]
    fn migration_query_extracts_only_the_data_parameter() {
        let data = cbx_domain::encode_base64_standard(&export_set().encode_to_vec());
        for query in [format!("data={data}&v=1"), format!("v=1&data={data}")] {
            let mut pending = Pending::default();
            let uri = format!("otpauth-migration://offline?{query}");
            assert_eq!(pending.parse(&uri, "", &[]), Ok(()));
            assert_eq!(pending.items.len(), 3);
        }
    }

    #[test]
    fn migration_omitted_metadata_uses_totp_defaults() {
        let mut page = export_set();
        page.entries[0].digits = 0;
        page.entries[0].algorithm = 0;
        let data = cbx_domain::encode_base64_standard(&page.encode_to_vec());
        let mut pending = Pending::default();
        assert_eq!(
            pending.parse(&format!("otpauth-migration://offline?data={data}"), "", &[]),
            Ok(())
        );
        assert_eq!(pending.items[0].digits, 6);
        assert_eq!(pending.items[0].algorithm, 1);
    }

    #[test]
    fn invalid_migration_fields_are_actionable_and_keep_the_first_page() {
        let mut pending = Pending::default();
        assert_eq!(pending.parse(&page(9, 0, 2), "", &[]), Ok(()));
        let original = pending.preview();
        let mut bad = export_set();
        bad.size = 2;
        bad.index = 1;
        bad.id = 9;
        let mut verify = |payload: &Migration, error| {
            let encoded = cbx_domain::encode_base64_standard(&payload.encode_to_vec());
            let uri = format!("otpauth-migration://offline?data={encoded}");
            assert_eq!(validate_scanned_uri(&uri), Err(error));
            assert_eq!(pending.parse(&uri, "", &[]), Err(error));
            assert_eq!(pending.preview().labels, original.labels);
            assert_eq!(pending.preview().remaining, 1);
            assert!(!pending.ready());
        };
        bad.entries[1].name = "a\ninvalid".into();
        verify(&bad, TokenError::MigrationLabel(2));
        bad.entries[1].name = "Valid".into();
        bad.entries[2].secret.clear();
        verify(&bad, TokenError::MigrationSecret(3));
        bad.size = 1;
        verify(&bad, TokenError::MigrationBatch);
        bad.version = 99;
        verify(&bad, TokenError::MigrationVersion(99));
        assert_eq!(pending.parse(&page(9, 1, 2), "", &[]), Ok(()));
        assert!(pending.ready());
    }

    #[test]
    fn migration_data_must_be_unique_complete_and_canonically_encoded() {
        let payload = cbx_domain::encode_base64_standard(&export_set().encode_to_vec());
        for query in [
            String::new(),
            "data=".into(),
            "data=Z".into(),
            "data=Zm==".into(),
            "data=Zm=9".into(),
            "data=%FF".into(),
            format!("data={payload}&data={payload}"),
            format!("data={payload}==="),
        ] {
            let uri = format!("otpauth-migration://offline?{query}");
            assert_eq!(
                validate_scanned_uri(&uri),
                Err(TokenError::MigrationEncoding)
            );
        }
    }
}
