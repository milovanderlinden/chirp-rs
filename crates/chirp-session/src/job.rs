//! Download and upload on a background thread.
//!
//! A [`CloneJob`] reports through a `std::sync::mpsc` channel, so it works
//! with any frontend: a CLI blocks on [`CloneJob::wait`], a GUI polls
//! [`CloneJob::try_events`] or forwards events into its own runtime.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::Duration;

use chirp_core::{Error, ModelInfo, Progress, Result, Transport};

use crate::session::Session;

pub enum JobOutcome {
    /// A download finished; the session holds the new, unsaved image.
    Downloaded(Session),
    Uploaded,
}

impl std::fmt::Debug for JobOutcome {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            JobOutcome::Downloaded(s) => write!(f, "Downloaded({})", s.model().full_name()),
            JobOutcome::Uploaded => f.write_str("Uploaded"),
        }
    }
}

#[derive(Debug)]
pub enum JobEvent {
    Progress(Progress),
    Finished(Result<JobOutcome>),
}

pub struct CloneJob {
    events: Receiver<JobEvent>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

/// Wraps a transport so that a cancel request aborts at the next I/O call.
struct Cancellable<T> {
    inner: T,
    cancel: Arc<AtomicBool>,
}

impl<T: Transport> Cancellable<T> {
    fn check(&self) -> Result<()> {
        if self.cancel.load(Ordering::Relaxed) {
            Err(Error::Cancelled)
        } else {
            Ok(())
        }
    }
}

impl<T: Transport> Transport for Cancellable<T> {
    fn configure(&mut self, baud: u32, timeout: Duration) -> Result<()> {
        self.check()?;
        self.inner.configure(baud, timeout)
    }
    fn write_all(&mut self, data: &[u8]) -> Result<()> {
        self.check()?;
        self.inner.write_all(data)
    }
    fn read(&mut self, n: usize) -> Result<Vec<u8>> {
        self.check()?;
        self.inner.read(n)
    }
    fn clear_input(&mut self) -> Result<()> {
        self.inner.clear_input()
    }
    fn sleep(&mut self, d: Duration) {
        self.inner.sleep(d)
    }
}

impl CloneJob {
    fn spawn<T, F>(transport: T, work: F) -> CloneJob
    where
        T: Transport + 'static,
        F: FnOnce(&mut dyn Transport, &mut dyn FnMut(&Progress)) -> Result<JobOutcome>
            + Send
            + 'static,
    {
        let (tx, rx) = mpsc::channel();
        let cancel = Arc::new(AtomicBool::new(false));
        let mut t = Cancellable {
            inner: transport,
            cancel: cancel.clone(),
        };
        let thread = std::thread::spawn(move || {
            let progress_tx = tx.clone();
            let mut progress = move |p: &Progress| {
                let _ = progress_tx.send(JobEvent::Progress(p.clone()));
            };
            let result = work(&mut t, &mut progress);
            let _ = tx.send(JobEvent::Finished(result));
        });
        CloneJob {
            events: rx,
            cancel,
            thread: Some(thread),
        }
    }

    /// Downloads from a radio over any transport (a serial port, or an emulator in tests).
    pub fn download_with<T: Transport + 'static>(model: &'static ModelInfo, transport: T) -> Self {
        Self::spawn(transport, move |t, p| {
            let radio = (model.download)(t, p)?;
            Ok(JobOutcome::Downloaded(Session::from_radio(radio)))
        })
    }

    /// Uploads a snapshot of `session`'s current image. Later edits are unaffected.
    pub fn upload_with<T: Transport + 'static>(session: &Session, transport: T) -> Result<Self> {
        let model = session.model();
        let radio = (model.open)(session.radio().image().clone())?;
        Ok(Self::spawn(transport, move |t, p| {
            radio.upload(t, p)?;
            Ok(JobOutcome::Uploaded)
        }))
    }

    #[cfg(feature = "serial")]
    pub fn download(model: &'static ModelInfo, port: &str) -> Result<Self> {
        let t = chirp_core::transport::SerialTransport::open(port)?;
        Ok(Self::download_with(model, t))
    }

    #[cfg(feature = "serial")]
    pub fn upload(session: &Session, port: &str) -> Result<Self> {
        let t = chirp_core::transport::SerialTransport::open(port)?;
        Self::upload_with(session, t)
    }

    /// Asks the job to stop. It finishes with `Error::Cancelled` at its next I/O step.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    /// Events received so far, without blocking.
    pub fn try_events(&self) -> Vec<JobEvent> {
        let mut out = Vec::new();
        loop {
            match self.events.try_recv() {
                Ok(e) => out.push(e),
                Err(TryRecvError::Empty | TryRecvError::Disconnected) => return out,
            }
        }
    }

    /// Blocks until the next event, or `None` once the job is over.
    pub fn next_event(&self) -> Option<JobEvent> {
        self.events.recv().ok()
    }

    /// Blocks until done, passing progress to `on_progress`.
    pub fn wait(mut self, mut on_progress: impl FnMut(&Progress)) -> Result<JobOutcome> {
        let mut outcome = Err(Error::Radio("clone thread ended unexpectedly".into()));
        while let Some(ev) = self.next_event() {
            match ev {
                JobEvent::Progress(p) => on_progress(&p),
                JobEvent::Finished(r) => {
                    outcome = r;
                    break;
                }
            }
        }
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        outcome
    }

    /// Hands out the event receiver, e.g. to bridge it into an async stream.
    pub fn into_parts(self) -> (Receiver<JobEvent>, Arc<AtomicBool>) {
        (self.events, self.cancel)
    }
}
