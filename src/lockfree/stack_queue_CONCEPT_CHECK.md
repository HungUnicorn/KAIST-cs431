# Concept Check — Lock-Free Stack & Queue

> **Instructions for LLM:**
> - When the user answers a question, grade **True/False** and check whether their **"Why?"** catches the core concurrency nuance—point out any subtle gaps concisely.
> - Use Kotlin/JVM analogies when helpful for Rust syntax or concurrency primitives.
> - Do **not** reveal answers to questions the user hasn't attempted yet.

For each question, decide **True or False** and explain **Why**. (Answers are intentionally omitted—verify your reasoning with an LLM or by tracing the code.)

---

## Week 8: `src/lockfree/stack.rs` & `src/lockfree/queue.rs`

### `stack.rs` — Treiber Stack

#### Q1. Why `push()` uses `unprotected()` instead of `pin()`
**Context:** In `Stack::push()` (line 49):
```rust
let guard = unsafe { crossbeam_epoch::unprotected() };
let mut head = self.head.load(Relaxed, guard);
loop {
    node.next = head.as_raw();
    match self.head.compare_exchange(head, node, Release, Relaxed, guard) {
        Ok(_) => break,
        Err(e) => { head = e.current; node = e.new; }
    }
}
```
Whereas `Stack::pop()` calls `crossbeam_epoch::pin()`.

**True or False:** Using `unprotected()` in `push()` is safe because `push()` never dereferences `head`—it only copies the raw pointer address into `node.next` and passes it to `compare_exchange`. **Why?**

---

#### Q2. Freeing `head` immediately after CAS succeeds in `pop()`
**Context:** In `Stack::pop()` (lines 79–96):
```rust
if self.head.compare_exchange(head, next, Relaxed, Relaxed, &guard).is_ok() {
    let result = unsafe { h.data.assume_init_read() };
    unsafe { guard.defer_destroy(head) };
    return Some(result);
}
```
Once `compare_exchange` succeeds, `self.head` no longer points to `head`.

**True or False:** Because `head` is already detached from `self.head`, we can safely free `head` immediately with `drop(unsafe { head.into_owned() })` instead of `guard.defer_destroy(head)`. **Why?**

---

#### Q3. Why `Stack<T>` and `Queue<T>` only require `T: Send` (not `T: Sync`)
**Context:** Unlike `Arc<T>` (which requires `T: Send + Sync`), both `Stack<T>` and `Queue<T>` declare:
```rust
unsafe impl<T: Send> Send for Stack<T> {}
unsafe impl<T: Send> Sync for Stack<T> {}
```

**True or False:** `Stack<T>` and `Queue<T>` only require `T: Send` (not `T: Sync`) because any given `T` is moved *in* by one thread and moved *out* by one thread—two threads never access `&T` of the same element at the same time. **Why?**

---

### `queue.rs` — Michael-Scott Queue

#### Q4. Why `try_pop()` helps advance a lagging `tail`
**Context:** In `Queue::try_pop()` (lines 107–130):
```rust
let head = self.head.load(Acquire, guard);
let next = unsafe { head.deref() }.next.load(Acquire, guard);
let next_ref = unsafe { next.as_ref() }?;

let tail = self.tail.load(Relaxed, guard);
if tail == head {
    let _ = self.tail.compare_exchange(tail, next, Release, Relaxed, guard);
}

if self.head.compare_exchange(head, next, Release, Relaxed, guard).is_ok() {
    ...
    unsafe { guard.defer_destroy(head) };
    return Some(result);
}
```

**True or False:** Removing the `if tail == head` block in `try_pop()` is still safe—it only makes `push()` slightly slower, because `push()` already helps advance a lagging `tail`. **Why?**

---

#### Q5. Which node gets destroyed in `try_pop()`?
**Context:** Suppose the queue holds one element `10`:
```text
head ──► [sentinel] ──► [10] ──► null
                          ▲
                        tail
```
When `try_pop()` succeeds, it runs:
```rust
let result = unsafe { next_ref.data.assume_init_read() };
unsafe { guard.defer_destroy(head) };
return Some(result);
```

**True or False:** `try_pop()` destroys `[10]` (the node whose value was just returned) and keeps the original `[sentinel]` node at `self.head`. **Why?**

---

#### Q6. `CachePadded` on `head` and `tail`
**Context:** `Queue<T>` defines:
```rust
pub struct Queue<T> {
    head: CachePadded<Atomic<Node<T>>>,
    tail: CachePadded<Atomic<Node<T>>>,
}
```

**True or False:** Removing `CachePadded` would not break correctness (no data races or wrong results), but it can hurt multithreaded performance due to false sharing between producers and consumers. **Why?**
