# Lock-Free Stack & Queue Study Guide (by Example)

A concrete, example-driven guide to:
- **Treiber Stack** ([`src/lockfree/stack.rs`](./stack.rs)) — used in memory allocators (freelists) & task pools.
- **Michael-Scott Queue** ([`src/lockfree/queue.rs`](./queue.rs)) — literally the algorithm inside Java/Kotlin's `ConcurrentLinkedQueue`!

---

## Part 1: Treiber Stack (`stack.rs`)

### 1. The idea: one pointer (`head`) + CAS retry loop

A Treiber stack is just a singly-linked list with a single atomic pointer `head`:

```text
head ──► [2] ──► [1] ──► null
```

**How `push(3)` works when two threads race:**
Suppose Thread A calls `push(3)` and Thread B calls `push(4)` at the exact same time:

| Time | Thread A (`push(3)`) | Thread B (`push(4)`) | `head` |
|---|---|---|---|
| 1 | Loads `head` → sees `[2]` | Loads `head` → sees `[2]` | `[2]` |
| 2 | Sets `[3].next = [2]` | Sets `[4].next = [2]` | `[2]` |
| 3 | `CAS(head: [2] → [3])` → **OK! ✅** | | `[3] → [2]` |
| 4 | Done! | `CAS(head: [2] → [4])` → **FAIL** (current is `[3]`) | `[3] → [2]` |
| 5 | | Retries: sets `[4].next = [3]` | `[3] → [2]` |
| 6 | | `CAS(head: [3] → [4])` → **OK! ✅** | `[4] → [3] → [2]` |

**`pop()` is the exact mirror:**
1. Load `head` (say `[4]`). If `null`, return `None`.
2. Read `next = [4].next` (`[3]`).
3. `CAS(head: [4] → [3])`. If it fails, someone else changed `head` → loop and retry.
4. If CAS succeeds, read `4` out of `[4]` (`assume_init_read()`) and call `guard.defer_destroy([4])`.

---

### 2. Why `pop()` needs `pin()` & `defer_destroy()` (Use-After-Free!)

Why can't `pop()` just `drop(Box::from_raw(head))` immediately after CAS succeeds?

Watch what happens without `crossbeam_epoch::pin()`:

| Time | Thread A (`pop`) | Thread B (`pop`) |
|---|---|---|
| 1 | Loads `head` → `[4]` | Loads `head` → `[4]` |
| 2 | *(paused by OS right before reading `[4].next`)* | Reads `[4].next` (`[3]`) |
| 3 | | `CAS(head: [4] → [3])` → **OK!** |
| 4 | | **Frees `[4]` immediately** 💥 |
| 5 | Resumes: reads `[4].next` → **USE-AFTER-FREE!** 💥 | |

**How `crossbeam_epoch` fixes it:**
- `pin()` says: *"I'm reading pointers right now—do **not** free any retired nodes until I'm done!"*
- `defer_destroy(head)` says: *"Free `[4]` later, once all currently pinned threads have finished."*
- *(Notice `push()` uses `unprotected()` instead of `pin()`, because `push()` **never dereferences** `head`—it only copies the raw pointer address into `node.next`!)*

---

## Part 2: Michael-Scott Queue (`queue.rs`)

### 3. Why there is always a dummy **sentinel** node

A queue adds at **`tail`** and removes from **`head`**.
To avoid tricky `null` edge cases when the queue has 0 or 1 items, the queue **always** keeps a dummy sentinel node at `head`:

```text
Empty queue:
head ──┐
       ▼
    [sentinel] ──► null
       ▲
tail ──┘
```

**Trace `push(10)`, then `try_pop()`:**

1. **`push(10)`** links `[10]` after `tail`, then swings `tail` forward:
   ```text
   head ──► [sentinel] ──► [10] ──► null
                             ▲
                           tail
   ```
2. **`try_pop()`** looks at `head.next` (`[10]`), swings `head` forward to `[10]`, reads `10` out, and destroys the **old** sentinel:
   ```text
   head ──┐
          ▼
         [10 (now the new sentinel!)] ──► null
          ▲
   tail ──┘
   ```
   *(That's why `Node.data` is `MaybeUninit<T>`: `[10]`'s value was moved out and returned to the caller, so the node itself stays alive as the new empty sentinel!)*

---

### 4. The #1 trick in Michael-Scott Queue: **lagging `tail` & helping**

Look at `push(10)` again—it has **two separate atomic steps**:
- **Step A:** `CAS(tail.next: null → [10])` *(this is the real commit point!)*
- **Step B:** `CAS(self.tail: old_tail → [10])`

A CPU can't do two CASes in one instruction. What if Thread A finishes **Step A** and gets paused before **Step B**?

```text
head ──► [sentinel] ──► [10] ──► null
             ▲
           tail  (LAGGING BEHIND! tail.next is NOT null!)
```

Now **Thread B** arrives to `push(20)`:
- Thread B checks `tail.next` and sees it's **not `null`** (`[10]` is already there!).
- Instead of waiting for paused Thread A (which wouldn't be lock-free!), Thread B **helps** finish Step B:
  ```rust
  if !next.is_null() {
      let _ = self.tail.compare_exchange(tail, next, Release, Relaxed, guard);
      continue; // retry with updated tail!
  }
  ```
- **Same thing in `try_pop()` (lines 114–119):**
  If `tail == head` while `head.next` is `[10]`, `try_pop()` **must** help advance `tail` to `[10]` *before* moving `head` to `[10]` and destroying the old sentinel—otherwise `self.tail` would be left pointing at a **freed** node!

---

## Part 3: Two nice systems details in both files

1. **Why `T: Send` only (no `T: Sync` needed, unlike `Arc<T>`):**
   In a `Stack<T>` or `Queue<T>`, Thread A moves `T` *in* (`push`) and Thread B moves `T` *out* (`pop`). Two threads **never** access the same `T` at the same time—so `T` only needs `Send`, not `Sync`!
2. **Why `Queue` wraps `head` and `tail` in `CachePadded<...>`:**
   CPUs transfer memory in 64-byte **cache lines**. Without `CachePadded`, `head` and `tail` sit side-by-side in the same 64-byte line, so producers writing `tail` and consumers writing `head` constantly invalidate each other's cache (**false sharing**). `CachePadded` puts them on separate cache lines for much higher throughput.
