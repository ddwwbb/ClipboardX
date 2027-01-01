//! AppKit `NSSound` playback for lightweight in-memory RIFF/WAVE audio cues.

use std::ffi::c_void;

use cbx_domain::SoundCue;
use cbx_platform_shared::{sound_cue_wav_bytes, try_acquire_global_audio_cue_slot};

use super::appkit::{dispatch_main_after, dispatch_main_async, is_main_thread};
use super::objc::{
    AutoreleasePool, cls, msg_bool0, msg_f64_0, msg_ptr0, msg_ptr1_ptr, msg_void0, sel,
    slice_to_nsdata,
};

unsafe extern "C" fn release_ns_sound_after_playback(context: *mut c_void) {
    if context.is_null() {
        return;
    }
    // SAFETY: `context` is the +1 retained `NSSound` created in `play_sound_cue_on_main_thread`.
    unsafe {
        msg_void0(context, sel(c"release"));
    }
}

fn play_sound_cue_on_main_thread(cue: SoundCue) {
    let _pool = AutoreleasePool::new();
    let wav = sound_cue_wav_bytes(cue);
    // SAFETY: Creates an owned `NSSound` on the AppKit main thread from valid in-memory RIFF/WAVE
    // bytes. It is retained until playback completes, then released on the main queue; failed init
    // or play releases immediately and is retried on subsequent calls.
    unsafe {
        let Some(data) = slice_to_nsdata(wav) else {
            return;
        };
        let raw = msg_ptr0(cls(c"NSSound"), sel(c"alloc"));
        if raw.is_null() {
            return;
        }
        let sound = msg_ptr1_ptr(raw, sel(c"initWithData:"), data.cast_const());
        if sound.is_null() {
            msg_void0(raw, sel(c"release"));
            return;
        }
        if msg_bool0(sound, sel(c"isPlaying")) {
            msg_void0(sound, sel(c"stop"));
        }
        if !msg_bool0(sound, sel(c"play")) {
            msg_void0(sound, sel(c"release"));
            return;
        }
        let duration = msg_f64_0(sound, sel(c"duration"));
        let delay_secs = if duration.is_finite() {
            duration.clamp(0.05, 10.0) + 0.25
        } else {
            0.5
        };
        let delay_ns = (delay_secs * 1_000_000_000.0) as i64;
        dispatch_main_after(delay_ns, sound, release_ns_sound_after_playback);
    }
}

unsafe extern "C" fn play_sound_cue_trampoline(ctx: *mut c_void) {
    let cue = match ctx as usize {
        1 => SoundCue::CopyCaptured,
        _ => SoundCue::PasteDispatched,
    };
    play_sound_cue_on_main_thread(cue);
}

/// Plays a cached in-memory RIFF/WAVE cue via AppKit `NSSound`, marshalling onto the AppKit main
/// thread whenever called from background clipboard watcher or paste worker threads.
pub(crate) fn play_sound_cue_appkit(cue: SoundCue) {
    if !try_acquire_global_audio_cue_slot() {
        return;
    }
    if is_main_thread() {
        play_sound_cue_on_main_thread(cue);
    } else {
        let tag: usize = match cue {
            SoundCue::CopyCaptured => 1,
            SoundCue::PasteDispatched => 2,
        };
        dispatch_main_async(tag as *mut c_void, play_sound_cue_trampoline);
    }
}
