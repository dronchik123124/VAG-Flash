//! Keeps the computer from falling asleep while a drive is written. Sleep
//! cuts power to the reader and leaves the card half written.

/// The computer stays awake until this is dropped. Best effort: a system
/// that refuses only loses the protection, not the job.
#[must_use]
pub struct Awake {
    #[cfg(target_os = "macos")]
    child: Option<std::process::Child>,
}

impl Awake {
    #[cfg(target_os = "macos")]
    pub fn keep() -> Self {
        // -w ends caffeinate with this process, so a crash leaves nothing behind.
        let child = std::process::Command::new("/usr/bin/caffeinate")
            .args(["-i", "-s", "-w", &std::process::id().to_string()])
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
            .ok();
        Self { child }
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    pub fn keep() -> Self {
        use windows::Win32::System::Power::{
            ES_CONTINUOUS, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
        };
        // SAFETY: takes flags only and changes nothing but this thread's request.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS | ES_SYSTEM_REQUIRED) };
        Self {}
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    pub fn keep() -> Self {
        Self {}
    }
}

impl Drop for Awake {
    #[cfg(target_os = "macos")]
    fn drop(&mut self) {
        if let Some(child) = &mut self.child {
            let _ = child.kill();
            let _ = child.wait();
        }
    }

    #[cfg(windows)]
    #[allow(unsafe_code)]
    fn drop(&mut self) {
        use windows::Win32::System::Power::{ES_CONTINUOUS, SetThreadExecutionState};
        // SAFETY: as above; this drops the request made in `keep`.
        unsafe { SetThreadExecutionState(ES_CONTINUOUS) };
    }

    #[cfg(not(any(target_os = "macos", windows)))]
    fn drop(&mut self) {}
}
