# Concept Check — `arc.rs`

> **Instructions for LLM:**
> - When the user answers a question, grade **True/False** and check whether their **"Why?"** catches the core concurrency nuance—point out any subtle gaps concisely.
> - Use Kotlin/JVM analogies when helpful for Rust syntax or concurrency primitives.
> - Do **not** reveal answers to questions the user hasn't attempted yet.

For each question, decide **True or False** and explain **Why**. (Answers are intentionally omitted—verify your reasoning with an LLM or by tracing the code.)

---

## Week 7: `homework/src/arc.rs` (`Arc<T>`)

### Q1. Why `Arc<T>` requires `T: Send + Sync`
**Context:** Lines 160–161 define:
```rust
unsafe impl<T: Sync + Send> Send for Arc<T> {}
unsafe impl<T: Sync + Send> Sync for Arc<T> {}
```
`ArcInner<T>` stores `count: AtomicUsize` and `data: T`.

**True or False:** Because `Arc` uses an `AtomicUsize` for reference counting, wrapping any type `T` in `Arc<T>` makes `T` thread-safe—so `Arc<RefCell<i32>>` (a non-thread-safe mutable container) can safely be shared across threads. **Why?**

---

### Q2. Can `is_unique()` race with `Arc::clone()`?
**Context:** Look at `get_mut` and `is_unique` (lines 210–223):
```rust
pub fn get_mut(this: &mut Self) -> Option<&mut T> {
    if this.is_unique() {
        Some(unsafe { Self::get_mut_unchecked(this) })
    } else {
        None
    }
}

fn is_unique(&mut self) -> bool {
    self.inner().count.load(Ordering::SeqCst) == 1
}
```
**True or False:** If `is_unique()` observes `count == 1`, it is impossible for any other thread to call `Arc::clone()` on the same allocation before `get_mut()` returns `Some(&mut T)`. **Why?**

---

### Q3. Why `try_unwrap()` calls `mem::forget(this)`
**Context:** Look at `try_unwrap` (lines 323–337):
```rust
pub fn try_unwrap(this: Self) -> Result<T, Self> {
    if this
        .inner()
        .count
        .compare_exchange(1, 0, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        return Err(this);
    }
    let ptr = this.ptr;
    mem::forget(this);
    let inner = unsafe { *Box::from_raw(ptr.as_ptr()) };
    Ok(inner.data)
}
```
**True or False:** Removing `mem::forget(this)` is harmless because `count` is already `0`, so when `Arc::drop` runs at the end of `try_unwrap`, `count_before_sub == 1` will be `false` and nothing bad will happen. **Why?**

---

### Q4. `Drop::drop()` — `fetch_sub(1) == 1` vs. separate `load() == 0`
**Context:** Look at `Drop::drop` (lines 440–446):
```rust
fn drop(&mut self) {
    let count_before_sub = self.inner().count.fetch_sub(1, Ordering::SeqCst);
    if count_before_sub == 1 {
        let inner = unsafe { Box::from_raw(self.ptr.as_ptr()) };
        drop(inner);
    }
}
```
Suppose someone rewrites it to ignore the return value of `fetch_sub` and check `load()` separately:
```rust
fn drop(&mut self) {
    self.inner().count.fetch_sub(1, Ordering::SeqCst);
    if self.inner().count.load(Ordering::SeqCst) == 0 {
        let inner = unsafe { Box::from_raw(self.ptr.as_ptr()) };
        drop(inner);
    }
}
```
**True or False:** When Thread A and Thread B drop the last two `Arc` clones concurrently, both versions are equally safe—only one thread will free `inner`. **Why?**

---

### Q5. Clone-on-write in `make_mut()`
**Context:** Look at `make_mut` (lines 367–374):
```rust
pub fn make_mut(this: &mut Self) -> &mut T {
    if this.is_unique() {
        return unsafe { Self::get_mut_unchecked(this) };
    }
    let cloned_data = (**this).clone();
    *this = Arc::new(cloned_data);
    unsafe { Self::get_mut_unchecked(this) }
}
```
Suppose `let mut a = Arc::new(vec![1, 2]);` and `let b = Arc::clone(&a);`, and then we run `Arc::make_mut(&mut a).push(3);`.

**True or False:** After `push(3)`, `*b` will also contain `[1, 2, 3]` because `a` and `b` were cloned from the same `Arc`. **Why?**

---

### Q6. Memory ordering in `Arc::clone()` vs. `Arc::drop()`
**Context:** In Rust's standard library `std::sync::Arc`, `clone()` uses `Ordering::Relaxed` for `fetch_add(1)`, while `drop()` uses `Ordering::Release` for `fetch_sub(1)` followed by `fence(Ordering::Acquire)` before freeing `ArcInner`.

**True or False:** Using `Ordering::Relaxed` for `fetch_add(1)` in `clone()` is completely safe, even on weak-memory CPUs like ARM, as long as `drop()` still uses `Release`/`Acquire`. **Why?**
