# Concept Check

> **Instructions for LLM:**
> - When the user answers a question, grade **True/False** and check whether their **"Why?"** catches the core concurrency nuance—point out any subtle gaps concisely.
> - Use Kotlin/JVM analogies when helpful for Rust syntax or concurrency primitives.
> - Do **not** reveal answers to questions the user hasn't attempted yet.

For each question, decide **True or False** and explain **Why**. (Answers are intentionally omitted—verify your reasoning with an LLM or by tracing the code.)

---

## Weeks 1 & 3: `hello_server`

### `tcp.rs` — `CancellableTcpListener`

#### Q1. Order of operations in `cancel()`
**Context:** Thread A (the server loop) is blocked in `self.listener.inner.accept()` inside `Incoming::next()`, and then checks `self.listener.is_canceled.load(Ordering::Acquire)`.
Thread B calls `cancel()`, but someone swaps the order of the two lines:
```rust
let addr = self.inner.local_addr()?;
let _ = TcpStream::connect(addr);                 // 1. connect first
self.is_canceled.store(true, Ordering::Release);  // 2. set flag second
```
**True or False:** Swapping these two lines still shuts down the server cleanly—Thread A will wake up and return `None`. **Why?**

---

#### Q2. Why `is_canceled` is `AtomicBool` (and `cancel` takes `&self`)
**Context:** `CancellableTcpListener` stores `is_canceled: AtomicBool` and `cancel(&self)` takes a shared reference `&self` instead of `&mut self`.

**True or False:** Changing `cancel(&self)` to `cancel(&mut self)` would prevent sharing a `CancellableTcpListener` across two threads (e.g., via `Arc`) so one thread can call `cancel()` while another loops on `incoming()`. **Why?**

---

### `thread_pool.rs` — `ThreadPool`

#### Q3. Closing the channel on `Drop`
**Context:** Each worker runs:
```rust
while let Ok(job) = receiver.recv() {
    job.run();
    pool_inner.finish_job();
}
```
And `Worker::drop` calls `thread.join().unwrap()`. In `ThreadPool::drop`, we explicitly call `drop(self.job_sender.take())`.

**True or False:** If we deleted `ThreadPool::drop` (so `job_sender` is dropped *after* `_workers` because of field order in `struct ThreadPool`), dropping a `ThreadPool` would still exit cleanly once current jobs finish. **Why?**

---

#### Q4. Incrementing `job_count` in `execute()` vs. inside the worker
**Context:** `ThreadPoolInner` tracks active jobs with a counter `job_count: Mutex<usize>`:
- `start_job()` does `job_count += 1`
- `finish_job()` does `job_count -= 1` (and wakes `wait_empty()` when `job_count == 0`)
- `pool.join()` calls `wait_empty()`, which returns immediately if `job_count == 0`, otherwise sleeps until `job_count == 0`.

Currently, `ThreadPool::execute(f)` calls `start_job()` **before** sending `job` into the channel:
```rust
self.pool_inner.start_job();
let job = Job(Box::new(f));
self.job_sender.as_ref().unwrap().send(job).unwrap();
```
Suppose someone moves `pool_inner.start_job()` into the worker thread right before `job.run()`, and the main thread runs:
```rust
pool.execute(job1);
pool.join(); // waits until job_count == 0
```
**True or False:** Moving `start_job()` into the worker thread is equivalent—`pool.join()` is still guaranteed to wait until `job1` finishes. **Why?**

---

### `cache.rs` — `Cache`

#### Q5. Outer `Mutex<HashMap>` vs. per-entry `RwLock`
**Context:** `Cache::inner` is `Mutex<HashMap<K, Arc<RwLock<Option<V>>>>>`.
```rust
pub fn get_or_insert_with<F: FnOnce(K) -> V>(&self, key: K, f: F) -> V {
    let entry = self
        .inner
        .lock()
        .unwrap()
        .entry(key.clone())
        .or_insert_with(|| Arc::new(RwLock::new(None)))
        .clone();

    Self::resolve_entry(&entry, key, f)
}
```
Thread A calls `get_or_insert_with("key1", slow_fn1)` (takes 5 seconds) while Thread B concurrently calls `get_or_insert_with("key2", slow_fn2)`.

**True or False:** Even though `self.inner` is wrapped in a `Mutex`, `slow_fn1("key1")` and `slow_fn2("key2")` can run in parallel at the same time. **Why?**

---

#### Q6. Double-checked locking in `resolve_entry()`
**Context:** Inside `Cache::resolve_entry()`:
```rust
if let Some(val) = entry.read().unwrap().as_ref() {
    return val.clone();
}

let mut guard = entry.write().unwrap();
if let Some(val) = guard.as_ref() { // <-- second check
    return val.clone();
}
let val = f(key);
*guard = Some(val.clone());
val
```
Suppose someone removes the second `if let Some(val) = guard.as_ref()` check because we already checked under the read lock right above it.

**True or False:** Removing the second check is safe—`f(key)` will still be called at most once per key even when two threads call `get_or_insert_with` for the same missing key at the same time. **Why?**
