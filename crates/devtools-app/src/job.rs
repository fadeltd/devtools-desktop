//! Runs an engine off the UI thread, keeping only the newest answer.

use std::sync::mpsc::{Receiver, TryRecvError, channel};
use std::thread;

use eframe::egui;

type Work<T> = Box<dyn FnOnce() -> T + Send>;

struct RepaintOnDrop(egui::Context);

impl Drop for RepaintOnDrop {
    fn drop(&mut self) {
        self.0.request_repaint();
    }
}

/// At most one thread runs at a time. Work submitted meanwhile waits, and
/// newer work replaces it, so typing fast never queues up a backlog.
pub struct Job<T> {
    running: Option<Receiver<T>>,
    waiting: Option<Work<T>>,
    result: Option<T>,
}

impl<T> Default for Job<T> {
    fn default() -> Self {
        Self { running: None, waiting: None, result: None }
    }
}

impl<T: Send + 'static> Job<T> {
    pub fn submit(&mut self, ctx: &egui::Context, work: impl FnOnce() -> T + Send + 'static) {
        self.waiting = Some(Box::new(work));
        if self.running.is_none() {
            self.start(ctx);
        }
    }

    /// Collect a finished answer and start waiting work. Call once per frame.
    pub fn poll(&mut self, ctx: &egui::Context) {
        let Some(running) = &self.running else { return };
        let answer = match running.try_recv() {
            Ok(answer) => Some(answer),
            Err(TryRecvError::Empty) => return,
            // The engine panicked. Its input gets no answer, but later input will.
            Err(TryRecvError::Disconnected) => None,
        };
        self.running = None;
        if self.waiting.is_some() {
            self.start(ctx);
        } else {
            self.result = answer;
        }
    }

    fn start(&mut self, ctx: &egui::Context) {
        let Some(work) = self.waiting.take() else { return };
        let (sender, receiver) = channel();
        let repaint = RepaintOnDrop(ctx.clone());
        thread::spawn(move || {
            // Locals drop in reverse order, so even after a panic the channel
            // has closed by the time the window repaints and polls it.
            let _repaint = repaint;
            let sender = sender;
            // Nobody listens any more if the job was cleared.
            let _ = sender.send(work());
        });
        self.running = Some(receiver);
    }

    /// Forget the answer and everything on its way.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// The newest answer. While `busy`, it belongs to earlier input.
    pub fn result(&mut self) -> Option<&mut T> {
        self.result.as_mut()
    }

    pub fn busy(&self) -> bool {
        self.running.is_some()
    }
}

#[cfg(test)]
mod tests {
    use std::sync::mpsc::{Sender, channel};
    use std::time::{Duration, Instant};

    use super::*;

    fn settle<T: Send + 'static>(job: &mut Job<T>, ctx: &egui::Context) {
        let start = Instant::now();
        while job.busy() {
            assert!(start.elapsed() < Duration::from_secs(10), "job never finished");
            thread::sleep(Duration::from_millis(1));
            job.poll(ctx);
        }
    }

    /// Work that waits until told to finish.
    fn gated(value: u32) -> (Sender<()>, impl FnOnce() -> u32 + Send) {
        let (open, gate) = channel::<()>();
        (open, move || {
            let _ = gate.recv();
            value
        })
    }

    #[test]
    fn delivers_a_result() {
        let (ctx, mut job) = (egui::Context::default(), Job::default());
        job.submit(&ctx, || 7);
        settle(&mut job, &ctx);
        assert_eq!(job.result().copied(), Some(7));
    }

    #[test]
    fn newer_work_replaces_waiting_work_and_a_superseded_answer() {
        let (ctx, mut job) = (egui::Context::default(), Job::default());
        let (open, first) = gated(1);
        job.submit(&ctx, first);
        job.submit(&ctx, || panic!("replaced before it started"));
        job.submit(&ctx, || 3);
        open.send(()).unwrap();
        while job.busy() {
            assert_ne!(job.result().copied(), Some(1));
            job.poll(&ctx);
        }
        assert_eq!(job.result().copied(), Some(3));
    }

    #[test]
    fn a_cleared_job_never_shows_its_old_answer() {
        let (ctx, mut job) = (egui::Context::default(), Job::default());
        let (open, first) = gated(1);
        job.submit(&ctx, first);
        job.clear();
        assert!(!job.busy());
        open.send(()).ok();
        thread::sleep(Duration::from_millis(20));
        job.poll(&ctx);
        assert_eq!(job.result(), None);
    }

    #[test]
    fn a_crashed_engine_does_not_wedge_the_job() {
        let (ctx, mut job) = (egui::Context::default(), Job::<u32>::default());
        job.submit(&ctx, || panic!("expected in this test"));
        settle(&mut job, &ctx);
        assert_eq!(job.result(), None);
        job.submit(&ctx, || 2);
        settle(&mut job, &ctx);
        assert_eq!(job.result().copied(), Some(2));
    }
}
