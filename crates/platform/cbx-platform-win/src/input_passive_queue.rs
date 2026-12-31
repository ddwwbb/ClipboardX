//! Passive overlay input queue shared by the low-level hook and the UI consumer.

use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

use cbx_domain::PassivePanelKeyEvent;
use cbx_platform_shared::{PassiveFontScaleGate, is_input_mutating_passive_key};

const PASSIVE_RING_CAPACITY: usize = 64;
const PASSIVE_RING_MASK: usize = PASSIVE_RING_CAPACITY - 1;
const PASSIVE_RING_MAX_PUSH_ATTEMPTS: usize = 8;

struct PassiveRingSlot {
    seq: AtomicUsize,
    val: AtomicU64,
    queue_session: AtomicU64,
}

impl PassiveRingSlot {
    const fn new(index: usize) -> Self {
        Self {
            seq: AtomicUsize::new(index),
            val: AtomicU64::new(0),
            queue_session: AtomicU64::new(0),
        }
    }
}

#[derive(Default)]
pub(super) struct PushOutcome {
    pub(super) pushed: bool,
    evicted: Option<(PassivePanelKeyEvent, u64)>,
}

/// Fixed-capacity MPMC lock-free atomic ring buffer (Vyukov sequence-stamped design) for
/// passive-overlay keystrokes captured inside `WH_KEYBOARD_LL`, guaranteeing zero mutex
/// contention, zero heap allocation, and linearizable safety.
pub(super) struct LockFreePassiveKeyRing {
    pub(super) gate: PassiveFontScaleGate,
    slots: [PassiveRingSlot; PASSIVE_RING_CAPACITY],
    write_idx: AtomicUsize,
    read_idx: AtomicUsize,
}

impl LockFreePassiveKeyRing {
    pub(super) const fn new() -> Self {
        let mut slots = [const { PassiveRingSlot::new(0) }; PASSIVE_RING_CAPACITY];
        let mut i = 0;
        while i < PASSIVE_RING_CAPACITY {
            slots[i] = PassiveRingSlot::new(i);
            i += 1;
        }
        Self {
            gate: PassiveFontScaleGate::new(),
            slots,
            write_idx: AtomicUsize::new(0),
            read_idx: AtomicUsize::new(0),
        }
    }

    pub(super) fn push(&self, key: PassivePanelKeyEvent) -> PushOutcome {
        let session = if is_input_mutating_passive_key(key) {
            self.gate.begin_pending_input()
        } else {
            self.gate.queue_session()
        };
        let outcome = self.try_push(key, session);
        if let Some(removed) = outcome.evicted {
            self.acknowledge(removed);
        }
        if !outcome.pushed {
            self.acknowledge((key, session));
        }
        outcome
    }

    fn try_push(&self, key: PassivePanelKeyEvent, session: u64) -> PushOutcome {
        let mut outcome = PushOutcome::default();
        let encoded = key.to_non_zero_u64();
        for _ in 0..PASSIVE_RING_MAX_PUSH_ATTEMPTS {
            if self.gate.queue_session() != session {
                break;
            }
            let pos = self.write_idx.load(Ordering::Relaxed);
            let slot = &self.slots[pos & PASSIVE_RING_MASK];
            let diff = slot.seq.load(Ordering::Acquire).wrapping_sub(pos) as isize;
            if diff == 0 {
                if self
                    .write_idx
                    .compare_exchange(
                        pos,
                        pos.wrapping_add(1),
                        Ordering::Relaxed,
                        Ordering::Relaxed,
                    )
                    .is_err()
                {
                    continue;
                }
                // Publish the original reservation's session together with its key.
                slot.val.store(encoded, Ordering::Relaxed);
                slot.queue_session.store(session, Ordering::Relaxed);
                slot.seq.store(pos.wrapping_add(1), Ordering::Release);
                outcome.pushed = true;
                break;
            }
            if diff < 0 && outcome.evicted.is_none() {
                // Only evict the head occupying this exact slot. A racing reader may
                // already own it, in which case removing the next key would not help.
                outcome.evicted = self.take_at(pos.wrapping_sub(PASSIVE_RING_CAPACITY));
            }
        }
        outcome
    }

    fn take_at(&self, pos: usize) -> Option<(PassivePanelKeyEvent, u64)> {
        let slot = &self.slots[pos & PASSIVE_RING_MASK];
        if slot.seq.load(Ordering::Acquire) != pos.wrapping_add(1) {
            return None;
        }
        self.read_idx
            .compare_exchange(
                pos,
                pos.wrapping_add(1),
                Ordering::Relaxed,
                Ordering::Relaxed,
            )
            .ok()?;
        let encoded = slot.val.load(Ordering::Relaxed);
        let session = slot.queue_session.load(Ordering::Relaxed);
        slot.seq
            .store(pos.wrapping_add(PASSIVE_RING_CAPACITY), Ordering::Release);
        Some((PassivePanelKeyEvent::from_non_zero_u64(encoded)?, session))
    }

    pub(super) fn pop(&self) -> Option<(PassivePanelKeyEvent, u64)> {
        loop {
            let pos = self.read_idx.load(Ordering::Relaxed);
            if let Some(event) = self.take_at(pos) {
                // An in-flight producer can finish publishing after clear().
                if event.1 == self.gate.queue_session() {
                    return Some(event);
                }
            } else if self.read_idx.load(Ordering::Relaxed) == pos {
                return None;
            }
        }
    }

    pub(super) fn clear(&self) {
        for _ in 0..PASSIVE_RING_CAPACITY {
            if self.pop().is_none() {
                break;
            }
        }
        self.gate.reset_for_cleared_queue();
    }

    fn acknowledge(&self, (key, session): (PassivePanelKeyEvent, u64)) {
        if is_input_mutating_passive_key(key) {
            self.gate.ack_pending_input(session);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{Arc, atomic::AtomicBool};
    use std::thread;

    #[test]
    fn overflow_leaves_only_retained_input_pending() {
        let ring = LockFreePassiveKeyRing::new();
        let key = PassivePanelKeyEvent::TypeToSearch('a');
        for _ in 0..64 {
            assert!(ring.push(key).pushed);
        }
        let outcome = ring.push(key);
        assert!(outcome.pushed);
        assert_eq!(outcome.evicted, Some((key, ring.gate.queue_session())));
        assert_eq!(ring.gate.pending_input_count(), 64);
        let mut consumed = 0;
        while let Some(event) = ring.pop() {
            ring.acknowledge(event);
            consumed += 1;
        }
        assert_eq!(consumed, 64);
        assert_eq!(ring.gate.pending_input_count(), 0);
        assert!(
            ring.gate
                .set_enabled_for_epoch(true, ring.gate.current_epoch())
        );
    }

    #[test]
    fn action_eviction_only_compensates_input_events() {
        let ring = LockFreePassiveKeyRing::new();
        let action = PassivePanelKeyEvent::Action(cbx_domain::ShortcutAction::SelectNext);
        assert!(ring.push(action).pushed);
        for _ in 1..PASSIVE_RING_CAPACITY {
            assert!(ring.push(PassivePanelKeyEvent::TextInputHandoff).pushed);
        }
        assert!(ring.push(PassivePanelKeyEvent::TextInputSettled).pushed);
        assert_eq!(ring.gate.pending_input_count(), 64);
        assert!(ring.push(action).pushed);
        assert_eq!(ring.gate.pending_input_count(), 63);
    }

    #[test]
    fn exhausted_push_releases_only_its_own_pending_input() {
        let ring = LockFreePassiveKeyRing::new();
        ring.push(PassivePanelKeyEvent::TextInputHandoff);
        let held = ring.pop();
        // A consumer still owns slot zero, so the next lap cannot publish there.
        ring.slots[0].seq.store(1, Ordering::Release);
        ring.write_idx
            .store(PASSIVE_RING_CAPACITY, Ordering::Relaxed);
        ring.read_idx
            .store(PASSIVE_RING_CAPACITY, Ordering::Relaxed);
        assert!(!ring.push(PassivePanelKeyEvent::TextInputSettled).pushed);
        assert!(ring.pop().is_none());
        assert_eq!(ring.gate.pending_input_count(), 1);
        assert!(held.is_some());
        if let Some(event) = held {
            ring.acknowledge(event);
        }
        assert_eq!(ring.gate.pending_input_count(), 0);
        assert!(
            ring.gate
                .set_enabled_for_epoch(true, ring.gate.current_epoch())
        );
    }

    #[test]
    fn late_publication_after_reset_does_not_reach_the_new_session() {
        let ring = LockFreePassiveKeyRing::new();
        let old = ring.gate.begin_pending_input();
        ring.write_idx.store(1, Ordering::Relaxed);
        ring.clear();
        let key = PassivePanelKeyEvent::TypeToSearch('b');
        assert!(ring.push(key).pushed);
        let slot = &ring.slots[0];
        slot.val.store(
            PassivePanelKeyEvent::TextInputSettled.to_non_zero_u64(),
            Ordering::Relaxed,
        );
        slot.queue_session.store(old, Ordering::Relaxed);
        slot.seq.store(1, Ordering::Release);
        assert_eq!(ring.pop(), Some((key, ring.gate.queue_session())));
        assert_eq!(ring.gate.pending_input_count(), 1);
        assert_eq!(ring.pop(), None);
    }

    #[test]
    fn late_ack_cannot_consume_input_after_queue_reset() {
        let ring = LockFreePassiveKeyRing::new();
        ring.push(PassivePanelKeyEvent::TypeToSearch('a'));
        let old = ring.pop();
        ring.clear();
        ring.push(PassivePanelKeyEvent::TypeToSearch('b'));
        assert!(old.is_some());
        if let Some(event) = old {
            ring.acknowledge(event);
        }
        assert_eq!(ring.gate.pending_input_count(), 1);
        assert!(
            !ring
                .gate
                .set_enabled_for_epoch(true, ring.gate.current_epoch())
        );
        assert!(!ring.gate.is_enabled());
        if let Some(event) = ring.pop() {
            ring.acknowledge(event);
        }
        assert!(
            ring.gate
                .set_enabled_for_epoch(true, ring.gate.current_epoch())
        );
    }

    #[test]
    fn property_lock_free_passive_key_ring_roundtrips_fifo_and_handles_mpmc_concurrency() {
        let ring = Arc::new(LockFreePassiveKeyRing::new());
        assert_eq!(ring.pop(), None);

        let sample = [
            PassivePanelKeyEvent::Action(cbx_domain::ShortcutAction::SelectNext),
            PassivePanelKeyEvent::Action(cbx_domain::ShortcutAction::QuickPasteIndex(3)),
            PassivePanelKeyEvent::TypeToSearch('a'),
            PassivePanelKeyEvent::TypeToSearch('中'),
        ];
        for ev in sample {
            ring.push(ev);
        }
        for expected in sample {
            let event = ring.pop();
            assert_eq!(event, Some((expected, ring.gate.queue_session())));
            if let Some(event) = event {
                ring.acknowledge(event);
            }
        }
        assert_eq!(ring.pop(), None);

        let done = Arc::new(AtomicBool::new(false));
        let mut producers = Vec::new();
        for tid in 0..4u32 {
            let r = Arc::clone(&ring);
            producers.push(thread::spawn(move || {
                for step in 0..300u32 {
                    let ch = char::from_u32(('a' as u32) + ((tid + step) % 26)).unwrap_or('a');
                    r.push(PassivePanelKeyEvent::TypeToSearch(ch));
                }
            }));
        }
        let r_clear = Arc::clone(&ring);
        let d_clear = Arc::clone(&done);
        let clearer = thread::spawn(move || {
            while !d_clear.load(Ordering::Acquire) {
                r_clear.clear();
                thread::yield_now();
            }
        });
        for handle in producers {
            assert!(handle.join().is_ok());
        }
        done.store(true, Ordering::Release);
        assert!(clearer.join().is_ok());
        ring.clear();
        assert_eq!(ring.pop(), None);
        assert_eq!(ring.gate.pending_input_count(), 0);
    }
}
