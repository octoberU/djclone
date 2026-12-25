use std::sync::atomic::{AtomicBool, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::sync::{Arc, Mutex};

/// Work on a thread of its own. Dropping this cancels it.
pub struct Job<T> {
    progress: Arc<Progress>,
    result: Receiver<anyhow::Result<T>>,
}

/// Shared between a job and its thread: progress one way, cancelling the other.
#[derive(Default)]
pub struct Progress {
    part: AtomicU32,
    stage: Mutex<&'static str>,
    stop: AtomicBool,
}

impl Progress {
    pub fn stage(&self, what: &'static str) {
        *self.stage.lock().unwrap_or_else(|e| e.into_inner()) = what;
    }
    /// 0 to 1. Never goes back.
    pub fn part(&self, k: f32) {
        self.part.fetch_max((k.clamp(0.0, 1.0) * 1000.0) as u32, Relaxed);
    }
    pub fn stopped(&self) -> bool {
        self.stop.load(Relaxed)
    }
    pub(crate) fn stop(&self) {
        self.stop.store(true, Relaxed);
    }
    pub(crate) fn check(&self) -> anyhow::Result<()> {
        anyhow::ensure!(!self.stopped(), "Cancelled");
        Ok(())
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn start(work: impl FnOnce(&Progress) -> anyhow::Result<T> + Send + 'static) -> Self {
        let progress = Arc::new(Progress::default());
        let (tx, result) = std::sync::mpsc::channel();
        let p = progress.clone();
        std::thread::spawn(move || _ = tx.send(work(&p)));
        Self { progress, result }
    }
}

impl<T> Job<T> {
    /// The result, once. A panic in the work gives an error.
    pub fn poll(&self) -> Option<anyhow::Result<T>> {
        match self.result.try_recv() {
            Ok(r) => Some(r),
            Err(TryRecvError::Empty) => None,
            Err(TryRecvError::Disconnected) => Some(Err(anyhow::anyhow!("It stopped unexpectedly"))),
        }
    }
    pub fn wait(&self) -> anyhow::Result<T> {
        self.result.recv().unwrap_or_else(|_| Err(anyhow::anyhow!("It stopped unexpectedly")))
    }
    /// 0 to 1.
    pub fn part(&self) -> f32 {
        self.progress.part.load(Relaxed) as f32 / 1000.0
    }
    pub fn stage(&self) -> &'static str {
        *self.progress.stage.lock().unwrap_or_else(|e| e.into_inner())
    }
}

impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.progress.stop.store(true, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    #[test]
    fn jobs_tell_how_far_they_are_and_what_came_out() {
        let (tx, rx) = std::sync::mpsc::channel::<()>();
        let job = Job::start(move |p| {
            p.stage("Half");
            p.part(0.5);
            p.part(0.2);
            rx.recv()?;
            Ok(7)
        });
        while job.part() == 0.0 {
            std::thread::sleep(Duration::from_millis(1));
        }
        assert!(job.poll().is_none());
        assert_eq!((job.part(), job.stage()), (0.5, "Half"));
        tx.send(()).unwrap();
        assert_eq!(job.wait().unwrap(), 7);
        let crash = Job::<()>::start(|_| panic!("on purpose"));
        assert!(crash.wait().is_err());
    }

    #[test]
    fn dropped_jobs_are_cancelled() {
        let (tx, rx) = std::sync::mpsc::channel();
        let job = Job::start(move |p| {
            while !p.stopped() {
                std::thread::sleep(Duration::from_millis(1));
            }
            tx.send(())?;
            p.check()
        });
        drop(job);
        rx.recv_timeout(Duration::from_secs(5)).unwrap();
    }
}
