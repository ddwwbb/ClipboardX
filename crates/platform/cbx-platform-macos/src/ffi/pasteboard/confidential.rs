//! A receipt identifies one native publication, never the text it contains.
use super::*;
use cbx_platform_shared::{ClipboardWriteReceipt, SelfWriteSuppressor};

static NEXT_OWNER: AtomicU64 = AtomicU64::new(1);

fn ownership_type(owner: u64) -> String {
    format!("dev.clipboardx.private-{}-{owner}", std::process::id())
}

fn transaction<T: Send + 'static>(
    operation: impl FnOnce(*mut c_void) -> Result<T, PlatformError> + Send + 'static,
) -> Result<T, PlatformError> {
    run_pasteboard_transaction(move || {
        // SAFETY: The board and all Objective-C arguments stay in the transaction's pool.
        let board = unsafe {
            #[cfg(not(test))]
            {
                msg_ptr0(cls(c"NSPasteboard"), sel(c"generalPasteboard"))
            }
            #[cfg(test)]
            {
                let name = rust_to_nsstring(&format!("dev.clipboardx.test.{}", std::process::id()))
                    .ok_or_else(|| PlatformError::clipboard("private test board unavailable"))?;
                msg_ptr1_ptr(cls(c"NSPasteboard"), sel(c"pasteboardWithName:"), name)
            }
        };
        if board.is_null() {
            return Err(PlatformError::clipboard(
                "confidential pasteboard unavailable",
            ));
        }
        operation(board)
    })
    .ok_or_else(|| PlatformError::clipboard("confidential pasteboard handoff aborted"))?
}

pub(crate) fn write_owned_confidential_text(
    text: &str,
    suppressor: &SelfWriteSuppressor,
) -> Result<ClipboardWriteReceipt, PlatformError> {
    let text = cbx_domain::authenticator::SecretInput::new(text.to_owned());
    let _guard = suppressor.begin_write();
    let receipt = transaction(move |pb| {
        let owner = NEXT_OWNER.fetch_add(1, Ordering::Relaxed);
        let failed = || PlatformError::clipboard("confidential pasteboard publication failed");
        // SAFETY: All item data is copied before returning. No native object escapes this pool.
        unsafe {
            let allocated = msg_ptr0(cls(c"NSPasteboardItem"), sel(c"alloc"));
            let item = msg_ptr0(msg_ptr0(allocated, sel(c"init")), sel(c"autorelease"));
            let set = sel(c"setData:forType:");
            let prepare = sel(c"prepareForNewContentsWithOptions:");
            if item.is_null() || !msg_bool1_ptr(pb, sel(c"respondsToSelector:"), prepare) {
                return Err(failed());
            }
            let marker = ownership_type(owner);
            for (name, bytes) in [
                ("public.utf8-plain-text", text.as_bytes()),
                (marker.as_str(), &[][..]),
            ] {
                let ty = rust_to_nsstring(name).ok_or_else(failed)?;
                let value = slice_to_nsdata(bytes).ok_or_else(failed)?;
                if !msg_bool2_ptr_ptr(item, set, value, ty) {
                    return Err(failed());
                }
            }
            populate_confidential_markers_on_target(item, set)?;
            let items = msg_ptr1_ptr(cls(c"NSArray"), sel(c"arrayWithObject:"), item);
            if items.is_null() {
                return Err(failed());
            }
            let plan = plan_macos_pasteboard_write(false, ClipboardSensitivity::Confidential);
            msg_usize1_usize(pb, prepare, plan.prepare_options);
            if !msg_bool1_ptr(pb, sel(c"writeObjects:"), items) {
                return Err(failed());
            }
            let sequence = msg_isize0(pb, sel(c"changeCount")) as u64;
            if !read_types_from_pasteboard_ptr(pb).contains(&marker)
                || msg_isize0(pb, sel(c"changeCount")) as u64 != sequence
            {
                return Err(failed());
            }
            Ok(ClipboardWriteReceipt { sequence, owner })
        }
    })?;
    suppressor.suppress_observed_sequence(Some(receipt.sequence));
    Ok(receipt)
}

pub(crate) fn clear_owned_confidential_text(
    receipt: ClipboardWriteReceipt,
    suppressor: &SelfWriteSuppressor,
) -> Result<bool, PlatformError> {
    let cleared = transaction(move |pb| {
        // SAFETY: Check only ownership metadata in one serialized AppKit transaction.
        // Recheck the revision immediately before clearing, after reading the type list.
        unsafe {
            let revision = sel(c"changeCount");
            let clear = sel(c"clearContents");
            if msg_isize0(pb, revision) as u64 != receipt.sequence
                || !read_types_from_pasteboard_ptr(pb).contains(&ownership_type(receipt.owner))
                || msg_isize0(pb, revision) as u64 != receipt.sequence
            {
                return Ok(None);
            }
            let next = msg_isize0(pb, clear);
            if next < 0 || next as u64 == receipt.sequence {
                return Err(PlatformError::clipboard(
                    "confidential pasteboard clear failed",
                ));
            }
            Ok(Some(next as u64))
        }
    })?;
    suppressor.suppress_observed_sequence(cleared);
    Ok(cleared.is_some())
}

#[cfg(test)]
pub(crate) fn check_private_board(
    expected: Option<(&'static str, bool)>,
) -> Result<(), PlatformError> {
    transaction(move |pb| {
        // SAFETY: This test-only transaction uses the named board above, never the system board.
        unsafe {
            let types = read_types_from_pasteboard_ptr(pb);
            if let Some((expected, marked)) = expected {
                for marker in macos_emitted_confidential_markers() {
                    assert_eq!(types.iter().any(|t| t == marker.format_name), marked);
                }
                let ty = rust_to_nsstring("public.utf8-plain-text")
                    .ok_or_else(|| PlatformError::clipboard("test type unavailable"))?;
                let data = msg_ptr1_ptr(pb, sel(c"dataForType:"), ty);
                assert!(nsdata_to_vec(data, 16).is_some_and(|v| v == expected.as_bytes()));
            } else {
                assert!(types.is_empty());
                crate::ffi::objc::msg_void0(pb, sel(c"releaseGlobally"));
            }
        }
        Ok(())
    })
}

#[cfg(test)]
pub(crate) fn replace_private_board() -> Result<(), PlatformError> {
    transaction(|pb| {
        // SAFETY: Replace the test board with ordinary data without any ownership or privacy tags.
        unsafe {
            let text =
                rust_to_nsstring("later").ok_or_else(|| PlatformError::clipboard("test string"))?;
            let ty = rust_to_nsstring("public.utf8-plain-text")
                .ok_or_else(|| PlatformError::clipboard("test type"))?;
            msg_isize0(pb, sel(c"clearContents"));
            assert!(msg_bool2_ptr_ptr(pb, sel(c"setString:forType:"), text, ty));
        }
        Ok(())
    })
}
