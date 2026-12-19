//! Keeps macOS from mounting the target while a job runs. A mounted FAT
//! volume collects `.fseventsd`, `.Spotlight-V100` and `._*` files within
//! seconds, and some units refuse cards that carry them (PLAN §5.6).
//!
//! A DiskArbitration mount-approval callback dissents to every mount of the
//! target's volumes from before the unmount until after the eject.
// DiskArbitration, CoreFoundation and libdispatch calls; every unsafe block
// says why it is sound.
#![allow(unsafe_code)]

use std::ffi::{CStr, CString, c_char, c_void};
use std::sync::mpsc;
use std::time::Duration;

use crate::job::JobError;

type CFAllocatorRef = *const c_void;
type CFStringRef = *const c_void;
type CFDictionaryRef = *const c_void;
type DASessionRef = *mut c_void;
type DADiskRef = *mut c_void;
type DADissenterRef = *mut c_void;
type DispatchQueue = *mut c_void;
type DAReturn = i32;

type ApprovalCallback = extern "C" fn(DADiskRef, *mut c_void) -> DADissenterRef;
type DiskCallback = extern "C" fn(DADiskRef, DADissenterRef, *mut c_void);

// kDAReturnNotPermitted: err_local | err_local_diskarbitration | 0x09.
const DA_RETURN_NOT_PERMITTED: DAReturn = 0xF8DA_0009_u32 as i32;
const DA_DISK_UNMOUNT_OPTION_WHOLE: u32 = 0x0000_0001;
const DA_DISK_EJECT_OPTION_DEFAULT: u32 = 0;
const CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
// Unmounting a busy card can take a while; a stuck one should not hang the job.
const DA_TIMEOUT: Duration = Duration::from_secs(60);

#[link(name = "DiskArbitration", kind = "framework")]
unsafe extern "C" {
    fn DASessionCreate(allocator: CFAllocatorRef) -> DASessionRef;
    fn DASessionSetDispatchQueue(session: DASessionRef, queue: DispatchQueue);
    fn DARegisterDiskMountApprovalCallback(
        session: DASessionRef,
        matching: CFDictionaryRef,
        callback: ApprovalCallback,
        context: *mut c_void,
    );
    fn DAUnregisterApprovalCallback(
        session: DASessionRef,
        callback: *mut c_void,
        context: *mut c_void,
    );
    fn DADissenterCreate(
        allocator: CFAllocatorRef,
        status: DAReturn,
        string: CFStringRef,
    ) -> DADissenterRef;
    fn DADissenterGetStatus(dissenter: DADissenterRef) -> DAReturn;
    fn DADissenterGetStatusString(dissenter: DADissenterRef) -> CFStringRef;
    fn DADiskCreateFromBSDName(
        allocator: CFAllocatorRef,
        session: DASessionRef,
        name: *const c_char,
    ) -> DADiskRef;
    fn DADiskGetBSDName(disk: DADiskRef) -> *const c_char;
    fn DADiskUnmount(disk: DADiskRef, options: u32, callback: DiskCallback, context: *mut c_void);
    fn DADiskEject(disk: DADiskRef, options: u32, callback: DiskCallback, context: *mut c_void);
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(object: *const c_void);
    fn CFStringGetCString(
        string: CFStringRef,
        buffer: *mut c_char,
        size: isize,
        encoding: u32,
    ) -> u8;
}

// libdispatch is part of libSystem, which every binary links.
unsafe extern "C" {
    fn dispatch_queue_create(label: *const c_char, attr: *const c_void) -> DispatchQueue;
    fn dispatch_sync_f(
        queue: DispatchQueue,
        context: *mut c_void,
        work: extern "C" fn(*mut c_void),
    );
    fn dispatch_release(object: *mut c_void);
}

/// True for the whole disk itself and its slices: `disk4`, `disk4s1`, but
/// not `disk41`.
pub(crate) fn belongs_to(name: &str, whole: &str) -> bool {
    match name.strip_prefix(whole) {
        Some("") => true,
        Some(rest) => rest
            .strip_prefix('s')
            .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit())),
        None => false,
    }
}

/// `diskN`, the only form a target id takes on macOS.
pub(crate) fn valid_whole_disk(name: &str) -> bool {
    name.strip_prefix("disk")
        .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
}

extern "C" fn dissent_to_target(disk: DADiskRef, context: *mut c_void) -> DADissenterRef {
    // SAFETY: `context` is the CString the guard owns until after the
    // callback is unregistered and the queue drained.
    let whole = unsafe { CStr::from_ptr(context.cast::<c_char>()) };
    // SAFETY: DiskArbitration passes a live disk; the name may be NULL.
    let name = unsafe { DADiskGetBSDName(disk) };
    if name.is_null() {
        return std::ptr::null_mut();
    }
    // SAFETY: a non-NULL BSD name is a NUL-terminated string owned by `disk`.
    let name = unsafe { CStr::from_ptr(name) };
    match (name.to_str(), whole.to_str()) {
        (Ok(name), Ok(whole)) if belongs_to(name, whole) => {
            // DiskArbitration releases the returned dissenter.
            // SAFETY: plain constructor; a NULL string is allowed.
            unsafe {
                DADissenterCreate(std::ptr::null(), DA_RETURN_NOT_PERMITTED, std::ptr::null())
            }
        }
        _ => std::ptr::null_mut(),
    }
}

extern "C" fn nothing(_: *mut c_void) {}

type Reply = mpsc::Sender<Result<(), String>>;

extern "C" fn disk_done(_: DADiskRef, dissenter: DADissenterRef, context: *mut c_void) {
    // SAFETY: `context` is the Box<Reply> leaked by `call`, taken back once.
    let reply = unsafe { Box::from_raw(context.cast::<Reply>()) };
    let result = if dissenter.is_null() {
        Ok(())
    } else {
        Err(describe(dissenter))
    };
    let _ = reply.send(result);
}

fn describe(dissenter: DADissenterRef) -> String {
    // SAFETY: the dissenter is live for the duration of the callback.
    let status = unsafe { DADissenterGetStatus(dissenter) };
    // SAFETY: as above; the string, if any, belongs to the dissenter.
    let string = unsafe { DADissenterGetStatusString(dissenter) };
    let mut text = format!("DiskArbitration status {:#010x}", status as u32);
    if !string.is_null() {
        let mut buf = [0 as c_char; 512];
        // SAFETY: `buf` is writable for its full length.
        let ok = unsafe {
            CFStringGetCString(
                string,
                buf.as_mut_ptr(),
                buf.len() as isize,
                CF_STRING_ENCODING_UTF8,
            )
        };
        if ok != 0 {
            // SAFETY: CFStringGetCString wrote a NUL-terminated string.
            let detail = unsafe { CStr::from_ptr(buf.as_ptr()) };
            text.push_str(": ");
            text.push_str(&detail.to_string_lossy());
        }
    }
    text
}

/// Registered from [`MountGuard::register`] until drop.
pub(crate) struct MountGuard {
    session: DASessionRef,
    queue: DispatchQueue,
    disk: DADiskRef,
    whole: CString,
}

impl MountGuard {
    /// Starts dissenting to mounts of `whole` (a `diskN` name) and its slices.
    pub(crate) fn register(whole: &str) -> Result<Self, JobError> {
        if !valid_whole_disk(whole) {
            return Err(JobError::Protocol(format!("{whole:?} is not a whole disk")));
        }
        let whole = CString::new(whole).map_err(|_| JobError::Protocol("NUL in disk".into()))?;
        // SAFETY: plain constructors; results are checked and released in drop.
        let session = unsafe { DASessionCreate(std::ptr::null()) };
        if session.is_null() {
            return Err(JobError::Unmount("DiskArbitration is unavailable".into()));
        }
        // SAFETY: the label is a static NUL-terminated string; NULL attr is a
        // serial queue.
        let queue =
            unsafe { dispatch_queue_create(c"vagflash.mount-guard".as_ptr(), std::ptr::null()) };
        // SAFETY: `session` and `whole` are live.
        let disk = unsafe { DADiskCreateFromBSDName(std::ptr::null(), session, whole.as_ptr()) };
        let guard = Self {
            session,
            queue,
            disk,
            whole,
        };
        if queue.is_null() || disk.is_null() {
            return Err(JobError::Unmount(format!(
                "cannot open {} in DiskArbitration",
                guard.whole.to_string_lossy()
            )));
        }
        // SAFETY: session and queue are live; the context string lives in
        // `guard` and outlives the registration (see drop). A NULL match
        // dictionary means every disk; the callback filters by name.
        unsafe {
            DASessionSetDispatchQueue(guard.session, guard.queue);
            DARegisterDiskMountApprovalCallback(
                guard.session,
                std::ptr::null(),
                dissent_to_target,
                guard.whole.as_ptr().cast_mut().cast(),
            );
        }
        Ok(guard)
    }

    /// Unmounts every volume of the disk.
    pub(crate) fn unmount(&self) -> Result<(), JobError> {
        let first = self.call(|disk, callback, context| {
            // SAFETY: `disk` is live; `context` is consumed by `callback`.
            unsafe { DADiskUnmount(disk, DA_DISK_UNMOUNT_OPTION_WHOLE, callback, context) }
        });
        let Err(first) = first else { return Ok(()) };
        // On macOS 26 a card in the built-in reader is mounted through FSKit and
        // DiskArbitration refuses the unmount from this process with
        // kDAReturnNotPrivileged (0xf8da0009), while diskutil is allowed to.
        // The guard is already registered, so nothing can remount it meanwhile.
        let whole = self.whole.to_string_lossy();
        match std::process::Command::new("/usr/sbin/diskutil")
            .args(["unmountDisk", &whole])
            .output()
        {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(JobError::Unmount(format!(
                "{first}; diskutil: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            ))),
            Err(e) => Err(JobError::Unmount(format!("{first}; diskutil: {e}"))),
        }
    }

    /// Ejects the disk. Close every descriptor to it first.
    pub(crate) fn eject(&self) -> Result<(), String> {
        let first = self.call(|disk, callback, context| {
            // SAFETY: as in `unmount`.
            unsafe { DADiskEject(disk, DA_DISK_EJECT_OPTION_DEFAULT, callback, context) }
        });
        let Err(first) = first else { return Ok(()) };
        // The same FSKit refusal as in `unmount`. A card left attached is
        // mounted by macOS once the guard is dropped, and gets .fseventsd and
        // .Spotlight-V100 written onto it.
        let whole = self.whole.to_string_lossy();
        match std::process::Command::new("/usr/sbin/diskutil")
            .args(["eject", &whole])
            .output()
        {
            Ok(out) if out.status.success() => Ok(()),
            Ok(out) => Err(format!(
                "{first}; diskutil: {}",
                String::from_utf8_lossy(&out.stderr).trim()
            )),
            Err(e) => Err(format!("{first}; diskutil: {e}")),
        }
    }

    fn call(&self, start: impl FnOnce(DADiskRef, DiskCallback, *mut c_void)) -> Result<(), String> {
        let (sender, receiver) = mpsc::channel();
        let context = Box::into_raw(Box::new(sender));
        start(self.disk, disk_done, context.cast());
        match receiver.recv_timeout(DA_TIMEOUT) {
            Ok(result) => result,
            // The callback still owns `context` and frees it if it ever runs.
            Err(_) => Err("DiskArbitration did not answer".into()),
        }
    }
}

impl Drop for MountGuard {
    fn drop(&mut self) {
        // SAFETY: the callback and context match the registration. The empty
        // sync block waits for a callback already running on the serial queue,
        // so `whole` outlives every use. Each object is released once.
        unsafe {
            DAUnregisterApprovalCallback(
                self.session,
                dissent_to_target as *mut c_void,
                self.whole.as_ptr().cast_mut().cast(),
            );
            if !self.queue.is_null() {
                dispatch_sync_f(self.queue, std::ptr::null_mut(), nothing);
                DASessionSetDispatchQueue(self.session, std::ptr::null_mut());
            }
            if !self.disk.is_null() {
                CFRelease(self.disk);
            }
            CFRelease(self.session);
            if !self.queue.is_null() {
                dispatch_release(self.queue);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;
    use std::process::Command;

    #[test]
    fn only_the_whole_disk_and_its_slices_belong() {
        assert!(belongs_to("disk4", "disk4"));
        assert!(belongs_to("disk4s1", "disk4"));
        assert!(belongs_to("disk4s12", "disk4"));
        assert!(!belongs_to("disk41", "disk4"));
        assert!(!belongs_to("disk41s1", "disk4"));
        assert!(!belongs_to("disk4s", "disk4"));
        assert!(!belongs_to("disk4s1x", "disk4"));
        assert!(!belongs_to("disk3s1", "disk4"));
    }

    #[test]
    fn only_whole_disk_names_are_accepted() {
        assert!(valid_whole_disk("disk4"));
        assert!(!valid_whole_disk("disk4s1"));
        assert!(!valid_whole_disk("disk"));
        assert!(!valid_whole_disk("/dev/disk4"));
        assert!(MountGuard::register("disk4s1").is_err());
    }

    #[test]
    fn registering_for_an_absent_disk_fails_cleanly() {
        // DADiskCreateFromBSDName succeeds for any name, so the guard is
        // created and dropped without touching a real disk.
        let guard = MountGuard::register("disk999").unwrap();
        drop(guard);
    }

    fn hdiutil(args: &[&str]) -> String {
        let out = Command::new("/usr/bin/hdiutil")
            .args(args)
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    }

    fn mount(slice: &str) -> bool {
        Command::new("/usr/sbin/diskutil")
            .args(["mount", slice])
            .output()
            .unwrap()
            .status
            .success()
    }

    /// Attaches a FAT32 image file as a disk, so the guard meets the real
    /// DiskArbitration without any real device. Not run by default because
    /// it changes the machine's disk list for a few seconds:
    /// `cargo test -p vagflash-elevate -- --ignored mount_guard`.
    #[test]
    #[ignore = "attaches a disk image; run by hand on macOS"]
    fn mounts_are_refused_until_eject() {
        use vagflash_media::{
            FormatOptions, ImageFile, VolumeLabel, format_fat32, write_partition_table,
        };

        let dir = tempfile::tempdir().unwrap();
        let image = dir.path().join("card.img");
        {
            let mut device = ImageFile::create(&image, 128 << 20, 512).unwrap();
            let partition = write_partition_table(&mut device, [9, 9, 9, 9]).unwrap();
            let mut options = FormatOptions::new(VolumeLabel::new("GUARDTEST").unwrap(), 9);
            options.cluster_size = 512;
            format_fat32(&mut device, &partition, &options).unwrap();
        }
        let out = hdiutil(&[
            "attach",
            "-imagekey",
            "diskimage-class=CRawDiskImage",
            &image.to_string_lossy(),
        ]);
        let whole = out
            .split_whitespace()
            .next()
            .and_then(|d| d.strip_prefix("/dev/"))
            .unwrap()
            .to_owned();
        let slice = format!("{whole}s1");
        let detach = || {
            let _ = Command::new("/usr/bin/hdiutil")
                .args(["detach", "-force", &format!("/dev/{whole}")])
                .output();
        };

        let result = std::panic::catch_unwind(|| {
            let guard = MountGuard::register(&whole).unwrap();
            guard.unmount().unwrap();
            assert!(!mount(&slice), "mount was allowed while guarded");
            drop(guard);
            // Without the guard the same mount works, so the refusal above
            // came from the guard.
            assert!(mount(&slice), "mount failed without the guard");

            let guard = MountGuard::register(&whole).unwrap();
            guard.unmount().unwrap();
            assert!(!mount(&slice), "mount was allowed while guarded");
            guard.eject().unwrap();
            drop(guard);
            assert!(!Path::new(&format!("/dev/{whole}")).exists());
        });
        if result.is_err() {
            detach();
        }
        result.unwrap();
    }
}
