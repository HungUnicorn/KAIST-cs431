# Concurrent Programming in Rust

Based on the curriculum of [KAIST CS431 (Concurrent Programming)](https://github.com/kaist-cp/cs431), this repository demonstrates hands-on expertise in multithreading, hardware memory models, and concurrent memory management.

## Verifying Understanding

See the `CONCEPT_CHECK` files for curated **True/False + Why?** questions:
- [`homework/src/hello_server/CONCEPT_CHECK.md`](./homework/src/hello_server/CONCEPT_CHECK.md) (Weeks 1 & 3)
- [`homework/src/arc_CONCEPT_CHECK.md`](./homework/src/arc_CONCEPT_CHECK.md) (Week 7)
- [`src/lockfree/stack_queue_CONCEPT_CHECK.md`](./src/lockfree/stack_queue_CONCEPT_CHECK.md) (Week 8)

**How to use it:**
1. Pick a section and answer each question yourself (**True/False** plus a brief explanation of **why**).
2. Answers are intentionally omitted so you can't accidentally peek—paste your answers (along with the questions) to an LLM and ask it to verify and critique your reasoning.

## Learning Schedule

| Week | Focus Area | Core Topics & Implementations | Real-World Popularity |
| :--- | :--- | :--- | :--- |
| **1** | Foundations of Concurrency | Multithreading review, race conditions; Parallel TCP Web Server (`homework/src/hello_server/tcp.rs`) | **High** — Core backend & systems fundamentals |
| **2** | Systems Rust & Unsafe Memory | Safe vs. unsafe Rust, memory layout, raw pointers; Doubly Linked List (`homework/src/linked_list.rs`) | **Medium** — Unsafe Rust is useful; hand-written linked lists are rare |
| **3** | Lock-Based Concurrency (API) | Mutual exclusion & synchronization; Concurrent Cache & Thread Pool (`homework/src/hello_server/cache.rs`, `thread_pool.rs`) | **High** — Used everywhere in production services & runtimes |
| **4** | Lock Implementation | SpinLock, TicketLock, MCS & CLH queue locks (`src/lock/{spinlock,ticketlock,mcslock,clhlock,mcsparkinglock}.rs`, `tests/lock/`) | **Medium** — Used inside OS kernels (Linux `qspinlock`) & runtimes (Java AQS), rarely written by app devs |
| **5** | Lock-Based Applications | Hand-over-hand lock coupling, fine-grained concurrent linked lists (`homework/src/list_set`) | **Low** — Mostly textbook (though optimistic validation is used in concurrent B-trees/DBs) |
| **6** | Behavior-Oriented Concurrency (API) | Cowns, asynchronous message passing, `when!` clause (`homework/src/boc.rs`) | **Low** — Research (Microsoft Project Verona), not mainstream |
| **7** | Lock-Free Concurrency (Concepts) | Atomic reference counting, CAS, clone-on-write; simplified `Arc<T>` (`homework/src/arc.rs`) | **High** — Foundation of Rust `Arc`, C++ `shared_ptr`, and all lock-free code |
| **8** | Lock-Free Data Structures | Treiber Stack & Michael-Scott Queue (`src/lockfree/{stack,queue}.rs`) | **High** — Used in Java `ConcurrentLinkedQueue`, allocator freelists, and task queues |
| **9** | Lock-Free Data Structures | Elimination Backoff Stack (`homework/src/elim_stack`)  | **Low** — Academic trick; real systems use per-thread pools or work-stealing deques |
| **10** | Lock-Free Data Structures | Harris lock-free linked list & marked pointers (`src/lockfree/list.rs`); logical vs. physical deletion | **Medium** — Techniques (bit-tagging, logical deletion) are widely reused (e.g., Java `ConcurrentSkipListMap`) |
| **11** | Lock-Free Data Structures | Lock-free extensible hash table (Split-Ordered List), concurrent growable array (`homework/src/hash_table`) | **Medium** — Used in Intel TBB, Microsoft PPL, `liburcu`; most maps use faster array/sharded designs |
| **12** | Concurrency Specification | Correctness criteria, Linearizability, identifying linearization points | **High** — Essential mental model for reasoning about & debugging concurrent code |
| **13** | Safe Memory Reclamation (SMR) | Hazard Pointers (`homework/src/hazard_pointer`), Epoch-Based Reclamation (EBR), solving ABA problem | **High** — Powers `crossbeam-epoch`, Meta Folly, C++26 `std::hazard_pointer`, and Linux RCU |
| **14** | Behavior-Oriented Concurrency (Engine) | Multi-core scheduler implementation for message-passing systems | **Low** — Research prototype (Project Verona), not mainstream |
| **15** | Final Synthesis | Full test suite execution and dynamic analysis with ThreadSanitizer & AddressSanitizer | **High** — Standard debugging & verification tools in systems engineering |

## Build & Test

### Prerequisites
- Rust 1.80+ (Nightly toolchain recommended for sanitizer instrumentation)
- Clang / LLVM (`llvm-symbolizer`)

### Running the Test Suite

```bash
# Run tests for core primitives
cargo test

# Run homework assignments & lock-free benchmarks
cd homework
cargo test
```

### Running with LLVM Sanitizers (Linux / macOS)

```bash
cd homework
source scripts/grade-utils.sh

# Run under AddressSanitizer (detect memory corruption & use-after-free)
cargo_asan test --test hazard_pointer

# Run under ThreadSanitizer (detect data races & memory ordering violations)
cargo_tsan test --test growable_array
```

---
