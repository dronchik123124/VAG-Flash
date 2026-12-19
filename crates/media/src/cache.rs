use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::rc::Rc;

use crate::block::BlockDevice;

// fatfs reads and writes FAT entries four bytes at a time, and each one turns
// into a 512-byte read-modify-write on the raw device, twice with the mirrored
// FAT. SD cards are very slow at such scattered small writes: the K2161 card
// ran at about 3 MB/s. Sectors are kept here and written back in long runs.
const READ_AHEAD: u64 = 64 * 1024;
const MAX_CACHED_WRITE: usize = 1 << 20;
const MAX_DIRTY: u64 = 16 << 20;
const MAX_CACHED: u64 = 64 << 20;
const MAX_RUN: usize = 4 << 20;

#[derive(Debug)]
struct Sector {
    data: Box<[u8]>,
    dirty: bool,
}

#[derive(Debug)]
struct Cache<D: BlockDevice> {
    device: D,
    sectors: BTreeMap<u64, Sector>,
    dirty: u64,
    cache_writes: bool,
}

impl<D: BlockDevice> Cache<D> {
    fn sector(&self) -> u64 {
        u64::from(self.device.sector_size())
    }

    fn cached_bytes(&self) -> u64 {
        self.sectors.len() as u64 * self.sector()
    }

    fn all_cached(&self, offset: u64, len: usize) -> bool {
        let sector = self.sector();
        (offset..offset + len as u64)
            .step_by(sector as usize)
            .all(|at| self.sectors.contains_key(&at))
    }

    fn copy_cached(&self, offset: u64, buf: &mut [u8], only_dirty: bool) {
        let end = offset + buf.len() as u64;
        for (&at, sector) in self.sectors.range(offset..end) {
            if only_dirty && !sector.dirty {
                continue;
            }
            let start = (at - offset) as usize;
            buf[start..start + sector.data.len()].copy_from_slice(&sector.data);
        }
    }

    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        if self.all_cached(offset, buf.len()) {
            self.copy_cached(offset, buf, false);
            return Ok(());
        }
        if buf.len() as u64 > READ_AHEAD {
            self.device.read_at(offset, buf)?;
            self.copy_cached(offset, buf, true);
            return Ok(());
        }
        let start = offset - offset % READ_AHEAD;
        let end = (offset + buf.len() as u64)
            .div_ceil(READ_AHEAD)
            .saturating_mul(READ_AHEAD)
            .min(self.device.len());
        let mut chunk = vec![0; (end - start) as usize];
        self.device.read_at(start, &mut chunk)?;
        if self.cached_bytes() + chunk.len() as u64 > MAX_CACHED {
            self.sectors.retain(|_, sector| sector.dirty);
        }
        let sector = self.sector() as usize;
        for (i, data) in chunk.chunks_exact(sector).enumerate() {
            self.sectors
                .entry(start + (i * sector) as u64)
                .or_insert_with(|| Sector {
                    data: data.into(),
                    dirty: false,
                });
        }
        self.copy_cached(offset, buf, false);
        Ok(())
    }

    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        let sector = self.sector() as usize;
        if !self.cache_writes || buf.len() > MAX_CACHED_WRITE {
            let end = offset + buf.len() as u64;
            let stale: Vec<u64> = self.sectors.range(offset..end).map(|(&at, _)| at).collect();
            for at in stale {
                if self.sectors.remove(&at).is_some_and(|s| s.dirty) {
                    self.dirty -= sector as u64;
                }
            }
            return self.device.write_at(offset, buf);
        }
        // The device checks bounds and alignment only when the data reaches
        // it, so check here or the error would surface at a later flush.
        crate::block::check_io(
            self.device.sector_size(),
            self.device.len(),
            offset,
            buf.len(),
        )?;
        for (i, data) in buf.chunks_exact(sector).enumerate() {
            let at = offset + (i * sector) as u64;
            let old = self.sectors.insert(
                at,
                Sector {
                    data: data.into(),
                    dirty: true,
                },
            );
            if !old.is_some_and(|s| s.dirty) {
                self.dirty += sector as u64;
            }
        }
        if self.dirty > MAX_DIRTY {
            self.write_dirty()?;
        }
        Ok(())
    }

    fn write_dirty(&mut self) -> io::Result<()> {
        let mut run: Vec<u8> = Vec::new();
        let mut run_start = 0;
        for (&at, data) in self.sectors.iter().filter(|(_, s)| s.dirty) {
            if !run.is_empty() && (run_start + run.len() as u64 != at || run.len() >= MAX_RUN) {
                self.device.write_at(run_start, &run)?;
                run.clear();
            }
            if run.is_empty() {
                run_start = at;
            }
            run.extend_from_slice(&data.data);
        }
        if !run.is_empty() {
            self.device.write_at(run_start, &run)?;
        }
        for data in self.sectors.values_mut() {
            data.dirty = false;
        }
        self.dirty = 0;
        if self.cached_bytes() > MAX_CACHED {
            self.sectors.clear();
        }
        Ok(())
    }

    // Everything is dropped after a flush, so a check that follows reads the
    // card itself rather than this copy.
    fn flush(&mut self) -> io::Result<()> {
        self.write_dirty()?;
        self.sectors.clear();
        self.device.flush()
    }
}

impl<D: BlockDevice> Drop for Cache<D> {
    // Reached without a flush only when a job stops early; what was written
    // so far still goes out, as it did before the cache.
    fn drop(&mut self) {
        if self.dirty > 0 {
            let _ = self.write_dirty();
            let _ = self.device.flush();
        }
    }
}

/// A write-back sector cache in front of a [`BlockDevice`]. Clones share one
/// cache, so the owner can still flush it after `fatfs` has taken its copy.
#[derive(Debug)]
pub struct WriteBack<D: BlockDevice> {
    cache: Rc<RefCell<Cache<D>>>,
}

impl<D: BlockDevice> Clone for WriteBack<D> {
    fn clone(&self) -> Self {
        Self {
            cache: Rc::clone(&self.cache),
        }
    }
}

impl<D: BlockDevice> WriteBack<D> {
    pub(crate) fn new(device: D) -> Self {
        Self::with_writes(device, true)
    }

    /// Caches reads only; every write goes straight to the device, so a
    /// refused write fails where it happens.
    pub(crate) fn reads_only(device: D) -> Self {
        Self::with_writes(device, false)
    }

    fn with_writes(device: D, cache_writes: bool) -> Self {
        Self {
            cache: Rc::new(RefCell::new(Cache {
                device,
                sectors: BTreeMap::new(),
                dirty: 0,
                cache_writes,
            })),
        }
    }
}

impl<D: BlockDevice> BlockDevice for WriteBack<D> {
    fn sector_size(&self) -> u32 {
        self.cache.borrow().device.sector_size()
    }
    fn len(&self) -> u64 {
        self.cache.borrow().device.len()
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        self.cache.borrow_mut().read_at(offset, buf)
    }
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        self.cache.borrow_mut().write_at(offset, buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        self.cache.borrow_mut().flush()
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::block::MemoryDevice;
    use proptest::prelude::*;

    /// Counts what reaches the device, to show how the cache batches writes.
    #[derive(Debug)]
    pub(crate) struct Counting<D> {
        pub(crate) inner: D,
        pub(crate) writes: Vec<usize>,
        pub(crate) flushes: usize,
    }

    impl<D> Counting<D> {
        pub(crate) fn new(inner: D) -> Self {
            Self {
                inner,
                writes: Vec::new(),
                flushes: 0,
            }
        }
    }

    impl<D: BlockDevice> BlockDevice for Counting<D> {
        fn sector_size(&self) -> u32 {
            self.inner.sector_size()
        }
        fn len(&self) -> u64 {
            self.inner.len()
        }
        fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
            self.inner.read_at(offset, buf)
        }
        fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
            self.writes.push(buf.len());
            self.inner.write_at(offset, buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            self.flushes += 1;
            self.inner.flush()
        }
    }

    const LEN: u64 = 4 << 20;

    #[derive(Debug, Clone)]
    enum Op {
        Write(u64, Vec<u8>),
        Read(u64, usize),
        Flush,
    }

    fn op() -> impl Strategy<Value = Op> {
        let sectors = LEN / 512;
        prop_oneof![
            4 => (0..sectors, 1..8u64, any::<u8>())
                .prop_map(move |(s, n, b)| Op::Write(s * 512, vec![b; (n.min(sectors - s) * 512) as usize])),
            // Over MAX_CACHED_WRITE, so it takes the pass-through path.
            1 => (0..sectors / 2, any::<u8>())
                .prop_map(|(s, b)| Op::Write(s * 512, vec![b; (LEN / 2) as usize])),
            3 => (0..sectors, 1..300u64)
                .prop_map(move |(s, n)| Op::Read(s * 512, (n.min(sectors - s) * 512) as usize)),
            1 => Just(Op::Flush),
        ]
    }

    proptest! {
        #[test]
        fn cached_device_matches_a_plain_buffer(ops in prop::collection::vec(op(), 1..60)) {
            let mut expected = vec![0u8; LEN as usize];
            let mut cached = WriteBack::new(MemoryDevice::new(LEN, 512).unwrap());
            let device = cached.clone();
            for op in &ops {
                match op {
                    Op::Write(at, data) => {
                        let at = *at as usize;
                        expected[at..at + data.len()].copy_from_slice(data);
                        cached.write_at(at as u64, data).unwrap();
                    }
                    Op::Read(at, len) => {
                        let mut buf = vec![0u8; *len];
                        cached.read_at(*at, &mut buf).unwrap();
                        let at = *at as usize;
                        prop_assert_eq!(&buf[..], &expected[at..at + len]);
                    }
                    Op::Flush => cached.flush().unwrap(),
                }
            }
            cached.flush().unwrap();
            let mut inner = device.cache.borrow_mut();
            let mut all = vec![0u8; LEN as usize];
            inner.device.read_at(0, &mut all).unwrap();
            prop_assert_eq!(all, expected);
        }
    }

    #[test]
    fn small_writes_reach_the_device_as_one_run() {
        let mut cached = WriteBack::new(Counting::new(MemoryDevice::new(LEN, 512).unwrap()));
        for i in 0..64 {
            cached.write_at(i * 512, &[i as u8; 512]).unwrap();
        }
        cached.write_at(0, &[9; 512]).unwrap();
        assert!(cached.cache.borrow().device.writes.is_empty());
        cached.flush().unwrap();
        let cache = cached.cache.borrow();
        assert_eq!(cache.device.writes, [64 * 512]);
        assert_eq!(cache.device.flushes, 1);
        assert!(cache.sectors.is_empty(), "a flush leaves nothing cached");
    }

    #[test]
    fn bad_writes_fail_at_once() {
        let mut cached = WriteBack::new(MemoryDevice::new(LEN, 512).unwrap());
        assert!(cached.write_at(100, &[0; 512]).is_err());
        assert!(cached.write_at(LEN, &[0; 512]).is_err());
        assert!(cached.write_at(0, &[0; 100]).is_err());
    }
}
