# `Arc<T>` Study Guide (by Example)

Every key concept in `homework/src/arc.rs`, explained with small concrete examples.

---

## 1. The basics: counting owners (`new`, `clone`, `drop`)

In Kotlin, the JVM Garbage Collector frees an object when nobody points to it. Rust has no GC, so `Arc<T>` keeps a **counter** right next to the data on the heap:

```rust
let a = Arc::new(String::from("hi")); // Heap: { count: 1, data: "hi" }
let b = Arc::clone(&a);               // Heap: { count: 2, data: "hi" }  (no copy of "hi"!)
drop(a);                              // Heap: { count: 1, data: "hi" }  (still alive!)
drop(b);                              // Heap: { count: 0 } -> FREED!
```

That's all `Arc` is: **one heap box + an atomic counter**. Whoever drops `count` from **`1 → 0`** frees the box.

---

## 2. `Arc` only protects the counter, NOT the data (`Send` + `Sync`)

Suppose two threads share an `Arc`:
- **`Arc<Mutex<i32>>` (OK ✅):** Thread A locks the `Mutex`, does `*x += 1`, unlocks. Thread B waits its turn.
- **`Arc<RefCell<i32>>` (BROKEN ❌):** `RefCell` has no lock—just a plain integer borrow flag. Thread A and Thread B both call `.borrow_mut()` at the same time → **data race!**

Rust stops this at compile time with two traits:
- **`Send`**: safe to **move** `T` to another thread (needed because *another* thread might drop the last `Arc` and destroy `T`).
- **`Sync`**: safe for two threads to **share `&T`** at the same time (needed because two `Arc` clones both dereference to `&T`).

`RefCell` is not `Sync`, so Rust refuses to let you send `Arc<RefCell<i32>>` to another thread.

---

## 3. Mutating or unpacking an `Arc`: `get_mut`, `make_mut`, `try_unwrap`

Watch what happens with a concrete `Vec`:

```rust
let mut a = Arc::new(vec![1, 2]); // count = 1

// 1) get_mut: only works when count == 1 (you're the sole owner)
Arc::get_mut(&mut a).unwrap().push(3);  // a = [1, 2, 3]

let b = Arc::clone(&a);                 // count = 2 (a and b share [1, 2, 3])
assert!(Arc::get_mut(&mut a).is_none()); // None! Because b also owns it.

// 2) make_mut (clone-on-write): count > 1, so it makes a PRIVATE copy for `a`
Arc::make_mut(&mut a).push(99);
// Now:
//   a points to a NEW Arc: [1, 2, 3, 99] (count = 1)
//   b still points to OLD: [1, 2, 3]     (count = 1)

// 3) try_unwrap: pull the Vec out if count == 1
let v: Vec<i32> = Arc::try_unwrap(b).unwrap(); // v = [1, 2, 3]
```

**One crucial detail in `try_unwrap`:**
Once `try_unwrap` unpacks `b` and frees `b`'s heap box with `Box::from_raw`, `b` is still a local variable! If we didn't call `mem::forget(b)`, Rust would run `Arc::drop(&mut b)` at the end of `try_unwrap`, which calls `b.inner().count.fetch_sub(1)` on **already-freed memory** (use-after-free!).

---

## 4. Why `Drop` MUST check `fetch_sub(1)`'s return value (not a separate `load`)

Suppose `count == 2`, and **Thread A** and **Thread B** drop the last two `Arc`s at the exact same time.

### ❌ Broken version (`fetch_sub` and `load` as two separate steps):

| Time | Thread A | Thread B | `count` |
|---|---|---|---|
| 1 | `fetch_sub(1)` | | `2 → 1` |
| 2 | | `fetch_sub(1)` | `1 → 0` |
| 3 | `load()` → sees **`0`**! | `load()` → sees **`0`**! | `0` |
| 4 | **frees heap box** 💥 | **frees SAME heap box** 💥 | **DOUBLE-FREE!** |

### ✅ Correct version (`let old = fetch_sub(1); if old == 1 { free }`):

CPU hardware guarantees `fetch_sub(1)` runs `read → subtract → write` as **one indivisible step** (one core finishes before the other starts):

| Time | Thread A | Thread B | `count` |
|---|---|---|---|
| 1 | `fetch_sub(1)` → returns **`2`** | | `2 → 1` |
| 2 | `2 == 1` is false → does nothing | `fetch_sub(1)` → returns **`1`** | `1 → 0` |
| 3 | | `1 == 1` is true → **frees heap box** ✅ | `0` |

Exactly **one** thread gets `1`, so the box is freed **once**.

---

## 5. Memory ordering: why `drop()` needs `Release`/`Acquire`, but `clone()` only needs `Relaxed`

### Why `drop()` breaks with `Relaxed`
Suppose Thread A reads `arc.data` (`"hello"`) and then drops `a`, while Thread B drops the last clone `b`:

| What Thread A wrote | What the CPU is allowed to reorder with `Relaxed` |
|---|---|
| 1. `println!("{}", *a);` | 1. `a.count.fetch_sub(1, Relaxed)` (`2 → 1`) |
| 2. `a.count.fetch_sub(1, Relaxed)` | *(Meanwhile Thread B drops `b`: `1 → 0` and **FREES `"hello"`**!)* |
| | 2. `println!("{}", *a);` → **reads freed memory!** 💥 |

With **`Release`** on `fetch_sub` and an **`Acquire` fence** before freeing, the CPU is **forbidden** from moving Thread A's read past `fetch_sub`. Thread B is guaranteed to see all of Thread A's reads/writes finished before freeing `"hello"`.

### Why `clone()` is fine with `Relaxed`
Suppose Thread A already has `a` (`count = 1`) and runs `let b = a.clone();`:
- Can another thread free `a`'s box during `clone()`? **No!** `a` itself is alive, so `count` is at least `1` and can never hit `0`.
- Does Thread A need to re-sync `"hello"`? **No!** Thread A already has `a`, so `"hello"` was already synced when `a` was created or sent to Thread A.
- All `clone()` needs is for `count` to go `1 → 2` without losing an increment—and `Relaxed` `fetch_add(1)` already guarantees that!
