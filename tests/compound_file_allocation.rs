//! Opening a compound file takes memory in proportion to the file.
//!
//! An HWP 5.0 document is a compound file, whose header and DIFAT sectors list the sectors that make
//! up its file-allocation table, each of them once (MS-CFB 2.5). Nothing in the bytes keeps a file
//! from listing one sector thousands of times, so a file of a few kilobytes can ask a reader for
//! many megabytes, and a larger one for gigabytes.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::io::Cursor;

const ENDOFCHAIN: u32 = 0xFFFF_FFFE;

/// The system allocator, counting the bytes each thread holds and the most it has held.
struct Counting;

thread_local! {
    static HELD: Cell<usize> = const { Cell::new(0) };
    static PEAK: Cell<usize> = const { Cell::new(0) };
}

fn took(bytes: usize) {
    let _ = HELD.try_with(|held| {
        held.set(held.get().saturating_add(bytes));
        let _ = PEAK.try_with(|peak| peak.set(peak.get().max(held.get())));
    });
}

fn gave(bytes: usize) {
    let _ = HELD.try_with(|held| held.set(held.get().saturating_sub(bytes)));
}

// SAFETY: every call is forwarded to the system allocator unchanged; only sizes are counted.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        took(layout.size());
        System.alloc(layout)
    }

    unsafe fn dealloc(&self, pointer: *mut u8, layout: Layout) {
        gave(layout.size());
        System.dealloc(pointer, layout)
    }

    unsafe fn realloc(&self, pointer: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        took(size);
        gave(layout.size());
        System.realloc(pointer, layout, size)
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The most memory `work` held beyond what was held before it.
fn peak_of<T>(work: impl FnOnce() -> T) -> (T, usize) {
    let before = HELD.with(Cell::get);
    PEAK.with(|peak| peak.set(before));
    let result = work();
    (result, PEAK.with(Cell::get) - before)
}

fn put(data: &mut [u8], at: usize, value: u32) {
    data[at..at + 4].copy_from_slice(&value.to_le_bytes());
}

fn u32_at(data: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(data[at..at + 4].try_into().unwrap())
}

/// An empty compound file with 512-byte sectors, as the `cfb` crate writes it.
fn empty_file() -> Vec<u8> {
    let mut file =
        cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new())).unwrap();
    file.flush().unwrap();
    file.into_inner().into_inner()
}

/// A file whose DIFAT sectors list its one FAT sector over and over: 64 sectors of 127 entries.
fn file_listing_one_fat_sector_thousands_of_times() -> Vec<u8> {
    const DIFAT_SECTORS: u32 = 64;
    let mut data = empty_file();
    let fat = u32_at(&data, 76);
    let first = (data.len() / 512 - 1) as u32;
    for index in 0..DIFAT_SECTORS {
        for _ in 0..127 {
            data.extend_from_slice(&fat.to_le_bytes());
        }
        let next = if index + 1 == DIFAT_SECTORS {
            ENDOFCHAIN
        } else {
            first + index + 1
        };
        data.extend_from_slice(&next.to_le_bytes());
    }
    put(&mut data, 44, 109 + 127 * DIFAT_SECTORS);
    put(&mut data, 68, first);
    put(&mut data, 72, DIFAT_SECTORS);
    for slot in 0..109 {
        put(&mut data, 76 + slot * 4, fat);
    }
    data
}

/// Far above what reading the file takes, far below what a reader takes that believes it.
const BOUND: usize = 1 << 20;

#[test]
fn a_fat_sector_listed_thousands_of_times_is_refused_without_reading_it_each_time() {
    let data = file_listing_one_fat_sector_thousands_of_times();
    let (result, peak) = peak_of(|| unhwp::parse_bytes(&data));
    assert!(result.is_err());
    assert!(
        peak < BOUND,
        "{} bytes of input held {peak} bytes while being opened",
        data.len()
    );
}
