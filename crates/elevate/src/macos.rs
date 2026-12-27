//! Raw write access on macOS without a privileged helper: the user authorizes
//! `/usr/libexec/authopen`, which asks for the password, opens `/dev/rdiskN` and passes the
//! descriptor back over a Unix socket.
// Security framework and socket calls; every unsafe block says why it is sound.
#![allow(unsafe_code)]

use std::ffi::c_int;
use std::fs::File;
use std::io;
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};

use vagflash_media::{RawDevice, list_drives};

use crate::diskutil::Diskutil;
use crate::exfat::{self, ExfatHost};
use crate::job::{
    Job, JobError, JobReport, Operation, Stage, check_mounted_backups, run_on_device, validate,
};
use crate::mount_guard::MountGuard;

/// authopen shows the system password dialog itself and passes the opened
/// descriptor back over the socket.
fn open_with_authopen(path: &str) -> Result<File, JobError> {
    let (ours, theirs) = UnixStream::pair()?;
    // The Command is dropped at the end of this block, closing our copy of
    // `theirs`; otherwise a failed authopen would never show up as EOF.
    let mut child = {
        let mut command = Command::new("/usr/libexec/authopen");
        command
            .args(["-stdoutpipe", "-o"])
            .arg(libc::O_RDWR.to_string())
            .arg(path)
            .stdin(Stdio::null())
            .stdout(Stdio::from(OwnedFd::from(theirs)))
            .stderr(Stdio::null());
        command.spawn()?
    };
    let received = receive_fd(&ours);
    let status = child.wait()?;
    match received? {
        Some(fd) => Ok(File::from(fd)),
        None if status.success() => Err(JobError::Protocol("authopen sent no descriptor".into())),
        None => {
            eprintln!("authopen({path}) exited with {status} and sent no descriptor");
            Err(JobError::AuthorizationDenied)
        }
    }
}

/// Reads one message and returns the descriptor passed with it, or `None`
/// if the other end closed without sending one.
fn receive_fd(socket: &UnixStream) -> io::Result<Option<OwnedFd>> {
    let mut data = [0u8; 64];
    let mut iov = libc::iovec {
        iov_base: data.as_mut_ptr().cast(),
        iov_len: data.len(),
    };
    // u64 elements keep the control buffer aligned for cmsghdr.
    let mut control = [0u64; 8];
    // SAFETY: CMSG_SPACE only computes a size.
    let space = unsafe { libc::CMSG_SPACE(size_of::<c_int>() as u32) } as usize;
    debug_assert!(space <= size_of_val(&control));
    // SAFETY: an all-zero msghdr is valid; the fields set below point to
    // buffers that outlive the recvmsg call.
    let mut message: libc::msghdr = unsafe { std::mem::zeroed() };
    message.msg_iov = &mut iov;
    message.msg_iovlen = 1;
    message.msg_control = control.as_mut_ptr().cast();
    message.msg_controllen = space as _;
    // SAFETY: `message` describes valid, writable buffers.
    let read = unsafe { libc::recvmsg(socket.as_raw_fd(), &mut message, 0) };
    if read < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the CMSG macros walk the control buffer recvmsg filled in,
    // bounded by msg_controllen; the descriptor is read unaligned and then
    // owned by us alone.
    unsafe {
        let mut header = libc::CMSG_FIRSTHDR(&message);
        while !header.is_null() {
            if (*header).cmsg_level == libc::SOL_SOCKET && (*header).cmsg_type == libc::SCM_RIGHTS {
                let fd = std::ptr::read_unaligned(libc::CMSG_DATA(header).cast::<c_int>());
                return Ok(Some(OwnedFd::from_raw_fd(fd)));
            }
            header = libc::CMSG_NXTHDR(&message, header);
        }
    }
    Ok(None)
}

pub(crate) fn run_privileged(
    job: &Job,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    progress(Stage::Prepare, 0, 1);
    let drives = list_drives()?;
    let drive = validate(job, &drives)?;
    check_mounted_backups(job, drive)?;
    if let (
        true,
        Operation::Format {
            backup_markers,
            saved_backup,
            ..
        },
    ) = (drive.mount_points.is_empty(), &job.operation)
    {
        Diskutil::new(&job.target.id)
            .check_unmounted_backup(backup_markers, saved_backup.as_deref())?;
    }
    // Registered before the unmount and kept past the eject, so macOS never
    // gets a window to mount the card and write its own files to it.
    let guard = MountGuard::register(&job.target.id)?;
    guard.unmount()?;
    let file = open_with_authopen(&job.target.os_path)?;
    // Drives can be swapped while the password dialog is open; nothing is
    // written before this check.
    validate(job, &list_drives()?)?;
    // run_on_device closes the descriptor before returning; eject fails while
    // it is open.
    let mut report = run_on_device(job, RawDevice::from_file(file)?, progress)?;
    if !job.operation.writes() {
        drop(guard);
        // Nothing was written, so the volume can be mounted again as it was.
        let _ = std::process::Command::new("/usr/sbin/diskutil")
            .args(["mountDisk", &job.target.id])
            .output();
        return Ok(report);
    }
    progress(Stage::Eject, 0, 1);
    // The data is written and verified by now, so a failed eject is reported
    // rather than turned into a failed job.
    report.ejected = guard.eject().is_ok();
    progress(Stage::Eject, 1, 1);
    Ok(report)
}

/// exFAT jobs need no raw descriptor: diskutil formats an external disk
/// without a password, and the files go through the mounted volume.
pub(crate) fn run_exfat(
    job: &Job,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    progress(Stage::Prepare, 0, 1);
    let drives = list_drives()?;
    let drive = validate(job, &drives)?;
    exfat::run_exfat(job, drive, &mut Diskutil::new(&job.target.id), progress)
}
