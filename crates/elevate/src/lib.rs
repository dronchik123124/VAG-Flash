//! Writing to a drive with the least privilege the OS allows: `authopen` on
//! macOS, an elevated helper process on Windows. Both run the same
//! [`run_on_device`] that tests run against image files.

mod awake;
#[cfg(target_os = "macos")]
mod diskutil;
mod exfat;
mod job;
#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
mod mount_guard;
mod protocol;
#[cfg(windows)]
mod windows;

use std::path::Path;

pub use awake::Awake;
pub use exfat::{ExfatHost, run_exfat};
pub use job::{
    Identity, Job, JobError, JobReport, Operation, Stage, Target, run_on_device, same_label,
    validate,
};
pub use protocol::{Message, receive, send, send_job, serve, serve_with};
#[cfg(windows)]
pub use windows::{valid_pipe_name, writer_main};

/// Runs a job on a real drive, asking the user for administrator rights.
/// `helper` is the path of `vagflash-writer.exe`; macOS ignores it.
pub fn run_privileged(
    job: &Job,
    helper: &Path,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    #[cfg(target_os = "macos")]
    {
        let _ = helper;
        if matches!(job.operation, Operation::FormatExfat { .. }) {
            return macos::run_exfat(job, progress);
        }
        macos::run_privileged(job, progress)
    }
    #[cfg(windows)]
    {
        windows::run_elevated(job, helper, progress)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        let _ = (job, helper, progress);
        Err(JobError::Io(std::io::Error::from(
            std::io::ErrorKind::Unsupported,
        )))
    }
}
