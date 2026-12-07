//! Growable array.

use core::fmt::Debug;
use core::mem::{self, ManuallyDrop};
use core::sync::atomic::Ordering::*;

use crossbeam_epoch::{Atomic, Guard, Owned, Shared, unprotected};

/// Growable array of `Atomic<T>`.
///
/// This is more complete version of the dynamic sized array from the paper. In the paper, the
/// segment table is an array of arrays (segments) of pointers to the elements. In this
/// implementation, a segment contains the pointers to the elements **or other child segments**. In
/// other words, it is a tree that has segments as internal nodes.
///
/// # Example run
///
/// Suppose `SEGMENT_LOGSIZE = 3` (segment size 8).
///
/// When a new `GrowableArray` is created, `root` is initialized with `Atomic::null()`.
///
/// ```text
///                          +----+
///                          |root|
///                          +----+
/// ```
///
/// When you store element `cat` at the index `0b001`, it first initializes a segment.
///
/// ```text
///                          +----+
///                          |root|
///                          +----+
///                            | height: 1
///                            v
///                 +---+---+---+---+---+---+---+---+
///                 |111|110|101|100|011|010|001|000|
///                 +---+---+---+---+---+---+---+---+
///                                           |
///                                           v
///                                         +---+
///                                         |cat|
///                                         +---+
/// ```
///
/// When you store `fox` at `0b111011`, it is clear that there is no room for indices larger than
/// `0b111`. So it first allocates another segment for upper 3 bits and moves the previous root
/// segment (`0b000XXX` segment) under the `0b000XXX` branch of the the newly allocated segment.
///
/// ```text
///                          +----+
///                          |root|
///                          +----+
///                            | height: 2
///                            v
///                 +---+---+---+---+---+---+---+---+
///                 |111|110|101|100|011|010|001|000|
///                 +---+---+---+---+---+---+---+---+
///                                               |
///                                               v
///                                      +---+---+---+---+---+---+---+---+
///                                      |111|110|101|100|011|010|001|000|
///                                      +---+---+---+---+---+---+---+---+
///                                                                |
///                                                                v
///                                                              +---+
///                                                              |cat|
///                                                              +---+
/// ```
///
/// And then, it allocates another segment for `0b111XXX` indices.
///
/// ```text
///                          +----+
///                          |root|
///                          +----+
///                            | height: 2
///                            v
///                 +---+---+---+---+---+---+---+---+
///                 |111|110|101|100|011|010|001|000|
///                 +---+---+---+---+---+---+---+---+
///                   |                           |
///                   v                           v
/// +---+---+---+---+---+---+---+---+    +---+---+---+---+---+---+---+---+
/// |111|110|101|100|011|010|001|000|    |111|110|101|100|011|010|001|000|
/// +---+---+---+---+---+---+---+---+    +---+---+---+---+---+---+---+---+
///                   |                                            |
///                   v                                            v
///                 +---+                                        +---+
///                 |fox|                                        |cat|
///                 +---+                                        +---+
/// ```
///
/// Finally, when you store `owl` at `0b000110`, it traverses through the `0b000XXX` branch of the
/// height 2 segment and arrives at its `0b110` leaf.
///
/// ```text
///                          +----+
///                          |root|
///                          +----+
///                            | height: 2
///                            v
///                 +---+---+---+---+---+---+---+---+
///                 |111|110|101|100|011|010|001|000|
///                 +---+---+---+---+---+---+---+---+
///                   |                           |
///                   v                           v
/// +---+---+---+---+---+---+---+---+    +---+---+---+---+---+---+---+---+
/// |111|110|101|100|011|010|001|000|    |111|110|101|100|011|010|001|000|
/// +---+---+---+---+---+---+---+---+    +---+---+---+---+---+---+---+---+
///                   |                        |                   |
///                   v                        v                   v
///                 +---+                    +---+               +---+
///                 |fox|                    |owl|               |cat|
///                 +---+                    +---+               +---+
/// ```
///
/// When the array is dropped, only the segments are dropped and the **elements must not be
/// dropped/deallocated**.
///
/// ```text
///                 +---+                    +---+               +---+
///                 |fox|                    |owl|               |cat|
///                 +---+                    +---+               +---+
/// ```
///
/// Instead, it should be handled by the container that the elements actually belong to. For
/// example, in `SplitOrderedList` the destruction of elements are handled by the inner `List`.
#[derive(Debug)]
pub struct GrowableArray<T> {
    root: Atomic<Segment<T>>,
}

const SEGMENT_LOGSIZE: usize = 10;
const SEGMENT_INDEX_MASK: usize = (1 << SEGMENT_LOGSIZE) - 1;
const LEAF_HEIGHT: usize = 1;

/// A fixed size array of atomic pointers to other `Segment<T>` or `T`.
///
/// Each segment is either an inner segment with pointers to other, children `Segment<T>` or an
/// element segment with pointers to `T`. This is determined by the height of this segment in the
/// main array, which one needs to track separately. For example, use the main array root's tag.
///
/// Since destructing segments requires its height information, it is not recommended to implement
/// [`Drop`]. Rather, implement and use the custom [`Segment::deallocate`] method that accounts for
/// the height of the segment.
union Segment<T> {
    children: ManuallyDrop<[Atomic<Segment<T>>; 1 << SEGMENT_LOGSIZE]>,
    elements: ManuallyDrop<[Atomic<T>; 1 << SEGMENT_LOGSIZE]>,
}

impl<T> Segment<T> {
    /// Create a new segment filled with null pointers. It is up to the callee to whether to use
    /// this as an intermediate or an element segment.
    fn new() -> Owned<Self> {
        Owned::new(
            // SAFETY: An array of null pointers can be interperted as either an intermediate
            // segment or an element segment.
            unsafe { mem::zeroed() },
        )
    }

    /// Deallocates a segment of `height`.
    ///
    /// # Safety
    ///
    /// - `self` must actually have height `height`.
    /// - There should be no other references to possible children segments.
    unsafe fn deallocate(self, height: usize) {
        if height == LEAF_HEIGHT {
            return;
        }
        let guard = unsafe { unprotected() };
        for child in unsafe { self.children.iter() } {
            let child = child.load(Relaxed, guard);
            if !child.is_null() {
                let child = unsafe { *child.into_owned().into_box() };
                unsafe { child.deallocate(height - 1) };
            }
        }
    }
}

impl<T> Debug for Segment<T> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "Segment")
    }
}

impl<T> Drop for GrowableArray<T> {
    /// Deallocate segments, but not the individual elements.
    fn drop(&mut self) {
        let guard = unsafe { unprotected() };
        let root = self.root.load(Relaxed, guard);
        if root.is_null() {
            return;
        }
        let height = root.tag();
        // SAFETY: `&mut self` guarantees no other thread is using the segments.
        let root = unsafe { *root.with_tag(0).into_owned().into_box() };
        unsafe { root.deallocate(height) };
    }
}

impl<T> Default for GrowableArray<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> GrowableArray<T> {
    /// Create a new growable array.
    pub fn new() -> Self {
        Self {
            root: Atomic::null(),
        }
    }

    /// Returns the reference to the `Atomic` pointer at `index`. Allocates new segments if
    /// necessary.
    pub fn get<'g>(&self, index: usize, guard: &'g Guard) -> &'g Atomic<T> {
        let root = self.grow_to_fit(Self::required_height(index), guard);
        let mut segment = root.with_tag(0);

        for level in (LEAF_HEIGHT..root.tag()).rev() {
            // SAFETY: segments above the leaf level are inner segments and are never freed while
            // the array is alive.
            let slot = unsafe { &segment.deref().children[Self::slot_at_level(index, level)] };
            segment = Self::load_or_create_segment(slot, guard);
        }

        // SAFETY: after descending `height - 1` levels, `segment` is a leaf segment.
        unsafe { &segment.deref().elements[Self::slot_at_level(index, 0)] }
    }

    fn required_height(index: usize) -> usize {
        let significant_bits = (usize::BITS - index.leading_zeros()) as usize;
        significant_bits.div_ceil(SEGMENT_LOGSIZE).max(LEAF_HEIGHT)
    }

    fn slot_at_level(index: usize, level: usize) -> usize {
        (index >> (level * SEGMENT_LOGSIZE)) & SEGMENT_INDEX_MASK
    }

    fn grow_to_fit<'g>(&self, required_height: usize, guard: &'g Guard) -> Shared<'g, Segment<T>> {
        let mut root = self.root.load(SeqCst, guard);
        while root.tag() < required_height {
            let taller_root = if root.is_null() {
                Segment::new().with_tag(required_height)
            } else {
                Self::new_root_above(root)
            };
            root = match self
                .root
                .compare_exchange(root, taller_root, SeqCst, SeqCst, guard)
            {
                Ok(installed) => installed,
                Err(lost_race) => lost_race.current,
            };
        }
        root
    }

    fn new_root_above(old_root: Shared<'_, Segment<T>>) -> Owned<Segment<T>> {
        let new_root = Segment::new();
        // SAFETY: a root taller than the leaf level is an inner segment.
        unsafe { new_root.children[0].store(old_root.with_tag(0), SeqCst) };
        new_root.with_tag(old_root.tag() + 1)
    }

    fn load_or_create_segment<'g>(
        slot: &Atomic<Segment<T>>,
        guard: &'g Guard,
    ) -> Shared<'g, Segment<T>> {
        let existing = slot.load(SeqCst, guard);
        if !existing.is_null() {
            return existing;
        }
        match slot.compare_exchange(Shared::null(), Segment::new(), SeqCst, SeqCst, guard) {
            Ok(created) => created,
            Err(lost_race) => lost_race.current,
        }
    }
}
