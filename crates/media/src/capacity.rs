//! Fake-capacity cards report more space than they have and wrap writes
//! past the real size onto the start, so a long firmware write corrupts
//! itself without any I/O error (PLAN §5.6 Checks). The check destroys
//! data and only runs inside a confirmed format job.

use crate::block::BlockDevice;
use crate::error::MediaError;

pub const CAPACITY_BLOCKS: u64 = 64;
pub const CAPACITY_BLOCK_SIZE: u64 = 1 << 20;

/// What a passed check measured. A failed check returns
/// [`MediaError::FakeCapacity`] with the same numbers instead.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CapacityReport {
    /// Bytes the drive reports.
    pub size: u64,
    /// Bytes below the first sample that did not keep its data. Equal to
    /// `size` when every sample held.
    pub verified: u64,
}

/// Writes every sample block first and reads them back only afterwards, so a
/// later write that wrapped onto an earlier block shows up as a mismatch.
/// `progress` gets steps done out of twice the block count.
pub fn check_capacity<D: BlockDevice>(
    mut device: D,
    job_id: u64,
    mut progress: impl FnMut(u64, u64),
) -> Result<CapacityReport, MediaError> {
    let size = device.len();
    let offsets = sample_offsets(size, device.sector_size());
    let total = 2 * offsets.len() as u64;
    let mut step = 0;
    progress(step, total);
    let mut block = vec![0u8; CAPACITY_BLOCK_SIZE as usize];
    for (index, &offset) in offsets.iter().enumerate() {
        fill(&mut block, job_id, index as u64, offset);
        device.write_at(offset, &block)?;
        step += 1;
        progress(step, total);
    }
    device.flush()?;
    let mut expected = vec![0u8; CAPACITY_BLOCK_SIZE as usize];
    // Which sample's pattern each address returned; `None` for garbage.
    let mut seen = Vec::with_capacity(offsets.len());
    for (index, &offset) in offsets.iter().enumerate() {
        device.read_at(offset, &mut block)?;
        fill(&mut expected, job_id, index as u64, offset);
        seen.push(if block == expected {
            Some(index)
        } else {
            other_sample(&block, job_id, &offsets, index)
        });
        step += 1;
        progress(step, total);
    }
    // Addresses that return the same pattern are one physical place. Only
    // the lowest of them is real; the others wrapped onto it, including the
    // one whose own pattern is there, since its reads wrap the same way.
    let mut lost: Vec<bool> = seen.iter().map(Option::is_none).collect();
    for (index, key) in seen.iter().enumerate() {
        let Some(key) = key else { continue };
        let lowest = seen.iter().position(|other| other == &Some(*key));
        if lowest != Some(index) {
            lost[index] = true;
        }
    }
    match offsets.iter().zip(&lost).find(|(_, lost)| **lost) {
        Some((&offset, _)) => Err(MediaError::FakeCapacity { offset, size }),
        None => Ok(CapacityReport {
            size,
            verified: size,
        }),
    }
}

fn other_sample(block: &[u8], job_id: u64, offsets: &[u64], index: usize) -> Option<usize> {
    let read = |at: usize| -> Option<u64> {
        Some(u64::from_le_bytes(block.get(at..at + 8)?.try_into().ok()?))
    };
    if read(8)? != job_id {
        return None;
    }
    let other = usize::try_from(read(0)?).ok()?;
    if other == index {
        return None;
    }
    let mut expected = vec![0u8; block.len()];
    fill(&mut expected, job_id, other as u64, *offsets.get(other)?);
    (expected == block).then_some(other)
}

/// Up to 64 non-overlapping block offsets on a power-of-two grid that
/// covers the whole device, plus the last whole block.
///
/// Fake cards alias every address modulo their real size. Spreading blocks
/// evenly would let each wrapped block land on unsampled space and read back
/// fine; on a power-of-two grid the block at the real size (when that is a
/// multiple of the grid step, as it is for the usual 2^n flash) lands exactly
/// on block 0.
pub(crate) fn sample_offsets(len: u64, sector_size: u32) -> Vec<u64> {
    let blocks = len / CAPACITY_BLOCK_SIZE;
    if blocks == 0 {
        return Vec::new();
    }
    let sector = u64::from(sector_size);
    let last = (len - CAPACITY_BLOCK_SIZE) / sector * sector;
    let step = blocks.div_ceil(CAPACITY_BLOCKS).next_power_of_two();
    let mut out: Vec<u64> = (0..)
        .map(|i| i * step * CAPACITY_BLOCK_SIZE)
        .take_while(|&offset| offset <= last)
        .collect();
    let top = out.last().copied().unwrap_or(0);
    let end_added = last >= top + CAPACITY_BLOCK_SIZE;
    if end_added {
        // A full grid plus the end is one too many; the end block matters
        // more than the grid point just below it.
        if out.len() as u64 == CAPACITY_BLOCKS {
            out.pop();
        }
        out.push(last);
    }
    // Fewer than 64 so far: the odd points of the half-step grid, from the top.
    if step >= 2 {
        let half = step / 2 * CAPACITY_BLOCK_SIZE;
        let limit = if end_added {
            last - CAPACITY_BLOCK_SIZE
        } else {
            last
        };
        let mut odd = (limit / half).saturating_sub(1) | 1;
        while (out.len() as u64) < CAPACITY_BLOCKS && odd * half <= limit {
            out.push(odd * half);
            if odd < 2 {
                break;
            }
            odd -= 2;
        }
    }
    out.sort_unstable();
    out
}

/// A stream no two blocks, jobs or offsets share, so a block that landed
/// somewhere else is never mistaken for the right one.
fn fill(block: &mut [u8], job_id: u64, index: u64, offset: u64) {
    let mut state = job_id ^ index.rotate_left(32) ^ offset.wrapping_mul(0x9E37_79B9_7F4A_7C15);
    for chunk in block.as_chunks_mut::<8>().0 {
        state = state.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = state;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        chunk.copy_from_slice(&(z ^ (z >> 31)).to_le_bytes());
    }
    block[..8].copy_from_slice(&index.to_le_bytes());
    block[8..16].copy_from_slice(&job_id.to_le_bytes());
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::block::MemoryDevice;
    use std::io;

    const MIB: u64 = 1 << 20;
    const GIB: u64 = 1 << 30;

    /// A card that claims `claimed` bytes but stores only `real`; the
    /// controller drops the high address bits, as fake cards do.
    struct FakeCard {
        inner: MemoryDevice,
        claimed: u64,
    }

    impl FakeCard {
        fn new(real: u64, claimed: u64) -> Self {
            Self {
                inner: MemoryDevice::new(real, 512).unwrap(),
                claimed,
            }
        }
        fn map(&self, offset: u64) -> u64 {
            offset % self.inner.len()
        }
    }

    impl BlockDevice for FakeCard {
        fn sector_size(&self) -> u32 {
            512
        }
        fn len(&self) -> u64 {
            self.claimed
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            let at = self.map(offset);
            self.inner.read_at(at, buf)
        }
        fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
            let at = self.map(offset);
            self.inner.write_at(at, buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_genuine_card_passes() {
        for len in [64 * MIB, 512 * MIB + 512, 64 * GIB] {
            let mut steps = Vec::new();
            let device = MemoryDevice::new(len, 512).unwrap();
            check_capacity(device, 7, |d, t| steps.push((d, t))).unwrap();
            assert_eq!(steps.last(), Some(&(128, 128)), "{len}");
        }
    }

    #[test]
    fn wraparound_is_detected() {
        for (real, claimed) in [(8 * GIB, 64 * GIB), (16 * GIB, 32 * GIB), (GIB, 2 * GIB)] {
            let err = check_capacity(FakeCard::new(real, claimed), 99, |_, _| {}).unwrap_err();
            assert_eq!(err.code(), "fake_capacity", "{real} of {claimed}");
        }
    }

    #[test]
    fn real_sizes_on_the_grid_are_measured() {
        // 64 GiB claimed uses a 1 GiB grid; any real size that is a whole
        // number of GiB lands a sample on block 0, and that sample's offset
        // is the real size.
        for real in [60 * GIB, 33 * GIB, 62 * GIB, GIB] {
            let err = check_capacity(FakeCard::new(real, 64 * GIB), 1, |_, _| {}).unwrap_err();
            match err {
                MediaError::FakeCapacity { offset, size } => {
                    assert_eq!(offset, real, "{real}");
                    assert_eq!(size, 64 * GIB);
                }
                other => panic!("{other:?}"),
            }
        }
    }

    #[test]
    fn a_genuine_card_reports_its_size() {
        let device = MemoryDevice::new(64 * MIB, 512).unwrap();
        let report = check_capacity(device, 3, |_, _| {}).unwrap();
        assert_eq!(
            report,
            CapacityReport {
                size: 64 * MIB,
                verified: 64 * MIB
            }
        );
    }

    /// A card that returns zeros past its real size instead of wrapping.
    struct DroppingCard {
        inner: MemoryDevice,
        claimed: u64,
    }

    impl BlockDevice for DroppingCard {
        fn sector_size(&self) -> u32 {
            512
        }
        fn len(&self) -> u64 {
            self.claimed
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            if offset >= self.inner.len() {
                buf.fill(0);
                return Ok(());
            }
            self.inner.read_at(offset, buf)
        }
        fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
            if offset >= self.inner.len() {
                return Ok(());
            }
            self.inner.write_at(offset, buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_card_that_drops_writes_is_measured() {
        let card = DroppingCard {
            inner: MemoryDevice::new(256 * MIB, 512).unwrap(),
            claimed: GIB,
        };
        match check_capacity(card, 5, |_, _| {}).unwrap_err() {
            MediaError::FakeCapacity { offset, .. } => assert_eq!(offset, 256 * MIB),
            other => panic!("{other:?}"),
        }
    }

    #[test]
    fn samples_cover_the_device_without_overlap() {
        for len in [
            3 * MIB,
            64 * MIB,
            100 * MIB + 512,
            32 * GIB + 512,
            31_037_849_600,
            64 * GIB,
            300 * GIB,
        ] {
            let offsets = sample_offsets(len, 512);
            assert_eq!(offsets.len() as u64, (len / MIB).min(64), "{len}");
            assert_eq!(offsets[0], 0);
            assert!(*offsets.last().unwrap() + MIB <= len);
            assert!(
                *offsets.last().unwrap() + 2 * MIB > len,
                "{len}: end not sampled"
            );
            for pair in offsets.windows(2) {
                assert!(pair[1] >= pair[0] + MIB, "{len}: {pair:?}");
            }
        }
        assert_eq!(sample_offsets(3 * MIB, 512), [0, MIB, 2 * MIB]);
        assert!(sample_offsets(MIB - 512, 512).is_empty());
    }

    #[test]
    fn patterns_differ_per_block_and_job() {
        let mut a = vec![0u8; MIB as usize];
        let mut b = vec![0u8; MIB as usize];
        fill(&mut a, 1, 0, 0);
        fill(&mut b, 1, 1, 0);
        assert_ne!(a, b);
        fill(&mut b, 2, 0, 0);
        assert_ne!(a, b);
    }
}
