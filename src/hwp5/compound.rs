//! Opening a compound file without taking its word for how long its allocation table is.
//!
//! The header and the DIFAT sectors of a compound file list the sectors that make up the
//! file-allocation table, each of them once ([MS-CFB] 2.5). The `cfb` crate reads one sector for
//! every entry of that list before it checks the entries against each other, so a list that
//! repeats a sector makes it hold up to 127 times the file (1023 times with 4 KiB sectors).
//! [`open`] refuses a list longer than the file before the crate sees it.
//!
//! TODO(upstream: https://github.com/mdsteele/rust-cfb/issues/98): remove this module once the
//! crate bounds the table by the file.

use std::collections::HashSet;
use std::io::{self, Read, Seek, SeekFrom};

/// The bytes a compound file begins with.
const SIGNATURE: [u8; 8] = [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1];
/// The header's DIFAT holds the first 109 FAT sector ids.
const HEADER_DIFAT: usize = 109;
/// The largest id of a sector that holds data; above it are the special values.
const MAX_REGULAR_SECTOR: u32 = 0xFFFF_FFFA;
/// The value of a DIFAT entry that names nothing.
const FREESECT: u32 = 0xFFFF_FFFF;

/// [`cfb::CompoundFile::open`], once the file's list of FAT sectors has been found to be no longer
/// than the file.
pub(crate) fn open<R: Read + Seek>(mut reader: R) -> io::Result<cfb::CompoundFile<R>> {
    check_fat_sector_list(&mut reader)?;
    cfb::CompoundFile::open(reader)
}

fn u32_at(data: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(data.get(at..at + 4)?.try_into().ok()?))
}

/// Refuse a compound file whose header and DIFAT sectors list more FAT sectors than the file has.
///
/// The list is gathered and trimmed as the `cfb` crate gathers and trims it, so that what is
/// counted is what the crate would read. Anything else wrong with the file is left for the crate
/// to report. The list may exceed the file by the header's 109 slots, which a small file with a
/// carelessly filled header can do and which costs at most that many sectors.
fn check_fat_sector_list<R: Read + Seek>(reader: &mut R) -> io::Result<()> {
    let length = reader.seek(SeekFrom::End(0))?;
    let mut header = [0u8; 512];
    if length < header.len() as u64 {
        return Ok(());
    }
    reader.seek(SeekFrom::Start(0))?;
    reader.read_exact(&mut header)?;
    let sector_len: usize = match u16::from_le_bytes([header[30], header[31]]) {
        9 => 512,
        12 => 4096,
        _ => return Ok(()),
    };
    if header[..8] != SIGNATURE {
        return Ok(());
    }
    // The header takes the first sector's length; the last sector may be cut short.
    let sectors = length.div_ceil(sector_len as u64).saturating_sub(1);
    let word = |at: usize| u32_at(&header, at).unwrap_or(FREESECT);

    let mut listed: Vec<u32> = (0..HEADER_DIFAT).map(|slot| word(76 + slot * 4)).collect();
    let mut seen = HashSet::new();
    let mut next = word(68);
    let mut sector = vec![0u8; sector_len];
    // A chain that leaves the file or returns to itself is the crate's error to report; it stops
    // there before reading any FAT sector.
    while next <= MAX_REGULAR_SECTOR && u64::from(next) < sectors && seen.insert(next) {
        reader.seek(SeekFrom::Start((u64::from(next) + 1) * sector_len as u64))?;
        if reader.read_exact(&mut sector).is_err() {
            return Ok(());
        }
        let entries = sector_len / 4 - 1;
        listed.extend((0..entries).filter_map(|entry| u32_at(&sector, entry * 4)));
        next = u32_at(&sector, entries * 4).unwrap_or(FREESECT);
    }
    // Some writers fill a DIFAT sector with zeros where `FREESECT` belongs.
    let declared = word(44) as usize;
    while listed.len() > HEADER_DIFAT && listed.len() > declared && listed.last() == Some(&0) {
        listed.pop();
    }
    while listed.last() == Some(&FREESECT) {
        listed.pop();
    }
    if listed.len() as u64 > sectors + HEADER_DIFAT as u64 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!(
                "Malformed DIFAT (it lists {} FAT sectors, but the file has only {sectors} sectors)",
                listed.len()
            ),
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Cursor, Write};

    #[test]
    fn a_difat_sector_filled_with_zeros_is_still_opened() {
        let mut file =
            cfb::CompoundFile::create_with_version(cfb::Version::V3, Cursor::new(Vec::new()))
                .unwrap();
        file.create_stream("/Data")
            .unwrap()
            .write_all(b"hello compound file")
            .unwrap();
        file.flush().unwrap();
        let mut data = file.into_inner().into_inner();
        // A DIFAT sector the file does not need, filled with zeros instead of `FREESECT`.
        let added = (data.len() / 512 - 1) as u32;
        data.extend([0u8; 508]);
        data.extend(0xFFFF_FFFEu32.to_le_bytes());
        data[68..72].copy_from_slice(&added.to_le_bytes());
        data[72..76].copy_from_slice(&1u32.to_le_bytes());
        assert!(
            cfb::CompoundFile::open(Cursor::new(&data[..])).is_ok(),
            "the cfb crate refuses it, so this proves nothing"
        );
        let mut container =
            open(Cursor::new(&data[..])).expect("the zeros are filler, not 127 more FAT sectors");
        let mut out = Vec::new();
        container
            .open_stream("/Data")
            .unwrap()
            .read_to_end(&mut out)
            .unwrap();
        assert_eq!(out, b"hello compound file");
    }
}
