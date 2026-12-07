//! Split-ordered linked list.

use core::mem::MaybeUninit;
use core::sync::atomic::AtomicUsize;
use core::sync::atomic::Ordering::*;

use crossbeam_epoch::{Guard, Owned, Shared};
use cs431::lockfree::list::{Cursor, List, Node};

use super::growable_array::GrowableArray;
use crate::ConcurrentMap;

/// Lock-free map from `usize` in range \[0, 2^63-1\] to `V`.
///
/// NOTE: We don't care about hashing in this homework for simplicity.
#[derive(Debug)]
pub struct SplitOrderedList<V> {
    /// Lock-free list sorted by recursive-split order.
    ///
    /// Use `MaybeUninit::uninit()` when creating sentinel nodes.
    list: List<usize, MaybeUninit<V>>,
    /// Array of pointers to the buckets.
    buckets: GrowableArray<Node<usize, MaybeUninit<V>>>,
    /// Number of buckets.
    size: AtomicUsize,
    /// Number of items.
    count: AtomicUsize,
}

type SoCursor<'g, V> = Cursor<'g, usize, MaybeUninit<V>>;
type SoNode<V> = Node<usize, MaybeUninit<V>>;

impl<V> Default for SplitOrderedList<V> {
    fn default() -> Self {
        Self::new()
    }
}

impl<V> SplitOrderedList<V> {
    /// `size` is doubled when `count > size * LOAD_FACTOR`.
    const LOAD_FACTOR: usize = 2;

    const MSB: usize = 1 << (usize::BITS - 1);

    /// Creates a new split ordered list.
    pub fn new() -> Self {
        Self {
            list: List::new(),
            buckets: GrowableArray::new(),
            size: AtomicUsize::new(2),
            count: AtomicUsize::new(0),
        }
    }

    fn sentinel_key(bucket_index: usize) -> usize {
        bucket_index.reverse_bits()
    }

    fn regular_key(key: usize) -> usize {
        (key | Self::MSB).reverse_bits()
    }

    fn parent_bucket(bucket_index: usize) -> usize {
        let highest_set_bit = Self::MSB >> bucket_index.leading_zeros();
        bucket_index & !highest_set_bit
    }

    /// Creates a cursor and moves it to the bucket for the given index.  If the bucket doesn't
    /// exist, recursively initializes the buckets.
    fn lookup_bucket<'s>(&'s self, index: usize, guard: &'s Guard) -> SoCursor<'s, V> {
        let bucket = self.buckets.get(index, guard);
        let existing_sentinel = bucket.load(SeqCst, guard);
        if !existing_sentinel.is_null() {
            return Cursor::new(bucket, existing_sentinel);
        }

        let sentinel = if index == 0 {
            self.insert_sentinel(Self::sentinel_key(0), || self.list.head(guard), guard)
        } else {
            let parent = self.lookup_bucket(Self::parent_bucket(index), guard);
            self.insert_sentinel(Self::sentinel_key(index), || parent.clone(), guard)
        };

        let _already_published_by_another_thread =
            bucket.compare_exchange(Shared::null(), sentinel, SeqCst, SeqCst, guard);
        Cursor::new(bucket, sentinel)
    }

    fn insert_sentinel<'s>(
        &'s self,
        sentinel_key: usize,
        search_start: impl Fn() -> SoCursor<'s, V>,
        guard: &'s Guard,
    ) -> Shared<'s, SoNode<V>> {
        let mut sentinel = Owned::new(Node::new(sentinel_key, MaybeUninit::uninit()));
        loop {
            let (found, mut cursor) = Self::search_from(search_start(), sentinel_key, guard);
            if found {
                return cursor.curr();
            }
            match cursor.insert(sentinel, guard) {
                Ok(()) => return cursor.curr(),
                Err(rejected) => sentinel = rejected,
            }
        }
    }

    fn search_from<'s>(
        start: SoCursor<'s, V>,
        so_key: usize,
        guard: &'s Guard,
    ) -> (bool, SoCursor<'s, V>) {
        loop {
            let mut cursor = start.clone();
            if let Ok(found) = cursor.find_harris_michael(&so_key, guard) {
                return (found, cursor);
            }
        }
    }

    /// Moves the bucket cursor returned from `lookup_bucket` to the position of the given key.
    /// Returns `(size, found, cursor)`
    fn find<'s>(&'s self, key: &usize, guard: &'s Guard) -> (usize, bool, SoCursor<'s, V>) {
        let size = self.size.load(SeqCst);
        let bucket_start = self.lookup_bucket(key % size, guard);
        let (found, cursor) = Self::search_from(bucket_start, Self::regular_key(*key), guard);
        (size, found, cursor)
    }

    fn grow_if_overloaded(&self, observed_size: usize, new_count: usize) {
        if new_count > observed_size * Self::LOAD_FACTOR {
            let _already_grown_by_another_thread =
                self.size
                    .compare_exchange(observed_size, observed_size * 2, SeqCst, SeqCst);
        }
    }

    fn assert_valid_key(key: usize) {
        assert!(key.leading_zeros() != 0);
    }
}

impl<V> ConcurrentMap<usize, V> for SplitOrderedList<V> {
    fn lookup<'a>(&'a self, key: &usize, guard: &'a Guard) -> Option<&'a V> {
        Self::assert_valid_key(*key);

        let (_, found, cursor) = self.find(key, guard);
        // SAFETY: only sentinel nodes hold uninitialized values, and `find` stops at regular keys.
        found.then(|| unsafe { cursor.lookup().assume_init_ref() })
    }

    fn insert(&self, key: usize, value: V, guard: &Guard) -> Result<(), V> {
        Self::assert_valid_key(key);

        let mut node = Owned::new(Node::new(Self::regular_key(key), MaybeUninit::new(value)));
        let observed_size = loop {
            let (size, found, mut cursor) = self.find(&key, guard);
            if found {
                // SAFETY: `node` was created with an initialized value.
                return Err(unsafe { (*node.into_box()).into_value().assume_init() });
            }
            match cursor.insert(node, guard) {
                Ok(()) => break size,
                Err(rejected) => node = rejected,
            }
        };

        let new_count = self.count.fetch_add(1, SeqCst) + 1;
        self.grow_if_overloaded(observed_size, new_count);
        Ok(())
    }

    fn delete<'a>(&'a self, key: &usize, guard: &'a Guard) -> Result<&'a V, ()> {
        Self::assert_valid_key(*key);

        loop {
            let (_, found, mut cursor) = self.find(key, guard);
            if !found {
                return Err(());
            }
            if let Ok(value) = cursor.delete(guard) {
                self.count.fetch_sub(1, SeqCst);
                // SAFETY: only sentinel nodes hold uninitialized values, and they are never
                // deleted.
                return Ok(unsafe { value.assume_init_ref() });
            }
        }
    }
}
