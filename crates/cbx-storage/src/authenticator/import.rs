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

#[derive(Default, Clone)]
pub(super) struct Pending {
    pub(super) items: Vec<Account>,
    duplicates: usize,
    batch: Option<(i32, i32)>,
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

impl Pending {
    pub(super) fn preview(&self) -> TokenPreview {
        TokenPreview {
            labels: self.items.iter().map(|a| a.label.clone()).collect(),
            duplicates: self.duplicates,
            remaining: self.batch.map_or(0, |(_, size)| {
                (size as usize).saturating_sub(self.pages.len())
            }),
        }
    }
    pub(super) fn ready(&self) -> bool {
        !self.items.is_empty()
            && self
                .batch
                .is_none_or(|(_, size)| size as usize == self.pages.len())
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
        let Some(data) = input.strip_prefix("otpauth-migration://offline?data=") else {
            if self.batch.is_some() {
                return Err(TokenError::Incomplete);
            }
            return self.add(standard(input, label)?, stored);
        };
        let encoded = Zeroizing::new(decode(data)?);
        let bytes =
            Zeroizing::new(cbx_domain::decode_base64_strict(&encoded).ok_or(TokenError::Invalid)?);
        let page = Migration::decode(bytes.as_slice()).map_err(|_| TokenError::Invalid)?;
        if page.version != 1
            || page.entries.is_empty()
            || !(1..=64).contains(&page.size)
            || !(0..page.size).contains(&page.index)
        {
            return Err(TokenError::Invalid);
        }
        if self.batch.is_none() && !self.items.is_empty() {
            return Err(TokenError::Incomplete);
        }
        if *self.batch.get_or_insert((page.id, page.size)) != (page.id, page.size) {
            return Err(TokenError::Incomplete);
        }
        if !self.pages.insert(page.index) {
            return Err(TokenError::Duplicate);
        }
        for mut entry in page.entries {
            if entry.kind != 2 {
                return Err(TokenError::Unsupported);
            }
            self.add(
                Account {
                    secret: std::mem::take(&mut entry.secret),
                    label: display(&entry.issuer, &entry.name),
                    algorithm: entry
                        .algorithm
                        .try_into()
                        .map_err(|_| TokenError::Unsupported)?,
                    digits: match entry.digits {
                        1 => 6,
                        2 => 8,
                        _ => return Err(TokenError::Unsupported),
                    },
                    period: 30,
                    pinned: false,
                },
                stored,
            )?;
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
}
