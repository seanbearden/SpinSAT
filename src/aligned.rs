//! An allocator that starts every buffer of some size on a cache line.
//!
//! `malloc` aligns to 16 bytes, so in a buffer from it every 64-byte vector
//! read or write touches two cache lines. Starting buffers at a multiple of 64
//! makes the state update almost twice as fast with AVX-512 and changes no
//! result. The programs in this repository install it; a program that uses
//! the library can do the same:
//!
//! ```
//! #[global_allocator]
//! static ALLOCATOR: spinsat::aligned::CacheAligned = spinsat::aligned::CacheAligned;
//! # fn main() { assert_eq!(vec![0.0f64; 1000].as_ptr() as usize % 64, 0); }
//! ```

use std::alloc::{GlobalAlloc, Layout, System};

/// Sizes that are put on a cache line. Smaller ones are not worth it. Larger
/// ones wait for memory whatever their alignment, and the system can grow
/// them without a copy only while it is not asked for one.
const SIZES: std::ops::RangeInclusive<usize> = 1024..=(16 << 20);
const LINE: usize = 64;

/// The system's allocator, with buffers of 1 KB to 16 MB on cache lines.
pub struct CacheAligned;

/// What is asked of the system for `layout`. The same for a buffer's whole
/// life, since it depends on the layout alone.
fn aligned(layout: Layout) -> Layout {
    if SIZES.contains(&layout.size()) {
        layout.align_to(LINE).unwrap_or(layout)
    } else {
        layout
    }
}

// Safety: every call goes to `System`, with the layout `aligned` gives both
// when a buffer is made and when it is freed; that layout has the size asked
// for and at least the alignment asked for.
unsafe impl GlobalAlloc for CacheAligned {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        System.alloc(aligned(layout))
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        System.alloc_zeroed(aligned(layout))
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        System.dealloc(ptr, aligned(layout))
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        // Safety: the caller guarantees `new_size` is valid for this alignment.
        let new_layout = Layout::from_size_align_unchecked(new_size, layout.align());
        if aligned(layout).align() == aligned(new_layout).align() {
            return System.realloc(ptr, aligned(layout), new_size);
        }
        let new = self.alloc(new_layout);
        if !new.is_null() {
            std::ptr::copy_nonoverlapping(ptr, new, layout.size().min(new_size));
            self.dealloc(ptr, layout);
        }
        new
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn buffers_start_on_a_line_and_keep_their_bytes_as_they_grow_and_shrink() {
        let a = CacheAligned;
        // Across both limits, up and down again.
        let sizes = [8, 1000, 1024, 5000, 1 << 20, 16 << 20, (16 << 20) + 1, 40 << 20, 4096, 16];
        // Safety: each buffer is used within its size and freed with its layout.
        unsafe {
            let mut layout = Layout::from_size_align(sizes[0], 8).unwrap();
            let mut p = a.alloc_zeroed(layout);
            assert_eq!(std::slice::from_raw_parts(p, 8), [0; 8]);
            for (i, b) in (1..=8u8).enumerate() {
                *p.add(i) = b;
            }
            for size in sizes {
                p = a.realloc(p, layout, size);
                layout = Layout::from_size_align(size, 8).unwrap();
                assert!(!p.is_null());
                assert_eq!(std::slice::from_raw_parts(p, 8), [1, 2, 3, 4, 5, 6, 7, 8], "size {size}");
                if SIZES.contains(&size) {
                    assert_eq!(p as usize % LINE, 0, "size {size}");
                }
                p.add(size - 1).write_volatile(*p.add(size - 1));
            }
            a.dealloc(p, layout);
        }
    }
}
