//! Bridges a `chirp_session::CloneJob` (std threads + mpsc) into an iced
//! stream of UI messages. Only this file knows about both sides.

use std::fmt;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use chirp_session::{CloneJob, JobEvent, JobOutcome, Session};
use cosmic::iced::futures::channel::mpsc;
use cosmic::iced::futures::Stream;

/// A non-cloneable value carried inside a cloneable message. Taken once.
pub struct Slot<T>(Arc<Mutex<Option<T>>>);

impl<T> Clone for Slot<T> {
    fn clone(&self) -> Self {
        Slot(self.0.clone())
    }
}

impl<T> Slot<T> {
    pub fn new(v: T) -> Self {
        Slot(Arc::new(Mutex::new(Some(v))))
    }
    pub fn take(&self) -> Option<T> {
        self.0.lock().ok()?.take()
    }
}

impl<T> fmt::Debug for Slot<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Slot(..)")
    }
}

#[derive(Debug, Clone)]
pub enum JobMsg {
    Progress { cur: usize, max: usize, msg: String },
    Downloaded(Slot<Session>),
    Uploaded,
    Failed(String),
}

/// Handle kept by the app to cancel a running job.
#[derive(Clone)]
pub struct JobHandle(Arc<AtomicBool>);

impl JobHandle {
    pub fn cancel(&self) {
        self.0.store(true, Ordering::Relaxed);
    }
}

/// Starts forwarding the job's events; returns the stream for `Task::run`.
pub fn forward(job: CloneJob) -> (JobHandle, impl Stream<Item = JobMsg>) {
    let (events, cancel) = job.into_parts();
    let (tx, rx) = mpsc::unbounded();
    std::thread::spawn(move || {
        while let Ok(ev) = events.recv() {
            let msg = match ev {
                JobEvent::Progress(p) => JobMsg::Progress {
                    cur: p.cur,
                    max: p.max,
                    msg: p.msg,
                },
                JobEvent::Finished(Ok(JobOutcome::Downloaded(s))) => {
                    JobMsg::Downloaded(Slot::new(s))
                }
                JobEvent::Finished(Ok(JobOutcome::Uploaded)) => JobMsg::Uploaded,
                JobEvent::Finished(Err(e)) => JobMsg::Failed(e.to_string()),
            };
            let done = !matches!(msg, JobMsg::Progress { .. });
            if tx.unbounded_send(msg).is_err() || done {
                break;
            }
        }
    });
    (JobHandle(cancel), rx)
}
