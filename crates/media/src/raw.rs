//! A whole physical disk opened for raw I/O.
// Size queries and flushes are ioctls; every unsafe block says why it is sound.
#![allow(unsafe_code)]

use std::fs::File;
use std::io;

use crate::block::{BlockDevice, check_io, pread, pwrite, valid_sector_size};

#[derive(Debug)]
pub struct RawDevice {
    file: File,
    sector_size: u32,
    len: u64,
    // Locked and dismounted volume handles; the lock lasts as long as they stay open.
    #[cfg(windows)]
    _locks: Vec<File>,
}

impl RawDevice {
    fn checked(file: File, sector_size: u32, len: u64) -> io::Result<Self> {
        valid_sector_size(sector_size)?;
        if len == 0 || !len.is_multiple_of(u64::from(sector_size)) {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("device reports {len} bytes with {sector_size}-byte sectors"),
            ));
        }
        Ok(Self {
            file,
            sector_size,
            len,
            #[cfg(windows)]
            _locks: Vec::new(),
        })
    }

    /// Wraps a read-write descriptor for `/dev/rdiskN`, as `authopen` hands
    /// it over. The disk must already be unmounted.
    #[cfg(target_os = "macos")]
    pub fn from_file(file: File) -> io::Result<Self> {
        use std::os::fd::AsRawFd;
        // From <sys/disk.h>: _IOR('d', 24, uint32_t) and _IOR('d', 25, uint64_t).
        const DKIOCGETBLOCKSIZE: libc::c_ulong = 0x4004_6418;
        const DKIOCGETBLOCKCOUNT: libc::c_ulong = 0x4008_6419;
        let fd = file.as_raw_fd();
        let mut sector_size: u32 = 0;
        let mut count: u64 = 0;
        // SAFETY: both ioctls write one integer of the type passed.
        unsafe {
            if libc::ioctl(fd, DKIOCGETBLOCKSIZE, &mut sector_size) != 0
                || libc::ioctl(fd, DKIOCGETBLOCKCOUNT, &mut count) != 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        let len = count
            .checked_mul(u64::from(sector_size))
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "device size overflows"))?;
        Self::checked(file, sector_size, len)
    }

    /// Opens `\\.\PhysicalDriveN` read-write after locking and dismounting
    /// every volume on it. Needs administrator rights.
    #[cfg(windows)]
    pub fn open(os_path: &str) -> io::Result<Self> {
        let number = os_path
            .strip_prefix(r"\\.\PhysicalDrive")
            .and_then(|n| n.parse::<u32>().ok())
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, os_path.to_owned()))?;
        let mut locks = Vec::new();
        for volume in crate::drives::win::ffi::volume_names(number)? {
            locks.push(win::lock_and_dismount(&volume)?);
        }
        let file = std::fs::OpenOptions::new()
            .read(true)
            .write(true)
            .open(os_path)?;
        let (sector_size, len) = win::size(&file)?;
        let mut device = Self::checked(file, sector_size, len)?;
        device._locks = locks;
        Ok(device)
    }
}

impl BlockDevice for RawDevice {
    fn sector_size(&self) -> u32 {
        self.sector_size
    }
    fn len(&self) -> u64 {
        self.len
    }
    fn read_at(&mut self, offset: u64, buf: &mut [u8]) -> io::Result<()> {
        check_io(self.sector_size, self.len, offset, buf.len())?;
        pread(&self.file, offset, buf)
    }
    fn write_at(&mut self, offset: u64, buf: &[u8]) -> io::Result<()> {
        check_io(self.sector_size, self.len, offset, buf.len())?;
        pwrite(&self.file, offset, buf)
    }

    #[cfg(unix)]
    fn flush(&mut self) -> io::Result<()> {
        use std::os::fd::AsRawFd;
        // std's sync_all uses F_FULLFSYNC on macOS, which character devices
        // reject; plain fsync reaches the disk driver's cache flush.
        // SAFETY: the descriptor is owned by `self.file` and open.
        if unsafe { libc::fsync(self.file.as_raw_fd()) } != 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(())
    }

    #[cfg(not(unix))]
    fn flush(&mut self) -> io::Result<()> {
        self.file.sync_all()
    }
}

/// Writes out what Windows has cached for the volume mounted at `root`
/// (such as `E:\`) and dismounts it, so the next read comes from the drive
/// rather than from memory. Windows mounts it again on the next access.
#[cfg(windows)]
pub fn flush_and_dismount(root: &str) -> io::Result<()> {
    win::flush_and_dismount(&format!(r"\\.\{}", root.trim_end_matches('\\')))
}

#[cfg(windows)]
mod win {
    use std::ffi::c_void;
    use std::fs::File;
    use std::io;
    use std::mem::size_of;
    use std::os::windows::io::{AsRawHandle, FromRawHandle};

    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE, HANDLE};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_FLAGS_AND_ATTRIBUTES, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::Win32::System::IO::DeviceIoControl;
    use windows::Win32::System::Ioctl::{
        DISK_GEOMETRY_EX, FSCTL_DISMOUNT_VOLUME, FSCTL_LOCK_VOLUME, GET_LENGTH_INFORMATION,
        IOCTL_DISK_GET_DRIVE_GEOMETRY_EX, IOCTL_DISK_GET_LENGTH_INFO,
    };
    use windows::core::PCWSTR;

    fn control(handle: HANDLE, code: u32, out: Option<(*mut c_void, u32)>) -> io::Result<()> {
        let (ptr, len) = out.map_or((None, 0), |(p, l)| (Some(p), l));
        let mut returned = 0u32;
        // SAFETY: `ptr`, when given, points to `len` writable bytes owned by
        // the caller for the duration of the call.
        unsafe { DeviceIoControl(handle, code, None, 0, ptr, len, Some(&mut returned), None) }
            .map_err(io::Error::other)
    }

    pub(super) fn lock_and_dismount(volume: &str) -> io::Result<File> {
        let file = open_volume(volume)?;
        let handle = HANDLE(file.as_raw_handle());
        control(handle, FSCTL_LOCK_VOLUME, None)?;
        control(handle, FSCTL_DISMOUNT_VOLUME, None)?;
        Ok(file)
    }

    pub(super) fn flush_and_dismount(volume: &str) -> io::Result<()> {
        let file = open_volume(volume)?;
        // FlushFileBuffers on a volume handle writes out the whole volume.
        file.sync_all()?;
        let handle = HANDLE(file.as_raw_handle());
        // Explorer or the indexer holding a file open makes the lock fail;
        // the dismount goes ahead anyway and invalidates their handles.
        let _ = control(handle, FSCTL_LOCK_VOLUME, None);
        control(handle, FSCTL_DISMOUNT_VOLUME, None)
    }

    fn open_volume(volume: &str) -> io::Result<File> {
        let path = crate::drives::win::ffi::volume_device(volume);
        // SAFETY: `path` is NUL-terminated and outlives the call.
        let handle = unsafe {
            CreateFileW(
                PCWSTR(path.as_ptr()),
                (GENERIC_READ | GENERIC_WRITE).0,
                FILE_SHARE_READ | FILE_SHARE_WRITE,
                None,
                OPEN_EXISTING,
                FILE_FLAGS_AND_ATTRIBUTES(0),
                None,
            )
        }
        .map_err(io::Error::other)?;
        // SAFETY: the handle was just opened and is owned by nothing else.
        Ok(unsafe { File::from_raw_handle(handle.0) })
    }

    pub(super) fn size(file: &File) -> io::Result<(u32, u64)> {
        let handle = HANDLE(file.as_raw_handle());
        let mut length = GET_LENGTH_INFORMATION::default();
        control(
            handle,
            IOCTL_DISK_GET_LENGTH_INFO,
            Some((
                (&mut length as *mut GET_LENGTH_INFORMATION).cast(),
                size_of::<GET_LENGTH_INFORMATION>() as u32,
            )),
        )?;
        let mut geometry = DISK_GEOMETRY_EX::default();
        control(
            handle,
            IOCTL_DISK_GET_DRIVE_GEOMETRY_EX,
            Some((
                (&mut geometry as *mut DISK_GEOMETRY_EX).cast(),
                size_of::<DISK_GEOMETRY_EX>() as u32,
            )),
        )?;
        let len = u64::try_from(length.Length)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "negative disk length"))?;
        Ok((geometry.Geometry.BytesPerSector, len))
    }
}
