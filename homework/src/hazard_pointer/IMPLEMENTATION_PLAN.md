# Hazard Pointer Implementation Plan

## Core Components
- **`HazardBag` (Global Slot Pool)**: The shared, grow-only lock-free linked list (holds `head: AtomicPtr<HazardSlot>`) that owns all slots across all threads. Slots are never unlinked while the bag is alive (avoiding a chicken-and-egg reclamation problem); they are only freed in `HazardBag::drop` when no threads can access the bag anymore.
- **`HazardSlot`**: A single node in the `HazardBag` list (`{ active, hazard, next }`) — one "parking spot" holding one protected pointer (`hazard`) and whether a `Shield` currently occupies it (`active`). Inactive slots are recycled by future threads.
- **`Shield`**: An RAII handle (acquires a `HazardSlot` on `new`, automatically clears and releases it on `Drop`) that a thread uses to publish a pointer (`set`) and confirm it is still reachable (`validate`).
- **`RetiredSet`**: A thread-local list of unlinked pointers waiting to be freed. When enough pointers accumulate (or `collect()` is called), it snapshots all protected pointers from the `HazardBag` and frees any retired pointer not in that snapshot.

```text
HazardBag (head) ──► [ HazardSlot: active, hazard, next ] ──► [ HazardSlot ] ──► null
                            ▲
                         Shield (RAII handle renting one slot)
```

## Ground Rules
- Use `Ordering::SeqCst` for all atomic accesses (Part 2 / relaxed orderings is cancelled; TSan expects `SeqCst`).
- Do **not** use `std::mem::transmute` (use `.cast()` for `*mut T` → `*mut ()`).
- Free all heap allocations cleanly so AddressSanitizer (`cargo_asan`) reports zero leaks.

---

## Step 1: Global Slot Pool (`hazard.rs`)
- [x] `HazardSlot::new`: initialize `active = true` (prevents another thread from stealing the slot before it is returned), `hazard = null`, `next = null`.
- [x] `HazardBag::try_acquire_inactive`: traverse `self.head`, check `!active`, and atomically claim with `compare_exchange(false, true, SeqCst, SeqCst)`.
- [x] `HazardBag::acquire_slot`: try `try_acquire_inactive()` first; otherwise allocate via `Box::into_raw(Box::new(HazardSlot::new()))` and push onto `self.head` with a CAS loop.
- [x] `HazardBag::all_hazards`: traverse `self.head` and collect all non-null `slot.hazard` pointers into a `HashSet<*mut ()>`.
- [x] `HazardBag::drop`: traverse `self.head` and reclaim every slot with `Box::from_raw(curr)` (reading `slot.next.cast_mut()` before dropping `slot`).

## Step 2: `Shield` (`hazard.rs`)
- [x] `Shield::set`: store `pointer.cast()` into `slot.hazard` with `Ordering::SeqCst`.
- [x] `Shield::validate`: load `src` with `Ordering::SeqCst`; return `Ok(())` if equal to `pointer`, else `Err(current)`.
- [x] `Shield::drop`: call `self.clear()` **before** setting `slot.active` to `false` so another thread cannot recycle the slot and have its hazard pointer overwritten.
```

---

## Step 3: Deferred Reclamation (`retire.rs`) — Next
- [ ] `RetiredSet::retire`:
  - Push `(pointer.cast(), free::<T>)` onto `self.inner`.
  - If `self.inner.len() >= Self::THRESHOLD`, call `self.collect()`.
- [ ] `RetiredSet::collect`:
  - Snapshot active hazard pointers: `let hazards = self.hazards.all_hazards();`
  - Use `self.inner.retain(|&(ptr, free)| ...)`:
    - Keep (`true`) if `hazards.contains(&ptr)`.
    - Otherwise call `unsafe { free(ptr) }` and remove (`false`).

### Checkpoint 2
```bash
cargo +stable test --manifest-path homework/Cargo.toml --lib hazard_pointer::retire::tests
```

---

## Step 4: Integration Tests & Grader
- [ ] Run lock-free integration tests (`counter`, `counter_sleep`, `stack`, `queue`, `stack_queue`):
  ```bash
  cargo +stable test --manifest-path homework/Cargo.toml --test hazard_pointer
  ```
- [ ] Run full grading script (linters, ASan, TSan) from `homework/`:
  ```bash
  ./scripts/grade-hazard_pointer.sh
  ```
  *(Note: fix the unstable `if let ... && ...` at `homework/src/list_set/optimistic_fine_grained.rs:119` if running on Rust 1.85.0.)*
