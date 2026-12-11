//! JSON lines between the app and the writer: the app sends one job, the
//! writer answers with progress messages and one final result.

use std::collections::BTreeMap;
use std::io::{self, BufRead, Write};

use serde::{Deserialize, Serialize};
use vagflash_media::{BlockDevice, DriveInfo, MediaError};

use crate::job::{Job, JobError, JobReport, Stage, run_on_device, validate};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "type", rename_all = "snake_case")]
pub enum Message {
    Progress {
        stage: Stage,
        done: u64,
        total: u64,
    },
    Finished {
        report: JobReport,
    },
    Failed {
        code: String,
        detail: String,
        #[serde(default)]
        params: BTreeMap<String, String>,
    },
}

pub fn send(output: &mut impl Write, message: &Message) -> io::Result<()> {
    let mut line = serde_json::to_vec(message).map_err(io::Error::other)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

pub fn send_job(output: &mut impl Write, job: &Job) -> io::Result<()> {
    let mut line = serde_json::to_vec(job).map_err(io::Error::other)?;
    line.push(b'\n');
    output.write_all(&line)?;
    output.flush()
}

/// The writer side: reads the job, validates it against a fresh drive list,
/// opens the device and runs the job, reporting everything on `output`.
pub fn serve<D: BlockDevice>(
    input: impl BufRead,
    output: impl Write,
    list: impl FnOnce() -> Result<Vec<DriveInfo>, MediaError>,
    open: impl FnOnce(&Job) -> Result<D, JobError>,
) -> io::Result<()> {
    serve_with(input, output, list, |job, _, progress| {
        run_on_device(job, open(job)?, progress)
    })
}

/// [`serve`] with the job run by `run`, which gets the validated drive.
pub fn serve_with(
    mut input: impl BufRead,
    mut output: impl Write,
    list: impl FnOnce() -> Result<Vec<DriveInfo>, MediaError>,
    run: impl FnOnce(&Job, &DriveInfo, &mut dyn FnMut(Stage, u64, u64)) -> Result<JobReport, JobError>,
) -> io::Result<()> {
    let result = (|| {
        let mut line = String::new();
        input.read_line(&mut line)?;
        let job: Job =
            serde_json::from_str(&line).map_err(|e| JobError::Protocol(e.to_string()))?;
        let drives = list()?;
        let drive = validate(&job, &drives)?;
        // A lost app connection must not stop a write halfway, so send
        // failures during progress are ignored.
        run(&job, drive, &mut |stage, done, total| {
            let _ = send(&mut output, &Message::Progress { stage, done, total });
        })
    })();
    let message = match result {
        Ok(report) => Message::Finished { report },
        Err(error) => Message::Failed {
            code: error.code(),
            detail: error.to_string(),
            params: error.params(),
        },
    };
    send(&mut output, &message)
}

/// The app side: reads messages until the result arrives.
pub fn receive(
    input: impl BufRead,
    progress: &mut dyn FnMut(Stage, u64, u64),
) -> Result<JobReport, JobError> {
    for line in input.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        match serde_json::from_str(&line).map_err(|e| JobError::Protocol(e.to_string()))? {
            Message::Progress { stage, done, total } => progress(stage, done, total),
            Message::Finished { report } => return Ok(report),
            Message::Failed {
                code,
                detail,
                params,
            } => {
                return Err(JobError::Helper {
                    code,
                    detail,
                    params,
                });
            }
        }
    }
    Err(JobError::Protocol(
        "the writer exited without a result".into(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messages_are_tagged_json_lines() {
        let mut out = Vec::new();
        send(
            &mut out,
            &Message::Progress {
                stage: Stage::Write,
                done: 5,
                total: 10,
            },
        )
        .unwrap();
        assert_eq!(
            String::from_utf8(out).unwrap(),
            "{\"type\":\"progress\",\"stage\":\"write\",\"done\":5,\"total\":10}\n"
        );
    }

    #[test]
    fn receive_stops_at_the_result() {
        let input = concat!(
            "{\"type\":\"progress\",\"stage\":\"format\",\"done\":0,\"total\":1}\n",
            "{\"type\":\"failed\",\"code\":\"drive_changed\",\"detail\":\"size\"}\n",
        );
        let mut seen = Vec::new();
        let err = receive(input.as_bytes(), &mut |s, d, t| seen.push((s, d, t))).unwrap_err();
        assert_eq!(err.code(), "drive_changed");
        assert_eq!(seen, [(Stage::Format, 0, 1)]);

        let err = receive(&b""[..], &mut |_, _, _| {}).unwrap_err();
        assert_eq!(err.code(), "writer_protocol");
    }
}
