//! Raw write access on Windows: the app stays unelevated and starts
//! `vagflash-writer.exe` through the UAC prompt, then talks to it over a
//! named pipe whose random name is passed on the command line.
// Pipe, process and shell calls; every unsafe block says why it is sound.
#![allow(unsafe_code)]

use std::fs::{File, OpenOptions};
use std::io::{self, BufReader};
use std::os::windows::io::FromRawHandle;
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use vagflash_media::{RawDevice, list_drives};
use windows::Win32::Foundation::{CloseHandle, ERROR_CANCELLED, ERROR_PIPE_CONNECTED, HANDLE};
use windows::Win32::Storage::FileSystem::{FILE_FLAG_FIRST_PIPE_INSTANCE, PIPE_ACCESS_DUPLEX};
use windows::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, PIPE_READMODE_BYTE, PIPE_REJECT_REMOTE_CLIENTS,
    PIPE_TYPE_BYTE, PIPE_WAIT,
};
use windows::Win32::System::Threading::{INFINITE, WaitForSingleObject};
use windows::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows::Win32::UI::WindowsAndMessaging::SW_HIDE;
use windows::core::{PCWSTR, w};

use crate::exfat::{ExfatHost, run_exfat};
use crate::job::{
    Job, JobError, JobReport, Operation, Stage, check_mounted_backups, run_on_device, validate,
};
use crate::protocol::{receive, send_job, serve_with};

const PIPE_PREFIX: &str = "vagflash-writer-";

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pipe_path(name: &str) -> String {
    format!(r"\\.\pipe\{name}")
}

/// A pipe name the app could have generated; anything else is refused.
pub fn valid_pipe_name(name: &str) -> bool {
    name.strip_prefix(PIPE_PREFIX)
        .is_some_and(|rest| rest.len() == 32 && rest.bytes().all(|b| b.is_ascii_hexdigit()))
}

/// Process handle that is safe to wait on from another thread.
struct Process(usize);

impl Process {
    fn handle(&self) -> HANDLE {
        HANDLE(self.0 as *mut _)
    }

    fn wait(&self) {
        // SAFETY: the handle stays open until `drop`.
        unsafe { WaitForSingleObject(self.handle(), INFINITE) };
    }
}

impl Drop for Process {
    fn drop(&mut self) {
        // SAFETY: the handle came from ShellExecuteExW and is closed once.
        let _ = unsafe { CloseHandle(self.handle()) };
    }
}

fn launch_elevated(helper: &Path, arguments: &str) -> Result<Process, JobError> {
    let file = wide(&helper.to_string_lossy());
    let parameters = wide(arguments);
    let mut info = SHELLEXECUTEINFOW {
        cbSize: size_of::<SHELLEXECUTEINFOW>() as u32,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: w!("runas"),
        lpFile: PCWSTR(file.as_ptr()),
        lpParameters: PCWSTR(parameters.as_ptr()),
        nShow: SW_HIDE.0,
        ..Default::default()
    };
    // SAFETY: `info` and the strings it points to outlive the call.
    if let Err(error) = unsafe { ShellExecuteExW(&mut info) } {
        if error.code() == ERROR_CANCELLED.to_hresult() {
            return Err(JobError::AuthorizationDenied);
        }
        return Err(JobError::Io(io::Error::other(error)));
    }
    if info.hProcess.is_invalid() {
        return Err(JobError::Protocol("the writer did not start".into()));
    }
    Ok(Process(info.hProcess.0 as usize))
}

fn create_pipe(name: &str) -> io::Result<File> {
    let path = wide(&pipe_path(name));
    // SAFETY: `path` is NUL-terminated and outlives the call.
    let handle = unsafe {
        CreateNamedPipeW(
            PCWSTR(path.as_ptr()),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            1,
            64 * 1024,
            64 * 1024,
            0,
            None,
        )
    };
    if handle.is_invalid() {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: the handle was just created and is owned by nothing else.
    Ok(unsafe { File::from_raw_handle(handle.0) })
}

/// Runs the job in an elevated `vagflash-writer.exe`. The job is validated
/// here first so a stale drive never triggers a UAC prompt, and again by
/// the writer right before it opens the disk.
pub(crate) fn run_elevated(
    job: &Job,
    helper: &Path,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    progress(Stage::Prepare, 0, 1);
    validate(job, &list_drives()?)?;
    let name = format!("{PIPE_PREFIX}{}", uuid::Uuid::new_v4().simple());
    let mut pipe = create_pipe(&name)?;
    let process = Arc::new(launch_elevated(helper, &format!("--pipe {name}"))?);

    // ConnectNamedPipe blocks until a client connects. If the writer dies
    // before it does, connect once ourselves so the read below sees EOF.
    let connected = Arc::new(AtomicBool::new(false));
    let watchdog = {
        let process = Arc::clone(&process);
        let connected = Arc::clone(&connected);
        let path = pipe_path(&name);
        std::thread::spawn(move || {
            process.wait();
            if !connected.load(Ordering::SeqCst) {
                let _ = OpenOptions::new().read(true).write(true).open(path);
            }
        })
    };
    let handle = HANDLE(std::os::windows::io::AsRawHandle::as_raw_handle(&pipe));
    // SAFETY: `handle` belongs to `pipe`, which is open; no overlapped I/O.
    let connect = unsafe { ConnectNamedPipe(handle, None) };
    connected.store(true, Ordering::SeqCst);
    if let Err(error) = connect
        && error.code() != ERROR_PIPE_CONNECTED.to_hresult()
    {
        return Err(JobError::Io(io::Error::other(error)));
    }

    // A writer that died before connecting closed nothing, so this write can
    // fail; the read below then reports the missing result.
    let _ = send_job(&mut pipe, job);
    let result = receive(BufReader::new(pipe.try_clone()?), progress);
    drop(pipe);
    let _ = watchdog.join();
    result
}

/// Entry point of `vagflash-writer.exe`, already elevated.
pub fn writer_main(pipe_name: &str) -> io::Result<()> {
    if !valid_pipe_name(pipe_name) {
        return Err(io::Error::new(io::ErrorKind::InvalidInput, "bad pipe name"));
    }
    let pipe = OpenOptions::new()
        .read(true)
        .write(true)
        .open(pipe_path(pipe_name))?;
    let input = BufReader::new(pipe.try_clone()?);
    serve_with(input, pipe, list_drives, |job, drive, progress| {
        if matches!(job.operation, Operation::FormatExfat { .. }) {
            let mut host = Diskpart::new(&job.target.os_path)?;
            return run_exfat(job, drive, &mut host, progress);
        }
        // RawDevice::open dismounts the volumes, so they are read first.
        check_mounted_backups(job, drive)?;
        let mut device = RawDevice::open(&job.target.os_path)?;
        if let (
            true,
            Operation::Format {
                backup_markers,
                saved_backup,
                ..
            },
        ) = (drive.mount_points.is_empty(), &job.operation)
        {
            vagflash_media::check_backup_saved_unmounted(
                &mut device,
                backup_markers,
                saved_backup.as_deref(),
            )?;
        }
        run_on_device(job, device, progress)
    })
}

/// `\\.\PhysicalDrive3` -> 3.
fn disk_number(os_path: &str) -> Option<u32> {
    os_path
        .strip_prefix(r"\\.\PhysicalDrive")
        .and_then(|n| n.parse().ok())
}

/// The exFAT host on Windows, run inside the elevated writer: diskpart
/// partitions and formats, and assigns a letter only after the format, so
/// Windows never offers to format a raw volume itself.
struct Diskpart {
    disk: u32,
}

impl Diskpart {
    fn new(os_path: &str) -> Result<Self, JobError> {
        let disk = disk_number(os_path)
            .ok_or_else(|| JobError::OsFormat(format!("{os_path} is not a physical drive path")))?;
        Ok(Self { disk })
    }
}

/// The last letter no volume uses, from Z down to D.
fn free_letter() -> Option<char> {
    // SAFETY: GetLogicalDrives takes no arguments and only returns a mask.
    let used = unsafe { windows::Win32::Storage::FileSystem::GetLogicalDrives() };
    (b'D'..=b'Z')
        .rev()
        .find(|l| used & (1 << (l - b'A')) == 0)
        .map(char::from)
}

fn diskpart_script(disk: u32, label: &str, letter: char) -> String {
    format!(
        "select disk {disk}\r\nclean\r\ncreate partition primary\r\n\
         format fs=exfat quick label=\"{label}\"\r\nassign letter={letter}\r\nexit\r\n"
    )
}

impl ExfatHost for Diskpart {
    // A volume without a drive letter cannot be read as files, but the
    // writer runs elevated and reads FAT32, what the units write, from the
    // disk itself.
    fn check_unmounted_backup(
        &mut self,
        markers: &[String],
        saved: Option<&Path>,
    ) -> Result<(), JobError> {
        let device = RawDevice::open(&format!(r"\\.\PhysicalDrive{}", self.disk))?;
        vagflash_media::check_backup_saved_unmounted(device, markers, saved)?;
        Ok(())
    }

    fn confirm(&mut self, job: &Job) -> Result<(), JobError> {
        validate(job, &list_drives()?).map(|_| ())
    }

    fn erase(&mut self, label: &str) -> Result<std::path::PathBuf, JobError> {
        let letter =
            free_letter().ok_or_else(|| JobError::OsFormat("no free drive letter".into()))?;
        let script = std::env::temp_dir().join(format!(
            "vagflash-diskpart-{}.txt",
            uuid::Uuid::new_v4().simple()
        ));
        std::fs::write(&script, diskpart_script(self.disk, label, letter))?;
        let output = std::process::Command::new("diskpart")
            .arg("/s")
            .arg(&script)
            .output();
        let _ = std::fs::remove_file(&script);
        let output = output?;
        if !output.status.success() {
            return Err(JobError::OsFormat(format!(
                "diskpart exited with {}: {}",
                output.status,
                String::from_utf8_lossy(&output.stdout).trim()
            )));
        }
        let root = std::path::PathBuf::from(format!("{letter}:\\"));
        if !root.is_dir() {
            return Err(JobError::OsFormat(format!("{letter}: did not appear")));
        }
        Ok(root)
    }

    // Windows has no read-only remount, but dismounting drops its file
    // cache, so the read-back that follows reads the drive itself. The
    // volume comes back under the same letter on the next access, with
    // System Volume Information, which the job tolerates.
    fn remount_read_only(&mut self, root: &Path) -> Result<std::path::PathBuf, JobError> {
        vagflash_media::flush_and_dismount(&root.to_string_lossy())?;
        Ok(root.to_owned())
    }

    fn eject(&mut self) -> bool {
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn physical_drive_numbers() {
        assert_eq!(disk_number(r"\\.\PhysicalDrive3"), Some(3));
        assert_eq!(disk_number(r"\\.\PhysicalDrive"), None);
        assert_eq!(disk_number(r"C:\"), None);
    }

    #[test]
    fn the_script_formats_before_assigning_a_letter() {
        let script = diskpart_script(2, "VFLASH_MAP", 'Z');
        let format = script.find("format fs=exfat").unwrap();
        assert!(script.starts_with("select disk 2\r\nclean"));
        assert!(format < script.find("assign letter=Z").unwrap());
        assert!(script.contains("label=\"VFLASH_MAP\""));
    }
}
